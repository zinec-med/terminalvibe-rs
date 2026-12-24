//! The pages of the browser tabs, as agents use them: trusted input, scripts, pictures, frames of other sites, logs. All of
//! it goes through the DevTools protocol of each page; `Wire` is how the window carries that.
pub mod capture;
pub mod input;
pub mod keys;
pub mod logs;
pub mod run;
pub mod stroke;
use crate::host;
use crate::transcript::{text, truthy};
use crate::util::*;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// What runs in a page to act on it, and to read it.
pub const ACT: &str = include_str!("../../data/page/act.js");
pub const SNAPSHOT: &str = include_str!("../../data/page/snapshot.js");
pub trait Wire: Send + Sync + 'static {
    /// One command to a page, or to a frame of it that has a session of its own.
    fn send(&self, id: i32, session: Option<&str>, method: &str, params: Value) -> Receiver<Res<Value>>;
    fn set_zoom(&self, id: i32, level: f64);
}
static WIRE: OnceLock<Box<dyn Wire>> = OnceLock::new();
pub fn set_wire(w: impl Wire) { let _ = WIRE.set(Box::new(w)); }

pub struct Page {
    pub id: i32,
    line: Mutex<(u64, u64)>, turn: Condvar, // tickets: input goes in the order it was asked for
    hands: Mutex<input::Hands>,
    logs: Mutex<logs::Logs>,
    /// Frames of other sites run in processes of their own: session → frame.
    frames: Mutex<HashMap<String, String>>, watched: AtomicBool,
    main: Mutex<Option<String>>, url: Mutex<String>, zoom: Mutex<f64>,
    pages: AtomicU64, gone: AtomicBool,
    aborted: AtomicU64, active: AtomicU64, quiet_until: AtomicU64,
    locked: AtomicBool, playing: AtomicBool, focus: Mutex<bool>,
    /// Keys sent to the page that the window has yet to see: kind and Windows code.
    own_keys: Mutex<Vec<(bool, i32, Instant)>>,
}
static PAGES: LazyLock<Mutex<HashMap<i32, Arc<Page>>>> = LazyLock::new(Default::default);
pub fn page(id: i32) -> Option<Arc<Page>> { PAGES.lock().unwrap().get(&id).cloned() }

// ── What the window tells ──
pub fn opened(id: i32, url: &str) {
    let p = Page { id, line: Default::default(), turn: Default::default(), hands: Default::default(), logs: Default::default(), frames: Default::default(), watched: Default::default(), main: Default::default(), url: Mutex::new(url.into()), zoom: Mutex::new(0.0), pages: Default::default(), gone: Default::default(), aborted: Default::default(), active: Default::default(), quiet_until: Default::default(), locked: Default::default(), playing: Default::default(), focus: Default::default(), own_keys: Default::default() };
    PAGES.lock().unwrap().insert(id, Arc::new(p));
}
pub fn closed(id: i32) { if let Some(p) = PAGES.lock().unwrap().remove(&id) { p.gone.store(true, SeqCst); } }
pub fn at_url(id: i32, url: &str) { if let Some(p) = page(id) { *p.url.lock().unwrap() = url.into(); } }
pub fn navigated(id: i32, url: &str) { if let Some(p) = page(id) { *p.url.lock().unwrap() = url.into(); p.pages.fetch_add(1, SeqCst); } }
pub fn zoomed(id: i32, level: f64) { if let Some(p) = page(id) { *p.zoom.lock().unwrap() = level; } }
/// An event of the DevTools protocol. `session`: the frame's own, if it isn't the page's.
pub fn event(id: i32, session: Option<&str>, method: &str, v: &Value) {
    let Some(p) = page(id) else { return };
    match method {
        "Target.attachedToTarget" if v["targetInfo"]["type"] == "iframe" => {
            let s = text(&v["sessionId"]);
            for (m, a) in [("Target.setAutoAttach", attach()), ("Network.enable", json!({}))] { p.send(Some(&s), m, a); }
            p.frames.lock().unwrap().insert(s, text(&v["targetInfo"]["targetId"]));
        }
        "Target.detachedFromTarget" => { p.frames.lock().unwrap().remove(v["sessionId"].as_str().unwrap_or("")); }
        // A new document starts a new log.
        "Page.frameNavigated" if session.is_none() && v["frame"]["parentId"].is_null() => *p.main.lock().unwrap() = v["frame"]["id"].as_str().map(Into::into),
        "Page.frameStartedNavigating" if session.is_none() && v["navigationType"] != "sameDocument" && v["frameId"].as_str() == p.main.lock().unwrap().as_deref() => p.logs.lock().unwrap().restart(),
        m => if let Some(m) = m.strip_prefix("Network.") { logs::network(&p, m, v); },
    }
}
/// Which events `event` wants to hear of.
pub fn wants(m: &str) -> bool { matches!(m, "Target.attachedToTarget" | "Target.detachedFromTarget" | "Page.frameNavigated" | "Page.frameStartedNavigating" | "Network.requestWillBeSent" | "Network.responseReceived" | "Network.loadingFinished" | "Network.loadingFailed" | "Network.webSocketCreated") }
fn attach() -> Value { json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true, "filter": [{ "type": "iframe" }] }) }
/// Is an agent at work on the page, or was a moment ago? Its clicks open no menu and no window.
pub fn agent_active(id: i32) -> bool { page(id).is_some_and(|p| p.active.load(SeqCst) > 0 || p.quiet_until.load(SeqCst) > now_ms()) }
/// The page belongs to an agent now: what the user types must not end up in it.
pub fn agent_locked(id: i32) -> bool { page(id).is_some_and(|p| p.locked.load(SeqCst)) }
/// Did an agent send the key that the window sees, not the user?
pub fn own_key(id: i32, down: bool, code: i32) -> bool {
    let Some(p) = page(id) else { return false };
    let mut l = p.own_keys.lock().unwrap();
    l.retain(|k| k.2.elapsed() < Duration::from_secs(2));
    l.iter().position(|k| k.0 == down && k.1 == code).map(|i| l.remove(i)).is_some()
}

