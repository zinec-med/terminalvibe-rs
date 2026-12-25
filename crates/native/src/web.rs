//! Web pages in browser tabs. The pages are drawn by `terminalvibe-web`, a program of its own that is started for the
//! first page and ended after the last one, so that a browser engine only takes memory while there is a page to show.
//! A browser of the user's can take its place: see `driver`.
//! All around the page - address field, buttons, menus - is this window's own.
use crate::app::Field;
use crate::paint::Rect;
use crate::{tell, Ev};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicU32, Ordering::*};
use std::time::{Duration, Instant};
use winit::event::{ElementState, KeyEvent};
use winit::keyboard::{Key, KeyCode, KeyLocation, ModifiersState, NamedKey, PhysicalKey};
use winit::platform::scancode::PhysicalKeyExtScancode;
use winit::window::CursorIcon;

#[path = "../../web/src/memory.rs"]
mod memory;
use memory::Memory;
/// What the engine drew last: its pixels, shared with it.
pub struct Picture { mem: From, pub w: i32, pub h: i32 }
enum From { Engine(Memory), Own(Vec<u32>) }
const HEAD: usize = 64;
impl Picture {
    fn open(engine: &Child, number: i64, w: i32, h: i32) -> Option<Picture> { if w < 1 || h < 1 { return None; } Some(Picture { mem: From::Engine(Memory::of(engine, number, HEAD + (w as usize) * (h as usize) * 4)?), w, h }) }
    /// One pixel of it.
    pub fn at(&self, x: i32, y: i32) -> Option<u32> { if x < 0 || y < 0 || x >= self.w || y >= self.h { return None; } let i = (y * self.w + x) as usize; Some(match &self.mem { From::Own(p) => p[i], From::Engine(m) => unsafe { std::ptr::read_unaligned(m.at.add(HEAD + i * 4).cast::<u32>()) } } & 0xffffff) }
    pub fn own(w: i32, h: i32, px: Vec<u32>) -> Picture { Picture { mem: From::Own(px), w, h } }
    /// The part of the window `part`, from the picture that lies at (`x`, `y`).
    pub fn paint(&self, cv: &mut crate::paint::Canvas, x: i32, y: i32, part: Rect) {
        let part = part.cut(&cv.room()); let w = cv.w; if cv.deck().is_none() { return self.draw(cv.px, w, x, y, part); }
        let r = part.cut(&Rect::new(x, y, self.w, self.h)); if r.w <= 0 || r.h <= 0 { return; } let mut px = vec![0; (r.w * r.h) as usize]; self.draw(&mut px, r.w, x - r.x, y - r.y, Rect::new(0, 0, r.w, r.h)); cv.deck().unwrap().put(r, px);
    }
    /// Some of it, by itself.
    fn some(&self, r: Rect) -> Vec<u32> { let mut px = vec![0; (r.w * r.h) as usize]; self.draw(&mut px, r.w, -r.x, -r.y, Rect::new(0, 0, r.w, r.h)); px }
    /// The page `name`, all that shows of it (`all`), or only what is new. `news`: what is new since the last time, from its corner on.
    pub fn page(&self, cv: &mut crate::paint::Canvas, name: &str, x: i32, y: i32, part: Rect, all: bool, news: &[Rect]) {
        let part = part.cut(&cv.room()); let Some(d) = cv.deck() else { return self.paint(cv, x, y, part) }; let size = (self.w, self.h);
        if all { d.page(name, size, x, y, part, news, |r| self.some(r)); } else { d.page_news(name, size, x, y, part, |r| self.some(r)); }
    }
    /// Copy the part of the window `part` from the picture that lies at (`x`, `y`).
    pub fn draw(&self, px: &mut [u32], width: i32, x: i32, y: i32, part: Rect) {
        let r = part.cut(&Rect::new(x, y, self.w, self.h)).cut(&Rect::new(0, 0, width, px.len() as i32 / width.max(1)));
        if r.w <= 0 || r.h <= 0 { return; }
        let mem = match &self.mem { From::Engine(m) => m, From::Own(p) => { for l in r.y..r.y + r.h { let from = ((l - y) * self.w + r.x - x) as usize; px[(l * width + r.x) as usize..][..r.w as usize].copy_from_slice(&p[from..from + r.w as usize]); } return; } };
        let lock = unsafe { &*mem.at.cast::<AtomicU32>() };
        for _ in 0..2000 { if lock.compare_exchange(0, 1, Acquire, Relaxed).is_ok() { break; } std::thread::yield_now(); } // an engine that died while drawing must not stop us
        for l in r.y..r.y + r.h {
            let from = HEAD + (((l - y) * self.w + r.x - x) * 4) as usize;
            unsafe { std::ptr::copy_nonoverlapping(mem.at.add(from), px[(l * width + r.x) as usize..][..r.w as usize].as_mut_ptr().cast(), r.w as usize * 4); }
        }
        lock.store(0, Release);
    }
}

