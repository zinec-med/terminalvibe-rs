//! The list of chats, open and closed, of every workspace: beside the panes, or in the sidebar under the workspaces.
use crate::app::{Act, App, Field, Hit, SEARCH};
use crate::ask::Dialog;
use crate::chat::{api, now};
use crate::font::{MEDIUM, REGULAR};
use crate::icons::icon;
use crate::menu::{Item, Menu};
use crate::model::Ws;
use crate::paint::{Canvas, Rect};
use crate::theme::{mix, Rgb};
use crate::view::{field, mono};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

#[derive(Clone, PartialEq, Debug)] pub enum On { Body, Find, Filter, New, Sec(String), More(String), Card(String), Settle(String), Unpin(String), Kids(String), Parent(String), Kid(String), Edge, Pulls, Issues, Usage, Updates }
/// `place`: at the right, in the sidebar ("left"), or at the left with the workspaces at the right ("swap"). `typing`: 1 in the search, 2 a name.
#[derive(Default)] pub struct Shelf { open: bool, w: f32, pub place: String, low: Option<f32>, only: Option<String>, folds: HashMap<String, bool>, shown: HashMap<String, usize>, pub top: i32, pub tall: i32, find: Field, pub typing: u8, name: Option<(String, Field)>, sums: HashMap<String, ((u64, u64), Instant)>, branches: HashMap<String, (Option<String>, Instant)>, icons: HashMap<String, Option<Value>>, titling: HashSet<String>, room: Rect, second: i64, pub busy: bool,
    /// What was in it a moment ago, for while it is scrolled; whether that was used.
    kept: Option<(Instant, Vec<Row>)>, pub reused: bool,
    /// When the next thread that was put off is back; the one marked as unread while it is looked at.
    pub wake: Option<Instant>, pub held: Option<String> }
#[derive(Clone, Default, PartialEq, Debug)] struct Work { since: i64, wait: bool }
struct Kid { id: String, title: String, harness: String, work: Option<Work>, at: i64 }
struct Row { id: String, key: String, title: String, folder: String, cwd: String, project: String, branch: String, draft: bool, unsent: bool, updated: i64, work: Option<Work>, pinned: bool, kids_open: bool, done: bool, failed: bool, settled: i64, unread: bool, off: i64, quota: String, parent: Option<(String, String)>, forked: bool, agents: Vec<(String, String, String)>, open_in: Option<String>, kids: Vec<Kid> }

fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
fn yes(v: &Value) -> bool { !matches!(v, Value::Null | Value::Bool(false)) && v != "" && v != 0 }
fn some(v: &Value) -> bool { v.as_array().is_some_and(|l| !l.is_empty()) }
fn within(d: &str, what: &str) -> Option<usize> { let d = d.replace('\\', "/"); d.find(&format!("/.terminalvibe/{what}/")) }
pub fn scratch(d: &str) -> bool { within(d, "scratch").is_some_and(|i| { let r = d[i + "/.terminalvibe/scratch/".len()..].trim_end_matches(['/', '\\']); !r.is_empty() && !r.contains(['/', '\\']) }) }
/// What a chat's folder is called.
pub fn folder(d: &str) -> String { if d.is_empty() || scratch(d) { return "No project".into(); } d.split(['/', '\\']).rfind(|p| !p.is_empty()).unwrap_or(d).into() }
pub fn trim(d: &str) -> String { let t = d.trim_end_matches(['/', '\\']); if t.is_empty() || t.len() == 2 && t.ends_with(':') { d.into() } else { t.into() } }
fn day(at: i64) -> String { let t = crate::web::tm(at); format!("{} {}", crate::web::MONTHS[t.tm_mon as usize % 12], t.tm_mday) }
pub fn ago(at: i64, now: i64) -> String { if at == 0 { return String::new(); } let m = (now - at).max(0) / 60_000; match m { 0 => "now".into(), 1..=59 => format!("{m}m"), 60..=1439 => format!("{}h", m / 60), 1440..=10_079 => format!("{}d", m / 1440), _ => day(at) } }
fn secs(s: i64) -> String { if s < 60 { format!("{s}s") } else if s < 3600 { format!("{}m {}s", s / 60, s % 60) } else { format!("{}h {}m", s / 3600, s % 3600 / 60) } }
const IDLE: i64 = 2 * 86_400_000;
/// When a chat counts as settled: the user said so, or it is unused for two days. 0: it doesn't.
fn settled(chat: &Value, updated: i64, now: i64) -> i64 { let at = chat["settledAt"].as_i64().unwrap_or(0); if at > 0 && at >= updated { return at; } let from = updated.max(chat["keptAt"].as_i64().unwrap_or(0)); if from > 0 && now - from > IDLE { from + IDLE } else { 0 } }
/// The agent said that its limit is reached, and it hasn't answered since.
/// An agent's way to say that the quota is used up.
pub fn is_quota(m: &str) -> bool {
    static R: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^\s*(?:API Error:\s*)?(?:⚠\x{FE0F}?\s*(?:[\w-]+\s+){0,4}(?:quota|limit) (?:reached|exceeded)\b|(?:⚠\x{FE0F}?\s*)?(?:You['’]ve hit your usage limit\b|You['’]ve hit your (?:[\w-]+ )?limit\s*(?:·\s*)?resets\b|(?:(?:individual|weekly|session|daily)\s+)?quota (?:reached|exceeded)\b|(?:usage|rate) limit (?:reached|exceeded)\b))").unwrap()); R.is_match(m)
}
pub fn quota(chat: &Value) -> Option<(i64, String)> {
    let last = chat["errors"].as_array().and_then(|l| l.last()); let reply = Some(&chat["quotaReply"]).filter(|r| r.is_object()); let at = |v: Option<&Value>| v.and_then(|v| v["at"].as_i64()).unwrap_or(0); let e = if reply.is_some() && at(reply) > at(last) { reply } else { last }?; let t = at(Some(e)); if t <= chat["quotaRecoveredAt"].as_i64().unwrap_or(0) { return None; }
    let m = st(e, "message"); let m = ["Claude Code", "Codex", "Antigravity CLI", "Antigravity", "OpenCode", "ZCode"].iter().find_map(|n| m.strip_prefix(n)?.strip_prefix(':')).unwrap_or(m).trim_start(); is_quota(m).then(|| (t, m.to_owned()))
}
/// A turning ring with a gap: something works.
pub fn spinner(cv: &mut Canvas, r: Rect, c: Rgb, turn: f32) { tv_ui::look::spinner(cv, r, turn, c); }
pub fn turn() -> f32 { (now() % 900) as f32 / 900.0 }

