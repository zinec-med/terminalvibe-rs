//! Short messages at the bottom right. The newest stands in front, up to two older ones peek out behind it, and the mouse
//! over them fans them out; meanwhile their time stands still.
use crate::app::{Act, App, Hit, CLOSE};
use crate::font::{MEDIUM, REGULAR};
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::theme::mix;
use crate::view::wrap;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)] pub enum Kind { Plain, Good, Bad, Warn, Info, Busy }
pub struct Toast { id: u64, name: &'static str, kind: Kind, title: String, more: String, button: Option<(&'static str, Act)>, left: Option<Duration> }
#[derive(Default)] pub struct Toasts { list: Vec<Toast>, next: u64, at: Option<Instant>, open: bool }
const SHOWN: usize = 3;

impl Toast {
    pub fn new(kind: Kind, title: impl Into<String>) -> Toast { Toast { id: 0, name: "", kind, title: title.into(), more: String::new(), button: None, left: (kind != Kind::Busy).then_some(Duration::from_secs(4)) } }
    /// Another one of this name takes its place.
    pub fn named(self, name: &'static str) -> Toast { Toast { name, ..self } }
    pub fn more(self, t: &str) -> Toast { Toast { more: t.into(), ..self } }
    /// A button to a tab.
    pub fn leads(self, tab: String) -> Toast { Toast { button: Some(("Show", Act::Go(tab))), ..self } }
    pub fn with(self, l: &'static str, act: Act) -> Toast { Toast { button: Some((l, act)), ..self } }
    pub fn lasting(self, ms: u64) -> Toast { Toast { left: Some(Duration::from_millis(ms)), ..self } }
}
impl Toasts {
    pub fn count(&self) -> usize { self.list.len() }
    pub fn any(&self) -> bool { !self.list.is_empty() }
    fn put(&mut self, t: Toast) {
        self.next += 1; let t = Toast { id: self.next, ..t };
        match self.list.iter_mut().find(|x| !t.name.is_empty() && x.name == t.name) { Some(x) => *x = t, None => self.list.insert(0, t) }
        self.list.truncate(30);
    }
    /// Time goes by. True: something is over. And when to look again.
    fn pass(&mut self, now: Instant) -> (bool, Option<Instant>) {
        let gone = now - self.at.replace(now).unwrap_or(now);
        let n = self.list.len();
        if !self.open { self.list.retain_mut(|t| { if let Some(l) = &mut t.left { *l = l.saturating_sub(gone); !l.is_zero() } else { true } }); }
        if self.list.is_empty() { (self.at, self.open) = (None, false); }
        (self.list.len() != n, if self.open { None } else { self.list.iter().filter_map(|t| t.left).min().map(|l| now + l) })
    }
}
impl App {
    /// A word on what just happened. A copy button that was clicked says it itself, by a check.
    pub fn say(&mut self, t: &str) {
        if t.starts_with("Copied") && !matches!(self.hover, crate::app::Hit::Item(_)) { let (x, y) = self.pointer(); if tv_ui::copied::mark(x as f32, y as f32, 14.0 * self.scale, crate::flow::success(&self.theme)) { self.all = true; for c in self.chats.values_mut() { c.news = true; } return; } }
        self.toast(Toast::new(Kind::Plain, t));
    }
    /// The check goes again.
    pub fn copied_tick(&mut self, now: Instant) -> Option<Instant> { let t = tv_ui::copied::until()?; if t > now { return Some(t); } self.all = true; for c in self.chats.values_mut() { c.news = true; } None }
    pub fn toast(&mut self, t: Toast) { self.toasts.pass(Instant::now()); self.toasts.put(t); self.all = true; }
    pub fn untoast(&mut self, name: &str) { self.toasts.list.retain(|t| t.name != name); self.all = true; }
    pub fn toasts_pass(&mut self, now: Instant) -> Option<Instant> { if !self.toasts.any() { return None; } let (gone, next) = self.toasts.pass(now); self.all |= gone; next }
    /// The mouse is over them, or no longer.
    pub fn toasts_over(&mut self, on: bool) { if self.toasts.any() && self.toasts.open != on { self.toasts.pass(Instant::now()); self.toasts.open = on; self.all = true; } }
    pub fn toast_click(&mut self, id: u64, button: bool) {
        let Some(i) = self.toasts.list.iter().position(|t| t.id == id) else { return };
        let t = self.toasts.list.remove(i); self.all = true;
        if self.toasts.list.is_empty() { self.toasts.open = false; }
        if let (true, Some((_, act))) = (button, t.button) { self.act(act, false); }
    }
}
pub fn paint(a: &mut App, cv: &mut Canvas) {
    let (t, k, (w, h)) = (a.theme.clone(), a.scale, a.size);
    let z = |v: f32| (v * k).round() as i32;
    let tw = z(356.0).min(w - z(32.0)); if tw < z(120.0) { return; }
    let (right, low, open) = (w - z(16.0), h - z(40.0), a.toasts.open);
    let good = t.palette[2]; let warn = t.palette[3];
    let mut hits = vec![];
    // Worked out from the front; painted from the back.
    let mut cards = vec![]; let (mut up, mut front) = (0, 0);
    for (i, x) in a.toasts.list.iter().take(SHOWN).enumerate() {
        let room = tw - z(32.0) - z(28.0) - if x.kind == Kind::Plain { 0 } else { z(26.0) } - x.button.as_ref().map_or(0, |b| cv.width(b.0, MEDIUM, 12.0 * k) + z(26.0));
        let (title, more) = (wrap(cv, &x.title, room, 13.0 * k), if x.more.is_empty() { vec![] } else { wrap(cv, &x.more, room, 12.0 * k) });
        let tall = (z(20.0) * title.len() as i32 + z(18.0) * more.len() as i32 + z(28.0)).min(h - z(60.0));
        if i == 0 { front = tall; }
        let r = if open { Rect::new(right - tw, low - up - tall, tw, tall) } else { let s = 1.0 - i as f32 * 0.05; let (sw, sh) = ((tw as f32 * s) as i32, (front as f32 * s) as i32); Rect::new(right - tw + (tw - sw) / 2, low - front + (front - sh) / 2 - z(14.0) * i as i32, sw, sh) };
        up += tall + z(14.0); cards.push((r, title, more));
    }
    for (i, (r, title, more)) in cards.into_iter().enumerate().rev() {
        let x = &a.toasts.list[i];
        cv.shadow(r, 10.0 * k, 12.0 * k, z(4.0), 0.2); cv.round(r, 10.0 * k, t.surface, 1.0, 4.0); cv.frame(r, 10.0 * k, k.max(1.0), t.line_side);
        hits.push((if open { Rect { h: r.h + z(15.0), ..r } } else { r }, Hit::Toast(x.id, 0)));
        if !open && i > 0 { continue; }
        let mut tx = r.x + z(17.0); let mid = r.y + r.h / 2;
        let (ic, c) = match x.kind { Kind::Plain => (0, 0), Kind::Good => (icon("check-circle"), good), Kind::Bad => (icon("x-circle"), t.error), Kind::Warn => (icon("warning"), warn), Kind::Info => (icon("info"), t.muted), Kind::Busy => (icon("circle-notch"), t.muted) };
        if ic != 0 { cv.icon(tx as f32 + 8.0 * k, mid as f32, ic, 16.0 * k, c, false); tx += z(26.0); }
        let mut y = r.y + z(14.0);
        for (lines, lh, sz, weight, c) in [(title, z(20.0), 13.0 * k, MEDIUM, t.fg), (more, z(18.0), 12.0 * k, REGULAR, t.muted)] {
            for l in lines { if y + lh > r.y + r.h { break; } let mut x = tx; for (p, _) in l { x += cv.text(x, y + (lh as f32 * 0.72) as i32, &p, weight, sz, c); } y += lh; }
        }
        let mut hot = |cv: &mut Canvas, b: Rect, hit: Hit, c: u32| { let h = a.hover == hit; if h { cv.round(b, 10.0 * k, c, 1.0, 4.0); } hits.push((b, hit)); h };
        let b = Rect::new(r.x + r.w - z(35.0), mid - z(12.0), z(24.0), z(24.0));
        let on = hot(cv, b, Hit::Toast(x.id, 1), t.hover); cv.icon(b.x as f32 + b.w as f32 / 2.0, mid as f32, CLOSE, 14.0 * k, if on { t.fg } else { t.muted }, false);
        if let Some((l, _)) = &x.button {
            let lw = cv.width(l, MEDIUM, 12.0 * k); let b = Rect::new(b.x - z(10.0) - lw - z(16.0), mid - z(12.0), lw + z(16.0), z(24.0));
            cv.round(b, 10.0 * k, t.accent, 1.0, 4.0); hot(cv, b, Hit::Toast(x.id, 2), mix(t.accent, 0xffffff, 0.15));
            cv.text(b.x + z(8.0), mid + z(4.3), l, MEDIUM, 12.0 * k, 0x0d1017);
        }
    }
    a.hits.append(&mut hits);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stack() {
        let (mut l, now) = (Toasts::default(), Instant::now()); let s = Duration::from_secs;
        l.put(Toast::new(Kind::Plain, "a").named("zoom").lasting(800)); l.pass(now); l.put(Toast::new(Kind::Busy, "b")); l.put(Toast::new(Kind::Bad, "c").named("zoom"));
        assert_eq!(l.list.iter().map(|t| &t.title[..]).collect::<String>(), "bc");
        assert_eq!(l.pass(now + s(3)), (false, Some(now + s(4)))); l.open = true; assert_eq!(l.pass(now + s(9)), (false, None)); l.open = false;
        assert_eq!(l.pass(now + s(11)), (true, None)); assert_eq!(l.list.len(), 1);
    }
}
