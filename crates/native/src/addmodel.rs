//! A speech model of one's own choice, from Hugging Face: which repository, what is in it, and which size of it (tv_core::hub).
//! A page of the list of speech models (dictate.rs).
use crate::app::{App, Field, Hit};
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::sheet::Pen;
use crate::tasks::memory;
use crate::theme::mix;
use crate::view::{mono, wrap};
use crate::{tell, Ev};
use serde_json::json;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use tv_core::hub::{self, Found, Kind, No};
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

pub const CLOSE: u32 = 1; const FIELD: u32 = 3; const LOOK: u32 = 4; const BACK: u32 = 5; const FETCH: u32 = 6; const OTHER: u32 = 7; const CHOICE: u32 = 1000;
/// What it comes to. `Stay`: nothing for the list to do.
pub enum Then { Stay, Shut, Back, Fetch(Box<Found>, usize) }
/// `n`: which look the answer belongs to. `room`: all memory of this computer and what was free of it.
type Answer = (Result<Found, No>, (u64, u64));
#[derive(Default)] pub struct Add { text: Field, n: u32, came: Arc<Mutex<Option<(u32, Answer)>>>, looking: bool, got: Option<Result<Found, No>>, pick: usize, room: (u64, u64), top: i32, tall: i32, high: i32 }

/// About how much memory the listener takes with it at most. Measured, for Whisper: tiny.en 8-bit 40 MB on disk, 400 of memory, q4 92 and 450, full 145 and 500; base 75 and 510 to 550, q4 137 and 580;
/// distil-small.en 165 and 810; large-v3-turbo q4f16 540 and 1790. For Vosk: small-en-gb, a zip of 41, 240.
pub fn needs(kind: Kind, sort: &str, size: u64) -> u64 { if kind == Kind::Whisper { (320 << 20) + size * match sort { "full" => 3, "q4" => 4, _ => 6 } / 2 } else { (120 << 20) + size * 3 } }
/// What to know before it is fetched.
pub fn warnings(kind: Kind, sort: &str, size: u64, work: f64, room: (u64, u64)) -> Vec<String> {
    let mut l = vec![]; let need = needs(kind, sort, size); let (all, free) = room;
    if all > 0 && need > free { l.push(format!("It takes about {} of memory while it listens, and {} of {} are free now.", memory(need), memory(free), memory(all))); }
    if kind == Kind::Whisper && work >= 8.0 { l.push(format!("It calculates about {work:.0} times as much as Whisper tiny for the same words, so they may come late.")); } l
}

