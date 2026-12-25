//! What sits on the edge of a chat's message box: its side chats, what runs in the background and a reached quota.
//! And at a side chat's top: whose it is, and what gives it to its thread.
use crate::app::{App, Hit};
use crate::chat::{api, later, list, now, st, tell_sdk, yes, Chat, On, SIDES};
use crate::flow::{self, Do, Lay, Now, Op, Part};
use crate::font::{MEDIUM, REGULAR};
use crate::motion::{bezier, swift};
use crate::paint::{Canvas, Rect};
use crate::theme::{mix, Rgb, Theme};
use crate::thread::Line;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

/// How long an agent nobody writes to keeps its process.
const SLEEP: i64 = 60 * 60 * 1000;
/// Of a chat: what its agent left running, and how the edge of its message box stands.
#[derive(Default)] pub struct Edge {
    pub procs: Vec<Value>, pub runs: Vec<Value>, pub away: i64, open: bool, pub tiles: Vec<(Rect, Part)>, asking: bool, ask_at: Option<Instant>, stopping: HashSet<String>, mine: HashSet<i64>, sleepy: Option<Instant>,
    sig: u64, seen: Option<Instant>, low: bool, slide: Option<(f32, Instant)>, leave: Option<Instant>, came: Option<Instant>, pub quick: bool, lively: bool,
}
pub struct Kid { pub id: String, pub title: String, pub busy: bool }
/// What goes above the message box now, and how high it is.
#[derive(Default)] pub struct Above { tray: Option<Part>, low: Vec<(Part, i32)>, quota: Option<Part>, pub h: i32, pub open: bool }

fn act(s: String) -> Do { Do::Act("edge", s) }
fn since(at: i64) -> String { let s = (now() - at).max(0) / 1000; if s < 60 { format!("{s}s") } else if s < 3600 { format!("{}m {}s", s / 60, s % 60) } else { format!("{}h {}m", s / 3600, s / 60 % 60) } }
/// The colour of an icon that shimmers.
fn glow(t: &Theme) -> Rgb { let p = (now() % 2000) as f32 / 2000.0; mix(t.dim, t.fg, 0.5 + 0.5 * (p * std::f32::consts::TAU).sin()) }
fn mono(l: &mut Lay, right: f32, base: i32, t: &str, size: f32, c: Rgb) -> f32 { let w = t.chars().count() as f32 * 0.6 * size * l.k; l.mono(right - w, base, w + 2.0, t, size, c); w }
/// All that runs for a chat: the helpers first, wherever they come from.
pub fn tasks(c: &Chat) -> Vec<Value> {
    let own: Vec<Value> = c.live.as_ref().map(|l| l.tasks.iter().map(|t| { let mut t = t.clone(); if !yes(&t["harness"]) { t["harness"] = json!(l.harness); } t }).collect()).unwrap_or_default(); let helper = |t: &Value| t["kind"] == "subagent";
    c.edge.runs.iter().map(|r| { let mut r = r.clone(); r["kind"] = json!("subagent"); r["delegated"] = json!(true); r }).chain(own.iter().filter(|t| helper(t)).cloned()).chain(own.iter().filter(|t| !helper(t)).cloned()).collect()
}
fn kinds(t: &[Value], servers: usize) -> Vec<(&'static str, usize, &'static str)> { let n = t.iter().filter(|t| t["kind"] == "subagent").count(); [("robot", n, "subagent"), ("terminal", t.len() - n, "command"), ("hard-drives", servers, "server")].into_iter().filter(|k| k.1 > 0).collect() }

/// The quota that stopped a chat: when it told so, what it said, whose it is.
pub fn told(chat: &Value) -> Option<(i64, String, String)> {
    let last = chat["errors"].as_array().and_then(|l| l.last()); let reply = Some(&chat["quotaReply"]).filter(|r| r.is_object()); let at = |v: Option<&Value>| v.and_then(|v| v["at"].as_i64()).unwrap_or(0); let e = if reply.is_some() && at(reply) > at(last) { reply } else { last }?;
    let (t, m) = crate::shelf::quota(chat)?; Some((t, m, st(e, "harness").into()))
}
/// When it starts anew: as the message says, or as the plan's windows do. 0: nobody knows.
pub fn resets(at: i64, m: &str, windows: &Value) -> i64 {
    static IN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)\bresets? in\s+(?:(\d+)d\s*)?(?:(\d+)h\s*)?(?:(\d+)m\s*)?(?:(\d+)s)?\b").unwrap());
    static CLOCK: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)\bresets?\s+(?:([A-Za-z]{3,9})\s+(\d{1,2}),?(?:\s+at)?\s+)?(1[0-2]|0?[1-9])(?::([0-5]\d))?\s*(am|pm)\s*\(([^)]+)\)").unwrap());
    if let Some(c) = IN.captures(m) { if (1..5).any(|i| c.get(i).is_some()) { let n = |i: usize| c.get(i).and_then(|x| x.as_str().parse::<i64>().ok()).unwrap_or(0); return at + (n(1) * 86400 + n(2) * 3600 + n(3) * 60 + n(4)) * 1000; } }
    if let Some(c) = CLOCK.captures(m) { if let Some(t) = clock(at, &c) { return t; } }
    windows.as_array().into_iter().flatten().filter(|w| w["used"].as_f64().unwrap_or(0.0) >= 100.0).filter_map(|w| w["resetsAt"].as_f64()).map(|t| t as i64).filter(|t| *t > at).max().unwrap_or(0)
}
/// "Mar 3, 5:30pm (Europe/Paris)": the next time it is that late there. Known are this computer's zone and UTC.
fn clock(at: i64, c: &regex::Captures) -> Option<i64> {
    let zone = c[6].trim(); let utc = ["utc", "gmt", "etc/utc"].contains(&&*zone.to_lowercase()); if !utc && zone.contains('/') { if let Some(own) = own_zone() { if own != zone { return None; } } }
    let (h, m): (i64, i64) = (c[3].parse::<i64>().ok()? % 12 + if c[5].eq_ignore_ascii_case("pm") { 12 } else { 0 }, c.get(4).map_or(0, |m| m.as_str().parse().unwrap_or(0))); let late = (h * 60 + m) * 60_000; const DAY: i64 = 86_400_000;
    let date = match c.get(1) { Some(n) => { let n = n.as_str().get(..3)?.to_lowercase(); Some((["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"].iter().position(|m| *m == n)? as i64, c[2].parse::<i64>().ok()?)) } None => None };
    // A day at a time: they aren't all as long.
    let start = |t: i64| if utc { t.div_euclid(DAY) * DAY } else { crate::web::day_start(t) }; let mut day = start(at);
    for _ in 0..368 { let mut t = day + late; if !utc { let x = crate::web::tm(t); t += late - (x.tm_hour as i64 * 60 + x.tm_min as i64) * 60_000; } let right = date.is_none_or(|(m, d)| if utc { month_day(day.div_euclid(DAY)) == (m, d) } else { let x = crate::web::tm(day + DAY / 2); (x.tm_mon as i64, x.tm_mday as i64) == (m, d) }); if right && t >= at - 59_999 { return Some(t); } day = start(day + DAY + DAY / 8); }
    None
}
/// The month, from 0, and the day of a day since 1970.
fn month_day(days: i64) -> (i64, i64) { let z = days + 719_468; let e = z.rem_euclid(146_097); let y = (e - e / 1460 + e / 36_524 - e / 146_096) / 365; let n = e - (365 * y + y / 4 - y / 100); let m = (5 * n + 2) / 153; ((m + 2) % 12, n - (153 * m + 2) / 5 + 1) }
fn own_zone() -> Option<String> { if let Ok(z) = std::env::var("TZ") { if z.contains('/') { return Some(z.trim_start_matches(':').into()); } } let p = std::fs::read_link("/etc/localtime").ok()?; p.to_str()?.split_once("zoneinfo/").map(|x| x.1.to_owned()) }
/// "Dec 24, 2026, 15:05".
fn long(ms: i64) -> String { let t = crate::web::tm(ms); format!("{} {}, {}, {:02}:{:02}", ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][t.tm_mon as usize % 12], t.tm_mday, t.tm_year + 1900, t.tm_hour, t.tm_min) }

