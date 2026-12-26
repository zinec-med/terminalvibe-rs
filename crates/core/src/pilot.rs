//! The browser pilot: takes a goal and drives a page to it, as fast as a model can think. One small model session stays
//! open, gets the page pushed after every turn (first whole, then what changed) and answers in plain action lines, each of
//! which runs while the next one is still being written. Used by delegate_task browser:true and by the browser's own
//! command bar.
use crate::chat::{self, spawn_group, Proc};
use crate::transcript::{first, short as clip, text, truthy};
use crate::util::*;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Draws, and tells what is drawn.
const DRAW: &str = include_str!("../data/page/draw.js");
const SYSTEM: &str = include_str!("../data/agents/pilot.txt");

// ── The action language ──
#[derive(Clone, Debug, PartialEq)]
pub enum Act { Step(Value), Go(String), Nav(String), Until(String), Look, See, Find(String), Js(String), Say(String), Ask(String), Done(String), /** done when "words": the end, once these show up. */ When(String, String), /** The lines that were offered. */ Same, /** Something on a canvas. */ Draw(Value), Bad(String) }
/// "text with \" and \n" at the start: the value, and what follows.
fn quoted(s: &str) -> Option<(String, &str)> {
    let m = re!(r#"^\s*"((?:[^"\\]|\\(?s:.))*)""#).captures(s).or_else(|| re!("^\\s*“([^”]*)”").captures(s))?;
    let t = re!(r"\\(.)").replace_all(&m[1], |c: &regex::Captures| match &c[1] { "n" => "\n".into(), "t" => "\t".into(), x => x.to_owned() }).into_owned();
    Some((t, &s[m[0].len()..]))
}
/// <it> at the start.
fn target<'a>(s: &'a str, scale: f64) -> Option<(Value, &'a str)> {
    let s = s.trim_start();
    if let Some(m) = re!(r"^\[?((?:f\d)?[a-z]\d+)\]?(\s|$)").captures(s) { return Some((json!({ "ref": m[1] }), &s[m[0].len() - m[2].len()..])); }
    if let Some(m) = re!(r"^(\d+(?:\.\d+)?)\s*,\s*(\d+(?:\.\d+)?)").captures(s) {
        let px = |i: usize| (m[i].parse::<f64>().unwrap_or(0.0) / scale + 0.5).floor() as i64;
        return Some((json!({ "x": px(1), "y": px(2) }), &s[m[0].len()..]));
    }
    quoted(s).filter(|q| !q.0.trim().is_empty()).map(|q| (json!({ "text": q.0.trim() }), q.1))
}
/// draw rect 100,100 200x80 "Login" fill blue · arrow "Login" "Home" · pen 10,10 20,30 …
fn drawing(rest: &str, scale: f64) -> Res<Value> {
    let m = re!(r"(?i)^(rect|rectangle|box|square|ellipse|circle|diamond|line|polygon|arrow|text|pen|path|erase|clear)\b\s*((?s:.*))$").captures(rest).ok_or("draw needs one of: rect, ellipse, diamond, line, arrow, text, pen, erase, clear")?;
    let kind = match &*m[1].to_lowercase() { "rectangle" | "box" | "square" => "rect", "circle" => "ellipse", "polygon" => "polygon", "path" => "pen", k => ["rect", "ellipse", "diamond", "line", "arrow", "text", "pen", "erase", "clear"].into_iter().find(|x| *x == k).unwrap() };
    let mut s = json!({ "kind": if kind == "polygon" { "line" } else { kind }, "line": clip(&format!("draw {rest}"), 100) });
    if kind == "polygon" { s["closed"] = true.into(); }
    let (mut words, mut left): (Vec<String>, String) = (vec![], String::new());
    let mut t = &m[2];
    while let Some(i) = t.find(['"', '“']) { left += &t[..i]; left.push(' '); let (w, after) = quoted(&t[i..]).ok_or("a quote is not closed")?; words.push(w); t = after; }
    left += t;
    let num = |x: &str| x.parse::<f64>().unwrap_or(0.0) / scale;
    if let Some(d) = re!(r"(\d+(?:\.\d+)?)\s*[x×]\s*(\d+(?:\.\d+)?)").captures(&left) { (s["w"], s["h"]) = (num(&d[1]).into(), num(&d[2]).into()); }
    let left = re!(r"\d+(?:\.\d+)?\s*[x×]\s*\d+(?:\.\d+)?").replace(&left, " ").into_owned();
    let at: Vec<Value> = re!(r"(-?\d+(?:\.\d+)?)\s*,\s*(-?\d+(?:\.\d+)?)").captures_iter(&left).map(|p| json!([num(&p[1]), num(&p[2])])).collect();
    let left = re!(r"-?\d+(?:\.\d+)?\s*,\s*-?\d+(?:\.\d+)?").replace_all(&left, " ").to_lowercase();
    if let Some(f) = re!(r"\bfill(?:ed)?(?:\s+with)?[\s:=]+(#[0-9a-f]{3,8}|[a-z]+)").captures(&left) { s["fill"] = f[1].into(); }
    let left = re!(r"\bfill(?:ed)?(?:\s+with)?[\s:=]+(#[0-9a-f]{3,8}|[a-z]+)").replace_all(&left, " ").into_owned();
    if let Some(c) = re!(r"#[0-9a-f]{3,8}\b|\b(?:black|gr[ae]y|white|red|pink|purple|blue|cyan|teal|green|yellow|orange|brown)\b").find(&left) { s["color"] = c.as_str().into(); }
    if let Some(n) = re!(r"(?:^|\s)(\d{1,3})(?:px)?(?:\s|$)").captures(&left) { s["size"] = n[1].parse::<f64>().unwrap_or(20.0).into(); }
    for (w, k) in [("thick", "thick"), ("thin", "thin"), ("dashed", "dashed"), ("round", "round"), ("curved", "curved"), ("closed", "closed")] { if left.contains(w) { s[k] = true.into(); } }
    let need = match kind { "rect" | "ellipse" | "diamond" => if at.is_empty() || s["w"].is_null() { Some("x,y and WxH") } else { None }, "text" => if at.is_empty() || words.is_empty() { Some("x,y and \"text\"") } else { None }, "arrow" if at.is_empty() && words.len() > 1 => { (s["from"], s["to"]) = (words.remove(0).into(), words.remove(0).into()); None } "line" | "arrow" | "pen" | "polygon" => if at.len() < 2 { Some("two or more places x,y") } else { None }, "erase" => if words.is_empty() { Some("the text of what goes") } else { None }, _ => None };
    if let Some(n) = need { return Err(format!("draw {kind} needs {n}")); }
    if !at.is_empty() { s["at"] = at.into(); }
    if let Some(w) = words.into_iter().next() { s["text"] = w.into(); }
    Ok(s)
}
pub fn parse(line: &str, scale: f64) -> Option<Act> {
    let s = re!(r"^(?:[-*•]\s+|\d+[.)]\s+)").replace(line.trim(), "");
    let s = s.trim_matches('`');
    if s.is_empty() || s.starts_with("//") { return None; }
    let Some(m) = re!(r"(?i)^([a-z]+)\b:?\s*((?s:.*))$").captures(s) else { return Some(Act::Bad(format!("not an action: {}", s.chars().take(80).collect::<String>()))) };
    let (verb, rest) = (m[1].to_lowercase(), m.get(2).unwrap().as_str().trim());
    let need = || target(rest, scale).ok_or_else(|| format!("{verb} needs an id like c5 or a name in quotes"));
    let words = || quoted(rest).filter(|q| q.1.trim().is_empty()).map_or_else(|| rest.to_owned(), |q| q.0);
    let field = |t: Value| if truthy(&t["text"]) { json!({ "label": t["text"] }) } else { t }; // a field goes by its label
    let run = || -> Res<Act> {
        Ok(match &*verb {
            "go" | "open" => {
                let w = words();
                let mut u = w.strip_prefix('<').unwrap_or(&w).strip_suffix('>').map(str::to_owned).unwrap_or_else(|| w.strip_prefix('<').unwrap_or(&w).to_owned());
                if !re!(r"(?i)^https?://").is_match(&u) { u = format!("{}{u}", if re!(r"^(localhost|127\.|\[::1\])").is_match(&u) { "http://" } else { "https://" }); }
                Act::Go(url::Url::parse(&u).map_err(|_| "Invalid URL")?.into())
            }
            "click" | "dblclick" | "rightclick" | "hover" => { let t = need()?.0; Act::Step(if verb == "rightclick" { json!({ "action": "click", "button": "right", "target": t }) } else { json!({ "action": verb, "target": t }) }) }
            "type" | "fill" | "paste" => {
                // type "text": where the cursor is. type "Name" "text": into the field called Name.
                let (t, q) = match target(rest, scale).and_then(|(t, r)| Some((t, quoted(r)?))) { Some((t, q)) => (Some(field(t)), q), None => (None, quoted(rest).ok_or("type needs its text in quotes")?) };
                let mut s = json!({ "action": if verb == "paste" { "paste" } else { "type" }, "text": q.0 });
                if let Some(t) = t { s["target"] = t; }
                if verb != "paste" && re!(r"(?i)^\s*enter\b").is_match(q.1) { s["submit"] = true.into(); }
                Act::Step(s)
            }
            "press" => {
                let w = words();
                let x = re!(r"(?i)^(.*?)\s+x(\d{1,2})$").captures(&w);
                let key = x.as_ref().map_or(&*w, |x| x.get(1).unwrap().as_str()).trim();
                if key.is_empty() { return Err("press needs a key".into()); }
                let mut s = json!({ "action": "press", "key": key });
                if let Some(x) = &x { s["repeat"] = x[2].parse::<u32>().unwrap_or(1).min(50).into(); }
                Act::Step(s)
            }
            "select" => { let (t, r) = need()?; Act::Step(json!({ "action": "select", "target": field(t), "label": quoted(r).ok_or("select needs the option in quotes")?.0 })) }
            "check" | "uncheck" => Act::Step(json!({ "action": "check", "target": field(need()?.0), "checked": verb == "check" })),
            "scroll" => {
                if let Some(q) = re!(r"(?i)^until\b").find(rest).and_then(|m| quoted(&rest[m.end()..])) { return Ok(Act::Until(q.0)); }
                let t = target(rest, scale);
                let way = re!(r"(?i)\b(down|up|top|bottom)\b").captures(t.as_ref().map_or(rest, |t| t.1)).map(|m| m[1].to_lowercase());
                if let (Some(t), None) = (&t, &way) { return Ok(Act::Step(json!({ "action": "scroll", "target": t.0 }))); }
                let mut s = json!({ "action": "wheel", "dy": match way.as_deref() { Some("up") => -700, Some("top") => -30000, Some("bottom") => 30000, _ => 700 }, "dx": 0 });
                if let Some(t) = t { s["target"] = t.0; }
                Act::Step(s)
            }
            "drag" => { let (t, r) = need()?; Act::Step(json!({ "action": "drag", "target": t, "to": target(&re!(r"(?i)^\s*(to|->|→)\s*").replace(r, ""), scale).ok_or("drag needs: drag <it> to <it>")?.0 })) }
            "wait" => Act::Step(json!({ "action": "waitFor", "target": { "text": words() }, "timeoutMs": 10000 })),
            "back" | "forward" | "reload" => Act::Nav(verb.clone()),
            "look" => Act::Look, "see" => Act::See, "find" => Act::Find(words()), "js" => Act::Js(rest.into()), "say" => Act::Say(words()), "ask" => Act::Ask(words()),
            // Words to wait for, and nothing said of them: they are the answer.
            "done" if re!(r#"(?i)^(?:when|if|once)\s+["“][^"”]+["”]\s*$"#).is_match(rest) => { let w = quoted(&rest[rest.find(['"', '“']).unwrap()..]).map_or_else(String::new, |q| q.0.trim().to_owned()); Act::When(w.clone(), format!("The page shows “{w}”.")) }
            "done" => match re!(r"(?i)^(?:when|if|once)\b").find(rest).and_then(|m| quoted(&rest[m.end()..])).filter(|q| !q.0.trim().is_empty() && !q.1.trim().is_empty()) { Some((w, t)) => Act::When(w.trim().into(), t.trim().trim_start_matches([':', '-', '—', ' ']).into()), None => Act::Done(words()) },
            "same" => Act::Same,
            "draw" => Act::Draw(drawing(rest, scale)?),
            _ => Act::Bad(format!("unknown action \"{verb}\"")),
        })
    };
    Some(run().unwrap_or_else(Act::Bad))
}

/// What changed on the page, line by line, and how many lines did.
pub fn diff(before: &str, after: &str) -> (String, usize) {
    let (a, b): (Vec<&str>, Vec<&str>) = (before.split('\n').collect(), after.split('\n').collect());
    let from = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[from..].iter().rev().zip(b[from..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (a, over, b) = (&a[from..a.len() - tail], if from > 0 { Some(b[from - 1]) } else { None }, &b[from..b.len() - tail]);
    let (n, m) = (a.len(), b.len());
    if n * m > 1_000_000 { return (after.into(), n + m); } // another page, really
    // Longest common run, in order: a card moved to another column is a change even if its line is the same.
    let w = m + 1;
    let mut len = vec![0u16; (n + 1) * w];
    for i in (0..n).rev() { for j in (0..m).rev() { len[i * w + j] = if a[i] == b[j] { len[(i + 1) * w + j + 1] + 1 } else { len[(i + 1) * w + j].max(len[i * w + j + 1]) }; } }
    let (mut out, mut i, mut j, mut changed, mut gone, mut inside) = (vec![], 0, 0, 0, 0, false);
    let head = |s: &str, n: usize| s.chars().take(n).collect::<String>();
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] { i += 1; j += 1; inside = false; continue; }
        // Where it is: the line above it, unless that one is new or gone too.
        if !inside { if let Some(l) = if j > 0 { Some(b[j - 1]) } else { over } { out.push(format!("  after: {}", head(l, 90))); } }
        inside = true;
        changed += 1;
        if j < m && (i >= n || len[i * w + j + 1] > len[(i + 1) * w + j]) { out.push(format!("+ {}", b[j])); j += 1; }
        else if a[i].starts_with('…') || { gone += 1; gone > 25 } { i += 1; }
        else { out.push(format!("- {}", head(a[i], 100))); i += 1; }
    }
    if gone > 25 { out.push(format!("- … {} more lines gone", gone - 25)); }
    (out.join("\n"), changed)
}

fn read_opts(more: Value) -> Value { let mut r = json!({ "outline": true, "noText": true, "maxLinks": 0, "maxControls": 0, "maxChars": 9000 }); for (k, v) in more.as_object().into_iter().flatten() { r[k] = v.clone(); } r }
/// Nothing to work with yet: a spinner, or a frame without its content.
fn thin(s: &Value) -> bool {
    s["outline"].as_str().is_some_and(|o| { let n = o.chars().count(); (n < 400 && re!(r"(?im)^(loading\b.{0,30}|please wait\b.{0,30}|just a moment\b.{0,30}|…|\.\.\.)$").is_match(o)) || (n < 12 && !re!(r"\[(f\d)?[cl]\d").is_match(o)) })
}
/// Where a ref stands: "[c5" and no more digits after it.
fn at_ref(l: &str, r: &str) -> Option<usize> { let k = format!("[{r}"); l.match_indices(&k).map(|m| m.0 + k.len()).find(|i| !l[*i..].starts_with(|c: char| c.is_alphanumeric() || c == '_')) }
/// The line a ref stands in, without what may differ between two drawings of the same thing.
fn line_of(outline: &str, r: &str) -> Option<String> { let l = outline.split('\n').find(|l| at_ref(l, r).is_some())?; Some(re!(r"\[(?:f\d)?[cl]\d+").replace_all(l, "[").replace(" focused]", "]")) }
/// What a ref is called, for the card beside the cursor.
fn name_of(outline: &str, r: &str) -> String {
    let Some(m) = outline.split('\n').find_map(|l| { let i = at_ref(l, r)?; Some(l[i..].split(']').next().unwrap().trim()) }).filter(|m| !m.is_empty()) else { return String::new() };
    if let Some(q) = re!(r#"^\w+ "([^"]*)""#).captures(m).filter(|q| !q[1].is_empty()) { return clip(&q[1], 60); }
    let m = re!(r"^(tab|option|menuitem|switch|combobox) ").replace(m, "");
    let m = re!(r" (disabled|selected|focused|open|closed|pressed)$").replace(&m, "");
    clip(&re!(r"^\W{1,3} \((.+)\)$").replace(&m, "$1"), 60) // "+ (Add lamp)" is "Add lamp"
}
/// A step for people: "Clicking Add", not "click c5".
fn human(it: &Act) -> String {
    match it {
        Act::Go(u) => format!("Opening {}", url::Url::parse(u).ok().and_then(|u| Some(format!("{}{}", u.host_str()?, u.port().map(|p| format!(":{p}")).unwrap_or_default()))).unwrap_or_default()),
        Act::Nav(n) => match &**n { "back" => "Going back", "reload" => "Reloading", _ => "Going forward" }.into(),
        Act::Draw(s) => { let t = text(&s["text"]); let t = if t.is_empty() { text(&s["to"]) } else { t }; if s["kind"] == "clear" || s["kind"] == "erase" { "Erasing".into() } else { format!("Drawing {}", if t.is_empty() { format!("{} {}", if s["kind"] == "ellipse" || s["kind"] == "arrow" { "an" } else { "a" }, match s["kind"].as_str() { Some("pen") => "stroke", Some("rect") => "box", k => k.unwrap_or("shape") }) } else { format!("“{}”", clip(&t, 40)) }) } }
        Act::Until(w) => format!("Looking for {}", clip(w, 60)),
        Act::Step(s) => {
            let (a, t) = (s["action"].as_str().unwrap_or(""), &s["target"]);
            let what = match a { "type" | "paste" => format!("“{}”", clip(&re!(r"\s+").replace_all(&text(&s["text"]), " "), 48)), "press" => text(&s["key"]), "select" => text(&s["label"]), _ => ["name", "text", "label"].iter().map(|k| text(&t[*k])).find(|n| !n.is_empty()).unwrap_or_default() };
            let v = match a { "check" if s["checked"] == false => "Unticking", "click" => "Clicking", "dblclick" => "Opening", "hover" => "Pointing at", "type" => "Typing", "paste" => "Pasting", "select" => "Choosing", "check" => "Ticking", "press" => "Pressing", "drag" => "Moving", "scroll" | "wheel" => "Scrolling", "waitFor" => "Waiting for", a => a };
            if what.is_empty() { v.into() } else { format!("{v} {}", clip(&what, 60)) }
        }
        _ => String::new(),
    }
}

// ── Claude Code as the brain: one headless process that stays up between turns and tasks ──
enum Said { Text(String), End(Option<String>) }
#[derive(Clone, Default)]
/// `harness`: "" is Claude Code. `effort`: "" is as little as it can, "default" the model's own.
pub struct How { pub bin: String, pub args: Vec<String>, pub env: Env, pub cwd: String, pub model: String, pub keep: bool, pub harness: String, pub effort: String, pub tier: Value }
type OnSession = Box<dyn Fn(&str) + Send + Sync>;
pub struct Brain { how: How, on_session: Option<OnSession>, st: Mutex<Mind> }
#[derive(Default)]
struct Mind { proc: Option<Proc>, other: Option<Arc<Other>>, pid: Option<i32>, sees: bool, tx: Option<Sender<String>>, run: u64, used: f64, asked: bool, waiting: Option<Sender<Said>>, interrupted: bool }
/// It starts without the user's settings (hooks, plugins, instructions: slow, and none of it about the page), but another
/// provider's address and key may be set there.
fn settings_env(env: &Env) -> Env {
    let d = env.get("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()).map(Into::into).unwrap_or_else(|| home().join(".claude"));
    crate::config::read_json(&d.join("settings.json")).and_then(|v| Some(v["env"].as_object()?.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str().filter(|_| re!(r"^(ANTHROPIC_|CLAUDE_CODE_USE_|AWS_|CLOUD_ML_|HTTPS?_PROXY)").is_match(k))?.to_owned()))).collect())).unwrap_or_default()
}
/// An agent other than Claude Code, which takes a while to start.
#[derive(Default)]
struct Other { got: Mutex<Option<Res<chat::Shared>>>, bell: Condvar }
impl Other { fn wait(&self) -> Res<chat::Shared> { self.bell.wait_while(self.got.lock().unwrap(), |g| g.is_none()).unwrap().clone().unwrap() } }
/// What the others are told on top: they come with tools and manners of their own.
const PLAIN: &str = "\n\nYou have no tools here, and need none: do not call any, do not read or write files. Your whole reply is action lines.";
/// Agents that only answer one question at a time: they are shown everything again with each.
fn single(h: &str) -> bool { matches!(h, "cursor-agent" | "copilot" | "amp" | "qwen" | "aider") }
impl Brain {
    fn claude(&self) -> bool { matches!(&*self.how.harness, "" | "claude") }
    pub fn forgets(&self) -> bool { single(&self.how.harness) }
    /// Starts another agent, off this thread.
    fn wake(self: &Arc<Self>, m: &mut Mind) {
        if m.other.is_some() || self.forgets() { return; }
        let o = Arc::new(Other::default());
        (m.other, m.asked, m.used) = (Some(o.clone()), false, 0.0);
        let (h, ear, over) = (self.how.clone(), Arc::downgrade(self), Arc::downgrade(self));
        let mine = { let o = Arc::downgrade(&o); move |b: &Brain| { let m = b.st.lock().unwrap(); m.other.as_ref().is_some_and(|x| Arc::downgrade(x).ptr_eq(&o)) } };
        let still = mine.clone();
        let hears: chat::Ear = Arc::new(move |t| if let Some(b) = ear.upgrade().filter(|b| still(b)) { let mut m = b.st.lock().unwrap(); m.used += t.len() as f64 / 4.0; if let Some(w) = m.waiting.as_ref().filter(|_| !m.interrupted) { let _ = w.send(Said::Text(t.into())); } });
        let ends: chat::Over = Arc::new(move |e| if let Some(b) = over.upgrade().filter(|b| mine(b)) { let mut m = b.st.lock().unwrap(); let e = e.filter(|_| !m.interrupted); if let Some(w) = m.waiting.take() { let _ = w.send(Said::End(e)); } });
        let me = Arc::downgrade(self);
        std::thread::spawn(move || {
            let access = match &*h.harness { "zcode" => "plan", _ => "default" };
            let r = chat::aside(&h.harness, &h.bin, &h.cwd, &json!({ "model": if h.model.is_empty() { "default" } else { &h.model }, "effort": if h.effort.is_empty() { "default" } else { &h.effort }, "access": access, "serviceTier": h.tier }), &format!("{SYSTEM}{PLAIN}"), hears, ends);
            // Never the one lock inside the other: its words come under the session's.
            let about = r.as_ref().ok().map(|s| (chat::aside_pid(s), chat::aside_sees(s)));
            // Closed while it started?
            let keep = me.upgrade().is_some_and(|b| { let mut m = b.st.lock().unwrap(); let mine = m.other.as_ref().is_some_and(|x| Arc::ptr_eq(x, &o)); if let (true, Some(x)) = (mine, about) { (m.pid, m.sees) = x; } if mine && r.is_err() { m.other = None; } mine });
            if let (false, Ok(s)) = (keep, &r) { chat::aside_stop(s.clone()); }
            *o.got.lock().unwrap() = Some(if keep { r } else { r.and(Err("Stopped".into())) });
            o.bell.notify_all();
        });
    }
    /// The same for the others: words and pictures apart, and what they are told first in front of it.
    fn ask_other(self: &Arc<Self>, content: Value, tx: Sender<Said>) {
        let (mut words, mut pictures) = (String::new(), vec![]);
        match &content { Value::Array(l) => for b in l { if b["type"] == "image" { pictures.push(json!({ "mediaType": b["source"]["media_type"], "data": b["source"]["data"] })); } else { words += &text(&b["text"]); } }, c => words = text(c) }
        let mut m = self.st.lock().unwrap();
        self.wake(&mut m);
        let (first, other) = (!m.asked, m.other.clone());
        (m.asked, m.interrupted, m.waiting) = (true, false, Some(tx));
        m.used += words.len() as f64 / 4.0;
        m.run += 1;
        let run = m.run;
        drop(m);
        let me = self.clone();
        std::thread::spawn(move || {
            // The word that ends this turn, unless something else has.
            let end = |e: Option<String>| { let mut m = me.st.lock().unwrap(); if m.run != run { return; } let e = e.filter(|_| !m.interrupted); if let Some(w) = m.waiting.take() { let _ = w.send(Said::End(e)); } };
            let Some(o) = other else {
                if !pictures.is_empty() { words = format!("(You can't be shown pictures here: go by the text.)\n\n{words}"); }
                let h = &me.how;
                let told = |p: i32| { let mut m = me.st.lock().unwrap(); if m.run == run && !m.interrupted { m.pid = Some(p); } else { unsafe { crate::sys::libc::kill(p, crate::sys::libc::SIGTERM); } } };
                let r = crate::agentcli::bare(&h.harness, &format!("{SYSTEM}{PLAIN}\n\n{words}"), &h.model, &h.env, std::path::Path::new(&h.cwd), told);
                { let mut m = me.st.lock().unwrap(); if m.run != run { return; } m.pid = None; if let (Ok(t), Some(w), false) = (&r, &m.waiting, m.interrupted) { let _ = w.send(Said::Text(format!("{t}\n"))); } }
                return end(r.err());
            };
            let s = match o.wait() { Ok(s) => s, Err(e) => return end(Some(e)) };
            { let m = me.st.lock().unwrap(); if m.run != run || m.interrupted { drop(m); return end(None); } }
            // Codex and OpenCode keep their instructions apart.
            if first && !matches!(&*me.how.harness, "codex" | "opencode") { words = format!("{SYSTEM}{PLAIN}\n\n{words}"); }
            if !pictures.is_empty() && !me.st.lock().unwrap().sees { pictures.clear(); words = format!("(This agent can't be shown pictures: go by the text.)\n\n{words}"); }
            chat::aside_send(&s, words, &pictures);
        });
    }
    pub fn new(mut how: How, on_session: Option<OnSession>) -> Arc<Brain> { if how.model.is_empty() && matches!(&*how.harness, "" | "claude") { how.model = "sonnet".into(); } Arc::new(Brain { how, on_session, st: Default::default() }) }
    pub fn pid(&self) -> Option<i32> { let m = self.st.lock().unwrap(); m.proc.as_ref().map(|p| p.pid).or(m.pid) }
    pub fn warm(self: &Arc<Self>) -> Option<String> {
        let mut m = self.st.lock().unwrap();
        if m.proc.is_some() { return None; }
        if !self.claude() { self.wake(&mut m); return None; }
        let h = &self.how;
        let mut args = h.args.clone();
        args.extend(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages"].map(Into::into));
        if !h.keep { args.push("--no-session-persistence".into()); }
        args.extend(["--strict-mcp-config", "--setting-sources", "", "--tools", "", "--model", &h.model, "--system-prompt", SYSTEM].map(Into::into));
        if h.effort != "default" { args.extend(["--effort".into(), if h.effort.is_empty() { "low".into() } else { h.effort.clone() }]); }
        let mut env = settings_env(&h.env);
        env.extend(h.env.clone());
        env.insert("CLAUDECODE".into(), String::new());
        if matches!(&*h.effort, "" | "low") { env.insert("MAX_THINKING_TOKENS".into(), "0".into()); }
        m.run += 1;
        let (run, on, off) = (m.run, Arc::downgrade(self), Arc::downgrade(self));
        let line = move |l: &[u8]| if let (Some(b), Ok(e)) = (on.upgrade(), serde_json::from_slice::<Value>(l)) { b.event(run, &e); };
        let end = move |e: crate::chat::Exit| if let Some(b) = off.upgrade() {
            let mut m = b.st.lock().unwrap();
            if m.run != run || m.proc.is_none() { return; }
            (m.proc, m.tx) = (None, None);
            if let Some(w) = m.waiting.take() { let _ = w.send(Said::End(Some(e.stderr.trim().rsplit('\n').next().filter(|l| !l.is_empty()).map_or_else(|| format!("Claude Code ended ({})", e.code.map_or("null".into(), |c| c.to_string())), Into::into)))); }
        };
        match spawn_group(&h.bin, &args, Some(Path::new(&h.cwd)), &env, true, true, line, end) {
            Ok((p, tx)) => { (m.proc, m.tx, m.used, m.asked) = (Some(p), tx, 0.0, false); None }
            Err(e) => Some(if e.contains("ENOENT") { "Claude Code was not found".into() } else { e }),
        }
    }
    fn event(&self, run: u64, e: &Value) {
        if e["type"] == "system" && e["subtype"] == "init" { if let (Some(f), Some(id)) = (&self.on_session, e["session_id"].as_str()) { f(id); } }
        let mut m = self.st.lock().unwrap();
        if m.run != run { return; }
        if e["type"] == "stream_event" && e["event"]["delta"]["type"] == "text_delta" { if let Some(w) = m.waiting.as_ref().filter(|_| !m.interrupted) { let _ = w.send(Said::Text(text(&e["event"]["delta"]["text"]))); } }
        else if e["type"] == "result" {
            let Some(w) = m.waiting.take() else { return };
            m.used = ["input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"].iter().filter_map(|k| e["usage"][*k].as_f64()).sum();
            let bad = truthy(&e["is_error"]) && !m.interrupted;
            let _ = w.send(Said::End(bad.then(|| [&e["result"], &e["subtype"]].into_iter().find(|v| truthy(v)).map_or("The model failed".into(), text))));
        }
    }
    fn ask(self: &Arc<Self>, content: Value) -> Receiver<Said> {
        let (tx, rx) = channel();
        if !self.claude() { self.ask_other(content, tx); return rx; }
        if let Some(e) = self.warm() { let _ = tx.send(Said::End(Some(e))); return rx; }
        let mut m = self.st.lock().unwrap();
        (m.asked, m.interrupted, m.waiting) = (true, false, Some(tx));
        if let Some(t) = &m.tx { let _ = t.send(json!({ "type": "user", "message": { "role": "user", "content": content } }).to_string() + "\n"); }
        rx
    }
    fn fresh(&self) -> bool { self.forgets() || !self.st.lock().unwrap().asked }
    pub fn interrupt(self: &Arc<Self>) {
        let mut m = self.st.lock().unwrap();
        if !self.claude() {
            if m.waiting.is_none() || m.interrupted { return; }
            m.interrupted = true;
            let (o, p, run, me) = (m.other.clone(), m.pid, m.run, self.clone());
            drop(m);
            if self.forgets() { if let Some(p) = p { unsafe { crate::sys::libc::kill(p, crate::sys::libc::SIGTERM); } } }
            else if let Some(s) = o.and_then(|o| o.got.lock().unwrap().clone()).and_then(Result::ok) { chat::aside_interrupt(&s); }
            // One that doesn't hear it is let go: the next question starts another.
            std::thread::spawn(move || { std::thread::sleep(Duration::from_secs(3)); let stuck = { let m = me.st.lock().unwrap(); m.run == run && m.waiting.is_some() }; if stuck { me.close(); } });
            return;
        }
        if m.waiting.is_none() || m.proc.is_none() || m.interrupted { return; }
        m.interrupted = true;
        if let Some(t) = &m.tx { let _ = t.send(json!({ "type": "control_request", "request_id": format!("stop-{}", now_ms()), "request": { "subtype": "interrupt" } }).to_string() + "\n"); }
    }
    pub fn close(&self) {
        let mut m = self.st.lock().unwrap();
        if let Some(w) = m.waiting.take() { let _ = w.send(Said::End(Some("Stopped".into()))); }
        m.tx = None;
        m.run += 1;
        if let Some(p) = m.pid.take().filter(|_| self.forgets()) { unsafe { crate::sys::libc::kill(p, crate::sys::libc::SIGTERM); } }
        if let Some(p) = m.proc.take() { p.kill_group(); }
        m.asked = false; // the next one starts anew
        let o = m.other.take();
        drop(m);
        if let Some(o) = o { if let Some(Ok(s)) = o.got.lock().unwrap().clone() { chat::aside_stop(s); } } // one that is starting sees that it is not wanted
    }
}
impl Drop for Brain { fn drop(&mut self) { self.close(); } }

// ── The pilot ──
pub type Rpc = Arc<dyn Fn(&str, Value) -> Res<Value> + Send + Sync>;
pub type OnEvent = Box<dyn Fn(Value) + Send + Sync>;
pub struct Pilot { rpc: Rpc, pub brain: Arc<Brain>, pane: Value, tab: Value, on_event: OnEvent, pub busy: AtomicBool, stopped: AtomicBool, steered: AtomicBool, notes: Mutex<Vec<String>>, mem: Mutex<Mem>, /** Pictures of the person, not shown to it yet. */ given: Mutex<Vec<Value>> }
#[derive(Default)]
struct Mem { seen: Option<String>, url: Option<String>, scale: Option<f64>, in_place: bool, past: Vec<(String, String)>, /** What was done without the model since it last heard. */ unsaid: Vec<(String, String)> }
#[derive(Default)]
struct Turn { /** The lines it wrote. */ said: Vec<String>, /** Its words, when there was not one line to run among them. */ talk: Option<String>, ran: u64, /** What they brought besides the page: words, pictures. */ extra: Vec<Value>, failed: Option<String>, error: Option<String>, takeover: bool, done: Option<String>, ask: Option<String>, /** The lines that worked, by name. None: one of them can't be said again. */ good: Option<Vec<String>>, page: Value, same: bool, /** The answer came with lines before it, whose outcome it has not seen. */ blind: bool }
#[derive(Default, Debug)]
pub struct Outcome { pub ok: bool, pub report: String, pub turns: u64, pub steps: u64, pub ms: u64, pub stopped: bool, pub ask: bool, pub takeover: bool, /** Answers of the model it took. */ pub asked: u64 }
impl Outcome {
    pub fn json(&self) -> Value { let mut v = json!({ "ok": self.ok, "report": self.report, "turns": self.turns, "steps": self.steps, "ms": self.ms, "asked": self.asked }); for (k, x) in [("stopped", self.stopped), ("ask", self.ask), ("takeover", self.takeover)] { if x { v[k] = true.into(); } } v }
}
impl Turn { fn worked(&mut self, line: &str, page: &str) { match crate::shortcut::portable(line, page) { Some(l) => if let Some(g) = &mut self.good { g.push(l); }, None => self.good = None } } }
struct Item { act: Act, line: String, again: bool }
impl Pilot {
    pub fn new(rpc: Rpc, brain: Arc<Brain>, pane: Value, tab: Value, on_event: OnEvent) -> Pilot { Pilot { rpc, brain, pane, tab, on_event, busy: Default::default(), stopped: Default::default(), steered: Default::default(), notes: Default::default(), given: Default::default(), mem: Default::default() } }
    fn call(&self, method: &str, p: Value) -> Res<Value> {
        let mut a = Map::from_iter([("paneId".to_owned(), self.pane.clone())]);
        if truthy(&self.tab) { a.insert("tabId".into(), self.tab.clone()); }
        if let Value::Object(p) = p { a.extend(p); }
        (self.rpc)(method, a.into())
    }
    fn off(&self) -> bool { self.stopped.load(SeqCst) || self.steered.load(SeqCst) }
    fn halt(self: &Arc<Self>) { self.brain.interrupt(); let p = self.clone(); std::thread::spawn(move || p.call("actAbort", json!({}))); }
    pub fn stop(self: &Arc<Self>) { self.stopped.store(true, SeqCst); self.halt(); }
    /// Said by the person while it works: it goes in at once.
    pub fn steer(self: &Arc<Self>, t: &str) { self.notes.lock().unwrap().push(t.into()); self.steered.store(true, SeqCst); self.halt(); }
    pub fn remember(&self, goal: &str, report: &str) { let p = &mut self.mem.lock().unwrap().past; p.push((goal.into(), report.into())); if p.len() > 6 { p.remove(0); } }
    /// The page for the model: all of it the first time and on another page, else what changed.
    fn show(&self, s: &Value, fresh: bool) -> String {
        let Some(o) = s["outline"].as_str().filter(|_| s["accessible"] != false) else { return format!("The page cannot be read: {}. Use go <url> to open one.", [&s["reason"], &s["readError"]].into_iter().find(|v| truthy(v)).map_or("no page is open".into(), text)) };
        let place = |u: &str| u.split(['#', '?']).next().unwrap().to_owned();
        let (url, sc, vh) = (text(&s["url"]), &s["scroll"], s["viewport"]["h"].as_f64().unwrap_or(0.0));
        let h = sc["h"].as_f64().unwrap_or(0.0);
        let head = format!("Page: {} · \"{}\"{}", clip(&url, 200), clip(&text(&s["title"]), 100), if h > vh + 40.0 { format!(" · scrolled {} of {}px", text(&sc["y"]), h - vh) } else { String::new() });
        let mut m = self.mem.lock().unwrap();
        let d = m.seen.as_ref().filter(|_| !fresh && m.url.as_deref().map(place) == Some(place(&url))).map(|was| diff(was, o));
        if m.url.as_ref() != Some(&url) { m.in_place = false; } // steps since then have changed the page without leaving it
        (m.seen, m.url) = (Some(o.into()), Some(url));
        match d.filter(|d| d.0.len() as f64 <= o.len() as f64 * 0.7) {
            None => format!("{head}\n{}", if o.is_empty() { "(empty page)" } else { o }),
            Some((_, 0)) => format!("{head}\nNothing changed on the page."),
            Some((t, _)) => format!("{head}\nChanges:\n{t}"),
        }
    }
    /// Pictures that go with what is said next.
    pub fn give(&self, l: Vec<Value>) { self.given.lock().unwrap().extend(l); }
    /// With those of the person in front. One that forgets is shown them again each time, from `kept`.
    fn seen(&self, c: Value, kept: &mut Vec<Value>, forgets: bool) -> Value {
        let new = std::mem::take(&mut *self.given.lock().unwrap()); let mut l = if forgets { kept.extend(new); kept.clone() } else { new }; if l.is_empty() { return c; }
        match c { Value::Array(c) => l.extend(c), c => l.push(json!({ "type": "text", "text": text(&c) })) } l.into()
    }
    pub fn run(self: &Arc<Self>, goal: &str, url: Option<&str>) -> Res<Outcome> {
        if self.busy.swap(true, SeqCst) { return Err("The pilot is already working".into()); }
        self.stopped.store(false, SeqCst); self.steered.store(false, SeqCst); self.notes.lock().unwrap().clear(); self.mem.lock().unwrap().in_place = false;
        let t = Instant::now();
        let mut o = self.work(goal, url);
        o.ms = t.elapsed().as_millis() as u64;
        if let Ok(f) = std::env::var("TV_PILOT_LOG") { use std::io::Write; if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(f) { let _ = writeln!(f, "{}", o.json()); } }
        self.busy.store(false, SeqCst);
        let p = self.clone();
        std::thread::spawn(move || p.call("act", json!({ "finish": true, "action": "release" })));
        Ok(o)
    }
    /// Lines that need no model, run like its own.
    fn play(&self, lines: &[String]) -> Turn { let (tx, rx) = channel(); let _ = tx.send(Said::Text(lines.join("\n") + "\n")); let _ = tx.send(Said::End(None)); self.hears(rx, &[]) }
    fn work(self: &Arc<Self>, goal: &str, url: Option<&str>) -> Outcome {
        let mut o = Outcome::default();
        let end = |mut o: Outcome, ok: bool, r: String| { o.ok = ok; o.report = r; o };
        let stopped = |mut o: Outcome| { o.stopped = true; end(o, false, "Stopped by the user".into()) };
        self.brain.warm(); // starts while the page is read
        let first = match url { Some(u) => self.open(json!({ "url": u })), None => { let mut r = read_opts(json!({})); r["browser"] = true.into(); self.call("read", r) } }.unwrap_or_else(|e| json!({ "accessible": false, "reason": e }));
        let (whole, mut goal, mut log): (&str, String, Vec<String>) = (goal, goal.into(), vec![]);
        let place = |s: &Value| (text(&s["url"]), text(&s["outline"]));
        // Another page than the model was shown last, or one it hasn't seen: whole again.
        let (mut now, mut fresh) = (first, self.brain.fresh());
        let mut failed = None;
        // What was given with the goal is for the model to see.
        let bare = self.given.lock().unwrap().is_empty() && !goal.contains("\n\nAttached ") && !goal.contains("\n\nFollow this skill");
        // Plain commands need no thinking. From the first part on that does, the model has it.
        if bare && url.is_none() {
            let (parts, mut told) = (crate::shortcut::parts(&goal), vec![]);
            for p in &parts {
                let Some((l, done)) = crate::shortcut::plainly(p, &place(&now).1) else { break };
                self.mem.lock().unwrap().seen = Some(place(&now).1);
                let t = self.play(std::slice::from_ref(&l));
                o.steps += t.ran; fresh = true;
                if self.stopped.load(SeqCst) { return stopped(o); }
                if let Some(e) = t.error { o.takeover = t.takeover; return end(o, false, e); }
                if !t.page.is_null() { now = t.page; }
                failed = t.failed; if failed.is_some() || self.steered.load(SeqCst) { break; }
                log.push(l); told.push(done);
            }
            if told.len() == parts.len() && !self.steered.load(SeqCst) { let r = told.join(" "); self.mem.lock().unwrap().unsaid.push((goal, r.clone())); return end(o, true, r); }
        }
        let past = { let m = self.mem.lock().unwrap(); m.past.clone() };
        // A goal that was reached before: what worked then, for as long as the pages are the same.
        let alone = bare && log.is_empty() && failed.is_none() && crate::shortcut::stands_alone(whole, !past.is_empty());
        let mut recipe = { let (u, p) = place(&now); alone.then(|| crate::shortcut::known(whole, &u, &p)).flatten() };
        let (mut k, mut story): (usize, Option<Vec<(String, String, Vec<String>)>>) = (0, alone.then(Vec::new));
        let mut canvas = (String::new(), false); let mut lines: Vec<String> = vec![]; // offered: the model may say "same"
        let earlier: String = if self.brain.fresh() && !past.is_empty() { format!("Earlier in this session:\n{}\n\n", past.iter().map(|(g, r)| format!("- {} → {}", clip(g, 200), clip(r, 300))).collect::<Vec<_>>().join("\n")) } else { let l = &self.mem.lock().unwrap().unsaid; if l.is_empty() { String::new() } else { format!("Meanwhile, done without you:\n{}\n\n", l.iter().map(|(g, r)| format!("- {} → {}", clip(g, 200), clip(r, 300))).collect::<Vec<_>>().join("\n")) } };
        let mut extra: Vec<Value> = vec![]; // what its lines brought besides the page
        let (mut failures, mut talked, mut kept, mut started) = (0, false, vec![], false);
        let forgets = self.brain.forgets();
        
        while o.turns < 40 {
            if self.stopped.load(SeqCst) { return stopped(o); }
            let (u, p) = place(&now);
            // Without the model, if this page is the one from then and nothing in it has to be judged.
            lines.clear();
            if self.steered.load(SeqCst) { if let Some(r) = recipe.take() { crate::shortcut::drop(&r); } story = None; }
            if let Some(r) = &recipe {
                if k >= r.turns.len() {
                    if r.ended(&u, &p) { let a = r.answer(); self.mem.lock().unwrap().unsaid.push((goal, a.clone())); return end(o, true, a); }
                    recipe = None; // the end looks different: it says how it went
                } else { match r.lines(k, &p) { None => recipe = None, Some((l, picks)) => { if r.at(k, &u, &p) && !picks {
                    self.mem.lock().unwrap().seen = Some(p.clone());
                    let t = self.play(&l);
                    o.steps += t.ran; o.turns += 1; k += 1; (fresh, started) = (true, false);
                    if self.stopped.load(SeqCst) { crate::shortcut::drop(recipe.as_ref().unwrap()); return stopped(o); }
                    if let Some(e) = t.error { o.takeover = t.takeover; return end(o, false, e); }
                    log.extend(t.said.iter().map(|l| clip(l, 300).to_string()));
                    if let (Some(s), Some(g)) = (&mut story, t.good) { if !g.is_empty() { s.push((u, p, g)); } } else { story = None; }
                    if !t.page.is_null() { now = t.page; } else if let Ok(s) = self.look(None) { now = s; }
                    if t.failed.is_some() { failed = t.failed; crate::shortcut::drop(recipe.as_ref().unwrap()); recipe = None; }
                    continue;
                } lines = l; } } }
            }
            // What it is told: the goal first, then what came of its lines.
            let steer = self.steered.swap(false, SeqCst).then(|| std::mem::take(&mut *self.notes.lock().unwrap()).join("\n"));
            if let Some(s) = steer.as_ref().filter(|_| forgets || !started) { goal += &format!("\nThe person adds, and it counts more: {s}"); }
            let shown = self.show(&now, fresh || forgets);
            let mut t: Vec<String> = vec![];
            if let Some(s) = steer.filter(|_| started && !forgets) { t.push(format!("The person says: {s}")); }
            if forgets || !started {
                let ran = if log.is_empty() { String::new() } else { format!("\n\nLines that have run for it so far:\n{}", log[log.len().saturating_sub(40)..].join("\n")) };
                t.push(format!("{earlier}Goal: {goal}{ran}"));
            }
            if let Some(f) = failed.take() { t.push(format!("FAILED {f}\nThe lines after it did not run.")); }
            if !lines.is_empty() { t.push(format!("Last time these lines were right here:\n{}\nThe page may differ now. If they still do what the goal asks, answer with the one line: same", lines.join("\n"))); }
            let mut pictures = vec![];
            for e in extra.drain(..) { if e.is_string() { t.push(text(&e)); } else { pictures.push(e); } }
            t.push(shown);
            // Looked for once on each address; after that only where there is one.
            let here = u.split(['?', '#']).next().unwrap().to_owned();
            if canvas.0 != here || canvas.1 { let c = self.canvas(); canvas = (here, c.is_some()); t.extend(c); }
            let mut content: Value = t.into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n").into();
            if !pictures.is_empty() { pictures.push(json!({ "type": "text", "text": content })); content = pictures.into(); }
            (fresh, started) = (false, true);
            self.mem.lock().unwrap().unsaid.clear();
            (o.turns, o.asked) = (o.turns + 1, o.asked + 1);
            let t = self.hears(self.brain.ask(self.seen(content, &mut kept, forgets)), &lines);
            o.steps += t.ran;
            if self.stopped.load(SeqCst) { return stopped(o); }
            // Its service doesn't know how to be told not to think: once more, without.
            if let Some(e) = t.error.as_ref().filter(|_| o.asked == 1 && self.brain.how.harness == "opencode") { if chat::opencode::stumbled(&self.brain.how.model, e) { self.brain.close(); (fresh, started) = (true, false); continue; } }
            if let Some(e) = t.error { o.takeover = t.takeover; return end(o, false, e); }
            if t.same { k += 1; } else if recipe.is_some() && !(t.done.is_some() && t.said.len() == 1) { recipe = None; }
            log.extend(t.said.iter().filter(|l| !l.eq_ignore_ascii_case("same")).map(|l| clip(l, 300).to_string()));
            if let (Some(s), Some(g)) = (&mut story, t.good) { if !g.is_empty() { s.push((u.clone(), p.clone(), g)); } } else { story = None; }
            if self.steered.load(SeqCst) { if !t.page.is_null() { now = t.page; } extra = t.extra; continue; }
            if let Some(a) = t.ask { o.ask = true; return end(o, true, a); }
            if let (Some(d), None) = (&t.done, &t.failed) {
                // Kept for the next time, unless it came to nothing.
                if let Some(s) = story.filter(|s| !s.is_empty()) { let last = if t.blind { None } else { Some(if t.page.is_null() { (u, p) } else { place(&t.page) }) }; if let Some(r) = crate::shortcut::Recipe::new(whole, &s, d, last) { crate::shortcut::keep(r); } }
                return end(o, true, d.clone());
            }
            // Told once that lines are wanted, it still only talks: then that is its answer.
            if let Some(w) = &t.talk { if talked { return end(o, true, w.clone()); } }
            talked = t.talk.is_some();
            failures = if t.failed.is_some() { failures + 1 } else { 0 };
            if failures >= 6 { return end(o, false, format!("It is stuck: {}", t.failed.unwrap())); }
            if t.failed.is_some() { recipe = None; }
            (failed, extra) = (t.failed, t.extra);
            if !t.page.is_null() { now = t.page; }
        }
        end(o, false, "Not finished after 40 turns".into())
    }
    /// Opens a page and waits until there is something to work with: not for the last tracker, but not on a spinner either.
    fn open(&self, mut p: Value) -> Res<Value> {
        p["wait"] = true.into();
        let r = self.call("navigate", p)?;
        if r["navigated"] == false { return Err(Some(text(&r["reason"])).filter(|s| !s.is_empty()).unwrap_or("it did not load".into())); }
        let end = Instant::now() + Duration::from_secs(8);
        let mut ms = 1200;
        loop {
            let s = self.look(Some(ms))?;
            if (!thin(&s) && !truthy(&s["reason"])) || Instant::now() > end || self.off() { return Ok(s); }
            std::thread::sleep(Duration::from_millis(100));
            ms = 1500;
        }
    }
    /// The page once it has come to rest. `settle`: for a page that was just opened or scrolled, at most this many ms.
    fn look(&self, settle: Option<u64>) -> Res<Value> {
        let mut p = json!({ "steps": [{ "action": "wait", "ms": 0 }] });
        if let Some(s) = settle { p["settle"] = s.into(); }
        p["read"] = read_opts(json!({}));
        let mut r = self.call("act", p)?;
        if truthy(&r["snapshot"]) { return Ok(r["snapshot"].take()); }
        Ok(json!({ "accessible": false, "reason": first(&[&r["readError"], &r["reason"]]) }))
    }
    /// One answer of the model: its lines run as they arrive. Returns what to show it next.
    fn hears(&self, rx: Receiver<Said>, offered: &[String]) -> Turn {
        let mut o = Turn { good: Some(vec![]), ..Default::default() };
        let mut q: VecDeque<Item> = VecDeque::new();
        let (mut buf, mut ended, mut last) = (String::new(), false, None::<String>); // last: an answer (done, ask) of several lines
        let (mut notes, mut pictures, mut dirty, mut snap): (Vec<String>, Vec<Value>, bool, Option<Value>) = (vec![], vec![], false, None);
        // Others than Claude may talk between their lines: that is passed over, unless there is nothing else.
        let (chatty, odd, said) = (!self.brain.claude(), std::cell::RefCell::new(None::<(String, String)>), std::cell::RefCell::new(vec![]));
        let same = std::cell::Cell::new(false);
        let mut hear = |s: Said, q: &mut VecDeque<Item>, last: &mut Option<String>, error: &mut Option<String>| -> bool {
            let mut take = |l: &str| {
                if let Some(t) = last { t.push('\n'); t.push_str(l); return; }
                let scale = self.mem.lock().unwrap().scale.unwrap_or(1.0);
                let Some(act) = parse(l, scale) else { return };
                if let Act::Bad(e) = &act { if chatty && (e.starts_with("unknown action") || e.starts_with("not an action")) { let mut o = odd.borrow_mut(); let o = o.get_or_insert_with(|| (e.clone(), String::new())); o.1 += l; o.1.push('\n'); return; } }
                said.borrow_mut().push(l.trim().to_owned());
                if act == Act::Same { if !same.replace(true) { for l in offered { if let Some(act) = parse(l, scale) { said.borrow_mut().push(l.clone()); q.push_back(Item { act, line: l.clone(), again: false }); } } } return; }
                if let Act::Done(t) | Act::Ask(t) = &act { *last = Some(t.clone()); }
                q.push_back(Item { act, line: l.trim().into(), again: false });
            };
            match s {
                Said::Text(t) => { buf.push_str(&t); while let Some(i) = buf.find('\n') { let l: String = buf.drain(..=i).collect(); take(&l[..i]); } false }
                Said::End(e) => { if !buf.trim().is_empty() { take(&std::mem::take(&mut buf)); } if e.is_some() { *error = e; } true }
            }
        };
        while o.failed.is_none() && !self.off() {
            // What has come in by now, and the next thing if there is nothing to do.
            while !ended { match if q.is_empty() { rx.recv().ok() } else { match rx.try_recv() { Ok(s) => Some(s), Err(std::sync::mpsc::TryRecvError::Empty) => break, Err(_) => None } } { Some(s) => ended = hear(s, &mut q, &mut last, &mut o.error), None => ended = true } }
            if self.off() { break; }
            let Some(it) = q.front() else { break };
            let line = it.line.clone();
            let r = if matches!(it.act, Act::Draw(_)) { let n = q.iter().take(80).take_while(|i| matches!(i.act, Act::Draw(_))).count(); let l: Vec<Item> = q.drain(..n).collect(); dirty = true; snap = None; o.good = None; self.draw(&l, &mut o, &mut notes) } else if matches!(it.act, Act::Step(_)) { self.steps(&mut q, ended, &mut o, &mut snap, &mut dirty) } else {
                let it = q.pop_front().unwrap();
                match it.act {
                    Act::Done(_) | Act::Ask(_) => {
                        while !ended { ended = rx.recv().map_or(true, |s| hear(s, &mut q, &mut last, &mut o.error)); }
                        let t = last.take().unwrap_or_default().trim().to_owned();
                        o.blind = o.ran > 0; o.same = same.get(); o.said = said.take();
                        if matches!(it.act, Act::Done(_)) { o.done = Some(t); } else { o.ask = Some(t); }
                        return o;
                    }
                    Act::When(w, t) => match self.when(&w, &mut snap, &mut dirty) {
                        Ok(true) => { while !ended { ended = rx.recv().map_or(true, |s| hear(s, &mut q, &mut last, &mut o.error)); } (o.done, o.same, o.said) = (Some(t), same.get(), said.take()); o.page = snap.unwrap_or_default(); if let Some(g) = &mut o.good { g.push(format!("wait {}", Value::from(w))); } return o; }
                        Ok(false) => { notes.push(format!("\"{}\" did not show up, so it is not done yet.", clip(&w, 60))); Ok(()) }
                        Err(e) => Err(e),
                    },
                    a => self.other(a, &mut o, &mut notes, &mut pictures, &mut snap, &mut dirty),
                }
            };
            if r.is_ok() && matches!(parse(&line, 1.0), Some(Act::Go(_) | Act::Nav(_) | Act::Until(_) | Act::See)) { o.worked(&line, ""); }
            if matches!(parse(&line, 1.0), Some(Act::Js(_) | Act::Look)) { o.good = None; }
            if let Err(e) = r { o.failed = Some(format!("{}: {}", clip(&line, 120), clip(&e, 300))); }
            if o.error.is_some() && o.takeover { break; }
        }
        if (o.error.is_some() || self.off()) && !ended { self.brain.interrupt(); }
        while !ended { ended = rx.recv().map_or(true, |s| hear(s, &mut q, &mut last, &mut o.error)); } // after a failure the rest was planned for a page that is not there
        o.said = said.take(); o.same = same.get();
        if o.error.is_some() || self.stopped.load(SeqCst) { return o; }
        if let Some((e, talk)) = odd.take().filter(|_| o.said.is_empty() && o.failed.is_none() && !self.off()) { o.failed = Some(format!("{e}. Answer with action lines only")); o.talk = Some(talk.trim().to_owned()); }
        // Steps were sent while the model was still writing: see what became of them.
        let s = match snap.filter(|_| !dirty) { Some(s) => s, None => self.look(None).unwrap_or_else(|e| json!({ "accessible": false, "reason": e })) };
        o.page = s;
        o.extra = notes.into_iter().map(Value::from).chain(pictures).collect();
        (self.on_event)(json!({ "type": "turn", "ran": o.ran, "failed": o.failed.as_deref().unwrap_or("") }));
        o
    }
    /// All steps that are here already go in one call; the last call of the turn also brings the page back.
    fn steps(&self, q: &mut VecDeque<Item>, ended: bool, o: &mut Turn, snap: &mut Option<Value>, dirty: &mut bool) -> Res<()> {
        let n = q.iter().take(50).take_while(|i| matches!(i.act, Act::Step(_))).count();
        let mut part: Vec<Item> = q.drain(..n).collect();
        let last = (ended && q.is_empty()) || q.front().is_some_and(|i| i.act == Act::See);
        let seen = self.mem.lock().unwrap().seen.clone().unwrap_or_default();
        for i in &mut part { if let Act::Step(s) = &mut i.act { for k in ["target", "to"] { if let Some(r) = s[k]["ref"].as_str() { let n = name_of(&seen, r); if !n.is_empty() { s[k]["name"] = n.into(); } } } } }
        (self.on_event)(json!({ "type": "step", "text": human(&part[0].act) }));
        let step = |i: &Item| if let Act::Step(s) = &i.act { s.clone() } else { Value::Null };
        let send = |steps: Vec<Value>| self.call("act", if last { json!({ "steps": steps, "read": read_opts(json!({})) }) } else { json!({ "steps": steps, "more": true }) });
        let mut r = send(part.iter().map(step).collect())?;
        let failed = |r: &Value| r["failedIndex"].as_u64().map(|i| i as usize);
        // A dropdown the site has made itself: open it and pick the option.
        if let Some(i) = failed(&r).filter(|i| !truthy(&r["ok"]) && part.get(*i).is_some_and(|p| step(p)["action"] == "select") && text(&r["reason"]).contains("needs a <select>")) {
            let bad = step(&part[i]);
            let mut l = vec![json!({ "action": "click", "target": bad["target"] }), json!({ "action": "click", "target": { "text": bad["label"] } })];
            l.extend(part[i + 1..].iter().map(step));
            r = send(l)?;
            if !truthy(&r["ok"]) { r["failedIndex"] = (i + failed(&r).unwrap_or(0).saturating_sub(1)).into(); }
        }
        *dirty = !last;
        let ok = if truthy(&r["ok"]) { part.len() } else { failed(&r).unwrap_or(0).min(part.len()) };
        o.ran += ok as u64;
        for i in &part[..ok] { o.worked(&i.line, &seen); }
        if ok > 0 { self.mem.lock().unwrap().in_place = true; }
        *snap = Some(r["snapshot"].take()).filter(truthy);
        if truthy(&r["ok"]) { return Ok(()); }
        let why = text(&r["reason"]);
        // The page has drawn its list again: go on by itself if the very same line is back, and only then.
        if let Some(m) = re!(r"No visible element with ref (\w+)").captures(&why).filter(|_| ok < part.len() && !part[ok].again) {
            if let Some(was) = line_of(&seen, &m[1]) {
                let s = self.look(None)?;
                let same = line_of(s["outline"].as_str().unwrap_or(""), &m[1]).as_ref() == Some(&was);
                *snap = Some(s);
                if same { for i in part.drain(ok..).rev() { q.push_front(i); } q[0].again = true; *dirty = true; return Ok(()); }
            }
        }
        if re!(r"^User (has taken|took) control").is_match(&why) { o.error = Some("The user took control of the page".into()); o.takeover = true; return Ok(()); }
        *dirty = snap.is_none();
        o.failed = Some(format!("{}: {}", clip(&part[ok.min(part.len() - 1)].line, 120), clip(if why.is_empty() { "failed" } else { &why }, 300)));
        Ok(())
    }
    /// What stands on the canvas of a page, for a model that can't see it. None: it has none.
    fn canvas(&self) -> Option<String> {
        let mut r = self.call("evaluate", json!({ "expression": format!("({DRAW})([], true)"), "timeoutMs": 3000 })).ok()?;
        let v = r["value"].take();
        let a: Vec<i64> = v["area"].as_array()?.iter().filter_map(Value::as_f64).map(|n| n as i64).collect();
        let [x, y, x2, y2] = a[..] else { return None };
        let place = format!("from {x},{y} to {x2},{y2}");
        if v["app"] == "" { return Some(format!("Canvas {place}. draw goes on it as strokes of the mouse, with the tool that is picked: pick a pen or brush first if there is one.")); }
        let l: Vec<String> = v["items"].as_array().into_iter().flatten().map(text).collect();
        Some(format!("{} canvas, free to draw on {place}. {}", text(&v["app"]), if l.is_empty() { "It is empty.".into() } else { format!("On it ({}):\n{}", v["count"], l.join("\n")) }))
    }
    fn draw(&self, l: &[Item], o: &mut Turn, notes: &mut Vec<String>) -> Res<()> {
        (self.on_event)(json!({ "type": "step", "text": human(&l[0].act) }));
        let specs: Vec<&Value> = l.iter().filter_map(|i| if let Act::Draw(s) = &i.act { Some(s) } else { None }).collect();
        let r = self.call("evaluate", json!({ "expression": format!("({DRAW})({}, false)", serde_json::to_string(&specs).unwrap()), "timeoutMs": 8000 }))?;
        if truthy(&r["error"]) { return Err(text(&r["error"])); }
        let v = &r["value"];
        if v.is_null() { return Err("there is no canvas on this page to draw on".into()); }
        if let Some(s) = v["strokes"].as_array().filter(|s| !s.is_empty()) {
            // As quick as a page still sees every corner: one a frame.
            let quick = |p: &Value| { let l: Vec<(f64, f64)> = p.as_array().into_iter().flatten().map(|q| (q[0].as_f64().unwrap_or(0.0), q[1].as_f64().unwrap_or(0.0))).collect(); (l.len() as f64 * 20.0 + l.windows(2).map(|w| (w[0].0 - w[1].0).hypot(w[0].1 - w[1].1)).sum::<f64>() * 0.12).max(90.0).round() };
            let steps: Vec<Value> = s.iter().map(|p| json!({ "action": "drag", "points": p.as_array().into_iter().flatten().map(|q| json!({ "x": q[0], "y": q[1] })).collect::<Vec<_>>(), "durationMs": quick(p) })).collect();
            for part in steps.chunks(40) { let r = self.call("act", json!({ "steps": part, "more": true }))?; if !truthy(&r["ok"]) { return Err(text(&r["reason"])); } if self.off() { return Ok(()); } }
        }
        let left: Vec<String> = v["left"].as_array().into_iter().flatten().map(text).collect();
        o.ran += (l.len() - left.len().min(l.len())) as u64;
        if !left.is_empty() { notes.push(format!("Not drawn: {}", left.join("; "))); }
        Ok(())
    }
    /// Whether the end shows: words that were not there before.
    fn when(&self, w: &str, snap: &mut Option<Value>, dirty: &mut bool) -> Res<bool> {
        let has = |o: &str| o.to_lowercase().contains(&w.to_lowercase());
        let was = self.mem.lock().unwrap().seen.as_deref().is_some_and(has);
        let end = Instant::now() + Duration::from_secs(if was { 0 } else { 6 });
        loop {
            let s = match snap.take().filter(|_| !*dirty) { Some(s) => s, None => self.look(None)? };
            let hit = !was && s["outline"].as_str().is_some_and(has);
            (*dirty, *snap) = (false, Some(s));
            if hit || self.off() || Instant::now() > end { return Ok(hit); }
            *dirty = true;
            std::thread::sleep(Duration::from_millis(120));
        }
    }
    fn other(&self, a: Act, o: &mut Turn, notes: &mut Vec<String>, pictures: &mut Vec<Value>, snap: &mut Option<Value>, dirty: &mut bool) -> Res<()> {
        let step = |a: &Act| (self.on_event)(json!({ "type": "step", "text": human(a) }));
        match &a {
            Act::Bad(e) => return Err(e.clone()),
            Act::Say(t) => (self.on_event)(json!({ "type": "say", "text": t })),
            Act::Go(_) | Act::Nav(_) => {
                if a == Act::Nav("back".into()) && self.mem.lock().unwrap().in_place {
                    if snap.is_none() { *snap = Some(self.look(None)?); }
                    if snap.as_ref().unwrap()["url"].as_str().map(str::to_owned) == self.mem.lock().unwrap().url { notes.push("back was left out: what you opened is on the same address, so there is nothing to go back from.".into()); return Ok(()); }
                }
                self.mem.lock().unwrap().in_place = false;
                step(&a);
                *snap = Some(self.open(match &a { Act::Go(u) => json!({ "url": u }), Act::Nav(n) => json!({ "action": n }), _ => unreachable!() })?);
                o.ran += 1;
                *dirty = false;
            }
            Act::See => {
                let s = match snap.take().filter(|_| !*dirty) { Some(s) => s, None => self.look(None)? };
                *dirty = false;
                notes.push(self.show(&s, false));
                *snap = Some(s);
            }
            Act::Until(w) => {
                step(&a);
                let (end, mut was, mut hit) = (Instant::now() + Duration::from_secs(15), None, false);
                while Instant::now() < end && !self.off() {
                    let mut r = read_opts(json!({ "find": w, "whole": true, "maxChars": 1500 }));
                    r["browser"] = true.into();
                    let f = self.call("read", r)?;
                    if truthy(&f["found"]) { hit = true; notes.push(format!("Found \"{}\":\n{}", clip(w, 60), text(&f["outline"]))); break; }
                    let n = |v: &Value| v.as_f64().unwrap_or(0.0);
                    let y = (n(&f["scroll"]["h"]), n(&f["scroll"]["y"]) >= n(&f["scroll"]["h"]) - n(&f["viewport"]["h"]) - 2.0);
                    if was == Some(y) { break; } // at the end, and nothing more came
                    was = Some(y);
                    self.call("act", json!({ "steps": [{ "action": "wheel", "dy": 30000, "dx": 0 }], "read": read_opts(json!({ "maxChars": 1 })) }))?;
                }
                if !hit { notes.push(format!("\"{}\" did not show up, down to the end of the page.", clip(w, 60))); }
                (*dirty, *snap) = (true, None);
                o.ran += 1;
            }
            Act::Look => {
                let s = self.call("screenshot", json!({ "format": "jpeg", "quality": 60, "maxWidth": 1280 }))?;
                self.mem.lock().unwrap().scale = Some(s["scale"].as_f64().filter(|s| *s > 0.0).unwrap_or(1.0));
                pictures.push(json!({ "type": "image", "source": { "type": "base64", "media_type": s["mimeType"], "data": s["data"] } }));
            }
            Act::Find(w) => {
                let mut r = read_opts(json!({ "find": w, "whole": true, "maxChars": 4000 }));
                r["browser"] = true.into();
                let s = self.call("read", r)?;
                notes.push(format!("Lines with \"{}\":\n{}", clip(w, 60), s["outline"].as_str().filter(|o| !o.is_empty()).unwrap_or("(none on this page)")));
            }
            Act::Js(e) => {
                let v = self.call("evaluate", json!({ "expression": e, "timeoutMs": 8000 }))?;
                notes.push(format!("js: {}", clip(&if truthy(&v["error"]) { format!("error: {}", text(&v["error"])) } else { match &v["value"] { Value::String(s) => s.clone(), x => x.to_string() } }, 3000)));
            }
            _ => {}
        }
        Ok(())
    }
}

/// What the person attached: the words of it (texts, skills, what a folder holds), and the pictures.
pub fn attached(files: &Value) -> (String, Vec<Value>) {
    const ONE: usize = 30_000; const ALL: usize = 90_000; let (mut out, mut pictures, mut used) = (String::new(), vec![], 0);
    for f in files.as_array().into_iter().flatten() {
        let (p, name) = (Path::new(f["path"].as_str().unwrap_or("")), f["name"].as_str().unwrap_or("file")); let kind = |k: &str| f[k] == true;
        let mut words = |t: String| { let n = t.chars().count(); let most = ONE.min(ALL - used); used += n.min(most); if n > most { format!("{}\n… ({} more characters are left out)", t.chars().take(most).collect::<String>(), n - most) } else { t } };
        let read = || std::fs::metadata(p).ok().filter(|m| m.is_file() && m.len() < 4 << 20).and_then(|_| std::fs::read(p).ok()).filter(|b| !b.contains(&0)).and_then(|b| String::from_utf8(b).ok());
        if kind("skill") { let file = if p.is_dir() { p.join("SKILL.md") } else { p.to_owned() }; out += &match std::fs::read_to_string(file) { Ok(t) => format!("\n\nFollow this skill ({name}) where it applies to the page:\n<skill>\n{}\n</skill>", words(t)), Err(_) => format!("\n\nThe skill {name} could not be read.") }; continue; }
        if p.is_dir() { let mut l: Vec<String> = std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned() + if e.path().is_dir() { "/" } else { "" }).collect(); l.sort(); out += &format!("\n\nAttached folder {name}, with:\n{}", words(l.join("\n"))); continue; }
        if kind("image") { let v = crate::files::read_image(&f["path"], &Value::Null); let size = v["size"].as_u64().unwrap_or(0); if v["data"].is_string() && size <= 5 << 20 && v["mediaType"] != "image/bmp" { pictures.push(json!({ "type": "image", "source": { "type": "base64", "media_type": v["mediaType"], "data": v["data"] } })); out += &format!("\n\nAttached picture {}: {name}", pictures.len()); } else { out += &format!("\n\nAttached picture {name}: it is too large to show you, or can't be read."); } continue; }
        out += &match read() { Some(t) => format!("\n\nAttached file {name}:\n<file>\n{}\n</file>", words(t)), None => format!("\n\nAttached file {name}. It isn't text: you only know its name.") };
    }
    if files.as_array().is_some_and(|l| l.iter().any(|f| f["skill"] != true)) { out += "\n\nTo upload an attached file, click the page's own upload button or file field: the file is put in by itself."; }
    (out, pictures)
}

