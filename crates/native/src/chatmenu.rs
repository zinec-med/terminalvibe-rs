//! In a chat: the menus of the right button, finding words, citing what is selected, and what is pasted or dropped.
use crate::app::{clip, set_clip, tell_paste, Act, App, Field, Find};
use crate::chat::{Chat, On};
use crate::flow::{self, Do, Mark};
use crate::font::{Fonts, MEDIUM};
use crate::icons::icon;
use crate::menu::{Item, Menu};
use crate::model::{Group, Tab};
use crate::paint::{Canvas, Rect};
use crate::theme::{mix, Theme};
use crate::app::Hit;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Instant;

const PARTS: [(&str, &str, &str); 5] = [("attach", "File upload", "paperclip"), ("genui", "Interactive UI", "squares-four"), ("mode", "Access mode", "shield"), ("ctx", "Context and plan usage", "circle-half"), ("mic", "Dictation", "microphone")];
/// What one message may cite.
const MOST: usize = 4000;

fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
fn yes(v: &Value) -> bool { !matches!(v, Value::Null | Value::Bool(false)) && v != "" && v != 0 }
pub fn name_of(p: &str) -> &str { p.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(p) }
fn web(l: &str) -> bool { l.starts_with("http://") || l.starts_with("https://") }
/// A picture that can be shown here.
pub fn picture(p: &str) -> bool { crate::md::is_image(p) }

