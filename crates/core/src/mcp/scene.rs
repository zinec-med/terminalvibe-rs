//! Geometry checks for Excalidraw drawings: bad strokes are refused before they are sent, and the real scene is reported
//! after each call.
use crate::transcript::{text, truthy};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

/// Runs in the page; null when it isn't Excalidraw.
pub const EXPR: &str = include_str!("../../data/agents/scene.js");
type P = (f64, f64);
#[derive(Clone, Default)]
struct El { id: String, kind: String, x: f64, y: f64, w: f64, h: f64, points: Vec<P>, text: Option<String>, inside: Option<String>, from: Option<String>, to: Option<String> }
type Rect = (f64, f64, f64, f64);
fn n(v: &Value) -> f64 { v.as_f64().unwrap_or(0.0) }
fn s(v: &Value) -> Option<String> { v.as_str().filter(|s| !s.is_empty()).map(Into::into) }
fn cut(t: &str, n: usize) -> String { t.chars().take(n).collect() }
fn round(x: f64) -> i64 { (x + 0.5).floor() as i64 }
fn hypot(a: P, b: P) -> f64 { (a.0 - b.0).hypot(a.1 - b.1) }
impl El {
    fn new(v: &Value) -> El {
        let points = v["points"].as_array().into_iter().flatten().map(|p| if p.is_array() { (n(&p[0]), n(&p[1])) } else { (n(&p["x"]), n(&p["y"])) }).collect();
        El { id: text(&v["id"]), kind: text(&v["type"]), x: n(&v["x"]), y: n(&v["y"]), w: n(&v["width"]), h: n(&v["height"]), points, text: s(&v["text"]), inside: s(&v["containerId"]), from: s(&v["from"]), to: s(&v["to"]) }
    }
    fn rect(&self) -> Rect { (self.x.min(self.x + self.w), self.y.min(self.y + self.h), self.x.max(self.x + self.w), self.y.max(self.y + self.h)) }
    fn path(&self) -> Vec<P> { self.points.iter().map(|p| (self.x + p.0, self.y + p.1)).collect() }
    fn shape(&self) -> bool { matches!(self.kind.as_str(), "rectangle" | "diamond" | "ellipse" | "image") }
    fn short(&self) -> String { cut(&self.id, 6) }
}
fn contains(a: Rect, b: Rect) -> bool { a.0 <= b.0 && a.1 <= b.1 && a.2 >= b.2 && a.3 >= b.3 }
fn overlap(a: Rect, b: Rect) -> f64 { (a.2.min(b.2) - a.0.max(b.0)).min(a.3.min(b.3) - a.1.max(b.1)) }
fn distance(p: P, b: Rect) -> f64 { (b.0 - p.0).max(0.0).max(p.0 - b.2).hypot((b.1 - p.1).max(0.0).max(p.1 - b.3)) }
/// Length of the segment inside the box (Liang–Barsky).
fn inside(p: P, q: P, b: Rect) -> f64 {
    let (dx, dy, mut t0, mut t1) = (q.0 - p.0, q.1 - p.1, 0f64, 1f64);
    for (d, n) in [(-dx, p.0 - b.0), (dx, b.2 - p.0), (-dy, p.1 - b.1), (dy, b.3 - p.1)] {
        if d == 0.0 { if n < 0.0 { return 0.0; } } else if d < 0.0 { t0 = t0.max(n / d) } else { t1 = t1.min(n / d) }
    }
    if t1 > t0 { (t1 - t0) * dx.hypot(dy) } else { 0.0 }
}
fn path_inside(p: &[P], b: Rect) -> f64 { p.windows(2).map(|w| inside(w[0], w[1], b)).sum() }

