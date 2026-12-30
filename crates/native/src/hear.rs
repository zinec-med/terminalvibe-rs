//! The other half of dictation (dictate.rs): this program once more, with no window, for as long as somebody dictates. It listens to the
//! microphone and writes down what is said, with Vosk's own library or with Whisper (whisper.rs). What it takes in memory is given back
//! with its end, and a speech engine that falls over takes nobody else with it.
//!
//! In: a line of JSON for each thing to do. Out: a line for each thing to know.
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// The word this program is started with for it.
pub const WORD: &str = "listen-to-the-microphone";
/// Every engine wants it like this: one channel, so many samples a second.
pub const RATE: u32 = 16000;
/// How many samples come at a time: 64 ms.
const PART: usize = 1024;

enum In { Do(Value), Sound(u64, Vec<i16>, bool), Over(u64, Option<String>) }
fn say(n: u64, mut v: Value) { v["n"] = json!(n); let mut o = std::io::stdout().lock(); let _ = writeln!(o, "{v}").and_then(|_| o.flush()); }

pub fn run() {
    let (tx, rx) = channel();
    let t = tx.clone(); std::thread::spawn(move || { for l in std::io::stdin().lock().lines().map_while(Result::ok) { if let Ok(v) = serde_json::from_str(&l) { let _ = t.send(In::Do(v)); } } tv_core::sys::leave(); /* an engine at work would fall over an orderly end */ });
    Hear { tx, rx, later: Default::default(), vosk: None, whisper: None, tiny: None, lid: None, run: None }.go();
}

#[derive(Clone)]
struct PoolEntry { id: String, kind: String, label: String, lang: Option<String> }
enum Kind { Vosk(vosk::Rec), /** `voiced`: how many of the pieces somebody speaks in. */ Whisper { parts: Vec<f32>, quiet: f32, voiced: u32 }, Tiny(tiny::Rec), Auto { pool: Vec<PoolEntry>, pcm: Vec<i16>, voiced: u32 }, Level }
/// How loud a quiet microphone would be if it were a good one, as browsers make it: by what is spoken, never by the noise between.
/// The engines get the sound as it is: that they understand better.
struct Gain { by: f32, floor: f32 }
impl Gain {
    fn new() -> Gain { Gain { by: 1.0, floor: 0.01 } }
    /// How loud it is now.
    fn on(&mut self, s: &[i16]) -> f32 {
        let r = loud(s); self.floor = if r < self.floor { r.max(0.0013) } else { self.floor * 1.002 }; if r > self.hush() { let want = (0.12 / r).clamp(1.0, 12.0); self.by += (want - self.by) * if want < self.by { 0.5 } else { 0.06 }; }
        r * self.by
    }
    /// Below this nobody speaks.
    fn hush(&self) -> f32 { self.floor * 3.0 }
    fn speaks(&self, s: &[i16]) -> bool { loud(s) > self.hush() }
}
struct Run { n: u64, kind: Kind, stop: Arc<AtomicBool>, done: String, told: (String, String) }
struct Hear { tx: Sender<In>, rx: Receiver<In>, later: std::collections::VecDeque<In>, vosk: Option<(String, vosk::Model)>, whisper: Option<(String, crate::whisper::Whisper)>, tiny: Option<(String, tiny::Model)>, lid: Option<tinyasr::lid::Model>, run: Option<Run> }
fn loud(s: &[i16]) -> f32 { (s.iter().map(|v| (*v as f32 / 32768.0).powi(2)).sum::<f32>() / s.len().max(1) as f32).sqrt() }
fn join(a: &mut String, b: &str) { let b = b.trim(); if b.is_empty() { return; } if !a.is_empty() { a.push(' '); } a.push_str(b); }
impl Run { fn tell(&mut self, part: &str) { if self.told.0 != self.done || self.told.1 != part { self.told = (self.done.clone(), part.into()); say(self.n, json!({ "is": "text", "done": self.done, "part": part })); } } }

/// Choose the best model from `pool` given TinyLID's `(lang, prob)` prediction.
/// Prefers TinyASR over Vosk for the same language; falls back to Whisper if confidence is low.
fn pick_pool<'a>(pool: &'a [PoolEntry], detected: Option<(&str, f32)>) -> &'a PoolEntry {
    if let Some((lang, prob)) = detected {
        if prob >= 0.30 || !pool.iter().any(|p| p.kind == "whisper") {
            if let Some(m) = pool.iter().find(|p| p.kind == "tinyasr" && p.lang.as_deref() == Some(lang)) { return m; }
            if let Some(m) = pool.iter().find(|p| p.lang.as_deref() == Some(lang)) { return m; }
        }
    }
    pool.iter().find(|p| p.kind == "whisper").unwrap_or(&pool[0])
}

