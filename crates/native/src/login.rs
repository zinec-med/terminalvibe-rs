//! Signing in to an agent: Claude Code and Codex from a window of its own, the others in a terminal.
use crate::app::{App, Field};
use crate::chat::{api, later, now};
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::sheet::{ask, Pen, Sheet};
use crate::theme::mix;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

const SIGNED: &str = "tv-signed-in";
macro_rules! re { ($s:expr) => {{ static R: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new($s).unwrap()); &*R }} }
/// Claude Code says these as replies too, so they are looked for at the start.
pub fn claude_needs(t: &str) -> bool { re!(r"(?i)^\s*(?:API Error:\s*)?(?:Failed to authenticate\b|401\b.*authentication_error|OAuth token (?:has expired|revoked)\b|Not logged in\b|[^\n]{0,160}· Please run /login\s*$)").is_match(t) }
/// An agent's error that a sign-in mends.
pub fn needs(t: &str) -> bool { claude_needs(t) || re!(r"(?i)\bnot (?:logged|signed) in\b|\b(?:authentication|login|sign-in) (?:is )?required\b|unexpected status 401\b|\b401 unauthorized\b|\btoken (?:has expired|could not be refreshed)\b|\b(?:log|sign) in again\b").is_match(t) }
/// When each agent was last signed in from here: errors from before that no longer offer it.
pub fn signed() -> Value { tv_core::store::json(SIGNED).filter(Value::is_object).unwrap_or(json!({})) }
pub fn call(h: &str, name: &str) -> String { if h == "claude" { "Claude".into() } else { name.into() } }
/// An error as it may stand in a reply: without the agent's name, on one line, its start.
pub fn needle(t: &str) -> String { let t = t.split_once(": ").map_or(t, |x| x.1); let t = t.strip_suffix('…').unwrap_or(t); t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect() }
/// "Please merge GitHub PR #12 (…)": which one.
pub fn merge_of(t: &str) -> Option<String> { re!(r"^Please merge GitHub PR #(\d+) \(https://[^\s)]+\)\. If GitHub blocks the merge, tell me why\.(?s:\s*<terminalvibe_context .*</terminalvibe_context>)?$").captures(t).map(|c| c[1].into()) }

impl App {
    pub fn sign_in_to(&mut self, h: &str) {
        let name = self.agents.name(h).to_owned(); let bin = self.agents.found.as_ref().and_then(|f| f.get(self.agents.bin(h)).cloned().flatten()).unwrap_or(self.agents.bin(h).to_owned());
        let args: &[&str] = match h { "claude" | "codex" => { let l = Login::new(h, &call(h, &name), &bin); return self.open_sheet(Box::new(l)); } "opencode" => &["auth", "login"], "antigravity" => &[], "cursor-agent" => &["login"],
            _ if self.agents.is_acp(h) => { let h = h.to_owned(); return later("", "acp-login", move || { let c = tv_core::providers::load(); let mut v = c[&h].clone(); if !v.is_object() { v = json!({}); } if v["agentId"].is_null() { v["agentId"] = json!(h); } json!([name, tv_core::acp::login(&v, &tv_core::util::env())]) }); }
            _ => return self.oops(&format!("{name} has no sign-in command")) };
        self.sign_in(&name, &bin, &args.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    }
    pub fn acp_login(&mut self, v: &Value) { let n = v[0].as_str().unwrap_or(""); let args: Vec<String> = v[1]["args"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_owned)).collect(); match v[1]["file"].as_str() { Some(f) => self.sign_in(n, f, &args), None => self.toast(crate::toasts::Toast::new(crate::toasts::Kind::Bad, &format!("No sign-in command found for {n}")).more("Add the provider API key under Environment instead.")) } }
    fn oops(&mut self, t: &str) { self.toast(crate::toasts::Toast::new(crate::toasts::Kind::Bad, t)); }
    /// Its idle agents are still on the old login: the next message starts them anew.
    fn signed_in(&mut self, h: &str, name: &str) {
        let mut v = signed(); v[h] = json!(now()); tv_core::store::set_json(SIGNED, &v); let l: Vec<String> = self.chats.iter().filter(|c| c.1.live.as_ref().is_some_and(|l| !l.busy && l.harness == h)).map(|c| c.0.clone()).collect(); for id in l { self.end_agent(&id); }
        for c in self.chats.values_mut() { c.stale = true; c.news = true; } self.say(&format!("Signed in to {name}")); self.ask_limits(true); self.all = true;
    }
}

