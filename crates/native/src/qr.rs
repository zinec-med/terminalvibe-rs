//! QR codes: bytes, with error correction M.
/// Of versions 1 to 20: how many bytes of correction a block has, and how many blocks there are.
const M: [(usize, usize); 20] = [(10, 1), (16, 1), (26, 1), (18, 2), (24, 2), (16, 4), (18, 4), (22, 4), (22, 5), (26, 5), (30, 5), (22, 8), (22, 9), (24, 9), (24, 10), (28, 10), (28, 11), (26, 13), (26, 14), (26, 16)];

/// The bits a version has room for, correction and rest included.
fn room(v: usize) -> usize { let mut n = (16 * v + 128) * v + 64; if v >= 2 { let a = v / 7 + 2; n -= (25 * a - 10) * a - 55; if v >= 7 { n -= 36; } } n }
fn times(a: u8, b: u8) -> u8 { let mut z = 0u32; for i in (0..8).rev() { z = z << 1 ^ (z >> 7) * 0x11d; z ^= (b as u32 >> i & 1) * a as u32; } z as u8 }
fn correction(data: &[u8], n: usize) -> Vec<u8> {
    let mut div = vec![0u8; n]; div[n - 1] = 1; let mut root = 1;
    for _ in 0..n { for j in 0..n { div[j] = times(div[j], root); if j + 1 < n { div[j] ^= div[j + 1]; } } root = times(root, 2); }
    let mut out = vec![0u8; n]; for b in data { let f = b ^ out.remove(0); out.push(0); for (o, d) in out.iter_mut().zip(&div) { *o ^= times(*d, f); } } out
}
struct Grid { n: usize, on: Vec<bool>, fixed: Vec<bool> }
impl Grid {
    fn set(&mut self, x: usize, y: usize, on: bool) { self.on[y * self.n + x] = on; self.fixed[y * self.n + x] = true; }
    fn finder(&mut self, cx: i32, cy: i32) { for dy in -4..=4i32 { for dx in -4..=4i32 { let (x, y, d) = (cx + dx, cy + dy, dx.abs().max(dy.abs())); if (0..self.n as i32).contains(&x) && (0..self.n as i32).contains(&y) { self.set(x as usize, y as usize, d != 2 && d != 4); } } } }
    fn format(&mut self, mask: u32) {
        let mut r = mask; for _ in 0..10 { r = r << 1 ^ (r >> 9) * 0x537; } let b = (mask << 10 | r) ^ 0x5412; let bit = |i: usize| b >> i & 1 != 0; let n = self.n; // M is 0
        for i in 0..6 { self.set(8, i, bit(i)); } self.set(8, 7, bit(6)); self.set(8, 8, bit(7)); self.set(7, 8, bit(8)); for i in 9..15 { self.set(14 - i, 8, bit(i)); }
        for i in 0..8 { self.set(n - 1 - i, 8, bit(i)); } for i in 8..15 { self.set(8, n - 15 + i, bit(i)); } self.set(8, n - 8, true);
    }
    fn cost(&self) -> usize {
        let n = self.n; let at = |a: usize, b: usize, down: bool| if down { self.on[b * n + a] } else { self.on[a * n + b] }; let mut sum = 0;
        for down in [false, true] { for a in 0..n {
            let mut run = 1; for b in 1..=n { if b < n && at(a, b, down) == at(a, b - 1, down) { run += 1; } else { if run >= 5 { sum += run - 2; } run = 1; } }
            for b in 0..n.saturating_sub(10) { let is = |p: [u8; 11]| p.iter().enumerate().all(|(i, x)| at(a, b + i, down) == (*x == 1)); if is([1, 0, 1, 1, 1, 0, 1, 0, 0, 0, 0]) || is([0, 0, 0, 0, 1, 0, 1, 1, 1, 0, 1]) { sum += 40; } }
        } }
        for y in 1..n { for x in 1..n { let c = at(y, x, false); if c == at(y - 1, x, false) && c == at(y, x - 1, false) && c == at(y - 1, x - 1, false) { sum += 3; } } }
        let dark = self.on.iter().filter(|b| **b).count(); sum + (dark * 20).abs_diff(n * n * 10) / (n * n) * 10
    }
}
/// Its side, and its squares line by line. None: too long.
pub fn code(data: &[u8]) -> Option<(usize, Vec<bool>)> {
    let (v, ecc, blocks, all) = (1..=20).find_map(|v| { let (e, b) = M[v - 1]; let all = room(v) / 8; ((all - e * b) * 8 >= 4 + if v < 10 { 8 } else { 16 } + data.len() * 8).then_some((v, e, b, all)) })?; let cap = all - ecc * blocks;
    let mut bits: Vec<bool> = vec![]; let mut put = |v: usize, n: usize| for i in (0..n).rev() { bits.push(v >> i & 1 != 0); }; put(4, 4); put(data.len(), if v < 10 { 8 } else { 16 }); for b in data { put(*b as usize, 8); }
    let end = (cap * 8 - bits.len()).min(4); bits.resize(bits.len() + end, false); bits.resize(bits.len().div_ceil(8) * 8, false); let mut l: Vec<u8> = bits.chunks(8).map(|c| c.iter().fold(0, |a, b| a << 1 | *b as u8)).collect(); for i in 0..cap - l.len() { l.push(if i % 2 == 0 { 0xec } else { 0x11 }); }
    // In blocks, the short ones first, each with its correction; then a byte of each in turn.
    let short = blocks - all % blocks; let len = all / blocks - ecc; let mut at = 0; let parts: Vec<(&[u8], Vec<u8>)> = (0..blocks).map(|i| { let n = len + (i >= short) as usize; let d = &l[at..at + n]; at += n; (d, correction(d, ecc)) }).collect(); let mut out = vec![];
    for i in 0..=len { for p in &parts { if let Some(b) = p.0.get(i) { out.push(*b); } } } for i in 0..ecc { for p in &parts { out.push(p.1[i]); } }
    let n = v * 4 + 17; let mut g = Grid { n, on: vec![false; n * n], fixed: vec![false; n * n] };
    for i in 0..n { g.set(6, i, i % 2 == 0); g.set(i, 6, i % 2 == 0); } g.finder(3, 3); g.finder(n as i32 - 4, 3); g.finder(3, n as i32 - 4);
    if v > 1 { let a = v / 7 + 2; let step = (v * 8 + a * 3 + 5) / (a * 4 - 4) * 2; let mut p: Vec<usize> = (0..a - 1).map(|i| n - 7 - i * step).collect(); p.push(6); p.reverse(); for (i, x) in p.iter().enumerate() { for (j, y) in p.iter().enumerate() { if (i == 0 || j == 0) && (i == j || i == a - 1 || j == a - 1) { continue; } for dy in 0..5 { for dx in 0..5usize { g.set(x + dx - 2, y + dy - 2, dx.abs_diff(2).max(dy.abs_diff(2)) != 1); } } } } }
    if v >= 7 { let mut r = v; for _ in 0..12 { r = r << 1 ^ (r >> 11) * 0x1f25; } let b = v << 12 | r; for i in 0..18 { let (x, y, on) = (n - 11 + i % 3, i / 3, b >> i & 1 != 0); g.set(x, y, on); g.set(y, x, on); } }
    g.format(0); let mut i = 0; let mut right = n as i32 - 1;
    while right >= 1 { if right == 6 { right = 5; } for d in 0..n { for j in 0..2 { let x = (right - j) as usize; let y = if (right + 1) & 2 == 0 { n - 1 - d } else { d }; if !g.fixed[y * n + x] && i < out.len() * 8 { g.on[y * n + x] = out[i / 8] >> (7 - i % 8) & 1 != 0; i += 1; } } } right -= 2; }
    let (mut best, mut least) = (vec![], usize::MAX);
    for m in 0..8 { let was = g.on.clone(); g.format(m); for y in 0..n { for x in 0..n { let hit = match m { 0 => (x + y) % 2, 1 => y % 2, 2 => x % 3, 3 => (x + y) % 3, 4 => (x / 3 + y / 2) % 2, 5 => x * y % 2 + x * y % 3, 6 => (x * y % 2 + x * y % 3) % 2, _ => ((x + y) % 2 + x * y % 3) % 2 } == 0; if hit && !g.fixed[y * n + x] { g.on[y * n + x] ^= true; } } } let c = g.cost(); if c < least { (best, least) = (g.on.clone(), c); } g.on = was; }
    Some((n, best))
}
#[cfg(test)] mod tests {
    #[test] fn codes() {
        assert!(super::code(&[b'x'; 700]).is_none());
        for t in ["a".to_owned(), "terminalvibe://connect?url=http%3A%2F%2F192.168.1.10%3A7690&token=0123456789abcdef01234567".into(), "Z9".repeat(180), "q".repeat(600)] {
            let (n, l) = super::code(t.as_bytes()).unwrap(); assert_eq!(l.len(), n * n);
            if let Ok(d) = std::env::var("QR_OUT") { let s: String = l.chunks(n).map(|r| r.iter().map(|b| if *b { '1' } else { '0' }).collect::<String>() + "\n").collect(); std::fs::write(format!("{d}/{}.txt", t.len()), s + &t).unwrap(); }
        }
    }
}
