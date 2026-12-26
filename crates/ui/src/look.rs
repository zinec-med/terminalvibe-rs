//! How each component looks, and nothing else: where it is and its state go in, pixels come out. `Ui` draws with these, and so
//! does TerminalVibe where it lays things out by hand, so that a switch is the same switch everywhere.
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::theme::{mix, Rgb, Theme};

/// The colours, and how many pixels one point is.
#[derive(Clone)]
pub struct Look { pub t: Theme, pub k: f32 }

/// What a button is for.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Tone { #[default] Plain, Primary, Ghost, Danger, Good, Warn }

/// How a component is being used at this moment. `hot`: 0 to 1, as the mouse comes over it.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct State { pub hot: f32, pub held: bool, pub focus: bool, pub off: bool }
impl State { pub fn hover(on: bool) -> State { State { hot: on as u8 as f32, ..State::default() } } }

impl Look {
    pub fn new(t: Theme, k: f32) -> Look { Look { t, k } }
    /// Points to pixels.
    pub fn z(&self, v: f32) -> i32 { (v * self.k).round() as i32 }
    pub fn one(&self) -> i32 { self.z(1.0).max(1) }
    /// The ground of fields and lists.
    pub fn well(&self) -> Rgb { mix(self.t.bg, self.t.fg, 0.03) }
    /// Text on the accent colour.
    /** What is written on the accent. */ pub fn on_accent(&self) -> Rgb { 0x0d1017 }
    pub fn colour(&self, tone: Tone) -> Rgb {
        match tone { Tone::Plain | Tone::Ghost => self.t.muted, Tone::Primary => self.t.accent, Tone::Danger => self.t.error, Tone::Good => self.t.palette[2], Tone::Warn => self.t.palette[3] }
    }

