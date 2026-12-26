//! What the composer suggests while typing: files (@), skills ($), commands (/); and the drafts put aside (Ctrl+S).
use crate::app::{App, Hit};
use crate::chat::{api, sdk, On};
use crate::flow;
use crate::font::{MEDIUM, REGULAR};
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::theme::{mix, Rgb, Theme};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

const STASH: &str = "tv-prompt-stash";
#[derive(Clone, PartialEq, Debug)] pub struct Ask { kind: char, start: usize, end: usize, query: String }
/// `ink`: 0 for the quiet colour. `v`: what it stands for.
#[derive(Clone, Default)] struct Row { icon: &'static str, ink: Rgb, name: String, more: String, end: String, v: Value }
/// The open list. `kind` 's': the stash.
pub struct Hints { ask: Ask, rows: Vec<Row>, at: usize, top: i32, word: &'static str, room: Rect, seen: bool }
impl Hints {
    fn wait(ask: Ask) -> Hints { Hints { ask, rows: vec![], at: 0, top: 0, word: "", room: Rect::default(), seen: false } }
    fn of(ask: Ask, rows: Vec<Row>, word: &'static str, was: Option<Hints>) -> Option<Hints> {
        if rows.is_empty() && word.is_empty() { return None; } let at = was.filter(|h| h.ask == ask).map_or(0, |h| h.at).min(rows.len().saturating_sub(1));
        Some(Hints { at, word: if rows.is_empty() || word.starts_with("Loading s") { word } else { "" }, rows, ..Hints::wait(ask) })
    }
    /// How high it is over a box at `y`, in what begins at `top` and is `tall`.
    pub fn high(&self, k: f32, y: i32, top: i32, tall: i32) -> i32 { let z = |v: f32| (v * k).round() as i32; (z(32.0) + self.tall(k) + z(7.0)).min(z(300.0)).min(tall / 2).min(y - top - z(8.0)).max(z(60.0)) }
    fn tall(&self, k: f32) -> i32 { let z = |v: f32| (v * k).round() as i32; self.rows.len() as i32 * z(32.0) + if self.word.is_empty() { 0 } else { z(28.0) } }
    /// Up or down in it, or by so many pixels.
    pub fn step(&mut self, down: bool) { let n = self.rows.len(); if n > 0 { self.at = (self.at + if down { 1 } else { n - 1 }) % n; self.top = -1; } }
    pub fn roll(&mut self, by: i32) { self.top = (self.top - by).max(0); }
    pub fn quiet(&self) -> bool { self.word.is_empty() }
    pub fn has(&self) -> bool { !self.rows.is_empty() }
    pub fn spot(&self) -> (char, usize) { (self.ask.kind, self.ask.start) }
    /// Which row is there.
    pub fn row_at(&self, x: i32, y: i32, k: f32) -> Option<usize> { let i = ((y - self.room.y + self.top) / ((32.0 * k).round() as i32).max(1)) as usize; (self.room.has(x, y) && i < self.rows.len()).then_some(i) }
}
/// A list that was asked for: None while it never came, and when to ask again.
#[derive(Default)] pub struct Known { v: Option<Value>, came: bool, busy: bool, again: Option<Instant> }

fn name(c: char) -> bool { c.is_alphanumeric() && c.is_ascii() || "_:.-".contains(c) }
/// What is being typed at `at`, if it is one of these.
fn asked(t: &str, at: usize) -> Option<Ask> {
    let (b, after) = (t.get(..at)?, &t[at..]); let tail = || at + after.find(|c| !name(c)).unwrap_or(after.len());
    if let Some(q) = b.strip_prefix('/').filter(|q| q.chars().all(name)) { let end = tail(); if !t[end..].starts_with('/') { return Some(Ask { kind: '/', start: 0, end, query: q.into() }); } } // a second slash belongs to a path
    let from = b.rfind(|c| !name(c))?; let (sign, q) = (b[from..].chars().next()?, &b[from..]);
    if sign == '$' && b[..from].chars().next_back().is_none_or(|c| c.is_whitespace() || "([{".contains(c)) { return Some(Ask { kind: '$', start: from, end: tail(), query: q[1..].into() }); }
    if let Some(from) = b.rfind('#').filter(|i| b[..*i].chars().next_back().is_none_or(char::is_whitespace)) { let q = &b[from + 1..]; if !q.contains(|c: char| c.is_whitespace() || c == '#') { return Some(Ask { kind: '#', start: from, end: at, query: q.into() }); } }
    let from = b.rfind('@')?; let q = &b[from + 1..]; (!q.contains(char::is_whitespace) && b[..from].chars().next_back().is_none_or(char::is_whitespace)).then(|| Ask { kind: '@', start: from, end: at, query: q.into() })
}
/// Best first: the name starts with it, has it, the path has it, its letters come in this order.
fn rank<'v>(l: &[(&'v str, bool)], q: &str) -> Vec<(&'v str, bool)> {
    let q = q.to_lowercase();
    if q.is_empty() { let mut l: Vec<_> = l.iter().filter(|e| !e.0.contains('/')).copied().collect(); l.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))); l.truncate(50); return l; }
    let mut l: Vec<(u8, (&str, bool))> = l.iter().filter_map(|e| { let p = e.0.to_lowercase(); let n = p.rsplit('/').next().unwrap(); let mut left = q.chars().peekable(); for c in p.chars() { if left.peek() == Some(&c) { left.next(); } }
        Some((if n.starts_with(&q) { 0 } else if n.contains(&q) { 1 } else if p.contains(&q) { 2 } else if left.peek().is_none() { 3 } else { return None }, *e)) }).collect();
    l.sort_by_key(|x| (x.0, x.1.0.len())); l.truncate(50); l.into_iter().map(|x| x.1).collect()
}
fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
fn stash() -> Vec<Value> { tv_core::store::json(STASH).and_then(|v| v.as_array().cloned()).unwrap_or_default() }

