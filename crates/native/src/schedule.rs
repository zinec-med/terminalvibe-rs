//! "Schedule message": send what is written later, after a while or at a time of day.
use crate::app::{App, Field};
use crate::chat::{list, message, now};
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::sheet::{Pen, Sheet};
use crate::theme::mix;
use serde_json::json;
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

/// The parts: tabs, the steps up and down of the fields, the fields (hours, minutes, seconds; hour and minute of the clock), AM and PM, the clock's numbers, and the buttons.
const TAB: u32 = 1; const UP: u32 = 10; const DOWN: u32 = 20; const FIELD: u32 = 30; const HALF: u32 = 40; const TICK: u32 = 50; const CANCEL: u32 = 70; const SEND: u32 = 71; const AGAIN: u32 = 80;
/// How often it goes again: what is said, and what is kept.
const OFTEN: [(&str, &str); 4] = [("Once", ""), ("Daily", "day"), ("Weekdays", "workday"), ("Weekly", "week")];
/// When a message that repeats goes the next time.
pub fn next(how: &str, at: i64, now: i64) -> Option<i64> {
    if let Some(n) = how.strip_prefix("every:") { let n: i64 = n.parse().ok().filter(|n| *n >= 1000)?; return Some(at + n * ((now - at).max(0) / n + 1)); }
    let was = crate::web::tm(at); let time = at - crate::web::day_start(at); let today = crate::web::day_start(now) + 12 * 3_600_000;
    (0..9).map(|d| crate::web::day_start(today + d * 86_400_000) + time).find(|t| *t > now && match how { "day" => true, "workday" => (1..6).contains(&crate::web::tm(*t).tm_wday), "week" => crate::web::tm(*t).tm_wday == was.tm_wday, _ => false })
}
/// The same in words.
pub fn often(how: &str) -> Option<String> { Some(match how { "day" => "Every day".into(), "workday" => "On weekdays".into(), "week" => "Every week".into(), _ => { let s = how.strip_prefix("every:")?.parse::<i64>().ok()? / 1000; let l: Vec<String> = [(s / 3600, "h"), (s / 60 % 60, "m"), (s % 60, "s")].iter().filter(|x| x.0 > 0).map(|x| format!("{}{}", x.0, x.1)).collect(); format!("Every {}", l.join(" ")) } }) }
const LOW: [i64; 5] = [0, 0, 0, 1, 0]; const HIGH: [i64; 5] = [99_999, 59, 59, 12, 59];
pub struct Schedule { chat: String, clock: bool, f: [Field; 5], pm: bool, minutes: bool, on: u32, keys: bool, again: usize, wrong: Option<(usize, String)> }
fn field(v: i64) -> Field { let text = format!("{v:02}"); Field { cur: text.len(), text, all: true, ..Default::default() } }