impl Hear {
    fn go(mut self) {
        while let Some(i) = self.later.pop_front().or_else(|| self.rx.recv().ok()) {
            match i {
                In::Do(v) => match v["do"].as_str().unwrap_or("") {
                    "start" => { self.drop_run(); let n = v["n"].as_u64().unwrap_or(0); match self.start(n, &v) { Ok(()) => {} Err((denied, e)) => { self.drop_run(); say(n, json!({ "is": "failed", "denied": denied, "error": e })); } } }
                    "stop" if v["keep"] == true => if let Some(r) = &self.run { r.stop.store(true, SeqCst); }, "stop" => self.drop_run(), _ => {}
                },
                In::Sound(n, s, on) => if self.run.as_ref().is_some_and(|r| r.n == n) { self.sound(&s, on); },
                In::Over(n, bad) => if self.run.as_ref().is_some_and(|r| r.n == n) { self.over(bad); },
            }
        }
    }
    fn drop_run(&mut self) { if let Some(r) = self.run.take() { r.stop.store(true, SeqCst); } }
    fn load_lid(&mut self) -> Result<(), (bool, String)> {
        if self.lid.is_some() { return Ok(()); }
        if !tv_core::stt::tinylid_here() { return Err((false, "Auto-detect language model isn't downloaded.".into())); }
        let (lid_path, vad_path) = tv_core::stt::tinylid_files();
        let mut m = tinyasr::lid::Model::from_file(&lid_path).map_err(|e| (false, format!("Could not load language detector: {e}")))?;
        if let Ok(vad) = std::fs::read(&vad_path) { let _ = m.set_vad(&vad); }
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 4));
        m.set_threads(threads);
        self.lid = Some(m);
        Ok(())
    }
    fn open_engine(&mut self, n: u64, kind: &str, name: &str, label: &str) -> Result<Kind, (bool, String)> {
        match kind {
            "vosk" => {
                self.whisper = None; self.tiny = None; if self.vosk.as_ref().is_none_or(|m| m.0 != name) { self.vosk = None; self.vosk = Some((name.into(), vosk::Model::load(name).map_err(|e| (false, if e.is_empty() { format!("The {label} speech model failed to load.") } else { e }))?)); }
                Ok(Kind::Vosk(self.vosk.as_ref().unwrap().1.listen().ok_or((false, "The speech engine failed to start.".to_owned()))?))
            }
            "whisper" => { self.vosk = None; self.tiny = None; if self.whisper.as_ref().is_none_or(|m| m.0 != name) { self.whisper = None; self.whisper = Some((name.into(), crate::whisper::Whisper::load(name).map_err(|e| (false, e))?)); } self.whisper.as_mut().unwrap().1.fresh(); Ok(Kind::Whisper { parts: vec![], quiet: 0.0, voiced: 0 }) }
            "tinyasr" => {
                self.vosk = None; self.whisper = None;
                if self.tiny.as_ref().is_none_or(|m| m.0 != name) { self.tiny = None; self.tiny = Some((name.into(), tiny::Model::load(name).map_err(|e| (false, e))?)); }
                Ok(Kind::Tiny(self.tiny.as_ref().unwrap().1.listen(n).map_err(|e| (false, e))?))
            }
            _ => Ok(Kind::Level),
        }
    }
    /// Err: whether there is no microphone to be had, and why it failed.
    fn start(&mut self, n: u64, v: &Value) -> Result<(), (bool, String)> {
        let (name, label, k) = (v["name"].as_str().unwrap_or(""), v["label"].as_str().unwrap_or(""), v["kind"].as_str().unwrap_or("")); let mut mic = mic::Mic::open().map_err(|e| (true, e))?;
        let kind = if k == "auto" {
            let pool: Vec<PoolEntry> = v["pool"].as_array().into_iter().flatten().filter_map(|p| Some(PoolEntry {
                id: p["id"].as_str()?.into(), kind: p["kind"].as_str()?.into(), label: p["label"].as_str().unwrap_or("").into(), lang: p["lang"].as_str().filter(|s| !s.is_empty()).map(Into::into),
            })).collect();
            if pool.is_empty() { return Err((false, "No speech models are selected for Auto-detect.".into())); }
            if pool.len() == 1 {
                let p = &pool[0];
                say(n, json!({ "is": "lang", "lang": p.lang.as_deref().unwrap_or("auto"), "model": p.id, "label": p.label }));
                self.open_engine(n, &p.kind, &p.id, &p.label)?
            } else {
                self.load_lid()?;
                Kind::Auto { pool, pcm: vec![], voiced: 0 }
            }
        } else {
            self.open_engine(n, k, name, label)?
        };
        // Loading takes a while: it may not be wanted any more.
        let mut off = false; while let Ok(i) = self.rx.try_recv() { off |= matches!(&i, In::Do(v) if v["do"] == "stop"); self.later.push_back(i); } if off { return Ok(()); }
        let stop = Arc::new(AtomicBool::new(false)); self.run = Some(Run { n, kind, stop: stop.clone(), done: String::new(), told: Default::default() }); let tx = self.tx.clone();
        std::thread::spawn(move || { mic.begin(); let mut b = vec![0i16; PART]; let mut gain = Gain::new(); let mut bad = None;
            while !stop.load(SeqCst) { if let Err(e) = mic.read(&mut b) { bad = Some(e); break; } let now = gain.on(&b); say(n, json!({ "is": "level", "v": (now * 3.2).min(1.0) })); if tx.send(In::Sound(n, b.clone(), gain.speaks(&b))).is_err() { return; } }
            drop(mic); let _ = tx.send(In::Over(n, bad)); });
        say(n, json!({ "is": "live" })); Ok(())
    }
    fn resolve_auto(&mut self) {
        let (n, pool, pcm) = {
            let Some(r) = &mut self.run else { return };
            let Kind::Auto { pool, pcm, .. } = std::mem::replace(&mut r.kind, Kind::Level) else { return };
            (r.n, pool, pcm)
        };
        let mut cands: Vec<&str> = vec![];
        for p in &pool { if let Some(l) = p.lang.as_deref() { if !cands.contains(&l) { cands.push(l); } } }
        let detected = if let (Some(lid), false) = (&self.lid, cands.is_empty()) {
            let f32_buf: Vec<f32> = pcm.iter().map(|v| *v as f32 / 32768.0).collect();
            lid.detect(&f32_buf, &cands)
        } else { None };
        let chosen = pick_pool(&pool, detected.as_ref().map(|(l, p)| (l.as_str(), *p))).clone();
        let lang_code = detected.as_ref().map(|(l, _)| l.as_str()).or(chosen.lang.as_deref()).unwrap_or("auto");
        say(n, json!({ "is": "lang", "lang": lang_code, "model": chosen.id, "label": chosen.label }));
        match self.open_engine(n, &chosen.kind, &chosen.id, &chosen.label) {
            Ok(kind) => {
                if let Some(r) = &mut self.run { r.kind = kind; }
                for chunk in pcm.chunks(PART) { self.sound(chunk, true); }
            }
            Err((_, e)) => say(n, json!({ "is": "failed", "denied": false, "error": e })),
        }
    }
    /// `on`: somebody speaks in it.
    fn sound(&mut self, s: &[i16], on: bool) {
        let Some(r) = &mut self.run else { return };
        let mut ready = false;
        match &mut r.kind {
            Kind::Vosk(v) => if v.take(s) { let t = v.result(); join(&mut r.done, &t); r.tell(""); } else { let t = v.partial(); r.tell(&t); },
            // Whisper writes down what was said between two pauses.
            Kind::Whisper { parts, quiet, voiced } => { parts.extend(s.iter().map(|v| *v as f32 / 32768.0)); let ms = s.len() as f32 * 1000.0 / RATE as f32; *quiet = if on { 0.0 } else { *quiet + ms }; *voiced += on as u32;
                // Of the time before the first word only its last half second is kept: from silence it makes words up.
                if *voiced == 0 { let n = parts.len().saturating_sub(RATE as usize / 2); parts.drain(..n); return; } if *quiet >= 700.0 && parts.len() >= RATE as usize || parts.len() >= 15 * RATE as usize { self.part(); } }
            Kind::Tiny(t) => t.take(s),
            Kind::Auto { pcm, voiced, .. } => {
                pcm.extend_from_slice(s);
                *voiced += on as u32;
                if *voiced == 0 { let n = pcm.len().saturating_sub(RATE as usize / 2); pcm.drain(..n); return; }
                if *voiced >= 14 || (*voiced >= 3 && pcm.len() >= RATE as usize * 3) { ready = true; }
            }
            Kind::Level => {}
        }
        if ready { self.resolve_auto(); }
    }
    fn part(&mut self) {
        let (Some(r), Some(w)) = (&mut self.run, &mut self.whisper) else { return }; let Kind::Whisper { parts, quiet, voiced } = &mut r.kind else { return }; let all = std::mem::take(parts); *quiet = 0.0;
        // Shorter is a click.
        if std::mem::take(voiced) < 3 || all.len() < 6400 { return; } if let Ok(t) = w.1.write_down(&all) { join(&mut r.done, &t); r.tell(""); }
    }
    fn over(&mut self, bad: Option<String>) {
        if self.run.as_ref().is_some_and(|r| matches!(r.kind, Kind::Auto { voiced, .. } if voiced >= 2)) { self.resolve_auto(); }
        if self.run.as_ref().is_some_and(|r| matches!(r.kind, Kind::Whisper { .. })) { self.part(); } let Some(mut r) = self.run.take() else { return };
        if let Kind::Vosk(v) = &mut r.kind { let t = v.last(); join(&mut r.done, &t); r.tell(""); }
        if let Kind::Tiny(t) = &mut r.kind { t.finish(); }
        if let Some(e) = bad { say(r.n, json!({ "is": "failed", "denied": false, "error": e })); } say(r.n, json!({ "is": "end" }));
    }
}