const CODE: u32 = 1; const SUBMIT: u32 = 2; const CANCEL: u32 = 3; const MAIN: u32 = 4;
/// `n`: which try the answers belong to. `spins`: it waits for something.
pub struct Login { h: String, name: String, bin: String, code: Field, asks: bool, url: bool, text: String, bad: bool, sent: bool, over: bool, on: u32, n: u32 }
impl Login {
    fn new(h: &str, name: &str, bin: &str) -> Login { let mut l = Login { h: h.into(), name: name.into(), bin: bin.into(), code: Field::default(), asks: false, url: false, text: String::new(), bad: false, sent: false, over: false, on: MAIN, n: 0 }; l.run(); l }
    fn run(&mut self) { self.n += 1; let (n, h, b) = (self.n, self.h.clone(), self.bin.clone()); (self.url, self.bad, self.asks, self.sent) = (false, false, false, false); self.text = "Opening your browser…".into(); ask("start", move || json!([n, api("agent-login:start", &[json!(h), json!(b)]).unwrap_or_else(|e| json!({ "error": e }))])); }
    fn send(&mut self) { let t = self.code.text.trim().to_owned(); if t.is_empty() || !self.asks || self.sent { return; } std::thread::spawn(move || { let _ = api("agent-login:code", &[json!(t)]); }); self.sent = true; self.text = "Checking the code…".into(); }
    fn ended(&mut self, a: &mut App, v: &Value) { if v["ok"] == true { self.over = true; let (h, n) = (self.h.clone(), self.name.clone()); a.signed_in(&h, &n); } else { self.bad = true; self.asks = false; self.code = Field::default(); self.text = v["error"].as_str().unwrap_or("Sign-in did not finish.").into(); self.on = MAIN; } }
    fn stops(&self) -> Vec<u32> { let mut l = vec![]; if self.asks { l.push(CODE); if !self.code.text.trim().is_empty() && !self.sent { l.push(SUBMIT); } } l.push(CANCEL); if self.url || self.bad { l.push(MAIN); } l }
}
impl Drop for Login { fn drop(&mut self) { if !self.over { std::thread::spawn(|| { let _ = api("agent-login:cancel", &[]); }); } } }
impl Sheet for Login {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let one = p.one(); let tw = z(358.0).min(a.size.0 - z(74.0)); let flat = |l: Vec<(String, bool)>| l.into_iter().map(|p| p.0).collect::<String>();
        let text = crate::view::wrap(cv, "Finish signing in in your browser, then come back here.", tw, 13.0 * k); let stat = crate::view::wrap(cv, &self.text, tw - z(22.0), 12.0 * k); let form = if self.asks { z(48.0) } else { 0 };
        let h = z(113.0) + text.len() as i32 * z(20.0) + form + stat.len() as i32 * z(20.0) + z(65.0); let r = p.page(a, cv, 400.0, h as f32 / k, 16.0); let g = t.surface; cv.round(r, 19.0 * k, g, 1.0, 4.0); let x = r.x + z(21.0); let w = r.w - z(42.0);
        let b = Rect::new(x, r.y + z(21.0), z(36.0), z(36.0)); cv.round(b, 18.0 * k, t.hover, 1.0, 2.0); let ink = a.agents.ink(&self.h, t.fg); crate::usage::mark(a, cv, &self.h, b.x + z(9.0), b.y + z(9.0), z(18.0), ink);
        cv.text(x, r.y + z(89.2), &format!("Sign in to {}", self.name), SEMIBOLD, 15.0 * k, t.fg); let mut y = r.y + z(101.0); for l in text { cv.text(x, y + z(14.6), &flat(l), REGULAR, 13.0 * k, t.muted); y += z(20.0); }
        let ring = |cv: &mut Canvas, b: Rect, on: bool| if on { cv.frame(b.inset(-z(4.0)), 14.0 * k, 2.0 * k, mix(g, t.accent, 0.6)); };
        if self.asks {
            y += z(16.0); let ready = !self.code.text.trim().is_empty() && !self.sent; let n = cv.width("Submit", MEDIUM, 13.0 * k) + z(26.0); let s = Rect::new(x + w - n, y, n, z(32.0)); let f = Rect::new(x, y, w - n - z(8.0), z(32.0)); let on = self.on == CODE;
            if on { cv.frame(f.inset(-z(3.0)), 13.0 * k, 3.0 * k, mix(g, t.accent, 0.22)); } cv.round(f, 10.0 * k, mix(t.bg, t.fg, 0.03), 1.0, 4.0); cv.frame(f, 10.0 * k, k, if on { t.accent } else { t.border });
            let base = f.y + z(20.6); if self.code.text.is_empty() { cv.fit(f.x + z(13.0), base, f.w - z(26.0), "If the page shows a code, paste it here", REGULAR, 13.0 * k, t.dim); } if on { crate::view::field(cv, &self.code, f.x + z(13.0), base, f.w - z(26.0), 13.0 * k, &t, k); } else { cv.fit(f.x + z(13.0), base, f.w - z(26.0), &self.code.text, REGULAR, 13.0 * k, t.fg); } a.hits.push((f, crate::app::Hit::Sheet(CODE)));
            ring(cv, s, self.on == SUBMIT); if ready && p.on(SUBMIT) { cv.round(s, 10.0 * k, t.hover, 1.0, 4.0); } let dim = |c| if ready { c } else { mix(g, c, 0.5) }; cv.frame(s, 10.0 * k, k, dim(t.border)); cv.text(s.x + z(13.0), s.y + z(20.6), "Submit", MEDIUM, 13.0 * k, dim(t.fg)); if ready { a.hits.push((s, crate::app::Hit::Sheet(SUBMIT))); } y += z(32.0);
        }
        y += z(12.0); let mid = y + stat.len() as i32 * z(20.0) / 2; if self.bad { cv.icon(x as f32 + 7.0 * k, mid as f32, icon("warning-circle"), 14.0 * k, t.error, false); } else { crate::shelf::spinner(cv, Rect::new(x, mid - z(7.0), z(14.0), z(14.0)), t.muted, crate::shelf::turn()); }
        for l in stat { cv.text(x + z(22.0), y + z(14.2), &flat(l), REGULAR, 12.0 * k, if self.bad { t.error } else { t.muted }); y += z(20.0); }
        let f = Rect::new(r.x, r.y + r.h - z(45.0), r.w, z(45.0)); let was = cv.clip; cv.clip = f.cut(&was); let low = mix(g, t.fg, 0.04); cv.round(r, 19.0 * k, low, 1.0, 4.0); cv.fill(Rect { h: one, ..f }, t.line); cv.clip = was;
        let ready = self.url || self.bad; let l = if self.bad { "Try again" } else { "Open browser again" }; let n = cv.width(l, MEDIUM, 13.0 * k) + z(22.0); let o = Rect::new(r.x + r.w - z(13.0) - n, f.y + z(10.5), n, z(24.0)); let dark = |c| if ready { c } else { mix(low, c, 0.5) };
        ring(cv, o, ready && self.on == MAIN); cv.round(o, 10.0 * k, dark(if ready && p.on(MAIN) { mix(t.accent, 0xffffff, 0.15) } else { t.accent }), 1.0, 4.0); cv.text(o.x + z(11.0), o.y + z(16.6), l, MEDIUM, 13.0 * k, 0x0d1017); if ready { a.hits.push((o, crate::app::Hit::Sheet(MAIN))); }
        let n = cv.width("Cancel", MEDIUM, 13.0 * k) + z(22.0); let c = Rect::new(o.x - z(8.0) - n, o.y, n, z(24.0)); ring(cv, c, self.on == CANCEL); if p.on(CANCEL) { cv.round(c, 10.0 * k, t.hover, 1.0, 4.0); } cv.frame(c, 10.0 * k, k, t.border); cv.text(c.x + z(11.0), c.y + z(16.6), "Cancel", MEDIUM, 13.0 * k, t.fg); a.hits.push((c, crate::app::Hit::Sheet(CANCEL))); p.edge(cv, r);
    }
    fn click(&mut self, _a: &mut App, part: u32, n: u8) -> bool { match part { CODE => { self.on = CODE; if n > 1 { self.code.all = !self.code.text.is_empty(); } } SUBMIT => self.send(), CANCEL => return false, MAIN if self.bad => self.run(), MAIN => { std::thread::spawn(|| { let _ = api("agent-login:open", &[]); }); } _ => {} } true }
    fn typing(&mut self) -> Option<&mut Field> { (self.on == CODE).then_some(&mut self.code) }
    fn text(&mut self, _a: &mut App, t: &str) { if self.asks && !self.sent { self.on = CODE; self.code.put(t.trim()); } }
    fn key(&mut self, a: &mut App, e: &KeyEvent, m: ModifiersState) -> bool {
        match &e.logical_key { Key::Named(NamedKey::Escape) => return false, Key::Named(NamedKey::Tab) => { let l = self.stops(); let i = l.iter().position(|x| *x == self.on).unwrap_or(0); self.on = l[(i + if m.shift_key() { l.len() - 1 } else { 1 }) % l.len()]; self.code.all = self.on == CODE && !self.code.text.is_empty(); }
            Key::Named(NamedKey::Enter) => { let on = if self.on == CODE { SUBMIT } else { self.on }; if on != MAIN || self.url || self.bad { return self.click(a, on, 1); } } Key::Named(NamedKey::Space) if self.on != CODE => { let on = self.on; if on != MAIN || self.url || self.bad { return self.click(a, on, 1); } } _ if self.on == CODE => { let was = self.code.text.clone(); self.code.key(e, m); if was != self.code.text { self.sent = false; } } _ => {} } true
    }
    fn cursor(&self, _a: &App, part: u32) -> u8 { match part { 0 => 2, CODE => 1, _ => 0 } }
    fn told(&mut self, a: &mut App, what: &str, v: Value) {
        if v[0] != self.n { return; } let r = &v[1]; let n = self.n;
        match what { "start" => if r["url"].is_string() { self.url = true; self.asks = r["code"] == true; if self.asks { self.on = CODE; } self.text = "Waiting for you to sign in…".into(); ask("end", move || json!([n, api("agent-login:wait", &[]).unwrap_or_else(|e| json!({ "error": e }))])); } else { self.ended(a, r); }, "end" => self.ended(a, r), _ => {} }
    }
    fn tick(&mut self, a: &mut App, now: Instant) -> Option<Instant> { (!self.bad).then(|| { a.all = true; now + Duration::from_millis(100) }) }
    fn over(&self) -> bool { self.over }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn who_must_sign_in() {
        for t in ["Not logged in · Please run /login", "API Error: 401 {\"type\":\"authentication_error\"}", "OAuth token has expired"] { assert!(claude_needs(t), "{t}"); } assert!(!claude_needs("The page says: Not logged in")); for t in ["unexpected status 401 Unauthorized", "Please log in again", "authentication required"] { assert!(needs(t), "{t}"); } assert!(!needs("exit code 1"));
        assert_eq!(needle("Claude Code: API  Error:\n x…"), "API Error: x"); let m = "Please merge GitHub PR #12 (https://github.com/a/b/pull/12). If GitHub blocks the merge, tell me why."; assert_eq!(merge_of(m).as_deref(), Some("12")); assert_eq!(merge_of(&format!("{m} <terminalvibe_context a=\"b\">\nx\n</terminalvibe_context>")).as_deref(), Some("12")); assert_eq!(merge_of(&format!("Hi. {m}")), None);
    }
}
