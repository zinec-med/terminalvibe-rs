//! Markdown while it is typed: how the letters of a message look before it is sent. Every letter stays in the text,
//! so the caret and what is sent are as typed; what only marks something hides until the caret is at it.
use std::ops::Range;

/// `tone`: 0 as text, 1 dim (a mark), 2 muted, 3 accent. `bullet`: 1 "•", 2 "◦" in place of the letter. `pad`: nothing but room.
#[derive(Clone, Copy, PartialEq, Debug, Default)] pub struct Style { pub bold: bool, pub italic: bool, pub strike: bool, pub code: bool, pub block: bool, pub tone: u8, pub hide: bool, pub big: u8, pub quote: bool, pub bullet: u8, pub indent: bool, pub ultra: bool, pub pad: bool }
impl Style { pub fn scale(self) -> f32 { let b = match self.big { 1 => 1.3, 2 => 1.15, _ => 1.0 }; if self.code { b * 0.9 } else { b } } }
#[derive(Clone, Copy, PartialEq, Debug, Default)] pub enum Mode { #[default] Off, Marks, Rendered }
struct Spans<'a> { t: &'a str, out: Vec<(Range<usize>, Style)>, mode: Mode, at: [usize; 2] }
fn word(c: char) -> bool { c.is_ascii_alphanumeric() || c == '_' }

