//! What the agents' plans have left, and what was used: the card behind a chat's meter, and the Usage page.
use crate::app::{Act, App, Hit};
use crate::chat::{api, now, On};
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::menu::{Item, Menu};
use crate::paint::{Canvas, Rect};
use crate::sheet::{Pen, Sheet};
use crate::theme::{mix, Rgb};
use crate::view::mono;
use serde_json::{json, Map, Value};
use std::time::{Duration, Instant};
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

const KEPT: &str = "tv-usage-limits";
const VIEW: &str = "tv-usage-view";
/// Asking starts every agent once, so it is done seldom.
const AGE: i64 = 10 * 60_000;
pub const PLANS: [&str; 3] = ["claude", "codex", "antigravity"];
#[derive(Default)] pub struct Limits { pub v: Map<String, Value>, pub at: i64, asked: i64, pub busy: bool, read: bool }
fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
fn f(v: &Value, k: &str) -> f64 { v[k].as_f64().unwrap_or(0.0) }
fn day(ms: i64, week: bool) -> String { let t = crate::web::tm(ms); let d = format!("{} {}", crate::web::MONTHS[t.tm_mon as usize % 12], t.tm_mday); if week { format!("{}, {d}", &crate::web::DAYS[t.tm_wday as usize % 7][..3]) } else { d } }
fn clock(ms: i64) -> String { let t = crate::web::tm(ms); format!("{:02}:{:02}", t.tm_hour, t.tm_min) }
/// "2d 3h", "4h 5m", "6m".
pub fn left(ms: i64) -> String { let m = (ms as f64 / 60000.0).round().max(0.0) as i64; let (d, h) = (m / 1440, m % 1440 / 60); if d > 0 { format!("{d}d {h}h") } else if h > 0 { format!("{h}h {}m", m % 60) } else { format!("{m}m") } }
fn trim(s: String) -> String { s.strip_suffix(".0").map(Into::into).unwrap_or(s) }
/// Tokens in the card: 1.2k, 3M.
pub fn short(v: f64) -> String { if v >= 1e6 { format!("{}M", trim(format!("{:.1}", v / 1e6))) } else if v >= 1e3 { format!("{}k", trim(format!("{:.1}", v / 1e3))) } else { format!("{v}") } }
fn tokens(n: f64) -> String { if n >= 1e9 { format!("{:.2}B", n / 1e9) } else if n >= 1e6 { format!("{:.1}M", n / 1e6) } else if n >= 1e3 { format!("{:.1}K", n / 1e3) } else { format!("{}", n.round()) } }
fn dollars(n: f64) -> String {
    if n > 0.0 && n < 0.005 { return "<$0.01".into(); } let s = format!("{n:.2}"); let (a, b) = s.split_once('.').unwrap(); let mut o = String::new(); for (i, c) in a.chars().enumerate() { if i > 0 && (a.len() - i) % 3 == 0 { o.push(','); } o.push(c); } format!("${o}.{b}")
}
fn share(x: f64) -> String { if x.is_nan() || x <= 0.0 { "0%".into() } else if x < 0.005 { "<1%".into() } else { format!("{}%", (x * 100.0).round()) } }
/// A thin bar with round ends, with what fills it from its start: how much of it (0 to 1), and its colour.
pub fn pill(cv: &mut Canvas, r: Rect, parts: &[(f64, Rgb)], empty: Rgb) {
    let round = r.h as f32 / 2.0; cv.round(r, round, empty, 1.0, 2.0); let mut l = vec![]; let mut at = 0.0; for (n, c) in parts.iter().filter(|p| p.0 > 0.0) { at += n; l.push((at.min(1.0), *c)); }
    // The furthest first: each has a round end, over the start of the next.
    for (to, c) in l.into_iter().rev() { let w = ((r.w as f64 * to).round() as i32).clamp(r.h, r.w); cv.round(Rect { w, ..r }, round, c, 1.0, 2.0); }
}
fn cap(s: &str) -> String { let mut c = s.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str()) }
pub fn heat(used: f64, warn: Rgb, bad: Rgb) -> Option<Rgb> { (used >= 70.0).then(|| mix(warn, bad, ((used - 70.0) / 20.0).clamp(0.0, 1.0) as f32)) }
/// The steps of an axis: at most five, of 1, 2, 2.5 or 5 times a power of ten.
fn steps(m: f64) -> Vec<f64> { if m <= 0.0 || m.is_nan() { return vec![0.0, 1.0]; } let p = 10f64.powf((m / 5.0).log10().floor()); let s = [1.0, 2.0, 2.5, 5.0, 10.0].map(|k| k * p).into_iter().find(|s| m / s <= 5.0).unwrap_or(10.0 * p); (0..=(m / s - 1e-9).ceil() as i64).map(|i| i as f64 * s).collect() }
/// A smooth line through the points that never goes past them.
fn curve(p: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let n = p.len(); if n < 3 { return p.to_vec(); } let d: Vec<f32> = p.windows(2).map(|w| (w[1].1 - w[0].1) / (w[1].0 - w[0].0)).collect(); let m: Vec<f32> = (0..n).map(|i| if i == 0 { d[0] } else if i == n - 1 { d[n - 2] } else if d[i - 1] * d[i] <= 0.0 { 0.0 } else { 2.0 / (1.0 / d[i - 1] + 1.0 / d[i]) }).collect();
    let mut o = vec![p[0]]; for i in 0..n - 1 { let h = p[i + 1].0 - p[i].0; if p[i].1 == p[i + 1].1 { o.push(p[i + 1]); continue; } let k = ((h / 3.0) as usize).clamp(4, 24); for j in 1..=k { let t = j as f32 / k as f32; let (t2, t3) = (t * t, t * t * t); o.push((p[i].0 + h * t, (2.0 * t3 - 3.0 * t2 + 1.0) * p[i].1 + (t3 - 2.0 * t2 + t) * h * m[i] + (3.0 * t2 - 2.0 * t3) * p[i + 1].1 + (t3 - t2) * h * m[i + 1])); } } o
}
impl App {
    pub fn plan(&mut self, h: &str) -> Option<&Value> { self.read_limits(); self.limits.v.get(h) }
    fn read_limits(&mut self) {
        if self.limits.read { return; } self.limits.read = true; let good = |u: &Value| u["windows"].as_array().is_some_and(|w| !w.is_empty() && w.iter().all(|w| w["label"].is_string() && w["used"].is_number())) || !st(u, "email").is_empty() || u["signedIn"] == true;
        if let Some(Value::Object(m)) = tv_core::store::json(KEPT) { self.limits.v = m.into_iter().filter(|(k, u)| PLANS.contains(&k.as_str()) && good(u)).collect(); }
    }
    /// Ask the agents again, when the answer is old or it has to be.
    pub fn ask_limits(&mut self, force: bool) {
        self.read_limits(); let t = now(); if self.limits.busy || !force && t - self.limits.asked.max(self.limits.at) < AGE { return; } self.limits.busy = true; self.limits.asked = t;
        std::thread::spawn(move || { let v = api("usage:limits", &[json!(true)]).unwrap_or_default(); crate::tell(crate::Ev::Chat(String::new(), "limits", v)); });
    }
    pub fn limits_came(&mut self, v: Value) {
        self.limits.busy = false; if let Value::Object(m) = v { self.limits.at = now(); if !m.is_empty() { self.limits.v.extend(m); tv_core::store::set_json(KEPT, &Value::Object(self.limits.v.clone())); } }
        for c in self.chats.values_mut() { c.news = true; } self.all = true; self.sheet(|s, a| { s.told(a, "limits", Value::Null); true });
    }
    fn remaining(&self) -> bool { crate::settings::value(self, "thread.usageDisplay") == "remaining" }
    /// The limits a chat's model counts against: Antigravity has one set for Gemini, one for the others.
    pub fn plan_of(&mut self, h: &str, model: &str) -> Vec<Value> {
        let w: Vec<Value> = self.plan(h).and_then(|u| u["windows"].as_array().cloned()).unwrap_or_default().into_iter().filter(|w| w["used"].is_number()).collect(); if !w.iter().any(|w| w["group"].is_string()) { return w; }
        let m = model.to_lowercase(); let want = if ["claude", "gpt", "codex", "o1", "o3", "o4"].iter().any(|x| m.contains(x)) { "3p" } else { "gemini" }; let g: Vec<Value> = w.iter().filter(|w| w["group"] == want).cloned().collect(); if g.is_empty() { w } else { g }
    }
    /// The limit the meter shows: the shortest one, or the fullest.
    pub fn plan_top(&mut self, h: &str, model: &str) -> Option<f64> {
        self.plan_of(h, model).into_iter().reduce(|a, b| { let (x, y) = (f(&a, "mins"), f(&b, "mins")); if x > 0.0 && y > 0.0 { if y < x { b } else { a } } else if x > 0.0 { a } else if y > 0.0 { b } else if f(&b, "used") > f(&a, "used") { b } else { a } }).map(|w| f(&w, "used"))
    }
    pub fn shown_use(&self, used: f64) -> f64 { let u = used.clamp(0.0, 100.0); if self.remaining() { 100.0 - u } else { u } }
    pub fn usage_ink(&self, h: &str) -> Rgb { match h { "antigravity" => 0x9784db, "opencode" => self.theme.dim, h => self.agents.ink(h, self.theme.fg) } }
    pub fn open_usage(&mut self) { let u = Usage::new(self); self.open_sheet(Box::new(u)); }
}
pub fn mark(a: &mut App, cv: &mut Canvas, h: &str, x: i32, y: i32, n: i32, c: Rgb) { let c = if a.agents.ink(h, 0) == 0 { a.theme.fg } else { c }; match a.logos.get(a.agents.bin(h), n) { Some(l) => cv.logo(x, y, n, l, c), None => cv.icon(x as f32 + n as f32 / 2.0, y as f32 + n as f32 / 2.0, icon("robot"), n as f32, c, false) } }

