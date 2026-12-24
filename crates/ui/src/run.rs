//! A window with a view in it.
use crate::font::Fonts;
use crate::look::Look;
use crate::paint::{Canvas, Rect};
use crate::theme::Theme;
use crate::ui::{Event, Host, Ui};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, StartCause, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle};
use winit::keyboard::ModifiersState;
use winit::window::{Window, WindowId};

/// What the window is like to begin with.
#[derive(Clone)] pub struct Options { pub title: String, /** In points. */ pub size: (f64, f64), pub least: (f64, f64), pub theme: Theme, /** Drawn by the graphics card where that is there (Windows). */ pub gpu: bool }
impl Options {
    pub fn new(title: &str) -> Options { Options { title: title.into(), size: (960.0, 640.0), least: (360.0, 240.0), theme: Theme::named("graphite", true), gpu: true } }
    pub fn size(mut self, w: f64, h: f64) -> Self { self.size = (w, h); self }
    pub fn theme(mut self, t: Theme) -> Self { self.theme = t; self }
    pub fn gpu(mut self, on: bool) -> Self { self.gpu = on; self }
}
/// How often something in motion is painted where nobody tells when the screen is ready.
const FRAME: Duration = Duration::from_micros(8300);

type Surface = softbuffer::Surface<OwnedDisplayHandle, Arc<Window>>;
struct Main<V> { o: Options, view: V, host: Host, fonts: Fonts, look: Look, win: Option<Arc<Window>>, surface: Option<Surface>, #[cfg(windows)] flip: Option<crate::flip::Flip>, #[cfg(windows)] px: Vec<u32>, size: (i32, i32), mouse: (i32, i32), mods: ModifiersState, last: Option<(Instant, (i32, i32), u8)>, painted: Instant, title: String }

/// Opens a window, shows the view in it, and comes back when it is closed.
pub fn run(o: Options, view: impl FnMut(&mut Ui) + 'static) -> Result<(), winit::error::EventLoopError> {
    let l = EventLoop::new()?; let look = Look::new(o.theme.clone(), 1.0); let title = o.title.clone();
    let mut m = Main { o, view, host: Host::new(), fonts: Fonts::new(), look, win: None, surface: None, #[cfg(windows)] flip: None, #[cfg(windows)] px: vec![], size: (0, 0), mouse: (0, 0), mods: ModifiersState::empty(), last: None, painted: Instant::now(), title };
    l.run_app(&mut m)
}
/// How many pixels one notch of the wheel goes. Windows' own setting counts.
pub fn notch() -> f32 {
    #[cfg(windows)] {
        #[link(name = "user32")] extern "system" { fn SystemParametersInfoW(what: u32, n: u32, v: *mut core::ffi::c_void, f: u32) -> i32; }
        let mut n: u32 = 3; unsafe { SystemParametersInfoW(0x68, 0, (&mut n as *mut u32).cast(), 0); }
        return if n == u32::MAX { 600.0 } else { n.min(30) as f32 * 100.0 / 3.0 };
    }
    #[cfg(not(windows))] 120.0
}
impl<V: FnMut(&mut Ui)> Main<V> {
    fn all(&self) -> Rect { Rect::new(0, 0, self.size.0, self.size.1) }
    fn think(&mut self, el: &ActiveEventLoop, e: Option<Event>) {
        let all = self.all(); if all.w <= 0 || all.h <= 0 { return; } self.host.think(&mut self.fonts, &self.look, all, all, e, &mut self.view); let Some(w) = &self.win else { return };
        if self.host.out.quit { return el.exit(); } if let Some(t) = &self.host.out.title { if *t != self.title { w.set_title(t); self.title = t.clone(); } }
        w.set_cursor(self.host.out.cursor); if self.host.out.dirty { w.request_redraw(); }
    }
    fn draw(&mut self) {
        let all = self.all(); let (Some(w), true) = (self.win.clone(), all.w > 0 && all.h > 0) else { return }; if let Some(t) = &self.host.theme { self.look.t = t.clone(); }
        #[cfg(windows)] if self.surface.is_none() { return self.draw_flip(&w); } let Some(s) = &mut self.surface else { return };
        let (Some(cw), Some(ch)) = (std::num::NonZeroU32::new(all.w as u32), std::num::NonZeroU32::new(all.h as u32)) else { return }; if s.resize(cw, ch).is_err() { return; } let Ok(mut b) = s.buffer_mut() else { return };
        let mut cv = Canvas::new(&mut b, all.w, all, &mut self.fonts); cv.fill(all, self.look.t.bg); self.host.paint(&mut cv, &self.look, all, all, &mut self.view); w.pre_present_notify(); let _ = b.present(); self.painted = Instant::now();
    }
    #[cfg(windows)] fn draw_flip(&mut self, w: &Window) {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle}; let all = self.all();
        if self.flip.is_none() { let Ok(RawWindowHandle::Win32(h)) = w.window_handle().map(|h| h.as_raw()) else { return }; self.fonts.deck = None; self.flip = crate::flip::Flip::new(h.hwnd.get(), self.size, self.look.t.bg, self.o.gpu).or_else(|_| crate::flip::Flip::new(h.hwnd.get(), self.size, self.look.t.bg, false)).ok(); }
        let Some(f) = &mut self.flip else { return }; f.turn();
        let done = if f.card {
            let d = self.fonts.deck.get_or_insert_with(|| Box::new(crate::deck::Deck::new(self.size))); d.resize(self.size); d.all_new(false); let mut none = []; let mut cv = Canvas::new(&mut none, all.w, all, &mut self.fonts); cv.fill(all, self.look.t.bg); self.host.paint(&mut cv, &self.look, all, all, &mut self.view); let mut d = self.fonts.deck.take().unwrap(); let r = f.draw(&mut d, &[all]); self.fonts.deck = Some(d); r
        } else { self.px.resize((all.w * all.h) as usize, 0); let mut cv = Canvas::new(&mut self.px, all.w, all, &mut self.fonts); cv.fill(all, self.look.t.bg); self.host.paint(&mut cv, &self.look, all, all, &mut self.view); f.show(&self.px, self.size, &[all]) };
        // The card gave up: from now on without it.
        if done.is_err() { if f.card { self.o.gpu = false; } self.flip = None; self.fonts.deck = None; w.request_redraw(); } self.painted = Instant::now();
    }
}
impl<V: FnMut(&mut Ui)> ApplicationHandler for Main<V> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.win.is_some() { return; }
        let at = Window::default_attributes().with_title(&self.o.title).with_visible(false).with_inner_size(LogicalSize::new(self.o.size.0, self.o.size.1)).with_min_inner_size(LogicalSize::new(self.o.least.0, self.o.least.1));
        let w = match el.create_window(at) { Ok(w) => Arc::new(w), Err(e) => { eprintln!("no window: {e}"); return el.exit(); } }; let s = w.inner_size(); self.size = (s.width as i32, s.height as i32); self.look.k = w.scale_factor() as f32;
        if !cfg!(windows) { let c = softbuffer::Context::new(el.owned_display_handle()).and_then(|c| softbuffer::Surface::new(&c, w.clone())); match c { Ok(s) => self.surface = Some(s), Err(e) => { eprintln!("nothing to draw on: {e}"); return el.exit(); } } }
        w.set_ime_allowed(true); self.win = Some(w.clone()); self.think(el, None); self.draw(); w.set_visible(true); w.request_redraw();
    }
    fn new_events(&mut self, el: &ActiveEventLoop, c: StartCause) { if matches!(c, StartCause::ResumeTimeReached { .. }) && self.host.out.wake.is_some_and(|w| w <= Instant::now()) { self.think(el, None); } }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        match e {
            WindowEvent::CloseRequested => el.exit(), WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::Resized(s) => { self.size = (s.width as i32, s.height as i32); self.think(el, None); self.draw(); }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => { self.look.k = scale_factor as f32; self.think(el, None); }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(), WindowEvent::Focused(f) => self.think(el, Some(Event::Active(f))),
            WindowEvent::CursorMoved { position: p, .. } => { self.mouse = (p.x as i32, p.y as i32); self.think(el, Some(Event::Move(self.mouse.0, self.mouse.1))); }
            WindowEvent::CursorLeft { .. } => self.think(el, Some(Event::Leave)),
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => if state == ElementState::Pressed {
                let (now, (x, y)) = (Instant::now(), self.mouse); let far = self.look.z(4.0); let n = match self.last { Some((t, (a, b), n)) if now - t < Duration::from_millis(450) && (a - x).abs() <= far && (b - y).abs() <= far => n % 3 + 1, _ => 1 }; self.last = Some((now, self.mouse, n)); self.think(el, Some(Event::Down(n)));
            } else { self.think(el, Some(Event::Up)); },
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. } => self.think(el, Some(Event::Right)),
            WindowEvent::MouseWheel { delta, phase, .. } => { let k = self.look.k; let (x, y, fine) = match delta { MouseScrollDelta::LineDelta(x, y) => (x * notch() * k, y * notch() * k, (y - y.round()).abs() > 0.002 || (x - x.round()).abs() > 0.002), MouseScrollDelta::PixelDelta(p) => (p.x as f32, p.y as f32, true) }; let (x, y) = if self.mods.shift_key() && x == 0.0 { (y, 0.0) } else { (x, y) }; self.think(el, Some(Event::Wheel { x, y, fine, end: phase == TouchPhase::Ended })); }
            WindowEvent::KeyboardInput { event: k, is_synthetic: false, .. } if k.state == ElementState::Pressed => self.think(el, Some(Event::Key(k.logical_key.clone(), k.text.as_ref().map(|t| t.to_string()), self.mods))),
            WindowEvent::Ime(winit::event::Ime::Commit(t)) => self.think(el, Some(Event::Paste(t))),
            _ => {}
        }
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) { el.set_control_flow(match self.host.out.wake { Some(w) => ControlFlow::WaitUntil(w.max(self.painted + FRAME)), None => ControlFlow::Wait }); }
}
