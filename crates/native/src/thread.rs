//! What was said in a chat, laid out turn by turn: messages, the steps between them, what changed.
use crate::flow::{self, Do, Lay, Look, Op, Part, Shown, NONE};
use crate::font::{Fonts, MEDIUM, REGULAR};
use crate::icons::icon;
use crate::md::{self, Block, Span, Style, Tone};
use crate::models::{clean, Agents};
use crate::paint::Rect;
use crate::theme::{mix, Rgb, Theme};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

/// The change of a folder is everybody's who worked in it then. Where another chat did, only files this turn touched, or named in what it ran, are its own.
fn own_files(files: &[Value], rest: &[(&Value, usize)], mixed: impl Fn(i64) -> bool, from: i64) -> Vec<Value> {
    let end = rest.iter().map(|m| ms(&m.0["ts"])).fold(from, i64::max); if !mixed(end) { return files.to_vec(); }
    let touched: HashSet<&str> = rest.iter().flat_map(|m| m.0["files"].as_array().into_iter().flatten()).filter_map(|f| f["path"].as_str()).collect();
    let said: String = rest.iter().filter(|m| m.0["role"] == "tool").map(|m| format!("{}\n{}\n", st(m.0, "detail"), st(m.0, "summary"))).collect();
    files.iter().filter(|f| { let p = st(f, "path"); touched.contains(p) || said.contains(p.rsplit(['/', '\\']).next().unwrap_or(p)) }).cloned().collect()
}
#[cfg(test)] #[test] fn whose_files() {
    let f = [serde_json::json!({ "path": "/a/x.rs" }), serde_json::json!({ "path": "/a/y.rs" }), serde_json::json!({ "path": "/a/z.rs" })]; let (a, b) = (serde_json::json!({ "role": "tool", "detail": "cat y.rs" }), serde_json::json!({ "role": "tool", "files": [{ "path": "/a/x.rs" }] }));
    let l = |mixed: bool| own_files(&f, &[(&a, 0), (&b, 1)], |_| mixed, 5).len(); assert_eq!((l(false), l(true)), (3, 2));
}
/// One agent's session: what is known about it, and its messages, each with a number that changes when it does.
#[derive(Default)] pub struct Seg { pub meta: Value, pub items: Vec<(Rc<Value>, u32)> }
/// A message on its way, or one that was stopped before the agent wrote it down.
#[derive(Clone, Default)] pub struct Pending { pub id: String, pub text: String, pub images: Vec<String>, pub at: i64, pub after: i64, pub steer: bool, pub opts: Value, pub submitted: bool }
/// What the agent is doing now.
#[derive(Clone, Default)] pub struct Work { pub label: String, pub since: i64, pub wait: bool }
/// What a subagent does now, by the last thing it said.
pub fn doing(last: &Value) -> String {
    let t = if last["role"] == "tool" { let s = shown_tool(last); one_line(&format!("{} {}", s.0, s.1)).trim().to_owned() } else if last["role"] == "thinking" { String::new() } else { one_line(st(last, "text")).chars().take(80).collect() }; if t.is_empty() { "Thinking".into() } else { t }
}
/// Everything the transcript shows.
pub struct View<'a> { pub chat: &'a Value, pub segs: &'a [Seg], pub given: &'a [Value], pub agents: &'a Agents, pub open: &'a HashSet<String>, /** How much shows by itself: 0 answers, 1 the steps and thoughts, 2 all of it. */ pub deep: u8, pub pending: &'a [Pending], pub work: Option<&'a Work>, pub alive: bool, /** Since when its agent runs: what began before that ended with the one before. */ pub born: i64, /** It tells of what runs in the background itself. */ pub tells: bool, pub awaiting: bool, pub most: usize, pub cwd: &'a str, pub diffs: &'a dyn Fn(i64, Option<i64>) -> Option<(Vec<Value>, Option<String>)>, pub high: i32, pub now: i64, pub parent: Option<String>, pub lines: &'a [Line], pub signed: &'a Value, /** Whether another chat worked in this folder in that time. */ pub mixed: &'a dyn Fn(i64, i64) -> bool, /** When what the agent works on now was asked. */ pub turn_at: i64, /** The message that was gone to. */ pub gone_to: i64 }
/// About a side chat: when, the words before its name, its name, and what became of it. `waits`: for the next message, and can be left out.
pub struct Line { pub at: i64, pub icon: &'static str, pub text: &'static str, pub key: String, pub title: String, pub more: &'static str, pub waits: bool }
/// `turns`: what changed in each, by the key of its card.
#[derive(Default)] pub struct Laid { pub turns: HashMap<String, (Option<String>, Vec<Value>)>, pub chunks: Vec<(String, Rc<Part>, i32)>, pub tall: i32, pub hidden: usize, /** Something in it counts seconds. */ pub runs: bool, pub sig: u64, cache: HashMap<String, (u64, Rc<Part>)> }

pub fn secs(s: i64) -> String { if s < 60 { format!("{s}s") } else { format!("{}m {}s", s / 60, s % 60) } }
pub fn ms(v: &Value) -> i64 { v.as_str().and_then(tv_core::transcript::time).map(|t| t as i64).or(v.as_i64()).unwrap_or(0) }
fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
fn yes(v: &Value) -> bool { !matches!(v, Value::Null | Value::Bool(false)) && v != "" && v != 0 }
/// The time of day, as the user reads it.
pub fn clock(at: i64) -> String { if at <= 0 { return String::new(); } crate::web::when(at).1 }
fn one_line(t: &str) -> String { t.split_whitespace().collect::<Vec<_>>().join(" ") }
/// A message without the notes for the agent that went with it.
pub fn said(t: &str) -> &str { match t.rfind("<terminalvibe_context") { Some(_) => { let i = t.find("<terminalvibe_context").unwrap(); if t.trim_end().ends_with("</terminalvibe_context>") { t[..i].trim_end() } else { t } } None => t } }
pub fn tool_icon(n: &str) -> &'static str {
    let n = n.to_lowercase(); let has = |l: &[&str]| l.iter().any(|w| n.contains(w));
    if has(&["view_image", "viewimage", "image_view", "imageview", "screenshot"]) { "eye" } else if has(&["browser"]) { "globe" } else if has(&["bash", "shell", "exec", "command", "terminal"]) { "terminal" } else if has(&["read", "view", "cat"]) { "file-text" } else if has(&["edit", "write", "patch", "update", "create"]) { "note-pencil" }
    else if has(&["grep", "glob", "search", "find", "list"]) { "magnifying-glass" } else if has(&["web", "fetch", "url"]) { "globe" } else if has(&["task", "agent"]) { "robot" } else { "wrench" }
}
fn is_shell(n: &str) -> bool { let n = n.to_lowercase(); n.split(['.', '_']).any(|w| matches!(w, "bash" | "shell" | "exec" | "terminal")) || n.ends_with("run_command") || n.ends_with("exec_command") }
/// A call that runs code to drive the browser, as the browser's call it is.
fn shown_tool(x: &Value) -> (String, String) { let t = tool_as(x); (t.0, crate::veil::work(&t.1).into_owned()) }
fn tool_as(x: &Value) -> (String, String) {
    let (n, s) = (st(x, "name"), st(x, "summary")); let low = n.to_lowercase();
    if low.starts_with("browser_") || !(n.is_empty() || low.contains("execute") || matches!(low.as_str(), "code_exec" | "exec_code" | "run_code" | "code_mode")) { return (n.into(), s.into()); }
    for src in [st(x, "detail"), s] {
        let code = serde_json::from_str::<Value>(src).ok().and_then(|v| v["code"].as_str().map(str::to_owned)).unwrap_or(src.into());
        let Some(i) = code.find("browser_").filter(|_| code.contains("terminalvibe")) else { continue };
        let name: String = code[i..].chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect(); let rest = &code[i + name.len()..]; let Some(a) = rest.find('(') else { continue };
        let args = &rest[a + 1..]; let get = |k: &str| { let j = args.find(k)? + k.len(); let r = args[j..].trim_start().strip_prefix(':')?.trim_start(); let q = r.chars().next().filter(|c| matches!(c, '"' | '\'' | '`'))?; Some(r[1..].split(q).next()?.to_owned()) };
        let sum = get("url").or(get("expression")).or(get("code")).or(get("action").map(|a| get("text").map_or(a.clone(), |t| format!("{a} \"{t}\"")))).unwrap_or(one_line(args.split(')').next().unwrap_or("")));
        let sum = one_line(&sum); return (name, if sum == "{}" { String::new() } else if sum.chars().count() > 72 { sum.chars().take(71).chain(['…']).collect() } else { sum });
    }
    (n.into(), s.into())
}
/// The picture a call looked at.
fn tool_pic(x: &Value) -> Option<String> {
    let hay = format!("{}\n{}\n{}", st(x, "summary"), st(x, "detail"), st(x, "output")); let n = st(x, "name").to_lowercase();
    let p = hay.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ',' | '}')).find(|w| md::is_image(w) && w.len() > 4)?;
    (n == "read" || ["image", "read_file", "readfile", "view", "screenshot"].iter().any(|w| n.contains(w)) || ["browser_screenshot", "browser_act", "browser_navigate", "\"savedTo\""].iter().any(|w| hay.contains(w))).then(|| p.to_owned())
}
/// Whether a path in a message is there; a line's number may follow it.
/// A file's whole path at the start of `t` (`before` it stands this), and how much of `t` it takes.
fn path_at(t: &str, before: Option<char>) -> Option<(&str, usize)> {
    let whole = |p: &str| { let b = p.as_bytes(); let n = if b.first() == Some(&b'~') { 1 } else if b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' { 2 } else { 0 }; matches!(b.get(n), Some(b'/' | b'\\')) && b.len() > n + 1 };
    if let Some(q) = t.chars().next().filter(|c| matches!(c, '"' | '\'')) { let p = &t[1..]; let p = &p[..p.find(['"', '\'', '\n'])?]; return (whole(p) && t[1 + p.len()..].starts_with(q)).then_some((p, p.len() + 2)); }
    if !whole(t) || before.is_some_and(|c| c.is_ascii_alphanumeric() || "_.:/~\\-".contains(c)) { return None; }
    let w = &t[..t.find(|c: char| c.is_whitespace() || "'\"`()<>[]{}|".contains(c)).unwrap_or(t.len())]; let ends = |w: &str| w.rsplit_once('.').is_some_and(|(_, e)| !e.is_empty() && e.bytes().all(|b| b.is_ascii_alphanumeric()));
    [w, w.strip_suffix(['.', ',', ':', ';', '!', '?']).unwrap_or(w)].into_iter().find(|w| ends(w)).map(|w| (w, w.len()))
}
#[test] fn paths_in_prompts() {
    assert_eq!(path_at("\"/a b/c d\" x", Some('=')), Some(("/a b/c d", 10))); assert_eq!(path_at("'~/x' y", None), Some(("~/x", 5))); assert_eq!(path_at("/a/b.rs, and", None), Some(("/a/b.rs", 7))); assert_eq!(path_at("C:\\x\\y.txt", None), Some(("C:\\x\\y.txt", 10)));
    for (t, b) in [("/help me", None), ("/a/b.rs", Some('x')), ("\"plain\"", None), ("/a/b.rs:12", None), ("'/a/b\" c", None), ("/", None), ("é/a.b", None)] { assert_eq!(path_at(t, b), None, "{t}"); }
}
fn there(p: &str, cwd: &str) -> bool {
    let is = |p: &str| { let q = std::path::Path::new(p); if let Some(r) = p.strip_prefix("~/") { tv_core::util::home().join(r).exists() } else if q.is_absolute() || cwd.is_empty() { q.exists() } else { std::path::Path::new(cwd).join(q).exists() } };
    is(p) || p.rsplit_once(':').is_some_and(|(p, n)| n.bytes().all(|c| c.is_ascii_digit()) && is(p))
}
/// A message as the user wrote it: files, skills, quotes and threads in it as chips. And the pictures in it.
/// And what it answers to, when it is a reply.
pub fn sent(text: &str, dark: bool, cwd: &str) -> (Vec<Block>, Vec<String>, Vec<String>) {
    let all = text; let text = said(text); let mut lines: Vec<&str> = text.split('\n').collect(); let (mut head, mut pics, mut replies): (Vec<Span>, Vec<String>, Vec<String>) = (vec![], vec![], vec![]);
    let quote = |b: &[&str]| { let q = b.iter().map(|l| { let l = &l[1..]; l.strip_prefix(' ').unwrap_or(l) }).collect::<Vec<_>>().join("\n"); let q = q.trim(); let t = one_line(q); let t = if t.is_empty() { "…".into() } else { t.chars().take(400).collect() }; (q.to_owned(), Span { text: t, style: Style { link: Some(format!("cite:{q}").into()), chip: Some(("quotes".into(), 0)), ..Default::default() } }) };
    // Quotes it starts with.
    while lines.first().is_some_and(|l| l.starts_with('>')) { let reply = lines[0].trim_end() == ">"; let n = lines.iter().take_while(|l| l.starts_with('>')).count(); let q = quote(&lines[..n]); if reply { replies.push(q.0); } else { head.push(q.1); head.push(Span { text: "\n".into(), style: Style::default() }); } lines.drain(..n); while lines.first().is_some_and(|l| l.trim().is_empty()) { lines.remove(0); } if let Some(l) = lines.first_mut().filter(|l| l.len() - l.trim_start().len() == 1) { *l = l.trim_start(); } }
    // One in the middle was sent as lines of its own: it stands where it was put.
    let mut mid: Vec<Span> = vec![]; let mut body = String::new(); let (mut i, mut fence, mut glued) = (0, false, true);
    while i < lines.len() {
        let n = if fence { 0 } else { lines[i..].iter().take_while(|l| l.starts_with("> ")).count() };
        if n > 0 { body.push_str(&format!("\u{0}C{}\u{0}", mid.len())); mid.push(quote(&lines[i..i + n]).1); glued = true; i += n; continue; }
        if lines[i].trim_start().starts_with("```") { fence = !fence; } if !glued { body.push('\n'); } body.push_str(lines[i]); glued = false; i += 1;
    }
    // "/skill … $skill …": the skill once.
    if let Some((c, rest)) = body.trim_start().strip_prefix('/').and_then(|b| b.split_once(char::is_whitespace)) { if rest.split(|c: char| c.is_whitespace() || ",;!?()[]{}".contains(c)).any(|w| w.strip_prefix('$') == Some(c)) { body = rest.to_owned(); } }
    let refs: Vec<(String, String)> = all.split("<terminalvibe_context thread=\"").skip(1).filter_map(|p| { let (path, rest) = p.split_once("\">“")?; Some((path.to_owned(), rest.split_once('”')?.0.to_owned())) }).collect();
    let mut out = md::parse(&body); let mut slash = body.trim_start().starts_with('/');
    let blue = 0; let mut fix = |l: &mut Vec<Span>| {
        let mut new = vec![];
        for s in l.drain(..) {
            if s.style.code || s.style.link.is_some() || s.style.math { slash = false; new.push(s); continue; }
            let chip = |t: &str, to: String, i: &str, c: Rgb| Span { text: t.into(), style: Style { link: Some(to.into()), chip: Some((i.into(), c)), ..s.style.clone() } };
            let mut plain = String::new(); let mut rest = s.text.as_str(); let put = |new: &mut Vec<Span>, p: &mut String| if !p.is_empty() { new.push(Span { text: std::mem::take(p), style: s.style.clone() }); };
            while !rest.is_empty() {
                let start = plain.is_empty() || plain.ends_with(|c: char| c.is_whitespace() || c == '(');
                if let Some((p, t)) = refs.iter().find(|r| rest.strip_prefix('“').is_some_and(|x| x.starts_with(&format!("{}”", r.1)))) { put(&mut new, &mut plain); new.push(chip(t, format!("thread:{}", p.rsplit(['/', '\\']).nth(1).unwrap_or("")), "chats-circle", blue)); rest = &rest[t.len() + '“'.len_utf8() + '”'.len_utf8()..]; continue; }
                if let Some((n, more)) = rest.strip_prefix("\u{0}C").and_then(|r| r.split_once('\u{0}')) { if let Some(q) = n.parse::<usize>().ok().and_then(|n| mid.get(n)) { put(&mut new, &mut plain); new.push(q.clone()); } rest = more; continue; }
                // A file by its whole path: in quotes anywhere, bare when it has an ending.
                let c = rest.chars().next().unwrap(); let at = (c == '@' && start) as usize;
                if let Some((p, took)) = path_at(&rest[at..], plain.chars().last().filter(|_| at == 0)) {
                    if md::is_image(p) { pics.push(p.into()); } let n = p.rsplit(['/', '\\']).find(|n| !n.is_empty()).unwrap_or(p); let (i, c) = flow::file_icon(n, dark);
                    put(&mut new, &mut plain); new.push(chip(n, p.into(), if md::is_image(p) { "image" } else { i }, c)); rest = &rest[at + took..]; slash = false; continue;
                }
                if start && matches!(c, '@' | '/' | '$' | '"' | '~' | '.') || start && rest.as_bytes().get(1) == Some(&b':') {
                    let quoted = c == '"'; let w = if quoted { rest[1..].split('"').next().unwrap_or("") } else { let w = rest.split(char::is_whitespace).next().unwrap_or(""); w.trim_end_matches([',', ';', '!', '?', ')', '.', ':']) }; let took = if quoted { w.len() + 2 } else { w.len() };
                    let attached = |w: &str| w.contains("/.terminalvibe/") || w.contains("\\.terminalvibe\\") || md::is_image(w) && (w.starts_with(['/', '~']) || w.as_bytes().get(1) == Some(&b':'));
                    let made = if attached(w) && took <= rest.len() { if md::is_image(w) { pics.push(w.into()); } let n = w.rsplit(['/', '\\']).next().unwrap_or(w); let (i, c) = flow::file_icon(n, dark); Some(chip(n, w.into(), if md::is_image(w) { "image" } else { i }, c)) }
                        else if quoted { None } else if c == '@' && w.len() > 1 && (w[1..].contains(['/', '\\']) || w[1..].contains('.')) && there(&w[1..], cwd) { let p = &w[1..]; let bare = p.trim_end_matches(['/', '\\']); let n = bare.rsplit(['/', '\\']).next().unwrap_or(p); let file = n.split(':').next().unwrap_or(n); let dir = bare.len() < p.len() || !file.contains('.'); let (i, c) = flow::file_icon(if dir { "x/" } else { file }, dark); Some(chip(n, p.into(), i, c)) }
                        else if (c == '$' || c == '/' && slash) && w.len() > 2 && w[1..].starts_with(|c: char| c.is_ascii_lowercase()) && w[1..].chars().all(|c| c.is_alphanumeric() || "_:.-".contains(c)) { Some(chip(if c == '$' { &w[1..] } else { w }, format!("skill:{w}"), if c == '$' { "lightning" } else { "terminal" }, blue)) } else { None };
                    slash = false;
                    if let Some(m) = made { put(&mut new, &mut plain); new.push(m); rest = &rest[took..]; continue; }
                }
                if !c.is_whitespace() { slash = false; } plain.push(c); rest = &rest[c.len_utf8()..];
            }
            put(&mut new, &mut plain);
        }
        *l = new;
    };
    for b in &mut out { match b { Block::Text(l) | Block::Quote(l) => l.iter_mut().for_each(&mut fix), Block::Head(_, l) => fix(l), Block::List(l) => l.iter_mut().for_each(|i| fix(&mut i.text)), _ => {} } }
    if !head.is_empty() { if matches!(out.first(), Some(Block::Text(_))) { if let Some(Block::Text(l)) = out.first_mut() { l[0].splice(0..0, head); } } else { head.pop(); out.insert(0, Block::Text(vec![head])); } }
    out.retain(|b| !matches!(b, Block::Image { .. })); (out, pics, replies)
}
/// The agent, model and level a turn ran with.
struct Head { key: String, name: String, meta: String, id: String }
struct Page<'a> { v: &'a View<'a>, w: f32, last: String, /** Where the message that is laid out can be gone back to. */ again: Option<(usize, usize, usize)> }
impl<'a> Page<'a> {
    fn head(&self, o: &Value, fallback: &str, used: &Value) -> Head {
        let a = self.v.agents; let id = o["harness"].as_str().unwrap_or(fallback); let name = a.name(id).to_owned(); let mut model = st(o, "model"); if model.is_empty() || model == "default" { model = used.as_str().unwrap_or(""); }
        let effort = a.effort_of(id, model, st(o, "effort")); let model = if model.is_empty() || model == "default" { String::new() } else { clean(model, true) };
        Head { key: format!("{name}|{model}|{effort}"), meta: [model.as_str(), effort.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · "), name, id: id.into() }
    }
    /// Lines at both sides of something in the middle. How wide it is; what draws it from a place on.
    fn ruled(&self, l: &mut Lay, h: f32, wide: f32, gap: f32) -> f32 { let k = l.k; let side = ((self.w - wide) / 2.0 - gap * k).max(8.0 * k); let y = (l.y + h * k / 2.0) as i32; let one = l.z(1.0).max(1); l.p.ops.push(Op::Fill(Rect::new(0, y, side as i32, one), l.t.line)); l.p.ops.push(Op::Fill(Rect::new((self.w - side) as i32, y, side as i32, one), l.t.line)); side + gap * k }
    fn logo(&self, l: &mut Lay, x: f32, y: f32, id: &str, size: f32) { let c = self.v.agents.ink(id, l.t.fg); let bin = self.v.agents.bin(id).to_owned(); let n = l.z(size); l.p.ops.push(Op::Logo(x.round() as i32, y.round() as i32, n, bin, c)); }
    fn header(&mut self, l: &mut Lay, h: Head, from: &[Head], at: i64) {
        let k = l.k; l.y += 8.0 * k; let y = l.y; let (n, m) = (l.width(&h.name, MEDIUM, 12.0 * k), h.meta.chars().count() as f32 * 6.6 * k); let base = l.base(y, 18.0, 12.0, false); let c = l.t.muted; let dim = l.t.dim;
        let chip = |me: &Page, l: &mut Lay, mut x: f32, h: &Head, n: f32, m: f32| { me.logo(l, x, y + 2.0 * k, &h.id, 14.0); x += 20.0 * k; l.say(x, base, &h.name, MEDIUM, 12.0, c); x += n + 6.0 * k; if m > 0.0 { l.mono(x, base, m + 2.0, &h.meta, 11.0, dim); x += m + 6.0 * k; } x };
        let own = 20.0 * k + n + if m > 0.0 { m + 6.0 * k } else { 0.0 };
        let cut = |s: &str| s.rfind('|').map_or(0, |i| i + 1);
        if from.is_empty() && !self.last.is_empty() && self.last[..cut(&self.last)] == h.key[..cut(&h.key)] {
            // Only the level is another.
            let or = |s: &str| if s.is_empty() { "Default".to_owned() } else { s.to_owned() }; let (a, b) = (or(&self.last[cut(&self.last)..]), or(&h.key[cut(&h.key)..])); let (wa, wb) = (l.width(&a, MEDIUM, 12.0 * k), l.width(&b, MEDIUM, 12.0 * k));
            let x = self.ruled(l, 18.0, wa + wb + 24.0 * k, 12.0); l.say(x, base, &a, MEDIUM, 12.0, c); l.icon(x + wa + 6.0 * k, y + 9.0 * k, "arrow-right", 12.0, dim); l.say(x + wa + 24.0 * k, base, &b, MEDIUM, 12.0, c);
        } else if from.is_empty() { let x = self.ruled(l, 18.0, own, 12.0); chip(self, l, x, &h, n, m); }
        else {
            // Who handed over, and to whom.
            let sizes: Vec<(f32, f32)> = from.iter().map(|f| (l.width(&f.name, MEDIUM, 12.0 * k), f.meta.chars().count() as f32 * 6.6 * k)).collect();
            let left = if from.len() > 1 { from.len() as f32 * 20.0 * k - 6.0 * k } else { 20.0 * k + sizes[0].0 + if sizes[0].1 > 0.0 { sizes[0].1 + 6.0 * k } else { 0.0 } };
            let mut x = self.ruled(l, 18.0, left + 26.0 * k + own, 12.0); if from.len() > 1 { for f in from { self.logo(l, x, y + 2.0 * k, &f.id, 14.0); let r = Rect::new(x as i32, y as i32, l.z(16.0), l.z(18.0)); l.p.tips.push((r, if f.meta.is_empty() { f.name.clone() } else { format!("{} · {}", f.name, f.meta) })); x += 20.0 * k; } x -= 6.0 * k; } else { x = chip(self, l, x, &from[0], sizes[0].0, sizes[0].1) - 6.0 * k; }
            l.icon(x + 6.0 * k, y + 9.0 * k, "arrow-right", 13.0, dim); chip(self, l, x + 26.0 * k, &h, n, m);
        }
        if at > 0 { let (d, t) = crate::web::when(at); let r = Rect::new((self.w * 0.3) as i32, y as i32, (self.w * 0.4) as i32, l.z(18.0)); l.p.tips.push((r, format!("{d}, {t}"))); }
        l.y = y + 22.0 * k; self.last = h.key;
    }
    /// A line in the middle that says what happened.
    fn status(&self, l: &mut Lay, ic: &str, c: Option<Rgb>, title: &str, more: &str, spin: bool) { let ruled = ic == "archive";
        let k = l.k; l.y += 8.0 * k; let y = l.y; let tw = l.width(title, MEDIUM, 12.0 * k); let room = if ruled { self.w * 0.8 - tw } else { self.w - tw - 26.0 * k }; let more = flow::cut(l.f, more, REGULAR, 12.0 * k, room); let mw = if more.is_empty() { 0.0 } else { l.width(&more, REGULAR, 12.0 * k) + 6.0 * k };
        let x = if ruled { self.ruled(l, 16.8, 20.0 * k + tw + mw, 12.0) } else { 0.0 }; let base = l.base(y, 16.8, 12.0, false); let c = c.unwrap_or(l.t.muted);
        if spin { l.p.ops.push(Op::Spin(x + 7.0 * k, y + 8.4 * k, 5.0 * k, c)); l.p.moves = true; } else if ic == "play" { let c = flow::success(l.t); l.p.ops.push(Op::Icon(x + 7.0 * k, y + 8.4 * k, flow::PLAY, 14.0 * k, c)); } else { l.icon(x, y + 8.4 * k, ic, 14.0, c); } l.say(x + 20.0 * k, base, title, MEDIUM, 12.0, l.t.muted); if !more.is_empty() { l.say(x + 26.0 * k + tw, base, &more, REGULAR, 12.0, l.t.dim); }
        l.y = y + 24.8 * k;
    }
    /// "Sign in to …" under an error that this mends.
    fn signs(&self, l: &mut Lay, (h, name): (&str, &str)) {
        let k = l.k; let t = format!("Sign in to {}", crate::login::call(h, name)); let n = l.width(&t, REGULAR, 12.0 * k); let r = Rect::new((22.0 * k) as i32, l.y as i32, (n + 38.0 * k) as i32, l.z(32.0)); let base = l.base(l.y, 32.0, 12.0, false); let y = l.y;
        l.over(r, |l, hot| { if hot { l.p.ops.push(Op::Round(r, 16.0 * k, l.t.hover)); } l.p.ops.push(Op::Frame(r, 16.0 * k, l.t.border)); l.icon(31.0 * k, y + 16.0 * k, "sign-in", 14.0, l.t.muted); l.say(51.0 * k, base, &t, REGULAR, 12.0, l.t.fg); }); l.p.hits.push((r, Do::Act("signin", h.into()))); l.y = y + 32.0 * k;
    }
    fn context(&self, l: &mut Lay, x: &Line) {
        let k = l.k; l.y += 8.0 * k; let y = l.y; let (fg, m, d, line) = (l.t.fg, l.t.muted, l.t.dim, l.t.border); let tw = l.width(x.text, MEDIUM, 12.0 * k); let mw = if x.more.is_empty() { 0.0 } else { l.width(x.more, REGULAR, 12.0 * k) + 6.0 * k }; let drop = l.width("Discard", MEDIUM, 11.5 * k) + 18.0 * k; let dw = if x.waits { drop + 10.0 * k } else { 0.0 }; let mut used = 20.0 * k + tw + 14.0 * k + mw + dw;
        // Too narrow for all of it: the button is worth more than the words. (Something else than the original does, which cuts the button off.)
        let mw = if used + 68.0 * k > self.w { used -= mw; 0.0 } else { mw };
        let name = flow::cut(l.f, &x.title, MEDIUM, 12.0 * k, (232.0 * k).min(self.w - used - 48.0 * k).max(20.0 * k)); let nw = l.width(&name, MEDIUM, 12.0 * k); let at = self.ruled(l, 22.0, used + nw, 12.0); let b = l.base(y, 22.0, 12.0, false); let c = if x.icon == "check-circle" { flow::success(l.t) } else { m }; l.icon(at, y + 11.0 * k, x.icon, 14.0, c); l.say(at + 20.0 * k, b, x.text, MEDIUM, 12.0, m);
        let n0 = at + 30.0 * k + tw; let r = Rect::new((n0 - 4.0 * k) as i32, y as i32, (nw + 8.0 * k) as i32, l.z(22.0)); if x.key.is_empty() { l.say(n0, b, &name, MEDIUM, 12.0, m); } else { l.over(r, |l, hot| { if hot { l.p.ops.push(Op::Round(r, 6.0 * k, l.t.hover)); } l.say(n0, b, &name, MEDIUM, 12.0, fg); }); l.p.hits.push((r, Do::Thread(x.key.clone()))); } l.p.tips.push((r, x.title.clone())); let mut e = n0 + nw + 10.0 * k; if mw > 0.0 { l.say(e, b, x.more, REGULAR, 12.0, d); e += mw; }
        if x.waits { let r = Rect::new((e + 4.0 * k) as i32, y as i32, drop as i32, l.z(22.0)); let b = l.base(y, 22.0, 11.5, false); let red = l.t.error; let back = mix(l.t.bg, red, 0.14); l.over(r, |l, hot| { if hot { l.p.ops.push(Op::Round(r, 10.0 * k, back)); } l.p.ops.push(Op::Frame(r, 10.0 * k, if hot { red } else { line })); l.say(r.x as f32 + 9.0 * k, b, "Discard", MEDIUM, 11.5, if hot { red } else { m }); }); l.p.hits.push((r, Do::Act("edge", "discard".into()))); l.p.tips.push((r, "Don't include this side chat".into())); }
        l.y = y + 30.0 * k;
    }
    fn look(&self, l: &Lay, c: Rgb) -> Look { let _ = l; Look { size: 13.0, lh: 20.8, weight: REGULAR, c, sent: false } }
    /// The buttons and the time under a message, while the mouse is on it.
    fn actions(&self, l: &mut Lay, zone: Rect, left: bool, at: i64, copy: &str, fork: Option<(usize, usize)>, agent: &str) {
        let k = l.k; l.y += 4.0 * k; let y = l.y as i32; let t = clock(at); let tw = l.width(&t, REGULAR, 11.0 * k); let n = l.z(24.0); let mut x = if left { 0 } else { (self.w - tw - 5.5 * k) as i32 - n };
        if let Some((s, i, j)) = self.again.filter(|_| !left) { l.tool(zone, Rect::new(x - n, y, n, n), "pencil-simple", 13.0, "Edit from here", Do::Act("again", format!("{s},{i},{j}"))); }
        l.tool(zone, Rect::new(x, y, n, n), "copy", 13.0, "Copy message", Do::Copy(copy.into())); x += n;
        if let Some((s, i)) = fork { l.tool(zone, Rect::new(x, y, n, n), "git-fork", 13.0, "Fork from here", Do::Fork(s, i)); x += n; l.tool(zone, Rect::new(x, y, n, n), "reply", 13.0, "Reply", Do::Reply(l.p.as_shown().unwrap_or(copy).chars().take(4000).collect::<String>().into(), agent.into())); x += n;
            l.tool(zone, Rect::new(x, y, n, n), "speaker-high", 13.0, "Read aloud", Do::Act("speak", copy.into())); x += n;
            let from = crate::sources::all(&md::reply(copy)); if !from.is_empty() {
                // The first three sites, one over the other.
                x += l.z(2.0); let i = from.len().min(3) as i32; let (disc, step) = (l.z(16.0), l.z(11.0)); let lw = l.width("Sources", MEDIUM, 11.5 * k).ceil() as i32; let b = Rect::new(x, y, l.z(20.0) + disc + (i - 1) * step + lw, n); let base = l.base(l.y, 24.0, 11.5, false); let (bg, hover, fg, dim, muted) = (l.t.bg, l.t.hover, l.t.fg, l.t.dim, l.t.muted); let _ = muted;
                let ops = |c: u32, on: bool| { let mut o = vec![]; if on { o.push(Op::Round(b, 10.0 * k, hover)); } for (n, s) in from.iter().take(3).enumerate() { let r = Rect::new(b.x + l.z(6.0) + n as i32 * step, b.y + l.z(4.0), disc, disc); o.push(Op::Round(r, disc as f32 / 2.0, bg)); if let Some(s) = crate::sources::site(&s.0) { o.push(Op::Logo(r.x + l.z(2.0), r.y + l.z(2.0), l.z(12.0), s, c)); } } o.push(Op::Text { x: (b.x + l.z(12.0) + disc + (i - 1) * step) as f32, base, t: "Sources".into(), weight: MEDIUM, size: 11.5 * k, c, whole: 0, at: NONE }); o };
                let op = Op::Over(zone, vec![Op::Over(b, ops(fg, true), ops(dim, false))], vec![]); l.p.ops.push(op); l.p.hits.push((b, Do::Act("sources", crate::sources::packed(&from)))); l.p.tips.push((b, "Sources".into())); x += b.w;
            }
        }
        let base = l.base(l.y, 24.0, 11.0, false); let w = tw; let (dim, size) = (l.t.dim, 11.0 * k); let _ = w; l.p.ops.push(Op::Over(zone, vec![Op::Text { x: x as f32 + 5.5 * k, base, t: t.into(), weight: REGULAR, size, c: dim, at: NONE, whole: 0 }], vec![])); l.y += 24.0 * k;
    }
    fn prompt(&self, l: &mut Lay, text: &str, images: &Value, kind: &str, at: i64, faint: bool) {
        l.p.asks = true; l.p.at = at; let k = l.k; let mark = at != 0 && at == self.v.gone_to; let paper = if mark { mix(mix(l.t.bg, l.t.fg, 0.06), l.t.accent, 0.14) } else { mix(l.t.bg, l.t.fg, if faint { 0.06 } else { 0.09 }) }; let y0 = l.y; let from = l.p.ops.len(); let (b, mut pics, replies) = sent(text, crate::theme::dark(l.t.bg), self.v.cwd); let given: Vec<String> = images.as_array().into_iter().flatten().filter_map(|i| Some(i.as_str()?.to_owned())).collect(); if !given.is_empty() { if given.len() == pics.len() { for (p, g) in pics.iter().zip(&given).filter(|x| x.0 != x.1) { l.pics.same.insert(p.as_str().into(), g.as_str().into()); } } pics = given; } let mut seen = HashSet::new(); pics.retain(|p| seen.insert(p.clone()));
        if !kind.is_empty() { let w = l.width(kind, REGULAR, 11.0 * k); let base = l.base(l.y, 15.4, 11.0, false); l.say(self.w - w, base, kind, REGULAR, 11.0, l.t.dim); l.y += 19.4 * k; }
        if !pics.is_empty() {
            let (n, gap) = (l.z(64.0), l.z(6.0)); let per = (((self.w * 0.85) as i32 + gap) / (n + gap)).max(1) as usize;
            for row in pics.chunks(per) { let mut x = self.w as i32 - row.len() as i32 * (n + gap) + gap; for p in row { let src: Rc<str> = p.as_str().into(); if !l.pics.all.contains_key(&src) && !l.pics.want.contains(&src) { l.pics.want.push(src.clone()); } let r = Rect::new(x, l.y as i32, n, n); l.p.ops.push(Op::Pic(r, 26.0 * k, true, src.clone())); l.p.hits.push((r, Do::Pic(src))); x += n + gap; } l.y += (n + gap) as f32; }
            l.y += 4.0 * k - gap as f32;
        }
        if !b.is_empty() || !replies.is_empty() {
            let y = l.y; let room = self.w * 0.85 - 28.0 * k; let cards = replies.iter().map(|q| flow::replied_wide(l.f, q, k)).fold(0f32, f32::max); let mut look = self.look(l, l.t.fg); look.sent = true; let mut n = Lay::new(l.f, l.t, k, l.pics); n.blocks(&b, 0.0, room, look, &format!("m{at}"), &|_| false); let p = n.done();
            // As wide as what it says.
            let mut wide = wide_of(l.f, l.t, k, &p);
            let mut p = p; let answer = crate::blocks::answer(l.t); if p.ops.iter().any(|o| matches!(o, Op::Round(_, _, c) if *c == answer)) { wide += 9.0 * k; } let wide = wide.max(cards).min(room).ceil(); for o in &mut p.ops { match o { Op::Fill(r, _) if r.h <= 2 => r.w = r.w.min(wide as i32 - r.x), Op::Round(r, _, c) if *c == answer => r.w = wide as i32 - r.x, _ => {} } } let x = self.w - wide - 14.0 * k; let r = Rect::new((x - 14.0 * k) as i32, y as i32, (wide + 28.0 * k).ceil() as i32, p.h + l.z(20.0)); l.p.ops.push(Op::Round(r, 26.0 * k, paper)); l.y = y + 10.0 * k; let at = l.p.ops.len(); for q in &replies { l.replied(q, x, wide); } let high = l.y - y - 10.0 * k; if let Op::Round(b, ..) = &mut l.p.ops[at - 1] { b.h += high as i32; } let r = Rect { h: r.h + high as i32, ..r }; if mark { l.p.ops.push(Op::Frame(r, 26.0 * k, mix(paper, l.t.accent, 0.55))); } let from = (l.p.ops.len(), l.p.text.len()); l.take(p, x as i32); l.p.said.push(flow::Said { ops: (from.0, l.p.ops.len()), text: (from.1, l.p.text.len()), mine: true }); l.y = (r.y + r.h) as f32;
        }
        l.p.asked = (y0 as i32, l.y as i32); let _ = from; let zone = Rect::new(0, y0 as i32, self.w as i32, (l.y - y0 + 28.0 * k) as i32); self.actions(l, zone, false, at, said(text).trim(), None, "");
    }
    fn reply(&self, l: &mut Lay, m: &Value, key: &str, bad: bool, w: f32) {
        let k = l.k; let text = st(m, "text"); let text = if bad { text.trim_start().trim_start_matches(['⚠', '\u{fe0f}']).trim_start() } else { text }; let b = md::reply(text); let c = if bad { l.t.error } else { l.t.fg }; let look = self.look(l, c); let open = self.v.open; let from = (l.p.ops.len(), l.p.text.len());
        if bad { l.icon(0.0, l.y + 10.4 * k, "warning-circle", 14.0, c); } let x = if bad { 22.0 * k } else { 0.0 }; l.blocks(&b, x, w - x, look, key, &|k| open.contains(k)); l.p.said.push(flow::Said { ops: (from.0, l.p.ops.len()), text: (from.1, l.p.text.len()), mine: false });
    }
    /// A row that folds: an icon, words, and what is under it when it's open. Muted; clear with the mouse on it.
    #[allow(clippy::too_many_arguments)]
    fn row(&self, l: &mut Lay, x: f32, w: f32, h: f32, key: &str, open: bool, ic: &str, f: impl Fn(&mut Lay, f32, i32, f32, Rgb)) {
        let k = l.k; let y = l.y; let zone = Rect::new(x as i32, y as i32, w as i32, (h * k) as i32); let caret = if open { "caret-down" } else { "caret-right" };
        l.over(zone, |l, hot| { let c = if hot { l.t.fg } else { l.t.muted }; l.icon(x, y + h * k / 2.0, ic, 14.0, c); let base = l.base(y, h, 12.5, false); f(l, x + 22.0 * k, base, x + w - 22.0 * k, c); l.icon(x + w - 14.0 * k, y + h * k / 2.0, caret, 14.0, if hot { l.t.fg } else { l.t.dim }); });
        l.p.hits.push((zone, Do::Fold(key.into()))); l.y = y + h * k;
    }
    fn thought(&self, l: &mut Lay, m: &Value, key: &str, w: f32) {
        let open = self.v.shows(key, 1); let k = l.k; let text = st(m, "text"); let peek: String = one_line(text).chars().take(140).collect();
        self.row(l, 0.0, w, 28.0, key, open, "brain", |l, x, base, end, c| { let n = l.say(x, base, "Thought", MEDIUM, 12.5, c); if !open { let d = l.t.dim; l.fit(x + n + 8.0 * k, base, end - x - n - 8.0 * k, &peek, REGULAR, 12.5, d); } });
        if open { l.y += 2.0 * k; let look = self.look(l, l.t.muted); let o = self.v.open; l.blocks(&md::parse(text), 22.0 * k, w - 22.0 * k, look, key, &|k| o.contains(k)); l.y += 8.0 * k; }
    }
    fn asked(&self, l: &mut Lay, m: &Value, key: &str, w: f32) {
        for (n, q) in m["qa"].as_array().into_iter().flatten().enumerate() {
            if n > 0 { l.y += 2.0 * l.k; } let key = format!("{key}:q{n}"); let open = self.v.open.contains(&key); let k = l.k; let t = one_line(st(q, "question"));
            self.row(l, 0.0, w, 28.0, &key, open, "chat-circle-dots", |l, x, base, end, c| { l.fit(x, base, end - x, &t, REGULAR, 12.5, c); });
            if open { l.y += 2.0 * k; match q["answer"].as_str() { Some(a) => { l.icon(22.0 * k, l.y + 10.4 * k, "arrow-bend-down-right", 14.0, l.t.dim); let look = self.look(l, l.t.fg); l.rich(&[Span { text: a.into(), style: Style::default() }], 44.0 * k, w - 44.0 * k, look); } None => { let base = l.base(l.y, 20.8, 12.5, false); l.say(22.0 * k, base, "Not answered", REGULAR, 12.5, l.t.dim); l.y += 20.8 * k; } } l.y += 8.0 * k; }
        }
    }
    /// Calls that came one after another: what they were in a line, opening to each.
    fn tools(&self, l: &mut Lay, run: &[(&Value, usize)], key: &str, done: bool, changed: Option<&[Value]>, w: f32) {
        let k = l.k; let shown: Vec<(String, String)> = run.iter().map(|x| shown_tool(x.0)).collect(); let commands = shown.iter().filter(|s| is_shell(&s.0)).count(); let other = run.len() - commands; let failed = run.iter().filter(|x| yes(&x.0["error"])).count();
        let files: HashSet<&str> = match changed { Some(c) => c.iter().filter_map(|f| f["path"].as_str()).collect(), None => run.iter().flat_map(|x| x.0["files"].as_array().into_iter().flatten()).filter_map(|f| f["path"].as_str()).collect() }; let s = |n: usize| if n == 1 { "" } else { "s" };
        let mut l1 = vec![]; if commands > 0 { l1.push(format!("Ran {commands} command{}", s(commands))); } if other > 0 { l1.push(format!("{} {other} tool{}", if commands > 0 { "used" } else { "Used" }, s(other))); } if !files.is_empty() { l1.push(format!("changed {} file{}", files.len(), s(files.len()))); } if failed > 0 { l1.push(format!("{failed} failed")); }
        let label = l1.join(" and "); let last = shown.last().unwrap(); let now = one_line(&format!("{} {}", last.0, last.1)); let open = self.v.shows(key, 2); let more = if !done && run.len() > 1 { format!("+{}", run.len() - 1) } else { String::new() };
        let y = l.y; self.row(l, 0.0, w, 28.0, key, open, if done { "hammer" } else { tool_icon(&last.0) }, |l, x, base, end, c| {
            let mut end = end; if failed > 0 { l.icon(end - 14.0 * k, y + 14.0 * k, "warning-circle", 14.0, l.t.error); end -= 22.0 * k; } let hot = c == l.t.fg;
            if hot && !more.is_empty() { let n = l.width(&more, REGULAR, 11.0 * k); l.say(end - n, base, &more, REGULAR, 11.0, l.t.dim); end -= n + 8.0 * k; }
            if done { l.fit(x, base, end - x, &label, REGULAR, 12.5, c); } else { let t = flow::cut(l.f, &now, MEDIUM, 12.5 * k, end - x); l.shine(x, base, &t, MEDIUM, 12.5); }
        });
        if !open { return; }
        l.y += 2.0 * k; let most = (360.0f32).min(self.v.high as f32 / k * 0.5); let iw = w - 6.0 * k; let line = mix(l.t.bg, l.t.fg, 0.22);
        l.boxed(&format!("{key}|list"), 0.0, w, Some(most), false, |l| {
            for (n, (x, _)) in run.iter().enumerate() {
                if n > 0 { l.y += 2.0 * k; } let top = l.y; let key = format!("{key}:{n}"); let open = self.v.shows(&key, 2); let (name, sum) = &shown[n];
                let zone = Rect::new(l.z(24.0), top as i32, (iw - 24.0 * k) as i32, l.z(24.0)); let bad = yes(&x["error"]); let bg = &x["bg"]; let when = ms(&x["ts"]); let state = self.bg(bg, when);
                l.over(zone, |l, hot| {
                    let c = if hot { l.t.fg } else { l.t.muted }; let dim = l.t.dim; let cy = top + 12.0 * k; l.icon(24.0 * k, cy, tool_icon(name), 14.0, dim); let base = l.base(top, 24.0, 12.0, false); let nw = l.say(46.0 * k, base, name, MEDIUM, 12.0, c); l.icon(iw - 11.0 * k, cy, if open { "caret-down" } else { "caret-right" }, 11.0, c);
                    let mut end = iw - 19.0 * k; if bad { l.icon(end - 14.0 * k, cy, "warning-circle", 14.0, l.t.error); end -= 22.0 * k; }
                    match state { "" => {} "running" => { l.p.ops.push(Op::Spin(end - 7.0 * k, cy, 5.0 * k, dim)); l.p.moves = true; end -= 22.0 * k; } s => { let c = match s { "failed" => l.t.error, "stopped" => dim, _ => flow::success(l.t) }; l.icon(end - 14.0 * k, cy, match s { "failed" => "warning-circle", "stopped" => "stop-circle", _ => "check-circle" }, 14.0, c); end -= 22.0 * k; } }
                    if hot && when > 0 { let t = clock(when); let n = l.width(&t, REGULAR, 11.5 * k); l.say(end - n, base, &t, REGULAR, 11.5, dim); end -= n + 8.0 * k; }
                    let sx = 46.0 * k + nw + 8.0 * k; let b = l.base(top, 24.0, 11.5, true); l.mono(sx, b, end - sx, &one_line(sum), 11.5, dim);
                });
                if !state.is_empty() { l.p.tips.push((Rect::new((iw - (if bad { 57.0 } else { 35.0 }) * k) as i32, zone.y, l.z(18.0), zone.h), match state { "running" => "Running in the background", "failed" => "Failed in the background", "stopped" => "Stopped", _ => "Finished in the background" }.into())); }
                l.p.hits.push((zone, Do::Fold(key.clone()))); l.y = top + 24.0 * k; if open { self.detail(l, x, &key, iw); }
                // The branch from the row above.
                let (tx, ty) = (7.5 * k, top - 2.0 * k); let mut p = vec![(tx, ty)]; let r = 10.0 * k; let cy = ty + 15.0 * k; for i in 0..=5 { let a = i as f32 / 5.0 * 1.5708; p.push((tx + r - r * a.cos(), cy - r + r * a.sin())); } p.push((tx + 12.0 * k, cy)); l.p.ops.push(Op::Path(p, k.max(1.0), line));
                if n + 1 < run.len() { let r = Rect::new((7.0 * k) as i32, ty as i32, l.z(1.0).max(1), (l.y - ty + 2.0 * k) as i32); l.p.ops.push(Op::Fill(r, line)); }
            }
            0.0
        });
        if let Some(b) = l.last_box() { b.fade = true; }
    }
    /// What still runs of the agent's commands: for how long and, opened, each with its latest output.
    fn left(&self, l: &mut Lay, run: &[&Value], took: &str, open: bool, w: f32) {
        let k = l.k; l.y += 4.0 * k; let y0 = l.y; let (fg, m, d, bg, line) = (l.t.fg, l.t.muted, l.t.dim, l.t.bg, l.t.line); let back = mix(bg, fg, 0.03); let one = (run.len() == 1).then(|| &run[0]["bg"]);
        let mut kid = Lay::new(l.f, l.t, k, l.pics); let head = Rect::new(0, 0, w as i32, kid.z(36.0));
        kid.over(head, |l, hot| {
            if hot { l.p.ops.push(Op::Round(head.inset(k.round() as i32), 15.0 * k, l.t.hover)); } l.p.ops.push(Op::Spin(19.0 * k, 18.0 * k, 5.0 * k, m)); let b = l.base(0.0, 36.0, 12.5, false); let x = 34.0 * k + l.say(34.0 * k, b, "Running in the background", MEDIUM, 12.5, fg) + 8.0 * k;
            let mut end = w - 13.0 * k; l.icon(end - 13.0 * k, 18.0 * k, if open { "caret-down" } else { "caret-right" }, 13.0, d); end -= 21.0 * k; let n = l.width(took, REGULAR, 11.5 * k); let tb = l.base(0.0, 36.0, 11.5, false); l.say(end - n, tb, took, REGULAR, 11.5, d); end -= n + 8.0 * k;
            if let Some(o) = one { let t = one_line(&crate::veil::work(if yes(&o["description"]) { st(o, "description") } else { st(o, "command") })); let b = l.base(0.0, 36.0, 12.0, true); l.mono(x, b, end - x, &t, 12.0, m); } else { l.fit(x, b, end - x, &format!("{} commands", run.len()), REGULAR, 12.5, m); }
        });
        kid.p.moves = true; kid.p.hits.push((head, Do::Fold("bg-now".into()))); kid.y = 36.0 * k;
        if open {
            kid.p.ops.push(Op::Fill(Rect::new(0, kid.y as i32, w as i32, kid.z(1.0).max(1)), line)); kid.y += 7.0 * k; let (x, iw) = (13.0 * k, w - 26.0 * k);
            for (i, t) in run.iter().enumerate() {
                let t = &t["bg"]; if i > 0 { kid.y += 12.0 * k; }
                if yes(&t["description"]) { let b = kid.base(kid.y, 18.0, 12.0, false); kid.fit(x, b, iw, &one_line(st(t, "description")), MEDIUM, 12.0, m); kid.y += 24.0 * k; }
                let mut code = |l: &mut Lay, key: String, text: &str, most: Option<f32>, wrap: bool| { let at = l.p.ops.len(); let r = l.boxed(&key, x, iw, most, false, |l| { l.y += 7.0 * k; let n = l.lines(&[(text.to_owned(), Tone::Plain)], 9.0 * k, if wrap { iw - 18.0 * k } else { 0.0 }, 12.0, 18.0, fg, wrap); l.y += 7.0 * k; if wrap { 0.0 } else { n + 18.0 * k } }); l.p.ops.insert(at, Op::Round(r, 10.0 * k, line)); l.p.ops.insert(at + 1, Op::Round(r.inset(k.round().max(1.0) as i32), 9.0 * k, bg)); };
                code(&mut kid, format!("bg:{i}|in"), &crate::veil::work(st(t, "command")), None, true); kid.y += 6.0 * k; let tail = tidy(st(t, "tail")); let tail = tail.trim_end();
                if tail.trim().is_empty() { let b = kid.base(kid.y, 18.0, 12.0, false); kid.say(x, b, "No output yet", REGULAR, 12.0, d); kid.y += 18.0 * k; } else { code(&mut kid, format!("bg:{i}|out"), &crate::veil::work(tail), Some(220.0), false); }
            }
            kid.y += 13.0 * k;
        }
        let part = kid.done(); let r = Rect::new(0, y0 as i32, w as i32, part.h); l.p.ops.push(Op::Round(r, 16.0 * k, line)); l.p.ops.push(Op::Round(r.inset(k.round().max(1.0) as i32), 15.0 * k, back)); l.take(part, 0); l.y += 4.0 * k;
    }
    /// A command left running: how it is. Its agent gone, it is too.
    fn bg(&self, b: &Value, at: i64) -> &'static str { match st(b, "status") { "" => "", "running" => if self.v.runs(b, at) { "running" } else { "stopped" }, "failed" => "failed", "stopped" => "stopped", _ => "completed" } }
    fn detail(&self, l: &mut Lay, x: &Value, key: &str, iw: f32) {
        let k = l.k; let (left, w) = (46.0 * k, iw - 46.0 * k);
        if let Some(p) = tool_pic(x) { l.y += 4.0 * k; let p: Rc<str> = self.path(&p).into(); l.image(&p, left, w, 240.0); l.y += 8.0 * k; return; }
        let files: Vec<&Value> = x["files"].as_array().into_iter().flatten().filter(|f| yes(&f["patch"])).collect();
        if !files.is_empty() { for (n, f) in files.iter().enumerate() { l.y += 4.0 * k; let p = st(f, "path"); let base = l.base(l.y, 18.0, 12.0, true); l.mono(left + 8.0 * k, base, w - 16.0 * k, &crate::veil::work(p), 12.0, l.t.muted); l.y += 22.0 * k; self.diff(l, &[&crate::veil::work(st(f, "patch"))], p, left, w, &format!("{key}|d{n}")); l.y += 8.0 * k; } return; }
        let name = st(x, "name"); let sh = is_shell(name) || name.to_lowercase().ends_with("execute"); let d = &*crate::veil::work(if yes(&x["detail"]) { st(x, "detail") } else { st(x, "summary") }); let t = if sh { crate::hl::shell(d) } else if d.trim_start().starts_with(['{', '[']) { crate::hl::json(d) } else { vec![(d.to_owned(), Tone::Plain)] }; let fg = l.t.fg;
        l.y += 2.0 * k; l.boxed(&format!("{key}|in"), left, w, Some(240.0), false, |l| { l.y += 10.0 * k; l.lines(&t, 12.0 * k, w - 24.0 * k, 11.5, 17.25, fg, true); l.y += 10.0 * k; 0.0 }); l.y += 6.0 * k;
        if sh && !x["output"].is_null() { let o = st(x, "output"); let o = if o.is_empty() { "No output" } else { o }; l.boxed(&format!("{key}|out"), left, w, Some(180.0), true, |l| { l.y += 8.0 * k; let n = l.lines(&[(crate::veil::work(&tidy(o)).into_owned(), Tone::Plain)], 12.0 * k, 0.0, 11.5, 17.25, fg, false); l.y += 8.0 * k; n + 24.0 * k }); l.y += 8.0 * k; }
    }
    fn path(&self, p: &str) -> String { if p.starts_with(['/', '~']) || p.as_bytes().get(1) == Some(&b':') || p.contains("://") || self.v.cwd.is_empty() { p.into() } else { format!("{}/{p}", self.v.cwd.trim_end_matches(['/', '\\'])) } }
    fn diff(&self, l: &mut Lay, patches: &[&str], path: &str, x: f32, w: f32, key: &str) { diff(l, patches, path, x, w, Some(240.0), key); }
    fn sub_state(&self, a: &Value, done: bool) -> &'static str { match st(a, "status") { "running" => if done && !yes(&a["harness"]) { "stopped" } else { "running" }, "completed" => "done", "stopped" => "stopped", _ => "failed" } }
    fn avatar(&self, l: &mut Lay, x: f32, cy: f32, state: &str, id: &str) {
        let k = l.k; self.logo(l, x + 2.0 * k, cy - 10.0 * k, id, 20.0); let (bx, by) = (x + 21.0 * k, cy + 9.0 * k); let c = match state { "done" => flow::success(l.t), "failed" => l.t.error, _ => l.t.muted }; let r = Rect::new((bx - 7.0 * k) as i32, (by - 7.0 * k) as i32, l.z(14.0), l.z(14.0)); l.p.ops.push(Op::Round(r, -1.0, l.t.bg));
        if state == "running" { l.p.ops.push(Op::Spin(bx, by, 4.5 * k, c)); l.p.moves = true; } else { l.p.ops.push(Op::Icon(bx, by, icon(match state { "done" => "check-circle", "failed" => "warning-circle", _ => "stop-circle" }), 12.0 * k, c)); }
    }
    /// A helper the agent started: its task and how it goes; a click opens its own thread.
    fn helper(&self, l: &mut Lay, m: &Value, at: (usize, usize), seg: &Seg, x: f32, w: f32, done: bool) {
        let k = l.k; let a = &m["agent"]; let state = self.sub_state(a, done); let last = &a["last"]; let plain = |t: &str| one_line(&t.replace(['`', '*', '_', '#', '>'], "")); let or = |a: String, b: &str| if a.is_empty() { b.to_owned() } else { a };
        let more = match state { "running" => if last["role"] == "tool" { let s = shown_tool(last); format!("{} {}", s.0, s.1).trim().into() } else if last["role"] == "thinking" { "Thinking".into() } else { or(plain(st(last, "text")), "Starting") }, "stopped" => "Stopped".into(), s => or(or(plain(st(m, "output")), &if last["role"] == "assistant" { plain(st(last, "text")) } else { String::new() }), if s == "failed" { "Failed" } else { "Done" }) };
        let id = a["harness"].as_str().unwrap_or(st(&seg.meta, "harness")).to_owned(); let title = one_line(&or(st(a, "description").into(), "Subagent")); let y = l.y; let zone = Rect::new((x - 8.0 * k) as i32, y as i32, (w + 16.0 * k) as i32, l.z(44.0)); let can = yes(&a["sessionId"]) || !yes(&a["harness"]) && yes(&seg.meta["sessionId"]); let took = a["ms"].as_f64().map(|m| secs((m / 1000.0).round() as i64)).unwrap_or_default();
        l.over(zone, |l, hot| {
            if hot && can { l.p.ops.push(Op::Round(zone, 16.0 * k, l.t.hover)); } let cy = y + 22.0 * k; self.avatar(l, x, cy, state, &id); let mut end = x + w; if can { l.icon(end - 14.0 * k, cy, "caret-right", 14.0, if hot { l.t.fg } else { l.t.dim }); } end -= 24.0 * k;
            if !took.is_empty() { let n = l.width(&took, REGULAR, 11.5 * k); let b = l.base(y, 44.0, 11.5, false); l.say(end - n, b, &took, REGULAR, 11.5, l.t.dim); end -= n + 10.0 * k; }
            let tx = x + 34.0 * k; let b = l.base(y + 3.5 * k, 18.75, 12.5, false); l.fit(tx, b, end - tx, &title, MEDIUM, 12.5, l.t.fg); let b = l.base(y + 22.25 * k, 17.25, 11.5, false);
            if state == "running" { let t = flow::cut(l.f, &more, REGULAR, 11.5 * k, end - tx); l.shine(tx, b, &t, REGULAR, 11.5); } else { l.fit(tx, b, end - tx, &more, REGULAR, 11.5, if state == "failed" { l.t.error } else { l.t.dim }); }
        });
        if can { l.p.hits.push((zone, Do::Sub(at.0, at.1))); } l.y = y + 44.0 * k;
    }
    fn helpers(&self, l: &mut Lay, subs: &[(&Value, usize)], i: usize, w: f32, done: bool) {
        let seg = &self.v.segs[i]; if subs.len() == 1 { return self.helper(l, subs[0].0, (i, subs[0].1), seg, 0.0, w, done); }
        let k = l.k; let key = format!("{i}:{}:sub:group", subs[0].1); let open = self.v.shows(&key, 2); let n = |s: &str| subs.iter().filter(|x| self.sub_state(&x.0["agent"], done) == s).count(); let (run, bad, off) = (n("running"), n("failed"), n("stopped")); let say: Vec<String> = [(run, "working"), (n("done"), "done"), (bad, "failed"), (off, "stopped")].iter().filter(|x| x.0 > 0).map(|x| format!("{} {}", x.0, x.1)).collect(); let say = say.join(" · ");
        let y = l.y; let zone = Rect::new(-l.z(8.0), y as i32, w as i32 + l.z(16.0), l.z(44.0)); let state = if run > 0 { "running" } else if bad > 0 { "failed" } else if off > 0 { "stopped" } else { "done" }; let id = subs[0].0["agent"]["harness"].as_str().unwrap_or(st(&seg.meta, "harness")).to_owned(); let title = format!("{} {} subagents", if run > 0 { "Running" } else { "Ran" }, subs.len());
        l.over(zone, |l, hot| { if hot { l.p.ops.push(Op::Round(zone, 16.0 * k, l.t.hover)); } let cy = y + 22.0 * k; self.avatar(l, 0.0, cy, state, &id); l.icon(w - 14.0 * k, cy, if open { "caret-down" } else { "caret-right" }, 14.0, if hot { l.t.fg } else { l.t.dim }); let b = l.base(y + 3.5 * k, 18.75, 12.5, false); l.say(34.0 * k, b, &title, MEDIUM, 12.5, l.t.fg); let b = l.base(y + 22.25 * k, 17.25, 11.5, false); l.say(34.0 * k, b, &say, REGULAR, 11.5, l.t.dim); });
        l.p.hits.push((zone, Do::Fold(key))); l.y = y + 44.0 * k;
        if open { l.y += 4.0 * k; let top = l.y; let at = l.p.ops.len(); l.y += 5.0 * k; for s in subs { self.helper(l, s.0, (i, s.1), seg, 13.0 * k, w - 26.0 * k, done); } l.y += 5.0 * k; let r = Rect::new(0, top as i32, w as i32, (l.y - top) as i32); l.p.ops.insert(at, Op::Frame(r, 16.0 * k, l.t.line)); l.p.ops.insert(at, Op::Round(r, 16.0 * k, mix(l.t.bg, l.t.fg, 0.03))); l.y += 6.0 * k; }
    }
    /// What happened between a message and its reply, in order.
    #[allow(clippy::too_many_arguments)]
    fn steps(&self, l: &mut Lay, i: usize, list: &[(&Value, usize)], base: &str, done: bool, subs_done: bool, changed: Option<&[Value]>, w: f32) {
        let k = l.k; let total = list.iter().filter(|x| x.0["role"] == "tool" && !yes(&x.0["qa"]) && !yes(&x.0["agent"])).count(); let (mut run, mut subs): (Vec<(&Value, usize)>, Vec<(&Value, usize)>) = (vec![], vec![]); let first = l.y; let space = |l: &mut Lay| if l.y > first { l.y += 2.0 * k; };
        let flush = |l: &mut Lay, run: &mut Vec<(&Value, usize)>, subs: &mut Vec<(&Value, usize)>, done: bool| { if !run.is_empty() { space(l); self.tools(l, run, &format!("{base}:tools:{}", run[0].1), done, changed.filter(|_| run.len() == total), w); run.clear(); } if !subs.is_empty() { space(l); self.helpers(l, subs, i, w, subs_done); subs.clear(); } };
        for (m, j) in list {
            if m["role"] == "tool" {
                if yes(&m["qa"]) { if yes(&m["error"]) || m["qa"].as_array().is_some_and(|q| q.iter().any(|x| !x["answer"].is_null())) { flush(l, &mut run, &mut subs, true); space(l); self.asked(l, m, &format!("{i}:{j}"), w); } }
                else if yes(&m["agent"]) { if !run.is_empty() { flush(l, &mut run, &mut subs, true); } subs.push((m, *j)); } else { if !subs.is_empty() { flush(l, &mut run, &mut subs, true); } run.push((m, *j)); }
                continue;
            }
            flush(l, &mut run, &mut subs, true); space(l); if m["role"] == "thinking" { self.thought(l, m, &format!("{i}:{j}"), w); } else { self.reply(l, m, &format!("{i}:{j}"), false, w); }
        }
        flush(l, &mut run, &mut subs, done);
    }
    fn changes(&self, l: &mut Lay, files: &[Value], key: &str, undo: bool) {
        let mut all: Vec<(String, i64, i64, Vec<&str>)> = vec![]; for f in files { let p = st(f, "path"); let i = all.iter().position(|a| a.0 == p).unwrap_or_else(|| { all.push((p.into(), 0, 0, vec![])); all.len() - 1 }); all[i].1 += f["add"].as_i64().unwrap_or(0); all[i].2 += f["del"].as_i64().unwrap_or(0); all[i].3.push(st(f, "patch")); }
        if all.is_empty() { return; } let k = l.k; l.y += 25.0 * k; let top = l.y; let at = l.p.ops.len(); let open = self.v.open.contains(key); let (ok, bad) = (flow::success(l.t), l.t.error); let n = l.z(1.0).max(1) as f32; let head = Rect::new((4.0 * k + n) as i32, (top + 4.0 * k + n) as i32, (self.w - 8.0 * k - 2.0 * n) as i32, l.z(32.0)); let y = head.y as f32;
        let count = |l: &mut Lay, x: f32, base: i32, a: i64, d: i64| { let w = l.mono(x, base, 200.0 * k, &format!("+{a}"), 11.5, ok); x + w + 8.0 * k + l.mono(x + w + 8.0 * k, base, 200.0 * k, &format!("-{d}"), 11.5, bad) };
        let x = head.x as f32 + 8.0 * k; l.icon(x, y + 16.0 * k, if open { "caret-down" } else { "caret-right" }, 11.0, l.t.dim); let base = l.base(y, 32.0, 12.5, false); let label = format!("{} changed file{}", all.len(), if all.len() > 1 { "s" } else { "" }); let w = l.say(x + 19.0 * k, base, &label, MEDIUM, 12.5, l.t.fg); let b = l.base(y, 32.0, 11.5, true); count(l, x + 27.0 * k + w, b, all.iter().map(|a| a.1).sum(), all.iter().map(|a| a.2).sum());
        l.p.hits.push((head, Do::Fold(key.into()))); l.y = y + 32.0 * k; let dark = crate::theme::dark(l.t.bg);
        if open { for (n, (p, add, del, patches)) in all.iter().enumerate() {
            let y = l.y; let r = Rect::new(head.x, y as i32, head.w, l.z(30.0)); let sub = format!("{key}:{n}"); let cwd = self.v.cwd.trim_end_matches(['/', '\\']); let rel = p.strip_prefix(cwd).filter(|_| !cwd.is_empty()).and_then(|r| r.strip_prefix(['/', '\\'])).unwrap_or(p); let (ic, c) = flow::file_icon(p, dark);
            l.p.ops.push(Op::Over(r, vec![Op::Round(r, 10.0 * k, l.t.hover)], vec![])); l.icon(x, y + 15.0 * k, ic, 14.0, c); let b = l.base(y, 30.0, 11.5, true); let nw = ((add.to_string().len() + del.to_string().len() + 2) as f32 * 6.9 + 8.0) * k; let end = (head.x + head.w) as f32 - 8.0 * k; count(l, end - nw, b, *add, *del); let b = l.base(y, 30.0, 12.0, true); l.mono(x + 22.0 * k, b, end - nw - 8.0 * k - x - 22.0 * k, rel, 12.0, l.t.fg);
            l.p.hits.push((r, Do::Fold(sub.clone()))); l.p.tips.push((r, p.clone())); l.y = y + 30.0 * k; if self.v.open.contains(&sub) { l.y += 2.0 * k; self.diff(l, patches, p, head.x as f32 + 4.0 * k, head.w as f32 - 8.0 * k, &format!("{sub}|d")); l.y += 6.0 * k; }
        } }
        l.y += 4.0 * k + n; let r = Rect::new(0, top as i32, self.w as i32, (l.y - top) as i32); l.p.ops.insert(at, Op::Over(r, vec![Op::Round(head, 10.0 * k, l.t.hover)], vec![])); l.p.ops.insert(at, Op::Frame(r, 16.0 * k, l.t.line)); l.p.ops.insert(at, Op::Round(r, 16.0 * k, mix(l.t.bg, l.t.fg, 0.03)));
        let mut end = (r.x + r.w) as f32 - 9.0 * k; let mut btn = |l: &mut Lay, ic: &str, t: &str, act: Do| { let w = l.width(t, REGULAR, 12.0 * k) + 35.0 * k; let b = Rect::new((end - w) as i32, (top + 8.0 * k) as i32, w as i32, l.z(26.0)); let was = std::mem::take(&mut l.p.ops); l.over(b, |l, hot| { let c = if hot { l.t.fg } else { l.t.muted }; if hot { l.p.ops.push(Op::Round(b, 10.0 * k, mix(l.t.bg, l.t.fg, 0.16))); } l.icon(b.x as f32 + 8.0 * k, b.y as f32 + 13.0 * k, ic, 13.0, c); let base = l.base(b.y as f32, 26.0, 12.0, false); l.say(b.x as f32 + 27.0 * k, base, t, REGULAR, 12.0, c); }); let on = std::mem::replace(&mut l.p.ops, was); l.p.ops.push(Op::Over(r, on, vec![])); l.p.hits.push((b, act)); end -= w + 2.0 * k; };
        btn(l, "file-text", "Open diff", Do::Diff(key.into())); if undo { btn(l, "arrow-u-up-left", "Undo", Do::Undo(key.into())); } l.y += 6.0 * k;
    }
    fn event(&self, l: &mut Lay, m: &Value) {
        if m["kind"] == "compact" { return self.status(l, "archive", None, "Context compacted", "· earlier messages summarized", false); }
        let s = st(m, "status"); let what = if m["kind"] == "agent" { "Background subagent" } else { "Background command" }; let code = st(m, "text").split("exit code ").nth(1).map(|c| c.chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect::<String>()).filter(|c| c != "0" && !c.is_empty()); let name = if yes(&m["title"]) { st(m, "title") } else { st(m, "command") };
        let mut d = one_line(name); if let Some(c) = code { d = if d.is_empty() { format!("exit code {c}") } else { format!("{d} · exit code {c}") }; } if !d.is_empty() { d = format!("· {d}"); }
        self.status(l, match s { "failed" => "warning-circle", "stopped" => "stop-circle", _ => "check-circle" }, Some(match s { "failed" => l.t.error, "completed" => flow::success(l.t), _ => l.t.muted }), &format!("{what} {}", match s { "completed" => "finished", "failed" => "failed", _ => "stopped" }), &d, false);
    }
    fn turn_row(&self, l: &mut Lay, key: &str, open: bool, label: &str, live: bool, time: &str) {
        let k = l.k; l.y += 6.0 * k; let y = l.y; let zone = Rect::new(0, y as i32, self.w as i32, l.z(28.0)); let line = l.t.line;
        l.over(zone, |l, hot| { let c = if hot { l.t.fg } else { l.t.muted }; let base = l.base(y, 20.0, 12.5, false); let mut x = if live { l.shine(0.0, base, label, REGULAR, 12.5) } else { l.say(0.0, base, label, REGULAR, 12.5, c) }; if !time.is_empty() { x += 8.0 * k; x += l.say(x, base, time, REGULAR, 12.5, l.t.dim); } l.icon(x + 8.0 * k, y + 10.5 * k, if open { "caret-down" } else { "caret-right" }, 11.0, c); });
        let one = l.z(1.0).max(1); l.p.ops.push(Op::Fill(Rect::new(0, (y + 27.0 * k) as i32, self.w as i32, one), line)); l.p.hits.push((zone, Do::Fold(key.into()))); l.y = y + 30.0 * k;
    }
    /// The steps under a turn's row: as high as they may be, then they scroll.
    fn steps_box(&self, l: &mut Lay, key: &str, live: bool, f: impl FnOnce(&mut Lay, f32)) {
        let k = l.k; let most = 360.0f32.min(self.v.high as f32 / k * 0.45); let w = self.w - 6.0 * k; let pad = 8.0 * k;
        l.boxed(&format!("{key}|steps"), -pad, self.w + 2.0 * pad, Some(most), false, |l| { let mut n = Lay::new(l.f, l.t, k, l.pics); n.y = 4.0 * k; f(&mut n, w); n.y += 6.0 * k; let p = n.done(); l.take(p, pad as i32); 0.0 }); if let Some(b) = l.last_box() { b.fade = true; b.end = live; }
    }
}
/// How wide the words of a message are, and what stands between them.
pub fn wide_of(f: &mut Fonts, t_: &Theme, k: f32, p: &Part) -> f32 {
    let mut wide = 0f32; for o in &p.ops { let e = match o { Op::Text { x, t, weight, size, .. } => x + f.line(t.trim_end(), *weight, *size).1, Op::Mono { x, t, size, .. } => x + t.chars().map(flow::cells).sum::<usize>() as f32 * 0.6 * size + 5.0 * k, Op::Round(_, _, c) if *c == crate::blocks::answer(t_) => 0.0, Op::Round(r, ..) | Op::Pic(r, ..) => (r.x + r.w) as f32, Op::Box(b) => (b.r.x + b.r.w) as f32, _ => 0.0 }; wide = wide.max(e); } wide
}
/// A file's changes, line by line.
pub fn diff(l: &mut Lay, patches: &[&str], path: &str, x: f32, w: f32, most: Option<f32>, key: &str) {
    let k = l.k; let ext = path.rsplit('.').next().unwrap_or("").to_lowercase(); let known = " js jsx ts tsx mjs cjs css scss less html htm xml svg vue svelte py rs c h cpp hpp cc java go rb php sql yml yaml toml ini json jsonc sh bash zsh ".contains(&format!(" {ext} ")); let (ok, bad) = (mix(l.t.bg, flow::success(l.t), 0.14), mix(l.t.bg, l.t.error, 0.14)); let wide = patches.iter().flat_map(|p| p.lines()).map(|s| s.chars().map(|c| if c == '\t' { 4 } else { flow::cells(c) }).sum::<usize>()).max().unwrap_or(0) as f32 * 7.2 * k + 22.0 * k; let full = wide.max(w - 2.0 * k);
    let r = l.boxed(key, x, w, most, false, |l| {
        l.y += 6.0 * k; for (n, p) in patches.iter().enumerate() { if n > 0 { l.y += 8.0 * k; } for s in p.split('\n') {
            let (c, bg) = if s.starts_with("@@") { (l.t.dim, None) } else if s.starts_with('+') { (l.t.fg, Some(ok)) } else if s.starts_with('-') { (l.t.fg, Some(bad)) } else { (l.t.muted, None) };
            if let Some(b) = bg { let r = Rect::new(k as i32, l.y.round() as i32, full as i32, ((l.y + 18.6 * k).round() - l.y.round()) as i32); l.p.ops.push(Op::Fill(r, b)); }
            let t = if known && s.starts_with([' ', '+', '-']) { let mut t = vec![(s[..1].to_owned(), Tone::Plain)]; t.extend(crate::hl::source(&s[1..], &ext)); t } else { vec![(s.to_owned(), Tone::Plain)] }; l.lines(&t, 11.0 * k, 0.0, 12.0, 18.6, c, false);
        } } l.y += 6.0 * k; wide
    });
    let one = l.z(1.0).max(1); let c = l.t.line; l.p.ops.push(Op::Fill(Rect { w: one, ..r }, c)); l.p.ops.push(Op::Fill(Rect { x: r.x + r.w - one, w: one, ..r }, c));
}
/// Output without the colours and moves a terminal would make of it.
pub fn tidy(t: &str) -> String {
    if !t.contains(['\u{1b}', '\r']) { return t.trim_end().into(); } let mut out = String::new(); let mut c = t.chars().peekable();
    while let Some(x) = c.next() { match x { '\u{1b}' => match c.next() { Some('[') => { while let Some(y) = c.next() { if ('@'..='~').contains(&y) { break; } } } Some(']') => { while let Some(y) = c.next() { if y == '\u{7}' { break; } if y == '\u{1b}' { c.next(); break; } } } _ => {} }, '\r' => if c.peek() != Some(&'\n') { let n = out.rfind('\n').map_or(0, |i| i + 1); out.truncate(n); }, x => out.push(x) } }
    out.trim_end().into()
}
/// An error of the chat: its place in the list, when, what stands of it in a reply, and whose sign-in mends it.
struct Bad<'a> { n: usize, at: i64, text: &'a str, needle: String, sign: Option<(&'a str, &'a str)> }
/// As it reads, on one line.
fn plain_of(t: &str) -> String { one_line(&t.replace(['*', '`', '_', '\\'], "")) }
/// An answer that says the plan's limit is reached, or that nobody is signed in.
pub fn trouble(harness: &str, t: &str) -> bool {
    let s = t.trim_start().trim_start_matches(['⚠', '\u{fe0f}', ' ']); if s.len() > 600 { return false; } let l = s.to_lowercase();
    l.starts_with("you've hit your") && l.contains("limit") || l.starts_with("you’ve hit your") && l.contains("limit") || l.starts_with("claude ai usage limit reached") || l.starts_with("claude usage limit reached") || l.contains("usage limit has been reached") || harness == "claude" && (crate::login::claude_needs(s) || l.starts_with("invalid api key"))
}
fn starts(m: &Value) -> bool { m["role"] == "user" || m["role"] == "event" && !yes(&m["inTurn"]) }

impl View<'_> {
    /// Whether a command of this agent can still be at work.
    fn runs(&self, bg: &Value, at: i64) -> bool { self.alive && Some(ms(&bg["startedAt"])).filter(|t| *t > 0).unwrap_or(at) >= self.born - 5000 }
    /// Whether what folds is open: turned around by a click, open by itself from a level on.
    fn shows(&self, key: &str, from: u8) -> bool { self.open.contains(key) != (self.deep >= from) }
}
impl Laid {
    pub fn forget(&mut self) { self.cache.clear(); }
    pub fn files(&self, key: &str) -> &[Value] { self.turns.get(key).map_or(&[], |t| &t.1) }
    pub fn range(&self, key: &str) -> Option<String> { self.turns.get(key)?.0.clone() }
    /// Lay out what changed since the last time, keep the rest.
    #[allow(clippy::too_many_arguments)]
    pub fn build(&mut self, v: &View, f: &mut Fonts, t: &Theme, k: f32, w: i32, pics: &mut Shown, look: u64) {
        let mut p = Page { v, w: w as f32, last: String::new(), again: None }; let mut out: Vec<(String, Rc<Part>)> = vec![]; let mut old = std::mem::take(&mut self.cache); let mut used = HashMap::new();
        let segs = v.segs; let total: usize = segs.iter().flat_map(|s| &s.items).filter(|m| starts(&m.0)).count(); let skip = if v.most > 0 && total > v.most { total - v.most } else { 0 }; self.hidden = skip; self.runs = false; let mut turns = HashMap::new(); let mut turn = 0; let mut prev_user = false;
        let mut chunk = |key: String, sig: u64, pics: &mut Shown, make: &mut dyn FnMut(&mut Lay)| { let mut h = DefaultHasher::new(); (sig, look, v.deep, w, v.high, k.to_bits(), out.is_empty()).hash(&mut h); let sig = h.finish(); let part = match old.remove(&key) { Some((s, p)) if s == sig => p, _ => { let mut l = Lay::new(f, t, k, pics); if !out.is_empty() { l.y = 8.0 * k; } make(&mut l); Rc::new(l.done()) } }; used.insert(key.clone(), (sig, part.clone())); out.push((key, part)); };
        let hash = |x: &dyn Fn(&mut DefaultHasher)| { let mut h = DefaultHasher::new(); x(&mut h); h.finish() }; let folds = |base: &str| hash(&|h| { let mut l: Vec<&String> = v.open.iter().filter(|o| o.starts_with(base) || o.split_once(':').is_some_and(|x| x.1.starts_with(base))).collect(); l.sort(); l.hash(h); });
        if skip > 0 { let label = format!("Load {skip} older message{}", if skip == 1 { "" } else { "s" }); chunk("older".into(), skip as u64, pics, &mut |l| { let n = l.width(&label, MEDIUM, 12.0 * k) + 45.0 * k; let r = Rect::new(((w as f32 - n) / 2.0) as i32, l.y as i32, n as i32, l.z(28.0)); l.over(r, |l, hot| { l.p.ops.push(Op::Round(r, 14.0 * k, if hot { l.t.hover } else { mix(l.t.bg, l.t.fg, 0.05) })); l.p.ops.push(Op::Frame(r, 14.0 * k, l.t.line)); let c = if hot { l.t.fg } else { l.t.muted }; l.icon(r.x as f32 + 12.0 * k, r.y as f32 + 14.0 * k, "clock-counter-clockwise", 13.0, c); let b = l.base(r.y as f32, 28.0, 12.0, false); l.say(r.x as f32 + 31.0 * k, b, &label, MEDIUM, 12.0, c); }); l.p.hits.push((r, Do::Older)); l.y += 36.0 * k; }); }
        // An agent's errors stand after the turn they ended; one that its reply says too makes that red instead.
        let bounds: Vec<i64> = segs.iter().flat_map(|s| &s.items).filter(|m| starts(&m.0)).map(|m| ms(&m.0["ts"])).chain(v.pending.iter().map(|p| p.at)).collect(); let floor = if skip > 0 { bounds.get(skip).copied().unwrap_or(0) } else { 0 }; let errs: Vec<Bad> = v.chat["errors"].as_array().into_iter().flatten().enumerate().filter(|(_, e)| { let t = st(e, "message"); !t.is_empty() && !t.contains("[ede_diagnostic]") && e["at"].as_i64().unwrap_or(0) >= floor }).map(|(n, e)| { let t = st(e, "message"); let at = e["at"].as_i64().unwrap_or(0); let from = v.agents.whose(t).filter(|w| crate::login::needs(&t[w.1.len() + 2..])); let mut needle = crate::login::needle(t); if from.is_some() { if let Some(r) = needle.get(..10).filter(|s| s.eq_ignore_ascii_case("API Error:")).map(|_| needle[10..].trim_start().to_owned()) { needle = r; } } Bad { n, at, text: t, needle, sign: from.filter(|w| at >= v.signed[w.0].as_i64().unwrap_or(0)) } }).collect(); let mut err = 0;
        let say_err = |e: &Bad, p: &Page, pics: &mut Shown, chunk: &mut dyn FnMut(String, u64, &mut Shown, &mut dyn FnMut(&mut Lay))| chunk(format!("e{}", e.n), hash(&|h| (e.text, e.sign).hash(h)), pics, &mut |l| { l.y += 12.0 * k; let c = l.t.error; l.icon(0.0, l.y + 10.4 * k, "warning-circle", 14.0, c); let look = Look { size: 13.0, lh: 20.8, weight: REGULAR, c, sent: false }; for s in e.text.split('\n') { l.rich(&[Span { text: s.into(), style: Style::default() }], 22.0 * k, w as f32 - 22.0 * k, look); } if let Some(s) = e.sign { l.y += 8.0 * k; p.signs(l, s); } l.y += 12.0 * k; });
        let mut told = 0; let say_line = |n: usize, x: &Line, p: &Page, pics: &mut Shown, chunk: &mut dyn FnMut(String, u64, &mut Shown, &mut dyn FnMut(&mut Lay))| chunk(format!("line{n}"), hash(&|h| (&x.title, x.more, x.waits, x.icon, &x.key).hash(h)), pics, &mut |l| p.context(l, x));
        let mut fork = v.chat["forkOf"].as_str().map(|_| format!("Forked from {}", v.parent.as_deref().unwrap_or("a deleted thread")));
        for (i, seg) in segs.iter().enumerate() {
            let own = v.given.get(i).unwrap_or(&Value::Null);
            if !yes(&own["frozen"]) { if let Some(t) = fork.take() { chunk("fork".into(), 0, pics, &mut |l| note(l, w as f32, "git-fork", &t)); p.last.clear(); } }
            if seg.items.is_empty() { continue; }
            if err == 0 && turn == 0 && skip == 0 { if let Some(b) = bounds.first() { while let Some(e) = errs.get(err).filter(|e| e.at < *b) { say_err(e, &p, pics, &mut chunk); err += 1; } } }
            let harness = seg.meta["harness"].as_str().unwrap_or(st(own, "harness")).to_owned(); let items: Vec<(&Value, usize)> = { let off = seg.meta["previewOffset"].as_u64().unwrap_or(0) as usize; seg.items.iter().enumerate().map(|(j, m)| (&*m.0, j + off)).collect() }; let ver = |a: usize, b: usize| hash(&|h| for m in &seg.items[a..b] { m.1.hash(h); }); let opts = |m: &Value| -> Option<&Value> { Some(&v.chat["turnOptions"][m["ts"].as_str()?]).filter(|o| o.is_object()) };
            let used_model = |o: &Value| if o["harness"].as_str().is_none_or(|h| h == harness) { seg.meta["usedModel"].clone() } else { Value::Null };
            let first = opts(items[0].0).unwrap_or(own); let head = p.head(first, &harness, &used_model(first)); let at = if opts(items[0].0).is_some() { ms(&items[0].0["ts"]) } else { own["since"].as_i64().unwrap_or(0) };
            let from: Vec<Head> = if yes(&own["handoff"]) { let mut l: Vec<Head> = vec![]; for (n, s) in segs[..i].iter().enumerate().filter(|s| !s.1.items.is_empty()) { let o = v.given.get(n).unwrap_or(&Value::Null); let h = p.head(o, st(&s.meta, "harness"), &s.meta["usedModel"]); if !l.iter().any(|x| x.key == h.key) { l.push(h); } } l } else { vec![] };
            if turn >= skip || seg.items.iter().filter(|m| starts(&m.0)).count() + turn > skip { if head.key != p.last || !from.is_empty() { let sig = hash(&|h| { head.key.hash(h); p.last.hash(h); from.len().hash(h); }); let key = head.key.clone(); let mut hd = Some(head); chunk(format!("h{i}"), sig, pics, &mut |l| if let Some(h) = hd.take() { p.header(l, h, &from, at); }); p.last = key; prev_user = false; } } else { p.last = head.key; }
            if let Some(n) = seg.meta["trimmed"].as_u64().filter(|n| *n > 0 && seg.meta["previewOffset"].is_null()) { chunk(format!("t{i}"), n, pics, &mut |l| note(l, w as f32, "", &format!("{n} earlier items not shown"))); }
            let mut u = items.iter().position(|m| starts(m.0)).unwrap_or(items.len()); let last_seg = i + 1 == segs.len(); let busy = v.work.is_some();
            if u > 0 && turn >= skip { let base = format!("{i}:pre"); let sig = ver(0, u) ^ folds(&format!("{i}:")) ^ busy as u64 ^ (v.alive as u64 + v.born as u64) << 1; let done = !busy || !last_seg || u < items.len(); chunk(base.clone(), sig, pics, &mut |l| p.steps(l, i, &items[..u], &base, done, done, None, w as f32)); prev_user = false; }
            while u < items.len() {
                let mut e = u + 1; while e < items.len() && !starts(items[e].0) { e += 1; }
                let (prompt, pj) = items[u]; let opt = opts(prompt);
                while let Some(x) = v.lines.get(told).filter(|x| x.at <= ms(&prompt["ts"]).min(i64::MAX - 1)) { if turn >= skip { say_line(told, x, &p, pics, &mut chunk); } told += 1; }
                if turn < skip { turn += 1; if let Some(o) = opt { p.last = p.head(o, &harness, &used_model(o)).key; } u = e; continue; } let next_at = bounds[turn + 1..].iter().copied().find(|b| *b > ms(&prompt["ts"])).unwrap_or(i64::MAX); turn += 1; let from = err; while errs.get(err).is_some_and(|e| e.at < next_at) { err += 1; } let mine = &errs[from..err];
                let rest: Vec<(&Value, usize)> = items[u + 1..e].iter().filter(|m| m.0["role"] != "event").copied().collect(); let live = busy && !v.awaiting && last_seg && e == items.len(); let pts = ms(&prompt["ts"]); let next = items.get(e).map(|m| ms(&m.0["ts"]));
                let running = busy && !v.awaiting && last_seg && (e == items.len() || v.turn_at > 0 && pts >= v.turn_at); let live_ = live || running; let git = if live_ { None } else { (v.diffs)(pts, next) }; let later = matches!(&git, Some((f, Some(r))) if f.is_empty() && r == "later"); let files: Vec<Value> = if live_ || later { vec![] } else { match &git { Some((f, _)) if !f.is_empty() => own_files(f, &rest, |end| (v.mixed)(pts, end), pts), _ => rest.iter().flat_map(|m| m.0["files"].as_array().into_iter().flatten()).cloned().collect() } }; let range = git.as_ref().and_then(|g| g.1.clone()).filter(|_| !later); let latest = !busy && v.pending.is_empty() && last_seg && e == items.len(); if !files.is_empty() { turns.insert(format!("chg:{i}:{pj}"), (range.clone(), files.clone())); } let undo = latest && range.as_ref().is_some_and(|r| !v.chat["undone"].as_array().is_some_and(|u| u.iter().any(|x| x == r.as_str())));
                let hd = opt.map(|o| p.head(o, &harness, &used_model(o))).filter(|h| h.key != p.last); let resumed = said(st(prompt, "text")).trim() == "continue from where you left" || yes(&prompt["resume"]); let steered = yes(&prompt["steered"]) || v.chat["steered"].as_array().is_some_and(|s| s.contains(&prompt["ts"])); let stopped = yes(&prompt["stopped"]);
                let took = rest.last().map(|r| (ms(&r.0["ts"]) - pts + 500) / 1000).filter(|s| *s >= 0); let since = v.work.map_or(0, |w| w.since); let ticks = if live { (v.now - since).max(0) / 1000 } else { 0 };
                let sig = ver(u, e) ^ folds(&format!("{i}:")).rotate_left(7) ^ hash(&|h| { (live, busy, v.alive, v.born, undo, steered, prev_user, p.last.as_str(), hd.is_some(), ticks).hash(h); (files.len(), range.as_deref()).hash(h); for f in &files { (st(f, "path"), f["add"].as_i64(), f["del"].as_i64()).hash(h); } if let Some(w) = v.work.filter(|_| live) { (w.label.as_str(), w.wait).hash(h); } });
                let final_at = if live { None } else { rest.iter().rposition(|m| m.0["role"] == "assistant") }; let (same, own): (Vec<&Bad>, Vec<&Bad>) = { let whole = final_at.map_or(String::new(), |n| plain_of(st(rest[n].0, "text"))); mine.iter().partition(|e| !e.needle.is_empty() && whole.contains(&plain_of(&e.needle))) };
                let sign = same.iter().find_map(|e| e.sign).or_else(|| { let m = rest[final_at?].0; (harness == "claude" && crate::login::claude_needs(st(m, "text")) && ms(&m["ts"]) >= v.signed["claude"].as_i64().unwrap_or(0)).then_some(("claude", "Claude")) }); let red = !same.is_empty(); let sig = sig ^ hash(&|h| (red, sign, v.gone_to == pts).hash(h));
                let mut hd = Some(hd); let last = hd.as_ref().and_then(|h| h.as_ref()).map(|h| h.key.clone());
                chunk(format!("{i}:{pj}"), sig, pics, &mut |l| {
                    if let Some(Some(h)) = hd.take() { let had = !p.last.is_empty(); let _ = had; p.header(l, h, &[], pts); l.y += 8.0 * k; }
                    if prompt["role"] == "event" { p.event(l, prompt); } else if resumed { p.status(l, "play", None, if live { "Continuing" } else { "Continued" }, "", false); } else if let Some(n) = crate::login::merge_of(st(prompt, "text")) { p.status(l, "git-merge", None, &format!("{} PR #{n}", if stopped { "Merge stopped for" } else { "Merge requested for" }), "", false); } else { if l.y > 0.0 { l.y += 20.0 * k; } let off = seg.meta["previewOffset"].as_u64().unwrap_or(0) as usize; p.again = (!busy).then(|| (i, pj + seg.meta["trimmed"].as_u64().unwrap_or(0) as usize - off, pj - off)); p.prompt(l, st(prompt, "text"), &prompt["images"], if stopped { "Stopped" } else if steered { "Steered" } else { "" }, pts, false); p.again = None; }
                    let fin = final_at; let steps: Vec<(&Value, usize)> = rest.iter().enumerate().filter(|x| Some(x.0) != fin).map(|x| *x.1).collect(); let base = format!("{i}:{pj}");
                    if live {
                        let key = format!("live:{base}"); let folded = v.open.contains(&key); l.y += 8.0 * k; let w0 = v.work.unwrap(); let clock = if w0.wait { String::new() } else { secs(ticks) }; p.turn_row(l, &key, !folded, if resumed { "Continuing" } else { "Working" }, true, &clock);
                        if !folded { p.steps_box(l, &key, true, |l, w| { let y = l.y; p.steps(l, i, &steps, &base, false, false, None, w); if !w0.wait { if l.y > y { l.y += 2.0 * k; } let b = l.base(l.y, 28.0, 12.5, false); l.shine(0.0, b, &w0.label, MEDIUM, 12.5); l.y += 28.0 * k; } }); }
                    } else {
                        let label = took.map_or("Steps".to_owned(), |s| format!("Worked for {}", secs(s)));
                        if !steps.is_empty() { let key = format!("turn:{base}"); let open = v.shows(&key, 1); l.y += 8.0 * k; p.turn_row(l, &key, open, &label, false, ""); let running = busy && last_seg; if open { p.steps_box(l, &key, false, |l, w| p.steps(l, i, &steps, &base, !running || e < items.len(), !running, Some(&files).filter(|f| !f.is_empty()).map(|f| f.as_slice()), w)); } }
                        else if took.is_some() { l.y += 14.0 * k; let b = l.base(l.y, 18.0, 12.0, false); let n = l.say(0.0, b, &label, REGULAR, 12.0, l.t.dim); let r = Rect::new((n + 10.0 * k) as i32, (l.y + 9.0 * k) as i32, (w as f32 - n - 10.0 * k) as i32, l.z(1.0).max(1)); l.p.ops.push(Op::Fill(r, l.t.line)); l.y += 20.0 * k; }
                        let ckey = format!("chg:{base}");
                        if let Some(n) = fin { let (m, j) = rest[n]; l.y += 8.0 * k; let y0 = l.y; let bad = red || trouble(&harness, st(m, "text")); p.reply(l, m, &format!("{i}:{j}"), bad, w as f32);
                            if let Some(s) = steps.iter().rev().map(|x| x.0).find(|m| m["role"] == "tool" && shown_tool(m).0.ends_with("browser_screenshot") && format!("{}{}", st(m, "detail"), st(m, "output")).replace(['"', ' ', '\\'], "").contains("show:true")) { if let Some(x) = tool_pic(s) { l.y += 8.0 * k; let x: Rc<str> = p.path(&x).into(); l.image(&x, 0.0, w as f32, 240.0); } }
                            p.changes(l, &files, &ckey, undo); let zone = Rect::new(0, y0 as i32, w, (l.y - y0 + 28.0 * k) as i32); let at = j + seg.meta["trimmed"].as_u64().unwrap_or(0) as usize - seg.meta["previewOffset"].as_u64().unwrap_or(0) as usize; p.actions(l, zone, true, ms(&m["ts"]), st(m, "text"), Some((i, at)), v.agents.name(&harness)); if let Some(s) = sign { p.signs(l, s); } }
                        else { p.changes(l, &files, &ckey, undo); }
                        let why = std::iter::once(prompt).chain(rest.iter().map(|m| m.0)).find_map(|m| Some(&m["interrupted"]).filter(|x| yes(x))); if let Some(x) = why { l.y += 8.0 * k; p.status(l, "stop-circle", Some(l.t.error), "Interrupted", match x.as_str() { Some("crash") => "· The agent exited unexpectedly. Send a message to continue", Some("tool") => "· Stopped by you during a tool call", _ => "· Stopped by you" }, false); }
                    }
                });
                for e in own { say_err(e, &p, pics, &mut chunk); }
                if let Some(h) = last { p.last = h; } prev_user = false; u = e;
            }
        }
        if let Some(t) = fork.take() { chunk("fork".into(), 0, pics, &mut |l| note(l, w as f32, "git-fork", &t)); p.last.clear(); }
        for m in v.pending {
            while let Some(e) = errs.get(err).filter(|e| e.at < m.at) { say_err(e, &p, pics, &mut chunk); err += 1; }
            while let Some(x) = v.lines.get(told).filter(|x| x.at <= m.at) { say_line(told, x, &p, pics, &mut chunk); told += 1; }
            let hd = Some(p.head(&m.opts, st(&m.opts, "harness"), &segs.last().map_or(Value::Null, |s| s.meta["usedModel"].clone()))).filter(|h| h.key != p.last && !m.steer && yes(&m.opts)); let last = hd.as_ref().map(|h| h.key.clone()); let mut hd = Some(hd); let sig = hash(&|h| { m.id.hash(h); p.last.hash(h); m.text.hash(h); });
            chunk(format!("p{}", m.id), sig, pics, &mut |l| { if let Some(Some(h)) = hd.take() { p.header(l, h, &[], m.at); l.y += 8.0 * k; } if said(&m.text).trim() == "continue from where you left" { p.status(l, "play", None, "Continuing…", "", false); } else if let Some(n) = crate::login::merge_of(&m.text) { p.status(l, "git-merge", None, &format!("Requesting merge for PR #{n}"), "", false); } else { if l.y > 0.0 { l.y += 20.0 * k; } p.prompt(l, &m.text, &serde_json::json!(m.images), if m.steer { "Steering" } else { "" }, m.at, false); } }); if let Some(h) = last { p.last = h; } prev_user = true;
        }
        for e in &errs[err..] { say_err(e, &p, pics, &mut chunk); }
        // What runs on after its turn.
        if !v.pending.is_empty() || v.awaiting || v.work.is_some_and(|w| w.wait) || v.work.is_some() && segs.iter().all(|s| s.items.is_empty()) { if let Some(w0) = v.work { let t = (v.now - w0.since).max(0) / 1000; let sig = hash(&|h| (w0.label.as_str(), w0.wait, t).hash(h)); chunk("work".into(), sig, pics, &mut |l| { let b = l.base(l.y, 28.0, 12.5, false); if w0.wait { l.icon(0.0, l.y + 14.0 * k, "hand-pointing", 14.0, flow::warning(l.t)); l.say(22.0 * k, b, &w0.label, REGULAR, 12.5, l.t.muted); } else { let n = l.shine(0.0, b, &w0.label, MEDIUM, 12.5); l.say(n + 8.0 * k, b, &secs(t), REGULAR, 12.0, l.t.dim); } l.y += 28.0 * k; }); } }
        // Commands the agent left running, when it doesn't tell of them itself (those are at the message box).
        if v.alive && !v.tells { let run: Vec<&Value> = segs.iter().flat_map(|s| s.items.iter()).map(|m| &*m.0).filter(|m| m["bg"]["status"] == "running" && v.runs(&m["bg"], ms(&m["ts"]))).collect(); if !run.is_empty() {
            let since = run.iter().map(|m| Some(ms(&m["bg"]["startedAt"])).filter(|t| *t > 0).unwrap_or(ms(&m["ts"]))).filter(|t| *t > 0).min().unwrap_or(v.now); let took = secs(((v.now - since).max(0) + 500) / 1000); let open = v.open.contains("bg-now"); self.runs = true;
            let sig = hash(&|h| { (took.as_str(), open).hash(h); for m in &run { (st(&m["bg"], "description"), st(&m["bg"], "command"), st(&m["bg"], "tail")).hash(h); } }) ^ folds("bg:"); chunk("bgnow".into(), sig, pics, &mut |l| p.left(l, &run, &took, open, w as f32));
        } }
        // Shared after the last message: once the agent is done. What waits for the next message, right away.
        for (n, x) in v.lines.iter().enumerate().skip(told) { if x.waits || v.work.is_none() { say_line(n, x, &p, pics, &mut chunk); } }
        let _ = prev_user; self.cache = used; self.turns = turns; let mut y = 0; self.chunks = out.into_iter().map(|(key, p)| { let at = y; y += p.h; (key, p, at) }).collect(); self.tall = y;
    }
}
fn note(l: &mut Lay, w: f32, ic: &str, t: &str) { let k = l.k; let c = l.t.dim; let n = l.width(t, REGULAR, 12.0 * k); let i = if ic.is_empty() { 0.0 } else { 19.0 * k }; let x = ((w - n - i) / 2.0).max(0.0); if i > 0.0 { l.icon(x, l.y + 9.0 * k, ic, 13.0, c); } let b = l.base(l.y, 18.0, 12.0, false); l.fit(x + i, b, w - i, t, REGULAR, 12.0, c); l.y += 18.0 * k; }

#[cfg(test)]
#[test] fn quotes_stand_where_they_were_put() {
    let show = |t: &str| { let (b, _, r) = sent(t, true, ""); let l: Vec<String> = b.iter().flat_map(|b| match b { Block::Text(l) => l.iter().map(|l| l.iter().map(|s| if s.style.chip.is_some() { format!("[{}]", s.text) } else { s.text.clone() }).collect::<String>()).collect(), Block::Code { .. } => vec!["code".into()], _ => vec!["other".into()] }).collect(); (l.join("\n"), r) };
    assert_eq!(show("why is\n> this one\n> so slow\nhere?").0, "why is[this one so slow]here?");
    assert_eq!(show(">\n> an answer\n\nthanks"), ("thanks".into(), vec!["an answer".into()]));
    assert_eq!(show("a\n```\n> kept\n```").0, "a\ncode");
}
