//! TerminalVibe without a browser engine: the window, its workspaces, tabs, splits and terminals, drawn here.
//! The complete app (chats, web tabs, tasks, settings) is `terminalvibe-desktop`; both use the same saved workspaces.
#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(test)] mod speed;
mod turn; mod keep; mod kitty; mod progress; mod sound; mod snapshot; mod panes; mod alerts; mod says; mod marks; mod review;
mod app; mod field; mod ask; mod back; mod chat; mod chips; mod chatmore; mod chatmenu; mod viewer; mod annotate; mod chatview; mod checks; mod schedule; mod snooze; mod speak; mod goals; mod held; mod room; mod skill; mod sources; mod login; mod cli; mod element; 
mod dictate; mod addmodel; mod getweb; mod hear; mod aloud; mod voices; mod whisper; mod blocks; mod code; mod driver; mod hands; mod hl; mod remote; mod pointer; mod ask_page; mod pagetalk; mod secret; mod graph; mod refs; mod phone; mod glass; mod reach; mod qr; #[cfg(windows)] mod caption; #[cfg(windows)] mod droptarget; #[cfg(target_os = "linux")] #[path = "dropx.rs"] mod droptarget; 

mod tty; mod veil; mod diffs; mod hunks; mod explorer; mod panel; mod edit; mod files; mod flow; mod groups; mod hints; mod keys; mod lay; mod logos; mod md; mod mdin; mod menu; mod model; mod models; mod motion; mod roll; mod palette; mod pics; mod picker; mod profiles; mod sheet;
mod page; mod shelf; mod pulls; mod foot; mod updates; mod agents; mod notices; mod settings; mod side; mod toasts; mod usage; mod tasks; mod trays; mod term; mod theme; mod thread; mod view; mod web; mod slot; mod drawn; mod embed;
use tv_ui::{deck, font, icons, paint, scroll}; #[cfg(windows)] use tv_ui::flip;
use app::App;
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tv_core::{config, host, terms};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy, OwnedDisplayHandle};
use winit::window::{Window, WindowId};

