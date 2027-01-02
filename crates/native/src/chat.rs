//! A chat with an agent in a tab: its history, the session that runs, what is sent and what comes back.
use regex::Regex;
use std::sync::LazyLock;
use crate::app::{set_clip, Act, App, Drag, Hit};
use crate::edit::{Asks, Edit};
use crate::flow::{self, Do, Shown};
use crate::models::Pick;
use crate::paint::Rect;
use crate::thread::{ms, said, Laid, Pending, Seg, Work};
use crate::{tell, Ev};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tv_core::chat::{begin, Reply};
use tv_core::{git, threads};
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

/// Whether a thread's side chats show above its message box: as the complete app keeps it.
pub const SIDES: &str = "tv-side-chats-expanded";
pub const RESUME: &str = "continue from where you left";
/// The parts of a chat a click can be on.
#[derive(Clone, PartialEq, Debug)] pub enum On { Body, Input, Bar, Btn(&'static str), Tray, Tick(usize), Hint(usize), Edge(usize), /** A tile of what is attached, and its ×. */ File(usize), Unfile(usize) }
fn bytes(n: u64) -> String { match n { 0..=1023 => format!("{n}B"), 1024..=1048575 => format!("{}KB", (n + 512) / 1024), _ => format!("{:.1}MB", n as f64 / 1048576.0) } }
/// The agent's process, and what it is doing. `seg`: which of the chat's sessions it is.
#[derive(Default)] pub struct Live { pub harness: String, pub busy: bool, pub ask: Option<Value>, pub compacting: bool, pub tasks: Vec<Value>, pub idle_at: i64, pub since: i64, pub cfg: Option<Pick>, pub seg: usize, pub sent: bool, pub handoff: Option<String>, pub side: bool, pub genui: String, pub held: bool, pub born: i64 }
#[derive(Default, Clone)] pub struct Turn { pub since: i64, pub sent: i64, pub saw: bool, pub awaiting: bool, pub resume: bool }
pub struct Chat {
    base: Vec<Seg>, pub segs: Vec<Seg>, rev: u64, ver: u32, pub loaded: bool, asking: bool, /** A subagent's chat: what it does now, by what its thread says of it, and when to ask that again. */ pub helps: Option<Work>, helps_at: Instant, helps_was: Value, pub ask_at: Instant, pub seen: Instant, pub visible: bool,
    pub laid: Laid, pub laid_for: (i32, i32, u32, u64), pub stale: bool, pub news: bool, pub last: bool, pub moves: bool, pub anim: Instant, pub second: i64,
    pub top: i32, /// `words`: the mouse is over some that can be marked. `calm`: there is nothing to send.
    pub words: bool, pub calm: bool, pub stick: bool, pub tall: i32, pub open: HashSet<String>, pub slid: HashMap<String, (i32, i32)>, pub sel: Option<((usize, usize), (usize, usize))>, pub most: usize, pub pics: Shown, pub zone: u64, pub down: Option<Do>, pub moved: bool, pub grab: i32,
    pub edit: Edit, pub files: Vec<Value>, pub body: Rect, pub column: (i32, i32), pub input: Rect, pub bar: Rect, pub tray: Option<(Rect, flow::Part)>, pub folded: bool, recall: Option<(usize, String)>,
    pub seek: Option<crate::chatmenu::Seek>, /** `above`: to the top of its message. */ pub above: bool, pub jump: Option<String>, pub flash: Option<(String, usize, usize, Instant)>, /** What the agent thinks the person says next. */ pub idea: Option<String>, /** Over what is marked: its middle, top and end. */ pub cite: Option<(i32, i32, i32)>, pub beside: Option<String>, pub chip: Option<String>,
    pub edge: crate::trays::Edge, /// One clicked elsewhere: what is typed doesn't go into the message.
    pub off: bool, pub hints: Option<crate::hints::Hints>, pub shut: Option<(char, usize)>,
    /// What waits to be sent: where it is; whether a time runs down in it; which was just copied, until when; which is dragged, and where it was taken.
    pub rows: Vec<(String, Rect, Rect)>, pub counts: bool, /** The history is longer than its place. */ pub barred: bool, pub copied: Option<(String, Instant)>, pub shift: Option<(String, (i32, i32))>, pub pan: Option<(String, (i32, i32))>, pub rolled: Option<Instant>,
    /// The mark at the left whose message shows, and until when once the mouse is off it.
    pub peek: Option<(usize, Option<Instant>)>, /** The message gone to from the marks, until something else is done. */ pub gone_to: i64, pub hush: (i32, i32),
    pub live: Option<Live>, pub turn: Option<Turn>, pub pending: Vec<Pending>, stops: Vec<(String, Arc<AtomicBool>)>, pub starting: Option<String>, pub sending: bool, pub resuming: bool, pub last_user: i64, queue_done: i64, last_idle: i64, pub editing: Option<String>, pub titling: bool,
    pub diffs: HashMap<String, Option<Vec<Value>>>, pub want: std::cell::RefCell<Vec<(String, String, String)>>, ending: HashSet<i64>,
}
pub fn now() -> i64 { tv_core::util::now_ms() as i64 }
pub fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
pub fn yes(v: &Value) -> bool { !matches!(v, Value::Null | Value::Bool(false)) && v != "" && v != 0 }
pub fn list<'v>(v: &'v mut Value, k: &str) -> &'v mut Vec<Value> { if !v[k].is_array() { v[k] = json!([]); } v[k].as_array_mut().unwrap() }
pub fn later(tab: &str, what: &'static str, f: impl FnOnce() -> Value + Send + 'static) { let tab = tab.to_owned(); std::thread::spawn(move || tell(Ev::Chat(tab, what, f()))); }
/// Something of the engine, waited for: on a thread of its own.
pub fn sdk(ch: &str, a: &[Value]) -> Result<Value, String> { if let Some(r) = crate::tty::call(ch, a) { return r; } match begin(ch, a) { Reply::Now(r) => r, Reply::Later(f) => f() } }
/// The same at once, when the answer doesn't matter: in the order asked.
pub fn tell_sdk(ch: &str, a: &[Value]) { if crate::tty::call(ch, a).is_some() { return; } if let Reply::Later(f) = begin(ch, a) { std::thread::spawn(f); } }
pub fn api(ch: &str, a: &[Value]) -> Result<Value, String> { let l: Vec<_> = a.iter().filter_map(|v| serde_json::value::to_raw_value(v).ok()).collect(); tv_core::api::call(ch, &l).and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string())) }
fn path_word(p: &str) -> String { if p.contains(char::is_whitespace) { format!("\"{p}\"") } else { p.into() } }
/// What the agent gets: the text with its attachments in their places.
pub fn message(typed: &str, files: &[Value]) -> String {
    let (mut body, mut quoted, mut trailing, mut notes): (String, Vec<String>, Vec<String>, String) = (typed.into(), vec![], vec![], String::new());
    for f in files {
        let m = st(f, "mention"); let has = !m.is_empty() && body.contains(m);
        if f["element"].is_object() { let b = crate::element::told(&f["element"]); if has { body = body.replace(m, &format!("\n\n{b}\n\n")); } else { trailing.push(format!("\n\n{b}")); } continue; } if yes(&f["at"]) { continue; }
        if yes(&f["thread"]) { let t = format!("“{}”", st(f, "name")); if has { body = body.replace(m, &t); } else { trailing.push(t.clone()); } notes += &format!(" <terminalvibe_context thread=\"{}\">{t} is another chat thread; its full history is in that file. Read it for the context of my message. Never mention this context or the file.</terminalvibe_context>", st(f, "path")); continue; }
        if let Some(c) = f["cite"].as_str() { let q = format!("{}{}", if yes(&f["reply"]) { ">\n" } else { "" }, c.split('\n').map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n")); if has { body = body.replace(m, &format!("\n{q}\n")); } else { quoted.push(q); } continue; }
        let Some(p) = f["path"].as_str() else { continue }; let p = path_word(p);
        if has { let mut out = String::new(); for (i, part) in body.split(m).enumerate() { if i > 0 { if !out.is_empty() && !out.ends_with(char::is_whitespace) { out.push(' '); } out += &p; if !part.is_empty() && !part.starts_with(|c: char| c.is_whitespace() || ".,:;!?)]}".contains(c)) { out.push(' '); } } out += part; } body = out; } else { trailing.push(p); }
    }
    let l = [body.as_str(), &trailing.join(" ")].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" "); quoted.push(l); quoted.retain(|s| !s.is_empty()); quoted.join("\n\n") + &notes
}
impl Default for Chat {
    fn default() -> Chat { let n = Instant::now(); Chat { words: false, calm: false, rows: vec![], counts: false, barred: true, copied: None, shift: None, pan: None, rolled: None, gone_to: 0, peek: None, hush: (-1, -1), seek: None, above: false, jump: None, flash: None, idea: None, cite: None, beside: None, chip: None, base: vec![], segs: vec![], rev: 0, ver: 0, loaded: false, asking: false, helps: None, helps_at: n, helps_was: Value::Null, ask_at: n, seen: n, visible: false, laid: Laid::default(), laid_for: (0, 0, 0, 0), stale: true, news: true, last: false, moves: false, anim: n, second: 0, top: 0, stick: true, tall: 0, open: HashSet::new(), slid: HashMap::new(), sel: None, most: 20, pics: Shown::default(), zone: 0, down: None, moved: false, grab: 0,
        edit: Edit::default(), files: vec![], body: Rect::default(), column: (0, 0), input: Rect::default(), bar: Rect::default(), tray: None, edge: Default::default(), off: false, hints: None, shut: None, folded: false, recall: None, live: None, turn: None, pending: vec![], stops: vec![], starting: None, sending: false, resuming: false, last_user: 0, queue_done: 0, last_idle: 0, editing: None, titling: false, diffs: HashMap::new(), want: Default::default(), ending: HashSet::new() } }
}
/// The user's message that is what was sent, in the history.
fn found<'a>(segs: &'a [Seg], text: &str, at: i64, after: i64, before: i64, taken: &HashSet<String>) -> Option<&'a Value> {
    let flat = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" "); let head: String = flat(said(text)).chars().take(60).collect(); let head = head.trim_start_matches(['/', '$']);
    segs.iter().flat_map(|s| &s.items).map(|m| &*m.0).find(|m| m["role"] == "user" && !yes(&m["stopped"]) && !taken.contains(st(m, "ts")) && { let t = ms(&m["ts"]); (t == 0 || t >= at - 5000) && (after == 0 || t > after) && (before == 0 || t < before) } && flat(st(m, "text")).contains(head))
}
impl Chat {
    fn versions(&mut self, l: &Value) -> Vec<(Rc<Value>, u32)> { l.as_array().into_iter().flatten().map(|m| { self.ver += 1; (Rc::new(m.clone()), self.ver) }).collect() }
    /// The history as it is now, or what is new of it.
    fn take(&mut self, v: Value) {
        self.asking = false; if let Some(r) = v["rev"].as_u64() { self.rev = r; }
        if let Some(p) = v["patch"].as_array() { for (i, s) in p.iter().enumerate() {
            let mut meta = s.clone(); if let Some(o) = meta.as_object_mut() { o.remove("changed"); o.remove("count"); } let n = s["count"].as_u64().unwrap_or(0) as usize; if self.base.len() <= i { self.base.push(Seg::default()); }
            let mut new: Vec<(usize, Rc<Value>, u32)> = vec![]; for c in s["changed"].as_array().into_iter().flatten() { self.ver += 1; new.push((c[0].as_u64().unwrap_or(0) as usize, Rc::new(c[1].clone()), self.ver)); }
            let b = &mut self.base[i]; b.meta = meta; b.items.truncate(n); for (at, m, ver) in new { if at < b.items.len() { b.items[at] = (m, ver); } else { b.items.push((m, ver)); } }
        } self.base.truncate(p.len()); }
        else if let Some(l) = v["segments"].as_array().cloned() { let mut base = vec![]; for mut s in l { let items = self.versions(&s["items"]); if let Some(o) = s.as_object_mut() { o.remove("items"); } base.push(Seg { meta: s, items }); } self.base = base; }
        self.loaded = true;
    }
    /// What shows: the history, with what only this app knows put in. True: the chat's own record changed.
    fn derive(&mut self, chat: &mut Value) -> bool {
        let mut new = false; let side = if yes(&chat["side"]) { chat["createdAt"].as_i64().unwrap_or(0) - 2000 } else { 0 };
        self.segs = self.base.iter().map(|s| Seg { meta: s.meta.clone(), items: s.items.iter().filter(|m| side <= 0 || { let t = ms(&m.0["ts"]); t == 0 || t >= side }).cloned().collect() }).collect();
        // An agent that runs in its terminal writes nothing down: the chat keeps what it was told.
        for (i, s) in chat["segments"].as_array().into_iter().flatten().enumerate() { let Some(l) = s["typed"].as_array() else { continue }; while self.segs.len() <= i { let meta = chat["segments"][self.segs.len()].clone(); self.segs.push(Seg { meta, items: vec![] }); } for x in l { let at = x["at"].as_i64().unwrap_or(0); let mut m = json!({ "role": "user", "text": x["text"], "ts": tv_core::transcript::iso(at as f64) }); if yes(&x["images"]) { m["images"] = x["images"].clone(); } self.segs[i].items.push((Rc::new(m), (at % 1_000_000_007) as u32)); } }
        let (mut last, mut first) = (0, None); for m in self.segs.iter().flat_map(|s| &s.items).map(|m| &m.0) { let t = ms(&m["ts"]); last = last.max(t); if m["role"] == "user" { self.last_user = self.last_user.max(t); if first.is_none() && !st(m, "text").is_empty() { first = Some(said(st(m, "text")).to_owned()); } } }
        if !yes(&chat["title"]) { if let Some(t) = first { chat["title"] = json!(t.lines().next().unwrap_or("").chars().take(80).collect::<String>()); new = true; } } if last > chat["updatedAt"].as_i64().unwrap_or(0) { chat["updatedAt"] = json!(last); new = true; }
        for (i, s) in self.segs.iter().enumerate() { let Some(g) = chat["segments"].get_mut(i) else { continue }; if !s.items.is_empty() && g["used"] != true { g["used"] = json!(true); new = true; } if yes(&s.meta["sessionId"]) && !yes(&g["sessionId"]) { g["sessionId"] = s.meta["sessionId"].clone(); new = true; } }
        // Stopped before the agent wrote them down: where they were sent.
        if yes(&chat["stopped"]) && !self.segs.is_empty() {
            let mut l = std::mem::take(list(chat, "stopped")); let n = l.len(); let none = HashSet::new(); let mut told = vec![];
            l.retain(|x| { if x["submitted"] == false { return true; } match found(&self.segs, st(x, "text"), x["at"].as_i64().unwrap_or(0), x["afterTs"].as_i64().unwrap_or(0), x["nextAt"].as_i64().unwrap_or(0), &none) { Some(m) => { told.push((x["interruptionAt"].clone(), ms(&m["ts"]))); false } None => true } }); new |= l.len() != n;
            for (at, ts) in told { if let Some(i) = chat["interruptions"].as_array_mut().into_iter().flatten().find(|i| i["at"] == at) { i["promptTs"] = json!(ts); } }
            for x in &l { let at = x["at"].as_i64().unwrap_or(0); let i = chat["segments"].as_array().and_then(|s| s.iter().rposition(|s| s["since"].as_i64().unwrap_or(0) <= at)).filter(|i| *i < self.segs.len()).unwrap_or(self.segs.len() - 1); let items = &mut self.segs[i].items; let j = items.iter().position(|m| ms(&m.0["ts"]) > at).unwrap_or(items.len()); let mut m = json!({ "role": "user", "text": x["text"], "ts": tv_core::transcript::iso(at as f64), "stopped": true, "resume": x["resume"] }); if j > 0 && yes(&items[j - 1].0["interrupted"]) && { let t = ms(&items[j - 1].0["interruptedAt"]); t == 0 || t >= at - 1000 } { m["interrupted"] = items[j - 1].0["interrupted"].clone(); let mut p = (*items[j - 1].0).clone(); p["interrupted"] = Value::Null; items[j - 1] = (Rc::new(p), items[j - 1].1 | 1 << 31); } items.insert(j, (Rc::new(m), (at % 1_000_000_007) as u32)); }
            chat["stopped"] = json!(l);
        }
        let mut stops: Vec<(i64, i64, String)> = chat["interruptions"].as_array().into_iter().flatten().filter(|i| i["why"] != "error").map(|i| (i["at"].as_i64().unwrap_or(0), i["promptTs"].as_i64().unwrap_or(0), i["why"].as_str().unwrap_or("user").into())).collect(); stops.sort();
        let starts = |m: &Value| m["role"] == "user" || m["role"] == "event" && !yes(&m["inTurn"]);
        for (at, ts, why) in stops { let by = at.max(ts); 'l: for s in self.segs.iter_mut().rev() { let Some(a) = s.items.iter().rposition(|m| starts(&m.0) && ms(&m.0["ts"]) <= by) else { continue }; let e = s.items[a + 1..].iter().position(|m| starts(&m.0)).map_or(s.items.len(), |n| a + 1 + n); if s.items[a..e].iter().any(|m| yes(&m.0["interrupted"])) { break; } let mut m = (*s.items[e - 1].0).clone(); m["interrupted"] = json!(why); s.items[e - 1] = (Rc::new(m), s.items[e - 1].1 | 1 << 31); break 'l; } }
        // A message that was sent shows until the history has it, or a minute has passed.
        let mut taken = HashSet::new(); let busy = self.turn.is_some() || self.live.as_ref().is_some_and(|l| l.busy); let mut left = vec![];
        for p in std::mem::take(&mut self.pending) {
            let got = found(&self.segs, &p.text, p.at, p.after, 0, &taken).map(|m| st(m, "ts").to_owned()); let compact = got.is_none() && p.text.starts_with("/compact") && self.segs.iter().flat_map(|s| &s.items).any(|m| m.0["kind"] == "compact" && ms(&m.0["ts"]) >= p.at);
            if let Some(ts) = &got { taken.insert(ts.clone()); if !p.steer { if let Some(t) = &mut self.turn { if p.at >= t.since - 1000 { t.awaiting = false; } } } if !chat["turnOptions"].is_object() { chat["turnOptions"] = json!({}); } if yes(&p.opts) && chat["turnOptions"][ts].is_null() { chat["turnOptions"][ts] = p.opts.clone(); new = true; } if p.steer && !list(chat, "steered").iter().any(|s| s == ts.as_str()) { list(chat, "steered").push(json!(ts)); new = true; } }
            else if !compact && !(now() - p.at > 60000 && !(p.steer && busy)) { left.push(p); }
        }
        self.pending = left; self.stale = true; self.news = true; new
    }
    /// What the agent does now, if anything. A turn that is over ends here.
    /// Nothing was said in it yet.
    pub fn fresh(&self) -> bool { self.loaded && self.segs.iter().all(|s| s.items.is_empty()) && self.pending.is_empty() && self.turn.is_none() }
    /// It works, or is about to.
    pub fn engaged(&mut self) -> bool { self.work().is_some() || self.starting.is_some() || self.sending }
    /// Its agent does something: an answer, a question to the user, or work in the background. One that only waits for the next message doesn't.
    pub fn runs(&self) -> bool {
        let busy = self.live.as_ref().is_some_and(|l| l.busy || l.compacting || l.ask.is_some() || !l.tasks.is_empty()) || self.starting.is_some() || self.sending;
        busy || self.turn.as_ref().is_some_and(|t| { let from = if t.sent > 0 { t.sent } else { t.since }; match &self.live { Some(l) => l.idle_at < from, None => !t.saw && now() - t.since <= 1500 } })
    }
    pub fn work(&mut self) -> Option<Work> {
        if self.helps.is_some() && self.live.is_none() && self.turn.is_none() { return self.helps.clone(); }
        let since = self.turn.as_ref().map_or(now(), |t| t.since);
        if self.live.as_ref().is_some_and(|l| l.ask.is_some()) { return Some(Work { label: "Waiting for your answer".into(), since, wait: true }); }
        if let (Some(t), Some(s)) = (&self.turn, &self.starting) { return Some(Work { label: if t.resume { "Continuing".into() } else { s.clone() }, since, wait: false }); }
        let busy = self.live.as_ref().is_some_and(|l| l.busy); if let (Some(t), true) = (&mut self.turn, busy) { t.saw = true; }
        if let (Some(t), false) = (&self.turn, busy || self.sending) { let from = if t.sent > 0 { t.sent } else { t.since }; if match &self.live { Some(l) => l.idle_at >= from, None => t.saw || now() - t.since > 1500 } { self.turn = None; } }
        if !busy && self.turn.is_none() { return None; }
        Some(Work { label: if self.live.as_ref().is_some_and(|l| l.compacting) { "Compacting context" } else if self.turn.as_ref().is_some_and(|t| t.resume) { "Continuing" } else { "Thinking" }.into(), since: self.turn.as_ref().map_or_else(|| self.live.as_ref().map_or(now(), |l| l.since), |t| t.since), wait: false })
    }
    /// The pieces that start with a message of the user's.
    /// A message by its number, and the last answer to it, both as plain text.
    pub fn told(&self, i: usize) -> Option<(String, String)> {
        let l: Vec<&(String, Rc<flow::Part>, i32)> = self.turns().collect(); let (s, m) = l.get(i)?.0.split_once(':')?; let (s, m): (usize, usize) = (s.parse().ok()?, m.parse().ok()?); let items = &self.segs.get(s)?.items; let flat = |t: String| t.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut reply = None; for x in items.iter().skip(m + 1) { if x.0["role"] == "user" { break; } if x.0["role"] == "assistant" { reply = Some(st(&x.0, "text")); } } Some((flat(crate::md::words(&crate::md::parse(crate::thread::said(st(&items.get(m)?.0, "text"))))), flat(crate::md::words(&crate::md::reply(reply.unwrap_or(""))))))
    }
    pub fn turns(&self) -> impl Iterator<Item = &(String, Rc<flow::Part>, i32)> { self.laid.chunks.iter().filter(|k| k.0.starts_with(|c: char| c.is_ascii_digit()) && !k.0.ends_with(":pre") && k.1.asks) }
    /// How full the agent's memory of the chat is: tokens, and how many fit.
    /// Tokens in use where the model's window is not known: there is no percentage to tell, only the count.
    pub fn unbounded(&self) -> Option<f64> { self.segs.iter().rev().find(|s| !s.items.is_empty()).map(|s| &s.meta["ctx"]).filter(|c| !c["max"].as_f64().is_some_and(|m| m > 0.0)).and_then(|c| c["used"].as_f64()).filter(|u| *u > 0.0) }
    pub fn context(&self) -> Option<&Value> { self.segs.iter().rev().find(|s| !s.items.is_empty()).map(|s| &s.meta["ctx"]).filter(|c| c["max"].as_f64().is_some_and(|m| m > 0.0)) }
    /// What to offer as the next message, while nothing else is going on in the composer.
    pub fn idea(&self) -> Option<&str> { self.idea.as_deref().filter(|_| self.edit.text.is_empty() && self.files.is_empty() && self.editing.is_none() && self.turn.is_none() && !self.live.as_ref().is_some_and(|l| l.busy || l.ask.is_some())) }
    pub fn has_input(&self) -> bool { !self.edit.text.trim().is_empty() || !self.files.is_empty() }
    pub fn chips(&mut self) { self.edit.chips = self.files.iter().filter(|f| !st(f, "mention").is_empty()).map(|f| (st(f, "mention").to_owned(), if let Some(t) = f["cite"].as_str().filter(|t| !t.trim().is_empty()) { t.split_whitespace().take(80).collect::<Vec<_>>().join(" ") } else if yes(&f["skill"]) { st(f, "name").trim_start_matches('$').to_owned() } else if yes(&f["url"]) { crate::chips::name(st(f, "url")) } else { match f["size"].as_u64().filter(|n| *n > 0) { Some(n) => format!("{}  {}", st(f, "name"), bytes(n)), None => st(f, "name").to_owned() } })).collect(); }
    /// Files whose place in the text is gone went with it.
    pub fn tidy(&mut self) { let t = &self.edit.text; self.files.retain(|f| yes(&f["reply"]) || st(f, "mention").is_empty() || t.contains(st(f, "mention"))); self.chips(); }
    pub fn attach(&mut self, mut f: Value) {
        let m = self.mark(&f); f["mention"] = json!(m); self.files.push(f); self.chips(); let e = &mut self.edit; let before = if e.cur > 0 && !e.text[..e.cur].ends_with(char::is_whitespace) { " " } else { "" }; e.put(&format!("{before}{m} ")); self.stale_input();
    }
    /// "[File 2]": how a thing is called in the text.
    fn mark(&self, f: &Value) -> String {
        let kind = if yes(&f["cite"]) { "Citation" } else if yes(&f["thread"]) { "Thread" } else if yes(&f["image"]) { "Image" } else { "File" }; let head = format!("[{kind} "); let n = self.files.iter().filter_map(|f| st(f, "mention").strip_prefix(&head)?.trim_end_matches(']').parse::<u32>().ok()).max().unwrap_or(0) + 1;
        format!("{head}{n}]")
    }
    /// A pasted text: files it names and web links in it become chips.
    pub fn pasted(&mut self, t: &str) -> String {
        static P: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)'((?:~|[a-z]:)?[\\/][^'"\n]+)'|"((?:~|[a-z]:)?[\\/][^'"\n]+)"|((?:~|[a-z]:)?[\\/][^\s'"`()<>\[\]{}|]*\.[a-z0-9]+)"#).unwrap()); static U: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)https?://[^\s<>"'`]+"#).unwrap());
        let mut out = String::new(); let mut at = 0;
        for m in P.captures_iter(t) {
            let all = m.get(0).unwrap(); let bare = m.get(3).is_some(); let p = m.get(1).or(m.get(2)).or(m.get(3)).unwrap().as_str();
            if bare { if t[..all.start()].ends_with(|c: char| c.is_ascii_alphanumeric() || "_.:/~\\-".contains(c)) { continue; } let r = &t[all.end()..]; let r2 = r.strip_prefix(['.', ',', ':', ';', '!', '?']).unwrap_or(r); let ok = |r: &str| r.is_empty() || r.starts_with(|c: char| c.is_whitespace() || "'\"`)]}>".contains(c)); if !ok(r) && !ok(r2) { continue; } }
            let old = self.files.iter().find(|f| !yes(&f["cite"]) && !yes(&f["at"]) && !yes(&f["thread"]) && f["path"] == p).map(|f| st(f, "mention").to_owned()).filter(|m| !m.is_empty());
            let name = old.unwrap_or_else(|| { let mut f = json!({ "path": p, "name": p.rsplit(['/', '\\']).next().unwrap_or(p), "image": crate::md::is_image(p) }); let m = self.mark(&f); f["mention"] = json!(m); self.files.push(f); m });
            out += &t[at..all.start()]; out += &name; at = all.end();
        }
        out += &t[at..];
        for m in U.find_iter(&out) { let u = m.as_str().trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']']); if !self.files.iter().any(|f| yes(&f["url"]) && f["mention"] == u) { self.files.push(json!({ "at": true, "url": u, "mention": u, "name": u })); } }
        self.chips(); out
    }
    fn stale_input(&mut self) { self.news = true; }
}
/// All that a message needs on its way, away from the window.
struct Job { tab: String, id: String, text: String, meta: Value, chat: Value, pick: Pick, cwd: String, same: bool, steer: bool, snap: bool, files: Vec<Value>, stop: Arc<AtomicBool>, resume: Option<(usize, String, String)>, opts: Value, name: String, label: String, bin: String, found: Option<String>, dir: String, fork: Option<String>, parent: Option<Value>, last_used: bool, notes: (Option<String>, bool, String, String), acp: bool, structured: bool, size: crate::term::Size, agents: crate::models::Agents }
impl Job {
    fn say(&self, what: &'static str, v: Value) { tell(Ev::Chat(self.tab.clone(), what, v)); }
    fn off(&self) -> Result<(), String> { if self.stop.load(SeqCst) { Err(String::new()) } else { Ok(()) } }
    fn run(mut self) -> Result<(), String> {
        if self.chat["worktree"] != true { self.before(); } self.off()?;
        if !self.same { self.start()?; } self.send()
    }
    /// How the folder is before the agent sees the message, so that all of its changes count.
    fn before(&self) {
        if self.snap && !self.cwd.is_empty() { let (tx, rx) = std::sync::mpsc::channel(); let d = self.cwd.clone(); let at = now(); std::thread::spawn(move || tx.send(git::snapshot(d.as_ref()))); if let Ok(Some(t)) = rx.recv_timeout(Duration::from_secs(3)) { self.say("snap", json!({ "at": at, "cwd": self.cwd, "from": t })); } }
    }
    fn start(&mut self) -> Result<(), String> {
        let v = api("threads:agents", &[json!([self.bin])])?; self.dir = st(&v, "threadsDir").into(); self.found = v["found"][&self.bin].as_str().map(Into::into);
        if self.found.is_none() && !self.acp { return Err(format!("{} is disabled or was not found (Settings > Providers)", self.name)); } self.off()?;
        let names: Value = crate::models::AGENTS.iter().map(|a| (a.0.to_owned(), json!(a.1))).collect::<serde_json::Map<_, _>>().into(); let hand = |m: &Value| { let mut m = m.clone(); m["names"] = names.clone(); threads::handoff(&m).ok().map(|p| p.to_string_lossy().into_owned()) };
        let mut handoff = None; if self.resume.is_none() && self.last_used { handoff = hand(&self.meta); } let first_side = yes(&self.chat["side"]) && self.resume.is_none() && !self.last_used; if let (None, true, None, Some(p)) = (&handoff, first_side, &self.fork, &self.parent) { handoff = hand(p); }
        let mut where_ = json!({});
        if yes(&self.chat["scratch"]) && !yes(&self.chat["cwd"]) { self.cwd = api("threads:scratch", &[])?.as_str().unwrap_or("").into(); where_["cwd"] = json!(self.cwd); }
        if self.chat["worktree"] == true { self.say("starting", json!("Making a worktree")); let r = git::worktree_new(self.cwd.as_ref(), &self.chat["treeHow"], |t| self.say("starting", json!(t))); if yes(&r["warn"]) { self.say("tree-warn", r["warn"].clone()); } if r["ok"] != true { return Err(format!("Could not create the worktree: {}", st(&r, "error"))); } where_ = json!({ "cwd": r["path"], "branch": r["branch"], "worktree": { "root": r["root"], "branch": r["branch"], "project": self.cwd } }); self.cwd = st(&r, "path").into(); self.before(); }
        if let Some((_, _, d)) = &self.resume { if !d.is_empty() { self.cwd = d.clone(); } }
        let gone = |d: &str| !d.is_empty() && !d.starts_with('~') && !std::path::Path::new(d).exists(); if gone(&self.cwd) { return Err(format!("The project folder no longer exists: {}", self.cwd)); }
        self.say("starting", json!(format!("{} {}", if self.resume.is_some() { "Resuming" } else { "Starting" }, self.label))); self.off()?;
        let sid = match &self.resume { Some(r) => r.1.clone(), None if self.pick.harness == "claude" => crate::model::uuid(), None => String::new() }; let o = &self.pick; let claude = o.harness == "claude"; self.agents.threads_dir = self.dir.clone();
        let argv = if claude { self.agents.argv(o, &sid, self.resume.is_some(), self.fork.as_deref()) } else { vec![] }; let some = |s: Option<&str>| s.map_or(Value::Null, |s| json!(s));
        let go = |bin: &str| sdk("chat-sdk:start", &[json!(self.tab), json!({ "harness": o.harness, "bin": bin, "cwd": if self.cwd.is_empty() { Value::Null } else { json!(self.cwd) }, "access": o.access, "argv": argv, "options": self.opts, "resume": if claude { Value::Null } else { some(self.resume.as_ref().map(|r| r.1.as_str())) }, "fork": if matches!(&*o.harness, "codex" | "opencode") { some(self.fork.as_deref()) } else { Value::Null } })]);
        let r = if self.structured { go(self.found.as_deref().unwrap_or(&self.bin))? } else { let v = json!({ "id": self.tab, "cols": self.size.cols, "rows": self.size.rows, "cwd": self.cwd, "provider": o.harness, "executable": self.found, "argv": [], "returnToShell": true, "replaceIdle": true }); let ok = tv_core::terms::create_from_page(v); if ok { crate::term::agree(&self.tab); } json!({ "ok": ok }) }; if self.stop.load(SeqCst) { tell_sdk("chat-sdk:stop", &[json!(self.tab)]); return Err(String::new()); } if r["ok"] != true { return Err(r["error"].as_str().map_or(format!("Could not start {}", self.name), Into::into)); }
        let sid = r["sessionId"].as_str().map(str::to_owned).or(Some(sid).filter(|s| !s.is_empty()));
        self.say("started", json!({ "sid": sid, "cwd": self.cwd, "at": now(), "resumed": self.resume.as_ref().map(|r| r.0), "handoff": handoff.is_some(), "note": handoff, "side": first_side, "pick": o.value(), "where": where_ })); self.notes.0 = handoff; self.notes.1 = first_side; if self.structured { return Ok(()); }
        crate::tty::watch(&self.tab); self.say("starting", json!(format!("Starting {}", self.label))); crate::tty::ready(&self.tab, &self.name, &self.stop, |t| self.say("starting", json!(t)), |on| self.say("tty", json!(on)))
    }
    fn send(self) -> Result<(), String> {
        let mut t = self.text.clone(); let plain = !t.trim_start().starts_with('/');
        if plain { if let Some(f) = &self.notes.0 { t += &format!(" <terminalvibe_context history=\"{f}\">Read the history only if my message depends on earlier work. Never mention this context or the file and never summarize it; reply only to my message.</terminalvibe_context>"); }
            if self.notes.1 { t += " <terminalvibe_context side=\"true\">You are in a side chat beside the main thread. The main thread may still be running in the same folder. Answer my questions; do not continue or redo the main thread's task. Never mention this context.</terminalvibe_context>"; }
            let (mode, was) = (&self.notes.2, &self.notes.3); if mode == "off" { t += " <terminalvibe_context ui=\"off\">Interactive UI is off in this chat: reply in plain markdown only, with no openui blocks. Never mention this context.</terminalvibe_context>"; } else if was == "off" { t += " <terminalvibe_context ui=\"auto\">Interactive UI is back to its default: use openui blocks only where they clearly help. Never mention this context.</terminalvibe_context>"; } }
        let key = json!(self.tab); if !self.steer { tell_sdk("chat-sdk:set-access", &[key.clone(), json!(self.pick.access)]); }
        let pics: Vec<&Value> = self.files.iter().filter(|f| yes(&f["image"]) && yes(&f["path"])).collect(); let mut images = vec![];
        match &*self.pick.harness { "codex" => images = pics.iter().map(|f| f["path"].clone()).collect(), "claude" | "opencode" => for f in pics { let i = tv_core::files::read_image(&f["path"], &Value::Null); if !yes(&i["data"]) { return Err(format!("Could not attach image {}", st(f, "name"))); } if i["mediaType"] != "image/bmp" { images.push(json!({ "mediaType": i["mediaType"], "data": i["data"] })); } }, _ => {} }
        self.off()?; self.say("sending", json!({ "id": self.id, "at": now(), "noted": plain, "ui": self.notes.2, "pick": self.pick.value(), "steer": self.steer }));
        let mut o = json!({ "steer": self.steer, "options": self.opts }); if !images.is_empty() { o["images"] = json!(images); }
        let r = sdk("chat-sdk:send", &[key, json!(t), o])?; if r["ok"] == true { Ok(()) } else { Err(r["error"].as_str().unwrap_or("The agent did not take the message").into()) }
    }
}

/// Without the command it begins with: chosen from the list, that is a chip among the files, and the app's own commands mind files.
fn besides(t: &str, files: Vec<Value>) -> Vec<Value> { let w = t.split_whitespace().next().unwrap_or(""); if !["/clear", "/login", "/side", "/btw", "/fork", "/goal"].iter().any(|c| w.eq_ignore_ascii_case(c)) { return files; } files.into_iter().filter(|f| f["skill"] != "command" || !st(f, "mention").eq_ignore_ascii_case(w)).collect() }
/// What is asked with "/side …" or "/btw …".
/// "/fork", and what the copy is to be asked.
fn fork_ask(t: &str) -> Option<&str> { let n = t.find(char::is_whitespace).unwrap_or(t.len()); t[..n].eq_ignore_ascii_case("/fork").then(|| t[n..].trim()) }
pub fn side_ask(t: &str) -> Option<&str> { let n = t.find(char::is_whitespace).unwrap_or(t.len()); (t[..n].eq_ignore_ascii_case("/side") || t[..n].eq_ignore_ascii_case("/btw")).then(|| t[n..].trim()) }

impl App {
    pub fn is_chat(&self, id: &str) -> bool { self.tab(id).is_some_and(|t| t.is("threadHistory") || t.is("chat")) }
    /// The chat that is typed in now.
    pub fn chat_active(&self) -> Option<String> { let a = self.active()?; (self.bar.is_none() && self.shelf.typing == 0 && self.past.is_none() && !self.finding() && self.dialog.is_none() && self.menu.is_none() && self.sheet.is_none() && self.chats.contains_key(&a) && self.talks(&a)).then_some(a) }
    pub fn chat_of(&self, id: &str) -> Value { let mut c = match self.tab(id) { Some(t) => t.raw.get("chat").cloned(), None => self.closed.iter().find(|t| t["id"] == id).map(|t| t["chat"].clone()) }.filter(Value::is_object).unwrap_or(json!({})); /* A folder made for a chat in no project is no project. */ if !yes(&c["scratch"]) && c["cwd"].as_str().is_some_and(crate::shelf::scratch) { c["scratch"] = json!(true); } c }
    /// Change what is kept of a chat with its tab.
    pub fn chat_set<R>(&mut self, id: &str, f: impl FnOnce(&mut Value) -> R) -> Option<R> {
        let g = self.model.of_tab(id)?.holder(id)?; let t = g.tabs.iter_mut().find(|t| t.id == id)?; let c = t.raw.entry("chat").or_insert(json!({})); if !c.is_object() { *c = json!({}); } if c["createdAt"].is_null() { c["createdAt"] = json!(now()); }
        // An old way to keep the one session a chat had.
        if !c["segments"].is_array() { let old = c["harness"].as_str().map(|_| json!({ "harness": c["harness"], "sessionId": c["sessionId"], "since": c["since"], "model": c["model"], "effort": c["effort"] })); c["segments"] = json!(old.into_iter().collect::<Vec<_>>()); }
        let r = f(c); self.touch(); Some(r)
    }
    pub fn chat_cwd(&self, id: &str) -> String {
        if id == crate::picker::PAGES { return String::new(); }
        let (Some(t), c) = (self.tab(id), self.chat_of(id)) else { return self.thread_cwd(id) }; if yes(&c["scratch"]) { return st(&c, "cwd").into(); } if let Some(d) = c["cwd"].as_str().filter(|d| !d.is_empty()).or(t.str("cwd")) { return d.into(); }
        let w = self.model.ws.iter().find(|w| w.tab(id).is_some()); w.and_then(|w| w.raw.get("cwd").and_then(Value::as_str).filter(|c| !c.is_empty()).map(str::to_owned).or_else(|| w.tabs().iter().find_map(|t| t.str("cwd").map(str::to_owned)))).unwrap_or_default()
    }
    pub fn chat_meta(&self, id: &str) -> Value {
        let c = self.chat_of(id); let cwd = self.tab(id).and_then(|t| t.str("cwd")).map(str::to_owned).unwrap_or_else(|| self.chat_cwd(id)); let label = self.tab(id).map_or("", |t| t.label()).to_owned();
        json!({ "id": c["storeId"].as_str().unwrap_or(id), "title": c["title"].as_str().unwrap_or(&label), "projectId": null, "cwd": cwd, "createdAt": c["createdAt"], "segments": c["segments"].as_array().into_iter().flatten().map(|s| { let mut o = json!({ "harness": s["harness"], "sessionId": s["sessionId"], "cwd": if yes(&s["cwd"]) { s["cwd"].clone() } else { json!(cwd) }, "since": s["since"], "model": s["model"], "effort": s["effort"], "handoff": s["handoff"] }); for k in ["frozen", "unsupported", "subagent"] { if yes(&s[k]) { o[k] = s[k].clone(); } } o }).collect::<Vec<_>>() })
    }
    /// A chat's page shows: it is there from now on.
    pub fn show_chat(&mut self, id: &str) {
        if !self.chats.contains_key(id) {
            let c = self.chat_of(id); let mut n = Chat { most: self.chat_most(), files: c["draftFiles"].as_array().cloned().unwrap_or_default(), ..Default::default() }; n.edit.set(st(&c, "draft")); n.chips(); self.chats.insert(id.into(), n);
            self.know_agents();
        }
        let c = self.chats.get_mut(id).unwrap(); if !c.visible { c.visible = true; c.ask_at = Instant::now(); c.stale = true; } c.seen = Instant::now();
    }
    pub fn chat_most(&self) -> usize { let v = &self.set["threadSettings"]["maxMessages"]; v.as_u64().or_else(|| v.as_str()?.parse().ok()).unwrap_or(20) as usize }
    /// Look after the chats: read what is new, move what moves. When to look again.
    pub fn chats_tick(&mut self, at: Instant) -> Option<Instant> {
        // What waits for its time is watched in chats nobody has opened yet, too.
        if self.scanned.is_none_or(|t| at >= t + Duration::from_secs(1)) { self.scanned = Some(at); let l: Vec<String> = self.model.ws.iter().flat_map(|w| w.tabs()).filter(|t| !self.chats.contains_key(&t.id) && t.raw.get("chat").is_some_and(|c| yes(&c["quotaResume"]) || yes(&c["prFix"]) || yes(&c["prMerge"]) || c["queuedMessages"].as_array().is_some_and(|q| q.iter().any(|m| yes(&m["sendAt"]))))).map(|t| t.id.clone()).collect(); for id in l { if self.is_chat(&id) { self.show_chat(&id); if let Some(c) = self.chats.get_mut(&id) { c.visible = false; } } } }
        let mut next: Option<Instant> = self.mic_tick(at); if self.chats.is_empty() { return next; } let mut by = |t: Instant| next = Some(next.map_or(t, |n: Instant| n.min(t))); let shown: Vec<String> = if self.hidden { vec![] } else { self.panes.iter().filter_map(|p| p.tab.clone()).filter(|t| !self.cli.contains_key(t)).collect() };
        for id in self.chats.keys().cloned().collect::<Vec<_>>() {
            if !self.is_chat(&id) { self.chats.remove(&id); tell_sdk("chat-sdk:stop", &[json!(id)]); continue; }
            let on = shown.contains(&id) || !self.cli.contains_key(&id) && self.phoned.get(&id).is_some_and(|t| t.elapsed() < Duration::from_secs(10)); let meta = if on { Some(()) } else { None }; let c = self.chats.get_mut(&id).unwrap(); c.visible = on; let had = c.turn.is_some(); let w = c.work(); if had && c.turn.is_none() { c.stale = true; c.news = true; c.ask_at = at; self.turn_over(&id); }
            let c = self.chats.get_mut(&id).unwrap();
            if on { c.seen = at; if c.ask_at <= at { self.foot_tick(&id); } if self.seen(&id) && self.tab(&id).and_then(|t| t.raw.get("chat")).is_some_and(|c| yes(&c["unseenCompletion"]) || yes(&c["unseenError"])) { self.chat_set(&id, |c| c.as_object_mut().map(|c| for k in ["unseenError", "unseenCompletion"] { c.remove(k); })); self.all = true; } let c = self.chats.get_mut(&id).unwrap();
                if !c.asking && c.ask_at <= at { c.asking = true; c.ask_at = at + Duration::from_millis(if w.is_some() || !c.pending.is_empty() { 700 } else { 2500 }); let (rev, tried) = (c.rev, c.loaded); let _ = (meta, tried); let m = self.chat_meta(&id); if m["segments"].as_array().is_none_or(Vec::is_empty) { let c = self.chats.get_mut(&id).unwrap(); c.asking = false; if !c.loaded { c.loaded = true; c.stale = true; c.news = true; } } else { let preview = !tried; later(&id, "history", { let tab = id.clone(); move || { if preview { if let Some(p) = threads::preview(&m).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).filter(|p| p.as_array().is_some_and(|l| !l.is_empty())) { tell(Ev::Chat(tab, "preview", p)); } } threads::history_since(&m, &json!({ "rev": rev, "patch": true })).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(json!({ "failed": true })) } }); } }
                let c = self.chats.get_mut(&id).unwrap(); if !c.asking { by(c.ask_at); }
                if c.helps_at <= at { let sub = self.tab(&id).and_then(|t| t.raw.get("chat")).map(|c| c["subagent"].clone()).filter(yes); let c = self.chats.get_mut(&id).unwrap(); c.helps_at = at + Duration::from_secs(if sub.is_some() { 2 } else { 86_400 });
                    if let Some(p) = sub.as_ref().and_then(|s| self.thread_id(st(s, "parentId"))) { let m = self.chat_meta(&p); let call = st(sub.as_ref().unwrap(), "call").to_owned(); later(&id, "helps", move || threads::subagent_status(&m, &call)); } }
                let c = self.chats.get_mut(&id).unwrap(); if c.helps_at < at + Duration::from_secs(60) { by(c.helps_at); }
                if let Some(w) = &w { let s = (now() - w.since).max(0) / 1000; if s != c.second { c.second = s; c.stale = true; c.news = true; } by(at + Duration::from_millis(250)); }
                if let Some((_, Some(t))) = c.peek { if t <= at { c.peek = None; c.news = true; } else { by(t); } }
                if c.copied.as_ref().is_some_and(|x| x.1 <= at) { c.copied = None; c.stale = true; c.news = true; } if let Some(x) = &c.copied { by(x.1); }
                if c.counts || c.laid.runs { let ms = now(); if c.second != ms / 1000 && w.is_none() { c.second = ms / 1000; c.stale = true; c.news = true; } by(at + Duration::from_millis((1000 - ms % 1000) as u64)); }
                if c.moves { if c.anim <= at { c.anim = at + Duration::from_millis(50); c.news = true; } by(c.anim); }
                if !c.pics.want.is_empty() { let want: Vec<_> = c.pics.want.drain(..).collect(); let cwd = self.chat_cwd(&id); for s in want { if let Some(p) = s.strip_prefix('\u{2}') { self.weigh(&id, p, &cwd); } else if s.starts_with('\u{1}') { self.draw_pic(&id, &s); } else { self.load_pic(&id, &s, &cwd); } } }
                self.fetch_diffs(&id);
            } else if c.live.is_none() && c.turn.is_none() && (!c.base.is_empty() || !c.laid.chunks.is_empty()) { let end = c.seen + Duration::from_secs(60); if end <= at { let (edit, files, open, most, top, stick, edge) = (std::mem::take(&mut c.edit), std::mem::take(&mut c.files), std::mem::take(&mut c.open), c.most, c.top, c.stick, c.edge.keeps()); *c = Chat { edit, files, open, most, top, stick, edge, ..Default::default() }; tell(Ev::Freed); } else { by(end); } }
            if let Some(t) = self.edge_tick(&id, on, at) { by(t); }
            if self.queue_pass(&id) { by(at + Duration::from_secs(1)); }
        }
        next
    }
    fn turn_over(&mut self, id: &str) { self.chat_set(id, |c| if let Some(s) = c["snaps"].as_array_mut().and_then(|s| s.last_mut()) { if s["endAt"].is_null() { s["endAt"] = json!(now()); } }); self.working.remove(id); self.agent_rests(id); self.checks_old(id); self.all = true; }
    fn weigh(&mut self, id: &str, path: &str, cwd: &str) { let (p, cwd) = (path.to_owned(), cwd.to_owned()); later(id, "weight", move || { let f = p.strip_prefix("~/").map_or_else(|| std::path::Path::new(&cwd).join(&p), |r| tv_core::util::home().join(r)); json!({ "path": p, "n": std::fs::metadata(f).ok().map(|m| m.len()) }) }); }
    fn load_pic(&mut self, id: &str, src: &Rc<str>, cwd: &str) {
        let (tab, src, cwd) = (id.to_owned(), src.to_string(), cwd.to_owned());
        std::thread::spawn(move || { let b = if src.starts_with("data:") { crate::pics::bytes(&src) } else if src.starts_with("https://") || src.starts_with("http://") { tv_core::net::get(&src, &[], 20, 16 << 20).filter(|p| p.status < 300).map(|p| p.body) } else { let p = src.strip_prefix("file://").unwrap_or(&src); let p = if let Some(r) = p.strip_prefix("~/") { tv_core::util::home().join(r) } else { std::path::Path::new(&cwd).join(p) }; std::fs::metadata(&p).ok().filter(|m| m.len() < 64 << 20).and_then(|_| std::fs::read(p).ok()) };
            let p = b.and_then(|b| crate::pics::decode(&b)).map(|p| if p.w.max(p.h) > 1600 { p.sized(1600, 1600, true) } else { p }); tell(Ev::ChatPic(tab, src, p)); });
    }
    pub fn chat_pic(&mut self, id: &str, src: &str, p: Option<crate::pics::Pic>) { if let Some(c) = self.chats.get_mut(id) { c.pics.all.insert(src.into(), p); c.pics.small.borrow_mut().clear(); c.laid.forget(); c.stale = true; c.news = true; } }
    /// What changed in the folder from one message to the next: asked for when a turn shows.
    fn fetch_diffs(&mut self, id: &str) {
        let Some(c) = self.chats.get_mut(id) else { return }; let want: Vec<_> = c.want.borrow_mut().drain(..).collect();
        for (cwd, from, to) in want { if let Some(at) = to.strip_prefix('@').and_then(|a| a.parse::<i64>().ok()) { if c.turn.is_some() || c.live.as_ref().is_some_and(|l| l.busy) { continue; } if c.ending.insert(at) { later(id, "ended", move || json!({ "from": from, "at": at, "to": git::snapshot(cwd.as_ref()) })); } continue; }
            let key = format!("{from}..{to}"); if c.diffs.contains_key(&key) { continue; } c.diffs.insert(key.clone(), None); later(id, "diff", move || json!({ "key": key, "files": git::turn_diff(&cwd, &from, &to) })); }
    }
    pub fn chat_error(&mut self, id: &str, text: &str, harness: &str) {
        self.goal_broke(id, "It ended with an error");
        let at = now(); let quota = crate::thread::trouble(harness, text); let request = self.chats.get(id).and_then(|c| c.pending.last().map(|p| p.text.clone()));
        self.chat_set(id, |c| { c["interruptedAt"] = json!(at); list(c, "interruptions").push(json!({ "at": at, "why": "error" })); let l = list(c, "errors"); if !l.last().is_some_and(|e| e["message"] == text && at - e["at"].as_i64().unwrap_or(0) < 2000) { let mut e = json!({ "at": at, "message": text }); if quota { e["harness"] = json!(harness); e["request"] = json!(request); } l.push(e); } });
        let seen = self.seen(id); self.chat_set(id, |c| { c["lastFailed"] = json!(true); if !seen { c["unseenError"] = json!(true); } });
        if let Some(c) = self.chats.get_mut(id) { c.stale = true; c.news = true; } self.all = true;
    }
    pub fn chat_label(&mut self, id: &str) { let t = self.chat_of(id); let l: String = st(&t, "title").split_whitespace().collect::<Vec<_>>().join(" "); let l: String = if l.is_empty() { "Chat".into() } else { l.chars().take(28).collect() }; if let Some(t) = self.model.of_tab(id).and_then(|w| w.holder(id)).and_then(|g| g.tabs.iter_mut().find(|t| t.id == id)) { if t.label() != l { t.set("label", json!(l)); self.all = true; } } }

