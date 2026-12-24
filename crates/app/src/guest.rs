//! Browser tabs: each is a native page under the UI, driven by the UI's <webview> element (ui/webview.js).
use crate::page;
use crate::util::*;
use crate::window::{self, popup, Item, ALT, CTRL, META, SHIFT};
use cef::{rc::*, *};
use serde_json::{json, Map, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use tv_core::{files, page as agent, util::Res};

pub type Answer = Box<dyn FnOnce(Res<Value>)>;
struct Guest { view: BrowserView, holder: Panel, shown: bool, started: bool, ready: bool, rect: (i32, i32, i32, i32), in_page: Option<String>, zoom: f64, _events: Option<Registration>, at: (i32, i32) }
/// This app's messages to a page are numbered from here, a developer tools page's from 1: both share one connection.
const FIRST: i32 = 1 << 30;
thread_local! {
    static GUESTS: RefCell<HashMap<i32, Guest>> = RefCell::default();
    static TOOLS: RefCell<HashMap<i32, Tools>> = RefCell::default();
    static ASKED: RefCell<HashMap<i32, Answer>> = RefCell::default();
    static NEXT: Cell<i32> = const { Cell::new(FIRST) };
    static KEYS: RefCell<Value> = const { RefCell::new(Value::Null) }; // the app's shortcuts, which work in a page too
}
fn with<R>(id: i32, f: impl FnOnce(&mut Guest) -> R) -> Option<R> { GUESTS.with(|g| g.borrow_mut().get_mut(&id).map(f)) }
pub fn browser(id: i32) -> Option<Browser> { with(id, |g| g.view.clone())?.browser() }
fn host(id: i32) -> Option<BrowserHost> { browser(id)?.host() }
fn tell(id: i32, mut v: Value) { v["id"] = id.into(); page::emit("tv:guest", &v.to_string()); }

pub fn destroy_all() {
    for id in TOOLS.with(|t| t.borrow().keys().copied().collect::<Vec<_>>()) { close_tools(id); }
    for (id, g) in GUESTS.with(|g| std::mem::take(&mut *g.borrow_mut())) { remove(id, g); }
}
fn remove(id: i32, g: Guest) {
    agent::closed(id);
    SOUND.with(|s| s.borrow_mut().remove(&id));
    if let Some(p) = window::with(|u| u.panel.clone()) { p.remove_child_view(Some(&mut View::from(&g.holder))); }
    if let Some(h) = g.view.browser().and_then(|b| b.host()) { h.close_browser(1); }
}
fn create(id: i32, url: &str) {
    let Some(panel) = window::with(|u| u.panel.clone()) else { return };
    let set = BrowserSettings { background_color: 0xffff_ffff, ..Default::default() };
    let Some(view) = browser_view_create(Some(&mut GuestClient::new(id)), Some(&s(url)), Some(&set), None, None, Some(&mut GuestView::new(id))) else { return };
    // Chromium's panels stretch what is in them. A panel per page, with a margin on each side, puts it where it belongs.
    let Some(holder) = panel_create(None) else { return };
    agent::opened(id, url);
    let mut v = View::from(&holder);
    holder.add_child_view(Some(&mut View::from(&view)));
    if GUESTS.with(|g| g.borrow().is_empty()) { later(0, keep_clear); }
    GUESTS.with(|g| g.borrow_mut().insert(id, Guest { view: view.clone(), holder, rect: (-1, 0, 0, 0), shown: false, started: false, ready: false, in_page: None, zoom: 0.0, _events: None, at: (0, 0) }));
    panel.add_child_view(Some(&mut v));
    // Chromium can lose the picture of a page that is hidden while its first load starts: until then one that is not
    // to be seen waits outside the window.
    arrange(id);
}

fn show(id: i32) { if let Some((v, on)) = with(id, |g| (View::from(&g.holder), g.shown || !g.started)) { v.set_visible(on.into()); } }
fn arrange(id: i32) {
    let (Some((holder, view, (x, y, w, h))), Some(all)) = (with(id, |g| (g.holder.clone(), g.view.clone(), g.rect)), window::with(|u| u.window.bounds())) else { return };
    let (x, w, h) = if x < 0 && w == 0 { (all.width, 800, 600) } else { (x, w, h) };
    let inside_border_insets = Insets { top: y, left: x, bottom: (all.height - y - h).max(0), right: all.width - x - w };
    let l = holder.set_to_box_layout(Some(&BoxLayoutSettings { inside_border_insets, main_axis_alignment: AxisAlignment::STRETCH, cross_axis_alignment: AxisAlignment::STRETCH, default_flex: 1, ..Default::default() }));
    if let Some(l) = l { l.set_flex_for_view(Some(&mut View::from(&view)), 1); }
    holder.layout();
}
/// The window has another size: the margins that place the pages are measured from its edges.
pub fn rearrange() { for id in GUESTS.with(|g| g.borrow().iter().filter(|g| g.1.shown).map(|g| *g.0).collect::<Vec<_>>()) { arrange(id); } }

wrap_browser_view_delegate! { struct GuestView { id: i32 } impl ViewDelegate {} impl BrowserViewDelegate {
    fn browser_runtime_style(&self) -> RuntimeStyle { RuntimeStyle::ALLOY }
    fn delegate_for_popup_browser_view(&self, _v: Option<&mut BrowserView>, _s: Option<&BrowserSettings>, _c: Option<&mut Client>, _devtools: i32) -> Option<BrowserViewDelegate> { Some(GuestView::new(self.id)) }
    fn on_popup_browser_view_created(&self, _v: Option<&mut BrowserView>, popup: Option<&mut BrowserView>, _devtools: i32) -> i32 {
        let Some(p) = popup else { return 0 };
        window_create_top_level(Some(&mut PopupWindow::new(p.clone())));
        1
    }
} }
wrap_window_delegate! { struct PopupWindow { view: BrowserView } impl ViewDelegate {
    fn preferred_size(&self, _v: Option<&mut View>) -> Size { Size { width: 900, height: 700 } }
} impl PanelDelegate {} impl WindowDelegate {
    fn can_resize(&self, _w: Option<&mut Window>) -> i32 { 1 }
    fn can_maximize(&self, _w: Option<&mut Window>) -> i32 { 1 }
    fn can_minimize(&self, _w: Option<&mut Window>) -> i32 { 1 }
    fn on_window_created(&self, w: Option<&mut Window>) { if let Some(w) = w { w.set_to_fill_layout(); w.add_child_view(Some(&mut View::from(&self.view))); w.show(); self.view.request_focus(); } }
    fn can_close(&self, _w: Option<&mut Window>) -> i32 { self.view.browser().and_then(|b| b.host()).map_or(1, |h| h.try_close_browser()) }
    fn window_runtime_style(&self) -> RuntimeStyle { RuntimeStyle::ALLOY }
} }

// ── A tab's developer tools: over the window where the UI has room for them, or in a window of their own ──
struct Tools { view: Option<BrowserView>, external: bool, over: Option<OverlayController>, window: Option<Window>, rect: Option<Rect>, line: Option<Registration> }
fn tools<R>(id: i32, f: impl FnOnce(&mut Tools) -> R) -> Option<R> { TOOLS.with(|t| t.borrow_mut().get_mut(&id).map(f)) }
/// Put the tools' view where they belong now.
fn host_tools(id: i32) {
    let Some((view, external, over, old)) = tools(id, |t| (t.view.clone(), t.external, t.over.take(), t.window.take())) else { return };
    let Some(view) = view else { return };
    if let Some(o) = over { o.set_visible(0); o.destroy(); }
    if let Some(w) = old { w.remove_child_view(Some(&mut View::from(&view))); w.close(); }
    if external { let w = window_create_top_level(Some(&mut ToolsWindow::new(id, view))); tools(id, |t| t.window = w); return; }
    let Some(o) = window::window().and_then(|w| w.add_overlay_view(Some(&mut View::from(&view)), DockingMode::CUSTOM, 1)) else { return };
    tools(id, |t| t.over = Some(o));
    place_tools(id);
}
fn place_tools(id: i32) {
    let Some((Some(o), r)) = tools(id, |t| (t.over.clone(), t.rect.clone())) else { return };
    match r { Some(r) => { o.set_bounds(Some(&r)); o.set_visible(1); } None => o.set_visible(0) }
}
fn open_tools(id: i32, external: bool) {
    if host(id).is_none() { return; }
    let was = tools(id, |t| std::mem::replace(&mut t.external, external));
    match was {
        None => {
            TOOLS.with(|t| t.borrow_mut().insert(id, Tools { view: None, external, over: None, window: None, rect: None, line: None }));
            // Chromium's own developer tools window can't be part of this one. Its page can: it talks to the tab
            // through a connection of its own.
            let Some(url) = tools_line(id) else { return close_tools(id) };
            let Some(view) = browser_view_create(Some(&mut ToolsClient::new(id)), Some(&s(&url)), Some(&BrowserSettings::default()), None, None, Some(&mut GuestView::new(id))) else { return close_tools(id) };
            tools(id, |t| t.view = Some(view));
            host_tools(id);
        }
        Some(was) if was != external => host_tools(id),
        Some(_) => if let Some(Some(w)) = tools(id, |t| t.window.clone()) { w.activate(); },
    }
}
/// The address of the tools' page for a tab. It names a loopback socket that takes one client, which must know the
/// random path: what it says goes to the tab, and what the tab says goes to it.
fn tools_line(id: i32) -> Option<String> {
    use tungstenite::{handshake::server::{ErrorResponse, Request, Response}, protocol::Role, Message, WebSocket};
    let l = std::net::TcpListener::bind(("127.0.0.1", 0)).ok()?;
    let at = format!("127.0.0.1:{}/{}", l.local_addr().ok()?.port(), tv_core::util::hex(&tv_core::util::random_bytes::<32>()));
    let want = at[at.find('/')?..].to_owned();
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let held = host(id)?.add_dev_tools_message_observer(Some(&mut Relay::new(tx)));
    tools(id, |t| t.line = held);
    std::thread::spawn(move || {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let _ = l.set_nonblocking(true);
        let mut ws = loop {
            if std::time::Instant::now() > until { return; }
            let Ok((c, _)) = l.accept() else { std::thread::sleep(std::time::Duration::from_millis(10)); continue };
            let _ = (c.set_nonblocking(false), c.set_nodelay(true), c.set_read_timeout(Some(std::time::Duration::from_secs(5))));
            #[allow(clippy::result_large_err)]
            let check = |r: &Request, ok: Response| if r.uri().path() == want { Ok(ok) } else { Err(ErrorResponse::new(None)) };
            if let Ok(ws) = tungstenite::accept_hdr(c, check) { break ws; }
        };
        drop(l);
        let _ = ws.get_ref().set_read_timeout(None);
        let Ok(out) = ws.get_ref().try_clone() else { return };
        std::thread::spawn(move || {
            let mut out = WebSocket::from_raw_socket(out, Role::Server, None);
            while let Ok(m) = rx.recv() { if out.send(Message::text(m)).is_err() { break; } }
            let _ = out.get_ref().shutdown(std::net::Shutdown::Both); // the tools or the tab are gone
        });
        while let Ok(m) = ws.read() { if let Message::Text(m) = m { on_ui(move || if let Some(h) = host(id) { h.send_dev_tools_message(Some(m.as_bytes())); }); } }
    });
    Some(format!("devtools://devtools/bundled/devtools_app.html?ws={at}"))
}
wrap_dev_tools_message_observer! { struct Relay { out: std::sync::mpsc::Sender<String> } impl DevToolsMessageObserver {
    fn on_dev_tools_message(&self, _b: Option<&mut Browser>, m: Option<&[u8]>) -> i32 {
        let Some(t) = m.and_then(|m| std::str::from_utf8(m).ok()) else { return 0 };
        // Answers to this app's own questions are not for the tools.
        let own = t.strip_prefix("{\"id\":").and_then(|r| r.split([',', '}']).next()).and_then(|n| n.parse::<i32>().ok()).is_some_and(|n| n >= FIRST);
        if !own { let _ = self.out.send(t.to_owned()); }
        0
    }
} }
/// The tools are gone, or are to go.
fn close_tools(id: i32) {
    let Some(t) = TOOLS.with(|t| t.borrow_mut().remove(&id)) else { return };
    if let Some(o) = t.over { o.set_visible(0); later(0, move || o.destroy()); }
    if let Some(w) = t.window { later(0, move || w.close()); }
    // What they had switched on in the tab ends with them.
    if let Some(h) = host(id) { for m in ["Debugger.disable", "Overlay.disable", "CSS.disable", "DOM.disable", "Network.disable", "Profiler.disable", "HeapProfiler.disable", "Emulation.clearDeviceMetricsOverride", "Fetch.disable"] { tell_page(&h, m, &json!({})); } watch_net(&h); }
    if let Some(h) = t.view.and_then(|v| v.browser()).and_then(|b| b.host()) { h.close_browser(1); }
    tell(id, json!({ "type": "devtools-closed" }));
}
/// Show the element at a point of the page: the UI first makes room for the tools.
fn inspect(id: i32, at: Point) {
    cdp(id, "DOM.getNodeForLocation", &json!({ "x": at.x, "y": at.y, "ignorePointerEventsNone": true }), Box::new(move |r| {
        let Some(node) = r.ok().and_then(|v| v["backendNodeId"].as_i64()) else { return };
        if !TOOLS.with(|t| t.borrow().contains_key(&id)) { page::emit("browser:devtools-toggle", &id.to_string()); }
        reveal(id, node, 60);
    }));
}
fn reveal(id: i32, node: i64, left: i32) {
    // Runs in the tools' page: false until they are connected to the tab.
    let code = format!("(async () => {{ const [S, C] = await Promise.all([import('devtools://devtools/bundled/core/sdk/sdk.js'), import('devtools://devtools/bundled/core/common/common.js')]); const t = S.TargetManager.TargetManager.instance().primaryPageTarget(); if (!t || !t.model(S.DOMModel.DOMModel)?.existingDocument()) return false; const n = new S.DOMModel.DeferredDOMNode(t, {node}); await C.Revealer.reveal(n); return true; }})()");
    let again = move || if left > 0 { later(150, move || reveal(id, node, left - 1)) };
    let Some(h) = tools(id, |t| t.view.clone()).flatten().and_then(|v| v.browser()).and_then(|b| b.host()) else { return again() };
    let held = h.add_dev_tools_message_observer(Some(&mut Events::new(0)));
    ask(&h, "Runtime.evaluate", &json!({ "expression": code, "awaitPromise": true, "returnByValue": true }), Box::new(move |r| { drop(held); if !r.is_ok_and(|v| v["result"]["value"] == true) { again(); } }));
}
wrap_client! { struct ToolsClient { id: i32 } impl Client {
    fn life_span_handler(&self) -> Option<LifeSpanHandler> { Some(ToolsLife::new(self.id)) }
    fn keyboard_handler(&self) -> Option<KeyboardHandler> { Some(ToolsKeys::new(self.id)) }
} }
wrap_life_span_handler! { struct ToolsLife { id: i32 } impl LifeSpanHandler {
    fn on_after_created(&self, _b: Option<&mut Browser>) { window::page_opened(); }
    fn on_before_close(&self, _b: Option<&mut Browser>) { window::page_closed(); let id = self.id; later(0, move || close_tools(id)); }
} }
wrap_keyboard_handler! { struct ToolsKeys { id: i32 } impl KeyboardHandler {
    fn on_pre_key_event(&self, _b: Option<&mut Browser>, e: Option<&KeyEvent>, _os: Option<&mut crate::os::Event>, _s: Option<&mut i32>) -> i32 {
        if !e.is_some_and(|e| e.type_ == KeyEventType::RAWKEYDOWN && window::is_devtools_key(e)) { return 0; }
        page::emit("browser:devtools-toggle", &self.id.to_string());
        1
    }
} }
wrap_window_delegate! { struct ToolsWindow { id: i32, view: BrowserView } impl ViewDelegate {
    fn preferred_size(&self, _v: Option<&mut View>) -> Size { Size { width: 1000, height: 700 } }
} impl PanelDelegate {} impl WindowDelegate {
    fn can_resize(&self, _w: Option<&mut Window>) -> i32 { 1 }
    fn can_maximize(&self, _w: Option<&mut Window>) -> i32 { 1 }
    fn can_minimize(&self, _w: Option<&mut Window>) -> i32 { 1 }
    fn on_window_created(&self, w: Option<&mut Window>) { if let Some(w) = w { w.set_title(Some(&s("Developer Tools"))); w.set_to_fill_layout(); w.add_child_view(Some(&mut View::from(&self.view))); w.show(); } }
    fn can_close(&self, w: Option<&mut Window>) -> i32 {
        // The user closed it, unless the view was already moved elsewhere.
        if w.is_some_and(|w| w.child_view_count() > 0) { let id = self.id; later(0, move || if tools(id, |t| t.window.is_some()) == Some(true) { tools(id, |t| t.window = None); close_tools(id); }); }
        1
    }
    fn window_runtime_style(&self) -> RuntimeStyle { RuntimeStyle::ALLOY }
} }

// ── DevTools protocol, for scripts in a page, pictures of it and input ──
wrap_dev_tools_message_observer! { struct Events { id: i32 } impl DevToolsMessageObserver {
    fn on_dev_tools_message(&self, _b: Option<&mut Browser>, m: Option<&[u8]>) -> i32 {
        let Some(m) = m.filter(|_| self.id > 0) else { return 0 };
        if m.starts_with(b"{\"id\":") {
            // CEF reads the page's own answers itself, but not those of a frame's session.
            if !m[m.len().saturating_sub(64)..].windows(13).any(|w| w == b"\"sessionId\":\"") { return 0; }
            let Ok(mut v) = serde_json::from_slice::<Value>(m) else { return 0 };
            let Some(a) = v["id"].as_i64().and_then(|n| ASKED.with(|a| a.borrow_mut().remove(&(n as i32)))) else { return 0 };
            a(if v["error"].is_object() { Err(v["error"]["message"].as_str().unwrap_or("The frame could not do this").into()) } else { Ok(v["result"].take()) });
            return 1;
        }
        let Some(name) = m.strip_prefix(b"{\"method\":\"").and_then(|r| std::str::from_utf8(&r[..r.iter().position(|c| *c == b'"')?]).ok()) else { return 0 };
        if agent::wants(name) { if let Ok(v) = serde_json::from_slice::<Value>(m) { agent::event(self.id, v["sessionId"].as_str(), name, &v["params"]); } }
        if name.starts_with("Media.playerEv") || name.starts_with("WebAudio.context") { if let Ok(v) = serde_json::from_slice::<Value>(m) { sound_event(self.id, name, &v["params"]); } }
        (name != "Page.domContentEventFired").into()
    }
    fn on_dev_tools_method_result(&self, _b: Option<&mut Browser>, n: i32, ok: i32, r: Option<&[u8]>) {
        let Some(a) = ASKED.with(|a| a.borrow_mut().remove(&n)) else { return };
        let v: Value = r.and_then(|r| serde_json::from_slice(r).ok()).unwrap_or_default();
        a(if ok != 0 { Ok(v) } else { Err(v["message"].as_str().unwrap_or("The page could not do this").into()) });
    }
    fn on_dev_tools_event(&self, _b: Option<&mut Browser>, m: Option<&CefString>, _p: Option<&[u8]>) { if self.id > 0 && given(m) == "Page.domContentEventFired" { dom_ready(self.id); } }
    fn on_dev_tools_agent_detached(&self, _b: Option<&mut Browser>) {}
} }
fn dict(v: &Map<String, Value>) -> Option<DictionaryValue> {
    let d = dictionary_value_create()?;
    for (k, v) in v { if let Some(mut x) = value(v) { d.set_value(Some(&s(k)), Some(&mut x)); } }
    Some(d)
}
fn value(v: &Value) -> Option<cef::Value> {
    let x = value_create()?;
    match v {
        Value::Null => { x.set_null(); }
        Value::Bool(b) => { x.set_bool((*b).into()); }
        Value::Number(n) => { match n.as_i64().and_then(|n| i32::try_from(n).ok()) { Some(i) => x.set_int(i), None => x.set_double(n.as_f64().unwrap_or(0.0)) }; }
        Value::String(t) => { x.set_string(Some(&s(t))); }
        Value::Array(a) => { let l = list_value_create()?; l.set_size(a.len()); for (i, v) in a.iter().enumerate() { if let Some(mut y) = value(v) { l.set_value(i, Some(&mut y)); } } let mut l = l; x.set_list(Some(&mut l)); }
        Value::Object(o) => { x.set_dictionary(Some(&mut dict(o)?)); }
    }
    Some(x)
}
fn ask(h: &BrowserHost, method: &str, p: &Value, done: Answer) {
    let n = NEXT.with(|n| { let v = n.get(); n.set(v + 1); v });
    let mut d = p.as_object().and_then(dict);
    ASKED.with(|a| a.borrow_mut().insert(n, done));
    if h.execute_dev_tools_method(n, Some(&s(method)), d.as_mut()) == 0 { if let Some(a) = ASKED.with(|a| a.borrow_mut().remove(&n)) { a(Err("The page is not ready".into())); } }
}
pub fn tell_page(h: &BrowserHost, method: &str, p: &Value) { ask(h, method, p, Box::new(|_| {})) }
pub fn cdp(id: i32, method: &str, p: &Value, done: Answer) { match host(id) { Some(h) => ask(&h, method, p, done), None => done(Err("Unknown browser tab".into())) } }
/// The value of an expression in a page that is no guest (the UI itself).
pub fn evaluate(b: &Browser, code: &str, done: Box<dyn FnOnce(Res<Value>)>) {
    let Some(h) = b.host() else { return };
    let held = h.add_dev_tools_message_observer(Some(&mut Events::new(0)));
    ask(&h, "Runtime.evaluate", &json!({ "expression": code, "returnByValue": true, "awaitPromise": true, "userGesture": true }), Box::new(move |r| { drop(held); done(r.and_then(agent::value)); }));
}

fn keep_clear() { if GUESTS.with(|g| !g.borrow().is_empty()) { window::clear(); later(1000, keep_clear); } }

/// The <webview> element's calls: [op, id, ...].
pub fn call(a: &[Value]) {
    let n = |i: usize| a.get(i).and_then(Value::as_f64).unwrap_or(0.0) as i32;
    let on = |i: usize| a.get(i) == Some(&Value::Bool(true));
    let t = |i: usize| a.get(i).and_then(Value::as_str).unwrap_or("");
    let id = n(1);
    match t(0) {
        "create" => return create(id, t(2)),
        "destroy" => { close_tools(id); if let Some(g) = GUESTS.with(|g| g.borrow_mut().remove(&id)) { remove(id, g); } return; }
        "focus" if id == 1 => return window::focus_ui(),
        "place" => {
            // 0: hidden, 1: seen, 2: an agent uses it where nobody looks. It keeps being painted then, under all others.
            let on = n(6) > 0;
            let Some((was, v)) = with(id, |g| { if on { g.rect = (n(2), n(3), n(4), n(5)); } (std::mem::replace(&mut g.shown, on), View::from(&g.holder)) }) else { return };
            if on { arrange(id); if let Some(p) = window::with(|u| u.panel.clone()) { let mut v = v; p.reorder_child_view(Some(&mut v), if n(6) == 2 { 0 } else { -1 }); } }
            if was != on { show(id); }
            return;
        }
        "focus" => { if let Some(v) = with(id, |g| g.view.clone()) { v.request_focus(); } return; }
        _ => {}
    }
    let Some(b) = browser(id) else { return };
    let Some(h) = b.host() else { return };
    // Shift, Ctrl, Alt, Meta, then the buttons held (left, right, middle).
    let ev = || { let m = n(4) as u32; let f = |bit: u32, flag: u32| if m & bit != 0 { flag } else { 0 }; MouseEvent { x: n(2), y: n(3), modifiers: f(1, SHIFT) | f(2, CTRL) | f(4, ALT) | f(8, META) | f(16, 1 << 4) | f(64, 1 << 5) | f(32, 1 << 6) } };
    match t(0) {
        "load" => if let Some(f) = b.main_frame() { f.load_url(Some(&s(t(2)))); },
        "reload" => if on(2) { b.reload_ignore_cache() } else { b.reload() },
        "stop" => b.stop_load(),
        "back" => b.go_back(),
        "forward" => b.go_forward(),
        "zoom" => { let z = a.get(2).and_then(Value::as_f64).unwrap_or(0.0); with(id, |g| g.zoom = z); agent::zoomed(id, z); h.set_zoom_level(z); }
        "mute" => h.set_audio_muted(on(2).into()),
        "find" => h.find(Some(&s(t(2))), on(3).into(), on(4).into(), on(5).into()),
        "find-stop" => h.stop_finding(on(2).into()),
        "move" => { with(id, |g| g.at = (n(2), n(3))); h.send_mouse_move_event(Some(&ev()), n(5)); }
        "wheel" if n(4) & 2 != 0 => zoom_by(id, if n(6) > 0 { 0.5 } else { -0.5 }),
        "wheel" => h.send_mouse_wheel_event(Some(&ev()), n(5), n(6)),
        "button" => { let k = match n(5) { 0 => MouseButtonType::LEFT, 1 => MouseButtonType::MIDDLE, 2 => MouseButtonType::RIGHT, 3 => return if n(6) == 1 { b.go_back() }, _ => return if n(6) == 1 { b.go_forward() } }; h.send_mouse_click_event(Some(&ev()), k, n(6), n(7).clamp(1, 3)); }
        "devtools" => if on(2) { open_tools(id, true) } else { close_tools(id) },
        _ => {}
    }
}
/// Zoom as Chrome does: steps of half a level; 0 goes back to 100%. The tab's toolbar hears about it.
fn zoom_by(id: i32, d: f64) {
    if let Some(z) = with(id, |g| if d == 0.0 { 0.0 } else { (g.zoom + d).clamp(-5.0, 5.0) }) { zoom_to(id, z); }
}
fn zoom_to(id: i32, z: f64) {
    if with(id, |g| g.zoom = z).is_none() { return; }
    agent::zoomed(id, z);
    if let Some(h) = host(id) { h.set_zoom_level(z); }
    page::emit_all("browser:zoomed", &json!([id, z]).to_string());
}
/// The `browser:` channels the page calls directly.
pub fn browser_call(ch: &str, a: &[Value], id: Option<u64>) -> Option<Option<Res<Value>>> {
    let page_id = || a.first().map_or(0, |t| t["webContentsId"].as_i64().or(t.as_i64()).unwrap_or(0) as i32);
    match ch {
        "browser:shortcuts" => { KEYS.with(|k| *k.borrow_mut() = a.first().cloned().unwrap_or_default()); Some(Some(Ok(Value::Null))) }
        "browser:devtools" => {
            let id = page_id();
            if with(id, |_| ()).is_none() { return Some(Some(Err("Unknown browser tab".into()))); }
            let open = a.get(1) == Some(&Value::Bool(true));
            if open { open_tools(id, a.get(2).and_then(Value::as_str) == Some("external")) } else { close_tools(id) }
            Some(Some(Ok(open.into())))
        }
        "browser:devtools-bounds" => {
            let n = |k: &str| a.get(1).map_or(0.0, |r| r[k].as_f64().unwrap_or(0.0)).round() as i32;
            let r = Rect { x: n("x"), y: n("y"), width: n("width"), height: n("height") };
            tools(page_id(), |t| t.rect = (r.width > 0 && r.height > 0).then_some(r));
            place_tools(page_id());
            Some(Some(Ok(Value::Null)))
        }
        "browser:devtools-preview" => {
            let Some(h) = tools(page_id(), |t| if t.external { None } else { t.view.clone() }).flatten().and_then(|v| v.browser()).and_then(|b| b.host()) else { return Some(Some(Ok(Value::Null))) };
            let held = h.add_dev_tools_message_observer(Some(&mut Events::new(0)));
            ask(&h, "Page.captureScreenshot", &json!({ "format": "png" }), Box::new(move |r| { drop(held); if let Some(id) = id { page::answer(id, Ok(r.ok().and_then(|v| v["data"].as_str().map(|d| json!(format!("data:image/png;base64,{d}")))).unwrap_or_default().to_string())); } }));
            Some(None)
        }
        "browser:evaluate" => {
            let code = a.get(1).and_then(Value::as_str).unwrap_or("");
            cdp(page_id(), "Runtime.evaluate", &json!({ "expression": code, "awaitPromise": true, "returnByValue": true, "userGesture": true }), Box::new(move |r| {
                let r = r.and_then(|v| if v["exceptionDetails"].is_object() { let e = &v["exceptionDetails"]; Err(e["exception"]["description"].as_str().or(e["text"].as_str()).unwrap_or("The script failed").into()) } else { Ok(v["result"]["value"].clone()) });
                if let Some(id) = id { page::answer(id, r.map(|v| v.to_string())); }
            }));
            Some(None)
        }
        _ if agent::handles(ch) => { agent::call(ch, a.to_vec(), move |r| if let Some(id) = id { page::answer(id, r.map(|v| v.to_string())); }); Some(None) }
        _ => Some(Some(Err(format!("{ch} is not in the Rust version yet")))),
    }
}
/// How agents' work on a page reaches it.
pub struct Wire;
impl agent::Wire for Wire {
    fn send(&self, id: i32, session: Option<&str>, method: &str, p: Value) -> std::sync::mpsc::Receiver<Res<Value>> {
        let (tx, rx) = std::sync::mpsc::channel();
        let (session, method) = (session.map(str::to_owned), method.to_owned());
        on_ui(move || {
            let done: Answer = Box::new(move |r| { let _ = tx.send(r); });
            let Some(h) = host(id) else { return done(Err("Browser page is not ready".into())) };
            let Some(session) = session else { return ask(&h, &method, &p, done) };
            let n = NEXT.with(|n| { let v = n.get(); n.set(v + 1); v });
            ASKED.with(|a| a.borrow_mut().insert(n, done));
            h.send_dev_tools_message(Some(json!({ "id": n, "method": method, "params": p, "sessionId": session }).to_string().as_bytes()));
        });
        rx
    }
    fn set_zoom(&self, id: i32, level: f64) { on_ui(move || zoom_to(id, level)); }
}

wrap_client! { struct GuestClient { id: i32 } impl Client {
    fn life_span_handler(&self) -> Option<LifeSpanHandler> { Some(GuestLife::new(self.id)) }
    fn load_handler(&self) -> Option<LoadHandler> { Some(GuestLoad::new(self.id)) }
    fn display_handler(&self) -> Option<DisplayHandler> { Some(GuestDisplay::new(self.id)) }
    fn find_handler(&self) -> Option<FindHandler> { Some(GuestFind::new(self.id)) }
    fn focus_handler(&self) -> Option<FocusHandler> { Some(GuestFocus::new(self.id)) }
    fn keyboard_handler(&self) -> Option<KeyboardHandler> { Some(GuestKeys::new(self.id)) }
    fn context_menu_handler(&self) -> Option<ContextMenuHandler> { Some(GuestMenu::new(self.id)) }
    fn request_handler(&self) -> Option<RequestHandler> { Some(GuestRequests::new(self.id)) }
    fn jsdialog_handler(&self) -> Option<JsdialogHandler> { Some(GuestDialogs::new()) }
    fn audio_handler(&self) -> Option<AudioHandler> { Some(GuestAudio::new(self.id)) }
} }
/// Is this the tab's own page, not a window it opened?
fn own(id: i32, b: &Option<&mut Browser>) -> bool { b.as_ref().is_some_and(|b| b.is_popup() == 0) && with(id, |_| ()).is_some() }
/// What makes sound in a tab. Chromium says when a page is first heard, and would mute it to say when it's quiet again;
/// so its players and audio contexts are watched from then on.
#[derive(Default)]
struct Sound { on: bool, watched: bool, playing: HashMap<String, bool>, seq: u32 }
thread_local! { static SOUND: RefCell<HashMap<i32, Sound>> = RefCell::new(HashMap::new()); }
fn sound<R>(id: i32, f: impl FnOnce(&mut Sound) -> R) -> R { SOUND.with(|s| f(s.borrow_mut().entry(id).or_default())) }
fn audible(id: i32, on: bool) { if sound(id, |s| std::mem::replace(&mut s.on, on)) != on { page::emit_all("browser:audible", &json!([id, on]).to_string()); } }
fn heard(id: i32) {
    if with(id, |_| ()).is_none() { return; }
    audible(id, true);
    if !sound(id, |s| std::mem::replace(&mut s.watched, true)) { if let Some(h) = host(id) { for m in ["Media.enable", "WebAudio.enable"] { tell_page(&h, m, &json!({})); } } }
}
fn sound_event(id: i32, m: &str, v: &Value) {
    let quiet = sound(id, |s| {
        let mut set = |k: &Value, on: bool| { s.playing.insert(k.as_str().unwrap_or("").into(), on); };
        match m {
            "Media.playerEventsAdded" => for e in v["events"].as_array().into_iter().flatten() {
                let e: Value = e["value"].as_str().and_then(|e| serde_json::from_str(e).ok()).unwrap_or_default();
                match e["event"].as_str().unwrap_or("") { "kPlay" => set(&v["playerId"], true), "kPause" | "kEnded" | "kWebMediaPlayerDestroyed" => set(&v["playerId"], false), _ => {} }
            },
            "WebAudio.contextCreated" | "WebAudio.contextChanged" => set(&v["context"]["contextId"], v["context"]["contextState"] == "running"),
            "WebAudio.contextWillBeDestroyed" => set(&v["contextId"], false),
            _ => return None,
        }
        s.seq += 1;
        (s.on && !s.playing.is_empty() && !s.playing.values().any(|p| *p)).then_some(s.seq)
    });
    // A short pause is no end: Chromium wouldn't say it is heard again either.
    if let Some(n) = quiet { later(2500, move || if sound(id, |s| s.seq == n) { audible(id, false); }); }
}
wrap_audio_handler! { struct GuestAudio { id: i32 } impl AudioHandler {
    fn audio_parameters(&self, b: Option<&mut Browser>, _p: Option<&mut AudioParameters>) -> i32 { if own(self.id, &b) { let id = self.id; later(0, move || heard(id)); } 0 }
} }
wrap_life_span_handler! { struct GuestLife { id: i32 } impl LifeSpanHandler {
    fn on_after_created(&self, b: Option<&mut Browser>) {
        window::page_opened();
        let Some(h) = b.filter(|b| b.is_popup() == 0).and_then(|b| b.host()) else { return };
        let r = h.add_dev_tools_message_observer(Some(&mut Events::new(self.id)));
        let id = self.id;
        later(0, move || { with(id, |g| g._events = r); });
        tell_page(&h, "Page.enable", &json!({}));
        watch_net(&h);
        ask(&h, "Page.getFrameTree", &json!({}), Box::new(move |r| if let Ok(v) = r { agent::event(id, None, "Page.frameNavigated", &v["frameTree"]); }));
    }
    fn on_before_popup(&self, _b: Option<&mut Browser>, f: Option<&mut Frame>, _n: i32, url: Option<&CefString>, _name: Option<&CefString>, _d: WindowOpenDisposition, _g: i32, _p: Option<&PopupFeatures>, _w: Option<&mut WindowInfo>, _c: Option<&mut Option<Client>>, _s: Option<&mut BrowserSettings>, _e: Option<&mut Option<DictionaryValue>>, _j: Option<&mut i32>) -> i32 {
        // What an agent's click opens in a new window would be out of its sight: it opens here instead.
        let u = given(url);
        if !(u.starts_with("http:") || u.starts_with("https:")) || !(agent::agent_locked(self.id) || agent::agent_active(self.id)) { return 0; }
        let (id, from) = (self.id, f.map(|f| text(f.url())).unwrap_or_default());
        later(0, move || if let Some(h) = host(id) { tell_page(&h, "Page.navigate", &json!({ "url": u, "referrer": from })); });
        1
    }
    fn on_before_close(&self, _b: Option<&mut Browser>) { window::page_closed(); }
} }
/// Its requests, for the logs and for "is it done loading?". Without keeping what they bring.
fn watch_net(h: &BrowserHost) { tell_page(h, "Network.enable", &json!({ "maxTotalBufferSize": 0, "maxResourceBufferSize": 0 })); }
/// A page can be this far before anyone listens; the end of its load says so then.
fn dom_ready(id: i32) { if with(id, |g| !std::mem::replace(&mut g.ready, true)) == Some(true) { tell(id, json!({ "type": "dom-ready" })); } }
wrap_load_handler! { struct GuestLoad { id: i32 } impl LoadHandler {
    fn on_load_end(&self, b: Option<&mut Browser>, f: Option<&mut Frame>, _code: i32) { if f.is_some_and(|f| f.is_main() != 0) && own(self.id, &b) { dom_ready(self.id); } }
    fn on_loading_state_change(&self, b: Option<&mut Browser>, on: i32, back: i32, forward: i32) { if own(self.id, &b) { tell(self.id, json!({ "type": "state", "loading": on != 0, "back": back != 0, "forward": forward != 0 })); } }
    fn on_load_start(&self, b: Option<&mut Browser>, f: Option<&mut Frame>, _t: TransitionType) {
        let Some(f) = f.filter(|f| f.is_main() != 0 && own(self.id, &b)) else { return };
        let id = self.id;
        later(300, move || if with(id, |g| !std::mem::replace(&mut g.started, true)) == Some(true) { show(id); });
        let z = with(self.id, |g| { g.in_page = None; g.ready = false; g.zoom });
        if let (Some(z), Some(h)) = (z.filter(|z| *z != 0.0), b.and_then(|b| b.host())) { h.set_zoom_level(z); }
        let url = text(f.url());
        sound(id, |s| s.playing.clear());
        audible(id, false);
        agent::navigated(self.id, &url);
        tell(self.id, json!({ "type": "did-navigate", "url": url }));
    }
    fn on_load_error(&self, b: Option<&mut Browser>, f: Option<&mut Frame>, code: Errorcode, t: Option<&CefString>, url: Option<&CefString>) {
        if own(self.id, &b) { tell(self.id, json!({ "type": "did-fail-load", "errorCode": *code.as_ref() as i32, "errorDescription": given(t), "validatedURL": given(url), "isMainFrame": f.is_some_and(|f| f.is_main() != 0) })); }
    }
} }
wrap_display_handler! { struct GuestDisplay { id: i32 } impl DisplayHandler {
    fn on_address_change(&self, b: Option<&mut Browser>, f: Option<&mut Frame>, url: Option<&CefString>) {
        if !own(self.id, &b) || !f.is_some_and(|f| f.is_main() != 0) { return; }
        // A new page says so right after this; without that, the page changed its own address.
        let id = self.id;
        agent::at_url(id, &given(url));
        with(id, |g| g.in_page = Some(given(url)));
        later(0, move || if let Some(u) = with(id, |g| g.in_page.take()).flatten() { tell(id, json!({ "type": "did-navigate-in-page", "url": u, "isMainFrame": true })); });
    }
    fn on_console_message(&self, b: Option<&mut Browser>, level: LogSeverity, m: Option<&CefString>, from: Option<&CefString>, line: i32) -> i32 {
        let l = if level == LogSeverity::ERROR || level == LogSeverity::FATAL { "error" } else if level == LogSeverity::WARNING { "warning" } else if level == LogSeverity::VERBOSE { "debug" } else { "info" };
        if own(self.id, &b) { agent::logs::console(self.id, l, &given(m), &given(from), line); }
        1
    }
    fn on_title_change(&self, b: Option<&mut Browser>, t: Option<&CefString>) { if own(self.id, &b) { tell(self.id, json!({ "type": "page-title-updated", "title": given(t) })); } }
    fn on_favicon_urlchange(&self, b: Option<&mut Browser>, l: Option<&mut CefStringList>) { if own(self.id, &b) { let l: Vec<String> = l.map(std::mem::take).into_iter().flatten().collect(); tell(self.id, json!({ "type": "page-favicon-updated", "favicons": l })); } }
    fn on_cursor_change(&self, b: Option<&mut Browser>, _c: sys::cef_cursor_handle_t, t: CursorType, _i: Option<&CursorInfo>) -> i32 { if own(self.id, &b) { tell(self.id, json!({ "type": "cursor", "cursor": t.get_raw() })); } 0 }
} }
wrap_find_handler! { struct GuestFind { id: i32 } impl FindHandler {
    fn on_find_result(&self, _b: Option<&mut Browser>, n: i32, count: i32, _r: Option<&Rect>, at: i32, last: i32) { tell(self.id, json!({ "type": "found-in-page", "result": { "requestId": n, "matches": count, "activeMatchOrdinal": at, "finalUpdate": last != 0 } })); }
} }
wrap_focus_handler! { struct GuestFocus { id: i32 } impl FocusHandler {
    fn on_got_focus(&self, b: Option<&mut Browser>) { if own(self.id, &b) { tell(self.id, json!({ "type": "focus" })); } }
    // Loading a page must not take the keyboard from the terminal the user types in.
    fn on_set_focus(&self, _b: Option<&mut Browser>, from: FocusSource) -> i32 { (from == FocusSource::NAVIGATION).into() }
} }
wrap_request_handler! { struct GuestRequests { id: i32 } impl RequestHandler {
    fn on_render_process_terminated(&self, _b: Option<&mut Browser>, _s: TerminationStatus, _c: i32, _e: Option<&CefString>) { tell(self.id, json!({ "type": "render-process-gone" })); }
} }
wrap_jsdialog_handler! { struct GuestDialogs; impl JsdialogHandler {
    // As the original's guests: no page dialogs, and no "leave this page?".
    fn on_jsdialog(&self, _b: Option<&mut Browser>, _o: Option<&CefString>, _t: JsdialogType, _m: Option<&CefString>, _d: Option<&CefString>, _c: Option<&mut JsdialogCallback>, hide: Option<&mut i32>) -> i32 { if let Some(h) = hide { *h = 1; } 0 }
    fn on_before_unload_dialog(&self, _b: Option<&mut Browser>, _m: Option<&CefString>, _r: i32, c: Option<&mut JsdialogCallback>) -> i32 { if let Some(c) = c { c.cont(1, None); } 1 }
} }
wrap_keyboard_handler! { struct GuestKeys { id: i32 } impl KeyboardHandler {
    fn on_pre_key_event(&self, b: Option<&mut Browser>, e: Option<&KeyEvent>, _os: Option<&mut crate::os::Event>, _s: Option<&mut i32>) -> i32 {
        let Some(e) = e.filter(|_| own(self.id, &b)) else { return 0 };
        if e.type_ != KeyEventType::CHAR && agent::own_key(self.id, e.type_ != KeyEventType::KEYUP, e.windows_key_code) { return 0; }
        if agent::agent_locked(self.id) && e.type_ != KeyEventType::CHAR { window::type_to_ui(e.clone()); return 1; }
        if e.type_ != KeyEventType::RAWKEYDOWN { return 0; }
        let has = |m: u32| e.modifiers & m != 0;
        let (ctrl, shift, alt, meta, k) = (has(CTRL), has(SHIFT), has(ALT), has(META), e.windows_key_code);
        let mut d = 1.0;
        if (ctrl || meta) && !alt { d = match k { 0xbb | 0x6b => 0.5, 0xbd | 0x6d => -0.5, 0x30 | 0x60 => 0.0, _ => 1.0 }; }
        if d != 1.0 { zoom_by(self.id, d); return 1; }
        let id = self.id.to_string();
        if window::is_devtools_key(e) { page::emit("browser:devtools-toggle", &id); return 1; }
        if ctrl && !shift && !alt && !meta && (k == 0x46 || k == 0x48) { page::emit(if k == 0x46 { "browser:find" } else { "browser:history" }, &id); return 1; }
        let Some((key, code)) = key_names(k, shift) else { return 0 };
        let hit = KEYS.with(|l| l.borrow().as_array().is_some_and(|l| l.iter().any(|s| {
            let on = |n: &str| s[n] == true;
            let want = s["key"].as_str().unwrap_or("");
            (on("ctrl") || on("alt") || on("meta")) && !want.is_empty() && (want.eq_ignore_ascii_case(&key) || want == code) && ctrl == on("ctrl") && shift == on("shift") && alt == on("alt") && meta == on("meta")
        })));
        if !hit { return 0; }
        window::focus_ui();
        page::emit("browser:key", &json!({ "key": key, "code": code, "ctrlKey": ctrl, "shiftKey": shift, "altKey": alt, "metaKey": meta }).to_string());
        1
    }
} }
/// A key's DOM names from its Windows code.
fn key_names(k: i32, shift: bool) -> Option<(String, String)> {
    let c = char::from_u32(k as u32)?;
    let named = |n: &str| Some((n.to_owned(), n.to_owned()));
    let mark = |a: &str, b: &str, code: &str| Some((if shift { b } else { a }.to_owned(), code.to_owned()));
    match k {
        0x41..=0x5a => Some((if shift { c.to_string() } else { c.to_ascii_lowercase().to_string() }, format!("Key{c}"))),
        0x30..=0x39 => Some((if shift { ")!@#$%^&*(".chars().nth(k as usize - 0x30)?.to_string() } else { c.to_string() }, format!("Digit{c}"))),
        0x70..=0x87 => named(&format!("F{}", k - 0x6f)),
        8 => named("Backspace"), 9 => named("Tab"), 13 => named("Enter"), 27 => named("Escape"), 33 => named("PageUp"), 34 => named("PageDown"), 35 => named("End"), 36 => named("Home"), 37 => named("ArrowLeft"), 38 => named("ArrowUp"), 39 => named("ArrowRight"), 40 => named("ArrowDown"), 45 => named("Insert"), 46 => named("Delete"),
        32 => Some((" ".into(), "Space".into())),
        0xba => mark(";", ":", "Semicolon"), 0xbb => mark("=", "+", "Equal"), 0xbc => mark(",", "<", "Comma"), 0xbd => mark("-", "_", "Minus"), 0xbe => mark(".", ">", "Period"), 0xbf => mark("/", "?", "Slash"), 0xc0 => mark("`", "~", "Backquote"), 0xdb => mark("[", "{", "BracketLeft"), 0xdc => mark("\\", "|", "Backslash"), 0xdd => mark("]", "}", "BracketRight"), 0xde => mark("'", "\"", "Quote"),
        _ => None,
    }
}
/// The picture as the tab has it, from whichever of its frames; the UI's page reads every format the tab can.
fn copy_image(id: i32, src: String) {
    let put = |url: String| {
        let Some(b) = window::browser() else { return };
        let code = format!("(async () => {{ const i = new Image(); i.src = {}; await i.decode(); const c = document.createElement('canvas'); c.width = i.naturalWidth || 300; c.height = i.naturalHeight || 150; c.getContext('2d').drawImage(i, 0, 0, c.width, c.height); return c.toDataURL('image/png'); }})()", json!(url));
        evaluate(&b, &code, Box::new(|r| {
            let png = r.ok().and_then(|v| v.as_str().and_then(|v| v.strip_prefix("data:image/png;base64,")).and_then(tv_core::util::unb64));
            let Some(i) = png.and_then(|p| image::load_from_memory(&p).ok()) else { return };
            let i = i.to_rgba8();
            crate::clip(move |c| { let _ = c.set_image(arboard::ImageData { width: i.width() as usize, height: i.height() as usize, bytes: i.into_raw().into() }); });
        }));
    };
    if src.starts_with("data:") { return put(src); }
    cdp(id, "Page.getResourceTree", &json!({}), Box::new(move |r| {
        fn find(t: &Value, u: &str) -> Option<(Value, Value)> {
            t["resources"].as_array().into_iter().flatten().find(|r| r["url"] == u).map(|r| (t["frame"]["id"].clone(), r["mimeType"].clone())).or_else(|| t["childFrames"].as_array().into_iter().flatten().find_map(|c| find(c, u)))
        }
        let Some((frame, mime)) = r.ok().and_then(|v| find(&v["frameTree"], &src)) else { return };
        cdp(id, "Page.getResourceContent", &json!({ "frameId": frame, "url": src }), Box::new(move |r| {
            let Ok(v) = r else { return };
            let t = v["content"].as_str().unwrap_or("");
            put(format!("data:{};base64,{}", mime.as_str().unwrap_or("image/png"), if v["base64Encoded"] == true { t.to_owned() } else { tv_core::util::b64(t.as_bytes()) }));
        }));
    }));
}
wrap_context_menu_handler! { struct GuestMenu { id: i32 } impl ContextMenuHandler {
    fn on_before_context_menu(&self, b: Option<&mut Browser>, f: Option<&mut Frame>, p: Option<&mut ContextMenuParams>, m: Option<&mut MenuModel>) {
        if let Some(m) = m { m.clear(); }
        let (Some(b), Some(f), Some(p), id) = (b, f, p, self.id) else { return };
        if agent::agent_active(id) { return; }
        let web = |u: &str| { let l = u.to_ascii_lowercase(); l.starts_with("http://") || l.starts_with("https://") };
        let tab = |u: &str| { let u = u.to_owned(); move || page::emit("browser:open-tab", &json!({ "id": id, "url": u }).to_string()) };
        let copy = |u: &str| { let u = u.to_owned(); move || { crate::clip(move |c| { let _ = c.set_text(u); }); } };
        let act = |g: fn(&Frame)| { let f = f.clone(); move || g(&f) };
        let mut out: Vec<Item> = vec![];
        let mut group = |l: Vec<Item>| if !l.is_empty() { if !out.is_empty() { out.push(Item::Line); } out.extend(l); };
        let (link, src) = (text(p.link_url()), text(p.source_url()));
        if !link.is_empty() {
            let mut l = vec![];
            if web(&link) { l.push(Item::new("Open link in new tab", tab(&link))); let u = json!(link); l.push(Item::new("Open link in default browser", move || { files::open_external(&u); })); }
            l.push(Item::new("Copy link address", copy(&link)));
            group(l);
        }
        let at = (p.xcoord(), p.ycoord());
        if p.media_type() == ContextMenuMediaType::IMAGE && !src.is_empty() {
            let mut l = vec![];
            if web(&src) { l.push(Item::new("Open image in new tab", tab(&src))); }
            let (id, u) = (self.id, src.clone());
            l.push(Item::new("Copy image", move || copy_image(id, u)));
            l.push(Item::new("Copy image address", copy(&src)));
            group(l);
        }
        let can = |f: u32| p.edit_state_flags().as_ref().0 as u32 & f != 0;
        if p.is_editable() != 0 {
            let mut l = CefStringList::new();
            p.dictionary_suggestions(Some(&mut l));
            let h = b.host();
            group(l.into_iter().map(|w| { let h = h.clone(); Item::new(&w.clone(), move || if let Some(h) = &h { h.replace_misspelling(Some(&s(&w))); }) }).collect());
            group(vec![Item::new("Undo", act(|f| f.undo())).enabled(can(edit::CAN_UNDO)), Item::new("Redo", act(|f| f.redo())).enabled(can(edit::CAN_REDO))]);
            group(vec![Item::new("Cut", act(|f| f.cut())).enabled(can(edit::CAN_CUT)), Item::new("Copy", act(|f| f.copy())).enabled(can(edit::CAN_COPY)), Item::new("Paste", act(|f| f.paste())).enabled(can(edit::CAN_PASTE)), Item::new("Select all", act(|f| f.select_all()))]);
        } else if !text(p.selection_text()).trim().is_empty() { group(vec![Item::new("Copy", act(|f| f.copy()))]); }
        let nav = |g: fn(&Browser)| { let b = b.clone(); move || g(&b) };
        group(vec![Item::new("Back", nav(|b| b.go_back())).enabled(b.can_go_back() != 0), Item::new("Forward", nav(|b| b.go_forward())).enabled(b.can_go_forward() != 0), Item::new("Reload", nav(|b| b.reload()))]);
        group(vec![Item::new("Find in page", move || page::emit("browser:find", &id.to_string())).keys("Ctrl+F"), Item::new("Inspect", move || inspect(id, Point { x: at.0, y: at.1 }))]);
        let o = with(id, |g| g.rect).unwrap_or_default();
        popup(out, (o.0 + at.0, o.1 + at.1), || {});
    }
} }