#[derive(Debug)]
pub enum Ev { News, /** A phone looks at the window; true: it has no picture yet. */ Glass(bool), /** Whether a page is all one color, by the browser's own picture of it. */ Shows(String, bool), /** A workspace went to the Claude in a terminal, or why it did not. */ Attached(String, Option<String>), /** What runs in each terminal, or else the folder it is in. */ Programs(Vec<(String, Option<String>, Option<String>)>), Phone(String, serde_json::Value, phone::Back), Refer(u64, refs::Found), Exit(String, String), Pasted(String, String), #[cfg(any(windows, target_os = "linux"))] Drag(droptarget::Drag), Freed, Attention, Quit, Finished(serde_json::Value), Go(String), Said(String, String, String), Web(serde_json::Value), WebOver(u32), /** One clicked in a page's own window. */ PageClick(u64), WebPic(String, i32, i32, Vec<u32>), WebCopy(pics::Pic), Look(String, i32, i32, Vec<u32>), Sheet(&'static str, serde_json::Value), /** How the download of a browser goes. */ Engine(serde_json::Value), File(ask::File, Result<Vec<std::path::PathBuf>, ()>), Chat(String, &'static str, serde_json::Value), ChatPic(String, String, Option<pics::Pic>), Site(String, Option<pics::Pic>), Agent(serde_json::Value), Hands(String, String, serde_json::Value), Pointer(serde_json::Value), Pilot(serde_json::Value), Secret(serde_json::Value), Dead(String) }
pub static PROXY: OnceLock<EventLoopProxy<Ev>> = OnceLock::new();
pub fn tell(e: Ev) { if let Some(p) = PROXY.get() { let _ = p.send_event(e); } }
/// The app's shortcuts: name, keys, and what they do. The user's own come from the saved settings.
pub const SHORTCUTS: &[(&str, &str, &str)] = &[
    ("newTerminal", "Ctrl+Shift+T", "New terminal"), ("closeTerminal", "Ctrl+Shift+W", "Close terminal"), ("splitH", "Ctrl+Shift+D", "Split horizontal"), ("splitV", "Ctrl+Shift+E", "Split vertical"), ("search", "Ctrl+Shift+F", "Search"),
    ("tabSearch", "Ctrl+Shift+O", "Search tabs"), ("commandPalette", "Ctrl+Shift+K", "Command palette"), ("snippets", "Ctrl+Shift+Y", "Snippets"), ("browserTab", "Ctrl+Shift+B", "New browser tab"), ("copy", "Ctrl+Shift+C", "Copy selection"),
    ("paste", "Ctrl+Shift+V", "Paste"), ("nextTab", "Ctrl+PageDown", "Next tab"), ("prevTab", "Ctrl+PageUp", "Previous tab"), ("focusLeft", "Alt+H", "Focus left pane"), ("focusDown", "Alt+J", "Focus down pane"),
    ("focusUp", "Alt+K", "Focus up pane"), ("focusRight", "Alt+L", "Focus right pane"), ("moveTabRight", "Ctrl+Shift+PageDown", "Move tab right"), ("moveTabLeft", "Ctrl+Shift+PageUp", "Move tab left"), ("nextWorkspace", "Ctrl+Alt+PageDown", "Next workspace"),
    ("prevWorkspace", "Ctrl+Alt+PageUp", "Previous workspace"), ("multiSelect", "Ctrl+Alt+Click", "Select several terminals"), ("maximizeTab", "Ctrl+Shift+M", "Maximize / restore tab"), ("profiles", "Ctrl+Shift+P", "Profiles"), ("toggleSidebar", "Ctrl+Shift+S", "Toggle sidebar"),
    ("quitApp", "Ctrl+Shift+Q", "Quit application (press twice to quit)"), ("taskManager", "Ctrl+Shift+X", "Task manager"), ("threads", "Ctrl+Shift+H", "Threads sidebar"), ("pullRequests", "Ctrl+Shift+G", "Pull requests"), ("issues", "Ctrl+Shift+L", "Issues"),
    ("usageLimits", "Ctrl+Shift+U", "Usage limits"), ("streamerMode", "", "Toggle streamer mode"), ("dictation", "Ctrl+Alt+M", "Toggle dictation (mic)"), ("askBrowser", "Ctrl+Space", "Ask the browser (in a browser tab)"), ("switchWs1", "Alt+1", "Switch to workspace 1"),
    ("switchWs2", "Alt+2", "Switch to workspace 2"), ("switchWs3", "Alt+3", "Switch to workspace 3"), ("switchWs4", "Alt+4", "Switch to workspace 4"), ("switchWs5", "Alt+5", "Switch to workspace 5"), ("switchWs6", "Alt+6", "Switch to workspace 6"),
    ("switchWs7", "Alt+7", "Switch to workspace 7"), ("switchWs8", "Alt+8", "Switch to workspace 8"), ("switchWs9", "Alt+9", "Switch to workspace 9"),
    ("reopenTab", "Ctrl+Alt+R", "Reopen closed tab"), ("typeAll", "Ctrl+Alt+B", "Type in all terminals at once"), ("paneNumbers", "Ctrl+Alt+P", "Show pane numbers"), ("nextLayout", "Ctrl+Alt+O", "Next pane layout"), ("spreadPanes", "Ctrl+Alt+S", "Even out panes"),
    ("prevPrompt", "Ctrl+Shift+ArrowUp", "Previous command, or your message"), ("nextPrompt", "Ctrl+Shift+ArrowDown", "Next command, or your message"), ("copyOutput", "", "Copy last command's output"), ("copyMode", "Ctrl+Alt+C", "Copy mode (keyboard)"), ("pasteHistory", "Ctrl+Alt+V", "Paste history"),
    ("restartTerminal", "", "Restart terminal"), ("saveOutput", "", "Save terminal output"), ("logOutput", "", "Write terminal output to a file"), ("watchTalk", "", "Alert on new output"), ("watchHush", "", "Alert when quiet"), ("nextAlert", "Ctrl+Alt+A", "Next alert"), ("newChat", "Ctrl+Alt+N", "New chat"), ("openWork", "Ctrl+Alt+G", "Uncommitted changes"), ("reviewWork", "", "Review the uncommitted changes"),
    ("pickModel", "Ctrl+Alt+I", "Choose the chat's model"), ("effortUp", "Ctrl+Alt+K", "More reasoning (chat)"), ("effortDown", "Ctrl+Alt+J", "Less reasoning (chat)"), ("nextAccess", "Ctrl+Alt+Y", "Next access mode (chat)"), ("chatDetail", "Ctrl+Alt+U", "Show more or less of the work (chat)"), ("shortcutList", "Ctrl+Alt+H", "All shortcuts"),
    ("lastPane", "Ctrl+Alt+Z", "Last pane"), ("lastTab", "", "Last tab"), ("growLeft", "Alt+Shift+H", "Resize pane left"), ("growDown", "Alt+Shift+J", "Resize pane down"), ("growUp", "Alt+Shift+K", "Resize pane up"), ("growRight", "Alt+Shift+L", "Resize pane right"),
    ("swapNext", "", "Swap with the next pane"), ("swapPrev", "", "Swap with the previous pane"), ("rotatePanes", "", "Rotate panes"), ("layoutColumns", "", "Layout: even columns"), ("layoutRows", "", "Layout: even rows"), ("layoutMainLeft", "", "Layout: this pane left, the others beside it"),
    ("layoutMainTop", "", "Layout: this pane on top, the others below"), ("layoutTiled", "", "Layout: tiles"),
];
static WOKEN: AtomicBool = AtomicBool::new(false);
pub fn news() { if !WOKEN.swap(true, SeqCst) { tell(Ev::News); } }
/// Whether pages draw in windows of their own, as in any browser, and not through this one's. `TERMINALVIBE_DIRECT=0`: they don't.
#[cfg(target_os = "linux")] mod wayland;
#[cfg(target_os = "linux")] fn xkb() -> bool { [c"libxkbcommon-x11.so.0", c"libxkbcommon-x11.so"].iter().any(|l| !unsafe { libc::dlopen(l.as_ptr(), libc::RTLD_LAZY) }.is_null()) }
fn direct() -> bool { std::env::var("TERMINALVIBE_DIRECT").as_deref() != Ok("0") }
struct Here;
impl host::Host for Here {
    fn emit_all(&self, channel: &str, json: String) { if channel == "browser:pilot-event" { if let Ok(v) = serde_json::from_str(&json) { tell(Ev::Pilot(v)); } } }
    fn emit(&self, channel: &str, json: String) { if channel == "secret:request" { if let Ok(v) = serde_json::from_str(&json) { tell(Ev::Secret(v)); } return; } if channel == "agent:request" || channel == "browser:cursor-event" { if let Ok(v) = serde_json::from_str(&json) { tell(if channel == "agent:request" { Ev::Agent(v) } else { Ev::Pointer(v) }); } return; } if channel == "chat-sdk:event" { if let Ok(v) = serde_json::from_str::<serde_json::Value>(&json) { tell(Ev::Chat(v["key"].as_str().unwrap_or("").into(), "event", v)); } return; } if channel == "providers:update-progress" { if let Ok(v) = serde_json::from_str(&json) { tell(Ev::Chat(String::new(), "update-progress", v)); } return; } if channel == "stt:progress" { if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&json) { v["is"] = "progress".into(); tell(Ev::Chat(String::new(), "mic", v)); } return; } if channel == "claude-voice:ended" { return tell(Ev::Chat(String::new(), "mic", serde_json::json!({ "is": "ended" }))); } if channel == "terminal:finished" { if let Ok(v) = serde_json::from_str(&json) { tell(Ev::Finished(v)); } } if channel == "terminal:exit" { if let Ok(v) = serde_json::from_str::<serde_json::Value>(&json) { if let Some(id) = v["id"].as_str() { tell(Ev::Exit(id.into(), v["code"].to_string())); } } } }
    fn data(&self, id: &str, text: String) { term::data(id, text, news); }
    fn attention(&self) { tell(Ev::Attention); }
    fn mobile(&self, method: &str, args: serde_json::Value) -> tv_core::util::Res<serde_json::Value> { phone::call(method, args) }
    fn asset(&self, rel: &str) -> Option<Vec<u8>> { phone::asset(rel) }
}
const FRAME: Duration = Duration::from_millis(8);
type Surface = softbuffer::Surface<OwnedDisplayHandle, Arc<Window>>;
/// `beat`: the last paint waited for the screen, and the next one need not wait again.
struct Main { beat: bool, aside: Vec<u32>, #[cfg(windows)] flip: Option<flip::Flip>, /** How often the graphics card gave up: after the third time it is left alone. */ #[cfg(windows)] gave_up: u8, app: App, surface: Option<Surface>, painted: Instant, given_back: bool, /** When the code that only starting needed can go. */ lean: Option<Instant> }
/// `TERMINALVIBE_FRAMES=1`: how long each picture took goes to the errors: painting, handing over, waiting for the screen, and since the one before.
pub static FRAMES: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("TERMINALVIBE_FRAMES").is_some());
/// One line of that. `TERMINALVIBE_FRAMES=FILE`: into a file, for a Windows app has nowhere to write.
pub fn note(t: String) {
    static TO: std::sync::LazyLock<Option<std::sync::Mutex<std::fs::File>>> = std::sync::LazyLock::new(|| std::env::var_os("TERMINALVIBE_FRAMES").filter(|v| v != "1").and_then(|v| std::fs::File::create(v).ok()).map(std::sync::Mutex::new));
    match &*TO { Some(f) => { use std::io::Write; let _ = f.lock().unwrap().write_all((t + "\r\n").as_bytes()); } None => eprintln!("{t}") }
}
fn told(a: Instant, b: Instant, c: Instant, before: Instant, d: &[paint::Rect], flow: bool) { if *FRAMES { let ms = |d: Duration| d.as_secs_f64() * 1000.0; let area: i64 = d.iter().map(|r| r.w as i64 * r.h as i64).sum(); note(format!("[frame] flow={} paint={:.2} show={:.2} wait={:.2} since={:.2} area={area}", flow as u8, ms(b - a), ms(c - b), ms(c.elapsed()), ms(a.saturating_duration_since(before)))); } }
/// What kept the drawing thread for longer than it may, for the same list.
pub struct Stall(&'static str, Instant);
impl Stall { pub fn of(what: &'static str) -> Stall { Stall(what, Instant::now()) } }
impl Drop for Stall { fn drop(&mut self) { if *FRAMES { let t = self.1.elapsed(); if t > Duration::from_millis(3) { note(format!("[stall] {} {:.1}", self.0, t.as_secs_f64() * 1000.0)); } } } }
#[cfg(windows)] fn f_check() -> bool { static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("TERMINALVIBE_CHECK").is_some()); *ON }
impl Main {
    fn paint(&mut self) {
        #[cfg(windows)] if self.surface.is_none() { return self.paint_flip(); }
        let (Some(s), Some(w)) = (&mut self.surface, &self.app.window) else { return };
        let (Some(cw), Some(ch)) = (NonZeroU32::new(self.app.size.0 as u32), NonZeroU32::new(self.app.size.1 as u32)) else { return };
        if s.resize(cw, ch).is_err() { return; }
        let w = w.clone(); let (began, before) = (Instant::now(), self.painted);
        let Ok(mut b) = s.buffer_mut() else { return };
        // Two buffers in turn (Wayland) don't both have what was painted last: then it is painted aside, and copied.
        let d = if self.app.wayland { let n = b.len(); let age = (self.aside.len() == n) as u8; self.aside.resize(n, 0); let d = self.app.present(&mut self.aside, age); b.copy_from_slice(&self.aside); d } else { let age = b.age(); self.app.present(&mut b, age.min(1)) }; self.app.glass_painted(&b);
        self.app.rehover(); let made = Instant::now();
        w.pre_present_notify();
        let l: Vec<softbuffer::Rect> = d.iter().filter(|r| r.w > 0 && r.h > 0).map(|r| softbuffer::Rect { x: r.x as u32, y: r.y as u32, width: NonZeroU32::new(r.w as u32).unwrap(), height: NonZeroU32::new(r.h as u32).unwrap() }).collect();
        // While things move, all that changed goes over in one piece: the screen may be drawn between two.
        let flow = self.app.flowing(); let one = l.iter().copied().reduce(|a, b| { let (x, y) = (a.x.min(b.x), a.y.min(b.y)); let f = |n: u32| NonZeroU32::new(n).unwrap(); softbuffer::Rect { x, y, width: f((a.x + a.width.get()).max(b.x + b.width.get()) - x), height: f((a.y + a.height.get()).max(b.y + b.height.get()) - y) } });
        let _ = if d.is_empty() { b.present() } else if let (true, Some(r)) = (flow && l.len() > 1, one) { b.present_with_damage(&[r]) } else { b.present_with_damage(&l) }; let over = Instant::now();
        self.painted = Instant::now(); self.beat = false;
        // Right after the screen was drawn is the time to paint what it shows next.
        #[cfg(windows)] if flow || self.app.motion.busy(self.app.drag.is_some()) { let t = Instant::now(); unsafe { windows_sys::Win32::Graphics::Dwm::DwmFlush(); } if t.elapsed() > Duration::from_micros(300) { self.beat = true; self.painted = t - FRAME; self.app.motion.step(); } }
        told(began, made, over, before, &d, flow);
    }
    /// `TERMINALVIBE_CHECK=1`: what the card has drawn beside what the processor paints.
    #[cfg(windows)] fn check(&mut self) {
        let Some(card) = self.flip.as_ref().and_then(|f| f.read()) else { return }; if self.app.motion.show.fade.is_some() || self.app.motion.ghost.is_some() { return; } let (w, h) = self.app.size; if card.len() != (w * h) as usize { return; }
        let deck = self.app.fonts.deck.take(); let (show, behind, all, near, top, again) = (std::mem::take(&mut self.app.motion.show), std::mem::take(&mut self.app.motion.behind), self.app.all, self.app.near, self.app.top, self.app.again); let mut px = vec![0; card.len()]; self.app.all = true; self.app.present(&mut px, 0);
        (self.app.motion.show, self.app.motion.behind, self.app.all, self.app.near, self.app.top, self.app.again, self.app.fonts.deck) = (show, behind, all, near, top, again, deck);
        let far = |p: u32, q: u32| [16, 8, 0].iter().map(|s| ((p >> s & 255) as i32 - (q >> s & 255) as i32).abs()).max().unwrap(); let bad: Vec<i32> = px.iter().zip(&card).enumerate().filter(|p| far(*p.1.0, *p.1.1) > 6).map(|p| p.0 as i32).collect();
        note(format!("[check] {} differ {:?}", bad.len(), bad.iter().fold((w, h, 0, 0), |b, i| (b.0.min(i % w), b.1.min(i / w), b.2.max(i % w), b.3.max(i / w)))));
    }
    #[cfg(windows)] fn card(&self) -> bool { web::gpu() && self.gave_up < 3 }
    /// With the graphics card if it is wanted, or else, and if that fails, without.
    #[cfg(windows)] fn new_flip(&mut self, w: &Window, size: (i32, i32)) {
        self.flip = None; let Some(h) = hwnd(w) else { return };
        loop { let card = self.card(); match flip::Flip::new(h, size, self.app.theme.bg, card) { Ok(f) => { if *FRAMES { note(format!("[screen] {} {size:?} frame={:?}", if card { "graphics card" } else { "processor" }, self.app.motion.frame)); } self.flip = Some(f); return; } Err(e) => { note(format!("[screen] {e}")); if !card { return; } self.gave_up = 3; } } }
    }
    /// The same, for a window whose pictures take turns.
    #[cfg(windows)] fn paint_flip(&mut self) {
        let (size, Some(w)) = (self.app.size, self.app.window.clone()) else { return }; if size.0 <= 0 || size.1 <= 0 { return; }
        // Gone, as when the computer slept or the screens changed: a new one, with everything on it.
        if self.flip.as_ref().is_some_and(|f| f.card != self.card()) { self.flip = None; } if self.flip.is_none() { self.app.fonts.deck = None; self.new_flip(&w, size); self.aside.clear(); }
        let Some(f) = &mut self.flip else { self.painted = Instant::now(); return }; f.turn();
        let (began, before) = (Instant::now(), self.painted); let n = (size.0 * size.1) as usize; let flow; let made; let d;
        let done = if f.card {
            // It draws by itself: there is only a list of what.
            self.aside = vec![]; let deck = self.app.fonts.deck.get_or_insert_with(|| Box::new(deck::Deck::new(size))); deck.resize(size); let age = !deck.fresh as u8;
            d = self.app.present(&mut [], age); self.app.glass_painted(&[]); made = Instant::now(); let mut deck = self.app.fonts.deck.take().unwrap(); if *FRAMES { note(format!("[deck] {} quads in {} ops, {} new", deck.quads.len(), deck.ops.len(), deck.first.len())); } let r = f.draw(&mut deck, &d); self.app.fonts.deck = Some(deck); self.app.rehover(); r
        } else {
            self.app.fonts.deck = None; let age = (self.aside.len() == n) as u8; if age == 0 { self.aside = vec![0; n]; } d = self.app.present(&mut self.aside, age); self.app.glass_painted(&self.aside); self.app.rehover(); made = Instant::now(); f.show(&self.aside, size, &d)
        }; flow = self.app.flowing();
        if let Err(e) = done { note(format!("[screen] {e}")); if f.card { self.gave_up += 1; } self.flip = None; self.app.fonts.deck = None; self.app.all = true; }
        #[cfg(windows)] if f_check() { self.check(); }
        let over = Instant::now(); self.painted = over; self.beat = false;
        // Right after the screen took it is the time to paint what it shows next.
        if self.app.flowing() || self.app.motion.busy(self.app.drag.is_some()) { let t = Instant::now(); if self.flip.as_mut().is_some_and(|f| f.turn()) { self.beat = true; self.painted = t - FRAME; self.app.motion.step(); } }
        told(began, made, over, before, &d, flow);
    }
}
impl ApplicationHandler<Ev> for Main {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        #[cfg(target_os = "linux")] { self.app.wayland = winit::platform::wayland::ActiveEventLoopExtWayland::is_wayland(el); }
        if self.app.window.is_some() { return; }
        let m = el.primary_monitor().or_else(|| el.available_monitors().next());
        let (k, area) = m.as_ref().map_or((1.0, None), |m| (m.scale_factor(), Some(m.size().to_logical::<f64>(m.scale_factor()))));
        let (w, h) = area.filter(|a| a.width > 0.0).map_or((1200.0, 684.0), |a| (a.width.min(1200.0), a.height.min(684.0)));
        let mut at = Window::default_attributes().with_title("TerminalVibe").with_decorations(false).with_inner_size(LogicalSize::new(w, h)).with_min_inner_size(LogicalSize::new(600.0, 400.0)).with_window_icon(icon());
        if let (Some(m), Some(a)) = (&m, area) { let p = m.position(); at = at.with_position(PhysicalPosition::new(p.x + ((a.width - w) / 2.0 * k) as i32, p.y + ((a.height - h) / 2.0 * k) as i32)); }
        #[cfg(target_os = "linux")] { use winit::platform::x11::WindowAttributesExtX11; at = WindowAttributesExtX11::with_name(at, "terminalvibe-native", "terminalvibe-native"); }
        #[cfg(target_os = "linux")] { use winit::platform::wayland::WindowAttributesExtWayland; at = WindowAttributesExtWayland::with_name(at, "terminalvibe-native", "terminalvibe-native"); }
        #[cfg(windows)] { use winit::platform::windows::WindowAttributesExtWindows; at = at.with_drag_and_drop(false).with_undecorated_shadow(true).with_class_name("terminalvibe-native"); }
        let w = match el.create_window(at) { Ok(w) => Arc::new(w), Err(e) => { eprintln!("[window] {e}"); return el.exit(); } };
        w.set_ime_allowed(true);
        let s = w.inner_size();
        // `TERMINALVIBE_GDI=1`: the old way, which is also there for a Windows that can't do it.
        #[cfg(windows)] if std::env::var_os("TERMINALVIBE_GDI").is_none() { self.new_flip(&w, (s.width.max(1) as i32, s.height.max(1) as i32)); }
        #[cfg(windows)] let old = self.flip.is_none(); #[cfg(not(windows))] let old = true;
        if old { let c = softbuffer::Context::new(el.owned_display_handle()).expect("a display"); self.surface = Some(softbuffer::Surface::new(&c, w.clone()).expect("a surface")); }
        self.app.scale = w.scale_factor() as f32;
        self.app.size = (s.width as i32, s.height as i32);
        if let Some(s) = w.current_monitor().or(m.clone()).map(|m| m.size()).filter(|s| s.width > 0 && s.height > 0) { driver::SCREEN.store((s.width as u64) << 32 | s.height as u64, std::sync::atomic::Ordering::Relaxed); }
        if let Some(r) = w.current_monitor().or(m).and_then(|m| m.refresh_rate_millihertz()).filter(|r| *r > 20_000) { self.app.motion.frame = Duration::from_micros((1_000_000_000 / r as u64).clamp(if cfg!(windows) { 4_000 } else { 6_900 }, 16_700)); }
        #[cfg(windows)] caption::watch(&w); #[cfg(windows)] progress::bar::WINDOW.store(hwnd(&w).unwrap_or(0), Relaxed); #[cfg(any(windows, target_os = "linux"))] droptarget::watch(&w);
        #[cfg(target_os = "linux")] keep_still(&w);
        self.app.web.host = { use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle}; match w.window_handle().map(|h| h.as_raw()) { #[cfg(windows)] Ok(RawWindowHandle::Win32(h)) => h.hwnd.get() as u64, #[cfg(target_os = "linux")] Ok(RawWindowHandle::Xlib(h)) => h.window as u64, _ => 0 } };
        if direct() { self.app.web.slots = slot::Slots::new(&w); }
        self.app.window = Some(w);
        self.app.measure(); self.app.layout();
        self.app.gather(); self.paint(); self.app.place_pages();
    }
    fn user_event(&mut self, el: &ActiveEventLoop, e: Ev) {
        let _s = Stall::of("event");
        match e {
            Ev::News => { WOKEN.store(false, SeqCst); self.app.titles(); self.app.progress_look(); self.app.programs_soon(500); if self.app.refer_at.is_some() { self.app.refer_look(true); } }
            Ev::Exit(id, code) => self.app.exited(&id, &code),
            #[cfg(any(windows, target_os = "linux"))] Ev::Drag(d) => self.app.dragged_in(d),
            Ev::Pasted(to, t) => self.app.pasted(&to, &t),
            Ev::Freed => { self.given_back = false; self.painted = Instant::now(); }
            Ev::Attention => if let Some(w) = self.app.window.as_ref().filter(|_| !self.app.focused) { w.request_user_attention(Some(winit::window::UserAttentionType::Informational)); },
            Ev::Web(v) => self.app.web_said(&v),
            Ev::WebPic(id, w, h, px) => self.app.web.put(&id, web::Picture::own(w, h, px)), Ev::WebCopy(p) => app::clip_pic(p), Ev::Look(id, w, h, px) => self.app.looked(&id, w, h, px), Ev::Shows(id, plain) => self.app.compared(&id, plain),
            Ev::PageClick(w) => self.app.page_clicked(w), Ev::WebOver(pid) => if self.app.web.over(pid) { self.app.engine_over(); },
            Ev::Engine(v) => self.app.engine_told(v),
            Ev::Sheet(what, v) => { self.app.sheet(|s, a| { s.told(a, what, v); !s.over() }); }
            Ev::File(what, r) => self.app.file_came(what, r),
            Ev::Agent(v) => self.app.agent_asked(v), Ev::Hands(k, what, v) => self.app.hands(&k, &what, v), Ev::Pointer(v) => self.app.pointer_event(&v), Ev::Pilot(v) => self.app.pilot_said(&v), Ev::Secret(v) => self.app.secret_asked(v), Ev::Phone(m, v, b) => self.app.phone_asked(&m, v, b), Ev::Refer(n, f) => self.app.refer_found(n, f), Ev::Dead(id) => { self.app.ended.insert(id); },
            Ev::Programs(l) => self.app.programs_came(l),
            Ev::Glass(whole) => self.app.glass_asked(whole),
            Ev::Site(o, p) => self.app.site_came(o, p),
            Ev::Chat(id, what, v) => self.app.chat_said(&id, what, v), Ev::ChatPic(id, src, p) => self.app.chat_pic(&id, &src, p),
            Ev::Attached(id, bad) => self.app.attached(&id, bad),
            Ev::Finished(v) => self.app.finished(&v), Ev::Go(id) => self.app.go_to(&id), Ev::Said(id, t, more) => self.app.toast(toasts::Toast::new(toasts::Kind::Plain, t).more(&more).leads(id)),
            Ev::Quit => { over_soon(); self.app.save_now(); el.exit(); }
        }
    }
    fn window_event(&mut self, _el: &ActiveEventLoop, _w: WindowId, e: WindowEvent) {
        let _s = Stall::of("input");
        #[cfg(windows)] let sized = matches!(e, WindowEvent::Resized(_));
        let a = &mut self.app;
        match e {
            // Closed from the taskbar: the question must be seen. Closed twice: that is the answer.
            WindowEvent::CloseRequested => if a.dialog.as_ref().is_some_and(|d| d.act == app::Act::Quit) { a.answer(); } else {
                if let Some(w) = &a.window { if w.is_minimized() == Some(true) { w.set_minimized(false); } w.focus_window(); } a.act(app::Act::Quit, false);
            },
            // Minimized, a window on Windows has no size, or that of a title: nothing is laid out for it, or painted.
            WindowEvent::Resized(s) if s.width == 0 || s.height == 0 || a.window.as_ref().is_some_and(|w| w.is_minimized() == Some(true)) => a.hidden = true,
            WindowEvent::Resized(s) => { a.shown(); a.maximized = a.window.as_ref().is_some_and(|w| w.is_maximized()); a.resized(s); }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => { a.scale = scale_factor as f32; a.measure(); a.layout(); }
            WindowEvent::Moved(_) => a.motion.moved = true,
            // A page with a window of its own takes the keyboard from this one: that is still the app.
            WindowEvent::Focused(false) if a.web.slots.typing().is_some() => {}
            WindowEvent::Focused(on) => { if !on { self.lean = Some(Instant::now() + Duration::from_secs(10)); } let a = &mut self.app; if on { a.keys_back(); a.shown(); } a.focus_window(on); }
            #[cfg(windows)] WindowEvent::RedrawRequested if caption::TURN.swap(false, SeqCst) => {}
            WindowEvent::RedrawRequested => a.all = true,
            WindowEvent::ModifiersChanged(m) => { let m = held(m.state(), a); a.mods(m) }, WindowEvent::ThemeChanged(_) => a.relight(),
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => {
                a.keyed |= event.state.is_pressed(); use winit::keyboard::{Key, NamedKey};
                // The engine's own menu has no keyboard: any key puts it away, and Escape is for nothing else.
                if event.state.is_pressed() && !matches!(event.logical_key, Key::Named(NamedKey::Control | NamedKey::Shift | NamedKey::Alt | NamedKey::Super | NamedKey::AltGraph)) && a.web.unmenu() && event.logical_key == Key::Named(NamedKey::Escape) { return; }
                a.key(&event)
            }
            WindowEvent::Ime(i) => a.ime(i),
            WindowEvent::CursorMoved { position, .. } => a.moved(position),
            WindowEvent::CursorLeft { .. } => a.left(),
            WindowEvent::MouseInput { state, button, .. } => { a.keyed = false; if state.is_pressed() { a.web.unmenu(); } a.press(button, state) }
            WindowEvent::MouseWheel { delta, phase, .. } => a.scrolled(delta, phase == winit::event::TouchPhase::Ended),
            WindowEvent::DroppedFile(p) => a.dropped(p),
            WindowEvent::HoveredFile(_) => { a.files_over = true; a.drop_light(); } WindowEvent::HoveredFileCancelled => { a.files_over = false; a.drop_light(); }
            _ => {}
        }
        // While the system has the mouse, to pull the window's edge, it alone calls: then painting is now or never.
        #[cfg(windows)] if caption::HELD.load(SeqCst) { if sized { self.painted = Instant::now() - FRAME; } self.about_to_wait(_el); }
    }
    fn new_events(&mut self, _el: &ActiveEventLoop, _c: StartCause) {}
    /// All that happened is known: paint once, and say when to look again.
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if self.app.quit { alerts::asleep(); return el.exit(); } self.app.awake_tick();
        let now = Instant::now();
        let mut next: Option<Instant> = None;
        let mut by = |t: Instant| next = Some(next.map_or(t, |n| n.min(t)));
        if self.app.save_at.is_some_and(|t| t <= now && (!self.app.flowing() || now - t > Duration::from_secs(3))) { let _s = Stall::of("save"); self.app.save(); }
        if let Some(t) = self.app.save_at { by(t.max(now + Duration::from_millis(50))); }
        if self.app.programs_at.is_some_and(|t| t <= now) { self.app.programs(); }
        if let Some(t) = self.app.programs_at { by(t); }
        let s = Stall::of("ticks"); if !self.app.hidden { if let Some(t) = self.app.toasts_pass(now) { by(t); } }
        if let Some(t) = self.app.chats_tick(now) { by(t); } if let Some(t) = self.app.phone_tick(now) { by(t); }
        if !self.app.hidden { for t in [self.app.note_tick(now), self.app.web.tries_tick(now), self.app.shelf_tick(now), self.app.spins_tick(now), self.app.updates_tick(now)].into_iter().flatten() { by(t); } }
        if let Some(t) = self.app.hold_tick(now) { by(t); }
        if self.app.web.rests_at().is_some_and(|t| t <= now) { self.app.web.rest(); if self.app.web.without_card() { self.app.docks.clear(); self.app.all = true; self.app.layout(); } }
        if let Some(t) = self.app.drawn_tick(now) { by(t); } if let Some(t) = self.app.web.rests_at() { by(t); } if let Some(t) = self.app.keys_tick(now) { by(t); }
        self.app.site_icons(); self.app.blocks_sync(); self.app.blocks_end(); if let Some(t) = self.app.blocks_rest() { by(t); }
        if crate::veil::NEWS.swap(false, std::sync::atomic::Ordering::SeqCst) { self.app.all = true; } self.app.secrets_tick(); self.app.over_hover(); for t in [self.app.over_tick(now), self.app.ask_turns(now), self.app.fit_pages(now)].into_iter().flatten() { by(t); }
        for t in [self.app.copied_tick(now), self.app.web_loads(now), self.app.tips(now), self.app.drops(now), self.app.numbers_tick(now), self.app.turn_tick(now), self.app.alerts_tick(now), self.app.work_tick(now), self.app.snooze_tick(now), self.app.checks_tick(now), self.app.room_tick(now)].into_iter().flatten() { by(t); }
        if !self.app.hidden { if let Some(t) = self.app.sheet_tick(now) { by(t); } }
        drop(s); let s = Stall::of("motion"); if self.app.hidden { self.app.motion.show = Default::default(); } else if let Some(t) = self.app.motion_tick(now) { by(t); }
        drop(s); if self.app.blinks() { let t = self.app.caret_at + Duration::from_millis(600); if t <= now { self.app.blink(); by(now + Duration::from_millis(600)); } else { by(t); } } else if !self.app.blink_on { self.app.blink(); }
        if (self.app.tugs || self.app.grown) && now >= self.painted + FRAME { self.app.reshape(); }
        // The first change shows at once; more of them, as fast as a screen can.
        if self.app.hidden {}
        else if now < self.painted + FRAME && !self.app.due() { if self.app.pending() { by(self.painted + FRAME); } }
        else if now < self.painted + FRAME { by(self.painted + FRAME); }
        else if self.app.redrawing() { by(now + Duration::from_millis(6)); }
        else if self.app.gather() { let t = Instant::now(); self.paint(); self.app.place_pages(); self.app.motion.fingers.drew = Some((t, Instant::now())); self.given_back = false; if self.app.due() || self.app.motion.busy(self.app.drag.is_some()) { by(if self.beat { now } else { now + self.app.motion.frame }); } }
        else if self.app.pending() { by(now + Duration::from_millis(20)); }
        // Memory a flood of output needed goes back once it is quiet.
        if !self.given_back { let t = self.painted + Duration::from_secs(1); if t <= now { self.given_back = true; self.lean = self.lean.or(Some(now + Duration::from_secs(20))); self.app.rest(); #[cfg(all(unix, target_env = "gnu"))] unsafe { libc::malloc_trim(0); } } else { by(t); } }
        if let Some(t) = self.lean { if t > now { by(t); } else if self.given_back { self.lean = None; lighter(); } }
        el.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}
/// X11 throws away what a window shows whenever its size changes, unless it is told to keep it.
#[cfg(target_os = "linux")]
fn keep_still(w: &Window) {
    use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
    #[repr(C)] struct Attributes { back: libc::c_ulong, paper: libc::c_ulong, border: libc::c_ulong, line: libc::c_ulong, gravity: libc::c_int, more: [libc::c_ulong; 12] }
    let (Ok(RawDisplayHandle::Xlib(d)), Ok(RawWindowHandle::Xlib(h))) = (w.display_handle().map(|h| h.as_raw()), w.window_handle().map(|h| h.as_raw())) else { return }; let Some(d) = d.display else { return };
    unsafe {
        let l = libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_LAZY); if l.is_null() { return; } let (f, flush) = (libc::dlsym(l, c"XChangeWindowAttributes".as_ptr()), libc::dlsym(l, c"XFlush".as_ptr())); if f.is_null() || flush.is_null() { return; }
        let f: unsafe extern "C" fn(*mut libc::c_void, libc::c_ulong, libc::c_ulong, *mut Attributes) -> libc::c_int = std::mem::transmute(f); let flush: unsafe extern "C" fn(*mut libc::c_void) -> libc::c_int = std::mem::transmute(flush);
        // No background, and the picture stays at the top left.
        let mut a = Attributes { back: 0, paper: 0, border: 0, line: 0, gravity: 1, more: [0; 12] }; f(d.as_ptr(), h.window, 1 | 1 << 4, &mut a); flush(d.as_ptr());
    }
}
/// Where the mouse is in the window, asked right now.
#[cfg(target_os = "macos")]
pub fn pointer_now(w: &Window) -> Option<(i32, i32)> {
    #[repr(C)] struct P { x: f64, y: f64 }
    #[link(name = "ApplicationServices", kind = "framework")] unsafe extern "C" { fn CGEventCreate(s: *const libc::c_void) -> *const libc::c_void; fn CGEventGetLocation(e: *const libc::c_void) -> P; fn CFRelease(e: *const libc::c_void); }
    let p = unsafe { let e = CGEventCreate(std::ptr::null()); if e.is_null() { return None; } let p = CGEventGetLocation(e); CFRelease(e); p };
    let (k, o) = (w.scale_factor(), w.inner_position().ok()?); Some(((p.x * k) as i32 - o.x, (p.y * k) as i32 - o.y))
}
#[cfg(target_os = "linux")]
pub fn pointer_now(w: &Window) -> Option<(i32, i32)> {
    use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle}; use libc::{c_int, c_uint, c_ulong, c_void};
    let (RawDisplayHandle::Xlib(d), RawWindowHandle::Xlib(h)) = (w.display_handle().ok()?.as_raw(), w.window_handle().ok()?.as_raw()) else { return None }; let d = d.display?;
    unsafe {
        let l = libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_LAZY); if l.is_null() { return None; } let f = libc::dlsym(l, c"XQueryPointer".as_ptr()); if f.is_null() { return None; }
        let f: unsafe extern "C" fn(*mut c_void, c_ulong, *mut c_ulong, *mut c_ulong, *mut c_int, *mut c_int, *mut c_int, *mut c_int, *mut c_uint) -> c_int = std::mem::transmute(f);
        let (mut a, mut b, mut rx, mut ry, mut x, mut y, mut m) = (0, 0, 0, 0, 0, 0, 0); (f(d.as_ptr(), h.window, &mut a, &mut b, &mut rx, &mut ry, &mut x, &mut y, &mut m) != 0).then_some((x, y))
    }
}
#[cfg(windows)]
pub fn pointer_now(w: &Window) -> Option<(i32, i32)> {
    let mut p = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 }; if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p) } == 0 { return None; } let o = w.inner_position().ok()?; Some((p.x - o.x, p.y - o.y))
}
#[cfg(windows)] fn hwnd(w: &Window) -> Option<isize> { use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle}; match w.window_handle().ok()?.as_raw() { RawWindowHandle::Win32(h) => Some(h.hwnd.get()), _ => None } }
fn icon() -> Option<winit::window::Icon> {
    let n = 64;
    let mut px = vec![0x0d1017u32; n * n];
    let mut f = font::Fonts::none();
    let mut c = paint::Canvas::new(&mut px, n as i32, paint::Rect::new(0, 0, n as i32, n as i32), &mut f);
    let p = |x: f32, y: f32| (8.0 + (x - 30.0) * 0.109, 16.0 + (y - 55.0) * 0.109);
    c.poly(&[p(35.0, 60.0), p(315.0, 200.0), p(35.0, 340.0), p(35.0, 260.0), p(155.0, 200.0), p(35.0, 140.0)], 0xffffff);
    for y in [60.0, 260.0] { c.poly(&[p(228.0, y), p(465.0, y), p(465.0, y + 80.0), p(228.0, y + 80.0)], 0xffffff); }
    winit::window::Icon::from_rgba(px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect(), n as u32, n as u32).ok()
}
/// The program's own code and pictures leave this program's memory: the system still has them, and what is really in use comes back by itself.
#[cfg(target_os = "linux")]
fn lighter() {
    let (Ok(me), Ok(maps)) = (std::env::current_exe(), std::fs::read_to_string("/proc/self/maps")) else { return }; let me = me.to_string_lossy();
    for l in maps.lines().filter(|l| l.ends_with(&*me)) {
        // Only what nothing was ever written to: the code, and the first part. (The rest holds addresses the start filled in.)
        let f: Vec<&str> = l.split_whitespace().collect(); if !(f[1] == "r-xp" || f[1] == "r--p" && f[2].bytes().all(|c| c == b'0')) { continue; }
        if let Some((a, b)) = f[0].split_once('-').and_then(|(a, b)| Some((usize::from_str_radix(a, 16).ok()?, usize::from_str_radix(b, 16).ok()?))) { unsafe { libc::madvise(a as *mut _, b - a, libc::MADV_DONTNEED); } }
    }
}
#[cfg(not(target_os = "linux"))] fn lighter() {}
/// On a Mac the Command key does what Ctrl does elsewhere. In a terminal Ctrl is the shell's: there Command goes with Shift, as copying and all of this app's own shortcuts do.
fn held(m: winit::keyboard::ModifiersState, a: &mut App) -> winit::keyboard::ModifiersState {
    use winit::keyboard::ModifiersState as M; if !cfg!(target_os = "macos") || !m.super_key() { return m; }
    (m - M::SUPER) | M::CONTROL | if a.in_term() { M::SHIFT } else { M::empty() }
}
/// Asked to end from outside: as if the window was closed, without questions.
#[cfg(unix)]
fn stop_when_told() {
    use std::os::fd::AsRawFd;
    static END: std::sync::LazyLock<(std::io::PipeReader, std::io::PipeWriter)> = std::sync::LazyLock::new(|| std::io::pipe().expect("a pipe"));
    extern "C" fn end(_: i32) { unsafe { libc::write(END.1.as_raw_fd(), [1u8].as_ptr().cast(), 1); } }
    let _ = &*END;
    unsafe { for n in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] { libc::signal(n, end as extern "C" fn(i32) as usize); } }
    std::thread::spawn(|| { let mut b = 0u8; while unsafe { libc::read(END.0.as_raw_fd(), (&mut b as *mut u8).cast(), 1) } < 0 {} tell(Ev::Quit); });
}

