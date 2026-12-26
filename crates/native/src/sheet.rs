//! What opens over the whole window: the task manager and its like. One at a time, each in a file of its own.
use crate::app::{App, Field, Hit, SEARCH};
use crate::font::{MEDIUM, REGULAR};
use crate::paint::{Canvas, Rect};
use crate::theme::{mix, Theme};
use crate::{tell, Ev};
use serde_json::Value;
use std::time::Instant;
use winit::event::{KeyEvent, MouseButton};
use winit::keyboard::ModifiersState;

/// Its parts are numbered as it likes; 0 is its ground, where a click does nothing. A click beside it closes it.
pub trait Sheet {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas);
    /// These two answer whether it stays open.
    fn click(&mut self, a: &mut App, part: u32, n: u8) -> bool;
    fn key(&mut self, a: &mut App, e: &KeyEvent, m: ModifiersState) -> bool;
    fn text(&mut self, _a: &mut App, _t: &str) {}
    /// Whether that goes to it even while no field has the keyboard.
    fn wakes(&self, _t: &str) -> bool { false }
    /// The field that is typed in: the mouse marks in it.
    fn typing(&mut self) -> Option<&mut Field> { None }
    /// A list is open, or a shortcut is being asked for: Enter is for that, not for the field.
    fn listing(&self) -> bool { false }
    /// The right button on a part.
    fn right(&mut self, _a: &mut App, _part: u32, _at: (i32, i32)) {}
    /// What its menu or its question said (`Act::Sheet`), and whether it stays open.
    fn did(&mut self, _a: &mut App, _what: &str) -> bool { true }
    /// It is the list of models of this chat.
    fn picks(&self, _chat: &str) -> bool { false }
    /// Its one field looks through the list: what is typed goes there, whatever was clicked in it.
    fn searching(&self) -> bool { false }
    /// Whether it shows how full this chat is.
    fn weighs(&self, _: &str, _: &str) -> bool { false }
    fn hover(&mut self, _a: &mut App, _part: u32) {}
    /// The mouse went on over the same part. True: that is to be seen.
    fn roams(&mut self, _a: &mut App, _part: u32) -> bool { false }
    fn wheel(&mut self, _a: &mut App, _by: i32) {}
    /// The wheel scrolls it: that is made smooth.
    fn glides(&self) -> bool { true }
    /// What is dragged in it is held in the hand.
    fn holds(&self) -> bool { false }
    /// The pointer over a part: 0 a hand, 1 for text, 2 an arrow, 3 to take hold of, 4 a cross.
    fn cursor(&self, _a: &App, part: u32) -> u8 { if part == 0 { 2 } else { 0 } }
    /// Something it asked for with `ask`.
    fn told(&mut self, _a: &mut App, _what: &str, _v: Value) {}
    /// When it wants to be called again.
    fn tick(&mut self, _a: &mut App, _now: Instant) -> Option<Instant> { None }
    /// It wants every key as it is, shortcuts too.
    #[cfg(test)] fn does(&mut self, _a: &mut App, _what: &'static str, _v: &str) -> bool { true }
    /// It is done, and closes.
    fn over(&self) -> bool { false }
    fn grabs(&self) -> bool { false }
    fn mods(&mut self, _a: &mut App, _m: ModifiersState) {}
    /// The mouse moved with a part held (after `drag_ask`).
    fn drag(&mut self, _a: &mut App, _part: u32) {}
    /// It was let go.
    fn dropped(&mut self, _a: &mut App, _part: u32) {}
    fn tip(&self, _a: &App, _part: u32) -> Option<String> { None }
    /// Files it has read are other ones now.
    fn anew(&mut self) {}
}
/// Work that takes time, on a thread of its own. The answer comes to `told`.
pub fn ask(what: &'static str, f: impl FnOnce() -> Value + Send + 'static) { std::thread::spawn(move || tell(Ev::Sheet(what, f()))); }

