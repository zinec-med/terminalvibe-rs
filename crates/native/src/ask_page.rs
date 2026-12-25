//! "Ask the browser": a bar at the foot of a page that takes a goal, and a small agent that works towards it in that
//! page (`tv_core::pilot`). Enter steers it while it works, Escape stops it.
use crate::app::{App, Field, Hit};
use crate::font::{Fonts, MEDIUM, REGULAR};
use crate::hands;
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::theme::mix;
use crate::{tell, Ev};
use serde_json::{json, Value};
use std::time::Instant;
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

/// What was asked in pages, oldest first: `at`, `text`, `agent`, and what came of it (`reply`, `bad`).
const SENT: &str = "tv-page-history"; const KEPT: usize = 200;
/// The parts of the bar the mouse knows. From `ROW` on: what was sent, by its place in the list.
const BODY: u8 = 0; const TEXT: u8 = 1; const SEND: u8 = 2; const TRAY: u8 = 3; const WHO: u8 = 4; const PAST: u8 = 5; const WIPE: u8 = 6; const ROW: u8 = 10;
const LINE: f32 = 21.7; const SIZE: f32 = 14.0;
#[derive(Default, Clone, Copy, PartialEq)] enum Kind { #[default] Plain, Live, Bad }
#[derive(Default)] pub struct Bar { field: Field, pub open: bool, talk: bool, asked: String, says: String, kind: Kind, busy: bool, calls: u32, scroll: f32, tall: f32, /** What was sent shows, and how far up one is in it. */ past: bool, up: f32, /** One of those is in the field again: which, and what was there before. */ recall: Option<(usize, String)>, /** When what it works on was sent. */ sent: i64,
    /// The page as its agent knows it.
    target: Value }
