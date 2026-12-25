//! A chat's agent in its terminal: a chat tab turns to the agent's own program and back, and a terminal an agent runs in becomes a chat.
use crate::app::App;
use crate::chat::{api, later, list, now};
use crate::models::{Pick, AGENTS};
use crate::model::uuid;
use crate::term::{self, Size};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tv_core::{git, terms};

/// A chat that shows its terminal. `agent`: whose program is known to run there. `since`: it was just started, and may not be seen yet.
pub struct Cli { pub agent: String, since: Instant, mode: String }
fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
fn yes(v: &Value) -> bool { !matches!(v, Value::Null | Value::Bool(false)) && v != "" }
/// The agent a program is.
pub fn agent_of(name: &str) -> Option<&'static str> { let n = name.trim().to_lowercase(); let n = n.strip_suffix(".exe").or(n.strip_suffix(".cmd")).unwrap_or(&n); AGENTS.iter().find(|a| a.2 == n || n == "claude-code" && a.0 == "claude").map(|a| a.0) }
/// Claude Code's permission mode, from the last line of its screen that says it.
fn mode_of(screen: &[String]) -> Option<&'static str> {
    screen.iter().rev().find_map(|l| { let l = l.trim_start(); let l = l.strip_prefix("⏵⏵").or(l.strip_prefix('⏸'))?.trim_start().to_lowercase(); [("auto mode on", "auto"), ("accept edits on", "acceptEdits"), ("plan mode on", "plan"), ("bypass permissions on", "bypassPermissions"), ("manual mode on", "default")].into_iter().find(|m| l.starts_with(m.0)).map(|m| m.1) })
}

