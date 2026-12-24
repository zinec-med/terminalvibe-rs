//! How scrolling moves: the same distances and the same curves as in Chromium, so that it feels like the original app.
//! Distances are pixels of the page (without the screen's scale), times are seconds.
use std::time::{Duration, Instant};
type V = (f64, f64);
fn big(v: V) -> f64 { if v.0.abs() > v.1.abs() { v.0 } else { v.1 } }
fn dot(a: V, b: V) -> f64 { a.0 * b.0 + a.1 * b.1 }

/// The curve of an easing with these points, for `x` from 0 to 1: where it is, and how steep.
fn bezier(p: [f64; 4], x: f64) -> (f64, f64) {
    let at = |a: f64, b: f64, s: f64| { let r = 1.0 - s; 3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s };
    let to = |a: f64, b: f64, s: f64| { let r = 1.0 - s; 3.0 * r * r * a + 6.0 * r * s * (b - a) + 3.0 * s * s * (1.0 - b) };
    let (mut l, mut h) = (0.0, 1.0); for _ in 0..40 { let m = (l + h) / 2.0; if at(p[0], p[2], m) < x { l = m; } else { h = m; } } let s = (l + h) / 2.0;
    (at(p[1], p[3], s), to(p[1], p[3], s) / to(p[0], p[2], s).max(1e-9))
}

/// A notch of the wheel: it starts softly and ends softly, and more notches carry on from the speed there is.
pub struct Ease { from: V, pub to: V, at: Instant, long: f64, p: [f64; 4] }
const SOFT: [f64; 4] = [0.42, 0.0, 0.58, 1.0];
fn time(d: V) -> f64 { (12.0 - (big(d).abs() - 120.0) * 6.0 / 360.0).clamp(6.0, 12.0) / 60.0 }
impl Ease {
    pub fn new(to: V, at: Instant) -> Ease { Ease { from: (0.0, 0.0), to, at, long: time(to), p: SOFT } }
    fn part(&self, now: Instant) -> f64 { ((now - self.at).as_secs_f64() / self.long).min(1.0) }
    pub fn place(&self, now: Instant) -> V { let x = self.part(now); if x >= 1.0 { return self.to; } let y = bezier(self.p, x).0; (self.from.0 + (self.to.0 - self.from.0) * y, self.from.1 + (self.to.1 - self.from.1) * y) }
    pub fn over(&self, now: Instant) -> bool { self.part(now) >= 1.0 }
    pub fn more(&mut self, d: V, now: Instant) {
        let here = self.place(now); let speed = bezier(self.p, self.part(now)).1 * big((self.to.0 - self.from.0, self.to.1 - self.from.1)) / self.long;
        let to = (self.to.0 + d.0, self.to.1 + d.1); let left = (to.0 - here.0, to.1 - here.1); let far = big(left); if far.abs() < 0.01 { return *self = Ease { from: here, to, at: now, long: 1e-3, p: SOFT }; }
        let most = if speed.abs() < 0.01 || far / speed < 0.0 { f64::MAX } else { far / speed * 2.5 }; let long = time(left).min(most).max(1e-3); let slope = (speed * long / far).clamp(-1000.0, 1000.0);
        *self = Ease { from: here, to, at: now, long, p: [SOFT[0], SOFT[0] * slope, SOFT[2], SOFT[3]] };
    }
}

/// What rolls on once the fingers are off. Braked like a thing with weight: four times as far when twice as fast, but never more than three windows.
pub struct Fling { v: V, far: V, at: Instant, long: f64, p: [f64; 4] }
const BRAKE: f64 = 96.0 * 27.559; // pixels in a second, each second
impl Fling {
    pub fn new(v: V, more: f64, window: V, at: Instant) -> Fling {
        let far = |v: f64, most: f64| (v * v / (2.0 * BRAKE)).min(most * 3.0 * more).copysign(v); let far = (far(v.0, window.0), far(v.1, window.1));
        let fast = big(v).abs(); let long = (fast / 2300.0).min(2.0); let slope = fast * long / if v.1.abs() == fast { far.1 } else { far.0 }.abs().max(1e-9);
        Fling { v, far, at, long, p: if slope * 0.2 < 1.0 { [0.2, 0.2 * slope, 0.55, 1.0] } else { [1.0 / slope, 1.0, 0.55, 1.0] } }
    }
    fn part(&self, now: Instant) -> f64 { (now.saturating_duration_since(self.at).as_secs_f64() / self.long).min(1.0) }
    pub fn place(&self, now: Instant) -> V { let y = if self.over(now) { 1.0 } else { bezier(self.p, self.part(now)).0 }; (self.far.0 * y, self.far.1 * y) }
    fn speed(&self, now: Instant) -> V { if self.over(now) { return (0.0, 0.0); } let y = bezier(self.p, self.part(now)).1 / self.long; (self.far.0 * y, self.far.1 * y) }
    pub fn over(&self, now: Instant) -> bool { self.part(now) >= 1.0 }
}

