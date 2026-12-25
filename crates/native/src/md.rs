//! Markdown as the agents write it, read by the original's own rules: into blocks of styled text.
use crate::hl;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Style { pub bold: bool, pub italic: bool, pub strike: bool, pub under: bool, pub code: bool, pub mark: bool, pub math: bool, pub small: bool, pub link: Option<Rc<str>>, /// An icon before it, and its colour (0: the text's): a file, a skill, a thread named in a message.
    pub chip: Option<(String, u32)> }
#[derive(Clone, PartialEq, Debug)]
pub struct Span { pub text: String, pub style: Style }
pub type Line = Vec<Span>;
#[derive(Clone, PartialEq, Debug)]
pub struct Item { pub depth: usize, pub num: Option<u32>, pub text: Line }
#[derive(Clone, PartialEq, Debug)]
pub enum Block {
    Text(Vec<Line>), Head(u8, Line), List(Vec<Item>), Table { align: Vec<u8>, rows: Vec<Vec<Line>>, source: String }, Quote(Vec<Line>), Rule,
    Code { tag: String, text: String, closed: bool }, Math(String), Image { src: String, alt: String }, More { title: Line, open: bool, inner: Vec<Block> },
    /// HTML with a layout of its own; and the same as text.
    Html(String, Vec<Block>),
}
fn word(c: char) -> bool { c.is_alphanumeric() || c == '_' }

