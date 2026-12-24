//! TerminalVibe's MCP server for chat agents (`terminalvibe mcp-tools`): subagents, the browser beside the chat, secrets,
//! and the guides to panes and to UI in the chat. One JSON message per line on stdin and stdout.
pub mod control;
pub mod harness;
pub mod models;
pub mod runs;
pub mod scene;
pub mod view;
use crate::chat::tools;
use crate::transcript::{first, iso, text, truthy};
use crate::util::*;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};

const BROWSER_BRIEF: &str = include_str!("../../data/agents/browser-brief.md");
fn data_dir() -> PathBuf { env_var("TERMINALVIBE_DATA_DIR").map_or_else(config_dir, Into::into) }
/// The chat's folder.
fn cwd() -> String { env_var("TERMINALVIBE_DELEGATE_CWD").unwrap_or_else(|| show(&std::env::current_dir().unwrap_or_default())) }
/// Started for delegate_task browser:true: the browser tools and nothing else.
fn browser_only() -> bool { env_var("TERMINALVIBE_BROWSER_ONLY").as_deref() == Some("1") }
/// The chat's permission pick right now (the app rewrites the file when it changes), else the one at the start.
fn access() -> &'static str {
    let known = |a: &str| ["full", "read-only", "edits"].into_iter().find(|k| *k == a.trim());
    env_var("TERMINALVIBE_DELEGATE_ACCESS_FILE").and_then(|f| known(&std::fs::read_to_string(f).ok()?)).or_else(|| known(&env_var("TERMINALVIBE_DELEGATE_ACCESS")?)).unwrap_or("read-only")
}
fn send(v: Value) {
    let mut m = json!({ "jsonrpc": "2.0" });
    for (k, x) in v.as_object().unwrap() { m[k] = x.clone(); }
    let mut o = std::io::stdout().lock();
    let _ = o.write_all(format!("{m}\n").as_bytes()).and_then(|_| o.flush());
}
fn said(t: impl Into<String>, error: bool) -> Value { json!({ "content": [{ "type": "text", "text": t.into() }], "isError": error }) }

