//! Lines of code on their own page: wrapped, coloured, and selected with the mouse.
use crate::flow::{cells, tone};
use crate::hl;
use crate::md::{self, Tone};
use crate::paint::{Canvas, Rect};
use crate::theme::{mix, Rgb, Theme};

/// A tab goes on to the next eighth column: these fill it, and don't come along when it is copied.
pub const FILL: char = '\u{0}';
#[derive(Default, Clone)] pub struct Line { pub chars: Vec<char>, pub tones: Vec<(u32, Tone)> }
/// A part of a line that fits: which line, from and to which letter.
#[derive(Clone, Copy, PartialEq, Debug)] pub struct Row { pub line: u32, pub from: u32, pub to: u32 }
/// What is selected, from where to where the mouse went: line and letter.
#[derive(Clone, Copy, PartialEq, Debug)] pub struct Sel { pub a: (usize, usize), pub b: (usize, usize) }

impl Line {
    pub fn new(parts: &[(String, Tone)]) -> Line {
        let (mut l, mut col) = (Line::default(), 0usize);
        for (t, o) in parts { for c in t.chars() { if c == '\r' { continue; } l.chars.push(c); if c == '\t' { let n = 7 - col % 8; l.chars.extend(std::iter::repeat_n(FILL, n)); col += n + 1; } else { col += cells(c); } } l.tones.push((l.chars.len() as u32, *o)); }
        l
    }
    pub fn text(&self, from: usize, to: usize) -> String { let n = self.chars.len(); self.chars[from.min(n)..to.min(n).max(from.min(n))].iter().filter(|c| **c != FILL).collect() }
}
/// A whole text, line by line, in the colours of its language.
pub fn lines(t: &str, ext: &str) -> Vec<Line> {
    let lang = match ext { "md" => "markdown", "mjs" | "cjs" | "jsx" => "javascript", "mts" | "cts" | "tsx" => "typescript", e => e }; let ink = |t: &str, l: &str| hl::code(t, l).unwrap_or_else(|| vec![(t.into(), Tone::Plain)]);
    if t.len() >= 300_000 { return big(t, |t| split(ink(t, lang))); }
    // What a Markdown file says about itself first is YAML.
    let front = if lang == "markdown" && (t.starts_with("---\n") || t.starts_with("---\r\n")) { t.split_inclusive('\n').scan(0, |n, l| { *n += l.len(); Some((*n, l)) }).skip(1).find(|x| x.1.trim_end_matches(['\r', '\n']) == "---").map_or(0, |x| x.0) } else { 0 };
    let mut o = if front > 0 { ink(&t[..front], "yaml") } else { vec![] }; o.extend(ink(&t[front..], lang)); let mut out = split(o); if t.ends_with('\n') && out.len() > 1 { out.pop(); } out
}
/// One Line for each line of a coloured text; after the last line break too.
fn split(t: md::Tones) -> Vec<Line> {
    let mut out = vec![]; let mut now: Vec<(String, Tone)> = vec![];
    for (s, o) in t { for (i, p) in s.split('\n').enumerate() { if i > 0 { out.push(Line::new(&std::mem::take(&mut now))); } if !p.is_empty() { now.push((p.to_owned(), o)); } } } out.push(Line::new(&now)); out
}
/// A long text: 80 lines at a time, as the original does, on all processors.
fn big(t: &str, f: impl Fn(&str) -> Vec<Line> + Sync) -> Vec<Line> {
    let l: Vec<&str> = t.lines().collect(); let n = std::thread::available_parallelism().map_or(2, |n| n.get()).min(8); let each = l.len().div_ceil(n).max(80).next_multiple_of(80);
    std::thread::scope(|s| { let all: Vec<_> = l.chunks(each).map(|c| s.spawn(|| c.chunks(80).flat_map(|c| f(&c.join("\n"))).collect::<Vec<_>>())).collect(); all.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect() })
}
/// One line on its own.
pub fn line(t: &str, ext: &str) -> Line { Line::new(&hl::code(t, ext).unwrap_or_else(|| vec![(t.into(), Tone::Plain)])) }
/// Where a line breaks when `cols` letters fit: after a space where there is one.
pub fn wrap(line: u32, c: &[char], cols: usize, out: &mut Vec<Row>) {
    let cols = cols.max(4); let (mut from, mut at, mut w, mut gap) = (0usize, 0usize, 0usize, 0usize);
    while at < c.len() {
        let n = if c[at] == FILL { 1 } else { cells(c[at]) };
        if w + n > cols && !(c[at] == ' ' || c[at] == FILL) {
            let cut = if gap > from { gap } else { at.max(from + 1) };
            out.push(Row { line, from: from as u32, to: cut as u32 }); from = cut; at = cut; w = 0; gap = from; continue;
        }
        w += n; at += 1; if matches!(c[at - 1], ' ' | '\t' | FILL) { gap = at; }
    }
    out.push(Row { line, from: from as u32, to: c.len() as u32 });
}
impl Sel {
    pub fn ends(&self) -> ((usize, usize), (usize, usize)) { if self.a <= self.b { (self.a, self.b) } else { (self.b, self.a) } }
    /// What of a line is in it; the second: its end too.
    fn of(&self, line: usize, n: usize) -> Option<(usize, usize, bool)> { let (a, b) = self.ends(); if line < a.0 || line > b.0 || a == b { return None; } Some((if line == a.0 { a.1.min(n) } else { 0 }, if line == b.0 { b.1.min(n) } else { n }, line < b.0)) }
    pub fn text<'l>(&self, l: impl Iterator<Item = (usize, &'l Line)>) -> Option<String> {
        let mut out: Option<String> = None; for (i, x) in l { if let Some((a, b, _)) = self.of(i, x.chars.len()) { let o = out.get_or_insert_default(); if !o.is_empty() || i > self.ends().0.0 { o.push('\n'); } *o += &x.text(a, b); } } out.filter(|t| !t.is_empty())
    }
}
/// The letter at a place in a row.
pub fn at(l: &Line, r: Row, x: f32, step: f32) -> usize {
    let mut w = 0.0; for i in r.from as usize..r.to as usize { let n = if l.chars[i] == FILL { 1.0 } else { cells(l.chars[i]) as f32 } * step; if x < w + n / 2.0 { return i; } w += n; } r.to as usize
}
/// The word around a letter.
pub fn word(l: &Line, i: usize) -> (usize, usize) {
    let is = |c: char| c.is_alphanumeric() || c == '_'; let n = l.chars.len(); if n == 0 { return (0, 0); } let i = i.min(n - 1); if !is(l.chars[i]) { return (i, i + 1); }
    let mut a = i; while a > 0 && is(l.chars[a - 1]) { a -= 1; } let mut b = i; while b < n && is(l.chars[b]) { b += 1; } (a, b)
}
pub struct Ink<'a> { pub t: &'a Theme, pub size: f32, pub fg: Rgb, pub ground: Rgb, pub sel: Option<Sel>, pub lead: i32 }
/// One row. `marks`: letters on a ground of their own (what changed in a line, what was looked for), and that ground.
#[allow(clippy::too_many_arguments)]
pub fn paint(cv: &mut Canvas, l: &Line, r: Row, key: usize, x: i32, base: i32, top: i32, ink: &Ink, marks: &[(&[(u32, u32)], Rgb)]) {
    let step = 0.6 * ink.size; let picked = ink.sel.and_then(|s| s.of(key, l.chars.len())); let (mut w, mut t) = (0.0f32, 0usize); let clip = cv.clip; let sel_c = mix(ink.ground, ink.t.accent, 0.35);
    for i in r.from as usize..r.to as usize {
        let c = l.chars[i]; let n = if c == FILL { 1.0 } else { cells(c) as f32 } * step; let px = x + w.round() as i32; let next = x + (w + n).round() as i32;
        while t + 1 < l.tones.len() && l.tones[t].0 as usize <= i { t += 1; }
        for (m, g) in marks { if m.iter().any(|m| (m.0..m.1).contains(&(i as u32))) { cv.fill(Rect::new(px, top, next - px, ink.lead), *g); } }
        if picked.is_some_and(|p| (p.0..p.1).contains(&i)) { cv.fill(Rect::new(px, top, next - px, ink.lead), sel_c); }
        if !matches!(c, ' ' | '\t' | FILL) { let (col, it) = l.tones.get(t).map_or((ink.fg, false), |o| tone(ink.t, o.1, ink.fg)); cv.letter(px, base, c, false, it, ink.size, col, clip); } w += n;
    }
    if picked.is_some_and(|p| p.2 && r.to as usize == l.chars.len()) { cv.fill(Rect::new(x + w.round() as i32, top, (step * 0.6) as i32, ink.lead), sel_c); }
}
#[cfg(test)] mod tests {
    use super::*;
    fn l(t: &str) -> Line { Line::new(&[(t.into(), Tone::Plain)]) }
    #[test] fn wraps() {
        let mut o = vec![]; let x = l("hello wide world"); wrap(0, &x.chars, 8, &mut o); assert_eq!(o.iter().map(|r| x.text(r.from as usize, r.to as usize)).collect::<Vec<_>>(), ["hello ", "wide ", "world"]);
        let mut o = vec![]; let x = l("abcdefghij"); wrap(0, &x.chars, 4, &mut o); assert_eq!(o.len(), 3); let mut o = vec![]; wrap(3, &[], 4, &mut o); assert_eq!(o, [Row { line: 3, from: 0, to: 0 }]);
        let x = l("a\tb"); assert_eq!(x.chars.len(), 9); assert_eq!(x.text(0, 9), "a\tb");
    }
    #[test] fn selects() {
        let v = [l("one two"), l("three"), l("four")]; let s = Sel { a: (2, 2), b: (0, 4) }; assert_eq!(s.text(v.iter().enumerate()).as_deref(), Some("two\nthree\nfo")); assert_eq!(word(&v[0], 5), (4, 7));
        assert_eq!(Sel { a: (1, 1), b: (1, 1) }.text(v.iter().enumerate()), None); assert_eq!(lines("a\nb\n", "txt").len(), 2); assert_eq!(lines("fn a() {\n    1\n}", "rs").len(), 3);
    }
}
