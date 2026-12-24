//! Colours for code, the way highlight.js finds them: its grammars (assets/hl.z, made from version 11.12.0, BSD-3-Clause,
//! (c) 2006-2026 Josh Goebel and other contributors), and the engine that runs them.
use crate::md::{push, Tone, Tones};
use regress::Regex;
use serde_json::Value;
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

/// What a match gives a colour to: all of it, or its groups.
enum Scope { All(String), Parts(HashMap<usize, String>, Vec<usize>) }
#[derive(Default)] struct Mode {
    /// Regular expressions by number: how it begins, how it ends, how it or one around it ends, what must not be there; how words look.
    begin: Option<usize>, end: Option<usize>, stop: Option<usize>, wrong: Option<usize>, word: usize, words: HashMap<String, (String, f64)>,
    scope: Option<String>, at_begin: Option<Scope>, at_end: Option<Scope>, within: Vec<usize>, then: Option<usize>, weight: f64,
    ends_with_parent: bool, ends_parent: bool, no_begin: bool, no_end: bool, back_begin: bool, back_end: bool, skip: bool,
    /// Another language in it; the outer None: no. An empty list: whichever it is.
    inner: Option<Result<String, Vec<String>>>, on_begin: Option<u64>, on_end: Option<u64>, dot: bool,
}
struct Grammar { name: String, texts: Vec<String>, made: Vec<OnceCell<Option<Regex>>>, modes: Vec<Mode>, any_case: bool, flags: String, alias: HashMap<String, String>, over: String }
struct Book { names: HashMap<String, String>, texts: HashMap<String, String>, auto: Vec<String>, made: HashMap<String, Option<Rc<Grammar>>> }

thread_local! { static BOOK: RefCell<Option<Book>> = const { RefCell::new(None) }; }
fn book<R>(f: impl FnOnce(&mut Book) -> R) -> R {
    BOOK.with(|b| f(b.borrow_mut().get_or_insert_with(|| {
        let t = String::from_utf8(miniz_oxide::inflate::decompress_to_vec(include_bytes!("../assets/hl.z")).unwrap_or_default()).unwrap_or_default(); let mut l = t.lines();
        let names = l.next().and_then(|l| serde_json::from_str(l).ok()).unwrap_or_default(); let texts: Vec<(String, String)> = l.filter_map(|l| l.split_once('\t')).map(|(a, b)| (a.into(), b.into())).collect();
        Book { names, auto: texts.iter().filter(|t| !t.1.contains("\"na\":1")).map(|t| t.0.clone()).collect(), texts: texts.into_iter().collect(), made: HashMap::new() }
    })))
}
/// Whether it is the name of a language, or another name of one.
pub fn knows(name: &str) -> bool { book(|b| b.names.contains_key(name)) }
fn grammar(name: &str) -> Option<Rc<Grammar>> {
    book(|b| { let name = b.names.get(name)?.clone(); if let Some(g) = b.made.get(&name) { return g.clone(); } let g = b.texts.get(&name).and_then(|t| serde_json::from_str(t).ok()).map(|v: Value| Rc::new(read(&name, &v))); b.made.insert(name, g.clone()); g })
}
fn read(name: &str, v: &Value) -> Grammar {
    let s = |v: &Value| v.as_str().map(str::to_owned); let id = |v: &Value| v.as_u64().map(|n| n as usize); let table = |v: &Value| -> HashMap<String, String> { v.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), s(v)?))).collect() };
    let scope = |v: &Value| if let Some(w) = v["w"].as_str() { Some(Scope::All(w.into())) } else { v["m"].is_object().then(|| Scope::Parts(table(&v["m"]).into_iter().filter_map(|(k, v)| Some((k.parse().ok()?, v))).collect(), v["x"].as_array().into_iter().flatten().filter_map(id).collect())) };
    let modes = v["m"].as_array().into_iter().flatten().map(|m| { let on = |k: &str| m[k] == 1; Mode {
        begin: id(&m["b"]), end: id(&m["e"]), stop: id(&m["t"]), wrong: id(&m["i"]), word: id(&m["p"]).unwrap_or(0), words: m["k"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), (s(&v[0])?, v[1].as_f64()?)))).collect(),
        scope: s(&m["s"]), at_begin: scope(&m["bs"]), at_end: scope(&m["es"]), within: m["c"].as_array().into_iter().flatten().filter_map(id).collect(), then: id(&m["st"]), weight: m["r"].as_f64().unwrap_or(1.0),
        ends_with_parent: on("ewp"), ends_parent: on("ep"), no_begin: on("xb"), no_end: on("xe"), back_begin: on("rb"), back_end: on("re"), skip: on("sk"),
        inner: match &m["sl"] { Value::String(l) => Some(Ok(l.clone())), Value::Array(l) => Some(Err(l.iter().filter_map(s).collect())), _ => None }, on_begin: m["ob"].as_u64(), on_end: m["oe"].as_u64(), dot: m["bb"].is_u64() } }).collect();
    let texts: Vec<String> = v["re"].as_array().into_iter().flatten().filter_map(s).collect(); let any_case = v["ci"] == 1;
    Grammar { name: name.into(), made: texts.iter().map(|_| OnceCell::new()).collect(), texts, modes, any_case, flags: format!("m{}{}", if any_case { "i" } else { "" }, if v["u"] == 1 { "u" } else { "" }), alias: table(&v["ca"]), over: s(&v["sup"]).unwrap_or_default() }
}
impl Grammar { fn re(&self, i: usize) -> Option<&Regex> { self.made[i].get_or_init(|| Regex::with_flags(&self.texts[i], &*self.flags).ok()).as_ref() } }

