//! The changes of a folder as Git sees them, in the page that shows changes: what is staged, what isn't, or all of a branch. Taken in, out or back by file and by part, and committed.
use crate::app::{Act, App};
use crate::chat::api;
use crate::diffs::Diffs;
use crate::edit::Edit;
use crate::font::{MEDIUM, REGULAR};
use crate::icons::icon;
use crate::menu::{Item, Menu};
use crate::paint::{Canvas, Rect};
use crate::panel::{Kind, Part, Ui};
use crate::theme::mix;
use crate::toasts::{Kind as How, Toast};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// `scope`: "git", what isn't committed, or "base", all of the branch. `next`: when to look again. `sum`: of what is shown.
pub struct Work { pub scope: &'static str, /** All of it: with the branch it is compared with, or the commit. */ pub what: String, pub base: String, pub branch: String, pub ahead: i64, pub up: bool, pub head: bool, /** There is somewhere to push to. */ pub far: bool, pub error: String, sum: String, pub known: bool, pub msg: Edit, pub room: Rect, pub on: bool, pub busy: bool, /** An agent writes the message. */ pub writing: bool, /** A review goes on since then. */ pub review: Option<Instant>, shown: u64, /** Commits of the branch, and files that aren't committed. */ pub own: i64, pub dirty: i64, pub draft: bool, next: Instant, looking: Option<Instant> }
impl Work {
    pub fn new(scope: &str) -> Work { Work { scope: if scope.starts_with("base") { "base" } else if scope.starts_with("commit:") { "commit" } else { "git" }, what: scope.into(), base: String::new(), branch: String::new(), ahead: 0, up: false, head: true, far: false, error: String::new(), sum: String::new(), known: false, msg: Edit::default(), room: Rect::default(), on: false, busy: false, writing: false, review: None, shown: 0, own: 0, dirty: 0, draft: false, next: Instant::now(), looking: None } }
    pub fn title(&self) -> String { if self.scope == "base" { "Branch".into() } else if let Some(c) = self.what.strip_prefix("commit:") { format!("Commit {c}") } else { "Uncommitted".into() } }
    pub fn soon(&mut self) { self.next = Instant::now(); }
    /// What came. True: it is something else than before.
    pub fn take(&mut self, v: &Value) -> bool {
        let took = self.looking.take().map_or(Duration::ZERO, |t| t.elapsed()); self.next = Instant::now() + Duration::from_secs(3).max(took * 20); self.known = true; let s = v["sum"].as_str().unwrap_or("").to_owned(); let error = v["error"].as_str().unwrap_or("").to_owned();
        if error == self.error && s == self.sum { return false; } let t = |k: &str| v[k].as_str().unwrap_or("").to_owned(); (self.error, self.sum, self.base, self.branch) = (error, s, t("base"), t("branch")); (self.ahead, self.up, self.head, self.far) = (v["ahead"].as_i64().unwrap_or(0), v["up"] == true, v["head"] != false, v["remote"] == true); (self.own, self.dirty) = (v["own"].as_i64().unwrap_or(0), v["dirty"].as_i64().unwrap_or(0)); true
    }
}
impl App {
    /// The working tree of a chat's folder beside it.
    pub fn open_work(&mut self, id: &str, scope: &str) { let h = self.panel_host(id); let cwd = self.chat_cwd(id); if cwd.is_empty() { return self.say("This chat has no folder"); } let mut d = Diffs::new(scope, &[], &cwd, id); d.work = Some(Work::new(scope)); self.put_page(&h, &format!("d:{scope}"), Kind::Diff(Box::new(d))); }
    /// Whether what a chat works in is in a repository.
    pub fn in_git(&self, id: &str) -> bool { let d = self.chat_cwd(id); !d.is_empty() && self.branch_known(&d).is_some() }
    /// While it shows, the folder is looked at again now and then.
    pub fn work_tick(&mut self, now: Instant) -> Option<Instant> {
        let h = self.owner()?; if !self.focused { return None; } let b = self.beside.get_mut(&h).filter(|b| b.open)?; let p = b.pages.get_mut(b.at)?; let key = p.key.clone(); let Kind::Diff(d) = &mut p.kind else { return None }; let cwd = d.folder(); let w = d.work.as_mut()?; let mut soon = None; if let Some(t) = w.review { let e = t.elapsed(); if e.as_secs() != w.shown { w.shown = e.as_secs(); self.all = true; } soon = Some(now + Duration::from_millis(1001 - e.subsec_millis() as u64)); }
        if w.looking.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) || w.busy { return soon; } if w.next > now { return Some(soon.map_or(w.next, |s| s.min(w.next))); } w.looking = Some(now); if w.scope == "commit" && w.known { w.looking = None; w.next = now + Duration::from_secs(3600); return soon; } let scope = w.what.clone(); let h = h.clone();
        std::thread::spawn(move || { let v = api("git:work", &[json!(cwd), json!(scope)]).unwrap_or_else(|e| json!({ "error": e })); crate::tell(crate::Ev::Chat(h, "beside", json!({ "page": key, "what": "work", "v": v }))); }); soon
    }
    /// What Git shall do with a page's folder; the page hears how it went.
    pub fn work_act(&mut self, h: &str, key: &str, cwd: &str, v: Value) {
        let (h, key, cwd) = (h.to_owned(), key.to_owned(), cwd.to_owned()); std::thread::spawn(move || { let r = api("git:act", &[json!(cwd), v.clone()]).unwrap_or_else(|e| json!({ "error": e })); crate::tell(crate::Ev::Chat(h, "beside", json!({ "page": key, "what": "did", "v": { "asked": v, "r": r, "cwd": cwd } }))); });
    }
    /// The words of a commit or of a pull request, by the agent of the chat.
    pub fn work_write(&mut self, h: &str, key: &str, cwd: &str, chat: &str) {
        let (harness, model) = self.quick(chat); let what = if key == "d:base" { "pull" } else { "commit" }; let (h, key, cwd) = (h.to_owned(), key.to_owned(), cwd.to_owned());
        std::thread::spawn(move || { let r = api("git:write", &[json!(cwd), json!(what), json!(harness), model]).unwrap_or_else(|e| json!({ "error": e })); crate::tell(crate::Ev::Chat(h, "beside", json!({ "page": key, "what": "wrote", "v": r }))); });
    }
    /// A review of what a page shows, by the chat's agent and model.
    pub fn work_review(&mut self, h: &str, scope: &str, cwd: &str, chat: &str) {
        let p = self.pick_of(chat); let (h, cwd, scope) = (h.to_owned(), cwd.to_owned(), scope.to_owned()); let key = format!("d:{scope}"); let name = format!("{h}|{key}");
        std::thread::spawn(move || { let r = api("git:review", &[json!(cwd), json!(scope), json!(p.harness), json!(p.model), json!(name)]).unwrap_or_else(|e| json!({ "error": e })); crate::tell(crate::Ev::Chat(h, "beside", json!({ "page": key, "what": "review", "v": r }))); });
    }
    /// The command: the changes that aren't committed, else those of the branch.
    pub fn review_now(&mut self, id: &str) { let h = self.panel_host(id); if !self.in_git(id) { return self.say("This chat's folder is not in a Git repository"); } self.open_work(id, "git"); let d = self.beside.get_mut(&h).and_then(|b| { let i = b.at; match &mut b.pages.get_mut(i)?.kind { Kind::Diff(d) => d.work.as_mut().filter(|w| w.review.is_none()).map(|w| w.review = Some(Instant::now())), _ => None } }); if d.is_some() { let cwd = self.chat_cwd(id); self.work_review(&h, "git", &cwd, id); } }
    /// Which changes to see.
    pub fn scope_menu(&mut self, host: &str, id: &str, now: &str) {
        let act = |s: &str| Act::Beside(host.into(), format!("scope|{id}|{s}")); let it = |l: String, k: &str| Item { check: Some(now == k), ..Item::new(0, l, act(k)) }; let git = self.in_git(id); let mut l = vec![]; if git { l.push(it("Uncommitted changes".into(), "git")); l.push(it("All of this branch".into(), "base")); }
        // What the replies of this chat changed: all of them, or one.
        let mut turns: Vec<(String, usize)> = self.chats.get(id).map_or(vec![], |c| c.laid.turns.iter().filter(|t| !t.1.1.is_empty()).map(|t| (t.0.clone(), t.1.1.len())).collect()); turns.sort_by_key(|t| std::cmp::Reverse(crate::panel::turn_no(&t.0)));
        l.push(Item { sep: git, ..it("What this chat changed".into(), "all") }); if let Some(t) = turns.first() { l.push(it("Latest turn".into(), &format!("turn:{}", t.0))); } if turns.len() > 1 { let n = turns.len(); l.push(Item { sub: turns.iter().take(30).enumerate().map(|(i, t)| it(format!("Turn {}  \u{b7}  {} file{}", n - i, t.1, if t.1 == 1 { "" } else { "s" }), &format!("turn:{}", t.0))).collect(), ..Item::new(0, "Turns", Act::default()) }); }
        if git { let cwd = self.chat_cwd(id); let c = api("git:commits", &[json!(cwd)]).unwrap_or_default(); let c: Vec<Item> = c.as_array().into_iter().flatten().take(40).map(|c| { let s = |k: &str| c[k].as_str().unwrap_or(""); Item { keys: s("when").into(), ..it(crate::flow::cells_cut(s("text"), 52), &format!("commit:{}", s("id"))) } }).collect(); if !c.is_empty() { l.push(Item { sep: true, sub: c, ..Item::new(0, "Commits", Act::default()) }); } }
        let at = self.pointer(); self.open_items(Menu::new(at, l));
    }
    /// Which branch it is compared with.
    pub fn base_menu(&mut self, host: &str, id: &str, cwd: &str, now: &str) {
        let v = api("git:branches", &[json!(cwd)]).unwrap_or_default(); let l: Vec<Item> = v.as_array().into_iter().flatten().filter_map(|b| b.as_str()).take(60).map(|b| Item { check: Some(b == now || now.strip_prefix("origin/") == Some(b)), ..Item::new(0, b.to_owned(), Act::Beside(host.into(), format!("scope|{id}|base:{b}"))) }).collect(); if l.is_empty() { return; } let at = self.pointer(); self.open_items(Menu::new(at, l));
    }
    pub fn scope_is(&mut self, v: &str) {
        let Some((id, k)) = v.split_once('|') else { return }; if k == "all" { let f = self.all_changes(id); self.open_changes(id, "all", &f); }
        else if let Some(t) = k.strip_prefix("turn:") { if let Some(f) = self.chats.get(id).and_then(|c| c.laid.turns.get(t)).map(|t| t.1.clone()) { self.open_changes(id, t, &f); } } else { self.open_work(id, k); }
    }
    /// How it went.
    pub fn work_did(&mut self, v: &Value) {
        let (q, r) = (&v["asked"], &v["r"]); let what = q["do"].as_str().unwrap_or(""); if let Some(e) = r["error"].as_str() { return self.toast(Toast::new(How::Bad, match what { "commit" => "Not committed", "push" => "Not pushed", "pull-new" => "No pull request was made", _ => "Git could not do that" }).more(&e.replace('\n', " ")).lasting(8000)); }
        match what { "commit" => self.toast(Toast::new(How::Good, format!("Committed {}", r["id"].as_str().unwrap_or("")))), "push" => { let mut t = Toast::new(How::Good, "Pushed"); let cwd = v["cwd"].as_str().unwrap_or(""); if self.pr_of(cwd).is_none() && !self.branch_known(cwd).is_some_and(|b| matches!(b.as_str(), "main" | "master")) { if let Some(h) = self.owner() { t = t.with("Create pull request", Act::Beside(h.clone(), format!("scope|{h}|base"))).lasting(8000); } } self.toast(t); if !cwd.is_empty() { self.look_checks(cwd); } }
            "pull-new" => { let (n, url) = (&r["number"], r["url"].as_str().unwrap_or("")); let mut t = Toast::new(How::Good, if n.is_u64() { format!("Pull request #{n} is open") } else { "The pull request is open".into() }).lasting(10_000); if let (Some(h), false) = (self.owner(), url.is_empty()) { t = t.with("Show", Act::Chat(h, format!("pull:{n}|{url}"))); } self.toast(t); self.look_checks(v["cwd"].as_str().unwrap_or("")); } "restore" => self.say("Put back"),
            "revert" => { let p = q["path"].as_str().unwrap_or(""); let n = crate::panel::base(p).to_owned(); match r["blob"].as_str() { Some(b) => { let back = json!({ "do": "restore", "path": p, "blob": b, "cwd": v["cwd"] }).to_string(); self.toast(Toast::new(How::Plain, format!("Took back changes in {n}")).with("Undo", Act::Work(back)).lasting(10_000)); } None => self.say(&if r["trashed"] == true { format!("{n} is in the trash") } else { format!("Took back changes in {n}") }) } } _ => {} }
    }
    /// The button of that message.
    pub fn work_back(&mut self, v: &str) { let Ok(v) = serde_json::from_str::<Value>(v) else { return }; let Some(h) = self.owner() else { return }; let c = v["cwd"].as_str().unwrap_or("").to_owned(); self.work_act(&h, "d:git", &c, v); }
}
/// The same from the left. Where it ends.
pub fn word_at(a: &mut App, cv: &mut Canvas, u: &Ui, x: i32, y: i32, ic: &str, l: &str, p: Part, off: bool) -> i32 { let w = cv.width(l, MEDIUM, 12.0 * u.k) + u.z(20.0) + if ic.is_empty() { 0 } else { u.z(19.0) }; word(a, cv, u, x + w, y, ic, l, p, false, off); x + w }
/// A button with words. Where it begins.
pub fn word(a: &mut App, cv: &mut Canvas, u: &Ui, right: i32, y: i32, ic: &str, l: &str, p: Part, main: bool, off: bool) -> i32 {
    let (t, k) = (&u.t, u.k); let i = if ic.is_empty() { 0 } else { u.z(19.0) }; let w = cv.width(l, MEDIUM, 12.0 * k) + u.z(20.0) + i; let r = Rect::new(right - w, y, w, u.z(26.0)); let hot = !off && u.hot(a, p); let ground = if main { mix(t.bg, if hot { mix(t.accent, 0xffffff, 0.15) } else { t.accent }, if off { 0.4 } else { 1.0 }) } else if hot { t.hover } else { t.bg };
    cv.round(r, 9.0 * k, ground, 1.0, 4.0); if !main { cv.frame(r, 9.0 * k, k, t.border); } let c = if main { 0x0d1017 } else if off { t.dim } else { t.fg }; if i > 0 { cv.icon(r.x as f32 + 17.0 * k, r.y as f32 + 13.0 * k, icon(ic), 13.0 * k, c, false); } u.text(cv, r.x + u.z(10.0) + i, r.y, 26.0, l, MEDIUM, 12.0, c); if !off { u.hit(a, cv, r, p); } r.x
}
/// Nothing to show, and why.
pub fn note(cv: &mut Canvas, u: &Ui, r: Rect, l: &str) { let w = cv.width(l, REGULAR, 13.0 * u.k).min(r.w - u.z(32.0)); u.fit(cv, Rect::new(r.x + (r.w - w) / 2, r.y + r.h.min(u.z(200.0)) / 2 - u.z(10.0), w + 2, u.z(20.0)), l, REGULAR, 13.0, u.t.dim); }
