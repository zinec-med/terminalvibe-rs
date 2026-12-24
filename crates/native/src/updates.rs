//! Newer versions of the agents: looked for on their own thread, shown at the foot of the Threads sidebar, and fetched.
use crate::app::{App, Hit};
use crate::chat::{api, now};
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::sheet::{Pen, Sheet};
use crate::theme::mix;
use crate::view::mono;
use crate::{tell, Ev};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
#[derive(Default)] pub struct Updates { rows: Vec<Value>, checking: bool, at: Option<String>, queue: Vec<String>, notice: String, progress: Value, since: i64, wrong: Vec<String>, done: Vec<(String, String)>, next: Option<Instant> }
impl Updates {
    fn new_ones(&self) -> Vec<&Value> { self.rows.iter().filter(|r| r["status"] == "available").collect() }
    pub fn any(&self) -> bool { self.at.is_some() || !self.new_ones().is_empty() }
    pub fn busy(&self) -> bool { self.checking || self.at.is_some() }
    pub fn label(&self) -> String { let n = self.new_ones().len(); if self.checking { "Checking for agent updates…".into() } else if n > 0 { format!("Agent updates ({n} available)") } else { "Agent updates".into() } }
    fn state(&self) -> String {
        if self.checking { return "Verifying…".into(); } let p = &self.progress; let s = (now() - self.since) / 1000; let mb = |v: f64| if v < 10_485_760.0 { format!("{:.1} MB", v / 1_048_576.0) } else { format!("{:.0} MB", v / 1_048_576.0) };
        let mut l = vec![match st(p, "stage") { "downloading" => "Downloading", "verifying" => "Verifying", "extracting" => "Extracting", "installing" => "Installing", _ => "Updating" }.to_owned()]; if let Some(v) = p["percent"].as_f64() { l.push(format!("{v}%")); } if let Some(b) = p["bytes"].as_f64().filter(|b| *b > 0.0) { l.push(mb(b)); l.push(format!("{}/s", mb(p["speed"].as_f64().unwrap_or(0.0)))); } l.push(format!("{}:{:02}", s / 60, s % 60)); l.join(" · ")
    }
}
impl App {
    fn check_updates(&mut self) { if self.updates.checking { return; } self.updates.checking = true; self.updates.notice.clear(); self.all = true; std::thread::spawn(|| tell(Ev::Chat(String::new(), "updates", api("providers:check-updates", &[]).unwrap_or(Value::Null)))); }
    fn update_agents(&mut self, l: Vec<String>) { let u = &mut self.updates; if u.busy() || l.is_empty() { return; } (u.queue, u.wrong, u.done) = (l, vec![], vec![]); u.notice.clear(); self.next_update(); }
    fn next_update(&mut self) {
        let u = &mut self.updates; if u.queue.is_empty() { if u.done.is_empty() { u.notice = u.wrong.join(" "); u.at = None; self.all = true; } else { self.check_updates(); } return; }
        let id = u.queue.remove(0); u.at = Some(id.clone()); u.progress = Value::Null; u.since = now(); self.all = true; std::thread::spawn(move || { let r = api("providers:update-agent", &[json!(id)]).unwrap_or_else(|_| json!({ "error": "" })); tell(Ev::Chat(String::new(), "updated", r)); });
    }
    pub fn updates_said(&mut self, what: &str, v: Value) {
        let u = &mut self.updates; self.all = true;
        match what {
            "update-progress" => if !u.checking && u.at.is_some() && v["id"].as_str() == u.at.as_deref() { u.progress = v; },
            "updated" => { let Some(id) = u.at.clone() else { return }; let name = u.rows.iter().find(|r| r["id"] == id.as_str()).map_or(id.clone(), |r| st(r, "name").into()); match v["error"].as_str() { Some("") => u.wrong.push(format!("Could not update {name}.")), Some(e) => u.wrong.push(format!("{name}. {e}")), None => u.done.push((id, name)) } self.next_update(); }
            _ => {
                u.checking = false; match v { Value::Array(l) => u.rows = l, _ => u.notice = "Could not check for agent updates.".into() } let Some(_) = u.at.take() else { return };
                if !u.notice.is_empty() { u.wrong.push(u.notice.clone()); } else { for (id, name) in &u.done { if !u.rows.iter().any(|r| r["id"] == id.as_str() && r["status"] == "current") { u.wrong.push(format!("Could not confirm that {name} is up to date.")); } } }
                u.notice = if !u.wrong.is_empty() { u.wrong.join(" ") } else if let [one] = &u.done[..] { format!("{} is up to date.", one.1) } else { format!("{} agents updated.", u.done.len()) };
            }
        }
    }
    /// Five seconds after the start, when the first terminals have what they need, and once an hour.
    pub fn updates_tick(&mut self, at: Instant) -> Option<Instant> {
        let next = *self.updates.next.get_or_insert(at + Duration::from_secs(5)); if next > at { return Some(next); } let next = at + Duration::from_secs(3600); self.updates.next = Some(next); if self.updates.at.is_none() && !cfg!(test) { self.check_updates(); } Some(next)
    }
    pub fn open_updates(&mut self) { if self.updates.at.is_none() { self.check_updates(); } self.open_sheet(Box::new(Window)); }
}
struct Window;
impl Sheet for Window {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let one = p.one(); let u = &a.updates; let rows: Vec<Value> = u.new_ones().into_iter().cloned().collect(); let every = rows.iter().filter(|r| r["managed"].is_null()).count() > 1; let bad: Vec<&str> = u.rows.iter().filter(|r| r["status"] == "unavailable").map(|r| st(r, "name")).collect();
        let (ic, c, said) = if u.at.is_some() { ("", t.muted, String::new()) } else if u.checking { ("circle-notch", t.muted, "Checking for updates…".into()) } else if !u.notice.is_empty() { ("info", t.muted, u.notice.clone()) } else if !bad.is_empty() { ("warning-circle", t.error, format!("Could not check {}.", bad.join(", "))) } else if rows.is_empty() { ("check-circle", crate::flow::success(&t), "No updates available.".into()) } else { ("", t.muted, String::new()) };
        let inner = z(420.0).min(a.size.0 - z(32.0)) - z(42.0); let lines = if said.is_empty() { vec![] } else { crate::view::wrap(cv, &said, inner - z(24.0), 13.0 * k) }; let n = rows.len() as i32; let list = if n == 0 { 0 } else { one + n * z(64.0) - if every { 0 } else { z(12.0) } }; let words = if lines.is_empty() { 0 } else { z(16.0) + lines.len() as i32 * z(18.2) };
        let h = z(82.0) + words + list + if every { z(25.0) } else { 0 }; let (at, queue, checking, state) = (u.at.clone(), u.queue.clone(), u.checking, u.state()); let r = p.page(a, cv, 420.0, h as f32 / k, 16.0); let (x, w) = (r.x + z(21.0), r.w - z(42.0)); cv.text(x, r.y + z(40.2), "Agent updates", SEMIBOLD, 15.0 * k, t.fg); p.button(a, cv, Rect::new(x + w - z(28.0), r.y + z(21.0), z(28.0), z(28.0)), icon("x"), 1, false);
        let mut y = r.y + z(61.0); if !lines.is_empty() { y += z(4.0); let q = Rect::new(x + z(1.0), y + z(1.0), z(14.0), z(14.0)); if ic == "circle-notch" { crate::shelf::spinner(cv, q, c, crate::shelf::turn()); } else { cv.icon(x as f32 + 8.0 * k, y as f32 + 8.0 * k, icon(ic), 14.0 * k, c, false); } for l in lines { cv.text(x + z(24.0), y + z(13.4), &l.into_iter().map(|p| p.0).collect::<String>(), REGULAR, 13.0 * k, t.muted); y += z(18.2); } y += z(12.0); }
        for (i, v) in rows.iter().enumerate() {
            cv.fill(Rect::new(x, y, w, one), t.line); let id = st(v, "id"); let me = at.as_deref() == Some(id); let ink = a.usage_ink(id); crate::usage::mark(a, cv, id, x, y + z(14.0), z(16.0), ink); let tx = x + z(28.0); cv.text(tx, y + z(26.6), st(v, "name"), MEDIUM, 13.0 * k, t.fg); let base = y + z(47.0); let cw = 6.6 * k; let say = |cv: &mut Canvas, e: i32, l: &str, c| { mono(cv, e, base, x + w - z(40.0) - e, l, 11.0 * k, c); e + (l.chars().count() as f32 * cw) as i32 + z(4.0) };
            if me { say(cv, tx, &state, t.fg); } else { let i = say(cv, tx, st(v, "installed"), t.muted); cv.icon(i as f32 + 5.5 * k, base as f32 - 4.0 * k, icon("arrow-right"), 11.0 * k, t.muted, false); let e = say(cv, i + z(15.0), st(v, "latest"), t.fg); if let Some(m) = v["managed"].as_str() { say(cv, e, &format!("· {}", if v["command"].is_string() { m } else if m == "AUR" { "AUR · rebuild to update" } else { "update the way you installed it" }), t.muted); } }
            let b = Rect::new(x + w - z(28.0), y + z(18.0), z(28.0), z(28.0)); let part = 100 + i as u32; if v["managed"].is_null() { if me { crate::shelf::spinner(cv, b.inset(z(7.0)), t.muted, crate::shelf::turn()); } else { let q = queue.iter().any(|q| q == id); if checking || at.is_some() { cv.icon(b.x as f32 + 14.0 * k, b.y as f32 + 14.0 * k, icon(if q { "clock" } else { "download-simple" }), 16.0 * k, mix(t.bg, t.muted, 0.55), false); } else { p.button(a, cv, b, icon("download-simple"), part, false); } } } else if v["command"].is_string() { p.button(a, cv, b, icon("terminal-window"), part, false); } y += z(64.0);
        }
        if every { let f = Rect::new(r.x, r.y + r.h - z(45.0), r.w, z(45.0)); let was = cv.clip; cv.clip = f.cut(&was); cv.round(r, 19.0 * k, mix(t.bg, t.fg, 0.04), 1.0, 4.0); cv.fill(Rect { h: one, ..f }, t.line); cv.text(f.x + z(17.0), f.y + z(27.4), &format!("{n} updates"), REGULAR, 12.0 * k, t.dim); let l = "Update all"; let bw = cv.width(l, MEDIUM, 13.0 * k) + z(22.0); let b = Rect::new(f.x + f.w - z(17.0) - bw, f.y + z(11.0), bw, z(24.0)); let on = !checking && at.is_none(); let c = if on && p.on(2) { mix(t.accent, 0xffffff, 0.15) } else { t.accent }; cv.round(b, 10.0 * k, if on { c } else { mix(t.bg, c, 0.55) }, 1.0, 4.0); cv.text(b.x + z(11.0), b.y + z(16.6), l, MEDIUM, 13.0 * k, 0x0d1017); if on { a.hits.push((b, Hit::Sheet(2))); } cv.clip = was; }
        p.edge(cv, r);
    }
    fn click(&mut self, a: &mut App, part: u32, _n: u8) -> bool {
        let rows: Vec<Value> = a.updates.new_ones().into_iter().cloned().collect();
        match part { 1 => return false, 2 => a.update_agents(rows.iter().filter(|r| r["managed"].is_null()).map(|r| st(r, "id").into()).collect()),
            100.. => if let Some(r) = rows.get(part as usize - 100) { if let Some(c) = r["command"].as_str() { a.run_in_tab(&format!("Update {}", st(r, "name")), c.into(), false); return false; } a.update_agents(vec![st(r, "id").into()]); }, _ => {} } true
    }
    fn key(&mut self, _a: &mut App, e: &KeyEvent, _m: ModifiersState) -> bool { e.logical_key != Key::Named(NamedKey::Escape) }
    fn tick(&mut self, a: &mut App, now: Instant) -> Option<Instant> { a.updates.busy().then(|| { a.all = true; now + Duration::from_millis(100) }) }
    fn tip(&self, a: &App, part: u32) -> Option<String> { let r = a.updates.new_ones().get(part.checked_sub(100)? as usize).copied()?.clone(); Some(r["command"].as_str().map_or("Update".into(), |c| format!("Type {c} in a terminal"))) }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn said() {
        let mut u = Updates { since: now() - 65_000, ..Default::default() }; assert_eq!(u.state(), "Updating · 1:05"); u.progress = json!({ "stage": "downloading", "percent": 40, "bytes": 5_242_880, "speed": 1_048_576 }); assert_eq!(u.state(), "Downloading · 40% · 5.0 MB · 1.0 MB/s · 1:05"); assert!(!u.any()); u.rows = vec![json!({ "id": "claude", "status": "available" })]; assert!(u.any()); assert_eq!(u.label(), "Agent updates (1 available)");
    }
}
