//! The model picker of a chat: the agents at the left, their models in the middle, how hard to think at the right.
use crate::app::{App, Field, Hit, CHECK, SEARCH};
use crate::chat::{api, On};
use crate::font::{MEDIUM, REGULAR};
use crate::icons::icon;
use crate::menu::{Item, Menu};
use crate::models::{self, Model};
use crate::paint::{Canvas, Rect};
use crate::sheet::{Pen, Sheet};
use crate::theme::mix;
use crate::view::mono;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

pub const FAVS: &str = "tv-model-favs";
/// In a chat's place: "Ask the browser", which has an agent and a model of its own.
pub const PAGES: &str = "*pages";
const RAIL: u32 = 10; const LEVEL: u32 = 200; const ROW: u32 = 1000; const STAR: u32 = 100_000;
/// `from`: "" for the favorites, or an agent.
pub struct Picker { chat: String, from: String, field: Field, favs: Vec<String>, rows: Vec<(String, Model)>, top: i32, at: Option<usize>, list: Rect }
fn key(h: &str, m: &str) -> String { format!("{h}:{m}") }
/// A model's name, and whose it is: "Model · Provider", or "Vendor: Model".
pub fn parts(a: &App, h: &str, m: &Model) -> (String, String) {
    if let Some((n, p)) = m.name.rsplit_once(" · ").filter(|x| !x.0.is_empty()) { return (n.into(), p.into()); }
    if a.agents.is_acp(h) || m.name.contains('/') { let s = models::clean(&m.name, false); return s.split_once(": ").filter(|x| (2..=24).contains(&x.0.len())).map(|x| (x.1.trim().to_owned(), x.0.to_owned())).unwrap_or((s, String::new())); }
    (m.name.clone(), String::new())
}
impl Picker {
    pub fn new(a: &mut App, chat: &str) -> Picker {
        let favs: Vec<String> = tv_core::store::json(FAVS).and_then(|v| Some(v.as_array()?.iter().filter_map(|x| x.as_str().map(Into::into)).collect())).unwrap_or_default(); let now = a.pick_of(chat);
        let from = if !favs.is_empty() || !a.agents.offered().contains(&now.harness) { String::new() } else { now.harness.clone() };
        let mut p = Picker { chat: chat.into(), from, field: Field::default(), favs, rows: vec![], top: 0, at: None, list: Rect::default() }; p.fill(a); a.model_levels(&now.harness, &now.model); p
    }
    fn starred(&self, a: &App) -> Vec<(String, Model)> { a.agents.offered().into_iter().flat_map(|h| a.agents.models(&h).into_iter().filter(|m| self.favs.contains(&key(&h, &m.id))).map(|m| (h.clone(), m)).collect::<Vec<_>>()).collect() }
    /// What the list shows: a search looks through every agent.
    fn fill(&mut self, a: &mut App) {
        let q = self.field.text.trim().to_lowercase(); let cwd = a.chat_cwd(&self.chat);
        for h in ["opencode", "antigravity", "zcode"] { if h == "zcode" || !q.is_empty() || self.from == h || self.from.is_empty() && self.favs.iter().any(|f| f.starts_with(&format!("{h}:"))) { a.load_models(h, &cwd, false); } }
        self.rows = if q.is_empty() && self.from.is_empty() { self.starred(a) } else { a.agents.offered().into_iter().filter(|h| !q.is_empty() || *h == self.from).flat_map(|h| { let n = a.agents.name(&h).to_owned(); a.agents.models(&h).into_iter().filter(|m| q.is_empty() || format!("{} {n} {}", m.name, m.id).to_lowercase().contains(&q)).map(|m| (h.clone(), m)).collect::<Vec<_>>() }).collect() };
        if self.at.is_some_and(|i| i >= self.rows.len()) { self.at = None; }
    }
    fn set(&mut self, a: &mut App, f: impl FnOnce(&mut models::Pick)) { let mut p = a.pick_of(&self.chat); f(&mut p); a.set_pick(&self.chat, p); }
    fn choose(&mut self, a: &mut App, i: usize) { let Some((h, m)) = self.rows.get(i).cloned() else { return }; self.take(a, &h, &m.id); }
    fn take(&mut self, a: &mut App, h: &str, m: &str) { self.set(a, |p| { p.harness = h.into(); p.model = m.into(); }); a.model_levels(h, m); }
    fn show(&mut self, k: f32) { if let Some(i) = self.at { let (y, h) = ((i as f32 * 36.0 * k) as i32, (36.0 * k) as i32); self.top = self.top.min(y).max(y + h - self.list.h); } }
}
impl Sheet for Picker {
    fn picks(&self, chat: &str) -> bool { self.chat == chat }
    fn searching(&self) -> bool { true }
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let one = p.one(); let clip = cv.clip; let (sw, sh) = a.size; let now = a.pick_of(&self.chat);
        let chip = a.hits.iter().rev().find(|h| if self.chat == PAGES { matches!(h.1, Hit::Pilot(_, 4)) } else { h.1 == Hit::Chat(self.chat.clone(), On::Btn("model")) }).map_or(Rect::new(sw - z(20.0), sh - z(60.0), 0, 0), |h| h.0);
        let narrow = sw < z(560.0); let (w, h) = (z(560.0).min(sw - z(16.0)), z(400.0).min(sh - z(16.0))); let r = Rect::new((chip.x + chip.w - w).min(sw - w - z(8.0)).max(z(8.0)), (chip.y - z(8.0) - h).max(z(8.0)), w, h);
        let ground = mix(t.bg, t.fg, 0.055); let hot = mix(ground, t.fg, 0.06); let dip = mix(t.bg, t.fg, 0.06); let line = mix(ground, t.fg, 0.09);
        a.hits.push((Rect::new(0, 0, sw, sh), Hit::Outside)); a.hits.push((r, Hit::Sheet(0))); cv.shadow(r, 19.0 * k, 32.0 * k, z(12.0), 0.35); cv.round(r, 19.0 * k, ground, 1.0, 4.0);
        let pages = self.chat == PAGES; let (fast, ultra) = a.agents.can(&now); let (fast, ultra) = (fast && !(pages && now.harness == "claude"), ultra && !pages); let foot = if pages && !fast { one } else { z(48.0) }; let (x0, y0, bottom) = (r.x + one, r.y + one, r.y + r.h - foot); let rail = z(52.0); let side = if narrow { 0 } else { z(190.0) }; let mid = r.x + r.w - one - side;
        for x in [x0 + rail - one, mid] { if x < r.x + r.w - one { cv.fill(Rect::new(x, y0, one, bottom - y0), line); } } cv.fill(Rect::new(x0, bottom, r.w - 2 * one, one), line);
        // The agents.
        let mut y = y0 + z(8.0); let ids: Vec<String> = std::iter::once(String::new()).chain(a.agents.offered()).collect();
        for (i, h) in ids.iter().enumerate() {
            let b = Rect::new(x0 + z(8.0), y, z(36.0), z(36.0)); y += z(42.0); if b.y + b.h > bottom { break; } let part = RAIL + i as u32; let on = self.from == *h; if on || p.on(part) { cv.round(b, 13.0 * k, hot, 1.0, 4.0); }
            if on { cv.fill(Rect::new(x0 + rail - z(2.0), b.y + z(6.0), z(2.0), z(24.0)), t.accent); } let c = if on || p.on(part) { t.fg } else { t.muted };
            if h.is_empty() { if on { if let Some(l) = a.logos.get("*star", z(16.0)) { cv.logo(b.x + z(10.0), b.y + z(10.0), z(16.0), l, c); } } else { cv.icon(b.x as f32 + 18.0 * k, b.y as f32 + 18.0 * k, icon("star"), 18.0 * k, c, false); } }
            else { let ink = a.agents.ink(h, c); match a.logos.get(a.agents.bin(h), z(18.0)) { Some(l) => cv.logo(b.x + z(9.0), b.y + z(9.0), z(18.0), l, ink), None => cv.icon(b.x as f32 + 18.0 * k, b.y as f32 + 18.0 * k, icon("robot"), 18.0 * k, ink, false) } }
            a.hits.push((b, Hit::Sheet(part)));
        }
        // The search, and the models.
        let m = Rect::new(x0 + rail + z(8.0), y0 + z(8.0), mid - x0 - rail - z(16.0), z(34.0)); cv.icon(m.x as f32 + 17.0 * k, m.y as f32 + 17.0 * k, SEARCH, 14.0 * k, t.muted, false); let base = m.y + z(21.6);
        if self.field.text.is_empty() { cv.text(m.x + z(32.0), base, "Search models…", REGULAR, 13.0 * k, 0x9ca3af); } crate::view::field(cv, &self.field, m.x + z(32.0), base, m.w - z(42.0), 13.0 * k, &t, k); cv.fill(Rect::new(m.x, m.y + m.h - one, m.w, one), line); a.hits.push((m, Hit::Sheet(1)));
        let l = Rect::new(m.x, m.y + z(40.0), m.w, bottom - m.y - z(48.0)); self.list = l; let step = z(36.0); let tall = self.rows.len() as i32 * step; let most = (tall - l.h).max(0); self.top = self.top.clamp(0, most); let wide = l.w - if most > 0 { z(6.0) } else { 0 };
        let quick: Vec<String> = self.starred(a).iter().take(9).map(|(h, m)| key(h, &m.id)).collect(); cv.clip = l.cut(&clip);
        for (i, (h, md)) in self.rows.iter().enumerate() {
            let b = Rect::new(l.x, l.y + i as i32 * step - self.top, wide, z(34.0)); if b.y + b.h < l.y || b.y > l.y + l.h { continue; } let (part, star) = (ROW + i as u32, STAR + i as u32); let over = p.on(part) || p.on(star) || self.at == Some(i); let on = now.harness == *h && now.model == md.id; if on || over { cv.round(b, 10.0 * k, hot, 1.0, 4.0); }
            let ink = a.agents.ink(h, t.fg); if let Some(g) = a.logos.get(a.agents.bin(h), z(16.0)) { cv.logo(b.x + z(10.0), b.y + z(9.0), z(16.0), g, ink); } else { cv.icon(b.x as f32 + 18.0 * k, b.y as f32 + 17.0 * k, icon("robot"), 16.0 * k, ink, false); }
            a.hits.push((b.cut(&cv.clip), Hit::Sheet(part))); let (name, whose) = parts(a, h, md); let kk = key(h, &md.id); let fav = self.favs.contains(&kk); let mut e = b.x + b.w - z(10.0);
            if let Some(n) = quick.iter().position(|q| *q == kk) { let s = format!("Ctrl+{}", n + 1); let sw = (s.len() as f32 * 6.3 * k) as i32 + z(14.0); let q = Rect::new(e - sw, b.y + z(8.0), sw, z(18.0)); cv.round(q, 6.0 * k, hot, 1.0, 4.0); cv.frame(q, 6.0 * k, k, t.border); mono(cv, q.x + z(7.0), q.y + z(12.6), sw, &s, 10.5 * k, t.dim); e = q.x - z(10.0); }
            let s = Rect::new(e - z(20.0), b.y + z(7.0), z(20.0), z(20.0)); if fav || over { if p.on(star) { cv.round(s, 6.0 * k, mix(hot, t.fg, 0.08), 1.0, 4.0); } if fav { if let Some(g) = a.logos.get("*star", z(13.0)) { cv.logo(s.x + z(3.5), s.y + z(3.5), z(13.0), g, crate::flow::warning(&t)); } } else { cv.icon(s.x as f32 + 10.0 * k, s.y as f32 + 10.0 * k, icon("star"), 13.0 * k, if p.on(star) { t.fg } else { t.dim }, false); } } a.hits.push((s.cut(&cv.clip), Hit::Sheet(star))); e = s.x - z(6.0);
            let hint = if a.agents.found.as_ref().is_some_and(|f| !f.get(a.agents.bin(h)).is_some_and(Option::is_some)) { "not installed" } else { &whose }; if !hint.is_empty() { let n = cv.width(hint, REGULAR, 11.0 * k).min(l.w / 3); cv.fit(e - n, b.y + z(21.0), n, hint, REGULAR, 11.0 * k, t.dim); e -= n + z(10.0); }
            let x = b.x + z(36.0); let wt = if on { MEDIUM } else { REGULAR }; let room = e - x - if on { z(23.0) } else { 0 }; let n = cv.width(&name, wt, 13.0 * k).min(room); cv.fit(x, b.y + z(21.6), room, &name, wt, 13.0 * k, t.fg); if on { cv.icon((x + n) as f32 + 16.5 * k, b.y as f32 + 17.0 * k, CHECK, 13.0 * k, t.muted, false); }
        }
        cv.fades(Rect { w: wide, ..l }, self.top, most, z(48.0).min(l.h / 2), ground); cv.clip = clip; cv.reel(l, self.top, z(49.0), z(49.0)); p.bar(cv, Rect { w: l.w + z(7.0), ..l }, self.top, most);
        let q = !self.field.text.trim().is_empty(); let o = &a.agents; let word = if !q && self.from == "opencode" && o.loading.contains("opencode") { "Loading OpenCode models…".into() } else if !q && self.from == "opencode" && o.failed.contains_key("opencode") { format!("Could not load OpenCode models: {} — click to retry", o.failed["opencode"]) } else if !self.rows.is_empty() { String::new() } else if !q && self.from.is_empty() { "Star a model to add it here".into() } else { "No models match".into() };
        if !word.is_empty() { let y = l.y + tall; let b = Rect::new(l.x, y, l.w, z(46.0)); if y < l.y + l.h { cv.fit(l.x + z(10.0), y + z(27.0), l.w - z(20.0), &word, REGULAR, 12.0 * k, t.dim); if word.ends_with("retry") { a.hits.push((b.cut(&l), Hit::Sheet(2))); } } }
        // How hard to think.
        if side > 0 {
            let s = Rect::new(mid + one + z(8.0), y0 + z(8.0), side - z(17.0), z(34.0)); let n = cv.text(s.x + z(10.0), s.y + z(21.2), "Reasoning", REGULAR, 12.0 * k, t.muted); let nm = a.agents.model_name(&now, true); let room = s.w - n.min(z(80.0)) - z(20.0); let w = cv.width(&nm, REGULAR, 12.0 * k).min(room); cv.fit(s.x + s.w - z(10.0) - w, s.y + z(21.2), w.max(1), &nm, REGULAR, 12.0 * k, t.dim);
            let l = a.agents.models(&now.harness); let cur = l.iter().find(|m| m.id == now.model).or(l.first()); let mut y = s.y + z(40.0);
            for (i, e) in cur.map(|m| m.efforts.clone()).unwrap_or_default().iter().enumerate() {
                let own = e != "default" && cur.is_some_and(|m| m.effort == *e); let on = now.effort == *e || own && now.effort == "default"; let b = Rect::new(s.x, y, s.w, z(34.0)); y += z(36.0); if b.y + b.h > bottom { break; } let part = LEVEL + i as u32; if on || p.on(part) { cv.round(b, 10.0 * k, hot, 1.0, 4.0); }
                let l = if e == "none" { "Reasoning off".into() } else { models::effort_name(e) }; cv.text(b.x + z(10.0), b.y + z(21.6), &l, if on { MEDIUM } else { REGULAR }, 13.0 * k, t.fg); let mut e = b.x + b.w - z(10.0); if on { cv.icon(e as f32 - 6.5 * k, b.y as f32 + 17.0 * k, CHECK, 13.0 * k, t.muted, false); e -= z(29.0); } if own { p.end(cv, e, b.y + z(21.0), "Default", if on { MEDIUM } else { REGULAR }, 11.0, t.dim); } a.hits.push((b, Hit::Sheet(part)));
            }
        }
        // Speed, Ultracode, and what it may do.
        let y = bottom + one + z(8.5); let mut x = r.x + z(11.0);
        if fast { let (a1, b1) = (cv.width("Standard", MEDIUM, 12.5 * k) + z(20.0), cv.width("Fast", MEDIUM, 12.5 * k) + z(38.0)); let all = Rect::new(x, y, a1 + b1 + z(6.0), z(30.0)); cv.round(all, 13.0 * k, dip, 1.0, 4.0); for (i, (w, on)) in [(a1, !now.fast), (b1, now.fast)].into_iter().enumerate() { let b = Rect::new(all.x + z(2.0) + if i == 1 { a1 + z(2.0) } else { 0 }, y + z(2.0), w, z(26.0)); let part = 5 + i as u32; if on { cv.round(b, 10.0 * k, hot, 1.0, 4.0); } let c = if on || p.on(part) { t.fg } else { t.muted }; let mut tx = b.x + z(10.0); if i == 1 { cv.icon(tx as f32 + 6.5 * k, b.y as f32 + 13.0 * k, icon("lightning"), 13.0 * k, c, false); tx += z(18.0); } cv.text(tx, b.y + z(17.4), ["Standard", "Fast"][i], MEDIUM, 12.5 * k, c); a.hits.push((b, Hit::Sheet(part))); } x += all.w + z(8.0); }
        if ultra { let b = Rect::new(x, y, cv.width("Ultracode", MEDIUM, 12.5 * k) + z(40.0), z(30.0)); let c = if now.ultra { t.accent } else if p.on(7) { t.fg } else { t.muted }; cv.round(b, 13.0 * k, if now.ultra { mix(t.bg, t.accent, 0.16) } else { dip }, 1.0, 4.0); cv.icon(b.x as f32 + 17.0 * k, b.y as f32 + 15.0 * k, icon("infinity"), 14.0 * k, c, false); cv.text(b.x + z(30.0), b.y + z(19.4), "Ultracode", MEDIUM, 12.5 * k, c); a.hits.push((b, Hit::Sheet(7))); }
        if let Some(q) = a.agents.access(&now.harness).iter().find(|x| x.0 == now.access && !pages) { let n = cv.width(q.1, REGULAR, 12.5 * k); let b = Rect::new(r.x + r.w - z(11.0) - n - z(58.0), y, n + z(58.0), z(30.0)); let c = if q.1 == "Full access" { t.error } else if p.on(8) { t.fg } else { t.muted }; if p.on(8) { cv.round(b, 10.0 * k, hot, 1.0, 4.0); } cv.icon(b.x as f32 + 15.0 * k, b.y as f32 + 15.0 * k, icon(q.2), 14.0 * k, c, false); cv.text(b.x + z(30.0), b.y + z(19.4), q.1, REGULAR, 12.5 * k, c); cv.icon((b.x + b.w) as f32 - 13.0 * k, b.y as f32 + 15.0 * k, icon("caret-up"), 10.0 * k, t.dim, false); a.hits.push((b, Hit::Sheet(8))); }
        p.edge(cv, r);
    }
    fn click(&mut self, a: &mut App, part: u32, _n: u8) -> bool {
        match part {
            2 => { let c = a.chat_cwd(&self.chat); a.load_models("opencode", &c, true); } 5 | 6 => self.set(a, |p| p.fast = part == 6), 7 => self.set(a, |p| p.ultra = !p.ultra),
            8 => { let now = a.pick_of(&self.chat); let l = a.agents.access(&now.harness).iter().map(|x| Item { on: x.0 == now.access, danger: x.1 == "Full access", ..Item::new(icon(x.2), x.1, crate::app::Act::Sheet(format!("access:{}", x.0))) }).collect(); let r = a.hits.iter().rev().find(|h| h.1 == Hit::Sheet(8)).map_or(a.pointer(), |h| (h.0.x + h.0.w, h.0.y - a.z(6.0))); a.open_items(Menu { up: true, right: true, pick: true, ..Menu::new(r, l) }); }
            STAR.. => { if let Some((h, m)) = self.rows.get((part - STAR) as usize) { let k = key(h, &m.id); if !self.favs.contains(&k) { self.favs.push(k); } else { self.favs.retain(|f| *f != k); } tv_core::store::set_json(FAVS, &json!(self.favs)); self.fill(a); } }
            ROW.. => { self.at = None; self.choose(a, (part - ROW) as usize); }
            LEVEL.. => { let now = a.pick_of(&self.chat); let l = a.agents.models(&now.harness); if let Some(m) = l.iter().find(|m| m.id == now.model).or(l.first()) { if let Some(e) = m.efforts.get((part - LEVEL) as usize) { let e = if *e == m.effort { "default".into() } else { e.clone() }; self.set(a, |p| p.effort = e); } } }
            RAIL.. => { let i = (part - RAIL) as usize; self.from = if i == 0 { String::new() } else { a.agents.offered().get(i - 1).cloned().unwrap_or_default() }; self.field = Field::default(); self.top = 0; self.at = None; self.fill(a); }
            _ => {}
        }
        true
    }
    fn key(&mut self, a: &mut App, e: &KeyEvent, m: ModifiersState) -> bool {
        let n = self.rows.len();
        match &e.logical_key {
            Key::Named(NamedKey::Escape) => return false,
            Key::Character(c) if m.control_key() && !m.alt_key() && !m.shift_key() && c.parse::<usize>().is_ok_and(|i| i > 0) => { if let Some((h, m)) = self.starred(a).get(c.parse::<usize>().unwrap() - 1).cloned() { self.take(a, &h, &m.id); } }
            Key::Named(NamedKey::ArrowDown) if n > 0 => { self.at = Some(self.at.map_or(0, |i| (i + 1) % n)); self.show(a.scale); } Key::Named(NamedKey::ArrowUp) if n > 0 => { self.at = Some(self.at.map_or(0, |i| (i + n - 1) % n)); self.show(a.scale); }
            Key::Named(NamedKey::Enter) => self.choose(a, self.at.unwrap_or(0)),
            _ => { let was = self.field.text.clone(); self.field.key(e, m); if self.field.text != was { self.top = 0; self.at = None; self.fill(a); } }
        }
        true
    }
    fn typing(&mut self) -> Option<&mut Field> { Some(&mut self.field) }
    fn text(&mut self, a: &mut App, t: &str) { self.field.put(t); self.top = 0; self.at = None; self.fill(a); }
    fn did(&mut self, a: &mut App, what: &str) -> bool { if let Some(x) = what.strip_prefix("access:") { self.set(a, |p| p.access = x.into()); } true }
    fn told(&mut self, a: &mut App, what: &str, _v: Value) { if what == "models" { self.fill(a); } }
    fn wheel(&mut self, a: &mut App, by: i32) { let m = a.scroll_at; if self.list.has(m.0, m.1) { self.top -= by; } }
    fn tip(&self, a: &App, part: u32) -> Option<String> { Some(match part { 7 => "Ultracode: Claude Code's deepest coding mode".into(), 8 => "Permissions for the next agent the chat starts".into(), RAIL => "Favorites".into(), STAR.. => if self.rows.get((part - STAR) as usize).is_some_and(|(h, m)| self.favs.contains(&key(h, &m.id))) { "Remove from favorites" } else { "Add to favorites" }.into(), ROW.. => self.rows.get((part - ROW) as usize)?.1.name.clone(), RAIL..LEVEL => a.agents.name(a.agents.offered().get((part - RAIL) as usize - 1)?).to_owned(), _ => return None }) }
}

