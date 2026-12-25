//! One-off questions to the agents' own command lines: signing in, plan usage, a title for a chat.
use crate::sys::libc;
use crate::transcript::{num, text, time, truthy};
use crate::util::*;
use crate::{config, git, providers};
use serde_json::{json, Map, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

// ── Signing in ──
#[derive(Default)]
struct Login { pid: i32, stdin: Mutex<Option<ChildStdin>>, state: Mutex<(String, Option<String>, bool, Option<Value>)>, changed: Condvar, code: bool }
static LOGIN: Mutex<Option<Arc<Login>>> = Mutex::new(None);
fn login_url(out: &str) -> Option<String> { re!(r"(https://\S+/authorize\?\S+)\s").captures(out).map(|m| m[1].into()) }
fn last_line(out: &str) -> String { let o = re!(r"\x1b\[[0-9;?]*[a-zA-Z]").replace_all(out, ""); let l = o.trim().lines().last().unwrap_or("").to_owned(); re!(r"^Paste code[^>]*>\s*").replace(&l, "").trim().into() }
/// { url, code } once the browser step is waiting, or { error }. One sign-in at a time.
pub fn login_start(harness: &str, bin: &str, env: &Env) -> Value {
    login_cancel();
    let args: &[&str] = match harness { "claude" => &["auth", "login"], "codex" => &["login"], _ => return json!({ "error": "This agent has no sign-in command." }) };
    let missing = || json!({ "error": "The agent is not installed." });
    let Some(p) = which(bin, env) else { return missing() };
    let mut c = match crate::sys::command(p).args(args).env_clear().envs(env).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() { Ok(c) => c, Err(e) if e.kind() == std::io::ErrorKind::NotFound => return missing(), Err(e) => return json!({ "error": e.to_string() }) };
    let l = Arc::new(Login { pid: c.id() as i32, stdin: Mutex::new(c.stdin.take()), code: harness == "claude", ..Default::default() });
    *LOGIN.lock().unwrap() = Some(l.clone());
    let read = |mut r: Box<dyn Read + Send>, l: Arc<Login>| std::thread::spawn(move || {
        let mut b = [0; 4096];
        while let Ok(n) = r.read(&mut b) {
            if n == 0 { break; }
            let mut s = l.state.lock().unwrap();
            s.0.push_str(&String::from_utf8_lossy(&b[..n]));
            if s.0.len() > 20000 { let mut i = s.0.len() - 20000; while !s.0.is_char_boundary(i) { i += 1; } s.0.drain(..i); }
            if s.1.is_none() { s.1 = login_url(&s.0); if s.1.is_some() { l.changed.notify_all(); } }
        }
    });
    let (a, b) = (read(Box::new(c.stdout.take().unwrap()), l.clone()), read(Box::new(c.stderr.take().unwrap()), l.clone()));
    let me = l.clone();
    std::thread::spawn(move || {
        let _ = (a.join(), b.join());
        let ok = c.wait().is_ok_and(|s| s.success());
        let mut s = me.state.lock().unwrap();
        let why = if s.1.is_none() || s.2 { last_line(&s.0) } else { String::new() };
        s.3 = Some(if ok { json!({ "ok": true }) } else { json!({ "error": if why.is_empty() { "Sign-in did not finish." } else { &why } }) });
        me.changed.notify_all();
        drop(s);
        let mut cur = LOGIN.lock().unwrap();
        if cur.as_ref().is_some_and(|c| Arc::ptr_eq(c, &me)) { *cur = None; }
    });
    let s = l.changed.wait_while(l.state.lock().unwrap(), |s| s.1.is_none() && s.3.is_none()).unwrap();
    match (&s.1, &s.3) { (Some(u), _) => json!({ "url": u, "code": l.code }), (_, Some(r)) => r.clone(), _ => unreachable!() }
}
pub fn login_wait() -> Value {
    let Some(l) = LOGIN.lock().unwrap().clone() else { return json!({ "error": "No sign-in in progress." }) };
    let s = l.changed.wait_while(l.state.lock().unwrap(), |s| s.3.is_none()).unwrap();
    s.3.clone().unwrap()
}
/// The code the sign-in page showed, when the browser couldn't reach the CLI.
pub fn login_code(code: &str) -> bool {
    let Some(l) = LOGIN.lock().unwrap().clone() else { return false };
    let code: String = code.trim().chars().filter(|c| !matches!(c, '\r' | '\n')).collect();
    if code.is_empty() { return false; }
    l.state.lock().unwrap().2 = true;
    if let Some(i) = l.stdin.lock().unwrap().as_mut() { let _ = writeln!(i, "{code}"); }
    true
}
pub fn login_cancel() { if let Some(l) = LOGIN.lock().unwrap().take() { if l.state.lock().unwrap().3.is_none() { unsafe { libc::kill(l.pid, libc::SIGTERM); } } } }
pub fn login_page() -> Option<String> { let l = LOGIN.lock().unwrap().clone()?; let u = l.state.lock().unwrap().1.clone(); u }

// ── Plan usage ──
/// Talk to a program in JSON lines until `on` has its answer. None when it exits or the time is up.
pub fn ask(bin: &str, args: &[&str], env: &Env, cwd: Option<&Path>, first: &[Value], secs: u64, mut on: impl FnMut(&Value, &mut ChildStdin) -> Option<Value>) -> Option<Value> {
    let mut c = crate::sys::command(which(bin, env)?);
    c.args(args).env_clear().envs(env).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    if let Some(d) = cwd { c.current_dir(d); }
    struct Kill(Child);
    impl Drop for Kill { fn drop(&mut self) { unsafe { libc::kill(self.0.id() as i32, libc::SIGTERM); } let _ = self.0.wait(); } }
    let mut c = Kill(c.spawn().ok()?);
    let (mut i, o) = (c.0.stdin.take()?, c.0.stdout.take()?);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || { for l in BufReader::new(o).split(b'\n').map_while(Result::ok) { if let Ok(v) = serde_json::from_slice::<Value>(&l) { if tx.send(v).is_err() { break; } } } });
    for l in first { writeln!(i, "{l}").ok()?; }
    let end = Instant::now() + Duration::from_secs(secs);
    loop { let v = rx.recv_timeout(end.saturating_duration_since(Instant::now())).ok()?; if let Some(r) = on(&v, &mut i) { return Some(r); } }
}
fn number(v: &Value) -> Option<f64> { v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()).filter(|n| n.is_finite()) }
fn pct(v: Option<f64>) -> Option<Value> { v.filter(|v| (0.0..=100.0).contains(v)).map(|v| num((v + 0.5).floor())) }
fn reset(v: &Value) -> Value { match v { Value::Number(n) => n.as_f64().filter(|n| *n > 0.0).map(|n| num(if n < 1e12 { n * 1000.0 } else { n })), Value::String(s) => time(s).map(num), _ => None }.unwrap_or_default() }
fn cap(s: &str) -> String { let mut c = s.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect()) }
fn or_null(v: &Value) -> Value { if truthy(v) { v.clone() } else { Value::Null } }
fn with_email(u: Option<Value>, email: Value) -> Option<Value> { if u.is_none() && !truthy(&email) { return None; } let mut u = u.unwrap_or_else(|| json!({ "plan": null, "windows": [] })); u["email"] = or_null(&email); Some(u) }

