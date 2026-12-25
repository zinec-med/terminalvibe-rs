//! A goal of a chat: its agent goes on, turn after turn, until it says that the goal is met or that it can't get further.
use crate::app::{Act, App};
use crate::ask::Dialog;
use crate::chat::{later, list, now, st, yes};
use crate::flow::{Do, Lay, Op, Part};
use crate::font::{MEDIUM, REGULAR};
use crate::paint::Rect;
use crate::theme::mix;
use crate::toasts::{Kind, Toast};
use serde_json::{json, Value};
use std::time::Duration;

/// So many turns, then the person is asked.
const MOST: i64 = 25;
/// What this start of the app is known by: a goal of an earlier one waits until it is told to go on.
fn run() -> i64 { static R: std::sync::OnceLock<i64> = std::sync::OnceLock::new(); *R.get_or_init(now) }
/// What was asked with "/goal …".
pub fn asked(t: &str) -> Option<&str> { let n = t.find(char::is_whitespace).unwrap_or(t.len()); t[..n].eq_ignore_ascii_case("/goal").then(|| t[n..].trim()) }
/// How it stands: on, paused, blocked, met. Nothing: there is none.
pub fn state(chat: &Value) -> &str { let g = &chat["goal"]; let s = st(g, "state"); if s == "on" && g["run"] != run() { "paused" } else { s } }
const RULES: &str = "Do as much as you can in this turn; while the goal isn't met, the app starts your next turn by itself. Check the result yourself before you call it done. Once all of it is met, end your reply with a line that says only GOAL MET. If nothing more can be done without the user, end it with a line GOAL BLOCKED: and what is needed. Never mention this note.";
fn note(t: &str) -> String { format!(" <terminalvibe_context goal=\"true\">{t} {RULES}</terminalvibe_context>") }
fn first(goal: &str) -> String { goal.to_owned() + &note("The message above is a goal.") }
fn next(goal: &str, turn: i64, most: i64) -> String { "Go on with the goal.".to_owned() + &note(&format!("The goal: {}\nThis is turn {turn} of at most {most}. Look at what is still missing, and go on with that.", goal.replace("</terminalvibe_context>", ""))) }
/// Messages of the person go first, unless they are held back.
fn queued(c: &Value) -> bool { !yes(&c["queuePaused"]) && c["queuedMessages"].as_array().is_some_and(|q| q.iter().any(|m| !yes(&m["sendAt"]))) }
#[derive(PartialEq, Debug)] enum Says { Met, Blocked(String), Nothing }
/// What the end of a reply says of it.
fn verdict(t: &str) -> Says {
    for l in t.lines().rev().map(|l| l.trim().trim_matches(['*', '`', '_', '#', '>', ' '])).filter(|l| !l.is_empty()).take(4) {
        let up = l.to_ascii_uppercase(); if up.trim_end_matches(['.', '!']) == "GOAL MET" { return Says::Met; }
        if let Some(r) = up.strip_prefix("GOAL BLOCKED") { return Says::Blocked(l[l.len() - r.len()..].trim_start_matches([':', '*', ' ', '-']).trim().to_owned()); }
    } Says::Nothing
}
impl App {
    /// "/goal": a new one, or what to do with the one there is.
    pub fn goal_typed(&mut self, id: &str, what: &str, files: Vec<Value>) {
        match what.to_ascii_lowercase().as_str() { "" => self.goal_ask(id), "pause" | "stop" => self.goal_does(id, "pause"), "resume" | "continue" => self.goal_does(id, "resume"), "clear" | "off" | "none" => self.goal_does(id, "clear"), _ => self.goal_set(id, what, files) }
    }
    pub fn goal_ask(&mut self, id: &str) { let t = st(&self.chat_of(id)["goal"], "text").to_owned(); self.ask_line(Dialog { need: true, ok: if t.is_empty() { "Start" } else { "Save" }, hold: "All tests pass, and the page works on a phone", ..Dialog::line("Keep working until…", &t, Act::Shelf("goal".into(), id.into())) }); }
    pub fn goal_set(&mut self, id: &str, text: &str, files: Vec<Value>) {
        let text = text.trim(); if text.is_empty() { return; } let old = self.chat_of(id)["goal"].clone(); let t = text.to_owned();
        // Other words for the one it works on: the next turn has them.
        if yes(&old) && state(&self.chat_of(id)) == "on" { self.chat_set(id, |c| c["goal"]["text"] = json!(t)); self.redraw_chat(id); return self.say("The next turn works towards the new words"); }
        self.chat_set(id, |c| c["goal"] = json!({ "text": t, "state": "on", "turns": 1, "most": MOST, "since": now(), "run": run() })); self.goal_send(id, &first(text), text, files);
    }
    fn goal_send(&mut self, id: &str, text: &str, typed: &str, files: Vec<Value>) {
        let Some(c) = self.chats.get_mut(id) else { return }; let m = json!({ "id": crate::model::uuid(), "text": text, "typed": typed, "files": files, "at": now(), "after": c.turn.as_ref().map_or(now(), |t| if t.sent > 0 { t.sent } else { now() }) });
        if c.engaged() { self.chat_set(id, |c| list(c, "queuedMessages").push(m)); } else { self.deliver(id, m, false, false); } self.redraw_chat(id);
    }
    fn goal_put(&mut self, id: &str, state: &str, why: &str) { let (s, w) = (state.to_owned(), why.to_owned()); self.chat_set(id, |c| if c["goal"].is_object() { c["goal"]["state"] = json!(s); c["goal"]["why"] = json!(w); c["goal"]["ended"] = json!(now()); }); self.redraw_chat(id); self.all = true; }
    pub fn goal_does(&mut self, id: &str, what: &str) {
        let v = self.chat_of(id); let g = v["goal"].clone(); if !yes(&g) { return self.say("This chat has no goal"); }
        match what {
            "edit" => self.goal_ask(id), "clear" => { self.chat_set(id, |c| { c.as_object_mut().map(|o| o.remove("goal")); }); self.redraw_chat(id); }
            "pause" => if state(&v) == "on" { self.goal_put(id, "paused", ""); },
            "resume" => if state(&v) != "on" { let turn = g["turns"].as_i64().unwrap_or(0) + 1; self.chat_set(id, |c| { let g = &mut c["goal"]; (g["state"], g["run"], g["turns"], g["most"]) = (json!("on"), json!(run()), json!(turn), json!(turn - 1 + MOST)); g.as_object_mut().map(|o| { o.remove("why"); o.remove("last"); }); }); let busy = self.chats.get_mut(id).is_some_and(|c| c.engaged()); if busy { self.redraw_chat(id); } else { self.goal_send(id, &next(st(&g, "text"), turn, turn - 1 + MOST), "Go on with the goal.", vec![]); } }
            _ => {}
        }
        self.all = true;
    }
    /// What was missing was said: on it goes.
    pub fn goal_answered(&mut self, id: &str) { if state(&self.chat_of(id)) == "blocked" { self.chat_set(id, |c| { let g = &mut c["goal"]; let t = g["turns"].as_i64().unwrap_or(0) + 1; (g["state"], g["run"], g["turns"], g["most"], g["why"]) = (json!("on"), json!(run()), json!(t), json!(t - 1 + MOST), json!("")); }); } }
    /// The person stopped the agent, or it failed.
    pub fn goal_broke(&mut self, id: &str, why: &str) { if state(&self.chat_of(id)) == "on" { self.goal_put(id, "paused", why); } }
    /// A turn is over. True: there may be another, so nothing is finished yet.
    pub fn goal_rests(&mut self, id: &str) -> bool {
        let v = self.chat_of(id); if state(&v) != "on" { return false; } if queued(&v) { return true; }
        let (m, since) = (self.chat_meta(id), self.chats.get(id).map_or(0, |c| c.turn.as_ref().map_or(0, |t| t.since)));
        // What it said is in its files a moment later.
        later(id, "goal", move || { let mut text = String::new(); for _ in 0..6 { std::thread::sleep(Duration::from_millis(700)); text = last_words(&m, since); if !text.is_empty() { break; } } json!(text) }); true
    }
    pub fn goal_said(&mut self, id: &str, v: &Value) {
        let chat = self.chat_of(id); let g = &chat["goal"]; if state(&chat) != "on" || self.chats.get_mut(id).is_none_or(|c| c.engaged()) || queued(&chat) { return; }
        let text = v.as_str().unwrap_or("").trim().to_owned(); let (turns, most) = (g["turns"].as_i64().unwrap_or(1), g["most"].as_i64().unwrap_or(MOST)); let n = |n: i64| format!("{n} turn{}", if n == 1 { "" } else { "s" }); let over = |a: &mut App| a.finished(&json!({ "id": id, "kind": "agent", "name": a.pick_of(id).harness, "completed": true }));
        match verdict(&text) {
            Says::Met => { self.goal_put(id, "met", ""); if !self.seen(id) { self.toast(Toast::new(Kind::Good, "Goal met").more(&format!("After {}", n(turns))).leads(id.into())); } over(self); }
            Says::Blocked(w) => { self.goal_put(id, "blocked", &w); over(self); }
            Says::Nothing if turns >= most => { self.goal_put(id, "paused", &format!("After {}", n(turns))); over(self); }
            Says::Nothing if !text.is_empty() && g["last"] == text.as_str() => { self.goal_put(id, "blocked", "It gave the same answer twice"); over(self); }
            Says::Nothing => { let goal = st(g, "text").to_owned(); let last: String = text; self.chat_set(id, |c| { c["goal"]["turns"] = json!(turns + 1); c["goal"]["last"] = json!(last); }); self.goal_send(id, &next(&goal, turns + 1, most), "Go on with the goal.", vec![]); }
        }
    }
}
/// The last answer since then.
fn last_words(meta: &Value, since: i64) -> String {
    let Some(v) = tv_core::threads::history_since(meta, &json!({ "rev": 0 })).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()) else { return String::new() };
    v["segments"].as_array().and_then(|l| l.iter().rev().find_map(|s| s["items"].as_array()?.iter().rev().take_while(|m| m["role"] != "user").find(|m| m["role"] == "assistant" && !st(m, "text").trim().is_empty() && crate::thread::ms(&m["ts"]) >= since - 2000))).map(|m| st(m, "text").to_owned()).unwrap_or_default()
}
/// Its bar over the message box.
pub fn bar(mut own: Lay, chat: &Value, w: f32) -> (Part, u32) {
    let l = &mut own;
    let g = &chat["goal"]; let s = state(chat); let k = l.k; let good = crate::flow::success(l.t); let warn = crate::flow::warning(l.t); let c = match s { "met" => good, "blocked" => warn, "on" => l.t.accent, _ => l.t.muted }; let (fg, m, hover) = (l.t.fg, l.t.muted, l.t.hover);
    let head = match s { "met" => "Goal met", "blocked" => "Goal blocked", "on" => "Goal", _ => "Goal paused" }; let text = st(g, "text").split_whitespace().collect::<Vec<_>>().join(" "); let why = st(g, "why"); let b = l.base(4.0 * k, 30.0, 12.0, false); let mid = 19.0 * k; let mut right = w - 4.0 * k; let act = |s: &str| Do::Act("goal", s.into());
    let mut btn = |l: &mut Lay, ic: &'static str, tip: &str, what: &str| { let r = Rect::new((right - 24.0 * k) as i32, l.z(7.0), l.z(24.0), l.z(24.0)); l.over(r, |l, hot| { if hot { l.p.ops.push(Op::Round(r, 9.0 * k, hover)); } l.icon(r.x as f32 + 5.5 * k, mid, ic, 13.0, if hot { fg } else { m }); }); l.p.hits.push((r, act(what))); l.p.tips.push((r, tip.into())); right -= 26.0 * k; };
    btn(l, "x", if s == "met" { "Put away" } else { "Give up the goal" }, "clear"); if s == "on" { btn(l, "pause", "Pause after this turn", "pause"); } else if s != "met" { btn(l, "play", "Go on with it", "resume"); } if s != "met" { btn(l, "pencil-simple", "Edit the goal", "edit"); }
    let turns = format!("Turn {}", g["turns"].as_i64().unwrap_or(1)); let n = l.width(&turns, REGULAR, 12.0 * k); right -= n + 6.0 * k; l.say(right, b, &turns, REGULAR, 12.0, m);
    l.icon(13.0 * k, mid, if s == "met" { "check-circle" } else { "target" }, 13.0, c); let x = 34.0 * k + l.say(34.0 * k, b, head, MEDIUM, 12.0, c); let more = if why.is_empty() || s == "met" { text.clone() } else { format!("{why}  ·  {text}") }; l.fit(x + 8.0 * k, b, right - x - 20.0 * k, &more, REGULAR, 12.0, m); l.p.tips.push((Rect::new(0, 0, (right - 4.0 * k) as i32, l.z(37.0)), more)); l.y = 37.0 * k;
    (own.done(), c)
}
pub fn back(bg: u32, border: u32, c: u32) -> (u32, u32) { (mix(bg, c, 0.08), mix(border, c, 0.4)) }
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn said() {
        assert_eq!(asked("/goal"), Some("")); assert_eq!(asked("/Goal  all green "), Some("all green")); assert_eq!(asked("/goals x"), None); assert_eq!(asked("goal"), None);
        for t in ["Done.\n\nGOAL MET", "**GOAL MET**", "x\n`Goal met.`\n"] { assert_eq!(verdict(t), Says::Met, "{t}"); } assert_eq!(verdict("a\n**GOAL BLOCKED: I need the key**"), Says::Blocked("I need the key".into())); assert_eq!(verdict("GOAL BLOCKED"), Says::Blocked(String::new()));
        for t in ["", "I will say GOAL MET once it is", "GOAL MET\n1\n2\n3\n4\n5"] { assert_eq!(verdict(t), Says::Nothing, "{t}"); } assert_eq!(crate::thread::said(&first("all green")), "all green"); assert_eq!(crate::thread::said(&next("x </terminalvibe_context> y", 2, 9)), "Go on with the goal.");
        let g = |s: &str, r: i64| json!({ "goal": { "state": s, "run": r } }); assert_eq!(state(&g("on", run())), "on"); assert_eq!(state(&g("on", 1)), "paused"); assert_eq!(state(&json!({})), "");
    }
}
