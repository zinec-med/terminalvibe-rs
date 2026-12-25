//! An agent's cursor over a web page, as the original draws it: it glides on a spring and leaves a fading trail; a card
//! beside it says what it does and why; notes point at things. While it works the page is locked, with a bar in the
//! corner to unlock it or to take over. The page is copied to the window as it is, and this is painted over it.
use crate::app::{App, Hit};
use crate::font::{Fonts, MEDIUM, REGULAR};
use crate::hands;
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::theme::{mix, Rgb, Theme};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

type P = (f32, f32);
fn ms(n: u64) -> Duration { Duration::from_millis(n) }
fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
fn dist(a: P, b: P) -> f32 { (a.0 - b.0).hypot(a.1 - b.1) }
const INK: Rgb = 0x0d1017; const FRAME: u64 = 16;
/// How far along something is that takes `n` ms.
fn along(t: Instant, now: Instant, n: f32) -> f32 { (now.saturating_duration_since(t).as_secs_f32() * 1000.0 / n).clamp(0.0, 1.0) }

#[derive(Default, PartialEq, Clone, Copy, Debug)] enum Way { #[default] Still, Glide, Live, Path }
#[derive(Default, PartialEq, Clone, Copy, Debug)] enum Tone { #[default] Plain, Good, Bad }
/// The parts of a path, and how long it takes.
#[derive(Default)] struct Path { pts: Vec<P>, cum: Vec<f32>, long: f32, from: Option<Instant> }
#[derive(Default)] struct Card { step: Vec<String>, why: Vec<String>, tone: Tone, wait: bool, rest: bool, key: String, w: f32, h: f32 }
struct Note { shape: String, lines: Vec<String>, w: f32, h: f32, aim: Value, born: Instant, ends: Option<Instant> }
/// What an agent's work looks like over one page. All in the page's own pixels.
#[derive(Default)] pub struct Over {
    pos: Option<P>, v: P, way: Way, to: P, omega: f32, path: Path, done: Vec<u32>, finish: bool, by: Option<Instant>, last: Option<Instant>, trail: Vec<P>, line: Vec<P>, off_at: Option<Instant>, faded: Option<Instant>, ghost: Option<(Vec<P>, Instant)>,
    pulse: Option<(Instant, bool)>, soon: Option<bool>, pressed: bool, idle: Option<Instant>, away: bool, card: Card, rest_at: Option<Instant>, hide_at: Option<Instant>, opening: Option<bool>, on: Option<Instant>, off: Option<Instant>, dragged: bool,
    busy: bool, work: bool, pub takeover: bool, pub open: bool, pub left: bool, told: Option<bool>, quiet: Option<(Instant, u64)>, since: Option<Instant>, notes: BTreeMap<String, Note>, spot: u8, hover: Option<Instant>, unhover: Option<Instant>, pub drawn: Vec<Rect>, /** When the page below was last looked at, and is being looked at. (Only pages in windows of their own.) */ pub looked: Option<Instant>, pub looking: Option<Instant>, icon: String, pub ws: String, beat: Option<Instant>, /** When it last did something. */ beat_at: Option<Instant>,
    /// It ended a stroke where nothing has a name: what it followed before must not call it back.
    apart: bool, aim: Option<P>,
}
impl Over {
    /// The user can't get at the page now.
    pub fn blocked(&self) -> bool { self.locked() && !self.open }
    pub fn locked(&self) -> bool { (self.busy || self.work) && !self.takeover }
    pub fn works(&self) -> bool { self.busy || self.work }
    fn seen(&self) -> bool { self.on.is_some() && self.pos.is_some() }
    fn free(&mut self) { for d in self.done.drain(..) { hands::done(d); } self.by = None; }
    fn stop(&mut self) { self.free(); self.way = Way::Still; }
    fn ghosts(&mut self, now: Instant) { if self.line.len() > 1 && self.faded.is_none() { self.ghost = Some((std::mem::take(&mut self.line), now)); } self.line.clear(); self.faded = None; self.off_at = None; }
    fn restart(&mut self) { self.trail = self.pos.into_iter().collect(); self.line.clear(); }
    fn go(&mut self, w: Way, to: P, omega: f32) { if self.way == Way::Still { self.last = None; } (self.way, self.to, self.omega) = (w, to, omega); }
    fn glide(&mut self, to: P, omega: f32, now: Instant) { self.stop(); self.ghosts(now); self.restart(); self.go(Way::Glide, to, omega); self.finish = true; }
    fn live(&mut self, to: P, finish: bool, now: Instant) { if matches!(self.way, Way::Glide | Way::Path) { self.stop(); } if self.way != Way::Live { self.ghosts(now); self.restart(); } self.go(Way::Live, to, 24.0); self.finish = finish; }
    fn snap(&mut self, p: P) { self.stop(); (self.pos, self.v) = (Some(p), (0.0, 0.0)); self.trail = vec![p]; self.line.clear(); }
    fn fade_soon(&mut self, now: Instant) { self.rest_at = Some(now + ms(5000)); self.off_at = Some(now + ms(3000)); }
    fn beat_now(&mut self, soft: bool, now: Instant) { if self.on.is_none() { return; } self.beat_at = Some(now); self.pulse = Some((now, soft)); self.fade_soon(now); }
    /// It has arrived.
    fn arrive(&mut self, to: P, now: Instant) { let done = self.finish || matches!(self.way, Way::Glide if self.finish) || self.way == Way::Path; if self.way == Way::Path { self.pressed = false; } self.way = Way::Still; (self.pos, self.v) = (Some(to), (0.0, 0.0)); self.trail.push(to); self.line = std::mem::take(&mut self.trail); if done { self.dive(now); } self.free(); }
    fn dive(&mut self, now: Instant) { self.v = (0.0, 0.0); self.idle = Some(now); match self.soon.take() { Some(s) => self.beat_now(s, now), None => self.fade_soon(now) } }
    fn awake(&mut self, now: Instant) { (self.rest_at, self.off_at, self.hide_at, self.opening, self.off, self.away, self.idle) = (None, None, None, None, None, false, None); if self.faded.is_some() { self.line.clear(); self.faded = None; } self.on.get_or_insert(now); }
    /// One step of the spring that carries it: exact for how much time has passed, in parts it stays calm at.
    fn step(&mut self, now: Instant) {
        let Some(mut p) = self.pos else { self.stop(); return }; let past = self.last.map_or(16.0, |t| (now - t).as_secs_f32() * 1000.0).clamp(1.0, 50.0); self.last = Some(now); let mut to = self.to; let mut over = false;
        if self.way == Way::Path { let q = &self.path; let t = along(q.from.unwrap_or(now), now, q.long); let at = t * q.cum.last().copied().unwrap_or(0.0); let i = q.cum.partition_point(|c| *c < at).clamp(1, q.pts.len() - 1); let f = ((at - q.cum[i - 1]) / (q.cum[i] - q.cum[i - 1]).max(1e-6)).clamp(0.0, 1.0); let (a, b) = (q.pts[i - 1], q.pts[i]); to = (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f); over = t >= 1.0; if over { to = *q.pts.last().unwrap(); } self.to = to; }
        let (k, c) = (self.omega * self.omega, 2.0 * self.omega); let n = (past / 8.0).ceil().max(1.0); let d = past / 1000.0 / n;
        for _ in 0..n as i32 { self.v.0 += (k * (to.0 - p.0) - c * self.v.0) * d; self.v.1 += (k * (to.1 - p.1) - c * self.v.1) * d; p.0 += self.v.0 * d; p.1 += self.v.1 * d; }
        self.pos = Some(p); if self.trail.last().is_none_or(|l| dist(*l, p) >= 1.5) { self.trail.push(p); if self.trail.len() > 240 { let n = self.trail.len(); let mut i = 0; self.trail.retain(|_| { i += 1; i % 2 == 1 || i == n }); } } if self.trail.len() > 1 { self.line.clone_from(&self.trail); self.faded = None; }
        let far = dist(to, p); let fast = self.v.0.hypot(self.v.1); if if self.way == Way::Path { over && far < 1.5 } else { far < 0.4 && fast < 10.0 } || self.by.is_some_and(|t| t <= now) { let to = if self.way == Way::Path { *self.path.pts.last().unwrap() } else { to }; self.arrive(to, now); }
    }
    /// Where the card is, beside the cursor: below and right of it, else left, else along the edge.
    fn card_at(&self, w: f32, h: f32) -> Option<(f32, f32, f32, f32)> {
        let p = self.pos?; let (cw, ch) = if self.card.rest { (32.0, 32.0) } else { (self.card.w, self.card.h) }; let x = if p.0 + 14.0 + cw <= w - 8.0 { p.0 + 14.0 } else if p.0 - 6.0 - cw >= 8.0 { p.0 - 6.0 - cw } else { (w - 8.0 - cw).max(8.0) }; let y = if p.1 + 20.0 + ch <= h - 8.0 { p.1 + 20.0 } else { p.1 - 6.0 - ch }; Some((x, y, cw, ch))
    }
    /// The parts of the page it covers now.
    fn reach(&self, w: f32, h: f32, k: f32) -> Vec<Rect> {
        let mut l = vec![]; if self.on.is_none() { return l; } let mut add = |x0: f32, y0: f32, x1: f32, y1: f32| l.push(Rect::new((x0 * k).floor() as i32, (y0 * k).floor() as i32, ((x1 - x0) * k).ceil() as i32 + 2, ((y1 - y0) * k).ceil() as i32 + 2));
        if let Some(p) = self.pos { add(p.0 - 32.0, p.1 - 24.0, p.0 + 32.0, p.1 + 44.0); } if let Some((x, y, cw, ch)) = self.card_at(w, h) { add(x - 14.0, y - 8.0, x + cw + 14.0, y + ch + 22.0); }
        for t in [Some(&self.line), self.ghost.as_ref().map(|g| &g.0)].into_iter().flatten().filter(|t| t.len() > 1) { let e = |f: fn(f32, f32) -> f32, k: fn(&P) -> f32| t.iter().map(k).reduce(f).unwrap(); add(e(f32::min, |p| p.0) - 5.0, e(f32::min, |p| p.1) - 5.0, e(f32::max, |p| p.0) + 5.0, e(f32::max, |p| p.1) + 5.0); } l
    }
}
/// A smooth line through these points, eight steps from one to the next.
fn smooth(p: &[P]) -> Vec<P> {
    let mut out = vec![p[0]]; for i in 0..p.len() - 1 { let (a, b, c, d) = (p[i.saturating_sub(1)], p[i], p[i + 1], p[(i + 2).min(p.len() - 1)]); for s in 1..=8 { let t = s as f32 / 8.0; let (t2, t3) = (t * t, t * t * t); let f = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (3.0 * b - a - 3.0 * c + d) * t3); out.push((f(a.0, b.0, c.0, d.0), f(a.1, b.1, c.1, d.1))); } } out
}
/// A text in lines, as wide as they may be; a word too long for one is cut.
fn lines(f: &mut Fonts, t: &str, weight: usize, size: f32, most: f32) -> (Vec<String>, f32) {
    let (mut out, mut wide) = (vec![], 0f32); for para in t.split('\n') { let mut l = String::new(); for word in para.split_whitespace() {
        let next = if l.is_empty() { word.to_owned() } else { format!("{l} {word}") }; if f.line(&next, weight, size).1 <= most { l = next; continue; } if !l.is_empty() { out.push(std::mem::take(&mut l)); }
        for c in word.chars() { l.push(c); if l.chars().count() > 1 && f.line(&l, weight, size).1 > most { l.pop(); out.push(std::mem::take(&mut l)); l.push(c); } }
    } if !l.is_empty() { out.push(l); } } for l in &out { wide = wide.max(f.line(l, weight, size).1); } (out, wide)
}
impl App {
    /// Things don't move here by themselves.
    fn calm(&self) -> bool { !self.animates() }
    fn extent_of(&self, key: &str) -> (f32, f32) { let e = self.web.extent(key); (e.0, e.1) }
    /// Nobody sees the page: nothing needs to move there.
    fn unseen(&self, key: &str) -> bool { self.hidden || self.page_rect(key).is_none() }
    fn whole_page(&mut self, key: &str) { if let Some(r) = self.page_rect(key) { if let Some(p) = self.web.pages.get_mut(key) { p.news = vec![Rect::new(0, 0, r.w, r.h)]; } } }
    fn over_card(&mut self, key: &str, label: &str, tone: Tone) {
        let (w, _) = self.extent_of(key); let k = self.scale; let Some(o) = self.over.get_mut(key) else { return }; let (step, why) = label.split_once('\n').unwrap_or((label, "")); let id = format!("{step}\n{why}\n{tone:?}\n{}", o.icon); if o.card.key == id && !o.card.rest { return; }
        let most = 224f32.min(w - 16.0).max(80.0); let pad = if why.is_empty() { 22.0 } else { 24.0 }; let (s, sw) = lines(&mut self.fonts, step, MEDIUM, 13.0 * k, (most - pad - 26.0) * k); let (y, yw) = if why.is_empty() { (vec![], 0.0) } else { lines(&mut self.fonts, why, REGULAR, 12.0 * k, (most - pad) * k) };
        let h = 18.0 * s.len().max(1) as f32 + if y.is_empty() { 14.0 } else { 20.0 + 3.0 + 17.0 * y.len() as f32 }; let w = (pad + (sw / k + 26.0).max(yw / k)).min(most).ceil() + 1.0;
        o.card = Card { step: s, why: y, tone, wait: tone == Tone::Plain && (step.starts_with("Wait") && !step[4..].starts_with(char::is_alphanumeric) || step.starts_with("Opening ") || step == "Opening"), rest: false, key: id, w, h };
    }
    /// Whether the page is the agent's or the user's has changed.
    fn relock(&mut self, key: &str) {
        let Some(o) = self.over.get_mut(key) else { return }; let b = o.blocked(); if !o.locked() { o.since = None; } else if o.since.is_none() { o.since = Some(Instant::now()); }
        if o.told != Some(b) { o.told = Some(b); if let Some(n) = hands::number(key) { tv_core::page::call("browser:agent-lock", vec![json!({ "webContentsId": n }), json!(b)], |_| {}); } if b { if self.bar.as_deref() == Some(key) { self.bar = None; } if self.web.page(key).is_some_and(|p| p.picking) { self.web.run(key, crate::app::PICK + 1, "window.__tvPickCancel?.()"); } } }
        self.all = true;
    }
    fn over_ends(&mut self, key: &str) { let Some(o) = self.over.get_mut(key) else { return }; (o.work, o.left, o.open, o.quiet) = (false, false, false, None); self.relock(key); }
    fn over_gone(&mut self, key: &str) {
        self.over_ends(key); let Some(o) = self.over.get_mut(key) else { return }; o.stop(); let now = Instant::now(); if o.on.is_some() { o.off = Some(now); } (o.soon, o.dragged, o.pressed, o.rest_at, o.off_at, o.hide_at, o.opening, o.spot) = (None, false, false, None, None, None, None, 0); hands::event(key, "over", json!({})); let l: Vec<String> = o.notes.keys().cloned().collect(); for n in l { self.unnote(key, &n); }
    }
    fn unnote(&mut self, key: &str, id: &str) { if self.over.get_mut(key).is_some_and(|o| o.notes.remove(id).is_some()) { hands::event(key, "note-gone", json!({ "id": id })); self.whole_page(key); } }
    /// The agent of a pane has finished its turn: its cursors go, and its pages are the user's again.
    pub fn agent_rests(&mut self, pane: &str) {
        if self.over.is_empty() { return; } let ws = self.model.of_tab(pane).map(|w| w.id.clone()).unwrap_or_default(); let own: Vec<String> = self.pages_beside(pane).into_iter().map(|p| p.0).chain([pane.to_owned()]).collect();
        let others = self.ws_works(&ws, pane); let l: Vec<String> = self.over.iter().filter(|(k, o)| own.contains(k) || !others && o.ws == ws).map(|x| x.0.clone()).collect(); for k in l { hands::event(&k, "stop-run", json!({ "reason": "The agent's turn ended" })); self.over_gone(&k); }
    }
    fn ws_works(&self, ws: &str, but: &str) -> bool { self.model.ws.iter().find(|w| w.id == ws).is_some_and(|w| w.tabs().iter().any(|t| t.id != but && (self.working.contains_key(&t.id) || self.chats.get(&t.id).is_some_and(|c| c.turn.is_some())))) }

