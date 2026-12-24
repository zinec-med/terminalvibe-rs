//! What the user does, and what comes of it, without a window.
use std::cell::RefCell;
use std::rc::Rc;
use tv_ui::stage::Stage;
use tv_ui::{Event, Item, Rect, Ui};
use winit::keyboard::{Key, ModifiersState, NamedKey};

#[derive(Default)] struct App { on: bool, pressed: u32, name: String, note: String, shell: usize, open: bool, inside: u32, entered: bool, volume: f32, seen: Vec<usize>, at: std::collections::HashMap<&'static str, Rect>, chosen: Option<usize>, off: bool }
fn view(a: &mut App, ui: &mut Ui) {
    let put = |a: &mut App, ui: &Ui, n| { a.at.insert(n, ui.last().r); };
    ui.disabled(a.off, |ui| { if ui.button("Press") { a.pressed += 1; } put(a, ui, "button"); }); ui.switch("Wireless", &mut a.on); put(a, ui, "switch"); ui.input(&mut a.name, "Name"); a.entered |= ui.entered(); put(a, ui, "name");
    ui.select(&mut a.shell, &["one", "two", "three"]); put(a, ui, "select"); ui.slider(&mut a.volume, 0.0, 1.0, 0.1); put(a, ui, "slider"); ui.text_area(&mut a.note, "", 3); put(a, ui, "note");
    ui.item("", "Row", "", false); put(a, ui, "row"); if let Some(n) = ui.context(&[Item::new("a"), Item::line(), Item::new("b")]) { a.chosen = Some(n); }
    a.seen.clear(); ui.rows(1000, 20.0, Some(100.0), |ui, i| { a.seen.push(i); ui.label("x"); });
    let mut open = a.open; ui.dialog(&mut open, "Sure?", 300.0, |ui| { if ui.button("Yes") { a.inside += 1; } put(a, ui, "yes"); }); a.open = open;
}
type S = Stage<Box<dyn FnMut(&mut Ui)>>;
fn stage() -> (S, Rc<RefCell<App>>) { let a = Rc::new(RefCell::new(App::default())); let b = a.clone(); (Stage::new(600, 700, 1.0, Box::new(move |ui: &mut Ui| view(&mut b.borrow_mut(), ui))), a) }
fn mid(a: &Rc<RefCell<App>>, n: &str) -> (i32, i32) { let r = a.borrow().at[n]; (r.x + r.w / 2, r.y + r.h / 2) }
fn click(s: &mut S, a: &Rc<RefCell<App>>, n: &str) { let (x, y) = mid(a, n); s.click(x, y); }

