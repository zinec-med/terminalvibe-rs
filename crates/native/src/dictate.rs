//! Dictation: the microphone of a chat's composer. This program once more, out of sight (hear.rs), listens and writes down what is
//! said, with Vosk or Whisper; Claude Code's own /voice does it by itself. Unused for five minutes, that ends.
use crate::addmodel::{Add, Then as Next};
use crate::app::{Act, App};
use crate::ask::Dialog;
use crate::chat::api;
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::menu::{Item, Menu};
use crate::paint::{Canvas, Rect};
use crate::sheet::{Pen, Sheet};
use crate::theme::mix;
use crate::toasts::{Kind, Toast};
use crate::view::mono;
use crate::{tell, Ev};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::cell::OnceCell;
use std::time::{Duration, Instant};
use tv_core::hub::{self, Kind as Sort, Own};
use tv_core::stt::{STOP, STOPPED};
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

const WHISPER: &str = "whisper-tiny-multilingual"; const VOICE: &str = "claude-voice"; const FIRST: &str = "vosk-model-small-en-us-0.15";
/// Name, what it is called, and how many MB it takes.
const MODELS: [(&str, &str, u32); 21] = [(WHISPER, "Auto · Whisper (99 languages)", 42), (FIRST, "English (US)", 40), ("vosk-model-small-en-in-0.4", "English (India)", 36), ("vosk-model-small-ar-0.3", "Arabic", 100), ("vosk-model-small-ar-tn-0.1-linto", "Arabic (Tunisian)", 158),
    ("vosk-model-small-fr-0.22", "French", 40), ("vosk-model-small-es-0.42", "Spanish", 38), ("vosk-model-small-de-0.15", "German", 44), ("vosk-model-small-it-0.22", "Italian", 47), ("vosk-model-small-pt-0.3", "Portuguese", 31), ("vosk-model-small-nl-0.22", "Dutch", 39), ("vosk-model-small-ru-0.22", "Russian", 44),
    ("vosk-model-small-uk-v3-small", "Ukrainian", 137), ("vosk-model-small-pl-0.22", "Polish", 51), ("vosk-model-small-tr-0.3", "Turkish", 35), ("vosk-model-small-fa-0.42", "Persian", 51), ("vosk-model-small-hi-0.22", "Hindi", 42), ("vosk-model-small-cn-0.22", "Chinese", 42), ("vosk-model-small-ja-0.22", "Japanese", 47), ("vosk-model-small-ko-0.22", "Korean", 83), ("vosk-model-small-vn-0.4", "Vietnamese", 32)];
fn label(n: &str) -> &str { if n == VOICE { "Claude Code voice" } else if n == tv_core::stt::TINYLID { "Auto-detect" } else if let Some(p) = tv_core::stt::tinyasr_pack(n) { p.label } else { MODELS.iter().find(|m| m.0 == n).map_or(n, |m| m.1) } }
fn title(n: &str) -> &str { if n == tv_core::stt::TINYLID { "Auto-detect language" } else if let Some(p) = tv_core::stt::tinyasr_pack(n) { p.label } else { match n { WHISPER => "onnx-community/whisper-tiny", VOICE => "Claude Code voice", n => n } } }
fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }

#[derive(PartialEq, Clone, Copy)] enum At { Opening, Live, Stopping }
#[derive(Clone, Copy)] pub enum Then { Send, Schedule }
struct Run { chat: String, at: At, name: String, auto: bool, lang: String, sync: LiveSync, wrote: bool, level: f32, shown: f32, past: Vec<f32>, peak: f32, until: Option<Instant>, then: Option<Then> }
/// `label`: what it is called to the user. `stop`: it was told to end.
struct Down { name: String, label: String, stop: bool, got: f64, total: f64, speed: f64, last: Option<(f64, Instant)>, since: Instant }
/// `asks`: a question on the screen, and what a "no" to it does.
#[derive(Default)] pub struct Dictate { /** The models from Hugging Face that are here, read when they are asked for. */ own: OnceCell<Vec<Own>>, run: Option<Run>, n: u32, ear: Option<Ear>, rest: Option<Instant>, down: Option<Down>, notice: String, asks: Option<Value>, pub may: HashSet<String> }

/// The one that listens. It ends with this, or when its input does.
struct Ear { child: std::process::Child, to: std::process::ChildStdin }
impl Drop for Ear { fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); } }
impl Ear {
    fn open() -> Result<Ear, String> {
        use std::io::BufRead; use std::process::{Command, Stdio}; let bad = |e: std::io::Error| format!("The listener didn't start: {e}");
        // On Linux an update may have put another file in this one's place: that one still is what runs.
        let me = if cfg!(target_os = "linux") { "/proc/self/exe".into() } else { std::env::current_exe().map_err(bad)? }; let mut c = Command::new(me); c.arg(crate::hear::WORD).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)] { use std::os::windows::process::CommandExt; c.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW); }
        let mut child = c.spawn().map_err(bad)?; let (to, from, id) = (child.stdin.take().unwrap(), child.stdout.take().unwrap(), child.id());
        std::thread::spawn(move || { for l in std::io::BufReader::new(from).lines().map_while(Result::ok) { if let Ok(v) = serde_json::from_str::<Value>(&l) { tell(Ev::Chat(String::new(), "mic", v)); } } tell(Ev::Chat(String::new(), "mic", json!({ "is": "gone", "id": id }))); }); Ok(Ear { child, to })
    }
}
fn here() -> HashSet<String> { let mut l: HashSet<String> = tv_core::stt::list().as_array().into_iter().flatten().filter_map(|n| n.as_str().map(Into::into)).collect(); if tv_core::stt::whisper_here() { l.insert(WHISPER.into()); } l.extend(tv_core::stt::TINYASR_PACKS.iter().filter(|p| tv_core::stt::tinyasr_here(p.id)).map(|p| p.id.to_owned())); l.extend(hub::list().into_iter().map(|m| m.id)); l }
impl Dictate { pub fn busy(&self) -> bool { self.down.is_some() } fn own(&self) -> &[Own] { self.own.get_or_init(hub::list) } fn one(&self, id: &str) -> Option<&Own> { if hub::is_own(id) { self.own().iter().find(|m| m.id == id) } else { None } } }
/// Which size of a model it is, where that is worth a word.
fn sort(m: &Own) -> &str { if m.kind == Sort::Vosk || m.choice == "quantized" { "" } else { &m.choice } }

