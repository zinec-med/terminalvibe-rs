//! What the agents write down about a session, read into chat items: { role, text | name + summary + output, ts, … }.
//! Transcripts only grow, so each keeps a parser that goes on where it stopped: a reply streaming into a long one costs
//! its new lines only.
use crate::sys::libc;
use crate::git::file_change;
use crate::util::*;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use crate::sys::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

pub type Item = Arc<Value>;
#[derive(Clone, Default)]
pub struct Out { pub items: Vec<Item>, pub session: Option<Value>, pub last: Option<Value>, pub id: Option<String>, pub cwd: Option<String>, pub turn: Option<Value>, pub ctx: Option<Value>, pub model: Option<String>, pub max: f64 }
pub trait Parser: Clone + Default + Send + Sync + 'static {
    /// Can this line matter? Asked before it is parsed.
    fn wants(line: &[u8]) -> bool;
    fn row(&mut self, r: Value);
    fn out(&self) -> Out;
    fn cache() -> &'static Mutex<Cache<Self>>;
}
macro_rules! cached { ($t:ty) => { fn cache() -> &'static Mutex<Cache<Self>> { static C: LazyLock<Mutex<Cache<$t>>> = LazyLock::new(Default::default); &C } } }

// ── Small things ──
/// A number as JavaScript writes it: 3, not 3.0.
pub fn num(n: f64) -> Value { if n.fract() == 0.0 && n.abs() < 9e15 { json!(n as i64) } else { json!(n) } }
pub fn f(v: &Value) -> f64 { v.as_f64().unwrap_or(0.0) }
/// String(v ?? '')
pub fn text(v: &Value) -> String { match v { Value::String(s) => s.clone(), Value::Null => String::new(), Value::Object(_) => "[object Object]".into(), Value::Array(a) => a.iter().map(text).collect::<Vec<_>>().join(","), v => v.to_string() } }
fn or<'a>(v: &'a Value, d: &'a str) -> String { let t = text(v); if t.is_empty() { d.into() } else { t } }
/// The first `n` UTF-16 units of a text, as JavaScript cuts it.
pub fn cut(s: &str, n: usize) -> &str {
    if s.len() <= n { return s; }
    let mut left = n;
    for (i, c) in s.char_indices() { let w = c.len_utf16(); if w > left { return &s[..i]; } left -= w; }
    s
}
fn longer(s: &str, n: usize) -> bool { cut(s, n).len() < s.len() }
/// The first of these that says anything.
pub fn first(l: &[&Value]) -> Option<Value> { l.iter().find(|v| truthy(v)).map(|v| (*v).clone()) }
pub fn short(s: &str, n: usize) -> String { limit(s.into(), n) }
fn limit(s: String, n: usize) -> String { if longer(&s, n) { format!("{}…", cut(&s, n - 1)) } else { s } }
pub fn flat(s: &str) -> String { let mut o = String::with_capacity(s.len()); for w in s.split_whitespace() { if !o.is_empty() { o.push(' '); } o.push_str(w); } o }
pub fn clip(s: &str) -> String { limit(flat(cut(s, 4000)), 160) }
/// Milliseconds of an ISO time.
pub fn time(s: &str) -> Option<f64> {
    let c = re!(r"^(\d{4})-(\d\d)-(\d\d)(?:[T ](\d\d):(\d\d)(?::(\d\d)(\.\d+)?)?(Z|[+-]\d\d:?\d\d)?)?$").captures(s.trim())?;
    let n = |i: usize| c.get(i).map_or(0, |m| m.as_str().parse::<i64>().unwrap_or(0));
    let zone = c.get(8).map(|z| z.as_str()).filter(|z| *z != "Z").map_or(0, |z| { let d: i64 = z[1..].replace(':', "").parse().unwrap_or(0); (d / 100 * 60 + d % 100) * if z.starts_with('-') { -1 } else { 1 } });
    let secs = days(n(1), n(2), n(3)) * 86400 + n(4) * 3600 + n(5) * 60 + n(6) - zone * 60;
    Some(secs as f64 * 1000.0 + c.get(7).map_or(0.0, |m| (m.as_str().parse::<f64>().unwrap_or(0.0) * 1000.0).floor()))
}
/// Days since 1970 of a date.
fn days(y: i64, m: i64, d: i64) -> i64 { let y = if m <= 2 { y - 1 } else { y }; let era = y.div_euclid(400); let yoe = y - era * 400; let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1; era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468 }
pub fn iso(ms: f64) -> String {
    let ms = ms as i64;
    let mut t: libc::tm = unsafe { std::mem::zeroed() };
    let s = ms.div_euclid(1000);
    unsafe { libc::gmtime_r(&s, &mut t) };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec, ms.rem_euclid(1000))
}
/// Year, month and day of a moment where this computer is.
pub fn local_day(ms: f64) -> (i32, i32, i32) {
    let mut t: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&((ms / 1000.0) as i64), &mut t) };
    (t.tm_year + 1900, t.tm_mon + 1, t.tm_mday)
}
pub fn mtime(m: &std::fs::Metadata) -> f64 { m.mtime() as f64 * 1000.0 + m.mtime_nsec() as f64 / 1e6 }

