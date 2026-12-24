//! A view without a window: for tests, and for pictures of it.
use crate::font::Fonts;
use crate::look::Look;
use crate::paint::{Canvas, Rect};
use crate::theme::Theme;
use crate::ui::{Event, Host, Ui};
use winit::keyboard::{Key, ModifiersState, NamedKey};

pub struct Stage<V> { pub view: V, pub host: Host, pub fonts: Fonts, pub look: Look, pub px: Vec<u32>, pub size: (i32, i32) }
impl<V: FnMut(&mut Ui)> Stage<V> {
    /// `k`: how many pixels one point is.
    pub fn new(w: i32, h: i32, k: f32, view: V) -> Self { let mut s = Stage { view, host: Host::new(), fonts: Fonts::new(), look: Look::new(Theme::named("graphite", true), k), px: vec![0; (w * h) as usize], size: (w, h) }; s.tell(None); s }
    fn all(&self) -> Rect { Rect::new(0, 0, self.size.0, self.size.1) }
    pub fn tell(&mut self, e: Option<Event>) { let a = self.all(); self.host.think(&mut self.fonts, &self.look, a, a, e, &mut self.view); }
    pub fn at(&mut self, x: i32, y: i32) { self.tell(Some(Event::Move(x, y))); }
    pub fn click(&mut self, x: i32, y: i32) { self.at(x, y); self.tell(Some(Event::Down(1))); self.tell(Some(Event::Up)); }
    pub fn key(&mut self, k: NamedKey) { let t = if k == NamedKey::Space { Some(" ".into()) } else { None }; self.tell(Some(Event::Key(Key::Named(k), t, ModifiersState::empty()))); }
    pub fn keys(&mut self, t: &str) { for c in t.chars() { self.tell(Some(Event::Key(Key::Character(c.to_string().into()), Some(c.to_string()), ModifiersState::empty()))); } }
    /// Things in motion get to where they go.
    pub fn rest(&mut self) { for _ in 0..200 { self.tell(None); if self.host.out.wake.is_none_or(|w| w > std::time::Instant::now() + std::time::Duration::from_millis(30)) { break; } std::thread::sleep(std::time::Duration::from_millis(12)); } }
    pub fn paint(&mut self) -> &[u32] {
        let a = self.all(); if let Some(t) = &self.host.theme { self.look.t = t.clone(); } let mut cv = Canvas::new(&mut self.px, a.w, a, &mut self.fonts); cv.fill(a, self.look.t.bg); self.host.paint(&mut cv, &self.look, a, a, &mut self.view); &self.px
    }
    /// Writes what shows as a PNG file.
    pub fn save(&mut self, to: &std::path::Path) -> Result<(), image::ImageError> { self.paint(); let b: Vec<u8> = self.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect(); image::RgbImage::from_raw(self.size.0 as u32, self.size.1 as u32, b).unwrap().save(to) }
}
