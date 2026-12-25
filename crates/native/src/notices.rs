//! "A command finished", for a tab nobody looks at: a sound, and a message of the desktop that leads to the tab.
use crate::app::App;
use crate::{tell, Ev};
use serde_json::Value;
use std::sync::OnceLock;
use std::time::Instant;

#[derive(Clone, Copy)] pub enum Sound { Done, #[allow(dead_code)] Question, Dictate }
/// The original's sounds, as the change from sample to sample, which packs far better: left, then right less left; high bytes, then low ones.
fn unpack(z: &[u8]) -> Option<Vec<u8>> {
    let b = miniz_oxide::inflate::decompress_to_vec(z).ok()?; let n = b.len() / 4;
    let line = |b: &[u8]| { let (mut p, mut q) = (0i32, 0i32); (0..n).map(|i| { let v = (b[i] as i32) << 8 | b[n + i] as i32; let v = (v >> 1) ^ -(v & 1); let v = (v + 2 * p - q) as i16 as i32; (q, p) = (p, v); v as i16 }).collect::<Vec<i16>>() };
    let (left, side) = (line(&b[..2 * n]), line(&b[2 * n..])); let size = 4 * n as u32;
    let mut o = Vec::with_capacity(44 + 4 * n); o.extend(b"RIFF"); o.extend((36 + size).to_le_bytes()); o.extend(b"WAVEfmt "); o.extend(16u32.to_le_bytes());
    for v in [1u16, 2] { o.extend(v.to_le_bytes()); } for v in [44100u32, 176400] { o.extend(v.to_le_bytes()); } for v in [4u16, 16] { o.extend(v.to_le_bytes()); } o.extend(b"data"); o.extend(size.to_le_bytes());
    for (l, s) in left.into_iter().zip(side) { o.extend(l.to_le_bytes()); o.extend(l.wrapping_add(s).to_le_bytes()); }
    Some(o)
}
fn wav(s: Sound) -> &'static [u8] {
    static ALL: [OnceLock<Vec<u8>>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    ALL[s as usize].get_or_init(|| unpack(match s { Sound::Done => include_bytes!("../assets/end-response.wav.z"), Sound::Question => include_bytes!("../assets/question.wav.z"), Sound::Dictate => include_bytes!("../assets/dictation-ready.wav.z") }).unwrap_or_default())
}
#[cfg(windows)]
pub fn play(s: Sound) { std::thread::spawn(move || unsafe { use windows_sys::Win32::Media::Audio::*; PlaySoundW(wav(s).as_ptr() as _, std::ptr::null_mut(), SND_MEMORY | SND_ASYNC | SND_NODEFAULT); }); }
#[cfg(not(windows))]
pub fn play(s: Sound) {
    std::thread::spawn(move || {
        let f = tv_core::util::config_dir().join("sounds").join(match s { Sound::Done => "end-response.wav", Sound::Question => "question.wav", Sound::Dictate => "dictation-ready.wav" }); let b = wav(s);
        if f.metadata().map_or(true, |m| m.len() != b.len() as u64) { let _ = std::fs::create_dir_all(f.parent().unwrap()); if std::fs::write(&f, b).is_err() { return; } }
        for p in if cfg!(target_os = "macos") { &["afplay"][..] } else { &["pw-play", "paplay", "aplay"] } { let mut c = std::process::Command::new(p); if *p == "aplay" { c.arg("-q"); } if c.arg(&f).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()) { return; } }
    });
}
fn length(s: u64) -> String { match s { 0 => String::new(), s if s < 60 => format!(" in {s}s"), s if s < 3600 => format!(" in {}m {}s", s / 60, s % 60), s => format!(" in {}h {}m", s / 3600, s % 3600 / 60) } }