impl App {
    pub fn open_sheet(&mut self, s: Box<dyn Sheet>) { self.menu = None; self.dialog = None; self.untip(); self.sheet = Some(s); self.all = true; }
    /// Let the open one do something; it closes when that says so.
    pub fn sheet(&mut self, f: impl FnOnce(&mut dyn Sheet, &mut App) -> bool) -> bool {
        let Some(mut s) = self.sheet.take() else { return false };
        if f(&mut *s, self) && self.sheet.is_none() { self.sheet = Some(s); }
        self.all = true;
        true
    }
    pub fn sheet_tick(&mut self, now: Instant) -> Option<Instant> {
        let mut s = self.sheet.take()?;
        let next = s.tick(self, now);
        if self.sheet.is_none() { self.sheet = Some(s); }
        next
    }
    pub fn sheet_press(&mut self, h: Hit, b: MouseButton) {
        let (n, at) = self.pressed();
        match (h, b) {
            (Hit::Outside, _) => { self.sheet = None; self.all = true; }
            (Hit::Sheet(p), MouseButton::Left) => { self.soft = true; self.sheet(|s, a| s.click(a, p, n)); }
            (Hit::Sheet(p), MouseButton::Right) => { self.sheet(|s, a| { s.right(a, p, at); true }); }
            _ => {}
        }
    }
}

