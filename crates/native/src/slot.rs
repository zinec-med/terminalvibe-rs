//! Places in this window that belong to the browser engine: windows of our own, in which it draws a page by itself, as in any browser.
//! Nothing is copied then, and nothing waits for this window. This window says where such a place is and which parts of it
//! are something else's: a menu that lies over it is a hole, through which one sees what is painted here.
use crate::paint::Rect;
use std::collections::HashMap;

#[derive(Default)]
struct Slot { win: u64, /** The engine's own window in it, once it says so. */ child: Option<u64>, /** It belongs to a browser that doesn't know where it is. */ guest: bool, at: Rect, size: (i32, i32), shown: bool, holes: Vec<Rect>, deaf: bool }
#[derive(Default)]
pub struct Slots { sys: Option<sys::Sys>, l: HashMap<String, Slot>, /** One more that waits, for a page that opens a window: the engine must be told at once where. */ spare: u64 }
impl Slots {
    pub fn new(w: &winit::window::Window) -> Slots { Slots { sys: sys::Sys::new(w), ..Default::default() } }
    pub fn on(&self) -> bool { self.sys.is_some() }
    pub fn has(&self, id: &str) -> bool { self.l.contains_key(id) }
    /// A place for a page; its number is for the engine.
    pub fn open(&mut self, id: &str, (w, h): (i32, i32), guest: bool) -> Option<u64> {
        self.close(id); let win = self.sys.as_ref()?.make(w, h, guest)?; self.l.insert(id.into(), Slot { win, guest, size: (w, h), ..Default::default() }); Some(win)
    }
    /// The one that waits, and a new one if it was taken.
    pub fn spare(&mut self) -> u64 { if self.spare == 0 { self.spare = self.sys.as_ref().and_then(|s| s.make(800, 600, false)).unwrap_or(0); } self.spare }
    /// The engine used the one that waited, for this page.
    pub fn took(&mut self, id: &str, win: u64) -> bool { if win == 0 || win != self.spare { return false; } self.spare = 0; self.l.insert(id.into(), Slot { win, ..Default::default() }); true }
    pub fn child(&mut self, id: &str, child: u64) { let Some(sys) = &self.sys else { return }; if let Some(s) = self.l.get_mut(id) { if let Some(o) = s.child.filter(|o| *o != child && s.guest) { sys.leave(o); } s.child = Some(child); if s.guest { sys.adopt(child, s.win); } if s.size.0 > 0 { sys.size(child, s.size); } if !s.shown { sys.awake(child, false, s.guest); } else if s.guest { sys.awake(child, true, true); #[cfg(windows)] sys.anew(child, None); } } }
    /// How big the page is. (Its place may be smaller for a while, as when a sidebar slides.)
    pub fn size(&mut self, id: &str, size: (i32, i32)) { let Some(sys) = &self.sys else { return }; if let Some(s) = self.l.get_mut(id).filter(|s| s.size != size) { s.size = size; if let Some(c) = s.child { sys.size(c, size); } } }
    /// Where it is now, and what of it isn't its own. `deaf`: the mouse there is ours.
    pub fn place(&mut self, id: &str, at: Rect, holes: &[Rect], deaf: bool) -> bool {
        let (Some(sys), Some(s)) = (&self.sys, self.l.get_mut(id)) else { return false };
        let holes: Vec<Rect> = holes.iter().map(|h| h.cut(&at)).filter(|h| h.w > 0 && h.h > 0).map(|h| Rect { x: h.x - at.x, y: h.y - at.y, ..h }).collect();
        let size = (at.w, at.h) != (s.at.w, s.at.h); if s.holes != holes || !holes.is_empty() && size || s.deaf != deaf { sys.cut(s.win, (at.w, at.h), &holes, deaf); #[cfg(windows)] if let Some(c) = s.child { for r in s.holes.iter().filter(|h| !holes.contains(h)) { sys.anew(c, Some(*r)); } } (s.holes, s.deaf) = (holes, deaf); }
        if s.at != at { sys.put(s.win, at); s.at = at; }
        let new = !s.shown; if new { s.shown = true; if let Some(c) = s.child { sys.awake(c, true, s.guest); } sys.show(s.win, true); #[cfg(windows)] if let Some(c) = s.child { sys.anew(c, None); } } new
    }
    pub fn hide(&mut self, id: &str) { let Some(sys) = &self.sys else { return }; if let Some(s) = self.l.get_mut(id).filter(|s| s.shown) { s.shown = false; sys.show(s.win, false); if let Some(c) = s.child { sys.awake(c, false, s.guest); } } }
    /// The engine is gone, and its windows with it.
    pub fn over(&mut self) { for id in self.names() { self.close(&id); } }
    /// Its place is there, and the engine's window in it.
    pub fn ready(&self, id: &str) -> bool { self.l.get(id).is_some_and(|s| s.child.is_some()) }
    /// What isn't its own there now, in the window.
    pub fn holes(&self, id: &str) -> Vec<Rect> { self.l.get(id).map_or(vec![], |s| s.holes.iter().map(|h| Rect { x: h.x + s.at.x, y: h.y + s.at.y, ..*h }).collect()) }
    pub fn close(&mut self, id: &str) { if let (Some(sys), Some(s)) = (&self.sys, self.l.remove(id)) { if let (true, Some(c)) = (s.guest, s.child) { sys.leave(c); } sys.end(s.win); } }
    pub fn names(&self) -> Vec<String> { self.l.keys().cloned().collect() }
    /// What one sees there now.
    pub fn grab(&self, id: &str) -> Option<(i32, i32, Vec<u32>)> { let s = self.l.get(id).filter(|s| s.shown && s.at.w > 0 && s.at.h > 0)?; Some((s.at.w, s.at.h, self.sys.as_ref()?.grab(s.win, s.at.w, s.at.h)?)) }
    pub fn whose(&self, win: u64) -> Option<String> { self.l.iter().find(|s| s.1.win == win).map(|s| s.0.clone()) }
    /// Whose window has the keyboard.
    pub fn typing(&self) -> Option<String> { let sys = self.sys.as_ref()?; let l = sys.typing(); self.l.iter().find(|(_, s)| l.contains(&s.win)).map(|s| s.0.clone()) }
    /// Whether what the screen shows there is this window's, as far as can be told.
    pub fn bare(&self, id: &str) -> bool { #[cfg(windows)] { self.sys.as_ref().zip(self.l.get(id)).is_some_and(|(sys, s)| s.shown && sys.bare(s.win, s.at.w, s.at.h)) } #[cfg(not(windows))] { let _ = id; self.here() } }
    /// Whether it is in this window at all.
    pub fn here(&self) -> bool { self.sys.as_ref().is_some_and(|s| s.here()) }
    /// The keyboard is this window's again.
    pub fn untype(&self) { if let Some(s) = &self.sys { s.take_keys(); } }
    /// All that was asked goes to the screen's server now.
    pub fn done(&self) { if let Some(s) = &self.sys { s.done(); } }
}
/// `whole` without the holes, in rows of rectangles that don't overlap.
#[allow(dead_code)]
fn left((w, h): (i32, i32), holes: &[Rect]) -> Vec<Rect> {
    let mut ys: Vec<i32> = holes.iter().flat_map(|r| [r.y, r.y + r.h]).chain([0, h]).map(|y| y.clamp(0, h)).collect(); ys.sort(); ys.dedup(); let mut l = vec![];
    for y in ys.windows(2) {
        let mut xs: Vec<(i32, i32)> = holes.iter().filter(|r| r.y <= y[0] && r.y + r.h >= y[1]).map(|r| (r.x.max(0), (r.x + r.w).min(w))).collect(); xs.sort(); let mut x = 0;
        for (a, b) in xs { if a > x { l.push(Rect::new(x, y[0], a - x, y[1] - y[0])); } x = x.max(b); } if x < w { l.push(Rect::new(x, y[0], w - x, y[1] - y[0])); }
    } l
}

/// macOS: another program can't draw in a window of ours; pages come as pictures.
#[cfg(target_os = "macos")]
#[allow(unused_variables)]
mod sys {
    use super::Rect;
    pub enum Sys {}
    impl Sys {
        pub fn new(_: &winit::window::Window) -> Option<Sys> { None }
        pub fn put(&self, w: u64, at: Rect) { match *self {} }
        pub fn size(&self, w: u64, s: (i32, i32)) { match *self {} }
        pub fn show(&self, w: u64, on: bool) { match *self {} }
        pub fn adopt(&self, w: u64, into: u64) { match *self {} }
        pub fn leave(&self, w: u64) { match *self {} }
        pub fn awake(&self, w: u64, on: bool, guest: bool) { match *self {} }
        pub fn cut(&self, w: u64, size: (i32, i32), holes: &[Rect], deaf: bool) { match *self {} }
        pub fn end(&self, w: u64) { match *self {} }
        pub fn typing(&self) -> Vec<u64> { match *self {} }
        pub fn here(&self) -> bool { match *self {} }
        pub fn take_keys(&self) { match *self {} }
        pub fn done(&self) { match *self {} }
        pub fn make(&self, w: i32, h: i32, guest: bool) -> Option<u64> { match *self {} }
        pub fn grab(&self, w: u64, x: i32, y: i32) -> Option<Vec<u32>> { match *self {} }
    }
}
#[cfg(target_os = "linux")]
mod sys {
    use super::{left, Rect};
    use as_raw_xcb_connection::AsRawXcbConnection;
    use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
    use x11rb::{connection::Connection, protocol::{shape::{ConnectionExt as _, SK, SO}, xproto::*}, wrapper::ConnectionExt as _, xcb_ffi::XCBConnection};
    /// The connection is the window's own, so that what is moved here and what is painted there keep their order.
    pub struct Sys { watch: std::sync::mpsc::Sender<(u32, bool)>, c: XCBConnection, _x: std::mem::ManuallyDrop<tiny_xlib::Display>, host: u32, /** It has the keyboard while this window does: from the window itself, keys would go to the page under the mouse. */ keys: u32, state: u32, hidden: u32, full: u32 }
    /// Clicks in pages are the engine's, but this window must hear of them: they pass by here first, as they do for a window manager.
    fn clicks(new: std::sync::mpsc::Receiver<(u32, bool)>) {
        let guests = std::sync::Arc::new(std::sync::Mutex::new(vec![])); let known = guests.clone();
        std::thread::spawn(move || {
            let Ok((c, _)) = x11rb::connect(None) else { return }; let c = std::sync::Arc::new(c); let ask = c.clone();
            std::thread::spawn(move || for (w, guest) in new { if guest { guests.lock().unwrap().push(w); } for b in [1u8, 2, 3, 8, 9] { if let Ok(c) = ask.grab_button(true, w, EventMask::BUTTON_PRESS, GrabMode::SYNC, GrabMode::ASYNC, x11rb::NONE, x11rb::NONE, ButtonIndex::from(b), ModMask::ANY) { c.ignore_error(); } } let _ = ask.flush(); });
            while let Ok(e) = c.wait_for_event() { if let x11rb::protocol::Event::ButtonPress(e) = e { // The window manager gives the keyboard to the whole window on a click. The page has it back before the click reaches it: lists it opens would close.
                let mut w = e.event; for _ in 0..4 { match c.query_tree(w).ok().and_then(|t| t.reply().ok()).and_then(|t| t.children.last().copied()) { Some(n) => w = n, None => break } }
                if w != e.event && !known.lock().unwrap().contains(&e.event) { let _ = c.set_input_focus(InputFocus::PARENT, w, e.time).map(|k| k.ignore_error()); }
                if let Ok(k) = c.allow_events(Allow::REPLAY_POINTER, e.time) { k.ignore_error(); } let _ = c.flush(); crate::tell(crate::Ev::PageClick(e.event as u64)); } }
        });
    }
    fn r(r: &Rect) -> Rectangle { Rectangle { x: r.x as i16, y: r.y as i16, width: r.w as u16, height: r.h as u16 } }
    impl Sys {
        pub fn new(w: &winit::window::Window) -> Option<Sys> {
            let (RawDisplayHandle::Xlib(d), RawWindowHandle::Xlib(h)) = (w.display_handle().ok()?.as_raw(), w.window_handle().ok()?.as_raw()) else { return None };
            let x = unsafe { tiny_xlib::Display::from_ptr(d.display?.as_ptr()) }; let c = unsafe { XCBConnection::from_raw_xcb_connection(x.as_raw_xcb_connection().cast(), false) }.ok()?;
            c.shape_query_version().ok()?.reply().ok()?; let name = |n: &str| Some(c.intern_atom(false, n.as_bytes()).ok()?.reply().ok()?.atom); let (state, hidden, full) = (name("_NET_WM_STATE")?, name("_NET_WM_STATE_HIDDEN")?, name("_NET_WM_STATE_FULLSCREEN")?);
            let (host, keys) = (h.window as u32, c.generate_id().ok()?); c.create_window(x11rb::COPY_DEPTH_FROM_PARENT, keys, host, -2, -2, 1, 1, 0, WindowClass::INPUT_OUTPUT, x11rb::COPY_FROM_PARENT, &CreateWindowAux::new().event_mask(EventMask::KEY_PRESS | EventMask::KEY_RELEASE)).ok()?.ignore_error(); c.map_window(keys).ok()?.ignore_error(); let _ = c.flush(); let (watch, new) = std::sync::mpsc::channel(); clicks(new);
            Some(Sys { watch, host, keys, state, hidden, full, c, _x: x })
        }
        pub fn make(&self, w: i32, h: i32, guest: bool) -> Option<u64> {
            let id = self.c.generate_id().ok()?;
            // What was there stays to be seen until the page has drawn: no background.
            self.c.create_window(x11rb::COPY_DEPTH_FROM_PARENT, id, self.host, 0, 0, w.max(1) as u16, h.max(1) as u16, 0, WindowClass::INPUT_OUTPUT, x11rb::COPY_FROM_PARENT, &CreateWindowAux::new().bit_gravity(Gravity::NORTH_WEST)).ok()?.ignore_error(); self.done(); let _ = self.c.sync(); let _ = self.watch.send((id, guest)); Some(id as u64)
        }
        pub fn put(&self, w: u64, at: Rect) { if let Ok(c) = self.c.configure_window(w as u32, &ConfigureWindowAux::new().x(at.x).y(at.y).width(at.w.max(1) as u32).height(at.h.max(1) as u32)) { c.ignore_error(); } }
        pub fn size(&self, w: u64, s: (i32, i32)) { if let Ok(c) = self.c.configure_window(w as u32, &ConfigureWindowAux::new().x(0).y(0).width(s.0.max(1) as u32).height(s.1.max(1) as u32)) { c.ignore_error(); } }
        pub fn show(&self, w: u64, on: bool) { if on { if let Ok(c) = self.c.configure_window(w as u32, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE)) { c.ignore_error(); } if let Ok(c) = self.c.map_window(w as u32) { c.ignore_error(); } } else if let Ok(c) = self.c.unmap_window(w as u32) { c.ignore_error(); } }
        /// A window of another program goes into one of ours, and out of it again (before that is gone, and it with it).
        pub fn adopt(&self, w: u64, into: u64) { if let Ok(c) = self.c.reparent_window(w as u32, into as u32, 0, 0) { c.ignore_error(); } }
        pub fn leave(&self, w: u64) { self.adopt(w, self.keys as u64); }
        /// Chromium draws nothing in a window that says it is hidden.
        pub fn awake(&self, w: u64, on: bool, guest: bool) { let l = [self.full, self.hidden]; let l = &l[!guest as usize..if on { 1 } else { 2 }]; if let Ok(c) = self.c.change_property32(PropMode::REPLACE, w as u32, self.state, AtomEnum::ATOM, l) { c.ignore_error(); } }
        pub fn cut(&self, w: u64, size: (i32, i32), holes: &[Rect], deaf: bool) {
            let w = w as u32; let one = |c: Result<x11rb::cookie::VoidCookie<'_, XCBConnection>, _>| { let _: Result<(), x11rb::errors::ConnectionError> = c.map(|c| c.ignore_error()); };
            if holes.is_empty() { one(self.c.shape_mask(SO::SET, SK::BOUNDING, w, 0, 0, x11rb::NONE)); } else { let l: Vec<Rectangle> = left(size, holes).iter().map(r).collect(); one(self.c.shape_rectangles(SO::SET, SK::BOUNDING, ClipOrdering::UNSORTED, w, 0, 0, &l)); }
            if deaf { one(self.c.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, w, 0, 0, &[])); } else { one(self.c.shape_mask(SO::SET, SK::INPUT, w, 0, 0, x11rb::NONE)); }
        }
        pub fn end(&self, w: u64) { if let Ok(c) = self.c.destroy_window(w as u32) { c.ignore_error(); } self.done(); }
        pub fn grab(&self, win: u64, w: i32, h: i32) -> Option<Vec<u32>> { let i = self.c.get_image(ImageFormat::Z_PIXMAP, win as u32, 0, 0, w as u16, h as u16, !0).ok()?.reply().ok()?; if i.data.len() < (w * h * 4) as usize { return None; } Some(i.data.chunks_exact(4).map(|p| u32::from_le_bytes([p[0], p[1], p[2], 0])).collect()) }
        /// The window with the keyboard, and those around it.
        pub fn typing(&self) -> Vec<u64> { let mut l = vec![]; let Some(mut w) = self.c.get_input_focus().ok().and_then(|c| c.reply().ok()).map(|f| f.focus) else { return l }; for _ in 0..12 { if w < 2 || w == self.host || w == self.keys { break; } l.push(w as u64); let Some(p) = self.c.query_tree(w).ok().and_then(|c| c.reply().ok()) else { break }; w = p.parent; } l }
        pub fn here(&self) -> bool { let f = self.c.get_input_focus().ok().and_then(|c| c.reply().ok()).map_or(0, |f| f.focus); f == self.host || f == self.keys || self.typing().last().is_some_and(|w| self.c.query_tree(*w as u32).ok().and_then(|c| c.reply().ok()).is_some_and(|t| t.parent == self.host)) }
        pub fn take_keys(&self) { if let Ok(c) = self.c.set_input_focus(InputFocus::PARENT, self.keys, x11rb::CURRENT_TIME) { c.ignore_error(); } self.done(); }
        pub fn done(&self) { let _ = self.c.flush(); }
    }
}
#[cfg(windows)]
mod sys {
    use super::{left, Rect};
    use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, System::LibraryLoader::GetModuleHandleW, UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*}};
    pub struct Sys { host: isize }
    fn h(w: u64) -> HWND { w as isize as HWND }
    impl Sys {
        pub fn new(w: &winit::window::Window) -> Option<Sys> {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle}; let RawWindowHandle::Win32(x) = w.window_handle().ok()?.as_raw() else { return None }; let host = x.hwnd.get();
            unsafe {
                let c = WNDCLASSW { lpfnWndProc: Some(heard), hInstance: GetModuleHandleW(std::ptr::null()), lpszClassName: windows_sys::w!("terminalvibe-page"), ..std::mem::zeroed() }; RegisterClassW(&c);
                // What is painted in the window must leave the pages alone.
                let s = GetWindowLongPtrW(host as HWND, GWL_STYLE); if s & WS_CLIPCHILDREN as isize == 0 { SetWindowLongPtrW(host as HWND, GWL_STYLE, s | WS_CLIPCHILDREN as isize); }
            } Some(Sys { host })
        }
        pub fn make(&self, w: i32, y: i32, _guest: bool) -> Option<u64> { let p = unsafe { CreateWindowExW(WS_EX_NOPARENTNOTIFY, windows_sys::w!("terminalvibe-page"), std::ptr::null(), WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS, 0, 0, w, y, self.host as HWND, std::ptr::null_mut(), GetModuleHandleW(std::ptr::null()), std::ptr::null()) }; (!p.is_null()).then_some(p as isize as u64) }
        pub fn put(&self, w: u64, at: Rect) { unsafe { SetWindowPos(h(w), std::ptr::null_mut(), at.x, at.y, at.w, at.h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER); } }
        /// (The engine's window is another program's: nobody waits for that.)
        pub fn size(&self, w: u64, s: (i32, i32)) { unsafe { SetWindowPos(h(w), std::ptr::null_mut(), 0, 0, s.0, s.1, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS); } }
        pub fn show(&self, w: u64, on: bool) { unsafe { if on { SetWindowPos(h(w), HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW); } else { ShowWindow(h(w), SW_HIDE); } } }
        pub fn adopt(&self, w: u64, into: u64) { unsafe { SetParent(h(w), h(into)); } }
        /// This part of it, or all, is painted once more: where it was hidden, something else was painted meanwhile.
        pub fn anew(&self, w: u64, part: Option<Rect>) { let r = part.map(|r| RECT { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h }); unsafe { RedrawWindow(h(w), r.as_ref().map_or(std::ptr::null(), |r| r), std::ptr::null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_FRAME); }
            // The other program may be painting for its old shape just now, so it is told once more.
            use std::sync::atomic::{AtomicBool, Ordering::SeqCst}; static SOON: AtomicBool = AtomicBool::new(false); if !SOON.swap(true, SeqCst) { std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(120)); SOON.store(false, SeqCst); unsafe { RedrawWindow(h(w), std::ptr::null(), std::ptr::null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN); } }); }
        }
        pub fn leave(&self, w: u64) { unsafe { ShowWindowAsync(h(w), SW_HIDE); SetParent(h(w), HWND_MESSAGE); } }
        pub fn awake(&self, w: u64, on: bool, _guest: bool) { unsafe { ShowWindowAsync(h(w), if on { SW_SHOWNA } else { SW_HIDE }); } }
        pub fn cut(&self, w: u64, size: (i32, i32), holes: &[Rect], deaf: bool) {
            unsafe {
                if holes.is_empty() { SetWindowRgn(h(w), std::ptr::null_mut(), 1); }
                else { let all = CreateRectRgn(0, 0, 0, 0); for r in left(size, holes) { let one = CreateRectRgn(r.x, r.y, r.x + r.w, r.y + r.h); CombineRgn(all, all, one, RGN_OR); DeleteObject(one); } SetWindowRgn(h(w), all, 1); }
                if (IsWindowEnabled(h(w)) == 0) != deaf { EnableWindow(h(w), !deaf as i32); }
            }
        }
        pub fn end(&self, w: u64) { unsafe { DestroyWindow(h(w)); } }
        /// From the screen: what a graphics card draws is nowhere else.
        pub fn grab(&self, win: u64, w: i32, y: i32) -> Option<Vec<u32>> {
            unsafe {
                let mut at = POINT { x: 0, y: 0 }; if ClientToScreen(h(win), &mut at) == 0 { return None; } let from = GetDC(std::ptr::null_mut()); if from.is_null() { return None; }
                let i = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -y, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..std::mem::zeroed() }, ..std::mem::zeroed() }; let mut px: *mut core::ffi::c_void = std::ptr::null_mut();
                let (dc, b) = (CreateCompatibleDC(from), CreateDIBSection(from, &i, DIB_RGB_COLORS, &mut px, std::ptr::null_mut(), 0)); let mut out = None;
                if !b.is_null() { let was = SelectObject(dc, b); if BitBlt(dc, 0, 0, w, y, from, at.x, at.y, SRCCOPY) != 0 { GdiFlush(); out = Some(std::slice::from_raw_parts(px.cast::<u32>(), (w * y) as usize).iter().map(|p| p & 0xffffff).collect()); } SelectObject(dc, was); DeleteObject(b); }
                DeleteDC(dc); ReleaseDC(std::ptr::null_mut(), from); out
            }
        }
        pub fn typing(&self) -> Vec<u64> { let mut l = vec![]; unsafe { let mut i = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..std::mem::zeroed() }; if GetGUIThreadInfo(0, &mut i) == 0 { return l; } let mut w = i.hwndFocus; for _ in 0..12 { if w.is_null() || w as isize == self.host { break; } l.push(w as isize as u64); w = GetParent(w); } } l }
        pub fn here(&self) -> bool { unsafe { GetForegroundWindow() as isize == self.host } }
        /// (Which window is in front says little: one of another program inside this one may count as that, or none does.)
        pub fn bare(&self, win: u64, w: i32, y: i32) -> bool {
            let mut at = POINT { x: 0, y: 0 }; if unsafe { ClientToScreen(h(win), &mut at) } == 0 { return false; }
            [(1, 1), (3, 1), (2, 2), (1, 3), (3, 3)].iter().all(|p| unsafe { let o = WindowFromPoint(POINT { x: at.x + w * p.0 / 4, y: at.y + y * p.1 / 4 }); !o.is_null() && GetAncestor(o, GA_ROOT) as isize == self.host })
        }
        pub fn take_keys(&self) { unsafe { SetFocus(self.host as HWND); } }
        pub fn done(&self) {}
    }
    unsafe extern "system" fn heard(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT { match m { WM_ERASEBKGND => 1,
        // One clicked in a window of the user's browser that is in it. (Our own engine says so itself.)
        WM_PARENTNOTIFY if matches!(a as u32 & 0xffff, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN) => { crate::tell(crate::Ev::PageClick(w as isize as u64)); 0 } WM_PAINT => { let mut p = unsafe { std::mem::zeroed() }; unsafe { BeginPaint(w, &mut p); EndPaint(w, &p); } 0 } _ => unsafe { DefWindowProcW(w, m, a, b) } } }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn what_is_left() {
        assert_eq!(left((10, 10), &[Rect::new(2, 3, 4, 5)]), vec![Rect::new(0, 0, 10, 3), Rect::new(0, 3, 2, 5), Rect::new(6, 3, 4, 5), Rect::new(0, 8, 10, 2)]);
        assert!(left((10, 10), &[Rect::new(0, 0, 10, 10)]).is_empty()); let l = left((10, 10), &[Rect::new(0, 0, 6, 6), Rect::new(4, 4, 6, 6)]); assert_eq!(l.iter().map(|r| r.w * r.h).sum::<i32>(), 100 - 36 - 36 + 4);
    }
}
