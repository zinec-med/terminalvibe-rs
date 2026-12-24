//! The open pull requests and issues of every GitHub project the chats work in, and signing in to GitHub.
use crate::app::{Act, App, Field, Hit, SEARCH};
use crate::chat::api;
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::menu::{Item, Menu};
use crate::paint::{Canvas, Rect};
use crate::sheet::{ask, Pen, Sheet};
use crate::theme::{mix, Rgb};
use crate::view::{cut_to, field, mono};
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

const SORTS: [(&str, &str, &str); 3] = [("updated", "clock-counter-clockwise", "Recently updated"), ("newest", "sort-descending", "Newest"), ("oldest", "sort-ascending", "Oldest")];
const PULLS: [(&str, &str, &str); 5] = [("all", "git-pull-request", "All open"), ("mine", "user", "Created by me"), ("review", "eye", "Review requested"), ("ready", "check-circle", "Ready for review"), ("drafts", "note-pencil", "Drafts")];
const ISSUES: [(&str, &str, &str); 3] = [("all", "circle-dot", "All open"), ("mine", "user", "Created by me"), ("assigned", "user-circle", "Assigned to me")];
const SORT: u32 = 2; const FILTER: u32 = 3; const REPO: u32 = 4; const AGAIN: u32 = 5; const CLOSE: u32 = 6; const FIND: u32 = 7; const ROW: u32 = 100;

fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
fn has(v: &Value, me: &str) -> bool { v.as_array().is_some_and(|l| l.iter().any(|x| x["login"] == me)) }
/// "2026-12-23T12:00:00Z" as milliseconds.
pub fn when(s: &str) -> i64 {
    let n: Vec<i64> = s.split(|c: char| !c.is_ascii_digit()).filter_map(|p| p.parse().ok()).collect(); let [y, m, d, h, mi, s, ..] = n[..] else { return 0 };
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) }; let era = y.div_euclid(400); let yoe = y.rem_euclid(400); let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * m + 2) / 5 + d - 1 - 719_468; ((days * 24 + h) * 60 + mi) * 60_000 + s * 1000
}
/// Words over the title, project, number, author and branch, and `label:`, `author:`, `repo:`, `is:draft`.
fn fits(p: &Value, q: &str) -> bool {
    let login = st(&p["author"], "login").to_lowercase(); q.to_lowercase().split_whitespace().all(|w| match w.split_once(':').filter(|x| !x.1.is_empty()) {
        Some(("label", v)) => p["labels"].as_array().is_some_and(|l| l.iter().any(|l| st(l, "name").to_lowercase().contains(v))), Some(("author", v)) => login.contains(v), Some(("repo", v)) => st(p, "repo").to_lowercase().contains(v), Some(("is", v)) => match v { "draft" => p["isDraft"] == true, "ready" => p["isDraft"] != true, _ => true },
        _ => format!("{} {} #{} {login} {}", st(p, "title"), st(p, "repo"), p["number"], st(p, "headRefName")).to_lowercase().contains(w) })
}
/// What stays chosen when the page is opened again.
#[derive(Clone, Default)] struct Kept { issues: bool, data: Value, q: String, sort: String, filter: String, repo: String }
static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
pub struct Pulls { v: Kept, find: Field, busy: bool, list: Vec<usize>, top: i32, tall: i32, room: i32, sel: Option<usize> }
impl Pulls {
    pub fn new(a: &App, issues: bool) -> Pulls {
        let mut v = KEPT.lock().unwrap().clone().filter(|k| k.issues == issues).unwrap_or_default(); v.issues = issues; if v.sort.is_empty() { (v.sort, v.filter) = ("updated".into(), "all".into()); }
        let mut p = Pulls { find: Field { text: v.q.clone(), cur: v.q.len(), all: false, ..Default::default() }, v, busy: false, list: vec![], top: 0, tall: 0, room: 0, sel: None }; p.look(); p.load(a); p
    }
    fn noun(&self) -> &'static str { if self.v.issues { "issues" } else { "pull requests" } }
    fn filters(&self) -> &'static [(&'static str, &'static str, &'static str)] { if self.v.issues { &ISSUES } else { &PULLS } }
    fn load(&mut self, a: &App) {
        if self.busy { return; } self.busy = true; let (dirs, issues, noun) = (json!(crate::shelf::folders(a)), self.v.issues, self.noun());
        ask("pulls", move || { let v = api("github:all-pull-requests", &[dirs, json!(if issues { "issues" } else { "pulls" })]).unwrap_or_else(|_| json!({ "error": format!("Could not load {noun}.") })); json!({ "issues": issues, "v": v }) });
    }
    fn look(&mut self) {
        self.v.q = self.find.text.clone(); let (v, me) = (&self.v, st(&self.v.data, "me").to_owned()); let old = v.sort == "oldest"; let at = |p: &Value| when(st(p, if v.sort == "updated" { "updatedAt" } else { "createdAt" })); let l = v.data["pulls"].as_array().map(Vec::as_slice).unwrap_or_default();
        self.list = (0..l.len()).filter(|i| { let p = &l[*i]; (v.repo.is_empty() || p["repo"] == v.repo.as_str()) && fits(p, &v.q) && match &*v.filter { "mine" => p["author"]["login"] == me.as_str(), "review" => has(&p["reviewRequests"], &me), "assigned" => has(&p["assignees"], &me), "ready" => p["isDraft"] != true, "drafts" => p["isDraft"] == true, _ => true } }).collect();
        self.list.sort_by_key(|i| if old { at(&l[*i]) } else { -at(&l[*i]) }); self.top = 0; self.sel = None; *KEPT.lock().unwrap() = Some(self.v.clone());
    }
    fn open(&self, a: &mut App, i: usize) -> bool { let Some(p) = self.list.get(i).map(|i| &self.v.data["pulls"][*i]) else { return true }; let name = format!("{} #{}", if self.v.issues { "Issue" } else { "PR" }, p["number"]); a.new_web(None, st(p, "url"), None); if let Some(id) = a.active() { a.name_tab(&id, &name); } false }
}
impl Sheet for Pulls {
    fn cursor(&self, _a: &App, p: u32) -> u8 { match p { 0 => 2, FIND => 1, _ => 0 } }
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let one = p.one(); let r = p.below(a, cv, 1440.0, 720.0, 24.0, 40.0); let clip = cv.clip; let d = self.v.data.clone(); let line = |cv: &mut Canvas, y: i32| cv.fill(Rect::new(r.x + one, y, r.w - 2 * one, one), t.line);
        let mid = r.y + z(24.5); let n = cv.text(r.x + z(21.0), mid + z(4.6), if self.v.issues { "Issues" } else { "Pull requests" }, MEDIUM, 13.0 * k, t.fg); if d["pulls"].is_array() { cv.text(r.x + z(29.0) + n, mid + z(4.4), &self.list.len().to_string(), REGULAR, 12.0 * k, t.dim); } p.button(a, cv, Rect::new(r.x + r.w - z(41.0), mid - z(15.0), z(30.0), z(30.0)), icon("x"), CLOSE, false); line(cv, r.y + z(48.0));
        // What is shown, and in which order.
        let y = r.y + z(61.0); let mut x = r.x + r.w - z(47.0); let b = Rect::new(x, y + z(1.0), z(30.0), z(30.0)); if self.busy { crate::shelf::spinner(cv, Rect::new(b.x + z(7.0), b.y + z(7.0), z(16.0), z(16.0)), t.muted, crate::shelf::turn()); } else { p.button(a, cv, b, icon("arrows-clockwise"), AGAIN, false); }
        let name = |l: &[(&str, &str, &'static str)], v: &str| l.iter().find(|x| x.0 == v).map_or("", |x| x.2).to_owned(); let tight = r.w < z(640.0);
        for (i, (part, ic, l)) in [(REPO, "git-fork", if self.v.repo.is_empty() { "All repos".to_owned() } else { self.v.repo.clone() }), (FILTER, "funnel-simple", name(self.filters(), &self.v.filter)), (SORT, "arrows-down-up", name(&SORTS, &self.v.sort))].into_iter().enumerate() {
            let more = if i == 0 { z(20.0) } else { 0 }; let lw = if tight { 0 } else { cv.width(&l, MEDIUM, 13.0 * k).min(z(158.0) - more) }; let w = lw + z(if tight { 36.0 } else { 42.0 }) + if tight { 0 } else { more }; x -= w + if i == 0 { z(8.0) } else { z(8.0) }; let b = Rect::new(x, y, w, z(32.0)); if p.on(part) { cv.round(b, 16.0 * k, t.hover, 1.0, 4.0); } cv.frame(b, 16.0 * k, k, t.border); cv.icon(b.x as f32 + 18.0 * k, b.y as f32 + 16.0 * k, icon(ic), 14.0 * k, t.muted, false);
            if !tight { cv.fit(b.x + z(31.0), b.y + z(20.6), lw + 1, &l, MEDIUM, 13.0 * k, t.fg); if i == 0 { cv.icon((b.x + b.w) as f32 - 18.0 * k, b.y as f32 + 16.0 * k, icon("caret-down"), 14.0 * k, t.muted, false); } } a.hits.push((b, Hit::Sheet(part)));
        }
        let f = Rect::new(r.x + z(17.0), y, x - z(8.0) - r.x - z(17.0), z(32.0)); crate::sheet::entry(cv, f, &t, k, 16.0, true, false); cv.icon(f.x as f32 + 18.0 * k, f.y as f32 + 16.0 * k, SEARCH, 14.0 * k, t.muted, false);
        let (fx, fw) = (f.x + z(33.0), f.w - z(45.0)); if self.find.text.is_empty() { cv.fit(fx, f.y + z(20.6), fw, &format!("Search {}, or label:bug", self.noun()), REGULAR, 13.0 * k, t.dim); } field(cv, &self.find, fx, f.y + z(20.6), fw, 13.0 * k, &t, k); a.hits.push((f, Hit::Sheet(FIND))); line(cv, r.y + z(105.0));
        // The list.
        let body = Rect::new(r.x + one, r.y + z(106.0), r.w - 2 * one, r.h - z(107.0)); self.room = body.h; a.hits.push((body, Hit::Sheet(0))); cv.clip = body.cut(&clip);
        let empty = |cv: &mut Canvas, ic: &str, l: &str, y: i32| { let w = cv.width(l, REGULAR, 13.0 * k).min(body.w - z(60.0)); let x = body.x + (body.w - w - z(24.0)) / 2; if ic.is_empty() { crate::shelf::spinner(cv, Rect::new(x, y + z(72.0), z(16.0), z(16.0)), t.muted, crate::shelf::turn()); } else { cv.icon(x as f32 + 8.0 * k, y as f32 + 80.0 * k, icon(ic), 16.0 * k, t.muted, false); } cv.fit(x + z(24.0), y + z(84.6), w + 2, l, REGULAR, 13.0 * k, t.muted); };
        let mut y = body.y + z(8.0) - self.top; let y0 = y; let errors = d["errors"].as_array().filter(|e| !e.is_empty()).map(|e| e.iter().filter_map(|e| e.as_str()).collect::<Vec<_>>().join(" · "));
        if d.is_null() { empty(cv, "", &format!("Loading {}…", self.noun()), y); } else if !st(&d, "error").is_empty() { empty(cv, "warning-circle", st(&d, "error"), y); } else if d["repos"].as_array().is_none_or(Vec::is_empty) { empty(cv, "git-pull-request", "None of your threads use a GitHub repo yet.", y); }
        else {
            if let Some(e) = errors { cv.icon((body.x + z(16.0)) as f32 + 7.0 * k, y as f32 + 13.0 * k, icon("warning-circle"), 14.0 * k, t.error, false); let l = crate::view::wrap(cv, &e, body.w - z(54.0), 12.0 * k); let n = l.len() as i32; for (i, l) in l.into_iter().enumerate() { cv.text(body.x + z(38.0), y + z(17.0 + 18.0 * i as f32), &l.into_iter().map(|p| p.0).collect::<String>(), REGULAR, 12.0 * k, t.error); } y += n * z(18.0) + z(12.0); }
            if self.list.is_empty() { empty(cv, "funnel-simple", &format!("No {} match.", self.noun()), y); }
            let (good, now) = (crate::flow::success(&t), crate::chat::now()); let lit = |n: usize| p.on(ROW + n as u32) || self.sel == Some(n);
            for (n, i) in self.list.iter().enumerate() {
                let v = &d["pulls"][*i]; let b = Rect::new(body.x + z(8.0), y, body.w - z(16.0), z(60.0)); y += z(60.0); if b.y + b.h < body.y || b.y > body.y + body.h { continue; } if lit(n) { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } else if n > 0 && !lit(n - 1) { cv.fill(Rect::new(b.x + z(3.0), b.y - one, b.w - z(6.0), one), t.line); }
                let ground = if lit(n) { t.hover } else { t.bg }; cv.icon(b.x as f32 + 20.0 * k, b.y as f32 + 20.0 * k, icon(if self.v.issues { "circle-dot" } else { "git-pull-request" }), 16.0 * k, if v["isDraft"] == true { t.dim } else { good }, false); let mut e = b.x + b.w - z(12.0);
                if !tight { match st(v, "reviewDecision") { "APPROVED" => { e -= z(16.0); cv.icon(e as f32 + 8.0 * k, b.y as f32 + 20.0 * k, icon("check-circle"), 16.0 * k, good, false); e -= z(6.0); } "CHANGES_REQUESTED" => { e -= z(16.0); cv.icon(e as f32 + 8.0 * k, b.y as f32 + 20.0 * k, icon("warning-circle"), 16.0 * k, t.error, false); e -= z(6.0); } _ => {} }
                    let l: Vec<&str> = v["labels"].as_array().into_iter().flatten().take(3).map(|l| st(l, "name")).collect(); for l in l.iter().rev() { let w = cv.width(l, MEDIUM, 11.0 * k); e -= w + z(12.0); cv.round(Rect::new(e, b.y + z(11.0), w + z(12.0), z(18.0)), 6.0 * k, mix(ground, t.fg, 0.1), 1.0, 4.0); cv.text(e + z(6.0), b.y + z(23.8), l, MEDIUM, 11.0 * k, t.dim); e -= z(6.0); } }
                let x = b.x + z(40.0); cv.fit(x, b.y + z(24.6), e - z(6.0) - x, st(v, "title"), MEDIUM, 13.0 * k, t.fg); let base = b.y + z(45.2); let s = format!("{}#{}", st(v, "repo"), v["number"]); let cw = 6.9 * k; mono(cv, x, base, b.w, &s, 11.5 * k, t.muted); let mut m = x + (s.chars().count() as f32 * cw).round() as i32 + z(12.0); m += cv.text(m, base, st(&v["author"], "login"), REGULAR, 12.0 * k, t.muted) + z(12.0);
                let g = crate::shelf::ago(when(st(v, "updatedAt")), now); m += cv.text(m, base, &format!("updated {g}{}", if g == "now" || g.contains(char::is_whitespace) { "" } else { " ago" }), REGULAR, 12.0 * k, t.muted) + z(12.0); let br = st(v, "headRefName"); if !br.is_empty() { cv.icon(m as f32 + 6.0 * k, b.y as f32 + 41.0 * k, icon("git-branch"), 12.0 * k, t.dim, false); let room = (b.x + b.w - z(12.0) - m - z(16.0)).min(z(244.0)).max(0); mono(cv, m + z(16.0), base, room, &cut_to(br, (room as f32 / cw) as usize), 11.5 * k, t.dim); }
                a.hits.push((b.cut(&cv.clip), Hit::Sheet(ROW + n as u32)));
            }
        }
        self.tall = (y - y0 + z(16.0) - body.h).max(0); if self.top > self.tall { self.top = self.tall; a.again = true; } cv.clip = clip; cv.reel(body, self.top, 0, z(20.0)); p.bar(cv, body, self.top, self.tall); p.edge(cv, r);
    }
    fn click(&mut self, a: &mut App, part: u32, n: u8) -> bool {
        match part {
            CLOSE => return false, AGAIN => self.load(a), FIND => if n > 1 { self.find.all = !self.find.text.is_empty(); },
            SORT | FILTER | REPO => {
                let at = a.hits.iter().rev().find(|h| h.1 == Hit::Sheet(part)).map_or(a.pointer(), |h| (h.0.x + h.0.w, h.0.y + h.0.h + a.z(6.0))); let it = |key: &str, i: &str, l: &str, on: bool| Item { on, ..Item::new(icon(i), l.to_owned(), Act::Sheet(key.into())) };
                let l = match part { SORT => SORTS.iter().map(|s| it(&format!("sort:{}", s.0), s.1, s.2, self.v.sort == s.0)).collect(), FILTER => self.filters().iter().map(|s| it(&format!("filter:{}", s.0), s.1, s.2, self.v.filter == s.0)).collect(), _ => std::iter::once(it("repo:", "stack", "All repos", self.v.repo.is_empty())).chain(self.v.data["repos"].as_array().into_iter().flatten().filter_map(|r| r.as_str()).map(|r| it(&format!("repo:{r}"), "git-fork", r, self.v.repo == r))).collect() }; a.open_items(Menu { right: true, ..Menu::new(at, l) });
            }
            ROW.. => return self.open(a, (part - ROW) as usize), _ => {}
        }
        true
    }
    fn did(&mut self, _a: &mut App, what: &str) -> bool { if let Some((k, v)) = what.split_once(':') { match k { "sort" => self.v.sort = v.into(), "filter" => self.v.filter = v.into(), _ => self.v.repo = v.into() } self.look(); } true }
    fn told(&mut self, a: &mut App, what: &str, v: Value) {
        if what != "pulls" || v["issues"] != self.v.issues { return; } self.busy = false; if v["v"]["auth"] == true { a.open_sheet(Box::new(SignIn::new(Then::Pulls(self.v.issues)))); return; }
        self.v.data = v["v"].clone(); if !self.v.repo.is_empty() && !self.v.data["repos"].as_array().is_some_and(|l| l.iter().any(|r| r == self.v.repo.as_str())) { self.v.repo.clear(); } let top = self.top; self.look(); self.top = top;
    }
    fn tick(&mut self, a: &mut App, now: Instant) -> Option<Instant> { self.busy.then(|| { a.all = true; now + Duration::from_millis(100) }) }
    fn hover(&mut self, _a: &mut App, _part: u32) { self.sel = None; }
    fn wheel(&mut self, _a: &mut App, by: i32) { self.top = (self.top - by).clamp(0, self.tall); }
    fn typing(&mut self) -> Option<&mut Field> { Some(&mut self.find) }
    fn text(&mut self, _a: &mut App, t: &str) { self.find.put(t); self.look(); }
    fn key(&mut self, a: &mut App, e: &KeyEvent, m: ModifiersState) -> bool {
        match &e.logical_key { Key::Named(NamedKey::Escape) => return false, Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp) if !self.list.is_empty() => { let n = self.list.len(); let i = match (self.sel, e.logical_key == Key::Named(NamedKey::ArrowDown)) { (None, true) => 0, (None, _) => n - 1, (Some(i), true) => (i + 1).min(n - 1), (Some(i), _) => i.saturating_sub(1) }; self.sel = Some(i); let (h, y) = (a.z(60.0), i as i32 * a.z(60.0)); self.top = self.top.clamp((y + h + a.z(16.0) - self.room).max(0), y.max(0)); }
            Key::Named(NamedKey::Enter) => if let Some(i) = self.sel { return self.open(a, i); }, _ => { let was = self.find.text.clone(); self.find.key(e, m); if was != self.find.text { self.look(); } } } true
    }
    fn tip(&self, _a: &App, part: u32) -> Option<String> { Some(match part { AGAIN => "Refresh".into(), CLOSE => "Close (Esc)".into(), _ => return None }) }
}