// ── A frame of a page, as something to run scripts in ──
#[derive(Clone, Default, Debug)]
pub struct Frame { session: Option<String>, world: Option<i64> }
impl Page {
    pub fn gone(&self) -> bool { self.gone.load(SeqCst) }
    fn send(&self, session: Option<&str>, method: &str, params: Value) -> Receiver<Res<Value>> {
        match WIRE.get().filter(|_| !self.gone()) { Some(w) => w.send(self.id, session, method, params), None => { let (tx, rx) = std::sync::mpsc::channel(); let _ = tx.send(Err("Browser page is not ready".into())); rx } }
    }
    fn ask(&self, session: Option<&str>, method: &str, params: Value, ms: u64) -> Res<Value> { got(self.send(session, method, params).recv_timeout(Duration::from_millis(ms)), ms) }
    fn start(&self, f: &Frame, code: &str, by_value: bool) -> Receiver<Res<Value>> {
        let mut p = json!({ "expression": code, "awaitPromise": true, "returnByValue": by_value, "userGesture": true });
        if let Some(w) = f.world { p["contextId"] = w.into(); }
        self.send(f.session.as_deref(), "Runtime.evaluate", p)
    }
    /// The value of a script in a frame.
    fn eval_in(&self, f: &Frame, code: &str, ms: u64) -> Res<Value> { value(got(self.start(f, code, true).recv_timeout(Duration::from_millis(ms)), ms)?) }
    fn eval(&self, code: &str, ms: u64) -> Res<Value> { self.eval_in(&Frame::default(), code, ms) }
    fn zoom_factor(&self) -> f64 { 1.2f64.powf(*self.zoom.lock().unwrap()) }
    /// The page without query and hash: apps rewrite those while you draw or type, the layout stays.
    fn place(&self) -> String { self.url.lock().unwrap().split(['?', '#']).next().unwrap_or("").into() }
    /// Hear of the frames with a process of their own, now and from here on.
    fn watch_frames(&self) { if !self.watched.swap(true, SeqCst) { let _ = self.ask(None, "Target.setAutoAttach", attach(), 2000); } }
    fn has_foreign(&self) -> bool { self.watch_frames(); !self.frames.lock().unwrap().is_empty() }
    /// The frame in the iframe element that `code` gives.
    fn child(&self, f: &Frame, code: &str) -> Option<Frame> {
        let r = self.start(f, code, false).recv_timeout(Duration::from_millis(300)).ok()?.ok()?;
        let o = r["result"]["objectId"].as_str()?;
        let id = text(&self.ask(f.session.as_deref(), "DOM.describeNode", json!({ "objectId": o }), 1000).ok()?["node"]["frameId"]);
        if let Some(s) = self.frames.lock().unwrap().iter().find(|x| *x.1 == id).map(|x| x.0.clone()) { return Some(Frame { session: Some(s), world: None }); }
        let w = self.ask(f.session.as_deref(), "Page.createIsolatedWorld", json!({ "frameId": id, "worldName": "terminalvibe" }), 1000).ok()?["executionContextId"].as_i64()?;
        Some(Frame { session: f.session.clone(), world: Some(w) })
    }
    /// The keyboard stays with the user while an agent works, so the page really has no focus: its menus would close and
    /// its fields blur after every click. This lets it believe that it has.
    fn keep_focus(&self) {
        let on = self.locked.load(SeqCst) || self.playing.load(SeqCst);
        let mut f = self.focus.lock().unwrap();
        if std::mem::replace(&mut *f, on) != on { self.send(None, "Emulation.setFocusEmulationEnabled", json!({ "enabled": on })); }
    }
    /// Page code that loops without ever awaiting freezes the page for good. Ends it and says so; a page that still
    /// answers within `ms` is left alone.
    fn unfreeze(&self, ms: u64) -> bool {
        if self.gone() || self.start(&Frame::default(), "0", true).recv_timeout(Duration::from_millis(ms)).is_ok() || self.gone() { return false; }
        self.send(None, "Runtime.terminateExecution", json!({})).recv_timeout(Duration::from_secs(2)).is_ok()
    }
}
fn got(r: Result<Res<Value>, RecvTimeoutError>, ms: u64) -> Res<Value> { r.unwrap_or_else(|e| Err(if e == RecvTimeoutError::Timeout { format!("The page did not answer within {ms}ms") } else { "Browser page was closed".into() })) }
/// What a script gave, or its error.
pub fn value(mut v: Value) -> Res<Value> {
    let e = &v["exceptionDetails"];
    if e.is_object() { return Err([&e["exception"]["description"], &e["exception"]["value"], &e["text"]].into_iter().find(|x| truthy(x)).map_or("Script failed to execute".into(), text)); }
    Ok(v["result"]["value"].take())
}

