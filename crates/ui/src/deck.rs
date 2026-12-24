//! Drawing with the graphics card. The canvas writes no pixels then: it writes down what is to be drawn, as a list of plain rectangles
//! and what fills them, and the card draws them all at once (see flip.rs and deck.hlsl). The picture stays on the card from one frame to the next;
//! what the effects need of an older one is a copy that stays there too. Nothing is ever read back.
use crate::font::Glyph;
use crate::paint::Rect;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// What fills a rectangle. The numbers are those in deck.hlsl.
pub const FILL: u32 = 0; pub const ROUND: u32 = 1; pub const SHADE: u32 = 2; pub const INK: u32 = 3; pub const DYE: u32 = 4; pub const PIC: u32 = 5; pub const GROW: u32 = 6; pub const GRAIN: u32 = 7; pub const LINE: u32 = 8;
/// `at`: the pixels it covers (left, top, right, bottom). `r`, `p`: a shape and its measures, by kind. `c`: 0xAARRGGBB.
#[repr(C)] #[derive(Clone, Copy, Debug, Default, PartialEq)] pub struct Quad { pub at: [i16; 4], pub r: [f32; 4], pub p: [f32; 4], pub c: u32, pub k: u32 }
pub type Id = u64;
/// Copies of the window, or parts of it, that effects keep. Everything above is a picture.
pub const BEHIND: Id = 1; pub const OLD: Id = 2; pub const FROM: Id = 3; pub const TO: Id = 4; pub const GHOST: Id = 5; pub const BEAM: Id = 6; pub const SWEEP: Id = 7; pub const ROW: Id = 8; pub const LAYER: Id = 16; const PAGE: Id = 1 << 62;
#[derive(Debug)] pub enum Op {
    /// So many of the rectangles, from one on, with this picture.
    Draw(u32, u32, Id),
    /// Letters, in one byte each, and small coloured pictures, for the two sheets that hold many.
    Ink(Rect, Vec<u8>), Dye(Rect, Vec<u32>),
    /// A picture of its own. Drawn from the list only.
    Load(Id, i32, i32, Vec<u32>), Drop(Id),
    /// Pixels that go into the window as they are.
    Put(Rect, Vec<u32>),
    /// A part of the window is kept in a copy so big, at a place in it; and put back.
    Keep(Id, Rect, (i32, i32), (i32, i32)), Back(Id, Rect, (i32, i32)), Flood(Id, (i32, i32), u32),
    /// From one copy into another of the same size.
    Pass(Id, Id, Rect),
    /// These pixels go up by so much.
    Shift(Rect, i32),
}
/// How big the two sheets are.
pub const SHEET: i32 = 2048; pub const DYES: i32 = 1024;
static TURN: AtomicU32 = AtomicU32::new(1);
/// Where the next one goes on a sheet: rows of like height.
struct Shelf { size: i32, rows: Vec<(i32, i32, i32)>, low: i32 }
impl Shelf {
    fn new(size: i32) -> Shelf { Shelf { size, rows: vec![], low: 0 } }
    fn place(&mut self, w: i32, h: i32) -> Option<(i32, i32)> {
        if w > self.size || h > self.size { return None; }
        if let Some(r) = self.rows.iter_mut().filter(|r| r.1 >= h && r.1 <= h + h / 4 + 2 && r.2 + w <= self.size).min_by_key(|r| r.1) { let at = (r.2, r.0); r.2 += w; return Some(at); }
        let tall = (h + 3) / 4 * 4; let tall = if self.low + tall <= self.size { tall } else if self.low + h <= self.size { h } else { return None }; self.rows.push((self.low, tall, w)); let at = (0, self.low); self.low += tall; Some(at)
    }
}
pub struct Deck {
    pub size: (i32, i32), /** Nothing is on the card yet. */ pub fresh: bool, /** What goes to the card before all else, and what is done then, in turn. */ pub first: Vec<Op>, pub ops: Vec<Op>, pub quads: Vec<Quad>,
    turn: u32, ink: Shelf, dye: Shelf, wiped: bool, /** The pages: how big each is, what of it the card has, and when it was drawn. */ pages: HashMap<Id, ((i32, i32), Rect, u32)>, masks: HashMap<u64, (i32, i32)>, dyes: HashMap<u64, (i32, i32)>, pics: HashMap<Id, (i32, i32, u32)>, held: i64, frame: u32,
    /// What was drawn in each square of the window, as one number: to know where two pictures differ without seeing them.
    pub way: Way, cols: i32, tiles: Vec<u64>, was: Vec<u64>, base: Vec<u64>, /** Painted in part since. */ worn: Vec<bool>, was_worn: Vec<bool>,
}
/// What is being drawn: everything, a part of it, or something that will be gone again.
#[derive(Clone, Copy, PartialEq, Debug)] pub enum Way { All, Part, Aside }
const TILE: i32 = 32;
/// Of all of a small picture, and of enough places of a big one.
pub fn mark<T: Copy + Into<u32>>(px: &[T], seed: u64) -> u64 {
    let step = (px.len() / 8192).max(1); let mut h = seed ^ 0x9e37_79b9_7f4a_7c15; let mut n = 0; while n < px.len() { let v: u32 = px[n].into(); h = (h ^ v as u64).wrapping_mul(0x1000_0000_01b3).rotate_left(23); n += step; }
    h ^= h >> 31; h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9); (h ^ h >> 29) | 1 << 63
}
impl Deck {
    pub fn new(size: (i32, i32)) -> Deck { let cols = (size.0 + TILE - 1) / TILE; let n = (cols * ((size.1 + TILE - 1) / TILE)).max(0) as usize; Deck { way: Way::Aside, cols, tiles: vec![0; n], was: vec![0; n], base: vec![0; n], worn: vec![true; n], was_worn: vec![true; n], size, fresh: true, first: vec![], ops: vec![], quads: vec![], turn: TURN.fetch_add(1, Relaxed), ink: Shelf::new(SHEET), dye: Shelf::new(DYES), wiped: false, pages: HashMap::new(), masks: HashMap::new(), dyes: HashMap::new(), pics: HashMap::new(), held: 0, frame: 0 } }
    /// The window has another size. The letters stay where they are.
    pub fn resize(&mut self, size: (i32, i32)) { if size == self.size && !self.fresh { return; } let new = Deck::new(size); self.pages.clear(); (self.size, self.fresh, self.way, self.cols, self.tiles, self.was, self.base, self.worn, self.was_worn) = (size, true, new.way, new.cols, new.tiles, new.was, new.base, new.worn, new.was_worn); self.ops.clear(); self.quads.clear(); }
    /// These are always new: whether they differ says nothing.
    fn wear(&mut self, r: Rect) { for i in self.squares(r) { self.worn[i] = true; } }
    /// A web page of a size, with its corner at (`x`, `y`), of which `part` shows. The card keeps it: what is not in `news` is there already. `px`: some of it, as it is now.
    pub fn page(&mut self, name: &str, size: (i32, i32), x: i32, y: i32, part: Rect, news: &[Rect], px: impl Fn(Rect) -> Vec<u32>) {
        let id = PAGE | mark(&name.bytes().collect::<Vec<_>>(), 7) >> 8; let of = |r: &Rect| Rect { x: r.x - x, y: r.y - y, ..*r }; let show = part.cut(&Rect::new(x, y, size.0, size.1)).cut(&self.all()); if show.w <= 0 { return; } self.wear(show); let seen = of(&show); let none = Rect::new(0, 0, 0, 0);
        let mut has = self.pages.get(&id).filter(|p| p.0 == size).map_or(none, |p| p.1);
        // Something new where it doesn't show now would be missed.
        if news.iter().any(|n| { let c = n.cut(&has); c.w > 0 && c.cut(&seen) != c }) { has = none; }
        let put = |d: &mut Deck, r: Rect| if r.w > 0 { let at = Rect { x: r.x + x, y: r.y + y, ..r }; d.ops.push(Op::Put(at, px(r))); d.ops.push(Op::Keep(id, at, (r.x, r.y), size)); };
        if has.cut(&seen) == seen { self.ops.push(Op::Back(id, show, (seen.x, seen.y))); for n in news { put(self, n.cut(&seen)); } } else { put(self, seen); has = seen; }
        self.pages.insert(id, (size, has, self.frame)); if self.pages.len() > 8 { if let Some(old) = self.pages.iter().max_by_key(|p| self.frame.wrapping_sub(p.1.2)).map(|p| *p.0) { self.pages.remove(&old); self.ops.push(Op::Drop(old)); } }
    }
    /// Only what is new of it.
    pub fn page_news(&mut self, name: &str, size: (i32, i32), x: i32, y: i32, part: Rect, px: impl Fn(Rect) -> Vec<u32>) {
        let id = PAGE | mark(&name.bytes().collect::<Vec<_>>(), 7) >> 8; let r = part.cut(&Rect::new(x, y, size.0, size.1)).cut(&self.all()); if r.w <= 0 { return; } self.wear(r); let of = Rect { x: r.x - x, y: r.y - y, ..r }; self.ops.push(Op::Put(r, px(of)));
        if let Some(p) = self.pages.get_mut(&id) { if p.0 == size && of.cut(&p.1) == of { p.2 = self.frame; self.ops.push(Op::Keep(id, r, (of.x, of.y), size)); } else { p.1 = Rect::new(0, 0, 0, 0); } }
    }
    /// The card has drawn it.
    pub fn done(&mut self) {
        self.first.clear(); self.ops.clear(); self.quads.clear(); self.fresh = false; self.wiped = false; self.frame = self.frame.wrapping_add(1);
        // Pictures that haven't been drawn for the longest go when there are too many.
        if self.held > 96 << 20 { let mut l: Vec<(u32, Id, i64)> = self.pics.iter().map(|(i, p)| (self.frame.wrapping_sub(p.2), *i, p.0 as i64 * p.1 as i64 * 4)).filter(|p| p.0 > 2).collect(); l.sort_unstable_by(|a, b| b.cmp(a)); for (_, i, n) in l { if self.held <= 48 << 20 { break; } self.pics.remove(&i); self.held -= n; self.first.push(Op::Drop(i)); } }
    }
    pub fn quad(&mut self, at: Rect, r: [f32; 4], p: [f32; 4], c: u32, a: f32, k: u32, pic: Id) {
        if at.w <= 0 || at.h <= 0 { return; } let n = self.quads.len() as u32; let c = c & 0xffffff | ((a.clamp(0.0, 1.0) * 255.0) as u32) << 24;
        let q = Quad { at: [at.x as i16, at.y as i16, (at.x + at.w) as i16, (at.y + at.h) as i16], r, p, c, k }; self.quads.push(q);
        if self.way != Way::Aside { let f = |a: f32, b: f32| (a.to_bits() as u64) << 32 | b.to_bits() as u64; let h = [(q.at[0] as u64) << 48 | (q.at[1] as u64 & 0xffff) << 32 | (q.at[2] as u64 & 0xffff) << 16 | q.at[3] as u64 & 0xffff, f(r[0], r[1]), f(r[2], r[3]), f(p[0], p[1]), f(p[2], p[3]), (c as u64) << 32 | k as u64, pic].iter().fold(7u64, |h, v| (h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29)); self.touch(at, h); }
        // Those without a picture don't care which one there is.
        match self.ops.last_mut() { Some(Op::Draw(_, many, i)) if *i == pic || pic == 0 || *i == 0 => { *many += 1; if pic != 0 { *i = pic; } } _ => self.ops.push(Op::Draw(n, 1, pic)) }
    }
    fn squares(&self, r: Rect) -> impl Iterator<Item = usize> + use<> { let r = r.cut(&self.all()); let cols = self.cols; let (x0, x1, y0, y1) = if r.w > 0 { (r.x / TILE, (r.x + r.w - 1) / TILE, r.y / TILE, (r.y + r.h - 1) / TILE) } else { (0, -1, 0, -1) }; (y0..=y1).flat_map(move |y| (x0..=x1).map(move |x| (y * cols + x) as usize)) }
    fn touch(&mut self, r: Rect, h: u64) { if self.way == Way::Part { for i in self.squares(r) { self.worn[i] = true; } } else { for i in self.squares(r) { self.tiles[i] = (self.tiles[i] ^ h).wrapping_mul(0x1000_0000_01b3).rotate_left(17); } } }
    /// Everything is drawn again from here on, or all but what is behind a sheet.
    pub fn all_new(&mut self, over: bool) { self.way = Way::All; std::mem::swap(&mut self.was, &mut self.tiles); std::mem::swap(&mut self.was_worn, &mut self.worn); self.worn.fill(false); if over { self.tiles.copy_from_slice(&self.base); } else { self.tiles.fill(0); } }
    /// Where the last two differ. What was painted in part between them is not known of.
    pub fn differ(&self, within: &[Rect]) -> Vec<Rect> {
        let mut out: Vec<Rect> = vec![]; let mut n = vec![false; self.tiles.len()]; for r in within { for i in self.squares(*r) { n[i] = self.tiles[i] != self.was[i] && !self.was_worn[i] && !self.worn[i]; } }
        for (y, row) in n.chunks(self.cols.max(1) as usize).enumerate() { let mut x = 0; while x < row.len() { if !row[x] { x += 1; continue; } let from = x; while x < row.len() && row[x] { x += 1; } let r = Rect::new(from as i32 * TILE, y as i32 * TILE, (x - from) as i32 * TILE, TILE); match out.iter_mut().rev().take(8).find(|o| o.x == r.x && o.w == r.w && o.y + o.h == r.y) { Some(o) => o.h += TILE, None => out.push(r) } } }
        out.into_iter().map(|r| r.cut(&self.all())).collect()
    }
    pub fn put(&mut self, r: Rect, px: Vec<u32>) { let h = mark(&px, 1); self.touch(r, h); self.ops.push(Op::Put(r, px)); }
    pub fn shift(&mut self, r: Rect, by: i32) { let r = r.cut(&self.all()); if r.w > 0 && by != 0 && by.abs() < r.h { self.touch(r, by as u64); self.ops.push(Op::Shift(r, by)); } }
    fn load(&mut self, o: Op) { if self.wiped { self.ops.push(o); } else { self.first.push(o); } }
    /// The sheet is full: it starts again. What was drawn from it so far is drawn before that.
    fn wipe(&mut self) { self.turn = TURN.fetch_add(1, Relaxed); self.ink = Shelf::new(SHEET); self.dye = Shelf::new(DYES); self.masks.clear(); self.dyes.clear(); self.wiped = true; }
    fn ink(&mut self, w: i32, h: i32, data: &[u8]) -> Option<(i32, i32)> { let at = match self.ink.place(w, h) { Some(a) => a, None => { if w > SHEET || h > SHEET { return None; } self.wipe(); self.ink.place(w, h)? } }; self.load(Op::Ink(Rect::new(at.0, at.1, w, h), data.to_vec())); Some(at) }
    fn dye(&mut self, w: i32, h: i32, data: Vec<u32>) -> Option<(i32, i32)> { let at = match self.dye.place(w, h) { Some(a) => a, None => { if w > DYES || h > DYES { return None; } self.wipe(); self.dye.place(w, h)? } }; self.load(Op::Dye(Rect::new(at.0, at.1, w, h), data)); Some(at) }
    /// A letter with its top left at a place. `r`: what of it shows.
    pub fn letter(&mut self, g: &Glyph, at: Rect, r: Rect, c: u32, mirror: bool) {
        if r.w <= 0 || r.h <= 0 { return; } let (turn, x, y) = g.spot.get();
        let (x, y) = if turn == self.turn { (x as i32, y as i32) } else { let p = if g.color { self.dye(g.w, g.h, g.data.chunks_exact(4).map(rgba).collect()) } else { self.ink(g.w, g.h, &g.data) }; let Some(p) = p else { return }; g.spot.set((self.turn, p.0 as u16, p.1 as u16)); p };
        self.sheet(at, r, (x, y), c, 1.0, if g.color { DYE } else { INK }, mirror);
    }
    fn sheet(&mut self, at: Rect, r: Rect, from: (i32, i32), c: u32, a: f32, k: u32, mirror: bool) { let dx = if mirror { from.0 + at.w - 1 + at.x } else { from.0 - at.x }; self.quad(r, [dx as f32, (from.1 - at.y) as f32, 0.0, 0.0], [mirror as i32 as f32, 0.0, 0.0, 0.0], c, a, k, 0); }
    /// One colour through a mask as big as `at`; `r` of it shows.
    pub fn mask(&mut self, at: Rect, r: Rect, data: &[u8], c: u32, a: f32) {
        if r.w <= 0 || r.h <= 0 || data.iter().all(|d| *d == 0) { return; }
        if at.w > 1024 || at.h > 512 { let l: Vec<u32> = data.iter().map(|d| c & 0xffffff | (*d as u32) << 24).collect(); return self.picture(at, r, &l, 0.0, 2.0, a); }
        let id = mark(data, (at.w as u64) << 32 | at.h as u64); let p = match self.masks.get(&id) { Some(p) => *p, None => { let Some(p) = self.ink(at.w, at.h, data) else { return }; self.masks.insert(id, p); p } }; self.sheet(at, r, p, c, a, INK, false);
    }
    /// A picture as big as its place, with what one can see through.
    pub fn picture(&mut self, at: Rect, r: Rect, px: &[u32], rad: f32, power: f32, a: f32) { if r.w > 0 && r.h > 0 { let id = mark(px, (at.w as u64) << 32 | at.h as u64); self.known(id, at, r, || px.to_vec(), rad, power, a); } }
    /// The same, where its name says it all: the pixels are only asked for once.
    #[allow(clippy::too_many_arguments)]
    pub fn known(&mut self, id: u64, at: Rect, r: Rect, px: impl FnOnce() -> Vec<u32>, rad: f32, power: f32, a: f32) {
        if r.w <= 0 || r.h <= 0 || at.w <= 0 || at.h <= 0 { return; } let id = id | 1 << 63;
        if at.w <= 64 && at.h <= 64 && rad <= 0.0 { let p = match self.dyes.get(&id) { Some(p) => *p, None => { let Some(p) = self.dye(at.w, at.h, px()) else { return }; self.dyes.insert(id, p); p } }; return self.sheet(at, r, p, 0, a, DYE, false); }
        match self.pics.get_mut(&id) { Some(p) => p.2 = self.frame, None => { self.pics.insert(id, (at.w, at.h, self.frame)); self.held += at.w as i64 * at.h as i64 * 4; self.first.push(Op::Load(id, at.w, at.h, px())); } }
        self.quad(r, edges(at), [rad, power, 0.0, 0.0], 0, a, PIC, id);
    }
    /// A copy of a part of the window, drawn somewhere else.
    pub fn copy(&mut self, id: Id, at: Rect, r: Rect, rad: f32, a: f32) { self.quad(r, edges(at), [rad, 4.0, 1.0, 0.0], 0, a, PIC, id); }
    /// Keep `r` of the window by itself, or the whole window's copy.
    pub fn keep(&mut self, id: Id, r: Rect) { if r.w > 0 && r.h > 0 { self.ops.push(Op::Keep(id, r, (0, 0), (r.w, r.h))); } }
    pub fn back(&mut self, id: Id, r: Rect) { if r.w > 0 && r.h > 0 { self.ops.push(Op::Back(id, r, (0, 0))); } }
    /// The same of a copy of the whole window.
    pub fn keep_of(&mut self, id: Id, r: Rect) { let r = r.cut(&self.all()); if r.w > 0 { if id == BEHIND { self.base.copy_from_slice(&self.tiles); } self.ops.push(Op::Keep(id, r, (r.x, r.y), self.size)); } }
    pub fn back_of(&mut self, id: Id, r: Rect) { let r = r.cut(&self.all()); if r.w > 0 { self.ops.push(Op::Back(id, r, (r.x, r.y))); } }
    pub fn all(&self) -> Rect { Rect::new(0, 0, self.size.0, self.size.1) }
}
pub fn edges(r: Rect) -> [f32; 4] { [r.x as f32, r.y as f32, (r.x + r.w) as f32, (r.y + r.h) as f32] }
pub fn rgba(p: &[u8]) -> u32 { (p[3] as u32) << 24 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32 }

