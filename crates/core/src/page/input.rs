//! Trusted mouse and keyboard input for a page: hover, focus, dragging and editing work as for a person.
use super::keys::{self, Key, ALT, CTRL, META, SHIFT};
use super::stroke::{self, Pt};
use super::{js_round, Cursor, Frame, Page};
use crate::transcript::{text, truthy};
use crate::util::*;
use serde_json::{json, Value};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

const BUTTONS: [(&str, u8); 3] = [("left", 1), ("right", 2), ("middle", 4)];
const STOPPED: &str = "Aborted (actAbort/stop requested)";
const NO_PASSWORD: &str = "password field; the user enters credentials themselves";
/// What the agent holds, and where its pointer is. Everything in CSS pixels.
#[derive(Default)]
pub struct Hands { x: f64, y: f64, moved: bool, buttons: Vec<&'static str>, mods: u8, keys: Vec<Key>, ups: u32, ended_up: bool, started: u64, foreign: Option<Route>, sent: Vec<Receiver<Res<Value>>> }
/// Input meant for a frame of another site: it goes straight to that frame.
#[derive(Clone)]
struct Route { session: String, inner: Frame, dx: f64, dy: f64 }

fn num(v: &Value) -> Option<f64> { v.as_f64().filter(|n| n.is_finite()) }
/// As JavaScript's Number(v) || 0.
fn loose(v: &Value) -> f64 { match v { Value::Number(n) => n.as_f64().unwrap_or(0.0), Value::String(s) => s.trim().parse().unwrap_or(0.0), Value::Bool(b) => (*b).into(), _ => 0.0 } }
fn whole(v: &Value, max: f64) -> u32 { let n = js_round(loose(v)); if n == 0.0 { 1 } else { n.clamp(1.0, max) as u32 } }
fn button(v: &Value) -> Res<&'static str> {
    let b = if truthy(v) { text(v).to_lowercase() } else { "left".into() };
    BUTTONS.iter().find(|x| x.0 == b).map(|x| x.0).ok_or("button must be \"left\", \"right\", or \"middle\"".into())
}
fn sleep(ms: f64) { if ms > 0.0 { std::thread::sleep(Duration::from_micros((ms * 1000.0) as u64)); } }
fn until(t: Instant, ms: f64) { std::thread::sleep((t + Duration::from_micros((ms * 1000.0) as u64)).saturating_duration_since(Instant::now())); }

