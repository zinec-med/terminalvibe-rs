//! What agents read of a page: the same facts in far fewer tokens. Links and controls become one line each, what is empty,
//! default or unchanged is left out, and after an act only what changed is told: every later model call pays for it again.
use crate::transcript::{cut, flat, num, text, truthy};
use crate::util::*;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

type Obj = Map<String, Value>;
fn take(m: &mut Obj, k: &str) -> Value { m.shift_remove(k).unwrap_or_default() }
fn list(v: &Value) -> &[Value] { v.as_array().map_or(&[], Vec::as_slice) }
fn lines(v: &Value) -> Vec<&str> { list(v).iter().filter_map(Value::as_str).collect() }
/// How an agent sees a page: one text in reading order, each link and control where it stands. Separate lists made it guess
/// which "Add" belongs to which row. Positions and URLs are in the long form.
fn outline_opts(find: bool, more: Option<&Value>) -> Value {
    let mut o = json!({ "outline": true, "noText": true, "maxLinks": 0, "maxControls": 0, "maxChars": 9000 });
    for (k, v) in more.and_then(Value::as_object).into_iter().flatten() { o[k] = v.clone(); }
    if find { o["whole"] = true.into(); }
    o
}
fn long_read(o: &Value) -> bool { o.is_object() && (o["outline"] == true || ["rects", "full", "offset", "noText", "noRects", "viewportOnly", "maxLinks", "maxControls"].iter().any(|k| truthy(&o[*k]))) }
fn view(read: &mut Value, verbose: bool) { if truthy(read) && !verbose && !long_read(read) { *read = outline_opts(truthy(&read["find"]), Some(read)); } }
/// A tool's arguments as the app takes them.
pub fn prepare(method: &str, p: &mut Value) -> Res<()> {
    if !p.is_object() { *p = json!({}); }
    let own = env_var("TERMINALVIBE_PANE_ID");
    if p.get("paneId").is_none() { if let Some(o) = &own { p["paneId"] = o.as_str().into(); } }
    if !truthy(&p["paneId"]) { return Err("paneId is required (TERMINALVIBE_PANE_ID is not set)".into()); }
    // Whose cursor it is: the page may live in another pane than the agent's own.
    if let Some(o) = own.filter(|_| matches!(method, "act" | "navigate" | "run")) { p["callerPaneId"] = o.into(); }
    let verbose = p["verbose"] == true;
    if method == "read" {
        p["browser"] = true.into();
        if !verbose && !long_read(p) { let (max, find) = (p.get("maxChars").cloned().filter(|m| !m.is_null()), truthy(&p["find"])); for (k, v) in outline_opts(find, None).as_object().unwrap() { p[k] = v.clone(); } if let Some(m) = max { p["maxChars"] = m; } }
        if p.get("maxChars").is_none() && p["full"] != true { p["maxChars"] = 4000.into(); }
    } else if let Some(r) = p.get_mut("read") { view(r, verbose); }
    if method == "act" { for k in ["steps", "actions"] { for s in p.get_mut(k).and_then(Value::as_array_mut).into_iter().flatten() { if let Some(r) = s.get_mut("checkpoint").and_then(|c| c.get_mut("read")) { view(r, verbose); } } } }
    Ok(())
}

