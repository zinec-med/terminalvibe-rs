//! What leads out of a chat: forks, side chats, links, files, terminals; and the chats whose tabs are closed.
use crate::app::{Act, App};
use crate::ask::Dialog;
use crate::chat::now;
use crate::model::{uuid, Group, Node, Tab};
use serde_json::{json, Value};
use std::path::PathBuf;

fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
fn yes(v: &Value) -> bool { !matches!(v, Value::Null | Value::Bool(false)) && v != "" && v != 0 }
/// "10m", "1h 30m", "45s", "14:30", "2:30 pm": when that is.
/// How long ago, short.
pub fn ago(at: i64, now: i64) -> String { let s = (now - at).max(0) / 1000; match s { 0..=44 => "now".into(), 45..=3599 => format!("{}m", (s / 60).max(1)), 3600..=86399 => format!("{}h", s / 3600), 86400..=604799 => format!("{}d", s / 86400), _ => format!("{}w", s / 604800) } }
/// Which waiting message is nearest to a height, and whether its upper half is; none for the one that is dragged.
pub fn drop_at(rows: &[(String, crate::paint::Rect, crate::paint::Rect)], moved: &str, y: i32) -> Option<(usize, bool)> {
    let (i, r) = rows.iter().enumerate().min_by_key(|(_, r)| (r.1.y - y).max(y - r.1.y - r.1.h).max(0))?; (r.0 != moved).then_some((i, y < r.1.y + r.1.h / 2))
}
pub fn later(t: &str, now: i64) -> Option<i64> {
    let t = t.trim().to_lowercase(); let t = t.strip_prefix("in ").unwrap_or(&t);
    if let Some((h, m)) = t.split_once(':') {
        let (m, pm) = match m.trim_end() { m if m.ends_with("pm") => (&m[..m.len() - 2], Some(true)), m if m.ends_with("am") => (&m[..m.len() - 2], Some(false)), m => (m, None) }; let (mut h, m): (i64, i64) = (h.trim().parse().ok()?, m.trim().parse().ok()?); if !(0..60).contains(&m) || h < 0 || h > if pm.is_some() { 12 } else { 23 } { return None; } if let Some(p) = pm { h = h % 12 + if p { 12 } else { 0 }; }
        let day = crate::web::day_start(now); let at = day + (h * 60 + m) * 60000; return Some(if at <= now { crate::web::day_start(day + 30 * 3_600_000) + (h * 60 + m) * 60000 } else { at });
    }
    let (mut sum, mut n) = (0i64, String::new()); for c in t.chars() { match c { '0'..='9' => n.push(c), ' ' => {} 'h' | 'm' | 's' => { sum += n.parse::<i64>().ok()? * match c { 'h' => 3600, 'm' => 60, _ => 1 }; n.clear(); } _ => return None } } if !n.is_empty() { sum += n.parse::<i64>().ok()? * 60; } (sum > 0 && sum < 31 * 86400).then(|| now + sum * 1000)
}
impl App {
    /// A tab with a chat, next to another one or where the keyboard is.
    pub fn add_chat(&mut self, near: Option<&str>, chat: Value, right: bool) -> String {
        let ws = near.and_then(|n| self.model.of_tab(n)).map(|w| w.id.clone()); if let Some(w) = ws { if self.model.active != w { self.go(&w); } }
        let mut t = Tab::new(chat["cwd"].as_str().map(str::to_owned), Some("Chat".into())); t.set("threadHistory", json!(true)); t.set("chat", chat); let id = t.id.clone();
        let Some(w) = self.model.now_mut() else { return id }; let g = near.and_then(|n| w.holder(n).map(|g| g.id.clone())).or(w.focused().map(|g| g.id.clone())); w.active = id.clone();
        match (g, right) { (Some(g), true) if w.max.is_none() => w.layout = w.layout.take().map(|l| l.divide(&g, Group::of(t), true, false)), (g, _) => match w.group_mut(&|x| Some(&x.id) == g.as_ref()) { Some(g) => { g.active = id.clone(); g.tabs.push(t); } None => w.layout = Some(Node::Group(Group::of(t))) } }
        self.chat_label(&id); self.changed(); id
    }
    pub fn new_chat(&mut self, group: Option<&str>) -> String {
        let near = group.and_then(|g| self.model.now()?.groups().into_iter().find(|x| x.id == g).map(|g| g.active.clone())).filter(|n| !n.is_empty());
        // In no project, unless the settings say the workspace's folder. The folder of a chat in none is its own.
        let cwd = if crate::settings::value(self, "thread.folder") != "workspace" { None } else { self.model.now().and_then(|w| w.raw.get("cwd").and_then(Value::as_str).map(str::to_owned)).filter(|c| !c.is_empty()).or_else(|| { let t = near.as_deref().or(self.current().as_deref()).and_then(|n| self.tab(n))?.id.clone(); if self.is_chat(&t) { return Some(self.chat_cwd(&t)); } tv_core::terms::folder(&t).map(|p| tv_core::util::show(&p)).or(self.tab(&t)?.str("cwd").map(str::to_owned)) }).filter(|c| !c.is_empty() && !crate::shelf::scratch(c)) };
        let mut c = json!({ "createdAt": now(), "segments": [] }); match cwd { Some(d) => c["cwd"] = json!(d), None => c["scratch"] = json!(true) } self.add_chat(near.as_deref(), c, false)
    }
    /// A new chat in a project's folder, or in none.
    pub fn chat_in(&mut self, cwd: Option<String>) -> String { let mut c = json!({ "createdAt": now(), "segments": [] }); match cwd { Some(d) => c["cwd"] = json!(d), None => c["scratch"] = json!(true) } self.add_chat(None, c, false) }
    /// A question beside a thread: with all it knows, without adding to it.
    pub fn side_chat(&mut self, id: &str, text: &str, files: Vec<Value>) -> String {
        let v = self.chat_of(id); let seg = v["segments"].as_array().into_iter().flatten().rev().find(|s| yes(&s["used"]) && yes(&s["sessionId"])).cloned().unwrap_or_default(); let mut p = self.pick_of(id); let s = &self.set["threadSettings"];
        if let Some((h, m)) = s["sideModel"].as_str().and_then(|m| m.split_once('|')).filter(|x| self.agents.known(x.0)) { p.harness = h.into(); p.model = if m.is_empty() { "default".into() } else { m.into() }; } if let Some(e) = s["sideEffort"].as_str().filter(|e| !e.is_empty()) { p.effort = e.into(); } let p = self.agents.fix(p);
        let cwd = seg["cwd"].as_str().filter(|c| !c.is_empty()).map_or_else(|| self.chat_cwd(id), Into::into); let mut c = json!({ "createdAt": now(), "segments": [], "opts": p.value(), "side": { "parentId": self.thread_key(id), "harness": seg["harness"], "sessionId": seg["sessionId"] } }); if cwd.is_empty() { c["scratch"] = json!(true); } else { c["cwd"] = json!(cwd); }
        let new = self.add_chat(Some(id), c, false); self.show_chat(&new); let t = crate::chat::message(text, &files); if !t.is_empty() { self.deliver(&new, json!({ "id": uuid(), "text": t, "typed": text, "files": files, "after": now() }), false, false); }
        new
    }
    /// A copy of the thread as it is now, which is asked `ask` right away.
    pub fn fork_with(&mut self, id: &str, ask: &str, files: Vec<Value>) {
        let Some((s, i)) = self.chats.get(id).and_then(|c| c.segs.iter().enumerate().rev().find(|(_, s)| !s.items.is_empty()).map(|(n, s)| (n, s.items.len() - 1))) else { return self.say("There is nothing to fork yet") };
        let Some(new) = self.fork_chat(id, s, i) else { return }; self.clear_draft(id); self.show_chat(&new);
        let t = crate::chat::message(ask, &files); if !t.is_empty() { self.deliver(&new, json!({ "id": uuid(), "text": t, "typed": ask, "files": files, "after": now() }), false, false); }
    }
    pub fn fork_chat(&mut self, id: &str, seg: usize, item: usize) -> Option<String> {
        let v = self.chat_of(id); let new = uuid(); let title: String = format!("Fork: {}", v["title"].as_str().or(self.tab(id).map(|t| t.label())).unwrap_or("Chat")).chars().take(80).collect();
        let Ok(l) = tv_core::threads::fork(&json!({ "meta": self.chat_meta(id), "seg": seg, "item": item, "id": new, "title": title })) else { self.say("Could not fork this thread"); return None };
        let segs: Vec<Value> = l.as_array().into_iter().flatten().map(|s| { let mut s = s.clone(); s["used"] = json!(true); s }).collect(); let mut c = json!({ "createdAt": now(), "storeId": new, "title": title, "segments": segs, "forkOf": self.thread_key(id), "opts": self.pick_of(id).value() }); let cwd = self.chat_cwd(id); if cwd.is_empty() { c["scratch"] = json!(true); } else { c["cwd"] = json!(cwd); } Some(self.add_chat(Some(id), c, false))
    }
    pub fn thread_dir(&self, id: &str) -> String { let c = self.thread_chat(id).unwrap_or_default(); if yes(&c["scratch"]) { String::new() } else { self.chat_cwd(id) } }
    /// A side chat and a subagent's thread stay with their parent.
    pub fn can_move(&self, id: &str) -> bool { self.thread_chat(id).is_some_and(|c| !yes(&c["side"]) && !yes(&c["subagent"])) && !self.working.contains_key(id) && self.chats.get(id).is_none_or(|c| !c.sending && c.starting.is_none() && c.turn.is_none() && !c.live.as_ref().is_some_and(|l| l.busy || l.ask.is_some())) }
    /// The thread goes on in another folder, or in none: its next message starts a session there that is told of the conversation so far. Files stay where they are.
    pub fn move_thread(&mut self, id: &str, dir: &str) {
        if !self.can_move(id) { return self.say("Stop the agent first"); } let was = self.chat_cwd(id); if dir == self.thread_dir(id) { return; } self.end_agent(id); self.leave_cli(id); let d = dir.to_owned();
        self.thread_set(id, |c| {
            for s in c["segments"].as_array_mut().into_iter().flatten() { if !yes(&s["cwd"]) { s["cwd"] = json!(was); } s["moved"] = json!(true); }
            let Some(o) = c.as_object_mut() else { return }; o.remove("branch"); if d.is_empty() { o.insert("scratch".into(), json!(true)); o.remove("cwd"); } else { o.remove("scratch"); o.insert("cwd".into(), json!(d)); }
        });
        if !dir.is_empty() { if let Some(t) = self.model.of_tab(id).and_then(|w| w.holder(id)).and_then(|g| g.tabs.iter_mut().find(|t| t.id == id)) { t.set("cwd", json!(dir)); } }
        self.foot_tick(id); self.redraw_chat(id); self.touch(); self.all = true; let n = if dir.is_empty() { "No project".into() } else { crate::shelf::folder(dir) };
        self.toast(crate::toasts::Toast::new(crate::toasts::Kind::Plain, format!("Moved to {n}")).more("The next message runs there. Files stay where they are"));
    }
    /// Back to before a message, which comes into the composer to be changed. The thread as it was stays among the others. `at`: the session, the item for a fork, the item among those that are there.
    pub fn rewind_chat(&mut self, id: &str, at: &str) {
        let n: Vec<usize> = at.split(',').filter_map(|n| n.parse().ok()).collect(); let &[seg, item, here] = &n[..] else { return }; let Some(c) = self.chats.get_mut(id) else { return }; if c.work().is_some() { return self.say("Stop the agent first"); }
        let Some(m) = c.segs.get(seg).and_then(|s| s.items.get(here)).map(|m| m.0.clone()) else { return }; let to = if item > 0 { Some((seg, item - 1)) } else { c.segs[..seg].iter().enumerate().rev().find(|s| !s.1.items.is_empty()).map(|(i, s)| (i, s.items.len() - 1 + s.meta["trimmed"].as_u64().unwrap_or(0) as usize)) };
        let (was, v) = (self.thread_key(id), self.chat_of(id)); let title = v["title"].as_str().or(self.tab(id).map(|t| t.label())).unwrap_or("Chat").to_owned(); let (text, pics) = (crate::thread::said(st(&m, "text")).trim().to_owned(), m["images"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(PathBuf::from)).collect::<Vec<_>>());
        if let Some((seg, item)) = to {
            let new = uuid(); let Ok(l) = tv_core::threads::fork(&json!({ "meta": self.chat_meta(id), "seg": seg, "item": item, "id": new, "title": title })) else { return self.say("Could not go back in this thread") };
            let segs: Vec<Value> = l.as_array().into_iter().flatten().map(|s| { let mut s = s.clone(); s["used"] = json!(true); s }).collect(); let mut n = json!({ "createdAt": now(), "storeId": new, "title": title, "segments": segs, "forkOf": was, "opts": self.pick_of(id).value() }); let cwd = self.chat_cwd(id); if cwd.is_empty() { n["scratch"] = json!(true); } else { n["cwd"] = json!(cwd); }
            self.end_agent(id); self.chat_set(id, |c| if let Some(o) = c.as_object_mut() { o.remove("draft"); o.remove("draftFiles"); }); self.remember_thread(id); self.chat_set(id, |c| *c = n); self.chats.remove(id); self.show_chat(id); self.chat_label(id); self.layout();
        } else { self.new_thread(id); }
        self.set_draft(id, &text, vec![]); if !pics.is_empty() { self.chat_attach(id, pics); } self.focus(id); self.all = true;
        self.toast(crate::toasts::Toast::new(crate::toasts::Kind::Plain, "Back to before that message").more("The thread as it was is kept. Files stay as they are").with("Open it", Act::Shelf("open".into(), was)));
    }
    /// A chat whose tab closes is kept with the others.
    pub fn remember_thread(&mut self, id: &str) {
        self.keep_draft(id); let mut c = self.chat_of(id); if c["createdAt"].is_null() || !(c["segments"].as_array().is_some_and(|s| s.iter().any(|s| yes(&s["used"]))) || yes(&c["draft"])) { return; }
        if c["storeId"].is_null() { c["storeId"] = json!(id); } if c["queuedMessages"].as_array().is_some_and(|q| q.iter().any(|m| !yes(&m["sendAt"]))) { c["queuePaused"] = json!(true); }
        let Some((ws, name, label, cwd)) = self.model.of_tab(id).map(|w| { let t = w.tab(id).unwrap(); (w.id.clone(), w.label().to_owned(), t.label().to_owned(), t.str("cwd").map(str::to_owned).or(w.raw.get("cwd").and_then(Value::as_str).map(str::to_owned))) }) else { return };
        let mut key = id.to_owned(); if self.closed.iter().any(|t| t["id"] == id) { key = uuid(); } self.closed.retain(|t| t["chat"]["storeId"].as_str().or(t["id"].as_str()) != c["storeId"].as_str()); self.closed.push(json!({ "id": key, "label": label, "cwd": cwd, "workspaceId": ws, "workspaceLabel": name, "threadHistory": true, "_closed": true, "chat": c, "_draft": c["draft"].as_str().unwrap_or("") })); self.touch();
    }
    /// Show a thread by its key: its tab, or a new one for a closed one.
    pub fn open_thread(&mut self, key: &str) {
        if let Some(id) = self.chat_by_key(key) { self.to_chat(&id); return self.go_to(&id); }
        let Some(i) = self.closed.iter().position(|t| t["chat"]["storeId"] == key || t["id"] == key) else { return self.say("That thread was deleted") }; let t = self.closed.remove(i); let mut c = t["chat"].clone(); if c["storeId"].is_null() { c["storeId"] = t["id"].clone(); }
        let id = self.add_chat(None, c, false); if let (Some(d), Some(t)) = (t["cwd"].as_str(), self.model.of_tab(&id).and_then(|w| w.holder(&id)).and_then(|g| g.tabs.iter_mut().find(|t| t.id == id))) { t.set("cwd", json!(d)); } self.touch();
    }
    /// A web page, where links are to open; or, `other`, where they are not.
    pub fn chat_web(&mut self, id: &str, l: &str, other: bool) { if (self.set["terminalLinkTarget"] != "external") != other { self.web_page(id, l, None, false) } else { self.act(Act::Outside(l.into()), true) } }
    pub fn chat_link(&mut self, id: &str, l: &str) {
        if let Some(t) = l.strip_prefix("reply:") { if let Some(c) = self.chats.get_mut(id) { c.jump = Some(t.into()); c.above = true; c.news = true; } self.all = true; return; }
        if let Some(t) = l.strip_prefix("cite:") { if let Some(c) = self.chats.get_mut(id) { c.above = false; c.jump = Some(t.into()); c.news = true; } return; } if let Some(t) = l.strip_prefix("thread:") { return self.open_thread(t); } if let Some(s) = l.strip_prefix("skill:") { return self.skill_card(id, s); }
        if l.starts_with("http://") || l.starts_with("https://") { return self.chat_web(id, l, self.mods.shift_key()); } if l.starts_with("mailto:") { return self.act(Act::Outside(l.into()), true); }
        self.open_file(id, l);
    }
    /// A link as text, for where it is dropped: its address, or the file's whole path. What only the app itself knows stays where it is.
    pub fn link_text(&self, id: &str, l: &str) -> Option<String> {
        if ["cite:", "reply:", "thread:", "skill:"].iter().any(|p| l.starts_with(p)) { return None; } if l.contains("://") && !l.starts_with("file:") || l.starts_with("mailto:") { return Some(l.into()); } let (p, n) = self.link_file(id, l); Some(format!("{}{}", tv_core::util::show(&p), if n > 0 { format!(":{n}") } else { String::new() }))
    }
    /// The file a link names, and its line.
    fn link_file(&self, id: &str, l: &str) -> (std::path::PathBuf, usize) {
        let p = l.strip_prefix("file://").unwrap_or(l); let (p, tail) = p.split_once('#').unwrap_or((p, "")); let bare = p.trim_end_matches(|c: char| c.is_ascii_digit() || c == ':'); let (p, n) = if bare.len() < p.len() && p[bare.len()..].starts_with(':') { (bare, p[bare.len() + 1..].split(':').next().unwrap_or("")) } else { (p, tail.trim_start_matches('L').split(|c: char| !c.is_ascii_digit()).next().unwrap_or("")) }; let line = n.parse().unwrap_or(0); let p = if let Some(r) = p.strip_prefix("~/") { tv_core::util::home().join(r) } else { std::path::Path::new(&self.chat_cwd(id)).join(p) }; (p, line)
    }
    /// A file a chat names, beside it; at a line when the name says one ("a.rs:12", "a.rs#L12").
    pub fn open_file(&mut self, id: &str, l: &str) {
        let (p, line) = self.link_file(id, l);
        if !p.exists() { return self.say(&format!("{} was not found", p.display())); } let s = p.to_string_lossy(); if p.is_dir() { self.open_files(id, Some(&s)); } else { self.open_beside(id, &s, line); }
    }
    pub fn chat_picture(&mut self, id: &str, src: &str) { if src.starts_with("data:") { return; } if src.starts_with("http") { return self.chat_link(id, src); } let l = self.chat_pics(id); let at = l.iter().position(|p| p == src).unwrap_or(0); let l = if l.is_empty() { vec![src.to_owned()] } else { l }; self.view_pics(id, l, at, false); }
    /// A shell block of a reply, in a terminal in the chat's folder.
    pub fn run_code(&mut self, id: &str, code: &str) { self.run_low(id, code); }
    pub fn chat_sign_in(&mut self, id: &str) {
        let h = self.pick_of(id).harness; self.sign_in_to(&h);
    }
    /// A waiting message was let go: it goes before or after the one it is next to.
    pub fn queue_drop(&mut self, id: &str) {
        let y = self.pointer().1; let Some(c) = self.chats.get_mut(id) else { return }; c.news = true; let Some((m, _)) = c.shift.take() else { return }; let Some(o) = c.laid.chunks.iter().find(|x| x.0 == "queue") else { return }; let Some((i, before)) = drop_at(&c.rows, &m, y - (c.body.y + c.column.1 + o.2 - c.top)) else { return }; let to = c.rows[i].0.clone();
        self.chat_set(id, |c| { let l = crate::chat::list(c, "queuedMessages"); let Some(i) = l.iter().position(|x| x["id"] == m.as_str()) else { return }; let x = l.remove(i); let at = l.iter().position(|x| x["id"] == to.as_str()).map_or(i, |n| n + !before as usize); l.insert(at, x); }); self.redraw_chat(id);
    }
    /// What a helper of the agent did, as a chat of its own to read.
    pub fn open_helper(&mut self, id: &str, seg: usize, item: usize) {
        let Some(m) = self.chats.get(id).and_then(|c| c.segs.get(seg)).and_then(|s| s.items.get(item)).map(|m| m.0.clone()) else { return }; let s = &m["agent"]; let v = self.chat_of(id); let harness = s["harness"].as_str().map(|h| h.trim().to_lowercase().replace([' ', '_'], "-")).map(|h| if h.starts_with("claude") { "claude".into() } else { h }).or(v["segments"][seg]["harness"].as_str().map(Into::into)).unwrap_or("claude".into()); let delegated = yes(&s["harness"]);
        let call = s["toolUseId"].as_str().or(m["id"].as_str()).unwrap_or("").to_owned(); let sid = s["session"].as_str().or(s["sessionId"].as_str()).or(v["segments"][seg]["sessionId"].as_str()).unwrap_or("").to_owned(); if sid.is_empty() { return self.say("This subagent's history can't be opened"); }
        let title = [st(s, "description"), st(&m, "summary")].into_iter().find(|t| !t.is_empty()).unwrap_or("").to_owned(); self.show_helper(id, &harness, &sid, &call, &title, &s["since"], &s["model"], delegated);
    }
    /// The thread of a helper: the tab it has, or a new one.
    #[allow(clippy::too_many_arguments)]
    pub fn show_helper(&mut self, id: &str, harness: &str, sid: &str, call: &str, title: &str, since: &Value, model: &Value, delegated: bool) {
        if let Some(t) = self.model.ws.iter().flat_map(|w| w.tabs()).find(|t| t.raw.get("chat").is_some_and(|c| c["subagent"]["call"] == call)).map(|t| t.id.clone()) { return self.go_to(&t); } let title: String = if title.is_empty() { "Subagent" } else { title }.chars().take(80).collect();
        let mut g = json!({ "harness": harness, "sessionId": sid, "since": since, "model": model, "used": true }); if !delegated { g["subagent"] = json!(call); } let mut c = json!({ "createdAt": now(), "storeId": uuid(), "title": title, "segments": [g], "subagent": { "call": call, "parentId": self.thread_key(id) } }); let cwd = self.chat_cwd(id); if !cwd.is_empty() { c["cwd"] = json!(cwd); } self.add_chat(Some(id), c, false);
    }
    pub fn open_diff(&mut self, id: &str, key: &str) { let Some((_, f)) = self.chats.get(id).and_then(|c| c.laid.turns.get(key)).cloned() else { return }; self.open_changes(id, key, &f); }
}
#[cfg(test)] mod tests { #[test] fn times() { let n = 1_767_225_600_000; assert_eq!(super::later("1h 30m", n), Some(n + 5_400_000)); assert_eq!(super::later("10", n), Some(n + 600_000)); assert_eq!(super::later("x", n), None); let t = super::later("14:30", n).unwrap(); assert!(t > n && t <= n + 86_400_000); assert_eq!(super::later("2:30 pm", n), Some(t)); } }