/// The card, played by the processor: slow and simple, to compare what is written down with what the canvas paints itself.
#[cfg(any(test, feature = "bench"))] pub struct Bench { pub px: Vec<u32>, size: (i32, i32), ink: Vec<u8>, dye: Vec<u32>, pics: HashMap<Id, (i32, i32, Vec<u32>)> }
#[cfg(any(test, feature = "bench"))] impl Bench {
    pub fn new(size: (i32, i32)) -> Bench { Bench { px: vec![0; (size.0 * size.1) as usize], size, ink: vec![0; (SHEET * SHEET) as usize], dye: vec![0; (DYES * DYES) as usize], pics: HashMap::new() } }
    pub fn run(&mut self, d: &mut Deck) {
        assert_eq!(self.size, d.size); let w = self.size.0; let all = d.all(); let quads = std::mem::take(&mut d.quads);
        for o in std::mem::take(&mut d.first).into_iter().chain(std::mem::take(&mut d.ops)) { match o {
            Op::Draw(from, n, pic) => for q in &quads[from as usize..(from + n) as usize] { self.quad(q, pic); },
            Op::Ink(r, l) => for y in 0..r.h { let s = ((r.y + y) * SHEET + r.x) as usize; self.ink[s..s + r.w as usize].copy_from_slice(&l[(y * r.w) as usize..][..r.w as usize]); },
            Op::Dye(r, l) => for y in 0..r.h { let s = ((r.y + y) * DYES + r.x) as usize; self.dye[s..s + r.w as usize].copy_from_slice(&l[(y * r.w) as usize..][..r.w as usize]); },
            Op::Load(i, w, h, l) => { assert_eq!((w * h) as usize, l.len()); self.pics.insert(i, (w, h, l)); } Op::Drop(i) => { self.pics.remove(&i); }
            Op::Put(r, l) => { assert_eq!(r.cut(&all), r); for y in 0..r.h { let s = ((r.y + y) * w + r.x) as usize; self.px[s..s + r.w as usize].copy_from_slice(&l[(y * r.w) as usize..][..r.w as usize]); } }
            Op::Flood(i, s, c) => { self.pics.insert(i, (s.0, s.1, vec![c; (s.0 * s.1) as usize])); }
            Op::Keep(i, r, at, s) => { assert_eq!(r.cut(&all), r); let p = self.pics.entry(i).or_insert((0, 0, vec![])); if (p.0, p.1) != s { *p = (s.0, s.1, vec![0; (s.0 * s.1) as usize]); } for y in 0..r.h { for x in 0..r.w { p.2[((at.1 + y) * s.0 + at.0 + x) as usize] = self.px[((r.y + y) * w + r.x + x) as usize]; } } }
            Op::Back(i, r, at) => { assert_eq!(r.cut(&all), r); let p = &self.pics[&i]; for y in 0..r.h { for x in 0..r.w { self.px[((r.y + y) * w + r.x + x) as usize] = p.2[((at.1 + y) * p.0 + at.0 + x) as usize]; } } }
            Op::Pass(a, b, r) => { let (p, mut q) = (&self.pics[&a], self.pics.get(&b).cloned().filter(|q| (q.0, q.1) == (self.pics[&a].0, self.pics[&a].1)).unwrap_or((self.pics[&a].0, self.pics[&a].1, vec![0; self.pics[&a].2.len()]))); for y in r.y..r.y + r.h { for x in r.x..r.x + r.w { let i = (y * p.0 + x) as usize; q.2[i] = p.2[i]; } } self.pics.insert(b, q); }
            Op::Shift(r, by) => crate::reel::shift(&mut self.px, w, r, by),
        } }
        d.done();
    }
    fn quad(&mut self, q: &Quad, pic: Id) {
        let (r, p) = (q.r, q.p); let rgb = |c: u32| [(c >> 16 & 255) as f32 / 255.0, (c >> 8 & 255) as f32 / 255.0, (c & 255) as f32 / 255.0]; let alpha = (q.c >> 24) as f32 / 255.0;
        let corner = |x: f32, y: f32, r: [f32; 4], rad: f32, power: f32| { let edge = (x - r[0]).min(r[2] - x).min(y - r[1]).min(r[3] - y); let (dx, dy) = ((r[0] + rad - x).max(x - r[2] + rad), (r[1] + rad - y).max(y - r[3] + rad)); if dx <= 0.0 || dy <= 0.0 || rad <= 0.0 { edge } else if power > 3.0 { rad - (dx.powi(4) + dy.powi(4)).sqrt().sqrt() } else { rad - dx.hypot(dy) } };
        for y in q.at[1] as i32..q.at[3] as i32 { for x in q.at[0] as i32..q.at[2] as i32 {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5); let mut c = rgb(q.c); let mut a = alpha;
            match q.k {
                FILL => {}
                ROUND => { let d = corner(fx, fy, r, p[0], p[1]); let d = if p[2] > 0.0 { d.min(p[2] - d) } else { d }; a *= (d + 0.5).clamp(0.0, 1.0); }
                SHADE => { let t = ((corner(fx, fy, r, p[0], 2.0) + p[1]) / (2.0 * p[1])).clamp(0.0, 1.0); a *= t * t * (3.0 - 2.0 * t); }
                INK | DYE => { let u = if p[0] > 0.0 { r[0] - x as f32 } else { x as f32 + r[0] } as i32; let v = (y as f32 + r[1]) as i32; if q.k == INK { a *= self.ink[(v * SHEET + u) as usize] as f32 / 255.0; } else { let t = self.dye[(v * DYES + u) as usize]; c = rgb(t); a *= (t >> 24) as f32 / 255.0; } }
                PIC => { let t = &self.pics[&pic]; let i = (y - r[1] as i32) * t.0 + x - r[0] as i32; let t = t.2[i as usize]; c = rgb(t); if p[2] == 0.0 { a *= (t >> 24) as f32 / 255.0; } if p[0] > 0.0 { a *= (corner(fx, fy, r, p[0], p[1]) + 0.5).clamp(0.0, 1.0); } }
                GROW => { let t = &self.pics[&pic]; let (u, v) = (((fx - r[0]) / p[0] + r[0] - 0.5).clamp(0.0, (t.0 - 2) as f32), ((fy - r[1]) / p[0] + r[1] - 0.5).clamp(0.0, (t.1 - 2) as f32)); let (i, j) = (u as i32, v as i32); let (fu, fv) = (u.fract(), v.fract()); let g = |x: i32, y: i32| rgb(t.2[(y * t.0 + x) as usize]); let (l, m, n, o) = (g(i, j), g(i + 1, j), g(i, j + 1), g(i + 1, j + 1)); for k in 0..3 { c[k] = (l[k] * (1.0 - fu) + m[k] * fu) * (1.0 - fv) + (n[k] * (1.0 - fu) + o[k] * fu) * fv; } }
                GRAIN => { let n = p[1]; let u = ((x as f32 - p[2]) / n).floor() as i32 as u32; let v = ((y as f32 - r[1]) / n).floor() as i32 as u32; let mut g = u.wrapping_mul(0x9e37_79b1) ^ v.wrapping_mul(0x85eb_ca77); g ^= g >> 15; g = g.wrapping_mul(0x2c1b_3c6d); g ^= g >> 13; let g = (g % 100) as f32; a *= (corner(fx, fy, r, p[0], 2.0) + 0.5).clamp(0.0, 1.0) * if g < 48.0 { 0.13 } else { 0.13 + (g - 48.0) / 52.0 * 0.5 }; }
                LINE => { let (dx, dy) = (r[2] - r[0], r[3] - r[1]); let t = (((fx - r[0]) * dx + (fy - r[1]) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0); a *= (p[0] - (fx - r[0] - t * dx).hypot(fy - r[1] - t * dy) + 0.5).clamp(0.0, 1.0); }
                _ => unreachable!(),
            }
            let d = &mut self.px[(y * self.size.0 + x) as usize]; let b = rgb(*d); let m = |i: usize| ((c[i] * a + b[i] * (1.0 - a)) * 255.0 + 0.5) as u32; *d = m(0) << 16 | m(1) << 8 | m(2);
        } }
    }
}

