//! The window on a phone: pictures of what it shows, only of what changed, and the phone's fingers and keys in it.
//! Nothing here runs unless a phone looks.
use crate::app::{App, Hit};
use crate::ask::File;
use crate::paint::Rect;
use crate::{tell, Ev};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tv_core::util::Res;
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey, SmolStr};

/// The browser's own picture of a page, where the screen's can't be had.
pub const SEEN: u32 = 1_000_000_010;
struct Shot { n: u64, w: i32, h: i32, px: Vec<u32>, about: Value }
struct View { n: u64, by: i32, shot: Arc<Shot>, at: Instant }
static SHOT: LazyLock<(Mutex<Option<Arc<Shot>>>, Condvar)> = LazyLock::new(Default::default);
static VIEWS: LazyLock<Mutex<HashMap<String, View>>> = LazyLock::new(Default::default);
static PAGES: LazyLock<Mutex<HashMap<String, (i32, i32, Vec<u32>)>>> = LazyLock::new(Default::default);
static BEGAN: LazyLock<Instant> = LazyLock::new(Instant::now);
/// Until when a phone looks, and until when what the window asks for is for the phone, in ms from the start.
static WATCHED: AtomicU64 = AtomicU64::new(0);
static TOUCHED: AtomicU64 = AtomicU64::new(0);
/// The file someone at the phone is asked for.
static WISH: Mutex<Option<File>> = Mutex::new(None);
/// What was copied by the phone's hand, and how often.
static COPIED: Mutex<(u64, String)> = Mutex::new((0, String::new()));

fn ms() -> u64 { BEGAN.elapsed().as_millis() as u64 }
fn on() -> bool { WATCHED.load(SeqCst) > ms() }
/// Whether what happens now was brought about by the phone.
pub fn near() -> bool { TOUCHED.load(SeqCst) > ms() }
pub fn touch() { TOUCHED.store(ms() + 3000, SeqCst); }
/// A dialog of the system would open on a screen nobody looks at: the phone is asked instead. False: it isn't there.
pub fn wish(f: &File) -> bool { if !near() { return false; } *WISH.lock().unwrap() = Some(f.clone()); tell(Ev::Glass(true)); true }
pub fn copied(t: &str) { if near() && t.len() < 1 << 20 { let mut c = COPIED.lock().unwrap(); *c = (c.0 + 1, t.into()); tell(Ev::Glass(true)); } }
/// A picture of a page came from its browser.
pub fn seen(id: String, data: String) { std::thread::spawn(move || if let Some(c) = tv_core::util::unb64(&data).and_then(|b| image::load_from_memory(&b).ok()) { let c = c.to_rgb8(); PAGES.lock().unwrap().insert(id, (c.width() as i32, c.height() as i32, c.pixels().map(|p| u32::from_be_bytes([0, p[0], p[1], p[2]])).collect())); tell(Ev::Glass(false)); }); }
fn wished() -> Value {
    let w = WISH.lock().unwrap(); let Some(f) = w.as_ref() else { return Value::Null }; let v = |title: &str, folder: bool, many: bool, kinds: &[&str]| json!({ "title": title, "folder": folder, "many": many, "kinds": kinds });
    match f { File::Theme => v("Choose a theme", false, false, &["json"]), File::Font => v("Choose a font", false, true, &["ttf", "otf", "woff", "woff2"]), File::Folder => v("Choose the default folder", true, false, &[]), File::Project | File::Move(_) => v("Choose the project folder", true, false, &[]), File::ChatDir(_) => v("Choose the folder to work in", true, false, &[]), File::Attach(_) => v("Attach files", false, true, &[]),
        File::Page(_, w) => v(if w.folder { "Choose a folder" } else if w.many { "Choose files" } else { "Choose a file" }, w.folder, w.many, &w.kinds.iter().map(|k| &**k).collect::<Vec<_>>()), _ => v("Choose a picture", false, false, &["png", "jpg", "jpeg", "gif", "webp", "bmp"]) }
}
/// What waits for the phone, whatever it looks at.
pub fn asks() -> (Value, Value) { let c = COPIED.lock().unwrap(); (wished(), if c.0 > 0 { json!({ "n": c.0, "text": c.1 }) } else { Value::Null }) }

