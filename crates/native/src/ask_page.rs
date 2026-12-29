//! "Ask the browser": a bar at the foot of a page that takes a goal, and a small agent that works towards it in that
//! page (`tv_core::pilot`). Enter steers it while it works; Escape closes the bar, and what works goes on.
use crate::app::{App, Field, Hit};
use crate::font::{Fonts, MEDIUM, REGULAR};
use crate::hands;
use crate::flow::{self, Do, Part};
use crate::icons::icon;
use crate::pagetalk::{self, Kind, Turn};
use crate::paint::{Canvas, Rect};
use crate::theme::mix;
use crate::{tell, Ev};
use serde_json::{json, Value};
use std::rc::Rc;
use std::time::Instant;
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

/// What was asked in pages, oldest first: `at`, `text`, `agent`, and what came of it (`reply`, `bad`).
const SENT: &str = "tv-page-history"; const KEPT: usize = 200; const MOST: usize = 6000;
/// The parts of the bar the mouse knows. `TALK`: what was said, as a chat shows it.
const BODY: u8 = 0; const TEXT: u8 = 1; const SEND: u8 = 2; const TRAY: u8 = 3; const WHO: u8 = 4; const PAST: u8 = 5; const WIPE: u8 = 6; const TALK: u8 = 7; const HIDE: u8 = 8;
const ATTACH: u8 = 9; pub const MIC: u8 = 10; pub const RING: u8 = 11; const HINT: u8 = 12; /** What goes along, each: itself, and what takes it off. */ const CHIP: u8 = 20; const GONE: u8 = 100; const FILES: usize = 40;
const LINE: f32 = 21.7; const SIZE: f32 = 14.0;
#[derive(Default)] pub struct Bar { pub field: Field, pub open: bool, talk: bool, asked: String, says: String, /** The same as it was written. */ whole: String, kind: Kind, busy: bool, calls: u32, scroll: f32, /** What was sent shows, and how far up one is in it. */ past: bool, up: f32, /** What was said is put away: only the bar shows. */ hid: bool, /** One of those is in the field again: which, and what was there before. */ recall: Option<(usize, String)>, /** When what it works on was sent. */ sent: i64, /** What goes along with the question; with the one that is worked on; and questions that wait for their turn. */ pub files: Vec<Value>, given: Vec<Value>, queue: Vec<(String, Vec<Value>)>, /** Suggestions for what is being typed, and where they were closed. */ pub hints: Option<crate::hints::Hints>, pub shut: Option<(char, usize)>, /** How much of the plan is used. */ quota: Option<f64>, /** What is marked of what was said: from where to where, each a turn and a place in its words. `down`: what the mouse went down on. */ sel: Option<((usize, usize), (usize, usize))>, down: Option<Do>,
    /// The page as its agent knows it.
    target: Value }