impl App {
    fn voice_can(&self, _id: Option<&str>) -> bool { false }
    pub fn mic_auto(&self) -> bool { self.set["threadSettings"]["dictationAuto"] == true }
    fn mic_set_auto(&mut self, on: bool) { crate::settings::put(self, "thread.dictationAuto", json!(on)); }
    fn mic_skipped(&self) -> HashSet<String> { self.set["threadSettings"]["dictationSkip"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(Into::into)).collect() }
    fn mic_in_pool(&self, id: &str) -> bool { !self.mic_skipped().contains(id) }
    fn mic_toggle_pool(&mut self, id: &str, have: &HashSet<String>) {
        let mut skip = self.mic_skipped();
        if skip.contains(id) { skip.remove(id); } else {
            let active = have.iter().filter(|m| *m != VOICE && !skip.contains(*m)).count();
            if active <= 1 { return; }
            skip.insert(id.to_owned());
        }
        let mut list: Vec<String> = skip.into_iter().collect(); list.sort();
        crate::settings::put(self, "thread.dictationSkip", json!(list));
    }
    fn mic_pool(&self, have: &HashSet<String>) -> Vec<Value> {
        let skip = self.mic_skipped();
        self.mic_choices(None).into_iter().filter(|n| *n != VOICE && have.contains(n) && !skip.contains(n)).map(|n| {
            let kind = if tv_core::stt::is_tinyasr(&n) { "tinyasr" } else if self.mic_writes(&n) { "whisper" } else { "vosk" };
            json!({ "id": n, "kind": kind, "label": self.mic_name(&n), "lang": tv_core::stt::model_lang(&n) })
        }).collect()
    }
    /// Short language tag shown beside the Style 4 oscilloscope while Auto (TinyLID) is active.
    pub fn mic_lang_tag(&self, id: &str) -> Option<&str> { self.dictate.run.as_ref().filter(|r| r.chat == id && r.at == At::Live && r.auto && !r.lang.is_empty()).map(|r| r.lang.as_str()) }
    fn mic_model(&self, id: Option<&str>) -> String { let s = &self.set["threadSettings"]; if s["claudeVoice"] == true && self.voice_can(id) { VOICE.into() } else { let n = s["dictation"].as_str().filter(|n| !n.is_empty()).unwrap_or(FIRST); if hub::is_own(n) && self.dictate.one(n).is_none() { self.mic_spare() } else { n.into() } } }
    /// What listens where a model that was chosen isn't here any more: one that is here, if there is any.
    fn mic_spare(&self) -> String { let here = |n: &str| tv_core::stt::file(n).is_some_and(|f| f.is_file()); if let Some(p) = tv_core::stt::TINYASR_PACKS.iter().find(|p| tv_core::stt::tinyasr_here(p.id)) { p.id.into() } else if tv_core::stt::whisper_here() { WHISPER.into() } else if here(FIRST) { FIRST.into() } else { self.dictate.own().first().map(|m| m.id.clone()).or(MODELS.iter().map(|m| m.0).find(|n| here(n)).map(Into::into)).unwrap_or(FIRST.into()) } }
    /// What a model is called: those from Hugging Face by their repository.
    fn mic_name(&self, n: &str) -> String { match self.dictate.one(n) { Some(m) => { let s = sort(m); if s.is_empty() { m.name().into() } else { format!("{} · {s}", m.name()) } } None => self.dictate.down.as_ref().filter(|d| d.name == n).map_or_else(|| label(n).into(), |d| d.label.clone()) } }
    pub fn mic_label(&self) -> String { if self.mic_auto() { return "Auto-detect".into(); } let n = self.mic_model(self.chat_active().as_deref()); match self.dictate.one(&n) { Some(m) => format!("{} · {}", self.mic_name(&n), crate::tasks::memory(m.size)), None => self.mic_name(&n) } }
    fn mic_choices(&self, id: Option<&str>) -> Vec<String> {
        let own = self.dictate.own(); let coming = self.dictate.down.as_ref().filter(|d| hub::is_own(&d.name) && !own.iter().any(|m| m.id == d.name)).map(|d| d.name.clone());
        self.voice_can(id).then(|| VOICE.to_owned()).into_iter().chain(coming).chain(own.iter().map(|m| m.id.clone())).chain(tv_core::stt::TINYASR_PACKS.iter().map(|p| p.id.to_owned())).chain(MODELS.iter().map(|m| m.0.to_owned())).collect()
    }
    fn mic_choose(&mut self, n: &str) { let v = n == VOICE; if !v { crate::settings::put(self, "thread.dictation", json!(n)); } crate::settings::put(self, "thread.claudeVoice", json!(v)); self.mic_set_auto(false); }
    /// What a chat's composer shows: 1 it opens the microphone, 2 it listens, 3 it writes down the rest.
    pub fn mic_on(&self, id: &str) -> u8 { self.dictate.run.as_ref().filter(|r| r.chat == id).map_or(0, |r| match r.at { At::Opening => 1, At::Live => 2, At::Stopping => 3 }) }
    /// The microphone's button.
    pub fn mic(&mut self, id: &str) { match self.dictate.run.as_ref().map(|r| r.at) { Some(At::Live) => self.mic_stop(true), Some(_) => {} None => self.mic_start(id) } }
    /// Its shortcut. False: the keys are for something else.
    pub fn mic_toggle(&mut self) -> bool { if self.dictate.run.is_some() { self.mic_stop(true); return true; } let Some(id) = self.chat_active().or_else(|| self.asking().map(|k| format!("ask:{k}"))) else { return false }; self.mic_start(&id); true }
    fn mic_start(&mut self, id: &str) {
        self.know_agents(); self.dictate.own = OnceCell::new(); let have = here();
        if self.mic_auto() {
            let pool = self.mic_pool(&have);
            if !tv_core::stt::tinylid_here() || pool.is_empty() {
                if !tv_core::stt::tinylid_here() && self.dictate.down.is_none() { self.mic_fetch(tv_core::stt::TINYLID); }
                return self.mic_models(Some(id));
            }
            let d = &mut self.dictate; d.n += 1; d.rest = None; d.run = Some(Run { chat: id.into(), at: At::Opening, name: tv_core::stt::TINYLID.into(), auto: true, lang: "AUTO".into(), sync: LiveSync::default(), wrote: false, level: 0.0, shown: 0.0, past: vec![], peak: 0.0, until: None, then: None });
            let v = json!({ "do": "start", "n": d.n, "name": tv_core::stt::TINYLID, "label": "Auto-detect", "kind": "auto", "pool": pool });
            if let Err(e) = self.mic_do(v) { self.mic_failed(false, &e); } self.redraw_chat(id); return;
        }
        let name = self.mic_model(Some(id)); let was = st(&self.set["threadSettings"], "dictation").to_owned();
        // The one that was chosen lost its files: say so once, and go on with what there is.
        if name != VOICE && hub::is_own(&was) && was != name { let l = self.mic_name(&name); self.mic_choose(&name); self.toast(Toast::new(Kind::Plain, "The speech model you chose isn't here any more").more(&format!("Dictation uses {l} instead."))); } if name != VOICE && !have.contains(&name) { return self.mic_models(Some(id)); }
        let d = &mut self.dictate; d.n += 1; d.rest = None; d.run = Some(Run { chat: id.into(), at: At::Opening, name: name.clone(), auto: false, lang: String::new(), sync: LiveSync::default(), wrote: false, level: 0.0, shown: 0.0, past: vec![], peak: 0.0, until: None, then: None });
        let v = json!({ "do": "start", "n": d.n, "name": name, "label": self.mic_name(&name), "kind": match &*name { VOICE => "claude", n if tv_core::stt::is_tinyasr(n) => "tinyasr", n if self.mic_writes(n) => "whisper", _ => "vosk" } }); if let Err(e) = self.mic_do(v) { self.mic_failed(false, &e); } self.redraw_chat(id);
    }
    /// Whether it is a Whisper: those write down what was said between two pauses.
    fn mic_writes(&self, n: &str) -> bool { n == WHISPER || self.dictate.one(n).is_some_and(|m| m.kind == Sort::Whisper) }
    /// Whether the active dictation in `id` streams live text as you speak (TinyASR, Vosk, or Auto TinyLID).
    pub fn mic_streams(&self, id: &str) -> bool { self.dictate.run.as_ref().is_some_and(|r| r.chat == id && r.at == At::Live && (r.auto || streams_kind(&r.name, self.mic_writes(&r.name)))) }
    /// Tell the listener, started with the first word to it.
    fn mic_do(&mut self, v: Value) -> Result<(), String> {
        use std::io::Write; if self.dictate.ear.is_none() { self.dictate.ear = Some(Ear::open()?); } let e = self.dictate.ear.as_mut().unwrap(); writeln!(e.to, "{v}").and_then(|_| e.to.flush()).map_err(|e| { self.dictate.ear = None; e.to_string() })
    }
    fn mic_quit(&mut self, keep: bool) { if self.dictate.ear.is_some() { let _ = self.mic_do(json!({ "do": "stop", "keep": keep })); } }
    /// `rest`: what was said last is still written down. Without, nothing comes after this.
    pub fn mic_stop(&mut self, rest: bool) {
        let Some(r) = &mut self.dictate.run else { return }; if r.at == At::Stopping { return; } let name = r.name.clone(); let voice = name == VOICE; let was = r.at; r.at = At::Stopping; let id = r.chat.clone(); let rest = rest && was == At::Live; let n = self.dictate.n;
        self.mic_quit(rest);
        if voice && was == At::Live { std::thread::spawn(move || { let v = api("claude-voice:stop", &[json!(rest)]).unwrap_or_else(|e| json!({ "error": e })); if rest { tell(Ev::Chat(String::new(), "mic", json!({ "is": "heard", "n": n, "v": v }))); } }); }
        if rest { let work = self.dictate.run.as_ref().and_then(|r| self.dictate.one(&r.name)).map_or(1.0, |m| m.work); let long = match &*name { VOICE => 12, n if tv_core::stt::is_tinyasr(n) || n == tv_core::stt::TINYLID => 15, n if self.mic_writes(n) => (60.0 * work.clamp(1.0, 10.0)) as u64, _ => 30 }; if let Some(r) = &mut self.dictate.run { r.until = Some(Instant::now() + Duration::from_secs(long)); } } else { self.mic_over(); } self.redraw_chat(&id); self.caret();
    }
    /// Stop, and go on with this once all is written.
    pub fn mic_then(&mut self, t: Then) { if let Some(r) = &mut self.dictate.run { if r.at == At::Opening { return; } r.then = Some(t); if r.at == At::Live { self.mic_stop(true); } } }
    fn mic_over(&mut self) {
        let Some(r) = self.dictate.run.take() else { return }; self.dictate.rest = Some(Instant::now() + Duration::from_secs(300)); self.keep_draft(&r.chat); self.redraw_chat(&r.chat); self.caret();
        match r.then { Some(Then::Send) => if let Some(k) = r.chat.strip_prefix("ask:") { self.ask_run(k, false) } else { self.submit(&r.chat) }, Some(Then::Schedule) => if self.chats.get_mut(&r.chat).is_some_and(|c| c.has_input()) { self.schedule_chat(&r.chat); }, None => {} }
    }
    fn mic_failed(&mut self, denied: bool, why: &str) {
        if let Some(r) = self.dictate.run.take() { self.redraw_chat(&r.chat); } self.dictate.rest = Some(Instant::now() + Duration::from_secs(300)); if why.is_empty() && !denied { return; }
        self.toast(if denied { Toast::new(Kind::Bad, "No microphone available").more("Allow microphone access, or connect one, to dictate.") } else { Toast::new(Kind::Bad, "Dictation failed").more(why) });
    }
    /// The words so far, where the cursor was when it began (or where the user last edited).
    fn mic_write(&mut self, done: &str, part: &str) {
        let Some(chat) = self.dictate.run.as_ref().map(|r| r.chat.clone()) else { return };
        let (cur_text, cur_sel) = if let Some(k) = chat.strip_prefix("ask:") {
            let Some(b) = self.asks.get(k) else { return }; let c = b.field.cur.min(b.field.text.len()); (b.field.text.clone(), b.field.span().map_or(c..c, |s| s.0..s.1))
        } else { let Some(c) = self.chats.get(&chat) else { return }; (c.edit.text.clone(), c.edit.sel()) };
        let Some(r) = &mut self.dictate.run else { return };
        let Some((all, head, reanchored)) = r.sync.apply(&cur_text, cur_sel, done, part) else { return };
        if reanchored { r.wrote = false; }
        if let Some(k) = r.chat.strip_prefix("ask:") { if let Some(b) = self.asks.get_mut(k) { b.field = crate::app::Field { cur: head, text: all, ..Default::default() }; } self.caret(); self.all = true; return; } let Some(c) = self.chats.get_mut(&r.chat) else { return };
        // One undo takes all of it back.
        if !std::mem::replace(&mut r.wrote, true) { c.edit.set(&all); } else { c.edit.text = all; } c.edit.cur = head; c.edit.from = head; c.news = true; let id = r.chat.clone(); self.keep_draft(&id); self.redraw_chat(&id);
    }
    fn mic_live(&mut self) {
        let Some(r) = &mut self.dictate.run else { return }; if r.at != At::Opening { return; } let (text, s) = if let Some(b) = r.chat.strip_prefix("ask:").and_then(|k| self.asks.get(k)) { let c = b.field.cur.min(b.field.text.len()); (&b.field.text, b.field.span().map_or(c..c, |s| s.0..s.1)) } else { let Some(c) = self.chats.get(&r.chat) else { return }; (&c.edit.text, c.edit.sel()) }; r.at = At::Live; r.sync = LiveSync::start(text, s); self.all = true; let id = r.chat.clone();
        if self.set["notificationSound"] != false { crate::notices::play(crate::notices::Sound::Dictate); } self.redraw_chat(&id);
    }
    fn voice(&self, trust: bool) { let n = self.dictate.n; let bin = self.agents.found.as_ref().and_then(|f| f.get("claude").cloned().flatten()); std::thread::spawn(move || { let v = match bin { Some(b) => api("claude-voice:start", &[json!(b), json!(trust)]).unwrap_or_else(|e| json!({ "error": e })), None => json!({ "error": "Claude Code voice needs Claude Code installed." }) }; tell(Ev::Chat(String::new(), "mic", json!({ "is": "voice", "n": n, "v": v }))); }); }
    pub fn mic_said(&mut self, v: Value) {
        let what = st(&v, "is"); let same = v["n"] == self.dictate.n;
        match what {
            // It fell over, or was ended: only the first is news.
            "gone" => if self.dictate.ear.as_ref().is_some_and(|e| v["id"] == e.child.id()) { self.dictate.ear = None; if self.dictate.run.as_ref().is_some_and(|r| r.at != At::Stopping || r.name != VOICE) { self.mic_failed(false, "The speech engine stopped by itself."); } }
            "progress" => self.mic_progress(&v), "got" => self.mic_fetched(v["error"].as_str()),
            "ended" => if self.dictate.run.as_ref().is_some_and(|r| r.name == VOICE && r.at == At::Live) { self.mic_stop(true); },
            _ if !same => {}
            "failed" => self.mic_failed(v["denied"] == true, st(&v, "error")), "live" => if self.dictate.run.as_ref().is_some_and(|r| r.name == VOICE) { self.voice(false); } else { self.mic_live(); },
            "lang" => if let Some(r) = &mut self.dictate.run { let l = st(&v, "lang"); if !l.is_empty() { r.lang = l.to_uppercase(); } let id = r.chat.clone(); self.redraw_chat(&id); },
            "level" => if let Some(r) = &mut self.dictate.run { r.level = v["v"].as_f64().unwrap_or(0.0) as f32; r.peak = r.peak.max(r.level); },
            "text" => self.mic_write(st(&v, "done"), st(&v, "part")), "end" => if self.dictate.run.as_ref().is_some_and(|r| r.name != VOICE) { self.mic_over(); },
            "voice" => { let r = &v["v"]; if self.dictate.run.as_ref().is_none_or(|r| r.at != At::Opening) { if r["ok"] == true { std::thread::spawn(|| { let _ = api("claude-voice:stop", &[json!(false)]); }); } return; }
                if r["trust"] == true { self.dictate.asks = Some(json!("trust")); self.dialog = Some(Dialog { ready: true, label: format!("Claude Code asks if you trust {}, the empty folder TerminalVibe runs its voice dictation in.", st(r, "dir")), ok: "Trust folder", act: Act::Allowed, ..Default::default() }); self.all = true; }
                else if r["ok"] == true { self.mic_live(); } else { self.mic_quit(false); self.mic_failed(false, r["error"].as_str().unwrap_or("Claude Code did not start recording.")); } }
            "heard" => { let r = &v["v"]; let spoke = self.dictate.run.as_ref().is_some_and(|r| r.peak >= 0.1); if !st(r, "text").is_empty() { self.mic_write(st(r, "text"), ""); } else if spoke { let t = match r["error"].as_str() { Some(e) => Toast::new(Kind::Bad, "Dictation failed").more(e), None => Toast::new(Kind::Bad, "No speech heard").more("Claude Code heard no words. Check which microphone your system uses, and its volume.") }; self.toast(t); } self.mic_over(); }
            _ => {}
        }
    }
    /// A page wants the microphone or the camera: `v` says who and what.
    pub fn page_asks(&mut self, page: &str, v: &Value) {
        let who = crate::web::host(st(v, "from")).unwrap_or(st(v, "from").into()); let what = match (v["mic"] == true, v["cam"] == true) { (true, true) => "microphone and camera", (false, true) => "camera", _ => "microphone" }; let key = format!("{} {what}", st(v, "from"));
        if self.dictate.may.contains(&key) { return self.web.say(page, "answer", json!({ "n": v["n"], "ok": true })); } if self.dictate.asks.is_some() || self.dialog.is_some() { return self.web.say(page, "answer", json!({ "n": v["n"], "ok": false })); }
        self.dictate.asks = Some(json!({ "page": page, "n": v["n"], "key": key })); self.dialog = Some(Dialog { ready: true, label: format!("{who} wants to use your {what}."), ok: "Allow", act: Act::Allowed, ..Default::default() }); self.all = true;
    }
    pub fn allowed(&mut self, yes: bool) {
        let Some(a) = self.dictate.asks.take() else { return }; if let Some(p) = a["page"].as_str() { if yes { self.dictate.may.insert(st(&a, "key").into()); } let v = json!({ "n": a["n"], "ok": yes }); return self.web.say(p, "answer", v); }
        if yes { self.voice(true); } else { self.mic_quit(false); self.mic_failed(false, ""); }
    }
    pub fn mic_tick(&mut self, at: Instant) -> Option<Instant> {
        if self.dictate.asks.is_some() && self.dialog.is_none() { self.allowed(false); } if self.dictate.rest.is_some_and(|t| t <= at) { self.dictate.rest = None; self.dictate.ear = None; }
        let Some(r) = &self.dictate.run else { return self.dictate.rest }; let (id, state) = (r.chat.clone(), r.at); let page = id.strip_prefix("ask:").map(str::to_owned); if page.as_ref().map_or(!self.is_chat(&id) || self.cli.contains_key(&id), |k| !self.asks_open(k)) { self.mic_stop(false); return None; }
        if r.until.is_some_and(|t| t <= at) { self.dictate.ear = None; self.mic_over(); return None; }
        let still = !self.animates(); let r = self.dictate.run.as_mut().unwrap(); if state == At::Live { r.shown += (r.level - r.shown) * 0.25; r.past.push(r.shown); if r.past.len() > 400 { r.past.drain(..200); } if still { r.past.clear(); } }
        if let Some(k) = &page { self.ask_news(k); }
        let seen = page.is_some() || self.chats.get_mut(&id).filter(|c| c.visible).map(|c| c.news = true).is_some(); Some(at + Duration::from_millis(if state == At::Live { 16 } else if seen { 50 } else { 250 }))
    }
    pub fn mic_wave(&self, cv: &mut Canvas, r: Rect) {
        let Some(run) = &self.dictate.run else { return }; let k = self.scale; let z = |v: f32| (v * k).round() as i32; let n = (((r.w - z(12.0)) as f32 / (5.0 * k)) as usize).max(8); let c = mix(self.theme.surface, self.theme.fg, 0.58); let skip = run.past.len().saturating_sub(n);
        for i in 0..n { let v = if run.past.is_empty() { run.shown * (0.7 + 0.3 * (i as f32 / 2.3).sin()) } else { run.past.get(skip + i).copied().unwrap_or(0.0) }; let h = z((3.0 + v * 29.0).clamp(3.0, 32.0)); cv.round(Rect::new(r.x + z(6.0) + (i as f32 * 5.0 * k).round() as i32, r.y + (r.h - h) / 2, z(3.0).max(1), h), 1.5 * k, c, 1.0, 2.0); }
    }
    /// Style 4 (Pro Audio Oscilloscope): fine, borderless edge-faded scrolling waveform for the composer toolbar.
    pub fn mic_wave_compact(&self, cv: &mut Canvas, r: Rect) {
        let Some(run) = &self.dictate.run else { return }; let k = self.scale; let z = |v: f32| (v * k).round() as i32;
        let pitch = 3.0 * k; let bw = (1.6 * k).round().max(1.0) as i32; let n = (r.w as f32 / pitch).floor() as usize; if n < 2 { return; }
        let max_h = (r.h - z(6.0)).max(z(8.0)) as f32 / k; let x0 = r.x + (r.w - ((n as f32 - 1.0) * pitch).round() as i32 - bw) / 2;
        for i in 0..n {
            let v = if run.past.is_empty() { run.shown * (0.4 + 0.6 * ((i as f32 / (n - 1) as f32) * std::f32::consts::PI).sin()) } else {
                let back = n - 1 - i; run.past.len().checked_sub(1 + back).and_then(|idx| run.past.get(idx).copied()).unwrap_or(0.0)
            }.clamp(0.0, 1.0);
            let fade = (i.min(n - 1 - i) as f32 / 5.0).min(1.0);
            let h = z((2.0 + v * (max_h - 2.0)).clamp(2.0, max_h));
            let alpha = (0.28 + 0.72 * v) * fade;
            cv.round(Rect::new(x0 + (i as f32 * pitch).round() as i32, r.y + (r.h - h) / 2, bw, h), bw as f32 / 2.0, self.theme.fg, alpha, 2.0);
        }
    }