// ── On the server's threads ──
/// What changed since the picture `args[1]` of the viewer `args[0]`; waits until something does. `args[2]`: how many pixels wide is enough.
pub fn look(a: &Value) -> Res<Value> {
    let (who, since, wide) = (a[0].as_str().unwrap_or("").to_owned(), a[1].as_u64().unwrap_or(0), a[2].as_u64().unwrap_or(0) as i32); let fresh = !on(); let watch = || WATCHED.store(ms() + 3000, SeqCst); watch();
    let old = { let mut l = VIEWS.lock().unwrap(); l.retain(|_, v| v.at.elapsed() < Duration::from_secs(60)); l.remove(&who).filter(|v| v.n == since && since > 0) };
    let mut last = if fresh { SHOT.0.lock().unwrap().as_ref().map_or(0, |s| s.n) } else { old.as_ref().map_or(0, |v| v.shot.n) }; let end = Instant::now() + Duration::from_secs(if old.is_some() { 12 } else { 5 }); tell(Ev::Glass(fresh || old.is_none()));
    loop {
        let s = { let l = SHOT.0.lock().unwrap(); let l = if l.as_ref().is_some_and(|s| s.n != last) { l } else { SHOT.1.wait_timeout(l, Duration::from_millis(60)).unwrap().0 }; l.clone().filter(|s| s.n != last) };
        watch(); let over = Instant::now() > end;
        if let Some(s) = s {
            last = s.n; let by = if wide > 0 { (s.w as f32 / wide as f32 / 1.25).ceil().max(1.0) as i32 } else { 1 }; let base = old.as_ref().filter(|v| v.by == by && (v.shot.w, v.shot.h) == (s.w, s.h)).map(|v| &v.shot);
            let l = match base { Some(b) => changed(&b.px, &s.px, s.w, s.h), None => vec![Rect::new(0, 0, s.w, s.h)] };
            if !l.is_empty() || base.is_none_or(|b| b.about != s.about) {
                let n = since.max(ms()) + 1; let parts: Vec<Value> = l.iter().map(|r| picture(&s, *r, by)).collect(); let mut v = json!({ "n": n, "w": (s.w + by - 1) / by, "h": (s.h + by - 1) / by, "by": by, "whole": base.is_none(), "about": s.about, "parts": [] }); v["parts"] = json!(parts);
                VIEWS.lock().unwrap().insert(who, View { n, by, shot: s, at: Instant::now() }); return Ok(v);
            }
        }
        if over { let Some(v) = old else { return Err("The window shows nothing".into()) }; let r = json!({ "n": v.n, "w": (v.shot.w + v.by - 1) / v.by, "h": (v.shot.h + v.by - 1) / v.by, "by": v.by, "whole": false, "about": v.shot.about, "parts": [] }); VIEWS.lock().unwrap().insert(who, View { at: Instant::now(), ..v }); return Ok(r); }
        tell(Ev::Glass(false));
    }
}
/// The places where two pictures differ: tiles, put together where they touch.
fn changed(a: &[u32], b: &[u32], w: i32, h: i32) -> Vec<Rect> {
    const T: i32 = 32; let mut l: Vec<Rect> = vec![];
    for y in (0..h).step_by(T as usize) {
        let th = T.min(h - y); let mut row: Vec<Rect> = vec![];
        for x in (0..w).step_by(T as usize) {
            let tw = T.min(w - x); if (y..y + th).all(|y| { let at = (y * w + x) as usize; a[at..at + tw as usize] == b[at..at + tw as usize] }) { continue; }
            match row.last_mut() { Some(r) if r.x + r.w + T >= x => r.w = x + tw - r.x, _ => row.push(Rect::new(x, y, tw, th)) }
        }
        for r in row { match l.iter_mut().find(|p| p.y + p.h == r.y && p.x == r.x && p.w == r.w) { Some(p) => p.h += r.h, None => l.push(r) } }
    }
    if l.len() > 24 { let r = l.iter().copied().reduce(|a, b| { let (x, y) = (a.x.min(b.x), a.y.min(b.y)); Rect::new(x, y, (a.x + a.w).max(b.x + b.w) - x, (a.y + a.h).max(b.y + b.h) - y) }).unwrap(); return vec![r]; } l
}
/// A part as PNG, or as JPEG where it is a photo more than a drawing. Its place is told in the smaller picture's pixels.
fn picture(s: &Shot, r: Rect, by: i32) -> Value {
    let (x0, y0) = (r.x / by, r.y / by); let (x1, y1) = ((r.x + r.w + by - 1) / by, (r.y + r.h + by - 1) / by); let (w, h) = (x1 - x0, y1 - y0); let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for y in y0..y1 { for x in x0..x1 {
        if by == 1 { let p = s.px[(y * s.w + x) as usize]; rgb.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]); continue; }
        let (mut t, mut n) = ([0u32; 3], 0); for q in y * by..((y + 1) * by).min(s.h) { for p in x * by..((x + 1) * by).min(s.w) { let c = s.px[(q * s.w + p) as usize]; for (i, t) in t.iter_mut().enumerate() { *t += c >> (16 - 8 * i) & 255; } n += 1; } } let n = n.max(1); rgb.extend(t.map(|t| (t / n) as u8));
    } }
    let few = { let step = (rgb.len() / 3 / 4096).max(1); rgb.chunks_exact(3).step_by(step).map(|c| [c[0], c[1], c[2]]).collect::<std::collections::HashSet<_>>().len() < 900 };
    use image::{codecs::{jpeg::JpegEncoder, png::{CompressionType, FilterType, PngEncoder}}, ExtendedColorType::Rgb8, ImageEncoder}; let mut out = vec![];
    let _ = if few { PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Adaptive).write_image(&rgb, w as u32, h as u32, Rgb8) } else { JpegEncoder::new_with_quality(&mut out, 86).write_image(&rgb, w as u32, h as u32, Rgb8) };
    json!({ "x": x0, "y": y0, "w": w, "h": h, "data": tv_core::util::b64(&out) })
}