/// Why a page isn't there: it could not be reached (where, the engine's word for why), its own process ended, or there is no engine.
#[derive(Clone, PartialEq, Debug)] pub enum Fault { Reach(String, String), Crash, Engine(String), /** There is no browser to show pages. */ Absent }
#[derive(Default)]
pub struct Page {
    pub bar: Field, pub url: String, pub title: String, pub loading: bool, pub back: bool, pub forward: bool, pub failed: Option<Fault>, /** How often it was tried again by itself, and when it is next. */ pub tries: u8, pub again: Option<Instant>, pub pic: Option<Picture>, pub zoom: i32, pub level: f64, pub cursor: u32, pub found: Option<(i64, i64)>, /** Whether it makes sound, and whether the user muted it. */ pub sound: bool, pub mute: bool,
    /// Parts of the picture that changed since the last two times it was painted.
    pub news: Vec<Rect>, pub last: Vec<Rect>,
    /** What it does with the wheel is its own affair: it gets whole notches. */ pub takes: bool, pub picking: bool, pub tip: String, pub icon: Option<Vec<u8>>, live: bool, shown: bool, size: (i32, i32, u32), focus: bool, /** It may have lost the keyboard, or not: it is told again either way. */ retell: bool, buttons: u32,
    /// It has a window of its own (see `slot`): `pic` is then only what shows beneath what lies over it, taken for these reasons.
    pub direct: bool, pub taken: u32, /** The app's keys, as the engine knows them for it, and when it was told to take the keyboard. */ keys: Value, pub told_at: Option<Instant>,
    /// Whether it tells what happens in it (see `hands`).
    heard: bool, was: bool,
    /// By when there has to be a picture of it: it is there, but nothing shows yet.
    due: Option<Instant>,
    /// When to see whether it is really on the screen (see `drawn`).
    pub check: Option<Instant>, /** It was. */ pub drawn: bool,
    /// When an agent last did something in it.
    steered: Option<Instant>,
    /// The zoom a narrow pane gave it, whether the user picked one, and when the pane's size changed last.
    fit: f64, hand: bool, sized: Option<Instant>,
}
impl Page {
    /// What the engine has there isn't shown: it is its own word for a page that could not be loaded.
    pub fn off(&self) -> bool { self.failed.is_some() || self.tries > 0 }
    pub fn told(&mut self, level: f64) { (self.level, self.zoom) = (level, percent(level)); }
    /// How wide it is shown, in points.
    fn wide(&self) -> f64 { self.size.0 as f64 / f32::from_bits(self.size.2).max(0.1) as f64 }
    pub fn focused(&self) -> bool { self.focus }
    pub fn extent(&self) -> (i32, i32) { (self.size.0, self.size.1) }
    /// Whether the toolbar tells the zoom: not one that only fits the page into its pane.
    pub fn zoomed(&self) -> bool { self.level.abs() > 0.001 && (self.hand || (self.level - self.fit).abs() > 0.02) }
}
struct Engine { child: Child, line: Box<dyn Write + Send> }
#[derive(Default)]
pub struct Web { /** The page whose own menu is open. */ pub own_menu: Option<String>, /** This window, by the number other programs know it by (0: none), and where it is on the screen (on X11 the engine finds that out itself). */ pub host: u64, pub spot: (i32, i32), engine: Option<Engine>, /** Places for pages that have a window of their own. */ pub slots: crate::slot::Slots, given: u64, pub pages: HashMap<String, Page>, idle: Option<Instant>,
    /// The user's own browser to draw pages with, if one was chosen. Whether such a one is in use: it has a clipboard of its own.
    pub browser: String, pub alien: bool, /** Its windows can't be had here: it sends pictures. */ pictures: bool, /** It has answered since it was started, and how often it stopped before that. */ here: bool, stage: u32, since: Option<Instant>,
    /// How it is made to draw (see `drawn`), and whether it was asked already what that takes. `proven`: a page of it was seen on the screen since it was started. `nudged`: its window was set up once more, for it wasn't.
    way: u32, known: bool, pub proven: bool, pub nudged: bool, pub looks: u32,
    /// The pages on the screen. Whether the one with the live parts of chats draws too.
    seen: Vec<String>, pub keep: bool,
    /// Pages an agent uses, for how long yet: they go on being drawn, seen or not.
    held: HashMap<String, Instant> }