    // ── The models ──
    pub fn mic_menu(&mut self, id: &str, at: (i32, i32)) {
        self.dictate.own = OnceCell::new(); let (have, now, auto) = (here(), self.mic_model(Some(id)), self.mic_auto()); let act = |s: String| Act::Chat(id.into(), s);
        let pool_n = self.mic_pool(&have).len();
        let lid_meta = if !tv_core::stt::tinylid_here() { "4 MB".into() } else { format!("{pool_n} active") };
        let mut l: Vec<Item> = vec![Item { picked: auto, keys: lid_meta, ..Item::new(icon("sparkle"), "Auto-detect", act(format!("micuse:{}", tv_core::stt::TINYLID))) }];
        let mut sep = true;
        for n in self.mic_choices(Some(id)).into_iter().filter(|n| *n == VOICE || have.contains(n)) {
            l.push(Item { sep: std::mem::take(&mut sep), picked: !auto && n == now, danger: n == VOICE, keys: if n == VOICE { "Risk".into() } else { self.dictate.one(&n).map(|m| crate::tasks::memory(m.size)).unwrap_or_default() }, ..Item::new(icon("microphone"), self.mic_name(&n), act(format!("micuse:{n}"))) });
        }
        if l.len() == 1 { l.push(Item { sep: true, off: true, ..Item::new(icon("microphone"), "No models downloaded", act("micuse:".into())) }); }
        l.push(Item { sep: true, ..Item::new(icon("sliders-horizontal"), "Manage models…", act("micget:".into())) });
        self.open_items(Menu { right: true, up: true, ..Menu::new(at, l) });
    }
    pub fn mic_use(&mut self, id: &str, n: &str) {
        if n == tv_core::stt::TINYLID {
            if self.dictate.run.is_some() && !self.mic_auto() { self.mic_stop(false); }
            self.mic_set_auto(true);
            if !tv_core::stt::tinylid_here() {
                if self.dictate.down.is_none() { self.mic_fetch(tv_core::stt::TINYLID); }
                self.mic_models(None);
            }
            return;
        }
        if self.dictate.run.is_some() && (self.mic_auto() || n != self.mic_model(Some(id))) { self.mic_stop(false); }
        self.mic_choose(n);
    }
    /// `start`: the chat that wants to be dictated to as soon as there is one.
    pub fn mic_models(&mut self, start: Option<&str>) { self.dictate.own = OnceCell::new(); self.dictate.notice.clear(); let chat = start.map(str::to_owned).or(self.chat_active()); self.open_sheet(Box::new(Models { chat, start: start.is_some(), have: here(), query: Default::default(), top: 0, tall: 0, room: 0, add: None })); }
    /// A download begins, if none is under way.
    fn mic_down(&mut self, n: &str, label: String) -> bool { if self.dictate.down.is_some() { return false; } STOP.store(false, std::sync::atomic::Ordering::SeqCst); self.dictate.notice.clear(); self.dictate.down = Some(Down { name: n.into(), label, stop: false, got: 0.0, total: 0.0, speed: 0.0, last: None, since: Instant::now() }); self.all = true; true }
    /// One from Hugging Face, in the size `i` of it.
    fn mic_fetch_own(&mut self, f: hub::Found, i: usize) {
        let n = f.id(i); let c = &f.choices[i]; let l = if f.kind == Sort::Vosk { c.label.clone() } else { f.repo.rsplit('/').next().unwrap_or("").to_owned() }; if !self.mic_down(&n, l) { return; }
        std::thread::spawn(move || { let mut e = hub::download(&f, i, &telling(n)).err(); if e.is_none() && f.kind == Sort::Vosk { e = tv_core::stt::engine().err(); } /* what reads it is fetched with the first one */ tell(Ev::Chat(String::new(), "mic", json!({ "is": "got", "error": e }))); });
    }
    /// The download under way ends, and leaves nothing.
    fn mic_halt(&mut self) { if let Some(d) = &mut self.dictate.down { d.stop = true; STOP.store(true, std::sync::atomic::Ordering::SeqCst); self.all = true; } }
    fn mic_fetch(&mut self, n: &str) {
        if !self.mic_down(n, label(n).into()) { return; }
        let n = n.to_owned(); std::thread::spawn(move || {
            let said = |v: Value| tell(Ev::Chat(String::new(), "mic", v));
            let e = if n == WHISPER { tv_core::stt::whisper(&telling(WHISPER.into())).err() }
                else if n == tv_core::stt::TINYLID { tv_core::stt::tinylid(&telling(n.clone())).err() }
                else if tv_core::stt::is_tinyasr(&n) { tv_core::stt::tinyasr(&n, &telling(n.clone())).err() }
                // What reads the model is fetched with the first one.
                else { match tv_core::stt::model(&json!(n))["error"].as_str() { Some(e) => Some(e.to_owned()), None => tv_core::stt::engine().err() } }; said(json!({ "is": "got", "error": e }));
        });
    }
    fn mic_progress(&mut self, v: &Value) { let Some(d) = self.dictate.down.as_mut().filter(|d| d.name == st(v, "name")) else { return }; let (got, now) = (v["received"].as_f64().unwrap_or(0.0), Instant::now()); if let Some((b, t)) = d.last { let s = (got - b) / (now - t).as_secs_f64().max(0.001); if s > 0.0 { d.speed = if d.speed > 0.0 { d.speed * 0.7 + s * 0.3 } else { s }; } } d.last = Some((got, now)); (d.got, d.total) = (got, v["total"].as_f64().unwrap_or(0.0)); self.all = true; }
    fn mic_fetched(&mut self, bad: Option<&str>) { let Some(d) = self.dictate.down.take() else { return }; self.dictate.own = OnceCell::new(); let ok = bad.is_none(); let stopped = d.stop && bad.is_some_and(|e| e.contains(STOPPED)); let seen = self.sheet(|s, a| { s.told(a, "speech", json!({ "ok": ok, "name": d.name })); !s.over() }); self.all = true;
        if let Some(e) = bad.filter(|_| !stopped) { let t = format!("Could not download the {} model.", d.label); let more = format!("{}.", e.trim_end_matches('.')); if seen { self.dictate.notice = format!("{t} {more}"); } else { self.toast(Toast::new(Kind::Bad, &t).more(&more)); } }
        else if ok && !seen { self.toast(Toast::new(Kind::Good, "Speech model downloaded").more(&format!("{} is in the microphone's menu now.", d.label))); }
    }
    /// Delete one from Hugging Face. What was chosen falls back to one of ours.
    fn mic_delete(&mut self, id: &str) {
        let Some((n, now)) = self.dictate.one(id).map(|_| (self.mic_name(id), self.set["threadSettings"]["dictation"] == id)) else { return }; if self.dictate.run.as_ref().is_some_and(|r| r.name == id) { self.mic_stop(false); }
        // The listener may still have its files open.
        self.dictate.ear = None; let r = hub::remove(id); self.dictate.own = OnceCell::new(); if now && self.dictate.one(id).is_none() { crate::settings::put(self, "thread.dictation", json!(self.mic_spare())); } match r { Ok(()) => self.say(&format!("Deleted {n}")), Err(e) => self.toast(Toast::new(Kind::Bad, &e)) }
    }
}
/// Says how a download goes, a few times a second.
fn telling(name: String) -> impl Fn(u64, u64) + Sync { let last = std::sync::Mutex::new(None::<Instant>); move |got, all| { let Ok(mut l) = last.try_lock() else { return }; if l.is_none_or(|t| t.elapsed().as_millis() > 200) { *l = Some(Instant::now()); tell(Ev::Chat(String::new(), "mic", json!({ "is": "progress", "name": name, "received": got, "total": all }))); } } }
const ADD: u32 = 2; const SEARCH: u32 = 3; const AUTO_BTN: u32 = 4; const GET_LID: u32 = 5; const ROW: u32 = 10; const DROP: u32 = 500;
fn lang_code(n: &str) -> &'static str {
    if n == WHISPER { return "99"; }
    match tv_core::stt::model_lang(n) {
        Some("en") => "EN", Some("ar") => "AR", Some("fr") => "FR", Some("es") => "ES",
        Some("de") => "DE", Some("pt") => "PT", Some("it") => "IT", Some("ru") => "RU",
        Some("uk") => "UK", Some("zh") => "ZH", Some("ja") => "JA", Some("ko") => "KO",
        Some("hi") => "HI", Some("tr") => "TR", Some("pl") => "PL", Some("nl") => "NL",
        Some("vi") => "VI", Some("id") => "ID", Some("fa") => "FA", Some("th") => "TH",
        _ => "HF",
    }
}
fn clean_label(a: &App, n: &str) -> String {
    if let Some(m) = a.dictate.one(n) { return if m.kind == Sort::Vosk { m.choice.clone() } else { m.repo.clone() }; }
    if n == WHISPER { return "Whisper (99 languages)".into(); }
    if let Some(p) = tv_core::stt::tinyasr_pack(n) {
        return p.label.trim_start_matches("TinyASR · ").trim_end_matches(" (Fast)").to_owned();
    }
    if let Some(m) = MODELS.iter().find(|m| m.0 == n) { return format!("{} · Vosk", m.1); }
    title(n).to_owned()
}
/// `add`: the page to add one from Hugging Face stands in its place.
struct Models { chat: Option<String>, start: bool, have: HashSet<String>, query: crate::app::Field, top: i32, tall: i32, room: i32, add: Option<Add> }
impl Models {
    fn take(&mut self, a: &mut App, n: &str) { a.mic_choose(n); if self.start { if let Some(c) = &self.chat { a.mic_start(c); } } }
    fn items(&self, a: &App) -> Vec<String> {
        let q = self.query.text.trim().to_lowercase();
        let mut installed = vec![];
        let mut avail = vec![];
        for n in a.mic_choices(self.chat.as_deref()) {
            if !q.is_empty() {
                let name = clean_label(a, &n).to_lowercase();
                let code = lang_code(&n).to_lowercase();
                if !name.contains(&q) && !code.contains(&q) && !n.to_lowercase().contains(&q) { continue; }
            }
            if n == VOICE || self.have.contains(&n) { installed.push(n); } else { avail.push(n); }
        }
        installed.extend(avail);
        installed
    }
    fn row(&self, a: &App, part: u32, from: u32) -> Option<String> { self.items(a).get(part.checked_sub(from)? as usize).cloned() }
    fn then(&mut self, a: &mut App, t: Next) -> bool { match t { Next::Stay => {} Next::Shut => return false, Next::Back => self.add = None, Next::Fetch(f, i) => { self.add = None; self.top = 0; a.mic_fetch_own(*f, i); } } true }
}
impl Sheet for Models {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        if let Some(d) = &mut self.add { return d.paint(a, cv, &self.have); }
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let one = p.one();
        let l = self.items(a); let now = a.mic_model(self.chat.as_deref()); let auto = a.mic_auto();
        let busy = a.dictate.down.as_ref().map(|d| d.name.clone());
        let lid_busy = busy.as_deref() == Some(tv_core::stt::TINYLID);
        let w = z(460.0).min(a.size.0 - z(32.0)); let notice = a.dictate.notice.clone(); let lines = if notice.is_empty() { vec![] } else { crate::view::wrap(cv, &notice, w - z(66.0), 13.0 * k) };
        let said = if lines.is_empty() { 0 } else { z(16.0) + lines.len() as i32 * z(18.2) };
        let bar_h = z(42.0); let lid_h = if lid_busy { z(36.0) } else { 0 };
        let row = z(36.0);
        let installed_n = l.iter().filter(|n| *n == VOICE || self.have.contains(*n)).count();
        let has_sep = installed_n > 0 && installed_n < l.len();
        let sep_h = if has_sep { z(12.0) } else { 0 };
        self.tall = (l.len() as i32 * row + sep_h).max(row);
        self.room = self.tall.min(z(410.0).min(a.size.1 * 55 / 100));
        self.top = self.top.clamp(0, (self.tall - self.room).max(0));
        let h = z(60.0) + bar_h + lid_h + said + self.room + z(46.0);
        let r = p.page(a, cv, 460.0, h as f32 / k, 16.0); let (x, w) = (r.x + z(21.0), r.w - z(42.0));
        // Header (clean, no TinyLID badge)
        cv.text(x, r.y + z(39.0), "Dictation models", SEMIBOLD, 15.0 * k, t.fg);
        p.button(a, cv, Rect::new(x + w - z(28.0), r.y + z(20.0), z(28.0), z(28.0)), icon("x"), 1, false);
        let mut y = r.y + z(56.0);
        // Style 3 Search + Auto ON/OFF button row
        let btn_w = z(84.0);
        let sr = Rect::new(x, y, w - btn_w - z(8.0), z(32.0));
        p.search(a, cv, sr, &self.query, "Search languages…", SEARCH);
        let ab = Rect::new(x + w - btn_w, y, btn_w, z(32.0));
        let a_hot = p.on(AUTO_BTN);
        if auto {
            cv.round(ab, 9.0 * k, mix(t.surface, t.accent, if a_hot { 0.18 } else { 0.11 }), 1.0, 4.0);
            cv.frame(ab, 9.0 * k, k, t.accent);
        } else {
            cv.round(ab, 9.0 * k, if a_hot { t.hover } else { mix(t.surface, t.fg, 0.04) }, 1.0, 4.0);
            cv.frame(ab, 9.0 * k, k, if a_hot { t.muted } else { t.border });
        }
        let al = if auto { "Auto ON" } else { "Auto OFF" };
        let aw = cv.width(al, MEDIUM, 12.5 * k);
        cv.text(ab.x + (ab.w - aw) / 2, ab.y + z(20.2), al, MEDIUM, 12.5 * k, if auto { t.accent } else if a_hot { t.fg } else { t.muted });
        a.hits.push((ab, crate::app::Hit::Sheet(AUTO_BTN)));
        y += bar_h;
        // Only shown briefly while the 4 MB auto-detect model downloads
        if lid_busy {
            let d = a.dictate.down.as_ref().unwrap();
            let pct = if d.total > 0.0 { format!(" · {:.0}%", (d.got / d.total * 100.0).min(100.0)) } else { String::new() };
            let br = Rect::new(x, y, w, z(28.0));
            cv.round(br, 8.0 * k, mix(t.surface, t.accent, 0.08), 1.0, 4.0);
            crate::shelf::spinner(cv, Rect::new(br.x + z(8.0), br.y + z(7.0), z(14.0), z(14.0)), t.accent, crate::shelf::turn());
            cv.fit(br.x + z(28.0), br.y + z(18.2), br.w - z(58.0), &format!("Setting up Auto-detect (4 MB){pct}"), REGULAR, 12.0 * k, t.fg);
            p.button(a, cv, Rect::new(br.x + br.w - z(26.0), br.y + z(1.0), z(26.0), z(26.0)), icon("x"), GET_LID, true);
            y += lid_h;
        }
        if !lines.is_empty() { y += z(4.0); cv.icon(x as f32 + 8.0 * k, y as f32 + 8.0 * k, icon("warning-circle"), 14.0 * k, t.error, false); for l in lines { cv.text(x + z(24.0), y + z(13.4), &l.into_iter().map(|p| p.0).collect::<String>(), REGULAR, 13.0 * k, t.muted); y += z(18.2); } y += z(12.0); }
        let list = Rect::new(r.x, y, r.w, self.room); let was = cv.clip; cv.clip = list.cut(&was);
        if l.is_empty() {
            cv.text(x + z(4.0), y + z(22.0), "No matching languages", REGULAR, 13.0 * k, t.dim);
        }
        for (i, n) in l.iter().enumerate() {
            let extra = if has_sep && i >= installed_n { sep_h } else { 0 };
            if has_sep && i == installed_n {
                let sy = y + i as i32 * row + z(5.0) - self.top;
                if sy >= list.y && sy <= list.y + list.h { cv.fill(Rect::new(x, sy, w, one), t.line); }
            }
            let ry = y + i as i32 * row + extra - self.top;
            if ry + row < list.y || ry > list.y + list.h { continue; }
            let voice = n == VOICE; let own = a.dictate.one(n).cloned();
            let (dl, cur, me) = (voice || self.have.contains(n), !auto && *n == now, busy.as_deref() == Some(n));
            let in_pool = auto && dl && !voice && a.mic_in_pool(n);
            let part = ROW + i as u32;
            let rr = Rect::new(x - z(6.0), ry + z(1.0), w + z(12.0), row - z(2.0));
            let r_clip = rr.cut(&list);
            let hot = p.on(part);
            if hot && r_clip.h > z(6.0) { cv.round(rr, 9.0 * k, t.hover, 1.0, 4.0); }
            // Language code badge (EN / AR / FR / ...)
            let code = lang_code(n);
            let badge = Rect::new(x + z(2.0), ry + (row - z(20.0)) / 2, z(28.0), z(20.0));
            cv.round(badge, 5.0 * k, mix(t.surface, t.fg, 0.05), 1.0, 4.0);
            cv.frame(badge, 5.0 * k, k, t.line);
            let cw = cv.width(code, MEDIUM, 10.5 * k);
            cv.text(badge.x + (badge.w - cw) / 2, badge.y + z(13.8), code, MEDIUM, 10.5 * k, t.muted);
            // Right control slot
            let ctrl_w = if auto && dl && !voice { z(32.0) } else { z(28.0) };
            let ctrl = Rect::new(x + w - ctrl_w, ry + (row - z(28.0)) / 2, ctrl_w, z(28.0));
            let c_clip = ctrl.cut(&list);
            let meta = if me {
                let d = a.dictate.down.as_ref().unwrap();
                if d.stop { "Stopping…".to_owned() } else if d.total > 0.0 { format!("{:.0}%", (d.got / d.total * 100.0).min(100.0)) } else { "Downloading…".to_owned() }
            } else if let Some(m) = &own { crate::tasks::memory(m.size) }
            else { tv_core::stt::tinyasr_pack(n).map(|p| format!("{} MB", p.mb)).unwrap_or_else(|| MODELS.iter().find(|m| m.0 == n).map_or(String::new(), |m| format!("{} MB", m.2))) };
            let mw = (meta.chars().count() as f32 * 6.6 * k).ceil() as i32;
            let mx = ctrl.x - z(10.0) - mw - if own.is_some() { z(28.0) } else { 0 };
            if !meta.is_empty() { mono(cv, mx, ry + z(21.8), mw + one, &meta, 11.0 * k, if me { t.fg } else { t.muted }); }
            let name = if me && hub::is_own(n) { a.dictate.down.as_ref().unwrap().label.clone() } else { clean_label(a, n) };
            let tx = badge.x + badge.w + z(10.0);
            let left = (mx - tx - z(10.0) - if me { z(20.0) } else { 0 }).max(z(40.0));
            cv.fit(tx, ry + z(22.2), left, &name, if dl { MEDIUM } else { REGULAR }, 13.0 * k, if voice { t.error } else if dl { t.fg } else { t.muted });
            if me { crate::shelf::spinner(cv, Rect::new(mx - z(20.0), ry + z(11.0), z(14.0), z(14.0)), t.muted, crate::shelf::turn()); }
            if own.is_some() && c_clip.h > z(8.0) { p.button(a, cv, Rect::new(ctrl.x - z(28.0), ctrl.y, z(26.0), z(26.0)), icon("trash"), DROP + i as u32, true); }
            if me {
                if c_clip.h > z(8.0) { p.button(a, cv, ctrl, icon("x"), part, true); }
            } else if auto && dl && !voice {
                // Style 3 tactile ON/OFF toggle switch
                let sw = Rect::new(ctrl.x + ctrl.w - z(30.0), ry + (row - z(17.0)) / 2, z(30.0), z(17.0));
                let track = if in_pool { t.accent } else { mix(t.surface, t.fg, 0.18) };
                cv.round(sw, 8.5 * k, track, 1.0, 4.0);
                let knob = z(13.0);
                let kx = if in_pool { sw.x + sw.w - knob - z(2.0) } else { sw.x + z(2.0) };
                cv.round(Rect::new(kx, sw.y + z(2.0), knob, knob), knob as f32 / 2.0, t.bg, 1.0, 4.0);
                if r_clip.h > z(6.0) { a.hits.push((r_clip, crate::app::Hit::Sheet(part))); }
            } else if cur && dl {
                cv.icon(ctrl.x as f32 + ctrl.w as f32 / 2.0, ry as f32 + row as f32 / 2.0, icon("check-circle"), 16.0 * k, crate::flow::success(&t), false);
            } else if !dl && busy.is_some() {
                cv.icon(ctrl.x as f32 + ctrl.w as f32 / 2.0, ry as f32 + row as f32 / 2.0, icon("download-simple"), 15.0 * k, mix(t.bg, t.muted, 0.45), false);
            } else {
                if !dl { cv.icon(ctrl.x as f32 + ctrl.w as f32 / 2.0, ry as f32 + row as f32 / 2.0, icon("download-simple"), 15.0 * k, if hot { t.fg } else { t.muted }, false); }
                else if hot { cv.icon(ctrl.x as f32 + ctrl.w as f32 / 2.0, ry as f32 + row as f32 / 2.0, icon("check"), 15.0 * k, t.fg, false); }
                if r_clip.h > z(6.0) { a.hits.push((r_clip, crate::app::Hit::Sheet(part))); }
            }
        }
        cv.clip = was; cv.reel(list, self.top, 0, 0); p.bar(cv, list, self.top, self.tall - self.room);
        let f = Rect::new(r.x, r.y + r.h - z(45.0), r.w, z(45.0)); cv.clip = f.cut(&was); cv.round(r, 19.0 * k, t.surface, 1.0, 4.0); cv.fill(Rect { h: one, ..f }, t.line);
        let foot = if auto { format!("{} active in Auto", a.mic_pool(&self.have).len()) } else { format!("{} downloaded", self.have.len()) };
        cv.text(f.x + z(21.0), f.y + z(26.6), &foot, REGULAR, 12.0 * k, t.dim);
        p.word(a, cv, f.x + f.w - z(13.0), f.y + z(10.5), "Add from Hugging Face…", ADD);
        cv.clip = was; p.edge(cv, r);
    }
    fn click(&mut self, a: &mut App, part: u32, n: u8) -> bool {
        if let Some(d) = &mut self.add { let t = d.click(a, part, n); return self.then(a, t); } if part == 1 { return false; } if part == ADD { self.add = Some(Add::default()); return true; }
        if part == SEARCH { self.query.off.set(false); return true; }
        if part == AUTO_BTN {
            let next = !a.mic_auto();
            if a.dictate.run.is_some() { a.mic_stop(false); }
            a.mic_set_auto(next);
            if next && !tv_core::stt::tinylid_here() && a.dictate.down.is_none() { a.mic_fetch(tv_core::stt::TINYLID); }
            return true;
        }
        if part == GET_LID {
            if a.dictate.down.as_ref().is_some_and(|d| d.name == tv_core::stt::TINYLID) { a.mic_halt(); }
            return true;
        }
        if let Some(n) = self.row(a, part, DROP) { if let Some(m) = a.dictate.one(&n) { let (l, size) = (a.mic_name(&n), crate::tasks::memory(m.size)); a.warn("Delete this speech model?", format!("\u{1}{l}\u{2} takes {size} on this computer. To use it again it has to be downloaded again."), "Delete", Act::Sheet(format!("drop:{n}"))); } return true; }
        let Some(n) = self.row(a, part, ROW) else { return true }; if a.dictate.down.as_ref().is_some_and(|d| d.name == n) { a.mic_halt(); return true; }
        if a.mic_auto() && self.have.contains(&n) && n != VOICE { a.mic_toggle_pool(&n, &self.have); return true; }
        if n == VOICE || self.have.contains(&n) { self.take(a, &n); return false; } if !hub::is_own(&n) { a.mic_fetch(&n); } true
    }
    fn did(&mut self, a: &mut App, what: &str) -> bool { if let Some(n) = what.strip_prefix("drop:") { a.mic_delete(n); self.have = here(); } true }
    fn key(&mut self, a: &mut App, e: &KeyEvent, m: ModifiersState) -> bool {
        if let Some(d) = &mut self.add { let t = d.key(a, e, m, &self.have); return self.then(a, t); }
        match &e.logical_key {
            Key::Named(NamedKey::Escape) => if !self.query.text.is_empty() { self.query = Default::default(); self.top = 0; } else { return false; }
            Key::Named(NamedKey::ArrowDown) => self.wheel(a, -36),
            Key::Named(NamedKey::ArrowUp) => self.wheel(a, 36),
            _ => { let was = self.query.text.len(); self.query.key(e, m); if self.query.text.len() != was { self.top = 0; } }
        }
        true
    }
    fn text(&mut self, _a: &mut App, t: &str) { if let Some(d) = &mut self.add { d.typed(t); } else { self.query.put(t); self.top = 0; } }
    fn typing(&mut self) -> Option<&mut crate::app::Field> { if let Some(d) = &mut self.add { Some(d.field()) } else { Some(&mut self.query) } }
    fn cursor(&self, _a: &App, part: u32) -> u8 { if self.add.is_some() { Add::cursor(part) } else if part == SEARCH { 1 } else if part == 0 { 2 } else { 0 } }
    fn wheel(&mut self, _a: &mut App, by: i32) { if let Some(d) = &mut self.add { return d.wheel(by); } self.top = (self.top - by).clamp(0, (self.tall - self.room).max(0)); }
    fn told(&mut self, a: &mut App, what: &str, v: Value) {
        if what == "hub" { if let Some(d) = &mut self.add { d.told(); } return; } if what != "speech" { return; }
        self.have = here();
        if v["ok"] == true {
            let n = st(&v, "name").to_owned();
            if n == tv_core::stt::TINYLID {
                if self.start && !a.mic_pool(&self.have).is_empty() { if let Some(c) = &self.chat { a.mic_start(c); } self.start = false; self.room = -1; }
                return;
            }
            self.have.insert(n.clone());
            if self.start && self.add.is_none() && !a.mic_auto() { self.take(a, &n); self.start = false; self.room = -1; }
        }
    }
    fn over(&self) -> bool { self.room < 0 }
    fn tick(&mut self, a: &mut App, now: Instant) -> Option<Instant> { (a.dictate.down.is_some() || self.add.as_ref().is_some_and(Add::spins)).then(|| { a.all = true; now + Duration::from_millis(100) }) }
    fn tip(&self, a: &App, part: u32) -> Option<String> {
        if self.add.is_some() { return Add::tip(part); } if part == 1 { return Some("Close (Esc)".into()); }
        if part == AUTO_BTN { return Some(if a.mic_auto() { "Turn off automatic language detection".into() } else { "Automatically detect spoken language".into() }); }
        if part == GET_LID { return Some("Stop download".into()); }
        if self.row(a, part, DROP).is_some() { return Some("Delete".into()); } let n = self.row(a, part, ROW)?; if a.dictate.down.as_ref().is_some_and(|d| d.name == n) { return Some("Stop the download".into()); }
        if a.mic_auto() && self.have.contains(&n) && n != VOICE { return Some(if a.mic_in_pool(&n) { format!("Exclude {} from Auto-detect", clean_label(a, &n)) } else { format!("Include {} in Auto-detect", clean_label(a, &n)) }); }
        if let Some(m) = a.dictate.one(&n) { return Some(format!("Use {} · {} · version {}", a.mic_name(&n), m.about, m.rev.get(..7).unwrap_or(""))); } Some(format!("{} {}", if n == VOICE || self.have.contains(&n) { "Use" } else { "Download" }, clean_label(a, &n)))
    }
}
fn streams_kind(n: &str, whisper: bool) -> bool { !whisper && n != VOICE }

