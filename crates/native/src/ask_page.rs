//! "Ask the browser": a bar at the foot of a page that takes a goal, and a small agent that works towards it in that
//! page (`tv_core::pilot`). Enter steers it while it works, Escape stops it.
use crate::app::{App, Field, Hit};
use crate::font::{Fonts, REGULAR};
use crate::hands;
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::theme::mix;
use crate::{tell, Ev};
use serde_json::{json, Value};
use std::time::Instant;
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

const INK: u32 = 0x0d1017;
#[derive(Default, Clone, Copy, PartialEq)] enum Kind { #[default] Plain, Live, Bad }
#[derive(Default)] pub struct Bar { field: Field, pub open: bool, talk: bool, asked: String, says: String, kind: Kind, busy: bool, calls: u32, scroll: f32, tall: f32,
    /// The page as its agent knows it.
    target: Value }
impl Bar {
    fn say(&mut self, t: &str, kind: Kind) { self.says = t.replace("**", "").replace('`', "").trim().into(); self.kind = kind; self.talk = true; self.scroll = 0.0; }
}
/// Where things are in it.
struct Place { all: Rect, talk: Rect, form: Rect, send: Rect, /** Who does it, and what that is called; only a logo where there is little room. */ who: Rect, name: String, asked: Vec<String>, says: Vec<String>, tall: f32 }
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
        let b = self.asks.get(key).filter(|b| b.open)?; let k = self.scale; let z = |v: f32| (v * k).round() as i32; let w = z(560.0).min(r.w - z(24.0)); if w < z(60.0) { return None; } let one = z(1.0).max(1); let form = z(44.0);
        let (asked, says) = if b.talk { let room = (w - z(28.0) - 2 * one) as f32; (wrapped(f, &b.asked, 12.0 * k, room), wrapped(f, &b.says, 13.0 * k, room)) } else { (vec![], vec![]) }; let asked = if b.asked.is_empty() { vec![] } else { asked };
        let tall = if b.talk { asked.len() as f32 * 17.0 + 2.0 + says.len() as f32 * 19.0 + 22.0 } else { 0.0 }; let most = 180f32.min(self.size.1 as f32 / k * 0.4); let talk = if b.talk { z(tall.min(most)) + one } else { 0 };
        let all = Rect::new(r.x + (r.w - w) / 2, r.y + r.h - z(16.0) - form - talk - 2 * one, w, form + talk + 2 * one); let form = Rect::new(all.x + one, all.y + one + talk, w - 2 * one, form);
        let who = self.pick_of(crate::picker::PAGES); let mut name = self.agents.model_name(&who, true); let send = Rect::new(form.x + form.w - z(36.0), form.y + z(8.0), z(28.0), z(28.0));
        if f.line(&name, REGULAR, 12.0 * k).1 > 132.0 * k { while !name.is_empty() && f.line(&format!("{name}…"), REGULAR, 12.0 * k).1 > 132.0 * k { name.pop(); } name = format!("{}…", name.trim_end()); } if w < z(340.0) { name.clear(); }
        let wide = z(28.0) + if name.is_empty() { 0 } else { f.line(&name, REGULAR, 12.0 * k).1.ceil() as i32 + z(20.0) }; let who = Rect::new(send.x - z(6.0) - wide, send.y, wide, send.h);
        Some(Place { who, name, talk: Rect { y: all.y + one, h: talk, ..form }, send, all, form, asked, says, tall })
    }
    /// The button in the toolbar, or its key: open the bar, or close it when it is there and idle.
    pub fn ask_page(&mut self, key: &str) -> bool {
        if self.web.page(key).is_none() || key.ends_with("#tools") { return false; }
        if self.asking().as_deref() == Some(key) && !self.asks[key].busy { self.pilot_shut(key); return true; }
        if self.bar.is_some() { self.bar = None; } self.past = None; self.focus(key); self.ask_at = Some(key.into()); let b = self.asks.entry(key.into()).or_default(); b.open = true; b.field.all = !b.field.text.is_empty(); b.field.cur = b.field.text.len(); self.web.focus(None); self.caret(); self.all = true;
        self.know_agents();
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
        b.field = Field::default(); b.asked = t.clone(); let was = b.busy; b.say(if was { "Changing course" } else { "Looking at the page" }, Kind::Live); b.busy = true; b.calls += 1; self.all = true;
        self.hand_back(key); self.hold_page(key); self.pilot(key, "say", t);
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
            let (stopped, taken) = (r["stopped"] == true, r["takeover"] == true); b.say(if stopped { "Stopped" } else if taken { "You have control. Ask again when I should go on." } else if report.is_empty() { "Done" } else { &report }, if r["ok"] == true || stopped || taken { Kind::Plain } else { Kind::Bad }); return;
        }
        let pane = to["paneId"].as_str().unwrap_or("").to_owned(); let key = match to["tabId"].as_str().filter(|t| !t.is_empty()) { Some(t) => self.pages_beside(&pane).into_iter().find(|p| hands::tab_id(&p.0, "") == t).map(|p| p.0), None => Some(pane) };
        if let (Some(b), Some(t)) = (key.and_then(|k| self.asks.get_mut(&k)), e["text"].as_str().filter(|t| !t.is_empty())) { if b.busy { b.say(t, Kind::Live); self.all = true; } }
    }
    /// The page is gone.
    pub fn ask_gone(&mut self, key: &str) { if self.asks.contains_key(key) { self.pilot(key, "close", String::new()); self.asks.remove(key); } if self.ask_at.as_deref() == Some(key) { self.ask_at = None; } }

    // ── Keyboard and mouse ──
    pub fn pilot_text(&mut self, key: &str, t: &str) { if let Some(b) = self.asks.get_mut(key) { b.field.put(t); self.caret(); self.all = true; } }
    pub fn pilot_keys(&mut self, key: &str, e: &KeyEvent) {
        let m = self.mods; let Some(b) = self.asks.get_mut(key) else { return }; match &e.logical_key { Key::Named(NamedKey::Escape) => if b.busy { self.pilot(key, "stop", String::new()); } else { self.pilot_shut(key); }, Key::Named(NamedKey::Enter) => if !e.repeat { self.ask_run(key); }, _ => { b.field.key(e, m); self.caret(); self.all = true; } }
    }
    /// 1 is the field, 2 the button.
    pub fn pilot_click(&mut self, key: &str, n: u8, times: u8) {
        self.focus(key); if self.asks_open(key) { self.ask_at = Some(key.into()); self.web.focus(None); self.caret(); self.all = true; } if n == 2 { return self.ask_run(key); } if n == 4 { let p = crate::picker::Picker::new(self, crate::picker::PAGES); return self.open_sheet(Box::new(p)); } if n != 1 { return; }
        let _ = times;
    }
    pub fn pilot_wheel(&mut self, key: &str, by: f32) { let most = 180f32.min(self.size.1 as f32 / self.scale * 0.4); if let Some(b) = self.asks.get_mut(key) { let to = (b.scroll - by).clamp(0.0, (b.tall - most).max(0.0)); if to != b.scroll { b.scroll = to; self.all = true; } } }
    pub fn pilot_tip(&self, key: &str) -> Option<String> { let b = self.asks.get(key)?; let some = !b.field.text.trim().is_empty(); Some(if b.busy { if some { "Steer (Enter)" } else { "Stop (Esc)" } } else { "Send (Enter)" }.into()) }
    pub fn ask_ready(&self, key: &str) -> bool { self.asks.get(key).is_some_and(|b| b.busy || !b.field.text.trim().is_empty()) }
    pub fn pilot_hits(&self, key: &str, r: Rect, f: &mut Fonts) -> Vec<(Rect, Hit)> { self.ask_place(key, r, f).map_or(vec![], |p| vec![(p.all, Hit::Pilot(key.into(), 0)), (p.talk, Hit::Pilot(key.into(), 3)), (p.form, Hit::Pilot(key.into(), 1)), (p.send, Hit::Pilot(key.into(), 2)), (p.who, Hit::Pilot(key.into(), 4))]) }
    /// The circle that turns while it works.
    pub fn ask_turns(&mut self, now: Instant) -> Option<Instant> {
        let gone: Vec<String> = self.asks.keys().filter(|k| self.tab(k).is_none()).cloned().collect(); for k in gone { self.ask_gone(&k); }
        let l: Vec<String> = self.asks.iter().filter(|b| b.1.busy && b.1.open).map(|b| b.0.clone()).collect(); let mut any = false;
        for k in l { let Some(r) = self.page_rect(&k) else { continue }; let mut f = std::mem::replace(&mut self.fonts, Fonts::none()); let p = self.ask_place(&k, r, &mut f); self.fonts = f; if let (Some(p), Some(g)) = (p, self.web.pages.get_mut(&k)) { any = true; let n = Rect::new(p.form.x - r.x, p.form.y - r.y, p.form.h, p.form.h); if !g.news.contains(&n) { g.news.push(n); } } }
        any.then(|| now + std::time::Duration::from_millis(33))
    }
    pub fn pilot_paint(&mut self, cv: &mut Canvas, key: &str, r: Rect, part: Rect) {
        if !self.asks_open(key) { return; } let mut f = std::mem::replace(cv.fonts, Fonts::none()); let p = self.ask_place(key, r, &mut f); *cv.fonts = f; let Some(p) = p else { return }; if let Some(b) = self.asks.get_mut(key) { b.tall = p.tall; }
        let on = self.asking().as_deref() == Some(key); let (t, k) = (&self.theme, self.scale); let b = &self.asks[key]; let z = |v: f32| (v * k).round() as i32; let was = cv.clip; cv.clip = part.cut(&was); cv.reach = Some(p.all.inset(-z(40.0)).cut(&r));
        cv.shadow(p.all, 16.0 * k, 24.0 * k, z(8.0), 0.4); cv.shadow(p.all, 16.0 * k, 2.0 * k, z(1.0), 0.4); cv.round(p.all, 16.0 * k, t.bg, 1.0, 4.0); cv.frame(p.all, 16.0 * k, k.max(1.0), if on { t.accent } else { mix(t.bg, t.fg, 0.14) });
        if b.talk { let q = cv.clip; cv.clip = p.talk.cut(&q); let mut y = p.talk.y as f32 + (12.0 - b.scroll) * k; let x = p.talk.x + z(14.0); for l in &p.asked { cv.text(x, (y + 12.6 * k).round() as i32, l, REGULAR, 12.0 * k, t.dim); y += 17.0 * k; } y += 2.0 * k; let c = match b.kind { Kind::Plain => t.fg, Kind::Live => t.muted, Kind::Bad => t.error }; for l in &p.says { cv.text(x, (y + 14.1 * k).round() as i32, l, REGULAR, 13.0 * k, c); y += 19.0 * k; } cv.clip = q; cv.fill(Rect { y: p.form.y - z(1.0).max(1), h: z(1.0).max(1), ..p.form }, t.line); }
        let m = ((p.form.x + z(14.0)) as f32 + 8.0 * k, p.form.y as f32 + 22.0 * k); if b.busy { let q = Rect::new((m.0 - 7.0 * k) as i32, (m.1 - 7.0 * k) as i32, z(14.0), z(14.0)); cv.ring(q, 1.5 * k, t.border); let at = (tv_core::util::now_ms() % 800) as f32 / 800.0 * std::f32::consts::TAU; cv.arc(m.0, m.1, 6.25 * k, 0.75 * k, at - 2.356, std::f32::consts::FRAC_PI_2, t.accent); } else { cv.icon(m.0, m.1, icon("sparkle"), 15.0 * k, t.muted, false); }
        let (x, base, w) = (p.form.x + z(42.0), p.form.y + z(26.6), p.who.x - z(8.0) - p.form.x - z(42.0));
        let by = self.pick_of(crate::picker::PAGES); let lit = self.hover == Hit::Pilot(key.into(), 4) || self.sheet.as_ref().is_some_and(|s| s.picks(crate::picker::PAGES)); if lit { cv.round(p.who, 10.0 * k, t.hover, 1.0, 4.0); } let c = if lit { t.fg } else { t.muted }; let ink = self.agents.ink(&by.harness, c); let at = (p.who.x + z(7.0), p.who.y + z(7.0));
        match self.logos.get(self.agents.bin(&by.harness), z(14.0)) { Some(l) => cv.logo(at.0, at.1, z(14.0), l, ink), None => cv.icon(at.0 as f32 + 7.0 * k, at.1 as f32 + 7.0 * k, icon("robot"), 14.0 * k, ink, false) }
        if !p.name.is_empty() { let n = cv.text(p.who.x + z(27.0), p.who.y + z(18.4), &p.name, REGULAR, 12.0 * k, c); cv.icon((p.who.x + z(27.0) + n) as f32 + 9.0 * k, p.who.y as f32 + 14.5 * k, icon("caret-down"), 9.0 * k, t.dim, false); } if b.field.text.is_empty() { cv.text(x, base, "Ask the browser", REGULAR, 13.0 * k, t.dim); }
        if on { crate::view::field(cv, &b.field, x, base, w, 13.0 * k, t, k); } else { cv.fit(x, base, w, &b.field.text, REGULAR, 13.0 * k, t.fg); }
        let some = !b.field.text.trim().is_empty(); let hot = self.hover == Hit::Pilot(key.into(), 2); let live = b.busy || some; cv.round(p.send, 10.0 * k, if !live { t.hover } else if hot { mix(t.accent, 0xffffff, 0.15) } else { t.accent }, 1.0, 4.0); cv.icon(p.send.x as f32 + p.send.w as f32 / 2.0, p.send.y as f32 + p.send.h as f32 / 2.0, icon(if b.busy && !some { "stop-circle" } else { "arrow-up" }), 14.0 * k, if live { INK } else { t.dim }, false);
        (cv.clip, cv.reach) = (was, None);
    }
}
