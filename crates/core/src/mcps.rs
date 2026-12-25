//! MCP servers of the user's own, set once and given to every chat's agent. Their keys stay in one file that only the user
//! can read: agents get the name of a server and start it through us, so no key is in an argument or in their environment.
use crate::util::{config_dir, env, home, show, which};
use serde_json::{json, Map, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const WORD: &str = "mcp-run";
fn file() -> PathBuf { config_dir().join("mcp-servers.json") }
fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
pub fn list() -> Vec<Value> { crate::config::read_json(&file()).and_then(|v| v["servers"].as_array().cloned()).unwrap_or_default().into_iter().filter(|s| named(st(s, "name"))).collect() }
fn put(l: &[Value]) -> Result<(), String> {
    let _ = std::fs::create_dir_all(config_dir()); if !file().exists() { let _ = std::fs::write(file(), "{}"); } let _ = crate::sys::set_mode(&file(), 0o600);
    if !crate::config::write_json(&file(), &json!({ "servers": l })) { return Err("Could not write mcp-servers.json".into()); } let _ = crate::sys::set_mode(&file(), 0o600); Ok(())
}
/// Those an agent gets.
pub fn on() -> Vec<Value> { list().into_iter().filter(|s| s["enabled"] != false).collect() }
fn named(n: &str) -> bool { !n.is_empty() && n.len() <= 64 && n != "terminalvibe" && n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')) }
/// Put these in, each in the place of the one with its name or, for a single one, of the one that was edited.
pub fn save(new: Vec<Value>, was: &str) -> Result<(), String> {
    let mut l = list(); if let [n] = &new[..] { if n["name"] != was && l.iter().any(|s| s["name"] == n["name"]) { return Err(format!("There is already a server named {}", st(n, "name"))); } }
    for mut n in new { let old = l.iter().position(|s| s["name"] == was && !was.is_empty()).or(l.iter().position(|s| s["name"] == n["name"])); match old { Some(i) => { n["enabled"] = json!(l[i]["enabled"] != false); l[i] = n; } None => { n["enabled"] = json!(true); l.push(n); } } }
    put(&l)
}
pub fn remove(name: &str) -> Result<(), String> { let mut l = list(); l.retain(|s| s["name"] != name); put(&l) }
pub fn flip(name: &str) -> Result<(), String> { let mut l = list(); for s in l.iter_mut().filter(|s| s["name"] == name) { s["enabled"] = json!(s["enabled"] == false); } put(&l) }

// ── What is typed or pasted ──
/// From the way agents' own files write it.
fn read(name: &str, v: &Value) -> Option<Value> {
    let mut o = json!({ "name": name }); if !named(name) { return None; }
    let pairs = |v: &Value| -> Map<String, Value> { v.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), match v { Value::String(s) => json!(s), Value::Number(_) | Value::Bool(_) => json!(v.to_string()), _ => return None }))).collect() };
    let url = [&v["url"], &v["serverUrl"], &v["httpUrl"]].into_iter().find_map(Value::as_str);
    if let Some(u) = url { o["url"] = json!(u); let h = pairs(if v["headers"].is_object() { &v["headers"] } else { &v["http_headers"] }); if !h.is_empty() { o["headers"] = h.into(); } if v["type"] == "sse" { o["sse"] = json!(true); } return Some(o); }
    let (cmd, args): (String, Vec<String>) = match &v["command"] { Value::String(c) => (c.clone(), v["args"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(Into::into)).collect()), Value::Array(l) => { let mut l = l.iter().filter_map(|a| a.as_str().map(str::to_owned)); (l.next()?, l.collect()) } _ => return None };
    if cmd.trim().is_empty() { return None; } o["command"] = json!(cmd); o["args"] = json!(args); let e = pairs(if v["env"].is_object() { &v["env"] } else { &v["environment"] }); if !e.is_empty() { o["env"] = e.into(); } Some(o)
}
/// A name, a command or an address, and its variables or headers. A piece of JSON from a server's page may stand in the place of the command.
pub fn typed(name: &str, what: &str, vars: &str) -> Result<Vec<Value>, String> {
    let (name, what) = (name.trim(), what.trim());
    if what.starts_with('{') || what.starts_with('"') {
        let v: Value = serde_json::from_str(what).or_else(|_| serde_json::from_str(&format!("{{{what}}}"))).map_err(|e| format!("This JSON can't be read: {e}"))?;
        let v = ["mcpServers", "servers", "mcp"].iter().find(|k| v[**k].is_object()).map_or(&v, |k| &v[*k]);
        if read("x", v).is_some() { return read(name, v).map(|s| vec![s]).ok_or_else(|| no_name(name)); }
        let l: Vec<Value> = v.as_object().into_iter().flatten().filter_map(|(k, v)| read(&k.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect::<String>(), v)).collect();
        return if l.is_empty() { Err("There is no server in this JSON".into()) } else { Ok(l) };
    }
    if !named(name) { return Err(no_name(name)); } if what.is_empty() { return Err("Give the command that starts it, or its address".into()); }
    let web = what.starts_with("http://") || what.starts_with("https://"); let mut o = json!({ "name": name }); let mut m = Map::new();
    if web { if url::Url::parse(what).is_err() { return Err("This address can't be read".into()); } o["url"] = json!(what);
        for l in vars.split([';', '\n']).filter(|l| !l.trim().is_empty()) { let (k, v) = l.split_once(':').ok_or("Write headers as Name: value, with ; between them")?; m.insert(k.trim().into(), json!(v.trim())); } if !m.is_empty() { o["headers"] = m.into(); }
    } else { let mut l = crate::cli::split_args(what).into_iter(); o["command"] = json!(l.next().unwrap_or_default()); o["args"] = json!(l.collect::<Vec<_>>());
        for l in crate::cli::split_args(vars) { let (k, v) = l.split_once('=').ok_or("Write variables as NAME=value, with spaces between them")?; m.insert(k.trim().into(), json!(v)); } if !m.is_empty() { o["env"] = m.into(); } }
    Ok(vec![o])
}
fn no_name(n: &str) -> String { if n.is_empty() { "Give it a name".into() } else if n == "terminalvibe" { "This name is taken by TerminalVibe's own tools".into() } else { "A name has only letters, digits, - and _".into() } }
fn quoted(a: &str) -> String { if a.is_empty() || a.contains([' ', '\t', '\'', '"']) { let q = if a.contains('"') { '\'' } else { '"' }; format!("{q}{a}{q}") } else { a.into() } }
/// Its command or address, and its variables or headers, as they are typed.
pub fn shown(s: &Value) -> (String, String) {
    let l = |k: &str| s[k].as_object().cloned().unwrap_or_default().into_iter().map(|(k, v)| (k, v.as_str().unwrap_or("").to_owned())).collect::<Vec<_>>();
    if let Some(u) = s["url"].as_str() { return (u.into(), l("headers").iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("; ")); }
    let mut c = quoted(st(s, "command")); for a in s["args"].as_array().into_iter().flatten().filter_map(Value::as_str) { c += " "; c += &quoted(a); } (c, l("env").iter().map(|(k, v)| quoted(&format!("{k}={v}"))).collect::<Vec<_>>().join(" "))
}

