//! browser_run: a script the agent writes, running in the page with a `tv` object that sees painted frames and sends
//! trusted input. One tool call per move is far too slow for what moves by itself (games, canvas apps); here "look, decide,
//! act" takes milliseconds. Nothing is exposed to the page: each tv call waits in a queue in the page (data/page/run.js),
//! and the loop below collects the queue and answers with the next round.
use super::capture::{take, Rect};
use super::{js_round, keys, value, Cursor, Frame, Page};
use crate::transcript::{text, truthy};
use crate::util::*;
use serde_json::{json, Map, Value};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const MAX_CELLS: usize = 16384;
const MAX_FRAME_CELLS: usize = 2_000_000;
const FROZEN_AFTER: u64 = 10000; // ms without any sign of life from the page
fn clamp(v: &Value, lo: f64, hi: f64, or: f64) -> f64 { v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()).filter(|n| n.is_finite()).map_or(or, |n| n.clamp(lo, hi)) }

// ── Reading pixels ──
pub struct Grid { pub cols: usize, pub rows: usize, pub rgb: Vec<u8> }
/// The average colour of the middle of every cell: only the middle, so that grid lines and bevels don't tint it.
pub fn sample(px: &[u8], stride: usize, (left, top, width, height): (usize, usize, usize, usize), cols: usize, rows: usize, share: f64) -> Vec<u8> {
    let mut out = Vec::with_capacity(cols * rows * 3);
    let (cw, ch, inset) = (width as f64 / cols as f64, height as f64 / rows as f64, (1.0 - share) / 2.0);
    let span = |i: usize, size: f64, max: usize| { let a = ((i as f64 + inset) * size).floor().min(max as f64 - 1.0) as usize; (a, (((i + 1) as f64 - inset) * size).ceil().min(max as f64).max(a as f64 + 1.0) as usize) };
    for r in 0..rows {
        let (y0, y1) = span(r, ch, height);
        for c in 0..cols {
            let (x0, x1) = span(c, cw, width);
            let mut sum = [0u64; 3];
            for y in y0..y1 { let i = ((top + y) * stride + left + x0) * 3; for p in px[i..i + (x1 - x0) * 3].chunks_exact(3) { for k in 0..3 { sum[k] += u64::from(p[k]); } } }
            let n = ((y1 - y0) * (x1 - x0)) as f64;
            out.extend(sum.map(|s| js_round(s as f64 / n) as u8));
        }
    }
    out
}
/// The grid as text a model can read: '.' for the most common colour, then A, B, C…; near colours share a character.
pub fn grid_text(g: &Grid, tolerance: f64) -> Value {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let (mut groups, mut cell): (Vec<([u8; 3], usize)>, Vec<usize>) = (vec![], vec![]);
    for p in g.rgb.chunks_exact(3) {
        let far = |k: &[u8; 3]| (0..3).map(|i| k[i].abs_diff(p[i])).max().unwrap();
        let best = (0..groups.len()).min_by_key(|i| far(&groups[*i].0));
        let i = match best { Some(i) if f64::from(far(&groups[i].0)) <= tolerance || groups.len() > LETTERS.len() => i, _ => { groups.push(([p[0], p[1], p[2]], 0)); groups.len() - 1 } };
        groups[i].1 += 1;
        cell.push(i);
    }
    let mut order: Vec<usize> = (0..groups.len()).collect();
    order.sort_by_key(|i| std::cmp::Reverse(groups[*i].1));
    let mut name = vec!['.'; groups.len()];
    for (n, i) in order.iter().enumerate().skip(1) { name[*i] = LETTERS[(n - 1).min(LETTERS.len() - 1)] as char; }
    let palette: Map<String, Value> = order.iter().map(|i| (name[*i].to_string(), format!("#{}", hex(&groups[*i].0)).into())).collect();
    json!({ "palette": palette, "rows": cell.chunks(g.cols).map(|r| r.iter().map(|i| name[*i]).collect::<String>()).collect::<Vec<_>>() })
}
/// `free`: without cols and rows, one cell per CSS pixel, up to that many.
pub fn read_grid(p: &Page, raw: &Value, place: &str, free: Option<usize>) -> Res<Grid> {
    let max = free.unwrap_or(MAX_CELLS);
    let whole = |v: &Value| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()).filter(|n| n.fract() == 0.0 && *n >= 1.0).map(|n| n as usize);
    let check = |c: Option<usize>, r: Option<usize>| match (c, r) { (Some(c), Some(r)) if c.saturating_mul(r) <= max => Ok((c, r)), _ => Err(format!("{place} needs whole numbers cols and rows (at most {max} cells in all)")) };
    let pixels = raw["cols"].is_null() && raw["rows"].is_null() && free.is_some();
    let mut grid = if pixels { (0, 0) } else { check(whole(&raw["cols"]), whole(&raw["rows"]))? };
    let rect = if raw["rect"].is_object() { Some(Rect::of(&raw["rect"]).filter(|r| r.width >= 1.0 && r.height >= 1.0).ok_or("rect must be {x, y, width, height} in CSS pixels")?) } else { None };
    let s = take(p, 9000)?;
    let r = rect.unwrap_or(Rect { x: 0.0, y: 0.0, width: s.width, height: s.height });
    if r.x >= s.width || r.y >= s.height { return Err("The page has no painted frame there (is the rect inside the viewport?)".into()); }
    if pixels { grid = check(whole(&js_round(r.width).into()), whole(&js_round(r.height).into()))?; }
    let share = if pixels { 1.0 } else { clamp(&raw["sample"], 0.05, 1.0, 0.5) };
    let (x, y, w, h) = s.part(r);
    let rgb = sample(s.image.as_raw(), s.image.width() as usize, (x as usize, y as usize, w as usize, h as usize), grid.0, grid.1, share);
    Ok(Grid { cols: grid.0, rows: grid.1, rgb })
}