// ── In the window ──
/// Whether what a click has chosen in a page can be typed into. A frame of another site keeps that to itself: it may.
const FOCUS: &str = "new Promise(r => setTimeout(() => { let e = document.activeElement; while (e?.shadowRoot?.activeElement) e = e.shadowRoot.activeElement; r(!!e && (e.isContentEditable || e.matches('iframe, textarea, input:not([type=button], [type=submit], [type=reset], [type=checkbox], [type=radio], [type=range], [type=color], [type=file], [type=image])'))) }, 90))";
#[derive(Default)] pub struct Glass { base: Vec<u32>, size: (i32, i32), n: u64, at: Option<Instant>, stale: bool, pages: HashMap<String, Instant>, /** The phone's hand is in it now. */ pub hand: bool, /** The page takes what is typed. */ pub types: bool, /** Somebody has no picture yet. */ first: bool }
fn key(name: &str, m: ModifiersState, up: bool) -> Option<KeyEvent> {
    use NamedKey::*; let mut c = name.chars(); let one = c.next().filter(|_| c.next().is_none());
    let (code, key, bare, text) = if let Some(c) = one.filter(|c| *c != ' ') {
        let low = c.to_ascii_lowercase(); const LETTERS: [KeyCode; 26] = { use KeyCode::*; [KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO, KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ] }; const DIGITS: [KeyCode; 10] = { use KeyCode::*; [Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9] };
        let code = match low { 'a'..='z' => Some(LETTERS[low as usize - 'a' as usize]), '0'..='9' => Some(DIGITS[low as usize - '0' as usize]), ',' => Some(KeyCode::Comma), '.' => Some(KeyCode::Period), '/' => Some(KeyCode::Slash), ';' => Some(KeyCode::Semicolon), '\'' => Some(KeyCode::Quote), '[' => Some(KeyCode::BracketLeft), ']' => Some(KeyCode::BracketRight), '\\' => Some(KeyCode::Backslash), '-' => Some(KeyCode::Minus), '=' | '+' => Some(KeyCode::Equal), '`' => Some(KeyCode::Backquote), _ => None };
        let shown = if m.shift_key() { c.to_uppercase().to_string() } else { c.to_string() }; (code, Key::Character(SmolStr::new(&shown)), Key::Character(SmolStr::new(low.to_string())), (!m.control_key() && !m.super_key()).then(|| SmolStr::new(&shown)))
    } else {
        let (n, code) = match name {
            "Enter" => (Enter, KeyCode::Enter), "Escape" => (Escape, KeyCode::Escape), "Tab" => (Tab, KeyCode::Tab), "Backspace" => (Backspace, KeyCode::Backspace), "Delete" => (Delete, KeyCode::Delete), " " | "Space" => (Space, KeyCode::Space), "Insert" => (Insert, KeyCode::Insert),
            "ArrowUp" => (ArrowUp, KeyCode::ArrowUp), "ArrowDown" => (ArrowDown, KeyCode::ArrowDown), "ArrowLeft" => (ArrowLeft, KeyCode::ArrowLeft), "ArrowRight" => (ArrowRight, KeyCode::ArrowRight), "Home" => (Home, KeyCode::Home), "End" => (End, KeyCode::End), "PageUp" => (PageUp, KeyCode::PageUp), "PageDown" => (PageDown, KeyCode::PageDown),
            "F1" => (F1, KeyCode::F1), "F2" => (F2, KeyCode::F2), "F3" => (F3, KeyCode::F3), "F4" => (F4, KeyCode::F4), "F5" => (F5, KeyCode::F5), "F6" => (F6, KeyCode::F6), "F7" => (F7, KeyCode::F7), "F8" => (F8, KeyCode::F8), "F9" => (F9, KeyCode::F9), "F10" => (F10, KeyCode::F10), "F11" => (F11, KeyCode::F11), "F12" => (F12, KeyCode::F12), _ => return None };
        let text = match n { Space => Some(" "), Enter => Some("\r"), Tab => Some("\t"), _ => None }.map(SmolStr::new); (Some(code), Key::Named(n), Key::Named(n), text)
    };
    Some(KeyEvent::made(code.map_or(PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified), PhysicalKey::Code), key, bare, text, if up { ElementState::Released } else { ElementState::Pressed }))
}
fn held(e: &Value) -> ModifiersState { [("ctrl", ModifiersState::CONTROL), ("shift", ModifiersState::SHIFT), ("alt", ModifiersState::ALT), ("meta", ModifiersState::SUPER)].iter().filter(|k| e[k.0] == true).fold(ModifiersState::empty(), |m, k| m | k.1) }
impl App {
    /// The phone is told what has changed besides the picture.
    pub fn glass_news(&mut self) { tell(Ev::Glass(false)); }
    /// What the phone's fingers and keys do, one after the other, as if they were here.
    pub fn far_hand(&mut self, l: &Value) {
        touch(); self.glass.hand = true; let was = self.mods; let n = |e: &Value, k: &str| e[k].as_f64().filter(|n| n.is_finite()).unwrap_or(0.0);
        for e in l.as_array().into_iter().flatten().take(400) {
            let m = held(e); if self.mods != m { self.mods(m); } let button = match e["b"].as_u64() { Some(1) => MouseButton::Middle, Some(2) => MouseButton::Right, Some(3) => MouseButton::Back, Some(4) => MouseButton::Forward, _ => MouseButton::Left };
            if e["x"].is_number() && e["y"].is_number() { self.moved(PhysicalPosition::new(n(e, "x").clamp(0.0, (self.size.0 - 1).max(0) as f64), n(e, "y").clamp(0.0, (self.size.1 - 1).max(0) as f64))); self.reshape(); }
            match e["t"].as_str().unwrap_or("") {
                "down" => { self.keyed = false; self.web.unmenu(); self.press(button, ElementState::Pressed); } "up" => self.press(button, ElementState::Released),
                "tap" => { self.keyed = false; self.web.unmenu(); for _ in 0..e["n"].as_u64().unwrap_or(1).clamp(1, 3) { self.press(button, ElementState::Pressed); self.press(button, ElementState::Released); } if let Some(p) = self.web_active() { self.glass.types = false; self.web.run(&p, crate::app::TYPES, FOCUS); } }
                // What is under a finger goes with it: ten of a wheel's pixels would be a whole notch.
                "wheel" => { let by = 10.0 / crate::motion::notch() as f64; self.scrolled(MouseScrollDelta::PixelDelta(PhysicalPosition::new(n(e, "dx") * by, n(e, "dy") * by)), e["end"] == true) }
                "text" => if let Some(t) = e["s"].as_str().filter(|t| !t.is_empty()) { self.keyed = true; self.ime(Ime::Commit(t.chars().take(65536).collect())); },
                "paste" => if let Some(t) = e["s"].as_str().filter(|t| !t.is_empty()) { let to = self.pastes(); self.pasted(&to, t); },
                "key" => if let Some(k) = e["k"].as_str().and_then(|k| key(k, m, false)) { self.keyed = true; self.key(&k); if let Some(k) = e["k"].as_str().and_then(|k| key(k, m, true)) { self.key(&k); } },
                "leave" => self.left(), _ => {}
            }
        }
        if self.mods != was { self.mods(was); } self.glass.hand = false; self.tick = true; tell(Ev::Glass(false));
    }
    /// Where what is pasted goes.
    fn pastes(&mut self) -> String { if self.typing().is_some() || self.dialog.is_some() || self.sheet.is_some() { return String::new(); } if let Some(c) = self.chat_active() { return format!("chat:{c}"); } if let Some(h) = self.panel_active() { return format!("panel:{h}"); } if let Some(p) = self.web_active() { return format!("page:{p}"); } self.active().unwrap_or_default() }
    /// The files the phone chose for what was asked. None: it said no.
    pub fn granted(&mut self, l: Option<Vec<std::path::PathBuf>>) { touch(); if let Some(f) = WISH.lock().unwrap().take() { self.file_came(f, Ok(l.unwrap_or_default())); } self.all = true; tell(Ev::Glass(true)); }
    /// What the picture is of: where the panes are, whether there is something to type in, and what the window asks for.
    fn about(&mut self) -> Value {
        let r = |r: &Rect| json!([r.x, r.y, r.w, r.h]); let now = self.active();
        let panes: Vec<Value> = self.panes.iter().filter(|p| p.tab.is_some()).map(|p| { let t = p.tab.clone().unwrap_or_default(); let kind = if self.is_chat(&t) { "chat" } else if self.tab(&t).is_some_and(|t| t.web()) { "web" } else { "term" }; json!({ "id": t, "kind": kind, "label": self.tab(&t).map_or(String::new(), |t| t.label().into()), "at": r(&p.rect), "page": if kind == "web" { self.page_rect(&t).map(|p| r(&p)) } else { None }, "on": now.as_ref() == Some(&t) }) }).collect();
        let cursor = format!("{:?}", self.pointed()); let web = self.web_active().is_some(); let types = self.typing().is_some_and(|f| !f.off.get()) || self.in_term() || self.chat_active().is_some_and(|c| !self.chats[&c].off) || self.panel_types() || web && self.glass.types; let (wish, copied) = asks();
        json!({ "scale": self.scale, "cursor": cursor, "types": types, "panes": panes, "over": self.menu.is_some() || self.dialog.is_some() || self.sheet.is_some(), "workspace": self.model.now().map_or("", |w| w.label()), "wish": wish, "copied": copied })
    }
    /// The window was painted, and this is all of it.
    pub fn glass_painted(&mut self, px: &[u32]) {
        if !on() { if !self.glass.base.is_empty() { self.glass = Glass { n: self.glass.n, ..Default::default() }; *SHOT.0.lock().unwrap() = None; PAGES.lock().unwrap().clear(); } return; }
        if self.glass.at.is_some_and(|t| t.elapsed() < Duration::from_millis(45)) || px.len() != (self.size.0 * self.size.1) as usize { self.glass.stale = true; return; }
        self.glass.base.clear(); self.glass.base.extend_from_slice(px); self.glass_done();
    }
    fn glass_done(&mut self) { self.glass.size = self.size; self.glass.at = Some(Instant::now()); self.glass.stale = false; self.glass_shows(); }
    /// A phone wants to know what is new. `whole`: it has nothing yet.
    pub fn glass_asked(&mut self, whole: bool) {
        let (w, h) = self.size; if !on() || w <= 0 || h <= 0 { return; } self.glass.first |= whole; let old = self.glass.at.is_none_or(|t| t.elapsed() > Duration::from_millis(180)); let pages = self.web.pages.iter().any(|p| p.1.direct && self.web.seen(p.0));
        if whole || self.glass.base.is_empty() || self.glass.size != self.size || (self.glass.stale || self.hidden || self.fonts.deck.is_some() || self.due() || self.pending()) && old { self.glass_paints(); } else if pages { self.glass_shows(); }
    }
    /// Painted aside, as nothing on the screen is touched by it: the window may be minimized, or the graphics card may have the picture.
    fn glass_paints(&mut self) {
        self.reshape(); let late = self.due() || self.pending() || self.news(); let deck = self.fonts.deck.take(); let (show, behind) = (std::mem::take(&mut self.motion.show), std::mem::take(&mut self.motion.behind)); let (near, top, again) = (self.near, self.top, self.again); let mut px = std::mem::take(&mut self.glass.base); px.clear(); px.resize((self.size.0 * self.size.1) as usize, 0);
        self.all = true; self.present(&mut px, 0); (self.motion.show, self.motion.behind, self.near, self.top, self.again, self.fonts.deck) = (show, behind, near, top, again, deck); self.all = late; self.glass.base = px; self.glass_done();
    }
    /// The picture with the pages that have windows of their own in it.
    fn glass_shows(&mut self) {
        let mut px = self.glass.base.clone(); let w = self.size.0; let whole = Rect::new(0, 0, w, self.size.1); if px.len() != (w * self.size.1) as usize { return; }
        for id in self.web.pages.iter().filter(|p| p.1.direct && self.web.seen(p.0)).map(|p| p.0.clone()).collect::<Vec<_>>() {
            let Some(r) = self.page_rect(&id).map(|r| r.cut(&whole)).filter(|r| r.w > 0 && r.h > 0) else { continue }; let empty = |g: &(i32, i32, Vec<u32>)| g.2.iter().step_by(7).filter(|p| **p & 0xffffff == 0).count() * 7 > g.2.len() / 100 * 97;
            let mut bare = false; let mut g = self.web.slots.grab(&id).filter(|g| !empty(g));
            if g.is_none() { if self.glass.pages.get(&id).is_none_or(|t| t.elapsed() > Duration::from_millis(400)) { self.glass.pages.insert(id.clone(), Instant::now()); self.web.say(&id, "cdp", json!({ "send": { "id": SEEN, "method": "Page.captureScreenshot", "params": { "format": "jpeg", "quality": 85, "optimizeForSpeed": true } } })); } g = PAGES.lock().unwrap().get(&id).cloned(); bare = self.laid(&id); }
            let Some((gw, gh, g)) = g else { continue }; let holes = self.web.slots.holes(&id);
            for y in r.y..(r.y + r.h).min(r.y + gh) { for x in r.x..(r.x + r.w).min(r.x + gw) { if !holes.iter().any(|h| h.has(x, y)) { px[(y * w + x) as usize] = g[((y - r.y) * gw + x - r.x) as usize] & 0xffffff; } } }
            // (The browser's picture has nothing of the layer over it.)
            if bare { self.lay_on(&mut px, &id, r, r); }
        }
        let about = self.about(); let mut shot = SHOT.0.lock().unwrap();
        // The same again is no news: who waits would only ask again at once, and keep this thread from its work.
        if !std::mem::take(&mut self.glass.first) && shot.as_ref().is_some_and(|s| (s.w, s.h) == (w, self.size.1) && s.about == about && s.px == px) { return; } self.glass.n += 1; *shot = Some(Arc::new(Shot { n: self.glass.n, w, h: self.size.1, px, about })); drop(shot); SHOT.1.notify_all();
    }
    /// What the phone does must not take hold of the real window: its title and its edges belong to the mouse on the desk.
    pub fn far(&self, h: &Hit) -> bool { self.glass.hand && matches!(h, Hit::Title) }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn only_what_changed() {
        let a = vec![0u32; 200 * 100]; assert!(changed(&a, &a, 200, 100).is_empty()); let mut b = a.clone(); b[50 * 200 + 70] = 1; let l = changed(&a, &b, 200, 100); assert_eq!((l.len(), l[0].x, l[0].y, l[0].w, l[0].h), (1, 64, 32, 32, 32));
        b[99 * 200 + 199] = 1; let l = changed(&a, &b, 200, 100); assert_eq!((l.len(), l[1].x, l[1].y, l[1].w, l[1].h), (2, 192, 96, 8, 4));
        let s = Shot { n: 1, w: 200, h: 100, px: b, about: Value::Null }; let p = picture(&s, Rect::new(0, 0, 200, 100), 2); assert_eq!((p["w"].as_i64(), p["h"].as_i64()), (Some(100), Some(50))); let i = image::load_from_memory(&tv_core::util::unb64(p["data"].as_str().unwrap()).unwrap()).unwrap(); assert_eq!((i.width(), i.height()), (100, 50));
    }
    #[test] fn keys_from_a_phone() {
        let e = key("c", ModifiersState::CONTROL, false).unwrap(); assert_eq!(crate::keys::bytes(&e, ModifiersState::CONTROL, alacritty_terminal::term::TermMode::empty()), Some(vec![3])); assert!(e.text.is_none());
        let e = key("a", ModifiersState::empty(), false).unwrap(); assert_eq!(crate::keys::bytes(&e, ModifiersState::empty(), alacritty_terminal::term::TermMode::empty()), Some(b"a".to_vec())); assert!(key("Nope", ModifiersState::empty(), false).is_none());
        let m = ModifiersState::CONTROL | ModifiersState::SHIFT; let e = key("t", m, false).unwrap(); assert!(crate::keys::is(&e, m, &crate::keys::standard("newTerminal").unwrap()));
    }
}
