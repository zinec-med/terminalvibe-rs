//! Subagents: delegate_task runs one on a harness, headless, in the chat's folder. A file per run
//! (~/.terminalvibe/subagents) tells the chat which session it is, and lets it be asked about after this process is gone.
use crate::sys::libc;
use super::{access, models, BROWSER_BRIEF};
use crate::chat::{signal_name, spawn_group, Exit, Proc};
use crate::pilot::{Brain, How, Pilot};
use crate::transcript::{cut, first, iso, short as clip, text, truthy};
use crate::util::*;
use crate::{procs, providers, threads};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{atomic::{AtomicBool, AtomicU64, Ordering::SeqCst}, Arc, Condvar, LazyLock, Mutex};
use std::time::Duration;

pub const HARNESSES: [(&str, &str); 3] = [("codex", "Codex"), ("claude", "Claude Code"), ("opencode", "OpenCode")];
pub fn title(h: &str) -> &str { HARNESSES.iter().find(|x| x.0 == h).map_or(h, |x| x.1) }
fn dir() -> PathBuf { super::data_dir().join("subagents") }
fn stop_file(id: &str) -> PathBuf { dir().join(format!("{id}.stop")) }
fn short_id(id: &str) -> String { id.split('.').take(2).collect::<Vec<_>>().join(".") }

/// One run of this server's, kept after it ends so that its result can still be asked for.
pub struct Run { pub id: String, file: PathBuf, pub state: Mutex<Value>, saving: AtomicBool, saved: AtomicU64, stop: Mutex<Option<Box<dyn Fn() + Send>>>, over: Mutex<Option<Value>>, bell: Condvar }
static LIVE: LazyLock<Mutex<Vec<Arc<Run>>>> = LazyLock::new(Default::default);
impl Run {
    pub fn short(&self) -> String { short_id(&self.id) }
    pub fn get(&self, k: &str) -> Value { self.state.lock().unwrap()[k].clone() }
    fn set(&self, new: Value) { let mut s = self.state.lock().unwrap(); for (k, v) in new.as_object().unwrap() { s[k] = v.clone(); } }
    fn save(&self) { self.saved.store(now_ms(), SeqCst); let t = self.state.lock().unwrap().to_string(); let _ = std::fs::write(&self.file, &t).or_else(|_| { std::fs::create_dir_all(dir())?; std::fs::write(&self.file, &t) }); }
    /// What it is doing, for the chat's Background tray. Written at most once a second.
    fn step(self: &Arc<Self>, t: &str) {
        let t = clip(&crate::transcript::flat(cut(t, 4000)), 160);
        { let mut s = self.state.lock().unwrap(); if t.is_empty() || s["last"] == *t || s["status"] != "running" { return; } s["last"] = t.into(); }
        if self.saving.swap(true, SeqCst) { return; }
        let me = self.clone();
        std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(1000u64.saturating_sub(now_ms().saturating_sub(me.saved.load(SeqCst))))); me.saving.store(false, SeqCst); if me.get("status") == "running" { me.save(); } });
    }
    /// Its end, once: later ones don't count. `out` goes to whoever waits.
    fn finish(&self, error: Option<String>, status: &str, report: &str) {
        let mut o = self.over.lock().unwrap();
        if o.is_some() { return; }
        let (mut error, mut status) = (error, status);
        if std::fs::remove_file(stop_file(&self.id)).is_ok() { (error, status) = (Some("Stopped by the user".into()), "stopped"); } // Stop pressed in the chat
        let report = if report.is_empty() { "(no reply)" } else { report };
        self.set(json!({ "status": status, "endedAt": now_ms(), "error": error, "report": if error.is_some() { Value::Null } else { cut(report, 64000).into() } }));
        self.save();
        *o = Some(match error { Some(e) => json!({ "error": e, "sessionId": self.get("sessionId"), "status": status }), None => json!({ "report": report, "sessionId": self.get("sessionId"), "status": status }) });
        *self.stop.lock().unwrap() = None;
        self.bell.notify_all();
    }
    pub fn wait(&self, max: Option<Duration>) -> Option<Value> {
        let o = self.over.lock().unwrap();
        match max { None => self.bell.wait_while(o, |o| o.is_none()).unwrap().clone(), Some(d) => self.bell.wait_timeout_while(o, d, |o| o.is_none()).unwrap().0.clone() }
    }
    pub fn cancel(&self) { if let Some(f) = self.stop.lock().unwrap().take() { f(); } self.finish(Some("Stopped".into()), "stopped", ""); }
}
/// The agent went away: its subagents go too.
pub fn cancel_all() { for r in LIVE.lock().unwrap().iter() { if r.get("status") == "running" { r.cancel(); } } }