impl Shelf {
    pub fn icon(&self, cwd: &str) -> Option<Value> { self.icons.get(cwd).cloned().flatten() }
    pub fn new() -> Shelf {
        let g = tv_core::store::get; let n = |k: &str| g(k).and_then(|v| v.parse::<f32>().ok()).filter(|v| *v > 0.0);
        Shelf { open: g("tv-threads-sidebar").is_some_and(|v| v == "1"), w: n("tv-threads-w").unwrap_or(284.0).clamp(220.0, 520.0), low: n("tv-threads-left-h"), place: g("tv-threads-place").filter(|p| p == "left" || p == "swap").unwrap_or("right".into()), only: g("tv-threads-project").map(|p| trim(&p)), ..Default::default() }
    }
}
/// Every chat: its id, its name, what is kept of it, its folder, and the workspace it is open in.
fn every<'a>(a: &'a App) -> impl Iterator<Item = (&'a str, &'a str, &'a Value, String, Option<&'a Ws>)> {
    let open = a.model.ws.iter().flat_map(|w| w.tabs().into_iter().filter_map(move |t| { let c = t.raw.get("chat").filter(|c| c.is_object())?; let d = if yes(&c["scratch"]) { st(c, "cwd") } else { c["cwd"].as_str().filter(|d| !d.is_empty()).or(t.str("cwd")).or(w.raw.get("cwd").and_then(Value::as_str)).unwrap_or("") }; Some((t.id.as_str(), t.label(), c, d.to_owned(), Some(w))) }));
    open.chain(a.closed.iter().filter(|t| t["chat"].is_object()).map(|t| { let c = &t["chat"]; let d = if yes(&c["scratch"]) { st(c, "cwd") } else { c["cwd"].as_str().filter(|d| !d.is_empty()).unwrap_or(st(t, "cwd")) }; (st(t, "id"), st(t, "label"), c, d.to_owned(), None) }))
}
fn said(c: &Value) -> bool { yes(&c["title"]) || some(&c["stopped"]) || some(&c["queuedMessages"]) || c["segments"].as_array().is_some_and(|l| l.iter().any(|s| yes(&s["used"]))) }
fn rows(a: &mut App) -> Vec<Row> {
    let work: HashMap<String, (Option<Work>, bool)> = a.chats.iter_mut().map(|(id, c)| (id.clone(), (c.work().map(|w| Work { since: w.since, wait: w.wait }), !c.pending.is_empty() || c.starting.is_some()))).collect();
    let t = now(); let busy = |id: &str| work.get(id).is_some_and(|w| w.0.is_some() || w.1); let key = |id: &str, c: &Value| c["storeId"].as_str().unwrap_or(id).to_owned();
    let mut kids: HashMap<String, Vec<(i64, Kid)>> = HashMap::new(); let mut titles: HashMap<String, String> = HashMap::new(); let mut trees: Vec<(String, String)> = vec![];
    for (id, label, c, _, _) in every(a) {
        let title = c["title"].as_str().filter(|t| !t.is_empty()).unwrap_or(label).to_owned(); if let (Some(r), Some(p)) = (c["worktree"]["root"].as_str(), c["worktree"]["project"].as_str()) { trees.push((r.into(), p.into())); }
        if let Some(p) = c["side"]["parentId"].as_str() { if said(c) || busy(id) { let made = c["createdAt"].as_i64().unwrap_or(0); let h = c["opts"]["harness"].as_str().or(c["segments"].as_array().and_then(|l| l.last()).and_then(|s| s["harness"].as_str())).unwrap_or("claude"); kids.entry(p.into()).or_default().push((made, Kid { id: id.into(), title: title.clone(), harness: h.into(), work: work.get(id).and_then(|w| w.0.clone()), at: c["updatedAt"].as_i64().unwrap_or(made) })); } }
        titles.insert(key(id, c), title);
    }
    for l in kids.values_mut() { l.sort_by_key(|k| k.0); }
    let mut out: Vec<Row> = every(a).filter(|(_, _, c, _, _)| c["side"].is_null() && c["subagent"].is_null()).filter_map(|(id, label, c, cwd, ws)| {
        let has = said(c) || busy(id); let draft = st(c, "draft").trim(); if !has && draft.is_empty() { return None; } let segs = c["segments"].as_array().map(Vec::as_slice).unwrap_or_default(); let last = segs.last();
        let mut hs: Vec<&str> = vec![]; for s in segs.iter().filter(|s| yes(&s["used"])) { let h = st(s, "harness"); if !h.is_empty() && !hs.contains(&h) { hs.push(h); } } if hs.is_empty() { if let Some(l) = last { hs.push(st(l, "harness")); } }
        let agents = hs.into_iter().map(|h| { let s = segs.iter().rev().find(|s| s["harness"] == h).unwrap_or(&Value::Null); let m = st(s, "model"); (h.to_owned(), m.to_owned(), st(s, "effort").to_owned()) }).collect();
        let updated = [&c["updatedAt"], last.map_or(&Value::Null, |l| &l["since"]), &c["createdAt"]].into_iter().find_map(|v| v.as_i64().filter(|n| *n > 0)).unwrap_or(0); let folder = folder(&cwd); let k = key(id, c); let work = work.get(id).and_then(|w| w.0.clone());
        let project = if folder == "No project" { String::new() } else { trim(within(&cwd, "worktrees").and_then(|_| trees.iter().find(|t| cwd.starts_with(&t.0))).map_or(&cwd, |t| &t.1)) }; let q = if has && work.is_none() { quota(c).map(|q| q.1).unwrap_or_default() } else { String::new() };
        let title = c["title"].as_str().filter(|t| !t.is_empty()).map(str::to_owned).or_else(|| (!has).then(|| draft.lines().next().unwrap_or("").chars().take(80).collect())).unwrap_or(label.to_owned());
        Some(Row { id: id.into(), title, folder, project, branch: c["branch"].as_str().map(str::to_owned).or_else(|| a.shelf.branches.get(&cwd)?.0.clone()).unwrap_or_default(), cwd, draft: ws.is_none() && !has, unsent: !draft.is_empty(), updated, pinned: yes(&c["pinned"]), kids_open: yes(&c["kidsOpen"]), done: q.is_empty() && work.is_none() && yes(&c["unseenCompletion"]), failed: q.is_empty() && work.is_none() && (yes(&c["lastFailed"]) || yes(&c["unseenError"])), settled: if work.is_some() { 0 } else { settled(c, updated, t) }, unread: work.is_none() && yes(&c["unread"]), off: if work.is_some() { 0 } else { crate::snooze::until(c, updated, t) }, quota: q, parent: c["forkOf"].as_str().and_then(|p| Some((p.to_owned(), titles.get(p)?.clone()))), forked: yes(&c["forkOf"]), agents, open_in: ws.map(|w| w.label().to_owned()), work, kids: vec![], key: k })
    }).collect();
    for r in &mut out { r.kids = kids.remove(&r.key).unwrap_or_default().into_iter().map(|k| k.1).collect(); }
    out.sort_by_key(|r| std::cmp::Reverse(r.updated)); out
}

