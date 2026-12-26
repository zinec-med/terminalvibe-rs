//! What changed in a file, kept small: its text once, and for each line where it is in there. Colours, breaks and marks are only worked out for lines that show.
use crate::code::{self, Line, Row};
use crate::flow::cells;
use serde_json::Value;

/// No line there.
pub const NO: usize = usize::MAX;
/// A line of the changes. `op`: ' ', '+', '-', '\\' (no newline there) or '@' (where the next lines begin). `pair`: the line it became, or was.
#[derive(Clone, Copy, Debug)] pub struct Entry { pub op: u8, pub old: u32, pub new: u32, at: u32, len: u32, pair: u32 }
/// What stands in one line across: a line of the changes, or two side by side. `same`: they are the same, before and after. `n`: how many rows it takes.
#[derive(Clone, Copy, PartialEq, Debug)] pub struct Band { pub a: u32, pub b: u32, pub same: bool, pub n: u16 }
impl Band {
    fn new(a: usize, b: usize, same: bool) -> Band { Band { a: a as u32, b: b as u32, same, n: 1 } }
    pub fn left(&self) -> usize { if self.a == u32::MAX { NO } else { self.a as usize } }
    pub fn right(&self) -> usize { if self.b == u32::MAX { NO } else { self.b as usize } }
    pub fn has(&self, l: usize) -> bool { self.left() == l || self.right() == l }
}
/// Lines that didn't change and aren't shown: from which line on (before, after), and how many; None: how many isn't known. `line`: the '@' after them, or NO at the end of the file.
#[derive(Clone, Copy, PartialEq, Debug)] pub struct Gap { pub line: usize, pub old: u32, pub new: u32, pub n: Option<u32> }
/// How a file was laid out: letters in a line (0: not broken), side by side, without changes in space only, scale, and the comments on it.
#[derive(Clone, Copy, PartialEq, Debug, Default)] pub struct Fit { pub cols: usize, pub split: bool, pub hide: bool, pub row: i32, pub sep: i32, pub mark: usize }
#[derive(Default)] pub struct File {
    pub path: String, pub name: String, pub dir: String, pub add: i64, pub del: i64, pub made: bool, pub guessed: bool, pub open: bool, pub gone: bool, pub clash: bool, pub new: bool, pub staged: bool, /** It checks others. */ pub test: bool, /** The rest of it can be read. */ pub live: bool, pub sums: Vec<String>, pub list: Vec<Entry>,
    text: String, ext: String, /** Of the patch as it came. */ sum: u64, /** How many lines the file has, once known. */ pub total: Option<u32>, fit: Fit, pub bands: Vec<Band>, /** Where each band begins, and where the last ends. */ pub tops: Vec<i32>, pub gaps: Vec<Gap>, /** The longest line. */ pub wide: usize,
}
/// A line as it shows.
pub struct Seen { pub line: Line, pub rows: Vec<Row>, pub marks: Vec<(u32, u32)> }

fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
fn patch(f: &Value) -> String { match f["patches"].as_array() { Some(l) => l.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n"), None => st(f, "patch").into() } }
/// "@@ -a,b +c,d @@": where a part is.
fn place(h: &str) -> Option<[u32; 4]> {
    let r = h.strip_prefix("@@ -")?; let (a, r) = r.split_once(" +")?; let (b, _) = r.split_once(" @@")?;
    let two = |s: &str| -> Option<(u32, u32)> { match s.split_once(',') { Some((a, b)) => Some((a.parse().ok()?, b.parse().ok()?)), None => Some((s.parse().ok()?, 1)) } };
    let (a, b) = (two(a)?, two(b)?); Some([a.0, a.1, b.0, b.1])
}
pub fn covers(f: &Value, line: usize) -> bool { let n = line as u32; patch(f).lines().filter_map(place).any(|p| n >= p[0] && n < p[0] + p[1] || n >= p[2] && n < p[2] + p[3]) }
/// A file that only checks others.
pub fn is_test(p: &str) -> bool {
    let p = p.replace('\\', "/").to_lowercase(); let (dir, name) = p.rsplit_once('/').unwrap_or(("", &p));
    dir.split('/').any(|d| matches!(d, "test" | "tests" | "__tests__" | "spec" | "specs" | "e2e" | "testdata" | "__snapshots__")) || name.contains(".test.") || name.contains(".spec.") || name.contains("_test.") || name.starts_with("test_")
}
/// The longest common part of two lists: which of the one is which of the other, in order. None: too much to look at.
fn common<T: PartialEq>(a: &[T], b: &[T]) -> Option<Vec<(usize, usize)>> {
    let p = a.iter().zip(b).take_while(|x| x.0 == x.1).count(); let s = a[p..].iter().rev().zip(b[p..].iter().rev()).take_while(|x| x.0 == x.1).count();
    let (x, y) = (&a[p..a.len() - s], &b[p..b.len() - s]); let (n, m) = (x.len(), y.len()); if n * m > 250_000 { return None; }
    let w = m + 1; let mut t = vec![0u16; (n + 1) * w];
    for i in (0..n).rev() { for j in (0..m).rev() { t[i * w + j] = if x[i] == y[j] { t[(i + 1) * w + j + 1] + 1 } else { t[(i + 1) * w + j].max(t[i * w + j + 1]) }; } }
    let mut out: Vec<(usize, usize)> = (0..p).map(|i| (i, i)).collect(); let (mut i, mut j) = (0, 0);
    while i < n && j < m { if x[i] == y[j] { out.push((p + i, p + j)); i += 1; j += 1; } else if t[(i + 1) * w + j] >= t[i * w + j + 1] { i += 1; } else { j += 1; } }
    out.extend((0..s).map(|i| (a.len() - s + i, b.len() - s + i))); Some(out)
}
/// Words, spaces and signs of a line, each with where it is.
fn words(c: &[char]) -> Vec<(usize, usize)> {
    let kind = |c: char| if c.is_alphanumeric() || c == '_' { 0 } else if c.is_whitespace() || c == code::FILL { 1 } else { 2 }; let mut out: Vec<(usize, usize)> = vec![];
    for (i, x) in c.iter().enumerate() { match out.last_mut() { Some(l) if kind(*x) < 2 && kind(c[i - 1]) == kind(*x) => l.1 = i + 1, _ => out.push((i, i + 1)) } } out
}
/// Which letters of two lines are other words. Lines with next to nothing in common have no marks: all of them is new.
pub fn marks(a: &[char], b: &[char]) -> (Vec<(u32, u32)>, Vec<(u32, u32)>) {
    let (wa, wb) = (words(a), words(b)); let (sa, sb): (Vec<&[char]>, Vec<&[char]>) = (wa.iter().map(|w| &a[w.0..w.1]).collect(), wb.iter().map(|w| &b[w.0..w.1]).collect());
    let Some(same) = common(&sa, &sb) else { return (vec![], vec![]) }; let solid = |l: &[char]| l.iter().filter(|c| !c.is_whitespace() && **c != code::FILL).count();
    let kept: usize = same.iter().map(|s| solid(sa[s.0])).sum(); if kept * 5 < solid(a).min(solid(b)) { return (vec![], vec![]); }
    let left = |w: &[(usize, usize)], c: &[char], had: Vec<usize>| {
        let mut out: Vec<(u32, u32)> = vec![]; let mut had = had.into_iter().peekable();
        for (i, x) in w.iter().enumerate() { if had.peek() == Some(&i) { had.next(); continue; } match out.last_mut() { Some(l) if c[l.1 as usize..x.0].iter().all(|c| c.is_whitespace()) => l.1 = x.1 as u32, _ => out.push((x.0 as u32, x.1 as u32)) } }
        out.retain(|m| c[m.0 as usize..m.1 as usize].iter().any(|c| !c.is_whitespace()) || out_is_all_space(c)); out
    };
    (left(&wa, a, same.iter().map(|s| s.0).collect()), left(&wb, b, same.iter().map(|s| s.1).collect()))
}
fn out_is_all_space(c: &[char]) -> bool { c.iter().all(|c| c.is_whitespace()) }
fn sum(t: &str) -> u64 { use std::hash::{DefaultHasher, Hash, Hasher}; let mut h = DefaultHasher::new(); t.hash(&mut h); h.finish() }

impl File {
    pub fn new(f: &Value, cwd: &str) -> File {
        let path = st(f, "path"); let base = cwd.trim_end_matches(['/', '\\']);
        let rel = if !base.is_empty() && path.len() > base.len() && path.is_char_boundary(base.len()) && path[..base.len()].eq_ignore_ascii_case(base) && path[base.len()..].starts_with(['/', '\\']) { &path[base.len() + 1..] } else { path };
        let (dir, name) = rel.rsplit_once(['/', '\\']).unwrap_or(("", rel)); let yes = |k: &str| f[k] == true;
        let mut o = File { test: is_test(rel), path: path.into(), name: name.into(), dir: dir.into(), ext: name.rsplit_once('.').map_or(String::new(), |e| e.1.to_lowercase()), add: f["add"].as_i64().unwrap_or(0), del: f["del"].as_i64().unwrap_or(0), made: yes("made"), gone: yes("gone"), clash: yes("clash"), new: yes("new"), staged: yes("staged"), sums: f["sums"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_owned)).collect(), ..File::default() };
        o.read(patch(f)); o
    }
    fn read(&mut self, text: String) {
        self.sum = sum(&text); let mut spot = 0; let mut parts: Vec<(Option<(usize, usize)>, Vec<(u8, usize, usize)>)> = vec![];
        for l in text.split('\n') {
            let at = spot; spot += l.len() + 1; let l = l.trim_end_matches('\r'); if l.starts_with("@@") { parts.push((Some((at, l.len())), vec![])); continue; } if parts.is_empty() { parts.push((None, vec![])); }
            let op = l.as_bytes().first().copied().filter(|c| b" +-\\".contains(c)); parts.last_mut().unwrap().1.push(match op { Some(o) => (o, at + 1, l.len() - 1), None => (b' ', at, l.len()) });
        }
        for p in &mut parts { while p.1.last().is_some_and(|l| l.0 == b' ' && l.2 == 0) { p.1.pop(); } } parts.retain(|p| !p.1.is_empty());
        let head = |p: &Option<(usize, usize)>| p.and_then(|p| place(&text[p.0..p.0 + p.1])); let made = parts.iter().all(|p| head(&p.0).is_none() && p.1.iter().all(|l| l.0 == b'+'));
        self.list = Vec::with_capacity(parts.iter().map(|p| p.1.len() + 1).sum());
        for (h, l) in &parts {
            let at = head(h); if at.is_none() && !made { self.guessed = true; } let from = |a: u32, n: u32| if n == 0 { a + 1 } else { a.max(1) }; let (mut a, mut b) = at.map_or((1, 1), |p| (from(p[0], p[1]), from(p[2], p[3])));
            // What Git says the part is in.
            let said = h.map_or((0, 0), |h| { let t = &text[h.0..h.0 + h.1]; let n = t.get(2..).and_then(|r| r.find("@@")).map_or(t.len(), |n| n + 4); let r = &t[n.min(t.len())..]; let skip = r.len() - r.trim_start().len(); (h.0 + n.min(t.len()) + skip, r.trim_start().len()) });
            self.list.push(Entry { op: b'@', old: a, new: b, at: said.0 as u32, len: said.1 as u32, pair: u32::MAX });
            for (op, at, len) in l { let mut e = Entry { op: *op, old: 0, new: 0, at: *at as u32, len: *len as u32, pair: u32::MAX }; match op { b'-' => { e.old = a; a += 1; } b'+' => { e.new = b; b += 1; } b'\\' => {} _ => { (e.old, e.new) = (a, b); a += 1; b += 1; } } self.list.push(e); }
        }
        self.made |= made; self.text = text;
        let l = &mut self.list; let run = |l: &[Entry], i: usize, op: u8| i + l[i..].iter().take_while(|e| e.op == op).count(); let mut i = 0;
        while i < l.len() { let j = run(l, i, b'-'); let k = run(l, j, b'+'); if j > i { for n in 0..(j - i).min(k - j) { l[i + n].pair = (j + n) as u32; l[j + n].pair = (i + n) as u32; } } i = k.max(i + 1); }
    }
    pub fn str(&self, l: usize) -> &str { let e = &self.list[l]; &self.text[e.at as usize..(e.at + e.len) as usize] }
    pub fn same_as(&self, o: &File) -> bool { self.sum == o.sum && self.path == o.path && self.staged == o.staged }
    /// Takes over what the same file showed before the folder was looked at again.
    pub fn stay(&mut self, o: File) { let (sums, add, del) = (std::mem::take(&mut self.sums), self.add, self.del); *self = File { sums, add, del, ..o }; }
    /// Its letters, tabs filled up, without colours.
    pub fn plain(&self, l: usize) -> Line { Line::new(&[(self.str(l).to_owned(), crate::md::Tone::Plain)]) }
    pub fn seen(&self, l: usize) -> Seen {
        let e = &self.list[l]; let line = if matches!(e.op, b'@' | b'\\') { self.plain(l) } else { code::line(self.str(l), &self.ext) }; let mut rows = vec![]; if self.fit.cols > 0 { code::wrap(l as u32, &line.chars, self.fit.cols, &mut rows); } else { rows.push(Row { line: l as u32, from: 0, to: line.chars.len() as u32 }); }
        let marks = if e.pair == u32::MAX { vec![] } else { let o = self.plain(e.pair as usize); if e.op == b'-' { marks(&line.chars, &o.chars).0 } else { marks(&o.chars, &line.chars).1 } }; Seen { line, rows, marks }
    }
    /// How many rows a line takes, and how many letters it has.
    fn rows(&self, l: usize, cols: usize) -> (usize, usize) {
        let t = self.str(l); if t.is_ascii() && !t.contains('\t') { let n = t.len(); if cols == 0 || n <= cols { return (1, n); } }
        let c = self.plain(l); let n = c.chars.iter().map(|c| if *c == code::FILL { 1 } else { cells(*c) }).sum(); if cols == 0 || n <= cols { return (1, n); } let mut r = vec![]; code::wrap(0, &c.chars, cols, &mut r); (r.len(), n)
    }
    /// Lays it out, when it isn't yet for this. `keep`: a line that has to show; `under`: how high what hangs under a line is.
    pub fn lay(&mut self, fit: Fit, keep: &dyn Fn(usize) -> bool, under: &dyn Fn(&Band) -> i32) {
        if self.fit == fit && !self.tops.is_empty() { return; } let same = (self.fit.cols, self.fit.split, self.fit.hide) == (fit.cols, fit.split, fit.hide) && !self.tops.is_empty() && !fit.hide; self.fit = fit;
        if !same { self.gaps = self.missing(); let mut l = bands(self, fit.split, fit.hide, keep); self.wide = 0; for b in &mut l { let n = |s: &mut File, l: usize| if l == NO || s.list[l].op == b'@' { 0 } else { let (n, w) = s.rows(l, fit.cols); s.wide = s.wide.max(w); n }; b.n = if b.same && !fit.split { n(self, b.right()) } else { n(self, b.left()).max(n(self, b.right())) }.min(u16::MAX as usize) as u16; } l.shrink_to_fit(); self.bands = l; }
        let mut y = 0; self.tops.clear(); self.tops.reserve_exact(self.bands.len() + 1); for b in &self.bands { self.tops.push(y); y += if b.n == 0 { if self.gap(b.left()).is_some() || self.guessed && b.a > 0 { fit.sep } else { 0 } } else { b.n as i32 * fit.row } + under(b); } self.tops.push(y);
    }
    /// How high all of it is.
    pub fn high(&self) -> i32 { self.tops.last().copied().unwrap_or(0) + if self.gap(NO).is_some() { self.fit.sep } else { 0 } }
    pub fn gap(&self, l: usize) -> Option<Gap> { self.gaps.iter().find(|g| g.line == l).copied() }
    fn missing(&self) -> Vec<Gap> {
        let mut out = vec![]; if self.guessed || self.made || self.gone || self.clash || self.list.iter().all(|e| e.op != b'-' && e.op != b'+') { return out; } let (mut a, mut b, mut calm) = (1, 1, 0);
        for (i, e) in self.list.iter().enumerate() { match e.op { b'@' => { if e.new > b { out.push(Gap { line: i, old: a, new: b, n: Some(e.new - b) }); } (a, b) = (e.old, e.new); calm = 0; } b'\\' => calm = 0, _ => { if e.old > 0 { a = e.old + 1; } if e.new > 0 { b = e.new + 1; } calm = if e.op == b' ' { calm + 1 } else { 0 }; } } }
        // Git shows three lines after a change when there are that many.
        match self.total { Some(t) if t >= b => out.push(Gap { line: NO, old: a, new: b, n: Some(t + 1 - b) }), None if calm >= 3 && self.live => out.push(Gap { line: NO, old: a, new: b, n: None }), _ => {} } out
    }
    /// Lines of the file that weren't shown come in before entry `at`, the first being line `new`. How many.
    pub fn grow(&mut self, at: usize, gap: &Gap, new: u32, l: &[&str]) -> usize {
        let mut add = Vec::with_capacity(l.len()); for (i, t) in l.iter().enumerate() { let p = self.text.len(); self.text += t; let n = new + i as u32; add.push(Entry { op: b' ', old: gap.old + (n - gap.new), new: n, at: p as u32, len: t.len() as u32, pair: u32::MAX }); }
        let n = add.len(); for e in &mut self.list { if e.pair != u32::MAX && e.pair as usize >= at { e.pair += n as u32; } } self.list.splice(at..at, add); self.tops.clear(); n
    }
    pub fn anew(&mut self) { self.tops.clear(); }
    pub fn starts(&mut self, l: usize, old: u32, new: u32) { let e = &mut self.list[l]; (e.old, e.new) = (old, new); self.tops.clear(); }
    /// The parts Git knows it by: which of them a line is in.
    pub fn part(&self, l: usize) -> Option<(usize, &String)> { let n = self.list[..=l].iter().filter(|e| e.op == b'@').count().checked_sub(1)?; Some((n, self.sums.get(n)?)) }
    /// From where to where in its bands a part goes: its first change, and its last.
    pub fn span(&self, n: usize) -> Option<(usize, usize)> {
        let (mut p, mut from, mut to) = (0, None, 0); for (i, b) in self.bands.iter().enumerate() { let l = if b.left() == NO { b.right() } else { b.left() }; if self.list[l].op == b'@' { p += 1; if p > n + 1 { break; } } else if p == n + 1 && !b.same { from = from.or(Some(i)); to = i; } } Some((from?, to))
    }
    pub fn letter(&self) -> &'static str { if self.clash { "!" } else if self.gone { "D" } else if self.made { "A" } else { "M" } }
    pub fn rel(&self) -> String { if self.dir.is_empty() { self.name.clone() } else { format!("{}/{}", self.dir, self.name) } }
}
/// What stands beside what, and in which order. `hide`: what differs only in its space is the same, and a part with nothing else goes; `keep`: but for these lines.
fn bands(f: &File, split: bool, hide: bool, keep: &dyn Fn(usize) -> bool) -> Vec<Band> {
    let l = &f.list; let mut out: Vec<Band> = Vec::with_capacity(l.len()); let (mut i, mut part, mut some) = (0, 0, true); let bare = |i: usize| f.str(i).chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let shut = |out: &mut Vec<Band>, part: usize, some: bool| if !some && !out[part..].iter().any(|b| [b.left(), b.right()].iter().any(|l| *l != NO && keep(*l))) { out.truncate(part); };
    while i < l.len() {
        if l[i].op == b'@' { shut(&mut out, part, some); (part, some) = (out.len(), !hide); out.push(Band::new(i, NO, false)); i += 1; continue; } if l[i].op == b'\\' { out.push(Band::new(i, NO, false)); i += 1; continue; } if l[i].op == b' ' { out.push(Band::new(i, i, true)); i += 1; continue; }
        let j = i + l[i..].iter().take_while(|e| e.op == b'-').count(); let k = j + l[j..].iter().take_while(|e| e.op == b'+').count();
        let mut same = if hide && j > i && k > j { common(&(i..j).map(bare).collect::<Vec<_>>(), &(j..k).map(bare).collect::<Vec<_>>()).unwrap_or_default() } else { vec![] }; same.push((j - i, k - j)); let (mut a, mut b) = (i, j);
        for (x, y) in same { let (ea, eb) = (i + x, j + y); some |= ea > a || eb > b; if split { for n in 0..(ea - a).max(eb - b) { out.push(Band::new(if a + n < ea { a + n } else { NO }, if b + n < eb { b + n } else { NO }, false)); } } else { out.extend((a..ea).map(|n| Band::new(n, NO, false)).chain((b..eb).map(|n| Band::new(NO, n, false)))); } if ea < j && eb < k { out.push(Band::new(ea, eb, true)); } (a, b) = (ea + 1, eb + 1); }
        i = k;
    } shut(&mut out, part, some); out
}
/// One line of the list of files: a folder, or a file. `at`: which.
#[derive(Clone, PartialEq, Debug)] pub struct Twig { pub deep: usize, pub name: String, pub dir: Option<String>, pub at: usize, pub shut: bool }
/// The files in their folders. A folder with nothing but another in it is one with that.
pub fn tree(files: &[(usize, String)], shut: &std::collections::HashSet<String>) -> Vec<Twig> {
    fn walk(l: &[(usize, &str)], base: &str, deep: usize, shut: &std::collections::HashSet<String>, out: &mut Vec<Twig>) {
        let mut dirs: std::collections::BTreeMap<&str, Vec<(usize, &str)>> = Default::default(); let mut own: Vec<(usize, &str)> = vec![]; for (i, p) in l { match p.split_once('/') { Some((d, r)) => dirs.entry(d).or_default().push((*i, r)), None => own.push((*i, p)) } }
        for (d, mut l) in dirs { let mut name = d.to_owned(); while let Some(d) = l[0].1.split_once('/').map(|x| x.0).filter(|d| l.iter().all(|x| x.1.split_once('/').is_some_and(|y| y.0 == *d))) { name = format!("{name}/{d}"); let n = d.len() + 1; for x in &mut l { x.1 = &x.1[n..]; } }
            let path = format!("{base}{name}"); let is = shut.contains(&path); out.push(Twig { deep, name, dir: Some(path.clone()), at: l[0].0, shut: is }); if !is { walk(&l, &format!("{path}/"), deep + 1, shut, out); } }
        own.sort_by_key(|x| x.1.to_lowercase()); for (i, n) in own { out.push(Twig { deep, name: n.into(), dir: None, at: i, shut: false }); }
    }
    let l: Vec<(usize, &str)> = files.iter().map(|f| (f.0, f.1.as_str())).collect(); let mut out = vec![]; walk(&l, "", 0, shut, &mut out); out
}
#[cfg(test)] mod tests {
    use super::*; use serde_json::json;
    fn of(p: &str) -> File { File::new(&json!({ "path": "/w/src/a.rs", "patch": p }), "/w") }
    fn lay(f: &mut File, split: bool, hide: bool) { f.lay(Fit { cols: 0, split, hide, row: 20, sep: 24, mark: 0 }, &|_| false, &|_| 0); }
    #[test] fn beside() {
        let f = of("@@ -1,4 +1,4 @@\n one\n-two\n-  three\n+TWO\n+three\n+four\n@@ -9,1 +9,1 @@\n-x  y\n+x y"); let s = |split, hide, keep: usize| bands(&f, split, hide, &|l| l == keep).iter().map(|b| (if b.left() == NO { 0 } else { b.left() }, if b.right() == NO { 0 } else { b.right() }, b.same)).collect::<Vec<_>>();
        assert_eq!(s(false, false, 99), [(0, 0, false), (1, 1, true), (2, 0, false), (3, 0, false), (0, 4, false), (0, 5, false), (0, 6, false), (7, 0, false), (8, 0, false), (0, 9, false)]);
        assert_eq!(s(true, false, 99), [(0, 0, false), (1, 1, true), (2, 4, false), (3, 5, false), (0, 6, false), (7, 0, false), (8, 9, false)]);
        assert_eq!(s(true, true, 99), [(0, 0, false), (1, 1, true), (2, 4, false), (3, 5, true), (0, 6, false)]); assert_eq!(s(false, true, 9).len(), 8);
    }
    #[test] fn reads() {
        let f = of("@@ -3,2 +3,3 @@ fn a\n one\n-let x = 1;\n+let x = 2;\n+more\n \n"); assert_eq!((f.name.as_str(), f.dir.as_str(), f.made, f.guessed), ("a.rs", "src", false, false)); assert_eq!(f.list.iter().map(|e| (e.op, e.old, e.new)).collect::<Vec<_>>(), [(b'@', 3, 3), (b' ', 3, 3), (b'-', 4, 0), (b'+', 0, 4), (b'+', 0, 5)]); assert_eq!((f.str(0), f.str(3)), ("fn a", "let x = 2;"));
        assert_eq!(f.seen(2).marks, [(8, 9)]); let f = File::new(&json!({ "path": "b", "patches": ["+a", "+b"] }), ""); assert!(f.made && !f.guessed); assert_eq!(f.list[2].new, 2); assert!(of("@@\n-ab c\n+ab d").guessed);
        assert!(covers(&json!({ "patch": "@@ -3,2 +10,3 @@\n" }), 12)); assert!(!covers(&json!({ "patch": "@@ -3,2 +10,3 @@\n" }), 6));
    }
    #[test] fn marked() {
        let c = |s: &str| s.chars().collect::<Vec<_>>(); let m = |a: &str, b: &str| marks(&c(a), &c(b)); assert_eq!(m("foo(a)", "foo(a, b)").1, [(5, 8)]); assert_eq!(m("let rate = 7;", "let share = 7;"), (vec![(4, 8)], vec![(4, 9)])); assert_eq!(m("abc def", "xyz uvw"), (vec![], vec![])); assert_eq!(m("x = one two three;", "x = four five six;").0, [(4, 17)]);
    }
    #[test] fn unfolds() {
        let mut f = of("@@ -10,7 +10,7 @@\n l10\n l11\n l12\n-l13\n+L13\n l14\n l15\n l16\n@@ -30,4 +30,4 @@\n l30\n-l31\n+L31\n l32\n l33\n"); lay(&mut f, false, false);
        assert_eq!(f.gaps, [Gap { line: 0, old: 1, new: 1, n: Some(9) }, Gap { line: 9, old: 17, new: 17, n: Some(13) }]); assert_eq!(f.high(), 24 * 2 + 20 * 13);
        // From below, and from above.
        let g = f.gaps[1]; assert_eq!(f.grow(9, &g, 17, &["l17", "l18"]), 2); lay(&mut f, false, false); assert_eq!(f.gap(11), Some(Gap { line: 11, old: 19, new: 19, n: Some(11) })); let g = f.gap(11).unwrap(); f.starts(11, 28, 28); f.grow(12, &g, 28, &["l28", "l29"]); lay(&mut f, false, false);
        assert_eq!(f.gap(11).unwrap().n, Some(9)); assert_eq!((f.str(12), f.list[12].old, f.list[13].new, f.str(14)), ("l28", 28, 29, "l30")); let p = f.list[15].pair as usize; assert_eq!((f.str(15), f.str(p)), ("l31", "L31"));
        f.total = Some(40); f.tops.clear(); lay(&mut f, true, false); assert_eq!(f.gap(NO).unwrap().n, Some(7)); assert_eq!(f.span(0), Some((4, 4)));
        // Its end isn't known, but there may be more.
        let mut f = of("@@ -1,4 +1,4 @@\n-a\n+b\n c\n d\n e\n"); f.live = true; lay(&mut f, false, false); assert_eq!(f.gaps, [Gap { line: NO, old: 5, new: 5, n: None }]);
    }
    #[test] fn folders() {
        let l: Vec<(usize, String)> = ["README.md", "src/cart/total.ts", "src/old.ts", "a/b/c/x.rs", "a/b/c/A.rs"].iter().enumerate().map(|(i, p)| (i, p.to_string())).collect(); let t = tree(&l, &Default::default());
        assert_eq!(t.iter().map(|t| (t.deep, t.name.as_str(), t.dir.is_some())).collect::<Vec<_>>(), [(0, "a/b/c", true), (1, "A.rs", false), (1, "x.rs", false), (0, "src", true), (1, "cart", true), (2, "total.ts", false), (1, "old.ts", false), (0, "README.md", false)]);
        assert_eq!(tree(&l, &["src".to_string()].into()).len(), 5); assert!(is_test("src/a.test.ts") && is_test("tests/x.py") && !is_test("src/latest.ts"));
    }
}
