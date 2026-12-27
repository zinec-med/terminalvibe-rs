//! The settings, in the original's sections. What is chosen counts at once.
use crate::app::{Act, App, Field, Hit, CLOSE, SEARCH};
use crate::ask::{Dialog, File};
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use tv_ui::{State, Tone};
use crate::sheet::{ask, Pen, Sheet};
use crate::theme::{mix, Theme};
use crate::view::{mono, wrap};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use tv_core::{shells, skills};
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

const PART: u32 = 100;
pub const CATS: [(&str, &str, &str); 9] = [("general", "General", "gear-six"), ("appearance", "Appearance", "sun"), ("terminal", "Terminal", "terminal-window"), ("shortcuts", "Shortcuts", "keyboard"), ("threads", "Threads", "chats-circle"), ("providers", "Providers", "robot"), ("skills", "Skills", "sparkle"), ("mcp", "MCP servers", "puzzle-piece"), ("advanced", "Advanced", "faders-horizontal")];
const FONTS: [(&str, &str); 11] = [("Geist Mono", "'Geist Mono', 'Cascadia Code', 'Consolas', monospace"), ("JetBrains Mono", "'JetBrainsMono Nerd Font', 'JetBrains Mono', 'Fira Code', 'Cascadia Code', 'Consolas', 'Courier New', monospace"),
    ("Fira Code", "'Fira Code', 'JetBrains Mono', 'Cascadia Code', 'Consolas', 'Courier New', monospace"), ("Cascadia Code", "'Cascadia Code', 'Fira Code', 'Consolas', 'Courier New', monospace"), ("Hack", "'Hack', 'Fira Code', 'Consolas', 'Courier New', monospace"),
    ("Source Code Pro", "'Source Code Pro', 'JetBrains Mono', 'Consolas', 'Courier New', monospace"), ("Ubuntu Mono", "'Ubuntu Mono', 'DejaVu Sans Mono', 'Consolas', 'Courier New', monospace"), ("DejaVu Sans Mono", "'DejaVu Sans Mono', 'Consolas', 'Courier New', monospace"),
    ("Menlo", "'Menlo', 'Monaco', 'Consolas', 'Courier New', monospace"), ("Consolas", "'Consolas', 'Courier New', monospace"), ("Courier New", "'Courier New', monospace")];
const THEMES: [(&str, &str); 9] = [("carbon", "Carbon"), ("graphite", "Graphite"), ("catppuccin-mocha", "Catppuccin Mocha"), ("dracula", "Dracula"), ("gruvbox", "Gruvbox"), ("tokyo-night", "Tokyo Night"), ("nord", "Nord"), ("solarized-dark", "Solarized Dark"), ("monochrome", "Monochrome")];
const USAGE: &str = include_str!("../../core/src/cli_usage.txt");

/// What is under the pointer: part `PART + i` is the i-th of these.
#[derive(Clone, PartialEq, Debug)] pub enum Hot { Shut, Cat(usize), Found(usize), Flip(&'static str), Pull(&'static str), Open(&'static str), Pick(usize), Type(String), Do(&'static str, String) }
#[derive(Clone, Copy, PartialEq)] enum Ctl { Switch, Pick, Slide(f64, f64, f64), Folder, Button(&'static str, &'static str), Back, ChatBack, Line(&'static str), Tint }
#[derive(Clone, Copy)] struct Row { key: &'static str, name: &'static str, note: &'static str, find: &'static str, ctl: Ctl }
#[derive(Clone, Copy)] enum Bit { Head(&'static str, &'static str), Card(&'static [Row]), Streamer, Schemes, Themes, Type, Ssh, Keys, Skills, Providers, Phone, Usage, Mcps }
const fn row(key: &'static str, name: &'static str, note: &'static str, find: &'static str, ctl: Ctl) -> Row { Row { key, name, note, find, ctl } }
use Ctl::*;
const STREAMER: [Row; 3] = [row("streamer.enabled", "Streamer mode", "Hide emails, usernames, IPs, and pairing keys while streaming, screen-sharing, or taking screenshots", "streamer mode privacy blur hide redact screen share recording broadcast", Switch),
    row("streamer.emails", "Blur email addresses", "Blur emails in terminals, Usage Limits, and provider accounts. Click any blurred email to reveal it", "streamer mode privacy blur hide email emails address terminal usage account", Switch),
    row("streamer.usernames", "Blur usernames", "Blur home-directory usernames in terminals, tab titles, and thread work details, and redact on copy", "streamer mode privacy blur hide username usernames path work details redact copy", Switch)];
const TYPE: [Row; 5] = [row("fontFamily", "Font family", "Preset, imported, or custom CSS stack", "", Pick), row("ownFont", "Custom CSS font-family", "", "custom typeface", Line("'JetBrains Mono', monospace")), row("importFont", "Import font", "TTF, OTF, WOFF or WOFF2 files", "", Button("Import", "")),
    row("fontSize", "Font size", "", "", Slide(8.0, 32.0, 1.0)), row("lineHeight", "Line height", "", "", Slide(1.0, 2.0, 0.05))];
