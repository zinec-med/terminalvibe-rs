//! Threads that are put off until later, and threads marked as not read.
use crate::app::{Act, App};
use crate::chat::now;
use crate::icons::icon;
use crate::menu::Item;
use crate::toasts::{Kind, Toast};
use crate::web::{day_start, tm, MONTHS};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const HOUR: i64 = 3_600_000;
/// Until when a chat is put off; 0: it isn't. Anything new in it ends that.
pub fn until(chat: &Value, updated: i64, now: i64) -> i64 { let n = |k: &str| chat[k].as_i64().unwrap_or(0); let t = n("snoozedUntil"); if t > now && updated <= n("snoozedAt") { t } else { 0 } }
/// That time in words, short.
pub fn when(at: i64, now: i64) -> String { let t = tm(at); let time = format!("{}:{:02} {}", (t.tm_hour + 11) % 12 + 1, t.tm_min, if t.tm_hour < 12 { "AM" } else { "PM" }); if day_start(at) == day_start(now) { time } else { format!("{} {}", MONTHS[t.tm_mon as usize % 12], t.tm_mday) } }
/// Nine in the morning, some days from now.
fn morning(now: i64, days: i64) -> i64 { day_start(day_start(now) + (12 + 24 * days) * HOUR) + 9 * HOUR }
/// The times that are offered.
fn times(now: i64) -> Vec<(&'static str, i64)> {
    let mut l = vec![("In an hour", now + HOUR)]; let eve = day_start(now) + 18 * HOUR; if eve - now > HOUR { l.push(("This evening", eve)); } l.push(("Tomorrow morning", morning(now, 1)));
    let day = tm(now).tm_wday as i64; let on = (8 - day) % 7; if on != 1 { l.push(("Next Monday", morning(now, if on == 0 { 7 } else { on }))); } l
}
/// What a thread's menu has of this.
pub fn items(id: &str, unread: bool, off: bool, now: i64, reset: i64) -> Vec<Item> {
    let it = |ic: &str, l: &'static str, w: &str| Item::new(icon(ic), l, Act::Shelf(w.into(), id.into())); let mut l = vec![if unread { it("check-circle", "Mark as read", "read") } else { it("bell", "Mark as unread", "unread") }];
    if off { l.push(it("arrow-u-up-left", "Stop snoozing", "wake")); } else { let mut sub: Vec<Item> = times(now).into_iter().map(|(l, t)| Item { keys: when(t, now), ..it("clock", l, &format!("snooze:{t}")) }).collect(); if reset > now { sub.push(Item { keys: when(reset, now), ..it("gauge", "When the limit resets", &format!("snooze:{}", reset + 60_000)) }); } sub.push(Item { sep: true, ..it("timer", "Another time…", "snooze") }); l.push(Item { sub, ..it("clock", "Snooze", "") }); } l
}
impl App {
    /// When the limit that a thread's agent runs into first is reset. 0: not known.
    pub fn reset_of(&mut self, id: &str) -> i64 {
        let p = self.pick_of(id); let n = |w: &Value, k: &str| w[k].as_f64().unwrap_or(0.0); let l: Vec<Value> = self.plan_of(&p.harness, &p.model).into_iter().filter(|w| n(w, "resetsAt") > now() as f64).collect();
        // The ones that are used up count, the last of them; else the shortest.
        l.iter().filter(|w| n(w, "used") >= 100.0).map(|w| n(w, "resetsAt")).reduce(f64::max).or_else(|| l.iter().min_by(|a, b| n(a, "mins").total_cmp(&n(b, "mins"))).map(|w| n(w, "resetsAt"))).unwrap_or(0.0) as i64
    }
    /// Put a thread off, or with 0 take it back.
    pub fn snooze(&mut self, id: &str, until: i64) {
        self.thread_set(id, |c| if let Some(o) = c.as_object_mut() { if until > 0 { o.insert("snoozedUntil".into(), json!(until)); o.insert("snoozedAt".into(), json!(now())); o.remove("settledAt"); o.remove("keptAt"); } else { for k in ["snoozedUntil", "snoozedAt"] { o.remove(k); } } });
        if until > 0 { self.put_away("snoozed", id, "wake"); }
        self.shelf.wake = None; self.all = true;
    }
    pub fn set_unread(&mut self, id: &str, on: bool) {
        self.thread_set(id, |c| if let Some(o) = c.as_object_mut() { if on { o.insert("unread".into(), json!(true)); } else { for k in ["unread", "unseenCompletion", "unseenError"] { o.remove(k); } } }); self.shelf.held = (on && self.seen(id)).then(|| id.to_owned()); self.all = true;
    }
    /// What is looked at is read; whose time has come is back.
    pub fn snooze_tick(&mut self, at: Instant) -> Option<Instant> {
        if self.shelf.held.as_ref().is_some_and(|h| !self.seen(h)) { self.shelf.held = None; }
        let l: Vec<String> = self.panes.iter().filter_map(|p| p.tab.clone()).filter(|t| self.shelf.held.as_ref() != Some(t) && self.tab(t).is_some_and(|x| x.raw.get("chat").is_some_and(|c| c["unread"] == true)) && self.seen(t)).collect(); for t in l { self.set_unread(&t, false); }
        if let Some(t) = self.shelf.wake { if at < t { return Some(t); } } let t = now(); let mut next = i64::MAX;
        for (id, end, new) in self.put_off() { if end > t && !new { next = next.min(end); continue; } self.snooze(&id, 0); if !new { self.back(&id); } }
        let wait = if next == i64::MAX { 86_400_000 } else { (next - t).clamp(1, 60_000) }; let w = at + Duration::from_millis(wait as u64); self.shelf.wake = Some(w); Some(w)
    }
    fn back(&mut self, id: &str) {
        self.set_unread(id, true); let title = self.thread_title(id); if crate::settings::value(self, "notificationSound") != false { crate::notices::play(crate::notices::Sound::Done); }
        if self.focused && !self.hidden { self.toast(Toast::new(Kind::Info, format!("{title} is back")).with("Open", Act::Shelf("open".into(), id.into()))); } else { crate::notices::show(id.into(), title, "Snoozed until now".into()); }
    }
    /// Another time, as it was typed.
    pub fn snoozed_for(&mut self, id: &str, t: &str) { match crate::chatmore::later(t, now()) { Some(t) => self.snooze(id, t), None => self.say("Write a time like 2h, 45m or 17:30") } }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn put_off() {
        let n = day_start(now()) + 10 * HOUR; let c = json!({ "snoozedUntil": n + 5, "snoozedAt": n - 5 }); assert_eq!(until(&c, n - 9, n), n + 5); assert_eq!(until(&c, n - 9, n + 5), 0); assert_eq!(until(&c, n, n), 0); assert_eq!(until(&json!({}), 0, n), 0);
        for d in 0..8 { let n = day_start(n + d * 24 * HOUR) + 10 * HOUR; let l = times(n); assert!(l.iter().all(|x| x.1 > n)); for (w, t) in l { let x = tm(t); match w { "Tomorrow morning" => assert_eq!((x.tm_hour, x.tm_wday), (9, (tm(n).tm_wday + 1) % 7)), "Next Monday" => assert_eq!((x.tm_hour, x.tm_wday), (9, 1)), "This evening" => assert_eq!((x.tm_hour, x.tm_wday), (18, tm(n).tm_wday)), _ => {} } } }
        assert_eq!(times(day_start(n) + 20 * HOUR)[1].0, "Tomorrow morning"); assert_eq!(when(n + 7 * HOUR, n), "5:00 PM"); assert!(!when(n + 40 * HOUR, n).contains(':'));
    }
}