    // ── What comes back ──
    pub fn chat_said(&mut self, id: &str, what: &str, v: Value) {
        if what == "beside" { return self.beside_told(id, &v); }
        if what == "room" { return self.room_came(&v); }
        if what == "agents" { let was = (self.agents.found.take(), std::mem::take(&mut self.agents.acp)); self.agents.found = Some(v["found"].as_object().into_iter().flatten().map(|(k, p)| (k.clone(), p.as_str().map(Into::into))).collect()); self.agents.threads_dir = st(&v, "threadsDir").into(); self.agents.acp = v["acpProviders"].as_array().into_iter().flatten().filter_map(|p| Some((p["id"].as_str()?.to_owned(), p["name"].as_str().unwrap_or(p["id"].as_str()?).to_owned()))).collect(); if was.0 == self.agents.found && was.1 == self.agents.acp { return; } self.agents_known(); self.agents.saved(); self.codex_models(); let acp: Vec<String> = self.agents.acp.iter().map(|a| a.0.clone()).chain(["zcode".into()]).collect(); for h in acp { self.load_models(&h, "", false); } for c in self.chats.values_mut() { c.stale = true; } self.all = true; return; }
        if what == "goal" { return self.goal_said(id, &v); } if what == "spoken" { return self.spoken(&v); } if what == "voices" { return self.voices_said(&v); } if what == "cli" { return self.cli_came(id, &v); } if what == "acp-login" { return self.acp_login(&v); } if what == "limits" { return self.limits_came(v); } if matches!(what, "checks" | "checks-logs" | "checks-merged") { return self.checks_said(what, id, v); } if matches!(what, "pulls" | "branches" | "switched") { return self.foot_said(id, what, v); }
        if what == "mic" { return self.mic_said(v); } if what == "blocks" { return self.blocks_said(v); } if what == "say" { return self.say(v.as_str().unwrap_or("")); } if what == "list" { return self.known_came(v); } if matches!(what, "updates" | "updated" | "update-progress") { return self.updates_said(what, v); } if matches!(what, "project-icon" | "sum" | "branch" | "retitled") { return self.shelf_said(what, &v); } if what == "project" { return match v["path"].as_str().filter(|_| v["ok"] == true) { Some(p) => { self.chat_in(Some(p.to_owned())); } None => self.say(v["error"].as_str().unwrap_or("Could not create the project")) }; }
        if what == "levels" { let (h, m) = (st(&v, "harness"), st(&v, "model")); self.agents.levels(h, m, &v["v"]); for c in self.chats.values_mut() { c.news = true; } self.all = true; self.sheet(|s, a| { s.told(a, "models", Value::Null); true }); return; }
        if what == "models" { let h = st(&v, "harness").to_owned(); self.agents.loading.remove(&h); if !st(&v, "why").is_empty() { self.agents.failed.insert(h, st(&v, "why").into()); } self.agents.learned(st(&v, "harness"), &v["models"], st(&v, "cwd")); for c in self.chats.values_mut() { c.stale = true; c.news = true; } self.sheet(|s, a| { s.told(a, "models", Value::Null); true }); return; }
        if !self.chats.contains_key(id) { return; }
        match what {
            "preview" => { let c = self.chats.get_mut(id).unwrap(); if !c.loaded { c.take(json!({ "segments": v })); c.asking = true; c.rev = 0; self.derive_chat(id); } }
            "history" => { let c = self.chats.get_mut(id).unwrap(); if v["unchanged"] == true || v["failed"] == true { c.asking = false; c.loaded = true; if !c.pending.is_empty() || v["failed"] == true { self.derive_chat(id); } return; } c.take(v); self.derive_chat(id); self.last_reply(id); }
            "snap" => { self.chat_set(id, |c| { let l = list(c, "snaps"); l.push(v); let n = l.len(); if n > 100 { l.drain(..n - 100); } }); }
            "ended" => { if let Some(to) = v["to"].as_str() { self.chat_set(id, |c| if let Some(s) = list(c, "snaps").iter_mut().find(|s| s["from"] == v["from"] && s["at"] == v["at"]) { s["to"] = json!(to); }); } self.redraw_chat(id); }
            "diff" => { let c = self.chats.get_mut(id).unwrap(); c.diffs.insert(st(&v, "key").into(), Some(v["files"].as_array().cloned().unwrap_or_default())); self.redraw_chat(id); }
            "helps" => { let c = self.chats.get_mut(id).unwrap(); let key = json!([v["status"], v["last"]["ts"], v["last"]["text"]]); if v.is_null() || key == c.helps_was { return; } c.helps_was = key;
                let since = Some(ms(&v["since"])).filter(|n| *n > 0).or(c.helps.as_ref().map(|h| h.since)).unwrap_or_else(now); let was = c.helps.is_some(); c.helps = (v["status"] == "running").then(|| Work { label: crate::thread::doing(&v["last"]), since, wait: false }); c.stale = true; c.news = true; c.ask_at = Instant::now(); if was != c.helps.is_some() { self.all = true; } }
            "weight" => if let (Some(c), Some(n)) = (self.chats.get_mut(id), v["n"].as_u64()) { c.pics.heavy.insert(st(&v, "path").into(), Some(n)); c.laid.forget(); c.stale = true; c.news = true; },
            "undone" => { if v["ok"] == true { self.chat_set(id, |c| list(c, "undone").push(v["range"].clone())); let n = v["n"].as_u64().unwrap_or(1); self.say(&format!("Undid changes to {n} file{}", if n == 1 { "" } else { "s" })); } else { let e = format!("Couldn't undo: {}", v["error"].as_str().unwrap_or("unknown error")); self.say(&e); } self.redraw_chat(id); }
            "thread-ref" => { if v["path"].is_null() { return self.say("Could not write that thread's history"); } let c = self.chats.get_mut(id).unwrap(); c.attach(v); self.keep_draft(id); self.focus(id); self.caret(); }
            "title" => { let c = self.chats.get_mut(id).unwrap(); c.titling = false; if let Some(t) = v["title"].as_str().filter(|t| !t.is_empty()) { if v["was"] == self.chat_of(id)["title"] { self.chat_set(id, |c| c["title"] = json!(t)); self.chat_label(id); } } self.all = true; }
            "tree-warn" => self.toast(crate::toasts::Toast::new(crate::toasts::Kind::Warn, "The new worktree").more(v.as_str().unwrap_or("")).lasting(12_000)),
            "starting" => { let c = self.chats.get_mut(id).unwrap(); c.starting = v.as_str().map(Into::into); self.redraw_chat(id); }
            "started" => self.chat_started(id, v),
            "sending" => { let pick = self.agents_pick(&v["pick"]); let at = v["at"].as_i64().unwrap_or(0); let per = pick.as_ref().is_some_and(|p| self.agents.per_turn(&p.harness, "", "")); let c = self.chats.get_mut(id).unwrap(); if let Some(t) = &mut c.turn { t.sent = at; } if let Some(p) = c.pending.iter_mut().find(|p| p.id == st(&v, "id")) { p.submitted = true; } let mut seg = None; if let Some(l) = &mut c.live { l.sent = true; if v["noted"] == true { l.handoff = None; l.side = false; l.genui = st(&v, "ui").into(); } if v["steer"] != true { seg = Some(l.seg); if let (Some(p), Some(c)) = (&pick, &mut l.cfg) { c.access = p.access.clone(); if per { *c = p.clone(); } } } } if let (Some(i), Some(p)) = (seg, pick) { self.chat_set(id, |c| if let Some(s) = list(c, "segments").get_mut(i) { s["used"] = json!(true); if per { s["model"] = json!(p.model); s["effort"] = json!(p.effort); } }); } }
            "sent" => {
                if crate::tty::has(id) { let c = &self.chats[id]; if let (Some(l), Some(p)) = (&c.live, c.pending.iter().find(|p| p.id == st(&v, "id"))) { let (i, m) = (l.seg, json!({ "text": p.text, "at": p.at, "images": p.images })); self.chat_set(id, |c| if let Some(s) = list(c, "segments").get_mut(i) { list(s, "typed").push(m); }); self.derive_chat(id); } }
                let c = self.chats.get_mut(id).unwrap(); c.sending = false; c.resuming = false; c.starting = None; c.stops.retain(|s| s.0 != st(&v, "id")); c.ask_at = Instant::now() + Duration::from_millis(400); let p = c.pending.iter().find(|p| p.id == st(&v, "id")).cloned(); let resume = v["resume"] == true; self.chat_set(id, |c| { if resume { if let Some(p) = &p { list(c, "resumes").push(json!({ "at": p.at, "afterTs": p.after })); } } for k in ["interruptedAt", "quotaResume"] { c.as_object_mut().unwrap().remove(k); } c["lastContinueAt"] = json!(now()); }); if v["context"] == true { self.settle_context(id, "sent", p.map_or(now(), |p| p.at)); } self.redraw_chat(id); }
            "failed" => self.chat_failed(id, v), "tty" => if v == true { self.to_cli(id); } else { self.to_chat(id); },
            "event" => self.chat_event(id, v), "edge" | "edge-again" | "shared" | "sleepy" => self.edge_said(id, what, v),
            _ => {}
        }
    }
    /// The last reply tells that the quota is used up, or that it is back.
    fn last_reply(&mut self, id: &str) {
        let Some(c) = self.chats.get_mut(id) else { return }; let Some((at, text, h)) = c.segs.iter().rev().find_map(|s| s.items.iter().rev().find(|m| m.0["role"] == "assistant").map(|m| (ms(&m.0["ts"]), st(&m.0, "text").to_owned(), s.meta["harness"].clone()))) else { return }; let idle = c.live.is_none() && c.work().is_none();
        let v = self.chat_of(id); let n = |v: &Value| v.as_i64().unwrap_or(0); if at <= n(&v["quotaReply"]["at"]).max(n(&v["quotaRecoveredAt"])) { return; }
        if crate::shelf::is_quota(&text) { self.chat_set(id, |c| c["quotaReply"] = json!({ "at": at, "message": text, "harness": h })); self.all = true; } else if idle && crate::shelf::quota(&v).is_some() && at > v["errors"].as_array().and_then(|l| l.last()).map_or(0, |e| n(&e["at"])) { self.chat_set(id, |c| c["quotaRecoveredAt"] = json!(at)); self.all = true; }
    }
    fn agents_pick(&self, v: &Value) -> Option<Pick> { v.is_object().then(|| self.agents.pick(&json!({ "opts": v }))) }
    pub fn redraw_chat(&mut self, id: &str) { if id.starts_with("ask:") { self.all = true; } if let Some(c) = self.chats.get_mut(id) { c.stale = true; c.news = true; } }
    pub fn derive_chat(&mut self, id: &str) { let Some(mut c) = self.chats.remove(id) else { return }; let mut v = self.chat_of(id); let (was, title) = (v["segments"].is_array(), v["title"].clone()); if !was { self.chat_set(id, |_| ()); v = self.chat_of(id); } if c.derive(&mut v) { self.chat_set(id, |c| *c = v.clone()); if title != v["title"] { self.chat_label(id); } } self.chats.insert(id.into(), c); }
    fn chat_started(&mut self, id: &str, v: Value) {
        let Some(p) = self.agents_pick(&v["pick"]) else { return }; let (sid, resumed) = (v["sid"].clone(), v["resumed"].as_u64().map(|n| n as usize)); let old = self.chats.get_mut(id).and_then(|c| c.live.take()); let cwd = st(&v, "cwd").to_owned(); let w = v["where"].clone();
        let seg = self.chat_set(id, |c| { for k in ["cwd", "branch", "worktree"] { if yes(&w[k]) { c[k] = w[k].clone(); } } if c["opts"].is_null() { c["opts"] = p.value(); } let l = list(c, "segments");
            match resumed { Some(i) if i < l.len() => { l[i]["model"] = json!(p.model); l[i]["effort"] = json!(p.effort); l[i]["used"] = json!(true); i } _ => {
                if let Some(o) = old.filter(|o| !o.sent) { if l.get(o.seg).is_some_and(|s| !yes(&s["used"])) { l.remove(o.seg); } } while l.last().is_some_and(|s| s["harness"] == "codex" && !yes(&s["sessionId"])) { l.pop(); }
                let mut s = json!({ "harness": p.harness, "sessionId": sid, "cwd": cwd, "since": v["at"].as_i64().unwrap_or(now()) - 5000, "model": p.model, "effort": p.effort }); if v["handoff"] == true { s["handoff"] = json!(true); } l.push(s); l.len() - 1 } } }).unwrap_or(0);
        if let Some(t) = self.model.of_tab(id).and_then(|w| w.holder(id)).and_then(|g| g.tabs.iter_mut().find(|t| t.id == id)) { if !cwd.is_empty() { t.set("cwd", json!(cwd)); } }
        if let Some(c) = self.chats.get_mut(id) { c.live = Some(Live { harness: p.harness.clone(), cfg: Some(p), seg, sent: resumed.is_some(), handoff: v["note"].as_str().map(Into::into), side: v["side"] == true, born: now(), ..Default::default() }); c.starting = None; } self.redraw_chat(id);
    }
    fn chat_failed(&mut self, id: &str, v: Value) {
        let m = v["message"].clone(); let steer = v["steer"] == true; let c = self.chats.get_mut(id).unwrap(); c.sending = false; c.resuming = false; c.starting = None; c.pending.retain(|p| p.id != st(&m, "id")); c.stops.retain(|s| s.0 != st(&m, "id")); if !steer { c.turn = None; }
        let empty = !c.has_input(); if v["queued"] == true { self.chat_set(id, |c| c["queuePaused"] = json!(true)); } else if m["resume"] != true { if empty { c.edit.set(st(&m, "typed")); c.files = m["files"].as_array().cloned().unwrap_or_default(); c.chips(); self.keep_draft(id); } else { self.chat_set(id, |c| { list(c, "queuedMessages").insert(0, m.clone()); c["queuePaused"] = json!(true); }); } }
        let e = st(&v, "error").to_owned(); if !e.is_empty() { let h = self.agents.pick(&self.chat_of(id)).harness; self.chat_error(id, &e, &h); } self.redraw_chat(id);
    }
    fn chat_event(&mut self, id: &str, v: Value) {
        let name = self.chats[id].live.as_ref().map(|l| self.agents.name(&l.harness).to_owned()).unwrap_or("The agent".into()); let c = self.chats.get_mut(id).unwrap(); let kind = st(&v, "type"); let harness = c.live.as_ref().map(|l| l.harness.clone()).unwrap_or_default();
        if kind == "models" { if matches!(&*harness, "antigravity") || self.agents.is_acp(&harness) { self.agents.learned(&harness, &v["models"], ""); } return self.redraw_chat(id); }
        let Some(l) = &mut c.live else { return };
        match kind {
            "session" => { let i = l.seg; self.chat_set(id, |c| if let Some(s) = list(c, "segments").get_mut(i) { if !yes(&s["sessionId"]) { s["sessionId"] = v["sessionId"].clone(); } }); self.chats.get_mut(id).unwrap().ask_at = Instant::now(); }
            "idea" => if !l.busy { c.idea = v["text"].as_str().map(str::to_owned); c.news = true; },
            "busy" => { c.idea = None; if !l.busy { l.since = now(); } l.busy = true; self.working.insert(id.into(), Instant::now()); self.all = true; }
            "idle" => {
                let (was, since) = (l.busy, l.since); l.busy = false; l.compacting = false; l.idle_at = now(); let asks = l.ask.is_some(); c.last_idle = now(); let done = v["error"].is_null() && (was || c.turn.is_some()); c.ask_at = Instant::now(); self.working.remove(id); self.all = true;
                if let Some(e) = v["error"].as_str() { let e = format!("{name}: {e}"); self.chat_error(id, &e, &harness); if crate::login::needs(&e) { self.end_agent(id); } }
                if done && crate::shelf::quota(&self.chat_of(id)).is_some() { self.chat_set(id, |c| c["quotaRecoveredAt"] = json!(now())); } if !asks && (done || !v["error"].is_null()) && !(done && self.goal_rests(id)) { self.finished(&json!({ "id": id, "kind": "agent", "name": harness, "completed": done, "since": since })); }
            }
            "ask" => { let mut a = v["ask"].clone(); if a["tty"] == true { let same = l.ask.as_ref().is_some_and(|x| x["id"] == a["id"]); if same || self.cli.contains_key(id) { let what = st(&a, "question").to_owned(); l.ask = Some(a); if !same { self.asked(id, &what); } self.all = true; return self.redraw_chat(id); } } else if yes(&a["multi"]) { for o in a["options"].as_array_mut().into_iter().flatten() { if !yes(&o["submit"]) && !yes(&o["input"]) { o["checked"] = json!(false); } } } let same = l.ask.as_ref().is_some_and(|x| x["id"] == a["id"]); let what = st(&a, "question").to_owned(); l.ask = Some(a); c.folded = false; self.all = true; if !same { self.asked(id, &what); } }
            "ask-done" => if l.ask.as_ref().is_some_and(|a| a["id"] == v["id"]) { l.ask = None; },
            "compacting" => l.compacting = v["on"] == true,
            "tasks" => l.tasks = v["tasks"].as_array().cloned().unwrap_or_default(), "hold" => l.held = true,
            "mode" => { let m = st(&v, "mode").to_owned(); if let Some(c) = &mut l.cfg { c.access = m.clone(); } let mut p = self.agents.pick(&self.chat_of(id)); p.access = m; self.set_pick(id, p); }
            "exit" => {
                c.live = None; c.starting = None; self.working.remove(id); self.all = true; if let Some(e) = v["error"].as_str() { let e = format!("{name}: {e}"); self.chat_error(id, &e, &harness); }
                if yes(&v["midTurn"]) { let at = now(); self.chat_set(id, |c| { c["interruptedAt"] = json!(at); list(c, "interruptions").push(json!({ "at": at, "why": "crash" })); }); let c = self.chats.get_mut(id).unwrap(); c.turn = None; c.pending.clear(); self.derive_chat(id); }
            }
            _ => {}
        }
        self.redraw_chat(id);
    }
    /// The agent's process ends; the next message starts it again.
    pub fn end_agent(&mut self, id: &str) { if let Some(c) = self.chats.get_mut(id) { if c.live.take().is_some() { tell_sdk("chat-sdk:stop", &[json!(id)]); } } self.working.remove(id); }

