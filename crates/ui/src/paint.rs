//! Drawing into the window's pixels.
use crate::font::{Fonts, Glyph};
use crate::deck::{self, Deck};
use crate::theme::{mix, Rgb};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect { pub x: i32, pub y: i32, pub w: i32, pub h: i32 }
impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Rect { Rect { x, y, w, h } }
    pub fn has(&self, x: i32, y: i32) -> bool { x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h }
    pub fn cut(&self, o: &Rect) -> Rect { let (x, y) = (self.x.max(o.x), self.y.max(o.y)); let (w, h) = ((self.x + self.w).min(o.x + o.w) - x, (self.y + self.h).min(o.y + o.h) - y); if w > 0 && h > 0 { Rect { x, y, w, h } } else { Rect { x, y, w: 0, h: 0 } } }
    pub fn inset(&self, n: i32) -> Rect { Rect { x: self.x + n, y: self.y + n, w: self.w - 2 * n, h: self.h - 2 * n } }
}
/// `skip`: what is behind a sheet is soft already. `kept`: gets it the first time it is.
pub struct Canvas<'a> { pub px: &'a mut [u32], pub w: i32, pub clip: Rect, pub fonts: &'a mut Fonts, /** What is painted may lie in here, also where nothing is painted this time: what lies over a page is known whole. */ pub reach: Option<Rect>, pub skip: bool, pub kept: Option<Vec<u32>>, pub frosted: bool, /** Where one can type. */ pub typed: Vec<Rect>, /** The field that is typed in. */ pub spot: Option<crate::field::Spot>, /** The caret is between two blinks. */ pub dark: bool, /** Where it is, what is beneath, and its colour. */ pub beam: Option<(Rect, Vec<u32>, Rgb)>, /** What scrolls here, and which bar is held or under the mouse. */ pub areas: Vec<Area>, /** What scrolls as one: see roll.rs. */ pub reels: Vec<crate::reel::Reel>, /** Only here are pixels painted; the rest is only worked out. */ pub limit: Option<Rect>, /** What is only there while the mouse is near: it comes and goes at once, while colours fade. */ pub pops: Vec<Rect>, pub held: Option<(i32, i32)>, /** Places something else draws by itself, over this window: what is painted there from then on is noted. */ pub under: Vec<Under> }
/// Such a place, and what lies over it: first of the window itself, from `low` on of what is over the window.
#[derive(Clone, Default, PartialEq, Debug)] pub struct Under { pub id: String, pub r: Rect, pub holes: Vec<Rect>, pub low: usize }
impl Under {
    fn note(&mut self, r: Rect) {
        let r = r.cut(&self.r); if r.w <= 0 || r.h <= 0 { return; } if self.holes.iter().any(|h| r.cut(h) == r) { return; }
        let low = self.low.min(self.holes.len()); let mut i = low; while i < self.holes.len() { if self.holes[i].cut(&r) == self.holes[i] { self.holes.swap_remove(i); } else { i += 1; } } self.holes.push(r);
        // So many small things are one large one.
        if self.holes.len() - low > 60 { let l = self.holes.split_off(low); self.holes.push(l.into_iter().reduce(|a, b| { let (x, y) = (a.x.min(b.x), a.y.min(b.y)); Rect::new(x, y, (a.x + a.w).max(b.x + b.w) - x, (a.y + a.h).max(b.y + b.h) - y) }).unwrap()); }
    }
}
/// Something longer than its place `r`: `tall` more of it than shows, `top` of that above. And the handle of its bar.
#[derive(Clone, Copy, PartialEq, Debug)] pub struct Area { pub r: Rect, pub thumb: Rect, pub top: i32, pub tall: i32 }
#[inline(always)]
fn over(d: &mut u32, c: Rgb, a: u32) { // a: 0..=255
    let (a, i) = (a + (a >> 7), 256 - a - (a >> 7));
    let rb = ((c & 0xff00ff) * a + (*d & 0xff00ff) * i) >> 8 & 0xff00ff;
    let g = ((c & 0xff00) * a + (*d & 0xff00) * i) >> 8 & 0xff00;
    *d = rb | g;
}
/// (For the check that every icon is in the middle of its button.)
#[cfg(debug_assertions)] pub static ICONS_AT: std::sync::Mutex<Vec<(f32, f32, f32, u32, &'static std::panic::Location<'static>)>> = std::sync::Mutex::new(vec![]);
impl<'a> Canvas<'a> { pub fn new(px: &'a mut [u32], w: i32, clip: Rect, fonts: &'a mut Fonts) -> Canvas<'a> { Canvas { px, w, clip, fonts, reach: None, skip: false, kept: None, frosted: false, typed: vec![], spot: None, dark: false, beam: None, areas: vec![], reels: vec![], limit: None, pops: vec![], held: None, under: vec![] } } }
impl Canvas<'_> {
    /// The list for the graphics card, where that draws: there are no pixels then.
    #[inline(always)] pub fn deck(&mut self) -> Option<&mut Deck> { if self.px.is_empty() { self.fonts.deck.as_deref_mut() } else { None } }
    /// The part of `r` that is painted.
    fn at(&mut self, r: Rect) -> Rect { let q = r.cut(&self.room()); let n = match self.reach { Some(all) => r.cut(&all), None => q }; for u in &mut self.under { u.note(n); } q }
    /// Something is painted there, pixel by pixel.
    pub fn mark(&mut self, r: Rect) { if !self.under.is_empty() { self.at(r); } }
    /// The caret. What is beneath it is kept, so that it can blink without anything else being painted.
    pub fn caret(&mut self, r: Rect, c: Rgb) {
        let mut below = vec![]; if let Some(d) = self.deck() { d.keep(deck::BEAM, r); } else { for y in r.y..r.y + r.h.max(0) { let s = (y * self.w + r.x) as usize; below.extend_from_slice(&self.px[s..s + r.w.max(0) as usize]); } }
        if !self.dark { self.fill(r, c); } if r.w > 0 && r.h > 0 { self.beam = Some((r, below, c)); }
    }
    /// Here, from now on, something else draws by itself.
    pub fn cover(&mut self, id: &str, r: Rect) { let r = r.cut(&self.whole()); match self.under.iter_mut().find(|u| u.id == id) { Some(u) => { (u.r, u.low) = (r, 0); u.holes.clear(); } None => self.under.push(Under { id: id.into(), r, ..Default::default() }) } }
    fn quad(&mut self, r: Rect, s: Rect, p: [f32; 4], c: Rgb, a: f32, k: u32) -> bool {
        let at = r.cut(&self.room()); if !self.under.is_empty() && a > 0.0 { if k == deck::ROUND && p[2] > 0.0 { let n = (p[2].max(p[0] * 0.4)).ceil() as i32; for e in [Rect { h: n, ..r }, Rect { y: r.y + r.h - n, h: n, ..r }, Rect { w: n, ..r }, Rect { x: r.x + r.w - n, w: n, ..r }] { self.at(e); } } else { self.at(r); } }
        match self.deck() { Some(d) => { if a > 0.0 { d.quad(at, deck::edges(s), p, c, a, k, 0); } true } None => false }
    }
    /// One colour through a mask, a byte for each pixel of `r`.
    pub fn mask(&mut self, r: Rect, m: &[u8], c: Rgb, alpha: f32) { let q = self.at(r); if let Some(d) = self.deck() { d.mask(r, q, m, c, alpha); } }
    /// The bar beside whatever is longer than its place, as the original has it everywhere: six points wide, brighter under the mouse.
    /// `tall`: how much of it does not show. From here the wheel, the bar and the mouse on it know of the place.
    pub fn bar(&mut self, r: Rect, top: i32, tall: i32, k: f32, ink: Rgb) {
        if tall <= 0 || r.h <= 0 { return; } let len = (r.h as f32 * r.h as f32 / (r.h + tall) as f32).max(24.0 * k).min(r.h as f32); let wide = (6.0 * k).round() as i32;
        let thumb = Rect::new(r.x + r.w - wide - k.round().max(1.0) as i32, r.y + ((r.h as f32 - len) * top.clamp(0, tall) as f32 / tall as f32).round() as i32, wide, len as i32);
        let hot = self.held == Some((r.x, r.y)); self.round(thumb, 3.0 * k, ink, if hot { 0.25 } else { 0.12 }, 2.0); self.areas.push(Area { r, thumb, top, tall });
    }
    /// Pixels kept from before, as big as their place, its corners cut.
    pub fn shot(&mut self, r: Rect, p: &[u32], rad: f32, alpha: f32, kept: deck::Id) {
        let at = self.at(r); if let Some(d) = self.deck() { return d.copy(kept, r, at, rad, alpha); }
        let (q, d) = (self.at(r), corner(r, rad, 4.0));
        for y in q.y..q.y + q.h { for x in q.x..q.x + q.w { let a = (d(x as f32 + 0.5, y as f32 + 0.5) + 0.5).clamp(0.0, 1.0) * alpha; over(&mut self.px[(y * self.w + x) as usize], p[((y - r.y) * r.w + x - r.x) as usize], (a * 255.0) as u32); } }
    }
    /// A frame one can see through.
    pub fn edge(&mut self, r: Rect, rad: f32, t: f32, c: Rgb, alpha: f32) { let pow = if rad * 2.0 >= r.w as f32 - 2.0 { 2.0 } else { 4.0 }; if self.quad(r, r, [rad, pow, t, 0.0], c, alpha, deck::ROUND) { return; } let d = corner(r, rad, pow); self.hoop(r, rad, t, c, alpha, |x, y| { let d = d(x, y); d.min(t - d) }); }
    /// Where drawing is allowed: never outside the window, whatever the clip says.
    pub fn whole(&self) -> Rect { if let (true, Some(d)) = (self.px.is_empty(), &self.fonts.deck) { return d.all(); } Rect::new(0, 0, self.w, if self.w > 0 { self.px.len() as i32 / self.w } else { 0 }) }
    /// A dashed line just inside an edge.
    pub fn dashes(&mut self, r: Rect, t: i32, c: Rgb) {
        let (on, mut i) = (3 * t, 0);
        while i < r.w.max(r.h) { if i < r.w { let w = on.min(r.w - i); self.fill(Rect::new(r.x + i, r.y, w, t), c); self.fill(Rect::new(r.x + i, r.y + r.h - t, w, t), c); } if i < r.h { let h = on.min(r.h - i); self.fill(Rect::new(r.x, r.y + i, t, h), c); self.fill(Rect::new(r.x + r.w - t, r.y + i, t, h), c); } i += 2 * on; }
    }
    pub fn room(&self) -> Rect { let r = self.clip.cut(&self.whole()); match &self.limit { Some(l) => r.cut(l), None => r } }
    pub fn fill(&mut self, r: Rect, c: Rgb) {
        let r = self.at(r);
        if r.w <= 0 { return; } if self.quad(r, r, [0.0; 4], c, 1.0, deck::FILL) { return; }
        for y in r.y..r.y + r.h { let s = (y * self.w + r.x) as usize; self.px[s..s + r.w as usize].fill(c); }
    }
    /// A list that scrolls fades out at the edges that have more beyond them: `deep` pixels, less near the ends. `most`: how far it goes.
    pub fn fades(&mut self, r: Rect, top: i32, most: i32, deep: i32, c: Rgb) {
        if most <= 0 { return; } let p = (top as f32 / most as f32).clamp(0.0, 1.0);
        for (up, part) in [(true, p / 0.05), (false, (1.0 - p) / 0.05)] { let n = (deep as f32 * part.min(1.0)).round() as i32; for i in 0..n {
            let q = (i as f32 + 0.5) / n as f32; let see = if q < 0.5 { q * 0.5 } else { 0.25 + (q - 0.5) * 1.5 }; self.shade(Rect { y: if up { r.y + i } else { r.y + r.h - 1 - i }, h: 1, ..r }, c, 1.0 - see);
        } }
    }
    pub fn shade(&mut self, r: Rect, c: Rgb, alpha: f32) {
        if self.quad(r, r, [0.0; 4], c, alpha, deck::FILL) { return; } let (r, a) = (self.at(r), (alpha * 255.0) as u32);
        for y in r.y..r.y + r.h { let s = (y * self.w + r.x) as usize; for p in &mut self.px[s..s + r.w as usize] { over(p, c, a); } }
    }
    fn dot(&mut self, x: i32, y: i32, c: Rgb, a: f32) { if a > 0.0 && self.clip.has(x, y) && self.limit.is_none_or(|l| l.has(x, y)) && x >= 0 && x < self.w && y >= 0 { if let Some(p) = self.px.get_mut((y * self.w + x) as usize) { over(p, c, (a.min(1.0) * 255.0) as u32); } } }
    /// A shape drawn where `cover` says how much of each pixel's middle it takes (as a distance to its edge, inside > 0).
    fn shape(&mut self, r: Rect, c: Rgb, alpha: f32, dist: impl Fn(f32, f32) -> f32) {
        let all = r; let r = self.at(r);
        // A shape the card doesn't know: worked out here, once, and kept there.
        if self.deck().is_some() { if r.w <= 0 { return; } let m: Vec<u8> = (all.y..all.y + all.h).flat_map(|y| (all.x..all.x + all.w).map(move |x| (x, y))).map(|(x, y)| ((dist(x as f32 + 0.5, y as f32 + 0.5) + 0.5).clamp(0.0, 1.0) * 255.0) as u8).collect(); return self.mask(all, &m, c, alpha); }
        for y in r.y..r.y + r.h { for x in r.x..r.x + r.w { let d = dist(x as f32 + 0.5, y as f32 + 0.5) + 0.5; if d > 0.0 { self.dot(x, y, c, d.min(1.0) * alpha); } } }
    }
    /// Only a border as wide as `n` of it: what is within has nothing to paint.
    fn rim(&mut self, r: Rect, n: i32, c: Rgb, alpha: f32, dist: impl Fn(f32, f32) -> f32 + Copy) {
        if r.w <= 2 * n || r.h <= 2 * n { return self.shape(r, c, alpha, dist); }
        for q in [Rect { h: n, ..r }, Rect { y: r.y + r.h - n, h: n, ..r }, Rect { y: r.y + n, w: n, h: r.h - 2 * n, ..r }, Rect { x: r.x + r.w - n, y: r.y + n, w: n, h: r.h - 2 * n }] { self.shape(q, c, alpha, dist); }
    }
    /// Straight parts, then the corners.
    fn hoop(&mut self, r: Rect, rad: f32, t: f32, c: Rgb, alpha: f32, dist: impl Fn(f32, f32) -> f32 + Copy) {
        let (k, n) = ((rad.max(t).ceil() as i32) + 1, t.ceil() as i32 + 1); if r.w <= 2 * k || r.h <= 2 * k { return self.shape(r, c, alpha, dist); }
        for y in [r.y, r.y + r.h - k] { for x in [r.x, r.x + r.w - k] { self.shape(Rect::new(x, y, k, k), c, alpha, dist); } }
        for y in [r.y, r.y + r.h - n] { self.shape(Rect::new(r.x + k, y, r.w - 2 * k, n), c, alpha, dist); } for x in [r.x, r.x + r.w - n] { self.shape(Rect::new(x, r.y + k, n, r.h - 2 * k), c, alpha, dist); }
    }
    /// The original's corners are superellipses, as CSS's `corner-shape: squircle`. `power` 2: round.
    pub fn round(&mut self, r: Rect, rad: f32, c: Rgb, alpha: f32, power: f32) {
        if self.quad(r, r, [rad.min(r.w as f32 / 2.0).min(r.h as f32 / 2.0), power, 0.0, 0.0], c, alpha, deck::ROUND) { return; } let k = rad.ceil() as i32;
        if r.h > 2 * k && r.w > 2 * k && alpha >= 1.0 {
            self.fill(Rect::new(r.x, r.y + k, r.w, r.h - 2 * k), c);
            for y in [r.y, r.y + r.h - k] { self.fill(Rect::new(r.x + k, y, r.w - 2 * k, k), c); for x in [r.x, r.x + r.w - k] { self.shape(Rect::new(x, y, k, k), c, alpha, corner(r, rad, power)); } }
        } else { self.shape(r, c, alpha, corner(r, rad.min(r.w as f32 / 2.0).min(r.h as f32 / 2.0), power)); }
    }
    pub fn frame(&mut self, r: Rect, rad: f32, t: f32, c: Rgb) {
        if self.quad(r, r, [rad, 4.0, t, 0.0], c, 1.0, deck::ROUND) { return; } let d = corner(r, rad, 4.0);
        self.hoop(r, rad, t, c, 1.0, |x, y| { let d = d(x, y); d.min(t - d) });
    }
    /// A frame of short lines, three times as long as it is wide, that go around the corners too.
    pub fn dashed(&mut self, r: Rect, rad: f32, t: f32, c: Rgb) {
        let d = corner(r, rad, 4.0); let bend = rad.min(r.w as f32 / 2.0).min(r.h as f32 / 2.0) * 0.55; let (w, h) = (r.w as f32, r.h as f32); let arc = bend * std::f32::consts::FRAC_PI_2; let (a, b) = (w - 2.0 * bend, h - 2.0 * bend); let whole = 2.0 * (a + b) + 4.0 * arc; let n = (whole / (6.0 * t)).round().max(1.0); let long = whole / n;
        let along = |x: f32, y: f32| { let (x, y) = (x - r.x as f32, y - r.y as f32); let turn = |dx: f32, dy: f32| dx.max(0.0).atan2(dy.max(0.0)) * bend; let (l, rt, up, dn) = (x < bend, x > w - bend, y < bend, y > h - bend);
            if rt && up { a + turn(x - w + bend, bend - y) } else if rt && dn { a + arc + b + turn(y - h + bend, x - w + bend) } else if l && dn { 2.0 * a + 2.0 * arc + b + turn(bend - x, y - h + bend) } else if l && up { 2.0 * a + 3.0 * arc + 2.0 * b + turn(bend - y, bend - x) }
            else if up { x - bend } else if rt { a + arc + y - bend } else if dn { a + 2.0 * arc + b + w - bend - x } else { 2.0 * a + 3.0 * arc + b + h - bend - y } };
        self.hoop(r, rad, t, c, 1.0, |x, y| { let e = d(x, y); let s = along(x, y).rem_euclid(long); e.min(t - e).min(s.min(long / 2.0 - s)) });
    }
    /// Part of a round line: `half` its thickness, from `turn` on for `span` of the way around.
    pub fn arc(&mut self, cx: f32, cy: f32, rad: f32, half: f32, turn: f32, span: f32, c: Rgb) {
        let n = (rad + half + 1.0).ceil() as i32; let r = Rect::new(cx as i32 - n, cy as i32 - n, 2 * n + 1, 2 * n + 1); let half = half.max(0.5);
        self.shape(r, c, 1.0, |x, y| { let (x, y) = (x - cx, y - cy); let d = x.hypot(y); let a = (y.atan2(x) / std::f32::consts::TAU - turn).rem_euclid(1.0); let off = if a <= span { 0.0 } else { (a - span).min(1.0 - a) * std::f32::consts::TAU * d }; half - (d - rad).hypot(off) });
    }
    /// A round line just inside a square.
    pub fn ring(&mut self, r: Rect, t: f32, c: Rgb) { if self.quad(r, r, [r.w as f32 / 2.0, 2.0, t, 0.0], c, 1.0, deck::ROUND) { return; } let d = corner(r, r.w as f32 / 2.0, 2.0); self.shape(r, c, 1.0, |x, y| { let d = d(x, y); d.min(t - d) }); }
    /// A disc whose colour goes around: `f` gets how far around, 0 to 1, from the top.
    pub fn wheel(&mut self, cx: f32, cy: f32, rad: f32, f: impl Fn(f32) -> Rgb) {
        let r = Rect::new((cx - rad).floor() as i32, (cy - rad).floor() as i32, (2.0 * rad).ceil() as i32 + 1, (2.0 * rad).ceil() as i32 + 1); let q = self.at(r);
        if let Some(d) = self.deck() { let px: Vec<u32> = (r.y..r.y + r.h).flat_map(|y| (r.x..r.x + r.w).map(move |x| (x, y))).map(|(x, y)| { let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy); (((rad - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0) * 255.0) as u32) << 24 | f((dx.atan2(-dy) / std::f32::consts::TAU).rem_euclid(1.0)) & 0xffffff }).collect(); return d.picture(r, q, &px, 0.0, 2.0, 1.0); }
        for y in r.y..r.y + r.h { for x in r.x..r.x + r.w { let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy); self.dot(x, y, f((dx.atan2(-dy) / std::f32::consts::TAU).rem_euclid(1.0)), rad - (dx * dx + dy * dy).sqrt() + 0.5); } }
    }
    /// Every pixel of a place by itself; `f` counts from its corner.
    pub fn each(&mut self, r: Rect, f: impl Fn(i32, i32) -> Rgb) { let q = self.at(r); if let Some(d) = self.deck() { let px: Vec<u32> = (0..r.h).flat_map(|y| (0..r.w).map(move |x| (x, y))).map(|(x, y)| f(x, y) | 0xff << 24).collect(); return d.picture(r, q, &px, 0.0, 2.0, 1.0); } for y in q.y..q.y + q.h { for x in q.x..q.x + q.w { self.px[(y * self.w + x) as usize] = f(x - r.x, y - r.y); } } }
    /// A picture as big as its place, its corners cut.
    pub fn picture(&mut self, r: Rect, p: &crate::pic::Pic, rad: f32, power: f32, alpha: f32) {
        let rad = rad.min(r.w as f32 / 2.0).min(r.h as f32 / 2.0); let q = self.at(r);
        if let Some(dk) = self.deck() { if p.w <= 0 || p.h <= 0 { return; }
            // Another size than its place: then its corners are not where its own are.
            if (p.w, p.h) == (r.w, r.h) || rad <= 0.0 { let at = Rect { w: p.w, h: p.h, ..r }; return dk.known(deck::mark(&p.px, (p.w as u64) << 32 | p.h as u64), at, q.cut(&at), || p.px.chunks_exact(4).map(deck::rgba).collect(), rad, power, alpha); }
            let px: Vec<u32> = (0..r.h).flat_map(|y| (0..r.w).map(move |x| (x, y))).map(|(x, y)| if x < p.w && y < p.h { deck::rgba(&p.px[((y * p.w + x) * 4) as usize..][..4]) } else { 0 }).collect(); return dk.picture(r, q, &px, rad, power, alpha); }
        let d = corner(r, rad, power);
        for y in q.y..q.y + q.h { for x in q.x..q.x + q.w {
            let (px, py) = (x - r.x, y - r.y); if px >= p.w || py >= p.h { continue; }
            let c = &p.px[((py * p.w + px) * 4) as usize..][..4];
            let a = if rad > 0.0 { (d(x as f32 + 0.5, y as f32 + 0.5) + 0.5).clamp(0.0, 1.0) } else { 1.0 };
            over(&mut self.px[(y * self.w + x) as usize], (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32, (c[3] as f32 * a * alpha) as u32);
        } }
    }
    pub fn shadow(&mut self, r: Rect, rad: f32, blur: f32, dy: i32, alpha: f32) {
        let b = blur.ceil() as i32;
        let s = Rect { y: r.y + dy, ..r }; if self.quad(s.inset(-b), s, [rad, blur, 0.0, 0.0], 0, alpha, deck::SHADE) { return; }
        let d = corner(s, rad, 4.0);
        let dist = move |x: f32, y: f32| { let t = ((d(x, y) + blur) / (2.0 * blur)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) * alpha - 0.5 };
        let (o, k, n) = (s.inset(-b), 2 * b + rad.ceil() as i32 + 1, (b + dy.abs() + rad.ceil() as i32 + 1).min(2 * b)); if o.w <= 2 * k || o.h <= 2 * k { return self.rim(o, n, 0, 1.0, dist); }
        for y in [o.y, o.y + o.h - k] { for x in [o.x, o.x + o.w - k] { self.shape(Rect::new(x, y, k, k), 0, 1.0, dist); } }
        // Along a straight side it is the same all the way.
        let (mx, my) = ((o.x + o.w / 2) as f32, (o.y + o.h / 2) as f32);
        for i in 0..n { for y in [o.y + i, o.y + o.h - 1 - i] { self.shade(Rect::new(o.x + k, y, o.w - 2 * k, 1), 0, dist(mx, y as f32 + 0.5) + 0.5); } }
        let side: Vec<f32> = (0..n).map(|i| dist(o.x as f32 + i as f32 + 0.5, my) + 0.5).collect();
        for y in o.y + k..o.y + o.h - k { for (i, a) in (0..n).zip(&side) { for x in [o.x + i, o.x + o.w - 1 - i] { self.dot(x, y, 0, *a); } } }
    }
    /// Everything painted so far goes darker: what is behind a dialog. (The original blurs it as well; that was not wanted here.)
    pub fn frost(&mut self, dark: f32) {
        if std::mem::take(&mut self.skip) { let all = self.whole(); for u in &mut self.under { u.note(all); } return; } self.shade(self.whole(), 0, dark); if self.kept.is_some() { if let Some(d) = self.deck() { d.keep_of(deck::BEHIND, d.all()); self.frosted = true; return; } } if let Some(mut k) = self.kept.take() { k.copy_from_slice(self.px); (self.kept, self.frosted) = (Some(k), true); }
    }
    pub fn stroke(&mut self, a: (f32, f32), b: (f32, f32), w: f32, c: Rgb) {
        let r = Rect::new((a.0.min(b.0) - w).floor() as i32, (a.1.min(b.1) - w).floor() as i32, ((a.0 - b.0).abs() + 2.0 * w).ceil() as i32 + 1, ((a.1 - b.1).abs() + 2.0 * w).ceil() as i32 + 1);
        let q = self.at(r); if let Some(d) = self.deck() { return d.quad(q, [a.0, a.1, b.0, b.1], [w / 2.0, 0.0, 0.0, 0.0], c, 1.0, deck::LINE, 0); }
        let (dx, dy) = (b.0 - a.0, b.1 - a.1); let l = (dx * dx + dy * dy).max(1e-6);
        self.shape(r, c, 1.0, |x, y| { let t = (((x - a.0) * dx + (y - a.1) * dy) / l).clamp(0.0, 1.0); w / 2.0 - ((x - a.0 - t * dx).powi(2) + (y - a.1 - t * dy).powi(2)).sqrt() });
    }
    /// A small filled shape, by looking at 16 points of each pixel.
    pub fn poly(&mut self, p: &[(f32, f32)], c: Rgb) {
        let e = |f: fn(f32, f32) -> f32, k: fn(&(f32, f32)) -> f32| p.iter().map(k).reduce(f).unwrap_or(0.0);
        let (x0, y0, x1, y1) = (e(f32::min, |p| p.0).floor() as i32, e(f32::min, |p| p.1).floor() as i32, e(f32::max, |p| p.0).ceil() as i32, e(f32::max, |p| p.1).ceil() as i32);
        let mut m = vec![]; let card = self.deck().is_some(); if card && Rect::new(x0, y0, x1 - x0, y1 - y0).cut(&self.room()).w <= 0 { return; }
        for y in y0..y1 { for x in x0..x1 {
            let n = (0..16).filter(|i| { let (px, py) = (x as f32 + (i % 4) as f32 / 4.0 + 0.125, y as f32 + (i / 4) as f32 / 4.0 + 0.125);
                (0..p.len()).filter(|i| { let (a, b) = (p[*i], p[(i + 1) % p.len()]); (a.1 > py) != (b.1 > py) && px < (b.0 - a.0) * (py - a.1) / (b.1 - a.1) + a.0 }).count() % 2 == 1 }).count();
            if card { m.push((n * 255 / 16) as u8); } else { self.dot(x, y, c, n as f32 / 16.0); }
        } }
        if card { self.mask(Rect::new(x0, y0, x1 - x0, y1 - y0), &m, c, 1.0); }
    }
    pub fn text(&mut self, x: i32, base: i32, t: &str, weight: usize, size: f32, c: Rgb) -> i32 {
        if crate::veil::on() && crate::veil::veiled(t) {
            let (mut from, mut x1, whole) = (0, x, self.width(t, weight, size)); let hid = |c: char| crate::veil::behind(c).is_some();
            while from < t.len() { let h = hid(t[from..].chars().next().unwrap()); let end = t[from..].find(|c| hid(c) != h).map_or(t.len(), |n| from + n); let run = &t[from..end];
                if h { let w = self.width(run, weight, size); self.hush(Rect::new(x1, base - (size * 0.9).round() as i32, w, (size * 1.2).round() as i32), size, c, (true, true), x1); x1 += w; }
                else { x1 += self.text(x1, base, run, weight, size, c); } from = end; }
            return whole;
        }
        let (l, w) = self.fonts.line(t, weight, size); let all = self.room();
        if self.px.is_empty() && self.fonts.deck.is_some() { let mut d = self.fonts.deck.take().unwrap(); for (k, dx) in l { if let Some(g) = self.fonts.glyph(k) { write(&mut d, all, g, x + dx, base, c, false); } } self.fonts.deck = Some(d); return w.ceil() as i32; }
        for (k, dx) in l { let Some(g) = self.fonts.glyph(k) else { continue }; blit(self.px, self.w, all, g, x + dx, base, c, false); }
        w.ceil() as i32
    }
    /// A part of a picture, from a point in it on.
    pub fn tile(&mut self, r: Rect, clip: &Rect, px: &[u8], w: i32, sx: i32, sy: i32) {
        let q = r.cut(clip).cut(&self.room()); if q.w <= 0 || w <= 0 { return; }
        if let Some(d) = self.deck() {
            let h = (px.len() / 4) as i32 / w; let at = Rect::new(r.x - sx, r.y - sy, w, h); let q = q.cut(&at); if q.w <= 0 { return; }
            // All of a picture goes to the card once; of a very big one only what shows.
            if w <= 4096 && h <= 4096 { d.known(deck::mark(px, (w as u64) << 32 | h as u64), at, q, || px.chunks_exact(4).take((w * h) as usize).map(deck::rgba).collect(), 0.0, 2.0, 1.0); }
            else { let part: Vec<u32> = (q.y - at.y..q.y - at.y + q.h).flat_map(|y| px[(((y * w) + q.x - at.x) as usize * 4)..][..q.w as usize * 4].chunks_exact(4).map(deck::rgba)).collect(); d.picture(q, q, &part, 0.0, 2.0, 1.0); }
            return;
        }
        for y in q.y..q.y + q.h { for x in q.x..q.x + q.w { let (px_, py) = (x - r.x + sx, y - r.y + sy); if px_ >= w { continue; } let Some(c) = px.get(((py * w + px_) * 4) as usize..).and_then(|p| p.get(..4)) else { continue }; over(&mut self.px[(y * self.w + x) as usize], (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32, c[3] as u32); } }
    }
    /// What nobody is to read: a round bar of fine grain in the text's place. The grain knows nothing of the letters, so nothing can be guessed
    /// from it, and it costs as little as a plain bar. `ends`: which of its ends are round. `from`: where the grain starts, so that pieces side by side are one.
    pub fn hush(&mut self, r: Rect, size: f32, c: Rgb, ends: (bool, bool), from: i32) {
        let q = self.at(r); if q.w <= 0 || q.h <= 0 { return; } let n = (size * 0.11).round().max(1.0) as i32; let rad = (size * 0.34).min(r.h as f32 / 2.0);
        let wide = Rect { x: if ends.0 { r.x } else { r.x - 40 }, w: r.w + if ends.0 { 0 } else { 40 } + if ends.1 { 0 } else { 40 }, ..r }; if self.quad(q, wide, [rad, n as f32, from as f32, 0.0], c, 1.0, deck::GRAIN) { return; } let d = corner(wide, rad, 2.0);
        for y in q.y..q.y + q.h { let v = (y - r.y).div_euclid(n) as u32; for x in q.x..q.x + q.w {
            let near = x < wide.x + rad as i32 + 1 || x >= wide.x + wide.w - rad as i32 - 1; let e = if near { (d(x as f32 + 0.5, y as f32 + 0.5) + 0.5).clamp(0.0, 1.0) } else { 1.0 }; if e <= 0.0 { continue; }
            let u = (x - from).div_euclid(n) as u32; let mut g = u.wrapping_mul(0x9e37_79b1) ^ v.wrapping_mul(0x85eb_ca77); g ^= g >> 15; g = g.wrapping_mul(0x2c1b_3c6d); g ^= g >> 13; let g = g % 100;
            let a = if g < 48 { 0.13 } else { 0.13 + (g - 48) as f32 / 52.0 * 0.5 }; over(&mut self.px[(y * self.w + x) as usize], c, (a * e * 255.0) as u32);
        } }
    }
    /// Letters that are all equally wide, up to `w`.
    pub fn mono(&mut self, x: i32, base: i32, w: i32, text: &str, sz: f32, c: Rgb) {
        let step = 0.6 * sz; let clip = Rect::new(x, base - (sz * 1.5) as i32, w, (sz * 2.2) as i32).cut(&self.clip);
        for (i, ch) in text.chars().enumerate() { let at = i as f32 * step; if at > w as f32 { break; } self.letter(x + at.round() as i32, base, ch, false, false, sz, c, clip); }
    }
    pub fn width(&mut self, t: &str, weight: usize, size: f32) -> i32 { self.fonts.line(t, weight, size).1.ceil() as i32 }
    /// Text that has to fit: cut with an ellipsis.
    pub fn fit(&mut self, x: i32, base: i32, w: i32, t: &str, weight: usize, size: f32, c: Rgb) {
        match self.fonts.cut(t, w, weight, size) { None => { self.text(x, base, t, weight, size, c); } Some(s) => { self.text(x, base, &s, weight, size, c); } }
    }
    /// An icon with its middle at a point.
    #[track_caller]
    pub fn icon(&mut self, cx: f32, cy: f32, code: u32, size: f32, c: Rgb, mirror: bool) {
        let (code, c) = crate::copied::look(cx, cy, code, c);
        #[cfg(debug_assertions)] ICONS_AT.lock().unwrap().push((cx, cy, size, code, std::panic::Location::caller()));
        // To stop: a filled square, not the font's ring.
        if code == crate::icons::STOP { let n = (size * 0.62).round().max(2.0); let r = Rect::new((cx - n / 2.0).round() as i32, (cy - n / 2.0).round() as i32, n as i32, n as i32); return self.round(r, size / 7.0, c, 1.0, 2.0); }
        // The icon font fills its square: 24 units, up from the baseline.
        let (x4, y4) = (((cx - size / 2.0) * 4.0).round() as i32, ((cy + size / 2.0) * 4.0).round() as i32);
        let y = (y4 + 3).div_euclid(4); let (x, sub) = (x4.div_euclid(4), x4.rem_euclid(4) as u8 | ((y * 4 - y4) as u8) << 2);
        let room = self.room();
        let turned = |g: &Glyph| if mirror { (2.0 * cx).round() as i32 - x - 2 * g.left - g.w } else { x };
        if self.px.is_empty() { let mut d = self.fonts.deck.take(); if let (Some(d), Some(g)) = (&mut d, self.fonts.icon(code, size, sub)) { write(d, room, g, turned(g), y, c, mirror); } self.fonts.deck = d; return; }
        let Some(g) = self.fonts.icon(code, size, sub) else { return }; let x = turned(g);
        blit(self.px, self.w, room, g, x, y, c, mirror);
    }
    pub fn logo(&mut self, x: i32, y: i32, n: i32, l: &crate::mark::Logo, c: Rgb) {
        use crate::mark::Logo::*;
        // One that was made for another place, or another scale.
        let size = |b: usize| ((b as f64).sqrt().round() as usize).max(1); let other = match l { Shape(m) if m.len() != (n * n) as usize => { let s = size(m.len()); let p: Vec<u8> = m.iter().flat_map(|a| [0, 0, 0, *a]).collect(); Some(Shape(crate::mark::fit(&p, s, s, n).chunks(4).map(|p| p[3]).collect())) } Picture(p) if p.len() != (n * n * 4) as usize => { let s = size(p.len() / 4); Some(Picture(crate::mark::fit(p, s, s, n))) } _ => None }; let l = other.as_ref().unwrap_or(l);
        let room = self.room();
        if let Some(d) = self.deck() { let r = Rect::new(x, y, n, n); match l { Shape(m) => d.mask(r, r.cut(&room), m, c, 1.0), Picture(p) => d.known(deck::mark(p, (n as u64) << 32 | n as u64), r, r.cut(&room), || p.chunks_exact(4).map(deck::rgba).collect(), 0.0, 2.0, 1.0) } return; }
        for i in 0..n * n { let (px, py, i) = (x + i % n, y + i / n, i as usize); if !room.has(px, py) { continue; }
            let d = &mut self.px[(py * self.w + px) as usize];
            match l { Shape(m) => over(d, c, m[i] as u32), Picture(p) => { let p = &p[i * 4..i * 4 + 4]; over(d, (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32, p[3] as u32) } } }
    }
    pub fn letter(&mut self, x: i32, base: i32, ch: char, bold: bool, italic: bool, size: f32, c: Rgb, clip: Rect) {
        if crate::veil::behind(ch).is_some() { let was = self.clip; self.clip = clip.cut(&was); let end = crate::veil::ends(ch); let w = (size * 0.6).ceil() as i32; self.hush(Rect::new(x, base - (size * 0.9).round() as i32, w, (size * 1.2).round() as i32), size, c, end, 0); self.clip = was; return; }
        let room = self.at(clip);
        if self.px.is_empty() { let mut d = self.fonts.deck.take(); if let (Some(d), Some(g)) = (&mut d, self.fonts.terminal(ch, bold, italic, size)) { write(d, room, g, x, base, c, false); } self.fonts.deck = d; return; }
        let Some(g) = self.fonts.terminal(ch, bold, italic, size) else { return };
        blit(self.px, self.w, room, g, x, base, c, false);
    }
}
fn write(d: &mut Deck, clip: Rect, g: &Glyph, x: i32, base: i32, c: Rgb, mirror: bool) { let at = Rect::new(x + g.left, base - g.top, g.w, g.h); d.letter(g, at, at.cut(&clip), c, mirror); }
fn corner(r: Rect, rad: f32, power: f32) -> impl Fn(f32, f32) -> f32 + Copy {
    let (x0, y0, x1, y1) = (r.x as f32, r.y as f32, (r.x + r.w) as f32, (r.y + r.h) as f32);
    move |x, y| {
        let edge = (x - x0).min(x1 - x).min(y - y0).min(y1 - y);
        let (dx, dy) = ((x0 + rad - x).max(x - x1 + rad), (y0 + rad - y).max(y - y1 + rad));
        if dx <= 0.0 || dy <= 0.0 || rad <= 0.0 { return edge; }
        let (a, b) = (dx * dx, dy * dy); if power == 4.0 { rad - (a * a + b * b).sqrt().sqrt() } else { rad - (a + b).sqrt() }
    }
}
#[allow(clippy::too_many_arguments)]
fn blit(px: &mut [u32], w: i32, clip: Rect, g: &Glyph, x: i32, base: i32, c: Rgb, mirror: bool) {
    let at = Rect::new(x + g.left, base - g.top, g.w, g.h);
    let r = at.cut(&clip);
    for y in r.y..r.y + r.h {
        let (src, dst) = (((y - at.y) * g.w) as usize, (y * w) as usize);
        for x in r.x..r.x + r.w {
            let i = src + (if mirror { g.w - 1 - (x - at.x) } else { x - at.x }) as usize;
            let d = &mut px[dst + x as usize];
            if g.color { let p = &g.data[i * 4..i * 4 + 4]; over(d, (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32, p[3] as u32); }
            else { let a = g.data[i]; if a != 0 { over(d, c, a as u32); } }
        }
    }
}
#[allow(dead_code)] pub fn blend(a: Rgb, b: Rgb, t: f32) -> Rgb { mix(a, b, t) }
