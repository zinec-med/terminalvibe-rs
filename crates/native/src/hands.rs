//! Agents' hands on web pages. How a step is done - finding what is meant, waiting for it, checking what came of it - is
//! the original's own code, run by a small script engine on a thread of its own. That thread starts when an agent first
//! uses a page, and ends when none has for a while. The clicks, keys and pictures are the core's (`tv_core::page`).
use crate::{tell, Ev};
use rquickjs::{CatchResultExt, Context, Ctx, Function, Object, Runtime};
use serde_json::{json, Value};
use std::collections::{BinaryHeap, HashMap};
use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering::*};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tv_core::page;
use tv_core::util::Res;

// ── Pages have a number, by which the core knows them ──
#[derive(Clone)] struct Known { key: String, main: String, tab: u32 }
static PAGES: LazyLock<Mutex<HashMap<i32, Known>>> = LazyLock::new(Default::default);
static NEXT: AtomicI32 = AtomicI32::new(2); static TABS: AtomicU32 = AtomicU32::new(0);
fn known(id: i32) -> Option<Known> { PAGES.lock().unwrap().get(&id).cloned() }
pub fn key_of(id: i32) -> Option<String> { known(id).map(|k| k.key) }
pub fn number(key: &str) -> Option<i32> { PAGES.lock().unwrap().iter().find(|p| p.1.key == key).map(|p| *p.0) }
/// The page's number, given to it now if it has none.
pub fn number_for(key: &str, url: &str) -> i32 {
    if let Some(n) = number(key) { return n; }
    let id = NEXT.fetch_add(1, SeqCst); PAGES.lock().unwrap().insert(id, Known { key: key.into(), main: String::new(), tab: TABS.fetch_add(1, SeqCst) + 1 }); page::opened(id, url); id
}
/// What agents call a page beside a chat.
pub fn tab_id(key: &str, url: &str) -> String { let n = number_for(key, url); format!("wt{}", known(n).map_or(0, |k| k.tab)) }
pub fn gone(key: &str) { if let Some(id) = number(key) { PAGES.lock().unwrap().remove(&id); page::closed(id); event(key, "closed", json!({})); } }
/// The engine draws it anew: what was known of the old page counts no more.
pub fn fresh(key: &str, url: &str) { let Some(id) = number(key) else { return }; let k = { let mut l = PAGES.lock().unwrap(); let k = l.remove(&id).unwrap(); let n = NEXT.fetch_add(1, SeqCst); l.insert(n, Known { main: String::new(), ..k }); n }; page::closed(id); page::opened(k, url); event(key, "state", json!({ "wc": k, "up": false })); }

