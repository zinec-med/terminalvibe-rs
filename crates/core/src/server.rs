//! Browser mode: the app in a browser tab instead of its own window.
//!   http://127.0.0.1:6969   the UI, and what it can ask over plain HTTP
//!   ws://127.0.0.1:7681     its terminals (binary messages: 36 bytes of terminal id, then data) and agent requests
use crate::http::{self, Reply, Request};
use crate::transcript::truthy;
use crate::util::*;
use crate::{config, context, control, files, host, mobile, procs, secrets, skills, tasks, terms};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{LazyLock, Mutex};
use tungstenite::handshake::server::{ErrorResponse, Request as Hello, Response};
use tungstenite::protocol::{Role, WebSocketConfig};
use tungstenite::{Message, WebSocket};

const ID: usize = 36;
const MAX_MESSAGE: usize = 128 << 20; // workspace exports take 64 MiB, plus JSON's escapes

struct Settings { ws: u16, app: u16, dev: String, token: String, host: String }
fn settings() -> &'static Settings {
    static S: LazyLock<Settings> = LazyLock::new(|| {
        let port = |k: &str, d| env_var(k).and_then(|p| p.trim().parse().ok()).unwrap_or(d);
        let token = env_var("TV_REMOTE_TOKEN").unwrap_or_default();
        let host = if token.is_empty() { "127.0.0.1".into() } else { env_var("TV_HOST").unwrap_or_else(|| "0.0.0.0".into()) };
        Settings { ws: port("WS_PORT", 7681), app: port("APP_PORT", 6969), dev: env_var("DEV_APP_PORT").unwrap_or_else(|| "7769".into()), token, host }
    });
    &S
}

// ── Clients ──
enum Out { Text(String), Data(String, String), Raw(Vec<u8>) }
#[derive(Clone)]
struct Client { id: u64, out: Sender<Out> }
impl Client { fn say(&self, v: Value) { let _ = self.out.send(Out::Text(v.to_string())); } }
#[derive(Default)]
struct Hub { owner: HashMap<String, Client>, agents: Vec<Client>, next: u64 }
static HUB: LazyLock<Mutex<Hub>> = LazyLock::new(Default::default);
fn owner(tab: &str) -> Option<Client> { HUB.lock().unwrap().owner.get(tab).cloned() }

struct Page;
impl host::Host for Page {
    fn emit(&self, channel: &str, json: String) {
        let v: Value = serde_json::from_str(&json).unwrap_or_default();
        let id = v["id"].as_str().unwrap_or("");
        match channel {
            "terminal:data" => {
                let Some(d) = v["data"].as_str() else { return };
                match owner(id) { Some(c) => { let _ = c.out.send(Out::Data(id.into(), d.into())); } None => terms::ack(id, crate::flow::utf16_len(d)) }
            }
            "terminal:exit" => if let Some(c) = { HUB.lock().unwrap().owner.remove(id) } { c.say(json!({ "type": "exit", "id": id, "code": v["code"] })); },
            "terminal:agent-exit" => if let Some(c) = owner(id) { c.say(json!({ "type": "agent-exit", "id": id, "name": v["name"] })); },
            "agent:request" | "secret:request" => {
                let c = HUB.lock().unwrap().agents.first().cloned();
                let mut o = v;
                o["type"] = channel.into();
                if let Some(c) = c { c.say(o); }
            }
            _ => {}
        }
    }
}
fn one_tab() -> Res<()> {
    match HUB.lock().unwrap().agents.len() {
        1 => Ok(()),
        0 => Err("No ready browser tab. Open or refresh TerminalVibe in your browser.".into()),
        _ => Err("Multiple browser tabs connected. Keep one TerminalVibe browser tab open for orchestration.".into()),
    }
}