/// The style a tag gives, and whether it has a meaning here at all.
fn tag(name: &str, on: bool, st: &mut Style) -> bool {
    match name {
        "b" | "strong" => st.bold = on, "i" | "em" | "cite" | "dfn" | "var" => st.italic = on, "s" | "strike" | "del" => st.strike = on, "u" | "ins" => st.under = on,
        "code" | "samp" | "kbd" | "tt" => st.code = on, "mark" => st.mark = on, "small" | "sub" | "sup" => st.small = on,
        "abbr" | "big" | "font" | "q" | "rp" | "rt" | "ruby" | "span" | "time" | "wbr" => {}
        _ => return false,
    }
    true
}
fn attr(tag: &str, name: &str) -> Option<String> {
    let low = tag.to_ascii_lowercase(); let mut from = 0;
    while let Some(i) = low[from..].find(name).map(|i| i + from) {
        from = i + name.len();
        if !low[..i].ends_with(|c: char| c.is_whitespace()) { continue; }
        let Some(v) = tag[from..].trim_start().strip_prefix('=') else { continue }; let v = v.trim_start();
        return Some(match v.chars().next()? { q @ ('"' | '\'') => v[1..].split(q).next()?.to_owned(), _ => v.split([' ', '>']).next()?.to_owned() }).map(|v| entities(&v));
    }
    None
}
/// &amp; and its like.
pub fn entities(t: &str) -> String {
    if !t.contains('&') { return t.into(); }
    let (mut out, mut rest) = (String::new(), t);
    while let Some(i) = rest.find('&') {
        out += &rest[..i]; rest = &rest[i..];
        let end = rest.find(';').filter(|e| *e < 12);
        let c = end.and_then(|e| Some(match &rest[1..e] {
            "amp" => '&', "lt" => '<', "gt" => '>', "quot" => '"', "apos" => '\'', "nbsp" => '\u{a0}', "copy" => '©', "reg" => '®', "trade" => '™', "hellip" => '…', "mdash" => '—', "ndash" => '–', "rarr" => '→', "larr" => '←',
            "uarr" => '↑', "darr" => '↓', "times" => '×', "middot" => '·', "bull" => '•', "check" => '✓', "deg" => '°', "euro" => '€', "laquo" => '«', "raquo" => '»', "ldquo" => '“', "rdquo" => '”', "lsquo" => '‘', "rsquo" => '’', "eacute" => 'é', "le" => '≤', "ge" => '≥', "ne" => '≠', "infin" => '∞',
            n => { let n = n.strip_prefix('#')?; char::from_u32(if let Some(h) = n.strip_prefix(['x', 'X']) { u32::from_str_radix(h, 16).ok()? } else { n.parse().ok()? })? }
        }));
        match (c, end) { (Some(c), Some(e)) => { out.push(c); rest = &rest[e + 1..]; } _ => { out.push('&'); rest = &rest[1..]; } }
    }
    out + rest
}
/// Its bare text.
pub fn words(l: &[Block]) -> String {
    let line = |l: &Line| l.iter().map(|s| s.text.as_str()).collect::<String>(); let all = |l: &[Line]| l.iter().map(line).collect::<Vec<_>>().join("\n");
    l.iter().map(|b| match b { Block::Text(l) | Block::Quote(l) => all(l), Block::Head(_, l) => line(l), Block::List(l) => l.iter().map(|i| line(&i.text)).collect::<Vec<_>>().join("\n"), Block::Table { rows, .. } => rows.iter().map(|r| r.iter().map(line).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n"), Block::Code { text, .. } | Block::Math(text) => text.clone(), Block::More { title, inner, .. } => format!("{}\n{}", line(title), words(inner)), Block::Html(_, l) => words(l), _ => String::new() }).collect::<Vec<_>>().join("\n")
}
pub fn is_image(p: &str) -> bool { let p = p.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase(); [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp"].iter().any(|e| p.ends_with(e)) }

struct Inline { out: Line, now: String, st: Style, pics: Vec<(String, String)> }
impl Inline {
    fn flush(&mut self) { if !self.now.is_empty() { let text = std::mem::take(&mut self.now); self.out.push(Span { text, style: self.st.clone() }); } }
    fn styled(&mut self, t: &str, f: impl FnOnce(&mut Style), before: char) { self.flush(); let was = self.st.clone(); f(&mut self.st); self.read(t, before); self.flush(); self.st = was; }
    fn plain(&mut self, t: &str, f: impl FnOnce(&mut Style)) { self.flush(); let mut st = self.st.clone(); f(&mut st); self.out.push(Span { text: t.into(), style: st }); }
    fn read(&mut self, t: &str, before: char) {
        let (mut i, mut prev) = (0, before);
        while i < t.len() {
            let r = &t[i..]; let c = r.chars().next().unwrap();
            let next = |n: usize| r[n..].chars().next().unwrap_or(' ');
            let mut took = 0;
            match c {
                '`' => if let Some(e) = r[1..].find('`').filter(|e| *e > 0) { self.plain(&r[1..1 + e], |s| s.code = true); took = e + 2; },
                '*' if r.starts_with("**") => if let Some(e) = r[2..].find("**").filter(|e| *e > 0) { self.styled(&r[2..2 + e], |s| s.bold = true, '*'); took = e + 4; },
                '*' | '_' if !(word(prev) || prev == '*') && !next(1).is_whitespace() => {
                    let mut from = 1;
                    while let Some(e) = r[from..].find(c).map(|e| e + from) {
                        let (b, a) = (r[..e].chars().next_back().unwrap(), r[e + 1..].chars().next().unwrap_or(' '));
                        if e > 1 && !b.is_whitespace() && b != c && !(word(a) || a == '*') { self.styled(&r[1..e], |s| s.italic = true, c); took = e + 1; break; }
                        if c == '*' { break; } from = e + 1;
                    }
                }
                '~' if r.starts_with("~~") => if let Some(e) = r[2..].find("~~").filter(|e| *e > 0) { self.styled(&r[2..2 + e], |s| s.strike = true, '~'); took = e + 4; },
                '!' | '[' if c == '[' || r.starts_with("![") => took = self.link(r, c == '!'),
                'h' if (r.starts_with("http://") || r.starts_with("https://")) && !word(prev) && !matches!(prev, '=' | '"' | '\'' | '/') && self.st.link.is_none() => {
                    let e = r.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '`' | ')' | ']')).unwrap_or(r.len());
                    let u = r[..e].trim_end_matches(['.', ',', ';', ':', '!', '?']);
                    if u.len() > 8 { let l: Rc<str> = u.into(); self.plain(u, |s| s.link = Some(l)); took = u.len(); }
                }
                '$' if !matches!(prev, '\\' | '$') && !word(prev) && !next(1).is_whitespace() && next(1) != '$' => if let Some(e) = r[1..].find('$').map(|e| e + 1) {
                    let (b, a) = (r[..e].chars().next_back().unwrap(), r[e + 1..].chars().next().unwrap_or(' '));
                    if !b.is_whitespace() && b != '\\' && !word(a) && a != '$' { self.plain(&r[1..e], |s| s.math = true); took = e + 1; }
                },
                '\\' if r.starts_with("\\(") => if let Some(e) = r.find("\\)").filter(|e| *e > 2) { self.plain(&r[2..e], |s| s.math = true); took = e + 2; },
                '<' => took = self.tag(r),
                '&' => { let n = r.find(';').filter(|e| *e < 12).map_or(0, |e| e + 1); if n > 0 { let e = entities(&r[..n]); if e != r[..n] { self.now += &e; took = n; } } }
                _ => {}
            }
            if took == 0 { self.now.push(c); took = c.len_utf8(); }
            prev = t[..i + took].chars().next_back().unwrap_or(' '); i += took;
        }
    }
    /// [label](target), ![alt](picture). How much of the text it takes; 0: it isn't one.
    fn link(&mut self, r: &str, bang: bool) -> usize {
        let from = 1 + bang as usize;
        let Some(e) = r[from..].find("](").map(|e| e + from) else { return 0 };
        let label = &r[from..e]; if label.contains(']') && !label.contains('[') { return 0; }
        let rest = &r[e + 2..];
        let (href, used) = if let Some(q) = rest.strip_prefix('<') { let Some(n) = q.find(">)") else { return 0 }; (&q[..n], n + 3) }
            else { let (mut deep, mut n) = (0, None); for (i, c) in rest.char_indices() { match c { '(' => deep += 1, ')' if deep == 0 => { n = Some(i); break; } ')' => deep -= 1, _ => {} } } let Some(n) = n else { return 0 }; (&rest[..n], n + 1) };
        // A title after the target isn't part of it.
        let href = href.split(" \"").next().unwrap_or("").trim(); if href.is_empty() || href.contains(char::is_whitespace) && !rest.starts_with('<') { return 0; }
        let local = !href.split('/').next().unwrap_or("").contains(':') || href.as_bytes().get(1) == Some(&b':');
        let shows = (bang || local) && (is_image(href) && local || bang && (href.starts_with("http") || href.starts_with("data:image/")));
        if shows { self.pics.push((href.into(), label.into())); }
        if !(bang && shows) { let l: Rc<str> = href.into(); let label = if label.is_empty() { href } else { label }; self.styled(label, |s| s.link = Some(l), '['); }
        e + 2 + used
    }
    fn tag(&mut self, r: &str) -> usize {
        if r.starts_with("<!--") { return r.find("-->").map_or(0, |e| e + 3); }
        let Some(e) = r.find('>') else { return 0 };
        let inner = &r[1..e]; let off = inner.starts_with('/');
        let name = inner.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
        if name.is_empty() || name.chars().any(|c| c.is_ascii_uppercase()) { return 0; }
        match name {
            "br" => self.now.push('\n'),
            "a" => { self.flush(); self.st.link = if off { None } else { attr(inner, "href").map(|h| h.into()) }; }
            "img" => if let Some(s) = attr(inner, "src") { self.pics.push((s, attr(inner, "alt").unwrap_or_default())); },
            _ => { self.flush(); if !tag(name, !off, &mut self.st) { return 0; } }
        }
        e + 1
    }
}
/// A line's text with its styles, and the pictures it shows.
fn inline(t: &str, pics: &mut Vec<(String, String)>) -> Line {
    let mut i = Inline { out: vec![], now: String::new(), st: Style::default(), pics: vec![] };
    i.read(t, ' '); i.flush(); pics.append(&mut i.pics); i.out
}
pub fn line(t: &str) -> Line { inline(t, &mut vec![]) }
fn lines_of(l: Line) -> Vec<Line> {
    let mut out = vec![vec![]];
    for s in l { for (i, p) in s.text.split('\n').enumerate() { if i > 0 { out.push(vec![]); } if !p.is_empty() { out.last_mut().unwrap().push(Span { text: p.into(), style: s.style.clone() }); } } }
    out
}
fn marker(l: &str) -> Option<(usize, Option<u32>, &str)> {
    let t = l.trim_start(); let deep = l[..l.len() - t.len()].chars().map(|c| if c == '\t' { 4 } else { 1 }).sum();
    let (num, n) = if t.starts_with(['-', '*', '+']) { (None, 1) } else { let d = t.bytes().take_while(u8::is_ascii_digit).count(); if d == 0 || d > 9 || !t[d..].starts_with(['.', ')']) { return None; } (Some(t[..d].parse().unwrap_or(1)), d + 1) };
    t[n..].starts_with(char::is_whitespace).then(|| (deep, num, t[n..].trim_start()))
}
fn row(l: &str) -> bool { let t = l.trim(); t.len() > 1 && t.starts_with('|') && t.ends_with('|') }
fn cells(l: &str) -> Vec<String> {
    let t = l.trim(); let t = t.strip_prefix('|').unwrap_or(t); let t = if t.ends_with("\\|") { t } else { t.strip_suffix('|').unwrap_or(t) };
    let (mut out, mut esc) = (vec![String::new()], false);
    for c in t.chars() { match c { '|' if !esc => out.push(String::new()), '|' => { let l = out.last_mut().unwrap(); l.pop(); l.push('|'); } c => out.last_mut().unwrap().push(c) } esc = c == '\\'; }
    out.into_iter().map(|c| c.trim().to_owned()).collect()
}
fn ruler(l: &str) -> bool { let c = cells(l); l.contains('-') && c.iter().all(|c| { let d = c.trim_start_matches(':').trim_end_matches(':'); !d.is_empty() && d.bytes().all(|b| b == b'-') }) }
fn rule(l: &str) -> bool { let t: Vec<char> = l.chars().filter(|c| !c.is_whitespace()).collect(); t.len() >= 3 && matches!(t[0], '-' | '*' | '_') && t.iter().all(|c| *c == t[0]) }

/// HTML that lays text out, as the markdown that does.
fn html(t: &str) -> String {
    if !t.contains('<') { return t.into(); }
    const BLOCK: &str = " address article aside blockquote caption center col colgroup dd details div dl dt figcaption figure footer h1 h2 h3 h4 h5 h6 header hr li main nav ol p section summary table tbody td tfoot th thead tr ul pre ";
    let (mut out, mut i, mut lists, mut table) = (String::new(), 0, Vec::<Option<u32>>::new(), None::<(usize, usize)>);
    while i < t.len() {
        let r = &t[i..]; let c = r.chars().next().unwrap();
        if c == '`' { let e = r[1..].find(['`', '\n']).map_or(r.len(), |e| e + 2); out += &r[..e]; i += e; continue; }
        let end = if c == '<' { r.find('>') } else { None };
        let Some(e) = end else { out.push(c); i += c.len_utf8(); continue };
        let inner = &r[1..e]; let off = inner.starts_with('/');
        let name = inner.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
        if name.is_empty() || !BLOCK.contains(&format!(" {name} ")) { out.push(c); i += 1; continue; }
        i += e + 1;
        let fresh = |out: &mut String| { while out.ends_with([' ', '\t']) { out.pop(); } if !out.is_empty() && !out.ends_with('\n') { out.push('\n'); } };
        if let Some((rows, cols)) = &mut table {
            // Inside a table a line is a row.
            match (name, off) { ("tr", false) => { fresh(&mut out); out.push('|'); *cols = 0; } ("td" | "th", false) => *cols += 1, ("td" | "th", true) => { while out.ends_with(char::is_whitespace) { out.pop(); } out.push('|'); }
                ("tr", true) => { if *rows == 0 { out += &format!("\n|{}", "---|".repeat((*cols).max(1))); } *rows += 1; out.push('\n'); } ("table", true) => { table = None; out.push('\n'); } _ => {} }
            let r = &t[i..]; i += r.len() - r.trim_start().len(); continue;
        }
        match (name, off) {
            ("table", false) => { fresh(&mut out); table = Some((0, 0)); }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => { fresh(&mut out); out += &"#".repeat((name.as_bytes()[1] - b'0') as usize); out.push(' '); }
            ("ul", false) => lists.push(None), ("ol", false) => lists.push(Some(0)), ("ul" | "ol", true) => { lists.pop(); if lists.is_empty() { fresh(&mut out); } }
            ("li", false) => { fresh(&mut out); out += &"  ".repeat(lists.len().saturating_sub(1)); match lists.last_mut() { Some(Some(n)) => { *n += 1; out += &format!("{n}. "); } _ => out += "- " } }
            ("hr", _) => { fresh(&mut out); out += "---\n"; } ("blockquote", false) => { fresh(&mut out); out += "> "; }
            ("details", false) => { fresh(&mut out); out += if inner.contains(" open") { "\u{e000}+\n" } else { "\u{e000}-\n" }; } ("details", true) => { fresh(&mut out); out += "\u{e001}\n"; }
            ("summary", false) => { fresh(&mut out); out += "\u{e002}"; }
            ("pre", false) => { fresh(&mut out); let e = t[i..].find("</pre>").unwrap_or(t.len() - i); let b = entities(&t[i..i + e]); let b = b.trim_start_matches("<code>").trim_end_matches("</code>"); out += &format!("\u{e003}{}\n", b.trim_matches('\n').replace('\n', "\u{e004}")); i = (i + e + 6).min(t.len()); }
            _ => fresh(&mut out),
        }
        let r = &t[i..]; if out.ends_with([' ', '\n', '\u{e002}']) { i += r.len() - r.trim_start_matches([' ', '\t', '\n']).len(); }
    }
    out
}
fn blocks(t: &str, out: &mut Vec<Block>) {
    // $$…$$ and \[…\] are a block of their own.
    for (a, b) in [("$$", "$$"), ("\\[", "\\]")] { if let Some(i) = t.find(a) { if let Some(e) = t[i + 2..].find(b).filter(|e| !t[i + 2..i + 2 + e].trim().is_empty()) {
        blocks(&t[..i], out); out.push(Block::Math(t[i + 2..i + 2 + e].trim().into())); return blocks(&t[i + 2 + e + 2..], out);
    } } }
    let t = html(t); let l: Vec<&str> = t.split('\n').collect(); let mut i = 0; let mut pics = vec![]; let first = out.len();
    let text = |out: &mut Vec<Block>, l: Vec<Line>| if let Some(Block::Text(x)) = (out.len() > first).then(|| out.last_mut().unwrap()) { x.extend(l); } else { out.push(Block::Text(l)); };
    while i < l.len() {
        let s = l[i];
        if s.starts_with('\u{e000}') {
            let (from, mut deep) = (i + 1, 1); i += 1;
            while i < l.len() { if l[i].starts_with('\u{e000}') { deep += 1; } if l[i].starts_with('\u{e001}') { deep -= 1; if deep == 0 { break; } } i += 1; }
            let body = &l[from..i.min(l.len())]; let has = body.first().is_some_and(|b| b.starts_with('\u{e002}'));
            let mut inner = vec![]; blocks(&body[has as usize..].join("\n"), &mut inner);
            out.push(Block::More { title: line(if has { body[0].trim_start_matches('\u{e002}').trim() } else { "Details" }), open: s.contains('+'), inner });
        }
        else if s.starts_with('\u{e001}') {}
        else if let Some(b) = s.strip_prefix('\u{e003}') { out.push(Block::Code { tag: String::new(), text: b.replace('\u{e004}', "\n"), closed: true }); }
        else if row(s) && l.get(i + 1).is_some_and(|n| ruler(n)) {
            let from = i; let align: Vec<u8> = cells(l[i + 1]).iter().map(|c| if !c.ends_with(':') { 0 } else if c.starts_with(':') { 1 } else { 2 }).collect();
            let mut rows = vec![cells(s)]; i += 2;
            while i < l.len() && row(l[i]) { rows.push(cells(l[i])); i += 1; }
            let n = align.len().max(rows[0].len());
            let rows = rows.into_iter().map(|r| (0..n).map(|c| inline(r.get(c).map_or("", |c| c), &mut pics)).collect()).collect();
            out.push(Block::Table { align, rows, source: l[from..i].join("\n") }); i -= 1;
        }
        else if let Some(h) = Some(s.bytes().take_while(|b| *b == b'#').count()).filter(|h| (1..7).contains(h) && s[*h..].starts_with(' ') && !s[*h..].trim().is_empty()) { out.push(Block::Head(h as u8, inline(s[h..].trim().trim_end_matches('#').trim_end(), &mut pics))); }
        else if rule(s) { out.push(Block::Rule); }
        else if marker(s).is_some() {
            let (mut items, mut stack): (Vec<Item>, Vec<usize>) = (vec![], vec![]);
            while i < l.len() {
                if let Some((ind, num, x)) = marker(l[i]) {
                    while stack.last().is_some_and(|s| ind < *s) { stack.pop(); }
                    if stack.last().is_none_or(|s| ind > *s) { stack.push(ind); }
                    // The start of a list counts; what is written after that doesn't.
                    let last = items.iter().rev().take_while(|p: &&Item| p.depth >= stack.len() - 1).find(|p| p.depth == stack.len() - 1).and_then(|p| p.num);
                    items.push(Item { depth: stack.len() - 1, num: num.map(|n| last.map_or(n, |l| l + 1)), text: inline(x, &mut pics) });
                }
                // A list item's next line goes on with it, when it is set in.
                else if l[i].starts_with("  ") && !l[i].trim().is_empty() { let mut more = inline(l[i].trim(), &mut pics); if let Some(it) = items.last_mut() { it.text.push(Span { text: "\n".into(), style: Style::default() }); it.text.append(&mut more); } }
                else if !(l[i].trim().is_empty() && l.get(i + 1).is_some_and(|n| marker(n).is_some())) { break; }
                i += 1;
            }
            i -= 1; out.push(Block::List(items));
        }
        else if s.trim_start().starts_with('>') {
            let mut q = vec![];
            while i < l.len() && l[i].trim_start().starts_with('>') { let x = &l[i].trim_start()[1..]; q.extend(lines_of(inline(x.strip_prefix(' ').unwrap_or(x), &mut pics))); i += 1; }
            i -= 1; out.push(Block::Quote(q));
        }
        else { let x = lines_of(inline(s, &mut pics)); text(out, if s.trim().is_empty() { vec![vec![]] } else { x }); }
        for (src, alt) in pics.drain(..) { out.push(Block::Image { src, alt }); }
        i += 1;
    }
}
/// Text with laid-out HTML in it (a dashboard, a row of cards): that apart, the rest as ever.
fn laid(t: &str, out: &mut Vec<Block>) {
    const TOP: [&str; 9] = ["div", "section", "article", "main", "aside", "figure", "header", "footer", "center"];
    let mut i = 0; let mut from = 0;
    while let Some(n) = t[i..].find('<') {
        let at = i + n; let r = &t[at + 1..]; i = at + 1; let Some(name) = TOP.iter().find(|n| r.len() > n.len() && r.as_bytes()[..n.len()].eq_ignore_ascii_case(n.as_bytes()) && matches!(r.as_bytes()[n.len()], b' ' | b'>' | b'\n' | b'\t' | b'/')) else { continue };
        if !t[from..at].rsplit('\n').next().unwrap().trim().is_empty() { continue; }
        // To the end tag that belongs to it.
        let (mut deep, mut j) = (0, at); let end = loop { let Some(n) = t[j..].find('<') else { break None }; let q = j + n; let r = &t[q + 1..]; j = q + 1; let off = r.starts_with('/'); let r = &r[off as usize..]; if r.len() <= name.len() || !r.is_char_boundary(name.len()) || !r[..name.len()].eq_ignore_ascii_case(name) || r.as_bytes()[name.len()].is_ascii_alphanumeric() { continue; } deep += if off { -1 } else { 1 }; if deep == 0 { break t[q..].find('>').map(|e| q + e + 1); } };
        let Some(end) = end else { continue }; let src = &t[at..end]; let low = src.to_lowercase(); if !["flex", "grid", "background", "border:", "box-shadow", "<table"].iter().any(|w| low.contains(w)) { i = end; continue; }
        if from < at { blocks(&t[from..at], out); } let mut plain = vec![]; blocks(src, &mut plain); out.push(Block::Html(src.into(), plain)); i = end; from = end;
    }
    if from < t.len() { blocks(&t[from..], out); }
}
/// A reply, or a message: into blocks. Empty lines beside a block are the space it has anyway.
pub fn parse(t: &str) -> Vec<Block> { read(t, false) }
/// What an agent wrote: its HTML may have a layout.
pub fn reply(t: &str) -> Vec<Block> { read(t, true) }
fn read(t: &str, live: bool) -> Vec<Block> {
    let blocks = |t: &str, out: &mut Vec<Block>| if live { laid(t, out) } else { blocks(t, out) };
    let mut out = vec![];
    let l: Vec<&str> = t.split('\n').collect(); let (mut i, mut from) = (0, 0);
    let fence = |s: &str| { let x = s.trim_start_matches([' ', '\t']); let c = x.chars().next().filter(|c| matches!(c, '`' | '~'))?; let n = x.chars().take_while(|y| *y == c).count(); (n >= 3 && !x[n..].contains('`')).then(|| (c, n, s.len() - x.len(), x[n..].trim().to_owned())) };
    while i < l.len() {
        let Some((c, n, ind, tag)) = fence(l[i]) else { i += 1; continue };
        if from < i { blocks(&l[from..i].join("\n"), &mut out); }
        let (start, mut closed) = (i + 1, false); i += 1;
        while i < l.len() { let x = l[i].trim(); if x.len() >= n && x.chars().all(|y| y == c) { closed = true; break; } i += 1; }
        let body: Vec<&str> = l[start.min(l.len())..i.min(l.len())].iter().map(|x| { let k = x.len() - x.trim_start_matches([' ', '\t']).len(); &x[k.min(ind)..] }).collect();
        out.push(Block::Code { tag, text: body.join("\n"), closed }); i += 1; from = i;
    }
    if from < l.len() { blocks(&l[from..].join("\n"), &mut out); }
    fn tidy(out: &mut Vec<Block>) {
        for b in out.iter_mut() { if let Block::Text(l) = b { while l.last().is_some_and(|l| l.is_empty()) { l.pop(); } let n = l.iter().take_while(|l| l.is_empty()).count(); l.drain(..n); } if let Block::More { inner, .. } | Block::Html(_, inner) = b { tidy(inner); } }
        out.retain(|b| !matches!(b, Block::Text(l) if l.is_empty()));
    }
    tidy(&mut out); out
}

/// TeX as readable text: letters and signs for the commands, over/under as a/b.
pub fn math(t: &str) -> String {
    const SIGNS: &str = "alpha α beta β gamma γ delta δ epsilon ε varepsilon ε zeta ζ eta η theta θ iota ι kappa κ lambda λ mu μ nu ν xi ξ pi π rho ρ sigma σ tau τ phi φ varphi φ chi χ psi ψ omega ω Gamma Γ Delta Δ Theta Θ Lambda Λ Xi Ξ Pi Π Sigma Σ Phi Φ Psi Ψ Omega Ω times × cdot · div ÷ pm ± mp ∓ le ≤ leq ≤ ge ≥ geq ≥ ne ≠ neq ≠ approx ≈ equiv ≡ sim ∼ propto ∝ infty ∞ sum ∑ prod ∏ int ∫ oint ∮ partial ∂ nabla ∇ in ∈ notin ∉ subset ⊂ subseteq ⊆ cup ∪ cap ∩ emptyset ∅ forall ∀ exists ∃ neg ¬ land ∧ lor ∨ to → rightarrow → leftarrow ← Rightarrow ⇒ Leftrightarrow ⇔ implies ⇒ iff ⇔ mapsto ↦ ldots … dots … cdots ⋯ langle ⟨ rangle ⟩ circ ∘ star ⋆ hbar ℏ ell ℓ degree ° prime ′ quad \u{2003} qquad \u{2003}\u{2003} mid | parallel ∥ perp ⊥ angle ∠ oplus ⊕ otimes ⊗ sqrt √";
    let sup = |c: char| "0⁰1¹2²3³4⁴5⁵6⁶7⁷8⁸9⁹+⁺-⁻=⁼(⁽)⁾nⁿiⁱTᵀ".chars().collect::<Vec<_>>().chunks(2).find(|p| p[0] == c).map(|p| p[1]);
    let sub = |c: char| "0₀1₁2₂3₃4₄5₅6₆7₇8₈9₉+₊-₋=₌(₍)₎aₐeₑiᵢjⱼkₖmₘnₙoₒpₚrᵣsₛtₜuᵤxₓ".chars().collect::<Vec<_>>().chunks(2).find(|p| p[0] == c).map(|p| p[1]);
    // One thing: a group, a command with what it takes, or a letter.
    fn take(r: &str) -> (&str, usize) { if let Some(b) = r.strip_prefix('{') { let mut deep = 1; for (i, c) in b.char_indices() { match c { '{' => deep += 1, '}' => { deep -= 1; if deep == 0 { return (&b[..i], i + 2); } } _ => {} } } return (b, r.len()); } if let Some(b) = r.strip_prefix('\\') { let n = b.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(b.len()).max(b.chars().next().map_or(0, char::len_utf8)); return (&r[..n + 1], n + 1); } let n = r.chars().next().map_or(0, char::len_utf8); (&r[..n], n) }
    let (mut out, mut i) = (String::new(), 0);
    while i < t.len() {
        let r = &t[i..]; let c = r.chars().next().unwrap();
        match c {
            '\\' if r.starts_with("\\\\") => { out.push('\n'); i += 2; }
            '\\' => { let (w, n) = take(r); let name = &w[1..]; i += n; let next = |i: &mut usize| { let r = t[*i..].trim_start(); *i = t.len() - r.len(); let (a, n) = take(r); *i += n; math(a) }; let wrap = |s: String| if s.chars().count() > 1 { format!("({s})") } else { s };
                match name { "frac" | "dfrac" | "tfrac" => { let (a, b) = (next(&mut i), next(&mut i)); out += &format!("{}/{}", wrap(a), wrap(b)); } "sqrt" => { let a = next(&mut i); out += &format!("√{}", wrap(a)); } "text" | "mathrm" | "mathbf" | "mathit" | "mathbb" | "mathcal" | "operatorname" | "boxed" | "textbf" | "vec" | "hat" | "bar" | "overline" => { let a = next(&mut i); out += &a; }
                    "left" | "right" | "big" | "Big" | "bigg" | "displaystyle" | "limits" | "!" => {} "begin" | "end" => { next(&mut i); } "," | ";" | ":" | " " => out.push(' '), n => match SIGNS.split(' ').collect::<Vec<_>>().chunks(2).find(|p| p[0] == n) { Some(p) => out += p[1], None => out += n } } }
            '^' | '_' => { i += 1; let r = t[i..].trim_start(); i = t.len() - r.len(); let (a, n) = take(r); i += n; let a = math(a); let m: Option<String> = a.chars().map(|x| if c == '^' { sup(x) } else { sub(x) }).collect(); match m { Some(m) => out += &m, None => { out.push(c); if a.chars().count() > 1 { out += &format!("({a})"); } else { out += &a; } } } }
            '{' | '}' => i += 1, '&' => { out.push(' '); i += 1; } _ => { out.push(c); i += c.len_utf8(); }
        }
    }
    out.trim().into()
}

/// What a piece of code is, for its colour.
#[derive(Clone, Copy, PartialEq, Debug)] pub enum Tone { Plain, Key, Str, Num, Var, Name, Type, Op, Punct, Note, Here }
pub type Tones = Vec<(String, Tone)>;
pub fn push(out: &mut Tones, t: &str, tone: Tone) { if t.is_empty() { return; } if let Some(l) = out.last_mut().filter(|l| l.1 == tone) { l.0 += t; } else { out.push((t.into(), tone)); } }
/// Code in a reply; what was coloured before is kept, as it is laid out again and again.
pub fn code(t: &str, tag: &str) -> Rc<Tones> {
    thread_local! { static KEPT: RefCell<HashMap<(String, String), Rc<Tones>>> = RefCell::default(); }
    let l = tag.split(|c: char| c.is_whitespace() || c == '{').next().unwrap_or("").to_lowercase(); let key = (l, t.to_owned()); if let Some(o) = KEPT.with_borrow(|k| k.get(&key).cloned()) { return o; }
    let o = Rc::new(match hl::code(t, &key.0) { Some(o) => o, None if key.0.is_empty() && t.len() < 4000 => hl::guessed(t), None => vec![(t.into(), Tone::Plain)] });
    KEPT.with_borrow_mut(|k| { if k.len() > 300 { k.clear(); } k.insert(key, o.clone()); }); o
}

#[cfg(test)] mod tests {
    use super::*;
    fn flat(l: &Line) -> String { l.iter().map(|s| { let t = &s.text; let st = &s.style; if st.code { format!("`{t}`") } else if st.bold && st.italic { format!("<bi>{t}</>") } else if st.bold { format!("<b>{t}</>") } else if st.italic { format!("<i>{t}</>") } else if st.strike { format!("<s>{t}</>") } else if let Some(h) = &st.link { format!("[{t}|{h}]") } else if st.math { format!("${t}$") } else { t.clone() } }).collect() }
    fn one(t: &str) -> String { match &parse(t)[..] { [Block::Text(l)] => l.iter().map(flat).collect::<Vec<_>>().join("⏎"), x => format!("{x:?}") } }
    #[test] fn inline_text() {
        for (a, b) in [("a **b `c`** d", "a <b>b </>`c` d"), ("*x* and _y_ snake_case_name 2*3*4", "<i>x</> and <i>y</> snake_case_name 2*3*4"), ("~~o~~ `**x**`", "<s>o</> `**x**`"), ("see [the docs](https://e.com/a_(b)) or https://x.org/y.", "see [the docs|https://e.com/a_(b)] or [https://x.org/y|https://x.org/y]."),
            ("$5 and $10", "$5 and $10"), ("so $x^2$ is", "so $x^2$ is"), ("a &amp; b<br>c", "a & b⏎c"), ("<b>x</b> <script>y</script> Vec<String>", "<b>x</> <script>y</script> Vec<String>"), ("é*è*", "é*è*"), ("**", "**"), ("[a] (b) [c](", "[a] (b) [c]("), ("one\n\ntwo\n", "one⏎⏎two"), ("**Note:** 日本 *語*", "<b>Note:</> 日本 <i>語</>")] { assert_eq!(one(a), b, "{a}"); }
    }
    #[test] fn block_kinds() {
        let b = parse("# T\n\n- a\n  1. b\n  1. c\n- d\n\n| x | y |\n|:--:|--:|\n| 1 | `a|b` |\n\n> q\n\n---\n```js\nlet a;\n```\nend ![p](a.png)");
        assert!(matches!(&b[0], Block::Head(1, _))); let Block::List(l) = &b[1] else { panic!("{b:?}") }; assert_eq!(l.iter().map(|i| (i.depth, i.num)).collect::<Vec<_>>(), [(0, None), (1, Some(1)), (1, Some(2)), (0, None)]);
        assert!(matches!(&b[2], Block::Table { align, rows, .. } if *align == [1, 2] && rows.len() == 2)); assert!(matches!(&b[3], Block::Quote(_))); assert_eq!(b[4], Block::Rule); assert!(matches!(&b[5], Block::Code { tag, text, closed: true } if tag == "js" && text == "let a;")); assert!(matches!(&b[7], Block::Image { .. }));
        let h = parse("<details><summary>More</summary>\n\ninside **x**\n</details>\n<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table><ul><li>p</li><li>q</li></ul>");
        assert!(matches!(&h[0], Block::More { inner, .. } if inner.len() == 1), "{h:?}"); assert!(matches!(&h[1], Block::Table { rows, .. } if rows.len() == 2 && rows[0].len() == 2), "{h:?}"); assert!(matches!(&h[2], Block::List(l) if l.len() == 2), "{h:?}");
        assert!(matches!(&parse("````\n```\nx\n```\n````")[..], [Block::Code { text, .. }] if text == "```\nx\n```")); assert!(matches!(&parse("```js\nopen")[..], [Block::Code { closed: false, .. }]));
    }
    #[test] fn colours_keep_the_text() {
        let s = "#!/bin/sh\nif [ -f \"$X\" ]; then echo 'é' | cat <<EOF 2>&1\nbody $x\nEOF\nfi # done\n<a href=\"x\">日本</a> /* c */ .a:hover { color: #fff; } @x 'c' \"\"\"doc\"\"\" fn main<'a>() -> i32 { 1_000.5 } key: v\n[s]\nk = 1\n+a\n-b\\";
        for l in ["", "js", "json", "diff", "html", "css", "yaml", "toml", "bash", "py", "rust", "sql", "go", "weird"] { let o: String = code(s, l).iter().cloned().map(|x| x.0).collect(); assert_eq!(o, s, "{l}"); }
        for f in [hl::shell(s), hl::json(s), hl::source(s, "py"), hl::source(s, "rs")] { assert_eq!(f.into_iter().map(|x| x.0).collect::<String>(), s); }
        // Cut anywhere, as while it is being written: never a panic.
        for (i, _) in s.char_indices() { for l in ["js", "html", "css", "yaml", "bash", "rust"] { code(&s[..i], l); } parse(&s[..i]); }
        assert_eq!(math("\\frac{a+b}{2} \\le \\sqrt{x^2} + \\alpha_i"), "(a+b)/2 ≤ √(x²) + αᵢ"); for (i, _) in "\\frac{a}{\\x^{".char_indices() { math(&"\\frac{a}{\\x^{"[..i]); }
        assert_eq!(hl::shell("ls -la && x")[0], ("ls".into(), Tone::Name));
    }
}