// ── What they share ──
/// What it is painted with: measures at the window's scale, and which part the pointer is on.
pub struct Pen { pub t: Theme, pub k: f32, pub hover: Option<u32> }
impl Pen {
    pub fn of(a: &App) -> Pen { Pen { t: a.theme.clone(), k: a.scale, hover: if let Hit::Sheet(p) = a.hover { Some(p) } else { None } } }
    pub fn z(&self, v: f32) -> i32 { (v * self.k).round() as i32 }
    /// The same colours and measures for the components of tv-ui.
    pub fn look(&self) -> tv_ui::Look { tv_ui::Look::new(self.t.clone(), self.k) }
    pub fn one(&self) -> i32 { self.z(1.0).max(1) }
    pub fn on(&self, part: u32) -> bool { self.hover == Some(part) }
    /// The window goes dim and blurred, and a box as big as fits, up to `w` × `h`, stands on it.
    pub fn page(&self, a: &mut App, cv: &mut Canvas, w: f32, h: f32, pad: f32) -> Rect { self.below(a, cv, w, h, pad, pad) }
    /// The same, with `top` free above it.
    pub fn below(&self, a: &mut App, cv: &mut Canvas, w: f32, h: f32, pad: f32, top: f32) -> Rect {
        let (sw, sh) = a.size;
        cv.frost(0.5); let top = self.z(top); let room = sh - top - self.z(pad);
        let (w, h) = (self.z(w).min(sw - 2 * self.z(pad)).max(1), self.z(h).min(room).max(1));
        let r = Rect::new((sw - w) / 2, top + (room - h) / 2, w, h);
        a.hits.push((Rect::new(0, 0, sw, sh), Hit::Outside)); a.hits.push((r, Hit::Sheet(0)));
        
        cv.round(r, 19.0 * self.k, self.t.bg, 1.0, 4.0);
        r
    }
    pub fn edge(&self, cv: &mut Canvas, r: Rect) { cv.frame(r, 19.0 * self.k, self.k, mix(self.t.bg, self.t.fg, 0.14)); }
    /// A square button with an icon.
    pub fn button(&self, a: &mut App, cv: &mut Canvas, b: Rect, icon: u32, part: u32, bad: bool) {
        let (t, hot) = (&self.t, self.on(part));
        if hot { cv.round(b, 10.0 * self.k, if bad { mix(t.hover, t.error, 0.14) } else { t.hover }, 1.0, 4.0); }
        cv.icon(b.x as f32 + b.w as f32 / 2.0, b.y as f32 + b.h as f32 / 2.0, icon, 15.0 * self.k, if hot && bad { t.error } else if hot { t.fg } else { t.muted }, false);
        a.hits.push((b.cut(&cv.clip), Hit::Sheet(part)));
    }
    /// A button with a word and a frame. Returns how wide it is; `right`: where it ends.
    pub fn word(&self, a: &mut App, cv: &mut Canvas, right: i32, y: i32, label: &str, part: u32) -> i32 {
        let w = cv.width(label, MEDIUM, 13.0 * self.k) + self.z(22.0);
        let b = Rect::new(right - w, y, w, self.z(24.0));
        if self.on(part) { cv.round(b, 16.0 * self.k, self.t.hover, 1.0, 4.0); }
        cv.frame(b, 16.0 * self.k, self.k, self.t.border);
        cv.text(b.x + self.z(11.0), b.y + self.z(16.6), label, MEDIUM, 13.0 * self.k, self.t.fg);
        a.hits.push((b, Hit::Sheet(part)));
        w
    }
    /// A field to search in: the one that is typed in, until one clicks elsewhere.
    pub fn search(&self, a: &mut App, cv: &mut Canvas, r: Rect, f: &Field, hint: &str, part: u32) {
        let (t, k) = (&self.t, self.k);
        let on = !f.off.get(); entry(cv, r, t, k, 16.0, on, self.on(part));
        cv.icon(r.x as f32 + 17.0 * k, r.y as f32 + r.h as f32 / 2.0, SEARCH, 14.0 * k, t.dim, false);
        let (x, w, base) = (r.x + self.z(32.0), r.w - self.z(42.0), r.y + r.h / 2 + self.z(3.9));
        if f.text.is_empty() { let was = cv.clip; cv.clip = Rect::new(x, r.y, w, r.h).cut(&was); cv.text(x, base, hint, REGULAR, 13.0 * k, t.dim); cv.clip = was; }
        crate::view::field(cv, f, x, base, w, 13.0 * k, t, k);
        a.hits.push((r, Hit::Sheet(part)));
    }
    /// A choice of a few, one of them on: words, or icons. Returns how wide it is.
    pub fn choice(&self, a: &mut App, cv: &mut Canvas, x: i32, y: i32, l: &[(&str, u32, u32, bool)]) -> i32 {
        let (t, k, z) = (&self.t, self.k, |v| self.z(v));
        let wide: Vec<i32> = l.iter().map(|i| if i.1 != 0 { z(30.0) } else { cv.width(i.0, MEDIUM, 12.5 * k) + z(20.0) }).collect();
        let all = Rect::new(x, y, wide.iter().sum::<i32>() + z(2.0) * (l.len() as i32 - 1) + 2 * z(3.0), z(32.0));
        cv.frame(all, 16.0 * k, k, t.border);
        let mut x = x + z(3.0);
        for ((label, icon, part, on), w) in l.iter().zip(wide) {
            let b = Rect::new(x, y + z(3.0), w, z(26.0));
            if *on { cv.round(b, 11.0 * k, t.hover, 1.0, 4.0); }
            let c = if *on || self.on(*part) { t.fg } else { t.muted };
            if *icon != 0 { cv.icon(b.x as f32 + w as f32 / 2.0, b.y as f32 + 13.0 * k, *icon, 15.0 * k, c, false); } else { cv.text(b.x + z(10.0), b.y + z(17.4), label, MEDIUM, 12.5 * k, c); }
            a.hits.push((b, Hit::Sheet(*part))); x += w + z(2.0);
        }
        all.w
    }
    /// Text that ends at `right`.
    pub fn end(&self, cv: &mut Canvas, right: i32, base: i32, l: &str, weight: usize, size: f32, c: crate::theme::Rgb) { let w = cv.width(l, weight, size * self.k); cv.text(right - w, base, l, weight, size * self.k, c); }
    /// The handle beside a list that is longer than its place.
    pub fn bar(&self, cv: &mut Canvas, r: Rect, top: i32, tall: i32) { cv.bar(r, top, tall, self.k, self.t.fg); }
}

/// What one types in, everywhere. `rad`: in points.
pub fn entry(cv: &mut Canvas, r: Rect, t: &crate::theme::Theme, k: f32, rad: f32, focus: bool, hot: bool) { tv_ui::look::entry(cv, r, t, k, rad, focus, hot as u8 as f32, false); }
