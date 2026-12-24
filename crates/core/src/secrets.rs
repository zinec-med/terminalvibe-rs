//! Secrets an agent asked the user for. In this process's memory only: never written to disk, never returned to agents,
//! never shown to the page again, gone when their pane closes.
use crate::sys::libc;
use crate::shells::terminal_env;
use crate::util::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Read;
use crate::sys::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

// Variables that can hijack execution, loaders, shells, git, proxies, TLS trust, or our own and the agents' internals.
const BLOCKED: &[&str] = &["PATH", "PATHEXT", "COMSPEC", "IFS", "ENV", "BASH_ENV", "PROMPT_COMMAND", "ZDOTDIR", "SHELL", "SHELLOPTS", "BASHOPTS", "PS4", "CDPATH", "GLOBIGNORE", "NODE_OPTIONS", "NODE_PATH",
    "NODE_EXTRA_CA_CERTS", "NODE_TLS_REJECT_UNAUTHORIZED", "PYTHONSTARTUP", "PYTHONPATH", "PYTHONHOME", "RUBYOPT", "RUBYLIB", "PERL5OPT", "PERL5LIB", "GIT_SSH", "GIT_SSH_COMMAND", "GIT_EXEC_PATH",
    "GIT_TEMPLATE_DIR", "GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM", "EDITOR", "VISUAL", "PAGER", "BROWSER", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY", "SSL_CERT_FILE", "SSL_CERT_DIR",
    "CURL_HOME", "HOME", "USER", "USERNAME", "LOGNAME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "SYSTEMROOT", "WINDIR", "TEMP", "TMP", "TMPDIR", "WSLENV", "TERM", "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION", "COLORTERM", "CLAUDE_CONFIG_DIR", "CODEX_HOME", "OPENCODE_CONFIG_CONTENT", "ZCODE_PERSONAL_PROVIDER_CONFIG_FILE", "MCP_TOOL_TIMEOUT"];
const BLOCKED_PREFIXES: [&str; 5] = ["TERMINALVIBE_", "LD_", "DYLD_", "ELECTRON_", "CLAUDE_CODE_"];
const MAX_OUTPUT: usize = 256 * 1024;
const GRANT_TTL: Duration = Duration::from_secs(30);

type Bag = BTreeMap<String, String>;
#[derive(Default)]
struct Store { scopes: BTreeMap<String, Bag>, grants: BTreeMap<String, (Bag, Instant)> }
static STORE: Mutex<Store> = Mutex::new(Store { scopes: BTreeMap::new(), grants: BTreeMap::new() });

pub fn is_env_name(n: &str) -> bool { n.len() <= 128 && n.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && n.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') }
pub fn check_name(v: &Value) -> Res<String> {
    let n = v.as_str().filter(|n| is_env_name(n)).ok_or("Secret variable name must match /^[A-Za-z_][A-Za-z0-9_]{0,127}$/")?;
    let up = n.to_uppercase();
    if BLOCKED.contains(&up.as_str()) || BLOCKED_PREFIXES.iter().any(|p| up.starts_with(p)) { return Err(format!("Environment variable {n} is reserved and cannot be used as a secret")); }
    Ok(n.into())
}
pub fn check_names(v: &Value) -> Res<Vec<String>> {
    let l = v.as_array().filter(|l| (1..=16).contains(&l.len())).ok_or("secrets must be a non-empty array of 1–16 variable names")?;
    let mut out: Vec<String> = vec![];
    for i in l { let n = check_name(i)?; if !out.contains(&n) { out.push(n); } }
    Ok(out)
}
fn pane_of(p: &Value) -> Option<String> { p["paneId"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(128).collect()) }
#[derive(Clone)]
pub struct Request { pub name: String, pub reason: String, pub replace: bool, pub pane: Option<String> }
pub fn check_request(p: &Value) -> Res<Request> {
    if !p.is_object() { return Err("Secret request parameters are required".into()); }
    let name = check_name(&p["name"])?;
    let reason = match &p["reason"] { Value::Null => "", Value::String(s) if s.trim().chars().count() <= 500 => s.trim(), _ => return Err("reason must be a string up to 500 characters".into()) };
    if !p["replace"].is_null() && !p["replace"].is_boolean() { return Err("replace must be a boolean".into()); }
    Ok(Request { name, reason: reason.into(), replace: p["replace"] == true, pane: pane_of(p) })
}

fn scope(pane: Option<&str>) -> String { pane.map(str::trim).filter(|p| !p.is_empty()).unwrap_or("__unscoped__").into() }
pub fn set(pane: Option<&str>, name: &str, value: &str) -> Res<()> {
    if value.is_empty() { return Err("Secret value must not be empty".into()); }
    if value.len() > 16384 { return Err("Secret value exceeds 16384 bytes".into()); }
    let mut s = STORE.lock().unwrap();
    let bag = s.scopes.entry(scope(pane)).or_default();
    if !bag.contains_key(name) && bag.len() >= 64 { return Err("Too many secrets stored for this pane (max 64)".into()); }
    bag.insert(name.into(), value.into());
    Ok(())
}
pub fn has(pane: Option<&str>, name: &str) -> bool { STORE.lock().unwrap().scopes.get(&scope(pane)).is_some_and(|b| b.contains_key(name)) }
pub fn names(pane: Option<&str>) -> Vec<String> { STORE.lock().unwrap().scopes.get(&scope(pane)).map(|b| b.keys().cloned().collect()).unwrap_or_default() }
fn resolve_env(pane: Option<&str>, names: &[String]) -> Res<Bag> {
    let s = STORE.lock().unwrap();
    let bag = s.scopes.get(&scope(pane));
    let missing: Vec<&str> = names.iter().filter(|n| !bag.is_some_and(|b| b.contains_key(*n))).map(String::as_str).collect();
    if !missing.is_empty() { return Err(format!("Secret(s) not available for this pane: {}. Request them first with request_secret (or tv.js secret-request).", missing.join(", "))); }
    Ok(names.iter().map(|n| (n.clone(), bag.unwrap()[n].clone())).collect())
}
/// A single-use ticket for one launch, so values never pass through the page.
fn issue_grant(pane: Option<&str>, names: &[String]) -> Res<String> {
    let env = resolve_env(pane, names)?;
    let id = hex(&random_bytes::<24>());
    let mut s = STORE.lock().unwrap();
    s.grants.retain(|_, g| g.1 > Instant::now());
    s.grants.insert(id.clone(), (env, Instant::now() + GRANT_TTL));
    Ok(id)
}
pub fn consume_grant(id: &str) -> Option<Bag> { STORE.lock().unwrap().grants.remove(id).filter(|g| g.1 > Instant::now()).map(|g| g.0) }
pub fn revoke_pane(pane: &str) { STORE.lock().unwrap().scopes.remove(pane.trim()); }
pub fn clear() { *STORE.lock().unwrap() = Store::default(); }

/// Each leaf's `secrets: [...]` becomes a `secretGrant`. All are checked before any ticket is made.
pub fn prepare_launch(plan: &Value) -> Res<Value> {
    let pane = pane_of(plan);
    fn visit(n: &mut Value, f: &mut dyn FnMut(&mut Value) -> Res<()>) -> Res<()> {
        if let Some(c) = n.get_mut("children").and_then(Value::as_array_mut) { for c in c { visit(c, f)?; } return Ok(()); }
        if n["secrets"].is_array() { f(n)?; }
        Ok(())
    }
    let mut out = plan.clone();
    visit(&mut out["layout"], &mut |n| resolve_env(pane.as_deref(), &check_names(&n["secrets"])?).map(|_| ()))?;
    visit(&mut out["layout"], &mut |n| { let l = check_names(&n["secrets"])?; let m = n.as_object_mut().unwrap(); m.shift_remove("secrets"); m.insert("secretGrant".into(), issue_grant(pane.as_deref(), &l)?.into()); Ok(()) })?;
    Ok(out)
}

/// Every spelling of the stored values that output could carry, longest first.
fn needles() -> Vec<(String, String)> {
    use base64::Engine;
    let mut out: Vec<(String, String)> = vec![];
    for (name, v) in STORE.lock().unwrap().scopes.values().flatten() {
        let mut push = |n: String| { if !n.is_empty() && !out.iter().any(|(o, _)| *o == n) { out.push((n, format!("[REDACTED:{name}]"))); } };
        let len = v.encode_utf16().count();
        if len >= 3 { push(v.clone()); }
        if v.trim().encode_utf16().count() >= 3 { push(v.trim().into()); }
        if len < 4 { continue; }
        let pct = |keep: &[u8]| v.bytes().map(|c| if c.is_ascii_alphanumeric() || keep.contains(&c) { (c as char).to_string() } else { format!("%{c:02X}") }).collect::<String>();
        push(pct(b"-_.!~*'()"));
        push(b64(v.as_bytes()));
        push(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v));
        push(hex(v.as_bytes()));
        push(hex(v.as_bytes()).to_uppercase());
        let j = json!(v).to_string();
        push(j[1..j.len() - 1].into());
    }
    out.sort_by_key(|n| std::cmp::Reverse(n.0.len()));
    out
}
pub fn redact(text: &str) -> String { needles().iter().fold(text.to_owned(), |t, (n, tag)| if t.contains(n.as_str()) { t.replace(n.as_str(), tag) } else { t }) }
/// Where to end truncated output so it never stops partway through a secret, which redact() would not recognize.
fn safe_end(t: &str, needles: &[(String, String)]) -> usize {
    let mut end = t.len();
    for (n, _) in needles {
        for l in (t.len() - end + 1..=n.len().min(t.len())).rev() { if n.is_char_boundary(l) && t.ends_with(&n[..l]) { end = t.len() - l; break; } }
    }
    loop { // moving the end back must not split another secret that overlaps it
        let before = end;
        for (n, _) in needles {
            let from = (0..=(end + 1).saturating_sub(n.len())).rev().find(|i| t.is_char_boundary(*i)).unwrap_or(0);
            if let Some(at) = t[from..].find(n.as_str()).map(|i| i + from) { if at < end { end = at; } }
        }
        if end == before { return end; }
    }
}

/// Run a command with secrets in its environment; the answer never contains them.
pub fn exec(p: &Value) -> Res<Value> {
    if !p.is_object() { return Err("secret-exec parameters are required".into()); }
    let secrets = check_names(&p["secrets"])?;
    if p["argv"].is_null() == p["command"].is_null() { return Err("Specify either argv (array) or command (string), not both".into()); }
    let argv: Vec<String> = if let Some(c) = p.get("command").filter(|c| !c.is_null()) {
        let c = c.as_str().filter(|c| !c.trim().is_empty() && !c.contains('\0') && c.len() <= 32768).ok_or("command must be a non-empty string")?;
        if cfg!(windows) { vec!["powershell.exe".into(), "-NoProfile".into(), "-NonInteractive".into(), "-Command".into(), c.into()] } else { vec!["/bin/sh".into(), "-c".into(), c.into()] }
    } else {
        p["argv"].as_array().and_then(|a| a.iter().map(|x| x.as_str().filter(|s| !s.contains('\0')).map(str::to_owned)).collect::<Option<Vec<_>>>()).filter(|a| a.first().is_some_and(|f| !f.is_empty())).ok_or("argv must be a non-empty array of strings")?
    };
    let cwd = p["cwd"].as_str().map(Path::new).filter(|c| c.is_absolute() && c.is_dir()).ok_or("cwd must be an existing absolute directory")?;
    let ms = match &p["timeoutMs"] { Value::Null => 60000.0, v => v.as_f64().filter(|n| (1000.0..=300000.0).contains(n)).ok_or("timeoutMs must be between 1000 and 300000")? };
    let bag = resolve_env(pane_of(p).as_deref(), &secrets)?;
    let mut e = terminal_env(&env());
    e.remove("TERMINALVIBE_CONTROL_FILE"); // the command must not reach the control API
    e.remove("TERMINALVIBE_PANE_ID");
    e.extend(bag);
    let bin = which(&argv[0], &e).ok_or_else(|| redact(&format!("spawn {} ENOENT", argv[0])))?;
    let mut child = crate::sys::command(bin).args(&argv[1..]).current_dir(cwd).env_clear().envs(&e).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0).spawn().map_err(|e| redact(&e.to_string()))?;
    fn read(mut r: impl Read + Send + 'static) -> std::thread::JoinHandle<(Vec<u8>, bool)> {
        std::thread::spawn(move || {
            let (mut out, mut b, mut cut) = (vec![], [0; 8192], false);
            while let Ok(n @ 1..) = r.read(&mut b) { let room = MAX_OUTPUT - out.len(); out.extend(&b[..n.min(room)]); cut |= n >= room; }
            (out, cut)
        })
    }
    let (o, er) = (read(child.stdout.take().unwrap()), read(child.stderr.take().unwrap()));
    let end = Instant::now() + Duration::from_millis(ms as u64);
    let mut timed_out = false;
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? { if o.is_finished() && er.is_finished() || timed_out { break s; } }
        if Instant::now() >= end && !timed_out { timed_out = true; unsafe { libc::kill(-(child.id() as i32), libc::SIGTERM); } }
        std::thread::sleep(Duration::from_millis(5));
    };
    let text = |(b, cut): (Vec<u8>, bool)| {
        if !cut { return redact(&String::from_utf8_lossy(&b)); }
        let valid = match std::str::from_utf8(&b) { Err(e) if e.error_len().is_none() => e.valid_up_to(), _ => b.len() }; // a character cut at the limit
        let t = String::from_utf8_lossy(&b[..valid]).into_owned();
        redact(&t[..safe_end(&t, &needles())])
    };
    let (o, er) = (o.join().unwrap_or_default(), er.join().unwrap_or_default());
    let truncated = o.1 || er.1;
    let sig = status.signal().map(|s| match s { 15 => "SIGTERM".into(), 9 => "SIGKILL".into(), 2 => "SIGINT".into(), 1 => "SIGHUP".into(), 11 => "SIGSEGV".into(), 6 => "SIGABRT".into(), n => format!("SIG{n}") });
    Ok(json!({ "exitCode": status.code(), "signal": sig, "timedOut": timed_out, "truncated": truncated, "secretsUsed": secrets, "stdout": text(o), "stderr": text(er) }))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn values_never_come_back() {
        set(Some("p1"), "API_KEY", "s3cr3t/value+x").unwrap();
        assert!(check_name(&json!("ld_preload")).is_err() && check_name(&json!("1A")).is_err());
        assert!(exec(&json!({"secrets":["API_KEY"],"command":"true","cwd":"/tmp"})).unwrap_err().contains("not available for this pane"));
        let r = exec(&json!({"secrets":["API_KEY"],"command":"echo $API_KEY; printf %s \"$API_KEY\" | base64; echo err $API_KEY >&2; exit 4","cwd":"/tmp","paneId":"p1"})).unwrap();
        assert_eq!(r["stdout"], "[REDACTED:API_KEY]\n[REDACTED:API_KEY]\n");
        assert_eq!((r["stderr"].as_str(), r["exitCode"].as_i64()), (Some("err [REDACTED:API_KEY]\n"), Some(4)));
        let r = exec(&json!({"secrets":["API_KEY"],"command":"printf '%*s' 262139 ''; printf %s \"$API_KEY\"","cwd":"/tmp","paneId":"p1"})).unwrap();
        assert!(r["truncated"] == true && !r["stdout"].as_str().unwrap().contains("s3c"));
        let r = exec(&json!({"secrets":["API_KEY"],"argv":["sleep","9"],"timeoutMs":1000,"cwd":"/tmp","paneId":"p1"})).unwrap();
        assert!(r["timedOut"] == true && r["signal"] == "SIGTERM");
        let plan = prepare_launch(&json!({"paneId":"p1","layout":{"split":"row","children":[{"name":"a","secrets":["API_KEY"]},{"name":"b"}]}})).unwrap();
        assert!(!plan.to_string().contains("s3cr") && plan["layout"]["children"][0]["secrets"].is_null());
        let g = plan["layout"]["children"][0]["secretGrant"].as_str().unwrap();
        assert_eq!(consume_grant(g).unwrap()["API_KEY"], "s3cr3t/value+x");
        assert!(consume_grant(g).is_none());
        revoke_pane("p1");
        assert!(!has(Some("p1"), "API_KEY"));
    }
}