/// A message as the protocol has it; from a server it is never masked.
fn frame(op: u8, body: &[&[u8]]) -> Vec<u8> {
    let n: usize = body.iter().map(|b| b.len()).sum();
    let mut f = Vec::with_capacity(n + 10);
    f.push(0x80 | op);
    match n { 0..=125 => f.push(n as u8), 126..=65535 => { f.push(126); f.extend((n as u16).to_be_bytes()); } _ => { f.push(127); f.extend((n as u64).to_be_bytes()); } }
    for b in body { f.extend(*b); }
    f
}
/// Everything a client gets goes through one thread. Terminal output counts as shown once it is on its way: a slow
/// browser holds the program back instead of filling memory.
fn writer(mut s: TcpStream, rx: Receiver<Out>) {
    for o in rx {
        let ok = match &o {
            Out::Text(t) => s.write_all(&frame(1, &[t.as_bytes()])),
            Out::Data(id, d) => { let mut i = [0u8; ID]; let n = id.len().min(ID); i[..n].copy_from_slice(&id.as_bytes()[..n]); let r = s.write_all(&frame(2, &[&i, d.as_bytes()])); terms::ack(id, crate::flow::utf16_len(d)); r }
            Out::Raw(b) if b.is_empty() => break,
            Out::Raw(b) => s.write_all(b),
        };
        if ok.is_err() { break; }
    }
    let _ = s.shutdown(std::net::Shutdown::Both);
}
/// The reading side. What the protocol itself has to answer (pings, closing) takes its turn with the rest.
struct Reader { s: TcpStream, out: Sender<Out> }
impl Read for Reader { fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> { self.s.read(b) } }
impl Write for Reader {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { if !b.is_empty() { let _ = self.out.send(Out::Raw(b.to_vec())); } Ok(b.len()) }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}
fn allowed(q: &Hello) -> bool {
    let c = settings();
    let h = |k: &str| q.headers().get(k).map_or("", |v| v.to_str().unwrap_or("\0"));
    if !c.token.is_empty() {
        use sha2::Digest;
        let sha = |s: &str| sha2::Sha256::digest(s);
        if !mobile::same(&sha(h("authorization").strip_prefix("Bearer ").unwrap_or("")), &sha(&c.token)) { return false; }
    }
    // Programs send no origin; of the pages, only this app's.
    let o = h("origin");
    if o.is_empty() { return true; }
    url::Url::parse(o).is_ok_and(|u| u.scheme() == "http" && matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")) && { let p = u.port().map(|p| p.to_string()).unwrap_or_default(); p == c.app.to_string() || p == c.dev })
}
fn client(s: TcpStream) {
    let _ = (s.set_nodelay(true), s.set_read_timeout(Some(std::time::Duration::from_secs(20))));
    #[allow(clippy::result_large_err)]
    let check = |q: &Hello, r: Response| if allowed(q) { Ok(r) } else { let mut e = ErrorResponse::new(None); *e.status_mut() = tungstenite::http::StatusCode::UNAUTHORIZED; Err(e) };
    let Ok(ws) = tungstenite::accept_hdr(s, check) else { return };
    let s = ws.get_ref();
    let _ = s.set_read_timeout(None);
    let (Ok(r), Ok(w)) = (s.try_clone(), s.try_clone()) else { return };
    let (tx, rx) = channel();
    let me = Client { id: { let mut h = HUB.lock().unwrap(); h.next += 1; h.next }, out: tx.clone() };
    std::thread::spawn(move || writer(w, rx));
    me.say(json!({ "type": "ready", "port": settings().ws, "sessionContextDrop": true, "workspaceContextDrop": true, "fileDrop": true, "platform": platform() }));
    let limit = WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE)).max_frame_size(Some(MAX_MESSAGE));
    let mut ws = WebSocket::from_raw_socket(Reader { s: r, out: tx }, Role::Server, Some(limit));
    let mut tabs = HashSet::new();
    while let Ok(m) = ws.read() {
        match m {
            Message::Binary(b) if b.len() > ID => {
                let id = String::from_utf8_lossy(&b[..ID]).trim().to_owned();
                if terms::pid(&id).is_some() { terms::write(&id, &b[ID..]); } else { me.say(json!({ "type": "error", "id": id, "message": "Session ended" })); }
            }
            Message::Text(t) => if let Ok(v) = serde_json::from_str::<Value>(&t) { if v.is_object() { handle(&me, &mut tabs, v); } },
            _ => {}
        }
    }
    // The tab is gone, and its terminals with it.
    let agent = { let mut h = HUB.lock().unwrap(); let n = h.agents.len(); h.agents.retain(|c| c.id != me.id); h.agents.len() != n };
    if agent { control::page_gone(); }
    for id in tabs { if owner(&id).is_some_and(|c| c.id == me.id) { HUB.lock().unwrap().owner.remove(&id); terms::close(&id); } }
    let _ = me.out.send(Out::Raw(vec![]));
}
fn handle(me: &Client, tabs: &mut HashSet<String>, m: Value) {
    let id = m["id"].as_str().unwrap_or("").to_owned();
    // Work that takes a moment, and its answer.
    let later = |kind: &'static str, key: &'static str, f: Box<dyn FnOnce() -> Res<Value> + Send>| {
        let (me, q) = (me.clone(), m["requestId"].clone());
        std::thread::spawn(move || { let mut o = json!({ "type": kind, "requestId": q }); match f() { Ok(v) => o[key] = v, Err(e) => o["error"] = e.into() } me.say(o); });
    };
    let size = |k: &str, d: u16| m[k].as_f64().or_else(|| m[k].as_str()?.trim().parse().ok()).map(|n| n as u16).filter(|n| *n > 0).unwrap_or(d);
    match m["type"].as_str().unwrap_or("") {
        "file:save-temp" => {
            let there = tabs.contains(&id) && terms::pid(&id).is_some();
            let (name, data) = (m["name"].clone(), m["data"].clone());
            later("file:result", "path", Box::new(move || {
                if !there { return Err("The target terminal is no longer available".into()); }
                if data.as_str().and_then(unb64).is_none() { return Err("Invalid file upload or file exceeds 64 MiB".into()); }
                files::save_dropped(&name, &json!({ "$b64": data }), &std::env::temp_dir())
            }));
        }
        k @ ("workspace-context" | "session-context") => {
            let mine = tabs.contains(&id);
            let (work, c) = (k == "workspace-context", if k == "workspace-context" { m["workspaceContext"].clone() } else { m["sessionId"].clone() });
            later(if work { "workspace-context:result" } else { "session-context:result" }, "result", Box::new(move || {
                if !mine { return Err("Unknown chat target".into()); }
                if work { context::attach_workspace(&id, &c) } else { context::attach_session(&id, c.as_str().unwrap_or("")) }
            }));
        }
        "agent:ready" => {
            { let mut h = HUB.lock().unwrap(); if !h.agents.iter().any(|c| c.id == me.id) { h.agents.push(me.clone()); } }
            control::page_loading(); // another tab may do other things than the last one
            control::page_loaded();
        }
        k @ ("agent:result" | "secret:resolve") => {
            if !HUB.lock().unwrap().agents.iter().any(|c| c.id == me.id) { return; }
            if k == "agent:result" { control::result(&m) } else { control::secret_resolve(&m) }
        }
        "create" => {
            let done = |ok: bool| if truthy(&m["requestId"]) { me.say(json!({ "type": "agent:created", "requestId": m["requestId"], "started": ok })); };
            let there = terms::pid(&id).is_some();
            if id.is_empty() || (there && !truthy(&m["replaceIdle"])) { return done(false); }
            let spec = json!({ "id": id, "cols": size("cols", 80), "rows": size("rows", 24), "cwd": m["cwd"].as_str(), "inheritFromId": m["inheritFromId"].as_str().filter(|i| tabs.contains(*i)),
                "executable": m["executable"].as_str(), "argv": m["argv"].as_array(), "returnToShell": m["returnToShell"], "replaceIdle": m["replaceIdle"], "replaceClaude": m["replaceClaude"], "secretGrant": if m.get("secretGrant").is_some() { json!(m["secretGrant"].as_str().unwrap_or("")) } else { Value::Null } });
            let before = HUB.lock().unwrap().owner.insert(id.clone(), me.clone()); // its first output must find us
            let r = serde_json::from_value(spec).map_err(|e| e.to_string()).and_then(|s| terms::start(s, false));
            match &r {
                Ok(()) => { tabs.insert(id.clone()); }
                Err(e) => {
                    let mut h = HUB.lock().unwrap();
                    match before { Some(b) => h.owner.insert(id.clone(), b), None => h.owner.remove(&id) };
                    if !e.is_empty() { me.say(json!({ "type": "error", "id": id, "msg": e })); }
                }
            }
            done(r.is_ok());
        }
        "resize" => terms::resize(&id, size("cols", 80), size("rows", 24)),
        "close" => { HUB.lock().unwrap().owner.remove(&id); secrets::revoke_pane(&id); terms::close(&id); tabs.remove(&id); }
        "hasprocess" => {
            let r = terms::pid(&id).map_or_else(|| json!({}), procs::running_details);
            let or_null = |k: &str| if truthy(&r[k]) { r[k].clone() } else { Value::Null };
            me.say(json!({ "type": "hasprocess", "id": id, "running": r["running"] == true, "name": or_null("name"), "pid": or_null("pid"), "command": or_null("command") }));
        }
        "ping" => me.say(json!({ "type": "pong" })),
        _ => {}
    }
}

