//! Under a chat's composer: the folder it works in, the branch it is on or gets, and that project's open pull requests.
use crate::app::{Act, App, Hit};
use crate::chat::{api, now, On};
use crate::font::{MEDIUM, REGULAR};
use crate::icons::icon;
use crate::menu::{Item, Menu};
use crate::paint::{Canvas, Rect};
use crate::theme::mix;
use crate::view::{cut_to, mono};
use crate::{tell, Ev};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
/// Open pull requests of a folder's project: what came, when, and whether more is on its way.
pub struct Known { v: Value, at: Instant, busy: bool }
impl App {
    fn aloud(&self, id: &str, what: &'static str, f: impl FnOnce() -> Value + Send + 'static) { let id = id.to_owned(); std::thread::spawn(move || tell(Ev::Chat(id, what, f()))); }
    /// Its folder's branch and pull requests are asked for now and then, while it shows.
    pub fn foot_tick(&mut self, id: &str) {
        let cwd = self.chat_cwd(id); if cwd.is_empty() || self.chat_of(id)["scratch"] == true { return; } self.branch_of(&cwd, 4); if self.focused && self.branch_known(&cwd).is_some() && self.host_of(id).is_none() { self.sum_of(&cwd, 20); }
        if self.branch_known(&cwd).is_some() && self.pulls.get(&cwd).is_none_or(|p| !p.busy && p.at.elapsed() > Duration::from_secs(120)) { self.ask_pulls(id, &cwd); }
    }
    fn ask_pulls(&mut self, id: &str, cwd: &str) { let v = self.pulls.remove(cwd).map_or(Value::Null, |p| p.v); self.pulls.insert(cwd.into(), Known { v, at: Instant::now(), busy: true }); let d = cwd.to_owned(); self.aloud(id, "pulls", move || { let v = api("git:pull-requests", &[json!(d)]).unwrap_or_else(|_| json!({ "error": "Could not load pull requests." })); json!({ "cwd": d, "v": v }) }); }
    pub fn foot_said(&mut self, id: &str, what: &str, v: Value) {
        let cwd = st(&v, "cwd").to_owned();
        match what {
            "pulls" => { self.pulls.insert(cwd, Known { v: v["v"].clone(), at: Instant::now(), busy: false }); self.all = true; if v["show"] == true { self.pulls_menu(id); } }
            "branches" => if self.active().as_deref() == Some(id) && self.sheet.is_none() { self.branch_menu(id, &v["v"]); },
            _ => { self.switching = None; if v["v"]["ok"] == true { let b = v["branch"].clone(); self.chat_set(id, |c| c["branch"] = b); } else { let e = v["v"]["error"].as_str().filter(|e| !e.is_empty()).unwrap_or("Could not switch branch").to_owned(); self.say(&e); } self.branch_forget(&cwd); self.foot_tick(id); self.all = true; }
        }
    }
    /// Where the button of a menu is.
    pub fn foot_at(&self, id: &str, b: &str) -> Option<Rect> { self.hits.iter().rev().find(|h| matches!(&h.1, Hit::Chat(t, On::Btn(x)) if t == id && *x == b)).map(|h| h.0) }
    pub fn foot_click(&mut self, id: &str, b: &str) {
        if b == "checks" { return self.checks_menu(id); }
        let cwd = self.chat_cwd(id);
        match b {
            "cwd" => {
                let cur = crate::shelf::trim(&cwd); let act = |s: String| Act::Chat(id.into(), s); let mut dirs = crate::shelf::projects(self); if !cur.is_empty() && self.chat_of(id)["scratch"] != true { dirs.retain(|d| *d != cur); dirs.insert(0, cur.clone()); } dirs.truncate(12);
                let mut l = vec![Item::new(icon("selection"), "No project", act("cwd:".into()))]; let home = tv_core::util::home().to_string_lossy().into_owned(); for (i, d) in dirs.into_iter().enumerate() { self.project_icon(&d); let short = d.strip_prefix(&*home).filter(|r| r.is_empty() || r.starts_with(['/', '\\'])).map_or(d.clone(), |r| format!("~{r}")); l.push(Item { sep: i == 0, pic: self.shelf.icon(&d), ..Item::new(icon(if d == cur { "folder-open" } else { "folder" }), short, act(format!("cwd:{d}"))) }); }
                l.push(Item { sep: true, ..Item::new(icon("folder-plus"), "Choose folder…", act("pickcwd".into())) }); let at = self.foot_at(id, b).map_or(self.pointer(), |r| (r.x, r.y + r.h + self.z(4.0))); self.open_items(Menu { chip: Some((id.into(), "cwd")), ..Menu::new(at, l) });
            }
            "branch" => { let d = cwd; self.aloud(id, "branches", move || { let v = api("git:branches", &[json!(d)]).unwrap_or_default(); json!({ "cwd": d, "v": v }) }); }
            _ => if self.pulls.get(&cwd).is_some_and(|p| p.v["pulls"].is_array() && p.at.elapsed() < Duration::from_secs(120)) { self.pulls_menu(id); } else if self.pulls.get(&cwd).is_some_and(|p| p.v["auth"] == true) { let s = crate::pulls::SignIn::new(crate::pulls::Then::Chat(id.into())); self.open_sheet(Box::new(s)); } else { self.look_pulls(id); },
        }
    }
    /// Pull requests looked for again, and their menu once they are there.
    pub fn look_pulls(&mut self, id: &str) { let d = self.chat_cwd(id); self.aloud(id, "pulls", move || { let v = api("git:pull-requests", &[json!(d)]).unwrap_or_else(|_| json!({ "error": "Could not load pull requests." })); json!({ "cwd": d, "v": v, "show": true }) }); }
    fn branch_menu(&mut self, id: &str, l: &Value) {
        let (cwd, c) = (self.chat_cwd(id), self.chat_of(id)); let cur = self.branch_known(&cwd); let saved = st(&c, "branch").to_owned(); let g = icon("git-branch"); let act = |s: String| Act::Chat(id.into(), s);
        let mut l: Vec<Item> = l.as_array().into_iter().flatten().filter_map(|b| b.as_str()).map(|b| { let on = cur.as_deref() == Some(b); Item::new(g, format!("{b}{}{}", if on { " (current)" } else { "" }, if saved == b { " (thread)" } else { "" }), if on && (saved == b || saved.is_empty()) { act("none".into()) } else { act(format!("branch:{b}")) }) }).collect(); if l.is_empty() { l.push(Item::new(g, "No branches", act("none".into()))); }
        // Before the first message: here, or in a folder and on a branch of its own.
        let mut tail = 0; let new = self.chats.get(id).is_some_and(|c| c.fresh()); if new && cur.is_some() && c["side"].is_null() && c["subagent"].is_null() && c["worktree"]["root"].is_null() { let on = c["worktree"] == true; tail = 2; l.push(Item { sep: true, ..Item::new(icon("folder"), format!("Project folder{}", if on { "" } else { " (thread)" }), act("worktree:".into())) }); l.push(Item::new(icon("git-fork"), format!("New worktree{}", if on { " (thread)" } else { "" }), act("worktree:1".into()))); if on { tail = 3; let has = !self.tree_setup(&cwd).is_empty(); l.push(Item { tip: "A command that gets a new worktree of this project ready, such as npm install. Files that Git ignores come along when .worktreeinclude names them".into(), ..Item::new(icon("wrench"), if has { "Change the set-up command…" } else { "Add a set-up command…" }, act("treesetup:".into())) }); } }
        let at = self.foot_at(id, "branch").map_or(self.pointer(), |r| (r.x + r.w, r.y - self.z(6.0))); self.open_items(Menu { up: true, right: true, chip: Some((id.into(), "branch")), tail, find: Some((Default::default(), "Search branches…")), none: "No matching branches", ..Menu::new(at, l) });
    }
    /// A chat about to get a worktree, with how the user wants those.
    pub fn tree_how(&self, id: &str, mut v: Value) -> Value { if v["worktree"] == true { let d = self.chat_cwd(id); v["treeHow"] = json!({ "prefix": crate::settings::value(self, "thread.branchPrefix"), "setup": self.tree_setup(&d) }); } v }
    fn tree_setup(&self, cwd: &str) -> String { self.set["worktreeSetup"][cwd].as_str().unwrap_or("").to_owned() }
    /// What is run in a project's new worktrees.
    pub fn setup_set(&mut self, id: &str, t: &str) { let d = self.chat_cwd(id); let mut m = self.set["worktreeSetup"].clone(); if !m.is_object() { m = json!({}); } if t.trim().is_empty() { m.as_object_mut().unwrap().remove(&d); } else { m[d] = json!(t.trim()); } self.choose("worktreeSetup", m); self.say(if t.trim().is_empty() { "New worktrees of this project are only copies again" } else { "Runs in each new worktree of this project, before the agent starts" }); }
    fn pulls_menu(&mut self, id: &str) {
        let Some(v) = self.pulls.get(&self.chat_cwd(id)).map(|p| p.v.clone()) else { return }; let l: Vec<Item> = v["pulls"].as_array().into_iter().flatten().map(|p| { let l = format!("#{} {}{}", p["number"], if p["draft"] == true { "Draft · " } else { "" }, st(p, "title")); Item { tip: l.clone(), aside: Some(("Merge", Act::Chat(id.into(), format!("merge:{}|{}", p["number"], st(p, "url"))))), ..Item::new(icon("git-pull-request"), l, Act::Chat(id.into(), format!("pull:{}|{}", p["number"], st(p, "url")))) } }).collect();
        if l.is_empty() { let e = v["error"].as_str().unwrap_or("No open pull requests").to_owned(); return self.say(&e); } let at = self.foot_at(id, "pr").map_or(self.pointer(), |r| (r.x + r.w, r.y - self.z(6.0))); self.open_items(Menu { up: true, chip: Some((id.into(), "pr")), right: true, pick: true, ..Menu::new(at, l) });
    }
    /// What those menus say. False: it isn't one of them.
    pub fn foot_act(&mut self, id: &str, k: &str, v: &str) -> bool {
        match k {
            "none" => {} "pr" => self.look_pulls(id),
            "treesetup" => { let t = self.tree_setup(&self.chat_cwd(id)); self.ask_line(crate::ask::Dialog { ok: "Save", hold: "npm install", ..crate::ask::Dialog::line("Run in each new worktree of this project", &t, Act::Shelf("treesetup".into(), id.into())) }); }
            "worktree" => { let on = !v.is_empty(); self.chat_set(id, |c| if on { c["worktree"] = json!(true); } else { c.as_object_mut().unwrap().remove("worktree"); }); self.redraw_chat(id); }
            "branch" => { let (cwd, b) = (self.chat_cwd(id), v.to_owned()); if self.switching.is_some() { return true; } let l: Vec<String> = self.chats.keys().cloned().collect(); if l.iter().any(|i| self.chat_cwd(i) == cwd && self.chats.get_mut(i).is_some_and(|c| c.engaged())) { self.say("Wait for the active thread in this folder to finish before switching branches."); return true; }
                self.switching = Some(cwd.clone()); self.aloud(id, "switched", move || { let v = if api("git:branch", &[json!(cwd)]).ok().as_ref().and_then(|v| v.as_str()) == Some(&*b) { json!({ "ok": true }) } else { api("git:checkout", &[json!(cwd), json!(b)]).unwrap_or_else(|e| json!({ "error": e })) }; json!({ "cwd": cwd, "branch": b, "v": v }) }); }
            "pull" => { let (n, url) = v.split_once('|').unwrap_or(("", v)); let g = self.model.of_tab(id).and_then(|w| w.holder(id)).map(|g| g.id.clone()); self.new_web(g.as_deref(), url, None); if let Some(t) = self.active() { self.name_tab(&t, &format!("PR #{n}")); } }
            "merge" => { let (n, url) = v.split_once('|').unwrap_or(("", v)); let text = format!("Please merge GitHub PR #{n} ({url}). If GitHub blocks the merge, tell me why."); let Some(c) = self.chats.get_mut(id) else { return true }; let m = json!({ "id": crate::model::uuid(), "text": text, "typed": text, "files": [], "at": now(), "after": c.turn.as_ref().map_or(now(), |t| if t.sent > 0 { t.sent } else { now() }) }); if c.engaged() { self.chat_set(id, |c| { let l = &mut c["queuedMessages"]; if !l.is_array() { *l = json!([]); } l.as_array_mut().unwrap().push(m); }); } else { self.deliver(id, m, false, false); } self.redraw_chat(id); }
            _ => return false,
        }
        true
    }
    pub fn foot_tip(&self, id: &str, b: &str) -> Option<String> {
        let (c, cwd) = (self.chat_of(id), self.chat_cwd(id)); let cur = self.branch_known(&cwd); let saved = st(&c, "branch");
        Some(match b { "cwd" if self.chats.get(id).is_some_and(|c| c.fresh()) => format!("Working folder: {}", if c["scratch"] == true || cwd.is_empty() { "a new scratch folder" } else { &cwd }), "cwd" => if c["scratch"] == true || cwd.is_empty() { "No project".into() } else { cwd }, "pr" => if self.pulls.get(&cwd)?.v["auth"] == true { "Sign in to GitHub to see pull requests".into() } else { "Show open pull requests".into() },
            _ => if c["worktree"] == true { format!("A new worktree and branch from {}, made when you send", cur.unwrap_or("HEAD".into())) } else if !c["worktree"].is_null() { format!("Worktree: {cwd}") } else if !saved.is_empty() && cur.as_deref().is_some_and(|b| b != saved) { format!("Thread branch: {saved}. Project branch: {}.", cur.unwrap()) } else { "Switch branch".into() } })
    }
}
/// `r`: the row under the composer.
pub fn paint(a: &mut App, cv: &mut Canvas, id: &str, r: Rect, full: Option<f64>, loose: Option<f64>, chat: &Value, hits: &mut Vec<(Rect, On)>) {
    let (t, k) = (a.theme.clone(), a.scale); let z = |v: f32| (v * k).round() as i32; let cwd = a.chat_cwd(id); let none = cwd.is_empty() || chat["scratch"] == true; let is = |b: &'static str| a.hover == Hit::Chat(id.into(), On::Btn(b)) || a.lit_chip(id, b);
    let chip = |cv: &mut Canvas, x: i32, w: i32, ic: &str, l: &str, code: bool, hot: bool, tint: Option<u32>| { let b = Rect::new(x, r.y, w, z(24.0)); if hot { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } let c = if hot { t.fg } else { t.muted }; cv.icon(x as f32 + 12.5 * k, r.y as f32 + 12.0 * k, icon(ic), 13.0 * k, tint.unwrap_or(c), false); if code { mono(cv, x + z(25.0), r.y + z(16.0), w - z(28.0), l, 11.5 * k, c); } else { cv.fit(x + z(25.0), r.y + z(16.2), w - z(30.0), l, REGULAR, 12.0 * k, c); } b };
    let mut turns = None; let mut right = r.x + r.w; let cur = a.branch_known(&cwd); let saved = st(chat, "branch"); let shown = if saved.is_empty() { cur.clone().unwrap_or_default() } else { saved.into() };
    if !none && !shown.is_empty() {
        let new = chat["worktree"] == true; let off = !saved.is_empty() && cur.as_deref().is_some_and(|b| b != saved); let l = if new { "New worktree".into() } else { cut_to(&shown, ((r.w / 3) as f32 / (6.9 * k)) as usize) }; let w = z(31.0) + if new { cv.width(&l, REGULAR, 12.0 * k) } else { (l.chars().count() as f32 * 6.9 * k).round() as i32 }; right -= w;
        hits.push((chip(cv, right, w, if new { "git-fork" } else if off { "warning" } else if !chat["worktree"].is_null() { "git-fork" } else { "git-branch" }, &l, !new, is("branch"), None), On::Btn("branch"))); right -= z(4.0);
        let (own, spin) = crate::checks::chip(a, cv, id, &cwd, right, r.x + z(90.0), r.y, hits); turns = spin; if own > 0 { right -= own + z(4.0); } let mine = if own > 0 { a.pr_of(&cwd).map(|p| p.v["number"].clone()) } else { None };
        let p = a.pulls.get(&cwd).filter(|_| cur.is_some()); let n = p.and_then(|p| p.v["pulls"].as_array()).map_or(0, Vec::len); if n > 0 && !(n == 1 && mine.is_some_and(|m| m == p.unwrap().v["pulls"][0]["number"])) || p.is_some_and(|p| p.v["auth"] == true) { let l = match n { 0 => "Pull requests".into(), 1 => format!("PR #{}", p.unwrap().v["pulls"][0]["number"]), n => format!("{n} PRs") }; let w = z(31.0) + cv.width(&l, REGULAR, 12.0 * k); if right - w > r.x + z(90.0) { right -= w; hits.push((chip(cv, right, w, "git-pull-request", &l, false, is("pr"), None), On::Btn("pr"))); right -= z(4.0); } }
    }
    // How full the context is.
    if let Some(n) = full.and(loose) {
        let l = format!("{} tokens", crate::usage::short(n)); let w = z(16.0) + cv.width(&l, REGULAR, 11.5 * k);
        if r.x + w < right - z(8.0) { let hot = is("ctx") || a.sheet.as_ref().is_some_and(|s| s.weighs(id, "ctx")); let b = Rect::new(r.x, r.y, w, z(24.0)); if hot { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } cv.text(b.x + z(8.0), b.y + z(16.0), &l, REGULAR, 11.5 * k, if hot { t.fg } else { t.muted }); hits.push((b, On::Btn("ctx"))); }
    } else if let Some(p) = full {
        let l = format!("{}%", p.round()); let w = z(8.0 + 72.0 + 8.0 + 8.0) + cv.width(&l, REGULAR, 11.5 * k);
        if r.x + w < right - z(8.0) { let hot = is("ctx") || a.sheet.as_ref().is_some_and(|s| s.weighs(id, "ctx")); let b = Rect::new(r.x, r.y, w, z(24.0)); if hot { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } crate::usage::pill(cv, Rect::new(b.x + z(8.0), b.y + z(10.0), z(72.0), z(4.0)), &[(p / 100.0, t.fg)], mix(if hot { t.hover } else { t.bg }, t.fg, 0.16)); cv.text(b.x + z(88.0), b.y + z(16.0), &l, REGULAR, 11.5 * k, if hot { t.fg } else { t.muted }); hits.push((b, On::Btn("ctx"))); }
    }
    if let Some(s) = turns { a.spins.push(s); }
}
/// The top of a chat: its project and name, how much isn't committed, and a menu about its folder.
pub fn head(a: &mut App, cv: &mut Canvas, id: &str, r: Rect, chat: &Value, top: i32, fresh: bool, hits: &mut Vec<(Rect, On)>) {
    let (t, k) = (a.theme.clone(), a.scale); let z = |v: f32| (v * k).round() as i32; let was = cv.clip; cv.clip = r; let cwd = a.chat_cwd(id); let none = cwd.is_empty() || chat["scratch"] == true; let is = |a: &App, b: &'static str| a.hover == Hit::Chat(id.into(), On::Btn(b)); let mut right = r.x + r.w - z(80.0);
    if !none { let b = Rect::new(right - z(28.0), r.y + z(6.0), z(28.0), z(28.0)); let hot = is(a, "about"); if hot { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } cv.icon(b.x as f32 + 14.0 * k, b.y as f32 + 14.0 * k, icon("info"), 15.0 * k, if hot { t.fg } else { t.muted }, false); hits.push((b, On::Btn("about"))); right = b.x - z(2.0);
        if let Some((x, y)) = a.sum_known(&cwd).filter(|_| r.w > z(420.0)) { let (x, y) = (format!("+{x}"), format!("\u{2212}{y}")); let one = 0.6 * 11.5 * k; let (wx, wy) = ((x.len() as f32 * one).ceil() as i32, (y.chars().count() as f32 * one).ceil() as i32); let b = Rect::new(right - wx - wy - z(24.0), r.y + z(6.0), wx + wy + z(24.0), z(28.0)); let hot = is(a, "sum"); if hot { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } let y0 = b.y + z(18.0); cv.mono(b.x + z(9.0), y0, wx + 2, &x, 11.5 * k, crate::flow::success(&t)); cv.mono(b.x + z(15.0) + wx, y0, wy + 2, &y, 11.5 * k, t.error); hits.push((b, On::Btn("sum"))); right = b.x - z(2.0); } }
    let mut x = r.x + z(14.0); let base = r.y + z(24.6); let cy = r.y as f32 + 20.0 * k; let title = chat["title"].as_str().filter(|s| !s.is_empty()).unwrap_or("New thread"); let room = right - z(10.0) - x;
    // The project, which can be another one until the first message.
    if room > z(60.0) {
        if (!none || fresh) && room > z(200.0) {
            let name = if none { "No project".to_owned() } else { crate::panel::base(&crate::veil::work(&cwd)).to_owned() }; let n = cv.width(&name, REGULAR, 13.0 * k).min(room / 2 - z(30.0)); let b = Rect::new(x - z(6.0), r.y + z(6.0), n + z(if fresh { 51.0 } else { 35.0 }), z(28.0)); let hot = fresh && (is(a, "cwd") || a.lit_chip(id, "cwd"));
            if hot { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } if none { cv.icon(x as f32 + 8.0 * k, cy, icon("selection"), 15.0 * k, t.muted, false); } else { crate::shelf::project_mark(a, cv, &cwd, false, x as f32 + 8.0 * k, cy, 14.0, 15.0, 1.0, if hot { t.hover } else { t.bg }); } x += z(23.0);
            cv.fit(x, base, n + 1, &name, REGULAR, 13.0 * k, if hot { t.fg } else { t.muted }); x += n; if fresh { cv.icon(x as f32 + 11.0 * k, cy + 0.5 * k, icon("caret-down"), 11.0 * k, t.dim, false); x += z(16.0); }
            hits.push((b, On::Btn(if fresh { "cwd" } else { "where" }))); x += z(8.0); x += cv.text(x, base, "/", REGULAR, 13.0 * k, t.dim) + z(8.0);
        }
        cv.fit(x, base, right - z(10.0) - x, &crate::veil::work(title), MEDIUM, 13.0 * k, t.fg);
    }
    under(cv, r, top, &t, k);
    cv.clip = was;
}
/// The line under a chat's head: there once something has scrolled beneath it, and it comes with the first points of the way.
pub fn under(cv: &mut Canvas, r: Rect, top: i32, t: &crate::theme::Theme, k: f32) { let gone = (top as f32 / (14.0 * k)).clamp(0.0, 1.0); if gone > 0.0 { let one = (k.round() as i32).max(1); cv.fill(Rect::new(r.x, r.y + r.h - one, r.w, one), mix(t.bg, t.line, gone)); } }
impl App {
    /// What can be done with the folder of a chat.
    pub fn about_menu(&mut self, id: &str) {
        let cwd = self.chat_cwd(id); if cwd.is_empty() { return; } let h = self.panel_host(id); let act = |s: String| Act::Beside(h.clone(), s); let chat = |s: &str| Act::Chat(id.into(), s.into()); let git = self.in_git(id); let (branch, sum) = (self.branch_known(&cwd).unwrap_or_default(), self.sum_known(&cwd));
        let mut l = vec![Item::new(icon("folder-open"), "Open in file manager", act(format!("reveal|{cwd}"))), Item::new(icon("copy"), "Copy path", act(format!("copy|{cwd}"))), Item { sep: true, ..Item::new(icon("folder"), "Files", act("start|1".into())) }, Item { keys: "Ctrl+J".into(), ..Item::new(icon("terminal"), "Terminal", act("start|5".into())) }];
        // The editors that are here: the one used last first.
        let last = tv_core::store::get("terminalvibe.editor").unwrap_or_default(); let mut e = tv_core::files::editors(); e.sort_by_key(|e| e.0 != last); let mut e: Vec<Item> = e.into_iter().map(|(c, n)| Item { logo: (c == "code").then(|| ("@vscode".into(), 0x0078d4)), ..Item::new(icon("code"), format!("Open in {n}"), act(format!("edit|{c}|{cwd}"))) }).collect();
        if e.len() > 2 { let first = e.remove(0); l.insert(1, first); l.insert(2, Item { sub: e, ..Item::new(icon("code"), "Open in another editor", Act::default()) }); } else { for (i, x) in e.into_iter().enumerate() { l.insert(1 + i, x); } }
        if git { l.push(Item { sep: true, keys: crate::flow::cells_cut(&branch, 22).into(), ..Item::new(icon("git-branch"), "Switch branch", chat("btn:branch")) }); l.push(Item { keys: sum.map_or(String::new(), |s| format!("+{} \u{2212}{}", s.0, s.1)).into(), ..Item::new(icon("file-diff"), "Uncommitted changes", act("start|4".into())) }); l.push(Item::new(icon("git-diff"), "All of this branch", act("start|6".into()))); }
        let at = self.foot_at(id, "about").map_or(self.pointer(), |r| (r.x + r.w - self.z(220.0), r.y + r.h + self.z(4.0))); self.open_items(Menu::new(at, l));
    }
}