// ── Find ──
/// `l`: where the words are (which piece of the chat, and where in it), `at`: the one looked at; `go`: bring it into view.
#[derive(Default)] pub struct Seek { pub q: String, pub l: Vec<(usize, Mark)>, pub at: usize, pub go: bool }
/// Where a text has some words, whatever their case.
fn finds(t: &str, q: &str) -> Vec<(usize, usize)> {
    let q: Vec<char> = q.chars().flat_map(char::to_lowercase).collect(); let mut l = vec![]; let mut from = 0; if q.is_empty() { return l; }
    for (i, _) in t.char_indices() {
        if i < from { continue; } let mut n = 0; let mut end = i;
        'word: for c in t[i..].chars() { for c in c.to_lowercase() { if n == q.len() || q[n] != c { n = 0; break 'word; } n += 1; } end += c.len_utf8(); if n == q.len() { break; } }
        if n == q.len() { l.push((i, end)); from = end; }
    }
    l
}
impl Seek {
    pub fn run(&mut self, laid: &crate::thread::Laid, f: &mut Fonts, keep: bool) {
        let mut l: Vec<(usize, i32, i32, Mark)> = vec![]; let mark = |r: (usize, usize)| Mark { from: r.0, to: r.1, c: 0, ink: None };
        if !self.q.is_empty() { for (i, (_, p, _)) in laid.chunks.iter().enumerate() { for s in &p.said {
            for r in finds(p.text.get(s.text.0..s.text.1).unwrap_or(""), &self.q) { let r = (r.0 + s.text.0, r.1 + s.text.0); let at = p.spot(f, r.0).unwrap_or_default(); l.push((i, at.1, at.0 as i32, mark(r))); }
        } } }
        l.sort_by_key(|x| (x.0, x.1, x.2)); self.l = l.into_iter().map(|x| (x.0, x.3)).collect(); self.at = if keep { self.at.min(self.l.len().saturating_sub(1)) } else { 0 };
    }
}
/// What to show clearly: the words found, and a passage that was asked for, which fades.
pub fn marks(c: &mut Chat, t: &Theme) -> (Vec<(usize, Mark)>, Option<(String, Mark)>) {
    let soft = mix(t.bg, t.accent, 0.32); let l = c.seek.as_ref().map_or(vec![], |s| s.l.iter().enumerate().map(|(n, m)| (m.0, if n == s.at { Mark { c: t.accent, ink: Some(0x0d1017), ..m.1 } } else { Mark { c: soft, ..m.1 } })).collect());
    let f = c.flash.as_ref().and_then(|f| { let age = f.3.elapsed().as_secs_f32(); let how = if age < 0.25 { age * 4.0 } else { 1.0 - (age - 1.2).max(0.0) / 1.2 }; (how > 0.0).then(|| (f.0.clone(), Mark { from: f.1, to: f.2, c: mix(t.bg, t.accent, 0.38 * how), ink: None })) }); if f.is_none() { c.flash = None; }
    (l, f)
}
/// A text without its spaces, and where each letter was.
fn folded(t: &str) -> (String, Vec<usize>) { let mut s = String::new(); let mut at = vec![]; for (i, c) in t.char_indices().filter(|c| !c.1.is_whitespace()) { s.push(c); at.resize(s.len(), i); } (s, at) }
/// Brings the words looked at, or a passage that was cited, into view.
pub fn bring(a: &mut App, f: &mut Fonts, c: &mut Chat, id: &str, end: i32) {
    let mut to = None; let room = c.body.h;
    if let Some(s) = &mut c.seek { if s.go && (c.loaded || !s.l.is_empty()) { s.go = false; if let Some((i, m)) = s.l.get(s.at) { let (_, p, y) = &c.laid.chunks[*i];
        to = p.spot(f, m.from).map(|q| y + q.1); if let Some(b) = p.ops.iter().find_map(|o| match o { flow::Op::Box(b) if (b.text.0..b.text.1).contains(&m.from) => Some(b), _ => None }) { if let Some(q) = b.part.spot(f, m.from - b.text.0) { let (sx, sy) = b.at(&c.slid); let x = q.0 as i32; if x < sx || x > sx + b.r.w - 20 || q.1 < sy || q.1 > sy + b.r.h { c.slid.insert(b.key.clone(), ((x - b.r.w / 2).max(0), (q.1 - b.r.h / 2).max(0))); } } } } } }
    if let Some(t) = c.jump.take() {
        let want = folded(&t).0; let hit = c.laid.chunks.iter().rev().find_map(|(key, p, y)| { let (s, at) = folded(&p.text); let i = p.said.iter().filter(|s| !s.mine).find_map(|q| { let from = at.partition_point(|x| *x < q.text.0); s.get(from..)?.find(&want).map(|n| n + from) })?; let top = p.said.iter().filter(|s| !s.mine && s.text.0 <= at[i]).map(|s| s.text.0).max().and_then(|t| p.spot(f, t)).map_or(*y, |q| y + q.1); Some((key.clone(), at[i], at[i + want.len() - 1] + 1, y + p.spot(f, at[i])?.1, top)) }).filter(|_| !want.is_empty());
        match hit { Some((.., top)) if c.above => { c.top = (top + c.column.1 - (27.0 * a.scale) as i32).clamp(0, end); c.stick = c.top >= end; } Some((key, from, e, y, _)) => { c.flash = Some((key, from, e, Instant::now())); to = Some(y); } None if c.laid.hidden > 0 => { c.most = usize::MAX; c.stale = true; c.news = true; c.jump = Some(t); a.all = true; } None => a.say(if c.above { "The message is no longer available in this chat." } else { "The cited passage is no longer available in this chat." }) }
    }
    let _ = id; if let Some(y) = to { c.top = (y + c.column.1 - room / 2).clamp(0, end); c.stick = c.top >= end; }
}
impl App {
    pub fn chat_find(&mut self, id: &str) {
        let seed = self.chat_selected(id).map(|t| t.trim().to_owned()).filter(|t| !t.is_empty() && !t.contains('\n')); let was = self.find.take().filter(|f| f.tab == id).map(|f| f.field.text); let t = seed.or(was).unwrap_or_default();
        if let Some(c) = self.chats.get_mut(id) { c.seek = Some(Seek::default()); c.sel = None; c.cite = None; } self.find = Some(Find { tab: id.into(), field: Field { cur: t.len(), all: !t.is_empty(), text: t, ..Default::default() }, found: true }); self.chat_seek(0); self.all = true;
    }
    /// Look for these words in the chat that was just opened, whenever it has loaded.
    pub fn find_there(&mut self, q: String) { let Some(id) = self.active().filter(|t| self.is_chat(t)) else { return }; self.show_chat(&id); self.chat_find(&id); if let Some(f) = &mut self.find { f.field = Field { cur: q.len(), all: false, text: q, ..Default::default() }; } self.chat_seek(0); }
    pub fn chat_unfind(&mut self) { if let Some(c) = self.find.as_ref().and_then(|f| f.tab.clone().into()).and_then(|t: String| self.chats.get_mut(&t)) { c.seek = None; c.news = true; } }
    /// Look for what is written (0), or go on to the next or the one before. False: it isn't a chat that is searched.
    pub fn chat_seek(&mut self, by: i32) -> bool {
        let Some(f) = &self.find else { return false }; let Some(c) = self.chats.get_mut(&f.tab) else { return false }; let q = f.field.text.clone(); let s = c.seek.get_or_insert_default();
        if by == 0 || s.q != q { if !q.is_empty() && c.laid.hidden > 0 { c.most = usize::MAX; c.stale = true; } let s = c.seek.as_mut().unwrap(); s.q = q; s.run(&c.laid, &mut self.fonts, false); s.go = true; } else if !s.l.is_empty() { let n = s.l.len() as i32; s.at = (s.at as i32 + by).rem_euclid(n) as usize; s.go = true; }
        let n = c.seek.as_ref().unwrap().l.len(); c.news = true; if let Some(f) = &mut self.find { f.found = n > 0; } self.all = true; true
    }
    /// "3/12", for the row that finds.
    pub fn found_in(&self, id: &str) -> Option<String> { let s = self.chats.get(id)?.seek.as_ref()?; Some(if s.q.is_empty() { String::new() } else if s.l.is_empty() { "No results".into() } else { format!("{}/{}", s.at + 1, s.l.len()) }) }

