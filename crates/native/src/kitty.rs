//! Pictures by the Kitty graphics protocol (kitten icat, yazi, timg, chafa, Neovim's plugins): sent once, put anywhere, taken away by name.
//! They lie over the letters of their cells, which are there again when the picture goes.
use crate::graph::Pic;
use std::collections::HashMap;
use std::sync::Arc;

/// The letter that stands for a piece of a picture; its accents say which.
pub const HOLDER: char = '\u{10EEEE}';
/// Accents that count from 0: where each run of them starts, and how many it has. (kitty's rowcolumn-diacritics.txt)
const ACCENTS: [(u32, u32); 86] = [(0x305, 1), (0x30d, 2), (0x310, 1), (0x312, 1), (0x33d, 3), (0x346, 1), (0x34a, 3), (0x350, 3), (0x357, 1), (0x35b, 1), (0x363, 13), (0x483, 5), (0x592, 4), (0x597, 3), (0x59c, 6), (0x5a8, 2), (0x5ab, 2), (0x5af, 1), (0x5c4, 1), (0x610, 8), (0x657, 5), (0x65d, 2), (0x6d6, 7), (0x6df, 4), (0x6e4, 1), (0x6e7, 2), (0x6eb, 2), (0x730, 1), (0x732, 2), (0x735, 2), (0x73a, 1), (0x73d, 1), (0x73f, 3), (0x743, 1), (0x745, 1), (0x747, 1), (0x749, 2), (0x7eb, 7), (0x7f3, 1), (0x816, 4), (0x81b, 9), (0x825, 3), (0x829, 5), (0x951, 1), (0x953, 2), (0xf82, 2), (0xf86, 2), (0x135d, 3), (0x17dd, 1), (0x193a, 1), (0x1a17, 1), (0x1a75, 8), (0x1b6b, 1), (0x1b6d, 7), (0x1cd0, 3), (0x1cda, 2), (0x1ce0, 1), (0x1dc0, 2), (0x1dc3, 7), (0x1dcb, 2), (0x1dd1, 22), (0x1dfe, 1), (0x20d0, 2), (0x20d4, 4), (0x20db, 2), (0x20e1, 1), (0x20e7, 1), (0x20e9, 1), (0x20f0, 1), (0x2cef, 3), (0x2de0, 32), (0xa66f, 1), (0xa67c, 2), (0xa6f0, 2), (0xa8e0, 18), (0xaab0, 1), (0xaab2, 2), (0xaab7, 2), (0xaabe, 2), (0xaac1, 1), (0xfe20, 7), (0x10a0f, 1), (0x10a38, 1), (0x1d185, 5), (0x1d1aa, 4), (0x1d242, 3)];
fn count(c: char) -> Option<i32> { let mut n = 0; for (from, len) in ACCENTS { if (from..from + len).contains(&(c as u32)) { return Some((n + c as u32 - from) as i32); } n += len; } None }
/// Text without the holders in it.
pub fn without(t: &str) -> String { let mut on = false; t.chars().filter(|c| { on = *c == HOLDER || on && count(*c).is_some(); !on }).collect() }
/// The row, the column and the picture's highest byte that a holder's accents say. The one left of it says what is missing.
pub fn held(z: &[char], left: Option<(i32, i32, i32)>) -> (i32, i32, i32) { let n = |i: usize| z.get(i).copied().and_then(count); match (n(0), n(1), n(2)) { (None, ..) => left.map_or((0, 0, 0), |l| (l.0, l.1 + 1, l.2)), (Some(r), None, _) => left.filter(|l| l.0 == r).map_or((r, 0, 0), |l| (r, l.1 + 1, l.2)), (Some(r), Some(c), h) => (r, c, h.or(left.filter(|l| l.0 == r && l.1 + 1 == c).map(|l| l.2)).unwrap_or(0)) } }

