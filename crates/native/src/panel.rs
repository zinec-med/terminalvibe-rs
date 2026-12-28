//! What stands beside and under a chat: files, changes, web pages and side chats at its right, terminals below it.
use crate::app::{Act, App, Drag, Hit, Pane};
use crate::ask::Dialog;
use crate::chat::api;
use crate::diffs::Diffs;
use crate::explorer::Files;
use crate::flow;
use crate::font::{MEDIUM, REGULAR};
use crate::icons::icon;
use crate::menu::{Item, Menu};
use crate::model::Tab;
use crate::paint::{Canvas, Rect};
use crate::theme::{mix, Rgb, Theme};
use crate::web;
use serde_json::{json, Value};
use std::collections::HashSet;
use tv_core::terms;
use winit::event::{KeyEvent, MouseButton};
use winit::keyboard::{Key, ModifiersState, NamedKey};

pub enum Kind { Files(Box<Files>), Diff(Box<Diffs>), Web(String), Side(String) }
pub struct Page { pub key: String, pub kind: Kind }
/// `at`, `term_at`: which of them shows. `high`: how much of the chat's height the terminals take, of a hundred.
pub struct Beside { pub pages: Vec<Page>, pub at: usize, pub open: bool, /** All of the chat's place. */ pub wide: bool, pub terms: Vec<String>, pub term_at: usize, pub low: bool, pub high: f32, made: usize, slid: i32, slid_low: i32, see: bool, away: HashSet<String> }
impl Default for Beside { fn default() -> Beside { Beside { pages: vec![], at: 0, open: false, wide: false, terms: vec![], term_at: 0, low: false, high: 35.0, made: 0, slid: 0, slid_low: 0, see: false, away: HashSet::new() } } }
/// The parts of a chat's place: what is said, what is at its right, what is under it. Without width: not there.
#[derive(Clone, Copy, Default, Debug)] pub struct Cut { pub chat: Rect, pub side: Rect, pub low: Rect }
#[derive(Clone, Copy, PartialEq, Debug)] pub enum Part { Low, Open, Back, SideSash, LowSash, Strip, Tab(usize), TabX(usize), Sound(usize), Term(usize), TermX(usize), TermStrip, More, Hide, /** Something new in the panel, and all of the place for it. */ Plus, Wide, Start(u8), Ground, El(u32) }
pub const STRIP: f32 = 36.0; pub const LOW: f32 = 28.0; const MOST: usize = 12;
const WIDE: &str = "tv-chat-panel-width";

fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
pub fn base(p: &str) -> &str { p.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(p) }
/// A file's address for a page.
pub fn address(p: &str) -> String {
    let p = p.replace('\\', "/"); let mut out = String::from(if p.starts_with('/') { "file://" } else { "file:///" });
    for b in p.bytes() { if b.is_ascii_alphanumeric() || b"/-_.~:!'()*".contains(&b) { out.push(b as char); } else { out += &format!("%{b:02X}"); } } out
}
/// What a page of the panel that isn't a tab does. Its parts are numbered as it paints them.
pub trait View {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas, u: &Ui, r: Rect);
    fn click(&mut self, a: &mut App, host: &str, i: u32, n: u8);
    fn right(&mut self, a: &mut App, host: &str, i: u32);
    /// Whether the key meant something to it.
    fn key(&mut self, a: &mut App, host: &str, e: &KeyEvent, m: ModifiersState) -> bool;
    fn text(&mut self, _a: &mut App, _t: &str) {}
    fn wheel(&mut self, a: &mut App, x: i32, y: i32);
    fn drag(&mut self, _a: &mut App) {}
    /// What a menu or a question said, with the text of its field.
    fn did(&mut self, a: &mut App, host: &str, what: &str, v: &str, said: Option<&str>);
    /// Something it asked for.
    fn told(&mut self, _a: &mut App, _host: &str, _what: &str, _v: &Value) {}
    fn tip(&self, _i: u32) -> Option<String> { None }
    fn words(&self) -> bool { false }
}
/// What painting here needs to know.
pub struct Ui { pub t: Theme, pub k: f32, pub host: String, pub keys: bool }
impl Ui {
    pub fn z(&self, v: f32) -> i32 { (v * self.k).round() as i32 }
    pub fn one(&self) -> i32 { self.z(1.0).max(1) }
    pub fn hot(&self, a: &App, p: Part) -> bool { matches!(&a.hover, Hit::Beside(h, q) if *q == p && *h == self.host) }
    pub fn hit(&self, a: &mut App, cv: &Canvas, r: Rect, p: Part) { let r = r.cut(&cv.clip); if r.w > 0 && r.h > 0 { a.hits.push((r, Hit::Beside(self.host.clone(), p))); } }
    /// A square button with an icon.
    pub fn button(&self, a: &mut App, cv: &mut Canvas, r: Rect, ic: &str, p: Part, on: bool) {
        let hot = self.hot(a, p); if hot || on { cv.round(r, 10.0 * self.k, self.t.hover, 1.0, 4.0); }
        cv.icon(r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0, icon(ic), 15.0 * self.k, if hot || on { self.t.fg } else { self.t.muted }, false); self.hit(a, cv, r, p);
    }
    pub fn text(&self, cv: &mut Canvas, x: i32, y: i32, h: f32, t: &str, weight: usize, size: f32, c: Rgb) -> i32 { cv.text(x, y + self.z(h / 2.0 + size * 0.35), t, weight, size * self.k, c) }
    pub fn fit(&self, cv: &mut Canvas, r: Rect, t: &str, weight: usize, size: f32, c: Rgb) { if r.w > 0 { cv.fit(r.x, r.y + (r.h as f32 / 2.0 + size * 0.35 * self.k).round() as i32, r.w, t, weight, size * self.k, c); } }
    /// Letters of one width.
    pub fn mono(&self, cv: &mut Canvas, x: i32, y: i32, h: f32, t: &str, size: f32, c: Rgb) -> i32 { let s = size * self.k; let clip = cv.clip; for (i, ch) in t.chars().enumerate() { cv.letter(x + (i as f32 * 0.6 * s).round() as i32, y + self.z(h / 2.0 + size * 0.355), ch, false, false, s, c, clip); } (t.chars().count() as f32 * 0.6 * s).ceil() as i32 }
    /// Nothing to show, and why. `acts`: buttons under it.
    pub fn empty(&self, a: &mut App, cv: &mut Canvas, r: Rect, ic: &str, t: &str, acts: &[(&str, Part)]) {
        let y = r.y + self.z(48.0); cv.icon(r.x as f32 + r.w as f32 / 2.0, y as f32 + 10.0 * self.k, icon(ic), 20.0 * self.k, self.t.dim, false);
        let mut at = y + self.z(32.0); for l in crate::view::wrap(cv, t, r.w - self.z(48.0), 13.0 * self.k) { let l: String = l.into_iter().map(|w| w.0).collect(); let l = l.trim_end(); let w = cv.width(l, REGULAR, 13.0 * self.k); self.text(cv, r.x + (r.w - w) / 2, at, 20.0, l, REGULAR, 13.0, self.t.muted); at += self.z(20.0); }
        let wide: Vec<i32> = acts.iter().map(|x| cv.width(x.0, MEDIUM, 13.0 * self.k) + self.z(26.0)).collect(); let mut x = r.x + (r.w - wide.iter().sum::<i32>() - self.z(8.0) * (acts.len() as i32 - 1).max(0)) / 2; at += self.z(12.0);
        for ((l, p), w) in acts.iter().zip(wide) { let b = Rect::new(x, at, w, self.z(32.0)); if self.hot(a, *p) { cv.round(b, 10.0 * self.k, self.t.hover, 1.0, 4.0); } cv.frame(b, 10.0 * self.k, self.k, self.t.border); self.text(cv, b.x + self.z(13.0), b.y, 32.0, l, MEDIUM, 13.0, self.t.fg); self.hit(a, cv, b, *p); x += w + self.z(8.0); }
    }
    /// The handle beside something longer than its place.
    pub fn bar(&self, cv: &mut Canvas, r: Rect, top: i32, tall: i32) { cv.bar(r, top, tall - r.h, self.k, self.t.fg); }
    pub fn field(&self, cv: &mut Canvas, r: Rect, on: bool) { let k = self.k; let t = &self.t; cv.round(r, 10.0 * k, mix(t.bg, t.fg, 0.03), 1.0, 4.0); if on { cv.frame(r.inset(-self.z(3.0)), 13.0 * k, 3.0 * k, mix(t.bg, t.accent, 0.22)); } cv.frame(r, 10.0 * k, k, if on { t.accent } else { mix(t.bg, t.fg, 0.14) }); }
}
impl Page {
    /// What has the keyboard while it shows: a tab, or the panel itself.
    fn id(&self, host: &str) -> String { match &self.kind { Kind::Web(t) | Kind::Side(t) => t.clone(), _ => format!("panel:{host}") } }
}

