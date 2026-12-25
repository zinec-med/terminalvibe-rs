//! What the phone app asks for: chats, terminals, workspaces. The server is tv_core's; it asks here on threads of its own.
use crate::app::App;
use crate::chat::{api, list, now};
use crate::model::uuid;
use crate::term::{self, Size};
use crate::theme::Rgb;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::vte::ansi::{Color, CursorShape};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tv_core::util::Res;
use tv_core::{shells, terms, threads};

fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
fn yes(v: &Value) -> bool { !matches!(v, Value::Null | Value::Bool(false)) && v != "" && v != 0 }
fn some(s: &str) -> Value { if s.is_empty() { Value::Null } else { json!(s) } }

// ── Asking the window ──
/// An answer: the value; what makes it, away from the window's thread; or one to give when nothing better comes in time.
pub enum Then { Now(Value), Later(Box<dyn FnOnce() -> Res<Value> + Send>), Wait(Value) }
pub type Back = SyncSender<Res<Then>>;
fn later(f: impl FnOnce() -> Res<Value> + Send + 'static) -> Res<Then> { Ok(Then::Later(Box::new(f))) }
/// On the server's thread.
pub fn call(method: &str, args: Value) -> Res<Value> {
    if method == "w:look" { return crate::glass::look(&args); }
    if method == "termStream" { return Ok(stream(args[0].as_str().unwrap_or(""), args[1].as_f64().unwrap_or(0.0) as u64)); }
    let mut args = args; if method == "send" { args[2] = pictures(args[0].as_str().unwrap_or(""), &args[2])?; }
    let end = Instant::now() + Duration::from_secs(12);
    loop {
        let (tx, rx) = sync_channel(1); crate::tell(crate::Ev::Phone(method.into(), args.clone(), tx));
        match rx.recv_timeout(Duration::from_secs(20)).map_err(|_| tv_core::host::NO_PAGE)?? { Then::Now(v) => return Ok(v), Then::Later(f) => return f(), Then::Wait(v) => if Instant::now() >= end { return Ok(v); } else { std::thread::sleep(Duration::from_millis(120)); } }
    }
}
/// Pictures sent along become files of the thread.
fn pictures(id: &str, l: &Value) -> Res<Value> {
    l.as_array().into_iter().flatten().map(|i| { let name = Some(st(i, "name")).filter(|n| !n.is_empty()).unwrap_or("photo.jpg"); let p = threads::save_attachment(id, &json!(name), &json!({ "$b64": i["base64"] }))?; let size = p.as_str().and_then(|p| std::fs::metadata(p).ok()).map_or(0, |m| m.len()); Ok(json!({ "name": name, "path": p, "size": size, "image": true })) }).collect::<Res<Vec<_>>>().map(Value::from)
}
/// The app's files a phone may load.
pub fn asset(rel: &str) -> Option<Vec<u8>> {
    let old = match rel { "openui.js" => "openui.js", "vendor/openui.min.js" => "openui.min.js", "vendor/highlight.min.js" => "highlight.js", "vendor/lucide/names.js" => "names.js", _ => "" };
    if !old.is_empty() { return crate::blocks::asset(old); }
    if let Some(f) = rel.strip_prefix("fonts/").or((rel == "vendor/lucide/lucide.woff2").then_some("lucide.woff2")) { return crate::blocks::font(f); }
    crate::blocks::unpack(include_bytes!("../assets/phone.z"), rel)
}

// ── Terminals: what they print, for the phones that look at them ──
#[derive(Default)] struct Ring { seq: u64, parts: VecDeque<(u64, String)>, size: usize }
type Tap = Arc<(Mutex<Ring>, Condvar)>;
static TAPS: LazyLock<Mutex<HashMap<String, Tap>>> = LazyLock::new(Default::default);
static TAPPED: AtomicBool = AtomicBool::new(false);
fn tap(id: &str) -> Tap { TAPPED.store(true, Relaxed); TAPS.lock().unwrap().entry(id.into()).or_default().clone() }
/// Something was read into a terminal's screen, which is still locked.
pub fn heard(id: &str, text: &str) {
    if !TAPPED.load(Relaxed) || text.is_empty() { return; } let Some(t) = TAPS.lock().unwrap().get(id).cloned() else { return }; let mut r = t.0.lock().unwrap();
    r.seq += 1; let n = r.seq; r.parts.push_back((n, text.into())); r.size += text.len(); while r.size > 512 << 10 && r.parts.len() > 1 { r.size -= r.parts.pop_front().unwrap().1.len(); } t.1.notify_all();
}
fn stream(id: &str, since: u64) -> Value {
    hold_on(id); let t = tap(id); let end = Instant::now() + Duration::from_secs(25); let mut r = t.0.lock().unwrap();
    loop {
        if since > 0 && r.parts.front().is_some_and(|f| since + 1 < f.0) { return json!({ "seq": r.seq, "chunks": [], "reset": true }); }
        let l: Vec<Value> = r.parts.iter().filter(|p| p.0 > since).map(|p| json!({ "seq": p.0, "text": p.1 })).collect(); let left = end.saturating_duration_since(Instant::now());
        if !l.is_empty() || left.is_zero() { return json!({ "seq": r.seq, "chunks": l }); } r = t.1.wait_timeout(r, left).unwrap().0;
    }
}
/// A phone shows a terminal at its own size until it lets go, or isn't heard of any more.
const HOLD: Duration = Duration::from_secs(40);
static HELD: Mutex<Vec<(String, Instant)>> = Mutex::new(vec![]);
static HOLDS: AtomicBool = AtomicBool::new(false);
fn hold_on(id: &str) { if let Some(h) = HELD.lock().unwrap().iter_mut().find(|h| h.0 == id) { h.1 = Instant::now(); } }
fn hold(id: &str) { let mut l = HELD.lock().unwrap(); l.retain(|h| h.0 != id); l.push((id.into(), Instant::now())); HOLDS.store(true, Relaxed); }
fn let_go(id: &str) { HELD.lock().unwrap().retain(|h| h.0 != id); }
pub fn held(id: &str) -> bool { HOLDS.load(Relaxed) && HELD.lock().unwrap().iter().any(|h| h.0 == id && h.1.elapsed() < HOLD) }

/// A terminal's last lines with their colours, as text that draws them again.
fn drawn(id: &str, most: usize) -> Res<Value> {
    let t = tap(id); let v = term::get(id).ok_or("Terminal not found")?; let look = term::colours(); let s = v.screen.lock(); let g = s.term.grid(); let (cols, rows) = (s.size.cols, s.size.rows); let first = (-(g.history_size() as i32)).max(rows as i32 - most as i32); let mut out = String::new();
    let rgb = |c: Rgb, base: u32| format!("{};2;{};{};{}", base + 8, c >> 16 & 255, c >> 8 & 255, c & 255);
    let ink = |c: Color, base: u32| match c { Color::Spec(c) => Some(format!("{};2;{};{};{}", base + 8, c.r, c.g, c.b)), Color::Named(n) if (n as usize) < 16 => Some(look.as_ref().map_or(format!("{};5;{}", base + 8, n as usize), |t| rgb(t.palette[n as usize], base))), Color::Indexed(i) => Some(match (&look, i) { (Some(t), 0..=15) => rgb(t.palette[i as usize], base), _ => format!("{};5;{i}", base + 8) }), _ => None };
    for y in first..rows as i32 {
        if y > first { out.push_str("\r\n"); } let (mut row, mut cur, mut kept, mut inked) = (String::new(), String::new(), 0, false);
        for x in 0..cols {
            let c = &g[Line(y)][Column(x)]; if c.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) { continue; }
            let mut l: Vec<String> = [(Flags::BOLD, 1), (Flags::DIM, 2), (Flags::ITALIC, 3), (Flags::ALL_UNDERLINES, 4), (Flags::INVERSE, 7), (Flags::HIDDEN, 8), (Flags::STRIKEOUT, 9)].into_iter().filter(|f| c.flags.intersects(f.0)).map(|f| f.1.to_string()).collect(); l.extend(ink(c.fg, 30)); l.extend(ink(c.bg, 40)); let key = l.join(";");
            if key != cur { if !cur.is_empty() { row.push_str("\x1b[0m"); } if !key.is_empty() { row.push_str("\x1b["); row.push_str(&key); row.push('m'); } cur = key; }
            row.push(if c.c.is_control() { ' ' } else { c.c }); if crate::graph::marked(c.zerowidth()).is_none() { row.extend(c.zerowidth().into_iter().flatten().filter(|c| !crate::graph::is_mark(**c))); } if c.c != ' ' || !cur.is_empty() { kept = row.len(); inked = !cur.is_empty(); }
        }
        row.truncate(kept); out.push_str(&row); if inked { out.push_str("\x1b[0m"); }
    }
    let at = g.cursor.point; out += &format!("\x1b[{};{}H", at.line.0 + 1, at.column.0 + 1); let m = s.mode(); let mouse = if m.contains(TermMode::MOUSE_MOTION) { 1003 } else if m.contains(TermMode::MOUSE_DRAG) { 1002 } else if m.contains(TermMode::MOUSE_REPORT_CLICK) { 1000 } else { 0 };
    let on: String = [(m.contains(TermMode::ALT_SCREEN), 1049), (m.contains(TermMode::APP_CURSOR), 1), (mouse > 0, mouse), (mouse > 0 && m.contains(TermMode::SGR_MOUSE), 1006)].into_iter().filter(|x| x.0).map(|x| format!("\x1b[?{}h", x.1)).collect(); let seq = t.0.lock().unwrap().seq;
    Ok(json!({ "text": on + &out, "cols": cols, "rows": rows, "seq": seq }))
}

