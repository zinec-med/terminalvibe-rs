use cef::{rc::Rc as _, *};
use std::cell::RefCell;
use std::rc::Rc;
type Work = Rc<RefCell<Option<Box<dyn FnOnce()>>>>;
wrap_task! { struct Once { f: Work } impl Task { fn execute(&self) { if let Some(f) = self.f.borrow_mut().take() { f() } } } }
/// Run `f` on the window's thread. Everything of CEF's happens there.
pub fn on_ui(f: impl FnOnce() + Send + 'static) { post_task(ThreadId::UI, Some(&mut Once::new(Rc::new(RefCell::new(Some(Box::new(f))))))); }
pub fn later(ms: i64, f: impl FnOnce() + 'static) { post_delayed_task(ThreadId::UI, Some(&mut Once::new(Rc::new(RefCell::new(Some(Box::new(f)))))), ms); }
pub fn s(t: &str) -> CefString { t.into() }
pub fn text(t: CefStringUserfree) -> String { CefString::from(&t).to_string() }
pub fn given(t: Option<&CefString>) -> String { t.map(|t| t.to_string()).unwrap_or_default() }
/// What a page's edit field can do now, in its context menu's flags.
pub mod edit { pub const CAN_UNDO: u32 = 1; pub const CAN_REDO: u32 = 2; pub const CAN_CUT: u32 = 4; pub const CAN_COPY: u32 = 8; pub const CAN_PASTE: u32 = 16; pub const CAN_SELECT_ALL: u32 = 64; }