/// The zoom level of a page in a small window of its own.
const FLOAT: f64 = -2.0;
impl App {
    // ── Who has what ──
    /// The tab of the workspace that has the keyboard, even when something beside it does.
    pub fn owner(&self) -> Option<String> { Some(self.model.now()?.active.clone()).filter(|a| !a.is_empty()) }
    /// What of a chat's panel or terminals has the keyboard.
    pub fn inside(&self) -> Option<(&str, &str)> {
        let (h, i) = self.inner.as_ref()?; if self.owner().as_deref() != Some(h) { return None; } let b = self.beside.get(h)?;
        let on = b.low && b.terms.get(b.term_at) == Some(i) || b.open && b.pages.get(b.at).map_or_else(|| format!("panel:{h}"), |p| p.id(h)) == *i; on.then_some((h, i))
    }
    /// The chat a tab of a panel, or a terminal under it, belongs to.
    pub fn host_of(&self, id: &str) -> Option<String> { if let Some(h) = id.strip_prefix("panel:") { return Some(h.into()); } self.beside.iter().find(|(_, b)| b.terms.iter().any(|t| t == id) || b.pages.iter().any(|p| matches!(&p.kind, Kind::Web(t) | Kind::Side(t) if t == id))).map(|x| x.0.clone()) }
    pub fn tab_mut(&mut self, id: &str) -> Option<&mut Tab> { if self.extras.contains_key(id) { return self.extras.get_mut(id); } self.model.ws.iter_mut().find_map(|w| w.holder(id)).and_then(|g| g.tabs.iter_mut().find(|t| t.id == id)) }
    fn files_shown(&self, host: &str) -> Option<String> { let b = self.beside.get(host)?; match &b.pages.get(b.at)?.kind { Kind::Files(f) => f.media(), _ => None } }
    /// The panel shown for a chat: its own, not that of a side chat in it.
    pub fn panel_host(&self, id: &str) -> String { self.host_of(id).unwrap_or_else(|| id.into()) }
    /// Give the keyboard to something beside or under a chat, and show it. False: it isn't there.
    pub fn focus_inside(&mut self, id: &str) -> bool {
        let Some(h) = self.host_of(id) else { return false }; let here = self.owner().as_deref() == Some(&h); let was = self.inside().map(|i| i.1.to_owned());
        let b = self.beside.get_mut(&h).unwrap(); let mut new = false;
        if let Some(i) = b.terms.iter().position(|t| t == id) { new = b.term_at != i || !b.low; b.term_at = i; b.low = true; }
        else if let Some(i) = b.pages.iter().position(|p| p.id(&h) == id) { if !id.starts_with("panel:") { new = b.at != i || !b.open; b.at = i; } b.open = true; }
        if new { b.see = true; }
        if !here { self.inner = None; self.focus(&h); } self.inner = Some((h.clone(), id.into()));
        if new { self.find = None; self.layout(); self.keep_panel(&h); } if new || !here || was.as_deref() != Some(id) { self.all = true; self.caret(); if let Some(c) = self.chats.get_mut(&h) { c.news = true; } self.seen_now(id); } true
    }
    fn seen_now(&mut self, id: &str) { if self.is_chat(id) { self.note(); } }

    // ── Where it is ──
    pub fn cut(&self, host: &str, a: Rect) -> Cut {
        let Some(b) = self.beside.get(host) else { return Cut { chat: a, ..Default::default() } };
        let w = if b.open && b.wide && !b.pages.is_empty() { a.w } else if b.open { ((a.w as f32 * self.panel_w / 100.0).round() as i32).clamp(0, a.w) } else { 0 }; let left = Rect { w: a.w - w, ..a };
        let h = if b.low && !b.terms.is_empty() { ((a.h as f32 * b.high / 100.0).round() as i32).clamp(0, a.h) } else { 0 };
        Cut { chat: Rect { h: a.h - h, ..left }, side: Rect { x: a.x + a.w - w, w, ..a }, low: if h > 0 { Rect { y: a.y + a.h - h, h, ..left } } else { Rect::default() } }
    }
    /// Under the panel's strip, right of its line.
    fn page_room(&self, s: Rect, strip: bool) -> Rect { let one = self.z(1.0).max(1); let top = if strip { self.z(STRIP) } else { 0 }; Rect::new(s.x + one, s.y + top, (s.w - one).max(0), (s.h - top).max(0)) }
    fn term_room(&self, l: Rect) -> Rect { let top = self.z(LOW) + self.z(1.0).max(1); Rect { y: l.y + top, h: (l.h - top).max(0), ..l } }
    /// A side chat is no tab of the bar: its thread is, with the side chat in the panel.
    pub fn settle_sides(&mut self) {
        let mut l = vec![]; if let Some(w) = self.model.now_mut() {
            // One that went to another bar, or whose thread did, follows it.
            let away: Vec<(String, String)> = { let gs = w.groups(); gs.iter().flat_map(|g| g.tabs.iter().filter(|t| !t.floats() && g.host(t).is_none()).filter_map(|t| { let s = &t.raw.get("chat")?["side"]; if s["panel"] == false { return None; } let p = s["parentId"].as_str()?; gs.iter().find(|h| h.id != g.id && h.tabs.iter().any(|x| x.id == p || x.raw.get("chat").is_some_and(|c| c["storeId"] == p))).map(|h| (t.id.clone(), h.id.clone())) })).collect() };
            for (t, to) in away { let Some(g) = w.holder(&t) else { continue }; let i = g.tabs.iter().position(|x| x.id == t).unwrap(); let mut x = g.tabs.remove(i); x.raw.remove("tabGroupId"); if g.active == t { g.active = g.tabs.get(i.saturating_sub(1)).map_or(String::new(), |t| t.id.clone()); } if let Some(g) = w.group_mut(&|g| g.id == to) { g.tabs.push(x); } w.layout = w.layout.take().and_then(crate::model::Node::tidy); }
            let ids: Vec<String> = w.groups().iter().map(|g| g.id.clone()).collect(); let mut active = w.active.clone();
            for id in ids { let Some(g) = w.group_mut(&|g| g.id == id) else { continue }; let Some(s) = g.tabs.iter().find(|t| t.id == g.active) else { continue }; let Some(h) = g.host(s).map(str::to_owned) else { continue }; let s = s.id.clone(); g.active = h.clone(); if active == s { active = h.clone(); } l.push((h, s)); }
            for g in w.groups() { if let Some(h) = g.tabs.iter().find(|t| t.id == active).and_then(|t| g.host(t)) { l.push((h.to_owned(), active.clone())); active = h.into(); break; } } w.active = active;
        }
        for (h, s) in l { self.sides(&h); let b = self.beside.entry(h.clone()).or_default(); b.away.remove(&s); let i = b.pages.iter().position(|p| matches!(&p.kind, Kind::Side(t) if *t == s)).unwrap_or_else(|| { b.pages.push(Page { key: format!("s:{s}"), kind: Kind::Side(s.clone()) }); b.pages.len() - 1 }); (b.at, b.open, b.see) = (i, true, true); if self.owner().as_deref() == Some(&h) { self.inner = Some((h, s)); } }
    }
    /// The side chats of a thread have a tab each in its panel.
    pub fn sides(&mut self, h: &str) {
        let Some(g) = self.model.ws.iter().flat_map(|w| w.groups()).find(|g| g.tabs.iter().any(|t| t.id == h)) else { return };
        let l: Vec<String> = g.tabs.iter().filter(|t| g.host(t) == Some(h)).map(|t| t.id.clone()).collect(); if l.is_empty() && !self.beside.contains_key(h) { return; }
        let b = self.beside.entry(h.into()).or_default(); let on = b.pages.get(b.at).map(|p| p.key.clone()); let n = b.pages.len(); b.pages.retain(|p| !matches!(&p.kind, Kind::Side(t) if !l.contains(t)));
        for s in l { if !b.away.contains(&s) && !b.pages.iter().any(|p| matches!(&p.kind, Kind::Side(t) if *t == s)) { let i = b.pages.iter().rposition(|p| matches!(p.kind, Kind::Side(_))).map_or(0, |i| i + 1); b.pages.insert(i, Page { key: format!("s:{s}"), kind: Kind::Side(s) }); } }
        b.at = on.and_then(|k| b.pages.iter().position(|p| p.key == k)).unwrap_or(b.at.min(b.pages.len().saturating_sub(1))); if n > 0 && b.pages.is_empty() { b.open = false; }
    }
    /// The panes of what is beside and under the chats that show, after those of the workspace.
    pub fn place_beside(&mut self) {
        self.cuts.clear(); let head = self.z(crate::app::HEAD);
        // A chat turned to its terminal keeps its panel: the terminal has the chat's part, cut from the whole pane.
        let l: Vec<(String, String, Rect)> = self.panes.iter().filter_map(|p| { let t = p.tab.clone().filter(|t| self.talks(t) || !p.float && self.cli.contains_key(t))?; let area = if self.cli.contains_key(&t) && !p.float { Rect { y: p.rect.y + head, h: (p.rect.h - head).max(0), ..p.rect } } else { p.area }; Some((p.group.clone(), t, area)) }).collect();
        for (group, h, area) in l {
            self.unpack(&h); self.sides(&h); let c = self.cut(&h, area); self.cuts.insert(h.clone(), c); let Some(b) = self.beside.get(&h) else { continue };
            let mut l = vec![]; let r = self.page_room(c.side, !b.pages.is_empty());
            if c.side.w > 0 { match b.pages.get(b.at).map(|p| &p.kind) { Some(Kind::Web(t) | Kind::Side(t)) => l.push((t.clone(), r)), Some(Kind::Files(f)) => if let Some(t) = f.media() { let top = self.z(STRIP); l.push((t, Rect { y: r.y + top, h: (r.h - top).max(0), ..r })); }, _ => {} } }
            if c.low.h > 0 { if let Some(t) = b.terms.get(b.term_at) { let r = self.term_room(c.low); let n = self.ty_of(t).h.max(1); let spare = (r.h - self.z(8.0)).max(0) % n; l.push((t.clone(), Rect { y: r.y + spare, h: r.h - spare, ..r })); } }
            for (t, area) in l { let tv = self.tab(&t).filter(|t| t.plain()).cloned().map(|t| { let size = self.grid(area, self.ty_of(&t.id)); self.show(&t, size) }); self.panes.push(Pane { sub: true, float: false, group: group.clone(), tab: Some(t), rect: area, area, tv, rows: vec![], last: vec![] }); }
        }
    }

