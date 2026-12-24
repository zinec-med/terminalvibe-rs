//! A line one types in, the same everywhere: what is marked in it, how the mouse marks, its keys, and how it looks.
use crate::clip;
use crate::font::REGULAR;
use crate::paint::{Canvas, Rect};
use crate::theme::{mix, Theme};
use std::cell::Cell;
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

/// `mark`: where what is marked began; it goes to the caret. `all`: everything is. `skip`: how much of it is out of sight at the left.
/// `off`: one clicked elsewhere, it takes no keys until it is clicked again.
/// `hush`: it shows dots, and gives nothing to the clipboard. `once`: nothing of it is kept to undo.
#[derive(Default, Clone)] pub struct Field { pub text: String, pub cur: usize, pub all: bool, pub mark: Option<usize>, pub skip: Cell<i32>, pub hush: Cell<bool>, pub off: Cell<bool>, pub once: bool, pub old: Vec<(String, usize)>, pub new: Vec<(String, usize)>, pub row: bool }
/// Where the one that is typed in was painted. `x`: where its text would begin with nothing out of sight. `step`: how wide each letter is, if all are the same.
#[derive(Clone, Copy, PartialEq, Debug)] pub struct Spot { pub r: Rect, pub x: i32, pub skip: i32, pub size: f32, pub step: f32, pub off: bool }
fn kind(c: char) -> u8 { if c.is_whitespace() { 0 } else if c.is_alphanumeric() || c == '_' { 1 } else { 2 } }
/// The word at a place, or the blanks there.
pub fn word(t: &str, i: usize) -> (usize, usize) {
    let Some(k) = t[i..].chars().next().or_else(|| t[..i].chars().next_back()).map(kind) else { return (0, 0) };
    let i = if i == t.len() { t[..i].char_indices().next_back().map_or(0, |c| c.0) } else { i };
    // As Chromium has it, a dot or an apostrophe between letters is part of the word: "index.html", "127.0.0.1".
    let l: Vec<(usize, char)> = t.char_indices().collect(); let at = l.iter().position(|c| c.0 == i).unwrap_or(0);
    let of = |n: usize| if matches!(l[n].1, '.' | '\'' | '\u{2019}') && n > 0 && n + 1 < l.len() && kind(l[n - 1].1) == 1 && kind(l[n + 1].1) == 1 { 1 } else { kind(l[n].1) }; let k = if of(at) == 1 { 1 } else { k };
    let a = (0..at).rev().take_while(|n| of(*n) == k).last().unwrap_or(at); let b = (at..l.len()).find(|n| of(*n) != k).map_or(t.len(), |n| l[n].0); (l[a].0, b)
}
fn back(t: &str, i: usize) -> usize { let s = t[..i].trim_end(); if s.is_empty() { 0 } else { word(t, s.char_indices().next_back().unwrap().0).0 } }
fn on(t: &str, i: usize) -> usize {
    let blank = |i: usize| i + t[i..].len() - t[i..].trim_start().len(); if i == t.len() { return i; }
    // Windows goes to where the next word starts, the others to where this one ends.
    if cfg!(windows) { let e = if t[i..].starts_with(char::is_whitespace) { i } else { word(t, i).1 }; blank(e) } else { let b = blank(i); if b == t.len() { b } else { word(t, b).1 } }
}
impl Field {
    pub fn new(t: impl Into<String>, all: bool) -> Field { let text = t.into(); Field { cur: text.len(), all: all && !text.is_empty(), text, ..Field::default() } }
    /// What is marked.
    pub fn span(&self) -> Option<(usize, usize)> { if self.all { return (!self.text.is_empty()).then_some((0, self.text.len())); } self.mark.map(|m| (m.min(self.cur), m.max(self.cur))).filter(|s| s.0 < s.1 && s.1 <= self.text.len() && self.text.is_char_boundary(s.0) && self.text.is_char_boundary(s.1)) }
    fn keep(&mut self, row: bool) { if !self.once && !(row && self.row) { self.old.push((self.text.clone(), self.cur)); if self.old.len() > 100 { self.old.remove(0); } } self.new.clear(); self.row = row; }
    fn cut(&mut self, a: usize, b: usize) { self.text.replace_range(a..b, ""); self.cur = a; self.all = false; self.mark = None; }
    pub fn put(&mut self, t: &str) {
        let s = self.span(); if s.is_some() || !t.is_empty() { self.keep(s.is_none() && t.chars().count() == 1); }
        if let Some((a, b)) = s { self.cut(a, b); } (self.all, self.mark) = (false, None); self.cur = self.cur.min(self.text.len()); self.text.insert_str(self.cur, t); self.cur += t.len();
    }
    /// The caret goes somewhere; with Shift, what is between is marked.
    fn go(&mut self, to: usize, shift: bool) { self.row = false; if shift { if self.all { self.mark = Some(0); self.cur = self.text.len(); } let m = self.mark.unwrap_or(self.cur); self.mark = Some(m); } else { self.mark = None; } self.all = false; self.cur = to; }
    fn turn(&mut self, again: bool) { let Some((t, c)) = (if again { self.new.pop() } else { self.old.pop() }) else { return }; let was = (std::mem::replace(&mut self.text, t), self.cur); if again { self.old.push(was); } else { self.new.push(was); } (self.cur, self.all, self.mark, self.row) = (c, false, None, false); }
    pub fn key(&mut self, e: &KeyEvent, m: ModifiersState) { self.press(&e.logical_key, e.text.as_deref(), m); }
    /// `text`: what the key writes, if anything.
    pub fn press(&mut self, key: &Key, text: Option<&str>, m: ModifiersState) {
        if self.off.get() { return; }
        // AltGr is Ctrl and Alt, and writes letters.
        let (ctrl, shift) = (m.control_key() && !m.alt_key(), m.shift_key()); self.cur = self.cur.min(self.text.len()); let s = self.span();
        let one = self.text[..self.cur].char_indices().next_back().map_or(0, |c| c.0); let next = self.text[self.cur..].chars().next().map_or(self.cur, |c| self.cur + c.len_utf8());
        let copy = |f: &Field| if let (Some((a, b)), false) = (f.span(), f.hush.get()) { clip::set(f.text[a..b].into()); true } else { false };
        match key {
            Key::Named(n @ (NamedKey::Backspace | NamedKey::Delete)) => {
                let del = *n == NamedKey::Delete; if del && shift && s.is_some() && !copy(self) { return; }
                let (a, b) = s.unwrap_or(match (del, ctrl) { (false, false) => (one, self.cur), (false, true) => (back(&self.text, self.cur), self.cur), (true, false) => (self.cur, next), _ => (self.cur, on(&self.text, self.cur)) });
                if a < b { self.keep(false); self.cut(a, b); }
            }
            Key::Named(NamedKey::ArrowLeft) => { let to = match s { Some(s) if !shift => s.0, _ if ctrl => back(&self.text, self.cur), _ => one }; self.go(to, shift); }
            Key::Named(NamedKey::ArrowRight) => { let to = match s { Some(s) if !shift => s.1, _ if ctrl => on(&self.text, self.cur), _ => next }; self.go(to, shift); }
            Key::Named(NamedKey::Home | NamedKey::ArrowUp) => self.go(0, shift), Key::Named(NamedKey::End | NamedKey::ArrowDown) => self.go(self.text.len(), shift),
            Key::Named(NamedKey::Insert) if ctrl => { copy(self); } Key::Named(NamedKey::Insert) if shift => clip::ask(),
            Key::Character(c) if ctrl => match c.to_lowercase().as_str() {
                "a" => { self.all = !self.text.is_empty(); self.mark = None; self.cur = self.text.len(); } "v" => clip::ask(), "c" => { copy(self); }
                "x" => if copy(self) { let (a, b) = s.unwrap(); self.keep(false); self.cut(a, b); }, "z" => self.turn(shift), "y" => self.turn(true), _ => {}
            },
            _ => if m.control_key() == m.alt_key() { if let Some(t) = text.filter(|t| !t.chars().any(char::is_control)) { self.put(t); } },
        }
    }
    /// Which letter is at `x`, for a field that was last painted from there on. `width`: how wide the beginning of the text is.
    pub fn letter_at(&self, x: i32, mut width: impl FnMut(&str) -> f32) -> usize { let x = (x + self.skip.get()) as f32; let mut from = 0.0; for (i, c) in self.text.char_indices() { let to = width(&self.text[..i + c.len_utf8()]); if x < (from + to) / 2.0 { return i; } from = to; } self.text.len() }
    /// The mouse goes down at a letter (`n`: 1 letters, 2 a word, 3 all), or goes on with the button down.
    pub fn take(&mut self, i: usize, n: u8, on: bool) { self.all = false; self.row = false; if on { if self.mark.is_none() { self.mark = Some(self.cur); } self.cur = i; return; } match n { 1 => { self.cur = i; self.mark = None; } 2 => { let w = word(&self.text, i); self.mark = Some(w.0); self.cur = w.1; } _ => { self.mark = Some(0); self.cur = self.text.len(); } } }
    /// The caret stays in sight, and no more moves than that takes.
    fn slide(&self, at: i32, all: i32, w: i32, edge: i32) -> i32 { let s = self.skip.get().min((all - w + edge).max(0)).min(at).max(at - w + edge).max(0); self.skip.set(s); s }
    /// `step`: how wide each letter is, 0 when they differ. `caret`: how high it is, above the line and in all.
    pub fn paint(&self, cv: &mut Canvas, x: i32, base: i32, w: i32, sz: f32, step: f32, t: &Theme, k: f32) {
        let z = |v: f32| (v * k) as i32; let dots; let text = if self.hush.get() { dots = "\u{2022}".repeat(self.text.chars().count()); &dots } else { &self.text };
        let wide = |cv: &mut Canvas, i: usize| if step > 0.0 { (self.text[..i].chars().count() as f32 * step).round() as i32 } else { cv.width(&self.text[..i], REGULAR, sz) };
        let cur = self.cur.min(self.text.len()); let (at, all) = (wide(cv, cur), wide(cv, self.text.len())); let skip = self.slide(at, all, w, z(4.0));
        let was = cv.clip; let r = Rect::new(x, base - z(20.0), w, z(28.0)); cv.clip = r.cut(&was); cv.typed.push(cv.clip); cv.spot = Some(Spot { r, x, skip, size: sz, step, off: self.off.get() }); let x = x - skip; let off = self.off.get(); let span = self.span().filter(|_| !off);
        if let Some((a, b)) = span { let (a, b) = (wide(cv, a), wide(cv, b)); cv.fill(Rect::new(x + a, base - z(14.0), b - a, z(19.0)), mix(t.bg, t.accent, 0.35)); }
        if step > 0.0 { cv.mono(x, base, skip + w, text, sz, t.fg); } else { cv.text(x, base, text, REGULAR, sz, t.fg); }
        if off { cv.beam = None; } else if span.is_none() {
            let r = Rect::new(x + at, base - z(13.0), k.round().max(1.0) as i32, z(17.0)).cut(&cv.clip); let mut below = vec![]; if let Some(d) = cv.deck() { d.keep(crate::deck::BEAM, r); } else { for y in r.y..r.y + r.h.max(0) { let s = (y * cv.w + r.x) as usize; below.extend_from_slice(&cv.px[s..s + r.w.max(0) as usize]); } }
            if !cv.dark { cv.fill(r, t.fg); } if r.w > 0 && r.h > 0 { cv.beam = Some((r, below, t.fg)); }
        } else { cv.beam = None; }
        cv.clip = was;
    }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn marks() {
        let t = "one two-three  four"; assert_eq!(word(t, 5), (4, 7)); assert_eq!(word(t, 7), (7, 8)); assert_eq!(word(t, 14), (13, 15)); assert_eq!(word(t, t.len()), (15, 19)); assert_eq!(word("", 0), (0, 0)); let u = "http://127.0.0.1/index.html."; assert_eq!((word(u, 9), word(u, 20), word(u, 27)), ((7, 16), (17, 27), (27, 28)));
        assert_eq!((back(t, 15), back(t, 7), back(t, 2)), (8, 4, 0)); if !cfg!(windows) { assert_eq!((on(t, 0), on(t, 3), on(t, 13)), (3, 7, 19)); }
        let mut f = Field::new(t, false); f.go(4, false); f.go(7, true); assert_eq!(f.span(), Some((4, 7))); f.put("é"); assert_eq!((f.text.as_str(), f.cur, f.span()), ("one é-three  four", 6, None)); f.turn(false); assert_eq!((f.text.as_str(), f.cur), (t, 7)); f.turn(true); assert_eq!(f.cur, 6);
        f.all = true; f.go(2, true); assert_eq!(f.span(), Some((0, 2))); f.put(""); assert_eq!(f.text, "e é-three  four"); let mut e = Field::new("", true); e.put("a"); e.put("b"); e.turn(false); assert_eq!((e.text.as_str(), e.all), ("", false));
        // The caret stays in sight, and going back within what shows moves nothing.
        let g = Field::default(); assert_eq!((g.slide(200, 200, 100, 4), g.slide(150, 200, 100, 4), g.slide(90, 200, 100, 4), g.slide(0, 0, 100, 4)), (104, 104, 90, 0));
    }
}