fn colour(scope: &str) -> Option<Tone> {
    let (first, rest) = scope.split_once('.').unwrap_or((scope, "")); Some(match first {
        "keyword" | "selector-tag" | "doctag" => Tone::Key, "string" | "regexp" | "addition" | "template-tag" => Tone::Str, "char" if rest == "escape" => Tone::Str, "number" | "symbol" | "bullet" | "attr" | "attribute" => Tone::Num,
        "literal" | "variable" | "template-variable" | "property" | "subst" | "selector-attr" | "selector-pseudo" => Tone::Var, "title" if rest.split('.').next() == Some("class") => Tone::Type, "title" | "name" | "section" | "selector-id" | "selector-class" | "link" => Tone::Name,
        "built_in" | "type" | "tag" => Tone::Type, "deletion" | "operator" => Tone::Op, "meta" | "params" | "punctuation" => Tone::Punct, "comment" => Tone::Note, _ => return None })
}
type Groups = Vec<Option<Range<usize>>>;
#[derive(Clone, Copy, PartialEq)] enum What { Begin(usize), End, Wrong }
struct Found { what: What, place: usize, groups: Groups }
/// One run over a text.
struct Run<'a> {
    g: &'a Grammar, t: &'a str, strict: bool,
    /// The modes we are in, the language itself first. How often each was tried at the same place.
    stack: Vec<usize>, tries: HashMap<usize, usize>, again: bool,
    /// Where each expression was found last: from where it was looked for, and what was there.
    seen: HashMap<usize, (usize, Option<Groups>)>, first: HashMap<usize, String>,
    held: String, out: Tones, ink: Vec<Tone>, base: Tone, weight: f64, hits: HashMap<String, u32>, inner: HashMap<String, Vec<usize>>, mark: Mark,
}
/// A place to go on from when the text has grown: nothing was open there. How far, what was held back, and how much was coloured.
#[derive(Clone, Default)] struct Mark { at: usize, held: String, parts: usize, last: usize }
/// What is after a mark that a rule may have looked at.
const AHEAD: usize = 600;
struct Done { out: Tones, weight: f64, stack: Vec<usize>, name: String, over: String, mark: Mark }