/// Consent banners, card forms, embedded logins: frames of other sites, which the page's own snapshot can't see. Each is
/// read where it runs, with its places moved into the page's.
fn frames(p: &Page, outline: bool) -> Value {
    const BOXES: &str = "(() => { const found = [], walk = root => { for (const el of root.querySelectorAll('*')) { if (el.tagName === 'IFRAME') found.push(el); if (el.shadowRoot) walk(el.shadowRoot); } }; walk(document);
      return found.map(el => { const r = el.getBoundingClientRect(), x = r.left + el.clientLeft, y = r.top + el.clientTop; let own = false; try { own = !!el.contentDocument; } catch {}
        const seen = r.width >= 20 && r.height >= 20 && r.right > 0 && r.bottom > 0 && x < innerWidth && y < innerHeight && (!el.checkVisibility || el.checkVisibility({ opacityProperty: true, visibilityProperty: true }));
        return { x, y, w: el.clientWidth, h: el.clientHeight, own, seen }; }); })()";
    const NTH: &str = "(n => { const found = [], walk = root => { for (const el of root.querySelectorAll('*')) { if (el.tagName === 'IFRAME') found.push(el); if (el.shadowRoot) walk(el.shadowRoot); } }; walk(document); return found[n]; })";
    let mut o = json!({ "maxChars": if outline { 2500 } else { 800 }, "maxLinks": 10, "maxControls": 30, "viewportOnly": true });
    if outline { o["outline"] = true.into(); }
    let read = format!("({})(document,{o})", SNAPSHOT.trim_end());
    fn visit(p: &Page, f: &Frame, d: (f64, f64), depth: u8, read: &str, out: &mut Vec<Value>) {
        let boxes = p.eval_in(f, BOXES, 1500).unwrap_or_default();
        for (i, b) in boxes.as_array().into_iter().flatten().enumerate() {
            if b["seen"] != true || out.len() >= 8 { continue; }
            let Some(child) = p.child(f, &format!("{NTH}({i})")) else { continue };
            let n = |k: &str| b[k].as_f64().unwrap_or(0.0);
            let (x, y) = (d.0 + n("x"), d.1 + n("y"));
            let mut s = p.eval_in(&child, read, 1500).unwrap_or_default();
            let any = |k: &str| s[k].as_array().is_some_and(|l| !l.is_empty());
            if truthy(&s["text"]) || any("controls") || any("links") {
                for l in ["controls", "links"] { for c in s[l].as_array_mut().into_iter().flatten() { if let Some(r) = c["rect"].as_array_mut() { for (i, d) in [x, y].into_iter().enumerate() { r[i] = (js_round(r[i].as_f64().unwrap_or(0.0) + d) as i64).into(); } } } }
                let mut o = json!({ "url": s["url"], "rect": [js_round(x) as i64, js_round(y) as i64, b["w"], b["h"]], "text": s["text"] });
                if truthy(&s["outline"]) { o["outline"] = s["outline"].take(); }
                (o["controls"], o["links"]) = (s["controls"].take(), s["links"].take());
                out.push(o);
            }
            if depth < 3 { visit(p, &child, (x, y), depth + 1, read, out); }
        }
    }
    let mut out = vec![];
    p.watch_frames();
    visit(p, &Frame::default(), (0.0, 0.0), 0, &read, &mut out);
    out.into()
}
pub fn js_round(n: f64) -> f64 { (n + 0.5).floor() }