fn snapshot(s: &Value) -> bool { s["links"].is_array() && s["controls"].is_array() }
const FLAGS: [&str; 9] = ["disabled", "readonly", "checked", "pressed", "selected", "expanded", "draggable", "multiple", "redacted"];
fn at(r: &Value) -> String { r.as_array().map_or(String::new(), |r| format!(" [{}]", r.iter().map(text).collect::<Vec<_>>().join(","))) }
fn control(c: &Value) -> String {
    let (tag, kind) = (text(&c["tag"]), text(&c["type"]));
    let k = if tag == "input" { if kind.is_empty() { "text".into() } else { kind.clone() } } else if tag == "button" || kind.is_empty() || tag == "textarea" || tag == "select" { tag.clone() } else { format!("{tag}:{kind}") };
    // An editable area's label is often its whole content, which the text already has.
    let field = matches!(&*tag, "input" | "textarea" | "select");
    let lim = |s: String| { let t = cut(&s, 160); if field || t.len() == s.len() { s } else { format!("{t}…") } };
    let label = lim(flat(&text(&c["label"])));
    let mut o = format!("{} {k}{}", text(&c["ref"]), at(&c["rect"]));
    if !label.is_empty() { o += &format!(" {}", json!(label)); }
    if truthy(&c["name"]) { o += &format!(" name={}", text(&c["name"])); }
    // A button's value is empty, and a checkbox's "on" is the HTML default: noise.
    let v = text(&c["value"]);
    if truthy(&c["value"]) && !(v == "on" && (kind == "checkbox" || kind == "radio")) && (field || lim(flat(&v)) != label) { o += &format!(" value={}", json!(lim(v))); }
    if !c["options"].is_null() { o += &format!(" options={}", Value::from(list(&c["options"]).iter().map(|x| if x["value"] == x["label"] { x["value"].clone() } else { format!("{}: {}", text(&x["value"]), text(&x["label"])).into() }).collect::<Vec<_>>())); }
    for f in FLAGS { if truthy(&c[f]) { o.push(' '); o += f; } }
    o
}
pub fn compact(s: &Value) -> Value {
    if !snapshot(s) { return s.clone(); }
    let origin = url::Url::parse(s["url"].as_str().unwrap_or("")).ok().map(|u| u.origin()).filter(|o| o.is_tuple()).map(|o| o.ascii_serialization());
    let link = |l: &Value| { let u = text(&l["url"]); let h = origin.as_ref().and_then(|o| u.strip_prefix(&**o)).filter(|r| r.starts_with('/')).unwrap_or(&u); format!("{}{} {} → {h}", text(&l["ref"]), at(&l["rect"]), flat(&text(&l["text"]))) };
    let all = |v: &Value, f: &dyn Fn(&Value) -> String| Value::from(list(v).iter().map(f).collect::<Vec<_>>());
    let mut o = s.as_object().unwrap().clone();
    let (links, controls, frames) = (take(&mut o, "links"), take(&mut o, "controls"), take(&mut o, "frames"));
    let (more_l, more_c) = (take(&mut o, "linksTruncated"), take(&mut o, "controlsTruncated"));
    for k in ["limitations", "storedUrl", "via"] { take(&mut o, k); }
    let (offset, truncated, focused, ready) = (take(&mut o, "offset"), take(&mut o, "truncated"), take(&mut o, "focused"), take(&mut o, "readyState"));
    let mut put = |k: &str, v: Value| { o.insert(k.into(), v); };
    if truthy(&ready) && ready != "complete" { put("readyState", ready); }
    if truthy(&focused) { put("focused", focused.as_object().into_iter().flatten().filter(|x| x.1 != "").map(|(k, v)| (k.clone(), v.clone())).collect::<Obj>().into()); }
    if truthy(&offset) { put("offset", offset); }
    if truthy(&truncated) { put("truncated", truncated); }
    put("links", all(&links, &link));
    if truthy(&more_l) { put("linksTruncated", more_l); }
    put("controls", all(&controls, &control));
    if !list(&frames).is_empty() { put("frames", list(&frames).iter().map(|f| { let mut x = json!({ "url": cut(&flat(&text(&f["url"])), 160), "rect": f["rect"], "text": f["text"], "controls": all(&f["controls"], &control) }); if !list(&f["links"]).is_empty() { x["links"] = all(&f["links"], &link); } x }).collect()); }
    if truthy(&more_c) { put("controlsTruncated", more_c); }
    o.into()
}

