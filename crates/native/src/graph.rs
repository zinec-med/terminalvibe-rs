//! Pictures that programs print in a terminal: SIXEL, iTerm2's own way, and Kitty's (`kitty`). Each cell a picture covers holds a mark that
//! says which part of which picture belongs there, so pictures scroll, wrap and go like letters do.
use std::sync::{Arc, Mutex};

/// In a cell of a picture: which one, and the row and column in it. They stand where a letter's accents would.
const PIC: u32 = 0x100000; const ROW: u32 = 0x101000; const COL: u32 = 0x102000; const END: u32 = 0x103000; const LAST: u32 = 0x103fff;
pub fn mark(id: u32, r: u32, c: u32) -> [char; 3] { [PIC + id % 0x1000, ROW + r.min(0xfff), COL + c.min(0xfff)].map(|n| char::from_u32(n).unwrap()) }
pub fn marked(z: Option<&[char]>) -> Option<(u32, i32, i32)> { let z = z?; let [i, r, c, ..] = z else { return None }; let (i, r, c) = (*i as u32, *r as u32, *c as u32); (i >= PIC && i < ROW && r >= ROW && r < COL && c >= COL && c < END).then(|| (i - PIC, (r - ROW) as i32, (c - COL) as i32)) }
pub fn is_mark(c: char) -> bool { (PIC..=LAST).contains(&(c as u32)) }

const MOST: usize = 25_000_000; const PIXELS: usize = 1 << 24;
type Fitted = Option<(i32, i32, Arc<Vec<u8>>)>;
/// A picture, the size it is to have in the window's own pixels, and how large a cell was when it came.
pub struct Pic { pub w: u32, pub h: u32, px: Arc<Vec<u8>>, pub show: (f32, f32), pub cell: (f32, f32), fitted: Mutex<Fitted> }
impl Pic {
    pub fn new(w: u32, h: u32, px: Vec<u8>, show: (f32, f32)) -> Pic { Pic { w, h, px: Arc::new(px), show, cell: (1.0, 1.0), fitted: Mutex::new(None) } }
    pub fn of(w: u32, h: u32, px: Arc<Vec<u8>>, show: (f32, f32)) -> Pic { Pic { w, h, px, show, cell: (1.0, 1.0), fitted: Mutex::new(None) } }
    pub fn weight(&self) -> usize { self.px.len() }
    /// As it is painted where a cell is so large: its width, height and points.
    pub fn at(&self, cw: i32, ch: i32) -> (i32, i32, Arc<Vec<u8>>) {
        let to = ((self.show.0 / self.cell.0 * cw as f32).round().max(1.0) as i32, (self.show.1 / self.cell.1 * ch as f32).round().max(1.0) as i32);
        if to == (self.w as i32, self.h as i32) { return (to.0, to.1, self.px.clone()); }
        let mut f = self.fitted.lock().unwrap(); if let Some(f) = f.as_ref().filter(|f| (f.0, f.1) == to) { return f.clone(); }
        let img = image::RgbaImage::from_raw(self.w, self.h, self.px.to_vec()).unwrap(); let out = (to.0, to.1, Arc::new(image::imageops::resize(&img, to.0 as u32, to.1 as u32, image::imageops::FilterType::Triangle).into_raw())); *f = Some(out.clone()); out
    }
}