    // ── What the agent does ──
    pub fn cursor_does(&mut self, key: &str, what: &str, v: Value) {
        if self.web.page(key).is_none() && self.tab(key).is_none() { if let Some(d) = v["done"].as_u64() { hands::done(d as u32); } return; }
        let now = Instant::now(); let (w, h) = self.extent_of(key); let unseen = self.unseen(key); let ws = match self.host_of(key) { Some(h) => h, None => key.into() }; let ws = self.model.of_tab(&ws).map(|w| w.id.clone()).unwrap_or_default();
        let icon = v["icon"].as_str().map(|i| match i.strip_prefix("pane:") { Some(p) => { let p = self.host_of(p).filter(|_| !self.is_chat(p)).unwrap_or(p.into()); self.agent_of(&p) } None => i.into() }); let o = self.over.entry(key.into()).or_default(); o.ws = ws; if let Some(i) = icon.filter(|i| !i.is_empty()) { o.icon = i; }
        match what {
            "animate" => {
                let done = v["done"].as_u64().unwrap_or(0) as u32; let n = |k: &str| v[k].as_f64().map(|n| n as f32); let (vw, vh) = (v["viewport"]["w"].as_f64().unwrap_or(0.0) as f32, v["viewport"]["h"].as_f64().unwrap_or(0.0) as f32);
                let (Some(x), Some(y), true) = (n("x"), n("y"), w > 0.0 && h > 0.0 && vw > 0.0 && vh > 0.0) else { return hands::done(done) }; let at = |x: f32, y: f32| ((x / vw * w).clamp(0.0, w), (y / vh * h).clamp(0.0, h)); let to = if v["stay"] == true { o.pos } else { None }.unwrap_or(at(x, y));
                o.awake(now); let label = v["label"].as_str().unwrap_or("Agent").to_owned(); self.over_card(key, &label, Tone::Plain); let calm = self.calm(); let o = self.over.get_mut(key).unwrap(); let first = o.pos.is_none(); let from = o.pos.unwrap_or(((to.0 - 90.0).clamp(24.0, (w - 24.0).max(24.0)), (to.1 - 70.0).max(24.0)));
                let way: Vec<P> = v["waypoints"].as_array().into_iter().flatten().filter_map(|p| Some(at(p["x"].as_f64()? as f32, p["y"].as_f64()? as f32))).collect();
                if way.len() > 1 {
                    let long: f32 = way.windows(2).map(|p| dist(p[0], p[1])).sum(); if unseen || calm || long < 1.0 { o.stop(); o.pressed = false; o.line = way.clone(); o.pos = way.last().copied(); o.dive(now); return hands::done(done); }
                    o.stop(); o.ghosts(now); o.pressed |= v["drag"] == true; let legs = (way.len() - 1) as f32; let time = n("durationMs").filter(|n| *n > 0.0).map_or(if way.len() > 2 { (legs * 18.0).min(280.0) } else { (45.0 + long * 0.14).clamp(55.0, 145.0) }, |n| n.clamp(45.0, 5000.0));
                    let pts = smooth(&way); let mut cum = vec![0.0]; for p in pts.windows(2) { cum.push(cum.last().unwrap() + dist(p[0], p[1])); } (o.pos, o.v, o.trail) = (Some(pts[0]), (0.0, 0.0), vec![pts[0]]); let end = *pts.last().unwrap(); o.path = Path { pts, cum, long: time.max(30.0), from: Some(now) }; o.go(Way::Path, end, 22.0); o.by = Some(now + ms(time as u64 + 1200)); o.done.push(done);
                } else {
                    let far = dist(from, to); if unseen || calm || far < 2.0 { o.stop(); if far >= 1.0 { o.line = vec![from, to]; } o.pos = Some(to); o.dive(now); return hands::done(done); }
                    if first { (o.pos, o.v) = (Some(from), (0.0, 0.0)); } let time = n("durationMs").map_or((95.0 + far * 0.32).clamp(150.0, 380.0), |n| n.clamp(30.0, 400.0)); o.glide(to, (3400.0 / time).clamp(8.0, 24.0), now); o.by = Some(now + ms(time as u64 + 900)); o.done.push(done);
                }
            }
            "pulse" => { let soft = v["kind"] != "click"; if o.way != Way::Still { o.soon = Some(soft); } else { o.beat_now(soft, now); } }
            "pressed" => o.pressed = v["on"] == true,
            "busy" => { let on = v["on"] == true; o.busy = on; if on { o.work = true; o.told = None; o.hide_at = None; o.off = None; o.opening = None; } o.quiet = Some((now + ms(180_000), 180_000)); self.relock(key); return; }
            "failed" => if o.seen() && !o.takeover { let l = st(&v, "label"); let l = l.split('\n').next().unwrap_or(""); let mut c = l.chars(); let l = c.next().map_or(String::new(), |f| f.to_lowercase().collect::<String>() + c.as_str()); self.over_card(key, &format!("Couldn\u{2019}t {l}\n{}", st(&v, "reason")), Tone::Bad); },
            "opening" => { if w <= 0.0 || o.takeover { return; } let u = st(&v, "url"); let name = url::Url::parse(u).ok().and_then(|u| Some(format!("{}{}", u.host_str()?, u.port().map_or(String::new(), |p| format!(":{p}"))))).unwrap_or(u.into()); let name: String = name.chars().take(40).collect(); o.awake(now); if o.pos.is_none() { o.pos = Some((w / 2.0, h / 2.0)); } let new = !o.work; o.work = true; o.told = None; let n = if new { 20_000 } else { o.quiet.map_or(180_000, |q| q.1) }; o.quiet = Some((now + ms(n), n)); o.opening = Some(true); o.hide_at = Some(now + ms(15_000)); self.relock(key); self.over_card(key, &format!("Opening {name}"), Tone::Plain); }
            "hide" => {
                let done = &v["done"]; if v["force"] != true && done.is_object() && o.seen() && !o.takeover { let s = st(done, "summary").to_owned(); let bad = done["failed"] == true; if !bad { self.over_card(key, &if s.is_empty() { "Done".into() } else { format!("Done\n{s}") }, Tone::Good); } self.over_ends(key); let o = self.over.get_mut(key).unwrap(); o.opening = None; o.hide_at = Some(now + ms(if bad || !s.is_empty() { 2800 } else { 1200 })); }
                else { self.over_gone(key); }
            }
            "unnote" => { let l: Vec<String> = o.notes.keys().cloned().collect(); for n in l { self.unnote(key, &n); } }
            "note" => {
                let k = self.scale; let id = st(&v, "id").to_owned(); (o.off, o.hide_at) = (None, None); o.on.get_or_insert(now); let (l, lw) = lines(&mut self.fonts, st(&v, "text"), REGULAR, 12.0 * k, 224.0 * k); let h = l.len() as f32 * 17.4 + 18.0; let ends = v["ttl"].as_f64().filter(|t| *t > 0.0).map(|t| now + Duration::from_secs_f64(t));
                o.notes.insert(id, Note { shape: if v["rect"].is_object() { v["shape"].as_str().unwrap_or("box").into() } else { "none".into() }, lines: l, w: (lw / k + 24.0).ceil(), h, aim: v, born: now, ends }); self.whole_page(key);
            }
            "follow" => {
                if let Some(l) = v["notes"].as_object() { let mut new = false; for (id, a) in l { if let Some(n) = o.notes.get_mut(id) { if n.aim["rect"] != a["rect"] || n.aim["offscreen"] != a["offscreen"] || n.aim["x"] != a["x"] || n.aim["y"] != a["y"] { new = true; for k in ["rect", "viewport", "x", "y", "offscreen"] { n.aim[k] = a[k].clone(); } } } } if new { self.whole_page(key); } }
                let o = self.over.get_mut(key).unwrap(); let a = &v["cur"]; let n = |v: &Value| v.as_f64().map(|n| n as f32).filter(|n| n.is_finite()); if let (Some(x), Some(y), Some(vw), Some(vh)) = (n(&a["x"]), n(&a["y"]), n(&a["viewport"]["w"]).filter(|n| *n > 0.0), n(&a["viewport"]["h"]).filter(|n| *n > 0.0)) {
                    let away = a["offscreen"] == true; if away != o.away { o.away = away; o.beat = None; } let to = ((x / vw * w).clamp(0.0, w), (y / vh * h).clamp(0.0, h)); if o.apart { match o.aim { None => { o.aim = Some(to); return; } Some(a) if dist(a, to) < 0.5 => return, _ => o.apart = false } } if o.way == Way::Path { return; } let Some(p) = o.pos else { o.pos = Some(to); return }; let near = dist(p, to) < 0.25; if near { return; } if unseen { o.pos = Some(to); return; }
                    if o.way == Way::Still { o.ghosts(now); o.restart(); o.go(Way::Glide, to, 15.0); } else { o.to = to; if o.way != Way::Live { o.omega = 15.0; } } o.finish = false;
                }
            }
            _ => {}
        }
        if let Some(o) = self.over.get_mut(key) { o.beat = None; } self.tick = true;
    }
    /// The core tells where a click, a key or a stroke is.
    pub fn pointer_event(&mut self, e: &Value) {
        let Some(key) = e["target"]["webContentsId"].as_i64().and_then(|n| hands::key_of(n as i32)) else { return }; let now = Instant::now(); let (w, h) = self.extent_of(&key); if w <= 0.0 { return; } let unseen = self.unseen(&key); let kind = st(e, "kind").to_owned(); let o = self.over.entry(key.clone()).or_default(); if o.takeover { return; }
        if kind == "release" { o.dragged = false; o.pressed = false; if o.way == Way::Live { o.finish = true; } return; }
        o.awake(now); if let Some(l) = e["label"].as_str().filter(|l| !l.is_empty()) { let l = l.to_owned(); self.over_card(&key, &l, Tone::Plain); } let o = self.over.get_mut(&key).unwrap();
        let z = e["zoom"].as_f64().filter(|z| *z > 0.0).unwrap_or(1.0) as f32; let p = match (e["x"].as_f64(), e["y"].as_f64()) { (Some(x), Some(y)) => Some(((x as f32 * z).clamp(0.0, w), (y as f32 * z).clamp(0.0, h))), _ => None };
        if let (None, Some(p)) = (o.pos, p) { if kind != "dragStart" { o.snap(((p.0 - 75.0).clamp(24.0, (w - 24.0).max(24.0)), (p.1 - 55.0).max(24.0))); } }
        let held = o.pressed; let mut to = |o: &mut Over, p: P, finish: bool| if unseen { o.snap(p); if finish { o.dive(now); } } else { o.live(p, finish, now); };
        match (&*kind, p) {
            ("dragStart", Some(p)) => { o.ghosts(now); o.pressed = true; o.dragged = true; o.snap(p); }
            ("dragMove", Some(p)) => { (o.pressed, o.dragged) = (true, true); to(o, p, false); } ("dragEnd", Some(p)) => { if e["instant"] == true { o.ghosts(now); } (o.pressed, o.dragged) = (false, false); to(o, p, true); }
            ("moveStart", Some(p)) => { if !held || !o.dragged { o.ghosts(now); } o.dragged = true; to(o, p, false); } ("moveStep", Some(p)) => { o.dragged = true; to(o, p, false); }
            ("moveEnd", Some(p)) | ("move", Some(p)) => if held { o.dragged = true; to(o, p, false); o.fade_soon(now); } else { o.dragged = false; to(o, p, true); },
            ("click", Some(p)) => { (o.pressed, o.dragged) = (false, false); to(o, p, true); o.beat_now(e["clickCount"].as_i64().unwrap_or(1) >= 2, now); }
            ("mouseDown", Some(p)) => { (o.pressed, o.dragged) = (true, true); to(o, p, false); o.beat_now(false, now); } ("mouseUp", Some(p)) => { (o.pressed, o.dragged) = (false, false); to(o, p, true); }
            ("wheel" | "key" | "type" | "wait", p) => { if kind == "wheel" { o.dragged = false; } match p { Some(p) => to(o, p, true), None => if o.pos.is_none() { o.snap((w / 2.0, h / 2.0)); } } o.beat_now(true, now); }
            _ => {}
        }
        if kind == "dragEnd" { (o.apart, o.aim) = (true, None); } else if !matches!(&*kind, "wait" | "key") { o.apart = false; }
        o.beat = None; self.tick = true;
    }
    pub fn over_loaded(&mut self, key: &str) { let Some(o) = self.over.get_mut(key).filter(|o| o.opening.is_some()) else { return }; (o.opening, o.hide_at, o.beat) = (None, None, None); if o.work { (o.card.rest, o.card.wait) = (true, false); self.tick = true; } else { self.over_gone(key); } }