#[test] fn pressing() {
    let (mut s, a) = stage(); click(&mut s, &a, "button"); assert_eq!(a.borrow().pressed, 1); s.paint(); s.paint(); assert_eq!(a.borrow().pressed, 1, "painting presses nothing");
    let (x, y) = mid(&a, "button"); s.at(x, y); s.tell(Some(Event::Down(1))); s.at(x, y + 300); s.tell(Some(Event::Up)); assert_eq!(a.borrow().pressed, 1, "let go somewhere else");
    click(&mut s, &a, "switch"); assert!(a.borrow().on); a.borrow_mut().off = true; click(&mut s, &a, "button"); assert_eq!(a.borrow().pressed, 1, "it can't be used");
}
#[test] fn keyboard() {
    let (mut s, a) = stage(); s.key(NamedKey::Tab); s.key(NamedKey::Space); assert_eq!(a.borrow().pressed, 1); s.key(NamedKey::Tab); s.key(NamedKey::Enter); assert!(a.borrow().on);
    s.key(NamedKey::Tab); assert!(s.host.typing()); s.keys("ab"); s.key(NamedKey::Space); s.keys("c"); assert_eq!(a.borrow().name, "ab c"); s.key(NamedKey::Enter); assert!(a.borrow().entered);
    s.key(NamedKey::Tab); s.key(NamedKey::ArrowDown); assert!(s.host.open()); s.key(NamedKey::ArrowDown); s.key(NamedKey::Enter); assert_eq!(a.borrow().shell, 1); assert!(!s.host.open());
    s.key(NamedKey::Tab); s.key(NamedKey::ArrowRight); assert!((a.borrow().volume - 0.1).abs() < 1e-6);
    s.key(NamedKey::Tab); s.keys("one"); s.key(NamedKey::Enter); s.keys("two"); s.key(NamedKey::ArrowUp); s.keys("!"); assert_eq!(a.borrow().note, "one!\ntwo"); assert_eq!(a.borrow().name, "ab c");
    let shift = |k| Some(Event::Key(Key::Named(k), None, ModifiersState::SHIFT)); s.tell(shift(NamedKey::Tab)); s.key(NamedKey::Home); assert_eq!(a.borrow().volume, 0.0);
}
#[test] fn mouse_in_text() {
    let (mut s, a) = stage(); a.borrow_mut().name = "hello world".into(); let r = a.borrow().at["name"]; s.at(r.x + 16, r.y + 16); s.tell(Some(Event::Down(1))); s.at(r.x + 400, r.y + 16); s.tell(Some(Event::Up)); s.keys("x"); let n = a.borrow().name.clone(); assert!(n.len() <= 2 && n.ends_with('x'), "{n}");
    a.borrow_mut().name = "hello world".into(); s.tell(None); s.at(r.x + 20, r.y + 16); s.tell(Some(Event::Down(2))); s.tell(Some(Event::Up)); s.keys("y"); assert_eq!(a.borrow().name, "y world"); s.tell(Some(Event::Paste("1\n2".into()))); assert_eq!(a.borrow().name, "y1 2 world");
}
#[test] fn lists_and_dialogs() {
    let (mut s, a) = stage(); click(&mut s, &a, "select"); assert!(s.host.open()); let r = a.borrow().at["select"]; s.click(r.x + 30, r.y + r.h + 4 + 4 + 28 * 2 + 10); assert_eq!(a.borrow().shell, 2); assert!(!s.host.open());
    click(&mut s, &a, "select"); let b = a.borrow().pressed; click(&mut s, &a, "button"); assert_eq!(a.borrow().pressed, b, "the press only closes the list"); assert!(!s.host.open());
    let (x, y) = mid(&a, "row"); s.at(x, y); s.tell(Some(Event::Right)); assert!(s.host.open()); s.click(x + 10, y + 4 + 4 + 28 + 9 + 10); assert_eq!(a.borrow().chosen, Some(2));
    a.borrow_mut().open = true; s.tell(None); s.rest(); click(&mut s, &a, "yes"); assert_eq!(a.borrow().inside, 1); assert!(a.borrow().open); click(&mut s, &a, "button"); assert!(!a.borrow().open); assert_eq!(a.borrow().pressed, b);
    a.borrow_mut().open = true; s.tell(None); s.key(NamedKey::Tab); s.key(NamedKey::Space); assert_eq!(a.borrow().inside, 2, "the keyboard stays in the dialog"); s.key(NamedKey::Escape); assert!(!a.borrow().open);
}
#[test] fn rolling() {
    let (mut s, a) = stage(); let r = a.borrow().at["row"]; assert!(a.borrow().seen.len() <= 7 && a.borrow().seen[0] == 0); s.at(r.x + 50, r.y + r.h + 60); s.tell(Some(Event::Wheel { x: 0.0, y: -120.0, fine: false, end: false })); s.rest(); assert_eq!(a.borrow().seen[0], 6);
    for _ in 0..3 { s.tell(Some(Event::Wheel { x: 0.0, y: 400.0, fine: false, end: false })); } s.rest(); assert_eq!(a.borrow().seen[0], 0);
}
/// What the graphics card is told to draw is what the processor paints.
#[cfg(feature = "bench")] #[test] fn card_like_processor() {
    let (mut s, a) = stage(); a.borrow_mut().name = "text".into(); a.borrow_mut().open = true; s.rest(); let px = s.paint().to_vec(); let size = s.size; let all = Rect::new(0, 0, size.0, size.1); let mut b = tv_ui::deck::Bench::new(size); let mut d = Box::new(tv_ui::deck::Deck::new(size)); d.all_new(false); s.fonts.deck = Some(d);
    let mut none = []; let look = s.look.clone(); { let mut cv = tv_ui::Canvas::new(&mut none, size.0, all, &mut s.fonts); cv.fill(all, look.t.bg); s.host.paint(&mut cv, &look, all, all, &mut s.view); } b.run(&mut s.fonts.deck.take().unwrap());
    let far = px.iter().zip(&b.px).filter(|(p, q)| [16, 8, 0].iter().any(|s| ((*p >> s & 255) as i32 - (*q >> s & 255) as i32).abs() > 6)).count(); assert!(far < 30, "{far} pixels differ");
}