// ── The browser beside the chat ──
fn read_scene(a: &Value, r: &Value) -> Option<Value> {
    let mut p = json!({ "paneId": first(&[&r["paneId"], &a["paneId"]]), "expression": scene::EXPR, "timeoutMs": 5000 });
    if p["paneId"].is_null() { p.as_object_mut().unwrap().shift_remove("paneId"); }
    if truthy(&a["tabId"]) { p["tabId"] = a["tabId"].clone(); }
    control::rpc("evaluate", p).ok().map(|mut r| r["value"].take()).filter(|v| v["elements"].is_array()) // no scene to check: never fail the call itself
}
fn refuse_drawing(a: &Value) -> Option<Value> {
    let own = [a.clone()];
    let steps = [&a["steps"], &a["actions"]].into_iter().find(|s| truthy(s)).map_or(Some(&own[..]), |s| s.as_array().map(|l| &l[..]))?;
    if a["allowOverlap"] == true || a["dryRun"] == true || !steps.iter().any(|s| s["action"] == "drag") { return None; }
    let s = read_scene(a, &Value::Null)?;
    let why = scene::preflight(steps, &s)?;
    Some(json!({ "ok": false, "acted": false, "refused": true, "reason": format!("Nothing was sent. {why}"), "drawing": scene::describe(&s) }))
}
fn with_drawing(a: &Value, r: Value) -> Value {
    if !r["url"].as_str().is_some_and(|u| u.to_lowercase().contains("excalidraw")) { return r; }
    let Some(s) = read_scene(a, &r).filter(|s| s["elements"].as_array().is_some_and(|e| !e.is_empty())) else { return r };
    let d = scene::describe(&s);
    let n = d["problems"].as_array().map_or(0, Vec::len);
    let (mut o, mut drawing) = (Map::new(), Map::new());
    let bad = n > 0 && a["allowOverlap"] != true;
    if bad { drawing.insert("mustFix".into(), format!("{n} problem(s) below. The drawing is NOT done: fix each one and do not report success until problems is empty.").into()); }
    drawing.extend(d);
    o.insert("drawing".into(), drawing.into());
    let Value::Object(r) = r else { unreachable!() };
    o.extend(r);
    if bad && truthy(&a["finish"]) { o.insert("ok".into(), false.into()); if !o.get("reason").is_some_and(truthy) { o.insert("reason".into(), "The drawing still has problems (drawing.problems)".into()); } }
    o.into()
}
/// A screenshot also lands on disk (where the chat's pasted images live), so that the chat can show it under the call.
fn save_image(data: &str, mime: &str, pane: &str) -> Option<String> {
    let ext = match mime { "image/jpeg" => "jpg", "image/gif" => "gif", "image/webp" => "webp", _ => "png" };
    let mut d = data_dir();
    if re!(r"^[\w-]{1,64}$").is_match(pane) { d = d.join("threads").join(pane); }
    let f = d.join("images").join(format!("screenshot-{}-{}.{ext}", iso(now_ms() as f64).replace([':', '.'], "-"), hex(&random_bytes::<3>())));
    std::fs::create_dir_all(f.parent()?).ok()?;
    std::fs::write(&f, unb64(data)?).ok()?;
    Some(show(&f))
}
fn browser(tool: &str, given: &Value) -> Res<Value> {
    let mut a = if given.is_object() { given.clone() } else { json!({}) };
    // A URL says where to go; an action filled in beside it would win and go somewhere else.
    if tool == "navigate" && truthy(&a["url"]) && truthy(&a["action"]) { a.as_object_mut().unwrap().shift_remove("action"); }
    if tool == "act" {
        // A comment without a place is only a remark: not worth failing the whole call.
        for k in ["steps", "actions"] {
            let Some(l) = a[k].as_array() else { continue };
            let kept: Vec<Value> = l.iter().filter(|s| s["action"] != "comment" || s["target"].as_object().is_some_and(|t| !t.is_empty()) || s["x"].is_number()).cloned().collect();
            if !kept.is_empty() || truthy(&a["finish"]) { a[k] = kept.into(); }
        }
        let none = |v: &Value| v.as_array().is_none_or(Vec::is_empty);
        if a["finish"] == true && !truthy(&a["action"]) && none(&a["steps"]) && none(&a["actions"]) { let o = a.as_object_mut().unwrap(); o.shift_remove("steps"); o.shift_remove("actions"); o.insert("action".into(), "release".into()); } // finish:true on its own is a whole call
    }
    let show_it = tool == "screenshot" && a["show"] == true;
    if tool == "screenshot" { a.as_object_mut().unwrap().shift_remove("show"); }
    // The page's own parser turns statements into what it takes: see prepareCode in bridge.js.
    if tool == "evaluate" || (tool == "run" && a.get("code").is_some()) { a["script"] = true.into(); }
    if let Some(r) = if tool == "act" { refuse_drawing(&a) } else { None } { return Ok(said(r.to_string(), false)); }
    let raw = control::call(tool, a.clone())?;
    let none = Value::Null;
    let mut r = if a["verbose"] == true { raw } else { view::result(tool, raw, if tool == "read" { &a } else { a.get("read").unwrap_or(&none) }) };
    if matches!(tool, "act" | "screenshot") { r = with_drawing(&a, r); }
    r = view::tip(tool, &a, view::lean(tool, &a, r));
    let picture = |mut m: Map<String, Value>| -> Option<(String, String, Map<String, Value>)> { let (d, t) = (m.shift_remove("data")?, m.shift_remove("mimeType")?); Some((d.as_str()?.into(), t.as_str()?.into(), m)) };
    let reply = |d: &str, t: &str, meta: &Value| json!({ "content": [{ "type": "image", "data": d, "mimeType": t }, { "type": "text", "text": meta.to_string() }], "isError": false });
    if tool == "screenshot" {
        if let Some((d, t, mut m)) = r.as_object().cloned().and_then(picture) {
            let pane = [m.shift_remove("paneId").unwrap_or_default(), given["paneId"].clone()].iter().find(|p| truthy(p)).map(text).unwrap_or_default();
            for k in ["type", "via"] { m.shift_remove(k); }
            let mut m = Value::from(m);
            if let Some(c) = view::click_at(&m) { m["clickAt"] = c.into(); }
            if given["save"] != false || show_it { if let Some(f) = save_image(&d, &t, &pane) { m["savedTo"] = f.into(); if show_it { m["show"] = true.into(); } } }
            return Ok(reply(&d, &t, &m));
        }
    }
    if matches!(tool, "act" | "navigate" | "run") {
        if let Some((d, t, mut m)) = r["screenshot"].as_object().cloned().and_then(picture) {
            if given["screenshot"]["save"] == true { if let Some(f) = save_image(&d, &t, &Some(text(&given["paneId"])).filter(|p| !p.is_empty()).or_else(|| env_var("TERMINALVIBE_PANE_ID")).unwrap_or_default()) { m.insert("savedTo".into(), f.into()); } }
            r["screenshot"] = m.into();
            return Ok(reply(&d, &t, &r));
        }
    }
    Ok(said(r.to_string(), false))
}