/// What needs no window: the tools a chat's agent starts this program for, and the commands that only print or save.
fn helper() -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect(); if args.first().is_some_and(|a| a == tv_core::mcps::WORD) { std::process::exit(tv_core::mcps::run(args.get(1).map_or("", |s| s))); } if args.first().is_some_and(|a| a == tv_core::opens::WORD) { std::process::exit(tv_core::opens::run(&args[1..])); } if args.first().is_some_and(|a| a == tv_core::keeper::WORD) { tv_core::keeper::run(); return true; } if args.first().is_some_and(|a| a == "mcp-tools") { tv_core::mcp::serve(); return true; } if args.first().is_some_and(|a| a == hear::WORD) { hear::run(); return true; } if args.first().is_some_and(|a| a == aloud::WORD) { std::process::exit(aloud::run(args.get(1).map_or("en", |s| s))); }
    let o = tv_core::cli::parse(&args); let what = o.cmd.as_deref().unwrap_or(""); if !matches!(what, "help" | "list" | "close") { return false; }
    #[cfg(windows)] unsafe { windows_sys::Win32::System::Console::AttachConsole(u32::MAX); }
    config::ensure_dirs(); print!("{}", match what { "list" => tv_core::cli::list(&o), "close" => tv_core::cli::close(&o), _ => tv_core::cli::USAGE.to_owned() }); true
}

