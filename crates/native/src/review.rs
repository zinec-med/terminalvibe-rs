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
pub struct Work { pub scope: &'static str, pub base: String, pub branch: String, pub ahead: i64, pub up: bool, pub head: bool, /** There is somewhere to push to. */ pub far: bool, pub error: String, sum: String, pub known: bool, pub msg: Edit, pub room: Rect, pub on: bool, pub busy: bool, next: Instant, looking: Option<Instant> }
impl Work {
    pub fn new(scope: &str) -> Work { Work { scope: if scope == "base" { "base" } else { "git" }, base: String::new(), branch: String::new(), ahead: 0, up: false, head: true, far: false, error: String::new(), sum: String::new(), known: false, msg: Edit::default(), room: Rect::default(), on: false, busy: false, next: Instant::now(), looking: None } }
    pub fn title(&self) -> String { if self.scope == "base" { if self.base.is_empty() { "Branch".into() } else { format!("{} vs {}", self.branch, self.base) } } else { "Uncommitted".into() } }
    pub fn soon(&mut self) { self.next = Instant::now(); }
    /// What came. True: it is something else than before.
    pub fn take(&mut self, v: &Value) -> bool {
        let took = self.looking.take().map_or(Duration::ZERO, |t| t.elapsed()); self.next = Instant::now() + Duration::from_secs(3).max(took * 20); self.known = true; let s = v["sum"].as_str().unwrap_or("").to_owned(); let error = v["error"].as_str().unwrap_or("").to_owned();
        if error == self.error && s == self.sum { return false; } let t = |k: &str| v[k].as_str().unwrap_or("").to_owned(); (self.error, self.sum, self.base, self.branch) = (error, s, t("base"), t("branch")); (self.ahead, self.up, self.head, self.far) = (v["ahead"].as_i64().unwrap_or(0), v["up"] == true, v["head"] != false, v["remote"] == true); true
    }
}
impl App {
    /// The working tree of a chat's folder beside it.
    pub fn open_work(&mut self, id: &str, scope: &str) { let h = self.panel_host(id); let cwd = self.chat_cwd(id); if cwd.is_empty() { return self.say("This chat has no folder"); } let mut d = Diffs::new(scope, &[], &cwd, id); d.work = Some(Work::new(scope)); self.put_page(&h, &format!("d:{scope}"), Kind::Diff(Box::new(d))); }
    /// Whether what a chat works in is in a repository.
    pub fn in_git(&self, id: &str) -> bool { let d = self.chat_cwd(id); !d.is_empty() && self.branch_known(&d).is_some() }
    /// While it shows, the folder is looked at again now and then.
    pub fn work_tick(&mut self, now: Instant) -> Option<Instant> {
        let h = self.owner()?; if !self.focused { return None; } let b = self.beside.get_mut(&h).filter(|b| b.open)?; let p = b.pages.get_mut(b.at)?; let key = p.key.clone(); let Kind::Diff(d) = &mut p.kind else { return None }; let cwd = d.folder(); let w = d.work.as_mut()?;
        if w.looking.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) || w.busy { return None; } if w.next > now { return Some(w.next); } w.looking = Some(now); let scope = w.scope; let h = h.clone();
        std::thread::spawn(move || { let v = api("git:work", &[json!(cwd), json!(scope)]).unwrap_or_else(|e| json!({ "error": e })); crate::tell(crate::Ev::Chat(h, "beside", json!({ "page": key, "what": "work", "v": v }))); }); None
    }
    /// What Git shall do with a page's folder; the page hears how it went.
    pub fn work_act(&mut self, h: &str, key: &str, cwd: &str, v: Value) {
        let (h, key, cwd) = (h.to_owned(), key.to_owned(), cwd.to_owned()); std::thread::spawn(move || { let r = api("git:act", &[json!(cwd), v.clone()]).unwrap_or_else(|e| json!({ "error": e })); crate::tell(crate::Ev::Chat(h, "beside", json!({ "page": key, "what": "did", "v": { "asked": v, "r": r, "cwd": cwd } }))); });
    }
    /// Which changes to see.
    pub fn scope_menu(&mut self, host: &str, id: &str, now: &str) {
        let act = |s: &str| Act::Beside(host.into(), format!("scope|{s}|{id}")); let on = |k: &str| Some(now == k || k == "all" && now != "git" && now != "base"); let it = |l: &'static str, k: &str| Item { check: on(k), ..Item::new(0, l, act(k)) };
        let l = vec![it("What this chat changed", "all"), it("Uncommitted changes", "git"), it("All of this branch", "base")]; let at = self.pointer(); self.open_items(Menu::new(at, l));
    }
    pub fn scope_is(&mut self, v: &str) { let Some((k, id)) = v.split_once('|') else { return }; if k == "all" { let f = self.all_changes(id); self.open_changes(id, "all", &f); } else { self.open_work(id, k); } }
    /// How it went.
    pub fn work_did(&mut self, v: &Value) {
        let (q, r) = (&v["asked"], &v["r"]); let what = q["do"].as_str().unwrap_or(""); if let Some(e) = r["error"].as_str() { return self.toast(Toast::new(How::Bad, match what { "commit" => "Not committed", "push" => "Not pushed", _ => "Git could not do that" }).more(e).lasting(8000)); }
        match what { "commit" => self.toast(Toast::new(How::Good, format!("Committed {}", r["id"].as_str().unwrap_or("")))), "push" => self.toast(Toast::new(How::Good, "Pushed")), "restore" => self.say("Put back"),
            "revert" => { let p = q["path"].as_str().unwrap_or(""); let n = crate::panel::base(p).to_owned(); match r["blob"].as_str() { Some(b) => { let back = json!({ "do": "restore", "path": p, "blob": b, "cwd": v["cwd"] }).to_string(); self.toast(Toast::new(How::Plain, format!("Took back changes in {n}")).with("Undo", Act::Work(back)).lasting(10_000)); } None => self.say(&if r["trashed"] == true { format!("{n} is in the trash") } else { format!("Took back changes in {n}") }) } } _ => {} }
    }
    /// The button of that message.
    pub fn work_back(&mut self, v: &str) { let Ok(v) = serde_json::from_str::<Value>(v) else { return }; let Some(h) = self.owner() else { return }; let c = v["cwd"].as_str().unwrap_or("").to_owned(); self.work_act(&h, "d:git", &c, v); }
}
/// A button with words. Where it begins.
pub fn word(a: &mut App, cv: &mut Canvas, u: &Ui, right: i32, y: i32, ic: &str, l: &str, p: Part, main: bool, off: bool) -> i32 {
    let (t, k) = (&u.t, u.k); let i = if ic.is_empty() { 0 } else { u.z(19.0) }; let w = cv.width(l, MEDIUM, 12.0 * k) + u.z(20.0) + i; let r = Rect::new(right - w, y, w, u.z(26.0)); let hot = !off && u.hot(a, p); let ground = if main { mix(t.bg, if hot { mix(t.accent, 0xffffff, 0.15) } else { t.accent }, if off { 0.4 } else { 1.0 }) } else if hot { t.hover } else { t.bg };
    cv.round(r, 9.0 * k, ground, 1.0, 4.0); if !main { cv.frame(r, 9.0 * k, k, t.border); } let c = if main { 0x0d1017 } else if off { t.dim } else { t.fg }; if i > 0 { cv.icon(r.x as f32 + 17.0 * k, r.y as f32 + 13.0 * k, icon(ic), 13.0 * k, c, false); } u.text(cv, r.x + u.z(10.0) + i, r.y, 26.0, l, MEDIUM, 12.0, c); if !off { u.hit(a, cv, r, p); } r.x
}
/// Nothing to show, and why.
pub fn note(cv: &mut Canvas, u: &Ui, r: Rect, l: &str) { let w = cv.width(l, REGULAR, 13.0 * u.k).min(r.w - u.z(32.0)); u.fit(cv, Rect::new(r.x + (r.w - w) / 2, r.y + r.h.min(u.z(200.0)) / 2 - u.z(10.0), w + 2, u.z(20.0)), l, REGULAR, 13.0, u.t.dim); }