impl Page {
    pub(super) fn ticket(&self) -> u64 { let mut l = self.line.lock().unwrap(); l.0 += 1; l.0 - 1 }
    /// Wait for the turn, then do what was asked.
    pub(super) fn input(&self, ticket: u64, op: &Value, c: &Cursor) -> Res<Value> {
        drop(self.turn.wait_while(self.line.lock().unwrap(), |l| l.1 != ticket).unwrap());
        struct Next<'a>(&'a Page);
        impl Drop for Next<'_> { fn drop(&mut self) { self.0.line.lock().unwrap().1 += 1; self.0.turn.notify_all(); self.0.active.fetch_sub(1, SeqCst); self.0.quiet(80); } }
        self.active.fetch_add(1, SeqCst);
        let _next = Next(self);
        if self.gone() { return Err("Browser page is not ready".into()); }
        { let mut h = self.hands.lock().unwrap(); (h.ups, h.ended_up, h.started) = (0, false, now_ms()); }
        self.quiet(250); // the menu of a right click comes a moment later
        let mut r = self.play(op, c)?;
        // What the page still has to handle: releases it can count, and whether it ended on an event that waits for a frame.
        let h = self.hands.lock().unwrap();
        r["ups"] = h.ups.into(); r["frame"] = (!h.ended_up).into();
        Ok(r)
    }
    fn quiet(&self, ms: u64) { self.quiet_until.fetch_max(now_ms() + ms, SeqCst); }
    fn play(&self, op: &Value, c: &Cursor) -> Res<Value> {
        if op["op"] != "batch" { let mut r = self.single(op, c)?; r["zoom"] = self.zoom_factor().into(); return Ok(r); }
        let ops = op["ops"].as_array().filter(|l| (1..=250).contains(&l.len())).ok_or("batch ops must be an array of 1–250 operations")?;
        let (page, zoom, mut out) = (self.place(), self.zoom_factor(), vec![]);
        for (i, o) in ops.iter().enumerate() {
            let at = |e: String| if e.starts_with("[batch:") { e } else { format!("[batch:{i}] {e}") };
            self.check().map_err(at)?;
            if !o.is_object() || o["op"] == "batch" { return Err(format!("Invalid or nested op at batch[{i}]")); }
            // Its points were measured on the page the batch started on; a held button may still be let go.
            if i > 0 && matches!(o["op"].as_str(), Some("click" | "mouseDown" | "move" | "drag" | "wheel")) && ["x", "fromX", "points"].iter().any(|k| o.get(k).is_some()) {
                let changed = if self.place() != page { "URL" } else if self.zoom_factor() != zoom { "zoom" } else { "" };
                if !changed.is_empty() { return Err(format!("[batch:{i}] Page {changed} changed during the batch: read the page again before the next step")); }
            }
            out.push(self.single(o, c).map_err(at)?);
        }
        let h = self.hands.lock().unwrap();
        Ok(json!({ "ok": true, "count": out.len(), "zoom": self.zoom_factor(), "x": h.x, "y": h.y, "results": out }))
    }
    fn check(&self) -> Res<()> { if self.gone() { Err("Browser page was closed during input".into()) } else if self.aborted.load(SeqCst) > self.hands.lock().unwrap().started { Err(STOPPED.into()) } else { Ok(()) } }
    /// Stop now: let go of everything; what is running sees it before its next step.
    pub(super) fn abort(&self) { self.aborted.store(now_ms(), SeqCst); let _ = self.start(&Frame::default(), "void(window.__tvStops=(window.__tvStops||0)+1)", true); self.release(); }
    pub(super) fn aborted_since(&self, t: u64) -> bool { self.aborted.load(SeqCst) > t }

    // ── Single events ──
    fn mouse(&self, kind: &str, mods: u8, more: Value) -> Res<()> {
        if self.gone() { return Err("Browser page was closed during input".into()); }
        let mut h = self.hands.lock().unwrap();
        let held: u8 = BUTTONS.iter().filter(|b| h.buttons.contains(&b.0)).map(|b| b.1).sum();
        let mut p = json!({ "type": kind, "x": h.x, "y": h.y, "modifiers": h.mods | mods, "buttons": held });
        if kind == "mouseMoved" { p["button"] = BUTTONS.iter().find(|b| held & b.1 != 0).map_or("none", |b| b.0).into(); }
        for (k, v) in more.as_object().into_iter().flatten() { p[k] = v.clone(); }
        h.ended_up = kind == "mouseReleased";
        if h.ended_up { h.ups += 1; }
        self.dispatch(&mut h, "Input.dispatchMouseEvent", p);
        Ok(())
    }
    fn dispatch(&self, h: &mut Hands, method: &str, mut p: Value) {
        let Some(r) = h.foreign.clone() else { self.send(None, method, p); return };
        if p["x"].is_number() { p["x"] = (p["x"].as_f64().unwrap_or(0.0) - r.dx).into(); p["y"] = (p["y"].as_f64().unwrap_or(0.0) - r.dy).into(); }
        let rx = self.send(Some(&r.session), method, p);
        h.sent.push(rx); // answered once the frame has handled it, so nothing is left for the page to settle
    }
    fn key(&self, down: bool, code: &str, mods: u8, repeat: bool) -> Res<()> {
        if self.gone() { return Err("Browser page was closed during input".into()); }
        let mut h = self.hands.lock().unwrap();
        let m = h.mods | mods;
        let (key, place, vk) = keys::dom(code, m & SHIFT != 0);
        let mut p = json!({ "type": if down { "rawKeyDown" } else { "keyUp" }, "modifiers": m, "key": key, "code": place, "windowsVirtualKeyCode": vk });
        if repeat { p["autoRepeat"] = true.into(); }
        h.ended_up = !down;
        if !down { h.ups += 1; }
        self.own_keys.lock().unwrap().push((down, vk as i32, Instant::now()));
        self.dispatch(&mut h, "Input.dispatchKeyEvent", p);
        Ok(())
    }
    fn char(&self, t: &str, mods: u8) { let mut h = self.hands.lock().unwrap(); h.ended_up = false; let m = h.mods | mods; self.dispatch(&mut h, "Input.dispatchKeyEvent", keys::text_event(t, m)); }
    fn insert(&self, t: &str) -> Res<()> { let s = self.hands.lock().unwrap().foreign.as_ref().map(|r| r.session.clone()); self.ask(s.as_deref(), "Input.insertText", json!({ "text": t }), 10000).map(|_| ()) }
    fn to(&self, x: Option<f64>, y: Option<f64>) { let mut h = self.hands.lock().unwrap(); (h.x, h.y, h.moved) = (x.unwrap_or(h.x), y.unwrap_or(h.y), true); }
    fn at(&self) -> Pt { let h = self.hands.lock().unwrap(); (h.x, h.y) }
    fn click(&self, down: bool, b: &'static str, count: u32, mods: u8) -> Res<()> {
        { let mut h = self.hands.lock().unwrap(); h.buttons.retain(|x| *x != b); if down { h.buttons.push(b); } }
        self.mouse(if down { "mousePressed" } else { "mouseReleased" }, mods, json!({ "button": b, "clickCount": count }))
    }
    pub(super) fn release(&self) {
        let (b, k, m) = { let mut h = self.hands.lock().unwrap(); (std::mem::take(&mut h.buttons), std::mem::take(&mut h.keys), h.mods) };
        for b in b { let _ = self.click(false, b, 1, 0); }
        for k in k { let _ = self.key(false, &k.code, 0, false); }
        self.let_go(m);
    }
    fn let_go(&self, mods: u8) { for (m, code) in keys::MODS.iter().rev().filter(|m| mods & m.0 != 0) { self.hands.lock().unwrap().mods &= !m; let _ = self.key(false, code, 0, false); } }
    /// With these modifiers down; the ones the agent already holds stay down after it.
    fn with_mods<T>(&self, mods: u8, f: impl FnOnce() -> Res<T>) -> Res<T> {
        let added = mods & !self.hands.lock().unwrap().mods;
        for (m, code) in keys::MODS.iter().filter(|m| added & m.0 != 0) { self.hands.lock().unwrap().mods |= m; self.key(true, code, 0, false)?; }
        let r = f();
        self.let_go(added);
        r
    }
    fn hold(&self, k: &Key) -> Res<()> {
        let mods = if k.shifted { SHIFT } else { 0 };
        let (again, all) = { let mut h = self.hands.lock().unwrap(); let again = h.keys.iter().any(|x| x.code == k.code); if !again { h.keys.push(k.clone()); } (again, h.mods) };
        self.key(true, &k.code, mods, again)?;
        if let Some(t) = k.text.as_ref().filter(|_| !k.unicode && all & (CTRL | ALT | META) == 0) { self.char(t, mods); }
        Ok(())
    }
    fn drop_key(&self, k: &Key) { self.hands.lock().unwrap().keys.retain(|x| x.code != k.code); let _ = self.key(false, &k.code, if k.shifted { SHIFT } else { 0 }, false); }
    fn with_keys<T>(&self, l: &[Key], f: impl FnOnce() -> Res<T>) -> Res<T> {
        let holds = |k: &Key| self.hands.lock().unwrap().keys.iter().any(|x| x.code == k.code);
        let (mut added, mut r) = (vec![], Ok(()));
        for k in l { if !holds(k) { added.push(k); r = self.hold(k); if r.is_err() { break; } } }
        let r = r.and_then(|_| f());
        for k in added.into_iter().rev() { if holds(k) { self.drop_key(k); } } // an abort has let go of them already
        r
    }
    fn press(&self, k: &Key, mods: u8, hold_ms: f64) -> Res<()> {
        if k.unicode && mods == 0 { return self.insert(k.text.as_deref().unwrap_or("")); }
        let mods = mods | if k.shifted { SHIFT } else { 0 } | k.modifier.unwrap_or(0);
        self.with_mods(mods, || {
            if k.modifier.is_some() { sleep(hold_ms); return Ok(()); }
            self.key(true, &k.code, 0, false)?;
            if let Some(t) = k.text.as_ref().filter(|_| self.hands.lock().unwrap().mods & (CTRL | ALT | META) == 0) { self.char(t, 0); }
            sleep(hold_ms);
            self.key(false, &k.code, 0, false)
        })
    }

    // ── Frames of other sites ──
    /// The frame that has the page's focus, if another site's.
    fn focused_frame(&self) -> Option<Frame> {
        if !self.has_foreign() { return None; }
        let mut f = Frame::default();
        for _ in 0..6 { match self.child(&f, "(() => { let el = document.activeElement; while (el && el.shadowRoot && el.shadowRoot.activeElement) el = el.shadowRoot.activeElement; return el && el.tagName === 'IFRAME' ? el : null; })()") { Some(c) => f = c, None => break } }
        f.session.is_some().then_some(f)
    }
    /// The frame under a point, if another site's: down through the frames.
    fn frame_at(&self, x: f64, y: f64) -> Option<Route> {
        if !self.has_foreign() { return None; }
        let (mut f, mut root, mut d) = (Frame::default(), None, (0.0, 0.0));
        for _ in 0..6 {
            let el = format!("(((x, y) => {{ let el = document.elementFromPoint(x, y); for (let n; el && el.shadowRoot && (n = el.shadowRoot.elementFromPoint(x, y)) && n !== el; ) el = n; return el && el.tagName === 'IFRAME' ? el : null; }})({}, {}))", x - d.0, y - d.1);
            let Ok(b) = self.eval_in(&f, &format!("(el => {{ if (!el) return null; const r = el.getBoundingClientRect(); return [r.left + el.clientLeft, r.top + el.clientTop]; }})({el})"), 300) else { break };
            let (Some(bx), Some(by)) = (num(&b[0]), num(&b[1])) else { break };
            let Some(c) = self.child(&f, &el) else { break };
            d = (d.0 + bx, d.1 + by);
            if c.session != f.session { root = c.session.clone().map(|s| (s, d)); }
            f = c;
        }
        root.map(|(session, d)| Route { session, inner: f, dx: d.0, dy: d.1 })
    }
    /// Chromium drops input to another site's frame that appeared or moved in the last half second (against clickjacking)
    /// and still reports it as sent. Nudge the pointer until the frame says it feels it, then do the real thing.
    fn feels(&self, r: &Route, x: f64, y: f64) -> bool {
        let rx = self.start(&r.inner, "new Promise(resolve => { const end = v => { removeEventListener('pointermove', on, true); clearTimeout(timer); resolve(v); }, on = () => end(true), timer = setTimeout(end, 4000, false); addEventListener('pointermove', on, true); })", true);
        for _ in 0..400 {
            self.send(Some(&r.session), "Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": x - r.dx, "y": y - r.dy }));
            match rx.recv_timeout(Duration::from_millis(12)) { Ok(v) => return v.is_ok_and(|v| v["result"]["value"] == true), Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {} Err(_) => return false }
        }
        false
    }
    /// Keys follow the focus, the pointer what is under it.
    fn route(&self, op: &Value) -> Res<()> {
        let kind = op["op"].as_str().unwrap_or("");
        let r = match kind {
            "press" | "keyDown" | "keyUp" | "type" | "paste" => self.focused_frame().and_then(|f| Some(Route { session: f.session.clone()?, inner: f, dx: 0.0, dy: 0.0 })),
            "move" | "click" | "mouseDown" | "drag" | "wheel" => {
                if !self.hands.lock().unwrap().buttons.is_empty() { return Ok(()); } // a held button keeps its frame
                let (h, first) = (self.at(), &op["points"][0]);
                let (x, y) = if kind != "drag" { (num(&op["x"]), num(&op["y"])) } else if first.is_object() { (num(&first["x"]), num(&first["y"])) } else { (num(&op["fromX"]), num(&op["fromY"])) };
                let (x, y) = (x.unwrap_or(h.0), y.unwrap_or(h.1));
                let r = self.frame_at(x, y);
                // Better an error than input that goes nowhere and reads as done.
                if r.as_ref().is_some_and(|r| !self.feels(r, x, y)) { self.hands.lock().unwrap().foreign = None; return Err("The frame under this point takes no input yet (it may still be loading); wait a moment and retry".into()); }
                r
            }
            _ => return Ok(()),
        };
        self.hands.lock().unwrap().foreign = r;
        Ok(())
    }
    /// The field that has the focus: is it a password's, and is its text selected now (if asked for)?
    fn field(&self, select: bool) -> (bool, bool) {
        let f = self.focused_frame().unwrap_or_default();
        let r = self.eval_in(&f, &format!("(() => {{ let el = document.activeElement; while (el && el.shadowRoot && el.shadowRoot.activeElement) el = el.shadowRoot.activeElement;
          const password = !!(el && el.tagName === 'INPUT' && el.type === 'password'); if (password || !{select} || !el) return [password, false];
          if (el.isContentEditable) return [false, !!document.execCommand?.('selectAll', false, null)];
          if (typeof el.select === 'function') {{ try {{ el.select(); return [false, true]; }} catch {{}} }} return [false, false]; }})()"), 3000).unwrap_or_default();
        (r[0] == true, r[1] == true)
    }

    // ── What agents ask for ──
    fn single(&self, op: &Value, c: &Cursor) -> Res<Value> {
        self.route(op)?;
        let r = self.act(op, c);
        let sent = std::mem::take(&mut self.hands.lock().unwrap().sent);
        let end = Instant::now() + Duration::from_secs(1);
        for rx in sent { if rx.recv_timeout(end.saturating_duration_since(Instant::now())) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) { break; } }
        r
    }
    fn act(&self, op: &Value, c: &Cursor) -> Res<Value> {
        let kind = op["op"].as_str().unwrap_or("");
        let keyed = matches!(kind, "press" | "keyDown" | "keyUp");
        let (mods, held) = if keyed { (0, vec![]) } else { keys::split(&op["modifiers"])? };
        if held.is_empty() { return self.act_with(kind, op, mods, c); }
        self.with_mods(mods, || self.with_keys(&held, || self.act_with(kind, op, 0, c)))
    }
    fn act_with(&self, kind: &str, op: &Value, mods: u8, c: &Cursor) -> Res<Value> {
        let z = self.zoom_factor();
        let quiet = op["silentCursor"] == true;
        let emit = |mut e: Value| if !quiet { e["zoom"] = z.into(); if !op["label"].is_null() && e["kind"] != "moveStep" && e["kind"] != "dragMove" { e["label"] = op["label"].clone(); } c.emit(e); };
        let here = |k: &str, more: Value| { let (x, y) = self.at(); let mut e = json!({ "kind": k, "x": x, "y": y }); for (k, v) in more.as_object().into_iter().flatten() { e[k] = v.clone(); } emit(e); };
        let fast = truthy(&op["fast"]);
        let place = |more: Value| { let (x, y) = self.at(); let mut o = json!({ "ok": true, "x": x, "y": y }); for (k, v) in more.as_object().into_iter().flatten() { o[k] = v.clone(); } Ok(o) };
        let pts = |l: &[Pt]| Value::from(l.iter().map(|p| json!({ "x": p.0, "y": p.1 })).collect::<Vec<_>>());
        let hold_ms = loose(&op["holdMs"]).clamp(0.0, 5000.0);
        let count = whole(&op["clickCount"], 3.0);
        match kind {
            "sleep" => {
                let ms = loose(&op["ms"]).clamp(0.0, 10000.0);
                if truthy(&op["label"]) { emit(json!({ "kind": "wait" })); }
                sleep(ms);
                Ok(json!({ "ok": true, "waitedMs": ms }))
            }
            "releaseAll" => { self.release(); emit(json!({ "kind": "release" })); Ok(json!({ "ok": true })) }
            "zoom" => {
                let now = *self.zoom.lock().unwrap();
                let level = match op["zoom"].as_str() { Some("reset") => 0.0, Some("in") => (now + 0.5).clamp(-5.0, 5.0), Some("out") => (now - 0.5).clamp(-5.0, 5.0), _ => (loose(&op["zoom"]) / 100.0).ln() / 1.2f64.ln() };
                if (level - now).abs() >= 0.001 {
                    let width = || self.eval("innerWidth", 1000).unwrap_or_default();
                    let before = width();
                    if let Some(w) = super::WIRE.get() { w.set_zoom(self.id, level); }
                    for _ in 0..25 { if width() != before { break; } sleep(8.0); } // what is measured next must be the new layout's
                }
                Ok(json!({ "ok": true }))
            }
            "move" => {
                let h = self.at();
                let from = match (num(&op["fromX"]), num(&op["fromY"])) { (Some(x), Some(y)) => (x, y), _ => h };
                let (n, ms) = if fast { (1.0, 0.0) } else { (js_round(num(&op["segments"]).unwrap_or(1.0)).clamp(1.0, 200.0), num(&op["durationMs"]).unwrap_or(0.0).clamp(0.0, 5000.0)) };
                let end = (num(&op["x"]).unwrap_or(h.0), num(&op["y"]).unwrap_or(h.1));
                let stream = !quiet && ms > 0.0 && n > 1.0;
                let (t, mut told, mut new) = (Instant::now(), Instant::now(), vec![]);
                if stream { emit(json!({ "kind": "moveStart", "x": from.0, "y": from.1 })); }
                for i in 1..=n as u32 {
                    self.check()?;
                    let f = f64::from(i) / n;
                    self.to(Some(from.0 + (end.0 - from.0) * f), Some(from.1 + (end.1 - from.1) * f));
                    self.mouse("mouseMoved", mods, Value::Null)?;
                    if stream { new.push(self.at()); if f < 1.0 && (ms / n >= 12.0 || told.elapsed() >= Duration::from_millis(12)) { told = Instant::now(); here("moveStep", json!({ "pts": pts(&std::mem::take(&mut new)) })); } }
                    if f < 1.0 { until(t, ms * f); }
                }
                if stream { here("moveEnd", json!({ "pts": pts(&new) })); } else { here("move", Value::Null); }
                place(Value::Null)
            }
            "mouseDown" | "mouseUp" => {
                let b = button(&op["button"])?;
                let there = { let h = self.hands.lock().unwrap(); h.moved && num(&op["x"]) == Some(h.x) && num(&op["y"]) == Some(h.y) };
                self.to(num(&op["x"]), num(&op["y"]));
                // Hover first, even at the same place: the page may have scrolled since. And a drag needs its last bit of way.
                self.mouse("mouseMoved", mods, Value::Null)?;
                let down = kind == "mouseDown";
                if down && !fast && !there { sleep(12.0); }
                self.click(down, b, count, mods)?;
                here(kind, json!({ "button": b }));
                if down && b == "right" { self.quiet(500); }
                place(json!({ "button": b, "buttons": self.hands.lock().unwrap().buttons.clone() }))
            }
            "click" => {
                let b = button(&op["button"])?;
                self.to(num(&op["x"]), num(&op["y"]));
                self.with_mods(mods, || {
                    self.mouse("mouseMoved", 0, Value::Null)?;
                    for n in 1..=count { self.click(true, b, n, 0)?; sleep(hold_ms); self.click(false, b, n, 0)?; }
                    Ok(())
                })?;
                here("click", json!({ "button": b, "clickCount": count }));
                if b == "right" { self.quiet(500); }
                place(json!({ "button": b, "clickCount": count }))
            }
            "drag" => self.drag(op, mods, fast, quiet, &here, &pts),
            "wheel" => {
                self.to(num(&op["x"]), num(&op["y"]));
                let (dx, dy, n) = (num(&op["dx"]).unwrap_or(0.0), num(&op["dy"]).unwrap_or(0.0), whole(&op["steps"], 40.0));
                here("wheel", json!({ "dx": dx, "dy": dy }));
                self.with_mods(mods, || {
                    self.mouse("mouseMoved", 0, Value::Null)?;
                    for i in 1..=n { self.mouse("mouseWheel", 0, json!({ "deltaX": js_round(dx / f64::from(n)), "deltaY": js_round(dy / f64::from(n)) }))?; if !fast && i < n { sleep(12.0); } }
                    Ok(())
                })?;
                place(Value::Null)
            }
            "press" | "keyDown" | "keyUp" => {
                let k = keys::parse(&text(&op["key"]), &op["modifiers"])?;
                emit(json!({ "kind": "key", "action": kind, "key": op["key"], "x": op["x"], "y": op["y"] }));
                let state = || { let h = self.hands.lock().unwrap(); json!({ "ok": true, "keyCode": k.key.code, "heldMods": keys::MODS.iter().filter(|m| h.mods & m.0 != 0).map(|m| m.1.to_lowercase()).collect::<Vec<_>>(), "heldKeys": h.keys.iter().map(|k| &k.code).collect::<Vec<_>>() }) };
                if kind == "press" {
                    let n = whole(&op["repeat"], 50.0);
                    let mods = k.mods;
                    let all = || { for i in 1..=n { self.check()?; self.press(&k.key, mods, hold_ms)?; if !fast && hold_ms > 0.0 && i < n { sleep(2.0); } } Ok(()) };
                    if k.held.is_empty() { all()?; } else { self.with_mods(mods, || self.with_keys(&k.held, all))?; }
                    return Ok(json!({ "ok": true, "keyCode": k.key.code, "repeat": n }));
                }
                let down = kind == "keyDown";
                let own = k.key.modifier.unwrap_or(0);
                if down {
                    for (m, code) in keys::MODS.iter().filter(|m| (k.mods | own) & m.0 != 0) { if own == *m || self.hands.lock().unwrap().mods & m == 0 { self.hands.lock().unwrap().mods |= m; self.key(true, code, 0, false)?; } }
                    if own == 0 { for x in k.held.iter().chain([&k.key]) { self.hold(x)?; } }
                } else {
                    if own == 0 { for x in [&k.key].into_iter().chain(k.held.iter().rev()) { self.drop_key(x); } }
                    self.let_go(if own != 0 { own } else { k.mods });
                }
                Ok(state())
            }
            "type" => {
                let (t, clear) = (text(&op["text"]), op["clear"] == true);
                let delay = if fast { 0.0 } else { loose(&op["delayMs"]).clamp(0.0, 200.0) };
                let mut selected = truthy(&op["preSelected"]);
                if !truthy(&op["preChecked"]) || self.hands.lock().unwrap().foreign.is_some() || (clear && !selected) {
                    let (password, now) = self.field(clear && !selected);
                    if password { return Err(format!("Refusing to type into a {NO_PASSWORD}")); }
                    selected |= now;
                }
                emit(json!({ "kind": "type", "action": "type", "x": op["x"], "y": op["y"] }));
                let mut keys_used = delay > 0.0 || truthy(&op["submit"]);
                if clear {
                    if !selected { self.press(&keys::resolve("a"), keys::modifier("mod").unwrap(), 0.0)?; if !fast { sleep(14.0); } keys_used = true; }
                    if t.is_empty() { self.key(true, "Backspace", 0, false)?; self.key(false, "Backspace", 0, false)?; if !fast { sleep(10.0); } keys_used = true; }
                }
                if delay > 0.0 {
                    let n = t.chars().count();
                    for (i, ch) in t.chars().enumerate() {
                        self.check()?;
                        self.press(&keys::resolve(&match ch { '\n' => "Enter".into(), '\t' => "Tab".into(), c => c.to_string() }), 0, 0.0)?;
                        if i + 1 < n { sleep(delay); }
                    }
                } else if !t.is_empty() { self.insert(&t)?; }
                if truthy(&op["submit"]) { self.press(&keys::resolve("Enter"), 0, 0.0)?; }
                Ok(json!({ "ok": true, "usedInputRouter": keys_used }))
            }
            "paste" => {
                if (!truthy(&op["preChecked"]) || self.hands.lock().unwrap().foreign.is_some()) && self.field(false).0 { return Err(format!("Refusing to paste into a {NO_PASSWORD}")); }
                emit(json!({ "kind": "type", "action": "paste", "x": op["x"], "y": op["y"] }));
                let t = text(&op["text"]);
                // As the page sees it: a paste event with the text, then the text itself unless the page took the event.
                // The user's clipboard stays as it is.
                let f = self.focused_frame().unwrap_or_default();
                let taken = self.eval_in(&f, &format!("(() => {{ let el = document.activeElement; for (let next; (next = el?.shadowRoot?.activeElement || (el?.tagName === 'IFRAME' && el.contentDocument?.activeElement)); ) el = next; if (!el) return false;
                  const win = el.ownerDocument.defaultView, data = new win.DataTransfer(); data.setData('text/plain', {}); return !el.dispatchEvent(new win.ClipboardEvent('paste', {{ bubbles: true, cancelable: true, composed: true, clipboardData: data }})); }})()", json!(t)), 10000)?;
                if taken != true && !t.is_empty() { self.insert(&t)?; }
                Ok(json!({ "ok": true }))
            }
            k => Err(format!("Unknown browser input op: {k}")),
        }
    }
    fn drag(&self, op: &Value, mods: u8, fast: bool, quiet: bool, here: &dyn Fn(&str, Value), pts: &dyn Fn(&[Pt]) -> Value) -> Res<Value> {
        let b = button(&op["button"])?;
        let xy = |p: &Value| (num(&p["x"]).unwrap_or(f64::NAN), num(&p["y"]).unwrap_or(f64::NAN));
        let mut l: Vec<Pt> = match op["points"].as_array().filter(|l| l.len() >= 2) { Some(l) => l.iter().map(xy).collect(), None => vec![(loose(&op["fromX"]), loose(&op["fromY"])), (loose(&op["toX"]), loose(&op["toY"]))] };
        // Chromium hands a page one move per frame: a page that paints slowly or not at all gets even spacing.
        let paints = || self.eval("document.hidden?false:new Promise(r=>requestAnimationFrame(a=>requestAnimationFrame(b=>r(b-a<60))))", 100).is_ok_and(|v| v == true);
        let made = (op["segments"].is_null() && op["durationMs"].is_null() && !fast).then(|| stroke::compile(&l, !paints())).filter(|s| s.points.len() >= 2);
        if let Some(s) = &made { l = s.points.clone(); }
        if l.iter().any(|p| p.0.is_nan() || p.1.is_nan()) { return Err("Invalid drag points".into()); }
        let legs = l.len() - 1;
        let segs = if fast || made.is_some() { legs as f64 } else { js_round(match loose(&op["segments"]) { 0.0 if l.len() == 2 => 12.0, 0.0 => legs as f64, n => n }).clamp(1.0, 200.0) };
        let ms = match &made { _ if fast => 0.0, Some(s) => s.ms, None if op["durationMs"].is_null() && l.len() > 2 => (legs as f64 * 18.0).min(280.0), None => loose(&op["durationMs"]).clamp(0.0, 5000.0) };
        let per = if l.len() == 2 { segs } else { js_round(segs / legs as f64).max(1.0) } as usize;
        let total = per * legs;
        let pause = ms / total as f64;
        let stream = !quiet && ms > 0.0;
        self.with_mods(mods, || {
            let there = { let h = self.hands.lock().unwrap(); h.moved && (h.x, h.y) == l[0] };
            self.to(Some(l[0].0), Some(l[0].1));
            self.mouse("mouseMoved", 0, Value::Null)?;
            if !fast && !there { sleep(16.0); } // tools that wake up on hover would miss a press in the same moment
            self.click(true, b, 1, 0)?;
            if stream { here("dragStart", json!({ "button": b })); }
            let (t, mut told, mut new, mut n) = (Instant::now(), Instant::now(), vec![], 0);
            for w in l.windows(2) {
                for i in 1..=per {
                    self.check()?;
                    let f = i as f64 / per as f64;
                    self.to(Some(w[0].0 + (w[1].0 - w[0].0) * f), Some(w[0].1 + (w[1].1 - w[0].1) * f));
                    self.mouse("mouseMoved", 0, Value::Null)?;
                    n += 1;
                    if stream { new.push(self.at()); if n < total && (pause >= 12.0 || told.elapsed() >= Duration::from_millis(12)) { told = Instant::now(); here("dragMove", json!({ "pts": pts(&std::mem::take(&mut new)) })); } }
                    // One frame at least per move, or the page gets several as one and loses the ones between.
                    if n < total { if made.is_some() { sleep(pause.max(16.0)); } else if ms > 0.0 { until(t, ms * n as f64 / total as f64); } }
                }
            }
            self.click(false, b, 1, 0)?;
            if stream { here("dragEnd", json!({ "button": b, "pts": pts(&new) })); } else { here("dragEnd", json!({ "button": b, "pts": pts(&l), "instant": true })); }
            Ok(())
        })?;
        if b == "right" { self.quiet(500); }
        let info = match &made {
            Some(s) => json!({ "count": l.len(), "spacing": s.spacing, "simplified": s.simplified, "snappedClosed": s.closed, "durationMs": s.ms, "emittedPoints": pts(&l) }),
            None => { let mut o = json!({ "count": l.len(), "segments": total, "legacy": true }); if fast { o["fast"] = true.into(); } o }
        };
        let (x, y) = self.at();
        Ok(json!({ "ok": true, "x": x, "y": y, "button": b, "stroke": info }))
    }
}
