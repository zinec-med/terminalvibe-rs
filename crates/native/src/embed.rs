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
    pub fn waiting(&self) -> Vec<(u64, i32)> { let l: Vec<_> = self.l.lock().unwrap().iter().map(|w| (w.0, w.1)).collect(); for w in &l { self.sys.size(w.0, w.1, 300); } self.sys.done(); l }
    /// It is a page's from now on, this big.
    pub fn claim(&self, win: u64, w: i32, h: i32) { self.l.lock().unwrap().retain(|x| x.0 != win); self.size(win, w, h); }
    pub fn size(&self, win: u64, w: i32, h: i32) { self.sys.size(win, w.max(1), h.max(1)); self.sys.done(); }
    /// The browser was asked to fill the screen with it, which leaves only the page: so it does, here.
    pub fn full(&self, win: u64, w: i32, h: i32) { self.sys.full(win); self.size(win, w, h); }
    /// Whatever else it opens (a window to print, say) is the user's to see.
    pub fn others(&self) -> bool { let mut l = self.l.lock().unwrap(); let old: Vec<u64> = l.iter().filter(|w| w.2.elapsed().as_millis() > 900).map(|w| w.0).collect(); l.retain(|w| !old.contains(&w.0)); for w in old { self.sys.free(w); } self.sys.done(); !l.is_empty() }
}
/// A width for the next one.
fn wide() -> i32 { static N: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); 520 + N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 40 * 14 }

#[cfg(unix)]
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
    use super::Waiting;
    pub struct Sys;
    impl Sys { pub fn new(_: u32, _: Waiting) -> Option<Sys> { None } pub fn size(&self, _: u64, _: i32, _: i32) {} pub fn full(&self, _: u64) {} pub fn free(&self, _: u64) {} pub fn done(&self) {} }
}
