//! What moves: fades, windows that grow out of the page, scrolling that glides, tabs that follow the mouse.
//! The window is painted as it will be; what changed is then blended from what it was, so nothing else has to know.
use crate::app::{App, Drag, Hit};
use crate::deck::{self, Deck};
use crate::paint::{Canvas, Rect};
use crate::scroll::{Ease, Fingers, Fling, How};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// What stands over the window: when this changes, something opened or closed.
#[derive(Clone, Copy, PartialEq, Default)] struct Sig { sheet: bool, ask: bool, menu: bool, tip: bool, toasts: usize }
/// `spots`: where; `from` and `to`: their pixels, one spot after the other. `grow`: a window that opens (true) or closes.
pub struct Fade { spots: Vec<Rect>, from: Vec<u32>, to: Vec<u32>, grow: Option<(Rect, bool)>, turn: bool, at: Instant, ms: f32 }
/// The window without what is over it, so that only that needs painting. `frost`: it is already dimmed for a sheet.
#[derive(Default)] pub struct Behind { pub px: Vec<u32>, pub hits: usize, pub on: bool, pub frost: bool, pub at: Option<Instant> }
/// What follows the mouse: its picture, where it was taken hold of, and where it is.
pub struct Ghost { w: i32, h: i32, px: Vec<u32>, grab: (i32, i32), y: f32, to: f32, tab: bool }
pub struct Glide { pub on: Hit, pub how: How, done: (i32, i32) }
struct Half { now: [f32; 4], to: [f32; 4], a: f32, on: bool }
pub struct Slide { from: f32, to: f32, at: Instant }
impl Slide { fn now(&self) -> i32 { (self.from + (self.to - self.from) * swift(self.at.elapsed().as_secs_f32() / 0.2)).round() as i32 } }
#[derive(Default)] pub struct Show { old: Vec<u32>, sig: Sig, pub fade: Option<Fade>, layers: Vec<(Rect, Vec<u32>)>, size: (i32, i32), panel: Option<Rect> }
pub struct Motion { /** Where something is dragged about, over all the rest. */ pub laid: Vec<Rect>,
    /// Until when things move under the hand: they scroll, or a side is pulled.
    pub flow: Option<Instant>, pub on: bool, pub frame: Duration, /** When the last step was shown, on the screen's clock. The window may be on another screen now. */ beat: Option<Instant>, pub moved: bool, pub only: bool, pub moves: bool, /** Something was scrolled, and that is all. */ pub roll: bool, next: Instant, last: Instant,
    pub show: Show, pub behind: Behind, pub glide: Option<Glide>, pub even: Option<(Hit, crate::scroll::Even)>, pub ghost: Option<Ghost>, half: Option<Half>, sides: [Option<Slide>; 2], /** The sidebar that comes while the mouse is over it. */ pub peep: Option<Slide>,
    live: bool, tabs: HashMap<String, (f32, f32)>,
    /// Two fingers: when they last moved, what they move, how they did just now, and what is left over of a pixel, a page's pixel, a line.
    /// What is there was scrolled since it was painted: nothing of the old picture may shine through. Until when the row under the mouse stays the one it was.
    pub slid: bool, pub quiet: Option<Instant>,
    pub fingers: Fingers, pub on_it: Option<Hit>, pub rest: (f32, f32), pub page: (f32, f32), pub dots: f32,
    /// Where a tab let go in a bar would come: the place in the list, and where that starts.
    pub bars: HashMap<String, Vec<(usize, i32)>>,
}
impl Motion {
    pub fn halved(&self) -> bool { self.half.is_some() } /** Something is painted over the window, or fades. */ pub fn stirs(&self) -> bool { self.show.fade.is_some() || !self.show.layers.is_empty() || self.ghost.is_some() || self.half.is_some() || self.live || self.peep.is_some() || self.sides.iter().any(Option::is_some) } #[cfg(windows)] pub fn step(&mut self) { self.next = Instant::now(); } }
impl Motion {
    /// The time a step is for. Waking up is a little early or late each time, but the screen is not: steps that take the time as it is are uneven, and that is seen.
    /// So time goes in whole pictures of the screen, and follows the real one slowly.
    fn on_beat(&mut self, now: Instant) -> Instant {
        let f = self.frame.as_secs_f64(); let t = match self.beat { Some(b) if now + self.frame / 2 > b && now.saturating_duration_since(b) < self.frame * 5 => { let late = now.saturating_duration_since(b).as_secs_f64() - b.saturating_duration_since(now).as_secs_f64(); let n = (late / f).round().max(0.0); let off = late - n * f; let go = n * f + off * 0.08; if go >= 0.0 { b + Duration::from_secs_f64(go) } else { b } } _ => now }; self.beat = Some(t); t
    }
}
impl Default for Motion { fn default() -> Motion { let n = Instant::now(); Motion { laid: vec![], flow: None, on: !still(), frame: Duration::from_millis(16), beat: None, moved: false, only: false, moves: false, roll: false, next: n, last: n, show: Show::default(), behind: Behind::default(), glide: None, even: None, ghost: None, half: None, sides: [None, None], peep: None, live: false, tabs: HashMap::new(), bars: HashMap::new(), slid: false, quiet: None, fingers: Fingers::default(), on_it: None, rest: (0.0, 0.0), page: (0.0, 0.0), dots: 0.0 } } }

/// The system was told to keep still.
fn still() -> bool {
    #[cfg(windows)] {
        #[link(name = "user32")] extern "system" { fn SystemParametersInfoW(what: u32, n: u32, v: *mut core::ffi::c_void, f: u32) -> i32; }
        let mut on: i32 = 1; unsafe { SystemParametersInfoW(0x1042, 0, (&mut on as *mut i32).cast(), 0); } on == 0
    }
    // What GTK's programs, Chromium too, go by.
    #[cfg(not(windows))] {
        std::thread::spawn(|| if std::process::Command::new("gsettings").args(["get", "org.gnome.desktop.interface", "enable-animations"]).stderr(std::process::Stdio::null()).output().is_ok_and(|o| o.stdout.starts_with(b"false")) { STILL.store(true, SeqCst); });
        let d = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| tv_core::util::home().join(".config"), Into::into); ["gtk-4.0", "gtk-3.0"].iter().find_map(|v| tells_still(&std::fs::read_to_string(d.join(v).join("settings.ini")).ok()?)) == Some(true)
    }
}
#[cfg(not(windows))] fn tells_still(ini: &str) -> Option<bool> { ini.lines().rev().find_map(|l| { let (k, v) = l.split_once('=')?; (k.trim() == "gtk-enable-animations").then(|| matches!(v.trim(), "false" | "0" | "False" | "FALSE")) }) }
#[cfg(not(windows))] static STILL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(not(windows))] use std::sync::atomic::Ordering::SeqCst;
/// CSS's `cubic-bezier`: how far, for how much of the time.
pub fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    if t <= 0.0 { return 0.0; } if t >= 1.0 { return 1.0; }
    let f = |a: f32, b: f32, s: f32| { let r = 1.0 - s; 3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s };
    let (mut lo, mut hi) = (0.0, 1.0); for _ in 0..18 { let m = (lo + hi) / 2.0; if f(x1, x2, m) < t { lo = m; } else { hi = m; } }
    f(y1, y2, (lo + hi) / 2.0)
}
pub fn out(t: f32) -> f32 { bezier(0.0, 0.0, 0.58, 1.0, t) }
pub fn swift(t: f32) -> f32 { bezier(0.2, 0.8, 0.2, 1.0, t) }
fn ease(t: f32) -> f32 { bezier(0.25, 0.1, 0.25, 1.0, t) }
#[inline(always)] fn blend(a: u32, b: u32, t: u32) -> u32 { let i = 256 - t; (((a & 0xff00ff) * i + (b & 0xff00ff) * t) >> 8 & 0xff00ff) | (((a & 0xff00) * i + (b & 0xff00) * t) >> 8 & 0xff00) }
fn take(px: &[u32], w: i32, r: Rect, to: &mut Vec<u32>) { for y in r.y..r.y + r.h { let s = (y * w + r.x) as usize; to.extend_from_slice(&px[s..s + r.w as usize]); } }
fn put(px: &mut [u32], w: i32, r: Rect, from: &[u32]) { for (n, y) in (r.y..r.y + r.h).enumerate() { let s = (y * w + r.x) as usize; px[s..s + r.w as usize].copy_from_slice(&from[n * r.w as usize..][..r.w as usize]); } }
/// Where two pictures differ, in tiles.
fn differ(a: &[u32], b: &[u32], w: i32, within: &[Rect]) -> Vec<Rect> {
    const N: i32 = 16; let mut out: Vec<Rect> = vec![];
    for q in within { let mut above: Vec<Rect> = vec![]; let mut y = q.y; while y < q.y + q.h {
        let h = N.min(q.y + q.h - y); let mut runs: Vec<Rect> = vec![]; let mut x = q.x;
        // A row of tiles that is the same all over is skipped at once.
        if (y..y + h).any(|y| { let s = (y * w + q.x) as usize; a[s..s + q.w as usize] != b[s..s + q.w as usize] }) { while x < q.x + q.w {
            let n = N.min(q.x + q.w - x); if (y..y + h).any(|y| { let s = (y * w + x) as usize; a[s..s + n as usize] != b[s..s + n as usize] }) { match runs.last_mut() { Some(r) if r.x + r.w == x => r.w += n, _ => runs.push(Rect::new(x, y, n, h)) } } x += n;
        } }
        let mut now = vec![]; for r in runs { if let Some(i) = above.iter().position(|o| o.x == r.x && o.w == r.w) { let mut o = above.swap_remove(i); o.h += r.h; now.push(o); } else { now.push(r); } }
        out.append(&mut above); above = now; y += h;
    } out.append(&mut above); }
    out
}
/// The same with the graphics card: see deck.rs.
impl Fade {
    /// As it is now, that is what it goes to.
    fn learn_card(&self, d: &mut Deck) { for r in &self.spots { d.keep_of(deck::TO, *r); } }
    fn settle_card(&self, d: &mut Deck) { for r in &self.spots { d.back_of(deck::TO, *r); } }
    fn paint_card(&self, d: &mut Deck) {
        let t = self.at.elapsed().as_secs_f32() * 1000.0 / self.ms; let f = if self.turn { out(t) } else { ease(t) }; let all = d.all();
        for r in &self.spots { d.back_of(deck::FROM, *r); d.copy(deck::TO, all, r.cut(&all), 0.0, f); }
        let Some((r, opens)) = self.grow else { return }; let k = swift(t); let s = if opens { 0.96 + 0.04 * k } else { 1.0 - 0.04 * k }; let (big, flat, f) = if opens { (deck::TO, deck::FROM, f) } else { (deck::FROM, deck::TO, 1.0 - f) };
        let (cx, cy) = (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0); let r = r.inset(-2).cut(&all); d.back_of(flat, r); d.quad(r, [cx, cy, 0.0, 0.0], [s, 0.0, 0.0, 0.0], 0, f, deck::GROW, big);
    }
}
impl Fade {
    /// These places don't fade: they are at once as they are now.
    fn lit(&mut self, px: &[u32], w: i32, l: &[Rect]) { let mut i = 0usize; for r in &self.spots { for q in l { let q = q.cut(r); for y in q.y..q.y + q.h.max(0) { if q.w <= 0 { break; } let a = i + ((y - r.y) * r.w + q.x - r.x) as usize; let b = (y * w + q.x) as usize; self.from[a..a + q.w as usize].copy_from_slice(&px[b..b + q.w as usize]); } } i += (r.w * r.h) as usize; } }
    fn over(&self) -> bool { self.at.elapsed().as_secs_f32() * 1000.0 >= self.ms }
    fn settle(&self, px: &mut [u32], w: i32) { let mut at = 0; for r in &self.spots { let n = (r.w * r.h) as usize; put(px, w, *r, &self.to[at..at + n]); at += n; } }
    fn learn(&mut self, px: &[u32], w: i32) { self.to.clear(); for r in &self.spots { take(px, w, *r, &mut self.to); } }
    fn paint(&self, px: &mut [u32], w: i32) {
        let t = self.at.elapsed().as_secs_f32() * 1000.0 / self.ms; let e = if self.turn { out(t) } else { ease(t) }; let f = (e * 256.0) as u32; let mut at = 0;
        for r in &self.spots { for y in r.y..r.y + r.h { let s = (y * w + r.x) as usize; let n = r.w as usize; for ((d, a), b) in px[s..s + n].iter_mut().zip(&self.from[at..at + n]).zip(&self.to[at..at + n]) { *d = blend(*a, *b, f); } at += n; } }
        // The window itself is a little smaller at first, or at the end.
        let Some((r, opens)) = self.grow else { return }; let Some(all) = self.spots.first() else { return }; let k = swift(t); let s = if opens { 0.96 + 0.04 * k } else { 1.0 - 0.04 * k };
        let (big, flat, f) = if opens { (&self.to, &self.from, f) } else { (&self.from, &self.to, 256 - f) }; let (cx, cy) = (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0); let r = r.inset(-2).cut(all); let step = (65536.0 / s) as i64;
        for y in r.y..r.y + r.h {
            let v = (((y as f32 + 0.5 - cy) / s + cy - 0.5).clamp(0.0, (all.h - 2) as f32) * 256.0) as i64; let (y0, fy) = ((v >> 8) as usize, (v & 255) as u32); let (l0, l1) = (&big[y0 * w as usize..][..w as usize], &big[(y0 + 1) * w as usize..][..w as usize]);
            let mut u = (((r.x as f32 + 0.5 - cx) / s + cx - 0.5) * 65536.0) as i64; let row = (y * w) as usize;
            for x in r.x..r.x + r.w { let q = u.clamp(0, ((w - 2) as i64) << 16); let (x0, fx) = ((q >> 16) as usize, (q >> 8 & 255) as u32); let c = blend(blend(l0[x0], l0[x0 + 1], fx), blend(l1[x0], l1[x0 + 1], fx), fy); px[row + x as usize] = blend(flat[row + x as usize], c, f); u += step; }
        }
    }
}