fn main() {
    if helper() { return; }
    #[cfg(all(unix, target_env = "gnu"))]
    unsafe { libc::mallopt(libc::M_ARENA_MAX, 2); libc::mallopt(libc::M_TRIM_THRESHOLD, 128 << 10); libc::mallopt(libc::M_MMAP_THRESHOLD, 128 << 10); }
    let told = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |i| { let _ = std::fs::write(tv_core::util::config_dir().join("native-error.log"), format!("TerminalVibe {} native, {}\n{i}\n{}\n", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::backtrace::Backtrace::force_capture())); told(i); }));
    tv_core::providers::load();
    config::ensure_dirs(); config::init_active();
    { let m = config::profiles_list(); if !m["active"].as_str().is_some_and(|a| config::has(&m, a)) { if let Some(id) = m["default"].as_str() { config::profile_switch(id); } } }
    let o = tv_core::cli::parse(&std::env::args().skip(1).collect::<Vec<_>>());
    if let Err(e) = tv_core::cli::prepare(&o) { eprintln!("[cli] {e}"); std::process::exit(1); }
    tv_core::providers::merge_shell_path();
    #[cfg(target_os = "linux")] {
    // On X11 the keyboard needs a small library that not every system has; without it the window's code just stops.
    let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    if !set("WAYLAND_DISPLAY") && !set("WAYLAND_SOCKET") && !xkb() {
        eprintln!("libxkbcommon-x11 is missing. Install it: sudo apt install libxkbcommon-x11-0 (Fedora: libxkbcommon-x11)"); std::process::exit(1);
    }
    }
    host::set(Here); tv_ui::clip::use_own(tv_ui::clip::Own { set: |t| app::set_clip(t, false), ask: || app::paste(String::new(), false) });
    tv_core::flow::set_window(1 << 20);
    let mut el = EventLoop::<Ev>::with_user_event();
    #[cfg(target_os = "linux")] if wayland::bridge() { use winit::platform::x11::EventLoopBuilderExtX11; el.with_x11(); }
    let el = match el.build() { Ok(e) => e, Err(e) => { eprintln!("[window] {e}"); std::process::exit(1); } };
    let _ = PROXY.set(el.create_proxy());
    #[cfg(unix)] stop_when_told();
    // Agents in the terminals and chats find the app through this.
    tv_core::page::set_wire(hands::Wire); let control = match tv_core::control::start(None) { Ok(c) => { terms::set_control_file(c.file.clone()); tv_core::control::page_loaded(); Some(c) } Err(e) => { eprintln!("[control] {e}"); None } };
    // The phone app, when the window is up.
    std::thread::spawn(|| { std::thread::sleep(Duration::from_millis(1500)); tv_core::mobile::start(); });
    let mut app = App::new();
    app.know_agents(); app.take_terms(); app.layout(); // starts the shells while the window opens
    let mut m = Main { beat: false, aside: vec![], #[cfg(windows)] flip: None, #[cfg(windows)] gave_up: 0, app, surface: None, painted: Instant::now() - FRAME, given_back: false, lean: Some(Instant::now() + Duration::from_secs(5)) };
    if let Err(e) = el.run_app(&mut m) { eprintln!("[window] {e}"); }
    m.surface = None; #[cfg(windows)] { m.flip = None; } m.app.window = None;
    // Nobody that it started stays: neither the web engine, nor agents at work, nor what runs in the terminals, nor sign-ins.
    over_soon(); m.app.web.bye(); tv_core::pilot::close_all(); drop(control); tv_core::agentcli::login_cancel(); tv_core::git::login_cancel();
    std::thread::scope(|s| { s.spawn(tv_core::chat::close_all); m.app.give_terms(); s.spawn(terms::close_all); });
    tv_core::shells::remove_hooks(); config::end_cli(); drop(m); tv_core::sys::leave();
}
/// The app was closed: if anything holds that up, it ends all the same.
pub fn over_soon() {
    static ONE: std::sync::Once = std::sync::Once::new();
    ONE.call_once(|| { std::thread::spawn(|| { std::thread::sleep(Duration::from_secs(8)); eprintln!("[quit] something didn't end"); tv_core::sys::leave() }); });
}
