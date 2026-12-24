//! The control API agents use (scripts/tv.js): an authenticated loopback RPC, one per running app. No browser origin is
//! accepted. Most methods are carried out by the page; this side checks them, holds the secrets and keeps the time.
use crate::host;
use crate::http::{self, Reply};
use crate::secrets;
use crate::util::*;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{channel, Sender};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Duration;

type Answer = Sender<Res<Value>>;
static REQUESTS: LazyLock<Mutex<HashMap<String, Answer>>> = LazyLock::new(Default::default);
static SECRETS: LazyLock<Mutex<HashMap<String, (Answer, Option<String>, String)>>> = LazyLock::new(Default::default);
static READY: AtomicBool = AtomicBool::new(false);
static LOAD: AtomicU64 = AtomicU64::new(0); // which load of the page: what it can do is asked once per load
static CAPS: Mutex<Option<(u64, Value)>> = Mutex::new(None);

pub fn page_loading() { crate::voice::cancel(); READY.store(false, SeqCst); LOAD.fetch_add(1, SeqCst); }
pub fn page_loaded() { READY.store(true, SeqCst); }
/// `agent:result` from the page.
pub fn result(v: &Value) {
    let Some(tx) = v["id"].as_str().and_then(|id| REQUESTS.lock().unwrap().remove(id)) else { return };
    let _ = tx.send(match v["error"].as_str() { Some(e) if !e.is_empty() => Err(e.into()), _ => Ok(v["result"].clone()) });
}
/// `secret:resolve`: the user typed a value, or refused. Only the variable's name goes back.
pub fn secret_resolve(v: &Value) {
    let Some((tx, pane, name)) = v["id"].as_str().and_then(|id| SECRETS.lock().unwrap().remove(id)) else { return };
    if v["approved"] != true { let _ = tx.send(Ok(json!({ "approved": false, "denied": true }))); return; }
    let name = v["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).map_or(name, str::to_owned);
    let _ = tx.send(secrets::check_name(&json!(name)).and_then(|n| { secrets::set(pane.as_deref(), &n, v["value"].as_str().unwrap_or(""))?; Ok(json!({ "approved": true, "name": n, "envVar": n })) }));
}
pub fn cancel_secrets() { for (_, (tx, ..)) in SECRETS.lock().unwrap().drain() { let _ = tx.send(Err("Secret request cancelled".into())); } }

/// Browser mode: may something be asked now?
pub fn set_gate(g: fn() -> Res<()>) { let _ = GATE.set(g); }
static GATE: OnceLock<fn() -> Res<()>> = OnceLock::new();
fn ready() -> Res<()> { match GATE.get() { Some(g) => g(), None if READY.load(SeqCst) => Ok(()), None => Err("Main window is not ready".into()) } }
/// The page that was asked is gone.
pub fn page_gone() {
    for (_, tx) in REQUESTS.lock().unwrap().drain() { let _ = tx.send(Err("Browser disconnected; inspect list before retrying a mutation".into())); }
    for (_, (tx, ..)) in SECRETS.lock().unwrap().drain() { let _ = tx.send(Err("Browser disconnected during secret request".into())); }
}

fn ask(mut req: Value) -> Res<Value> {
    ready()?;
    let p = &req["params"];
    let set = |k: &str| !matches!(p[k], Value::Null | Value::Bool(false));
    let long = match req["method"].as_str().unwrap_or("") {
        "evaluate" | "run" | "screenshot" => true,
        "act" => p["steps"].is_array() || ["waitFor", "drag", "type", "upload"].iter().any(|a| p["action"] == *a),
        "navigate" => set("wait") || set("read") || set("screenshot"),
        _ => false,
    };
    let (id, (tx, rx)) = (uuid(), channel());
    REQUESTS.lock().unwrap().insert(id.clone(), tx);
    req["id"] = id.as_str().into();
    host::emit("agent:request", &req);
    rx.recv_timeout(Duration::from_secs(if long { 90 } else { 15 })).unwrap_or_else(|_| { REQUESTS.lock().unwrap().remove(&id); Err("Control request timed out; inspect list before retrying a mutation".into()) })
}
fn ask_secret(p: &Value) -> Res<Value> {
    let r = secrets::check_request(p)?;
    ready()?;
    let (id, (tx, rx)) = (uuid(), channel());
    SECRETS.lock().unwrap().insert(id.clone(), (tx, r.pane.clone(), r.name.clone()));
    host::attention();
    host::emit("secret:request", &json!({ "id": id, "name": r.name, "reason": r.reason, "paneId": r.pane, "replace": r.replace }));
    rx.recv_timeout(Duration::from_secs(300)).unwrap_or_else(|_| { SECRETS.lock().unwrap().remove(&id); Err("Secret request timed out waiting for user input".into()) })
}
/// Can the loaded page do this? Asked once per load; those who ask meanwhile wait for the same answer.
fn capable(cap: &str) -> Res<bool> {
    let load = LOAD.load(SeqCst);
    let mut c = CAPS.lock().unwrap();
    if !c.as_ref().is_some_and(|c| c.0 == load) {
        let caps = ask(json!({ "method": "list", "params": { "capsOnly": true } }))?["capabilities"].clone();
        if !caps.is_object() { return Ok(false); }
        *c = Some((load, caps));
    }
    Ok(!matches!(c.as_ref().unwrap().1[cap], Value::Null | Value::Bool(false)))
}

const METHODS: [&str; 19] = ["list", "launch", "read", "send", "focus", "arrange", "resize", "place", "navigate", "act", "actAbort", "evaluate", "run", "screenshot", "closeTab", "browserTarget", "secret-request", "secret-list", "secret-exec"];
fn any(n: &Value, f: &dyn Fn(&Value) -> bool) -> bool { n.is_object() && (f(n) || n["children"].as_array().is_some_and(|c| c.iter().any(|c| any(c, f)))) }

pub fn dispatch(req: Value) -> Res<Value> {
    let m = req["method"].as_str().filter(|m| METHODS.contains(m)).ok_or("Unknown method")?.to_owned();
    let p = req["params"].clone();
    match m.as_str() {
        "secret-list" => return Ok(json!({ "secrets": secrets::names(p["paneId"].as_str().map(str::trim).filter(|s| !s.is_empty())) })),
        "secret-exec" => return secrets::exec(&p),
        "launch" => validate_launch(&p)?,
        "secret-request" => { let r = secrets::check_request(&p)?; if !r.replace && secrets::has(r.pane.as_deref(), &r.name) { return Ok(json!({ "approved": true, "name": r.name, "envVar": r.name, "alreadySet": true })); } }
        _ => {}
    }
    ready()?;
    // The page may be older than this program: never send it something it would half do.
    if m == "launch" && p["placement"]["mode"] == "tab" && !capable("launchAsTab")? { return Err("The running TerminalVibe page lacks launchAsTab. No panes were changed. Save active terminal work, then refresh the page or restart Electron to load the update.".into()); }
    let browser = |n: &Value| n["type"] == "browser" || n.get("url").is_some();
    let secret = |n: &Value| n["secrets"].as_array().is_some_and(|s| !s.is_empty());
    let need = match m.as_str() {
        "navigate" => "browserNavigate", "act" => "browserAct", "evaluate" => "browserEvaluate", "run" => "browserRun", "screenshot" => "browserScreenshot", "secret-request" => "secretRequest",
        "launch" if any(&p["layout"], &browser) => "browserLaunch",
        "launch" if any(&p["layout"], &secret) => "secretRequest",
        _ => "",
    };
    if !need.is_empty() && !capable(need)? { return Err(format!("The running TerminalVibe page lacks {need}. No panes were changed. Save active terminal work, then refresh the page or restart the Electron app to load the update.")); }
    let load = LOAD.load(SeqCst);
    let mut r = match m.as_str() {
        "secret-request" => ask_secret(&p)?,
        "launch" => { let mut q = req; q["params"] = secrets::prepare_launch(&p)?; ask(q)? }
        _ => ask(req)?,
    };
    if m == "list" && r["capabilities"].is_object() { if let Ok(mut c) = CAPS.try_lock() { *c = Some((load, r["capabilities"].clone())); } }
    if m == "read" { if let Some(t) = r["text"].as_str() { r["text"] = secrets::redact(t).into(); } }
    Ok(r)
}

fn percentages(v: &Value) -> bool { v.as_array().is_some_and(|a| a.len() == 2 && a.iter().all(|n| n.as_f64().is_some_and(|n| n > 0.0)) && (a.iter().filter_map(Value::as_f64).sum::<f64>() - 100.0).abs() <= 0.01) }
/// Check the whole plan before anything of it is created.
pub fn validate_launch(p: &Value) -> Res<()> {
    let must = |ok: bool, e: &str| if ok { Ok(()) } else { Err(e.to_owned()) };
    let text = |v: &Value| v.as_str().is_some_and(|s| !s.trim().is_empty());
    must(p.is_object(), "A launch plan is required")?;
    let has = |k: &str| p.get(k).is_some();
    let existing = has("workspaceId") || has("anchorPaneId");
    must(existing || text(&p["name"]), "name is required for a new workspace")?;
    must(!has("workspaceId") || text(&p["workspaceId"]), "workspaceId must be an ID or current")?;
    must(!has("anchorPaneId") || text(&p["anchorPaneId"]), "anchorPaneId must be a pane ID")?;
    must(!existing || !has("name"), "Use name for a new workspace, or workspaceId/anchorPaneId for an existing workspace")?;
    if let Some(q) = p.get("placement") {
        must(existing && q.is_object(), "placement requires an existing workspace")?;
        let has = |k: &str| q.get(k).is_some();
        must(!has("mode") || q["mode"] == "tab" || q["mode"] == "split", "placement.mode must be tab or split")?;
        must(q["mode"] != "tab" || (p["layout"]["split"].is_null() && !["split", "sizes", "before", "compact"].iter().any(|k| has(k))), "Tab placement requires one layout leaf and no split sizing options")?;
        must(!has("split") || q["split"] == "row" || q["split"] == "column", "placement.split must be row or column")?;
        must(!has("before") || q["before"].is_boolean(), "placement.before must be boolean")?;
        must(!has("compact") || q["compact"].is_boolean(), "placement.compact must be boolean")?;
        must(!has("sizes") || percentages(&q["sizes"]), "placement.sizes must be two positive percentages totaling 100")?;
    }
    fn visit<'a>(n: &'a Value, depth: u32, names: &mut HashSet<&'a str>) -> Res<()> {
        let must = |ok: bool, e: &str| if ok { Ok(()) } else { Err(e.to_owned()) };
        must(n.is_object() && depth <= 8, "Invalid layout or layout too deep")?;
        if !matches!(n["split"], Value::Null | Value::Bool(false)) && n["split"] != "" {
            let kids = n["children"].as_array().filter(|c| c.len() == 2 && (n["split"] == "row" || n["split"] == "column")).ok_or("Splits require row (left/right) or column (top/bottom), and two children")?;
            must(n["sizes"].is_null() || percentages(&n["sizes"]), "sizes must be two positive percentages totaling 100")?;
            return kids.iter().try_for_each(|c| visit(c, depth + 1, names));
        }
        let name = n["name"].as_str().filter(|s| !s.trim().is_empty());
        must(name.is_some_and(|s| names.insert(s)) && names.len() <= 16, "Use 1–16 uniquely named panes")?;
        let has = |k: &str| n.get(k).is_some();
        must(!has("type") || n["type"] == "terminal" || n["type"] == "browser", "Pane type must be terminal or browser")?;
        if n["type"] == "browser" || has("url") {
            must(n["type"] != "terminal" && !has("argv") && !has("cwd") && !has("secrets"), "Browser panes use url, not argv, cwd, or secrets")?;
            return must(n["url"].as_str().and_then(|u| url::Url::parse(u).ok()).is_some_and(|u| matches!(u.scheme(), "http" | "https")), "Browser url must be an absolute http(s) URL");
        }
        must(!has("returnToShell") || n["returnToShell"].is_boolean(), "returnToShell must be boolean")?;
        if has("secrets") { secrets::check_names(&n["secrets"])?; }
        must(n["argv"].as_array().is_some_and(|a| a.iter().all(|x| x.as_str().is_some_and(|x| !x.contains('\0'))) && a.first().is_some_and(|x| x != "")), "Each pane needs a nonempty argv array")?;
        must(n["cwd"].as_str().map(Path::new).is_some_and(|d| d.is_absolute() && d.is_dir()), "Each pane needs an existing absolute cwd")
    }
    visit(&p["layout"], 0, &mut HashSet::new())
}

