//! A text of several lines to type in: what a chat's message is written with. Things attached to it stand in the text
//! as "[Image 1]" and show, move and go as one piece.
use crate::font::{Fonts, ITALIC, REGULAR, SEMIBOLD};
use crate::mdin::{look, Mode, Style};
use std::ops::Range;
use std::time::Instant;
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

#[derive(Clone, PartialEq, Debug)] pub enum Kind { Plain, Word, Chip(usize) }
#[derive(Clone, Debug)] pub struct Piece { pub at: Range<usize>, pub x: f32, pub w: f32, pub kind: Kind, pub st: Style }
/// `h`: how much taller than others it is.
#[derive(Clone, Debug)] pub struct Line { pub at: Range<usize>, pub pieces: Vec<Piece>, pub h: f32 }
impl Default for Line { fn default() -> Line { Line { at: 0..0, pieces: vec![], h: 1.0 } } }
/// `from`: where the selection started; `chips`: the words that stand for things, and what they show.
#[derive(Default)] pub struct Edit { pub text: String, pub cur: usize, pub from: usize, pub top: i32, pub lines: Vec<Line>, pub chips: Vec<(String, String)>, /** What they show, no wider than `flow::CHIP`. */ pub label: Vec<String>, pub md: Mode, undo: Vec<(String, usize)>, redo: Vec<(String, usize)>, last: Option<(Instant, u8)>, goal: Option<f32>, size: f32, shown: Option<usize> }
/// What a key asks of the one that holds the editor.
#[derive(PartialEq, Debug)] pub enum Asks { Nothing, Changed, Moved, Copy(String), Cut(String), Paste, Not }
fn prev(t: &str, i: usize) -> usize { t[..i].char_indices().next_back().map_or(0, |c| c.0) }
fn next(t: &str, i: usize) -> usize { t[i..].chars().next().map_or(i, |c| i + c.len_utf8()) }
const LEAD: f32 = (crate::chips::LEAD + crate::chips::PAD) / 14.0;
/// How wide some letters are, looking like that.
fn wide(f: &mut Fonts, t: &str, st: Style, size: f32) -> f32 {
    if st.hide { return 0.0; } if st.pad { return size * if st.quote { 10.0 } else { 4.0 } / 14.0; } let n = size * st.scale();
    if st.code { return t.chars().map(crate::flow::cells).sum::<usize>() as f32 * 0.6 * n; } f.line(t, weight(st), n).1 + if st.indent { t.chars().count() as f32 * size * 0.5 } else { 0.0 }
}
pub fn weight(st: Style) -> usize { (if st.bold { SEMIBOLD } else { REGULAR }) | if st.italic { ITALIC } else { 0 } }