// ── Commands to a page, and their answers ──
type Answer = Box<dyn FnOnce(Res<Value>) + Send>;
static ASKED: LazyLock<Mutex<HashMap<u64, (i32, Answer)>>> = LazyLock::new(Default::default);
/// Numbers from here on are ours; those under them belong to developer tools and to the picking of elements.
pub const OURS: u64 = 1_500_000_000; static COUNT: AtomicU64 = AtomicU64::new(OURS);
fn send(id: i32, session: Option<&str>, method: &str, params: Value, then: Answer) {
    let Some(key) = key_of(id) else { return then(Err("Browser page is not ready".into())) }; let n = COUNT.fetch_add(1, SeqCst); if n > 1_990_000_000 { COUNT.store(OURS, SeqCst); }
    let mut m = json!({ "id": n, "method": method, "params": params }); if let Some(s) = session { m["sessionId"] = s.into(); }
    ASKED.lock().unwrap().insert(n, (id, then)); tell(Ev::Hands(key, "cdp".into(), json!({ "send": m })));
}
pub struct Wire;
impl page::Wire for Wire {
    fn send(&self, id: i32, session: Option<&str>, method: &str, params: Value) -> Receiver<Res<Value>> { let (tx, rx) = channel(); send(id, session, method, params, Box::new(move |r| { let _ = tx.send(r); })); rx }
    fn set_zoom(&self, id: i32, level: f64) { page::zoomed(id, level); if let Some(k) = key_of(id) { tell(Ev::Hands(k, "zoom".into(), json!({ "level": level }))); } }
}
/// What nobody answers any more: the page is gone, or its engine.
pub fn unanswered(id: Option<i32>) { let l: Vec<Answer> = { let mut a = ASKED.lock().unwrap(); let n: Vec<u64> = a.iter().filter(|x| id.is_none_or(|i| x.1 .0 == i)).map(|x| *x.0).collect(); n.into_iter().filter_map(|n| a.remove(&n)).map(|x| x.1).collect() }; for a in l { a(Err("Browser page was closed".into())); } }
/// What a page's engine says in its own protocol: an answer, or that something happened. True: it was meant for us.
pub fn got(key: &str, v: &Value) -> bool {
    if let Some(n) = v["id"].as_u64() {
        let Some((_, a)) = ASKED.lock().unwrap().remove(&n) else { return n >= OURS };
        a(if v["error"].is_object() { Err(v["error"]["message"].as_str().unwrap_or("The page refused").into()) } else { Ok(v["result"].clone()) }); return true;
    }
    let (Some(m), Some(id)) = (v["method"].as_str(), number(key)) else { return false }; let (p, s) = (&v["params"], v["sessionId"].as_str()); if page::wants(m) { page::event(id, s, m, p); } if s.is_some() { return true; }
    let main = |f: &Value| f.as_str().is_some_and(|f| known(id).is_some_and(|k| k.main == f)); let addr = |f: &Value| format!("{}{}", f["url"].as_str().unwrap_or(""), f["urlFragment"].as_str().unwrap_or(""));
    match m {
        "Page.frameNavigated" if p["frame"]["parentId"].is_null() => { if let Some(k) = PAGES.lock().unwrap().get_mut(&id) { k.main = p["frame"]["id"].as_str().unwrap_or("").into(); } if p["frame"]["unreachableUrl"].is_string() { return true; } let u = addr(&p["frame"]); page::navigated(id, &u); event(key, "did-navigate", json!({ "url": u })); }
        "Page.navigatedWithinDocument" if main(&p["frameId"]) => { page::at_url(id, p["url"].as_str().unwrap_or("")); event(key, "did-navigate-in-page", json!({ "url": p["url"], "isMainFrame": true })); }
        "Page.domContentEventFired" => event(key, "dom-ready", json!({})), "Page.loadEventFired" => event(key, "did-finish-load", json!({})), "Page.frameStoppedLoading" if main(&p["frameId"]) => event(key, "did-stop-loading", json!({})),
        _ => {}
    } true
}
/// From now on the page tells what happens in it.
pub fn listen(id: i32) {
    for (m, p) in [("Page.enable", json!({})), ("Network.enable", json!({ "maxTotalBufferSize": 0, "maxResourceBufferSize": 0 }))] { send(id, None, m, p, Box::new(|_| {})); }
    send(id, None, "Page.getFrameTree", json!({}), Box::new(move |r| if let Ok(v) = r { let f = &v["frameTree"]["frame"]; let main = f["id"].as_str().unwrap_or("").to_owned(); if let Some(k) = PAGES.lock().unwrap().get_mut(&id) { k.main = main; } page::event(id, None, "Page.frameNavigated", &v["frameTree"]); }));
}