// ── Chats ──
const GONE: &str = "Thread not found";
/// A thread's history as the phone takes it, and what was sent and isn't in it yet.
fn filled(mut v: Value, meta: Value, pending: Vec<(String, i64, i64, Value)>) -> Res<Value> {
    let l: Vec<Value> = if meta["segments"].as_array().is_none_or(Vec::is_empty) { vec![] } else { serde_json::from_str(&threads::history(&meta)?).unwrap_or_default() };
    let mut l = l;
    // An agent that runs in its terminal writes nothing down: the chat keeps what it was told.
    for (i, s) in meta["segments"].as_array().into_iter().flatten().enumerate() { let Some(t) = s["typed"].as_array().filter(|t| !t.is_empty()) else { continue }; while l.len() <= i { let m = &meta["segments"][l.len()]; l.push(json!({ "harness": m["harness"], "sessionId": m["sessionId"], "items": [] })); } let to = crate::chat::list(&mut l[i], "items"); for x in t { let mut m = json!({ "role": "user", "text": x["text"], "ts": tv_core::transcript::iso(x["at"].as_i64().unwrap_or(0) as f64) }); if yes(&x["images"]) { m["images"] = x["images"].clone(); } to.push(m); } }
    let segs: Vec<Value> = l.into_iter().map(|mut s| { for m in s["items"].as_array_mut().into_iter().flatten() { if let Some(o) = m["output"].as_str().filter(|o| o.len() > 4000) { if let Some((i, _)) = o.char_indices().nth(4000) { m["output"] = json!(format!("{}…", &o[..i])); } } } json!({ "harness": s["harness"], "sessionId": st(&s, "sessionId"), "trimmed": s["trimmed"].as_i64().unwrap_or(0), "items": s["items"].take() }) }).collect();
    let flat = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" "); let there = |t: &str, at: i64, after: i64| { let h: String = flat(crate::thread::said(t)).chars().take(60).collect(); let h = h.trim_start_matches(['/', '$']); segs.iter().flat_map(|s| s["items"].as_array().into_iter().flatten()).any(|m| m["role"] == "user" && !yes(&m["stopped"]) && { let t = crate::thread::ms(&m["ts"]); t > after.max(at - 5000) } && flat(st(m, "text")).contains(h)) };
    v["pending"] = pending.into_iter().filter(|p| !there(&p.0, p.1, p.2)).map(|p| p.3).collect(); v["segments"] = json!(segs); Ok(v)
}
/// A picture as an address of its own.
fn data_url(p: &str) -> Value { match api("fs:read-image", &[json!(p), json!({ "svg": true })]) { Ok(r) if yes(&r["data"]) => json!(format!("data:{};base64,{}", st(&r, "mediaType"), st(&r, "data"))), _ => Value::Null } }

