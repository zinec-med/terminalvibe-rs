//! The voices that can read an answer aloud: which are here, which one is used, and the window to get, hear, choose and delete them.
use crate::app::{Act, App, Field};
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::sheet::{Pen, Sheet};
use crate::tasks::memory;
use crate::theme::mix;
use crate::toasts::{Kind, Toast};
use crate::{tell, Ev};
use serde_json::{json, Value};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tv_core::tts;
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

#[derive(Clone, Copy, PartialEq, Debug)] pub enum Reader { Neutts, Dispatcher, Espeak, System }
use Reader::*;
/// Those there are for this system, in the order "Automatic" takes them.
pub const ALL: &[Reader] = if cfg!(all(unix, not(target_os = "macos"))) { &[Neutts, Dispatcher, Espeak] } else { &[Neutts, System] };
impl Reader {
    pub fn id(self) -> &'static str { match self { Neutts => "neutts", Dispatcher => "speech-dispatcher", Espeak => "espeak", System => "system" } }
    pub fn name(self) -> &'static str { match self { Neutts => "NeuTTS Mini 1", Dispatcher => "Speech Dispatcher", Espeak => "eSpeak NG", System => if cfg!(windows) { "Windows voice" } else { "Mac voice" } } }
    fn about(self) -> String { match self { Neutts => format!("Sounds natural · 8 languages · {}", memory(tts::size())), Dispatcher => "Uses the voice your system is set to".into(), Espeak => "Small and quick, sounds robotic · over 100 languages".into(), System => "Comes with your system".into() } }
    pub fn here(self) -> bool { match self { Neutts => tts::here(), System => true, Dispatcher => program("spd-say").is_some(), Espeak => program("espeak-ng").or_else(|| program("espeak")).is_some() } }
    /// Whether it knows a language: the system's are asked for any.
    pub fn speaks(self, lang: &str) -> bool { self != Neutts || tts::speaks(lang) }
}
pub fn program(n: &str) -> Option<std::path::PathBuf> { tv_core::util::which(n, &std::env::vars().collect()).map(Into::into) }
/// Those that are here. Looked for once a second at most: the settings ask for it whenever they are drawn.
pub fn here() -> Vec<Reader> {
    static LAST: Mutex<Option<(Instant, Vec<Reader>)>> = Mutex::new(None); let mut l = LAST.lock().unwrap(); if let Some((_, v)) = l.as_ref().filter(|l| l.0.elapsed() < Duration::from_secs(1)) { return v.clone(); }
    let v: Vec<Reader> = ALL.iter().copied().filter(|r| r.here()).collect(); *l = Some((Instant::now(), v.clone())); v
}
/// Which one reads a text of this language: the chosen one if it is here and can, else the first that can. Err: whether any is here at all.
pub fn pick(chosen: &str, lang: &str, here: &[Reader]) -> Result<Reader, bool> { here.iter().find(|r| r.id() == chosen && r.speaks(lang)).or_else(|| here.iter().find(|r| r.speaks(lang))).copied().ok_or(!here.is_empty()) }
/// What installs one, for the package manager that is here. It is run in a terminal, where it asks for the password itself.
fn install(r: Reader, has: impl Fn(&str) -> bool) -> Option<String> {
    let (sudo, l) = (if has("sudo") { "sudo " } else if has("doas") { "doas " } else { "" }, [("pacman", "pacman -S --needed", "espeak-ng", "speech-dispatcher espeak-ng"), ("apt", "apt install", "espeak-ng", "speech-dispatcher speech-dispatcher-espeak-ng"), ("dnf", "dnf install", "espeak-ng", "speech-dispatcher speech-dispatcher-utils speech-dispatcher-espeak-ng"), ("zypper", "zypper install", "espeak-ng", "speech-dispatcher"), ("apk", "apk add", "espeak-ng", "speech-dispatcher espeak-ng"), ("xbps-install", "xbps-install -S", "espeak-ng", "speech-dispatcher espeak-ng")]);
    let m = l.iter().find(|m| has(m.0))?; match r { Espeak => Some(format!("{sudo}{} {}", m.1, m.2)), Dispatcher => Some(format!("{sudo}{} {}", m.1, m.3)), _ => None }
}
fn installs(r: Reader) -> Option<String> { install(r, |n| program(n).is_some()) }