    // ── What it holds ──
    fn page<R>(&mut self, host: &str, key: Option<&str>, f: impl FnOnce(&mut dyn View, &mut App) -> R) -> Option<R> {
        let b = self.beside.get_mut(host)?; let i = match key { Some(k) => b.pages.iter().position(|p| p.key == k)?, None => b.at }; let p = b.pages.get_mut(i)?; if matches!(p.kind, Kind::Web(_) | Kind::Side(_)) { return None; }
        let key = p.key.clone(); let mut kind = std::mem::replace(&mut p.kind, Kind::Side(String::new()));
        let media = |k: &Kind| if let Kind::Files(f) = k { f.media() } else { None }; let was = media(&kind);
        let r = match &mut kind { Kind::Files(v) => f(&mut **v, self), Kind::Diff(v) => f(&mut **v, self), _ => return None };
        // What plays in it has a place of its own in the window.
        let moved = media(&kind) != was; if let Some(p) = self.beside.get_mut(host).and_then(|b| b.pages.iter_mut().find(|p| p.key == key)) { p.kind = kind; } self.all = true; if moved { self.layout(); } Some(r)
    }
    /// A page into the strip, or the one with its key in its place; it shows.
    pub fn put_page(&mut self, host: &str, key: &str, kind: Kind) {
        let b = self.beside.entry(host.into()).or_default(); let i = match b.pages.iter().position(|p| p.key == key) { Some(i) => { b.pages[i].kind = kind; i } None => { b.pages.push(Page { key: key.into(), kind }); b.pages.len() - 1 } }; b.at = i; b.open = true; b.see = true;
        if b.pages.len() > MOST { if let Some(i) = b.pages.iter().enumerate().position(|(i, p)| i != b.at && !matches!(p.kind, Kind::Side(_))) { self.shut_page(host, i); } }
        let b = &self.beside[host]; let id = b.pages[b.at].id(host); if self.owner().as_deref() == Some(host) { self.inner = Some((host.into(), id)); } self.find = None; self.layout(); self.keep_panel(host); self.caret();
    }
    /// The page with the files, made when there is none. None: the chat has no folder.
    fn files_of(&mut self, host: &str) -> Option<()> {
        if self.beside.get(host).is_some_and(|b| b.pages.iter().any(|p| p.key == "files")) { return Some(()); } let d = self.chat_cwd(host); if d.is_empty() { self.say("This chat has no folder"); return None; }
        let f = Files::new(&d); self.beside.entry(host.into()).or_default().pages.push(Page { key: "files".into(), kind: Kind::Files(Box::new(f)) }); Some(())
    }
    fn on_files(&mut self, host: &str, f: impl FnOnce(&mut Files, &mut App)) {
        if self.files_of(host).is_none() { return; } let b = self.beside.get_mut(host).unwrap(); let i = b.pages.iter().position(|p| p.key == "files").unwrap(); let kind = std::mem::replace(&mut b.pages[i].kind, Kind::Side(String::new()));
        let Kind::Files(mut v) = kind else { return }; f(&mut v, self); self.put_page(host, "files", Kind::Files(v));
    }
    /// The files of a chat's folder beside it.
    pub fn open_files(&mut self, id: &str, dir: Option<&str>) { let h = self.panel_host(id); let d = dir.map(str::to_owned); self.on_files(&h.clone(), |f, a| f.to_dir(a, &h, d.as_deref(), None, false)); }
    /// A file beside a chat, at a line.
    pub fn open_beside(&mut self, id: &str, path: &str, line: usize) { let h = self.panel_host(id); let p = path.to_owned(); self.on_files(&h.clone(), |f, a| f.to_file(a, &h, &p, line)); }
    pub fn open_changes(&mut self, id: &str, key: &str, files: &[Value]) { let h = self.panel_host(id); let cwd = self.chat_cwd(id); let d = Diffs::new(key, files, &cwd, id); self.put_page(&h, &format!("d:{key}"), Kind::Diff(Box::new(d))); }
    /// The changes a comment's chip is about, at its line. False: no reply changed that file.
    pub fn open_changes_at(&mut self, id: &str, path: &str, line: usize, key: &str) -> bool {
        let same = |a: &str, b: &str| { let n = |s: &str| format!("/{}", s.replace('\\', "/").trim_start_matches('/')); let (a, b) = (n(a), n(b)); a == b || a.ends_with(&b) || b.ends_with(&a) };
        if key == "git" || key == "base" { if !self.in_git(id) { return false; } let h = self.panel_host(id); let page = format!("d:{key}"); if !self.beside.get(&h).is_some_and(|b| b.pages.iter().any(|p| p.key == page)) { self.open_work(id, key); } else if let Some(i) = self.beside[&h].pages.iter().position(|p| p.key == page) { self.show_page(&h, i); } if let Some(b) = self.beside.get_mut(&h) { if let Some(Kind::Diff(d)) = b.pages.get_mut(b.at).map(|p| &mut p.kind) { d.seek(&|p| same(p, path), line); } } return true; }
        let Some(c) = self.chats.get(id) else { return false }; let mut l: Vec<(&String, &Vec<Value>)> = c.laid.turns.iter().map(|(k, v)| (k, &v.1)).filter(|v| v.1.iter().any(|f| same(st(f, "path"), path))).collect(); l.sort_by_key(|v| std::cmp::Reverse(turn_no(v.0)));
        let all = if key == "all" { Some(self.all_changes(id)) } else { None };
        let covers = |f: &Value| line > 0 && crate::diffs::covers(f, line);
        let hit = if let Some(a) = all.filter(|a| a.iter().any(|f| same(st(f, "path"), path))) { ("all".into(), a) } else { let Some(h) = l.iter().find(|v| *v.0 == key).or_else(|| l.iter().find(|v| v.1.iter().any(|f| same(st(f, "path"), path) && covers(f)))).or(l.first()) else { return false }; (h.0.clone(), h.1.clone()) };
        self.open_changes(id, &hit.0, &hit.1); let h = self.panel_host(id); if let Some(b) = self.beside.get_mut(&h) { if let Some(Kind::Diff(d)) = b.pages.get_mut(b.at).map(|p| &mut p.kind) { d.seek(&|p| same(p, path), line); } } true
    }
    /// What all replies of a chat changed, file by file.
    pub fn all_changes(&self, id: &str) -> Vec<Value> {
        let Some(c) = self.chats.get(id) else { return vec![] }; let mut l: Vec<(&String, &Vec<Value>)> = c.laid.turns.iter().map(|(k, v)| (k, &v.1)).collect(); l.sort_by_key(|v| turn_no(v.0)); let mut out: Vec<Value> = vec![];
        for f in l.into_iter().flat_map(|v| v.1) { let more = |f: &Value| -> Vec<Value> { f["patches"].as_array().cloned().unwrap_or_else(|| vec![f["patch"].clone()]) }; match out.iter_mut().find(|o| o["path"] == f["path"]) { Some(o) => { for k in ["add", "del"] { o[k] = json!(o[k].as_i64().unwrap_or(0) + f[k].as_i64().unwrap_or(0)); } let mut p = more(o); p.extend(more(f)); o["patches"] = json!(p); } None => { let mut f = f.clone(); f["patches"] = json!(more(&f)); out.push(f); } } } out
    }
    /// A web page in the panel. `id`: a window the page before it opened.
    pub fn web_page(&mut self, host: &str, url: &str, id: Option<&str>, behind: bool) {
        let host = self.panel_host(host); let mut t = Tab::new(None, Some(web::host(url).unwrap_or("New page".into()))); t.set("type", json!("browser")); t.set("url", json!(if url.is_empty() { "about:blank" } else { url })); if let Some(i) = id { t.id = i.into(); t.set("id", json!(i)); }
        let id = t.id.clone(); self.extras.insert(id.clone(), t); let at = self.beside.get(&host).filter(|_| behind).map(|b| b.at); self.put_page(&host, &format!("w:{id}"), Kind::Web(id.clone())); if let (Some(i), Some(b)) = (at, self.beside.get_mut(&host)) { b.at = i; let p = b.pages[i].id(&host); self.inner = Some((host.clone(), p)); self.layout(); } if url.is_empty() { self.bar = Some(id); }
    }
    /// A page goes; the last one takes the panel with it.
    pub fn shut_page(&mut self, host: &str, i: usize) {
        let Some(b) = self.beside.get_mut(host).filter(|b| i < b.pages.len()) else { return }; let p = b.pages.remove(i); if b.at > i || b.at >= b.pages.len() { b.at = b.at.saturating_sub(1); } if b.pages.is_empty() { b.open = false; }
        match p.kind { Kind::Side(s) => { b.away.insert(s); } Kind::Web(t) => self.drop_extra(&t), Kind::Files(f) => if let Some(t) = f.media() { self.drop_extra(&t); }, _ => {} }
        self.settle_inside(host); self.layout(); self.keep_panel(host); self.caret();
    }
    /// When what had the keyboard is gone, what shows there now has it, else the chat.
    fn settle_inside(&mut self, host: &str) { if self.inner.as_ref().is_some_and(|i| i.0 == host) && self.inside().is_none() { let b = &self.beside[host]; self.inner = if b.open { b.pages.get(b.at).map(|p| (host.to_owned(), p.id(host))) } else { None }; } if let Some(c) = self.chats.get_mut(host) { c.news = true; } }
    fn drop_extra(&mut self, id: &str) { self.extras.remove(id); if self.bar.as_deref() == Some(id) { self.bar = None; } self.zooms.remove(id); self.end_tab(id.to_owned()); }
    /// A chat ends, and all that stands beside it with it.
    pub fn end_beside(&mut self, id: &str) {
        self.cuts.remove(id); let Some(b) = self.beside.remove(id) else { return }; if self.inner.as_ref().is_some_and(|i| i.0 == id) { self.inner = None; }
        for t in b.terms { self.drop_extra(&t); } for p in b.pages { match p.kind { Kind::Web(t) => self.drop_extra(&t), Kind::Files(f) => if let Some(t) = f.media() { self.drop_extra(&t); }, _ => {} } }
    }
    /// A page or a terminal of a panel ended, or is to close. False: it is none.
    pub fn shut_inside(&mut self, id: &str) -> bool {
        let Some(h) = self.host_of(id) else { return false }; let b = &self.beside[&h]; if id.starts_with("panel:") { if b.pages.is_empty() { self.toggle_panel(&h); } else { let i = b.at; self.shut_page(&h, i); } return true; }
        if let Some(i) = b.pages.iter().position(|p| matches!(&p.kind, Kind::Web(t) if t == id)) { self.shut_page(&h, i); return true; }
        let Some(i) = b.terms.iter().position(|t| t == id) else { return false }; let b = self.beside.get_mut(&h).unwrap(); b.terms.remove(i); if b.term_at > i || b.term_at >= b.terms.len() { b.term_at = b.term_at.saturating_sub(1); } if b.terms.is_empty() { b.low = false; b.made = 0; } let next = b.terms.get(b.term_at).cloned();
        let had = self.inner.as_ref().is_some_and(|x| x.1 == id); self.drop_extra(id); if had { self.inner = next.map(|t| (h.clone(), t)); } self.settle_inside(&h); self.layout(); self.caret(); true
    }
    /// What closes with the key: the page, the terminal, or the side chat's place in the strip.
    pub fn shut_key(&mut self) -> bool {
        let Some((h, i)) = self.inside().map(|i| (i.0.to_owned(), i.1.to_owned())) else { return false }; if self.is_chat(&i) { let at = self.beside[&h].at; self.shut_page(&h, at); return true; }
        if self.extras.get(&i).is_some_and(|t| t.plain()) { self.ask_close_term(&i); return true; } self.shut_inside(&i)
    }
    pub fn ask_close_term(&mut self, id: &str) { let r = terms::running(id); if r["running"] == true { let n = r["name"].as_str().unwrap_or("A program").to_owned(); let h = self.host_of(id).unwrap_or_default(); self.warn("Close terminal?", format!("\u{1}{n}\u{2} is running. Closing the terminal will end it."), "Close terminal", Act::Beside(h, format!("endterm|{id}"))); } else { self.shut_inside(id); } }

