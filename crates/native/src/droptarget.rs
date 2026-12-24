//! What is dragged in from other programs, on Windows: files and text. The window library knows only files, and doesn't
//! say where they are until they are dropped.
use crate::{Ev, tell}; use std::{ffi::c_void, path::PathBuf, sync::atomic::{AtomicBool, AtomicU8, Ordering::SeqCst}};
use windows_sys::{Win32::{Foundation::{HWND, POINT}, Graphics::Gdi::ScreenToClient, System::{Com::{FORMATETC, STGMEDIUM, TYMED_HGLOBAL, DVASPECT_CONTENT}, Memory::{GlobalLock, GlobalSize, GlobalUnlock}, Ole::{OleInitialize, RegisterDragDrop, ReleaseStgMedium}}, UI::Shell::DragQueryFileW}, core::{GUID, HRESULT}};

#[derive(Debug)] pub enum Drag { /** Something is over the window: whether that is text, and where. */ Over(bool, i32, i32), Gone, Files(Vec<PathBuf>, i32, i32), Text(String, i32, i32) }
/// Whether what is under the mouse takes what is dragged; the app says so a moment after it hears where that is.
pub static TAKES: AtomicBool = AtomicBool::new(true);
static KIND: AtomicU8 = AtomicU8::new(0);
#[repr(C)] struct Table {
    query: unsafe extern "system" fn(*mut Target, *const GUID, *mut *mut c_void) -> HRESULT, more: unsafe extern "system" fn(*mut Target) -> u32, less: unsafe extern "system" fn(*mut Target) -> u32,
    enter: unsafe extern "system" fn(*mut Target, *mut c_void, u32, i64, *mut u32) -> HRESULT, over: unsafe extern "system" fn(*mut Target, u32, i64, *mut u32) -> HRESULT, leave: unsafe extern "system" fn(*mut Target) -> HRESULT, drop: unsafe extern "system" fn(*mut Target, *mut c_void, u32, i64, *mut u32) -> HRESULT,
}
#[repr(C)] struct Target { table: *const Table, window: HWND }
static TABLE: Table = Table { query, more, less, enter, over, leave, drop: dropped };
const FILES: u16 = 15; const TEXT: u16 = 13;

unsafe extern "system" fn query(t: *mut Target, id: *const GUID, out: *mut *mut c_void) -> HRESULT { unsafe {
    // IUnknown and IDropTarget.
    let g = &*id; let ours = (g.data1 == 0 || g.data1 == 0x122) && g.data2 == 0 && g.data3 == 0 && g.data4 == [0xc0, 0, 0, 0, 0, 0, 0, 0x46];
    *out = if ours { t.cast() } else { std::ptr::null_mut() }; if ours { 0 } else { 0x8000_4002u32 as i32 }
} }
unsafe extern "system" fn more(_: *mut Target) -> u32 { 1 }
unsafe extern "system" fn less(_: *mut Target) -> u32 { 1 }
fn format(kind: u16) -> FORMATETC { FORMATETC { cfFormat: kind, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT, lindex: -1, tymed: TYMED_HGLOBAL as u32 } }
/// The methods of an IDataObject that are asked for: 3 gets, 5 asks whether there is one.
unsafe fn has(data: *mut c_void, kind: u16) -> bool { unsafe { let f = *(*data.cast::<*const [*const c_void; 6]>()).cast::<*const c_void>().add(5); let f: unsafe extern "system" fn(*mut c_void, *const FORMATETC) -> HRESULT = std::mem::transmute(f); f(data, &format(kind)) == 0 } }
unsafe fn get(data: *mut c_void, kind: u16) -> Option<STGMEDIUM> { unsafe { let f = *(*data.cast::<*const [*const c_void; 6]>()).cast::<*const c_void>().add(3); let f: unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT = std::mem::transmute(f); let mut m: STGMEDIUM = std::mem::zeroed(); (f(data, &format(kind), &mut m) == 0).then_some(m) } }
unsafe fn at(t: *mut Target, p: i64) -> (i32, i32) { let mut p = POINT { x: p as i32, y: (p >> 32) as i32 }; unsafe { ScreenToClient((*t).window, &mut p); } (p.x, p.y) }
fn effect() -> u32 { (KIND.load(SeqCst) != 0 && TAKES.load(SeqCst)) as u32 }
unsafe extern "system" fn enter(t: *mut Target, data: *mut c_void, _: u32, p: i64, e: *mut u32) -> HRESULT { unsafe {
    KIND.store(if has(data, FILES) { 1 } else if has(data, TEXT) { 2 } else { 0 }, SeqCst); TAKES.store(true, SeqCst); over(t, 0, p, e)
} }
unsafe extern "system" fn over(t: *mut Target, _: u32, p: i64, e: *mut u32) -> HRESULT { unsafe { let k = KIND.load(SeqCst); if k != 0 { let (x, y) = at(t, p); tell(Ev::Drag(Drag::Over(k == 2, x, y))); } *e = effect(); 0 } }
unsafe extern "system" fn leave(_: *mut Target) -> HRESULT { KIND.store(0, SeqCst); tell(Ev::Drag(Drag::Gone)); 0 }
unsafe extern "system" fn dropped(t: *mut Target, data: *mut c_void, _: u32, p: i64, e: *mut u32) -> HRESULT { unsafe {
    let (x, y) = at(t, p); let k = KIND.swap(0, SeqCst); *e = 0; let mut news = Drag::Gone;
    if let Some(mut m) = (k != 0).then(|| get(data, if k == 1 { FILES } else { TEXT })).flatten() {
        let h = m.u.hGlobal;
        if k == 1 {
            let n = DragQueryFileW(h, u32::MAX, std::ptr::null_mut(), 0); let mut l = vec![];
            for i in 0..n { use std::os::windows::ffi::OsStringExt; let size = DragQueryFileW(h, i, std::ptr::null_mut(), 0) as usize; let mut b = vec![0u16; size + 1]; let got = DragQueryFileW(h, i, b.as_mut_ptr(), b.len() as u32) as usize; l.push(PathBuf::from(std::ffi::OsString::from_wide(&b[..got.min(size)]))); }
            if !l.is_empty() { news = Drag::Files(l, x, y); }
        } else {
            let w = GlobalLock(h).cast::<u16>(); if !w.is_null() { let b = std::slice::from_raw_parts(w, GlobalSize(h) / 2); let text = String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]); GlobalUnlock(h); if !text.is_empty() { news = Drag::Text(text, x, y); } }
        }
        ReleaseStgMedium(&mut m); if !matches!(news, Drag::Gone) { *e = 1; }
    }
    tell(Ev::Drag(news)); 0
} }
/// From now on the window hears of what is dragged over it.
pub fn watch(w: &winit::window::Window) {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle}; let Ok(RawWindowHandle::Win32(h)) = w.window_handle().map(|h| h.as_raw()) else { return }; let window = h.hwnd.get() as HWND;
    // It lives as long as the program.
    unsafe { OleInitialize(std::ptr::null()); let t = Box::leak(Box::new(Target { table: &TABLE, window })); let r = RegisterDragDrop(window, (t as *mut Target).cast()); if r != 0 { eprintln!("[drop] {r:#x}"); } }
}