/// TinyASR (TelegramMessenger/TinyASR): pure-Rust INT4 streaming + second-pass ASR with built-in Silero VAD.
mod tiny {
    use super::say;
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    use std::sync::mpsc::{channel, Sender};
    use std::sync::Arc;

    pub(super) fn append_words(out: &mut String, words: &[tinyasr::Word]) {
        for w in words {
            let t = w.text.trim();
            if t.is_empty() { continue; }
            if !out.is_empty() && !w.join && !out.ends_with(char::is_whitespace) { out.push(' '); }
            out.push_str(t);
        }
    }
    pub(super) fn apply(events: Vec<tinyasr::Event>, done: &mut String, part: &mut String) {
        let mut committed = false;
        for e in events {
            match e {
                tinyasr::Event::Commit(words) => { append_words(done, &words); part.clear(); committed = true; }
                tinyasr::Event::Replace(words) => {
                    let mut next = String::new();
                    append_words(&mut next, &words);
                    if !next.is_empty() { *done = next; }
                    part.clear();
                    committed = true;
                }
                tinyasr::Event::Partial { open, tail } => {
                    let mut next = String::new();
                    append_words(&mut next, &open);
                    append_words(&mut next, &tail);
                    // Never wipe a non-empty live partial to blank unless a Commit just moved its words into `done`.
                    if !next.is_empty() || committed { *part = next; }
                }
                tinyasr::Event::Eou { .. } => {}
            }
        }
    }
    pub(super) fn finish_events(events: Vec<tinyasr::Event>, done: &mut String, part: &mut String) {
        let prev_done_len = done.len();
        let prev_part = part.clone();
        apply(events, done, part);
        // If finish() produced no new committed text (e.g. short final fragment), keep the last live words instead of dropping them.
        if done.len() == prev_done_len && !prev_part.trim().is_empty() { super::join(done, &prev_part); }
        part.clear();
    }