// ── Every run: this server's and other chats' ──
#[derive(Clone)]
pub struct Row { id: String, state: Value, live: Option<Arc<Run>> }
impl Row {
    fn status(&self) -> &str { match self.state["status"].as_str().unwrap_or("") { "running" if self.live.is_none() && self.state["pid"].as_i64().is_some_and(|p| p > 0 && !procs::alive(p as i32)) => "stopped", s => s } }
    fn label(&self) -> String { ["description", "promptHead"].iter().map(|k| text(&self.state[*k])).find(|t| !t.is_empty()).unwrap_or("subagent".into()) }
    fn harness(&self) -> String { let h = self.state["harness"].as_str().unwrap_or(""); title(h).into() }
    fn session(&self) -> Option<&str> { self.state["sessionId"].as_str().filter(|s| !s.is_empty()) }
    fn at(&self, k: &str) -> Option<f64> { self.state[k].as_f64().filter(|t| *t > 0.0) }
}
fn all() -> Vec<Row> {
    let mut l: Vec<Row> = std::fs::read_dir(dir()).into_iter().flatten().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "json")).filter_map(|f| {
        let state: Value = serde_json::from_slice(&std::fs::read(f.path()).ok()?).ok()?;
        let id = Some(text(&state["id"])).filter(|i| !i.is_empty()).unwrap_or_else(|| f.path().file_stem().unwrap().to_string_lossy().into());
        truthy(&state["harness"]).then_some(Row { id, state, live: None })
    }).collect();
    for r in LIVE.lock().unwrap().iter() { let row = Row { id: r.id.clone(), state: r.state.lock().unwrap().clone(), live: Some(r.clone()) }; match l.iter_mut().find(|x| x.id == r.id) { Some(x) => *x = row, None => l.push(row) } }
    l
}
fn duration(ms: f64) -> String { let s = (ms / 1000.0).round().max(0.0) as u64; if s < 60 { format!("{s}s") } else if s < 3600 { format!("{}m {}s", s / 60, s % 60) } else { format!("{}h {}m", s / 3600, s / 60 % 60) } }
fn now() -> f64 { now_ms() as f64 }
/// One run by full or short id, id prefix, or session id (or a session prefix of at least four characters).
pub fn find(q: &Value) -> Res<Row> {
    let q = text(q).trim().to_owned();
    if q.is_empty() { return Err("id is required: pass a run id from delegate_task or list_subagents (a session id works too).".into()); }
    let l = all();
    let mut hits: Vec<&Row> = l.iter().filter(|r| r.id == q || short_id(&r.id) == q || r.session() == Some(&q)).collect();
    if hits.is_empty() { hits = l.iter().filter(|r| r.id.starts_with(&q) || (q.chars().count() >= 4 && r.session().is_some_and(|s| s.starts_with(&q)))).collect(); }
    match hits[..] { [r] => Ok(r.clone()), [] => Err(format!("No subagent run matches \"{q}\". Call list_subagents for the current runs.")), _ => Err(format!("\"{q}\" matches several subagents: {}. Pass a full run id.", hits.iter().map(|r| short_id(&r.id)).collect::<Vec<_>>().join(", "))) }
}
pub fn list(a: &Value) -> String {
    let want = a["status"].as_str().filter(|s| !s.is_empty());
    if (truthy(&a["status"]) && want.is_none()) || want.is_some_and(|w| !["running", "completed", "failed", "stopped"].contains(&w)) { return "status must be one of: running, completed, failed, stopped.".into(); }
    let cap = a["limit"].as_f64().filter(|n| *n != 0.0).unwrap_or(20.0).clamp(1.0, 100.0) as usize;
    let mut l: Vec<Row> = all().into_iter().filter(|r| want.is_none_or(|w| r.status() == w)).collect();
    l.sort_by(|a, b| (a.status() != "running").cmp(&(b.status() != "running")).then(b.at("startedAt").unwrap_or(0.0).total_cmp(&a.at("startedAt").unwrap_or(0.0))));
    if l.is_empty() { return "No subagents yet: delegate_task runs show up here while they run and after they finish.".into(); }
    let rows: Vec<String> = l.iter().take(cap).map(|r| {
        let (st, began) = (&r.state, r.at("startedAt"));
        let since = began.map_or("unknown".into(), iso);
        let timing = match r.at("endedAt") { Some(e) => format!("started {since}, took {}", duration(e - began.unwrap_or(e))), None => format!("running since {since} ({})", duration(now() - began.unwrap_or_else(now))) };
        format!("- {} · {}{} · {} · {timing}{} — \"{}\"", short_id(&r.id), r.harness(), if truthy(&st["model"]) { format!(" ({})", text(&st["model"])) } else { String::new() }, r.status(), r.session().map(|s| format!(" · session {s}")).unwrap_or_default(), clip(&r.label(), 120))
    }).collect();
    format!("Subagents (run id · harness · status · timing · task). Ask about one with subagent_status, fetch its report with get_subagent_result, stop it with cancel_subagent:\n{}", rows.join("\n"))
}
pub fn status(r: &Row) -> String {
    let st = &r.state;
    let mut l = vec![format!("Run {}", r.id), format!("Harness: {}{}", r.harness(), if truthy(&st["model"]) { format!(", model {}", text(&st["model"])) } else { String::new() }), format!("Status: {}", r.status()),
        r.at("startedAt").map_or("Started: unknown".into(), |s| format!("Started: {}{}", iso(s), r.at("endedAt").map_or_else(|| format!(" ({} so far)", duration(now() - s)), |e| format!(", ended {} (took {})", iso(e), duration(e - s))))),
        r.session().map_or("Session: not started yet".into(), |s| format!("Session: {s} (shown as a subagent thread in the chat)")), format!("Task: {}", r.label())];
    if truthy(&st["promptHead"]) { l.push(format!("Prompt: {}", text(&st["promptHead"]))); }
    if r.status() == "failed" && truthy(&st["error"]) { l.push(format!("Error: {}", text(&st["error"]))); }
    if r.live.is_some() && r.status() == "running" { l.push("Live in this chat session: get_subagent_result with wait:true blocks until it finishes.".into()); }
    l.join("\n")
}
/// A finished run's report, or why it failed. A running one says so, unless `wait`.
pub fn result(r: &Row, a: &Value) -> (String, bool) {
    let mut r = r.clone();
    if let Some(live) = r.live.clone().filter(|_| r.state["status"] == "running") {
        let id = short_id(&r.id);
        if !truthy(&a["wait"]) { return (format!("Subagent {id} is still running ({}). Call again with wait:true to block until it finishes, or subagent_status to check progress.", duration(now() - r.at("startedAt").unwrap_or_else(now))), false); }
        let cap = a["timeoutMs"].as_f64().filter(|n| *n != 0.0).unwrap_or(600000.0).clamp(1000.0, 1800000.0);
        if live.wait(Some(Duration::from_millis(cap as u64))).is_none() { return (format!("Subagent {id} is still running after {}; it was not stopped. Check subagent_status, or call get_subagent_result again with wait:true.", duration(cap)), false); }
        r.state = live.state.lock().unwrap().clone();
    }
    let (id, s) = (short_id(&r.id), r.session().map(|s| format!(" (session {s})")).unwrap_or_default());
    match r.status() {
        "running" => (format!("Subagent {id} is still running in another chat session{s}; its report lands in that chat. Its live thread is openable there."), false),
        "failed" => (format!("The subagent failed: {}", Some(text(&r.state["error"])).filter(|e| !e.is_empty()).unwrap_or("failed".into())), true),
        "stopped" => ("The subagent failed: Stopped".into(), true),
        _ => match r.state["report"].as_str().filter(|t| !t.is_empty()) { Some(t) => (t.into(), false), None => (format!("Subagent {id} completed{s}, but no report was stored for it (it finished before reports were kept). Ask its own thread for the outcome."), false) },
    }
}
pub fn cancel(r: &Row) -> (String, bool) {
    let id = short_id(&r.id);
    let Some(live) = r.live.as_ref().filter(|_| r.state["status"] == "running") else {
        return if r.status() == "running" { (format!("Subagent {id} is running in another chat session, so it cannot be cancelled from here; stop it there (its chat's Stop)."), true) } else { (format!("Subagent {id} already finished ({}); nothing to cancel.", r.status()), false) };
    };
    live.cancel();
    (format!("Stopped subagent {id} ({}{}).", r.harness(), r.session().map(|s| format!(", session {s}")).unwrap_or_default()), false)
}