// ── How it looks ──
/// A caret, a bin: a small button that shows what it does under the mouse.
#[allow(clippy::too_many_arguments)]
fn button(l: &mut Lay, r: Rect, ic: &'static str, size: f32, c: Rgb, on: Rgb, back: Rgb, tip: &str, what: String) { let k = l.k; l.over(r, |l, hot| { if hot { l.p.ops.push(Op::Round(r, 10.0 * k, back)); } l.icon(r.x as f32 + (r.w as f32 - size * k) / 2.0, r.y as f32 + r.h as f32 / 2.0, ic, size, if hot { on } else { c }); }); l.p.hits.push((r, act(what))); if !tip.is_empty() { l.p.tips.push((r, tip.into())); } }
/// The side chats, one under the other.
fn sides(l: &mut Lay, kids: &[Kid], w: f32) {
    let k = l.k; let (fg, m, d) = (l.t.fg, l.t.muted, l.t.dim); let head = Rect::new(0, 0, w as i32, l.z(24.0));
    l.over(head, |l, hot| { let c = if hot { fg } else { d }; let b = l.base(0.0, 24.0, 12.0, false); l.icon(6.0 * k, 12.0 * k, "chats-circle", 13.0, c); l.say(25.0 * k, b, "Side chats", REGULAR, 12.0, c); l.icon(w - 18.5 * k, 12.0 * k, "caret-down", 13.0, if hot { fg } else { m }); }); l.p.hits.push((head, act("sides".into()))); l.y = 26.0 * k;
    for x in kids {
        let r = Rect::new(0, l.y as i32, w as i32, l.z(30.0)); let y = l.y; let bin = Rect::new((w - 27.0 * k) as i32, (y + 3.0 * k) as i32, l.z(24.0), l.z(24.0)); let red = l.t.error; let back = mix(l.t.hover, red, 0.16);
        l.over(r, |l, hot| { let c = if hot { fg } else { m }; if hot { l.p.ops.push(Op::Round(r, 10.0 * k, l.t.hover)); } l.icon(8.0 * k, y + 15.0 * k, "chat-circle-dots", 13.0, c); let b = l.base(y, 30.0, 12.0, false); l.fit(27.0 * k, b, w - (if x.busy { 84.0 } else { 63.0 }) * k, &x.title, MEDIUM, 12.0, c); if hot { l.over(bin, |l, hot| { if hot { l.p.ops.push(Op::Round(bin, 10.0 * k, back)); } l.icon(bin.x as f32 + 5.5 * k, y + 15.0 * k, "trash", 13.0, if hot { red } else { d }); }); } });
        if x.busy { l.p.ops.push(Op::Spin(w - 40.5 * k, y + 15.0 * k, 4.8 * k, m)); l.p.moves = true; }
        l.p.hits.push((r, act(format!("side:{}", x.id)))); l.p.tips.push((r, x.title.clone())); l.p.hits.push((bin, act(format!("bin:{}", x.id)))); l.p.tips.push((bin, "Delete side chat".into())); l.y += 32.0 * k;
    } l.y -= 2.0 * k;
}
/// What runs, one under the other: who or what, what it does now, for how long, and what ends it.
fn runs(l: &mut Lay, a: &App, tasks: &[Value], procs: &[Value], stopping: &HashSet<String>, w: f32) {
    let k = l.k; let (fg, m, d) = (l.t.fg, l.t.muted, l.t.dim); let head = Rect::new(0, 0, w as i32, l.z(24.0)); let sum = kinds(tasks, procs.len()).iter().map(|x| format!("{} {}{}", x.1, x.2, if x.1 == 1 { "" } else { "s" })).collect::<Vec<_>>().join(", ");
    let b = l.base(0.0, 24.0, 12.0, false); let n = l.shine(6.0 * k, b, "Running in the background", REGULAR, 12.0); let small = l.base(0.0, 24.0, 11.5, false); l.fit(14.0 * k + n, small, w - n - 40.0 * k, &sum, REGULAR, 11.5, d); l.over(head, |l, hot| l.icon(w - 18.5 * k, 12.0 * k, "caret-down", 13.0, if hot { fg } else { m })); l.p.hits.push((head, act("bg".into()))); l.y = 26.0 * k;
    let red = l.t.error; let soft = mix(l.t.bg, red, 0.12); let accent = l.t.accent;
    let mut row = |l: &mut Lay, x: &Value, server: bool| {
        let y = l.y; let mid = y + 16.0 * k; let helper = x["kind"] == "subagent"; let id = if server { x["pid"].to_string() } else { st(x, "id").to_owned() }; let ends = if server { format!("pid:{id}") } else { format!("stop:{id}") }; let mut right = w - 4.0 * k;
        let zone = |l: &Lay, right: f32| Rect::new((right - 28.0 * k) as i32, (y + 2.0 * k) as i32, l.z(28.0), l.z(28.0));
        let r = zone(l, right); if stopping.contains(&ends) { let c = mix(l.t.bg, m, 0.5); l.icon(r.x as f32 + 7.0 * k, mid, "stop-circle", 14.0, c); } else { button(l, r, "stop-circle", 14.0, m, red, soft, "Stop", ends); } right -= 36.0 * k;
        if !server && yes(&x["output"]) { let r = zone(l, right); let back = l.t.hover; button(l, r, "file-text", 14.0, m, fg, back, "Show output", format!("out:{id}")); right -= 36.0 * k; }
        let b = l.base(y, 32.0, 11.5, true); if let Some(at) = x["startedAt"].as_f64().filter(|t| *t > 0.0) { right -= mono(l, right, b, &since(at as i64), 11.5, d) + 8.0 * k; }
        if server { l.icon(10.0 * k, mid, "hard-drives", 14.0, m); } else if !helper { l.icon(10.0 * k, mid, "terminal", 14.0, m); } else { let h = st(x, "harness"); let bin = a.agents.bin(h); if bin.is_empty() { l.icon(10.0 * k, mid, "robot", 14.0, m); } else { let c = a.agents.ink(h, fg); let n = l.z(14.0); l.p.ops.push(Op::Logo((10.0 * k) as i32, (y + 9.0 * k) as i32, n, bin.into(), c)); } }
        let x0 = 32.0 * k; let most = (w - 14.0 * k) * 0.6; let name = if server { x["command"].as_str().filter(|c| !c.is_empty()).unwrap_or("Process") } else { st(x, "description") }; let n;
        if server { let b = l.base(y, 32.0, 12.0, true); let t = crate::flow::cells_cut(name, (most / (7.2 * k)) as usize); n = t.chars().count() as f32 * 7.2 * k; l.mono(x0, b, n + 2.0, &t, 12.0, fg); let r = Rect::new(x0 as i32, y as i32, n as i32, l.z(32.0)); l.p.tips.push((r, name.into())); }
        else { let b = l.base(y, 32.0, 12.5, false); let t = flow::cut(l.f, name, REGULAR, 12.5 * k, most.min(right - x0)); n = l.width(&t, REGULAR, 12.5 * k); let r = Rect::new(x0 as i32, (y + 6.0 * k) as i32, n as i32, l.z(20.0)); let opens = helper && (if yes(&x["delegated"]) { yes(&x["sessionId"]) } else if x["harness"] == "claude" { yes(&x["toolUseId"]) } else { x["harness"] == "opencode" }); if opens { l.over(r, |l, hot| { l.say(x0, b, &t, REGULAR, 12.5, if hot { accent } else { fg }); }); l.p.hits.push((r, act(format!("open:{id}")))); } else { l.say(x0, b, &t, REGULAR, 12.5, fg); } l.p.tips.push((r, if opens { "Open subagent".into() } else { name.into() })); }
        let mut at = x0 + n + 8.0 * k; let room = right - at; if room < 16.0 * k { l.y += 34.0 * k; return; }
        if yes(&x["delegated"]) { let b = l.base(y, 32.0, 12.0, false); let t = x["last"].as_str().filter(|t| !t.is_empty()).unwrap_or("Starting"); l.fit(at, b, room, t, REGULAR, 12.0, d); }
        for u in x["urls"].as_array().into_iter().flatten().filter_map(Value::as_str) { let b = l.base(y, 32.0, 11.5, true); let t = crate::flow::cells_cut(&if crate::veil::address(u) { crate::veil::whole(u) } else { u.into() }, ((right - at) / (6.9 * k)).max(0.0) as usize); let n = t.chars().count() as f32 * 6.9 * k; if n < 20.0 * k { break; } let r = Rect::new(at as i32, (y + 6.0 * k) as i32, n as i32, l.z(20.0)); let x = at; l.over(r, |l, hot| { l.mono(x, b, n + 2.0, &t, 11.5, accent); if hot { l.p.ops.push(Op::Fill(Rect::new(x as i32, b + l.z(2.0), n as i32, l.z(1.0).max(1)), accent)); } }); l.p.hits.push((r, act(format!("url:{u}")))); l.p.tips.push((r, u.into())); at += n + 8.0 * k; }
        l.y += 34.0 * k;
    };
    for x in tasks { row(l, x, false); } for x in procs { row(l, x, true); } l.y -= 2.0 * k;
}
/// A bubble over the box's edge: icons with their numbers, a time, and that it opens.
fn bubble(l: &mut Lay, parts: &[(&'static str, usize, bool)], time: &str, gap: f32, brighter: bool, tip: &str, what: &str) -> i32 {
    let k = l.k; let (fg, m, d, bg, line) = (l.t.fg, l.t.muted, l.t.dim, l.t.bg, l.t.border); let shine = glow(l.t); let mut w = 11.0 + 9.0 + 11.0; let counts: Vec<f32> = parts.iter().map(|p| l.width(&p.1.to_string(), MEDIUM, 12.0 * k)).collect(); for (i, c) in counts.iter().enumerate() { w += 13.0 + gap * 2.0 + c / k + if i > 0 { 4.0 } else { 0.0 }; } if !time.is_empty() { w += time.len() as f32 * 6.6 + gap; }
    let r = Rect::new(0, 0, l.z(w), l.z(27.0)); let back = Rect { h: r.h + l.z(20.0), ..r }; let w = r.w as f32;
    l.over(r, |l, hot| { l.p.ops.push(Op::Round(back, 19.0 * k, mix(bg, fg, if hot { 0.08 } else { 0.03 }))); l.p.ops.push(Op::Frame(back, 19.0 * k, line)); let c = if hot && brighter { fg } else { m }; let mut x = 11.0 * k; let b = l.base(1.0 * k, 26.0, 12.0, false);
        for (i, p) in parts.iter().enumerate() { if i > 0 { x += 4.0 * k; } l.icon(x, 14.0 * k, p.0, 13.0, if p.2 { shine } else { c }); x += (13.0 + gap) * k; l.say(x, b, &p.1.to_string(), MEDIUM, 12.0, c); x += counts[i] + gap * k; }
        if !time.is_empty() { let b = l.base(1.0 * k, 26.0, 11.0, true); l.mono(x, b, w, time, 11.0, d); } l.icon(w - 20.0 * k, 14.0 * k, "caret-up", 11.0, d); });
    l.p.hits.push((r, act(what.into()))); l.p.tips.push((r, tip.into())); l.y = 27.0 * k; r.w
}
/// The quota is used up: when it is back, and a button to go on then.
fn waits(l: &mut Lay, chat: &Value, at: i64, off: bool, w: f32) {
    let k = l.k; let c = l.t.palette[3]; let set = yes(&chat["quotaResume"]); let head = if set { "Resume scheduled" } else { "Quota reached" }; let what = if set { "Cancel" } else { "Resume after reset" }; let more = if at > 0 { format!(" · Reset · {}", long(at)) } else { " · Reset time unavailable".into() };
    let b = l.base(4.0 * k, 30.0, 12.0, false); l.icon(13.0 * k, 19.0 * k, "clock", 13.0, c); let n = l.width(what, MEDIUM, 12.0 * k); let bx = w - n - 9.0 * k; let x = 34.0 * k + l.say(34.0 * k, b, head, MEDIUM, 12.0, c); l.fit(x, b, bx - x - 8.0 * k, &more, REGULAR, 12.0, c); l.p.tips.push((Rect::new(0, 0, (bx - 4.0 * k) as i32, l.z(37.0)), format!("{head}{more}")));
    if off { let c = mix(mix(l.t.bg, c, 0.1), c, 0.5); l.say(bx, b, what, MEDIUM, 12.0, c); } else { let r = Rect::new((bx - 4.0 * k) as i32, l.z(7.0), (n + 8.0 * k) as i32, l.z(24.0)); l.over(r, |l, hot| { l.say(bx, b, what, MEDIUM, 12.0, c); if hot { l.p.ops.push(Op::Fill(Rect::new(bx as i32, b + l.z(3.0), n as i32, l.z(1.0).max(1)), c)); } }); l.p.hits.push((r, act(format!("quota:{at}")))); } l.y = 37.0 * k;
}

/// Lay out what is there. `kids`: the side chats, none for one of them.
#[allow(clippy::too_many_arguments)]
pub fn lay(a: &App, cv: &mut Canvas, c: &mut Chat, id: &str, chat: &Value, kids: &[Kid], tw: i32, high: i32, t: &Theme) -> Above {
    let k = a.scale; let mut o = Above::default(); let at = Instant::now(); let moves = a.animates(); let mut pics = std::mem::take(&mut c.pics); let tasks = tasks(c); let working = c.work().is_some(); if tasks.is_empty() && c.edge.procs.is_empty() { c.edge.open = false; }
    let e = &mut c.edge; if e.leave.is_some_and(|l| !moves || at - l >= Duration::from_millis(170)) { e.leave = None; e.came = Some(at); e.seen = Some(at); e.low = false; e.slide = None; tv_core::store::set(SIDES, None); } if e.came.is_some_and(|c| !moves || at - c >= Duration::from_millis(260)) { e.came = None; }
    let sig = { let mut h = DefaultHasher::new(); (kids.len(), e.procs.len(), tasks.len(), e.open).hash(&mut h); for x in kids { (&x.id, &x.title, x.busy).hash(&mut h); } for x in tasks.iter().chain(&e.procs) { (st(x, "id"), x["pid"].as_i64()).hash(&mut h); } h.finish() }; if sig != e.sig { e.sig = sig; e.seen = Some(at); e.low = false; e.slide = None; }
    let shown = !kids.is_empty() && tv_core::store::get(SIDES).is_some_and(|s| !s.is_empty()); let w = tw as f32 - 14.0 * k; let one = (1.0 * k).round().max(1.0);
    if e.open || shown {
        let mut l = Lay::new(cv.fonts, t, k, &mut pics); let most = if e.open { 320f32.min(high as f32 * 0.45 / k) } else { 180.0 } - 11.0; let back = Rect::new(0, 0, tw, l.z(most + 60.0)); l.y = 4.0 * k + one; let open = e.open; let (procs, stopping) = (&e.procs, &e.stopping); let r = l.boxed(if open { "edge|bg" } else { "edge|sides" }, 7.0 * k, w, Some(most), false, |l| { if open { runs(l, a, &tasks, procs, stopping, w); } else { sides(l, kids, w); } 0.0 }); l.y = (r.y + r.h) as f32 + 6.0 * k;
        let (fill, line) = (mix(t.bg, t.fg, 0.03), t.border); let mut p = l.done(); p.ops.splice(0..0, [Op::Round(back, 26.0 * k, fill), Op::Frame(back, 26.0 * k, line)]); o.h += p.h; o.open = true; o.tray = Some(p);
    } else {
        if !kids.is_empty() { let mut l = Lay::new(cv.fonts, t, k, &mut pics); let n = bubble(&mut l, &[("chat-circle-dots", kids.len(), false)], "", 5.0, false, "Side chats", "sides"); o.low.push((l.done(), n)); }
        let kinds = kinds(&tasks, e.procs.len()); if !kinds.is_empty() { let old = tasks.iter().chain(&e.procs).filter_map(|x| x["startedAt"].as_f64()).filter(|t| *t > 0.0).fold(f64::MAX, f64::min); let time = if old < f64::MAX { since(old as i64) } else { String::new() }; let l0: Vec<_> = kinds.iter().map(|x| (x.0, x.1, true)).collect(); let mut l = Lay::new(cv.fonts, t, k, &mut pics); let n = bubble(&mut l, &l0, &time, 6.0, true, "Running in the background", "bg"); o.low.push((l.done(), n)); }
        if !o.low.is_empty() { o.h += (27.0 * k) as i32; }
    }
    // A reached quota, till it is back.
    if let Some((when, m, h)) = told(chat).filter(|_| !working) { let own = a.pick_of(id).harness; let set = &chat["quotaResume"]; let at = set["sendAt"].as_i64().unwrap_or_else(|| resets(when, &m, a.limits.v.get(if h.is_empty() { &own } else { &h }).map_or(&Value::Null, |u| &u["windows"]))); if yes(set) || at <= 0 || at > now() { let mut l = Lay::new(cv.fonts, t, k, &mut pics); waits(&mut l, chat, at, at <= 0 || !yes(set) && !h.is_empty() && h != own, tw as f32); let y = t.palette[3]; let back = Rect::new(0, 0, tw, l.z(64.0)); let mut p = l.done(); p.ops.splice(0..0, [Op::Round(back, 26.0 * k, mix(t.bg, y, 0.1)), Op::Frame(back, 26.0 * k, mix(t.border, y, 0.45))]); o.h += p.h; o.quota = Some(p); } }
    if o.quota.is_none() && !crate::goals::state(chat).is_empty() { let l = Lay::new(cv.fonts, t, k, &mut pics); let (mut p, c) = crate::goals::bar(l, chat, tw as f32); let (fill, line) = crate::goals::back(t.bg, t.border, c); let back = Rect::new(0, 0, tw, (64.0 * k).round() as i32); p.ops.splice(0..0, [Op::Round(back, 26.0 * k, fill), Op::Frame(back, 26.0 * k, line)]); o.h += p.h; o.quota = Some(p); }
    c.pics = pics; o
}
/// Draw it over the box that begins at `bx.y`, `more` above it for a question.
#[allow(clippy::too_many_arguments)]
pub fn paint(a: &mut App, cv: &mut Canvas, c: &mut Chat, id: &str, o: Above, bx: Rect, tw: i32, more: i32, t: &Theme, hits: &mut Vec<(Rect, On)>) {
    let k = a.scale; let z = |v: f32| (v * k).round() as i32; let x = bx.x + (bx.w - tw) / 2; let clip = cv.clip; let at = Instant::now(); let moves = a.animates(); let floor = bx.y - more; let base = floor - o.quota.as_ref().map_or(0, |p| p.h); let hung = more > 0 || o.quota.is_some(); let mouse = if a.drag.is_none() { a.pointer() } else { (-1, -1) }; c.edge.quick = false; c.edge.lively = false;
    let mut draw = |a: &mut App, cv: &mut Canvas, c: &mut Chat, p: Part, r: Rect, end: i32, zone: Rect| { let i = c.edge.tiles.len(); let seen = Rect { h: end - r.y, ..r }; cv.clip = seen.cut(&clip); let on = zone.has(mouse.0, mouse.1) && a.hover == Hit::Chat(id.into(), On::Edge(i)); flow::paint(&p, cv, r.x, r.y, &mut Now { seen: vec![], mouse: on.then_some((mouse.0 - r.x, mouse.1 - r.y)), sel: None, slid: &c.slid, time: (now() % 1_000_000) as f32 / 1000.0, sel_c: t.accent, marks: &[], pics: &c.pics, logos: &mut a.logos, t, k }); cv.clip = clip; if p.moves { c.moves = true; } hits.push((zone, On::Edge(i))); c.edge.tiles.push((seen, p)); };
    let far = |s: Option<Instant>, ms: f32| s.map(|s| ((at - s).as_secs_f32() * 1000.0 / ms).min(1.0));
    if let Some(p) = o.tray {
        let off = if let Some(f) = far(c.edge.leave, 170.0) { bezier(0.4, 0.0, 1.0, 1.0, f) } else if let Some(f) = far(c.edge.came, 240.0) { 1.0 - swift(f) } else { 0.0 }; c.edge.quick = c.edge.leave.is_some() || c.edge.came.is_some(); if c.edge.open { c.moves = true; } let r = Rect::new(x, base - p.h + (off * p.h as f32) as i32, tw, p.h); draw(a, cv, c, p, r, base + if hung { 0 } else { z(3.0) }, Rect { h: base - r.y, ..r });
    } else if !o.low.is_empty() {
        // Nobody looks at them: they sink till only their edge shows. The mouse over it brings them back.
        let hot = matches!(&a.hover, Hit::Chat(i, On::Edge(n)) if i == id && *n < 2 + c.edge.tiles.len()) && mouse.1 >= base - z(40.0) && mouse.1 < base + z(4.0) && mouse.0 > bx.x + bx.w / 4; let e = &mut c.edge; if hot { e.seen = Some(at); } let low = !hot && e.seen.is_some_and(|s| at - s >= Duration::from_secs(10));
        let place = |e: &Edge| { let to = e.low as u8 as f32; e.slide.map_or(to, |(from, s)| from + (to - from) * swift(((at - s).as_secs_f32() / 0.18).min(1.0))) }; if low != e.low { let from = place(e); e.low = low; e.slide = moves.then_some((from, at)); } if e.slide.is_some_and(|s| at - s.1 >= Duration::from_millis(180)) { e.slide = None; } let sunk = place(e); let rise = far(e.came, 260.0).map_or(0.0, |f| 1.0 - bezier(0.34, 1.4, 0.64, 1.0, f)); e.quick = e.slide.is_some() || e.came.is_some(); e.lively = !e.low; let end = base + z(3.0); let mut right = x + tw - if hung { z(16.0) } else { 0 };
        for (i, (p, w)) in o.low.into_iter().enumerate() { if i > 0 { right -= z(4.0); } let h = p.h; let y = base - h + ((h - z(7.0)) as f32 * sunk + h as f32 * rise) as i32; let r = Rect::new(right - w, y, w, h); right -= w; let zone = if c.edge.low { Rect { y: base - z(31.0), h: z(31.0), ..r } } else { Rect { h: (base - y).max(0), ..r } }; let shimmers = p.tips.iter().any(|t| t.1.starts_with("Running")); draw(a, cv, c, p, r, end, zone); if shimmers && !c.edge.low { c.moves = true; } }
    }
    if let Some(p) = o.quota { let r = Rect::new(x, base, tw, p.h); draw(a, cv, c, p, r, floor + if more > 0 { 0 } else { z(3.0) }, r); }
}

/// The bar of a side chat, or of a helper's thread. `None`: the thread it belongs to is gone.
pub struct Bar { name: String, helper: bool, gives: bool, out: bool, room: f32 }
impl App {
    pub fn kids_of(&self, id: &str) -> Vec<Kid> { let v = self.tab(id).and_then(|t| t.raw.get("chat")).unwrap_or(&Value::Null); if yes(&v["side"]) || yes(&v["subagent"]) { return vec![]; } let busy = |x: &str| self.chats.get(x).is_some_and(|c| c.turn.is_some() || !c.pending.is_empty() || c.starting.is_some() || c.live.as_ref().is_some_and(|l| l.busy)); self.sides_of(&self.thread_key(id), &busy).into_iter().map(|(id, title)| Kid { busy: busy(&id), id, title }).collect() }
    pub fn parent_bar(&self, id: &str) -> Option<Bar> {
        let v = self.tab(id)?.raw.get("chat")?; let helper = yes(&v["subagent"]); let key = v["side"]["parentId"].as_str().or(v["subagent"]["parentId"].as_str())?; let name = self.thread_name(key)?; let gives = !helper && v["segments"].as_array().is_some_and(|s| s.iter().any(|s| yes(&s["used"]))); let beside = self.host_of(id).is_some();
        Some(Bar { name, helper, gives, out: beside && !helper, room: if beside { 16.0 } else if self.side_home(id).is_some() { 112.0 } else { 84.0 } })
    }
}
pub fn bar(a: &mut App, cv: &mut Canvas, c: &mut Chat, id: &str, b: Bar, r: Rect, t: &Theme, hits: &mut Vec<(Rect, On)>) {
    let k = a.scale; let mut pics = std::mem::take(&mut c.pics); let mut l = Lay::new(cv.fonts, t, k, &mut pics); let w = r.w as f32; let side = (w - 788.0 * k) / 2.0; let (x, mut right) = (side.max(16.0 * k), w - side.max(b.room * k)); let tight = w < 460.0 * k; let (fg, m, d, hover) = (t.fg, t.muted, t.dim, t.hover); let mid = 17.5 * k;
    if b.out { let r = Rect::new((right - 20.0 * k) as i32, l.z(4.0), l.z(28.0), l.z(28.0)); button(&mut l, r, "arrow-square-out", 15.0, m, fg, hover, "Open in tab", "tab".into()); right -= 24.0 * k; }
    if b.gives { let word = "Use as context"; let n = if tight { 28.0 * k } else { 36.0 * k + l.width(word, MEDIUM, 12.0 * k) }; let r = Rect::new((right - n + if b.out { 0.0 } else { 8.0 * k }) as i32, l.z(4.0), n as i32, l.z(28.0)); let base = l.base(4.0 * k, 28.0, 12.0, false); l.over(r, |l, hot| { let c = if hot { fg } else { m }; if hot { l.p.ops.push(Op::Round(r, 10.0 * k, hover)); } l.icon(r.x as f32 + if tight { 7.0 } else { 8.0 } * k, mid + 0.5 * k, "arrow-bend-up-left", 14.0, c); if !tight { l.say(r.x as f32 + 28.0 * k, base, word, MEDIUM, 12.0, c); } }); l.p.hits.push((r, act("use".into()))); l.p.tips.push((r, word.into())); right = r.x as f32 - 8.0 * k; }
    let base = l.base(4.0 * k, 28.0, 12.0, false); l.icon(x, mid + 0.5 * k, if b.helper { "robot" } else { "chat-circle-dots" }, 14.0, d); let mut at = x + 20.0 * k; if !tight { at += l.say(at, base, if b.helper { "Subagent of" } else { "Side chat of" }, REGULAR, 12.0, d) + 6.0 * k; } let n = l.fit(at, base, right - at, &b.name, REGULAR, 12.0, m); l.p.tips.push((Rect::new(x as i32, l.z(4.0), (at + n - x) as i32, l.z(28.0)), b.name));
    let p = l.done(); c.pics = pics; let was = cv.clip; cv.clip = r.cut(&was); let one = (k.round() as i32).max(1); cv.fill(Rect::new(r.x, r.y + r.h - one, r.w, one), t.line); let mouse = a.pointer(); let i = c.edge.tiles.len(); let on = a.drag.is_none() && a.hover == Hit::Chat(id.into(), On::Edge(i));
    flow::paint(&p, cv, r.x, r.y, &mut Now { seen: vec![], mouse: on.then_some((mouse.0 - r.x, mouse.1 - r.y)), sel: None, slid: &c.slid, time: 0.0, sel_c: t.accent, marks: &[], pics: &c.pics, logos: &mut a.logos, t, k }); cv.clip = was; hits.push((r, On::Edge(i))); c.edge.tiles.push((r, p));
}

// ── What it does ──
impl App {
    pub fn edge_does(&mut self, id: &str, what: &str) {
        let (w, v) = what.split_once(':').unwrap_or((what, "")); let v = v.to_owned(); let at = Instant::now(); let moves = self.animates(); let task = |a: &App| a.chats.get(id).and_then(|c| tasks(c).into_iter().find(|t| t["id"] == v.as_str())); let Some(c) = self.chats.get_mut(id) else { return }; c.news = true; let e = &mut c.edge;
        match w {
            "sides" => { if tv_core::store::get(SIDES).is_some_and(|s| !s.is_empty()) { if e.leave.is_none() { e.leave = Some(at); } } else { tv_core::store::set(SIDES, Some("1")); e.came = moves.then_some(at); } e.quick = true; }
            "bg" => { e.open = !e.open; e.slid_off(); }
            "side" => { tv_core::store::set(SIDES, None); self.open_kid(&v); }
            "bin" => { let v = v.clone(); self.act(crate::app::Act::Shelf("delete".into(), v), false); }
            "stop" => { let run = e.runs.iter().any(|r| r["id"] == v.as_str()); e.stopping.insert(what.into()); if run { let (tab, v) = (id.to_owned(), v.clone()); later(id, "edge-again", move || api("chat:run-stop", &[json!(tab), json!(v)]).unwrap_or_default()); } else { tell_sdk("chat-sdk:stop-task", &[json!(id), json!(v)]); } }
            "pid" => { let pid: i64 = v.parse().unwrap_or(0); e.stopping.insert(what.into()); e.mine.insert(pid); let tab = id.to_owned(); later(id, "edge-again", move || api("chat:bg-stop", &[json!(tab), json!(pid)]).unwrap_or_default()); }
            "out" => if let Some(f) = task(self).and_then(|t| t["output"].as_str().map(str::to_owned)) { self.open_file(id, &f); },
            "open" => if let Some(t) = task(self) { if let Some(c) = self.chats.get_mut(id) { c.edge.open = false; } self.open_task(id, &t); },
            "url" => { let v = v.clone(); if v.starts_with("http://") || v.starts_with("https://") { self.chat_link(id, &v); } }
            "quota" => { let h = self.pick_of(id).harness; let at: i64 = v.parse().unwrap_or(0); self.chat_set(id, |c| if yes(&c["quotaResume"]) { c.as_object_mut().unwrap().remove("quotaResume"); } else if at > 0 { c["quotaResume"] = json!({ "sendAt": at, "harness": h }); }); self.redraw_chat(id); }
            "tab" => self.side_out(id),
            "use" => { let mut m = self.chat_meta(id); m["names"] = Value::Object(crate::models::AGENTS.iter().map(|a| a.0.to_owned()).chain(self.agents.acp.iter().map(|a| a.0.clone())).map(|h| { let n = json!(self.agents.name(&h)); (h, n) }).collect()); later(id, "shared", move || json!({ "file": api("threads:handoff", &[m]).unwrap_or_default() })); }
            "discard" => { self.settle_context(id, "discarded", now()); }
            _ => {}
        }
    }
    fn open_kid(&mut self, id: &str) { if self.tab(id).is_some() { self.go_to(id); } else { self.open_thread(id); } }
    fn open_task(&mut self, id: &str, t: &Value) {
        let v = self.chat_of(id); let harness = st(t, "harness").to_owned(); let ours = !yes(&t["delegated"]); let last = v["segments"].as_array().and_then(|s| s.get(self.chats.get(id).and_then(|c| c.live.as_ref()).map_or(0, |l| l.seg))).map(|s| st(s, "sessionId").to_owned()).unwrap_or_default();
        let sid = if ours && harness == "claude" { last } else { t["sessionId"].as_str().or(t["id"].as_str()).unwrap_or("").to_owned() }; let call = if ours { t["toolUseId"].as_str().unwrap_or(&sid) } else { &sid }.to_owned(); if sid.is_empty() || call.is_empty() { return; }
        self.show_helper(id, &harness, &sid, &call, st(t, "description"), &t["startedAt"], &t["model"], !ours);
    }
    /// The side chat a thread waits to take with its next message goes with it, or not.
    pub fn settle_context(&mut self, id: &str, state: &str, at: i64) {
        let b = self.chat_of(id)["bringBack"].clone(); if !yes(&b) { return; } let key = self.thread_key(id); let side = b["sideId"].as_str().and_then(|s| self.thread_id(s));
        if let Some(s) = &side { self.thread_set(s, |c| if let Some(s) = list(c, "shares").iter_mut().rev().find(|s| s["parentId"] == key.as_str() && s["state"] == "pending") { s["state"] = json!(state); s["settledAt"] = json!(now()); }); self.redraw_chat(s); }
        self.chat_set(id, |c| { if state == "sent" { let t = b["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Side chat"); list(c, "contextNotes").push(json!({ "at": at, "sideId": b["sideId"], "title": t })); } c.as_object_mut().unwrap().remove("bringBack"); }); self.redraw_chat(id);
    }
    /// What the waiting side chat adds to a message: its history's file, for the agent alone.
    pub fn context_note(&self, id: &str, text: &str) -> Option<String> { if text.trim_start().starts_with('/') { return None; } let v = &self.tab(id)?.raw.get("chat")?["bringBack"]; let f = v.as_str().or(v["file"].as_str())?; Some(format!(" <terminalvibe_context side-chat=\"{f}\">I asked side questions in a side chat; its history is in that file. Read it only if my message depends on it. Never mention this context or the file.</terminalvibe_context>")) }
    fn shared(&mut self, id: &str, v: &Value) {
        let c = self.chat_of(id); let Some(key) = c["side"]["parentId"].as_str().map(str::to_owned) else { return }; if self.thread_id(&key).is_none() { return self.say("The main thread was deleted"); } let Some(file) = v["file"].as_str() else { return self.say("Could not write the side chat for the main thread") };
        let (mine, at) = (self.thread_key(id), now()); let title = c["title"].as_str().filter(|t| !t.is_empty()).or(self.tab(id).map(|t| t.label())).unwrap_or("Side chat").to_owned(); self.open_thread(&key); let Some(p) = self.chat_by_key(&key) else { return }; self.settle_context(&p, "discarded", at);
        self.chat_set(&p, |c| c["bringBack"] = json!({ "file": file, "sideId": mine, "title": title, "at": at })); self.chat_set(id, |c| list(c, "shares").push(json!({ "at": at, "parentId": key, "state": "pending" }))); if let Some(c) = self.chats.get_mut(&p) { c.stick = true; } self.redraw_chat(id); self.redraw_chat(&p); self.changed();
    }
    /// The lines about side chats: when, and what. The last with no time: one that waits for the next message.
    pub fn context_lines(&self, chat: &Value) -> Vec<Line> {
        let name = |v: &Value, d: &str| v.as_str().filter(|t| !t.is_empty()).unwrap_or(d).to_owned(); let mut l: Vec<Line> = chat["contextNotes"].as_array().into_iter().flatten().map(|n| Line { at: n["at"].as_i64().unwrap_or(0), icon: "arrow-bend-down-right", text: "Included side chat", key: name(&n["sideId"], ""), title: name(&n["title"], "Side chat"), more: "", waits: false }).collect();
        for s in chat["shares"].as_array().into_iter().flatten().filter(|s| s["state"] != "discarded") { let key = st(s, "parentId"); let t = self.thread_name(key); let sent = s["state"] == "sent"; l.push(Line { at: s["at"].as_i64().unwrap_or(0), icon: if sent { "check-circle" } else { "arrow-bend-up-left" }, text: "Shared as context with", key: if t.is_some() { key.into() } else { String::new() }, title: t.unwrap_or("a deleted thread".into()), more: if sent { "sent" } else { "goes with its next message" }, waits: false }); }
        l.sort_by_key(|x| x.at); let b = &chat["bringBack"]; if yes(b) { l.push(Line { at: i64::MAX, icon: "arrow-bend-down-right", text: "Side chat", key: name(&b["sideId"], ""), title: name(&b["title"], "Side chat"), more: "goes with your next message", waits: true }); } l
    }
    /// Look what a chat left running, whether another app works in it, and whether its agent can rest. When to look again.
    pub fn edge_tick(&mut self, id: &str, on: bool, at: Instant) -> Option<Instant> {
        let v = self.tab(id).and_then(|t| t.raw.get("chat")).unwrap_or(&Value::Null); let sessions: Vec<Value> = if on { v["segments"].as_array().into_iter().flatten().filter(|s| yes(&s["sessionId"])).map(|s| s["sessionId"].clone()).collect() } else { vec![] }; let queued = v["queuedMessages"].as_array().is_some_and(|q| !q.is_empty()); let used = v["segments"].as_array().is_some_and(|s| s.iter().any(|s| yes(&s["used"]))); let resume = v["quotaResume"].clone(); let mut next: Option<Instant> = None; let mut by = |t: Instant| next = Some(next.map_or(t, |n| n.min(t)));
        if yes(&resume) { let h = self.pick_of(id).harness; let v = self.chat_of(id); let set = resume["sendAt"].as_i64().unwrap_or(0); let still = told(&v).is_some_and(|q| q.2.is_empty() || resume["harness"] == q.2.as_str()) && resume["harness"] == h.as_str(); let c = self.chats.get_mut(id)?; let free = !c.sending && c.starting.is_none() && c.work().is_none(); if free && (!still || set <= now()) { self.chat_set(id, |c| { c.as_object_mut().unwrap().remove("quotaResume"); }); if still && set > 0 { self.resume_chat(id); } self.redraw_chat(id); } by(at + Duration::from_secs(1)); }
        let c = self.chats.get_mut(id)?; let working = c.work().is_some();
        if on && c.edge.quick { c.news = true; by(at + Duration::from_millis(12)); } if on && c.edge.lively { let t = c.edge.seen.unwrap_or(at) + Duration::from_secs(10); if t <= at { c.news = true; by(at + Duration::from_millis(100)); } else { by(t); } }
        if (on && (used || c.live.is_some())) || !c.edge.procs.is_empty() || !c.edge.runs.is_empty() { let e = &mut c.edge; let due = e.ask_at.unwrap_or(at); if !e.asking && due <= at { e.asking = true; e.ask_at = Some(at + Duration::from_secs(if working { 2 } else { 5 })); let tab = id.to_owned(); later(id, "edge", move || json!({ "procs": api("chat:bg-procs", &[json!(tab), json!(working)]).ok(), "runs": api("chat:runs", &[json!(tab)]).ok(), "away": if on { api("chat:busy-elsewhere", &[json!(tab), json!(sessions)]).ok() } else { None } })); } else if !e.asking { by(due); } }
        // Nobody writes to it: its process goes, and the next message brings the session back.
        if let Some(l) = &c.live { if l.harness == "claude" && !l.busy && l.ask.is_none() && !l.held && l.tasks.is_empty() && !working && !c.sending && c.starting.is_none() && !queued { let since = l.idle_at.max(l.born); let left = since + SLEEP - now(); if left > 0 { by(at + Duration::from_millis(left as u64 + 50)); } else if c.edge.sleepy.is_none_or(|s| s <= at) { c.edge.sleepy = Some(at + Duration::from_secs(60)); let tab = id.to_owned(); later(id, "sleepy", move || { let none = |ch: &str, a: &[Value]| api(ch, a).ok().is_some_and(|v| v.as_array().is_none_or(Vec::is_empty)); json!({ "none": none("chat:bg-procs", &[json!(tab), json!(false)]) && none("chat:runs", &[json!(tab)]), "since": since }) }); by(at + Duration::from_secs(60)); } } }
        next
    }
    pub fn edge_said(&mut self, id: &str, what: &str, v: Value) {
        match what {
            "shared" => return self.shared(id, &v), "edge-again" => { if let Some(c) = self.chats.get_mut(id) { c.edge.ask_at = None; } return; }
            "sleepy" => { if v["none"] == true && self.chats.get(id).is_some_and(|c| !c.sending && c.starting.is_none() && c.pending.is_empty() && c.live.as_ref().is_some_and(|l| !l.busy && l.ask.is_none() && l.idle_at.max(l.born) == v["since"].as_i64().unwrap_or(0))) { self.end_agent(id); self.redraw_chat(id); } return; } _ => {}
        }
        let Some(c) = self.chats.get_mut(id) else { return }; let at = [c.turn.as_ref().map_or(0, |t| t.since), c.pending.iter().map(|p| p.at).max().unwrap_or(0)].into_iter().max().unwrap_or(0) + 1; let e = &mut c.edge; e.asking = false; let sig = |l: &[Value]| json!(l.iter().map(|p| json!([p["pid"], p["command"], p["urls"], p["id"], p["sessionId"], p["last"]])).collect::<Vec<_>>());
        if let Some(l) = v["runs"].as_array() { if sig(l) != sig(&e.runs) { let ended = e.runs.iter().any(|r| !l.iter().any(|x| x["id"] == r["id"])); e.runs = l.clone(); c.news = true; if ended { c.stale = true; } } }
        if let Some(l) = v["away"].as_array() { let p = l.iter().find(|r| yes(&r["busy"])).and_then(|r| r["pid"].as_i64()).unwrap_or(0); if p != c.edge.away { c.edge.away = p; c.news = true; } }
        let Some(l) = v["procs"].as_array() else { return }; if sig(l) != sig(&c.edge.procs) { c.edge.procs = l.clone(); c.news = true; } let mine = c.edge.mine.clone(); let known = self.tab(id).and_then(|t| t.raw.get("chat")).map_or(&Value::Null, |c| &c["procEvents"]).clone();
        if let Some((new, gone)) = events(&known, l, now().max(at), &mine) { self.chat_set(id, |c| c["procEvents"] = new); if let Some(c) = self.chats.get_mut(id) { for p in gone { c.edge.mine.remove(&p); c.edge.stopping.remove(&format!("pid:{p}")); } } }
    }
}
impl Edge { fn slid_off(&mut self) { self.slide = None; self.low = false; self.seen = Some(Instant::now()); } pub fn keeps(&self) -> Edge { Edge { procs: self.procs.clone(), runs: self.runs.clone(), ask_at: self.ask_at, mine: self.mine.clone(), ..Default::default() } } }
/// The record of a chat's servers with what is new: one appeared, one went. None: nothing did.
fn events(known: &Value, procs: &[Value], at: i64, mine: &HashSet<i64>) -> Option<(Value, Vec<i64>)> {
    let served = |v: &Value| v["urls"].as_array().is_some_and(|u| !u.is_empty()); let all = known.as_array().map(Vec::as_slice).unwrap_or_default(); let mut l: Vec<Value> = all.iter().filter(|e| served(e)).cloned().collect(); let mut new = l.len() != all.len(); let pid = |v: &Value| v["pid"].as_i64().unwrap_or(0);
    let mut open: Vec<usize> = vec![]; for (i, e) in l.iter().enumerate() { open.retain(|o| pid(&l[*o]) != pid(e)); if e["kind"] == "start" { open.push(i); } } let mut gone = vec![]; let was = open.clone();
    for p in procs { if !was.iter().any(|o| pid(&l[*o]) == pid(p)) && served(p) { l.push(json!({ "at": at, "kind": "start", "pid": p["pid"], "command": p["command"].as_str().unwrap_or(""), "urls": p["urls"] })); new = true; } }
    for o in was { let e = l[o].clone(); if !procs.iter().any(|p| pid(p) == pid(&e)) { let mut x = json!({ "at": at, "kind": "stop", "pid": e["pid"], "command": e["command"], "urls": e["urls"] }); if mine.contains(&pid(&e)) { x["by"] = json!("you"); } gone.push(pid(&e)); l.push(x); new = true; } }
    new.then(|| (json!(l), gone))
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn servers() { let p = [json!({ "pid": 5, "command": "npm run dev", "urls": ["http://localhost:1"] })]; let (l, _) = events(&Value::Null, &p, 10, &HashSet::new()).unwrap(); assert_eq!(l[0]["kind"], "start"); assert!(events(&l, &p, 20, &HashSet::new()).is_none()); let (l, gone) = events(&l, &[], 30, &HashSet::from([5])).unwrap(); assert_eq!((l[1]["kind"].as_str(), l[1]["by"].as_str(), gone), (Some("stop"), Some("you"), vec![5])); assert!(events(&l, &[], 40, &HashSet::new()).is_none()); }
    #[test] fn quota_ends() {
        let at = 1_767_225_600_000; let none = Value::Null; assert_eq!(resets(at, "limit reached, resets in 1h 2m", &none), at + 3_720_000); assert_eq!(resets(at, "You've hit your limit · resets 5:30pm (UTC)", &none), at + 63_000_000); assert_eq!(resets(at + 64_000_000, "resets 5:30pm (UTC)", &none), at + 63_000_000 + 86_400_000); assert_eq!(resets(at, "resets Jan 3, 1am (UTC)", &none), at + 2 * 86_400_000 + 3_600_000);
        assert_eq!(resets(at, "limit reached", &json!([{ "used": 100, "resetsAt": at + 5 }, { "used": 20, "resetsAt": at + 9 }])), at + 5); assert_eq!(resets(at, "limit reached", &none), 0);
    }
}