/// The desktop's message. A click on it leads to the tab. Where there is none, it is said in the window.
#[cfg(target_os = "macos")]
pub fn show(tab: String, title: String, body: String) {
    // Through the system's script runner, which can't say that it was clicked: the tab's own mark shows where it was.
    std::thread::spawn(move || { let ok = std::process::Command::new("/usr/bin/osascript").args(["-e", "on run a", "-e", "display notification (item 2 of a) with title (item 1 of a)", "-e", "end run", "--", &title, &body]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()); if !ok { tell(Ev::Said(tab, title, body)); } });
}
#[cfg(target_os = "linux")]
pub fn show(tab: String, title: String, body: String) {
    std::thread::spawn(move || {
        let safe = body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        // An older notify-send knows no actions; without a server both fail.
        for more in [&["--action=default=Open"][..], &[]] {
            let r = std::process::Command::new("notify-send").args(["--app-name=TerminalVibe", "--icon=utilities-terminal", "--hint=boolean:suppress-sound:true"]).args(more).args(["--", &title, &safe]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output();
            match r { Ok(o) if o.status.success() => { if String::from_utf8_lossy(&o.stdout).trim() == "default" { tell(Ev::Go(tab)); } return; } Err(_) => break, _ => {} }
        }
        tell(Ev::Said(tab, title, body));
    });
}
/// Windows: an icon in the tray for as long as its message is up.
#[cfg(windows)]
pub fn show(tab: String, title: String, body: String) {
    use std::cell::RefCell;
    use windows_sys::Win32::{Foundation::*, System::LibraryLoader::GetModuleHandleW, UI::{Shell::*, WindowsAndMessaging::*}};
    thread_local! { static TAB: RefCell<String> = RefCell::default(); }
    const SAYS: u32 = WM_APP + 1;
    unsafe extern "system" fn said(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT { unsafe {
        let what = b as u32 & 0xffff;
        // Clicked; or gone (WM_USER + 3, 4). The timer is for a system that says neither.
        let click = m == SAYS && (what == WM_USER + 5 || what == WM_LBUTTONUP); if click { AllowSetForegroundWindow(ASFW_ANY); tell(Ev::Go(TAB.take())); }
        if click || m == SAYS && matches!(what.wrapping_sub(WM_USER), 3..=4) || m == WM_TIMER { PostQuitMessage(0); return 0; }
        DefWindowProcW(w, m, a, b)
    } }
    let _ = std::thread::Builder::new().name("notice".into()).spawn(move || unsafe {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>(); let name = wide("terminalvibe-notice"); let me = GetModuleHandleW(std::ptr::null()); TAB.set(tab.clone());
        let mut c: WNDCLASSW = std::mem::zeroed(); c.lpfnWndProc = Some(said); (c.hInstance, c.lpszClassName) = (me, name.as_ptr()); RegisterClassW(&c);
        let w = CreateWindowExW(0, name.as_ptr(), name.as_ptr(), 0, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), me, std::ptr::null()); if w.is_null() { return tell(Ev::Said(tab, title, body)); }
        let mut n: NOTIFYICONDATAW = std::mem::zeroed(); let fill = |to: &mut [u16], s: &str| { let mut at = 0; for ch in s.chars() { let mut b = [0; 2]; let e = ch.encode_utf16(&mut b); if at + e.len() >= to.len() { break; } to[at..at + e.len()].copy_from_slice(e); at += e.len(); } };
        n.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32; (n.hWnd, n.uID, n.uFlags, n.uCallbackMessage) = (w, 1, NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_INFO, SAYS); n.hIcon = LoadIconW(me, 1 as _); n.hBalloonIcon = n.hIcon; n.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON | NIIF_NOSOUND;
        fill(&mut n.szTip, "TerminalVibe"); fill(&mut n.szInfoTitle, &title); fill(&mut n.szInfo, &body);
        if Shell_NotifyIconW(NIM_ADD, &n) == 0 { DestroyWindow(w); return tell(Ev::Said(tab, title, body)); }
        SetTimer(w, 1, 60_000, None); let mut m: MSG = std::mem::zeroed(); while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 { DispatchMessageW(&m); }
        Shell_NotifyIconW(NIM_DELETE, &n); DestroyWindow(w);
    });
}
/// A reply's first words, without the marks of Markdown.
fn opening(t: &str) -> String {
    let mut s = String::new(); for (i, p) in t.split("```").enumerate() { if i % 2 == 0 { s += p; } s.push(' '); }
    // [text](address): the text.
    let mut o = String::new(); let mut rest = s.as_str(); while let Some(a) = rest.find('[') { let Some((b, c)) = rest[a..].find("](").and_then(|b| rest[a + b..].find(')').map(|c| (a + b, a + b + c))).filter(|x| !rest[a + 1..x.0].contains(']')) else { o += &rest[..=a]; rest = &rest[a + 1..]; continue }; o += &rest[..a]; o += &rest[a + 1..b]; rest = &rest[c + 1..]; } o += rest;
    let o: String = o.replace(['`', '*', '_', '#', '>', '|'], "").split_whitespace().collect::<Vec<_>>().join(" "); if o.chars().count() > 140 { format!("{}…", o.chars().take(139).collect::<String>().trim_end()) } else { o }
}
impl App {
    /// An agent asks something: heard wherever the user is.
    pub fn asked(&mut self, id: &str, what: &str) {
        if crate::settings::value(self, "notificationSound") != false { play(Sound::Question); } if crate::settings::value(self, "notifyOnAsk") == false || self.unwanted(id) { return; }
        let Some((title, ws)) = self.model.of_tab(id).and_then(|w| Some((w.tab(id)?.label().to_owned(), w.label().to_owned()))) else { return }; let what = opening(what); show(id.into(), title, if what.is_empty() { format!("Waits for your answer · {ws}") } else { format!("Waits for your answer · {ws}\n{what}") });
    }
    /// The user sees it anyway, or wants no message now.
    fn unwanted(&self, id: &str) -> bool { match crate::settings::value(self, "notifyWhen").as_str() { Some("always") => false, Some("app") => self.focused && !self.hidden, _ => self.seen(id) } }
    /// The same for agents that run in a terminal. `l`: the terminals that have one.
    pub fn ask_look(&mut self, l: Vec<String>) {
        self.askers.retain(|k, _| l.contains(k)); let mut new = vec![];
        for t in l {
            let Some(v) = crate::term::get(&t) else { continue }; let at = v.at.load(std::sync::atomic::Ordering::Relaxed); let old = self.askers.entry(t.clone()).or_default(); if old.0 == at { continue; } old.0 = at;
            // Another line picked in the list is still the same question.
            let cols = v.screen.lock().size.cols; let q = crate::tty::question(&v.rows(), cols); let what = q.as_ref().and_then(|q| q["question"].as_str()).unwrap_or("").to_owned(); let key = q.map(|q| format!("{}{:?}", q["question"], q["options"].as_array().into_iter().flatten().map(|o| o["label"].as_str().unwrap_or("").to_owned()).collect::<Vec<_>>()));
            if key.is_some() && old.1 != key { new.push((t, what)); } old.1 = key;
        }
        for (t, what) in new { self.asked(&t, &what); }
    }
    pub fn seen(&self, id: &str) -> bool { self.focused && !self.hidden && self.panes.iter().any(|p| p.tab.as_deref() == Some(id)) }
    /// A command ended, or an agent's answer did (`kind`).
    pub fn finished(&mut self, v: &Value) {
        let (id, agent) = (v["id"].as_str().unwrap_or(""), v["kind"] == "agent"); let since = if agent { self.working.remove(id) } else { None }; if agent { let i = id.to_owned(); self.agent_rests(&i); }
        let Some((title, ws)) = self.model.of_tab(id).and_then(|w| Some((w.tab(id)?.label().to_owned(), w.label().to_owned()))) else { return };
        if !self.seen(id) && agent && v["completed"] == true && self.is_chat(id) { self.chat_set(id, |c| { c["unseenCompletion"] = serde_json::json!(true); c.as_object_mut().map(|c| c.remove("unseenError")); }); self.all = true; }
        let seen = self.seen(id); if !seen && !self.is_chat(id) { self.call(id, None); }
        if self.unwanted(id) || !crate::settings::value(self, "notifyOnCommandFinish").as_bool().unwrap_or(true) { return; }
        if crate::settings::value(self, "notificationSound") != false { play(Sound::Done); }
        let name = v["name"].as_str().filter(|n| !n.is_empty()); let low = name.unwrap_or("").to_lowercase(); let full = |n: &str| crate::agents::all(&Value::Null).into_iter().find(|g| g.id == n || g.bin == n).map(|g| g.name);
        let who = if agent { full(&low).or_else(|| ["claude", "codex"].into_iter().find(|a| low.starts_with(a)).and_then(full)).or(name.map(str::to_owned)).unwrap_or("The agent".into()) } else { name.unwrap_or("Command").to_owned() };
        let done = v["completed"].as_bool().unwrap_or(agent); let what = if agent && !done { "stopped" } else { "finished" };
        // The shell may have said how it went.
        let (code, took) = if agent { (0, 0) } else { crate::term::get(id).map_or((0, 0), |v| v.screen.lock().ran) }; let what = if code != 0 { format!("failed with code {code}") } else { what.into() };
        let body = format!("{who} {what}{} · {ws}", length(match v["since"].as_i64() { Some(s) if s > 0 => ((crate::chat::now() - s).max(0) as u64 + 500) / 1000, _ => since.map_or(took.max(0) as u64 / 1000, |s: Instant| s.elapsed().as_secs()) })); let id = id.to_owned();
        // How the reply begins, as it is in the thread's history.
        if v["completed"] == true && self.is_chat(&id) { let m = self.chat_meta(&id); std::thread::spawn(move || {
            let h: Value = tv_core::threads::history(&m).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
            let last = h.as_array().into_iter().flatten().flat_map(|s| s["items"].as_array().into_iter().flatten()).filter(|m| m["role"] == "assistant").filter_map(|m| m["text"].as_str()).rfind(|t| !t.is_empty()).map(opening).unwrap_or_default();
            show(id, title, if last.is_empty() { body } else { format!("{body}\n{last}") });
        }); return; }
        show(id, title, body);
    }
    /// To a tab, wherever it is, with the window in front.
    pub fn go_to(&mut self, id: &str) {
        let Some(w) = self.model.of_tab(id).map(|w| w.id.clone()) else { return };
        if let Some(w) = &self.window { w.set_minimized(false); w.focus_window(); } self.sheet = None; self.dialog = None; self.go(&w); self.focus(id); self.all = true;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn openings() {
        for (t, o) in [("## Done\n\n- **One** `x` [the file](src/a.rs) and [this]\n```sh\nrm\n```\nend", "Done - One x the file and [this] end"), ("[a [b](c)", "a [b"), ("", ""), ("| a | b |", "a b")] { assert_eq!(opening(t), o); }
        let l = opening(&"wordé ".repeat(60)); assert!(l.chars().count() <= 140 && l.ends_with('…'));
    }
    #[test]
    fn sounds() {
        for (s, n) in [(Sound::Done, 317_564), (Sound::Question, 247_000)] { let w = wav(s); assert_eq!(w.len(), n); assert_eq!(&w[..4], b"RIFF"); let sum = w[44..].chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs()).max(); assert_eq!(sum, Some(23197)); }
        assert_eq!([0, 5, 65, 3725].map(length), ["", " in 5s", " in 1m 5s", " in 1h 2m"].map(String::from));
    }
}