#[derive(Default, Clone, Debug)]
struct LiveSync {
    before: String,
    after: String,
    last_all: String,
    last_sel: std::ops::Range<usize>,
    /// Exact `(done, part)` values last rendered into `last_all`.
    rendered_done: String,
    rendered_part: String,
    /// Committed prefix of `done` already baked into `before` by a user edit.
    skip_done: String,
    /// Volatile `part` words already baked into `before` at the moment of a user edit.
    skip_part: String,
}

impl LiveSync {
    fn start(text: &str, sel: std::ops::Range<usize>) -> Self {
        let start = clamp_char(text, sel.start);
        let end = clamp_char(text, sel.end).max(start);
        Self { before: text[..start].to_owned(), after: text[end..].to_owned(), last_all: text.to_owned(), last_sel: start..end, ..Default::default() }
    }
    /// Applies a `(done, part)` update against the composer's live `(cur_text, cur_sel)`.
    /// Returns `Some((new_text, new_cursor, reanchored))` when the composer should be updated.
    fn apply(&mut self, cur_text: &str, cur_sel: std::ops::Range<usize>, done: &str, part: &str) -> Option<(String, usize, bool)> {
        let mut reanchored = false;
        if cur_text != self.last_all || cur_sel != self.last_sel {
            let start = clamp_char(cur_text, cur_sel.start);
            let end = clamp_char(cur_text, cur_sel.end).max(start);
            self.before = cur_text[..start].to_owned();
            self.after = cur_text[end..].to_owned();
            self.skip_done = self.rendered_done.clone();
            self.skip_part = self.rendered_part.clone();
            self.last_all = cur_text.to_owned();
            self.last_sel = start..end;
            reanchored = true;
        }
        let (done_t, part_t) = (done.trim(), part.trim());
        let (fresh_done, fresh_part) = if self.skip_done.is_empty() && self.skip_part.is_empty() {
            (done_t, part_t)
        } else {
            let tail_done = after_done(done_t, &self.skip_done);
            if self.skip_part.is_empty() {
                (tail_done, part_t)
            } else if tail_done.is_empty() {
                ("", after_skip(part_t, &self.skip_part))
            } else if tail_done.split_whitespace().count() >= self.skip_part.split_whitespace().count() {
                let fresh = after_skip(tail_done, &self.skip_part);
                let consumed = done_t.len().saturating_sub(fresh.len());
                self.skip_done = done_t[..consumed].trim_end().to_owned();
                self.skip_part.clear();
                (fresh, part_t)
            } else {
                // Partial mid-sentence commit (e.g. CAP split) consumed only the front of `skip_part`.
                self.skip_done = done_t.to_owned();
                self.skip_part = after_skip(&self.skip_part, tail_done).to_owned();
                ("", after_skip(part_t, &self.skip_part))
            }
        };
        let mut t = [fresh_done, fresh_part].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
        if t.is_empty() && (!self.skip_done.is_empty() || !self.skip_part.is_empty()) { return None; }
        if t.is_empty() && self.rendered_done.is_empty() && self.rendered_part.is_empty() { return None; }
        let b = self.before.trim_end();
        if b.is_empty() || b.ends_with(['.', '!', '?']) || self.before[b.len()..].contains('\n') {
            let mut i = t.chars();
            if let Some(f) = i.next() { t = f.to_uppercase().chain(i).collect(); }
        }
        let gap = |on: bool| if on && !t.is_empty() { " " } else { "" };
        let head = format!("{}{}{t}", self.before, gap(!self.before.is_empty() && !self.before.ends_with(char::is_whitespace)));
        let all = format!("{head}{}{}", gap(!self.after.is_empty() && !self.after.starts_with(char::is_whitespace)), self.after);
        self.last_all = all.clone();
        self.last_sel = head.len()..head.len();
        self.rendered_done = done_t.to_owned();
        self.rendered_part = part_t.to_owned();
        Some((all, head.len(), reanchored))
    }
}