impl Bar {
    /// Whether there is something to send.
    fn some(&self) -> bool { !self.field.text.trim().is_empty() || !self.files.is_empty() }
    fn say(&mut self, t: &str, kind: Kind) { self.says = t.replace("**", "").replace('`', "").trim().into(); self.whole = t.trim().into(); self.kind = kind; self.talk = true; self.scroll = 0.0; if !self.past { self.sel = None; } }
}
/// Where things are in it. `rows`: the lines of what is written, those in sight from `first` on. `tray`: what lies behind its upper edge.
struct Place { all: Rect, text: Rect, rows: Vec<(usize, usize)>, first: usize, send: Rect, past: Rect, /** Puts what was said away, or brings it back. */ hide: Rect, /** Who does it, and what that is called; only a logo where there is little room. */ who: Rect, name: String, effort: String, tray: Option<Rect>, /** In the tray: where what was said is seen, each turn by how far down it is, and how high all of it is. `off`: how far it is scrolled. */ list: Rect, turns: Vec<(Rc<Part>, i32)>, off: i32, tall: i32, wipe: Rect, spin: Rect, attach: Rect, mic: Rect, ring: Rect, /** What goes along: where, and where it is taken off. */ chips: Vec<(Rect, Rect)> }
/// The lines of a text as it is written, by where they begin and end in it.
fn rows(f: &mut Fonts, t: &str, size: f32, w: f32) -> Vec<(usize, usize)> {
    let mut out = vec![]; let mut from = 0; for p in t.split_inclusive('\n') {
        let end = from + p.trim_end_matches('\n').len(); let mut at = from; for word in t[from..end].split_inclusive(' ') { let s = word.as_ptr() as usize - t.as_ptr() as usize; let e = s + word.len();
            if s > at && f.line(t[at..e].trim_end(), REGULAR, size).1 > w { out.push((at, s)); at = s; }
            // A word longer than a line is cut where that ends.
            if f.line(t[at..e].trim_end(), REGULAR, size).1 > w { for (i, c) in word.char_indices() { if s + i > at && f.line(&t[at..s + i + c.len_utf8()], REGULAR, size).1 > w { out.push((at, s + i)); at = s + i; } } }
        } out.push((at, end)); from += p.len();
    } if t.is_empty() || t.ends_with('\n') { out.push((t.len(), t.len())); } out
}
/// The line a letter is on: at the seam of two, the lower one.
fn row_of(l: &[(usize, usize)], i: usize) -> usize { l.iter().rposition(|r| r.0 <= i).unwrap_or(0) }
impl App {
    pub fn pilot_field(&mut self, k: &str) -> Option<&mut Field> { self.asks.get_mut(k).map(|b| &mut b.field) }
    pub fn asks_open(&self, key: &str) -> bool { self.asks.get(key).is_some_and(|b| b.open) }
    /// The page whose bar has the keyboard.
    pub fn asking(&self) -> Option<String> { let k = self.ask_at.as_ref()?; (self.asks_open(k) && self.active().as_ref() == Some(k) && self.bar.is_none() && self.find.is_none() && self.past.is_none() && self.dialog.is_none() && self.menu.is_none() && self.sheet.is_none()).then(|| k.clone()) }
    fn ask_place(&self, key: &str, r: Rect, f: &mut Fonts) -> Option<Place> {
        let b = self.asks.get(key).filter(|b| b.open)?; let k = self.scale; let z = |v: f32| (v * k).round() as i32; let w = z(600.0).min(r.w - z(24.0)); if w < z(120.0) { return None; } let one = z(1.0).max(1);
        // As high as what is written, six lines at most.
        let mic_id = format!("ask:{key}"); let mic = self.mic_on(&mic_id); let streaming = mic == 2 && self.mic_streams(&mic_id); let wave_w = if streaming && w - z(26.0) > z(160.0) { z(76.0) } else { 0 };
        let rows = rows(f, &b.field.text, SIZE * k, (w - z(26.0) - wave_w) as f32); let most = 6.min(((r.h as f32 / k * 0.35) / LINE) as usize).max(1); let shown = rows.len().min(most); let first = (row_of(&rows, b.field.cur.min(b.field.text.len())) + 1).saturating_sub(shown).min(rows.len() - shown);
        let high = z(shown as f32 * LINE).max(if mic == 2 { z(34.0) } else { 0 });
        // What goes along, in rows over the words.
        let mut chips = vec![]; let (mut cx, mut cy) = (0, 0); for t in self.ask_chips(b) { let n = (f.line(&t.0, REGULAR, 12.0 * k).1.ceil() as i32).min(z(150.0)) + z(54.0); let n = n.min(w - z(20.0)); if cx > 0 && cx + n > w - z(20.0) { cx = 0; cy += z(32.0); } chips.push((cx, cy, n)); cx += n + z(6.0); } let above = if chips.is_empty() { 0 } else { cy + z(36.0) };
        let ch = 2 * one + z(10.0) + above + high + z(6.0) + z(28.0) + z(6.0); let all = Rect::new(r.x + (r.w - w) / 2, r.y + r.h - z(14.0) - ch, w, ch); let text = Rect::new(all.x + one + z(12.0), all.y + one + z(10.0) + above, w - z(26.0) - wave_w, high); let chips: Vec<(Rect, Rect)> = chips.into_iter().map(|(x, y, n)| { let r = Rect::new(all.x + z(10.0) + x, all.y + z(9.0) + y, n, z(28.0)); (r, Rect::new(r.x + r.w - z(23.0), r.y + z(4.0), z(20.0), z(20.0))) }).collect();
        let y = all.y + ch - one - z(6.0) - z(28.0); let send = Rect::new(all.x + w - one - z(6.0) - z(28.0), y, z(28.0), z(28.0)); let attach = Rect::new(all.x + z(7.0), y, z(28.0), z(28.0)); let past = Rect { x: attach.x + z(30.0), ..attach }; let mic = if w < z(280.0) { Rect { x: send.x, w: 0, ..send } } else { Rect { x: send.x - z(32.0), ..send } }; let hide = if b.past || b.talk { Rect { x: past.x + z(30.0), ..past } } else { Rect::default() }; let left = past.x.max(hide.x) + past.w;
        let by = self.pick_of(crate::picker::PAGES); let mut name = self.agents.model_name(&by, true); let mut effort = self.agents.effort_of(&by.harness, &by.model, &by.effort); if w < z(300.0) { name.clear(); } if w < z(400.0) { effort.clear(); }
        let mut wide = |t: &str, w: usize| if t.is_empty() { 0 } else { z(7.0) + f.line(t, w, 13.0 * k).1.ceil() as i32 }; let n = (z(33.0) + wide(&name, MEDIUM) + wide(&effort, REGULAR)).min(mic.x - left - z(8.0)); let who = Rect::new(mic.x - z(4.0) - n, y, n, z(28.0)); let ring = if b.quota.is_some() && who.x - left > z(68.0) { Rect::new(who.x - z(60.0), y, z(56.0), z(28.0)) } else { Rect::default() };
        let mut p = Place { all, text, rows, first, send, past, hide, who, name, effort, tray: None, list: Rect::default(), turns: vec![], off: 0, tall: 0, wipe: Rect::default(), spin: Rect::default(), attach, mic, ring, chips };
        let tw = w - z(36.0); let room = all.y - r.y - z(12.0); let tray = |h: i32| Rect::new(all.x + (w - tw) / 2, all.y - h, tw, h);
        if let Some(h) = b.hints.as_ref().filter(|h| h.has() || !h.quiet()) { p.tray = Some(tray(h.high(k, all.y, r.y, r.h))); return Some(p); }
        if b.hid { return Some(p); }
        // What was said: all of it, or the last answer alone.
        let ground = self.talk_ground(); let mut talk = self.talk.borrow_mut(); let side = z(16.0); let mut lay = |x: &Turn| talk.part(x, f, &ground, k, tw - 2 * side); let live = b.busy && b.kind == Kind::Live;
        let of = |id: &str| (self.agents.bin(id).to_owned(), self.agents.ink(id, self.theme.fg), self.agents.name(id).to_owned());
        if b.past {
            let gap = z(14.0); let mut y = z(2.0); for s in &self.sent {
                let w = |k: &str| s[k].as_str().unwrap_or(""); let at = s["at"].as_i64().unwrap_or(0); let (bin, ink, name) = of(w("agent")); let now = live && at == b.sent; let on = self.asks.values().find(|b| b.busy && b.sent == at);
                let kind = if on.is_some() { Kind::Live } else if s["steered"] == true || w("reply") == "Sent while it was working" { Kind::None } else if s["bad"] == true { Kind::Bad } else { Kind::Plain };
                let mut asked = w("text").to_owned(); let names: Vec<&str> = s["files"].as_array().into_iter().flatten().filter_map(|f| f["name"].as_str()).collect(); if !names.is_empty() { asked += &format!("\nWith {}", names.join(", ")); }
                let part = lay(&Turn { at, text: &asked, bin: &bin, ink, name: &name, say: on.map_or(w("reply"), |b| &b.says), kind, shut: s["shut"] == true }); if now { p.spin.y = y + part.h; } let h = part.h; p.turns.push((part, y)); y += h + gap;
            }
            let n = p.turns.len(); p.tall = if n > 0 { y - gap + z(8.0) } else { z(44.0) }; let head = z(34.0); let t = tray((head + p.tall).min(z(420.0)).min(room).max(z(84.0))); p.list = Rect::new(t.x + side, t.y + head, tw - 2 * side, t.h - head); p.off = (p.tall - p.list.h).max(0); p.off -= z(b.up).min(p.off);
            p.wipe = if n > 0 { let n = f.line("Clear", REGULAR, 12.0 * k).1.ceil() as i32 + z(16.0); Rect::new(t.x + tw - z(9.0) - n, t.y + z(5.0), n, z(24.0)) } else { Rect::default() }; p.tray = Some(t);
        } else if b.talk {
            let s = self.sent.iter().rfind(|s| b.sent != 0 && s["at"] == b.sent); let (bin, ink, name) = of(s.and_then(|s| s["agent"].as_str()).unwrap_or(&by.harness)); let part = lay(&Turn { at: if s.is_some() { b.sent } else { 0 }, text: "", bin: &bin, ink, name: &name, say: if live { &b.says } else { &b.whole }, kind: b.kind, shut: s.is_some_and(|s| s["shut"] == true) });
            p.tall = part.h + z(5.0) + if part.h > z(pagetalk::ROW) { z(5.0) } else { 0 }; if live { p.spin.y = part.h; } p.turns.push((part, 0)); let t = tray((z(5.0) + p.tall).min(z(260.0)).min(room).max(z(38.0))); p.list = Rect::new(t.x + side, t.y + z(5.0), tw - 2 * side, t.h - z(5.0)); p.off = z(b.scroll).min((p.tall - p.list.h).max(0)); p.tray = Some(t);
        }
        // The circle that turns, in the last row of what is worked on.
        if p.spin.y > 0 { p.spin = Rect::new(p.list.x, p.list.y - p.off + p.spin.y - z(pagetalk::ROW) + z(7.0), z(14.0), z(14.0)); } Some(p)
    }
    /// The theme as the tray has it: it stands out from the page.
    fn talk_ground(&self) -> crate::theme::Theme { let mut t = self.theme.clone(); t.bg = t.surface; t }
    /// The button in the toolbar, or its key: open the bar, or close it when it is there.
    pub fn ask_page(&mut self, key: &str) -> bool {
        if self.web.page(key).is_none() || key.ends_with("#tools") { return false; }
        if self.asking().as_deref() == Some(key) { self.pilot_shut(key); return true; }
        if self.bar.is_some() { self.bar = None; } self.past = None; self.focus(key); self.ask_at = Some(key.into()); let b = self.asks.entry(key.into()).or_default(); b.open = true; b.past = false; if !b.talk { b.hid = false; } b.field.all = !b.field.text.is_empty(); b.field.cur = b.field.text.len(); self.web.focus(None); self.caret(); self.all = true;
        self.know_agents(); if self.sent.is_empty() { self.sent = tv_core::store::json(SENT).and_then(|v| v.as_array().cloned()).unwrap_or_default(); }
        // Up and running before the question is written.
        self.pilot(key, "warm", String::new(), vec![]); true
    }
    /// The page in front of the user: a browser tab's, or the one beside a chat.
    pub fn ask_here(&mut self) -> bool {
        let Some(a) = self.active() else { return false }; if self.tab(&a).is_some_and(|t| t.web()) { return self.ask_page(&a); }
        let Some(h) = self.owner() else { return false }; if !self.beside.get(&h).is_some_and(|b| b.open) { return false; } let l = self.pages_beside(&h); match l.into_iter().find(|p| p.1) { Some((k, _)) => self.ask_page(&k), None => false }
    }
    pub fn pilot_shut(&mut self, key: &str) { if let Some(b) = self.asks.get_mut(key) { b.open = false; b.past = false; b.sel = None; } self.ask_at = None; self.web_at = key.into(); self.all = true; }
    fn pilot(&mut self, key: &str, op: &'static str, text: String, files: Vec<Value>) {
        let key = key.to_owned(); let who = self.pick_of(crate::picker::PAGES); let tier = self.agents.turn_options(&who)["serviceTier"].clone(); let who = json!({ "harness": who.harness, "model": who.model, "effort": who.effort, "tier": tier });
        let mut target = if op == "close" || op == "stop" { self.asks.get(&key).map_or(Value::Null, |b| b.target.clone()) } else { match self.host_of(&key) { Some(h) => json!({ "paneId": h, "tabId": hands::tab_id(&key, "") }), None => json!({ "paneId": key }) } }; if let Some(b) = self.asks.get_mut(&key) { b.target = target.clone(); } target["agent"] = who; target["files"] = files.into();
        std::thread::spawn(move || { let r = tv_core::pilot::command(op, &target, &text).unwrap_or_else(|e| json!({ "ok": false, "report": e })); if op == "say" || op == "warm" { tell(Ev::Pilot(json!([Value::Null, { "page": key, "op": op, "r": r }]))); } });
    }
    /// `wait`: while it works, after that and not into it.
    pub fn ask_run(&mut self, key: &str, wait: bool) {
        if self.mic_on(&format!("ask:{key}")) > 1 { return self.mic_then(crate::dictate::Then::Send); }
        let Some(b) = self.asks.get_mut(key) else { return }; let t = b.field.text.trim().to_owned(); self.all = true;
        if t.is_empty() && b.files.is_empty() { if b.busy { self.pilot(key, "stop", String::new(), vec![]); } else if !b.queue.is_empty() { let (t, l) = b.queue.remove(0); self.ask_send(key, t, l); } return; }
        let files = std::mem::take(&mut b.files); b.field = Field::default(); (b.hints, b.shut, b.recall) = (None, None, None); let t = if t.is_empty() { "Use what is attached.".into() } else { t }; if wait && b.busy { b.queue.push((t, files)); return self.caret(); } self.ask_send(key, t, files);
    }
    fn ask_send(&mut self, key: &str, t: String, files: Vec<Value>) {
        let Some(b) = self.asks.get_mut(key) else { return }; b.asked = t.clone(); if !b.busy { b.given.clear(); } b.given.extend(files.iter().filter(|f| f["skill"] != true && f["dir"] != true).cloned()); (b.past, b.hid, b.recall) = (false, false, None); let was = b.busy; let at = crate::chat::now(); let old = std::mem::replace(&mut b.sent, at); b.say(if was { "Changing course" } else { "Looking at the page" }, Kind::Live); b.busy = true; b.calls += 1; self.all = true;
        if was { if let Some(s) = self.sent.iter_mut().rfind(|s| s["at"] == old) { s["steered"] = true.into(); } } let by = self.pick_of(crate::picker::PAGES).harness; let mut s = json!({ "at": at, "text": t, "agent": by }); if !files.is_empty() { s["files"] = files.clone().into(); } self.sent.push(s); let n = self.sent.len().saturating_sub(KEPT); self.sent.drain(..n); self.keep_sent(); let l: Vec<i64> = self.sent.iter().filter_map(|s| s["at"].as_i64()).collect(); self.talk.borrow_mut().keep(|at| l.contains(&at));
        self.offer(key); self.hand_back(key); self.hold_page(key); self.pilot(key, "say", t, files);
    }
    // ── What goes along ──
    /// The page's engine may take what was attached, as long as an agent works in it.
    fn offer(&mut self, key: &str) { let Some(b) = self.asks.get(key) else { return }; let l: Vec<Value> = if b.busy { b.given.iter().map(|f| f["path"].clone()).collect() } else { vec![] }; self.web.say(key, "offer", json!({ "files": l })); }
    /// The names of what goes along, and what waits: `true`.
    fn ask_chips(&self, b: &Bar) -> Vec<(String, bool)> { b.files.iter().map(|f| (f["name"].as_str().unwrap_or("").to_owned(), false)).chain(b.queue.iter().map(|q| (q.0.replace('\n', " "), true))).take(FILES).collect() }
    pub fn ask_attach(&mut self, key: &str, paths: Vec<std::path::PathBuf>) {
        if !self.asks_open(key) { return; } let mut full = false;
        for p in paths {
            let name = p.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()); let dir = p.is_dir(); let image = !dir && crate::md::is_image(&name) && !name.to_lowercase().ends_with(".svg"); let mut f = json!({ "name": name, "path": p.to_string_lossy(), "image": image, "dir": dir });
            // A picture is kept: one that was pasted is gone soon.
            if image { if let Ok(q) = std::fs::read(&p).map_err(|e| e.to_string()).and_then(|b| tv_core::threads::save_attachment("browser-ask", &json!(name), &json!({ "$b64": tv_core::util::b64(&b) }))) { if q.is_string() { f["path"] = q; } } }
            if let Some(b) = self.asks.get_mut(key) { if b.files.len() >= 20 { full = true; } else if !b.files.iter().any(|x| x["path"] == f["path"]) { b.files.push(f); } }
        }
        if full { self.say("20 files at most go along"); } self.focus(key); self.ask_at = Some(key.into()); self.web.focus(None); self.caret(); self.all = true;
    }
    pub fn ask_paste(&mut self, key: &str, t: &str) {
        let t: String = t.replace("\r\n", "\n").replace('\r', "\n").chars().filter(|c| !c.is_control() || *c == '\n').collect(); let lines = t.split('\n').count(); if t.chars().count() <= 2000 && lines <= 40 { return self.pilot_text(key, &t); }
        let name = format!("pasted-{lines}-lines.txt"); match tv_core::threads::save_attachment("browser-ask", &json!(name), &json!({ "$b64": tv_core::util::b64(t.as_bytes()) })) { Ok(p) if p.is_string() => { if let Some(b) = self.asks.get_mut(key) { b.files.push(json!({ "name": name, "path": p })); } self.all = true; } _ => self.pilot_text(key, &t) }
    }
    /// The page asks for files while an agent works in it: those that were attached, of the kinds it takes.
    pub fn ask_gives(&mut self, key: &str, v: &Value) -> Option<Vec<String>> {
        let b = self.asks.get_mut(key).filter(|b| b.busy && v["folder"] != true)?; let kinds: Vec<String> = v["kinds"].as_array().into_iter().flatten().filter_map(|k| k.as_str().map(str::to_lowercase)).collect();
        let fits = |f: &Value| kinds.is_empty() || f["path"].as_str().and_then(|p| p.rsplit_once('.')).is_some_and(|e| kinds.contains(&e.1.to_lowercase())); let l: Vec<usize> = (0..b.given.len()).filter(|i| fits(&b.given[*i])).collect(); let path = |f: &Value| f["path"].as_str().map(str::to_owned);
        // One at a time: the next field gets the next one.
        if v["many"] == true { let l: Vec<String> = l.iter().filter_map(|i| path(&b.given[*i])).collect(); return (!l.is_empty()).then_some(l); } let f = b.given.remove(*l.first()?); let p = path(&f); b.given.push(f); p.map(|p| vec![p])
    }
    fn ask_chip(&mut self, cv: &mut Canvas, key: &str, i: usize, r: Rect, x: Rect) {
        let Some(b) = self.asks.get(key) else { return }; let Some((name, waits)) = self.ask_chips(b).into_iter().nth(i) else { return }; let f = b.files.get(i).cloned().unwrap_or_default(); let t = self.theme.clone(); let k = self.scale; let z = |v: f32| (v * k).round() as i32; let hot = |n: u8| self.hover == Hit::Pilot(key.into(), n + i as u8); let ground = if hot(CHIP) || hot(GONE) { t.hover } else { mix(t.surface, t.fg, 0.05) };
        cv.round(r, 10.0 * k, ground, 1.0, 4.0); cv.frame(r, 10.0 * k, k, t.border); let gone = hot(GONE); let n = z(20.0); let q = Rect::new(r.x + z(4.0), r.y + z(4.0), n, n);
        let pic = f["image"] == true && self.pics.get(&json!({ "file": f["path"] }), n, n).map(|p| cv.picture(q, p, 6.0 * k, 4.0, 1.0)).is_some();
        if !pic { let (ic, c) = if waits { ("clock", t.muted) } else if f["skill"] == true { ("lightning", t.palette[3]) } else { flow::file_icon(if f["dir"] == true { "x/" } else { &name }, crate::theme::dark(t.bg)) }; cv.icon(q.x as f32 + 10.0 * k, q.y as f32 + 10.0 * k, icon(ic), 14.0 * k, c, false); }
        cv.fit(r.x + z(29.0), r.y + z(18.2), r.w - z(54.0), &name, REGULAR, 12.0 * k, if waits { t.muted } else { t.fg }); if gone { cv.round(x, 7.0 * k, mix(t.surface, t.fg, 0.14), 1.0, 4.0); } cv.icon(x.x as f32 + 10.0 * k, x.y as f32 + 10.0 * k, icon("x"), 11.0 * k, if gone { t.fg } else { t.muted }, false);
    }
    pub fn ask_tips(&self, key: &str, n: u8) -> Option<String> {
        let b = self.asks.get(key)?; let l = b.files.len(); Some(match n {
            ATTACH => "Attach files (or drop / paste them)".into(), MIC => match self.mic_on(&format!("ask:{key}")) { 1 => "Starting dictation\u{2026}".into(), 2 => self.with_key("Stop dictation", "dictation"), _ => format!("{} \u{b7} right-click to change model", self.with_key("Dictate", "dictation")) },
            RING => { let q = b.quota?; format!("Plan: {}%{}", self.shown_use(q).round(), if self.remaining() { " left" } else { " used" }) }
            GONE.. => if ((n - GONE) as usize) < l { "Remove" } else { "Don't ask this" }.into(), CHIP.. => { let i = (n - CHIP) as usize; if i < l { b.files[i]["path"].as_str()?.into() } else { format!("Asked next: {}", b.queue.get(i - l)?.0.chars().take(300).collect::<String>()) } }
            _ => return None })
    }
    /// Whether a click there does something.
    pub fn ask_acts(&self, key: &str, n: u8) -> bool { let Some(b) = self.asks.get(key) else { return false }; match n { HINT => { let (x, y) = self.pointer(); b.hints.as_ref().is_some_and(|h| h.row_at(x, y, self.scale).is_some()) } CHIP..GONE => b.files.get((n - CHIP) as usize).is_none_or(|f| f["image"] == true), _ => true } }
    /// The waves of a voice move: that part of the page is painted again.
    pub fn ask_news(&mut self, key: &str) { let (Some(r), Some(p)) = (self.page_rect(key), self.place_of(key)) else { return }; let s = p.text.inset(-2); let n = Rect { x: s.x - r.x, y: s.y - r.y, ..s }; if let Some(g) = self.web.pages.get_mut(key).filter(|g| !g.news.contains(&n)) { g.news.push(n); } }
    fn keep_sent(&self) { tv_core::store::set_json(SENT, &Value::Array(self.sent.clone())); }
    /// What came of something that was sent.
    fn answered(&mut self, at: i64, t: &str, bad: bool) { if let Some(s) = self.sent.iter_mut().rfind(|s| s["at"] == at) { let cut = t.chars().count() > MOST; s["reply"] = if cut { t.chars().take(MOST).chain(['…']).collect::<String>() } else { t.to_owned() }.into(); if bad { s["bad"] = true.into(); } self.keep_sent(); } }
    /// The list is emptied, but for what is being worked on.
    pub fn unsent(&mut self, sure: bool) {
        if !sure { return self.warn("Clear history?", "What you asked the browser is deleted from this list. Pages and their logins stay.".into(), "Clear", crate::app::Act::Unsent); }
        let live: Vec<i64> = self.asks.values().filter(|b| b.busy).map(|b| b.sent).collect(); self.sent.retain(|s| s["at"].as_i64().is_some_and(|t| live.contains(&t))); for b in self.asks.values_mut() { b.recall = None; b.up = 0.0; b.sel = None; if !b.busy { b.talk = false; } } self.keep_sent(); self.all = true;
    }
    /// The phone asks, or stops it (nothing to say). What it answers is told by `pilot_told`.
    pub fn pilot_ask(&mut self, key: &str, t: &str) -> bool { if !self.asks_open(key) && !self.ask_page(key) { return false; } if let Some(b) = self.asks.get_mut(key) { b.field = Field { text: t.into(), cur: t.len(), ..Default::default() }; } self.ask_run(key, false); true }
    pub fn pilot_told(&self, key: &str) -> Value { self.asks.get(key).map_or(Value::Null, |b| json!({ "open": b.open, "busy": b.busy, "asked": b.asked, "says": b.says, "by": self.agents.model_name(&self.pick_of(crate::picker::PAGES), true), "agent": self.pick_of(crate::picker::PAGES).harness, "bad": b.kind == Kind::Bad })) }
    /// Its answer, or what it does meanwhile.
    pub fn pilot_said(&mut self, v: &Value) {
        let (to, e) = (&v[0], &v[1]); if to.is_null() {
            let r = &e["r"]; let Some(b) = e["page"].as_str().and_then(|k| self.asks.get_mut(k)) else { return }; let report = r["report"].as_str().unwrap_or("").to_owned();
            if e["op"] == "warm" { if r["ok"] == false && !b.busy { b.sent = 0; b.say(&report, Kind::Bad); self.all = true; } return; }
            b.calls = b.calls.saturating_sub(1); b.busy = b.calls > 0; self.all = true; if b.busy || r["steered"] == true { return; } let mut gone = !b.given.is_empty(); b.given.clear();
            let (stopped, taken) = (r["stopped"] == true, r["takeover"] == true); b.say(if stopped { "Stopped" } else if taken { "You have control. Ask again when I should go on." } else if report.is_empty() { "Done" } else { &report }, if r["ok"] == true || stopped || taken { Kind::Plain } else { Kind::Bad }); let (at, t, bad, shut) = (b.sent, b.whole.clone(), b.kind == Kind::Bad, !b.open); self.answered(at, &t, bad); if std::mem::take(&mut gone) { self.offer(e["page"].as_str().unwrap_or("")); } if shut && !stopped && !taken { self.say(if bad { "The browser agent couldn't finish" } else { "The browser agent is done" }); }
            // What waited goes next, unless the person stopped it.
            if !stopped && !taken { if let Some((t, l)) = e["page"].as_str().and_then(|k| self.asks.get_mut(k)).filter(|b| !b.queue.is_empty()).map(|b| b.queue.remove(0)) { let k = e["page"].as_str().unwrap_or("").to_owned(); self.ask_send(&k, t, l); } } return;
        }
        let pane = to["paneId"].as_str().unwrap_or("").to_owned(); let key = match to["tabId"].as_str().filter(|t| !t.is_empty()) { Some(t) => self.pages_beside(&pane).into_iter().find(|p| hands::tab_id(&p.0, "") == t).map(|p| p.0), None => Some(pane) };
        if let (Some(b), Some(t)) = (key.and_then(|k| self.asks.get_mut(&k)), e["text"].as_str().filter(|t| !t.is_empty())) { if b.busy { b.say(t, Kind::Live); self.all = true; } }
    }
    /// The page is gone.
    pub fn ask_gone(&mut self, key: &str) { if self.asks.contains_key(key) { self.pilot(key, "close", String::new(), vec![]); self.asks.remove(key); } if self.ask_at.as_deref() == Some(key) { self.ask_at = None; } }

    // ── Keyboard and mouse ──
    pub fn pilot_text(&mut self, key: &str, t: &str) { if let Some(b) = self.asks.get_mut(key) { b.field.put(t); b.recall = None; self.caret(); self.all = true; } self.ask_hint(key); }
    pub fn pilot_keys(&mut self, key: &str, e: &KeyEvent) {
        use NamedKey::*; let m = self.mods; let plain = !m.control_key() && !m.alt_key() && !m.super_key(); if self.mic_on(&format!("ask:{key}")) > 1 && matches!(e.logical_key, Key::Named(Escape)) { return self.mic_stop(true); } let Some(b) = self.asks.get_mut(key) else { return };
        // The list of suggestions has some of them first.
        if let (Some(h), false) = (b.hints.as_mut(), m.shift_key()) { match &e.logical_key { Key::Named(Escape) => { b.shut = Some(h.spot()); b.hints = None; self.all = true; return; } Key::Named(n @ (ArrowDown | ArrowUp)) if h.has() => { h.step(*n == ArrowDown); self.all = true; return; } Key::Named(Enter | Tab) if h.has() && !m.control_key() => return self.ask_take(key, None), _ => {} } }
        match &e.logical_key {
            Key::Named(Escape) => self.pilot_shut(key),
            Key::Character(c) if m.control_key() && c.eq_ignore_ascii_case("v") => crate::chatmenu::paste_chat(format!("ask:{key}")),
            Key::Named(Backspace) if b.field.text.is_empty() && !b.files.is_empty() && !e.repeat => { b.files.pop(); self.all = true; }
            Key::Character(c) if m.control_key() && c.eq_ignore_ascii_case("c") && b.field.span().is_none() && b.sel.is_some_and(|s| s.0 != s.1) => if let Some(t) = self.pilot_marked(key) { crate::app::set_clip(t, false); },
            Key::Named(Enter) if m.shift_key() => self.pilot_text(key, "\n"), Key::Named(Enter) => if !e.repeat { self.ask_run(key, m.control_key()); },
            Key::Named(n @ (ArrowUp | ArrowDown | Home | End)) if plain => self.pilot_moves(key, *n, m.shift_key()),
            _ => { let was = b.field.text.len(); b.field.key(e, m); if b.field.text.len() != was { b.recall = None; } self.caret(); self.all = true; self.ask_hint(key); }
        }
    }
    /// From line to line; from the first one up, to what was sent before.
    fn pilot_moves(&mut self, key: &str, to: NamedKey, shift: bool) {
        let Some(r) = self.page_rect(key) else { return }; let mut f = std::mem::replace(&mut self.fonts, Fonts::none()); let p = self.ask_place(key, r, &mut f); let size = SIZE * self.scale; let sent: Vec<String> = self.sent.iter().map(|s| s["text"].as_str().unwrap_or("").to_owned()).collect();
        if let (Some(p), Some(b)) = (p, self.asks.get_mut(key)) {
            let cur = b.field.cur.min(b.field.text.len()); let i = row_of(&p.rows, cur); let up = to == NamedKey::ArrowUp; let past = !shift && b.field.span().is_none() && if up { i == 0 && (cur == 0 || b.recall.is_some()) } else { b.recall.is_some() && i + 1 == p.rows.len() };
            if past && matches!(to, NamedKey::ArrowUp | NamedKey::ArrowDown) {
                let (at, draft) = b.recall.clone().unwrap_or((sent.len(), b.field.text.clone())); if up && at > 0 { b.field = Field::new(sent[at - 1].as_str(), false); b.recall = Some((at - 1, draft)); } else if !up && at + 1 < sent.len() { b.field = Field::new(sent[at + 1].as_str(), false); b.recall = Some((at + 1, draft)); } else if !up { b.field = Field::new(draft, false); b.recall = None; }
            } else {
                let x = f.line(&b.field.text[p.rows[i].0..cur], REGULAR, size).1; let at = match to { NamedKey::Home => p.rows[i].0, NamedKey::End => tail(&b.field.text, &p.rows, i), NamedKey::ArrowUp if i == 0 => 0, NamedKey::ArrowDown if i + 1 == p.rows.len() => b.field.text.len(), _ => letter(&mut f, &b.field.text, &p.rows, if up { i - 1 } else { i + 1 }, x, size) }; b.field.go(at, shift);
            }
        } self.fonts = f; self.caret(); self.all = true;
    }
    /// Which letter of what is written is there.
    pub fn pilot_letter(&mut self, key: &str, x: i32, y: i32) -> usize {
        let Some(r) = self.page_rect(key) else { return 0 }; let mut f = std::mem::replace(&mut self.fonts, Fonts::none()); let k = self.scale; let i = self.ask_place(key, r, &mut f).map_or(0, |p| { let i = (p.first as f32 + ((y - p.text.y) as f32 / (LINE * k)).floor()).clamp(0.0, p.rows.len() as f32 - 1.0) as usize; letter(&mut f, &self.asks[key].field.text, &p.rows, i, (x - p.text.x) as f32, SIZE * k) }); self.fonts = f; i
    }
    /// 1 is the field, 2 the button.
    pub fn pilot_click(&mut self, key: &str, n: u8, times: u8) {
        self.focus(key); if self.asks_open(key) { self.ask_at = Some(key.into()); self.web.focus(None); self.caret(); self.all = true; } if n == SEND { return self.ask_run(key, false); }
        match n {
            ATTACH => return crate::files::choose(crate::ask::File::Attach(format!("ask:{key}"))), MIC => return self.mic(&format!("ask:{key}")), RING => { let c = crate::usage::Card::new(self, crate::picker::PAGES, "ring"); return self.open_sheet(Box::new(c)); }
            HINT => { let (x, y) = self.pointer(); let i = self.asks.get(key).and_then(|b| b.hints.as_ref()?.row_at(x, y, self.scale)); if i.is_some() { self.ask_take(key, i); } return; }
            GONE.. => { let i = (n - GONE) as usize; if let Some(b) = self.asks.get_mut(key) { let l = b.files.len(); if i < l { b.files.remove(i); } else if i - l < b.queue.len() { b.queue.remove(i - l); } } self.all = true; return; }
            CHIP.. => { let i = (n - CHIP) as usize; let Some(b) = self.asks.get_mut(key) else { return }; let l = b.files.len(); if let Some(f) = b.files.get(i) { if f["image"] == true { let p = f["path"].as_str().unwrap_or("").to_owned(); self.view_pics(crate::picker::PAGES, vec![p], 0, false); } } else if i - l < b.queue.len() && b.field.text.is_empty() && b.files.is_empty() { let (t, f) = b.queue.remove(i - l); b.field = Field::new(t, false); b.files = f; self.caret(); } return; }
            _ => {}
        }
        if n == PAST { if let Some(b) = self.asks.get_mut(key) { b.past = !b.past || b.hid; (b.hid, b.up, b.sel) = (false, 0.0, None); } }
        if n == HIDE { if let Some(b) = self.asks.get_mut(key) { b.hid = !b.hid; b.sel = None; } } if n == WIPE { return self.unsent(false); }
        if n == TALK { return self.talk_press(key, times); }
        if n == WHO { let p = crate::picker::Picker::new(self, crate::picker::PAGES); return self.open_sheet(Box::new(p)); }
    }
    pub fn pilot_wheel(&mut self, key: &str, dx: i32, dy: i32) {
        let k = self.scale; if self.hover == Hit::Pilot(key.into(), HINT) { if let Some(h) = self.asks.get_mut(key).and_then(|b| b.hints.as_mut()) { h.roll(dy); self.all = true; } return; } let Some(p) = self.place_of(key) else { return };
        if self.hover == Hit::Pilot(key.into(), TALK) { if let Some((i, x, y)) = self.talk_at(&p) { if flow::scroll(&p.turns[i].0, x, y, -dx, -dy, &mut self.talk.borrow_mut().slid) { self.all = true; return; } } }
        let Some(b) = self.asks.get_mut(key) else { return }; let most = (p.tall - p.list.h).max(0); let to = (p.off - dy).clamp(0, most); if to != p.off { if b.past { b.up = (most - to) as f32 / k; } else { b.scroll = to as f32 / k; } self.all = true; }
    }
    fn place_of(&mut self, key: &str) -> Option<Place> { let r = self.page_rect(key)?; let mut f = std::mem::replace(&mut self.fonts, Fonts::none()); let p = self.ask_place(key, r, &mut f); self.fonts = f; p }

    // ── What was said, under the mouse ──
    /// The turn the mouse is at, and where in it.
    fn talk_at(&self, p: &Place) -> Option<(usize, i32, i32)> { let (x, y) = self.pointer(); let y = y.clamp(p.list.y, p.list.y + p.list.h - 1) - p.list.y + p.off; let i = p.turns.iter().rposition(|t| y >= t.1).unwrap_or(0); Some((i, x - p.list.x, y - p.turns.get(i)?.1)) }
    fn talk_do(&self, p: &Place) -> Option<Do> { let (i, x, y) = self.talk_at(p)?; flow::hit(&p.turns[i].0, x, y, &self.talk.borrow().slid, &|p| &p.hits).cloned() }
    fn talk_place(&mut self, p: &Place) -> Option<(usize, usize)> { let (i, x, y) = self.talk_at(p)?; Some((i, flow::place(&p.turns[i].0, &mut self.fonts, x, y, &self.talk.borrow().slid))) }
    /// The mouse is somewhere else in it: whether that looks different, and what is explained there.
    pub fn talk_over(&mut self, key: &str) -> Option<(Rect, String)> {
        let p = self.place_of(key)?; self.talk.borrow_mut().cursor = Default::default(); let (i, x, y) = self.talk_at(&p)?; let part = p.turns[i].0.clone(); let mut talk = self.talk.borrow_mut(); let z = flow::zones(&part, x, y, &talk.slid).wrapping_add(i as u64 * 7919); if z != talk.zone { talk.zone = z; self.all = true; }
        use winit::window::CursorIcon as I; talk.cursor = if flow::hit(&part, x, y, &talk.slid, &|p| &p.hits).is_some() { I::Pointer } else if flow::words_at(&part, &mut self.fonts, x, y, &talk.slid) { I::Text } else { I::Default };
        let (r, t) = flow::hint(&part, x, y, &talk.slid)?; let (mx, my) = self.pointer(); Some((Rect { x: r.x + mx - x, y: r.y + my - y, ..r }.cut(&p.list), t))
    }
    pub fn talk_cursor(&self) -> winit::window::CursorIcon { self.talk.borrow().cursor }
    /// Words are marked by the mouse; twice marks a word, three times a line.
    fn talk_press(&mut self, key: &str, times: u8) {
        let Some(p) = self.place_of(key) else { return }; let on = self.talk_do(&p); let at = self.talk_place(&p); let Some(b) = self.asks.get_mut(key) else { return }; b.down = on; b.sel = at.map(|a| (a, a));
        if let (true, Some((i, at))) = (times > 1 && b.down.is_none(), at) { let t = &p.turns[i].0.text; let at = at.min(t.len()); let w = |c: char| if times > 2 { c != '\n' } else { c.is_alphanumeric() || c == '_' }; let from = t[..at].rfind(|c| !w(c)).map_or(0, |i| i + t[i..].chars().next().map_or(0, char::len_utf8)); let to = t[at..].find(|c| !w(c)).map_or(t.len(), |n| at + n); b.sel = Some(((i, from), (i, to))); }
        self.all = true; self.drag = Some(crate::app::Drag::Talk(key.into(), times > 1));
    }
    pub fn talk_drag(&mut self, key: &str) -> bool {
        let (x, y) = self.pointer(); let m = self.clicked(); if (x - m.0).abs() + (y - m.1).abs() <= 4 { return false; } let Some(p) = self.place_of(key) else { return true }; let to = self.talk_place(&p); let Some(b) = self.asks.get_mut(key) else { return true }; if let (Some(s), Some(to)) = (&mut b.sel, to) { s.1 = to; }
        // Past an edge the rest comes along.
        let by = if y < p.list.y { 1 } else if y >= p.list.y + p.list.h { -1 } else { 0 } * self.z(12.0); self.all = true; if by != 0 { self.pilot_wheel(key, 0, by); } true
    }
    pub fn talk_drop(&mut self, key: &str, moved: bool) {
        let Some(b) = self.asks.get_mut(key) else { return }; let on = b.down.take(); if moved { return; } b.sel = None; self.all = true; let Some(on) = on else { return };
        match on {
            Do::Fold(k) => match pagetalk::folds(&k) { Some(at) => self.talk_fold(key, at), None => { let mut t = self.talk.borrow_mut(); if !t.open.remove(&k) { t.open.insert(k); } } },
            Do::Copy(t) => { crate::app::set_clip(t.to_string(), false); self.say("Copied"); }
            Do::Act("again", at) => { let t = self.sent.iter().find(|s| s["at"].as_i64().map(|n| n.to_string()).as_ref() == Some(&at)).and_then(|s| s["text"].as_str()).map(str::to_owned); let l = self.sent.iter().find(|s| s["at"].as_i64().map(|n| n.to_string()).as_ref() == Some(&at)).and_then(|s| s["files"].as_array().cloned()).unwrap_or_default(); if let (Some(t), Some(b)) = (t, self.asks.get_mut(key)) { b.files = l; b.field = Field::new(t, false); (b.past, b.recall) = (false, None); } self.caret(); }
            Do::Act("shot", v) => { let (t, k) = (self.theme.clone(), self.scale); match flow::table_pic(&mut self.fonts, &t, k, &v) { Some(p) => { crate::app::clip_pic(p); self.say("Copied as a picture"); } None => self.say("This table is too large for a picture") } }
            Do::Link(l) if l.starts_with("http://") || l.starts_with("https://") => self.new_web(None, &l, None), Do::Link(l) if l.starts_with("mailto:") => self.act(crate::app::Act::Outside(l.to_string()), true),
            _ => {}
        }
    }
    /// An answer is put away under its agent's name, or comes back. That row stays where it is.
    fn talk_fold(&mut self, key: &str, at: i64) {
        let was = self.place_of(key).map_or(0, |p| p.tall); if let Some(s) = self.sent.iter_mut().rfind(|s| s["at"] == at) { let shut = s["shut"] == true; if shut { if let Some(o) = s.as_object_mut() { o.remove("shut"); } } else { s["shut"] = true.into(); } } self.keep_sent();
        let k = self.scale; if let Some(b) = self.asks.get_mut(key) { b.scroll = 0.0; } if let Some(p) = self.place_of(key) { if let Some(b) = self.asks.get_mut(key).filter(|b| b.past) { b.up = (b.up + (p.tall - was) as f32 / k).clamp(0.0, (p.tall - p.list.h).max(0) as f32 / k); } } self.all = true;
    }
    pub fn pilot_marked(&mut self, key: &str) -> Option<String> {
        let p = self.place_of(key)?; let (a, b) = self.asks.get(key)?.sel?; let (a, b) = (a.min(b), a.max(b)); let l: Vec<&str> = p.turns.iter().enumerate().take(b.0 + 1).skip(a.0).filter_map(|(i, t)| { let t = &t.0.text; t.get(if i == a.0 { a.1 } else { 0 }..if i == b.0 { b.1.min(t.len()) } else { t.len() }) }).filter(|t| !t.trim().is_empty()).collect(); let t = l.join("\n\n"); (!t.is_empty()).then_some(t)
    }
    pub fn talk_hid(&self, key: &str) -> bool { self.asks.get(key).is_some_and(|b| b.hid) }
    pub fn pilot_tip(&self, key: &str) -> Option<String> { let b = self.asks.get(key)?; let some = b.some(); Some(if b.busy { if some { "Steer (Enter) \u{b7} Queue (Ctrl+Enter)" } else { "Stop" } } else { "Send (Enter)" }.into()) }
    pub fn ask_ready(&self, key: &str) -> bool { self.asks.get(key).is_some_and(|b| b.busy || b.some() || !b.queue.is_empty()) }
    pub fn pilot_hits(&self, key: &str, r: Rect, f: &mut Fonts) -> Vec<(Rect, Hit)> {
        let Some(p) = self.ask_place(key, r, f) else { return vec![] }; let mut l = vec![(p.tray.unwrap_or_default(), TRAY), (p.all, BODY), (Rect { x: p.all.x, w: p.all.w, y: p.all.y, h: p.send.y - p.all.y }, TEXT), (p.send, SEND), (p.who, WHO), (p.past, PAST), (p.hide, HIDE), (p.wipe, WIPE), (p.attach, ATTACH), (p.mic, MIC), (p.ring, RING)]; for (i, c) in p.chips.iter().enumerate() { l.push((c.0, CHIP + i as u8)); l.push((c.1, GONE + i as u8)); } if self.asks[key].hints.is_some() { l.push((p.tray.unwrap_or_default(), HINT)); return l.into_iter().filter(|x| x.0.w > 0 && x.0.h > 0).map(|(r, n)| (r, Hit::Pilot(key.into(), n))).collect(); }
        if let Some(t) = p.tray { l.push((Rect { x: t.x, w: t.w, ..p.list }, TALK)); } l.into_iter().filter(|x| x.0.w > 0 && x.0.h > 0).map(|(r, n)| (r, Hit::Pilot(key.into(), n))).collect()
    }
    /// The circle that turns while it works.
    pub fn ask_turns(&mut self, now: Instant) -> Option<Instant> {
        let gone: Vec<String> = self.asks.keys().filter(|k| self.tab(k).is_none()).cloned().collect(); for k in gone { self.ask_gone(&k); }
        let l: Vec<String> = self.asks.iter().filter(|b| b.1.busy && b.1.open).map(|b| b.0.clone()).collect(); let mut any = false;
        for k in l { let (Some(r), Some(p)) = (self.page_rect(&k), self.place_of(&k)) else { continue }; any = true; let s = p.spin.inset(-2).cut(&Rect { x: r.x, w: r.w, ..p.list }); let n = Rect { x: s.x - r.x, y: s.y - r.y, ..s }; if let Some(g) = self.web.pages.get_mut(&k).filter(|g| s.w > 0 && s.h > 0 && !g.news.contains(&n)) { g.news.push(n); } }
        any.then(|| now + std::time::Duration::from_millis(33))
    }
    /// Its body: what one can click.
    pub fn pilot_solid(&self, key: &str, r: Rect, f: &mut Fonts) -> Vec<Rect> {
        let Some(p) = self.ask_place(key, r, f) else { return vec![] }; let (rad, n) = (26.0 * self.scale, (26.0 * self.scale).ceil() as i32); let mut l = crate::lay::solid(p.all, rad); if let Some(t) = p.tray { l.extend(crate::lay::solid(Rect { h: t.h + n, ..t }, rad).into_iter().map(|s| s.cut(&t))); } l.retain(|r| r.w > 0 && r.h > 0); l
    }
    pub fn pilot_paint(&mut self, cv: &mut Canvas, key: &str, r: Rect, part: Rect) {
        if !self.asks_open(key) { return; } { let by = self.pick_of(crate::picker::PAGES); let q = self.plan_top(&by.harness, &by.model); if crate::usage::PLANS.contains(&&*by.harness) { self.ask_limits(false); } if let Some(b) = self.asks.get_mut(key) { b.quota = q; } }
        let mut f = std::mem::replace(cv.fonts, Fonts::none()); let p = self.ask_place(key, r, &mut f); *cv.fonts = f; let Some(p) = p else { return };
        let on = self.asking().as_deref() == Some(key); let k = self.scale; let z = |v: f32| (v * k).round() as i32; let was = cv.clip; cv.clip = part.cut(&was); let top = p.tray.map_or(p.all.y, |t| t.y); cv.reach = Some(Rect { y: top, h: p.all.y + p.all.h - top, ..p.all }.inset(-z(40.0)).cut(&r));
        let rad = 26.0 * k; for r in [Some(p.all), p.tray].into_iter().flatten() { cv.shadow(r, rad, 24.0 * k, z(8.0), 0.3); cv.shadow(r, rad, 2.0 * k, z(1.0), 0.3); }
        if let Some(mut h) = self.asks.get_mut(key).and_then(|b| b.hints.take()) {
            let (mx, my) = self.pointer(); let over = if self.hover == Hit::Pilot(key.into(), HINT) { h.row_at(mx, my, k).map_or(Hit::None, |i| Hit::Chat(String::new(), crate::chat::On::Hint(i))) } else { Hit::None }; crate::hints::paint(&mut h, cv, "", &over, p.all, r.y, r.h, &self.theme, k, &mut vec![]); if let Some(b) = self.asks.get_mut(key) { b.hints = Some(h); }
        } else if let Some(r) = p.tray { self.pilot_tray(cv, key, &p, r); }
        cv.round(p.all, rad, self.theme.surface, 1.0, 4.0); cv.frame(p.all, rad, k, self.theme.border); for (i, (r, x)) in p.chips.iter().enumerate() { self.ask_chip(cv, key, i, *r, *x); }
        let (t, b) = (&self.theme, &self.asks[key]); let hot = |n: u8| self.hover == Hit::Pilot(key.into(), n);
        let mic_id = format!("ask:{key}"); let mic = self.mic_on(&mic_id); let streaming = mic == 2 && self.mic_streams(&mic_id);
        if mic == 2 && !streaming { self.mic_wave(cv, p.text); } else {
            self.pilot_words(cv, b, &p, on, streaming);
            if streaming && p.all.w - z(26.0) > z(160.0) { let ph = z(26.0).min(p.text.h); let pw = z(68.0); let py = p.text.y + ((p.text.h - ph) / 2).min(z(8.0)).max(0); self.mic_wave_compact(cv, Rect::new(p.text.x + p.text.w + z(8.0), py, pw, ph)); }
        }
        if hot(ATTACH) { cv.round(p.attach, 13.0 * k, t.hover, 1.0, 4.0); } cv.icon(p.attach.x as f32 + 14.0 * k, p.attach.y as f32 + 14.0 * k, icon("paperclip"), 16.0 * k, if hot(ATTACH) { t.fg } else { t.muted }, false);
        if p.mic.w > 0 { let live = mic > 0; if hot(MIC) || live { cv.round(p.mic, 13.0 * k, t.hover, 1.0, 4.0); } cv.icon(p.mic.x as f32 + 14.0 * k, p.mic.y as f32 + 14.0 * k, icon("microphone"), 16.0 * k, if live { t.error } else if hot(MIC) { t.fg } else { t.muted }, false); }
        if let Some(q) = b.quota.filter(|_| p.ring.w > 0) { if hot(RING) { cv.round(p.ring, 13.0 * k, t.hover, 1.0, 4.0); } let c = crate::usage::heat(q, crate::flow::warning(t), t.error).unwrap_or(t.fg); crate::usage::pill(cv, Rect::new(p.ring.x + z(8.0), p.ring.y + z(12.0), p.ring.w - z(16.0), z(4.0)), &[(self.shown_use(q) / 100.0, c)], mix(t.surface, t.fg, 0.16)); }
        // The buttons, as a chat has them.
        let past = b.past && !b.hid; if hot(PAST) || past { cv.round(p.past, 13.0 * k, t.hover, 1.0, 4.0); } cv.icon(p.past.x as f32 + 14.0 * k, p.past.y as f32 + 14.0 * k, icon("clock-counter-clockwise"), 16.0 * k, if hot(PAST) || past { t.fg } else { t.muted }, false);
        if p.hide.w > 0 { if hot(HIDE) { cv.round(p.hide, 13.0 * k, t.hover, 1.0, 4.0); } cv.icon(p.hide.x as f32 + 14.0 * k, p.hide.y as f32 + 14.0 * k, icon(if b.hid { "caret-up" } else { "caret-down" }), 16.0 * k, if hot(HIDE) { t.fg } else { t.muted }, false); }
        let by = self.pick_of(crate::picker::PAGES); if hot(WHO) || self.sheet.as_ref().is_some_and(|s| s.picks(crate::picker::PAGES)) { cv.round(p.who, 13.0 * k, t.hover, 1.0, 4.0); } let at = (p.who.x + z(9.0), p.who.y + z(6.5)); let end = p.who.x + p.who.w - z(6.0);
        match self.logos.get(self.agents.bin(&by.harness), z(15.0)) { Some(l) => cv.logo(at.0, at.1, z(15.0), l, self.agents.ink(&by.harness, t.fg)), None => cv.icon(at.0 as f32 + 7.5 * k, at.1 as f32 + 7.5 * k, icon("robot"), 15.0 * k, t.fg, false) }
        if !p.name.is_empty() { let x = at.0 + z(22.0); let n = cv.width(&p.name, MEDIUM, 13.0 * k); cv.fit(x, p.who.y + z(18.6), end - x, &p.name, MEDIUM, 13.0 * k, t.fg); let x = x + n + z(7.0); if !p.effort.is_empty() && x + z(12.0) < end { cv.fit(x, p.who.y + z(18.6), end - x, &p.effort, REGULAR, 13.0 * k, t.muted); } }
        let some = b.some() || !b.busy && !b.queue.is_empty(); let mid = (p.send.x as f32 + 14.0 * k, p.send.y as f32 + 14.0 * k); let lit = hot(SEND); let dark = crate::theme::dark(t.bg);
        if b.busy && !some { let red = if dark { mix(t.error, 0xe02020, 0.45) } else { t.error }; cv.round(p.send, 14.0 * k, if lit { mix(red, 0xffffff, 0.1) } else { red }, 1.0, 2.0); cv.round(Rect::new(p.send.x + z(9.0), p.send.y + z(9.0), z(10.0), z(10.0)), 2.5 * k, 0xffffff, 1.0, 4.0); }
        else if some { let (paper, ink) = if dark { (0xffffff, 0) } else { (0, 0xffffff) }; cv.round(p.send, 14.0 * k, if lit { mix(paper, ink, 0.15) } else { paper }, 1.0, 2.0); cv.icon(mid.0, mid.1, icon("arrow-up"), 14.0 * k, ink, false); }
        else { cv.round(p.send, 14.0 * k, t.hover, 1.0, 2.0); cv.icon(mid.0, mid.1, icon("arrow-up"), 14.0 * k, t.dim, false); }
        (cv.clip, cv.reach) = (was, None);
    }
    /// What is written, in lines, with what is marked and the caret.
    fn pilot_words(&self, cv: &mut Canvas, b: &Bar, p: &Place, on: bool, streaming: bool) {
        let (t, k) = (&self.theme, self.scale); let z = |v: f32| (v * k).round() as i32; let (lh, size) = (LINE * k, SIZE * k); let clip = cv.clip; cv.clip = p.text.inset(-z(2.0)).cut(&clip); let up = |y: i32| y + ((lh - 1.14 * size) / 2.0).floor() as i32 + (0.92 * size).round() as i32; let (f, w) = (&b.field, &b.field.text);
        if w.is_empty() { let say = if streaming { "Listening…" } else if b.busy { "Say what it should do instead" } else if p.all.w < z(420.0) { "Ask the browser" } else { "Ask the browser. @ files, $ skills" }; cv.fit(p.text.x, up(p.text.y), p.text.w, say, REGULAR, size, t.dim); }
        let cur = f.cur.min(w.len()); let marked = f.span().filter(|_| on); let here = row_of(&p.rows, cur);
        for (n, &(from, to)) in p.rows.iter().enumerate().skip(p.first) {
            let y = p.text.y + ((n - p.first) as f32 * lh).round() as i32; if y >= p.text.y + p.text.h { break; } let line = &w[from..to];
            if let Some((a, e)) = marked.filter(|s| s.0 < to.max(from + 1) && s.1 > from) { let x0 = cv.width(&w[from..a.max(from)], REGULAR, size); let x1 = cv.width(&w[from..e.min(to)], REGULAR, size) + if e > to { z(4.0) } else { 0 }; cv.fill(Rect::new(p.text.x + x0, y, x1 - x0, lh.ceil() as i32), mix(t.surface, t.accent, 0.35)); }
            cv.text(p.text.x, up(y), line, REGULAR, size, t.fg);
            if on && n == here && marked.is_none() { let r = Rect::new(p.text.x + cv.width(&w[from..cur], REGULAR, size), y + z(2.0), k.round().max(1.0) as i32, lh as i32 - z(4.0)).cut(&cv.clip); cv.caret(r, t.fg); }
        }
        if on { if marked.is_some() { cv.beam = None; } cv.typed.push(p.text); cv.spot = Some(crate::field::Spot { r: p.text, x: p.text.x, skip: 0, size, step: 0.0, off: false }); } cv.clip = clip;
    }
    /// Behind the upper edge: what it does or answered, or all that was said.
    fn pilot_tray(&mut self, cv: &mut Canvas, key: &str, p: &Place, r: Rect) {
        let mouse = self.pointer(); let ground = self.talk_ground(); let (t, k) = (&self.theme, self.scale); let b = &self.asks[key]; let z = |v: f32| (v * k).round() as i32; let hot = |n: u8| self.hover == Hit::Pilot(key.into(), n); let clip = cv.clip; let whole = Rect { h: r.h + z(26.0), ..r }; cv.clip = r.cut(&clip); let back = cv.clip; cv.round(whole, 26.0 * k, t.surface, 1.0, 4.0); cv.frame(whole, 26.0 * k, k, t.border);
        if b.past {
            let n = r.x + z(16.0) + cv.text(r.x + z(16.0), r.y + z(22.5), "History", MEDIUM, 12.0 * k, t.muted); if self.sent.is_empty() { cv.text(p.list.x, p.list.y + z(18.0), "What you ask here is kept in this list", REGULAR, 13.0 * k, t.dim); }
            else { cv.text(n + z(6.0), r.y + z(22.5), &self.sent.len().to_string(), REGULAR, 12.0 * k, t.dim); if hot(WIPE) { cv.round(p.wipe, 10.0 * k, t.hover, 1.0, 4.0); } cv.text(p.wipe.x + z(8.0), r.y + z(22.5), "Clear", REGULAR, 12.0 * k, if hot(WIPE) { t.fg } else { t.muted }); }
        }
        let over = hot(TALK) && self.menu.is_none() && self.dialog.is_none() && self.drag.is_none(); let sel = b.sel.map(|(a, b)| (a.min(b), a.max(b))).filter(|s| s.0 != s.1); let talk = self.talk.borrow(); let lit = mix(t.surface, t.accent, 0.35);
        cv.clip = Rect { x: r.x + z(1.0), w: r.w - z(2.0), ..p.list }.cut(&back); for (i, (part, y)) in p.turns.iter().enumerate() {
            let y = p.list.y - p.off + y; if y + part.h <= p.list.y || y >= p.list.y + p.list.h { continue; } let sel = sel.and_then(|(a, b)| (i >= a.0 && i <= b.0).then(|| (if i == a.0 { a.1 } else { 0 }, if i == b.0 { b.1 } else { part.text.len() })));
            flow::paint(part, cv, p.list.x, y, &mut flow::Now { mouse: over.then_some((mouse.0 - p.list.x, mouse.1 - y)), sel, slid: &talk.slid, time: 0.0, seen: vec![], sel_c: lit, marks: &[], pics: &talk.pics, logos: &mut self.logos, t: &ground, k });
        }
        if p.spin.w > 0 { crate::shelf::spinner(cv, p.spin, t.accent, crate::shelf::turn()); }
        cv.bar(Rect { w: r.w - z(20.0), ..p.list }, p.off, (p.tall - p.list.h).max(0), k, t.fg); cv.clip = clip;
    }
}
/// Which letter of a line is at `x`.
fn letter(f: &mut Fonts, t: &str, l: &[(usize, usize)], row: usize, x: f32, size: f32) -> usize {
    let (from, to) = (l[row].0, tail(t, l, row)); let mut was = 0.0; for (i, c) in t[from..to].char_indices() { let now = f.line(&t[from..from + i + c.len_utf8()], REGULAR, size).1; if x < (was + now) / 2.0 { return from + i; } was = now; } to
}
/// The last place on a line: before the blank it ends with, where the text goes on below.
fn tail(t: &str, l: &[(usize, usize)], row: usize) -> usize { let (from, to) = l[row]; if l.get(row + 1).is_some_and(|n| n.0 == to) { t[from..to].char_indices().next_back().map_or(from, |c| from + c.0) } else { to } }
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn lines_of_a_question() {
        let mut f = Fonts::new(); let t = "one two three\nfour"; let l = rows(&mut f, t, 14.0, 60.0); assert!(l.len() > 2); assert_eq!(l[0].0, 0); assert_eq!(&t[l.last().unwrap().0..l.last().unwrap().1], "four"); assert!(l.windows(2).all(|w| w[0].1 <= w[1].0));
        assert_eq!(rows(&mut f, "", 14.0, 60.0), vec![(0, 0)]); assert_eq!(rows(&mut f, "a\n", 14.0, 60.0), vec![(0, 1), (2, 2)]); let long = rows(&mut f, &"m".repeat(40), 14.0, 60.0); assert!(long.len() > 5 && long.windows(2).all(|w| w[0].1 == w[1].0));
        assert_eq!(row_of(&[(0, 4), (4, 8)], 4), 1); assert_eq!(tail("abc def", &[(0, 4), (4, 7)], 0), 3); assert_eq!(letter(&mut f, "abc", &[(0, 3)], 0, 1000.0, 14.0), 3); assert_eq!(letter(&mut f, "abc", &[(0, 3)], 0, -5.0, 14.0), 0);
    }
}