impl App {
    pub fn flows(&mut self) { self.motion.flow = Some(Instant::now() + Duration::from_millis(250)); }
    pub fn flowing(&self) -> bool { self.motion.flow.is_some_and(|t| t > Instant::now()) || self.motion.glide.is_some() || self.sliding() }
    pub fn animates(&self) -> bool { #[cfg(not(windows))] if STILL.load(SeqCst) { return false; } self.motion.on && self.set["animationsEnabled"] != false }
    fn sig(&self) -> Sig { Sig { sheet: self.sheet.is_some(), ask: self.dialog.is_some(), menu: self.menu.is_some(), tip: self.tip.is_some(), toasts: self.toasts.count() } }
    /// Only what is over the window has changed.
    pub fn atop(&mut self) { self.top = true; }
    /// Paint the window, and what moves in it. Empty: all of it is new.
    pub fn present(&mut self, px: &mut [u32], age: u8) -> Vec<Rect> {
        let w = self.size.0; let whole = Rect::new(0, 0, w, self.size.1);
        // Something that was scrolled is.
        if self.motion.show.size == self.size && self.motion.show.sig == self.sig() { if let Some(l) = self.rolled(px, age) { self.motion.only = false; self.motion.moves = false; self.motion.slid = false; return l; } } else if std::mem::take(&mut self.motion.roll) { self.all = true; self.top = true; }
        // A caret that blinks is all there is to paint.
        if std::mem::take(&mut self.beams) {
            let calm = age == 1 && !self.all && !self.near && !self.top && !self.repaint && !self.news() && !self.motion.only && !self.motion.moves && self.motion.show.fade.is_none() && self.motion.show.layers.is_empty() && self.motion.show.sig == self.sig() && self.motion.show.size == self.size;
            if let (true, Some((r, below, ink))) = (calm, &self.beam) { let (r, n) = (*r, r.w as usize); for (i, y) in (r.y..r.y + r.h).enumerate() { if px.is_empty() { break; } let l = &mut px[(y * w + r.x) as usize..][..n]; if self.blink_on { l.fill(*ink); } else { l.copy_from_slice(&below[i * n..][..n]); } } if let (true, Some(d)) = (px.is_empty(), &mut self.fonts.deck) { if self.blink_on { d.quad(r, [0.0; 4], [0.0; 4], *ink, 1.0, deck::FILL, 0); } else { d.back(deck::BEAM, r); } } return vec![r]; }
            self.top = true; if self.sheet.is_none() && self.dialog.is_none() && self.menu.is_none() && self.past.is_none() && self.find.is_none() { self.all = true; }
        }
        let mut s = std::mem::take(&mut self.motion.show); let on = self.animates(); let fresh = age == 0 || s.size != self.size; let only = std::mem::take(&mut self.motion.only) && !fresh; self.motion.moves = false;
        for (id, r) in self.snap_pages() { let mut f = std::mem::replace(&mut self.fonts, crate::font::Fonts::none()); let laid = self.laid(&id); let mut cv = Canvas::new(px, w, whole, &mut f); if let Some(c) = self.web.page(&id).and_then(|p| p.pic.as_ref()) { c.page(&mut cv, &id, r.x, r.y, r, true, &[Rect::new(0, 0, c.w, c.h)]); } if laid { self.over_paint(&mut cv, &id, r, r); self.pilot_paint(&mut cv, &id, r, r); } drop(cv); self.fonts = f; }
        if fresh { s.fade = None; s.layers.clear(); s.size = self.size; self.motion.behind.on = false; }
        let mut hurt: Vec<Rect> = vec![]; let card = px.is_empty() && self.fonts.deck.is_some(); for (i, (r, below)) in s.layers.drain(..).enumerate().rev().collect::<Vec<_>>() { if card { self.deck().back(deck::LAYER + i as u64, r); } else { put(px, w, r, &below); } hurt.push(r); }
        let sig = self.sig(); let was = std::mem::replace(&mut s.sig, sig); let slid = std::mem::take(&mut self.motion.slid); let soft = std::mem::take(&mut self.soft) && !slid; let hard = self.all && !soft;
        // How it opens or closes: `ms`, and whether it grows.
        let turn = if fresh || !on || was == sig { None } else if was.sheet != sig.sheet || was.ask != sig.ask { Some((180.0, Some(sig.sheet && !was.sheet || sig.ask && !was.ask))) } else if was.menu != sig.menu { Some((120.0, None)) } else if was.toasts != sig.toasts { Some((160.0, None)) } else if was.tip != sig.tip { Some((100.0, None)) } else { None };
        let keep = on && !fresh && (soft || turn.is_some()); if keep { if card { self.deck().keep_of(deck::OLD, whole); } else { s.old.clear(); s.old.extend_from_slice(px); } }
        if let Some(f) = &s.fade { if only {} else if card { f.settle_card(self.deck()); } else { f.settle(px, w); } }
        self.haunt(px);
        let mut all = false;
        if !only {
            let before = s.panel.take(); if card { self.deck().way = deck::Way::Part; } let d = crate::view::paint(self, px, age); if card { self.deck().way = deck::Way::Aside; } all = d.0; if !all { hurt.extend(&d.1); }
            let mut near = d.1; near.retain(|r| r.w > 0 && r.h > 0); for r in &mut near { *r = r.cut(&whole); } if all { near = vec![whole]; }
            s.panel = self.hits.iter().rev().find(|h| matches!(h.1, Hit::Sheet(0) | Hit::Inside)).map(|h| h.0).filter(|_| sig.sheet || sig.ask);
            // What the mouse brought is gone at once when it leaves.
            let mut pops = std::mem::take(&mut self.pops); let new = std::mem::take(&mut self.popped); let mut quick = self.lit(); quick.extend(pops.iter().chain(&new).copied()); pops.retain(|r| !near.iter().any(|n| { let c = n.cut(r); c.w > 0 && c.h > 0 })); pops.extend(new); self.pops = pops;
            if let Some((ms, grow)) = turn {
                let grow = grow.and_then(|opens| Some((if opens { s.panel } else { before }?, opens))).filter(|g| g.0.w < w && g.0.h < whole.h && g.0.w > self.z(280.0));
                let spots = if grow.is_some() || card { vec![whole] } else { differ(&s.old, px, w, &[whole]) }; let mut f = Fade { spots, from: vec![], to: vec![], grow, turn: true, at: Instant::now(), ms }; if card { let d = self.deck(); d.ops.push(deck::Op::Pass(deck::OLD, deck::FROM, whole)); f.learn_card(d); } else { for r in &f.spots { take(&s.old, w, *r, &mut f.from); } f.learn(px, w); } s.fade = Some(f);
            } else if let (true, Some(f)) = (card, s.fade.as_ref().filter(|f| f.turn || !soft && !hard)) { f.learn_card(self.deck()); }
            else if card && soft && keep {
                let spots = self.deck().differ(&near); let area: i64 = spots.iter().map(|r| r.w as i64 * r.h as i64).sum(); let spots = if area * 5 > w as i64 * whole.h as i64 { vec![] } else { spots };
                let f = Fade { spots, from: vec![], to: vec![], grow: None, turn: false, at: Instant::now(), ms: 150.0 }; let d = self.deck(); for r in &f.spots { d.ops.push(deck::Op::Pass(deck::OLD, deck::FROM, *r)); for q in &quick { d.keep_of(deck::FROM, q.cut(r)); } } f.learn_card(d); s.fade = if f.spots.is_empty() { None } else { Some(f) };
            } else if s.fade.as_ref().is_some_and(|f| f.turn) { s.fade.as_mut().unwrap().learn(px, w); }
            else if soft && keep {
                let spots = differ(&s.old, px, w, &near); let area: i64 = spots.iter().map(|r| r.w as i64 * r.h as i64).sum();
                s.fade = if spots.is_empty() || area * 6 > w as i64 * whole.h as i64 { None } else { let mut f = Fade { spots, from: vec![], to: vec![], grow: None, turn: false, at: Instant::now(), ms: 150.0 }; for r in &f.spots { take(&s.old, w, *r, &mut f.from); } f.lit(px, w, &quick); f.learn(px, w); Some(f) };
            } else if hard { s.fade = None; } else if let Some(f) = &mut s.fade { f.learn(px, w); }
        }
        // Asked once: were its time up only after it is painted, it would stay as it is then, not quite there.
        if let Some(f) = &s.fade { let over = f.over(); match (card, over) { (true, true) => f.settle_card(self.deck()), (true, _) => f.paint_card(self.deck()), (_, true) => f.settle(px, w), _ => f.paint(px, w) } if f.spots.first() == Some(&whole) { all = true; } else { hurt.extend(&f.spots); } if over { s.fade = None; } }
        self.floats(px, &mut s, &mut hurt); self.motion.show = s; if all { vec![] } else if hurt.is_empty() { vec![Rect::new(0, 0, 1, 1)] } else { hurt }
    }
    fn deck(&mut self) -> &mut Deck { self.fonts.deck.as_mut().unwrap() }
    /// What the mouse is on: that lights up at once and only fades out. Fading in, it would trail behind the mouse.
    fn lit(&self) -> Vec<Rect> { let (x, y) = self.pointer(); let tall = self.z(130.0); self.hits.iter().filter(|h| h.0.has(x, y) && h.0.h <= tall && !matches!(h.1, Hit::Bar(_) | Hit::Pins | Hit::None)).map(|h| h.0).collect() }
    /// What waited for a quiet moment is given back.
    pub fn rest(&mut self) { if !self.motion.busy(self.drag.is_some()) { self.motion.show.old = vec![]; } }

    // ── What floats: the thing that is dragged, and where it would go ──
    fn dragged(&self) -> Option<(Rect, bool)> {
        let find = |w: &dyn Fn(&Hit) -> bool| self.hits.iter().rev().find(|h| w(&h.1) && h.0.w > 0).map(|h| h.0);
        match &self.drag { Some(Drag::Tab(t, true)) => find(&|h| matches!(h, Hit::Tab(x) if x == t)).map(|r| (r, true)), Some(Drag::Lane(b, l, true)) => find(&|h| matches!(h, Hit::Lane(x, y) if x == b && y == l)).map(|r| (r, true)),
            Some(Drag::Side(s, true)) => find(&|h| match h { Hit::Ws(x) => !s.folder && *x == s.id, Hit::Folder(x) => s.folder && *x == s.id, _ => false }).map(|r| (r, false)), Some(Drag::Thread(t, true)) => find(&|h| matches!(h, Hit::Shelf(crate::shelf::On::Card(x)) if x == t)).map(|r| (r, false)), _ => None }
    }
    fn haunt(&mut self, px: &[u32]) { let card = px.is_empty() && self.fonts.deck.is_some();
        if self.motion.ghost.is_some() { return; } let Some((r, tab)) = self.dragged() else { return }; let r = r.cut(&Rect::new(0, 0, self.size.0, self.size.1)); if r.w <= 0 { return; }
        let mut p = vec![]; if card { self.deck().keep(deck::GHOST, r); } else { take(px, self.size.0, r, &mut p); } let at = self.clicked(); self.motion.ghost = Some(Ghost { w: r.w, h: r.h, px: p, grab: ((at.0 - r.x).clamp(0, r.w), (at.1 - r.y).clamp(0, r.h)), y: r.y as f32, to: r.y as f32, tab }); if tab { self.motion.live = matches!(self.drag, Some(Drag::Tab(..))); }
    }
    /// Its width, and where its left side is.
    pub fn ghost_at(&self) -> Option<(i32, i32)> { let g = self.motion.ghost.as_ref()?; Some((g.w, self.pointer().0 - g.grab.0)) }
    /// In a bar it stays at the bar's height.
    fn ghost_to(&self) -> Option<i32> { let g = self.motion.ghost.as_ref()?; if let Some((b, _)) = self.drop_at.as_ref().filter(|_| g.tab) { return self.panes.iter().find(|p| !p.float && !p.sub && p.group == *b).map(|p| p.rect.y); } if let (true, Some(Drag::Lane(b, ..))) = (g.tab, &self.drag) { return self.panes.iter().find(|p| !p.float && !p.sub && p.group == *b).map(|p| p.rect.y); } Some(self.pointer().1 - g.grab.1) }
    fn floats(&mut self, px: &mut [u32], s: &mut Show, hurt: &mut Vec<Rect>) {
        self.motion.laid.clear(); if self.motion.ghost.is_none() && self.motion.half.is_none() { return; }
        let (w, k, t) = (self.size.0, self.scale, self.theme.clone()); let whole = Rect::new(0, 0, w, self.size.1); let from = self.dragged().filter(|d| !d.1).map(|d| d.0); let mut fonts = std::mem::replace(&mut self.fonts, crate::font::Fonts::none());
        let mut laid = vec![]; let mut layer = |px: &mut [u32], r: Rect, f: &dyn Fn(&mut Canvas)| { let r = r.cut(&whole); if r.w <= 0 { return; } let mut below = vec![]; if let (true, Some(d)) = (px.is_empty(), &mut fonts.deck) { d.keep(deck::LAYER + s.layers.len() as u64, r); } else { take(px, w, r, &mut below); } f(&mut Canvas { clip: r, ..Canvas::new(px, w, whole, &mut fonts) }); s.layers.push((r, below)); laid.push(r); hurt.push(r); };
        if let Some(r) = from { layer(px, r, &|cv| cv.shade(r, t.sidebar, 0.6)); }
        if let Some(h) = &self.motion.half { let e = |i: usize| h.now[i].round() as i32; let r = Rect::new(e(0), e(1), e(2), e(3)).inset((6.0 * k) as i32); layer(px, r.inset(-1), &|cv| { cv.round(r, 12.0 * k, t.accent, 0.16 * h.a, 4.0); cv.edge(r, 12.0 * k, 1.5 * k, t.accent, 0.85 * h.a); }); }
        if let Some(g) = &self.motion.ghost { let r = Rect::new(self.pointer().0 - g.grab.0, g.y.round() as i32, g.w, g.h); let rad = if g.tab { 9.0 } else { 10.0 } * k; layer(px, r.inset(-(16.0 * k) as i32), &|cv| { cv.shadow(r, rad, 14.0 * k, (5.0 * k) as i32, 0.42); cv.shot(r, &g.px, rad, 0.95, deck::GHOST); cv.edge(r, rad, k, t.accent, 0.55); }); }
        self.motion.laid = laid; self.fonts = fonts;
    }
    /// The mouse moved with something in hand.
    pub fn carry_on(&mut self) {
        let to = if matches!(self.drag, Some(Drag::Tab(_, true))) { self.drop_half.as_ref().and_then(|(g, h)| self.panes.iter().find(|p| !p.float && !p.sub && p.group == *g).map(|p| App::half_rect(p, *h))) } else { None };
        let still = !self.animates(); let m = &mut self.motion;
        match (to, &mut m.half) { (Some(r), h) => { let to = [r.x as f32, r.y as f32, r.w as f32, r.h as f32]; match h { Some(h) if !still => { if !h.on && h.a < 0.05 { h.now = to; } h.to = to; h.on = true; } _ => { let small = [r.x as f32 + r.w as f32 * 0.03, r.y as f32 + r.h as f32 * 0.03, r.w as f32 * 0.94, r.h as f32 * 0.94]; *h = Some(Half { now: if still { to } else { small }, to, a: if still { 1.0 } else { 0.0 }, on: true }); } } } (None, Some(h)) => if still { m.half = None } else { h.on = false }, _ => {} }
        let to = self.ghost_to(); if let (Some(g), Some(to)) = (&mut self.motion.ghost, to) { g.to = to as f32; if !g.tab || still { g.y = g.to; } }
        self.motion.moves = true; self.tick = true;
    }
    /// It is let go: a tab goes on from where it was held.
    pub fn let_go(&mut self) { if let (Some(Drag::Tab(t, true)), Some((_, x))) = (&self.drag, self.ghost_at()) { let t = t.clone(); if self.motion.live { self.motion.tabs.insert(t, (x as f32, x as f32)); } } }
    pub fn dropped_it(&mut self) { if self.drag.is_none() { if self.motion.ghost.take().is_some() { self.all = true; } if self.motion.half.take().is_some() { self.motion.moves = true; self.tick = true; } } }

    // ── Sidebars that slide ──
    /// 0: the workspaces', 1: the threads'. Changes it, and lets its width follow.
    pub fn slides(&mut self, i: usize, f: impl FnOnce(&mut App)) { let w = |a: &App| if i == 0 { a.side_px() } else { a.shelf_px() } as f32; let from = w(self); self.motion.sides[i] = None; f(self); let to = w(self); if self.animates() && from != to { self.motion.sides[i] = Some(Slide { from, to, at: Instant::now() }); self.layout(); } }
    /// The sidebar comes over the rest, or goes: it grows from its strip.
    pub fn peeps(&mut self, on: bool) {
        let (small, whole) = (self.z(crate::app::STRIP) as f32, self.z(self.side_w) as f32); let from = self.peep_px().map_or(if on { small } else { whole }, |n| n as f32); self.peek = on; self.all = true;
        self.motion.peep = self.animates().then(|| Slide { from, to: if on { whole } else { small }, at: Instant::now() });
    }
    pub fn peep_px(&self) -> Option<i32> { self.motion.peep.as_ref().map(Slide::now) }
    pub fn sliding(&self) -> bool { self.motion.sides.iter().any(Option::is_some) }
    pub fn slid_to(&self, i: usize) -> Option<i32> { self.motion.sides[i].as_ref().map(Slide::now) }

    /// One step of all that moves. When the next one is.
    pub fn motion_tick(&mut self, now: Instant) -> Option<Instant> {
        let mut calm = None; if let Some(t) = self.motion.quiet { if self.motion.glide.is_some() {} else if t <= now { self.motion.quiet = None; self.again_at = 0; self.all |= std::mem::take(&mut self.shelf.reused); self.rehover(); } else { calm = Some(t); } }
        if !self.motion.busy(self.drag.is_some()) { self.motion.last = now; self.motion.beat = None; return calm; }
        if self.motion.next > now { return Some(self.motion.next); }
        if self.motion.beat.is_none() && std::mem::take(&mut self.motion.moved) { if let Some(r) = self.window.as_ref().and_then(|w| w.current_monitor()).and_then(|m| m.refresh_rate_millihertz()).filter(|r| *r > 20_000) { self.motion.frame = Duration::from_micros((1_000_000_000 / r as u64).clamp(if cfg!(windows) { 4_000 } else { 6_900 }, 16_700)); } }
        let real = now; let now = self.motion.on_beat(now);
        let ms = (now - self.motion.last).as_secs_f32().min(0.05) * 1000.0; let ms = if ms <= 0.0 { 8.0 } else { ms }; self.motion.last = now; self.motion.next = real + self.motion.frame; self.motion.moves = true; self.tick = true; let near = |t: f32| 1.0 - (-ms / t).exp();
        if let Some((on, mut e)) = self.motion.even.take() { let d = e.step(now); let more = !e.over(now); if more { self.motion.even = Some((on.clone(), e)); } self.roll_now(on, d.0 as f32, d.1 as f32); }
        if let Some(mut g) = self.motion.glide.take() {
            let k = self.scale as f64; let to = g.how.place(now); let to = ((to.0 * k).round() as i32, (to.1 * k).round() as i32); let (x, y) = (to.0 - g.done.0, to.1 - g.done.1); g.done = to; let on = g.on.clone(); if !g.how.over(now) { self.motion.glide = Some(g); } if x != 0 || y != 0 { self.scroll_by(&on, x, y); }
        }
        if let Some(g) = &mut self.motion.ghost { g.y = if (g.to - g.y).abs() < 0.5 { g.to } else { g.y + (g.to - g.y) * near(32.0) }; }
        if let Some(h) = &mut self.motion.half { for i in 0..4 { h.now[i] = if (h.to[i] - h.now[i]).abs() < 0.5 { h.to[i] } else { h.now[i] + (h.to[i] - h.now[i]) * near(45.0) }; } h.a = if h.on { h.a + (1.0 - h.a) * near(45.0) } else { h.a * (1.0 - near(40.0)) }; if h.on && h.a > 0.99 { h.a = 1.0; } if !h.on && h.a < 0.02 { self.motion.half = None; } }
        if self.motion.live { let mut any = false; for t in self.motion.tabs.values_mut() { let d = t.1 - t.0; if d.abs() < 0.5 { t.0 = t.1; } else { t.0 += d * near(48.0); any = true; } } if any { self.all = true; } else if !matches!(self.drag, Some(Drag::Tab(..))) { self.motion.live = false; self.motion.tabs.clear(); } }
        if let Some(p) = &self.motion.peep { if p.at.elapsed().as_millis() >= 200 { self.motion.peep = None; } self.all = true; }
        if self.sliding() { for s in &mut self.motion.sides { if s.as_ref().is_some_and(|s| s.at.elapsed().as_millis() >= 200) { *s = None; } } self.held(); self.layout(); }
        self.motion.busy(self.drag.is_some()).then_some(self.motion.next)
    }
    /// Scroll what is there, bit by bit where that is wanted.
    pub fn glide(&mut self, on: Hit, x: f32, y: f32) {
        self.settle_even();
        if !self.animates() { return self.scroll_by(&on, x as i32, y as i32); }
        let k = self.scale; let d = ((x / k) as f64, (y / k) as f64); let now = Instant::now(); self.motion.next = now;
        if let Some(Glide { on: o, how: How::Ease(e), .. }) = &mut self.motion.glide { let here = e.place(now); if *o == on && (e.to.0 - here.0) * d.0 >= 0.0 && (e.to.1 - here.1) * d.1 >= 0.0 { return e.more(d, now); } }
        self.motion.last = now; self.motion.glide = Some(Glide { on, how: How::Ease(Ease::new(d, now)), done: (0, 0) });
    }
    /// The same at once, for fingers.
    pub fn roll(&mut self, on: Hit, x: f32, y: f32) {
        if !self.animates() || matches!(on, Hit::Page(_)) { return self.roll_now(on, x, y); } // the page evens them out by itself
        let now = Instant::now(); if self.motion.even.as_ref().is_some_and(|e| e.0 != on) { self.settle_even(); }
        if self.motion.even.is_none() { self.motion.even = Some((on, crate::scroll::Even::new(now))); if !self.motion.busy(false) || self.motion.next > now { self.motion.next = now; } }
        self.motion.even.as_mut().unwrap().1.add((x as f64, y as f64), now);
    }
    /// What the fingers did and is not shown yet.
    pub fn settle_even(&mut self) { if let Some((on, e)) = self.motion.even.take() { let d = e.rest(); self.roll_now(on, d.0 as f32, d.1 as f32); } }
    fn roll_now(&mut self, on: Hit, x: f32, y: f32) { let r = &mut self.motion.rest; r.0 += x; r.1 += y; let (a, b) = (r.0.trunc(), r.1.trunc()); r.0 -= a; r.1 -= b; if a != 0.0 || b != 0.0 { self.scroll_by(&on, a as i32, b as i32); } }
    /// The fingers are off: it rolls on, and out. (Windows does this itself and goes on telling; X11 has none, as in the original.)
    pub fn fling(&mut self) {
        self.settle_even();
        let now = Instant::now(); let k = self.scale as f64; let size = (self.size.0 as f64 / k, self.size.1 as f64 / k); let (Some(on), Some(f)) = (self.motion.on_it.take(), self.motion.fingers.off(now, size)) else { return }; if !self.animates() { return; }
        self.motion.glide = Some(Glide { on, how: How::Fling(f), done: (0, 0) }); self.motion.next = now;
    }
}
/// How far one notch of the wheel goes. Windows' own setting counts, as it does in Chromium.
pub fn notch() -> f32 {
    #[cfg(windows)] {
        #[link(name = "user32")] extern "system" { fn SystemParametersInfoW(what: u32, n: u32, v: *mut core::ffi::c_void, f: u32) -> i32; }
        let mut n: u32 = 3; unsafe { SystemParametersInfoW(0x68, 0, (&mut n as *mut u32).cast(), 0); }
        return if n == u32::MAX { 600.0 } else { n.min(30) as f32 * 100.0 / 3.0 };
    }
    #[cfg(not(windows))] 120.0
}
impl Motion {
    pub fn busy(&self, held: bool) -> bool { self.show.fade.is_some() || self.glide.is_some() || self.even.is_some() || self.half.as_ref().is_some_and(|h| !h.on || h.a < 1.0 || h.now != h.to) || self.live && (!held || self.tabs.values().any(|t| t.0 != t.1)) || self.ghost.as_ref().is_some_and(|g| held && g.y != g.to) || self.peep.is_some() || self.sides.iter().any(Option::is_some) }
    /// Where a tab is, on its way to where it belongs.
    pub fn place(&mut self, id: &str, x: i32) -> i32 { if !self.live { return x; } let e = self.tabs.entry(id.to_owned()).or_insert((x as f32, x as f32)); e.1 = x as f32; e.0.round() as i32 }
}
#[test] fn beats() {
    let mut m = Motion::default(); m.frame = Duration::from_micros(16_667); let t = Instant::now(); let mut l = vec![];
    // Woken 0 to 3 ms late, and once too late for a picture.
    for (n, late) in [(0, 0), (1, 3000), (2, 200), (3, 2500), (4, 0), (5, 1800), (7, 900), (8, 3000), (9, 0)] { l.push(m.on_beat(t + Duration::from_micros(n * 16_667 + late))); }
    let d: Vec<i64> = l.windows(2).map(|w| (w[1] - w[0]).as_micros() as i64).collect(); for (i, d) in d.iter().enumerate() { let want = if i == 5 { 33_334 } else { 16_667 }; assert!((d - want).abs() < 300, "{i}: {d}"); }
}