pub enum Bit { Text(String), Sixel(String), Iip(String), Kitty(String), Ask(Vec<u32>), Cell, Area }
#[derive(PartialEq)] enum Open { Sixel, Iip, Kitty }
/// Reads along with a terminal's output and takes out what is about pictures.
pub struct Graph { hold: String, open: Option<Open>, too_long: bool, pub colours: u32, pub scrolls: bool, pub kitty: crate::kitty::Kitty }
impl Default for Graph { fn default() -> Graph { Graph { hold: String::new(), open: None, too_long: false, colours: 256, scrolls: true, kitty: Default::default() } } }
enum Found { No, More, Sixel(usize), Iip(usize), Kitty, Ask(usize, Vec<u32>), Cell(usize), Area(usize), Mode(bool), Reset }
fn look(b: &[u8]) -> Found {
    match b.get(1) {
        None => Found::More, Some(b'c') => Found::Reset,
        Some(b'P') => { let n = 2 + b[2..].iter().take_while(|c| c.is_ascii_digit() || **c == b';').count(); match b.get(n) { None if n < 40 => Found::More, Some(b'q') => Found::Sixel(n + 1), _ => Found::No } }
        Some(b'_') => match b.get(2) { None => Found::More, Some(b'G') => Found::Kitty, _ => Found::No },
        Some(b']') => { let k = b"1337;"; let n = (b.len() - 2).min(k.len()); if b[2..2 + n] != k[..n] { Found::No } else if n < k.len() { Found::More } else { Found::Iip(7) } }
        Some(b'[') => {
            let own = b.get(2) == Some(&b'?'); let from = 2 + own as usize; let n = from + b[from.min(b.len())..].iter().take_while(|c| c.is_ascii_digit() || **c == b';').count();
            let Some(end) = b.get(n) else { return if n < 40 { Found::More } else { Found::No } }; let p = || -> Vec<u32> { std::str::from_utf8(&b[from..n]).unwrap().split(';').map(|p| p.parse().unwrap_or(0)).collect() };
            match (own, end) { (true, b'S') => Found::Ask(n + 1, p()), (true, b'h' | b'l') if p().contains(&80) => Found::Mode(*end == b'l'), (false, b't') if n > from => match p()[0] { 14 => Found::Area(n + 1), 16 => Found::Cell(n + 1), _ => Found::No }, (false, b'!') => match b.get(n + 1) { None => Found::More, Some(b'p') => Found::Reset, _ => Found::No }, _ => Found::No }
        }
        _ => Found::No,
    }
}
impl Graph {
    /// In the middle of a picture.
    pub fn busy(&self) -> bool { self.open.is_some() }
    /// Nothing about pictures in it: it can be read as it is.
    pub fn plain(&self, t: &str) -> bool { self.open.is_none() && self.hold.is_empty() && t.match_indices('\x1b').all(|(i, _)| matches!(look(&t.as_bytes()[i..]), Found::No)) }
    pub fn split(&mut self, new: &str) -> Vec<Bit> {
        let mut out = vec![]; let joined; let mut t = new;
        if self.open.is_none() && !self.hold.is_empty() { joined = std::mem::take(&mut self.hold) + new; t = &joined; }
        loop {
            if self.open.is_some() {
                // Up to what ends it; the end may be split in two.
                if self.hold.ends_with('\x1b') { self.hold.pop(); let ends = t.starts_with('\\'); self.shut(&mut out, true); if ends { t = &t[1..]; } else { let rest = format!("\x1b{t}"); out.extend(self.split(&rest)); return out; } continue; }
                let bell = self.open == Some(Open::Iip); let Some(i) = t.find(|c| matches!(c, '\x1b' | '\u{9c}' | '\x18' | '\x1a') || bell && c == '\x07') else { self.keep(t); return out };
                self.keep(&t[..i]); let c = t[i..].chars().next().unwrap(); t = &t[i + c.len_utf8()..];
                if c == '\x1b' { if t.is_empty() { self.hold.push(c); return out; } if let Some(r) = t.strip_prefix('\\') { t = r; self.shut(&mut out, true); } else { self.shut(&mut out, true); let rest = format!("\x1b{t}"); out.extend(self.split(&rest)); return out; } } else { self.shut(&mut out, !matches!(c, '\x18' | '\x1a')); }
                continue;
            }
            let mut text = 0; let mut at = 0; let mut again = false;
            while let Some(i) = t[at..].find('\x1b').map(|i| i + at) {
                at = i + 1; let mut cut = |out: &mut Vec<Bit>, n: usize| { if i > text { out.push(Bit::Text(t[text..i].into())); } text = i + n; at = i + n; };
                match look(&t.as_bytes()[i..]) {
                    Found::No => {} Found::More => { cut(&mut out, 0); self.hold = t[i..].into(); return out; }
                    Found::Mode(on) => self.scrolls = on, Found::Reset => (self.colours, self.scrolls) = (256, true),
                    Found::Ask(n, p) => { cut(&mut out, n); out.push(Bit::Ask(p)); } Found::Cell(n) => { cut(&mut out, n); out.push(Bit::Cell); } Found::Area(n) => { cut(&mut out, n); out.push(Bit::Area); }
                    Found::Sixel(n) => { cut(&mut out, n); self.open = Some(Open::Sixel); again = true; break; } Found::Iip(n) => { cut(&mut out, n); self.open = Some(Open::Iip); again = true; break; } Found::Kitty => { cut(&mut out, 3); self.open = Some(Open::Kitty); again = true; break; }
                }
            }
            if again { t = &t[text..]; continue; }
            if text < t.len() { out.push(Bit::Text(t[text..].into())); } return out;
        }
    }
    fn keep(&mut self, t: &str) { if self.hold.len() + t.len() > MOST { self.too_long = true; self.hold = String::new(); } if !self.too_long { self.hold += t; } }
    fn shut(&mut self, out: &mut Vec<Bit>, good: bool) { let d = std::mem::take(&mut self.hold); let o = self.open.take(); if std::mem::take(&mut self.too_long) || !good { return; } out.push(match o { Some(Open::Sixel) => Bit::Sixel(d), Some(Open::Kitty) => Bit::Kitty(d), _ => Bit::Iip(d) }); }
    /// The answer to a question about what pictures there can be. `area` is the terminal's in the window's own pixels.
    pub fn answer(&mut self, p: &[u32], area: (f32, f32)) -> Option<String> {
        let (a, b) = (*p.first()?, *p.get(1)?);
        Some(match (a, b) {
            (1, 1) => format!("\x1b[?1;0;{}S", self.colours), (1, 2) => { self.colours = 256; "\x1b[?1;0;256S".into() } (1, 3) => match p.get(2) { Some(n) if *n <= 4096 => { self.colours = *n; format!("\x1b[?1;0;{n}S") } _ => "\x1b[?1;2S".into() }, (1, 4) => "\x1b[?1;0;4096S".into(), (1, _) => "\x1b[?1;2S".into(),
            (2, 1) if area.0 * area.1 < PIXELS as f32 => format!("\x1b[?2;0;{:.0};{:.0}S", area.0, area.1), (2, 1 | 4) => "\x1b[?2;0;4096;4096S".into(), (2, _) => "\x1b[?2;2S".into(), _ => format!("\x1b[?{a};1S"),
        })
    }
}

