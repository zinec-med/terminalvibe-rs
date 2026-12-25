//! What is dragged in from other programs. (Not a part of winit: added for TerminalVibe, see `platform::drag`.)

use std::io::Read;

use sctk::data_device_manager::data_device::{DataDeviceData, DataDeviceHandler};
use sctk::data_device_manager::data_offer::{DataOfferHandler, DragOffer};
use sctk::data_device_manager::data_source::DataSourceHandler;
use sctk::data_device_manager::WritePipe;
use sctk::reexports::client::protocol::wl_data_device::WlDataDevice;
use sctk::reexports::client::protocol::wl_data_device_manager::DndAction;
use sctk::reexports::client::protocol::wl_data_source::WlDataSource;
use sctk::reexports::client::protocol::wl_surface::WlSurface;
use sctk::reexports::client::{Connection, Proxy, QueueHandle};

use crate::platform::drag::{self, uris, Dragged};
use crate::platform_impl::wayland::make_wid;
use crate::platform_impl::wayland::state::WinitState;

const FILES: &str = "text/uri-list";
/// The forms that are taken: files before text.
const FORMS: [&str; 4] = [FILES, "text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];

fn offer(device: &WlDataDevice) -> Option<(DragOffer, &'static str)> {
    let offer = device.data::<DataDeviceData>()?.drag_offer()?;
    let form = offer.with_mime_types(|l| FORMS.into_iter().find(|f| l.iter().any(|m| m == f)))?;
    Some((offer, form))
}

impl WinitState {
    /// Where on its window something is, in pixels.
    fn drag_place(&mut self, offer: &DragOffer, x: f64, y: f64) -> Option<(i32, i32)> {
        let window = self.windows.get_mut().get(&make_wid(&offer.surface))?;
        let k = window.lock().unwrap().scale_factor();
        Some(((x * k) as i32, (y * k) as i32))
    }
}

impl DataDeviceHandler for WinitState {
    fn enter(
        &mut self,
        conn: &Connection,
        qh: &QueueHandle<Self>,
        device: &WlDataDevice,
        x: f64,
        y: f64,
        _: &WlSurface,
    ) {
        if !drag::say(None) {
            return;
        }
        if let Some((offer, form)) = offer(device) {
            offer.accept_mime_type(offer.serial, Some(form.to_owned()));
            offer.set_actions(DndAction::Copy | DndAction::Move, DndAction::Copy);
        }
        self.motion(conn, qh, device, x, y);
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        drag::say(Some(Dragged::Gone));
    }

    fn motion(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        device: &WlDataDevice,
        x: f64,
        y: f64,
    ) {
        let Some((offer, form)) = offer(device) else { return };
        if let Some((x, y)) = self.drag_place(&offer, x, y) {
            drag::say(Some(Dragged::Over(form != FILES, x, y)));
        }
    }

    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}

    fn drop_performed(&mut self, conn: &Connection, _: &QueueHandle<Self>, device: &WlDataDevice) {
        let Some((offer, form)) = offer(device) else { return };
        let (at, pipe) = (self.drag_place(&offer, offer.x, offer.y), offer.receive(form.to_owned()));
        let conn = conn.clone();
        let _ = conn.flush();
        // The other program writes as it likes: that isn't waited for here.
        std::thread::spawn(move || {
            let mut data = vec![];
            let read = pipe.and_then(|mut p| p.read_to_end(&mut data));
            offer.finish();
            offer.destroy();
            let _ = conn.flush();
            let (Ok(_), Some((x, y))) = (read, at) else {
                drag::say(Some(Dragged::Gone));
                return;
            };
            drag::say(Some(match if form == FILES { uris(&data) } else { text(&data) } {
                Dragged::Files(l, ..) => Dragged::Files(l, x, y),
                Dragged::Text(t, ..) => Dragged::Text(t, x, y),
                d => d,
            }));
        });
    }
}

fn text(data: &[u8]) -> Dragged {
    let t = String::from_utf8_lossy(data);
    let t = t.trim_end_matches('\0');
    if t.is_empty() {
        Dragged::Gone
    } else {
        Dragged::Text(t.to_owned(), 0, 0)
    }
}

impl DataOfferHandler for WinitState {
    fn source_actions(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }

    fn selected_action(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }
}

/// Nothing is dragged out of our windows.
impl DataSourceHandler for WinitState {
    fn accept_mime(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlDataSource,
        _: Option<String>,
    ) {
    }

    fn send_request(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlDataSource,
        _: String,
        _: WritePipe,
    ) {
    }

    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}

    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}

    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}

    fn action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: DndAction) {}
}

sctk::delegate_data_device!(WinitState);