impl Bar {
    fn say(&mut self, t: &str, kind: Kind) { self.says = t.replace("**", "").replace('`', "").trim().into(); self.kind = kind; self.talk = true; self.scroll = 0.0; }
}
/// Where things are in it. `rows`: the lines of what is written, those in sight from `first` on. `tray`: what lies behind its upper edge.
struct Place { all: Rect, text: Rect, rows: Vec<(usize, usize)>, first: usize, send: Rect, past: Rect, /** Who does it, and what that is called; only a logo where there is little room. */ who: Rect, name: String, effort: String, tray: Option<Rect>, /** In the tray: its answer, or the list. */ list: Rect, says: Vec<String>, tall: f32, wipe: Rect, spin: Rect }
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
fn wrapped(f: &mut Fonts, t: &str, size: f32, w: f32) -> Vec<String> {
    let mut out = vec![]; for p in t.split('\n') { let mut l = String::new(); for word in p.split_inclusive(' ') {
        if f.line(format!("{l}{word}").trim_end(), REGULAR, size).1 > w && !l.is_empty() { out.push(std::mem::take(&mut l)); }
        for c in word.chars() { l.push(c); if l.chars().count() > 1 && f.line(l.trim_end(), REGULAR, size).1 > w { l.pop(); out.push(std::mem::take(&mut l)); l.push(c); } }
    } out.push(l); } out
}
impl App {
    pub fn pilot_field(&mut self, k: &str) -> Option<&mut Field> { self.asks.get_mut(k).map(|b| &mut b.field) }
    pub fn asks_open(&self, key: &str) -> bool { self.asks.get(key).is_some_and(|b| b.open) }
    /// The page whose bar has the keyboard.
    pub fn asking(&self) -> Option<String> { let k = self.ask_at.as_ref()?; (self.asks_open(k) && self.active().as_ref() == Some(k) && self.bar.is_none() && self.find.is_none() && self.past.is_none() && self.dialog.is_none() && self.menu.is_none() && self.sheet.is_none()).then(|| k.clone()) }
    fn ask_place(&self, key: &str, r: Rect, f: &mut Fonts) -> Option<Place> {
        let b = self.asks.get(key).filter(|b| b.open)?; let k = self.scale; let z = |v: f32| (v * k).round() as i32; let w = z(600.0).min(r.w - z(24.0)); if w < z(120.0) { return None; } let one = z(1.0).max(1);
        // As high as what is written, six lines at most.
        let rows = rows(f, &b.field.text, SIZE * k, (w - z(26.0)) as f32); let most = 6.min(((r.h as f32 / k * 0.35) / LINE) as usize).max(1); let shown = rows.len().min(most); let first = (row_of(&rows, b.field.cur.min(b.field.text.len())) + 1).saturating_sub(shown).min(rows.len() - shown);
        let high = z(shown as f32 * LINE); let ch = 2 * one + z(10.0) + high + z(6.0) + z(28.0) + z(6.0); let all = Rect::new(r.x + (r.w - w) / 2, r.y + r.h - z(14.0) - ch, w, ch); let text = Rect::new(all.x + one + z(12.0), all.y + one + z(10.0), w - z(26.0), high);
        let y = all.y + ch - one - z(6.0) - z(28.0); let send = Rect::new(all.x + w - one - z(6.0) - z(28.0), y, z(28.0), z(28.0)); let past = Rect::new(all.x + z(7.0), y, z(28.0), z(28.0));
        let by = self.pick_of(crate::picker::PAGES); let mut name = self.agents.model_name(&by, true); let mut effort = self.agents.effort_of(&by.harness, &by.model, &by.effort); if w < z(300.0) { name.clear(); } if w < z(400.0) { effort.clear(); }
        let mut wide = |t: &str, w: usize| if t.is_empty() { 0 } else { z(7.0) + f.line(t, w, 13.0 * k).1.ceil() as i32 }; let n = (z(33.0) + wide(&name, MEDIUM) + wide(&effort, REGULAR)).min(send.x - past.x - past.w - z(8.0)); let who = Rect::new(send.x - z(4.0) - n, y, n, z(28.0));
        let mut p = Place { all, text, rows, first, send, past, who, name, effort, tray: None, list: Rect::default(), says: vec![], tall: 0.0, wipe: Rect::default(), spin: Rect::default() };
        let tw = w - z(36.0); let room = all.y - r.y - z(12.0); let tray = |h: i32| Rect::new(all.x + (w - tw) / 2, all.y - h, tw, h);
        if b.past {
            let n = self.sent.len(); p.tall = n.max(1) as f32 * 46.0; let h = z(32.0 + p.tall + 7.0).min(z(320.0)).min(room).max(z(84.0)); let t = tray(h); p.list = Rect::new(t.x + z(7.0), t.y + z(32.0), tw - z(14.0), h - z(39.0)); p.wipe = if n > 0 { let n = f.line("Clear", REGULAR, 12.0 * k).1.ceil() as i32 + z(16.0); Rect::new(t.x + tw - z(9.0) - n, t.y + z(5.0), n, z(24.0)) } else { Rect::default() }; p.tray = Some(t);
        } else if b.talk {
            let live = b.kind == Kind::Live; if live { p.tall = 19.0; } else { p.says = wrapped(f, &b.says, 13.0 * k, (tw - z(32.0)) as f32); p.tall = p.says.len() as f32 * 19.0; }
            let h = z(p.tall + 20.0).min(z(200.0)).min(room).max(z(39.0)); let t = tray(h); p.list = Rect::new(t.x + z(16.0), t.y + z(10.0), tw - z(32.0), h - z(20.0)); if live { p.spin = Rect::new(p.list.x, p.list.y + z(2.5), z(14.0), z(14.0)); } p.tray = Some(t);
        } Some(p)
    }
    /// The button in the toolbar, or its key: open the bar, or close it when it is there and idle.
    pub fn ask_page(&mut self, key: &str) -> bool {
        if self.web.page(key).is_none() || key.ends_with("#tools") { return false; }
        if self.asking().as_deref() == Some(key) && !self.asks[key].busy { self.pilot_shut(key); return true; }
        if self.bar.is_some() { self.bar = None; } self.past = None; self.focus(key); self.ask_at = Some(key.into()); let b = self.asks.entry(key.into()).or_default(); b.open = true; b.past = false; b.field.all = !b.field.text.is_empty(); b.field.cur = b.field.text.len(); self.web.focus(None); self.caret(); self.all = true;
        self.know_agents(); if self.sent.is_empty() { self.sent = tv_core::store::json(SENT).and_then(|v| v.as_array().cloned()).unwrap_or_default(); }
        // Up and running before the question is written.
        self.pilot(key, "warm", String::new()); true
    }
    /// The page in front of the user: a browser tab's, or the one beside a chat.
    pub fn ask_here(&mut self) -> bool {
        let Some(a) = self.active() else { return false }; if self.tab(&a).is_some_and(|t| t.web()) { return self.ask_page(&a); }
        let Some(h) = self.owner() else { return false }; if !self.beside.get(&h).is_some_and(|b| b.open) { return false; } let l = self.pages_beside(&h); match l.into_iter().find(|p| p.1) { Some((k, _)) => self.ask_page(&k), None => false }
    }
    fn pilot_shut(&mut self, key: &str) { if let Some(b) = self.asks.get_mut(key) { b.open = false; } self.ask_at = None; self.web_at = key.into(); self.all = true; }
    fn pilot(&mut self, key: &str, op: &'static str, text: String) {
        let key = key.to_owned(); let who = self.pick_of(crate::picker::PAGES); let tier = self.agents.turn_options(&who)["serviceTier"].clone(); let who = json!({ "harness": who.harness, "model": who.model, "effort": who.effort, "tier": tier });
        let mut target = if op == "close" || op == "stop" { self.asks.get(&key).map_or(Value::Null, |b| b.target.clone()) } else { match self.host_of(&key) { Some(h) => json!({ "paneId": h, "tabId": hands::tab_id(&key, "") }), None => json!({ "paneId": key }) } }; if let Some(b) = self.asks.get_mut(&key) { b.target = target.clone(); } target["agent"] = who;
        std::thread::spawn(move || { let r = tv_core::pilot::command(op, &target, &text).unwrap_or_else(|e| json!({ "ok": false, "report": e })); if op == "say" || op == "warm" { tell(Ev::Pilot(json!([Value::Null, { "page": key, "op": op, "r": r }]))); } });
    }
    fn ask_run(&mut self, key: &str) {
        let Some(b) = self.asks.get_mut(key) else { return }; let t = b.field.text.trim().to_owned(); if t.is_empty() { if b.busy { self.pilot(key, "stop", String::new()); } return; }
        b.field = Field::default(); b.asked = t.clone(); (b.past, b.recall) = (false, None); let was = b.busy; let at = crate::chat::now(); let old = std::mem::replace(&mut b.sent, at); b.say(if was { "Changing course" } else { "Looking at the page" }, Kind::Live); b.busy = true; b.calls += 1; self.all = true;
        if was { self.answered(old, "Sent while it was working", false); } let by = self.pick_of(crate::picker::PAGES).harness; self.sent.push(json!({ "at": at, "text": t, "agent": by })); let n = self.sent.len().saturating_sub(KEPT); self.sent.drain(..n); self.keep_sent();
        self.hand_back(key); self.hold_page(key); self.pilot(key, "say", t);
    }
    fn keep_sent(&self) { tv_core::store::set_json(SENT, &Value::Array(self.sent.clone())); }
    /// What came of something that was sent.
    fn answered(&mut self, at: i64, t: &str, bad: bool) { if let Some(s) = self.sent.iter_mut().rfind(|s| s["at"] == at) { let t: String = t.split_whitespace().collect::<Vec<_>>().join(" "); s["reply"] = t.chars().take(300).collect::<String>().into(); if bad { s["bad"] = true.into(); } self.keep_sent(); } }
    /// The list is emptied, but for what is being worked on.
    pub fn unsent(&mut self, sure: bool) {
        if !sure { return self.warn("Clear history?", "What you asked the browser is deleted from this list. Pages and their logins stay.".into(), "Clear", crate::app::Act::Unsent); }
        let live: Vec<i64> = self.asks.values().filter(|b| b.busy).map(|b| b.sent).collect(); self.sent.retain(|s| s["at"].as_i64().is_some_and(|t| live.contains(&t))); for b in self.asks.values_mut() { b.recall = None; b.up = 0.0; } self.keep_sent(); self.all = true;
    }
    /// The phone asks, or stops it (nothing to say). What it answers is told by `pilot_told`.
    pub fn pilot_ask(&mut self, key: &str, t: &str) -> bool { if !self.asks_open(key) && !self.ask_page(key) { return false; } if let Some(b) = self.asks.get_mut(key) { b.field = Field { text: t.into(), cur: t.len(), ..Default::default() }; } self.ask_run(key); true }
    pub fn pilot_told(&self, key: &str) -> Value { self.asks.get(key).map_or(Value::Null, |b| json!({ "open": b.open, "busy": b.busy, "asked": b.asked, "says": b.says, "by": self.agents.model_name(&self.pick_of(crate::picker::PAGES), true), "agent": self.pick_of(crate::picker::PAGES).harness, "bad": b.kind == Kind::Bad })) }
    /// Its answer, or what it does meanwhile.
    pub fn pilot_said(&mut self, v: &Value) {
        let (to, e) = (&v[0], &v[1]); if to.is_null() {
            let r = &e["r"]; let Some(b) = e["page"].as_str().and_then(|k| self.asks.get_mut(k)) else { return }; let report = r["report"].as_str().unwrap_or("").to_owned();
            if e["op"] == "warm" { if r["ok"] == false { b.say(&report, Kind::Bad); self.all = true; } return; }
            b.calls = b.calls.saturating_sub(1); b.busy = b.calls > 0; self.all = true; if b.busy || r["steered"] == true { return; }
            let (stopped, taken) = (r["stopped"] == true, r["takeover"] == true); b.say(if stopped { "Stopped" } else if taken { "You have control. Ask again when I should go on." } else if report.is_empty() { "Done" } else { &report }, if r["ok"] == true || stopped || taken { Kind::Plain } else { Kind::Bad }); let (at, t, bad) = (b.sent, b.says.clone(), b.kind == Kind::Bad); self.answered(at, &t, bad); return;
        }
        let pane = to["paneId"].as_str().unwrap_or("").to_owned(); let key = match to["tabId"].as_str().filter(|t| !t.is_empty()) { Some(t) => self.pages_beside(&pane).into_iter().find(|p| hands::tab_id(&p.0, "") == t).map(|p| p.0), None => Some(pane) };
        if let (Some(b), Some(t)) = (key.and_then(|k| self.asks.get_mut(&k)), e["text"].as_str().filter(|t| !t.is_empty())) { if b.busy { b.say(t, Kind::Live); self.all = true; } }
    }
    /// The page is gone.
    pub fn ask_gone(&mut self, key: &str) { if self.asks.contains_key(key) { self.pilot(key, "close", String::new()); self.asks.remove(key); } if self.ask_at.as_deref() == Some(key) { self.ask_at = None; } }