/// The first colours of a VT340, in percent.
const FIRST: [[u8; 3]; 16] = [[0, 0, 0], [20, 20, 80], [80, 13, 13], [20, 80, 20], [80, 20, 80], [20, 80, 80], [80, 80, 20], [53, 53, 53], [26, 26, 26], [33, 33, 60], [60, 26, 26], [33, 60, 33], [60, 33, 60], [33, 60, 60], [60, 60, 33], [80, 80, 80]];
fn hls(h: u32, l: u32, s: u32) -> [u8; 3] {
    // Its circle starts at blue.
    let (h, l, s) = (((h + 240) % 360) as f32 / 60.0, l.min(100) as f32 / 100.0, s.min(100) as f32 / 100.0); let c = (1.0 - (2.0 * l - 1.0).abs()) * s; let x = c * (1.0 - (h % 2.0 - 1.0).abs()); let m = l - c / 2.0;
    let (r, g, b) = match h as u32 { 0 => (c, x, 0.0), 1 => (x, c, 0.0), 2 => (0.0, c, x), 3 => (0.0, x, c), 4 => (x, 0.0, c), _ => (c, 0.0, x) }; [r, g, b].map(|v| ((v + m) * 255.0).round() as u8)
}
pub fn sixel(d: &str, limit: u32) -> Option<Pic> {
    let b = d.as_bytes(); let limit = limit.clamp(1, 4096) as usize; let mut size = None; let (mut wide, mut high) = (0usize, 0usize); let mut px: Vec<u8> = vec![];
    // Once to know how large it is, once to paint it.
    for paint in [false, true] {
        let (mut w, mut h) = (0, 0); if paint { (w, h) = size.unwrap_or((wide, high)); if w == 0 || h == 0 || w.checked_mul(h)? > PIXELS { return None; } px = vec![0; w * h * 4]; }
        let mut pal: Vec<[u8; 3]> = (0..limit).map(|i| FIRST[i % 16].map(|v| (v as f32 * 2.55).round() as u8)).collect(); let (mut x, mut y, mut c, mut i) = (0usize, 0usize, 0usize, 0usize);
        while i < b.len() {
            let k = b[i]; i += 1; let mut nums = |b: &[u8]| { let mut l = vec![]; let mut n: Option<u32> = None; while let Some(d) = b.get(i) { match d { b'0'..=b'9' => n = Some(n.unwrap_or(0).saturating_mul(10).saturating_add((d - b'0') as u32)), b';' => { l.push(n.unwrap_or(0)); n = Some(0); } _ => break } i += 1; } l.extend(n); l };
            let mut times = 1; let mut six = k;
            match k {
                b'"' => { let n = nums(b); if let (None, [_, _, w, h, ..]) = (size, &n[..]) { if *w > 0 && *h > 0 && (wide, high) == (0, 0) { size = Some((*w as usize, *h as usize)); } } continue; }
                b'#' => { let n = nums(b); if let Some(i) = n.first() { c = *i as usize % limit; } if let [_, kind, p, q, r, ..] = n[..] { pal[c] = if kind == 1 { hls(p, q, r) } else { [p, q, r].map(|v| (v.min(100) as f32 * 2.55).round() as u8) }; } continue; }
                b'!' => { times = nums(b).first().copied().unwrap_or(1).max(1) as usize; let Some(n) = b.get(i) else { break }; six = *n; i += 1; if !(0x3f..=0x7e).contains(&six) { i -= 1; continue; } }
                b'$' => { x = 0; continue; } b'-' => { x = 0; y += 6; continue; } 0x3f..=0x7e => {} _ => continue,
            }
            let bits = six - 0x3f; if !paint { if bits != 0 { wide = wide.max(x.saturating_add(times)); high = high.max(y + 8 - bits.leading_zeros() as usize); } }
            else { for r in (0..6).filter(|r| bits >> r & 1 != 0 && y + r < h) { let row = (y + r) * w; for x in x..x.saturating_add(times).min(w) { let p = (row + x) * 4; px[p..p + 3].copy_from_slice(&pal[c]); px[p + 3] = 255; } } }
            x = x.saturating_add(times);
        }
    }
    let (w, h) = size.unwrap_or((wide, high)); Some(Pic::new(w as u32, h as u32, px, (w as f32, h as f32)))
}
/// `cell` and `area`: of the terminal, in the window's own pixels.
pub fn iip(d: &str, cell: (f32, f32), area: (f32, f32)) -> Option<Pic> {
    let (head, body) = d.strip_prefix("File=")?.split_once(':')?; let get = |k: &str| head.split(';').filter_map(|p| p.split_once('=')).find(|p| p.0 == k).map(|p| p.1); if get("inline") != Some("1") { return None; }
    let body: String = body.chars().filter(|c| !c.is_ascii_whitespace()).collect(); let b = tv_core::util::unb64_loose(&body)?; let p = crate::pics::decode(&b)?; let (w, h) = (p.w as f32, p.h as f32); if w < 1.0 || h < 1.0 { return None; }
    let dim = |v: Option<&str>, all: f32, one: f32| -> f32 { let v = v.unwrap_or("auto"); if let Some(n) = v.strip_suffix('%') { n.parse::<f32>().map_or(0.0, |n| n * all / 100.0) } else if let Some(n) = v.strip_suffix("px") { n.parse().unwrap_or(0.0) } else { v.parse::<f32>().map_or(0.0, |n| n * one) } };
    let (a, z) = (dim(get("width"), area.0, cell.0), dim(get("height"), area.1, cell.1)); let keep = get("preserveAspectRatio") != Some("0");
    let show = if a <= 0.0 && z <= 0.0 { let s = (area.0 / w).min((area.1 - cell.1) / h).min(1.0); (w * s, h * s) } else if a > 0.0 { if !keep && z > 0.0 { (a, z) } else { (a, h * a / w) } } else { (w * z / h, z) };
    if show.0 < 1.0 || show.1 < 1.0 || show.0 * show.1 > PIXELS as f32 { return None; } Some(Pic::new(p.w as u32, p.h as u32, p.px.to_vec(), (show.0.floor(), show.1.floor())))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn said(l: Vec<Bit>) -> String { l.into_iter().map(|b| match b { Bit::Text(t) => t, Bit::Sixel(d) => format!("<S {d}>"), Bit::Iip(d) => format!("<I {d}>"), Bit::Kitty(d) => format!("<K {d}>"), Bit::Ask(p) => format!("<A {p:?}>"), Bit::Cell => "<C>".into(), Bit::Area => "<W>".into() }).collect() }
    #[test] fn finds_them_however_they_are_cut() {
        let t = "a\x1b[31mb\x1bP0;1q#1~~\x1b\\c\x1b]1337;File=inline=1:QUJD\x07\x1b_Ga=T;AA\x1b\\d\x1b]0;t\x07\x1b[?2;1S\x1b[16te\x1bP$qm\x1b\\\x1b[0m"; let want = "a\x1b[31mb<S #1~~>c<I File=inline=1:QUJD><K a=T;AA>d\x1b]0;t\x07<A [2, 1]><C>e\x1bP$qm\x1b\\\x1b[0m";
        for n in 1..t.len() { let mut g = Graph::default(); let l: Vec<Bit> = t.as_bytes().chunks(n).flat_map(|c| g.split(std::str::from_utf8(c).unwrap())).collect(); assert_eq!(said(l), want, "{n}"); }
        let g = Graph::default(); assert!(g.plain("x\x1b[1;31my\x1b]0;hi\x07") && !g.plain("x\x1bPq~\x1b\\") && !g.plain("x\x1b"));
    }
    #[test] fn paints() {
        let p = sixel("#1;2;100;0;0!3~$#2;2;0;0;100-!2@", 256).unwrap(); assert_eq!((p.w, p.h), (3, 7)); let (_, _, px) = Pic { cell: (1.0, 1.0), ..p }.at(1, 1); assert_eq!((&px[..4], &px[6 * 3 * 4..6 * 3 * 4 + 4], px[6 * 3 * 4 + 11]), (&[255, 0, 0, 255][..], &[0, 0, 255, 255][..], 0));
        let p = sixel("\"1;1;2;12#1!9~", 256).unwrap(); assert_eq!((p.w, p.h), (2, 12)); assert_eq!(hls(120, 50, 100), [255, 0, 0]); assert_eq!(marked(Some(&mark(7, 3, 9))), Some((7, 3, 9)));
    }
}