/// The download under way. `wrong`: why the last one failed.
#[derive(Default)] pub struct Fetch { down: Option<Down>, wrong: String }
struct Down { got: u64, all: u64, stop: bool }
impl App {
    /// `then`: what waits to be read, and in which chat.
    pub fn open_voices(&mut self, then: Option<(String, String)>) { self.voice_get.wrong.clear(); self.open_sheet(Box::new(Voices { then, get: None, done: false })); }
    fn choose_voice(&mut self, r: Reader) { crate::settings::put(self, "thread.readAloud", json!(r.id())); }
    fn fetch_voice(&mut self, token: String) {
        if self.voice_get.down.is_some() { return; } tts::STOP.store(false, SeqCst); self.voice_get = Fetch { down: Some(Down { got: 0, all: tts::size(), stop: false }), wrong: String::new() }; self.all = true;
        std::thread::spawn(move || {
            let last = Mutex::new(Instant::now() - Duration::from_secs(1)); let say = |got: u64, all: u64| { let Ok(mut l) = last.try_lock() else { return }; if l.elapsed() < Duration::from_millis(100) && got < all { return; } *l = Instant::now(); tell(Ev::Chat(String::new(), "voices", json!({ "got": got, "all": all }))); };
            let r = tts::download(&token, &say); tell(Ev::Chat(String::new(), "voices", json!({ "ok": r.is_ok(), "error": r.err() })));
        });
    }
    pub fn voices_said(&mut self, v: &Value) {
        self.all = true; if let Some(got) = v["got"].as_u64() { if let Some(d) = &mut self.voice_get.down { d.got = got; } return; } let stopped = self.voice_get.down.take().is_some_and(|d| d.stop);
        if v["ok"] == true { self.choose_voice(Neutts); if !self.sheet(|s, a| { s.told(a, "voices", Value::Null); !s.over() }) { self.toast(Toast::new(Kind::Good, "NeuTTS Mini 1 is ready").more("Answers are read aloud with it from now on.")); } return; }
        let e = v["error"].as_str().unwrap_or("It stopped by itself.").to_owned(); if stopped || e == tv_core::stt::STOPPED { return; } self.voice_get.wrong = e.clone(); if !self.sheet(|s, a| { s.told(a, "voices-wrong", Value::Null); true }) { self.toast(Toast::new(Kind::Bad, "Could not download the voice").more(&e).with("Try again", Act::Chat(String::new(), "voices".into())).lasting(9000)); }
    }
}