fn check(all: &[El]) -> Vec<(String, String)> {
    let mut bad: Vec<(String, String)> = vec![];
    let texts: Vec<&El> = all.iter().filter(|e| e.kind == "text").collect();
    let shapes: Vec<&El> = all.iter().filter(|e| e.shape()).collect();
    let linear: Vec<&El> = all.iter().filter(|e| e.kind == "arrow" || e.kind == "line").collect();
    let label: HashMap<&str, &El> = texts.iter().filter_map(|t| Some((t.inside.as_deref()?, *t))).collect();
    let name = |e: &El| (if e.kind == "text" { e.text.as_deref() } else { label.get(&*e.id).and_then(|t| t.text.as_deref()) }).map_or_else(|| format!("{} {}", e.kind, e.short()), |t| format!("\"{}\"", cut(t.split('\n').next().unwrap(), 30)));
    let mut add = |id: &str, t: String| bad.push((id.into(), t));
    // A box around other boxes is a group: arrows and shapes may live in it.
    let groups: HashSet<&str> = shapes.iter().filter(|a| shapes.iter().any(|b| !std::ptr::eq(**a, *b) && contains(a.rect(), b.rect()))).map(|a| &*a.id).collect();
    for (i, a) in shapes.iter().enumerate() {
        for b in &shapes[i + 1..] {
            // Unlabelled shapes may be parts of a picture, where overlapping is normal.
            if !label.contains_key(&*a.id) && !label.contains_key(&*b.id) { continue; }
            let (x, y) = (a.rect(), b.rect());
            if overlap(x, y) > 4.0 && !contains(x, y) && !contains(y, x) { add(&b.id, format!("boxes {} and {} overlap", name(a), name(b))); }
        }
        if label.get(&*a.id).is_some_and(|l| l.w > a.w.abs() + 2.0 || l.h > a.h.abs() + 2.0) { add(&a.id, format!("text of {} overflows its box", name(a))); }
    }
    for (i, t) in texts.iter().enumerate() {
        for o in &texts[i + 1..] { if overlap(t.rect(), o.rect()) > 4.0 { add(&o.id, format!("texts {} and {} overlap", name(t), name(o))); } }
        if t.inside.is_some() { continue; }
        for x in &shapes { let (a, b) = (t.rect(), x.rect()); if overlap(a, b) > 4.0 && !contains(b, a) && !contains(a, b) { add(&t.id, format!("text {} sticks out of {}", name(t), name(x))); } }
    }
    let mut pairs = HashSet::new();
    for a in &linear {
        let path = a.path();
        if path.len() < 2 { continue; }
        let (start, end) = (path[0], path[path.len() - 1]);
        let struck: Vec<&&El> = texts.iter().filter(|t| t.inside.as_deref() != Some(&a.id) && path_inside(&path, t.rect()) > 4.0).collect();
        for t in &struck { add(&a.id, format!("{} {} runs through the text {}", a.kind, a.short(), name(t))); }
        if a.kind == "line" { continue; }
        // A joint between connector pieces counts as attached.
        let joins = |p: P| linear.iter().any(|o| !std::ptr::eq(*o, *a) && o.path().iter().any(|q| hypot(p, *q) < 12.0));
        let ends = [(start, &a.from), (end, &a.to)].map(|(p, id)| shapes.iter().find(|s| id.as_ref() == Some(&s.id)).copied().or_else(|| {
            let near = shapes.iter().filter(|s| !groups.contains(&*s.id)).chain(texts.iter().filter(|t| t.inside.is_none())).map(|e| (distance(p, e.rect()), *e)).filter(|d| d.0 <= 24.0);
            near.fold(None, |best: Option<(f64, &El)>, d| if best.as_ref().is_none_or(|b| d.0 < b.0) { Some(d) } else { best }).map(|d| d.1)
        }));
        let of = |e: Option<&El>| e.map_or("nothing".into(), name);
        let l = format!("arrow {} ({} → {})", a.short(), of(ends[0]), of(ends[1]));
        let len: f64 = path.windows(2).map(|w| hypot(w[0], w[1])).sum();
        if len < 24.0 { add(&a.id, format!("{l} is only {} units long, a bare arrowhead: widen the gap between the boxes", round(len))); }
        for x in shapes.iter().filter(|s| !groups.contains(&*s.id)) {
            if !label.get(&*x.id).is_some_and(|t| struck.iter().any(|s| std::ptr::eq(**s, *t))) && path_inside(&path, x.rect()) > 10.0 { add(&a.id, format!("{l} runs inside {}: end it on the border", name(x))); }
        }
        if ends[0].is_none() && !joins(start) { add(&a.id, format!("{l} starts at nothing")); }
        if ends[1].is_none() && !joins(end) { add(&a.id, format!("{l} points at nothing")); }
        if let (Some(x), Some(y)) = (ends[0], ends[1]) {
            if std::ptr::eq(x, y) { add(&a.id, format!("{l} starts and ends at the same box")); }
            else if !pairs.insert(format!("{}>{}", x.id, y.id)) { add(&a.id, format!("{l} is a duplicate: delete one")); }
        }
    }
    bad
}

