//! What an agent does in a page (its cursor and card, the light at the edges, the bar to ask one) where the page has a window
//! of its own: it goes on a see-through layer over that window. The page beneath goes on living, and no picture of it is needed.
//! Only the solid parts one can click are holes in the page's window, through which this window's own painting shows.
use crate::app::App;
use crate::paint::{Canvas, Rect, Under};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// A part of the page, and its pixels: how solid, then red, green and blue, each no more than that.
pub type Part = (Rect, Vec<u32>);
/// `new`: what was painted this time, in the window; the whole page or parts of it. `ink`: where something is on each layer.
#[derive(Default)] pub struct Lay { pub new: Vec<(String, Rect, bool, Vec<Rect>)>, ink: HashMap<String, Vec<Rect>>, px: Vec<u32>, holes: HashMap<String, Holes> }
/// The solid parts of a page: as they are now, since when, and those before.
#[derive(Default)] struct Holes { now: Vec<Rect>, at: Option<Instant>, old: Vec<Rect> }
/// So long after it was painted, it is on the screen for sure.
const SEEN: Duration = Duration::from_millis(60);
impl Lay {
    pub fn solid(&mut self, id: &str, l: Vec<Rect>) { let h = self.holes.entry(id.into()).or_default(); if h.now != l { let old = h.open(); (h.old, h.now, h.at) = (old, l, Some(Instant::now())); } }
    /// A hole opens once what it shows is there, and closes at once. Until then the layer shows the same.
    pub fn holes(&self, id: &str) -> Vec<Rect> { self.holes.get(id).map_or(vec![], Holes::open) }
    /// When one is due to open, and whether it is time.
    pub fn due(&mut self, now: Instant) -> (Option<Instant>, bool) { let mut any = false; for h in self.holes.values_mut() { if h.at.is_some_and(|t| t + SEEN <= now) { h.at = None; any = true; } } (self.holes.values().filter_map(|h| Some(h.at? + SEEN)).min(), any) }
}
impl Holes {
    fn open(&self) -> Vec<Rect> { if self.at.is_none() { return self.now.clone(); } self.now.iter().flat_map(|n| self.old.iter().map(|o| n.cut(o))).filter(|r| r.w > 0 && r.h > 0).collect() }
}

fn around(l: &[Rect]) -> Rect { l.iter().copied().reduce(|a, b| { let (x, y) = (a.x.min(b.x), a.y.min(b.y)); Rect::new(x, y, (a.x + a.w).max(b.x + b.w) - x, (a.y + a.h).max(b.y + b.h) - y) }).unwrap_or_default() }
/// What is solid of a box with round corners: strips that follow them, so that a button in a corner can be clicked as well.
pub fn solid(r: Rect, rad: f32) -> Vec<Rect> {
    let n = (rad.ceil() as i32).min(r.w / 2).min(r.h / 2).max(0); let mut l = vec![Rect { y: r.y + n, h: r.h - 2 * n, ..r }]; let step = (n / 8).max(1); let mut y = 0;
    while y < n { let h = step.min(n - y); let up = rad - y as f32; let x = (rad - (rad.powi(4) - up.powi(4)).max(0.0).sqrt().sqrt()).ceil() as i32; let s = Rect { x: r.x + x, w: r.w - 2 * x, y: r.y + y, h }; if s.w > 0 { l.push(s); l.push(Rect { y: r.y + r.h - y - h, ..s }); } y += h; }
    l.retain(|r| r.w > 0 && r.h > 0); l
}
/// The same painted on black and on white: how much of what is beneath shows through, and the color without that.
fn clear(black: u32, white: u32) -> u32 {
    let c = |v: u32, s: u32| v >> s & 255; let see = [16, 8, 0].map(|s| c(white, s).saturating_sub(c(black, s))).into_iter().max().unwrap(); let a = 255 - see;
    a << 24 | c(black, 16).min(a) << 16 | c(black, 8).min(a) << 8 | c(black, 0).min(a)
}
fn copy(px: &[u32], w: i32, r: Rect) -> Vec<u32> { (r.y..r.y + r.h).flat_map(|y| px[(y * w + r.x) as usize..][..r.w as usize].iter().map(|p| p & 0xffffff)).collect() }
fn fill(px: &mut [u32], w: i32, r: Rect, c: u32) { for y in r.y..r.y + r.h { px[(y * w + r.x) as usize..][..r.w as usize].fill(c); } }