// ── Those the agents have themselves ──
/// Servers of Claude Code's and Codex's own that aren't among ours: `from` says whose.
pub fn found() -> Vec<Value> {
    let have: Vec<String> = list().iter().map(|s| st(s, "name").to_owned()).collect(); let mut out: Vec<Value> = vec![]; let e = env();
    let mut add = |who: &str, n: &str, v: &Value| if let Some(mut s) = read(n, v) { if !have.iter().any(|h| h == n) && !out.iter().any(|o| o["name"] == n) { s["from"] = json!(who); out.push(s); } };
    let claude = e.get("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()).map_or(home().join(".claude.json"), |d| PathBuf::from(d).join(".claude.json"));
    if let Some(v) = crate::config::read_json(&claude) { for (n, s) in v["mcpServers"].as_object().into_iter().flatten() { add("Claude Code", n, s); } }
    let codex = e.get("CODEX_HOME").filter(|d| !d.is_empty()).map_or(home().join(".codex"), PathBuf::from).join("config.toml");
    if let Ok(t) = std::fs::read_to_string(codex) { for (n, s) in codex_servers(&t) { add("Codex", &n, &s); } }
    out
}
/// The servers in Codex' settings: as much TOML as they need.
fn codex_servers(t: &str) -> Map<String, Value> {
    let val = |v: &str| -> Option<Value> {
        let v = v.trim(); if let Some(s) = v.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) { return Some(json!(s)); }
        if let Some(b) = v.strip_prefix('{').and_then(|v| v.strip_suffix('}')) { let mut m = Map::new(); for p in b.split(',').filter(|p| !p.trim().is_empty()) { let (k, v) = p.split_once('=')?; m.insert(k.trim().trim_matches(['"', '\'']).into(), serde_json::from_str(v.trim()).ok().or_else(|| Some(json!(v.trim().trim_matches('\'')))).unwrap()); } return Some(m.into()); }
        let v = v.trim_end_matches(']').trim_end().trim_end_matches(',').to_owned() + if v.ends_with(']') { "]" } else { "" }; serde_json::from_str(&v).or_else(|_| serde_json::from_str(&v.replace('\'', "\""))).ok()
    };
    let mut out: Map<String, Value> = Map::new(); let mut at: Option<(String, Option<String>)> = None; let mut held = String::new();
    for l in t.lines() {
        let l = l.trim(); if l.is_empty() || l.starts_with('#') { continue; }
        if held.is_empty() { if let Some(h) = l.strip_prefix('[').and_then(|h| h.split_once(']')).map(|h| h.0).filter(|_| !l.starts_with("[[")) { at = h.trim().strip_prefix("mcp_servers.").map(|r| { let (n, sub) = if let Some(q) = r.strip_prefix('"') { let (n, r) = q.split_once('"').unwrap_or((q, "")); (n, r.strip_prefix('.')) } else { r.split_once('.').map_or((r, None), |(n, s)| (n, Some(s))) }; (n.to_owned(), sub.map(str::to_owned)) }); continue; } }
        let Some((n, sub)) = &at else { continue }; held += l; if held.split_once('=').is_some_and(|(_, v)| v.trim_start().starts_with('[') && !v.trim_end().ends_with(']')) { continue; }
        let line = std::mem::take(&mut held); let Some((k, v)) = line.split_once('=') else { continue }; let Some(v) = val(v) else { continue }; let k = k.trim().trim_matches('"'); let s = out.entry(n.clone()).or_insert_with(|| json!({}));
        match sub { Some(sub) => { if !s[sub].is_object() { s[sub] = json!({}); } s[sub][k] = v; } None => s[k] = v }
    }
    out
}