const SHUT: u32 = 1; const BACK: u32 = 2; const FIELD: u32 = 3; const FETCH: u32 = 4; const LICENCE: u32 = 5; const TOKENS: u32 = 6; const STOP: u32 = 7; const USE: u32 = 10; const DROP: u32 = 20; const TRY: u32 = 30; const GET: u32 = 40;
/// `get`: the page that asks for a token stands in its place, with one that is on this computer already.
struct Voices { then: Option<(String, String)>, get: Option<(Field, Option<String>)>, done: bool }
impl Voices {
    /// One is here now, or was taken: go on with what waited for it.
    fn go(&mut self, a: &mut App) { if let Some((id, text)) = self.then.take() { a.speak(&id, &text); self.done = true; } }
    fn token(&self) -> Option<String> { let (f, known) = self.get.as_ref()?; let t = f.text.trim(); if t.is_empty() { known.clone() } else { Some(t.to_owned()) } }
    fn start(&mut self, a: &mut App) { if let Some(t) = self.token() { self.get = None; a.fetch_voice(t); } }
    fn ask(&mut self, a: &mut App, cv: &mut Canvas) {
        let (f, known) = self.get.as_ref().unwrap(); let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let one = p.one(); let tw = z(460.0).min(a.size.0 - z(32.0)) - z(42.0);
        let wrap = |cv: &mut Canvas, s: &str, w: i32| crate::view::wrap(cv, s, w, 13.0 * k).into_iter().map(|l| l.into_iter().map(|p| p.0).collect::<String>()).collect::<Vec<_>>(); let step = z(18.2);
        let why = wrap(cv, "Its makers, Neuphonic, give it to anyone who accepted their licence with a free Hugging Face account. Companies with a revenue of $1 million or more need a paid licence.", tw); let end = wrap(cv, "The token is used for this download only and isn't saved.", tw);
        let steps = z(40.0) * 2 + z(32.0); let h = z(61.0) + why.len() as i32 * step + z(14.0) + steps + z(12.0) + end.len() as i32 * step + z(16.0) + z(45.0); let r = p.page(a, cv, 460.0, h as f32 / k, 16.0); let (x, w) = (r.x + z(21.0), r.w - z(42.0));
        cv.text(x, r.y + z(40.2), "Get NeuTTS Mini 1", SEMIBOLD, 15.0 * k, t.fg); p.button(a, cv, Rect::new(x + w - z(28.0), r.y + z(21.0), z(28.0), z(28.0)), icon("x"), SHUT, false); let mut y = r.y + z(61.0); for l in why { cv.text(x, y + z(13.4), &l, REGULAR, 13.0 * k, t.muted); y += step; } y += z(14.0);
        for (n, l, b, part) in [("1", "Accept the licence", "Open the model's page", LICENCE), ("2", if known.is_some() { "Token: the one of this computer's hf login" } else { "Make a token with read access" }, "Open tokens", TOKENS)] {
            let c = Rect::new(x, y + z(4.0), z(20.0), z(20.0)); cv.round(c, 10.0 * k, mix(t.bg, t.fg, 0.1), 1.0, 2.0); let nw = cv.width(n, MEDIUM, 12.0 * k); cv.text(c.x + (c.w - nw) / 2, c.y + z(14.2), n, MEDIUM, 12.0 * k, t.fg); let bw = p.word(a, cv, x + w, y + z(2.0), b, part); cv.fit(x + z(30.0), y + z(18.6), w - z(42.0) - bw, l, REGULAR, 13.0 * k, t.fg); y += z(40.0);
        }
        let b = Rect::new(x, y, w, z(32.0)); crate::sheet::entry(cv, b, &t, k, 10.0, true, p.on(FIELD)); f.hush.set(true); let base = b.y + z(20.6); if f.text.is_empty() { cv.fit(b.x + z(13.0), base, b.w - z(26.0), if known.is_some() { "Leave empty to use that one, or paste another" } else { "Paste the token here (hf_…)" }, REGULAR, 13.0 * k, t.dim); } crate::view::field(cv, f, b.x + z(13.0), base, b.w - z(26.0), 13.0 * k, &t, k); a.hits.push((b, crate::app::Hit::Sheet(FIELD))); y += z(44.0);
        for l in end { cv.text(x, y + z(13.4), &l, REGULAR, 13.0 * k, t.dim); y += step; }
        let can = self.token().is_some(); let f = Rect::new(r.x, r.y + r.h - z(45.0), r.w, z(45.0)); let was = cv.clip; cv.clip = f.cut(&was); let low = t.surface; cv.round(r, 19.0 * k, low, 1.0, 4.0); cv.fill(Rect { h: one, ..f }, t.line); cv.clip = was;
        let l = format!("Download {}", memory(tts::size())); let n = cv.width(&l, MEDIUM, 13.0 * k) + z(22.0); let o = Rect::new(r.x + r.w - z(13.0) - n, f.y + z(10.5), n, z(24.0)); let c = if can { mix(t.fg, t.bg, if p.on(FETCH) { 0.12 } else { 0.0 }) } else { mix(low, t.fg, 0.3) }; cv.round(o, 10.0 * k, c, 1.0, 4.0); cv.text(o.x + z(11.0), o.y + z(16.6), &l, MEDIUM, 13.0 * k, t.bg); if can { a.hits.push((o, crate::app::Hit::Sheet(FETCH))); }
        p.word(a, cv, o.x - z(8.0), o.y, "Back", BACK); p.edge(cv, r);
    }
}
impl Sheet for Voices {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        if self.get.is_some() { return self.ask(a, cv); }
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let one = p.one(); let have = here(); let now = crate::settings::value(a, "thread.readAloud"); let now = have.iter().find(|r| Some(r.id()) == now.as_str()).or(have.first()).copied(); let w = z(460.0).min(a.size.0 - z(32.0));
        let flat = |l: Vec<Vec<(String, bool)>>| l.into_iter().map(|l| l.into_iter().map(|p| p.0).collect::<String>()).collect::<Vec<_>>(); let bad = !a.voice_get.wrong.is_empty(); let top = if bad { format!("Could not download the voice. {}", a.voice_get.wrong) } else if have.is_empty() { "No voice was found on this computer. Get one of these to have answers read aloud.".into() } else { String::new() }; let top = if top.is_empty() { vec![] } else { flat(crate::view::wrap(cv, &top, w - z(42.0) - if bad { z(24.0) } else { 0 }, 13.0 * k)) };
        let step = z(18.2); let said = if top.is_empty() { 0 } else { top.len() as i32 * step + z(14.0) }; let row = z(56.0) + one; let h = z(61.0) + said + ALL.len() as i32 * row + z(45.0); let r = p.page(a, cv, 460.0, h as f32 / k, 16.0); let (x, w) = (r.x + z(21.0), r.w - z(42.0));
        cv.text(x, r.y + z(40.2), "Voices for reading aloud", SEMIBOLD, 15.0 * k, t.fg); p.button(a, cv, Rect::new(x + w - z(28.0), r.y + z(21.0), z(28.0), z(28.0)), icon("x"), SHUT, false); let mut y = r.y + z(61.0);
        if bad { cv.icon(x as f32 + 8.0 * k, y as f32 + 8.0 * k, icon("warning-circle"), 14.0 * k, t.error, false); } for l in top { cv.text(x + if bad { z(24.0) } else { 0 }, y + z(13.4), &l, REGULAR, 13.0 * k, t.muted); y += step; } if said > 0 { y += z(14.0); }
        for (i, v) in ALL.iter().copied().enumerate() {
            let i = i as u32; cv.fill(Rect::new(x, y, w, one), t.line); let y0 = y + one; y += row; let mid = y0 + z(28.0); let on = have.contains(&v); let mut at = x + w; let slot = |at: i32| Rect::new(at - z(28.0), mid - z(14.0), z(28.0), z(28.0)); let down = if v == Neutts { a.voice_get.down.as_ref().map(|d| (d.got, d.all, d.stop)) } else { None }; let mut about = v.about();
            if let Some((got, all, stop)) = down {
                p.button(a, cv, slot(at), icon("x"), STOP, true); at -= z(36.0); about = if stop { "Stopping…".into() } else if got == 0 { "Asking Hugging Face…".into() } else { format!("{} of {} · {}%", memory(got), memory(all), got * 100 / all.max(1)) };
                let b = Rect::new(x + z(2.0), y0 + z(48.0), w - z(2.0), z(3.0).max(2)); cv.round(b, 1.5 * k, mix(t.bg, t.fg, 0.1), 1.0, 2.0); let g = (b.w as f64 * got as f64 / all.max(1) as f64) as i32; if g > 2 { cv.round(Rect { w: g, ..b }, 1.5 * k, t.fg, 1.0, 2.0); }
            } else if on {
                if now == Some(v) { let b = slot(at); cv.icon(b.x as f32 + 14.0 * k, b.y as f32 + 14.0 * k, icon("check-circle"), 16.0 * k, crate::flow::success(&t), false); } else { p.button(a, cv, slot(at), icon("check"), USE + i, false); } at -= z(30.0);
                p.button(a, cv, slot(at), icon("speaker-high"), TRY + i, false); at -= z(30.0); if v == Neutts { p.button(a, cv, slot(at), icon("trash"), DROP + i, true); at -= z(30.0); }
            } else if let Some(e) = (v == Neutts).then(tts::cannot).flatten() { about = e.into(); }
            else if v == Neutts { at -= p.word(a, cv, at, mid - z(12.0), "Download…", GET + i); } else if installs(v).is_some() { at -= p.word(a, cv, at, mid - z(12.0), "Install", GET + i); } else { about = "Install it with your system's package manager".into(); }
            let room = at - z(10.0) - x; cv.fit(x + z(2.0), y0 + z(24.0), room, v.name(), MEDIUM, 13.0 * k, t.fg); cv.fit(x + z(2.0), y0 + z(41.6), room, &about, REGULAR, 12.0 * k, t.muted);
        }
        let f = Rect::new(r.x, r.y + r.h - z(45.0), r.w, z(45.0)); let was = cv.clip; cv.clip = f.cut(&was); cv.round(r, 19.0 * k, t.surface, 1.0, 4.0); cv.fill(Rect { h: one, ..f }, t.line); cv.fit(x, f.y + z(26.6), w, "Everything is read on this computer. No text is sent anywhere.", REGULAR, 12.0 * k, t.dim); cv.clip = was; p.edge(cv, r);
    }
    fn click(&mut self, a: &mut App, part: u32, n: u8) -> bool {
        let of = |from: u32| ALL.get(part.wrapping_sub(from) as usize).copied();
        match part {
            0 => {} SHUT => return false, BACK => self.get = None, FIELD => if let (Some((f, _)), true) = (&mut self.get, n > 1) { f.all = !f.text.is_empty(); }, FETCH => self.start(a), LICENCE => { tv_core::files::open(tts::PAGE); } TOKENS => { tv_core::files::open(tts::TOKENS); } STOP => if let Some(d) = &mut a.voice_get.down { d.stop = true; tts::STOP.store(true, SeqCst); },
            GET.. => match of(GET) { Some(Neutts) => { a.voice_get.wrong.clear(); self.get = Some((Field { once: true, ..Default::default() }, tts::known_token())); } Some(r) => if let Some(c) = installs(r) { a.run_in_tab(&format!("Install {}", r.name()), c, true); return false; }, None => {} },
            TRY.. => if let Some(r) = of(TRY) { a.try_voice(r); }, DROP.. => a.warn("Delete NeuTTS Mini 1?", format!("To use it again, its {} have to be downloaded again.", memory(tts::size())), "Delete", Act::Sheet("drop".into())),
            USE.. => if let Some(r) = of(USE) { a.choose_voice(r); self.go(a); return !self.done; }, _ => {}
        } true
    }
    fn did(&mut self, a: &mut App, what: &str) -> bool { if what == "drop" { a.hush(); if let Err(e) = tts::remove() { a.toast(Toast::new(Kind::Bad, &*e)); } if crate::settings::value(a, "thread.readAloud") == Neutts.id() { crate::settings::put(a, "thread.readAloud", json!("")); } } true }
    fn key(&mut self, a: &mut App, e: &KeyEvent, m: ModifiersState) -> bool { match (&e.logical_key, &mut self.get) { (Key::Named(NamedKey::Escape), Some(_)) => self.get = None, (Key::Named(NamedKey::Escape), None) => return false, (Key::Named(NamedKey::Enter), Some(_)) => self.start(a), (_, Some((f, _))) => { let _ = f.key(e, m); } _ => {} } true }
    fn text(&mut self, _a: &mut App, t: &str) { if let Some((f, _)) = &mut self.get { f.put(t.trim()); } }
    fn typing(&mut self) -> Option<&mut Field> { self.get.as_mut().map(|g| &mut g.0) }
    fn cursor(&self, _a: &App, part: u32) -> u8 { match part { 0 => 2, FIELD => 1, _ => 0 } }
    fn told(&mut self, a: &mut App, what: &str, _: Value) { if what == "voices" { self.go(a); } }
    fn over(&self) -> bool { self.done }
    /// Something may have been installed meanwhile.
    fn tick(&mut self, a: &mut App, now: Instant) -> Option<Instant> { if self.get.is_some() { return None; } a.all = true; Some(now + Duration::from_millis(1100)) }
    fn tip(&self, _a: &App, part: u32) -> Option<String> { Some(match part { SHUT => "Close (Esc)", BACK => "Back to the voices (Esc)", STOP => "Stop the download", USE..DROP => "Use this voice", DROP..TRY => "Delete", TRY..GET => "Hear it", _ => return None }.into()) }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn which_reads() {
        assert_eq!(pick("", "en", &[]), Err(false)); assert_eq!(pick("espeak", "en", &[Neutts, Dispatcher, Espeak]), Ok(Espeak)); assert_eq!(pick("", "fr", &[Neutts, Espeak]), Ok(Neutts)); assert_eq!(pick("neutts", "ar", &[Neutts, Espeak]), Ok(Espeak)); assert_eq!(pick("neutts", "ar", &[Neutts]), Err(true)); assert_eq!(pick("espeak", "en", &[Neutts]), Ok(Neutts));
    }
    #[test] fn commands() {
        assert_eq!(install(Espeak, |n| ["sudo", "pacman"].contains(&n)).as_deref(), Some("sudo pacman -S --needed espeak-ng")); assert_eq!(install(Espeak, |n| ["doas", "apk"].contains(&n)).as_deref(), Some("doas apk add espeak-ng")); assert_eq!(install(Dispatcher, |n| ["sudo", "apt"].contains(&n)).as_deref(), Some("sudo apt install speech-dispatcher speech-dispatcher-espeak-ng")); assert!(install(Espeak, |n| n == "sudo").is_none());
    }
}
