//! What DevTools would show for a browser tab: its console and its failed requests, and what the page is still waiting for.
use super::{page, Page};
use crate::transcript::{cut, text};
use crate::util::*;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;
const KEEP: usize = 200;

#[derive(Default)]
pub struct Logs { lines: Vec<(String, u32)>, open: HashMap<String, Request>, ended: Vec<(String, u64, u64)>, socket: bool }
struct Request { method: String, url: String, kind: String, start: u64, status: i64 }
impl Request {
    /// Can more of the page come of it? Not of images, fonts or beacons.
    fn waits(&self) -> bool { matches!(&*self.kind, "mainFrame" | "subFrame" | "script" | "xhr") }
}
/// Addresses go to agents without credentials, query or hash: those carry tokens.
fn short(raw: &str) -> String {
    let Ok(u) = url::Url::parse(raw) else { return String::new() };
    let host = u.host_str().map_or(String::new(), |h| format!("//{h}{}", u.port().map_or(String::new(), |p| format!(":{p}"))));
    cut(&format!("{}:{host}{}", u.scheme(), u.path()), 300).into()
}
impl Logs {
    fn add(&mut self, line: String) {
        if let Some(l) = self.lines.last_mut().filter(|l| l.0 == line) { l.1 += 1; return; }
        self.lines.push((line, 1));
        if self.lines.len() > KEEP { self.lines.remove(0); }
    }
    /// As in DevTools, a new document starts a new log: an error that is fixed must not show up after a reload.
    pub fn restart(&mut self) { self.lines.clear(); self.socket = false; }
    pub fn read(&self) -> Value {
        let (mut l, mut n) = (vec![], 0);
        for (line, count) in self.lines.iter().rev() {
            n += line.encode_utf16().count();
            if n > 8000 { break; }
            l.push(if *count > 1 { format!("{line} ×{count}") } else { line.clone() });
        }
        l.reverse();
        let older = self.lines.len() - l.len();
        let mut o = json!({ "logs": l });
        if older > 0 { o["olderLogs"] = older.into(); }
        o
    }
    /// The requests since then that are still open; not a poll that was already going round before.
    fn pending(&self, since: u64) -> Vec<String> { self.open.values().filter(|r| r.waits() && r.start >= since).map(|r| format!("{} {}", r.method, short(&r.url))).filter(|u| !self.ended.iter().any(|e| e.0 == *u && e.1 < since && e.2 >= since)).collect() }
}
pub fn console(id: i32, level: &str, message: &str, source: &str, line: i32) {
    let Some(p) = page(id) else { return };
    let at = short(source);
    p.logs.lock().unwrap().add(format!("{level}: {}{}", cut(message, 500), if at.is_empty() { at } else { format!(" ({at}:{line})") }));
}
/// What the page asks of the network (the DevTools protocol's Network events).
pub(super) fn network(p: &Page, method: &str, v: &Value) {
    let id = v["requestId"].as_str().unwrap_or("");
    let mut l = p.logs.lock().unwrap();
    let line = |r: &Request| format!("{} {}", r.method, short(&r.url));
    match method {
        "requestWillBeSent" => {
            if !re!(r"^(https?|wss?):").is_match(v["request"]["url"].as_str().unwrap_or("")) { return; }
            let kind = match v["type"].as_str().unwrap_or("Other") { "Document" if v["requestId"] == v["loaderId"] && v["frameId"].as_str() == p.main.lock().unwrap().as_deref() => "mainFrame".into(), "Document" => "subFrame".into(), "Fetch" | "XHR" => "xhr".into(), t => format!("{}{}", t[..1].to_lowercase(), &t[1..]) };
            let start = l.open.get(id).map_or_else(now_ms, |r| r.start); // a redirect keeps its id
            l.open.insert(id.into(), Request { method: text(&v["request"]["method"]), url: text(&v["request"]["url"]), kind, start, status: 0 });
        }
        "responseReceived" => if let Some(r) = l.open.get_mut(id) { r.status = v["response"]["status"].as_i64().unwrap_or(0); },
        "loadingFinished" | "loadingFailed" => {
            let Some(r) = l.open.remove(id) else { return };
            let u = line(&r);
            // A request the page itself gave up on (leaving, cancelling) did not fail.
            let why = if method == "loadingFailed" { Some(text(&v["errorText"])).filter(|e| e != "net::ERR_ABORTED" && v["canceled"] != true) } else { (r.status >= 400).then(|| r.status.to_string()) };
            if let Some(w) = why { l.add(format!("request failed: {u} {w} ({})", r.kind)); }
            if !r.waits() { return; }
            l.ended.retain(|e| e.0 != u);
            l.ended.push((u, r.start, now_ms()));
            if l.ended.len() > KEEP { l.ended.remove(0); }
        }
        "webSocketCreated" => l.socket = true,
        _ => {}
    }
}
pub fn net_idle(p: &Page, o: &Value) -> Value {
    let since = o["since"].as_f64().unwrap_or(0.0) as u64;
    let end = now_ms() + o["maxMs"].as_f64().unwrap_or(0.0).clamp(0.0, 5000.0) as u64;
    let mut waited = false;
    loop {
        let (l, socket) = { let l = p.logs.lock().unwrap(); (l.pending(since), l.socket) };
        if l.is_empty() || p.gone() || now_ms() >= end { let mut o = json!({ "waited": waited, "pending": l }); if socket { o["socket"] = true.into(); } return o; }
        waited = true;
        std::thread::sleep(Duration::from_millis(10));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn logs() {
        assert_eq!(short("https://u:p@a.test:81/x/y?t=1#z"), "https://a.test:81/x/y");
        assert_eq!(short("no"), "");
        let mut l = Logs::default();
        l.add("a".into()); l.add("a".into()); l.add("b".into());
        assert_eq!(l.read(), json!({ "logs": ["a ×2", "b"] }));
        for i in 0..30 { l.add(format!("{i}{}", "x".repeat(499))); }
        let r = l.read();
        assert_eq!((r["logs"].as_array().unwrap().len(), r["olderLogs"].as_u64()), (15, Some(17)));
        let r = |u: &str, kind: &str| Request { method: "GET".into(), url: format!("http://h/{u}?x"), kind: kind.into(), start: 50, status: 0 };
        for (i, x) in [r("a", "xhr"), r("poll", "xhr"), r("i", "image")].into_iter().enumerate() { l.open.insert(i.to_string(), x); }
        l.ended.push(("GET http://h/poll".into(), 10, 45));
        assert_eq!(l.pending(40), ["GET http://h/a"]);
    }
}
