//! Chats with agents that speak no protocol: they run in the tab's terminal. Messages are typed in there, and what they ask is read
//! from their screen. To the rest of the chat it looks like the engine: the same calls, the same events.
use crate::chat::now;
use crate::term;
use alacritty_terminal::term::TermMode;
use crate::{tell, Ev};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tv_core::terms;

/// One such agent. `sent`: when it last got a message. `ask`: what it asks now, and as what number.
#[derive(Default)] struct Tty { gone: AtomicBool, busy: AtomicBool, sent: AtomicI64, ask: Mutex<(u64, Option<Value>)>, again: AtomicBool }
static ALL: LazyLock<Mutex<HashMap<String, Arc<Tty>>>> = LazyLock::new(Default::default);
fn get(id: &str) -> Option<Arc<Tty>> { ALL.lock().unwrap().get(id).cloned() }
pub fn has(id: &str) -> bool { get(id).is_some() }
fn event(id: &str, v: Value) { tell(Ev::Chat(id.into(), "event", v)); }
fn nap(ms: u64) { std::thread::sleep(Duration::from_millis(ms)); }
fn drop_it(id: &str) -> bool { ALL.lock().unwrap().remove(id).inspect(|t| t.gone.store(true, Relaxed)).is_some() }

/// The engine's calls for a chat whose agent runs in its terminal. None: the call is the engine's.
pub fn call(ch: &str, a: &[Value]) -> Option<Result<Value, String>> {
    let id = a.first()?.as_str()?; let t = get(id)?;
    Some(match ch {
        "chat-sdk:start" => { stop(id); return None; }
        "chat-sdk:stop" => { stop(id); Ok(Value::Null) }
        "chat-sdk:interrupt" => { terms::write(id, b"\x1b"); if t.busy.swap(false, Relaxed) { event(id, json!({ "type": "idle" })); } Ok(Value::Null) }
        "chat-sdk:send" => say(id, &t, a.get(1)?.as_str()?),
        "chat-sdk:respond" => { let (id, a) = (id.to_owned(), a.get(2).cloned().unwrap_or_default()); std::thread::spawn(move || answer(&id, &t, &a)); Ok(json!(true)) }
        _ => Ok(Value::Null),
    })
}
/// The agent goes, with its terminal.
pub fn stop(id: &str) { if drop_it(id) { terms::close(id); term::forget(id); } }
fn say(id: &str, t: &Tty, text: &str) -> Result<Value, String> {
    let body = text.replace("\r\n", "\r").replace('\n', "\r"); let paste = term::get(id).ok_or("The agent's terminal was closed")?.screen.lock().mode().contains(TermMode::BRACKETED_PASTE);
    terms::write(id, if paste { format!("\x1b[200~{body}\x1b[201~") } else { body }.as_bytes()); nap(50); if t.gone.load(Relaxed) { return Err(String::new()); }
    t.sent.store(now(), Relaxed); terms::write(id, b"\r"); if !t.busy.swap(true, Relaxed) { event(id, json!({ "type": "busy" })); } Ok(json!({ "ok": true }))
}
/// Press what was picked, as a hand would: its number, or the arrows and Enter.
fn answer(id: &str, t: &Tty, a: &Value) {
    let Some(ask) = t.ask.lock().unwrap().1.clone() else { return }; let o = ask["options"].as_array().cloned().unwrap_or_default(); let is = |i: usize, k: &str| o.get(i).is_some_and(|o| o[k] == true);
    let mut at = (0..o.len()).find(|i| is(*i, "selected")).unwrap_or(0); let press = |at: &mut usize, i: usize, text: Option<&str>| { if i != *at { terms::write(id, if i > *at { "\x1b[B" } else { "\x1b[A" }.repeat(i.abs_diff(*at)).as_bytes()); nap(80); *at = i; } if let Some(x) = text { terms::write(id, x.as_bytes()); nap(80); } terms::write(id, b"\r"); nap(150); };
    if let Some(x) = a["text"].as_str() { if let Some(i) = (0..o.len()).find(|i| is(*i, "input")) { press(&mut at, i, Some(x)); } }
    else if let Some(l) = a["indices"].as_array() { let want: Vec<usize> = l.iter().filter_map(|n| Some(n.as_u64()? as usize)).collect(); for i in 0..o.len() { if o[i]["checked"].is_boolean() && is(i, "checked") != want.contains(&i) { press(&mut at, i, None); } } if let Some(i) = (0..o.len()).find(|i| is(*i, "submit")) { press(&mut at, i, None); } }
    else if let Some(i) = a["index"].as_u64().map(|n| n as usize).filter(|i| *i < o.len()) {
        if ask["multi"] != true && ask["nav"] != true && !is(i, "input") { terms::write(id, format!("{}{}", o[i]["key"].as_str().unwrap_or(""), if ask["enter"] == true { "\r" } else { "" }).as_bytes()); } else { press(&mut at, i, None); }
    }
    nap(300); t.again.store(true, Relaxed);
}
/// Its program was started in the terminal of tab `id`: watch it until it ends.
pub fn watch(id: &str) {
    let t = Arc::new(Tty::default()); ALL.lock().unwrap().insert(id.into(), t.clone()); let id = id.to_owned();
    std::thread::spawn(move || {
        let (born, mut seen, mut at, mut looked, mut calm) = (Instant::now(), false, 0, Instant::now(), Instant::now());
        loop {
            nap(if t.busy.load(Relaxed) || calm.elapsed() < Duration::from_secs(5) { 150 } else { 400 }); if t.gone.load(Relaxed) { return; } let Some(tv) = term::get(&id) else { drop_it(&id); return event(&id, json!({ "type": "exit", "midTurn": t.busy.load(Relaxed) })); };
            let out = tv.at.load(Relaxed); let again = t.again.swap(false, Relaxed);
            if out != at || again { at = out; calm = Instant::now(); let (rows, cols) = (tv.rows(), tv.screen.lock().size.cols); let q = question(&rows, cols); let mut a = t.ask.lock().unwrap(); let key = |q: &Value| (q["question"].clone(), q["options"].as_array().into_iter().flatten().map(|o| o["label"].clone()).collect::<Vec<_>>());
                match q { None => if a.1.take().is_some() { event(&id, json!({ "type": "ask-done", "id": a.0 })); },
                    Some(mut q) => { let same = a.1.as_ref().is_some_and(|o| key(o) == key(&q)); if !same { a.0 += 1; } q["id"] = json!(a.0); if a.1.as_ref() != Some(&q) || again { a.1 = Some(q.clone()); event(&id, json!({ "type": "ask", "ask": q })); } } } }
            if t.busy.load(Relaxed) && t.ask.lock().unwrap().1.is_none() && now() - t.sent.load(Relaxed).max(at) >= 2000 { t.busy.store(false, Relaxed); event(&id, json!({ "type": "idle" })); }
            if looked.elapsed() >= Duration::from_secs(1) { looked = Instant::now(); let r = running(&id); seen |= r; if !r && (seen || born.elapsed() > Duration::from_secs(8)) { nap(200); if !running(&id) && !t.gone.load(Relaxed) { drop_it(&id); return event(&id, json!({ "type": "exit", "midTurn": t.busy.load(Relaxed) })); } } }
        }
    });
}
/// Something that isn't its shell runs in the terminal.
pub fn running(id: &str) -> bool { let r = terms::running(id); r["running"] == true && r["name"].as_str().is_some_and(|n| !n.trim().is_empty() && !crate::app::SHELLS.contains(&n.trim().to_lowercase().as_str())) }
fn screen(id: &str) -> String { term::get(id).map(|t| t.rows().join("\n")).unwrap_or_default() }
/// Wait until a fresh agent takes messages: its screen has drawn and stands still. What it asks before (trust this folder? update now?)
/// only the user answers. `told`: the line the chat shows while it waits; `show`: the question can't be read, so the terminal is shown.
pub fn ready(id: &str, name: &str, off: &AtomicBool, told: impl Fn(String), show: impl Fn(bool)) -> Result<(), String> {
    let settle = |most: u64| { let t0 = Instant::now(); let (mut last, mut since) = (String::new(), Instant::now()); while t0.elapsed() < Duration::from_millis(most) && !off.load(Relaxed) && has(id) { nap(120); let s = screen(id); if TRUST.is_match(&s) { return true; } if s != last { last = s; since = Instant::now(); } else if !s.trim().is_empty() && since.elapsed() > Duration::from_millis(500) { return false; } } false };
    if settle(20000) {
        nap(200); let read = get(id).is_some_and(|t| t.ask.lock().unwrap().1.is_some()); told(if read { format!("Answer {name}'s question") } else { format!("Answer {name}'s question in its terminal") }); if !read { show(true); }
        let t0 = Instant::now(); while !off.load(Relaxed) && has(id) && TRUST.is_match(&screen(id)) && t0.elapsed() < Duration::from_secs(300) { nap(300); } if !off.load(Relaxed) { settle(10000); } if !read { show(false); }
    }
    if off.load(Relaxed) { return Err(String::new()); } if !has(id) || !running(id) { return Err(format!("{name} exited before the message was sent")); } Ok(())
}

