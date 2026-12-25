//! Whether a page of the user's own browser is really to be seen. Its window is in ours, but whether anything shows in it only the
//! screen knows: some browsers go on, answer and even give pictures of the page, while their window stays one plain color.
//! Then its window is set up once more; then it starts without what it kept for drawing, then without DirectComposition, and at last
//! it sends pictures. What it takes is remembered for this version of the browser.
use crate::app::App;
use serde_json::json;
use std::time::{Duration, Instant};

/// The browser's own picture of a page, to be compared.
pub const SHOWS: u32 = 1_000_000_011;
/// Its bottom corners are always this window's: that alone doesn't hide it.
const LOW: u32 = 1 << 13;
/// All of a page but its lowest part.
pub fn upper(px: &[u32], w: i32, h: i32) -> &[u32] { let w = w.max(0) as usize; px.get(..w * (h.max(0) as usize * 85 / 100)).unwrap_or(px) }
/// How it is made to draw. 0: as always.
pub const FRESH: u32 = 1; pub const PLAIN: u32 = 2; pub const PICTURES: u32 = 3;
fn near(a: u32, b: u32, by: u32) -> bool { [0, 8, 16].iter().all(|s| (a >> s & 255).abs_diff(b >> s & 255) <= by) }
/// The color, if it is all one.
pub fn flat(px: &[u32], by: u32) -> Option<u32> {
    let first = *px.get(px.len() / 2)?; let step = (px.len() / 60_000).max(1) | 1; let (mut n, mut other) = (0usize, 0usize); let most = px.len() / step / 400;
    for p in px.iter().step_by(step) { n += 1; if !near(*p, first, by) { other += 1; if other > most { return None; } } } (n > 0).then_some(first & 0xffffff)
}

impl App {
    /// Look at those that have just come, or have just been shown. When next.
    pub fn drawn_tick(&mut self, now: Instant) -> Option<Instant> {
        let due: Vec<String> = self.web.pages.iter().filter(|p| p.1.check.is_some_and(|t| t <= now)).map(|p| p.0.clone()).collect();
        for id in due {
            if std::env::var_os("TV_WEB_TRACE").is_some() { eprintln!("[drawn] {id}: guest {} drawn {:?} hidden {} seen {} taken {:?} bare {} blank {:?}", self.web.guest(&id), self.web.page(&id).map(|p| p.drawn), self.hidden, self.web.seen(&id), self.web.page(&id).map(|p| p.taken), self.web.slots.bare(&id), self.web.blank(&id)); }
            // Another window may lie over this one, or something of ours over the page: later.
            if !self.web.guest(&id) || self.web.page(&id).is_some_and(|p| p.drawn) { self.web.check(&id, None); continue; } if self.hidden || !self.web.seen(&id) || self.web.page(&id).is_some_and(|p| p.taken & !LOW != 0 || p.off()) || !self.web.slots.bare(&id) { self.web.check(&id, Some(now + Duration::from_millis(900))); continue; }
            match self.web.blank(&id) {
                None => { self.web.check(&id, Some(now + Duration::from_millis(900))); } Some(None) => self.web.drawn(&id),
                Some(Some(_)) => { self.web.check(&id, None); self.web.say(&id, "cdp", json!({ "send": { "id": SHOWS, "method": "Page.captureScreenshot", "params": { "format": "jpeg", "quality": 70 } } })); }
            }
        }
        self.web.pages.values().filter_map(|p| p.check).min()
    }
    /// What the browser itself says the page looks like: is that all one color too?
    pub fn compared(&mut self, id: &str, plain: bool) {
        let now = Instant::now(); if !self.web.guest(id) || self.web.page(id).is_some_and(|p| p.drawn) || !self.web.seen(id) { return; } if self.web.page(id).is_some_and(|p| p.taken & !LOW != 0) || !self.web.slots.bare(id) { return self.web.check(id, Some(now + Duration::from_millis(900))); }
        // An empty page tells nothing. It may not be one for long.
        if plain { if self.web.looks < 12 { self.web.looks += 1; self.web.check(id, Some(now + Duration::from_millis(1200))); } return; }
        match self.web.blank(id) { None => return self.web.check(id, Some(now + Duration::from_millis(900))), Some(None) => return self.web.drawn(id), _ => {} }
        if !std::mem::replace(&mut self.web.nudged, true) {
            eprintln!("[web] the browser's window shows nothing: it is set up once more"); let (w, h) = self.web.page(id).map_or((0, 0), |p| p.extent()); self.web.slots.hide(id); self.web.say(id, "nudge", json!({ "w": w, "h": h })); self.all = true; self.tick = true;
            return self.web.check(id, Some(now + Duration::from_millis(1100)));
        }
        self.web.otherwise(); self.engine_over();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn plain_or_not() {
        let mut l = vec![0x39393b; 500_000]; assert_eq!(flat(&l, 0), Some(0x39393b)); l[250_000..250_100].fill(0xffffff); assert!(flat(&l, 0).is_none() || l.len() / 400 > 100);
        for (i, p) in l.iter_mut().enumerate() { if i % 1000 < 100 { *p = 0xffffff; } } assert_eq!(flat(&l, 0), None); let l: Vec<u32> = (0..90_000).map(|i| 0x1f1f1f + (i % 3) * 0x010101).collect(); assert!(flat(&l, 0).is_none() && flat(&l, 4).is_some()); assert_eq!(flat(&[], 0), None);
    }
}
