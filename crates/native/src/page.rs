//! A dialog written with the components of tv-ui. What it is made of goes into `Page::ui`; everything else is done here:
//! `a.open_sheet(Page::sheet(my_page))`.
use crate::app::{App, Hit};
use crate::paint::{Canvas, Rect};
use crate::sheet::{Pen, Sheet};
use std::time::Instant;
use tv_ui::{CursorIcon, Event, Host, Ui};
use winit::event::KeyEvent;
use winit::keyboard::ModifiersState;

#[cfg_attr(not(test), allow(dead_code))] pub trait Page: 'static {
    /// How big it is at most, in points.
    fn size(&self) -> (f32, f32) { (460.0, 320.0) }
    /// What is in it. False: it closes.
    fn ui(&mut self, a: &mut App, ui: &mut Ui) -> bool;
    fn sheet(self) -> Box<dyn Sheet> where Self: Sized { Box::new(Hosted { page: self, host: Host::new(), r: Rect::new(0, 0, 0, 0), stays: true }) }
}
struct Hosted<P> { page: P, host: Host, r: Rect, stays: bool }
impl<P: Page> Hosted<P> {
    fn tell(&mut self, a: &mut App, e: Option<Event>) -> bool {
        let mut fonts = std::mem::replace(&mut a.fonts, crate::font::Fonts::none()); self.think(a, &mut fonts, e); a.fonts = fonts; a.all |= self.host.out.dirty; self.stays
    }
    fn think(&mut self, a: &mut App, fonts: &mut crate::font::Fonts, e: Option<Event>) { let (look, all) = (Pen::of(a).look(), Rect::new(0, 0, a.size.0, a.size.1)); let Hosted { page, host, r, stays } = self; host.think(fonts, &look, all, *r, e, &mut |ui| *stays &= page.ui(a, ui)); }
}
impl<P: Page> Sheet for Hosted<P> {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (w, h) = self.page.size(); let r = p.page(a, cv, w, h, 16.0); let all = Rect::new(0, 0, a.size.0, a.size.1); a.hits.push((all, Hit::Sheet(1))); self.r = r.inset(p.z(20.0)); self.think(a, cv.fonts, None);
        let look = p.look(); let (area, Hosted { page, host, .. }) = (self.r, self); host.paint(cv, &look, all, area, &mut |ui| { page.ui(a, ui); }); p.edge(cv, r);
    }
    fn click(&mut self, a: &mut App, part: u32, n: u8) -> bool { let m = a.pointer(); if !self.host.open() && !self.r.inset(-a.z(20.0)).has(m.0, m.1) { return false; } a.drag_ask(part); self.tell(a, Some(Event::Move(m.0, m.1))) && self.tell(a, Some(Event::Down(n))) }
    fn drag(&mut self, a: &mut App, _: u32) { let m = a.pointer(); self.tell(a, Some(Event::Move(m.0, m.1))); }
    fn dropped(&mut self, a: &mut App, _: u32) { self.tell(a, Some(Event::Up)); }
    fn right(&mut self, a: &mut App, _: u32, at: (i32, i32)) { self.tell(a, Some(Event::Move(at.0, at.1))); self.tell(a, Some(Event::Right)); }
    fn hover(&mut self, a: &mut App, part: u32) { self.roams(a, part); }
    fn roams(&mut self, a: &mut App, _: u32) -> bool { let m = a.pointer(); self.tell(a, Some(Event::Move(m.0, m.1))); self.host.out.dirty }
    // (It comes in even steps already.)
    fn wheel(&mut self, a: &mut App, by: i32) { self.tell(a, Some(Event::Wheel { x: 0.0, y: by as f32, fine: true, end: false })); }
    fn key(&mut self, a: &mut App, e: &KeyEvent, m: ModifiersState) -> bool { let open = self.host.open(); let k = e.logical_key.clone(); let esc = k == winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape); let stays = self.tell(a, Some(Event::Key(k, e.text.as_ref().map(|t| t.to_string()), m))); stays && (open || !esc) }
    fn text(&mut self, a: &mut App, t: &str) { self.tell(a, Some(Event::Paste(t.into()))); }
    fn cursor(&self, _: &App, _: u32) -> u8 { match self.host.out.cursor { CursorIcon::Pointer => 0, CursorIcon::Text => 1, _ => 2 } }
    fn tick(&mut self, a: &mut App, now: Instant) -> Option<Instant> { if self.host.out.wake.is_some_and(|w| w <= now) { self.tell(a, None); } self.host.out.wake.map(|w| w.max(now + std::time::Duration::from_millis(8))) }
    fn over(&self) -> bool { !self.stays }
}
#[cfg(test)] mod tests {
    use super::*;
    use winit::event::MouseButton;
    #[derive(Default)] struct Ask { on: bool, name: String, said: std::rc::Rc<std::cell::RefCell<String>>, spots: std::rc::Rc<std::cell::RefCell<Vec<Rect>>> }
    impl Page for Ask {
        fn ui(&mut self, a: &mut App, ui: &mut Ui) -> bool { let mut l = vec![]; ui.heading("New thing"); ui.input(&mut self.name, "Name"); l.push(ui.last().r); ui.switch("Loud", &mut self.on); l.push(ui.last().r); let done = ui.primary("Create"); l.push(ui.last().r); if done { *self.said.borrow_mut() = format!("{} {}", self.name, self.on); a.say("Created"); } *self.spots.borrow_mut() = l; !done }
    }
    /// The mouse and what is pasted get to it, and it closes itself.
    #[test] fn in_the_app() {
        tv_core::config::ensure_dirs(); let mut a = App::new(); a.size = (900, 700); a.scale = 1.0; let ask = Ask::default(); let (said, spots) = (ask.said.clone(), ask.spots.clone()); a.open_sheet(ask.sheet()); let mut px = vec![0u32; 900 * 700];
        let show = |a: &mut App, px: &mut Vec<u32>| { a.all = true; a.gather(); a.present(px, 0); }; show(&mut a, &mut px); let l = spots.borrow().clone(); assert!(l.len() == 3 && l[0].w > 300 && l[0].x > 220, "{l:?}"); assert!(px[(l[2].y * 900 + l[2].x + 5 + 900 * 16) as usize] & 0xffffff == a.theme.accent, "the button shows");
        let press = |a: &mut App, r: Rect| { let (x, y) = (r.x + r.w / 2, r.y + r.h / 2); a.sheet(|_, _| true); a.mouse_at(x, y); a.sheet_press(Hit::Sheet(1), MouseButton::Left); if a.sheet.is_some() { a.sheet(|s, a| { s.dropped(a, 1); !s.over() }); } };
        press(&mut a, l[0]); a.sheet(|s, a| { s.text(a, "Box"); true }); press(&mut a, l[1]); show(&mut a, &mut px); assert!(a.sheet.is_some()); press(&mut a, l[2]); assert_eq!(*said.borrow(), "Box true"); assert!(a.sheet.is_none());
        a.open_sheet(Ask::default().sheet()); show(&mut a, &mut px); a.mouse_at(5, 690); a.sheet_press(Hit::Sheet(1), MouseButton::Left); assert!(a.sheet.is_none(), "a press beside it closes it");
    }
}
