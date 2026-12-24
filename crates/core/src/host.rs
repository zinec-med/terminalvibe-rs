//! What the backend needs from the window that shows it.
use crate::util::Res;
use serde_json::Value;
use std::sync::OnceLock;
pub const NO_PAGE: &str = "TerminalVibe window is not open";
pub trait Host: Send + Sync + 'static {
    /// Send an event to the main window. `json` is one JSON value.
    fn emit(&self, channel: &str, json: String);
    /// An event with more than one argument: `json` is their array.
    fn emit_all(&self, _channel: &str, _json: String) {}
    /// What a terminal's program printed. Called on the terminal's own thread.
    fn data(&self, id: &str, text: String) { self.emit("terminal:data", serde_json::json!({ "id": id, "data": text }).to_string()); }
    /// Run a script in the main window's page and wait for its value.
    fn page(&self, _code: String) -> Res<Value> { Err(NO_PAGE.into()) }
    /// What the phone app asks for: the main window's page has it.
    fn mobile(&self, method: &str, args: Value) -> Res<Value> { self.page(format!("window.__tvMobile.{method}(...{args})")) }
    /// One of the UI's files the phone app loads.
    fn asset(&self, rel: &str) -> Option<Vec<u8>> { std::fs::read(crate::config::ui_dir().join(rel)).ok() }
    /// Ask for the user's attention when the window isn't in front.
    fn attention(&self) {}
    /// Load the windows' pages again (another profile).
    fn reload(&self) {}
}
static HOST: OnceLock<Box<dyn Host>> = OnceLock::new();
pub fn set(h: impl Host) { let _ = HOST.set(Box::new(h)); }
pub fn emit(channel: &str, v: &Value) { if let Some(h) = HOST.get() { h.emit(channel, v.to_string()); } }
pub fn data(id: &str, text: String) { if let Some(h) = HOST.get() { h.data(id, text); } }
pub fn emit_all(channel: &str, v: &Value) { if let Some(h) = HOST.get() { h.emit_all(channel, v.to_string()); } }
pub fn page(code: String) -> Res<Value> { HOST.get().map_or_else(|| Err(NO_PAGE.into()), |h| h.page(code)) }
pub fn mobile(method: &str, args: Value) -> Res<Value> { HOST.get().map_or_else(|| Err(NO_PAGE.into()), |h| h.mobile(method, args)) }
pub fn asset(rel: &str) -> Option<Vec<u8>> { HOST.get()?.asset(rel) }
pub fn attention() { if let Some(h) = HOST.get() { h.attention(); } }
pub fn reload() { if let Some(h) = HOST.get() { h.reload(); } }