impl App {
    /// The tab a group shows.
    pub fn group_tab(&self, g: &str) -> Option<String> { self.model.now()?.groups().into_iter().find(|x| x.id == g)?.tab().map(|t| t.id.clone()) }
    /// It is a chat, and that is what shows of it.
    pub fn talks(&self, id: &str) -> bool { self.is_chat(id) && !self.cli.contains_key(id) }
    /// The agent whose own program runs in a tab.
    pub fn agent_in(&self, id: &str) -> Option<&'static str> { self.running.get(id).and_then(|n| agent_of(n)) }
    /// What the switch in a tab bar does for a tab: 1 to the terminal, 2 to the chat, 0 there is none.
    pub fn flips(&self, id: &str) -> u8 { if self.is_chat(id) { if self.cli.contains_key(id) { 2 } else { 1 } } else if self.agent_in(id).is_some() { 2 } else { 0 } }
    pub fn flip(&mut self, id: &str) {
        let is = self.is_chat(id); let busy = match self.chats.get_mut(id).filter(|_| is) { Some(c) => c.work().is_some_and(|w| !w.wait), None => false } || (!self.talks(id) && self.working.contains_key(id));
        if busy { let h = self.chats.get(id).and_then(|c| c.live.as_ref()).map(|l| l.harness.clone()).or(self.agent_in(id).map(Into::into)); let n = h.map_or("The agent".into(), |h| self.agents.name(&h).to_owned()); return self.say(&format!("{n} is working, switch once it finishes")); }
        if !self.is_chat(id) { if let Some(h) = self.agent_in(id) { self.as_chat(id, h); } } else if self.cli.contains_key(id) { self.to_chat(id); } else { self.to_cli(id); }
    }
    pub fn to_chat(&mut self, id: &str) {
        if self.cli.remove(id).is_none() { return; } if let Some(c) = self.chats.get_mut(id) { c.stale = true; c.news = true; c.ask_at = Instant::now(); } self.layout(); self.focus(id); self.all = true;
    }
    /// The next message goes to an agent of the chat's own: the one in the terminal ends, as a conversation is one program's at a time.
    pub fn leave_cli(&mut self, id: &str) { if self.cli.remove(id).is_some() { self.layout(); } if crate::tty::has(id) { return; } if self.is_chat(id) && term::get(id).is_some() { terms::close(id); term::forget(id); self.running.remove(id); self.working.remove(id); self.layout(); } }
    pub fn to_cli(&mut self, id: &str) {
        // The chat's agent runs in there already.
        if crate::tty::has(id) { let agent = self.chats.get(id).and_then(|c| c.live.as_ref()).map_or(String::new(), |l| l.harness.clone()); self.cli.insert(id.into(), Cli { agent, since: Instant::now(), mode: String::new() }); return self.see_cli(id); }
        if self.chats.get(id).is_some_and(|c| c.sending || c.starting.is_some()) { return; } self.end_agent(id); let chat = self.chat_of(id); let segs = chat["segments"].as_array().cloned().unwrap_or_default(); let at = segs.iter().rposition(|s| yes(&s["used"]) || yes(&s["sessionId"])).or(segs.len().checked_sub(1)); let last = at.map(|i| &segs[i]);
        let running = terms::running(id); let name = running["name"].as_str().filter(|_| running["running"] == true).unwrap_or("").to_owned(); let there = agent_of(&name);
        let known = Cli { agent: there.unwrap_or("").into(), since: Instant::now(), mode: String::new() };
        if let Some(h) = there { if last.is_none_or(|l| l["harness"] == h) { self.cli.insert(id.into(), known); return self.see_cli(id); } }
        let pick = self.pick_of(id); let used = last.is_some_and(|l| yes(&l["used"])); let sid = last.map_or("", |l| st(l, "sessionId")).to_owned();
        let o = match last { Some(l) => { let or = |k: &str| if st(l, k).is_empty() { "default".into() } else { st(l, k).to_owned() }; Pick { harness: st(l, "harness").into(), model: or("model"), effort: or("effort"), access: if pick.harness == st(l, "harness") { pick.access.clone() } else { "default".into() }, fast: false, ultra: false } } None => pick };
        let who = self.agents.name(&o.harness).to_owned(); let bin = self.agents.found.as_ref().and_then(|f| f.get(self.agents.bin(&o.harness)).cloned().flatten()); let acp = self.agents.is_acp(&o.harness);
        let no = if there.is_some() || self.busy_term(id, &running) { Some("This terminal is already running another process. Stop it before resuming this chat.".into()) }
            else if last.is_some_and(|l| yes(&l["moved"])) { Some("Send a message here first: this thread was moved and has no agent session in this folder yet.".to_owned()) }
            else if last.is_some_and(|l| yes(&l["frozen"])) { Some("Send a message in this fork first to create its own agent session.".to_owned()) } else if last.is_some_and(|l| yes(&l["subagent"]) && l["harness"] == "claude") { Some("Send a message to continue this subagent in its own session.".into()) }
            else if used && sid.is_empty() { Some("The saved session could not be found. Send a message in chat to continue with its saved history.".into()) } else if !self.agents.structured(&o.harness) { Some(format!("Session resume is not supported for {who} yet.")) }
            else if bin.is_none() && !acp { Some(format!("Could not start {who} here. Check Settings › Providers, then switch views to try again.")) } else { None };
        self.cli.insert(id.into(), known); if let Some(e) = no { self.see_cli(id); return self.cli_note(id, &e); }
        // It gets a clean screen, and starts there by itself.
        let resume = !sid.is_empty(); let new = if resume { sid.clone() } else if o.harness == "claude" { uuid() } else { String::new() }; let side = &chat["side"]; let fork = side["sessionId"].as_str().filter(|_| last.is_none() && side["harness"] == o.harness.as_str() && matches!(&*o.harness, "claude" | "codex" | "opencode")).map(str::to_owned);
        let argv = self.agents.argv(&o, &new, resume, fork.as_deref()); let area = self.pane(id).map(|p| p.area); let size = area.map_or(Size { cols: 80, rows: 24 }, |r| self.grid(r, self.ty_of(id))); let cwd = last.map_or("", |l| st(l, "cwd")).to_owned(); let cwd = if cwd.is_empty() { self.chat_cwd(id) } else { cwd };
        term::forget(id); term::open(id, size, &self.look); if let Some(c) = self.cli.get_mut(id) { c.agent = o.harness.clone(); } self.see_cli(id); let tab = id.to_owned();
        let chat = self.tree_how(id, chat); later(id, "cli", move || {
            let mut at = json!({}); let mut cwd = cwd; if yes(&chat["scratch"]) && cwd.is_empty() { cwd = api("threads:scratch", &[]).ok().and_then(|v| v.as_str().map(Into::into)).unwrap_or_default(); at = json!({ "cwd": cwd }); }
            if chat["worktree"] == true { let r = git::worktree_new(cwd.as_ref(), &chat["treeHow"], |_| {}); if r["ok"] != true { return json!({ "error": format!("Could not create the worktree: {}", st(&r, "error")), "cwd": cwd }); } at = json!({ "cwd": r["path"], "branch": r["branch"], "worktree": { "root": r["root"], "branch": r["branch"], "project": cwd } }); cwd = st(&r, "path").into(); }
            let mut v = json!({ "id": tab, "cols": size.cols, "rows": size.rows, "cwd": cwd, "provider": o.harness, "argv": argv, "returnToShell": true, "replaceIdle": true }); if let Some(b) = &bin { v["executable"] = json!(b); }
            if acp { v["acpResume"] = json!({ "sessionId": if resume { json!(new) } else { Value::Null }, "model": if o.model == "default" { Value::Null } else { json!(o.model) }, "access": o.access, "effort": o.effort }); }
            if !terms::create_from_page(v) { return json!({ "error": format!("Could not start {who} here. Check Settings › Providers, then switch views to try again."), "cwd": cwd }); } term::agree(&tab);
            json!({ "at": at, "cwd": cwd, "seg": if resume { json!(sid) } else { Value::Null }, "new": { "harness": o.harness, "sessionId": if new.is_empty() { Value::Null } else { json!(new) }, "cwd": cwd, "since": now() - 5000, "model": o.model, "effort": o.effort } })
        });
    }
    /// Something other than its shell or an agent runs in a terminal.
    fn busy_term(&self, id: &str, r: &Value) -> bool { term::get(id).is_some() && r["running"] == true && r["name"].as_str().is_some_and(|n| !n.trim().is_empty() && !crate::app::SHELLS.contains(&n.trim().to_lowercase().as_str())) }
    fn see_cli(&mut self, id: &str) { self.layout(); self.focus(id); self.all = true; self.programs_soon(500); }
    /// What went wrong is said where the user looks.
    fn cli_note(&mut self, id: &str, t: &str) { self.say(t); term::data(id, format!("\r\n\x1b[33m[TerminalVibe] {}\x1b[0m\r\n", t.replace(|c: char| c.is_control(), " ")), crate::news); }
    pub fn cli_came(&mut self, id: &str, v: &Value) {
        if let Some(e) = v["error"].as_str() { self.cli_note(id, e); if let Some(c) = self.cli.get_mut(id) { c.agent.clear(); } let (id, cwd) = (id.to_owned(), st(v, "cwd").to_owned()); std::thread::spawn(move || { terms::create(terms::Spec { id, cwd: Some(cwd), ..Default::default() }); }); return; }
        self.chat_set(id, |c| { for k in ["cwd", "branch", "worktree"] { if yes(&v["at"][k]) { c[k] = v["at"][k].clone(); } } let l = list(c, "segments"); match l.iter_mut().rfind(|s| yes(&v["seg"]) && s["sessionId"] == v["seg"]) { Some(s) => s["used"] = json!(true), None => { while l.last().is_some_and(|s| s["harness"] == "codex" && !yes(&s["sessionId"])) { l.pop(); } l.push(v["new"].clone()); } } }); self.programs_soon(1000); self.changed();
    }
    /// A terminal an agent runs in becomes a chat over it.
    fn as_chat(&mut self, id: &str, h: &str) {
        if let Some(t) = self.model.of_tab(id).and_then(|w| w.holder(id)).and_then(|g| g.tabs.iter_mut().find(|t| t.id == id)) { t.set("threadHistory", json!(true)); if !t.is("chat") { t.set("chat", json!({ "createdAt": now(), "segments": [] })); } }
        self.show_chat(id); self.adopt(id, h); self.layout(); self.focus(id); self.all = true; self.changed();
    }
    /// An agent started by hand in a chat's terminal: the chat follows its conversation. One that isn't this chat's starts a new thread.
    fn adopt(&mut self, id: &str, h: &str) {
        let r = terms::pid(id).map_or(json!({}), |p| tv_core::procs::pty_agent_settings(h, p)); let sid = r["sessionId"].as_str().filter(|s| !s.is_empty()); let v = self.chat_of(id); let segs = v["segments"].as_array().cloned().unwrap_or_default();
        let last = segs.iter().rposition(|s| yes(&s["used"])).or(segs.len().checked_sub(1)); let own = sid.and_then(|s| segs.iter().position(|x| x["harness"] == h && x["sessionId"] == s)).or(last.filter(|i| r["resumeLast"] == true && segs[*i]["harness"] == h));
        if own.is_none() && segs.iter().any(|s| yes(&s["used"])) { self.new_thread(id); }
        let model = st(&r, "model").to_owned(); let model = if h == "claude" { let l = self.agents.models("claude"); let m = model.to_lowercase(); let m = m.split('[').next().unwrap_or("").to_owned(); let m = m.rsplit_once('-').filter(|x| x.1.len() == 8 && x.1.bytes().all(|b| b.is_ascii_digit())).map_or(m.clone(), |x| x.0.into()); if l.iter().any(|x| x.id == m) { m } else { ["opus", "sonnet", "haiku", "fable"].into_iter().find(|f| m.contains(f)).map_or(model, Into::into) } } else { model };
        let effort = st(&r, "effort").to_owned(); let cwd = self.tab(id).and_then(|t| t.str("cwd")).map_or_else(|| self.chat_cwd(id), Into::into); let cwd = if own.is_none() { terms::folder(id).map_or(cwd, |p| p.to_string_lossy().into_owned()) } else { cwd };
        self.chat_set(id, |c| { let l = list(c, "segments"); let i = own.unwrap_or_else(|| { l.push(json!({ "harness": h, "sessionId": sid, "cwd": cwd, "since": now() - 5000 })); l.len() - 1 }); if !model.is_empty() { l[i]["model"] = json!(model); } if !effort.is_empty() { l[i]["effort"] = json!(effort); } });
        if self.agents.structured(h) { let was = self.pick_of(id); self.set_pick(id, Pick { harness: h.into(), model: if model.is_empty() { "default".into() } else { model }, effort: if effort.is_empty() { "default".into() } else { effort }, access: if was.harness == h { was.access } else { "default".into() }, fast: false, ultra: false }); }
        if let Some(c) = self.chats.get_mut(id) { c.stale = true; c.news = true; c.ask_at = Instant::now(); } self.changed();
    }
    /// After a look at what runs: agents that came or went in the terminals of chats.
    pub fn cli_watch(&mut self) {
        for id in self.cli.keys().cloned().collect::<Vec<_>>() {
            if !self.is_chat(&id) { self.cli.remove(&id); continue; } let h = self.agent_in(&id).unwrap_or(""); let c = self.cli.get_mut(&id).unwrap(); if h.is_empty() && c.since.elapsed() < Duration::from_secs(8) { continue; }
            if c.agent != h { c.agent = h.into(); c.mode.clear(); self.all = true; if !h.is_empty() { self.adopt(&id, h); } }
            // Its permission mode can change in there: the picker follows it.
            if h == "claude" { let m = term::get(&id).and_then(|t| mode_of(&t.rows())); let c = self.cli.get_mut(&id).unwrap(); if let Some(m) = m.filter(|m| *m != c.mode) { c.mode = m.into(); let mut p = self.pick_of(&id); if p.harness == "claude" && p.access != m { p.access = m.into(); self.set_pick(&id, p); } } }
        }
    }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn names_and_modes() {
        assert_eq!(agent_of("agy.exe"), Some("antigravity")); assert_eq!(agent_of("Claude"), Some("claude")); assert_eq!(agent_of("vim"), None);
        let l = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>(); assert_eq!(mode_of(&l(&["⏸ plan mode on", "", "  ⏵⏵ auto mode on (shift+tab)", ""])), Some("auto")); assert_eq!(mode_of(&l(&["auto mode on"])), None);
    }
}