impl App {
    pub fn phone_asked(&mut self, method: &str, a: Value, back: Back) { let r = self.phone(method, a); let _ = back.send(r); self.all = true; }
    pub fn phone_tick(&mut self, at: Instant) -> Option<Instant> {
        if !HOLDS.load(Relaxed) { return None; } let mut l = HELD.lock().unwrap(); let n = l.len(); l.retain(|h| h.1 + HOLD > at); let next = l.iter().map(|h| h.1 + HOLD).min(); let free = l.len() != n; HOLDS.store(!l.is_empty(), Relaxed); drop(l); if free { self.layout(); self.all = true; } next
    }
    /// The thread, with a tab: it is going to be used.
    fn phone_chat(&mut self, key: &str) -> Res<String> {
        let mut id = self.thread_id(key).ok_or(GONE)?; if self.tab(&id).is_none() { self.open_thread(key); id = self.chat_by_key(key).ok_or(GONE)?; } self.phone_looks(&id); Ok(id)
    }
    /// What a phone has open is kept up to date like what is on the screen.
    fn phone_looks(&mut self, id: &str) { if !self.is_chat(id) { return; } if !self.chats.contains_key(id) { self.show_chat(id); if let Some(c) = self.chats.get_mut(id) { c.visible = false; } } self.phoned.insert(id.into(), Instant::now()); }
    fn phone_ask(&self, id: &str) -> Value {
        let Some(a) = self.chats.get(id).and_then(|c| c.live.as_ref()).and_then(|l| l.ask.as_ref()) else { return Value::Null }; let multi = yes(&a["multi"]);
        json!({ "id": a["id"], "sdk": true, "question": a["question"], "detail": if a["detail"].is_array() { a["detail"].clone() } else { json!([]) }, "multi": multi, "options": a["options"].as_array().into_iter().flatten().map(|o| { let mut v = json!({ "label": o["label"], "desc": st(o, "desc"), "submit": yes(&o["submit"]), "input": yes(&o["input"]) }); if o["checked"].is_boolean() { v["checked"] = o["checked"].clone(); } v }).collect::<Vec<_>>() })
    }
    fn phone_history(&mut self, key: &str) -> Res<Then> {
        let id = self.thread_id(key).ok_or(GONE)?; self.phone_looks(&id); let v = self.thread_chat(&id).unwrap_or_default(); let cwd = self.thread_cwd(&id); self.branch_of(&cwd, 5); let work = self.chats.get_mut(&id).and_then(|c| c.work()); let o = self.agents.pick(&v); let title = self.thread_title(&id); let quiet = self.thread_settled(&id);
        let sides: Vec<Value> = { let busy = |x: &str| self.chats.get(x).is_some_and(|c| c.turn.is_some() || c.starting.is_some()); self.sides_of(key, &busy) }.into_iter().map(|(s, t)| { let c = self.chats.get_mut(&s); let state = match c { Some(c) => match c.work() { Some(w) if w.wait => "waiting", Some(_) => "working", None if c.engaged() || c.turn.is_some() => "working", None => "idle" }, None => "idle" }; json!({ "id": self.thread_chat(&s).and_then(|c| c["storeId"].as_str().map(str::to_owned)).unwrap_or(s), "title": if t.is_empty() { "Side chat".into() } else { t }, "state": state }) }).collect();
        let parent = |x: &Value| if yes(x) { json!({ "parentId": x["parentId"], "parentTitle": x["parentId"].as_str().and_then(|p| self.thread_name(p)).unwrap_or("Main thread".into()) }) } else { Value::Null };
        let parent = (parent(&v["side"]), parent(&v["subagent"])); let c = self.chats.get(&id); let starting = c.is_some_and(|c| c.starting.is_some() || c.sending);
        let pending = c.map(|c| c.pending.iter().map(|p| (p.text.clone(), p.at, p.after, json!({ "text": p.text, "at": p.at, "resume": p.text.starts_with(crate::chat::RESUME), "steer": p.steer }))).collect()).unwrap_or_default();
        let tasks: Vec<Value> = c.map(crate::trays::tasks).unwrap_or_default().iter().map(|t| { let mut v = json!({ "id": t["id"], "description": t["description"] }); if yes(&t["delegated"]) { v["delegated"] = json!(true); v["harness"] = t["harness"].clone(); v["last"] = t["last"].clone(); } for k in ["startedAt", "kind", "sessionId", "toolUseId"] { v[k] = t[k].clone(); } v }).collect();
        let procs: Vec<Value> = c.map(|c| c.edge.procs.iter().map(|p| json!({ "pid": p["pid"], "command": p["command"], "urls": if p["urls"].is_array() { p["urls"].clone() } else { json!([]) } })).collect()).unwrap_or_default();
        let agent = c.and_then(|c| c.live.as_ref()).map(|l| l.harness.clone()).or(self.agent_in(&id).map(Into::into)).map(|h| self.agents.name(&h).to_owned()); let errors: Vec<Value> = v["errors"].as_array().map(|l| l[l.len().saturating_sub(3)..].to_vec()).unwrap_or_default(); let fork = v["forkOf"].as_str().filter(|k| self.thread_id(k).is_some());
        let queued: Vec<Value> = v["queuedMessages"].as_array().into_iter().flatten().map(|m| json!({ "id": m["id"], "text": m["text"], "at": m["at"].as_i64().unwrap_or(0), "sendAt": m["sendAt"].as_i64().unwrap_or(0), "scheduleMode": st(m, "scheduleMode") })).collect(); let branch = Some(st(&v, "branch").to_owned()).filter(|b| !b.is_empty()).or(self.branch_known(&cwd)).unwrap_or_default();
        let r = json!({ "id": key, "title": title, "cwd": cwd, "branch": branch, "working": work.is_some(), "since": work.as_ref().map_or(0, |w| w.since), "label": work.as_ref().map_or("", |w| &w.label), "ask": self.phone_ask(&id),
            "opts": { "harness": o.harness, "model": o.model, "effort": o.effort, "access": o.access, "modelName": self.agents.model_name(&o, false) }, "pending": [], "queued": queued, "queuePaused": yes(&v["queuePaused"]), "pinned": yes(&v["pinned"]), "settled": work.is_none() && quiet, "agent": agent, "forkOf": fork,
            "interrupted": yes(&v["interruptedAt"]) && !c.is_some_and(|c| c.resuming || c.sending), "starting": starting, "errors": errors, "side": parent.0, "sides": sides, "bringBack": if yes(&v["bringBack"]) { json!({ "title": v["bringBack"]["title"] }) } else { Value::Null }, "subagent": parent.1, "tasks": tasks, "procs": procs, "segments": [] });
        let mut meta = self.thread_meta(&id);
        for (i, s) in v["segments"].as_array().into_iter().flatten().enumerate() { if yes(&s["typed"]) { if let Some(m) = meta["segments"].get_mut(i) { m["typed"] = s["typed"].clone(); } } }
        later(move || filled(r, meta, pending))
    }
    fn phone_send(&mut self, key: &str, a: &Value) -> Res<Then> {
        let id = self.phone_chat(key)?; let typed = a[1].as_str().unwrap_or("").trim().to_owned(); let files = a[2].as_array().cloned().unwrap_or_default(); let text = crate::chat::message(&typed, &files); if text.is_empty() { return Err("Empty message".into()); }
        if let Some(g) = crate::goals::asked(&typed).filter(|g| !g.is_empty()).map(str::to_owned) { self.goal_typed(&id, &g, files); return Ok(Then::Now(json!(true))); }
        let low = typed.to_lowercase(); if let Some(ask) = ["/side", "/btw"].iter().find_map(|w| low.strip_prefix(w).filter(|r| r.is_empty() || r.starts_with(char::is_whitespace)).map(|_| typed[w.len()..].trim().to_owned())) { let s = self.side_chat(&id, &ask, files); return Ok(Then::Now(json!({ "side": self.thread_key(&s) }))); }
        let c = self.chats.get_mut(&id).ok_or(GONE)?; if c.edge.away != 0 { return Err("This thread is working in another app".into()); } let after = c.turn.as_ref().map_or(now(), |t| if t.sent > 0 { t.sent } else { now() }); let working = c.work().is_some(); let hold = c.starting.is_some() || c.sending;
        let mut m = json!({ "id": uuid(), "text": text, "typed": typed, "files": files, "at": now(), "after": after }); let mode = a[3].as_str().unwrap_or("send"); let timed = mode == "schedule";
        if timed { let at = a[4].as_f64().unwrap_or(0.0) as i64; if at <= now() { return Err("Choose a time in the future".into()); } m["sendAt"] = json!(at); m["scheduleMode"] = json!(if a[5] == "clock" { "clock" } else { "countdown" }); let o = self.pick_of(&id).value(); self.chat_set(&id, |c| if c["opts"].is_null() { c["opts"] = o; }); }
        if timed || mode == "queue" || hold { self.chat_set(&id, |c| { let l = list(c, "queuedMessages"); let none = l.is_empty(); l.push(m); if none { c.as_object_mut().unwrap().remove("queuePaused"); } }); self.redraw_chat(&id); } else { self.deliver(&id, m, mode == "steer" && working, false); }
        Ok(Then::Now(json!(true)))
    }
    fn phone_term(&mut self, id: &str) -> Res<()> { let t = self.tab(id).filter(|t| t.plain()).cloned().ok_or("Terminal not found")?; if term::get(id).is_none() { self.show(&t, Size { cols: 80, rows: 24 }); } Ok(()) }
    fn phone(&mut self, method: &str, a: Value) -> Res<Then> {
        let key = a[0].as_str().unwrap_or("").to_owned(); let s = |i: usize| a[i].as_str().unwrap_or("").to_owned(); let ok = |v: Value| Ok(Then::Now(v)); let there = |x: &App| x.thread_id(&key).ok_or(GONE.to_owned());
        match method {
            "threads" => ok(json!(self.phone_threads())), "history" => self.phone_history(&key), "send" => self.phone_send(&key, &a),
            "continue" => { let id = self.phone_chat(&key)?; self.resume_chat(&id); ok(json!(true)) } "stop" => { let id = self.phone_chat(&key)?; self.stop_chat(&id); ok(json!(true)) }
            "respond" => { let id = there(self)?; let Some(l) = self.chats.get_mut(&id).and_then(|c| c.live.as_mut()) else { return ok(json!(false)) }; let Some(q) = l.ask.take() else { return ok(json!(false)) }; crate::chat::tell_sdk("chat-sdk:respond", &[json!(id), q["id"].clone(), a[1].clone()]); self.redraw_chat(&id); ok(json!(true)) }
            "queue" => {
                let id = self.phone_chat(&key)?; let (what, m) = (s(1), s(2)); let v = self.chat_of(&id); let had = v["queuedMessages"].as_array().into_iter().flatten().find(|x| x["id"] == m.as_str()).map(|x| x["text"].clone());
                match (&*what, had) { ("pause", _) => self.queue_act(&id, "pause", &m), ("send", Some(_)) => self.queue_act(&id, "send", &m), ("send", None) => {} (_, None) => return ok(Value::Null), (w, Some(t)) => { self.queue_act(&id, "remove", &m); if w == "edit" { return ok(t); } } } ok(json!(true))
            }
            "sideChat" => { let id = self.phone_chat(&key)?; let n = self.side_chat(&id, &s(1), vec![]); ok(json!(self.thread_key(&n))) }
            "bringBack" => { let id = self.phone_chat(&key)?; if !yes(&self.chat_of(&id)["side"]) { return Err("Not a side chat".into()); } self.edge_does(&id, "use"); ok(json!(true)) }
            "stopTask" => { let id = self.phone_chat(&key)?; self.edge_does(&id, &format!("stop:{}", s(1))); ok(json!(true)) } "stopProc" => { let id = self.phone_chat(&key)?; self.edge_does(&id, &format!("pid:{}", a[1].as_f64().unwrap_or(0.0) as i64)); ok(json!(true)) }
            "openSubagent" => {
                let id = self.phone_chat(&key)?; let u = &a[1]; let h = match st(u, "subHarness").trim().to_lowercase().replace(['_', '-'], " ").as_str() { "codex" => "codex", "opencode" | "open code" => "opencode", _ => "claude" }; let since = st(u, "subSince").parse::<f64>().map_or(json!(now()), |n| json!(n as i64)); let none = "This subagent has no session to open"; if st(u, "subSession").is_empty() { return Err(none.into()); }
                self.show_helper(&id, h, st(u, "subSession"), st(u, "subCall"), st(u, "subTitle"), &since, &some(st(u, "subModel")), matches!(st(u, "subDelegated"), "1" | "true")); let t = self.model.ws.iter().flat_map(|w| w.tabs()).find(|t| t.raw.get("chat").is_some_and(|c| c["subagent"]["call"] == u["subCall"])).map(|t| t.id.clone()).ok_or(none)?; ok(json!(self.thread_key(&t)))
            }
            "fork" => { let id = self.phone_chat(&key)?; let n = self.fork_chat(&id, a[1].as_f64().unwrap_or(0.0) as usize, a[2].as_f64().unwrap_or(0.0) as usize).ok_or("Could not fork this thread")?; ok(json!(self.thread_key(&n))) }
            "setOpts" => { let id = if key == crate::picker::PAGES { key } else { self.phone_chat(&key)? }; let mut o = self.pick_of(&id).value(); for (k, v) in a[1].as_object().into_iter().flatten() { o[k] = v.clone(); } let p = self.agents.pick(&json!({ "opts": o })); self.set_pick(&id, p); ok(json!(true)) }
            "settle" => { let id = there(self)?; self.thread_flag(&id, "settledAt", a[1] == true); ok(json!(true)) }
            "threadAct" => {
                let id = there(self)?; match &*s(1) { "pin" => self.thread_flag(&id, "pinned", yes(&a[2])), "retitle" => self.retitle(&id), "stop-agent" => self.shelf_act("stop", &id, true), "delete" => self.shelf_act("delete", &id, true), "rename" => { let t = s(2); if t.trim().is_empty() { return Err("Empty title".into()); } self.shelf_renamed(&id, &t); } _ => return Err("Unknown action".into()) } ok(json!(true))
            }
            "create" => { let c = a[0].as_str().filter(|c| !c.is_empty()).map(str::to_owned); let id = self.chat_in(c); let key = self.thread_key(&id); ok(json!(key)) }
            "projects" => ok(crate::shelf::projects(self).into_iter().map(|p| json!({ "path": p, "name": crate::shelf::folder(&p) })).collect()),
            "projectIcon" => later(move || api("project:icon", &[json!(key)])),
            "chipInfo" => {
                let id = there(self)?; let w = s(1); let b: Vec<char> = w.chars().collect(); if b.len() < 3 || !matches!(b[0], '/' | '$') || !b[1].is_ascii_alphabetic() || !b[1..].iter().all(|c| c.is_ascii_alphanumeric() || "_:.-".contains(*c)) || "_:.-".contains(b[b.len() - 1]) && b[b.len() - 1] != '_' { return ok(Value::Null); }
                let who = self.hint_agent(&id); let who = self.agents.name(&who).to_owned(); let tell = |x: &Value| { let p = st(x, "path"); json!({ "name": &w[1..], "skill": b[0] == '$' || p.to_lowercase().ends_with("skill.md"), "harnessName": who, "description": if x.is_null() { Value::Null } else if st(x, "description").is_empty() { json!("No description.") } else { x["description"].clone() }, "path": some(p) }) };
                Ok(match self.skill_find(&id, &w) { Some(x) => Then::Now(tell(&x.unwrap_or_default())), None => Then::Wait(tell(&Value::Null)) })
            }
            "complete" => { let id = there(self)?; let q: String = s(2).chars().take(4096).collect(); let what = s(1); Ok(match self.phone_hints(&id, &what, &q) { Some(v) => Then::Now(v), None => Then::Wait(json!([])) }) }
            "chipFile" => {
                let id = there(self)?; let (p, line) = self.path_in(&id, &s(1)); let line = line.trim_start_matches(':').split(':').next().and_then(|n| n.parse::<i64>().ok()).unwrap_or(0);
                later(move || { let kind = api("fs:path-kind", &[json!(p)]).unwrap_or_default(); if kind == "dir" { return Ok(json!({ "dir": true, "path": p, "line": line })); } if !yes(&kind) { return Ok(json!({ "missing": true, "path": p, "line": line })); }
                    let r = api("fs:attachment-preview", &[json!(p)]).unwrap_or_default(); let Some(t) = r["text"].as_str() else { return Ok(json!({ "error": r["error"].as_str().unwrap_or("Couldn’t read this file"), "path": p, "line": line })) }; let cut = t.char_indices().nth(120_000).map(|c| c.0); Ok(json!({ "path": p, "line": line, "text": &t[..cut.unwrap_or(t.len())], "truncated": cut.is_some() })) })
            }
            "chipImage" => { let id = there(self)?; let (p, _) = self.path_in(&id, &s(1)); later(move || Ok(data_url(&p))) }
            "openuiImage" => {
                let (kind, q) = (s(1), s(2)); if kind == "search" { return later(move || Ok(api("image:search", &[json!(q)]).unwrap_or_default())); } if kind == "preview" { return later(move || Ok(api("page:preview-image", &[json!(q)]).unwrap_or_default())); }
                let q = if q.to_lowercase().starts_with("file://") { q[7..].to_owned() } else { q }; let full = q.starts_with(['~', '/']) || q.as_bytes().get(1) == Some(&b':'); let cwd = self.thread_id(&key).map(|i| self.thread_cwd(&i)).filter(|c| !full && !c.is_empty()); let p = cwd.map_or(q.clone(), |c| format!("{}/{q}", c.trim_end_matches(['/', '\\']))); later(move || Ok(data_url(&p)))
            }
            "agents" => {
                self.know_agents(); let h = s(1); let light = a[2] == true; let one = !h.is_empty() && self.agents.known(&h); let mut wait = self.agents.found.is_none();
                if one && !light { let id = self.thread_id(&key); let cwd = id.map(|i| self.thread_cwd(&i)).unwrap_or_default(); self.load_models(&h, &cwd, false); wait |= self.agents.loading.contains(&h); }
                let l: Vec<Value> = if one { vec![h] } else { self.agents.offered() }.into_iter().map(|h| { let g = &self.agents; let m: Vec<Value> = if light { vec![] } else { g.models(&h).into_iter().map(|m| json!({ "id": m.id, "name": m.name, "efforts": m.efforts, "defaultEffort": m.effort })).collect() }; json!({ "id": h, "name": g.name(&h), "bin": g.bin(&h), "models": m, "access": g.access(&h).iter().map(|a| json!({ "id": a.0, "name": a.1 })).collect::<Vec<_>>() }) }).collect();
                Ok(if wait { Then::Wait(json!(l)) } else { Then::Now(json!(l)) })
            }
            "efforts" => ok(Value::Object(["default", "low", "medium", "high", "xhigh", "max", "ultra"].iter().map(|e| (e.to_string(), json!(crate::models::effort_name(e)))).collect::<Map<_, _>>())),
            "workspaces" => ok(self.model.ws.iter().map(|w| json!({ "id": w.id, "label": w.label() })).collect()),
            "createWorkspace" => { let l = s(0).trim().to_owned(); self.add_ws(None, Some(l).filter(|l| !l.is_empty())); let w = self.model.now().ok_or("No workspace")?; ok(json!({ "id": w.id, "label": w.label() })) }
            "sshHosts" => later(|| Ok(shells::ssh_list())),
            "terminals" => {
                let mut out = vec![]; for w in &self.model.ws { for t in w.tabs() { let low = self.beside.get(&t.id).map(|b| b.terms.clone()).unwrap_or_default(); for t in std::iter::once(t).chain(low.iter().filter_map(|i| self.extras.get(i))) { if !t.plain() { continue; } let sh = t.str("shell").unwrap_or("");
                    out.push(json!({ "id": t.id, "locked": t.is("locked"), "wsId": w.id, "wsLabel": if w.label().is_empty() { "Main" } else { w.label() }, "label": t.label(), "cwd": t.str("cwd").unwrap_or(""), "shell": sh, "sshHost": sh.strip_prefix("ssh:"), "pending": false, "updated": term::get(&t.id).map_or(0, |v| v.at.load(Relaxed)) })); } } } ok(json!(out))
            }
            "termScreen" | "termHistory" => { self.phone_term(&key)?; let n = if method == "termScreen" { 400 } else { 3000 }; later(move || drawn(&key, n)) }
            "termInput" => { self.phone_term(&key)?; let t = s(1); if !t.is_empty() { terms::write(&key, t.as_bytes()); } ok(json!(true)) }
            "termResize" => {
                self.phone_term(&key)?; let n = |i: usize, d: f64| a[i].as_f64().filter(|n| *n != 0.0).unwrap_or(d); let size = Size { cols: n(1, 80.0).clamp(10.0, 400.0) as usize, rows: n(2, 24.0).clamp(5.0, 200.0) as usize }; hold(&key);
                if let Some(v) = term::get(&key) { v.screen.lock().resize(size); terms::resize(&key, size.cols as u16, size.rows as u16); v.news.store(true, SeqCst); } self.layout(); ok(json!(true))
            }
            "termRelease" => { if self.tab(&key).is_none() { return ok(json!(false)); } let_go(&key); self.layout(); ok(json!(true)) }
            "termCreate" => {
                let ws = a[0].as_str().filter(|w| self.model.ws.iter().any(|x| x.id == *w)).map_or(self.model.active.clone(), str::to_owned); let from = |k: &str| self.model.ws.iter().find(|w| w.id == ws).and_then(|w| w.raw.get(k)).and_then(Value::as_str).filter(|c| !c.is_empty()).map(str::to_owned);
                let cwd = a[2].as_str().map(str::to_owned).or(from("cwd")).or_else(|| self.set["defaultTerminalPath"].as_str().filter(|s| !s.is_empty()).map(str::to_owned)); let mut t = crate::model::Tab::new(cwd, None); if let Some(x) = a[1].as_str() { t.set("shell", json!(x)); if let Some(h) = x.strip_prefix("ssh:") { t.set("label", json!(h)); } } let id = t.id.clone();
                let w = self.model.ws.iter_mut().find(|w| w.id == ws).ok_or("No workspace")?; let g = w.focused().map(|g| g.id.clone()); w.active = id.clone(); match w.group_mut(&|x| Some(&x.id) == g.as_ref()) { Some(g) => { g.active = id.clone(); g.tabs.push(t); } None => w.layout = Some(crate::model::Node::Group(crate::model::Group::of(t))) } self.changed(); self.phone_term(&id)?; ok(json!(id))
            }
            "termAct" => {
                self.phone_term(&key)?; match &*s(1) { "rename" => { let l: String = s(2).trim().chars().take(80).collect(); if let Some(t) = self.tab_mut(&key).filter(|t| !l.is_empty() && l != t.label()) { t.set("label", json!(l)); t.set("pinLabel", json!(true)); } self.touch(); } "lock" => if self.tab(&key).is_some_and(|t| t.is("locked")) != yes(&a[2]) { self.lock(&key); }, _ => return Err("Unknown action".into()) } self.all = true; ok(json!(true))
            }
            "termClose" => { if self.phone_term(&key).is_err() { return ok(json!(false)); } let_go(&key); TAPS.lock().unwrap().remove(&key); if self.extras.contains_key(&key) { self.shut_inside(&key); } else if self.stays(&key) { return ok(json!(false)); } else { self.drop_tab(&key); } self.changed(); ok(json!(true)) }
            "termOptions" => {
                let t = &self.theme; let h = |c: Rgb| format!("#{c:06x}"); let mut m = json!({ "background": h(t.bg), "foreground": h(t.fg), "cursor": h(t.cursor), "cursorAccent": h(t.bg), "selectionBackground": h(t.selection) }); for (i, n) in ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white", "brightBlack", "brightRed", "brightGreen", "brightYellow", "brightBlue", "brightMagenta", "brightCyan", "brightWhite"].iter().enumerate() { m[*n] = json!(h(t.palette[i])); }
                let v = |k: &str| crate::settings::value(self, k); let f = v("fontFamily"); let f = f.as_str().unwrap_or(""); let f = if f.trim().starts_with("'Courier New'") { f.to_owned() } else { f.replace("'Courier New', monospace", "'Cascadia Mono', 'Menlo', 'DejaVu Sans Mono', 'Liberation Mono', monospace") };
                ok(json!({ "theme": m, "fontFamily": f, "lineHeight": v("lineHeight"), "cursorStyle": match self.look.cursor { CursorShape::Underline => "underline", CursorShape::Beam => "bar", _ => "block" }, "cursorBlink": self.look.blink, "scrollback": self.look.scrollback }))
            }
            _ if method.starts_with("w:") => self.reach(&method[2..], a),
            _ => Err(format!("window.__tvMobile.{method} is not a function"))
        }
    }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn told_in_a_terminal() {
        let v = filled(json!({}), json!({ "id": "tvtest-told", "cwd": "/tmp", "segments": [{ "harness": "cursor", "cwd": "/tmp", "typed": [{ "text": "hello there", "at": 1000 }] }] }), vec![("hello there".into(), 1000, 0, json!({})), ("later".into(), 2000, 0, json!({ "text": "later" }))]).unwrap();
        assert_eq!(v["segments"][0]["items"][0]["text"], "hello there"); assert_eq!(v["segments"][0]["harness"], "cursor"); assert_eq!(v["pending"], json!([{ "text": "later" }]));
    }
    #[test] fn streams() {
        let v = term::open("t-phone", Size { cols: 20, rows: 5 }, &term::Look { scrollback: 100, cursor: CursorShape::Block, blink: false }); term::data("t-phone", "a\x1b[31mred\x1b[0m b\r\n".repeat(8), || ()); while v.reading() { std::thread::yield_now(); }
        let d = drawn("t-phone", 3000).unwrap(); term::open("t-phone2", Size { cols: 9, rows: 2 }, &term::Look { scrollback: 9, cursor: CursorShape::Block, blink: false }); term::data("t-phone2", "\x1b[1mred\x1b[0m".into(), || ()); assert_eq!(drawn("t-phone2", 9).unwrap()["text"], "\x1b[1mred\x1b[0m\r\n\x1b[1;4H"); term::forget("t-phone2"); let t = d["text"].as_str().unwrap(); assert_eq!(t.matches("red").count(), 8); assert!(t.contains("red\x1b[0m b")); assert!(t.ends_with("b\r\n\x1b[5;1H"), "{t:?}"); assert_eq!((&d["cols"], &d["seq"]), (&json!(20), &json!(0))); assert_eq!(drawn("t-phone", 3).unwrap()["text"].as_str().unwrap().matches("red").count(), 2);
        term::data("t-phone", "more".into(), || ()); term::data("t-phone", "é".into(), || ()); let s = stream("t-phone", 0); assert_eq!((s["seq"].as_u64(), s["chunks"][1]["text"].as_str()), (Some(2), Some("é"))); assert_eq!(stream("t-phone", 1)["chunks"].as_array().unwrap().len(), 1);
        for _ in 0..70 { heard("t-phone", &"x".repeat(8000)); } assert_eq!(stream("t-phone", 1)["reset"], true); assert!(!held("t-phone")); hold("t-phone"); assert!(held("t-phone")); let_go("t-phone"); assert!(!held("t-phone")); term::forget("t-phone");
    }
}