/// What the user wanted when GitHub asked who they are.
#[derive(Clone)] pub enum Then { Pulls(bool), Chat(String) }
/// GitHub's sign-in, with a code to enter on its page.
pub struct SignIn { then: Then, code: String, why: String, left: bool, gone: bool }
impl SignIn {
    pub fn new(then: Then) -> SignIn { ask("code", || api("github:login-start", &[]).unwrap_or_else(|e| json!({ "error": e }))); SignIn { then, code: String::new(), why: String::new(), left: false, gone: false } }
    fn copy(&self) { crate::app::set_clip(self.code.clone(), false); }
}
impl Drop for SignIn { fn drop(&mut self) { if !self.left { std::thread::spawn(|| { let _ = api("github:login-cancel", &[]); }); } } }
impl Sheet for SignIn {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let one = p.one(); let text = crate::view::wrap(cv, "Pull requests need a GitHub sign-in. Copy the code, then paste it on GitHub.", z(358.0).min(a.size.0 - z(74.0)), 13.0 * k); let more = (text.len() as i32 - 1) * z(20.0); let why = if self.why.is_empty() { 1 } else { crate::view::wrap(cv, &self.why, z(330.0), 12.0 * k).len() as i32 } - 1;
        let h = (z(282.0) + more + why * z(18.0)) as f32 / k; let r = p.page(a, cv, 400.0, h, 16.0); let x = r.x + z(21.0); let g = Rect::new(x, r.y + z(21.0), z(36.0), z(36.0)); cv.round(g, 18.0 * k, t.hover, 1.0, 2.0); if let Some(l) = a.logos.get("@github", z(20.0)) { cv.logo(g.x + z(8.0), g.y + z(8.0), z(20.0), l, t.fg); } else { cv.icon(g.x as f32 + 18.0 * k, g.y as f32 + 18.0 * k, icon("git-fork"), 20.0 * k, t.fg, false); }
        cv.text(x, r.y + z(89.2), "Sign in to GitHub", SEMIBOLD, 15.0 * k, t.fg); for (i, l) in text.into_iter().enumerate() { cv.text(x, r.y + z(115.6 + 20.0 * i as f32), &l.into_iter().map(|p| p.0).collect::<String>(), REGULAR, 13.0 * k, t.muted); }
        let b = Rect::new(x, r.y + z(137.0) + more, r.w - z(42.0), z(48.0)); cv.frame(b, 16.0 * k, k, t.border); let ready = !self.code.is_empty(); mono(cv, b.x + z(17.0), b.y + z(31.0), b.w - z(60.0), if ready { &self.code } else { "····-····" }, 20.0 * k, if ready { t.fg } else { t.dim }); let c = Rect::new(b.x + b.w - z(37.0), b.y + z(10.0), z(28.0), z(28.0)); if ready { p.button(a, cv, c, icon("copy"), 1, false); } else { cv.icon(c.x as f32 + 14.0 * k, c.y as f32 + 14.0 * k, icon("copy"), 15.0 * k, mix(t.bg, t.muted, 0.4), false); }
        let y = b.y + b.h + z(12.0); if self.why.is_empty() { crate::shelf::spinner(cv, Rect::new(x, y + z(3.0), z(14.0), z(14.0)), t.muted, crate::shelf::turn()); cv.text(x + z(22.0), y + z(14.2), if ready { "Waiting for you to authorize on GitHub…" } else { "Getting a sign-in code…" }, REGULAR, 12.0 * k, t.muted); } else { cv.icon(x as f32 + 7.0 * k, y as f32 + 10.0 * k, icon("warning-circle"), 14.0 * k, t.error, false); for (i, l) in crate::view::wrap(cv, &self.why, z(330.0), 12.0 * k).into_iter().enumerate() { cv.text(x + z(22.0), y + z(14.2 + 18.0 * i as f32), &l.into_iter().map(|p| p.0).collect::<String>(), REGULAR, 12.0 * k, t.error); } }
        let f = Rect::new(r.x, r.y + r.h - z(45.0), r.w, z(45.0)); let was = cv.clip; cv.clip = f.cut(&was); cv.round(r, 19.0 * k, mix(t.bg, t.fg, 0.04), 1.0, 4.0); cv.fill(Rect { h: one, ..f }, t.line); let l = "Copy code and open GitHub"; let w = cv.width(l, MEDIUM, 13.0 * k) + z(22.0); let o = Rect::new(r.x + r.w - z(13.0) - w, f.y + z(10.5), w, z(24.0)); let dark = |c: Rgb| if ready { c } else { mix(mix(t.bg, t.fg, 0.04), c, 0.5) };
        if ready { cv.frame(o.inset(-z(4.0)), 14.0 * k, 2.0 * k, mix(t.bg, t.accent, 0.6)); } cv.round(o, 10.0 * k, dark(if ready && p.on(2) { mix(t.accent, 0xffffff, 0.15) } else { t.accent }), 1.0, 4.0); cv.text(o.x + z(11.0), o.y + z(16.6), l, MEDIUM, 13.0 * k, 0x0d1017); a.hits.push((o, Hit::Sheet(2)));
        let w = cv.width("Cancel", MEDIUM, 13.0 * k) + z(22.0); let c = Rect::new(o.x - z(8.0) - w, o.y, w, z(24.0)); if p.on(3) { cv.round(c, 10.0 * k, t.hover, 1.0, 4.0); } cv.frame(c, 10.0 * k, k, t.border); cv.text(c.x + z(11.0), c.y + z(16.6), "Cancel", MEDIUM, 13.0 * k, t.fg); a.hits.push((c, Hit::Sheet(3))); cv.clip = was; p.edge(cv, r);
    }
    fn click(&mut self, a: &mut App, part: u32, _n: u8) -> bool { match part { 1 if !self.code.is_empty() => { self.copy(); a.say("Code copied"); } 2 if !self.code.is_empty() => { self.copy(); std::thread::spawn(|| { let _ = api("github:login-open", &[]); }); } 3 => return false, _ => {} } true }
    fn key(&mut self, a: &mut App, e: &KeyEvent, _m: ModifiersState) -> bool { match &e.logical_key { Key::Named(NamedKey::Escape) => false, Key::Named(NamedKey::Enter) => self.click(a, 2, 1), _ => true } }
    fn told(&mut self, a: &mut App, what: &str, v: Value) {
        match what {
            "code" => { if !st(&v, "error").is_empty() { self.why = st(&v, "error").into(); self.left = true; } else { self.code = st(&v, "code").into(); ask("signed", || api("github:login-wait", &[]).unwrap_or_else(|e| json!({ "ok": false, "error": e }))); } }
            "signed" => { self.left = true; if v["ok"] == true { a.say("Signed in to GitHub"); match self.then.clone() { Then::Pulls(i) => { let p = Pulls::new(a, i); a.open_sheet(Box::new(p)); } Then::Chat(id) => { self.gone = true; a.chat_act(&id, "pr"); } } } else { self.why = v["error"].as_str().unwrap_or("Sign-in failed").into(); } } _ => {}
        }
    }
    fn tick(&mut self, a: &mut App, now: Instant) -> Option<Instant> { self.why.is_empty().then(|| { a.all = true; now + Duration::from_millis(100) }) }
    fn over(&self) -> bool { self.gone }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn found() {
        assert_eq!(when("2026-12-23T12:34:56Z"), 1_798_029_296_000); assert_eq!(when("1970-01-01T00:00:00Z"), 0); assert_eq!(when(""), 0);
        let p = json!({ "title": "Fix the total", "repo": "acme/site", "number": 41, "author": { "login": "Ana" }, "isDraft": true, "labels": [{ "name": "Bug" }], "headRefName": "fix/total" }); for q in ["", "fix total", "#41 label:bug", "author:an repo:acme is:draft"] { assert!(fits(&p, q), "{q}"); } for q in ["is:", "is:ready", "label:slow", "nothing"] { assert!(!fits(&p, q), "{q}"); }
    }
}