/// What was seen last, per page.
#[derive(Default)]
struct Memory { lists: HashMap<String, Seen>, outlines: HashMap<String, (String, String)>, small: u32 }
struct Seen { page: String, order: Vec<String>, lines: HashMap<String, String>, text: Vec<String> }
static SEEN: LazyLock<Mutex<Memory>> = LazyLock::new(Default::default);
fn page_of(s: &Value) -> String { text(&s["url"]).split('#').next().unwrap().into() }
const RECT: &str = r" \[-?\d+,-?\d+,-?\d+,-?\d+\]";
fn no_rect(l: &str) -> String { re!(RECT).replace(l, "").into_owned() }
/// Of a list, only what is new since the last look. Refs are permanent, so the unchanged rest stays usable.
fn changes(key: &str, s: Value, diff: bool) -> Value {
    if !snapshot(&s) || truthy(&s["frames"]) || truthy(&s["offset"]) { SEEN.lock().unwrap().lists.remove(key); return s; }
    let all: Vec<&str> = [lines(&s["links"]), lines(&s["controls"])].concat();
    let id = |l: &str| l.split(' ').next().unwrap().to_owned();
    let mut had = HashSet::new();
    let words: Vec<String> = text(&s["text"]).split('\n').map(str::trim).filter(|t| !t.is_empty() && had.insert(t.to_string())).map(Into::into).collect();
    let now = Seen { page: page_of(&s), order: all.iter().map(|l| id(l)).collect(), lines: all.iter().map(|l| (id(l), l.to_string())).collect(), text: words };
    let mut m = SEEN.lock().unwrap();
    let was = m.lists.remove(key).filter(|w| diff && w.page == now.page);
    let out = was.and_then(|was| {
        let (mut fresh, mut moved) = (vec![], vec![]);
        for r in &now.order {
            let l = &now.lines[r];
            match was.lines.get(r) { Some(o) if o == l => {} Some(o) if no_rect(o) == no_rect(l) => moved.push(format!("{r}{}", re!(RECT).find(l).map_or("", |m| m.as_str()))), _ => fresh.push(l.clone()) }
        }
        if fresh.len() * 2 > all.len() && all.len() > 20 { return None; } // another view: the whole list is the news
        // A list cut at its limit says nothing about what is gone.
        let gone: Vec<&str> = if truthy(&s["linksTruncated"]) || truthy(&s["controlsTruncated"]) { vec![] } else { was.order.iter().filter(|r| !now.lines.contains_key(*r)).map(|r| &**r).collect() };
        let minus = |a: &[String], b: &[String]| { let b: HashSet<&String> = b.iter().collect(); a.iter().filter(|t| !b.contains(t)).cloned().collect::<Vec<_>>() };
        let (new, old) = (minus(&now.text, &was.text), if truthy(&s["truncated"]) { vec![] } else { minus(&was.text, &now.text) });
        let mut o = s.as_object().unwrap().clone();
        for k in ["links", "controls", "text", "totalChars"] { take(&mut o, k); }
        o.insert("onlyChanges".into(), "since your last look; all other refs still work (browser_read lists everything)".into());
        o.insert("new".into(), fresh.into());
        if !new.is_empty() { o.insert("newText".into(), new.join("\n").into()); }
        if !gone.is_empty() { o.insert("gone".into(), gone.join(" ").into()); }
        if !old.is_empty() { o.insert("goneText".into(), cut(&old[..old.len().min(20)].join("\n"), 800).into()); }
        if !moved.is_empty() { o.insert("moved".into(), moved.into()); }
        Some(o.into())
    });
    m.lists.insert(key.into(), now);
    out.unwrap_or(s)
}
fn outline(key: &str, s: &Value, diff: bool, part: bool, keep: bool) -> Value {
    let mut o = s.as_object().unwrap().clone();
    let (t, hidden, found, ready) = (text(&take(&mut o, "outline")), take(&mut o, "hiddenLines"), take(&mut o, "found"), take(&mut o, "readyState"));
    for k in ["links", "controls", "linksTruncated", "controlsTruncated", "limitations", "storedUrl", "text", "offset", "totalChars", "truncated", "focused", "frames", "iframes"] { take(&mut o, k); }
    let page = page_of(s);
    let mut m = SEEN.lock().unwrap();
    let d = m.outlines.get(key).filter(|w| diff && !part && w.0 == page).map(|w| crate::pilot::diff(&w.1, &t)).filter(|d| d.0.len() as f64 <= t.len() as f64 * 0.7);
    if keep { m.outlines.insert(key.into(), (page, t.clone())); }
    if truthy(&ready) && ready != "complete" { o.insert("readyState".into(), ready); }
    let quiet = |t: &str| t.replace('"', "'"); // in JSON every " costs a \ as well
    match d {
        Some((d, n)) => { o.insert("changes".into(), if n > 0 { quiet(&d) } else { "none".into() }.into()); }
        None => { o.insert("page".into(), if !t.is_empty() { quiet(&t) } else if found == 0 { "(no line has these words)".into() } else { "(empty)".into() }.into()); }
    }
    if truthy(&hidden) { o.insert("more".into(), format!("{} lines not shown: browser_read with find:'words' or selector", text(&hidden)).into()); }
    o.into()
}
/// Reads of a part of the page can't be compared with the whole.
fn partial(o: &Value) -> bool { o.is_object() && ["selector", "viewportOnly", "noText", "noRects", "maxLinks", "maxControls", "offset"].iter().any(|k| truthy(&o[*k])) }
/// The answer of the app without what is empty, default or known. `read`: the options the page was read with.
pub fn result(method: &str, r: Value, read: &Value) -> Value {
    if !r.is_object() || !matches!(method, "read" | "act" | "navigate") { return r; }
    let key = format!("{}|{}", text(&r["paneId"]), text(&r["tabId"]));
    let seen = |s: &Value, diff: bool| if s["outline"].is_string() { let part = truthy(&read["selector"]) || truthy(&read["find"]); outline(&key, s, diff, part, !part) } else if partial(read) { compact(s) } else { changes(&key, compact(s), diff) };
    if method == "read" { return seen(&r, false); }
    let act = method == "act";
    let Value::Object(mut o) = r else { unreachable!() };
    let (snap, results) = (take(&mut o, "snapshot"), o.shift_remove("results"));
    // What the page looks like now goes first: agents that cut long results would lose it at the end.
    let results = results.map(|mut l| { for s in l.as_array_mut().into_iter().flatten() { if let Some(c) = s.get_mut("checkpoint").and_then(|c| c.get_mut("snapshot")).filter(|c| truthy(c)) { *c = if c["outline"].is_string() { outline(&key, c, true, false, false) } else { compact(c) }; } } l });
    if truthy(&snap) { o.insert("snapshot".into(), seen(&snap, act)); }
    let mut known: Obj = Map::new();
    let mut step = |s: &Value, batch: bool| -> Value {
        let Value::Object(mut s) = s.clone() else { return s.clone() };
        // acted:true already means trusted events were sent.
        if s.get("acted").is_some_and(truthy) { take(&mut s, "dispatched"); take(&mut s, "trusted"); }
        let tag = |k: &str| s.get(k).filter(|v| truthy(v)).map(|v| v["tag"].clone());
        if tag("target").is_some() && tag("target") == tag("hit") { take(&mut s, "target"); }
        if let Some(h) = s.get_mut("hit").and_then(Value::as_object_mut) { take(h, "stack"); take(h, "rect"); }
        if batch { for k in ["viewport", "zoom", "revision"] { if let Some(v) = s.get(k).cloned() { if known.get(k) == Some(&v) { take(&mut s, k); } else { known.insert(k.into(), v); } } } }
        s.into()
    };
    match results { Some(Value::Array(l)) => { o.insert("results".into(), l.iter().map(|s| step(s, true)).collect()); } Some(l) => { o.insert("results".into(), l); } None if act => return step(&o.into(), false), None => {} }
    o.into()
}