#[cfg(test)] mod tests {
    use super::*;
    /// A page that changes, partly behind something, in a window that shows more or less of it.
    #[test] fn pages() {
        let size = (40, 30); let mut d = Deck::new(size); let mut b = Bench::new(size); let (w, h) = (30, 20); let mut page: Vec<u32> = (0..w * h).map(|i| i as u32 + 1).collect(); let mut seed = 5u32; let mut next = |n: i32| { seed = seed.wrapping_mul(1103515245).wrapping_add(12345); (seed >> 16) as i32 % n };
        for turn in 0..400u32 {
            let (x, y) = if turn % 50 < 25 { (5, 5) } else { (15, 12) }; let n = Rect::new(next(28), next(18), 2, 2); for j in n.y..n.y + 2 { for i in n.x..n.x + 2 { page[(j * w + i) as usize] = 1000 + turn; } }
            let part = if next(3) == 0 { Rect::new(x, y, 12 + next(18), h) } else { Rect::new(x, y, w, h) }; let some = |r: Rect| (r.y..r.y + r.h).flat_map(|j| page[(j * w + r.x) as usize..][..r.w as usize].to_vec()).collect::<Vec<_>>();
            d.quad(d.all(), [0.0; 4], [0.0; 4], 0, 1.0, FILL, 0); d.page("p", (w, h), x, y, part, &[n], some); b.run(&mut d);
            let show = part.cut(&Rect::new(x, y, w, h)).cut(&Rect::new(0, 0, 40, 30)); for j in 0..30 { for i in 0..40 { let want = if show.has(i, j) { page[((j - y) * w + i - x) as usize] } else { 0 }; assert_eq!(b.px[(j * 40 + i) as usize], want, "{turn}: {i} {j}"); } }
            let m = Rect::new(next(28), next(18), 2, 2); for j in m.y..m.y + 2 { for i in m.x..m.x + 2 { page[(j * w + i) as usize] = 9000 + turn; } }
            let some = |r: Rect| (r.y..r.y + r.h).flat_map(|j| page[(j * w + r.x) as usize..][..r.w as usize].to_vec()).collect::<Vec<_>>(); d.page_news("p", (w, h), x, y, Rect { x: m.x + x, y: m.y + y, ..m }.cut(&part), some); b.run(&mut d);
            // What was new where it didn't show is only known to the page: it says so again.
            let at = Rect { x: m.x + x, y: m.y + y, ..m }; if at.cut(&show) != at { d.page("p", (w, h), x, y, Rect::new(x, y, w, h), &[m], some); b.run(&mut d); }
        }
    }
    /// More letters than the sheet holds.
    #[test] fn full() {
        let size = (64, 64); let mut d = Deck::new(size); let mut b = Bench::new(size); let mut want = vec![0u32; 64 * 64];
        for i in 0..9000u32 { let m: Vec<u8> = (0..32 * 32).map(|p| if (p as u32 * 7 + i) % 11 == 0 || p as u32 == i % 1024 { 255 } else { (i >> 8 & 1) as u8 * 255 * (p as u32 == i & 255) as u8 }).collect(); let at = Rect::new((i % 2 * 32) as i32, (i / 2 % 2 * 32) as i32, 32, 32); let c = i * 77 + 1; d.mask(at, at, &m, c, 1.0); for (p, a) in m.iter().enumerate() { if *a > 0 { want[((at.y + p as i32 / 32) * 64 + at.x + p as i32 % 32) as usize] = c & 0xffffff; } } if i % 5000 == 4999 { b.run(&mut d); assert!(b.px == want, "{i}"); } }
        b.run(&mut d); assert!(b.px == want);
    }
}