// ── Secrets ──
fn secret(name: &str, a: &Value) -> Res<Value> {
    // The pane is always this chat's own: secrets are scoped to it.
    let pane = env_var("TERMINALVIBE_PANE_ID").ok_or_else(|| format!("{name} needs a TerminalVibe chat or terminal (TERMINALVIBE_PANE_ID is not set)"))?;
    let mut a = if a.is_object() { a.clone() } else { json!({}) };
    let run = name == "run_with_secret";
    if run {
        // The app runs the command, outside the agent's sandbox, and only Claude Code asks the user before an MCP call.
        let may = access();
        if may != "full" && !(may == "edits" && env_var("TERMINALVIBE_DELEGATE_HARNESS").as_deref() == Some("claude")) {
            return Err(format!("This chat's permission mode does not let run_with_secret run commands. {}", crate::skills::folder().map_or("Ask the user to switch it to full access.".into(), |d| format!("Run it with your own shell tool instead, so the user can approve it: node {} secret-exec '{{\"secrets\":[\"NAME\"],\"argv\":[\"program\",\"arg\"]}}'", json!(d.join("scripts/tv.js"))))));
        }
        if a["cwd"].is_null() { a["cwd"] = cwd().into(); }
    }
    a["paneId"] = pane.into();
    control::secret(if run { "secret-exec" } else { "secret-request" }, &a)
}

