//! A Chromium of this program's own (tv_core::engine): downloaded from a tab that has no browser to show its page, or from the settings.
use crate::app::App;
use crate::tasks::memory;
use crate::toasts::{Kind, Toast};
use crate::{tell, Ev};
use serde_json::json;
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};
use tv_core::engine;

/// What is under way. `all` 0: it is not known yet.
#[derive(Clone, Copy, Default, PartialEq)] pub struct Get { pub got: u64, pub all: u64 }
impl Get {
    pub fn words(&self) -> String { if self.all == 0 { "Looking for the newest version…".into() } else if self.got >= self.all { "Unpacking…".into() } else { format!("{} of {}", memory(self.got), memory(self.all)) } }
    pub fn part(&self) -> f32 { if self.all == 0 { 0.0 } else { (self.got as f64 / self.all as f64).min(1.0) as f32 } }
}
/// Whether one from there could run here: on some Linux systems only browsers that were installed get to lock their pages in.
pub fn can() -> bool { engine::platform().is_some() && crate::web::lets_cage() }
impl App {
    pub fn get_engine(&mut self) {
        if self.engine_get.is_some() || !can() { return; } self.engine_get = Some(Get::default()); self.all = true; engine::STOP.store(false, SeqCst);
        std::thread::spawn(|| {
            // Not a word for each piece: ten times a second is plenty.
            let last = std::sync::Mutex::new(Instant::now() - Duration::from_secs(1)); let say = |got: u64, all: u64| { let mut l = last.lock().unwrap(); if l.elapsed() < Duration::from_millis(100) && got < all { return; } *l = Instant::now(); tell(Ev::Engine(json!({ "got": got, "all": all }))); };
            let was = engine::version(); tell(Ev::Engine(match engine::download(&say) { Ok(p) => json!({ "exe": p.to_string_lossy(), "same": was.is_some() && was == engine::version() }), Err(e) => json!({ "error": e }) }));
        });
    }
    pub fn stop_engine(&mut self) { if self.engine_get.is_some() { engine::STOP.store(true, SeqCst); } }
    pub fn engine_told(&mut self, v: serde_json::Value) {
        self.all = true; if let Some(all) = v["all"].as_u64() { if let Some(g) = &mut self.engine_get { *g = Get { got: v["got"].as_u64().unwrap_or(0), all }; } return; } self.engine_get = None;
        if let Some(g) = v.get("gone") { self.toast(Toast::new(if g.is_null() { Kind::Good } else { Kind::Bad }, if g.is_null() { "Chromium was removed" } else { "Not all of Chromium could be removed" }).more(&g.as_str().unwrap_or(""))); return; }
        if let Some(e) = v["error"].as_str() { if e != tv_core::stt::STOPPED { self.toast(Toast::new(Kind::Bad, "Chromium could not be downloaded").more(&e)); } return; }
        let Some(p) = v["exe"].as_str() else { return }; crate::driver::forget(); let n = engine::version().unwrap_or_default(); if v["same"] == true { self.toast(Toast::new(Kind::Good, format!("Chromium {n} is the newest version"))); }
        else { self.toast(Toast::new(Kind::Good, format!("Chromium {n} is ready")).more(&"Web pages in tabs open in it from now on.")); }
        crate::settings::put(self, "browserEngine", json!(p));
    }
    /// Take it away again: at once it isn't one to choose any more. Pages go to the engine that is there without it.
    pub fn drop_engine(&mut self) {
        if self.engine_get.is_some() { return; } let own = self.web.exe().is_some_and(|e| engine::is_own(&e)); engine::retire(); crate::driver::forget(); if own { crate::settings::put(self, "browserEngine", json!("")); }
        // (Its programs need a moment to end.)
        std::thread::spawn(move || { let mut r = Ok(()); for _ in 0..20 { if own { std::thread::sleep(Duration::from_millis(150)); } r = engine::remove(); if r.is_ok() { break; } } crate::driver::forget(); tell(Ev::Engine(json!({ "gone": r.err() }))); });
    }
}
