//! How far a program in a terminal is, when it says so (OSC 9;4, as winget, cargo, apt and others do): a ring on its tab, a number in the sidebar, and on Windows the button in the taskbar.
use crate::app::App;
use crate::paint::Canvas;
use crate::term;
use crate::theme::{mix, Rgb, Theme};
use std::sync::atomic::Ordering::Relaxed;

const SAYS: &str = "\x1b]9;4;";
#[derive(Clone, Copy, PartialEq, Debug)] pub enum How { Goes, Failed, Unknown, Paused }
/// `n`: of a hundred.
#[derive(Clone, Copy, PartialEq, Debug)] pub struct At { pub how: How, pub n: u8 }
impl At {
    pub fn pack(a: Option<At>) -> u32 { a.map_or(0, |a| (a.how as u32 + 1) << 8 | a.n as u32) }
    pub fn unpack(v: u32) -> Option<At> { Some(At { how: match v >> 8 { 1 => How::Goes, 2 => How::Failed, 3 => How::Unknown, 4 => How::Paused, _ => return None }, n: v as u8 }) }
}
/// What `t` says last of it, from `from` on: nothing, that it is over, or how far it is. One that is cut off at the end isn't read yet.
/// `prompt`: what a shell writes before its prompt. A program that is gone has no progress.
pub fn said(t: &str, from: usize, prompt: &str, was: Option<At>) -> Option<Option<At>> {
    let over = t.rfind(prompt).filter(|i| i + prompt.len() > from); let mut end = t.len();
    while let Some(i) = t[..end].rfind(SAYS) {
        let rest = &t[i + SAYS.len()..]; let Some(n) = rest.find(['\x07', '\x1b']).filter(|n| rest.as_bytes()[*n] == 7 || rest.as_bytes().get(n + 1) == Some(&b'\\')) else { end = i; continue };
        if i + SAYS.len() + n < from { break; } if over.is_some_and(|o| o > i) { return Some(None); }
        let mut p = rest[..n].split(';'); let how = p.next().unwrap_or(""); let n = p.next().and_then(|n| n.parse::<u32>().ok()).map(|n| n.min(100) as u8);
        let keep = n.or(was.map(|w| w.n)).unwrap_or(0); let at = |how, n| Some(Some(At { how, n }));
        return match how { "1" => at(How::Goes, n.unwrap_or(0)), "2" => at(How::Failed, if keep == 0 { 100 } else { keep }), "3" => at(How::Unknown, 0), "4" => at(How::Paused, keep), _ => Some(None) };
    }
    over.map(|_| None)
}
pub fn tint(a: At, t: &Theme) -> Rgb { match a.how { How::Failed => t.error, How::Paused => crate::flow::warning(t), _ => t.accent } }
/// A ring of 13 around its share, which starts at the top. One that doesn't know how far it is turns.
pub fn ring(cv: &mut Canvas, cx: f32, cy: f32, k: f32, a: At, t: &Theme, ground: Rgb) {
    let c = tint(a, t); cv.arc(cx, cy, 5.0 * k, 1.0 * k, 0.0, 1.0, mix(ground, c, 0.28));
    if a.n > 0 { cv.arc(cx, cy, 5.0 * k, 1.0 * k, 0.75, (a.n as f32 / 100.0).max(0.02), c); }
}
impl App {
    /// Whether a terminal's program said something new of it.
    pub fn progress_look(&mut self) {
        let now: std::collections::HashMap<String, At> = self.model.ws.iter().flat_map(|w| w.tabs()).filter_map(|t| Some((t.id.clone(), At::unpack(term::get(&t.id)?.prog.load(Relaxed))?))).collect();
        if now == self.progress { return; } self.progress = now; self.all = true; #[cfg(windows)] self.taskbar();
    }
    /// How far a program of this name is, in these tabs: the one that has the longest way to go.
    pub fn progress_of(&self, tabs: &[&crate::model::Tab], name: &str) -> Option<At> { tabs.iter().filter(|t| self.running.get(&t.id).is_some_and(|r| r == name)).filter_map(|t| self.progress.get(&t.id).copied()).filter(|a| a.how != How::Unknown).min_by_key(|a| a.n) }
    /// All of them as one, on the program's button.
    #[cfg(windows)] fn taskbar(&self) {
        let l: Vec<At> = self.progress.values().copied().collect(); let known: Vec<u32> = l.iter().filter(|a| a.how != How::Unknown).map(|a| a.n as u32).collect(); let any = |h: How| l.iter().any(|a| a.how == h);
        let (state, n) = if l.is_empty() { (0, 0) } else if known.is_empty() { (1, 0) } else { (if any(How::Failed) { 4 } else if any(How::Goes) { 2 } else { 8 }, known.iter().sum::<u32>() / known.len() as u32) }; bar::set(state, n as u64);
    }
}
/// The one thing of the taskbar's interface that is needed here.
#[cfg(windows)] pub mod bar {
    use std::{cell::Cell, ffi::c_void, ptr::null_mut, sync::atomic::{AtomicIsize, Ordering::Relaxed}};
    use windows_sys::{core::GUID, Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER}};
    pub static WINDOW: AtomicIsize = AtomicIsize::new(0);
    const CLASS: GUID = GUID::from_u128(0x56FDF344_FD6D_11d0_958A_006097C9A090); const LIST3: GUID = GUID::from_u128(0xEA1AFB91_9E28_4B86_90E9_9E9F8A5EEFAF);
    #[repr(C)] struct Vtbl { base: [usize; 3], init: unsafe extern "system" fn(*mut c_void) -> i32, others: [usize; 5], value: unsafe extern "system" fn(*mut c_void, isize, u64, u64) -> i32, state: unsafe extern "system" fn(*mut c_void, isize, i32) -> i32 }
    thread_local! { static LIST: Cell<Option<*mut c_void>> = const { Cell::new(None) }; }
    /// Called by the window's own thread only, where COM is up already for drag and drop.
    pub fn set(state: i32, n: u64) {
        let w = WINDOW.load(Relaxed); if w == 0 { return; }
        let p = LIST.get().unwrap_or_else(|| unsafe { let mut p: *mut c_void = null_mut(); if CoCreateInstance(&CLASS, null_mut(), CLSCTX_INPROC_SERVER, &LIST3, &mut p) < 0 { p = null_mut(); } if !p.is_null() && ((**(p as *mut *mut Vtbl)).init)(p) < 0 { p = null_mut(); } LIST.set(Some(p)); p });
        if p.is_null() { return; } unsafe { let v = &**(p as *mut *mut Vtbl); (v.state)(p, w, state); if state > 1 { (v.value)(p, w, n, 100); } }
    }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn says_how_far() {
        const P: &str = "\x1b]133;A"; let g = |how, n| Some(Some(At { how, n })); let was = Some(At { how: How::Goes, n: 40 });
        assert_eq!(said("a\x1b]9;4;1;45\x07b", 0, P, None), g(How::Goes, 45)); assert_eq!(said("\x1b]9;4;1;5\x1b\\\x1b]9;4;3\x1b\\", 0, P, None), g(How::Unknown, 0)); assert_eq!(said("\x1b]9;4;2\x07", 0, P, was), g(How::Failed, 40)); assert_eq!(said("\x1b]9;4;4;250\x07", 0, P, was), g(How::Paused, 100));
        assert_eq!(said("\x1b]9;4;0;\x07", 0, P, was), Some(None)); assert_eq!(said("plain \x1b]9;hello\x07", 0, P, was), None);
        // In two pieces, and one that was read before.
        assert_eq!(said("\x1b]9;4;1;4", 0, P, None), None); assert_eq!(said("\x1b]9;4;1;45\x07x", 9, P, None), g(How::Goes, 45)); assert_eq!(said("\x1b]9;4;1;45\x07xy", 12, P, None), None); assert_eq!(said("\x1b]9;4;1;45\x07 \x1b]9;4;1;6", 0, P, None), g(How::Goes, 45));
        // The shell is back: it is over. A program that starts right after that has its own.
        assert_eq!(said("\x1b]9;4;1;45\x07^C\r\n\x1b]133;A\x07$ ", 0, P, was), Some(None)); assert_eq!(said("\x1b]133;A\x07$ x\r\n\x1b]9;4;1;1\x07", 0, P, None), g(How::Goes, 1));
        for a in [None, was, Some(At { how: How::Unknown, n: 0 })] { assert_eq!(At::unpack(At::pack(a)), a); }
    }
}