// ── The script's thread ──
enum Job { Ask(Value), Sync(Value), Event(String, &'static str, Value), Done(u32, Res<Value>) }
static LINE: Mutex<Option<Sender<Job>>> = Mutex::new(None);
fn line(j: Job, start: bool) {
    let mut l = LINE.lock().unwrap(); let j = match &*l { Some(t) => match t.send(j) { Ok(()) => return, Err(e) => e.0 }, None => j }; if !start { *l = None; return; }
    let (tx, rx) = channel(); let _ = tx.send(j); let me = tx.clone(); *l = Some(tx); let _ = std::thread::Builder::new().name("hands".into()).stack_size(4 << 20).spawn(move || run(rx, me));
}
/// Something the app itself wants to know of a page. The answer is what an agent would get.
pub fn ask_own(pane: Value, params: Value) -> Receiver<Value> {
    static N: AtomicU64 = AtomicU64::new(0); let id = format!("own:{}", N.fetch_add(1, SeqCst)); let (tx, rx) = channel(); OWN.lock().unwrap().push((id.clone(), tx)); ask(pane, json!({ "id": id, "method": "read", "params": params })); rx
}
static OWN: Mutex<Vec<(String, Sender<Value>)>> = Mutex::new(vec![]);
/// Something for an agent to do in a page. `pane` tells how things are there now.
pub fn ask(pane: Value, req: Value) { line(Job::Sync(pane), true); line(Job::Ask(req), true); }
pub fn sync(pane: Value) { line(Job::Sync(pane), false); }
pub fn event(key: &str, what: &'static str, v: Value) { line(Job::Event(key.into(), what, v), false); }
pub fn done(id: u32) { line(Job::Done(id, Ok(Value::Null)), false); }

fn code() -> String { let b = miniz_oxide::inflate::decompress_to_vec(include_bytes!("../assets/hands.z")).unwrap_or_default(); format!("{}\n{}", include_str!("../assets/hands.js"), String::from_utf8(b).unwrap_or_default()) }
fn web_url(t: String) -> String { url::Url::parse(&t).map_or(String::new(), |u| json!({ "href": u.as_str(), "protocol": format!("{}:", u.scheme()), "origin": u.origin().ascii_serialization(), "hostname": u.host_str().unwrap_or(""), "host": match u.port() { Some(p) => format!("{}:{p}", u.host_str().unwrap_or("")), None => u.host_str().unwrap_or("").into() }, "pathname": u.path(), "search": u.query().filter(|q| !q.is_empty()).map_or(String::new(), |q| format!("?{q}")), "hash": u.fragment().filter(|q| !q.is_empty()).map_or(String::new(), |q| format!("#{q}")) }).to_string()) }
/// An operation the script waits for.
fn native(me: &Sender<Job>, id: u32, op: &str, a: &str) {
    let mut a: Vec<Value> = serde_json::from_str(a).unwrap_or_default(); let tx = me.clone(); let then = move |r| { let _ = tx.send(Job::Done(id, r)); }; if a.len() < 2 { return then(Err("Nothing to do".into())); }
    match op {
        "page" => { let v = a.pop().unwrap(); let Value::Array(v) = v else { return }; page::call(a[0].as_str().unwrap_or(""), v, then); }
        "cdp" => { let p = a.pop().unwrap(); send(a[0].as_i64().unwrap_or(0) as i32, None, a.get(1).and_then(Value::as_str).unwrap_or(""), p, Box::new(then)); }
        "animate" => { let mut o = a.pop().unwrap(); o["done"] = id.into(); tell(Ev::Hands(a[0].as_str().unwrap_or("").into(), "animate".into(), o)); }
        _ => then(Err("Unknown operation".into())),
    }
}
#[derive(PartialEq, Eq, PartialOrd, Ord)] struct Timer(std::cmp::Reverse<Instant>, std::cmp::Reverse<u32>);
fn set_up(c: &Ctx, me: Sender<Job>, timers: std::rc::Rc<std::cell::RefCell<BinaryHeap<Timer>>>) -> rquickjs::Result<()> {
    let g: Object = c.globals(); g.set("__act", page::ACT.trim())?; g.set("__snapshot", page::SNAPSHOT.trim())?; g.set("__url", Function::new(c.clone(), web_url)?)?;
    g.set("__native", Function::new(c.clone(), move |id: u32, op: String, a: String| native(&me, id, &op, &a))?)?;
    g.set("__timer", Function::new(c.clone(), move |id: u32, ms: f64| timers.borrow_mut().push(Timer(std::cmp::Reverse(Instant::now() + Duration::from_micros((ms.min(1e9) * 1000.0) as u64)), std::cmp::Reverse(id))))?)?;
    g.set("__say", Function::new(c.clone(), |key: String, what: String, v: String| tell(Ev::Hands(key, what, serde_json::from_str(&v).unwrap_or_default())))?)?;
    g.set("__answer", Function::new(c.clone(), |v: String| if let Ok(v) = serde_json::from_str::<Value>(&v) { BUSY.fetch_sub(1, SeqCst); let mut l = OWN.lock().unwrap(); if let Some(i) = v["id"].as_str().and_then(|id| l.iter().position(|o| o.0 == id)) { let _ = l.remove(i).1.send(v); } else { drop(l); tv_core::control::result(&v); } })?)?;
    // A new page beside a chat: it has its names at once, and the window makes it.
    g.set("__new", Function::new(c.clone(), |pane: String, url: String| { let key = crate::model::uuid(); let n = number_for(&key, &url); let t = tab_id(&key, &url); tell(Ev::Hands(key.clone(), "new".into(), json!({ "pane": pane, "url": url }))); json!({ "key": key, "tabId": t, "wc": n }).to_string() })?)?;
    c.eval::<(), _>(code())
}
static BUSY: AtomicI32 = AtomicI32::new(0);
fn run(rx: Receiver<Job>, me: Sender<Job>) {
    let (Ok(rt), timers) = (Runtime::new(), std::rc::Rc::new(std::cell::RefCell::new(BinaryHeap::new()))) else { return }; rt.set_max_stack_size(2 << 20); let Ok(cx) = Context::full(&rt) else { return };
    let ok = cx.with(|c| set_up(&c, me, timers.clone()).catch(&c).map_err(|e| eprintln!("[hands] {e}")).is_ok()); if !ok { return; } let (mut last, mut kept) = (Instant::now(), None);
    let call = |f: &str, a: &dyn Fn(&Function) -> rquickjs::Result<()>| { cx.with(|c| { let r = c.globals().get::<_, Function>(f).and_then(|f| a(&f)); if let Err(e) = r.catch(&c) { eprintln!("[hands] {f}: {e}"); } }); while rt.is_job_pending() { if let Err(e) = rt.execute_pending_job() { eprintln!("[hands] {e:?}"); } } };
    loop {
        let now = Instant::now(); let due = timers.borrow().peek().map(|t| t.0 .0);
        if due.is_some_and(|d| d <= now) { let id = timers.borrow_mut().pop().unwrap().1 .0; call("__fire", &|f| f.call((id,))); continue; }
        let wait = due.map_or(Duration::from_secs(30), |d| d - now).min(Duration::from_secs(30));
        match kept.take().map_or_else(|| rx.recv_timeout(wait), Ok) {
            Ok(j) => { last = Instant::now(); match j {
                Job::Ask(v) => { BUSY.fetch_add(1, SeqCst); let t = v.to_string(); call("__ask", &|f| f.call((t.as_str(),))) }
                Job::Sync(v) => { let t = v.to_string(); call("__sync", &|f| f.call((t.as_str(),))) }
                Job::Event(k, n, v) => { let t = v.to_string(); call("__event", &|f| f.call((k.as_str(), n, t.as_str()))) }
                Job::Done(id, r) => { let (ok, t) = match r { Ok(Value::Null) => (true, String::new()), Ok(v) => (true, v.to_string()), Err(e) => (false, e) }; call("__done", &|f| f.call((id, ok, t.as_str()))) }
            } }
            // Nothing for a while, and nothing under way: the engine goes, with its memory. What it knew of the pages is told again.
            Err(RecvTimeoutError::Timeout) => if last.elapsed() > Duration::from_secs(300) && BUSY.load(SeqCst) <= 0 { let mut l = LINE.lock().unwrap(); if let Ok(j) = rx.try_recv() { kept = Some(j); continue; } *l = None; BUSY.store(0, SeqCst); return; },
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn addresses() { let u: Value = serde_json::from_str(&web_url("http://a.b:81/c?d=1#e".into())).unwrap(); assert_eq!((&u["host"], &u["search"], &u["hash"], &u["protocol"]), (&json!("a.b:81"), &json!("?d=1"), &json!("#e"), &json!("http:"))); assert_eq!(web_url("a b".into()), ""); }
    #[test] fn starts() { let rt = Runtime::new().unwrap(); let c = Context::full(&rt).unwrap(); let (tx, _rx) = channel(); c.with(|c| { set_up(&c, tx, Default::default()).catch(&c).map_err(|e| panic!("{e}")).unwrap(); let t: String = c.eval("typeof handleAgentRequest + typeof browserEvalProgram('1') + actOnBrowserPage._tvSrc.slice(0, 5)").unwrap(); assert_eq!(t, "functionstringasync"); }); }
}