// ── The chat's Background tray ──
/// The background runs a chat has going, oldest first.
pub fn of_chat(pane: &str) -> Value {
    static SETTLED: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Default::default); // files that can't change any more
    let mut done = SETTLED.lock().unwrap();
    let mut l: Vec<Value> = std::fs::read_dir(dir()).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).filter_map(|p| {
        if done.contains(&p) { return None; }
        let s: Value = serde_json::from_slice(&std::fs::read(&p).ok()?).ok()?; // being written: next time
        let pid = s["pid"].as_i64().filter(|p| *p > 0);
        if s["status"] != "running" || !pid.is_some_and(|p| procs::alive(p as i32)) { if pid.is_some() || s["status"] != "running" { done.insert(p); } return None; }
        (truthy(&s["background"]) && s["pane"] == *pane).then(|| json!({ "id": s["id"], "harness": s["harness"], "sessionId": s["sessionId"], "model": s["model"], "description": first(&[&s["description"], &s["promptHead"]]).unwrap_or("Subagent".into()), "last": s["last"], "startedAt": s["startedAt"], "pid": pid }))
    }).collect();
    l.sort_by(|a, b| a["startedAt"].as_f64().unwrap_or(0.0).total_cmp(&b["startedAt"].as_f64().unwrap_or(0.0)));
    l.into()
}
/// Stop from the chat. The run belongs to the agent's own server: the note tells it that this was the user, not a crash.
pub fn stop(pane: &str, id: &str) -> bool {
    let l = of_chat(pane);
    let Some(pid) = l.as_array().and_then(|l| l.iter().find(|r| r["id"] == *id)).and_then(|r| r["pid"].as_i64()) else { return false };
    let _ = std::fs::write(stop_file(id), "");
    unsafe { if libc::kill(-pid as i32, libc::SIGTERM) != 0 { libc::kill(pid as i32, libc::SIGTERM); } }
    true
}

