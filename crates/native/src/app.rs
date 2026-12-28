//! The window: what is where, and what clicks and keys do.
use crate::motion::Glide; use crate::scroll::How;
use crate::ask::{Dialog, File, Kind, Proc, Said};
use crate::groups::{Half, Lane};
use crate::icons::icon;
use crate::font::Fonts;
use crate::menu::{Item, Menu};
use crate::model::*;
use crate::paint::Rect;
use crate::term::{self, Look, Size, Tv, Type};
use crate::theme::Theme;
use crate::web::{self, Web};
use crate::{keys, Ev, PROXY};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::vte::ansi::CursorShape;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::{atomic::Ordering::*, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tv_core::{config, terms};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, ResizeDirection, Window};

pub const TITLE: f32 = 32.0; pub const PICK: u32 = 1_000_000_001; /** The engine's own picture of a page, where the screen's can't be had. */ pub const LOOK: u32 = 1_000_000_009; /** Whether the page has something to type in. */ pub const TYPES: u32 = 1_000_000_012;
pub const HEAD: f32 = 32.0; pub const BAR: f32 = 40.0; pub const SASH: f32 = 4.0; pub const STRIP: f32 = 43.0;
#[derive(Clone, PartialEq, Debug)]
pub enum Hit {
    None, Title, Toggle, Users, Tasks, Threads, Min, Max, Close, AddWs, AddFolder, Ws(String), Folder(String), FolderAdd(String), FolderMore(String), Pins, Ask(u32), Edge, Settings,
    Tab(String), TabClose(String), /** The speaker on a tab. */ Sound(String), Bar(String), Plus(String), Globe(String), Right(String), Down(String), Full(String), More(String), Flip(String),
    Lane(String, String), LockShut(String), /** A row of the list of Ctrl+Tab. */ Turn(usize), Toast(u64, u8), Float(String), Grip(String, u8), Dock(String),
    Sash(usize), Term(String), Thumb(String), Item(usize), Outside, Inside, Ok, Cancel, FindPrev, FindNext, FindClose, Slide(String, i32), Page(String), Web(String, On), ToolSash(String), Past(Past), Sheet(u32), Chat(String, crate::chat::On), Beside(String, crate::panel::Part), Shelf(crate::shelf::On),
    /// On a page: the bar of an agent at work, and the one to ask with.
    Over(String, u8), Pilot(String, u8),
    /// The bar of something that scrolls: where that is.
    Rail(i32, i32),
}
/// The parts of a browser tab's toolbar.
#[derive(Clone, Copy, PartialEq, Debug)] pub enum Past { Body, Close, Row(usize), Del(usize), Clear }
#[derive(Clone, Copy, PartialEq, Debug)] pub enum On { Back, Forward, Reload, Url, Zoom, Ask, Pick, Out, Float, More, /** What is there instead of a page: once more, or in the system's browser. */ Retry, Away, /** With another browser as the engine; with one that is downloaded first, or not after all. */ Swap, Get, Halt }
/// `sub`: it stands in the place of a chat, which has a pane of its own.
pub struct Pane { pub sub: bool, pub float: bool, pub group: String, pub tab: Option<String>, pub rect: Rect, pub area: Rect, pub tv: Option<Arc<Tv>>, pub rows: Vec<bool>, pub last: Vec<bool> }
pub struct Sash { pub rect: Rect, pub id: String, pub i: usize, pub row: bool, pub len: f64 }
pub use crate::field::Field;
/// The drawer with the history, at the right of a page. `list`: what the search finds.
pub struct Drawer { pub tab: String, pub field: Field, pub all: Vec<Value>, pub list: Vec<usize>, pub top: i32, pub tall: i32 }
/// A tooltip: a line, and more under it. The icon, or a program's name for its logo; the text.
#[derive(Default)] pub struct Tip { pub head: String, pub rows: Vec<(u32, String)>, pub programs: Vec<String>, pub agents: Vec<(String, u32, String, String)> }
/// `field.off`: the keyboard went back to what it looks through.
pub struct Find { pub tab: String, pub field: Field, pub found: bool }
#[derive(Clone, PartialEq, Debug, Default)]
pub enum Act {
    /// The menu of the agents a chat can have, in a group.
    Agents(String), /** A tab, and what its menu does with it. */ More(String, &'static str), /** Changes that were taken back come again. */ Work(String), #[default] Nothing, Go(String), AskWs, MakeWs, Pin(bool, String), Into(String, Option<String>), FolderFor(String), Lock(String), Profile(String), Path(File), Unback(File), Choose(File), Away(String, String), Join(String, Option<String>), Part(String), Float(String), DockTab(String), LaneName(String, String), Lane(String, String, Lane),
    NewTab(String), NewIn(String), NewWs(Option<String>), Rename(String), RenameWs(String), RenameFolder(String), AddFolder, CloseTab(String), /** A locked tab was let go: what runs in it is still asked about. */ Unlocked(String), CloseMany(Vec<String>), CloseWs(String), DropFolder(String),
    SplitRight(String), SplitDown(String), Full(String), Copy(String), Paste(String), All(String), Clear(String), Find(String), Quit,
    NewWeb(String, String), Web(String, &'static str), Allowed, Word(String, String), PagePick(String, i64), CopyImage(String, String), CopyText(String), Outside(String), Inspect(String, i32, i32), Dock(String, &'static str), Untool(String), History(String), Forget, /** What was asked in pages goes. */ Unsent, Complete, Sheet(String), SnippetName, /** A colour of the app, and all of them as a theme. */ Tint(&'static str), SaveTheme, DropTheme(String), /** An answer to a page. */ PageSaid, /** What a key does, by its name. */ Key(&'static str), /** A setting gets this value; with none, the other of its two; "?" shows it in the settings. */ Set(&'static str, &'static str), Snippet(String), Chat(String, String), NewChat(String), Shelf(String, String), NewProject(String), Beside(String, String),
}
/// Said when the last one would be closed.
pub const KEEPS: &str = "A workspace keeps at least one terminal or chat";
pub enum Drag { /// One of the window's own buttons is held down.
    Cap(Hit), /// The bar of something that scrolls, and where it was taken. Text is marked in a field.
    Rail((i32, i32), i32), Field, Window((i32, i32)), Beside(String, u8, i32), Shelf(i32), Thread(String, bool), /** Words are marked in what was said in a page's bar: whose, and whether the mouse went anywhere. */ Talk(String, bool), Chat(String, u8), Grip(String, u8, (i32, i32), [f64; 4]), Lane(String, String, bool), Sash(usize), Edge, Select(String), Thumb(String, i32), Tab(String, bool), Side(crate::side::Spot, bool), Ask(u32), Mouse(String, u8), Page(String, u8), Tools(String) }

pub struct App {
    /** The download of a browser, while there is one. */ pub engine_get: Option<crate::getweb::Get>,
    pub scanned: Option<Instant>,
    pub beside: HashMap<String, crate::panel::Beside>, pub extras: HashMap<String, Tab>, pub cuts: HashMap<String, crate::panel::Cut>, pub inner: Option<(String, String)>, pub panel_w: f32, pub unpacked: std::collections::HashSet<String>,
    pub chats: HashMap<String, crate::chat::Chat>, pub agents: crate::models::Agents, pub chat_mode: String, pub limits: crate::usage::Limits, pub shelf: crate::shelf::Shelf, pub updates: crate::updates::Updates, pub checks: HashMap<String, crate::checks::Pr>, pub checks_at: Option<Instant>, pub pulls: HashMap<String, crate::foot::Known>, pub switching: Option<String>, pub sweep: Option<(Rect, Vec<u32>)>, pub spins: Vec<(Rect, crate::theme::Rgb, crate::theme::Rgb)>, spin_at: Instant, pub lists: HashMap<String, crate::hints::Known>, pub closed: Vec<Value>,
    pub fonts: Fonts, pub theme: Theme, pub model: Model, pub set: Value, pub scale: f32, pub size: (i32, i32), pub ty: Type, pub look: Look,
    /// When the last terminal of a workspace started anew because its shell had ended, and how often in a row.
    reborn: Option<(Instant, u32)>, /// Until when every pane shows its number; and the tabs closed last.
    pub numbers: Option<Instant>, pub turning: Option<crate::turn::Turn>, pub gone: Vec<crate::panes::Gone>, /// Terminals that called and weren't looked at yet; what is known of those that are watched; what was looked for in copy mode.
    pub alerts: Vec<String>, pub progress: HashMap<String, crate::progress::At>, pub watched: HashMap<String, crate::alerts::Watch>, pub watch_at: Option<Instant>, pub sought: String,
    /** The last thing used was a key: what has the keyboard shows it. */ pub keyed: bool,
    pub panes: Vec<Pane>, pub sashes: Vec<Sash>, pub hits: Vec<(Rect, Hit)>, pub hover: Hit, pub menu: Option<Menu>, /** What was clicked to open it: another click there only closes it. */ menu_by: Hit, pub dialog: Option<Dialog>, pub find: Option<Find>, pub past: Option<Drawer>, pub sheet: Option<Box<dyn crate::sheet::Sheet>>, pub toasts: crate::toasts::Toasts, pub backs: Vec<std::rc::Rc<crate::back::Back>>, pub zooms: HashMap<String, (i32, Type)>, pub picked: Vec<String>, chosen: std::collections::BTreeSet<String>, pub pics: crate::pics::Pics, pub front: Vec<String>, pub recent: Vec<String>, pub unnoted: std::collections::HashSet<String>, pub drop_half: Option<(String, Half)>, pub lane_at: Option<(String, bool, Rect)>, pub said: Said, pub side_top: i32, pub side_tall: i32, pub side_spot: Option<crate::side::Spot>,
    /// The page that has the whole screen (a video, say).
    pub filled: Option<String>,
    /// What pages say and ask.
    pub says: crate::says::Says,
    /// The colour of the app that is being chosen.
    tried: Option<(&'static str, String)>,
    pub focused: bool, pub maximized: bool, pub hidden: bool, pub side: bool, pub peek: bool, pub working: HashMap<String, Instant>, pub cli: HashMap<String, crate::cli::Cli>, pub dictate: crate::dictate::Dictate, pub blocks: crate::blocks::Blocks,
    /// The chat whose composer would take what is dragged. Files from outside are held over the window.
    /// What the text under the mouse points to; the cell that was looked at; the agent that ran last in a terminal; what was just dropped on one.
    pub refer: Option<crate::refs::Over>, pub refer_at: Option<(i32, i32)>, pub last_agent: HashMap<String, &'static str>, /** Terminals with an agent: when they last had output, and what it asks. */ pub room: crate::room::Room, pub askers: HashMap<String, (i64, Option<String>)>, pub phoned: HashMap<String, Instant>, pub dropped_note: Option<crate::snapshot::Note>, /** The terminal that would take what is dragged, and what it says. */ pub attach_on: Option<(String, &'static str)>,
    pub drop_on: Option<String>, pub voice: Option<crate::speak::Voice>, pub voice_get: crate::voices::Fetch, pub files_over: bool, pub text_over: bool, /** What is dragged out of a chat, a link or marked text, and whether it moved yet. */ pub lift: Option<(String, bool)>, pub side_w: f32, pub blink_on: bool, pub caret_at: Instant, pub typed: Instant,
    /// What is to be painted: `all` of it; the same but only for the mouse (`near`); what is over the window (`top`). `soft`: the change is a hover, and fades.
    pub writes: Vec<Rect>, pub motion: crate::motion::Motion, pub near: bool, pub top: bool, pub soft: bool, pub repaint: bool, /// Until when terminals keep their width: a side or an edge is being pulled.
    pub hold: Option<Instant>, /// What scrolls, as it was painted; how many of these are in the window itself; where the mouse was when it last scrolled.
    pub reels: Vec<crate::roll::Reel>, pub areas: Vec<crate::paint::Area>, pub low: usize, pub scroll_at: (i32, i32), /// The field that is typed in, and the mouse that marks in it.
    pub spot: Option<crate::field::Spot>, /** What came with the mouse in the last picture, and in this one. */ pub pops: Vec<Rect>, pub popped: Vec<Rect>, pub beam: Option<(Rect, Vec<u32>, crate::theme::Rgb)>, pub beams: bool, pub hand: Option<crate::field::Hand>, /// A side or an edge was pulled since the last frame.
    pub tugs: bool, pub grown: bool, pub again_at: u8, pub all: bool, pub again: bool, pub window: Option<Arc<Window>>, pub quit: bool, /** This time terminals don't go on. */ pub end_all: bool, pub drop_at: Option<(String, usize)>, pub slid: HashMap<String, (i32, String, i32, i32)>, pub logos: crate::logos::Logos, /** The folder a tab is named after. */ #[cfg(windows)] pub homes: HashMap<String, String>, pub running: HashMap<String, String>, pub programs_at: Option<Instant>,
    pub tip: Option<(Rect, bool, Tip)>, /** What the mouse is over within a chat: its place and its hint. */ hint: Option<(Rect, String)>, tip_at: Option<Instant>, tip_warm: Instant, drops: Vec<std::path::PathBuf>, drop_by: Option<Instant>, pub wayland: bool, /** Where pages with a window of their own were painted last, and what lies over them. */ pub covers: Vec<crate::paint::Under>, pub lay: crate::lay::Lay, /** What was asked in pages (see `ask_page`). */ pub sent: Vec<serde_json::Value>, /** That, laid out. */ pub talk: std::cell::RefCell<crate::pagetalk::Talk>, keys_at: Instant, keys_gone: bool, clicked_page: bool, pub web: Web, pub over: HashMap<String, crate::pointer::Over>, pub asks: HashMap<String, crate::ask_page::Bar>, pub ask_at: Option<String>, /** What a phone sees of this window, and the menu it has open. */ pub glass: crate::glass::Glass, pub far_menu: Option<Menu>, pub secrets: Vec<Value>, pub under: Option<Box<dyn crate::sheet::Sheet>>, pub ended: std::collections::HashSet<String>, pub bar: Option<String>, pub web_at: String, pub docks: HashMap<String, (&'static str, f32)>, dock: &'static str, tick_at: Instant,
    mouse: (i32, i32), pub mods: ModifiersState, pub drag: Option<Drag>, clicks: (Instant, (i32, i32), u8), wheel: f32, state_seen: Option<SystemTime>, pub save_at: Option<Instant>, pub tick: bool,
}
fn bold(t: &str) -> String { format!("\u{1}{}\u{2}", t.replace(['\u{1}', '\u{2}'], "")) }
fn num(v: &Value, d: f64) -> f32 { v.as_f64().or_else(|| v.as_str()?.parse().ok()).unwrap_or(d) as f32 }

pub const SHELLS: [&str; 12] = ["unknown", "bash", "zsh", "sh", "fish", "dash", "ash", "ksh", "tcsh", "csh", "pwsh", "nu"];
impl App {
    pub fn new() -> App {
        let (theme, now) = (crate::theme::of(&Value::Null), Instant::now());
        let ty = Type { size: 14.0, w: 8, h: 19, base: 15, px: 1 };
        let look = Look { scrollback: 10000, cursor: CursorShape::Block, blink: true };
        let mut a = App { keyed: false, reborn: None, numbers: None, turning: None, gone: vec![], alerts: vec![], progress: HashMap::new(), watched: HashMap::new(), watch_at: None, sought: String::new(), beside: HashMap::new(), extras: HashMap::new(), cuts: HashMap::new(), inner: None, panel_w: crate::panel::width(), unpacked: Default::default(), chats: HashMap::new(), chat_mode: String::new(), limits: Default::default(), shelf: crate::shelf::Shelf::new(), updates: Default::default(), pulls: HashMap::new(), checks: HashMap::new(), checks_at: None, switching: None, sweep: None, spins: vec![], spin_at: now, lists: HashMap::new(), agents: Default::default(), closed: vec![], fonts: Fonts::new(), theme, model: Model::default(), set: Value::Null, scale: 1.0, size: (1200, 684), ty, look, panes: vec![], sashes: vec![], hits: vec![], hover: Hit::None, menu: None, menu_by: Hit::None, dialog: None, find: None, past: None, sheet: None, toasts: Default::default(), backs: vec![], zooms: HashMap::new(), picked: vec![], chosen: Default::default(), pics: Default::default(), front: vec![], recent: vec![], unnoted: Default::default(), drop_half: None, lane_at: None, said: Said::default(), side_top: 0, side_tall: 0, side_spot: None,
            focused: true, maximized: false, hidden: false, side: true, peek: false, #[cfg(windows)] homes: HashMap::new(), working: HashMap::new(), cli: HashMap::new(), dictate: Default::default(), voice_get: Default::default(), blocks: Default::default(), refer: None, refer_at: None, last_agent: HashMap::new(), askers: HashMap::new(), room: Default::default(), phoned: HashMap::new(), lift: None, dropped_note: None, attach_on: None, drop_on: None, voice: None, files_over: false, text_over: false, side_w: 200.0, blink_on: true, caret_at: now, typed: now, writes: vec![], motion: Default::default(), near: false, top: false, soft: false, repaint: false, hold: None, reels: vec![], areas: vec![], low: 0, scroll_at: (-1, -1), spot: None, beam: None, beams: false, pops: vec![], popped: vec![], hand: None, tugs: false, grown: false, again_at: 0, all: true, again: false, window: None, quit: false, end_all: false, drop_at: None, slid: HashMap::new(), logos: Default::default(), running: HashMap::new(), programs_at: None,
            engine_get: None, tip: None, tip_at: None, hint: None, tip_warm: now, drops: vec![], drop_by: None, wayland: false, covers: vec![], lay: Default::default(), sent: vec![], talk: Default::default(), keys_at: now, keys_gone: false, clicked_page: false, filled: None, tried: None, says: Default::default(), web: Web::default(), over: HashMap::new(), asks: HashMap::new(), ask_at: None, glass: Default::default(), far_menu: None, secrets: vec![], under: None, ended: Default::default(), bar: None, web_at: String::new(), docks: HashMap::new(), dock: web::dock(), tick_at: now,
            scanned: None, mouse: (-1, -1), mods: ModifiersState::empty(), drag: None, clicks: (now, (0, 0), 0), wheel: 0.0, state_seen: seen(), save_at: None, tick: false };
        a.open_state();
        a
    }
    /// The workspaces and settings of the profile that is on.
    fn open_state(&mut self) {
        let set = config::read_json(&config::state_path()).filter(|s| s.is_object()).unwrap_or(json!({}));
        self.model = Model::read(&set); self.closed = set["closedThreads"].as_array().cloned().unwrap_or_default();
        (self.side, self.side_w, self.side_top) = (set["sidebarExpanded"] != false, num(&set["sidebarWidth"], 200.0).clamp(160.0, 480.0), 0);
        self.settings(set);
        self.state_seen = seen();
        if self.model.ws.is_empty() { self.add_ws(None, Some("Main".into())); }
    }
    /// Put everything open away, and open another profile. None: the one that was open is gone, its state with it.
    pub fn other_profile(&mut self, id: Option<&str>) {
        if let Some(id) = id { self.save_now(); if !config::profile_switch(id) { return self.say("This profile no longer exists"); } self.give_terms(); }
        (self.save_at, self.find, self.past, self.bar, self.drag, self.tip) = (None, None, None, None, None, None);
        for t in self.model.ws.iter().flat_map(|w| w.tabs().into_iter().map(|t| t.id.clone())).collect::<Vec<_>>() { self.end_tab(t); }
        self.running.clear(); self.slid.clear(); self.panes.clear(); self.sashes.clear(); self.beside.clear(); self.extras.clear(); self.unpacked.clear(); self.inner = None;
        self.open_state(); self.take_terms(); self.layout(); self.all = true;
    }
    /// A tab's page, shell and screen end.
    pub fn end_tab(&mut self, id: String) { crate::alerts::forget(&id); self.end_beside(&id); self.unpacked.remove(&id); self.cli.remove(&id); if self.chats.contains_key(&id) { self.end_agent(&id); self.chats.remove(&id); } self.web.close(&id); self.docks.remove(&id); std::thread::spawn(move || { terms::close(&id); term::forget(&id); PROXY.get().map(|p| p.send_event(Ev::Freed)); }); }
    /// The colours: the theme's, with the user's own, and the one that is being chosen.
    fn retheme(&mut self, set: &Value) {
        let side = if self.light(set) { "light" } else { "dark" }; let mut own = if set["themeColors"].is_object() { set["themeColors"].clone() } else { json!({}) };
        if let Some((k, c)) = &self.tried { own[side][*k] = json!(c); }
        self.theme = crate::theme::of(&json!({ "theme": set["theme"], "colorScheme": side, "themeColors": own })); term::set_colours(&self.theme);
    }
    /// While a colour of the app is chosen, the app has it already.
    fn try_colour(&mut self) {
        let now = self.dialog.as_ref().and_then(|d| if let Act::Tint(k) = d.act { Some((k, d.color.clone().unwrap_or_default())) } else { None }); if now == self.tried { return; }
        self.tried = now; let set = self.set.clone(); self.retheme(&set); self.all = true;
    }
    /// The user's own colours in this light: "bg", "fg", "accent".
    pub fn tint(&self, k: &str) -> Option<String> { self.set["themeColors"][if self.light(&self.set) { "light" } else { "dark" }][k].as_str().filter(|c| crate::theme::hex(c).is_some()).map(str::to_owned) }
    pub fn set_tint(&mut self, k: &str, c: &str) {
        let side = if self.light(&self.set) { "light" } else { "dark" }; let mut v = self.set["themeColors"].clone(); if !v.is_object() { v = json!({}); } if !v[side].is_object() { v[side] = json!({}); }
        let o = v[side].as_object_mut().unwrap(); if k.is_empty() { o.clear(); } else if c.is_empty() { o.remove(k); } else { o.insert(k.into(), json!(c)); } self.choose("themeColors", v);
    }
    /// The colours as they are now, as a theme with a name.
    fn save_theme(&mut self, name: &str) {
        let base = name.replace(['/', '\\', '\0', ':', '*', '?', '"', '<', '>', '|'], "-"); let d = tv_core::util::config_dir().join("themes"); let own = crate::theme::Theme::list();
        let name = (1..).map(|n| if n == 1 { base.clone() } else { format!("{base} ({n})") }).find(|n| own[n].is_null() && !d.join(format!("{n}.json")).exists()).unwrap();
        let _ = std::fs::create_dir_all(&d); if !tv_core::config::write_text(&d.join(format!("{name}.json")), &serde_json::to_string_pretty(&self.theme.to_json(&name)).unwrap()) { return self.say("Could not save the theme"); }
        self.set_tint("", ""); self.choose("theme", json!(name)); self.toast(crate::toasts::Toast::new(crate::toasts::Kind::Good, format!("“{name}” saved")).more("It is under Themes, and a file in the themes folder that you can give to others"));
    }
    /// The settings the complete app saved.
    fn settings(&mut self, set: Value) {
        { let s = &set["streamerSettings"]; let old = !s.is_object() && set["threadSettings"]["usernames"] == "blur"; if crate::veil::set(s["enabled"] == true || old, if old { set["hideEmails"] != false } else { s["emails"] != false }, s["usernames"] != false) { let l: Vec<String> = self.chats.keys().cloned().collect(); for id in l { self.redraw_chat(&id); } self.all = true; } }
        crate::web::GPU.store(set["gpu"].as_bool().unwrap_or(crate::web::CARD), std::sync::atomic::Ordering::SeqCst);
        self.retheme(&set);
        self.look = Look {
            scrollback: num(&set["scrollback"], 10000.0).clamp(0.0, 100000.0) as usize, blink: set["cursorBlink"] != false,
            cursor: match set["cursorStyle"].as_str() { Some("bar") => CursorShape::Beam, Some("underline") => CursorShape::Underline, _ => CursorShape::Block },
        };
        terms::set_scrollback(self.look.scrollback);
        self.fonts.own_fonts(&set["customFonts"]); self.fonts.set_terminal_font(set["fontFamily"].as_str().unwrap_or(""));
        if let Some(s) = set["defaultShell"].as_str() { terms::set_default_shell(s); } tv_core::opens::set(set["programPages"] == true);
        terms::set_notify(set["notifyOnCommandFinish"] != false);
        if set["sidebarMode"] != self.set["sidebarMode"] { self.peek = false; if set["sidebarMode"] == "hidden" { self.side = false; } }
        if set["fontSize"] != self.set["fontSize"] { self.zooms.clear(); }
        self.set = set;
        self.measure();
    }
    /// "System" is what the desktop says, where it does; dark otherwise.
    fn light(&self, set: &Value) -> bool { set["colorScheme"] == "light" || set["colorScheme"] == "system" && self.window.as_ref().and_then(|w| w.theme()) == Some(winit::window::Theme::Light) }
    pub fn dark(&self) -> bool { !self.light(&self.set) }
    pub fn relight(&mut self) { if self.set["colorScheme"] == "system" { let s = self.set.clone(); self.settings(s); self.layout(); } }
    pub fn settings_page(&mut self, cat: Option<&str>) { let s = crate::settings::Settings::new(self, cat); self.open_sheet(Box::new(s)); }
    /// The user chose something: it counts at once, and is saved with the rest.
    pub fn choose(&mut self, key: &str, v: Value) { let mut s = self.set.take(); let old = s.clone(); if v.is_null() { s.as_object_mut().map(|s| s.remove(key)); } else { s[key] = v; } self.set = old; self.chosen.insert(key.into()); self.settings(s); self.layout(); self.touch(); }
    pub fn measure(&mut self) {
        self.ty = self.type_of(num(&self.set["fontSize"], 14.0));
        for t in self.zooms.keys().cloned().collect::<Vec<_>>() { let n = self.zooms[&t].0; let y = self.type_of(n as f32); self.zooms.insert(t, (n, y)); }
        self.all = true;
    }
    pub fn type_of(&mut self, px: f32) -> Type {
        let s = px.clamp(6.0, 60.0) * self.scale;
        let (w, up, down) = self.fonts.cell(s);
        let tall = up.round() + down.round();
        let h = (tall * num(&self.set["lineHeight"], 1.2).clamp(1.0, 3.0)).floor().max(4.0);
        Type { size: s, w: (w.floor() as i32).max(2), h: h as i32, base: ((h - tall) / 2.0).round() as i32 + up.round() as i32, px: (self.scale.round() as i32).max(1) }
    }
    pub fn z(&self, v: f32) -> i32 { (v * self.scale).round() as i32 }
    pub fn side_px(&self) -> i32 { if let Some(n) = self.slid_to(0) { return n; } if self.side { self.z(self.side_w) + self.z(SASH) } else if self.set["sidebarMode"] == "hidden" { 0 } else { self.z(STRIP) } }

    // ── What is where ──
    /// The workspace: all but the title and the sidebar.
    pub fn full_rect(&self) -> Rect { let (s, l) = (self.side_px(), self.shelf_px()); Rect::new(if self.shelf_swap() { l } else { s }, self.z(TITLE), (self.size.0 - s - l).max(0), self.size.1 - self.z(TITLE)) }
    pub fn layout(&mut self) {
        let (z_sash, head) = (self.z(SASH), self.z(HEAD)); self.settle_sides();
        if let Some(w) = self.model.now_mut() { let ids: Vec<String> = w.groups().iter().map(|g| g.id.clone()).collect(); for id in ids { if let Some(g) = w.group_mut(&|g| g.id == id) { g.settle(); } } }
        self.note();
        let full = self.full_rect();
        let (mut spots, mut sashes): (Vec<(String, Option<Tab>, Rect)>, Vec<Sash>) = (vec![], vec![]);
        fn place(n: &Node, r: Rect, s: i32, q: f64, out: &mut Vec<(String, Option<Tab>, Rect)>, sashes: &mut Vec<Sash>) {
            match n {
                Node::Group(g) => out.push((g.id.clone(), g.tab().cloned(), r)),
                Node::Split(p) => {
                    let len = ((if p.row { r.w } else { r.h }) - s * (p.kids.len() as i32 - 1)).max(0) as f64;
                    // Those with a size of their own take it; the others share the rest.
                    let own: Vec<Option<f64>> = p.kids.iter().map(|k| k.given(p.row, p.row, q)).collect(); let taken: f64 = own.iter().flatten().sum(); let sum: f64 = p.sizes.iter().zip(&own).filter(|x| x.1.is_none()).map(|x| x.0).sum(); let all = own.iter().all(Option::is_some);
                    let long = |i: usize| own[i].map_or_else(|| (len - taken).max(0.0) * p.sizes[i] / sum, |n| if all || taken > len { n * (len / taken).min(1.0) } else { n });
                    let mut at = if p.row { r.x } else { r.y } as f64;
                    for (i, k) in p.kids.iter().enumerate() {
                        let (a, b) = (at.round() as i32, (at + long(i)).round() as i32); let across = k.given(p.row, !p.row, q).map(|n| n.round() as i32);
                        place(k, if p.row { let h = across.unwrap_or(r.h).min(r.h); Rect { x: a, w: b - a, y: r.y + r.h - h, h } } else { let w = across.unwrap_or(r.w).min(r.w); Rect { y: a, h: b - a, x: r.x + r.w - w, w } }, s, q, out, sashes);
                        at += long(i);
                        if i + 1 < p.kids.len() { let c = at.round() as i32; sashes.push(Sash { rect: if p.row { Rect { x: c, w: s, ..r } } else { Rect { y: c, h: s, ..r } }, id: p.id.clone(), i, row: p.row, len }); at += s as f64; }
                    }
                }
            }
        }
        if let Some(w) = self.model.now() {
            match (&w.max, &w.layout) {
                (Some(m), Some(_)) if w.groups().iter().any(|g| g.id == *m) => { let g = w.groups().into_iter().find(|g| g.id == *m).unwrap(); spots.push((g.id.clone(), g.tab().cloned(), full)); }
                (_, Some(l)) => place(l, full, z_sash, self.scale as f64, &mut spots, &mut sashes),
                _ => {}
            }
        }
        self.sashes = sashes;
        self.panes = spots.into_iter().map(|(group, tab, rect)| {
            let area = Rect { y: rect.y + head, h: (rect.h - head).max(0), ..rect };
            let area = match tab.as_ref().filter(|t| self.cli.contains_key(&t.id)) { Some(t) => { self.unpack(&t.id); self.sides(&t.id); self.cut(&t.id, area).chat } None => area };
            let size = self.grid(area, tab.as_ref().map_or(self.ty, |t| self.ty_of(&t.id))); let size = tab.as_ref().filter(|_| self.sliding()).and_then(|t| term::get(&t.id)).map_or(size, |v| v.screen.lock().size);
            let tv = tab.as_ref().filter(|t| t.plain() || self.cli.contains_key(&t.id)).map(|t| self.show(t, size));
            Pane { sub: false, float: false, group, tab: tab.map(|t| t.id), rect, area, tv, rows: vec![], last: vec![] }
        }).collect();
        for (group, t, rect, area) in self.floating(full) {
            // While its window is pulled, a terminal keeps its size.
            let size = term::get(&t.id).filter(|_| matches!(&self.drag, Some(Drag::Grip(x, ..)) if *x == t.id)).map_or_else(|| self.grid(area, self.ty_of(&t.id)), |v| v.screen.lock().size);
            let tv = (t.plain() || self.cli.contains_key(&t.id)).then(|| self.show(&t, size));
            self.panes.push(Pane { sub: false, float: true, group, tab: Some(t.id), rect, area, tv, rows: vec![], last: vec![] });
        }
        self.place_beside(); self.fill();
        self.all = true; self.web_engine();
        let mut seen = vec![];
        let k = self.scale;
        for i in 0..self.panes.len() {
            let Some(t) = self.panes[i].tab.clone() else { continue };
            let Some(url) = self.tab(&t).filter(|t| t.web()).map(|t| t.str("url").unwrap_or("").to_owned()) else { continue };
            let (p, more) = self.page_rects(&t, self.panes[i].area);
            if self.sliding() && self.web.page(&t).is_some() { seen.push(web::tools(&t)); seen.push(t); continue; }
            // (Not before the window is there: its screen and scale are what the engine starts with.)
            if self.window.is_none() { continue; }
            if let Err(e) = self.web.show(&t, &url, p.w, p.h, k) { self.say(&e); }
            if let Some((_, r)) = more { let id = web::tools(&t); if self.web.page(&id).is_some() { let _ = self.web.show(&id, "tools", r.w, r.h, k); } seen.push(id); }
            seen.push(t);
        }
        self.web.only(&seen); self.blocks.dirty = !self.blocks.near.is_empty() || self.web.page(crate::blocks::PAGE).is_some();
    }