impl Add {
    /// Look at what is typed.
    fn look(&mut self) {
        let t = self.text.text.trim().to_owned(); if t.is_empty() || self.looking { return; } self.n += 1; self.looking = true; self.got = None; let (n, came) = (self.n, self.came.clone());
        std::thread::spawn(move || { let r = hub::look(&t); let room = tv_core::tasks::memory(); *came.lock().unwrap() = Some((n, (r, room))); tell(Ev::Sheet("hub", json!(n))); });
    }
    pub fn told(&mut self) { let Some((n, (r, room))) = self.came.lock().unwrap().take() else { return }; if n != self.n { return; } self.looking = false; self.room = room; self.pick = r.as_ref().map_or(0, |f| f.pick); self.top = -1; self.got = Some(r); }
    fn edited(&mut self) { self.n += 1; self.looking = false; self.got = None; }
    pub fn paint(&mut self, a: &mut App, cv: &mut Canvas, have: &HashSet<String>) {
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let one = p.one(); let tw = z(460.0).min(a.size.0 - z(32.0)) - z(42.0); let flat = |l: Vec<(String, bool)>| l.into_iter().map(|p| p.0).collect::<String>(); let step = z(18.2);
        let lines = |cv: &mut Canvas, t: &str, w: i32| wrap(cv, t, w, 13.0 * k).into_iter().map(flat).collect::<Vec<String>>(); let row = z(32.0) + one; let mut warn = vec![]; let mut said = vec![]; let mut rows = 0;
        match &self.got {
            None if self.looking => {} None => said = lines(cv, "Whisper models as ONNX, such as onnx-community/whisper-base, and Vosk zip files. You see what it is and how big before anything is downloaded.", tw), Some(Err(n)) => said = lines(cv, &n.why, tw - z(24.0)),
            Some(Ok(f)) => { rows = f.choices.len() as i32; let c = &f.choices[self.pick]; if !have.contains(&f.id(self.pick)) { warn = warnings(f.kind, &c.id, c.size, f.work, self.room).iter().map(|w| lines(cv, w, tw - z(24.0))).collect(); } }
        }
        let other = matches!(&self.got, Some(Err(No { other: Some(_), .. }))); self.tall = rows * row; self.high = self.tall.min((a.size.1 * 45 / 100).min(z(265.0))); let body = if rows > 0 { z(48.0) + self.high + one + warn.iter().map(|w: &Vec<String>| w.len() as i32 * step + z(10.0)).sum::<i32>() + if warn.is_empty() { 0 } else { z(4.0) } } else { said.len().max(1) as i32 * step + if other { z(36.0) } else { 0 } };
        let h = z(61.0) + z(32.0) + z(16.0) + body + z(16.0) + z(45.0); let r = p.page(a, cv, 460.0, h as f32 / k, 16.0); let g = t.bg; let (x, w) = (r.x + z(21.0), r.w - z(42.0));
        cv.text(x, r.y + z(40.2), "Add from Hugging Face", SEMIBOLD, 15.0 * k, t.fg); p.button(a, cv, Rect::new(x + w - z(28.0), r.y + z(21.0), z(28.0), z(28.0)), icon("x"), CLOSE, false); let mut y = r.y + z(61.0);
        // Which one.
        let ready = !self.text.text.trim().is_empty() && !self.looking; let n = cv.width("Look", MEDIUM, 13.0 * k) + z(26.0); let s = Rect::new(x + w - n, y, n, z(32.0)); let f = Rect::new(x, y, w - n - z(8.0), z(32.0)); let base = f.y + z(20.6);
        cv.round(f, 10.0 * k, mix(t.bg, t.fg, 0.03), 1.0, 4.0); cv.frame(f, 10.0 * k, k, t.accent); if self.text.text.is_empty() { cv.fit(f.x + z(13.0), base, f.w - z(26.0), "owner/name, or a huggingface.co link", REGULAR, 13.0 * k, t.dim); } crate::view::field(cv, &self.text, f.x + z(13.0), base, f.w - z(26.0), 13.0 * k, &t, k); a.hits.push((f, Hit::Sheet(FIELD)));
        let dim = |c| if ready { c } else { mix(g, c, 0.5) }; if ready && p.on(LOOK) { cv.round(s, 10.0 * k, t.hover, 1.0, 4.0); } cv.frame(s, 10.0 * k, k, dim(t.border)); cv.text(s.x + z(13.0), base, "Look", MEDIUM, 13.0 * k, dim(t.fg)); if ready { a.hits.push((s, Hit::Sheet(LOOK))); } y += z(48.0);
        let mut can = false;
        match &self.got {
            None if self.looking => { crate::shelf::spinner(cv, Rect::new(x, y + z(2.0), z(14.0), z(14.0)), t.muted, crate::shelf::turn()); cv.text(x + z(24.0), y + z(13.4), "Looking at what is there…", REGULAR, 13.0 * k, t.muted); }
            None => for l in said { cv.text(x, y + z(13.4), &l, REGULAR, 13.0 * k, t.muted); y += step; },
            Some(Err(no)) => { cv.icon(x as f32 + 8.0 * k, y as f32 + 9.0 * k, icon("warning-circle"), 14.0 * k, t.error, false); for l in said { cv.text(x + z(24.0), y + z(13.4), &l, REGULAR, 13.0 * k, t.muted); y += step; } if let Some(o) = &no.other { let l = format!("Look at {o}"); let n = cv.width(&l, MEDIUM, 13.0 * k) + z(22.0); p.word(a, cv, x + z(24.0) + n, y + z(12.0), &l, OTHER); } }
            Some(Ok(f)) => {
                can = true; cv.fit(x, y + z(13.4), w, &f.repo, MEDIUM, 13.0 * k, t.fg); cv.fit(x, y + z(32.4), w, &format!("{} · version {}", f.about, &f.rev[..7]), REGULAR, 12.0 * k, t.muted); y += z(48.0);
                if self.top < 0 { self.top = self.pick as i32 * row - self.high / 2; } self.top = self.top.clamp(0, (self.tall - self.high).max(0)); let list = Rect::new(r.x, y, r.w, self.high); cv.fill(Rect::new(x, y - one, w, one), t.line); let was = cv.clip; cv.clip = list.cut(&was);
                for (i, c) in f.choices.iter().enumerate() {
                    let y = y + i as i32 * row - self.top; if y + row < list.y || y > list.y + list.h { continue; } if i > 0 { cv.fill(Rect::new(x, y, w, one), t.line); } let y = y + one; let on = i == self.pick; let b = Rect::new(x, y, w, z(32.0)); let o = Rect::new(x + z(2.0), y + z(9.0), z(14.0), z(14.0));
                    if on { cv.round(o, 7.0 * k, t.accent, 1.0, 2.0); cv.round(o.inset(z(4.5)), 2.5 * k, t.bg, 1.0, 2.0); } else { cv.ring(o, 1.5 * k, if p.on(CHOICE + i as u32) { t.fg } else { t.border }); }
                    let end = format!("{}{}", memory(c.size), if have.contains(&f.id(i)) { " · Downloaded" } else { "" }); let ew = (end.chars().count() as f32 * 6.6 * k).ceil() as i32; mono(cv, x + w - ew, y + z(20.0), ew + one, &end, 11.0 * k, t.muted);
                    let lx = x + z(26.0); let room = x + w - ew - z(12.0) - lx; cv.fit(lx, y + z(20.6), room, &c.label, MEDIUM, 13.0 * k, if on { t.fg } else { mix(t.bg, t.fg, 0.8) }); if c.id != c.label && f.kind == Kind::Whisper { let lw = cv.width(&c.label, MEDIUM, 13.0 * k) + z(8.0); if lw + z(60.0) < room { mono(cv, lx + lw, y + z(20.0), room - lw, &c.id, 11.0 * k, t.dim); } }
                    a.hits.push((b.cut(&list), Hit::Sheet(CHOICE + i as u32)));
                }
                cv.clip = was; p.bar(cv, list, self.top, self.tall - self.high); y += self.high; cv.fill(Rect::new(x, y, w, one), t.line); y += one + z(4.0);
                for l in warn { y += z(10.0); cv.icon(x as f32 + 8.0 * k, y as f32 + 9.0 * k, icon("warning"), 14.0 * k, crate::flow::warning(&t), false); for l in l { cv.text(x + z(24.0), y + z(13.4), &l, REGULAR, 13.0 * k, t.muted); y += step; } }
            }
        }
        let f = Rect::new(r.x, r.y + r.h - z(45.0), r.w, z(45.0)); let was = cv.clip; cv.clip = f.cut(&was); let low = t.surface; cv.round(r, 19.0 * k, low, 1.0, 4.0); cv.fill(Rect { h: one, ..f }, t.line); cv.clip = was;
        let busy = a.dictate.busy(); let here = self.id().is_some_and(|i| have.contains(&i)); let l = match &self.got { Some(Ok(f)) if !here => format!("Download {}", memory(f.choices[self.pick].size)), Some(Ok(_)) => "Downloaded".into(), _ => "Download".into() }; let can = can && !busy && !here;
        let n = cv.width(&l, MEDIUM, 13.0 * k) + z(22.0); let o = Rect::new(r.x + r.w - z(13.0) - n, f.y + z(10.5), n, z(24.0)); let dark = |c| if can { c } else { mix(low, c, 0.5) }; cv.round(o, 10.0 * k, dark(if can && p.on(FETCH) { mix(t.accent, 0xffffff, 0.15) } else { t.accent }), 1.0, 4.0); cv.text(o.x + z(11.0), o.y + z(16.6), &l, MEDIUM, 13.0 * k, 0x0d1017); if can { a.hits.push((o, Hit::Sheet(FETCH))); }
        let n = cv.width("Back", MEDIUM, 13.0 * k) + z(22.0); p.word(a, cv, o.x - z(8.0), o.y, "Back", BACK); if busy { cv.fit(x, f.y + z(26.6), o.x - z(24.0) - n - x, "Another download is under way", REGULAR, 12.0 * k, t.dim); } p.edge(cv, r);
    }
    fn id(&self) -> Option<String> { match &self.got { Some(Ok(f)) => Some(f.id(self.pick)), _ => None } }
    pub fn click(&mut self, a: &mut App, part: u32, n: u8) -> Then {
        match part {
            CLOSE => return Then::Shut, BACK => return Then::Back, LOOK => self.look(), FIELD => if n > 1 { self.text.all = !self.text.text.is_empty(); }, OTHER => if let Some(Err(No { other: Some(o), .. })) = &self.got { let o = o.clone(); self.text = Field { cur: o.len(), text: o, ..Default::default() }; self.look(); },
            FETCH => if let (Some(Ok(f)), false) = (&self.got, a.dictate.busy()) { return Then::Fetch(Box::new(f.clone()), self.pick); }, CHOICE.. => if let Some(Ok(f)) = &self.got { self.pick = ((part - CHOICE) as usize).min(f.choices.len() - 1); }, _ => {}
        } Then::Stay
    }
    pub fn key(&mut self, a: &mut App, e: &KeyEvent, m: ModifiersState, have: &HashSet<String>) -> Then {
        match &e.logical_key {
            Key::Named(NamedKey::Escape) => return Then::Back, Key::Named(NamedKey::Enter) => if let Some(i) = self.id() { if !have.contains(&i) { return self.click(a, FETCH, 1); } } else { self.look(); },
            Key::Named(d @ (NamedKey::ArrowDown | NamedKey::ArrowUp)) => if let Some(Ok(f)) = &self.got { let l = f.choices.len(); self.pick = (self.pick + if *d == NamedKey::ArrowDown { 1 } else { l - 1 }) % l; self.top = -1; },
            _ => { let was = self.text.text.clone(); self.text.key(e, m); if was != self.text.text { self.edited(); } }
        } Then::Stay
    }
    pub fn typed(&mut self, t: &str) { self.text.put(t.trim_matches(['\n', '\r'])); self.edited(); }
    pub fn field(&mut self) -> &mut Field { &mut self.text }
    pub fn wheel(&mut self, by: i32) { self.top = (self.top - by).clamp(0, (self.tall - self.high).max(0)); }
    pub fn cursor(part: u32) -> u8 { match part { 0 => 2, FIELD => 1, _ => 0 } }
    pub fn spins(&self) -> bool { self.looking }
    pub fn tip(part: u32) -> Option<String> { Some(match part { CLOSE => "Close", BACK => "Back to the list (Esc)", _ => return None }.into()) }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn what_to_warn_of() {
        let m = |n: u64| n << 20; assert!(warnings(Kind::Whisper, "quantized", m(74), 2.4, (m(16000), m(8000))).is_empty()); assert!(warnings(Kind::Vosk, "vosk-model-small-en-us-0.15", m(40), 0.0, (0, 0)).is_empty());
        let l = warnings(Kind::Whisper, "q4f16", m(538), 64.4, (m(8192), m(1024))); assert_eq!(l, ["It takes about 1.9 GB of memory while it listens, and 1.0 GB of 8.0 GB are free now.", "It calculates about 64 times as much as Whisper tiny for the same words, so they may come late."]);
    }
}