// ── Starting one ──
fn child_args(h: &str, prompt: &str, model: Option<&str>, access: &str) -> Vec<String> {
    let mut a: Vec<String> = match h {
        // exec never asks: the parent's permissions pick the sandbox. "-": the prompt comes on stdin.
        "codex" => { let mut a = vec!["exec", "--json", "--skip-git-repo-check"]; if access == "full" { a.push("--dangerously-bypass-approvals-and-sandbox") } else { a.extend(["-s", if access == "read-only" { "read-only" } else { "workspace-write" }]) } a }
        "opencode" => vec!["run", "--format", "json"],
        _ => vec!["-p", "--output-format", "stream-json", "--verbose", "--permission-mode", match access { "full" => "bypassPermissions", "read-only" => "plan", _ => "acceptEdits" }],
    }.into_iter().map(Into::into).collect();
    if let Some(m) = model { a.extend([if h == "claude" { "--model" } else { "-m" }.into(), m.into()]); }
    match h {
        "codex" => a.push("-".into()),
        "opencode" => {
            match access { "full" => a.push("--auto".into()), "read-only" => a.extend(["--agent".into(), "plan".into()]), _ => {} }
            a.push(if prompt.starts_with('-') { format!(" {prompt}") } else { prompt.into() }); // not to be read as a flag
        }
        _ => {}
    }
    a
}
/// browser:true: the browser tools and nothing else, in an empty folder, with hardly any context: every call is fast.
fn browser_args(h: &str, prompt: &str, model: Option<&str>, control: &str) -> (Vec<String>, Env) {
    let (cmd, args) = (crate::chat::tools::server(), json!(["mcp-tools"]));
    let mut env = Map::from_iter([("TERMINALVIBE_BROWSER_ONLY".to_owned(), "1".into()), ("TERMINALVIBE_CONTROL_FILE".into(), control.into())]);
    for k in ["TERMINALVIBE_PANE_ID", "TERMINALVIBE_DATA_DIR"] { if let Some(v) = env_var(k) { env.insert(k.into(), v.into()); } }
    let model = |a: &mut Vec<String>, f: &str| if let Some(m) = model { a.extend([f.into(), m.into()]); };
    let list = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    match h {
        "codex" => {
            let mut a = list(&["exec", "--json", "--skip-git-repo-check", "-s", "read-only"]);
            for c in [format!("command={}", json!(cmd)), format!("args={args}"), format!("env={{{}}}", env.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(",")), "tool_timeout_sec=600".into(), "default_tools_approval_mode=\"approve\"".into()] { a.extend(["-c".into(), format!("mcp_servers.terminalvibe.{c}")]); }
            model(&mut a, "-m");
            a.push("-".into());
            (a, Env::new())
        }
        "opencode" => {
            // --standalone: the shared background service would not see this config. Its own tools stay on 'ask', where nobody
            // says yes: its free models refuse sessions whose tools were taken out.
            let conf = json!({ "mcp": { "terminalvibe": { "type": "local", "command": [cmd, "mcp-tools"], "environment": env, "enabled": true, "timeout": 600000, "codemode": false } }, "permission": { "*": "ask", "terminalvibe_*": "allow" } });
            let mut a = list(&["run", "--standalone", "--format", "json"]);
            model(&mut a, "-m");
            a.push(prompt.into());
            (a, [("OPENCODE_CONFIG_CONTENT".into(), conf.to_string())].into())
        }
        _ => {
            let mut a = list(&["-p", "--output-format", "stream-json", "--verbose", "--strict-mcp-config", "--mcp-config"]);
            a.push(json!({ "mcpServers": { "terminalvibe": { "type": "stdio", "command": cmd, "args": args, "env": env } } }).to_string());
            a.extend(list(&["--tools", "", "--allowedTools", "mcp__terminalvibe"]));
            model(&mut a, "--model");
            (a, [("ENABLE_TOOL_SEARCH".into(), "false".into())].into())
        }
    }
}
/// The harness's own settings (its env, its config folder) over the agent's env, read here so that no key passes through
/// another agent's env or command line.
pub fn child_env(h: &str) -> Env {
    let mut e = env();
    e.retain(|k, _| !k.starts_with("TERMINALVIBE_DELEGATE_"));
    let p = providers::load()[h].clone();
    for (k, v) in p["env"].as_object().into_iter().flatten() { if let Some(v) = v.as_str().filter(|_| re!(r"^[A-Za-z_]\w{0,127}$").is_match(k)) { e.insert(k.clone(), v.into()); } }
    // An OpenCode chat's config carries this server and its rules: a subagent has neither.
    if let Some(mut c) = e.get("OPENCODE_CONFIG_CONTENT").filter(|_| h == "opencode").and_then(|c| serde_json::from_str::<Value>(c).ok()) {
        if let Some(m) = c["mcp"].as_object_mut() { m.shift_remove("terminalvibe"); }
        if let Some(l) = c["instructions"].as_array_mut() { l.retain(|f| Path::new(&text(f)).file_name().is_none_or(|n| n != "opencode-rules.md")); }
        e.insert("OPENCODE_CONFIG_CONTENT".into(), c.to_string());
    }
    if let (Some(k), Some(d)) = (match h { "claude" => Some("CLAUDE_CONFIG_DIR"), "codex" => Some("CODEX_HOME"), _ => None }, p["configDir"].as_str().map(str::trim).filter(|d| !d.is_empty())) { e.insert(k.into(), show(&expand_home(d))); }
    e
}
/// The model the chat runs on right now.
fn chat_model(h: &str) -> Option<String> {
    let t = std::fs::read_to_string(Path::new(&env_var("TERMINALVIBE_DELEGATE_ACCESS_FILE")?).with_extension("model")).ok()?;
    let (own, m) = t.trim().split_once(' ')?;
    (own == h && !m.is_empty()).then(|| m.into())
}