    // ── Cite ──
    /// What is selected of the agent's words, message by message.
    fn cites(&self, id: &str) -> Vec<String> {
        let Some(c) = self.chats.get(id) else { return vec![] }; let Some((a, b)) = c.sel else { return vec![] }; let (a, b) = (a.min(b), a.max(b)); let mut left = MOST; let mut l = vec![];
        for (i, k) in c.laid.chunks.iter().enumerate().take(b.0 + 1).skip(a.0) { for s in k.1.said.iter().filter(|s| !s.mine) {
            let (f, e) = (if i == a.0 { a.1.max(s.text.0) } else { s.text.0 }, if i == b.0 { b.1.min(s.text.1) } else { s.text.1 }); if f >= e || left == 0 { continue; } let t: String = k.1.text.get(f..e).unwrap_or("").trim().chars().take(left).collect(); if t.is_empty() { continue; } left -= t.chars().count(); l.push(t); } }
        l
    }
    pub fn offer_cite(&mut self, id: &str) {
        if self.cites(id).is_empty() { return; } let App { fonts, chats, .. } = self; let Some(c) = chats.get_mut(id) else { return }; let Some((a, b)) = c.sel else { return }; let (a, b) = (a.min(b), a.max(b)); let mut all: Option<(i32, i32, i32, i32)> = None;
        for (i, k) in c.laid.chunks.iter().enumerate().take(b.0 + 1).skip(a.0) { if let Some(r) = k.1.extent(fonts, if i == a.0 { a.1 } else { 0 }, if i == b.0 { b.1 } else { usize::MAX }) { let r = (r.0, r.1, r.2 + k.2, r.3 + k.2); all = Some(all.map_or(r, |a| (a.0.min(r.0), a.1.max(r.1), a.2.min(r.2), a.3.max(r.3)))); } }
        c.cite = all.map(|r| ((r.0 + r.1) / 2, r.2, r.3)); c.news = true;
    }
    /// What is marked, to ask about it beside the thread.
    pub fn aside_sel(&mut self, id: &str) {
        let l = self.cites(id); if l.is_empty() { return; } let from = self.thread_key(id); if let Some(c) = self.chats.get_mut(id) { (c.sel, c.cite, c.news) = (None, None, true); } self.redraw_chat(id);
        let new = self.side_chat(id, "", vec![]); let Some(c) = self.chats.get_mut(&new) else { return }; for t in l { c.attach(json!({ "cite": t, "source": { "chatId": from, "text": t } })); } c.news = true; self.keep_draft(&new); self.redraw_chat(&new); self.caret();
    }
    pub fn cite_sel(&mut self, id: &str) {
        let l = self.cites(id); let chat = self.thread_key(id); let Some(c) = self.chats.get_mut(id) else { return };
        for t in l { c.attach(json!({ "cite": t, "source": { "chatId": chat, "text": t } })); } (c.sel, c.cite) = (None, None); c.news = true; self.keep_draft(id); self.redraw_chat(id); self.caret();
    }

