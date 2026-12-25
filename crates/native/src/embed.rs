//! The windows of a browser the user has. Such a browser can't be told to draw in a window of ours, so its own are taken:
//! as soon as it makes one, and before anybody sees it, that window goes into a hidden one of ours, and from there into the
//! page's place in the app (see `slot`). It draws by itself then, as fast as it does anywhere, and nothing is copied.
//! Which window shows which page it only tells by their sizes, so each one that waits gets a width no other has.
use std::sync::{Arc, Mutex};

/// Those that nobody has claimed: the window, its width in pixels, and since when it is here.
type Waiting = Arc<Mutex<Vec<(u64, i32, std::time::Instant)>>>;
pub struct Catcher { sys: sys::Sys, l: Waiting }
impl Catcher {
    /// `pid`: the browser. None where windows can't be taken.
    pub fn new(pid: u32) -> Option<Catcher> { let l = Waiting::default(); Some(Catcher { sys: sys::Sys::new(pid, l.clone())?, l }) }
    /// Those that wait, with the widths they were given.
    pub fn waiting(&self) -> Vec<(u64, i32)> { #[cfg(windows)] self.sys.look(); let l: Vec<_> = self.l.lock().unwrap().iter().map(|w| (w.0, w.1)).collect(); for w in &l { self.sys.size(w.0, w.1, 300); } self.sys.done(); l }
    /// It is a page's from now on, this big.
    pub fn claim(&self, win: u64, w: i32, h: i32) { self.l.lock().unwrap().retain(|x| x.0 != win); self.size(win, w, h); }
    /// The wrong one was claimed: it waits with the others again, and what was given to the user may have been a page's.
    pub fn again(&self, old: Option<u64>) { #[cfg(windows)] sys::unfree(); if let Some(w) = old { self.l.lock().unwrap().push((w, wide(), std::time::Instant::now())); } }
    pub fn size(&self, win: u64, w: i32, h: i32) { self.sys.size(win, w.max(1), h.max(1)); self.sys.done(); }
    /// The browser was asked to fill the screen with it, which leaves only the page: so it does, here.
    pub fn full(&self, win: u64, w: i32, h: i32) { self.sys.full(win); self.size(win, w, h); }
    /// Whatever else it opens (a window to print, say) is the user's to see.
    pub fn others(&self) -> bool { let mut l = self.l.lock().unwrap(); let old: Vec<u64> = l.iter().filter(|w| w.2.elapsed().as_millis() > 900).map(|w| w.0).collect(); l.retain(|w| !old.contains(&w.0)); for w in old { self.sys.free(w); } self.sys.done(); !l.is_empty() }
}
/// A width for the next one.
fn wide() -> i32 { static N: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); (if cfg!(windows) { 900 } else { 520 }) + N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 40 * 14 }

#[cfg(target_os = "macos")]
#[allow(unused_variables)]
mod sys {
    use super::Waiting;
    pub enum Sys {}
    impl Sys {
        pub fn new(_: u32, _: Waiting) -> Option<Sys> { None }
        pub fn size(&self, w: u64, x: i32, y: i32) { match *self {} }
        pub fn full(&self, w: u64) { match *self {} }
        pub fn free(&self, w: u64) { match *self {} }
        pub fn done(&self) { match *self {} }
    }
}
#[cfg(target_os = "linux")]
mod sys {
    use super::{wide, Waiting};
    use x11rb::{connection::Connection, protocol::{res::{ClientIdMask, ClientIdSpec, ConnectionExt as _}, xproto::*, Event}, rust_connection::RustConnection, wrapper::ConnectionExt as _};
    pub struct Sys { c: std::sync::Arc<RustConnection>, root: u32, park: u32, state: u32, full: u32 }
    fn quiet<C: x11rb::connection::RequestConnection + ?Sized>(c: Result<x11rb::cookie::VoidCookie<'_, C>, x11rb::errors::ConnectionError>) { if let Ok(c) = c { c.ignore_error(); } }
    /// Whether `p` is `of`, or was started by it.
    fn from(mut p: u32, of: u32) -> bool {
        for _ in 0..8 { if p == of { return true; } if p < 2 { return false; } let Ok(t) = std::fs::read_to_string(format!("/proc/{p}/stat")) else { return false }; p = t.rsplit(')').next().and_then(|t| t.split_whitespace().nth(1)).and_then(|n| n.parse().ok()).unwrap_or(0); } false
    }
    impl Sys {
        pub fn new(pid: u32, l: Waiting) -> Option<Sys> {
            let (c, n) = x11rb::connect(None).ok()?; let c = std::sync::Arc::new(c); let root = c.setup().roots[n].root; c.res_query_version(1, 2).ok()?.reply().ok()?;
            let name = |n: &str| Some(c.intern_atom(false, n.as_bytes()).ok()?.reply().ok()?.atom); let (state, full) = (name("_NET_WM_STATE")?, name("_NET_WM_STATE_FULLSCREEN")?);
            let park = c.generate_id().ok()?; quiet(c.create_window(x11rb::COPY_DEPTH_FROM_PARENT, park, root, -100, -100, 10, 10, 0, WindowClass::INPUT_OUTPUT, x11rb::COPY_FROM_PARENT, &CreateWindowAux::new().override_redirect(1)));
            c.change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY)).ok()?.check().ok()?;
            let e = c.clone(); let mut small: Vec<u32> = vec![];
            // Not a window of its own any more: no window manager is asked when it is shown.
            let take = move |w: u32, l: &Waiting| { quiet(e.reparent_window(w, park, 0, 0)); let _ = e.flush(); l.lock().unwrap().push((w as u64, wide(), std::time::Instant::now())); };
            let e = c.clone(); std::thread::spawn(move || while let Ok(ev) = e.wait_for_event() { match ev {
                Event::CreateNotify(n) if n.parent == root && !n.override_redirect && (n.width > 60 || n.x > -5000) => {
                    let whose = e.res_query_client_ids(&[ClientIdSpec { client: n.window, mask: ClientIdMask::LOCAL_CLIENT_PID }]).ok().and_then(|c| c.reply().ok()).and_then(|r| r.ids.first().and_then(|i| i.value.first().copied())); if !whose.is_some_and(|p| from(p, pid)) { continue; }
                    quiet(e.change_window_attributes(n.window, &ChangeWindowAttributesAux::new().override_redirect(1).event_mask(EventMask::STRUCTURE_NOTIFY))); let _ = e.flush();
                    // Some are tiny at first, and some stay so and are never seen.
                    if n.width > 60 && n.height > 40 { take(n.window, &l); } else { small.push(n.window); }
                }
                Event::ConfigureNotify(n) if n.width > 60 && n.height > 40 && small.contains(&n.window) => { small.retain(|w| *w != n.window); take(n.window, &l); }
                Event::DestroyNotify(n) if n.window == park => return, Event::DestroyNotify(n) => { small.retain(|w| *w != n.window); l.lock().unwrap().retain(|w| w.0 != n.window as u64); } _ => {}
            } });
            Some(Sys { c, root, park, state, full })
        }
        pub fn size(&self, w: u64, x: i32, y: i32) { quiet(self.c.configure_window(w as u32, &ConfigureWindowAux::new().x(0).y(0).width(x as u32).height(y as u32))); }
        pub fn full(&self, w: u64) { quiet(self.c.change_property32(PropMode::REPLACE, w as u32, self.state, AtomEnum::ATOM, &[self.full])); }
        pub fn free(&self, w: u64) { let w = w as u32; let shown = self.c.get_window_attributes(w).ok().and_then(|c| c.reply().ok()).is_some_and(|a| a.map_state != MapState::UNMAPPED); quiet(self.c.unmap_window(w)); quiet(self.c.reparent_window(w, self.root, 200, 120)); quiet(self.c.change_window_attributes(w, &ChangeWindowAttributesAux::new().override_redirect(0))); if shown { quiet(self.c.map_window(w)); } }
        pub fn done(&self) { let _ = self.c.flush(); let _ = self.c.sync(); }
    }
    impl Drop for Sys { fn drop(&mut self) { quiet(self.c.destroy_window(self.park)); let _ = self.c.flush(); } }
}
#[cfg(windows)]
mod sys {
    use super::{wide, Waiting};
    use std::{cell::RefCell, sync::mpsc::channel};
    use windows_sys::Win32::{Foundation::*, System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId}, UI::{Accessibility::*, WindowsAndMessaging::*}};
    fn h(w: u64) -> HWND { w as isize as HWND }
    pub struct Sys { thread: u32, park: isize, pid: u32, l: Waiting }
    const FRAME: u32 = WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_POPUP;
    /// Those that are the user's to see.
    static FREED: std::sync::Mutex<Vec<isize>> = std::sync::Mutex::new(vec![]);
    pub fn unfree() { FREED.lock().unwrap().clear(); }
    thread_local! { static HERE: RefCell<Option<(HWND, Waiting)>> = const { RefCell::new(None) }; }
    /// A window that has just been made, or is about to be seen, goes to the others that wait, if it is one with a page.
    unsafe fn take(w: HWND, park: HWND, l: &Waiting) {
        unsafe {
            let mut n = [0u16; 32]; let c = GetClassNameW(w, n.as_mut_ptr(), 32) as usize; if !String::from_utf16_lossy(&n[..c]).starts_with("Chrome_WidgetWin_") { return; }
            // Menus, lists and tips have no frame, and those that belong to another window are none of ours either.
            let s = GetWindowLongPtrW(w, GWL_STYLE) as u32; let mut l = l.lock().unwrap(); if l.iter().any(|o| o.0 == w as isize as u64) || FREED.lock().unwrap().contains(&(w as isize)) { return; }
            let ok = s & WS_CHILD == 0 && s & WS_THICKFRAME != 0 && GetWindow(w, GW_OWNER).is_null() && GetAncestor(w, GA_PARENT) == GetDesktopWindow(); if std::env::var_os("TV_WEB_TRACE").is_some() { eprintln!("[catch] {w:?} style {s:x} taken {ok}"); }
            if ok { l.push((w as isize as u64, wide(), std::time::Instant::now())); drop(l); SetParent(w, park); }
        }
    }
    unsafe extern "system" fn made(_: HWINEVENTHOOK, _what: u32, w: HWND, of: i32, child: i32, _: u32, _: u32) { if of == OBJID_WINDOW && child == 0 && !w.is_null() { HERE.with(|x| if let Some((park, l)) = &*x.borrow() { unsafe { take(w, *park, l) } }); } }
    /// All windows there are now, should one have come without a word.
    pub fn sweep(pid: u32, park: isize, l: &Waiting) {
        struct All<'a>(u32, HWND, &'a Waiting);
        unsafe extern "system" fn one(w: HWND, a: LPARAM) -> i32 { unsafe { let a = &*(a as *const All); let mut of = 0; GetWindowThreadProcessId(w, &mut of); if of == a.0 { take(w, a.1, a.2); } } 1 }
        unsafe { EnumWindows(Some(one), &All(pid, park as HWND, l) as *const All as LPARAM); }
    }
    impl Sys {
        pub fn new(pid: u32, l: Waiting) -> Option<Sys> {
            let (tx, rx) = channel(); let mine = l.clone();
            std::thread::spawn(move || unsafe {
                let park = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, windows_sys::w!("STATIC"), std::ptr::null(), WS_POPUP, 0, 0, 10, 10, std::ptr::null_mut(), std::ptr::null_mut(), GetModuleHandleW(std::ptr::null()), std::ptr::null());
                HERE.with(|x| *x.borrow_mut() = Some((park, l))); let hook = SetWinEventHook(EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, std::ptr::null_mut(), Some(made), pid, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
                let _ = tx.send((GetCurrentThreadId(), park as isize)); let mut m = std::mem::zeroed(); while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 { DispatchMessageW(&m); } UnhookWinEvent(hook); DestroyWindow(park);
            });
            rx.recv().ok().filter(|t| t.1 != 0).map(|t| Sys { thread: t.0, park: t.1, pid, l: mine })
        }
        pub fn look(&self) { self.l.lock().unwrap().retain(|w| unsafe { IsWindow(h(w.0)) } != 0); sweep(self.pid, self.park, &self.l); }
        pub fn size(&self, w: u64, x: i32, y: i32) { unsafe { SetWindowPos(h(w), std::ptr::null_mut(), 0, 0, x, y, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS); } }
        /// It has no frame then, and is a part of the window that it is in.
        pub fn full(&self, w: u64) { unsafe { let s = GetWindowLongPtrW(h(w), GWL_STYLE) as u32; SetWindowLongPtrW(h(w), GWL_STYLE, (s & !FRAME | WS_CHILD | WS_CLIPSIBLINGS) as isize); SetWindowPos(h(w), std::ptr::null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_ASYNCWINDOWPOS); } }
        pub fn free(&self, w: u64) { FREED.lock().unwrap().push(w as isize); unsafe { SetParent(h(w), std::ptr::null_mut()); SetWindowPos(h(w), HWND_TOP, 200, 120, 0, 0, SWP_NOSIZE | SWP_ASYNCWINDOWPOS); } }
        pub fn done(&self) {}
    }
    impl Drop for Sys { fn drop(&mut self) { unsafe { PostThreadMessageW(self.thread, WM_QUIT, 0, 0); } } }
}
