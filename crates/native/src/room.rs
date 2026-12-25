//! When the computer's memory runs low, and what takes the most of it here.
use crate::app::{Act, App};
use crate::toasts::{Kind, Toast};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const EACH: Duration = Duration::from_secs(20);
const GB: u64 = 1 << 30;
#[derive(Default)]
pub struct Room { at: Option<Instant>, /** It was said, and there hasn't been enough since. */ said: bool }
/// Little is left: a tenth, but no more than 1.5 GB. Enough again: half as much more.
fn low(all: u64, free: u64, said: bool) -> bool { let line = (all / 10).min(GB * 3 / 2); all > 0 && free < if said { line * 3 / 2 } else { line } }
impl App {
    /// Only while something runs that could take it: nothing wakes an idle window.
    pub fn room_tick(&mut self, now: Instant) -> Option<Instant> {
        if self.running.is_empty() && self.web.pages.is_empty() && !self.chats.values().any(|c| c.live.is_some()) { self.room.at = None; return None; }
        if let Some(t) = self.room.at.filter(|t| *t > now) { return Some(t); } self.room.at = Some(now + EACH); let said = self.room.said;
        std::thread::spawn(move || {
            let (all, free) = tv_core::tasks::memory(); let is = low(all, free, said); if is == said { return; }
            let most = if is { crate::tasks::most() } else { Value::Null }; crate::tell(crate::Ev::Chat(String::new(), "room", json!({ "low": is, "free": free, "all": all, "most": most })));
        });
        self.room.at
    }
    pub fn room_came(&mut self, v: &Value) {
        let is = v["low"] == true; if is == self.room.said { return; } self.room.said = is; if !is { return self.untoast("room"); } if crate::settings::value(self, "warnMemory") == false { return; }
        let n = |k: &str| crate::tasks::memory(v[k].as_u64().unwrap_or(0)); let most = v["most"]["name"].as_str().map(|m| format!(" The most here: {m}, {}.", crate::tasks::memory(v["most"]["mem"].as_u64().unwrap_or(0)))).unwrap_or_default();
        self.toast(Toast::new(Kind::Warn, "Memory is running low").named("room").more(&format!("{} of {} are left.{most}", n("free"), n("all"))).with("Task manager", Act::Key("taskManager")).lasting(20_000));
    }
}
#[test] fn little_is_left() { let m = |n: u64| n << 20; for (all, free, said, is) in [(16384, 2000, false, false), (16384, 1500, false, true), (16384, 2000, true, true), (16384, 2400, true, false), (4096, 500, false, false), (4096, 400, false, true), (0, 0, false, false)] { assert_eq!(low(m(all), m(free), said), is, "{all} {free}"); } }