impl Spans<'_> {
    fn open(&self, r: &Range<usize>) -> bool { self.at.iter().any(|c| r.start <= *c && *c <= r.end) }
    fn put(&mut self, r: Range<usize>, st: Style) { if !r.is_empty() || st.pad { self.out.push((r, st)); } }
    fn mark(&mut self, r: Range<usize>, open: bool, st: Style) { let st = Style { tone: 1, hide: self.mode == Mode::Rendered && !open, ..st }; self.put(r, st); }
    /// The word that has its own colors.
    fn plain(&mut self, r: Range<usize>, st: Style) {
        let t = self.t; let mut i = r.start;
        for (a, w) in t[r.clone()].match_indices("ultrathink") { let (a, b) = (r.start + a, r.start + a + w.len()); if t[r.start..a].ends_with(word) || t[b..r.end].starts_with(word) { continue; } self.put(i..a, st); self.put(a..b, Style { ultra: true, ..st }); i = b; }
        self.put(i..r.end, st);
    }
    fn inline(&mut self, r: Range<usize>, st: Style) {
        let t = self.t; let (mut i, mut last) = (r.start, r.start);
        while i < r.end {
            let Some((n, inner, end, kind)) = token(&t[r.clone()], i - r.start) else { i += t[i..].chars().next().map_or(1, char::len_utf8); continue }; let (inner, end) = (inner.start + r.start..inner.end + r.start, end + r.start);
            self.plain(last..i, st); let open = self.open(&(i..end));
            match kind {
                '`' => { let c = Style { code: true, ..st }; let pad = Style { pad: true, ..c }; let room = self.mode == Mode::Rendered; if room { self.put(i..i, pad); } self.mark(i..i + n, open, c); self.put(inner.clone(), c); self.mark(inner.end..end, open, c); if room { self.put(end..end, pad); } }
                '[' => { let c = Style { tone: 3, ..st }; self.mark(i..i + 1, open, c); self.plain(inner.clone(), c); self.mark(inner.end..end, open, c); }
                _ => { let c = match kind { '=' => Style { bold: true, ..st }, '~' => Style { strike: true, tone: 2, ..st }, _ => Style { italic: true, ..st } }; self.mark(i..i + n, open, c); self.inline(inner.clone(), c); self.mark(inner.end..end, open, c); }
            }
            i = end; last = end;
        }
        self.plain(last..r.end, st);
    }
}
/// What starts at a place of a line: how long its mark is, what is in it, where it ends, and which it is.
fn token(t: &str, i: usize) -> Option<(usize, Range<usize>, usize, char)> {
    let s = &t[i..]; let c = s.chars().next()?;
    match c {
        '`' => { let n = s.len() - s.trim_start_matches('`').len(); let a = i + n; let len = t[a..].find('`').filter(|l| *l > 0)?; let b = a + len; t[b..].starts_with(&s[..n]).then_some((n, a..b, b + n, '`')) }
        '[' => { let b = i + 1 + s[1..].find(']').filter(|l| *l > 0)?; let u = t[b..].strip_prefix("](")?; let l = u.find([')', ' ', '\t']).filter(|l| *l > 0 && u[*l..].starts_with(')'))?; Some((1, i + 1..b, b + 2 + l + 1, '[')) }
        '*' | '_' | '~' => {
            let two = if c == '*' { "**" } else if c == '_' { "__" } else { "~~" };
            if s.starts_with(two) { let a = i + 2; if t[a..].starts_with(|c: char| !c.is_whitespace()) { let mut from = a + t[a..].chars().next().map_or(0, char::len_utf8); while let Some(l) = t[from..].find(two) { let b = from + l; if !t[..b].ends_with(char::is_whitespace) { return Some((2, a..b, b + 2, if c == '~' { '~' } else { '=' })); } from = b + 1; } } }
            if c == '~' || t[..i].ends_with(|c: char| word(c) || c == '*') { return None; }
            let a = i + 1; let b = a + t[a..].find(['*', '_'])?; let inside = &t[a..b]; if inside.is_empty() || inside.starts_with(char::is_whitespace) || inside.ends_with(char::is_whitespace) || !t[b..].starts_with(c) || t[b + 1..].starts_with(|c: char| word(c) || c == '*') { return None; } Some((1, a..b, b + 1, '_'))
        }
        _ => None,
    }
}
/// The mark a list's line starts with: the room before it, the mark, the room after it.
fn list(l: &str) -> Option<(usize, usize, usize)> {
    let a = l.len() - l.trim_start().len(); let r = &l[a..]; let n = if r.starts_with(['-', '*', '+']) { 1 } else { let d = r.bytes().take_while(u8::is_ascii_digit).count(); if d == 0 || !r[d..].starts_with(['.', ')']) { return None; } d + 1 };
    let s = r[n..].len() - r[n..].trim_start().len(); if s == 0 { None } else { Some((a, a + n, a + n + s)) }
}
/// How the letters look, in order, for the parts of a text between the things in it. `at`: the caret, and where the selection started.
pub fn look(t: &str, parts: &[Range<usize>], mode: Mode, at: [usize; 2]) -> Vec<(Range<usize>, Style)> {
    let mut s = Spans { t, out: vec![], mode, at };
    for p in parts {
        if mode == Mode::Off { s.plain(p.clone(), Style::default()); continue; }
        let mut fence = false; let mut a = p.start; let mut start = a == 0 || t[..a].ends_with('\n');
        loop {
            let b = t[a..p.end].find('\n').map_or(p.end, |n| a + n); let l = &t[a..b]; let none = Style::default(); let block = Style { code: true, block: true, ..none };
            if start && l.trim_start().starts_with("```") { fence = !fence; let o = s.open(&(a..b)); s.mark(a..b, o, block); }
            else if fence { s.put(a..b, block); }
            else if !start { s.inline(a..b, none); }
            else if let Some(n) = Some(l.bytes().take_while(|c| *c == b'#').count()).filter(|n| (1..=6).contains(n) && l[*n..].starts_with(' ')) { let st = Style { bold: true, big: if mode == Mode::Rendered && n < 3 { n as u8 } else { 0 }, ..none }; let o = s.open(&(a..b)); s.mark(a..a + n + 1, o, st); s.inline(a + n + 1..b, st); }
            else if l.trim_start().starts_with('>') { let n = l.len() - l.trim_start().len() + 1; let n = n + l[n..].starts_with(char::is_whitespace) as usize; let st = Style { tone: 2, ..none }; if mode == Mode::Rendered { s.put(a..a, Style { pad: true, quote: true, ..none }); } let o = s.open(&(a..b)); s.mark(a..a + n, o, st); s.inline(a + n..b, st); }
            else if let Some((i, m, _)) = list(l) {
                let dash = l[i..].starts_with(['-', '*', '+']); let deep = l[..i].chars().map(|c| if c == '\t' { 2 } else { 1 }).sum::<usize>() / 2 % 2; let e = m + l[m..].chars().next().map_or(0, char::len_utf8);
                s.put(a..a + i, Style { indent: mode == Mode::Rendered, ..none }); let st = Style { tone: 2, ..none }; if dash && mode == Mode::Rendered { s.put(a + i..a + m, Style { bullet: 1 + deep as u8, ..st }); s.put(a + m..a + e, st); } else { s.put(a + i..a + e, st); } s.inline(a + e..b, none);
            } else { s.inline(a..b, none); }
            if b >= p.end { break; } s.put(b..b + 1, none); a = b + 1; start = true;
        }
    }
    s.out
}
/// What Shift+Enter, Tab or Shift+Tab does in a list: the part of the text to change, what with, and the caret after. `None`: not in a list.
pub fn list_key(v: &str, sel: Range<usize>, tab: bool, shift: bool) -> Option<Option<(Range<usize>, String, usize)>> {
    let s = sel.start; let ls = v[..s].rfind('\n').map_or(0, |i| i + 1); let le = v[s..].find('\n').map_or(v.len(), |i| s + i); let l = &v[ls..le]; let (i, m, r) = list(l)?;
    if tab {
        let above = v[..ls].strip_suffix('\n').map(|p| p.rsplit('\n').next().unwrap_or("")).and_then(list); let most = above.map_or(0, |a| a.0 + 2);
        if shift { let n = i.min(2); if n == 0 { return Some(None); } return Some(Some((ls..ls + n, String::new(), ls.max(s.saturating_sub(n))))); }
        return Some((i + 2 <= most).then(|| (ls..ls, "  ".into(), s + 2)));
    }
    if l[r..].trim().is_empty() { return Some(Some((ls..le, String::new(), ls))); }
    let mark = &l[i..m]; let next = match mark[..mark.len() - 1].parse::<u64>() { Ok(n) => format!("{}{}", n + 1, &mark[mark.len() - 1..]), Err(_) => mark.into() }; let ins = format!("\n{}{next}{}", &l[..i], &l[m..r]); let at = s + ins.len(); Some(Some((sel, ins, at)))
}