/// Start the API and write the file that tells tv.js where it is. The file goes with `Control`.
pub struct Control { pub file: PathBuf }
impl Drop for Control { fn drop(&mut self) { let _ = std::fs::remove_file(&self.file); } }
pub fn start(cdp_port: Option<u16>) -> std::io::Result<Control> {
    use crate::sys::fs::{DirBuilderExt, OpenOptionsExt};
    let dir = config_dir().join("control");
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    // Left by instances that crashed; one that had our pid would block ours.
    for f in std::fs::read_dir(&dir)?.flatten() {
        let n = f.file_name().to_string_lossy().into_owned();
        if let Some(p) = n.strip_prefix("instance-").and_then(|n| n.strip_suffix(".json")).and_then(|p| p.parse::<i32>().ok()) { if p == std::process::id() as i32 || !crate::procs::alive(p) { let _ = std::fs::remove_file(f.path()); } }
    }
    let token = hex(&random_bytes::<32>());
    let l = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let mut d = json!({ "version": 1, "pid": std::process::id(), "url": format!("http://127.0.0.1:{}/rpc", l.local_addr()?.port()), "token": token });
    if let Some(p) = cdp_port { d["cdpPort"] = p.into(); }
    let want = format!("Bearer {token}");
    http::serve(l, 1 << 20, move |q, _| {
        let err = |s: u16, e: &str| Some(Reply::json(s, &json!({ "error": e })));
        if !q.header("origin").is_empty() || q.header("authorization") != want { return err(403, "Unauthorized"); }
        if q.method != "POST" || q.target != "/rpc" { return err(404, "Use POST /rpc"); }
        match serde_json::from_slice(&q.body).map_err(|e| e.to_string()).and_then(dispatch) { Ok(r) => Some(Reply::json(200, &json!({ "result": r }))), Err(e) => err(400, &e) }
    });
    let file = dir.join(format!("instance-{}.json", std::process::id()));
    use std::io::Write;
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&file)?.write_all(d.to_string().as_bytes())?;
    Ok(Control { file })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn launch_plans() {
        let ok = |v: Value| validate_launch(&v);
        assert!(ok(json!({"name":"x","layout":{"name":"a","argv":["sh"],"cwd":"/tmp"}})).is_ok());
        assert!(ok(json!({"workspaceId":"current","placement":{"mode":"tab"},"layout":{"name":"a","url":"http://localhost:1"}})).is_ok());
        for (v, e) in [(json!({"layout":{}}), "name is required"), (json!({"name":"x","placement":{},"layout":{}}), "placement requires"), (json!({"name":"x","layout":{"name":"a","argv":[],"cwd":"/tmp"}}), "nonempty argv"), (json!({"name":"x","layout":{"name":"a","argv":["sh"],"cwd":"/nope"}}), "existing absolute cwd"),
            (json!({"name":"x","layout":{"split":"row","sizes":[50,51],"children":[{},{}]}}), "totaling 100"), (json!({"name":"x","layout":{"name":"a","url":"file:///etc"}}), "absolute http"),
            (json!({"name":"x","layout":{"split":"row","children":[{"name":"a","argv":["sh"],"cwd":"/tmp"},{"name":"a","argv":["sh"],"cwd":"/tmp"}]}}), "uniquely")] { let r = ok(v).unwrap_err(); assert!(r.contains(e), "{r}"); }
        assert_eq!(dispatch(json!({"method":"nope"})).unwrap_err(), "Unknown method");
        assert_eq!(dispatch(json!({"method":"list"})).unwrap_err(), "Main window is not ready");
    }
}
