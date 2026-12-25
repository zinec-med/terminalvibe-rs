//! Ctrl+Tab by last use: while Ctrl is held a list of the workspace's tabs shows, the last used first, and letting go opens the one
//! it stands on. A quick press goes to the one before without the list.
use crate::app::{App, Hit};
use crate::font::{MEDIUM, REGULAR};
use crate::app::CHAT;
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::theme::mix;
use std::time::{Duration, Instant};
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

/// Before the list shows.
const SOON: Duration = Duration::from_millis(140);
pub struct Turn { l: Vec<String>, at: usize, since: Instant, shown: bool }
impl Turn { fn go(&mut self, d: i32) { self.at = (self.at as i32 + d).rem_euclid(self.l.len() as i32) as usize; } }

impl App {
    pub fn by_use(&self) -> bool { crate::settings::value(self, "tabSwitch") == "recent" }
    /// The workspace's tabs, the one in use first, then as they were used.
    fn turns(&self) -> Vec<String> {
        let Some(w) = self.model.now() else { return vec![] }; let all: Vec<&str> = w.tabs().iter().map(|t| t.id.as_str()).collect(); let now = self.owner(); let mut l: Vec<String> = vec![];
        for id in now.iter().chain(self.recent.iter().rev()).map(|t| t.as_str()).chain(all.iter().copied()) { if all.contains(&id) && !l.iter().any(|x| x == id) { l.push(id.into()); } } l
    }
    /// Ctrl+Tab. `held`: this window hears when Ctrl is let go; otherwise it goes at once.
    pub fn used(&mut self, d: i32, held: bool) {
        if self.turning.is_none() { let l = self.turns(); if l.len() < 2 { return; } if !held { let to = l[1].clone(); return self.focus(&to); } self.untip(); self.turning = Some(Turn { l, at: 0, since: Instant::now(), shown: false }); }
        if let Some(t) = &mut self.turning { t.go(d); } self.top = true;
    }
    /// The list goes; `take`: to the tab it stands on.
    pub fn turned(&mut self, take: bool) -> bool {
        let Some(t) = self.turning.take() else { return false }; self.all = true; if take { let to = t.l[t.at].clone(); if self.model.now().is_some_and(|w| w.tab(&to).is_some()) { self.focus(&to); } } true
    }
    pub fn turn_to(&mut self, n: usize) { if let Some(t) = &mut self.turning { if n < t.l.len() { t.at = n; self.turned(true); } } }
    pub fn used_over(&mut self, n: usize) { if let Some(t) = &mut self.turning { if n < t.l.len() && t.at != n { t.at = n; self.top = true; } } }
    /// Every key is its own while it is there.
    pub fn turn_key(&mut self, e: &KeyEvent) {
        let d = match &e.logical_key { Key::Named(NamedKey::Tab) => if self.mods.shift_key() { -1 } else { 1 }, Key::Named(NamedKey::ArrowDown) => 1, Key::Named(NamedKey::ArrowUp) => -1, Key::Named(NamedKey::Escape) => { self.turned(false); return; } Key::Named(NamedKey::Enter | NamedKey::Space) => { self.turned(true); return; } _ => return };
        self.used(d, true);
    }
    pub fn turn_tick(&mut self, now: Instant) -> Option<Instant> { let t = self.turning.as_mut().filter(|t| !t.shown)?; if t.since + SOON > now { return Some(t.since + SOON); } t.shown = true; self.top = true; self.all = true; None }
    pub fn turn_shown(&self) -> bool { self.turning.as_ref().is_some_and(|t| t.shown) }
    pub fn turn_paint(&mut self, cv: &mut Canvas) {
        let Some(turn) = self.turning.as_ref().filter(|t| t.shown) else { return }; let (l, at) = (turn.l.clone(), turn.at); let (t, k) = (self.theme.clone(), self.scale); let z = |v: f32| (v * k).round() as i32; let (sw, sh) = (self.size.0 as i32, self.size.1 as i32);
        let row = z(34.0); let room = ((sh - z(120.0)) / row).clamp(1, 12) as usize; let n = l.len().min(room); let top = (at + 1).saturating_sub(n.max(1)).min(l.len() - n); let w = z(380.0).min(sw - z(24.0)); let h = n as i32 * row + z(12.0); let r = Rect::new((sw - w) / 2, (sh - h) / 2, w, h);
        cv.shadow(r, 16.0 * k, 24.0 * k, z(8.0), 0.35); cv.round(r, 16.0 * k, t.bg, 1.0, 4.0); cv.frame(r, 16.0 * k, k, mix(t.bg, t.fg, 0.14)); self.hits.push((r, Hit::Inside));
        for (i, id) in l.iter().enumerate().skip(top).take(n) {
            let Some(tab) = self.tab(id).cloned() else { continue }; let b = Rect::new(r.x + z(6.0), r.y + z(6.0) + (i - top) as i32 * row, r.w - z(12.0), row); let on = i == at; if on { cv.round(b, 10.0 * k, mix(t.bg, t.accent, 0.16), 1.0, 4.0); } self.hits.push((b, Hit::Turn(i)));
            let (ix, iy, s, ink) = (b.x + z(11.0), b.y + (row - z(15.0)) / 2, z(15.0), if on { t.fg } else { t.muted });
            let page = self.web.page(id).and_then(|p| p.icon.clone()); let bin = tab.raw.get("chat").map(|c| self.agents.pick(c).harness).map(|h| (self.agents.ink(&h, ink), self.agents.bin(&h).to_owned()));
            let program = self.running.get(id).filter(|p| self.logos.has(p)).cloned();
            if let Some(p) = page { cv.logo(ix, iy, s, &crate::logos::Logo::Picture(p), ink); }
            else if let Some((c, g)) = bin.as_ref().and_then(|b| Some((b.0, self.logos.get(&b.1, s)?))) { cv.logo(ix, iy, s, g, c); }
            else if let Some(g) = program.as_ref().and_then(|p| self.logos.get(p, s)) { cv.logo(ix, iy, s, g, ink); }
            else { cv.icon(ix as f32 + 7.5 * k, b.y as f32 + 17.0 * k, if tab.web() { icon("globe-hemisphere-west") } else if !tab.plain() { CHAT } else { icon("terminal-window") }, 15.0 * k, ink, false); }
            // What tells tabs of one name apart: what runs there, or its folder.
            let more = self.running.get(id).cloned().or_else(|| tab.str("cwd").map(|c| crate::view::hidden(self, c))).unwrap_or_default(); let mw = cv.width(&more, REGULAR, 12.0 * k).min(b.w * 2 / 5); cv.fit(b.x + b.w - z(12.0) - mw, b.y + z(21.2), mw + 1, &more, REGULAR, 12.0 * k, t.dim);
            cv.fit(ix + z(26.0), b.y + z(21.6), b.x + b.w - ix - z(48.0) - mw, &crate::veil::tab(&tab), if on { MEDIUM } else { REGULAR }, 13.0 * k, if on { t.fg } else { t.muted });
        }
    }
}