impl App {
    /// Whether what an agent does there is on such a layer.
    pub fn laid(&self, id: &str) -> bool { (self.over.contains_key(id) || self.asks_open(id)) && self.web.slots.lays() && self.web.page(id).is_some_and(|p| p.direct && p.failed.is_none()) }
    /// All of that, as it is painted: on one color, then on the other.
    pub fn lay_on(&mut self, px: &mut [u32], id: &str, r: Rect, part: Rect) -> Vec<Rect> {
        let mut f = std::mem::replace(&mut self.fonts, crate::font::Fonts::none()); let whole = Rect::new(0, 0, self.size.0, self.size.1);
        let mut cv = Canvas::new(px, self.size.0, whole, &mut f); cv.under = vec![Under { id: id.into(), r, ..Default::default() }]; cv.dark = !self.blink_on;
        self.over_paint(&mut cv, id, r, part); self.pilot_paint(&mut cv, id, r, part); let l = std::mem::take(&mut cv.under[0].holes); drop(cv); self.fonts = f; l
    }
    /// The layers get what is new on them.
    pub fn lay_pages(&mut self) {
        let new = std::mem::take(&mut self.lay.new); let (w, h) = self.size; let whole = Rect::new(0, 0, w, h);
        for (id, r, all, parts) in new {
            if !self.laid(&id) || !self.web.slots.ready(&id) || r.w <= 0 || r.h <= 0 { continue; } let seen = r.cut(&whole);
            let mut px = std::mem::take(&mut self.lay.px); if px.len() != (w * h) as usize { px = vec![0; (w * h) as usize]; }
            let mut parts: Vec<Rect> = parts.iter().map(|p| p.cut(&seen)).filter(|p| p.w > 0 && p.h > 0).collect(); let part = if all { seen } else { around(&parts) }; if part.w <= 0 { self.lay.px = px; continue; }
            let mut drawn = self.lay_on(&mut px, &id, r, part); drawn.extend(self.over_rim(&id, r)); let ink = self.lay.ink.entry(id.clone()).or_default();
            // All of it anew: also where something was before.
            if all { parts = std::mem::replace(ink, drawn.clone()); parts.extend(&drawn); parts = parts.iter().map(|p| p.cut(&seen)).filter(|p| p.w > 0 && p.h > 0).collect(); } else { ink.extend(&parts); if ink.len() > 200 { *ink = vec![around(ink)]; } }
            let black: Vec<Vec<u32>> = parts.iter().map(|p| copy(&px, w, *p)).collect(); for p in &parts { fill(&mut px, w, *p, 0xffffff); }
            self.lay_on(&mut px, &id, r, part);
            let l: Vec<Part> = parts.iter().zip(black).map(|(p, b)| (Rect { x: p.x - r.x, y: p.y - r.y, ..*p }, copy(&px, w, *p).into_iter().zip(b).map(|(w, b)| clear(b, w)).collect())).collect();
            for p in if all { &parts[..] } else { std::slice::from_ref(&part) } { fill(&mut px, w, *p, 0); } self.lay.px = px; self.web.slots.lay(&id, (r.w, r.h), l);
        }
        if self.lay.ink.is_empty() { return; } let gone: Vec<String> = self.lay.ink.keys().filter(|k| !self.laid(k)).cloned().collect(); for k in gone { self.lay.ink.remove(&k); self.lay.holes.remove(&k); self.web.slots.lift(&k); } if self.lay.ink.is_empty() { self.lay.px = vec![]; }
    }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn holes_wait() {
        let mut l = Lay::default(); let t = Instant::now(); let (a, b) = (Rect::new(0, 0, 10, 10), Rect::new(0, 5, 10, 10)); l.solid("p", vec![a]); assert!(l.holes("p").is_empty()); assert!(l.due(t).0.is_some()); assert!(l.due(t + SEEN * 2).1); assert_eq!(l.holes("p"), vec![a]);
        l.solid("p", vec![b]); assert_eq!(l.holes("p"), vec![Rect::new(0, 5, 10, 5)]); l.solid("p", vec![]); assert!(l.holes("p").is_empty());
    }
    #[test] fn see_through() {
        // Nothing there, something solid, and half of something red.
        assert_eq!(clear(0, 0xffffff), 0); assert_eq!(clear(0x102030, 0x102030), 0xff102030); assert_eq!(clear(0x800000, 0xff7f7f), 0x80800000);
        let l = solid(Rect::new(0, 0, 100, 50), 16.0); let on = |x, y| l.iter().any(|r| r.has(x, y)); assert!(!on(1, 1) && !on(99, 49) && on(50, 0) && on(50, 49) && on(0, 25) && on(9, 9) && on(90, 40)); assert!(solid(Rect::default(), 16.0).is_empty());
    }
}