    // ── Time ──
    /// Moves what moves over the pages; when to look again.
    pub fn over_tick(&mut self, now: Instant) -> Option<Instant> {
        let (mut next, open) = self.lay.due(now); if open { self.place_pages(); } if self.over.is_empty() { return next; } let calm = self.calm(); for key in self.over.keys().cloned().collect::<Vec<_>>() {
            let (w, h) = self.extent_of(&key); let unseen = self.unseen(&key); let r = self.page_rect(&key); let k = self.scale; if self.tab(&key).is_none() { if let Some(mut o) = self.over.remove(&key) { o.free(); } continue; }
            let laid = self.laid(&key); let o = self.over.get_mut(&key).unwrap(); let mut by = |t: Instant| next = Some(next.map_or(t, |n: Instant| n.min(t))); let past = |t: &mut Option<Instant>| t.take_if(|t| *t <= now).is_some();
            // What is seen around the cursor and at the edges has to be the page as it is now.
            if !unseen && !laid && (o.on.is_some() || o.locked()) && self.web.page(&key).is_some_and(|p| p.direct && p.taken != 0 && p.failed.is_none()) {
                let gap = if o.way != Way::Still || o.beat_at.is_some_and(|t| now < t + ms(1500)) { 90 } else { 400 }; let due = match (o.looking, o.looked) { (Some(t), _) => t + ms(2000), (_, Some(t)) => t + ms(gap), _ => now };
                if due <= now { o.looking = Some(now); by(now + ms(2000)); self.web.say(&key, "cdp", json!({ "send": { "id": crate::app::LOOK, "method": "Page.captureScreenshot", "params": { "format": "jpeg", "quality": 90, "optimizeForSpeed": true } } })); } else { by(due); }
            } let o = self.over.get_mut(&key).unwrap();
            // An agent that says nothing more must not keep a page for good.
            if let Some((t, n)) = o.quiet { if t <= now { let ws = o.ws.clone(); if o.busy || self.ws_works(&ws, "") { self.over.get_mut(&key).unwrap().quiet = Some((now + ms(n), n)); } else { self.over_gone(&key); } } } let o = self.over.get_mut(&key).unwrap(); if let Some(q) = o.quiet { by(q.0); }
            if past(&mut o.hide_at) { if o.opening.is_some() { self.over_loaded(&key); } else { self.over_gone(&key); } } let o = self.over.get_mut(&key).unwrap(); if past(&mut o.rest_at) { o.card.rest = true; o.beat = None; } if past(&mut o.off_at) { o.faded = Some(now); o.beat = None; }
            if o.off.is_some_and(|t| now >= t + ms(120)) { (o.on, o.off, o.pos, o.idle, o.pulse, o.ghost) = (None, None, None, None, None, None); o.line.clear(); o.card = Card::default(); o.beat = None; if let Some(p) = self.web.pages.get_mut(&key) { p.news.append(&mut o.drawn); } }
            let ended: Vec<String> = o.notes.iter().filter(|n| n.1.ends.is_some_and(|t| t <= now)).map(|n| n.0.clone()).collect(); for n in ended { self.unnote(&key, &n); }
            let o = self.over.get_mut(&key).unwrap(); if unseen { if o.way != Way::Still { let to = if o.way == Way::Path { *o.path.pts.last().unwrap() } else { o.to }; o.finish = true; o.arrive(to, now); } }
            else {
                if o.way != Way::Still && w > 0.0 { o.step(now); o.beat = None; } if o.pulse.is_some_and(|p| now >= p.0 + ms(if p.1 { 105 } else { 125 })) { o.pulse = None; o.beat = None; } if o.ghost.as_ref().is_some_and(|g| now >= g.1 + ms(260)) { o.ghost = None; o.beat = None; }
                let fading = o.faded.is_some_and(|t| now < t + ms(220)) || o.on.is_some_and(|t| now < t + ms(110)) || o.off.is_some() || o.notes.values().any(|n| now < n.born + ms(110)); let quick = o.way != Way::Still || o.pulse.is_some() || o.ghost.is_some() || fading; let slow = o.on.is_some() && (o.card.wait && !o.card.rest || o.idle.is_some() && !calm);
                if o.notes.values().any(|n| now < n.born + ms(110)) || o.since.is_some_and(|t| now < t + ms(160)) || o.hover.is_some_and(|t| now < t + ms(180)) || o.unhover.is_some_and(|t| now < t + ms(180)) { by(now + ms(FRAME)); let r = r.unwrap(); if let Some(p) = self.web.pages.get_mut(&key) { p.news = vec![Rect::new(0, 0, r.w, r.h)]; } }
                if o.beat.is_none_or(|t| t <= now) { if o.on.is_some() || !o.drawn.is_empty() { let new = o.reach(w, h, k); if let Some(p) = self.web.pages.get_mut(&key) { if p.news.len() < 40 { p.news.append(&mut o.drawn); p.news.extend(new.iter().copied()); } } o.drawn = new; } o.beat = Some(now + if quick { ms(FRAME) } else if slow { ms(60) } else { ms(3_600_000) }); }
                if let Some(t) = o.beat { by(t); }
                // The bar in the corner makes way for the cursor and its card, but never from under the mouse.
                if o.locked() { if let Some(p) = o.pos { let (cw, ch) = (o.card.w, o.card.h); let near = p.1 > h - 60.0 - ch && p.0 > w - 200.0 - cw; let spot = if !near { 0 } else if w - 200.0 - 2.0 * cw > 160.0 { 1 } else { 2 }; if spot != o.spot && !matches!(&self.hover, Hit::Over(..)) { o.spot = spot; if o.hover.is_some() { self.all = true; } } } }
            }
            let o = self.over.get_mut(&key).unwrap(); for t in [o.hide_at, o.rest_at, o.off_at, o.off.map(|t| t + ms(121))].into_iter().chain(o.notes.values().map(|n| n.ends)).flatten() { by(t); }
            // Nothing is left of it.
            if o.on.is_none() && !o.works() && !o.takeover && o.notes.is_empty() && o.drawn.is_empty() && o.way == Way::Still { self.over.remove(&key); self.all = true; }
        } next
    }
    /// The mouse is over a page, or not any more: its bar shows only then.
    pub fn over_hover(&mut self) {
        if self.over.is_empty() { return; } let (x, y) = self.pointer(); let now = Instant::now(); for key in self.over.keys().cloned().collect::<Vec<_>>() { let on = self.page_rect(&key).is_some_and(|r| r.has(x, y)) || matches!(&self.hover, Hit::Tab(t) if *t == key); let o = self.over.get_mut(&key).unwrap(); if on != o.hover.is_some() { if on { (o.hover, o.unhover) = (Some(now), None); } else { (o.hover, o.unhover) = (None, Some(now)); } if o.works() || o.takeover { self.all = true; } } }
    }
    /// A button of that bar: 0 unlocks and locks, 1 takes control, 2 gives it back.
    pub fn over_click(&mut self, key: &str, n: u8) {
        let Some(o) = self.over.get_mut(key) else { return }; match n {
            0 => { o.open = !o.open; if o.open { self.focus(key); } }
            1 => { o.takeover = true; o.stop(); o.pressed = false; hands::event(key, "takeover", json!({ "on": true })); self.focus(key); }
            2 => return self.hand_back(key), _ => return,
        } self.relock(key);
    }
    pub fn hand_back(&mut self, key: &str) { if let Some(o) = self.over.get_mut(key).filter(|o| o.takeover) { o.takeover = false; o.beat = None; hands::event(key, "takeover", json!({ "on": false })); self.relock(key); } }
    pub fn page_blocked(&self, key: &str) -> bool { self.over.get(key).is_some_and(Over::blocked) }
    pub fn over_tip(&self, key: &str, n: u8) -> Option<String> { (n == 0).then(|| if self.over.get(key).is_some_and(|o| o.open) { "Lock page" } else { "Unlock to interact" }.into()) }
    fn bar_rect(&self, key: &str, r: Rect, fonts: &mut Fonts) -> Option<(Rect, Vec<(Rect, u8)>)> {
        let o = self.over.get(key)?; let k = self.scale; let z = |v: f32| (v * k).round() as i32; if !o.locked() && !o.takeover { return None; } let mut wide = |t: &str, w: usize| fonts.line(t, w, 12.5 * k).1.ceil() as i32;
        let l: Vec<(i32, u8)> = if o.takeover { vec![(wide("You have control", REGULAR) + z(16.0), 9), (wide("Hand back", MEDIUM) + z(22.0), 2)] } else { vec![(z(28.0), 0), (wide("Take control", MEDIUM) + z(22.0), 1)] }; let w = l.iter().map(|x| x.0).sum::<i32>() + z(2.0) + z(10.0); let h = z(38.0);
        let spot = if self.asks_open(key) { 2 } else { o.spot }; let b = Rect::new(if spot == 1 { r.x + z(12.0) } else { r.x + r.w - z(12.0) - w }, if spot == 2 { r.y + z(12.0) } else { r.y + r.h - z(12.0) - h }, w, h); let mut x = b.x + z(5.0); Some((b, l.into_iter().map(|(w, n)| { let q = Rect::new(x, b.y + z(5.0), w, z(28.0)); x += w + z(2.0); (q, n) }).collect()))
    }
    pub fn over_hits(&self, key: &str, r: Rect, fonts: &mut Fonts) -> Vec<(Rect, Hit)> { let mut l = vec![]; if self.over.get(key).is_some_and(|o| o.hover.is_some()) { if let Some((b, p)) = self.bar_rect(key, r, fonts) { l.push((b, Hit::Over(key.into(), 9))); l.extend(p.into_iter().filter(|p| p.1 != 9).map(|(r, n)| (r, Hit::Over(key.into(), n)))); } } l }

