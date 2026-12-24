//! The running app this server's tools act on: one keep-alive connection to its control server.
use crate::transcript::{text, truthy};
use crate::util::*;
use crate::procs;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

#[derive(Clone)]
struct App { file: PathBuf, url: String, token: String, pid: Option<i32>, cdp: Option<u16> }
fn read(f: &Path) -> Option<App> {
    let v: Value = serde_json::from_str(std::fs::read_to_string(f).ok()?.trim_start_matches('\u{feff}')).ok()?;
    let u = url::Url::parse(v["url"].as_str()?).ok().filter(|u| u.scheme() == "http" && u.host_str() == Some("127.0.0.1") && u.path() == "/rpc")?;
    let pid = v["pid"].as_i64().map(|p| p as i32);
    if pid.is_some_and(|p| !procs::alive(p)) { return None; }
    Some(App { file: f.into(), url: u.into(), token: v["token"].as_str()?.into(), pid, cdp: v["cdpPort"].as_u64().filter(|p| *p > 0).map(|p| p as u16) })
}
fn ancestors() -> Vec<i32> {
    let (mut l, mut p) = (vec![], crate::tasks::parent(std::process::id() as i32).unwrap_or(0));
    while p > 1 && l.len() < 64 && !l.contains(&p) { l.push(p); p = crate::tasks::parent(p).unwrap_or(0); }
    l
}
fn app(force: bool) -> Res<App> {
    static APP: Mutex<Option<App>> = Mutex::new(None);
    let mut c = APP.lock().unwrap();
    if let Some(a) = c.as_ref().filter(|a| !force && a.pid.is_none_or(procs::alive)) { return Ok(a.clone()); }
    *c = None;
    let own = env_var("TERMINALVIBE_CONTROL_FILE");
    let found = if super::browser_only() {
        // A browser worker acts on the app its chat runs in, and on no other.
        read(Path::new(own.as_deref().unwrap_or(""))).ok_or("TerminalVibe is no longer reachable")?
    } else {
        let mut live: Vec<App> = std::fs::read_dir(config_dir().join("control")).into_iter().flatten().flatten().filter(|f| re!(r"^instance-\d+\.json$").is_match(&f.file_name().to_string_lossy())).filter_map(|f| read(&f.path())).collect();
        let up = ancestors();
        let mine: Vec<&App> = live.iter().filter(|a| a.pid.is_some_and(|p| up.contains(&p))).collect();
        if let [a] = mine[..] { a.clone() }
        else if let Some(a) = own.and_then(|f| read(Path::new(&f))) { a }
        else if live.len() == 1 { live.remove(0) }
        else { return Err(if live.is_empty() { "No live TerminalVibe instance found." } else { "Multiple live TerminalVibe instances found and none hosts this process." }.into()); }
    };
    *c = Some(found.clone());
    Ok(found)
}
pub fn file() -> Res<String> { app(false).map(|a| show(&a.file)) }
/// `Err((e, true))`: the app wasn't there, or went away.
fn once(a: &App, method: &str, p: &Value, secs: u64) -> Result<Value, (String, bool)> {
    static HTTP: LazyLock<ureq::Agent> = LazyLock::new(|| ureq::Agent::config_builder().proxy(None).http_status_as_error(false).build().new_agent());
    let gone = |e: ureq::Error| match &e { ureq::Error::Timeout(_) => ("Browser request timed out".to_owned(), false), ureq::Error::Io(i) => (i.to_string(), matches!(i.kind(), std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::ConnectionReset)), e => (e.to_string(), false) };
    let mut r = HTTP.post(&a.url).config().timeout_global(Some(Duration::from_secs(secs))).build().header("Authorization", format!("Bearer {}", a.token)).header("Content-Type", "application/json").send(json!({ "method": method, "params": p }).to_string()).map_err(gone)?;
    let ok = r.status().is_success();
    let mut b = vec![];
    std::io::Read::read_to_end(&mut r.body_mut().as_reader(), &mut b).map_err(|e| (e.to_string(), false))?;
    let mut v: Value = serde_json::from_slice(&b).map_err(|e| (e.to_string(), false))?;
    if truthy(&v["error"]) || !ok { return Err((if truthy(&v["error"]) { text(&v["error"]) } else { format!("HTTP {}", r.status().as_u16()) }, false)); }
    Ok(v["result"].take())
}
/// The app's process, and its DevTools port when it has one.
pub fn cdp() -> (Option<i32>, Option<u16>) { app(false).map_or((None, None), |a| (a.pid, a.cdp)) }
pub fn call(method: &str, mut p: Value) -> Res<Value> {
    super::view::prepare(method, &mut p)?;
    // Nothing that was sent already is ever sent again by the other driver.
    if super::harness::available(method) { match super::harness::call(method, &p) { Ok(v) => return Ok(v), Err(e) if !e.early => return Err(e.message), Err(_) => {} } }
    send(method, p)
}
/// Always the app's own way.
pub fn rpc(method: &str, mut p: Value) -> Res<Value> { super::view::prepare(method, &mut p)?; send(method, p) }
fn send(method: &str, p: Value) -> Res<Value> {
    let set = |k: &str| truthy(&p[k]);
    let long = match method { "screenshot" | "evaluate" | "run" => true, "act" => p["steps"].is_array() || ["waitFor", "drag", "type", "upload"].iter().any(|a| p["action"] == *a), "navigate" => set("wait") || set("read") || set("screenshot"), _ => false };
    let secs = if long { 95 } else { 20 };
    match once(&app(false)?, method, &p, secs) { Err((_, true)) => once(&app(true)?, method, &p, secs), r => r }.map_err(|e| e.0)
}
/// No second try, unlike the browser calls: the command may have run already.
pub fn secret(method: &str, p: &Value) -> Res<Value> { once(&app(true)?, method, p, 310).map_err(|e| e.0) }