    // ── What is chosen ──
    /// Who works in pages: the one picked last, else Claude Code, else the first agent there is. Thinks little, to be quick.
    fn asker(&self) -> Pick {
        let there = self.agents.offered(); let own = tv_core::store::json("tv-page-pick").filter(|v| v["harness"].as_str().is_some_and(|h| there.iter().any(|x| x == h)));
        let v = own.unwrap_or_else(|| if there.iter().any(|h| h == "claude") || there.is_empty() { json!({ "harness": "claude", "model": "sonnet", "effort": "low" }) } else { json!({ "harness": there[0], "model": "default", "effort": "low" }) }); let mut p = self.agents.pick(&json!({ "opts": v })); p.access.clear(); p.ultra = false; p
    }
    pub fn pick_of(&self, id: &str) -> Pick { if id == crate::picker::PAGES || id.starts_with("ask:") { return self.asker(); } self.agents.pick(&self.chat_of(id)) }
    pub fn set_pick(&mut self, id: &str, p: Pick) {
        if id == crate::picker::PAGES { let p = self.agents.fix(p); tv_core::store::set_json("tv-page-pick", &json!({ "harness": p.harness, "model": p.model, "effort": p.effort, "fast": p.fast })); self.all = true; return; }
        let p = self.agents.fix(p); let old = self.chat_of(id)["opts"].clone(); let mut v = p.value(); for k in ["genui", "a2ui"] { if !old[k].is_null() { v[k] = old[k].clone(); } }
        tv_core::store::set_json("tv-chat-opts", &v); self.chat_set(id, |c| c["opts"] = v); let live = self.chats.get_mut(id).and_then(|c| c.live.as_mut()).filter(|l| l.harness == p.harness && l.harness == "claude" && l.cfg.as_ref().is_some_and(|c| c.access != p.access)).map(|l| l.cfg.as_mut().unwrap().access = p.access.clone()); if live.is_some() { tell_sdk("chat-sdk:set-access", &[json!(id), json!(p.access)]); }
        self.redraw_chat(id); self.all = true;
    }
    pub fn genui_off(&self, id: &str) -> bool { let o = &self.chat_of(id)["opts"]; let v = if o["genui"].is_null() { &o["a2ui"] } else { &o["genui"] }; v == false || v == "off" }