    // ── Web pages ──
    /// A page with the whole screen is all there is; it is over once another tab is there.
    fn fill(&mut self) {
        let Some(id) = &self.filled else { return }; let Some(i) = self.panes.iter().position(|p| p.tab.as_ref() == Some(id)) else { return self.unfill(false) };
        let all = Rect::new(0, 0, self.size.0, self.size.1); let p = self.panes.swap_remove(i); self.panes = vec![Pane { sub: false, float: false, rect: all, area: all, ..p }]; self.sashes.clear();
    }
    /// The page asked for the whole screen, or gives it back.
    fn filled(&mut self, id: &str, on: bool) {
        if !on { if self.filled.as_deref() == Some(id) { self.unfill(true); } return; }
        if self.filled.is_some() || !self.panes.iter().any(|p| p.tab.as_deref() == Some(id)) { return; }
        self.filled = Some(id.into()); self.untip(); if let Some(w) = &self.window { w.set_fullscreen(Some(winit::window::Fullscreen::Borderless(None))); } self.layout();
    }
    pub fn unfill(&mut self, again: bool) {
        let Some(id) = self.filled.take() else { return }; self.web.say(&id, "unfill", json!({})); if let Some(w) = &self.window { w.set_fullscreen(None); } if again { self.layout(); }
    }
    /// Under a browser tab's toolbar: its page, and its developer tools with the bar between them.
    pub fn page_rects(&self, tab: &str, a: Rect) -> (Rect, Option<(Rect, Rect)>) {
        if self.filled.as_deref() == Some(tab) { return (a, None); }
        let top = if self.tab(tab).is_some_and(|t| t.is("bare")) { 0 } else { self.z(BAR).min(a.h) };
        let a = Rect { y: a.y + top, h: a.h - top, ..a };
        let Some((dock, part)) = self.docks.get(tab) else { return (a, None) };
        let (s, len) = (self.z(SASH), if *dock == "bottom" { a.h } else { a.w });
        let n = ((len as f32 * part) as i32).clamp(self.z(80.0).min(len / 2), (len - self.z(120.0)).max(len / 2));
        match *dock {
            "bottom" => (Rect { h: a.h - n - s, ..a }, Some((Rect { y: a.y + a.h - n - s, h: s, ..a }, Rect { y: a.y + a.h - n, h: n, ..a }))),
            "left" => (Rect { x: a.x + n + s, w: a.w - n - s, ..a }, Some((Rect { x: a.x + n, w: s, ..a }, Rect { w: n, ..a }))),
            _ => (Rect { w: a.w - n - s, ..a }, Some((Rect { x: a.x + a.w - n - s, w: s, ..a }, Rect { x: a.x + a.w - n, w: n, ..a }))),
        }
    }
    /// Where a page (a tab's, or its developer tools) is now.
    pub fn page_rect(&self, id: &str) -> Option<Rect> {
        if id == crate::blocks::PAGE { return self.block_rect(); }
        let tab = id.strip_suffix("#tools").unwrap_or(id);
        let (p, more) = self.page_rects(tab, self.pane(tab)?.area);
        if tab == id { Some(p) } else { more.map(|m| m.1) }
    }
    // ── Tooltips ──
    pub fn untip(&mut self) { self.tip_at = None; if self.tip.take().is_some() { self.tip_warm = Instant::now() + Duration::from_millis(300); self.top = true; } }
    fn tip_soon(&mut self) { self.untip(); if matches!(self.hover, Hit::None | Hit::Term(_) | Hit::Page(_)) { return; } let now = Instant::now(); self.tip_at = Some(now + Duration::from_millis(if self.tip_warm > now { 100 } else { 700 })); }
    /// Whether the mouse is over something else within a chat than before.
    fn hint_of(&mut self) -> bool { let h = if let Hit::Chat(t, on) = &self.hover { self.chat_hint(t, on) } else if let Hit::Pilot(t, 7) = &self.hover { let t = t.clone(); self.talk_over(&t) } else { None }; let new = h != self.hint; self.hint = h; new }
    /// What is under the mouse for a while gets explained. When to look again.
    pub fn tips(&mut self, now: Instant) -> Option<Instant> {
        let at = self.tip_at?;
        if at > now { return Some(at); }
        self.tip_at = None;
        if self.menu.is_some() && !matches!(self.hover, Hit::Item(_)) || self.drag.is_some() || !self.focused { return None; }
        let key = |t: &str, k: &str| self.with_key(t, k);
        let (mut tip, mut beside) = (Tip::default(), false);
        if let Hit::Shelf(on) = self.hover.clone() { let t = self.shelf_tip(&on)?; beside = !t.rows.is_empty(); tip = t; }
        else { tip.head = match &self.hover {
            Hit::Toggle => key("Toggle sidebar", "toggleSidebar"), Hit::Users => key("Profiles", "profiles"), Hit::Tasks => key("Task manager", "taskManager"), Hit::Threads => key("Threads", "threads"), Hit::Settings => "Settings (Ctrl+,)".into(),
            Hit::Min => "Minimize".into(), Hit::Max => if self.maximized { "Restore" } else { "Maximize" }.into(), Hit::Close => "Close".into(),
            Hit::AddWs => "New workspace".into(), Hit::AddFolder => "New folder".into(), Hit::FolderAdd(_) => "New workspace here".into(), Hit::FolderMore(_) => "Folder actions".into(), Hit::Pins => if self.set["pinnedCollapsed"] == true { "Expand pinned" } else { "Collapse pinned" }.into(), Hit::Ask(p) => self.ask_tip(*p)?,
            Hit::Plus(_) => key("New terminal in this group", "newTerminal"), Hit::Globe(_) => key("New browser tab", "browserTab"), Hit::Right(_) => key("Split horizontal", "splitH"), Hit::Down(_) => key("Split vertical", "splitV"),
            Hit::Full(_) => key(if self.model.now().is_some_and(|w| w.max.is_some()) { "Restore" } else { "Maximize" }, "maximizeTab"), Hit::More(_) => "More actions".into(), Hit::Flip(_) => "Switch between chat and terminal".into(),
            Hit::Tab(t) => crate::veil::tab(self.tab(t)?), Hit::Sound(t) => if self.sounds(t)? { "Unmute tab" } else { "Mute tab" }.into(), Hit::Term(_) if crate::veil::emails() && self.address().is_some() => if self.address()? { "Click to hide" } else { "Click to show" }.into(), Hit::LockShut(_) | Hit::Toast(_, 1) => "Dismiss".into(), Hit::Slide(_, d) => if *d < 0 { "Scroll tabs left" } else { "Scroll tabs right" }.into(), Hit::Dock(_) => "Dock".into(),
            Hit::Lane(b, l) => { let g = self.model.now()?.groups().into_iter().find(|g| g.id == *b)?; let (v, n) = (g.lane(l)?, g.tabs.iter().filter(|t| t.lane() == Some(l)).count()); format!("{} \u{b7} {n} tab{} \u{b7} click to {}", v["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Group"), if n == 1 { "" } else { "s" }, if v["collapsed"] == true { "expand" } else { "collapse" }) } Hit::TabClose(_) => key("Close", "closeTerminal"),
            Hit::Web(t, on) => match on { On::Back => "Back (Alt+Left)".into(), On::Forward => "Forward (Alt+Right)".into(), On::Reload => if self.web.page(t)?.loading { "Stop" } else { "Reload (Ctrl+R)" }.into(), On::Ask => key("Ask the browser", "askBrowser"), On::Pick => "Pick an element".into(), On::Out => if self.extras.contains_key(t) { "Open as tab" } else { "Open in new tab" }.into(), On::Float => "Float".into(), On::More => "More".into(), On::Zoom => "Reset zoom (Ctrl+0)".into(), On::Url | On::Retry | On::Away | On::Swap | On::Get | On::Halt => return None },
            Hit::Item(n) => { beside = true; self.menu.as_ref()?.item(*n).map(|i| i.tip.clone()).filter(|t| !t.is_empty())? }
            Hit::Past(Past::Close) => "Close".into(), Hit::Past(Past::Del(_)) => "Remove from history".into(),
            Hit::Past(Past::Row(i)) => self.past.as_ref()?.all.get(*i)?["url"].as_str()?.into(),
            Hit::FindPrev => "Previous (Shift+Enter)".into(), Hit::FindNext => "Next (Enter)".into(), Hit::FindClose => "Close (Esc)".into(),
            Hit::Chat(t, on) => { let l = self.chat_tip(t, on)?; if l.is_empty() { return None; } l }
            Hit::Over(t, i) => self.over_tip(t, *i)?, Hit::Pilot(t, 2) => self.pilot_tip(t)?, Hit::Pilot(_, 4) => "Agent and model".into(), Hit::Pilot(t, n) if *n > 8 => self.ask_tips(t, *n)?, Hit::Pilot(_, 5) => "History".into(), Hit::Pilot(t, 8) => if self.talk_hid(t) { "Show chat" } else { "Hide chat" }.into(), Hit::Pilot(_, 7) => self.hint.as_ref()?.1.clone(),
            Hit::Beside(h, p) => self.beside_tip(h, *p)?, Hit::Page(t) => self.web.page(t)?.tip.clone(), Hit::Sheet(p) => self.sheet.as_ref()?.tip(self, *p)?,
            Hit::Ws(id) => {
                let w = self.model.ws.iter().find(|w| w.id == *id)?;
                let tabs = w.tabs(); beside = true;
                let (pages, terms) = (tabs.iter().filter(|t| t.web()).count(), tabs.iter().filter(|t| t.plain()).count());
                for (n, icon, one, many) in [(terms, TERMINAL, "terminal tab", "terminal tabs"), (tabs.len() - pages - terms, CHAT, "chat tab", "chat tabs"), (pages, GLOBE, "browser tab", "browser tabs")] { if n > 0 { tip.rows.push((icon, format!("{n} {}", if n == 1 { one } else { many }))); } }
                if tabs.is_empty() { tip.rows.push((0, "No tabs".into())); }
                tip.programs = tabs.iter().filter_map(|t| self.running.get(&t.id).cloned()).collect();
                match self.model.shown().iter().position(|w| w.id == *id) { Some(i) if i < 9 => key(w.label(), &format!("switchWs{}", i + 1)), _ => w.label().into() }
            }
            _ => return None,
        }; }
        if tip.head.is_empty() { return None; }
        let (x, y) = self.mouse;
        let long = |r: Rect| r.w > self.z(240.0);
        let r = if matches!(self.hover, Hit::Page(_)) || self.hits.iter().rev().find(|h| h.1 == self.hover).is_some_and(|h| matches!(h.1, Hit::Sheet(_) | Hit::Beside(..)) && long(h.0)) { Rect::new(x, y, 0, self.z(16.0)) } else { self.hits.iter().rev().find(|h| h.1 == self.hover)?.0 };
        let r = self.hint.as_ref().map_or(r, |h| h.0);
        self.tip = Some((r, beside, tip)); self.all = true;
        None
    }
    /// Give a tab a name that stays.
    pub fn name_tab(&mut self, id: &str, name: &str) { if let Some(x) = self.tab_mut(id) { x.set("label", json!(name)); x.set("pinLabel", json!(true)); self.all = true; } }
    pub fn new_web(&mut self, group: Option<&str>, url: &str, from: Option<(&str, bool)>) {
        let n = self.model.now().map_or(0, |w| w.tabs().len()) + 1;
        let mut t = Tab::new(None, Some(web::host(url).unwrap_or(format!("browser {n}"))));
        t.set("type", json!("browser")); t.set("url", json!(if url.is_empty() { "about:blank" } else { url }));
        let behind = from.is_some_and(|f| f.1);
        if let Some((id, _)) = from.filter(|f| f.0.starts_with("popup-")) { t.id = id.into(); t.set("id", json!(id)); }
        let id = t.id.clone();
        let Some(w) = self.model.now_mut() else { return };
        let g = group.map(str::to_owned).or(w.focused().map(|g| g.id.clone()));
        if !behind { w.active = id.clone(); }
        match w.group_mut(&|x| Some(&x.id) == g.as_ref()) {
            Some(g) => { let at = if from.is_some() { g.tabs.iter().position(|x| x.id == g.active).map_or(g.tabs.len(), |i| i + 1) } else { g.tabs.len() }; if !behind { g.active = id.clone(); } g.tabs.insert(at, t); }
            None => { w.active = id.clone(); w.layout = Some(Node::Group(Group::of(t))); }
        }
        self.changed();
        if url.is_empty() { self.bar = Some(id); }
    }
    /// Whether closing it would lose something.
    fn holds(&self, t: &Tab) -> bool { if t.web() { !web::is_blank(self.web.page(&t.id).map_or(t.str("url").unwrap_or(""), |p| &p.url)) } else { !t.plain() } }
    pub fn navigate(&mut self, id: &str, url: &str) {
        self.bar = None; self.web_at = id.into();
        self.web.go(id, url); self.set_url(id, url);
        self.layout();
    }
    pub fn set_url(&mut self, id: &str, url: &str) {
        let Some(t) = self.tab_mut(id) else { return };
        if t.str("url") == Some(url) { return; }
        t.set("url", json!(url));
        if !t.is("pinLabel") { if let Some(h) = web::host(url) { t.set("label", json!(h.chars().take(28).collect::<String>())); } }
        self.panel_moved(id); self.touch();
    }
    /// What the browser engine tells.
    pub fn web_said(&mut self, v: &Value) {
        let id = v["page"].as_str().unwrap_or("").to_owned();
        let (word, n) = (|k: &str| v[k].as_str().unwrap_or("").to_owned(), |k: &str| v[k].as_i64().unwrap_or(0));
        let editing = self.bar.as_deref() == Some(&id); let live = id == crate::blocks::PAGE;
        let agent = crate::hands::number(&id);
        match v["is"].as_str().unwrap_or("") {
            "cdp" if crate::hands::got(&id, &v["got"]) => return,
            "full" => return self.filled(&id, v["on"] == true),
            "console" => { if let Some(a) = agent { tv_core::page::logs::console(a, &word("level"), &word("text"), &word("from"), n("line") as i32); } return; }
            // What an agent clicks opens no window of its own: the page it works in goes there.
            "tab" if agent.is_some_and(|a| tv_core::page::agent_active(a) || tv_core::page::agent_locked(a)) => { let (new, url) = (word("new"), word("url")); self.web.adopt(&new, &url, v["win"].as_u64().unwrap_or(0), v["own"] == true); self.web.close(&new); if url.starts_with("http://") || url.starts_with("https://") { let from = self.web.page(&id).map(|p| p.url.clone()).unwrap_or_default(); self.web.say(&id, "cdp", json!({ "send": { "id": 1_400_000_000u64, "method": "Page.navigate", "params": { "url": url, "referrer": from } } })); } return; }
            "menu" if agent.is_some_and(tv_core::page::agent_active) => return,
            "tab" if !live => { let (new, url) = (word("new"), word("url")); self.web.adopt(&new, &url, v["win"].as_u64().unwrap_or(0), v["own"] == true); if self.extras.contains_key(&id) { return self.web_page(&id, &url, Some(&new), v["behind"] == true); } let g = self.model.now().and_then(|w| w.groups().into_iter().find(|g| g.tabs.iter().any(|t| t.id == id)).map(|g| g.id.clone())); return self.new_web(g.as_deref(), &url, Some((&new, v["behind"] == true))); }
            "ready" => { if let Some(w) = v["win"].as_u64() { self.web.slots.child(&id, w); self.all = true; } return; }
            // (On X11 it says so before it has the keyboard: there a click is heard of in another way, see `slot`.)
            "here" => return self.web.answered(),
            "windowless" => { self.web.windowless(); return self.engine_over(); }
            "focused" => return if cfg!(windows) { self.page_takes(&id) }, "hotkey" => return self.page_hot(v),
            "closed" => {
                self.web.slots.close(&id);
                if let Some(tab) = id.strip_suffix("#tools") { if self.web.pages.remove(&id).is_some() { self.docks.remove(tab); self.layout(); } }
                else if self.extras.contains_key(&id) { self.web.pages.remove(&id); self.shut_inside(&id); }
                else if self.web.pages.remove(&id).is_some() && self.model.of_tab(&id).is_some() { self.drop_tab(&id); self.changed(); }
                return;
            }
            "picture" => { self.blocks_keep(&id); self.web.picture(&id, v); if live { self.blocks_web("picture"); } return; } "tab" | "menu" | "state" | "went" | "url" | "title" | "icon" | "asks" if live => return, "dialog" if live => return self.page_says(&id, v), "gone" | "failed" | "paint" if live => return self.blocks_web(v["is"].as_str().unwrap_or("")),
            "image" => { if let Some((w, h, px)) = self.web.copied(v) { clip_pic(crate::pics::Pic { w: w as i32, h: h as i32, px }); } return; }
            // An agent at work here takes what was attached for it.
            "file" => return if let Some(l) = self.ask_gives(&id, &v) { self.web.say(&id, "files", json!({ "files": l })) } else { crate::files::choose(crate::ask::File::Page(id, crate::ask::Wish { many: v["many"] == true, folder: v["folder"] == true, kinds: v["kinds"].as_array().into_iter().flatten().filter_map(|k| k.as_str().map(str::to_owned)).collect() })) },
            "pick" => return self.page_pick(&id, v),
            "noimage" => return self.say("Could not copy the image"),
            "taken" => return set_clip(word("text"), false),
            "saved" => return self.say(&format!("Saved {}", word("path"))), "unsaved" => return self.say(&format!("{} could not be downloaded", word("name"))),
            _ => {}
        }
        if v["is"] == "asks" { return self.page_asks(&id, v); } if v["is"] == "dialog" { return self.page_says(&id, v); } if v["is"] == "dialog-gone" { return self.page_over(&id); }
        let Some(p) = self.web.pages.get_mut(&id) else { return };
        match v["is"].as_str().unwrap_or("") {
            "paint" => { for r in v["parts"].as_array().into_iter().flatten() { let n = |i: usize| r[i].as_i64().unwrap_or(0) as i32; p.news.push(Rect::new(n(0), n(1), n(2), n(3))); } if p.news.len() > 24 { let (w, h) = p.pic.as_ref().map_or((0, 0), |c| (c.w, c.h)); p.news = vec![Rect::new(0, 0, w, h)]; } }
            "state" => { if let Some(a) = agent { tv_core::page::zoomed(a, v["zoom"].as_f64().unwrap_or(0.0)); crate::hands::event(&id, "state", json!({ "back": v["back"], "forward": v["forward"] })); }
                p.told(v["zoom"].as_f64().unwrap_or(0.0)); (p.loading, p.back, p.forward) = (v["loading"] == true, v["back"] == true, v["forward"] == true); self.all = true; let still = v["loading"] != true; if still { let (u, t) = (p.url.clone(), p.title.clone()); if !id.ends_with("#tools") { std::thread::spawn(move || web::remember(&u, &t)); } } if still { self.over_loaded(&id); self.fit_page(&id); } }
            "went" | "url" => {
                let u = word("url"); if v["is"] == "went" { self.web.arrived(&id); } let Some(p) = self.web.pages.get_mut(&id) else { return };
                if web::is_blank(&u) || id.ends_with("#tools") { return; }
                if v["is"] == "went" { (p.failed, p.tries, p.again) = (None, 0, None); p.takes = false; p.picking = false; p.icon = None; if self.find.as_ref().is_some_and(|f| f.tab == id) { self.find = None; } }
                p.url = u.clone(); if !editing { p.bar = Field { text: u.clone(), ..Default::default() }; }
                self.set_url(&id, &u); self.all = true; if v["is"] == "went" { self.fit_page(&id); }
            }
            "tip" => { p.tip = word("text"); let on = self.tip.is_some(); if on || !self.web.page(&id).is_some_and(|p| p.tip.is_empty()) { self.untip(); self.tip_at = Some(Instant::now() + Duration::from_millis(if on { 100 } else { 700 })); } }
            "sound" => { p.sound = v["on"] == true; self.all = true; }
            "title" => { p.title = word("title"); crate::hands::event(&id, "state", json!({ "title": word("title") })); }
            "icon" => { p.icon = Some(crate::logos::fit(&web::unhex(&word("px")), n("w") as usize, n("h") as usize, (13.0 * self.scale).round() as i32)); self.all = true; }
            "failed" => { crate::hands::event(&id, "did-fail-load", json!({ "errorCode": n("code"), "errorDescription": word("text"), "isMainFrame": true })); if p.tries < 3 { p.tries += 1; p.again = Some(Instant::now() + Duration::from_millis(500)); p.loading = true; self.all = true; return; } p.failed = Some(web::Fault::Reach(word("url"), word("text"))); p.icon = None; p.loading = false; self.all = true; self.over_loaded(&id); }
            "gone" => { p.failed = Some(web::Fault::Crash); p.loading = false; self.all = true; }
            "cursor" => { p.cursor = n("cursor") as u32; self.cursor(); }
            "found" => { p.found = Some((n("at"), n("count"))); if let Some(f) = self.find.as_mut().filter(|f| f.tab == id) { f.found = n("count") > 0; self.all = true; } }
            "wheels" => p.takes = v["takes"] == true,
            "zoomed" => { let l = v["level"].as_f64().unwrap_or(0.0); self.web.zoomed_itself(&id, l); self.all = true; } "wheelzoom" => { self.web.zoom(&id, if v["by"].as_i64() < Some(0) { -1 } else { 1 }); self.all = true; }
            "menu" => self.page_menu(&id, v),
            // The engine's own menu is there, and has the mouse: this window doesn't hear that the button came up.
            // (When it goes, the mouse may be anywhere.)
            "own-menu" if v["gone"] == true => { self.web.own_menu = None; if let Some(p) = self.window.as_ref().and_then(|w| crate::pointer_now(w)) { if p.0 >= 0 && p.1 >= 0 && p.0 < self.size.0 && p.1 < self.size.1 { self.moved(PhysicalPosition::new(p.0 as f64, p.1 as f64)); } else { self.left(); } } }
            "own-menu" => { self.web.own_menu = Some(id.clone()); if matches!(&self.drag, Some(Drag::Page(t, 2)) if *t == id) { self.drag = None; self.to_page(&id, "press", json!({ "b": 2, "n": 1, "up": true })); } }
            // Something of the engine's own menu that is this window's to do.
            "chose" => { let of = word("of"); let n = |k: &str| v[k].as_i64().unwrap_or(0) as i32; let a = match v["what"].as_str().unwrap_or("") { "tab" => Act::NewWeb(String::new(), of), "out" => Act::Outside(of), "copy" => Act::CopyText(of), "image" => Act::CopyImage(id.clone(), of), "find" => Act::Find(id.clone()), "inspect" => Act::Inspect(id.clone(), n("x"), n("y")), "print" => { tv_core::files::open(&of); return; }, _ => return }; self.act(a, true); self.all = true; }
            "cdp" if v["got"]["id"] == crate::drawn::SHOWS => if let Some(c) = v["got"]["result"]["data"].as_str().map(str::to_owned) { std::thread::spawn(move || if let Some(c) = tv_core::util::unb64(&c).and_then(|b| image::load_from_memory(&b).ok()) { let c = c.to_rgb8(); let l: Vec<u32> = c.pixels().map(|p| u32::from_be_bytes([0, p[0], p[1], p[2]])).collect(); crate::tell(crate::Ev::Shows(id, crate::drawn::flat(crate::drawn::upper(&l, c.width() as i32, c.height() as i32), 6).is_some())); }); },
            "cdp" if v["got"]["id"] == crate::glass::SEEN => if let Some(c) = v["got"]["result"]["data"].as_str() { crate::glass::seen(id, c.to_owned()); },
            "cdp" if v["got"]["id"] == LOOK => { if let Some(o) = self.over.get_mut(&id) { o.looked = Some(Instant::now()); o.looking = None; self.tick = true; } if let Some(c) = v["got"]["result"]["data"].as_str().filter(|_| p.direct && p.taken != 0).map(str::to_owned) { std::thread::spawn(move || if let Some(c) = tv_core::util::unb64(&c).and_then(|b| image::load_from_memory(&b).ok()) { let c = c.to_rgb8(); crate::tell(crate::Ev::Look(id, c.width() as i32, c.height() as i32, c.pixels().map(|p| u32::from_be_bytes([0, p[0], p[1], p[2]])).collect())); }); } }
            "cdp" if v["got"]["id"] == TYPES => { self.glass.types = v["got"]["result"]["result"]["value"] == true; self.glass_news(); }
            "cdp" if v["got"]["id"] == PICK => { p.picking = false; self.all = true; let x = v["got"]["result"]["result"]["value"].clone(); if x.is_object() {
                // The frame around it goes away first: the page's own picture is taken when the window over it opens.
                if p.direct && v["late"].is_null() { let mut v = v.clone(); v["late"] = json!(true); p.picking = true; std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(90)); crate::tell(crate::Ev::Web(v)); }); return; }
                self.picked(&id, &x); } }
            _ => {}
        }
    }
    /// A page's list of choices, when its browser can't show one.
    fn page_pick(&mut self, id: &str, v: &Value) {
        let Some(at) = self.page_rect(id) else { return }; let k = self.scale; let n = |c: &str| (v[c].as_f64().unwrap_or(0.0) as f32 * k) as i32; let mut l: Vec<Item> = vec![]; let mut last = "";
        for o in v["items"].as_array().into_iter().flatten() {
            let g = o["group"].as_str().unwrap_or(""); if g != last { last = g; if !g.is_empty() { l.push(Item { label: g.to_owned().into(), act: Act::PagePick(id.into(), -1), off: true, sep: !l.is_empty(), ..Default::default() }); } }
            l.push(Item { icon: 0, label: o["text"].as_str().unwrap_or("").to_owned().into(), act: Act::PagePick(id.into(), o["i"].as_i64().unwrap_or(0)), off: o["off"] == true, picked: o["on"] == true, ..Default::default() });
        }
        self.open_items(Menu::new((at.x + n("x"), at.y + n("y") + self.z(2.0)), l));
    }
    /// The engine stopped by itself: its pages say so, or are opened again.
    pub fn engine_over(&mut self) { self.docks.clear(); self.all = true; self.layout(); }
    /// Which browser draws the pages, as the settings have it.
    pub fn web_engine(&mut self) {
        let v = crate::settings::value(self, "browserEngine"); let v = v.as_str().unwrap_or("").to_owned(); let to = if v == "custom" { crate::settings::value(self, "browserPath").as_str().unwrap_or("").trim().to_owned() } else { v }; let to = if to.is_empty() || std::path::Path::new(&to).is_file() { to } else { String::new() };
        if to != self.web.browser { self.web.other(to); self.engine_over(); }
    }
    /// Copying and pasting in pages is this window's own business: on Wayland, and with a browser that has a clipboard of its own.
    fn clips(&self) -> bool { self.wayland || self.web.alien && self.web.pictures() }
    fn page_menu(&mut self, id: &str, v: &Value) {
        let Some(at) = self.page_rect(id) else { return };
        let (w, t) = (|k: &str| v[k].as_str().unwrap_or("").to_owned(), id.to_owned()); let mut v = v.clone(); if self.web.guest(id) { if let Some(p) = self.window.as_ref().and_then(|w| crate::pointer_now(w)) { v["x"] = json!((p.0 - at.x) as f32 / self.scale); v["y"] = json!((p.1 - at.y) as f32 / self.scale); self.mouse = p; } } let v = &v;
        let web = |u: &str| { let u = u.to_ascii_lowercase(); u.starts_with("http://") || u.starts_with("https://") };
        let mut l: Vec<Item> = vec![];
        let mut group = |g: Vec<(u32, String, &str, Act)>| for (n, (icon, label, keys, act)) in g.into_iter().enumerate() { let sep = n == 0 && !l.is_empty(); l.push(Item { icon, label: label.into(), keys: keys.into(), act, sep, ..Default::default() }); };
        let (link, src, can) = (w("link"), w("src"), v["can"].as_u64().unwrap_or(0));
        let cmd = |icon: u32, label: &str, keys: &'static str, what: &'static str| (icon, label.to_owned(), keys, Act::Web(t.clone(), what));
        if web(&link) { group(vec![(PLUS, "Open link in new tab".into(), "", Act::NewWeb(String::new(), link.clone())), (OUT, "Open link in default browser".into(), "", Act::Outside(link.clone())), (LINK, "Copy link address".into(), "", Act::CopyText(link))]); }
        else if !link.is_empty() { group(vec![(LINK, "Copy link address".into(), "", Act::CopyText(link))]); }
        if v["image"] == true && !src.is_empty() { let mut g = vec![]; if web(&src) { g.push((IMAGE, "Open image in new tab".into(), "", Act::NewWeb(String::new(), src.clone()))); } g.push((COPY, "Copy image".into(), "", Act::CopyImage(t.clone(), src.clone()))); g.push((LINK, "Copy image address".into(), "", Act::CopyText(src))); group(g); }
        if v["edit"] == true {
            group(v["words"].as_array().into_iter().flatten().filter_map(|w| w.as_str()).map(|w| (0, w.to_owned(), "", Act::Word(t.clone(), w.into()))).collect());
            let mut g = vec![]; for (bit, i) in [(1, cmd(0xe19b, "Undo", "Ctrl+Z", "undo")), (2, cmd(0xe143, "Redo", "Ctrl+Shift+Z", "redo"))] { if can & bit != 0 { g.push(i); } } group(g);
            let mut g = vec![]; for (bit, i) in [(4, cmd(0xe14e, "Cut", "Ctrl+X", "cut")), (8, cmd(COPY, "Copy", "Ctrl+C", "copy")), (16, cmd(PASTE, "Paste", "Ctrl+V", "paste")), (0, cmd(TERMINAL, "Select all", "Ctrl+A", "all"))] { if bit == 0 || can & bit != 0 { g.push(i); } } group(g);
        } else if !w("text").trim().is_empty() { group(vec![cmd(COPY, "Copy", "Ctrl+C", "copy")]); }
        if !id.ends_with("#tools") {
            let (b, f) = self.web.page(id).map_or((false, false), |p| (p.back, p.forward));
            let mut g = vec![]; if b { g.push(cmd(0xe048, "Back", "Alt+Left", "back")); } if f { g.push(cmd(0xe049, "Forward", "Alt+Right", "forward")); } g.push(cmd(RELOAD, "Reload", "Ctrl+R", "reload")); group(g);
            group(vec![(SEARCH, "Find in page".into(), "Ctrl+F", Act::Find(t.clone())), (CODE, "Inspect".into(), "", Act::Inspect(t.clone(), v["x"].as_i64().unwrap_or(0) as i32, v["y"].as_i64().unwrap_or(0) as i32))]);
        }
        let k = self.scale; let n = |c: &str| (v[c].as_f64().unwrap_or(0.0) as f32 * k) as i32;
        self.open_items(Menu::new((at.x + n("x"), at.y + n("y")), l));
    }
    fn more_menu(&mut self, tab: &str) {
        let i = |icon, label: &'static str, keys: &str, act, sep| Item { icon, label: label.into(), keys: keys.into(), act, sep, ..Default::default() };
        let t = || tab.to_owned();
        let blank = self.web.page(tab).is_none_or(|p| web::is_blank(&p.url)); let on = self.docks.get(tab).map(|d| d.0); let c = crate::icons::icon;
        let l = if let Some(h) = self.host_of(tab).filter(|_| self.extras.contains_key(tab)) {
            // Beside a chat: what such a page needs, and nothing of the browser's own.
            let b = |w: &str| Act::Beside(h.clone(), format!("{w}|{tab}")); let (zoom, url) = self.web.page(tab).map_or((100, String::new()), |p| (p.zoom, p.url.clone()));
            let mut l = vec![i(c("picture-in-picture"), "Float", "", b("floatid"), false), i(c("magnifying-glass-plus"), "Zoom in", "Ctrl+=", b("zin"), true), i(c("magnifying-glass-minus"), "Zoom out", "Ctrl+-", b("zout"), false)];
            if zoom != 100 { l.push(Item { label: format!("Reset zoom ({zoom}%)").into(), ..i(c("arrow-counter-clockwise"), "", "Ctrl+0", b("z0"), false) }); }
            if !blank { l.push(if on.is_some() { i(CODE, "Close developer tools", "", Act::Untool(t()), true) } else { i(CODE, "Developer tools", "", Act::Dock(t(), "external"), true) }); }
            l.extend([i(GLOBE, "Open in system browser", "", Act::Outside(url.clone()), true), i(COPY, "Copy link", "", Act::CopyText(url), false)]); l
        } else {
            let mut sub = vec![i(0, if on.is_some() { "Close developer tools" } else { "Open developer tools" }, "F12", if on.is_some() { Act::Untool(t()) } else { Act::Dock(t(), self.dock) }, false)];
            for (label, d) in [("Dock right", "right"), ("Dock left", "left"), ("Dock bottom", "bottom"), ("Separate window", "external")] { sub.push(i(if self.dock == d { CHECK } else { 0 }, label, "", Act::Dock(t(), d), false)); }
            vec![i(HISTORY, "History", "Ctrl+H", Act::History(t()), false), Item { sub, off: blank, ..i(CODE, "Developer tools", "", Act::Nothing, false) }]
        };
        let at = self.hits.iter().find(|h| h.1 == Hit::Web(t(), On::More)).map_or(self.mouse, |h| (h.0.x + h.0.w, h.0.y + h.0.h + self.z(6.0)));
        let chip = Some((t(), "more")); self.open_items(Menu { right: true, chip, ..Menu::new(at, l) });
    }
    /// The history opens, or closes when it is open.
    fn history(&mut self, tab: &str) {
        self.all = true; self.bar = None; self.find = None;
        if self.past.take().is_some() { return; }
        self.past = Some(Drawer { tab: tab.into(), field: Field::default(), all: web::history(), list: vec![], top: 0, tall: 0 });
        self.search_past();
    }
    fn search_past(&mut self) {
        let Some(d) = &mut self.past else { return };
        let q = d.field.text.trim().to_lowercase();
        d.list = (0..d.all.len()).filter(|i| q.is_empty() || format!("{} {}", d.all[*i]["title"].as_str().unwrap_or(""), d.all[*i]["url"].as_str().unwrap_or("")).to_lowercase().contains(&q)).collect();
        d.top = 0; self.all = true;
    }
    fn on_past(&mut self, h: Past) {
        let Some(d) = &mut self.past else { return };
        match h {
            Past::Body => {} Past::Close => self.past = None,
            Past::Row(i) => { let (t, u) = (d.tab.clone(), d.all[i]["url"].as_str().unwrap_or("").to_owned()); self.past = None; self.navigate(&t, &u); }
            Past::Del(i) => { let u = d.all[i]["url"].clone(); d.all = web::history().into_iter().filter(|h| h["url"] != u).collect(); web::save_history(d.all.clone()); let top = d.top; self.search_past(); self.past.as_mut().unwrap().top = top; }
            Past::Clear => if !d.all.is_empty() { self.act(Act::Forget, false); },
        }
        self.all = true;
    }
    fn dock_tools(&mut self, tab: &str, dock: &'static str, at: Option<(i32, i32)>) {
        let dock = if self.web.alien && dock == "external" { self.say("With your own browser the developer tools stay in this window"); "bottom" } else { dock };
        if self.dock != dock { self.dock = dock; web::save_dock(dock); }
        if dock == "external" { self.untool(tab); return self.web.say(&web::tools(tab), "tools", json!({ "of": tab, "apart": true })); }
        let (open, part) = (self.docks.contains_key(tab), self.docks.get(tab).map_or(0.4, |d| d.1));
        self.docks.insert(tab.into(), (dock, part));
        if !open || at.is_some() { if let Some(r) = self.pane(tab).and_then(|p| self.page_rects(tab, p.area).1) { self.web.open_tools(tab, r.1.w, r.1.h, self.scale, at); } }
        self.layout();
    }
    fn untool(&mut self, tab: &str) { if self.docks.remove(tab).is_some() { self.web.close_tools(tab); self.layout(); } }
    pub fn on_bar(&mut self, tab: &str, on: On) {
        // While an agent has the page its controls rest.
        if self.page_blocked(tab) && !matches!(on, On::Ask | On::Out | On::Float | On::More) { return; } let Some(p) = self.web.pages.get_mut(tab) else { return };
        match on {
            On::Back => self.web.say(tab, "back", json!({})), On::Forward => self.web.say(tab, "forward", json!({})),
            On::Reload => if p.failed.is_some() { let u = p.url.clone(); self.navigate(tab, &u); } else if p.loading { self.web.say(tab, "stop", json!({})); } else { self.web.say(tab, "reload", json!({})); },
            On::Retry => { let u = p.url.clone(); self.navigate(tab, &u); } On::Away => { let u = p.url.clone(); self.act(Act::Outside(u), true); }
            On::Get => self.get_engine(), On::Halt => self.stop_engine(),
            On::Swap => if let Some(b) = self.web.exe().and_then(|e| crate::driver::better(&e)) { crate::settings::put(self, "browserEngine", json!(b.1.to_string_lossy())); self.all = true; }
            On::Url => { if self.bar.as_deref() != Some(tab) { p.bar.cur = p.bar.text.len(); p.bar.all = !p.bar.text.is_empty(); self.bar = Some(tab.into()); } else { p.bar.all = false; } }
            On::Zoom => self.web.unzoom(tab),
            On::Ask => { self.ask_page(tab); return; }
            On::Pick => if p.picking { self.web.run(tab, PICK + 1, "window.__tvPickCancel?.()"); } else if !web::is_blank(&p.url) && p.failed.is_none() { p.picking = true; let c = self.theme.accent; self.web_at = tab.into(); self.bar = None; self.web.run(tab, PICK, &format!("({})('#{c:06x}')", include_str!("../assets/pick.js"))); },
            On::Float => { if let Some(h) = self.host_of(tab) { self.web_out(&h, tab, true); } }
            On::Out if self.extras.contains_key(tab) => { if let Some(h) = self.host_of(tab) { self.web_out(&h, tab, false); } }
            On::Out => if !web::is_blank(&p.url) { let u = p.url.clone(); self.new_web(None, &u, None); },
            On::More => self.more_menu(tab),
        }
        self.all = true;
    }
    /// The page that has the keyboard.
    pub fn web_active(&self) -> Option<String> {
        let a = self.active()?; if self.blocks.typing && self.web_at == crate::blocks::PAGE && self.is_chat(&a) && self.blocks.at.as_ref().is_some_and(|b| self.chat_active().as_ref() == Some(&b.0)) && self.dialog.is_none() && self.menu.is_none() { return Some(crate::blocks::PAGE.into()); }
        if self.sheet.is_some() || self.bar.is_some() || self.past.is_some() || self.find.is_some() || self.asking().is_some() || self.dialog.is_some() || self.menu.is_some() || !self.tab(&a)?.web() { return None; }
        Some(if self.web_at == web::tools(&a) && self.docks.contains_key(&a) { self.web_at.clone() } else { a })
    }
    /// Files that were dropped arrive one by one, and before the mouse says where. When to look again.
    pub fn drops(&mut self, now: Instant) -> Option<Instant> {
        let by = self.drop_by?;
        if by > now { return Some(by); }
        self.drop_by = None;
        let l = std::mem::take(&mut self.drops); if self.drop_folders(&l) { return None; }
        if let Hit::Shelf(crate::shelf::On::Card(t)) = self.at(self.mouse.0, self.mouse.1) { self.open_thread(&t); if let Some(id) = self.active().filter(|a| self.is_chat(a)) { self.chat_attach(&id, l); } return None; }
        if let Some(id) = match self.at(self.mouse.0, self.mouse.1) { Hit::Page(id) if id != crate::blocks::PAGE => Some(id), _ => None } { self.to_page(&id, "drop", json!({ "files": l })); } else if let Hit::Pilot(id, _) = self.at(self.mouse.0, self.mouse.1) { self.ask_attach(&id, l); } else if let Hit::Chat(id, _) = self.at(self.mouse.0, self.mouse.1) { self.focus(&id); self.chat_attach(&id, l); } else { let to = if let Hit::Term(t) = self.at(self.mouse.0, self.mouse.1) { Some(t) } else { self.active_tv().map(|t| t.0) }; if let Some(t) = to { self.drop_on_term(&t, &l); } }
        None
    }
    /// While a page loads, its bar moves. When to look again.
    pub fn web_loads(&mut self, now: Instant) -> Option<Instant> {
        let l: Vec<String> = self.panes.iter().filter_map(|p| p.tab.clone()).filter(|t| self.web.page(t).is_some_and(|p| p.loading)).collect();
        if l.is_empty() { return None; }
        if self.tick_at <= now { self.tick_at = now + Duration::from_millis(33); for t in l { let w = self.page_rect(&t).map_or(0, |r| r.w); let h = self.z(2.0); self.web.pages.get_mut(&t).unwrap().news.push(Rect::new(0, 0, w, h)); } }
        Some(self.tick_at)
    }
    /// An order to a page; those about the clipboard are this window's own business on Wayland.
    fn web_clip(&mut self, id: &str, what: &str) {
        if self.clips() && what == "paste" { return paste(format!("page:{id}"), false); }
        if self.clips() && (what == "copy" || what == "cut") { self.web.say(id, "take", json!({ "cut": what == "cut" })); if what == "cut" { return; } }
        self.web.say(id, what, json!({}));
    }
    /// The keys that are this window's while a page with a window of its own has the keyboard.
    fn page_keys(&self, id: &str) -> Value {
        let mut l: Vec<(u32, String)> = crate::SHORTCUTS.iter().map(|s| self.bound(s.0)).filter_map(|s| { let on = |k: &str, n: u32| if s[k] == true { n } else { 0 }; let k = s["key"].as_str().filter(|k| !k.is_empty() && *k != "Click")?; Some((on("shift", 2) | on("ctrl", 4) | on("alt", 8) | on("meta", 128), k.to_owned())) }).collect();
        let mut add = |held: u32, k: &str| if !l.iter().any(|x| x.0 == held && x.1.eq_ignore_ascii_case(k)) { l.push((held, k.into())); };
        if self.filled.is_some() || self.asks_open(id) { add(0, "Escape"); } add(4, "Tab"); add(6, "Tab"); add(4, ","); add(0, "F12"); add(6, "i"); if !id.ends_with("#tools") { for (h, k) in [(4, "f"), (4, "l"), (8, "d"), (0, "F6"), (4, "h"), (4, "r"), (0, "F5"), (6, "r"), (4, "F5"), (8, "ArrowLeft"), (8, "ArrowRight"), (4, "="), (6, "="), (4, "+"), (6, "+"), (4, "-"), (6, "-"), (4, "0")] { add(h, k); } }
        if self.owner().is_some_and(|o| self.talks(&o)) { add(4, "j"); add(12, "b"); add(4, "w"); }
        json!(l)
    }
    /// One of those.
    fn page_hot(&mut self, v: &Value) {
        let (held, key) = (v["held"].as_u64().unwrap_or(0), v["key"].as_str().unwrap_or("").to_owned()); let mut m = ModifiersState::empty(); for (n, f) in [(2, ModifiersState::SHIFT), (4, ModifiersState::CONTROL), (8, ModifiersState::ALT), (128, ModifiersState::SUPER)] { m.set(f, held & n != 0); }
        if self.menu.is_some() || self.dialog.is_some() || self.sheet.is_some() { return; } let c = if key.chars().count() == 1 { key.to_lowercase() } else { key.clone() }; let c2 = if c == "Tab" { "tab" } else { &c };
        if c == "Escape" { if self.filled.is_some() { return self.unfill(true); } if let Some(k) = self.web_active().filter(|k| self.asks_open(k)) { return self.pilot_shut(&k); } }
        self.untip(); if self.beside_key_(c2, v["again"] == true, m) { return; }
        let pressed = keys::with(m, &key); if let Some((name, _, _)) = crate::SHORTCUTS.iter().find(|s| keys::same(&self.bound(s.0), &pressed)) { if self.shortcut(name) { return; } }
        if c == "," && m.control_key() { return self.settings_page(None); } if c == "Tab" { let d = if m.shift_key() { -1 } else { 1 }; return if self.by_use() { self.used(d, false) } else { self.next_tab(d) }; } self.web_key_(&c, m);
    }
    /// A page with a window of its own has the keyboard now: as if this window had seen the click on it.
    fn page_takes(&mut self, id: &str) {
        let own = self.web.got_keys(id) && cfg!(windows) || self.clicked_page; if self.web_active().as_deref() == Some(id) { if self.web.alien { self.web.slots.untype(); if self.menu.take().is_some() { self.menu_by = Hit::None; self.all = true; } } return; }
        if self.web.alien { self.web.slots.untype(); } if !own || self.dialog.is_some() || self.sheet.is_some() { return self.web.slots.untype(); }
        self.untip(); if self.menu.take().is_some() { self.menu_by = Hit::None; } if self.shelf.typing != 0 { self.shelf_away(); } self.past = None; if self.bar.is_some() { self.leave_bar(); } self.ask_at = None; self.all = true;
        let tab = id.strip_suffix("#tools").unwrap_or(id).to_owned(); self.focus(&tab); self.web_at = id.into(); if self.find.take().is_some() { self.web.say(&tab, "find", json!({})); } if !self.focused { self.focus_window(true); }
    }
    /// This window itself was given the keyboard: whoever types in it now gets it.
    pub fn keys_back(&mut self) { match self.web_active().filter(|i| self.web.typed(i)) { Some(id) => { self.web.forget_keys(&id); self.tick = true; } None => self.web.slots.untype() } }
    /// One clicked in a page's own window. (Where the engine says so by itself, that is enough.)
    pub fn page_clicked(&mut self, w: u64) { if cfg!(windows) && !self.web.alien { return; } if let Some(id) = self.web.slots.whose(w) { self.clicked_page = true; self.page_takes(&id); self.clicked_page = false; self.web.forget_keys(&id); self.tick = true; } }
    /// Why this window has to know what a page with a window of its own looks like: something of ours lies over it, and is see-through at its edges.
    fn page_why(&self, id: &str, r: Rect) -> u32 {
        let near = self.tip.as_ref().is_some_and(|t| { let c = t.0.inset(-self.z(420.0)).cut(&r); c.w > 0 && c.h > 0 }); let held = matches!(self.drag, Some(Drag::Tab(_, true) | Drag::Lane(_, _, true) | Drag::Side(_, true) | Drag::Thread(_, true))) || self.motion.ghost.is_some() || self.motion.halved();
        [self.menu.is_some(), self.dialog.is_some(), self.find.is_some(), self.past.is_some(), near, self.refer.is_some(), self.dropped_note.is_some() || self.attach_on.is_some() || self.lift.is_some(), self.toasts.any(), self.sheet.is_some(), self.peek || self.motion.peep.is_some(), self.turn_shown() || self.numbers.is_some(), held, self.asks_open(id) && !self.laid(id), self.over.contains_key(id) && !self.laid(id), self.covers.iter().any(|u| u.id == id && u.low > 0)].iter().enumerate().map(|(i, on)| (*on as u32) << i).sum()
    }
    /// Pages with a window of their own, as they look now, for what is about to lie over them.
    pub fn snap_pages(&mut self) -> Vec<(String, Rect)> {
        let l: Vec<(String, u32)> = self.web.pages.iter().filter(|p| p.1.direct && self.web.seen(p.0)).map(|p| (p.0.clone(), p.1.taken)).collect(); let mut new = vec![];
        for (id, was) in l {
            let Some(r) = self.page_rect(&id) else { continue }; let why = self.page_why(&id, r); if why == was { continue; }
            if why & !was != 0 { let s = crate::Stall::of("snap"); let got = self.web.slots.plain(&id); if std::env::var_os("TV_WEB_TRACE").is_some() { eprintln!("[snap] {:?} of {:?}", got.as_ref().map(|g| g.2.iter().filter(|p| **p == 0).count()), got.as_ref().map(|g| g.2.len())); }
                let got = got.filter(|g| g.2.iter().filter(|p| **p == 0).count() < g.2.len() / 100 * 97);
                /* What another program draws there, the screen may not tell; that program does. */ let ask = cfg!(windows) && self.web.guest(&id);
                if (got.is_none() || ask) && was == 0 { self.web.say(&id, "cdp", json!({ "send": { "id": LOOK, "method": "Page.captureScreenshot", "params": { "format": "jpeg", "quality": 92 } } })); }
                if let Some((w, h, mut px)) = got {
                // Where something lies over it already, what was taken before is still the best there is.
                let old = self.web.page(&id).and_then(|p| p.pic.as_ref()).filter(|o| (o.w, o.h) == (w, h)); if let Some(o) = old { for c in self.web.slots.holes(&id) { let c = Rect { x: c.x - r.x, y: c.y - r.y, ..c }; o.draw(&mut px, w, 0, 0, c); } }
                self.web.put(&id, web::Picture::own(w, h, px)); self.all = true; new.push((id.clone(), r));
            } drop(s); }
            if let Some(p) = self.web.pages.get_mut(&id) { p.taken = why; if why == 0 { p.pic = None; } p.news.clear(); }
        } new
    }
    /// The engine's own picture of a page has come: what lies over it, and is see-through at its edges, shows this around it.
    pub fn looked(&mut self, id: &str, w: i32, h: i32, px: Vec<u32>) {
        let Some(p) = self.web.pages.get_mut(id).filter(|p| p.direct && p.taken != 0) else { return }; let first = p.pic.as_ref().is_none_or(|o| (o.w, o.h) != (w, h)); p.pic = Some(web::Picture::own(w, h, px)); match self.over.get(id).filter(|_| !first) { Some(o) => if p.news.len() < 40 { p.news.extend(o.drawn.iter().copied()); }, None => { p.news = vec![Rect::new(0, 0, w, h)]; self.all = true; } } self.tick = true;
    }
    /// The windows of pages go where their places are painted now, less what lies over them.
    pub fn place_pages(&mut self) {
        if !self.web.slots.on() { self.lay.new.clear(); return; } self.lay_pages(); let (mut there, mut new) = (vec![], vec![]);
        for id in self.web.slots.names() {
            let Some(p) = self.web.page(&id).filter(|p| p.direct && !p.off() && self.web.slots.ready(&id)) else { continue }; let _ = p;
            if let (true, Some(u), Some(r)) = (self.web.seen(&id), self.covers.iter().find(|u| u.id == id), self.page_rect(&id)) { let mut l = u.holes.clone(); l.extend(self.motion.laid.iter().copied()); l.extend(self.lay.holes(&id)); /* With Ctrl held the mouse is ours: a browser would zoom by itself with the wheel. */ let deaf = self.page_blocked(&id) || self.web.guest(&id) && self.mods.control_key(); if self.web.slots.place(&id, r, &l, deaf) { new.push(id.clone()); } there.push(id); }
            else if let Some((w, h)) = self.web.unseen(&id) { let all = Rect::new(0, 0, w, h); self.web.slots.place(&id, all, &[all], true); there.push(id); }
        }
        for id in self.web.slots.names() { if !there.contains(&id) { self.web.slots.hide(&id); } } self.web.slots.done();
        // Nothing that can't be seen takes the keyboard: it is asked once more.
        for id in new { if self.web.page(&id).is_some_and(|p| p.focused()) { self.web.say(&id, "focus", json!({ "on": true })); } }
    }
    fn web_key(&mut self, e: &KeyEvent) -> bool { let c = match &e.logical_key { Key::Character(c) => c.to_lowercase(), Key::Named(n) => format!("{n:?}"), _ => return false }; self.web_key_(&c, self.mods) }
    fn web_key_(&mut self, c: &str, m: ModifiersState) -> bool {
        let Some(tab) = self.active().filter(|a| self.tab(a).is_some_and(|t| t.web())) else { return false };
        // Developer tools have such keys of their own.
        if self.web_active().is_some_and(|w| w.ends_with("#tools")) && c != "F12" && !(m.control_key() && m.shift_key() && c == "i") { return false; }
        match (m.control_key(), m.alt_key(), m.shift_key(), c) {
            (true, false, false, "f") => self.act(Act::Find(tab), false),
            (true, false, false, "l") | (false, true, false, "d") | (false, false, false, "F6") => { self.bar = None; self.on_bar(&tab, On::Url); }
            (true, false, false, "h") => self.history(&tab),
            (true, false, false, "r") | (false, false, false, "F5") => { if self.web.page(&tab).is_some_and(|p| p.loading) { self.web.say(&tab, "reload", json!({})); } else { self.on_bar(&tab, On::Reload); } }
            (true, false, true, "r") | (true, false, false, "F5") => self.web.say(&tab, "fresh", json!({})),
            (false, true, false, "ArrowLeft") => self.on_bar(&tab, On::Back), (false, true, false, "ArrowRight") => self.on_bar(&tab, On::Forward),
            (true, false, _, "+" | "=") => { self.web.zoom(&tab, 1); self.all = true; } (true, false, _, "-" | "_") => { self.web.zoom(&tab, -1); self.all = true; } (true, false, false, "0") => { self.web.zoom(&tab, 0); self.all = true; }
            (false, false, false, "F12") | (true, false, true, "i") => if self.docks.contains_key(&tab) { self.untool(&tab); } else if self.web.page(&tab).is_some_and(|p| !web::is_blank(&p.url)) { let d = self.dock; self.dock_tools(&tab, d, None); },
            _ => return false,
        }
        true
    }
    /// How large a cell of a terminal is, before the screen's scale.
    fn cell_of(&self, id: &str) -> (f32, f32) { let y = self.ty_of(id); let c = (y.w as f32 / self.scale, y.h as f32 / self.scale); terms::CELL.store((c.0.round() as u32) << 16 | c.1.round() as u32, SeqCst); c }
    pub fn grid(&self, a: Rect, ty: Type) -> Size { Size { cols: ((a.w - self.z(16.0) - self.z(14.0)) / ty.w).clamp(2, 1000) as usize, rows: ((a.h - self.z(8.0)) / ty.h).clamp(1, 1000) as usize } }
    /// A tab's terminal, started when it is first looked at.
    pub fn show(&self, t: &Tab, size: Size) -> Arc<Tv> {
        if let Some(v) = term::get(&t.id) {
            if crate::phone::held(&t.id) || crate::held::returns(&t.id) { return v; }
            let hold = self.hold.is_some(); let new = { let mut s = v.screen.lock(); let size = if hold { Size { cols: s.size.cols, ..size } } else { size }; let new = s.size != size; s.resize(size); s.cell = self.cell_of(&t.id); new };
            if new { v.news.store(true, SeqCst); } let told = (size.cols as u32) << 16 | size.rows as u32;
            if !hold && v.told.swap(told, SeqCst) != told { v.quiet.store(crate::chat::now(), SeqCst); terms::resize(&t.id, size.cols as u16, size.rows as u16); }
            return v;
        }
        let v = term::open(&t.id, size, &self.look); v.told.store((size.cols as u32) << 16 | size.rows as u32, SeqCst); v.screen.lock().cell = self.cell_of(&t.id); if let Some(l) = AGAIN.lock().unwrap().remove(&t.id) { v.say(&t.id, &l); }
        let (id, cwd, shell) = (t.id.clone(), t.str("cwd").map(str::to_owned), t.str("shell").map(str::to_owned));
        let spec = terms::Spec { id: id.clone(), cols: Some(size.cols as u16), rows: Some(size.rows as u16), cwd, shell, ..Default::default() };
        let run = RUNS.lock().unwrap().remove(&id);
        std::thread::spawn(move || if terms::create(spec) { term::agree(&id); if let Some(c) = run { terms::write(&id, c.as_bytes()); } } else { term::data(&id, "\r\n\x1b[31m[Error: Terminal failed to start. Check your shell settings and try opening a new tab.]\x1b[0m\r\n".into(), crate::news); });
        v
    }
    pub fn grid_origin(&self, a: Rect) -> (i32, i32) { (a.x + self.z(8.0), a.y + self.z(4.0)) }
    pub fn pane(&self, tab: &str) -> Option<&Pane> { self.panes.iter().find(|p| p.tab.as_deref() == Some(tab)) }
    /// What has the keyboard: the workspace's tab, or what stands beside the chat in it.
    pub fn active(&self) -> Option<String> { self.inside().map(|i| i.1.to_owned()).or_else(|| self.owner()) }
    /// The tab with the keyboard, as the lists of tabs know it.
    pub fn current(&self) -> Option<String> { self.active().filter(|a| self.model.ws.iter().any(|w| w.tab(a).is_some())).or_else(|| self.owner()) }
    /// Whether what is typed goes to a terminal.
    pub fn in_term(&mut self) -> bool { self.dialog.is_none() && self.sheet.is_none() && self.typing().is_none() && self.active_tv().is_some() }
    pub fn active_tv(&self) -> Option<(String, Arc<Tv>)> { let a = self.active()?; Some((a.clone(), self.pane(&a)?.tv.clone()?)) }
    pub fn clicked(&self) -> (i32, i32) { self.clicks.1 }
    pub fn pointer(&self) -> (i32, i32) { self.mouse }
    #[cfg(test)] pub fn mouse_at(&mut self, x: i32, y: i32) { self.mouse = (x, y); }
    pub fn drag_ask(&mut self, p: u32) { self.drag = Some(Drag::Ask(p)); }
    pub fn at(&self, x: i32, y: i32) -> Hit { let h = self.under(x, y); if self.drag.is_none() { if let Some(a) = self.areas.iter().rev().find(|a| a.r.has(x, y)).filter(|a| x >= a.thumb.x - 1) { let (m, n) = (self.under(a.r.x + a.r.w / 2, a.r.y + a.r.h / 2), &h); if self.scrolls(&m).is_some() && self.scrolls(&m) == self.scrolls(n) { return Hit::Rail(a.r.x, a.r.y); } } } h }
    /// What scrolls when the wheel turns there.
    fn scrolls(&self, h: &Hit) -> Option<Hit> {
        if self.menu.is_some() { return Some(Hit::Item(usize::MAX)); }
        Some(match h { Hit::Sheet(_) => Hit::Sheet(0), Hit::Ask(_) => Hit::Ask(0), Hit::Shelf(_) => Hit::Shelf(crate::shelf::On::Body), Hit::Past(_) => Hit::Past(Past::Body), Hit::Ws(_) | Hit::Folder(_) | Hit::FolderAdd(_) | Hit::FolderMore(_) | Hit::Pins if self.side_open() => Hit::Pins,
            Hit::Pilot(t, n) => Hit::Pilot(t.clone(), *n), Hit::Beside(h, p) => { use crate::panel::Part::*; Hit::Beside(h.clone(), match p { El(_) | Ground => Ground, p => *p }) } Hit::Chat(t, on) => Hit::Chat(t.clone(), if let crate::chat::On::Hint(_) = on { crate::chat::On::Hint(0) } else { crate::chat::On::Body }), _ => return None })
    }
    /// The bar was pressed: its handle follows the mouse, and beside the handle it goes on by a page.
    fn rail_press(&mut self, x: i32, y: i32) {
        let Some(a) = self.areas.iter().rev().find(|a| (a.r.x, a.r.y) == (x, y)).copied() else { return }; let m = self.mouse.1; self.scroll_at = (a.r.x + a.r.w / 2, a.r.y + a.r.h / 2);
        if m >= a.thumb.y && m < a.thumb.y + a.thumb.h { self.drag = Some(Drag::Rail((x, y), m - a.thumb.y)); self.all = true; return; }
        let on = self.under(self.scroll_at.0, self.scroll_at.1); if let Some(on) = self.scrolls(&on) { let by = a.r.h as f32 * 0.875; self.flows(); self.glide(on, 0.0, if m < a.thumb.y { by } else { -by }); }
    }
    fn rail_to(&mut self, at: (i32, i32), grab: i32) {
        let m = self.mouse.1; let Some(a) = self.areas.iter_mut().rev().find(|a| (a.r.x, a.r.y) == at) else { return };
        let to = ((m - grab - a.r.y) as f32 / (a.r.h - a.thumb.h).max(1) as f32 * a.tall as f32).round() as i32; let to = to.clamp(0, a.tall); let by = a.top - to; a.top = to; let p = self.scroll_at;
        if by != 0 { let on = self.under(p.0, p.1); if let Some(on) = self.scrolls(&on) { self.scroll_by(&on, 0, by); } }
    }
    /// Note what was painted now. `whole`: all of it, else only what is in `done`.
    pub fn is_max(&self, group: &str) -> bool { self.model.now().is_some_and(|w| w.max.as_deref() == Some(group)) }
    /// Where "Maximized" stands: at the right, or at the left while the mouse is where it would be.
    pub fn max_tag(&self, r: Rect, w: i32) -> Rect { let z = |v: f32| self.z(v); let (w, h, two) = (w + z(15.0), z(19.0), z(2.0)); let right = Rect::new(r.x + r.w - two - w, r.y + r.h - two - h, w, h); if self.max_corner(r).has(self.mouse.0, self.mouse.1) { Rect { x: r.x + two, ..right } } else { right } }
    fn max_corner(&self, r: Rect) -> Rect { let (w, h) = (self.z(80.0), self.z(24.0)); Rect::new(r.x + r.w - w, r.y + r.h - h, w, h) }
    /// The mouse went onto that corner, or off it.
    fn max_moves(&mut self, was: (i32, i32)) { let Some(p) = self.panes.iter().find(|p| !p.float && !p.sub && self.is_max(&p.group)) else { return }; let c = self.max_corner(p.rect); if c.has(was.0, was.1) != c.has(self.mouse.0, self.mouse.1) { self.all = true; } }
    pub fn noted(&mut self, new: Vec<crate::paint::Area>, whole: bool, done: &[Rect]) { if whole { self.areas = new; } else { self.areas.retain(|a| !done.iter().any(|d| d.has(a.r.x + a.r.w / 2, a.r.y + a.r.h / 2)) && !new.iter().any(|n| (n.r.x, n.r.y) == (a.r.x, a.r.y))); self.areas.extend(new); } self.low = self.areas.len(); }
    fn under(&self, x: i32, y: i32) -> Hit { self.hits.iter().rev().find(|h| h.0.has(x, y)).map_or(Hit::None, |h| h.1.clone()) }

    // ── Saving ──
    pub fn touch(&mut self) { self.save_at = Some(Instant::now() + Duration::from_millis(400)); }
    pub fn save(&mut self) {
        self.save_at = None;
        for w in &mut self.model.ws { let ids: Vec<String> = w.tabs().iter().map(|t| t.id.clone()).collect(); for id in ids {
            let Some(d) = terms::folder(&id) else { continue };
            if let Some(t) = w.holder(&id).and_then(|g| g.tabs.iter_mut().find(|t| t.id == id)) { t.set("cwd", json!(d)); }
        } }
        let mut v = json!({}); self.model.write(&mut v); v["sidebarExpanded"] = json!(self.side); v["pinnedCollapsed"] = json!(self.set["pinnedCollapsed"] == true); v["sidebarWidth"] = json!(self.side_w.round() as i64);
        let gone: Vec<String> = std::mem::take(&mut self.chosen).into_iter().filter(|k| { if !self.set[k].is_null() { v[k] = self.set[k].clone(); } self.set[k].is_null() }).collect();
        crate::keep::put(crate::keep::Job { to: config::state_path(), new: v, gone, closed: self.closed.clone() });
    }
    /// Saved, and on the disk: before the app ends, or something else reads it.
    pub fn save_now(&mut self) { self.save(); crate::keep::done(); }
    /// The complete app may have changed the theme or the font meanwhile.
    pub fn look_again(&mut self) {
        if crate::keep::busy() { return; } let now = seen(); if self.state_seen == now || crate::keep::last() == now { self.state_seen = now; return; }
        self.state_seen = now;
        if let Some(v) = config::read_json(&config::state_path()) { self.settings(v); self.layout(); }
    }

    // ── Workspaces and tabs ──
    fn new_tab(&self, from: Option<&Tab>) -> Tab {
        let ws = self.model.now().and_then(|w| w.raw.get("cwd")?.as_str().map(str::to_owned));
        let live = from.and_then(|t| terms::folder(&t.id).map(|p| tv_core::util::show(&p)).or(t.str("cwd").map(str::to_owned)));
        Tab::new(ws.or(live).or_else(|| self.set["defaultTerminalPath"].as_str().filter(|s| !s.is_empty()).map(str::to_owned)), None)
    }
    pub fn add_ws(&mut self, folder: Option<&str>, name: Option<String>) { self.add_ws_in(folder, name, None); }
    /// `at`: the folder it is for.
    fn add_ws_in(&mut self, folder: Option<&str>, name: Option<String>, at: Option<String>) {
        let mut w = Ws::new(name.unwrap_or_else(|| self.model.next_name()), folder);
        if let Some(d) = &at { w.raw.insert("cwd".into(), json!(d)); }
        let t = Tab::new(at.or_else(|| self.set["defaultTerminalPath"].as_str().filter(|s| !s.is_empty()).map(str::to_owned)), None);
        (w.active, w.layout) = (t.id.clone(), Some(Node::Group(Group::of(t))));
        if folder.is_none() { self.model.order.push((false, w.id.clone())); }
        self.model.active = w.id.clone();
        self.model.ws.push(w);
        self.changed();
    }
    /// Which sidebar the mouse is over: the threads (true, beside their cards) or the workspaces.
    pub fn aside(&self) -> Option<bool> {
        if self.dialog.is_some() || self.sheet.is_some() || self.menu.is_some() { return None; } let (x, y) = self.mouse; if y < self.z(TITLE) { return None; }
        match self.at(x, y) { Hit::Shelf(crate::shelf::On::Card(_)) => None, Hit::Shelf(_) => Some(true), _ => self.in_side(x).then_some(false) }
    }
    /// Folders let go over a sidebar: a chat in each, or a workspace.
    fn drop_folders(&mut self, l: &[std::path::PathBuf]) -> bool {
        let Some(chat) = self.aside() else { return false }; let l: Vec<String> = l.iter().filter(|p| p.is_dir()).take(8).map(|p| tv_core::util::show(p)).collect(); if l.is_empty() { return false; }
        let into = match self.at(self.mouse.0, self.mouse.1) { Hit::Folder(f) | Hit::FolderAdd(f) | Hit::FolderMore(f) => Some(f), _ => None };
        for d in l {
            if chat { self.chat_in(Some(d)); continue; }
            if let Some(w) = self.model.ws.iter().find(|w| w.raw.get("cwd").and_then(Value::as_str) == Some(&*d)).map(|w| w.id.clone()) { self.go(&w); continue; }
            self.add_ws_in(into.as_deref(), Some(crate::shelf::folder(&d)), Some(d));
        }
        true
    }
    pub fn changed(&mut self) { self.find = None; self.past = None; self.bar = None; self.layout(); self.touch(); self.caret(); }
    pub fn go(&mut self, ws: &str) { if self.model.active != ws { self.model.active = ws.into(); self.changed(); } }
    /// `group`: where, and after a line the shell.
    pub fn add_tab(&mut self, group: Option<&str>) { self.add_tab_as(group, None, None); }
    /// With a name that stays, and what to type into it once its shell is there.
    pub fn add_tab_as(&mut self, group: Option<&str>, name: Option<&str>, run: Option<String>) {
        let (group, shell) = group.map_or((None, None), |g| g.split_once('|').map_or((Some(g), None), |(g, s)| (Some(g).filter(|g| !g.is_empty()), Some(s))));
        let from = self.model.now().and_then(|w| match group { Some(g) => w.groups().into_iter().find(|x| x.id == g), None => w.focused() }.and_then(|g| g.tab().cloned()));
        let mut t = self.new_tab(from.as_ref()); if let Some(s) = shell { t.set("shell", json!(s)); }
        let name = name.or(shell.and_then(|s| s.strip_prefix("ssh:"))); if let Some(n) = name { t.set("label", json!(n)); t.set("pinLabel", json!(true)); } if let Some(r) = run { RUNS.lock().unwrap().insert(t.id.clone(), r); }
        let Some(w) = self.model.now_mut() else { return self.add_ws(None, None) };
        let g = group.map(str::to_owned).or(w.focused().map(|g| g.id.clone()));
        w.active = t.id.clone();
        match w.group_mut(&|x| Some(&x.id) == g.as_ref()) { Some(g) => { g.active = t.id.clone(); g.tabs.push(t); } None => w.layout = Some(Node::Group(Group::of(t))) }
        self.changed();
    }
    pub fn focus(&mut self, tab: &str) {
        if self.focus_inside(tab) { return; } if let Some((h, _)) = self.inner.take() { if let Some(c) = self.chats.get_mut(&h) { c.news = true; } self.all = true; self.caret(); }
        let Some(w) = self.model.now_mut() else { return };
        let floats = w.tab(tab).is_some_and(|t| t.floats());
        let same = w.active == tab && w.holder(tab).is_some_and(|g| floats || g.active == tab);
        if !same { w.active = tab.into(); }
        let moved = !same && !floats && w.holder(tab).is_some_and(|g| { if let Some(l) = g.tabs.iter().find(|t| t.id == tab).and_then(|t| t.lane().map(str::to_owned)) { g.fold(&l, false); } std::mem::replace(&mut g.active, tab.into()) != tab });
        if moved { self.changed(); } else if !same { self.all = true; self.note(); self.touch(); self.caret(); }
        if floats { self.to_front(tab); }
    }
    pub fn split(&mut self, group: &str, row: bool) {
        let min = 2 * self.z(200.0) + self.z(SASH);
        let Some(p) = self.panes.iter().find(|p| p.group == group) else { return };
        if self.model.now().is_some_and(|w| w.max.is_some()) { return self.say("Cannot split while maximized"); }
        if (if row { p.rect.w } else { p.rect.h }) < min { return self.say("Not enough space"); }
        let from = self.model.now().and_then(|w| w.groups().into_iter().find(|g| g.id == group).and_then(|g| g.tab().cloned()));
        let t = self.new_tab(from.as_ref());
        let w = self.model.now_mut().unwrap();
        w.active = t.id.clone();
        w.layout = w.layout.take().map(|l| l.divide(group, Group::of(t), row, false));
        self.changed();
    }
    pub fn full(&mut self, group: &str) {
        let Some(w) = self.model.now_mut() else { return };
        if w.max.take().is_none() && w.groups().len() > 1 { w.max = Some(group.into()); if let Some(a) = w.groups().into_iter().find(|g| g.id == group).map(|g| g.active.clone()) { w.active = a; } }
        self.changed();
    }
    fn busy<'a>(&self, tabs: impl IntoIterator<Item = &'a String>) -> Vec<String> { tabs.into_iter().filter_map(|t| { let r = terms::running(t); (r["running"] == true).then(|| r["name"].as_str().unwrap_or("A program").into()) }).collect() }
    pub fn warn(&mut self, title: impl Into<std::borrow::Cow<'static, str>>, text: String, ok: &'static str, act: Act) { self.dialog = Some(Dialog { title: Some(title.into()), label: text, ok, danger: true, act, ..Default::default() }); self.all = true; }
    pub fn confirm(&mut self, text: String, ok: &'static str, act: Act) { self.dialog = Some(Dialog { label: text, ok, danger: true, act, ..Default::default() }); self.all = true; }
    pub fn tab(&self, id: &str) -> Option<&Tab> { self.model.ws.iter().find_map(|w| w.tab(id)).or_else(|| self.extras.get(id)) }
    /// The last terminal or chat of its workspace, which can't be closed.
    pub fn stays(&self, id: &str) -> bool { self.model.ws.iter().find(|w| w.tab(id).is_some()).is_some_and(|w| matches!(w.rooms()[..], [t] if t.id == id)) }
    /// Those of the tabs that can be closed: each workspace keeps a terminal or a chat, the one in use sooner than another.
    pub fn spare(&self, l: Vec<String>) -> Vec<String> {
        let mut keep = vec![];
        for w in &self.model.ws { let rooms = w.rooms(); if rooms.is_empty() || !rooms.iter().all(|t| l.contains(&t.id)) { continue; }
            let has = |id: &String| rooms.iter().any(|t| t.id == *id); keep.push(Some(&w.active).filter(|a| has(a)).or(self.recent.iter().rev().find(|r| has(r))).unwrap_or(&rooms[0].id).clone()); }
        l.into_iter().filter(|t| !keep.contains(t)).collect()
    }
    /// Whether closing a tab loses something: a page, a chat, a running program, or it is locked.
    fn ask_tab(&mut self, id: String) {
        let Some(t) = self.tab(&id) else { return };
        let label = bold(t.label());
        let act = Act::CloseTab(id.clone());
        if t.is("locked") && !self.unasked("closelocked") { return self.warn_once("closelocked", "Locked terminal", format!("{label} is locked. Closing it will close the tab."), "Close tab", Act::Unlocked(id)); }
        self.ask_tab_open(id, label, act);
    }
    fn ask_tab_open(&mut self, id: String, label: String, act: Act) {
        let Some(t) = self.tab(&id) else { return };
        if t.web() && !self.holds(t) { return self.act(act, true); }
        if !self.is_chat(&id) && !t.plain() { let l = format!("This will close {}.", if t.web() { let u = self.web.page(&id).map_or(t.str("url").unwrap_or(""), |p| &p.url); web::host(u).map_or("the current page".into(), |h| format!("the page on {}", bold(&h))) } else { label }); return self.warn_once("closebrowser", if t.str("type") == Some("browser") { "Close browser tab?" } else { "Close chat?" }, l, "Close tab", act); }
        // A chat stays among the threads: only what its agent, or a program beside it, is doing now would be lost.
        let l = self.procs_in(&id); if l.is_empty() { return self.act(act, true); } let one = l.len() == 1;
        self.warn("Close tab?", if one { format!("{label} is running:") } else { format!("{label} is running {} processes:", l.len()) }, "Close tab", act);
        if let Some(d) = &mut self.dialog { d.procs = l; d.tail = if one { "Closing it will terminate the process." } else { "Closing it will terminate them." }.into(); }
    }
    /// All that runs in a tab, as its closing would end it.
    fn procs_in(&self, id: &str) -> Vec<Proc> {
        let mut l: Vec<Proc> = vec![]; let fg = self.theme.fg;
        let talk = |t: &str| { let p = self.pick_of(t); let n = self.agents.name(&p.harness).to_owned(); let c = self.chats.get(t); let (model, state) = (self.agents.model_name(&p, true), if c.is_some_and(|c| c.starting.is_some()) { "Agent session is starting" } else if c.is_some_and(|c| c.live.as_ref().is_some_and(|l| l.ask.is_some())) { "Waiting for answer" } else { "Working" });
            Proc { name: if state.starts_with("Agent") { format!("Starting {n}") } else { n.clone() }, bin: self.agents.bin(&p.harness).into(), agent: Some(self.agents.ink(&p.harness, fg)), tip: [n.as_str(), state, &model].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · "), ..Proc::default() } };
        let program = |t: &str, low: bool| { let r = terms::running(t); if r["running"] != true { return None; } let n = r["name"].as_str().unwrap_or("").to_owned(); let known = crate::cli::agent_of(&n).map(|h| (self.agents.name(h).to_owned(), self.agents.bin(h).to_owned(), self.agents.ink(h, fg)));
            let name = known.as_ref().map(|k| k.0.clone()).unwrap_or(if n.is_empty() { if low { "Bottom terminal" } else { "A program" }.into() } else { n.clone() }); let pid = r["pid"].as_i64().unwrap_or(0);
            let tip = [r["command"].as_str().unwrap_or(&name).to_owned(), if low { "Bottom terminal".into() } else { String::new() }, if pid > 0 { format!("PID {pid}") } else { String::new() }]; Some(Proc { bin: known.as_ref().map_or(n, |k| k.1.clone()), agent: known.map(|k| k.2), name, tip: tip.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "), pid, ..Proc::default() }) };
        if self.talks(id) {
            if self.chats.get(id).is_some_and(|c| c.runs()) || self.working.contains_key(id) { l.push(talk(id)); }
            for g in self.model.ws.iter().flat_map(|w| w.groups()) { for t in g.tabs.iter().filter(|t| t.id != id && g.host(t) == Some(id) && self.chats.get(&t.id).is_some_and(|c| c.runs())) { l.push(talk(&t.id)); } }
        } else { l.extend(program(id, false)); }
        for p in self.chats.get(id).map_or(&[][..], |c| &c.edge.procs) {
            let c = p["command"].as_str().unwrap_or(""); let name = tv_core::procs::short_command(c); let urls: Vec<&str> = p["urls"].as_array().into_iter().flatten().filter_map(Value::as_str).collect(); let pid = p["pid"].as_i64().unwrap_or(0);
            let port = urls.first().and_then(|u| u.split("://").nth(1)?.split(['/', '?', '#']).next()?.rsplit_once(':').map(|p| p.1.to_owned())).filter(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit())); let mut tip = vec![c.to_owned()]; tip.extend(urls.iter().map(|u| u.to_string())); if pid > 0 { tip.push(format!("PID {pid}")); }
            l.push(Proc { bin: name.clone(), name, meta: port.map_or(String::new(), |p| format!(":{p}")), tip: tip.join(" · "), pid, ..Proc::default() });
        }
        if let Some(b) = self.beside.get(id) { l.extend(b.terms.iter().filter_map(|t| program(t, true))); }
        let mut seen = std::collections::HashSet::new(); l.retain(|p| p.pid == 0 || seen.insert(p.pid)); l
    }
    /// Whether the user has said that this isn't to be asked any more.
    fn unasked(&self, key: &str) -> bool { self.set["dontAsk"][key] == true }
    fn warn_once(&mut self, key: &'static str, title: &'static str, text: String, ok: &'static str, act: Act) { if self.unasked(key) { return self.act(act, true); } self.warn(title, text, ok, act); if let Some(d) = &mut self.dialog { d.again = Some((key, false)); } }
    /// The agent of a tab does something now: the one of its chat, or the program in its terminal.
    pub fn agent_runs(&self, id: &str) -> bool {
        let sides = |id: &str| self.model.ws.iter().flat_map(|w| w.groups()).any(|g| g.tabs.iter().any(|t| t.id != id && g.host(t) == Some(id) && self.chats.get(&t.id).is_some_and(|c| c.runs())));
        if self.talks(id) { self.chats.get(id).is_some_and(|c| c.runs()) || self.working.contains_key(id) || sides(id) } else { self.agent_in(id).is_some() }
    }
    /// A program that runs in a terminal under a chat, which goes with it.
    fn busy_beside(&self, id: &str) -> Option<String> { self.beside.get(id).and_then(|b| self.busy(&b.terms).pop()) }
    fn ask_tabs(&mut self, l: Vec<String>) {
        let busy: Vec<String> = l.iter().filter(|id| if self.is_chat(id) { self.agent_runs(id) || self.busy_beside(id).is_some() || self.tab(id).is_some_and(|t| t.is("locked")) } else { self.tab(id).is_some_and(|t| t.is("locked") || self.holds(t)) || !self.busy([*id]).is_empty() }).filter_map(|id| self.tab(id)).map(|t| bold(t.label())).collect();
        if busy.is_empty() { return self.act(Act::CloseMany(l), true); }
        let procs: Vec<Proc> = l.iter().flat_map(|t| self.procs_in(t)).collect();
        self.warn(format!("Close {} tab{}?", l.len(), if l.len() > 1 { "s" } else { "" }), format!("{} {} still running, locked or showing a page.", busy.join(", "), if busy.len() > 1 { "are" } else { "is" }), "Close tabs", Act::CloseMany(l)); if let Some(d) = &mut self.dialog { d.procs = procs; }
    }
    pub fn ask_quit(&mut self) {
        if self.keeps_terms() {
            let n = self.keepable().len(); let at: Vec<String> = self.model.ws.iter().flat_map(|w| w.tabs()).filter(|t| self.is_chat(&t.id) && self.working.contains_key(&t.id)).map(|t| bold(t.label())).collect(); let mut l = vec![];
            if !at.is_empty() { l.push(format!("{} still at work in {} and will be stopped.", if at.len() == 1 { "An agent is" } else { "Agents are" }, at.join(", "))); } if n > 0 { l.push(format!("{} in the background, and {} here again when you open TerminalVibe.", if n == 1 { "Your terminal goes on".into() } else { format!("Your {n} terminals go on") }, if n == 1 { "is" } else { "are" })); }
            return self.warn("Quit TerminalVibe?", if l.is_empty() { "Nothing is running.".into() } else { l.join(" ") }, "Quit", Act::Quit);
        }
        let l = self.running_text("Quitting will terminate them."); self.warn("Quit TerminalVibe?", l.unwrap_or("All terminals are idle.".into()), "Quit", Act::Quit);
    }
    /// What still runs in the terminals, and what `end` says about it; None when they are idle.
    fn running_text(&self, end: &str) -> Option<String> {
        let l: Vec<String> = self.model.ws.iter().flat_map(|w| w.tabs()).chain(self.extras.values()).filter_map(|t| Some(format!("{} ({})", bold(t.label()), self.busy([&t.id]).pop()?))).collect();
        let s = if l.len() == 1 { ("is", "") } else { ("are", "s") };
        let at: Vec<String> = self.model.ws.iter().flat_map(|w| w.tabs()).chain(self.extras.values()).filter(|t| self.working.contains_key(&t.id)).map(|t| bold(t.label())).collect();
        let mut say = vec![]; if !l.is_empty() { say.push(format!("There {} {} terminal{} with running processes: {}.", s.0, l.len(), s.1, l.join(", "))); } if !at.is_empty() { say.push(format!("{} still at work in {}.", if at.len() == 1 { "An agent is" } else { "Agents are" }, at.join(", "))); }
        if say.is_empty() { return None; } say.push(end.into()); Some(say.join(" "))
    }
    pub fn drop_tab(&mut self, id: &str) {
        // The side chats of a thread go with it.
        let sides: Vec<String> = self.model.ws.iter().flat_map(|w| w.groups()).filter(|g| g.tabs.iter().any(|t| t.id == id)).flat_map(|g| g.tabs.iter().filter(|t| g.host(t) == Some(id)).map(|t| t.id.clone())).collect(); for s in sides { self.drop_tab(&s); }
        if self.is_chat(id) { self.remember_thread(id); } self.end_tab(id.to_owned()); if self.bar.as_deref() == Some(id) { self.bar = None; }
        self.programs_soon(300);
        self.recent.retain(|t| t != id); self.zooms.remove(id); self.picked.retain(|t| t != id); self.front.retain(|t| t != id); self.unnoted.remove(id);
        if self.stays(id) || self.model.ws.iter().any(|w| matches!(w.tabs()[..], [t] if t.id == id)) { self.replace(id); }
        let only = self.model.ws.len() <= 1; let recent = self.recent.clone();
        let Some(w) = self.model.of_tab(id) else { return };
        let back = recent.iter().rev().find(|t| w.tab(t).is_some()).cloned();
        let Some(g) = w.holder(id) else { return };
        let i = g.tabs.iter().position(|t| t.id == id).unwrap();
        let floated = g.tabs.remove(i).floats();
        if g.active == id {
            // The one used before it; else a neighbour, a terminal sooner than a page.
            let docked: Vec<&Tab> = g.tabs.iter().filter(|t| !t.floats() && g.host(t).is_none()).collect(); let i = i.min(docked.len());
            let next = recent.iter().rev().find_map(|r| docked.iter().find(|t| t.id == *r)).or(docked[i..].iter().chain(&docked[..i]).find(|t| !t.web())).or(docked.get(i)).or(docked.last()).map(|t| t.id.clone()).or(g.tabs.first().map(|t| t.id.clone()));
            if let Some(n) = next { g.active = n; }
        }
        let next = if g.tabs.is_empty() { String::new() } else { g.active.clone() };
        if w.active == id { w.active = back.filter(|_| floated).unwrap_or(next); }
        w.layout = w.layout.take().and_then(Node::tidy);
        let groups: Vec<String> = w.groups().iter().map(|g| g.id.clone()).collect();
        if w.max.as_ref().is_some_and(|m| !groups.contains(m)) || groups.len() < 2 { w.max = None; }
        if w.active.is_empty() { w.active = w.focused().map_or(String::new(), |g| g.active.clone()); }
        if w.layout.is_none() && !only { let id = w.id.clone(); self.drop_ws(&id); }
    }
    /// A new terminal next to a tab that goes although its workspace has no other: its shell has ended, or its thread is deleted.
    fn replace(&mut self, id: &str) {
        let old = self.tab(id).and_then(|t| terms::folder(id).map(|p| tv_core::util::show(&p)).or(t.str("cwd").map(str::to_owned))); let usual = self.set["defaultTerminalPath"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
        let Some(w) = self.model.of_tab(id) else { return }; let t = Tab::new(w.raw.get("cwd").and_then(Value::as_str).map(str::to_owned).or(old).or(usual), None); let new = t.id.clone();
        if w.active == id { w.active = new.clone(); } let Some(g) = w.holder(id) else { return };
        let i = g.tabs.iter().position(|t| t.id == id).unwrap(); g.tabs.insert(i + 1, t); if g.active == id { g.active = new; }
    }
    fn drop_ws(&mut self, id: &str) {
        let tabs: Vec<String> = self.model.ws.iter().filter(|w| w.id == id).flat_map(|w| w.tabs().into_iter().map(|t| t.id.clone())).collect();
        for t in &tabs { self.keep_gone(t); }
        let near = { let l = self.model.shown(); let i = l.iter().position(|w| w.id == id).unwrap_or(0); l.get(i + 1).or(if i > 0 { l.get(i - 1) } else { None }).map(|w| w.id.clone()) };
        self.model.ws.retain(|w| w.id != id); self.model.order.retain(|o| o.0 || o.1 != id);
        if self.model.active == id { self.model.active = near.unwrap_or_default(); }
        for t in tabs { self.end_tab(t); }
        if self.model.ws.is_empty() { self.add_ws(None, None); }
    }
    pub fn exited(&mut self, id: &str, code: &str) {
        // An agent's own program, whose pane stays to be read.
        if self.model.of_tab(id).is_some() && self.tab(id).is_some_and(|t| t.is("agentManaged") && t.is("keepOnExit")) { self.ended.insert(id.into()); self.running.remove(id); return term::data(id, format!("\r\n[Agent process exited: {code}]\r\n").into(), crate::news); }
        // The last terminal starts anew, unless its shell ends each time as soon as it starts.
        if !self.is_chat(id) && self.stays(id) { let n = self.reborn.filter(|a| a.0.elapsed() < Duration::from_secs(2)).map_or(0, |a| a.1 + 1); self.reborn = Some((Instant::now(), n)); if n > 3 { self.ended.insert(id.into()); self.running.remove(id); return term::data(id, format!("\r\n[The shell ended: {code}]\r\n").into(), crate::news); } }
        if self.is_chat(id) { term::forget(id); self.running.remove(id); self.to_chat(id); } else if self.extras.contains_key(id) { self.shut_inside(id); } else if self.model.of_tab(id).is_some() { self.keep_gone(id); self.drop_tab(id); self.changed(); } }
    /// A program's title for its window names its tab, unless the user has.
    pub fn titles(&mut self) {
        for w in &mut self.model.ws { let ids: Vec<String> = w.tabs().iter().map(|t| t.id.clone()).collect(); for id in ids {
            let Some(t) = term::get(&id).and_then(|v| v.title.lock().unwrap().take()) else { continue };
            // An agent's title starts with a turning circle while it works.
            if t.starts_with(['◐', '◑', '◒', '◓']) { self.working.entry(id.clone()).or_insert_with(Instant::now); }
            // A shell on Windows calls its window after itself: its folder says more.
            let n = if crate::model::shell_title(&t) { tv_core::terms::folder(&id).map_or(short(t.trim()), |d| short(&d.display().to_string())) } else { short(t.trim()) };
            if n.is_empty() { continue; } #[cfg(windows)] if crate::model::shell_title(&t) { self.homes.insert(id.clone(), n.clone()); }
            if let Some(t) = w.holder(&id).and_then(|g| g.tabs.iter_mut().find(|t| t.id == id)).filter(|t| t.plain() && !t.is("pinLabel") && !t.is("argv") && t.label() != n) { t.set("label", json!(n)); self.all = true; }
        } }
    }
    /// What runs in the terminals, for the sidebar. Looked at after something happened, and each second while something runs.
    pub fn programs(&mut self) {
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst}; static BUSY: AtomicBool = AtomicBool::new(false);
        // The system's list of processes takes its time: what is on the screen doesn't wait for it.
        if BUSY.swap(true, SeqCst) { self.programs_at = Some(Instant::now() + Duration::from_millis(50)); return; } self.programs_at = None;
        let ids: Vec<String> = self.model.ws.iter().flat_map(|w| w.tabs().into_iter().map(|t| t.id.clone())).collect();
        std::thread::spawn(move || {
            let mut l = vec![]; for id in ids { let r = terms::running(&id); /* A program that is gone without a word: so is its progress. */ if r["running"] != true { if let Some(v) = term::get(&id) { v.prog.store(0, SeqCst); } } let n = r["name"].as_str().filter(|n| r["running"] == true && !n.trim().is_empty() && !SHELLS.contains(&n.trim().to_lowercase().as_str())).map(str::to_owned);
                let at = if cfg!(windows) && n.is_none() { terms::folder(&id).map(|d| short(&d.display().to_string())) } else { None }; if n.is_some() || at.is_some() { l.push((id, n, at)); } }
            BUSY.store(false, SeqCst); crate::tell(crate::Ev::Programs(l));
        });
    }
    /// What runs in the terminals, and where those are in which nothing does.
    pub fn programs_came(&mut self, l: Vec<(String, Option<String>, Option<String>)>) {
        let now: HashMap<String, String> = l.iter().filter(|x| self.model.of_tab(&x.0).is_some()).filter_map(|x| Some((x.0.clone(), x.1.clone()?))).collect();
        if !now.is_empty() { self.programs_soon(1000); }
        for (t, n) in &now { if let Some(a) = crate::cli::agent_of(n) { self.last_agent.insert(t.clone(), a); } }
        #[cfg(windows)] self.follow(l.into_iter().filter_map(|x| Some((x.0, x.2?))).collect());
        self.progress_look(); if now != self.running { self.running = now; self.all = true; } if !self.cli.is_empty() { self.cli_watch(); }
        let l = self.running.iter().filter(|(t, n)| crate::cli::agent_of(n).is_some() && !crate::tty::has(t)).map(|x| x.0.clone()).collect(); self.ask_look(l);
    }
    /// Some consoles of Windows keep to themselves that the shell is at its prompt: then the folder is looked at, as long as the tab is named after it.
    #[cfg(windows)] fn follow(&mut self, at: Vec<(String, String)>) {
        if *crate::FRAMES { crate::note(format!("[follow] {at:?} {:?}", self.homes)); }
        for (id, n) in at { if n.is_empty() { continue; } let Some(t) = self.model.of_tab(&id).and_then(|w| w.holder(&id)).and_then(|g| g.tabs.iter_mut().find(|t| t.id == id)).filter(|t| t.plain() && !t.is("pinLabel") && !t.is("argv")) else { continue };
            if t.label() != n { if t.label() != "Terminal" && self.homes.get(&id).map(String::as_str) != Some(t.label()) { continue; } t.set("label", json!(n)); self.all = true; } self.homes.insert(id, n);
        }
    }
    pub fn programs_soon(&mut self, ms: u64) { let t = Instant::now() + Duration::from_millis(ms); if self.programs_at.is_none_or(|p| p > t) { self.programs_at = Some(t); } }
    pub fn prompt(&mut self, label: &str, text: &str, act: Act) { self.ask_line(Dialog { need: matches!(act, Act::SaveTheme | Act::SnippetName | Act::Snippet(_)), ..Dialog::line(label, text, act) }); }

    /// Do what a menu, button, key or answered dialog says. `sure`: nothing more to ask.
    pub fn act(&mut self, a: Act, sure: bool) {
        self.menu = None; self.all = true;
        match a {
            Act::Go(t) => self.go_to(&t),
            Act::NewTab(g) => self.add_tab(Some(&g).filter(|g| !g.is_empty()).map(|x| x.as_str())),
            Act::NewIn(w) => { self.go(&w); self.add_tab(None); }
            Act::NewWs(f) => self.add_ws(f.as_deref(), None),
            Act::Nothing | Act::Agents(_) => {}
            Act::Chat(t, what) => self.chat_act(&t, &what), Act::NewChat(g) => { let (g, h) = g.split_once('|').unwrap_or((&g, "")); let id = self.new_chat(Some(g).filter(|g| !g.is_empty())); if !h.is_empty() { let mut p = self.pick_of(&id); if p.harness != h { p.harness = h.into(); p.model = "default".into(); p.effort = "default".into(); p.access = String::new(); self.set_pick(&id, p); } } }
            Act::AskWs => { let n = self.model.next_name(); self.ask_line(Dialog { color: Some(String::new()), icon: Some((Kind::Glyph, json!(""))), ..Dialog::line("New workspace", &n, Act::MakeWs) }); }
            Act::AddFolder => self.ask_line(Dialog { color: Some(String::new()), ..Dialog::line("New folder", "", Act::RenameFolder(String::new())) }),
            Act::FolderFor(w) => self.ask_line(Dialog { color: Some(String::new()), ..Dialog::line("New folder", "", Act::FolderFor(w)) }),
            Act::Rename(id) => if let Some((l, c)) = self.tab(&id).map(|t| (t.label().to_owned(), t.str("color").unwrap_or("").to_owned())) { self.ask_line(Dialog { color: Some(c), ..Dialog::line("Edit tab", &l, Act::Rename(id)) }); },
            Act::RenameWs(id) => if let Some(w) = self.model.ws.iter().find(|w| w.id == id) { let d = Dialog { color: Some(w.raw.get("color").and_then(|c| c.as_str()).unwrap_or("").into()), icon: Some((Kind::Glyph, w.raw.get("icon").cloned().unwrap_or(json!("")))), ..Dialog::line("Edit workspace", w.label(), Act::RenameWs(id)) }; self.ask_line(d); },
            Act::RenameFolder(id) => if let Some(f) = self.model.folder(&id) { let d = Dialog { color: Some(f["color"].as_str().unwrap_or("").into()), ..Dialog::line("Edit folder", f["label"].as_str().unwrap_or("Folder"), Act::RenameFolder(id)) }; self.ask_line(d); },
            Act::Pin(folder, id) => self.pin(folder, &id),
            Act::Into(w, Some(f)) => { if self.model.put(false, &w, true, &f, 0) { self.touch(); } }
            Act::Into(w, None) => if let Some(o) = self.model.order.last().cloned() { if self.model.put(false, &w, o.0, &o.1, 1) { self.touch(); } },
            Act::Lock(t) => self.lock(&t), Act::More(t, w) => self.more(&t, w), Act::Work(v) => self.work_back(&v),
            Act::Join(t, to) => self.join(&t, to), Act::Part(t) => self.part(&t), Act::Float(t) => self.float(&t), Act::DockTab(t) => self.dock_tab(&t),
            Act::Lane(b, id, what) => self.lane(&b, &id, what, sure), Act::LaneName(..) => {}
            Act::Profile(id) if config::read_meta()["active"] == id.as_str() => {}
            Act::Profile(id) if !sure => {
                match self.running_text("Switching profiles will terminate them.") { None => self.act(Act::Profile(id), true), Some(l) => self.warn("Switch profile?", l, "Switch", Act::Profile(id)) }
            }
            Act::Profile(id) => self.other_profile(Some(&id)),
            Act::Path(_) | Act::MakeWs => {}
            Act::Choose(f) => crate::files::choose(f), Act::Unback(f) => self.unback(&f),
            Act::Away(t, w) => self.away(&t, &w),
            Act::Shelf(w, id) => self.shelf_act(&w, &id, sure),
            Act::Beside(h, what) => self.beside_does(&h, &what, None), Act::Unsent => self.unsent(sure),
            Act::CloseTab(id) if self.extras.contains_key(&id) => { self.shut_inside(&id); }
            Act::CloseTab(id) if self.stays(&id) => self.say(KEEPS),
            Act::CloseTab(id) if !sure => self.ask_tab(id), Act::Unlocked(id) => if let Some(l) = self.tab(&id).map(|t| bold(t.label())) { self.ask_tab_open(id.clone(), l, Act::CloseTab(id)); },
            Act::CloseTab(id) => { self.keep_gone(&id); self.drop_tab(&id); self.changed(); }
            Act::CloseMany(l) if !sure => { let l = self.spare(l); if l.is_empty() { self.say(KEEPS); } else { self.ask_tabs(l); } }
            Act::CloseMany(l) => { for t in self.spare(l) { self.keep_gone(&t); self.drop_tab(&t); } self.changed(); }
            Act::CloseWs(_) if self.model.ws.len() <= 1 => self.say("Cannot remove the last workspace"),
            Act::CloseWs(id) if !sure => { let Some(w) = self.model.ws.iter().find(|w| w.id == id) else { return }; let n = w.tabs().len(); let l = format!("Close \u{201c}{}\u{201d}{}?", w.label(), match n { 0 => String::new(), 1 => " and its 1 terminal".into(), n => format!(" and its {n} terminals") }).replace(['\u{201c}', '\u{201d}'], "\""); self.confirm(l, "Close workspace", Act::CloseWs(id)); }
            Act::CloseWs(id) => { self.drop_ws(&id); self.changed(); }
            Act::DropFolder(id) if !sure => {
                let n = self.model.ws.iter().filter(|w| w.folder() == Some(&id)).count();
                let l = self.model.folder(&id).and_then(|f| f["label"].as_str()).unwrap_or("Folder").to_owned();
                self.confirm(format!("Remove folder \"{l}\"?{}", match n { 0 => String::new(), 1 => " Its 1 workspace will move to the top level.".into(), n => format!(" Its {n} workspaces will move to the top level.") }), "Remove", Act::DropFolder(id));
            }
            Act::DropFolder(id) => {
                let i = self.model.order.iter().position(|o| o.0 && o.1 == id).unwrap_or(self.model.order.len());
                let mut inside = vec![];
                for w in self.model.ws.iter_mut().filter(|w| w.folder() == Some(&id)) { w.raw.remove("folderId"); inside.push((false, w.id.clone())); }
                self.model.order.retain(|o| !o.0 || o.1 != id); let i = i.min(self.model.order.len()); self.model.order.splice(i..i, inside);
                self.model.folders.retain(|f| f["id"] != id.as_str()); self.touch();
            }
            Act::SplitRight(g) => self.split(&g, true), Act::SplitDown(g) => self.split(&g, false), Act::Full(g) => self.full(&g),
            Act::Copy(t) => self.copy(&t, false), Act::Paste(t) => paste(t, false),
            Act::All(t) => if let Some(v) = term::get(&t) { v.screen.lock().select_all(); },
            Act::Clear(t) => if let Some(v) = term::get(&t) { let mut s = v.screen.lock(); s.term.selection = None; s.term.grid_mut().clear_history(); drop(s); self.send(&t, b"\x0c"); },
            Act::Find(t) if self.talks(&t) => self.chat_find(&t),
            Act::Find(t) => self.find = Some(Find { tab: t, field: Field::default(), found: true }),
            Act::NewWeb(g, u) => self.new_web(Some(&g).filter(|g| !g.is_empty()).map(|x| x.as_str()), &u, None),
            Act::Web(t, what) => { self.web_at = t.clone(); self.web_clip(&t, what); }
            Act::CopyImage(t, src) => self.web.say(&t, "image", json!({ "src": src })),
            Act::Allowed => self.allowed(true), Act::PageSaid => {}
            Act::PagePick(t, i) => self.web.say(&t, "picked", json!({ "i": i })),
            Act::Word(t, w) => self.web.say(&t, "word", json!({ "text": w })),
            Act::CopyText(t) => set_clip(t, false), Act::Outside(u) => open_link(&u),
            Act::Inspect(t, x, y) => { let d = self.dock; self.dock_tools(&t, d, Some((x, y))); } Act::Dock(t, d) => self.dock_tools(&t, d, None), Act::Untool(t) => self.untool(&t),
            Act::History(t) => self.history(&t),
            Act::Forget if !sure => self.warn("Clear browsing history?", "All saved browser history will be removed.".into(), "Clear history", Act::Forget),
            Act::DropTheme(n) => { if !n.contains(['/', '\\']) { let _ = std::fs::remove_file(tv_core::util::config_dir().join("themes").join(format!("{n}.json"))); } let now = self.set["theme"] == n.as_str(); self.choose("theme", if now { json!("graphite") } else { self.set["theme"].clone() }); if let Some(s) = &mut self.sheet { s.anew(); } }
            Act::Tint(k) if sure => { let c = self.said.color.clone().unwrap_or_default(); self.set_tint(k, &c); }
            Act::Tint(k) => { let label = match k { "bg" => "Background", "fg" => "Text", _ => "Accent" }; let color = Some(self.tint(k).unwrap_or_default()); self.dialog = Some(Dialog { label: format!("{label} color"), ok: "Apply", ready: true, color, act: Act::Tint(k), ..Default::default() }); self.all = true; }
            Act::SaveTheme | Act::SnippetName | Act::Snippet(_) | Act::NewProject(_) => {}
            Act::Forget => { web::save_history(vec![]); if let Some(d) = &mut self.past { d.all = vec![]; } self.search_past(); }, 
            Act::Set(k, "?") => self.open_sheet(Box::new(crate::settings::Settings::new(self, Some("appearance")).to(k))),
            Act::Set(k, v) => { let v = if v.is_empty() { json!(crate::settings::value(self, k) != true) } else { json!(v) }; crate::settings::put(self, k, v); }
            Act::Complete => self.complete(), Act::Key(k) => { self.shortcut(k); } Act::Sheet(s) => { self.sheet(|x, a| x.did(a, &s)); }
            Act::Quit if !sure => { self.end_all = false; self.ask_quit() }
            Act::Quit => { #[cfg(not(test))] crate::over_soon(); self.save_now(); if let Some(w) = &self.window { w.set_visible(false); } self.quit = true; }
        }
    }
    pub fn answer(&mut self) {
        let Some(mut d) = self.dialog.take() else { return };
        self.all = true;
        self.said = d.said(); let said = self.said.clone();
        if matches!(d.act, Act::PageSaid) { let text = d.field.take().map_or(String::new(), |f| f.text); return self.page_answer(true, &text, matches!(d.again, Some((_, true)))); }
        self.dialog = d.under.take().map(|d| *d);
        if let Some((key, true)) = d.again { let mut v = self.set["dontAsk"].clone(); if !v.is_object() { v = json!({}); } v[key] = json!(true); self.choose("dontAsk", v); }
        if d.field.is_none() || matches!(d.act, Act::Sheet(_)) { return self.act(d.act, true); }
        let (t, colour) = (said.text, said.color.filter(|c| !c.is_empty()));
        let put = |m: &mut serde_json::Map<String, Value>, k: &str, v: Option<Value>| { match v { Some(v) => { m.insert(k.into(), v); } None => { m.remove(k); } } };
        let icon = said.icon.filter(|i| !(i.is_null() || i.as_str() == Some(""))).map(|i| match (&d.act, i.as_str()) { (Act::MakeWs | Act::RenameWs(_), Some(u)) => self.keep_picture(u), _ => i.clone() });
        match d.act {
            Act::Path(f) => if !t.is_empty() { return self.filed(f, std::path::Path::new(&t)); },
            Act::Rename(id) => if let Some(x) = self.model.of_tab(&id).and_then(|w| w.holder(&id)).and_then(|g| g.tabs.iter_mut().find(|t| t.id == id)) { if !t.is_empty() && t != x.label() { x.set("label", json!(t)); x.set("pinLabel", json!(true)); } put(&mut x.raw, "color", colour.map(Value::from)); },
            Act::MakeWs => { self.add_ws(None, Some(t).filter(|t| !t.is_empty())); if let Some(w) = self.model.now_mut() { put(&mut w.raw, "color", colour.map(Value::from)); put(&mut w.raw, "icon", icon); } }
            Act::RenameWs(id) => if let Some(w) = self.model.ws.iter_mut().find(|w| w.id == id) { if !t.is_empty() { w.raw.insert("label".into(), json!(t)); } put(&mut w.raw, "color", colour.map(Value::from)); put(&mut w.raw, "icon", icon); },
            Act::RenameFolder(id) if !id.is_empty() => if let Some(f) = self.model.folders.iter_mut().find(|f| f["id"] == id.as_str()).and_then(|f| f.as_object_mut()) { if !t.is_empty() { f.insert("label".into(), json!(t)); } put(f, "color", colour.map(Value::from)); },
            Act::RenameFolder(w) | Act::FolderFor(w) => {
                let id = uuid(); let mut f = json!({ "id": id, "label": if t.is_empty() { format!("Folder {}", self.model.folders.len() + 1) } else { t } });
                if let Some(c) = colour { f["color"] = json!(c); }
                self.model.folders.push(f); self.model.order.push((true, id.clone()));
                if !w.is_empty() { self.model.put(false, &w, true, &id, 0); }
            }
            Act::Beside(h, what) => return self.beside_does(&h, &what, Some(&t)),
            Act::LaneName(b, id) => self.lane_named(&b, &id, &t, colour),
            Act::Shelf(w, id) if w == "goal" => self.goal_set(&id, &t, vec![]), Act::Shelf(w, id) if w == "treesetup" => self.setup_set(&id, &t),
            Act::Shelf(w, id) if w == "snooze-for" => self.snoozed_for(&id, &t), Act::Shelf(_, id) => self.shelf_renamed(&id, &t), Act::NewProject(d) => if !t.is_empty() { std::thread::spawn(move || { let r = crate::chat::api("project:create", &[json!(d), json!(t)]).unwrap_or_default(); crate::tell(Ev::Chat(String::new(), "project", r)); }); },
            Act::SaveTheme => return if !t.is_empty() { self.save_theme(&t) },
            Act::SnippetName => return if !t.is_empty() { self.prompt("Command to insert", "", Act::Snippet(t)) },
            Act::Snippet(n) => { if !t.is_empty() { crate::palette::add_snippet(&n, &t); self.palette(crate::palette::Mode::Snippets); } return; }
            _ => {}
        }
        self.touch();
    }
    /// A tab goes to another workspace, which stays where it is; an emptied one closes.
    fn away(&mut self, tab: &str, ws: &str) {
        if self.stays(tab) && self.model.of_tab(tab).is_some_and(|w| w.id != ws && w.tabs().iter().any(|t| t.web())) { return self.say(KEEPS); }
        let Some(from) = self.model.of_tab(tab) else { return };
        if from.id == ws { return; }
        let sides: Vec<String> = from.groups().into_iter().filter(|g| g.tabs.iter().any(|t| t.id == tab)).flat_map(|g| g.tabs.iter().filter(|t| g.host(t) == Some(tab)).map(|t| t.id.clone())).collect(); for s in sides { self.away(&s, ws); }
        let Some(from) = self.model.of_tab(tab) else { return };
        let from_id = from.id.clone();
        let Some(g) = from.holder(tab) else { return };
        let i = g.tabs.iter().position(|t| t.id == tab).unwrap(); let mut t = g.tabs.remove(i); t.raw.remove("tabGroupId");
        if g.active == tab { g.active = g.tabs.get(i).or(g.tabs.last()).map_or(String::new(), |t| t.id.clone()); }
        let next = g.active.clone(); if from.active == tab { from.active = next; }
        from.layout = from.layout.take().and_then(Node::tidy); from.max = None;
        if from.active.is_empty() { from.active = from.focused().map_or(String::new(), |g| g.active.clone()); }
        let empty = from.layout.is_none();
        if let Some(w) = self.model.ws.iter_mut().find(|w| w.id == ws) {
            let at = w.focused().map(|g| g.id.clone());
            w.active = t.id.clone();
            match at.and_then(|id| w.group_mut(&|g| g.id == id)) { Some(g) => { g.active = t.id.clone(); g.tabs.push(t); } None => w.layout = Some(Node::Group(Group::of(t))) }
        }
        if empty { self.drop_ws(&from_id); }
        self.changed();
    }
    pub fn palette(&mut self, m: crate::palette::Mode) { let p = crate::palette::Palette::new(self, m); self.open_sheet(Box::new(p)); }
    fn complete(&mut self) {
        self.save_now();
        let near = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join(concat!("terminalvibe-desktop", env!("TV_EXE"))))).filter(|p| p.is_file()).or_else(|| tv_core::util::which("terminalvibe-desktop", &tv_core::util::env()));
        match near.map(|p| std::process::Command::new(p).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn()) {
            Some(Ok(mut c)) => { std::thread::spawn(move || c.wait()); self.say("Opening the complete app…"); }
            _ => self.say("This is in the complete app, which isn't next to this one"),
        }
    }
    fn copy(&mut self, t: &str, primary: bool) { if let Some(s) = term::get(t).and_then(|v| v.screen.lock().copy_clean()) { set_clip(s, primary); } }
    pub fn key_label(&self, k: &str) -> String { keys::label(&self.bound(k)) }
    /// What a tooltip says, with the shortcut that does the same, when there is one.
    pub fn with_key(&self, t: &str, k: &str) -> String { let l = self.key_label(k); if l.is_empty() { t.to_owned() } else { format!("{t} ({l})") } }
    /// Which agents there are, once.
    pub fn know_agents(&mut self) { if !self.agents.asked { self.look_agents(); } }
    /// Looks for them again: one may have been installed or removed since.
    pub fn look_agents(&mut self) {
        if self.agents.looks.is_some_and(|t| t.elapsed() < Duration::from_secs(3)) { return; } self.agents.looks = Some(Instant::now()); self.agents.asked = true;
        let bins: Vec<&str> = crate::models::AGENTS.iter().map(|a| a.2).collect(); let bins = json!(bins); std::thread::spawn(move || crate::tell(Ev::Chat(String::new(), "agents", crate::chat::api("threads:agents", &[bins]).unwrap_or_default())));
    }
    /// The agents a new chat can have: those that are installed.
    fn agent_items(&self, g: &str) -> Vec<Item> {
        let say = |ic, t: &'static str| vec![Item { off: true, ..Item::new(icon(ic), t, Act::Nothing) }]; if self.agents.found.is_none() { return say("magnifying-glass", "Looking for agents…"); }
        let l = self.agents.offered(); if l.is_empty() { return say("info", "No agent CLI found on PATH"); }
        l.into_iter().map(|h| Item { logo: Some((self.agents.bin(&h).to_owned(), self.agents.ink(&h, self.theme.fg))), ..Item::new(0, self.agents.name(&h).to_owned(), Act::NewChat(format!("{g}|{h}"))) }).collect()
    }
    /// They are known now, or others than before: a menu that shows them does so too.
    pub fn agents_known(&mut self) {
        let Some(at) = self.menu.as_ref().and_then(|m| m.items.iter().position(|i| matches!(i.act, Act::Agents(_)))) else { return }; let Act::Agents(g) = &self.menu.as_ref().unwrap().items[at].act else { return }; let l = self.agent_items(&g.clone());
        self.menu.as_mut().unwrap().other(at, l); self.all = true;
    }
    pub fn open_menu(&mut self, hit: &Hit) { if let Hit::Term(t) = hit { if self.extras.contains_key(t) { return self.low_menu(&t.clone()); } } if matches!(hit, Hit::Bar(_) | Hit::Plus(_)) { self.look_agents(); }
        let i = |icon, label: &'static str, keys: String, act| Item { icon, label: label.into(), keys, act, ..Default::default() };
        let bad = |icon, label: &'static str, keys: String, act| Item { icon, label: label.into(), keys, act, danger: true, sep: true, ..Default::default() };
        let sep = |x: Item| Item { sep: true, ..x };
        let k = |s: &str| self.key_label(s);
        let items = match hit {
            Hit::Ws(id) => {
                let Some(w) = self.model.ws.iter().find(|w| w.id == *id) else { return };
                let (pinned, home) = (w.raw.get("pinned").is_some_and(|p| p == true), w.folder());
                let mut l = vec![i(PLUS, "New terminal", k("newTerminal"), Act::NewIn(id.clone())), sep(i(icon(if pinned { "push-pin-slash" } else { "push-pin" }), if pinned { "Unpin from top" } else { "Pin to top" }, String::new(), Act::Pin(false, id.clone()))), i(PENCIL, "Edit workspace", String::new(), Act::RenameWs(id.clone()))];
                if !self.model.folders.is_empty() {
                    let mut sub = vec![];
                    if home.is_some() { sub.push(i(icon("folder-minus"), "Remove from folder", String::new(), Act::Into(id.clone(), None))); }
                    for (n, f) in self.model.folders.iter().enumerate() { let (fid, name) = (f["id"].as_str().unwrap_or(""), f["label"].as_str().unwrap_or("Folder")); let on = home == Some(fid); sub.push(Item { on, sep: n == 0 && home.is_some(), ..Item::new(icon(if on { "folder-open" } else { "folder" }), name.to_owned(), Act::Into(id.clone(), Some(fid.into()))) }); }
                    sub.push(sep(i(icon("folder-simple-plus"), "New folder…", String::new(), Act::FolderFor(id.clone()))));
                    l.push(Item { sub, ..sep(i(icon("folder-simple"), "Move to folder", String::new(), Act::Nothing)) });
                }
                l.push(bad(CLOSE, "Close workspace", String::new(), Act::CloseWs(id.clone()))); l
            }
            Hit::Folder(id) | Hit::FolderAdd(id) | Hit::FolderMore(id) => { let pinned = self.model.folder(id).is_some_and(|f| f["pinned"] == true); vec![i(PLUS, "New workspace here", String::new(), Act::NewWs(Some(id.clone()))), sep(i(icon(if pinned { "push-pin-slash" } else { "push-pin" }), if pinned { "Unpin from top" } else { "Pin to top" }, String::new(), Act::Pin(true, id.clone()))), i(PENCIL, "Edit folder", String::new(), Act::RenameFolder(id.clone())), bad(CLOSE, "Delete folder", String::new(), Act::DropFolder(id.clone()))] }
            Hit::Lane(b, l) => self.lane_menu(b, l),
            Hit::Bar(g) | Hit::Plus(g) => vec![i(PLUS, "New terminal", k("newTerminal"), Act::NewTab(g.clone())), i(GLOBE, "New browser tab", k("browserTab"), Act::NewWeb(g.clone(), String::new())), Item { sub: self.agent_items(g), ..Item::new(icon("chats-circle"), "Chat", Act::Agents(g.clone())) }].into_iter().chain(self.shell_items(|s| Act::NewTab(format!("{g}|{s}")))).collect(),
            Hit::More(g) => vec![i(GLOBE, "New browser tab", k("browserTab"), Act::NewWeb(g.clone(), String::new())), i(icon("chats-circle"), "New chat", k("newChat"), Act::NewChat(g.clone())), i(SPLIT_H, "Split horizontal", k("splitH"), Act::SplitRight(g.clone())), i(SPLIT_V, "Split vertical", k("splitV"), Act::SplitDown(g.clone())), i(FULL, "Maximize", k("maximizeTab"), Act::Full(g.clone()))],
            Hit::Tab(t) | Hit::TabClose(t) | Hit::Sound(t) | Hit::Term(t) | Hit::Grip(t, _) | Hit::Float(t) | Hit::Dock(t) => {
                let Some(g) = self.model.now().and_then(|w| w.groups().into_iter().find(|g| g.tabs.iter().any(|x| x.id == *t))) else { return };
                let ids: Vec<String> = g.tabs.iter().map(|t| t.id.clone()).collect();
                let at = ids.iter().position(|x| x == t).unwrap();
                let body = matches!(hit, Hit::Term(_)); let tab = &g.tabs[at];
                let max = self.model.now().is_some_and(|w| w.max.is_some());
                let mut l = vec![i(if max { SMALL } else { FULL }, if max { "Restore tab" } else { "Maximize tab" }, String::new(), Act::Full(g.id.clone()))];
                if !body { l.push(i(PLUS, "New terminal", k("newTerminal"), Act::NewTab(g.id.clone()))); l.push(i(PENCIL, "Edit tab", String::new(), Act::Rename(t.clone()))); l.extend(self.join_menu(g, tab)); }
                if !tab.web() { let on = tab.is("locked"); l.push(i(icon(if on { "lock-simple-open" } else { "lock-simple" }), if on { "Unlock terminal" } else { "Lock terminal" }, String::new(), Act::Lock(t.clone()))); }
                if tab.floats() { l.push(i(icon("arrow-square-in"), "Dock", String::new(), Act::DockTab(t.clone()))); } else if self.can_float(t) { l.push(i(icon("picture-in-picture"), "Float", String::new(), Act::Float(t.clone()))); }
                match self.set["backgroundMode"].as_str() {
                    Some("per-tab") => l.push(if tab.is("bgImage") { i(icon("image"), "Clear tab background", String::new(), Act::Unback(File::TabBack(t.clone()))) } else { i(icon("image"), "Set tab background", String::new(), Act::Choose(File::TabBack(t.clone()))) }),
                    Some("per-workspace") => if let Some(w) = self.model.now() { l.push(if w.raw.get("bgImage").and_then(Value::as_str).is_some_and(|b| !b.is_empty()) { i(icon("image"), "Clear workspace background", String::new(), Act::Unback(File::WsBack(w.id.clone()))) } else { i(icon("image"), "Set workspace background", String::new(), Act::Choose(File::WsBack(w.id.clone()))) }); },
                    _ => {}
                }
                if body && term::get(t).is_some() {
                    l.push(i(COPY, "Copy", k("copy"), Act::Copy(t.clone()))); l.push(i(PASTE, "Paste", k("paste"), Act::Paste(t.clone())));
                    { l.push(i(TERMINAL, "Select all", String::new(), Act::All(t.clone()))); l.push(i(SEARCH, "Search", k("search"), Act::Find(t.clone()))); l.push(i(TRASH, "Clear", String::new(), Act::Clear(t.clone()))); }
                }
                if term::get(t).is_some() && tab.plain() { let mut x = self.alert_items(t); x[0].sep = true; l.extend(x); }
                let first = l.len();
                if ids.len() > 1 && !body {
                    let rest: Vec<String> = ids.iter().filter(|x| *x != t).cloned().collect(); if !self.spare(rest.clone()).is_empty() { l.push(i(0xe175, "Close other tabs", String::new(), Act::CloseMany(rest))); }
                    if !self.spare(ids[at + 1..].to_vec()).is_empty() { l.push(i(0xe459, "Close tabs to the right", String::new(), Act::CloseMany(ids[at + 1..].to_vec()))); }
                    l.push(i(0xe084, "Close all tabs", String::new(), Act::CloseMany(ids)));
                }
                if !body && !self.stays(t) { l.push(Item { sep: false, ..bad(CLOSE, "Close terminal", k("closeTerminal"), Act::CloseTab(t.clone())) }); } if let Some(x) = l.get_mut(first) { x.sep = true; }
                l
            }
            _ => return,
        };
        self.open_items(Menu::new(self.mouse, items));
    }

    // ── Mouse ──
    pub fn cell(&self, tab: &str) -> Option<(i32, i32, bool)> {
        let p = self.pane(tab)?;
        let (x, y) = self.grid_origin(p.area);
        let (dx, dy) = (self.mouse.0 - x, self.mouse.1 - y);
        let ty = self.ty_of(tab); Some((dy.div_euclid(ty.h), dx.div_euclid(ty.w), dx.rem_euclid(ty.w) > ty.w / 2))
    }
    /// Tell a program that wants the mouse. `b`: 0 left, 1 middle, 2 right, 3 none, 64/65 wheel.
    fn report(&self, tab: &str, b: u8, moved: bool, up: bool) -> bool {
        let Some(v) = term::get(tab) else { return false };
        let (m, s) = { let s = v.screen.lock(); (s.mode(), s.size) };
        if !m.intersects(TermMode::MOUSE_MODE) || self.mods.shift_key() { return false; }
        if moved && !(m.contains(TermMode::MOUSE_MOTION) || m.contains(TermMode::MOUSE_DRAG) && b != 3) { return true; }
        let Some((r, c, _)) = self.cell(tab) else { return true };
        let (r, c) = (r.clamp(0, s.rows as i32 - 1) + 1, c.clamp(0, s.cols as i32 - 1) + 1);
        let k = b + if moved { 32 } else { 0 } + if self.mods.alt_key() { 8 } else { 0 } + if self.mods.control_key() { 16 } else { 0 };
        if m.contains(TermMode::SGR_MOUSE) { self.send(tab, format!("\x1b[<{k};{c};{r}{}", if up { 'm' } else { 'M' }).as_bytes()); }
        else if r < 224 && c < 224 { self.send(tab, &[27, b'[', b'M', if up { k & !3 | 3 } else { k } + 32, c as u8 + 32, r as u8 + 32]); }
        true
    }
    pub fn moved(&mut self, p: PhysicalPosition<f64>) {
        let old = std::mem::replace(&mut self.mouse, (p.x as i32, p.y as i32));
        if old == self.mouse { return; }
        self.max_moves(old); self.peeks(); if self.drag.is_some() { self.flows(); }
        // Whatever changes sizes does so once for each frame, however often the mouse tells of itself.
        if matches!(self.drag, Some(Drag::Edge | Drag::Shelf(_) | Drag::Sash(_) | Drag::Beside(..) | Drag::Tools(_) | Drag::Grip(..))) { self.tugs = true; return; }
        self.pulled();
    }
    /// Sizes follow the mouse, or the window's edge: all of them here, right before a frame is painted.
    pub fn reshape(&mut self) { let (p, g) = (std::mem::take(&mut self.tugs), std::mem::take(&mut self.grown)); if p || g { self.held(); self.flows(); } if g { self.layout(); } if p { self.pulled(); } }
    fn pulled(&mut self) {
        match self.drag.take() {
            Some(Drag::Rail(at, grab)) => { self.rail_to(at, grab); self.drag = Some(Drag::Rail(at, grab)); } Some(Drag::Field) => { self.hand_on(false); self.drag = Some(Drag::Field); }
            Some(Drag::Cap(h)) => { let on = self.at(self.mouse.0, self.mouse.1); if on != self.hover { self.hover = on; self.all = true; } self.drag = Some(Drag::Cap(h)); }
            Some(Drag::Sash(i)) => { self.pull(i); self.drag = Some(Drag::Sash(i)); }
            // Not before the mouse moves: a quick tap would be over before the window manager takes it up, and leave the window hanging at the mouse.
            Some(Drag::Window(at)) => if (self.mouse.0 - at.0).abs().max((self.mouse.1 - at.1).abs()) < self.z(3.0) { self.drag = Some(Drag::Window(at)); } else if let Some(w) = &self.window { let _ = w.drag_window(); }
            Some(Drag::Edge) => { self.side_w = (if self.shelf_swap() { self.size.0 - self.mouse.0 } else { self.mouse.0 } as f32 / self.scale).clamp(160.0, 480.0); self.layout(); self.touch(); self.drag = Some(Drag::Edge); }
            Some(Drag::Select(t)) => { if let (Some((r, c, side)), Some(v)) = (self.cell(&t), term::get(&t)) {
                let mut s = v.screen.lock();
                if r < 0 { s.scroll(1); } else if r >= s.size.rows as i32 { s.scroll(-1); }
                let side = side && c >= 0 || c >= s.size.cols as i32;
                let p = s.point(r, c); s.extend(p, side); self.tick = true; v.news.store(true, SeqCst); }
                self.drag = Some(Drag::Select(t)); }
            Some(Drag::Talk(t, m)) => { let m = self.talk_drag(&t) || m; self.drag = Some(Drag::Talk(t, m)); }
            Some(Drag::Chat(t, w)) => { self.chat_drag(&t, w); self.drag = Some(Drag::Chat(t, w)); }
            Some(Drag::Beside(h, w, i)) => { let i = self.beside_drag(&h, w, i); self.drag = Some(Drag::Beside(h, w, i)); }
            Some(Drag::Thumb(t, grab)) => { self.thumb_to(&t, grab); self.drag = Some(Drag::Thumb(t, grab)); }
            Some(Drag::Page(t, b)) => { self.to_page(&t, "move", json!({})); self.drag = Some(Drag::Page(t, b)); }
            Some(Drag::Tools(t)) => { if let (Some(p), Some(d)) = (self.pane(&t).map(|p| p.area), self.docks.get(&t).map(|d| d.0)) { let top = self.z(BAR); let part = match d { "bottom" => (p.y + p.h - self.mouse.1) as f32 / (p.h - top).max(1) as f32, "left" => (self.mouse.0 - p.x) as f32 / p.w.max(1) as f32, _ => (p.x + p.w - self.mouse.0) as f32 / p.w.max(1) as f32 }; self.docks.get_mut(&t).unwrap().1 = part.clamp(0.05, 0.95); self.layout(); } self.drag = Some(Drag::Tools(t)); }
            Some(Drag::Mouse(t, b)) => { self.report(&t, b, true, false); self.drag = Some(Drag::Mouse(t, b)); }
            Some(Drag::Grip(t, d, from, b)) => { self.drag = Some(Drag::Grip(t.clone(), d, from, b)); self.pull_grip(&t, d, from, b); }
            Some(Drag::Shelf(grab)) => { self.shelf_drag(grab); self.drag = Some(Drag::Shelf(grab)); }
            Some(Drag::Thread(t, on)) => { let on = on || (self.mouse.0 - self.clicks.1.0).abs() > self.z(5.0) || (self.mouse.1 - self.clicks.1.1).abs() > self.z(5.0); self.drag = Some(Drag::Thread(t, on)); }
            Some(Drag::Lane(b, l, on)) => {
                let on = on || (self.mouse.0 - self.clicks.1.0).abs() > self.z(5.0);
                if on { let to = self.lane_spot(&b, &l); if to != self.lane_at { self.lane_at = to; self.all = true; } }
                self.drag = Some(Drag::Lane(b, l, on)); }
            Some(Drag::Ask(p)) => { if self.dialog.is_some() { self.ask_drag(p); } else { self.sheet(|s, a| { s.drag(a, p); true }); } self.drag = Some(Drag::Ask(p)); }
            Some(Drag::Side(s, on)) => {
                let on = on || (self.mouse.0 - self.clicks.1.0).abs() > self.z(5.0) || (self.mouse.1 - self.clicks.1.1).abs() > self.z(5.0);
                if on { let to = self.side_spot_at(&s); if to != self.side_spot { self.side_spot = to; self.all = true; } }
                self.drag = Some(Drag::Side(s, on)); }
            Some(Drag::Tab(t, on)) => {
                let on = on || (self.mouse.0 - self.clicks.1.0).abs() > self.z(5.0) || (self.mouse.1 - self.clicks.1.1).abs() > self.z(5.0);
                if on {
                    let (x, y) = self.mouse;
                    let to = if self.in_side(x) { if let Hit::Ws(w) = self.at(x, y) { (self.model.active != w).then_some(crate::side::Spot { folder: false, id: w, at: 0 }) } else { None } } else { None };
                    if to != self.side_spot { self.side_spot = to; self.all = true; }
                    let d = self.drop_spot(); if d != self.drop_at { self.drop_at = d; self.all = true; } self.drop_half = self.half_spot(&t); }
                self.drag = Some(Drag::Tab(t, on)); }
            None => {
                let h = self.at(self.mouse.0, self.mouse.1);
                if let (Hit::Term(t), None) = (&h, &self.menu) { self.report(&t.clone(), 3, true, false); }
                if h == Hit::Page(crate::blocks::PAGE.into()) { self.block_under(); }
                if let (Hit::Page(t), None) = (&h, &self.menu) { self.to_page(&t.clone(), "move", json!({})); }
                if let Hit::Page(t) = &self.hover { if h != self.hover { self.to_page(&t.clone(), "move", json!({ "out": true })); } }
                if let (Hit::Chat(t, _), None) = (&h, &self.menu) { self.chat_hover(&t.clone()); } if let Hit::Chat(t, _) = &self.hover { if h != self.hover { let t = t.clone(); self.chat_hover(&t); } }
                let new = h != self.hover; let term = matches!(h, Hit::Term(_)); if let (true, Hit::Turn(n)) = (new, &h) { self.used_over(*n); }
                self.toasts_over(matches!(h, Hit::Toast(..)));
                if new { let page = |h: &Hit| matches!(h, Hit::Over(..) | Hit::Pilot(..)); if page(&h) || page(&self.hover) { self.all = true; } self.warm(&h); if let (Some(m), Hit::Item(i)) = (&mut self.menu, &h) { m.over(*i); } let part = if let Hit::Sheet(p) = h { Some(p) } else { None }; self.hover = h; if let (Some(p), None, None) = (part, &self.menu, &self.dialog) { let all = self.all; self.sheet(|s, a| { s.hover(a, p); true }); self.all = all; self.top = true; } self.hint_of(); self.tip_soon(); }
                else if matches!(self.hover, Hit::Chat(_, crate::chat::On::Body | crate::chat::On::Tray | crate::chat::On::Edge(_)) | Hit::Pilot(_, 7)) { if self.hint_of() { self.tip_soon(); } }
                else if let (Hit::Sheet(p), None, None) = (&h, &self.menu, &self.dialog) { let (p, mut seen) = (*p, false); self.sheet(|s, a| { seen = s.roams(a, p); true }); if seen { self.top = true; } }
                if term || self.refer.is_some() { self.refer_look(false); }
            }
        }
        if self.drop_on.is_some() || self.attach_on.is_some() || matches!(self.drag, Some(Drag::Thread(..) | Drag::Side(_, true))) { self.drop_light(); }
        if matches!(self.drag, Some(Drag::Tab(_, true) | Drag::Side(_, true) | Drag::Thread(_, true) | Drag::Lane(_, _, true))) { if self.motion.ghost.is_none() { self.all = true; } self.carry_on(); } self.again_at = 0;
        self.cursor();
    }
    /// The mouse goes from one thing to another: what must be painted for that.
    fn warm(&mut self, h: &Hit) {
        let bare = |h: &Hit| matches!(h, Hit::Term(_) | Hit::Page(_) | Hit::None); if bare(h) && bare(&self.hover) { return; } self.soft |= !self.all && !self.near || self.soft;
        let top = |h: &Hit| matches!(h, Hit::Sheet(_) | Hit::Outside | Hit::Inside | Hit::Ask(_) | Hit::Item(_) | Hit::Ok | Hit::Cancel | Hit::Past(_) | Hit::FindPrev | Hit::FindNext | Hit::FindClose | Hit::Toast(..)); if top(h) && top(&self.hover) { self.top = true; } else { self.near = true; }
    }
    /// Something else came under a mouse that didn't move.
    pub fn rehover(&mut self) {
        if self.drag.is_some() || self.mouse.0 < 0 || self.motion.glide.is_some() || self.motion.quiet.is_some() || self.again_at > 2 { return; } let h = self.at(self.mouse.0, self.mouse.1); if h == self.hover { return; }
        self.again_at += 1; self.warm(&h); self.hover = h; self.cursor();
    }
    /// The pages of a tab that make sound, or are muted: itself, or what a chat has in its panel.
    pub fn sounding(&self, id: &str) -> Vec<String> {
        let on = |id: &str| self.web.page(id).is_some_and(|p| p.sound || p.mute); if on(id) { return vec![id.into()]; }
        self.beside.get(id).into_iter().flat_map(|b| &b.pages).filter_map(|p| match &p.kind { crate::panel::Kind::Web(w) if on(w) => Some(w.clone()), _ => None }).collect()
    }
    /// The speaker of a tab, if it has one: whether it is muted.
    pub fn sounds(&self, id: &str) -> Option<bool> { let l = self.sounding(id); (!l.is_empty()).then(|| l.iter().all(|p| self.web.page(p).is_some_and(|p| p.mute))) }
    /// Something the mouse does in a page.
    pub fn to_page(&mut self, id: &str, what: &str, v: Value) { if self.page_blocked(id) && v["out"] != true && v["up"] != true { return; } if let Some(r) = self.page_rect(id) { let (x, y, k, m) = (self.mouse.0 - r.x, self.mouse.1 - r.y, self.scale, self.mods); let mut v = v;
        // The right button: the engine shows its own menu there, unless it is a browser of the user's, or an agent has the page.
        if what == "press" && v["b"] == 2 && v["up"] != true && self.web.host != 0 && !self.web.alien && !self.over.get(id).is_some_and(|o| o.locked()) {
            #[cfg(windows)] if let Some(p) = self.window.as_ref().and_then(|w| w.inner_position().ok()) { self.web.spot = (p.x, p.y); }
            v["own"] = json!([self.web.spot.0 + self.mouse.0, self.web.spot.1 + self.mouse.1]);
        }
        self.web.mouse(id, what, x, y, k, m, v); } }
    /// "Expand on hover": the whole sidebar over the window while the mouse is on the narrow one.
    fn peeks(&mut self) {
        if self.drag.is_some() || self.menu.is_some() || self.dialog.is_some() || self.sheet.is_some() { return; } let (x, y) = self.mouse;
        let on = !self.side && self.set["sidebarMode"] == "hover" && y >= self.z(TITLE) && y < self.size.1 && { let w = self.z(if self.peek { self.side_w } else { STRIP }); if self.shelf_swap() { x < self.size.0 && x >= self.size.0 - w } else { x >= 0 && x < w } }; if on != self.peek { self.peeps(on); }
    }
    /// The pointer is on the bar of the workspaces, whole or small.
    fn on_side(&self) -> bool { let (x, y) = self.mouse; if y < self.z(TITLE) { return false; } if self.side_open() { return self.in_side(x); } let w = self.side_px(); if self.shelf_swap() { x >= self.size.0 - w } else { x < w } }
    /// How that bar looks, and what is in it.
    fn side_menu(&mut self) {
        use crate::settings::value; let now = |k: &str| value(self, k).as_str().unwrap_or("").to_owned(); let pick = |k: &'static str, l: &[(&'static str, &'static str, &'static str)]| { let n = now(k); l.iter().map(|x| Item { on: n == x.0, ..Item::new(icon(x.2), x.1, Act::Set(k, x.0)) }).collect::<Vec<_>>() };
        let mut l = pick("sidebarMode", &[("normal", "Default", "sidebar-simple"), ("hover", "Expand on hover", "mouse-pointer-2"), ("hidden", "Hidden (toggle button)", "eye-slash")]);
        l.push(Item { sep: true, check: Some(value(self, "showWsProcs") == true), ..Item::new(icon("list"), "Process details", Act::Set("showWsProcs", "")) });
        l.push(Item { sub: pick("thread.place", &[("right", "Right sidebar", "panel-right"), ("swap", "Left sidebar (workspaces on the right)", "panel-left"), ("left", "Under the workspaces", "rows")]), ..Item::new(icon("chats-circle"), "Threads position", Act::Nothing) });
        l.push(Item { sep: true, ..Item::new(PLUS, "New workspace", Act::AskWs) }); l.push(Item::new(icon("folder-simple-plus"), "New folder", Act::AddFolder));
        l.push(Item { sep: true, ..Item::new(icon("gear-six"), "Sidebar settings", Act::Set("sidebarMode", "?")) });
        self.open_items(Menu::new(self.mouse, l));
    }
    /// The whole sidebar is there.
    pub fn side_open(&self) -> bool { self.side || self.peek }
    pub fn in_side(&self, x: i32) -> bool { let s = self.side_x(); self.side_open() && x >= s && x < s + self.z(self.side_w) }
    pub fn left(&mut self) { if self.peek && self.drag.is_none() && self.menu.is_none() { self.peeps(false); } self.toasts_over(false); if let (Hit::Page(t), None) = (self.hover.clone(), &self.drag) { self.to_page(&t, "move", json!({ "out": true })); }
        self.untip(); if self.drag.is_none() { self.mouse = (-1, -1); if self.hover != Hit::None { self.hover = Hit::None; self.all = true; } } }
    fn edge(&self) -> Option<ResizeDirection> {
        if self.maximized || self.filled.is_some() { return None; }
        let (n, (x, y), (w, h)) = (self.z(5.0), self.mouse, self.size);
        use ResizeDirection::*;
        Some(match (x < n, x >= w - n, y < n, y >= h - n) { (true, _, true, _) => NorthWest, (_, true, true, _) => NorthEast, (true, _, _, true) => SouthWest, (_, true, _, true) => SouthEast, (true, ..) => West, (_, true, ..) => East, (_, _, true, _) => North, (.., true) => South, _ => return None })
    }
    fn cursor(&self) {
        let Some(w) = &self.window else { return }; w.set_cursor(self.pointed());
    }
    pub fn pointed(&self) -> CursorIcon {
        let modal = self.menu.is_some() || self.dialog.is_some();
        match (&self.drag, &self.hover) {
            (Some(Drag::Rail(..)), _) => CursorIcon::Default, (Some(Drag::Field), _) => CursorIcon::Text,
            (None, _) if !modal && self.edge().is_some() => self.edge().unwrap().into(),
            (Some(Drag::Edge), _) | (None, Hit::Edge) => CursorIcon::ColResize, (Some(Drag::Shelf(_)), _) | (None, Hit::Shelf(crate::shelf::On::Edge)) => if self.shelf_left() { CursorIcon::RowResize } else { CursorIcon::ColResize }, (Some(Drag::Thread(_, true)), _) => CursorIcon::Grabbing, (None, Hit::Shelf(crate::shelf::On::Body)) => CursorIcon::Default, (None, Hit::Shelf(crate::shelf::On::Find)) => CursorIcon::Text,
            (Some(Drag::Sash(i)), _) | (None, Hit::Sash(i)) => if self.sashes.get(*i).is_some_and(|s| s.row) { CursorIcon::ColResize } else { CursorIcon::RowResize },
            (None, Hit::Page(t)) if !modal && self.page_blocked(t) => CursorIcon::NotAllowed, (None, Hit::Over(_, 9) | Hit::Pilot(_, 0)) => CursorIcon::Default, (None, Hit::Pilot(_, 3)) => CursorIcon::Default, (None, Hit::Pilot(t, n)) if !self.ask_acts(t, *n) => CursorIcon::Default, (Some(Drag::Talk(..)), _) => CursorIcon::Text, (None, Hit::Pilot(_, 7)) if !modal => self.talk_cursor(), (None, Hit::Pilot(_, 1)) => CursorIcon::Text, (None, Hit::Pilot(t, 2)) if !self.ask_ready(t) => CursorIcon::Default,
            (_, Hit::Page(t)) if !modal => web::cursor(self.web.page(t).map_or(0, |p| p.cursor)),
            (Some(Drag::Tools(t)), _) | (None, Hit::ToolSash(t)) => if self.docks.get(t).is_some_and(|d| d.0 == "bottom") { CursorIcon::RowResize } else { CursorIcon::ColResize },
            (_, Hit::Web(_, On::Url)) | (Some(Drag::Chat(_, 1)), _) => CursorIcon::Text, (Some(Drag::Chat(_, 2)), _) => CursorIcon::Default, (Some(Drag::Chat(_, 3 | 4)), _) => CursorIcon::Grabbing, (Some(Drag::Chat(_, 5)), _) if self.lift.as_ref().is_some_and(|l| l.1) => if self.text_place().is_some() { CursorIcon::Copy } else { CursorIcon::NoDrop },
            (Some(Drag::Chat(t, _)), _) if self.chat_marks(t) => CursorIcon::Text, (_, Hit::Chat(t, on)) => self.chat_cursor(t, on),
            (Some(Drag::Tab(_, true) | Drag::Lane(_, _, true) | Drag::Grip(_, 0, ..)), _) => CursorIcon::Grabbing, (None, Hit::Grip(_, 0)) => CursorIcon::Grab,
            (Some(Drag::Grip(_, d, ..)), _) | (None, Hit::Grip(_, d)) => match d { 1 | 2 => CursorIcon::NsResize, 4 | 8 => CursorIcon::EwResize, 5 | 10 => CursorIcon::NeswResize, _ => CursorIcon::NwseResize },
            (Some(Drag::Beside(_, 0, _)), _) | (None, Hit::Beside(_, crate::panel::Part::SideSash)) => CursorIcon::ColResize, (Some(Drag::Beside(_, 1, _)), _) | (None, Hit::Beside(_, crate::panel::Part::LowSash)) => CursorIcon::RowResize,
            (_, Hit::Beside(h, p)) => match self.beside_cursor(h, *p) { 1 => CursorIcon::Text, 2 => CursorIcon::Default, _ => CursorIcon::Pointer },
            (_, Hit::Term(_)) => if self.mods.control_key() && self.refers() || self.address().is_some() { CursorIcon::Pointer } else { CursorIcon::Text },
            (Some(Drag::Ask(_)), Hit::Sheet(_)) if self.sheet.as_ref().is_some_and(|s| s.holds()) => CursorIcon::Grabbing,
            (None, Hit::Sheet(_) | Hit::Inside | Hit::Past(Past::Body)) if self.writes.iter().any(|r| r.has(self.mouse.0, self.mouse.1)) => CursorIcon::Text,
            (_, Hit::Sheet(p)) => match self.sheet.as_ref().map_or(0, |s| s.cursor(self, *p)) { 1 => CursorIcon::Text, 2 => CursorIcon::Default, 3 => CursorIcon::Grab, 4 => CursorIcon::Crosshair, _ => CursorIcon::Pointer },
            (_, Hit::Ask(p)) => match self.ask_cursor(*p) { 1 => CursorIcon::Text, 2 => CursorIcon::Default, _ => CursorIcon::Pointer },
            (_, Hit::Item(n)) if self.menu_off(*n) => CursorIcon::Default,
            (_, Hit::Past(Past::Body) | Hit::Toast(_, 0)) => CursorIcon::Default,
            (_, Hit::None | Hit::Rail(..) | Hit::Float(_) | Hit::Title | Hit::Bar(_) | Hit::Outside | Hit::Inside | Hit::Thumb(_)) => CursorIcon::Default,
            _ => CursorIcon::Pointer,
        }
    }
    /// The hidden address under the pointer, and whether it is shown.
    fn address(&self) -> Option<bool> { if !crate::veil::emails() { return None; } let Hit::Term(t) = &self.hover else { return None }; let (r, c, _) = self.cell(t)?; let v = term::get(t)?; let s = v.screen.lock(); if r < 0 || c < 0 || r >= s.size.rows as i32 || c >= s.size.cols as i32 { return None; } s.address(s.point(r, c)) }
    /// Open an address of a terminal: here or in the browser of the system, as the settings say; Shift takes the other.
    pub fn open_term_link(&mut self, t: &str, l: &str) { let page = l.starts_with("http://") || l.starts_with("https://"); let g = self.model.of_tab(t).and_then(|w| w.holder(t)).map(|g| g.id.clone()); if page && (self.set["terminalLinkTarget"] != "external") != self.mods.shift_key() { self.new_web(g.as_deref(), l, None); } else { open_link(l); } }
    /// Sizes in pixels, which agents may ask for, hold until the user takes a border: from there on all is shared again, starting as it looks now.
    pub fn free_sizes(&mut self, i: usize) {
        let Some(id) = self.sashes.get(i).map(|s| s.id.clone()) else { return }; let has = |n: &Node| n.write().to_string().contains("\"size\":"); if !self.model.now().and_then(|w| w.layout.as_ref()).is_some_and(has) { return; }
        let at: HashMap<String, Rect> = self.panes.iter().filter(|p| !p.sub && !p.float).map(|p| (p.group.clone(), p.rect)).collect();
        fn span(n: &Node, at: &HashMap<String, Rect>, row: bool) -> i32 { let mut l = vec![]; n.groups(&mut l); let r: Vec<&Rect> = l.iter().filter_map(|g| at.get(&g.id)).collect(); let (a, b) = if row { (r.iter().map(|r| r.x).min(), r.iter().map(|r| r.x + r.w).max()) } else { (r.iter().map(|r| r.y).min(), r.iter().map(|r| r.y + r.h).max()) }; b.unwrap_or(1) - a.unwrap_or(0) }
        fn sync(n: &mut Node, at: &HashMap<String, Rect>) { if let Node::Split(s) = n { let l: Vec<f64> = s.kids.iter().map(|k| span(k, at, s.row).max(1) as f64).collect(); let t: f64 = l.iter().sum(); s.sizes = l.into_iter().map(|n| n * 100.0 / t).collect(); for k in &mut s.kids { sync(k, at); } } }
        let _ = id; if let Some(l) = self.model.now_mut().and_then(|w| w.layout.as_mut()) { sync(l, &at); l.free(); } self.layout();
    }
    fn pull(&mut self, i: usize) {
        let Some(s) = self.sashes.get(i) else { return };
        self.pull_by(i, if s.row { self.mouse.0 - s.rect.x - s.rect.w / 2 } else { self.mouse.1 - s.rect.y - s.rect.h / 2 } as f64);
    }
    pub fn pull_by(&mut self, i: usize, at: f64) {
        let Some(s) = self.sashes.get(i) else { return }; let (id, i, len, min) = (s.id.clone(), s.i, s.len, self.z(200.0) as f64);
        let Some(sp) = self.model.now_mut().and_then(|w| w.layout.as_mut()?.split(&id)) else { return };
        let sum: f64 = sp.sizes.iter().sum();
        let (a, both) = (sp.sizes[i] / sum * len, (sp.sizes[i] + sp.sizes[i + 1]) / sum * len);
        let min = min.min(both / 2.0);
        let a = (a + at).clamp(min, both - min);
        (sp.sizes[i], sp.sizes[i + 1]) = (a / len * sum, (both - a) / len * sum);
        self.layout(); self.touch();
    }
    /// How many clicks in a row this press makes, and where it is.
    pub fn pressed(&mut self) -> (u8, (i32, i32)) {
        let now = Instant::now();
        let near = now - self.clicks.0 < Duration::from_millis(400) && (self.mouse.0 - self.clicks.1.0).abs() < 4 && (self.mouse.1 - self.clicks.1.1).abs() < 4;
        self.clicks = (now, self.mouse, if near { self.clicks.2 % 3 + 1 } else { 1 });
        (self.clicks.2, self.mouse)
    }
    pub fn press(&mut self, b: MouseButton, st: ElementState) {
        if st == ElementState::Pressed { self.unnumber(); }
        if st == ElementState::Released { let had = self.menu.is_some(); self.release(b); if !had && self.menu.is_some() { self.menu_by = if b == MouseButton::Left { self.at(self.mouse.0, self.mouse.1) } else { Hit::None }; } return; }
        let text = self.pointed() == CursorIcon::Text; let h = self.at(self.mouse.0, self.mouse.1); let had = self.wrote(&h); let new = |a: &App| (a.menu.is_some(), a.dialog.is_some(), a.sheet.is_some()); let was = new(self);
        if self.menu.is_none() && self.dialog.is_none() && self.sheet.is_none() { let on = self.spot.is_some_and(|s| s.r.has(self.mouse.0, self.mouse.1)); if let Some(f) = &self.find { let off = match &h { Hit::Inside => !on, Hit::FindPrev | Hit::FindNext | Hit::FindClose => f.field.off.get(), _ => true }; if f.field.off.replace(off) != off { self.all = true; } } }
        self.pressed_on(b); if !was.0 && self.menu.is_some() { self.menu_by = if b == MouseButton::Left { h.clone() } else { Hit::None }; } if new(self) == was { self.leave(&h, had, text); }
    }
    /// The text field a press may take the keyboard from: what it is, and what is in it.
    fn wrote(&mut self, h: &Hit) -> Option<(usize, String)> { let f = match h { Hit::Beside(p, _) if self.sheet.is_none() && self.dialog.is_none() => self.panel_field(p), _ => self.typing() }; f.map(|f| (f as *const Field as usize, f.text.clone())) }
    /// One clicked somewhere: what is typed goes to a field only while that was the last thing clicked, as in a browser.
    fn leave(&mut self, h: &Hit, had: Option<(usize, String)>, text: bool) {
        use crate::chat::On::*; use crate::shelf::On as S;
        if self.menu.is_none() && self.dialog.is_none() && self.sheet.is_none() { if let Some(id) = self.chat_active() {
            let off = match h { Hit::Chat(_, Btn(_) | Hint(_)) => false, /* (It may have opened another chat, to write in.) */ Hit::Chat(t, Input) if *t == id => false, Hit::Chat(t, Bar) if *t == id => return, Hit::Chat(..) | Hit::None | Hit::Title | Hit::Pins | Hit::Folder(_) | Hit::Shelf(S::Body | S::Sec(_) | S::More(_) | S::Settle(_) | S::Unpin(_) | S::Kids(_)) => true, _ => false };
            if let Some(c) = self.chats.get_mut(&id) { if c.off != off { c.off = off; c.news = true; self.caret_at = Instant::now(); self.blink_on = true; } } return;
        } }
        if self.menu.is_some() { return; } let looks = self.dialog.is_none() && self.sheet.as_ref().is_some_and(|s| s.searching()); let now = self.wrote(h); let same = matches!((&had, &now), (Some(a), Some(b)) if a == b); let Some(f) = self.typing() else { return };
        let off = if text || looks { false } else if same { true } else { return }; if f.off.replace(off) != off { self.all = true; }
    }
    fn pressed_on(&mut self, b: MouseButton) {
        let (x, y) = self.mouse; if let (Hit::Rail(x, y), true) = (self.at(x, y), b == MouseButton::Left && self.edge().is_none()) { self.untip(); return self.rail_press(x, y); }
        let text = self.pointed() == CursorIcon::Text; let (was, t, bar) = (self.spot, self.clicks.0, self.bar.clone()); self.press_(b); if !text { return; }
        if b == MouseButton::Left { let n = if self.clicks.0 == t { self.pressed().0 } else { self.clicks.2 }; if self.typing().is_some() { let first = self.bar.is_some() && self.bar != bar; self.hand_down(n, was, first); } }
        else if b == MouseButton::Middle && cfg!(target_os = "linux") && self.spot.is_some_and(|s| s.r.has(x, y)) && self.typing().is_some() { paste(String::new(), true); }
    }
    fn press_(&mut self, b: MouseButton) {
        if b == MouseButton::Left && self.menu.is_none() && self.dialog.is_none() && !self.glass.hand { if let (Some(d), Some(w)) = (self.edge(), &self.window) { let _ = w.drag_resize_window(d); return; } }
        let h = self.at(self.mouse.0, self.mouse.1);
        self.hover = h.clone();
        self.untip();
        if self.menu.is_some() { match h { Hit::Item(i) => self.menu_click(i), Hit::Inside => {}
            // The click is for what lies there, too, as in a page. Over a window a menu is a list that was dropped down: that takes the click.
            _ => { self.menu = None; self.all = true; let by = std::mem::replace(&mut self.menu_by, Hit::None); if self.sheet.is_none() && self.dialog.is_none() {
                if let Some(n) = self.hits.iter().position(|h| h.1 == Hit::Outside) { self.hits.truncate(n); } if b != MouseButton::Left || by != self.at(self.mouse.0, self.mouse.1) { return self.press_(b); } } } } return; }
        if self.dialog.is_some() { return self.ask_press(h); }
        if self.sheet.is_some() { return self.sheet_press(h, b); }
        let n = self.pressed().0;
        if self.shelf.typing != 0 && !matches!(h, Hit::Shelf(_)) { self.shelf_away(); }
        if let Hit::Past(p) = h { if b == MouseButton::Left { self.on_past(p); } return; }
        if !matches!(h, Hit::Web(_, On::More)) && self.past.take().is_some() { self.all = true; }
        if self.bar.is_some() && !matches!(h, Hit::Web(_, On::Url)) { self.leave_bar(); } if self.ask_at.is_some() && !matches!(h, Hit::Pilot(..) | Hit::Web(_, On::Ask) | Hit::Sheet(_) | Hit::Outside) { self.ask_at = None; self.all = true; }
        if self.web_at == crate::blocks::PAGE && !matches!(&h, Hit::Page(p) if p == crate::blocks::PAGE) { self.web_at.clear(); self.web.focus(None); self.caret(); }
        if matches!(&h, Hit::Page(p) if p == crate::blocks::PAGE) {
            let Some((chat, _)) = self.blocks.at.clone() else { return }; self.focus(&chat); if b == MouseButton::Right { return self.block_menu(); } if b != MouseButton::Left { return; }
            self.web_at = crate::blocks::PAGE.into(); self.web.focus(Some(crate::blocks::PAGE)); self.to_page(crate::blocks::PAGE, "press", json!({ "b": 0, "n": n })); self.drag = Some(Drag::Page(crate::blocks::PAGE.into(), 0)); return;
        }
        if let Hit::Page(id) = &h {
            let tab = id.strip_suffix("#tools").unwrap_or(id).to_owned();
            self.focus(&tab); self.web_at = id.clone(); if self.find.is_some() { self.find = None; self.web.say(&tab, "find", json!({})); self.all = true; } self.web.focus(Some(id));
            let b = match b { MouseButton::Left => 0, MouseButton::Middle => 1, MouseButton::Right => 2, MouseButton::Back => return self.on_bar(&tab, On::Back), MouseButton::Forward => return self.on_bar(&tab, On::Forward), _ => return };
            self.to_page(id, "press", json!({ "b": b, "n": n }));
            self.drag = Some(Drag::Page(id.clone(), b)); return;
        }
        match (b, h) {
            (MouseButton::Left, Hit::Term(t)) if { let s = self.bound("multiSelect"); keys::same(&s, &keys::with(self.mods, "Click")) } => self.pick(&t),
            (MouseButton::Left, Hit::Term(t)) => {
                if self.refer_press(&t) { return; }
                self.focus(&t);
                if self.address().is_some() { if let (Some((r, c, _)), Some(v)) = (self.cell(&t), term::get(&t)) { let mut s = v.screen.lock(); let p = s.point(r, c); s.reveal(p); } self.untip(); self.all = true; return; }
                if self.report(&t, 0, false, false) { self.drag = Some(Drag::Mouse(t, 0)); return; }
                if let (Some((r, c, side)), Some(v)) = (self.cell(&t), term::get(&t)) {
                    let mut s = v.screen.lock(); let p = s.point(r, c);
                    if self.mods.shift_key() && s.term.selection.is_some() { s.extend(p, side); } else { s.select(n, p, side); }
                    v.news.store(true, SeqCst); self.tick = true;
                }
                self.drag = Some(Drag::Select(t));
            }
            (MouseButton::Middle, Hit::Term(t)) => { self.focus(&t); if self.report(&t, 1, false, false) { self.drag = Some(Drag::Mouse(t, 1)); } else { paste(t, true); } }
            (MouseButton::Right, Hit::Term(t)) => { self.focus(&t); if self.report(&t, 2, false, false) { self.drag = Some(Drag::Mouse(t, 2)); } else { self.open_menu(&Hit::Term(t)); } }
            (MouseButton::Left, Hit::Chat(t, on)) => self.chat_press(&t, on, n),
            (MouseButton::Middle, Hit::Chat(t, crate::chat::On::Input)) => { self.focus(&t); paste(format!("chat:{t}"), true); }
            (b, Hit::Beside(h, p)) => self.beside_press(&h, p, b, n),
            (MouseButton::Right, h) if self.far(&h) => {}
            (MouseButton::Right, Hit::None | Hit::Inside) if self.on_side() => self.side_menu(),
            (MouseButton::Right, Hit::Title) => if let Some(w) = &self.window { w.show_window_menu(winit::dpi::PhysicalPosition::new(self.mouse.0, self.mouse.1)); },
            (MouseButton::Right, Hit::Chat(t, on)) => self.chat_right(&t, &on), (MouseButton::Right, Hit::Pilot(t, crate::ask_page::MIC)) => { let at = self.pointer(); self.mic_menu(&format!("ask:{t}"), at); }
            (MouseButton::Right, Hit::Shelf(on)) => self.shelf_menu(&on), (MouseButton::Middle, Hit::Shelf(crate::shelf::On::Card(t) | crate::shelf::On::Kid(t))) => self.open_thread(&t), (MouseButton::Left, Hit::Shelf(on)) => self.shelf_click(on, n),
            (MouseButton::Right, Hit::Sound(t)) => self.open_menu(&Hit::Tab(t)), (MouseButton::Right, h) => self.open_menu(&h),
            (MouseButton::Middle, Hit::Tab(t) | Hit::TabClose(t) | Hit::Sound(t)) => self.act(Act::CloseTab(t), false),
            (MouseButton::Middle, Hit::Ws(w)) => self.act(Act::CloseWs(w), false),
            (MouseButton::Left, h) => self.click(h, n),
            _ => {}
        }
    }
    pub fn click(&mut self, h: Hit, n: u8) {
        match h {
            h if self.far(&h) && n != 2 => {}
            Hit::Title => if let Some(w) = self.window.clone() { if n == 2 { w.set_maximized(!w.is_maximized()); } else { self.drag = Some(Drag::Window(self.mouse)); } },
            h @ (Hit::Min | Hit::Max | Hit::Close) => { self.drag = Some(Drag::Cap(h)); self.all = true; }
            Hit::Toggle => { self.slides(0, |a| { a.side = a.peek || !a.side; a.peek = false; a.motion.peep = None; }); self.layout(); self.touch(); }
            Hit::Users => self.open_sheet(Box::new(crate::profiles::Profiles::new())), Hit::Tasks => self.open_sheet(Box::new(crate::tasks::Tasks::new())), Hit::Threads => self.toggle_shelf(), Hit::Settings => self.settings_page(None),
            Hit::Globe(g) => self.new_web(Some(&g), "", None), Hit::Web(t, on) => { self.focus(&t); self.on_bar(&t, on); } Hit::ToolSash(t) => self.drag = Some(Drag::Tools(t)),
            Hit::AddWs => self.act(Act::AskWs, false), Hit::FolderAdd(f) => self.act(Act::NewWs(Some(f)), false),
            Hit::FolderMore(f) => if let Some(r) = self.hits.iter().rev().find(|h| h.1 == Hit::FolderMore(f.clone())).map(|h| h.0) { let was = self.mouse; self.mouse = (r.x, r.y + r.h + self.z(6.0)); self.open_menu(&Hit::Folder(f)); self.mouse = was; },
            Hit::Pins => { self.set["pinnedCollapsed"] = json!(self.set["pinnedCollapsed"] != true); self.all = true; self.touch(); } Hit::AddFolder => self.act(Act::AddFolder, false),
            Hit::Ws(id) => if n == 2 { self.act(Act::RenameWs(id), false) } else { self.go(&id); self.drag = Some(Drag::Side(crate::side::Spot { folder: false, id, at: 0 }, false)); },
            Hit::Folder(id) => self.drag = Some(Drag::Side(crate::side::Spot { folder: true, id, at: 0 }, false)),
            Hit::Edge => self.drag = Some(Drag::Edge),
            Hit::Sash(i) => { self.free_sizes(i); if n == 2 { if let Some(s) = self.sashes.get(i) { let id = s.id.clone(); if let Some(s) = self.model.now_mut().and_then(|w| w.layout.as_mut()?.split(&id)) { let k = s.sizes.len(); s.sizes = vec![100.0 / k as f64; k]; } } self.layout(); self.touch(); } else { self.drag = Some(Drag::Sash(i)); } }
            Hit::Tab(t) => { self.focus(&t); if n == 2 { self.act(Act::Rename(t), false) } else { self.drag = Some(Drag::Tab(t, false)); } }
            Hit::TabClose(t) => self.act(Act::CloseTab(t), false), Hit::Sound(t) => { let l = self.sounding(&t); self.web.hush(&l); self.all = true; }
            Hit::Lane(b, l) => self.drag = Some(Drag::Lane(b, l, false)), Hit::Dock(t) => self.dock_tab(&t), Hit::Grip(t, d) => self.grip(&t, d), Hit::Float(t) => self.focus(&t),
            Hit::Over(t, i) => self.over_click(&t, i), Hit::Pilot(t, i) => self.pilot_click(&t, i, n),
            Hit::Toast(id, n) => if n > 0 { self.toast_click(id, n == 2); }, Hit::Turn(n) => self.turn_to(n), Hit::LockShut(t) => { self.unnoted.insert(t); self.all = true; }
            Hit::Plus(g) => self.act(Act::NewTab(g), false),
            Hit::Bar(g) => if n == 2 { self.act(Act::NewTab(g), false) },
            Hit::Right(g) => self.split(&g, true), Hit::Down(g) => self.split(&g, false), Hit::Full(g) => self.full(&g), Hit::Flip(g) => if let Some(t) = self.group_tab(&g) { self.flip(&t); }, Hit::More(g) => self.open_menu(&Hit::More(g)),
            Hit::Thumb(t) => { let grab = self.hits.iter().rev().find(|h| h.1 == Hit::Thumb(t.clone())).map_or(0, |h| self.mouse.1 - h.0.y); self.drag = Some(Drag::Thumb(t, grab)); }
            Hit::Slide(g, d) => self.glide(Hit::Bar(g), 0.0, -d as f32),
            Hit::FindPrev => self.seek(true), Hit::FindNext => self.seek(false), Hit::FindClose => { self.chat_unfind(); if let Some(f) = self.find.take() { self.web.say(&f.tab, "find", json!({})); } self.all = true; }
            _ => {}
        }
    }
    fn release(&mut self, b: MouseButton) { self.reshape(); self.hand_up(); self.let_go(); self.dropping(b); self.drop_half = None; self.dropped_it(); }
    /// Terminals keep their width until the hand rests: at every step their lines would wrap anew, and what runs there draw itself again.
    pub fn held(&mut self) { self.hold = Some(Instant::now() + Duration::from_millis(120)); }
    pub fn hold_tick(&mut self, now: Instant) -> Option<Instant> { let t = self.hold?; if t > now { return Some(t); } self.hold = None; self.layout(); None }
    fn dropping(&mut self, b: MouseButton) { self.dropping_(b); if self.hold.take().is_some() { self.layout(); } }
    fn dropping_(&mut self, _b: MouseButton) {
        match self.drag.take() {
            Some(Drag::Cap(h)) => { self.all = true; if self.at(self.mouse.0, self.mouse.1) == h { match h { Hit::Min => if let Some(w) = &self.window { w.set_minimized(true); }, Hit::Max => if let Some(w) = &self.window { w.set_maximized(!w.is_maximized()); }, _ => self.act(Act::Quit, false) } } }
            Some(Drag::Ask(p)) if self.dialog.is_none() => { self.sheet(|s, a| { s.dropped(a, p); !s.over() }); }
            Some(Drag::Mouse(t, b)) => { self.report(&t, b, false, true); } Some(Drag::Chat(t, w)) => self.chat_release(&t, w), Some(Drag::Talk(t, m)) => self.talk_drop(&t, m), Some(Drag::Beside(h, w, _)) => self.beside_drop(&h, w),
            Some(Drag::Page(t, b)) => { let n = self.clicks.2; self.to_page(&t, "press", json!({ "b": b, "n": n, "up": true })); }
            Some(Drag::Tab(t, true)) => match self.side_spot.take() {
                Some(s) => {
                    let last = self.model.of_tab(&t).filter(|w| w.tabs().len() == 1).map(|w| w.label().to_owned());
                    let act = Act::Away(t, s.id); self.all = true;
                    match last { Some(l) => self.ask_line(Dialog { ready: true, label: format!("Move the last tab and close \"{l}\"?"), ok: "OK", act, ..Default::default() }), None => self.act(act, true) }
                }
                None => self.drop_here(&t),
            },
            Some(Drag::Lane(b, l, false)) => self.lane(&b, &l, Lane::Fold, false), Some(Drag::Lane(b, l, true)) => self.drop_lane(&b, &l), Some(Drag::Grip(..)) => self.layout(),
            Some(Drag::Thread(t, false)) => if self.shelf.typing != 2 { self.open_thread(&t); }, Some(Drag::Thread(t, true)) => { self.drop_light(); self.thread_dropped(&t); }
            Some(Drag::Side(s, false)) => if s.folder { if let Some(f) = self.model.folders.iter_mut().find(|f| f["id"] == s.id.as_str()) { f["collapsed"] = json!(f["collapsed"] != true); } self.all = true; self.touch(); },
            Some(Drag::Side(s, true)) => { let on = self.attach_on.take().filter(|_| !s.folder); if let Some(to) = self.side_spot.take() { self.side_drop(&s, &to); } else if let Some((t, _)) = on { self.attach_ws(&t, &s.id); } self.all = true; }
            Some(Drag::Select(t)) => {
                if let Some(v) = term::get(&t) { let mut s = v.screen.lock(); if s.term.selection.as_ref().is_some_and(|x| x.is_empty()) { s.term.selection = None; v.news.store(true, SeqCst); self.tick = true; } }
                self.copy(&t, true);
            }
            _ => {}
        }
        self.cursor();
    }
    /// The bar beside a terminal with history: where, and how tall, its handle is.
    pub fn thumb(&self, a: Rect, v: &Tv) -> Option<Rect> {
        let s = v.screen.lock();
        let (h, rows) = (alacritty_terminal::grid::Dimensions::history_size(&s.term) as f32, s.size.rows as f32);
        if h == 0.0 { return None; }
        let (len, off) = (a.h as f32 - self.scale * 8.0, s.term.grid().display_offset() as f32);
        let k = (len * rows / (rows + h)).max(24.0 * self.scale);
        Some(Rect::new(a.x + a.w - self.z(8.0) - self.z(6.0), a.y + self.z(4.0) + ((len - k) * (h - off) / h).round() as i32, self.z(6.0), k as i32))
    }
    fn thumb_to(&mut self, t: &str, grab: i32) {
        let (Some(p), Some(v)) = (self.pane(t), term::get(t)) else { return };
        let Some(r) = self.thumb(p.area, &v) else { return };
        let (len, at) = ((p.area.h - self.z(8.0) - r.h).max(1) as f32, (self.mouse.1 - grab - p.area.y - self.z(4.0)) as f32);
        let mut s = v.screen.lock();
        let h = alacritty_terminal::grid::Dimensions::history_size(&s.term) as f32;
        let to = (h - at / len * h).round().clamp(0.0, h) as i32; let d = to - s.term.grid().display_offset() as i32;
        s.scroll(d); drop(s); self.all = true;
    }
    /// The wheel, or two fingers. A wheel goes in steps, which are made smooth. Fingers come in many small parts: what is
    /// there stays under them, and nothing of those parts is lost.
    pub fn scrolled(&mut self, d: MouseScrollDelta, end: bool) {
        self.untip(); self.flows(); let k = self.scale; let now = Instant::now();
        // A notch is so many pixels, and so is each part of one that fingers make. Wayland tells of lengths: ten are a notch, as Chromium counts them.
        let one = crate::motion::notch() * k; let fine = matches!(d, MouseScrollDelta::PixelDelta(_)); let (nx, ny) = match d { MouseScrollDelta::LineDelta(x, y) => (x, y), MouseScrollDelta::PixelDelta(p) => (p.x as f32 / k / 10.0, p.y as f32 / k / 10.0) }; let (x, y) = (nx * one, ny * one);
        let part = |v: f32| (v - v.round()).abs() > 0.002; let touch = fine || part(nx) || part(ny) || self.motion.fingers.recent(now);
        if x == 0.0 && y == 0.0 { if end { self.fling(); } return; }
        let ctrl = self.mods.control_key(); self.scroll_at = self.mouse; let hit = self.under(self.mouse.0, self.mouse.1);
        // Steps of the zoom: two fingers that spread make one out of many parts.
        // A page gets it first: many zoom something of their own. Only what it leaves zooms the page (`zoomed`, `wheelzoom`).
        if let (true, Hit::Page(id)) = (ctrl && self.menu.is_none(), &hit) { if id.ends_with("#tools") || id == crate::blocks::PAGE { return; } self.wheel += ny * if cfg!(windows) || self.web.alien { 120.0 } else { 53.0 }; /* one step of the zoom, as Chromium counts */ let n = self.wheel.trunc(); self.wheel -= n; if n != 0.0 { self.to_page(id, "wheel", json!({ "dx": 0, "dy": n as i32, "fine": touch })); } return; }
        if ctrl && self.menu.is_none() && matches!(hit, Hit::Term(_)) {
            self.wheel += ny; let n = self.wheel.trunc(); if n == 0.0 { return; } self.wheel -= n;
            if let Hit::Term(t) = hit { self.zoom(&t, n.signum() as i32); } return;
        }
        let shift = self.mods.shift_key() && x == 0.0;
        let (on, x, y) = match hit {
            _ if self.menu.is_some() => (Hit::Item(usize::MAX), 0.0, y),
            Hit::Term(t) => (Hit::Term(t), 0.0, y),
            Hit::Page(id) if id == crate::blocks::PAGE => { let (x, y) = if shift { (y, 0.0) } else { (x, y) }; if x.abs() > y.abs() { if !touch { return self.page_by(&id, x, y, false); } (Hit::Page(id), x, y) } else { let c = self.blocks.at.as_ref().map(|a| a.0.clone()).unwrap_or_default(); (Hit::Chat(c, crate::chat::On::Body), 0.0, y) } }
            Hit::Page(id) => { let (x, y) = if shift { (y, 0.0) } else { (x, y) }; if !touch { if !self.web.alien || self.web.page(&id).is_some_and(|p| p.takes) { return self.page_by(&id, x, y, false); } return self.glide(Hit::Page(id), x, y); } (Hit::Page(id), x, y) } // our engine glides by itself; an installed browser is told of every step as if by fingers
            Hit::Chat(..) | Hit::Beside(..) => if shift { (hit, y, 0.0) } else { (hit, x, y) },
            Hit::Tab(_) | Hit::TabClose(_) | Hit::Sound(_) | Hit::Lane(..) | Hit::Bar(_) | Hit::Slide(..) => { let Some(g) = self.panes.iter().find(|p| p.rect.has(self.mouse.0, self.mouse.1)).map(|p| p.group.clone()) else { return }; (Hit::Bar(g), 0.0, if x.abs() > y.abs() { x } else { y }) }
            // One place, whatever is under the mouse in it.
            h => match self.scrolls(&h) { Some(on) => (on, 0.0, y), None => return },
        };
        if touch {
            let g = self.motion.glide.take(); let f = match &g { Some(Glide { how: How::Fling(f), .. }) => Some(f), _ => None }; if !self.motion.fingers.recent(now) { self.motion.rest = (0.0, 0.0); }
            self.motion.fingers.moved(((x / k) as f64, (y / k) as f64), now, f); self.motion.on_it = Some(on.clone()); return self.roll(on, x, y);
        }
        match on {
            Hit::Term(t) => self.term_by(&t, y, ny.abs().round().max(1.0) as usize),
            Hit::Sheet(_) if !self.sheet.as_ref().is_some_and(|s| s.glides()) => self.scroll_by(&on, 0, y as i32),
            on => self.glide(on, x, y),
        }
    }
    /// So many pixels up (or down) in a terminal, or for the program in it: that gets told once for each notch, or each part of a glide that makes a line.
    fn term_by(&mut self, t: &str, y: f32, times: usize) {
        let Some(v) = term::get(t) else { return }; let m = v.screen.lock().mode(); let mouse = m.intersects(TermMode::MOUSE_MODE) && !self.mods.shift_key(); let alt = m.contains(TermMode::ALT_SCREEN);
        let ty = self.tab(t).map_or(self.ty, |t| self.ty_of(&t.id)); let line = if mouse || alt { ty.h as f32 } else { ty.size * num(&self.set["lineHeight"], 1.2).clamp(1.0, 3.0) }.max(1.0);
        self.motion.dots += y / line; let n = self.motion.dots.trunc(); self.motion.dots -= n; let n = n as i32; if n == 0 { return; }
        if mouse { for _ in 0..times { self.report(t, if n > 0 { 64 } else { 65 }, false, false); } return; }
        if alt { if m.contains(TermMode::ALTERNATE_SCROLL) { let k: &[u8] = match (m.contains(TermMode::APP_CURSOR), n > 0) { (true, true) => b"\x1bOA", (true, false) => b"\x1bOB", (false, true) => b"\x1b[A", _ => b"\x1b[B" }; self.send(t, &k.repeat(n.unsigned_abs() as usize)); } return; }
        v.screen.lock().scroll(n); v.news.store(true, SeqCst); self.tick = true;
    }
    /// A page counts in its own pixels: what is less than one waits for the next part.
    fn page_by(&mut self, id: &str, x: f32, y: f32, touch: bool) {
        let r = &mut self.motion.page; r.0 += x / self.scale; r.1 += y / self.scale; let (dx, dy) = (r.0.trunc(), r.1.trunc()); r.0 -= dx; r.1 -= dy;
        if dx != 0.0 || dy != 0.0 { self.to_page(id, "wheel", json!({ "dx": dx as i32, "dy": dy as i32, "fine": touch })); }
    }

    /// Move what is there by so many pixels. Down and right are less than nothing, as the wheel has it.
    pub fn scroll_by(&mut self, on: &Hit, x: i32, y: i32) {
        self.motion.quiet = Some(Instant::now() + Duration::from_millis(100)); let sheet = matches!(on, Hit::Sheet(_) | Hit::Past(_)); if sheet || matches!(on, Hit::Shelf(_) | Hit::Pins) && !self.covered() { return self.rolling(|a| a.scroll_now(on, x, y)); } self.scroll_now(on, x, y);
    }
    fn covered(&self) -> bool { self.sheet.is_some() || self.past.is_some() }
    fn scroll_now(&mut self, on: &Hit, x: i32, y: i32) {
        self.motion.slid = true;
        match on {
            Hit::Pilot(t, _) => { let t = t.clone(); self.pilot_wheel(&t, x, y); }
            Hit::Term(t) => { let t = t.clone(); self.term_by(&t, y as f32, 1); } Hit::Page(id) => { let id = id.clone(); self.page_by(&id, x as f32, y as f32, true); }
            Hit::Item(_) => self.menu_wheel(y), Hit::Chat(t, on) => { let (t, on) = (t.clone(), on.clone()); self.chat_wheel(&t, &on, -x, -y); } Hit::Beside(h, p) => { let (h, p) = (h.clone(), *p); self.beside_wheel(&h, p, -x, -y); }
            Hit::Sheet(_) => { let all = self.all; self.sheet(|s, a| { s.wheel(a, y); true }); self.all = all; self.top = true; } Hit::Ask(_) => self.ask_wheel(y),
            Hit::Pins => { self.side_top = (self.side_top - y).clamp(0, self.side_tall); self.all = true; } Hit::Shelf(_) => { self.shelf.top = (self.shelf.top - y).clamp(0, self.shelf.tall); self.all = true; }
            Hit::Past(_) => if let Some(d) = &mut self.past { d.top = (d.top - y).clamp(0, d.tall); self.top = true; }, Hit::Bar(g) => if let Some(s) = self.slid.get_mut(g) { s.0 -= y; self.all = true; }, _ => {}
        }
    }

    // ── Keys ──
    pub fn mods(&mut self, m: ModifiersState) { let ctrl = self.mods.control_key() != m.control_key(); self.mods = m; if !m.control_key() { self.turned(true); } if ctrl && self.web.alien { self.place_pages(); } if self.dialog.is_none() && self.sheet.as_ref().is_some_and(|s| s.grabs()) { self.sheet(|s, a| { s.mods(a, m); true }); } if matches!(self.hover, Hit::Term(_)) { self.cursor(); } }
    /// The caret shows at once, and blinks from then.
    pub fn caret(&mut self) { if let Some(c) = self.chat_active().and_then(|id| self.chats.get_mut(&id)) { if std::mem::take(&mut c.off) { c.news = true; } } self.shows(); }
    fn shows(&mut self) { self.blink_on = true; self.caret_at = Instant::now(); self.typed = self.caret_at; }
    fn seek(&mut self, back: bool) { if self.chat_seek(if back { -1 } else { 1 }) { return; } if let Some((t, x)) = self.find.as_ref().filter(|f| self.web.pages.contains_key(&f.tab)).map(|f| (f.tab.clone(), f.field.text.clone())) { return self.web.say(&t, "find", json!({ "text": x, "back": back, "next": true })); }
        if let Some(f) = &mut self.find { if let Some(v) = term::get(&f.tab) { f.found = v.screen.lock().find(&f.field.text, back); } self.all = true; } }
    pub fn ime(&mut self, i: Ime) { if let Ime::Commit(t) = i { self.typed_text(&t); } }
    fn typed_text(&mut self, t: &str) {
        if self.typing().is_some_and(|f| f.off.get()) && (self.menu.is_some() || self.dialog.is_some() || !self.sheet.as_ref().is_some_and(|s| s.wakes(t))) { return; }
        if self.dialog.is_some() { self.ask_text(t); }
        else if self.sheet(|s, a| { s.text(a, t); true }) {}
        else if self.shelf.typing != 0 { self.shelf_text(t); }
        else if let Some(d) = &mut self.past { d.field.put(t); self.search_past(); }
        else if self.finding() { self.find.as_mut().unwrap().field.put(t); self.refind(); }
        else if let Some(b) = self.bar.clone() { if let Some(p) = self.web.pages.get_mut(&b) { p.bar.put(t); self.all = true; } }
        else if let Some(id) = self.chat_active() { if !self.chats[&id].off { self.chat_text(&id, t); } }
        else if let Some(h) = self.panel_active() { self.panel_text(&h, t); }
        else if let Some(k) = self.asking() { self.pilot_text(&k, t); }
        else if let Some(id) = self.web_active() { if self.page_blocked(&id) { return; } self.web.say(&id, "type", json!({ "text": t })); }
        else if let Some((id, v)) = self.active_tv() { { let mut s = v.screen.lock(); s.to_bottom(); s.typing(t.as_bytes()); } self.send(&id, t.as_bytes()); self.caret(); }
    }
    /// The field to look for something in has the keyboard.
    pub fn finding(&self) -> bool { self.find.as_ref().is_some_and(|f| !f.field.off.get()) }
    fn leave_bar(&mut self) { if let Some(b) = self.bar.take() { if let Some(p) = self.web.pages.get_mut(&b) { p.bar = Field { text: if web::is_blank(&p.url) { String::new() } else { p.url.clone() }, ..Default::default() }; } self.all = true; } }
    fn refind(&mut self) { if self.chat_seek(0) { return; } if let Some((t, x)) = self.find.as_ref().filter(|f| self.web.pages.contains_key(&f.tab)).map(|f| (f.tab.clone(), f.field.text.clone())) { if let Some(p) = self.web.pages.get_mut(&t) { p.found = None; } self.all = true; return self.web.say(&t, "find", json!({ "text": x })); }
        if let Some(v) = self.find.as_ref().and_then(|f| term::get(&f.tab)) { v.screen.lock().term.selection = None; } self.seek(true); }
    pub fn pasted(&mut self, to: &str, t: &str) {
        let t = &*crate::veil::unveil(t);
        if self.dialog.is_some() || self.sheet.is_some() || (self.finding() || self.past.is_some() || self.bar.is_some() || self.asking().is_some() || self.shelf.typing != 0) && to.is_empty() { let lines = self.asking().is_some(); let t: String = t.replace("\r\n", "\n").chars().filter(|c| !c.is_control() || lines && *c == '\n').collect(); return self.typed_text(&t); }
        if let Some(id) = to.strip_prefix("chatfiles:") { return self.chat_files(id, t); }
        if let Some(id) = to.strip_prefix("chatpic:") { self.chat_files(id, t); let _ = std::fs::remove_file(t); return; }
        if let Some(id) = to.strip_prefix("chat:") { return self.chat_paste(id, t); }
        if let Some(h) = to.strip_prefix("panel:") { return self.panel_text(h, t); }
        if let Some(id) = to.strip_prefix("termpic:") { return self.pasted_pic(id, t); }
        if let Some(id) = to.strip_prefix("page:") { return self.web.say(id, "type", json!({ "text": t })); }
        let Some(v) = term::get(to) else { return };
        let b = v.screen.lock().mode().contains(TermMode::BRACKETED_PASTE); if b { v.screen.lock().pasted.add(t); }
        let t = t.replace("\r\n", "\r").replace('\n', "\r");
        { let mut s = v.screen.lock(); s.to_bottom(); s.typing(t.as_bytes()); }
        self.send(to, if b { format!("\x1b[200~{}\x1b[201~", t.replace('\x1b', "")) } else { t }.as_bytes());
        self.caret();
    }
    /// The keys of a shortcut now.
    pub fn bound(&self, name: &str) -> Value {
        // What the complete app gave these before, and saved, is another action's now.
        let old = |s: &Value| match name { "nextWorkspace" => s["key"] == "PageDown", "prevWorkspace" => s["key"] == "PageUp", _ => false } && s["ctrl"] == true && s["shift"] == true && s["alt"] != true && s["meta"] != true;
        let s = &self.set["shortcuts"][name]; if s.is_object() && !old(s) { s.clone() } else { keys::standard(name).unwrap_or_default() } }
    pub fn is_key(&self, e: &KeyEvent, name: &str) -> bool {
        keys::is(e, self.mods, &self.bound(name))
    }
    pub fn key(&mut self, e: &KeyEvent) {
        if e.state != ElementState::Pressed { if self.sheet.is_some() { return; } if let Some(id) = self.web_active() { let m = self.mods; self.web.key(&id, e, m); } return; }
        let m = self.mods; if self.spot.is_some_and(|s| !s.off) { self.caret(); }
        if self.numbers.is_some() && self.number_key(e) { return; } if self.turning.is_some() { return self.turn_key(e); }
        if self.menu.is_some() { return self.menu_key(e); }
        // The quit shortcut twice: yes.
        if self.dialog.as_ref().is_some_and(|d| d.act == Act::Quit) && self.is_key(e, "quitApp") { return self.answer(); }
        if self.dialog.is_some() { return self.ask_key(e, m); }
        if self.sheet.is_some() {
            self.untip();
            if self.is_key(e, "quitApp") && !self.sheet.as_ref().is_some_and(|s| s.grabs()) { return self.act(Act::Quit, false); }
            if let Some(t) = e.text.as_ref().filter(|t| !m.control_key() && !m.super_key() && !m.alt_key() && self.sheet.as_ref().is_some_and(|s| s.wakes(t))) { self.typed_text(&t.clone()); return self.shows(); }
            // Left alone, its field does nothing with Enter either.
            let was = self.typing().map(|f| (f as *const Field as usize, f.off.get())); if e.logical_key == Key::Named(NamedKey::Enter) && was.is_some_and(|w| w.1) && !self.sheet.as_ref().is_some_and(|s| s.listing()) { return; }
            self.sheet(|s, a| s.key(a, e, m)); if let Some(f) = self.typing() { if was.map(|w| w.0) != Some(f as *const Field as usize) { f.off.set(false); } } return;
        }
        if self.filled.is_some() && e.logical_key == Key::Named(NamedKey::Escape) { return self.unfill(true); }
        if self.beside_key(e, m) { return self.untip(); }
        if let Some((name, _, _)) = crate::SHORTCUTS.iter().find(|s| self.is_key(e, s.0)) { if self.shortcut(name) { return; } }
        if m.control_key() && !m.alt_key() && !m.super_key() && matches!(&e.logical_key, Key::Character(c) if c == ",") { return self.settings_page(None); }
        if let (Key::Named(NamedKey::Tab), true, false) = (&e.logical_key, m.control_key(), m.alt_key()) { let d = if m.shift_key() { -1 } else { 1 }; return if self.by_use() { self.used(d, true) } else { self.next_tab(d) }; }
        self.untip();
        if self.shelf.typing != 0 { return self.shelf_key(e); }
        if self.asking().is_none() && self.web_key(e) { return; }
        if let Some(d) = &mut self.past {
            match &e.logical_key { Key::Named(NamedKey::Escape) => { self.past = None; self.all = true; } Key::Named(NamedKey::Enter) => if let Some(i) = d.list.first().copied().filter(|_| !d.field.text.is_empty()) { self.on_past(Past::Row(i)); }, _ => { d.field.key(e, m); self.search_past(); } }
            return;
        }
        if let Some(b) = self.bar.clone() {
            match &e.logical_key {
                Key::Named(NamedKey::Escape) => { self.leave_bar(); self.web_at = b; }
                Key::Named(NamedKey::Enter) => { let u = self.web.page(&b).and_then(|p| web::address(&p.bar.text, &self.set)); if let Some(u) = u { self.navigate(&b, &u); } }
                _ => { if let Some(p) = self.web.pages.get_mut(&b) { p.bar.key(e, m); } self.all = true; }
            }
            return;
        }
        if self.finding() {
            match &e.logical_key { Key::Named(NamedKey::Escape) => { self.chat_unfind(); if let Some(f) = self.find.take() { self.web.say(&f.tab, "find", json!({})); self.sought_is(&f.tab, &f.field.text); } self.all = true; } Key::Named(NamedKey::Enter) => if self.active_tv().is_some_and(|(_, v)| v.screen.lock().reads()) { if let Some(f) = self.find.take() { self.sought_is(&f.tab, &f.field.text); } self.all = true; } else { self.seek(!m.shift_key()) }, _ => { let f = &mut self.find.as_mut().unwrap().field; let was = f.text.clone(); f.key(e, m); if f.text != was { self.refind(); } self.all = true; } }
            return;
        }
        if let Some(k) = self.asking() { return self.pilot_keys(&k, e); }
        if let Some(id) = self.web_active() {
            if e.logical_key == Key::Named(NamedKey::Escape) && self.asks_open(&id) { return self.pilot_shut(&id); } if self.page_blocked(&id) { return; }
            if self.clips() && m.control_key() && !m.alt_key() { match &e.logical_key { Key::Character(c) if c.eq_ignore_ascii_case("v") => return self.web_clip(&id, "paste"), Key::Character(c) if c == "x" => return self.web_clip(&id, "cut"), Key::Character(c) if c == "c" => self.web.say(&id, "take", json!({})), _ => {} } }
            return self.web.key(&id, e, m);
        }
        if e.logical_key == Key::Named(NamedKey::Escape) && self.unpick() { return; }
        if self.read_key(e) { return; }
        if let Some(h) = self.panel_active() { return self.panel_key(&h, e, m); }
        if let Some(id) = self.chat_active() { return self.chat_key(&id, e); }
        let Some((id, v)) = self.active_tv() else { return };
        let mode = {
            let mut s = v.screen.lock();
            if m == ModifiersState::SHIFT { let n = s.size.rows as i32 - 1; let d = match e.logical_key { Key::Named(NamedKey::PageUp) => n, Key::Named(NamedKey::PageDown) => -n, _ => 0 }; if d != 0 && !s.mode().contains(TermMode::ALT_SCREEN) { s.scroll(d); v.news.store(true, SeqCst); self.tick = true; return; } }
            s.mode()
        };
        let Some(b) = keys::bytes(e, m, mode) else { return };
        { let mut s = v.screen.lock(); if s.to_bottom() | s.term.selection.take().is_some() { v.news.store(true, SeqCst); self.tick = true; } s.typing(&b); }
        self.send(&id, &b);
        if matches!(b[..], [b'\r'] | [3] | [4] | [26]) { self.programs_soon(150); }
        self.caret();
    }
    pub fn shortcut(&mut self, k: &str) -> bool {
        let g = self.model.now().and_then(|w| w.focused()).map(|g| g.id.clone()).unwrap_or_default();
        let t = self.active().unwrap_or_default();
        match k {
            "newTerminal" => self.act(Act::NewTab(g), false), "closeTerminal" => if self.shut_key() {} else if !t.is_empty() { self.act(Act::CloseTab(t), false) }, "splitH" => self.split(&g, true), "splitV" => self.split(&g, false), "maximizeTab" => self.full(&g),
            "browserTab" => self.new_web(Some(&g), "", None),
            "search" => if term::get(&t).is_some() || self.web.page(&t).is_some() || self.chats.contains_key(&t) { self.act(Act::Find(t), false) } else if let Some(h) = t.strip_prefix("panel:") { self.page_does(h, "find", "", None); },
            "copy" | "paste" if self.asking().is_some() => return false, "copy" | "paste" if self.web_active().is_some() => { let t = self.web_active().unwrap(); self.web_clip(&t, if k == "copy" { "copy" } else { "paste" }); }
            "copy" if self.chat_active().is_some() => { let t = self.chat_active().unwrap(); let s = self.chats[&t].edit.sel(); let x = if s.is_empty() { self.chat_selected(&t) } else { Some(self.chats[&t].edit.text[s].to_owned()) }; if let Some(x) = x { set_clip(x, false); } }
            "paste" if self.chat_active().is_some() => paste(format!("chat:{t}"), false),
            "copy" if self.panel_active().is_some() => { let h = self.panel_active().unwrap(); self.page_does(&h, "copysel", "", None); }
            "copy" => self.copy(&t, false), "paste" => paste(if self.finding() || self.past.is_some() || self.bar.is_some() || self.shelf.typing != 0 { String::new() } else { t }, false),
            "nextTab" => self.next_tab(1), "prevTab" => self.next_tab(-1),
            "moveTabRight" | "moveTabLeft" => { let t = self.owner().unwrap_or_default(); if let Some(g) = self.model.now_mut().and_then(|w| w.holder(&t)) { let i = g.tabs.iter().position(|x| x.id == t).unwrap(); let j = if k == "moveTabRight" { i + 1 } else { i.wrapping_sub(1) }; if j < g.tabs.len() { let l = g.tabs[j].raw.get("tabGroupId").cloned(); g.tabs.swap(i, j); let j = &mut g.tabs[j].raw; match l { Some(l) => { j.insert("tabGroupId".into(), l); } None => { j.remove("tabGroupId"); } } g.settle(); } } self.all = true; self.touch(); }
            "focusLeft" => self.look_to(-1, 0), "focusRight" => self.look_to(1, 0), "focusUp" => self.look_to(0, -1), "focusDown" => self.look_to(0, 1),
            "nextWorkspace" | "prevWorkspace" => { let l: Vec<String> = self.model.shown().iter().map(|w| w.id.clone()).collect(); if let Some(i) = l.iter().position(|w| *w == self.model.active) { let n = l.len(); self.go(&l[(i + if k == "nextWorkspace" { 1 } else { n - 1 }) % n].clone()); } }
            "toggleSidebar" => self.click(Hit::Toggle, 1), "quitApp" => self.act(Act::Quit, false),
            "taskManager" => self.click(Hit::Tasks, 1), "tabSearch" => self.palette(crate::palette::Mode::Tabs), "commandPalette" => self.palette(crate::palette::Mode::Commands), "snippets" => self.palette(crate::palette::Mode::Snippets),
            "profiles" => self.open_sheet(Box::new(crate::profiles::Profiles::new())), "settings" => self.settings_page(None), "dictation" => return self.mic_toggle(), "multiSelect" => return false, "askBrowser" => return self.ask_here(),
            "streamerMode" => { let v = crate::settings::value(self, "streamer.enabled") != true; crate::settings::put(self, "streamer.enabled", json!(v)); self.say(if v { "Streamer mode on" } else { "Streamer mode off" }); }
            _ if k.starts_with("switchWs") => { let n: usize = k[8..].parse().unwrap_or(1); if let Some(id) = self.model.shown().get(n - 1).map(|w| w.id.clone()) { self.go(&id); } }
            "threads" => self.toggle_shelf(), "usageLimits" => self.open_usage(),
            "pullRequests" | "issues" => { let p = crate::pulls::Pulls::new(self, k == "issues"); self.open_sheet(Box::new(p)); }
            _ => return self.pane_key(k), // what it can't do here is left to the terminal
        }
        true
    }
    fn next_tab(&mut self, d: i32) {
        let Some(g) = self.model.now().and_then(|w| w.focused()) else { return };
        let l: Vec<&Tab> = g.tabs.iter().filter(|t| g.on_bar(t)).collect();
        if l.is_empty() { return; }
        let i = l.iter().position(|t| t.id == g.active).unwrap_or(0) as i32;
        let t = l[(i + d).rem_euclid(l.len() as i32) as usize].id.clone();
        self.focus(&t);
    }
    fn look_to(&mut self, dx: i32, dy: i32) {
        let Some(p) = self.owner().and_then(|a| self.pane(&a)).map(|p| p.rect) else { return };
        let c = |r: &Rect| (r.x + r.w / 2, r.y + r.h / 2);
        let far = |r: &Rect| { let ahead = if dx > 0 { r.x - (p.x + p.w) } else if dx < 0 { p.x - (r.x + r.w) } else if dy > 0 { r.y - (p.y + p.h) } else { p.y - (r.y + r.h) }; (ahead, if dx != 0 { (c(r).1 - c(&p).1).abs() } else { (c(r).0 - c(&p).0).abs() }) };
        let best = self.panes.iter().filter(|q| !q.float && !q.sub && far(&q.rect).0 >= 0).min_by_key(|q| far(&q.rect)).and_then(|q| q.tab.clone());
        if let Some(t) = best { self.focus(&t); }
    }

    // ── Time ──
    pub fn shown(&mut self) { if std::mem::replace(&mut self.hidden, false) { self.all = true; } }
    pub fn resized(&mut self, s: PhysicalSize<u32>) { let s = (s.width as i32, s.height as i32); if s != self.size { self.size = s; self.grown = true; #[cfg(test)] self.reshape(); } }
    /// Take note of what changed in the visible terminals. True when there is something to paint.
    pub fn gather(&mut self) -> bool {
        self.try_colour(); self.say_next();
        let tick = std::mem::take(&mut self.tick); let moves = self.motion.moves && tick; let spin = tick && !moves && (!self.spins.is_empty() || self.sweep.is_some());
        let on = if self.focused { self.web_active().filter(|i| !self.web.page(i).is_some_and(|p| p.direct && p.failed.is_some())) } else { None }; if let Some(id) = on.as_ref().filter(|i| self.web.typed(i)) { let l = self.page_keys(id); self.web.keys(id, l); } self.web.focus(on.as_deref());
        let asked = self.motion.roll || self.beams || self.all || self.near || self.top || self.again; let mut any = spin || asked || self.web_news() || self.chat_news();
        for p in &mut self.panes { if let Some(v) = &p.tv { if v.news.load(SeqCst) && !v.redraws() && v.news.swap(false, SeqCst) { let mut s = v.screen.lock(); s.damage(&mut p.rows); if s.late() { self.save_at.get_or_insert(Instant::now() + Duration::from_millis(150)); v.news.store(true, SeqCst); } } any |= !v.redraws() && p.rows.contains(&true); } } // (a blinking cursor marks its row, too)
        // What goes on behind a sheet, dim and blurred, is not worth every frame.
        if any && !asked && self.covers() { any = false; }
        self.motion.only = !any && moves; any || moves
    }
    /// What is new behind a sheet waits: a moment, and until what scrolls in the sheet rests.
    fn covers(&self) -> bool { self.motion.behind.frost && (self.motion.glide.is_some() || self.motion.quiet.is_some() || self.motion.behind.at.is_some_and(|t| t.elapsed() < Duration::from_millis(250))) }
    /// Something in a pane is new.
    pub fn news(&self) -> bool { !self.covers() && (self.web_news() || self.chat_news() || self.panes.iter().any(|p| p.rows.contains(&true))) }
    fn web_news(&self) -> bool { self.panes.iter().filter_map(|p| p.tab.as_ref()).any(|t| self.web.page(t).is_some_and(|p| !p.news.is_empty()) || self.docks.contains_key(t) && self.web.page(&web::tools(t)).is_some_and(|p| !p.news.is_empty())) }
    fn chat_news(&self) -> bool { self.chats.values().any(|c| c.visible && c.news) }
    pub fn pending(&self) -> bool { self.web_news() || self.chat_news() || self.panes.iter().any(|p| p.rows.contains(&true) || p.tv.as_ref().is_some_and(|v| v.news.load(SeqCst))) }
    /// What runs in a terminal draws itself again for its new size: the window waits for that, a moment at most, rather than show it half done.
    pub fn redrawing(&self) -> bool { self.hold.is_none() && self.panes.iter().any(|p| p.tv.as_ref().is_some_and(|v| v.redraws())) }
    pub fn due(&self) -> bool { self.motion.roll || self.tugs || self.grown || self.beams || self.all || self.near || self.top || self.tick }
    /// What turns goes on turning, by itself, while nothing is over it.
    pub fn spins_tick(&mut self, now: Instant) -> Option<Instant> {
        if self.spins.is_empty() && self.sweep.is_none() || self.menu.is_some() || self.dialog.is_some() || self.sheet.is_some() || self.tip.is_some() { return None; }
        if self.spin_at <= now { self.spin_at = now + Duration::from_millis(66); self.tick = true; } Some(self.spin_at)
    }
    pub fn blinks(&self) -> bool { self.focused && self.typed.elapsed() < Duration::from_secs(300) && (self.spot.is_some_and(|s| !s.off) && self.hand.is_none() || self.sheet.is_none() && self.dialog.is_none() && self.look.blink && self.shelf.typing == 0) && (self.spot.is_some_and(|s| !s.off) || self.chat_active().is_some_and(|c| !self.chats[&c].off) || self.panel_types() || self.active_tv().is_some_and(|(_, v)| v.screen.lock().cursor_blinks())) }
    pub fn blink(&mut self) {
        (self.blink_on, self.caret_at) = (!self.blink_on, Instant::now()); if self.spot.is_some_and(|s| !s.off) { self.beams = true; return; }
        let Some(a) = self.active() else { return }; if a.starts_with("panel:") { self.all = true; } if let Some(c) = self.chats.get_mut(&a) { c.news = true; }
        if let Some(p) = self.panes.iter_mut().find(|p| p.tab.as_ref() == Some(&a)) { if let Some(v) = &p.tv { let s = v.screen.lock(); p.rows.resize(s.size.rows, false); if let Some(r) = s.cursor_row() { p.rows[r] = true; } } }
    }
    /// While a page's own window has the keyboard, nobody says when another program gets it.
    pub fn keys_tick(&mut self, now: Instant) -> Option<Instant> {
        // A browser of the user's may take it by itself.
        if cfg!(windows) && self.web.alien && self.web.pages.values().any(|p| p.direct) { if self.keys_at <= now { self.keys_at = now + Duration::from_millis(500); if self.web.slots.typing().is_some() { self.web.slots.untype(); } } return Some(self.keys_at); }
        if !cfg!(windows) || !self.focused || !self.web.pages.values().any(|p| p.direct && p.focused()) { return None; } if self.keys_at > now { return Some(self.keys_at); } self.keys_at = now + Duration::from_millis(700);
        if self.web.slots.typing().is_none() && self.window.as_ref().is_some_and(|w| !w.has_focus()) { if std::mem::replace(&mut self.keys_gone, true) { self.keys_gone = false; self.focus_window(false); } } else { self.keys_gone = false; } Some(self.keys_at)
    }
    pub fn focus_window(&mut self, on: bool) {
        self.focused = on; self.all = true; self.shows();
        if on { self.look_again(); } else { self.mods = ModifiersState::empty(); self.turned(false); }
        if let Some((id, v)) = self.active_tv() { if v.screen.lock().mode().contains(TermMode::FOCUS_IN_OUT) { self.send(&id, if on { b"\x1b[I" } else { b"\x1b[O" }); } }
    }
    /// Something dragged in from another program (the window doesn't hear the mouse meanwhile).
    #[cfg(any(windows, target_os = "linux"))]
    pub fn dragged_in(&mut self, d: crate::droptarget::Drag) {
        use crate::droptarget::{Drag as In, TAKES}; use std::sync::atomic::Ordering::SeqCst;
        match d {
            In::Over(text, x, y) => { self.mouse = (x, y); let row = if text { Hit::None } else { Some(self.at(x, y)).filter(|h| matches!(h, Hit::Shelf(crate::shelf::On::Card(_)))).unwrap_or(Hit::None) }; if row != self.hover { self.hover = row; self.all = true; } self.files_over = !text; self.text_over = text; self.drop_light(); TAKES.store(!text || self.text_place().is_some(), SeqCst); }
            In::Gone => { (self.files_over, self.text_over) = (false, false); self.drop_light(); }
            In::Files(l, x, y) => { self.mouse = (x, y); (self.files_over, self.text_over) = (false, false); self.drop_light(); self.drops = l; self.drop_by = Some(Instant::now()); self.drops(Instant::now()); }
            In::Text(t, x, y) => { self.mouse = (x, y); (self.files_over, self.text_over) = (false, false); let to = self.text_place(); self.drop_light(); if let Some(to) = to { self.text_dropped(&to, &t); } }
        }
    }
    /// Where dragged text would go: a chat's composer, or a terminal.
    pub fn text_place(&self) -> Option<String> {
        if self.dialog.is_some() || self.sheet.is_some() { return None; }
        match self.at(self.mouse.0, self.mouse.1) { Hit::Chat(id, crate::chat::On::Input) => Some(id), Hit::Term(t) => Some(t), _ => None }
    }
    /// Text goes in where it was dropped, like something pasted. It never submits: in a shell that takes line breaks for Enter they become spaces.
    pub fn text_dropped(&mut self, to: &str, t: &str) {
        self.focus(to); if self.is_chat(to) { return self.chat_text_dropped(to, t); }
        let Some(v) = term::get(to) else { return }; let mut t = t.trim_end().to_owned(); if !v.screen.lock().mode().contains(TermMode::BRACKETED_PASTE) { t = one_line(&t); } if !t.is_empty() { self.pasted(to, &t); }
    }
    pub fn drop_light(&mut self) {
        self.attach_light();
        let to = if self.text_over { self.text_place().filter(|t| self.is_chat(t)) } else if self.files_over || matches!(self.drag, Some(Drag::Thread(_, true))) { match self.at(self.mouse.0, self.mouse.1) { Hit::Chat(id, _) => Some(id), _ if self.files_over && self.aside().is_none() => self.active().filter(|a| self.is_chat(a)), _ => None } } else { None };
        if to != self.drop_on { let was = std::mem::replace(&mut self.drop_on, to.clone()); for id in [was, to].into_iter().flatten() { if let Some(c) = self.chats.get_mut(&id) { c.news = true; } } }
    }
    pub fn dropped(&mut self, p: std::path::PathBuf) { self.files_over = false; self.drop_light(); self.drops.push(p); self.drop_by = Some(Instant::now() + Duration::from_millis(80)); }
}
/// Lines run together, as a shell without bracketed paste would take each break for Enter.
fn one_line(t: &str) -> String { let mut o = String::new(); for l in t.split(['\r', '\n']) { let l = if o.is_empty() { l.trim_end_matches([' ', '\t']) } else { l.trim() }; if l.is_empty() { continue; } if !o.is_empty() { o.push(' '); } o += l; } o }
#[test] fn lines() { assert_eq!((one_line("ls  \r\n  -l\n\nx"), one_line(" a b")), ("ls -l x".into(), " a b".into())); }
pub fn tell_paste(to: String, t: String) { crate::tell(Ev::Pasted(to, t)); }
fn seen() -> Option<SystemTime> { std::fs::metadata(config::state_path()).ok()?.modified().ok() }

// ── Clipboard: on its own thread, as another program may be slow to hand it over ──
static CLIP: std::sync::Mutex<Option<arboard::Clipboard>> = std::sync::Mutex::new(None); // kept: it serves what was copied
pub fn clip<R: Send + 'static>(f: impl FnOnce(&mut arboard::Clipboard) -> R + Send + 'static) { std::thread::spawn(move || { let mut c = CLIP.lock().unwrap(); if c.is_none() { *c = arboard::Clipboard::new().ok(); } if let Some(c) = c.as_mut() { f(c); } }); }
#[cfg(target_os = "linux")]
fn kind(primary: bool) -> arboard::LinuxClipboardKind { if primary { arboard::LinuxClipboardKind::Primary } else { arboard::LinuxClipboardKind::Clipboard } }
#[cfg(target_os = "linux")]
pub fn set_clip(t: String, primary: bool) { use arboard::SetExtLinux; let t = crate::veil::clean(&t, false); if !primary { crate::marks::copied(&t); crate::glass::copied(&t); } clip(move |c| c.set().clipboard(kind(primary)).text(t)); }
/// The file itself, as a file manager copies it.
pub fn clip_file(p: String) { clip(move |c| c.set().file_list(&[p])); }
pub fn clip_pic(p: crate::pics::Pic) { clip(move |c| c.set_image(arboard::ImageData { width: p.w as usize, height: p.h as usize, bytes: p.px.into() })); }
#[cfg(target_os = "linux")]
pub fn paste(to: String, primary: bool) { if let Some(id) = to.strip_prefix("chat:").filter(|_| !primary) { return crate::chatmenu::paste_chat(id.into()); } if !primary && term::get(&to).is_some() { return crate::chatmenu::paste_term(to); } use arboard::GetExtLinux; clip(move |c| if let Ok(t) = c.get().clipboard(kind(primary)).text() { PROXY.get().map(|p| p.send_event(Ev::Pasted(to, t))); }); }
// Only Linux has a second clipboard, for what is selected.
#[cfg(not(target_os = "linux"))]
pub fn set_clip(t: String, primary: bool) { let t = crate::veil::clean(&t, false); if !primary { crate::marks::copied(&t); crate::glass::copied(&t); } if !primary { clip(move |c| c.set_text(t)); } }
#[cfg(not(target_os = "linux"))]
pub fn paste(to: String, primary: bool) { if let Some(id) = to.strip_prefix("chat:").filter(|_| !primary) { return crate::chatmenu::paste_chat(id.into()); } if !primary && term::get(&to).is_some() { return crate::chatmenu::paste_term(to); } if !primary { clip(move |c| if let Ok(t) = c.get_text() { PROXY.get().map(|p| p.send_event(Ev::Pasted(to, t))); }); } }
/// A path the way a terminal's shell takes it.
pub fn quoted(p: &str, shell: &str, always: bool) -> String {
    let wsl = cfg!(windows) && shell.starts_with("wsl:");
    let p = if wsl && p.as_bytes().get(1) == Some(&b':') { format!("/mnt/{}/{}", p[..1].to_lowercase(), p[2..].trim_start_matches(['\\', '/']).replace('\\', "/")) } else { p.to_owned() };
    if !always && p.chars().all(|c| c.is_alphanumeric() || "/._-+@%:,=".contains(c)) { return p; }
    if shell == "cmd" { return format!("\"{p}\""); }
    format!("'{}'", p.replace('\'', if cfg!(windows) && !wsl && shell != "git-bash" { "''" } else { "'\\''" }))
}
fn open_link(l: &str) {
    if !["https://", "http://", "mailto:", "file://"].iter().any(|p| l.starts_with(p)) { return; }
    tv_core::files::open(l);
}
/// Programs agents start in terminals of their own: they are started by them, not when the terminal is first seen.
pub static RUNS: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
/// What a terminal that comes back had said: told to it before its shell starts.
pub static AGAIN: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
pub const PLUS: u32 = 0xe13d; pub const GLOBE: u32 = 0xe0e8; pub const SPLIT_H: u32 = 0xe098; pub const SPLIT_V: u32 = 0xe439; pub const FULL: u32 = 0xe112; pub const SMALL: u32 = 0xe11a; pub const DOTS: u32 = 0xe0b7; pub const CLOSE: u32 = 0xe1b2; pub const PENCIL: u32 = 0xe1f9; pub const COPY: u32 = 0xe09e; pub const PASTE: u32 = 0xe086; pub const WARN: u32 = 0xe077; pub const CHAT: u32 = 0xe116;
pub const OUT: u32 = 0xe0b9; pub const LINK: u32 = 0xe102; pub const IMAGE: u32 = 0xe0f6; pub const RELOAD: u32 = 0xe149; pub const CODE: u32 = 0xe093; pub const HISTORY: u32 = 0xe1f5; pub const CHECK: u32 = 0xe06c;
pub const TERMINAL: u32 = 0xe20a; pub const SEARCH: u32 = 0xe151; pub const TRASH: u32 = 0xe18e;

#[cfg(test)]
mod tests {
    use super::*;
    /// A minimized window has no size on Windows, and one being dragged small passes through every other.
    /// What the graphics card is told to draw is what the canvas paints itself, but for rounding.
    #[track_caller] fn against(a: &mut App, bench: &mut crate::deck::Bench, how: &str, f: impl Fn(&mut App, &mut Vec<u32>)) {
        let n = (a.size.0 * a.size.1) as usize; let mut px = vec![0; n]; f(a, &mut px);
        a.fonts.deck = Some(Box::new(crate::deck::Deck::new(a.size))); a.motion.behind = Default::default(); a.motion.show = Default::default(); let mut none = vec![]; f(a, &mut none);
        let mut d = a.fonts.deck.take().unwrap(); bench.run(&mut d); a.motion.behind = Default::default(); a.motion.show = Default::default();
        let far = |p: u32, q: u32| [16, 8, 0].iter().map(|s| ((p >> s & 255) as i32 - (q >> s & 255) as i32).abs()).max().unwrap();
        let bad: Vec<usize> = (0..n).filter(|i| far(px[*i], bench.px[*i]) > 4).collect(); if bad.len() < 4 { return; }
        let w = a.size.0 as usize; let b = bad.iter().fold((9999, 9999, 0, 0), |b, i| (b.0.min(i % w), b.1.min(i / w), b.2.max(i % w), b.3.max(i / w)));
        let dir = std::env::temp_dir(); for (name, l) in [("cpu", &px), ("card", &bench.px)] { image::RgbImage::from_fn(w as u32, a.size.1 as u32, |x, y| { let c = l[y as usize * w + x as usize]; image::Rgb([(c >> 16) as u8, (c >> 8) as u8, c as u8]) }).save(dir.join(format!("tv-{name}.png"))).unwrap(); }
        panic!("{how}: {} of {n} differ in {b:?}, the first by {}, scale {}", bad.len(), far(px[bad[0]], bench.px[bad[0]]), a.scale);
    }
    #[track_caller] fn sizes(a: &mut App) {
        for (w, h) in [(0, 0), (1, 1), (1, 600), (1000, 1), (37, 20), (160, 40), (300, 100), (700, 500), (1000, 600)] {
            for k in [2.0, 1.25, 1.0] {
                a.scale = k; a.measure(); a.resized(PhysicalSize::new(w, h)); a.layout();
                if w > 0 && h > 0 { let mut px = vec![0; (w * h) as usize]; a.all = true; a.gather(); a.present(&mut px, 0); a.near = true; a.present(&mut px, 1); a.top = true; a.present(&mut px, 1); }
                if (w, h) == (1000, 600) && k < 2.0 || (w, h) == (300, 100) { let mut b = crate::deck::Bench::new((w as i32, h as i32));
                    against(a, &mut b, "all", |a, px| { a.all = true; a.gather(); a.present(px, 0); });
                    against(a, &mut b, "parts", |a, px| { a.all = true; a.gather(); a.present(px, 0); a.near = true; a.present(px, 1); a.top = true; a.present(px, 1); }); }
            }
        }
    }
    /// Scrolling, a hover that fades, a dialog that comes and goes: with the card, each picture ends as one that is painted anew.
    /// The menu for a new tab offers the agents that are installed, also when that is only found out while it is open.
    #[test] fn keeps_a_terminal() {
        config::ensure_dirs(); let mut a = App::new(); a.model = Default::default(); a.add_ws(None, None); a.add_ws(None, None); let ws = a.model.active.clone(); let one = a.model.now().unwrap().active.clone(); let tabs = |a: &App| a.model.ws.iter().find(|w| w.id == ws).unwrap().tabs().iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        a.act(Act::CloseTab(one.clone()), true); assert_eq!(tabs(&a), [one.clone()]); a.act(Act::CloseMany(vec![one.clone()]), false); assert!(a.dialog.is_none()); assert_eq!(tabs(&a), [one.clone()]);
        // A page doesn't count: the terminal beside it stays.
        a.add_tab(None); let page = a.model.now().unwrap().active.clone(); a.model.now_mut().unwrap().holder(&page).unwrap().tabs[1].set("type", json!("browser")); assert!(a.stays(&one) && !a.stays(&page)); a.act(Act::CloseTab(one.clone()), true); assert_eq!(tabs(&a).len(), 2);
        let other = a.model.ws[0].id.clone(); a.away(&one, &other); assert_eq!(tabs(&a).len(), 2);
        // Of several, the one in use stays.
        a.add_tab(None); let two = a.model.now().unwrap().active.clone(); assert!(!a.stays(&one)); let all = tabs(&a); a.act(Act::CloseMany(all), true); assert_eq!(tabs(&a), [two.clone()]);
        // A shell that ends makes room for a new one, but not for ever.
        a.exited(&two, "0"); let l = tabs(&a); assert!(l.len() == 1 && l[0] != two && a.model.ws.len() == 2); for _ in 0..9 { let t = tabs(&a)[0].clone(); a.exited(&t, "1"); } let t = tabs(&a); a.exited(&t[0], "1"); assert_eq!(tabs(&a), t);
        a.act(Act::CloseWs(ws.clone()), true); assert_eq!(a.model.ws.len(), 1);
    }
    /// What is typed goes to a field only while that was clicked last.
    #[test] fn fields_let_go() {
        tv_core::config::ensure_dirs(); let mut a = App::new(); a.size = (1100, 700); a.scale = 1.0; let mut px = vec![0u32; 1100 * 700];
        let show = |a: &mut App, px: &mut Vec<u32>| { a.all = true; a.gather(); a.present(px, 0); }; let click = |a: &mut App, x: i32, y: i32| { a.mouse_at(x, y); a.hover = a.at(x, y); a.press(MouseButton::Left, ElementState::Pressed); a.press(MouseButton::Left, ElementState::Released); };
        a.settings_page(Some("appearance")); show(&mut a, &mut px); let text = |a: &mut App| a.typing().map(|f| (f.text.clone(), f.off.get())).unwrap(); let say = |a: &mut App, t: &str| a.typed_text(t);
        let s = a.spot.expect("the search is there"); let (x, y) = (s.r.x + 20, s.r.y + s.r.h / 2); click(&mut a, x, y); say(&mut a, "zq"); show(&mut a, &mut px); assert_eq!(text(&mut a), ("zq".into(), false));
        click(&mut a, 700, 60); assert_eq!(text(&mut a), ("zq".into(), true)); say(&mut a, "no"); show(&mut a, &mut px); assert_eq!(text(&mut a), ("zq".into(), true)); assert!(!a.blinks());
        click(&mut a, x, y); say(&mut a, "r"); assert!(!text(&mut a).1); assert!(text(&mut a).0.contains('r'));
        // A slash brings it back to the search from anywhere, and is not written there; in another field it is a letter like others.
        click(&mut a, 700, 60); assert!(text(&mut a).1); say(&mut a, "/"); assert_eq!(text(&mut a), ("zqr".into(), false)); say(&mut a, "s"); assert_eq!(text(&mut a).0, "zqrs"); say(&mut a, "/"); assert_eq!(text(&mut a).0, "zqrs/");
        a.settings_page(Some("general")); show(&mut a, &mut px); say(&mut a, "/"); assert_eq!(a.typing().map_or(String::new(), |f| f.text.clone()), ""); say(&mut a, "x"); assert_eq!(text(&mut a), ("x".into(), false));
        // One that opens anew has the keyboard at once.
        a.sheet = None; a.ask_line(crate::ask::Dialog::line("Name", "one", Act::Quit)); show(&mut a, &mut px); say(&mut a, "two"); assert_eq!(text(&mut a).0, "two");
    }
    /// The empty part of the workspaces' bar has a menu that changes how it looks.
    #[test] fn sidebar_menu() {
        tv_core::config::ensure_dirs(); let mut a = App::new(); a.size = (1100, 700); a.scale = 1.0; a.side = true; a.layout(); let mut px = vec![0u32; 1100 * 700]; a.all = true; a.gather(); a.present(&mut px, 0);
        let right = |a: &mut App, x: i32, y: i32| { a.menu = None; a.mouse = (x, y); a.press(MouseButton::Right, ElementState::Pressed); a.press(MouseButton::Right, ElementState::Released); a.menu.as_ref().map(|m| m.items.iter().map(|i| i.label.to_string()).collect::<Vec<_>>()).unwrap_or_default() };
        let l = right(&mut a, 60, 560); assert_eq!(l[..3], ["Default", "Expand on hover", "Hidden (toggle button)"]); a.menu = None; a.act(Act::Set("sidebarMode", "hover"), false); assert!(!a.side); a.peek = true; a.all = true; a.gather(); a.present(&mut px, 0); assert_eq!(right(&mut a, 60, 560).len(), l.len()); a.peek = false; a.act(Act::Set("sidebarMode", "normal"), false); a.all = true; a.gather(); a.present(&mut px, 0); right(&mut a, 60, 560); assert!(a.menu.as_ref().unwrap().items.iter().all(|i| i.icon != 0 || i.check.is_some()));
        a.menu = None; a.act(Act::Set("sidebarMode", "hidden"), false); assert!(!a.side && a.set["sidebarMode"] == "hidden" && a.side_px() == 0); a.act(Act::Set("sidebarMode", "normal"), false); assert!(a.side);
        let was = crate::settings::value(&a, "showWsProcs") == true; a.act(Act::Set("showWsProcs", ""), false); assert_eq!(crate::settings::value(&a, "showWsProcs") == true, !was); a.act(Act::Set("showWsProcs", ""), false);
    }
    #[test] fn offers_installed_agents() {
        let mut a = App::new(); let names = |a: &App| { let m = a.menu.as_ref().unwrap(); m.items.iter().find(|i| i.label == "Chat").unwrap().sub.iter().map(|i| i.label.to_string()).collect::<Vec<_>>() };
        let here = |l: &[&str]| Some(crate::models::AGENTS.iter().map(|b| (b.2.to_owned(), l.contains(&b.2).then(|| format!("/bin/{}", b.2)))).collect());
        a.agents.looks = Some(Instant::now()); a.open_menu(&Hit::Plus("g".into())); assert_eq!(names(&a), ["Looking for agents…"]);
        a.agents.found = here(&["claude", "aider"]); a.agents_known(); assert_eq!(names(&a), ["Claude Code", "Aider"]);
        a.agents.found = here(&[]); a.agents_known(); assert_eq!(names(&a), ["No agent CLI found on PATH"]);
        a.agents.found = here(&["codex"]); a.open_menu(&Hit::Plus("g".into())); assert_eq!(names(&a), ["Codex"]);
    }
    #[test]
    fn card_moves() {
        config::ensure_dirs(); let mut a = App::new(); a.size = (1200, 800); a.scale = 1.25; a.measure(); a.resized(PhysicalSize::new(1200, 800)); a.layout(); a.motion.on = true;
        let mut bench = crate::deck::Bench::new(a.size); a.fonts.deck = Some(Box::new(crate::deck::Deck::new(a.size)));
        let frame = |a: &mut App, b: &mut crate::deck::Bench, age: u8| { a.gather(); a.present(&mut [], age); let mut d = a.fonts.deck.take().unwrap(); let shifts = d.ops.iter().filter(|o| matches!(o, crate::deck::Op::Shift(..))).count(); b.run(&mut d); a.fonts.deck = Some(d); shifts };
        // The same, on a new card, without what moves.
        #[track_caller] fn same(a: &mut App, b: &crate::deck::Bench, what: &str) {
            let mut new = crate::deck::Bench::new(a.size); let old = a.fonts.deck.replace(Box::new(crate::deck::Deck::new(a.size))); let (show, behind, all) = (std::mem::take(&mut a.motion.show), std::mem::take(&mut a.motion.behind), a.all); a.all = true; a.gather(); a.present(&mut [], 0);
            let mut d = a.fonts.deck.take().unwrap(); new.run(&mut d); a.fonts.deck = old; (a.motion.show, a.motion.behind, a.all) = (show, behind, all); let w = a.size.0 as usize;
            let bad: Vec<(usize, usize)> = b.px.iter().zip(&new.px).enumerate().filter(|p| p.1.0 != p.1.1).map(|p| (p.0 % w, p.0 / w)).collect(); assert!(bad.len() < 3, "{what}: {} pixels, {:?}", bad.len(), bad.iter().fold((9999, 9999, 0, 0), |b, p| (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1))));
        }
        a.all = true; frame(&mut a, &mut bench, 0); same(&mut a, &bench, "at first");
        a.settings_page(Some("appearance")); let mut mid = 0; let start = Instant::now(); let first = bench.px.clone(); let mut last = first.clone(); let mut loops = 0;
        while start.elapsed() < Duration::from_millis(260) || loops < 4 { a.atop(); frame(&mut a, &mut bench, 1); loops += 1; if bench.px != last { mid += 1; } last = bench.px.clone(); std::thread::sleep(Duration::from_millis(8)); }
        assert!(mid > 0, "it opens in {mid} steps, {loops} rounds, {:?}, sheet {}, fade {}", start.elapsed(), a.sheet.is_some(), a.motion.show.fade.is_some()); a.rehover(); a.atop(); frame(&mut a, &mut bench, 1); same(&mut a, &bench, "opened");
        // Two fingers in it.
        a.mouse = (800, 500); a.rehover(); a.atop(); frame(&mut a, &mut bench, 1); let mut moved = 0;
        for i in 0..30 { a.scrolled(MouseScrollDelta::LineDelta(0.0, if i < 20 { -0.2 } else { 0.15 }), false); a.settle_even(); moved += frame(&mut a, &mut bench, 1); if a.motion.show.fade.is_none() { same(&mut a, &bench, &format!("scrolled {i}")); } }
        assert!(moved > 10, "{moved} moved"); a.motion.quiet = None; a.rehover();
        // The mouse on something, and off it: it is there at once, and fades away.
        let r = a.hits.iter().rev().find(|h| matches!(h.1, Hit::Sheet(_)) && h.0.h < 60 && h.0.w > 20 && h.0.y > 100).unwrap().0; let mut steps = 0;
        a.moved(PhysicalPosition::new((r.x + r.w / 2) as f64, (r.y + r.h / 2) as f64)); frame(&mut a, &mut bench, 1); std::thread::sleep(Duration::from_millis(200)); frame(&mut a, &mut bench, 1); a.moved(PhysicalPosition::new(3.0, 3.0));
        let start = Instant::now(); last = bench.px.clone(); while start.elapsed() < Duration::from_millis(230) { frame(&mut a, &mut bench, 1); if bench.px != last { steps += 1; } last = bench.px.clone(); a.motion.moves = true; a.tick = true; std::thread::sleep(Duration::from_millis(8)); }
        assert!(steps > 0, "it fades in {steps} steps"); same(&mut a, &bench, "left");
        a.sheet = None; a.all = true; let start = Instant::now(); while start.elapsed() < Duration::from_millis(260) { frame(&mut a, &mut bench, 1); a.motion.moves = true; a.tick = true; std::thread::sleep(Duration::from_millis(8)); } a.all = true; frame(&mut a, &mut bench, 1); same(&mut a, &bench, "closed");
    }
    #[test]
    fn any_size() {
        let home = std::env::temp_dir().join(format!("tv-size-{}", std::process::id())); std::fs::create_dir_all(&home).unwrap();
        unsafe { std::env::set_var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }, &home); }
        config::ensure_dirs();
        let mut a = App::new();
        a.size = (1000, 600); a.layout();
        let g = a.model.now().unwrap().groups()[0].id.clone();
        a.act(Act::SplitRight(g.clone()), false); a.act(Act::SplitDown(g), false); a.act(Act::Quit, false);
        sizes(&mut a);
        // The task manager, as a list and as a map, with something to show.
        a.dialog = None;
        let term = a.active().unwrap();
        let list: Vec<Value> = (0..40).map(|i| json!({ "termId": if i % 3 == 0 { "gone" } else { &term }, "key": format!("k{i}"), "pid": i, "name": if i % 2 == 0 { "node" } else { "claude" }, "command": "x", "cpu": i as f64 * 0.7, "mem": 1u64 << (i % 34), "children": i % 3, "ports": [{ "port": 3000 + i, "url": "http://localhost" }], "self": i == 5 })).collect();
        { use crate::palette::Mode::*; for m in [Tabs, Threads, Commands, Snippets, History] { a.palette(m); sizes(&mut a); } }
        a.open_sheet(Box::new(crate::profiles::Profiles::new())); sizes(&mut a);
        for _ in 0..30 { config::profile_create(&json!({ "name": "A name that is far too long for its box", "avatar": "data:image/png;base64,AAAA" })); }
        a.open_sheet(Box::new(crate::profiles::Profiles::new())); a.sheet(|s, a| { s.right(a, 105, (900, 500)); true }); sizes(&mut a); a.menu = None; a.sheet = None;
        // The prompt with its icons and its colours, and a menu with another beside it; workspaces with everything.
        let w = a.model.active.clone();
        a.act(Act::FolderFor(w.clone()), false); a.answer(); a.act(Act::NewWs(None), false); let v = a.model.active.clone(); a.act(Act::Pin(false, v), false);
        for part in [1, 18] { a.act(Act::RenameWs(w.clone()), false); a.ask_press(Hit::Ask(part)); sizes(&mut a); a.ask_press(Hit::Ask(100)); a.ask_press(Hit::Ask(12)); a.answer(); }
        assert!(a.model.ws.iter().any(|x| x.id == w && x.raw["color"] == "#fab387" && x.raw["icon"]["lucide"].is_string() && x.folder().is_some()));
        a.open_menu(&Hit::Ws(w.clone())); a.menu.as_mut().unwrap().over(3); sizes(&mut a); a.menu_click(1000); assert!(a.menu.is_none() && a.model.ws.iter().any(|x| x.id == w && x.folder().is_none()));
        // Groups in the bar, one folded; a locked terminal; tabs that float; a tab and a group being dragged.
        let t0 = a.active().unwrap(); let bar = a.model.now().unwrap().focused().unwrap().id.clone();
        for _ in 0..4 { a.act(Act::NewTab(bar.clone()), false); }
        let ids: Vec<String> = a.model.now().unwrap().tabs().iter().map(|t| t.id.clone()).collect();
        a.act(Act::Join(ids[1].clone(), None), false); a.answer(); let lane = a.tab(&ids[1]).unwrap().lane().unwrap().to_owned();
        a.act(Act::Join(ids[2].clone(), Some(lane.clone())), false); a.act(Act::Lock(ids[1].clone()), false); a.focus(&ids[1]); sizes(&mut a);
        a.open_menu(&Hit::Tab(ids[3].clone())); a.menu = None; a.open_menu(&Hit::Lane(bar.clone(), lane.clone())); a.menu = None;
        a.act(Act::Lane(bar.clone(), lane.clone(), Lane::Fold), false); assert!(!ids[1..3].contains(&a.active().unwrap())); sizes(&mut a);
        a.act(Act::Float(t0.clone()), false); a.act(Act::Float(ids[4].clone()), false); assert_eq!(a.panes.iter().filter(|p| p.float).count(), 2); sizes(&mut a);
        for d in 0..11 { a.mouse = (300, 200); a.grip(&t0, d); a.moved(PhysicalPosition::new(-900.0, 900.0)); } a.release(MouseButton::Left);
        a.drop_half = a.panes.first().map(|p| (p.group.clone(), Half::Left)); sizes(&mut a);
        a.drop_here(&t0); assert!(a.model.now().unwrap().groups().len() == 2 && !a.panes.iter().any(|p| p.tab.as_ref() == Some(&t0) && p.float)); sizes(&mut a);
        a.act(Act::DockTab(ids[4].clone()), false); assert!(!a.panes.iter().any(|p| p.float)); a.act(Act::Lane(bar, lane, Lane::Shut), true); assert!(ids[1..3].iter().all(|t| a.tab(t).is_none()));
        // A picture behind them in each way, letters of another size, terminals picked together, and messages.
        let f = std::env::temp_dir().join(format!("tv-back-{}.png", std::process::id())); image::RgbaImage::from_pixel(90, 40, image::Rgba([200, 90, 9, 255])).save(&f).unwrap();
        let (t, w) = (a.active().unwrap(), a.model.active.clone()); a.zoom(&t, 3); a.pick(&t);
        for (mode, what) in [("global", File::Back), ("per-workspace", File::WsBack(w)), ("per-tab", File::TabBack(t.clone()))] { a.choose("backgroundMode", json!(mode)); a.back_file(what.clone(), &f); let area = a.pane(&t).unwrap().area; assert!(a.back_of(&t, area).is_some(), "{mode}"); sizes(&mut a); if mode == "per-tab" { a.unback(&what); assert!(a.back_of(&t, area).is_none()); } }
        std::fs::remove_file(&f).unwrap();
        use crate::toasts::{Kind as K, Toast}; for k in [K::Good, K::Bad, K::Warn, K::Info, K::Busy] { a.toast(Toast::new(k, "A message that is rather long, so that it takes more than one line, and /a/path/without/any/place/to/break/it/apart")); } sizes(&mut a); a.toasts_over(true); sizes(&mut a);
        // The settings: every section, a list open, a search, and what a choice does.
        use crate::settings::{value, CATS}; let sheet = |a: &mut App, what: &str, v: Value| { a.sheet(|s, a| { s.told(a, what, v); true }); };
        for c in CATS { a.settings_page(Some(c.0)); sheet(&mut a, "ssh", json!([{ "name": "box", "hostName": "192.0.2.1", "user": "me", "port": "2222", "editable": true }])); sheet(&mut a, "ssh-test", json!(["box", { "ok": false, "message": "Permission denied" }])); sheet(&mut a, "skills", json!([{ "id": "x", "name": "one", "description": "What it does", "bundled": true, "conflict": true, "sources": ["Claude"], "skillFile": "/x" }])); sizes(&mut a); }
        a.settings_page(Some("terminal")); sizes(&mut a);
        // The sidebar over the window, and gone.
        a.sheet = None; for m in ["hover", "hidden"] { crate::settings::put(&mut a, "sidebarMode", json!(m)); a.side = false; a.layout(); a.resized(PhysicalSize::new(1000, 600)); a.moved(PhysicalPosition::new(10.0, 300.0)); assert_eq!(a.peek, m == "hover"); assert_eq!(a.motion.peep.take().is_some(), m == "hover"); assert_eq!(a.side_px() == 0, m == "hidden"); sizes(&mut a); a.moved(PhysicalPosition::new(900.0, 300.0)); assert!(!a.peek); a.motion.peep = None; } crate::settings::put(&mut a, "sidebarMode", json!("normal")); a.side = true;
        a.settings_page(None);
        // Two fingers: fifty small parts go as far as the notches they make up, at once; a real notch glides; and off, it rolls on.
        { let r = Rect::new(0, 0, a.size.0, a.size.1); a.hits.push((r, Hit::Pins)); a.mouse = (300, 300); (a.side_tall, a.side_top) = (90000, 40000); let far = (crate::motion::notch() * a.scale * 5.0).round() as i32;
          for _ in 0..50 { a.scrolled(MouseScrollDelta::LineDelta(0.0, -0.1), false); } a.settle_even(); assert!((a.side_top - 40000 - far).abs() <= 1, "{} {far}", a.side_top); assert!(a.motion.glide.is_none());
          a.motion.fingers = Default::default(); a.scrolled(MouseScrollDelta::LineDelta(0.0, -1.0), false); assert!(a.motion.glide.take().is_some() || !a.animates()); assert!((a.side_top - 40000 - far).abs() <= 1 || !a.animates());
          for _ in 0..6 { a.scrolled(MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, -20.0)), false); std::thread::sleep(Duration::from_millis(2)); } a.scrolled(MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 0.0)), true); assert!(a.motion.glide.take().is_some_and(|g| matches!(g.how, How::Fling(_))) || !a.animates()); a.side_top = 0; a.hits.pop(); }
        // The mouse goes over something, on to the next, and out of the window: each shows with the next picture.
        { (a.sheet, a.dialog, a.menu, a.past, a.find) = (None, None, None, None, None); a.toasts = Default::default(); a.untip(); a.left(); a.motion.on = false; let n = (a.size.0 * a.size.1) as usize; let mut px = vec![0u32; n]; a.all = true; a.gather(); a.present(&mut px, 0);
          let spots: Vec<Rect> = a.hits.iter().filter(|h| matches!(h.1, Hit::Close | Hit::Toggle | Hit::Plus(_) | Hit::Threads | Hit::Settings | Hit::Tab(_))).map(|h| h.0).collect(); assert!(spots.len() > 4); let mut was = px.clone(); let mut lit = 0; let t0 = Instant::now();
          for r in spots.into_iter().map(Some).chain([None]) { match r { Some(r) => a.moved(PhysicalPosition::new((r.x + r.w / 2) as f64, (r.y + r.h / 2) as f64)), None => a.left() } if a.gather() { a.present(&mut px, 1); } let mut clean = vec![0u32; n]; a.all = true; a.gather(); a.present(&mut clean, 0); assert!(px == clean, "{:?}", a.hover); lit += (px != was) as i32; was = px.clone(); } assert!(lit > 4, "{lit} size {:?} quiet {:?} again {} glide {} drag {} hover {:?} took {:?}", a.size, a.motion.quiet.map(|q| q.saturating_duration_since(Instant::now())), a.again_at, a.motion.glide.is_some(), a.drag.is_some(), a.hover, t0.elapsed()); a.motion.on = true; }
        // Fingers over many threads: the row under the mouse changes between two parts, and nothing of the old picture shines through.
        { let (size, closed, place) = (a.size, a.closed.clone(), a.shelf.place.clone()); a.shelf.place = "right".into(); a.motion.on = false; if !a.shelf_open() { a.toggle_shelf(); } a.motion.on = true; a.toasts = Default::default(); (a.sheet, a.dialog, a.menu, a.past, a.find) = (None, None, None, None, None); a.untip();
          a.closed = (0..80).map(|i| json!({ "id": format!("c{i}"), "label": format!("Thread number {i}"), "chat": { "title": format!("{i} A title of some length {i}"), "updatedAt": 1_700_000_000_000i64 + i * 1000, "keptAt": crate::chat::now(), "segments": [] } })).collect();
          a.resized(PhysicalSize::new(2400, 1000)); let n = (a.size.0 * a.size.1) as usize; let mut px = vec![0u32; n]; let frame = |a: &mut App, px: &mut Vec<u32>, age: u8| { a.gather(); a.present(px, age); a.rehover(); };
          a.motion.quiet = None; // the rows are kept while something scrolls: these are others
          a.mouse = (a.size.0 - 100, 400); a.all = true; frame(&mut a, &mut px, 0); assert!(a.shelf.tall > 500, "{} open {} size {:?} place {} all {} sheet {} covered {} scale {} home {:?} settings {}", a.shelf.tall, a.shelf_open(), a.size, a.shelf.place, a.all, a.sheet.is_some(), a.covered(), a.scale, std::env::var("HOME"), a.set.to_string().chars().take(1500).collect::<String>()); let mut changed = 0;
          for i in 0..40 {
              a.motion.quiet = None; a.again_at = 0; a.rehover(); changed += a.soft as i32; // the worst moment: just before the next part comes
              a.scrolled(MouseScrollDelta::LineDelta(0.0, -0.15), false); a.settle_even(); frame(&mut a, &mut px, 1);
              let (hover, seen) = (a.hover.clone(), px.clone()); a.all = true; a.soft = false; let mut clean = vec![0u32; n]; let show = std::mem::take(&mut a.motion.show); a.gather(); a.present(&mut clean, 0); a.motion.show = show; a.hover = hover;
              let w = a.size.0 as usize; let bad: Vec<(usize, usize)> = seen.iter().zip(&clean).enumerate().filter(|p| p.1.0 != p.1.1).map(|p| (p.0 % w, p.0 / w)).collect(); assert!(bad.is_empty(), "part {i}: {} pixels, {:?} to {:?}, mouse {:?}, {:?}", bad.len(), bad.iter().fold((9999, 9999), |a, b| (a.0.min(b.0), a.1.min(b.1))), bad.iter().fold((0, 0), |a, b| (a.0.max(b.0), a.1.max(b.1))), a.mouse, a.hover);
          }
          assert!(changed > 2, "{changed}"); (a.closed, a.shelf.place) = (closed, place); a.shelf.top = 0; a.motion.quiet = None; a.resized(PhysicalSize::new(size.0 as u32, size.1 as u32)); }
        // Agents: one of the registry, one of the user's own with everything set, and the window for a new one.
        a.settings_page(Some("providers")); sizes(&mut a);
        let config = json!({ "claude": { "enabled": true, "args": ["--a", ""], "env": { "KEY": "secret", "B": "1" }, "secret": ["KEY"] }, "goose": { "source": "acp-registry", "agentId": "goose", "name": "goose" }, "mine": { "source": "local", "name": "Mine", "bin": "/bin/x" } });
        sheet(&mut a, "prov", json!({ "config": config, "agents": { "claude": { "path": "/usr/bin/claude", "version": "2.1.0" }, "goose": { "state": "unprepared", "version": "1.0" }, "mine": { "path": "/bin/x" } } }));
        sheet(&mut a, "prov-usage", json!({ "claude": { "email": "me@example.com", "plan": "max" } })); sizes(&mut a);
        let does = |a: &mut App, w: &'static str, v: &str| { a.sheet(|s, a| s.does(a, w, v)); };
        for id in ["goose", "mine", "claude"] { does(&mut a, "prov", id); sizes(&mut a); }
        does(&mut a, "env-add", ""); a.sheet(|s, a| { s.text(a, "1 bad"); true }); does(&mut a, "arg-add", ""); does(&mut a, "arg-del", "0"); does(&mut a, "env-del", "0"); sizes(&mut a);
        let kept = |a: &mut App| { a.sheet(|s, a| { s.tick(a, Instant::now() + Duration::from_secs(1)); true }); config::read_json(&tv_core::util::config_dir().join("providers.json")).unwrap() };
        let c = kept(&mut a); assert_eq!((&c["claude"]["env"], &c["claude"]["secret"], &c["claude"]["args"]), (&json!({ "B": "1" }), &Value::Null, &Value::Null)); assert_eq!(c["goose"]["name"], "goose");
        does(&mut a, "prov-new", ""); sizes(&mut a);
        sheet(&mut a, "acp", json!(["", (0..40).map(|i| json!({ "id": if i == 0 { "goose".into() } else if i == 1 { "cline".into() } else { format!("agent-{i}") }, "name": format!("Agent {i}"), "version": "1.2.3", "description": "An agent that does a lot of things for the people who use it", "distributions": ["binary", "npx"], "icon": "x" })).collect::<Vec<_>>()])); sizes(&mut a);
        sheet(&mut a, "acp-icon", json!(["agent-2", "<svg viewBox='0 0 10 10'><rect width='10' height='10' fill='currentColor'/></svg>"])); does(&mut a, "add-row", "agent-2"); sizes(&mut a);
        sheet(&mut a, "acp", json!(["", null, "no network"])); does(&mut a, "add-row", ""); sizes(&mut a); does(&mut a, "add", ""); a.sheet(|s, a| { s.text(a, "/opt/My Agent.exe"); true }); does(&mut a, "add", ""); sizes(&mut a);
        assert_eq!(kept(&mut a)["my-agent"], json!({ "enabled": true, "bin": "/opt/My Agent.exe", "source": "local", "name": "My Agent" }));
        for q in ["font", "nothing at all", "alt"] { a.sheet(|s, a| { s.text(a, q); true }); sizes(&mut a); a.sheet(|s, a| { s.wheel(a, 1); true }); a.settings_page(None); }
        for k in ["lineHeight", "thread.sideEffort", "streamer.emails", "scrollback"] { let v = value(&a, k); crate::settings::put(&mut a, k, v.clone()); assert_eq!(value(&a, k), v, "{k}"); }
        for (l, id) in [("Ctrl+Shift+T", "newTerminal"), ("Ctrl+Alt+Click", "multiSelect"), ("Alt+3", "switchWs3"), ("", "streamerMode")] { assert_eq!(a.key_label(id), l); }
        a.sheet = None; a.unpick(); a.open_sheet(Box::new(crate::tasks::Tasks::new()));
        sizes(&mut a);
        for _ in 0..50 { let v = json!({ "tasks": list, "system": { "cpu": 40.0, "memUsed": 5e9 as u64, "memTotal": 8e9 as u64 } }); a.sheet(|s, a| { s.told(a, "tasks", v); true }); }
        for view in [20, 21] { a.sheet(|s, a| s.click(a, view, 1)); sizes(&mut a); assert!(a.hits.iter().filter(|h| matches!(h.1, Hit::Sheet(10_000..))).count() > 5); }
        tv_core::terms::close_all(); let _ = std::fs::remove_dir_all(home);
    }
}