impl Schedule {
    fn new(chat: &str, at: i64) -> Schedule {
        let t = crate::web::tm(at / 300_000 * 300_000 + 300_000); let h = t.tm_hour as i64;
        Schedule { chat: chat.into(), clock: false, f: [field(0), field(0), field(50), field((h + 11) % 12 + 1), field(t.tm_min as i64)], pm: h >= 12, minutes: false, on: TAB, keys: true, again: 0, wrong: None }
    }
    fn value(&self, i: usize) -> Option<i64> { self.f[i].text.trim().parse().ok().filter(|v| (LOW[i]..=HIGH[i]).contains(v)) }
    /// What Tab goes through.
    fn stops(&self) -> Vec<u32> {
        let mut l = vec![TAB + self.clock as u32]; if self.clock { l.extend([FIELD + 3, FIELD + 4, HALF + self.pm as u32, TICK + self.near()]); } else { for i in 0..3 { l.extend([UP + i, FIELD + i, DOWN + i]); } } l.extend([AGAIN + self.often() as u32, CANCEL, SEND]); l
    }
    /// A countdown starts over or it doesn't; a time of day has more ways.
    fn often(&self) -> usize { if self.clock { self.again } else { self.again.min(1) } }
    /// The number of the clock next to the time.
    fn near(&self) -> u32 { match (self.value(3 + self.minutes as usize), self.minutes) { (Some(v), true) => ((v + 2) / 5 % 12) as u32, (Some(v), false) => (v % 12) as u32, _ => 0 } }
    fn focus(&mut self, on: u32) {
        if let Some(i) = self.typed() { if let Some(v) = self.value(i) { self.f[i] = field(v); } self.f[i].all = false; }
        self.on = on; if let Some(i) = self.typed() { self.f[i].all = !self.f[i].text.is_empty(); self.f[i].cur = self.f[i].text.len(); if i > 2 { self.minutes = i == 4; } }
    }
    fn typed(&self) -> Option<usize> { (FIELD..FIELD + 5).contains(&self.on).then(|| (self.on - FIELD) as usize) }
    fn step(&mut self, i: usize, by: i64) { let v = self.f[i].text.trim().parse::<i64>().unwrap_or(0); let all = self.f[i].all; self.f[i] = field((v + by).clamp(LOW[i], HIGH[i])); self.f[i].all = all; self.wrong = None; }
    fn pick(&mut self, n: u32) {
        let i = 3 + self.minutes as usize; self.f[i] = field(if self.minutes { n as i64 * 5 } else if n == 0 { 12 } else { n as i64 }); self.f[i].all = false; self.wrong = None;
        if !self.minutes { self.minutes = true; self.on = TICK + self.near(); } else { self.on = TICK + n; }
    }
    /// When it is to go, or which field is wrong and why.
    fn when(&self, now: i64) -> Result<i64, (usize, String)> {
        for i in if self.clock { 3..5 } else { 0..3 } { if self.value(i).is_none() { return Err((i, match self.f[i].text.trim().parse::<i64>() { Err(_) => "Enter a number.".into(), Ok(v) if v < LOW[i] => format!("Value must be greater than or equal to {}.", LOW[i]), _ => format!("Value must be less than or equal to {}.", HIGH[i]) })); } }
        let v = |i| self.value(i).unwrap_or(0);
        if self.clock { let h = v(3) % 12 + if self.pm { 12 } else { 0 }; return crate::chatmore::later(&format!("{h:02}:{:02}", v(4)), now).ok_or((4, "Choose a valid clock time.".into())); }
        let s = v(0) * 3600 + v(1) * 60 + v(2); if s > 0 { Ok(now + s * 1000) } else { Err((2, "Enter a countdown greater than zero.".into())) }
    }
    /// True: it is done.
    fn submit(&mut self, a: &mut App) -> bool {
        let at = now(); let send = match self.when(at) { Ok(t) => t, Err(e) => { self.focus(FIELD + e.0 as u32); self.wrong = Some(e); return false; } };
        let id = self.chat.clone(); let Some(c) = a.chats.get(&id) else { return true }; let (typed, files) = (c.edit.text.trim().to_owned(), c.files.clone()); let text = message(&typed, &files); if text.is_empty() { return true; }
        let m = json!({ "id": crate::model::uuid(), "typed": typed, "files": files, "text": text, "sendAt": send, "scheduleMode": if self.clock { "clock" } else { "countdown" }, "at": at });
        let mut m = m; if self.often() > 0 { m["repeat"] = json!(if self.clock { OFTEN[self.again].1.to_owned() } else { format!("every:{}", send - at) }); }
        a.chat_set(&id, |c| { let l = list(c, "queuedMessages"); let first = l.is_empty(); l.push(m); if first { c.as_object_mut().unwrap().remove("queuePaused"); } });
        a.clear_draft(&id); if let Some(c) = a.chats.get_mut(&id) { c.stick = true; } a.redraw_chat(&id); true
    }
    /// Press a part. False: the window closes.
    fn does(&mut self, a: &mut App, part: u32) -> bool {
        match part {
            1 | 2 => { self.focus(part); self.clock = part == 2; self.wrong = None; }
            10..=12 => { self.focus(part); self.step((part - UP) as usize, 1); } 20..=22 => { self.focus(part); self.step((part - DOWN) as usize, -1); }
            40 | 41 => { self.focus(part); self.pm = part == 41; self.wrong = None; } 50..=61 => self.pick(part - TICK), 80..=83 => { self.focus(part); self.again = (part - AGAIN) as usize; }
            CANCEL => return false, SEND => return !self.submit(a), _ => {}
        }
        true
    }
}
impl App {
    pub fn schedule_chat(&mut self, id: &str) {
        let Some(c) = self.chats.get(id) else { return }; if c.editing.is_some() || message(c.edit.text.trim(), &c.files).is_empty() { return; }
        self.open_sheet(Box::new(Schedule::new(id, now())));
    }
}
impl Sheet for Schedule {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let one = p.one(); let r = p.page(a, cv, 380.0, if self.clock { 562.0 } else { 352.0 }, 16.0); let (x, w) = (r.x + z(21.0), r.w - z(42.0));
        let light = mix(t.bg, t.fg, 0.14); let glow = mix(t.bg, t.accent, 0.6); let keys = self.keys; let on = self.on; let mut hit = |a: &mut App, r: Rect, n: u32| a.hits.push((r, crate::app::Hit::Sheet(n))); let mid = |cv: &mut Canvas, cx: i32, base: i32, s: &str, weight: usize, size: f32, c| { let n = cv.width(s, weight, size * k); cv.text(cx - n / 2, base, s, weight, size * k, c); };
        // Digits as in a terminal, in the middle of a place.
        let digits = |cv: &mut Canvas, cx: f32, cy: f32, s: &str, size: f32, c| { let n = s.chars().count() as f32 * 0.6 * size * k; crate::view::mono(cv, (cx - n / 2.0).round() as i32, (cy + 0.355 * size * k).round() as i32, n.ceil() as i32 + z(4.0), s, size * k, c); };
        cv.icon(x as f32 + 8.0 * k, r.y as f32 + 31.0 * k, icon("clock"), 16.0 * k, t.muted, false); cv.text(x + z(24.0), r.y + z(36.4), "Schedule message", SEMIBOLD, 15.0 * k, t.fg);
        let tabs = Rect::new(x, r.y + z(58.0), w, z(40.0)); cv.frame(tabs, 16.0 * k, k, t.border); let half = (w - z(12.0)) / 2;
        for (n, l) in ["Countdown", "Clock time"].into_iter().enumerate() {
            let b = Rect::new(x + z(4.0) + n as i32 * (half + z(4.0)), tabs.y + z(4.0), half, z(32.0)); let (is, part) = (self.clock == (n == 1), TAB + n as u32); if keys && on == part { cv.frame(b.inset(-z(4.0)), 15.0 * k, 2.0 * k, glow); }
            if is { cv.round(b, 11.0 * k, t.surface, 1.0, 4.0); cv.frame(b, 11.0 * k, k, t.border); } else if p.on(part) { cv.round(b, 11.0 * k, t.hover, 1.0, 4.0); }
            mid(cv, b.x + b.w / 2, b.y + z(20.4), l, MEDIUM, 13.0, if is || p.on(part) { t.fg } else { t.muted }); hit(a, b, part);
        }
        let y = r.y + z(114.0); let mut fields: [Rect; 5] = Default::default();
        let mut number = |a: &mut App, cv: &mut Canvas, me: &Schedule, i: usize, b: Rect| {
            let part = FIELD + i as u32; let now = on == part; let face = i > 2 && me.minutes == (i == 4); crate::sheet::entry(cv, b, &t, k, 16.0, now, p.on(part));
            let f = &me.f[i]; let (cx, cy) = (b.x as f32 + b.w as f32 / 2.0, b.y as f32 + b.h as f32 / 2.0); let step = 0.6 * 27.0 * k; let n = f.text.chars().count() as f32 * step; let was = cv.clip; cv.clip = b.inset(z(2.0)).cut(&was);
            if now && f.all { cv.fill(Rect::new((cx - n / 2.0) as i32, (cy - 16.0 * k) as i32, n as i32, z(32.0)), mix(t.bg, t.accent, 0.35)); } digits(cv, cx, cy, &f.text, 27.0, if face { t.accent } else { t.fg }); if now && !f.all { cv.fill(Rect::new((cx - n / 2.0 + f.cur as f32 * step) as i32, (cy - 14.0 * k) as i32, one, z(28.0)), t.fg); }
            cv.clip = was; hit(a, b, part); fields[i] = b;
        };
        if !self.clock {
            let q = Rect::new(x, y, w, z(131.0)); cv.round(q, 16.0 * k, t.surface, 1.0, 4.0); cv.frame(q, 16.0 * k, k, t.border); let wide = (w as f32 - 22.0 * k - 2.0 * 22.7 * k) / 3.0;
            for i in 0..3usize {
                let bx = q.x as f32 + 11.0 * k + i as f32 * (wide + 22.7 * k); let b = Rect::new(bx.round() as i32, q.y + z(37.0), wide.round() as i32, z(40.0)); let cx = b.x + b.w / 2;
                number(a, cv, self, i, b); mid(cv, cx, b.y + z(53.4), ["Hours", "Minutes", "Seconds"][i], MEDIUM, 12.0, t.muted);
                if i > 0 { digits(cv, bx - 11.35 * k, b.y as f32 + 18.5 * k, ":", 24.0, t.muted); }
                for (part, y, ic) in [(UP + i as u32, q.y + z(11.0), "caret-up"), (DOWN + i as u32, q.y + z(96.0), "caret-down")] { let s = Rect::new(b.x, y, b.w, z(24.0)); if keys && on == part { cv.frame(s.inset(-z(2.0)), 11.0 * k, 2.0 * k, t.accent); } if p.on(part) { cv.round(s, 10.0 * k, t.hover, 1.0, 4.0); } cv.icon(cx as f32, s.y as f32 + 12.0 * k, icon(ic), 12.0 * k, if p.on(part) { t.fg } else { t.muted }, false); hit(a, s, part); }
            }
        } else {
            let q = Rect::new(x, y, w, z(81.0)); cv.round(q, 16.0 * k, t.surface, 1.0, 4.0); cv.frame(q, 16.0 * k, k, t.border); let wide = (w - z(92.0)) / 2;
            for i in 0..2usize { let b = Rect::new(q.x + z(11.0) + i as i32 * (wide + z(22.0)), q.y + z(30.0), wide, z(40.0)); mid(cv, b.x + b.w / 2, q.y + z(23.2), ["Hour", "Minute"][i], MEDIUM, 12.0, t.muted); number(a, cv, self, 3 + i, b); }
            digits(cv, (q.x + z(11.0) + wide + z(11.0)) as f32, q.y as f32 + 50.0 * k, ":", 24.0, t.muted);
            for (i, l) in ["AM", "PM"].into_iter().enumerate() { let part = HALF + i as u32; let b = Rect::new(q.x + q.w - z(47.0), q.y + z(15.5) + i as i32 * z(25.0), z(36.0), z(23.0)); let is = self.pm == (i == 1); if keys && on == part { cv.frame(b.inset(-z(2.0)), 11.0 * k, 2.0 * k, t.accent); } if is { cv.round(b, 10.0 * k, mix(t.bg, t.accent, 0.15), 1.0, 4.0); } else if p.on(part) { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } mid(cv, b.x + b.w / 2, b.y + z(15.8), l, MEDIUM, 12.0, if is { t.accent } else { t.muted }); hit(a, b, part); }
            // The clock's face.
            let f = Rect::new(r.x + (r.w - z(216.0)) / 2, q.y + q.h + z(14.0), z(216.0), z(216.0)); let (cx, cy, d) = (f.x as f32 + f.w as f32 / 2.0, f.y as f32 + f.h as f32 / 2.0, f.w as f32); cv.ring(f, k.max(1.0), t.border);
            let v = self.value(3 + self.minutes as usize); if let Some(v) = v { let turn = (v as f32 * if self.minutes { 6.0 } else { 30.0 }).to_radians(); let n = 0.39 * d; cv.stroke((cx, cy), (cx + n * turn.sin(), cy - n * turn.cos()), 2.0 * k, mix(t.bg, t.accent, 0.7)); }
            let s = z(6.0); cv.round(Rect::new((cx - s as f32 / 2.0).round() as i32, (cy - s as f32 / 2.0).round() as i32, s, s), s as f32 / 2.0, t.accent, 1.0, 2.0);
            for i in 0..12u32 {
                let turn = (i as f32 * 30.0).to_radians(); let (x, y, n) = (cx + 0.39 * d * turn.sin(), cy - 0.39 * d * turn.cos(), 0.158 * d); let part = TICK + i; let b = Rect::new((x - n / 2.0).round() as i32, (y - n / 2.0).round() as i32, n.round() as i32, n.round() as i32); let val = if self.minutes { i as i64 * 5 } else if i == 0 { 12 } else { i as i64 }; let is = v == Some(val);
                if keys && on == part { cv.ring(b.inset(-z(3.0)), 2.0 * k, t.accent); } if is { cv.round(b, n / 2.0, t.accent, 1.0, 2.0); } else if p.on(part) { cv.round(b, n / 2.0, t.hover, 1.0, 2.0); }
                digits(cv, x, y, &if self.minutes { format!("{val:02}") } else { val.to_string() }, 12.5, if is { t.bg } else { t.fg }); hit(a, b, part);
            }
            mid(cv, r.x + r.w / 2, f.y + f.h + z(26.3), ["Sends at the next occurrence of this time.", "Sends every day at this time.", "Sends at this time from Monday to Friday.", "Sends at this time every week, on that day."][self.again], REGULAR, 12.0, t.muted);
        }
        // Once or again and again.
        let row = Rect::new(x, r.y + r.h - z(91.0), w, z(32.0)); let l: Vec<&str> = if self.clock { OFTEN.iter().map(|o| o.0).collect() } else { vec!["Once", "Repeat"] }; let n = l.len() as i32; let wide = (w - z(6.0) * (n - 1)) / n;
        for (i, l) in l.into_iter().enumerate() { let part = AGAIN + i as u32; let b = Rect::new(row.x + i as i32 * (wide + z(6.0)), row.y, wide, row.h); let is = self.often() == i; if keys && on == part { cv.frame(b.inset(-z(3.0)), 14.0 * k, 2.0 * k, glow); } if is { cv.round(b, 11.0 * k, mix(t.bg, t.accent, 0.15), 1.0, 4.0); } else if p.on(part) { cv.round(b, 11.0 * k, t.hover, 1.0, 4.0); } cv.frame(b, 11.0 * k, k, if is { mix(t.bg, t.accent, 0.5) } else { t.border }); mid(cv, b.x + b.w / 2, b.y + z(20.4), l, MEDIUM, 12.0, if is { t.accent } else if p.on(part) { t.fg } else { t.muted }); hit(a, b, part); }
        // The foot.
        let foot = Rect::new(r.x, r.y + r.h - z(45.0), r.w, z(45.0)); let was = cv.clip; cv.clip = foot.cut(&was); cv.round(r, 19.0 * k, t.surface, 1.0, 4.0); cv.fill(Rect { h: one, ..foot }, light); cv.clip = was; p.edge(cv, r);
        let mut right = r.x + r.w - z(13.0);
        for (part, l) in [(SEND, "Schedule"), (CANCEL, "Cancel")] {
            let send = part == SEND; let n = cv.width(l, MEDIUM, 13.0 * k) + z(22.0) + if send { z(20.0) } else { 0 }; let b = Rect::new(right - n, foot.y + z(11.0), n, z(24.0)); if keys && on == part { cv.frame(b.inset(-z(4.0)), 12.0 * k, 2.0 * k, glow); }
            if send { cv.round(b, 10.0 * k, if p.on(part) { mix(t.accent, 0xffffff, 0.15) } else { t.accent }, 1.0, 4.0); cv.icon(b.x as f32 + 18.0 * k, b.y as f32 + 12.0 * k, icon("clock"), 14.0 * k, 0x0d1017, false); } else { if p.on(part) { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } cv.frame(b, 10.0 * k, k, t.border); }
            cv.text(b.x + z(11.0) + if send { z(20.0) } else { 0 }, b.y + z(16.6), l, MEDIUM, 13.0 * k, if send { 0x0d1017 } else { t.fg }); hit(a, b, part); right = b.x - z(8.0);
        }
        if let Some((i, why)) = &self.wrong { let f = fields[*i]; let n = cv.width(why, REGULAR, 12.5 * k) + z(40.0); let b = Rect::new((f.x + f.w / 2 - n / 2).clamp(r.x + z(8.0), (r.x + r.w - n - z(8.0)).max(r.x + z(8.0))), f.y + f.h + z(8.0), n, z(32.0)); cv.shadow(b, 10.0 * k, 16.0 * k, z(4.0), 0.4); cv.round(b, 10.0 * k, t.surface, 1.0, 4.0); cv.frame(b, 10.0 * k, k, t.border); cv.icon(b.x as f32 + 17.0 * k, b.y as f32 + 16.0 * k, icon("warning-circle"), 14.0 * k, t.error, false); cv.text(b.x + z(30.0), b.y + z(20.4), why, REGULAR, 12.5 * k, t.fg); }
    }
    fn cursor(&self, _a: &App, part: u32) -> u8 { if part == 0 { 2 } else if (FIELD..FIELD + 5).contains(&part) { 1 } else { 0 } }
    fn click(&mut self, a: &mut App, part: u32, n: u8) -> bool {
        self.keys = false; if part == 0 { return true; }
        if (FIELD..FIELD + 5).contains(&part) { let had = self.on == part; self.focus(part); let f = &mut self.f[(part - FIELD) as usize]; f.all = !had && f.all || n > 1; self.wrong = None; return true; } self.does(a, part)
    }
    fn wheel(&mut self, _a: &mut App, _by: i32) {}
    fn text(&mut self, _a: &mut App, t: &str) { let t: String = t.chars().filter(char::is_ascii_digit).take(6).collect(); if let Some(i) = self.typed() { self.f[i].put(&t); self.wrong = None; } }
    fn key(&mut self, a: &mut App, e: &KeyEvent, m: ModifiersState) -> bool {
        self.keys = true; let by = match &e.logical_key { Key::Named(NamedKey::ArrowLeft) => -1i32, Key::Named(NamedKey::ArrowRight) => 1, Key::Named(NamedKey::ArrowUp) => -2, Key::Named(NamedKey::ArrowDown) => 2, _ => 0 };
        match &e.logical_key {
            Key::Named(NamedKey::Escape) => return false,
            Key::Named(NamedKey::Tab) => { let l = self.stops(); let i = l.iter().position(|p| *p == self.on).unwrap_or(0); let n = l.len(); self.focus(l[(i + if m.shift_key() { n - 1 } else { 1 }) % n]); self.wrong = None; }
            Key::Named(NamedKey::Enter) => return if self.typed().is_some() { !self.submit(a) } else { self.does(a, self.on) },
            Key::Named(NamedKey::Space) if self.typed().is_none() => return self.does(a, self.on),
            _ => match self.on {
                1 | 2 if by.abs() == 1 || matches!(e.logical_key, Key::Named(NamedKey::Home | NamedKey::End)) => { let to = if e.logical_key == Key::Named(NamedKey::Home) { 1 } else if e.logical_key == Key::Named(NamedKey::End) { 2 } else { 3 - self.on }; return self.does(a, to); }
                40 | 41 if by != 0 => { let to = 81 - self.on; return self.does(a, to); }
                80..=83 if by != 0 => { let n = if self.clock { 4 } else { 2 }; let to = AGAIN + (self.on - AGAIN + if by < 0 { n - 1 } else { 1 }) % n; return self.does(a, to); }
                50..=61 if by != 0 => self.on = TICK + (self.on - TICK + if by < 0 { 11 } else { 1 }) % 12,
                _ => if let Some(i) = self.typed() {
                    if by.abs() == 2 { self.step(i, if by < 0 { 1 } else { -1 }); self.f[i].all = false; }
                    else if m.control_key() || !matches!(&e.logical_key, Key::Character(c) if !c.chars().all(|c| c.is_ascii_digit())) && !(e.logical_key == Key::Named(NamedKey::Space)) { self.f[i].key(e, m); self.wrong = None; }
                }
            }
        }
        true
    }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn again() {
        let h = 3_600_000; let n = crate::web::day_start(now()) + 10 * h; assert_eq!(next("every:60000", n, n), Some(n + 60_000)); assert_eq!(next("every:60000", n, n + 150_000), Some(n + 180_000)); let hm = |t: i64| { let t = crate::web::tm(t); (t.tm_hour, t.tm_min) };
        let d = next("day", n, n).unwrap(); assert!(d > n + 22 * h && d < n + 26 * h && hm(d) == (10, 0)); let mut t = n; for _ in 0..14 { t = next("workday", n, t).unwrap(); assert!((1..6).contains(&crate::web::tm(t).tm_wday) && hm(t) == (10, 0)); }
        let w = next("week", n, n + h).unwrap(); assert_eq!((crate::web::tm(w).tm_wday, (w - n + 12 * h) / (24 * h)), (crate::web::tm(n).tm_wday, 7)); assert_eq!(next("day", n, n - 1), Some(n)); assert_eq!(next("no", n, n), None);
        assert_eq!((often("every:5400000").unwrap(), often("workday").unwrap(), often("")), ("Every 1h 30m".into(), "On weekdays".into(), None));
    }
    #[test] fn times() {
        let n = now(); let mut s = Schedule::new("x", n); assert_eq!(s.when(n), Ok(n + 50_000)); s.step(2, 20); assert_eq!(s.when(n), Ok(n + 59_000)); s.f[2] = field(0); assert_eq!(s.when(n).unwrap_err().0, 2); s.step(0, 1); assert_eq!(s.when(n), Ok(n + 3_600_000)); s.f[1].text = "75".into(); assert_eq!(s.when(n).unwrap_err(), (1, "Value must be less than or equal to 59.".into()));
        // The clock starts at the next five minutes, and its numbers go from the hour to the minute.
        s.clock = true; let t = s.when(n).unwrap(); assert!(t > n && t <= n + 300_000 && crate::web::tm(t).tm_min % 5 == 0); s.pick(3); assert!(s.minutes && s.value(3) == Some(3)); s.pick(6); assert_eq!((s.value(4), s.on), (Some(30), TICK + 6)); s.pm = true; let t = crate::web::tm(s.when(n).unwrap()); assert_eq!((t.tm_hour, t.tm_min), (15, 30));
    }
}