fn claude_usage(bin: &str, env: &Env) -> Option<Value> {
    let mut email = Value::Null;
    let first = [json!({ "type": "control_request", "request_id": "init", "request": { "subtype": "initialize" } }), json!({ "type": "control_request", "request_id": "usage", "request": { "subtype": "get_usage", "skip_behaviors": true } })];
    let r = ask(bin, &["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--no-session-persistence"], env, None, &first, 15, |j, _| {
        if j["type"] != "control_response" { return None; }
        let r = &j["response"];
        if r["request_id"] == "init" { email = r["response"]["account"]["email"].clone(); }
        (r["request_id"] == "usage").then(|| r["response"].clone())
    });
    with_email(parse_claude(&r.unwrap_or_default()), email)
}
fn parse_claude(r: &Value) -> Option<Value> {
    let l = r["rate_limits"].as_object().filter(|_| truthy(&r["rate_limits_available"]))?;
    // The session and the week, then a model's own week.
    let keys = ["five_hour", "seven_day"].into_iter().chain(l.keys().map(|k| &**k).filter(|k| re!(r"^seven_day_(opus|sonnet|haiku|fable)$").is_match(k)));
    let w: Vec<Value> = keys.filter_map(|k| {
        let w = l.get(k)?;
        let label = match k { "five_hour" => "Session".into(), "seven_day" => "Weekly".into(), _ => format!("Weekly · {}", cap(&k[10..])) };
        Some(json!({ "label": label, "used": pct(number(&w["utilization"]))?, "resetsAt": reset(&w["resets_at"]), "mins": if k == "five_hour" { 300 } else { 10080 } }))
    }).collect();
    (!w.is_empty()).then(|| json!({ "plan": or_null(&r["subscription_type"]), "windows": w }))
}
fn codex_usage(bin: &str, env: &Env) -> Option<Value> {
    let (mut limits, mut email) = (None, None);
    let first = [json!({ "method": "initialize", "id": 1, "params": { "clientInfo": { "name": "terminalvibe", "title": "TerminalVibe", "version": "1.0.0" } } })];
    let r = ask(bin, &["app-server"], env, None, &first, 15, |j, i| {
        match j["id"].as_i64() {
            Some(1) => for m in [json!({ "method": "initialized" }), json!({ "method": "account/rateLimits/read", "id": 2, "params": null }), json!({ "method": "account/read", "id": 3, "params": { "refreshToken": false } })] { let _ = writeln!(i, "{m}"); },
            Some(2) => limits = Some(j["result"].clone()),
            Some(3) => email = Some(j["result"]["account"]["email"].clone()),
            _ => {}
        }
        email.as_ref().and(limits.clone())
    });
    with_email(parse_codex(&r.unwrap_or_default()), email.unwrap_or_default())
}
fn parse_codex(r: &Value) -> Option<Value> {
    // The keyed Codex pool is the one that counts when there are several.
    let l = [&r["rateLimitsByLimitId"]["codex"], &r["rateLimits"]].into_iter().find(|l| truthy(l))?;
    let w: Vec<Value> = ["primary", "secondary"].iter().filter_map(|k| {
        let w = &l[*k];
        let mins = number(&w["windowDurationMins"]).filter(|m| *m > 0.0);
        let label = match mins { None => "Limit".into(), Some(300.0) => "Session".into(), Some(10080.0) => "Weekly".into(), Some(43200.0) => "Monthly".into(), Some(m) if m < 60.0 => format!("{m}-minute"), Some(m) => format!("{}-hour", m / 60.0) };
        Some(json!({ "label": label, "used": pct(number(&w["usedPercent"]))?, "resetsAt": reset(&w["resetsAt"]), "mins": mins.map(num) }))
    }).collect();
    (!w.is_empty()).then(|| json!({ "plan": or_null(&l["planType"]), "windows": w }))
}
/// Antigravity's quotas, wherever they are in the answer. Only stated numbers count: a reset time alone is no usage.
fn parse_agy(r: &Value) -> Option<Value> {
    fn pick<'a>(o: &'a Map<String, Value>, ks: &[&str]) -> &'a Value { ks.iter().filter_map(|k| o.get(*k)).find(|v| !v.is_null()).unwrap_or(&Value::Null) }
    fn walk(v: &Value, name: &str, out: &mut Vec<Value>) {
        let o = match v { Value::Array(a) => { for x in a { walk(x, name, out); } return; } Value::Object(o) => o, _ => return };
        if o.get("disabled") == Some(&true.into()) { return; }
        let own = pick(o, &["display_name", "displayName", "label", "model_name", "modelName", "model", "name"]).as_str();
        let mut name = own.unwrap_or(name).to_owned();
        let window = o.get("window").and_then(Value::as_str);
        // Buckets all share a name like "Weekly Limit Remaining": named by their id and window instead.
        let (mut mins, mut group) = (Value::Null, None);
        if let Some(id) = o.get("bucketId").and_then(Value::as_str).or_else(|| window.and(o.get("id")?.as_str())) {
            let family = if re!(r"^gemini-(argon|carbon)-").is_match(id) { Some(format!("Gemini {}", cap(id.split('-').nth(1).unwrap()))) } else if id.starts_with("gemini-") { Some("Gemini".into()) } else if id.starts_with("3p-") { Some("Claude & GPT".into()) } else { None };
            let span = match window { Some("weekly") => "Weekly", Some("5h") => "Session", _ => own.filter(|o| !o.is_empty()).unwrap_or("Quota") };
            mins = match window { Some("5h") => 300.into(), Some("weekly") => 10080.into(), _ => Value::Null };
            group = if id.starts_with("gemini-") { Some("gemini") } else if id.starts_with("3p-") { Some("3p") } else { None };
            name = match family { Some(f) => format!("{f} · {span}"), None => own.filter(|o| !o.is_empty()).unwrap_or(id).into() };
        }
        let (frac, left) = (pick(o, &["remaining_fraction", "remainingFraction"]), pick(o, &["remaining_percentage", "remainingPercentage"]));
        let used = pct(if !frac.is_null() { number(frac).filter(|f| (0.0..=1.0).contains(f)).map(|f| 100.0 - f * 100.0) } else if !left.is_null() { number(left).filter(|l| (0.0..=100.0).contains(l)).map(|l| 100.0 - l) } else { number(pick(o, &["used_percentage", "usedPercentage"])) });
        if let Some(used) = used.filter(|_| !name.is_empty() && !out.iter().any(|w| w["label"] == *name)) {
            let mut at = reset(pick(o, &["reset_time", "resetTime", "resets_at", "resetsAt"]));
            if at.is_null() { if let Some(s) = number(pick(o, &["reset_in_seconds", "resetInSeconds"])).filter(|s| *s >= 0.0) { at = num(now_ms() as f64 + s * 1000.0); } }
            let mut w = json!({ "label": name, "used": used, "resetsAt": at, "mins": mins });
            if let Some(g) = group { w["group"] = g.into(); }
            out.push(w);
        }
        // Models by id: the key names the child, and its weekly quota is a window of its own.
        for (k, v) in o {
            let keyed = v.as_object().is_some_and(|c| (c.contains_key("quotaInfo") || c.contains_key("weeklyQuotaInfo")) && !truthy(pick(c, &["display_name", "displayName", "label", "name"])));
            walk(v, &if keyed { k.clone() } else if k == "weeklyQuotaInfo" { format!("{name} · Weekly") } else { name.clone() }, out);
        }
    }
    let mut w = vec![];
    walk(r, "", &mut w);
    (!w.is_empty()).then(|| json!({ "plan": agy_tier_of(r), "windows": w }))
}
fn agy_tier_of(r: &Value) -> Option<String> {
    let some = |s: &str| Some(s.trim().to_owned()).filter(|s| !s.is_empty());
    let own = &r["_meta"]["antigravity"]["tier"];
    let t = if own.is_null() { &r["tier"] } else { own };
    if let Some(s) = t.as_str() { return some(s); }
    if let Some(n) = t["name"].as_str().and_then(some) { return Some(n); }
    if let Some(i) = t["id"].as_str().and_then(some) { let i = i.strip_prefix("g1-").unwrap_or(&i); return some(&re!(r"[-_]+").replace_all(i.strip_suffix("-tier").unwrap_or(i), " ")); }
    [&r["plan_tier"], &r["command"]["data"]["plan_tier"]].into_iter().find(|v| !v.is_null()).and_then(|v| some(v.as_str()?))
}
/// A home of its own for each question to agy, so that it starts no MCP server, no updater and saves no session: only
/// the sign-in kept in a file is copied into it (as a file only the user can read).
struct TempHome(std::path::PathBuf);
impl Drop for TempHome { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
fn agy_token(env: &Env) -> std::path::PathBuf { env.get("HOME").filter(|h| !h.is_empty()).map(Into::into).unwrap_or_else(home).join(".gemini/antigravity-cli/antigravity-oauth-token") }
fn agy_home(env: &Env) -> std::io::Result<(TempHome, Env)> {
    use crate::sys::fs::{DirBuilderExt, OpenOptionsExt};
    let h = TempHome(std::env::temp_dir().join(format!("tv-agy-usage-{}", random36(12))));
    let d = h.0.join(".gemini/antigravity-cli");
    std::fs::DirBuilder::new().mode(0o700).create(&h.0)?;
    std::fs::create_dir_all(&d)?;
    std::fs::write(d.join("last_check.timestamp"), "")?;
    if let Ok(t) = std::fs::read(agy_token(env)) { std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(d.join("antigravity-oauth-token"))?.write_all(&t)?; }
    let mut e = env.clone();
    e.insert("HOME".into(), show(&h.0));
    Ok((h, e))
}
fn agy_tier(bin: &str, env: &Env) -> Option<String> {
    let (h, env) = agy_home(env).ok()?;
    let mut tier = None;
    let first = [json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": 1, "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false } } })];
    ask(bin, &["acp"], &env, Some(&h.0), &first, 15, |j, i| {
        let mut say = |v: Value| { let _ = writeln!(i, "{v}"); None };
        match j["id"].as_i64() {
            Some(1) if truthy(&j["error"]) || !truthy(&j["result"]["agentCapabilities"]["_meta"]["antigravity"]["tier"]) => Some(Value::Null),
            Some(1) => say(json!({ "jsonrpc": "2.0", "id": 2, "method": "session/new", "params": { "cwd": h.0, "mcpServers": [] } })),
            Some(2) => { tier = agy_tier_of(&j["result"]); if truthy(&j["result"]["sessionId"]) { say(json!({ "jsonrpc": "2.0", "id": 3, "method": "session/close", "params": { "sessionId": j["result"]["sessionId"] } })) } else { Some(Value::Null) } }
            Some(3) => Some(Value::Null),
            _ => None,
        }
    });
    tier
}
/// The signed-in account, from the log agy was asked to write.
fn log_email(log: &str) -> Option<String> {
    [re!(r"applyAuthResult:\s*email=([^\s,]+@[^\s,]+)"), re!(r"authenticated successfully as\s+([^\s,]+@[^\s,]+)")].iter().find_map(|r| r.captures_iter(log).last().map(|m| m[1].trim_end_matches(['.', ',', ';', ')']).to_owned()).filter(|e| e.contains('@')))
}
fn agy_usage(bin: &str, env: &Env) -> Option<Value> {
    std::thread::scope(|s| {
        let tier = s.spawn(|| agy_tier(bin, env));
        let (h, own) = agy_home(env).ok()?;
        let log = show(&h.0.join("usage.log"));
        let ask = |more: &[&str]| run(bin, &[&["-p", "/usage", "--output-format", "json"], more].concat(), Some(&h.0), Some(&own), Duration::from_secs(20));
        let mut o = ask(&["--log-file", &log]);
        if !o.ok && o.err.to_lowercase().contains("log-file") { o = ask(&[]); }
        let out = o.text();
        let r: Value = serde_json::from_str(&out).unwrap_or_else(|_| out.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(truthy).collect());
        let usage = parse_agy(&r);
        let signed_in = o.ok && (r["status"] == "SUCCESS" || usage.is_some());
        let refused = !o.ok && re!(r"(?i)auth|logged in|login").is_match(&o.err);
        let email = log_email(&std::fs::read_to_string(&log).unwrap_or_default()).or_else(|| if refused { None } else { config::read_json(&agy_token(env))?["id_token_email"].as_str().filter(|e| e.contains('@')).map(Into::into) });
        if usage.is_none() && email.is_none() && !signed_in { return None; }
        let mut u = usage.unwrap_or_else(|| json!({ "windows": [] }));
        if !truthy(&u["plan"]) { u["plan"] = if refused { Value::Null } else { json!(tier.join().ok().flatten()) }; }
        if signed_in && email.is_none() { u["email"] = Value::Null; u["signedIn"] = true.into(); } else { u["email"] = json!(email); }
        Some(u)
    })
}
/// The installed agents' plan usage. Kept for a minute: every question starts each CLI for a second or two.
pub fn limits(fresh: bool, base: &Env) -> Value {
    static KEPT: Mutex<Option<(u64, Instant, Value)>> = Mutex::new(None);
    let asked = Instant::now();
    let found = providers::detect(&["claude", "codex", "agy"].map(Into::into), base, false);
    let list: Vec<(&str, String, Env)> = [("claude", "claude"), ("codex", "codex"), ("antigravity", "agy")].iter().filter_map(|(id, bin)| Some((*id, found.get(*bin)?.as_str()?.to_owned(), providers::env_for(id, base.clone())))).collect();
    let scope = { use std::hash::{Hash, Hasher}; let mut h = std::hash::DefaultHasher::new(); for (i, b, e) in &list { (i, b).hash(&mut h); let mut e: Vec<_> = e.iter().collect(); e.sort(); e.hash(&mut h); } h.finish() };
    let mut kept = KEPT.lock().unwrap(); // whoever asks meanwhile gets this answer
    if let Some((_, _, v)) = kept.as_ref().filter(|k| k.0 == scope && (k.1 > asked || (!fresh && k.1.elapsed() < Duration::from_secs(60)))) { return v.clone(); }
    let got = git::par(&list, 3, |(id, bin, env)| match *id { "claude" => claude_usage(bin, env), "codex" => codex_usage(bin, env), _ => agy_usage(bin, env) });
    let v = Value::Object(list.iter().zip(got).filter_map(|(l, u)| Some((l.0.to_owned(), u?))).collect());
    *kept = Some((scope, Instant::now(), v.clone()));
    v
}