    // ── Open and closed ──
    pub fn toggle_panel(&mut self, id: &str) {
        let h = self.panel_host(id); let b = self.beside.entry(h.clone()).or_default(); b.open = !b.open; let on = b.open; let id = b.pages.get(b.at).map_or_else(|| format!("panel:{h}"), |p| p.id(&h));
        self.inner = if on && self.owner().as_deref() == Some(&h) { Some((h.clone(), id)) } else { None }; if let Some(c) = self.chats.get_mut(&h) { c.news = true; } self.layout(); self.keep_panel(&h); self.caret();
    }
    pub fn toggle_low(&mut self, id: &str) {
        let h = self.panel_host(id); let b = self.beside.entry(h.clone()).or_default(); if b.terms.is_empty() { return self.new_low(&h, None, None); } b.low = !b.low; let on = b.low.then(|| b.terms[b.term_at.min(b.terms.len() - 1)].clone()); self.inner = on.map(|t| (h.clone(), t)); if let Some(c) = self.chats.get_mut(&h) { c.news = true; } self.layout(); self.caret();
    }
    /// A terminal under the chat, in its folder. `run`: what is typed in it.
    pub fn new_low(&mut self, id: &str, shell: Option<&str>, run: Option<&str>) {
        let h = self.panel_host(id); let cwd = self.chat_cwd(&h); let b = self.beside.entry(h.clone()).or_default(); b.made += 1; let n = b.made; let mut t = Tab::new(Some(cwd).filter(|c| !c.is_empty()), Some(if n == 1 { "Terminal".into() } else { format!("Terminal {n}") })); if let Some(s) = shell { t.set("shell", json!(s)); }
        let id = t.id.clone(); if let Some(r) = run { crate::app::RUNS.lock().unwrap().insert(id.clone(), format!("{r}\r")); } b.terms.push(id.clone()); b.term_at = b.terms.len() - 1; b.low = true; b.see = true; self.extras.insert(id.clone(), t); if self.owner().as_deref() != Some(&h) { self.focus(&h); } self.inner = Some((h.clone(), id)); if let Some(c) = self.chats.get_mut(&h) { c.news = true; } self.layout(); self.caret();
    }
    /// Lines for the shell under a chat: into the one that shows when it waits, else into a new one.
    pub fn run_low(&mut self, id: &str, code: &str) {
        let h = self.panel_host(id); let code = code.trim_end().replace("\r\n", "\n").replace('\n', "\r"); let t = self.beside.get(&h).and_then(|b| b.terms.get(b.term_at).cloned());
        match t.filter(|t| terms::running(t)["running"] != true) { Some(t) => { self.focus_inside(&t); self.send(&t, format!("{code}\r").as_bytes()); } None => self.new_low(&h, None, Some(&code)) }
    }

    // ── Kept with the chat ──
    fn keep_panel(&mut self, h: &str) {
        let Some(b) = self.beside.get(h) else { return }; let mut l = vec![]; let mut at = 0;
        for (i, p) in b.pages.iter().enumerate() { let v = match &p.kind { Kind::Web(t) => self.tab(t).and_then(|t| t.str("url")).filter(|u| !web::is_blank(u)).map(|u| json!({ "kind": "web", "url": u })), Kind::Files(f) => f.file.as_ref().map(|p| json!({ "kind": "file", "path": p, "line": f.line })), _ => None }; if i == b.at { at = l.len(); } l.extend(v); }
        let v = (!l.is_empty()).then(|| json!({ "v": 1, "hidden": !b.open, "active": at.min(l.len() - 1), "tabs": l })); let was = self.chat_of(h)["panelTabs"].clone(); if v.as_ref().unwrap_or(&Value::Null) == &was { return; }
        self.chat_set(h, |c| match v { Some(v) => c["panelTabs"] = v, None => { c.as_object_mut().unwrap().remove("panelTabs"); } });
    }
    pub fn panel_moved(&mut self, tab: &str) { if let Some(h) = self.host_of(tab) { self.keep_panel(&h); } }
    /// What stood beside a chat when the app was closed, when it is first shown.
    pub fn unpack(&mut self, h: &str) {
        if !self.unpacked.insert(h.to_owned()) { return; } let v = self.chat_of(h)["panelTabs"].clone(); let Some(l) = v["tabs"].as_array().filter(|l| !l.is_empty()) else { return };
        let cwd = self.chat_cwd(h); let mut pages = vec![]; let mut at = 0; let mut last = None;
        for (i, x) in l.iter().enumerate().take(MOST) { if v["active"].as_u64() == Some(i as u64) { at = pages.len(); } match st(x, "kind") {
            "web" => { let u = st(x, "url"); let mut t = Tab::new(None, web::host(u)); t.set("type", json!("browser")); t.set("url", json!(u)); let id = t.id.clone(); self.extras.insert(id.clone(), t); pages.push(Page { key: format!("w:{id}"), kind: Kind::Web(id) }); }
            "file" if !cwd.is_empty() => { last = Some((st(x, "path").to_owned(), x["line"].as_u64().unwrap_or(0) as usize)); if !pages.iter().any(|p: &Page| p.key == "files") { pages.push(Page { key: "files".into(), kind: Kind::Files(Box::new(Files::new(&cwd))) }); } } _ => {} } }
        if pages.is_empty() { return; } let b = self.beside.entry(h.into()).or_default(); (b.at, b.open) = (at.min(pages.len() - 1), v["hidden"] != true); b.pages = pages;
        if let Some((p, n)) = last { let i = b.pages.iter().position(|p| p.key == "files").unwrap(); let kind = std::mem::replace(&mut b.pages[i].kind, Kind::Side(String::new())); if let Kind::Files(mut f) = kind { f.to_file(self, h, &p, n); self.beside.get_mut(h).unwrap().pages[i].kind = Kind::Files(f); } }
    }