fn clamp_char(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while i > 0 && !s.is_char_boundary(i) { i -= 1; }
    i
}
fn norm_word(w: &str) -> String { w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase() }
fn word_spans(s: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, ch) in s.char_indices() {
        if ch.is_whitespace() {
            if let Some(a) = start.take() { out.push((a, i, norm_word(&s[a..i]))); }
        } else if start.is_none() { start = Some(i); }
    }
    if let Some(a) = start { out.push((a, s.len(), norm_word(&s[a..]))); }
    out
}
/// Returns the newly committed portion of `done` after `skip_done`.
fn after_done<'a>(done: &'a str, skip_done: &str) -> &'a str {
    let skip_done = skip_done.trim();
    if skip_done.is_empty() { return done; }
    if let Some(rest) = done.strip_prefix(skip_done) {
        if rest.is_empty() || rest.starts_with(char::is_whitespace) { return rest.trim_start(); }
    }
    after_skip(done, skip_done)
}
/// Returns only the new dictated words spoken after `skip` was already absorbed by a manual edit.
fn after_skip<'a>(raw: &'a str, skip: &str) -> &'a str {
    let skip = skip.trim();
    if skip.is_empty() { return raw; }
    if let Some(rest) = raw.strip_prefix(skip) {
        if rest.is_empty() || rest.starts_with(char::is_whitespace) { return rest.trim_start(); }
    }
    let sw: Vec<String> = skip.split_whitespace().map(norm_word).collect();
    if sw.is_empty() { return raw; }
    let rw = word_spans(raw);
    if rw.len() <= sw.len() { return ""; }
    raw[rw[sw.len() - 1].1..].trim_start()
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn models() { assert_eq!(label("vosk-model-small-fr-0.22"), "French"); assert_eq!(label("tinyasr-en"), "TinyASR · English (Fast)"); assert!(MODELS.iter().skip(1).all(|m| tv_core::stt::file(m.0).is_some())); assert!(tv_core::stt::TINYASR_PACKS.iter().all(|p| tv_core::stt::tinyasr_files(p.id).is_some())); }
    #[test] fn streaming_models() {
        assert!(streams_kind("tinyasr-en", false));
        assert!(streams_kind("tinyasr-ar", false));
        assert!(streams_kind(FIRST, false));
        assert!(!streams_kind(WHISPER, true));
        assert!(!streams_kind("hf:org/whisper-small", true));
        assert!(!streams_kind(VOICE, false));
    }
    #[test] fn live_edit_skip() {
        assert_eq!(after_skip("hello world", ""), "hello world");
        assert_eq!(after_skip("hello world how are you", "hello world"), "how are you");
        assert_eq!(after_skip("Hello, world! How are you?", "hello world"), "How are you?");
        assert_eq!(after_skip("hello world", "hello world"), "");
        assert_eq!(after_skip("hello world now are you", "hello world how"), "are you");
        assert_eq!(after_skip("catalog is here", "cat"), "is here");
        assert_eq!(after_skip("hello", "hello world"), "");
        assert_eq!(after_skip("مرحبا بكم في البرنامج", "مرحبا بكم"), "في البرنامج");
    }
    #[test] fn long_dictation_never_drops_committed_text() {
        let mut s = LiveSync::start("", 0..0);
        let mut text = String::new();
        let mut sel = 0..0;
        let mut done = String::new();
        // Simulate 25 sentences with live streaming partials, revisions, and commits.
        for i in 1..=25 {
            let sentence = format!("Sentence number {i} has several spoken words.");
            let words: Vec<&str> = sentence.split_whitespace().collect();
            for k in 1..=words.len() {
                let part = words[..k].join(" ");
                if let Some((all, cur, _)) = s.apply(&text, sel.clone(), &done, &part) {
                    text = all;
                    sel = cur..cur;
                }
            }
            // Simulate a mid-sentence partial revision shrinking by 1 word before committing.
            let shrunk = words[..words.len() - 1].join(" ");
            if let Some((all, cur, _)) = s.apply(&text, sel.clone(), &done, &shrunk) {
                text = all;
                sel = cur..cur;
            }
            if !done.is_empty() { done.push(' '); }
            done.push_str(&sentence);
            if let Some((all, cur, _)) = s.apply(&text, sel.clone(), &done, "") {
                text = all;
                sel = cur..cur;
            }
            // Every single previously committed sentence must still be present intact.
            for j in 1..=i {
                assert!(text.contains(&format!("Sentence number {j} has several spoken words.")), "missing sentence {j} at step {i}: {text}");
            }
        }
        assert_eq!(text, done);
    }
    #[test] fn live_keyboard_edit_preserves_long_dictation_and_new_commits() {
        let mut s = LiveSync::start("", 0..0);
        let mut text = String::new();
        let mut sel = 0..0;
        // Sentence 1 committed, Sentence 2 in progress
        let (all, _, _) = s.apply(&text, sel, "Hello world.", "how are").unwrap();
        text = all;
        assert_eq!(text, "Hello world. how are");

        // User edits "Hello" -> "Hi" and puts cursor back at the end
        text = text.replacen("Hello", "Hi", 1);
        sel = text.len()..text.len();

        // Partial temporarily shrinks ("how") -> must NOT clobber user's text or lose skip_part
        assert!(s.apply(&text, sel.clone(), "Hello world.", "how").is_none());
        assert_eq!(text, "Hi world. how are");

        // Partial grows ("how are you") -> appends only "you"
        let (all, cur, _) = s.apply(&text, sel, "Hello world.", "how are you").unwrap();
        text = all; sel = cur..cur;
        assert_eq!(text, "Hi world. how are you");

        // Sentence 2 commits with capitalization + punctuation, Sentence 3 starts!
        let (all, cur, _) = s.apply(&text, sel, "Hello world. How are you doing?", "Next sentence").unwrap();
        text = all; sel = cur..cur;
        assert_eq!(text, "Hi world. how are you doing? Next sentence");

        // Sentence 3 commits, Sentence 4 starts — zero drift or word loss!
        let (all, _, _) = s.apply(&text, sel, "Hello world. How are you doing? Next sentence works.", "And more").unwrap();
        assert_eq!(all, "Hi world. how are you doing? Next sentence works. And more");
    }
    #[test] fn mid_sentence_partial_commit_after_edit_never_duplicates() {
        let mut s = LiveSync::start("", 0..0);
        let (mut text, _, _) = s.apply("", 0..0, "", "one two three four").unwrap();
        assert_eq!(text, "One two three four");
        // User edits "One" -> "First"
        text = text.replacen("One", "First", 1);
        let sel = text.len()..text.len();
        // Engine freezes only the first 2 words ("one two") into `done` while "three four five" stays in `part`
        let (all, cur, _) = s.apply(&text, sel, "one two", "three four five").unwrap();
        assert_eq!(all, "First two three four five");
        // Remaining sentence commits
        let (all, _, _) = s.apply(&all, cur..cur, "one two three four five six.", "").unwrap();
        assert_eq!(all, "First two three four five six.");
    }
    #[test] fn arabic_rtl_long_dictation_and_edit() {
        let mut s = LiveSync::start("", 0..0);
        let (mut text, _, _) = s.apply("", 0..0, "مرحبا بكم.", "هذا اختبار طويل").unwrap();
        assert_eq!(text, "مرحبا بكم. هذا اختبار طويل");
        // User appends a comma and space
        text.push(' ');
        let sel = text.len()..text.len();
        let (all, _, _) = s.apply(&text, sel, "مرحبا بكم. هذا اختبار طويل جدا.", "والنص التالي").unwrap();
        assert_eq!(all, "مرحبا بكم. هذا اختبار طويل جدا. والنص التالي");
    }
}