const PLAIN: [&str; 29] = ["action", "acted", "trusted", "dispatched", "hit", "target", "viewport", "viewportChanged", "zoom", "revision", "sceneChanged", "url", "title", "valueLength", "waitedMs", "selected", "checked", "changed", "scrollX", "scrollY", "prevented", "x", "y", "rect", "dragFrom", "dragTo", "stroke", "mode", "found"];
/// A step that simply worked is one line; anything out of the ordinary keeps its details.
fn lean_step(r: &Value, seen: bool) -> Value {
    let Some(o) = r.as_object() else { return r.clone() };
    if r["acted"] == true && o.iter().all(|(k, v)| PLAIN.contains(&&**k) || (k == "gone" && v == true)) {
        let (a, h) = (text(&r["action"]), &r["hit"]);
        let mut t = a.clone();
        if truthy(h) {
            if truthy(&h["tag"]) && h["tag"] != *a { t += &format!(" {}", text(&h["tag"])); }
            if truthy(&h["label"]) { t += &format!(" '{}'", cut(&re!(r"\s+").replace_all(&text(&h["label"]), " "), 40)); }
        }
        if r["selected"].is_array() { t += &format!(" → {}", list(&r["selected"]).iter().map(|o| text(&o["label"])).collect::<Vec<_>>().join(", ")); }
        else if o.contains_key("checked") { t += if truthy(&r["checked"]) { " → on" } else { " → off" }; }
        if !seen && r["sceneChanged"] == false && a.contains("click") { t += " (page unchanged so far)"; }
        return t.into();
    }
    let mut o = o.clone();
    let view = take(&mut o, "viewport");
    for k in ["trusted", "dispatched", "target", "zoom", "revision", "title"] { take(&mut o, k); }
    if truthy(&r["outOfViewport"]) && truthy(&view) { o.insert("viewport".into(), view); }
    if let Some(s) = o.get_mut("checkpoint").and_then(|c| c.get_mut("snapshot")).filter(|s| truthy(s)) { *s = lean_snapshot(s, false); }
    o.into()
}
fn lean_snapshot(s: &Value, rects: bool) -> Value {
    let Some(o) = s.as_object() else { return s.clone() };
    let mut o = o.clone();
    for k in ["paneId", "type", "via", "tabId", "storedUrl"] { take(&mut o, k); }
    let total = take(&mut o, "totalChars");
    let (v, scroll, focused, links, controls, only, moved, gone) = (take(&mut o, "viewport"), take(&mut o, "scroll"), take(&mut o, "focused"), take(&mut o, "links"), take(&mut o, "controls"), take(&mut o, "onlyChanges"), take(&mut o, "moved"), take(&mut o, "goneText"));
    if s["accessible"] == false { return o.into(); }
    take(&mut o, "accessible");
    // A canvas is drawn on by position; everything else is reached by its ref.
    let line = |l: &str| Value::from(re!(r#""([^"\\']*)""#).replace_all(&if rects || l.contains(" canvas [") { l.into() } else { no_rect(l) }, "'$1'").into_owned());
    let n = |v: &Value| v.as_f64().unwrap_or(0.0);
    if s["truncated"].as_bool() == Some(true) || truthy(&s["truncated"]) { o.insert("totalChars".into(), total); }
    if truthy(&v) { o.insert("viewport".into(), format!("{}x{}", text(&v["w"]), text(&v["h"])).into()); }
    if truthy(&scroll) && (n(&scroll["x"]) != 0.0 || n(&scroll["y"]) != 0.0 || (truthy(&v) && (n(&scroll["h"]) > n(&v["h"]) || n(&scroll["w"]) > n(&v["w"])))) { o.insert("scroll".into(), format!("{},{} of {}x{}", text(&scroll["x"]), text(&scroll["y"]), text(&scroll["w"]), text(&scroll["h"])).into()); }
    if truthy(&focused) { o.insert("focused".into(), if truthy(&focused["ref"]) { focused["ref"].clone() } else { focused }); }
    if truthy(&only) { o.insert("onlyChanges".into(), true.into()); }
    if let Some(l) = o.get("new").filter(|l| l.is_array()) { let l: Value = lines(l).into_iter().map(line).collect(); o.insert("new".into(), l); }
    if !list(&links).is_empty() { o.insert("links".into(), lines(&links).into_iter().map(line).collect()); }
    if !list(&controls).is_empty() { o.insert("controls".into(), lines(&controls).into_iter().map(line).collect()); }
    if !moved.is_null() { o.insert("moved".into(), list(&moved).len().into()); }
    if truthy(&gone) { o.insert("goneText".into(), cut(&text(&gone), 300).into()); }
    o.into()
}
/// Last thing before an answer goes out.
pub fn lean(tool: &str, a: &Value, r: Value) -> Value {
    if a["verbose"] == true || !r.is_object() || !matches!(tool, "read" | "act" | "navigate") { return r; }
    if tool == "read" { return lean_snapshot(&r, true); }
    let Value::Object(mut m) = r else { unreachable!() };
    for k in ["paneId", "type", "via", "timings"] { take(&mut m, k); }
    let (loaded, count, total, snap, results, tab) = (take(&mut m, "loaded"), take(&mut m, "count"), take(&mut m, "total"), take(&mut m, "snapshot"), take(&mut m, "results"), take(&mut m, "tabId"));
    let mut o = Map::new();
    if tool == "navigate" && truthy(&a["newTab"]) { o.insert("tabId".into(), tab); }
    o.extend(m);
    if loaded == false { o.insert("loaded".into(), false.into()); }
    if truthy(&results) {
        if count != total { o.insert("stopped".into(), format!("after {} of {}", text(&count), text(&total)).into()); }
        let l: Vec<Value> = list(&results).iter().map(|r| lean_step(r, truthy(&snap))).collect();
        o.insert("done".into(), if l.iter().all(Value::is_string) { l.iter().map(text).collect::<Vec<_>>().join("; ").into() } else { l.into() });
    } else if tool == "act" && o.get("action").is_some_and(truthy) {
        for k in ["trusted", "dispatched", "target"] { take(&mut o, k); }
        if !o.get("outOfViewport").is_some_and(truthy) { take(&mut o, "viewport"); }
        if o.get("zoom").and_then(Value::as_f64) == Some(1.0) { take(&mut o, "zoom"); }
    }
    if truthy(&snap) {
        if snap["accessible"] != false { for k in ["url", "title", "revision"] { if snap.get(k).is_some() { take(&mut o, k); } } } // the newer ones are in there
        o.insert("snapshot".into(), lean_snapshot(&snap, false));
    }
    o.into()
}
/// Said in the results too: a chat that has been going for long never reads the tool descriptions again.
pub fn tip(tool: &str, a: &Value, r: Value) -> Value {
    if !matches!(tool, "read" | "act" | "navigate" | "run") { return r; }
    let Value::Object(o) = r else { return r };
    let steps = [&a["steps"], &a["actions"]].into_iter().find(|s| !s.is_null()).map_or(0, |s| list(s).iter().filter(|s| s["action"] != "wait").count());
    let mut m = SEEN.lock().unwrap();
    m.small = if tool == "act" && steps > 5 { 0 } else { m.small + 1 };
    let only = super::browser_only();
    if truthy(&a["finish"]) || m.small % 6 != if only { 4 } else { 1 } { return o.into(); }
    let batch = "send all that is left as ONE browser_act steps[] with read:true; targets by text/label/role wait to appear.";
    let t = if only { format!("Many small calls: {batch}") } else { format!("More than about 5 calls to go? delegate_task {{harness: yours, browser: true, prompt: the goal, every value, the URL}} is about 3x faster and keeps this chat small. Else {batch}") };
    let mut n = Map::from_iter([("tip".to_owned(), t.into())]);
    n.extend(o);
    n.into()
}
/// A picture has not one pixel per CSS pixel: how to get from it to a click.
pub fn click_at(m: &Value) -> Option<String> {
    let s = m["scale"].as_f64();
    if s == Some(1.0) && !truthy(&m["rect"]) { return None; }
    let at = |v: &str| format!("{}{}", if s == Some(1.0) { v.into() } else { format!("{v} / {}", s.map_or("undefined".into(), |s| num(s).to_string())) }, if truthy(&m["rect"]) { format!(" + {}", text(&m["rect"][v])) } else { String::new() });
    Some(format!("x = {}, y = {} (x, y = position in this picture)", at("x"), at("y")))
}