    // ── The mouse ──
    pub fn beside_press(&mut self, h: &str, p: Part, b: MouseButton, n: u8) {
        let mine = |a: &mut App| { let id = a.beside.get(h).and_then(|b| b.pages.get(b.at)).map_or_else(|| format!("panel:{h}"), |p| p.id(h)); a.focus_inside(&id); };
        match (b, p) {
            (MouseButton::Left, Part::Low) => { self.focus(h); self.toggle_low(h); } (MouseButton::Left, Part::Open) => { self.focus(h); self.toggle_panel(h); } (MouseButton::Left, Part::Back) => self.side_back(h),
            (MouseButton::Left, Part::SideSash) => if n == 2 { self.panel_w = 40.0; self.layout(); } else { self.drag = Some(Drag::Beside(h.into(), 0, 0)); },
            (MouseButton::Left, Part::LowSash) => if n == 2 { if let Some(b) = self.beside.get_mut(h) { b.high = 35.0; } self.layout(); } else { self.drag = Some(Drag::Beside(h.into(), 1, 0)); },
            (MouseButton::Left, Part::Tab(i)) => { self.show_page(h, i); self.drag = Some(Drag::Beside(h.into(), 2, i as i32)); } (MouseButton::Left, Part::Sound(i)) => { if let Some(Kind::Web(w)) = self.beside.get(h).and_then(|b| b.pages.get(i)).map(|p| &p.kind) { let w = w.clone(); self.web.hush(&[w]); self.all = true; } }
            (MouseButton::Left, Part::TabX(i)) | (MouseButton::Middle, Part::Tab(i) | Part::TabX(i) | Part::Sound(i)) => self.shut_page(h, i),
            (MouseButton::Right, Part::Tab(i) | Part::TabX(i) | Part::Sound(i)) => self.page_tab_menu(h, i),
            (MouseButton::Left, Part::Term(i)) => { let Some(t) = self.beside.get(h).and_then(|b| b.terms.get(i).cloned()) else { return }; if n == 2 { return self.rename_low(h, &t); } self.focus_inside(&t); self.drag = Some(Drag::Beside(h.into(), 3, i as i32)); }
            (MouseButton::Left, Part::TermX(i)) | (MouseButton::Middle, Part::Term(i) | Part::TermX(i)) => if let Some(t) = self.beside.get(h).and_then(|b| b.terms.get(i).cloned()) { self.ask_close_term(&t); },
            (MouseButton::Right, Part::Term(i) | Part::TermX(i)) => if let Some(t) = self.beside.get(h).and_then(|b| b.terms.get(i).cloned()) { self.low_tab_menu(h, &t); },
            (MouseButton::Left, Part::More) => self.new_low(h, None, None), (MouseButton::Right, Part::More | Part::TermStrip) => self.shell_menu(h), (MouseButton::Left, Part::Hide) => self.toggle_low(h),
            (MouseButton::Left, Part::Start(i)) => { mine(self); self.start_on(h, i); }
            (MouseButton::Left, Part::Plus) => { let l = self.starts(h).into_iter().filter(|x| x.4).map(|(i, ic, name, key, _)| Item { keys: key.into(), ..Item::new(icon(ic), name, Act::Beside(h.into(), format!("start|{i}"))) }).collect(); let at = self.pointer(); self.open_items(Menu::new(at, l)); }
            (MouseButton::Left, Part::Wide) => { if let Some(b) = self.beside.get_mut(h) { b.wide = !b.wide; } if let Some(c) = self.chats.get_mut(h) { c.news = true; } self.layout(); self.all = true; }
            (MouseButton::Left, Part::El(i)) => { mine(self); let words = self.page(h, None, |v, a| { v.click(a, h, i, n); v.words() }); if words == Some(true) && self.drag.is_none() { self.drag = Some(Drag::Beside(h.into(), 5, 0)); } }
            (MouseButton::Right, Part::El(i)) => { mine(self); self.page(h, None, |v, a| v.right(a, h, i)); }
            (MouseButton::Back, Part::El(_) | Part::Ground) => self.page_does(h, "up", "", None), (_, Part::Ground | Part::Strip | Part::El(_)) => mine(self), _ => {}
        }
    }
    fn show_page(&mut self, h: &str, i: usize) { let Some(b) = self.beside.get_mut(h).filter(|b| i < b.pages.len()) else { return }; let new = b.at != i; b.at = i; b.see |= new; let id = b.pages[i].id(h); self.focus_inside(&id); if new { self.find = None; self.layout(); self.keep_panel(h); } }
    pub fn beside_drag(&mut self, h: &str, w: u8, i: i32) -> i32 {
        let (x, y) = self.pointer(); let Some(area) = self.pane(h).map(|p| p.area) else { return i };
        match w {
            0 => { self.panel_w = ((area.x + area.w - x) as f32 * 100.0 / area.w.max(1) as f32).clamp(20.0, 75.0); self.layout(); }
            1 => { if let Some(b) = self.beside.get_mut(h) { b.high = ((area.y + area.h - y) as f32 * 100.0 / area.h.max(1) as f32).clamp(10.0, 75.0); } self.layout(); }
            2 | 3 => { let to = self.hits.iter().find_map(|(r, q)| match q { Hit::Beside(g, Part::Tab(j)) if w == 2 && g == h && r.has(x, r.y) => Some((*j, *r)), Hit::Beside(g, Part::Term(j)) if w == 3 && g == h && r.has(x, r.y) => Some((*j, *r)), _ => None });
                if let Some((j, r)) = to { if j as i32 != i && (if j as i32 > i { x > r.x + r.w / 2 } else { x < r.x + r.w / 2 }) { let b = self.beside.get_mut(h).unwrap(); if w == 2 && j < b.pages.len() && (i as usize) < b.pages.len() { let p = b.pages.remove(i as usize); b.pages.insert(j, p); b.at = j; } else if w == 3 && j < b.terms.len() && (i as usize) < b.terms.len() { let t = b.terms.remove(i as usize); b.terms.insert(j, t); b.term_at = j; } self.all = true; return j as i32; } } }
            _ => { self.page(h, None, |v, a| v.drag(a)); }
        } i
    }
    pub fn beside_drop(&mut self, h: &str, w: u8) { match w { 0 => tv_core::store::set(WIDE, Some(&format!("{}", (self.panel_w * 100.0).round() / 100.0))), 2 => self.keep_panel(h), _ => {} } self.all = true; }
    pub fn beside_wheel(&mut self, h: &str, p: Part, x: i32, y: i32) {
        match p { Part::Tab(_) | Part::TabX(_) | Part::Sound(_) | Part::Strip => { if let Some(b) = self.beside.get_mut(h) { b.slid += if x != 0 { x } else { y }; } self.all = true; } Part::Term(_) | Part::TermX(_) | Part::TermStrip | Part::More => { if let Some(b) = self.beside.get_mut(h) { b.slid_low += if x != 0 { x } else { y }; } self.all = true; } Part::El(_) | Part::Ground => { self.page(h, None, |v, a| v.wheel(a, x, y)); } _ => {} }
    }
    pub fn beside_tip(&self, h: &str, p: Part) -> Option<String> {
        let b = self.beside.get(h); let page = |i: usize| b.and_then(|b| b.pages.get(i));
        Some(match p { Part::Low => "Toggle terminal (Ctrl+J)".into(), Part::Open => "Toggle side panel (Ctrl+Alt+B)".into(), Part::Back => "Show beside the thread".into(), Part::Plus => "Open something new".into(), Part::Wide => if self.beside.get(h).is_some_and(|b| b.wide) { "Back beside the chat" } else { "All of the place" }.into(), Part::Tab(i) => match &page(i)?.kind { Kind::Files(f) => f.place().into(), Kind::Web(t) => self.web.page(t).map(|p| p.url.clone()).filter(|u| !web::is_blank(u)).unwrap_or("New page".into()), Kind::Side(t) => self.page_name(h, i).unwrap_or(t.clone()), Kind::Diff(d) => d.sum() },
            Part::TabX(_) => "Close tab".into(), Part::Sound(i) => match &page(i)?.kind { Kind::Web(w) => if self.sounds(w)? { "Unmute tab" } else { "Mute tab" }.into(), _ => return None }, Part::TermX(_) => "Close terminal".into(), Part::More => "New terminal".into(), Part::Hide => "Hide terminal (Ctrl+J)".into(), Part::El(i) => match &page(b?.at)?.kind { Kind::Files(v) => v.tip(i)?, Kind::Diff(v) => v.tip(i)?, _ => return None }, _ => return None })
    }

    // ── Keys ──
    /// The panel's own page has the keyboard.
    pub fn panel_active(&self) -> Option<String> { if self.bar.is_some() || self.finding() || self.past.is_some() || self.shelf.typing != 0 || self.dialog.is_some() || self.sheet.is_some() || self.menu.is_some() { return None; } self.inside().filter(|i| i.1.starts_with("panel:")).map(|i| i.0.into()) }
    /// Keys that mean the same wherever in a chat, its panel or its terminals they are pressed. Whether this was one.
    pub fn beside_key(&mut self, e: &KeyEvent, m: ModifiersState) -> bool { let c = match &e.logical_key { Key::Character(c) => c.to_lowercase(), Key::Named(NamedKey::Tab) => "tab".into(), _ => return false }; self.beside_key_(&c, e.repeat, m) }
    pub fn beside_key_(&mut self, c: &str, again: bool, m: ModifiersState) -> bool {
        let Some(h) = self.owner().filter(|o| self.talks(o)) else { return false }; let inner = self.inside().map(|i| i.1.to_owned());
        match (m.control_key(), m.alt_key(), m.shift_key(), c) {
            (true, false, false, "j") => { if !again { self.toggle_low(&h); } } (true, true, false, "b") => { if !again { self.toggle_panel(&h); } }
            (true, false, false, "w") if inner.as_ref().is_some_and(|i| self.extras.get(i).is_none_or(|t| !t.plain())) => return self.shut_key(),
            (true, false, s, "tab") => { let Some(i) = inner else { return false }; let b = &self.beside[&h]; let by = |at: usize, n: usize| (at + if s { n - 1 } else { 1 }) % n; if let Some(at) = b.terms.iter().position(|t| *t == i) { let t = b.terms[by(at, b.terms.len())].clone(); self.focus_inside(&t); } else if !b.pages.is_empty() { let to = by(b.at, b.pages.len()); self.show_page(&h, to); } }
            _ => return false,
        } true
    }
    /// What can be opened there: its number, icon, name, the letter for it, and whether it can be now.
    fn starts(&self, h: &str) -> Vec<(u8, &'static str, &'static str, &'static str, bool)> {
        let folder = !self.chat_cwd(h).is_empty(); let done = self.chats.get(h).is_some_and(|c| c.laid.turns.values().any(|v| !v.1.is_empty())); vec![(2, "globe", "Browser", "B", true), (5, "terminal", "Terminal", "T", true), (1, "folder", "Files", "F", folder), (4, "file-diff", "Uncommitted changes", "D", self.in_git(h)), (6, "git-branch", "All of this branch", "G", self.in_git(h)), (3, "git-diff", "What this chat changed", "C", done), (0, "chat-circle-dots", "Side chat", "S", true)]
    }
    fn start_on(&mut self, h: &str, i: u8) { match i { 0 => { self.side_chat(h, "", vec![]); } 1 => self.open_files(h, None), 2 => self.web_page(h, "", None, false), 4 => self.open_work(h, "git"), 5 => { if !self.beside.get(h).is_some_and(|b| b.low) { self.toggle_low(h); } else { self.new_low(h, None, None); } } 6 => self.open_work(h, "base"), _ => { let f = self.all_changes(h); self.open_changes(h, "all", &f); } } }
    pub fn panel_key(&mut self, h: &str, e: &KeyEvent, m: ModifiersState) {
        // Nothing is open there: a letter opens it.
        if !m.control_key() && !m.alt_key() && self.beside.get(h).is_some_and(|b| b.pages.is_empty()) { if let Key::Character(c) = &e.logical_key { if let Some(x) = self.starts(h).into_iter().find(|x| x.4 && x.3.eq_ignore_ascii_case(c)) { return self.start_on(h, x.0); } } }
        if m.control_key() && !m.alt_key() && matches!(&e.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("v")) { return crate::app::paste(format!("panel:{h}"), false); }
        if self.page(h, None, |v, a| v.key(a, h, e, m)) == Some(true) { return; } if e.logical_key == Key::Named(NamedKey::Escape) { self.toggle_panel(h); }
    }
    pub fn panel_text(&mut self, h: &str, t: &str) { self.page(h, None, |v, a| v.text(a, t)); self.caret(); }
    pub fn page_does(&mut self, h: &str, what: &str, v: &str, said: Option<&str>) { self.page(h, None, |p, a| p.did(a, h, what, v, said)); }
    pub fn beside_told(&mut self, h: &str, v: &Value) { if v["what"] == "open" { return self.open_beside(h, st(v, "path"), v["line"].as_u64().unwrap_or(0) as usize); } let key = st(v, "page").to_owned(); if self.page(h, Some(&key), |p, a| p.told(a, h, st(v, "what"), &v["v"])).is_some() && v["what"] == "view" { self.layout(); self.keep_panel(h); } }