impl Shelf { pub fn typed(&mut self) -> Option<&mut Field> { if self.typing == 1 { Some(&mut self.find) } else { self.name.as_mut().map(|n| &mut n.1) } } }
impl App {
    pub fn shelf_left(&self) -> bool { self.shelf.place == "left" }
    pub fn shelf_swap(&self) -> bool { self.shelf.place == "swap" }
    pub fn shelf_open(&self) -> bool { if self.shelf_left() { self.side_open() } else { self.shelf.open } }
    /// How much of the window's width it takes for itself.
    pub fn shelf_px(&self) -> i32 { if let Some(n) = self.slid_to(1) { return n; } if self.shelf.open && !self.shelf_left() { self.z(self.shelf.w).min((self.size.0 - self.z(200.0)).max(0)) } else { 0 } }
    /// Where the workspaces' sidebar starts.
    pub fn side_x(&self) -> i32 { if self.shelf_swap() { if let Some(n) = self.slid_to(0) { return self.size.0 - n; } self.size.0 - if self.side_open() { self.z(self.side_w) } else { self.side_px() } } else { 0 } }
    pub fn toggle_shelf(&mut self) { if self.shelf_left() { return; } self.slides(1, |a| a.shelf.open = !a.shelf.open); tv_core::store::set("tv-threads-sidebar", Some(if self.shelf.open { "1" } else { "" })); self.shelf_away(); self.layout(); }
    pub fn place_shelf(&mut self) { let s = Shelf::new(); self.shelf.place = s.place; self.shelf.open = s.open; self.layout(); }
    /// In the sidebar: its part of it.
    pub fn shelf_low(&self) -> Option<Rect> {
        if !self.shelf_left() { return None; } let z = |v: f32| self.z(v); let (top, h) = (z(crate::app::TITLE), self.size.1); let room = h - z(48.0) - top; let n = self.shelf.low.map_or(((h - top - z(10.0)) as f32 * 0.64) as i32, z).min(room - z(112.0)).max(z(120.0));
        Some(Rect::new(z(6.0), h - z(48.0) - n, z(self.side_w) - z(13.0), n))
    }
    pub fn shelf_rect(&self) -> Rect { if let Some(r) = self.shelf_low() { return r; } let (now, top) = (self.shelf_px(), self.z(crate::app::TITLE)); let w = if self.slid_to(1).is_some() { self.z(self.shelf.w).max(now) } else { now }; Rect::new(if self.shelf_swap() { 0 } else { self.size.0 - now }, top, w, self.size.1 - top) }
    pub fn shelf_drag(&mut self, grab: i32) {
        let (x, y) = self.pointer(); if self.shelf_left() { let h = (self.size.1 - self.z(48.0) - (y - grab)) as f32 / self.scale; self.shelf.low = Some(h.max(120.0)); if let Some(r) = self.shelf_low() { let h = r.h as f32 / self.scale; self.shelf.low = Some(h); tv_core::store::set("tv-threads-left-h", Some(&format!("{}", h.round()))); } }
        else { let w = if self.shelf_swap() { x } else { self.size.0 - x } as f32 / self.scale; self.shelf.w = w.clamp(220.0, 520.0); tv_core::store::set("tv-threads-w", Some(&format!("{}", self.shelf.w.round()))); } self.layout(); self.all = true;
    }
    pub fn shelf_away(&mut self) { if self.shelf.typing == 2 { self.shelf_named(true); } if self.shelf.typing != 0 { self.shelf.typing = 0; self.all = true; } }
    fn shelf_named(&mut self, keep: bool) { let Some((id, f)) = self.shelf.name.take() else { return }; self.shelf.typing = 0; self.all = true; let t: String = f.text.trim().chars().take(80).collect(); if keep && !t.is_empty() { self.thread_set(&id, |c| c["title"] = json!(t)); self.chat_label(&id); } }
    /// Change what is kept of a chat, open or closed.
    pub fn thread_set(&mut self, id: &str, f: impl FnOnce(&mut Value)) { if let Some(t) = self.closed.iter_mut().find(|t| t["id"] == id) { if !t["chat"].is_object() { t["chat"] = json!({}); } f(&mut t["chat"]); self.touch(); } else { self.chat_set(id, f); } self.all = true; }
    pub fn thread_id(&self, key: &str) -> Option<String> { if key == crate::picker::PAGES { return Some(key.into()); } every(self).find(|e| e.0 == key || e.2["storeId"] == key).map(|e| e.0.to_owned()) }
    /// The side chats of a thread, the first one first: what they are known by, and their names.
    pub fn sides_of(&self, key: &str, busy: &dyn Fn(&str) -> bool) -> Vec<(String, String)> { let mut l: Vec<(i64, String, String)> = every(self).filter(|e| e.2["side"]["parentId"] == key && (said(e.2) || busy(e.0))).map(|e| (e.2["createdAt"].as_i64().unwrap_or(0), e.0.to_owned(), e.2["title"].as_str().filter(|t| !t.is_empty()).unwrap_or(e.1).to_owned())).collect(); l.sort_by_key(|x| x.0); l.into_iter().map(|x| (x.1, x.2)).collect() }
    /// Where it works, open or not.
    pub fn thread_cwd(&self, id: &str) -> String { if self.tab(id).is_some() { return self.chat_cwd(id); } every(self).find(|e| e.0 == id).map(|e| e.3).unwrap_or_default() }
    pub fn thread_settled(&self, id: &str) -> bool { every(self).find(|e| e.0 == id).is_some_and(|(_, _, c, _, _)| { let up = [&c["updatedAt"], c["segments"].as_array().and_then(|l| l.last()).map_or(&Value::Null, |l| &l["since"]), &c["createdAt"]].into_iter().find_map(|v| v.as_i64().filter(|n| *n > 0)).unwrap_or(0); settled(c, up, now()) > 0 }) }
    /// The list as a phone shows it.
    pub fn phone_threads(&mut self) -> Vec<Value> {
        rows(self).into_iter().map(|r| {
            let c = self.thread_chat(&r.id).unwrap_or_default(); let last = c["segments"].as_array().and_then(|l| l.last()).cloned().unwrap_or_default(); let h = st(&last, "harness").to_owned(); let g = &self.agents;
            let m = st(&last, "model"); let name = if h.is_empty() { String::new() } else if m.is_empty() || m == "default" { g.name(&h).to_owned() } else { let n = g.model_name(&crate::models::Pick { harness: h.clone(), model: m.into(), effort: String::new(), access: String::new(), fast: false, ultra: false }, true); n.rsplit('/').next().unwrap_or(&n).trim().to_owned() };
            let e = st(&last, "effort"); let e = if e.is_empty() || e == "default" { String::new() } else { crate::models::effort_name(e) }; let model = if e.is_empty() { name } else if name.is_empty() { e } else { format!("{name} ·\u{a0}{e}") }; let mut hs: Vec<&str> = if h.is_empty() { vec![] } else { vec![&h] }; for a in &r.agents { if !a.0.is_empty() && !hs.contains(&&*a.0) { hs.push(&a.0); } }
            let ws = self.model.of_tab(&r.id).map(|w| (w.id.clone(), w.label().to_owned())).or_else(|| { let w = self.closed.iter().find(|t| t["id"] == r.id.as_str())?["workspaceId"].as_str()?; self.model.ws.iter().find(|x| x.id == w).map(|w| (w.id.clone(), w.label().to_owned())) }).unwrap_or_default();
            json!({ "id": r.key, "title": r.title, "folder": r.folder, "cwd": r.cwd, "branch": r.branch, "updated": r.updated, "wsId": ws.0, "wsLabel": ws.1, "working": r.work.is_some(), "since": r.work.as_ref().map_or(0, |w| w.since), "harness": h, "bin": if h.is_empty() { "" } else { g.bin(&h) }, "model": model, "pinned": r.pinned, "open": r.open_in.is_some(), "harnesses": hs,
                "settled": r.work.is_none() && r.settled > 0, "ask": self.chats.get(&r.id).and_then(|c| c.live.as_ref()).is_some_and(|l| l.ask.is_some()), "draft": r.draft, "done": yes(&c["unseenCompletion"]) })
        }).collect()
    }
    pub fn thread_chat(&self, id: &str) -> Option<Value> { every(self).find(|e| e.0 == id).map(|e| e.2.clone()) }
    /// The threads that are put off: until when, and whether something new came.
    pub fn put_off(&self) -> Vec<(String, i64, bool)> { every(self).filter_map(|(id, _, c, _, _)| { let t = c["snoozedUntil"].as_i64()?; Some((id.to_owned(), t, c["updatedAt"].as_i64().unwrap_or(0) > c["snoozedAt"].as_i64().unwrap_or(0))) }).collect() }
    fn thread_off(&self, id: &str) -> bool { self.thread_chat(id).is_some_and(|c| c["snoozedUntil"].as_i64().unwrap_or(0) > now()) }
    pub fn thread_flag(&mut self, id: &str, k: &str, on: bool) { let k = k.to_owned(); self.thread_set(id, |c| { let Some(o) = c.as_object_mut() else { return }; if on { o.insert(k.clone(), if k == "settledAt" { json!(now()) } else { json!(true) }); if k == "settledAt" { o.remove("keptAt"); } } else { o.remove(&k); if k == "settledAt" { o.insert("keptAt".into(), json!(now())); } } }); }
    /// Say what became of a thread, with a way back.
    pub fn put_away(&mut self, what: &str, id: &str, back: &str) { let t: String = self.thread_title(id).chars().take(60).collect(); self.toast(crate::toasts::Toast::new(crate::toasts::Kind::Plain, format!("“{}” is {what}", t.trim())).with("Undo", Act::Shelf(back.into(), id.into()))); }
    /// The title of the chat with this key, open or not.
    /// When the other chats worked in this folder: from, to.
    pub fn others_in(&self, id: &str, cwd: &str) -> Vec<(i64, i64)> {
        let mut out = vec![]; for (o, _, c, _, _) in every(self).filter(|e| e.0 != id) { let Some(l) = c["snaps"].as_array() else { continue }; let at = |s: &Value| s["at"].as_i64().unwrap_or(0);
            for (n, s) in l.iter().enumerate().filter(|s| s.1["cwd"] == cwd) { let end = s["endAt"].as_i64().or_else(|| l.get(n + 1).map(at)).unwrap_or(if n + 1 == l.len() && self.working.contains_key(o) { i64::MAX } else { at(s) }); out.push((at(s), end)); } } out
    }
    pub fn thread_name(&self, key: &str) -> Option<String> { every(self).find(|e| e.2["storeId"].as_str().unwrap_or(e.0) == key).map(|e| e.2["title"].as_str().filter(|t| !t.is_empty()).unwrap_or(e.1).to_owned()) }
    pub fn thread_title(&self, id: &str) -> String { every(self).find(|e| e.0 == id).map_or(String::new(), |e| e.2["title"].as_str().filter(|t| !t.is_empty()).unwrap_or(e.1).to_owned()) }
    pub fn thread_meta(&self, id: &str) -> Value {
        if self.tab(id).is_some() { return self.chat_meta(id); } let Some((_, label, c, cwd, _)) = every(self).find(|e| e.0 == id) else { return Value::Null };
        json!({ "id": c["storeId"].as_str().unwrap_or(id), "title": c["title"].as_str().unwrap_or(label), "projectId": null, "cwd": cwd, "createdAt": c["createdAt"], "segments": c["segments"].as_array().into_iter().flatten().map(|s| { let mut s = s.clone(); if !yes(&s["cwd"]) { s["cwd"] = json!(cwd); } s }).collect::<Vec<_>>() })
    }
    /// Its own folders and pictures, asked for when they are shown.
    pub fn project_icon(&mut self, cwd: &str) -> Option<Value> {
        if cwd.is_empty() || scratch(cwd) { return None; } if let Some(v) = self.shelf.icons.get(cwd) { return v.clone(); } self.shelf.icons.insert(cwd.into(), None); let d = cwd.to_owned();
        std::thread::spawn(move || if let Ok(v) = api("project:icon", &[json!(d)]) { if v.is_string() { crate::tell(crate::Ev::Chat(String::new(), "project-icon", json!({ "cwd": d, "v": v }))); } }); None
    }
    /// The branch a folder is on, as far as is known.
    pub fn branch_known(&self, cwd: &str) -> Option<String> { self.shelf.branches.get(cwd).and_then(|b| b.0.clone()).filter(|b| !b.is_empty()) }
    /// How many lines aren't committed in a folder, as far as is known; looked at again when that is `old` seconds ago.
    pub fn sum_known(&self, cwd: &str) -> Option<(u64, u64)> { self.shelf.sums.get(cwd).map(|s| s.0).filter(|s| s.0 + s.1 > 0) }
    pub fn sum_of(&mut self, cwd: &str, old: u64) { if cwd.is_empty() || self.shelf.sums.get(cwd).is_some_and(|b| b.1.elapsed() < Duration::from_secs(old)) { return; } let was = self.shelf.sums.get(cwd).map_or((0, 0), |s| s.0); self.shelf.sums.insert(cwd.into(), (was, Instant::now())); let d = cwd.to_owned(); std::thread::spawn(move || if let Ok(v) = api("git:sum", &[json!(d)]) { crate::tell(crate::Ev::Chat(String::new(), "sum", json!({ "cwd": d, "v": v }))); }); }
    pub fn branch_forget(&mut self, cwd: &str) { self.shelf.branches.remove(cwd); }
    pub fn branch_of(&mut self, cwd: &str, old: u64) { if cwd.is_empty() || self.shelf.branches.get(cwd).is_some_and(|b| b.1.elapsed() < Duration::from_secs(old)) { return; } let was = self.shelf.branches.get(cwd).and_then(|b| b.0.clone()); self.shelf.branches.insert(cwd.into(), (was, Instant::now())); let d = cwd.to_owned(); std::thread::spawn(move || if let Ok(v) = api("git:branch", &[json!(d)]) { crate::tell(crate::Ev::Chat(String::new(), "branch", json!({ "cwd": d, "v": v }))); }); }
    pub fn shelf_said(&mut self, what: &str, v: &Value) {
        let cwd = st(v, "cwd"); match what {
            "project-icon" => { self.shelf.icons.insert(cwd.into(), Some(v["v"].clone())); self.sheet(|s, a| { s.told(a, "icon", Value::Null); true }); }
            "sum" => { let n = (v["v"][0].as_u64().unwrap_or(0), v["v"][1].as_u64().unwrap_or(0)); if self.shelf.sums.insert(cwd.into(), (n, Instant::now())).is_some_and(|w| w.0 == n) { return; } }
            "branch" => { let b = v["v"].as_str().map(str::to_owned); if self.shelf.branches.get(cwd).is_some_and(|x| x.0 == b) { return; } if let Some(b) = &b { let l: Vec<String> = every(self).filter(|e| e.3 == cwd && e.2["branch"].as_str().is_some_and(|x| !x.is_empty() && x != b)).map(|e| e.0.to_owned()).collect(); for id in l { self.thread_set(&id, |c| c["branch"] = json!(b)); self.redraw_chat(&id); } } self.shelf.branches.insert(cwd.into(), (b, Instant::now())); }
            "retitled" => { let id = st(v, "id").to_owned(); self.shelf.titling.remove(&id); match v["title"].as_str().filter(|t| !t.is_empty()) { Some(t) => { self.thread_set(&id, |c| c["title"] = json!(t)); self.chat_label(&id); } None => self.say("Could not generate a title") } }
            _ => {}
        }
        self.all = true;
    }
    pub fn retitle(&mut self, id: &str) {
        if !self.shelf.titling.insert(id.into()) { return; } let how = st(&self.set["threadSettings"], "titleWords").to_owned(); let s = self.set["threadSettings"]["titles"].as_str().unwrap_or("").to_owned(); let (h, m) = s.split_once('|').map_or((s.as_str(), ""), |x| x); let c = self.thread_chat(id).unwrap_or_default(); let h = if self.agents.known(h) { h.to_owned() } else { self.agents.pick(&c).harness }; let (m, meta, id, was) = (if m.is_empty() { Value::Null } else { json!(m) }, self.thread_meta(id), id.to_owned(), st(&c, "title").to_owned());
        std::thread::spawn(move || { let first = tv_core::threads::history(&meta).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).and_then(|v| v.as_array()?.iter().flat_map(|h| h["items"].as_array().into_iter().flatten()).find(|m| m["role"] == "user" && yes(&m["text"])).map(|m| st(m, "text").to_owned())).unwrap_or(was); let t = if first.is_empty() { Value::Null } else { json!(tv_core::agentcli::title(&h, &first, &m, &how, &tv_core::util::env())) }; crate::tell(crate::Ev::Chat(String::new(), "retitled", json!({ "id": id, "title": t }))); });
    }
    /// The next time something of it changes by itself.
    pub fn shelf_tick(&mut self, at: Instant) -> Option<Instant> {
        if !self.shelf_open() { return None; } let s = now() / 1000; let s = if self.shelf.busy { s } else { s / 60 }; if s != self.shelf.second { self.shelf.second = s; self.all = true; }
        Some(at + Duration::from_millis(if self.shelf.busy { 1000 - (now() % 1000) as u64 } else { 60_000 - (now() % 60_000) as u64 } + 5))
    }
    pub fn shelf_click(&mut self, on: On, n: u8) {
        let typing = self.shelf.typing; if on != On::Find { self.shelf_away(); }
        match on {
            On::Body => {} On::Find => { self.shelf_away(); self.shelf.typing = 1; if n > 1 { self.shelf.find.all = !self.shelf.find.text.is_empty(); } self.caret(); }
            On::Filter => self.shelf_filter(), On::New => self.palette(crate::palette::Mode::Projects), On::Edge => self.drag = Some(crate::app::Drag::Shelf(self.pointer().1 - self.shelf_low().map_or(0, |r| r.y))),
            On::Sec(s) => { let was = self.shelf.folds.get(&s).copied().unwrap_or(s == "settled" || s == "snoozed"); self.shelf.folds.insert(s, !was); } On::More(s) => *self.shelf.shown.entry(s).or_insert(10) += 25,
            On::Settle(id) if self.thread_off(&id) => self.snooze(&id, 0),
            On::Settle(id) => { let c = self.thread_chat(&id).unwrap_or_default(); let up = rows(self).iter().find(|r| r.id == id).map_or(0, |r| r.updated); let on = settled(&c, up, now()) == 0; self.thread_flag(&id, "settledAt", on); if on { self.put_away("settled", &id, "settle"); } }
            On::Unpin(id) => { self.thread_flag(&id, "pinned", false); self.put_away("no longer pinned", &id, "pin"); } On::Kids(id) => { let o = self.thread_chat(&id).is_some_and(|c| yes(&c["kidsOpen"])); self.thread_flag(&id, "kidsOpen", !o); }
            On::Parent(id) => if let Some(p) = self.thread_chat(&id).and_then(|c| c["forkOf"].as_str().map(str::to_owned)) { self.open_thread(&p); },
            On::Card(id) => if n == 2 && typing != 2 { self.rename_thread(&id); } else { let id2 = id.clone(); self.drag = Some(crate::app::Drag::Thread(id2, false)); },
            On::Kid(id) => self.open_thread(&id), On::Usage => self.open_usage(), On::Updates => self.open_updates(), On::Pulls => self.shortcut_later("pullRequests"), On::Issues => self.shortcut_later("issues"),
        }
        self.all = true;
    }
    fn shortcut_later(&mut self, k: &str) { self.shortcut(k); }
    fn rename_thread(&mut self, id: &str) { let t = self.thread_title(id); if rows(self).iter().any(|r| r.id == id && r.draft) { return; } let n = t.len(); self.shelf.name = Some((id.into(), Field { text: t, cur: n, all: true, ..Default::default() })); self.shelf.typing = 2; self.caret(); self.all = true; }
    /// Let go over the panes: into the message being written there, as a link with all of its history.
    pub fn thread_dropped(&mut self, id: &str) {
        let (x, y) = self.pointer(); let Hit::Chat(to, _) = self.at(x, y) else { return }; self.cite_thread(id, to);
    }
    /// Other threads that were used, the latest first: their ids, titles and folders.
    pub fn other_threads(&self, id: &str) -> Vec<(String, String, String)> {
        let own = every(self).find(|e| e.0 == id).map(|e| e.2["storeId"].as_str().unwrap_or(id).to_owned()).unwrap_or_default();
        let mut l: Vec<(i64, (String, String, String))> = every(self).filter(|(i, _, c, _, _)| *i != id && c["storeId"].as_str().unwrap_or(i) != own && said(c) && c["subagent"].is_null()).map(|(i, n, c, d, _)| (c["updatedAt"].as_i64().or(c["createdAt"].as_i64()).unwrap_or(0), (i.to_owned(), c["title"].as_str().filter(|t| !t.is_empty()).unwrap_or(n).to_owned(), folder(&d)))).collect();
        l.sort_by_key(|x| std::cmp::Reverse(x.0)); l.into_iter().map(|x| x.1).collect()
    }
    /// A thread goes into the message being written in `to`.
    pub fn cite_thread(&mut self, id: &str, to: String) {
        let key = |a: &App, id: &str| every(a).find(|e| e.0 == id).map(|e| e.2["storeId"].as_str().unwrap_or(id).to_owned()).unwrap_or_default(); let (k, name) = (key(self, id), self.thread_title(id));
        if k == key(self, &to) { return self.say("That is this thread"); } if self.chats.get(&to).is_some_and(|c| c.files.iter().any(|f| f["thread"] == k.as_str())) { return; } let mut meta = self.thread_meta(id); meta["names"] = crate::models::AGENTS.iter().map(|a| (a.0.to_owned(), json!(a.1))).collect::<serde_json::Map<_, _>>().into();
        std::thread::spawn(move || { let p = tv_core::threads::handoff(&meta).ok().map(|p| p.to_string_lossy().into_owned()); crate::tell(crate::Ev::Chat(to, "thread-ref", json!({ "thread": k, "name": name, "path": p }))); });
    }
    pub fn shelf_key(&mut self, e: &KeyEvent) {
        let m = self.mods; match (&e.logical_key, self.shelf.typing) {
            (Key::Named(NamedKey::Escape), 1) => { if self.shelf.find.text.is_empty() { self.shelf.typing = 0; } else { self.shelf.find = Field::default(); } } (Key::Named(NamedKey::Escape), _) => self.shelf_named(false),
            (Key::Named(NamedKey::Enter), 2) => self.shelf_named(true), (Key::Named(NamedKey::Enter), _) => { let l = self.shelf_list(rows_of); if let Some(id) = l.first().cloned() { self.shelf_away(); self.open_thread(&id); } }
            (_, 1) => { let was = self.shelf.find.text.clone(); self.shelf.find.key(e, m); if was != self.shelf.find.text { self.shelf.top = 0; } } _ => if let Some(n) = &mut self.shelf.name { n.1.key(e, m); },
        }
        self.caret(); self.all = true;
    }
    pub fn shelf_text(&mut self, t: &str) { if self.shelf.typing == 1 { self.shelf.find.put(t); self.shelf.top = 0; } else if let Some(n) = &mut self.shelf.name { n.1.put(t); } self.all = true; }
    fn shelf_list<T>(&mut self, f: impl Fn(&App, Vec<Row>) -> T) -> T { let r = rows(self); f(self, r) }
    fn shelf_filter(&mut self) {
        let Some(at) = self.hits.iter().rev().find(|h| h.1 == Hit::Shelf(On::Filter)).map(|h| (h.0.x, h.0.y + h.0.h + self.z(6.0))) else { return }; let mut seen: Vec<(String, String)> = vec![]; for r in rows(self) { if !seen.iter().any(|s| s.0 == r.project) { seen.push((r.project, r.folder)); } }
        let only = self.shelf.only.clone(); let it = |i: &str, l: String, k: String, on: bool| Item { picked: on, ..Item::new(icon(i), l, Act::Shelf("only".into(), k)) }; let mut l = vec![it("folders", "All projects".into(), "*".into(), only.is_none())];
        for (p, n) in seen { let on = only.as_deref() == Some(&p); let pic = self.project_icon(&p); l.push(Item { pic, ..it(if p.is_empty() { "selection" } else { "folder" }, if p.is_empty() { "No project".into() } else { n }, p, on) }); }
        self.open_items(Menu { find: Some((Field::default(), "Search projects…")), ..Menu::new(at, l) });
    }
    /// The right button on it.
    pub fn shelf_menu(&mut self, on: &On) {
        self.shelf_away(); let at = self.pointer(); let i = |ic: &str, l: &'static str, w: &str, id: &str| Item::new(icon(ic), l, Act::Shelf(w.into(), id.into())); let id = match on { On::Card(i) | On::Settle(i) | On::Unpin(i) | On::Kids(i) | On::Parent(i) | On::Kid(i) => i.clone(), On::Pulls | On::Issues | On::Usage | On::Updates | On::Edge | On::Find | On::Filter | On::New => return,
            _ => { if self.by_project() { return; } let hid = self.shelves_hidden(); let l = SHELVES.iter().map(|s| Item { check: Some(!hid.contains(&s.0.to_owned())), ..i(s.2, s.1, "shelf", s.0) }).collect(); return self.open_items(Menu::new(at, l)); } };
        let Some(r) = rows(self).into_iter().find(|r| r.id == id) else { if let On::Kid(_) = on { self.open_items(Menu::new(at, vec![i("chats-circle", "Open", "open", &id), i("pencil-simple", "Rename", "rename", &id), Item { sep: true, ..i("trash", "Delete side chat", "delete", &id) }.red()])); } return };
        let mut l = vec![i("chats-circle", "Open", "open", &id)]; if r.parent.is_some() { l.push(i("git-fork", "Open parent thread", "parent", &id)); } l.push(i("pencil-simple", "Rename", "rename", &id)); l.push(i("sparkle", "Regenerate title", "title", &id)); l.push(if r.pinned { i("push-pin-slash", "Unpin", "unpin", &id) } else { i("push-pin", "Pin", "pin", &id) });
        if !r.draft && r.work.is_none() { let at = self.reset_of(&id); l.extend(crate::snooze::items(&id, r.unread || r.done || r.failed, r.off > 0, now(), at)); } if !self.by_project() && r.off == 0 { l.push(if r.settled > 0 { i("arrow-u-up-left", "Un-settle", "settle", &id) } else { i("check", "Settle", "settle", &id) }); } if let Some(h) = self.chats.get(&id).and_then(|c| c.live.as_ref()).map(|l| l.harness.clone()).or(self.cli.get(&id).and_then(|_| self.agent_in(&id)).map(Into::into)) { l.push(Item { sep: true, ..Item::new(icon("terminal-window"), format!("Show {} terminal", self.agents.name(&h)), Act::Shelf("terminal".into(), id.clone())) }); l.push(Item { ..Item::new(icon("stop-circle"), format!("Stop {}", self.agents.name(&h)), Act::Shelf("stop".into(), id.clone())) }); }
        if !r.draft && r.work.is_none() && self.can_move(&id) { l.push(Item { sep: true, ..i("folder-open", "Move to project…", "move", &id) }); }
        if r.cwd.is_empty() { l.push(Item { sep: true, ..i("copy", "Copy thread ID", "copy", &r.key) }); } else { l.push(Item { sep: true, ..i("copy", "Copy folder path", "copy", &r.cwd) }); l.push(i("copy", "Copy thread ID", "copy", &r.key)); } l.push(i("trash", "Delete thread", "delete", &id).bad()); self.open_items(Menu::new(at, l));
    }
    pub fn shelf_act(&mut self, what: &str, id: &str, sure: bool) {
        match what {
            "only" => { self.shelf.only = if id == "*" { None } else { Some(id.into()) }; tv_core::store::set("tv-threads-project", self.shelf.only.as_deref()); self.shelf.top = 0; }
            "shelf" => { let mut h = self.shelves_hidden(); if h.contains(&id.to_owned()) { h.retain(|s| s != id); } else { h.push(id.into()); } crate::settings::put(self, "thread.shelvesHidden", json!(h)); }
            "open" => self.open_thread(id), "parent" => self.shelf_click(On::Parent(id.into()), 1), "rename" => if self.shelf_open() && self.hits.iter().any(|h| h.1 == Hit::Shelf(On::Card(id.into()))) { self.rename_thread(id); } else { let t = self.thread_title(id); self.ask_line(Dialog::line("Rename thread", &t, Act::Shelf("named".into(), id.into()))); },
            "move" => { let p = crate::palette::Palette::moving(self, id); self.open_sheet(Box::new(p)); } "title" => self.retitle(id), "pin" => self.thread_flag(id, "pinned", true), "unpin" => self.shelf_click(On::Unpin(id.into()), 1), "settle" => self.shelf_click(On::Settle(id.into()), 1), "stop" => { self.end_agent(id); self.leave_cli(id); self.redraw_chat(id); } "terminal" => { self.go_to(id); if self.talks(id) { self.flip(id); } } "copy" => crate::app::set_clip(id.to_owned(), false),
            "delete" if !sure => { let t = self.thread_title(id); let what = if self.thread_chat(id).is_some_and(|c| yes(&c["side"])) { "side chat" } else { "thread" }; self.ask_line(Dialog { ready: true, danger: true, label: format!("Delete {what} \"{t}\"? Its saved history is removed."), ok: "Delete", act: Act::Shelf("delete".into(), id.into()), ..Default::default() }); }
            "unread" | "read" => self.set_unread(id, what == "unread"), "wake" => self.snooze(id, 0),
            "snooze" => self.ask_line(Dialog { ok: "Snooze", ..Dialog::line("Snooze for how long, or until when? Like 2h, 45m or 17:30", "1h", Act::Shelf("snooze-for".into(), id.into())) }),
            _ if what.starts_with("snooze:") => self.snooze(id, what[7..].parse().unwrap_or(0)),
            "delete" => self.delete_chat(id), _ => {}
        }
        self.all = true;
    }
    pub fn shelf_renamed(&mut self, id: &str, t: &str) { let t: String = t.trim().chars().take(80).collect(); if !t.is_empty() { self.thread_set(id, |c| c["title"] = json!(t)); self.chat_label(id); } }
    fn delete_chat(&mut self, id: &str) {
        let Some(c) = self.thread_chat(id) else { return }; let key = c["storeId"].as_str().unwrap_or(id).to_owned(); if self.tab(id).is_some() { self.drop_tab(id); self.changed(); } self.closed.retain(|t| t["chat"]["storeId"].as_str().unwrap_or(st(t, "id")) != key);
        let mut tree = Some(c["worktree"].clone()).filter(|w| yes(&w["root"])).unwrap_or_default(); if let Some(root) = tree["root"].as_str() { let mut l: Vec<(bool, String)> = every(self).filter(|e| e.3.starts_with(root)).map(|e| (yes(&e.2["side"]), e.0.to_owned())).collect(); l.sort(); if let Some((_, h)) = l.first().cloned() { let w = std::mem::take(&mut tree); self.thread_set(&h, |c| c["worktree"] = w); } }
        let dir = if yes(&c["scratch"]) { c["cwd"].clone() } else { Value::Null }; std::thread::spawn(move || { if let Ok(r) = api("threads:delete", &[json!(key), dir, tree.clone()]) { if let Some(w) = r["worktreeKept"].as_str() { crate::tell(crate::Ev::Said(String::new(), format!("Kept its worktree, {w}"), st(&tree, "root").into())); } } }); self.touch(); self.all = true;
    }
    fn by_project(&self) -> bool { crate::settings::value(self, "thread.layout") == "project" }
    fn shelves_hidden(&self) -> Vec<String> { self.set["threadSettings"]["shelvesHidden"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(Into::into)).collect() }
    pub fn shelf_tip(&mut self, on: &On) -> Option<crate::app::Tip> {
        let line = |t: &str| Some(crate::app::Tip { head: t.into(), ..Default::default() });
        let id = match on { On::Filter => return line(&match self.shelf.only.as_deref() { None => "Filter by project".into(), Some(p) => format!("Filter: {}", folder(p)) }), On::New => return line("New thread"), On::Pulls => return line(&self.with_key("Pull requests", "pullRequests")), On::Issues => return line(&self.with_key("Issues", "issues")), On::Usage => return line(&self.with_key("Usage limits", "usageLimits")), On::Updates => return line(&self.updates.label()), On::Unpin(_) => return line("Unpin thread"), On::Kids(_) => return line("Side chats"),
            On::Parent(id) => { let r = rows(self).into_iter().find(|r| r.id == *id)?; return line(&format!("Open parent: {}", r.parent?.1)); } On::Settle(_) => return None, On::Kid(id) => { let r = rows(self).into_iter().flat_map(|r| r.kids).find(|k| k.id == *id)?; return line(&r.title); } On::Card(id) => id.clone(), _ => return None };
        let r = rows(self).into_iter().find(|r| r.id == id)?; let mut t = crate::app::Tip { head: if r.draft { "Draft".into() } else { r.title.clone() }, ..Default::default() }; let mut add = |i: &str, l: String| t.rows.push((icon(i), l)); if !r.quota.is_empty() { add("warning-circle", r.quota.clone()); }
        if r.updated > 0 { let d = crate::web::tm(r.updated); add("clock", format!("{} {}, {}, {}:{:02} {}", crate::web::MONTHS[d.tm_mon as usize % 12], d.tm_mday, d.tm_year + 1900, (d.tm_hour + 11) % 12 + 1, d.tm_min, if d.tm_hour < 12 { "AM" } else { "PM" })); } add("folder", if r.cwd.is_empty() { "No project".into() } else { r.cwd.clone() }); if let Some(w) = r.open_in { add("squares-four", w); } if !r.branch.is_empty() { add("git-branch", r.branch.clone()); } if r.forked { add("git-fork", format!("Forked from {}", r.parent.map_or("a deleted thread".into(), |p| p.1))); }
        t.agents = r.agents.iter().map(|(h, m, e)| { let a = &*self; let name = if m.is_empty() || m == "default" { a.agents.name(h).to_owned() } else { let p = crate::models::Pick { harness: h.into(), model: m.into(), effort: String::new(), access: String::new(), fast: false, ultra: false }; let n = a.agents.model_name(&p, true); n.rsplit('/').next().unwrap_or(&n).trim().to_owned() }; (a.agents.bin(h).to_owned(), a.agents.ink(h, a.theme.fg), name, if e.is_empty() || e == "default" { String::new() } else { crate::models::effort_name(e) }) }).collect(); Some(t)
    }
}
/// Every chat, for the search: its id, title, where, when, and what is looked in.
pub fn found(a: &App) -> Vec<(String, String, String, String, String)> {
    let mut l: Vec<(i64, (String, String, String, String, String))> = every(a).filter(|e| e.2["side"].is_null() && e.2["subagent"].is_null()).filter_map(|(id, label, c, cwd, w)| { let draft = st(c, "draft").trim(); if !said(c) && draft.is_empty() { return None; } let up = [&c["updatedAt"], &c["createdAt"]].into_iter().find_map(|v| v.as_i64()).unwrap_or(0); let t = c["title"].as_str().filter(|t| !t.is_empty()).map(str::to_owned).unwrap_or_else(|| if said(c) || draft.is_empty() { label.into() } else { draft.lines().next().unwrap_or("").chars().take(80).collect() }); let (f, b) = (folder(&cwd), st(c, "branch").to_owned()); let b = if b.is_empty() { a.shelf.branches.get(&cwd).and_then(|b| b.0.clone()).unwrap_or_default() } else { b }; let s = format!("{t} {f} {b} {} {draft}", w.map_or("", |w| w.label())); Some((up, (c["storeId"].as_str().unwrap_or(id).into(), t, if b.is_empty() { f } else { format!("{f} · {b}") }, ago(up, now()), s))) }).collect();
    l.sort_by_key(|x| std::cmp::Reverse(x.0)); l.into_iter().map(|x| x.1).collect()
}
/// Where each chat works.
pub fn folders(a: &App) -> Vec<String> { let mut l: Vec<String> = every(a).map(|e| e.3).filter(|d| !d.is_empty()).collect(); l.sort(); l.dedup(); l }
/// The folders that were worked in: this workspace's first.
pub fn projects(a: &App) -> Vec<String> {
    let ws = |w: &Ws| w.raw.get("cwd").and_then(Value::as_str).unwrap_or("").to_owned(); let mut out: Vec<String> = vec![];
    for d in a.model.now().map(ws).into_iter().chain(a.model.ws.iter().map(ws)).chain(every(a).map(|e| e.2["worktree"]["project"].as_str().map_or(e.3.clone(), Into::into))) { if d.is_empty() || scratch(&d) || within(&d, "worktrees").is_some() { continue; } let d = trim(&d); if !out.contains(&d) { out.push(d); } } out
}
fn rows_of(a: &App, l: Vec<Row>) -> Vec<String> { let q = a.shelf.find.text.trim().to_lowercase(); l.into_iter().filter(|r| fits(r, &q, &a.shelf.only)).map(|r| r.id).collect() }
fn fits(r: &Row, q: &str, only: &Option<String>) -> bool { (q.is_empty() || format!("{} {} {} {}", r.title, r.folder, r.branch, r.open_in.as_deref().unwrap_or("")).to_lowercase().contains(q)) && only.as_ref().is_none_or(|o| r.project == *o) }
const SHELVES: [(&str, &str, &str); 6] = [("drafts", "Drafts", "note-pencil"), ("pinned", "Pinned", "push-pin"), ("working", "Working", "circle-notch"), ("active", "Threads", "chats-circle"), ("snoozed", "Snoozed", "clock"), ("settled", "Settled", "check-circle")];

