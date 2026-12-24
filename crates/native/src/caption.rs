//! The maximize button on Windows is known to the system as such: Windows 11 then shows its window layouts when the mouse rests on it.
use crate::paint::Rect;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{RedrawWindow, ScreenToClient, RDW_INTERNALPAINT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static PLACE: [AtomicI32; 4] = [const { AtomicI32::new(0) }; 4];
/// The mouse is on the button, as far as the app knows.
static ON: AtomicBool = AtomicBool::new(false);
/// The window is being moved or its edge pulled: the system has the mouse. And: it is time to look what is new.
pub static HELD: AtomicBool = AtomicBool::new(false);
pub static TURN: AtomicBool = AtomicBool::new(false);
const CLOCK: usize = 77;
const LEAVE: u32 = 0x02a3;
const NC_LEAVE: u32 = 0x02a2;

pub fn place(r: Rect) { for (a, v) in PLACE.iter().zip([r.x, r.y, r.w, r.h]) { a.store(v, Relaxed); } }
pub fn watch(w: &winit::window::Window) {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(RawWindowHandle::Win32(h)) = w.window_handle().map(|h| h.as_raw()) { unsafe { SetWindowSubclass(h.hwnd.get() as HWND, Some(proc), 7, 0); } }
}
unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    let here = |l: LPARAM| { let mut p = POINT { x: l as i16 as i32, y: (l >> 16) as i16 as i32 }; unsafe { ScreenToClient(h, &mut p); } let [x, y, w, t] = [0, 1, 2, 3].map(|i| PLACE[i].load(Relaxed)); (p, p.x >= x && p.x < x + w && p.y >= y && p.y < y + t) };
    let max = w == HTMAXBUTTON as usize;
    unsafe { match m {
        WM_ENTERSIZEMOVE => { HELD.store(true, Relaxed); SetTimer(h, CLOCK, 10, None); }
        WM_EXITSIZEMOVE => { HELD.store(false, Relaxed); KillTimer(h, CLOCK); }
        WM_TIMER if w == CLOCK => { TURN.store(true, Relaxed); RedrawWindow(h, std::ptr::null(), std::ptr::null_mut(), RDW_INTERNALPAINT); return 0; }
        WM_NCHITTEST if here(l).1 => return HTMAXBUTTON as LRESULT,
        WM_NCMOUSEMOVE if max => { let p = here(l).0; if !ON.swap(true, Relaxed) { let mut e = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: h, dwHoverTime: 0 }; TrackMouseEvent(&mut e); } return DefSubclassProc(h, WM_MOUSEMOVE, 0, pack(p)); }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if max => return DefSubclassProc(h, WM_LBUTTONDOWN, 1, pack(here(l).0)),
        WM_NCLBUTTONUP if max => return DefSubclassProc(h, WM_LBUTTONUP, 0, pack(here(l).0)),
        // It left the window's inside for the button: for the app it is still there.
        LEAVE if ON.load(Relaxed) => return 0,
        WM_MOUSEMOVE => ON.store(false, Relaxed),
        NC_LEAVE => if ON.swap(false, Relaxed) { let mut p = POINT { x: 0, y: 0 }; GetCursorPos(&mut p); let mut r = std::mem::zeroed(); GetWindowRect(h, &mut r); if p.x < r.left || p.y < r.top || p.x >= r.right || p.y >= r.bottom || WindowFromPoint(p) != h { DefSubclassProc(h, LEAVE, 0, 0); } }
        _ => {}
    } DefSubclassProc(h, m, w, l) }
}
fn pack(p: POINT) -> LPARAM { ((p.y as u16 as u32) << 16 | p.x as u16 as u32) as LPARAM }