    pub struct Model { models: Arc<tinyasr::Models>, lang: String }
    impl Model {
        pub fn load(id: &str) -> Result<Model, String> {
            let (asr, vad, lang) = tv_core::stt::tinyasr_files(id).ok_or("Unknown TinyASR speech model.")?;
            if !tv_core::stt::tinyasr_here(id) { return Err("That speech model isn't downloaded.".into()); }
            let mut models = tinyasr::Models::load_file(&asr, &vad).map_err(|e| format!("Could not load TinyASR model: {e}"))?;
            let threads = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 4));
            models.set_threads(threads);
            Ok(Model { models: Arc::new(models), lang: lang.into() })
        }
        pub fn listen(&self, n: u64) -> Result<Rec, String> {
            let (tx, rx) = channel::<Vec<f32>>();
            let (ready_tx, ready_rx) = channel::<Result<(), String>>();
            let abort = Arc::new(AtomicBool::new(false));
            let (models, lang, abort_w) = (self.models.clone(), self.lang.clone(), abort.clone());
            let join = std::thread::spawn(move || {
                // Use full beam search (beam=4) and full 30s EOU window; only enable low_cpu on single-core CPUs.
                let cpus = std::thread::available_parallelism().map_or(2, |n| n.get());
                let opts = tinyasr::Options { beam: tinyasr::DEFAULT_BEAM, low_cpu: cpus <= 1, ..Default::default() };
                let mut session = match tinyasr::Session::new(&models, &lang, opts) {
                    Ok(s) => { let _ = ready_tx.send(Ok(())); s }
                    Err(e) => { let _ = ready_tx.send(Err(e)); return; }
                };
                let (mut done, mut part, mut told) = (String::new(), String::new(), (String::new(), String::new()));
                while let Ok(mut buf) = rx.recv() {
                    if abort_w.load(SeqCst) { return; }
                    // Coalesce queued chunks (up to 1 s per push) so Auto replay or slow re-decodes don't spam stale partials.
                    while buf.len() < super::RATE as usize {
                        match rx.try_recv() {
                            Ok(more) => buf.extend_from_slice(&more),
                            Err(_) => break,
                        }
                    }
                    apply(session.push(&buf), &mut done, &mut part);
                    if told.0 != done || told.1 != part { told = (done.clone(), part.clone()); say(n, json!({ "is": "text", "done": done, "part": part })); }
                }
                if abort_w.load(SeqCst) { return; }
                finish_events(session.finish(), &mut done, &mut part);
                if told.0 != done || !told.1.is_empty() { say(n, json!({ "is": "text", "done": done, "part": "" })); }
            });
            ready_rx.recv().map_err(|_| "TinyASR failed to start.".to_owned())??;
            Ok(Rec { tx: Some(tx), abort, join: Some(join) })
        }
    }
    pub struct Rec { tx: Option<Sender<Vec<f32>>>, abort: Arc<AtomicBool>, join: Option<std::thread::JoinHandle<()>> }
    impl Rec {
        pub fn take(&mut self, s: &[i16]) {
            if let Some(tx) = &self.tx { let _ = tx.send(s.iter().map(|v| *v as f32 / 32768.0).collect()); }
        }
        pub fn finish(&mut self) {
            self.tx = None;
            if let Some(j) = self.join.take() { let _ = j.join(); }
        }
    }
    impl Drop for Rec {
        fn drop(&mut self) {
            self.abort.store(true, SeqCst);
            self.tx = None;
        }
    }
}

