//! The ready components. Each is one line in a view, takes what it changes, and says whether it did.
use crate::field::Field;
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::look::{State, Tone};
use crate::paint::{Canvas, Rect};
use crate::pic::Pic;
use crate::theme::{mix, Rgb};
use crate::ui::{CursorIcon, Id, Item, Ui};
use crate::wrap::wrap;
use std::hash::Hash;
use std::time::Duration;
use winit::keyboard::{Key, NamedKey};

/// How a field looks and what it does with what is in it.
#[derive(Default, Clone)] pub struct Entry<'a> { hint: &'a str, icon: &'a str, secret: bool, bad: bool, mono: bool, clear: bool }
impl<'a> Entry<'a> {
    /// What stands there while it is empty.
    pub fn hint(hint: &'a str) -> Entry<'a> { Entry { hint, ..Default::default() } }
    pub fn icon(mut self, name: &'a str) -> Self { self.icon = name; self }
    /// It shows dots, and nothing of it goes to the clipboard.
    pub fn secret(mut self) -> Self { self.secret = true; self }
    /// What is in it can't be used.
    pub fn bad(mut self, bad: bool) -> Self { self.bad = bad; self }
    /// Letters that are all equally wide.
    pub fn mono(mut self) -> Self { self.mono = true; self }
    /// An × empties it.
    pub fn clear(mut self) -> Self { self.clear = true; self }
}

impl<'u, 'c> Ui<'u, 'c> {
    // ---- Text
    /// One line, no longer than there is room; at its middle in a row.
    fn line(&mut self, t: &str, weight: usize, size: f32, c: Rgb, tall: f32) -> Rect { let sz = size * self.look.k; let room = self.room(); let w = self.cv.width(t, weight, sz).min(room); let w = self.natural(w); let h = self.z(tall); let r = self.take(w, h); let base = r.y + h / 2 + (sz * 0.352).round() as i32; self.cv.fit(r.x, base, w + 1, t, weight, sz, c); r }
    pub fn label(&mut self, t: &str) { let c = self.look.t.fg; self.line(t, REGULAR, 13.0, c, 20.0); }
    /// Less important.
    pub fn dim(&mut self, t: &str) { let c = self.look.t.muted; self.line(t, REGULAR, 12.0, c, 18.0); }
    pub fn strong(&mut self, t: &str) { let c = self.look.t.fg; self.line(t, MEDIUM, 13.0, c, 20.0); }
    pub fn heading(&mut self, t: &str) { let c = self.look.t.fg; self.line(t, SEMIBOLD, 15.0, c, 24.0); }
    pub fn title_text(&mut self, t: &str) { let c = self.look.t.fg; self.line(t, SEMIBOLD, 22.0, c, 32.0); }
    pub fn coloured(&mut self, t: &str, c: Rgb) { self.line(t, REGULAR, 13.0, c, 20.0); }
    /// As many lines as it takes.
    pub fn paragraph(&mut self, t: &str) { let c = self.look.t.muted; self.text(t, REGULAR, 13.0, c); }
    pub fn text(&mut self, t: &str, weight: usize, size: f32, c: Rgb) { let sz = size * self.look.k; let room = self.room(); let w = self.natural(room); let one = self.z(size * 1.5); let l = wrap(self.cv.fonts, t, w, weight, sz); let r = self.take(w, one * l.len() as i32); for (i, l) in l.into_iter().enumerate() { let base = r.y + one * i as i32 + one / 2 + (sz * 0.352).round() as i32; self.cv.text(r.x, base, t[l].trim_end(), weight, sz, c); } }
    /// In the terminal's letters, on a ground of its own.
    pub fn code(&mut self, t: &str) {
        let k = self.look.k; let sz = 12.0 * k; let most = t.lines().map(|l| l.chars().count()).max().unwrap_or(0); let n = t.lines().count().max(1) as i32; let one = self.z(18.0); let pad = self.z(if self.in_row() { 6.0 } else { 12.0 }); let up = self.z(if self.in_row() { 2.0 } else { 9.0 });
        let own = (most as f32 * 0.6 * sz).ceil() as i32 + 2 * pad; let room = self.room(); let w = if self.in_row() { own.min(room) } else { room }; let w = self.natural(w); let r = self.take(w, one * n + 2 * up); let (ground, c) = (self.look.well(), self.look.t.fg); self.cv.round(r, 10.0 * k, ground, 1.0, 4.0);
        for (i, l) in t.lines().enumerate() { self.cv.mono(r.x + pad, r.y + up + one * i as i32 + self.z(13.0), w - 2 * pad, l, sz, c); }
    }
    /// Text that is pressed like a link.
    #[track_caller] pub fn link(&mut self, t: &str) -> bool { let id = self.make_id(); let sz = 13.0 * self.look.k; let w = self.cv.width(t, REGULAR, sz); let h = self.z(20.0); let r = self.take(w, h); let a = self.touch(id, r, true); let s = self.state(id, &a); if a.hover { self.cursor(CursorIcon::Pointer); } let c = self.look.t.accent; let base = r.y + h / 2 + self.z(4.6); self.cv.text(r.x, base, t, REGULAR, sz, c); if s.hot > 0.0 { let one = self.look.one(); self.cv.shade(Rect::new(r.x, base + self.z(2.0), w, one), c, s.hot); } if s.focus { self.look.focus_ring(self.cv, r, 4.0); } a.clicked }
    pub fn icon(&mut self, name: &str) { let c = self.look.t.muted; self.icon_in(name, 16.0, c); }
    pub fn icon_in(&mut self, name: &str, points: f32, c: Rgb) { let n = self.z(points); let r = self.take(n, n); self.cv.icon(r.x as f32 + n as f32 / 2.0, r.y as f32 + n as f32 / 2.0, icon(name), n as f32, c, false); }
    /// A picture, as big as fits in so many points, its corners round.
    pub fn image(&mut self, p: &Pic, w: f32, h: f32) { let r = self.take_points(w, h); let k = (r.w as f32 / p.w as f32).min(r.h as f32 / p.h as f32); let (w, h) = (((p.w as f32 * k) as i32).max(1), ((p.h as f32 * k) as i32).max(1)); let r = Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w, h); if self.cv.room().cut(&r).w > 0 { let s = p.sized(w, h, false); let rad = 8.0 * self.look.k; self.cv.picture(r, &s, rad, 4.0, 1.0); } }
    fn take_points(&mut self, w: f32, h: f32) -> Rect { let (w, h) = (self.z(w), self.z(h)); let w = self.natural(w); self.take(w, h) }
    pub fn divider(&mut self) { let one = self.look.one(); let c = self.look.t.line; if self.in_row() { let h = self.z(20.0); let r = self.take(one, h); self.cv.fill(r, c); } else { let w = self.room(); let r = self.take(w, one); self.cv.fill(r, c); } }

    // ---- Buttons
    #[track_caller] pub fn button(&mut self, t: &str) -> bool { self.button_as(t, "", Tone::Plain) }
    /// The one the view is about.
    #[track_caller] pub fn primary(&mut self, t: &str) -> bool { self.button_as(t, "", Tone::Primary) }
    /// It takes something away.
    #[track_caller] pub fn danger(&mut self, t: &str) -> bool { self.button_as(t, "", Tone::Danger) }
    /// Only an icon. Say what it does with `tip`.
    #[track_caller] pub fn icon_button(&mut self, name: &str) -> bool { self.button_as("", name, Tone::Ghost) }
    #[track_caller] pub fn button_as(&mut self, t: &str, icon: &str, tone: Tone) -> bool { let id = self.make_id(); let w = self.look.button_width(self.cv, t, icon); let w = self.natural(w); let h = self.z(32.0); let r = self.take(w, h); let a = self.touch(id, r, true); let s = self.state(id, &a); self.look.button(self.cv, r, t, icon, tone, s); a.clicked }
    /// A button that opens a menu; which of the lines was chosen.
    #[track_caller] pub fn menu(&mut self, t: &str, icon: &str, items: &[Item]) -> Option<usize> { let id = self.make_id(); let w = self.look.button_width(self.cv, t, icon); let w = self.natural(w); let h = self.z(32.0); let r = self.take(w, h); let a = self.touch(id, r, true); if a.pressed > 0 || a.clicked && a.focus && !a.held { self.pop(id, r, None); } let mut s = self.state(id, &a); s.held |= self.popped(id); if s.held { s.hot = 1.0; } let tone = if t.is_empty() { Tone::Ghost } else { Tone::Plain }; self.look.button(self.cv, r, t, icon, tone, s); self.pick(id, Some(r), items, None) }

    // ---- Things that are on or off
    /// On its own, without words.
    #[track_caller] pub fn switch_only(&mut self, on: &mut bool) -> bool { let id = self.make_id(); let (w, h) = (self.z(36.0), self.z(20.0)); let r = self.take(w, h); self.switch_at(id, r, r, on) }
    fn switch_at(&mut self, id: Id, at: Rect, r: Rect, on: &mut bool) -> bool { let a = self.touch(id, at, true); if a.clicked { *on = !*on; } let s = self.state(id, &a); let v = self.glide(id ^ 1, *on, 0.15); let ground = self.ground(); self.look.switch(self.cv, r.x, r.y, v, if s.off { 0.55 } else { 0.0 }, ground); if s.focus { self.look.focus_ring(self.cv, r, 10.0); } a.clicked }
    /// A line of settings: words at the left, the switch at the right; one can press anywhere on it.
    #[track_caller] pub fn switch(&mut self, t: &str, on: &mut bool) -> bool { let id = self.make_id(); let room = self.room(); let w = self.natural(room); let h = self.z(28.0); let r = self.take(w, h); let k = self.look.k; let c = if self.is_off() { self.look.t.dim } else { self.look.t.fg }; self.cv.fit(r.x, r.y + h / 2 + self.look.z(4.6), w - self.look.z(48.0), t, REGULAR, 13.0 * k, c); let q = Rect::new(r.x + w - self.z(36.0), r.y + self.z(4.0), self.z(36.0), self.z(20.0)); self.switch_at(id, r, q, on) }
    #[track_caller] pub fn checkbox(&mut self, t: &str, on: &mut bool) -> bool { let id = self.make_id(); let hit = self.tick(id, t, *on, false); if hit { *on = !*on; } hit }
    /// One of several: it is on while `now` is `this`.
    #[track_caller] pub fn radio<T: PartialEq>(&mut self, t: &str, now: &mut T, this: T) -> bool { let id = self.make_id(); let hit = self.tick(id, t, *now == this, true) && *now != this; if hit { *now = this; } hit }
    fn tick(&mut self, id: Id, t: &str, on: bool, round: bool) -> bool { let k = self.look.k; let w = self.cv.width(t, REGULAR, 13.0 * k) + self.z(26.0); let h = self.z(22.0); let r = self.take(w, h); let a = self.touch(id, r, true); let s = self.state(id, &a); let v = self.glide(id ^ 1, on != a.clicked, 0.12); let q = Rect::new(r.x, r.y + self.z(3.0), self.z(16.0), self.z(16.0)); self.look.check(self.cv, q, v, round, s); let c = if s.off { self.look.t.dim } else { self.look.t.fg }; let base = r.y + h / 2 + self.z(4.6); self.cv.text(r.x + self.look.z(24.0), base, t, REGULAR, 13.0 * k, c); a.clicked }

    // ---- One of many
    /// `now` goes from `from` to `to` in steps. The arrows move it too.
    #[track_caller] pub fn slider(&mut self, now: &mut f32, from: f32, to: f32, step: f32) -> bool {
        let id = self.make_id(); let w = self.z(110.0); let w = self.natural(w); let h = self.z(20.0); let r = self.take(w, h); let a = self.touch(id, r, true); let s = self.state(id, &a); let was = *now; let n = self.z(16.0);
        if a.held { let x = (self.mouse().0 - r.x - n / 2) as f32 / (w - n).max(1) as f32; *now = from + (to - from) * x.clamp(0.0, 1.0); }
        if a.focus && self.here() { if let Some(key) = self.key() { let one = if step > 0.0 { step } else { (to - from) / 100.0 }; match key.0 { Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowDown) => *now -= one, Key::Named(NamedKey::ArrowRight | NamedKey::ArrowUp) => *now += one, Key::Named(NamedKey::Home) => *now = from, Key::Named(NamedKey::End) => *now = to, _ => self.unkey(key) } } }
        if *now != was { if step > 0.0 { *now = from + ((*now - from) / step).round() * step; } *now = now.clamp(from.min(to), from.max(to)); } let ground = self.ground(); self.look.slider(self.cv, r, (*now - from) / (to - from), s, ground); *now != was
    }
    /// A list that drops down.
    #[track_caller] pub fn select(&mut self, now: &mut usize, of: &[&str]) -> bool {
        let id = self.make_id(); let w = self.z(200.0); let w = self.natural(w); let h = self.z(32.0); let r = self.take(w, h); let a = self.touch(id, r, true); let s = self.state(id, &a); if a.pressed > 0 || a.clicked && a.focus && !a.held { let n = *now; self.pop(id, r, Some(n)); }
        if a.focus && self.here() { if let Some(key) = self.key() { match key.0 { Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp) => { let n = *now; self.pop(id, r, Some(n)); } _ => self.unkey(key) } } }
        let items: Vec<Item> = if self.popped(id) { of.iter().map(|t| Item::new(t)).collect() } else { vec![] }; let was = *now; if let Some(n) = self.pick(id, Some(r), &items, Some(was)) { *now = n; } let open = self.popped(id); self.look.select(self.cv, r, of.get(*now).copied().unwrap_or(""), 0, open, s); *now != was
    }
    /// A few choices side by side, one of them chosen.
    #[track_caller] pub fn segmented(&mut self, now: &mut usize, of: &[&str]) -> bool {
        let id = self.make_id(); let k = self.look.k; let ws: Vec<i32> = of.iter().map(|t| self.cv.width(t, MEDIUM, 12.5 * k) + (24.0 * k) as i32).collect(); let pad = self.z(2.0); let h = self.z(32.0); let all = ws.iter().sum::<i32>() + 2 * pad; let r = self.take(all, h); let was = *now; let t = self.look.t.clone(); let well = self.look.well(); self.cv.round(r, 16.0 * k, well, 1.0, 4.0);
        let mut x = r.x + pad; let mut l = vec![]; for (i, w) in ws.iter().enumerate() { let q = Rect::new(x, r.y + pad, *w, h - 2 * pad); let a = self.touch(id ^ (i as u64 + 1) << 8, q, true); if a.clicked { *now = i; } let s = self.state(id ^ (i as u64 + 1) << 8, &a); l.push((q, s)); x += w; }
        if let Some(q) = l.get(*now).map(|q| q.0) { let a = self.slide(id, (q.x - r.x) as f32, 0.18); let w = self.slide(id ^ 2, q.w as f32, 0.18); self.cv.round(Rect::new(r.x + a.round() as i32, q.y, w.round() as i32, q.h), 14.0 * k, t.active, 1.0, 4.0); }
        for (i, (q, s)) in l.iter().enumerate() { let c = if s.off { t.dim } else if i == *now { t.fg } else { mix(t.muted, t.fg, s.hot) }; let base = q.y + q.h / 2 + self.z(4.4); self.cv.text(q.x + self.look.z(12.0), base, of[i], MEDIUM, 12.5 * k, c); if s.focus { self.look.focus_ring(self.cv, *q, 14.0); } } *now != was
    }
    /// Names of pages in a line, the one that shows underlined.
    #[track_caller] pub fn tabs(&mut self, now: &mut usize, of: &[&str]) -> bool {
        let id = self.make_id(); let k = self.look.k; let h = self.z(34.0); let room = self.room(); let r = self.take(room, h); let was = *now; let t = self.look.t.clone(); let one = self.look.one(); self.cv.fill(Rect::new(r.x, r.y + h - one, r.w, one), t.line); let mut x = r.x; let mut at = None;
        for (i, name) in of.iter().enumerate() { let w = self.cv.width(name, MEDIUM, 13.0 * k); let q = Rect::new(x, r.y, w + self.z(16.0), h); let me = id ^ (i as u64 + 1) << 8; let a = self.touch(me, q, true); if a.clicked { *now = i; } let s = self.state(me, &a); if i == *now { at = Some((q.x + self.z(8.0), w)); } let base = r.y + h / 2 + self.z(3.6); self.cv.text(q.x + self.look.z(8.0), base, name, MEDIUM, 13.0 * k, if i == *now { t.fg } else { mix(t.muted, t.fg, s.hot) }); if s.focus { let f = q.inset(self.z(3.0)); self.look.focus_ring(self.cv, f, 6.0); } x += q.w; }
        if let Some((a, w)) = at { let a = self.slide(id, (a - r.x) as f32, 0.18); let w = self.slide(id ^ 2, w as f32, 0.18); let n = self.z(2.0); self.cv.round(Rect::new(r.x + a.round() as i32, r.y + h - n, w.round() as i32, n), n as f32 / 2.0, t.accent, 1.0, 2.0); } *now != was
    }
    /// A line of a list or a sidebar: an icon, words, and a few more at the right. True: it was pressed.
    #[track_caller] pub fn item(&mut self, icon_name: &str, t: &str, more: &str, chosen: bool) -> bool {
        let id = self.make_id(); let k = self.look.k; let room = self.room(); let w = self.natural(room); let h = self.z(30.0); let r = self.take(w, h); let a = self.touch(id, r, true); let s = self.state(id, &a); let th = self.look.t.clone(); if chosen { self.cv.round(r, 10.0 * k, th.active, 1.0, 4.0); } else if s.hot > 0.0 { self.cv.round(r, 10.0 * k, th.hover, s.hot, 4.0); } if s.focus { let q = r.inset(self.z(2.0)); self.look.focus_ring(self.cv, q, 8.0); }
        let c = if s.off { th.dim } else if chosen { th.fg } else { mix(th.muted, th.fg, s.hot) }; let mut x = r.x + self.z(10.0); let base = r.y + h / 2 + self.z(4.6); if !icon_name.is_empty() { self.cv.icon(x as f32 + 7.5 * k, r.y as f32 + h as f32 / 2.0, icon(icon_name), 15.0 * k, c, false); x += self.z(24.0); }
        let n = if more.is_empty() { 0 } else { self.cv.width(more, REGULAR, 11.5 * k) }; let end = r.x + w - self.z(10.0); if n > 0 { self.cv.text(end - n, base, more, REGULAR, 11.5 * k, th.dim); } self.cv.fit(x, base, end - n - self.look.z(if n > 0 { 8.0 } else { 0.0 }) - x, t, REGULAR, 13.0 * k, c); a.clicked
    }

    // ---- What one types in
    #[track_caller] pub fn input(&mut self, text: &mut String, hint: &str) -> bool { self.entry(text, Entry::hint(hint)) }
    #[track_caller] pub fn password(&mut self, text: &mut String, hint: &str) -> bool { self.entry(text, Entry::hint(hint).secret()) }
    #[track_caller] pub fn search(&mut self, text: &mut String, hint: &str) -> bool { self.entry(text, Entry::hint(hint).icon("magnifying-glass").clear()) }
    /// A number with a plus and a minus beside it.
    #[track_caller] pub fn number(&mut self, now: &mut f64, from: f64, to: f64, step: f64) -> bool {
        let id = self.make_id(); let was = *now; let k = self.look.k; let w = self.z(110.0); let w = self.natural(w); let h = self.z(32.0); let r = self.take(w, h); let well = self.look.well(); let one = self.z(28.0); let t = self.look.t.clone(); self.cv.round(r, 16.0 * k, well, 1.0, 4.0); let edge = mix(t.bg, t.fg, 0.14); self.cv.frame(r, 16.0 * k, k, edge);
        for (i, (x, name)) in [(r.x + self.z(2.0), "minus"), (r.x + w - one - self.z(2.0), "plus")].into_iter().enumerate() { let q = Rect::new(x, r.y + (h - one) / 2, one, one); let me = id ^ (i as u64 + 1); let a = self.touch(me, q, true); let s = self.state(me, &a); if a.clicked { *now += if i == 0 { -step } else { step }; } if s.hot > 0.0 { self.cv.round(q, 14.0 * k, t.hover, s.hot, 4.0); } if s.focus { self.look.focus_ring(self.cv, q.inset(self.look.z(2.0)), 12.0); } let c = mix(t.muted, t.fg, s.hot); self.cv.icon(q.x as f32 + one as f32 / 2.0, q.y as f32 + one as f32 / 2.0, icon(name), 13.0 * k, c, false); }
        if *now != was { *now = ((*now / step).round() * step).clamp(from, to); } let places = (0..4).find(|n| { let v = step * 10f64.powi(*n); (v - v.round()).abs() < 1e-9 }).unwrap_or(4) as usize; let s = format!("{:.places$}", *now); let n = self.cv.width(&s, REGULAR, 13.0 * k); let base = r.y + h / 2 + self.z(4.6); self.cv.text(r.x + (w - n) / 2, base, &s, REGULAR, 13.0 * k, t.fg); *now != was
    }
    /// True when what is in it has changed; `entered` tells of the Enter key.
    #[track_caller] pub fn entry(&mut self, text: &mut String, how: Entry) -> bool {
        let id = self.make_id(); let k = self.look.k; let room = self.room(); let w = if self.in_row() { self.z(200.0).min(room) } else { room }; let w = self.natural(w); let h = self.z(32.0); let r = self.take(w, h); let clear = how.clear && !text.is_empty(); let xr = Rect::new(r.x + w - self.z(28.0), r.y + self.z(4.0), self.z(24.0), self.z(24.0)); let xi = id ^ 9; let mut gone = false; if clear { let a = self.touch(xi, xr, false); gone = a.clicked; let c = if a.hover { self.look.t.fg } else { self.look.t.muted }; self.cv.icon(xr.x as f32 + 12.0 * k, xr.y as f32 + 12.0 * k, icon("x"), 12.0 * k, c, false); }
        let a = self.touch_text(id, r, true); let mut s = self.state(id, &a); s.focus = a.focus && !s.off; self.look.field_box(self.cv, r, s, how.bad); if gone { self.focus(id); }
        let left = self.z(if how.icon.is_empty() { 13.0 } else { 34.0 }); if !how.icon.is_empty() { let c = self.look.t.muted; self.cv.icon(r.x as f32 + 20.0 * k, r.y as f32 + 16.0 * k, icon(how.icon), 14.0 * k, c, false); }
        let (x, iw) = (r.x + left, w - left - self.z(if clear { 30.0 } else { 13.0 })); let sz = 13.0 * k; let step = if how.mono { 0.6 * sz } else { 0.0 }; let base = r.y + h / 2 + self.z(4.6); let mut f = self.field(id, text); f.hush.set(how.secret); f.once = how.secret; if gone { f = Field::new("", false); }
        if a.hover || a.held { self.cursor(CursorIcon::Text); } let before = f.text.clone(); let mut done = false;
        if a.pressed > 0 || a.held { let mx = self.mouse().0; let hush = how.secret; let fonts = &mut *self.cv.fonts; let i = f.letter_at(mx - x, |t| if step > 0.0 { t.chars().count() as f32 * step } else if hush { fonts.line(&"\u{2022}".repeat(t.chars().count()), REGULAR, sz).1 } else { fonts.line(t, REGULAR, sz).1 }); if a.pressed > 0 { f.take(i, a.pressed, false); } else if self.dragging() && i != f.cur { f.take(i, 1, true); } }
        if a.focus && self.here() {
            if let Some(key) = self.key() { match &key.0 { Key::Named(NamedKey::Enter) => done = true, Key::Named(NamedKey::Escape) => self.unkey(key), _ => f.press(&key.0, key.1.as_deref(), key.2) } }
            if let Some(t) = self.pasted().or_else(|| if self.taking() { crate::clip::take() } else { None }) { f.put(&t.lines().collect::<Vec<_>>().join(" ")); }
        }
        self.enter(done); let on = a.focus && !s.off; if f.text.is_empty() && !how.hint.is_empty() { let c = self.look.t.dim; self.cv.fit(x, base, iw, how.hint, REGULAR, sz, c); }
        self.paint_field(&f, on, x, base, iw, sz, step); let new = f.text != before || gone; if new { *text = f.text.clone(); } self.keep_field(id, f); new
    }
    fn paint_field(&mut self, f: &Field, on: bool, x: i32, base: i32, w: i32, sz: f32, step: f32) {
        let t = self.look.t.clone(); let k = self.look.k;
        if on && self.here() { self.cv.dark = !self.caret(); f.paint(self.cv, x, base, w, sz, step, &t, k); self.cv.dark = false; return; }
        let dots; let s = if f.hush.get() { dots = "\u{2022}".repeat(f.text.chars().count()); &dots } else { &f.text }; f.skip.set(0); let c = if self.is_off() { t.dim } else { t.fg }; if step > 0.0 { self.cv.mono(x, base, w, s, sz, c); } else { self.cv.fit(x, base, w, s, REGULAR, sz, c); }
    }
    /// Several lines, so many of which show; more is scrolled. Enter makes a new one, Ctrl+Enter is `entered`.
    #[track_caller] pub fn text_area(&mut self, text: &mut String, hint: &str, lines: usize) -> bool {
        let id = self.make_id(); let k = self.look.k; let room = self.room(); let w = self.natural(room); let one = self.z(20.0); let (px, py) = (self.z(12.0), self.z(8.0)); let h = one * lines as i32 + 2 * py; let r = self.take(w, h); let a = self.touch_text(id, r, true); let mut s = self.state(id, &a); s.focus = a.focus && !s.off; self.look.field_box(self.cv, r, s, false);
        let sz = 13.0 * k; let iw = w - 2 * px; let mut f = self.field(id, text); let before = f.text.clone(); let mut done = false; if a.hover || a.held { self.cursor(CursorIcon::Text); } let mut l = wrap(self.cv.fonts, &f.text, iw, REGULAR, sz); let of = |l: &[std::ops::Range<usize>], i: usize| l.iter().rposition(|l| l.start <= i).unwrap_or(0);
        let was = f.cur; let top = f.skip.get(); let near = |ui: &mut Self, f: &Field, l: &std::ops::Range<usize>, x: i32| { let one = Field::new(f.text[l.clone()].trim_end_matches(' '), false); let fonts = &mut *ui.cv.fonts; l.start + one.letter_at(x, |t| fonts.line(t, REGULAR, sz).1) };
        if a.pressed > 0 || a.held && self.dragging() { let (mx, my) = self.mouse(); let n = ((my - r.y - py + top).max(0) / one).min(l.len() as i32 - 1) as usize; let q = l[n].clone(); let i = near(self, &f, &q, mx - r.x - px); if a.pressed > 0 { f.take(i, a.pressed, false); } else if i != f.cur { f.take(i, 1, true); } }
        if a.focus && self.here() {
            if let Some((key, t, m)) = self.key() { let n = of(&l, f.cur.min(f.text.len())); let up = matches!(key, Key::Named(NamedKey::ArrowUp)); match key {
                Key::Named(NamedKey::Enter) if m.control_key() => done = true, Key::Named(NamedKey::Enter) => f.put("\n"), Key::Named(NamedKey::Escape) => self.unkey((key, t, m)),
                Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown) => { let fonts = &mut *self.cv.fonts; let x = fonts.line(&f.text[l[n].start..f.cur], REGULAR, sz).1 as i32; let to = if up { n.checked_sub(1) } else { Some(n + 1).filter(|n| *n < l.len()) }; let i = match to { Some(q) => { let q = l[q].clone(); near(self, &f, &q, x) } None => if up { 0 } else { f.text.len() } }; f.take(i, 1, m.shift_key()); }
                Key::Named(NamedKey::Home) if !m.control_key() => { let i = l[n].start; f.take(i, 1, m.shift_key()); } Key::Named(NamedKey::End) if !m.control_key() => { let i = l[n].start + f.text[l[n].clone()].trim_end_matches(' ').len(); f.take(i, 1, m.shift_key()); }
                _ => f.press(&key, t.as_deref(), m) } }
            if let Some(t) = self.pasted().or_else(|| if self.taking() { crate::clip::take() } else { None }) { f.put(&t.replace("\r\n", "\n").replace('\r', "\n")); }
        }
        if f.text != before { l = wrap(self.cv.fonts, &f.text, iw, REGULAR, sz); } self.enter(done); f.cur = f.cur.min(f.text.len()); let n = of(&l, f.cur) as i32; let shown = h - 2 * py; let most = (l.len() as i32 * one - shown).max(0); let mut top = top.clamp(0, most); if f.cur != was || f.text != before { top = top.min(n * one).max((n + 1) * one - shown); }
        if a.hover { if let Some(d) = self.wheel() { let new = (top - d as i32).clamp(0, most); if new == top { self.unwheel(d); } top = new; } } f.skip.set(top);
        let clip = Rect::new(r.x + px, r.y + py, iw + self.z(2.0), shown); let old = self.cv.clip; self.cv.clip = clip.cut(&old); let t = self.look.t.clone(); let on = a.focus && self.here(); let span = f.span().filter(|_| on); let mark = mix(t.bg, t.accent, 0.35); if f.text.is_empty() { self.cv.text(clip.x, clip.y + self.look.z(14.6), hint, REGULAR, sz, t.dim); }
        for (i, q) in l.iter().enumerate() { let y = clip.y + i as i32 * one - top; if y + one < clip.y || y > clip.y + clip.h { continue; } if let Some((a, b)) = span { let (a, b2) = (a.max(q.start), b.min(q.end)); if a < b2 || b > q.end && a <= q.end { let x0 = self.cv.width(&f.text[q.start..a], REGULAR, sz); let x1 = self.cv.width(&f.text[q.start..b2.max(a)], REGULAR, sz) + if b > q.end { self.z(4.0) } else { 0 }; self.cv.fill(Rect::new(clip.x + x0, y, x1 - x0, one), mark); } } self.cv.text(clip.x, y + self.look.z(14.6), &f.text[q.clone()], REGULAR, sz, if s.off { t.dim } else { t.fg }); }
        if on && span.is_none() && self.caret() { let q = &l[n as usize]; let x = self.cv.width(&f.text[q.start..f.cur], REGULAR, sz); let one_px = self.look.one(); self.cv.fill(Rect::new(clip.x + x, clip.y + n * one - top + self.look.z(1.5), one_px, self.look.z(17.0)), t.fg); }
        self.cv.clip = old; let bar = Rect::new(r.x, r.y + py, r.w - self.z(4.0), shown); self.cv.bar(bar, top, most, k, t.fg); let new = f.text != before; if new { *text = f.text.clone(); } self.keep_field(id, f); new
    }

    // ---- What only tells something
    pub fn badge(&mut self, t: &str, tone: Tone) { let w = self.look.badge_width(self.cv, t); let h = self.z(20.0); let r = self.take(w, h); self.look.badge(self.cv, r, t, tone); }
    /// `v`: 0 to 1.
    pub fn progress(&mut self, v: f32, tone: Tone) { let room = self.room(); let w = self.natural(room); let h = self.z(6.0); let r = self.take(w, h); self.look.progress(self.cv, r, v, tone); }
    pub fn spinner(&mut self) { let n = self.z(16.0); let r = self.take(n, n); let turn = (crate::ui::since().as_millis() % 900) as f32 / 900.0; let c = self.look.t.accent; self.look.spinner(self.cv, r, turn, c); self.wake(Duration::from_millis(16)); }
    /// A few words the user should see before going on.
    pub fn notice(&mut self, t: &str, tone: Tone) {
        let k = self.look.k; let room = self.room(); let w = self.natural(room); let one = self.z(19.5); let l = wrap(self.cv.fonts, t, w - self.z(50.0), REGULAR, 13.0 * k); let r = self.take(w, one * l.len() as i32 + self.look.z(22.0)); let c = self.look.colour(tone); let name = match tone { Tone::Danger => "warning-circle", Tone::Warn => "warning", Tone::Good => "check-circle", _ => "info" };
        self.cv.round(r, 12.0 * k, c, 0.10, 4.0); let edge = mix(self.ground(), c, 0.35); self.cv.frame(r, 12.0 * k, k, edge); self.cv.icon(r.x as f32 + 20.0 * k, r.y as f32 + 20.8 * k, icon(name), 16.0 * k, c, false); let fg = self.look.t.fg; for (i, q) in l.into_iter().enumerate() { let base = r.y + self.look.z(25.0) + i as i32 * one; self.cv.text(r.x + self.look.z(38.0), base, t[q].trim_end(), REGULAR, 13.0 * k, fg); }
    }
    /// A component of one's own: a place of this size (in points), what the mouse does there, and a function that paints it. True: it was pressed.
    #[track_caller] pub fn custom(&mut self, w: f32, h: f32, paint: impl FnOnce(&mut Canvas, Rect, &crate::look::Look, State)) -> bool { let id = self.make_id(); let r = self.take_points(w, h); let a = self.touch(id, r, true); let s = self.state(id, &a); if self.cv.room().cut(&r).w > 0 { paint(self.cv, r, &self.look, s); } a.clicked }
    /// Whether an entry of a list is among those the user looks for.
    pub fn matches(of: &str, what: &str) -> bool { what.split_whitespace().all(|w| of.to_lowercase().contains(&w.to_lowercase())) }
    /// The same thing for each of a list, known by `key`.
    pub fn each<T, K: Hash>(&mut self, l: &[T], key: impl Fn(&T) -> K, mut f: impl FnMut(&mut Self, usize, &T)) { for (i, t) in l.iter().enumerate() { self.id(key(t), |u| f(u, i, t)); } }
}