    // ── Keyboard and mouse ──
    pub fn pilot_text(&mut self, key: &str, t: &str) { if let Some(b) = self.asks.get_mut(key) { b.field.put(t); b.recall = None; self.caret(); self.all = true; } }
    pub fn pilot_keys(&mut self, key: &str, e: &KeyEvent) {
        use NamedKey::*; let m = self.mods; let plain = !m.control_key() && !m.alt_key() && !m.super_key(); let Some(b) = self.asks.get_mut(key) else { return };
        match &e.logical_key {
            Key::Named(Escape) => if std::mem::take(&mut b.past) { self.all = true; } else if b.busy { self.pilot(key, "stop", String::new()); } else { self.pilot_shut(key); },
            Key::Named(Enter) if m.shift_key() => self.pilot_text(key, "\n"), Key::Named(Enter) => if !e.repeat { self.ask_run(key); },
            Key::Named(n @ (ArrowUp | ArrowDown | Home | End)) if plain => self.pilot_moves(key, *n, m.shift_key()),
            _ => { let was = b.field.text.len(); b.field.key(e, m); if b.field.text.len() != was { b.recall = None; } self.caret(); self.all = true; }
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
        self.focus(key); if self.asks_open(key) { self.ask_at = Some(key.into()); self.web.focus(None); self.caret(); self.all = true; } if n == SEND { return self.ask_run(key); }
        if n == PAST { if let Some(b) = self.asks.get_mut(key) { b.past = !b.past; b.up = 0.0; } } if n == WIPE { return self.unsent(false); }
        if n >= ROW { let t = self.sent.get((n - ROW) as usize).and_then(|s| s["text"].as_str()).map(str::to_owned); if let (Some(t), Some(b)) = (t, self.asks.get_mut(key)) { b.field = Field::new(t, false); (b.past, b.recall) = (false, None); } }
        if n == WHO { let p = crate::picker::Picker::new(self, crate::picker::PAGES); return self.open_sheet(Box::new(p)); } if n != 1 { return; }
        let _ = times;
    }
    pub fn pilot_wheel(&mut self, key: &str, by: f32) {
        let Some(r) = self.page_rect(key) else { return }; let mut f = std::mem::replace(&mut self.fonts, Fonts::none()); let p = self.ask_place(key, r, &mut f); self.fonts = f; let k = self.scale;
        if let (Some(p), Some(b)) = (p, self.asks.get_mut(key)) { let most = (p.tall - p.list.h as f32 / k).max(0.0); let (now, by) = if b.past { (&mut b.up, by) } else { (&mut b.scroll, -by) }; let to = (*now + by).clamp(0.0, most); if to != *now { *now = to; self.all = true; } }
    }
    pub fn pilot_tip(&self, key: &str) -> Option<String> { let b = self.asks.get(key)?; let some = !b.field.text.trim().is_empty(); Some(if b.busy { if some { "Steer (Enter)" } else { "Stop (Esc)" } } else { "Send (Enter)" }.into()) }
    pub fn ask_ready(&self, key: &str) -> bool { self.asks.get(key).is_some_and(|b| b.busy || !b.field.text.trim().is_empty()) }
    pub fn pilot_hits(&self, key: &str, r: Rect, f: &mut Fonts) -> Vec<(Rect, Hit)> {
        let Some(p) = self.ask_place(key, r, f) else { return vec![] }; let mut l = vec![(p.tray.unwrap_or_default(), TRAY), (p.all, BODY), (Rect { x: p.all.x, w: p.all.w, y: p.all.y, h: p.send.y - p.all.y }, TEXT), (p.send, SEND), (p.who, WHO), (p.past, PAST), (p.wipe, WIPE)];
        if self.asks[key].past { l.extend((0..self.sent.len()).map(|i| (self.sent_row(key, &p, i).cut(&p.list), ROW + i as u8))); } l.into_iter().filter(|x| x.0.w > 0 && x.0.h > 0).map(|(r, n)| (r, Hit::Pilot(key.into(), n))).collect()
    }
    /// Where one of those that were sent is: the last one lowest.
    fn sent_row(&self, key: &str, p: &Place, i: usize) -> Rect { let k = self.scale; let z = |v: f32| (v * k).round() as i32; let up = self.asks[key].up.min((p.tall - p.list.h as f32 / k).max(0.0)); let more = p.tall * k > p.list.h as f32 + 1.0; let end = if more { p.list.y + p.list.h + z(up) } else { p.list.y + self.sent.len() as i32 * z(46.0) }; Rect::new(p.list.x, end - (self.sent.len() - i) as i32 * z(46.0), p.list.w - if more { z(8.0) } else { 0 }, z(46.0)) }
    /// The circle that turns while it works.
    pub fn ask_turns(&mut self, now: Instant) -> Option<Instant> {
        let gone: Vec<String> = self.asks.keys().filter(|k| self.tab(k).is_none()).cloned().collect(); for k in gone { self.ask_gone(&k); }
        let l: Vec<String> = self.asks.iter().filter(|b| b.1.busy && b.1.open).map(|b| b.0.clone()).collect(); let mut any = false;
        for k in l { let Some(r) = self.page_rect(&k) else { continue }; let mut f = std::mem::replace(&mut self.fonts, Fonts::none()); let p = self.ask_place(&k, r, &mut f); self.fonts = f; if let Some(p) = p { any = true; let s = if self.asks[&k].past { let b = self.asks[&k].sent; self.sent.iter().position(|s| s["at"] == b).map_or(Rect::default(), |i| self.sent_row(&k, &p, i).cut(&p.list)) } else { p.spin.inset(-2) }; let n = Rect { x: s.x - r.x, y: s.y - r.y, ..s }; if let Some(g) = self.web.pages.get_mut(&k).filter(|g| s.w > 0 && !g.news.contains(&n)) { g.news.push(n); } } }
        any.then(|| now + std::time::Duration::from_millis(33))
    }
    /// Its body: what one can click.
    pub fn pilot_solid(&self, key: &str, r: Rect, f: &mut Fonts) -> Vec<Rect> {
        let Some(p) = self.ask_place(key, r, f) else { return vec![] }; let (rad, n) = (26.0 * self.scale, (26.0 * self.scale).ceil() as i32); let mut l = crate::lay::solid(p.all, rad); if let Some(t) = p.tray { l.extend(crate::lay::solid(Rect { h: t.h + n, ..t }, rad).into_iter().map(|s| s.cut(&t))); } l.retain(|r| r.w > 0 && r.h > 0); l
    }
    pub fn pilot_paint(&mut self, cv: &mut Canvas, key: &str, r: Rect, part: Rect) {
        if !self.asks_open(key) { return; } let mut f = std::mem::replace(cv.fonts, Fonts::none()); let p = self.ask_place(key, r, &mut f); *cv.fonts = f; let Some(p) = p else { return }; if let Some(b) = self.asks.get_mut(key) { b.tall = p.tall; }
        let on = self.asking().as_deref() == Some(key); let k = self.scale; let z = |v: f32| (v * k).round() as i32; let was = cv.clip; cv.clip = part.cut(&was); let top = p.tray.map_or(p.all.y, |t| t.y); cv.reach = Some(Rect { y: top, h: p.all.y + p.all.h - top, ..p.all }.inset(-z(40.0)).cut(&r));
        let rad = 26.0 * k; for r in [Some(p.all), p.tray].into_iter().flatten() { cv.shadow(r, rad, 24.0 * k, z(8.0), 0.3); cv.shadow(r, rad, 2.0 * k, z(1.0), 0.3); }
        if let Some(r) = p.tray { self.pilot_tray(cv, key, &p, r); } let (t, b) = (&self.theme, &self.asks[key]); let hot = |n: u8| self.hover == Hit::Pilot(key.into(), n);
        cv.round(p.all, rad, t.surface, 1.0, 4.0); cv.frame(p.all, rad, k, t.border); self.pilot_words(cv, b, &p, on);
        // The buttons, as a chat has them.
        if hot(PAST) || b.past { cv.round(p.past, 13.0 * k, t.hover, 1.0, 4.0); } cv.icon(p.past.x as f32 + 14.0 * k, p.past.y as f32 + 14.0 * k, icon("clock-counter-clockwise"), 16.0 * k, if hot(PAST) || b.past { t.fg } else { t.muted }, false);
        let by = self.pick_of(crate::picker::PAGES); if hot(WHO) || self.sheet.as_ref().is_some_and(|s| s.picks(crate::picker::PAGES)) { cv.round(p.who, 13.0 * k, t.hover, 1.0, 4.0); } let at = (p.who.x + z(9.0), p.who.y + z(6.5)); let end = p.who.x + p.who.w - z(6.0);
        match self.logos.get(self.agents.bin(&by.harness), z(15.0)) { Some(l) => cv.logo(at.0, at.1, z(15.0), l, self.agents.ink(&by.harness, t.fg)), None => cv.icon(at.0 as f32 + 7.5 * k, at.1 as f32 + 7.5 * k, icon("robot"), 15.0 * k, t.fg, false) }
        if !p.name.is_empty() { let x = at.0 + z(22.0); let n = cv.width(&p.name, MEDIUM, 13.0 * k); cv.fit(x, p.who.y + z(18.6), end - x, &p.name, MEDIUM, 13.0 * k, t.fg); let x = x + n + z(7.0); if !p.effort.is_empty() && x + z(12.0) < end { cv.fit(x, p.who.y + z(18.6), end - x, &p.effort, REGULAR, 13.0 * k, t.muted); } }
        let some = !b.field.text.trim().is_empty(); let mid = (p.send.x as f32 + 14.0 * k, p.send.y as f32 + 14.0 * k); let lit = hot(SEND); let dark = crate::theme::dark(t.bg);
        if b.busy && !some { let red = if dark { mix(t.error, 0xe02020, 0.45) } else { t.error }; cv.round(p.send, 14.0 * k, if lit { mix(red, 0xffffff, 0.1) } else { red }, 1.0, 2.0); cv.round(Rect::new(p.send.x + z(9.0), p.send.y + z(9.0), z(10.0), z(10.0)), 2.5 * k, 0xffffff, 1.0, 2.0); }
        else if some { let (paper, ink) = if dark { (0xffffff, 0) } else { (0, 0xffffff) }; cv.round(p.send, 14.0 * k, if lit { mix(paper, ink, 0.15) } else { paper }, 1.0, 2.0); cv.icon(mid.0, mid.1, icon("arrow-up"), 14.0 * k, ink, false); }
        else { cv.round(p.send, 14.0 * k, t.hover, 1.0, 2.0); cv.icon(mid.0, mid.1, icon("arrow-up"), 14.0 * k, t.dim, false); }
        (cv.clip, cv.reach) = (was, None);
    }
    /// What is written, in lines, with what is marked and the caret.
    fn pilot_words(&self, cv: &mut Canvas, b: &Bar, p: &Place, on: bool) {
        let (t, k) = (&self.theme, self.scale); let z = |v: f32| (v * k).round() as i32; let (lh, size) = (LINE * k, SIZE * k); let clip = cv.clip; cv.clip = p.text.inset(-z(2.0)).cut(&clip); let up = |y: i32| y + ((lh - 1.14 * size) / 2.0).floor() as i32 + (0.92 * size).round() as i32; let (f, w) = (&b.field, &b.field.text);
        if w.is_empty() { let say = if b.busy { "Say what it should do instead" } else { "Ask the browser. Any agent can do it" }; cv.fit(p.text.x, up(p.text.y), p.text.w, say, REGULAR, size, t.dim); }
        let cur = f.cur.min(w.len()); let marked = f.span().filter(|_| on); let here = row_of(&p.rows, cur);
        for (n, &(from, to)) in p.rows.iter().enumerate().skip(p.first) {
            let y = p.text.y + ((n - p.first) as f32 * lh).round() as i32; if y >= p.text.y + p.text.h { break; } let line = &w[from..to];
            if let Some((a, e)) = marked.filter(|s| s.0 < to.max(from + 1) && s.1 > from) { let x0 = cv.width(&w[from..a.max(from)], REGULAR, size); let x1 = cv.width(&w[from..e.min(to)], REGULAR, size) + if e > to { z(4.0) } else { 0 }; cv.fill(Rect::new(p.text.x + x0, y, x1 - x0, lh.ceil() as i32), mix(t.surface, t.accent, 0.35)); }
            cv.text(p.text.x, up(y), line, REGULAR, size, t.fg);
            if on && n == here && marked.is_none() { let r = Rect::new(p.text.x + cv.width(&w[from..cur], REGULAR, size), y + z(2.0), k.round().max(1.0) as i32, lh as i32 - z(4.0)).cut(&cv.clip); cv.caret(r, t.fg); }
        }
        if on { if marked.is_some() { cv.beam = None; } cv.typed.push(p.text); cv.spot = Some(crate::field::Spot { r: p.text, x: p.text.x, skip: 0, size, step: 0.0, off: false }); } cv.clip = clip;
    }
    /// Behind the upper edge: what it does or answered, or all that was sent.
    fn pilot_tray(&mut self, cv: &mut Canvas, key: &str, p: &Place, r: Rect) {
        let (t, k) = (&self.theme, self.scale); let b = &self.asks[key]; let z = |v: f32| (v * k).round() as i32; let hot = |n: u8| self.hover == Hit::Pilot(key.into(), n); let clip = cv.clip; let whole = Rect { h: r.h + z(26.0), ..r }; cv.clip = r.cut(&clip); let back = cv.clip; cv.round(whole, 26.0 * k, t.surface, 1.0, 4.0); cv.frame(whole, 26.0 * k, k, t.border); let most = ((p.tall * k) as i32 - p.list.h).max(0);
        if !b.past {
            if b.kind == Kind::Live { crate::shelf::spinner(cv, p.spin, t.accent, crate::shelf::turn()); cv.fit(p.list.x + z(22.0), p.list.y + z(14.1), p.list.w - z(22.0), &b.says, REGULAR, 13.0 * k, t.muted); }
            else { cv.clip = p.list.inset(-z(2.0)).cut(&back); let c = if b.kind == Kind::Bad { t.error } else { t.fg }; let mut y = p.list.y as f32 - b.scroll * k; for l in &p.says { cv.text(p.list.x, (y + 14.1 * k).round() as i32, l, REGULAR, 13.0 * k, c); y += 19.0 * k; } cv.clip = back; cv.bar(Rect { w: p.list.w + z(10.0), ..p.list }, (b.scroll * k) as i32, most, k, t.fg); }
            cv.clip = clip; return;
        }
        let n = r.x + z(15.0) + cv.text(r.x + z(15.0), r.y + z(22.5), "History", MEDIUM, 12.0 * k, t.muted); if !self.sent.is_empty() { cv.text(n + z(6.0), r.y + z(22.5), &self.sent.len().to_string(), REGULAR, 12.0 * k, t.dim); if hot(WIPE) { cv.round(p.wipe, 10.0 * k, t.hover, 1.0, 4.0); } cv.text(p.wipe.x + z(8.0), r.y + z(22.5), "Clear", REGULAR, 12.0 * k, if hot(WIPE) { t.fg } else { t.muted }); }
        cv.clip = p.list.cut(&back); if self.sent.is_empty() { cv.text(p.list.x + z(8.0), p.list.y + z(22.0), "What you ask here is kept in this list", REGULAR, 13.0 * k, t.dim); }
        let now = crate::chat::now(); for (i, s) in self.sent.iter().enumerate() {
            let q = self.sent_row(key, p, i); if q.y + q.h <= p.list.y || q.y >= p.list.y + p.list.h { continue; } if hot(ROW + i as u8) { cv.round(q, 10.0 * k, mix(t.surface, t.fg, 0.07), 1.0, 4.0); } let live = b.busy && s["at"] == b.sent; let w = |k: &str| s[k].as_str().unwrap_or("");
            let (x, y) = (q.x + z(8.0), q.y + z(8.0)); if live { crate::shelf::spinner(cv, Rect::new(x, y, z(14.0), z(14.0)), t.accent, crate::shelf::turn()); } else if let Some(l) = self.logos.get(self.agents.bin(w("agent")), z(14.0)) { cv.logo(x, y, z(14.0), l, self.agents.ink(w("agent"), t.muted)); } else { cv.icon(x as f32 + 7.0 * k, y as f32 + 7.0 * k, icon("robot"), 14.0 * k, t.muted, false); }
            let ago = crate::chatmore::ago(s["at"].as_i64().unwrap_or(0), now); let e = q.x + q.w - z(8.0) - cv.width(&ago, REGULAR, 11.0 * k); cv.text(e, q.y + z(19.6), &ago, REGULAR, 11.0 * k, t.dim); let x = q.x + z(32.0);
            let one = w("text").split_whitespace().collect::<Vec<_>>().join(" "); cv.fit(x, q.y + z(19.6), e - z(10.0) - x, &one, REGULAR, 13.0 * k, t.fg); let (say, c) = if live { (&*b.says, t.muted) } else if s["bad"] == true { (w("reply"), t.error) } else { (w("reply"), t.dim) }; cv.fit(x, q.y + z(36.6), q.x + q.w - z(8.0) - x, if say.is_empty() { "No answer" } else { say }, REGULAR, 12.0 * k, c);
        }
        cv.bar(Rect { w: p.list.w, ..p.list }, most - (b.up * k) as i32, most, k, t.fg); cv.clip = clip;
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
