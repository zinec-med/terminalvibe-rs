//! Terminals that call: when one speaks, falls silent or rings; what one says kept in a file; one started again in its place; and the computer kept awake while agents work.
use crate::app::{Act, App};
use crate::icons::icon;
use crate::menu::Item;
use crate::model::uuid;
use crate::term;
use crate::toasts::{Kind, Toast};
use serde_json::json;
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// How long a terminal says nothing before it counts as silent.
const HUSH: i64 = 20_000;
/// `at`: up to when its output is known. `said`: something came since, so silence means something.
#[derive(Default)] pub struct Watch { at: i64, said: bool }
/// The terminals that rang since it was looked at.
static RANG: Mutex<Vec<String>> = Mutex::new(vec![]);
pub fn ring(id: &str) { let mut l = RANG.lock().unwrap(); if l.len() < 64 && !l.iter().any(|x| x == id) { l.push(id.into()); } }

// ── Output to a file ──
struct Log { f: std::io::BufWriter<std::fs::File>, path: PathBuf, strip: Strip }
static LOGS: LazyLock<Mutex<HashMap<String, Log>>> = LazyLock::new(Default::default);
static LOGGING: AtomicBool = AtomicBool::new(false);
/// Text without what only a screen understands.
#[derive(Default)] pub struct Strip { state: u8, line: Vec<char>, col: usize }
impl Strip {
    pub fn put(&mut self, t: &str, out: &mut String) {
        for c in t.chars() {
            self.state = match (self.state, c) {
                (0, '\x1b') => 1, (1, '[') => 2, (1, ']' | 'P' | '_' | '^' | 'X') => 3, (1, '(' | ')' | '*' | '+' | '#' | '%' | ' ') => 5, (1, _) => 0,
                (2, '\x40'..='\x7e') => { if c == 'K' { self.line.truncate(self.col); } 0 } (2, _) => 2, (3, '\x07') => 0, (3, '\x1b') => 4, (3, _) => 3, (4, '\\') => 0, (4, _) => 3, (5, _) => 0,
                // A line that is written over again counts as it was in the end.
                (_, '\n') => { let n = self.line.iter().rposition(|c| *c != ' ').map_or(0, |i| i + 1); out.extend(&self.line[..n]); out.push('\n'); self.line.clear(); self.col = 0; 0 }
                (_, '\r') => { self.col = 0; 0 } (_, '\x08') => { self.col = self.col.saturating_sub(1); 0 }
                (_, '\t') => { let n = 8 - self.col % 8; for _ in 0..n { self.letter(' '); } 0 } (_, c) if c < ' ' || c == '\x7f' => 0, (_, c) => { self.letter(c); 0 }
            };
        }
    }
    fn letter(&mut self, c: char) { if self.col < self.line.len() { self.line[self.col] = c; } else { self.line.resize(self.col, ' '); self.line.push(c); } self.col += 1; }
    fn rest(&mut self) -> String { let l: String = self.line.drain(..).collect(); self.col = 0; l.trim_end().into() }
}
/// What a terminal says, on its way to the screen.
pub fn heard(id: &str, text: &str) { if !LOGGING.load(Relaxed) { return; } if let Some(l) = LOGS.lock().unwrap().get_mut(id) { let mut o = String::new(); l.strip.put(text, &mut o); let _ = l.f.write_all(o.as_bytes()).and_then(|_| l.f.flush()); } }
/// The file is whole. Where it is.
fn log_ends(id: &str) -> Option<PathBuf> { let mut m = LOGS.lock().unwrap(); let mut l = m.remove(id)?; LOGGING.store(!m.is_empty(), Relaxed); let _ = l.f.write_all(l.strip.rest().as_bytes()).and_then(|_| l.f.flush()); Some(l.path) }
pub fn forget(id: &str) { log_ends(id); }
/// A new file for a terminal, named after its tab and the time.
fn file_for(label: &str) -> std::io::Result<(std::fs::File, PathBuf)> {
    let d = tv_core::util::config_dir().join("logs"); std::fs::create_dir_all(&d)?; let n: String = label.chars().map(|c| if c.is_alphanumeric() || "-_.".contains(c) { c } else { '-' }).take(40).collect(); let t = tv_core::usage::stamp();
    for i in 1..100 { let p = d.join(format!("{}-{t}{}.log", n.trim_matches(['-', '.']), if i > 1 { format!("-{i}") } else { String::new() })); let mut o = std::fs::OpenOptions::new(); o.write(true).create_new(true); #[cfg(unix)] { use std::os::unix::fs::OpenOptionsExt; o.mode(0o600); } match o.open(&p) { Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {} r => return r.map(|f| (f, p)) } }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

// ── Awake ──
/// While it lives, the computer doesn't fall asleep by itself. Its screen may.
struct Awake { #[cfg(not(windows))] child: std::process::Child }
impl Awake {
    #[cfg(windows)] fn new() -> Option<Awake> { use windows_sys::Win32::System::Power::*; (unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) } != 0).then_some(Awake {}) }
    /// Both end by themselves if this program is gone without a word.
    #[cfg(not(windows))] fn new() -> Option<Awake> {
        let me = std::process::id().to_string(); let wait = format!("while kill -0 {me} 2>/dev/null; do sleep 15; done"); let env = tv_core::util::env();
        let (p, args) = if cfg!(target_os = "macos") { ("/usr/bin/caffeinate".into(), vec!["-i", "-w", &me]) } else { (tv_core::util::which("systemd-inhibit", &env)?, vec!["--what=idle:sleep", "--who=TerminalVibe", "--why=An agent is working", "--mode=block", "sh", "-c", &wait]) };
        let mut c = std::process::Command::new(p); c.args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()); { use std::os::unix::process::CommandExt; c.process_group(0); } Some(Awake { child: c.spawn().ok()? })
    }
}
impl Drop for Awake { fn drop(&mut self) {
    #[cfg(windows)] unsafe { use windows_sys::Win32::System::Power::*; SetThreadExecutionState(ES_CONTINUOUS); }
    #[cfg(not(windows))] { let pid = self.child.id() as i32; unsafe { libc::kill(-pid, libc::SIGTERM); } let _ = self.child.wait(); }
} }
static AWAKE: Mutex<(bool, Option<Awake>)> = Mutex::new((false, None));
/// The program ends: nothing of this may stay.
pub fn asleep() { *AWAKE.lock().unwrap() = (false, None); }

impl App {
    /// Whether an agent works now, in a chat or in a terminal.
    fn any_works(&self) -> bool { !self.working.is_empty() || self.chats.values().any(|c| c.runs()) }
    pub fn awake_tick(&mut self) { let on = self.set["keepAwake"] == true && self.any_works(); let mut a = AWAKE.lock().unwrap(); if a.0 != on { *a = (on, None); if on { a.1 = Awake::new(); } } }

    // ── Alerts ──
    fn watches(&self, tab: &str, k: &str) -> bool { self.tab(tab).is_some_and(|t| t.is(k)) }
    pub fn watch(&mut self, tab: &str, k: &'static str) {
        let on = !self.watches(tab, k); if let Some(t) = self.model.of_tab(tab).and_then(|w| w.holder(tab)).and_then(|g| g.tabs.iter_mut().find(|t| t.id == tab)) { if on { t.set(k, json!(true)); } else { t.raw.remove(k); } }
        self.watched.remove(tab); self.touch(); self.all = true;
        self.say(match (k, on) { ("watchTalk", true) => "Tells you when this terminal says something new while you're elsewhere", ("watchHush", true) => "Tells you when this terminal has been quiet for 20 seconds", _ => "Alert off" });
    }
    /// Which terminals called: those that rang, and those that are watched. When to look again.
    pub fn alerts_tick(&mut self, now: Instant) -> Option<Instant> {
        if !self.alerts.is_empty() { let n = self.alerts.len(); let l: Vec<String> = std::mem::take(&mut self.alerts).into_iter().filter(|t| !self.seen(t) && self.tab(t).is_some()).collect(); self.all |= l.len() != n; self.alerts = l; }
        let rang = std::mem::take(&mut *RANG.lock().unwrap()); for t in rang { if !self.seen(&t) { self.call(&t, None); } }
        let due = self.watch_at; if due.is_some_and(|t| t > now) { return due; }
        let l: Vec<(String, bool, bool)> = self.model.ws.iter().flat_map(|w| w.tabs()).filter_map(|t| { let (a, b) = (t.is("watchTalk"), t.is("watchHush")); (a || b).then(|| (t.id.clone(), a, b)) }).collect();
        self.watch_at = None; if l.is_empty() { self.watched.clear(); return None; }
        for (id, talk, hush) in l {
            let Some(v) = term::get(&id) else { continue }; let at = v.at.load(Relaxed); let seen = self.seen(&id); let w = self.watched.entry(id.clone()).or_insert(Watch { at, said: false });
            let new = at > w.at; w.at = at; w.said |= new; let quiet = w.said && crate::chat::now() - at >= HUSH; if quiet { w.said = false; }
            if seen { continue; } if talk && new && !self.alerts.contains(&id) { self.call(&id, Some("has new output")); } else if hush && quiet { self.call(&id, Some("has gone quiet")); }
        }
        self.watch_at = Some(now + Duration::from_secs(1)); self.watch_at
    }
    pub fn call(&mut self, tab: &str, what: Option<&str>) {
        self.alerts.retain(|t| t != tab); self.alerts.push(tab.into()); self.all = true; let Some(what) = what else { return };
        let Some((title, ws)) = self.model.of_tab(tab).and_then(|w| Some((w.tab(tab)?.label().to_owned(), w.label().to_owned()))) else { return };
        if crate::settings::value(self, "notificationSound") != false { crate::notices::play(crate::notices::Sound::Done); }
        if self.focused && !self.hidden { self.toast(Toast::new(Kind::Info, format!("{title} {what}")).more(&ws).leads(tab.into())); } else { crate::notices::show(tab.into(), title, format!("{what} · {ws}")); }
    }
    pub fn next_alert(&mut self) { match self.alerts.first().cloned() { Some(t) => self.go_to(&t), None => self.say("No terminal called") } }

    /// What a terminal's menu has of all this.
    pub fn alert_items(&self, tab: &str) -> Vec<Item> {
        let on = LOGS.lock().unwrap().contains_key(tab); let it = |i: &str, l: &'static str, w: &'static str| Item::new(icon(i), l, Act::More(tab.into(), w)); let check = |l: &'static str, w: &'static str| Item { check: Some(self.watches(tab, w)), ..Item::new(0, l, Act::More(tab.into(), w)) };
        vec![Item { sub: vec![check("When it says something", "watchTalk"), check("When it goes quiet", "watchHush")], ..Item::new(icon("bell"), "Alert me", Act::Nothing) },
            Item { sub: vec![it("copy", "Copy last output", "copyOutput"), it("download-simple", "Save what it has said", "saveOutput"), it(if on { "stop-circle" } else { "pencil-simple" }, if on { "Stop writing to a file" } else { "Write to a file from now on" }, "logOutput")], ..Item::new(icon("file-text"), "Output", Act::Nothing) },
            it("arrow-clockwise", "Restart terminal", "restart")]
    }
    pub fn more(&mut self, tab: &str, what: &str) {
        match what {
            "watchTalk" => self.watch(tab, "watchTalk"), "watchHush" => self.watch(tab, "watchHush"), "copyOutput" => self.copy_output(tab), "saveOutput" => self.save_output(tab), "logOutput" => self.log_output(tab),
            "restart" => { let l = terms_busy(tab); if let Some(n) = l { return self.warn("Restart this terminal?", format!("\u{1}{n}\u{2} is running in it and will be stopped."), "Restart", Act::More(tab.into(), "restart!")); } self.restart(tab); } "restart!" => self.restart(tab), "reveal" => crate::chatmenu::reveal(tab), _ => {}
        }
    }
    fn told_where(&mut self, title: &str, p: &std::path::Path) { let t = tv_core::util::show(p); self.toast(Toast::new(Kind::Good, title.to_owned()).more(&t).with("Show", Act::More(t.clone(), "reveal")).lasting(8000)); }
    fn log_output(&mut self, tab: &str) {
        if let Some(p) = log_ends(tab) { return self.told_where("Written to a file", &p); }
        let l = self.tab(tab).map_or("terminal".into(), |t| t.label().to_owned()); match file_for(&l) { Ok((f, path)) => { let p = path.clone(); LOGS.lock().unwrap().insert(tab.into(), Log { f: std::io::BufWriter::new(f), path, strip: Strip::default() }); LOGGING.store(true, Relaxed); self.told_where("What it says goes to a file", &p); } Err(e) => self.toast(Toast::new(Kind::Bad, "Couldn't make the file").more(&e.to_string())) }
    }
    fn save_output(&mut self, tab: &str) {
        let Some(v) = term::get(tab) else { return }; let t = { let s = v.screen.lock(); crate::snapshot::lines(&s.term).1 }; let l = self.tab(tab).map_or("terminal".into(), |t| t.label().to_owned());
        match file_for(&l).and_then(|(mut f, p)| f.write_all((t.trim_end().replace(crate::graph::is_mark, "") + "\n").as_bytes()).map(|_| p)) { Ok(p) => self.told_where("Saved", &p), Err(e) => self.toast(Toast::new(Kind::Bad, "Couldn't save it").more(&e.to_string())) }
    }
    fn copy_output(&mut self, tab: &str) {
        match term::get(tab).and_then(|v| v.screen.lock().last_output()) { Some(t) => { crate::app::set_clip(t, false); self.say("Copied the last command's output"); } None => self.say("There is no command's output here yet") }
    }
    /// A new shell in the same place and folder, under what the old one had said.
    fn restart(&mut self, tab: &str) {
        self.keep_gone(tab); let Some(g) = self.gone.pop() else { return }; let (mut t, text) = g.again(); let id = uuid(); t.id = id.clone(); t.raw.insert("id".into(), json!(id));
        if !text.is_empty() { crate::app::AGAIN.lock().unwrap().insert(id.clone(), text + "\x1b[0;2m[Restarted]\x1b[0m\r\n"); }
        let Some(w) = self.model.of_tab(tab) else { return }; if w.active == tab { w.active = id.clone(); } if let Some(g) = w.holder(tab) { if g.active == tab { g.active = id.clone(); } if let Some(x) = g.tabs.iter_mut().find(|t| t.id == tab) { *x = t; } }
        for l in [&mut self.recent, &mut self.picked, &mut self.front] { for x in l.iter_mut().filter(|x| *x == tab) { *x = id.clone(); } } self.end_tab(tab.into()); self.changed();
    }
}
fn terms_busy(tab: &str) -> Option<String> { let r = tv_core::terms::running(tab); (r["running"] == true).then(|| r["name"].as_str().unwrap_or("A program").into()) }

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn a_log_is_plain_text() { let (mut s, mut o) = (Strip::default(), String::new()); for t in ["\x1b]0;title\x07a\x1b[1;3", "1mred\x1b[0m\r\n", "10%\r100%\x1b[K\r\nab\x08c\ta\r\n", "\x1b(Blast"] { s.put(t, &mut o); } assert_eq!(o, "ared\n100%\nac      a\n"); assert_eq!(s.rest(), "last"); }
    #[cfg(target_os = "linux")] #[test] fn a_file_has_a_name_of_its_own() { tv_core::config::ensure_dirs(); let (_, a) = file_for("../~/pro ject").unwrap(); let (_, b) = file_for("../~/pro ject").unwrap(); assert!(a != b && a.parent() == b.parent() && a.file_name().unwrap().to_str().unwrap().starts_with("---pro-ject-") || a.file_name().unwrap().to_str().unwrap().starts_with("pro-ject-"), "{a:?} {b:?}"); for p in [a, b] { std::fs::remove_file(p).unwrap(); } }
}