// ── Messages ──
/// Calls in progress that Stop ends: request id → how.
static BUSY: LazyLock<Mutex<HashMap<String, Arc<dyn Fn() + Send + Sync>>>> = LazyLock::new(Default::default);
fn delegate(id: &Value, a: &Value) -> Value {
    let run = match runs::delegate(a, id) { Ok(r) => r, Err(e) => return said(format!("The subagent failed: {e}"), true) };
    let (short, name) = (run.short(), runs::title(a["harness"].as_str().unwrap_or("")).to_owned());
    let (r, k) = (run.clone(), id.to_string());
    BUSY.lock().unwrap().insert(k.clone(), Arc::new(move || r.cancel()));
    // In the background: answered now with the run's id. It goes on in this server and can be asked about.
    if a["background"] == true {
        let (r, k) = (run.clone(), k);
        std::thread::spawn(move || { r.wait(None); BUSY.lock().unwrap().remove(&k); });
        let s = run.get("sessionId");
        return said(format!("[terminalvibe subagent {short} started]\n{name} subagent {short} is running in the background{}. Check it with subagent_status, fetch its report with get_subagent_result (wait:true blocks until done), stop it with cancel_subagent, or list every run with list_subagents.", if truthy(&s) { format!(" (session {})", text(&s)) } else { String::new() }), false);
    }
    let r = run.wait(None).unwrap_or_default();
    BUSY.lock().unwrap().remove(&k);
    // The run's id rides on the session's line, or at the end when there is none, so that it can be asked about later.
    let bad = truthy(&r["error"]);
    let body = if bad { format!("The subagent failed: {}", text(&r["error"])) } else { text(&r["report"]) };
    said(if truthy(&r["sessionId"]) { format!("[{name} session {} · run {short}]\n{body}", text(&r["sessionId"])) } else { format!("{body}\n[terminalvibe subagent {short} · {}]", text(&r["status"])) }, bad)
}
fn call(id: &Value, p: &Value) -> Option<Value> {
    let (name, none) = (p["name"].as_str().unwrap_or(""), json!({}));
    let a = if truthy(&p["arguments"]) { &p["arguments"] } else { &none };
    let answer = |r: Res<Value>| Some(r.unwrap_or_else(|e| said(e, true)));
    let tool = match name { "browser_navigate" => "navigate", "browser_read" => "read", "browser_act" => "act", "browser_evaluate" => "evaluate", "browser_run" => "run", "browser_screenshot" => "screenshot", "browser_close_tab" => "closeTab", _ => "" };
    if !tool.is_empty() {
        // Stop lets go of held keys and buttons instead of finishing the batch.
        let (k, pane) = (id.to_string(), Some(text(&a["paneId"])).filter(|p| !p.is_empty()).or_else(|| env_var("TERMINALVIBE_PANE_ID")));
        let stops = matches!(tool, "act" | "run") && pane.is_some();
        if stops { BUSY.lock().unwrap().insert(k.clone(), Arc::new(move || { let _ = control::call("actAbort", json!({ "paneId": pane })); })); }
        let r = browser(tool, a);
        if stops { BUSY.lock().unwrap().remove(&k); }
        return answer(r);
    }
    let pair = |r: (String, bool)| Some(said(r.0, r.1));
    match name {
        "request_secret" | "run_with_secret" if !browser_only() => answer(secret(name, a).map(|r| said(r.to_string(), false))),
        "list_models" => Some(models::list_text(&a["harness"]).map_or_else(|| said("harness must be one of: codex, claude, opencode (or omitted for all)", true), |t| said(t, false))),
        "list_subagents" => Some(said(runs::list(a), false)),
        "subagent_status" | "get_subagent_result" | "cancel_subagent" => match runs::find(&a["id"]) { Err(e) => Some(said(e, true)), Ok(r) => match name { "subagent_status" => Some(said(runs::status(&r), false)), "cancel_subagent" => pair(runs::cancel(&r)), _ => pair(runs::result(&r, a)) } },
        "openui_guide" => Some(json!({ "content": [{ "type": "text", "text": tools::GUIDE }] })),
        "orchestration_guide" => Some(tools::guide().map_or_else(|| said("The TerminalVibe orchestration skill is not available in this build.", true), |t| said(t, false))),
        "delegate_task" => Some(delegate(id, a)),
        _ => None,
    }
}
fn tool_list() -> Vec<Value> {
    let own = env_var("TERMINALVIBE_DELEGATE_HARNESS").unwrap_or_default();
    if browser_only() { return tools::list("", false).into_iter().filter(|t| text(&t["name"]).starts_with("browser_")).collect(); }
    let guide = crate::skills::folder().is_some();
    tools::list(&own, access() == "read-only").into_iter().filter(|t| guide || t["name"] != "orchestration_guide").collect()
}
fn handle(m: Value) {
    let (id, p) = (m.get("id").cloned(), &m["params"]);
    let method = m["method"].as_str().unwrap_or("");
    // The agent stopped the call (the user pressed Stop): stop its subagent.
    if method == "notifications/cancelled" {
        let f = BUSY.lock().unwrap().remove(&p["requestId"].to_string());
        if let Some(f) = f { std::thread::spawn(move || f()); }
        return;
    }
    let Some(id) = id else { return }; // other notifications
    let answer = |r: Value| send(json!({ "id": id, "result": r }));
    match method {
        "initialize" => {
            let says = if browser_only() { String::new() } else { format!("{}{}", if crate::skills::folder().is_some() { format!("{}\n\n", tools::INSTRUCTIONS) } else { String::new() }, tools::BRIEF) };
            answer(json!({ "protocolVersion": if truthy(&p["protocolVersion"]) { p["protocolVersion"].clone() } else { "2025-06-18".into() }, "capabilities": { "tools": {} }, "serverInfo": { "name": "terminalvibe", "version": "1.0.0" }, "instructions": says }));
        }
        "ping" => answer(json!({})),
        "tools/list" => answer(json!({ "tools": tool_list() })),
        "tools/call" => { let p = p.clone(); std::thread::spawn(move || send(match call(&id, &p) { Some(r) => json!({ "id": id, "result": r }), None => json!({ "id": id, "error": { "code": -32602, "message": format!("Unknown tool: {}", text(&p["name"])) } }) })); }
        _ => send(json!({ "id": id, "error": { "code": -32601, "message": format!("Method not found: {method}") } })),
    }
}
/// The agent went away: its subagents go too.
fn quit() -> ! { std::thread::spawn(|| { std::thread::sleep(std::time::Duration::from_secs(3)); crate::sys::leave() }); runs::cancel_all(); harness::stop(); std::thread::sleep(std::time::Duration::from_millis(200)); std::process::exit(0) } // time for what is on its way, such as letting go of held keys
pub fn serve() {
    // Before any other thread, so that all of them leave these signals to this one.
    let stop = crate::sys::Stop::new();
    std::thread::spawn(move || { stop.wait(); quit() });
    std::thread::spawn(runs::clean);
    for l in std::io::stdin().lock().split(b'\n').map_while(Result::ok) { if let Ok(m) = serde_json::from_slice::<Value>(&l) { if m.is_object() { handle(m); } } }
    quit()
}
