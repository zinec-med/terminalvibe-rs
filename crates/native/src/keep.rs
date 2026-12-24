//! The workspaces go to the disk on a thread of their own. On Windows reading and writing a file can take as long as three
//! frames, as whatever guards the computer looks at it first: nothing on the screen waits for that.
use serde_json::{json, Value};
use std::{path::PathBuf, sync::{atomic::{AtomicUsize, Ordering::SeqCst}, mpsc::{channel, Sender}, Mutex, OnceLock}, time::SystemTime};
/// What is new in it, and what isn't there any more. The rest of the file stays: the complete app has settings of its own in it.
pub struct Job { pub to: PathBuf, pub new: Value, pub gone: Vec<String>, pub closed: Vec<Value> }
enum Do { Write(Box<Job>), Tell(Sender<()>) }
static WAITING: AtomicUsize = AtomicUsize::new(0);
static LAST: Mutex<Option<SystemTime>> = Mutex::new(None);
fn line() -> &'static Mutex<Sender<Do>> {
    static LINE: OnceLock<Mutex<Sender<Do>>> = OnceLock::new();
    LINE.get_or_init(|| { let (tx, rx) = channel(); std::thread::spawn(move || for d in rx { match d {
        // What a write is told must be told whatever happens to the one before it.
        Do::Write(j) => { let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| write(*j))); WAITING.fetch_sub(1, SeqCst); } Do::Tell(t) => { let _ = t.send(()); } } }); Mutex::new(tx) })
}
fn write(j: Job) {
    let mut v = tv_core::config::read_json(&j.to).filter(Value::is_object).unwrap_or(json!({}));
    if let (Some(v), Value::Object(new)) = (v.as_object_mut(), j.new) { v.extend(new); for k in &j.gone { v.remove(k); } }
    if !j.closed.is_empty() || v["closedThreads"].is_array() { v["closedThreads"] = json!(j.closed); }
    if !tv_core::config::write_text(&j.to, &v.to_string()) { crate::tell(crate::Ev::Said(String::new(), "Your workspaces could not be saved".into(), String::new())); }
    *LAST.lock().unwrap() = std::fs::metadata(&j.to).and_then(|m| m.modified()).ok();
}
pub fn put(j: Job) { WAITING.fetch_add(1, SeqCst); if line().lock().unwrap().send(Do::Write(Box::new(j))).is_err() { WAITING.fetch_sub(1, SeqCst); } }
/// Until all of it is written.
pub fn done() { let (tx, rx) = channel(); if line().lock().unwrap().send(Do::Tell(tx)).is_ok() { let _ = rx.recv(); } }
pub fn busy() -> bool { WAITING.load(SeqCst) > 0 }
/// When it was written here for the last time, as the file says.
pub fn last() -> Option<SystemTime> { *LAST.lock().unwrap() }
#[cfg(test)] #[test] fn keeps_the_rest() {
    let to = std::env::temp_dir().join(format!("tv-keep-{}.json", std::process::id())); std::fs::write(&to, r#"{"theirs":1,"old":2,"theme":"a"}"#).unwrap();
    for i in 0..20 { put(Job { to: to.clone(), new: json!({ "theme": format!("t{i}") }), gone: vec!["old".into()], closed: vec![] }); } done(); assert!(!busy());
    assert_eq!(tv_core::config::read_json(&to).unwrap(), json!({ "theirs": 1, "theme": "t19" }));
    put(Job { to: to.clone(), new: json!({}), gone: vec![], closed: vec![json!({ "id": "c" })] }); put(Job { to: to.clone(), new: json!({}), gone: vec![], closed: vec![] }); done();
    assert_eq!(tv_core::config::read_json(&to).unwrap()["closedThreads"], json!([])); let _ = std::fs::remove_file(&to);
}
