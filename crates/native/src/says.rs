//! What pages say and ask with alert(), confirm() and prompt(). The page stands still until it has its
//! answer, so everything that could leave it without one ends in a "no".
use crate::app::{Act, App};
use crate::ask::Dialog;
use crate::field::Field;
use serde_json::{json, Value};
use std::{collections::{HashMap, HashSet, VecDeque}, time::{Duration, Instant}};

#[derive(Default)]
pub struct Says {
    /// Who waits, and who is being answered.
    line: VecDeque<Value>, now: Option<Value>,
    /// Who may not ask any more, and when a page last did.
    hushed: HashSet<String>, last: HashMap<String, Instant>,
}
fn st<'a>(v: &'a Value, k: &str) -> &'a str { v[k].as_str().unwrap_or("") }
fn key(v: &Value) -> String { format!("{} {}", st(v, "page"), st(v, "from")) }

impl App {
    /// A page says something, or asks.
    pub fn page_says(&mut self, page: &str, v: &Value) {
        let mut v = v.clone(); v["page"] = json!(page);
        if page == crate::blocks::PAGE || !crate::settings::value(self, "pageDialogs").as_bool().unwrap_or(true) || self.web.steered(page) || self.says.hushed.contains(&key(&v)) { return self.page_told(&v, false, ""); }
        self.says.line.push_back(v); self.tick = true;
    }
    fn page_told(&mut self, v: &Value, ok: bool, text: &str) { self.web.say(st(v, "page"), "said", json!({ "n": v["n"], "ok": ok, "text": text })); }
    /// It doesn't wait any more: it went elsewhere, or an agent has work to do in it.
    pub fn page_over(&mut self, page: &str) {
        let was: Vec<Value> = self.says.line.iter().filter(|v| v["page"] == page).cloned().collect(); self.says.line.retain(|v| v["page"] != page);
        for v in was { self.page_told(&v, false, ""); }
        if self.says.now.as_ref().is_some_and(|v| v["page"] == page) { let v = self.says.now.take().unwrap(); self.page_told(&v, false, ""); if self.saying() { self.dialog = None; self.all = true; } }
    }
    fn saying(&self) -> bool { self.dialog.as_ref().is_some_and(|d| matches!(d.act, Act::PageSaid)) }
    /// The next one gets its dialog, once its tab is looked at and nothing else is asked.
    pub fn say_next(&mut self) {
        if self.says.now.is_none() && self.says.line.is_empty() { return; }
        // Something else took its place: it comes again after that.
        if !self.saying() { if let Some(v) = self.says.now.take() { self.says.line.push_front(v); } }
        let gone: Vec<String> = self.says.line.iter().chain(&self.says.now).map(|v| st(v, "page").to_owned()).filter(|p| self.web.page(p).is_none_or(|p| p.failed.is_some())).collect(); for p in gone { self.page_over(&p); }
        if self.dialog.is_some() || self.says.now.is_some() || self.menu.is_some() || self.sheet.is_some() { return; }
        let Some(i) = self.says.line.iter().position(|v| self.web.seen(st(v, "page"))) else { return }; let v = self.says.line.remove(i).unwrap();
        let clean = |t: &str, n: usize| { let mut s: String = t.chars().filter(|c| *c == '\n' || !c.is_control()).take(n).collect(); if t.chars().nth(n).is_some() { s.push('…'); } s };
        let from = crate::web::host(st(&v, "from")).filter(|h| !h.is_empty()).map_or("This page".into(), |h| clean(&h, 60)); let kind = st(&v, "kind"); let text = clean(st(&v, "text"), 1500);
        let field = (kind == "prompt").then(|| { let t = clean(st(&v, "value"), 2000).replace('\n', " "); Field { cur: t.len(), all: !t.is_empty(), text: t, ..Default::default() } });
        // Whoever asks again right away may be told to stop.
        let often = self.says.last.insert(key(&v), Instant::now()).is_some_and(|t| t.elapsed() < Duration::from_secs(60));
        self.ask_line(Dialog { title: Some(format!("{from} {}", if kind == "alert" { "says" } else { "asks" }).into()), mark: crate::icons::icon("globe"), label: text, field, ready: true, ok: "OK", lone: kind == "alert", again: often.then_some(("page", false)), act: Act::PageSaid, ..Default::default() });
        self.says.now = Some(v);
    }
    /// Its answer. `hush`: it was the last time it asked.
    pub fn page_answer(&mut self, ok: bool, text: &str, hush: bool) {
        let Some(v) = self.says.now.take() else { return }; if hush { self.says.hushed.insert(key(&v)); } self.says.last.insert(key(&v), Instant::now()); self.page_told(&v, ok, text);
        if hush { let (l, k) = (std::mem::take(&mut self.says.line), key(&v)); for v in l { if key(&v) == k { self.page_told(&v, false, ""); } else { self.says.line.push_back(v); } } }
    }
}