/// Whether it is used when the settings say nothing. On Linux it only draws pages, and a page with blurs and films crawls without it.
pub const CARD: bool = !cfg!(windows);
/// Whether the graphics card may be used, as the settings say.
pub static GPU: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn gpu() -> bool { GPU.load(SeqCst) }
/// The engine drew nothing with it here: it goes on without, until the app is started again.
static PLAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The same for the engine that draws the pages. `TERMINALVIBE_WEB_GPU`: 0 or 1, whatever the settings say.
pub fn engine_gpu() -> bool { match std::env::var("TERMINALVIBE_WEB_GPU").as_deref() { Ok("0") => false, Ok(_) => true, _ => gpu() && !PLAIN.load(SeqCst) } }
/// The engine that comes with this program, if it is there.
pub fn built_in() -> Option<std::path::PathBuf> { static LAST: std::sync::Mutex<Option<(Instant, Option<std::path::PathBuf>)>> = std::sync::Mutex::new(None); let mut l = LAST.lock().unwrap(); if let Some((at, p)) = &*l { if at.elapsed() < Duration::from_secs(5) { return p.clone(); } } let new = beside(); *l = Some((Instant::now(), new.clone())); new }
fn beside() -> Option<std::path::PathBuf> { std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join(concat!("terminalvibe-web", env!("TV_EXE"))))).filter(|p| p.is_file() && (cfg!(target_os = "macos") || p.with_file_name(if cfg!(windows) { "libcef.dll" } else { "libcef.so" }).exists())) }
/// Whether this system lets a browser that nobody installed lock its pages in.
pub fn lets_cage() -> bool { cages(std::path::Path::new("/nowhere/at/all")) }
/// Whether Chromium could lock its pages in: with its helper, or by the kernel's own means where the system lets every program have them (Ubuntu since 23.10 doesn't).
fn cages(web: &std::path::Path) -> bool {
    #[cfg(not(target_os = "linux"))] { let _ = web; true }
    #[cfg(target_os = "linux")] {
        use std::os::unix::fs::MetadataExt; let says = |f: &str| std::fs::read_to_string(format!("/proc/sys/{f}")).ok().and_then(|t| t.trim().parse::<i64>().ok());
        (unsafe { libc::geteuid() } == 0) || std::env::args().any(|a| a == "--no-sandbox") || web.with_file_name("chrome-sandbox").metadata().is_ok_and(|m| m.uid() == 0 && m.mode() & 0o4001 == 0o4001)
            || says("kernel/apparmor_restrict_unprivileged_userns").unwrap_or(0) == 0 && says("kernel/unprivileged_userns_clone").unwrap_or(1) != 0 && says("user/max_user_namespaces").unwrap_or(1) != 0
    }
}
pub fn tools(tab: &str) -> String { format!("{tab}#tools") }
/// Sites on the internet are laid out for at least this width, however narrow the pane.
const DESKTOP: f64 = 1040.0;
/// A zoom level in percent.
pub fn percent(level: f64) -> i32 { (1.2f64.powf(level) * 100.0).round() as i32 }
/// The level at which a pane this wide shows a page at its full width.
fn fitting(url: &str, w: f64) -> Option<f64> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?; let h = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?; let h = if h.starts_with('[') { h.split_inclusive(']').next()? } else { h.split(':').next()? }.to_lowercase();
    if matches!(&*h, "localhost" | "127.0.0.1" | "0.0.0.0" | "[::1]") || h.ends_with(".localhost") { return None; }
    Some(if w < DESKTOP { (w / DESKTOP).max(0.4).ln() / 1.2f64.ln() } else { 0.0 })
}
/// A page's site, which is what its tab is called.
pub fn host(u: &str) -> Option<String> {
    let (s, rest) = u.split_once("://")?;
    if s == "file" { return rest.rsplit('/').find(|p| !p.is_empty()).map(|p| p.replace("%20", " ")); }
    let h = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    Some(h.strip_prefix("www.").unwrap_or(h).to_owned()).filter(|h| !h.is_empty())
}
pub fn unhex(t: &str) -> Vec<u8> { t.as_bytes().chunks(2).filter_map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect() }
pub fn is_blank(u: &str) -> bool { u.trim().is_empty() || u == "about:blank" }
/// What was typed in the address field, as an address: that itself, a file, or a search for it.
pub fn address(t: &str, set: &Value) -> Option<String> {
    let t = t.trim();
    if is_blank(t) { return None; }
    if t.starts_with('/') { return Some(format!("file://{}", escape(t, true))); }
    if cfg!(windows) && t.len() > 2 && t.as_bytes()[0].is_ascii_alphabetic() && matches!(&t.as_bytes()[1..3], b":\\" | b":/") { return Some(format!("file:///{}", escape(&t.replace('\\', "/"), true))); }
    let scheme = t.split_once(':').filter(|(s, _)| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"+-.".contains(&c)) && s.as_bytes()[0].is_ascii_alphabetic());
    if let Some((s, rest)) = scheme { if rest.starts_with("//") || ["data", "about", "view-source", "chrome", "blob"].contains(&s.to_lowercase().as_str()) { return Some(t.into()); } }
    let host = t.split(['/', '?', '#']).next().unwrap_or("");
    let (name, port) = host.rsplit_once(':').filter(|p| !p.1.is_empty() && p.1.bytes().all(|c| c.is_ascii_digit())).map_or((host, None), |p| (p.0, Some(p.1)));
    let ip = name.parse::<std::net::Ipv4Addr>().is_ok() || name.starts_with('[') && name.ends_with(']');
    let local = name.eq_ignore_ascii_case("localhost") || name.ends_with(".localhost") || ip;
    let named = name.contains('.') && !name.starts_with('.') && !name.ends_with('.') && name.rsplit('.').next().is_some_and(|e| e.len() > 1 && e.chars().all(|c| c.is_alphabetic() || c == '-' || c.is_ascii_digit() && e.starts_with("xn--")));
    if !t.contains(char::is_whitespace) && (local || named || port.is_some() && !name.is_empty()) { return Some(format!("{}://{t}", if local || port.is_some() && !named { "http" } else { "https" })); }
    let own = set["customSearchUrl"].as_str().filter(|u| u.contains("%s"));
    let by = match set["searchEngine"].as_str() { Some("custom") if own.is_some() => own.unwrap(), Some("duckduckgo") => "https://duckduckgo.com/?q=%s", Some("brave") => "https://search.brave.com/search?q=%s", Some("startpage") => "https://www.startpage.com/do/search?q=%s", _ => "https://www.google.com/search?q=%s" };
    Some(by.replace("%s", &escape(t, false)))
}
fn escape(t: &str, path: bool) -> String { t.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~!*'()".contains(&b) || path && b"/%:@+,;=&$".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }

impl Web {
    pub fn page(&self, id: &str) -> Option<&Page> { self.pages.get(id) }
    /// Whether an agent is at work in it.
    pub fn steered(&self, id: &str) -> bool { self.pages.get(id).is_some_and(|p| p.steered.is_some_and(|t| t.elapsed() < Duration::from_secs(60))) }
    pub fn say(&mut self, id: &str, what: &str, mut v: Value) {
        if what == "cdp" && v["send"]["id"].as_u64().is_some_and(|n| n >= crate::hands::OURS) { if let Some(p) = self.pages.get_mut(id) { p.steered = Some(Instant::now()); } }
        v["do"] = what.into(); v["page"] = id.into();
        if crate::glass::near() && matches!(what, "move" | "press" | "wheel" | "key" | "type") { v["far"] = true.into(); }
        let Some(e) = &mut self.engine else { return };
        let mut t = v.to_string(); t.push('\n');
        if e.line.write_all(t.as_bytes()).is_err() { eprintln!("[web] the browser engine doesn't answer"); }
    }
    fn start(&mut self, k: f32) -> Result<(), String> {
        self.idle = None;
        if self.engine.is_some() { return Ok(()); }
        let mut own = built_in(); let turn = crate::driver::TURN.fetch_add(1, SeqCst) + 1;
        // Not without its sandbox: a browser of this computer has the system's leave for one.
        if own.as_ref().is_some_and(|w| !cages(w)) && self.browser.is_empty() { if crate::driver::browsers().is_empty() { return Err("This system doesn't let the built-in browser engine use its sandbox. Install Chrome, Chromium, Edge or Brave, or the .deb package of TerminalVibe, or start it with --no-sandbox".into()); } own = None; }
        let other = if !self.browser.is_empty() { Some(std::path::PathBuf::from(&self.browser)) } else if own.is_none() { Some(crate::driver::browsers().into_iter().next().ok_or("Web pages need terminalvibe-web and its files next to this program, or a browser like Chrome, Chromium, Edge or Brave on this computer")?.1) } else { None };
        self.alien = other.is_some();
        if let Some(exe) = other { if !std::mem::replace(&mut self.known, true) && self.way == 0 { self.way = crate::driver::draws(&exe); if self.way == crate::drawn::PICTURES { self.pictures = true; } } (self.proven, self.nudged, self.looks) = (false, self.way > 0, 0); self.here = false; self.since = Some(Instant::now()); let (child, line) = crate::driver::start(&exe, k, turn, self.takes_windows(), self.stage, self.way).map_err(|e| format!("{} could not start: {e}", exe.display()))?; self.engine = Some(Engine { child, line }); return Ok(()); }
        let exe = own.unwrap();
        let mut c = tv_core::sys::command(exe);
        // Pages are copied from the main memory: drawing them there is lighter than fetching them from a graphics card, unless that is wanted.
        if !engine_gpu() { c.arg("--disable-gpu"); }
        // In windows of their own pages are as large as the system says, not as this window does: here that is one and the same.
        self.given = 0; if self.slots.on() && cfg!(unix) { c.arg(format!("--force-device-scale-factor={k}")); }
        if tv_core::config::low_memory() { c.args(["--renderer-process-limit=1", "--process-per-site", "--enable-low-end-device-mode"]); }
        if std::env::args().any(|a| a == "--no-sandbox") { c.arg("--no-sandbox"); }
        if std::env::var_os("TERMINALVIBE_WEB_LOG").is_none() { c.stderr(Stdio::null()); }
        if self.host != 0 { c.env("TERMINALVIBE_WINDOW", self.host.to_string()); }
        let no = |e: std::io::Error| format!("The browser engine could not start: {e}");
        #[cfg(unix)] let (child, line, from) = {
            let (a, b) = std::os::unix::net::UnixStream::pair().map_err(no)?;
            (c.stdin(Stdio::from(std::os::fd::OwnedFd::from(b))).stdout(Stdio::null()).spawn().map_err(no)?, a.try_clone().map_err(no)?, a)
        };
        #[cfg(windows)] let (child, line, from) = { let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(no)?; let (i, o) = (child.stdin.take().unwrap(), child.stdout.take().unwrap()); (child, i, o) };
        let pid = child.id();
        std::thread::spawn(move || { for l in BufReader::new(from).lines().map_while(Result::ok) { if let Ok(v) = serde_json::from_str(&l) { if crate::driver::TURN.load(SeqCst) != turn { return; } tell(Ev::Web(v)); } } tell(Ev::WebOver(pid)); });
        self.engine = Some(Engine { child, line: Box::new(line) });
        Ok(())
    }
    /// A tab's page is on the screen, `w` × `h` pixels. It is loaded when it is first seen.
    pub fn show(&mut self, id: &str, url: &str, w: i32, h: i32, k: f32) -> Result<(), String> {
        let (w, h) = (w.max(1), h.max(1));
        let size = (w, h, k.to_bits());
        let p = self.pages.entry(id.into()).or_insert_with(|| Page { zoom: 100, url: url.into(), bar: Field { text: if is_blank(url) { String::new() } else { url.into() }, ..Default::default() }, ..Default::default() });
        if !p.live {
            if is_blank(&p.url) || p.failed.is_some() { return Ok(()); }
            (p.live, p.shown, p.size, p.focus, p.heard, p.drawn) = (true, true, size, false, false, false);
            let url = p.url.clone(); if id != crate::blocks::PAGE { if std::mem::replace(&mut p.was, true) { crate::hands::fresh(id, &url); } crate::hands::number_for(id, &url); }
            if self.engine.is_none() && self.browser.is_empty() && self.exe().is_none() && crate::getweb::can() && built_in().is_none_or(|b| !cages(&b)) { let p = self.pages.get_mut(id).unwrap(); (p.live, p.failed) = (false, Some(Fault::Absent)); return if id == crate::blocks::PAGE { Err(String::new()) } else { Ok(()) }; }
            if let Err(e) = self.start(k) { let p = self.pages.get_mut(id).unwrap(); (p.live, p.failed) = (false, Some(Fault::Engine(e.clone()))); return Err(e); }
            let win = self.slot(id, w, h); let mute = self.pages.get_mut(id).is_some_and(|p| { p.sound = false; p.mute }); self.say(id, "open", json!({ "url": url, "w": w, "h": h, "k": k, "win": win })); if mute { self.say(id, "mute", json!({ "on": true })); }
            return Ok(());
        }
        self.slots.size(id, (w, h));
        if std::mem::replace(&mut p.size, size) != size { p.sized = Some(Instant::now()); self.say(id, "size", json!({ "w": w, "h": h, "k": k })); crate::hands::event(id, "state", json!({ "w": w as f32 / k, "h": h as f32 / k })); }
        if !std::mem::replace(&mut self.pages.get_mut(id).unwrap().shown, true) { self.say(id, "show", json!({ "on": true })); }
        Ok(())
    }
    pub fn pictures(&self) -> bool { !self.takes_windows() }
    /// Whether the windows of the user's browser come into this one.
    fn takes_windows(&self) -> bool { !self.pictures && self.slots.on() }
    /// One didn't: from now on it has none, and sends pictures.
    pub fn windowless(&mut self) { if self.alien && !std::mem::replace(&mut self.pictures, true) { eprintln!("[web] the browser's window was not found: it sends pictures from now on"); self.other(self.browser.clone()); } }
    pub fn check(&mut self, id: &str, at: Option<Instant>) { if let Some(p) = self.pages.get_mut(id) { p.check = at; } }
    /// What the screen shows where that page is: its color, if it is all one. None: that can't be told now.
    pub fn blank(&self, id: &str) -> Option<Option<u32>> {
        // To try this out: `TERMINALVIBE_WEB_BLANK=2` acts as if nothing showed until the second other way, `9` until the window was set up once more.
        static ACT: std::sync::LazyLock<u32> = std::sync::LazyLock::new(|| std::env::var("TERMINALVIBE_WEB_BLANK").ok().and_then(|n| n.parse().ok()).unwrap_or(0)); if if *ACT == 9 { !self.nudged } else { self.way < *ACT } { return Some(Some(0)); }
        self.slots.plain(id).map(|g| crate::drawn::flat(crate::drawn::upper(&g.2, g.0, g.1), 0))
    }
    /// It draws: nothing to look after any more.
    pub fn drawn(&mut self, id: &str) { if let Some(p) = self.pages.get_mut(id) { (p.check, p.drawn) = (None, true); } if std::mem::replace(&mut self.proven, true) { return; } if self.way > 0 { eprintln!("[web] the browser draws in its window now, by way {}", self.way); if let Some(e) = self.exe() { crate::driver::drew(&e, if self.way == crate::drawn::FRESH { 0 } else { self.way }); } } }
    /// What draws the pages, if it is a browser of the user's.
    pub fn exe(&self) -> Option<std::path::PathBuf> { if self.browser.is_empty() { crate::driver::browsers().into_iter().next().map(|b| b.1) } else { Some((&self.browser).into()) } }
    /// It doesn't: the browser starts in the next way.
    pub fn otherwise(&mut self) {
        self.way += 1; if self.way == crate::drawn::PLAIN && !cfg!(windows) { self.way += 1; } eprintln!("[web] the browser's window shows nothing: way {} now", self.way);
        if self.way >= crate::drawn::PICTURES { if let Some(e) = self.exe() { crate::driver::drew(&e, crate::drawn::PICTURES); } self.pictures = true; } self.other(self.browser.clone());
    }
    /// Whether the keyboard goes to the page's own window. (A browser of the user's would take shortcuts of ours for its own: it is told of keys by us.)
    pub fn typed(&self, id: &str) -> bool { !self.alien && self.page(id).is_some_and(|p| p.direct) }
    /// Its own windows are here, and the user's browser in them.
    pub fn guest(&self, id: &str) -> bool { self.alien && self.page(id).is_some_and(|p| p.direct) }
    /// A window for a page, if pages have some here. And one that waits, for what that page opens.
    fn slot(&mut self, id: &str, w: i32, h: i32) -> Option<u64> {
        let win = if id == crate::blocks::PAGE || !self.slots.on() || self.alien && self.pictures { None } else { self.slots.open(id, (w, h), self.alien) }; if let Some(p) = self.pages.get_mut(id) { p.direct = win.is_some(); p.taken = 0; p.keys = Value::Null; } if win.is_some() && !self.alien { self.spare(); } win
    }
    fn spare(&mut self) { let n = self.slots.spare(); if n != self.given { self.given = n; self.say("", "spare", json!({ "win": n })); } }
    /// Developer tools of a tab's page: a page of their own.
    pub fn open_tools(&mut self, tab: &str, w: i32, h: i32, k: f32, at: Option<(i32, i32)>) {
        let id = tools(tab);
        let mut v = json!({ "of": tab, "w": w.max(1), "h": h.max(1), "k": k });
        if let Some((x, y)) = at { v["x"] = x.into(); v["y"] = y.into(); }
        let p = self.pages.entry(id.clone()).or_insert_with(|| Page { zoom: 100, ..Default::default() });
        let new = !p.live; (p.live, p.shown, p.size) = (true, true, (w.max(1), h.max(1), k.to_bits()));
        if new { v["win"] = self.slot(&id, w.max(1), h.max(1)).into(); } self.say(&id, "tools", v);
    }
    /// A window that a page has opened: its page exists already, under another name.
    pub fn adopt(&mut self, id: &str, url: &str, win: u64, own: bool) { let direct = if own { self.slots.open(id, (800, 600), true).is_some() } else { self.slots.took(id, win) }; if direct && !own { self.spare(); } self.pages.insert(id.into(), Page { live: true, shown: true, direct, zoom: 100, url: url.into(), bar: Field { text: url.into(), ..Default::default() }, ..Default::default() }); }
    /// Pages other than these are out of sight, and stop drawing.
    pub fn only(&mut self, seen: &[String]) { self.seen = seen.to_vec(); self.again(); }
    pub fn again(&mut self) {
        let mut seen = self.seen.clone(); if self.keep { seen.push(crate::blocks::PAGE.into()); } seen.extend(self.held.keys().cloned());
        let l: Vec<String> = self.pages.iter().filter(|(id, p)| p.live && p.shown && !seen.contains(id)).map(|p| p.0.clone()).collect();
        for id in l { self.pages.get_mut(&id).unwrap().shown = false; self.say(&id, "show", json!({ "on": false })); }
    }
    /// An agent uses this page: it is there from now on, and for a minute after, `w` × `h` pixels where nobody has seen it yet.
    pub fn hold(&mut self, id: &str, url: &str, w: i32, h: i32, k: f32) -> bool {
        self.held.insert(id.into(), Instant::now() + Duration::from_secs(60)); let size = self.pages.get(id).map(|p| p.size).filter(|s| s.0 > 1 && s.1 > 1); let (w, h) = if self.seen.iter().any(|s| s == id) { (w, h) } else { size.map_or((w, h), |s| (s.0, s.1)) };
        let _ = self.show(id, url, w, h, k); let Some(p) = self.pages.get_mut(id).filter(|p| p.live) else { return false }; if !std::mem::replace(&mut p.heard, true) { if let Some(n) = crate::hands::number(id) { crate::hands::listen(n); } } true
    }
    /// How big a page is, in its own pixels, and whether there is one.
    pub fn extent(&self, id: &str) -> (f32, f32, bool) { self.pages.get(id).map_or((0.0, 0.0, false), |p| { let k = f32::from_bits(p.size.2); if p.size.0 > 1 { (p.size.0 as f32 / k, p.size.1 as f32 / k, p.live) } else { (0.0, 0.0, p.live) } }) }
    pub fn go(&mut self, id: &str, url: &str) {
        let Some(p) = self.pages.get_mut(id) else { return };
        p.url = url.into(); p.bar = Field { text: url.into(), ..Default::default() }; (p.failed, p.tries, p.again) = (None, 0, None);
        if p.live { p.loading = true; self.say(id, "go", json!({ "url": url })); }
    }
    /// Pages that could not be loaded are tried again a few times: a server may be starting.
    pub fn tries_tick(&mut self, now: Instant) -> Option<Instant> {
        let due: Vec<(String, String)> = self.pages.iter_mut().filter(|p| p.1.again.is_some_and(|t| t <= now)).map(|(i, p)| { p.again = None; (i.clone(), p.url.clone()) }).collect(); for (id, url) in due { self.say(&id, "go", json!({ "url": url })); } self.pages.values().filter_map(|p| p.again).min()
    }
    pub fn close_tools(&mut self, tab: &str) { let id = tools(tab); if self.pages.remove(&id).is_some() { self.say(&id, "close", json!({})); } }
    pub fn close(&mut self, id: &str) {
        for id in [tools(id), id.to_owned()] { self.held.remove(&id); crate::hands::gone(&id); if self.pages.remove(&id).is_some_and(|p| p.live) { self.say(&id, "close", json!({})); } }
        if self.engine.is_some() && !self.pages.values().any(|p| p.live) { self.idle = Some(Instant::now() + Duration::from_secs(5)); }
    }
    /// Muted or not, for all of these: all are, once one still made sound.
    pub fn hush(&mut self, l: &[String]) {
        let on = l.iter().any(|id| self.pages.get(id).is_some_and(|p| !p.mute)); for id in l { if let Some(p) = self.pages.get_mut(id) { p.mute = on; if p.live { self.say(id, "mute", json!({ "on": on })); } } }
    }
    /// A page has arrived: with the graphics card there is a picture of it soon, or the card doesn't do.
    pub fn arrived(&mut self, id: &str) { if self.guest(id) && !self.page(id).is_some_and(|p| p.drawn) { self.check(id, Some(Instant::now() + Duration::from_millis(600))); } if engine_gpu() && std::env::var_os("TERMINALVIBE_WEB_GPU").is_none() { if let Some(p) = self.pages.get_mut(id).filter(|p| p.live && p.shown && !p.direct && p.pic.is_none() && p.due.is_none()) { p.due = Some(Instant::now() + Duration::from_secs(4)); } } }
    /// None came: the engine starts again without the card. True when that was so.
    pub fn without_card(&mut self) -> bool {
        let now = Instant::now(); let mut late = false; for p in self.pages.values_mut() { if p.pic.is_some() || p.direct || !p.live || !p.shown { p.due = None; } else if p.due.is_some_and(|t| t <= now) { p.due = None; late = true; } }
        if !late || !engine_gpu() { return false; } eprintln!("[web] nothing is drawn with the graphics card: without it from now on"); PLAIN.store(true, SeqCst); for p in self.pages.values_mut() { p.due = None; } self.other(self.browser.clone()); true
    }
    /// When to look at `rest` again.
    pub fn rests_at(&self) -> Option<Instant> { self.held.values().copied().chain(self.idle).chain(self.pages.values().filter_map(|p| p.due)).min() }
    /// No page for a while: the engine ends, and its memory is free again.
    pub fn rest(&mut self) { let now = Instant::now(); let n = self.held.len(); self.held.retain(|_, t| *t > now); if self.held.len() < n { self.again(); } if self.idle.is_none_or(|t| t > now) { return; } self.idle = None; if !self.pages.values().any(|p| p.live) { self.end(); } }
    /// The app ends: the engine may begin to, while other things are put away.
    pub fn bye(&mut self) { if self.engine.is_some() { self.say("", "end", json!({})); } }
    pub fn end(&mut self) { self.say("", "end", json!({})); if let Some(mut e) = self.engine.take() { std::thread::spawn(move || { for _ in 0..50 { if !matches!(e.child.try_wait(), Ok(None)) { return; } std::thread::sleep(std::time::Duration::from_millis(100)); } let _ = e.child.kill(); let _ = e.child.wait(); }); } }
    /// It has answered.
    pub fn answered(&mut self) { self.here = true; if self.stage > 0 { eprintln!("[web] the browser runs now, at the {} start", ["second", "third", "fourth"][self.stage.min(3) as usize - 1]); } }
    /// The engine has ended by itself. True when that was the one in use.
    pub fn over(&mut self, pid: u32) -> bool {
        if self.engine.as_ref().is_none_or(|e| e.child.id() != pid) { return false; }
        let mut code = None; if let Some(mut e) = self.engine.take() { if self.alien { for _ in 0..40 { code = e.child.try_wait().ok().flatten(); if code.is_some() { break; } std::thread::sleep(Duration::from_millis(5)); } } std::thread::spawn(move || e.child.wait()); }
        self.slots.over(); crate::hands::unanswered(None); let why = if self.alien { crate::driver::why(code) } else { String::new() };
        if self.alien {
            // (Some answer, and fall over what they find in their profile a moment later.)
            let soon = !self.here || self.since.is_some_and(|t| t.elapsed() < Duration::from_secs(6));
            eprintln!("[web] the browser stopped{}. {why}", if self.here { "" } else { " before it said anything" });
            // It is tried again in other ways: with less asked of it, then with an empty profile, then without windows.
            if soon && self.stage < 3 { self.stage += 1; if self.stage == 3 { self.pictures = true; } for p in self.pages.values_mut() { (p.live, p.pic, p.loading, p.picking, p.shown, p.failed) = (false, None, false, false, false, None); } return true; }
            if soon { self.stage = 0; self.pictures = self.way == crate::drawn::PICTURES; }
        }
        for p in self.pages.values_mut().filter(|p| p.live) { (p.live, p.pic, p.loading, p.picking) = (false, None, false, false); p.failed = Some(Fault::Engine(if !self.alien { "The browser engine stopped.".into() } else if self.here && self.since.is_some_and(|t| t.elapsed() >= Duration::from_secs(6)) { format!("The browser stopped. {why}") } else { format!("The browser stops as soon as it is started. Is it one based on Chromium? {why}") })); }
        true
    }
    pub fn focus(&mut self, on: Option<&str>) {
        let l: Vec<(String, bool)> = self.pages.iter().filter(|(id, p)| p.live && (p.focus != (Some(id.as_str()) == on) || p.retell)).map(|(id, _)| (id.clone(), Some(id.as_str()) == on)).collect();
        for (id, v) in l { let p = self.pages.get_mut(&id).unwrap(); p.focus = v; p.retell = false; if p.direct { p.told_at = Some(Instant::now()); if !v && self.slots.here() { self.slots.untype(); } } self.say(&id, "focus", json!({ "on": v })); }
    }
    /// The keys that are the app's in a page with a window of its own.
    pub fn keys(&mut self, id: &str, l: Value) { let Some(p) = self.pages.get_mut(id).filter(|p| p.direct && p.keys != l) else { return }; p.keys = l.clone(); self.say(id, "keys", json!({ "l": l })); }
    /// It may not have it any more: then it is told again.
    pub fn forget_keys(&mut self, id: &str) { if let Some(p) = self.pages.get_mut(id) { p.retell = true; } }
    /// It took the keyboard: whether nobody had told it to.
    pub fn got_keys(&mut self, id: &str) -> bool { self.pages.get_mut(id).is_some_and(|p| { p.focus = true; p.told_at.take().is_none_or(|t| t.elapsed() > Duration::from_millis(400)) }) }
    /// Pages to be drawn though nobody sees them, for an agent.
    pub fn unseen(&self, id: &str) -> Option<(i32, i32)> { self.held.contains_key(id).then(|| self.pages.get(id).map(|p| (p.size.0, p.size.1))).flatten() }
    pub fn seen(&self, id: &str) -> bool { self.seen.iter().any(|s| s == id) }
    pub fn put(&mut self, id: &str, c: Picture) { if let Some(p) = self.pages.get_mut(id) { p.news = vec![Rect::new(0, 0, c.w, c.h)]; p.pic = Some(c); } }
    /// Another engine from now on: the pages load again in it, once they are seen.
    pub fn other(&mut self, browser: String) {
        if browser != self.browser { self.stage = 0; self.pictures = false; (self.way, self.known) = (0, false); } self.browser = browser; if self.engine.is_none() { for p in self.pages.values_mut().filter(|p| matches!(p.failed, Some(Fault::Engine(_) | Fault::Absent))) { p.failed = None; } return; } crate::driver::TURN.fetch_add(1, SeqCst); self.end(); self.slots.over(); crate::hands::unanswered(None); self.pages.retain(|id, _| !id.ends_with("#tools"));
        for p in self.pages.values_mut() { (p.live, p.pic, p.loading, p.picking, p.shown, p.failed) = (false, None, false, false, false, None); p.check = None; }
    }
    pub fn picture(&mut self, id: &str, v: &Value) {
        let Some(e) = &self.engine else { return };
        let n = |k: &str| v[k].as_i64().unwrap_or(0);
        if let Some(p) = self.pages.get_mut(id) { if let Some(c) = Picture::open(&e.child, n("fd"), n("w") as i32, n("h") as i32) { p.news = vec![Rect::new(0, 0, c.w, c.h)]; p.pic = Some(c); } }
    }
    /// A picture of a page, to be copied: its width, height and RGBA.
    pub fn copied(&self, v: &Value) -> Option<(usize, usize, Vec<u8>)> {
        let n = |k: &str| v[k].as_i64().unwrap_or(0);
        let p = Picture::open(&self.engine.as_ref()?.child, n("fd"), n("w") as i32, n("h") as i32)?;
        let From::Engine(m) = &p.mem else { return None }; Some((p.w as usize, p.h as usize, unsafe { std::slice::from_raw_parts(m.at.add(HEAD), p.w as usize * p.h as usize * 4) }.to_vec()))
    }
    pub fn zoom(&mut self, id: &str, by: i32) {
        let Some(p) = self.pages.get_mut(id) else { return };
        let level = if by == 0 { 0.0 } else { (p.level + by as f64 * 0.5).clamp(-5.0, 5.0) }; p.hand = level.abs() > 0.01 || p.wide() < DESKTOP; self.zoom_to(id, level);
    }
    /// The toolbar's zoom was clicked: as if the user had never picked one.
    pub fn unzoom(&mut self, id: &str) { if let Some(p) = self.pages.get_mut(id) { (p.hand, p.fit) = (false, 0.0); self.zoom_to(id, 0.0); self.fit(id); } }
    /// A narrow pane shows a site smaller rather than as on a phone.
    pub fn fit(&mut self, id: &str) {
        let Some(p) = self.pages.get_mut(id).filter(|p| p.live && !p.hand) else { return }; let Some(l) = fitting(&p.url, p.wide()) else { return }; let old = p.level; p.fit = l;
        if (old - l).abs() > 0.01 { self.zoom_to(id, l); }
    }
    /// Pages whose pane has had its size for a moment; else when to look again.
    pub fn settled(&mut self, now: Instant) -> (Vec<String>, Option<Instant>) {
        let mut l = vec![]; let mut next = None; for (id, p) in &mut self.pages { if let Some(t) = p.sized { let t = t + Duration::from_millis(120); if t <= now { p.sized = None; l.push(id.clone()); } else { next = Some(next.map_or(t, |n: Instant| n.min(t))); } } } (l, next)
    }
    /// The engine tells its zoom only when a page loads: whoever reckons with it hears of it here.
    pub fn zoom_to(&mut self, id: &str, level: f64) {
        if let Some(p) = self.pages.get_mut(id) { p.told(level); } if let Some(n) = crate::hands::number(id) { tv_core::page::zoomed(n, level); }
        self.say(id, "zoom", json!({ "level": level }));
    }
    /// The engine has zoomed a page, with a wheel the page had no use for.
    pub fn zoomed_itself(&mut self, id: &str, level: f64) { if let Some(p) = self.pages.get_mut(id) { p.told(level); p.hand = level.abs() > 0.01 || p.wide() < DESKTOP; } if let Some(n) = crate::hands::number(id) { tv_core::page::zoomed(n, level); } }
    /// A script in the page; what it returns arrives as `cdp` with this number.
    pub fn run(&mut self, id: &str, n: u32, code: &str) { self.say(id, "cdp", json!({ "send": { "id": n, "method": "Runtime.evaluate", "params": { "expression": code, "awaitPromise": true, "returnByValue": true, "userGesture": true } } })); }

    /// The engine's own menu, if it is open, goes away.
    pub fn unmenu(&mut self) -> bool { let Some(id) = self.own_menu.take() else { return false }; self.say(&id, "unmenu", json!({})); true }

    // ── Mouse and keys ──
    pub fn mouse(&mut self, id: &str, what: &str, x: i32, y: i32, k: f32, m: ModifiersState, mut v: Value) {
        let Some(p) = self.pages.get_mut(id) else { return };
        if what == "press" { let bit = 1 << (4 + v["b"].as_u64().unwrap_or(0).min(2)); if v["up"] == true { p.buttons &= !bit; } else { p.buttons |= bit; } }
        v["x"] = ((x as f32 / k) as i32).into(); v["y"] = ((y as f32 / k) as i32).into(); v["m"] = (flags(m) | p.buttons | if v["fine"] == true { 1 << 14 } else { 0 }).into(); // moved by fingers: not made smooth once more
        self.say(id, what, v);
    }
    pub fn key(&mut self, id: &str, e: &KeyEvent, m: ModifiersState) {
        let up = e.state == ElementState::Released;
        let text = match (&e.logical_key, m.control_key() || m.super_key()) {
            (Key::Named(NamedKey::Enter), _) => "\r".into(),
            (_, false) => e.text.as_ref().filter(|t| !t.chars().any(|c| c < ' ' || c == '\u{7f}')).map(|t| t.to_string()).unwrap_or_default(),
            _ => String::new(),
        };
        #[cfg(target_os = "macos")] let code = e.physical_key.to_scancode().unwrap_or(0);
        #[cfg(target_os = "linux")] let code = e.physical_key.to_scancode().map_or(0, |c| c + 8);
        #[cfg(windows)] let code = e.physical_key.to_scancode().map_or(0, |c| (1 | (c & 0xff) << 16 | ((c > 0xff) as u32) << 24 | if up { 3 << 30 } else { 0 }) as i32); // as Windows' own messages say it
        let mut f = flags(m); if e.repeat { f |= 1 << 13; } if e.location == KeyLocation::Numpad { f |= 1 << 9; }
        self.say(id, "key", json!({ "vk": virtual_key(e), "code": code, "m": f, "text": text, "up": up, "key": match &e.logical_key { Key::Character(c) => c.to_string(), Key::Named(NamedKey::Space) => " ".into(), Key::Named(NamedKey::Super) => "Meta".into(), Key::Named(n) => format!("{n:?}"), Key::Dead(_) => "Dead".into(), _ => "Unidentified".into() }, "name": match e.physical_key { PhysicalKey::Code(KeyCode::SuperLeft) => "MetaLeft".into(), PhysicalKey::Code(KeyCode::SuperRight) => "MetaRight".into(), PhysicalKey::Code(c) => format!("{c:?}"), _ => String::new() } }));
    }
}
impl Drop for Web { fn drop(&mut self) { if self.engine.is_some() { self.say("", "end", json!({})); let mut e = self.engine.take().unwrap(); for _ in 0..150 { if !matches!(e.child.try_wait(), Ok(None)) { return; } std::thread::sleep(Duration::from_millis(10)); } } } }
fn flags(m: ModifiersState) -> u32 { [(m.shift_key(), 1), (m.control_key(), 2), (m.alt_key(), 3), (m.super_key(), 7)].iter().map(|(on, b)| (*on as u32) << b).sum() }
/// Windows' number of a key, which is what Chromium goes by.
fn virtual_key(e: &KeyEvent) -> i32 {
    use NamedKey::*;
    let pad = e.location == KeyLocation::Numpad;
    match &e.logical_key {
        Key::Named(n) => return match n {
            Backspace => 8, Tab => 9, Enter => 13, Shift => 16, Control => 17, Alt | AltGraph => 18, Pause => 19, CapsLock => 20, Escape => 27, Space => 32, PageUp => 33, PageDown => 34, End => 35, Home => 36,
            ArrowLeft => 37, ArrowUp => 38, ArrowRight => 39, ArrowDown => 40, PrintScreen => 44, Insert => 45, Delete => 46, Super => 91, ContextMenu => 93, NumLock => 144, ScrollLock => 145,
            F1 => 112, F2 => 113, F3 => 114, F4 => 115, F5 => 116, F6 => 117, F7 => 118, F8 => 119, F9 => 120, F10 => 121, F11 => 122, F12 => 123, _ => 0 },
        Key::Character(c) => { let c = c.chars().next().unwrap_or(' ').to_ascii_uppercase(); if c.is_ascii_uppercase() { return c as i32; } if c.is_ascii_digit() { return c as i32 + if pad { 48 } else { 0 }; } }
        _ => {}
    }
    if let PhysicalKey::Code(c) = e.physical_key { by_place(c) } else { 0 }
}
/// The same for a key that types no Latin letter: by its place.
fn by_place(c: KeyCode) -> i32 {
    use KeyCode::*;
    if let Some(i) = [Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9].iter().position(|k| *k == c) { return 48 + i as i32; }
    if let Some(i) = [KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO, KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ].iter().position(|k| *k == c) { return 65 + i as i32; }
    match c { Semicolon => 186, Equal => 187, Comma => 188, Minus => 189, Period => 190, Slash => 191, Backquote => 192, BracketLeft => 219, Backslash => 220, BracketRight => 221, Quote => 222, IntlBackslash => 226, NumpadMultiply => 106, NumpadAdd => 107, NumpadSubtract => 109, NumpadDecimal => 110, NumpadDivide => 111, _ => 0 }
}
/// Chromium's cursors.
pub fn cursor(n: u32) -> CursorIcon {
    use CursorIcon::*;
    match n { 1 => Crosshair, 2 => Pointer, 3 => Text, 4 => Wait, 5 => Help, 6 | 13 | 15 => EwResize, 7 | 10 | 14 => NsResize, 8 | 12 | 16 => NeswResize, 9 | 11 | 17 => NwseResize, 18 => ColResize, 19 => RowResize, 20..=28 => AllScroll, 29 => Move, 30 => VerticalText, 31 => Cell, 32 => ContextMenu, 33 => Alias, 34 => Progress, 35 => NoDrop, 36 => Copy, 38 => NotAllowed, 39 => ZoomIn, 40 => ZoomOut, 41 => Grab, 42 => Grabbing, _ => Default }
}

