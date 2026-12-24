//! Another driver for browser pages, for those who ask for it (TERMINALVIBE_BROWSER_HARNESS=on): the browser-harness
//! tool, which works on this app's pages over its loopback DevTools port. The app still opens and closes the pages. It has
//! no agent cursor and stalls on pages off screen. What it can't do, or a machine without it, falls back to the app's own.
use crate::sys::libc;
use super::control;
use crate::page::capture::hash;
use crate::page::js_round;
use crate::transcript::{cut, text, truthy};
use crate::util::*;
use serde_json::{json, Map, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const NAME: &str = "browser-harness";
const SNAP: (&str, &str) = ("__tvHarnessSnap", include_str!("../../data/page/snapshot.js"));
const ACT: (&str, &str) = ("__tvHarnessAct", include_str!("../../data/page/act.js"));
#[derive(Debug)]
pub struct Fail { pub message: String, /// Nothing was sent yet: the app's own driver may do it.
    pub early: bool, unsupported: bool }
type R<T> = Result<T, Fail>;
fn unsupported(m: impl Into<String>) -> Fail { Fail { message: m.into(), early: true, unsupported: true } }
fn late(m: impl Into<String>) -> Fail { Fail { message: m.into(), early: false, unsupported: false } }

// ── The tool: an MCP server of its own ──
struct Client { child: Child, to: ChildStdin, from: Receiver<Value>, seq: u64 }
impl Drop for Client { fn drop(&mut self) { unsafe { libc::kill(self.child.id() as i32, libc::SIGTERM); } for _ in 0..20 { if matches!(self.child.try_wait(), Ok(Some(_))) { return; } nap(10.0); } let _ = self.child.kill(); let _ = self.child.wait(); } }
impl Client {
    fn start(file: &str, args: &[String], e: &Env) -> R<Client> {
        let gone = |m: String| Fail { message: m, early: true, unsupported: false };
        let f = which(file, e).ok_or_else(|| gone(format!("spawn {file} ENOENT")))?;
        let mut child = crate::sys::command(f).args(args).env_clear().envs(e).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| gone(e.to_string()))?;
        let (to, out, (tx, from)) = (child.stdin.take().unwrap(), child.stdout.take().unwrap(), channel());
        std::thread::spawn(move || for l in BufReader::new(out).split(b'\n') { let Ok(l) = l else { break }; if let Ok(v) = serde_json::from_slice(&l) { if tx.send(v).is_err() { break; } } });
        let mut c = Client { child, to, from, seq: 0 };
        c.ask("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "terminalvibe", "version": "1.0.0" } }), 120_000)?;
        let _ = c.say(json!({ "jsonrpc": "2.0", "method": "notifications/initialized", "params": {} }));
        Ok(c)
    }
    fn say(&mut self, v: Value) -> std::io::Result<()> { self.to.write_all(format!("{v}\n").as_bytes()) }
    fn dead(&mut self) -> Fail { nap(20.0); Fail { message: format!("browser-harness-mcp exited ({})", self.child.try_wait().ok().flatten().map_or("closed".into(), |s| s.code().map_or("signal".into(), |c| format!("code {c}")))), early: true, unsupported: false } }
    fn ask(&mut self, method: &str, params: Value, ms: u64) -> R<Value> {
        self.seq += 1;
        let id = self.seq;
        if self.say(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).is_err() { return Err(self.dead()); }
        let end = Instant::now() + Duration::from_millis(ms);
        loop {
            match self.from.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(mut v) if v["id"] == id => return if truthy(&v["error"]) { Err(late([&v["error"]["message"], &v["error"]["code"]].into_iter().find(|x| truthy(x)).map_or("browser-harness error".into(), text))) } else { Ok(v["result"].take()) },
                Ok(_) => {} // the answer to something that had timed out
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return Err(late(format!("browser-harness {method} timed out"))),
                Err(_) => return Err(self.dead()),
            }
        }
    }
}
#[derive(Default)]
struct Bridge { client: Option<Client>, tab: String, not_before: u64 }
static BRIDGE: Mutex<Bridge> = Mutex::new(Bridge { client: None, tab: String::new(), not_before: 0 });
fn port() -> Option<u16> { control::cdp().1 }
fn on(k: &str) -> bool { matches!(k, "navigate" | "read" | "act" | "evaluate" | "screenshot") }
pub fn available(method: &str) -> bool { on(method) && env_var("TERMINALVIBE_BROWSER_HARNESS").as_deref() == Some("on") && port().is_some() }
/// One call after another: they share the tool's current tab.
pub fn call(method: &str, a: &Value) -> R<Value> {
    let mut b = BRIDGE.lock().unwrap_or_else(|e| { BRIDGE.clear_poison(); e.into_inner() });
    if method == "navigate" { return b.navigate(a); }
    let t = b.drive(a, None)?;
    match method {
        "read" if a["logs"] == true => Err(unsupported("browser_read logs use the built-in driver")),
        "read" => b.snapshot(&t, a),
        "act" => b.act(a, &t),
        "evaluate" => {
            let ms = a["timeoutMs"].as_f64().unwrap_or(15000.0);
            // Statements become an expression in the app's own page, which has the parser for it.
            let code = control::rpc("evaluate", json!({ "paneId": a["paneId"], "expression": a["expression"], "script": true, "parseOnly": true })).map_err(late)?;
            let v = b.js(code["expression"].as_str().or(a["expression"].as_str()).unwrap_or(""), (ms + 10000.0).min(120_000.0) as u64)?;
            let i = b.info();
            let kind = match &v { Value::Null => "null", Value::Array(_) => "array", Value::Bool(_) => "boolean", Value::Number(_) => "number", Value::String(_) => "string", _ => "object" };
            Ok(merge(meta(&t), json!({ "value": v, "valueType": kind, "url": or(&i["url"], &t["url"]), "title": or(&i["title"], &Value::Null) })))
        }
        _ => b.screenshot(a, &t),
    }
}
pub fn stop() { BRIDGE.lock().unwrap_or_else(|e| e.into_inner()).client = None; }