    /// The bar once it is all there: solid, and to be clicked.
    pub fn over_solid(&self, key: &str, r: Rect, fonts: &mut Fonts) -> Vec<Rect> { let now = Instant::now(); if self.over.get(key).is_none_or(|o| o.hover.is_none_or(|s| along(s, now, 160.0) < 1.0)) { return vec![]; } self.bar_rect(key, r, fonts).map_or(vec![], |b| crate::lay::solid(b.0, 16.0 * self.scale)) }
    /// Where the light along the page's edges is.
    pub fn over_rim(&self, key: &str, r: Rect) -> Vec<Rect> { if self.over.get(key).is_none_or(|o| !o.locked()) { return vec![]; } let n = (30.0 * self.scale) as i32 + 1; if r.w <= 2 * n || r.h <= 2 * n { return vec![r]; } vec![Rect { h: n, ..r }, Rect { y: r.y + r.h - n, h: n, ..r }, Rect { y: r.y + n, w: n, h: r.h - 2 * n, ..r }, Rect { x: r.x + r.w - n, y: r.y + n, w: n, h: r.h - 2 * n }] }

    // ── Painting ──
    /// All of it that lies in `part` of the page at `r`.
    pub fn over_paint(&mut self, cv: &mut Canvas, key: &str, r: Rect, part: Rect) {
        let Some(n) = self.over.get(key).map(|o| o.icon.clone()) else { return }; let side = (18.0 * self.scale).round() as i32; let mut logos = std::mem::take(&mut self.logos); let logo = logos.get(&n, side); let o = &self.over[key]; let was = cv.clip; cv.clip = part.cut(&was); cv.reach = Some(r); let (t, k, now) = (&self.theme, self.scale, Instant::now());
        if o.locked() { ring(cv, r, t.accent, k, o.since.map_or(1.0, |s| along(s, now, 140.0))); }
        if !o.takeover { if o.on.is_some() { let shown = o.on.map_or(1.0, |s| along(s, now, 110.0)) * (1.0 - o.off.map_or(0.0, |s| along(s, now, 110.0))); let (w, h) = (r.w as f32 / k, r.h as f32 / k); for n in o.notes.values() { note(cv, n, r, w, h, t, k, now); } draw(cv, o, r, w, h, t, k, now, shown, self.calm(), logo); } }
        let show = match (o.hover, o.unhover) { (Some(s), _) => along(s, now, 160.0), (_, Some(s)) => 1.0 - along(s, now, 160.0), _ => 0.0 };
        if show > 0.0 { let mut f = std::mem::replace(cv.fonts, Fonts::none()); let b = self.bar_rect(key, r, &mut f); *cv.fonts = f; if let Some((b, l)) = b { bar(cv, b, &l, o, t, k, show, &self.hover, key); } }
        (cv.clip, cv.reach) = (was, None); self.logos = logos;
    }
}
/// A still ring of light along the page's edges.
fn ring(cv: &mut Canvas, r: Rect, c: Rgb, k: f32, a: f32) {
    // (Farther in, one doesn't see any of it: a page in a window of its own has that for itself.)
    let n = (14.0 * k) as i32; for s in [Rect { h: n, ..r }, Rect { y: r.y + r.h - n, h: n, ..r }, Rect { w: n, ..r }, Rect { x: r.x + r.w - n, w: n, ..r }] { cv.mark(s); }
    let far = (30.0 * k) as i32; let fall = |d: f32, s: f32| { let x = d / (s * k); 0.5 * (-0.717 * x - 0.416 * x * x).exp() }; let q = cv.clip.cut(&r); if q.x > r.x + far && q.y > r.y + far && q.x + q.w < r.x + r.w - far && q.y + q.h < r.y + r.h - far { return; }
    let l: Vec<f32> = (0..=far).map(|d| { let d = d as f32 + 0.5; let line = if d < k.max(1.0) { 0.7 } else { 0.0 }; let mut keep = 1.0 - line; for (s, m) in [(5.0, 0.45), (14.0, 0.25)] { keep *= 1.0 - m * fall(d, s); } (1.0 - keep) * a }).collect();
    if cv.deck().is_some() {
        // Only the edges have any of it.
        let n = (far + 1).min(r.h / 2).max(1); let side = (far + 1).min(r.w / 2).max(1); let one = |d: i32| if d > far { 0.0 } else { l[d.max(0) as usize] };
        for s in [Rect { h: n, ..r }, Rect { y: r.y + r.h - n, h: n, ..r }, Rect { y: r.y + n, w: side, h: r.h - 2 * n, ..r }, Rect { x: r.x + r.w - side, y: r.y + n, w: side, h: r.h - 2 * n }] {
            if s.w <= 0 || s.h <= 0 { continue; } let m: Vec<u8> = (s.y..s.y + s.h).flat_map(|y| (s.x..s.x + s.w).map(move |x| (x, y))).map(|(x, y)| { let (dx, dy) = ((x - r.x).min(r.x + r.w - 1 - x), (y - r.y).min(r.y + r.h - 1 - y)); ((if dx.min(dy) == 0 { one(0) } else { 1.0 - (1.0 - one(dx)) * (1.0 - one(dy)) }) * 255.0) as u8 }).collect(); cv.mask(s, &m, c, 1.0);
        } return;
    }
    for y in q.y..q.y + q.h { let dy = (y - r.y).min(r.y + r.h - 1 - y); let mid = if dy > far { (r.x + far + 1).clamp(q.x, q.x + q.w)..(r.x + r.w - 1 - far).clamp(q.x, q.x + q.w) } else { q.x..q.x }; for x in (q.x..mid.start).chain(mid.end.max(mid.start)..q.x + q.w) { let dx = (x - r.x).min(r.x + r.w - 1 - x); if dx.min(dy) > far { if dy > far { continue; } } let one = |d: i32| if d > far { 0.0 } else { l[d.max(0) as usize] }; let v = if dx.min(dy) == 0 { one(0) } else { 1.0 - (1.0 - one(dx)) * (1.0 - one(dy)) }; if v > 0.002 { let i = (y * cv.w + x) as usize; cv.px[i] = mix(cv.px[i], c, v); } } }
}
/// Where the pixel is, how far from a line of points, and how far along it.
fn trail(cv: &mut Canvas, p: &[P], r: Rect, k: f32, c: Rgb, wide: f32, alpha: f32, grow: bool) {
    if p.len() < 2 || alpha <= 0.0 { return; } let p: Vec<P> = p.iter().map(|q| (r.x as f32 + q.0 * k, r.y as f32 + q.1 * k)).collect(); let half = wide * k / 2.0; let (a, b) = (p[0], *p.last().unwrap());
    // In parts, so that a long one doesn't take all that lies beside it.
    for l in p.chunks(6.max(p.len() / 24)).scan(None, |was: &mut Option<P>, l| { let from = was.unwrap_or(l[0]); *was = l.last().copied(); Some((from, l)) }) { let (mut x0, mut y0, mut x1, mut y1) = (l.0 .0, l.0 .1, l.0 .0, l.0 .1); for q in l.1 { (x0, y0, x1, y1) = (x0.min(q.0), y0.min(q.1), x1.max(q.0), y1.max(q.1)); } let m = half + 1.5; cv.mark(Rect::new((x0 - m) as i32, (y0 - m) as i32, (x1 - x0 + 2.0 * m) as i32 + 1, (y1 - y0 + 2.0 * m) as i32 + 1)); } let (gx, gy) = (b.0 - a.0, b.1 - a.1); let g = (gx * gx + gy * gy).max(0.01);
    let e = |f: fn(f32, f32) -> f32, k: fn(&P) -> f32| p.iter().map(k).reduce(f).unwrap(); let all = Rect::new((e(f32::min, |p| p.0) - half) as i32 - 1, (e(f32::min, |p| p.1) - half) as i32 - 1, 0, 0); let q = Rect { w: (e(f32::max, |p| p.0) + half) as i32 + 3 - all.x, h: (e(f32::max, |p| p.1) + half) as i32 + 3 - all.y, ..all }.cut(&cv.clip).cut(&r); if q.w <= 0 || q.h <= 0 { return; }
    // Each pixel takes the nearest part of the line once, so that the light doesn't add up where parts meet.
    let mut near = vec![f32::MAX; (q.w * q.h) as usize]; for s in p.windows(2) { let (a, b) = (s[0], s[1]); let (dx, dy) = (b.0 - a.0, b.1 - a.1); let l = (dx * dx + dy * dy).max(1e-6); let m = half + 1.0; let (x0, x1, y0, y1) = ((a.0.min(b.0) - m) as i32, (a.0.max(b.0) + m) as i32 + 1, (a.1.min(b.1) - m) as i32, (a.1.max(b.1) + m) as i32 + 1);
        for y in y0.max(q.y)..y1.min(q.y + q.h) { for x in x0.max(q.x)..x1.min(q.x + q.w) { let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5); let t = (((fx - a.0) * dx + (fy - a.1) * dy) / l).clamp(0.0, 1.0); let d = (fx - a.0 - t * dx).hypot(fy - a.1 - t * dy); let i = ((y - q.y) * q.w + x - q.x) as usize; if d < near[i] { near[i] = d; } } } }
    let card = cv.deck().is_some(); let mut m = if card { vec![0u8; near.len()] } else { vec![] };
    for y in 0..q.h { for x in 0..q.w { let d = near[(y * q.w + x) as usize]; let on = (half + 0.5 - d).clamp(0.0, 1.0); if on <= 0.0 { continue; } let (fx, fy) = ((q.x + x) as f32 + 0.5, (q.y + y) as f32 + 0.5); let at = if grow { let t = (((fx - a.0) * gx + (fy - a.1) * gy) / g).clamp(0.0, 1.0); if t < 0.62 { 0.32 * t / 0.62 } else { 0.32 + 0.6 * (t - 0.62) / 0.38 } } else { 1.0 }; if card { m[(y * q.w + x) as usize] = (on * at * alpha * 255.0) as u8; continue; } let i = ((q.y + y) * cv.w + q.x + x) as usize; cv.px[i] = mix(cv.px[i], c, on * at * alpha); } }
    if card { cv.mask(q, &m, c, 1.0); }
}
#[allow(clippy::too_many_arguments)]
fn draw(cv: &mut Canvas, o: &Over, r: Rect, w: f32, h: f32, t: &Theme, k: f32, now: Instant, show: f32, calm: bool, logo: Option<&crate::logos::Logo>) {
    if let Some((g, s)) = &o.ghost { trail(cv, g, r, k, t.accent, 1.6, 0.42 * 0.45 * (1.0 - along(*s, now, 260.0)) * show, false); }
    let on = o.faded.map_or(1.0, |s| 1.0 - along(s, now, 220.0)) * show; trail(cv, &o.line, r, k, t.accent, 6.5, 0.24 * on, true); trail(cv, &o.line, r, k, t.accent, 2.2, on, true);
    let Some(p) = o.pos else { return }; let show = show * if o.away { 0.42 } else { 1.0 }; let z = |v: f32| (v * k).round() as i32;
    // The arrow, turned a little to the left about a point near its tip.
    let lift = if o.way != Way::Still { 1.0 + (o.v.0.hypot(o.v.1) / 4500.0).min(0.11) } else if let (Some(s), false) = (o.idle, calm) { 1.0 + 0.045 * (0.5 - 0.5 * ((now - s).as_secs_f32() / 2.6 * std::f32::consts::TAU).cos()) } else { 1.0 };
    let dip = match o.pulse { Some((s, soft)) => { let (n, low, at) = if soft { (105.0, 0.9, 0.45) } else { (125.0, 0.79, 0.38) }; let x = along(s, now, n); if x < at { 1.0 + (low - 1.0) * x / at } else { low + (1.0 - low) * (x - at) / (1.0 - at) } } _ if o.pressed => 0.84, _ => 1.0 }; let s = lift * dip; let down = if o.pressed && o.pulse.is_none() { 1.5 } else { 0.0 };
    let (sin, cos) = (-25f32).to_radians().sin_cos(); let tip = |x: f32, y: f32| { let (ux, uy) = ((x - 12.0) * 1.25, y * 1.25 - 3.6); let (x, y) = (ux * cos - uy * sin, ux * sin + uy * cos + 3.6 - 4.0 + down); (r.x as f32 + (p.0 + x * s) * k, r.y as f32 + (p.1 + y * s) * k) }; let shape = [tip(12.0, 3.0), tip(4.0, 20.0), tip(12.0, 15.0), tip(20.0, 20.0)];
    arrow(cv, &shape, 2.6 * 1.25 * s * k / 2.0, t.accent, k, show);
    let Some((x, y, cw, ch)) = o.card_at(w, h) else { return }; if o.card.key.is_empty() { return; } let b = Rect::new(r.x + z(x), r.y + z(y), z(cw), z(ch)); cv.shadow(b, 16.0 * k, 18.0 * k, z(6.0), 0.2 * show); cv.shadow(b, 16.0 * k, 2.0 * k, z(1.0), 0.2 * show); cv.round(b, 16.0 * k, t.accent, show, 4.0); if show < 0.6 { return; }
    let (px, py) = if o.card.rest { (7.0, 7.0) } else if o.card.why.is_empty() { (10.0, 7.0) } else { (12.0, 10.0) }; let i = Rect::new(b.x + z(px), b.y + z(py) + z(18.0 * (o.card.step.len().max(1) as f32 - 1.0) / 2.0) * !o.card.rest as i32, z(18.0), z(18.0)); let mid = (i.x as f32 + i.w as f32 / 2.0, i.y as f32 + i.h as f32 / 2.0);
    if o.card.wait { let turn = if calm { 0.0 } else { (tv_core::util::now_ms() % 900) as f32 / 900.0 * std::f32::consts::TAU }; cv.ring(i.inset(z(2.0)), 1.5 * k, mix(t.accent, INK, 0.28)); cv.arc(mid.0, mid.1, 6.25 * k, 0.75 * k, turn - std::f32::consts::FRAC_PI_2 - 0.785, std::f32::consts::FRAC_PI_2, INK); }
    else if o.card.tone != Tone::Plain { cv.icon(mid.0, mid.1, icon(if o.card.tone == Tone::Good { "check-circle" } else { "warning-circle" }), 16.0 * k, INK, false); }
    else if let Some(l) = logo { let c = match l { crate::logos::Logo::Shape(_) => crate::logos::brand(&o.icon).and_then(|c| u32::from_str_radix(c.trim_start_matches('#'), 16).ok()).unwrap_or(INK), _ => INK }; cv.logo(i.x, i.y, i.w, l, if near(c, t.accent) { INK } else { c }); } else { cv.icon(mid.0, mid.1, icon("robot"), 16.0 * k, INK, false); }
    if o.card.rest { return; } let mut at = b.y + z(py); for l in &o.card.step { cv.text(b.x + z(px + 26.0), at + z(13.6), l, MEDIUM, 13.0 * k, INK); at += z(18.0); } at += z(3.0); for l in &o.card.why { cv.text(b.x + z(12.0), at + z(12.7), l, REGULAR, 12.0 * k, mix(t.accent, INK, 0.82)); at += z(17.0); }
}
/// Too alike to be told apart.
fn near(a: Rgb, b: Rgb) -> bool { let d = |s: u32| ((a >> s & 255) as i32 - (b >> s & 255) as i32).abs(); d(16) + d(8) + d(0) < 150 }
/// The arrow with its round corners and the shade under it.
fn arrow(cv: &mut Canvas, p: &[P; 4], round: f32, c: Rgb, k: f32, a: f32) {
    let far = 12.0 * k; let e = |f: fn(f32, f32) -> f32, k: fn(&P) -> f32| p.iter().map(k).reduce(f).unwrap(); let q = Rect::new((e(f32::min, |p| p.0) - far) as i32, (e(f32::min, |p| p.1) - far) as i32, 0, 0); let q = Rect { w: (e(f32::max, |p| p.0) + far) as i32 + 2 - q.x, h: (e(f32::max, |p| p.1) + far * 1.4) as i32 + 2 - q.y, ..q }; cv.mark(q); let q = q.cut(&cv.clip);
    let away = |x: f32, y: f32| { let mut d = f32::MAX; let mut odd = false; for i in 0..4 { let (a, b) = (p[i], p[(i + 1) % 4]); let (dx, dy) = (b.0 - a.0, b.1 - a.1); let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0); d = d.min((x - a.0 - t * dx).hypot(y - a.1 - t * dy)); if (a.1 > y) != (b.1 > y) && x < dx * (y - a.1) / dy + a.0 { odd = !odd; } } (if odd { -d } else { d }) - round };
    if cv.deck().is_some() {
        let mut m = [vec![], vec![], vec![]]; for y in q.y..q.y + q.h { for x in q.x..q.x + q.w { let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5); let on = (0.5 - away(fx, fy)).clamp(0.0, 1.0); let s = |dy: f32, wide: f32, much: f32| if on < 1.0 { (1.0 - (away(fx, fy - dy) / wide + 0.5)).clamp(0.0, 1.0) * much } else { 0.0 }; for (m, v) in m.iter_mut().zip([s(k, 2.0 * k, 0.4), s(3.0 * k, 10.0 * k, 0.28), on]) { m.push((v * a * 255.0) as u8); } } }
        if q.w > 0 && q.h > 0 { for (m, c) in m.iter().zip([0, mix(0, c, 0.26), c]) { cv.mask(q, m, c, 1.0); } } return;
    }
    for y in q.y..q.y + q.h { for x in q.x..q.x + q.w { let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5); let d = away(fx, fy); let on = (0.5 - d).clamp(0.0, 1.0); let i = (y * cv.w + x) as usize;
        if on < 1.0 { let s1 = (1.0 - (away(fx, fy - k) / (2.0 * k) + 0.5)).clamp(0.0, 1.0) * 0.4; let s2 = (1.0 - (away(fx, fy - 3.0 * k) / (10.0 * k) + 0.5)).clamp(0.0, 1.0) * 0.28; if s1 + s2 > 0.0 { cv.px[i] = mix(mix(cv.px[i], 0, s1 * a), mix(0, c, 0.26), s2 * a); } } if on > 0.0 { cv.px[i] = mix(cv.px[i], c, on * a); } } }
}
#[allow(clippy::too_many_arguments)]
fn note(cv: &mut Canvas, n: &Note, r: Rect, w: f32, h: f32, t: &Theme, k: f32, now: Instant) {
    let f = |v: &Value| v.as_f64().map(|n| n as f32); let a = &n.aim; let (Some(vw), Some(vh)) = (f(&a["viewport"]["w"]).filter(|v| *v > 0.0), f(&a["viewport"]["h"]).filter(|v| *v > 0.0)) else { return }; let show = along(n.born, now, 100.0); let z = |v: f32| (v * k).round() as i32; let (mut mid, mut span) = (w / 2.0, None);
    let q = &a["rect"]; let shape = if q.is_object() { let g = |k: &str| f(&q[k]).unwrap_or(0.0); let (x, y, qw, qh) = (g("x") / vw * w, g("y") / vh * h, (g("width") / vw * w).max(12.0), (g("height") / vh * h).max(12.0)); mid = x + qw / 2.0; match &*n.shape { "circle" => { let d = qw.max(qh) * 1.28; span = Some((y + qh / 2.0 - d / 2.0, y + qh / 2.0 + d / 2.0)); Some((mid - d / 2.0, y + qh / 2.0 - d / 2.0, d, d, d / 2.0)) } "box" => { span = Some((y - 6.0, y + qh + 6.0)); Some((x - 6.0, y - 6.0, qw + 12.0, qh + 12.0, 10.0)) } _ => { span = Some((y, y + qh)); None } } }
        else { if let (Some(x), Some(y)) = (f(&a["x"]), f(&a["y"])) { mid = x / vw * w; span = Some((y / vh * h, y / vh * h)); } None };
    if a["offscreen"] == true || q.is_object() && span.is_some_and(|s| s.1 < -40.0 || s.0 > h + 40.0) || show < 0.05 { return; }
    if let Some((x, y, qw, qh, rad)) = shape { let b = Rect::new(r.x + z(x), r.y + z(y), z(qw), z(qh)); let p = if rad > 10.0 { 2.0 } else { 4.0 }; cv.round(b, rad * k, t.accent, 0.1 * show, p); let g = b.inset(-z(3.0)); cv.edge(g, (rad + 3.0) * k, 3.0 * k, t.accent, 0.14 * show); cv.edge(b, rad * k, 1.5 * k, t.accent, show); }
    let x = (mid - n.w / 2.0).min(w - n.w - 8.0).max(8.0); let mut y = span.map_or(8.0, |s| s.0 - n.h - 12.0); let below = y < 8.0; if below { y = span.map_or(8.0, |s| s.1 + 12.0); } let caret = (mid - x).min(n.w - 12.0).max(12.0); let b = Rect::new(r.x + z(x), r.y + z(y), z(n.w), z(n.h)); let edge = mix(t.border, t.accent, 0.34); let back = t.surface;
    cv.shadow(b, 10.0 * k, 28.0 * k, z(12.0), 0.45 * show); cv.round(b, 10.0 * k, back, show, 4.0); cv.edge(b, 10.0 * k, k.max(1.0), edge, show); if show < 0.6 { return; }
    let (cx, cy, d) = ((b.x + z(caret)) as f32, if below { b.y as f32 } else { (b.y + b.h) as f32 }, if below { -1.0 } else { 1.0 }); let s = 5.6 * k; cv.poly(&[(cx - s - k, cy - d * k), (cx + s + k, cy - d * k), (cx, cy + d * (s + 0.3 * k))], edge); cv.poly(&[(cx - s, cy - d * 1.6 * k), (cx + s, cy - d * 1.6 * k), (cx, cy + d * (s - 1.2 * k))], back);
    let mut at = b.y as f32 + 9.0 * k; for l in &n.lines { cv.text(b.x + z(12.0), (at + 12.6 * k).round() as i32, l, REGULAR, 12.0 * k, t.fg); at += 17.4 * k; }
}
#[allow(clippy::too_many_arguments)]
fn bar(cv: &mut Canvas, b: Rect, l: &[(Rect, u8)], o: &Over, t: &Theme, k: f32, show: f32, hover: &Hit, key: &str) {
    cv.shadow(b, 16.0 * k, 24.0 * k, (8.0 * k) as i32, 0.33 * show); cv.round(b, 16.0 * k, t.bg, show, 4.0); cv.edge(b, 16.0 * k, k.max(1.0), mix(t.bg, t.fg, 0.18), show); let on = |c: Rgb| mix(t.bg, c, show);
    for (r, n) in l { let hot = matches!(hover, Hit::Over(x, i) if x == key && i == n && *n != 9); if hot { cv.round(*r, 10.0 * k, t.hover, show, 4.0); } let base = r.y + (r.h as f32 / 2.0 + 12.5 * 0.35 * k).round() as i32; match n { 0 => cv.icon(r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0, icon(if o.open { "lock-simple-open" } else { "lock-simple" }), 14.0 * k, on(if hot { t.fg } else { t.muted }), false),
        9 => { cv.text(r.x + (8.0 * k) as i32, base, "You have control", REGULAR, 12.5 * k, on(t.muted)); } n => { cv.text(r.x + (11.0 * k).round() as i32, base, if *n == 1 { "Take control" } else { "Hand back" }, MEDIUM, 12.5 * k, on(t.fg)); } } }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn glides_and_stops() {
        let mut o = Over { pos: Some((0.0, 0.0)), ..Default::default() }; let t = Instant::now(); o.awake(t); o.glide((300.0, 100.0), 12.0, t); let mut n = 0; while o.way != Way::Still && n < 400 { n += 1; o.step(t + ms(16 * n)); } assert!(n > 10 && n < 120, "{n}"); assert_eq!(o.pos, Some((300.0, 100.0))); assert!(o.line.len() > 5 && o.idle.is_some() && o.rest_at.is_some());
        o.go(Way::Path, (0.0, 0.0), 22.0); let pts = smooth(&[(0.0, 0.0), (50.0, 0.0), (50.0, 50.0)]); assert_eq!((pts.len(), pts[8], pts[16]), (17, (50.0, 0.0), (50.0, 50.0)));
        // The card stays on the page.
        o.card.w = 200.0; o.card.h = 50.0; for p in [(0.0, 0.0), (590.0, 390.0), (300.0, 395.0)] { o.pos = Some(p); let (x, y, w, h) = o.card_at(600.0, 400.0).unwrap(); assert!(x >= 8.0 && x + w <= 592.0 && y >= 0.0 && y + h <= 392.0, "{p:?} {x} {y}"); }
    }
}