    // ── The things in the text that is written ──
    /// The one under the mouse, by its place in the text.
    pub fn chip_under(&self, id: &str) -> Option<String> {
        let (x, y) = self.pointer(); let c = self.chats.get(id)?; if !c.input.has(x, y) { return None; } let row = c.edit.row_at((y - c.input.y + c.edit.top) as f32, 21.7 * self.scale) as usize; let x = (x - c.input.x) as f32;
        c.edit.lines.get(row)?.pieces.iter().find(|p| x >= p.x && x < p.x + p.w).and_then(|p| if let crate::edit::Kind::Chip(n) = p.kind { Some(c.edit.chips[n].0.clone()) } else { None })
    }
    fn file_of(&self, id: &str, mention: &str) -> Option<Value> { self.chats.get(id)?.files.iter().find(|f| st(f, "mention") == mention).cloned() }
    pub fn chip_open(&mut self, id: &str, mention: &str) {
        let Some(f) = self.file_of(id, mention) else { return }; let p = st(&f, "path").to_owned();
        if let Some(t) = f["cite"].as_str() { if let Some(c) = self.chats.get_mut(id) { c.jump = Some(t.into()); c.news = true; } }
        else if f["element"].is_object() { self.element_card(id, &f["element"]); } else if let Some(t) = f["thread"].as_str() { self.open_thread(t); } else if let Some(u) = f["url"].as_str() { self.chat_link(id, u); } else if yes(&f["skill"]) { self.chat_link(id, &format!("skill:{mention}")); }
        else if yes(&f["dir"]) { reveal(&p); } else if picture(&p) { let l: Vec<String> = self.chats[id].files.iter().map(|f| st(f, "path").to_owned()).filter(|p| picture(p)).collect(); let at = l.iter().position(|q| *q == p).unwrap_or(0); self.view_pics(id, l, at, true); } else if f["diff"].is_string() && self.open_changes_at(id, st(&f, "diff"), f["line"].as_u64().unwrap_or(0) as usize, st(&f, "diffKey")) {} else if !p.is_empty() { let l = f["line"].as_u64().map_or(String::new(), |l| format!(":{l}")); self.open_file(id, &format!("{p}{l}")); }
    }
    pub fn chip_remove(&mut self, id: &str, mention: &str) { if let Some(c) = self.chats.get_mut(id) { let t = c.edit.text.replace(&format!("{mention} "), "").replace(mention, ""); let cur = c.edit.text[..c.edit.cur].replace(mention, "").len().min(t.len()); c.edit.set(&t); if t.is_char_boundary(cur) { c.edit.cur = cur; c.edit.from = cur; } c.files.retain(|f| st(f, "mention") != mention); c.tidy(); c.news = true; } self.keep_draft(id); self.redraw_chat(id); }