// ── The UI's calls ──
pub fn handles(ch: &str) -> bool { matches!(ch, "browser:input" | "browser:input-abort" | "browser:agent-lock" | "browser:run" | "browser:capture" | "browser:frames" | "browser:logs" | "browser:net-idle" | "browser:targetId") }
/// Call this on one thread: input is lined up in this order. The answer comes on another.
pub fn call(ch: &str, a: Vec<Value>, done: impl FnOnce(Res<Value>) + Send + 'static) {
    let Some(p) = a.first().and_then(|t| t["webContentsId"].as_i64()).and_then(|id| page(id as i32)) else { return done(Err("Browser page is not ready".into())) };
    match ch {
        "browser:logs" => return done(Ok(p.logs.lock().unwrap().read())),
        "browser:agent-lock" => { p.locked.store(a.get(1) == Some(&Value::Bool(true)), SeqCst); p.keep_focus(); return done(Ok(Value::Null)); }
        _ => {}
    }
    let ticket = (ch == "browser:input").then(|| p.ticket());
    let ch = ch.to_owned();
    std::thread::spawn(move || {
        let none = Value::Null;
        let o = a.get(1).unwrap_or(&none);
        done(match &*ch {
            "browser:input" => { let c = Cursor::new(&a[0]); let r = p.input(ticket.unwrap(), o, &c); c.flush(); r }
            "browser:input-abort" => { p.abort(); Ok(json!({ "aborted": true })) }
            "browser:run" => run::call(&p, o, Cursor::new(&a[0])),
            "browser:capture" => capture::shared(&p, o),
            "browser:frames" => Ok(frames(&p, *o == true)),
            "browser:net-idle" => Ok(logs::net_idle(&p, o)),
            _ => p.ask(None, "Target.getTargetInfo", json!({}), 5000).map(|v| json!({ "targetId": v["targetInfo"]["targetId"], "webContentsId": p.id })),
        });
    });
}

/// Tells the UI where the agent's cursor is. Strokes at once; of anything faster than 12 ms only the last counts.
#[derive(Clone)]
pub struct Cursor { target: Value, last: Arc<Mutex<(Option<Value>, Option<Instant>)>> }
impl Cursor {
    pub fn new(t: &Value) -> Cursor { Cursor { target: json!({ "webContentsId": t["webContentsId"] }), last: Default::default() } }
    fn tell(&self, l: &mut (Option<Value>, Option<Instant>), e: Value) { *l = (None, Some(Instant::now())); host::emit("browser:cursor-event", &e); }
    pub fn emit(&self, e: Value) {
        let mut o = json!({ "target": self.target });
        for (k, v) in e.as_object().into_iter().flatten() { if !v.is_null() { o[k] = v.clone(); } }
        let k = text(&o["kind"]);
        let urgent = k.starts_with("drag") || k.starts_with("move") && k != "move" || k.starts_with("mouse") || k == "release";
        let mut l = self.last.lock().unwrap();
        if urgent || l.1.is_none_or(|t| t.elapsed() >= Duration::from_millis(12)) { return self.tell(&mut l, o); }
        if l.0.replace(o).is_none() { let c = self.clone(); std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(12)); c.flush(); }); }
    }
    pub fn flush(&self) { let mut l = self.last.lock().unwrap(); if let Some(e) = l.0.take() { self.tell(&mut l, e); } }
}