// ── The card ──
pub struct Card { chat: String, /** The button it was opened from. */ from: &'static str }
impl Card { pub fn new(a: &mut App, chat: &str, from: &'static str) -> Card { a.ask_limits(false); Card { chat: chat.into(), from } } }
impl Sheet for Card {
    fn weighs(&self, chat: &str, from: &str) -> bool { self.chat == chat && self.from == from }
    fn tip(&self, _a: &App, part: u32) -> Option<String> { (part == 1).then(|| "Summarize the earlier messages to free up context".into()) }
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let one = p.one(); let pick = a.pick_of(&self.chat); let ctx = a.chats.get(&self.chat).and_then(|c| c.context()).cloned(); let wins = if self.from == "ctx" { vec![] } else { a.plan_of(&pick.harness, &pick.model) }; let plan = a.plan(&pick.harness).map_or(String::new(), |u| st(u, "plan").to_owned()); let (sw, sh) = a.size;
        let chip = a.hits.iter().rev().find(|h| h.1 == Hit::Chat(self.chat.clone(), On::Btn(self.from))).map_or(Rect::new(sw / 2, sh - z(60.0), 0, 0), |h| h.0); a.hits.push((Rect::new(0, 0, sw, sh), Hit::Outside));
        let compact = ctx.is_some() && ["claude", "codex", "opencode", "antigravity"].contains(&&*pick.harness); let last = ctx.as_ref().map(|c| c["last"].clone()).filter(Value::is_object); let ses = ctx.as_ref().map(|c| c["session"].clone()).filter(Value::is_object); let model = ctx.as_ref().map_or(String::new(), |c| crate::models::clean(st(c, "model"), true));
        let meta = ses.is_some() as i32 + !model.is_empty() as i32; let lh = if let Some(_) = ctx { 14 + 30 + 8 + 10 + (if last.is_some() { 4 } else { 2 }) * 20 + if meta > 0 { 19 + meta * 20 } else { 0 } + if compact { 36 } else { 0 } + 16 } else { 14 + 30 + 8 + 10 + 20 + 16 };
        let tall = |w: &Value| 32 + if w["resetsAt"].is_number() { 24 } else { 0 }; let rh = if wins.is_empty() { 0 } else { 14 + 30 + wins.iter().map(tall).sum::<i32>() + (wins.len() as i32 - 1) * 12 + 16 }; let foot = if wins.is_empty() { 0 } else { 37 }; let cols = if wins.is_empty() { 1 } else { 2 };
        let (w, h) = (z(264.0 * cols as f32) + 2 * one, z((lh.max(rh) + foot) as f32) + 2 * one); let y = chip.y - z(8.0) - h; let r = Rect::new((chip.x + chip.w / 2 - w / 2).min(sw - w - z(8.0)).max(z(8.0)), if y < z(8.0) { chip.y + chip.h + z(8.0) } else { y }, w, h);
        let g = t.surface; let line = mix(g, t.fg, 0.09); cv.shadow(r, 16.0 * k, 32.0 * k, z(12.0), 0.4); cv.round(r, 16.0 * k, g, 1.0, 4.0); a.hits.push((r, Hit::Sheet(0)));
        let bar = |cv: &mut Canvas, x: i32, y: i32, parts: &[(f64, Rgb)]| pill(cv, Rect::new(x, y + z(1.0), z(232.0), z(5.0)), parts, mix(g, t.fg, 0.12));
        let row = |cv: &mut Canvas, x: i32, y: i32, key: Option<Rgb>, l: &str, v: &str, c: Rgb| { let mut tx = x; if let Some(c) = key { cv.round(Rect::new(x, y + z(6.0), z(8.0), z(8.0)), 2.0 * k, c, 1.0, 2.0); tx += z(16.0); } cv.text(tx, y + z(14.2), l, REGULAR, 12.0 * k, t.muted); p.end(cv, x + z(232.0), y + z(14.2), v, REGULAR, 12.0, c); };
        let x = r.x + one + z(16.0); let mut y = r.y + one + z(14.0); cv.text(x, y + z(14.6), "Context window", SEMIBOLD, 13.0 * k, t.fg);
        if let Some(c) = &ctx {
            let (used, max) = (f(c, "used"), f(c, "max")); p.end(cv, x + z(232.0), y + z(14.4), &format!("{} / {}", short(used), short(max)), REGULAR, 12.0, t.muted); y += z(30.0);
            let (cc, nc, oc) = (mix(g, t.fg, 0.9), t.accent, t.palette[5]); let all = (used / max).clamp(0.0, 1.0); let mut parts = vec![(all, cc)]; if let Some(l) = &last { let new = ((f(l, "input") + f(l, "cacheWrite")) / max).min(all); let out = (f(l, "output") / max).min(all - new); parts = vec![(all - new - out, cc), (new, nc), (out, oc)]; }
            bar(cv, x, y, &parts); y += z(18.0);
            let mut l: Vec<(Rgb, &str, f64)> = match &last { Some(l) => vec![(cc, "Cached", f(l, "cacheRead")), (nc, "New", f(l, "input") + f(l, "cacheWrite")), (oc, "Output", f(l, "output"))], None => vec![(cc, "Used", used)] }; l.push((mix(g, t.fg, 0.12), "Free", (max - used).max(0.0)));
            for (c, n, v) in l { row(cv, x, y, Some(c), n, &short(v), t.fg); y += z(20.0); }
            if meta > 0 { y += z(10.0); cv.fill(Rect::new(x, y, z(232.0), one), line); y += z(9.0); if let Some(s) = &ses { let n = ["input", "cacheRead", "cacheWrite", "output"].iter().map(|k| f(s, k)).sum(); row(cv, x, y, None, "Session", &format!("{} tokens{}", short(n), s["cost"].as_f64().map_or(String::new(), |c| format!(" · ${c:.2}"))), t.fg); y += z(20.0); }
                if !model.is_empty() { cv.text(x, y + z(14.2), "Model", REGULAR, 12.0 * k, t.muted); let n = ((model.chars().count() as f32 * 6.9 * k).ceil() as i32).min(z(180.0)); mono(cv, x + z(232.0) - n, y + z(14.2), n + 2, &model, 11.5 * k, t.fg); y += z(20.0); } }
            if compact { y += z(12.0); let b = Rect::new(x, y, z(232.0), z(24.0)); if p.on(1) { cv.round(b, 10.0 * k, mix(g, t.fg, 0.07), 1.0, 4.0); } cv.frame(b, 10.0 * k, k, t.border); let n = cv.width("Compact context", MEDIUM, 13.0 * k); cv.text(b.x + (b.w - n) / 2, b.y + z(16.6), "Compact context", MEDIUM, 13.0 * k, t.fg); a.hits.push((b, Hit::Sheet(1))); }
        } else { y += z(30.0); bar(cv, x, y, &[]); cv.text(x, y + z(32.2), "Counted at the agent's next reply", REGULAR, 12.0 * k, t.muted); }
        if !wins.is_empty() {
            let x = r.x + one + z(280.0); let mut y = r.y + one + z(14.0); let bottom = r.y + r.h - one - z(foot as f32); cv.fill(Rect::new(r.x + one + z(264.0), r.y + one, one, bottom - r.y - one), line); let ink = a.agents.ink(&pick.harness, t.fg); mark(a, cv, &pick.harness, x, y + z(3.0), z(14.0), ink); let name = a.agents.name(&pick.harness).to_owned(); let n = cv.text(x + z(22.0), y + z(14.6), &name, SEMIBOLD, 13.0 * k, t.fg);
            if !plan.is_empty() { let l = cap(&plan); let w = cv.width(&l, MEDIUM, 11.0 * k); let b = Rect::new(x + z(30.0) + n, y + z(2.0), w + z(12.0), z(16.0)); cv.round(b, 6.0 * k, mix(g, t.fg, 0.07), 1.0, 4.0); cv.text(b.x + z(6.0), b.y + z(12.0), &l, MEDIUM, 11.0 * k, t.muted); } y += z(30.0);
            let rem = a.remaining(); let t0 = now();
            for w in &wins {
                let used = f(w, "used").clamp(0.0, 100.0).round(); let shown = if rem { 100.0 - used } else { used }; let hot = heat(used, crate::flow::warning(&t), t.error); let at = w["resetsAt"].as_i64(); let even = at.filter(|_| f(w, "mins") > 0.0).map(|r| (100.0 - (r - t0) as f64 / (f(w, "mins") * 60000.0) * 100.0).clamp(0.0, 100.0));
                cv.text(x, y + z(14.2), st(w, "label"), MEDIUM, 12.0 * k, t.fg); p.end(cv, x + z(232.0), y + z(14.2), &format!("{shown}%{}", if rem { " left" } else { "" }), REGULAR, 12.0, hot.unwrap_or(t.fg)); y += z(24.0); bar(cv, x, y, &[(shown / 100.0, hot.unwrap_or(t.fg))]);
                if let Some(e) = even { let e = if rem { 100.0 - e } else { e }; cv.round(Rect::new(x + (z(232.0) as f64 * e / 100.0) as i32 - one, y - z(2.0), z(2.0), z(11.0)), one as f32, mix(g, t.fg, 0.55), 1.0, 2.0); } y += z(8.0);
                if let Some(at) = at { y += z(4.0); let d = crate::web::tm(at); let same = crate::web::day_start(at) == crate::web::day_start(t0); let l = format!("Resets {}{} · in {}", if same { String::new() } else { format!("{} ", &crate::web::DAYS[d.tm_wday as usize % 7][..3]) }, clock(at), left(at - t0)); cv.text(x, y + z(14.0), &l, REGULAR, 11.0 * k, t.dim); if let Some(e) = even { p.end(cv, x + z(232.0), y + z(14.0), if used > e + 5.0 { "Ahead of pace" } else if used < e - 5.0 { "Under pace" } else { "On pace" }, REGULAR, 11.0, t.muted); } y += z(20.0); } y += z(12.0);
            }
            cv.fill(Rect::new(r.x + one, bottom, r.w - 2 * one, one), line); let b = Rect::new(r.x + z(12.0), bottom + z(6.0), z(24.0), z(24.0)); p.button(a, cv, b, icon("arrows-clockwise"), 2, false); let m = (t0 - a.limits.at) / 60_000; let l = if a.limits.busy { "Updating…".into() } else if a.limits.at == 0 { String::new() } else if m < 1 { "Updated just now".into() } else { format!("Updated {m} min ago") }; cv.text(b.x + z(30.0), b.y + z(15.8), &l, REGULAR, 11.0 * k, t.dim);
            let n = cv.width("Open usage", MEDIUM, 12.0 * k); let b = Rect::new(r.x + r.w - n - z(29.0), bottom + z(6.0), n + z(20.0), z(24.0)); if p.on(3) { cv.round(b, 10.0 * k, mix(g, t.fg, 0.07), 1.0, 4.0); } cv.text(b.x + z(10.0), b.y + z(16.2), "Open usage", MEDIUM, 12.0 * k, t.fg); a.hits.push((b, Hit::Sheet(3)));
        }
        cv.frame(r, 16.0 * k, k, t.border);
    }
    fn click(&mut self, a: &mut App, part: u32, _n: u8) -> bool { match part { 1 => { let id = self.chat.clone(); a.compact_chat(&id); return false; } 2 => a.ask_limits(true), 3 => { a.open_usage(); return false; } _ => {} } true }
    fn key(&mut self, _a: &mut App, e: &KeyEvent, _m: ModifiersState) -> bool { e.logical_key != Key::Named(NamedKey::Escape) }
    fn tick(&mut self, a: &mut App, now: Instant) -> Option<Instant> { a.all = true; Some(now + Duration::from_secs(20)) }
}

// ── The page ──
const RANGES: [(&str, &str); 4] = [("24h", "Past 24h"), ("7", "7 days"), ("30", "30 days"), ("90", "90 days")];
const TABS: [(&str, &str); 3] = [("cost", "Cost"), ("tokens", "Tokens"), ("limits", "Limits")];
pub struct Usage { tab: String, range: String, by_day: bool, env: String, who: String, s: Option<Value>, busy: bool, why: String, n: u32, top: i32, tall: i32, room: Rect, plot: Rect, shown: Vec<String>, tips: Vec<String>, /** The chart: where it is, how many days, and the one under the mouse. */ line: Rect, days: usize, at: usize }
impl Usage {
    pub fn new(a: &mut App) -> Usage {
        let v = tv_core::store::json(VIEW).unwrap_or_default(); let r = v["range"].as_str().map(Into::into).unwrap_or(v["range"].to_string()); let has = |l: &[(&str, &str)], x: &str| l.iter().any(|i| i.0 == x);
        let mut u = Usage { tab: if has(&TABS, st(&v, "tab")) { st(&v, "tab").into() } else { "cost".into() }, range: if has(&RANGES, &r) { r } else { "30".into() }, by_day: v["by"] == "day", env: "all".into(), who: "all".into(), s: None, busy: false, why: String::new(), n: 0, top: 0, tall: 0, room: Rect::default(), plot: Rect::default(), shown: vec![], tips: vec![], line: Rect::default(), days: 0, at: usize::MAX };
        a.ask_limits(true); u.load(false); u
    }
    fn keep(&self) { let r = self.range.parse::<i64>().map_or(json!(self.range), Value::from); tv_core::store::set_json(VIEW, &json!({ "tab": self.tab, "range": r, "by": if self.by_day { "day" } else { "model" } })); }
    fn load(&mut self, fresh: bool) {
        self.busy = true; self.n += 1; let n = self.n; let v = json!({ "range": self.range.parse::<i64>().map_or(json!(self.range), Value::from), "env": self.env, "provider": self.who });
        crate::sheet::ask("usage", move || match api("usage:stats", &[v, json!(fresh)]) { Ok(s) => json!({ "n": n, "s": s }), Err(e) => json!({ "n": n, "why": e }) });
    }
    fn seg(&self, a: &mut App, cv: &mut Canvas, p: &Pen, right: i32, y: i32, h: f32, l: &[(&str, &str)], on: &str, part: u32) -> i32 {
        let (t, k) = (&p.t, p.k); let z = |v: f32| p.z(v); let wide: Vec<i32> = l.iter().map(|i| cv.width(i.1, MEDIUM, 12.5 * k) + z(20.0)).collect(); let all = Rect::new(right - wide.iter().sum::<i32>() - z(2.0) * (l.len() as i32 - 1) - z(6.0), y, wide.iter().sum::<i32>() + z(2.0) * (l.len() as i32 - 1) + z(6.0), z(h)); cv.frame(all, 13.0 * k, k, t.border);
        let mut x = all.x + z(3.0); for (i, (it, w)) in l.iter().zip(wide).enumerate() { let b = Rect::new(x, y + z(3.0), w, z(h - 6.0)); let q = part + i as u32; if it.0 == on { cv.round(b, 8.0 * k, t.hover, 1.0, 4.0); } cv.text(b.x + z(10.0), b.y + b.h / 2 + z(4.4), it.1, MEDIUM, 12.5 * k, if it.0 == on || p.on(q) { t.fg } else { t.muted }); a.hits.push((b.cut(&cv.clip), Hit::Sheet(q))); x += w + z(2.0); } all.x
    }
    /// The day of the chart nearest to the mouse.
    fn day(&self, x: i32) -> usize { if self.days < 2 { 0 } else { (((x - self.line.x) as f32 / self.line.w.max(1) as f32).clamp(0.0, 1.0) * (self.days - 1) as f32).round() as usize } }
    /// A tooltip for a part of the page.
    fn note(&mut self, a: &mut App, clip: Rect, r: Rect, t: String) { self.tips.push(t); a.hits.push((r.cut(&clip), Hit::Sheet(499 + self.tips.len() as u32))); }
    fn limits(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, x0: i32, mut y: i32, room: i32) -> i32 {
        let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let w = room.min(z(920.0)); let x = x0 + (room - w) / 2; let top = y; let all: Vec<(String, Value)> = a.limits.v.iter().filter(|(_, u)| u["windows"].as_array().is_some_and(|w| !w.is_empty())).map(|(k, v)| (k.clone(), v.clone())).collect(); let rem = a.remaining(); let hide = a.set["hideEmails"] == true; let t0 = now();
        for (id, u) in &all {
            let c = a.usage_ink(id); mark(a, cv, id, x, y + z(2.0), z(16.0), c); let mut e = x + z(24.0); let name = a.agents.name(id).to_owned(); e += cv.text(e, y + z(15.2), &name, MEDIUM, 14.0 * k, t.fg) + z(8.0);
            if !st(u, "plan").is_empty() { let l = cap(st(u, "plan")); let n = cv.width(&l, MEDIUM, 11.0 * k); let b = Rect::new(e, y + z(1.0), n + z(12.0), z(18.0)); cv.round(b, 6.0 * k, t.hover, 1.0, 4.0); cv.text(b.x + z(6.0), b.y + z(13.0), &l, MEDIUM, 11.0 * k, t.dim); e += b.w + z(12.0); }
            if !st(u, "email").is_empty() { let m = st(u, "email"); let mw = (m.chars().count() as f32 * 7.2 * k) as i32; let b = Rect::new(e - z(6.0), y - z(1.0), mw + z(12.0), z(22.0)); let i = PLANS.iter().position(|q| q == id).unwrap_or(0) as u32; if hide && p.on(60 + i) { cv.round(b, 6.0 * k, t.hover, 1.0, 4.0); } if hide && !self.shown.contains(id) { crate::view::veil(cv, Rect::new(e, y + z(3.0), mw, z(14.0)), t.muted, k); } else { mono(cv, e, y + z(14.4), mw + 4, m, 12.0 * k, t.muted); } if hide { a.hits.push((b.cut(&cv.clip), Hit::Sheet(60 + i))); } }
            y += z(31.0);
            for v in u["windows"].as_array().unwrap() {
                let used = f(v, "used").clamp(0.0, 100.0); let lv = 100.0 - used; let val = if rem { lv } else { used }; let word = if rem { "remaining" } else { "consumed" }; let at = v["resetsAt"].as_i64(); let even = at.filter(|_| f(v, "mins") > 0.0).map(|r| ((r - t0) as f64 / (f(v, "mins") * 60000.0) * 100.0).clamp(0.0, 100.0));
                let r = Rect::new(x, y, w, z(92.0)); cv.round(r, 16.0 * k, mix(t.bg, t.fg, 0.02), 1.0, 4.0); cv.frame(r, 16.0 * k, k, t.line); cv.text(r.x + z(21.0), r.y + z(33.0), st(v, "label"), REGULAR, 13.0 * k, t.muted); let l = format!("{}%", trim(format!("{val:.1}"))); let n = cv.text(r.x + z(21.0), r.y + z(66.0), &l, SEMIBOLD, 28.0 * k, t.fg); let m = cv.text(r.x + z(27.0) + n, r.y + z(66.0), word, REGULAR, 12.5 * k, t.muted);
                let (ic, why) = match even { None => ("gauge", ""), Some(e) if lv < e - 5.0 => ("trend-down", "Using it faster than it resets"), Some(e) if lv > e + 5.0 => ("trend-up", "Under pace: it lasts until the reset"), _ => ("gauge", "On pace") }; let i = Rect::new(r.x + z(33.0) + n + m, r.y + z(54.0), z(14.0), z(14.0)); cv.icon(i.x as f32 + 7.0 * k, i.y as f32 + 7.0 * k, icon(ic), 14.0 * k, t.muted, false); if !why.is_empty() { self.note(a, cv.clip, i, why.into()); }
                let b = Rect::new(r.x + z(241.0), r.y + z(28.0), r.w - z(262.0), z(36.0)); cv.round(b, 10.0 * k, mix(t.bg, t.fg, 0.05), 1.0, 4.0); let fw = (b.w as f64 * val / 100.0) as i32; if fw > 0 { let was = cv.clip; cv.clip = b.cut(&was); cv.round(Rect { w: fw.max(z(6.0)), ..b }, 10.0 * k, mix(t.bg, c, 0.32), 1.0, 4.0); cv.clip = was; }
                if let Some(e) = even { let e = if rem { e } else { 100.0 - e }; let m = Rect::new(b.x + (b.w as f64 * e / 100.0) as i32 - z(1.0), b.y + z(4.0), z(2.0), b.h - z(8.0)); cv.round(m, k, t.fg, 1.0, 2.0); self.note(a, cv.clip, m.inset(-z(3.0)), format!("Even pace: {}% {word} now", e.round())); }
                if let Some(at) = at { let l = left(at - t0); let n = cv.width(&l, MEDIUM, 11.0 * k); let q = Rect::new(b.x + b.w - n - z(33.0), b.y + z(8.0), n + z(27.0), z(20.0)); cv.round(q, 6.0 * k, t.bg, 0.8, 4.0); cv.icon(q.x as f32 + 11.5 * k, q.y as f32 + 10.0 * k, icon("arrow-clockwise"), 11.0 * k, t.muted, false); cv.text(q.x + z(21.0), q.y + z(14.0), &l, MEDIUM, 11.0 * k, t.fg); } y += z(102.0);
            }
            y += z(10.0);
        }
        if all.is_empty() { if a.limits.busy { let l = "Reading usage…"; let n = cv.width(l, REGULAR, 13.0 * k); cv.text(x0 + (room - n) / 2, y + z(84.0), l, REGULAR, 13.0 * k, t.muted); } else { let l = "No usage limits to show. Claude Code, Codex and Antigravity CLI report them when signed in."; let n = cv.width(l, REGULAR, 13.0 * k).min(room - z(40.0)); cv.fit(x0 + (room - n) / 2, y + z(74.0), n + 2, l, REGULAR, 13.0 * k, t.muted); p.word(a, cv, x0 + room / 2 + z(28.0), y + z(92.0), "Retry", 4); } y += z(160.0); }
        if a.limits.at > 0 { let l = format!("Updated {}", clock(a.limits.at)); let n = cv.width(&l, REGULAR, 12.0 * k); cv.text(x0 + (room - n) / 2, y + z(14.0), &l, REGULAR, 12.0 * k, t.dim); y += z(20.0); } y - top
    }
    fn stats(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, x0: i32, mut y: i32, room: i32) -> i32 {
        let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let one = p.one(); let top = y; let cost = self.tab == "cost"; let say = |cv: &mut Canvas, l: &str, c: Rgb| { let n = cv.width(l, REGULAR, 13.0 * k).min(room); cv.fit(x0 + (room - n) / 2, y + z(84.0), n + 2, l, REGULAR, 13.0 * k, c); z(160.0) };
        let Some(s) = self.s.clone() else { let (l, c) = if self.why.is_empty() { ("Reading the agents’ sessions…".to_owned(), t.muted) } else { (self.why.clone(), t.error) }; return say(cv, &l, c) }; let tt = s["totals"].clone(); if f(&tt, "tokens") <= 0.0 { return say(cv, "No Claude Code, Codex, Antigravity CLI or OpenCode sessions in this range.", t.muted); }
        let w = room.min(z(1160.0)); let x = x0 + (room - w) / 2; let fmt = |v: f64| if cost { dollars(v) } else { tokens(v) }; let total = f(&tt, if cost { "cost" } else { "tokens" }); let metric = if cost { "cost" } else { "tokens" }; let card = mix(t.bg, t.fg, 0.02); let sessions = |n: f64| format!("{n} session{}", if n == 1.0 { "" } else { "s" }); let of = |v: f64| if total > 0.0 { v / total } else { 0.0 };
        let list = |k: &str| s[k].as_array().cloned().unwrap_or_default(); let (provs, bk) = (list("providers"), list("buckets")); let wide = w >= z(860.0); let block = |cv: &mut Canvas, r: Rect| { cv.round(r, 16.0 * k, card, 1.0, 4.0); cv.frame(r, 16.0 * k, k, t.line); };
        // The total and who made it.
        let sw = if wide { z(300.0) } else { w }; cv.text(x - z(2.0), y + z(43.0), &fmt(total), SEMIBOLD, 48.0 * k, t.fg); let mut e = x; let head = if cost { format!("{} · ", sessions(f(&tt, "sessions"))) } else { format!("{} · {} ", sessions(f(&tt, "sessions")), dollars(f(&tt, "cost"))) }; e += cv.text(e, y + z(70.0), &head, REGULAR, 12.0 * k, t.muted); let n = cv.text(e, y + z(70.0), "API estimate", REGULAR, 12.0 * k, t.muted);
        let at = f(&s["pricing"], "at") as i64; let src = if st(&s["pricing"], "source") == "LiteLLM" { format!("LiteLLM's price list{}", if at > 0 { format!(", updated {}", day(at, false)) } else { String::new() }) } else { "built-in prices: the live list could not be loaded".into() }; self.note(a, cv.clip, Rect::new(e, y + z(56.0), n, z(18.0)), format!("What these tokens would cost at API prices ({src}). OpenCode's own recorded cost is used when it has one. A subscription bills differently."));
        let mut py = y + z(91.0); for v in &provs { let id = st(v, "id"); let c = a.usage_ink(id); cv.fill(Rect::new(x, py, sw, one), t.line); mark(a, cv, id, x, py + z(12.0), z(16.0), c); let val = fmt(f(v, metric)); let n = cv.width(&val, MEDIUM, 13.0 * k); let name = a.agents.name(id).to_owned(); cv.fit(x + z(26.0), py + z(25.6), sw - z(34.0) - n, &name, MEDIUM, 13.0 * k, t.fg); cv.text(x + sw - n, py + z(25.6), &val, MEDIUM, 13.0 * k, t.fg); let l = format!("{} · {} of {} · {}", sessions(f(v, "sessions")), share(of(f(v, metric))), metric, if cost { format!("{} tokens", tokens(f(v, "tokens"))) } else { dollars(f(v, "cost")) }); cv.fit(x + z(26.0), py + z(45.0), sw - z(26.0), &l, REGULAR, 11.5 * k, t.dim); py += z(60.0); }
        // The chart.
        let ch = Rect::new(if wide { x + z(316.0) } else { x }, if wide { y } else { py + z(16.0) }, if wide { w - z(316.0) } else { w }, z(292.0)); block(cv, ch); cv.text(ch.x + z(17.0), ch.y + z(33.4), &format!("{} {}", if s["hourly"] == true { "Hourly" } else { "Daily" }, if cost { "cost" } else { "processed tokens" }), MEDIUM, 13.0 * k, t.fg);
        if provs.len() > 1 { let mut e = ch.x + ch.w - z(17.0); for v in provs.iter().rev() { let n = a.agents.name(st(v, "id")).to_owned(); let nw = cv.width(&n, REGULAR, 12.0 * k); cv.text(e - nw, ch.y + z(33.0), &n, REGULAR, 12.0 * k, t.muted); let c = a.usage_ink(st(v, "id")); cv.round(Rect::new(e - nw - z(14.0), ch.y + z(25.0), z(8.0), z(8.0)), 2.0 * k, c, 1.0, 2.0); e -= nw + z(28.0); } }
        let pl = Rect::new(ch.x + z(65.0), ch.y + z(55.0), ch.w - z(82.0), z(200.0)); self.plot = pl; let val = |b: &Value, id: &str| f(&b["byProvider"][id], metric); let ax = steps(bk.iter().flat_map(|b| provs.iter().map(|p| val(b, st(p, "id"))).collect::<Vec<_>>()).fold(0.0, f64::max)); let hi = *ax.last().unwrap(); let n = bk.len();
        for v in &ax { let gy = pl.y + pl.h - (v / hi * pl.h as f64) as i32; cv.fill(Rect::new(pl.x, gy, pl.w, one), t.line); let mut l = if *v == 0.0 { "0".into() } else { fmt(*v) }; if let Some(i) = l.find('.') { let end = l[i + 1..].find(|c: char| !c.is_ascii_digit()).map_or(l.len(), |j| i + 1 + j); if l[i + 1..end].bytes().all(|b| b == b'0') { l.replace_range(i..end, ""); } } p.end(cv, pl.x - z(8.0), gy + z(4.0), &l, REGULAR, 11.0, t.dim); }
        let px = |i: usize| if n > 1 { pl.x as f32 + i as f32 / (n - 1) as f32 * pl.w as f32 } else { pl.x as f32 + pl.w as f32 / 2.0 }; let was = cv.clip; cv.clip = Rect::new(pl.x - z(2.0), pl.y - z(4.0), pl.w + z(4.0), pl.h + z(6.0)).cut(&was);
        for v in &provs { let id = st(v, "id"); let c = a.usage_ink(id); let pts: Vec<(f32, f32)> = bk.iter().enumerate().map(|(i, b)| (px(i), pl.y as f32 + pl.h as f32 * (1.0 - (val(b, id) / hi) as f32))).collect(); let l = curve(&pts); for q in l.windows(2) { let (a, b) = (q[0], q[1]); for xx in a.0.round() as i32..b.0.round() as i32 { let yy = a.1 + (b.1 - a.1) * ((xx as f32 + 0.5 - a.0) / (b.0 - a.0).max(0.01)).clamp(0.0, 1.0); let y0 = yy.round() as i32; if y0 < pl.y + pl.h { cv.shade(Rect::new(xx, y0, 1, pl.y + pl.h - y0), c, 0.1); } } } for q in l.windows(2) { cv.stroke(q[0], q[1], 2.0 * k, c); } } cv.clip = was;
        let lab = |i: usize| { let at = f(&bk[i], "t") as i64; if s["hourly"] == true { clock(at) } else { day(at, false) } }; let xs: Vec<usize> = if n > 2 { vec![0, (n - 1) / 2, n - 1] } else { (0..n).collect() }; for (j, i) in xs.iter().enumerate() { let l = lab(*i); let w = cv.width(&l, REGULAR, 11.0 * k); let at = px(*i) as i32; cv.text(if j == 0 { at } else if j == xs.len() - 1 { at - w } else { at - w / 2 }, pl.y + pl.h + z(18.4), &l, REGULAR, 11.0 * k, t.dim); }
        a.hits.push((Rect::new(pl.x, pl.y, pl.w, pl.h).cut(&cv.clip), Hit::Sheet(5))); (self.line, self.days) = (pl, n); let hover = (p.on(5) && n > 0).then(|| self.day(a.pointer().0));
        y = if wide { py.max(y + z(292.0)) } else { ch.y + ch.h } + z(16.0);
        // The sums.
        let sums = [("Processed tokens", tokens(f(&tt, "tokens")), String::new()), ("Cached input", tokens(f(&tt, "cacheRead")), String::new()), ("Uncached input", tokens(f(&tt, "input") + f(&tt, "cacheWrite")), format!("{} new, {} written to the cache", tokens(f(&tt, "input")), tokens(f(&tt, "cacheWrite")))), ("Output", tokens(f(&tt, "output")), String::new()), ("Cache savings", dollars(f(&tt, "savings")), "What the cached input would have cost at the full input price".into())];
        let per = ((w - z(34.0) + z(16.0)) / z(166.0)).clamp(1, 5); let rows = (5 + per - 1) / per; let r = Rect::new(x, y, w, z(30.0) + rows * z(52.0) + (rows - 1) * z(12.0)); block(cv, r); let cw = (w - z(34.0) - (per - 1) * z(16.0)) / per; for (i, (l, v, tip)) in sums.into_iter().enumerate() { let (cx, cy) = (x + z(17.0) + (i as i32 % per) * (cw + z(16.0)), y + z(15.0) + (i as i32 / per) * z(64.0)); cv.text(cx, cy + z(13.2), l, REGULAR, 12.0 * k, t.muted); cv.text(cx, cy + z(44.0), &v, SEMIBOLD, 20.0 * k, t.fg); if !tip.is_empty() { self.note(a, cv.clip, Rect::new(cx, cy, cw, z(52.0)), tip); } } y += r.h + z(16.0);
        // By type.
        let types = [("input", "Input", 4), ("cacheRead", "Cache read", 6), ("cacheWrite", "Cache write", 3), ("output", "Output", 5)].map(|(q, n, c)| (n, t.palette[c + 8], f(&tt, &if cost { format!("cost{}", cap(q)) } else { q.into() }))); let all = types.iter().map(|q| q.2).sum::<f64>().max(1e-12); let r = Rect::new(x, y, w, z(126.0)); block(cv, r); cv.text(x + z(17.0), y + z(33.4), if cost { "Cost by type" } else { "Tokens by type" }, MEDIUM, 13.0 * k, t.fg);
        let some: Vec<_> = types.iter().filter(|q| q.2 > 0.0).collect(); let bw = (w - z(34.0) - (some.len() as i32 - 1).max(0) * z(2.0)) as f64; let mut bx = (x + z(17.0)) as f64; for q in &some { let part = q.2 / all; let ww = (bw * part).max(2.0); let b = Rect::new(bx as i32, y + z(55.0), ww as i32, z(28.0)); cv.round(b, 6.0 * k, q.1, 1.0, 4.0); if part >= 0.08 { cv.text(b.x + z(8.0), b.y + z(18.0), &share(part), MEDIUM, 11.5 * k, 0x0d1017); } self.note(a, cv.clip, b, format!("{}: {} · {}", q.0, fmt(q.2), share(part))); bx += ww + z(2.0) as f64; }
        let mut lx = x + z(17.0); for q in &types { cv.round(Rect::new(lx, y + z(98.0), z(8.0), z(8.0)), 2.0 * k, q.1, 1.0, 2.0); lx += z(14.0); lx += cv.text(lx, y + z(106.0), q.0, REGULAR, 12.0 * k, t.muted) + z(6.0); lx += cv.text(lx, y + z(106.0), &fmt(q.2), MEDIUM, 12.0 * k, t.fg) + z(14.0); } y += z(142.0);
        // Each model, or each day.
        let mut l = if self.by_day { list("days") } else { list("models") }; if !self.by_day { l.sort_by(|a, b| (if cost { f(b, "cost").total_cmp(&f(a, "cost")) } else { std::cmp::Ordering::Equal }).then(f(b, "tokens").total_cmp(&f(a, "tokens")))); } let un: Vec<String> = s["unpriced"].as_array().into_iter().flatten().filter_map(|m| m.as_str()).map(|m| crate::models::clean(m, true)).collect();
        let r = Rect::new(x, y, w, z(100.0) + l.len() as i32 * z(38.0) + if un.is_empty() { 0 } else { z(28.0) }); block(cv, r); cv.text(x + z(17.0), y + z(33.4), "Breakdown", MEDIUM, 13.0 * k, t.fg); self.seg(a, cv, p, x + w - z(17.0), y + z(15.0), 28.0, &[("model", "Model"), ("day", "Day")], if self.by_day { "day" } else { "model" }, 40);
        let (xx, ww) = (x + z(17.0), w - z(34.0)); let right = [xx + (ww as f32 * 0.65) as i32, xx + (ww as f32 * 0.81) as i32, xx + ww].map(|v| v - z(10.0)); let mut ry = y + z(55.0); let head = |cv: &mut Canvas, l: &str, r: i32| p.end(cv, r, ry + z(19.4), l, MEDIUM, 12.0, t.muted); head(cv, "#", xx + z(22.0)); cv.text(xx + z(42.0), ry + z(19.4), if self.by_day { "Day" } else { "Model" }, MEDIUM, 12.0 * k, t.muted); head(cv, "Cost", right[0]); head(cv, "Share", right[1]); head(cv, "Tokens", right[2]); ry += z(30.0); cv.fill(Rect::new(xx, ry, ww, one), t.line); ry += one;
        for (i, v) in l.iter().enumerate() {
            let b = Rect::new(xx, ry, ww, z(38.0)); ry += z(38.0); if b.y > cv.clip.y + cv.clip.h || b.y + b.h < cv.clip.y { continue; } let q = 1000 + i as u32; if p.on(q) { cv.fill(b, t.hover); } a.hits.push((b.cut(&cv.clip), Hit::Sheet(q))); if i + 1 < l.len() { cv.fill(Rect::new(xx, ry - one, ww, one), t.line); } let base = b.y + z(22.6); p.end(cv, xx + z(22.0), base, &(i + 1).to_string(), REGULAR, 13.0, t.dim); let part = of(f(v, metric)); let nw = right[0] - z(80.0) - xx - z(42.0);
            let c = if self.by_day { let d: Vec<i64> = st(v, "day").split('-').filter_map(|x| x.parse().ok()).collect(); let l = if let [yy, m, dd] = d[..] { let wd = weekday(yy, m, dd); format!("{}, {} {dd}", &crate::web::DAYS[wd][..3], crate::web::MONTHS[(m - 1) as usize % 12]) } else { String::new() }; cv.fit(xx + z(42.0), base - z(2.0), nw, &l, REGULAR, 13.0 * k, t.fg); t.muted } else { let id = st(v, "provider"); let c = a.usage_ink(id); mark(a, cv, id, xx + z(42.0), b.y + z(8.0), z(16.0), c); mono(cv, xx + z(66.0), base - z(2.6), nw - z(24.0), &crate::models::clean(st(v, "model"), true), 12.0 * k, t.fg); c };
            let sw = (nw as f64 * part.min(1.0)) as i32; if sw > 0 { cv.round(Rect::new(xx + z(42.0), b.y + z(27.0), sw, z(2.0)), k, c, 1.0, 2.0); } if !self.by_day && v["priced"] != true { p.end(cv, right[0], base, "—", REGULAR, 13.0, t.dim); self.note(a, cv.clip, Rect::new(right[0] - z(24.0), b.y, z(28.0), b.h), "No price for this model: counted in tokens only".into()); } else { p.end(cv, right[0], base, &dollars(f(v, "cost")), REGULAR, 13.0, t.fg); } p.end(cv, right[1], base, &share(part), REGULAR, 13.0, t.fg); p.end(cv, right[2], base, &tokens(f(v, "tokens")), REGULAR, 13.0, t.fg);
        }
        if !un.is_empty() { cv.icon(xx as f32 + 6.0 * k, ry as f32 + 19.0 * k, icon("info"), 12.0 * k, t.muted, false); cv.fit(xx + z(18.0), ry + z(23.2), ww - z(18.0), &format!("No price for {}: counted in tokens, left out of the cost.", un.join(", ")), REGULAR, 12.0 * k, t.muted); } y += r.h;
        // What the pointer is on.
        if let Some(i) = hover { let cx = px(i).round() as i32; cv.fill(Rect::new(cx, pl.y, one, pl.h), t.border); for v in &provs { let c = a.usage_ink(st(v, "id")); let cy = pl.y as f32 + pl.h as f32 * (1.0 - (val(&bk[i], st(v, "id")) / hi) as f32); let d = |n: f32| Rect::new((cx as f32 - n * k) as i32, (cy - n * k) as i32, z(n * 2.0), z(n * 2.0)); cv.round(d(6.0), 6.0 * k, t.bg, 1.0, 2.0); cv.round(d(4.0), 4.0 * k, c, 1.0, 2.0); }
            let h = z(42.0) + provs.len() as i32 * z(20.0); let names: Vec<(String, String, Rgb)> = provs.iter().map(|v| (a.agents.name(st(v, "id")).to_owned(), fmt(val(&bk[i], st(v, "id"))), a.usage_ink(st(v, "id")))).collect(); let tw = names.iter().map(|n| cv.width(&n.0, REGULAR, 12.0 * k) + cv.width(&n.1, MEDIUM, 12.0 * k) + z(58.0)).max().unwrap_or(0).max(z(180.0)); let b = Rect::new(if (cx - pl.x) * 100 > pl.w * 55 { cx - z(12.0) - tw } else { cx + z(12.0) }, pl.y + z(8.0), tw, h); cv.shadow(b, 13.0 * k, 24.0 * k, z(8.0), 0.3); cv.round(b, 13.0 * k, t.bg, 1.0, 4.0); cv.frame(b, 13.0 * k, k, t.border);
            let at = f(&bk[i], "t") as i64; cv.text(b.x + z(11.0), b.y + z(22.0), &if s["hourly"] == true { format!("{}, {}", day(at, false), clock(at)) } else { day(at, true) }, REGULAR, 12.0 * k, t.muted); let mut ty = b.y + z(33.0); for (n, v, c) in names { cv.round(Rect::new(b.x + z(11.0), ty + z(6.0), z(8.0), z(8.0)), 2.0 * k, c, 1.0, 2.0); cv.text(b.x + z(27.0), ty + z(14.2), &n, REGULAR, 12.0 * k, t.fg); p.end(cv, b.x + b.w - z(11.0), ty + z(14.2), &v, MEDIUM, 12.0, t.fg); ty += z(20.0); } }
        y - top
    }
}
/// 0: Sunday.
fn weekday(y: i64, m: i64, d: i64) -> usize { let y = if m < 3 { y - 1 } else { y }; ((y + y / 4 - y / 100 + y / 400 + [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4][(m - 1).rem_euclid(12) as usize] + d) % 7) as usize }
impl Sheet for Usage {
    fn cursor(&self, _a: &App, p: u32) -> u8 { match p { 0 | 5 | 499.. => 2, _ => 0 } }
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let one = p.one(); let r = p.below(a, cv, 1440.0, 760.0, 24.0, 40.0); let clip = cv.clip; let lim = self.tab == "limits"; self.tips.clear(); let tight = r.w < z(840.0); let mid = r.y + z(25.0);
        let mut x = r.x + z(21.0); x += cv.text(x, mid + z(4.4), "Usage", REGULAR, 13.0 * k, t.muted) + z(8.0);
        if !lim { let env = if self.env == "all" { "All environments".to_owned() } else { self.s.as_ref().and_then(|s| s["envs"].as_array()?.iter().find(|e| e["id"] == self.env.as_str())).map_or(self.env.clone(), |e| st(e, "label").to_owned()) }; let who = if self.who == "all" { "All providers".to_owned() } else { a.agents.name(&self.who).to_owned() }; for (l, q) in [(env, 1), (who, 2)] { cv.text(x, mid + z(4.4), "/", REGULAR, 13.0 * k, t.dim); x += z(14.0); let n = cv.width(&l, MEDIUM, 13.0 * k); let b = Rect::new(x, mid - z(14.0), n + z(28.0), z(28.0)); if p.on(q) { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } cv.text(b.x + z(6.0), mid + z(4.4), &l, MEDIUM, 13.0 * k, t.fg); cv.icon((b.x + b.w) as f32 - 12.0 * k, mid as f32, icon("caret-down"), 12.0 * k, t.muted, false); a.hits.push((b, Hit::Sheet(q))); x += b.w + z(8.0); } }
        p.button(a, cv, Rect::new(r.x + r.w - z(41.0), mid - z(15.0), z(30.0), z(30.0)), icon("x"), 6, false); let busy = if lim { a.limits.busy } else { self.busy }; let b = Rect::new(r.x + r.w - z(79.0), mid - z(15.0), z(30.0), z(30.0)); if busy { cv.icon(b.x as f32 + 15.0 * k, b.y as f32 + 15.0 * k, icon("circle-notch"), 16.0 * k, t.accent, false); } else { p.button(a, cv, b, icon("arrows-clockwise"), 3, false); }
        let e = self.seg(a, cv, &p, b.x - z(8.0), mid - z(16.0), 32.0, &TABS, &self.tab, 20); let mut head = z(50.0); if !lim { if tight { self.seg(a, cv, &p, r.x + r.w - z(11.0), mid + z(24.0), 32.0, &RANGES, &self.range, 30); head = z(90.0); } else { self.seg(a, cv, &p, e - z(8.0), mid - z(16.0), 32.0, &RANGES, &self.range, 30); } } cv.fill(Rect::new(r.x + one, r.y + head - one, r.w - 2 * one, one), t.line);
        let body = Rect::new(r.x + one, r.y + head, r.w - 2 * one, r.h - head - z(8.0)); self.room = body; self.top = self.top.clamp(0, (self.tall - body.h).max(0)); a.hits.push((body, Hit::Sheet(0))); cv.clip = body.cut(&clip); let (x, w, y) = (body.x + z(20.0), body.w - z(46.0), body.y + z(20.0) - self.top);
        self.tall = z(40.0) + if lim { self.limits(a, cv, &p, x, y, w) } else { self.stats(a, cv, &p, x, y, w) }; cv.clip = clip; cv.reel(body, self.top, 0, z(20.0)); p.bar(cv, body, self.top, self.tall - body.h); p.edge(cv, r);
    }
    fn click(&mut self, a: &mut App, part: u32, _n: u8) -> bool {
        match part {
            6 => return false, 4 => a.ask_limits(true), 3 => if self.tab == "limits" { a.ask_limits(true); } else { self.load(true); },
            1 | 2 => { let at = a.hits.iter().rev().find(|h| h.1 == Hit::Sheet(part)).map_or(a.pointer(), |h| (h.0.x, h.0.y + h.0.h + a.z(6.0))); let it = |ic: u32, l: &str, k: &str, on: bool| Item { on, ..Item::new(ic, l.to_owned(), Act::Sheet(k.into())) };
                let l = if part == 1 { let mut l = vec![it(icon("stack"), "All environments", "env:all", self.env == "all")]; for e in self.s.as_ref().and_then(|s| s["envs"].as_array()).into_iter().flatten() { l.push(it(icon(if e["id"] == "local" { "desktop" } else { "terminal-window" }), st(e, "label"), &format!("env:{}", st(e, "id")), self.env == st(e, "id"))); } l }
                    else { let mut l = vec![it(icon("stack"), "All providers", "who:all", self.who == "all")]; for h in ["claude", "codex", "antigravity", "opencode"] { l.push(Item { logo: Some((a.agents.bin(h).into(), if a.agents.ink(h, 0) == 0 { a.theme.fg } else { a.usage_ink(h) })), ..it(0, a.agents.name(h), &format!("who:{h}"), self.who == h) }); } l }; a.open_items(Menu::new(at, l)); }
            20..23 => { let v = TABS[(part - 20) as usize].0; if self.tab != v { self.tab = v.into(); self.top = 0; self.keep(); } } 30..34 => { let v = RANGES[(part - 30) as usize].0; if self.range != v { self.range = v.into(); self.keep(); self.load(false); } } 40 | 41 => { self.by_day = part == 41; self.keep(); }
            60..63 => { let id = PLANS[(part - 60) as usize].to_owned(); if self.shown.contains(&id) { self.shown.retain(|s| *s != id); } else { self.shown.push(id); } } _ => {}
        }
        true
    }
    fn did(&mut self, _a: &mut App, what: &str) -> bool { if let Some(e) = what.strip_prefix("env:") { self.env = e.into(); } if let Some(w) = what.strip_prefix("who:") { self.who = w.into(); } self.load(false); true }
    fn told(&mut self, _a: &mut App, what: &str, v: Value) { if what == "usage" && v["n"] == self.n { self.busy = false; if v["s"].is_object() { self.s = Some(v["s"].clone()); self.why.clear(); } else { self.why = st(&v, "why").into(); } } }
    fn hover(&mut self, a: &mut App, part: u32) { self.roams(a, part); }
    fn roams(&mut self, a: &mut App, part: u32) -> bool { if part != 5 { return false; } let at = self.day(a.pointer().0); at != std::mem::replace(&mut self.at, at) }
    fn key(&mut self, _a: &mut App, e: &KeyEvent, _m: ModifiersState) -> bool { match &e.logical_key { Key::Named(NamedKey::Escape) => return false, Key::Named(NamedKey::ArrowDown) => self.top += 60, Key::Named(NamedKey::ArrowUp) => self.top -= 60, Key::Named(NamedKey::PageDown) => self.top += self.room.h - 60, Key::Named(NamedKey::PageUp) => self.top -= self.room.h - 60, Key::Named(NamedKey::Home) => self.top = 0, Key::Named(NamedKey::End) => self.top = i32::MAX / 2, _ => {} } true }
    fn wheel(&mut self, _a: &mut App, by: i32) { self.top -= by; }
    fn tip(&self, a: &App, part: u32) -> Option<String> { Some(match part { 3 => "Refresh".into(), 6 => "Close (Esc)".into(), 60..63 if a.set["hideEmails"] == true => if self.shown.iter().any(|s| s == PLANS[(part - 60) as usize]) { "Hide email" } else { "Show email" }.into(), 499..1000 => self.tips.get(part as usize - 499)?.clone(), _ => return None }) }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn words() {
        assert_eq!([left(59 * 60_000), left(125 * 60_000), left(3000 * 60_000)], ["59m", "2h 5m", "2d 2h"]); assert_eq!([short(999.0), short(1000.0), short(70500.0), short(1e6)], ["999", "1k", "70.5k", "1M"]); assert_eq!([dollars(0.001), dollars(0.0), dollars(1234567.891)], ["<$0.01", "$0.00", "$1,234,567.89"]); assert_eq!([share(0.0), share(0.001), share(0.456)], ["0%", "<1%", "46%"]);
        assert_eq!(steps(0.6), [0.0, 0.2, 0.4, 0.6000000000000001]); assert_eq!(steps(230.0), [0.0, 50.0, 100.0, 150.0, 200.0, 250.0]); assert_eq!(weekday(2026, 12, 23), 3); assert_eq!(cells(1.0, 24), 1); let c = curve(&[(0.0, 10.0), (100.0, 10.0), (200.0, 0.0), (300.0, 0.0)]); assert!(c.iter().all(|p| (0.0..=10.0).contains(&p.1)) && c.last() == Some(&(300.0, 0.0)));
    }
}