impl App {
    /// A list by its key; asks for it when it is old.
    fn known(&mut self, key: String, age: u64, f: impl FnOnce() -> Option<Value> + Send + 'static) -> (Option<Value>, bool, bool) {
        let k = self.lists.entry(key.clone()).or_default(); if !k.busy && k.again.is_none_or(|t| Instant::now() >= t) { k.busy = true; std::thread::spawn(move || { let v = f(); crate::tell(crate::Ev::Chat(String::new(), "list", json!({ "key": key, "v": v, "age": if v.is_some() { age } else { 5 } }))); }); }
        (k.v.clone(), k.came, k.busy)
    }
    pub fn known_came(&mut self, v: Value) {
        let k = self.lists.entry(st(&v, "key").into()).or_default(); k.busy = false; k.came = true; k.again = Some(Instant::now() + Duration::from_secs(v["age"].as_u64().unwrap_or(5))); if !v["v"].is_null() { k.v = Some(v["v"].clone()); }
        let open: Vec<String> = self.chats.iter().filter(|c| c.1.hints.as_ref().is_some_and(|h| h.ask.kind != 's')).map(|c| c.0.clone()).collect(); for id in open { self.hint(&id); } let open: Vec<String> = self.asks.iter().filter(|b| b.1.open).map(|b| b.0.clone()).collect(); for k in open { self.ask_hint(&k); }
    }
    pub fn hint_agent(&self, id: &str) -> String { self.chats.get(id).and_then(|c| c.live.as_ref()).filter(|l| l.busy).map(|l| l.harness.clone()).unwrap_or_else(|| self.pick_of(id).harness) }
    /// Look at the text again: what to suggest now.
    pub fn hint(&mut self, id: &str) {
        let Some(c) = self.chats.get_mut(id) else { return }; let ask = if c.edit.sel().is_empty() { asked(&c.edit.text, c.edit.cur) } else { None };
        let Some(ask) = ask else { if c.hints.take().is_some() { c.news = true; } c.shut = None; return }; if c.shut.as_ref() == Some(&(ask.kind, ask.start)) { return; } c.shut = None;
        let all = c.edit.text.eq_ignore_ascii_case("/skills"); let (cwd, who) = (self.chat_cwd(id), self.hint_agent(id));
        let Some((rows, word)) = self.hint_rows(id, &ask, &cwd, &who, all) else { if let Some(c) = self.chats.get_mut(id) { let old = c.hints.take().filter(|h| h.ask.kind == '@'); c.hints = Some(old.unwrap_or_else(|| Hints::wait(ask))); } return };
        let Some(c) = self.chats.get_mut(id) else { return }; c.news = true; c.hints = Hints::of(ask, rows, word, c.hints.take());
    }
    /// What there is for it, and a word where that is nothing. None: it is still being looked for. `all`: skills are asked for by name.
    fn hint_rows(&mut self, id: &str, ask: &Ask, cwd: &str, who: &str, all: bool) -> Option<(Vec<Row>, &'static str)> {
        let (cwd, who) = (cwd.to_owned(), who.to_owned()); let mut word = ""; let mut rows = vec![]; let dark = crate::theme::dark(self.theme.bg);
        if ask.kind == '@' && cwd.is_empty() { rows = self.at_others(id, &ask.query, 5); }
        else if ask.kind == '@' {
            // `@../..`: the folder it climbs to, and the rest is looked for in there.
            let mut rest = ask.query.as_str(); let mut up = String::new(); while let Some(r) = rest.strip_prefix("..").filter(|r| r.is_empty() || r.starts_with('/')) { up.push_str("../"); rest = r.strip_prefix('/').unwrap_or(r); } let up = up.trim_end_matches('/').to_owned();
            let root = if up.is_empty() { cwd.clone() } else { format!("{}/{up}", cwd.trim_end_matches(['/', '\\'])) }; let r = root.clone(); let (v, came, _) = self.known(format!("@{root}"), 15, move || api("chat:files", &[json!(r)]).ok());
            if !came { return None; }
            let v = v.unwrap_or_default(); let l: Vec<(&str, bool)> = ["dirs", "files"].iter().flat_map(|k| v[*k].as_array().into_iter().flatten().filter_map(|x| Some((x.as_str()?, *k == "dirs")))).collect();
            for (p, dir) in rank(&l, rest) { let rel = if up.is_empty() { p.to_owned() } else { format!("{up}/{p}") }; let (a, b) = rel.rsplit_once('/').unwrap_or(("", &rel)); let (ic, ink) = if dir { flow::file_icon("x/", dark) } else { flow::file_icon(b, dark) }; rows.push(Row { icon: ic, ink, name: b.into(), more: a.into(), end: String::new(), v: json!({ "rel": rel, "dir": dir, "path": format!("{}/{rel}", cwd.trim_end_matches(['/', '\\'])) }) }); }
            // Threads, projects and models that are called so come after the best files.
            if !ask.query.contains(['/', '.']) { let l = self.at_others(id, &ask.query, 3); let i = rows.len().min(5); rows.splice(i..i, l); }
        } else if ask.kind == '#' {
            if cwd.is_empty() { return Some((rows, word)); } let d = cwd.clone(); let (v, came, _) = self.known(format!("#{cwd}"), 60, move || Some(json!([api("git:pull-requests", &[json!(d)]).unwrap_or_default()["pulls"], api("git:issues", &[json!(d)]).unwrap_or_default()["issues"]])));
            let q = ask.query.to_lowercase(); let mut l: Vec<(u8, bool, &Value)> = vec![]; let v = v.unwrap_or_default();
            for (i, issue) in [(0, false), (1, true)] { for x in v[i].as_array().into_iter().flatten() { let n = x["number"].to_string(); let t = st(x, "title").to_lowercase(); l.push((if n == q { 0 } else if n.starts_with(&q) { 1 } else if t.split_whitespace().any(|w| w.starts_with(&q)) { 2 } else if t.contains(&q) { 3 } else { continue }, issue, x)); } }
            l.sort_by_key(|x| (x.0.min(1 + x.0 / 3), x.1)); l.truncate(50); let ok = crate::flow::success(&self.theme);
            for (_, issue, x) in l { rows.push(Row { icon: if issue { "circle-dot" } else { "git-pull-request" }, ink: if x["draft"] == true { 0 } else { ok }, name: format!("#{}", x["number"]), more: st(x, "title").into(), end: if issue { "Issue" } else if x["draft"] == true { "Draft" } else { "" }.into(), v: json!({ "url": x["url"], "name": format!("#{} {}", x["number"], st(x, "title")) }) }); }
            if !came { word = "Loading pull requests…"; }
        } else {
            let bin = self.agents.found.as_ref().and_then(|f| f.get(self.agents.bin(&who)).cloned().flatten()).filter(|_| who != "claude"); let own = matches!(&*who, "opencode" | "antigravity");
            let (h, d, tab) = (who.clone(), cwd.clone(), id.to_owned()); let get = move || sdk("chat-sdk:skills", &[json!(h), json!(tab), json!(bin), json!(d)]).ok().filter(Value::is_array); let slash = ask.kind == '/';
            let skills = if !slash || own || all { Some(self.known(format!("${who}|{cwd}"), 30, get)) } else { None }; let (h, d) = (who.clone(), cwd.clone());
            let cmds = if slash { Some(self.known(format!("/{who}|{cwd}"), 5, move || api("chat:commands", &[json!(h), json!(d)]).ok().filter(Value::is_array))) } else { None };
            let q = ask.query.to_lowercase(); let mut seen = std::collections::HashSet::new(); let (mut first, mut then) = (vec![], vec![]);
            let sets = [(&cmds, false), (&skills, true)]; for (set, skill) in sets { if skill && slash && !own { continue; } for x in set.iter().filter_map(|s| s.0.as_ref()).filter_map(Value::as_array).flatten() {
                let n = st(x, "name"); if !seen.insert(n.to_owned()) { continue; } let low = n.to_lowercase(); let end = match st(x, "source") { "personal" => "Personal", "app" => "App", "system" => "System", "project" => "Project", "account" => "Account", _ if skill => self.agents.name(&who), _ => "" }.to_owned();
                let mut v = x.clone(); if skill { v["skill"] = json!(true); } let row = Row { icon: if skill || x["custom"] == true { "lightning" } else { "terminal" }, ink: 0, name: format!("{}{n}", if !slash { '$' } else { '/' }), more: st(x, "description").replace('\n', " "), end, v }; if low.starts_with(&q) { first.push(row); } else if low.contains(&q) { then.push(row); }
            } } first.extend(then); first.truncate(50); rows = first;
            let busy = skills.as_ref().is_some_and(|s| s.2) && (!slash || all); if busy && (rows.is_empty() || all) { word = "Loading skills…"; } else if !slash { word = match skills.as_ref().and_then(|s| s.0.as_ref()) { Some(v) if v.as_array().is_some_and(|l| !l.is_empty()) => "No matching skills", Some(_) => "No available skills", None => "Could not load skills" }; } else if cmds.is_some_and(|c| !c.1) { word = "Loading commands…"; }
        }
        Some((rows, word))
    }
    /// The same for the bar in a page: files, skills, and pull requests and issues, which are pages.
    pub fn ask_hint(&mut self, key: &str) {
        let Some(b) = self.asks.get_mut(key) else { return }; let ask = if b.field.span().is_none() { asked(&b.field.text, b.field.cur).filter(|a| a.kind != '/') } else { None };
        let Some(ask) = ask else { b.hints = None; b.shut = None; return }; if b.shut == Some((ask.kind, ask.start)) { return; } b.shut = None;
        let home = self.host_of(key).unwrap_or(key.into()); let (cwd, who) = (self.chat_cwd(&home), self.pick_of(crate::picker::PAGES).harness);
        if ask.kind == '@' && cwd.is_empty() { return; } let Some((mut rows, word)) = self.hint_rows(&home, &ask, &cwd, &who, false) else { return }; rows.retain(|r| ["path", "url"].iter().any(|k| !st(&r.v, k).is_empty()));
        if let Some(b) = self.asks.get_mut(key) { b.hints = Hints::of(ask, rows, word, b.hints.take()); } self.all = true;
    }
    /// One of them is taken: files and skills go with the question, the rest is its address.
    pub fn ask_take(&mut self, key: &str, i: Option<usize>) {
        let Some(b) = self.asks.get_mut(key) else { return }; let Some(h) = b.hints.take() else { return }; self.all = true; let Some(r) = h.rows.get(i.unwrap_or(h.at)) else { return }; let (a, v) = (&h.ask, &r.v); let put = if a.kind == '#' { format!("{} ", st(v, "url")) } else { String::new() };
        if a.end > b.field.text.len() { return; } b.field.text.replace_range(a.start..a.end, &put); b.field.cur = a.start + put.len(); b.field.mark = None; let p = st(v, "path").to_owned();
        if a.kind == '$' { if !b.files.iter().any(|f| f["path"] == p.as_str()) { b.files.push(json!({ "skill": true, "name": r.name, "path": p })); } } else if a.kind == '@' { self.ask_attach(key, vec![p.into()]); } self.caret();
    }
    /// What else can stand after an @: other threads, projects, and models to go on with.
    fn at_others(&self, id: &str, q: &str, most: usize) -> Vec<Row> {
        let q = q.to_lowercase(); let is = |t: &str| t.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(&q)) || !q.is_empty() && t.to_lowercase().starts_with(&q); let mut out = vec![];
        for (t, title, folder) in self.other_threads(id).into_iter().filter(|t| is(&t.1)).take(most) { out.push(Row { icon: "chats-circle", ink: 0, name: title, more: folder, end: "Thread".into(), v: json!({ "thread": t }) }); }
        if q.is_empty() { return out; } let here = self.chat_cwd(id);
        for d in crate::shelf::projects(self).into_iter().filter(|d| *d != here && is(&crate::shelf::folder(d))).take(most) { out.push(Row { icon: "folder-open", ink: 0, name: crate::shelf::folder(&d), more: tv_core::util::show(std::path::Path::new(&d)), end: "Project".into(), v: json!({ "rel": d, "dir": true, "path": d }) }); }
        let now = self.pick_of(id); let mut n = 0;
        for h in self.agents.offered() { for m in self.agents.models(&h) { if n >= most { break; } if (h == now.harness && m.id == now.model) || m.id == "default" && !is(self.agents.name(&h)) || !is(&crate::models::clean(&m.name, false)) && !is(self.agents.name(&h)) { continue; } n += 1; out.push(Row { icon: "brain", ink: 0, name: crate::models::clean(&m.name, false), more: self.agents.name(&h).into(), end: "Go on with".into(), v: json!({ "harness": h, "model": m.id }) }); } }
        out
    }
    /// A skill or a command by its name, "$" looked up among skills first, "/" among commands. None: not known yet.
    pub fn skill_find(&mut self, id: &str, what: &str) -> Option<Option<Value>> {
        let (cwd, who) = (self.chat_cwd(id), self.hint_agent(id)); let bin = self.agents.found.as_ref().and_then(|f| f.get(self.agents.bin(&who)).cloned().flatten()).filter(|_| who != "claude"); let (h, d, tab) = (who.clone(), cwd.clone(), id.to_owned());
        let skills = self.known(format!("${who}|{cwd}"), 30, move || sdk("chat-sdk:skills", &[json!(h), json!(tab), json!(bin), json!(d)]).ok().filter(Value::is_array)); let (h, d) = (who.clone(), cwd.clone());
        let cmds = self.known(format!("/{who}|{cwd}"), 5, move || api("chat:commands", &[json!(h), json!(d)]).ok().filter(Value::is_array)); let name = what.get(1..)?;
        for l in if what.starts_with('$') { [&skills, &cmds] } else { [&cmds, &skills] } { if let Some(x) = l.0.as_ref().and_then(Value::as_array).and_then(|l| l.iter().find(|x| x["name"] == name)) { return Some(Some(x.clone())); } if !l.1 { return None; } } Some(None)
    }
    /// Suggestions for a phone: files ("at"), commands or skills. None: not known yet.
    pub fn phone_hints(&mut self, id: &str, kind: &str, query: &str) -> Option<Value> {
        let (cwd, who) = (self.chat_cwd(id), self.hint_agent(id));
        if kind == "at" {
            if cwd.is_empty() { return Some(json!([])); } let mut rest = query; let mut up = String::new(); while let Some(r) = rest.strip_prefix("..").filter(|r| r.is_empty() || r.starts_with('/')) { up.push_str("../"); rest = r.strip_prefix('/').unwrap_or(r); } let up = up.trim_end_matches('/').to_owned();
            let root = if up.is_empty() { cwd } else { format!("{}/{up}", cwd.trim_end_matches(['/', '\\'])) }; let r = root.clone(); let (v, came, _) = self.known(format!("@{root}"), 15, move || api("chat:files", &[json!(r)]).ok()); if !came { return None; } let v = v.unwrap_or_default();
            let l: Vec<(&str, bool)> = ["dirs", "files"].iter().flat_map(|k| v[*k].as_array().into_iter().flatten().filter_map(|x| Some((x.as_str()?, *k == "dirs")))).collect(); return Some(rank(&l, rest).into_iter().map(|(p, dir)| json!({ "rel": if up.is_empty() { p.to_owned() } else { format!("{up}/{p}") }, "dir": dir })).collect());
        }
        if kind != "slash" && kind != "skill" { return Some(json!([])); } let slash = kind == "slash"; let bin = self.agents.found.as_ref().and_then(|f| f.get(self.agents.bin(&who)).cloned().flatten()).filter(|_| who != "claude"); let (h, d, tab) = (who.clone(), cwd.clone(), id.to_owned());
        let skills = if !slash || matches!(&*who, "opencode" | "antigravity") { let k = self.known(format!("${who}|{cwd}"), 30, move || sdk("chat-sdk:skills", &[json!(h), json!(tab), json!(bin), json!(d)]).ok().filter(Value::is_array)); if !k.1 { return None; } k.0 } else { None };
        let (h, d) = (who.clone(), cwd.clone()); let cmds = if slash { let k = self.known(format!("/{who}|{cwd}"), 5, move || api("chat:commands", &[json!(h), json!(d)]).ok().filter(Value::is_array)); if !k.1 { return None; } k.0 } else { None };
        let q = query.to_lowercase(); let mut seen = std::collections::HashSet::new(); let (mut first, mut then) = (vec![], vec![]);
        for (l, skill) in [(cmds, false), (skills, true)] { for x in l.as_ref().and_then(Value::as_array).into_iter().flatten() { let n = st(x, "name"); if !seen.insert(n.to_owned()) { continue; } let v = json!({ "name": n, "description": st(x, "description"), "path": st(x, "path"), "skill": slash && skill, "custom": x["custom"] == true, "source": st(x, "source") }); let n = n.to_lowercase(); if n.starts_with(&q) { first.push(v); } else if n.contains(&q) { then.push(v); } } }
        first.extend(then); first.truncate(50); Some(json!(first))
    }
    pub fn unhint(&mut self, id: &str) { if let Some(c) = self.chats.get_mut(id) { if c.hints.take().is_some() { c.news = true; } } }
    /// A key while the list is open; false: not one of its own.
    pub fn hint_key(&mut self, id: &str, e: &KeyEvent) -> bool {
        let m = self.mods; let Some(c) = self.chats.get_mut(id) else { return false }; let Some(h) = &mut c.hints else { return false }; let n = h.rows.len(); if !h.seen { return false; }
        match &e.logical_key {
            Key::Named(NamedKey::Escape) => { c.shut = Some((h.ask.kind, h.ask.start)); c.hints = None; c.news = true; } _ if n == 0 => return false,
            Key::Named(NamedKey::ArrowDown) => { h.at = (h.at + 1) % n; h.top = -1; c.news = true; } Key::Named(NamedKey::ArrowUp) => { h.at = (h.at + n - 1) % n; h.top = -1; c.news = true; }
            Key::Named(NamedKey::Enter) if !m.shift_key() && !m.alt_key() => { let i = h.at; self.hint_take(id, i); } Key::Named(NamedKey::Tab) => { let i = h.at; self.hint_take(id, i); } _ => return false,
        }
        true
    }
    pub fn hint_take(&mut self, id: &str, i: usize) {
        let Some(c) = self.chats.get_mut(id) else { return }; let Some(h) = c.hints.take() else { return }; c.news = true; let Some(r) = h.rows.get(i) else { return }; let a = h.ask;
        // A thread or a model: what was typed for it goes.
        if a.kind == '@' && (r.v["thread"].is_string() || r.v["harness"].is_string()) {
            c.edit.from = a.start; c.edit.cur = a.end; c.edit.put(""); c.chips(); let v = r.v.clone(); self.keep_draft(id); self.caret();
            if let Some(t) = v["thread"].as_str() { return self.cite_thread(t, id.into()); } let mut p = self.pick_of(id); (p.harness, p.model) = (st(&v, "harness").into(), st(&v, "model").into()); self.set_pick(id, p); return self.model_levels(st(&v, "harness"), st(&v, "model"));
        }
        if a.kind == 's' { let mut l = stash(); if let Some(p) = l.iter().position(|s| s["at"] == r.v["at"]) { let s = l.remove(p); tv_core::store::set_json(STASH, &Value::Array(l)); self.set_draft(id, st(&s, "text"), s["files"].as_array().cloned().unwrap_or_default()); } return; }
        if a.kind == '/' && st(&r.v, "name") == "skills" && c.edit.text.trim().starts_with('/') && c.edit.text.trim()[1..].chars().all(name) { let d = self.chat_cwd(id); self.lists.retain(|k, _| !k.ends_with(&format!("|{d}"))); let c = self.chats.get_mut(id).unwrap(); c.edit.set("$"); self.keep_draft(id); return self.hint(id); }
        let (word, f, tail) = if a.kind == '#' { let u = st(&r.v, "url").to_owned(); let f = json!({ "at": true, "url": u, "mention": u, "name": r.v["name"] }); (u, f, true) } else if a.kind == '@' { let rel = st(&r.v, "rel"); let w = format!("@{}", if rel.contains(char::is_whitespace) { format!("\"{rel}\"") } else { rel.into() }); let f = json!({ "at": true, "dir": r.v["dir"], "mention": w, "name": r.name, "path": r.v["path"] }); (w, f, true) }
            else { let skill = a.kind == '$' || r.v["skill"] == true; let w = format!("{}{}", if skill { '$' } else { '/' }, st(&r.v, "name")); let f = json!({ "at": true, "skill": if skill || r.v["custom"] == true { "skill" } else { "command" }, "mention": w, "name": w, "desc": r.v["description"] }); let next = c.edit.text[a.end..].chars().next(); (w, f, next.is_none_or(|c| c != ' ' && c != '\t' && !",;!?)}]".contains(c))) };
        if !c.files.iter().any(|x| x["mention"] == f["mention"]) { c.files.push(f); } c.edit.from = a.start; c.edit.cur = a.end; c.edit.put(&if tail { format!("{word} ") } else { word }); c.chips(); if !tail && c.edit.text[c.edit.cur..].starts_with([' ', '\t']) { c.edit.cur += 1; c.edit.from = c.edit.cur; } self.keep_draft(id); self.caret();
    }
    pub fn set_draft(&mut self, id: &str, t: &str, files: Vec<Value>) { if let Some(c) = self.chats.get_mut(id) { c.files = files; c.edit.set(t); c.chips(); c.news = true; } self.keep_draft(id); self.caret(); }
    /// Ctrl+S: the draft goes aside; with none, those put aside show.
    pub fn stash(&mut self, id: &str) {
        let Some(c) = self.chats.get(id) else { return }; if c.editing.is_some() { return; } let mut l = stash(); let say = |t: &str, m: &str| crate::toasts::Toast::new(crate::toasts::Kind::Plain, t).more(m);
        if !c.edit.text.trim().is_empty() || !c.files.is_empty() { let files: Vec<Value> = c.files.iter().map(|f| { let mut f = f.clone(); if let Some(o) = f.as_object_mut() { o.remove("preview"); } f }).collect(); l.insert(0, json!({ "text": c.edit.text, "files": files, "at": crate::chat::now() })); l.truncate(100); tv_core::store::set_json(STASH, &Value::Array(l)); self.set_draft(id, "", vec![]); self.unhint(id); self.toast(say("Prompt stashed", "Press Ctrl+S in an empty composer to restore it")); }
        else if l.is_empty() { self.toast(say("No stashed prompts", "Ctrl+S stashes the current draft")); }
        else { let now = crate::chat::now(); let rows = l.into_iter().map(|s| { let t = st(&s, "text").trim().lines().next().unwrap_or("").chars().take(160).collect::<String>(); let f = s["files"].as_array().map_or(0, Vec::len); Row { icon: "clock-counter-clockwise", ink: 0, name: if t.is_empty() { s["files"].as_array().into_iter().flatten().map(|f| st(f, "name")).collect::<Vec<_>>().join(", ") } else { t }, more: if f > 0 { f.to_string() } else { String::new() }, end: crate::chatmore::ago(s["at"].as_i64().unwrap_or(0), now), v: json!({ "at": s["at"] }) } }).collect(); let c = self.chats.get_mut(id).unwrap(); c.hints = Some(Hints { ask: Ask { kind: 's', start: 0, end: 0, query: String::new() }, rows, at: 0, top: 0, word: "", room: Rect::default(), seen: false }); c.news = true; }
    }
    pub fn hint_wheel(&mut self, id: &str, by: i32) { if let Some(c) = self.chats.get_mut(id) { if let Some(h) = &mut c.hints { h.top = (h.top - by).max(0); c.news = true; } } }
}
/// The list on the composer's edge. `bx`: the composer; `top`: where the pane starts.
pub fn paint(h: &mut Hints, cv: &mut Canvas, id: &str, hover: &Hit, bx: Rect, top: i32, tall: i32, t: &Theme, k: f32, hits: &mut Vec<(Rect, On)>) {
    if h.rows.is_empty() && h.word.is_empty() { return; } h.seen = true; let z = |v: f32| (v * k).round() as i32; let one = z(1.0).max(1); let clip = cv.clip; let w = (bx.w - z(36.0)).min(z(752.0)); let head = z(32.0); let step = z(32.0);
    let all = h.tall(k); let high = h.high(k, bx.y, top, tall); let r = Rect::new(bx.x + (bx.w - w) / 2, bx.y - one - high, w, high + z(26.0));
    cv.clip = Rect { h: high, ..r }.cut(&clip); cv.round(r, 26.0 * k, t.surface, 1.0, 4.0); cv.frame(r, 26.0 * k, k, t.border); hits.push((Rect { h: high, ..r }, On::Hint(usize::MAX)));
    let n = r.x + z(15.0) + cv.text(r.x + z(15.0), r.y + z(22.5), match h.ask.kind { 's' => "Stash", '/' => "Commands", '$' => "Skills", '#' => "Pull requests and issues", _ if h.rows.iter().any(|r| !r.end.is_empty()) => if h.rows.iter().all(|r| r.end == "Thread") { "Threads" } else { "Files and more" }, _ => "Files" }, MEDIUM, 12.0 * k, t.muted); if !h.rows.is_empty() { cv.text(n + z(6.0), r.y + z(22.5), &h.rows.len().to_string(), REGULAR, 12.0 * k, t.dim); }
    if h.ask.kind == 's' { let b = Rect::new(r.x + w - z(62.0), r.y + z(8.0), z(48.0), z(17.0)); cv.round(b, 6.0 * k, mix(t.surface, t.fg, 0.07), 1.0, 4.0); crate::view::mono(cv, b.x + z(5.0), b.y + z(12.4), b.w, "Ctrl S", 10.5 * k, t.muted); }
    let l = Rect::new(r.x + z(7.0), r.y + head, w - z(14.0), high - head - z(6.0)); h.room = l; let most = (all - l.h).max(0); if h.top < 0 { h.top = i32::MAX; } if h.top == i32::MAX { let y = h.at as i32 * step; h.top = if y + step > l.h { (y + step - l.h).min(most) } else { 0 }; } h.top = h.top.clamp(0, most); cv.clip = l.cut(&cv.clip);
    for (i, x) in h.rows.iter().enumerate() {
        let b = Rect::new(l.x, l.y + i as i32 * step - h.top, l.w - if most > 0 { z(6.0) } else { 0 }, step); if b.y + b.h < l.y || b.y > l.y + l.h { continue; } if i == h.at || *hover == Hit::Chat(id.into(), On::Hint(i)) { cv.round(b, 10.0 * k, mix(t.surface, t.fg, 0.07), 1.0, 4.0); } hits.push((b.cut(&l), On::Hint(i)));
        cv.icon(b.x as f32 + 15.0 * k, b.y as f32 + 16.0 * k, icon(x.icon), 14.0 * k, if x.ink == 0 { t.muted } else { x.ink }, false); let base = b.y + z(20.6); let mut e = b.x + b.w - z(8.0); if !x.end.is_empty() { let n = cv.width(&x.end, REGULAR, 11.0 * k); cv.text(e - n, base, &x.end, REGULAR, 11.0 * k, t.dim); e -= n + z(10.0); }
        let s = b.x + z(32.0);
        if h.ask.kind == 's' { if !x.more.is_empty() { let n = cv.width(&x.more, REGULAR, 11.0 * k); cv.text(e - n, base, &x.more, REGULAR, 11.0 * k, t.dim); cv.icon((e - n) as f32 - 9.0 * k, b.y as f32 + 16.0 * k, icon("paperclip"), 12.0 * k, t.dim, false); e -= n + z(25.0); } cv.fit(s, base, e - s, &x.name, REGULAR, 13.0 * k, t.fg); continue; }
        let n = cv.width(&x.name, REGULAR, 13.0 * k).min((b.w as f32 * 0.6) as i32); cv.fit(s, base, n, &x.name, REGULAR, 13.0 * k, t.fg); let s = s + n + z(10.0); if !x.more.is_empty() && e - s > z(20.0) { cv.fit(s, base, e - s, &x.more, REGULAR, 12.0 * k, t.dim); }
    }
    if !h.word.is_empty() { cv.text(l.x + z(8.0), l.y + h.rows.len() as i32 * step - h.top + z(18.4), h.word, REGULAR, 12.0 * k, t.muted); }
    cv.bar(l, h.top, most, k, t.fg);
    cv.clip = clip;
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn what_is_asked() {
        let q = |t: &str, at: usize| asked(t, at).map(|a| (a.kind, a.start, a.end, a.query)); assert_eq!(q("/rev", 3), Some(('/', 0, 4, "re".into()))); assert_eq!(q("/home/x", 5), None); assert_eq!(q("use $deb now", 8), Some(('$', 4, 8, "deb".into()))); assert_eq!(q("cost5$x", 7), None);
        assert_eq!(q("see @src/a", 10), Some(('@', 4, 10, "src/a".into()))); assert_eq!(q("a@b.c", 5), None); assert_eq!(q("@", 1), Some(('@', 0, 1, "".into()))); assert_eq!(q("é @é", 6), Some(('@', 3, 6, "é".into()))); assert_eq!(q("", 0), None); assert_eq!(q("$", 1), Some(('$', 0, 1, "".into())));
    }
    #[test] fn best_first() { let l = [("src/main.rs", false), ("src", true), ("domain/x", false), ("README.md", false), ("m/a/i/n", false)]; assert_eq!(rank(&l, "main").iter().map(|e| e.0).collect::<Vec<_>>(), ["src/main.rs", "domain/x", "m/a/i/n"]); assert_eq!(rank(&l, "")[0].0, "src"); }
}