    // ── Menus ──
    pub fn composer_hidden(&self) -> Vec<String> { self.set["threadSettings"]["composerHidden"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect() }
    pub fn chat_right(&mut self, id: &str, on: &On) {
        self.focus(id); let act = |s: String| Act::Chat(id.into(), s); let i = |ic: &str, l: &'static str, s: String| Item::new(icon(ic), l, act(s)); let sep = |x: Item| Item { sep: true, ..x };
        if matches!(on, On::Btn("mic")) { let at = self.hits.iter().rev().find(|h| h.1 == crate::app::Hit::Chat(id.into(), On::Btn("mic"))).map_or(self.pointer(), |h| (h.0.x + h.0.w, h.0.y - self.z(6.0))); return self.mic_menu(id, at); }
        let l: Vec<Item> = match on {
            On::Body => self.body_menu(id),
            On::Input if self.chip_under(id).is_some() => { let m = self.chip_under(id).unwrap(); let Some(f) = self.file_of(id, &m) else { return }; self.ref_menu(id, &f, Some(&m)) }
            On::Input if { let (x, y) = self.pointer(); self.chats.get(id).is_some_and(|c| c.input.has(x, y)) } => { let c = &self.chats[id]; let off = c.edit.sel().is_empty(); let none = c.edit.text.is_empty(); vec![Item { off, keys: "Ctrl+X".into(), ..Item::new(0xe14e, "Cut", act("cut".into())) }, Item { off, keys: "Ctrl+C".into(), ..i("copy", "Copy", "copyin".into()) }, Item { keys: "Ctrl+V".into(), ..i("clipboard-text", "Paste", "paste".into()) }, sep(Item { off: none, keys: "Ctrl+A".into(), ..i("selection-all", "Select all", "all".into()) })] }
            On::Input | On::Btn("attach" | "genui" | "mode" | "ring" | "ctx" | "mic" | "send" | "model") => { let hid = self.composer_hidden(); PARTS.iter().map(|p| Item { check: Some(!hid.iter().any(|h| h == p.0)), ..i(p.2, p.1, format!("part:{}", p.0)) }).collect() }
            _ => return,
        };
        self.open_items(Menu::new(self.pointer(), l));
    }
    fn body_menu(&mut self, id: &str) -> Vec<Item> {
        let act = |s: String| Act::Chat(id.into(), s); let i = |ic: &str, l: &'static str, s: String| Item::new(icon(ic), l, act(s)); let sep = |x: Item| Item { sep: true, ..x };
        let at = self.chat_place(id); let Some(c) = self.chats.get_mut(id) else { return vec![] }; c.cite = None; c.news = true; let Some((n, place)) = at else { return vec![] }; let part = c.laid.chunks[n].1.clone(); let y = c.laid.chunks[n].2; let mine = part.said.iter().any(|s| s.mine && (s.text.0..=s.text.1).contains(&place));
        match self.chat_do(id) {
            Some(Do::Pic(p)) => { let p = p.to_string(); let mut l = vec![i("arrows-out", "Open image", format!("pic:{p}")), i("copy", "Copy image", format!("copypic:{p}"))]; if !p.starts_with("data:") { l.push(i("file", "Copy path", format!("copy:{p}"))); if !web(&p) { l.push(sep(i("folder-open", "Show in folder", format!("reveal:{p}")))); } } return l; }
            Some(Do::Link(l)) if mine && !web(&l) => { let f = if let Some(t) = l.strip_prefix("cite:").or(l.strip_prefix("reply:")) { json!({ "cite": t }) } else if let Some(t) = l.strip_prefix("thread:") { json!({ "thread": t }) } else if let Some(t) = l.strip_prefix("skill:") { json!({ "skill": true, "mention": t }) } else { let p = self.path_in(id, &l).0; json!({ "path": p, "dir": Path::new(&p).is_dir(), "image": picture(&p) }) }; return self.ref_menu(id, &f, None); }
            Some(Do::Link(l)) if !l.starts_with("mailto:") => return self.link_menu(id, &l),
            _ => {}
        }
        if self.chat_selected(id).is_some() { let mut l = vec![Item { keys: "Ctrl+C".into(), ..i("copy", "Copy", "copysel".into()) }]; if !self.cites(id).is_empty() { l.push(i("quotes", "Quote", "cite".into())); l.push(i("chats-circle", "Ask in side chat", "aside".into())); } return l; }
        // The message is the one whose buttons come next below the mouse.
        let (_, my) = self.pointer(); let c = &self.chats[id]; let py = my - c.body.y + c.top - c.column.1 - y; let row = part.tips.iter().filter(|t| t.1 == "Copy message" && t.0.y + t.0.h >= py).min_by_key(|t| t.0.y).map(|t| t.0); let Some(row) = row else { return vec![] }; let mut l = vec![];
        for (r, d) in part.hits.iter().filter(|h| h.0.y == row.y) { match d { Do::Copy(t) if r.x == row.x => l.push(i("text-aa", "Copy message", format!("copy:{t}"))), Do::Fork(s, n) => l.push(i("git-fork", "Fork from here", format!("fork:{s},{n}"))), Do::Act("again", v) => l.push(i("pencil-simple", "Edit from here", format!("again:{v}"))), _ => {} } }
        l
    }
    /// A link's file: its whole path, and the line after it (":12:3").
    pub fn path_in(&self, id: &str, l: &str) -> (String, String) {
        let p = l.strip_prefix("file://").unwrap_or(l); let (p, hash) = p.split_once('#').unwrap_or((p, "")); let bare = p.trim_end_matches(|c: char| c.is_ascii_digit() || c == ':'); let (p, mut line) = if bare.len() < p.len() && p[bare.len()..].starts_with(':') { (bare, p[bare.len()..].to_owned()) } else { (p, String::new()) };
        if let Some(n) = hash.strip_prefix('L').map(|h| h.chars().take_while(char::is_ascii_digit).collect::<String>()).filter(|n| !n.is_empty()) { line = format!(":{n}"); }
        let p = if let Some(r) = p.strip_prefix("~/") { tv_core::util::home().join(r) } else { Path::new(&self.chat_cwd(id)).join(p.strip_prefix("./").unwrap_or(p)) }; (p.to_string_lossy().into_owned(), line)
    }
    fn link_menu(&self, id: &str, l: &str) -> Vec<Item> {
        let act = |s: String| Act::Chat(id.into(), s); let i = |ic: &str, n: &'static str, s: String| Item::new(icon(ic), n, act(s)); let sep = |x: Item| Item { sep: true, ..x };
        if web(l) { let out = self.set["terminalLinkTarget"] == "external"; let mut v = vec![i("arrow-square-out", "Open link", format!("link:{l}")), i("sidebar-right", "Open beside chat", format!("beside:{l}"))]; if !out { v.push(i("globe", "Open in system browser", format!("outside:{l}"))); } v.push(i("copy", "Copy link", format!("copy:{l}"))); return v; }
        let (p, line) = self.path_in(id, l); let cwd = self.chat_cwd(id); let rel = p.strip_prefix(cwd.trim_end_matches(['/', '\\'])).filter(|_| !cwd.is_empty()).map_or(p.as_str(), |r| r.trim_start_matches(['/', '\\']));
        vec![i("file-text", "Open in Editor", format!("file:{l}")), Item { logo: Some(("@vscode".into(), 0x0078d4)), ..i("code", "Open in VS Code", format!("vscode:{p}{line}")) }, i("folder-open", "Reveal in Files", format!("reveal:{p}")), sep(i("copy", "Copy relative path", format!("copy:{rel}"))), i("copy", "Copy full path", format!("copy:{p}"))]
    }
    /// `mention`: it is in the text that is written, and can be taken out.
    fn ref_menu(&self, id: &str, f: &Value, mention: Option<&str>) -> Vec<Item> {
        let act = |s: String| Act::Chat(id.into(), s); let i = |ic: &str, n: &'static str, s: String| Item::new(icon(ic), n, act(s)); let sep = |x: Item| Item { sep: true, ..x }; let p = st(f, "path");
        let mut l = if let Some(u) = f["url"].as_str() { let out = self.set["terminalLinkTarget"] == "external"; vec![i("globe", if out { "Open in default browser" } else { "Open beside chat" }, format!("{}:{u}", if out { "outside" } else { "beside" })), Item { keys: "Shift+Click".into(), ..i("arrow-square-out", if out { "Open beside chat" } else { "Open in default browser" }, format!("{}:{u}", if out { "beside" } else { "outside" })) }, sep(i("copy", "Copy link", format!("copy:{u}")))] }
            else if f["element"].is_object() { let e = &f["element"]; vec![i("globe", "Open page", format!("link:{}", st(e, "url"))), sep(i("copy", "Copy selector", format!("copy:{}", st(e, "selector")))), i("code", "Copy HTML", format!("copy:{}", st(e, "html")))] }
            else if let Some(t) = f["cite"].as_str() { vec![i("quotes", "Go to passage", format!("jump:{t}")), sep(i("copy", "Copy text", format!("copy:{t}")))] }
            else if let Some(t) = f["thread"].as_str() { vec![i("chats-circle", "Open thread", format!("thread:{t}"))] } else if yes(&f["skill"]) { vec![i("info", "Show details", format!("link:skill:{}", mention.unwrap_or(st(f, "mention"))))] }
            else if p.is_empty() { vec![] } else { let mut l = if yes(&f["dir"]) { vec![i("folder-open", "Open folder", format!("reveal:{p}"))] } else { let pic = yes(&f["image"]) || picture(p); vec![if pic { i("image", "Open image", format!("pic:{p}")) } else { i("eye", "Preview", format!("file:{p}")) }, i("folder-open", "Show in folder", format!("reveal:{p}"))] }; let n = f["name"].as_str().unwrap_or(name_of(p)); l.push(sep(i("files", if yes(&f["dir"]) { "Copy folder" } else { "Copy file" }, format!("copyfile:{p}")))); l.push(i("copy", "Copy path", format!("copy:{p}"))); l.push(i("file-text", "Copy name", format!("copy:{n}"))); l };
        if let Some(m) = mention { l.push(Item { danger: true, sep: !l.is_empty(), ..i("x", if yes(&f["cite"]) { "Remove citation" } else if yes(&f["url"]) { "Remove link" } else { "Remove" }, format!("remove:{m}")) }); } l
    }
    /// What these menus do. False: it isn't one of theirs.
    pub fn menu_act(&mut self, id: &str, k: &str, v: &str) -> bool {
        match k {
            "pic" => { let own: Vec<String> = self.chats.get(id).map_or(vec![], |c| c.files.iter().map(|f| st(f, "path").to_owned()).filter(|p| picture(p)).collect()); match own.iter().position(|p| p == v) { Some(at) => self.view_pics(id, own, at, true), None => self.chat_picture(id, v) } } "copypic" => copy_picture(v.into()), "copy" => set_clip(v.into(), false), "copyfile" => crate::app::clip_file(v.into()), "micuse" => self.mic_use(id, v), "micget" => self.mic_models(None), "reveal" => reveal(v), "link" => self.chat_link(id, v), "outside" => self.act(Act::Outside(v.into()), true), "beside" => self.web_beside(id, v), "file" => self.open_file(id, v),
            "vscode" => if !tv_core::files::open_in_vscode(&json!(v)) { self.say("Could not open VS Code"); }, "copysel" => if let Some(t) = self.chat_selected(id) { set_clip(t, false); }, "cite" => self.cite_sel(id), "aside" => self.aside_sel(id), "jump" => self.chat_link(id, &format!("cite:{v}")), "thread" => self.open_thread(v), "remove" => self.chip_remove(id, v),
            "again" => self.rewind_chat(id, v), "hush" => self.hush(), "voices" => self.open_voices(None),
            "fork" => if let Some((s, i)) = v.split_once(',').and_then(|(s, i)| Some((s.parse().ok()?, i.parse().ok()?))) { let _ = self.fork_chat(id, s, i); },
            "cut" | "copyin" => { if let Some(c) = self.chats.get_mut(id) { let s = c.edit.sel(); if !s.is_empty() { set_clip(c.edit.text[s].to_owned(), false); if k == "cut" { c.edit.put(""); c.tidy(); c.news = true; } } } self.keep_draft(id); } "paste" => crate::app::paste(format!("chat:{id}"), false), "all" => if let Some(c) = self.chats.get_mut(id) { c.edit.from = 0; c.edit.cur = c.edit.text.len(); c.news = true; },
            "part" => { let mut h = self.composer_hidden(); if h.iter().any(|x| x == v) { h.retain(|x| x != v); } else { h.push(v.into()); } crate::settings::put(self, "thread.composerHidden", json!(h)); self.redraw_chat(id); }
            _ => return false,
        } true
    }
    /// A page next to the chat. More of them become tabs of the first.
    pub fn web_beside(&mut self, id: &str, url: &str) {
        let there = self.chats.get(id).and_then(|c| c.beside.clone()).and_then(|t| { let w = self.model.of_tab(id)?; w.holder(&t).map(|g| g.id.clone()).filter(|g| w.holder(id).is_none_or(|h| h.id != *g)) }); if let Some(g) = there { return self.new_web(Some(&g), url, None); }
        let mut t = Tab::new(None, crate::web::host(url)); t.set("type", json!("browser")); t.set("url", json!(url)); let new = t.id.clone(); let Some(w) = self.model.of_tab(id) else { return }; let Some(g) = w.holder(id).map(|g| g.id.clone()) else { return };
        w.active = new.clone(); w.layout = w.layout.take().map(|l| l.divide(&g, Group::of(t), true, false)); if let Some(c) = self.chats.get_mut(id) { c.beside = Some(new); } self.changed();
    }

    // ── Paste and drop ──
    pub fn chat_paste(&mut self, id: &str, t: &str) {
        if let Some(k) = id.strip_prefix("ask:") { let k = k.to_owned(); return self.ask_paste(&k, t); }
        if self.element_pasted(id, t) { return; }
        let t = t.replace("\r\n", "\n").replace('\r', "\n"); let lines = t.split('\n').count(); if t.chars().count() <= 2000 && lines <= 40 { let t = self.chats.get_mut(id).map(|c| c.pasted(&t)).unwrap_or(t); self.chat_text(id, &t); return self.keep_draft(id); }
        // A long text becomes a file, not a flood.
        let name = format!("pasted-{lines}-lines.txt"); match tv_core::threads::save_attachment(&self.thread_key(id), &json!(name), &json!({ "$b64": tv_core::util::b64(t.as_bytes()) })) { Ok(p) if p.is_string() => { if let Some(c) = self.chats.get_mut(id) { c.attach(json!({ "name": name, "path": p, "image": false, "size": t.len() })); } self.keep_draft(id); self.redraw_chat(id); self.say(&format!("Pasted {lines} lines attached")); } _ => self.chat_text(id, &t) }
    }
    /// What came with "chatfiles:": files that were copied, one a line.
    pub fn chat_files(&mut self, id: &str, t: &str) { self.chat_attach(id, t.lines().map(PathBuf::from).collect()); self.caret(); }
    /// All pictures of the chat, as they come.
    pub fn chat_pics(&self, id: &str) -> Vec<String> { let mut l: Vec<String> = vec![]; if let Some(c) = self.chats.get(id) { for (_, p, _) in &c.laid.chunks { for h in &p.hits { if let Do::Pic(s) = &h.1 { if !web(s) && !l.iter().any(|x| **x == **s) { l.push(s.to_string()); } } } } } l }
    pub fn view_pics(&mut self, id: &str, l: Vec<String>, at: usize, draft: bool) { let cwd = self.chat_cwd(id); let v = crate::viewer::Viewer::new(id, l.into_iter().map(|p| if p.starts_with("data:") { p } else { p.strip_prefix("~/").map(|r| tv_core::util::home().join(r)).unwrap_or_else(|| Path::new(&cwd).join(&p)).to_string_lossy().into_owned() }).collect(), at); self.open_sheet(Box::new(if draft { v.draft() } else { v })); }
}
pub fn reveal(p: &str) { let p = json!(p); std::thread::spawn(move || tv_core::files::reveal(&p)); }
/// The words name a file that is attached: they go in as they are, not the picture that was copied with them.
fn names_file(t: &str) -> bool { t.split(|c: char| c.is_whitespace() || "\"'`()<>[]{}|".contains(c)).any(|w| (w.starts_with(['/', '~']) || w.as_bytes().get(1) == Some(&b':') && w.contains(['/', '\\'])) && name_of(w).contains('.')) }
/// To a chat: files, a picture or a text, whichever there is.
pub fn paste_chat(id: String) {
    clip(move |c| {
        if let Some(l) = c.get().file_list().ok().filter(|l| !l.is_empty()) { return tell_paste(format!("chatfiles:{id}"), l.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n")); }
        let t = c.get_text().ok().filter(|t| !t.is_empty()).map(|t| crate::veil::unveil(&t)); if !t.as_ref().is_some_and(|t| names_file(t)) { if let Some(p) = c.get_image().ok().and_then(|i| { let dir = std::env::temp_dir().join(format!("tv-paste-{}", std::process::id())); std::fs::create_dir_all(&dir).ok()?; let p = dir.join("image.png"); image::RgbaImage::from_raw(i.width as u32, i.height as u32, i.bytes.into_owned())?.save(&p).ok()?; Some(p) }) { return tell_paste(format!("chatpic:{id}"), p.to_string_lossy().into_owned()); } }
        if let Some(t) = t { tell_paste(format!("chat:{id}"), t); }
    });
}
/// To a terminal. A copied picture goes in as one, unless the words that came with it name its file.
pub fn paste_term(id: String) {
    clip(move |c| {
        let t = c.get_text().ok().filter(|t| !t.is_empty()); if t.as_ref().is_some_and(|t| names_file(&crate::veil::unveil(t))) { return tell_paste(id, t.unwrap()); }
        let pic = c.get_image().ok().and_then(|i| { let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_millis(); let p = std::env::temp_dir().join(format!("terminalvibe-{n}.png")); image::RgbaImage::from_raw(i.width as u32, i.height as u32, i.bytes.into_owned())?.save(&p).ok()?; Some(p) });
        if let Some(p) = pic { return tell_paste(format!("termpic:{id}"), p.to_string_lossy().into_owned()); } if let Some(t) = t { tell_paste(id, t); }
    });
}
fn copy_picture(src: String) { std::thread::spawn(move || { let b = if src.starts_with("data:") { crate::pics::bytes(&src) } else { std::fs::read(&src).ok() }; let Some(p) = b.and_then(|b| crate::pics::decode(&b)) else { return crate::tell(crate::Ev::Chat(String::new(), "say", json!("Could not copy the image"))) }; clip(move |c| { let _ = c.set_image(arboard::ImageData { width: p.w as usize, height: p.h as usize, bytes: p.px.into() }); }); }); }

/// "Cite", over what is selected.
#[allow(clippy::too_many_arguments)]
pub fn cite_button(a: &App, cv: &mut Canvas, c: &Chat, id: &str, area: Rect, top: i32, t: &Theme, hits: &mut Vec<(Rect, On)>) {
    let Some((x, from, to)) = c.cite else { return }; let k = a.scale; let z = |v: f32| (v * k).round() as i32; let at = |y: i32| area.y + top + y - c.top; if at(to) < area.y + z(8.0) || at(from) > c.input.y { return; }
    let l = [("aside", "Ask in side chat"), ("cite", "Quote")].map(|(b, l)| (b, l, cv.width(l, MEDIUM, 12.5 * k) + z(24.0))); let (pad, h) = (z(3.0), z(34.0)); let w = l.iter().map(|l| l.2).sum::<i32>() + pad * 2 + z(1.0).max(1);
    // Over the middle of what is marked, and in sight while any of that is.
    let r = Rect::new((c.column.0 + x - w / 2).clamp(area.x + z(8.0), (area.x + area.w - w - z(8.0)).max(area.x + z(8.0))), (at(from) - z(8.0) - h).max(area.y + z(8.0)), w, h);
    cv.shadow(r, 14.0 * k, 20.0 * k, z(6.0), 0.3); cv.round(r, 14.0 * k, t.bg, 1.0, 4.0); cv.frame(r, 14.0 * k, k, t.border); hits.push((r, On::Btn("cites"))); let mut x = r.x + pad;
    for (i, (b, l, w)) in l.into_iter().enumerate() {
        if i > 0 { cv.fill(Rect::new(x, r.y + z(10.0), z(1.0).max(1), h - z(20.0)), t.border); x += z(1.0).max(1); }
        let q = Rect::new(x, r.y + pad, w, h - pad * 2); if a.hover == Hit::Chat(id.into(), On::Btn(b)) { cv.round(q, 11.0 * k, t.hover, 1.0, 4.0); } cv.text(x + z(12.0), r.y + z(21.4), l, MEDIUM, 12.5 * k, t.fg); hits.push((q, On::Btn(b))); x += w;
    }
}
#[cfg(test)] mod tests {
    #[test] fn words() { assert_eq!(super::finds("One one É é", "ONE"), [(0, 3), (4, 7)]); assert_eq!(super::finds("É é", "é").len(), 2); assert_eq!(super::finds("aaa", "aa"), [(0, 2)]); assert!(super::finds("a", "").is_empty()); let (s, at) = super::folded("a b\n c"); assert_eq!((s.as_str(), at), ("abc", vec![0, 2, 5])); assert!(super::names_file("see \"/tmp/a.png\"") && !super::names_file("and/or 1.5")); }
}