struct Look { t: crate::theme::Theme, k: f32, x: i32, w: i32, now: i64, active: String, warn: Rgb, good: Rgb }
pub fn paint(a: &mut App, cv: &mut Canvas, hits: &mut Vec<(Rect, Hit)>) {
    let r = a.shelf_rect(); let (t, k) = (a.theme.clone(), a.scale); let z = |v: f32| (v * k).round() as i32; let one = z(1.0).max(1); let low = a.shelf_left(); let swap = a.shelf_swap(); hits.push((r, Hit::Shelf(On::Body)));
    if low { cv.round(r, 16.0 * k, t.sidebar, 1.0, 4.0); cv.frame(r, 16.0 * k, k, t.line_side); } else { cv.fill(r, t.sidebar); cv.fill(Rect::new(if swap { r.x + r.w - one } else { r.x }, r.y, one, r.h), t.line_side); }
    let i = if low { r.inset(one) } else if swap { r } else { Rect { x: r.x + one, ..r } }; let hov = a.hover.clone(); let is = |o: &On| hov == Hit::Shelf(o.clone());
    let button = |cv: &mut Canvas, hits: &mut Vec<(Rect, Hit)>, b: Rect, ic: &str, on: On, c: Option<Rgb>| { let hot = is(&on); if hot { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } cv.icon(b.x as f32 + b.w as f32 / 2.0, b.y as f32 + b.h as f32 / 2.0, icon(ic), 16.0 * k, c.unwrap_or(if hot { t.fg } else { t.muted }), false); hits.push((b, Hit::Shelf(on))); };
    // Search, and which project.
    let y = i.y + z(10.0); let end = i.x + i.w - z(10.0); button(cv, hits, Rect::new(end - z(30.0), y + z(1.0), z(30.0), z(30.0)), "note-pencil", On::New, None); button(cv, hits, Rect::new(end - z(66.0), y + z(1.0), z(30.0), z(30.0)), "funnel-simple", On::Filter, a.shelf.only.is_some().then_some(t.accent));
    let s = Rect::new(i.x + z(8.0), y, end - z(72.0) - i.x - z(8.0), z(32.0)); let typing = a.shelf.typing == 1; if typing || is(&On::Find) { cv.round(s, 13.0 * k, mix(t.sidebar, t.fg, if typing { 0.08 } else { 0.05 }), 1.0, 4.0); } cv.icon(s.x as f32 + 18.0 * k, s.y as f32 + 16.0 * k, SEARCH, 14.0 * k, t.muted, false);
    let (fx, fw) = (s.x + z(33.0), s.w - z(43.0)); if a.shelf.find.text.is_empty() { cv.fit(fx, s.y + z(20.4), fw, "Search", REGULAR, 13.0 * k, 0x9ca3af); } if typing { field(cv, &a.shelf.find, fx, s.y + z(20.4), fw, 13.0 * k, &t, k); } else if !a.shelf.find.text.is_empty() { cv.fit(fx, s.y + z(20.4), fw, &a.shelf.find.text, REGULAR, 13.0 * k, t.fg); } hits.push((s, Hit::Shelf(On::Find)));
    // Its foot. In the sidebar those buttons are beside the settings.
    let foot = if low { Rect::new(0, a.size.1 - z(48.0), z(a.side_w) - z(7.0), z(48.0)) } else { Rect::new(i.x, r.y + r.h - z(49.0), i.w, z(49.0)) }; if !low { cv.fill(Rect { h: one, ..foot }, t.line_side); }
    for (n, (ic, on)) in [("chart-bar", On::Usage), ("circle-dot", On::Issues), ("git-pull-request", On::Pulls), ("arrow-circle-up", On::Updates)].into_iter().take(if a.updates.any() { 4 } else { 3 }).enumerate() { if n == 3 { let b = if low { Rect::new(foot.x + foot.w - z(154.0), foot.y + foot.h - z(40.0), z(34.0), z(34.0)) } else { Rect::new(foot.x + z(6.0), foot.y + foot.h - z(40.0), z(34.0), z(34.0)) }; let c = crate::flow::warning(&t); if a.updates.busy() { let q = b.inset(z(9.0)); spinner(cv, q, c, turn()); a.spins.push((q, t.sidebar, c)); hits.push((b, Hit::Shelf(on))); } else { button(cv, hits, b, ic, on, Some(c)); } continue; } button(cv, hits, Rect::new(foot.x + foot.w - z(6.0) - z(34.0) - n as i32 * z(38.0), foot.y + foot.h - z(40.0), z(34.0), z(34.0)), ic, on, None); }
    // The list.
    let top = i.y + z(48.0); let room = Rect::new(i.x, top, i.w, if low { i.y + i.h } else { foot.y } - top); a.shelf.room = room; let q = a.shelf.find.text.trim().to_lowercase(); let only = a.shelf.only.clone(); let scrolls = a.motion.quiet.is_some(); let kept = a.shelf.kept.take().filter(|k| scrolls && k.0.elapsed() < Duration::from_millis(500)); a.shelf.reused = kept.is_some(); let (born, all) = kept.unwrap_or_else(|| (Instant::now(), rows(a).into_iter().filter(|r| fits(r, &q, &only)).collect())); a.shelf.busy = all.iter().any(|r| r.work.is_some() || r.kids.iter().any(|k| k.work.is_some()));
    for d in all.iter().map(|r| r.cwd.clone()).collect::<HashSet<_>>() { a.branch_of(&d, 15); }
    let was = cv.clip; cv.clip = room.cut(&was); let l = Look { k, x: i.x + z(8.0), w: i.w - z(16.0) - if a.shelf.tall > 0 { z(6.0) } else { 0 }, now: now(), active: a.current().unwrap_or_default(), warn: crate::flow::warning(&t), good: crate::flow::success(&t), t: t.clone() }; a.shelf.top = a.shelf.top.clamp(0, a.shelf.tall); let y0 = top + z(4.0) - a.shelf.top; let mut y = y0;
    if all.is_empty() { let m = if !q.is_empty() { "No threads match".into() } else if let Some(p) = &only { format!("No threads in {}", folder(p)) } else { "No threads yet. Open a Chat tab in a workspace and send a message.".into() }; note(cv, &l, y, &m); }
    else if a.by_project() {
        let mut groups: Vec<(String, Vec<&Row>)> = vec![]; for r in all.iter().filter(|r| r.off == 0) { match groups.iter_mut().find(|g| g.0 == r.project) { Some(g) => g.1.push(r), None => groups.push((r.project.clone(), vec![r])) } }
        for (n, (p, list)) in groups.iter().enumerate() { if n > 0 { y += z(8.0); } let busy = list.iter().filter(|r| r.work.is_some()).count(); let id = format!("project:{p}"); let folded = a.shelf.folds.get(&id).copied().unwrap_or(false); section(a, cv, hits, &l, y, &id, &list[0].folder, list.len(), folded, Some((p, busy))); y += z(32.0); if !folded { for (j, r) in list.iter().enumerate() { if j > 0 { y += z(4.0); } y += card(a, cv, hits, &l, y, r, "project"); } } }
        let mut off: Vec<&Row> = all.iter().filter(|r| r.off > 0).collect(); off.sort_by_key(|r| r.off);
        if !off.is_empty() { y += z(8.0); let folded = a.shelf.folds.get("snoozed").copied().unwrap_or(true); section(a, cv, hits, &l, y, "snoozed", "Snoozed", off.len(), folded, None); y += z(32.0); if !folded { for (j, r) in off.iter().enumerate() { if j > 0 { y += z(4.0); } y += card(a, cv, hits, &l, y, r, "snoozed"); } } }
    } else {
        let hid = a.shelves_hidden(); let mut any = false;
        for (id, label, _) in SHELVES {
            let mut list: Vec<&Row> = all.iter().filter(|r| id == if r.draft { "drafts" } else if r.off > 0 { "snoozed" } else if r.pinned { "pinned" } else if r.work.is_some() { "working" } else if r.settled > 0 { "settled" } else { "active" }).collect(); if list.is_empty() || hid.iter().any(|h| h == id) { continue; } if id == "settled" { list.sort_by_key(|r| std::cmp::Reverse(r.settled)); } if id == "snoozed" { list.sort_by_key(|r| r.off); }
            if any { y += z(8.0); } any = true; let folded = a.shelf.folds.get(id).copied().unwrap_or(id == "settled" || id == "snoozed"); section(a, cv, hits, &l, y, id, label, list.len(), folded, None); y += z(32.0); if folded { continue; } let most = if id == "settled" { a.shelf.shown.get(id).copied().unwrap_or(10) } else { list.len() };
            for (j, r) in list.iter().take(most).enumerate() { if j > 0 { y += z(4.0); } y += card(a, cv, hits, &l, y, r, id); }
            if list.len() > most { y += z(4.0); let b = Rect::new(l.x, y, l.w, z(30.0)); let on = On::More(id.into()); if is(&on) { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } let n = cv.text(b.x + z(10.0), y + z(19.2), "Show more", REGULAR, 12.0 * k, if is(&on) { t.fg } else { t.muted }); cv.text(b.x + z(16.0) + n, y + z(19.2), &(list.len() - most).to_string(), REGULAR, 12.0 * k, t.dim); hits.push((b.cut(&cv.clip), Hit::Shelf(on))); y += z(30.0); }
        }
        if !any { note(cv, &l, y, "All sections are hidden. Right-click here to choose which ones show."); }
    }
    let tall = (y - y0 + z(16.0) - room.h).max(0); if (tall > 0) != (a.shelf.tall > 0) || a.shelf.top > tall { a.again = true; } a.shelf.tall = tall;
    a.shelf.kept = scrolls.then_some((born, all));
    // What goes on beyond fades out.
    cv.fades(room, a.shelf.top, tall, z(48.0).min(room.h / 2), t.sidebar);
    cv.reel(room.cut(&was), a.shelf.top, z(49.0), z(49.0)); cv.bar(Rect { w: room.w - z(4.0), ..room }, a.shelf.top, tall, k, t.fg); cv.clip = was;
    // Its edge.
    let e = if low { Rect::new(r.x, r.y - z(7.0), r.w, z(8.0)) } else { Rect::new(if swap { r.x + r.w - z(4.0) } else { r.x }, r.y, z(4.0), r.h) }; if !low && (is(&On::Edge) || matches!(a.drag, Some(crate::app::Drag::Shelf(_)))) { cv.fill(e, t.accent); } hits.push((e, Hit::Shelf(On::Edge)));
}
fn note(cv: &mut Canvas, l: &Look, y: i32, m: &str) { let z = |v: f32| (v * l.k).round() as i32; for (i, w) in crate::view::wrap(cv, m, l.w - z(20.0), 12.0 * l.k).into_iter().enumerate() { cv.text(l.x + z(10.0), y + z(28.0 + 19.2 * i as f32), &w.into_iter().map(|p| p.0).collect::<String>(), REGULAR, 12.0 * l.k, l.t.dim); } }
/// The picture of a project, or a folder.
pub fn project_mark(a: &mut App, cv: &mut Canvas, cwd: &str, none: bool, cx: f32, cy: f32, size: f32, pic: f32, dim: f32, ground: Rgb) {
    let k = a.scale; if let (false, Some(v)) = (none, a.project_icon(cwd)) { let n = (pic * k).round() as i32; let r = Rect::new((cx - n as f32 / 2.0).round() as i32, (cy - n as f32 / 2.0).round() as i32, n, n); let mut pics = std::mem::take(&mut a.pics); let ok = pics.get(&v, n, n).map(|p| cv.picture(r, p, 3.0 * k, 4.0, dim)).is_some(); a.pics = pics; if ok { return; } }
    let c = if none { a.theme.muted } else { crate::flow::folder(crate::theme::dark(a.theme.bg)) }; let c = if dim < 1.0 { let g = ((c >> 16 & 255) * 3 + (c >> 8 & 255) * 6 + (c & 255)) / 10; mix(ground, g << 16 | g << 8 | g, dim) } else { c }; cv.icon(cx, cy, icon(if none { "selection" } else { "folder" }), size * k, c, false);
}
fn section(a: &mut App, cv: &mut Canvas, hits: &mut Vec<(Rect, Hit)>, l: &Look, y: i32, id: &str, label: &str, n: usize, folded: bool, project: Option<(&str, usize)>) {
    let k = l.k; let z = |v: f32| (v * k).round() as i32; let r = Rect::new(l.x, y, l.w, z(32.0)); if r.y > cv.clip.y + cv.clip.h || r.y + r.h < cv.clip.y { return; } let on = On::Sec(id.into()); let hot = a.hover == Hit::Shelf(on.clone()); let c = if hot || project.is_some() { l.t.fg } else { l.t.muted }; let base = y + z(20.4); let mut x = r.x + z(8.0);
    if let Some((p, _)) = project { project_mark(a, cv, p, p.is_empty(), x as f32 + 6.25 * k, y as f32 + 16.0 * k, 12.5, 14.0, 1.0, l.t.sidebar); x += z(20.5); }
    let s = n.to_string(); let sw = cv.width(&s, REGULAR, 12.0 * k); let end = r.x + r.w - z(27.0) - sw; cv.text(end, base, &s, REGULAR, 12.0 * k, l.t.dim); let busy = project.filter(|p| p.1 > 0).map(|p| format!("{} working", p.1)); let bw = busy.as_ref().map_or(0, |b| cv.width(b, REGULAR, 11.0 * k) + z(8.0)); let lw = cv.width(label, MEDIUM, 12.5 * k).min(end - z(8.0) - bw - x); cv.fit(x, base, lw + 1, label, MEDIUM, 12.5 * k, c); if let Some(b) = busy { cv.text(x + lw + z(8.0), base, &b, REGULAR, 11.0 * k, l.t.dim); }
    cv.icon((r.x + r.w) as f32 - 13.5 * k, y as f32 + 16.0 * k, icon(if folded { "caret-right" } else { "caret-down" }), 11.0 * k, l.t.dim, false); hits.push((r.cut(&cv.clip), Hit::Shelf(on)));
}
/// One chat; how tall it is.
fn card(a: &mut App, cv: &mut Canvas, hits: &mut Vec<(Rect, Hit)>, l: &Look, y: i32, r: &Row, shelf: &str) -> i32 {
    let (t, k) = (&l.t, l.k); let z = |v: f32| (v * k).round() as i32; let slim = shelf == "settled" || shelf == "snoozed"; let named = shelf == "project"; let kids = !r.draft && !r.kids.is_empty(); let open = kids && r.kids_open; let ground = t.sidebar;
    let meta = if r.draft || slim { 0 } else { 4 + if r.parent.is_some() { 20 } else if kids { 18 } else if named && r.branch.is_empty() && r.agents.is_empty() { 0 } else { 14 } }; let h = if slim { z(36.0) } else { z(if named { 42.0 } else { 64.9 } + meta as f32) }; let more = if open { z(11.0) + r.kids.len() as i32 * z(34.0) - z(2.0) } else { 0 }; let b = Rect::new(l.x, y, l.w, h);
    if y > cv.clip.y + cv.clip.h || y + h + more < cv.clip.y { return h + more; }
    let me = |h: &Hit| matches!(h, Hit::Shelf(On::Card(i) | On::Settle(i) | On::Unpin(i) | On::Kids(i) | On::Parent(i)) if *i == r.id); let hot = me(&a.hover); let active = r.id == l.active; let unsent = r.draft || r.unsent && !active; let bg = if active { mix(ground, t.fg, 0.07) } else if unsent { mix(ground, l.warn, if hot { 0.10 } else { 0.06 }) } else if hot { t.hover } else if open { mix(ground, t.fg, 0.04) } else { ground };
    if open { cv.round(Rect { h: h + more, ..b }, 16.0 * k, mix(ground, t.fg, 0.04), 1.0, 4.0); } if active || unsent || hot { cv.round(b, if slim { 13.0 } else { 16.0 } * k, bg, 1.0, 4.0); } let all = cv.clip; hits.push((b.cut(&all), Hit::Shelf(On::Card(r.id.clone()))));
    let small = |cv: &mut Canvas, hits: &mut Vec<(Rect, Hit)>, a: &App, x: i32, cy: i32, w: f32, ic: &str, size: f32, on: On, lit: bool| { let q = Rect::new(x, cy - z(w / 2.0), z(w), z(w)); let hot = a.hover == Hit::Shelf(on.clone()); cv.icon(q.x as f32 + w * k / 2.0, cy as f32, icon(ic), size * k, if hot || lit { t.fg } else { t.muted }, false); hits.push((q.cut(&all), Hit::Shelf(on))); };
    let (x0, x1) = (b.x + z(11.0), b.x + b.w - z(11.0)); let mid = if slim { y + h / 2 } else { y + z(21.0) }; let mut end = x1; let title_c = if named && !active { mix(t.sidebar, t.fg, 0.78) } else { t.fg };
    let title = |a: &App, cv: &mut Canvas, x: i32, base: i32, w: i32, size: f32, c: Rgb| { if let Some((_, f)) = a.shelf.name.as_ref().filter(|n| n.0 == r.id) { let q = Rect::new(x - z(7.0), base - z(16.6), w + z(14.0), z(24.0)); crate::sheet::entry(cv, q, &t, k, 10.0, true, false); field(cv, f, x, base, w, size * k, t, k); return w; } let n = cv.width(&r.title, MEDIUM, size * k).min(w.max(0)); cv.fit(x, base, w, &r.title, MEDIUM, size * k, if a.shelf.titling.contains(&r.id) || a.chats.get(&r.id).is_some_and(|c| c.titling) { t.dim } else { c }); n };
    // At the right: how it goes and when, or the way to put it away.
    let status = |cv: &mut Canvas, end: &mut i32, ic: &str, l: &str, c: Rgb, gap: f32| { let n = cv.width(l, REGULAR, 11.5 * k); *end -= n; cv.text(*end, mid + z(4.0), l, REGULAR, 11.5 * k, c); *end -= z(16.0); cv.icon(*end as f32 + 6.0 * k, mid as f32, icon(ic), 12.0 * k, c, false); *end -= z(gap); };
    if let Some(w) = &r.work { let s = if w.wait { "Waiting".into() } else { format!("Working {}", secs(((l.now - w.since) / 1000).max(0))) }; let n = cv.width(&s, REGULAR, 11.5 * k); end -= n; cv.text(end, mid + z(4.0), &s, REGULAR, 11.5 * k, t.accent); end -= z(16.0); let q = Rect::new(end, mid - z(6.0), z(12.0), z(12.0)); spinner(cv, q, t.accent, turn()); if q.cut(&all) == q { a.spins.push((q, bg, t.accent)); } end -= z(8.0); }
    else if hot && !named && !r.draft { let on = On::Settle(r.id.clone()); let (ic, s) = if slim { ("arrow-u-up-left", "") } else { ("check", "Settle") }; let lit = a.hover == Hit::Shelf(on.clone()); let c = if lit { t.fg } else { t.muted }; let w = if slim { z(26.0) } else { z(33.0) + cv.width(s, MEDIUM, 12.0 * k) }; let q = Rect::new(end - w, mid - z(12.0), w, z(24.0)); if slim { cv.icon(q.x as f32 + 13.0 * k, mid as f32, icon(ic), 14.0 * k, c, false); } else { cv.icon(q.x as f32 + 14.0 * k, mid as f32, icon(ic), 12.0 * k, c, false); cv.text(q.x + z(25.0), mid + z(4.2), s, MEDIUM, 12.0 * k, c); } cv.pops.push(q.cut(&all)); hits.push((q.cut(&all), Hit::Shelf(on))); end -= w; }
    else if !r.draft { let s = if r.off > 0 { crate::snooze::when(r.off, l.now) } else { ago(r.updated, l.now) }; let n = cv.width(&s, REGULAR, 11.5 * k); cv.text(end - n, mid + z(4.0), &s, REGULAR, 11.5 * k, t.dim); if r.off == 0 && (r.failed || r.done || r.unread) { end -= n + z(8.0); if r.failed { status(cv, &mut end, "warning-circle", "Failed", t.error, 0.0); } else if r.unread { status(cv, &mut end, "bell", "Unread", t.accent, 0.0); } else { status(cv, &mut end, "check-circle", "Done", l.good, 0.0); } } else { end -= n.max(z(32.0)); } }
    if !r.quota.is_empty() { end -= z(8.0); status(cv, &mut end, "warning-circle", "Quota", l.warn, 0.0); } end -= z(8.0);
    if slim { let lit = if hot || active { 1.0 } else { 0.4 }; project_mark(a, cv, &r.project, r.project.is_empty(), x0 as f32 + 8.0 * k, mid as f32, 15.0, 17.0, lit, bg); let mut x = x0 + z(26.0); if unsent { cv.icon(x as f32 + 6.5 * k, mid as f32, icon("note-pencil"), 13.0 * k, l.warn, false); x += z(23.0); } if r.pinned { end -= z(20.0); small(cv, hits, a, end, mid, 20.0, "push-pin", 12.0, On::Unpin(r.id.clone()), false); end -= z(8.0); } title(a, cv, x, mid + z(4.6), end - x, 13.0, t.fg); return h; }
    let mut x = x0; if unsent { cv.icon(x as f32 + 6.5 * k, mid as f32, icon("note-pencil"), 13.0 * k, l.warn, false); x += z(if named { 21.0 } else { 19.0 }); }
    if named { if r.pinned { end -= z(20.0); small(cv, hits, a, end, mid, 20.0, "push-pin", 12.0, On::Unpin(r.id.clone()), false); end -= z(8.0); } title(a, cv, x, mid + z(5.0), end - x, 14.0, title_c); }
    else { project_mark(a, cv, &r.project, r.project.is_empty(), x as f32 + 6.5 * k, mid as f32, 13.0, 16.0, 1.0, bg); x += z(18.0); let pin = if r.pinned { z(28.0) } else { 0 }; let n = cv.width(&r.folder, REGULAR, 12.0 * k).min(end - x - pin); cv.fit(x, mid + z(4.2), end - x - pin, &r.folder, REGULAR, 12.0 * k, t.muted); if r.pinned { small(cv, hits, a, x + n + z(8.0), mid, 20.0, "push-pin", 12.0, On::Unpin(r.id.clone()), false); } title(a, cv, x0, y + z(50.9), x1 - x0, 14.0, title_c); }
    if meta > 0 {
        let cy = y + h - z(9.0) - z((meta - 4) as f32 / 2.0); let mut end = x1; if kids { end -= z(18.0); small(cv, hits, a, end, cy, 18.0, "chat-circle-dots", 14.0, On::Kids(r.id.clone()), open); end -= z(6.0); } for (g, _, _) in r.agents.iter().rev() { end -= z(14.0); agent_mark(a, cv, g, end, cy - z(7.0), z(14.0), 1.0); end -= z(4.0); } if r.parent.is_some() { end -= z(20.0); small(cv, hits, a, end, cy, 20.0, "git-fork", 12.0, On::Parent(r.id.clone()), false); end -= z(4.0); }
        if !r.branch.is_empty() { cv.icon(x0 as f32 + 6.5 * k, cy as f32, icon("git-branch"), 13.0 * k, t.muted, false); let most = end - z(4.0) - x0 - z(18.0); let cut = crate::view::cut_to(&r.branch, (most as f32 / (6.9 * k)).max(1.0) as usize); mono(cv, x0 + z(18.0), cy + z(4.0), most, &cut, 11.5 * k, t.muted); }
    }
    if open {
        let ly = y + h; cv.fill(Rect::new(b.x + z(10.0), ly, b.w - z(20.0), z(1.0).max(1)), t.line_side); let mut y = ly + z(5.0);
        for w in &r.kids { let q = Rect::new(b.x + z(10.0), y, b.w - z(20.0), z(32.0)); let on = On::Kid(w.id.clone()); let hot = a.hover == Hit::Shelf(on.clone()); let g = if hot { t.hover } else { mix(ground, t.fg, 0.04) }; if hot { cv.round(q, 10.0 * k, g, 1.0, 4.0); } let c = if hot || w.work.is_some() { t.fg } else { t.muted }; let cy = y + z(16.0); let ir = Rect::new(q.x + z(8.0), cy - z(6.5), z(13.0), z(13.0));
            match &w.work { Some(x) if !x.wait => { spinner(cv, ir, t.accent, turn()); if ir.cut(&all) == ir { a.spins.push((ir, g, t.accent)); } } Some(_) => cv.icon(ir.x as f32 + 6.5 * k, cy as f32, icon("question"), 13.0 * k, t.accent, false), None => cv.icon(ir.x as f32 + 6.5 * k, cy as f32, icon("chat-circle-dots"), 13.0 * k, t.dim, false) }
            let mut end = q.x + q.w - z(8.0); if w.work.is_none() { let s = ago(w.at, l.now); end -= cv.width(&s, REGULAR, 11.0 * k); cv.text(end, cy + z(3.8), &s, REGULAR, 11.0 * k, t.dim); end -= z(8.0); } end -= z(14.0); agent_mark(a, cv, &w.harness, end, cy - z(7.0), z(14.0), 1.0); cv.fit(q.x + z(29.0), cy + z(4.4), end - z(8.0) - q.x - z(29.0), &w.title, REGULAR, 12.5 * k, c); hits.push((q.cut(&all), Hit::Shelf(on))); y += z(34.0); }
    }
    h + more
}
pub fn agent_mark(a: &mut App, cv: &mut Canvas, h: &str, x: i32, y: i32, n: i32, _dim: f32) { let c = a.agents.ink(h, a.theme.fg); let bin = a.agents.bin(h).to_owned(); match a.logos.get(&bin, n) { Some(l) => cv.logo(x, y, n, l, c), None => cv.icon(x as f32 + n as f32 / 2.0, y as f32 + n as f32 / 2.0, icon("robot"), n as f32, c, false) } }
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn when_and_where() {
        let n = 1_767_225_600_000; assert_eq!([ago(n - 30_000, n), ago(n - 3_600_000 * 5, n), ago(n - 86_400_000 * 6, n), ago(0, n)], ["now", "5h", "6d", ""]); assert_eq!([folder("/home/me/site/"), folder(""), folder("C:\\Users\\me\\.terminalvibe\\scratch\\ab"), folder("C:\\src\\app")], ["site", "No project", "No project", "app"]); assert_eq!([trim("C:\\"), trim("/a/b/"), trim("/")], ["C:\\", "/a/b", "/"]);
        assert_eq!(settled(&json!({}), n - 3 * 86_400_000, n), n - 86_400_000); assert_eq!(settled(&json!({ "keptAt": n - 1000 }), n - 3 * 86_400_000, n), 0); assert_eq!(settled(&json!({ "settledAt": n - 5 }), n - 9, n), n - 5); assert_eq!(settled(&json!({ "settledAt": n - 5 }), n - 3, n), 0);
    }
    #[test] fn limits_said() { let q = |m: &str| quota(&json!({ "errors": [{ "at": 5, "message": m }] })); assert_eq!(q("Codex: You've hit your usage limit. Try later").unwrap().1, "You've hit your usage limit. Try later"); assert!(q("You've hit your limit · resets 3pm").is_some() && q("API Error: Rate limit exceeded").is_some() && q("Something else").is_none()); assert!(quota(&json!({ "quotaRecoveredAt": 6, "errors": [{ "at": 5, "message": "quota reached" }] })).is_none()); }
}