    /// The line around whatever has the keyboard.
    pub fn focus_ring(&self, cv: &mut Canvas, r: Rect, rad: f32) { cv.frame(r.inset(-self.z(2.0)), (rad + 2.0) * self.k, 2.0 * self.k, mix(self.t.bg, self.t.accent, 0.45)); }
    pub fn button_width(&self, cv: &mut Canvas, label: &str, glyph: &str) -> i32 {
        let text = if label.is_empty() { 0 } else { cv.width(label, MEDIUM, 13.0 * self.k) };
        if label.is_empty() { self.z(28.0) } else { text + self.z(22.0) + if glyph.is_empty() { 0 } else { self.z(19.0) } }
    }
    pub fn button(&self, cv: &mut Canvas, r: Rect, label: &str, glyph: &str, tone: Tone, s: State) {
        let (t, k) = (&self.t, self.k); let rad = 10.0 * k; let bare = tone == Tone::Ghost;
        let solid = match tone { Tone::Primary => Some(t.accent), _ => None };
        let ink = match tone { Tone::Primary => self.on_accent(), Tone::Danger | Tone::Good | Tone::Warn => self.colour(tone), _ => t.fg };
        let ink = if s.off { mix(ink, solid.unwrap_or(t.bg), 0.55) } else { ink };
        if let Some(c) = solid { let c = if s.off { mix(c, t.bg, 0.55) } else { mix(c, 0xffffff, 0.12 * s.hot) }; cv.round(r, rad, if s.held { mix(c, 0, 0.12) } else { c }, 1.0, 4.0); }
        else {
            let over = if matches!(tone, Tone::Danger | Tone::Good | Tone::Warn) { mix(t.bg, ink, 0.14) } else { t.hover };
            if s.hot > 0.0 && !s.off { cv.round(r, rad, if s.held { t.active } else { over }, s.hot, 4.0); }
            if !bare { if s.hot <= 0.0 && tone == Tone::Plain { cv.round(r, rad, self.well(), 1.0, 4.0); } cv.frame(r, rad, k, mix(mix(t.bg, t.fg, 0.11), mix(t.bg, t.fg, 0.18), s.hot)); }
        }
        if s.focus { self.focus_ring(cv, r, 10.0); }
        let text = if label.is_empty() { 0 } else { cv.width(label, MEDIUM, 13.0 * k) }; let mark = if glyph.is_empty() { 0 } else { self.z(13.0) }; let gap = if text > 0 && mark > 0 { self.z(6.0) } else { 0 };
        let mut x = r.x + (r.w - text - mark - gap) / 2; let mid = r.y as f32 + r.h as f32 / 2.0;
        if mark > 0 { cv.icon(x as f32 + 6.5 * k, mid, icon(glyph), if text > 0 { 13.0 } else { 15.0 } * k, ink, false); x += mark + gap; }
        if text > 0 { cv.text(x, r.y + r.h / 2 + self.z(4.6), label, MEDIUM, 13.0 * k, ink); }
    }
    /// 30 by 18 points. `on` goes from 0 to 1 as it slides over; `dim`: how faded it is, on `ground`. Off, the knob is grey: a white one would look switched on.
    pub fn switch(&self, cv: &mut Canvas, x: i32, y: i32, on: f32, dim: f32, ground: Rgb) {
        let r = Rect::new(x, y, self.z(30.0), self.z(18.0)); let off = mix(ground, self.t.fg, 0.13); let knob = if crate::theme::dark(self.t.bg) { mix(self.t.muted, self.t.bg, on) } else { self.t.bg };
        cv.round(r, 9.0 * self.k, mix(mix(off, self.t.accent, on), ground, dim), 1.0, 4.0);
        cv.round(Rect::new(x + self.z(2.0 + 12.0 * on), y + self.z(2.0), self.z(14.0), self.z(14.0)), 7.0 * self.k, mix(knob, ground, dim), 1.0, 4.0);
    }
    /// A box to tick, 16 points wide; `round`: one of several, of which one is on.
    pub fn check(&self, cv: &mut Canvas, r: Rect, on: f32, round: bool, s: State) {
        let (t, k) = (&self.t, self.k); let (rad, power) = if round { (r.w as f32 / 2.0, 2.0) } else { (5.0 * k, 4.0) }; let c = if s.off { mix(t.accent, t.bg, 0.5) } else { t.accent };
        cv.round(r, rad, self.well(), 1.0, power); if on > 0.0 { cv.round(r, rad, c, on, power); }
        if on < 1.0 { let edge = mix(mix(t.bg, t.fg, 0.24), t.muted, s.hot); if round { cv.ring(r, k, edge); } else { cv.frame(r, rad, k, edge); } }
        if on > 0.0 {
            let ink = self.on_accent();
            if round { let n = (r.w as f32 * 0.38 * on).round() as i32; cv.round(Rect::new(r.x + (r.w - n) / 2, r.y + (r.h - n) / 2, n, n), n as f32 / 2.0, ink, 1.0, 2.0); }
            else { cv.icon(r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0, icon("check"), 12.0 * k * on, ink, false); }
        }
        if s.focus { self.focus_ring(cv, r, if round { 8.0 } else { 5.0 }); }
    }
    /// `v`: 0 to 1. The knob is 16 points wide.
    pub fn slider(&self, cv: &mut Canvas, r: Rect, v: f32, s: State, ground: Rgb) {
        let (t, k) = (&self.t, self.k); let mid = r.y + r.h / 2; let line = Rect::new(r.x, mid - self.z(3.0), r.w, self.z(6.0)); cv.round(line, 3.0 * k, mix(ground, t.fg, 0.14), 1.0, 2.0);
        let n = self.z(16.0); let c = Rect::new(r.x + ((r.w - n) as f32 * v.clamp(0.0, 1.0)).round() as i32, mid - n / 2, n, n); let ink = if s.off { mix(t.accent, ground, 0.5) } else { t.accent };
        cv.round(Rect { w: c.x + n / 2 - r.x, ..line }, 3.0 * k, ink, 1.0, 2.0); if s.focus { cv.round(c.inset(-self.z(3.0)), 11.0 * k, t.accent, 0.35, 2.0); }
        cv.round(c, 8.0 * k, mix(ink, 0xffffff, 0.15 * s.hot), 1.0, 2.0); cv.round(c.inset(self.z(2.0)), 6.0 * k, t.bg, 1.0, 2.0);
    }
    /// What one types in stands on this. `bad`: what is in it can't be used.
    pub fn field_box(&self, cv: &mut Canvas, r: Rect, s: State, bad: bool) {
        entry(cv, r, &self.t, self.k, 10.0, s.focus, s.hot, bad);
    }
    /// A list that drops down, closed.
    pub fn select(&self, cv: &mut Canvas, r: Rect, label: &str, indent: i32, open: bool, s: State) {
        let (t, k) = (&self.t, self.k); cv.round(r, 10.0 * k, if s.hot > 0.0 || open { t.hover } else { self.well() }, 1.0, 4.0); if s.focus { self.focus_ring(cv, r, 10.0); }
        cv.frame(r, 10.0 * k, k, mix(t.bg, t.fg, 0.11)); let x = r.x + self.z(11.0) + indent;
        cv.fit(x, r.y + r.h / 2 + self.z(5.0), r.x + r.w - self.z(29.0) - x, label, REGULAR, 14.0 * k, if s.off { t.dim } else { t.fg });
        cv.icon((r.x + r.w) as f32 - 14.0 * k, r.y as f32 + r.h as f32 / 2.0, icon("caret-down"), 13.0 * k, t.muted, false);
    }
    /// What a menu, a list or a dialog stands on, above everything else.
    pub fn sheet(&self, cv: &mut Canvas, r: Rect, rad: f32) { let (t, k) = (&self.t, self.k); cv.shadow(r, rad * k, 24.0 * k, self.z(8.0), 0.33); cv.round(r, rad * k, mix(t.bg, t.fg, 0.05), 1.0, 4.0); cv.frame(r, rad * k, k, t.border); }
    /// One line of a menu, 28 points tall.
    pub fn menu_row(&self, cv: &mut Canvas, r: Rect, glyph: &str, label: &str, keys: &str, lit: bool, bad: bool, off: bool) {
        let (t, k) = (&self.t, self.k); let ground = mix(t.bg, t.fg, 0.05); let lit = lit && !off; if lit { cv.round(r, 10.0 * k, if bad { mix(ground, t.error, 0.14) } else { t.hover }, 1.0, 4.0); }
        let c = if off { t.dim } else if bad && lit { t.error } else { t.fg }; let mid = r.y as f32 + r.h as f32 / 2.0; if !glyph.is_empty() { cv.icon(r.x as f32 + 15.0 * k, mid, icon(glyph), 14.0 * k, if bad && lit { t.error } else if lit { t.fg } else { t.muted }, false); }
        let end = if keys.is_empty() { 0 } else { (keys.chars().count() as f32 * 6.6 * k).round() as i32 }; if end > 0 { cv.mono(r.x + r.w - self.z(8.0) - end, r.y + r.h / 2 + self.z(4.0), end + self.z(4.0), keys, 11.0 * k, t.dim); }
        let x = r.x + self.z(if glyph.is_empty() { 10.0 } else { 30.0 }); cv.fit(x, r.y + r.h / 2 + self.z(4.4), r.x + r.w - self.z(8.0) - end - x, label, REGULAR, 12.5 * k, c);
    }
    /// The ground of things that belong together.
    pub fn card(&self, cv: &mut Canvas, r: Rect) { cv.round(r, 16.0 * self.k, mix(self.t.bg, self.t.fg, 0.03), 1.0, 4.0); cv.frame(r, 16.0 * self.k, self.k, self.t.line); }
    pub fn badge_width(&self, cv: &mut Canvas, label: &str) -> i32 { cv.width(label, MEDIUM, 11.0 * self.k) + self.z(14.0) }
    pub fn badge(&self, cv: &mut Canvas, r: Rect, label: &str, tone: Tone) { let c = self.colour(tone); cv.round(r, r.h as f32 / 2.0, c, 0.16, 2.0); let w = cv.width(label, MEDIUM, 11.0 * self.k); cv.text(r.x + (r.w - w) / 2, r.y + r.h / 2 + self.z(3.9), label, MEDIUM, 11.0 * self.k, c); }
    pub fn progress(&self, cv: &mut Canvas, r: Rect, v: f32, tone: Tone) { let c = self.colour(if tone == Tone::Plain { Tone::Primary } else { tone }); let rad = r.h as f32 / 2.0; cv.round(r, rad, mix(self.t.bg, self.t.fg, 0.11), 1.0, 2.0); let w = (r.w as f32 * v.clamp(0.0, 1.0)).round() as i32; if w > 0 { cv.round(Rect { w: w.max(r.h), ..r }, rad, c, 1.0, 2.0); } }
    /// `turn`: how far around, 0 to 1.
    pub fn spinner(&self, cv: &mut Canvas, r: Rect, turn: f32, c: Rgb) { spinner(cv, r, turn, c); }
    /// A few words about what the mouse is on, under it if there is room.
    pub fn tip(&self, cv: &mut Canvas, about: Rect, text: &str) {
        let (t, k) = (&self.t, self.k); let all = cv.whole(); let w = cv.width(text, REGULAR, 12.0 * k) + self.z(16.0); let h = self.z(26.0);
        let x = (about.x + (about.w - w) / 2).min(all.w - w - self.z(4.0)).max(self.z(4.0)); let y = about.y + about.h + self.z(6.0); let y = if y + h > all.h { about.y - h - self.z(6.0) } else { y };
        let r = Rect::new(x, y, w, h); cv.shadow(r, 8.0 * k, 12.0 * k, self.z(3.0), 0.25); cv.round(r, 8.0 * k, t.surface, 1.0, 4.0); cv.frame(r, 8.0 * k, k, t.border); cv.text(x + self.z(8.0), y + self.z(17.2), text, REGULAR, 12.0 * k, t.fg);
    }
    pub fn heading_weight() -> usize { SEMIBOLD }
}
/// Something is going on. `turn`: how far around, 0 to 1.
pub fn spinner(cv: &mut Canvas, r: Rect, turn: f32, c: Rgb) { cv.arc(r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0, r.w as f32 * 0.40, r.w as f32 * 0.085, turn, 0.80, c); }

/// What one types in, everywhere: a quiet ground, an edge that shows more under the mouse, and with the keyboard in it an edge of the accent colour and a tint just inside. `rad`: in points.
#[allow(clippy::too_many_arguments)]
pub fn entry(cv: &mut Canvas, r: Rect, t: &Theme, k: f32, rad: f32, focus: bool, hot: f32, bad: bool) {
    let ground = mix(t.bg, t.fg, 0.03); let edge = if bad { t.error } else { t.accent }; let ring = if rad < 12.0 { 2.0 } else { 3.0 }; let one = (k.round() as i32).max(1); let rad = rad.min(r.h as f32 / 2.0 / k) * k;
    cv.round(r, rad, ground, 1.0, 4.0); if focus { cv.frame(r.inset(one), (rad - k).max(0.0), ring * k, mix(ground, edge, 0.23)); }
    cv.frame(r, rad, k, if focus || bad { edge } else { mix(mix(t.bg, t.fg, 0.14), mix(t.bg, t.fg, 0.24), hot) });
}
