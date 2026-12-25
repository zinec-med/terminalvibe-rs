//! An agent asks for a secret: the user types it here, and it stays in this program's memory. The agent only ever learns
//! the name of the variable that holds it.
use crate::app::{App, Field, Hit};
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::sheet::{Pen, Sheet};
use crate::theme::mix;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

const NAME: u32 = 1; const VALUE: u32 = 2; const EYE: u32 = 3; const DENY: u32 = 4; const GIVE: u32 = 5;
const INK: u32 = 0x0d1017;
/// Whether the window is there. (Another may have taken its place: then it comes back.)
static SHOWN: AtomicBool = AtomicBool::new(false);
pub struct Secret { id: String, from: String, reason: String, name: Field, value: Field, show: bool, on: u32, keys: bool, fields: [Rect; 2] }
impl Drop for Secret { fn drop(&mut self) { wipe(&mut self.value.text); SHOWN.store(false, SeqCst); } }
/// Nothing of it stays behind in memory that is given back.
fn wipe(t: &mut String) { unsafe { for b in t.as_bytes_mut() { std::ptr::write_volatile(b, 0); } } t.clear(); }
fn wrong(name: &str) -> String {
    if name.is_empty() { return "Enter a variable name".into(); }
    if !tv_core::secrets::is_env_name(name) { return "Use letters, digits, and _ (start with a letter or _)".into(); }
    if tv_core::secrets::check_name(&json!(name)).is_err() { return format!("{name} is reserved"); } String::new()
}
fn whole(t: &str) -> Field { Field { text: t.into(), cur: t.len(), all: false, ..Default::default() } }
impl Secret {
    /// Who asks: the workspace, and the chat or terminal.
    fn from(a: &App, v: &Value) -> String { let pane = v["paneId"].as_str().unwrap_or("").to_owned(); let found = a.model.ws.iter().find_map(|w| w.tab(&pane).map(|t| { let chat = a.chats.get(&pane).and_then(|_| a.chat_of(&pane)["title"].as_str().map(str::to_owned)).filter(|t| !t.is_empty()); let l = w.label(); format!("{}{}", if l.is_empty() { String::new() } else { format!("{l} \u{b7} ") }, chat.unwrap_or(t.label().into())) })); found.unwrap_or(if pane.is_empty() { "External process" } else { "Agent" }.into()) }
    fn new(a: &App, v: &Value) -> Secret {
        let s = |k: &str| v[k].as_str().unwrap_or("").to_owned();
        SHOWN.store(true, SeqCst); let mut value = Field { once: true, ..Field::default() }; value.text.reserve(8192);
        Secret { id: s("id"), from: Secret::from(a, v), reason: s("reason"), name: whole(&s("name")), value, show: false, on: VALUE, keys: false, fields: Default::default() }
    }
    fn ready(&self) -> bool { wrong(self.name.text.trim()).is_empty() && !self.value.text.is_empty() }
    /// False: it is answered, and closes.
    fn answer(&mut self, a: &mut App, yes: bool) -> bool {
        if yes && !self.ready() { return true; } a.secrets.retain(|v| v["id"].as_str() != Some(&self.id));
        let mut v = json!({ "id": self.id, "approved": yes }); if yes { v["name"] = json!(self.name.text.trim()); v["value"] = json!(self.value.text); } tv_core::control::secret_resolve(&v); if let Value::String(t) = &mut v["value"] { wipe(t); } false
    }
    fn does(&mut self, a: &mut App, part: u32) -> bool { match part { EYE => { self.show = !self.show; self.on = VALUE; true } DENY => self.answer(a, false), GIVE => self.answer(a, true), _ => true } }
    fn field(&mut self) -> Option<&mut Field> { match self.on { NAME => Some(&mut self.name), VALUE => Some(&mut self.value), _ => None } }
}
impl App {
    /// What agents wait for, as the phone asks for it.
    pub fn secrets_told(&self) -> Value { self.secrets.iter().map(|v| json!({ "id": v["id"], "from": Secret::from(self, v), "reason": v["reason"], "name": v["name"] })).collect() }
    /// The phone's answer. The secret goes to the agent's program alone, as one typed here does.
    pub fn secret_given(&mut self, id: &str, name: &str, value: String, yes: bool) -> Result<(), String> {
        if !self.secrets.iter().any(|v| v["id"] == id) { return Err("It was answered already".into()); } let mut value = value; if yes { let e = wrong(name.trim()); if !e.is_empty() { return Err(e); } if value.is_empty() { return Err("Enter a secret value".into()); } }
        self.secrets.retain(|v| v["id"] != id); let mut v = json!({ "id": id, "approved": yes }); if yes { v["name"] = json!(name.trim()); v["value"] = json!(value); } tv_core::control::secret_resolve(&v); if let Value::String(t) = &mut v["value"] { wipe(t); } wipe(&mut value);
        let gone = format!("secret-gone:{id}"); self.sheet(|s, a| s.did(a, &gone)); self.all = true; Ok(())
    }
    pub fn secret_asked(&mut self, v: Value) { self.secrets.push(v); self.all = true; }
    /// Shows what is asked for, one after the other. What it covered comes back.
    pub fn secrets_tick(&mut self) {
        if SHOWN.load(SeqCst) || self.dialog.is_some() { return; }
        if let Some(v) = self.secrets.first().cloned() { if let Some(s) = self.sheet.take() { self.under = Some(s); } let s = Secret::new(self, &v); self.open_sheet(Box::new(s)); self.caret(); }
        else if self.sheet.is_none() { if let Some(s) = self.under.take() { self.sheet = Some(s); self.all = true; } } else { self.under = None; }
    }
}
impl Sheet for Secret {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let one = p.one(); let wide = 440f32.min(a.size.0 as f32 / k - 32.0); let room = z(wide - 38.0);
        let why = if self.reason.is_empty() { vec![] } else { crate::view::wrap(cv, &self.reason, room, 13.0 * k) }; let note = crate::view::wrap(cv, "Stored in memory for this session only. The agent receives only the variable name, never the secret value.", room, 11.5 * k);
        let tall = 2.0 + 18.0 + 20.0 + if why.is_empty() { 0.0 } else { 8.0 + 19.0 * why.len() as f32 } + 2.0 * (12.0 + 56.0) + 12.0 + 16.0 * note.len() as f32 + 16.0 + 45.0;
        let r = p.page(a, cv, wide, tall, 16.0); let (x, w) = (r.x + z(19.0), r.w - z(38.0)); let right = x + w; let mut y = r.y + z(19.0);
        let say = |cv: &mut Canvas, l: &[(String, bool)], x: i32, base: i32, s: f32, c: u32| { let mut x = x; for (t, b) in l { x += cv.text(x, base, t, if *b { MEDIUM } else { REGULAR }, s, c); } };
        cv.icon(x as f32 + 8.0 * k, y as f32 + 10.0 * k, icon("lock"), 16.0 * k, t.muted, false); let n = cv.text(x + z(24.0), y + z(14.9), "Secret request", SEMIBOLD, 14.0 * k, t.fg); let mut end = right;
        if a.secrets.len() > 1 { let l = format!("1 of {}", a.secrets.len()); let n = cv.width(&l, MEDIUM, 11.0 * k) + z(12.0); let b = Rect::new(end - n, y, n, z(20.0)); cv.round(b, 6.0 * k, t.hover, 1.0, 4.0); cv.text(b.x + z(6.0), b.y + z(13.9), &l, MEDIUM, 11.0 * k, t.dim); end = b.x - z(8.0); }
        let from = x + z(24.0) + n + z(8.0); let n = cv.width(&self.from, REGULAR, 12.0 * k).min(end - from); cv.fit(end - n, y + z(14.2), n + one, &self.from, REGULAR, 12.0 * k, t.dim); y += z(20.0);
        if !why.is_empty() { y += z(8.0); for l in &why { say(cv, l, x, y + z(14.1), 13.0 * k, t.muted); y += z(19.0); } }
        for i in 0..2usize {
            y += z(12.0); cv.text(x, y + z(12.3), ["Variable name", "Secret value"][i], MEDIUM, 12.0 * k, t.muted); let b = Rect::new(x, y + z(22.0), w, z(34.0)); self.fields[i] = b; let part = [NAME, VALUE][i]; let on = self.on == part || i == 1 && self.on == EYE;
            if on { cv.frame(b.inset(-z(3.0)), 13.0 * k, 3.0 * k, mix(t.bg, t.accent, 0.22)); } cv.round(b, 10.0 * k, mix(t.bg, t.fg, 0.03), 1.0, 4.0); cv.frame(b, 10.0 * k, k, if on { t.accent } else { mix(t.bg, t.fg, 0.14) }); a.hits.push((b, Hit::Sheet(part)));
            let f = [&self.name, &self.value][i]; let size = [12.5, 13.0][i] * k; let step = 0.6 * size; let inner = Rect::new(b.x + z(11.0), b.y + one, b.w - if i == 1 { z(44.0) } else { z(22.0) }, b.h - 2 * one); let base = b.y + z(21.6); let mut shown: String = if i == 1 && !self.show { "\u{2022}".repeat(f.text.chars().count()) } else { f.text.clone() };
            if shown.is_empty() && i == 1 { cv.text(inner.x, base, "Enter secret value\u{2026}", REGULAR, 13.0 * k, t.dim); }
            let was = cv.clip; cv.clip = inner.cut(&was); if on && self.on == part { f.hush.set(i == 1 && !self.show); f.paint(cv, inner.x, base, inner.w, size, step, &t, k); } else { for (n, c) in shown.chars().enumerate() { let cx = inner.x as f32 + n as f32 * step; if cx > (inner.x + inner.w) as f32 { break; } cv.letter(cx.round() as i32, base, c, false, false, size, t.fg, inner.cut(&was)); } } cv.clip = was; if i == 1 { wipe(&mut shown); }
            if i == 1 { let e = Rect::new(b.x + b.w - z(31.0), b.y + z(4.0), z(26.0), z(26.0)); if p.on(EYE) { cv.round(e, 10.0 * k, t.hover, 1.0, 4.0); } if self.keys && self.on == EYE { cv.frame(e.inset(-z(2.0)), 12.0 * k, 2.0 * k, mix(t.bg, t.accent, 0.6)); } cv.icon(e.x as f32 + 13.0 * k, e.y as f32 + 13.0 * k, icon(if self.show { "eye-slash" } else { "eye" }), 14.0 * k, if p.on(EYE) { t.fg } else { t.muted }, false); a.hits.push((e, Hit::Sheet(EYE))); }
            y += z(56.0);
        }
        y += z(12.0); for l in &note { say(cv, l, x, y + z(12.0), 11.5 * k, t.dim); y += z(16.0); }
        // The foot.
        let foot = Rect::new(r.x, r.y + r.h - z(46.0), r.w, z(46.0)); let was = cv.clip; cv.clip = foot.cut(&was); cv.round(r, 19.0 * k, t.surface, 1.0, 4.0); cv.fill(Rect { h: one, ..foot }, t.line); cv.clip = was; p.edge(cv, r); let ready = self.ready(); let mut end = r.x + r.w - z(13.0);
        for (part, l) in [(GIVE, "Provide secret"), (DENY, "Deny")] {
            let n = cv.width(l, MEDIUM, 13.0 * k) + z(22.0); let b = Rect::new(end - n, foot.y + z(11.0), n, z(24.0)); let give = part == GIVE; if self.keys && self.on == part { cv.frame(b.inset(-z(4.0)), 13.0 * k, 2.0 * k, mix(t.surface, t.accent, 0.6)); }
            if give { let c = if p.on(part) && ready { mix(t.accent, 0xffffff, 0.15) } else { t.accent }; let d = if ready { 1.0 } else { 0.45 }; cv.round(b, 10.0 * k, mix(t.surface, c, d), 1.0, 4.0); cv.text(b.x + z(11.0), b.y + z(16.6), l, MEDIUM, 13.0 * k, mix(t.surface, INK, d)); } else { if p.on(part) { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } cv.frame(b, 10.0 * k, k, t.border); cv.text(b.x + z(11.0), b.y + z(16.6), l, MEDIUM, 13.0 * k, t.fg); }
            a.hits.push((b, Hit::Sheet(part))); end = b.x - z(8.0);
        }
        let e = wrong(self.name.text.trim()); if !e.is_empty() { cv.fit(x, foot.y + z(27.2), end - x, &e, REGULAR, 12.0 * k, t.error); }
    }
    fn tip(&self, _a: &App, part: u32) -> Option<String> { (part == EYE).then(|| if self.show { "Hide secret" } else { "Show secret" }.into()) }
    fn cursor(&self, _a: &App, part: u32) -> u8 { match part { NAME | VALUE => 1, 0 => 2, GIVE if !self.ready() => 2, _ => 0 } }
    fn click(&mut self, a: &mut App, part: u32, n: u8) -> bool {
        self.keys = false; if part != NAME && part != VALUE { return self.does(a, part); } self.on = part; let _ = (a, n); true
    }
    fn typing(&mut self) -> Option<&mut Field> { self.field() }
    /// It was answered on the phone.
    fn did(&mut self, _a: &mut App, what: &str) -> bool { what.strip_prefix("secret-gone:") != Some(&self.id) }
    fn text(&mut self, _a: &mut App, t: &str) { let t: String = t.chars().filter(|c| !c.is_control()).collect(); if let Some(f) = self.field() { f.put(&t); } }
    fn key(&mut self, a: &mut App, e: &KeyEvent, m: ModifiersState) -> bool {
        match &e.logical_key {
            Key::Named(NamedKey::Escape) => self.answer(a, false),
            Key::Named(NamedKey::Tab) => { self.keys = true; let l: &[u32] = if self.ready() { &[NAME, VALUE, EYE, DENY, GIVE] } else { &[NAME, VALUE, EYE, DENY] }; let i = l.iter().position(|p| *p == self.on).unwrap_or(0); self.on = l[(i + if m.shift_key() { l.len() - 1 } else { 1 }) % l.len()]; if let Some(f) = self.field() { f.all = !f.text.is_empty(); f.cur = f.text.len(); } true }
            Key::Named(NamedKey::Enter) => { let on = self.on; self.does(a, if on == DENY || on == EYE { on } else { GIVE }) }
            Key::Named(NamedKey::Space) if self.field().is_none() => { let on = self.on; self.does(a, on) }
            // What is hidden is not to be copied.
            Key::Character(c) if m.control_key() && matches!(c.to_lowercase().as_str(), "c" | "x") && self.on == VALUE && !self.show => true,
            _ => { if let Some(f) = self.field() { f.key(e, m); } true }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn names() { assert_eq!((wrong(""), wrong("A_B1"), wrong("path")), ("Enter a variable name".into(), String::new(), "path is reserved".into())); assert!(wrong("1a").starts_with("Use letters")); }
}