// ── A chat's title ──
/// From its first message, by the small model of the agent the chat uses (so on that agent's own plan) or the one
/// picked in Settings. Run outside any project, so that no CLAUDE.md is loaded.
/// `how`: what the user wants of it.
pub fn title(harness: &str, message: &str, model: &Value, how: &str, base: &Env) -> Value {
    if message.trim().is_empty() { return Value::Null; }
    let prompt = format!("Write a 3-6 word title for a coding chat that starts with the message below. Reply with the title only: no quotes, no trailing period.{}\n\nMessage:\n{}", wish(how), message.chars().take(2000).collect::<String>());
    json!(answer(harness, &prompt, model, base).and_then(|t| title_of(&t)))
}
fn wish(how: &str) -> String { let how: String = how.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(400).collect(); if how.is_empty() { how } else { format!(" The user wants titles like this, which counts more than the rules above (80 characters at most): {how}") } }
/// What an agent's small model says to one question, without tools, outside any project.
pub fn answer(harness: &str, prompt: &str, model: &Value, base: &Env) -> Option<String> { question(harness, prompt, model, base, None, |_| {}).ok() }
/// The same. With a folder it is asked there, may read its files, and takes its time.
pub fn question(harness: &str, prompt: &str, model: &Value, base: &Env, at: Option<&std::path::Path>, told: impl FnOnce(i32)) -> Res<String> {
    if !re!(r"^[\w-]{1,40}$").is_match(harness) { return Err("Unknown agent".into()); }
    let pick = model.as_str().filter(|m| *m != "default" && !m.starts_with('-') && re!(r"^[\w.:/@+#-]{1,160}$").is_match(m)); // a name, never a flag
    let mut env = providers::env_for(harness, base.clone());
    let Some(bin) = providers::detect_one(if harness == "antigravity" { "agy" } else { harness }, &env) else { return Err("The agent isn't installed.".into()) };
    let tmp = at.map_or_else(std::env::temp_dir, Into::into);
    let with = |flag: &'static str| pick.map(|p| vec![flag, p]).unwrap_or_default();
    let (small, glued, dir) = (std::cell::OnceCell::new(), format!("--prompt={prompt}"), show(&tmp));
    let mut json_kind = "";
    let mut file = None;
    let args: Vec<&str> = match harness {
        "claude" if at.is_some() => [vec!["-p", "--output-format", "text"], with("--model"), vec!["--tools", "Read,Grep,Glob", "--no-session-persistence", &prompt]].concat(),
        "codex" if at.is_some() => [vec!["exec", "--ephemeral", "--skip-git-repo-check", "-s", "read-only"], with("-m"), vec![&prompt]].concat(),
        "antigravity" if at.is_some() => [vec!["-p", "--output-format", "text", "--mode", "plan", "--disable-slash-commands"], with("--model"), vec![&prompt]].concat(),
        "claude" => vec!["-p", "--output-format", "text", "--model", pick.unwrap_or("haiku"), "--effort", "low", "--tools", "", "--no-session-persistence", "--setting-sources", "", &prompt],
        "codex" => {
            let m = small.get_or_init(|| pick.map(str::to_owned).or_else(|| {
                let d = config::read_json(&env_var("CODEX_HOME").map(Into::into).unwrap_or_else(|| home().join(".codex")).join("models_cache.json"))?;
                d["models"].as_array()?.iter().find(|m| m["visibility"] == "list" && re!("luna|mini|nano").is_match(m["slug"].as_str().unwrap_or("")))?["slug"].as_str().map(Into::into)
            }));
            let mut a = vec!["exec", "--ephemeral", "--skip-git-repo-check", "-s", "read-only", "-c", "model_reasoning_effort=\"low\""];
            if let Some(m) = m { a.extend(["-m", m]); }
            a.push(&prompt);
            a
        }
        "antigravity" => [vec!["-p", "--output-format", "text", "--mode", "plan", "--effort", "low", "--disable-slash-commands"], with("--model"), vec![&prompt]].concat(),
        "opencode" => { json_kind = harness; [vec!["run", "--format", "json", "--agent", "plan"], with("-m"), vec![&prompt]].concat() }
        "zcode" => {
            json_kind = harness;
            if let Some(p) = pick { let f = tmp.join(format!("tv-zcode-title-{}.json", random36(12))); if crate::zcode::provider_file(&f, p, "low") { env.insert("ZCODE_PERSONAL_PROVIDER_CONFIG_FILE".into(), show(&f)); file = Some(f); } }
            vec![&glued, "--output-format", "stream-json", "--no-color", "--mode", "plan", "--cwd", &dir, "--disallowed-tools", "AskUserQuestion EnterPlanMode ExitPlanMode"]
        }
        "cursor-agent" => [vec!["-p", "--output-format", "text"], with("--model"), vec![&prompt]].concat(),
        "copilot" => [vec!["-p", &prompt, "--silent"], with("--model")].concat(),
        "amp" => vec!["-x", &prompt],
        "qwen" => [vec!["-p", &*prompt], with("--model")].concat(),
        "aider" => [vec!["--message", &prompt, "--no-auto-commits", "--no-git", "--yes-always"], with("--model")].concat(),
        _ => return Err("This agent can't be asked this way.".into()),
    };
    let r = reply(&bin, &args, &tmp, &env, if at.is_some() { 900 } else { 90 }, json_kind, told);
    if let Some(f) = file { let _ = std::fs::remove_file(f); }
    r
}
/// One question about text that anyone may have written, a web page: the agent gets no tools for it, or as few as it allows
/// (Cursor may still read files), in an empty folder of its own.
pub fn bare(harness: &str, prompt: &str, model: &str, base: &Env, at: &std::path::Path, told: impl FnOnce(i32)) -> Res<String> {
    let env = providers::env_for(harness, base.clone());
    let Some(bin) = providers::detect_one(harness, &env) else { return Err("The agent isn't installed.".into()) };
    std::fs::create_dir_all(at).map_err(|e| e.to_string())?;
    let rules = at.join(".amp-no-tools.json");
    if harness == "amp" && !config::write_json(&rules, &json!({ "amp.permissions": [{ "tool": "*", "action": "reject" }] })) { return Err("Amp's rules could not be written.".into()); }
    let args = bare_args(harness, prompt, model, &show(&rules)).ok_or("This agent can't be asked this way.")?;
    reply(&bin, &args.iter().map(String::as_str).collect::<Vec<_>>(), at, &env, 180, "", told)
}
fn bare_args(harness: &str, prompt: &str, model: &str, rules: &str) -> Option<Vec<String>> {
    let l: &[&str] = match harness {
        "cursor-agent" => &["-p", "--output-format", "text", "--mode", "ask", "--trust"],
        "copilot" => &["--silent", "--available-tools=none", "--disable-builtin-mcps", "--no-custom-instructions"],
        "amp" => &["--settings-file", rules],
        "qwen" => &["--approval-mode", "default", "--exclude-tools", "run_shell_command,read_file,read_many_files,write_file,edit,notebook_edit,glob,grep_search,list_directory,web_fetch,web_search,agent,task,skill,save_memory"],
        "aider" => &["--chat-mode", "ask", "--no-suggest-shell-commands", "--no-detect-urls", "--no-git", "--no-auto-commits", "--no-check-update", "--no-show-model-warnings", "--no-pretty", "--no-stream", "--yes-always"],
        _ => return None,
    };
    let mut l: Vec<String> = l.iter().map(|a| (*a).into()).collect();
    if harness != "amp" && model != "default" && !model.starts_with('-') && re!(r"^[\w.:/@+#-]{1,160}$").is_match(model) { l.extend(["--model".into(), model.into()]); } // a name, never a flag
    l.extend(match harness { "copilot" | "qwen" => Some("-p"), "amp" => Some("-x"), "aider" => Some("--message"), _ => None }.map(Into::into)); l.push(prompt.into());
    Some(l)
}
fn reply(bin: &str, args: &[&str], at: &std::path::Path, env: &Env, secs: u64, kind: &str, told: impl FnOnce(i32)) -> Res<String> {
    let o = run_told(bin, args, Some(at), Some(env), Duration::from_secs(secs), told);
    if o.ok { Ok(said(&o.text(), kind)) } else if o.timed_out { Err("It took too long.".into()) } else { let t = said(&format!("{}\n{}", o.text(), o.err), ""); Err(t.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("The agent ended without an answer.").chars().take(300).collect()) }
}
/// The words in what an agent wrote.
fn said(raw: &str, kind: &str) -> String {
    let mut said = String::new();
    if !kind.is_empty() {
        for e in raw.lines().filter(|l| l.trim_start().starts_with('{')).filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok()) {
            said += &match (kind, e["type"].as_str()) {
                ("opencode", Some("text")) => text(&e["part"]["text"]),
                ("opencode", Some("session.text.ended")) => text(&e["data"]["text"]),
                ("zcode", Some("model.streaming")) if e["payload"]["kind"] == "text_delta" => text(&e["payload"]["delta"]),
                _ => String::new(),
            };
        }
    }
    re!(r"\x1b\[[0-9;]*[A-Za-z]").replace_all(if said.trim().is_empty() { raw } else { &said }, "").into_owned()
}
fn title_of(out: &str) -> Option<String> {
    let l = out.trim().lines().map(str::trim).filter(|l| !l.is_empty()).last()?;
    let quote = |c: char| matches!(c, '"' | '\'' | '`' | '*') || c.is_whitespace();
    let t = l.trim_start_matches(|c| quote(c) || c == '#').trim_end_matches(|c| quote(c) || c == '.');
    (!t.is_empty() && t.encode_utf16().count() <= 80).then(|| t.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::f;
    fn brief(u: Option<Value>) -> Vec<(String, f64)> { u.unwrap()["windows"].as_array().unwrap().iter().map(|w| (text(&w["label"]), f(&w["used"]))).collect() }
    fn want(l: &[(&str, f64)]) -> Vec<(String, f64)> { l.iter().map(|x| (x.0.into(), x.1)).collect() }
    #[test]
    fn limits_are_read() {
        let at = "2030-01-01T00:00:00Z";
        let u = parse_agy(&json!({ "models": [{ "label": "Gemini 3 Pro", "quotaInfo": { "remainingFraction": 0.25, "resetTime": at } }, { "label": "Claude Sonnet", "quotaInfo": { "remainingFraction": 0, "resetTime": at } }, { "label": "No quota" }] }));
        assert_eq!(u.as_ref().unwrap()["windows"][0]["resetsAt"], 1893456000000u64);
        assert_eq!(brief(u), want(&[("Gemini 3 Pro", 75.0), ("Claude Sonnet", 100.0)]));
        assert!(parse_agy(&json!({})).is_none());
        assert!(parse_agy(&json!({ "label": "Unknown", "quotaInfo": { "resetTime": at } })).is_none(), "a reset alone is no usage");
        assert!(parse_agy(&json!({ "name": "x", "remainingFraction": "unknown" })).is_none());
        assert_eq!(brief(parse_agy(&json!([{ "display_name": "x", "remaining_percentage": 40 }]))), want(&[("x", 60.0)]));
        assert_eq!(brief(parse_agy(&json!({ "models": { "gpt-5": { "quotaInfo": { "remainingFraction": 0.5 }, "weeklyQuotaInfo": { "remainingFraction": 0.2 } } } }))), want(&[("gpt-5", 50.0), ("gpt-5 · Weekly", 80.0)]));
        let g = parse_agy(&json!({ "groups": [{ "name": "Limits", "buckets": [{ "bucketId": "gemini-weekly", "window": "weekly", "remainingFraction": 1 }, { "id": "3p-5h", "name": "Five Hour", "window": "5h", "remaining_fraction": 0.8 }, { "bucketId": "gemini-off", "disabled": true, "remainingFraction": 0 }] }] }));
        assert_eq!(g.as_ref().unwrap()["windows"][1]["group"], "3p");
        assert_eq!(brief(g), want(&[("Gemini · Weekly", 0.0), ("Claude & GPT · Session", 20.0)]));
        for v in [json!(null), json!(""), json!("invalid"), json!(-1), json!(101)] {
            assert!(parse_claude(&json!({ "rate_limits_available": true, "rate_limits": { "seven_day": { "utilization": v } } })).is_none());
            assert!(parse_codex(&json!({ "rateLimits": { "primary": { "usedPercent": v } } })).is_none());
        }
        assert_eq!(brief(parse_claude(&json!({ "rate_limits_available": true, "rate_limits": { "five_hour": { "utilization": 2 }, "seven_day": { "utilization": 97 }, "seven_day_opus": { "utilization": 5 } } }))), want(&[("Session", 2.0), ("Weekly", 97.0), ("Weekly · Opus", 5.0)]));
        assert_eq!(parse_codex(&json!({ "rateLimits": { "primary": { "usedPercent": 99 } }, "rateLimitsByLimitId": { "codex": { "planType": "plus", "primary": { "usedPercent": 6, "windowDurationMins": 10080, "resetsAt": 1893456000 }, "secondary": null } } })).unwrap(), json!({ "plan": "plus", "windows": [{ "label": "Weekly", "used": 6, "resetsAt": 1893456000000u64, "mins": 10080 }] }));
        assert_eq!(parse_codex(&json!({ "rateLimits": { "primary": { "usedPercent": 25, "windowDurationMins": 15 } } })).unwrap()["windows"][0]["label"], "15-minute");
        for (v, t) in [(json!({ "_meta": { "antigravity": { "tier": { "name": "Google AI Pro", "id": "g1-pro-tier" } } } }), Some("Google AI Pro")), (json!({ "_meta": { "antigravity": { "tier": { "id": "g1-ultra-tier" } } } }), Some("ultra")), (json!({ "tier": { "id": "free-tier" } }), Some("free")), (json!({ "plan_tier": "Google AI Plus" }), Some("Google AI Plus")), (json!({}), None)] { assert_eq!(agy_tier_of(&v).as_deref(), t); }
        assert_eq!(log_email("x applyAuthResult: email=user@example.com, authMethod=consumer").as_deref(), Some("user@example.com"));
        assert_eq!(log_email("OAuth: authenticated successfully as dev@example.org\n").as_deref(), Some("dev@example.org"));
        assert_eq!(log_email("applyAuthResult: email=, authMethod=consumer"), None);
    }
    #[test]
    fn agy_gets_only_its_token() {
        let real = TempHome(std::env::temp_dir().join(format!("tv-ul-{}", random36(8))));
        std::fs::create_dir_all(real.0.join(".gemini/antigravity-cli")).unwrap();
        std::fs::create_dir_all(real.0.join(".gemini/config/plugins/x")).unwrap();
        std::fs::write(real.0.join(".gemini/antigravity-cli/antigravity-oauth-token"), "{}").unwrap();
        let (h, e) = agy_home(&Env::from([("HOME".into(), show(&real.0))])).unwrap();
        let d = h.0.join(".gemini");
        assert_eq!(e["HOME"], show(&h.0));
        assert!(d.join("antigravity-cli/last_check.timestamp").exists() && d.join("antigravity-cli/antigravity-oauth-token").exists() && !d.join("config").exists());
        let p = h.0.clone(); drop(h); assert!(!p.exists());
    }
    #[test]
    fn wishes() { assert_eq!(wish("  \n "), ""); assert!(wish("in French,\nwith a verb").ends_with(": in French, with a verb")); assert!(wish(&"x".repeat(5000)).len() < 600); }
    #[test]
    fn titles() {
        assert_eq!(title_of(&said("\x1b[1mthinking\x1b[0m\n\n \"Fix the login page.\" \n", "")).as_deref(), Some("Fix the login page"));
        assert_eq!(title_of(&said("{\"type\":\"text\",\"part\":{\"text\":\"Add \"}}\nnoise\n{\"type\":\"text\",\"part\":{\"text\":\"tests\"}}", "opencode")).as_deref(), Some("Add tests"));
        assert_eq!(title_of(&said("{\"type\":\"model.streaming\",\"payload\":{\"kind\":\"text_delta\",\"delta\":\"## Hi\"}}", "zcode")).as_deref(), Some("Hi"));
        assert_eq!(title_of(&said(&"x".repeat(81), "")), None);
    }
    #[cfg(unix)]
    #[test]
    fn bare_questions() {
        for h in ["cursor-agent", "copilot", "amp", "qwen", "aider"] {
            let a = bare_args(h, "Page: hi", "x-1", "/r.json").unwrap(); assert_eq!(a.last().unwrap(), "Page: hi"); assert_eq!(a.iter().any(|a| a == "x-1"), h != "amp");
            assert!(!bare_args(h, "p", "--yolo", "/r").unwrap().iter().any(|a| a == "--yolo"));
        }
        assert!(bare_args("claude", "p", "default", "").is_none());
    }
    #[test]
    fn signing_in() {
        // A stand-in: prints the page, then takes or refuses the pasted code.
        let d = TempHome(std::env::temp_dir().join(format!("tv-login-{}", random36(8))));
        std::fs::create_dir_all(&d.0).unwrap();
        let bin = d.0.join("cli");
        std::fs::write(&bin, "#!/bin/sh\nprintf 'visit:\\nhttps://x.test/oauth/authorize?a=1\\nPaste code here if prompted > '\nread c\n[ \"$c\" = good ] || { echo \"Couldn't log in: bad code\"; exit 1; }\n").unwrap();
        std::fs::set_permissions(&bin, crate::sys::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let (b, env) = (show(&bin), env());
        assert!(login_url("visit: https://claude.ai/oauth/authorize?a=1").is_none(), "an unfinished line is not used");
        for (code, r) in [("good", json!({ "ok": true })), ("nope", json!({ "error": "Couldn't log in: bad code" }))] {
            assert_eq!(login_start("claude", &b, &env), json!({ "url": "https://x.test/oauth/authorize?a=1", "code": true }));
            let w = std::thread::spawn(login_wait);
            std::thread::sleep(Duration::from_millis(50));
            assert!(login_code(code));
            assert_eq!(w.join().unwrap(), r);
        }
        login_start("claude", &b, &env);
        let w = std::thread::spawn(login_wait);
        std::thread::sleep(Duration::from_millis(50));
        login_cancel();
        assert!(truthy(&w.join().unwrap()["error"]) && login_page().is_none());
        assert!(truthy(&login_start("aider", &b, &env)["error"]) && truthy(&login_start("codex", "/no/such/cli", &env)["error"]));
    }
}