/// What a terminal keeps of pictures for each, and together; and what one command may bring.
const KEPT: usize = 96 << 20; const MOST: usize = 80 << 20; const POINTS: usize = 1 << 24;
struct Image { id: u32, number: u32, w: u32, h: u32, px: Arc<Vec<u8>> }
/// `free`: its data goes as well. Cells are counted from 1.
#[derive(Debug, PartialEq, Clone, Copy)] pub enum Gone { All, One(u32, u32), Cursor, Cell(u32, u32, Option<i32>), Column(u32), Row(u32), Layer(i32), Range(u32, u32) }
/// `id` and `place` name it. `stay`: the cursor stays where it is. `held`: letters in the text say where it is, not the cursor.
pub struct Put { pub pic: Pic, pub id: u32, pub place: u32, pub layer: i32, pub stay: bool, pub held: bool }
pub enum Do { Put(Put), Gone(Gone), Say(String) }
#[derive(Default)] pub struct Kitty { parts: Option<(HashMap<char, String>, Body)>, images: Vec<Image>, last: u32 }
/// What came of the data, read as far as it goes: each piece may be filled up at its own end, or go on in the middle of four letters.
#[derive(Default)] struct Body { bytes: Vec<u8>, rest: String, bad: bool }
impl Body {
    fn add(mut self, t: &str) -> Body { self.more(t); self }
    fn more(&mut self, t: &str) { self.rest.extend(t.chars().filter(|c| !c.is_ascii_whitespace())); let n = if self.rest.ends_with('=') { self.rest.len() } else { self.rest.len() / 4 * 4 }; if n > 0 && self.rest.is_char_boundary(n) { let t: String = self.rest.drain(..n).collect(); self.read(&t); } }
    fn read(&mut self, t: &str) { match tv_core::util::unb64_loose(t) { Some(b) => self.bytes.extend(b), None => self.bad = true } }
    fn whole(mut self) -> Option<Vec<u8>> { let t = std::mem::take(&mut self.rest); if !t.is_empty() { self.read(&t); } (!self.bad).then_some(self.bytes) }
}
type Keys = HashMap<char, String>;
fn num(k: &Keys, c: char) -> u32 { k.get(&c).and_then(|v| v.parse().ok()).unwrap_or(0) }
fn layer(k: &Keys) -> i32 { k.get(&'z').and_then(|v| v.parse().ok()).unwrap_or(0) }
fn is<'k>(k: &'k Keys, c: char, or: &'k str) -> &'k str { k.get(&c).map_or(or, String::as_str) }
impl Kitty {
    /// One command, without what starts and ends it. `cell`: how large one is, in the window's own pixels.
    pub fn take(&mut self, d: &str, cell: (f32, f32)) -> Vec<Do> {
        let (head, body) = d.split_once(';').unwrap_or((d, "")); let keys: Keys = head.split(',').filter_map(|p| { let (k, v) = p.split_once('=')?; Some((k.chars().next().filter(|_| k.len() == 1)?, v.to_owned())) }).collect();
        let act = is(&keys, 'a', "t").to_owned(); if act == "d" { self.parts = None; return self.delete(&keys); }
        // What it can do, without doing it.
        if act == "q" && keys.contains_key(&'e') { return self.able(&keys); }
        // In pieces: the first says what it is, the others only bring more.
        let more = is(&keys, 'm', "0") == "1"; if let Some((_, b)) = &mut self.parts { b.more(body); if b.bytes.len() > MOST { self.parts = None; return vec![]; } if more { return vec![]; } } else if more { self.parts = Some((keys, Body::default().add(body))); return vec![]; } else { self.parts = Some((keys, Body::default().add(body))); }
        let (keys, body) = self.parts.take().unwrap(); let act = is(&keys, 'a', "t").to_owned();
        let r = match act.as_str() {
            "q" => self.read(&keys, body).map(|_| (num(&keys, 'i'), None)),
            "t" | "T" => self.read(&keys, body).map(|(w, h, px)| { let id = self.keep(&keys, w, h, px); let put = (act == "T").then(|| self.put(&keys, id, cell)); (id, put) }).and_then(|(id, p)| match p { Some(p) => p.map(|p| (id, Some(p))), None => Ok((id, None)) }),
            "p" => { let id = match num(&keys, 'i') { 0 => { let n = num(&keys, 'I'); self.images.iter().rev().find(|i| n != 0 && i.number == n).map_or(0, |i| i.id) } id => id }; self.put(&keys, id, cell).map(|p| (id, Some(p))) }
            // The first picture of a film stands still.
            "f" | "a" | "c" => Err("ENOTSUP:animation"), _ => Err("EINVAL:unknown action"),
        };
        let quiet = num(&keys, 'q'); let mut out = vec![]; let named = num(&keys, 'i') != 0 || num(&keys, 'I') != 0;
        let say = |id: u32, t: &str| { let mut s = format!("\x1b_Gi={id}"); for c in ['I', 'p'] { if num(&keys, c) != 0 { s += &format!(",{c}={}", num(&keys, c)); } } s + ";" + t + "\x1b\\" };
        match r { Ok((id, p)) => { out.extend(p.map(Do::Put)); if named && quiet == 0 { out.push(Do::Say(say(id, "OK"))); } } Err(e) => if named && quiet < 2 { out.push(Do::Say(say(num(&keys, 'i'), e))); } } out
    }
    fn able(&self, keys: &Keys) -> Vec<Do> {
        let e = is(keys, 'e', ""); if num(keys, 'i') == 0 { return vec![]; } let mut s = format!("\x1b_Gi={}", num(keys, 'i'));
        if matches!(e, "t" | "T" | "p" | "d" | "q") { s += &format!(",e={e}"); let mut l: Vec<(&char, &String)> = keys.iter().filter(|(k, v)| match k { 'f' => matches!(v.as_str(), "24" | "32" | "100"), 't' => matches!(v.as_str(), "d" | "f" | "t") || *v == "s" && cfg!(target_os = "linux"), 'o' => *v == "z", 'C' | 'U' => *v == "1", 's' | 'v' | 'S' | 'O' | 'x' | 'y' | 'w' | 'h' | 'c' | 'r' | 'p' => true, _ => false }).collect(); l.sort(); for (k, v) in l { s += &format!(",{k}={v}"); } }
        vec![Do::Say(s + ";OK\x1b\\")]
    }
    fn read(&self, k: &Keys, body: Body) -> Result<(u32, u32, Vec<u8>), &'static str> {
        const BAD: &str = "EINVAL:bad data"; let raw = body.whole().ok_or(BAD)?;
        let mut raw = match is(k, 't', "d") { "d" => raw, how => file(how, &String::from_utf8(raw).map_err(|_| BAD)?, num(k, 'O') as u64, num(k, 'S') as u64)? };
        if is(k, 'o', "") == "z" { raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&raw, 4 * POINTS).map_err(|_| BAD)?; }
        let (w, h) = (num(k, 's'), num(k, 'v')); let f = is(k, 'f', "32");
        if f == "100" { let p = crate::pics::decode(&raw).ok_or("EBADPNG:not a picture")?; if p.w < 1 || p.h < 1 || p.w as usize * p.h as usize > POINTS { return Err("EFBIG:too large"); } return Ok((p.w as u32, p.h as u32, p.px.to_vec())); }
        let one = match f { "24" => 3, "32" => 4, _ => return Err("EINVAL:unknown format") }; let n = w as usize * h as usize; if n == 0 { return Err("EINVAL:no size"); } if n > POINTS { return Err("EFBIG:too large"); } if raw.len() < n * one { return Err("ENODATA:not enough data"); } raw.truncate(n * one);
        Ok((w, h, if one == 4 { raw } else { raw.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect() }))
    }
    fn keep(&mut self, k: &Keys, w: u32, h: u32, px: Vec<u8>) -> u32 {
        let id = match num(k, 'i') { 0 => { loop { self.last = self.last % 0x3fff_ffff + 1; let id = 0x4000_0000 + self.last; if !self.images.iter().any(|i| i.id == id) { break id; } } } id => id };
        self.images.retain(|i| i.id != id); self.images.push(Image { id, number: num(k, 'I'), w, h, px: Arc::new(px) }); let mut all: usize = self.images.iter().map(|i| i.px.len()).sum(); while all > KEPT && self.images.len() > 1 { all -= self.images.remove(0).px.len(); } id
    }
    fn put(&self, k: &Keys, id: u32, cell: (f32, f32)) -> Result<Put, &'static str> {
        let i = self.images.iter().find(|i| i.id == id).ok_or("ENOENT:no such picture")?; let held = is(k, 'U', "0") == "1";
        let (x, y) = (num(k, 'x').min(i.w), num(k, 'y').min(i.h)); let side = |n: u32, room: u32| if n == 0 { room } else { n.min(room) }; let (w, h) = (side(num(k, 'w'), i.w - x), side(num(k, 'h'), i.h - y)); if w == 0 || h == 0 { return Err("EINVAL:nothing to show"); }
        let px = if (w, h) == (i.w, i.h) { i.px.clone() } else { let mut o = Vec::with_capacity((w * h * 4) as usize); for r in y..y + h { let a = ((r * i.w + x) * 4) as usize; o.extend_from_slice(&i.px[a..a + w as usize * 4]); } Arc::new(o) };
        let (c, r) = (num(k, 'c').min(1000) as f32 * cell.0, num(k, 'r').min(1000) as f32 * cell.1); let (fw, fh) = (w as f32, h as f32);
        let show = match (c > 0.0, r > 0.0) { (true, true) => (c, r), (true, _) => (c, c * fh / fw), (_, true) => (r * fw / fh, r), _ => (fw, fh) }; if show.0 * show.1 > POINTS as f32 { return Err("EFBIG:too large"); }
        // Between letters it keeps its shape, in the middle of the room it has.
        let pic = if held && c > 0.0 && r > 0.0 && (c * fh - r * fw).abs() > fw.max(fh) * 2.0 { let s = (c / fw).min(r / fh); let (a, b) = ((c / s).round().max(fw) as u32, (r / s).round().max(fh) as u32); if a as usize * b as usize > POINTS { return Err("EFBIG:too large"); } let (dx, dy) = ((a - w) / 2, (b - h) / 2); let mut o = vec![0u8; (a * b * 4) as usize]; for r in 0..h { let (f, t) = ((r * w * 4) as usize, (((r + dy) * a + dx) * 4) as usize); let n = w as usize * 4; o[t..t + n].copy_from_slice(&px[f..f + n]); } Pic::new(a, b, o, show) } else { Pic::of(w, h, px, (show.0.max(1.0), show.1.max(1.0))) };
        Ok(Put { pic, id, place: num(k, 'p'), layer: layer(k), stay: is(k, 'C', "0") == "1", held })
    }
    fn delete(&mut self, k: &Keys) -> Vec<Do> {
        let d = is(k, 'd', "a"); let free = d.starts_with(|c: char| c.is_ascii_uppercase()); let p = num(k, 'p');
        let g = match d.to_ascii_lowercase().as_str() {
            "a" => Gone::All, "i" => Gone::One(num(k, 'i'), p), "n" => { let n = num(k, 'I'); match self.images.iter().rev().find(|i| i.number == n && n != 0) { Some(i) => Gone::One(i.id, p), None => return vec![] } }
            "c" => Gone::Cursor, "p" => Gone::Cell(num(k, 'x'), num(k, 'y'), None), "q" => Gone::Cell(num(k, 'x'), num(k, 'y'), Some(layer(k))), "x" => Gone::Column(num(k, 'x')), "y" => Gone::Row(num(k, 'y')), "z" => Gone::Layer(layer(k)), "r" => Gone::Range(num(k, 'x'), num(k, 'y')), _ => return vec![],
        };
        if free { match g { Gone::One(id, 0) => self.images.retain(|i| i.id != id), Gone::Range(a, b) => self.images.retain(|i| i.id < a || i.id > b), Gone::All => self.images.clear(), _ => {} } } vec![Do::Gone(g)]
    }
}
/// A picture that is in a file, or in memory both programs see. Only a plain file, and only as much as a picture can be.
fn file(how: &str, name: &str, from: u64, size: u64) -> Result<Vec<u8>, &'static str> {
    use std::io::{Read, Seek, SeekFrom}; const NO: &str = "EBADF:cannot read the file"; let shared = how == "s"; if name.contains('\0') { return Err(NO); }
    let p = match how { "f" | "t" => std::path::PathBuf::from(name), "s" if cfg!(target_os = "linux") => { let n = name.trim_start_matches('/'); if n.is_empty() || n.contains('/') || n == ".." { return Err(NO); } std::path::Path::new("/dev/shm").join(n) } _ => return Err("EINVAL:unknown way") };
    if !p.is_absolute() || !shared && ["/proc", "/sys", "/dev"].iter().any(|d| p.starts_with(d)) || !std::fs::metadata(&p).is_ok_and(|m| m.is_file()) { return Err(NO); }
    let mut f = std::fs::File::open(&p).map_err(|_| NO)?; if from > 0 { f.seek(SeekFrom::Start(from)).map_err(|_| NO)?; } let most = MOST as u64; let mut b = vec![]; f.take(if size > 0 { size.min(most) } else { most }).read_to_end(&mut b).map_err(|_| NO)?;
    // One that was made for this only: it is gone after it was read.
    if shared || how == "t" && name.contains("tty-graphics-protocol") && (p.starts_with(std::env::temp_dir()) || p.starts_with("/tmp") || p.starts_with("/dev/shm")) { let _ = std::fs::remove_file(&p); } Ok(b)
}

