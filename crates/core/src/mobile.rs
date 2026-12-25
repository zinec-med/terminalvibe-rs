//! The phone app's API: a server on the local network, protected by a token. What it is asked is done by the page
//! (window.__tvMobile in app.js), so the phone uses the chat's own logic. Port and token: ~/.terminalvibe/mobile.json.
use crate::http::{self, Reply, Request};
use crate::transcript::{cut, text, truthy};
use crate::util::*;
use crate::{config, host};
use serde_json::{json, Map, Value};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const PORT: u64 = 7690;
const MAX_BODY: usize = 30 << 20; // a few photos in base64

struct Server { port: u64, token: Mutex<String>, listening: bool }
static SERVER: OnceLock<Option<Server>> = OnceLock::new();
fn file() -> PathBuf { config_dir().join("mobile.json") }
fn save(c: &Value) {
    use std::io::Write;
    use crate::sys::fs::OpenOptionsExt;
    let _ = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(file()).and_then(|mut f| f.write_all(serde_json::to_string_pretty(c).unwrap().as_bytes()));
}
fn new_token() -> String { hex(&random_bytes::<12>()) }
fn load() -> (bool, u64, String) {
    let mut c = config::read_json(&file()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    let token = c["token"].as_str().filter(|t| t.encode_utf16().count() >= 16).map(str::to_owned).unwrap_or_else(|| {
        let t = new_token();
        let mut o = json!({ "port": PORT, "enabled": true });
        for (k, v) in c.as_object().unwrap() { o[k] = v.clone(); }
        o["token"] = t.as_str().into();
        save(&o);
        c = o;
        t
    });
    let on = c.get("enabled").is_none_or(truthy);
    (on, c["port"].as_u64().filter(|p| (1..=65535).contains(p)).unwrap_or(PORT), token)
}
fn addresses(port: u64) -> Vec<String> { crate::sys::addresses().into_iter().map(|a| format!("http://{a}:{port}")).collect() }
/// Started once, at launch or when Settings first asks. None: switched off in mobile.json.
fn server() -> Option<&'static Server> {
    SERVER.get_or_init(|| {
        let (on, port, token) = load();
        if !on { return None; }
        let l = TcpListener::bind(("0.0.0.0", port as u16)).inspect_err(|e| eprintln!("[mobile] server: {e}")).ok();
        let listening = l.is_some();
        if let Some(l) = l { http::serve(l, MAX_BODY, |q, _| Some(answer(&q))); }
        Some(Server { port, token: Mutex::new(token), listening })
    }).as_ref()
}
pub fn start() { server(); }
pub fn pairing() -> Value { server().map_or(Value::Null, |s| json!({ "port": s.port, "token": *s.token.lock().unwrap(), "addresses": addresses(s.port), "listening": s.listening, "file": file() })) }
/// Phones that were paired need the new one then.
pub fn renew() -> Value {
    let Some(s) = server() else { return Value::Null };
    let t = new_token();
    let mut c = config::read_json(&file()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    c["token"] = t.as_str().into();
    save(&c);
    *s.token.lock().unwrap() = t;
    pairing()
}

// ── Windows Firewall ──
// A cancelled first-run prompt leaves inbound Block rules on the program, which win over any Allow rule: the phone can't
// connect. Settings looks for them, and one step as administrator takes them away.
#[cfg(any(windows, test))] const RULE: &str = "'TerminalVibe mobile'";
#[cfg(windows)] fn utf16(s: &str) -> String { b64(&s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>()) }
#[cfg(windows)] fn powershell(script: &str) -> Option<String> { let o = crate::sys::command("powershell.exe").args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &utf16(script)]).stdin(std::process::Stdio::null()).output().ok()?; o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_owned()) }
#[cfg(windows)] fn blocks() -> String { format!("Get-NetFirewallApplicationFilter -Program '{}' -ErrorAction SilentlyContinue | Get-NetFirewallRule | Where-Object {{ $_.Direction -eq 'Inbound' -and $_.Action -eq 'Block' }}", std::env::current_exe().map(|p| show(&p)).unwrap_or_default().replace('\'', "''")) }
/// What the firewall says about the phone. Null: there is no such thing here, or it can't be told.
/// Read where Windows keeps its rules: asking PowerShell for them takes seconds, up to a minute, and keeps the computer busy all the while.
#[cfg(windows)] pub fn firewall() -> Value {
    let Some(s) = server() else { return Value::Null }; let Some(l) = rules() else { return Value::Null }; let me = std::env::current_exe().map(|p| show(&p)).unwrap_or_default();
    let (blocked, allowed) = told(&l, &me, s.port); json!({ "blocked": blocked, "allowed": allowed })
}
/// Whether rules (`v2.30|Action=Block|Active=TRUE|Dir=In|App=C:\...|`) keep a program from being reached, and whether ours lets a port in.
#[cfg(any(windows, test))] fn told(rules: &[String], me: &str, port: u64) -> (bool, bool) {
    let (mut blocked, mut allowed) = (false, false); let port = port.to_string();
    for r in rules {
        let all = |k: &str| r.split('|').filter_map(|p| p.split_once('=')).filter(|p| p.0.eq_ignore_ascii_case(k)).map(|p| p.1.to_owned()).collect::<Vec<_>>(); let is = |k: &str, v: &str| all(k).iter().any(|x| x.eq_ignore_ascii_case(v));
        if !is("Active", "TRUE") || !is("Dir", "In") { continue; }
        if is("Action", "Block") && all("App").iter().any(|a| whole(a).to_lowercase() == me.to_lowercase()) { blocked = true; }
        if is("Action", "Allow") && is("Name", RULE.trim_matches('\'')) && is("LPort", &port) { allowed = true; }
    } (blocked, allowed)
}
/// A path with `%NAME%` in it.
#[cfg(any(windows, test))] fn whole(p: &str) -> String { let mut out = String::new(); for (i, part) in p.split('%').enumerate() { if i % 2 == 0 { out += part; } else { out += &std::env::var(part).unwrap_or_else(|_| format!("%{part}%")); } } out }
#[cfg(windows)] fn rules() -> Option<Vec<String>> {
    use windows_sys::Win32::System::Registry::*; let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>(); let mut out = vec![];
    unsafe {
        let mut key = std::ptr::null_mut(); if RegOpenKeyExW(HKEY_LOCAL_MACHINE, w(r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules").as_ptr(), 0, KEY_READ, &mut key) != 0 { return None; }
        let (mut name, mut data) = (vec![0u16; 16384], vec![0u16; 32768]);
        for i in 0.. { let (mut n, mut size, mut kind) = (name.len() as u32, data.len() as u32 * 2, 0); match RegEnumValueW(key, i, name.as_mut_ptr(), &mut n, std::ptr::null(), &mut kind, data.as_mut_ptr().cast(), &mut size) { 0 => if kind == REG_SZ { out.push(String::from_utf16_lossy(&data[..size as usize / 2]).trim_end_matches('\0').to_owned()); }, 234 => {} _ => break } }
        RegCloseKey(key);
    } Some(out)
}
#[cfg(test)] #[test] fn firewall_rules() {
    let me = r"C:\Apps\terminalvibe-native.exe"; let l = |s: &[&str]| s.iter().map(|s| s.to_string()).collect::<Vec<_>>(); let block = r"v2.31|Action=Block|Active=TRUE|Dir=In|Protocol=6|Profile=Public|App=c:\apps\TerminalVibe-native.exe|Name=terminalvibe-native.exe|";
    assert_eq!(told(&l(&[block]), me, 7690), (true, false)); assert_eq!(told(&l(&[&block.replace("TRUE", "FALSE"), &block.replace("Dir=In", "Dir=Out"), &block.replace("Block", "Allow"), &block.replace("apps", "other")]), me, 7690), (false, false));
    let ours = "v2.31|Action=Allow|Active=TRUE|Dir=In|Protocol=6|LPort=7690|Name=TerminalVibe mobile|"; assert_eq!(told(&l(&["", "junk", ours]), me, 7690), (false, true)); assert_eq!(told(&l(&[ours]), me, 7691), (false, false));
}
/// Windows asks the user first; what is so after that is returned.
#[cfg(windows)] pub fn allow_firewall() -> Value {
    let Some(s) = server() else { return Value::Null };
    let inner = format!("{} | Remove-NetFirewallRule\nGet-NetFirewallRule -DisplayName {RULE} -ErrorAction SilentlyContinue | Remove-NetFirewallRule\nNew-NetFirewallRule -DisplayName {RULE} -Direction Inbound -Protocol TCP -LocalPort {} -Action Allow -Profile Private,Public | Out-Null", blocks(), s.port);
    powershell(&format!("Start-Process powershell.exe -Verb RunAs -Wait -WindowStyle Hidden -ArgumentList '-NoProfile','-NonInteractive','-EncodedCommand','{}'", utf16(&inner))); firewall()
}
#[cfg(not(windows))] pub fn firewall() -> Value { Value::Null }
#[cfg(not(windows))] pub fn allow_firewall() -> Value { Value::Null }