type Next<I> = std::iter::Peekable<I>;
/// The next piece of a text: a thing in it, or letters of one look up to a space.
fn i_next(chips: &mut Next<impl Iterator<Item = (Range<usize>, usize)>>, looks: &mut Next<impl Iterator<Item = (Range<usize>, Style)>>, out: &mut Vec<(Range<usize>, Kind, Style)>, t: &str) -> bool {
    let at = looks.peek().map(|l| l.0.start); if let Some(c) = chips.next_if(|c| at.is_none_or(|a| a >= c.0.end)) { if out.last().is_none_or(|o| o.0.end <= c.0.start) { out.push((c.0, Kind::Chip(c.1), Style::default())); } return true; }
    let Some((r, st)) = looks.next() else { return false }; if st.pad || st.hide { out.push((r, Kind::Plain, st)); return true; } let mut i = r.start; while i < r.end { let n = t[i..r.end].find([' ', '\n']).map_or(r.end, |n| i + n + 1); out.push((i..n, Kind::Plain, st)); i = n; } true
}
impl Edit {
    /// Where the caret was when it was last brought into view.
    pub fn last_seen(&self) -> Option<usize> { self.shown }
    pub fn see(&mut self) { self.shown = Some(self.cur); }
    pub fn set(&mut self, t: &str) { self.note(0); self.text = t.into(); self.cur = t.len(); self.from = self.cur; self.goal = None; }
    pub fn clear(&mut self) { *self = Edit { size: self.size, ..Default::default() }; }
    pub fn sel(&self) -> Range<usize> { self.from.min(self.cur)..self.from.max(self.cur) }
    /// To undo to. Letters typed in a row go together.
    fn note(&mut self, kind: u8) {
        let same = kind > 0 && self.last.is_some_and(|l| l.1 == kind && l.0.elapsed().as_millis() < 900); self.last = Some((Instant::now(), kind)); self.redo.clear();
        if !same { self.undo.push((self.text.clone(), self.cur)); if self.undo.len() > 200 { self.undo.remove(0); } }
    }
    pub fn put(&mut self, t: &str) { let t = t.replace("\r\n", "\n").replace('\r', "\n"); self.note(if t.chars().count() == 1 && t != "\n" && self.from == self.cur { 1 } else { 0 }); let r = self.sel(); self.text.replace_range(r.clone(), &t); self.cur = r.start + t.len(); self.from = self.cur; self.goal = None; }
    /// Other letters in place of some, and the caret after.
    pub fn swap(&mut self, r: Range<usize>, t: &str, at: usize) { self.note(0); self.text.replace_range(r, t); self.cur = at; self.from = at; self.goal = None; }
    fn chip_at(&self, i: usize) -> Option<Range<usize>> { self.chips.iter().filter(|c| !c.0.is_empty()).flat_map(|c| self.text.match_indices(&c.0)).map(|(a, s)| a..a + s.len()).find(|r| r.start < i && i < r.end) }
    /// Never inside a chip: to its nearer end, or on to the one the caret was going to.
    fn settle(&self, i: usize, on: i8) -> usize { match self.chip_at(i) { Some(r) => if on > 0 || on == 0 && i - r.start > r.end - i { r.end } else { r.start }, None => i } }
    fn go(&mut self, i: usize, on: i8, keep: bool) { self.cur = self.settle(i, on); if !keep { self.from = self.cur; } self.last = None; }
    fn word(&self, i: usize, back: bool) -> usize {
        let t = &self.text; let mut i = i; let w = |c: char| c.is_alphanumeric() || c == '_';
        if back { while i > 0 && !t[..i].ends_with(w) { i = prev(t, i); } while i > 0 && t[..i].ends_with(w) { i = prev(t, i); } } else { while i < t.len() && !t[i..].starts_with(w) { i = next(t, i); } while i < t.len() && t[i..].starts_with(w) { i = next(t, i); } } i
    }
    fn cut(&mut self, r: Range<usize>, kind: u8) { if r.is_empty() { return; } self.note(kind); self.text.replace_range(r.clone(), ""); self.cur = r.start; self.from = self.cur; self.goal = None; }
    pub fn key(&mut self, f: &mut Fonts, e: &KeyEvent, m: ModifiersState) -> Asks { let t = e.text.as_deref().filter(|t| !t.chars().any(char::is_control)); self.does(f, &e.logical_key, t, m) }
    pub fn does(&mut self, f: &mut Fonts, k: &Key, text: Option<&str>, m: ModifiersState) -> Asks {
        let (ctrl, shift) = (m.control_key(), m.shift_key()); let s = self.sel(); if !matches!(k, Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown)) { self.goal = None; }
        match k {
            Key::Named(NamedKey::Backspace) => { let r = if !s.is_empty() { s } else { let i = if ctrl { self.word(self.cur, true) } else { prev(&self.text, self.cur) }; self.settle(i, -1)..self.cur }; self.cut(r, if ctrl { 0 } else { 2 }); Asks::Changed }
            Key::Named(NamedKey::Delete) => { let r = if !s.is_empty() { s } else { let i = if ctrl { self.word(self.cur, false) } else { next(&self.text, self.cur) }; self.cur..self.settle(i, 1) }; self.cut(r, if ctrl { 0 } else { 3 }); Asks::Changed }
            Key::Named(NamedKey::ArrowLeft) => { let i = if !s.is_empty() && !shift { s.start } else if ctrl { self.word(self.cur, true) } else { prev(&self.text, self.cur) }; self.go(i, -1, shift); Asks::Moved }
            Key::Named(NamedKey::ArrowRight) => { let i = if !s.is_empty() && !shift { s.end } else if ctrl { self.word(self.cur, false) } else { next(&self.text, self.cur) }; self.go(i, 1, shift); Asks::Moved }
            Key::Named(n @ (NamedKey::ArrowUp | NamedKey::ArrowDown)) => {
                let (row, x) = self.caret(f); let x = self.goal.unwrap_or(x); let up = *n == NamedKey::ArrowUp;
                if up && row == 0 { if self.cur == 0 { return Asks::Not; } self.go(0, 0, shift); } else if !up && row + 1 >= self.lines.len() { if self.cur == self.text.len() { return Asks::Not; } let end = self.text.len(); self.go(end, 0, shift); }
                else { let i = self.on_line(f, if up { row - 1 } else { row + 1 }, x); self.go(i, 0, shift); } self.goal = Some(x); Asks::Moved
            }
            Key::Named(n @ (NamedKey::Home | NamedKey::End)) => { let home = *n == NamedKey::Home; let i = if ctrl { if home { 0 } else { self.text.len() } } else { let row = self.caret(f).0; self.lines.get(row).map_or(self.cur, |l| if home { l.at.start } else { self.line_end(row) }) }; self.go(i, 0, shift); Asks::Moved }
            Key::Named(NamedKey::Enter) => { self.put("\n"); Asks::Changed }
            Key::Character(c) if ctrl && !m.alt_key() => match c.to_lowercase().as_str() {
                "a" => { self.from = 0; self.cur = self.text.len(); Asks::Moved } "c" => if s.is_empty() { Asks::Nothing } else { Asks::Copy(self.text[s].into()) }, "x" => if s.is_empty() { Asks::Nothing } else { let t = self.text[s.clone()].to_owned(); self.cut(s, 0); Asks::Cut(t) }, "v" => Asks::Paste,
                "z" if shift => self.again(), "y" => self.again(), "z" => { let Some((t, c)) = self.undo.pop() else { return Asks::Nothing }; self.redo.push((std::mem::replace(&mut self.text, t), self.cur)); self.cur = c; self.from = c; self.last = None; Asks::Changed }
                _ => Asks::Not,
            },
            // AltGr is both, and writes letters.
            _ => match text.filter(|_| ctrl == m.alt_key()) { Some(t) if !t.is_empty() => { self.put(t); Asks::Changed } _ => Asks::Not },
        }
    }
    fn again(&mut self) -> Asks { let Some((t, c)) = self.redo.pop() else { return Asks::Nothing }; self.undo.push((std::mem::replace(&mut self.text, t), self.cur)); self.cur = c; self.from = c; self.last = None; Asks::Changed }
    fn line_end(&self, row: usize) -> usize { let l = &self.lines[row]; if self.text[l.at.clone()].ends_with('\n') { l.at.end - 1 } else if row + 1 < self.lines.len() { prev(&self.text, l.at.end) } else { l.at.end } }
    /// Words that mean something: a path after "@", a skill after "$", a command at the start.
    fn marked(&self, r: &Range<usize>) -> bool { let w = self.text[r.clone()].trim_end(); let start = self.text[..r.start].trim().is_empty(); let word = |s: &str| s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_alphanumeric() || "_:.-".contains(c)); w.len() > 1 && (w.starts_with('@') && w[1..].contains(['/', '.', '\\']) || w.starts_with('$') && word(&w[1..]) && w.len() > 2 || start && w.starts_with('/') && word(&w[1..]) || w.starts_with("http://") || w.starts_with("https://")) }
    /// Onto lines of a width, in letters of a size.
    pub fn lay(&mut self, f: &mut Fonts, w: f32, size: f32) {
        self.label = self.chips.iter().map(|c| crate::flow::cut(f, &c.1, REGULAR, size, (size / 14.0 * crate::flow::CHIP).min(w - size * LEAD))).collect();
        self.size = size; self.lines.clear(); let mut line = Line::default(); let mut x = 0f32; let t = std::mem::take(&mut self.text); let mut words: Vec<(Range<usize>, Kind, Style)> = vec![]; self.text = t;
        let mut chips: Vec<(Range<usize>, usize)> = self.chips.iter().enumerate().filter(|c| !c.1.0.is_empty()).flat_map(|(n, c)| self.text.match_indices(&c.0).map(move |(a, s)| (a..a + s.len(), n))).collect(); chips.sort_by_key(|c| (c.0.start, std::cmp::Reverse(c.0.end)));
        // The parts between the things in it, then every part cut where the look changes and after each space.
        let mut parts = vec![]; let mut i = 0; for c in &chips { if c.0.start < i { continue; } parts.push(i..c.0.start); i = c.0.end; } parts.push(i..self.text.len()); let looks = look(&self.text, &parts, self.md, [self.cur, self.from]);
        let mut next_chip = chips.into_iter().peekable(); let mut looks = looks.into_iter().peekable();
        while i_next(&mut next_chip, &mut looks, &mut words, &self.text) {}
        let mut from = 0; while from < words.len() {
            // Letters that stay together: up to a space, a thing, or a new line.
            let mut n = from + 1; if !matches!(words[from].1, Kind::Chip(_)) { while !self.text[words[n - 1].0.clone()].ends_with([' ', '\n']) && words.get(n).is_some_and(|w| !matches!(w.1, Kind::Chip(_))) { n += 1; } } let group = from..n; from = n;
            let whole = words[group.start].0.start..words[group.end - 1].0.end; let one = group.len() == 1; if one && words[group.start].1 == Kind::Plain && words[group.start].2 == Style::default() && self.marked(&whole) { words[group.start].1 = Kind::Word; }
            let end = !matches!(words[group.start].1, Kind::Chip(_)) && self.text[whole.clone()].ends_with('\n'); let mut bare = 0.0; for (j, (at, kind, st)) in words[group.clone()].iter().enumerate() { bare += match kind { Kind::Chip(n) => f.line(&self.label[*n], REGULAR, size).1 + size * LEAD, _ => { let t = &self.text[at.clone()]; wide(f, if j + 1 == group.len() { t.trim_end() } else { t }, *st, size) } }; }
            if x > 0.0 && bare > 0.0 && x + bare > w { self.lines.push(std::mem::take(&mut line)); line.at = whole.start..whole.start; x = 0.0; }
            for (at, kind, st) in words[group].iter().cloned() {
                let show = at.start..at.end - self.text[at.clone()].ends_with('\n') as usize; let chip = matches!(kind, Kind::Chip(_)); if st.big > 0 { line.h = line.h.max(st.scale()); }
                if !chip && !st.hide && !st.pad && bare > w { // longer than a line
                    let mut from = show.start; let mut j = from; let mut px = x; while j < show.end { let n = next(&self.text, j); let c = wide(f, &self.text[from..n], st, size); if px + c > w && j > from { line.pieces.push(Piece { at: from..j, x: px, w: w - px, kind: Kind::Plain, st }); line.at.end = j; let h = line.h; self.lines.push(std::mem::take(&mut line)); line.h = h; line.at = j..j; from = j; px = 0.0; } j = n; }
                    let c = wide(f, &self.text[from..show.end], st, size); line.pieces.push(Piece { at: from..show.end, x: px, w: c, kind: Kind::Plain, st }); x = px + c;
                } else { let full = if chip { bare } else { wide(f, &self.text[show.clone()], st, size) };
                    match line.pieces.last_mut().filter(|p| p.kind == Kind::Plain && kind == Kind::Plain && p.st == st && !st.pad && p.at.end == show.start) { Some(p) => { p.at.end = show.end; p.w = wide(f, &self.text[p.at.clone()], st, size); x = p.x + p.w; } None => { if !show.is_empty() || st.pad { line.pieces.push(Piece { at: show.clone(), x, w: full, kind, st }); } x += full; } } }
                line.at.end = at.end;
            }
            if end { self.lines.push(std::mem::take(&mut line)); line.at = whole.end..whole.end; x = 0.0; }
        }
        self.lines.push(line);
    }
    /// Where a line starts from the top, for lines of a height; past the last one, how tall all is.
    pub fn top_of(&self, row: usize, lh: f32) -> f32 { self.lines.iter().take(row).map(|l| l.h * lh).sum() }
    pub fn tall(&self, lh: f32) -> f32 { self.top_of(usize::MAX, lh) }
    /// The line at a height; before the first one -1, after the last one their number.
    pub fn row_at(&self, y: f32, lh: f32) -> i32 { if y < 0.0 { return -1; } let mut e = 0.0; for (i, l) in self.lines.iter().enumerate() { e += l.h * lh; if y < e { return i as i32; } } self.lines.len() as i32 }
    /// The caret's line, and how far in it.
    pub fn caret(&self, f: &mut Fonts) -> (usize, f32) { self.spot(f, self.cur) }
    pub fn spot(&self, f: &mut Fonts, i: usize) -> (usize, f32) {
        let row = self.lines.iter().rposition(|l| l.at.start <= i).unwrap_or(0); let Some(l) = self.lines.get(row) else { return (0, 0.0) };
        let mut x = 0.0; for p in &l.pieces { if p.at.end <= i { x = p.x + p.w; } else if p.at.start < i { x = p.x + if matches!(p.kind, Kind::Chip(_)) { p.w } else { wide(f, &self.text[p.at.start..i], p.st, self.size) }; } } (row, x)
    }
    fn on_line(&self, f: &mut Fonts, row: usize, x: f32) -> usize {
        let l = &self.lines[row]; let mut best = l.at.start;
        for p in &l.pieces { if x < p.x { break; } if x >= p.x + p.w { best = p.at.end; continue; } if matches!(p.kind, Kind::Chip(_)) { return if x < p.x + p.w / 2.0 { p.at.start } else { p.at.end }; }
            let mut last = p.x; let mut i = p.at.start; while i < p.at.end { let n = next(&self.text, i); let e = p.x + wide(f, &self.text[p.at.start..n], p.st, self.size); if x < (last + e) / 2.0 { return i; } last = e; i = n; } return p.at.end; }
        best.min(self.line_end(row).max(l.at.start))
    }
    pub fn hit(&self, f: &mut Fonts, x: f32, row: i32) -> usize { if self.lines.is_empty() { return 0; } if row < 0 { return 0; } if row as usize >= self.lines.len() { return self.text.len(); } self.on_line(f, row as usize, x) }
    /// The mouse, pressed (`n` times in a row) or moved while it is.
    pub fn point(&mut self, i: usize, n: u8, keep: bool) {
        self.goal = None; match n { 2 => { self.from = if self.text[i..].starts_with(|c: char| c.is_alphanumeric()) || self.text[..i].ends_with(|c: char| c.is_alphanumeric()) { let mut a = i; while a > 0 && self.text[..a].ends_with(|c: char| c.is_alphanumeric() || c == '_') { a = prev(&self.text, a); } a } else { i }; let mut b = i; while b < self.text.len() && self.text[b..].starts_with(|c: char| c.is_alphanumeric() || c == '_') { b = next(&self.text, b); } self.cur = b; }
            3 => { self.from = self.text[..i].rfind('\n').map_or(0, |a| a + 1); self.cur = self.text[i..].find('\n').map_or(self.text.len(), |b| i + b); } _ => self.go(i, 0, keep) }
    }
}
#[cfg(test)] mod tests {
    use super::*;
    fn k(n: NamedKey) -> Key { Key::Named(n) }
    #[test] fn typing_and_moving() {
        let mut f = Fonts::new(); let f = &mut f; let mut e = Edit::default(); let none = ModifiersState::empty(); for c in "hello wide world".chars() { e.does(f, &Key::Character(c.to_string().into()), Some(&c.to_string()), none); } e.lay(f, 80.0, 14.0); assert!(e.lines.len() >= 2);
        assert_eq!(e.does(f, &k(NamedKey::ArrowUp), None, none), Asks::Moved); let up = e.cur; assert!(up < 12); e.does(f, &k(NamedKey::ArrowDown), None, none); assert_eq!(e.cur, 16);
        e.does(f, &k(NamedKey::Backspace), None, ModifiersState::CONTROL); assert_eq!(e.text, "hello wide "); e.does(f, &Key::Character("z".into()), None, ModifiersState::CONTROL); assert_eq!(e.text, "hello wide world"); e.does(f, &Key::Character("z".into()), None, ModifiersState::CONTROL); assert_eq!(e.text, ""); e.does(f, &Key::Character("y".into()), None, ModifiersState::CONTROL); assert_eq!(e.text, "hello wide world");
        e.set("é\nb"); e.lay(f, 200.0, 14.0); assert_eq!(e.lines.len(), 2); assert_eq!(e.caret(f).0, 1); e.does(f, &k(NamedKey::Home), None, none); assert_eq!(e.cur, 3); e.does(f, &k(NamedKey::ArrowLeft), None, none); e.does(f, &k(NamedKey::ArrowLeft), None, none); assert_eq!(e.cur, 0);
    }
    #[test] fn chips_are_one_piece() {
        let mut f = Fonts::new(); let f = &mut f; let none = ModifiersState::empty(); let mut e = Edit { chips: vec![("[Image 1]".into(), "cat.png".into())], ..Default::default() }; e.set("see [Image 1] ok"); e.lay(f, 400.0, 14.0); assert_eq!(e.lines[0].pieces.len(), 3);
        e.cur = 13; e.from = 13; e.does(f, &k(NamedKey::ArrowLeft), None, none); assert_eq!(e.cur, 4); e.does(f, &k(NamedKey::ArrowRight), None, none); assert_eq!(e.cur, 13); e.does(f, &k(NamedKey::Backspace), None, none); assert_eq!(e.text, "see  ok");
        let long = "x".repeat(200); e.set(&long); e.lay(f, 100.0, 14.0); assert!(e.lines.len() > 5 && e.lines.iter().all(|l| l.pieces.iter().all(|p| p.x + p.w <= 100.5)));
    }
}