struct View { zoom: f64, sx: f64, sy: f64, left: f64, top: f64, w: f64, h: f64 }
fn view(v: &Value) -> View { let v = &v["view"]; View { zoom: v["zoom"].as_f64().unwrap_or(1.0), sx: n(&v["scrollX"]), sy: n(&v["scrollY"]), left: n(&v["left"]), top: n(&v["top"]), w: n(&v["w"]), h: n(&v["h"]) } }
fn elements(v: &Value) -> Vec<El> { v["elements"].as_array().into_iter().flatten().map(El::new).collect() }
/// What the agent reads after a call: where everything is now in act coordinates, and what is wrong.
pub fn describe(scene: &Value) -> Map<String, Value> {
    let (v, all) = (view(scene), elements(scene));
    let rect = |e: &El| { let b = e.rect(); [(b.0 + v.sx) * v.zoom + v.left, (b.1 + v.sy) * v.zoom + v.top, (b.2 - b.0) * v.zoom, (b.3 - b.1) * v.zoom].map(round) };
    let labels: HashMap<&str, Option<&str>> = all.iter().filter_map(|e| Some((e.inside.as_deref()?, e.text.as_deref()))).collect();
    let listed: Vec<&El> = all.iter().filter(|e| e.inside.is_none()).collect();
    let bad = check(&all);
    let off = listed.iter().filter(|e| { let [x, y, w, h] = rect(e); x < 0 || y < 0 || (x + w) as f64 > v.w || (y + h) as f64 > v.h }).count();
    let mut o = Map::new();
    o.insert("problems".into(), bad.iter().take(20).map(|p| p.1.clone()).collect());
    if bad.len() > 20 { o.insert("moreProblems".into(), (bad.len() - 20).into()); }
    o.insert("zoom".into(), crate::transcript::num(round(v.zoom * 100.0) as f64 / 100.0));
    if off > 0 { o.insert("partlyOffScreen".into(), off.into()); }
    o.insert("elements".into(), listed.iter().take(60).map(|e| {
        let [x, y, w, h] = rect(e);
        let t = labels.get(&*e.id).copied().flatten().or(e.text.as_deref()).map(|t| format!(" {}", json!(cut(t.split('\n').next().unwrap(), 40)))).unwrap_or_default();
        format!("{} {} [{x},{y},{w},{h}]{t}", e.short(), e.kind)
    }).collect());
    if listed.len() > 60 { o.insert("moreElements".into(), (listed.len() - 60).into()); }
    o
}
fn point(p: &Value) -> Option<P> { Some((p["x"].as_f64()?, p["y"].as_f64()?)) }
fn stroke(s: &Value) -> Option<Vec<&Value>> { match s["points"].as_array() { Some(p) if p.len() > 1 => Some(p.iter().collect()), _ if !s["target"].is_null() && !s["to"].is_null() => Some(vec![&s["target"], &s["to"]]), _ => None } }
/// Walks a batch before it is sent. The reason to refuse it, if any.
pub fn preflight(steps: &[Value], scene: &Value) -> Option<String> {
    let (v, mut drawn, mut tool, mut moved, mut known) = (view(scene), elements(scene), None, None::<String>, true);
    for (i, s) in steps.iter().enumerate() {
        let (at, act) = (format!("step {i}"), s["action"].as_str().unwrap_or(""));
        let keys = if s["key"].is_null() { s["keys"].as_array().map(|k| k.iter().map(text).collect::<Vec<_>>().join("+")).unwrap_or_default() } else { text(&s["key"]) }.to_lowercase();
        if let Some(m) = moved.as_ref().filter(|_| point(&s["target"]).is_some() || stroke(s).is_some_and(|p| p.iter().any(|p| point(p).is_some()))) {
            return Some(format!("{at} uses x/y coordinates after {m} moved the view in the same batch, so they point at the wrong place. Send the view change alone, then take new coordinates from the drawing.elements it returns."));
        }
        if matches!(act, "wheel" | "scroll" | "zoom") || crate::util::re!(r"^shift\+[123!@#]$|^(mod|ctrl|control|meta|cmd)\+(shift\+)?(\+|-|=|0|plus|minus)$").is_match(&keys) { moved = Some(if keys.is_empty() { act.into() } else { keys }); continue; }
        if matches!(act, "press" | "key" | "hotkey") {
            match &*keys {
                "r" | "2" => tool = Some("rectangle"), "d" | "3" => tool = Some("diamond"), "o" | "4" => tool = Some("ellipse"), "a" | "5" => tool = Some("arrow"), "l" | "6" => tool = Some("line"), "p" | "7" | "x" => tool = Some("freedraw"),
                "escape" | "v" | "1" | "h" | "t" | "8" => tool = None,
                k => if k == "delete" || k == "backspace" || k.contains('+') { known = false }, // the scene changes in a way not modelled here
            }
            continue;
        }
        if act == "click" && ["text", "ref"].iter().any(|k| truthy(&s["target"][*k])) { known = false; continue; }
        if act != "drag" { continue; }
        let pts: Option<Vec<P>> = stroke(s).and_then(|p| p.into_iter().map(point).collect());
        let (Some(t), Some(pts)) = (tool, pts) else { known = false; continue };
        let path: Vec<P> = pts.iter().map(|p| ((p.0 - v.left) / v.zoom - v.sx, (p.1 - v.top) / v.zoom - v.sy)).collect();
        let (a, b) = (path[0], path[path.len() - 1]);
        let mut el = El { id: format!("step{i}"), kind: t.into(), x: a.0, y: a.1, w: b.0 - a.0, h: b.1 - a.1, ..Default::default() };
        if t == "arrow" || t == "line" {
            // A drag makes a two-point connector: the waypoints of points[] are lost and it cuts straight across.
            if t == "arrow" && path.len() > 2 { return Some(format!("{at}: dragging an arrow through waypoints draws one straight arrow from the first to the last point. Use a straight arrow in a clear gap, or click each corner with the arrow tool and press Enter.")); }
            el.points = vec![(0.0, 0.0), (el.w, el.h)];
            drawn.push(el);
            let bad: Vec<String> = if known { check(&drawn).into_iter().filter(|p| p.0 == format!("step{i}")).map(|p| p.1).collect() } else { vec![] };
            if !bad.is_empty() { return Some(format!("{at}: {}. Start and end on facing borders, through empty space only.", bad.join("; "))); }
        } else { drawn.push(el); }
        tool = None; // back to the selection tool after one shape
    }
    None
}
