//! Web pages for the native window. It starts this program for the first page and ends it after the last one.
//! There is no window here: each page is drawn into shared memory, and the native window copies it to its place.
//! Both talk in lines of JSON over the socket that is this program's standard input.
#![cfg_attr(windows, windows_subsystem = "windows")]
#[path = "../../app/src/util.rs"]
#[allow(dead_code)]
mod util;
#[path = "../../app/src/os.rs"]
mod os;
mod memory;
#[path = "../../native/src/sound.rs"]
mod sound;
use memory::Memory;
use cef::{args::Args, rc::*, *};
#[cfg(windows)] use sys::MSG as Event; #[cfg(not(windows))] use sys::XEvent as Event;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::{atomic::{AtomicU32, Ordering::*}, Mutex, OnceLock};
use util::*;

static WINDOW: OnceLock<Mutex<Box<dyn Write + Send>>> = OnceLock::new();
static FROM: Mutex<Option<Box<dyn Read + Send>>> = Mutex::new(None);
fn say(mut v: Value, id: &str) { v["page"] = id.into(); let mut t = v.to_string(); t.push('\n'); if let Some(w) = WINDOW.get() { let _ = w.lock().unwrap().write_all(t.as_bytes()); } }

/// A picture both programs see: a lock, then its pixels.
struct Picture { mem: Memory, w: i32, h: i32 }
const HEAD: usize = 64;
impl Picture {
    fn new(w: i32, h: i32) -> Option<Picture> { Some(Picture { mem: Memory::new(HEAD + (w * h * 4) as usize)?, w, h }) }
    /// Copy parts of `from` (`w` × `h`) to (`x`, `y`).
    fn put(&self, from: *const u8, w: i32, h: i32, x: i32, y: i32, parts: &[Rect]) {
        let lock = unsafe { &*self.mem.at.cast::<AtomicU32>() };
        for _ in 0..2000 { if lock.compare_exchange(0, 1, Acquire, Relaxed).is_ok() { break; } std::thread::yield_now(); } // a window that died while reading must not stop us
        for r in parts {
            let (a, b) = (r.x.max(0).max(-x), (r.x + r.width).min(w).min(self.w - x));
            if a >= b { continue; }
            for l in r.y.max(0).max(-y)..(r.y + r.height).min(h).min(self.h - y) {
                unsafe { std::ptr::copy_nonoverlapping(from.add(((l * w + a) * 4) as usize), self.mem.at.add(HEAD + (((l + y) * self.w + a + x) * 4) as usize), ((b - a) * 4) as usize); }
            }
        }
        lock.store(0, Release);
    }
}