#[cfg(test)] mod tests {
    use super::*;
    fn b(d: &[u8]) -> String { tv_core::util::b64(d) }
    fn told(l: &[Do]) -> String { l.iter().map(|d| match d { Do::Put(p) => format!("put {}.{} {}x{} {:?}{}", p.id, p.place, p.pic.w, p.pic.h, p.pic.show, if p.stay { " stay" } else { "" }), Do::Gone(g) => format!("{g:?}"), Do::Say(s) => s.replace("\x1b_G", "<").replace("\x1b\\", ">") }).collect::<Vec<_>>().join(" ") }
    #[test] fn sent_put_and_gone() {
        let mut k = Kitty::default(); let c = (10.0, 20.0); let four = b(&[1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(told(&k.take(&format!("a=q,i=31,s=1,v=1,f=24;{}", b(&[0, 0, 0])), c)), "<i=31;OK>"); assert_eq!(told(&k.take(&format!("a=T,i=7,s=2,v=1;{four}"), c)), "put 7.0 2x1 (2.0, 1.0) <i=7;OK>");
        assert_eq!(told(&k.take("a=p,i=7,p=3,c=4,r=2,C=1,q=1", c)), "put 7.3 2x1 (40.0, 40.0) stay"); assert_eq!(told(&k.take("a=p,i=7,x=1,c=3,q=2", c)), "put 7.0 1x1 (30.0, 30.0)"); assert_eq!(told(&k.take("a=p,i=8", c)), "<i=8;ENOENT:no such picture>");
        // In pieces, packed, without a name.
        let z = b(&miniz_oxide::deflate::compress_to_vec_zlib(&[9; 12], 6)); assert_eq!(told(&k.take(&format!("a=T,f=24,o=z,s=2,v=2,m=1;{}", &z[..4]), c)), ""); assert_eq!(told(&k.take(&format!("m=0;{}", &z[4..]), c)), format!("put {}.0 2x2 (2.0, 2.0)", 0x4000_0001));
        // Each piece filled up on its own; and pieces that end anywhere.
        k.take("a=T,s=1,v=2,m=1", c); k.take(&format!("m=1;{}", b(&[1; 5])), c); k.take(&format!("m=1;{}", b(&[1; 3])), c); assert_eq!(told(&k.take("m=0", c)), format!("put {}.0 1x2 (1.0, 2.0)", 0x4000_0002));
        k.take("a=q,i=3,s=1,v=1,m=1;AQE", c); assert_eq!(told(&k.take("m=0;BAQ", c)), "<i=3;OK>"); k.take("a=q,i=3,s=1,v=1,m=1;AQP=", c); assert_eq!(told(&k.take("m=0;AAAAAA==", c)), "<i=3;OK>");
        assert_eq!(told(&k.take(&format!("I=5,s=2,v=1;{four}"), c)), format!("<i={},I=5;OK>", 0x4000_0003u32)); assert_eq!(told(&k.take("a=d,d=n,I=5", c)), format!("One({}, 0)", 0x4000_0003)); assert_eq!(told(&k.take("a=d", c)), "All"); assert_eq!(told(&k.take("a=d,d=p,x=3,y=4", c)), "Cell(3, 4, None)");
        assert_eq!(told(&k.take("a=d,d=I,i=7", c)), "One(7, 0)"); assert_eq!(told(&k.take("a=p,i=7", c)), "<i=7;ENOENT:no such picture>"); assert_eq!(told(&k.take("i=1,s=9,v=9;AAAA", c)), "<i=1;ENODATA:not enough data>"); assert_eq!(told(&k.take("i=1,s=9,v=9,q=2;AAAA", c)), "");
        assert_eq!(told(&k.take("a=q,i=31,e=T,U=1,C=1", c)), "<i=31,e=T,C=1,U=1;OK>"); assert_eq!(told(&k.take("a=q,i=31,e=f,r=1", c)), "<i=31;OK>");
    }
    #[test] fn from_files() {
        let d = std::env::temp_dir().join(format!("tty-graphics-protocol-{}", std::process::id())); std::fs::write(&d, [7u8; 5]).unwrap(); let n = d.to_str().unwrap();
        assert_eq!(file("f", n, 1, 3).unwrap(), [7, 7, 7]); assert!(d.exists()); assert_eq!(file("t", n, 0, 0).unwrap().len(), 5); assert!(!d.exists() && file("f", n, 0, 0).is_err()); #[cfg(unix)] assert!(file("f", "/dev/zero", 0, 0).is_err() && file("s", "../../etc/hostname", 0, 0).is_err());
    }
    #[test] fn holders() {
        let a = |n: i32| ACCENTS.iter().flat_map(|r| r.0..r.0 + r.1).nth(n as usize).and_then(char::from_u32).unwrap(); assert_eq!((a(0), a(1), count(a(296)), count('a')), ('\u{305}', '\u{30d}', Some(296), None));
        assert_eq!(held(&[a(2), a(5)], None), (2, 5, 0)); assert_eq!(held(&[], Some((2, 5, 1))), (2, 6, 1)); assert_eq!(held(&[a(2)], Some((2, 5, 1))), (2, 6, 1)); assert_eq!(held(&[a(3)], Some((2, 5, 1))), (3, 0, 0)); assert_eq!(held(&[a(1), a(2), a(3)], None), (1, 2, 3));
    }
}
