//! The clipboard. An app that has its own way with it says so with `use_own`; otherwise the system's is used directly.
use std::sync::{Mutex, OnceLock};

pub struct Own { pub set: fn(String), /** Text is wanted; it comes back by the app's own way. */ pub ask: fn() }
static OWN: OnceLock<Own> = OnceLock::new();
static HERE: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);
static WANTED: Mutex<Option<String>> = Mutex::new(None);
pub fn use_own(o: Own) { let _ = OWN.set(o); }
fn with<R>(f: impl FnOnce(&mut arboard::Clipboard) -> Option<R>) -> Option<R> { let mut c = HERE.lock().unwrap(); if c.is_none() { *c = arboard::Clipboard::new().ok(); } f(c.as_mut()?) }
pub fn set(t: String) { if let Some(o) = OWN.get() { return (o.set)(t); } with(|c| c.set_text(t).ok()); }
/// Text is pasted into the field that is typed in.
pub fn ask() { if let Some(o) = OWN.get() { return (o.ask)(); } if let Some(t) = with(|c| c.get_text().ok()) { *WANTED.lock().unwrap() = Some(t); } }
/// What `ask` brought, once.
pub fn take() -> Option<String> { WANTED.lock().unwrap().take() }