impl App {
    /// Ask an agent which models it has: OpenCode for every folder and at most once a minute, the others once.
    pub fn load_models(&mut self, h: &str, cwd: &str, force: bool) {
        let bin = match &self.agents.found { Some(f) => match f.get(self.agents.bin(h)) { Some(Some(b)) => b.clone(), _ => return }, None => return };
        let k = if h == "opencode" { format!("{h} {cwd}") } else { h.to_owned() }; let age = Duration::from_secs(match h { "opencode" => 60, "zcode" => 10, _ => u64::MAX / 4 });
        if self.agents.loading.contains(h) || !force && self.agents.asked_at.get(&k).is_some_and(|t| t.elapsed() < age) { return; }
        if self.agents.is_acp(h) && !force && !self.agents.models(h).iter().all(|m| m.id == "default") { return; }
        self.agents.loading.insert(h.into()); self.agents.failed.remove(h); self.agents.asked_at.insert(k, Instant::now()); let (h, cwd) = (h.to_owned(), cwd.to_owned());
        std::thread::spawn(move || {
            let ask = || crate::chat::sdk("chat-sdk:models", &[json!(h), json!(bin), json!(cwd)]); let mut r = ask(); if r.is_err() && h == "opencode" { std::thread::sleep(Duration::from_millis(1200)); r = ask(); }
            let why = match &r { Err(e) => e.clone(), Ok(v) if h == "opencode" && v.as_array().is_none_or(Vec::is_empty) => "No models from connected OpenCode providers".into(), _ => String::new() };
            crate::tell(crate::Ev::Chat(String::new(), "models", json!({ "harness": h, "cwd": cwd, "models": r.unwrap_or_default(), "why": why })));
        });
    }
    /// The levels of one model of an agent that has to be asked about each.
    pub fn model_levels(&mut self, h: &str, m: &str) {
        if !self.agents.is_acp(h) || m == "default" || m.is_empty() { return; } let k = format!("{h}:{m}"); if self.agents.asked_at.contains_key(&k) { return; } self.agents.asked_at.insert(k, Instant::now()); let (h, m) = (h.to_owned(), m.to_owned());
        std::thread::spawn(move || if let Ok(v) = crate::chat::sdk("chat-sdk:model-efforts", &[json!(h), json!(m)]) { crate::tell(crate::Ev::Chat(String::new(), "levels", json!({ "harness": h, "model": m, "v": v }))); });
    }
    /// The models of Codex, from the file it keeps.
    pub fn codex_models(&mut self) { std::thread::spawn(|| if let Ok(v) = api("chat:models", &[]) { if v["codex"].as_array().is_some_and(|l| !l.is_empty()) { crate::tell(crate::Ev::Chat(String::new(), "models", json!({ "harness": "codex", "models": v["codex"], "cwd": "" }))); } }); }
}