// ── Small things ──
fn nap(ms: f64) { if ms > 0.0 { std::thread::sleep(Duration::from_micros((ms * 1000.0) as u64)); } }
fn merge(mut a: Value, b: Value) -> Value { if let Value::Object(b) = b { for (k, v) in b { a[&k] = v; } } a }
fn or(a: &Value, b: &Value) -> Value { if truthy(a) { a.clone() } else if truthy(b) { b.clone() } else { "".into() } }
fn some(k: &str, v: &Value) -> Value { let mut m = Map::new(); if truthy(v) { m.insert(k.into(), v.clone()); } m.into() }
fn has(v: &Value) -> bool { !v.is_null() }
fn f(v: &Value) -> Option<f64> { v.as_f64() }
fn via(t: &Value) -> Value { merge(some("via", &t["via"]), some("tabId", &t["tabId"])) }
fn meta(t: &Value) -> Value { merge(merge(json!({ "paneId": t["paneId"], "type": t["type"] }), via(t)), json!({ "driver": NAME })) }
fn option(v: &Value, or_true: Value) -> Option<Value> { if *v == true { Some(or_true) } else if truthy(v) { Some(v.clone()) } else { None } }
fn bit(m: &str) -> Option<u8> { Some(match m.trim().to_lowercase().as_str() { "alt" | "option" | "opt" => 1, "ctrl" | "control" | "ctl" | "mod" | "cmdorctrl" | "commandorcontrol" => 2, "shift" => 8, "meta" | "cmd" | "command" | "super" | "win" | "os" => 4, _ => return None }) }
fn names(v: &Value) -> Vec<String> { v.as_array().into_iter().flatten().map(text).collect() }
fn bits(l: &[String]) -> u8 { l.iter().filter_map(|m| bit(m)).fold(0, |a, b| a | b) }
/// "Ctrl++" is Ctrl with the "+" key.
fn chord(k: &str) -> (Vec<String>, Vec<String>) {
    let mut l: Vec<&str> = k.split('+').collect();
    if l.len() > 1 && l.last() == Some(&"") { *l.last_mut().unwrap() = "+"; }
    l.iter().map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()).partition(|p| bit(p).is_some())
}
fn key_name(k: &str) -> String {
    match k.trim().to_lowercase().as_str() { "return" => "Enter", "esc" | "escape" => "Escape", "space" | "spacebar" => " ", "tab" => "Tab", "del" | "delete" => "Delete", "bksp" | "backspace" => "Backspace", "up" | "arrowup" => "ArrowUp", "down" | "arrowdown" => "ArrowDown", "left" | "arrowleft" => "ArrowLeft", "right" | "arrowright" => "ArrowRight", "pageup" => "PageUp", "pagedown" => "PageDown", "home" => "Home", "end" => "End", _ => k.trim() }.into()
}
fn key_event(k: &str, kind: &str, mods: u8) -> Value {
    let n = key_name(k);
    let one = Some(n.as_bytes()[0]).filter(|c| n.len() == 1 && c.is_ascii_alphanumeric());
    let (code, vk) = match n.as_str() {
        "Enter" => (n.clone(), 13), "Escape" => (n.clone(), 27), "Tab" => (n.clone(), 9), "Backspace" => (n.clone(), 8), "Delete" => (n.clone(), 46), " " => ("Space".into(), 32),
        "ArrowUp" => (n.clone(), 38), "ArrowDown" => (n.clone(), 40), "ArrowLeft" => (n.clone(), 37), "ArrowRight" => (n.clone(), 39), "Home" => (n.clone(), 36), "End" => (n.clone(), 35), "PageUp" => (n.clone(), 33), "PageDown" => (n.clone(), 34),
        _ => match one { Some(c) => (format!("{}{}", if c.is_ascii_digit() { "Digit" } else { "Key" }, c.to_ascii_uppercase() as char), u32::from(c.to_ascii_uppercase())), None => re!(r"(?i)^F([1-9]|1\d|2[0-4])$").captures(&n).map_or((n.clone(), 0), |c| (n.to_uppercase(), 111 + c[1].parse::<u32>().unwrap())) },
    };
    let mut o = json!({ "type": kind, "key": n, "code": code, "windowsVirtualKeyCode": vk, "nativeVirtualKeyCode": vk, "modifiers": mods });
    if kind == "keyDown" && mods == 0 && n.encode_utf16().count() == 1 { o["text"] = n.into(); }
    o
}
fn pointed(t: &Value) -> bool { f(&t["x"]).is_some() && f(&t["y"]).is_some() }
/// A step as asked for: under its own name, and with its target.
struct Step { s: Value, action: String, target: Value, has: bool, element: bool }
fn step(raw: &Value) -> Step {
    let mut s = if raw.is_object() { raw.clone() } else { json!({}) };
    let (a, button) = match s["action"].as_str().unwrap_or("") { "left_click" => ("click", "left"), "right_click" => ("click", "right"), "middle_click" => ("click", "middle"), "double_click" => ("dblclick", "left"), "mouse_move" => ("move", ""), "key" | "hotkey" => ("press", ""), "done" => ("release", ""), a => (a, "") };
    let action = a.to_owned();
    if !button.is_empty() && s.get("button").is_none() { s["button"] = button.into(); }
    if let Some(l) = s["keys"].as_array().filter(|l| !l.is_empty()) { s["key"] = l.iter().map(text).collect::<Vec<_>>().join("+").into(); }
    if !s["target"].is_object() && pointed(&s) { s["target"] = json!({ "x": s["x"], "y": s["y"] }); }
    let t = if s["target"].is_object() { s["target"].clone() } else { json!({}) };
    const BY: [&str; 5] = ["ref", "selector", "text", "label", "role"];
    Step { action, has: BY.iter().any(|k| t.get(k).is_some()) || pointed(&t), element: BY.iter().any(|k| truthy(&t[*k])), target: t, s }
}
impl Step {
    fn clear(&self) -> bool { self.s.get("clear").map_or(self.has, |c| *c == true) }
    /// What the page's own part of the work is told.
    fn params(&self) -> Value {
        let (s, a) = (&self.s, self.action.as_str());
        let mut o = json!({ "action": a });
        let mut put = |l: &[&str]| for k in l { if let Some(v) = s.get(k) { o[*k] = v.clone(); } };
        put(&["clickCount", "holdMs", "modifiers"]);
        match a { "type" => put(&["text", "delayMs"]), "paste" => put(&["text"]), "select" => put(&["value", "label", "text", "index"]), "press" | "keyDown" | "keyUp" => put(&["key", "repeat"]), "scroll" | "wheel" => put(&["dy", "dx"]), "move" | "hover" => put(&["segments", "durationMs"]), "waitFor" => put(&["urlContains", "timeoutMs"]), "drag" => put(&["to", "points", "segments", "durationMs", "html5"]), _ => {} }
        if self.has { o["target"] = self.target.clone(); }
        if s.get("button").is_some() { o["button"] = text(&s["button"]).to_lowercase().into(); }
        let is = |k: &str| Value::from(s[k] == true);
        match a {
            "type" => { o["clear"] = self.clear().into(); o["submit"] = is("submit"); }
            "check" => o["checked"] = (s["checked"] != false).into(),
            "scroll" | "wheel" => { o["smooth"] = is("smooth"); if let Some(n) = [&s["ticks"], &s["steps"]].into_iter().find(|n| has(n)) { o["steps"] = n.clone(); } }
            "waitFor" => { o["gone"] = is("gone"); o["enabled"] = is("enabled"); }
            _ => {}
        }
        o
    }
}
struct State { url: Value, at: Option<(f64, f64)>, held: bool }