// ── Notes TerminalVibe puts in messages ──
/// Its context rides on the user's message: not something the user said.
pub fn strip_note(t: &str) -> String {
    if !t.contains("erminal") { return t.trim().into(); }
    let a = re!(r"(?s)\s*<terminalvibe_context\b.*?</terminalvibe_context>\s*$").replace(t, "");
    re!(r"\s*\[TerminalVibe (?:context|thread history): [^\]]*\]\s*$").replace(&a, "").trim().into()
}
/// Threads dropped into a message: their notes name the history file and the “title” the text shows.
fn thread_refs(t: &str) -> Option<Value> {
    if !t.contains("<terminalvibe_context") { return None; }
    let l: Vec<Value> = re!(r#"<terminalvibe_context thread="([^"]*)">“([^”]*)”"#).captures_iter(t).map(|c| json!({ "path": &c[1], "title": &c[2] })).collect();
    (!l.is_empty()).then(|| json!(l))
}
fn old_handoff(t: &str) -> bool { t.starts_with("Continue this conversation. The full history with the previous agent is in ") }
fn said(role: &str, raw: &str, ts: Value) -> Value {
    let user = role == "user";
    let mut m = Map::from_iter([("role".to_owned(), json!(role)), ("text".into(), if user { strip_note(raw).into() } else { raw.into() })]);
    if user { if let Some(t) = thread_refs(raw) { m.insert("threads".into(), t); } }
    m.insert("ts".into(), ts);
    Value::Object(m)
}

// ── Tool calls ──
fn json_text(v: &Value) -> Option<Value> { serde_json::from_str(v.as_str()?).ok() }
/// Codex runs commands as ["bash", "-lc", "cmd"]: show the command itself.
fn argv(a: &[Value]) -> String {
    if a.len() == 3 && a[0].as_str().is_some_and(|s| matches!(crate::sys::program(s), "sh" | "bash" | "zsh")) && matches!(a[1].as_str(), Some("-c" | "-lc")) { return text(&a[2]); }
    a.iter().map(text).collect::<Vec<_>>().join(" ")
}
/// One line that says what a call did: its command, file, pattern or url.
pub fn tool_summary(input: &Value) -> String {
    let parsed;
    let input = if let Some(s) = input.as_str() { match json_text(input) { Some(v) => { parsed = v; &parsed } None => return clip(s) } } else { input };
    if let Some(a) = input.as_array() { return a.iter().find_map(Value::as_str).map(clip).unwrap_or_default(); }
    let Some(o) = input.as_object() else { return String::new() };
    let v = ["command", "cmd", "file_path", "path", "pattern", "query", "url", "description", "prompt"].iter().find_map(|k| o.get(*k).filter(|v| !v.is_null())).or_else(|| o.values().find(|v| v.is_string()));
    match v { Some(Value::Array(a)) => clip(&argv(a)), Some(Value::String(s)) => clip(s), Some(v) => clip(&text(v)), None => String::new() }
}
/// The whole call, for a tool row's expanded view: the command as written, else the arguments as JSON.
pub fn tool_detail(input: &Value) -> String {
    let parsed;
    let input = if let Some(s) = input.as_str() { match json_text(input) { Some(v) => { parsed = v; &parsed } None => return cut(s, 4000).into() } } else { input };
    if !input.is_object() && !input.is_array() { return String::new(); }
    let cmd = if input["command"].is_null() { &input["cmd"] } else { &input["command"] };
    limit(match cmd { Value::String(s) => s.clone(), Value::Array(a) => argv(a), _ => serde_json::to_string_pretty(input).unwrap_or_default() }, 4000)
}
/// Output as text, whatever shape the agent gave it.
pub fn tool_output(v: &Value) -> String { output(v, 0) }
fn output(v: &Value, depth: u32) -> String {
    if depth > 100 { return String::new(); }
    let list = |a: Vec<String>| a.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");
    let t = match v {
        Value::String(s) => {
            // Only JSON that carries a result is unwrapped: a plain object (a screenshot's place) stays as its text.
            if s.trim_start().starts_with(['{', '[']) {
                if let Ok(p) = serde_json::from_str::<Value>(s) { if p.is_array() || ["output", "stdout", "stderr", "text", "content"].iter().any(|k| p.get(k).is_some()) { return output(&p, depth + 1); } }
            }
            s.clone()
        }
        Value::Array(a) => list(a.iter().map(|v| output(v, depth + 1)).collect()),
        Value::Object(o) => {
            let data = |k: &str| o.get(k).and_then(Value::as_str).is_some_and(|u| u.starts_with("data:image/"));
            if o.get("type").is_some_and(|t| t == "image") || v["source"]["type"] == "base64" || data("uri") || data("url") { return String::new(); }
            if let Some(x) = o.get("output") { return output(x, depth + 1); }
            if o.contains_key("stdout") || o.contains_key("stderr") { [&v["stdout"], &v["stderr"]].iter().filter(|v| !v.is_null() && ***v != "").map(|v| output(v, depth + 1)).collect::<Vec<_>>().join("\n") }
            else if let Some(x) = o.get("text").or_else(|| o.get("content")) { return output(x, depth + 1); }
            else { v.to_string() }
        }
        _ => String::new(),
    };
    if longer(&t, 64000) { format!("{}\n… output truncated", cut(&t, 64000)) } else { t }
}
fn plus(s: &str) -> Vec<String> { s.split('\n').map(|l| format!("+{l}")).collect() }
fn change(path: &str, l: &[String]) -> Value { file_change(path, &l.iter().map(String::as_str).collect::<Vec<_>>()) }
/// Claude Code's Edit / MultiEdit / Write result: a structured patch, or a new file's content.
fn claude_changes(r: &Value) -> Option<Value> {
    let path = r["filePath"].as_str()?;
    if let Some(p) = r["structuredPatch"].as_array().filter(|p| !p.is_empty()) {
        let l: Vec<String> = p.iter().flat_map(|h| std::iter::once(format!("@@ -{},{} +{},{} @@", h["oldStart"], h["oldLines"], h["newStart"], h["newLines"])).chain(h["lines"].as_array().into_iter().flatten().map(text))).collect();
        return Some(json!([change(path, &l)]));
    }
    (r["type"] == "create").then(|| r["content"].as_str())?.map(|c| json!([change(path, &plus(c))]))
}
/// Codex's apply_patch input: "*** Update File: path" / "*** Add File: path" sections.
pub fn patch_changes(t: &str) -> Option<Value> {
    if !t.contains("*** ") { return None; }
    let mut out: Vec<(String, Vec<&str>)> = vec![];
    for line in t.split('\n') {
        if let Some((kind, path)) = line.strip_prefix("*** ").and_then(|r| r.split_once(" File: ")).filter(|(k, p)| matches!(*k, "Update" | "Add" | "Delete") && !p.is_empty()) { out.push((path.trim().into(), if kind == "Delete" { vec!["-(file deleted)"] } else { vec![] })); continue; }
        if let Some(c) = out.last_mut().filter(|_| !line.starts_with("*** ")) { c.1.push(line); }
    }
    (!out.is_empty()).then(|| out.iter().map(|(p, l)| file_change(p, l)).collect())
}
/// OpenCode's edit tools: 2.x lists each file's diff, 1.x gives one, apply_patch carries its text, a write its content.
pub fn opencode_files(tool: &str, input: &Value, meta: &Value, cwd: &str) -> Option<Value> {
    let hunks = |d: &Value| -> Vec<String> { d.as_str().unwrap_or("").split('\n').skip_while(|l| !l.starts_with("@@")).filter(|l| !l.is_empty()).map(Into::into).collect() };
    let abs = |p: &str| show(&normalize(&resolve(cwd).join(p)));
    let pick = |v: &Value, a: &str, b: &str| v[a].as_str().filter(|s| !s.is_empty()).or(v[b].as_str().filter(|s| !s.is_empty())).map(str::to_owned);
    let l: Vec<Value> = meta["files"].as_array().into_iter().flatten().filter_map(|f| Some(change(&abs(&pick(f, "file", "filePath")?), &hunks(&pick(f, "patch", "diff")?.into())))).collect();
    if !l.is_empty() { return Some(l.into()); }
    let file = pick(input, "filePath", "path");
    if let (Some(p), Some(_)) = (&file, meta["diff"].as_str().filter(|d| !d.is_empty())) { return Some(json!([change(&abs(p), &hunks(&meta["diff"]))])); }
    if let Some(t) = input["patchText"].as_str() { return patch_changes(t); }
    let c = input["content"].as_str().filter(|_| tool.eq_ignore_ascii_case("write"))?;
    Some(json!([change(&abs(&file?), &plus(c))]))
}
pub fn is_delegate(name: &str) -> bool { name.strip_suffix("delegate_task").is_some_and(|n| { let t = n.trim_end_matches(['.', '_']); t.len() < n.len() && t.ends_with("terminalvibe") }) }
pub fn json_input(v: &Value) -> Value { let p = json_text(v); let v = p.as_ref().unwrap_or(v); if v.is_object() || v.is_array() { v.clone() } else { Value::Null } }

/// A pasted picture, named by its content: the thread's folder gets it as a file.
fn image(kind: &str, data: &str) -> Option<Value> {
    use sha1::Digest;
    let ext = match kind { "image/png" => "png", "image/jpeg" => "jpg", "image/gif" => "gif", "image/webp" => "webp", _ => return None };
    Some(json!({ "name": format!("{}.{ext}", &hex(&sha1::Sha1::digest(data))[..16]), "data": data }))
}
/// A user message's pictures ride on its text item, or on an item of their own.
fn add_images(items: &mut Vec<Item>, start: usize, ts: &Value, images: Vec<Value>) {
    if images.is_empty() { return; }
    let i = (start..items.len()).find(|i| items[*i]["role"] == "user").unwrap_or_else(|| { items.push(Arc::new(json!({ "role": "user", "text": "", "ts": ts }))); items.len() - 1 });
    Arc::make_mut(&mut items[i])["images"] = images.into();
}

// ── Claude Code ──
struct Ended { task: Option<String>, tool: Option<String>, summary: String, status: &'static str }
/// Its note that a background command (or subagent) ended: <task-notification><task-id>…<status>…<summary>….
fn task_notification(t: &str) -> Option<Ended> {
    if !t.trim_start().starts_with("<task-notification>") { return None; }
    let tag = |n: &str| { let (a, b) = (format!("<{n}>"), format!("</{n}>")); let i = t.find(&a)? + a.len(); Some(t[i..i + t[i..].find(&b)?].trim().to_owned()).filter(|s| !s.is_empty()) };
    Some(Ended { status: match tag("status").as_deref() { None | Some("completed") => "completed", Some("failed") => "failed", _ => "stopped" }, task: tag("task-id"), tool: tag("tool-use-id"), summary: tag("summary").unwrap_or_default() })
}
/// SIDE: a subagent's own transcript, whose rows are all sidechain rows.
#[derive(Clone, Default)]
pub struct Claude<const SIDE: bool> { items: Vec<Item>, tools: HashMap<String, usize>, queued: Vec<String>, ended: HashSet<String>, session: Option<Value>, last: Option<Value> }
impl<const SIDE: bool> Claude<SIDE> {
    fn push(&mut self, v: Value) { self.items.push(Arc::new(v)); }
    /// A background task ended: the line where it happened (role "event") and its call's status.
    fn notified(&mut self, n: Ended, ts: Value) {
        if !self.ended.insert(n.task.or(n.tool.clone()).unwrap_or_default()) { return; } // Claude can log one twice
        let call = n.tool.as_ref().and_then(|t| self.tools.get(t)).copied();
        let (mut title, mut command, mut agent) = (String::new(), String::new(), false);
        if let Some(i) = call {
            let c = Arc::make_mut(&mut self.items[i]);
            if c["bg"].is_object() { c["bg"]["status"] = n.status.into(); c["bg"]["summary"] = n.summary.clone().into(); c["bg"]["endedAt"] = ts.clone(); }
            agent = c["agent"].is_object();
            if agent && c["agent"]["status"] == "running" { c["agent"]["status"] = n.status.into(); }
            title = or(&c["bg"]["description"], &text(&c["agent"]["description"]));
            command = text(&c["bg"]["command"]);
        } else if n.summary.is_empty() { return; } // a task this transcript says nothing else about
        // Between tool steps it was queued while the agent worked: part of that turn, not a turn of its own.
        let in_turn = self.items.last().is_some_and(|p| p["role"] == "tool" || p["role"] == "thinking" || (p["role"] == "event" && p["inTurn"] == true));
        let mut e = json!({ "role": "event" });
        if in_turn { e["inTurn"] = true.into(); }
        e["kind"] = if agent { "agent" } else { "bg" }.into(); e["status"] = n.status.into();
        e["text"] = if n.summary.is_empty() { "Background task ended".into() } else { n.summary.into() };
        e["title"] = title.into(); e["command"] = command.into(); e["ts"] = ts;
        self.push(e);
    }
    fn text_block(&mut self, raw: &str, user: bool, r: &Value, ts: &Value) {
        let mut t = raw.trim().to_owned();
        // A typed /command is saved as <command-name>/x</command-name><command-args>…</command-args>: show it as typed.
        let cmd = (user && (t.starts_with("<command-message>") || t.starts_with("<command-name>"))).then(|| re!(r"<command-name>([^<]+)</command-name>").captures(&t).map(|c| c[1].trim().to_owned())).flatten();
        if let Some(name) = &cmd {
            let args = re!(r"(?s)<command-args>(.*?)</command-args>").captures(&t).map(|c| c[1].trim().to_owned()).unwrap_or_default();
            // A typed $skill is sent as "/skill <whole message>": show what was typed.
            let typed = name.strip_prefix('/').is_some_and(|n| { let n = format!("${n}"); args.split(|c: char| c.is_whitespace() || ",;!?()[]{}".contains(c)).any(|w| w == n) });
            t = if typed || name.is_empty() { args } else if args.is_empty() { name.clone() } else { format!("{name} {args}") };
        }
        if !user && r["message"]["model"] == "<synthetic>" && matches!(&*t, "No response requested" | "No response requested.") { return; }
        if user {
            if t.starts_with("[Request interrupted by user") {
                if let Some(i) = self.items.last_mut() { let i = Arc::make_mut(i); i["interrupted"] = if t.contains("tool use") { "tool" } else { "reply" }.into(); i["interruptedAt"] = ts.clone(); }
                return;
            }
            // A steer Claude Code also wrote as a user row: shown once, as the steer.
            if self.queued.first().is_some_and(|q| *q == strip_note(&t)) { self.queued.remove(0); return; }
            if r["isCompactSummary"] == true || t.starts_with("This session is being continued from a previous conversation") { self.push(json!({ "role": "event", "kind": "compact", "text": t, "ts": ts })); return; }
            if let Some(n) = task_notification(&t) { self.notified(n, ts.clone()); return; }
            // A typed /compact is saved after the summary it asked for: show it before.
            if cmd.is_some() && t.strip_prefix("/compact").is_some_and(|r| !r.starts_with(|c: char| c.is_alphanumeric() || c == '_')) {
                if let Some(s) = self.items.last().filter(|i| i["kind"] == "compact").map(|s| s["ts"].clone()) { let at = self.items.len() - 1; self.items.insert(at, Arc::new(json!({ "role": "user", "text": t, "ts": s }))); return; }
            }
        }
        if !t.is_empty() && !t.starts_with('<') && !(user && old_handoff(&t)) { self.push(said(if user { "user" } else { "assistant" }, &t, ts.clone())); }
    }
    fn call(&mut self, b: &Value, ts: &Value) {
        let (name, input) = (or(&b["name"], "tool"), &b["input"]);
        let mut i = json!({ "role": "tool", "name": name, "summary": tool_summary(input), "detail": tool_detail(input), "ts": ts });
        // Claude's questions to the user: the chat shows each question and the answer given.
        if name == "AskUserQuestion" { if let Some(q) = input["questions"].as_array() { i["qa"] = q.iter().map(|q| json!({ "question": or(&q["question"], &text(&q["header"])), "answer": null })).collect(); } }
        if is_delegate(&name) { i["input"] = json_input(input); }
        // A command left in the background runs on after this call.
        if name == "Bash" && truthy(&input["run_in_background"]) { i["bg"] = json!({ "command": text(&input["command"]), "description": text(&input["description"]), "status": "running", "taskId": null, "file": null, "startedAt": ts }); }
        // A subagent: its own steps are read from its transcript.
        if (name == "Agent" || name == "Task") && input.is_object() { i["agent"] = json!({ "toolUseId": b["id"], "type": or(&input["subagent_type"], "general-purpose"), "description": text(&input["description"]), "prompt": text(&input["prompt"]), "status": "running", "last": null }); }
        self.tools.insert(text(&b["id"]), self.items.len());
        self.push(i);
    }
    fn result(&mut self, b: &Value, res: &Value) {
        let Some(i) = b["tool_use_id"].as_str().and_then(|t| self.tools.get(t)).copied() else { return };
        let i = Arc::make_mut(&mut self.items[i]);
        let failed = truthy(&b["is_error"]);
        let out = tool_output(&b["content"]);
        if failed { i["error"] = true.into(); }
        if i["bg"].is_object() {
            if failed { i["bg"]["status"] = "failed".into(); }
            i["bg"]["taskId"] = res["backgroundTaskId"].as_str().map(Into::into).or_else(|| re!(r"with ID: ([\w-]+)").captures(&out).map(|c| c[1].to_owned())).into();
            i["bg"]["file"] = re!(r"Output is being written to: (\S+\.output)\b").captures(&out).map(|c| c[1].to_owned()).into();
        }
        i["output"] = out.into();
        if i["agent"].is_object() {
            // The report without Claude Code's own wrapper tags; a background agent's launch notice says it still runs.
            if let Some(c) = res["content"].as_array() { i["output"] = c.iter().map(|c| text(&c["text"])).filter(|t| !t.is_empty() && !t.trim_start().starts_with('<')).collect::<Vec<_>>().join("\n").trim().into(); }
            let nz = |v: &Value| if truthy(v) { v.clone() } else { Value::Null };
            let a = &mut i["agent"];
            a["id"] = nz(&res["agentId"]); a["model"] = nz(&res["resolvedModel"]); a["ms"] = nz(&res["totalDurationMs"]);
            a["status"] = if failed { "failed".into() } else { match res["status"].as_str() { None | Some("" | "completed") => "completed".into(), Some("async_launched") => "running".into(), Some(s) => s.into() } };
        }
        if let Some(q) = i.get_mut("qa").and_then(Value::as_array_mut) {
            for x in q { let v = &res["answers"][text(&x["question"])]; if !v.is_null() { x["answer"] = match v { Value::Array(a) => a.iter().map(text).collect::<Vec<_>>().join(", ").into(), v => text(v).into() }; } }
        }
        if !failed { if let Some(c) = claude_changes(res) { i["files"] = c; } }
    }
}
pub fn truthy(v: &Value) -> bool { match v { Value::Null => false, Value::Bool(b) => *b, Value::Number(n) => n.as_f64() != Some(0.0), Value::String(s) => !s.is_empty(), _ => true } }
/// Does the line hold one of these? One pass over it, whatever their number.
macro_rules! has { ($l:expr, $s:expr) => {{ static R: LazyLock<regex::bytes::Regex> = LazyLock::new(|| regex::bytes::Regex::new($s).unwrap()); R.is_match($l) }} }
impl<const SIDE: bool> Claude<SIDE> {
    fn wanted(l: &[u8]) -> bool { has!(l, r#""(?:user|assistant|cost-state|queued_command|compact_boundary)""#) }
    fn one(&mut self, r: Value) {
        let side = truthy(&r["isSidechain"]);
        let kind = r["type"].as_str().unwrap_or("");
        let ts = r["timestamp"].clone();
        // A message sent while Claude was working (a steer) is recorded only as a queued_command attachment.
        if kind == "attachment" && r["attachment"]["type"] == "queued_command" && !side {
            let q = &r["attachment"];
            let p = match &q["prompt"] { Value::Array(a) => Some(a.iter().filter(|b| b["type"] == "text").map(|b| text(&b["text"])).collect::<Vec<_>>().join("\n")), Value::String(s) => Some(s.clone()), _ => None };
            let ts = if truthy(&q["timestamp"]) { q["timestamp"].clone() } else { ts };
            let Some(p) = p else { return };
            if let Some(n) = task_notification(&p) { self.notified(n, ts); return; }
            let t = p.trim();
            if or(&q["commandMode"], "prompt") == "prompt" && !t.is_empty() && !t.starts_with('<') {
                let mut m = said("user", t, ts);
                m["steered"] = true.into();
                self.queued.push(text(&m["text"]));
                self.push(m);
            }
            return;
        }
        // Claude Code's own running totals for the session: the latest wins.
        if kind == "cost-state" { if let Some(u) = r["modelUsage"].as_object() {
            let sum = |k: &str| num(u.values().map(|m| f(&m[k])).sum());
            self.session = Some(json!({ "input": sum("inputTokens"), "cacheRead": sum("cacheReadInputTokens"), "cacheWrite": sum("cacheCreationInputTokens"), "output": sum("outputTokens"), "cost": if r["totalCostUSD"].is_number() { r["totalCostUSD"].clone() } else { Value::Null } }));
            return;
        } }
        // Compacted: what is left in the context until the next reply counts it.
        if kind == "system" && r["subtype"] == "compact_boundary" && !side && f(&r["compactMetadata"]["postTokens"]) > 0.0 { if let Some(l) = &mut self.last { *l = json!({ "model": l["model"], "input": r["compactMetadata"]["postTokens"], "cacheRead": 0, "cacheWrite": 0, "output": 0 }); return; } }
        let user = kind == "user";
        if !(user || kind == "assistant") || truthy(&r["isMeta"]) || (side && !SIDE) { return; }
        let m = &r["message"];
        // The context in use: the latest reply's prompt plus what it wrote, which the next prompt carries.
        if !user && m["model"] != "<synthetic>" && m["usage"].is_object() {
            let u = |k: &str| num(f(&m["usage"][k]));
            self.last = Some(json!({ "model": text(&m["model"]), "input": u("input_tokens"), "cacheRead": u("cache_read_input_tokens"), "cacheWrite": u("cache_creation_input_tokens"), "output": u("output_tokens") }));
        }
        let start = self.items.len();
        if let Some(t) = m["content"].as_str() { self.text_block(t, user, &r, &ts); return; }
        let mut images = vec![];
        for b in m["content"].as_array().into_iter().flatten() {
            match b["type"].as_str().unwrap_or("") {
                "text" => self.text_block(b["text"].as_str().unwrap_or(""), user, &r, &ts),
                "thinking" if !user => { let t = b["thinking"].as_str().unwrap_or("").trim(); if !t.is_empty() { self.push(json!({ "role": "thinking", "text": t, "ts": ts })); } }
                "tool_use" => self.call(b, &ts),
                "tool_result" => self.result(b, &r["toolUseResult"]),
                "image" if user && b["source"]["type"] == "base64" => images.extend(image(b["source"]["media_type"].as_str().unwrap_or(""), b["source"]["data"].as_str().unwrap_or(""))),
                _ => {}
            }
        }
        add_images(&mut self.items, start, &ts, images);
    }
    fn done(&self) -> Out { Out { items: self.items.clone(), session: self.session.clone(), last: self.last.clone(), ..Default::default() } }
}
impl Parser for Claude<false> { fn wants(l: &[u8]) -> bool { Self::wanted(l) } fn row(&mut self, r: Value) { self.one(r) } fn out(&self) -> Out { self.done() } cached!(Claude<false>); }
impl Parser for Claude<true> { fn wants(l: &[u8]) -> bool { Self::wanted(l) } fn row(&mut self, r: Value) { self.one(r) } fn out(&self) -> Out { self.done() } cached!(Claude<true>); }
/// Claude's window isn't in the transcript: it follows the model. Current ones have 1M; Haiku 4.5 and what came before
/// the 4.6 generation 200k ("[1m]" ids opt into 1M).
pub fn claude_window(model: &str) -> f64 {
    let m = model.to_lowercase();
    if !m.contains("[1m]") && re!(r"claude-3|haiku-4-5|(?:opus|sonnet)-4(?:-[015])?(?:-\d{8})?$").is_match(&m) { 200000.0 } else { 1000000.0 }
}
pub fn claude_context(last: &Value, session: Option<&Value>) -> Value {
    let used = ["input", "cacheRead", "cacheWrite", "output"].iter().map(|k| f(&last[*k])).sum::<f64>();
    // A prompt can only outgrow a 200k guess if the window is really 1M.
    let max = claude_window(last["model"].as_str().unwrap_or("")).max(if used > 200000.0 { 1e6 } else { 0.0 });
    let mut c = json!({ "used": num(used), "max": num(max), "model": last["model"], "last": last });
    if let Some(s) = session { c["session"] = s.clone(); }
    c
}

// ── Codex ──
#[derive(Clone, Default)]
pub struct Codex { o: Out, tools: HashMap<String, Option<usize>> }
impl Parser for Codex {
    fn wants(l: &[u8]) -> bool { has!(l, r#""(?:event_msg|session_meta|turn_context|response_item)""#) }
    fn out(&self) -> Out { self.o.clone() }
    cached!(Codex);
    fn row(&mut self, r: Value) {
        let (p, ts, kind) = (&r["payload"], &r["timestamp"], r["type"].as_str().unwrap_or(""));
        let o = &mut self.o;
        let mut push = |v: Value| { o.items.push(Arc::new(v)); };
        match (kind, p["type"].as_str().unwrap_or("")) {
            ("event_msg", "token_count") => {
                let (l, t) = (&p["info"]["last_token_usage"], &p["info"]["total_token_usage"]);
                if !l.is_object() { return; }
                // Codex's input includes the cached part: split so the tooltip reads like Claude's.
                let split = |t: &Value| json!({ "input": num((f(&t["input_tokens"]) - f(&t["cached_input_tokens"])).max(0.0)), "cacheRead": num(f(&t["cached_input_tokens"])), "cacheWrite": 0, "output": num(f(&t["output_tokens"])) });
                let input = f(&l["input_tokens"]); // right after a compaction only the total is known
                let mut c = json!({ "used": num(if input != 0.0 { input } else { f(&l["total_tokens"]) }), "max": num(f(&p["info"]["model_context_window"])) });
                if input != 0.0 { c["last"] = split(l); }
                if t.is_object() { let mut s = split(t); s["cost"] = Value::Null; c["session"] = s; }
                o.ctx = Some(c);
            }
            ("event_msg", k @ ("task_started" | "task_complete" | "turn_aborted")) => o.turn = Some(json!({ "status": match k { "task_started" => "working", "task_complete" => "completed", _ => "aborted" }, "at": num(ts.as_str().and_then(time).unwrap_or(0.0)) })),
            ("session_meta", _) => { o.id = p["id"].as_str().map(Into::into); o.cwd = p["cwd"].as_str().map(Into::into); }
            ("turn_context", _) => if let Some(m) = p["model"].as_str().filter(|m| !m.is_empty()) { o.model = Some(m.into()); },
            ("event_msg", "item_completed") => {
                let it = &p["item"];
                match it["type"].as_str().unwrap_or("") {
                    "CommandExecution" => {
                        let cmd = match &it["command"] { Value::Array(a) => argv(a), v => text(v) };
                        let out = [&it["aggregated_output"], &it["output"]].into_iter().find(|v| !v.is_null()).map(tool_output).unwrap_or_else(|| tool_output(&json!({ "stdout": it["stdout"], "stderr": it["stderr"] })));
                        let mut i = json!({ "role": "tool", "name": "shell", "summary": clip(&cmd), "detail": limit(cmd, 4000), "output": out, "ts": ts });
                        if it["exit_code"].is_number() && f(&it["exit_code"]) != 0.0 { i["error"] = true.into(); }
                        push(i);
                    }
                    "FileChange" => if let Some(c) = it["changes"].as_object() {
                        let files: Vec<Value> = c.iter().map(|(p, c)| match c["type"].as_str() { Some("add") => change(p, &plus(c["content"].as_str().unwrap_or(""))), Some("delete") => file_change(p, &["-(file deleted)"]), _ => file_change(p, &c["unified_diff"].as_str().unwrap_or("").split('\n').filter(|l| !l.is_empty()).collect::<Vec<_>>()) }).collect();
                        let names: Vec<&str> = c.keys().map(String::as_str).collect();
                        push(json!({ "role": "tool", "name": "apply_patch", "summary": clip(&names.join(", ")), "detail": names.join("\n"), "ts": ts, "files": files }));
                    },
                    "McpToolCall" => {
                        let name = format!("{}.{}", or(&it["server"], "mcp"), or(&it["tool"], "tool"));
                        let mut i = json!({ "role": "tool", "name": name, "summary": tool_summary(&it["arguments"]), "detail": tool_detail(&it["arguments"]), "ts": ts });
                        if it["status"] == "failed" || truthy(&it["error"]) { i["error"] = true.into(); }
                        let d = is_delegate(&name);
                        if d { i["input"] = json_input(&it["arguments"]); }
                        if (d || name.to_lowercase().contains("screenshot")) && truthy(&it["result"]) { i["output"] = tool_output(if it["result"]["content"].is_null() { &it["result"] } else { &it["result"]["content"] }).into(); }
                        push(i);
                    }
                    "ContextCompaction" => push(json!({ "role": "event", "kind": "compact", "text": "", "ts": ts })),
                    "ImageView" => if let Some(p) = it["path"].as_str().filter(|p| !p.is_empty()) { let p = p.strip_prefix("file://").unwrap_or(p); push(json!({ "role": "tool", "name": "view_image", "summary": clip(p), "detail": p, "ts": ts })); },
                    _ => {}
                }
            }
            ("response_item", "message") if p["role"] == "user" || p["role"] == "assistant" => {
                let user = p["role"] == "user";
                let c = p["content"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                let t = c.iter().filter_map(|c| c["text"].as_str()).filter(|t| !t.is_empty() && !t.starts_with('<')).collect::<Vec<_>>().join("\n");
                let (t, start) = (t.trim(), o.items.len());
                if !t.is_empty() && !(user && old_handoff(t)) { o.items.push(Arc::new(said(if user { "user" } else { "assistant" }, t, ts.clone()))); }
                if user { add_images(&mut o.items, start, ts, c.iter().filter(|c| c["type"] == "input_image").filter_map(|c| { let (kind, data) = c["image_url"].as_str()?.strip_prefix("data:")?.split_once(";base64,")?; image(kind, data) }).collect()); }
            }
            ("response_item", "reasoning") => {
                // Only the readable summary: the reasoning itself is encrypted.
                let t = p["summary"].as_array().into_iter().flatten().filter_map(|x| x["text"].as_str()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
                if !t.trim().is_empty() { push(json!({ "role": "thinking", "text": t.trim(), "ts": ts })); }
            }
            ("response_item", k @ ("function_call" | "custom_tool_call" | "local_shell_call")) => {
                let name = or(&p["name"], if k == "local_shell_call" { "shell" } else { "tool" });
                let first = |k: &[&str]| k.iter().map(|k| &p[*k]).find(|v| !v.is_null()).unwrap_or(&Value::Null).clone();
                let input = first(&["arguments", "input", "action"]);
                let mut i = json!({ "role": "tool", "name": name, "summary": tool_summary(&input), "detail": tool_detail(&input), "ts": ts });
                if name == "apply_patch" {
                    let v = first(&["input", "arguments"]);
                    let v = json_text(&v).unwrap_or(v);
                    if let Some(c) = v.as_str().or(v["input"].as_str()).or(v["patch"].as_str()).and_then(patch_changes) { i["files"] = c; }
                }
                if is_delegate(&name) { i["input"] = json_input(&first(&["arguments", "input"])); }
                // Newer Codex wraps its tools in an "exec" script; the steps it ran come as item_completed events.
                let at = (name != "exec").then_some(o.items.len());
                if let Some(c) = p["call_id"].as_str() { self.tools.insert(c.into(), at); }
                if at.is_some() { o.items.push(Arc::new(i)); }
            }
            ("response_item", "function_call_output" | "custom_tool_call_output") => {
                let Some(Some(at)) = p["call_id"].as_str().and_then(|c| self.tools.get(c)) else { return };
                let out = json_text(&p["output"]).unwrap_or_else(|| p["output"].clone());
                let i = Arc::make_mut(&mut o.items[*at]);
                i["output"] = tool_output(&out).into();
                if f(&out["metadata"]["exit_code"]) != 0.0 || out["success"] == false { i["error"] = true.into(); }
            }
            _ => {}
        }
    }
}

// ── Antigravity: the token counts of its own log ──
#[derive(Clone, Default)]
pub struct Agy { last: Option<[f64; 4]>, total: [f64; 4], model: String }
fn counts(t: &[f64; 4]) -> Value { json!({ "input": num(t[0]), "cacheRead": num(t[1]), "cacheWrite": num(t[2]), "output": num(t[3]) }) }
impl Parser for Agy {
    fn wants(l: &[u8]) -> bool { has!(l, r#""(?:PLANNER_RESPONSE)""#) }
    fn row(&mut self, r: Value) {
        if r["type"] != "PLANNER_RESPONSE" { return; }
        let t = ["input_tokens", "cache_read_tokens", "cache_creation_tokens", "output_tokens"].map(|k| f(&r[k]));
        if t.iter().sum::<f64>() == 0.0 { return; }
        if let Some(m) = r["model"].as_str().filter(|m| !m.is_empty()) { self.model = m.into(); }
        for (a, b) in self.total.iter_mut().zip(t) { *a += b; }
        self.last = Some(t);
    }
    fn out(&self) -> Out {
        let Some(l) = &self.last else { return Out::default() };
        let used = l.iter().sum::<f64>();
        let max = if self.model.to_lowercase().contains("claude") { claude_window(&self.model) } else { 1048576.0 };
        let mut c = json!({ "used": num(used), "max": num(max.max(if used > 200000.0 { 1e6 } else { 0.0 })) });
        if !self.model.is_empty() { c["model"] = json!(self.model); }
        c["last"] = counts(l); c["session"] = counts(&self.total); c["session"]["cost"] = Value::Null;
        Out { ctx: Some(c), model: Some(self.model.clone()).filter(|m| !m.is_empty()), ..Default::default() }
    }
    cached!(Agy);
}

// ── What the chat itself recorded, for agents whose history isn't readable ──
#[derive(Clone, Default)]
pub struct Acp { items: Vec<Option<Item>>, calls: HashMap<String, usize>, used: f64, max: f64, model: String, last: Option<[f64; 4]>, cost: Option<f64>, session: Option<[f64; 4]> }
fn acp_item(r: &Value, ts: &Value) -> Option<Item> {
    let ts = if truthy(ts) { ts.clone() } else { Value::Null };
    let i = match r["role"].as_str()? {
        "user" => said("user", &text(&r["text"]), ts),
        "event" if r["kind"] == "compact" => json!({ "role": "event", "kind": "compact", "text": "", "ts": ts }),
        "event" => { let mut e = json!({ "role": "event", "kind": if r["kind"] == "agent" { "agent" } else { "bg" }, "status": or(&r["status"], "completed"), "text": text(&r["text"]), "title": text(&r["title"]), "command": text(&r["command"]), "ts": ts }); if truthy(&r["inTurn"]) { e["inTurn"] = true.into(); } e }
        "tool" => {
            let mut i = json!({ "role": "tool", "name": or(&r["name"], "tool"), "summary": text(&r["summary"]), "detail": text(&r["detail"]) });
            if let Some(o) = r.get("output") { i["output"] = tool_output(o).into(); }
            i["ts"] = ts;
            if truthy(&r["error"]) { i["error"] = true.into(); }
            if r["agent"].is_object() { i["agent"] = r["agent"].clone(); i["agent"]["last"] = Value::Null; }
            for (k, ok) in [("input", truthy(&r["input"])), ("files", r["files"].is_array()), ("bg", r["bg"].is_object())] { if ok { i[k] = r[k].clone(); } }
            i
        }
        k @ ("assistant" | "thinking") => json!({ "role": k, "text": text(&r["text"]), "ts": ts }),
        _ => return None,
    };
    Some(Arc::new(i))
}
impl Parser for Acp {
    fn wants(_: &[u8]) -> bool { true }
    fn row(&mut self, r: Value) {
        match r["role"].as_str().unwrap_or("") {
            "usage" => {
                // Another model has its own window: the last one's says nothing about it.
                if r["model"].as_str().is_some_and(|m| !m.is_empty() && !self.model.is_empty() && m != self.model) { self.max = 0.0; }
                if f(&r["max"]) > 0.0 { self.max = f(&r["max"]); }
                if f(&r["used"]) > 0.0 { self.used = f(&r["used"]); self.last = None; }
                if let Some(m) = r["model"].as_str().filter(|m| !m.is_empty()) { self.model = m.into(); }
                if let Some(c) = r["cost"].as_f64() { self.cost = Some(c); }
                if r["turn"].is_object() {
                    let t = ["input", "cacheRead", "cacheWrite", "output"].map(|k| f(&r["turn"][k]));
                    let sum = t.iter().sum::<f64>();
                    if sum > 0.0 {
                        for (a, b) in self.session.get_or_insert_default().iter_mut().zip(t) { *a += b; }
                        if self.used == 0.0 || sum == self.used { self.used = sum; self.last = Some(t); }
                    }
                }
            }
            // The agent exited mid-turn: flags the step before.
            "interrupt" => if let Some(Some(i)) = self.items.last_mut() { let i = Arc::make_mut(i); i["interrupted"] = or(&r["reason"], "reply").into(); i["interruptedAt"] = if truthy(&r["ts"]) { r["ts"].clone() } else { Value::Null }; },
            _ => {
                let id = r["callId"].as_str().filter(|c| !c.is_empty());
                // A subagent's call is recorded when it starts and when it ends: the end replaces the start.
                if let Some(at) = id.and_then(|c| self.calls.get(c)) { let ts = self.items[*at].as_ref().map(|i| i["ts"].clone()).unwrap_or_default(); self.items[*at] = acp_item(&r, &ts); return; }
                if let Some(c) = id { self.calls.insert(c.into(), self.items.len()); }
                self.items.push(acp_item(&r, &r["ts"]));
            }
        }
    }
    fn out(&self) -> Out {
        let items = self.items.iter().flatten().filter(|i| i["role"] == "tool" || i["role"] == "event" || i["text"] != "" || i.get("interrupted").is_some()).cloned().collect();
        let ctx = (self.used > 0.0).then(|| {
            let mut c = json!({ "used": num(self.used) });
            if self.max > 0.0 { c["max"] = num(self.max); }
            if !self.model.is_empty() { c["model"] = json!(self.model); }
            if let Some(l) = &self.last { c["last"] = counts(l); }
            if let Some(s) = &self.session { let mut s = counts(s); s["cost"] = self.cost.map_or(Value::Null, num); c["session"] = s; }
            c
        });
        Out { items, ctx, max: self.max, ..Default::default() }
    }
    cached!(Acp);
}

// ── Files ──
struct Entry<P> { size: u64, mtime: f64, ino: u64, at: u64, parser: P, out: Out, used: u64 }
pub struct Cache<P> { files: HashMap<PathBuf, Entry<P>>, clock: u64 }
impl<P> Default for Cache<P> { fn default() -> Self { Cache { files: HashMap::new(), clock: 0 } } }
const CACHED_BYTES: u64 = 24 << 20; // of transcript, newest files kept

/// Every line of `b` that matters, parsed. A big one is shared out over the cores.
fn rows<P: Parser>(b: &[u8]) -> Vec<Value> {
    let part = |b: &[u8]| b.split(|c| *c == b'\n').filter(|l| !l.is_empty() && P::wants(l)).filter_map(|l| serde_json::from_slice::<Value>(l).ok()).filter(|v| v.is_object()).collect::<Vec<_>>();
    if b.len() < 2 << 20 { return part(b); }
    let n = std::thread::available_parallelism().map_or(2, |n| n.get()).min(8);
    let mut cuts = vec![0];
    for i in 1..n { let at = b.len() * i / n; let at = memchr::memchr(b'\n', &b[at..]).map_or(b.len(), |x| at + x + 1); if at > *cuts.last().unwrap() { cuts.push(at); } }
    cuts.push(b.len());
    std::thread::scope(|s| cuts.windows(2).map(|w| { let b = &b[w[0]..w[1]]; s.spawn(move || part(b)) }).collect::<Vec<_>>().into_iter().flat_map(|h| h.join().unwrap_or_default()).collect())
}
pub fn read<P: Parser>(file: &Path) -> std::io::Result<Out> {
    let mut h = std::fs::File::open(file)?;
    let m = h.metadata()?;
    let (size, stamp) = (m.len(), mtime(&m));
    let taken = {
        let mut c = P::cache().lock().unwrap();
        c.clock += 1;
        let now = c.clock;
        if let Some(e) = c.files.get_mut(file) { if e.size == size && e.mtime == stamp && e.ino == m.ino() { e.used = now; return Ok(e.out.clone()); } }
        c.files.remove(file).filter(|e| e.ino == m.ino() && size > e.size)
    };
    let (mut parser, at) = taken.map_or((P::default(), 0), |e| (e.parser, e.at));
    let mut b = Vec::with_capacity((size - at) as usize);
    h.seek(SeekFrom::Start(at))?;
    h.take(size - at).read_to_end(&mut b)?;
    // A line still being written waits for the rest of it, but counts for now if it already reads as whole.
    let cut = memchr::memrchr(b'\n', &b).map_or(0, |i| i + 1);
    for r in rows::<P>(&b[..cut]) { parser.row(r); }
    let tail = rows::<P>(&b[cut..]);
    let out = if tail.is_empty() { parser.out() } else { let mut p = parser.clone(); tail.into_iter().for_each(|r| p.row(r)); p.out() };
    let mut c = P::cache().lock().unwrap();
    let used = c.clock;
    c.files.insert(file.into(), Entry { size, mtime: stamp, ino: m.ino(), at: at + cut as u64, parser, out: out.clone(), used });
    while c.files.len() > 1 && (c.files.len() > 50 || c.files.values().map(|e| e.size).sum::<u64>() > CACHED_BYTES) { let k = c.files.iter().min_by_key(|e| e.1.used).unwrap().0.clone(); c.files.remove(&k); }
    Ok(out)
}
