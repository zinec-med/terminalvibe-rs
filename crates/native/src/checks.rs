//! The pull request of the branch a chat works on: how its checks go, under the composer. What failed goes to the agent, by hand or by itself, and it can be merged once all is well.
use crate::app::{Act, App, Hit};
use crate::chat::{api, now, yes, On};
use crate::font::REGULAR;
use crate::icons::icon;
use crate::menu::{Item, Menu};
use crate::paint::{Canvas, Rect};
use crate::toasts::{Kind, Toast};
use crate::{tell, Ev};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// So often in a row an agent may try to mend the checks by itself.
const TRIES: i64 = 5;
fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
fn n(v: &Value, k: &str) -> i64 { v[k].as_i64().unwrap_or(0) }
/// What is known of a folder's pull request.
pub struct Pr { pub v: Value, at: Instant, busy: bool, old: bool }
impl Pr {
    fn next(&self) -> Duration { Duration::from_secs(if !self.v["number"].is_u64() { 300 } else if n(&self.v, "run") > 0 { 20 } else { 90 }) }
    fn open(&self) -> bool { self.v["state"] == "OPEN" }
}
/// What the agent is told.
fn ask(v: &Value, logs: &Value) -> String {
    let bad: Vec<&Value> = v["checks"].as_array().into_iter().flatten().filter(|c| c["state"] == "bad").collect(); let one = bad.len() == 1; let name = |c: &Value| if st(c, "group").is_empty() { st(c, "name").to_owned() } else { format!("{} / {}", st(c, "group"), st(c, "name")) };
    let mut t = format!("{} of pull request #{} failed at commit {}: {}. Find out why, fix it, then commit and push to the same branch.", if one { "A check" } else { "Checks" }, v["number"], st(v, "sha").get(..7).unwrap_or(""), bad.iter().map(|c| format!("“{}”", name(c))).collect::<Vec<_>>().join(", "));
    for c in &bad {
        let l = logs.as_array().into_iter().flatten().find(|l| l["url"] == c["url"]).map_or("", |l| st(l, "text")); if !l.is_empty() { let f = if l.contains("```") { "~~~~" } else { "```" }; t += &format!("\n\nThe end of what “{}” wrote:\n\n{f}\n{l}\n{f}", name(c)); } else if !st(c, "url").is_empty() { t += &format!("\n\n{}: {}", name(c), st(c, "url")); }
    } t
}
/// What to do by itself now, of what a chat was told to: mend, merge.
fn due(chat: &Value, v: &Value) -> (bool, bool) {
    let sha = st(v, "sha"); let done = v["state"] == "OPEN" && n(v, "run") == 0 && !sha.is_empty();
    (done && n(v, "bad") > 0 && yes(&chat["prFix"]) && chat["prFixed"] != sha && n(chat, "prTries") < TRIES, done && v["ready"] == true && yes(&chat["prMerge"]) && chat["prMerged"] != sha)
}
impl App {
    pub fn pr_of(&self, cwd: &str) -> Option<&Pr> { self.checks.get(cwd).filter(|p| p.v["number"].is_u64()) }
    /// The chats that work in a folder, those that asked for something first.
    fn pr_chats(&self, cwd: &str) -> Vec<String> { let mut l: Vec<String> = self.chats.keys().filter(|i| self.chat_cwd(i) == cwd && self.tab(i).is_some()).cloned().collect(); l.sort_by_key(|i| { let c = self.chat_of(i); (!(yes(&c["prFix"]) || yes(&c["prMerge"])), !self.seen(i), i.clone()) }); l }
    pub fn checks_tick(&mut self, at: Instant) -> Option<Instant> {
        if self.checks_at.is_some_and(|t| t > at) { return self.checks_at; }
        let mut l: Vec<String> = vec![]; let ids: Vec<(String, bool)> = self.chats.iter().map(|(i, c)| (i.clone(), c.visible)).collect();
        for (i, shows) in ids { let c = self.chat_of(&i); if !(shows && !self.hidden || yes(&c["prFix"]) || yes(&c["prMerge"])) || yes(&c["scratch"]) { continue; } let d = self.chat_cwd(&i); if !d.is_empty() && !l.contains(&d) && self.branch_known(&d).is_some() { l.push(d); } }
        for d in &l { if self.checks.get(d).is_none_or(|p| !p.busy && (p.old || p.at.elapsed() >= p.next())) { self.look_checks(d); } }
        self.checks_at = (!l.is_empty()).then(|| at + Duration::from_secs(5)); self.checks_at
    }
    /// The agent is done, it may have pushed: looked at again soon.
    pub fn checks_old(&mut self, id: &str) { let d = self.chat_cwd(id); if let Some(p) = self.checks.get_mut(&d) { p.old = true; self.checks_at = None; } }
    /// Asked for now: something was pushed, or the agent is done.
    pub fn look_checks(&mut self, cwd: &str) {
        let v = self.checks.remove(cwd).map_or(Value::Null, |p| p.v); self.checks.insert(cwd.into(), Pr { v, at: Instant::now(), busy: true, old: false }); let d = cwd.to_owned();
        std::thread::spawn(move || { let v = api("git:pull", &[json!(d)]).unwrap_or_default(); tell(Ev::Chat(String::new(), "checks", json!({ "cwd": d, "v": v }))); });
    }
    pub fn checks_said(&mut self, what: &str, id: &str, v: Value) {
        let cwd = st(&v, "cwd").to_owned(); let new = v["v"].clone();
        match what {
            "checks" => {
                let old = self.checks.insert(cwd.clone(), Pr { v: new.clone(), at: Instant::now(), busy: false, old: false }).map_or(Value::Null, |p| p.v); if old != new { self.all = true; }
                // A look that failed says nothing about what was known.
                if new["error"].is_string() && old["number"].is_u64() { if let Some(p) = self.checks.get_mut(&cwd) { p.v = old; } return; }
                let chats = self.pr_chats(&cwd); let same = old["sha"] == new["sha"] && old["number"] == new["number"];
                if same && n(&old, "run") > 0 && n(&new, "run") == 0 && new["state"] == "OPEN" { if let Some(c) = chats.first() { let bad = n(&new, "bad"); let m = if bad == 0 { "has passed its checks".to_string() } else { format!("has {bad} failed check{}", if bad == 1 { "" } else { "s" }) }; self.call(c, Some(&m)); } }
                if n(&new, "bad") == 0 && n(&new, "run") == 0 && n(&new, "ok") > 0 { for c in &chats { if n(&self.chat_of(c), "prTries") > 0 { self.chat_set(c, |c| { c.as_object_mut().map(|o| o.remove("prTries")); }); } } }
                if new["state"] == "MERGED" { self.pr_over(&cwd); }
                // One chat is enough for each.
                if let Some(c) = chats.iter().find(|c| due(&self.chat_of(c), &new).0).cloned() { self.mend(&c, &new, true); } if let Some(c) = chats.iter().find(|c| due(&self.chat_of(c), &new).1).cloned() { self.merge_pr(&c, &new); }
            }
            "checks-logs" => { let t = ask(&new, &v["logs"]); self.hand(id, &t); }
            _ => if new["ok"] == true { self.toast(Toast::new(Kind::Good, format!("PR #{} is merged", v["number"]))); if let Some(p) = self.checks.get_mut(&cwd) { p.v["state"] = json!("MERGED"); p.at = Instant::now(); } self.pr_over(&cwd); self.all = true; } else {
                let e = st(&new, "error").to_owned(); self.chat_set(id, |c| { c.as_object_mut().map(|o| o.remove("prMerge")); }); self.toast(Toast::new(Kind::Bad, format!("PR #{} wasn't merged: {e}", v["number"]))); self.look_checks(&cwd); }
        }
    }
    /// It is merged: nothing is left to do by itself.
    fn pr_over(&mut self, cwd: &str) { for i in self.pr_chats(cwd) { let c = self.chat_of(&i); if yes(&c["prMerge"]) || yes(&c["prFix"]) { self.chat_set(&i, |c| if let Some(o) = c.as_object_mut() { for k in ["prMerge", "prMerged", "prFix", "prFixed", "prTries"] { o.remove(k); } }); } } }
    /// The failed checks go to the agent, with what they wrote.
    fn mend(&mut self, id: &str, v: &Value, own: bool) {
        let (cwd, i, v) = (self.chat_cwd(id), id.to_owned(), v.clone()); let sha = v["sha"].clone(); self.chat_set(id, |c| { c["prFixed"] = sha; if own { c["prTries"] = json!(n(c, "prTries") + 1); } }); if own && n(&self.chat_of(id), "prTries") >= TRIES { self.say("This is the last time that the checks are mended by themselves"); }
        std::thread::spawn(move || { let l: Vec<Value> = v["checks"].as_array().into_iter().flatten().filter(|c| c["state"] == "bad").map(|c| c["url"].clone()).collect(); let logs = api("git:pull-logs", &[json!(cwd), json!(l)]).unwrap_or_default(); tell(Ev::Chat(i, "checks-logs", json!({ "cwd": cwd, "v": v, "logs": logs }))); });
    }
    fn merge_pr(&mut self, id: &str, v: &Value) {
        let (cwd, i, num, sha) = (self.chat_cwd(id), id.to_owned(), v["number"].clone(), v["sha"].clone()); let way = self.chat_of(id)["prMerge"].clone(); let s = sha.clone(); self.chat_set(id, |c| c["prMerged"] = s);
        std::thread::spawn(move || { let r = api("git:pull-merge", &[json!(cwd), json!({ "number": num, "sha": sha, "way": way })]).unwrap_or_else(|e| json!({ "error": e })); tell(Ev::Chat(i, "checks-merged", json!({ "cwd": cwd, "v": r, "number": num }))); });
    }
    /// A message of the app's own words: now, or once the agent is done.
    pub fn hand(&mut self, id: &str, text: &str) {
        let Some(c) = self.chats.get_mut(id) else { return }; let m = json!({ "id": crate::model::uuid(), "text": text, "typed": text, "files": [], "at": now(), "after": c.turn.as_ref().map_or(now(), |t| if t.sent > 0 { t.sent } else { now() }) });
        if c.engaged() { self.chat_set(id, |c| crate::chat::list(c, "queuedMessages").push(m)); } else { self.deliver(id, m, false, false); } self.redraw_chat(id);
    }
    pub fn checks_menu(&mut self, id: &str) {
        let cwd = self.chat_cwd(id); let Some(v) = self.pr_of(&cwd).map(|p| p.v.clone()) else { return }; let c = self.chat_of(id); let t = self.theme.clone(); let act = |s: String| Act::Chat(id.into(), s);
        let title = format!("#{} {}", v["number"], st(&v, "title")); let mut l = vec![Item { tip: title.clone(), ..Item::new(icon("git-pull-request"), title, act(format!("pull:{}|{}", v["number"], st(&v, "url")))) }]; let all = v["checks"].as_array().cloned().unwrap_or_default();
        let rank = |c: &Value| match st(c, "state") { "bad" => 0, "run" => 1, "ok" => 2, _ => 3 }; let mut some: Vec<&Value> = all.iter().collect(); some.sort_by_key(|c| rank(c));
        for (i, c) in some.iter().take(10).enumerate() {
            let (ic, tint) = match st(c, "state") { "bad" => ("x-circle", t.error), "run" => ("circle-notch", crate::flow::warning(&t)), "ok" => ("check-circle", crate::flow::success(&t)), _ => ("dots-three", t.dim) }; let url = st(c, "url"); let name = if st(c, "group").is_empty() { st(c, "name").to_owned() } else { format!("{} / {}", st(c, "group"), st(c, "name")) };
            l.push(Item { sep: i == 0, tint: Some(tint), off: url.is_empty(), ..Item::new(icon(ic), name, act(format!("check-page:{url}"))) });
        }
        if some.len() > 10 { l.push(Item::new(icon("dots-three"), format!("{} more", some.len() - 10), act(format!("check-page:{}/checks", st(&v, "url"))))); }
        if v["state"] == "OPEN" {
            let bad = n(&v, "bad") > 0; if bad { l.push(Item { sep: true, ..Item::new(icon("wrench"), "Ask the agent to fix it", act("pr-mend".into())) }); }
            l.push(Item { sep: !bad, check: Some(yes(&c["prFix"])), tip: "When checks fail, the agent gets what they wrote and is asked to fix it".into(), ..Item::new(icon("magic-wand"), "Fix failed checks by itself", act("pr-auto".into())) });
            let ready = v["ready"] == true; let why = st(&v, "why"); if yes(&c["prMerge"]) { l.push(Item { check: Some(true), tip: why.into(), ..Item::new(icon("git-merge"), "Merge when ready", act("pr-merge:".into())) }); }
            else { let one = |l: &'static str, w: &str| Item::new(icon("git-merge"), l, act(format!("pr-merge:{w}"))); l.push(Item { tip: if ready { String::new() } else { why.into() }, sub: vec![one("Merge commit", "merge"), one("Squash", "squash"), one("Rebase", "rebase")], ..Item::new(icon("git-merge"), if ready { "Merge" } else { "Merge when ready" }, Act::Nothing) }); }
        }
        l.push(Item { sep: true, ..Item::new(icon("arrow-clockwise"), "Look again", act("pr-look".into())) });
        let at = self.foot_at(id, "checks").map_or(self.pointer(), |r| (r.x + r.w, r.y - self.z(6.0))); self.open_items(Menu { up: true, chip: Some((id.into(), "checks")), right: true, ..Menu::new(at, l) });
    }
    /// What that menu says. False: it isn't one of these.
    pub fn checks_act(&mut self, id: &str, k: &str, v: &str) -> bool {
        let cwd = self.chat_cwd(id); let pr = self.pr_of(&cwd).map(|p| p.v.clone()).unwrap_or_default();
        match k {
            "check-page" => { let g = self.model.of_tab(id).and_then(|w| w.holder(id)).map(|g| g.id.clone()); self.new_web(g.as_deref(), v, None); }
            "pr-look" => self.look_checks(&cwd), "pr-mend" => self.mend(id, &pr, false),
            "pr-auto" => { let on = !yes(&self.chat_of(id)["prFix"]); self.chat_set(id, |c| if let Some(o) = c.as_object_mut() { for k in ["prFix", "prTries", "prFixed"] { o.remove(k); } if on { o.insert("prFix".into(), json!(true)); } }); }
            "pr-merge" => { let w = v.to_owned(); self.chat_set(id, |c| if let Some(o) = c.as_object_mut() { for k in ["prMerge", "prMerged"] { o.remove(k); } if !w.is_empty() { o.insert("prMerge".into(), json!(w)); } }); if !v.is_empty() { if v_ready(&pr) { self.merge_pr(id, &pr); } else { self.say("It is merged once its checks pass and GitHub allows it, while the app is open"); } } }
            _ => return false,
        }
        if matches!(k, "pr-auto") && due(&self.chat_of(id), &pr).0 { self.mend(id, &pr, true); } self.all = true; true
    }
    pub fn checks_tip(&self, id: &str) -> Option<String> {
        let v = &self.pr_of(&self.chat_cwd(id))?.v; let part = |k: &str, w: &str| Some(n(v, k)).filter(|x| *x > 0).map(|x| format!("{x} {w}")); let l: Vec<String> = [part("bad", "failed"), part("run", "running"), part("ok", "passed")].into_iter().flatten().collect();
        let how = if v["state"] != "OPEN" { st(v, "state").to_lowercase() } else if l.is_empty() { "no checks".into() } else { l.join(", ") }; Some(format!("Pull request #{}: {how}{}", v["number"], if st(v, "why").is_empty() { String::new() } else { format!(". {}", st(v, "why")) }))
    }
}
fn v_ready(v: &Value) -> bool { v["ready"] == true }
/// Its chip, ending at `right`. How wide it is, and what turns in it.
pub fn chip(a: &App, cv: &mut Canvas, id: &str, cwd: &str, right: i32, left: i32, y: i32, hits: &mut Vec<(Rect, On)>) -> (i32, Option<(Rect, u32, u32)>) {
    let Some(v) = a.pr_of(cwd).filter(|p| p.open() || p.v["state"] == "MERGED").map(|p| p.v.clone()) else { return (0, None) }; let mut spin = None; let (t, k) = (a.theme.clone(), a.scale); let z = |v: f32| (v * k).round() as i32; let (ok, bad, run) = (n(&v, "ok"), n(&v, "bad"), n(&v, "run"));
    let merged = v["state"] == "MERGED"; let c = a.chat_of(id); let l = if merged { format!("#{} merged", v["number"]) } else if bad > 0 { format!("#{} {bad} failed", v["number"]) } else if run > 0 { format!("#{} {ok}/{}", v["number"], ok + run) } else if yes(&c["prMerge"]) { format!("#{} waits to merge", v["number"]) } else { format!("PR #{}", v["number"]) };
    let w = z(31.0) + cv.width(&l, REGULAR, 12.0 * k); if right - w < left { return (0, None); } let b = Rect::new(right - w, y, w, z(24.0)); let hot = a.hover == Hit::Chat(id.into(), On::Btn("checks")) || a.lit_chip(id, "checks"); if hot { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); }
    let (cx, cy) = (b.x as f32 + 12.5 * k, b.y as f32 + 12.0 * k); let good = crate::flow::success(&t);
    if !merged && bad == 0 && run > 0 { let q = Rect::new((cx - 6.0 * k).round() as i32, (cy - 6.0 * k).round() as i32, z(12.0), z(12.0)); let c = crate::flow::warning(&t); crate::shelf::spinner(cv, q, c, crate::shelf::turn()); spin = Some((q, if hot { t.hover } else { t.bg }, c)); }
    else { let (i, c) = if merged { ("git-merge", t.accent) } else if bad > 0 { ("x-circle", t.error) } else if ok > 0 { ("check-circle", good) } else { ("git-pull-request", if hot { t.fg } else { t.muted }) }; cv.icon(cx, cy, icon(i), 13.0 * k, c, false); }
    cv.fit(b.x + z(25.0), b.y + z(16.2), w - z(28.0), &l, REGULAR, 12.0 * k, if hot { t.fg } else { t.muted }); hits.push((b, On::Btn("checks"))); (w, spin)
}
#[cfg(test)] mod tests {
    use super::*;
    fn pr(bad: i64, run: i64, ready: bool) -> Value { json!({ "number": 5, "state": "OPEN", "sha": "abcdef123", "ok": 1, "bad": bad, "run": run, "ready": ready, "checks": [{ "name": "build", "group": "CI", "state": "bad", "url": "https://x/1" }, { "name": "lint", "group": "", "state": "ok", "url": "" }] }) }
    #[test] fn by_itself() {
        let on = json!({ "prFix": true, "prMerge": "squash" }); assert_eq!(due(&on, &pr(1, 0, false)), (true, false)); assert_eq!(due(&on, &pr(1, 1, false)), (false, false)); assert_eq!(due(&on, &pr(0, 0, true)), (false, true)); assert_eq!(due(&json!({}), &pr(1, 0, true)), (false, false));
        assert_eq!(due(&json!({ "prFix": true, "prFixed": "abcdef123" }), &pr(1, 0, false)), (false, false)); assert_eq!(due(&json!({ "prFix": true, "prTries": 5 }), &pr(1, 0, false)), (false, false)); assert_eq!(due(&json!({ "prMerge": "merge", "prMerged": "abcdef123" }), &pr(0, 0, true)), (false, false));
    }
    #[test] fn asks() { let t = ask(&pr(1, 0, false), &json!([{ "url": "https://x/1", "text": "error: no" }])); assert!(t.starts_with("A check of pull request #5 failed at commit abcdef1: “CI / build”.") && t.contains("```\nerror: no\n```") && !t.contains("lint")); }
}