    // ── Menus ──
    fn page_name(&self, h: &str, i: usize) -> Option<String> {
        Some(match &self.beside.get(h)?.pages.get(i)?.kind { Kind::Files(f) => f.file.as_deref().map_or("Files", base).into(), Kind::Diff(d) => d.name(), Kind::Web(t) => self.tab(t)?.label().into(), Kind::Side(t) => { let c = self.chat_of(t); c["title"].as_str().filter(|t| !t.is_empty()).map(str::to_owned).unwrap_or_else(|| self.tab(t).map_or("Side chat", |t| if t.label() == "Chat" { "Side chat" } else { t.label() }).into()) } })
    }
    fn page_tab_menu(&mut self, h: &str, i: usize) {
        let Some(b) = self.beside.get(h) else { return }; let n = b.pages.len(); let Some(p) = b.pages.get(i) else { return }; let act = |s: String| Act::Beside(h.into(), s); let it = |ic: &str, l: &'static str, s: String| Item::new(icon(ic), l, act(s)); let sep = |x: Item| Item { sep: true, ..x };
        let l = match &p.kind {
            Kind::Side(_) => { let mut l = vec![]; if i != b.at || !b.open { l.push(it("chat-circle-dots", "Show side chat", format!("show|{i}"))); } l.push(it("arrow-square-out", "Open in tab", format!("out|{i}"))); l.push(it("x", "Close tab", format!("shut|{i}"))); l.push(sep(Item { danger: true, ..it("trash", "Delete side chat", format!("del|{i}")) })); l }
            k => { let mut l = vec![]; let path = match k { Kind::Files(f) => Some(f.place().to_owned()), _ => None };
                match k { Kind::Web(_) => { l.push(it("arrow-square-out", "Open in tab", format!("out|{i}"))); l.push(it("picture-in-picture", "Float", format!("float|{i}"))); } Kind::Files(_) => l.push(it("arrow-square-out", "Open in tab", format!("out|{i}"))), _ => {} }
                let x = Item { keys: "Ctrl+W".into(), ..it("x", "Close tab", format!("shut|{i}")) }; l.push(if matches!(k, Kind::Web(_)) { sep(x) } else { x }); l.push(Item { off: n < 2, ..it("x-circle", "Close other tabs", format!("others|{i}")) }); l.push(Item { off: i + 1 == n, ..it("arrow-line-right", "Close tabs to the right", format!("rights|{i}")) }); l.push(Item { keys: "Esc".into(), ..it("x-square", "Close all tabs", "all|".into()) });
                if let Some(p) = path { l.push(sep(it("copy", "Copy path", format!("copy|{p}")))); l.push(it("folder-open", "Show in folder", format!("reveal|{p}"))); } l }
        }; let at = self.pointer(); self.open_items(Menu::new(at, l));
    }
    fn shell_menu(&mut self, h: &str) {
        let act = |s: String| Act::Beside(h.into(), s); let mut l = vec![Item::new(icon("plus"), "New terminal", act("term|".into()))]; l.extend(self.shell_items(|s| act(format!("term|{s}")))); let at = self.pointer(); self.open_items(Menu::new(at, l));
    }
    /// The shells there are, each with its mark, under a line.
    pub fn shell_items(&self, act: impl Fn(&str) -> Act) -> Vec<Item> {
        let def = self.set["defaultShell"].as_str().unwrap_or(""); tv_core::shells::list().iter().map(|s| s.json()).enumerate().map(|(i, s)| { let (id, name) = (st(&s, "id"), st(&s, "label")); Item { logo: Some((crate::logos::shell(id, name), self.theme.muted)), sep: i == 0, ..Item::new(0, if id == def { format!("{name} (default)") } else { name.to_owned() }, act(id)) } }).collect()
    }
    /// The menu of a terminal's tab under a chat.
    fn low_tab_menu(&mut self, h: &str, t: &str) {
        let Some(b) = self.beside.get(h) else { return }; let (n, at) = (b.terms.len(), b.terms.iter().position(|x| x == t).unwrap_or(0)); let act = |s: &str| Act::Beside(h.into(), format!("{s}|{t}")); let i = |ic: &str, l: &'static str, k: &str, a: Act| Item { keys: k.into(), ..Item::new(icon(ic), l, a) };
        let l = vec![i("plus", "New terminal", "", act("term0")), i("pencil-simple", "Rename", "", act("name")), i("eraser", "Clear", "", Act::Clear(t.into())), Item { sep: true, off: n < 2, ..i("x", "Close terminal", "Del", act("endask")) }, Item { off: n < 2, ..i("x-circle", "Close other terminals", "", act("endothers")) }, Item { off: at + 1 >= n, ..i("arrow-line-right", "Close terminals to the right", "", act("endrights")) }, Item { sep: true, ..i("caret-down", "Hide panel", "Ctrl+J", act("hide")) }];
        let at = self.pointer(); self.open_items(Menu::new(at, l));
    }
    /// The menu of a terminal under a chat.
    pub fn low_menu(&mut self, t: &str) {
        let Some(h) = self.host_of(t) else { return }; self.focus_inside(t); let has = crate::term::get(t).is_some_and(|v| v.screen.lock().copy().is_some()); let act = |s: &str| Act::Beside(h.clone(), format!("{s}|{t}")); let i = |ic: &str, l: &'static str, k: String, a: Act| Item { keys: k, ..Item::new(icon(ic), l, a) }; let (c, p) = (self.key_label("copy"), self.key_label("paste"));
        let mut l = vec![Item { off: !has, ..i("copy", "Copy", c, Act::Copy(t.into())) }, i("clipboard-text", "Paste", p, Act::Paste(t.into())), i("selection-all", "Select all", String::new(), Act::All(t.into())), i("eraser", "Clear", String::new(), Act::Clear(t.into())), Item { sep: true, ..i("plus", "New terminal", String::new(), act("term0")) }];
        if self.beside[&h].terms.len() > 1 { l.push(i("x", "Close terminal", String::new(), act("endask"))); } l.push(i("x", "Hide terminal", "Ctrl+J".into(), act("hide"))); let at = self.pointer(); self.open_items(Menu::new(at, l));
    }
    fn rename_low(&mut self, h: &str, t: &str) { let l = self.tab(t).map_or(String::new(), |t| t.label().into()); self.ask_line(Dialog::line("Rename terminal", &l, Act::Beside(h.into(), format!("name|{t}")))); }
    /// What a menu or a question about the panel said.
    pub fn beside_does(&mut self, h: &str, what: &str, said: Option<&str>) {
        let (k, v) = what.split_once('|').unwrap_or((what, "")); let i: usize = v.parse().unwrap_or(usize::MAX);
        match k {
            "edit" => { if let Some((e, p)) = v.split_once('|') { if tv_core::files::open_in(e, p) { tv_core::store::set("terminalvibe.editor", Some(e)); } else { self.say("Could not open the editor"); } } }
            "start" => { if let Ok(i) = v.parse() { self.start_on(h, i); } }
            "show" => self.show_page(h, i), "shut" => self.shut_page(h, i), "others" => { let n = self.beside.get(h).map_or(0, |b| b.pages.len()); for j in (0..n).rev() { if j != i { self.shut_page(h, j); } } } "rights" => { let n = self.beside.get(h).map_or(0, |b| b.pages.len()); for j in (i + 1..n).rev() { self.shut_page(h, j); } }
            "all" => { let n = self.beside.get(h).map_or(0, |b| b.pages.len()); for j in (0..n).rev() { if !matches!(self.beside[h].pages[j].kind, Kind::Side(_)) { self.shut_page(h, j); } } }
            "scope" => self.scope_is(v), "copy" => crate::app::set_clip(v.into(), false), "copyfile" => crate::app::clip_file(v.into()), "reveal" => crate::chatmenu::reveal(v), "code" => { let p = json!(v); std::thread::spawn(move || api("shell:open-in-vscode", &[p])); }
            "floatid" => { let v = v.to_owned(); self.web_out(h, &v, true); } "zin" => self.web.zoom(v, 1), "zout" => self.web.zoom(v, -1), "z0" => self.web.zoom(v, 0),
            "out" | "float" => { let Some(p) = self.beside.get(h).and_then(|b| b.pages.get(i)) else { return }; match &p.kind {
                Kind::Side(t) => { let t = t.clone(); self.side_out(&t); }
                Kind::Web(t) => { let t = t.clone(); self.web_out(h, &t, k == "float"); }
                Kind::Files(f) => { let u = address(f.place()); let n = base(f.place()).to_owned(); self.shut_page(h, i); let g = self.model.of_tab(h).and_then(|w| w.holder(h)).map(|g| g.id.clone()); self.focus(h); self.new_web(g.as_deref(), &u, None); if let Some(t) = self.owner() { self.name_tab(&t, &n); } } _ => {} } }
            "del" => if let Some(Kind::Side(t)) = self.beside.get(h).and_then(|b| b.pages.get(i)).map(|p| &p.kind) { let key = self.thread_key(t); self.act(Act::Shelf("delete".into(), key), false); },
            "term" | "term0" => { let s = v.to_owned(); self.new_low(h, Some(&*s).filter(|s| k == "term" && !s.is_empty()), None); } "name" => match said { Some(n) => { if !n.trim().is_empty() { if let Some(t) = self.extras.get_mut(v) { t.set("label", json!(n.trim())); } } } None => { let v = v.to_owned(); self.rename_low(h, &v); } },
            "endask" => { let v = v.to_owned(); self.ask_close_term(&v); } "endothers" | "endrights" => {
                let l = self.beside.get(h).map_or(vec![], |b| b.terms.clone()); let at = l.iter().position(|t| t == v).unwrap_or(l.len()); let l: Vec<String> = l.into_iter().enumerate().filter(|(j, _)| if k == "endothers" { *j != at } else { *j > at }).map(|x| x.1).collect();
                // One question for all that still do something; the rest is closed at once.
                let (busy, idle): (Vec<String>, Vec<String>) = l.into_iter().partition(|t| terms::running(t)["running"] == true); for t in idle.iter().rev() { self.shut_inside(t); }
                match &busy[..] { [] => {} [t] => self.ask_close_term(t), l => { let n = l.len(); self.warn("Close terminals?", format!("{n} terminals still run a program. Closing them will end it."), "Close terminals", Act::Beside(h.into(), format!("endthese|{}", l.join(",")))); } }
            }
            "endthese" => for t in v.split(',').map(str::to_owned).collect::<Vec<_>>() { self.shut_inside(&t); },
            "endterm" => { let v = v.to_owned(); self.shut_inside(&v); } "hide" => self.toggle_low(h),
            _ => self.page_does(h, k, v, said),
        } self.all = true;
    }
    /// A side chat gets a tab of its own, or goes back beside its thread.
    pub fn side_out(&mut self, t: &str) { self.chat_set(t, |c| c["side"]["panel"] = json!(false)); self.inner = None; self.layout(); self.focus(t); self.changed(); }
    /// The thread a side chat with a tab of its own could stand beside.
    pub fn side_home(&self, t: &str) -> Option<String> { let c = self.chat_of(t); let p = c["side"]["parentId"].as_str()?; if self.host_of(t).is_some() { return None; } let w = self.model.ws.iter().find(|w| w.tab(t).is_some())?; w.tabs().into_iter().find(|x| x.id != t && (x.id == p || x.raw.get("chat").is_some_and(|c| c["storeId"] == p))).map(|x| x.id.clone()) }
    fn side_back(&mut self, t: &str) {
        let Some(h) = self.side_home(t) else { return self.say("Open its thread first") }; self.chat_set(t, |c| { c["side"].as_object_mut().map(|s| s.remove("panel")); }); if let Some(b) = self.beside.get_mut(&h) { b.away.remove(t); }
        if let Some(w) = self.model.of_tab(t) { let to = w.holder(&h).map(|g| g.id.clone()); let from = w.holder(t).map(|g| g.id.clone()); if to != from { if let Some(g) = w.holder(t) { let i = g.tabs.iter().position(|x| x.id == t).unwrap(); let mut x = g.tabs.remove(i); x.raw.remove("float"); if let Some(n) = g.tabs.get(i.saturating_sub(1)).filter(|_| g.active == t) { g.active = n.id.clone(); } if let Some(g) = w.holder(&h) { g.tabs.push(x); } w.layout = w.layout.take().and_then(crate::model::Node::tidy); } } }
        self.focus(t); self.changed();
    }
    /// A page of the panel as a tab, or as a window over the workspace.
    pub fn web_out(&mut self, h: &str, t: &str, float: bool) {
        let Some(b) = self.beside.get_mut(h) else { return }; let Some(i) = b.pages.iter().position(|p| matches!(&p.kind, Kind::Web(x) if x == t)) else { return }; b.pages.remove(i); if b.at > i || b.at >= b.pages.len() { b.at = b.at.saturating_sub(1); } if b.pages.is_empty() { b.open = false; } let Some(tab) = self.extras.remove(t) else { return };
        if self.inner.as_ref().is_some_and(|i| i.0 == h) { self.inner = None; } self.keep_panel(h); let Some(w) = self.model.of_tab(h) else { return }; if let Some(g) = w.holder(h) { g.tabs.push(tab); g.active = t.into(); } w.active = t.into(); if float { self.changed(); self.float(t); if let Some(x) = self.tab_mut(t) { x.set("panelOf", json!(h)); } self.fit_page(t); } self.changed();
    }
    /// A page's zoom for where it is: a window that came from a panel is small and shows the desktop's layout, a pane fits sites into it.
    pub fn fit_page(&mut self, t: &str) {
        if t.contains('#') || self.extras.contains_key(t) { return; } let Some(x) = self.tab(t) else { return }; if !x.web() { return; }
        if x.str("panelOf").is_some() { if x.raw.get("float").is_some_and(|f| !f.is_null()) && self.web.page(t).is_some_and(|p| p.level == 0.0) { self.web.zoom_to(t, FLOAT); } } else { self.web.fit(t); }
    }
    pub fn fit_pages(&mut self, now: std::time::Instant) -> Option<std::time::Instant> { let (l, next) = self.web.settled(now); for t in l { self.fit_page(&t); self.all = true; } next }
    /// A window that came from a panel goes back there.
    pub fn web_back(&mut self, t: &str) -> bool {
        let Some(h) = self.tab(t).and_then(|x| x.str("panelOf")).map(str::to_owned).filter(|h| self.is_chat(h)) else { return false }; let Some(w) = self.model.of_tab(t) else { return false }; let Some(g) = w.holder(t) else { return false }; let i = g.tabs.iter().position(|x| x.id == t).unwrap(); if g.tabs.len() < 2 { return false; }
        let mut x = g.tabs.remove(i); if g.active == t { g.active = h.clone(); } w.active = h.clone(); for k in ["float", "panelOf"] { x.raw.remove(k); } self.front.retain(|f| f != t); if self.web.page(t).is_some_and(|p| p.level == FLOAT) { self.web.zoom_to(t, 0.0); } self.extras.insert(t.into(), x); self.put_page(&h, &format!("w:{t}"), Kind::Web(t.into())); self.changed(); true
    }
}
/// The number of the message a card stands under.
pub fn turn_no(k: &str) -> (u64, u64) { let mut n = k.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()); (n.next().unwrap_or(0), n.next().unwrap_or(0)) }

