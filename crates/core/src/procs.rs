//! What runs inside a terminal, from /proc.
#[cfg(unix)]
use crate::sys::libc;
use crate::util::*;
use serde_json::{json, Value};
#[cfg(unix)]
use std::collections::HashMap;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::sync::Mutex;
#[cfg(unix)]
use std::time::{Duration, Instant};

#[cfg(unix)]
const PF_FORKNOEXEC: u64 = 0x40;

pub fn is_shell(s: &str) -> bool {
    matches!(s, "bash" | "zsh" | "sh" | "fish" | "dash" | "ash" | "ksh" | "tcsh" | "csh" | "pwsh" | "powershell" | "cmd" | "wsl" | "nu")
}
fn is_interpreter(s: &str) -> bool {
    matches!(s, "node" | "nodejs" | "python" | "python3" | "python2" | "ruby" | "perl" | "php" | "deno" | "bun" | "lua")
}

#[cfg(unix)]
pub struct Stat { pub comm: String, pub pgrp: i32, pub tpgid: i32, pub flags: u64 }

#[cfg(target_os = "macos")]
pub fn stat(pid: i32) -> Option<Stat> { let p = crate::sys::process(pid)?; Some(Stat { comm: p.name, pgrp: p.pgrp, tpgid: p.tpgid, flags: if p.execed { 0 } else { PF_FORKNOEXEC } }) }
#[cfg(target_os = "linux")]
/// /proc/<pid>/stat is "pid (comm) state ppid …"; comm may hold parentheses, so it spans the first '(' to the LAST ')'.
pub fn stat(pid: i32) -> Option<Stat> {
    let b = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
    let s = String::from_utf8_lossy(&b);
    let (open, close) = (s.find('(')?, s.rfind(')')?);
    let f: Vec<&str> = s.get(close + 2..)?.split(' ').collect();
    Some(Stat { comm: s[open + 1..close].trim().to_owned(), pgrp: f.get(2)?.parse().ok()?, tpgid: f.get(5)?.parse().ok()?, flags: f.get(6)?.parse().unwrap_or(0) })
}
#[cfg(windows)]
pub use crate::sys::args as argv;
#[cfg(target_os = "macos")]
pub fn argv(pid: i32) -> Vec<String> { let mut l = crate::sys::args_env(pid).0; l.retain(|a| !a.is_empty()); l }
#[cfg(target_os = "linux")]
pub fn argv(pid: i32) -> Vec<String> {
    let b = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    b.split(|c| *c == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect()
}

fn strip_script_ext(name: &str) -> &str {
    for e in [".js", ".mjs", ".cjs", ".ts", ".py", ".rb", ".pl", ".lua", ".php", ".sh"] {
        if name.len() > e.len() && name.is_char_boundary(name.len() - e.len()) && name[name.len() - e.len()..].eq_ignore_ascii_case(e) { return &name[..name.len() - e.len()]; }
    }
    name
}
/// The script or module an interpreter runs, not "node" or "python".
fn display_name(pid: i32, comm: &str) -> String {
    if comm == "zcode-cli" { return "zcode".into(); }
    if !is_interpreter(comm) { return comm.into(); }
    let a = argv(pid);
    for i in 1..a.len() {
        if a[i] == "-m" { if let Some(m) = a.get(i + 1) { return m.clone(); } }
        if a[i].starts_with('-') { continue; }
        let base = crate::sys::base(a[i].trim_end_matches('/'));
        let name = strip_script_ext(base);
        if !name.is_empty() { return name.into(); }
    }
    comm.into()
}

/// The same for a command line as it was typed.
pub fn short_command(c: &str) -> String {
    let (mut a, mut now, mut q, mut any) = (vec![], String::new(), None, false);
    for x in c.trim().chars() { match q { Some(e) if e == x => q = None, None if x == '"' || x == '\'' => { q = Some(x); any = true; } None if x.is_whitespace() => if any { a.push(std::mem::take(&mut now)); any = false; }, _ => { now.push(x); any = true; } } } if any { a.push(now); }
    let last = |s: &str| s.rsplit(['/', '\\']).next().unwrap_or(s).to_owned(); let Some(first) = a.first().map(|s| last(s)) else { return "Process".into() }; let base = if first.to_lowercase().ends_with(".exe") { first[..first.len() - 4].to_owned() } else { first };
    if !is_interpreter(base.to_lowercase().trim_end_matches(|c: char| c.is_ascii_digit() || c == '.')) { return if base.is_empty() { "Process".into() } else { base }; }
    for i in 1..a.len() { if a[i] == "-m" { if let Some(m) = a.get(i + 1) { return m.clone(); } } if a[i].starts_with('-') { continue; } let n = last(&a[i]); let n = strip_script_ext(&n); if !n.is_empty() { return n.into(); } } base
}
#[test] fn short_commands() { for (c, n) in [("node /srv/app/server.js --port 3000", "server"), ("python3.12 -m http.server 80", "http.server"), ("\"C:\\Program Files\\nodejs\\node.exe\" vite.mjs", "vite"), ("/usr/bin/redis-server *:6379", "redis-server"), ("node -e 'x'", "x"), ("", "Process")] { assert_eq!(short_command(c), n, "{c}"); } }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info { pub running: bool, pub name: Option<String> }
impl Info { pub fn json(&self) -> Value { json!({ "running": self.running, "name": self.name }) } }

#[cfg(unix)]
pub fn running_info(pid: i32) -> Info {
    let idle = Info::default();
    if pid <= 1 { return idle; }
    let Some(s) = stat(pid) else { return Info { running: true, name: None } }; // cannot inspect: assume busy
    // Just after fork the child is still a copy of this app until exec starts the shell.
    if s.flags & PF_FORKNOEXEC != 0 { return idle; }
    if !is_shell(&s.comm) { return Info { running: true, name: Some(display_name(pid, &s.comm)) }; }
    // At an idle prompt the shell's own group owns the terminal; a job's group takes over while it runs.
    if s.tpgid != 0 && s.tpgid != s.pgrp { return Info { running: true, name: stat(s.tpgid).map(|j| display_name(s.tpgid, &j.comm)) }; }
    idle
}

/// Windows has no foreground job: a shell is busy while something other than shells and their helpers runs under it.
#[cfg(windows)]
fn job(pid: i32) -> Option<(i32, String)> {
    let all = crate::sys::recent();
    let idle = |n: &str| is_shell(n) || matches!(n, "wslhost" | "wslrelay" | "conhost" | "openconsole" | "windowsterminal");
    let agent = |n: &str| matches!(n, "claude" | "codex" | "gemini" | "agy" | "opencode" | "cursor-agent" | "copilot" | "amp" | "qwen" | "aider" | "zcode");
    let me = all.iter().find(|p| p.pid == pid)?;
    let mut level = vec![me];
    for _ in 0..5 {
        let mut next = vec![];
        for p in level {
            let n = p.name.to_lowercase();
            if idle(&n) { next.extend(all.iter().filter(|k| k.ppid == p.pid)); continue; }
            // An agent under an interpreter or launcher gives the job its name.
            if !agent(&n) { let (mut l, mut i) = (vec![p], 0); while i < l.len() && l.len() < 64 { let up = l[i].pid; l.extend(all.iter().filter(|k| k.ppid == up)); i += 1; if let Some(a) = l.get(i).filter(|a| agent(&a.name.to_lowercase())) { return Some((a.pid, a.name.clone())); } } }
            return Some((p.pid, display_name(p.pid, &p.name)));
        }
        level = next;
    }
    None
}
#[cfg(windows)]
pub fn running_info(pid: i32) -> Info {
    if pid <= 1 { return Info::default(); }
    if !alive(pid) { return Info { running: true, name: None }; }
    job(pid).map_or_else(Info::default, |j| Info { running: true, name: Some(j.1) })
}
#[cfg(windows)]
pub fn foreground_pid(pid: i32) -> Option<i32> { job(pid).map(|j| j.0) }
#[cfg(unix)]
/// The PTY's foreground job: the agent typed at the shell, or the PTY's own child when it was exec'd.
pub fn foreground_pid(pid: i32) -> Option<i32> {
    if pid <= 1 { return None; }
    let Some(s) = stat(pid) else { return Some(pid) };
    if !is_shell(&s.comm) { return Some(pid); }
    (s.tpgid > 1).then_some(s.tpgid)
}

/// With the foreground pid and command line, for the close and quit confirmations.
pub fn running_details(pid: i32) -> Value {
    let info = running_info(pid);
    let mut v = info.json();
    if info.running {
        if let Some(fg) = foreground_pid(pid) {
            let c = argv(fg).join(" ");
            v["pid"] = json!(fg);
            v["command"] = if c.trim().is_empty() { Value::Null } else { json!(c.trim()) };
        }
    }
    v
}

#[cfg(windows)]
pub fn working_directory(pid: i32) -> Option<PathBuf> { [foreground_pid(pid).unwrap_or(pid), pid].into_iter().find_map(|p| crate::sys::cwd(p).filter(|d| d.is_absolute() && d.is_dir())) }
#[cfg(unix)]
/// Where the foreground job of a terminal works. Read at spawn time: a reported cwd can lag behind `cd` or a TUI.
pub fn working_directory(pid: i32) -> Option<PathBuf> {
    static MEMO: Mutex<Option<HashMap<i32, (Instant, PathBuf)>>> = Mutex::new(None);
    if pid <= 1 { return None; }
    let mut memo = MEMO.lock().unwrap();
    let memo = memo.get_or_insert_with(HashMap::new);
    if let Some((at, d)) = memo.get(&pid) { if at.elapsed() < Duration::from_secs(1) { return Some(d.clone()); } }
    let s = stat(pid);
    if s.as_ref().is_some_and(|s| s.flags & PF_FORKNOEXEC != 0) { return None; }
    let fg = s.map(|s| s.tpgid).filter(|t| *t > 1).unwrap_or(pid);
    let dir = [fg, pid].into_iter().find_map(|p| crate::sys::cwd(p).filter(|d| d.is_absolute() && d.is_dir()))?;
    memo.retain(|_, (at, _)| at.elapsed() < Duration::from_secs(1));
    memo.insert(pid, (Instant::now(), dir.clone()));
    Some(dir)
}

#[cfg(windows)]
pub fn alive(pid: i32) -> bool { pid > 1 && crate::sys::alive(pid) }
#[cfg(unix)]
pub fn alive(pid: i32) -> bool {
    pid > 1 && (unsafe { libc::kill(pid, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM))
}

// ── The model, effort and session of an agent started by hand in a terminal: its flags, else its config files ──

fn flag(argv: &[String], names: &[&str]) -> Option<String> {
    let mut value = None;
    for (i, a) in argv.iter().enumerate() {
        for n in names {
            if a == n { if let Some(v) = argv.get(i + 1) { value = Some(v.clone()); } }
            else if let Some(v) = a.strip_prefix(n).and_then(|r| r.strip_prefix('=')) { value = Some(v.into()); }
        }
    }
    value
}
fn codex_override(argv: &[String], key: &str) -> Option<String> {
    let mut value = None;
    for (i, a) in argv.iter().enumerate() {
        let kv = if a == "-c" || a == "--config" { argv.get(i + 1).map(String::as_str) } else { a.strip_prefix("--config=") };
        if let Some((k, v)) = kv.and_then(|kv| kv.split_once('=')) { if k.trim_end() == key { value = Some(v.trim().trim_matches('"').to_owned()); } }
    }
    value
}
fn toml_top(text: &str, key: &str) -> Option<String> {
    for line in text.lines() {
        if line.trim_start().starts_with('[') { break; }
        if let Some((k, v)) = line.split_once('=') { if k.trim() == key { return Some(v.trim().strip_prefix('"')?.split('"').next()?.to_owned()); } }
    }
    None
}
pub fn is_uuid(s: &str) -> bool {
    s.len() == 36 && s.bytes().enumerate().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { c == b'-' } else { c.is_ascii_hexdigit() })
}
pub fn agent_settings(harness: &str, argv: &[String], cwd: Option<&Path>, home: &Path, env: &Env) -> Value {
    let set = |k: &str| env.get(k).filter(|v| !v.is_empty()).cloned();
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let mut out = serde_json::Map::new();
    let mut put = |k: &str, v: Option<String>| { if let Some(v) = v { out.insert(k.into(), v.into()); } };
    if harness == "claude" {
        let config = set("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| home.join(".claude"));
        let mut files = vec![config.join("settings.json")];
        if let Some(c) = cwd { files.extend([c.join(".claude/settings.json"), c.join(".claude/settings.local.json")]); }
        let (mut model, mut effort) = (None, None);
        for f in files {
            let v: Value = serde_json::from_str(&read(f)).unwrap_or_default();
            if let Some(m) = v["model"].as_str() { model = Some(m.to_owned()); }
            if let Some(e) = v["effortLevel"].as_str() { effort = Some(e.to_owned()); }
        }
        put("model", flag(argv, &["--model"]).or_else(|| set("ANTHROPIC_MODEL")).or(model));
        put("effort", flag(argv, &["--effort"]).or(effort));
        let id = flag(argv, &["--resume", "-r", "--session-id"]).filter(|i| is_uuid(i));
        out.insert("sessionId".into(), json!(id));
        out.insert("resumeLast".into(), json!(argv.iter().any(|a| a == "-c" || a == "--continue")));
    } else if harness == "codex" {
        let toml = read(set("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".codex")).join("config.toml"));
        put("model", flag(argv, &["-m", "--model"]).or_else(|| codex_override(argv, "model")).or_else(|| toml_top(&toml, "model")));
        put("effort", codex_override(argv, "model_reasoning_effort").or_else(|| toml_top(&toml, "model_reasoning_effort")));
        let next = argv.iter().position(|a| a == "resume").and_then(|i| argv.get(i + 1));
        out.insert("sessionId".into(), json!(next.filter(|n| is_uuid(n))));
        out.insert("resumeLast".into(), json!(next.is_some_and(|n| n == "--last")));
    }
    Value::Object(out)
}
pub fn pty_agent_settings(harness: &str, pty: i32) -> Value {
    let a = foreground_pid(pty).map(argv).unwrap_or_default();
    agent_settings(harness, &a, working_directory(pty).as_deref(), &home(), &env())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(a: &[&str]) -> Vec<String> { a.iter().map(|s| s.to_string()).collect() }

    // The original's own cases (electron/agent-settings.js).
    #[test]
    fn agent_settings_from_flags_and_files() {
        let h = std::env::temp_dir().join(format!("tv-as-{}", uuid()));
        std::fs::create_dir_all(h.join(".claude")).unwrap();
        std::fs::create_dir_all(h.join(".codex")).unwrap();
        std::fs::write(h.join(".claude/settings.json"), r#"{"model":"opus","effortLevel":"medium"}"#).unwrap();
        std::fs::write(h.join(".codex/config.toml"), "model = \"gpt-x-luna\"\nmodel_reasoning_effort = \"high\"\n[profiles.x]\nmodel = \"other\"\n").unwrap();
        let e = Env::new();
        let id = "01234567-1234-1234-1234-123456789abc";
        let s = |harness: &str, a: &[&str]| agent_settings(harness, &v(a), None, &h, &e);
        assert_eq!(s("claude", &["claude"]), json!({"model":"opus","effort":"medium","sessionId":null,"resumeLast":false}));
        assert_eq!(s("claude", &["claude", "--model=m", "--effort", "high"])["effort"], "high");
        assert_eq!(s("claude", &["claude", "--resume", id])["sessionId"], id);
        assert_eq!(s("claude", &["claude", "-c"])["resumeLast"], true);
        assert_eq!(s("codex", &["codex"]), json!({"model":"gpt-x-luna","effort":"high","sessionId":null,"resumeLast":false}));
        assert_eq!(s("codex", &["codex", "-m", "g", "-c", "model_reasoning_effort=\"low\""])["effort"], "low");
        assert_eq!(s("codex", &["codex", "resume", "--last"])["resumeLast"], true);
        std::fs::remove_dir_all(h).unwrap();
    }
    #[test]
    fn own_process() {
        let i = running_info(std::process::id() as i32);
        assert!(i.running && i.name.is_some());
        assert_eq!(running_info(0), Info::default());
    }
}