/// Two fingers on the touchpad: where they were, and what they stopped. One flick after the other gets faster and faster.
#[derive(Default)]
pub struct Fingers { path: Vec<(Instant, V)>, sum: V, last: Option<Instant>, before: Option<Before>, pub drew: Option<(Instant, Instant)> }
struct Before { v: V, then: V, until: Instant, last: Option<Instant> }
const REST: Duration = Duration::from_millis(200); const SOON: Duration = Duration::from_millis(50);
impl Fingers {
    pub fn recent(&self, now: Instant) -> bool { self.last.is_some_and(|t| now - t < REST) }
    pub fn moved(&mut self, d: V, now: Instant, stopped: Option<&Fling>) {
        // One that comes right after the window was drawn has waited for that, for half of it, more or less.
        let now = match self.drew { Some((a, b)) if now.saturating_duration_since(b) < Duration::from_micros(500) => (b - (b - a) / 2).max(self.last.unwrap_or(a)), _ => now };
        if let Some(f) = stopped { *self = Fingers { drew: self.drew, before: Some(Before { v: f.v, then: f.speed(now), until: now + SOON, last: None }), ..Default::default() }; }
        if !self.recent(now) { self.path.clear(); self.sum = (0.0, 0.0); }
        if let Some(b) = &mut self.before { let slow = b.last.is_some_and(|t| { let s = (now - t).as_secs_f64(); s >= 0.001 && dot(d, d).sqrt() / s < 150.0 }); if now > b.until || dot(b.v, d) <= 0.0 || slow { self.before = None; } else { b.last = Some(now); b.until = now + SOON; } }
        self.sum = (self.sum.0 + d.0, self.sum.1 + d.1); self.last = Some(now);
        // What waited while the window was drawn comes all at once: it is one step.
        match self.path.last_mut() { Some(p) if now - p.0 < Duration::from_micros(1500) => *p = (now, self.sum), _ => { if self.path.len() > 7 { self.path.remove(0); } self.path.push((now, self.sum)); } }
    }
    /// They are off.
    pub fn off(&mut self, now: Instant, window: V) -> Option<Fling> {
        let l = std::mem::take(&mut self.path); let last = self.last.take()?; let before = self.before.take(); if now - last > REST || l.len() < 2 { return None; }
        let l = if l.len() > 2 { &l[l.len().saturating_sub(5)..l.len() - 1] } else { &l[..] };
        let n = l.len() as f64; let (mut t, mut tt, mut x, mut y, mut tx, mut ty) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0); for p in l { let s = (p.0 - l[0].0).as_secs_f64(); t += s; tt += s * s; x += p.1.0; y += p.1.1; tx += s * p.1.0; ty += s * p.1.1; }
        let det = n * tt - t * t; if det < 1e-9 { return None; } let mut v = ((n * tx - t * x) / det, (n * ty - t * y) / det); if big(v).abs() < 1.0 { return None; }
        let own = big(v).abs(); const FAST: f64 = 350.0 * 350.0; if let Some(b) = before { if now <= b.until && dot(b.v, v) > 0.0 && dot(b.then, b.then) >= FAST && dot(v, v) >= FAST { v = (v.0 + b.v.0, v.1 + b.v.1); } }
        Some(Fling::new(v, big(v).abs() / own, window, last.max(now - Duration::from_millis(16))))
    }
}
/// Steps of the fingers come when they like, some frames get two and some none. So what is shown is where the fingers were a moment ago,
/// between the steps told: even steps from frame to frame, as in browsers.
pub struct Even { path: Vec<(Instant, V)>, done: V }
const LAG: Duration = Duration::from_millis(12);
impl Even {
    pub fn new(now: Instant) -> Even { Even { path: vec![(now.checked_sub(LAG).unwrap_or(now), (0.0, 0.0))], done: (0.0, 0.0) } }
    pub fn add(&mut self, d: V, now: Instant) { let l = self.path[self.path.len() - 1]; let to = (l.1.0 + d.0, l.1.1 + d.1); if self.path.len() > 1 && now.saturating_duration_since(l.0) < Duration::from_micros(500) { self.path.last_mut().unwrap().1 = to; } else { self.path.push((now, to)); } }
    /// How far to go for this frame.
    pub fn step(&mut self, now: Instant) -> V {
        let t = now.checked_sub(LAG).unwrap_or(now); while self.path.len() > 2 && self.path[1].0 <= t { self.path.remove(0); }
        let p = match &self.path[..] { [a, b, ..] if t < b.0 => { let s = t.saturating_duration_since(a.0).as_secs_f64() / (b.0 - a.0).as_secs_f64().max(1e-9); (a.1.0 + (b.1.0 - a.1.0) * s, a.1.1 + (b.1.1 - a.1.1) * s) } l => l[l.len() - 1].1 };
        let d = (p.0 - self.done.0, p.1 - self.done.1); self.done = p; d
    }
    pub fn rest(&self) -> V { let l = self.path[self.path.len() - 1].1; (l.0 - self.done.0, l.1 - self.done.1) }
    pub fn over(&self, now: Instant) -> bool { self.path[self.path.len() - 1].0 + LAG <= now }
}
pub enum How { Ease(Ease), Fling(Fling) }
impl How {
    pub fn place(&self, now: Instant) -> V { match self { How::Ease(e) => e.place(now), How::Fling(f) => f.place(now) } }
    pub fn over(&self, now: Instant) -> bool { match self { How::Ease(e) => e.over(now), How::Fling(f) => f.over(now) } }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// What Electron 43 did with the same fingers (a step of so many pixels each 8.7 ms), measured on Wayland.
    #[test] fn even_steps() {
        let t = Instant::now(); let ms = |m: u64| t + Duration::from_millis(m); let mut e = Even::new(t); let mut l = vec![]; let at = [0u64, 7, 9, 23, 24, 37, 41, 55, 56, 71]; // fingers at one speed, told at odd times
        let mut n = 0; for f in 0..9u64 { let now = 8 * (f + 1); while n < at.len() && at[n] <= now { let d = if n == 0 { 8.0 } else { (at[n] - at[n - 1]) as f64 }; e.add((0.0, d), ms(at[n])); n += 1; } l.push(e.step(ms(now)).1); }
        assert!(l[2..].iter().all(|d| *d >= 5.0 && *d <= 11.0), "{l:?}"); assert!(!e.over(ms(72))); let r = e.rest().1; let d = e.step(ms(100)).1; assert!((r - d).abs() < 1e-9 && e.over(ms(100)) && e.rest().1 == 0.0);
    }
    #[test]
    fn like_electron() {
        let t = Instant::now(); let step = Duration::from_micros(8700);
        let flick = |f: &mut Fingers, mut at: Instant, px: f64, from: Option<&Fling>| { let mut s = from; for _ in 0..6 { f.moved((0.0, px), at, s.take()); at += step; } (f.off(at, (1300.0, 800.0)).unwrap(), at) };
        let mut f = Fingers::default(); let end = |g: &Fling| g.place(g.at + Duration::from_secs(5)).1;
        let (g, _) = flick(&mut f, t, 60.0, None); let all = 360.0 + end(&g); assert!((all - 2760.0).abs() < 2760.0 * 0.03, "{all}");
        let (g, at) = flick(&mut f, t, 24.0, None); let all = 144.0 + end(&g); assert!((all - 1422.0).abs() < 1422.0 * 0.12, "{all}"); assert!(g.over(at + Duration::from_millis(1300)) && !g.over(at + Duration::from_millis(1000)));
        let next = at + Duration::from_millis(150); let rolled = 144.0 + g.place(next).1; let (h, _) = flick(&mut f, next, 24.0, Some(&g)); let all = rolled + 144.0 + end(&h); assert!((all - 5539.0).abs() < 5539.0 * 0.12, "{all}"); assert!(end(&h) > 2.0 * end(&g));
        let (b, _) = flick(&mut f, next, -24.0, Some(&g)); assert!((end(&b) + end(&g)).abs() < 5.0);
        f.moved((0.0, 24.0), t, None); assert!(f.off(t + step, (1300.0, 800.0)).is_none()); for i in 0..6 { f.moved((0.0, 24.0), t + step * i, None); } assert!(f.off(t + step * 5 + Duration::from_millis(250), (1300.0, 800.0)).is_none());
        // The wheel: 2, 6, 10, 14 … pixels of 120, in a fifth of a second.
        let e = Ease::new((0.0, 120.0), t); let was = [(15, 2.0), (36, 8.0), (53, 18.0), (70, 32.0), (87, 50.0), (103, 68.0), (120, 86.0), (137, 100.0), (153, 111.0), (170, 118.0), (187, 120.0)]; for (ms, w) in was { let y = e.place(t + Duration::from_millis(ms + 4)).1; assert!((y - w).abs() < 5.0, "{ms}: {y} {w}"); } assert!(e.over(t + Duration::from_millis(201)));
        let mut e = Ease::new((0.0, 120.0), t); let a = t + Duration::from_millis(40); let y = e.place(a).1; e.more((0.0, 120.0), a); assert!((e.place(a).1 - y).abs() < 0.01); let mut last = y; for i in 1..60 { let n = e.place(a + Duration::from_millis(i * 4)).1; assert!(n >= last - 1e-6); last = n; } assert_eq!(last, 240.0);
    }
}