// ── The UI, and what it asks over HTTP ──
fn mime(p: &str) -> &'static str {
    match p.rsplit_once('.').map_or("", |e| e.1).to_ascii_lowercase().as_str() { "html" => "text/html", "css" => "text/css", "js" => "application/javascript", "json" => "application/json", "png" => "image/png", "jpg" => "image/jpeg", "svg" => "image/svg+xml", "ico" => "image/x-icon", "woff2" => "font/woff2", "woff" => "font/woff", "wasm" => "application/wasm", "pdf" => "application/pdf", _ => "application/octet-stream" }
}
fn local(h: &str) -> bool { re!(r"^(127\.0\.0\.1|localhost|\[::1\])(:\d+)?$").is_match(h) }
fn page(q: Request, s: &mut TcpStream) -> Option<Reply> {
    let empty = |n: u16| Some(Reply { status: n, headers: vec![], body: vec![] });
    // A page elsewhere whose name suddenly means this machine must not get to the files or the servers.
    if !local(q.header("host")) { return empty(403); }
    let path = match url::Url::parse(&q.target) { Ok(u) if u.scheme().starts_with("http") => u.path().to_owned(), _ => q.target.split(['?', '#']).next().unwrap_or("/").to_owned() };
    let json = |n: u16, v: Value| Some(Reply::json(n, &v).with("Cache-Control", "no-store"));
    let err = |n: u16, e: &str| json(n, json!({ "error": e }));
    let done = |r: Res<Value>| match r { Ok(v) => json(200, v), Err(e) => err(400, &e) };
    let (origin, own) = (q.header("origin"), format!("http://{}", q.header("host")));
    let body = |max: usize| if q.body.len() > max { Err("Request too large".into()) } else { serde_json::from_slice::<Value>(if q.body.is_empty() { b"{}" } else { &q.body }).map_err(|e| e.to_string()) };
    let is_json = re!(r"^application/json\b").is_match(q.header("content-type"));
    match path.as_str() {
        "/api/skills" => {
            if !origin.is_empty() && origin != own { return err(403, "Invalid origin"); }
            return match q.method.as_str() {
                "GET" => json(200, skills::list()),
                "POST" if q.header("content-type") != "application/json" || origin != own => err(403, "Use same-origin JSON"),
                "POST" => done(body(4096).and_then(|b| skills::set_enabled(&b["id"], &b["enabled"]))),
                _ => err(405, "Use GET or POST"),
            };
        }
        "/api/tasks" | "/api/servers" => {
            if path == "/api/servers" && q.method != "GET" { return err(405, "Use GET"); }
            if !origin.is_empty() && origin != own { return err(403, "Invalid origin"); }
            if q.method != "GET" { return err(405, "Use GET"); }
            return json(200, if path == "/api/tasks" { tasks::list(terms::roots()) } else { json!({ "servers": tasks::servers() }) });
        }
        // A foreign page can't send JSON without asking first, and its origin tells it apart.
        "/api/tasks/end" | "/api/servers/kill" => {
            if path == "/api/tasks/end" && !origin.is_empty() && origin != own { return err(403, "Invalid origin"); }
            if q.method != "POST" || !is_json { return err(405, "Use POST with JSON"); }
            if origin != own { return err(403, "Invalid origin"); }
            return done(body(1024).and_then(|b| if path == "/api/tasks/end" { tasks::end(&b["key"], terms::roots()) } else { tasks::kill_server(&b) }).map(|_| json!({ "ok": true })));
        }
        _ => {}
    }
    let missing = || Some(Reply { status: 404, headers: vec![], body: b"Not found".to_vec() });
    if let Some(p) = path.strip_prefix("/local/") {
        let Some(p) = mobile::percent(p) else { return empty(400) };
        let Some((mut f, m)) = std::fs::File::open(&p).ok().and_then(|f| { let m = f.metadata().ok()?; m.is_file().then_some((f, m)) }) else { return missing() };
        // Of any size: straight from the disk.
        let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", mime(&p), m.len());
        if s.write_all(head.as_bytes()).is_ok() && q.method != "HEAD" { let _ = std::io::copy(&mut f, s); }
        return None;
    }
    let dir = config::ui_dir();
    let name = path.trim_start_matches('/');
    let f = normalize(&dir.join(if name.is_empty() { "index.html" } else { name }));
    if !f.starts_with(&dir) { return empty(403); }
    match std::fs::read(&f) { Ok(b) => Some(Reply::new(200, mime(&f.to_string_lossy()), b).with("Cache-Control", "no-cache")), Err(_) => missing() }
}

