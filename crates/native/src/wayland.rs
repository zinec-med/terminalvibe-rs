//! On a Wayland desktop: whether the window goes through its X11 bridge (XWayland). Only there a page can have a window of its own inside ours,
//! and is drawn as fast as in a browser. Where the bridge would make text blurry (a scaled screen) the window stays Wayland's own.
use wayland_client::{protocol::{wl_output::{self, WlOutput}, wl_registry::{self, WlRegistry}}, Connection, Dispatch, QueueHandle};

#[derive(Default)]
struct Seen { scales: Vec<i32> }
impl Dispatch<WlRegistry, ()> for Seen {
    fn event(_: &mut Self, r: &WlRegistry, e: wl_registry::Event, _: &(), _: &Connection, q: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = e { if interface == "wl_output" && version >= 2 { r.bind::<WlOutput, _, _>(name, version.min(2), q, ()); } }
    }
}
impl Dispatch<WlOutput, ()> for Seen {
    fn event(s: &mut Self, _: &WlOutput, e: wl_output::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) { if let wl_output::Event::Scale { factor } = e { s.scales.push(factor); } }
}
/// How much each screen is scaled.
fn scales() -> Option<Vec<i32>> {
    let c = Connection::connect_to_env().ok()?; let mut q = c.new_event_queue::<Seen>(); let mut s = Seen::default(); c.display().get_registry(&q.handle(), ());
    q.roundtrip(&mut s).ok()?; q.roundtrip(&mut s).ok()?; Some(s.scales)
}
/// Whether to go through X11. `TERMINALVIBE_X11=1` or `0` says so itself.
pub fn bridge() -> bool {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    if var("DISPLAY").is_none() || var("WAYLAND_DISPLAY").is_none() { return false; }
    match var("TERMINALVIBE_X11").as_deref() { Some("0") => return false, Some(_) => return true, None => {} }
    if !crate::direct() || !crate::xkb() || x11rb::connect(None).is_err() { return false; }
    // KDE lets such windows scale themselves: they are sharp.
    var("XDG_CURRENT_DESKTOP").is_some_and(|d| d.split(':').any(|d| d == "KDE")) || scales().is_some_and(|l| !l.is_empty() && l.iter().all(|s| *s == 1))
}