#[derive(Default)]
struct Page { /** How often its size changed. */ sizes: u32, /** Listens to its players, once it made a sound. */ ear: Option<Ear>, /** Where the right button went down on the screen (on X11: in the window), when the engine may show its menu for it; and where that menu is. */ own: Option<(i32, i32, std::time::Instant)>, own_at: Option<(i32, i32)>, take: u64, cut: bool, closing: bool, of: Option<String>, spot: Option<(i32, i32)>, n: u64, /** How often it went out of sight. */ hid: u32, find: Option<(String, bool)>, browser: Option<Browser>, w: i32, h: i32, k: f32, shown: bool, focus: bool, /** It has a window of its own in the app's window: then the mouse, the keys and what it draws are its own affair. */ direct: bool, /** The keys that are the app's also in there: the held ones, and which. */ keys: Vec<(u32, String)>, zoom: f64, pic: Option<Picture>, old: VecDeque<Picture>, menu: Option<Rect>, menu_px: (Vec<u8>, i32, i32), watch: Option<Registration>, waiting: Vec<Value> }
thread_local! { static PAGES: RefCell<HashMap<String, Page>> = RefCell::default(); static OVER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
fn with<R>(id: &str, f: impl FnOnce(&mut Page) -> R) -> Option<R> { PAGES.with(|p| p.borrow_mut().get_mut(id).map(f)) }
fn browser(id: &str) -> Option<Browser> { with(id, |p| p.browser.clone())? }
fn size(v: &Value, p: &mut Page) { let n = |k: &str| v[k].as_f64(); if let (Some(w), Some(h)) = (n("w"), n("h")) { (p.w, p.h) = ((w as i32).max(1), (h as i32).max(1)); } if let Some(k) = n("k") { p.k = k as f32; } }

fn op_none() -> DragOperationsMask { sys::cef_drag_operations_mask_t::DRAG_OPERATION_NONE.into() }
fn op_copy() -> DragOperationsMask { sys::cef_drag_operations_mask_t::DRAG_OPERATION_COPY.into() }
// ── Dragging inside a page, and files dropped on it ──
thread_local! { static DRAG: RefCell<Option<(String, DragOperationsMask, DragOperationsMask)>> = const { RefCell::new(None) }; static COPIED: RefCell<Option<Picture>> = const { RefCell::new(None) }; }
fn dragging(id: &str) -> Option<(DragOperationsMask, DragOperationsMask)> { DRAG.with(|d| d.borrow().as_ref().filter(|d| d.0 == id).map(|d| (d.1.clone(), d.2.clone()))) }
fn drag_ends(id: &str, h: &BrowserHost, at: MouseEvent, drop: bool) {
    let Some((_, op)) = dragging(id) else { return };
    let none = op == op_none();
    DRAG.with(|d| *d.borrow_mut() = None);
    if drop && !none { h.drag_target_drop(Some(&at)); } else { h.drag_target_drag_leave(); }
    h.drag_source_ended_at(at.x, at.y, if drop { op } else { op_none() }); h.drag_source_system_drag_ended();
    say(json!({ "is": "cursor", "cursor": 0 }), id);
}
fn dropped(id: String, h: BrowserHost, paths: Vec<String>, at: MouseEvent) {
    let Some(mut d) = drag_data_create() else { return };
    for p in &paths { d.add_file(Some(&s(p)), Some(&s(p.rsplit(if cfg!(windows) { ['/', '\\'] } else { ['/'; 2] }).next().unwrap_or(p)))); }
    h.drag_target_drag_enter(Some(&mut d), Some(&at), op_copy()); h.drag_target_drag_over(Some(&at), op_copy());
    // The page says in its own time whether it takes them.
    util::later(80, move || { h.drag_target_drag_over(Some(&at), op_copy()); util::later(80, move || { if with(&id, |_| ()).is_some() { h.drag_target_drop(Some(&at)); } }); });
}

/// Without an X display Chromium draws every page at a scale of 1. There the page's zoom does it.
fn flat() -> bool { static F: OnceLock<bool> = OnceLock::new(); *F.get_or_init(|| std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty())) }
/// The scale Chromium gets, and the part left to the zoom.
fn scales(k: f32) -> (f32, f64) { if flat() { (1.0, (k as f64).ln() / 1.2f64.ln()) } else { (k, 0.0) } }
/// The window that shows the pages: the engine's own right-click menu needs to know whose it is. 0: it can't be had there (Wayland), or not by its number.
fn host() -> usize { static H: OnceLock<usize> = OnceLock::new(); *H.get_or_init(|| std::env::var("TERMINALVIBE_WINDOW").ok().and_then(|n| n.parse().ok()).unwrap_or(0)) }
fn windowless() -> WindowInfo {
    #[cfg(windows)] let h = sys::HWND(host() as _); #[cfg(not(windows))] let h = host() as _;
    WindowInfo::default().set_as_windowless(h)
}
/// A page with a window of its own, in this one of the app's.
fn inside(at: u64, w: i32, h: i32) -> WindowInfo {
    #[cfg(windows)] let p = sys::HWND(at as usize as _); #[cfg(not(windows))] let p = at as _;
    WindowInfo { runtime_style: RuntimeStyle::ALLOY, ..WindowInfo::default().set_as_child(p, &Rect { x: 0, y: 0, width: w.max(1), height: h.max(1) }) }
}
/// The app's window that waits for a page that a page opens. 0: none, pages have no windows.
static SPARE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn direct(id: &str) -> bool { with(id, |p| p.direct) == Some(true) }
#[cfg(windows)] fn number(h: &BrowserHost) -> u64 { h.window_handle().0 as usize as u64 } #[cfg(not(windows))] fn number(h: &BrowserHost) -> u64 { h.window_handle() as u64 }
fn settings(bg: u32) -> BrowserSettings { BrowserSettings { windowless_frame_rate: 60, background_color: bg, ..Default::default() } }
/// What the window says about a page.
fn told(v: Value) {
    let (what, id) = (v["do"].as_str().unwrap_or("").to_owned(), v["page"].as_str().unwrap_or("").to_owned());
    let word = |k: &str| v[k].as_str().unwrap_or("").to_owned();
    match &*what {
        "end" => return end(),
        "spare" => return SPARE.store(v["win"].as_u64().unwrap_or(0), Relaxed),
        "open" | "tools" => {
            if v["apart"] == true { // in a window of its own, or closed again
                if let Some(h) = browser(&word("of")).and_then(|b| b.host()) { if h.has_dev_tools() != 0 { h.close_dev_tools(); } else { h.show_dev_tools(None, None, None, None); } }
                return;
            }
            if what == "tools" && with(&id, |_| ()).is_some() { if let Some(x) = v["x"].as_i64() { inspect(&word("of"), x as i32, v["y"].as_i64().unwrap_or(0) as i32); } return; }
            let at = v["win"].as_u64().unwrap_or(0); let mut p = Page { shown: true, k: 1.0, direct: at != 0, ..Default::default() }; size(&v, &mut p); let how = if at != 0 { inside(at, p.w, p.h) } else { windowless() };
            PAGES.with(|l| l.borrow_mut().insert(id.clone(), p));
            let mut c = PageClient::new(id.clone());
            if what == "open" { if browser_host_create_browser(Some(&how), Some(&mut c), Some(&s(&word("url"))), Some(&settings(0xffff_ffff)), None, None) == 0 { say(json!({ "is": "closed" }), &id); } return; }
            tools(&id, &word("of"), v["x"].as_i64().map(|x| (x as i32, v["y"].as_i64().unwrap_or(0) as i32)), &mut c, how);
            return;
        }
        _ => {}
    }
    let Some(b) = browser(&id) else { with(&id, |p| p.waiting.push(v)); return };
    let Some(h) = b.host() else { return };
    let frame = || b.focused_frame().or(b.main_frame());
    let n = |k: &str| v[k].as_f64().unwrap_or(0.0) as i32;
    let k = with(&id, |p| p.k / scales(p.k).0).unwrap_or(1.0);
    if std::env::var_os("TV_WEB_TRACE").is_some() && matches!(&*what, "press" | "focus") { eprintln!("[order] {v}"); }
    let own = direct(&id);
    if own { match &*what {
        "size" => { with(&id, |p| size(&v, p)); return; }
        "show" => { with(&id, |p| p.shown = v["on"] == true); if v["on"] != true { rests(id); } return; }
        "keys" => { let l = v["l"].as_array().into_iter().flatten().filter_map(|k| Some((k[0].as_u64()? as u32, k[1].as_str()?.to_owned()))).collect(); with(&id, |p| p.keys = l); return; }
        // Its window hears of the mouse and the keys here by itself, but not of a phone's fingers.
        "move" | "press" | "wheel" | "key" | "type" if v["far"] == true => return far(&id, &what, &v, k as f64),
        "move" | "press" | "wheel" | "key" | "unmenu" => return,
        _ => {}
    } }
    let mouse = || MouseEvent { x: (n("x") as f32 * k) as i32, y: (n("y") as f32 * k) as i32, modifiers: n("m") as u32 };
    match &*what {
        "size" => { let k = with(&id, |p| { let k = p.k; size(&v, p); k != p.k }); if k == Some(true) { h.notify_screen_info_changed(); if flat() { h.set_zoom_level(with(&id, |p| p.zoom + scales(p.k).1).unwrap_or(0.0)); } } h.was_resized(); if !direct(&id) { fits(id.clone(), 0); } }
        "show" => { let on = v["on"] == true; if !on { rests(id.clone()); } if with(&id, |p| std::mem::replace(&mut p.shown, on)) != Some(on) { h.was_hidden((!on).into()); if on { h.invalidate(PaintElementType::VIEW); } } }
        "focus" => { let on = v["on"] == true; with(&id, |p| p.focus = on); h.set_focus(on.into()); }
        // The engine's menu goes when the page loses the keyboard; that comes back at once.
        "unmenu" => if with(&id, |p| p.own_at).flatten().is_some() { h.set_focus(0); if with(&id, |p| p.focus) == Some(true) { h.set_focus(1); } },
        "close" => { with(&id, |p| { p.closing = true; p.watch = None; }); h.close_browser(1); }
        "go" => if let Some(f) = b.main_frame() { f.load_url(Some(&s(&word("url")))); },
        "back" => b.go_back(), "forward" => b.go_forward(), "reload" => b.reload(), "fresh" => b.reload_ignore_cache(), "stop" => b.stop_load(), "unfill" => if h.is_fullscreen() != 0 { h.exit_fullscreen(1); },
        "undo" => { frame().map(|f| f.undo()); } "redo" => { frame().map(|f| f.redo()); } "cut" => { frame().map(|f| f.cut()); } "copy" => { frame().map(|f| f.copy()); } "paste" => { frame().map(|f| f.paste()); } "all" => { frame().map(|f| f.select_all()); }
        // On Wayland only the window with the keyboard may use the clipboard, and that is not ours: it puts the text there.
        "take" => { let n = order(&id, "Runtime.evaluate", json!({ "returnByValue": true, "expression": "(() => { let e = document.activeElement; while (e?.shadowRoot?.activeElement) e = e.shadowRoot.activeElement; return typeof e?.value === 'string' && e.selectionStart != null && e.type !== 'password' ? e.value.slice(e.selectionStart, e.selectionEnd) : String(getSelection()); })()" })); with(&id, |p| (p.take, p.cut) = (n, v["cut"] == true)); }
        "word" => h.replace_misspelling(Some(&s(&word("text")))),
        "move" if dragging(&id).is_some() => { let (all, _) = dragging(&id).unwrap(); h.drag_target_drag_over(Some(&mouse()), all); }
        "press" if v["up"] == true && n("b") == 0 && dragging(&id).is_some() => { drag_ends(&id, &h, mouse(), true); h.send_mouse_click_event(Some(&mouse()), MouseButtonType::LEFT, 1, 1); }
        "key" if n("vk") == 27 && dragging(&id).is_some() => if v["up"] != true { drag_ends(&id, &h, MouseEvent::default(), false); },
        // Its window has the engine's own ways for that, but the files came to the app's.
        "drop" if own => { let (x, y) = (n("x"), n("y")); let files: Vec<&str> = v["files"].as_array().into_iter().flatten().filter_map(|f| f.as_str()).collect(); for t in ["dragEnter", "dragOver", "drop"] { order(&id, "Input.dispatchDragEvent", json!({ "type": t, "x": x, "y": y, "data": { "items": [], "files": files, "dragOperationsMask": 1 } })); } }
        "drop" => dropped(id, h, v["files"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(str::to_owned)).collect(), mouse()),
        "image" => h.download_image(Some(&s(&word("src"))), 0, 0, 0, Some(&mut CopyImage::new(id))),
        "move" => h.send_mouse_move_event(Some(&mouse()), (v["out"] == true).into()),
        "press" if v["own"].is_array() && host() != 0 => { let at = |i: usize| v["own"][i].as_i64().unwrap_or(0) as i32; with(&id, |p| p.own = Some((at(0), at(1), std::time::Instant::now()))); h.send_mouse_click_event(Some(&mouse()), MouseButtonType::RIGHT, 0, n("n").max(1)); }
        "press" => h.send_mouse_click_event(Some(&mouse()), match n("b") { 1 => MouseButtonType::MIDDLE, 2 => MouseButtonType::RIGHT, _ => MouseButtonType::LEFT }, (v["up"] == true).into(), n("n").max(1)),
        // With Ctrl the page gets it first, as in any browser: a map or a drawing zooms itself. What the page leaves is the engine's to zoom with, and the window hears of it.
        "wheel" if n("m") & 4 != 0 => {
            h.send_mouse_wheel_event(Some(&mouse()), n("dx"), n("dy"));
            for ms in [40, 120, 400] { let (h, id) = (h.clone(), id.clone()); util::later(ms, move || { let l = h.zoom_level() - with(&id, |p| scales(p.k).1).unwrap_or(0.0); if with(&id, |p| !p.closing && (std::mem::replace(&mut p.zoom, l) - l).abs() > 0.001) == Some(true) { say(json!({ "is": "zoomed", "level": l }), &id); } }); }
        }
        "wheel" => h.send_mouse_wheel_event(Some(&mouse()), n("dx"), n("dy")),
        "key" => {
            let (text, vk) = (word("text"), n("vk"));
            let e = |type_, c: u16, k| KeyEvent { type_, modifiers: n("m") as u32, windows_key_code: k, native_key_code: n("code"), character: c, unmodified_character: c, ..Default::default() };
            let c = text.encode_utf16().next().unwrap_or(0);
            if v["up"] == true { h.send_key_event(Some(&e(KeyEventType::KEYUP, c, vk))); return; }
            h.send_key_event(Some(&e(KeyEventType::RAWKEYDOWN, c, vk)));
            for c in text.encode_utf16() { h.send_key_event(Some(&e(KeyEventType::CHAR, c, c.into()))); }
        }
        "type" => h.ime_commit_text(Some(&s(&word("text"))), Some(&Range { from: u32::MAX, to: u32::MAX }), 0),
        "find" => if word("text").is_empty() { h.stop_finding(1); } else { if v["next"] != true { let t = word("text"); with(&id, |p| p.find = Some((t, v["back"] != true))); } h.find(Some(&s(&word("text"))), (v["back"] != true).into(), 0, (v["next"] == true).into()); },
        "zoom" => { let z = v["level"].as_f64().unwrap_or(0.0); with(&id, |p| p.zoom = z); h.set_zoom_level(z + with(&id, |p| scales(p.k).1).unwrap_or(0.0)); }
        "mute" => h.set_audio_muted((v["on"] == true).into()),
        "said" => { let mut l = SAYING.lock().unwrap(); if let Some(i) = l.iter().position(|a| v["n"] == a.0) { let c = l.remove(i).2; drop(l); c.cont((v["ok"] == true).into(), Some(&s(&word("text")))); } }
        "offer" => { let mut l = OFFERS.lock().unwrap(); l.retain(|o| o.0 != id); let f: Vec<String> = v["files"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(str::to_owned)).collect(); if !f.is_empty() { l.push((id.to_owned(), f)); } }
        "answer" => { let mut l = ASKED.lock().unwrap(); if let Some(i) = l.iter().position(|a| v["n"] == a.0) { let (_, what, c) = l.remove(i); drop(l); if v["ok"] == true { c.cont(what); } else { c.cancel(); } } }
        "cdp" => {
            let mut v = v; let m = &mut v["send"];
            // Where the page's zoom makes up for the screen's scale, places in it are further apart.
            if flat() && matches!(m["method"].as_str(), Some("Input.dispatchMouseEvent" | "Input.dispatchDragEvent")) { let k = with(&id, |p| p.k).unwrap_or(1.0) as f64; for c in ["x", "y", "deltaX", "deltaY"] { if let Some(n) = m["params"][c].as_f64() { m["params"][c] = json!(n * k); } } }
            watch(&id, &h); h.send_dev_tools_message(Some(m.to_string().as_bytes()));
        }
        _ => {}
    }
}
/// What a phone does in a page that has a window of its own: the engine takes that for a mouse and a keyboard. `k`: how much further apart places are there.
fn far(id: &str, what: &str, v: &Value, k: f64) {
    let n = |c: &str| v[c].as_f64().unwrap_or(0.0); let m = v["m"].as_i64().unwrap_or(0); let bit = |b: i64| m >> b & 1; let up = v["up"] == true;
    let mods = bit(3) | bit(2) << 1 | bit(7) << 2 | bit(1) << 3; let held = bit(4) | bit(6) << 1 | bit(5) << 2; let (x, y) = (n("x") * k, n("y") * k);
    match what {
        "type" => { order(id, "Input.insertText", json!({ "text": v["text"] })); }
        "move" => { let (x, y) = if v["out"] == true { (-1.0, -1.0) } else { (x, y) }; order(id, "Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": x, "y": y, "modifiers": mods, "buttons": held, "button": if held & 1 != 0 { "left" } else if held & 2 != 0 { "right" } else if held & 4 != 0 { "middle" } else { "none" } })); }
        "press" => { order(id, "Input.dispatchMouseEvent", json!({ "type": if up { "mouseReleased" } else { "mousePressed" }, "x": x, "y": y, "modifiers": mods, "buttons": held, "button": match n("b") as i32 { 1 => "middle", 2 => "right", _ => "left" }, "clickCount": n("n").max(1.0) as i32 })); }
        "wheel" => { order(id, "Input.dispatchMouseEvent", json!({ "type": "mouseWheel", "x": x, "y": y, "modifiers": mods, "deltaX": -n("dx") * k, "deltaY": -n("dy") * k })); }
        _ => {
            let t = v["text"].as_str().unwrap_or(""); let mut e = json!({ "type": if up { "keyUp" } else if t.is_empty() { "rawKeyDown" } else { "keyDown" }, "modifiers": mods, "windowsVirtualKeyCode": v["vk"], "nativeVirtualKeyCode": v["vk"], "key": v["key"], "code": v["name"], "autoRepeat": bit(13) == 1, "isKeypad": bit(9) == 1 });
            if !up && !t.is_empty() { e["text"] = json!(t); e["unmodifiedText"] = json!(t); } order(id, "Input.dispatchKeyEvent", e);
        }
    }
}
/// Whatever holds the end up: it must not stay behind and take memory.
fn over_soon() {
    static ONE: std::sync::Once = std::sync::Once::new();
    ONE.call_once(|| { std::thread::spawn(|| { std::thread::sleep(std::time::Duration::from_secs(6)); #[cfg(unix)] unsafe { libc::_exit(0) } #[cfg(windows)] unsafe { use windows_sys::Win32::System::Threading::*; TerminateProcess(GetCurrentProcess(), 0); } }); });
}
fn end() {
    if OVER.with(|o| o.replace(true)) { return; }
    over_soon();
    PAGES.with(|p| p.borrow_mut().retain(|_, p| p.browser.is_some())); PAGES.with(|p| for p in p.borrow_mut().values_mut() { p.closing = true; p.watch = None; }); let l: Vec<Browser> = PAGES.with(|p| p.borrow().values().filter_map(|p| p.browser.clone()).collect()); if l.is_empty() { quit_message_loop(); } for b in l { if let Some(h) = b.host() { h.close_browser(1); } } }

// ── Developer tools ──
// Their page is Chromium's own, shown like any other. It is made for a connection over the network; it gets one that
// goes through here instead, so nothing listens where other programs could reach the page.
/// Numbers from here on belong to the window's commands, those below to the developer tools.
const OWN: u64 = 1_000_000_000;
const LINK: &str = r#"(() => { let open; class Line extends EventTarget {
  constructor() { super(); this.readyState = 0; open = this; setTimeout(() => { this.readyState = 1; this.tell(new Event('open')); }); }
  tell(e) { this['on' + e.type]?.(e); this.dispatchEvent(e); }
  send(t) { __tvSend(t); }
  close() { this.readyState = 3; this.tell(new CloseEvent('close')); }
}
Object.assign(Line, { CONNECTING: 0, OPEN: 1, CLOSING: 2, CLOSED: 3 });
window.WebSocket = Line; window.__tvGot = t => open?.tell(new MessageEvent('message', { data: t })); })()"#;
fn watch(id: &str, h: &BrowserHost) { if with(id, |p| p.watch.is_none()) == Some(true) { let r = h.add_dev_tools_message_observer(Some(&mut Answers::new(id.into()))); with(id, |p| p.watch = r); } }
/// A page nobody has seen for a while: it keeps all it is and does, but not what it only has to be quick on the screen.
fn rests(id: String) { let n = with(&id, |p| { p.hid += 1; p.hid }); util::later(30_000, move || if with(&id, |p| (!p.shown && !p.closing).then_some(p.hid)).flatten() == n && n.is_some() { order(&id, "Memory.simulatePressureNotification", json!({ "level": "critical" })); order(&id, "HeapProfiler.collectGarbage", json!({})); }); }
fn order(id: &str, method: &str, params: Value) -> u64 {
    if with(id, |p| p.closing) != Some(false) { return 0; }
    let (Some(h), Some(n)) = (browser(id).and_then(|b| b.host()), with(id, |p| { p.n += 1; OWN * 2 + p.n % 100_000_000 })) else { return 0 };
    watch(id, &h); h.send_dev_tools_message(Some(json!({ "id": n, "method": method, "params": params }).to_string().as_bytes())); n
}
fn tools(id: &str, of: &str, spot: Option<(i32, i32)>, c: &mut Client, how: WindowInfo) {
    with(id, |p| (p.of, p.spot) = (Some(of.into()), spot));
    if browser_host_create_browser(Some(&how), Some(c), Some(&s("about:blank")), Some(&settings(0xffff_ffff)), None, None) == 0 { say(json!({ "is": "closed" }), id); }
}
/// Which tab's developer tools show this page's messages.
fn tools_of(id: &str) -> Option<String> { PAGES.with(|l| l.borrow().iter().find(|(_, p)| p.of.as_deref() == Some(id)).map(|p| p.0.clone())) }
fn inspect(id: &str, x: i32, y: i32) { let n = order(id, "DOM.getNodeForLocation", json!({ "x": x, "y": y, "includeUserAgentShadowDOM": false })); with(id, |p| p.spot = Some((n as i32, -1))); }
fn deliver(tools: &str, v: &Value) { order(tools, "Runtime.evaluate", json!({ "expression": format!("__tvGot({})", Value::String(v.to_string())), "silent": true })); }
/// Developer tools gone: the page runs on, also when it was stopped at a line.
fn untooled(of: &str) { for (m, p) in [("Debugger.disable", json!({})), ("Overlay.disable", json!({})), ("Target.setAutoAttach", json!({ "autoAttach": false, "waitForDebuggerOnStart": false, "flatten": true })), ("Emulation.clearDeviceMetricsOverride", json!({})), ("Network.disable", json!({})), ("CSS.disable", json!({})), ("DOM.disable", json!({})), ("Runtime.disable", json!({}))] { order(of, m, p); } }
fn message(id: &str, v: Value) {
    if std::env::var_os("TV_WEB_TRACE").is_some() { eprintln!("[cdp] {} {}", id, v.to_string().chars().take(220).collect::<String>()); }
    if ear(id, &v) { return; }
    let n = v["id"].as_u64();
    if let Some(of) = with(id, |p| p.of.clone()).flatten() {
        if v["method"] == "Runtime.bindingCalled" && v["params"]["name"] == "__tvSend" {
            let t = v["params"]["payload"].as_str().unwrap_or("");
            if let Some(h) = browser(&of).filter(|_| with(&of, |p| p.closing) == Some(false)).and_then(|b| b.host()) { watch(&of, &h); h.send_dev_tools_message(Some(t.as_bytes())); }
            // The last thing the tools ask for before they are ready to show an element.
            if t.contains("\"Overlay.setShowViewportSizeOnResize\"") { if let Some((x, y)) = with(id, |p| p.spot.take()).flatten() { inspect(&of, x, y); } }
        }
        if v["result"]["identifier"].is_string() { if let Some(f) = browser(id).and_then(|b| b.main_frame()) { f.load_url(Some(&s("devtools://devtools/bundled/devtools_app.html?ws=page"))); } }
        return;
    }
    if n.is_some() && with(id, |p| p.take) == n { if let Some(t) = v["result"]["result"]["value"].as_str().filter(|t| !t.is_empty()) { say(json!({ "is": "taken", "text": t }), id); } if with(id, |p| std::mem::take(&mut p.cut)) == Some(true) { if let Some(f) = browser(id).and_then(|b| b.focused_frame()) { f.cut(); } } return; }
    let tools = tools_of(id);
    if n.is_some_and(|n| n >= OWN * 2) {
        if let (Some(t), Some(node)) = (tools, v["result"]["backendNodeId"].as_i64()) { if with(id, |p| p.spot == Some((n.unwrap() as i32, -1))) == Some(true) { deliver(&t, &json!({ "method": "Overlay.inspectNodeRequested", "params": { "backendNodeId": node } })); } }
        return;
    }
    match tools { Some(t) if n.is_none_or(|n| n < OWN) => deliver(&t, &v), _ => say(json!({ "is": "cdp", "got": v }), id) }
}

wrap_dev_tools_message_observer! { struct Answers { id: String } impl DevToolsMessageObserver {
    fn on_dev_tools_message(&self, _b: Option<&mut Browser>, m: Option<&[u8]>) -> i32 { if let Some(v) = m.and_then(|m| serde_json::from_slice::<Value>(m).ok()) { let id = self.id.clone(); on_ui(move || message(&id, v)); } 1 }
} }
wrap_client! { struct PageClient { id: String } impl Client {
    fn render_handler(&self) -> Option<RenderHandler> { Some(Draw::new(self.id.clone())) }
    fn life_span_handler(&self) -> Option<LifeSpanHandler> { Some(Life::new(self.id.clone())) }
    fn load_handler(&self) -> Option<LoadHandler> { Some(Load::new(self.id.clone())) }
    fn display_handler(&self) -> Option<DisplayHandler> { Some(Display_::new(self.id.clone())) }
    fn find_handler(&self) -> Option<FindHandler> { Some(Found::new(self.id.clone())) }
    fn focus_handler(&self) -> Option<FocusHandler> { Some(Focus::new(self.id.clone())) }
    fn keyboard_handler(&self) -> Option<KeyboardHandler> { direct(&self.id).then(|| Keys::new(self.id.clone())) }
    fn context_menu_handler(&self) -> Option<ContextMenuHandler> { Some(Menu::new(self.id.clone())) }
    fn request_handler(&self) -> Option<RequestHandler> { Some(Requests::new(self.id.clone())) }
    fn dialog_handler(&self) -> Option<DialogHandler> { Some(Files::new(self.id.clone())) }
    fn jsdialog_handler(&self) -> Option<JsdialogHandler> { Some(Dialogs::new(self.id.clone())) }
    fn download_handler(&self) -> Option<DownloadHandler> { Some(Downloads::new(self.id.clone())) }
    fn permission_handler(&self) -> Option<PermissionHandler> { Some(Allows::new(self.id.clone())) }
    fn audio_handler(&self) -> Option<AudioHandler> { Some(Sounds::new(self.id.clone())) }
} }
// ── Whether a page makes sound ──
// The engine only tells when it starts (it asks whether somebody wants a copy; with one, nothing would be heard any more). From then on
// the page's players are followed, over a line of their own, until it has been silent for a while.
/// `lines`: its session, and those of frames with a process of their own. `by_itself`: something is heard that is no player's, and `runs`: the page makes it.
#[derive(Default)]
struct Ear { lines: Vec<String>, sound: sound::Sound, by_itself: bool, runs: bool, told: bool, /** How often it was told, and how often a sound started. */ n: u64, m: u64 }
const EAR: u64 = 2_147_000_000; // (No number may be over 2³¹.)
wrap_audio_handler! { struct Sounds { id: String } impl AudioHandler {
    fn audio_parameters(&self, _b: Option<&mut Browser>, _p: Option<&mut AudioParameters>) -> i32 { let id = self.id.clone(); on_ui(move || started(&id)); 0 }
} }
fn raw(id: &str, mut v: Value) { if v["id"] == EAR { static N: AtomicU32 = AtomicU32::new(0); v["id"] = json!(EAR + 10 + (N.fetch_add(1, Relaxed) % 400_000) as u64); } if with(id, |p| p.closing) != Some(false) { return; } if let Some(h) = browser(id).and_then(|b| b.host()) { watch(id, &h); h.send_dev_tools_message(Some(v.to_string().as_bytes())); } }
fn started(id: &str) {
    if with(id, |p| p.closing || p.of.is_some()) != Some(false) { return; }
    let (new, m) = with(id, |p| { let new = p.ear.is_none(); let e = p.ear.get_or_insert_default(); (e.by_itself, e.runs) = (true, false); e.m += 1; (new, e.m) }).unwrap(); hear(id);
    if new { raw(id, json!({ "id": EAR + 1, "method": "Target.getTargetInfo" })); }
    // By now it is known whether a player makes it. If not, and nothing of the page's own runs either, there is only a moment of it.
    for ms in [1200, 3000, 8000] { let id = id.to_owned(); util::later(ms, move || { with(&id, |p| if let Some(e) = p.ear.as_mut().filter(|e| e.m == m) { if e.sound.loud() { e.by_itself = false; } else if ms == 1200 {} else if e.sound.runs() { e.runs = true; } else if ms == 8000 || e.sound.any() { e.by_itself = false; } }); hear(&id); }); }
}
/// Tells the window when it changed.
fn hear(id: &str) {
    let Some(Some((on, n))) = with(id, |p| p.ear.as_mut().and_then(|e| { if e.runs && !e.sound.runs() { (e.runs, e.by_itself) = (false, false); } let on = e.sound.loud() || e.by_itself; (std::mem::replace(&mut e.told, on) != on).then(|| { e.n += 1; (on, e.n) }) })) else { return };
    say(json!({ "is": "sound", "on": on }), id); if on { return; }
    let id = id.to_owned(); util::later(60_000, move || if let Some(Some(l)) = with(&id, |p| p.ear.take_if(|e| e.n == n).map(|e| e.lines)) { if let Some(l) = l.first() { raw(&id, json!({ "id": EAR, "method": "Target.detachFromTarget", "params": { "sessionId": l } })); } });
}
/// What comes over the ear's line, or about it. True when it was.
fn ear(id: &str, v: &Value) -> bool {
    let st = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_owned(); let (line, m, p) = (st(v, "sessionId"), st(v, "method"), &v["params"]);
    let open = |l: String| {
        with(id, |p| if let Some(e) = &mut p.ear { e.lines.push(l.clone()); });
        for (m, p) in [("Page.enable", json!({})), ("Runtime.enable", json!({})), ("Media.enable", json!({})), ("WebAudio.enable", json!({})), ("Runtime.addBinding", json!({ "name": "__tvSound", "executionContextName": "tvsound" })),
            ("Page.addScriptToEvaluateOnNewDocument", json!({ "source": format!("{}__tvSounds((n, live) => __tvSound(n + ' ' + live));", sound::SCRIPT), "worldName": "tvsound", "runImmediately": true })),
            ("Target.setAutoAttach", json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true, "filter": [{ "type": "iframe" }] }))] { raw(id, json!({ "id": EAR, "method": m, "params": p, "sessionId": l })); }
    };
    if v["id"].as_u64().is_some_and(|n| n >= EAR + 10) { return true; }
    if v["id"] == EAR + 1 { raw(id, json!({ "id": EAR + 2, "method": "Target.attachToTarget", "params": { "targetId": v["result"]["targetInfo"]["targetId"], "flatten": true } })); return true; }
    if v["id"] == EAR + 2 { let l = st(&v["result"], "sessionId"); if !l.is_empty() { open(l); } return true; }
    // (Told about the ear itself.)
    if line.is_empty() { return m == "Target.attachedToTarget" && p["targetInfo"]["type"] == "page" && with(id, |p| p.ear.is_some()) == Some(true) || m == "Target.detachedFromTarget" && with(id, |q| q.ear.as_ref().is_some_and(|e| e.lines.first().is_some_and(|l| p["sessionId"] == **l))) == Some(true); }
    if with(id, |p| p.ear.as_ref().is_some_and(|e| e.lines.contains(&line))) != Some(true) { return false; }
    match &*m {
        "Target.attachedToTarget" => open(st(p, "sessionId")),
        "Target.detachedFromTarget" => { let l = st(p, "sessionId"); with(id, |p| if let Some(e) = &mut p.ear { e.lines.retain(|x| *x != l); e.sound.gone(&l); }); }
        "Page.frameNavigated" if p["frame"]["parentId"].is_null() || line != with(id, |p| p.ear.as_ref().and_then(|e| e.lines.first().cloned())).flatten().unwrap_or_default() => { with(id, |p| if let Some(e) = &mut p.ear { e.sound.gone(&line); (e.by_itself, e.runs) = (false, false); }); }
        "Runtime.bindingCalled" => { let t = st(p, "payload"); let mut n = t.split(' ').filter_map(|n| n.parse().ok()); if let (Some(q), Some(l), Some(c)) = (n.next(), n.next(), p["executionContextId"].as_i64()) { with(id, |p| if let Some(e) = &mut p.ear { e.sound.silent(&line, c, q, l); }); } }
        _ => { if with(id, |q| q.ear.as_mut().and_then(|e| e.sound.event(&line, &m, p))).flatten().is_none() { return true; } }
    }
    hear(id); true
}
wrap_download_image_callback! { struct CopyImage { id: String } impl DownloadImageCallback {
    fn on_download_image_finished(&self, _u: Option<&CefString>, _code: i32, i: Option<&mut Image>) {
        let (mut w, mut h) = (0, 0);
        let Some(b) = i.and_then(|i| i.as_bitmap(1.0, ColorType::RGBA_8888, AlphaType::POSTMULTIPLIED, Some(&mut w), Some(&mut h))) else { return say(json!({ "is": "noimage" }), &self.id) };
        let mut px = vec![0u8; b.size()]; b.data(Some(&mut px), 0);
        if px.len() < (w * h * 4) as usize { return; }
        let Some(p) = Picture::new(w, h) else { return };
        p.put(px.as_ptr(), w, h, 0, 0, &[Rect { x: 0, y: 0, width: w, height: h }]);
        say(json!({ "is": "image", "fd": p.mem.number(), "w": w, "h": h }), &self.id);
        COPIED.with(|c| *c.borrow_mut() = Some(p)); // until the next one
    }
} }
wrap_render_handler! { struct Draw { id: String } impl RenderHandler {
    fn start_dragging(&self, b: Option<&mut Browser>, d: Option<&mut DragData>, all: DragOperationsMask, x: i32, y: i32) -> i32 {
        let (Some(h), Some(d)) = (b.and_then(|b| b.host()), d.and_then(|d| ImplDragData::clone(d))) else { return 0 };
        d.reset_file_contents();
        DRAG.with(|g| *g.borrow_mut() = Some((self.id.clone(), all.clone(), op_none())));
        let id = self.id.clone(); let mut d = d;
        util::later(0, move || if dragging(&id).is_some() { h.drag_target_drag_enter(Some(&mut d), Some(&MouseEvent { x, y, modifiers: 0 }), all); });
        1
    }
    fn update_drag_cursor(&self, _b: Option<&mut Browser>, op: DragOperationsMask) {
        let none = op == op_none();
        DRAG.with(|d| if let Some(d) = d.borrow_mut().as_mut() { d.2 = op; });
        say(json!({ "is": "cursor", "cursor": if none { 38 } else { 42 } }), &self.id);
    }
    fn view_rect(&self, _b: Option<&mut Browser>, r: Option<&mut Rect>) { if let Some(r) = r { let (w, h) = with(&self.id, |p| ((p.w as f32 / scales(p.k).0).ceil() as i32, (p.h as f32 / scales(p.k).0).ceil() as i32)).unwrap_or((800, 600)); *r = Rect { x: 0, y: 0, width: w.max(1), height: h.max(1) }; } }
    fn screen_info(&self, _b: Option<&mut Browser>, i: Option<&mut ScreenInfo>) -> i32 {
        let Some(i) = i else { return 0 };
        let (w, h, k) = with(&self.id, |p| ((p.w as f32 / scales(p.k).0).ceil() as i32, (p.h as f32 / scales(p.k).0).ceil() as i32, scales(p.k).0)).unwrap_or((800, 600, 1.0));
        i.device_scale_factor = k; i.depth = 24; i.depth_per_component = 8; i.rect = Rect { x: 0, y: 0, width: w, height: h }; i.available_rect = i.rect.clone();
        1
    }
    fn screen_point(&self, _b: Option<&mut Browser>, x: i32, y: i32, sx: Option<&mut i32>, sy: Option<&mut i32>) -> i32 { if let (Some(a), Some(b)) = (sx, sy) { (*a, *b) = with(&self.id, |p| p.own_at).flatten().unwrap_or((x, y)); } 1 }
    fn on_popup_show(&self, b: Option<&mut Browser>, on: i32) { if on == 0 { with(&self.id, |p| { p.menu = None; p.menu_px = Default::default(); }); if let Some(h) = b.and_then(|b| b.host()) { h.invalidate(PaintElementType::VIEW); } } }
    fn on_popup_size(&self, _b: Option<&mut Browser>, r: Option<&Rect>) { with(&self.id, |p| p.menu = r.map(|r| { let k = scales(p.k).0; Rect { x: (r.x as f32 * k) as i32, y: (r.y as f32 * k) as i32, width: (r.width as f32 * k) as i32, height: (r.height as f32 * k) as i32 } })); }
    fn on_paint(&self, _b: Option<&mut Browser>, kind: PaintElementType, parts: Option<&[Rect]>, px: *const u8, w: i32, h: i32) {
        let id = &self.id;
        let whole = [Rect { x: 0, y: 0, width: w, height: h }];
        if kind == PaintElementType::POPUP {
            let r = with(id, |p| { p.menu_px = (unsafe { std::slice::from_raw_parts(px, (w * h * 4) as usize) }.to_vec(), w, h); let m = p.menu.clone()?; p.pic.as_ref()?.put(px, w, h, m.x, m.y, &whole); Some([m.x, m.y, w, h]) }).flatten();
            if let Some(r) = r { say(json!({ "is": "paint", "parts": [r] }), id); }
            return;
        }
        let new = with(id, |p| {
            let new = p.pic.as_ref().is_none_or(|c| (c.w, c.h) != (w, h));
            if new { if let Some(o) = p.pic.take() { p.old.push_back(o); if p.old.len() > 3 { p.old.pop_front(); } } p.pic = Picture::new(w, h); } // the window may be about to look at the last ones
            let c = p.pic.as_ref()?;
            c.put(px, w, h, 0, 0, if new { &whole } else { parts.unwrap_or(&whole) });
            if let Some(m) = &p.menu { let (b, mw, mh) = &p.menu_px; if !b.is_empty() { c.put(b.as_ptr(), *mw, *mh, m.x, m.y, &[Rect { x: 0, y: 0, width: *mw, height: *mh }]); } }
            Some(new.then(|| c.mem.number()))
        }).flatten();
        match new { None => {} Some(Some(fd)) => say(json!({ "is": "picture", "fd": fd, "w": w, "h": h }), id), Some(None) => { let l: Vec<[i32; 4]> = parts.unwrap_or(&whole).iter().map(|r| [r.x, r.y, r.width, r.height]).collect(); say(json!({ "is": "paint", "parts": l }), id); } }
    }
} }
/// Many sizes in a row, and the engine may leave out the last one: then its picture is asked for again.
fn fits(id: String, n: u32) {
    let Some(at) = with(&id, |p| { if n == 0 { p.sizes += 1; } p.sizes }) else { return };
    util::later(if n == 0 { 120 } else { 300 }, move || {
        let Some((want, got)) = with(&id, |p| (p.sizes == at && p.shown && !p.closing).then(|| ((p.w, p.h), p.pic.as_ref().map(|c| (c.w, c.h))))).flatten() else { return }; let Some(h) = browser(&id).and_then(|b| b.host()) else { return };
        // The first picture in a size can be an empty one.
        if n == 0 { h.invalidate(PaintElementType::VIEW); } if got.is_none_or(|g| (g.0 - want.0).abs() > 2 || (g.1 - want.1).abs() > 2) { h.was_resized(); h.invalidate(PaintElementType::VIEW); if n < 8 { fits(id.clone(), n + 1); } }
    });
}
/// A page with its own window zooms by itself, and tells nobody: it is asked now and then.
fn zooms(id: String) { util::later(500, move || { let Some(h) = browser(&id).and_then(|b| b.host()).filter(|_| with(&id, |p| p.closing) == Some(false)) else { return }; if with(&id, |p| p.shown) == Some(true) { let l = h.zoom_level(); if with(&id, |p| (std::mem::replace(&mut p.zoom, l) - l).abs() > 0.001) == Some(true) { say(json!({ "is": "zoomed", "level": l }), &id); } } zooms(id); }); }
static POPUPS: AtomicU32 = AtomicU32::new(0);
wrap_life_span_handler! { struct Life { id: String } impl LifeSpanHandler {
    fn on_after_created(&self, b: Option<&mut Browser>) {
        let Some(b) = b else { return };
        if OVER.with(|o| o.get()) { if let Some(h) = b.host() { h.close_browser(1); } return; }
        keep_quiet(b);
        let later_ = with(&self.id, |p| { p.browser = Some(b.clone()); std::mem::take(&mut p.waiting) });
        let win = if direct(&self.id) { b.host().map(|h| number(&h)) } else { None }; say(json!({ "is": "ready", "win": win }), &self.id); if win.is_some() { zooms(self.id.clone()); }
        if with(&self.id, |p| p.of.is_some()) == Some(true) {
            order(&self.id, "Page.enable", json!({})); order(&self.id, "Runtime.enable", json!({})); order(&self.id, "Runtime.addBinding", json!({ "name": "__tvSend" }));
            order(&self.id, "Page.addScriptToEvaluateOnNewDocument", json!({ "source": LINK })); // answered: the tools can come
        }
        for v in later_.into_iter().flatten() { told(v); }
    }
    /// A page's new window is a new tab, that still knows who opened it (signing in with another site needs that).
    fn on_before_popup(&self, _b: Option<&mut Browser>, _f: Option<&mut Frame>, _n: i32, url: Option<&CefString>, _name: Option<&CefString>, d: WindowOpenDisposition, _g: i32, _p: Option<&PopupFeatures>, w: Option<&mut WindowInfo>, c: Option<&mut Option<Client>>, st: Option<&mut BrowserSettings>, _e: Option<&mut Option<DictionaryValue>>, _j: Option<&mut i32>) -> i32 {
        let (Some(w), Some(c)) = (w, c) else { return 1 };
        let id = format!("popup-{:x}-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()), POPUPS.fetch_add(1, Relaxed));
        let (pw, ph, k) = with(&self.id, |p| (p.w, p.h, p.k)).unwrap_or((800, 600, 1.0));
        let at = if direct(&self.id) { SPARE.swap(0, Relaxed) } else { 0 };
        PAGES.with(|l| l.borrow_mut().insert(id.clone(), Page { w: pw, h: ph, k, shown: true, direct: at != 0, ..Default::default() }));
        *w = if at != 0 { inside(at, pw, ph) } else { windowless() }; *c = Some(PageClient::new(id.clone())); if let Some(s) = st { *s = settings(0xffff_ffff); }
        say(json!({ "is": "tab", "win": at, "new": id, "url": given(url), "behind": d == WindowOpenDisposition::NEW_BACKGROUND_TAB }), &self.id);
        0
    }
    fn on_before_close(&self, _b: Option<&mut Browser>) {
        let (of, left) = PAGES.with(|l| { let mut l = l.borrow_mut(); let p = l.remove(&self.id); (p.and_then(|p| p.of), l.len()) });
        if let Some(of) = of { on_ui(move || untooled(&of)); }
        say(json!({ "is": "closed" }), &self.id);
        if left == 0 && OVER.with(|o| o.get()) { quit_message_loop(); }
    }
} }
fn main_frame(f: &Option<&mut Frame>) -> bool { f.as_ref().is_some_and(|f| f.is_main() != 0) }
wrap_load_handler! { struct Load { id: String } impl LoadHandler {
    fn on_loading_state_change(&self, b: Option<&mut Browser>, on: i32, back: i32, forward: i32) { let zoom = b.and_then(|b| b.host()).map_or(0.0, |h| h.zoom_level()) - with(&self.id, |p| scales(p.k).1).unwrap_or(0.0); say(json!({ "is": "state", "zoom": zoom, "loading": on != 0, "back": back != 0, "forward": forward != 0 }), &self.id); }
    fn on_load_start(&self, b: Option<&mut Browser>, f: Option<&mut Frame>, _t: TransitionType) { if main_frame(&f) {
        if let (Some((z, focus)), Some(h)) = (with(&self.id, |p| (p.zoom + scales(p.k).1, p.focus)), b.and_then(|b| b.host())) {
            if z != 0.0 { h.set_zoom_level(z); }
            if focus { h.set_focus(1); } // the new page doesn't know it has the keyboard, and would not open its lists
        }
        say(json!({ "is": "went", "url": text(f.unwrap().url()) }), &self.id);
    } }
    fn on_load_error(&self, _b: Option<&mut Browser>, f: Option<&mut Frame>, code: Errorcode, t: Option<&CefString>, url: Option<&CefString>) { let c = *code.as_ref() as i32; if main_frame(&f) && c != -3 { say(json!({ "is": "failed", "code": c, "text": given(t), "url": given(url) }), &self.id); } }
} }
wrap_display_handler! { struct Display_ { id: String } impl DisplayHandler {
    fn on_address_change(&self, _b: Option<&mut Browser>, f: Option<&mut Frame>, url: Option<&CefString>) { if main_frame(&f) { say(json!({ "is": "url", "url": given(url) }), &self.id); } }
    fn on_title_change(&self, _b: Option<&mut Browser>, t: Option<&CefString>) { say(json!({ "is": "title", "title": given(t) }), &self.id); }
    fn on_favicon_urlchange(&self, b: Option<&mut Browser>, l: Option<&mut CefStringList>) {
        let Some(u) = l.and_then(|l| std::mem::take(l).into_iter().next()) else { return };
        if let Some(h) = b.and_then(|b| b.host()) { h.download_image(Some(&s(&u)), 1, 32, 0, Some(&mut Icon::new(self.id.clone()))); }
    }
    fn on_fullscreen_mode_change(&self, _b: Option<&mut Browser>, on: i32) { say(json!({ "is": "full", "on": on != 0 }), &self.id); }
    fn on_tooltip(&self, _b: Option<&mut Browser>, t: Option<&mut CefString>) -> i32 { if direct(&self.id) { return 0; } say(json!({ "is": "tip", "text": t.map(|t| t.to_string()).unwrap_or_default() }), &self.id); 1 }
    fn on_cursor_change(&self, _b: Option<&mut Browser>, _c: sys::cef_cursor_handle_t, t: CursorType, _i: Option<&CursorInfo>) -> i32 { if direct(&self.id) { return 0; } say(json!({ "is": "cursor", "cursor": t.get_raw() }), &self.id); 1 }
    fn on_console_message(&self, _b: Option<&mut Browser>, l: LogSeverity, m: Option<&CefString>, from: Option<&CefString>, n: i32) -> i32 {
        let level = if l == LogSeverity::ERROR || l == LogSeverity::FATAL { "error" } else if l == LogSeverity::WARNING { "warning" } else if l == LogSeverity::VERBOSE { "debug" } else { "info" };
        say(json!({ "is": "console", "level": level, "text": given(m).chars().take(4000).collect::<String>(), "from": given(from), "line": n }), &self.id); 1
    }
} }
wrap_download_image_callback! { struct Icon { id: String } impl DownloadImageCallback {
    fn on_download_image_finished(&self, _u: Option<&CefString>, _code: i32, i: Option<&mut Image>) {
        let (mut w, mut h) = (0, 0);
        let Some(b) = i.and_then(|i| i.as_bitmap(1.0, ColorType::RGBA_8888, AlphaType::POSTMULTIPLIED, Some(&mut w), Some(&mut h))) else { return };
        let mut px = vec![0u8; b.size()]; let n = b.data(Some(&mut px), 0); px.truncate(n);
        if w > 0 && w <= 256 && px.len() >= (w * h * 4) as usize { say(json!({ "is": "icon", "w": w, "h": h, "px": px.iter().map(|b| format!("{b:02x}")).collect::<String>() }), &self.id); }
    }
} }
wrap_find_handler! { struct Found { id: String } impl FindHandler { fn on_find_result(&self, b: Option<&mut Browser>, _n: i32, count: i32, _r: Option<&Rect>, at: i32, last: i32) {
        // The first match is only counted: go to it.
        if last != 0 && count > 0 && at == 0 { if let (Some((t, on)), Some(h)) = (with(&self.id, |p| p.find.take()).flatten(), b.and_then(|b| b.host())) { h.find(Some(&s(&t)), on.into(), 0, 1); return; } }
        say(json!({ "is": "found", "count": count, "at": at }), &self.id); } } }
// Loading a page must not take the keyboard from the terminal the user types in.
wrap_focus_handler! { struct Focus { id: String } impl FocusHandler {
    fn on_set_focus(&self, _b: Option<&mut Browser>, from: FocusSource) -> i32 { (from == FocusSource::NAVIGATION).into() }
    fn on_got_focus(&self, _b: Option<&mut Browser>) { if direct(&self.id) { say(json!({ "is": "focused" }), &self.id); } }
} }
/// Whether a key is the one the app calls so.
fn named(e: &KeyEvent, k: &str) -> bool {
    let vk = match k { "Tab" => 9, "Enter" => 13, "Escape" => 27, "Space" | " " => 32, "PageUp" => 33, "PageDown" => 34, "End" => 35, "Home" => 36, "ArrowLeft" => 37, "ArrowUp" => 38, "ArrowRight" => 39, "ArrowDown" => 40, "Insert" => 45, "Delete" => 46, "Backspace" => 8,
        _ => { let mut c = k.chars(); match (c.next(), c.next()) { (Some(c), None) if c.is_ascii_alphanumeric() => c.to_ascii_uppercase() as i32, (Some(c), None) => return e.unmodified_character as u32 == c as u32 || e.character as u32 == c as u32 || e.windows_key_code == match c { '=' | '+' => 187, '-' | '_' => 189, ',' => 188, '.' => 190, _ => -1 },
            (Some('F'), _) => k[1..].parse::<i32>().map_or(-1, |n| 111 + n), _ => -1 } } };
    e.windows_key_code == vk
}
wrap_keyboard_handler! { struct Keys { id: String } impl KeyboardHandler {
    fn on_pre_key_event(&self, _b: Option<&mut Browser>, e: Option<&KeyEvent>, _o: Option<&mut Event>, _s: Option<&mut i32>) -> i32 {
        let Some(e) = e else { return 0 }; let kind = *e.type_.as_ref(); if kind != sys::cef_key_event_type_t::KEYEVENT_RAWKEYDOWN && kind != sys::cef_key_event_type_t::KEYEVENT_KEYDOWN { return 0; }
        let held = e.modifiers & (2 | 4 | 8 | 128); let Some(k) = with(&self.id, |p| p.keys.iter().find(|k| k.0 == held && named(e, &k.1)).cloned()).flatten() else { return 0 };
        say(json!({ "is": "hotkey", "held": k.0, "key": k.1, "again": e.modifiers & 1 << 13 != 0 }), &self.id); 1
    }
} }
wrap_request_handler! { struct Requests { id: String } impl RequestHandler { fn on_render_process_terminated(&self, _b: Option<&mut Browser>, _s: TerminationStatus, _c: i32, _e: Option<&CefString>) { say(json!({ "is": "gone" }), &self.id); } } }
// ── Files for a page: while an agent works in it, those the person attached; else the system asks ──
static OFFERS: std::sync::Mutex<Vec<(String, Vec<String>)>> = std::sync::Mutex::new(vec![]);
/// Whether a page that takes such files (".pdf", "image/png", "image/*") takes this one.
fn takes(l: &[String], path: &str) -> bool {
    let e = path.rsplit_once('.').map(|e| e.1.to_lowercase()).unwrap_or_default(); let mime = match &*e { "jpg" | "jpeg" => "image/jpeg", "svg" => "image/svg+xml", "png" | "gif" | "webp" | "bmp" | "avif" => return l.is_empty() || l.iter().any(|f| { let f = f.to_lowercase(); f == "image/*" || f == "*/*" || f == format!("image/{e}") || f == format!(".{e}") }), "pdf" => "application/pdf", "json" => "application/json", "zip" => "application/zip", "txt" | "log" | "md" => "text/plain", "csv" => "text/csv", "html" | "htm" => "text/html", "mp4" => "video/mp4", "webm" => "video/webm", "mp3" => "audio/mpeg", "wav" => "audio/wav", "doc" => "application/msword", "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document", "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", _ => "" };
    l.is_empty() || l.iter().any(|f| { let f = f.to_lowercase(); f == "*/*" || f == format!(".{e}") || !mime.is_empty() && (f == mime || f.strip_suffix('*').is_some_and(|f| mime.starts_with(f))) })
}
#[test] fn kinds_of_files() {
    let l = |s: &str| s.split(',').filter(|s| !s.is_empty()).map(str::to_owned).collect::<Vec<_>>(); assert!(takes(&l(""), "/a/b") && takes(&l("image/png,image/jpeg"), "/a/b.PNG") && takes(&l("image/*"), "/a/b.jpg") && takes(&l(".pdf"), "c.pdf") && takes(&l("text/*"), "c.csv"));
    assert!(!takes(&l("image/*"), "/a/list.txt") && !takes(&l(".pdf"), "c.png") && !takes(&l("image/png"), "noend"));
}
wrap_dialog_handler! { struct Files { id: String } impl DialogHandler {
    fn on_file_dialog(&self, _b: Option<&mut Browser>, mode: FileDialogMode, _t: Option<&CefString>, _d: Option<&CefString>, kinds: Option<&mut CefStringList>, _e: Option<&mut CefStringList>, _w: Option<&mut CefStringList>, c: Option<&mut FileDialogCallback>) -> i32 {
        let many = mode == FileDialogMode::OPEN_MULTIPLE; if !many && mode != FileDialogMode::OPEN { return 0; } let kinds: Vec<String> = kinds.map(|k| std::mem::take(k).into_iter().collect()).unwrap_or_default();
        let mut all = OFFERS.lock().unwrap(); let Some((_, l)) = all.iter_mut().find(|o| o.0 == self.id) else { return 0 }; let mut give: Vec<String> = l.iter().filter(|p| takes(&kinds, p)).cloned().collect(); if give.is_empty() { return 0; }
        // One at a time: the next field gets the next one.
        if !many { give.truncate(1); let i = l.iter().position(|p| *p == give[0]).unwrap(); let p = l.remove(i); l.push(p); } drop(all);
        let mut out = CefStringList::new(); for p in &give { out.append(p); } let Some(c) = c else { return 0 }; c.cont(Some(&mut out)); 1
    }
} }
wrap_jsdialog_handler! { struct Dialogs { id: String } impl JsdialogHandler {
    // No "leave this page?".
    fn on_jsdialog(&self, _b: Option<&mut Browser>, o: Option<&CefString>, t: JsdialogType, m: Option<&CefString>, d: Option<&CefString>, c: Option<&mut JsdialogCallback>, hide: Option<&mut i32>) -> i32 {
        let Some(c) = c else { if let Some(h) = hide { *h = 1; } return 0 };
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1); let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst); SAYING.lock().unwrap().push((n, self.id.clone(), c.clone()));
        let w = |t: Option<&CefString>| t.map(|t| t.to_string()).unwrap_or_default(); let kind = if t == JsdialogType::ALERT { "alert" } else if t == JsdialogType::CONFIRM { "confirm" } else { "prompt" };
        say(json!({ "is": "dialog", "n": n, "kind": kind, "text": w(m), "value": w(d), "from": w(o) }), &self.id); 1
    }
    fn on_reset_dialog_state(&self, _b: Option<&mut Browser>) { let mut l = SAYING.lock().unwrap(); let n = l.len(); l.retain(|a| a.1 != self.id); if l.len() != n { drop(l); say(json!({ "is": "dialog-gone" }), &self.id); } }
    fn on_before_unload_dialog(&self, _b: Option<&mut Browser>, _m: Option<&CefString>, _r: i32, c: Option<&mut JsdialogCallback>) -> i32 { if let Some(c) = c { c.cont(1, None); } 1 }
} }
const MINE: i32 = 26500; const LINK_TAB: i32 = MINE; const LINK_OUT: i32 = MINE + 1; const LINK_COPY: i32 = MINE + 2; const PIC_TAB: i32 = MINE + 3; const PIC_COPY: i32 = MINE + 4; const PIC_LINK: i32 = MINE + 5; const FIND: i32 = MINE + 6; const INSPECT: i32 = MINE + 7; const SOURCE: i32 = MINE + 8; const PRINT: i32 = MINE + 9;
/// What the engine's menu gets on top of its own.
fn more(m: &MenuModel, p: &ContextMenuParams, tools: bool) {
    let (link, src) = (text(p.link_url()), text(p.source_url())); let web = |u: &str| { let u = u.to_ascii_lowercase(); u.starts_with("http://") || u.starts_with("https://") }; let id = |i: MenuId| i.as_ref().clone() as i32;
    let mut top: Vec<(i32, &str)> = vec![]; if web(&link) { top.extend([(LINK_TAB, "Open link in new tab"), (LINK_OUT, "Open link in default browser")]); } if !link.is_empty() { top.push((LINK_COPY, "Copy link address")); }
    if p.media_type() == ContextMenuMediaType::IMAGE && !src.is_empty() { if !top.is_empty() { top.push((0, "")); } if web(&src) { top.push((PIC_TAB, "Open image in new tab")); } top.extend([(PIC_COPY, "Copy image"), (PIC_LINK, "Copy image address")]); }
    // Its own two want a window of the engine's or another program: these don't.
    for (was, now, name) in [(MenuId::PRINT, PRINT, "Print…"), (MenuId::VIEW_SOURCE, SOURCE, "View page source")] { let i = m.index_of(id(was)); if i >= 0 { m.remove_at(i as usize); if web(&text(p.page_url())) { m.insert_item_at(i as usize, now, Some(&s(name))); } } }
    let i = m.index_of(id(MenuId::FORWARD)); if i >= 0 { m.insert_item_at(i as usize + 1, id(MenuId::RELOAD), Some(&s("Reload"))); }
    if !top.is_empty() && m.count() > 0 { top.push((0, "")); } for (n, (i, name)) in top.into_iter().enumerate() { if i == 0 { m.insert_separator_at(n); } else { m.insert_item_at(n, i, Some(&s(name))); } }
    if !tools { m.add_separator(); m.add_item(FIND, Some(&s("Find in page"))); m.add_item(INSPECT, Some(&s("Inspect"))); }
}
wrap_pdf_print_callback! { struct Printed { id: String } impl PdfPrintCallback { fn on_pdf_print_finished(&self, path: Option<&CefString>, ok: i32) { if let (Some(p), true) = (path, ok != 0) { say(json!({ "is": "chose", "what": "print", "of": p.to_string() }), &self.id); } } } }
fn print(h: &BrowserHost, id: String) { let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_millis()); let f = std::env::temp_dir().join(format!("page-{n}.pdf")); h.print_to_pdf(Some(&s(&f.to_string_lossy())), Some(&PdfPrintSettings { print_background: 1, ..Default::default() }), Some(&mut Printed::new(id))); }
wrap_context_menu_handler! { struct Menu { id: String } impl ContextMenuHandler {
    fn on_before_context_menu(&self, _b: Option<&mut Browser>, _f: Option<&mut Frame>, p: Option<&mut ContextMenuParams>, m: Option<&mut MenuModel>) {
        let (Some(p), Some(m)) = (p, m) else { return };
        // The engine's own menu, where the mouse is, with what it lacks: links, pictures, reloading, the developer tools.
        if direct(&self.id) { return more(m, p, self.id.ends_with("#tools")); }
        if let Some((x, y, _)) = with(&self.id, |p| p.own.take()).flatten().filter(|o| o.2.elapsed().as_secs() < 3) { with(&self.id, |p| p.own_at = Some((x, y))); say(json!({ "is": "own-menu" }), &self.id); return more(m, p, self.id.ends_with("#tools")); }
        // Otherwise the window draws it, in its own style.
        m.clear();
        let mut words = CefStringList::new(); p.dictionary_suggestions(Some(&mut words));
        let words: Vec<String> = words.into_iter().collect();
        let k = with(&self.id, |p| p.k / scales(p.k).0).unwrap_or(1.0);
        say(json!({ "is": "menu", "x": (p.xcoord() as f32 / k) as i32, "y": (p.ycoord() as f32 / k) as i32, "link": text(p.link_url()), "src": text(p.source_url()), "image": p.media_type() == ContextMenuMediaType::IMAGE, "edit": p.is_editable() != 0, "can": p.edit_state_flags().as_ref().0, "text": text(p.selection_text()), "words": words }), &self.id);
    }
    fn on_context_menu_command(&self, b: Option<&mut Browser>, _f: Option<&mut Frame>, p: Option<&mut ContextMenuParams>, id: i32, _e: EventFlags) -> i32 {
        let Some(p) = p else { return 0 }; let k = with(&self.id, |p| p.k / scales(p.k).0).unwrap_or(1.0); let page = || text(p.page_url());
        let (what, of) = match id {
            LINK_TAB => ("tab", text(p.link_url())), LINK_OUT => ("out", text(p.link_url())), LINK_COPY => ("copy", text(p.link_url())), PIC_TAB => ("tab", text(p.source_url())), PIC_COPY => ("image", text(p.source_url())), PIC_LINK => ("copy", text(p.source_url())),
            FIND => ("find", String::new()), INSPECT => ("inspect", String::new()), SOURCE => ("tab", format!("view-source:{}", page())),
            // A page without a window has no printing window either: as a PDF it goes to the program that shows those, which prints.
            PRINT => { if let Some(h) = b.and_then(|b| b.host()) { print(&h, self.id.clone()); } return 1; }
            _ => return 0,
        };
        say(json!({ "is": "chose", "what": what, "of": of, "x": (p.xcoord() as f32 / k) as i32, "y": (p.ycoord() as f32 / k) as i32 }), &self.id); 1
    }
    fn on_context_menu_dismissed(&self, _b: Option<&mut Browser>, _f: Option<&mut Frame>) { if with(&self.id, |p| p.own_at.take()).flatten().is_some() { say(json!({ "is": "own-menu", "gone": true }), &self.id); } }
} }
/// Who waits for what comes of its alert, confirm or prompt.
static SAYING: std::sync::Mutex<Vec<(u64, String, JsdialogCallback)>> = std::sync::Mutex::new(vec![]);
/// Who waits to hear whether they may listen or look.
static ASKED: std::sync::Mutex<Vec<(u64, u32, MediaAccessCallback)>> = std::sync::Mutex::new(vec![]);
wrap_permission_handler! { struct Allows { id: String } impl PermissionHandler {
    fn on_request_media_access_permission(&self, _b: Option<&mut Browser>, _f: Option<&mut Frame>, from: Option<&CefString>, what: u32, c: Option<&mut MediaAccessCallback>) -> i32 {
        let Some(c) = c else { return 0 }; let (mic, cam) = (what & 1 != 0, what & 2 != 0); if what & !3 != 0 { return 0; }
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1); let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst); ASKED.lock().unwrap().push((n, what, c.clone()));
        say(json!({ "is": "asks", "n": n, "mic": mic, "cam": cam, "from": from.map(|f| f.to_string()).unwrap_or_default() }), &self.id); 1
    }
} }
wrap_download_handler! { struct Downloads { id: String } impl DownloadHandler {
    fn can_download(&self, _b: Option<&mut Browser>, _u: Option<&CefString>, _m: Option<&CefString>) -> i32 { 1 }
    fn on_before_download(&self, _b: Option<&mut Browser>, _i: Option<&mut DownloadItem>, name: Option<&CefString>, c: Option<&mut BeforeDownloadCallback>) -> i32 {
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_else(|| "/tmp".into());
        let dir = Some(home.join("Downloads")).filter(|d| d.is_dir()).unwrap_or(home);
        let name = given(name).replace(if cfg!(windows) { &['/', '\\', ':', '*', '?', '"', '<', '>', '|'][..] } else { &['/'] }, "_"); let name = if name.trim_matches('.').is_empty() { "download".into() } else { name };
        let (stem, ext) = name.rsplit_once('.').filter(|x| !x.0.is_empty()).map_or((&*name, String::new()), |(a, b)| (a, format!(".{b}")));
        let to = (0..).map(|n| dir.join(if n == 0 { name.clone() } else { format!("{stem} ({n}){ext}") })).find(|p| !p.exists()).unwrap();
        if let Some(c) = c { c.cont(Some(&s(&to.to_string_lossy())), 0); }
        1
    }
    fn on_download_updated(&self, _b: Option<&mut Browser>, i: Option<&mut DownloadItem>, _c: Option<&mut DownloadItemCallback>) { if let Some(i) = i { if i.is_complete() != 0 { say(json!({ "is": "saved", "path": text(i.full_path()) }), &self.id); } else if i.is_interrupted() != 0 { say(json!({ "is": "unsaved", "name": text(i.suggested_file_name()) }), &self.id); } } }
} }
/// Like Electron, tell nobody what is visited or saved: Chromium asks Google about every download otherwise.
pub fn keep_quiet(b: &Browser) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let Some(c) = b.host().and_then(|h| h.request_context()) else { return };
    ONCE.call_once(|| quiet(&c));
}
fn quiet(c: &RequestContext) {
    for k in ["safebrowsing.enabled", "safebrowsing.enhanced", "safebrowsing.scout_reporting_enabled", "search.suggest_enabled", "alternate_error_pages.enabled"] {
        let Some(mut v) = value_create() else { return };
        v.set_bool(0);
        let mut e = CefString::from(" "); // a null one is refused
        if c.set_preference(Some(&CefString::from(k)), Some(&mut v), Some(&mut e)) == 0 { eprintln!("[quiet] {k}: {e}"); }
    }
}