/// `terminalvibe-server`: runs until it is told to stop.
pub fn main() {
    let c = settings();
    if !c.token.is_empty() && c.token.encode_utf16().count() < 16 { eprintln!("TV_REMOTE_TOKEN must be at least 16 characters"); std::process::exit(1); }
    // Before any thread starts, so that only the wait below gets them.
    let stop = crate::sys::Stop::new();
    host::set(Page);
    control::set_gate(one_tab);
    skills::sync();
    let control = control::start(None).unwrap_or_else(|e| { eprintln!("[agent-control] {e}"); std::process::exit(1) });
    println!("[agent-control] Ready: {}", control.file.display());
    terms::set_control_file(control.file.clone());
    match TcpListener::bind(("127.0.0.1", c.app)) {
        Ok(l) => {
            http::serve(l, 1 << 20, |q, r| page(q, r.get_mut()));
            println!("TerminalVibe app server listening on http://127.0.0.1:{}\nOpen http://127.0.0.1:{0} in your browser", c.app);
        }
        Err(e) => { eprintln!("[app] {e}"); drop(control); std::process::exit(1); }
    }
    match TcpListener::bind((c.host.as_str(), c.ws)) {
        Ok(l) => {
            println!("TerminalVibe PTY server listening on ws://{}:{}{}", c.host, c.ws, if c.token.is_empty() { "" } else { " (remote access, token required)" });
            std::thread::spawn(move || for s in l.incoming() { match s { Ok(s) => { std::thread::spawn(move || client(s)); } Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)) } });
        }
        Err(e) => eprintln!("[ws] {e}"),
    }
    stop.wait();
    println!("[server] Shutting down gracefully...");
    control::page_gone();
    terms::close_all();
    drop(control);
}
