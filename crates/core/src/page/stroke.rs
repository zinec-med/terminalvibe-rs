//! The stroke compiler for what agents draw. Their points are guesses of where things are: jitter on straight legs, corners
//! missed by a few pixels, shapes that don't quite close. Out comes a dense, even stroke with exact corners, at a pace the
//! page can follow. The page's own copy (browser-act.js) must give the same points.
pub type Pt = (f64, f64);
fn dist(a: Pt, b: Pt) -> f64 { (a.0 - b.0).hypot(a.1 - b.1) }

/// Ramer-Douglas-Peucker: drop the points that say nothing.
fn chain(p: &[Pt], eps: f64) -> Vec<Pt> {
    let n = p.len();
    if n <= 2 { return p.to_vec(); }
    let mut keep = vec![false; n];
    (keep[0], keep[n - 1]) = (true, true);
    let mut stack = vec![(0, n - 1)];
    while let Some((s, e)) = stack.pop() {
        if e <= s + 1 { continue; }
        let (a, dx, dy) = (p[s], p[e].0 - p[s].0, p[e].1 - p[s].1);
        let len = Some(dx.hypot(dy)).filter(|l| *l != 0.0).unwrap_or(1e-9);
        let (mut max, mut at) = (-1.0, s);
        for (i, q) in p.iter().enumerate().take(e).skip(s + 1) { let d = ((q.0 - a.0) * dy - (q.1 - a.1) * dx).abs() / len; if d > max { (max, at) = (d, i); } }
        if max > eps { keep[at] = true; stack.push((s, at)); stack.push((at, e)); }
    }
    p.iter().zip(keep).filter(|k| k.1).map(|k| *k.0).collect()
}
fn simplify(p: &[Pt], eps: f64) -> Vec<Pt> {
    let n = p.len();
    if n <= 2 { return p.to_vec(); }
    if dist(p[0], p[n - 1]) > 0.75 { return chain(p, eps); }
    // A closed loop: each half on its own, or its start and end being one point would leave nothing.
    let (mut far, mut max) = (0, -1.0);
    for (i, q) in p.iter().enumerate().skip(1) { let d = dist(p[0], *q); if d > max { (max, far) = (d, i); } }
    if far == 0 { return p.to_vec(); }
    let mut a = chain(&p[..=far], eps);
    a.extend(chain(&p[far..], eps).into_iter().skip(1));
    a
}
/// Steps of about `spacing`, up to four times as wide in the middle of a long straight leg, as a hand moves.
fn resample(p: &[Pt], spacing: f64, even: bool) -> Vec<Pt> {
    let mut out = vec![p[0]];
    for w in p.windows(2) {
        let (a, b, len) = (w[0], w[1], dist(w[0], w[1]));
        if len < 1e-9 { continue; }
        let (mut ramp, mut mid, mut s) = (vec![], len, spacing);
        while !even && s < spacing * 4.0 && mid > s * 4.0 { ramp.push(s); mid -= s * 2.0; s *= 2.0; }
        let steps = (mid / (spacing * 2f64.powi(ramp.len() as i32))).round().max(1.0);
        let gaps: Vec<f64> = ramp.iter().copied().chain(std::iter::repeat_n(mid / steps, steps as usize)).chain(ramp.iter().rev().copied()).collect();
        let mut at = 0.0;
        for (k, g) in gaps.iter().enumerate() { at += g; let t = at / len; out.push(if k + 1 == gaps.len() { b } else { (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t) }); }
    }
    out
}
pub struct Stroke { pub points: Vec<Pt>, pub ms: f64, pub spacing: f64, pub simplified: usize, pub closed: bool }
pub fn compile(raw: &[Pt], even: bool) -> Stroke {
    let mut p: Vec<Pt> = vec![];
    for q in raw { if q.0.is_finite() && q.1.is_finite() && p.last().is_none_or(|l| dist(*l, *q) >= 0.75) { p.push(*q); } }
    if p.len() < 2 { return Stroke { simplified: p.len(), points: p, ms: 0.0, spacing: 0.0, closed: false }; }
    // Ends this close were meant to meet; small open strokes keep their gap.
    let mut closed = false;
    if p.len() >= 4 {
        let len: f64 = p.windows(2).map(|w| dist(w[0], w[1])).sum();
        let last = p.len() - 1;
        if dist(p[0], p[last]) <= 12f64.min(2f64.max(len * 0.03)) { p[last] = p[0]; closed = true; }
    }
    let s = simplify(&p, 1.5);
    let len: f64 = s.windows(2).map(|w| dist(w[0], w[1])).sum();
    let mut spacing = (len / 300.0).clamp(4.0, 6.5);
    let mut points = resample(&s, spacing, even);
    while points.len() > 420 { spacing *= 1.25; points = resample(&s, spacing, even); }
    Stroke { ms: (points.len() as f64 * 8.0).clamp(90.0, 4500.0), points, spacing, simplified: s.len(), closed }
}