// ── A tv.* input call as input operations: field by field, for the arguments come from the page ──
fn input(op: &str, a: &Value) -> Option<Res<Vec<Value>>> {
    let num = |k: &str| a[k].as_f64().ok_or_else(|| format!("{k} must be a number"));
    let or0 = |k: &str| if a[k].is_null() { Ok(0.0) } else { num(k) };
    let at = |name: &str| -> Res<Value> { let mut o = json!({ "op": name, "x": num("x")?, "y": num("y")? }); if !matches!(name, "move" | "wheel") { if !a["button"].is_null() { o["button"] = a["button"].clone(); } if a["modifiers"].is_array() { o["modifiers"] = a["modifiers"].clone(); } } Ok(o) };
    let with = |o: Res<Value>, more: Value| o.map(|mut o| { for (k, v) in more.as_object().into_iter().flatten() { o[k] = v.clone(); } vec![o] });
    Some(match op {
        "press" => {
            let Some(l) = a["keys"].as_array().filter(|l| (1..=200).contains(&l.len())) else { return Some(Err("press takes a key or a list of 1–200 keys".into())) };
            let (gap, hold, repeat) = (clamp(&a["gapMs"], 0.0, 1000.0, 0.0), clamp(&a["holdMs"], 0.0, 5000.0, 0.0), clamp(&a["repeat"], 1.0, 50.0, 1.0));
            let mut out = vec![];
            for (i, k) in l.iter().enumerate() {
                let k = text(k);
                if let Err(e) = keys::parse(&k, &Value::Null) { return Some(Err(e)); } // before anything is sent
                if gap > 0.0 && i > 0 { out.push(json!({ "op": "sleep", "ms": gap })); }
                out.push(json!({ "op": "press", "key": k, "holdMs": hold, "repeat": repeat, "silentCursor": true }));
            }
            Ok(out)
        }
        "down" | "up" => Ok(vec![json!({ "op": if op == "down" { "keyDown" } else { "keyUp" }, "key": text(&a["key"]), "silentCursor": true })]),
        "type" => Ok(vec![json!({ "op": "type", "text": crate::transcript::cut(&text(&a["text"]), 10000) })]),
        "click" => with(at("click"), json!({ "clickCount": clamp(&a["count"], 1.0, 3.0, 1.0), "holdMs": clamp(&a["holdMs"], 0.0, 5000.0, 0.0) })),
        "move" | "mouseUp" => with(at(op), Value::Null),
        "mouseDown" => with(at(op), json!({ "fast": true })),
        "wheel" => (|| with(at(op), json!({ "dx": or0("dx")?, "dy": or0("dy")? })))(),
        "drag" => (|| {
            let l = a["points"].as_array().filter(|l| (2..=200).contains(&l.len())).ok_or("drag takes 2–200 points")?;
            let l = l.iter().map(|p| match (p["x"].as_f64(), p["y"].as_f64()) { (Some(x), Some(y)) => Ok(json!({ "x": x, "y": y })), (None, _) => Err("x must be a number"), _ => Err("y must be a number") }).collect::<Result<Vec<_>, _>>()?;
            let mut o = json!({ "op": "drag" });
            if !a["button"].is_null() { o["button"] = a["button"].clone(); }
            if !a["durationMs"].is_null() { o["durationMs"] = clamp(&a["durationMs"], 0.0, 5000.0, 0.0).into(); o["segments"] = (l.len() - 1).into(); }
            if a["fast"] == true { o["fast"] = true.into(); }
            o["points"] = l.into();
            Ok(vec![o])
        })(),
        _ => return None,
    })
}