#[cfg(test)] mod tests {
    use super::*;
    /// What shows of a text, with the letters that hide left out.
    fn seen(t: &str, at: usize) -> String { look(t, &[0..t.len()], Mode::Rendered, [at, at]).iter().filter(|s| !s.1.hide).map(|s| &t[s.0.clone()]).collect() }
    #[test] fn marks_hide_away_from_the_caret() {
        let far = "\n\nx"; for (a, b) in [("**bold** and *it* `co*de*` ~~no~~", "bold and it co*de* no"), ("# Head", "Head"), ("> said", "said"), ("[a b](http://x.y/z)", "a b"), ("snake_case_name 2*3*4 ** a", "snake_case_name 2*3*4 ** a"), ("***x***", "*x*"), ("```js\nlet a;\n```", "\nlet a;\n"), ("é **ü**", "é ü"), ("[a](b c)", "[a](b c)")] { let t = format!("{a}{far}"); assert_eq!(seen(&t, t.len()), format!("{b}{far}"), "{a}"); }
        assert_eq!(seen("**bold** *it*", 3), "**bold** it"); assert_eq!(seen("**bold** *it*", 8), "**bold** it");
        for t in ["**a", "`", "``", "[", "[]()", "- ", "#", "*é", "_", "~~", "> ", "1. x ultrathink", "* * *", "`` ` ``", "\n", "\n\n", "__é__ü"] { for m in [Mode::Off, Mode::Marks, Mode::Rendered] { let l = look(t, &[0..t.len()], m, [0, 0]); let all: String = l.iter().map(|s| &t[s.0.clone()]).collect(); assert_eq!(all, t); } }
        let l = look("  - x ultrathink", &[0..16], Mode::Rendered, [0, 0]); assert_eq!(l[1].1.bullet, 2); assert!(l.last().unwrap().1.ultra);
    }
    #[test] fn lists_go_on() {
        let go = |t: &str, tab, shift| { let s = t.len(); let (r, w, c) = list_key(t, s..s, tab, shift)??; let mut v = t.to_owned(); v.replace_range(r, &w); assert!(v.is_char_boundary(c)); Some(Some((v, c))) };
        assert_eq!(go("9. a", false, true), Some(Some(("9. a\n10. ".into(), 9)))); assert_eq!(go("- a\n- ", false, true), Some(Some(("- a\n".into(), 4)))); assert_eq!(go("- a\n- b", true, false), Some(Some(("- a\n  - b".into(), 9)))); assert_eq!(go("- a", true, false), None); assert_eq!(list_key("- a", 3..3, true, false), Some(None)); assert_eq!(go("- a\n  - b", true, true), Some(Some(("- a\n- b".into(), 7)))); assert_eq!(list_key("a", 1..1, true, false), None);
    }
}