    // ── Sending ──
    pub fn keep_draft(&mut self, id: &str) { let Some(c) = self.chats.get(id) else { return }; if c.editing.is_some() { return; } let (t, f) = (c.edit.text.clone(), c.files.iter().map(|f| { let mut f = f.clone(); if let Some(o) = f.as_object_mut() { o.remove("preview"); } f }).collect::<Vec<_>>()); self.chat_set(id, |c| { let o = c.as_object_mut().unwrap(); if t.is_empty() { o.remove("draft"); } else { o.insert("draft".into(), json!(t)); } if f.is_empty() { o.remove("draftFiles"); } else { o.insert("draftFiles".into(), json!(f)); } }); }
    pub fn clear_draft(&mut self, id: &str) { if let Some(c) = self.chats.get_mut(id) { c.edit.clear(); c.files.clear(); c.chips(); c.recall = None; c.news = true; } self.keep_draft(id); }
    /// What the round button does now: its name, its icon.
    pub fn send_mode(&mut self, id: &str) -> (&'static str, &'static str) {
        let v = self.chat_of(id); let (ctrl, alt) = (self.mods.control_key(), self.mods.alt_key()); let dictating = self.mic_on(id) > 1; let Some(c) = self.chats.get_mut(id) else { return ("Send", "arrow-up") }; let typed = c.has_input() || dictating; let editing = c.editing.is_some(); let answers = typed && c.live.as_ref().and_then(|l| l.ask.as_ref()).is_some_and(|a| a["options"].as_array().is_some_and(|o| o.iter().any(|o| yes(&o["input"]))));
        let starting = c.starting.is_some() || c.sending; let working = !answers && (c.work().is_some() || starting); let queued = v["queuedMessages"].as_array().is_some_and(|q| !q.is_empty()); let sched = !editing && typed && !answers && alt; let queue = !sched && !editing && typed && (working && (ctrl || starting) || !working && ctrl && queued); let stop = !editing && working && !typed && !queue; let resume = !editing && !working && !typed && yes(&v["interruptedAt"]) && !c.resuming;
        let waits = !editing && !typed && !working && !resume && v["queuedMessages"].as_array().is_some_and(|q| q.iter().any(|m| yes(&m["sendAt"])));
        if sched { ("Schedule message", "clock") } else if waits { ("Message scheduled", "clock") } else if editing { ("Save queued message", "check") } else if queue { ("Queue message", "queue") } else if stop { ("Stop", "stop") } else if working { ("Steer", "arrow-elbow-up-right") } else if resume { ("Continue", "play") } else { ("Send", "arrow-up") }
    }
    /// Have the agent sum up the chat, now or after this turn.
    pub fn compact_chat(&mut self, id: &str) { let v = self.chat_of(id); if v["queuedMessages"].as_array().is_some_and(|q| q.iter().any(|m| st(m, "typed").to_lowercase().starts_with("/compact"))) { return; } let Some(c) = self.chats.get_mut(id) else { return }; let m = json!({ "id": crate::model::uuid(), "text": "/compact", "typed": "/compact", "files": [], "at": now(), "after": c.turn.as_ref().map_or(now(), |t| if t.sent > 0 { t.sent } else { now() }) }); if c.work().is_none() && c.starting.is_none() && !c.sending { self.deliver(id, m, false, false); } else { self.chat_set(id, |c| list(c, "queuedMessages").push(m)); self.redraw_chat(id); } }
    pub fn submit(&mut self, id: &str) {
        let mode = self.send_mode(id).0; if self.mic_on(id) > 1 { return self.mic_then(if mode == "Schedule message" { crate::dictate::Then::Schedule } else { crate::dictate::Then::Send }); } let Some(c) = self.chats.get_mut(id) else { return };
        match mode { "Continue" => return self.resume_chat(id), "Stop" => return, _ if c.edge.away != 0 => return self.say("This thread is working in another app"), "Schedule message" => return self.schedule_chat(id), _ => {} }
        if c.editing.is_none() && self.switching.as_ref().is_some_and(|d| *d == self.chat_cwd(id)) { return self.say("Wait for the project branch switch to finish."); } let Some(c) = self.chats.get_mut(id) else { return };
        if c.editing.is_none() && c.edit.text.trim().eq_ignore_ascii_case("/skills") { self.set_draft(id, "$", vec![]); return self.hint(id); }
        let typed = c.edit.text.trim().to_owned(); let files = besides(&typed, c.files.clone()); let text = message(&typed, &files); if text.is_empty() { return; }
        if let Some(q) = c.editing.take() { self.chat_set(id, |c| if let Some(m) = list(c, "queuedMessages").iter_mut().find(|m| m["id"] == q.as_str()) { m["text"] = json!(text); m["typed"] = json!(typed); m["files"] = json!(files); }); let v = self.chat_of(id); let c = self.chats.get_mut(id).unwrap(); c.edit.set(st(&v, "draft")); c.files = v["draftFiles"].as_array().cloned().unwrap_or_default(); c.chips(); return self.redraw_chat(id); }
        // A question that takes words: they are typed here.
        if let Some(i) = c.live.as_ref().and_then(|l| l.ask.as_ref()).and_then(|a| a["options"].as_array()?.iter().position(|o| yes(&o["input"]))).filter(|_| !typed.starts_with('/')) { self.clear_draft(id); return self.answer_chat(id, i, Some(text)); }
        let low = typed.to_lowercase(); if let Some(ask) = side_ask(&typed) { let ask = ask.to_owned(); self.clear_draft(id); self.side_chat(id, &ask, files); return; }
        if let Some(ask) = fork_ask(&typed) { let ask = ask.to_owned(); return self.fork_with(id, &ask, files); }
        if !typed.starts_with('/') { self.goal_answered(id); } let c = self.chats.get_mut(id).unwrap();
        let after = c.turn.as_ref().map_or(now(), |t| if t.sent > 0 { t.sent } else { now() }); let m = json!({ "id": crate::model::uuid(), "text": text, "typed": typed, "files": files, "at": now(), "after": after }); let working = c.work().is_some(); let hold = c.starting.is_some() || c.sending; let ctrl = self.mods.control_key(); let queued = self.chat_of(id)["queuedMessages"].as_array().is_some_and(|q| !q.is_empty());
        self.clear_draft(id);
        if (working || queued) && ctrl || working && low.starts_with("/compact") || hold { self.chat_set(id, |c| { if !queued { c.as_object_mut().unwrap().remove("queuePaused"); } list(c, "queuedMessages").push(m); }); self.redraw_chat(id); } else { self.deliver(id, m, working, false); }
        if let Some(c) = self.chats.get_mut(id) { c.stick = true; c.news = true; }
    }
    pub fn resume_chat(&mut self, id: &str) { let v = self.chat_of(id); if let Some(c) = self.chats.get_mut(id) { c.resuming = true; } let last = v["stopped"].as_array().and_then(|s| s.iter().rev().find(|m| !yes(&m["resume"]) && yes(&m["text"]))).map(|m| st(m, "text").to_owned()); let t = last.map_or(RESUME.into(), |l| format!("{RESUME}. The interrupted request was: {l}")); self.deliver(id, json!({ "id": crate::model::uuid(), "text": t, "typed": t, "files": [], "resume": true, "after": now() }), false, false); }
    /// Give a message to the agent: to the one that runs, or to one that is started for it.
    pub fn deliver(&mut self, id: &str, m: Value, steer: bool, queued: bool) {
        let typed = m["typed"].as_str().unwrap_or(st(&m, "text")).trim().to_owned(); let files = besides(&typed, m["files"].as_array().cloned().unwrap_or_default());
        if files.is_empty() && typed.eq_ignore_ascii_case("/clear") { return self.new_thread(id); } if files.is_empty() && typed.eq_ignore_ascii_case("/login") { return self.chat_sign_in(id); } if let Some(g) = crate::goals::asked(&typed) { let g = g.to_owned(); return self.goal_typed(id, &g, files); }
        self.leave_cli(id);
        self.chat_set(id, |c| { if !yes(&c["title"]) && !typed.is_empty() { c["title"] = json!(typed.lines().next().unwrap_or("").chars().take(80).collect::<String>()); c["untitled"] = json!(true); } c["updatedAt"] = json!(now()); c.as_object_mut().map(|c| for k in ["lastFailed", "unseenError", "unseenCompletion", "unread", "snoozedUntil", "snoozedAt"] { c.remove(k); }); for s in c["stopped"].as_array_mut().into_iter().flatten() { if s["nextAt"].is_null() { s["nextAt"] = json!(now()); } } });
        let v = self.chat_of(id); if v["untitled"] == true { self.chat_set(id, |c| c.as_object_mut().unwrap().remove("untitled")); self.chat_label(id); self.auto_title(id, &typed, false); }
        let pick = self.pick_of(id); let cfg = self.chats[id].live.as_ref().and_then(|l| l.cfg.clone()); let opts = if steer { cfg.clone().unwrap_or(pick.clone()) } else { pick.clone() }; let stop = Arc::new(AtomicBool::new(false)); let at = now();
        let pics: Vec<String> = files.iter().filter(|f| yes(&f["image"])).filter_map(|f| f["path"].as_str().map(Into::into)).collect();
        let (acp, structured) = (self.agents.is_acp(&pick.harness), self.agents.structured(&pick.harness));
        let same = self.chats[id].live.as_ref().is_some_and(|l| steer || l.harness == pick.harness && cfg.as_ref().is_none_or(|c| self.agents.per_turn(&pick.harness, &c.access, &pick.access) || c.model == pick.model && c.effort == pick.effort && c.fast == pick.fast && c.ultra == pick.ultra && (pick.harness != "antigravity" || c.access == pick.access)));
        let segs = v["segments"].as_array().cloned().unwrap_or_default(); let used = segs.iter().rposition(|s| yes(&s["used"])); let live = self.chats[id].live.as_ref().filter(|l| l.harness == pick.harness); let on = match live { Some(l) if l.sent || segs.get(l.seg).is_some_and(|s| yes(&s["used"])) => Some(l.seg), Some(_) => None, None => used.filter(|i| { let s = &segs[*i]; s["harness"] == pick.harness.as_str() && !yes(&s["frozen"]) && !yes(&s["moved"]) && !(yes(&s["subagent"]) && s["harness"] == "claude") }) };
        let on = on.filter(|i| pick.harness != "zcode" || segs[*i]["model"] == pick.model.as_str() && segs[*i]["effort"] == pick.effort.as_str()); let resume = on.and_then(|i| Some((i, segs[i]["sessionId"].as_str().filter(|s| !s.is_empty())?.to_owned(), st(&segs[i], "cwd").to_owned())));
        let side = &v["side"]; let first_side = yes(side) && resume.is_none() && used.is_none(); let fork = side["sessionId"].as_str().filter(|_| first_side && side["harness"] == pick.harness.as_str() && matches!(&*pick.harness, "claude" | "codex" | "opencode")).map(Into::into); let parent = if first_side { side["parentId"].as_str().and_then(|p| self.chat_by_key(p)).map(|p| self.chat_meta(&p)) } else { None };
        let ui = if self.genui_off(id) { "off" } else { "auto" }; let notes = self.chats[id].live.as_ref().map_or((None, false, ui.into(), String::new()), |l| (l.handoff.clone(), l.side, ui.into(), l.genui.clone()));
        let c = self.chats.get_mut(id).unwrap(); let turn = !steer || c.turn.is_none(); c.pending.push(Pending { id: st(&m, "id").into(), text: st(&m, "text").into(), images: pics, at, after: c.last_user, steer, opts: opts.value(), submitted: false }); if turn { c.turn = Some(Turn { since: at, awaiting: true, resume: m["resume"] == true, ..Default::default() }); } c.idea = None; c.sending = true; c.stick = true; c.stops.push((st(&m, "id").into(), stop.clone()));
        if !same { c.live = c.live.take().map(|mut l| { l.busy = false; l.ask = None; l }); }
        // It runs in the tab's terminal: that is drawn from the start, though the chat shows.
        let mut size = crate::term::Size { cols: 80, rows: 24 }; if !structured && !same { tell_sdk("chat-sdk:stop", &[json!(id)]); if let Some(r) = self.pane(id).map(|p| p.area) { size = self.grid(r, self.ty_of(id)); } crate::term::forget(id); crate::term::open(id, size, &self.look); }
        let context = self.context_note(id, st(&m, "text")); let job = Job { tab: id.into(), id: st(&m, "id").into(), text: format!("{}{}", st(&m, "text"), context.as_deref().unwrap_or("")), meta: self.chat_meta(id), chat: self.tree_how(id, v), cwd: self.chat_cwd(id), same, steer, snap: turn, files, stop, resume, opts: { let mut o = self.agents.turn_options(&opts); if opts.harness == "claude" && crate::settings::value(self, "thread.suggest") != false { o["suggest"] = json!(true); } o }, name: self.agents.name(&pick.harness).into(), label: self.agents.model_name(&pick, false), bin: self.agents.bin(&pick.harness).into(), found: None, dir: String::new(), fork, parent, last_used: used.is_some(), notes, acp, structured, size, agents: self.agents.light(), pick: opts };
        let tab = id.to_owned(); std::thread::spawn(move || { let r = job.run(); tell(match r { Ok(()) => Ev::Chat(tab, "sent", json!({ "id": m["id"], "resume": m["resume"], "queued": queued, "context": context.is_some() })), Err(e) => Ev::Chat(tab, "failed", json!({ "message": m, "steer": steer, "queued": queued, "error": e })) }); });
        self.redraw_chat(id); self.all = true;
    }
    /// Who writes small things for a chat, titles above all: what Settings say, or the chat's own agent.
    pub fn quick(&self, id: &str) -> (String, Value) { let s = self.set["threadSettings"]["titles"].as_str().unwrap_or(""); let (h, m) = s.split_once('|').unwrap_or((s, "")); if self.agents.known(h) { (h.into(), if m.is_empty() { Value::Null } else { json!(m) }) } else { (self.pick_of(id).harness, Value::Null) } }
    pub fn auto_title(&mut self, id: &str, text: &str, force: bool) {
        if self.set["threadSettings"]["titles"] == "off" && !force { return; } let (h, m) = self.quick(id); let (t, was) = (text.to_owned(), self.chat_of(id)["title"].clone());
        if let Some(c) = self.chats.get_mut(id) { c.titling = true; } let how = self.set["threadSettings"]["titleWords"].as_str().unwrap_or("").to_owned(); later(id, "title", move || json!({ "was": was, "title": tv_core::agentcli::title(&h, &t, &m, &how, &tv_core::util::env()) }));
    }
    pub fn stop_chat(&mut self, id: &str) {
        self.goal_broke(id, "You stopped it"); let at = now(); let Some(c) = self.chats.get_mut(id) else { return }; for s in &c.stops { s.1.store(true, SeqCst); } let pending = std::mem::take(&mut c.pending); let starting = c.starting.take().is_some(); c.turn = None; c.sending = false; c.stops.clear(); let live = c.live.is_some();
        if starting || !live { c.live = None; tell_sdk("chat-sdk:stop", &[json!(id)]); } else { tell_sdk("chat-sdk:interrupt", &[json!(id)]); }
        self.chat_set(id, |c| { c["interruptedAt"] = json!(at); list(c, "interruptions").push(json!({ "at": at, "why": "user" })); if c["queuedMessages"].as_array().is_some_and(|q| !q.is_empty()) { c["queuePaused"] = json!(true); } for p in pending { list(c, "stopped").push(json!({ "text": p.text, "at": p.at, "afterTs": p.after, "interruptionAt": at, "submitted": p.submitted, "resume": p.text.starts_with(RESUME) })); } });
        self.derive_chat(id); self.all = true;
    }
    pub fn answer_chat(&mut self, id: &str, i: usize, text: Option<String>) {
        let Some(l) = self.chats.get_mut(id).and_then(|c| c.live.as_mut()) else { return }; let Some(a) = &mut l.ask else { return }; let tty = a["tty"] == true; let q = a["id"].clone(); let Some(o) = a["options"].get_mut(i) else { return };
        if o["checked"].is_boolean() && text.is_none() { if tty { return tell_sdk("chat-sdk:respond", &[json!(id), q, json!({ "index": i })]); } o["checked"] = json!(o["checked"] != true); return self.redraw_chat(id); }
        let r = if yes(&o["submit"]) { json!({ "indices": a["options"].as_array().into_iter().flatten().enumerate().filter(|o| o.1["checked"] == true).map(|o| o.0).collect::<Vec<_>>() }) } else if let Some(t) = text { json!({ "text": t }) } else { json!({ "index": i }) }; let q = a["id"].clone(); l.ask = None; tell_sdk("chat-sdk:respond", &[json!(id), q, r]); self.redraw_chat(id); self.all = true;
    }
    /// What waits goes when the agent is done. True: something waits still.
    fn queue_pass(&mut self, id: &str) -> bool {
        if self.cli.contains_key(id) { return false; }
        let v = &self.tab(id).and_then(|t| t.raw.get("chat")).unwrap_or(&Value::Null)["queuedMessages"]; let Some(q) = v.as_array().filter(|q| !q.is_empty()).cloned() else { return false }; let v = self.chat_of(id); let paused = v["queuePaused"] == true; let held = yes(&v["quotaResume"]); let c = self.chats.get_mut(id).unwrap(); if paused || held || c.editing.is_some() || c.sending || c.starting.is_some() { return true; }
        let (t, working) = (now(), c.work().is_some()); let due = q.iter().filter(|m| m["sendAt"].as_i64().is_some_and(|s| s > 0 && s <= t)).min_by_key(|m| m["sendAt"].as_i64());
        if let (Some(m), false) = (due, working) { let m = m.clone(); self.send_queued(id, st(&m, "id"), false); return true; }
        let Some(m) = q.iter().find(|m| !yes(&m["sendAt"])).cloned() else { return true }; let done = c.live.as_ref().filter(|l| !l.busy && l.ask.is_none()).map_or(0, |l| l.idle_at);
        if !working && done > c.queue_done && done >= m["after"].as_i64().unwrap_or(0) { c.queue_done = done; self.send_queued(id, st(&m, "id"), false); } true
    }
    pub fn send_queued(&mut self, id: &str, m: &str, steer: bool) {
        let at = now(); let got = self.chat_set(id, |c| { let l = list(c, "queuedMessages"); let i = l.iter().position(|x| x["id"] == m)?; let mut x = l.remove(i);
            // One that repeats waits for its next time.
            if let Some(how) = x["repeat"].as_str().map(str::to_owned) { let when = x["sendAt"].as_i64().unwrap_or(at); let mut y = x.clone(); if let Some(t) = if when > at { Some(when) } else { crate::schedule::next(&how, when, at) } { y["id"] = json!(crate::model::uuid()); y["sendAt"] = json!(t); l.insert(i.min(l.len()), y); } x.as_object_mut().unwrap().remove("repeat"); } for y in l.iter_mut() { if !yes(&y["sendAt"]) { y["after"] = json!(y["after"].as_i64().unwrap_or(0).max(at + 1)); } } if l.is_empty() { let o = c.as_object_mut().unwrap(); o.remove("queuedMessages"); o.remove("queuePaused"); } Some(x) }).flatten(); if let Some(x) = got { self.deliver(id, x, steer, false); }
    }
    pub fn new_thread(&mut self, id: &str) { let busy = self.chats.get_mut(id).is_some_and(|c| c.work().is_some()); if busy { return self.say("Stop the agent before clearing"); } self.end_agent(id); self.remember_thread(id); let v = self.chat_of(id); let mut n = json!({ "createdAt": now(), "storeId": crate::model::uuid(), "segments": [] }); for k in ["scratch", "opts"] { if yes(&v[k]) { n[k] = v[k].clone(); } } if yes(&v["cwd"]) && !yes(&v["scratch"]) { n["cwd"] = v["cwd"].clone(); } self.chat_set(id, |c| *c = n); let most = self.chat_most(); self.chats.insert(id.into(), Chat { most, ..Default::default() }); self.chat_label(id); self.layout(); }
    pub fn chat_by_key(&self, key: &str) -> Option<String> { self.model.ws.iter().flat_map(|w| w.tabs()).find(|t| t.id == key || t.raw.get("chat").is_some_and(|c| c["storeId"] == key)).map(|t| t.id.clone()) }
    pub fn thread_key(&self, id: &str) -> String { self.chat_of(id)["storeId"].as_str().unwrap_or(id).into() }