wrap_app! { struct App_; impl App {
    fn on_before_command_line_processing(&self, process: Option<&CefString>, line: Option<&mut CommandLine>) {
        let Some(c) = line.filter(|_| given(process).is_empty()) else { return };
        let has = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
        if !has("DISPLAY") && has("WAYLAND_DISPLAY") { c.append_switch_with_value(Some(&s("ozone-platform")), Some(&s("wayland"))); }
        for k in ["no-first-run", "no-default-browser-check", "disable-session-crashed-bubble", "disable-component-update", "disable-background-networking", "disable-sync", "disable-domain-reliability", "no-pings", "disable-extensions"] { c.append_switch(Some(&s(k))); }
        for (k, v) in [("enable-features", "NetworkServiceInProcess2"), ("allow-browser-signin", "false"), ("gaia-url", "http://127.0.0.1:1/"), ("ozone-platform-hint", "auto"),
            ("disable-features", "BackForwardCache,SpareRendererForSitePerProcess,AutofillServerCommunication,AimServerEligibilityEnabled,AimServerRequestOnStartupEnabled,AimEnabled,NetworkTimeServiceQuerying,PreconnectToSearch,OptimizationHints,MediaRouter,Translate")] { c.append_switch_with_value(Some(&s(k)), Some(&s(v))); }
    }
    fn browser_process_handler(&self) -> Option<BrowserProcessHandler> { Some(Main::new()) }
} }
wrap_browser_process_handler! { struct Main; impl BrowserProcessHandler {
    fn on_context_initialized(&self) {
        let Some(from) = FROM.lock().unwrap().take() else { return };
        std::thread::spawn(move || {
            for l in BufReader::new(from).lines() { let Ok(l) = l else { break }; if let Ok(v) = serde_json::from_str::<Value>(&l) { on_ui(move || told(v)); } }
            over_soon(); on_ui(end); // the window is gone; a page may have this program hang
        });
    }
} }
/// The line to the window. It moves off this program's standard input and output, so that no page's process gets it.
#[cfg(unix)]
fn line() -> Option<(Box<dyn Read + Send>, Box<dyn Write + Send>)> {
    use std::os::{fd::FromRawFd, unix::net::UnixStream};
    let fd = unsafe { let fd = libc::fcntl(0, libc::F_DUPFD_CLOEXEC, 10); let no = libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY); libc::dup2(no, 0); libc::close(no); fd };
    let mut kind = 0i32; let mut n = 4u32;
    if fd < 0 || unsafe { libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_TYPE, (&mut kind as *mut i32).cast(), &mut n) } != 0 { return None; }
    let s = unsafe { UnixStream::from_raw_fd(fd) };
    Some((Box::new(s.try_clone().ok()?), Box::new(s)))
}
#[cfg(windows)]
fn line() -> Option<(Box<dyn Read + Send>, Box<dyn Write + Send>)> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{Foundation::*, Storage::FileSystem::*, System::{Console::*, Threading::GetCurrentProcess}};
    let take = |n| unsafe {
        let h = GetStdHandle(n);
        if h.is_null() || GetFileType(h) != FILE_TYPE_PIPE { return None; }
        let (me, mut own) = (GetCurrentProcess(), std::ptr::null_mut());
        if DuplicateHandle(me, h, me, &mut own, 0, 0, DUPLICATE_SAME_ACCESS) == 0 { return None; }
        SetStdHandle(n, std::ptr::null_mut()); CloseHandle(h);
        Some(std::fs::File::from(OwnedHandle::from_raw_handle(own)))
    };
    Some((Box::new(take(STD_INPUT_HANDLE)?), Box::new(take(STD_OUTPUT_HANDLE)?)))
}
fn main() {
    os::frugal();
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let args = Args::new();
    let mut app = App_::new();
    let code = execute_process(Some(args.as_main_args()), Some(&mut app), std::ptr::null_mut());
    if code >= 0 { std::process::exit(code); }
    let Some((from, to)) = line() else { eprintln!("terminalvibe-web shows web pages for terminalvibe-native, which starts it."); std::process::exit(2) };
    let _ = WINDOW.set(Mutex::new(to));
    *FROM.lock().unwrap() = Some(from);
    let (data, _lock) = os::data_dir();
    let st = Settings { no_sandbox: (!os::sandboxed() || std::env::args().any(|a| a == "--no-sandbox")).into(), windowless_rendering_enabled: 1, root_cache_path: s(&data.to_string_lossy()), persist_session_cookies: 1, log_severity: LogSeverity::ERROR, ..Default::default() };
    if initialize(Some(args.as_main_args()), Some(&st), Some(&mut app), std::ptr::null_mut()) == 0 { eprintln!("Chromium could not start."); std::process::exit(1); }
    run_message_loop();
    PAGES.with(|p| p.borrow_mut().clear());
    shutdown();
}