/// All of it but the chat. `news`: the chat was painted again.
pub fn paint(a: &mut App, cv: &mut Canvas, h: &str, all: bool, news: bool, age: u8, act: &Option<String>, done: &mut Vec<Rect>) {
    let Some(c) = a.cuts.get(h).copied() else { return }; let was = cv.clip; let u = Ui { t: a.theme.clone(), k: a.scale, host: h.into(), keys: a.inside().is_some_and(|i| i.0 == h) && a.focused }; let (z, one, k, t) = (|v: f32| u.z(v), u.one(), u.k, u.t.clone());
    let (open, low) = (c.side.w > 0, c.low.h > 0);
    let sub = |a: &App, r: Rect| a.panes.iter().position(|p| p.sub && r.w > 0 && p.area.x >= r.x && p.area.y >= r.y && p.area.x + p.area.w <= r.x + r.w && p.area.y + p.area.h <= r.y + r.h);
    if low {
        if all { let r = Rect { h: z(LOW) + one, ..c.low }; cv.clip = r.cut(&was); cv.fill(r, t.bg); cv.fill(Rect { h: one, ..r }, t.border); low_head(a, cv, &u, Rect { y: r.y + one, h: z(LOW), ..r }); cv.clip = was; }
        if let Some(i) = sub(a, c.low) { crate::view::pane(a, cv, i, all, age, act, done); }
        if all { if u.hot(a, Part::LowSash) || matches!(&a.drag, Some(Drag::Beside(x, 1, _)) if x == h) { cv.fill(Rect { y: c.low.y - z(2.0), h: z(2.0), ..c.low }, t.accent); } let r = Rect { y: c.low.y - z(5.0), h: z(9.0), ..c.low }; u.hit(a, cv, r, Part::LowSash); }
    }
    if open {
        let n = a.beside[h].pages.len(); if all { cv.fill(Rect { w: one, ..c.side }, t.line); if n > 0 { strip(a, cv, &u, Rect { x: c.side.x + one, w: c.side.w - one, h: z(STRIP), ..c.side }); } }
        let r = a.page_room(c.side, n > 0);
        if n == 0 { if all { start(a, cv, &u, r); } } else {
            if all { cv.clip = r.cut(&was); a.page_paint(cv, &u, r); cv.clip = was; }
            if let Some(i) = sub(a, c.side) { crate::view::pane(a, cv, i, all, age, act, done); }
        }
        if all { let hot = u.hot(a, Part::SideSash) || matches!(&a.drag, Some(Drag::Beside(x, 0, _)) if x == h); if hot { cv.fill(Rect { w: one, ..c.side }, t.accent); } let r = Rect { x: c.side.x - z(3.0), w: z(6.0), ..c.side }; u.hit(a, cv, r, Part::SideSash); }
    }
    if all || news {
        // Two buttons over the chat's corner, and a third one for a side chat that has a tab.
        let back = a.side_home(h).is_some(); if a.host_of(h).is_some() { return; }
        // Open, the panel holds them: in its strip, or in its corner while it has no page. Closed, they are the chat's; a terminal has none to lie on.
        if open && a.beside.get(h).is_some_and(|b| !b.pages.is_empty()) || !open && a.cli.contains_key(h) { return; } let at = if open { c.side } else { c.chat }; let n = 2 + back as i32; let w = z(28.0) * n + z(2.0) * (n - 1) + z(4.0); let r = Rect::new(at.x + at.w - z(12.0) - w, at.y + z(if !open && a.parent_bar(h).is_some() { 2.0 } else { 4.0 }), w, z(32.0)); cv.clip = at.cut(&was); cv.round(r, 13.0 * k, t.bg, 1.0, 4.0); let mut x = r.x + z(2.0); let kept = a.hits.len();
        for (ic, p, on) in [("arrow-square-in", Part::Back, false), ("panel-bottom", Part::Low, low), (if open { "panel-right-close" } else { "panel-right-open" }, Part::Open, false)].into_iter().skip(!back as usize) { let b = Rect::new(x, r.y + z(2.0), z(28.0), z(28.0)); u.button(a, cv, b, ic, p, on); x += z(30.0); } if !all { a.hits.truncate(kept); done.push(r); } cv.clip = was;
    }
}
impl App {
    fn page_paint(&mut self, cv: &mut Canvas, u: &Ui, r: Rect) { let all = self.all; let media = self.files_shown(&u.host).is_some(); self.page(&u.host, None, |v, a| { cv.fill(r, u.t.bg); if !media { u.hit(a, cv, r, Part::Ground); } v.paint(a, cv, u, r); }); self.all = all; }
}
fn tab(a: &mut App, cv: &mut Canvas, u: &Ui, r: Rect, on: bool, ic: (u32, Rgb), pic: Option<crate::logos::Logo>, name: &str, p: (Part, Part, Option<(Part, bool)>)) {
    let (t, k) = (&u.t, u.k); let hot = u.hot(a, p.0) || u.hot(a, p.1) || p.2.is_some_and(|p| u.hot(a, p.0)); if on || hot { cv.round(r, 10.0 * k, t.hover, 1.0, 4.0); } let c = if on || hot { t.fg } else { t.muted }; let h = r.h as f32 / k;
    if p.2.is_some() {} else if let Some(l) = pic { cv.logo(r.x + u.z(10.0), r.y + (r.h - u.z(14.0)) / 2, u.z(14.0), &l, c); } else { cv.icon(r.x as f32 + 17.0 * k, r.y as f32 + r.h as f32 / 2.0, ic.0, 14.0 * k, if ic.1 == 0 { c } else { ic.1 }, false); }
    u.fit(cv, Rect::new(r.x + u.z(30.0), r.y, r.w - u.z(60.0), r.h), name, REGULAR, 12.0, c); u.hit(a, cv, r, p.0); let _ = h;
    if let Some((q, mute)) = p.2 { let b = Rect::new(r.x + u.z(7.0), r.y + (r.h - u.z(20.0)) / 2, u.z(20.0), u.z(20.0)); let g = if on || hot { t.hover } else { t.sidebar }; crate::view::speaker(cv, t, k, b, mute, u.hot(a, q), g); u.hit(a, cv, b, q); }
    if on || hot { let b = Rect::new(r.x + r.w - u.z(24.0), r.y + (r.h - u.z(20.0)) / 2, u.z(20.0), u.z(20.0)); if !on { cv.pops.push(b.cut(&cv.clip)); } let hot = u.hot(a, p.1); if hot { cv.round(b, 6.0 * k, mix(t.hover, t.fg, 0.1), 1.0, 4.0); } cv.icon(b.x as f32 + b.w as f32 / 2.0, b.y as f32 + b.h as f32 / 2.0, icon("x"), 12.0 * k, if hot { t.fg } else { t.dim }, false); u.hit(a, cv, b, p.1); }
}
fn strip(a: &mut App, cv: &mut Canvas, u: &Ui, r: Rect) {
    let (t, k) = (u.t.clone(), u.k); let was = cv.clip; cv.clip = r.cut(&was); cv.fill(r, t.bg); cv.fill(Rect { y: r.y + r.h - u.one(), h: u.one(), ..r }, t.line); u.hit(a, cv, r, Part::Strip);
    let wide_on = a.beside[&u.host].wide; let low_on = { let b = &a.beside[&u.host]; b.low && !b.terms.is_empty() }; let back = a.side_home(&u.host).is_some(); let mut end = r.x + r.w - u.z(6.0);
    // From the right: the whole place, then what the chat's corner holds while the panel is closed.
    for (ic, p, on) in [(if wide_on { "corners-in" } else { "corners-out" }, Part::Wide, false), ("panel-right-close", Part::Open, false), ("panel-bottom", Part::Low, low_on), ("arrow-square-in", Part::Back, false)].into_iter().take(3 + back as usize) { end -= u.z(28.0); u.button(a, cv, Rect::new(end, r.y + u.z(4.0) - u.one() / 2, u.z(28.0), u.z(28.0)), ic, p, on); end -= u.z(2.0); } let whole = r; let r = Rect { w: end - u.z(30.0) - r.x, ..r };
    let b = &a.beside[&u.host]; let (n, at, see) = (b.pages.len(), b.at, b.see); let dark = crate::theme::dark(t.bg); let names: Vec<String> = (0..n).map(|i| a.page_name(&u.host, i).unwrap_or_default()).collect();
    let wide: Vec<i32> = names.iter().map(|l| (cv.width(l, REGULAR, 12.0 * k) + u.z(60.0)).clamp(u.z(72.0), u.z(180.0))).collect(); let gap = u.z(2.0);
    let kind: Vec<(u32, Rgb, bool)> = b.pages.iter().map(|p| match &p.kind { Kind::Files(f) => { let (i, c) = flow::file_icon(f.file.as_deref().unwrap_or("/"), dark); (icon(i), c, false) } Kind::Diff(_) => (icon("file-diff"), 0, false), Kind::Web(_) => (icon("globe"), 0, false), Kind::Side(_) => (icon("chat-circle-dots"), 0, true) }).collect();
    let lead = |i: usize| if i > 0 && kind[i - 1].2 && !kind[i].2 { u.z(5.0) } else { 0 }; let tall: i32 = (0..n).map(|i| wide[i] + lead(i) + gap).sum::<i32>() - gap; let room = r.w - u.z(12.0); let mut slid = b.slid;
    if see { let x: i32 = (0..at).map(|i| wide[i] + lead(i) + gap).sum(); slid = slid.min(x).max(x + wide.get(at).copied().unwrap_or(0) - room); } slid = slid.clamp(0, (tall - room).max(0)); { let b = a.beside.get_mut(&u.host).unwrap(); b.slid = slid; b.see = false; }
    cv.clip = r.cut(&was); let mut x = r.x + u.z(6.0) - slid;
    for i in 0..n { x += lead(i); let q = Rect::new(x, r.y + u.z(4.0) - u.one() / 2, wide[i], u.z(28.0)); let pic = if let Kind::Web(w) = &a.beside[&u.host].pages[i].kind { a.web.page(w).and_then(|p| p.icon.clone()).map(crate::logos::Logo::Picture) } else { None }; tab(a, cv, u, q, i == at, (kind[i].0, kind[i].1), pic, &names[i], (Part::Tab(i), Part::TabX(i), if let Kind::Web(w) = &a.beside[&u.host].pages[i].kind { a.sounds(w).map(|m| (Part::Sound(i), m)) } else { None })); x += wide[i] + gap; }
    cv.clip = whole.cut(&was); let q = Rect::new(x.min(r.x + r.w) + u.z(2.0), r.y + u.z(4.0) - u.one() / 2, u.z(28.0), u.z(28.0)); u.button(a, cv, q, "plus", Part::Plus, false); cv.clip = was;
}
fn low_head(a: &mut App, cv: &mut Canvas, u: &Ui, r: Rect) {
    u.hit(a, cv, r, Part::TermStrip); let was = cv.clip; let (y, w, g) = (r.y + u.z(4.0), u.z(128.0), u.z(2.0)); let b = &a.beside[&u.host]; let (n, at, see) = (b.terms.len() as i32, b.term_at as i32, b.see); let names: Vec<String> = b.terms.iter().map(|t| a.tab(t).map_or(String::new(), |t| t.label().into())).collect();
    let room = r.w - u.z(12.0) - u.z(24.0) * 2 - u.z(10.0); let tall = n * (w + g) - g; let mut slid = a.beside[&u.host].slid_low; if see { slid = slid.min(at * (w + g)).max(at * (w + g) + w - room); } slid = slid.clamp(0, (tall - room).max(0)); { let b = a.beside.get_mut(&u.host).unwrap(); b.slid_low = slid; b.see = false; }
    let list = Rect::new(r.x + u.z(6.0), r.y, room.min(tall).max(0), r.h); cv.clip = list.cut(&was); for i in 0..n { tab(a, cv, u, Rect::new(list.x - slid + i * (w + g), y, w, u.z(24.0)), i == at, (icon("terminal"), 0), None, &names[i as usize], (Part::Term(i as usize), Part::TermX(i as usize), None)); } cv.clip = was;
    for (x, ic, p) in [(list.x + list.w + u.z(8.0), "plus", Part::More), (r.x + r.w - u.z(30.0), "x", Part::Hide)] { let b = Rect::new(x, y, u.z(24.0), u.z(24.0)); let hot = u.hot(a, p); if hot { cv.round(b, 10.0 * u.k, u.t.hover, 1.0, 4.0); } cv.icon(b.x as f32 + b.w as f32 / 2.0, b.y as f32 + b.h as f32 / 2.0, icon(ic), 13.0 * u.k, if hot { u.t.fg } else { u.t.muted }, false); u.hit(a, cv, b, p); }
}
/// What can be opened there, while nothing is.
fn start(a: &mut App, cv: &mut Canvas, u: &Ui, r: Rect) {
    cv.fill(r, u.t.bg); u.hit(a, cv, r, Part::Ground); let (t, k) = (&u.t, u.k); let l = a.starts(&u.host); let w = u.z(304.0).min(r.w - u.z(32.0)); let h = u.z(34.0); let x = r.x + (r.w - w) / 2; let mut y = r.y + ((r.h - h * l.len() as i32 - u.z(40.0)) / 2).max(u.z(8.0));
    let head = "Open beside the chat"; let hw = cv.width(head, MEDIUM, 14.0 * k); u.text(cv, r.x + (r.w - hw) / 2, y, 24.0, head, MEDIUM, 14.0, t.fg); y += u.z(36.0);
    for (i, ic, name, key, live) in l {
        let b = Rect::new(x, y, w, h); let p = Part::Start(i); let hot = live && u.hot(a, p); if hot { cv.round(b, 11.0 * k, t.hover, 1.0, 4.0); } let cy = b.y as f32 + 17.0 * k; cv.icon(b.x as f32 + 19.0 * k, cy, icon(ic), 15.0 * k, if !live { mix(t.bg, t.dim, 0.6) } else if hot { t.fg } else { t.muted }, false); u.text(cv, b.x + u.z(38.0), b.y, 34.0, name, MEDIUM, 13.0, if live { t.fg } else { mix(t.bg, t.dim, 0.8) });
        let q = Rect::new(b.x + b.w - u.z(29.0), b.y + u.z(7.0), u.z(20.0), u.z(20.0)); cv.round(q, 6.0 * k, mix(t.bg, t.fg, if live { 0.09 } else { 0.05 }), 1.0, 4.0); let kw = cv.width(key, MEDIUM, 11.0 * k); u.text(cv, q.x + (q.w - kw) / 2, q.y, 20.0, key, MEDIUM, 11.0, if live { t.muted } else { mix(t.bg, t.dim, 0.7) }); if live { u.hit(a, cv, b, p); } y += h;
    }
}
/// How wide the panels are, of a hundred.
pub fn width() -> f32 { tv_core::store::get(WIDE).and_then(|w| w.trim_matches('"').parse::<f32>().ok()).filter(|w| w.is_finite() && *w > 0.0).unwrap_or(40.0).clamp(20.0, 75.0) }