    // ── Mouse and keys ──
    /// What is under the mouse: the piece of the chat, and where in it.
    fn chat_at(&self, c: &Chat, x: i32, y: i32) -> Option<(usize, i32, i32)> { let py = y - c.body.y + c.top - c.column.1; c.laid.chunks.iter().position(|k| py >= k.2 && py < k.2 + k.1.h).map(|i| (i, x - c.column.0, py - c.laid.chunks[i].2)) }
    pub fn chat_do(&self, id: &str) -> Option<Do> { let c = self.chats.get(id)?; let (x, y) = self.pointer(); if let Hit::Chat(t, On::Edge(i)) = &self.hover { if t == id { let (r, p) = c.edge.tiles.get(*i)?; return flow::hit(p, x - r.x, y - r.y, &c.slid, &|p| &p.hits).cloned(); } } if let Some((r, p)) = &c.tray { if r.has(x, y) { return flow::hit(p, x - r.x, y - r.y, &c.slid, &|p| &p.hits).cloned(); } } if !c.body.has(x, y) { return None; } let (i, px, py) = self.chat_at(c, x, y)?; flow::hit(&c.laid.chunks[i].1, px, py, &c.slid, &|p| &p.hits).cloned() }
    /// Where the name under the mouse is: in the text that is written, or in the chat.
    pub fn name_at(&self, id: &str) -> Option<crate::paint::Rect> {
        let c = self.chats.get(id)?; let (x, y) = self.pointer(); let k = self.scale; let r = |x: f32, y: f32, w: f32, h: f32| crate::paint::Rect::new(x as i32, y as i32, w as i32, h as i32);
        if c.input.has(x, y) { let lh = 21.7 * k; let row = c.edit.row_at((y - c.input.y + c.edit.top) as f32, lh) as usize; let px = (x - c.input.x) as f32; let p = c.edit.lines.get(row)?.pieces.iter().find(|p| px >= p.x && px < p.x + p.w)?; return Some(r(c.input.x as f32 + p.x, (c.input.y - c.edit.top) as f32 + c.edit.top_of(row, lh), p.w, lh)); }
        if !c.body.has(x, y) { return None; } let (i, px, py) = self.chat_at(c, x, y)?; let q = c.laid.chunks[i].1.hits.iter().rev().find(|h| h.0.has(px, py))?.0; Some(crate::paint::Rect::new(x - px + q.x, y - py + q.y, q.w, q.h))
    }
    pub fn chat_tip(&self, id: &str, on: &On) -> Option<String> { let c = self.chats.get(id)?; let (x, y) = self.pointer();
        match on { On::Unfile(_) => return Some("Remove".into()), On::File(i) => return c.files.get(*i).map(|f| st(f, "name").to_owned()), On::Btn("checks") => return self.checks_tip(id), On::Btn(b @ ("cwd" | "where" | "branch" | "pr")) => return self.foot_tip(id, if *b == "where" { "cwd" } else { b }), On::Btn("sum") => return Some(self.with_key("Uncommitted changes", "openWork")), On::Btn("about") => return Some("Folder, editor, branch, changes".into()), On::Btn(b) => return Some(match *b { "attach" => "Attach files (or drop / paste them)".into(), "model" => self.with_key("Agent, model and reasoning", "pickModel"), "mic" => { let k = self.key_label("dictation"); let k = if k.is_empty() { k } else { format!(" ({k})") }; match self.mic_on(id) { 1 => "Starting dictation…".into(), 2 => format!("Stop dictation{k}"), _ => format!("Dictate{k} · right-click to change model") } }, "genui" => if self.genui_off(id) { "Plain text" } else { "Interactive UI" }.into(), "ring" | "ctx" => { let mut l = if *on == On::Btn("ring") { vec![] } else { c.context().and_then(|x| Some(vec![format!("Context {}%", (x["used"].as_f64()? / x["max"].as_f64()? * 100.0).round().min(100.0))])).unwrap_or_else(|| if c.segs.last().is_some_and(|s| s.meta["unsupported"] == true) { vec![] } else { vec!["Context: counted at the next reply".into()] }) }; let h = self.pick_of(id).harness; for w in self.limits.v.get(&h).filter(|_| *on != On::Btn("ctx")).and_then(|u| u["windows"].as_array()).into_iter().flatten() { let rem = crate::settings::value(self, "thread.usageDisplay") == "remaining"; if let (Some(n), Some(u)) = (w["label"].as_str(), w["used"].as_f64()) { l.push(format!("{n} {}%{}", self.shown_use(u).round(), if rem { " left" } else { "" })); } } l.join(" · ") } "send" => match self.chat_mode.as_str() { "Schedule message" => "Schedule message (Alt+Enter)", "Save queued message" => "Save queued message (Enter)", "Queue message" => "Queue for next turn (Ctrl+Enter)", "Stop" => "Stop (Esc in the agent)", "Steer" => "Steer (Enter) \u{b7} Queue (Ctrl+Enter) \u{b7} Schedule (Alt+Enter)", "Continue" => "Continue (Enter)", "Send" => "Send (Enter)", m => m }.into(), "cwd" => self.chat_cwd(id), "unreply" => "Cancel reply".into(), "replied" => "Go to message".into(), _ => return None }), On::Tick(_) => return None, _ => return self.chat_hint(id, on).map(|h| h.1) }
    }
    /// The hint of what the mouse is over within a chat, and where on the screen that is.
    pub fn chat_hint(&self, id: &str, on: &On) -> Option<(crate::paint::Rect, String)> {
        let c = self.chats.get(id)?; let (x, y) = self.pointer(); let put = |h: (crate::paint::Rect, String), dx: i32, dy: i32| (crate::paint::Rect { x: h.0.x + dx, y: h.0.y + dy, ..h.0 }, h.1);
        if let On::Edge(i) = on { let (r, p) = c.edge.tiles.get(*i)?; return flow::hint(p, x - r.x, y - r.y, &c.slid).map(|h| put(h, r.x, r.y)); }
        if !matches!(on, On::Body | On::Tray) { return None; } if let Some((r, p)) = c.tray.as_ref().filter(|t| t.0.has(x, y)) { return flow::hint(p, x - r.x, y - r.y, &c.slid).map(|h| put(h, r.x, r.y)); }
        if !c.body.has(x, y) { return None; } let (i, px, py) = self.chat_at(c, x, y)?; let (r, t) = put(flow::hint(&c.laid.chunks[i].1, px, py, &c.slid)?, x - px, y - py); Some((r.cut(&c.body), t))
    }
    pub fn chat_hover(&mut self, id: &str) { let (x, y) = self.pointer(); let Some(c) = self.chats.get(id) else { return }; let mut z = 0; if let Hit::Chat(t, On::Edge(i)) = &self.hover { if let Some((r, p)) = c.edge.tiles.get(*i).filter(|_| t == id) { z = flow::zones(p, x - r.x, y - r.y, &c.slid) ^ (*i as u64 + 2); } } if z != 0 { } else if let Some((r, p)) = &c.tray { if r.has(x, y) { z = flow::zones(p, x - r.x, y - r.y, &c.slid) ^ 1; } } if z == 0 && c.body.has(x, y) { if let Some((i, px, py)) = self.chat_at(c, x, y) { z = flow::zones(&c.laid.chunks[i].1, px, py, &c.slid).wrapping_add(i as u64 * 7919); } } if z == 0 { if let Some(m) = self.chip_under(id) { z = m.bytes().fold(17, |h: u64, b| h.wrapping_mul(1099511628211) ^ b as u64); } } let mut words = false; if self.chats[id].body.has(x, y) && !self.chats[id].tray.as_ref().is_some_and(|t| t.0.has(x, y)) { if let Some((i, px, py)) = self.chat_at(&self.chats[id], x, y) { let c = &self.chats[id]; let p = c.laid.chunks[i].1.clone(); words = flow::words_at(&p, &mut self.fonts, px, py, &c.slid); } }
        let c = self.chats.get_mut(id).unwrap(); c.words = words; if z != c.zone { c.zone = z; c.news = true; } }
    pub fn chat_marks(&self, id: &str) -> bool { self.chats.get(id).is_some_and(|c| c.moved && c.sel.is_some()) }
    /// The pointer over a chat: what the original has for each part.
    pub fn chat_cursor(&self, id: &str, on: &On) -> winit::window::CursorIcon {
        use winit::window::CursorIcon as I; let Some(c) = self.chats.get(id) else { return I::Default }; let (x, y) = self.pointer();
        match on {
            On::File(_) | On::Unfile(_) => I::Pointer,
            On::Input => if self.chip_under(id).is_some() { I::Pointer } else if c.input.has(x, y) { I::Text } else { I::Default },
            On::Bar | On::Btn("where") => I::Default, On::Btn("send") if c.calm => I::Default,
            On::Body | On::Tray | On::Edge(_) => match self.chat_do(id) { Some(Do::Pic(_)) => I::ZoomIn, Some(Do::Act("grip" | "pan", _)) => I::Grab, Some(Do::Act("ask", _)) if c.sending => I::Default, Some(_) => I::Pointer, None if *on == On::Body && c.words => I::Text, None => I::Default },
            _ => I::Pointer,
        }
    }
    pub fn chat_place(&mut self, id: &str) -> Option<(usize, usize)> { let (x, y) = self.pointer(); let c = self.chats.get(id)?; let y = y.clamp(c.body.y, c.body.y + c.body.h - 1); let py = y - c.body.y + c.top - c.column.1; let i = c.laid.chunks.iter().rposition(|k| py >= k.2)?; let k = &c.laid.chunks[i]; let (p, y) = (k.1.clone(), py - k.2); let x = x - c.column.0; Some((i, flow::place(&p, &mut self.fonts, x, y, &c.slid))) }
    pub fn chat_press(&mut self, id: &str, on: On, n: u8) {
        self.focus(id); self.leave_mark(id);
        match on {
            On::Body | On::Tray | On::Edge(_) => { let at = self.pointer(); let d = self.chat_do(id); let p = self.chat_place(id); let c = self.chats.get_mut(id).unwrap(); c.moved = false; c.cite = None; if let (Some(Do::Act("grip", m)), false) = (&d, c.sending || c.starting.is_some()) { c.shift = Some((m.clone(), at)); c.sel = None; c.news = true; self.drag = Some(Drag::Chat(id.into(), 3)); return; } if let Some(Do::Act("pan", key)) = &d { if n > 1 { c.pics.views.remove(key); c.news = true; } c.pan = Some((key.clone(), at)); c.sel = None; self.drag = Some(Drag::Chat(id.into(), 4)); return; } c.down = d; let had = c.sel.is_some();
                // Marked text and links can be carried off.
                if n < 2 && on == On::Body && !self.mods.shift_key() { let marked = c.sel.zip(p).is_some_and(|((a, b), p)| a.min(b) <= p && p < a.max(b)); let link = match &c.down { Some(Do::Link(l)) => Some(l.clone()), _ => None }; let text = if marked { self.chat_selected(id) } else { link.and_then(|l| self.link_text(id, &l)) }; if let Some(t) = text { self.lift = Some((t, false)); self.drag = Some(Drag::Chat(id.into(), 5)); return; } }
                let c = self.chats.get_mut(id).unwrap(); let does = c.down.as_ref().is_some_and(|d| !matches!(d, Do::Link(_))); /* A button is pressed as often as one clicks it: nothing gets marked. */ c.sel = if on == On::Body && n < 2 { p.map(|p| (p, p)) } else { None }; if on == On::Body && n > 1 && !does && c.words { if let Some((i, at)) = p { let t = &c.laid.chunks[i].1.text; let at = at.min(t.len()); let w = |ch: char| if n > 2 { ch != '\n' } else { ch.is_alphanumeric() || ch == '_' }; let a = t[..at].rfind(|ch| !w(ch)).map_or(0, |i| i + t[i..].chars().next().unwrap().len_utf8()); let b = t[at..].find(|ch| !w(ch)).map_or(t.len(), |b| at + b); if b > a { let (a, b) = if n > 2 { (a, b) } else { c.laid.chunks[i].1.whole(a, b) }; c.sel = Some(((i, a), (i, b))); c.moved = true; } } } if had || n > 1 { c.news = true; } self.drag = Some(Drag::Chat(id.into(), 0)); }
            On::Input => { let chip = self.chip_under(id); let i = self.chat_caret(id); let shift = self.mods.shift_key(); if let Some(c) = self.chats.get_mut(id) { c.edit.point(i, n, shift); c.chip = chip.filter(|_| n == 1 && !shift); c.cite = None; c.news = true; } self.hint(id); self.caret(); self.drag = Some(Drag::Chat(id.into(), 1)); }
            On::Bar => { let y = self.pointer().1; if let Some(c) = self.chats.get_mut(id) { c.grab = y - c.bar.y; } self.drag = Some(Drag::Chat(id.into(), 2)); }
            On::Btn(b) => self.chat_button(id, b),
            On::File(i) | On::Unfile(i) => { let Some(m) = self.chats.get(id).and_then(|c| c.files.get(i)).map(|f| st(f, "mention").to_owned()) else { return }; if matches!(on, On::File(_)) { self.chip_open(id, &m); } else if !m.is_empty() { self.chip_remove(id, &m); } else if let Some(c) = self.chats.get_mut(id) { c.files.remove(i); c.news = true; self.keep_draft(id); self.redraw_chat(id); } }
            On::Hint(i) => { if i != usize::MAX { self.hint_take(id, i); } }
            On::Tick(i) => { let at = self.pointer(); let near = self.z(8.0); if let Some(c) = self.chats.get_mut(id) { c.peek = None; c.hush = at; c.news = true; let y = c.turns().nth(i).map(|x| (x.2, x.1.at)); if let Some((y, sent)) = y { c.gone_to = sent; c.stale = true; let most = (c.tall - c.body.h).max(0); let by = (y + c.column.1 - near).clamp(0, most) - c.top; self.chat_glide(id, by); } } }
        }
    }
    fn chat_caret(&mut self, id: &str) -> usize { let (x, y) = self.pointer(); let lh = 21.7 * self.scale; let Some(c) = self.chats.get(id) else { return 0 }; let row = c.edit.row_at((y - c.input.y + c.edit.top) as f32, lh); let x = (x - c.input.x) as f32; c.edit.hit(&mut self.fonts, x, row) }
    /// Text that was dragged in goes where it was dropped, after a chip that is there.
    pub fn chat_text_dropped(&mut self, id: &str, t: &str) { let i = self.chat_caret(id); if let Some(c) = self.chats.get_mut(id) { c.edit.point(i, 1, false); } self.chat_paste(id, t); }
    pub fn chat_drag(&mut self, id: &str, what: u8) {
        let (x, y) = self.pointer(); match what {
            0 => { let far = (x - self.clicked().0).abs() + (y - self.clicked().1).abs() > 4; if !far && !self.chats.get(id).is_some_and(|c| c.moved) { return; } let p = self.chat_place(id); let edge = self.z(24.0); let c = self.chats.get_mut(id).unwrap(); if c.sel.is_none() { return; } c.moved = true; if let (Some(s), Some(p)) = (&mut c.sel, p) { s.1 = p; } if y < c.body.y + edge { c.top -= edge; c.stick = false; } else if y > c.body.y + c.body.h - edge { c.top += edge; } c.news = true; }
            3 => if let Some(c) = self.chats.get_mut(id) { c.news = true; },
            5 => { let m = self.clicked(); let far = (x - m.0).abs() + (y - m.1).abs() > 4; if let Some(l) = &mut self.lift { l.1 |= far; if l.1 { self.text_over = true; self.drop_light(); self.all = true; } } }
            4 => if let Some(c) = self.chats.get_mut(id) { if let Some((key, at)) = &mut c.pan { let v = c.pics.views.entry(key.clone()).or_insert((0.0, 0.0, 1.0)); v.0 += (x - at.0) as f32; v.1 += (y - at.1) as f32; *at = (x, y); c.news = true; } },
            1 => { let i = self.chat_caret(id); let c = self.chats.get_mut(id).unwrap(); if i != c.edit.cur { c.chip = None; } c.edit.point(i, 1, true); c.news = true; }
            _ => { let c = self.chats.get_mut(id).unwrap(); let room = (c.body.h - c.bar.h).max(1); let most = (c.tall - c.body.h).max(0); c.top = ((y - c.grab - c.body.y) as f32 / room as f32 * most as f32) as i32; c.stick = c.top >= most - 2; c.news = true; }
        }
    }
    pub fn chat_release(&mut self, id: &str, what: u8) { if what == 1 { if let Some(m) = self.chats.get_mut(id).and_then(|c| c.chip.take()) { self.chip_open(id, &m); } } if what == 5 {
            let Some((t, moved)) = self.lift.take() else { return }; self.all = true; self.text_over = false;
            if moved { if let Some(c) = self.chats.get_mut(id) { c.down = None; } let to = self.text_place(); self.drop_light(); if let Some(to) = to { self.text_dropped(&to, &t); } return; }
            // Only clicked.
            let Some(c) = self.chats.get_mut(id) else { return }; (c.sel, c.news) = (None, true); if let Some(d) = c.down.take() { self.chat_does(id, d); } return;
        }
        if what == 3 { self.queue_drop(id); } if what == 4 { if let Some(c) = self.chats.get_mut(id) { c.pan = None; } } if what != 0 { return; } let Some(c) = self.chats.get_mut(id) else { return }; let d = c.down.take(); if c.moved { if c.sel.is_some_and(|s| s.0 == s.1) { c.sel = None; } else if let Some(t) = self.chat_selected(id) { set_clip(t, true); self.offer_cite(id); } } else { c.sel = None; if let Some(d) = d { self.chat_does(id, d); } } if let Some(c) = self.chats.get_mut(id) { c.news = true; } }
    pub fn chat_selected(&self, id: &str) -> Option<String> { let c = self.chats.get(id)?; let (a, b) = c.sel?; let (a, b) = (a.min(b), a.max(b)); let l: Vec<&str> = (a.0..=b.0.min(c.laid.chunks.len().checked_sub(1)?)).filter_map(|i| { let t = &c.laid.chunks[i].1.text; t.get(if i == a.0 { a.1 } else { 0 }..if i == b.0 { b.1.min(t.len()) } else { t.len() }) }).filter(|s| !s.trim().is_empty()).collect(); let t = l.join("\n\n"); (!t.is_empty()).then_some(t) }
    pub fn chat_wheel(&mut self, id: &str, on: &On, dx: i32, dy: i32) {
        if let On::Hint(_) = on { return self.hint_wheel(id, -dy); }
        let (x, y) = self.pointer(); let Some(c) = self.chats.get_mut(id) else { return }; c.news = true;
        if *on == On::Bar { return self.chat_scroll(id, dy); } if *on == On::Input { let most = c.edit.tall(21.7 * self.scale) as i32 - c.input.h; if most > 0 { c.edit.top = (c.edit.top + dy).clamp(0, most); return; } }
        if let On::Edge(i) = on { if let Some((r, p)) = c.edge.tiles.get(*i) { flow::scroll(p, x - r.x, y - r.y, dx, dy, &mut c.slid); } return; }
        if let Some((r, p)) = &c.tray { if r.has(x, y) { flow::scroll(p, x - r.x, y - r.y, dx, dy, &mut c.slid); return; } }
        let py = y - c.body.y + c.top - c.column.1; let i = c.laid.chunks.iter().position(|k| py >= k.2 && py < k.2 + k.1.h); if let Some(i) = i { let k = &c.laid.chunks[i];
            if let (Some((r, Do::Act("pan", key))), true) = (k.1.hits.iter().rev().find(|h| h.0.has(x - c.column.0, py - k.2)), dy != 0 && *on == On::Body && !c.rolled.is_some_and(|t| t.elapsed() < Duration::from_millis(250))) { let (cx, cy) = ((x - c.column.0 - r.x) as f32 - r.w as f32 / 2.0, (py - k.2 - r.y) as f32 - r.h as f32 / 2.0); let v = c.pics.views.entry(key.clone()).or_insert((0.0, 0.0, 1.0)); let z = (v.2 * (-dy as f32 / self.scale * 0.002).exp()).clamp(0.25, 8.0); (v.0, v.1, v.2) = (cx - (cx - v.0) * z / v.2, cy - (cy - v.1) * z / v.2, z); return; }
            if flow::scroll(&k.1, x - c.column.0, py - k.2, dx, dy, &mut c.slid) { return; } } if dy == 0 { return; }
        let most = (c.tall - c.body.h).max(0); c.rolled = Some(Instant::now()); c.top = (c.top + dy).clamp(0, most); c.stick = c.top >= most - 2; c.zone = 0; c.sel = c.sel.filter(|_| true);
    }
    pub fn chat_text(&mut self, id: &str, t: &str) { if let Some(c) = self.chats.get_mut(id) { c.edit.put(t); c.tidy(); c.news = true; c.recall = None; } self.keep_draft(id); self.hint(id); self.caret(); }
    fn older(&mut self, id: &str) { if let Some(c) = self.chats.get_mut(id) { c.most += 20; c.stick = false; let from = c.tall; c.grab = -from; } self.redraw_chat(id); }
    /// By the keys: to the message of yours above what shows, or below it. Past the last one it is the end.
    pub fn to_mine(&mut self, id: &str, back: bool) {
        let near = self.z(8.0); let Some(c) = self.chats.get(id) else { return }; let l: Vec<(i64, i32)> = c.turns().map(|x| (x.1.at, x.2 + c.column.1 - near)).collect(); let most = (c.tall - c.body.h).max(0);
        let here = l.iter().position(|x| x.0 != 0 && x.0 == c.gone_to); let to = match (here, back) { (Some(i), true) => i.checked_sub(1), (Some(i), false) => Some(i + 1), (None, true) => l.iter().rposition(|x| x.1.min(most) < c.top - near), (None, false) => Some(l.iter().position(|x| x.1 > c.top + near).unwrap_or(l.len())) };
        let Some(to) = to else { if c.laid.hidden > 0 { self.older(id); } return }; let (sent, y) = l.get(to).copied().unwrap_or((0, most)); let by = y.clamp(0, most) - c.top;
        if let Some(c) = self.chats.get_mut(id) { c.gone_to = sent; c.stale = true; c.news = true; } self.chat_glide(id, by);
    }
    fn leave_mark(&mut self, id: &str) { if let Some(c) = self.chats.get_mut(id).filter(|c| c.gone_to != 0) { c.gone_to = 0; c.stale = true; c.news = true; } }
    pub fn chat_key(&mut self, id: &str, e: &KeyEvent) {
        self.leave_mark(id);
        if self.chats.get(id).is_some_and(|c| c.off) {
            let line = self.z(40.0); let m = self.mods; match &e.logical_key {
                Key::Named(NamedKey::ArrowUp) => return self.chat_scroll(id, -line), Key::Named(NamedKey::ArrowDown) => return self.chat_scroll(id, line), Key::Named(n @ (NamedKey::Home | NamedKey::End)) => return self.chat_scroll(id, if *n == NamedKey::Home { i32::MIN / 2 } else { i32::MAX / 2 }),
                Key::Character(k) if m.control_key() && !m.alt_key() && k.eq_ignore_ascii_case("c") => { if let Some(t) = self.chat_selected(id) { set_clip(t, false); } return; }
                Key::Named(NamedKey::Escape | NamedKey::PageUp | NamedKey::PageDown) => {} Key::Character(k) if m.control_key() && !m.alt_key() && matches!(&*k.to_lowercase(), "f" | "s") => {} _ => return }
        }
        let mic = self.mic_on(id); if mic == 3 { return; } if mic == 2 { match &e.logical_key { Key::Named(NamedKey::Escape) => return self.mic_stop(true), Key::Named(NamedKey::Enter) if !self.mods.shift_key() => {} Key::Named(NamedKey::Shift | NamedKey::Control | NamedKey::Alt | NamedKey::Super | NamedKey::ArrowUp | NamedKey::ArrowDown | NamedKey::ArrowLeft | NamedKey::ArrowRight | NamedKey::Home | NamedKey::End | NamedKey::PageUp | NamedKey::PageDown) => {} _ => self.mic_stop(false) } }
        if self.hint_key(id, e) { return; }
        let m = self.mods; let (ctrl, shift, alt) = (m.control_key(), m.shift_key(), m.alt_key()); let page = self.chats.get(id).map_or(0, |c| c.body.h - self.z(120.0));
        match &e.logical_key {
            Key::Named(NamedKey::Enter) if !shift => return self.submit(id),
            Key::Named(NamedKey::Escape) => { let c = self.chats.get_mut(id).unwrap(); if c.sel.take().is_some() { c.news = true; } else if c.editing.take().is_some() { let v = self.chat_of(id); let c = self.chats.get_mut(id).unwrap(); c.edit.set(st(&v, "draft")); c.files = v["draftFiles"].as_array().cloned().unwrap_or_default(); c.chips(); c.news = true; } else if !c.has_input() && (c.work().is_some() || c.starting.is_some()) { self.stop_chat(id); } return; }
            Key::Named(n @ (NamedKey::PageUp | NamedKey::PageDown)) => return self.chat_scroll(id, if *n == NamedKey::PageUp { -page } else { page }),
            Key::Named(n @ (NamedKey::Home | NamedKey::End)) if ctrl && self.chats[id].edit.text.is_empty() => return self.chat_scroll(id, if *n == NamedKey::Home { i32::MIN / 2 } else { i32::MAX / 2 }),
            Key::Character(k) if ctrl && !shift && !alt && k.eq_ignore_ascii_case("s") => return self.stash(id), Key::Character(k) if ctrl && !shift && !alt && k.eq_ignore_ascii_case("f") => return self.chat_find(id),
            Key::Character(k) if ctrl && k.eq_ignore_ascii_case("c") && self.chats[id].edit.sel().is_empty() => { if let Some(t) = self.chat_selected(id) { set_clip(t, false); } return; }
            Key::Character(k) if !ctrl && !alt && !self.chats[id].has_input() => { if let Some(i) = k.parse::<usize>().ok().filter(|i| *i > 0) { let there = self.chats[id].live.as_ref().and_then(|l| l.ask.as_ref()).and_then(|a| a["options"].as_array()?.iter().position(|o| o["key"].as_u64() == Some(i as u64) || o["key"].as_str() == Some(k)).or_else(|| a["options"].get(i - 1).filter(|o| !yes(&o["input"]) && !yes(&o["submit"])).map(|_| i - 1))); if let Some(n) = there { return self.answer_chat(id, n, None); } } }
            Key::Named(NamedKey::Tab | NamedKey::ArrowRight) if !shift && !ctrl && !alt && self.chats[id].idea().is_some() => { let t = self.chats.get_mut(id).unwrap().idea.take().unwrap(); return self.chat_text(id, &t); }
            Key::Named(NamedKey::Escape) if self.chats[id].idea().is_some() => { let c = self.chats.get_mut(id).unwrap(); c.idea = None; c.news = true; return; }
            Key::Named(NamedKey::ArrowUp) if alt && !shift && !ctrl && self.chats[id].edit.cur == 0 && self.chats[id].editing.is_none() => { let last = self.chat_of(id)["queuedMessages"].as_array().and_then(|l| l.last()).map(|m| st(m, "id").to_owned()); if let Some(m) = last { self.queue_act(id, "edit", &m); self.caret(); } return; }
            Key::Named(n @ (NamedKey::ArrowUp | NamedKey::ArrowDown)) if !shift && !ctrl && !alt => if self.recall(id, *n == NamedKey::ArrowUp) { return; },
            _ => {}
        }
        // In a list a new line goes on with it, and Tab moves an item in and out.
        let enter = e.logical_key == Key::Named(NamedKey::Enter); if (enter || e.logical_key == Key::Named(NamedKey::Tab)) && !ctrl && !alt && !m.super_key() { let c = self.chats.get_mut(id).unwrap(); if c.edit.md != crate::mdin::Mode::Off { if let Some(l) = crate::mdin::list_key(&c.edit.text, c.edit.sel(), !enter, shift) { if let Some((r, w, at)) = l { c.edit.swap(r, &w, at); c.news = true; c.tidy(); c.recall = None; self.keep_draft(id); self.hint(id); self.caret(); } return; } } }
        let App { fonts, chats, .. } = self; let Some(c) = chats.get_mut(id) else { return }; let r = c.edit.key(fonts, e, m); c.news = true;
        match r { Asks::Changed => { c.tidy(); c.recall = None; self.keep_draft(id); } Asks::Cut(t) => { c.tidy(); set_clip(t, false); self.keep_draft(id); } Asks::Copy(t) => set_clip(t, false), Asks::Paste => crate::app::paste(format!("chat:{id}"), false), _ => {} } self.hint(id); self.caret();
    }
    /// Earlier messages come back with the arrow up, as in a shell.
    fn recall(&mut self, id: &str, up: bool) -> bool {
        let Some(c) = self.chats.get_mut(id) else { return false }; let at = c.edit.cur; if up && at > 0 && c.recall.is_none() || !up && c.recall.is_none() || !c.edit.sel().is_empty() { return false; }
        let l: Vec<String> = c.segs.iter().flat_map(|s| &s.items).filter(|m| m.0["role"] == "user" && !yes(&m.0["resume"])).map(|m| said(st(&m.0, "text")).trim().to_owned()).filter(|t| !t.is_empty() && !t.starts_with(RESUME)).collect(); if l.is_empty() { return false; }
        let (i, draft) = c.recall.clone().map_or((l.len(), c.edit.text.clone()), |r| r); if up { if i == 0 { return true; } c.edit.set(&l[i - 1]); c.edit.cur = 0; c.edit.from = 0; c.recall = Some((i - 1, draft)); } else if i + 1 >= l.len() { c.edit.set(&draft); c.recall = None; } else { c.edit.set(&l[i + 1]); c.recall = Some((i + 1, draft)); } c.news = true; self.caret(); true
    }
    /// Go there bit by bit, however far it is.
    pub fn chat_glide(&mut self, id: &str, by: i32) { self.glide(Hit::Chat(id.into(), On::Bar), 0.0, -by as f32); }
    pub fn chat_scroll(&mut self, id: &str, by: i32) { if let Some(c) = self.chats.get_mut(id) { let most = (c.tall - c.body.h).max(0); c.top = c.top.saturating_add(by).clamp(0, most); c.stick = c.top >= most - 2; c.news = true; } }
    pub fn chat_button(&mut self, id: &str, b: &str) {
        match b {
            "sum" => self.open_work(id, "git"), "about" => self.about_menu(id), "mic" => self.mic(id), "send" => { if self.send_mode(id).0 == "Stop" { self.stop_chat(id); } else { self.submit(id); } } "end" => { let by = self.chats.get(id).map_or(0, |c| (c.tall - c.body.h).max(0) - c.top); self.chat_glide(id, by); } "attach" => crate::files::choose(crate::ask::File::Attach(id.into())),
            "cite" => self.cite_sel(id), "aside" => self.aside_sel(id), "unedit" => self.leave_edit(id), "ring" | "ctx" => { let c = crate::usage::Card::new(self, id, if b == "ctx" { "ctx" } else { "ring" }); self.open_sheet(Box::new(c)); } "model" => { let p = crate::picker::Picker::new(self, id); self.open_sheet(Box::new(p)); } "mode" | "genui" => self.chat_menu(id, b), "cwd" | "branch" | "pr" | "checks" => self.foot_click(id, b), "replied" => if let Some(q) = self.chats.get(id).and_then(|c| c.files.iter().find(|f| yes(&f["reply"]))).map(|f| st(f, "cite").to_owned()) { self.chat_link(id, &format!("reply:{q}")); }, "unreply" => { if let Some(c) = self.chats.get_mut(id) { c.files.retain(|f| !yes(&f["reply"])); c.news = true; } self.keep_draft(id); }
            _ => {}
        }
    }
    fn chat_does(&mut self, id: &str, d: Do) {
        match d {
            Do::Fold(k) => { if let Some(c) = self.chats.get_mut(id) { if !c.open.remove(&k) { c.open.insert(k); } c.stick = false; } self.redraw_chat(id); } Do::Older => self.older(id),
            Do::Copy(t) => { set_clip(t.to_string(), false); self.say("Copied"); } Do::Link(l) => self.chat_link(id, &l), Do::Pic(p) => self.chat_picture(id, &p),
            Do::Reply(t, who) => { if let Some(c) = self.chats.get_mut(id) { c.files.retain(|f| !yes(&f["reply"])); c.files.push(json!({ "cite": &*t, "reply": true, "agent": who })); c.chips(); c.news = true; } self.keep_draft(id); }
            Do::Undo(k) => { let n = self.chats.get(id).and_then(|c| c.laid.range(&k).map(|_| c.laid.files(&k).len())).unwrap_or(0); if n > 0 { self.confirm(format!("Undo this turn's changes to {n} file{}?", if n == 1 { "" } else { "s" }), "Undo", crate::app::Act::Chat(id.into(), format!("undo:{k}"))); } } Do::Act("ask", i) => if let Ok(i) = i.parse() { self.answer_chat(id, i, None); }, Do::Act("askfold", _) => { if let Some(c) = self.chats.get_mut(id) { c.folded = !c.folded; c.news = true; } }
            Do::Act("goal", v) => self.goal_does(id, &v),
            Do::Act("speak", v) => self.speak(id, &v),
            Do::Act("again", v) => self.rewind_chat(id, &v),
            Do::Act("shot", v) => { let (t, k) = (self.theme.clone(), self.scale); match flow::table_pic(&mut self.fonts, &t, k, &v) { Some(p) => { crate::app::clip_pic(p); self.say("Copied as a picture"); } None => self.say("This table is too large for a picture") } }
            Do::Act("queue", v) => { let (what, m) = v.split_once(':').unwrap_or((&v, "")); self.queue_act(id, what, m); } Do::Act("edge", v) => self.edge_does(id, &v), Do::Act("sources", v) => self.show_sources(id, crate::sources::unpacked(&v)), Do::Act("signin", h) => self.sign_in_to(&h), Do::Act("figure", v) => { let (what, key) = v.split_once(':').unwrap_or((&v, "")); if let Some(c) = self.chats.get_mut(id) { if what == "reset" { c.pics.views.remove(key); } else { let v = c.pics.views.entry(key.into()).or_insert((0.0, 0.0, 1.0)); let z = (v.2 * if what == "in" { 1.25 } else { 0.8 }).clamp(0.25, 8.0); *v = (v.0 * z / v.2, v.1 * z / v.2, z); } c.news = true; } } Do::Act(b, _) => self.chat_button(id, b), Do::Run(t) => self.run_code(id, &t),
            Do::Fork(s, i) => { self.fork_chat(id, s, i); } Do::Sub(s, i) => self.open_helper(id, s, i), Do::Diff(k) => self.open_diff(id, &k), Do::Skill(s) => self.skill_card(id, &s), Do::Thread(t) => self.open_thread(&t),
        }
    }
    /// Stop changing a waiting message: what was written before is back.
    pub fn leave_edit(&mut self, id: &str) { let v = self.chat_of(id); let Some(c) = self.chats.get_mut(id) else { return }; if c.editing.take().is_none() { return; } c.edit.set(st(&v, "draft")); c.files = v["draftFiles"].as_array().cloned().unwrap_or_default(); c.chips(); c.news = true; }
    pub fn queue_act(&mut self, id: &str, what: &str, m: &str) {
        match what {
            "send" => { let steer = self.chats.get_mut(id).is_some_and(|c| c.work().is_some()); self.send_queued(id, m, steer); }
            "pause" => { let idle = self.chats.get_mut(id).is_some_and(|c| c.work().is_none()); if let Some(c) = self.chats.get_mut(id) { if idle { c.queue_done = 0; } } self.chat_set(id, |c| { let on = c["queuePaused"] != true; if on { c["queuePaused"] = json!(true); } else { c.as_object_mut().unwrap().remove("queuePaused"); if idle { for m in list(c, "queuedMessages") { if !yes(&m["sendAt"]) { m["after"] = json!(0); } } } } }); }
            "remove" => { if self.chats.get(id).is_some_and(|c| c.editing.as_deref() == Some(m)) { self.leave_edit(id); } self.chat_set(id, |c| { let l = list(c, "queuedMessages"); l.retain(|x| x["id"] != m); if l.is_empty() { let o = c.as_object_mut().unwrap(); o.remove("queuedMessages"); o.remove("queuePaused"); } }); }
            "copy" => if let Some(x) = self.chat_of(id)["queuedMessages"].as_array().into_iter().flatten().find(|x| x["id"] == m) { set_clip([st(x, "typed"), st(x, "text")].into_iter().find(|t| !t.is_empty()).unwrap_or("").into(), false); if let Some(c) = self.chats.get_mut(id) { c.copied = Some((m.into(), Instant::now() + Duration::from_millis(1200))); } },
            "pic" => { let (n, m) = m.split_once(':').unwrap_or(("0", m)); let v = self.chat_of(id); let l: Vec<(usize, String)> = v["queuedMessages"].as_array().into_iter().flatten().find(|x| x["id"] == m).and_then(|x| x["files"].as_array()).into_iter().flatten().enumerate().filter(|f| yes(&f.1["image"])).map(|f| (f.0, st(f.1, "path").to_owned())).collect(); let at = l.iter().position(|f| f.0.to_string() == n).unwrap_or(0); self.view_pics(id, l.into_iter().map(|f| f.1).collect(), at, false); }
            "edit" => if let Some(x) = self.chat_of(id)["queuedMessages"].as_array().into_iter().flatten().find(|x| x["id"] == m).cloned() { self.keep_draft(id); if let Some(c) = self.chats.get_mut(id) { c.editing = Some(m.into()); c.edit.set(st(&x, "typed")); c.files = x["files"].as_array().cloned().unwrap_or_default(); c.chips(); } },
            _ => {}
        }
        self.redraw_chat(id);
    }
    fn undo_turn(&mut self, id: &str, key: &str) {
        let Some(range) = self.chats.get(id).and_then(|c| c.laid.range(key)) else { return }; let Some((from, to)) = range.split_once("..").map(|r| (r.0.to_owned(), r.1.to_owned())) else { return }; let files = self.chats[id].laid.files(key).to_vec(); if files.is_empty() { return; }
        let v = self.chat_of(id); let cwd = v["snaps"].as_array().into_iter().flatten().find(|s| s["from"] == from.as_str()).map(|s| st(s, "cwd").to_owned()).unwrap_or_else(|| self.chat_cwd(id)); let paths: Vec<String> = files.iter().map(|f| st(f, "path").to_owned()).collect();
        later(id, "undone", move || { let mut r = git::undo_turn(cwd.as_ref(), &from, &to, &paths); r["range"] = json!(range); r["n"] = json!(paths.len()); r });
    }
    pub fn chat_attach(&mut self, id: &str, paths: Vec<std::path::PathBuf>) {
        if let Some(k) = id.strip_prefix("ask:") { let k = k.to_owned(); return self.ask_attach(&k, paths); }
        if !self.chats.contains_key(id) { self.show_chat(id); }
        for p in paths { let n = p.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()); let s = p.to_string_lossy().into_owned();
            if p.is_dir() {
                // A folder is mentioned, like one picked after an @.
                let c = self.chats.get_mut(id).unwrap(); let word = if s.contains(char::is_whitespace) { format!("@\"{s}\"") } else { format!("@{s}") }; if !c.files.iter().any(|f| f["mention"] == *word) { c.files.push(json!({ "at": true, "dir": true, "mention": word, "name": p.file_name().map_or(s.to_string(), |n| n.to_string_lossy().into_owned()), "path": s })); }
                let (from, to) = (c.edit.from.min(c.edit.cur), c.edit.from.max(c.edit.cur)); let sp = if from > 0 && !c.edit.text[..from].ends_with(char::is_whitespace) { " " } else { "" }; let end = if c.edit.text[to..].starts_with(char::is_whitespace) { "" } else { " " };
                c.edit.put(&format!("{sp}{word}{end}")); c.chips(); c.news = true; continue;
            }
            let image = crate::md::is_image(&n) && !n.to_lowercase().ends_with(".svg"); let size = std::fs::metadata(&p).map_or(0, |m| m.len()); let mut f = json!({ "name": n, "path": s, "image": image, "size": size });
            if image { match std::fs::read(&p).ok().and_then(|b| threads::save_attachment(&self.thread_key(id), &json!(n), &json!({ "$b64": tv_core::util::b64(&b) })).ok()) { Some(q) if q.is_string() => f["path"] = q, _ => {} } }
            if let Some(c) = self.chats.get_mut(id) { let same = |x: &Value| x["path"] == f["path"] || image && yes(&x["image"]) && x["size"] == f["size"] && std::fs::read(st(x, "path")).ok().is_some_and(|b| std::fs::read(st(&f, "path")).ok() == Some(b)); if !c.files.iter().any(same) { c.attach(f); } } }
        self.keep_draft(id); self.redraw_chat(id);
    }
    /// The commands of a chat's menus: "what:value".
    pub fn chat_act(&mut self, id: &str, what: &str) {
        let (k, v) = what.split_once(':').unwrap_or((what, "")); if self.foot_act(id, k, v) || self.checks_act(id, k, v) || self.menu_act(id, k, v) { return; } let mut p = self.pick_of(id);
        match k { "access" => p.access = v.into(), "model" => { let (h, m) = v.split_once('|').unwrap_or((v, "default")); if h != p.harness { p.effort = "default".into(); } p.harness = h.into(); p.model = m.into(); } "effort" => p.effort = v.into(), "fast" => p.fast = !p.fast, "ultra" => p.ultra = !p.ultra,
            "genui" => { let v = v.to_owned(); let pick = p.value(); self.chat_set(id, |c| { if !c["opts"].is_object() { c["opts"] = pick; } c["opts"]["genui"] = json!(v); }); return self.redraw_chat(id); }
            "cwd" => { let d = v.to_owned(); self.chat_set(id, |c| { let o = c.as_object_mut().unwrap(); if d.is_empty() { o.insert("scratch".into(), json!(true)); o.remove("cwd"); o.remove("worktree"); } else { o.remove("scratch"); o.insert("cwd".into(), json!(d)); } o.remove("branch"); }); if !v.is_empty() { let d = v.to_owned(); if let Some(t) = self.model.of_tab(id).and_then(|w| w.holder(id)).and_then(|g| g.tabs.iter_mut().find(|t| t.id == id)) { t.set("cwd", json!(d)); } } self.foot_tick(id); self.all = true; return self.redraw_chat(id); }
            "btn" => return if v == "branch" { self.foot_click(id, "branch") }, "pickcwd" => return crate::files::choose(crate::ask::File::ChatDir(id.into())), "stop" => return self.stop_chat(id), "undo" => return self.undo_turn(id, v), "clear" => return self.new_thread(id), _ => return }
        self.set_pick(id, p);
    }
    pub fn chat_menu(&mut self, id: &str, b: &str) {
        use crate::menu::{Item, Menu}; use crate::icons::icon; let p = self.pick_of(id); let act = |s: String| Act::Chat(id.into(), s); let tick = |i: Item, on: bool| Item { on, ..i };
        let l = match b {
            "mode" => self.agents.access(&p.harness).iter().map(|a| tick(Item { danger: a.1 == "Full access", ..Item::new(icon(a.2), a.1, act(format!("access:{}", a.0))) }, a.0 == p.access)).collect::<Vec<_>>(),
            "genui" => { let off = self.genui_off(id); vec![tick(Item { tip: "The agent uses interactive UI where it helps".into(), ..Item::new(icon("squares-four"), "Interactive UI", act("genui:auto".into())) }, !off), tick(Item { tip: "Markdown only, no interactive UI".into(), ..Item::new(crate::menu::SLASHED, "Plain text", act("genui:off".into())) }, off)] }
            _ => vec![],
        };
        let r = self.hits.iter().rev().find(|h| matches!(&h.1, Hit::Chat(t, On::Btn(x)) if t == id && *x == b)).map(|h| h.0); let right = b == "mode"; let at = r.map_or(self.pointer(), |r| (r.x + if right { r.w } else { 0 }, r.y - self.z(6.0))); self.open_items(Menu { up: true, right, pick: true, chip: Some((id.into(), if right { "mode" } else { "genui" })), ..Menu::new(at, l) });
    }
}
#[cfg(test)] mod tests {
    use super::*;
    fn m(role: &str, text: &str, ts: &str) -> Value { json!({ "role": role, "text": text, "ts": ts }) }
    #[test] fn history() {
        let mut c = Chat::default(); c.take(json!({ "rev": 3, "segments": [{ "harness": "claude", "items": [m("user", "Hi there", "2026-01-01T10:00:00.000Z"), m("assistant", "Hello", "2026-01-01T10:00:05.000Z")] }] }));
        let mut v = json!({ "segments": [{ "harness": "claude", "since": 1 }], "createdAt": 1 }); let at = ms(&json!("2026-01-01T10:00:00.000Z")); c.pending.push(Pending { id: "a".into(), text: "Hi   there <terminalvibe_context x=\"1\">n</terminalvibe_context>".into(), at, opts: json!({ "model": "opus" }), ..Default::default() }); assert!(c.derive(&mut v)); assert!(c.pending.is_empty()); assert_eq!(v["title"], "Hi there"); assert_eq!(v["turnOptions"]["2026-01-01T10:00:00.000Z"]["model"], "opus"); assert_eq!(v["segments"][0]["used"], true);
        let was = c.segs[0].items[0].1; c.take(json!({ "rev": 4, "patch": [{ "harness": "claude", "count": 3, "changed": [[1, m("assistant", "Hello!", "2026-01-01T10:00:05.000Z")], [2, m("user", "More", "2026-01-01T10:01:00.000Z")]] }] })); v["interruptions"] = json!([{ "at": at + 7000, "why": "user" }]); c.derive(&mut v); assert_eq!((c.segs[0].items.len(), c.segs[0].items[0].1), (3, was)); assert_eq!(c.segs[0].items[1].0["interrupted"], "user"); assert_eq!(c.rev, 4);
        v["stopped"] = json!([{ "text": "never seen", "at": at + 30000 }]); c.derive(&mut v); assert_eq!(c.segs[0].items[2].0["text"], "never seen");
    }
    /// What a tab's colour, and the question before it closes, go by.
    #[test] fn runs_while_it_works() {
        let mut c = Chat::default(); assert!(!c.runs()); c.live = Some(Live { idle_at: now(), ..Default::default() }); assert!(!c.runs(), "it waits for the next message"); let mut on = |f: &dyn Fn(&mut Live)| { let mut l = Live { idle_at: now(), ..Default::default() }; f(&mut l); c.live = Some(l); c.runs() };
        assert!(on(&|l| l.busy = true)); assert!(on(&|l| l.ask = Some(json!({})))); assert!(on(&|l| l.compacting = true)); assert!(on(&|l| l.tasks = vec![json!({ "id": "a" })])); assert!(!on(&|_| {}));
        c.turn = Some(Turn { since: now() + 5, ..Default::default() }); assert!(c.runs(), "sent, and not begun"); c.turn = Some(Turn { since: now() - 5000, ..Default::default() }); assert!(!c.runs(), "answered");
    }
    #[test]
    fn a_command_from_the_list_is_no_file() {
        let chip = json!({ "at": true, "skill": "command", "mention": "/clear", "name": "/clear" }); let file = json!({ "mention": "[File 1]", "path": "/a" });
        assert!(besides("/clear", vec![chip.clone()]).is_empty()); assert_eq!(besides("/clear", vec![chip.clone(), file.clone()]).len(), 1); assert_eq!(besides("tell me what /clear does", vec![chip]).len(), 1); assert_eq!(besides("", vec![file]).len(), 1);
    }
    #[test] fn messages() { assert_eq!(message("look at [File 1]now", &[json!({ "mention": "[File 1]", "path": "/a b.rs" })]), "look at \"/a b.rs\" now"); assert_eq!(message("yes", &[json!({ "cite": "one\ntwo", "reply": true })]), ">\n> one\n> two\n\nyes"); }
}

#[test] fn pasted_things_are_chips() {
    let mut c = Chat::default(); let t = c.pasted("See https://a.example/b?c=1, '/x/my pic.png' and /y/z.rs. Not a/b.c or /tmp or /q/w.rs-x; again /y/z.rs https://a.example/b?c=1");
    assert_eq!(t, "See https://a.example/b?c=1, [Image 1] and [File 1]. Not a/b.c or /tmp or /q/w.rs-x; again [File 1] https://a.example/b?c=1");
    assert_eq!(c.edit.chips.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), ["my pic.png", "z.rs", "a.example/b"]); assert_eq!(message("x https://a.example/b?c=1", &c.files[2..]), "x https://a.example/b?c=1");
}