// ── Starting one ──
fn command(s: &Value) -> Result<Command, String> {
    let e = env(); let name = st(s, "command"); let name = name.strip_prefix("~/").map_or(name.to_owned(), |r| show(&home().join(r))); let p = which(&name, &e).ok_or_else(|| format!("{name} was not found on this computer"))?;
    let mut c = Command::new(p); c.args(s["args"].as_array().into_iter().flatten().filter_map(Value::as_str)); c.env_clear().envs(&e); for (k, v) in s["env"].as_object().into_iter().flatten() { c.env(k, v.as_str().unwrap_or("")); }
    #[cfg(windows)] { use std::os::windows::process::CommandExt; c.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW); }
    Ok(c)
}
/// What an agent starts: the server of this name, in our place.
pub fn run(name: &str) -> i32 {
    let Some(s) = list().into_iter().find(|s| s["name"] == name) else { eprintln!("There is no MCP server named {name} in TerminalVibe's settings"); return 1 };
    let mut c = match command(&s) { Ok(c) => c, Err(e) => { eprintln!("{e}"); return 127; } };
    #[cfg(unix)] { use std::os::unix::process::CommandExt; eprintln!("{}", c.exec()); 126 }
    #[cfg(windows)] { match c.status() { Ok(s) => s.code().unwrap_or(1), Err(e) => { eprintln!("{e}"); 126 } } }
}
const HELLO: &str = "2025-06-18";
fn hello() -> [Value; 3] { [json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": HELLO, "capabilities": {}, "clientInfo": { "name": "terminalvibe", "version": env!("CARGO_PKG_VERSION") } } }), json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }), json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })] }
fn tools(v: &Value) -> Result<Value, String> { if let Some(e) = v["error"]["message"].as_str() { return Err(e.into()); } let l: Vec<&str> = v["result"]["tools"].as_array().into_iter().flatten().filter_map(|t| t["name"].as_str()).collect(); Ok(json!({ "ok": true, "tools": l })) }
/// Whether it starts, and the tools it has.
pub fn probe(name: &str) -> Value {
    let Some(s) = list().into_iter().find(|s| s["name"] == name) else { return json!({ "ok": false, "message": "It is gone" }) };
    let r = if s["url"].is_string() { web(&s) } else { local(&s) }; r.unwrap_or_else(|e| json!({ "ok": false, "message": e.lines().next().unwrap_or("").chars().take(200).collect::<String>() }))
}
fn local(s: &Value) -> Result<Value, String> {
    let mut c = command(s)?; #[cfg(unix)] { use std::os::unix::process::CommandExt; c.process_group(0); }
    let mut p = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?; let (mut i, o, mut err) = (p.stdin.take().unwrap(), p.stdout.take().unwrap(), p.stderr.take().unwrap());
    let (tx, rx) = mpsc::channel(); std::thread::spawn(move || { for l in BufReader::new(o).lines().map_while(Result::ok) { if let Ok(v) = serde_json::from_str::<Value>(&l) { if tx.send(v).is_err() { break; } } } });
    let (etx, erx) = mpsc::channel(); std::thread::spawn(move || { let mut b = vec![]; let _ = err.by_ref().take(64 << 10).read_to_end(&mut b); let _ = etx.send(String::from_utf8_lossy(&b).into_owned()); });
    let until = Instant::now() + Duration::from_secs(60); let mut go = || -> Result<Value, String> {
        let [a, b, c] = hello(); let mut say = |v: &Value| writeln!(i, "{v}").and_then(|_| i.flush()).map_err(|_| "It ended at once".to_owned());
        let wait = |id: u64| loop { let v = rx.recv_timeout(until.saturating_duration_since(Instant::now())).map_err(|e| if e == mpsc::RecvTimeoutError::Timeout { "No answer within a minute".to_owned() } else { "It ended at once".into() })?; if v["id"] == id && v["method"].is_null() { return Ok::<_, String>(v); } };
        say(&a)?; let v = wait(1)?; if let Some(e) = v["error"]["message"].as_str() { return Err(e.into()); } say(&b)?; if v["result"]["capabilities"]["tools"].is_null() { return Ok(json!({ "ok": true, "tools": [] })); } say(&c)?; tools(&wait(2)?)
    };
    let r = go(); drop(i); let pid = p.id() as i32; let end = Instant::now() + Duration::from_millis(600); while Instant::now() < end && matches!(p.try_wait(), Ok(None)) { std::thread::sleep(Duration::from_millis(30)); } crate::sys::kill_tree(pid); let _ = p.kill(); let _ = p.wait();
    r.map_err(|e| if e == "It ended at once" { erx.recv_timeout(Duration::from_millis(500)).ok().and_then(|t| t.lines().map(str::trim).rfind(|l| !l.is_empty()).map(|l| format!("It ended: {l}"))).unwrap_or(e) } else { e })
}
fn web(s: &Value) -> Result<Value, String> {
    let url = st(s, "url"); let mut session = String::new(); let mut last = Value::Null;
    for m in hello() {
        let mut r = crate::net::agent().post(url).header("Accept", "application/json, text/event-stream").header("MCP-Protocol-Version", HELLO); for (k, v) in s["headers"].as_object().into_iter().flatten() { r = r.header(k, v.as_str().unwrap_or("")); } if !session.is_empty() { r = r.header("Mcp-Session-Id", &session); }
        let mut a = r.config().timeout_global(Some(Duration::from_secs(20))).build().send_json(&m).map_err(|e| { let e = e.to_string(); if e.contains("refused") { "Nothing answers at this address".into() } else { e.trim_start_matches("io: ").to_owned() } })?; let code = a.status().as_u16(); if let Some(i) = a.headers().get("mcp-session-id").and_then(|h| h.to_str().ok()) { session = i.into(); }
        match code { 200..=299 => {} 401 | 403 => return Err("It asks for a sign-in: add its key as a header".into()), 404 | 405 => return Err(format!("No MCP server answers at this address ({code})")), _ => return Err(format!("It answered with an error ({code})")) }
        if m["id"].is_null() { continue; } let sse = a.headers().get("content-type").and_then(|h| h.to_str().ok()).is_some_and(|t| t.contains("event-stream"));
        last = if sse { BufReader::new(a.body_mut().as_reader()).lines().map_while(Result::ok).filter_map(|l| serde_json::from_str::<Value>(l.strip_prefix("data:")?).ok()).find(|v| v["id"] == m["id"]).ok_or("It gave no answer")? } else { a.body_mut().read_json().map_err(|_| "This is not an MCP server".to_owned())? };
        if let Some(e) = last["error"]["message"].as_str() { return Err(e.into()); }
        if m["id"] == 1 && last["result"]["capabilities"].is_null() { return Err("This is not an MCP server".into()); } if m["id"] == 1 && last["result"]["capabilities"]["tools"].is_null() { return Ok(json!({ "ok": true, "tools": [] })); }
    }
    tools(&last)
}

// ── For each agent, the way it takes them ──
fn runs(s: &Value) -> Vec<String> { vec![crate::chat::tools::server(), WORD.into(), st(s, "name").into()] }
/// Claude Code reads a file. It holds headers, so it is the user's alone.
pub fn for_claude(l: &[Value]) -> Vec<String> {
    if l.is_empty() { return vec![]; } let m: Map<String, Value> = l.iter().map(|s| (st(s, "name").to_owned(), if s["url"].is_string() { json!({ "type": if s["sse"] == true { "sse" } else { "http" }, "url": s["url"], "headers": s["headers"].as_object().cloned().unwrap_or_default() }) } else { let mut r = runs(s); json!({ "type": "stdio", "command": r.remove(0), "args": r }) })).collect();
    let f = config_dir().join("delegate").join("mcp-servers.json"); let _ = std::fs::create_dir_all(f.parent().unwrap()); if !f.exists() { let _ = std::fs::write(&f, "{}"); } let _ = crate::sys::set_mode(&f, 0o600); if std::fs::write(&f, json!({ "mcpServers": m }).to_string()).is_err() { return vec![]; } vec![show(&f)]
}
/// Codex takes settings as arguments: its headers come from the environment, by name.
pub fn for_codex(l: &[Value], e: &mut crate::util::Env) -> Vec<String> {
    let mut a = vec![]; for (n, s) in l.iter().enumerate() {
        let mut c = |k: &str, v: String| a.extend(["-c".to_owned(), format!("mcp_servers.{}.{k}={v}", st(s, "name"))]);
        if s["url"].is_string() { c("url", s["url"].to_string()); let h: Vec<String> = s["headers"].as_object().into_iter().flatten().enumerate().map(|(i, (k, v))| { let name = format!("TV_MCP_{n}_{i}"); e.insert(name.clone(), v.as_str().unwrap_or("").into()); format!("{}={}", json!(k), json!(name)) }).collect(); if !h.is_empty() { c("env_http_headers", format!("{{{}}}", h.join(","))); } }
        else { let mut r = runs(s); c("command", json!(r.remove(0)).to_string()); c("args", json!(r).to_string()); c("startup_timeout_sec", "60".into()); }
    }
    a
}
pub fn for_opencode(l: &[Value]) -> Map<String, Value> { l.iter().map(|s| (st(s, "name").to_owned(), if s["url"].is_string() { json!({ "type": "remote", "url": s["url"], "headers": s["headers"].as_object().cloned().unwrap_or_default(), "enabled": true }) } else { json!({ "type": "local", "command": runs(s), "enabled": true, "timeout": 60000 }) })).collect() }
pub fn for_acp(l: &[Value]) -> Vec<Value> { l.iter().map(|s| if s["url"].is_string() { json!({ "type": if s["sse"] == true { "sse" } else { "http" }, "name": s["name"], "url": s["url"], "headers": s["headers"].as_object().into_iter().flatten().map(|(k, v)| json!({ "name": k, "value": v })).collect::<Vec<_>>() }) } else { let mut r = runs(s); json!({ "name": s["name"], "command": r.remove(0), "args": r, "env": [] }) }).collect() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_is_typed() {
        assert_eq!(typed("a", "npx -y \"@x/y z\"", "A=1 'B=2 3'").unwrap(), [json!({ "name": "a", "command": "npx", "args": ["-y", "@x/y z"], "env": { "A": "1", "B": "2 3" } })]);
        assert_eq!(typed("w", "https://x.test/mcp", "Authorization: Bearer a:b; X-K: 2").unwrap(), [json!({ "name": "w", "url": "https://x.test/mcp", "headers": { "Authorization": "Bearer a:b", "X-K": "2" } })]);
        assert_eq!(typed("", r#"{"mcpServers":{"git hub":{"command":"docker","args":["run"],"env":{"T":"x"}},"w":{"type":"http","url":"https://w"}}}"#, "").unwrap(), [json!({ "name": "git_hub", "command": "docker", "args": ["run"], "env": { "T": "x" } }), json!({ "name": "w", "url": "https://w" })]);
        assert_eq!(typed("n", r#"{"command":"x"}"#, "").unwrap()[0]["name"], "n"); assert_eq!(typed("", r#""z": {"command":["x","y"]}"#, "").unwrap()[0]["args"], json!(["y"]));
        for (n, w, v) in [("", "npx", ""), ("a b", "npx", ""), ("terminalvibe", "npx", ""), ("a", "", ""), ("a", "npx", "A"), ("a", "https://x", "nope"), ("a", "{bad", ""), ("a", "{}", "")] { assert!(typed(n, w, v).is_err(), "{n} {w} {v}"); }
        for s in [typed("a", "npx -y \"@x/y z\" ''", "A=1 'B=2 3'"), typed("w", "https://x.test/mcp", "A: b; C: d")] { let s = s.unwrap().remove(0); let (w, v) = shown(&s); assert_eq!(typed(st(&s, "name"), &w, &v).unwrap()[0], s); }
    }
    #[test]
    fn codex_file() {
        let m = codex_servers("model = \"x\"\n[mcp_servers.a]\ncommand = \"npx\"\nargs = [\n  \"-y\",\n  'b',\n]\n\n[mcp_servers.a.env]\nK = \"v\"\n[other]\ncommand = \"no\"\n[mcp_servers.\"b.c\"]\nurl = \"https://b\"\nhttp_headers = { \"X\" = \"1\" }\n");
        assert_eq!(Value::from(m), json!({ "a": { "command": "npx", "args": ["-y", "b"], "env": { "K": "v" } }, "b.c": { "url": "https://b", "http_headers": { "X": "1" } } }));
    }
    #[test]
    fn for_agents() {
        let l = [json!({ "name": "a", "command": "x", "env": { "K": "secret" } }), json!({ "name": "w", "url": "https://w", "headers": { "Authorization": "secret" } })]; let mut e = crate::util::Env::default(); let c = for_codex(&l, &mut e);
        assert!(c.contains(&"mcp_servers.w.env_http_headers={\"Authorization\"=\"TV_MCP_1_0\"}".to_owned()), "{c:?}"); assert!(!c.join(" ").contains("secret")); assert_eq!(e["TV_MCP_1_0"], "secret");
        assert!(!json!(for_acp(&l[..1])).to_string().contains("secret")); assert_eq!(for_opencode(&l)["w"]["type"], "remote");
    }
}