impl<'a> Run<'a> {
    fn mode(&self) -> &'a Mode { &self.g.modes[*self.stack.last().unwrap()] }
    fn tone(&self) -> Tone { self.ink.last().copied().unwrap_or(self.base) }
    fn text(&mut self, t: &str) { if t.is_empty() { return; } let o = self.tone(); match self.out.last_mut() { Some(l) if l.1 == o => l.0 += t, _ => self.out.push((t.into(), o)) } }
    fn named(&self, s: &'a str) -> &'a str { self.g.alias.get(s).map_or(s, |s| s) }
    fn open(&mut self, s: &'a str) { let o = colour(self.named(s)).unwrap_or(self.tone()); self.ink.push(o); }
    fn said(&mut self, t: &str, s: &'a str) { if !t.is_empty() { self.open(s); self.text(t); self.ink.pop(); } }
    fn find(&mut self, re: usize, from: usize) -> Option<&Groups> {
        let old = self.seen.get(&re).is_some_and(|(f, m)| *f <= from && m.as_ref().is_none_or(|m| m[0].as_ref().unwrap().start >= from));
        if !old { let m = self.g.re(re).and_then(|r| r.find_from(self.t, from).next()).map(|m| (0..=m.captures.len()).map(|i| m.group(i)).collect()); self.seen.insert(re, (from, m)); }
        self.seen[&re].1.as_ref()
    }
    /// The first of what may come here, from the `skip`th rule on.
    fn look(&mut self, from: usize, skip: usize) -> Option<Found> {
        let m = self.mode(); let mut best: Option<(usize, usize, What, usize)> = None;
        let rules = m.within.iter().filter_map(|c| Some((self.g.modes[*c].begin?, What::Begin(*c)))).chain(m.stop.map(|r| (r, What::End))).chain(m.wrong.map(|r| (r, What::Wrong)));
        for (n, (re, what)) in rules.enumerate().skip(skip) { if let Some(at) = self.find(re, from).map(|m| m[0].as_ref().unwrap().start) { if best.as_ref().is_none_or(|b| at < b.0) { best = Some((at, n - skip, what, re)); if at == from { break; } } } }
        best.map(|(_, place, what, re)| Found { what, place, groups: self.seen[&re].1.clone().unwrap() })
    }
    fn next(&mut self, from: usize) -> Option<Found> {
        let id = *self.stack.last().unwrap(); let tried = self.tries.get(&id).copied().unwrap_or(0); let mut f = self.look(from, tried);
        if tried != 0 && f.as_ref().is_none_or(|f| f.groups[0].as_ref().unwrap().start != from) { f = match self.t[from..].chars().next() { Some(c) => self.look(from + c.len_utf8(), 0), None => None }; }
        if let Some(f) = &f { let n = tried + f.place + 1; self.tries.insert(id, if n == self.mode().within.len() { 0 } else { n }); } f
    }
    /// What was held back is coloured: by another language, or word by word.
    fn flush(&mut self) {
        let t = std::mem::take(&mut self.held); let m = self.mode();
        match &m.inner {
            None => self.by_word(&t), _ if t.is_empty() => {}
            Some(Ok(l)) => { let Some(g) = grammar(l) else { return self.text(&t) }; let r = run(&g, &t, false, self.inner.get(l), self.tone(), None); let Some(r) = r else { return self.text(&t) }; self.inner.insert(l.clone(), r.stack); if m.weight > 0.0 { self.weight += r.weight; } for (t, o) in r.out { self.ink.push(o); self.text(&t); self.ink.pop(); } }
            Some(Err(l)) => { let r = best(&t, l, self.tone()); if m.weight > 0.0 { self.weight += r.weight; } for (t, o) in r.out { self.ink.push(o); self.text(&t); self.ink.pop(); } }
        }
    }
    fn by_word(&mut self, t: &str) {
        let m = self.mode(); let g = self.g; if m.words.is_empty() { return self.text(t); } let Some(re) = g.re(m.word) else { return self.text(t) }; let mut done = 0;
        for w in re.find_iter(t).map(|m| m.range()) {
            let word = &t[w.clone()]; let low; let key = if g.any_case { low = word.to_lowercase(); &*low } else { word };
            if let Some((s, n)) = m.words.get(key) { let h = self.hits.entry(key.into()).or_default(); *h += 1; if *h <= 7 { self.weight += n; } if !s.starts_with('_') { self.text(&t[done..w.start]); self.said(word, s); done = w.end; } }
        }
        self.text(&t[done..]);
    }
    fn parts(&mut self, names: &'a HashMap<usize, String>, emit: &[usize], m: &Groups) {
        for i in 1..m.len() { if !emit.contains(&i) { continue; } let t = m[i].clone().map_or("", |r| &self.t[r]); match names.get(&i) { Some(s) => self.said(t, s), None => { self.held = t.into(); let t = std::mem::take(&mut self.held); self.by_word(&t); } } }
    }
    fn enter(&mut self, id: usize, m: &Groups) {
        let new = &self.g.modes[id]; if let Some(s) = &new.scope { self.open(s); }
        match &new.at_begin { Some(Scope::All(s)) => { let t = std::mem::take(&mut self.held); self.said(&t, s); } Some(Scope::Parts(n, e)) => { self.parts(n, e, m); self.held.clear(); } None => {} }
        self.stack.push(id);
    }
    /// Which of the modes we are in ends here, if one does: its place among them.
    fn ends(&mut self, m: &Groups) -> Option<usize> {
        let from = m[0].as_ref().unwrap().start; let mut upto = (m[0].as_ref().unwrap().end + 2048).min(self.t.len()); while !self.t.is_char_boundary(upto) { upto += 1; } let rest = &self.t[from..upto];
        let mut i = self.stack.len() - 1; loop {
            let e = &self.g.modes[self.stack[i]]; let mut here = i > 0 && e.end.and_then(|r| self.g.re(r)).and_then(|r| r.find(rest)).is_some_and(|m| m.start() == 0);
            if here && e.on_end == Some(2) { here = m.get(1).and_then(|g| g.clone()).map(|g| &self.t[g]) == self.first.get(&self.stack[i]).map(|s| &**s); }
            if here { while i > 0 && self.g.modes[self.stack[i]].ends_parent { i -= 1; } return Some(i); }
            if e.ends_with_parent && i > 0 { i -= 1; } else { return None; }
        }
    }
    /// Whether what looks like the start of something isn't one after all.
    fn not_it(&mut self, id: usize, m: &Groups) -> bool {
        let r = m[0].clone().unwrap(); let t = self.t; let x = &self.g.modes[id]; if x.dot && t[..r.start].ends_with('.') { return true; }
        match x.on_begin {
            Some(0) => r.start != 0, Some(1) => { if let Some(g) = m.get(1).cloned().flatten() { self.first.insert(id, t[g].into()); } else { self.first.remove(&id); } false }
            Some(5) => { if let Some(g) = [1, 2].iter().find_map(|i| m.get(*i).cloned().flatten().filter(|g| !g.is_empty())) { self.first.insert(id, t[g].into()); } false }
            // "<" and a name in JavaScript: a tag, or a type?
            Some(4) => { let rest = &t[r.end..]; if rest.starts_with(['<', ',']) { return true; } if rest.starts_with('>') && !rest.contains(&format!("</{}", &t[r.start + 1..r.end])) { return true; } let s = rest.trim_start(); s.starts_with('=') || s.len() < rest.len() && s.strip_prefix("extends").is_some_and(|s| s.starts_with(char::is_whitespace)) }
            _ => false,
        }
    }
    /// None: it isn't this language.
    fn go(&mut self) -> Option<()> {
        let mut at = self.mark.at; let mut last: Option<(bool, usize)> = None; let mut turns = 0usize;
        loop {
            turns += 1; if self.again { self.again = false; } else { let id = *self.stack.last().unwrap(); self.tries.remove(&id); if self.stack.len() == 1 && at > self.mark.at && at + AHEAD < self.t.len() { self.mark = Mark { at, held: self.held.clone(), parts: self.out.len(), last: self.out.last().map_or(0, |l| l.0.len()) }; } }
            let Some(f) = self.next(at) else { break }; let r = f.groups[0].clone().unwrap(); let t = self.t; self.held += &t[at..r.start]; let m = &t[r.clone()];
            if last == Some((true, r.start)) && f.what == What::End && m.is_empty() { let n = t[r.start..].chars().next().map_or(0, char::len_utf8); self.held += &t[r.start..r.start + n]; at = r.start + n; if n == 0 { break; } continue; }
            last = Some((matches!(f.what, What::Begin(_)), r.start));
            match f.what {
                What::Begin(id) => {
                    if self.not_it(id, &f.groups) {
                        let me = *self.stack.last().unwrap(); if self.tries.get(&me).copied().unwrap_or(0) == 0 { let n = t[r.start..].chars().next().map_or(0, char::len_utf8); self.held += &t[r.start..r.start + n]; at = r.start + n; if n == 0 { break; } } else { self.again = true; at = r.start; } continue;
                    }
                    let x = &self.g.modes[id]; if x.skip { self.held += m; } else { if x.no_begin { self.held += m; } self.flush(); if !x.back_begin && !x.no_begin { self.held = m.into(); } }
                    self.enter(id, &f.groups); at = if x.back_begin { r.start } else { r.end }; continue;
                }
                What::Wrong if self.strict => return None,
                What::End => if let Some(i) = self.ends(&f.groups) {
                    let was = self.mode(); match &was.at_end { Some(Scope::All(s)) => { self.flush(); self.said(m, s); } Some(Scope::Parts(n, e)) => { self.flush(); self.parts(n, e, &f.groups); self.held.clear(); }
                        None if was.skip => self.held += m, None => { if !(was.back_end || was.no_end) { self.held += m; } self.flush(); if was.no_end { self.held = m.into(); } } }
                    let then = self.g.modes[self.stack[i]].then;
                    while self.stack.len() > i { let x = self.mode(); if x.scope.is_some() { self.ink.pop(); } if !x.skip && x.inner.is_none() { self.weight += x.weight; } self.stack.pop(); }
                    if let Some(s) = then { self.enter(s, &f.groups); } at = if was.back_end { r.start } else { r.end }; continue;
                },
                What::Wrong if m.is_empty() => { let n = t[r.start..].chars().next().map_or(0, char::len_utf8); if n == 0 { break; } self.held += &t[r.start..r.start + n]; at = r.start + n; continue; }
                _ => {}
            }
            if turns > 100_000 && turns > 3 * r.start { return None; }
            if m.is_empty() { let n = t[r.start..].chars().next().map_or(0, char::len_utf8); if n == 0 { break; } self.held += &t[r.start..r.start + n]; at = r.start + n; } else { self.held += m; at = r.end; }
        }
        self.held += &self.t[at..]; self.flush(); Some(())
    }
}
fn run(g: &Grammar, t: &str, strict: bool, from: Option<&Vec<usize>>, base: Tone, grown: Option<(Tones, Mark)>) -> Option<Done> {
    let mut r = Run { g, t, strict, stack: from.cloned().unwrap_or(vec![0]), tries: HashMap::new(), again: false, seen: HashMap::new(), first: HashMap::new(), held: String::new(), out: vec![], ink: vec![], base, weight: 0.0, hits: HashMap::new(), inner: HashMap::new(), mark: Mark::default() };
    for i in r.stack.clone().into_iter().skip(1) { if let Some(s) = &g.modes[i].scope { r.open(s); } }
    if let Some((out, m)) = grown { r.out = out; r.held = m.held.clone(); r.mark = m; }
    r.go()?; Some(Done { out: r.out, weight: r.weight, stack: r.stack, name: g.name.clone(), over: g.over.clone(), mark: r.mark })
}
/// The language that fits best, of these (or of all).
fn best(t: &str, of: &[String], base: Tone) -> Done {
    let l = if of.is_empty() { book(|b| b.auto.clone()) } else { of.to_vec() }; let plain = Done { out: vec![(t.into(), base)], weight: 0.0, stack: vec![], name: String::new(), over: String::new(), mark: Mark::default() };
    let mut l: Vec<Done> = std::iter::once(plain).chain(l.iter().filter_map(|n| run(&*grammar(n)?, t, true, None, base, None))).collect();
    l.sort_by(|a, b| b.weight.total_cmp(&a.weight).then_with(|| if a.name.is_empty() || b.name.is_empty() { std::cmp::Ordering::Equal } else if a.over == b.name { std::cmp::Ordering::Greater } else if b.over == a.name { std::cmp::Ordering::Less } else { std::cmp::Ordering::Equal })); l.swap_remove(0)
}
/// Code in a language with this name; None: there is none. A text that grows, as an agent writes it, goes on from where it was.
pub fn code(t: &str, name: &str) -> Option<Tones> {
    thread_local! { static LAST: RefCell<Option<(String, String, Tones, Mark)>> = const { RefCell::new(None) }; }
    let g = grammar(name)?; let grown = LAST.take().filter(|l| l.0 == g.name && l.3.at > 0 && t.as_bytes().starts_with(&l.1.as_bytes()[..l.3.at + AHEAD])).map(|(_, _, mut o, m)| { o.truncate(m.parts); if let Some(l) = o.last_mut() { l.0.truncate(m.last); } (o, m) });
    let Some(d) = run(&g, t, false, None, Tone::Plain, grown) else { return Some(vec![(t.into(), Tone::Plain)]) }; if d.mark.at > 0 { LAST.set(Some((d.name, t.into(), d.out.clone(), d.mark))); } Some(d.out)
}
/// Code that doesn't say what it is. One that is still being written isn't looked at anew for every letter.
pub fn guessed(t: &str) -> Tones {
    thread_local! { static LAST: RefCell<(String, String)> = RefCell::default(); }
    let known = LAST.with_borrow(|l| (l.0.len() > 200 && t.len() > l.0.len() && t.len() < l.0.len() * 11 / 10 && t.starts_with(&l.0)).then(|| l.1.clone())); if let Some(l) = known { return code(t, &l).unwrap_or_else(|| vec![(t.into(), Tone::Plain)]); }
    let d = best(t, &["javascript", "typescript", "json", "bash", "python", "css", "xml", "diff", "yaml", "sql"].map(String::from), Tone::Plain); let sure = d.weight >= 3.0; LAST.set((t.into(), if sure { d.name } else { String::new() })); if sure { d.out } else { vec![(t.into(), Tone::Plain)] }
}
/// What a language's own expressions find, one by one; the rest is plain. `f` colours a match and may say where to go on.
fn each(t: &str, re: &Regex, mut f: impl FnMut(&mut Tones, &str, &Groups) -> Option<usize>) -> Tones {
    let (mut out, mut at) = (vec![], 0);
    while let Some(m) = re.find_from(t, at).next() { let g: Groups = (0..=m.captures.len()).map(|i| m.group(i)).collect(); let r = m.range(); if r.is_empty() { break; } let gap = &t[at..r.start]; push(&mut out, gap, Tone::Plain); at = f(&mut out, gap, &g).unwrap_or(r.end); }
    push(&mut out, &t[at..], Tone::Plain); out
}
/// A command that ran, as the original colours it.
pub fn shell(t: &str) -> Tones {
    thread_local! { static RE: Regex = Regex::with_flags(r#"('[^']*'?|"(?:\\.|[^"\\])*"?)|(<<-?\s*(['"]?)([A-Za-z_]\w*)\3)|((?:^|(?<=\s))#[^\n]*)|(\$\{[^}]*\}|\$[A-Za-z_]\w*|\$[0-9@#?$!*-])|(&&|\|\||;;|\$\(|\d*>>?&\d+|\d*>>?|<&?\d*|[|;&()])|((?<=^|\s)--?[A-Za-z0-9][\w-]*=?)|([^\s'"|;&<>()$]+)"#, "m").unwrap(); }
    let mut cmd = true; RE.with(|re| each(t, re, |out, gap, m| {
        if gap.contains('\n') { cmd = true; } let r = m[0].clone().unwrap(); let x = &t[r.clone()];
        if m[1].is_some() { push(out, x, Tone::Str); }
        else if m[2].is_some() {
            // What a heredoc holds is data, not shell.
            push(out, x, Tone::Op); cmd = false; let name = &t[m[4].clone().unwrap()]; let end = t[r.end..].find('\n').map(|n| r.end + n).map(|nl| (nl, t[nl..].find(&format!("\n{name}")).map(|n| nl + n + 1)));
            let Some((nl, end)) = end else { return Some(t.len()).filter(|_| { push(out, &t[r.end..], Tone::Plain); true }) };
            push(out, &t[r.end..nl + 1], Tone::Plain); let stop = end.unwrap_or(t.len()).max(nl + 1); push(out, &t[nl + 1..stop], Tone::Here); if end.is_some() { push(out, name, Tone::Op); return Some(stop + name.len()); } return Some(t.len());
        }
        else if m[5].is_some() { push(out, x, Tone::Note); } else if m[6].is_some() { push(out, x, Tone::Var); }
        else if m[7].is_some() { push(out, x, Tone::Op); if matches!(x, "&&" | "||" | ";" | ";;" | "|" | "&" | "$(" | "(") { cmd = true; } }
        else if m[8].is_some() { push(out, x, Tone::Num); }
        else { let set = x.find('=').is_some_and(|e| e > 0 && x[..e].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')); push(out, x, if cmd && !set { Tone::Name } else { Tone::Plain }); if !set { cmd = false; } }
        None
    }))
}
pub fn json(t: &str) -> Tones {
    thread_local! { static RE: Regex = Regex::new(r#"("(?:\\.|[^"\\\n])*")(\s*:)?|\b(true|false|null)\b|(-?\b\d+(?:\.\d+)?(?:[eE][+-]?\d+)?\b)"#).unwrap(); }
    RE.with(|re| each(t, re, |out, _, m| { let at = |i: usize| m[i].clone().map(|r| &t[r]); if let Some(s) = at(1) { push(out, s, if m[2].is_some() { Tone::Key } else { Tone::Str }); push(out, at(2).unwrap_or(""), Tone::Plain); } else if let Some(s) = at(3) { push(out, s, Tone::Var); } else { push(out, at(4).unwrap_or(""), Tone::Num); } None }))
}
const WORDS: &str = " async await break case catch class const continue def delete do elif else enum except export extends finally fn for from function if impl import in interface let match new of pub raise return self static struct super switch this throw try type typeof use var void while with yield select where insert update into as ";
/// A line of a file in a small diff.
pub fn source(t: &str, ext: &str) -> Tones {
    if matches!(ext, "sh" | "bash" | "zsh") { return shell(t); } if matches!(ext, "json" | "jsonc") { return json(t); } let hash = matches!(ext, "py" | "rb" | "yml" | "yaml" | "toml" | "ini");
    thread_local! { static RE: Regex = Regex::with_flags(r#"\/\/[^\n]*|\/\*.*?(?:\*\/|$)|<!--.*?(?:-->|$)|#[^\n]*|"(?:\\.|[^"\\])*"?|'(?:\\.|[^'\\])*'?|`(?:\\.|[^`\\])*`?|\b(?:0x[\da-f]+|\d+(?:\.\d+)?(?:e[+-]?\d+)?)\b|[A-Za-z_$][\w$-]*|[{}()[\];:=<>!+*%&|?~^/-]"#, "i").unwrap(); }
    RE.with(|re| each(t, re, |out, _, m| {
        let r = m[0].clone().unwrap(); let (x, after) = (&t[r.clone()], t[r.end..].trim_start()); let low = x.to_lowercase(); let c = x.as_bytes()[0];
        push(out, x, if x.starts_with("//") || x.starts_with("/*") || x.starts_with("<!--") || hash && c == b'#' { Tone::Note } else if matches!(c, b'"' | b'\'' | b'`') { Tone::Str } else if c.is_ascii_digit() { Tone::Num }
            else if matches!(&*low, "true" | "false" | "null" | "none" | "undefined") { Tone::Var } else if WORDS.contains(&format!(" {low} ")) { Tone::Key } else if after.starts_with('(') { Tone::Name } else if after.starts_with(':') { Tone::Var }
            else if x.len() == 1 && "{}()[];:=<>!+*%&|?~^/-".contains(x) { Tone::Op } else { Tone::Plain }); None
    }))
}
#[cfg(test)] mod tests {
    use super::*;
    /// Compare with what highlight.js itself made of the same files: HL=a folder with NAME.LANGUAGE and NAME.LANGUAGE.want.
    #[test] #[ignore] fn like_the_original() {
        let d = std::env::var("HL").unwrap(); let mut l: Vec<_> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e != "want")).collect(); l.sort();
        for p in l {
            let t = std::fs::read_to_string(&p).unwrap(); let want = std::fs::read_to_string(format!("{}.want", p.display())).unwrap(); let lang = p.extension().unwrap().to_str().unwrap(); let at = std::time::Instant::now();
            let got = match lang { "auto" => guessed(&t), "hsh" => shell(&t), "hjson" => json(&t), l if l.starts_with("s_") => { let mut o = vec![]; for (i, l) in t.split('\n').enumerate() { if i > 0 { o.push(("\n".into(), Tone::Plain)); } o.extend(source(l, &lang[2..])); } o } l => code(&t, l).unwrap() }; let ms = at.elapsed().as_secs_f64() * 1000.0; assert_eq!(got.iter().map(|t| &*t.0).collect::<String>(), t, "{p:?}");
            let got: String = got.iter().flat_map(|(t, o)| t.chars().map(move |c| if c.is_whitespace() { c } else { letter(*o) })).collect(); let bad = got.chars().zip(want.chars()).filter(|(a, b)| a != b).count();
            println!("{:<34} {:>7} letters {bad:>5} differ {ms:>7.1} ms", p.file_name().unwrap().to_string_lossy(), t.len());
            if bad > 0 { for (n, ((a, b), c)) in got.lines().zip(want.lines()).zip(t.lines()).enumerate().filter(|(_, ((a, b), _))| a != b).take(3) { println!("  {}: {c}\n     got  {a}\n     want {b}", n + 1); } }
        }
    }
    /// A text that grows has the same colours as when it is there at once.
    #[test] fn grows() {
        for (l, one) in [("rs", "/// What it is.\nfn a<'x>(b: &'x str) -> u32 { let c = \"t{}\"; /* no\n more */ b.len() as u32 + 0x1f }\n#[derive(Debug)] struct B;\n"), ("js", "const a = async (b) => { return `x ${b + 1} y`; }; // c\nclass D extends E { f() { return <b k=\"1\">t</b>; } }\n"), ("py", "@a\ndef f(x: int) -> str:\n    \"\"\"doc\n    more\"\"\"\n    return f'{x}'\n"), ("html", "<p class=\"a\">t</p><script>let a = 1;</script>\n<!-- c\n -->"), ("css", ".a:hover { color: #fff; margin: 1px }\n@media (x: 1px) { b { c: d } }\n")] {
            let t = one.repeat(24); let mut n = 100; while n < t.len() { let part = &t[..n]; let got = code(part, l).unwrap(); let whole = run(&grammar(l).unwrap(), part, false, None, Tone::Plain, None).unwrap().out; assert!(got == whole, "{l} {n}"); n += 37; }
        }
    }
    fn letter(o: Tone) -> char { match o { Tone::Plain => '.', Tone::Here => 'h', Tone::Key => 'k', Tone::Str => 's', Tone::Num => 'n', Tone::Type => 't', Tone::Var => 'v', Tone::Name => 'a', Tone::Op => 'o', Tone::Punct => 'p', Tone::Note => 'c' } }
    #[test] fn colours() {
        let is = |t: &str, l: &str| code(t, l).unwrap().iter().map(|(t, o)| format!("{}:{t}", letter(*o))).collect::<Vec<_>>().join("|");
        assert_eq!(is("let x = 5; // no", "js"), "k:let|.: x = |n:5|.:; |c:// no"); assert_eq!(is("use std::sync::Arc;", "rs"), "k:use|.: std::sync::Arc;"); assert!(code("x", "nothing").is_none()); assert_eq!(guessed("hello there").len(), 1);
    }
}
