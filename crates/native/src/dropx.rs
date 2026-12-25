//! What is dragged in from other programs, on Linux: files and text. The window library tells of it (see `vendor/winit`, `platform::drag`).
pub use winit::platform::drag::Dragged as Drag;
use std::sync::atomic::AtomicBool;
/// Whether what is under the mouse takes what is dragged. X11 isn't told: it would hear too late, and nothing happens where nothing takes it.
pub static TAKES: AtomicBool = AtomicBool::new(true);
pub fn watch(_: &winit::window::Window) { winit::platform::drag::listen(|d| crate::tell(crate::Ev::Drag(d))); }