macro_rules! re { ($($n:ident $r:expr;)*) => { $(static $n: LazyLock<Regex> = LazyLock::new(|| Regex::new($r).unwrap());)* } }
re! {
    TRUST r"(?i)trust this folder|trust the (files|contents) in this|Do you trust|Update available|Update now|new version (is )?available";
    OPT r"^\s*([❯›▸▶●>]\s*)?(?:(\d)([.)])|\[(\d)\])\s+(.+)$"; SUBMIT r"^\s*([❯›▸▶●>]\s*)?Submit$"; RULE r"^[─━╌┄═-]{8,}$"; BOX r"^\[([ x✔✓])\]\s*";
    HINT r"(?i)\b(?:arrow keys?|↑\s*/?\s*↓|up/down|enter to (?:select|confirm|submit)|esc(?:ape)? to cancel|space to (?:select|toggle))\b";
    BREAK r"(?i)^(?:Esc|Press|Enter|Use\s+arrow|↑|↓|Space\s+to)\b"; INPUT r"(?i)^(?:Type something|Type your own(?: answer)?|Other(?:\s*\(.*\))?)\.?…*$";
    AIDER r"^(.*?)(\([A-Za-z]\)[^/\[\]:]+(?:/\([A-Za-z]\)[^/\[\]:]+)+)(?:\s*\[([^\]]+)\])?\s*:?\s*$"; YN r"^(.+\?)\s*(?:\[(y|Y)/(n|N)\]|\((y|Y)/(n|N)\))\s*:?\s*$";
    ON r"^\s*●\s+\S"; OFF r"^\s*[○◯]\s+\S"; POINT r"^\s*([❯›▸▶●])\s+\S"; RADIO r"^\s*[○◯●]\s+\S"; DENT r"^\s{2,}\S"; FRONT r"^(\s*)([❯›▸▶●]\s*|[○◯]\s*)?"; KEY r"\(([A-Za-z])\)([^/]+)";
}
fn boxy(l: &str) -> bool { l.starts_with(['╭', '╰', '│']) }
/// A question on an agent's screen: what it asks, the lines about it, and the choices. Only a list with a pointer at one of them
/// counts, so a numbered list in a reply never does. `nav`: answered with the arrows; `enter`: a letter and Enter.
pub fn question(rows: &[String], cols: usize) -> Option<Value> {
    let mut lines: Vec<String> = rows.iter().map(|l| l.trim_end().to_owned()).collect(); let all = lines.join("\n"); let num = |l: &str| OPT.captures(l).and_then(|m| m.get(2).or(m.get(4)).map(|m| m.as_str().to_owned()));
    let mut first = (0..lines.len()).rfind(|&i| num(&lines[i]).as_deref() == Some("1") && !(i > 0 && OPT.is_match(&lines[i - 1]))); let mut nav = false;
    // Menus without numbers: numbered here, and answered with the arrows.
    let tail = &lines[lines.len().saturating_sub(15)..]; let radios = tail.iter().any(|l| ON.is_match(l)) && tail.iter().any(|l| OFF.is_match(l));
    if first.is_none() && (TRUST.is_match(&all) || HINT.is_match(&all) || radios) { if let Some(at) = lines.iter().rposition(|l| POINT.is_match(l)) {
        let radio = &POINT.captures(&lines[at]).unwrap()[1] == "●"; let row = |l: &str| { let t = l.trim(); !(t.is_empty() || RULE.is_match(t) || BREAK.is_match(t) || HINT.is_match(t) || boxy(t)) && if radio { RADIO.is_match(l) } else { DENT.is_match(l) } };
        let (mut s, mut e) = (at, at); while s > 0 && row(&lines[s - 1]) { s -= 1; } while e + 1 < lines.len() && row(&lines[e + 1]) { e += 1; }
        if e > s { for i in s..=e { let l = &lines[i]; let m = FRONT.captures(l).unwrap(); let p = m.get(2).map_or("", |p| p.as_str()); let n = format!("{}{}{}. {}", &m[1], if p.starts_with(['❯', '›', '▸', '▶', '●']) { p } else { "" }, i - s + 1, &l[m[0].len()..]); lines[i] = n; } first = Some(s); nav = true; }
    } }
    let Some(first) = first else { return inline(&lines) };
    struct O { key: String, label: String, desc: String, on: bool, submit: bool, checked: Option<bool> } let mut o: Vec<O> = vec![];
    for i in first..lines.len() {
        let raw = &lines[i]; let l = raw.trim(); let new = |key: &str, label: &str, on: bool, submit: bool| O { key: key.into(), label: label.into(), desc: String::new(), on, submit, checked: None };
        if let Some(m) = OPT.captures(raw) { if m.get(4).is_some() || m.get(3).is_some_and(|c| c.as_str() == ")") { nav = true; } o.push(new(m.get(2).or(m.get(4)).unwrap().as_str(), m[5].trim(), m.get(1).is_some(), false)); }
        else if let Some(m) = SUBMIT.captures(raw) { o.push(new("", "Submit", m.get(1).is_some(), true)); }
        else if l.is_empty() || RULE.is_match(l) { continue; } else if BREAK.is_match(l) || HINT.is_match(l) || !raw.starts_with(char::is_whitespace) { break; }
        else { let x = o.last_mut()?; if x.desc.is_empty() && lines[i - 1].chars().count() + 20 >= cols { x.label += &format!(" {l}"); } else { if !x.desc.is_empty() { x.desc.push(' '); } x.desc += l; } }
    }
    for x in &mut o { if let Some(m) = BOX.captures(&x.label) { x.checked = Some(&m[1] != " "); let n = m[0].len(); x.label = x.label[n..].into(); } }
    if o.iter().filter(|x| !x.key.is_empty()).count() < 2 || !o.iter().any(|x| x.on) { return None; }
    // What is asked: the nearest line above that ends in "?", else the nearest one.
    let (mut q, mut near) = (None, None); for i in (0..first).rev().take(11) { let l = lines[i].trim(); if RULE.is_match(l) || boxy(l) { break; } if l.ends_with('?') { q = Some(i); break; } if near.is_none() && !l.is_empty() { near = Some(i); } }
    let q = q.or(near); let mut detail: Vec<String> = vec![]; let mut text = q.map_or(String::new(), |q| lines[q].trim().to_owned()); let top = first.saturating_sub(20);
    if TRUST.is_match(&lines[top..].join("\n")) {
        let body: Vec<&str> = lines[top..first].iter().map(|l| l.trim()).filter(|l| !l.is_empty() && !RULE.is_match(l) && !boxy(l)).collect(); if body.is_empty() { return None; } let i = body.iter().position(|l| l.contains('?') || TRUST.is_match(l)).unwrap_or(0);
        text = body[i].find('?').map_or(body[i], |n| &body[i][..=n]).into(); let rest = body[i][text.len()..].trim(); detail = body[..i].iter().copied().chain((!rest.is_empty()).then_some(rest)).chain(body[i + 1..].iter().copied()).take(4).map(Into::into).collect();
    } else { for i in (0..q?).rev() { if detail.len() > 3 { break; } let l = lines[i].trim(); let l = l.strip_prefix('←').map_or(l, str::trim_start); let l = l.strip_suffix('→').map_or(l, str::trim_end); if RULE.is_match(l) || boxy(l) { break; } if !l.is_empty() { detail.insert(0, l.into()); } } }
    let multi = o.iter().any(|x| x.checked.is_some());
    let o: Vec<Value> = o.into_iter().map(|x| { let mut v = json!({ "key": x.key, "label": x.label, "desc": x.desc, "selected": x.on, "submit": x.submit, "input": !x.submit && INPUT.is_match(&x.label) }); if let Some(c) = x.checked { v["checked"] = json!(c); } v }).collect();
    Some(json!({ "tty": true, "question": text, "detail": detail, "nav": nav, "enter": false, "multi": multi, "options": o }))
}
/// "Add it? (Y)es/(N)o [Yes]:" and "Go on? [y/N]", on the last line.
fn inline(lines: &[String]) -> Option<Value> {
    let last = lines.iter().rposition(|l| !l.trim().is_empty())?; let line = lines[last].trim(); let made = |q: &str, detail: Vec<String>, o: Vec<(String, String, bool)>| json!({ "tty": true, "question": q, "detail": detail, "nav": false, "enter": true, "multi": false, "options": o.into_iter().map(|o| json!({ "key": o.0, "label": o.1, "desc": "", "selected": o.2, "submit": false, "input": false })).collect::<Vec<_>>() });
    if let Some(m) = AIDER.captures(line) {
        let l: Vec<(String, String)> = KEY.captures_iter(&m[2]).map(|m| (m[1].to_lowercase(), format!("{}{}", &m[1], &m[2]).trim().to_owned())).collect();
        if l.len() > 1 {
            let def = m.get(3).map_or(String::new(), |d| d.as_str().trim().to_lowercase()); let mut q = m[1].trim().to_owned(); let mut detail = vec![];
            for i in (last.saturating_sub(6)..last).rev() { if !q.is_empty() && detail.len() > 3 { break; } let l = lines[i].trim(); if l.is_empty() || RULE.is_match(l) || boxy(l) { if q.is_empty() { continue; } break; } if q.is_empty() { q = l.into(); } else { detail.insert(0, l.to_owned()); } }
            if q.is_empty() { return None; } return Some(made(&q, detail, l.into_iter().enumerate().map(|(i, (k, l))| { let on = if def.is_empty() { i == 0 } else { l.to_lowercase().starts_with(&def) || k == def }; (k, l, on) }).collect()));
        }
    }
    let m = YN.captures(line)?; let is = |a: usize, b: usize, c: &str| [a, b].iter().any(|i| m.get(*i).is_some_and(|m| m.as_str() == c)); let (y, n) = (is(2, 4, "Y"), is(3, 5, "N"));
    Some(made(m[1].trim(), vec![], vec![("y".into(), "Yes".into(), y || !n), ("n".into(), "No".into(), n && !y)]))
}
#[cfg(test)] mod tests {
    use super::*;
    /// The same screens read by the original's own code (TTY_CASES: made from it).
    #[test] fn reads_as_the_original() {
        let Ok(f) = std::env::var("TTY_CASES") else { return }; let l: Vec<Value> = serde_json::from_slice(&std::fs::read(f).unwrap()).unwrap(); let mut bad = 0;
        for c in &l { let rows: Vec<String> = c["screen"].as_str().unwrap().split('\n').map(Into::into).collect(); let got = question(&rows, c["cols"].as_u64().unwrap() as usize).unwrap_or(Value::Null); let want = &c["want"]; let yes = |v: &Value| v == true;
            let ok = got.is_null() == want.is_null() && (got.is_null() || got["question"] == want["question"] && got["detail"] == want["detail"] && yes(&got["nav"]) == yes(&want["nav"]) && yes(&got["enter"]) == yes(&want["enter"]) && got["multi"] == want["multi"] && got["options"].as_array().unwrap().len() == want["options"].as_array().unwrap().len() && got["options"].as_array().unwrap().iter().zip(want["options"].as_array().unwrap()).all(|(a, b)| a["key"] == b["key"] && a["label"] == b["label"] && a["desc"] == b["desc"] && a["checked"] == b["checked"] && ["selected", "input", "submit"].iter().all(|k| yes(&a[*k]) == yes(&b[*k]))));
            if !ok { bad += 1; println!("{}\n  got  {got}\n  want {want}", c["screen"].as_str().unwrap()); } }
        assert_eq!(bad, 0, "of {}", l.len()); println!("{} screens", l.len());
    }
    #[test] fn a_menu() {
        let l = |s: &str| s.lines().map(String::from).collect::<Vec<_>>(); let q = question(&l("  Allow this command?\n\n  ❯ Yes\n    No, tell it why\n\n  ↑/↓ to move, enter to select"), 80).unwrap(); assert_eq!((q["question"].as_str(), q["nav"] == true, q["options"][1]["label"].as_str()), (Some("Allow this command?"), true, Some("No, tell it why")));
        assert!(question(&l("1. one\n2. two"), 80).is_none()); assert_eq!(question(&l("Add it? (Y)es/(N)o [Yes]:"), 80).unwrap()["options"][0]["selected"], true);
    }
}