/// Vosk's library, by the handful of its functions this needs.
mod vosk {
    use libloading::Library;
    use std::ffi::{c_char, c_int, c_void, CStr, CString};
    use std::sync::Arc;
    type P = *mut c_void;
    struct Lib { model_free: unsafe extern "C" fn(P), model_new: unsafe extern "C" fn(*const c_char) -> P, rec_new: unsafe extern "C" fn(P, f32) -> P, rec_free: unsafe extern "C" fn(P), take: unsafe extern "C" fn(P, *const i16, c_int) -> c_int, result: unsafe extern "C" fn(P) -> *const c_char, partial: unsafe extern "C" fn(P) -> *const c_char, last: unsafe extern "C" fn(P) -> *const c_char, _lib: Library }
    fn lib() -> Result<Arc<Lib>, String> {
        static ONE: std::sync::OnceLock<Arc<Lib>> = std::sync::OnceLock::new(); if let Some(l) = ONE.get() { return Ok(l.clone()); }
        let at = tv_core::stt::engine()?; let bad = |e: libloading::Error| format!("The speech engine failed to load: {e}");
        // What it needs of its own lies beside it.
        #[cfg(windows)] let l: Library = unsafe { libloading::os::windows::Library::load_with_flags(&at, libloading::os::windows::LOAD_WITH_ALTERED_SEARCH_PATH) }.map_err(bad)?.into();
        #[cfg(not(windows))] let l = unsafe { Library::new(&at) }.map_err(bad)?;
        macro_rules! get { ($n:literal) => { *unsafe { l.get($n) }.map_err(bad)? } }
        let quiet: unsafe extern "C" fn(c_int) = get!(b"vosk_set_log_level\0"); unsafe { quiet(-1) };
        let it = Arc::new(Lib { model_free: get!(b"vosk_model_free\0"), model_new: get!(b"vosk_model_new\0"), rec_new: get!(b"vosk_recognizer_new\0"), rec_free: get!(b"vosk_recognizer_free\0"), take: get!(b"vosk_recognizer_accept_waveform_s\0"), result: get!(b"vosk_recognizer_result\0"), partial: get!(b"vosk_recognizer_partial_result\0"), last: get!(b"vosk_recognizer_final_result\0"), _lib: l });
        Ok(ONE.get_or_init(|| it).clone())
    }
    struct Raw(P, Arc<Lib>);
    impl Drop for Raw { fn drop(&mut self) { unsafe { (self.1.model_free)(self.0) } } }
    pub struct Model(Arc<Raw>);
    pub struct Rec(P, Arc<Raw>);
    impl Model {
        pub fn load(name: &str) -> Result<Model, String> {
            let l = lib()?; let (dir, name) = tv_core::stt::unpacked(name)?;
            // It opens files by names of one byte a letter: from inside their folder there is no "é" of a user's name in them.
            std::env::set_current_dir(&dir).map_err(|e| e.to_string())?; let n = CString::new(name).map_err(|_| String::new())?; let p = unsafe { (l.model_new)(n.as_ptr()) }; if p.is_null() { return Err(String::new()); } Ok(Model(Arc::new(Raw(p, l))))
        }
        pub fn listen(&self) -> Option<Rec> { let p = unsafe { (self.0.1.rec_new)(self.0.0, super::RATE as f32) }; (!p.is_null()).then(|| Rec(p, self.0.clone())) }
    }
    impl Rec {
        /// True: something was said to its end.
        pub fn take(&mut self, s: &[i16]) -> bool { unsafe { (self.1.1.take)(self.0, s.as_ptr(), s.len() as c_int) == 1 } }
        fn read(&mut self, p: *const c_char, key: &str) -> String { if p.is_null() { return String::new(); } serde_json::from_slice::<serde_json::Value>(unsafe { CStr::from_ptr(p) }.to_bytes()).ok().and_then(|v| v[key].as_str().map(str::to_owned)).unwrap_or_default() }
        pub fn result(&mut self) -> String { let p = unsafe { (self.1.1.result)(self.0) }; self.read(p, "text") }
        pub fn partial(&mut self) -> String { let p = unsafe { (self.1.1.partial)(self.0) }; self.read(p, "partial") }
        pub fn last(&mut self) -> String { let p = unsafe { (self.1.1.last)(self.0) }; self.read(p, "text") }
    }
    impl Drop for Rec { fn drop(&mut self) { unsafe { (self.1.1.rec_free)(self.0) } } }
}

