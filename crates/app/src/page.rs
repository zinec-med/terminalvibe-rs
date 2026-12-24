//! Messages between the UI page and this process. In the page's own process, `native` is the one function its bridge
//! script gets; here, what the page asks goes to the backend and answers and events go back in the order they were made.
use crate::util::*;
use cef::{rc::*, *};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::cell::RefCell;
use std::sync::Mutex;
use tv_core::util::Res;

const MESSAGE: &str = "tv";
const TRIM: &str = "tv-trim";
const BRIDGE: &str = concat!("(function(native, PLATFORM) { 'use strict';\n", include_str!("../../../ui/bridge.js"), "\n", include_str!("../../../ui/webview.js"), "\n;(function() {\n", include_str!("../../../ui/preload.js"), "\n})();\n})");

/// Only the UI's page, in the main frame, ever gets the bridge.
pub use crate::ui::is_ui;
// ── In the page's process ──
thread_local! { static LISTENER: RefCell<Option<(V8Context, V8Value)>> = const { RefCell::new(None) }; }
wrap_v8_handler! { struct Native { frame: Frame, context: V8Context } impl V8Handler {
    fn execute(&self, _name: Option<&CefString>, _object: Option<&mut V8Value>, args: Option<&[Option<V8Value>]>, _ret: Option<&mut Option<V8Value>>, _exc: Option<&mut CefString>) -> i32 {
        let Some(a) = args.and_then(|a| a.first()).and_then(|a| a.as_ref()) else { return 0 };
        if a.is_function() != 0 { LISTENER.with(|l| *l.borrow_mut() = Some((self.context.clone(), a.clone()))); return 1; }
        send(&self.frame, ProcessId::BROWSER, &CefString::from(&a.string_value()));
        1
    }
} }
wrap_render_process_handler! { pub struct Renderer; impl RenderProcessHandler {
    fn on_context_created(&self, _b: Option<&mut Browser>, frame: Option<&mut Frame>, context: Option<&mut V8Context>) {
        let (Some(f), Some(c)) = (frame, context) else { return };
        if f.is_main() == 0 || !is_ui(&text(f.url())) { return; }
        // Developer tools and automation make contexts of their own in the page: the page's calls would end there.
        if f.v8_context().is_some_and(|m| c.is_same(Some(&mut m.clone())) == 0) { return; }
        let (mut made, mut err) = (None, None);
        if c.eval(Some(&s(BRIDGE)), Some(&s("tv://bridge.js")), 0, Some(&mut made), Some(&mut err)) == 0 { eprintln!("[bridge] {}", err.map(|e| text(e.message())).unwrap_or_default()); return; }
        let native = v8_value_create_function(Some(&s("native")), Some(&mut Native::new(f.clone(), c.clone())));
        let platform = v8_value_create_string(Some(&s(tv_core::util::platform())));
        if let Some(m) = made { if m.execute_function_with_context(Some(c), None, Some(&[native, platform])).is_none() { eprintln!("[bridge] failed: {}", m.exception().map(|e| text(e.message())).unwrap_or_default()); } }
    }
    fn on_context_released(&self, _b: Option<&mut Browser>, _f: Option<&mut Frame>, context: Option<&mut V8Context>) {
        LISTENER.with(|l| { let mut l = l.borrow_mut(); if let (Some((c, _)), Some(x)) = (l.as_ref(), context) { if c.is_same(Some(x)) != 0 { *l = None; } } });
    }
    fn on_process_message_received(&self, _b: Option<&mut Browser>, _f: Option<&mut Frame>, _from: ProcessId, m: Option<&mut ProcessMessage>) -> i32 {
        let Some(m) = m else { return 0 };
        let name = text(m.name());
        if name == TRIM { crate::give_back(); return 1; }
        let Some(t) = m.argument_list().filter(|_| name == MESSAGE).map(|a| a.string(0)) else { return 0 };
        let Some((c, f)) = LISTENER.with(|l| l.borrow().clone()) else { return 1 };
        if c.enter() == 0 { return 1; }
        let arg = v8_value_create_string(Some(&CefString::from(&t)));
        f.execute_function(None, Some(&[arg]));
        c.exit();
        1
    }
} }
fn send(f: &Frame, to: ProcessId, t: &CefString) {
    let Some(mut m) = process_message_create(Some(&s(MESSAGE))) else { return };
    if let Some(a) = m.argument_list() { a.set_string(0, Some(t)); }
    f.send_process_message(to, Some(&mut m));
}

// ── In this process ──
/// This process and the page's give back what they have freed. For quiet moments.
pub fn trim() {
    std::thread::spawn(crate::give_back);
    if let (Some(f), Some(mut m)) = (crate::window::ui_frame(), process_message_create(Some(&s(TRIM)))) { f.send_process_message(ProcessId::RENDERER, Some(&mut m)); }
}
static OUT: Mutex<String> = Mutex::new(String::new());
/// One entry of the page's queue: ["v", channel, value], ["r", call, value] or ["e", call, message].
fn queue(entry: std::fmt::Arguments) {
    let first = { let mut o = OUT.lock().unwrap(); let first = o.is_empty(); o.push(if first { '[' } else { ',' }); let _ = std::fmt::Write::write_fmt(&mut *o, entry); first };
    if first { on_ui(flush); } // all that is queued until then goes in one message
}
fn flush() {
    let mut t = std::mem::take(&mut *OUT.lock().unwrap());
    t.push(']');
    if let Some(f) = crate::window::ui_frame() { send(&f, ProcessId::RENDERER, &s(&t)); }
}
pub fn emit(channel: &str, json: &str) { queue(format_args!("[\"v\",\"{channel}\",{json}]")); }
/// An event with more than one argument; `json` is their array.
pub fn emit_all(channel: &str, json: &str) { queue(format_args!("[\"v\",\"{channel}\",{json},1]")); }
pub fn answer(id: u64, r: Res<String>) { match r { Ok(v) => queue(format_args!("[\"r\",{id},{v}]")), Err(e) => queue(format_args!("[\"e\",{id},{}]", serde_json::json!(e))) } }
pub fn reset() { OUT.lock().unwrap().clear(); }

#[derive(Deserialize)]
struct Call { i: Option<u64>, c: String, a: Vec<Box<RawValue>> }
/// A message from the page. True when it was one.
pub fn received(b: Option<&mut Browser>, frame: Option<&mut Frame>, m: Option<&mut ProcessMessage>) -> bool {
    let Some(t) = m.filter(|m| text(m.name()) == MESSAGE).and_then(|m| m.argument_list()).map(|a| text(a.string(0))) else { return false };
    if b.is_none_or(|b| b.identifier() != crate::window::ID.load(std::sync::atomic::Ordering::SeqCst)) || !frame.is_some_and(|f| f.is_main() != 0 && is_ui(&text(f.url()))) { return true; }
    let Ok(c) = serde_json::from_str::<Call>(&t) else { return true };
    // What concerns the window is done here and now, on its own thread.
    if let Some(done) = crate::window::call(&c.c, &c.a, c.i) { if let (Some(id), Some(r)) = (c.i, done) { answer(id, r.map(|v| v.to_string())); } return true; }
    let id = c.i;
    let name = c.c.clone();
    tv_core::api::handle(c.c, c.a, Box::new(move |r| match id { Some(id) => answer(id, r), None => if let Err(e) = r { eprintln!("[{name}] {e}"); } }));
    true
}