// ── History ──
pub const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
pub const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/// "Today", and the time.
pub fn when(ms: i64) -> (String, String) {
    let at = |s: i64| unsafe { let mut t: libc::tm = std::mem::zeroed(); tv_core::sys::libc::localtime_r(&s, &mut t); t };
    let (t, now) = (at(ms / 1000), tv_core::util::now_ms() as i64 / 1000);
    let same = |a: &libc::tm| (a.tm_year, a.tm_yday) == (t.tm_year, t.tm_yday);
    let day = if same(&at(now)) { "Today".into() } else if same(&at(now - 86400)) { "Yesterday".into() } else { format!("{}, {} {}", DAYS[t.tm_wday as usize % 7], MONTHS[t.tm_mon as usize % 12], t.tm_mday) };
    (day, format!("{:02}:{:02}", t.tm_hour, t.tm_min))
}
/// Date and time in full: "12/25/2026, 6:22:06 AM".
pub fn full(ms: i64) -> String { let t = tm(ms); format!("{}/{}/{}, {}:{:02}:{:02} {}", t.tm_mon + 1, t.tm_mday, t.tm_year + 1900, (t.tm_hour + 11) % 12 + 1, t.tm_min, t.tm_sec, if t.tm_hour < 12 { "AM" } else { "PM" }) }
pub fn tm(ms: i64) -> libc::tm { let s = ms.div_euclid(1000); unsafe { let mut t: libc::tm = std::mem::zeroed(); tv_core::sys::libc::localtime_r(&s, &mut t); t } }
/// When the day of a time began.
pub fn day_start(ms: i64) -> i64 { let s = ms / 1000; let t = unsafe { let mut t: libc::tm = std::mem::zeroed(); tv_core::sys::libc::localtime_r(&s, &mut t); t }; (s - (t.tm_hour as i64 * 3600 + t.tm_min as i64 * 60 + t.tm_sec as i64)) * 1000 }
/// Where developer tools open: as last time.
pub fn dock() -> &'static str { let t = std::fs::read_to_string(tv_core::util::config_dir().join("browser-tools")).unwrap_or_default(); ["right", "left", "external"].into_iter().find(|d| *d == t.trim()).unwrap_or("bottom") }
pub fn save_dock(d: &str) { tv_core::config::write_text(&tv_core::util::config_dir().join("browser-tools"), d); }
const HISTORY: &str = "terminalvibe.browserHistory";
/// Most recent first: address, title, when.
pub fn history() -> Vec<Value> { tv_core::store::json(HISTORY).or_else(|| tv_core::config::read_json(&tv_core::util::config_dir().join("browser-history.json"))).and_then(|v| v.as_array().cloned()).unwrap_or_default() }
pub fn save_history(l: Vec<Value>) { tv_core::store::set_json(HISTORY, &Value::Array(l)); }
pub fn remember(url: &str, title: &str) {
    if !(url.starts_with("http://") || url.starts_with("https://") || url.starts_with("file://")) { return; }
    let mut l = history();
    let old = l.iter().position(|h| h["url"] == url).map(|i| l.remove(i));
    let title = if title.is_empty() { old.as_ref().and_then(|o| o["title"].as_str()).unwrap_or("") } else { title };
    l.insert(0, json!({ "url": url, "title": title, "ts": tv_core::util::now_ms() })); l.truncate(1000);
    save_history(l);
}
#[cfg(test)]
mod fits { use super::*; #[test] fn narrow() { assert!(fitting("http://localhost:3000/x", 400.0).is_none() && fitting("http://[::1]:80/", 400.0).is_none() && fitting("file:///a", 400.0).is_none()); assert_eq!((percent(fitting("https://a.org", 520.0).unwrap()), percent(fitting("https://a.org", 100.0).unwrap()), percent(fitting("https://a.org:81/", 1200.0).unwrap())), (50, 40, 100)); } }
#[cfg(test)]
mod tests {
    #[test]
    fn addresses() {
        let a = |t: &str| super::address(t, &serde_json::json!({ "searchEngine": "duckduckgo" })).unwrap_or_default();
        assert_eq!(a("example.com"), "https://example.com"); assert_eq!(a("localhost:3000/x"), "http://localhost:3000/x"); assert_eq!(a("127.0.0.1:8765/index.html"), "http://127.0.0.1:8765/index.html");
        assert_eq!(a("http://a b"), "http://a b"); assert_eq!(a("rust lang"), "https://duckduckgo.com/?q=rust%20lang"); assert_eq!(a("what is 1.5"), "https://duckduckgo.com/?q=what%20is%201.5"); assert_eq!(a("3.14"), "https://duckduckgo.com/?q=3.14");
        assert_eq!(a("/tmp/a b.html"), "file:///tmp/a%20b.html"); assert_eq!(a("  "), ""); assert_eq!(a("about:blank"), ""); assert_eq!(a("mybox:8080"), "http://mybox:8080"); assert_eq!(a("why: because"), "https://duckduckgo.com/?q=why%3A%20because");
    }
}