#[test] fn what_is_attached() {
    let d = std::env::temp_dir().join(format!("tv-attached-{}", std::process::id())); std::fs::create_dir_all(d.join("dir/in")).unwrap(); let w = |n: &str, b: &[u8]| { std::fs::write(d.join(n), b).unwrap(); d.join(n) };
    let (long, bin, skill) = (w("long.txt", "é".repeat(31_000).as_bytes()), w("a.bin", &[0, 159, 1]), w("SKILL.md", b"Be kind")); let png = w("p.png", b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01");
    let (t, pics) = attached(&json!([{ "name": "long.txt", "path": long }, { "name": "a.bin", "path": bin }, { "skill": true, "name": "kind", "path": skill }, { "dir": true, "name": "dir", "path": d.join("dir") }, { "image": true, "name": "p.png", "path": png }, { "name": "gone", "path": d.join("gone") }]));
    assert!(t.contains("1000 more characters") && t.contains("a.bin. It isn't text") && t.contains("Be kind") && t.contains("in/") && t.contains("picture 1: p.png") && t.contains("gone. It isn't text") && t.contains("upload button"), "{}", t.replace('é', "")); assert_eq!((pics.len(), &pics[0]["source"]["media_type"]), (1, &json!("image/png")));
    let (t, pics) = attached(&json!([{ "skill": true, "name": "kind", "path": skill }])); assert!(!t.contains("upload button") && pics.is_empty()); assert_eq!(attached(&Value::Null), (String::new(), vec![])); std::fs::remove_dir_all(d).unwrap();
}