const BITS: [&[Bit]; 9] = [
        &[Bit::Head("Privacy", ""), Bit::Streamer, Bit::Head("Notifications", ""), Bit::Card(&[row("notifyOnCommandFinish", "Notify when a command or agent finishes", "When a command ends or Claude Code / Codex finishes a response in an inactive tab", "", Switch), row("notifyOnAsk", "Notify when an agent needs you", "When it asks something or wants a permission", "question approval", Switch), row("notifyWhen", "Show notifications", "When a message from the system is wanted. The tab is marked in any case", "always background focus never", Pick), row("notificationSound", "Notification sound", "Play a chime for agent questions and finish notifications", "", Switch), row("warnMemory", "Warn when memory runs low", "Says what takes the most in your terminals and chats", "ram", Switch), row("keepAwake", "Keep the computer awake while agents work", "It doesn't go to sleep by itself until they are done. The screen may still turn off", "sleep suspend awake caffeine", Switch)]),
            Bit::Head("Browser & links", ""), Bit::Card(&[row("terminalLinkTarget", "Open terminal links in", "Where web links from a terminal open on Ctrl+click. Ctrl+Shift+click uses the other option", "", Pick), row("programPages", "Programs open pages in a tab", "A page that a program in a terminal opens, such as npm start or a login, comes in a tab here instead of your browser. For terminals opened from now on", "BROWSER xdg-open links dev server", Switch), row("pageDialogs", "Messages from pages", "Pages can show a message or ask something, as in a browser. When off, or while an agent works in the page, they get no for an answer at once", "alert confirm prompt javascript dialogs popups", Switch), row("searchEngine", "Search engine", "Used when typing search queries in browser tabs", "", Pick), row("customSearchUrl", "Custom search URL", "Use %s as the search query placeholder", "custom search engine", Line("https://example.com/search?q=%s")),
            row("browserEngine", "Browser engine", "What draws web pages in tabs: the built-in engine, or a Chromium browser you have, hidden and with its own profile", "external browser driver chrome chromium edge brave vivaldi web pages", Pick), row("browserGet", "Chromium for tabs", "Google's Chrome for Testing, only for pages in tabs here. About 200 MB, in TerminalVibe's own folder", "download chromium browser engine driver update remove", Button("Download", "")), row("browserPath", "Browser program", "The program file of a browser based on Chromium", "external browser path", Line(if cfg!(windows) { r"C:\\Program Files\\…\\chrome.exe" } else { "/usr/bin/chromium" }))])],
        &[Bit::Head("Color scheme", "dark mode light mode system theme"), Bit::Schemes, Bit::Themes, Bit::Head("Your colors", "own custom color background text accent save theme"),
            Bit::Card(&[row("tint.accent", "Accent", "Buttons, switches, the open tab, links", "own accent color", Tint), row("tint.bg", "Background", "The sidebar, cards and lines follow it", "own background color", Tint), row("tint.fg", "Text", "Quieter text is made from it, and stays readable", "own text foreground color", Tint),
                row("tint.save", "Save as a theme", "Keeps these colors under a name, with the theme's terminal colors", "", Button("Save", "plus"))]), Bit::Head("Interface", ""), Bit::Card(&[row("animationsEnabled", "Animations", "Fade and scale modals, fade menus, and slide drawers. Respects reduced motion; off automatically on low-power machines", "", Switch),
            row("lowMem", "Low-memory mode", "Web pages share processes and keep less in memory. Lowest RAM on weak machines, but one busy page can slow the others. Restart to apply", "", Switch), row("gpu", "GPU acceleration", if cfg!(windows) { "Use the graphics card for the window and for web pages. Can be smoother, but takes more memory. Web pages follow after a restart" } else { "Use the graphics card for web pages. Sites with blurs, animations and video stay smooth; without it they take less memory. Restart to apply" }, "hardware acceleration graphics card gpu smooth scroll performance", Switch),
            row("sidebarMode", "Sidebar style", "How the workspaces sidebar is shown", "", Pick), row("showWsProcs", "Workspace process details", "Show running processes under each workspace button", "", Switch)]),
            Bit::Head("Typography", ""), Bit::Type, Bit::Head("Background image", ""), Bit::Card(&[row("backgroundMode", "Background image mode", "Show an image per tab, per workspace, or globally", "wallpaper opacity transparency", Back), row("chatBackgroundImage", "Chat background image", "Show a background image behind chat threads", "chat thread ui wallpaper opacity transparency background image", ChatBack)])],
        &[Bit::Head("Shell & startup", ""), Bit::Card(&[row("defaultShell", "Default shell", "Shell used by new terminal tabs", "bash zsh fish", Pick), row("defaultTerminalPath", "Default folder", "Working directory for new terminals (leave empty to follow current directory)", "", Folder), row("scrollback", "Scrollback lines", "Number of output lines kept in memory", "", Slide(1000.0, 100000.0, 1000.0)), row("keepTerminals", "Keep terminals when the app closes", "Shells and what runs in them go on in the background, and are back when you open TerminalVibe again. They end when the computer restarts", "tmux detach attach background persist session restore", Switch)]),
            Bit::Head("Cursor", ""), Bit::Card(&[row("cursorStyle", "Cursor style", "", "", Pick), row("cursorBlink", "Cursor blink", "", "", Switch)]), Bit::Head("SSH hosts", "ssh hosts remote server phone tmux"), Bit::Ssh],
        &[Bit::Head("Switching tabs", ""), Bit::Card(&[row("tabSwitch", "Ctrl+Tab goes to", "By last use, a list of the workspace's tabs shows while Ctrl is held. The shortcuts for the next and previous tab always go in order", "mru recent tab switcher order", Pick)]), Bit::Head("Keyboard shortcuts", ""), Bit::Keys],
        &[Bit::Head("Sidebar", ""), Bit::Card(&[row("thread.place", "Threads position", "Show threads in their own sidebar (right or left) or under the workspaces", "", Pick), row("thread.layout", "Thread arrangement", "Choose how threads are grouped in the sidebar", "", Pick)]),
            Bit::Head("New threads", ""), Bit::Card(&[row("thread.harness", "Default agent", "The agent a new thread starts with. It can still be changed in the thread's model picker", "", Pick), row("thread.folder", "Default folder", "Where a new thread's agent works. No project gives each thread its own scratch folder", "", Pick), row("thread.titles", "Title generator", "Writes a short title from a thread's first message. Off keeps the first line", "", Pick), row("thread.titleWords", "How titles are written", "In your own words, for the agent that writes them", "thread title instructions language", Line("In French, starting with a verb")), row("thread.branchPrefix", "Branches of worktrees", "What the name of a new worktree's branch begins with", "worktree branch prefix git", Line("tv/"))]),
            Bit::Head("Side chats", ""), Bit::Card(&[row("thread.sideModel", "Side chat model", "The model a new side chat (/btw) starts with. Another agent than the thread's gets its history to read", "", Pick), row("thread.sideEffort", "Side chat effort", "Reasoning effort for a new side chat. A model without that level uses its default", "", Pick)]),
            Bit::Head("Composer & usage", ""), Bit::Card(&[row("thread.markdown", "Composer markdown", "Renders markdown in the message box as you type. The text sent is unchanged", "", Pick), row("thread.suggest", "Suggest the next prompt", "Claude offers what you may say next in the empty message box; Tab takes it. Each one costs a small request of your plan", "prediction", Switch), row("thread.detail", "Shown of the work", "What stands open above an answer by itself. A click still opens or folds any part", "verbose thinking view mode steps", Pick), row("thread.maxMessages", "Max visible messages", "Initial messages shown per thread. Older messages can be loaded with one click", "", Pick), row("thread.usageDisplay", "Usage display", "Show remaining or consumed quota in usage limits", "", Pick), row("speech", "Dictation language", "Speech-to-text for the composer's mic. Downloaded models run offline, on this device", "voice microphone vosk whisper speech model", Button("Manage models", "")), row("thread.readAloud", "Read aloud with", "The voice for an answer's Read aloud button. Automatic takes the best one that is here", "voice speech tts text to speech espeak neutts", Pick), row("voices", "Voices", "Get, hear or delete a voice. All of them work offline, on this device", "read aloud tts text to speech espeak speech-dispatcher neutts", Button("Manage voices", ""))])],
        &[Bit::Providers],
        &[Bit::Skills],
        &[Bit::Mcps],
        &[Bit::Head("Phone app", "phone app mobile companion pairing key token address qr scan"), Bit::Phone, Bit::Head("Command line", "cli commands"), Bit::Usage],
];
/// A setting's value: in the state itself, or among those of the chats or of streamer mode.
pub fn value(a: &App, key: &str) -> Value {
    let v = match key.split_once('.') { Some(("thread", k @ ("place" | "layout"))) => return tv_core::store::get(if k == "place" { "tv-threads-place" } else { "tv-threads-layout" }).map_or(json!(if k == "place" { "right" } else { "status" }), Value::from), Some(("tint", k)) => return json!(a.tint(k).unwrap_or_default()), Some(("thread", k)) => &a.set["threadSettings"][k], Some((_, k)) => &a.set["streamerSettings"][k], None => &a.set[key] };
    if !v.is_null() { return v.clone(); } standard(key)
}
/// What it is when nothing was chosen.
fn standard(key: &str) -> Value {
    match key {
        "thread.place" => json!("right"), "thread.layout" => json!("status"),
        "thread.detail" => json!("answers"), "thread.branchPrefix" => json!("tv/"), "thread.suggest" => json!(true),
        "streamer.emails" | "streamer.usernames" | "notifyOnCommandFinish" | "notifyOnAsk" | "warnMemory" | "pageDialogs" | "notificationSound" | "animationsEnabled" | "showWsProcs" | "cursorBlink" => json!(true), "notifyWhen" => json!("tab"), "tabSwitch" => json!("order"), "terminalLinkTarget" => json!("tab"), "searchEngine" => json!("google"), "sidebarMode" => json!("normal"), "backgroundMode" => json!("none"),
        "fontFamily" => json!(FONTS[0].1), "fontSize" => json!(14), "lineHeight" => json!(1.2), "scrollback" => json!(10000), "cursorStyle" => json!("block"), "backgroundOpacity" | "chatBackgroundOpacity" => json!(0.85), "theme" => json!("graphite"), "colorScheme" => json!("dark"),
        "thread.folder" => json!("scratch"), "thread.titles" => json!("agent"), "thread.markdown" => json!("on"), "thread.maxMessages" => json!("20"), "thread.usageDisplay" => json!("consumed"), "gpu" => json!(crate::web::CARD), "streamer.enabled" | "lowMem" | "keepAwake" | "keepTerminals" | "programPages" => json!(false), _ => json!(""),
    }
}
pub fn put(a: &mut App, key: &str, v: Value) {
    match key.split_once('.') {
        Some(("thread", k @ ("place" | "layout"))) => { tv_core::store::set(if k == "place" { "tv-threads-place" } else { "tv-threads-layout" }, v.as_str()); a.place_shelf(); a.all = true; }
        Some(("tint", k)) => if k != "save" { a.set_tint(k, v.as_str().unwrap_or("")); },
        Some(("thread", k)) => { let mut t = a.set["threadSettings"].clone(); if !t.is_object() { t = json!({}); } t[k] = v; a.choose("threadSettings", t); }
        Some((_, k)) => {
            let mut s = json!({ "enabled": value(a, "streamer.enabled"), "emails": value(a, "streamer.emails"), "usernames": value(a, "streamer.usernames") }); s[k] = v;
            if s["enabled"] == true && s["emails"] == false && s["usernames"] == false { (s["emails"], s["usernames"]) = (json!(true), json!(true)); }
            // What older versions of the state say about the same.
            let on = |k: &str| s["enabled"] == true && s[k] == true; let (e, u) = (on("emails"), on("usernames"));
            a.choose("streamerSettings", s); a.choose("hideEmails", json!(e)); put(a, "thread.usernames", json!(if u { "blur" } else { "show" }));
        }
        None => { if key == "programPages" { tv_core::opens::set(v == true); } if key == "lowMem" { tv_core::config::set_low_memory(v == true); a.toast(crate::toasts::Toast::new(crate::toasts::Kind::Plain, "Low-memory mode applies after restart")); } a.choose(key, v); /* The new way shows at once. */ if key == "sidebarMode" { a.side = a.set[key] == "normal"; a.layout(); a.touch(); } if key.starts_with("browser") { a.web_engine(); a.layout(); } }
    }
}
/// Those of a section that aren't as they come.
fn changed(a: &App, cat: usize) -> Vec<&'static str> {
    BITS[cat].iter().flat_map(|b| match b { Bit::Card(l) => *l, Bit::Streamer => &STREAMER[..], Bit::Type => &TYPE[..], _ => &[] }).filter(|r| matches!(r.ctl, Switch | Pick | Slide(..) | Tint | Back) && value(a, r.key) != standard(r.key)).map(|r| r.key).collect()
}
fn norm(t: &str) -> String { t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ") }
/// The picture beside a choice.
fn mark(key: &str, o: &(String, String)) -> Option<(String, bool)> {
    match key { "searchEngine" if o.0 != "custom" => Some((format!("@{}", o.0), false)), "defaultShell" => Some((crate::logos::shell(&o.0, &o.1), false)), "thread.harness" | "thread.titles" | "thread.sideModel" => { let id = o.0.split('|').next().unwrap_or(""); crate::agents::all(&Value::Null).into_iter().find(|g| g.id == id).map(|g| (g.bin, true)) } _ => None }
}
fn thousands(n: i64) -> String { let s = n.to_string(); let mut o = String::new(); for (i, c) in s.chars().enumerate() { if i > 0 && (s.len() - i) % 3 == 0 { o.push(','); } o.push(c); } o }
struct Found { cat: usize, name: String, goal: String, score: usize }
struct Pop { key: &'static str, at: Rect, list: Vec<(String, String)>, sel: usize, top: i32, tall: i32, moved: bool }

pub struct Settings {
    cat: usize, top: i32, tall: i32, /** Its menu at the left: where it is, how much of it is out of sight, how far it was. */ nav: (Rect, i32, i32), pub fields: HashMap<String, Field>, pub on: String, hot: Vec<Hot>, pop: Option<Pop>, found: Vec<Found>, goal: Option<String>, lit: Option<(String, Instant)>,
    rects: HashMap<&'static str, Rect>, shells: Vec<(String, String)>, hosts: Vec<Value>, host: String, host_no: String, tests: HashMap<String, Value>, rec: Option<(&'static str, ModifiersState)>,
    pub prov: crate::agents::Prov, pub skills: Option<Vec<Value>>, skill_no: String, skill_kind: usize, done: bool, busy: bool, pair: Option<Value>, wall: Value, asking: bool, code: Option<(usize, Vec<bool>)>, /** MCP servers: ours, those found in the agents' own files, the one that is edited, what is wrong. */ mcp: (Vec<Value>, Vec<Value>, String, String), bare: HashSet<String>, themes: Vec<(String, String, Theme)>, themed: String, theme_no: String, pub asked: HashSet<&'static str>,
}
impl Settings {
    pub fn new(a: &App, cat: Option<&str>) -> Settings {
        let c = cat.or(a.set["settingsCategory"].as_str()).unwrap_or("general");
        Settings { cat: CATS.iter().position(|x| x.0 == c).unwrap_or(0), top: 0, tall: 0, nav: Default::default(), fields: HashMap::new(), on: "find".into(), hot: vec![], pop: None, found: vec![], goal: None, lit: None, rects: HashMap::new(), shells: vec![], hosts: vec![], host: String::new(), host_no: String::new(), tests: HashMap::new(), rec: None, prov: Default::default(), skills: None, skill_no: String::new(), skill_kind: 0, done: false, busy: false, pair: None, wall: Value::Null, asking: false, code: None, mcp: Default::default(), bare: HashSet::new(), themes: vec![], themed: String::new(), theme_no: String::new(), asked: HashSet::new() }
    }
    /// It opens at that row.
    pub fn to(mut self, key: &str) -> Settings { self.goal = Some(key.into()); self }
    pub fn field(&self, id: &str) -> &str { self.fields.get(id).map_or("", |f| f.text.as_str()) }
    fn need(&mut self, what: &'static str, f: impl FnOnce() -> Value + Send + 'static) { if self.asked.insert(what) { ask(what, f); } }
    fn go(&mut self, a: &mut App, cat: usize) { if self.cat != cat { self.top = 0; } self.cat = cat; self.pop = None; self.rec = None; self.on = "find".into(); self.fields.entry("find".into()).or_default().off.set(true); a.set["settingsCategory"] = json!(CATS[cat].0); a.choose("settingsCategory", json!(CATS[cat].0)); }
    /// A part of the page that can be clicked; whether the pointer is on it.
    pub fn hot(&mut self, a: &mut App, cv: &Canvas, p: &Pen, r: Rect, h: Hot) -> bool { let part = PART + self.hot.len() as u32; self.hot.push(h); a.hits.push((r.cut(&cv.clip), Hit::Sheet(part))); p.on(part) && self.pop.is_none() }
    fn what(&self, part: u32) -> Option<Hot> { self.hot.get(part.checked_sub(PART)? as usize).cloned() }

    // ── What there is to choose from ──
    fn options(&self, a: &App, key: &str) -> Vec<(String, String)> {
        let l = |l: &[(&str, &str)]| l.iter().map(|x| (x.0.to_owned(), x.1.to_owned())).collect::<Vec<_>>();
        match key {
            "tabSwitch" => l(&[("order", "The next tab in the bar"), ("recent", "The tab used last")]), "notifyWhen" => l(&[("tab", "The tab isn't in view"), ("app", "The app isn't in front"), ("always", "Always")]), "terminalLinkTarget" => l(&[("tab", "Browser tab"), ("external", "System browser")]), "searchEngine" => l(&[("google", "Google"), ("duckduckgo", "DuckDuckGo"), ("brave", "Brave"), ("startpage", "Startpage"), ("custom", "Custom")]),
            "sidebarMode" => l(&[("normal", "Default"), ("hover", "Expand on hover"), ("hidden", "Hidden (toggle button)")]), "backgroundMode" => l(&[("none", "Disabled"), ("per-tab", "Per tab"), ("per-workspace", "Per workspace"), ("global", "Global window")]),
            "cursorStyle" => l(&[("block", "Block"), ("underline", "Underline"), ("bar", "Bar")]),
            "fontFamily" => FONTS.iter().map(|f| (f.1.into(), f.0.into())).chain(a.set["customFonts"].as_object().into_iter().flatten().map(|f| (own_font(f.0), f.0.clone()))).chain([("__custom__".into(), "Custom CSS font-family…".into())]).collect(),
            "browserEngine" => [(String::new(), if crate::web::built_in().is_some() { "Built-in" } else { "Automatic" }.to_owned())].into_iter().chain(crate::driver::browsers().into_iter().map(|b| (b.1.to_string_lossy().into_owned(), b.0))).chain([("custom".to_owned(), "Another program…".to_owned())]).collect(),
            "defaultShell" => [(String::new(), "System default".to_owned())].into_iter().chain(self.shells.iter().cloned()).collect(),
            "thread.place" => l(&[("right", "Right sidebar"), ("swap", "Left sidebar (workspaces on the right)"), ("left", "Under the workspaces")]), "thread.layout" => l(&[("status", "By Status"), ("project", "By Project")]),
            "thread.harness" => [(String::new(), "Last used".to_owned())].into_iter().chain(self.agents().into_iter()).collect(),
            "thread.folder" => l(&[("scratch", "No project"), ("workspace", "Workspace folder")]),
            "thread.readAloud" => [(String::new(), "Automatic".to_owned())].into_iter().chain(crate::voices::here().into_iter().map(|r| (r.id().to_owned(), r.name().to_owned()))).collect(),
            "thread.titles" => l(&[("agent", "The thread's agent")]).into_iter().chain(models()).chain(l(&[("off", "Off")])).collect(), "thread.sideModel" => l(&[("", "Same as thread")]).into_iter().chain(models()).collect(),
            "thread.sideEffort" => l(&[("", "Same as thread"), ("low", "Low"), ("medium", "Medium"), ("high", "High"), ("xhigh", "Extra High"), ("max", "Max")]), "thread.detail" => l(&[("answers", "Answers only"), ("steps", "Steps and thoughts"), ("all", "Everything")]), "thread.markdown" => l(&[("on", "Rendered"), ("markers", "Show markers"), ("off", "Plain text")]),
            "thread.maxMessages" => l(&[("10", "10 messages"), ("20", "20 messages"), ("40", "40 messages"), ("80", "80 messages"), ("150", "150 messages"), ("0", "All messages")]), "thread.usageDisplay" => l(&[("consumed", "Consumed"), ("remaining", "Remaining")]),
            _ => vec![],
        }
    }
    fn chosen(&self, a: &App, key: &str) -> usize {
        let (v, l) = (value(a, key), self.options(a, key)); let v = v.as_str().map_or_else(|| v.to_string(), str::to_owned);
        l.iter().position(|o| o.0 == v).unwrap_or(if key == "fontFamily" { l.len() - 1 } else { 0 })
    }
    /// Whether a row is there now.
    fn there(&self, a: &App, key: &str) -> bool { match key { "tint.save" => ["accent", "bg", "fg"].iter().any(|k| a.tint(k).is_some()), "programPages" => cfg!(unix), "customSearchUrl" => value(a, "searchEngine") == "custom", "browserGet" => crate::getweb::can(), "thread.titleWords" => value(a, "thread.titles") != "off", "browserPath" => value(a, "browserEngine") == "custom", "ownFont" => { let l = self.options(a, "fontFamily"); self.fields.contains_key("ownFont") || self.chosen(a, "fontFamily") == l.len() - 1 } _ => true } }

    // ── Looking for a setting ──
    fn search(&mut self, a: &App) {
        let q = norm(self.field("find")); let words: Vec<&str> = q.split(' ').filter(|w| !w.is_empty()).collect();
        self.found.clear();
        if words.is_empty() { return; }
        let mut out: Vec<Found> = vec![];
        let mut add = |cat: usize, name: &str, more: &str, goal: String| {
            let (n, d, c) = (norm(name), norm(more), norm(CATS[cat].1));
            if !words.iter().all(|w| n.contains(w) || d.contains(w) || c.contains(w)) || (!goal.is_empty() && !words.iter().any(|w| n.contains(w) || d.contains(w))) { return; }
            let score = if n == q { 100 } else if n.contains(&q) { 20 } else { 0 } + words.iter().map(|w| if n.contains(w) { 4 } else if d.contains(w) { 2 } else { 0 }).sum::<usize>();
            out.push(Found { cat, name: name.into(), goal, score });
        };
        for (i, c) in CATS.iter().enumerate() {
            add(i, c.1, "", String::new());
            let mut rows = |l: &[Row]| for r in l { if self.there(a, r.key) || r.key == "customSearchUrl" || r.key == "ownFont" { let o = if r.ctl == Pick || r.ctl == Back { self.options(a, r.key).into_iter().map(|o| o.1).collect::<Vec<_>>().join(" ") } else { String::new() }; add(i, r.name, &format!("{} {} {o}", r.note, r.find), r.key.into()); } };
            for b in BITS[i] { match b { Bit::Card(l) => rows(l), Bit::Streamer => rows(&STREAMER), Bit::Type => rows(&TYPE), _ => {} } }
            if c.0 == "mcp" { add(i, "MCP servers", "mcp server tools connector context protocol command address headers environment variables npx docker", "#".into()); }
            for b in BITS[i] { match b { Bit::Head(n, w) if !w.is_empty() => add(i, n, w, format!("#{n}")), Bit::Themes => add(i, "Themes", "color palette import theme", "#Themes".into()), Bit::Skills => add(i, "Skills", "TerminalVibe orchestration agent splits panes skills", "#".into()),
                Bit::Providers => add(i, "Providers", "providers agents claude codex antigravity opencode enable binary path config folder CLAUDE_CONFIG_DIR CODEX_HOME launch arguments environment variables account", "#".into()),
                Bit::Keys => { for s in crate::SHORTCUTS { add(i, s.2, &a.key_label(s.0), format!("key:{}", s.0)); } add(i, "Reset to defaults", "restore keyboard shortcuts", "key:".into()); } _ => {} } }
        }
        out.sort_by_key(|f| std::cmp::Reverse(f.score)); self.found = out;
    }
    fn show(&mut self, a: &mut App, i: usize) {
        let Some((cat, goal)) = self.found.get(i).map(|f| (f.cat, f.goal.clone())) else { return };
        self.go(a, cat); self.fields.remove("keys"); self.top = 0;
        let goal = match goal.as_str() { "customSearchUrl" if !self.there(a, "customSearchUrl") => "searchEngine".into(), "browserPath" if !self.there(a, "browserPath") => "browserEngine".into(), "ownFont" if !self.there(a, "ownFont") => "fontFamily".into(), _ => goal };
        if goal.len() > 1 { self.goal = Some(goal); }
    }

    // ── Pieces ──
    fn input(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, r: Rect, id: &str, hint: &str, lens: bool) { self.input_as(a, cv, p, r, id, hint, lens, 0); }
    /// `kind`: 1 letters of one width, 2 hidden ones, 3 like 1 and wrong.
    pub fn input_as(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, r: Rect, id: &str, hint: &str, lens: bool, kind: u8) {
        let (t, k) = (&p.t, p.k); let on = self.on == id && self.rec.is_none(); let lit = on && !self.fields.get(id).is_some_and(|f| f.off.get());
        let hot = self.hot(a, cv, p, r, Hot::Type(id.into()));
        p.look().field_box(cv, r, State { focus: lit, ..State::hover(hot) }, kind == 3);
        if lens { cv.icon(r.x as f32 + if id == "skills" { 18.0 } else { 19.0 } * k, r.y as f32 + r.h as f32 / 2.0, SEARCH, 14.0 * k, t.dim, false); }
        let (x, base) = (r.x + p.z(if id == "skills" { 33.0 } else if lens { 37.0 } else { 13.0 }), r.y + r.h / 2 + p.z(if kind > 0 { 4.0 } else { 4.8 })); self.words(cv, p, x, base, r.x + r.w - p.z(10.0) - x, id, hint, on, if kind > 0 { 12.0 } else { 13.0 }, kind);
    }
    /// A field without a frame.
    pub fn bare(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, r: Rect, id: &str, hint: &str) { self.hot(a, cv, p, r, Hot::Type(id.into())); let on = self.on == id; self.words(cv, p, r.x, r.y + r.h / 2 + p.z(5.0), r.w, id, hint, on, 14.0, 0); }
    fn words(&mut self, cv: &mut Canvas, p: &Pen, x: i32, base: i32, w: i32, id: &str, hint: &str, on: bool, sz: f32, kind: u8) {
        let (t, k) = (&p.t, p.k); let f = self.fields.entry(id.into()).or_default(); let sz = sz * k;
        if kind == 0 { if f.text.is_empty() { cv.fit(x, base, w, hint, REGULAR, sz, t.dim); } if on { crate::view::field(cv, f, x, base, w, sz, t, k); } else { cv.fit(x, base, w, &f.text, REGULAR, sz, t.fg); } return; }
        f.hush.set(kind == 2); if f.text.is_empty() { mono(cv, x, base, w, hint, sz, t.dim); } if on { return f.paint(cv, x, base, w, sz, 0.6 * sz, t, k); }
        let text: String = if kind == 2 { "\u{2022}".repeat(f.text.chars().count()) } else { f.text.clone() }; let was = cv.clip; cv.clip = Rect::new(x, base - p.z(20.0), w, p.z(28.0)).cut(&was); mono(cv, x, base, w, &text, sz, t.fg); cv.clip = was;
    }
    fn switch(cv: &mut Canvas, p: &Pen, x: i32, y: i32, on: bool, dim: f32) { p.look().switch(cv, x, y, on as u8 as f32, dim, p.look().well()); }
    /// A button with a frame, ending at `right`. Returns its left edge.
    fn button(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, right: i32, y: i32, label: &str, glyph: &str, h: Hot) -> i32 {
        let l = p.look(); let w = l.button_width(cv, label, glyph); let r = Rect::new(right - w, y, w, p.z(28.0)); let hot = self.hot(a, cv, p, r, h);
        l.button(cv, r, label, glyph, Tone::Plain, State::hover(hot)); r.x
    }
    pub fn small(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, r: Rect, glyph: &str, bad: bool, h: Hot) {
        let hot = self.hot(a, cv, p, r, h); if hot { cv.round(r, 10.0 * p.k, p.t.hover, 1.0, 4.0); }
        cv.icon(r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0, if glyph == "x" { CLOSE } else { icon(glyph) }, if matches!(self.hot.last(), Some(Hot::Shut)) { 17.0 } else { 14.0 } * p.k, if hot && bad { p.t.error } else if hot { p.t.fg } else { p.t.muted }, false);
    }
    fn list_box(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, right: i32, y: i32, key: &'static str) -> i32 {
        let (l, i) = (self.options(a, key), self.chosen(a, key)); let label = l.get(i).map_or("", |o| o.1.as_str()); let mark = l.get(i).and_then(|o| mark(key, o)); let w = self.box_width(cv, p, label, mark.is_some());
        let r = Rect::new(right - w, y, w, p.z(28.0));
        let open = self.pop.as_ref().is_some_and(|o| o.key == key); let hot = self.hot(a, cv, p, r, Hot::Open(key)); self.rects.insert(key, r);
        p.look().select(cv, r, label, if mark.is_some() { p.z(24.0) } else { 0 }, open, State::hover(hot)); if let Some(m) = mark { Self::mark_at(a, cv, p, &m, r.x + p.z(11.0), r.y + p.z(6.0)); } r.x
    }
    fn mark_at(a: &mut App, cv: &mut Canvas, p: &Pen, m: &(String, bool), x: i32, y: i32) { if m.1 { let c = crate::agents::all(&Value::Null).into_iter().find(|g| g.bin == m.0).and_then(|g| g.color); Self::picture_of(cv, a, p, &m.0, c, x, y, p.z(16.0), 0.0); } else if let Some(l) = a.logos.get(&m.0, p.z(16.0)) { cv.logo(x, y, p.z(16.0), l, p.t.fg); } }
    fn box_width(&self, cv: &mut Canvas, p: &Pen, label: &str, mark: bool) -> i32 { (cv.width(label, REGULAR, 14.0 * p.k) + p.z(if mark { 74.0 } else { 50.0 })).clamp(p.z(160.0), p.z(300.0)) }
    fn slider(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, right: i32, mid: i32, key: &'static str, (lo, hi): (f64, f64), label: &str) -> i32 {
        let ground = mix(p.t.bg, p.t.fg, 0.03); let r = Rect::new(right - p.z(148.0), mid - p.z(2.0), p.z(148.0), p.z(4.0));
        let n = label.chars().count() as f32 * 0.6 * 11.5 * p.k; let w = (n.ceil() as i32 + p.z(18.0)).max(p.z(48.0)); let b = Rect::new(r.x - p.z(12.0) - w, mid - p.z(12.0), w, p.z(24.0));
        cv.round(b, 8.0 * p.k, mix(p.t.bg, p.t.fg, 0.07), 1.0, 4.0); mono(cv, b.x + ((w as f32 - n) / 2.0) as i32, mid + p.z(4.0), w, label, 11.5 * p.k, p.t.fg);
        let v = ((value(a, key).as_f64().unwrap_or(lo) - lo) / (hi - lo)).clamp(0.0, 1.0); p.look().slider(cv, r, v as f32, State::default(), ground);
        self.hot(a, cv, p, Rect::new(r.x - p.z(4.0), mid - p.z(12.0), r.w + p.z(8.0), p.z(24.0)), Hot::Pull(key)); self.rects.insert(key, r); b.x
    }
    /// The place a picture is chosen in. Returns its left edge.
    fn picture(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, right: i32, y: i32, key: &'static str) -> i32 {
        let has = a.set[key].as_str().is_some_and(|s| !s.is_empty()) || a.set[key]["image"].is_string();
        if has {
            let r = Rect::new(right - p.z(72.0), y, p.z(72.0), p.z(36.0)); self.hot(a, cv, p, r, Hot::Do("picture", key.into()));
            let v = a.set[key].clone(); if let Some(c) = a.pics.get(&v, r.w, r.h) { cv.picture(r, c, 12.0 * p.k, 4.0, 1.0); }
            cv.frame(r, 12.0 * p.k, p.k, p.t.border); let b = Rect::new(r.x + r.w - p.z(19.0), r.y + p.z(3.0), p.z(16.0), p.z(16.0)); cv.round(b, 5.0 * p.k, 0, 0.65, 4.0);
            cv.icon(b.x as f32 + 8.0 * p.k, b.y as f32 + 8.0 * p.k, CLOSE, 10.0 * p.k, 0xffffff, false); self.hot(a, cv, p, b, Hot::Do("unpicture", key.into())); return r.x;
        }
        let w = cv.width("Select image", REGULAR, 13.0 * p.k) + p.z(50.0); let r = Rect::new(right - w, y, w, p.z(36.0)); let hot = self.hot(a, cv, p, r, Hot::Do("picture", key.into()));
        cv.round(r, 16.0 * p.k, p.t.bg, 1.0, 4.0); cv.frame(r, 16.0 * p.k, p.k, if hot { p.t.accent } else { p.t.border });
        cv.icon(r.x as f32 + 21.0 * p.k, r.y as f32 + 18.0 * p.k, icon("image"), 16.0 * p.k, p.t.muted, false); cv.text(r.x + p.z(37.0), r.y + p.z(22.6), "Select image", REGULAR, 13.0 * p.k, p.t.muted); r.x
    }
    fn width_of(&self, a: &App, cv: &mut Canvas, p: &Pen, r: &Row) -> (i32, i32) {
        let z = |v| p.z(v); let bx = |s: &Self, cv: &mut Canvas, k: &str| { let (l, i) = (s.options(a, k), s.chosen(a, k)); s.box_width(cv, p, l.get(i).map_or("", |o| o.1.as_str()), l.get(i).is_some_and(|o| mark(k, o).is_some())) };
        match r.ctl { Switch => (z(30.0), z(18.0)), Pick => (bx(self, cv, r.key), z(28.0)), Tint => (z(160.0), z(28.0)), Slide(..) => (z(220.0), z(24.0)), Folder => (z(305.0), z(30.0)), Line(_) => (z(300.0), z(30.0)), Button(..) if matches!(r.key, "speech" | "voices") => (z(270.0), z(28.0)), Button(..) if r.key == "browserGet" => (z(290.0), z(28.0)), Button(..) => (z(100.0), z(28.0)),
            Back => { let (m, b) = (value(a, "backgroundMode"), bx(self, cv, r.key)); if m == "none" { (b, z(28.0)) } else if m == "global" { (z(310.0), z(78.0)) } else { (b + z(270.0), z(66.0)) } } ChatBack => (z(310.0), z(36.0)) }
    }
    /// One setting: what it is on the left, its control on the right. Returns how tall it is.
    fn row(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, r: &Row, x: i32, y: i32, w: i32, first: bool, sub: bool, dim: f32) -> i32 {
        let (z, k, t) = (|v| p.z(v), p.k, &p.t); let ground = mix(t.bg, t.fg, 0.03); let c = |c| mix(c, ground, dim);
        let (cw, ch) = self.width_of(a, cv, p, r); let tight = sub || r.key == "streamer.enabled"; let room = (w - z(64.0) - cw).min(z(if tight { 2000.0 } else { 672.0 })).max(z(80.0));
        let note = if r.note.is_empty() { vec![] } else { wrap(cv, r.note, room, 12.0 * k) };
        let text = z(20.0) + if note.is_empty() { 0 } else { z(if sub { 2.0 } else { 4.0 }) + z(18.0) * note.len() as i32 }; let pad = z(12.0);
        let h = text.max(ch) + 2 * pad + if first { 0 } else { p.one() };
        if !first { cv.fill(Rect::new(x, y, w, p.one()), mix(t.bg, t.fg, 0.065)); }
        self.mark(cv, p, r.key, Rect::new(x, y, w, h));
        let top = y + h - pad - text.max(ch); let mut ty = if r.ctl == Back { top } else { top + (text.max(ch) - text) / 2 };
        let (lx, right) = (if sub { x } else { x + z(16.0) }, if sub { x + w } else { x + w - z(16.0) });
        cv.fit(lx, ty + z(14.6), room, r.name, MEDIUM, if sub { 13.0 } else { 14.0 } * k, c(t.fg)); ty += z(if sub { 22.0 } else { 24.0 });
        for l in note { let l: String = l.into_iter().map(|w| w.0).collect(); cv.text(lx, ty + z(13.2), l.trim_end(), REGULAR, 12.0 * k, c(t.muted)); ty += z(18.0); }
        let cy = if r.ctl == Back { top } else { top + (text.max(ch) - ch) / 2 };
        match r.ctl {
            Switch => { Self::switch(cv, p, right - z(30.0), cy, value(a, r.key) == true, dim); self.hot(a, cv, p, Rect::new(x, y, w, h), Hot::Flip(r.key)); }
            Pick => { self.list_box(a, cv, p, right, cy, r.key); }
            Slide(lo, hi, _) => { let v = value(a, r.key).as_f64().unwrap_or(lo); let l = match r.key { "fontSize" => format!("{v:.0}px"), "scrollback" => thousands(v as i64), _ => { let s = format!("{v:.2}"); s.strip_suffix('0').unwrap_or(&s).to_owned() } }; self.slider(a, cv, p, right, cy + z(12.0), r.key, (lo, hi), &l); }
            Folder => { let b = self.button(a, cv, p, right, cy + z(1.0), "Browse", "folder", Hot::Do("folder", String::new())); if !self.fields.contains_key(r.key) { let v = value(a, r.key).as_str().unwrap_or("").to_owned(); self.fields.insert(r.key.into(), Field { cur: v.len(), text: v, all: false, ..Default::default() }); } self.input(a, cv, p, Rect::new(b - z(218.0), cy, z(210.0), z(30.0)), r.key, if cfg!(windows) { r"e.g. ~ or C:\projects" } else { "e.g. ~ or /home/projects" }, false); }
            Line(hint) => { let from = if r.key == "ownFont" { "fontFamily" } else { r.key }; if !self.fields.contains_key(r.key) { let v = value(a, from).as_str().unwrap_or("").to_owned(); self.fields.insert(r.key.into(), Field { cur: v.len(), text: v, all: false, ..Default::default() }); } self.input(a, cv, p, Rect::new(right - z(300.0), cy, z(300.0), z(30.0)), r.key, hint, false); }
            Tint => {
                let kind = &r.key[5..]; let own = a.tint(kind); let c = match kind { "bg" => t.bg, "fg" => t.fg, _ => t.accent }; let l = own.clone().unwrap_or_else(|| "From the theme".into()); let b = Rect::new(right - z(160.0), cy, z(160.0), z(28.0));
                let hot = self.hot(a, cv, p, b, Hot::Do("tint", kind.into())); cv.round(b, 10.0 * k, p.look().well(), 1.0, 4.0); cv.frame(b, 10.0 * k, k, mix(t.bg, t.fg, if hot { 0.24 } else { 0.11 })); let o = Rect::new(b.x + z(9.0), b.y + z(6.0), z(16.0), z(16.0)); cv.round(o, 8.0 * k, c, 1.0, 2.0); cv.ring(o, k, mix(t.bg, t.fg, 0.25));
                cv.fit(b.x + z(35.0), b.y + z(18.6), b.w - z(62.0), &l, REGULAR, 13.0 * k, if own.is_some() { t.fg } else { t.muted });
                if own.is_some() { let e = Rect::new(b.x + b.w - z(25.0), b.y + z(4.0), z(20.0), z(20.0)); let hot = self.hot(a, cv, p, e, Hot::Do("untint", kind.into())); cv.icon(e.x as f32 + 10.0 * k, e.y as f32 + 10.0 * k, CLOSE, 11.0 * k, if hot { t.fg } else { t.muted }, false); }
            }
            Button(l, _) if matches!(r.key, "speech" | "voices") => { let bw = cv.width(l, MEDIUM, 13.0 * k) + z(40.0); let n = if r.key == "voices" { let n = crate::voices::here().len(); if n == 0 { "None yet".to_owned() } else { format!("{n} here") } } else { a.mic_label() }; let w = cv.width(&n, REGULAR, 12.5 * k); cv.text(right - bw - w, cy + z(18.4), &n, REGULAR, 12.5 * k, t.muted); self.button(a, cv, p, right, cy, l, "", Hot::Do(r.key, String::new())); }
            Button(..) if r.key == "browserGet" => {
                let have = tv_core::engine::version(); let mut at = right; let line = if let Some(g) = a.engine_get { at = self.button(a, cv, p, at, cy, "Stop", "", Hot::Do("browserGet", "stop".into())); g.words() } else if let Some(v) = have { at = self.button(a, cv, p, at, cy, "Remove", "", Hot::Do("browserGet", "drop".into())); at = self.button(a, cv, p, at - z(8.0), cy, "Update", "", Hot::Do("browserGet", String::new())); v } else { at = self.button(a, cv, p, at, cy, "Download", "download-simple", Hot::Do("browserGet", String::new())); String::new() };
                if !line.is_empty() { let w = cv.width(&line, REGULAR, 12.5 * k).min(at - z(12.0) - right + z(290.0)); cv.fit(at - z(12.0) - w, cy + z(18.4), w + z(1.0), &line, REGULAR, 12.5 * k, t.muted); }
            }
            Button(l, g) => { self.button(a, cv, p, right, cy, l, g, Hot::Do(r.key, String::new())); }
            Back => {
                let b = self.list_box(a, cv, p, right, cy, r.key); let m = value(a, r.key); let pct = format!("{:.0}%", value(a, "backgroundOpacity").as_f64().unwrap_or(0.85) * 100.0);
                if m == "global" { let e = self.picture(a, cv, p, right, cy + z(42.0), "globalBackgroundImage"); self.slider(a, cv, p, e - z(12.0), cy + z(60.0), "backgroundOpacity", (0.0, 1.0), &pct); }
                else if m != "none" { let l = "Right-click a terminal to set its background image"; let w = cv.width(l, REGULAR, 10.5 * k) + z(16.0); let q = Rect::new(b - z(12.0) - w, cy + z(5.0), w, z(22.0)); cv.round(q, 5.0 * k, mix(ground, 0, 0.2), 1.0, 4.0); cv.text(q.x + z(8.0), q.y + z(14.6), l, REGULAR, 10.5 * k, t.muted); self.slider(a, cv, p, right, cy + z(54.0), "backgroundOpacity", (0.0, 1.0), &pct); }
            }
            ChatBack => { let e = self.picture(a, cv, p, right, cy, r.key); let v = &a.set[r.key]; if v.as_str().is_some_and(|s| !s.is_empty()) || v["image"].is_string() { let pct = format!("{:.0}%", value(a, "chatBackgroundOpacity").as_f64().unwrap_or(0.85) * 100.0); self.slider(a, cv, p, e - z(12.0), cy + z(18.0), "chatBackgroundOpacity", (0.0, 1.0), &pct); } }
        }
        h
    }
    /// What was looked for: brought into view, and lit for a moment.
    fn mark(&mut self, cv: &mut Canvas, p: &Pen, key: &str, r: Rect) {
        if self.goal.as_deref() == Some(key) { self.goal = None; self.lit = Some((key.into(), Instant::now() + Duration::from_millis(1600))); let v = cv.clip; if r.y < v.y + p.z(12.0) || r.y + r.h > v.y + v.h - p.z(12.0) { self.top = (self.top + r.y - v.y - p.z(60.0)).max(0); } }
        if self.lit.as_ref().is_some_and(|l| l.0 == key) { cv.shade(r, p.t.accent, 0.12); }
    }
    /// The ground of rows as tall as `f` finds them, which are painted on it.
    pub fn card(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, x: i32, y: i32, w: i32, f: impl Fn(&mut Self, &mut App, &mut Canvas, &Pen, i32) -> i32) -> i32 { let g = (mix(p.t.bg, p.t.fg, 0.025), mix(p.t.bg, p.t.fg, 0.085)); self.card_on(a, cv, p, Rect::new(x, y, w, 0), g, f) }
    /// `f` paints what is in it from the height it is given, one point inside its edge.
    fn card_on(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, r: Rect, (ground, edge): (u32, u32), f: impl Fn(&mut Self, &mut App, &mut Canvas, &Pen, i32) -> i32) -> i32 {
        let one = p.one(); let was = cv.clip; cv.clip = Rect::new(0, 0, 0, 0); let (n, m, goal) = (self.hot.len(), a.hits.len(), self.goal.take()); let h = f(self, a, cv, p, r.y + one) + 2 * one; self.hot.truncate(n); a.hits.truncate(m); (cv.clip, self.goal) = (was, goal);
        let r = Rect { h, ..r }; cv.round(r, 16.0 * p.k, ground, 1.0, 4.0); f(self, a, cv, p, r.y + one); cv.frame(r, 16.0 * p.k, p.k, edge); h
    }
    fn rows(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, x: i32, y: i32, w: i32, l: &[Row]) -> i32 {
        self.card(a, cv, p, x, y, w, |s, a, cv, p, mut y| { let (x, w) = (x + p.one(), w - 2 * p.one()); let from = y; for r in l { if s.there(a, r.key) { y += s.row(a, cv, p, r, x, y, w, y == from, false, 0.0); } } y - from })
    }
    fn schemes(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, x: i32, y: i32, w: i32) -> i32 {
        let z = |v| p.z(v); let k = p.k; let cw = (w - 2 * z(10.0)) / 3; let now = value(a, "colorScheme"); let one = p.one();
        for (i, (id, label)) in [("system", "System"), ("light", "Light"), ("dark", "Dark")].into_iter().enumerate() {
            let c = Rect::new(x + i as i32 * (cw + z(10.0)), y, cw, z(156.0)); let on = now == id; let hot = self.hot(a, cv, p, c, Hot::Do("scheme", id.into()));
            cv.round(c, 16.0 * k, mix(p.t.bg, p.t.fg, if hot { 0.06 } else { 0.03 }), 1.0, 4.0); cv.frame(c, 16.0 * k, if on { 2.0 } else { 1.0 } * k, if on { p.t.accent } else { p.t.line });
            let q = Rect::new(c.x + z(9.0), c.y + z(9.0), c.w - z(18.0), z(112.0)); let whole = cv.clip;
            let part = |cv: &mut Canvas, clip: Rect, (bg, line, bar, dot): (u32, u32, u32, u32)| {
                cv.clip = clip.cut(&whole); cv.round(q, 10.0 * k, bg, 1.0, 4.0); cv.fill(Rect::new(q.x + z(52.0), q.y, one, q.h), line);
                cv.frame(Rect::new(q.x + z(8.0), q.y + z(13.0), z(37.5), z(8.0)), 4.0 * k, k, line); for y in [32.0, 45.0] { cv.round(Rect::new(q.x + z(8.0), q.y + z(y), z(37.5), z(6.0)), 3.0 * k, bar, 1.0, 4.0); }
                let r = q.x + q.w - z(11.0); cv.round(Rect::new(r - z(73.0), q.y + z(19.0), z(73.0), z(10.0)), 4.0 * k, bar, 1.0, 4.0); for (y, w) in [(38.0, 95.0), (51.0, 65.8)] { cv.round(Rect::new(q.x + z(63.5), q.y + z(y), z(w), z(6.0)), 3.0 * k, bar, 1.0, 4.0); }
                let b = Rect::new(q.x + z(63.5), q.y + z(85.0), r - q.x - z(63.5), z(16.0)); cv.frame(b, 5.0 * k, k, line); cv.round(Rect::new(b.x + b.w - z(13.0), b.y + z(4.0), z(8.0), z(8.0)), 4.0 * k, dot, 1.0, 2.0); cv.frame(q, 10.0 * k, k, line); cv.clip = whole;
            };
            let (light, dark) = ((0xffffff, 0xdedee5, 0xe4e4e9, 0x4f55dd), (0x151515, 0x333333, 0x2c2c2c, p.t.accent)); let half = Rect { w: q.w / 2, ..q };
            match id { "light" => part(cv, q, light), "dark" => part(cv, q, dark), _ => { part(cv, half, light); part(cv, Rect { x: q.x + half.w, w: q.w - half.w, ..q }, dark); } }
            let tw = cv.width(label, MEDIUM, 12.0 * k); cv.text(c.x + (c.w - tw) / 2, c.y + z(142.2), label, MEDIUM, 12.0 * k, if on { p.t.fg } else { p.t.muted });
        }
        z(156.0)
    }
    fn gallery(&mut self, a: &mut App) {
        let is = format!("{}{}{}", a.set["colorScheme"], a.dark(), a.set["theme"]); if self.themed == is && !self.themes.is_empty() { return; } self.themed = is;
        let mut l: Vec<(String, String)> = THEMES.iter().map(|t| (t.0.into(), t.1.into())).collect(); let d = tv_core::util::config_dir().join("themes");
        let mut own: Vec<String> = std::fs::read_dir(&d).into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(str::to_owned)).filter(|n| !THEMES.iter().any(|t| t.0 == n)).collect(); own.sort();
        l.extend(own.into_iter().filter_map(|n| { let v = tv_core::config::read_json(&d.join(format!("{n}.json")))?; v["bg"].is_string().then(|| (n.clone(), v["label"].as_str().unwrap_or(&n).to_owned())) }));
        self.themes = l.into_iter().map(|(id, l)| { let t = crate::theme::of(&json!({ "theme": id, "colorScheme": if a.dark() { "dark" } else { "light" } })); (id, l, t) }).collect();
    }
    fn gallery_paint(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, x: i32, y: i32, w: i32) -> i32 {
        self.gallery(a); let z = |v| p.z(v); let k = p.k; let from = y;
        self.mark(cv, p, "#Themes", Rect::new(x, y, w, z(24.0)));
        cv.text(x + z(16.0), y + z(18.0), "Themes", SEMIBOLD, 16.0 * k, p.t.fg);
        let l = "Import theme"; let bw = cv.width(l, MEDIUM, 12.0 * k) + z(35.0); let b = Rect::new(x + w - z(16.0) - bw, y, bw, z(24.0)); let hot = self.hot(a, cv, p, b, Hot::Do("theme-file", String::new()));
        cv.round(b, 9.0 * k, if hot { p.t.hover } else { p.look().well() }, 1.0, 4.0); cv.frame(b, 9.0 * k, k, mix(p.t.bg, p.t.fg, 0.11)); cv.icon(b.x as f32 + 14.0 * k, b.y as f32 + 12.0 * k, icon("plus"), 12.0 * k, p.t.muted, false); cv.text(b.x + z(25.0), b.y + z(16.2), l, MEDIUM, 12.0 * k, p.t.fg);
        let mut y = y + z(36.0);
        if !self.theme_no.is_empty() { let l = self.theme_no.clone(); let (l, c) = l.strip_prefix("ok:").map_or((&*l, p.t.error), |l| (l, crate::theme::hex("#5cc98a").unwrap_or(p.t.fg))); cv.fit(x + z(16.0), y + z(10.0), w, l, REGULAR, 12.0 * k, c); y += z(22.0); }
        let cw = (w - 2 * z(10.0)) / 3; let now = value(a, "theme"); let list: Vec<(String, String, Theme)> = self.themes.clone();
        for (i, (id, label, t)) in list.iter().enumerate() {
            let c = Rect::new(x + (i % 3) as i32 * (cw + z(10.0)), y + (i / 3) as i32 * z(158.0), cw, z(148.0)); let on = now == *id; let hot = self.hot(a, cv, p, c, Hot::Do("theme", id.clone()));
            if c.y > cv.clip.y + cv.clip.h || c.y + c.h < cv.clip.y { continue; }
            cv.round(c, 16.0 * k, mix(p.t.bg, p.t.fg, if hot { 0.06 } else { 0.03 }), 1.0, 4.0); cv.frame(c, 16.0 * k, if on { 2.0 } else { 1.0 } * k, if on { p.t.accent } else { p.t.line });
            let q = Rect::new(c.x + z(9.0), c.y + z(9.0), c.w - z(18.0), z(100.0)); cv.round(q, 10.0 * k, t.bg, 1.0, 4.0); cv.frame(q, 10.0 * k, k, mix(t.bg, t.fg, 0.1));
            let mid = q.x + q.w / 2; for (j, c) in [t.bg, t.fg, t.accent].into_iter().enumerate() { let o = Rect::new(mid - z(48.0) + j as i32 * z(30.0), q.y + z(22.5), z(36.0), z(36.0)); cv.round(o.inset(-p.one()), 19.0 * k, mix(t.bg, t.fg, 0.14), 1.0, 2.0); cv.round(o, 18.0 * k, t.bg, 1.0, 2.0); cv.round(o.inset(z(2.0)), 16.0 * k, c, 1.0, 2.0); }
            for j in 0..6 { cv.round(Rect::new(mid - z(46.0) + j * z(16.0), q.y + z(72.5), z(12.0), z(5.0)), 2.0 * k, t.palette[1 + j as usize], 1.0, 2.0); }
            cv.fit(c.x + z(13.0), c.y + z(132.2), c.w - z(50.0), label, MEDIUM, 12.0 * k, p.t.fg);
            // One of the user's own can go again.
            let near = { let (mx, my) = a.pointer(); c.cut(&cv.clip).has(mx, my) }; if near && !THEMES.iter().any(|t| t.0 == id) { let b = Rect::new(c.x + c.w - z(if on { 58.0 } else { 34.0 }), c.y + z(115.0), z(26.0), z(26.0)); let over = self.hot(a, cv, p, b, Hot::Do("theme-del", id.clone())); if over { cv.round(b, 10.0 * k, p.t.hover, 1.0, 4.0); } cv.icon(b.x as f32 + 13.0 * k, b.y as f32 + 13.0 * k, icon("trash"), 14.0 * k, if over { p.t.error } else { p.t.muted }, false); }
            if on { cv.icon((c.x + c.w) as f32 - 21.0 * k, c.y as f32 + 128.0 * k, icon("check-circle"), 16.0 * k, p.t.accent, false); }
        }
        y + (list.len() as i32 + 2) / 3 * z(158.0) - z(10.0) - from
    }
    fn typography(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, x: i32, y: i32, w: i32) -> i32 {
        self.card(a, cv, p, x, y, w, |s, a, cv, p, y| {
            let (x, w) = (x + p.one(), w - 2 * p.one()); let (z, k, t, mut at) = (|v| p.z(v), p.k, &p.t, y); let sz = value(a, "fontSize").as_f64().unwrap_or(14.0) as f32 - 1.0; let lh = sz * value(a, "lineHeight").as_f64().unwrap_or(1.2) as f32 * 1.25;
            let q = Rect::new(x + z(12.0), at + z(12.0), w - z(24.0), z(26.0) + (4.0 * lh * k) as i32); cv.round(q, 10.0 * k, t.bg, 1.0, 4.0); cv.frame(q, 10.0 * k, k, t.border);
            for (i, l) in [&[("~/projects/terminalvibe ", t.muted), ("main", t.accent), (" $ npm run dev", t.fg)][..], &[("✓", 0x4fc6a0), (" ready in 412ms  →  http://localhost:6969", t.fg)], &[("The quick brown fox jumps over the lazy dog", t.fg)], &[("0O 1lI {} [] () => != === -> <= >=", t.fg)]].into_iter().enumerate() {
                let mut n = 0; for (l, c) in l { mono(cv, q.x + z(15.0) + (n as f32 * 0.6 * sz * k) as i32, q.y + z(13.0) + ((i as f32 + 0.72) * lh * k) as i32, q.w - z(20.0) - (n as f32 * 0.6 * sz * k) as i32, l, sz * k, *c); n += l.chars().count(); }
            }
            at += q.h + z(26.0);
            for r in &TYPE {
                if s.there(a, r.key) { at += s.row(a, cv, p, r, x, at, w, false, false, 0.0); }
                if r.key != "importFont" { continue; }
                cv.fill(Rect::new(x, at, w, p.one()), t.line); let own: Vec<String> = a.set["customFonts"].as_object().into_iter().flatten().map(|f| f.0.clone()).collect();
                if own.is_empty() { cv.text(x + z(16.0), at + z(23.0), "No custom fonts imported yet.", REGULAR, 11.0 * k, t.dim); at += z(37.5); continue; }
                at += z(9.0);
                for n in own { let r = Rect::new(x + z(16.0), at, w - z(32.0), z(32.0)); cv.round(r, 6.0 * k, mix(t.bg, 0, 0.2), 1.0, 4.0); cv.frame(r, 6.0 * k, k, t.border); cv.fit(r.x + z(10.0), r.y + z(20.2), z(220.0), &n, REGULAR, 12.0 * k, t.fg);
                    let rw = cv.width("Remove", REGULAR, 11.0 * k); let b = Rect::new(r.x + r.w - rw - z(16.0), r.y, rw + z(16.0), r.h); let hot = s.hot(a, cv, p, b, Hot::Do("unfont", n)); cv.text(b.x + z(6.0), r.y + z(20.0), "Remove", REGULAR, 11.0 * k, if hot { 0xff7777 } else { 0xee5555 }); at += z(38.0); }
                at += z(2.0);
            }
            at - y
        })
    }
    fn ssh(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, x: i32, y: i32, w: i32) -> i32 {
        self.need("ssh", shells::ssh_list);
        self.card(a, cv, p, x, y, w, |s, a, cv, p, y| {
            let (x, w) = (x + p.one(), w - 2 * p.one()); let (z, k, t, mut at) = (|v| p.z(v), p.k, &p.t, y); let hosts = s.hosts.clone();
            for h in &hosts {
                let g = |n: &str| h[n].as_str().unwrap_or(""); let name = g("name").to_owned(); let r = Rect::new(x, at, w, z(49.0));
                if s.host == name { cv.shade(r, t.accent, 0.08); } cv.fill(Rect { y: r.y + r.h - p.one(), h: p.one(), ..r }, t.line);
                cv.icon(x as f32 + 24.0 * k, at as f32 + 24.0 * k, icon("server"), 16.0 * k, t.muted, false); let nw = cv.text(x + z(42.0), at + z(28.6), &name, REGULAR, 12.5 * k, t.fg);
                let to = format!("{}{}{}", if g("user").is_empty() { String::new() } else { format!("{}@", g("user")) }, if g("hostName").is_empty() { &name } else { g("hostName") }, if g("port").is_empty() || g("port") == "22" { String::new() } else { format!(":{}", g("port")) });
                let mut right = x + w - z(16.0); let own = h["editable"] == true; if !own { s.hot(a, cv, p, r, Hot::Do("ssh-own", String::new())); }
                for (n, glyph) in [("ssh-del", "trash"), ("ssh-edit", "pencil-simple"), ("ssh-test", "arrows-clockwise")] { if !own && n != "ssh-test" { continue; } s.small(a, cv, p, Rect::new(right - z(28.0), at + z(10.0), z(28.0), z(28.0)), glyph, n == "ssh-del", Hot::Do(n, name.clone())); right -= z(38.0); }
                if let Some(v) = s.tests.get(&name).cloned() {
                    let (g, l, c) = if v["testing"] == true { ("circle-notch", "Testing".to_owned(), t.muted) } else if v["ok"] == true { ("check-circle", format!("{} ms", v["ms"]), 0x4fc6a0) } else { ("warning-circle", v["message"].as_str().unwrap_or("").to_owned(), t.error) };
                    let lw = cv.width(&l, REGULAR, 11.5 * k).min(z(220.0)); cv.fit(right - lw, at + z(28.2), lw + 1, &l, REGULAR, 11.5 * k, c); cv.icon((right - lw) as f32 - 12.0 * k, at as f32 + 24.0 * k, icon(g), 13.0 * k, c, false); right -= lw + z(26.0);
                }
                if to != name { let l = if a.set["streamerSettings"]["enabled"] == true { "•".repeat(to.chars().count()) } else { to }; cv.fit(x + z(52.0) + nw, at + z(28.6), right - x - z(60.0) - nw, &l, REGULAR, 11.5 * k, t.dim); }
                at += r.h;
            }
            let edit = !s.host.is_empty(); let mut right = x + w - z(16.0); let top = at + z(14.0);
            right = s.button(a, cv, p, right, top + z(3.0), if edit { "Save" } else { "Add host" }, "", Hot::Do("ssh-save", String::new())) - z(8.0); if edit { right = s.button(a, cv, p, right, top, "Cancel", "", Hot::Do("ssh-shut", String::new())) - z(8.0); }
            let room = right - x - z(16.0) - z(88.0); let n = room * 217 / 521;
            s.fields.entry("sshPort".into()).or_insert_with(|| Field { text: "22".into(), cur: 2, all: false, ..Default::default() });
            s.input(a, cv, p, Rect::new(x + z(16.0), top, n, z(34.0)), "sshName", "Name, e.g. phone", false); s.input(a, cv, p, Rect::new(x + z(24.0) + n, top, room - n, z(34.0)), "sshHost", "user@192.168.1.10", false); s.input(a, cv, p, Rect::new(right - z(72.0), top, z(72.0), z(34.0)), "sshPort", "22", false);
            at = top + z(34.0); if !s.host_no.is_empty() { let l = s.host_no.clone(); cv.fit(x + z(16.0), at + z(18.0), w - z(32.0), &l, REGULAR, 12.0 * k, t.error); at += z(20.0); }
            let b = at + z(20.4); let mut tx = x + z(16.0); tx += cv.text(tx, b, "Saved to ", REGULAR, 11.5 * k, t.dim); mono(cv, tx, b, z(100.0), "~/.ssh/config", 11.0 * k, t.muted); tx += (13.0 * 6.6 * k) as i32; cv.text(tx, b, ". Open one from the tab bar's right-click menu.", REGULAR, 11.5 * k, t.dim);
            at + z(39.3) - y
        })
    }
    fn mcps(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, x: i32, y: i32, w: i32) -> i32 {
        self.need("mcp", mcps_now); let (z, k, t, mut top) = (|v| p.z(v), p.k, &p.t, y);
        cv.fit(x, top + z(13.0), w, "Tools for your agents. A server is set up once here, and every chat gets it, whichever agent runs in it.", REGULAR, 12.5 * k, t.muted); top += z(30.0);
        top += self.card(a, cv, p, x, top, w, |s, a, cv, p, y| {
            let (x, w) = (x + p.one(), w - 2 * p.one()); let mut at = y; let l = s.mcp.0.clone();
            for v in &l {
                let name = v["name"].as_str().unwrap_or("").to_owned(); let r = Rect::new(x, at, w, z(57.0)); let on = v["enabled"] != false; let web = v["url"].is_string();
                if s.mcp.2 == name { cv.shade(r, t.accent, 0.08); } cv.fill(Rect { y: r.y + r.h - p.one(), h: p.one(), ..r }, t.line); cv.icon(x as f32 + 24.0 * k, at as f32 + 28.0 * k, icon(if web { "globe" } else { "terminal-window" }), 16.0 * k, t.muted, false);
                let mut right = x + w - z(16.0); let sw = Rect::new(right - z(30.0), at + z(19.0), z(30.0), z(18.0)); s.hot(a, cv, p, sw, Hot::Do("mcp-flip", name.clone())); Self::switch(cv, p, sw.x, sw.y, on, 0.0); right -= z(48.0);
                for (n, glyph) in [("mcp-del", "trash"), ("mcp-edit", "pencil-simple"), ("mcp-test", "arrows-clockwise")] { s.small(a, cv, p, Rect::new(right - z(28.0), at + z(14.0), z(28.0), z(28.0)), glyph, n == "mcp-del", Hot::Do(n, name.clone())); right -= z(34.0); }
                let key = format!("mcp:{name}"); if let Some(v) = s.tests.get(&key).cloned() {
                    let n = v["tools"].as_array().map_or(0, Vec::len); let (g, l, c) = if v["testing"] == true { ("circle-notch", "Starting it…".to_owned(), t.muted) } else if v["ok"] == true { ("check-circle", format!("{n} tool{}", if n == 1 { "" } else { "s" }), 0x4fc6a0) } else { ("warning-circle", v["message"].as_str().unwrap_or("").to_owned(), t.error) };
                    let lw = cv.width(&l, REGULAR, 11.5 * k).min(z(250.0)); let lx = right - lw - z(4.0); s.hot(a, cv, p, Rect::new(lx, at + z(16.0), lw, z(24.0)), Hot::Do("", key)); cv.fit(lx, at + z(32.2), lw + 1, &l, REGULAR, 11.5 * k, c); cv.icon(lx as f32 - 12.0 * k, at as f32 + 28.0 * k, icon(g), 13.0 * k, c, false); right = lx - z(24.0);
                }
                let (what, vars) = tv_core::mcps::shown(v); let n = v[if web { "headers" } else { "env" }].as_object().map_or(0, |o| o.len()); let _ = vars; let more = if n == 0 { what } else { format!("{what}  ·  {n} {}{}", if web { "header" } else { "variable" }, if n == 1 { "" } else { "s" }) };
                cv.fit(x + z(42.0), at + z(24.4), right - x - z(50.0), &name, MEDIUM, 12.5 * k, if on { t.fg } else { t.muted }); cv.fit(x + z(42.0), at + z(42.6), right - x - z(50.0), &more, REGULAR, 11.5 * k, t.dim); at += r.h;
            }
            let edit = !s.mcp.2.is_empty(); let (l, r) = (x + z(16.0), x + w - z(16.0)); at += z(14.0); let n = z(170.0).min((r - l) / 3);
            s.input(a, cv, p, Rect::new(l, at, n, z(34.0)), "mcpName", "Name, e.g. github", false); s.input_as(a, cv, p, Rect::new(l + n + z(8.0), at, r - l - n - z(8.0), z(34.0)), "mcpWhat", "npx -y @some/server, https://example.com/mcp, or JSON", false, 1); at += z(42.0);
            let web = s.field("mcpWhat").trim_start().starts_with("http"); let mut right = s.button(a, cv, p, r, at + z(3.0), if edit { "Save" } else { "Add server" }, "", Hot::Do("mcp-save", String::new())) - z(8.0); if edit { right = s.button(a, cv, p, right, at, "Cancel", "", Hot::Do("mcp-shut", String::new())) - z(8.0); }
            let seen = s.on == "mcpVars"; s.input_as(a, cv, p, Rect::new(l, at, right - l, z(34.0)), "mcpVars", if web { "Headers, e.g. Authorization: Bearer …" } else { "Variables, e.g. API_KEY=…" }, false, if seen { 1 } else { 2 }); at += z(34.0);
            if !s.mcp.3.is_empty() { let e = s.mcp.3.clone(); cv.fit(l, at + z(18.0), r - l, &e, REGULAR, 12.0 * k, t.error); at += z(20.0); }
            cv.fit(l, at + z(20.4), r - l, "JSON from a server's page can be pasted whole into the second field. Chats get changes when their agent starts again.", REGULAR, 11.5 * k, t.dim); at + z(36.0) - y
        });
        if !self.mcp.1.is_empty() {
            top += z(24.0); cv.text(x, top + z(12.0), "Found in your agents", MEDIUM, 13.0 * k, t.fg); top += z(26.0);
            top += self.card(a, cv, p, x, top, w, |s, a, cv, p, y| {
                let (x, w) = (x + p.one(), w - 2 * p.one()); let mut at = y; let l = s.mcp.1.clone(); let last = l.len().saturating_sub(1);
                for (i, v) in l.iter().enumerate() {
                    let name = v["name"].as_str().unwrap_or("").to_owned(); if i < last { cv.fill(Rect::new(x, at + z(56.0), w, p.one()), t.line); } cv.icon(x as f32 + 24.0 * k, at as f32 + 28.0 * k, icon(if v["url"].is_string() { "globe" } else { "terminal-window" }), 16.0 * k, t.muted, false);
                    let right = s.button(a, cv, p, x + w - z(16.0), at + z(11.0), "Give to all", "", Hot::Do("mcp-take", name.clone())); cv.fit(x + z(42.0), at + z(24.4), right - x - z(50.0), &name, MEDIUM, 12.5 * k, t.fg);
                    cv.fit(x + z(42.0), at + z(42.6), right - x - z(50.0), &format!("{} only  ·  {}", v["from"].as_str().unwrap_or(""), tv_core::mcps::shown(v).0), REGULAR, 11.5 * k, t.dim); at += z(57.0);
                }
                at - y
            });
        }
        top - y
    }
    fn mcp_form(&mut self, was: &str, name: &str, what: &str, vars: &str) { self.mcp.2 = was.into(); self.mcp.3.clear(); for (id, t) in [("mcpName", name), ("mcpWhat", what), ("mcpVars", vars)] { self.fields.insert(id.into(), Field { text: t.into(), cur: t.len(), all: false, ..Default::default() }); } }
    /// It was tried, or did not work.
    fn mcp_done(&mut self, r: Result<(), String>) -> bool { let ok = r.is_ok(); if let Err(e) = r { self.mcp.3 = e; } let v = mcps_now(); self.mcp_told(&v); ok }
    fn mcp_told(&mut self, v: &Value) { (self.mcp.0, self.mcp.1) = (v[0].as_array().cloned().unwrap_or_default(), v[1].as_array().cloned().unwrap_or_default()); }
    fn mcp_try(&mut self, n: String) { self.tests.insert(format!("mcp:{n}"), json!({ "testing": true })); ask("mcp-test", move || json!([n, tv_core::mcps::probe(&n)])); }
    fn keys(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, x: i32, y: i32, w: i32) -> i32 {
        self.card(a, cv, p, x, y, w, |s, a, cv, p, y| {
            let (x, w) = (x + p.one(), w - 2 * p.one()); let (z, k, t, mut at) = (|v| p.z(v), p.k, &p.t, y + z_(p, 10.0)); s.input(a, cv, p, Rect::new(x + z(16.0), at, w - z(32.0), z(34.0)), "keys", "Search shortcuts…", true); at += z(42.0);
            let q = s.field("keys").trim().to_lowercase(); let mut any = false;
            for (id, _, name) in crate::SHORTCUTS {
                let l = a.key_label(id); if !q.is_empty() && !name.to_lowercase().contains(&q) && !l.to_lowercase().contains(&q) { continue; } any = true;
                let r = Rect::new(x + z(16.0), at, w - z(32.0), z(44.0)); at += r.h; s.mark(cv, p, &format!("key:{id}"), r); if r.y > cv.clip.y + cv.clip.h || r.y + r.h < cv.clip.y { continue; }
                cv.fill(Rect { y: r.y + r.h - p.one(), h: p.one(), ..r }, t.line); cv.text(r.x, r.y + z(26.0), name, REGULAR, 13.0 * k, t.fg);
                let on = s.rec.filter(|c| c.0 == *id).map(|c| c.1); let l = match on { Some(m) if m.is_empty() => "Press a key…".into(), Some(m) => format!("{}…", crate::keys::label(&crate::keys::with(m, ""))), None if l.is_empty() => "Not set".into(), None => l };
                let kw = (l.chars().count() as f32 * 6.6 * k) as i32 + z(22.0); let b = Rect::new(r.x + r.w - z(32.0) - kw, r.y + z(7.5), kw, z(28.0)); let hot = s.hot(a, cv, p, b, Hot::Do("rec", (*id).into()));
                cv.round(b, 14.0 * k, mix(t.bg, t.fg, 0.03), 1.0, 4.0); cv.frame(b, 14.0 * k, k, if on.is_some() { t.accent } else { mix(t.bg, t.fg, if hot { 0.24 } else { 0.14 }) }); mono(cv, b.x + z(11.0), b.y + z(18.0), kw, &l, 11.0 * k, if on.is_some() { t.accent } else if hot { t.fg } else { t.muted });
                s.small(a, cv, p, Rect::new(r.x + r.w - z(28.0), r.y + z(7.5), z(28.0), z(28.0)), "arrow-u-up-left", false, Hot::Do("unkey", (*id).into()));
            }
            if !any { let l = "No shortcuts match your search"; let tw = cv.width(l, REGULAR, 12.0 * k); cv.text(x + (w - tw) / 2, at + z(24.0), l, REGULAR, 12.0 * k, t.dim); at += z(44.0); }
            let l = "Reset to defaults"; let tw = cv.width(l, REGULAR, 12.0 * k); let b = Rect::new(x + w - z(24.0) - tw, at + z(8.0), tw + z(12.0), z(26.0)); s.mark(cv, p, "key:", b); let hot = s.hot(a, cv, p, b, Hot::Do("unkeys", String::new())); cv.text(b.x + z(4.0), b.y + z(17.0), l, REGULAR, 12.0 * k, if hot { t.accent } else { t.muted });
            at + z(42.0) - y
        })
    }
    fn skills(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, x: i32, y: i32, w: i32) -> i32 {
        self.need("skills", skills::list); let (z, k, t, mut at) = (|v| p.z(v), p.k, &p.t, y);
        let known = self.skills.is_some(); let all = self.skills.take().unwrap_or_default(); let count = all.len().to_string(); let mut right = x + w;
        for (n, g) in [("skill-look", "arrows-clockwise"), ("skill-dir", "folder-open")] { let b = Rect::new(right - z(32.0), at, z(32.0), z(32.0)); self.small(a, cv, p, b, g, false, Hot::Do(n, String::new())); cv.frame(b, 16.0 * k, k, t.border); right -= z(40.0); }
        let segs = [("All", true), ("Active", false), ("Disabled", false)]; let wide: Vec<i32> = segs.iter().map(|s| cv.width(s.0, MEDIUM, 11.5 * k) + z(18.0) + if s.1 && !all.is_empty() { cv.width(&count, REGULAR, 11.5 * k) + z(5.0) } else { 0 }).collect();
        let r = Rect::new(right - wide.iter().sum::<i32>() - z(10.0), at, wide.iter().sum::<i32>() + z(10.0), z(32.0)); cv.round(r, 16.0 * k, t.surface, 1.0, 4.0); cv.frame(r, 16.0 * k, k, t.line); let mut sx = r.x + z(3.0);
        for (i, s) in segs.iter().enumerate() { let b = Rect::new(sx, at + z(3.0), wide[i], z(26.0)); let on = self.skill_kind == i; let hot = self.hot(a, cv, p, b, Hot::Do("skill-kind", i.to_string())); if on { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } let tw = cv.text(b.x + z(9.0), b.y + z(17.0), s.0, MEDIUM, 11.5 * k, if on || hot { t.fg } else { t.muted }); if s.1 && !all.is_empty() { cv.text(b.x + z(14.0) + tw, b.y + z(17.0), &count, REGULAR, 11.5 * k, t.dim); } sx += wide[i] + z(2.0); }
        self.input(a, cv, p, Rect::new(x, at, r.x - x - z(8.0), z(32.0)), "skills", "Filter skills by name or description…", true); at += z(42.0);
        if !self.skill_no.is_empty() { let l = self.skill_no.clone(); cv.fit(x, at + z(12.0), w, &l, REGULAR, 12.0 * k, t.error); at += z(24.0); }
        let q = self.field("skills").trim().to_lowercase(); let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_owned(); let from = |v: &Value| v["sources"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(" · ");
        let list: Vec<&Value> = all.iter().filter(|v| (self.skill_kind != 1 || v["enabled"] == true) && (self.skill_kind != 2 || v["enabled"] != true) && (q.is_empty() || format!("{} {} {} {}", s(v, "name"), s(v, "description"), from(v), s(v, "path")).to_lowercase().contains(&q))).collect();
        let kind = self.skill_kind;
        at += self.card_on(a, cv, p, Rect::new(x, at, w, 0), (t.bg, t.border), |me, a, cv, p, y| {
            let (x, w) = (x + p.one(), w - 2 * p.one()); let mut at = y; if list.is_empty() { let l = if !known { "Loading skills…" } else if !q.is_empty() || kind != 0 { "No skills match your filter" } else { "No skills found" }; let tw = cv.width(l, REGULAR, 12.0 * k); cv.text(x + (w - tw) / 2, at + z(34.0), l, REGULAR, 12.0 * k, t.dim); return z(60.0); }
            for v in &list {
                let on = v["enabled"] == true; let r = Rect::new(x, at, w, z(59.0)); at += r.h; if r.y > cv.clip.y + cv.clip.h || r.y + r.h < cv.clip.y { continue; } let first = r.y == y; let down = if first { 0.0 } else { 0.5 };
                let over = me.hot(a, cv, p, r, Hot::Do("", String::new())); let sw = Rect::new(r.x + w - z(56.0), r.y, z(56.0), r.h); let flip = me.hot(a, cv, p, sw, Hot::Do("skill", s(v, "id"))); let file = s(v, "skillFile"); let fr = Rect::new(r.x + w - z(82.0), r.y + z(16.5 + down), z(26.0), z(26.0)); let look = !file.is_empty() && me.hot(a, cv, p, fr, Hot::Do("skill-file", file.clone())); let over = over || flip || look;
                let ground = if over { mix(t.bg, t.hover, 0.55) } else { t.bg }; if over { cv.fill(Rect { y: r.y + if first { z(12.0) } else { 0 }, h: r.h - if first { z(12.0) } else { 0 }, ..r }, ground); if first { cv.round(Rect { h: z(30.0), ..r }, 15.0 * k, ground, 1.0, 4.0); } } if !first { cv.fill(Rect { h: p.one(), ..r }, t.line); }
                let dim = if v["conflict"] == true { 0.55 } else { 0.0 }; let q = Rect::new(r.x + w - z(46.0), r.y + z(20.5 + down), z(30.0), z(18.0)); Self::switch(cv, p, q.x, q.y, on, dim);
                let mut right = q.x - z(10.0); if !file.is_empty() { if look { cv.round(fr, 10.0 * k, t.hover, 1.0, 4.0); } cv.icon(fr.x as f32 + 13.0 * k, fr.y as f32 + 13.0 * k, icon("file-text"), 14.0 * k, if look { t.fg } else if over { t.muted } else { mix(ground, t.muted, 0.5) }, false); right = fr.x - z(10.0); }
                let chip = |cv: &mut Canvas, x: i32, y: i32, l: &str, c: u32| { let w = cv.width(l, REGULAR, 10.5 * k) + z(12.0); cv.round(Rect::new(x, y, w, z(20.0)), 6.0 * k, t.hover, 1.0, 4.0); cv.text(x + z(6.0), y + z(13.6), l, REGULAR, 10.5 * k, c); w };
                let l = from(v); if !l.is_empty() { let cw = cv.width(&l, REGULAR, 10.5 * k) + z(12.0); chip(cv, right - cw, r.y + z(19.6 + down), &l, t.muted); right -= cw; }
                let nw = cv.text(r.x + z(14.0), r.y + z(24.0), &s(v, "name"), MEDIUM, 12.5 * k, if on { t.fg } else { t.muted }); let mut cx = r.x + z(21.0) + nw; if v["bundled"] == true { cx += chip(cv, cx, r.y + z(10.0), "Bundled", t.muted) + z(6.0); } if v["conflict"] == true { chip(cv, cx, r.y + z(10.0), "Conflict", t.error); }
                cv.fit(r.x + z(14.0), r.y + z(44.4), right - r.x - z(26.0), &s(v, "description"), REGULAR, 11.5 * k, if on { t.muted } else { t.dim });
            }
            at - y
        });
        if known { self.skills = Some(all); }
        cv.icon(x as f32 + 6.5 * k, at as f32 + 18.5 * k, icon("info"), 13.0 * k, t.muted, false); cv.fit(x + z(20.0), at + z(22.6), w - z(20.0), "Changes take effect in new agent sessions. Chat threads include TerminalVibe orchestration automatically.", REGULAR, 11.5 * k, t.dim);
        at + z(30.0) - y
    }
    fn usage(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, x: i32, y: i32, w: i32) -> i32 {
        self.card(a, cv, p, x, y, w, |s, a, cv, p, y| {
            let (x, w) = (x + p.one(), w - 2 * p.one()); let (z, k) = (|v| p.z(v), p.k); s.input(a, cv, p, Rect::new(x + z(12.0), y + z(10.0), w - z(24.0), z(34.0)), "usage", "Search commands…", false);
            let q = s.field("usage").trim().to_lowercase(); let mut at = y + z(58.0);
            for l in USAGE.trim_end().lines() { let mut left = q.chars().peekable(); for c in l.to_lowercase().chars() { if left.peek() == Some(&c) { left.next(); } } if left.peek().is_none() && at < cv.clip.y + cv.clip.h + z(20.0) && at > cv.clip.y - z(20.0) { mono(cv, x + z(14.0), at + z(12.8), w - z(20.0), l, 11.5 * k, p.t.muted); } at += z(18.7); }
            at + z(14.0) - y
        })
    }
    /// What a secret of the phone's looks like: hidden in streamer mode, until it is clicked.
    fn hides(&self, what: &str) -> bool { crate::veil::on() && !self.bare.contains(what) }
    fn phone(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, x: i32, y: i32, w: i32) -> i32 {
        self.need("phone", tv_core::mobile::pairing); if cfg!(windows) { self.need("wall", tv_core::mobile::firewall); }
        self.card(a, cv, p, x, y, w, |s, a, cv, p, y| {
            let (x, w) = (x + p.one(), w - 2 * p.one()); let (z, k, t, mut at) = (|v| p.z(v), p.k, &p.t, y); let v = s.pair.clone().unwrap_or(json!({ "wait": true })); let line = |cv: &mut Canvas, y: i32| cv.fill(Rect::new(x, y - p.one(), w, p.one()), t.line);
            if v.is_null() { cv.icon(x as f32 + 24.0 * k, at as f32 + 20.0 * k, icon("warning-circle"), 16.0 * k, t.muted, false); let n = said(cv, x + z(42.0), at + z(24.2), z(100.0), "Off", 12.5 * k, t.fg); mono(cv, x + z(52.0) + n, at + z(24.2), w - z(68.0) - n, "Set \"enabled\": true in mobile.json and restart", 11.5 * k, t.dim); at += z(40.0); line(cv, at); }
            if let Some((n, l)) = s.code.clone() {
                let b = Rect::new(x + z(16.0), at + z(14.0), z(132.0), z(132.0)); cv.round(b, 16.0 * k, 0xffffff, 1.0, 4.0); let side = z(120.0); let from = (b.x + z(6.0), b.y + z(6.0)); let hidden = s.hides("qr"); let all = n + 4; let spot = |i: usize| (i * side as usize / all) as i32;
                if hidden { cv.hush(Rect::new(from.0 + z(4.0), from.1 + z(4.0), side - z(8.0), side - z(8.0)), 30.0 * k, 0, (true, true), from.0); }
                else { for r in 0..n { for c in 0..n { if l[r * n + c] { let (r, c) = (r + 2, c + 2); cv.fill(Rect::new(from.0 + spot(c), from.1 + spot(r), spot(c + 1) - spot(c), spot(r + 1) - spot(r)), 0); } } } }
                if crate::veil::on() { s.hot(a, cv, p, b, Hot::Do("bare", "qr".into())); }
                let (tx, room) = (b.x + b.w + z(16.0), x + w - z(16.0) - b.x - b.w - z(16.0)); let mut l: Vec<Vec<(&str, bool)>> = vec![vec![]]; let mut used = 0; for (word, strong) in "Open TerminalVibe mobile and tap".split(' ').map(|w| (w, false)).chain([("Scan", true), ("QR", true), ("code,", true)]).chain("or point your phone camera at it.".split(' ').map(|w| (w, false))) { let n = cv.width(word, if strong { MEDIUM } else { REGULAR }, 12.0 * k) + z(3.2); if used + n > room && used > 0 { l.push(vec![]); used = 0; } used += n; l.last_mut().unwrap().push((word, strong)); }
                let tall = z(18.2) + z(4.0) + z(17.4) * l.len() as i32; let mut ty = b.y + (b.h - tall) / 2; cv.text(tx, ty + z(13.6), "Scan to pair", MEDIUM, 13.0 * k, t.fg); ty += z(22.2);
                for r in l { let mut wx = tx; for (word, strong) in r { let (main, tail) = if strong { word.strip_suffix(',').map_or((word, ""), |m| (m, ",")) } else { (word, "") }; wx += cv.text(wx, ty + z(12.8), main, if strong { MEDIUM } else { REGULAR }, 12.0 * k, if strong { t.fg } else { t.muted }); if !tail.is_empty() { wx += cv.text(wx, ty + z(12.8), tail, REGULAR, 12.0 * k, t.muted); } wx += z(3.2); } ty += z(17.4); }
                at += z(161.0); line(cv, at);
            }
            let port = v["port"].as_i64().unwrap_or(0); let key = v["token"].as_str().unwrap_or("").to_owned(); let mut rows: Vec<(&str, String, String, u8)> = vec![];
            if v["port"].is_number() {
                let l = v["addresses"].as_array().cloned().unwrap_or_default(); for x in &l { rows.push(("globe", "Address".into(), x.as_str().unwrap_or("").into(), 1)); } if l.is_empty() { rows.push(("warning-circle", "Address".into(), format!("No network found · port {port}"), 0)); }
                if v["listening"] != true { rows.push(("warning-circle", "Not running".into(), format!("Port {port} may be in use"), 0)); }
                if s.wall.is_object() { let (b, o) = (s.wall["blocked"] == true, s.wall["allowed"] == true); rows.push(if o && !b { ("check-circle", "Firewall".into(), format!("Port {port} open"), 3) } else { ("warning-circle", "Firewall".into(), if b { "Windows Firewall blocks the phone".into() } else { format!("Port {port} not open") }, 4) }); }
                rows.push(("lock", "Key".into(), key, 2));
            }
            for (glyph, name, v, kind) in rows {
                let h = if matches!(kind, 0 | 3) { z(41.0) } else { z(49.0) }; let mid = at + (h - p.one()) / 2; let base = mid + z(4.2); let ink = match kind { 3 => 0x5fd38d, 4 => t.error, _ => t.muted }; cv.icon(x as f32 + 24.0 * k, mid as f32, icon(glyph), 16.0 * k, ink, false);
                let mut right = x + w - z(16.0); if kind == 2 { s.small(a, cv, p, Rect::new(right - z(28.0), mid - z(14.0), z(28.0), z(28.0)), "arrows-clockwise", false, Hot::Do("newkey", String::new())); right -= z(38.0); }
                if matches!(kind, 1 | 2) { s.small(a, cv, p, Rect::new(right - z(28.0), mid - z(14.0), z(28.0), z(28.0)), "copy", false, Hot::Do(if kind == 1 { "copyaddress" } else { "copykey" }, v.clone())); right -= z(38.0); }
                if kind == 4 { let l = if s.asking { "Waiting for Windows…" } else { "Allow" }; let bw = cv.width(l, MEDIUM, 13.0 * k) + z(26.0); let b = Rect::new(right - bw, mid - z(14.0), bw, z(28.0)); let hot = !s.asking && s.hot(a, cv, p, b, Hot::Do("wall", String::new())); if hot { cv.round(b, 14.0 * k, t.hover, 1.0, 4.0); } cv.frame(b, 14.0 * k, k, if hot { t.muted } else { t.border }); cv.text(b.x + z(13.0), mid + z(4.6), l, MEDIUM, 13.0 * k, if s.asking { t.dim } else { t.fg }); right -= bw + z(10.0); }
                let n = said(cv, x + z(42.0), base, z(160.0), &name, 12.5 * k, t.fg); let from = x + z(52.0) + n; let secret = matches!(kind, 1 | 2); let shown = if secret && s.hides(&v) { crate::veil::whole(&v) } else { v.clone() }; let vw = said(cv, from, base, right - from, &shown, 11.5 * k, t.dim);
                if secret && crate::veil::on() { s.hot(a, cv, p, Rect::new(from, mid - z(10.0), vw.min(right - from), z(20.0)), Hot::Do("bare", v)); } at += h; line(cv, at);
            }
            // One line, or two when it is narrow.
            let mut tx = x + z(16.0); let mut b = at + z(12.0); for word in "Scan the QR code or enter the address and key in TerminalVibe mobile. Saved in".split(' ') { let n = cv.width(word, REGULAR, 11.5 * k); if tx + n > x + w - z(16.0) { tx = x + z(16.0); b += z(17.0); } tx += cv.text(tx, b, word, REGULAR, 11.5 * k, t.dim) + z(3.1); }
            let f = "~/.terminalvibe/mobile.json"; let n = (f.len() as f32 * 6.6 * k) as i32; if tx + n > x + w - z(16.0) { tx = x + z(16.0); b += z(17.0); } let n = said(cv, tx, b, n + z(8.0), f, 11.0 * k, t.muted); cv.text(tx + n, b, ".", REGULAR, 11.5 * k, t.dim);
            b + z(18.0) - y
        })
    }

    // ── What is done ──
    fn act(&mut self, a: &mut App, what: &'static str, v: String) -> bool {
        match what {
            "scheme" => a.choose("colorScheme", json!(v)), "theme" => { self.theme_no.clear(); a.choose("theme", json!(v)); }
            "tint" => a.act(crate::app::Act::Tint(match &*v { "bg" => "bg", "fg" => "fg", _ => "accent" }), false), "untint" => a.set_tint(&v, ""), "tint.save" => a.prompt("Theme name", "", crate::app::Act::SaveTheme),
            "theme-del" => { a.warn("Delete theme?", format!("\u{1}{v}\u{2} and its file will be gone."), "Delete", crate::app::Act::DropTheme(v)); }
            "theme-file" => crate::files::choose(File::Theme), "speech" => a.mic_models(None), "voices" => a.open_voices(None), "browserGet" => match &*v { "stop" => a.stop_engine(), "drop" => { let n = tv_core::engine::version().unwrap_or_default(); let own = a.web.exe().is_some_and(|e| tv_core::engine::is_own(&e)); a.dialog = Some(Dialog { ready: true, title: Some(format!("Remove Chromium {n}?").into()), label: format!("{}Its files are deleted from TerminalVibe's own folder. Your logins on websites stay, and you can download it again at any time.", if own { "Open pages load again in another browser, if there is one. " } else { "" }), ok: "Remove", danger: true, act: Act::Sheet("browser-del".into()), ..Default::default() }) }, _ => a.get_engine() }, "importFont" => crate::files::choose(File::Font), "folder" => crate::files::choose(File::Folder), "picture" => crate::files::choose(if v == "chatBackgroundImage" { File::ChatBack } else { File::Back }),
            "unpicture" => a.choose(if v == "chatBackgroundImage" { "chatBackgroundImage" } else { "globalBackgroundImage" }, json!("")),
            "unfont" => { let mut f = a.set["customFonts"].clone(); f.as_object_mut().map(|f| f.shift_remove(&v)); if value(a, "fontFamily") == own_font(&v) { a.choose("fontFamily", json!(FONTS[0].1)); } a.choose("customFonts", f); }
            "mcp-flip" => { self.mcp_done(tv_core::mcps::flip(&v)); } "mcp-test" => self.mcp_try(v), "mcp-shut" => self.mcp_form("", "", "", ""),
            "mcp-edit" => if let Some(s) = self.mcp.0.iter().find(|s| s["name"] == v.as_str()).cloned() { let (what, vars) = tv_core::mcps::shown(&s); self.mcp_form(&v, &v, &what, &vars); self.on = "mcpWhat".into(); },
            "mcp-del" => a.dialog = Some(Dialog { ready: true, label: format!("Remove the MCP server \"{v}\"? New chats no longer get its tools."), ok: "Remove", danger: true, act: Act::Sheet(format!("mcp-del:{v}")), ..Default::default() }),
            "mcp-take" => if let Some(mut s) = self.mcp.1.iter().find(|s| s["name"] == v.as_str()).cloned() { s.as_object_mut().map(|o| o.shift_remove("from")); if self.mcp_done(tv_core::mcps::save(vec![s], "")) { self.mcp_try(v); } },
            "mcp-save" => { let l = match tv_core::mcps::typed(self.field("mcpName"), self.field("mcpWhat"), self.field("mcpVars")) { Ok(l) => l, Err(e) => { self.mcp.3 = e; return true; } }; let was = self.mcp.2.clone(); let names: Vec<String> = l.iter().filter_map(|s| s["name"].as_str().map(Into::into)).collect(); if self.mcp_done(tv_core::mcps::save(l, &was)) { self.mcp_form("", "", "", ""); for n in names { self.mcp_try(n); } } }
            "ssh-test" => { self.tests.insert(v.clone(), json!({ "testing": true })); ask("ssh-test", move || json!([v, shells::ssh_test(&v)])); }
            "ssh-edit" => if let Some(h) = self.hosts.iter().find(|h| h["name"] == v.as_str()).cloned() { let g = |k: &str| h[k].as_str().unwrap_or("").to_owned(); let to = format!("{}{}", if g("user").is_empty() { String::new() } else { g("user") + "@" }, if g("hostName").is_empty() { v.clone() } else { g("hostName") }); self.ssh_form(&v, &v, &to, if g("port").is_empty() { "22".into() } else { g("port") }.as_str()); self.on = "sshName".into(); },
            "ssh-shut" => self.ssh_form("", "", "", "22"),
            "ssh-del" => a.dialog = Some(Dialog { ready: true, label: format!("Delete SSH host \"{v}\" from ~/.ssh/config?"), ok: "Delete", danger: true, act: Act::Sheet(format!("ssh-del:{v}")), ..Default::default() }),
            "ssh-save" => { let e = shells::ssh_save(&json!({ "name": self.field("sshName"), "host": self.field("sshHost"), "port": self.field("sshPort") }), &self.host.clone()); match e.as_str() { Some(e) => self.host_no = e.into(), None => { self.ssh_form("", "", "", "22"); self.hosts_again(); } } }
            "rec" => self.rec = crate::SHORTCUTS.iter().find(|s| s.0 == v).map(|s| (s.0, ModifiersState::empty())),
            "unkey" => { let mut s = a.set["shortcuts"].clone(); if let (Some(o), Some(d)) = (s.as_object_mut(), crate::keys::standard(&v)) { o.insert(v, d); a.choose("shortcuts", s); } }
            "bare" => if !self.bare.remove(&v) { self.bare.insert(v); }, "copyaddress" | "copykey" => { crate::app::set_clip(v, false); a.say("Copied"); }
            "newkey" => a.dialog = Some(Dialog { ready: true, label: "Make a new key? Paired phones must enter the new one.".into(), ok: "New key", danger: true, act: Act::Sheet("newkey".into()), ..Default::default() }),
            "wall" => { self.asking = true; ask("wall", tv_core::mobile::allow_firewall); }
            "unkeys" => a.choose("shortcuts", crate::SHORTCUTS.iter().filter_map(|s| Some((s.0.to_owned(), crate::keys::standard(s.0)?))).collect::<serde_json::Map<_, _>>().into()),
            "skill-kind" => self.skill_kind = v.parse().unwrap_or(0), "skill-look" => ask("skills", skills::list), "skill-file" => { std::thread::spawn(move || tv_core::files::reveal(&json!(v))); }
            "skill-dir" => if let Some(d) = self.skills.iter().flatten().find_map(|s| s["path"].as_str()?.lines().next().filter(|l| !l.is_empty()).map(str::to_owned)) { std::thread::spawn(move || tv_core::files::reveal(&json!(d))); },
            "skill" => if let (false, Some(s)) = (self.busy, self.skills.iter().flatten().find(|s| s["id"] == v.as_str() && s["conflict"] != true)) { let on = s["enabled"] != true; self.busy = true; ask("skill", move || skills::set_enabled(&json!(v), &json!(on)).unwrap_or_else(|e| json!(e))); },
            _ => return self.prov_act(a, what, v),
        }
        true
    }
    fn ssh_form(&mut self, host: &str, name: &str, to: &str, port: &str) { self.host = host.into(); self.host_no.clear(); for (id, t) in [("sshName", name), ("sshHost", to), ("sshPort", port)] { self.fields.insert(id.into(), Field { text: t.into(), cur: t.len(), all: false, ..Default::default() }); } }
    fn hosts_again(&mut self) { ask("ssh", shells::ssh_list); ask("shells", shells_now); }
    fn open(&mut self, a: &App, key: &'static str) { let Some(at) = self.rects.get(key).copied() else { return }; self.pop = Some(Pop { key, at, list: self.options(a, key), sel: self.chosen(a, key), top: 0, tall: 0, moved: true }); }
    fn pick(&mut self, a: &mut App, i: usize) {
        let Some(o) = self.pop.take() else { return }; let Some(v) = o.list.get(i).map(|x| x.0.clone()) else { return };
        if o.key == "fontFamily" { if v == "__custom__" { let f = value(a, "fontFamily").as_str().unwrap_or("").to_owned(); self.fields.insert("ownFont".into(), Field { cur: f.len(), text: f, all: false, ..Default::default() }); self.on = "ownFont".into(); return; } self.fields.remove("ownFont"); }
        put(a, o.key, json!(v));
    }
    fn agents(&self) -> Vec<(String, String)> { self.prov.on().into_iter().map(|g| (g.id, g.name)).collect() }
    fn typed(&mut self, a: &mut App) {
        let t = self.field(&self.on).to_owned();
        match self.on.as_str() { "find" => self.search(a), k @ ("defaultTerminalPath" | "customSearchUrl" | "thread.branchPrefix" | "thread.titleWords") => put(a, k, json!(t.trim())), "ownFont" if !t.trim().is_empty() => put(a, "fontFamily", json!(t.trim())), _ => self.prov_typed() }
    }
    fn bound(&mut self, a: &mut App, id: &'static str, v: Value) { self.rec = None; bind(a, id, v); }
}
/// A key was recorded. Another shortcut that had it gets the old one.
pub fn bind(a: &mut App, id: &'static str, v: Value) {
        let mut s = a.set["shortcuts"].clone(); if !s.is_object() { s = json!({}); }
        let is = |s: &Value, id: &str| if s[id].is_object() { s[id].clone() } else { crate::keys::standard(id).unwrap_or_default() };
        if v["key"].is_string() { if let Some(o) = crate::SHORTCUTS.iter().find(|o| o.0 != id && crate::keys::same(&is(&s, o.0), &v)) { s[o.0] = is(&s, id); } }
        s[id] = v; a.choose("shortcuts", s);
}
/// As `mono`; how wide it is.
fn said(cv: &mut Canvas, x: i32, base: i32, w: i32, text: &str, sz: f32, c: u32) -> i32 { mono(cv, x, base, w, text, sz, c); (text.chars().count() as f32 * 0.6 * sz).round() as i32 }
fn z_(p: &Pen, v: f32) -> i32 { p.z(v) }
pub fn own_font(n: &str) -> String { format!("'{}', monospace", n.replace(['\'', '"'], "").trim()) }
fn mcps_now() -> Value { json!([tv_core::mcps::list(), tv_core::mcps::found()]) }
fn shells_now() -> Value { shells::list().iter().map(|s| s.json()).collect() }
fn models() -> Vec<(String, String)> { [("opus", "Claude Opus 5.6"), ("sonnet", "Claude Sonnet 5.6"), ("haiku", "Claude Haiku 5.5"), ("fable", "Claude Fable 5.2"), ("claude-opus-5-5", "Claude Opus 5.5"), ("claude-opus-5", "Claude Opus 5"), ("claude-opus-4-8", "Claude Opus 4.8"), ("claude-opus-4-7", "Claude Opus 4.7"), ("claude-opus-4-6", "Claude Opus 4.6"), ("claude-sonnet-5-5", "Claude Sonnet 5.5"), ("claude-sonnet-5", "Claude Sonnet 5"), ("claude-haiku-4-5", "Claude Haiku 4.5"), ("claude-fable-5-1", "Claude Fable 5.1"), ("claude-fable-5", "Claude Fable 5")].iter().map(|m| (format!("claude|{}", m.0), format!("Claude Code · {}", m.1))).collect() }

impl Sheet for Settings {
    fn anew(&mut self) { self.themes.clear(); }
    fn cursor(&self, _a: &App, p: u32) -> u8 { match p { 0 | 2 => 2, 1 => 1, _ => match self.hot.get(p.wrapping_sub(PART) as usize) { Some(Hot::Type(_)) => 1, Some(Hot::Do(n, _)) if n.is_empty() => 2, _ => 0 } } }
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        self.need("shells", shells_now); if CATS[self.cat].0 == "threads" && self.asked.insert("prov") { self.prov_look(false); }
        let p = Pen::of(a); let (z, k, t) = (|v| p.z(v), p.k, p.t.clone()); self.hot.clear(); self.rects.clear();
        let (sw, sh) = a.size; cv.frost(0.5); let (rw, rh) = ((sw - z(48.0)).min(z(1280.0)), (sh - z(80.0)).min(z(860.0))); let r = Rect::new((sw - rw) / 2, z(40.0) + (sh - z(80.0) - rh) / 2, rw, rh);
        a.hits.push((Rect::new(0, 0, sw, sh), Hit::Outside)); a.hits.push((r, Hit::Sheet(0)));  cv.round(r, 19.0 * k, t.bg, 1.0, 4.0);
        let narrow = sw < z(440.0); let nw = z(if narrow { 56.0 } else if sw <= z(700.0) { 160.0 } else { 240.0 }); let full = cv.clip;
        // The sections.
        cv.clip = Rect::new(r.x, r.y, nw + p.one(), r.h).cut(&full); cv.round(Rect { w: nw + z(40.0), ..r }, 19.0 * k, mix(t.bg, t.fg, 0.055), 1.0, 4.0); cv.fill(Rect::new(r.x + nw, r.y, p.one(), r.h), mix(t.bg, t.fg, 0.085)); let whole = r; let r = r.inset(p.one());
        let finding = !self.field("find").trim().is_empty(); let mut y = r.y + z(10.0);
        if !narrow {
            // No frame: it is the top of the list. "/" goes there from anywhere.
            let b = Rect::new(r.x + z(8.0), r.y + z(8.0), nw - z(17.0), z(32.0)); self.hot(a, cv, &p, b, Hot::Type("find".into())); let on = self.on == "find" && !self.fields.get("find").is_some_and(|f| f.off.get());
            cv.icon(b.x as f32 + 16.0 * k, b.y as f32 + 16.0 * k, SEARCH, 16.0 * k, t.muted, false); self.words(cv, &p, b.x + z(32.0), b.y + z(20.8), b.w - z(64.0), "find", "Search", on, 14.0, 0);
            if self.field("find").is_empty() && !on { let c = Rect::new(b.x + b.w - z(28.0), b.y + z(6.0), z(20.0), z(20.0)); cv.round(c, 6.0 * k, mix(t.bg, t.fg, 0.12), 1.0, 4.0); let w = cv.width("/", MEDIUM, 12.0 * k); cv.text(c.x + (c.w - w) / 2, c.y + z(14.4), "/", MEDIUM, 12.0 * k, t.muted); }
            else if !self.field("find").is_empty() { let c = Rect::new(b.x + b.w - z(29.0), b.y + z(5.0), z(22.0), z(22.0)); self.small(a, cv, &p, c, "x", false, Hot::Do("nofind", String::new())); }
            y = r.y + z(48.0);
        }
        let list = Rect::new(r.x, y, nw - p.one(), r.y + r.h - y); cv.clip = list.cut(&full); cv.reel(list, self.nav.1, 0, z(20.0)); let start = y; y -= self.nav.1;
        if finding && !narrow {
            let n = self.found.len(); cv.text(b_x(r, &p), y + z(13.0), &match n { 0 => "No settings found".into(), 1 => "1 result".into(), n => format!("{n} results") }, REGULAR, 12.0 * k, t.muted); y += z(24.0);
            for i in 0..n { let b = Rect::new(r.x + z(8.0), y, nw - z(17.0), z(48.0)); if b.y > r.y + r.h { break; } if self.hot(a, cv, &p, b, Hot::Found(i)) { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } let f = &self.found[i]; cv.fit(b.x + z(10.0), b.y + z(20.0), b.w - z(20.0), &f.name, REGULAR, 13.0 * k, t.fg); if !f.goal.is_empty() { cv.text(b.x + z(10.0), b.y + z(37.4), CATS[f.cat].1, REGULAR, 11.0 * k, t.muted); } y += z(52.0); }
        } else {
            for (i, c) in CATS.iter().enumerate() {
                if let Some(l) = match i { 0 => Some("App"), 4 => Some("Agents"), 8 => Some("System"), _ => None } { if i > 0 { y += z(if narrow { 6.0 } else { 12.0 }); if !narrow { cv.text(r.x + z(16.0), y + z(12.2), l, MEDIUM, 12.0 * k, t.muted); y += z(20.0); } } }
                let b = Rect::new(r.x + z(8.0), y, nw - z(17.0), z(32.0)); let hot = self.hot(a, cv, &p, b, Hot::Cat(i)); let on = i == self.cat; if on || hot { cv.round(b, 10.0 * k, mix(t.bg, t.fg, if on { 0.105 } else { 0.085 }), 1.0, 4.0); } let ink = if on || hot { t.fg } else { t.muted };
                cv.icon(b.x as f32 + 18.0 * k, b.y as f32 + 16.0 * k, icon(c.2), 16.0 * k, ink, false); if !narrow { cv.text(b.x + z(34.0), b.y + z(20.8), c.1, MEDIUM, 14.0 * k, ink); } y += z(36.0);
            }
        }
        // What is longer than the window is tall scrolls, under the search.
        let tall = (y + self.nav.1 + z(10.0) - start - list.h).max(0); if self.nav.1 > tall { a.again = true; } self.nav = (list, self.nav.1.min(tall), tall); cv.clip = full; p.bar(cv, Rect { h: list.h - z(if narrow { 0.0 } else { 14.0 }), ..list }, self.nav.1, tall);
        // Its name, and the way out.
        let c = Rect::new(r.x + nw, r.y, r.w - nw, r.h); let base = c.y + z(28.0); let mut x = c.x + z(20.0); x += cv.text(x, base, "Settings", MEDIUM, 14.0 * k, t.muted) + z(13.0); x += cv.text(x, base, "/", REGULAR, 14.0 * k, t.muted) + z(13.0); cv.text(x, base, CATS[self.cat].1, MEDIUM, 14.0 * k, t.fg);
        self.small(a, cv, &p, Rect::new(c.x + c.w - z(44.0), c.y + z(10.0), z(28.0), z(28.0)), "x", false, Hot::Shut);
        if !changed(a, self.cat).is_empty() && !narrow { let l = "Restore defaults"; let w = cv.width(l, MEDIUM, 12.0 * k) + z(34.0); let b = Rect::new(c.x + c.w - z(52.0) - w, c.y + z(10.0), w, z(28.0)); let hot = self.hot(a, cv, &p, b, Hot::Do("restore", String::new())); if hot { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } let ink = if hot { t.fg } else { t.muted }; cv.icon(b.x as f32 + 15.0 * k, b.y as f32 + 14.0 * k, icon("arrow-counter-clockwise"), 13.0 * k, ink, false); cv.text(b.x + z(26.0), b.y + z(18.2), l, MEDIUM, 12.0 * k, ink); }
        cv.fill(Rect::new(c.x, c.y + z(48.0) - p.one(), c.w, p.one()), t.line);
        // The section, which can be longer than its place.
        let v = Rect::new(c.x, c.y + z(48.0), c.w, c.h - z(48.0)); cv.clip = Rect { h: v.h - z(1.0), ..v }.cut(&full); let side = if sw <= z(700.0) { z(12.0) } else { (sw / 25).clamp(z(16.0), z(64.0)) }; let w = (v.w - 2 * side - z(8.0)).min(z(848.0)); let x = v.x + (v.w - z(8.0) - w) / 2; let was = self.top; cv.reel(Rect { h: v.h - z(1.0), ..v }, self.top, 0, z(20.0));
        let mut y = v.y + z(26.0) - self.top; let list = BITS[self.cat];
        for (i, b) in list.iter().enumerate() {
            if let Bit::Head(l, _) = b { self.mark(cv, &p, &format!("#{l}"), Rect::new(x, y, w, z(20.0))); cv.text(x + z(16.0), y + z(18.0), l, SEMIBOLD, 16.0 * k, t.fg); y += z(36.0); continue; }
            y += match b {
                Bit::Card(l) => self.rows(a, cv, &p, x, y, w, l), Bit::Schemes => self.schemes(a, cv, &p, x, y, w), Bit::Themes => self.gallery_paint(a, cv, &p, x, y, w), Bit::Type => self.typography(a, cv, &p, x, y, w), Bit::Ssh => self.ssh(a, cv, &p, x, y, w), Bit::Keys => self.keys(a, cv, &p, x, y, w), Bit::Skills => self.skills(a, cv, &p, x, y, w), Bit::Usage => self.usage(a, cv, &p, x, y, w), Bit::Mcps => self.mcps(a, cv, &p, x, y, w), Bit::Providers => self.providers(a, cv, &p, x, y, w), Bit::Phone => self.phone(a, cv, &p, x, y, w), Bit::Head(..) => 0,
                Bit::Streamer => self.card(a, cv, &p, x, y, w, |s, a, cv, p, y| {
                    let (x, w) = (x + p.one(), w - 2 * p.one()); let h = s.row(a, cv, p, &STREAMER[0], x, y, w, true, false, 0.0); let dim = if value(a, "streamer.enabled") == true { 0.0 } else { 0.5 }; let mut at = y + h;
                    cv.fill(Rect::new(x, at, w, p.one()), p.t.line); at += p.one(); for (i, r) in STREAMER[1..].iter().enumerate() { at += s.row(a, cv, p, r, x + p.z(28.0), at, w - p.z(44.0), i == 0, true, dim); } at - y
                }),
            };
            if i + 1 < list.len() { y += z(34.0); }
        }
        self.tall = (y + z(28.0) + self.top - v.y - v.h).max(0); if self.top > self.tall { self.top = self.tall; } if self.top != was { a.again = true; }
        cv.clip = full; p.bar(cv, Rect { h: v.h - z(16.0), ..v }, self.top, self.tall); p.edge(cv, whole);
        // The open list.
        if let Some(mut o) = self.pop.take() {
            let tall = z(28.0) * o.list.len() as i32 + z(10.0); let w = o.list.iter().map(|x| cv.width(&x.1, REGULAR, 12.5 * k) + z(if mark(o.key, x).is_some() { 52.0 } else { 28.0 })).max().unwrap_or(0).max(o.at.w); let below = sh - z(12.0) - o.at.y - o.at.h - z(5.0); let above = o.at.y - z(12.0) - z(5.0);
            let up = tall > below && above > below; let h = tall.min(z(320.0)).min(if up { above } else { below }).max(z(60.0)); let b = Rect::new(o.at.x + o.at.w - w, if up { o.at.y - z(5.0) - h } else { o.at.y + o.at.h + z(5.0) }, w, h);
            o.tall = tall - h; if std::mem::take(&mut o.moved) { let y = z(28.0) * o.sel as i32; o.top = o.top.clamp((y + z(28.0) + z(10.0) - h).max(0), y); } o.top = o.top.clamp(0, o.tall.max(0));
            cv.shadow(b, 12.0 * k, 24.0 * k, z(8.0), 0.4); cv.round(b, 12.0 * k, mix(t.bg, t.fg, 0.037), 1.0, 4.0); a.hits.push((Rect::new(0, 0, sw, sh), Hit::Sheet(2))); a.hits.push((b, Hit::Sheet(0))); cv.clip = b.inset(p.one()).cut(&full); cv.reel(b.inset(p.one()), o.top, z(12.0), z(12.0));
            for (i, x) in o.list.iter().enumerate() { let q = Rect::new(b.x + z(5.0), b.y + z(5.0) + z(28.0) * i as i32 - o.top, b.w - z(10.0), z(28.0)); let hot = self.hot(a, cv, &p, q, Hot::Pick(i)) || p.on(PART + self.hot.len() as u32 - 1); if hot || i == o.sel { cv.round(q, 10.0 * k, mix(t.bg, t.fg, if hot { 0.11 } else { 0.075 }), 1.0, 4.0); } let mut at = q.x + z(8.0); if let Some(m) = mark(o.key, x) { Self::mark_at(a, cv, &p, &m, at, q.y + z(6.0)); at += z(24.0); } cv.fit(at, q.y + z(18.4), q.x + q.w - z(4.0) - at, &x.1, REGULAR, 12.5 * k, t.fg); }
            cv.clip = full; p.bar(cv, b, o.top, o.tall); cv.frame(b, 12.0 * k, k, mix(t.bg, t.fg, 0.14)); self.pop = Some(o);
        }
        self.add_paint(a, cv, &p);
    }
    fn click(&mut self, a: &mut App, part: u32, _n: u8) -> bool {
        if part == 2 { self.pop = None; return true; }
        self.rec = None;
        if part == 1 { self.on = "find".into(); self.fields.entry("find".into()).or_default(); return true; }
        match self.what(part) {
            Some(Hot::Do("nofind", _)) => { self.fields.remove("find"); self.found.clear(); self.on = "find".into(); }
            Some(Hot::Do("restore", _)) => { let l = changed(a, self.cat); let n = l.len(); a.warn("Restore defaults?", format!("{} in {} will be as {} came.", if n == 1 { "One setting".to_owned() } else { format!("{n} settings") }, CATS[self.cat].1, if n == 1 { "it" } else { "they" }), "Restore", Act::Sheet("restore".into())); }
            Some(Hot::Shut) => return false, Some(Hot::Cat(i)) => self.go(a, i), Some(Hot::Found(i)) => self.show(a, i), Some(Hot::Type(id)) => { let f = self.fields.get_mut(&id); self.on = id; if let Some(f) = f { f.cur = f.text.len(); f.all = false; } }
            Some(Hot::Flip(k)) => { if k.starts_with("streamer.") && k != "streamer.enabled" && value(a, "streamer.enabled") != true { return true; } let v = value(a, k) != true; put(a, k, json!(v)); }
            Some(Hot::Open(k)) => self.open(a, k), Some(Hot::Pick(i)) => self.pick(a, i), Some(Hot::Pull(_)) => { a.drag_ask(part); self.drag(a, part); } Some(Hot::Do(w, v)) => return self.act(a, w, v), None => {}
        }
        true
    }
    fn drag(&mut self, a: &mut App, part: u32) {
        let Some(Hot::Pull(key)) = self.what(part) else { return }; let Some(r) = self.rects.get(key) else { return };
        let (lo, hi, step) = match key { "fontSize" => (8.0, 32.0, 1.0), "lineHeight" => (1.0, 2.0, 0.05), "scrollback" => (1000.0, 100000.0, 1000.0), _ => (0.0, 1.0, 0.01) }; let n = (16.0 * a.scale) as f64;
        let v = ((a.pointer().0 - r.x) as f64 - n / 2.0) / (r.w as f64 - n).max(1.0); let v = lo + ((v.clamp(0.0, 1.0) * (hi - lo)) / step).round() * step; let v = if step >= 1.0 { json!(v as i64) } else { json!((v * 100.0).round() / 100.0) };
        if value(a, key) != v { put(a, key, v); }
    }
    fn key(&mut self, a: &mut App, e: &KeyEvent, m: ModifiersState) -> bool {
        if let Some((id, _)) = self.rec {
            if e.repeat { return true; }
            match &e.logical_key {
                Key::Named(NamedKey::Escape) => self.bound(a, id, json!({ "ctrl": false, "shift": false, "alt": false, "meta": false, "key": null })), Key::Named(NamedKey::Control | NamedKey::Shift | NamedKey::Alt | NamedKey::Super | NamedKey::Meta | NamedKey::AltGraph | NamedKey::CapsLock) => {}
                k => { let n = match k { Key::Named(n) => format!("{n:?}"), Key::Character(c) => c.to_string(), _ => return true }; if m.control_key() || m.alt_key() || m.super_key() { let v = crate::keys::with(m, &n); self.bound(a, id, v); } else { self.rec = None; } }
            }
            return true;
        }
        if let Some(o) = &mut self.pop {
            match &e.logical_key { Key::Named(NamedKey::Escape) => self.pop = None, Key::Named(NamedKey::ArrowDown) => { o.sel = (o.sel + 1).min(o.list.len().saturating_sub(1)); o.moved = true; } Key::Named(NamedKey::ArrowUp) => { o.sel = o.sel.saturating_sub(1); o.moved = true; } Key::Named(n @ (NamedKey::Home | NamedKey::PageUp)) => { o.sel = if *n == NamedKey::Home { 0 } else { o.sel.saturating_sub(10) }; o.moved = true; } Key::Named(n @ (NamedKey::End | NamedKey::PageDown)) => { let last = o.list.len().saturating_sub(1); o.sel = if *n == NamedKey::End { last } else { (o.sel + 10).min(last) }; o.moved = true; } Key::Named(NamedKey::Enter) => { let i = o.sel; self.pick(a, i); }
                Key::Character(c) if !m.control_key() => { let c = c.to_lowercase(); let n = o.list.len(); if let Some(i) = (1..=n).map(|d| (o.sel + d) % n).find(|i| o.list[*i].1.to_lowercase().starts_with(&*c)) { o.sel = i; o.moved = true; } } _ => {} }
            return true;
        }
        match &e.logical_key {
            Key::Named(NamedKey::Escape) => { if self.add_shut() { return true; } if self.on == "find" && !self.field("find").is_empty() { self.fields.remove("find"); self.found.clear(); return true; } return false; }
            Key::Named(NamedKey::Enter) => { if self.add_key(false, true) || self.arg_enter() {} else if self.on == "find" { self.show(a, 0); } else if self.on.starts_with("mcp") { self.act(a, "mcp-save", String::new()); } else if self.on.starts_with("ssh") { self.act(a, "ssh-save", String::new()); } }
            Key::Named(NamedKey::Tab) => { let mut l: Vec<String> = self.hot.iter().filter_map(|h| if let Hot::Type(id) = h { Some(id.clone()) } else { None }).collect(); if self.prov.add.is_none() && !l.iter().any(|i| i == "find") { l.insert(0, "find".into()); } let i = l.iter().position(|x| *x == self.on).unwrap_or(0); if let Some(n) = l.get((i + if m.shift_key() { l.len() - 1 } else { 1 }) % l.len().max(1)) { self.on = n.clone(); } }
            Key::Named(NamedKey::PageDown) => self.top += a.z(400.0), Key::Named(NamedKey::PageUp) => self.top = (self.top - a.z(400.0)).max(0), Key::Named(n @ (NamedKey::ArrowDown | NamedKey::ArrowUp)) if self.add_key(*n == NamedKey::ArrowUp, false) => {} Key::Named(NamedKey::ArrowDown) => self.top += a.z(40.0), Key::Named(NamedKey::ArrowUp) => self.top = (self.top - a.z(40.0)).max(0),
            _ => { let f = self.fields.entry(self.on.clone()).or_default(); let was = f.text.clone(); f.key(e, m); if f.text != was { self.typed(a); } }
        }
        true
    }
    fn wakes(&self, t: &str) -> bool { t == "/" && self.rec.is_none() && self.pop.is_none() && match self.fields.get(&self.on) { Some(f) => f.off.get() || self.on == "find" && f.text.is_empty(), None => true } }
    fn typing(&mut self) -> Option<&mut Field> { self.fields.get_mut(&self.on) }
    fn listing(&self) -> bool { self.pop.is_some() || self.rec.is_some() }
    fn text(&mut self, a: &mut App, t: &str) {
        // A slash goes to the search, unless something is being typed.
        if self.wakes(t) { self.on = "find".into(); self.fields.entry("find".into()).or_default().off.set(false); return; }
        let one; let t = if self.on == "mcpWhat" { one = t.split_whitespace().collect::<Vec<_>>().join(" "); &one } else { t }; if self.rec.is_none() { self.fields.entry(self.on.clone()).or_default().put(t.lines().next().unwrap_or("")); self.typed(a); } }
    #[cfg(test)] fn does(&mut self, a: &mut App, what: &'static str, v: &str) -> bool { self.act(a, what, v.into()) }
    fn over(&self) -> bool { self.done }
    fn grabs(&self) -> bool { self.rec.is_some() }
    /// The shortcut for a click has no key of its own: it is done when the others are let go.
    fn mods(&mut self, a: &mut App, m: ModifiersState) { let Some((id, was)) = self.rec else { return }; if m.is_empty() && !was.is_empty() && crate::keys::standard(id).is_some_and(|s| s["key"] == "Click") && (was.control_key() || was.alt_key() || was.super_key()) { return self.bound(a, id, crate::keys::with(was, "Click")); } self.rec = Some((id, if m.bits().count_ones() < was.bits().count_ones() && !m.is_empty() { was } else { m })); }
    fn wheel(&mut self, a: &mut App, by: i32) { if let Some(o) = &mut self.pop { o.top = (o.top - by).clamp(0, o.tall.max(0)); } else if self.add_wheel(by) {} else if self.nav.0.has(a.scroll_at.0, a.scroll_at.1) { self.nav.1 = (self.nav.1 - by).clamp(0, self.nav.2); } else { self.top = (self.top - by).clamp(0, self.tall); } }
    fn did(&mut self, a: &mut App, what: &str) -> bool {
        if let Some(n) = what.strip_prefix("mcp-del:") { if self.mcp.2 == n { self.mcp_form("", "", "", ""); } self.mcp.3.clear(); self.mcp_done(tv_core::mcps::remove(n)); }
        if let Some(n) = what.strip_prefix("ssh-del:") { match shells::ssh_remove(n).as_str() { Some(e) => self.host_no = e.into(), None => { if self.host == n { self.ssh_form("", "", "", "22"); } self.host_no.clear(); } } self.hosts_again(); }
        if let Some(e) = what.strip_prefix("theme:") { self.theme_no = e.into(); self.themes.clear(); }
        if what == "restore" { for k in changed(a, self.cat) { put(a, k, standard(k)); self.fields.remove(k); } a.measure(); }
        if what == "browser-del" { a.drop_engine(); }
        if what == "newkey" { ask("phone", tv_core::mobile::renew); }
        if what == "folder" { let v = value(a, "defaultTerminalPath").as_str().unwrap_or("").to_owned(); self.fields.insert("defaultTerminalPath".into(), Field { cur: v.len(), text: v, all: false, ..Default::default() }); }
        true
    }
    fn told(&mut self, a: &mut App, what: &str, v: Value) {
        match what {
            "shells" => self.shells = v.as_array().into_iter().flatten().filter_map(|s| Some((s["id"].as_str()?.to_owned(), s["label"].as_str()?.to_owned()))).collect(), "ssh" => self.hosts = v.as_array().cloned().unwrap_or_default(), "ssh-test" => { self.tests.insert(v[0].as_str().unwrap_or("").into(), v[1].clone()); }
            "mcp" => self.mcp_told(&v), "mcp-test" => { self.tests.insert(format!("mcp:{}", v[0].as_str().unwrap_or("")), v[1].clone()); }
            "skills" | "skill" => { self.busy = false; match v { Value::Array(l) => { self.skills = Some(l); self.skill_no.clear(); } Value::String(e) => self.skill_no = e, _ => {} } }
            "wall" => { self.wall = v; self.asking = false; }
            "phone" => {
                // Up to four addresses, those of home networks first.
                let rank = |a: &str| { let h = a.trim_start_matches("http://"); if h.starts_with("192.168.") || h.starts_with("10.") { 0 } else if h.strip_prefix("172.").and_then(|r| r.split('.').next()?.parse::<u8>().ok()).is_some_and(|n| (16..32).contains(&n)) { 2 } else { 1 } };
                let mut l: Vec<String> = v["addresses"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(Into::into)).collect(); l.sort_by_key(|a| rank(a)); l.truncate(4); let key = v["token"].as_str().unwrap_or("");
                self.code = if v["listening"] == true && !l.is_empty() && !key.is_empty() { let mut q = url::form_urlencoded::Serializer::new(String::new()); for a in &l { q.append_pair("url", a); } q.append_pair("token", key); crate::qr::code(format!("terminalvibe://connect?{}", q.finish()).as_bytes()) } else { None }; self.pair = Some(v);
            }
            "acp-icon" => if let (Some(i), Some(s)) = (v[0].as_str(), v[1].as_str()) { a.logos.learn(i, s); },
            "prov-login" => { let args: Vec<String> = v[1]["args"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_owned)).collect(); let n = v[0].as_str().unwrap_or(""); match v[1]["file"].as_str() { Some(f) => { a.sign_in(n, f, &args); self.prov_told(what, Value::Null); self.done = true; } None => { a.toast(crate::toasts::Toast::new(crate::toasts::Kind::Bad, &format!("No sign-in command found for {n}")).more("Add the provider API key under Environment instead.")); self.prov_told(what, Value::Null); } } }
            _ => self.prov_told(what, v.clone())
        }
    }
    fn tick(&mut self, a: &mut App, now: Instant) -> Option<Instant> { let p = self.prov_tick(a, now); let l = self.lit.as_ref().map(|l| l.1); if l.is_some_and(|t| t <= now) { self.lit = None; a.all = true; } [p, self.lit.as_ref().map(|l| l.1)].into_iter().flatten().min() }
    fn tip(&self, _a: &App, part: u32) -> Option<String> {
        let (w, v) = match self.what(part)? { Hot::Shut => return Some("Close settings".into()), Hot::Do(w, v) => (w, v), _ => return None };
        if let ("", Some(t)) = (w.as_ref(), self.tests.get(&v)) { let l: Vec<&str> = t["tools"].as_array().into_iter().flatten().filter_map(Value::as_str).collect(); return if l.is_empty() { t["message"].as_str().map(str::to_owned) } else { let more = l.len().saturating_sub(12); Some(l[..l.len() - more].join(", ") + &if more > 0 { format!(" and {more} more") } else { String::new() }) }; }
        Some(match w { "mcp-test" => "Try it".into(), "mcp-edit" => "Edit".into(), "mcp-del" => "Remove".into(), "mcp-flip" => "On or off".into(), "ssh-test" => "Test connection".into(), "ssh-edit" => "Edit".into(), "ssh-del" => "Delete".into(), "unkey" => "Reset to default".into(), "unpicture" => "Remove image".into(), "theme-del" => "Delete theme".into(), "untint" => "Back to the theme's".into(), "skill-dir" => "Open skills folder".into(), "skill-look" => "Refresh skills".into(), "prov-look" => "Refresh provider status".into(), "folder" => "Browse folder".into(), "prov-login" => "Opens the CLI's own sign-in in a new terminal tab".into(), "ssh-own" => "Shares its Host line with other names: edit it in ~/.ssh/config".into(), "copyaddress" => "Copy address".into(), "copykey" => "Copy key".into(), "newkey" => "New key".into(), "wall" => "Open the port in Windows Firewall".into(), "bare" => if self.bare.contains(&v) { "Click to hide".into() } else { "Click to show".into() }, "skill-file" => format!("Open {v}"), "arg-del" | "env-del" => "Remove".into(), "env-lock" => if self.prov.vars.get(v.parse::<usize>().ok()?).copied()? { "Sensitive: hidden. Click to show" } else { "Mark as sensitive" }.into(), _ => return None })
    }
}
/// All settings as the phone shows them: the same rows with the same words and choices as on the page here. What needs more than a
/// row (themes, SSH hosts, shortcuts, skills, providers, pairing) is only named; the phone has a page for each.
pub fn told(a: &App) -> Value {
    let mut s = Settings::new(a, None); s.shells = shells_now().as_array().into_iter().flatten().filter_map(|s| Some((s["id"].as_str()?.to_owned(), s["label"].as_str()?.to_owned()))).collect();
    let one = |r: &Row| -> Value {
        let mut v = json!({ "key": r.key, "name": r.name, "note": r.note, "find": r.find, "value": value(a, r.key), "there": s.there(a, r.key) || r.key == "ownFont" && s.chosen(a, "fontFamily") + 1 == s.options(a, "fontFamily").len() });
        let l = if r.key == "thread.harness" { [(String::new(), "Last used".to_owned())].into_iter().chain(a.agents.offered().into_iter().map(|h| { let n = a.agents.name(&h).to_owned(); (h, n) })).collect() } else { s.options(a, if let Ctl::Back = r.ctl { "backgroundMode" } else { r.key }) };
        v["kind"] = json!(match r.ctl { Ctl::Switch => "switch", Ctl::Pick => "pick", Ctl::Slide(..) => "slide", Ctl::Folder => "folder", Ctl::Button(..) => "button", Ctl::Back => "back", Ctl::ChatBack => "chat-back", Ctl::Line(_) | Ctl::Tint => "line" });
        match r.ctl { Ctl::Slide(lo, hi, by) => { v["min"] = json!(lo); v["max"] = json!(hi); v["step"] = json!(by); } Ctl::Line(h) => v["hint"] = json!(h), Ctl::Tint => v["hint"] = json!("#7aa2f7, or nothing for the theme's own"), Ctl::Button(l, _) => v["label"] = json!(l), Ctl::Back => { v["picture"] = json!(value(a, "globalBackgroundImage") != ""); v["opacity"] = value(a, "backgroundOpacity"); } Ctl::ChatBack => { v["picture"] = json!(value(a, "chatBackgroundImage") != ""); v["opacity"] = value(a, "chatBackgroundOpacity"); } _ => {} }
        if !l.is_empty() { v["options"] = l.into_iter().filter(|o| o.0 != "__custom__").map(|o| json!({ "id": o.0, "name": o.1 })).collect(); } v
    };
    CATS.iter().zip(BITS).map(|(c, l)| {
        let mut heads: Vec<Value> = vec![]; let mut add = |head: Option<&str>, rows: Vec<Value>, page: &str| { if let Some(h) = head { heads.push(json!({ "head": h, "rows": [], "pages": [] })); } if heads.is_empty() { heads.push(json!({ "head": c.1, "rows": [], "pages": [] })); } let h = heads.last_mut().unwrap(); h["rows"].as_array_mut().unwrap().extend(rows); if !page.is_empty() { h["pages"].as_array_mut().unwrap().push(json!(page)); } };
        for b in l { match b { Bit::Head(h, _) => add(Some(h), vec![], ""), Bit::Card(r) => add(None, r.iter().map(one).collect(), ""), Bit::Streamer => add(None, STREAMER.iter().map(one).collect(), ""), Bit::Type => add(None, TYPE.iter().map(one).collect(), ""), Bit::Schemes => add(None, vec![json!({ "key": "colorScheme", "name": "Color scheme", "note": "", "find": "dark light system", "kind": "pick", "there": true, "value": value(a, "colorScheme"), "options": [{ "id": "system", "name": "System" }, { "id": "light", "name": "Light" }, { "id": "dark", "name": "Dark" }] })], ""), Bit::Themes => add(None, vec![], "themes"), Bit::Ssh => add(None, vec![], "ssh"), Bit::Keys => add(None, vec![], "shortcuts"), Bit::Skills => add(None, vec![], "skills"), Bit::Providers => add(None, vec![], "providers"), Bit::Phone => add(None, vec![], "phone"), Bit::Usage => add(None, vec![], "cli"), /* The phone has no page for these yet. */ Bit::Mcps => {} } }
        json!({ "id": c.0, "name": c.1, "icon": c.2, "groups": heads })
    }).filter(|c| c["groups"].as_array().is_some_and(|g| !g.is_empty())).collect()
}
/// Every theme with its colours.
pub fn looks(a: &mut App) -> Value { let mut s = Settings::new(a, None); s.gallery(a); let now = value(a, "theme"); let h = |c: u32| format!("#{c:06x}"); s.themes.iter().map(|(id, l, t)| json!({ "id": id, "name": l, "on": now == *id, "own": !THEMES.iter().any(|t| t.0 == id), "bg": h(t.bg), "fg": h(t.fg), "accent": h(t.accent), "palette": t.palette[..16.min(t.palette.len())].iter().map(|c| h(*c)).collect::<Vec<_>>() })).collect() }
/// Whether a setting may be changed from the phone: only what has a row here.
pub fn known(key: &str) -> bool { ["theme", "colorScheme", "backgroundOpacity", "chatBackgroundOpacity"].contains(&key) || STREAMER.iter().chain(&TYPE).any(|r| r.key == key) || BITS.iter().flat_map(|l| l.iter()).any(|b| matches!(b, Bit::Card(r) if r.iter().any(|r| r.key == key))) }
pub fn usage() -> &'static str { USAGE }
fn b_x(r: Rect, p: &Pen) -> i32 { r.x + p.z(8.0) }
