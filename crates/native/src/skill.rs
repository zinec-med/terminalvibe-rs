//! What a skill or a command does: the card over its name in a chat.
use crate::app::{App, Hit};
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::paint::{Canvas, Rect};
use crate::sheet::{Pen, Sheet};
use crate::theme::mix;
use serde_json::Value;
use std::time::{Duration, Instant};
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

/// `what`: with its sign, "$name" or "/name". `at`: the name that was clicked.
pub struct Card { chat: String, what: String, at: Rect, top: i32, tall: i32, ring: bool }
const VIEW: u32 = 1; const TEXT: u32 = 2;
fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
impl App {
    pub fn skill_card(&mut self, id: &str, what: &str) { let (x, y) = self.pointer(); let at = self.name_at(id).unwrap_or(Rect::new(x, y, 0, 0)); self.open_sheet(Box::new(Card { chat: id.into(), what: what.into(), at, top: 0, tall: 0, ring: false })); }
}
impl Sheet for Card {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let one = p.one(); let (sw, sh) = a.size; a.hits.push((Rect::new(0, 0, sw, sh), Hit::Outside));
        let name: String = self.what.chars().skip(1).collect(); let Some(found) = a.skill_find(&self.chat, &self.what) else { return };
        let skill = self.what.starts_with('$') || found.as_ref().is_some_and(|f| st(f, "path").to_lowercase().ends_with("skill.md")); let who = a.pick_of(&self.chat).harness; let who = a.agents.name(&who).to_owned();
        let more = match &found { Some(f) if !st(f, "description").is_empty() => st(f, "description").to_owned(), Some(_) => "No description.".into(), None => format!("Not found in {}'s {} for this folder.", if who.is_empty() { "this agent" } else { &who }, if skill { "skills" } else { "commands" }) }; let view = found.as_ref().is_some_and(|f| !st(f, "path").is_empty());
        let w = z(380.0).min(sw - z(16.0)); let tw = w - 2 * (one + z(16.0)); let head = crate::view::wrap(cv, &name, tw, 14.0 * k); let l: Vec<_> = more.split('\n').flat_map(|m| { let l = crate::view::wrap(cv, m, tw, 13.0 * k); if l.is_empty() { vec![vec![]] } else { l } }).collect();
        let lh = z(20.0); let all = l.len() as i32 * lh; let room = all.min(sh * 2 / 5); self.tall = (all - room).max(0); self.top = self.top.min(self.tall);
        let h = 2 * (one + z(16.0)) + head.len() as i32 * lh + z(8.0) + room + if view { z(48.0) } else { 0 }; let up = self.at.y - z(8.0) - h; let r = Rect::new((self.at.x + self.at.w / 2 - w / 2).min(sw - w - z(8.0)).max(z(8.0)), if up < z(8.0) { self.at.y + self.at.h + z(8.0) } else { up }, w, h);
        cv.shadow(r, 16.0 * k, 32.0 * k, z(12.0), 0.4); cv.round(r, 16.0 * k, t.surface, 1.0, 4.0); cv.frame(r, 16.0 * k, k, t.border); a.hits.push((r, Hit::Sheet(0)));
        let x = r.x + one + z(16.0); let mut y = r.y + one + z(16.0); for i in head { let mut tx = x; for (s, _) in i { tx += cv.text(tx, y + z(15.0), &s, SEMIBOLD, 14.0 * k, t.fg); } y += lh; } y += z(8.0);
        let was = cv.clip; let part = Rect::new(x, y, tw, room); cv.clip = part.cut(&was); let ink = mix(t.bg, t.fg, 0.86); for (n, i) in l.iter().enumerate() { let ly = y + n as i32 * lh - self.top; if ly + lh < y || ly > y + room { continue; } let mut tx = x; for (s, _) in i { tx += cv.text(tx, ly + z(14.6), s, REGULAR, 13.0 * k, ink); } } cv.clip = was; a.hits.push((part, Hit::Sheet(TEXT))); y += room;
        cv.bar(Rect { w: tw + z(4.0), ..part }, self.top, self.tall, k, t.fg);
        if view { let n = cv.width("View instructions", MEDIUM, 13.0 * k); let b = Rect::new(x, y + z(16.0), n + z(24.0) + 2 * one, z(32.0)); let hot = p.on(VIEW); if hot { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } cv.frame(b, 10.0 * k, k, if hot { t.muted } else { t.border }); if self.ring { cv.edge(b.inset(-z(3.0)), 13.0 * k, 2.0 * k, t.accent, 0.6); } cv.text(b.x + one + z(12.0), b.y + z(20.6), "View instructions", MEDIUM, 13.0 * k, t.fg); a.hits.push((b, Hit::Sheet(VIEW))); }
    }
    fn click(&mut self, a: &mut App, part: u32, _n: u8) -> bool { if part != VIEW { return true; } self.view(a); false }
    fn key(&mut self, a: &mut App, e: &KeyEvent, _m: ModifiersState) -> bool { match &e.logical_key { Key::Named(NamedKey::Escape) => false, Key::Named(NamedKey::Tab) => { self.ring = true; true } Key::Named(NamedKey::Enter | NamedKey::Space) => { self.view(a); false } Key::Named(NamedKey::ArrowDown) => { self.wheel(a, -40); true } Key::Named(NamedKey::ArrowUp) => { self.wheel(a, 40); true } _ => true } }
    fn cursor(&self, _a: &App, part: u32) -> u8 { if part == VIEW { 0 } else { 2 } }
    fn wheel(&mut self, _a: &mut App, by: i32) { self.top = (self.top - by).clamp(0, self.tall); }
    /// The lists may still be on their way.
    fn tick(&mut self, a: &mut App, now: Instant) -> Option<Instant> { a.skill_find(&self.chat, &self.what).is_none().then(|| { a.top = true; now + Duration::from_millis(60) }) }
}
impl Card { fn view(&self, a: &mut App) { let Some(Some(f)) = a.skill_find(&self.chat, &self.what) else { return }; let p = st(&f, "path"); if p.is_empty() { return; } if !std::path::Path::new(p).is_file() { return a.say("Couldn’t read this file"); } a.open_beside(&self.chat, p, 0); } }