// ── The command bar's pilots: one per page, kept warm between commands ──
struct Bar { pilot: Arc<Pilot>, idle: Arc<AtomicU64>, who: Value }
static BARS: LazyLock<Mutex<HashMap<String, Bar>>> = LazyLock::new(Default::default);
fn key(t: &Value) -> String { format!("{}/{}", text(&t["paneId"]), text(&t["tabId"])) }
/// `who`: { harness, model, effort, tier }, whose brain it is. None picked: Claude Code, or the first agent there is.
fn bar(at: &Value, who: &Value) -> Res<Arc<Pilot>> {
    let mut all = BARS.lock().unwrap();
    let past = match all.get(&key(at)) { Some(b) if who.is_null() || b.who == *who || b.pilot.busy.load(SeqCst) => None, b => Some(b.map(|b| std::mem::take(&mut b.pilot.mem.lock().unwrap().past)).unwrap_or_default()) };
    if let Some(past) = past {
        let base = crate::shells::terminal_env(&env());
        let bin = |h: &str| crate::providers::detect_one(if h == "antigravity" { "agy" } else { h }, &crate::providers::env_for(h, base.clone()));
        let harness = who["harness"].as_str().filter(|h| !h.is_empty()).map(str::to_owned).or_else(|| ["claude", "codex", "opencode", "antigravity", "zcode", "cursor-agent", "copilot", "qwen", "amp", "aider"].into_iter().find(|h| bin(h).is_some()).map(Into::into)).ok_or("This needs an agent. Install one, or turn one on in Settings > Providers.")?;
        let own = truthy(&crate::providers::load()[&harness]["source"]); // one that is started its own way
        let file = if own { String::new() } else { bin(&harness).ok_or("This agent isn't installed, or is turned off in Settings > Providers.")? };
        let cwd = show(&config_dir().join("scratch/browser-task"));
        let _ = std::fs::create_dir_all(&cwd);
        let mut env = if single(&harness) { base.clone() } else { crate::providers::env_for(&harness, base.clone()) };
        env.insert("PWD".into(), cwd.clone());
        let s = |k: &str| who[k].as_str().unwrap_or("").to_owned();
        let brain = Brain::new(How { bin: file, args: crate::providers::args_for(&harness), env, cwd, model: s("model"), effort: s("effort"), tier: who["tier"].clone(), harness: harness.clone(), ..Default::default() }, None);
        // `as`: whose logo rides with the cursor.
        let rpc: Rpc = Arc::new(move |m, mut p| { p["as"] = harness.clone().into(); crate::control::dispatch(json!({ "method": m, "params": p })) });
        let to = at.clone();
        let p = Pilot::new(rpc, brain, at["paneId"].clone(), at["tabId"].clone(), Box::new(move |e| crate::host::emit_all("browser:pilot-event", &json!([to, e]))));
        p.mem.lock().unwrap().past = past;
        if let Some(b) = all.insert(key(at), Bar { pilot: Arc::new(p), idle: Default::default(), who: who.clone() }) { b.pilot.brain.close(); }
    }
    let b = &all[&key(at)];
    // After five idle minutes its memory is given back; the page's state stays known.
    let n = b.idle.fetch_add(1, SeqCst) + 1;
    if !b.pilot.busy.load(SeqCst) { let (p, i) = (Arc::downgrade(&b.pilot), b.idle.clone()); std::thread::spawn(move || { std::thread::sleep(Duration::from_secs(300)); if let Some(p) = p.upgrade() { if i.load(SeqCst) == n && !p.busy.load(SeqCst) { p.brain.close(); } } }); }
    Ok(b.pilot.clone())
}
/// `browser:pilot` from the page: op 'say' | 'warm' | 'stop' | 'close'.
pub fn command(op: &str, target: &Value, said: &str) -> Res<Value> {
    if !target["paneId"].is_string() { return Err("No page".into()); }
    let mut at = json!({ "paneId": target["paneId"] });
    if target["tabId"].is_string() { at["tabId"] = target["tabId"].clone(); }
    let who = &target["agent"];
    let known = || BARS.lock().unwrap().get(&key(&at)).map(|b| b.pilot.clone());
    let run = || -> Res<Value> {
        match op {
            "say" => {
                let (p, t) = (bar(&at, who)?, said.chars().take(8000).collect::<String>()); let (more, pictures) = attached(&target["files"]); let all = format!("{t}{more}"); p.give(pictures);
                if p.busy.load(SeqCst) { p.steer(&all); return Ok(json!({ "steered": true })); }
                let r = p.run(&all, None)?;
                p.remember(&t, &r.report);
                if p.brain.st.lock().unwrap().used > 60000.0 { p.brain.close(); } // a long session gets slow: start over, with what was said
                if known().is_some() { p.brain.warm(); let _ = bar(&at, &Value::Null); }
                return Ok(r.json());
            }
            "warm" => { bar(&at, who)?.brain.warm(); }
            "stop" => if let Some(p) = known().filter(|p| p.busy.load(SeqCst)) { p.stop(); },
            "close" => { let b = BARS.lock().unwrap().remove(&key(&at)); if let Some(b) = b { if b.pilot.busy.load(SeqCst) { b.pilot.stop(); } b.pilot.brain.close(); } }
            _ => {}
        }
        Ok(json!({ "ok": true }))
    };
    Ok(run().unwrap_or_else(|e| json!({ "ok": false, "report": e })))
}
pub fn close_all() { let all = std::mem::take(&mut *BARS.lock().unwrap()); for b in all.into_values() { b.pilot.brain.close(); } }
#[test] fn what_is_drawn() {
    let d = |l: &str| match parse(l, 1.0) { Some(Act::Draw(v)) => v, x => panic!("{x:?}") };
    let v = d("draw rect 100,120 200x80 \"Log in\" fill blue thick red");
    assert_eq!((&v["kind"], &v["at"], &v["w"], &v["h"], &v["text"], &v["fill"], &v["color"], &v["thick"]), (&json!("rect"), &json!([[100.0, 120.0]]), &json!(200.0), &json!(80.0), &json!("Log in"), &json!("blue"), &json!("red"), &json!(true)));
    let v = d("draw arrow \"Log in\" \"Home\" \"ok\"");
    assert_eq!((&v["from"], &v["to"], &v["text"]), (&json!("Log in"), &json!("Home"), &json!("ok")));
    let v = d("draw line 10,10 60,40 90,10 closed fill #ff0000");
    assert_eq!((v["at"].as_array().unwrap().len(), &v["closed"], &v["fill"]), (3, &json!(true), &json!("#ff0000")));
    assert_eq!(d("draw text 100,40 \"Title\" 28")["size"], 28.0);
    assert!(matches!(parse("draw rect 100,100", 1.0), Some(Act::Bad(_))));
}
