//! Pictures of a chat, big: zoom, move, turn, flip, and go from one to the next.
use crate::app::App;
use crate::font::REGULAR;
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::pics::{bytes, decode, Pic};
use crate::sheet::{Pen, Sheet};
use crate::theme::mix;
use crate::app::Hit;
use std::rc::Rc;
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

const OUT: u32 = 10; const IN: u32 = 11; const FIT: u32 = 12; const LEFT: u32 = 13; const RIGHT: u32 = 14; const FLIP: u32 = 15; const EDIT: u32 = 16; const PREV: u32 = 17; const NEXT: u32 = 18; const SHUT: u32 = 19; const PIC: u32 = 2;

/// `s`: how big it is next to how it fits; `x`, `y`: how far from the middle; `turn`: quarters to the right.
pub struct Viewer { chat: String, list: Vec<String>, at: usize, pic: Option<Rc<Pic>>, turned: Option<Rc<Pic>>, small: Option<(i32, i32, Rc<Pic>)>, s: f32, x: f32, y: f32, turn: u8, flip: bool, drag: Option<(f32, f32)>, room: (f32, f32), k: f32, over: bool, bad: bool, draft: bool }
impl Viewer {
    pub fn new(chat: &str, list: Vec<String>, at: usize) -> Viewer { let mut v = Viewer { chat: chat.into(), list, at, pic: None, turned: None, small: None, s: 1.0, x: 0.0, y: 0.0, turn: 0, flip: false, drag: None, room: (1.0, 1.0), k: 1.0, over: false, bad: false, draft: false }; v.load(); v }
    /// It hasn't been sent yet, so it can be drawn on.
    pub fn draft(mut self) -> Viewer { self.draft = true; self }
    fn load(&mut self) { let p = &self.list[self.at]; let b = if p.starts_with("data:") { bytes(p) } else { std::fs::read(p).ok() }; self.pic = b.and_then(|b| decode(&b)).map(Rc::new); self.bad = self.pic.is_none(); (self.turn, self.flip) = (0, false); self.shape(); }
    fn shape(&mut self) { self.turned = self.pic.as_ref().map(|p| if self.turn == 0 && !self.flip { p.clone() } else { Rc::new(p.turned(self.turn, self.flip)) }); self.small = None; self.fit(); }
    fn fit(&mut self) { (self.s, self.x, self.y) = (1.0, 0.0, 0.0); }
    fn go(&mut self, by: i32) { let n = self.list.len() as i32; self.at = (self.at as i32 + by).rem_euclid(n) as usize; self.load(); }
    /// How many dots of the screen one of the picture takes at 100 %. As the original has it, that is as it fits.
    fn base(&self) -> f32 { let Some(p) = &self.turned else { return 1.0 }; (self.room.0 / p.w as f32).min(self.room.1 / p.h as f32).min(self.k) }
    fn zoom(&mut self, s: f32, px: f32, py: f32) { let s = s.clamp(0.1, 20.0); let r = s / self.s; self.x = px - r * (px - self.x); self.y = py - r * (py - self.y); self.s = s; }
    fn from_middle(&self, a: &App) -> (f32, f32) { let m = a.pointer(); (m.0 as f32 - a.size.0 as f32 / 2.0, m.1 as f32 - a.size.1 as f32 / 2.0) }
    fn does(&mut self, part: u32) -> bool {
        match part { OUT => self.zoom(self.s / 1.25, 0.0, 0.0), IN => self.zoom(self.s * 1.25, 0.0, 0.0), FIT => self.fit(), LEFT => { self.turn = (self.turn + 3) % 4; self.shape(); } RIGHT => { self.turn = (self.turn + 1) % 4; self.shape(); }
            FLIP => { self.flip = !self.flip; let was = (self.s, self.x, self.y); self.shape(); (self.s, self.x, self.y) = was; } PREV => self.go(-1), NEXT => self.go(1), SHUT => return false, _ => {} } true
    }
}
impl Viewer { fn edit(&mut self, a: &mut App) { if let Some(p) = self.pic.clone() { let s = crate::annotate::Annotate::new(&self.chat, self.list.clone(), self.at, p); a.open_sheet(Box::new(s)); } } }
impl Sheet for Viewer {
    fn holds(&self) -> bool { true }
    fn cursor(&self, _a: &App, p: u32) -> u8 { match p { 0 => 2, PIC => 3, _ => 0 } }
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| (v * k).round() as i32; let (sw, sh) = a.size;
        cv.shade(Rect::new(0, 0, sw, sh), mix(0, t.bg, 0.2), 0.84); a.hits.push((Rect::new(0, 0, sw, sh), Hit::Outside));
        self.k = k; self.room = (sw as f32 * 0.92, sh as f32 * 0.84); let room = Rect::new((sw - self.room.0 as i32) / 2, (sh - self.room.1 as i32) / 2, self.room.0 as i32, self.room.1 as i32);
        if let Some(pic) = self.turned.clone() {
            let f = self.base() * self.s; let (w, h) = ((pic.w as f32 * f).max(1.0), (pic.h as f32 * f).max(1.0)); let (x, y) = (sw as f32 / 2.0 + self.x - w / 2.0, sh as f32 / 2.0 + self.y - h / 2.0); let r = Rect::new(x.round() as i32, y.round() as i32, w.round() as i32, h.round() as i32); let see = r.cut(&room);
            if see.w > 0 && see.h > 0 {
                // Made smaller once, with all its dots in it; made bigger only where it shows.
                let (src, f) = if f < 1.0 { if self.small.as_ref().is_none_or(|s| (s.0, s.1) != (r.w, r.h)) { self.small = Some((r.w, r.h, Rc::new(pic.sized(r.w, r.h, false)))); } (self.small.as_ref().unwrap().2.clone(), 1.0) } else { self.small = None; (pic, f) };
                if see == r { cv.shadow(r, 16.0 * k, 24.0 * k, z(8.0), 0.5); } let q = src.window(f, (r.x - see.x) as f32, (r.y - see.y) as f32, see.w, see.h); cv.picture(see, &q, 16.0 * k, 4.0, 1.0); a.hits.push((see, Hit::Sheet(PIC)));
            }
        } else if self.bad { let l = "Preview unavailable"; let w = cv.width(l, REGULAR, 13.0 * k); cv.text((sw - w) / 2, sh / 2, l, REGULAR, 13.0 * k, 0xdddddd); }
        // The buttons, in groups.
        let pct = format!("{}%", (self.s * 100.0).round()); let place = format!("{}/{}", self.at + 1, self.list.len()); let mut groups: Vec<Vec<(u32, &str)>> = vec![vec![(OUT, "magnifying-glass-minus"), (0, &pct), (IN, "magnifying-glass-plus"), (FIT, "corners-in")], vec![(LEFT, "arrow-counter-clockwise"), (RIGHT, "arrow-clockwise"), (FLIP, "flip-horizontal")]]; if self.draft && self.pic.is_some() { groups.push(vec![(EDIT, "pencil-simple")]); } if self.list.len() > 1 { groups.push(vec![(PREV, "caret-left"), (0, &place), (NEXT, "caret-right")]); } groups.push(vec![(SHUT, "x")]);
        let (b, word) = (z(28.0), z(44.0)); let wide = |g: &Vec<(u32, &str)>| g.iter().map(|x| if x.0 == 0 { word } else { b }).sum::<i32>() + z(2.0) * (g.len() as i32 - 1) + z(4.0); let w = groups.iter().map(wide).sum::<i32>() + z(4.0) * (groups.len() as i32 - 1) + z(8.0); let r = Rect::new((sw - w) / 2, sh - z(16.0) - z(42.0), w, z(42.0)); let rad = 16.0 * k;
        cv.shadow(r, rad, 24.0 * k, z(8.0), 0.33); cv.round(r, rad, t.bg, 1.0, 4.0); cv.frame(r, rad, k, t.border); a.hits.push((r, Hit::Inside)); let mut x = r.x + z(4.0); let ground = mix(t.bg, t.fg, 0.06);
        for g in &groups { let gw = wide(g); let q = Rect::new(x, r.y + z(5.0), gw, z(32.0)); cv.round(q, 11.0 * k, ground, 1.0, 4.0); let mut bx = x + z(2.0);
            for (part, what) in g { if *part == 0 { let s = 11.0 * k; let tw = what.chars().count() as f32 * 0.6 * s; let mut lx = bx as f32 + (word as f32 - tw) / 2.0; let clip = cv.clip; for c in what.chars() { cv.letter(lx.round() as i32, q.y + z(19.8), c, false, false, s, t.muted, clip); lx += 0.6 * s; } bx += word; } else { let c = Rect::new(bx, q.y + z(2.0), b, b); let hot = p.on(*part); if hot { cv.round(c, 10.0 * k, t.hover, 1.0, 4.0); } cv.icon(c.x as f32 + b as f32 / 2.0, c.y as f32 + b as f32 / 2.0, icon(what), 15.0 * k, if hot { t.fg } else { t.muted }, false); a.hits.push((c, Hit::Sheet(*part))); bx += b; } bx += z(2.0); }
            x += gw + z(4.0); }
    }
    fn click(&mut self, a: &mut App, part: u32, n: u8) -> bool {
        if part == PIC { if n == 2 { let (x, y) = self.from_middle(a); if self.s > 1.01 { self.fit(); } else { self.zoom(2.0, x, y); } } else { let m = a.pointer(); self.drag = Some((m.0 as f32 - self.x, m.1 as f32 - self.y)); a.drag_ask(PIC); } a.all = true; return true; }
        a.all = true; if part == EDIT { self.edit(a); return true; } self.does(part)
    }
    fn drag(&mut self, a: &mut App, _part: u32) { if let Some(d) = self.drag { let m = a.pointer(); (self.x, self.y) = (m.0 as f32 - d.0, m.1 as f32 - d.1); a.all = true; } }
    fn glides(&self) -> bool { false }
    fn wheel(&mut self, a: &mut App, by: i32) { let (x, y) = self.from_middle(a); self.zoom(self.s * (by as f32 / self.k * 0.0025).exp(), x, y); a.all = true; }
    fn key(&mut self, a: &mut App, e: &KeyEvent, m: ModifiersState) -> bool {
        a.all = true; match &e.logical_key { Key::Named(NamedKey::Escape) => return false, Key::Named(NamedKey::ArrowLeft) if self.list.len() > 1 => self.go(-1), Key::Named(NamedKey::ArrowRight) if self.list.len() > 1 => self.go(1),
            Key::Character(c) if !m.control_key() && !m.alt_key() => { let part = match c.as_str() { "+" | "=" => IN, "-" => OUT, "0" => FIT, "r" => RIGHT, "R" => LEFT, "f" | "F" => FLIP, "e" if self.draft => { self.edit(a); return true; } _ => 0 }; self.does(part); } _ => {} } true
    }
    fn tip(&self, _a: &App, part: u32) -> Option<String> { Some(match part { OUT => "Zoom out (−)", IN => "Zoom in (+)", FIT => "Fit to screen (0)", LEFT => "Rotate left (Shift+R)", RIGHT => "Rotate right (R)", FLIP => "Flip (F)", EDIT => "Annotate (E)", PREV => "Previous image (←)", NEXT => "Next image (→)", SHUT => "Close (Esc)", _ => return None }.into()) }
    fn over(&self) -> bool { self.over }
}
#[cfg(test)] mod tests { use super::*;
    #[test] fn turns() { let p = Pic { w: 2, h: 1, px: vec![1, 1, 1, 255, 2, 2, 2, 255] }; let f = |p: &Pic| p.px.iter().step_by(4).copied().collect::<Vec<_>>(); let q = p.turned(1, false); assert_eq!((q.w, q.h, f(&q)), (1, 2, vec![1, 2])); assert_eq!(f(&p.turned(2, false)), [2, 1]); assert_eq!(f(&p.turned(3, false)), [2, 1]); assert_eq!(f(&p.turned(0, true)), [2, 1]); assert_eq!(f(&p.turned(1, true)), [2, 1]);
        let w = p.window(2.0, 0.0, 0.0, 4, 2); assert_eq!((w.w, w.h, f(&w)[0], f(&w)[3]), (4, 2, 1, 2)); }
}