impl Bridge {
    fn client(&mut self) -> R<&mut Client> {
        if self.client.as_mut().is_some_and(|c| matches!(c.child.try_wait(), Ok(Some(_)))) { self.client = None; }
        if self.client.is_none() {
            if now_ms() < self.not_before { return Err(unsupported("browser-harness is unavailable right now (recent start failure; the built-in driver is in use)")); }
            let (pid, port) = control::cdp();
            let port = port.ok_or_else(|| unsupported("no loopback CDP port on this TerminalVibe instance"))?;
            let mut e = env();
            for k in ["ELECTRON_RUN_AS_NODE", "TERMINALVIBE_DELEGATE_LAUNCH", "TERMINALVIBE_DELEGATE_ACCESS", "TERMINALVIBE_DELEGATE_ACCESS_FILE", "TERMINALVIBE_DELEGATE_CWD"] { e.remove(k); }
            e.insert("BU_CDP_URL".into(), format!("http://127.0.0.1:{port}"));
            e.insert("BH_TAB_MARKER".into(), "0".into());
            for (k, v) in [("BU_NAME", pid.map_or(String::from("terminalvibe"), |p| format!("terminalvibe-{p}"))), ("BH_OWNER", "terminalvibe".into()), ("BROWSER_USE_OFFLINE", "1".into()), ("BH_HOME", show(&super::data_dir().join(NAME))), ("BH_IDLE_TIMEOUT", "120".into())] { if e.get(k).is_none_or(String::is_empty) { e.insert(k.into(), v); } }
            let list: Vec<(String, Vec<String>)> = match env_var("TERMINALVIBE_BROWSER_HARNESS_CMD") {
                Some(raw) => vec![serde_json::from_str::<Value>(&raw).ok().filter(|c| truthy(&c["file"])).map_or((raw, vec![]), |c| (text(&c["file"]), names(&c["args"])))],
                None => [("browser-harness-mcp", &[][..]), ("uvx", &["--from", "browser-harness[mcp]", "browser-harness-mcp"][..]), ("uv", &["tool", "run", "--from", "browser-harness[mcp]", "browser-harness-mcp"][..])].map(|(f, a)| (f.into(), a.iter().map(|a| (*a).into()).collect())).into(),
            };
            let mut last = unsupported("browser-harness could not start");
            for (file, args) in list { match Client::start(&file, &args, &e) { Ok(c) => { self.client = Some(c); self.tab.clear(); break; } Err(e) => last = e } }
            if self.client.is_none() { self.not_before = now_ms() + 60_000; return Err(last); }
        }
        Ok(self.client.as_mut().unwrap())
    }
    fn tool(&mut self, name: &str, args: Value, ms: u64) -> R<Value> {
        let r = self.client()?.ask("tools/call", json!({ "name": name, "arguments": args }), ms)?;
        let t = r["content"].as_array().and_then(|l| l.iter().find(|c| c["type"] == "text")).map(|c| text(&c["text"])).unwrap_or_default();
        if truthy(&r["isError"]) { return Err(late(if t.is_empty() { format!("{name} failed") } else { t })); }
        Ok(if t.is_empty() { Value::Null } else { serde_json::from_str(&t).unwrap_or_else(|_| t.into()) })
    }
    fn js(&mut self, code: &str, ms: u64) -> R<Value> { self.tool("browser_js", json!({ "expression": code }), ms) }
    fn cdp(&mut self, method: &str, p: Value, ms: u64) -> R<Value> { self.tool("browser_cdp", json!({ "method": method, "params": p }), ms) }
    fn mouse(&mut self, kind: &str, (x, y): (f64, f64), more: Value) -> R<()> { self.cdp("Input.dispatchMouseEvent", merge(json!({ "type": kind, "x": x, "y": y }), more), 20_000).map(|_| ()) }
    fn try_info(&mut self) -> R<Value> { self.tool("browser_page_info", json!({}), 15_000).map(|v| if truthy(&v) { v } else { json!({}) }) }
    fn info(&mut self) -> Value { self.try_info().unwrap_or_else(|_| json!({})) }
    fn tab_of(&mut self, a: &Value) -> R<Value> {
        let t = control::rpc("browserTarget", merge(json!({ "paneId": a["paneId"] }), some("tabId", &a["tabId"]))).map_err(late)?;
        if truthy(&t["targetId"]) { Ok(t) } else { Err(unsupported("no CDP target for this pane")) }
    }
    fn drive(&mut self, a: &Value, t: Option<Value>) -> R<Value> {
        let t = match t { Some(t) => t, None => self.tab_of(a)? };
        let id = text(&t["targetId"]);
        self.client()?; // a new one has no tab yet
        if self.tab != id { self.tool("browser_switch_tab", json!({ "target": id }), 30_000)?; self.tab = id; }
        Ok(t)
    }
    /// A function of ours in the page, put there the first time a document needs it.
    fn guest(&mut self, (name, src): (&str, &str), p: Value) -> R<Value> { self.js(&format!("(async()=>{{const g=(window.{name}??={});return g(document,{p});}})()", src.trim_end()), 30_000) }
    fn run(&mut self, st: &Step) -> Value { self.guest(ACT, merge(st.params(), json!({ "phase": "run" }))).unwrap_or_else(|e| json!({ "acted": false, "reason": e.message })) }
    fn snapshot(&mut self, t: &Value, raw: &Value) -> R<Value> {
        let mut o = json!({});
        for k in ["outline", "selector", "maxChars", "offset", "full", "noText", "noRects", "shadow", "viewportOnly", "maxLinks", "maxControls"] { if let Some(v) = raw.get(k) { o[k] = v.clone(); } }
        let s = self.guest(SNAP, o)?;
        if !s.is_object() { return Err(late("Browser snapshot returned no result")); }
        if truthy(&s["__tvError"]) { return Err(late(text(&s["__tvError"]))); }
        Ok(merge(merge(meta(t), json!({ "accessible": true })), s))
    }
    fn screenshot(&mut self, a: &Value, t: &Value) -> R<Value> {
        if a.get("grid").is_some() || a.get("maxBytes").is_some() { return Err(unsupported("grid/maxBytes screenshots use the built-in driver")); }
        let png = a["format"] == "png";
        let i = self.try_info()?;
        let (vw, vh) = (f(&i["w"]).unwrap_or(0.0), f(&i["h"]).unwrap_or(0.0));
        if vw == 0.0 || vh == 0.0 { return Err(late("Browser page has no viewport yet")); }
        let dpr = self.js("window.devicePixelRatio||1", 10_000).ok().and_then(|v| f(&v)).filter(|d| *d > 0.0).unwrap_or(1.0);
        let r = &a["rect"];
        let rect = f(&r["width"]).zip(f(&r["height"])).map(|(w, h)| (f(&r["x"]).unwrap_or(0.0).max(0.0), f(&r["y"]).unwrap_or(0.0).max(0.0), w.max(1.0), h.max(1.0)));
        let (x, y, w, h) = rect.unwrap_or((0.0, 0.0, vw, vh));
        let max = f(&a["maxWidth"]).unwrap_or(if rect.is_some() { (w * dpr).min(2560.0) } else { w.min(1440.0) });
        let scale = (max / w).clamp(0.05, 3.0);
        let mut p = json!({ "format": if png { "png" } else { "jpeg" }, "clip": { "x": x, "y": y, "width": w, "height": h, "scale": scale }, "captureBeyondViewport": false });
        if !png { p["quality"] = f(&a["quality"]).filter(|q| *q != 0.0).unwrap_or(65.0).clamp(10.0, 100.0).into(); }
        let mut s = self.cdp("Page.captureScreenshot", p, 45_000)?;
        let data = s["data"].as_str().and_then(unb64).ok_or_else(|| late("Browser screenshot returned no image"))?;
        let (iw, ih) = image::ImageReader::new(std::io::Cursor::new(&data)).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok()).map_or((js_round(w * scale), js_round(h * scale)), |d| (d.0.into(), d.1.into()));
        let (hash, view) = (hash(&data), json!({ "w": vw, "h": vh }));
        let mut extra = json!({});
        if dpr != 1.0 { extra["dpr"] = dpr.into(); }
        let mut more = extra.clone();
        if rect.is_some() { let r = json!({ "x": x, "y": y, "width": w, "height": h }); extra["clipped"] = true.into(); extra["rect"] = r.clone(); more["rect"] = r; }
        let mut m = merge(json!({ "mimeType": if png { "image/png" } else { "image/jpeg" }, "width": iw, "height": ih, "viewport": view, "zoom": 1, "scale": scale }), extra);
        m["hash"] = hash.as_str().into();
        m["coords"] = merge(merge(json!({ "viewport": view, "image": { "w": iw, "h": ih }, "scale": scale, "zoom": 1 }), more), json!({ "hash": hash }));
        let mut o = merge(meta(t), json!({ "url": or(&i["url"], &t["url"]) }));
        let same = a["sinceHash"] == *hash;
        if !same { o["data"] = s["data"].take(); }
        o = merge(o, m);
        if same { o["unchanged"] = true.into(); }
        Ok(crate::page::capture::whole_numbers(o))
    }
    fn feedback(&mut self, t: &Value, mut o: Value, a: &Value) -> Value {
        if let Some(r) = option(&a["read"], json!({ "maxChars": 4000 })) { match self.snapshot(t, &r) { Ok(s) => o["snapshot"] = s, Err(e) => o["snapshotError"] = e.message.into() } }
        if let Some(s) = option(&a["screenshot"], json!({})) { match self.screenshot(&s, t) { Ok(s) => o["screenshot"] = s, Err(e) => o["screenshotError"] = e.message.into() } }
        o
    }
    fn wait_load(&mut self, wait: Option<&Value>, ms: &Value) -> Value {
        if wait.is_none_or(|w| *w == false) { return json!({}); }
        let secs = (f(ms).filter(|m| *m != 0.0).unwrap_or(15000.0) / 1000.0).clamp(1.0, 60.0);
        json!({ "loaded": self.tool("browser_wait_for_load", crate::page::capture::whole_numbers(json!({ "timeout": secs })), ((secs + 15.0) * 1000.0) as u64).is_ok_and(|v| v == true) })
    }
    fn navigate(&mut self, a: &Value) -> R<Value> {
        if truthy(&a["action"]) {
            let t = self.drive(a, None)?;
            match a["action"].as_str().unwrap_or("") {
                "reload" => self.cdp("Page.reload", json!({}), 30_000)?, "stop" => self.cdp("Page.stopLoading", json!({}), 15_000)?,
                "back" => self.js("history.back()", 15_000)?, "forward" => self.js("history.forward()", 15_000)?,
                _ => return Err(late("navigate action must be \"back\", \"forward\", \"reload\", or \"stop\"")),
            };
            let n = self.wait_load(Some(a.get("wait").unwrap_or(&Value::Bool(true))), &a["timeoutMs"]);
            let i = self.info();
            let o = merge(merge(merge(meta(&t), json!({ "action": a["action"], "navigated": true })), n), json!({ "url": or(&i["url"], &t["url"]) }));
            return Ok(self.feedback(&t, o, a));
        }
        if !a["url"].as_str().is_some_and(|u| re!(r"(?i)^https?://").is_match(u)) { return Err(late("Browser url must be an absolute http(s) URL")); }
        if let Some(t) = if a["newTab"] == true { None } else { self.tab_of(a).ok() } {
            let t = self.drive(a, Some(t))?;
            self.tool("browser_goto", json!({ "url": a["url"] }), 45_000)?;
            let n = self.wait_load(a.get("wait"), &a["timeoutMs"]);
            let i = self.info();
            let o = merge(merge(merge(meta(&t), json!({ "navigated": true })), n), json!({ "url": or(&i["url"], &a["url"]) }));
            return Ok(self.feedback(&t, o, a));
        }
        // The app makes the tab, and says what is wrong with the request if anything is; from here on it is the tool's.
        let mut p = a.clone();
        for k in ["read", "screenshot"] { p.as_object_mut().unwrap().shift_remove(k); }
        p["wait"] = false.into();
        let opened = control::rpc("navigate", p).map_err(late)?;
        let t = self.tab_of(&json!({ "paneId": a["paneId"], "tabId": or(&opened["tabId"], &a["tabId"]) }))?;
        let t = self.drive(a, Some(t))?;
        let i = self.info();
        let n = self.wait_load(a.get("wait"), &a["timeoutMs"]);
        let o = merge(merge(merge(merge(meta(&t), some("tabId", &opened["tabId"])), json!({ "navigated": true })), n), json!({ "url": or(&or(&i["url"], &opened["url"]), &a["url"]) }));
        Ok(self.feedback(&t, o, a))
    }

    // ── Actions ──
    fn holding(&mut self, l: &[String], go: impl FnOnce(&mut Self, u8) -> R<()>) -> R<()> {
        let (keys, b): (Vec<&String>, u8) = (l.iter().filter(|m| bit(m).is_none()).collect(), bits(l));
        for k in &keys { let _ = self.cdp("Input.dispatchKeyEvent", key_event(k, "keyDown", b), 15_000); }
        let r = go(self, b);
        for k in &keys { let _ = self.cdp("Input.dispatchKeyEvent", key_event(k, "keyUp", b), 15_000); }
        r
    }
    fn click_at(&mut self, p: (f64, f64)) -> R<()> { let p = (js_round(p.0), js_round(p.1)); for k in ["mousePressed", "mouseReleased"] { self.mouse(k, p, json!({ "button": "left", "clickCount": 1 }))?; } Ok(()) }
    fn let_go(&mut self, st: &mut State) { if let (true, Some(p)) = (st.held, st.at) { let _ = self.mouse("mouseReleased", p, json!({ "button": "left", "clickCount": 1 })); } st.held = false; }
    fn step(&mut self, w: &Step, st: &mut State) -> R<Value> {
        let (s, action) = (&w.s, w.action.as_str());
        let failed = |why: String, url: &Value| { let mut o = json!({ "action": action, "acted": false }); if s["optional"] == true { o["skipped"] = true.into(); } o["reason"] = why.into(); o["url"] = url.clone(); o };
        let until = f(&s["timeoutMs"]).unwrap_or(5000.0).clamp(0.0, 15000.0);
        let end = Instant::now() + Duration::from_millis(until as u64);
        let given = |k: &str| s[k].as_str().filter(|t| !t.trim().is_empty());
        match action {
            "wait" => { let ms = s["ms"].as_i64().unwrap_or(500); nap(ms as f64); return Ok(json!({ "action": action, "acted": true, "waitedMs": ms, "url": st.url })); }
            "back" | "forward" | "reload" => {
                if action == "reload" { self.cdp("Page.reload", json!({}), 30_000)?; } else { self.js(&format!("history.{action}()"), 15_000)?; }
                if s["wait"] != false { let _ = self.tool("browser_wait_for_load", json!({ "timeout": 15 }), 30_000); }
                st.url = or(&self.info()["url"], &st.url);
                return Ok(json!({ "action": action, "acted": true, "url": st.url }));
            }
            "waitFor" if given("until").is_some() => {
                let mut last = String::new();
                loop {
                    match self.js(given("until").unwrap(), 10_000) {
                        Ok(v) if truthy(&v) => { let v = match v.as_str().filter(|t| t.encode_utf16().count() > 2000) { Some(t) => format!("{}…[truncated]", cut(t, 2000)).into(), None => v }; return Ok(json!({ "action": action, "acted": true, "value": v, "url": st.url })); }
                        Ok(_) => {}
                        Err(e) => last = format!(" (last error: {})", e.message),
                    }
                    if Instant::now() >= end { return Ok(failed(format!("Timed out after {until}ms waiting for until{last}"), &st.url)); }
                    nap(30.0);
                }
            }
            "waitFor" if s["urlContains"].as_str().is_some_and(|u| !u.is_empty()) && !w.has => {
                let want = s["urlContains"].as_str().unwrap();
                loop {
                    let i = self.info();
                    if i["url"].as_str().is_some_and(|u| u.contains(want)) { st.url = i["url"].clone(); return Ok(json!({ "action": action, "acted": true, "url": st.url })); }
                    if Instant::now() >= end { return Ok(failed(format!("Timed out after {until}ms waiting for urlContains \"{want}\""), &st.url)); }
                    nap(50.0);
                }
            }
            "waitFor" => {
                let r = self.run(w);
                st.url = or(&r["url"], &st.url);
                if !truthy(&r["acted"]) { return Ok(failed(text(&or(&r["reason"], &"Target not found".into())), &st.url)); }
                let mut o = json!({ "action": action, "acted": true });
                if truthy(&r["gone"]) { o["gone"] = true.into(); }
                return Ok(merge(o, json!({ "url": st.url, "title": or(&r["title"], &Value::Null) })));
            }
            _ => {}
        }
        let kind = action == "type";
        let q = self.guest(ACT, merge(w.params(), json!({ "phase": "prepare", "focusEl": matches!(action, "type" | "paste" | "press" | "keyDown") && w.element, "selectAllOnFocus": kind && w.clear(), "appendCaret": kind && w.has && !w.clear(), "trackSubmit": kind && s["submit"] == true })))?;
        if !truthy(&q["found"]) { return Ok(failed(text(&or(&q["reason"], &"Target not found".into())), &st.url)); }
        st.url = or(&q["url"], &st.url);
        if q["coveredBy"]["tag"] == "iframe" && matches!(action, "click" | "dblclick" | "mouseDown" | "hover" | "drag") {
            let mut o = failed(format!("Nothing was sent: a frame covers the target ({}). Deal with it first: browser_read lists its controls under frames[], with refs like f0c0 to click.", text(&or(&q["coveredBy"]["label"], &"iframe".into()))), &st.url);
            o["coveredBy"] = q["coveredBy"].clone();
            return Ok(o);
        }
        let at = (f(&q["x"]).unwrap_or(0.0), f(&q["y"]).unwrap_or(0.0));
        let button = if truthy(&s["button"]) { text(&s["button"]).to_lowercase() } else { "left".into() };
        let about = if truthy(&q["tag"]) || truthy(&q["label"]) { json!({ "target": { "tag": or(&q["tag"], &Value::Null), "label": or(&q["label"], &Value::Null) } }) } else { json!({}) };
        let done = |st: &State, more: Value| merge(merge(merge(json!({ "action": action, "acted": true }), more), about.clone()), json!({ "url": st.url }));
        let mods = names(&s["modifiers"]);
        let n = |k: &str| f(&s[k]);
        match action {
            "inspect" => {
                let mut o = json!({ "action": action, "acted": false, "inspected": true });
                let copy = |o: &mut Value, from: &Value| { if truthy(&from["viewport"]) { o["viewport"] = from["viewport"].clone(); } if from["revision"].is_i64() { o["revision"] = from["revision"].clone(); } };
                if w.has && pointed(&w.target) && !w.element {
                    let h = self.guest(ACT, json!({ "phase": "hitTest", "points": [{ "x": w.target["x"], "y": w.target["y"] }] })).unwrap_or_default();
                    let hit = &h["hits"][0];
                    o = merge(o, json!({ "found": truthy(hit), "x": w.target["x"], "y": w.target["y"] }));
                    if truthy(hit) { o["hit"] = hit.clone(); } else { o["reason"] = "No element at the target point".into(); }
                    copy(&mut o, &h);
                    return Ok(merge(o, json!({ "url": st.url })));
                }
                o = merge(o, json!({ "found": true, "x": q["x"], "y": q["y"] }));
                if truthy(&q["rect"]) { o["rect"] = q["rect"].clone(); }
                if truthy(&q["tag"]) { o["hit"] = json!({ "tag": q["tag"], "label": or(&q["label"], &Value::Null) }); }
                if truthy(&q["outOfViewport"]) { o["outOfViewport"] = true.into(); }
                copy(&mut o, &q);
                Ok(merge(o, json!({ "url": st.url, "title": or(&q["title"], &Value::Null) })))
            }
            "click" | "dblclick" => {
                let clicks = if truthy(&s["clickCount"]) { s["clickCount"].clone() } else { (1 + i32::from(action == "dblclick")).into() };
                let hold = n("holdMs").unwrap_or(0.0);
                self.holding(&mods, |b, m| {
                    if mods.is_empty() && hold == 0.0 { return b.tool("browser_click", json!({ "x": js_round(at.0) as i64, "y": js_round(at.1) as i64, "button": button, "clicks": clicks }), 20_000).map(|_| ()); }
                    let more = json!({ "button": button, "clickCount": clicks, "modifiers": m });
                    b.mouse("mousePressed", at, more.clone())?;
                    nap(hold);
                    b.mouse("mouseReleased", at, more)
                })?;
                st.at = Some(at);
                let i = self.info();
                st.url = or(&i["url"], &st.url);
                Ok(merge(done(st, json!({})), json!({ "title": or(&i["title"], &Value::Null) })))
            }
            "hover" | "move" => {
                let k = n("segments").filter(|n| *n != 0.0).unwrap_or(1.0).clamp(1.0, 200.0) as u32;
                let from = st.at.filter(|_| k > 1).unwrap_or(at);
                self.holding(&mods, |b, m| (1..=k).try_for_each(|i| { let t = f64::from(i) / f64::from(k); b.mouse("mouseMoved", (from.0 + (at.0 - from.0) * t, from.1 + (at.1 - from.1) * t), json!({ "modifiers": m })) }))?;
                st.at = Some(at);
                Ok(done(st, json!({})))
            }
            "mouseDown" | "mouseUp" => {
                let p = if w.has { at } else { st.at.unwrap_or(at) };
                self.mouse(if action == "mouseDown" { "mousePressed" } else { "mouseReleased" }, p, json!({ "button": button, "clickCount": if truthy(&s["clickCount"]) { s["clickCount"].clone() } else { 1.into() }, "modifiers": bits(&mods) }))?;
                (st.held, st.at) = (action == "mouseDown", Some(p));
                Ok(done(st, json!({})))
            }
            "drag" => {
                let xy = |p: &Value| Some((f(&p["x"])?, f(&p["y"])?));
                let l: Vec<(f64, f64)> = match q["points"].as_array().filter(|l| l.len() >= 2) { Some(l) => l.iter().filter_map(xy).collect(), None => [Some(at), xy(&q["to"])].into_iter().flatten().collect() };
                if l.len() < 2 { return Ok(failed("drag needs a \"to\" target or \"points\" array".into(), &st.url)); }
                let mut path = vec![];
                for p in l.windows(2) { let (dx, dy) = (p[1].0 - p[0].0, p[1].1 - p[0].1); let k = (dx.hypot(dy) / 24.0).ceil().clamp(1.0, 200.0) as u32; path.extend((1..=k).map(|i| { let t = f64::from(i) / f64::from(k); (p[0].0 + dx * t, p[0].1 + dy * t) })); }
                let budget = n("durationMs").unwrap_or(0.0);
                let pace = if budget > 0.0 { (budget / path.len() as f64).clamp(0.0, 50.0) } else { 4.0 };
                let last = *path.last().unwrap();
                self.holding(&mods, |b, m| {
                    b.mouse("mousePressed", l[0], json!({ "button": button, "clickCount": 1, "modifiers": m }))?;
                    for p in &path { b.mouse("mouseMoved", *p, json!({ "button": button, "modifiers": m }))?; nap(pace); }
                    b.mouse("mouseReleased", last, json!({ "button": button, "clickCount": 1, "modifiers": m }))
                })?;
                st.at = Some(last);
                let i = self.info();
                st.url = or(&i["url"], &st.url);
                Ok(merge(done(st, json!({})), json!({ "title": or(&i["title"], &Value::Null) })))
            }
            "type" | "paste" => {
                if truthy(&q["isPassword"]) || (!w.has && truthy(&q["activeIsPassword"])) { return Ok(failed(format!("Refusing to {action} into a password field; the user enters credentials themselves"), &st.url)); }
                if kind && !truthy(&q["editable"]) && q["tag"] != "iframe" { return Ok(failed(if w.has { format!("Target <{}> is not a text field", text(&or(&q["tag"], &"element".into()))) } else { "No focused text field; pass a target or click an input first".into() }, &st.url)); }
                if kind && truthy(&q["specialValue"]) {
                    let r = self.run(w);
                    if !truthy(&r["acted"]) { return Ok(failed(text(&or(&r["reason"], &"Type failed on a specialized input".into())), &st.url)); }
                    st.url = or(&r["url"], &st.url);
                    return Ok(done(st, r.get("valueLength").map_or(json!({}), |v| json!({ "valueLength": v }))));
                }
                if w.has && !w.element { self.click_at(at)?; }
                let t = text(&s["text"]);
                if kind && n("delayMs").is_some_and(|d| d > 0.0) { for c in t.chars() { self.tool("browser_press", json!({ "key": c.to_string(), "modifiers": 0 }), 15_000)?; } }
                else { self.tool("browser_type", json!({ "text": t }), 30_000)?; }
                let mut len: Value = (t.encode_utf16().count() as i64 + if w.clear() { 0 } else { q["prevValueLength"].as_i64().unwrap_or(0) }).into();
                if kind && s["submit"] == true {
                    let r = self.guest(ACT, merge(json!({ "action": "type", "phase": "afterType", "submit": true }), if w.has { json!({ "target": w.target }) } else { json!({}) })).unwrap_or_default();
                    if has(&r["valueLength"]) { len = r["valueLength"].clone(); }
                    st.url = or(&r["url"], &st.url);
                    self.tool("browser_press", json!({ "key": "Enter", "modifiers": 0 }), 15_000)?;
                }
                st.at = Some(at);
                Ok(done(st, json!({ "valueLength": len })))
            }
            "press" | "keyDown" | "keyUp" => {
                if w.has && !w.element && action == "press" { self.click_at(at)?; }
                let (m, k) = chord(&text(&s["key"]));
                let [k] = &k[..] else { return Err(unsupported(format!("press \"{}\" (multiple held keys) uses the built-in driver", text(&s["key"])))) };
                let (k, m) = (key_name(k), bits(&m));
                if action == "press" { for _ in 0..n("repeat").filter(|n| *n != 0.0).unwrap_or(1.0).clamp(1.0, 50.0) as u32 { self.tool("browser_press", json!({ "key": k, "modifiers": m }), 15_000)?; } }
                else { self.cdp("Input.dispatchKeyEvent", key_event(&k, action, m), 15_000)?; }
                st.at = Some(at);
                Ok(done(st, json!({})))
            }
            "scroll" | "wheel" => {
                let (mut dx, mut dy, wheel) = (n("dx").unwrap_or(0.0), n("dy").unwrap_or(0.0), action == "wheel");
                if wheel && dx == 0.0 && dy != 0.0 && mods.iter().any(|m| m.trim().eq_ignore_ascii_case("shift")) { (dx, dy) = (dy, 0.0); }
                if dx == 0.0 && dy == 0.0 { dy = -300.0; }
                for _ in 0..if wheel { n("ticks").or(n("steps")).unwrap_or(1.0).clamp(1.0, 40.0) as u32 } else { 1 } { self.tool("browser_scroll", crate::page::capture::whole_numbers(json!({ "x": js_round(at.0), "y": js_round(at.1), "dy": dy, "dx": dx })), 15_000)?; }
                st.at = Some(at);
                Ok(done(st, json!({})))
            }
            "select" | "check" => {
                let r = self.run(w);
                st.url = or(&r["url"], &st.url);
                Ok(if truthy(&r["acted"]) { done(st, json!({})) } else { failed(text(&or(&r["reason"], &format!("{action} failed").into())), &st.url) })
            }
            "release" => { self.let_go(st); Ok(json!({ "action": action, "acted": true, "url": st.url })) }
            _ => Err(unsupported(format!("browser_act action \"{action}\" uses the built-in driver"))),
        }
    }
    fn act(&mut self, a: &Value, t: &Value) -> R<Value> {
        let many = a["steps"].as_array().or(a["actions"].as_array());
        let steps: Vec<Step> = many.map_or_else(|| vec![step(a)], |l| l.iter().map(step).collect());
        const CAN: [&str; 23] = ["click", "dblclick", "type", "paste", "select", "check", "scroll", "wheel", "hover", "move", "mouseDown", "mouseUp", "press", "keyDown", "keyUp", "back", "forward", "reload", "wait", "waitFor", "drag", "release", "inspect"];
        if let Some(s) = steps.iter().find(|s| !CAN.contains(&&*s.action)) { return Err(unsupported(format!("browser_act action \"{}\" uses the built-in driver", s.action))); }
        if steps.is_empty() || steps.len() > 100 { return Err(late("steps must be an array of 1–100 action objects")); }
        let mut st = State { url: or(&t["url"], &Value::Null), at: None, held: false };
        let mine = json!({ "driver": NAME });
        if let (Some(base), true) = (a.get("baseRevision"), steps.iter().any(|s| s.action != "wait")) {
            let h = self.guest(ACT, json!({ "phase": "hitTest", "points": [] })).unwrap_or_default();
            let now = &h["revision"];
            if now.is_i64() && now != base {
                let why = format!("Stale scene: baseRevision {base} != current revision {now}; re-observe with browser_read and retry with its revision");
                let o = if many.is_some() { json!({ "paneId": t["paneId"], "ok": false, "count": 0, "total": steps.len(), "failedIndex": 0, "reason": why, "revision": now }) } else { json!({ "paneId": t["paneId"], "action": steps[0].action, "acted": false, "staleScene": true, "revision": now, "baseRevision": base, "reason": why }) };
                return Ok(merge(merge(merge(o, via(t)), if many.is_some() { json!({ "url": st.url, "results": [] }) } else { json!({ "url": st.url }) }), mine));
            }
        }
        let start = Instant::now();
        let (mut out, mut failed) = (vec![], None);
        for (i, s) in steps.iter().enumerate() {
            let watch = s.s["probe"].as_str().filter(|p| !p.trim().is_empty());
            let look = |b: &mut Self| watch.map(|p| match b.js(p, 15_000) { Ok(v) => (true, v), Err(e) => (false, e.message.into()) });
            let before = look(self);
            let r = match self.step(s, &mut st) { Ok(r) => r, Err(e) if e.unsupported && out.is_empty() => return Err(e), Err(e) => json!({ "action": s.action, "acted": false, "reason": e.message, "url": st.url }) };
            let mut r = merge(merge(json!({ "paneId": t["paneId"] }), via(t)), r);
            if let Some(before) = before {
                let after = look(self).unwrap();
                let changed = before != after;
                r["probe"] = json!({ "before": before.1, "after": after.1, "changed": changed });
                if !changed && truthy(&r["acted"]) && !truthy(&s.s["optional"]) { r["acted"] = false.into(); r["noEffect"] = true.into(); r["reason"] = "Probe unchanged: the step had no effect".into(); }
            }
            if let (Some(c), true) = (option(&s.s["checkpoint"], json!({ "read": true })), r["acted"] != false) {
                let mut o = json!({});
                if c.get("read").is_some_and(|r| *r != false) { match self.snapshot(t, &option(&c["read"], json!({ "maxChars": 4000 })).unwrap_or_default()) { Ok(s) => o["snapshot"] = s, Err(e) => o["readError"] = e.message.into() } }
                if let Some(p) = option(&c["screenshot"], json!({})) { match self.screenshot(&p, t) { Ok(s) => o["screenshot"] = s, Err(e) => o["screenshotError"] = e.message.into() } }
                if truthy(&c["probe"]) { match self.js(&text(&c["probe"]), 15_000) { Ok(v) => o["probe"] = v, Err(e) => o["probeError"] = e.message.into() } }
                r["checkpoint"] = o;
            }
            let bad = !truthy(&r["acted"]) && !truthy(&r["skipped"]) && !truthy(&r["inspected"]);
            out.push(r);
            if bad { failed = Some(i); break; }
            if i + 1 < steps.len() { nap(f(&a["paceMs"]).unwrap_or(0.0)); }
        }
        if a["finish"] == true { self.let_go(&mut st); }
        let more = if failed.is_none() || truthy(&a["readOnError"]) { self.feedback(t, json!({}), a) } else { json!({}) };
        let mut end = merge(more, json!({ "driver": NAME, "timings": { "executionMs": start.elapsed().as_millis() as u64 } }));
        if truthy(&a["finish"]) && truthy(&a["summary"]) { end["summary"] = a["summary"].clone(); }
        if many.is_none() { return Ok(merge(out.remove(0), end)); }
        let mut o = json!({ "paneId": t["paneId"], "ok": failed.is_none(), "count": out.len(), "total": steps.len() });
        if let Some(i) = failed { o["failedIndex"] = i.into(); o["reason"] = or(&out[i]["reason"], &"Step failed".into()); }
        Ok(merge(merge(merge(o, via(t)), json!({ "url": st.url, "results": out })), end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys() {
        let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(chord("Ctrl+Shift+z"), (v(&["Ctrl", "Shift"]), v(&["z"])));
        assert_eq!(chord("w+d"), (v(&[]), v(&["w", "d"])));
        assert_eq!(chord("Ctrl++"), (v(&["Ctrl"]), v(&["+"])));
        assert_eq!((key_name("return"), key_name("Space"), bits(&v(&["ctrl", "shift"]))), ("Enter".into(), " ".into(), 10));
        assert_eq!(key_event("a", "keyDown", 0)["code"], "KeyA");
        assert_eq!(key_event("f12", "keyUp", 0)["windowsVirtualKeyCode"], 123);
        assert_eq!(hash(b""), "811c9dc501000193");
    }
}
