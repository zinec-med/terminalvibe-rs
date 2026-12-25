//! A line one types in: which one has the keys, and how the mouse marks in it. The line itself is in tv-ui.
use crate::app::{set_clip, App, Drag};
use crate::font::REGULAR;
pub use tv_ui::field::*;

/// The mouse marks text: what the press took, letters, a word, or all; and whether that waits, for the field to be painted or the mouse to move.
#[derive(Clone, Copy, PartialEq, Debug)] pub struct Hand { from: (usize, usize), n: u8, at: (i32, i32), new: bool, wait: bool }

impl App {
    /// The field that is typed in.
    pub fn typing(&mut self) -> Option<&mut Field> {
        if self.menu.is_some() { return self.menu.as_mut()?.find.as_mut().map(|f| &mut f.0); } if self.dialog.is_some() { return self.dialog.as_mut()?.typing(); } if self.sheet.is_some() { return self.sheet.as_mut()?.typing(); }
        if self.shelf.typing != 0 { return self.shelf.typed(); } if self.past.is_some() { return self.past.as_mut().map(|d| &mut d.field); } if self.finding() { return self.find.as_mut().map(|f| &mut f.field); }
        if let Some(b) = &self.bar { return self.web.pages.get_mut(b).map(|p| &mut p.bar); } if let Some(k) = self.asking() { return self.pilot_field(&k); }
        let h = self.panel_active()?; self.panel_field(&h)
    }
    /// Which letter is at a place of it.
    fn letter(&mut self, s: Spot, (x, y): (i32, i32), fresh: bool) -> usize {
        if let Some(k) = self.asking() { return self.pilot_letter(&k, x, y); }
        let Some(t) = self.typing().map(|f| f.text.clone()) else { return 0 }; let x = (x - s.x + if fresh { 0 } else { s.skip }) as f32; let mut from = 0.0;
        for (n, (i, c)) in t.char_indices().enumerate() { let to = if s.step > 0.0 { (n + 1) as f32 * s.step } else { self.fonts.line(&t[..i + c.len_utf8()], REGULAR, s.size).1 }; if x < (from + to) / 2.0 { return i; } from = to; } t.len()
    }
    /// The left button went down, where text can be marked or not. `was`: the field of before, and whether it was a new one's turn.
    pub fn hand_down(&mut self, n: u8, was: Option<Spot>, first: bool) { self.hand = Some(Hand { from: (0, 0), n, at: self.pointer(), new: was.is_none_or(|s| !s.r.has(self.pointer().0, self.pointer().1)), wait: first }); self.caret(); if self.hand.is_some_and(|h| !h.new && !h.wait) { self.hand_on(true); } }
    /// After painting: a field that was only now taken knows where its letters are.
    pub fn hand_due(&mut self) -> bool { let Some(h) = self.hand.filter(|h| h.new) else { return false }; if !self.spot.is_some_and(|s| s.r.has(h.at.0, h.at.1)) { self.hand = None; return false; } if let Some(h) = &mut self.hand { h.new = h.wait; } if h.wait { if let Some(h) = &mut self.hand { h.new = false; } return false; } if let Some(f) = self.typing() { f.skip.set(0); } if let Some(s) = &mut self.spot { s.skip = 0; } self.hand_on(true); true }
    /// Mark from where the mouse went down to where it is.
    pub fn hand_on(&mut self, down: bool) {
        let (Some(mut h), Some(s)) = (self.hand, self.spot) else { return }; let to = if down { h.at } else { self.pointer() };
        if h.wait { if (to.0 - h.at.0).abs() < self.z(4.0) { return; } h.wait = false; let i = self.letter(s, h.at, false); h.from = (i, i); }
        let i = self.letter(s, to, false); let shift = down && self.mods.shift_key() && h.n == 1; let Some(f) = self.typing() else { return };
        let part = |i: usize| match h.n { 1 => (i, i), 2 => word(&f.text, i), _ => (0, f.text.len()) };
        if down { if shift { let m = f.span().map_or(f.cur, |s| if f.all { s.0 } else { f.mark.unwrap_or(s.0) }); h.from = (m, m); } else { h.from = part(i); } }
        let p = part(i); let (m, c) = if p.0 < h.from.0 { (h.from.1, p.0) } else { (h.from.0, p.1.max(h.from.1)) }; f.all = false; f.row = false; f.mark = Some(m); f.cur = c; self.hand = Some(h); self.caret(); self.all = true;
        if self.drag.is_none() { self.drag = Some(Drag::Field); }
    }
    /// The button is let go. On Linux what is marked can be put elsewhere with the middle button.
    pub fn hand_up(&mut self) { if self.hand.take().is_some() && cfg!(target_os = "linux") { if let Some(t) = self.typing().filter(|f| !f.hush.get()).and_then(|f| f.span().map(|s| f.text[s.0..s.1].to_owned())) { set_clip(t, true); } } }
}
