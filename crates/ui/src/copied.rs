//! A copy button that was clicked is a check for a moment, wherever it is: icons that copy are remembered as they are
//! painted, and the one under the mouse is drawn as a check until its time is up.
use crate::theme::Rgb;
use std::cell::RefCell;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

const LONG: Duration = Duration::from_millis(1400);
#[derive(Default)] struct Seen { at: Vec<(f32, f32)>, done: Option<(f32, f32, Rgb, Instant)> }
thread_local! { static SEEN: RefCell<Seen> = RefCell::default(); }
static CODES: LazyLock<(u32, u32, u32)> = LazyLock::new(|| (crate::icons::icon("copy"), crate::icons::icon("image"), crate::icons::icon("check")));

/// What to draw for an icon there.
pub(crate) fn look(x: f32, y: f32, code: u32, c: Rgb) -> (u32, Rgb) {
    let k = *CODES; if code != k.0 && code != k.1 { return (code, c); }
    SEEN.with_borrow_mut(|s| {
        if let Some((a, b, c, _)) = s.done.filter(|d| d.3 > Instant::now()) { if (a - x).abs() < 1.0 && (b - y).abs() < 1.0 { return (k.2, c); } }
        if !s.at.contains(&(x, y)) { if s.at.len() >= 128 { s.at.remove(0); } s.at.push((x, y)); } (code, c)
    })
}
/// Something was copied by a click there. True: its button shows it. `near`: how far from the icon a button reaches.
pub fn mark(x: f32, y: f32, near: f32, c: Rgb) -> bool {
    SEEN.with_borrow_mut(|s| { let on = s.at.iter().rev().copied().find(|p| (p.0 - x).abs() <= near && (p.1 - y).abs() <= near); if let Some(p) = on { s.done = Some((p.0, p.1, c, Instant::now() + LONG)); } on.is_some() })
}
/// When the check goes. `Some` in the past: it has to be painted away, and is forgotten.
pub fn until() -> Option<Instant> { SEEN.with_borrow_mut(|s| { let t = s.done?.3; if t <= Instant::now() { s.done = None; } Some(t) }) }
#[test] fn a_check_for_a_moment() {
    let k = *CODES; assert_eq!(look(50.0, 60.0, k.0, 1), (k.0, 1)); assert!(!mark(80.0, 60.0, 14.0, 7)); assert!(mark(55.0, 58.0, 14.0, 7));
    assert_eq!((look(50.0, 60.0, k.0, 1), look(90.0, 60.0, k.0, 1), look(50.0, 60.0, k.2, 1)), ((k.2, 7), (k.0, 1), (k.2, 1))); assert!(until().is_some_and(|t| t > Instant::now()));
}