/// What the child has said so far.
#[derive(Default)]
struct Heard { report: String, error: Option<String> }
fn step_of(name: &Value, i: &Value) -> String { format!("{} {}", if truthy(name) { text(name) } else { "tool".into() }, if i.is_string() { text(i) } else { ["command", "file_path", "filePath", "path", "pattern", "url", "query", "description"].iter().map(|k| text(&i[*k])).find(|t| !t.is_empty()).unwrap_or_default() }) }
fn hear(h: &str, e: &Value, run: &Arc<Run>, s: &mut Heard, prompt: &str) {
    let kind = e["type"].as_str().unwrap_or("");
    let session = |id: &Value| { run.set(json!({ "sessionId": id })); run.save(); };
    match h {
        "codex" => match kind {
            "thread.started" if truthy(&e["thread_id"]) => session(&e["thread_id"]),
            "item.completed" if e["item"]["type"] == "agent_message" && truthy(&e["item"]["text"]) => { s.report = text(&e["item"]["text"]); run.step(&s.report); }
            "item.started" => { let i = &e["item"]; run.step(&["command", "query", "tool"].iter().map(|k| text(&i[*k])).find(|t| !t.is_empty()).or_else(|| Some(format!("Edit {}", i["changes"][0]["path"].as_str()?))).unwrap_or_default()); }
            "turn.failed" | "error" => s.error = Some([&e["error"]["message"], &e["message"]].into_iter().find(|v| truthy(v)).map_or("Codex failed".into(), text)),
            _ => {}
        },
        "opencode" => {
            // OpenCode keeps no transcript we can read: the run is recorded the way its chats are, so its thread shows every
            // step. The prompt is stamped with the run's start: OpenCode's own messages older than the first line go before it.
            let record = |i: Value| { let sid = text(&run.get("sessionId")); if re!(r"^[\w-]{8,64}$").is_match(&sid) { crate::chat::acp::append_to(&super::data_dir().join("acp").join(format!("{sid}.jsonl")), i); } };
            if truthy(&e["sessionID"]) && !truthy(&run.get("sessionId")) { session(&e["sessionID"]); record(json!({ "ts": iso(run.get("startedAt").as_f64().unwrap_or(0.0)), "role": "user", "text": prompt })); }
            let (p, st) = (&e["part"], &e["part"]["state"]);
            let said = text(&p["text"]).trim().to_owned();
            match kind {
                "text" if !said.is_empty() => { record(json!({ "role": "assistant", "text": said })); run.step(&said); s.report = said; }
                "reasoning" if !said.is_empty() => record(json!({ "role": "thinking", "text": said })),
                "tool_use" if truthy(st) => {
                    let i = if st["input"].is_null() { json!({}) } else { st["input"].clone() };
                    run.step(&step_of(&p["tool"], &i));
                    let sum = std::iter::once(&st["title"]).chain(["command", "filePath", "path", "pattern", "url", "description"].iter().map(|k| &i[*k])).find(|v| truthy(v)).map(text).unwrap_or_default();
                    let mut r = json!({ "role": "tool", "name": if truthy(&p["tool"]) { text(&p["tool"]) } else { "tool".into() }, "summary": clip(&sum, 200), "detail": clip(&crate::chat::acp::pretty(&i), 4000) });
                    if st["status"] == "error" { r["error"] = true.into(); r["output"] = text(&st["error"]).into(); }
                    else { r["output"] = clip(&if st["output"].is_null() { st["content"].as_array().into_iter().flatten().map(|c| text(&c["text"])).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n") } else { text(&st["output"]) }, 64000).into(); }
                    record(r);
                }
                "error" => s.error = Some([&e["error"]["data"]["message"], &e["error"]["message"], &e["error"]["name"]].into_iter().find(|v| truthy(v)).map_or("OpenCode failed".into(), text)),
                _ => {}
            }
        }
        _ => match kind {
            "system" if e["subtype"] == "init" && truthy(&e["session_id"]) => session(&e["session_id"]),
            "assistant" if !truthy(&e["parent_tool_use_id"]) => for c in e["message"]["content"].as_array().into_iter().flatten() { run.step(&match c["type"].as_str() { Some("tool_use") => step_of(&c["name"], &c["input"]), Some("text") => text(&c["text"]), _ => String::new() }); },
            "result" => { s.report = text(&e["result"]); if truthy(&e["is_error"]) { s.error = Some([&e["result"], &e["subtype"]].into_iter().find(|v| truthy(v)).map_or("Claude Code failed".into(), text)); } }
            _ => {}
        },
    }
}
/// Start a subagent. Err: it can't be, and why.
pub fn delegate(a: &Value, request: &Value) -> Res<Arc<Run>> {
    let h = a["harness"].as_str().filter(|h| HARNESSES.iter().any(|x| x.0 == *h)).ok_or("harness must be one of: codex, claude, opencode")?;
    let prompt = a["prompt"].as_str().map(str::trim).filter(|p| !p.is_empty()).ok_or("prompt is required")?.to_owned();
    let asked = a["model"].as_str().map(str::trim).filter(|m| !m.is_empty()).map(str::to_owned);
    let (file, first) = models::launch(h).ok_or_else(|| format!("{} is not installed or is disabled in TerminalVibe (Settings > Providers)", title(h)))?;
    let browser = a["browser"] == true;
    let pane = env_var("TERMINALVIBE_PANE_ID");
    if browser && pane.is_none() { return Err("browser:true needs a TerminalVibe chat".into()); }
    let cwd = if browser { show(&super::data_dir().join("scratch/browser-task")) } else { super::cwd() };
    let mut model = asked.clone();
    if browser { let _ = std::fs::create_dir_all(&cwd); model = model.or_else(|| chat_model(h)); }
    if !Path::new(&cwd).exists() { return Err(format!("The project folder no longer exists: {cwd}")); }
    let mut env = child_env(h);
    // A wrong model is refused here, with the valid ones, instead of failing late inside the child.
    let mut checked = models::normalize(h, model.as_deref(), &env, &cwd)?;
    // None asked for, on the chat's own harness: the chat's model, as its built-in subagents would use.
    if model.is_none() { if let Some(Ok(m)) = chat_model(h).map(|m| models::normalize(h, Some(&m), &env, &cwd)) { checked = m; } }
    let started = now_ms();
    // One file per run: the same prompt delegated twice keeps two runs, matched to their calls by time.
    let id = format!("{}.{started}.{}.{}", threads::delegate_key(h, &prompt), std::process::id(), if request.is_null() { "0".into() } else { text(request).replace('/', "_") });
    let state = json!({ "id": id, "harness": h, "sessionId": null, "status": "running", "model": checked, "pid": null, "startedAt": started, "endedAt": null, "pane": pane, "background": a["background"] == true, "last": null,
        "description": Some(clip(text(&a["description"]).trim(), 200)).filter(|d| !d.is_empty()), "promptHead": clip(&re!(r"\s+").replace_all(&prompt, " "), 300), "report": null, "error": null });
    let run = Arc::new(Run { file: dir().join(format!("{id}.json")), id, state: Mutex::new(state), saving: Default::default(), saved: Default::default(), stop: Default::default(), over: Default::default(), bell: Condvar::new() });
    { let mut l = LIVE.lock().unwrap(); l.push(run.clone()); if l.len() > 100 { if let Some(i) = l.iter().position(|r| r.get("status") != "running") { l.remove(i); } } }
    if browser && h == "claude" {
        // A browser job on Claude Code goes to the pilot: one warm session that gets the page pushed, instead of an agent that
        // pays a tool call for every look. On the fastest model that gets everything right, whatever the chat runs on.
        let worker = checked.clone();
        let model = asked.is_some().then_some(checked.clone()).flatten().unwrap_or("sonnet".into());
        run.set(json!({ "model": model }));
        let mut env = env.clone();
        env.insert("PWD".into(), cwd.clone());
        let (me, how) = (run.clone(), How { bin: file.clone(), args: first.clone(), env, cwd: cwd.clone(), model, keep: true, ..Default::default() });
        let on = Arc::downgrade(&run);
        let brain = Brain::new(how, Some(Box::new(move |s| if let Some(r) = on.upgrade() { if r.get("sessionId") != *s { r.set(json!({ "sessionId": s })); r.save(); } })));
        let (on, steps) = (Arc::downgrade(&run), Arc::new(AtomicU64::new(0)));
        let count = steps.clone();
        let p = Arc::new(Pilot::new(Arc::new(|m, p| super::control::call(m, p)), brain.clone(), pane.clone().into(), Value::Null, Box::new(move |e| { if e["type"] == "step" { count.fetch_add(1, SeqCst); } if let (Some(r), Some(t)) = (on.upgrade(), e["text"].as_str()) { r.step(t); } })));
        brain.warm();
        run.set(json!({ "pid": brain.pid() }));
        let (q, b) = (p.clone(), brain.clone());
        *run.stop.lock().unwrap() = Some(Box::new(move || { q.stop(); b.close(); }));
        run.save();
        let (file, args2, prompt2, control) = (file, first, prompt, super::control::file());
        std::thread::spawn(move || {
            let mut urls: Vec<String> = vec![];
            for m in re!(r#"https?://[^\s"'<>)\]]+"#).find_iter(&prompt2) { let u = m.as_str().trim_end_matches(['.', ',', ';', ':', '!', '?']).to_owned(); if !urls.contains(&u) { urls.push(u); } }
            let r = p.run(&prompt2, urls.first().filter(|_| urls.len() == 1).map(|u| &**u)).unwrap_or_default();
            brain.close();
            if !r.ok && !r.stopped && r.steps == 0 && steps.load(SeqCst) == 0 && !stop_file(&me.id).exists() {
                // It could not start here: a worker with the browser tools does it.
                if let Ok(c) = control { me.set(json!({ "last": null, "sessionId": null })); let (args, more) = browser_args("claude", &prompt2, worker.as_deref(), &c); let mut env = child_env("claude"); env.extend(more); env.insert("PWD".into(), cwd.clone()); return start(&me, "claude", &file, [args2, args].concat(), env, &cwd, prompt2.clone(), true); }
            }
            let (status, error) = if r.stopped { ("stopped", Some("Stopped by the user".into())) } else if r.ok { ("completed", None) } else { ("failed", Some(r.report.clone())) };
            me.finish(error, status, &if r.ask { format!("It needs an answer first: {}", r.report) } else { r.report });
        });
        return Ok(run);
    }
    let args = if browser { let (a, more) = browser_args(h, &format!("{BROWSER_BRIEF}{prompt}"), checked.as_deref(), &super::control::file()?); env.extend(more); env.insert("PWD".into(), cwd.clone()); a } else { child_args(h, &prompt, checked.as_deref(), access()) };
    start(&run, h, &file, [first, args].concat(), env, &cwd, prompt, browser);
    Ok(run)
}
fn start(run: &Arc<Run>, h: &str, file: &str, args: Vec<String>, env: Env, cwd: &str, prompt: String, browser: bool) {
    let heard = Arc::new(Mutex::new(Heard::default()));
    let (me, own, s, p) = (run.clone(), h.to_owned(), heard.clone(), prompt.clone());
    let line = move |l: &[u8]| if let Ok(e) = serde_json::from_slice::<Value>(l) { hear(&own, &e, &me, &mut s.lock().unwrap(), &p); };
    let (me, own) = (run.clone(), title(h).to_owned());
    let end = move |e: Exit| {
        let s = std::mem::take(&mut *heard.lock().unwrap());
        let tail = || e.stderr.trim().rsplit('\n').next().filter(|l| !l.is_empty()).map(str::to_owned);
        let error = s.error.or_else(|| match (e.code, e.signal) { (Some(0), _) => None, (Some(c), _) => Some(tail().unwrap_or_else(|| format!("{own} exited with code {c}"))), (_, Some(n)) => Some(tail().unwrap_or_else(|| format!("{own} was terminated by {}", signal_name(n)))), _ => None });
        let st = if error.is_some() { "failed" } else { "completed" };
        me.finish(error, st, &s.report);
    };
    // Codex and Claude Code read the prompt from stdin: no limit on its length, and never taken for a flag.
    let stdin = h != "opencode";
    match spawn_group(file, &args, Some(Path::new(cwd)), &env, stdin, true, line, end) {
        Ok((p, tx)) => {
            run.set(json!({ "pid": p.pid }));
            let p: Proc = p;
            *run.stop.lock().unwrap() = Some(Box::new(move || p.kill_group()));
            run.save();
            if let Some(t) = tx { let _ = t.send(if browser { format!("{BROWSER_BRIEF}{prompt}") } else { prompt }); }
        }
        Err(e) => run.finish(Some(if e.contains("ENOENT") { format!("{} was not found: {file}", title(h)) } else { e }), "failed", ""),
    }
}
/// Run files are only needed to show a subagent's row: those older than 30 days go.
pub fn clean() { for f in std::fs::read_dir(dir()).into_iter().flatten().flatten() { if f.metadata().is_ok_and(|m| m.is_file() && m.modified().is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() > 30 * 86400))) { let _ = std::fs::remove_file(f.path()); } } }