// ── Requests ──
type Fail = (u16, String);
fn call(method: &str, args: Value) -> Result<Value, Fail> { host::mobile(method, args).map_err(|e| (if e == host::NO_PAGE { 503 } else { 500 }, e)) }
fn authorized(q: &Request) -> bool {
    let a = q.header("authorization");
    let got = if a.get(..6).is_some_and(|b| b.eq_ignore_ascii_case("bearer")) { a[6..].trim_start() } else { a };
    server().is_some_and(|s| same(got.as_bytes(), s.token.lock().unwrap().as_bytes()))
}
/// Takes as long whatever the difference is.
pub fn same(a: &[u8], b: &[u8]) -> bool { a.len() == b.len() && a.iter().zip(b).fold(0, |d, (a, b)| std::hint::black_box(d | (a ^ b))) == 0 }
fn answer(q: &Request) -> Reply {
    // The phone app's web build calls from another origin. Any will do: the token grants access, no cookie does.
    let open = |r: Reply| r.with("Access-Control-Allow-Origin", "*").with("Access-Control-Expose-Headers", "ETag");
    if q.method == "OPTIONS" { return open(Reply { status: 204, headers: vec![], body: vec![] }).with("Access-Control-Allow-Methods", "GET, POST").with("Access-Control-Allow-Headers", "Authorization, Content-Type, If-None-Match").with("Access-Control-Max-Age", "86400"); }
    open(match route(q) {
        Ok(Answer::Json(v)) => {
            let body = v.to_string();
            // A phone that polls sends the last tag back: what hasn't changed isn't sent again.
            let tag = { use sha1::Digest; format!("\"{}\"", hex(&sha1::Sha1::digest(&body))) };
            if q.header("if-none-match") == tag { Reply { status: 304, headers: vec![], body: vec![] } } else { Reply::new(200, "application/json; charset=utf-8", body) }.with("ETag", tag).with("Cache-Control", "no-cache")
        }
        Ok(Answer::File(r)) => r,
        Err((s, e)) => Reply::new(s, "application/json; charset=utf-8", json!({ "error": e }).to_string()).with("Cache-Control", "no-cache"),
    })
}
enum Answer { Json(Value), File(Reply) }
pub fn mime(p: &str) -> Option<&'static str> {
    Some(match p.rsplit_once('.')?.1.to_ascii_lowercase().as_str() { "js" => "text/javascript", "css" => "text/css; charset=utf-8", "woff2" => "font/woff2", "woff" => "font/woff", "ttf" => "font/ttf", "svg" => "image/svg+xml", "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "gif" => "image/gif", "webp" => "image/webp", "bmp" => "image/bmp", _ => return None })
}
/// The phone draws terminals and OpenUI with the desktop's own code. Only these files of the app, which hold nothing of
/// the user's, are given without the token.
fn public(rel: &str, allowed: bool) -> Result<Answer, Fail> {
    let b = allowed.then(|| host::asset(rel)).flatten().ok_or((404, "Not found".into()))?;
    Ok(Answer::File(Reply::new(200, mime(rel).unwrap_or("application/octet-stream"), b).with("Cache-Control", "max-age=3600")))
}
/// A menu action's argument: a name, pasted text or on/off.
fn act_value(v: &Value) -> Value { match v { Value::Bool(_) => v.clone(), Value::String(s) => cut(s, 65536).into(), _ => Value::Null } }
fn route(q: &Request) -> Result<Answer, Fail> {
    use Answer::Json;
    let missing = || (404, "Not found".to_owned());
    let bad = |e: &str| (400, e.to_owned());
    let parts = q.path().split('/').filter(|p| !p.is_empty()).map(|p| percent(p).ok_or((500, "URI malformed".to_owned()))).collect::<Result<Vec<_>, _>>()?;
    let part = |i: usize| parts.get(i).map_or("", String::as_str);
    let (get, post) = (q.method == "GET", q.method == "POST");
    let query = |k: &str| q.query(k).unwrap_or_default();
    let html = |b: String| Ok(Answer::File(Reply::new(200, "text/html; charset=utf-8", b)));
    if part(0) == "term" && get {
        let rel = parts[1..].join("/");
        if rel.is_empty() {
            // The desktop's theme, font and scrollback, so the phone's terminal looks like it. Never from a cache.
            let o = call("termOptions", json!([])).ok().filter(truthy).map(|o| format!("<script>window.TV_OPTS = {};</script>", o.to_string().replace('<', "\\u003c"))).unwrap_or_default();
            return html(include_str!("../data/mobile/term.html").replacen("<!--TV_OPTS-->", &o, 1)).map(|a| match a { Answer::File(r) => Answer::File(r.with("Cache-Control", "no-store")), a => a });
        }
        return public(&rel, re!(r"^vendor/xterm/[\w.-]+$").is_match(&rel));
    }
    if part(0) == "openui" && get {
        let rel = parts[1..].join("/");
        if rel.is_empty() { return html(include_str!("../data/mobile/openui.html").into()); }
        return public(&rel, re!(r"^(openui\.js|vendor/openui\.min\.js|vendor/highlight\.min\.js|style\.css|workspace\.css|vendor/lucide/[\w.-]+|fonts/[\w.-]+)$").is_match(&rel));
    }
    if part(0) != "api" { return Err(missing()); }
    if !authorized(q) { std::thread::sleep(Duration::from_millis(400)); return Err((401, "Bad token".into())); }
    let body = || -> Result<Value, Fail> { if q.body.is_empty() { return Ok(json!({})); } serde_json::from_slice::<Value>(&q.body).map(|v| if v.is_object() || v.is_array() { v } else { json!({}) }).map_err(|_| bad("Bad JSON")) };
    let (what, id, action) = (part(1), part(2), part(3));
    let or_null = |v: &Value| if truthy(v) { v.clone() } else { Value::Null };
    let given = |s: String| if s.is_empty() { Value::Null } else { s.into() };
    let ok = |method: &str, args: Value| call(method, args).map(Json);
    let as_ = |k: &str, method: &str, args: Value| call(method, args).map(|v| Json(json!({ k: v })));
    let number = |v: &Value| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()).unwrap_or(0.0);
    let int = |v: &Value| v.as_f64().is_some_and(|n| n.fract() == 0.0);
    match (what, get, post) {
        ("ping", ..) => return Ok(Json(json!({ "ok": true, "name": hostname() }))),
        // What newer phone apps look for before they offer more than chats and terminals. (Older ones never ask.)
        ("can", true, _) => return Ok(Json(json!({ "do": REACH, "window": call("w:can", json!([])).unwrap_or(Value::Null) }))),
        // What the window's own page asks of the backend, for the phone: Git, files, tasks, usage, providers...
        ("do", _, true) => {
            let b = body()?; let ch = b["what"].as_str().filter(|c| REACH.contains(c)).ok_or_else(missing)?;
            let args = b["args"].as_array().into_iter().flatten().map(|a| serde_json::value::to_raw_value(a).map_err(|_| bad("Bad JSON"))).collect::<Result<Vec<_>, _>>()?;
            let v: Value = crate::api::call(ch, &args).map_err(|e| (500, e)).and_then(|s| serde_json::from_str(&s).map_err(|e| (500, e.to_string())))?;
            // The window shows some of this, too: it looks again.
            if CHANGES.contains(&ch) { let _ = host::mobile("w:refresh", json!([ch])); }
            return Ok(Json(v));
        }
        // The window itself: its workspaces, tabs, menus and settings.
        ("window", _, true) if !id.is_empty() => { let b = body()?; return ok(&format!("w:{id}"), if b["args"].is_array() { b["args"].clone() } else { json!([]) }); }
        // What the window shows, as pictures of what changed.
        ("screen", true, _) => {
            let v = call("w:look", json!([query("viewer"), query("since").parse::<u64>().unwrap_or(0), query("width").parse::<u64>().unwrap_or(0)]))?;
            return Ok(Answer::File(Reply::new(200, "application/octet-stream", packed(v)).with("Cache-Control", "no-store")));
        }
        // A file of this computer, to look at or keep on the phone.
        ("file", true, _) => {
            let f = resolve(&query("path")); let m = std::fs::metadata(&f).map_err(|_| missing())?; if !m.is_file() { return Err(bad("Not a file")); } if m.len() > MOST { return Err((413, "This file is too large to send".into())); }
            return std::fs::read(&f).map(|b| Answer::File(Reply::new(200, f.to_str().and_then(mime).unwrap_or("application/octet-stream"), b).with("Cache-Control", "no-store"))).map_err(|e| (500, e.to_string()));
        }
        ("project-icon", true, _) => return as_("src", "projectIcon", json!([query("cwd")])),
        ("threads", true, _) if id.is_empty() => return ok("threads", json!([])),
        ("threads", _, true) if id.is_empty() => return as_("id", "create", json!([or_null(&body()?["cwd"])])),
        ("threads", true, _) if action.is_empty() => return ok("history", json!([id])),
        ("threads", true, _) if action == "openui-image" => {
            let (kind, s) = (query("kind"), cut(&query("q"), 4096).to_owned());
            if !matches!(&*kind, "load" | "search" | "preview") || s.is_empty() { return Err(bad("Bad request")); }
            return as_("src", "openuiImage", json!([id, kind, s]));
        }
        ("threads", _, true) => {
            let b = body()?;
            let limited = |k: &str, n: usize| { let v = &b[k]; if truthy(v) { cut(&text(v), n).to_owned() } else { String::new() } };
            match action {
                "send" => {
                    let images: Vec<Value> = b["images"].as_array().into_iter().flatten().filter(|i| i["base64"].is_string()).map(|i| {
                        let name = if truthy(&i["name"]) { text(&i["name"]) } else { "photo.jpg".into() };
                        json!({ "name": Path::new(&name).file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()), "base64": i["base64"] })
                    }).collect();
                    let t = b["text"].as_str().filter(|t| !t.trim().is_empty() || !images.is_empty()).ok_or_else(|| bad("Empty message"))?;
                    let mode = b["mode"].as_str().filter(|m| ["send", "steer", "queue", "schedule"].contains(m)).unwrap_or("send");
                    return ok("send", json!([id, t, images, mode, number(&b["sendAt"]), if b["scheduleMode"] == "clock" { "clock" } else { "countdown" }]));
                }
                "stop" | "continue" => return ok(action, json!([id])),
                "side" => return as_("id", "sideChat", json!([id, b["text"].as_str().unwrap_or("")])),
                "bring-back" => return ok("bringBack", json!([id])),
                "stop-task" if b["task"].is_string() => return ok("stopTask", json!([id, b["task"]])),
                "stop-proc" if int(&b["pid"]) => return ok("stopProc", json!([id, b["pid"]])),
                "subagent" if b["sub"]["subCall"].is_string() => {
                    let sub: Map<String, Value> = ["subCall", "subHarness", "subSession", "subTitle", "subModel", "subDelegated", "subSince", "subStatus"].iter().filter(|k| !b["sub"][**k].is_null()).map(|k| ((*k).into(), text(&b["sub"][*k]).into())).collect();
                    return as_("id", "openSubagent", json!([id, sub]));
                }
                "fork" if int(&b["seg"]) && int(&b["item"]) => return as_("id", "fork", json!([id, b["seg"], b["item"]])),
                "queue" if b["act"].as_str().is_some_and(|a| ["send", "pause", "edit", "remove"].contains(&a)) => return ok("queue", json!([id, b["act"], b["msgId"].as_str()])),
                "respond" => return ok("respond", json!([id, b["answer"]])),
                "opts" => {
                    let mut o: Map<String, Value> = ["harness", "model", "effort", "access"].iter().filter(|k| b[**k].is_string()).map(|k| ((*k).into(), b[*k].clone())).collect();
                    for k in ["fast", "ultra"] { if b[k].is_boolean() { o.insert(k.into(), b[k].clone()); } }
                    return ok("setOpts", json!([id, o]));
                }
                "settle" => return ok("settle", json!([id, truthy(&b["on"])])),
                "act" if b["act"].is_string() => return ok("threadAct", json!([id, b["act"], act_value(&b["value"])])),
                // A tapped chip of the history: a command's card, a file's preview, a picture for the viewer.
                "complete" => return ok("complete", json!([id, b["kind"], limited("query", 4096)])),
                "chip-info" => return ok("chipInfo", json!([id, limited("ref", 200)])),
                "chip-file" => return ok("chipFile", json!([id, limited("path", 4096)])),
                "chip-image" => return as_("src", "chipImage", json!([id, limited("path", 4096)])),
                _ => {}
            }
        }
        ("agents", ..) => return Ok(Json(json!({ "agents": call("agents", json!([given(query("id")), given(query("harness")), query("light") == "1"]))?, "efforts": call("efforts", json!([]))? }))),
        ("projects", ..) => return ok("projects", json!([])),
        ("ssh-hosts", ..) => return ok("sshHosts", json!([])),
        ("workspaces", true, _) => return ok("workspaces", json!([])),
        ("workspaces", _, true) => return ok("createWorkspace", json!([or_null(&body()?["label"])])),
        ("terminals", true, _) if id.is_empty() => return ok("terminals", json!([])),
        ("terminals", true, _) => match action {
            "" | "screen" => return ok("termScreen", json!([id])),
            "history" => return ok("termHistory", json!([id])),
            "stream" => return ok("termStream", json!([id, query("since").trim().parse::<f64>().unwrap_or(0.0)])),
            _ => {}
        },
        ("terminals", _, true) if id.is_empty() => { let b = body()?; return as_("id", "termCreate", json!([or_null(&b["wsId"]), or_null(&b["shell"]), or_null(&b["cwd"])])); }
        ("terminals", _, true) => {
            let b = body()?;
            match action {
                "input" => return ok("termInput", json!([id, if truthy(&b["text"]) { cut(&text(&b["text"]), 65536).to_owned() } else { String::new() }])),
                "resize" => return ok("termResize", json!([id, number(&b["cols"]), number(&b["rows"])])),
                "release" => return ok("termRelease", json!([id])),
                "close" => return ok("termClose", json!([id])),
                "act" if b["act"].is_string() => return ok("termAct", json!([id, b["act"], act_value(&b["value"])])),
                _ => {}
            }
        }
        ("image", ..) => {
            // Pictures of threads only, never any other file: links out of the folder aren't followed either.
            let no = || (403, "Forbidden".to_owned());
            let f = resolve(&query("path"));
            let kind = f.to_str().and_then(mime).filter(|k| k.starts_with("image/") && *k != "image/svg+xml").ok_or_else(no)?;
            if !f.starts_with(resolve(&show(&config_dir()))) { return Err(no()); }
            let real = crate::util::real(&f).map_err(|_| missing())?;
            if !crate::util::real(config_dir()).is_ok_and(|d| real.starts_with(d)) { return Err(no()); }
            return std::fs::read(real).map(|b| Answer::File(Reply::new(200, kind, b).with("Cache-Control", "private, max-age=86400"))).map_err(|_| missing());
        }
        _ => {}
    }
    Err(missing())
}
/// How much of a file goes to the phone at once.
const MOST: u64 = 100 << 20;
/// A head as JSON with its length before it, and the pictures it tells of, one after the other.
fn packed(mut v: Value) -> Vec<u8> {
    let l: Vec<Vec<u8>> = v["parts"].as_array_mut().into_iter().flatten().map(|p| { let b = p["data"].take().as_str().and_then(unb64).unwrap_or_default(); p.as_object_mut().map(|p| p.remove("data")); p["size"] = json!(b.len()); b }).collect();
    let head = v.to_string().into_bytes(); let mut out = (head.len() as u32).to_le_bytes().to_vec(); out.extend(head); for b in l { out.extend(b); } out
}
/// What a phone may ask of the backend. It has terminals, so it could do all of this anyway; what isn't here is the page's own business.
const REACH: &[&str] = &[
    "profiles:list", "profiles:create", "profiles:update", "profiles:delete", "profiles:setDefault", "shell:list", "ssh:hosts", "ssh:save-host", "ssh:remove-host", "ssh:test-host",
    "fs:path-kind", "fs:list-dir", "fs:rename", "fs:create", "fs:trash", "fs:attachment-preview", "fs:office-preview", "fs:attachment-info", "fs:read-image", "file:save-temp", "file:resolve", "shell:open-external", "shell:show-in-folder", "shell:open-in-vscode", "shell:open-document",
    "git:branch", "git:status", "git:branches", "git:checkout", "git:snapshot", "git:turn-diff", "git:undo-turn", "git:worktree-add", "git:pull-requests", "github:all-pull-requests", "github:login-start", "github:login-wait", "github:login-cancel", "github:login-open", "project:create", "project:icon", "favicon:get",
    "servers:list", "servers:kill", "tasks:list", "tasks:end", "skills:list", "skills:set-enabled", "providers:status", "providers:save", "providers:check-updates", "providers:update-agent", "acp-registry:search", "acp-registry:prepare", "acp-registry:login", "acp-registry:icon",
    "agent-login:start", "agent-login:wait", "agent-login:code", "agent-login:cancel", "agent-login:open", "threads:search", "threads:handoff", "chat:models", "chat:commands", "chat:bg-procs", "chat:bg-stop", "chat:runs", "chat:run-stop", "usage:limits", "usage:stats",
    "stt:list", "stt:model", "mobile:pairing", "mobile:firewall",
];
/// Those after which the window has to look again.
const CHANGES: &[&str] = &["profiles:create", "profiles:update", "profiles:delete", "profiles:setDefault", "ssh:save-host", "ssh:remove-host", "git:checkout", "git:undo-turn", "git:worktree-add", "skills:set-enabled", "providers:save", "providers:update-agent", "acp-registry:prepare", "github:login-wait", "agent-login:wait"];
/// %-escapes undone. None: not valid.
pub fn percent(s: &str) -> Option<String> {
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() { if b[i] == b'%' { out.push(u8::from_str_radix(s.get(i + 1..i + 3).filter(|h| h.bytes().all(|c| c.is_ascii_hexdigit()))?, 16).ok()?); i += 3; } else { out.push(b[i]); i += 1; } }
    String::from_utf8(out).ok()
}
fn hostname() -> String { crate::sys::hostname() }