/// macOS: an audio queue, whose thread fills what `read` waits for.
#[cfg(target_os = "macos")]
mod mic {
    use std::ffi::c_void;
    use std::sync::{mpsc, Arc, Mutex};
    type P = *mut c_void;
    #[repr(C)] struct Format { rate: f64, id: u32, flags: u32, packet: u32, frames: u32, frame: u32, channels: u32, bits: u32, zero: u32 }
    #[repr(C)] struct Buffer { room: u32, data: *mut i16, bytes: u32, user: P, most: u32, packets: P, n: u32 }
    type Full = unsafe extern "C" fn(P, P, *mut Buffer, *const c_void, u32, *const c_void);
    #[link(name = "AudioToolbox", kind = "framework")] unsafe extern "C" {
        fn AudioQueueNewInput(f: *const Format, full: Full, user: P, run: P, mode: P, flags: u32, q: *mut P) -> i32; fn AudioQueueAllocateBuffer(q: P, n: u32, b: *mut *mut Buffer) -> i32;
        fn AudioQueueEnqueueBuffer(q: P, b: *mut Buffer, n: u32, d: P) -> i32; fn AudioQueueStart(q: P, at: P) -> i32; fn AudioQueueDispose(q: P, now: u8) -> i32;
    }
    type Out = Mutex<mpsc::Sender<Vec<i16>>>;
    unsafe extern "C" fn full(user: P, q: P, b: *mut Buffer, _: *const c_void, _: u32, _: *const c_void) { unsafe {
        let v = std::slice::from_raw_parts((*b).data, (*b).bytes as usize / 2).to_vec(); if (&*(user as *const Out)).lock().is_ok_and(|o| o.send(v).is_ok()) { AudioQueueEnqueueBuffer(q, b, 0, std::ptr::null_mut()); }
    } }
    pub struct Mic { q: P, got: mpsc::Receiver<Vec<i16>>, rest: Vec<i16>, _out: Arc<Out> }
    unsafe impl Send for Mic {}
    impl Mic {
        pub fn open() -> Result<Mic, String> { unsafe {
            let none = std::ptr::null_mut(); let (tx, got) = mpsc::channel(); let out: Arc<Out> = Arc::new(Mutex::new(tx)); let mut q = none;
            // 'lpcm', whole numbers with a sign, packed.
            let f = Format { rate: super::RATE as f64, id: 0x6c70_636d, flags: 4 | 8, packet: 2, frames: 1, frame: 2, channels: 1, bits: 16, zero: 0 };
            let e = AudioQueueNewInput(&f, full, Arc::as_ptr(&out) as P, none, none, 0, &mut q); if e != 0 { return Err(format!("macOS gives no microphone (error {e}).")); }
            let m = Mic { q, got, rest: vec![], _out: out }; for _ in 0..4 { let mut b = std::ptr::null_mut(); if AudioQueueAllocateBuffer(q, super::PART as u32 * 2, &mut b) != 0 || AudioQueueEnqueueBuffer(q, b, 0, none) != 0 { return Err("No microphone was found.".into()); } }
            let e = AudioQueueStart(q, none); if e != 0 { return Err(format!("The microphone doesn't start (error {e}). Is it allowed in System Settings, Privacy & Security, Microphone?")); } Ok(m)
        } }
        /// What came before now doesn't count.
        pub fn begin(&mut self) { self.rest.clear(); while self.got.try_recv().is_ok() {} }
        pub fn read(&mut self, b: &mut [i16]) -> Result<(), String> { while self.rest.len() < b.len() { self.rest.extend(self.got.recv_timeout(std::time::Duration::from_secs(3)).map_err(|_| "The microphone went away.".to_owned())?); } let n = b.len(); for (o, i) in b.iter_mut().zip(self.rest.drain(..n)) { *o = i; } Ok(()) }
    }
    impl Drop for Mic { fn drop(&mut self) { unsafe { AudioQueueDispose(self.q, 1); } } }
}
/// Linux: the sound server's own simple way in, else ALSA. Neither is needed to start the app.
#[cfg(target_os = "linux")]
mod mic {
    use libloading::Library;
    use std::ffi::{c_char, c_int, c_long, c_uint, c_void};
    use std::ptr::null;
    type P = *mut c_void;
    #[repr(C)] struct Spec { format: c_int, rate: u32, channels: u8 }
    #[repr(C)] struct Room { max: u32, target: u32, pre: u32, least: u32, part: u32 }
    enum Way { Pulse { read: unsafe extern "C" fn(P, *mut c_void, usize, *mut c_int) -> c_int, flush: unsafe extern "C" fn(P, *mut c_int) -> c_int, free: unsafe extern "C" fn(P) }, Alsa { read: unsafe extern "C" fn(P, *mut c_void, usize) -> c_long, again: unsafe extern "C" fn(P, c_int, c_int) -> c_int, close: unsafe extern "C" fn(P) -> c_int } }
    pub struct Mic { p: P, way: Way, _lib: Library }
    unsafe impl Send for Mic {}
    impl Mic {
        pub fn open() -> Result<Mic, String> { Mic::pulse().or_else(Mic::alsa).ok_or_else(|| "No microphone was found.".into()) }
        fn pulse() -> Option<Mic> { unsafe {
            let l = Library::new("libpulse-simple.so.0").ok()?; let new: unsafe extern "C" fn(*const c_char, *const c_char, c_int, *const c_char, *const c_char, *const Spec, *const c_void, *const Room, *mut c_int) -> P = *l.get(b"pa_simple_new\0").ok()?;
            let mut e = 0; let p = new(null(), c"TerminalVibe".as_ptr(), 2, null(), c"Dictation".as_ptr(), &Spec { format: 3, rate: super::RATE, channels: 1 }, null(), &Room { max: u32::MAX, target: u32::MAX, pre: u32::MAX, least: u32::MAX, part: super::PART as u32 * 2 }, &mut e); if p.is_null() { return None; }
            let way = Way::Pulse { read: *l.get(b"pa_simple_read\0").ok()?, flush: *l.get(b"pa_simple_flush\0").ok()?, free: *l.get(b"pa_simple_free\0").ok()? }; Some(Mic { p, way, _lib: l })
        } }
        fn alsa() -> Option<Mic> { unsafe {
            let l = Library::new("libasound.so.2").ok()?; let open: unsafe extern "C" fn(*mut P, *const c_char, c_int, c_int) -> c_int = *l.get(b"snd_pcm_open\0").ok()?; let set: unsafe extern "C" fn(P, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int = *l.get(b"snd_pcm_set_params\0").ok()?;
            let way = Way::Alsa { read: *l.get(b"snd_pcm_readi\0").ok()?, again: *l.get(b"snd_pcm_recover\0").ok()?, close: *l.get(b"snd_pcm_close\0").ok()? }; let mut p = std::ptr::null_mut(); if open(&mut p, c"default".as_ptr(), 1, 0) < 0 { return None; } let m = Mic { p, way, _lib: l };
            if set(p, 2, 3, 1, super::RATE, 1, 200_000) < 0 { return None; } Some(m)
        } }
        /// What came before now doesn't count.
        pub fn begin(&mut self) { if let Way::Pulse { flush, .. } = &self.way { let mut e = 0; unsafe { flush(self.p, &mut e); } } }
        pub fn read(&mut self, b: &mut [i16]) -> Result<(), String> { let gone = || Err("The microphone went away.".to_owned()); match &self.way {
            Way::Pulse { read, .. } => { let mut e = 0; if unsafe { read(self.p, b.as_mut_ptr().cast(), b.len() * 2, &mut e) } < 0 { return gone(); } }
            Way::Alsa { read, again, .. } => { let mut at = 0; let mut bad = 0; while at < b.len() { let n = unsafe { read(self.p, b[at..].as_mut_ptr().cast(), b.len() - at) }; if n > 0 { at += n as usize; bad = 0; } else { bad += 1; if bad > 5 || n < 0 && unsafe { again(self.p, n as c_int, 1) } < 0 { return gone(); } } } }
        } Ok(()) }
    }
    impl Drop for Mic { fn drop(&mut self) { unsafe { match &self.way { Way::Pulse { free, .. } => free(self.p), Way::Alsa { close, .. } => { close(self.p); } } } } }
}

/// Windows: whichever microphone the system uses, already turned into one channel at our rate.
#[cfg(windows)]
mod mic {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Media::Audio::*;
    use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    const N: usize = 8; const SIZE: u32 = std::mem::size_of::<WAVEHDR>() as u32;
    /// The boxes stay where they are for as long as Windows writes in them.
    pub struct Mic { h: HWAVEIN, bell: HANDLE, at: usize, heads: Box<[WAVEHDR; N]>, _room: Box<[[i16; super::PART]; N]> }
    unsafe impl Send for Mic {}
    impl Mic {
        pub fn open() -> Result<Mic, String> { unsafe {
            let bell = CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()); let f = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 1, nSamplesPerSec: super::RATE, nAvgBytesPerSec: super::RATE * 2, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0 }; let mut h: HWAVEIN = std::mem::zeroed();
            let e = waveInOpen(&mut h, WAVE_MAPPER, &f, bell as usize, 0, CALLBACK_EVENT); if e != 0 { CloseHandle(bell); return Err(format!("Windows gives no microphone (error {e}).")); }
            let mut room = Box::new([[0i16; super::PART]; N]); let mut heads: Box<[WAVEHDR; N]> = Box::new(std::mem::zeroed()); for (d, r) in heads.iter_mut().zip(room.iter_mut()) { d.lpData = r.as_mut_ptr().cast(); d.dwBufferLength = super::PART as u32 * 2; waveInPrepareHeader(h, d, SIZE); waveInAddBuffer(h, d, SIZE); }
            Ok(Mic { h, bell, at: 0, heads, _room: room })
        } }
        pub fn begin(&mut self) { unsafe { waveInStart(self.h); } }
        pub fn read(&mut self, b: &mut [i16]) -> Result<(), String> { unsafe {
            let d: *mut WAVEHDR = &mut self.heads[self.at]; let mut n = 0; while std::ptr::read_volatile(std::ptr::addr_of!((*d).dwFlags)) & WHDR_DONE == 0 { WaitForSingleObject(self.bell, 100); n += 1; if n > 40 { return Err("The microphone went away.".into()); } }
            let got = ((*d).dwBytesRecorded as usize / 2).min(b.len()); b.fill(0); std::ptr::copy_nonoverlapping((*d).lpData as *const i16, b.as_mut_ptr(), got); (*d).dwBytesRecorded = 0; if waveInAddBuffer(self.h, d, SIZE) != 0 { return Err("The microphone went away.".into()); } self.at = (self.at + 1) % N; Ok(())
        } }
    }
    impl Drop for Mic { fn drop(&mut self) { unsafe { waveInReset(self.h); for d in self.heads.iter_mut() { waveInUnprepareHeader(self.h, d, SIZE); } waveInClose(self.h); CloseHandle(self.bell); } } }
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn gain() {
        let tone = |a: f32| (0..PART).map(|i| (a * 1.4142 * (i as f32 * 0.2).sin() * 32768.0) as i16).collect::<Vec<_>>(); let mut g = Gain::new(); let mut run = |a: f32, n: usize| { let mut l = 0.0; for _ in 0..n { l = g.on(&tone(a)); } (l, g.speaks(&tone(a))) };
        // A quiet voice gets as loud as one should be, the noise between stays noise, and a shout is let down at once.
        assert!(!run(0.001, 40).1); let (l, on) = run(0.02, 60); assert!(on && (0.1..0.13).contains(&l), "{l}"); let (l, on) = run(0.001, 40); assert!(!on && l < 0.015, "{l}"); let (l, _) = run(0.3, 6); assert!((0.28..0.36).contains(&l), "{l}");
    }
    #[test] fn tiny_words() {
        let w = |text: &str, join: bool| tinyasr::Word { text: text.into(), start: 0.0, end: 0.1, join };
        let mut s = String::new();
        tiny::append_words(&mut s, &[w("Hello,", false), w("world!", false)]);
        assert_eq!(s, "Hello, world!");
        let mut cjk = String::new();
        tiny::append_words(&mut cjk, &[w("你", true), w("好", true)]);
        assert_eq!(cjk, "你好");
    }
    #[test] fn auto_pool_routing() {
        let e = |id: &str, kind: &str, lang: Option<&str>| PoolEntry { id: id.into(), kind: kind.into(), label: id.into(), lang: lang.map(Into::into) };
        let pool = vec![
            e("vosk-model-small-en-us-0.15", "vosk", Some("en")),
            e("tinyasr-en", "tinyasr", Some("en")),
            e("vosk-model-small-fr-0.22", "vosk", Some("fr")),
            e("whisper-tiny-multilingual", "whisper", None),
        ];
        // Prefers TinyASR over Vosk for the same language
        assert_eq!(pick_pool(&pool, Some(("en", 0.92))).id, "tinyasr-en");
        // Routes to Vosk when Vosk is the installed model for that language
        assert_eq!(pick_pool(&pool, Some(("fr", 0.88))).id, "vosk-model-small-fr-0.22");
        // Falls back to Whisper on low confidence or unmatched language
        assert_eq!(pick_pool(&pool, Some(("ja", 0.95))).id, "whisper-tiny-multilingual");
        assert_eq!(pick_pool(&pool, Some(("en", 0.15))).id, "whisper-tiny-multilingual");
    }
    #[test] fn tiny_apply_and_finish_never_drop_text() {
        let w = |text: &str| tinyasr::Word { text: text.into(), start: 0.0, end: 0.1, join: false };
        let (mut done, mut part) = (String::new(), String::new());
        // 30 sentences of streaming Partial -> blank glitch -> Commit
        for i in 1..=30 {
            let s = format!("Sentence {i}.");
            tiny::apply(vec![tinyasr::Event::Partial { open: vec![w("Sentence")], tail: vec![w(&format!("{i}"))] }], &mut done, &mut part);
            assert_eq!(part, format!("Sentence {i}"));
            // A spurious empty Partial without Commit must NOT erase the live partial
            tiny::apply(vec![tinyasr::Event::Partial { open: vec![], tail: vec![] }], &mut done, &mut part);
            assert_eq!(part, format!("Sentence {i}"));
            // Commit moves sentence into done and clears part
            tiny::apply(vec![tinyasr::Event::Commit(vec![w("Sentence"), w(&format!("{i}."))]), tinyasr::Event::Partial { open: vec![], tail: vec![] }], &mut done, &mut part);
            assert!(part.is_empty());
            assert!(done.contains(&s), "missing {s} in {done}");
        }
        // Empty Replace must never wipe committed text
        let before = done.clone();
        tiny::apply(vec![tinyasr::Event::Replace(vec![])], &mut done, &mut part);
        assert_eq!(done, before);
        // Trailing partial words are preserved if finish() emits no Commit
        tiny::apply(vec![tinyasr::Event::Partial { open: vec![w("final")], tail: vec![w("words")] }], &mut done, &mut part);
        tiny::finish_events(vec![], &mut done, &mut part);
        assert!(done.ends_with("final words"), "finish dropped trailing part: {done}");
        assert!(part.is_empty());
        // If finish() DOES emit Commit, no duplication occurs
        let mut d2 = String::from("First.");
        let mut p2 = String::from("second words");
        tiny::finish_events(vec![tinyasr::Event::Commit(vec![w("Second"), w("words.")])], &mut d2, &mut p2);
        assert_eq!(d2, "First. Second words.");
        assert!(p2.is_empty());
    }
}
