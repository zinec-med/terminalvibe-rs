//! What the page keeps in its own storage (snippets, favourites, history, open lists…), in a file: every window has the
//! same. Names and values are as the page has them.
use serde_json::{Map, Value};
use std::sync::Mutex;
use std::time::SystemTime;

static KEPT: Mutex<Option<(Option<SystemTime>, Map<String, Value>)>> = Mutex::new(None);
fn path() -> std::path::PathBuf { crate::util::config_dir().join("ui-storage.json") }
fn with<R>(f: impl FnOnce(&mut Map<String, Value>) -> (R, bool)) -> R {
    let mut k = KEPT.lock().unwrap();
    let seen = std::fs::metadata(path()).and_then(|m| m.modified()).ok();
    if k.as_ref().is_none_or(|k| k.0 != seen) { *k = Some((seen, crate::config::read_json(&path()).and_then(|v| v.as_object().cloned()).unwrap_or_default())); }
    let m = k.as_mut().unwrap();
    let (r, changed) = f(&mut m.1);
    if changed { crate::config::write_text(&path(), &Value::Object(m.1.clone()).to_string()); m.0 = std::fs::metadata(path()).and_then(|m| m.modified()).ok(); }
    r
}
pub fn all() -> Map<String, Value> { with(|m| (m.clone(), false)) }
pub fn get(key: &str) -> Option<String> { with(|m| (m.get(key).and_then(Value::as_str).map(str::to_owned), false)) }
pub fn set(key: &str, v: Option<&str>) {
    with(|m| ((), match v { Some(v) => m.insert(key.into(), v.into()).as_ref().and_then(Value::as_str) != Some(v), None => m.remove(key).is_some() }))
}
/// The value, where the page keeps JSON.
pub fn json(key: &str) -> Option<Value> { serde_json::from_str(&get(key)?).ok() }
pub fn set_json(key: &str, v: &Value) { set(key, Some(&v.to_string())); }