// ── Runs ──
struct Run { id: String, page: Arc<Page>, max: u64, started: u64, state: Mutex<State>, over: Condvar }
#[derive(Default)]
struct State { stop: Option<String>, logs: Vec<String>, dropped: usize, frames: u32, inputs: usize, end: Option<End> }
#[derive(Default)]
struct End { status: &'static str, ms: u64, reason: Option<String>, frozen: Option<String>, error: Option<String>, value: Value }
static RUNS: Mutex<Vec<Arc<Run>>> = Mutex::new(vec![]);
fn running(p: &Page) -> Option<Arc<Run>> { RUNS.lock().unwrap().iter().find(|r| std::ptr::eq(&*r.page, p) && r.state.lock().unwrap().end.is_none()).cloned() }

pub fn call(p: &Arc<Page>, o: &Value, c: Cursor) -> Res<Value> {
    if truthy(&o["stopAny"]) { return Ok(json!({ "stopped": stop(p, &o["reason"]) })); }
    let run = if truthy(&o["runId"]) {
        let id = text(&o["runId"]);
        let r = RUNS.lock().unwrap().iter().find(|r| r.id == id && Arc::ptr_eq(&r.page, p)).cloned().ok_or_else(|| format!("No run \"{id}\" on this page"))?;
        if o["stop"] == true { stop(p, &"Stopped by the agent".into()); }
        r
    } else { start(p, o, c)? };
    Ok(report(&run, clamp(&o["waitMs"], 0.0, 80000.0, 25000.0) as u64))
}
fn stop(p: &Page, why: &Value) -> bool {
    let Some(r) = running(p) else { return false };
    r.state.lock().unwrap().stop = Some(if truthy(why) { crate::transcript::cut(&text(why), 200).into() } else { "Stopped".into() });
    p.abort();
    true
}
fn start(p: &Arc<Page>, o: &Value, c: Cursor) -> Res<Arc<Run>> {
    if let Some(r) = running(p) { return Err(format!("Run {0} is still going on this page. Wait for it with {{runId:\"{0}\"}}, or end it with {{runId:\"{0}\", stop:true}}.", r.id)); }
    let code = o["code"].as_str().filter(|c| !c.trim().is_empty()).ok_or("code must be JavaScript: the body of an async function that gets `tv`")?;
    if code.encode_utf16().count() > 100_000 { return Err("code is too long (max 100000 characters)".into()); }
    // Parsed first, for a message that says where: nothing runs yet.
    if let Ok(v) = p.ask(None, "Runtime.evaluate", json!({ "expression": format!("0&&(async(tv)=>{{\n{code}\n}})") }), 2000) {
        let e = &v["exceptionDetails"];
        if e.is_object() {
            let n = e["lineNumber"].as_u64().unwrap_or(0) as usize;
            let line = code.lines().nth(n.saturating_sub(1)).unwrap_or("").trim();
            return Err(format!("The script does not parse: script.js:{n} {} {}", crate::transcript::cut(line, 200), e["exception"]["description"].as_str().unwrap_or("SyntaxError")));
        }
    }
    let run = Arc::new(Run { id: format!("run{}", hex(&random_bytes::<3>())), page: p.clone(), max: clamp(&o["maxMs"], 100.0, 600_000.0, 60_000.0) as u64, started: now_ms(), state: Default::default(), over: Condvar::new() });
    { let mut l = RUNS.lock().unwrap(); while l.len() >= 20 { let Some(i) = l.iter().position(|r| r.state.lock().unwrap().end.is_some()) else { break }; l.remove(i); } l.push(run.clone()); }
    // The page must believe it has the focus for as long as the script plays, or games pause themselves.
    p.playing.store(true, SeqCst);
    p.keep_focus();
    let (r, code) = (run.clone(), code.to_owned());
    std::thread::spawn(move || {
        let key = format!("__tvRun_{}", hex(&random_bytes::<8>()));
        let mut end = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drive(&r, &key, &code, &c))).unwrap_or_else(|_| End { status: "failed", error: Some("The run ended unexpectedly".into()), ..Default::default() });
        c.flush();
        end.ms = now_ms() - r.started;
        r.page.send(None, "Runtime.evaluate", json!({ "expression": format!("delete window[{}];0", json!(key)) }));
        r.page.release();
        r.state.lock().unwrap().end = Some(end);
        r.over.notify_all();
        if running(&r.page).is_none() { r.page.playing.store(false, SeqCst); r.page.keep_focus(); } // unless the next run has begun
    });
    Ok(run)
}
fn drive(run: &Arc<Run>, key: &str, code: &str, c: &Cursor) -> End {
    let p = &run.page;
    let failed = |e: String| End { status: "failed", error: Some(e), ..Default::default() };
    let pages = p.pages.load(SeqCst);
    let lost = || if p.gone() { Some("The page was closed") } else if p.pages.load(SeqCst) != pages { Some("The page navigated away") } else { None };
    let late = || now_ms() >= run.started + run.max;
    let why = || run.state.lock().unwrap().stop.clone().or_else(|| if p.gone() { Some("The page was closed".into()) } else if late() { Some(format!("Reached maxMs ({})", run.max)) } else if p.aborted_since(run.started) { Some("Stopped by the user or the agent".into()) } else { None });
    // Cuts short a long list of held keys too.
    let (r, max) = (Arc::downgrade(run), run.max);
    std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(max)); if let Some(r) = r.upgrade().filter(|r| r.state.lock().unwrap().end.is_none()) { r.page.abort(); } });
    let begun = p.start(&Frame::default(), &format!("({})({},async(tv)=>{{\n{code}\n}},{});0", include_str!("../../data/page/run.js").trim_end(), json!(key), include_str!("../../data/page/board.js").trim_end()), true);
    let step = |replies: &[Value], stop: &Option<String>| p.start(&Frame::default(), &format!("window[{}]({},{})", json!(key), Value::from(replies), json!(stop)), true);
    let (mut replies, mut reason, mut told, mut next): (Vec<Value>, Option<String>, _, Option<_>) = (vec![], None, Instant::now(), None);
    let (mut heard, mut last, mut begun) = (Instant::now(), "none".to_owned(), Some(begun));
    let (check, frozen) = (Arc::new(Mutex::new(None::<bool>)), |ms: u128, last: &str| format!("The script froze the page for {}s without an await, so it was killed (the page works again). It got stuck after {last}: look for a loop whose end condition is never met (a search that runs past the edge of the board, for example).", (ms + 500) / 1000));
    let mut checking: Option<Instant> = None;
    loop {
        if let Some(r) = begun.as_ref().and_then(|b| b.try_recv().ok()) { begun = None; if let Err(e) = r.and_then(value) { if lost().is_none() { return failed(format!("The script could not start: {e}")); } } }
        if reason.is_none() { reason = why(); if reason.is_some() { told = Instant::now(); next = None; } }
        // Once told to stop, the script gets a moment to end (its tv calls throw); one that never awaits can't be told.
        if reason.is_some() && told.elapsed() > Duration::from_secs(1) {
            let frozen = p.unfreeze(1500).then(|| "The script was stuck in a loop that never awaits; it was killed and the page works again.".to_owned());
            return End { status: "stopped", reason, frozen, ..Default::default() };
        }
        // Quiet for long: waiting for something, or stuck in a loop that never awaits? Only a frozen page doesn't answer.
        if reason.is_none() && checking.is_none() && heard.elapsed() > Duration::from_secs(2) {
            checking = Some(heard);
            let (c, p) = (check.clone(), p.clone());
            std::thread::spawn(move || { let r = p.unfreeze(FROZEN_AFTER - 2000); *c.lock().unwrap() = Some(r); });
        }
        if let Some(killed) = check.lock().unwrap().take() { let since = checking.take().unwrap_or(heard); if killed { return failed(frozen(since.elapsed().as_millis(), &last)); } heard = Instant::now(); }
        let n = next.get_or_insert_with(|| step(&replies, &reason));
        replies.clear();
        let got = match n.recv_timeout(Duration::from_millis(50)) {
            Err(RecvTimeoutError::Timeout) => { if let Some(l) = lost() { return End { status: "stopped", reason: Some(l.into()), ..Default::default() }; } continue }
            Err(_) => Err("The page was closed".to_owned()),
            Ok(r) => r.and_then(value),
        };
        let got = match got { Ok(v) => v, Err(e) => { std::thread::sleep(Duration::from_millis(100)); return match lost() { Some(l) => End { status: "stopped", reason: Some(l.into()), ..Default::default() }, None => failed(e) } } };
        next = None;
        heard = Instant::now();
        for m in got.as_array().into_iter().flatten() {
            let op = m["op"].as_str().unwrap_or("");
            if op != "log" { last = format!("tv.{op} call #{}", text(&m["id"])); }
            match op {
                "log" => { let mut s = run.state.lock().unwrap(); s.logs.push(text(&m["text"])); if s.logs.len() > 300 { s.logs.remove(0); s.dropped += 1; } continue }
                "done" => return End { status: if reason.is_some() { "stopped" } else { "done" }, value: m["value"].clone(), reason, ..Default::default() },
                "fail" => return if reason.is_some() { End { status: "stopped", reason, ..Default::default() } } else { failed(text(&m["error"])) },
                _ => {}
            }
            let answer = (|| -> Res<Value> {
                if let Some(e) = reason.clone().or_else(why) { return Err(e); }
                let a = &m["args"];
                if op == "frame" {
                    let g = read_grid(p, a, "tv.frame", Some(MAX_FRAME_CELLS))?;
                    run.state.lock().unwrap().frames += 1;
                    let t = if g.cols * g.rows <= MAX_CELLS { grid_text(&g, clamp(&a["tolerance"], 0.0, 255.0, 28.0)) } else { Value::Null };
                    return Ok(json!({ "cols": g.cols, "rows": g.rows, "rgb": b64(&g.rgb), "text": t }));
                }
                let ops = input(op, a).ok_or_else(|| format!("Unknown tv call: {op}"))??;
                let mut ups = 0;
                for l in ops.chunks(250) { ups += p.input(p.ticket(), &json!({ "op": "batch", "ops": l }), c)?["ups"].as_u64().unwrap_or(0); }
                run.state.lock().unwrap().inputs += ops.len();
                Ok(json!({ "ups": ups }))
            })();
            replies.push(match answer { Ok(v) => json!({ "id": m["id"], "value": v }), Err(e) => json!({ "id": m["id"], "error": e }) });
        }
    }
}
/// The outcome so far, and the log lines the agent hasn't seen yet.
fn report(r: &Run, wait: u64) -> Value {
    let mut s = r.over.wait_timeout_while(r.state.lock().unwrap(), Duration::from_millis(wait), |s| s.end.is_none()).unwrap().0;
    let logs = std::mem::take(&mut s.logs);
    let dropped = std::mem::take(&mut s.dropped);
    let mut o = json!({ "runId": r.id, "status": s.end.as_ref().map_or("running", |e| e.status), "elapsedMs": s.end.as_ref().map_or_else(|| now_ms() - r.started, |e| e.ms) });
    if let Some(e) = &s.end {
        for (k, v) in [("reason", &e.reason), ("frozen", &e.frozen), ("error", &e.error)] { if let Some(v) = v { o[k] = v.as_str().into(); } }
        if e.status == "done" || !e.value.is_null() { o["value"] = e.value.clone(); }
    }
    o["logs"] = logs.into();
    if dropped > 0 { o["logsDropped"] = dropped.into(); }
    (o["frames"], o["inputs"]) = (s.frames.into(), s.inputs.into());
    if s.end.is_none() { o["next"] = format!("Still running. Call browser_run {{runId:\"{}\"}} to wait for more, or add stop:true to end it.", r.id).into(); }
    o
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grids() {
        // Only the middle of a cell counts; near colours share a character.
        let mut px = vec![0; 8 * 4 * 3];
        for y in 0..4 { for x in 0..8 { px[(y * 8 + x) * 3] = if x % 4 == 0 { 0 } else if x < 4 { 200 } else { 10 }; } }
        assert_eq!(sample(&px, 8, (0, 0, 8, 4), 2, 1, 0.5), [200, 0, 0, 10, 0, 0]);
        let g = Grid { cols: 2, rows: 2, rgb: vec![0, 0, 0, 9, 9, 9, 255, 0, 0, 5, 5, 5] };
        assert_eq!(grid_text(&g, 28.0), json!({ "palette": { ".": "#000000", "A": "#ff0000" }, "rows": ["..", "A."] }));
        assert_eq!(input("press", &json!({ "keys": ["a", "b"], "gapMs": 5 })).unwrap().unwrap().len(), 3);
        assert!(input("press", &json!({ "keys": ["nokey"] })).unwrap().is_err());
        assert!(input("click", &json!({ "x": "1", "y": 2 })).unwrap().is_err());
        assert!(input("eval", &json!({})).is_none());
    }
}
