//! Scrolling without painting it all again, as browsers do it: what is on the screen already moves, and only the strip that comes
//! into sight is painted, with the bar beside it. Whatever scrolls says where (`Canvas::reel`); everything else is worked out here.
use crate::app::App;
use crate::paint::Rect;
pub use tv_ui::reel::*;

/// `TERMINALVIBE_CHECK=1`: every such picture is compared with one that is painted anew.
static CHECK: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("TERMINALVIBE_CHECK").is_some());

/// What has to be painted when `r` moved by `by` in `core`: the new strip, and what does not move above and under it. Those that touch are one.
fn bands(r: Rect, core: Rect, by: i32) -> Vec<Rect> {
    let band = |a: i32, b: i32| Rect { y: a, h: b - a, ..r }; let (end, low) = (r.y + r.h, core.y + core.h);
    let l = if by > 0 { [band(r.y, core.y), band(low - by, end)] } else { [band(r.y, core.y - by), band(low, end)] }; l.into_iter().filter(|b| b.h > 0).collect()
}
impl App {
    /// Is there nothing to paint but this?
    fn settled(&self) -> bool { !self.all && !self.near && !self.top && !self.repaint && !self.again && !self.beams && !self.news() }
    /// Something scrolls. If it is the only thing that is new, that is remembered instead of painting all.
    pub fn rolling(&mut self, f: impl FnOnce(&mut App)) { let calm = self.settled(); f(self); if calm && !self.near && !self.repaint && !self.again && !self.beams && (self.all || self.top) { (self.all, self.top) = (false, false); self.motion.roll = true; } }
    /// Paint what was scrolled since the last time. None: that is not all there is, or it can't be done so.
    pub fn rolled(&mut self, px: &mut [u32], age: u8) -> Option<Vec<Rect>> {
        if !std::mem::take(&mut self.motion.roll) { if *CHECK && self.motion.flow.is_some_and(|t| t > std::time::Instant::now()) { eprintln!("[roll] not asked: all={} near={} top={} repaint={} again={} beams={} news={}", self.all, self.near, self.top, self.repaint, self.again, self.beams, self.news()); } return None; }
        let over = self.sheet.is_some() || self.past.is_some(); let plain = self.settled() && age == 1 && self.menu.is_none() && self.dialog.is_none() && self.tip.is_none() && self.refer.is_none() && self.dropped_note.is_none() && self.attach_on.is_none() && self.lift.is_none() && !self.toasts.any() && !self.peek && (over || self.find.is_none()) && !self.motion.stirs();
        let done = if plain && (!over || self.motion.behind.on && self.motion.behind.px.len() == px.len() && (self.sheet.is_none() || self.motion.behind.frost)) { self.roll_on(px) } else { None };
        // What was asked for is painted in the usual way.
        if done.is_none() { if over { self.top = true; } else { self.all = true; } } else if *CHECK && !px.is_empty() { self.compare(px, done.as_ref().unwrap()); }
        done
    }
    fn roll_on(&mut self, px: &mut [u32]) -> Option<Vec<Rect>> { if let (true, Some(d)) = (px.is_empty(), &mut self.fonts.deck) { d.way = crate::deck::Way::Part; } let l = self.roll_on_(px); if let Some(d) = &mut self.fonts.deck { d.way = crate::deck::Way::Aside; } l }
    fn roll_on_(&mut self, px: &mut [u32]) -> Option<Vec<Rect>> {
        let (w, none) = (self.size.0, Rect::new(0, 0, 0, 0)); let (old, bars, beam) = (std::mem::take(&mut self.reels), self.areas.clone(), self.beam.take());
        // First without a pixel: where everything is now.
        let t0 = std::time::Instant::now(); crate::view::again(self, px, none); let t1 = t0.elapsed(); let new = self.reels.clone(); let bad = new.is_empty() || new.len() != old.len() || new.iter().zip(&old).any(|(a, b)| (a.r, a.core) != (b.r, b.core) || (a.top - b.top).abs() >= a.core.h * 3 / 4) || self.again || self.all;
        let still = |a: &crate::paint::Area| !new.iter().any(|n| { let c = n.r.cut(&a.r); c.w > 0 && c.h > 0 }); let odd = self.areas.len() != bars.len() || self.areas.iter().zip(&bars).any(|(a, b)| a.r != b.r || a.tall != b.tall || a.top != b.top && still(a));
        let moved: Vec<(crate::roll::Reel, i32)> = new.iter().zip(&old).filter(|(a, b)| a.top != b.top).map(|(a, b)| (*a, a.top - b.top)).collect();
        // At its end already: there is nothing to do.
        if !bad && !odd && moved.is_empty() { self.beam = beam; return Some(vec![Rect::new(0, 0, 1, 1)]); }
        if *CHECK && (bad || odd) { eprintln!("[roll] no: again={} all={} reels {old:?} -> {new:?} bars {bars:?} -> {:?}", self.again, self.all, self.areas); }
        if bad || odd || beam.as_ref().is_some_and(|b| moved.iter().any(|m| { let c = m.0.r.cut(&b.0); c.w > 0 && c.h > 0 })) { self.beam = None; return None; }
        let mut hurt = vec![]; let mut l = vec![]; for (m, by) in &moved {
            if let (true, Some(d)) = (px.is_empty(), &mut self.fonts.deck) { d.shift(m.core, *by); } else { shift(px, w, m.core, *by); } hurt.push(m.r); l.extend(bands(m.r, m.core, *by));
            // Its bar: the column it is in.
            for a in &self.areas { let c = a.r.cut(&m.r); if c.w > 0 && c.h > 0 && a.tall > 0 { let x = a.thumb.x - 1; l.push(Rect { x, w: a.thumb.x + a.thumb.w + 1 - x, y: m.r.y.min(a.r.y), h: (m.r.y + m.r.h).max(a.r.y + a.r.h) - m.r.y.min(a.r.y) }.cut(&Rect::new(0, 0, w, self.size.1))); } }
        }
        hurt.extend(l.iter().filter(|r| !moved.iter().any(|m| m.0.r.cut(r) == **r)).copied().collect::<Vec<_>>());
        let t2 = t0.elapsed(); let n = l.len(); for r in &l { crate::view::again(self, px, *r); } if *crate::FRAMES { crate::note(format!("[part] look={:.2} move={:.2} strips={:.2} n={n}", t1.as_secs_f64() * 1e3, (t2 - t1).as_secs_f64() * 1e3, (t0.elapsed() - t2).as_secs_f64() * 1e3)); } self.beam = beam; self.all = false; Some(hurt)
    }
    fn compare(&mut self, px: &[u32], did: &[Rect]) {
        let mut all = px.to_vec(); let beam = self.beam.take(); let over = self.sheet.is_some() || self.past.is_some(); if over { self.top = true; } else { self.all = true; } crate::view::paint(self, &mut all, 1); (self.top, self.all) = (false, false); self.beam = beam;
        let (w, mut n, mut b) = (self.size.0, 0, (i32::MAX, i32::MAX, 0, 0)); for (i, (p, q)) in px.iter().zip(&all).enumerate() { if p != q { let (x, y) = (i as i32 % w, i as i32 / w); n += 1; b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y)); } }
        eprintln!("[roll] {} {n} {b:?} {did:?}", if n == 0 { "same" } else { "WRONG" });
    }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn moves() {
        let mut px: Vec<u32> = (0..40).collect(); let r = Rect::new(1, 2, 2, 6); shift(&mut px, 4, r, 2); assert_eq!((px[9], px[10], px[8], px[11], px[21], px[25]), (17, 18, 8, 11, 29, 25)); // up by two rows, only there
        let mut px: Vec<u32> = (0..40).collect(); shift(&mut px, 4, r, -1); assert_eq!((px[9], px[13], px[29], px[33]), (9, 9, 25, 33));
        assert_eq!(bands(Rect::new(0, 10, 5, 100), Rect::new(0, 10, 5, 80), 7), [Rect::new(0, 83, 5, 27)]); assert_eq!(bands(Rect::new(0, 10, 5, 100), Rect::new(0, 10, 5, 80), -7), [Rect::new(0, 10, 5, 7), Rect::new(0, 90, 5, 20)]);
    }
}
