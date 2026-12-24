//! What a view is written with. A view is a function that says what there is, from top to bottom, each time something happened;
//! what it is given back tells what the user did. Nothing is to be kept, bound or told to change: the next frame says it anew.
//!
//! How a frame goes: what happened (`Event`) is taken in by a run of the view that paints nothing (`Host::think`). Then the view is run
//! until every size it measured is the size it was placed with. Then one more run paints (`Host::paint`), and nothing happens in that.
use crate::field::Field;
use crate::font::{Fonts, MEDIUM, REGULAR, SEMIBOLD};
use crate::look::{Look, State};
use crate::paint::{Canvas, Rect};
use crate::scroll::{Ease, Even, Fingers, How};
use crate::theme::{Rgb, Theme};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::panic::Location;
use std::time::{Duration, Instant};
use winit::keyboard::{Key, ModifiersState, NamedKey};
pub use winit::window::CursorIcon;

pub type Id = u64;

/// Something the user did.
#[derive(Clone, Debug)]
pub enum Event {
    Move(i32, i32), Leave, /** The left button, the n-th time in a row. */ Down(u8), Up, Right,
    /// In pixels, down and right are less than nothing. `fine`: a touchpad. `end`: the fingers are off.
    Wheel { x: f32, y: f32, fine: bool, end: bool },
    /// With what it writes.
    Key(Key, Option<String>, ModifiersState), Paste(String), /** The window has the keyboard or not. */ Active(bool),
}
/// What a view is to be shown with next.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Out { /** What shows has changed. */ pub dirty: bool, /** When it will change by itself. */ pub wake: Option<Instant>, pub cursor: CursorIcon, pub quit: bool, pub title: Option<String> }

#[derive(Default)] struct Input { mouse: Option<(i32, i32)>, down: bool, pressed: u8, released: bool, moved: bool, right: bool, wheel: Option<(f32, f32, bool, bool)>, key: Option<(Key, Option<String>, ModifiersState)>, paste: Option<String>, tab: i8 }
struct Glide { from: f32, to: f32, at: Instant, long: f32 }
#[derive(Default)] struct Roll { top: i32, how: Option<(i32, How)>, even: Option<Even>, fingers: Fingers, tall: i32, h: i32 }
struct Pop { id: Id, sel: Option<usize>, r: Rect, top: i32, at: Rect }
struct Toast { text: String, bad: bool, at: Instant }
/// What outlives a frame: where the keyboard is, how far things are scrolled, what is in motion.
#[derive(Default)]
struct Memory {
    now: Option<Instant>, inp: Input, active: bool, focus: Option<Id>, /** It got there by the keyboard. */ ring: bool, order: Vec<Id>, held: Option<Id>, clicks: u8, grab: i32, hot: Option<Id>, was_hot: Option<Id>, since: Option<Instant>, caret: Option<Instant>,
    glides: HashMap<Id, Glide>, rolls: HashMap<Id, Roll>, sizes: HashMap<Id, (i32, i32)>, fields: HashMap<Id, Field>, folds: HashMap<Id, bool>, pop: Option<Pop>, toasts: Vec<Toast>, layers: usize, told: Option<Id>, seen: Vec<Id>,
}
fn ident(of: impl Hash) -> Id { let mut h = std::hash::DefaultHasher::new(); of.hash(&mut h); h.finish() }
/// How long things take to change colour, and to slide.
const FADE: f32 = 0.15; const TIP: Duration = Duration::from_millis(500); const TOAST: Duration = Duration::from_millis(3600); const BLINK: Duration = Duration::from_millis(500);

/// Holds a view's state between frames, wherever it is shown: `run` has one for its window, TerminalVibe one for each dialog made this way.
#[derive(Default)] pub struct Host { mem: Memory, pub out: Out, /** Set by the view with `Ui::theme`. */ pub theme: Option<Theme> }

/// Where the next thing goes.
#[derive(Clone)] struct Flow { r: Rect, /** Where the next one starts. */ x: i32, y: i32, gap: i32, row: Option<i32>, /** The furthest anything went. */ wide: i32, low: i32 }
/// Popups are painted after everything else.
type Late<'c> = Box<dyn FnOnce(&Look, &mut Canvas) + 'c>;

/// The last thing that was put: `tip` and `context` are about that one.
#[derive(Clone, Copy, Default, Debug)] pub struct Last { pub id: Id, pub r: Rect, pub hover: bool, pub focus: bool, pub off: bool, pub right: bool }

pub struct Ui<'u, 'c> {
    pub look: Look, pub(crate) cv: &'u mut Canvas<'c>, mem: &'u mut Memory, out: &'u mut Out, theme: &'u mut Option<Theme>, window: Rect, flow: Flow, clip: Rect, ids: Vec<Id>, uses: HashMap<Id, u32>,
    layer: usize, painted: Option<usize>, most: usize, again: bool, off: bool, last: Last, late: Vec<Late<'static>>, width: Option<i32>, entered: bool, ground: Rgb,
}

impl Host {
    pub fn new() -> Host { Host { mem: Memory { active: true, ..Default::default() }, ..Default::default() } }
    /// Takes in what happened, if anything, and finds out where everything goes. `area`: the view's part of the window.
    pub fn think(&mut self, fonts: &mut Fonts, look: &Look, window: Rect, area: Rect, event: Option<Event>, view: &mut dyn FnMut(&mut Ui)) {
        let now = Instant::now(); let before = self.sign(); let idle = event.is_none(); let m = &mut self.mem; m.now = Some(now);
        let mut loud = false; if let Some(e) = event { loud = !matches!(e, Event::Move(..)) || m.inp.down; m.take(e, now); }
        let deck = fonts.deck.take(); let mut rounds = 0;
        loop {
            let mut none: [u32; 0] = []; let mut cv = Canvas::new(&mut none, 0, Rect::new(0, 0, 0, 0), fonts); let first = rounds == 0;
            let again = self.pass(&mut cv, look, window, area, None, view); rounds += 1;
            // What was done has been done once; the view is run again for what came of it.
            let i = &mut self.mem.inp; let busy = first && (i.pressed > 0 || i.released || i.right || i.wheel.is_some() || i.key.is_some() || i.paste.is_some() || i.tab != 0); if i.released { self.mem.held = None; }
            let i = &mut self.mem.inp; *i = Input { mouse: i.mouse, down: i.down, ..Default::default() }; if !(again || busy) || rounds > 6 { break; }
        }
        fonts.deck = deck; self.mem.sweep(); self.out.dirty |= loud || idle || before != self.sign();
    }
    /// Paints it as `think` left it.
    pub fn paint(&mut self, cv: &mut Canvas, look: &Look, window: Rect, area: Rect, view: &mut dyn FnMut(&mut Ui)) {
        self.mem.now = Some(Instant::now()); for l in 0..=self.mem.layers { self.pass(cv, look, window, area, Some(l), view); } self.out.dirty = false;
    }
    /// Is something typed in here?
    pub fn typing(&self) -> bool { self.mem.focus.is_some_and(|f| self.mem.fields.contains_key(&f)) }
    /// A list or a dialog is open, which Escape would close.
    pub fn open(&self) -> bool { self.mem.pop.is_some() || self.mem.layers > 0 }
    fn sign(&self) -> (Option<Id>, CursorIcon, Option<Option<usize>>) { (self.mem.hot, self.out.cursor, self.mem.pop.as_ref().map(|p| p.sel)) }
    fn pass(&mut self, cv: &mut Canvas, look: &Look, window: Rect, area: Rect, painted: Option<usize>, view: &mut dyn FnMut(&mut Ui)) -> bool {
        let m = &mut self.mem; let (layers, title) = (m.layers, self.out.title.take()); let (was, limit) = (cv.clip, cv.clip.cut(&window)); (m.hot, m.order, self.out.cursor, self.out.wake) = (None, vec![], CursorIcon::Default, None); if painted.is_none() { m.seen.clear(); } self.out.title = title;
        let look = Look { t: self.theme.as_ref().unwrap_or(&look.t).clone(), k: look.k }; let bg = look.t.bg; cv.dark = false; let clip = area.cut(&limit);
        let gap = look.z(10.0); let mut ui = Ui { look, cv, mem: m, out: &mut self.out, theme: &mut self.theme, window, flow: Flow { r: area, x: area.x, y: area.y, gap, row: None, wide: 0, low: area.y }, clip, ids: vec![7], uses: HashMap::new(), layer: 0, painted, most: 0, again: false, off: false, last: Last::default(), late: vec![], width: None, entered: false, ground: bg };
        if painted.is_none() { ui.clip = area.cut(&window); } ui.sync(); view(&mut ui); ui.finish(); let (again, most) = (ui.again, ui.most); let late = std::mem::take(&mut ui.late); let look = ui.look.clone();
        cv.clip = if painted == Some(layers) { limit } else { Rect::new(0, 0, 0, 0) }; for l in late { l(&look, cv); } cv.clip = was;
        let m = &mut self.mem; let more = most != m.layers; m.layers = most; if more { m.focus = m.focus.filter(|f| m.order.contains(f)); }
        // Tab goes on to the next that takes keys, and around.
        let t = std::mem::take(&mut m.inp.tab); if t != 0 && !m.order.is_empty() { let n = m.order.len() as i32; let at = m.focus.and_then(|f| m.order.iter().position(|o| *o == f)); let to = at.map_or(if t > 0 { 0 } else { n - 1 }, |a| (a as i32 + t as i32).rem_euclid(n)); m.focus = Some(m.order[to as usize]); m.ring = true; m.caret = m.now; if let Some(f) = m.fields.get_mut(&m.order[to as usize]) { f.all = !f.text.is_empty(); f.cur = f.text.len(); } return true; }
        if m.was_hot != m.hot { m.was_hot = m.hot; m.since = m.now; m.told = None; }
        again || more
    }
}
/// How long the program runs: what goes around goes by this.
pub fn since() -> Duration { static T: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now); T.elapsed() }
impl Memory {
    fn take(&mut self, e: Event, now: Instant) {
        let i = &mut self.inp;
        match e {
            Event::Move(x, y) => { i.moved = true; i.mouse = Some((x, y)); } Event::Leave => { if !i.down { i.mouse = None; } } Event::Active(a) => { self.active = a; self.caret = Some(now); if !a { i.down = false; self.held = None; self.pop = None; } }
            Event::Down(n) => { (i.down, i.pressed) = (true, n.max(1)); self.ring = false; self.caret = Some(now); self.told = self.hot; }
            Event::Up => { i.released = i.down; i.down = false; } Event::Right => i.right = true, Event::Wheel { x, y, fine, end } => i.wheel = Some((x, y, fine, end)), Event::Paste(t) => i.paste = Some(t),
            Event::Key(k, t, m) => { self.caret = Some(now); self.told = self.hot; if k == Key::Named(NamedKey::Tab) && !m.control_key() && !m.alt_key() && self.pop.is_none() { i.tab = if m.shift_key() { -1 } else { 1 }; } else { i.key = Some((k, t, m)); } }
        }
    }
    /// What is no longer shown is forgotten, but for what a page one comes back to should still know.
    fn sweep(&mut self) { let now = self.now; self.glides.retain(|_, g| now.is_some_and(|n| (n - g.at).as_secs_f32() < g.long + 1.0) || g.to != 0.0); if self.fields.len() > 40 { let s = &self.seen; self.fields.retain(|i, _| s.contains(i)); } if self.sizes.len() > 4000 { self.sizes.clear(); } if self.glides.len() > 4000 { self.glides.clear(); } self.toasts.retain(|t| now.is_none_or(|n| n - t.at < TOAST)); }
}

impl<'u, 'c> Ui<'u, 'c> {
    // ---- What every component is made of; a component of one's own can be made of the same.
    pub fn now(&self) -> Instant { self.mem.now.unwrap_or_else(Instant::now) }
    pub fn z(&self, v: f32) -> i32 { self.look.z(v) }
    /// It has to be painted again no later than so long from now.
    pub fn wake(&mut self, after: Duration) { let t = self.now() + after; self.out.wake = Some(self.out.wake.map_or(t, |w| w.min(t))); }
    /// Whether anything here can be seen in this run.
    fn sync(&mut self) { self.cv.clip = if self.painted == Some(self.layer) { self.clip } else { Rect::new(0, 0, 0, 0) }; }
    /// The name of a thing: where in the program it was asked for, the how-manieth from there, and what it is in.
    #[track_caller] pub fn make_id(&mut self) -> Id { let l = Location::caller(); let base = ident((self.ids.last(), l.file(), l.line(), l.column())); let n = self.uses.entry(base).or_insert(0); *n += 1; ident((base, *n)) }
    /// Things made in here are known by `key`: for the rows of a list that can be sorted or lose some.
    pub fn id(&mut self, key: impl Hash, f: impl FnOnce(&mut Self)) { let i = ident((self.ids.last(), "key", key)); self.ids.push(i); f(self); self.ids.pop(); }
    /// How much room is left to the right.
    pub fn room(&self) -> i32 { (self.flow.r.x + self.flow.r.w - self.flow.x).max(0) }
    /// All the room there is below.
    pub fn height(&self) -> i32 { (self.flow.r.y + self.flow.r.h - self.flow.y).max(0) }
    /// A place of this size, after what was put last. In a row it stands in the middle of the row's height.
    pub fn take(&mut self, w: i32, h: i32) -> Rect {
        let f = &mut self.flow;
        let r = if let Some(tall) = &mut f.row { let r = Rect::new(f.x, f.r.y + (*tall - h) / 2, w, h); f.x += w + f.gap; f.low = f.low.max(f.r.y + h); r } else { let r = Rect::new(f.x, f.y, w, h); f.y += h + f.gap; f.low = f.low.max(r.y + h); r };
        f.wide = f.wide.max(r.x + w - f.r.x); r
    }
    /// The width asked for with `wide`, or this.
    fn w(&mut self, natural: i32) -> i32 { self.width.take().unwrap_or(natural) }
    /// The next component is so many points wide.
    pub fn wide(&mut self, points: f32) -> &mut Self { self.width = Some(self.z(points)); self }
    /// The next component takes all the room to the right.
    pub fn fill(&mut self) -> &mut Self { self.width = Some(self.room()); self }
    pub fn over(&self, r: Rect) -> bool { self.mem.pop.is_none() && self.layer == self.mem.layers && !self.off && self.mem.inp.mouse.is_some_and(|(x, y)| r.has(x, y) && self.clip.has(x, y)) }
    /// Everything one can press goes through here. `keys`: Tab stops at it, and Space and Enter press it.
    pub fn touch(&mut self, id: Id, r: Rect, keys: bool) -> Touch { let mut t = self.touch_text(id, r, keys); if t.focus && self.layer == self.mem.layers && self.mem.pop.is_none() && !self.off { if let Some((Key::Named(NamedKey::Enter | NamedKey::Space), ..)) = &self.mem.inp.key { self.mem.inp.key = None; t.clicked = true; } } t }
    /// The same for what one types in: it gets Space and Enter like other keys.
    pub fn touch_text(&mut self, id: Id, r: Rect, keys: bool) -> Touch {
        let on = self.over(r); let m = &mut *self.mem; let free = m.held.is_none() || m.held == Some(id); let hover = on && free; if hover { m.hot = Some(id); } let mut t = Touch { hover, ..Default::default() };
        let here = self.layer == m.layers && m.pop.is_none() && !self.off; if keys && here { m.order.push(id); }
        if hover && m.inp.pressed > 0 { m.held = Some(id); t.pressed = m.inp.pressed; m.clicks = m.inp.pressed; m.focus = if keys { Some(id) } else { None }; m.inp.pressed = 0; }
        t.held = m.held == Some(id); if t.held && m.inp.released && on { t.clicked = true; } if hover && m.inp.right { t.right = true; m.inp.right = false; }
        t.focus = keys && m.focus == Some(id);
        self.last = Last { id, r, hover: on, focus: t.focus, off: self.off, right: t.right }; if t.right { m.told = Some(id); } t
    }
    pub fn state(&mut self, id: Id, t: &Touch) -> State { State { hot: self.glide(id, t.hover, FADE), held: t.held && t.hover, focus: t.focus && self.mem.ring && self.mem.active, off: self.off } }
    /// From 0 to 1 and back in so many seconds, whenever `on` changes.
    pub fn glide(&mut self, id: Id, on: bool, long: f32) -> f32 { self.slide(id, on as u8 as f32, long) }
    /// Follows `to`, softly.
    pub fn slide(&mut self, id: Id, to: f32, long: f32) -> f32 {
        let now = self.now(); let Some(g) = self.mem.glides.get_mut(&id) else { if to != 0.0 { self.mem.glides.insert(id, Glide { from: to, to, at: now, long: 0.0 }); } else { self.mem.glides.insert(id, Glide { from: 0.0, to: 0.0, at: now, long: 0.0 }); } return to };
        let part = |g: &Glide| { let x = if g.long <= 0.0 { 1.0 } else { ((now - g.at).as_secs_f32() / g.long).min(1.0) }; let y = 1.0 - (1.0 - x).powi(3); g.from + (g.to - g.from) * y };
        let v = part(g); if g.to != to { *g = Glide { from: v, to, at: now, long }; } let over = g.long <= 0.0 || (now - g.at).as_secs_f32() >= g.long; let v = if over { g.to } else { part(g) }; if !over { self.wake(Duration::ZERO); } v
    }
    pub fn cursor(&mut self, c: CursorIcon) { self.out.cursor = c; }
    /// The key that was pressed, if nothing else wanted it: for shortcuts. Ask before the fields that would take it.
    pub fn shortcut(&mut self, ctrl: bool, key: &str) -> bool { let hit = matches!(&self.mem.inp.key, Some((Key::Character(c), _, m)) if m.control_key() == ctrl && !m.alt_key() && c.eq_ignore_ascii_case(key)); if hit { self.mem.inp.key = None; } hit }
    pub fn pressed(&mut self, key: NamedKey) -> bool { let hit = self.layer == self.mem.layers && self.mem.pop.is_none() && matches!(&self.mem.inp.key, Some((Key::Named(k), ..)) if *k == key); if hit { self.mem.inp.key = None; } hit }
    /// Paint a part of one's own: pixels in, and whatever `Canvas` can do.
    pub fn canvas(&mut self) -> &mut Canvas<'c> { self.cv }
    pub fn last(&self) -> Last { self.last }
    pub fn set_theme(&mut self, t: Theme) { self.look.t = t.clone(); *self.theme = Some(t); self.again = true; }
    pub fn title(&mut self, t: &str) { self.out.title = Some(t.into()); }
    pub fn quit(&mut self) { self.out.quit = true; }
    /// Everything in here is there, but can't be used.
    pub fn disabled(&mut self, off: bool, f: impl FnOnce(&mut Self)) { let was = self.off; self.off |= off; f(self); self.off = was; }

    // ---- Where things go.
    pub fn space(&mut self, points: f32) { let n = self.z(points); if self.flow.row.is_some() { self.flow.x += n; } else { self.flow.y += n; } }
    /// How far apart things are from here on.
    pub fn gap(&mut self, points: f32) { self.flow.gap = self.z(points); }
    /// A part of the window with its own flow; how much of it was used comes back.
    fn part(&mut self, r: Rect, clip: Rect, f: impl FnOnce(&mut Self)) -> (i32, i32) {
        let new = Flow { r, x: r.x, y: r.y, gap: self.flow.gap, row: None, wide: 0, low: r.y }; let was = std::mem::replace(&mut self.flow, new); let (width, old) = (self.width.take(), self.clip); self.clip = clip.cut(&old); self.sync();
        f(self); let used = (self.flow.wide, self.flow.low - r.y); self.flow = was; self.clip = old; self.width = width; self.sync(); used
    }
    /// How big `id` was when it was last looked at; if it is another size now, everything is placed again.
    fn size(&mut self, id: Id) -> (i32, i32) { self.mem.sizes.get(&id).copied().unwrap_or((0, 0)) }
    fn sized(&mut self, id: Id, s: (i32, i32)) { if self.mem.sizes.insert(id, s) != Some(s) { self.again = true; } }
    /// One beside the other.
    #[track_caller] pub fn row(&mut self, f: impl FnOnce(&mut Self)) { let id = self.make_id(); let h = self.size(id).1; let w = self.room(); let (x, y) = (self.flow.x, self.flow.y); let used = self.part(Rect::new(x, y, w, h), self.clip, |u| { u.flow.row = Some(h); f(u); }); self.sized(id, used); self.take(w, used.1); }
    /// The rest of a row, from its right end.
    #[track_caller] pub fn right(&mut self, f: impl FnOnce(&mut Self)) { let id = self.make_id(); let (w, h) = (self.size(id).0, self.flow.row.unwrap_or(0)); let end = self.flow.r.x + self.flow.r.w; let used = self.part(Rect::new(end - w, self.flow.r.y, w, h), self.clip, |u| { u.flow.row = Some(h); f(u); }); self.sized(id, used); self.flow.low = self.flow.low.max(self.flow.r.y + used.1); self.flow.x = end; }
    /// Side by side, each as wide as its number says next to the others; `f` is asked for each.
    #[track_caller] pub fn columns(&mut self, wide: &[f32], mut f: impl FnMut(&mut Self, usize)) {
        let gap = self.z(16.0); let (x, y, room) = (self.flow.x, self.flow.y, self.room() - gap * (wide.len() as i32 - 1)); let sum: f32 = wide.iter().sum(); let mut at = 0.0; let mut low = 0; let h = self.height(); let base = self.make_id();
        for (i, w) in wide.iter().enumerate() { let a = (room as f32 * at / sum).round() as i32; at += w; let b = (room as f32 * at / sum).round() as i32; self.ids.push(ident((base, i))); let used = self.part(Rect::new(x + a + gap * i as i32, y, b - a, h), self.clip, |u| f(u, i)); self.ids.pop(); low = low.max(used.1); }
        let w = self.room(); self.take(w, low);
    }
    /// The whole height that is left, cut in two: so many points at the left, on the ground of a sidebar, and the rest.
    #[track_caller] pub fn split(&mut self, points: f32, mut f: impl FnMut(&mut Self, usize)) {
        let base = self.make_id(); let (x, y, w, h) = (self.flow.x, self.flow.y, self.room(), self.height()); let a = self.z(points).min(w); let (left, one, side, line) = (Rect::new(x, y, a, h), self.look.one(), self.look.t.sidebar, self.look.t.line_side);
        self.cv.fill(left, side); self.cv.fill(Rect::new(x + a - one, y, one, h), line);
        for i in 0..2 { let r = if i == 0 { Rect { w: a - one, ..left } } else { Rect::new(x + a, y, w - a, h) }; self.ids.push(ident((base, i))); let was = self.ground; if i == 0 { self.ground = side; } self.part(r, r, |u| f(u, i)); self.ground = was; self.ids.pop(); }
        self.take(w, h);
    }
    /// So many points of nothing around.
    pub fn pad(&mut self, points: f32, f: impl FnOnce(&mut Self)) { let n = self.z(points); let r = Rect::new(self.flow.x + n, self.flow.y + n, self.room() - 2 * n, self.height() - 2 * n); let used = self.part(r, self.clip, f); let w = self.room(); self.take(w, used.1 + 2 * n); }
    /// In the middle, no wider than this.
    pub fn centre(&mut self, points: f32, f: impl FnOnce(&mut Self)) { let room = self.room(); let w = self.z(points).min(room); let r = Rect::new(self.flow.x + (room - w) / 2, self.flow.y, w, self.height()); let used = self.part(r, self.clip, f); self.take(room, used.1); }
    /// Things that belong together, on their own ground.
    #[track_caller] pub fn card(&mut self, f: impl FnOnce(&mut Self)) {
        let id = self.make_id(); let room = self.room(); let w = self.w(room); let n = self.z(16.0); let r = Rect::new(self.flow.x, self.flow.y, w, self.size(id).1); self.look.card(self.cv, r); let ground = crate::theme::mix(self.look.t.bg, self.look.t.fg, 0.03); let was = std::mem::replace(&mut self.ground, ground);
        let used = self.part(Rect::new(r.x + n, r.y + n, w - 2 * n, self.height() - 2 * n), self.clip, f); self.ground = was; let h = used.1 + 2 * n; self.sized(id, (w, h)); self.take(w, h);
    }
    /// All the room that is left (or `wide` and so many points high), and what is longer than that is scrolled.
    #[track_caller] pub fn scroll(&mut self, points: Option<f32>, f: impl FnOnce(&mut Self)) { let id = self.make_id(); let (w, h) = (self.room(), points.map_or(self.height(), |p| self.z(p))); let w = self.w(w); self.rolls(id, w, h, |u, r, top| { let edge = u.z(10.0); u.part(Rect { y: r.y - top, w: r.w - edge, ..r }, r, f).1 }); }
    /// Many rows, each so many points high, of which only those one can see are asked for.
    #[track_caller] pub fn rows(&mut self, n: usize, points: f32, h: Option<f32>, mut f: impl FnMut(&mut Self, usize)) {
        let id = self.make_id(); let (w, h, one) = (self.room(), h.map_or(self.height(), |p| self.z(p)), self.z(points).max(1)); let w = self.w(w);
        self.rolls(id, w, h, |u, r, top| { let edge = u.z(10.0); let from = (top / one).max(0) as usize; let to = (((top + r.h) / one + 1).max(0) as usize).min(n); for i in from..to { let at = Rect::new(r.x, r.y - top + i as i32 * one, r.w - edge, one); u.ids.push(ident((id, i))); u.part(at, r, |u| { u.flow.gap = 0; f(u, i); }); u.ids.pop(); } n as i32 * one });
    }
    fn rolls(&mut self, id: Id, w: i32, h: i32, f: impl FnOnce(&mut Self, Rect, i32) -> i32) {
        let r = self.take(w, h); let now = self.now(); let k = self.look.k; let mut s = self.mem.rolls.remove(&id).unwrap_or_default(); s.h = h; let most = (s.tall - h).max(0);
        let mut moving = false; if let Some((from, how)) = &s.how { s.top = from - how.place(now).1.round() as i32; if how.over(now) || s.top <= 0 && how.place(now).1 > 0.0 || s.top >= most && how.place(now).1 < 0.0 { s.how = None; } else { moving = true; } } if let Some(e) = &mut s.even { s.top -= e.step(now).1.round() as i32; if e.over(now) { s.even = None; } else { moving = true; } }
        // The bar: pulled, or pressed beside.
        let len = if most > 0 { (h as f32 * h as f32 / s.tall as f32).max(24.0 * k).min(h as f32) } else { 0.0 }; let lane = Rect::new(r.x + r.w - self.z(10.0), r.y, self.z(10.0), h); let bar = ident((id, "bar"));
        s.top = s.top.clamp(0, most); let thumb = (h as f32 - len) * s.top as f32 / most.max(1) as f32; let mut hot = false; if most > 0 { let t = self.touch(bar, lane, false); hot = t.hover || t.held; let y = self.mem.inp.mouse.map_or(0, |p| p.1) - r.y; if t.pressed > 0 { self.mem.grab = if (y as f32) < thumb || y as f32 > thumb + len { (len / 2.0) as i32 } else { y - thumb as i32 }; } if t.held { s.how = None; s.top = ((y - self.mem.grab) as f32 * most as f32 / (h as f32 - len).max(1.0)).round() as i32; } }
        s.top = s.top.clamp(0, most); let top = s.top; self.mem.rolls.insert(id, s);
        let tall = f(self, r, top); let over = self.over(r); let m = &mut *self.mem; let mut s = m.rolls.remove(&id).unwrap_or_default(); if s.tall != tall { s.tall = tall; self.again = true; } let most = (tall - h).max(0);
        // The innermost one that can still go that way takes the wheel.
        if let (true, Some((_, y, fine, end))) = (over, m.inp.wheel) { if most > 0 && (y > 0.0 && s.top > 0 || y < 0.0 && s.top < most || end) {
            m.inp.wheel = None; let d = (0.0, y as f64);
            if fine { let stopped = match s.how.take() { Some((_, How::Fling(g))) => Some(g), _ => None }; if y != 0.0 { s.fingers.moved(d, now, stopped.as_ref()); s.even.get_or_insert_with(|| Even::new(now)).add(d, now); } if end { if let Some(g) = s.fingers.off(now, (w as f64, h as f64)) { let rest = s.even.take().map_or(0.0, |e| e.rest().1); s.top = (s.top - rest.round() as i32).clamp(0, most); s.how = Some((s.top, How::Fling(g))); } } }
            else { match &mut s.how { Some((_, How::Ease(e))) => e.more(d, now), h => *h = Some((s.top, How::Ease(Ease::new(d, now)))) } } moving = true;
        } }
        if s.top > most { s.top = most; self.again = true; } let ink = self.look.t.fg; if most > 0 { let old = self.cv.held; self.cv.held = if hot { Some((r.x, r.y)) } else { None }; self.cv.bar(r, s.top, most, k, ink); self.cv.held = old; } self.mem.rolls.insert(id, s); if moving { self.wake(Duration::ZERO); }
    }
    /// What is under a title that can be folded away.
    #[track_caller] pub fn fold(&mut self, title: &str, open: bool, f: impl FnOnce(&mut Self)) {
        let id = self.make_id(); let w = self.room(); let r = self.take(w, self.z(28.0)); let t = self.touch(id, r, true); let mut now = *self.mem.folds.get(&id).unwrap_or(&open); if t.clicked { now = !now; self.mem.folds.insert(id, now); }
        let s = self.state(id, &t); let (l, k) = (&self.look, self.look.k); if s.hot > 0.0 { self.cv.round(r, 8.0 * k, l.t.hover, s.hot * 0.6, 4.0); } if s.focus { l.focus_ring(self.cv, r, 8.0); }
        self.cv.icon(r.x as f32 + 12.0 * k, r.y as f32 + r.h as f32 / 2.0, crate::icons::icon(if now { "caret-down" } else { "caret-right" }), 12.0 * k, l.t.muted, false); let x = r.x + l.z(24.0); self.cv.fit(x, r.y + r.h / 2 + l.z(4.6), r.w - l.z(30.0), title, MEDIUM, 13.0 * k, l.t.fg);
        if now { let n = self.z(24.0); let q = Rect::new(self.flow.x + n, self.flow.y, self.room() - n, self.height()); let used = self.part(q, self.clip, f); let w = self.room(); self.take(w, used.1); }
    }
    /// A window in the window, over everything else. Escape, its × and a press beside it set `open` to false.
    #[track_caller] pub fn dialog(&mut self, open: &mut bool, title: &str, points: f32, f: impl FnOnce(&mut Self)) {
        let id = self.make_id(); if !*open { self.mem.glides.remove(&id); return; } let (layer, off, ground) = (self.layer, self.off, self.ground); self.most = self.most.max(layer + 1); self.layer = layer + 1; self.off = false; let old = self.clip; self.clip = self.window; self.sync();
        if !self.mem.glides.contains_key(&id) { let at = self.now(); self.mem.glides.insert(id, Glide { from: 0.0, to: 1.0, at, long: 0.16 }); } let come = self.slide(id, 1.0, 0.16);
        let win = self.window; self.cv.shade(win, 0, 0.45 * come); let n = self.z(20.0); let w = self.z(points).min(win.w - 2 * n); let tall = self.size(id).1.min(win.h - 2 * n); let drop = ((1.0 - come) * 10.0 * self.look.k) as i32; let r = Rect::new(win.x + (win.w - w) / 2, win.y + (win.h - tall) / 2 + drop, w, tall);
        self.look.sheet(self.cv, r, 18.0); self.ground = crate::theme::mix(self.look.t.bg, self.look.t.fg, 0.05); let k = self.look.k; let fg = self.look.t.fg; self.cv.fit(r.x + n, r.y + self.z(31.0), w - 3 * n, title, SEMIBOLD, 15.0 * k, fg);
        let x = Rect::new(r.x + w - self.z(42.0), r.y + self.z(12.0), self.z(28.0), self.z(28.0)); let xi = ident((id, "x")); let t = self.touch(xi, x, false); let s = self.state(xi, &t); self.look.button(self.cv, x, "", "x", crate::look::Tone::Ghost, s); let mut close = t.clicked;
        let head = self.z(50.0); self.ids.push(id); let q = Rect::new(r.x + n, r.y + head, w - 2 * n, win.h - 2 * n - head - n); let used = self.part(q, Rect { x: r.x, y: r.y + head, w, h: r.h - head }, f); self.ids.pop(); self.sized(id, (w, used.1 + head + n));
        if self.layer == self.mem.layers { if self.pressed(NamedKey::Escape) { close = true; } if self.mem.pop.is_none() && self.mem.inp.pressed > 0 && self.mem.inp.mouse.is_some_and(|(a, b)| !r.has(a, b)) { close = true; } self.mem.inp.pressed = 0; } if close { *open = false; self.again = true; }
        self.layer = layer; (self.off, self.ground, self.clip) = (off, ground, old); self.sync();
    }
    /// A few words that come up at the bottom and go again.
    pub fn toast(&mut self, text: &str, bad: bool) { let at = self.now(); self.mem.toasts.push(Toast { text: text.into(), bad, at }); if self.mem.toasts.len() > 4 { self.mem.toasts.remove(0); } }
    /// About what was put last, when the mouse stays on it.
    pub fn tip(&mut self, text: &str) {
        let l = self.last; if !l.hover || self.mem.pop.is_some() || self.mem.held.is_some() || self.mem.was_hot != Some(l.id) || self.mem.told == Some(l.id) { return; } let now = self.now(); let Some(s) = self.mem.since else { return };
        if now - s < TIP { let left = TIP - (now - s); self.wake(left); return; } if self.painted == Some(self.layer) { let text = text.to_owned(); self.late.push(Box::new(move |k, cv| k.tip(cv, l.r, &text))); }
    }
    fn finish(&mut self) {
        self.cv.clip = if self.painted == Some(self.mem.layers) { self.window } else { Rect::new(0, 0, 0, 0) }; let (now, win) = (self.now(), self.window); let mut y = win.y + win.h - self.z(16.0); let mut wake = None;
        for t in self.mem.toasts.iter().rev() {
            let age = now - t.at; if age >= TOAST { continue; } let left = TOAST - age; let (a, b) = ((age.as_secs_f32() / 0.18).min(1.0), (left.as_secs_f32() / 0.18).min(1.0)); let show = a.min(b); wake = Some(if show < 1.0 { Duration::ZERO } else { (left - Duration::from_millis(180)).min(wake.unwrap_or(left)) });
            let (l, k) = (&self.look, self.look.k); let w = (self.cv.width(&t.text, REGULAR, 13.0 * k) + l.z(48.0)).min(win.w - l.z(32.0)); let h = l.z(38.0); y -= (h as f32 * show) as i32; let r = Rect::new(win.x + win.w - w - l.z(16.0), y + ((1.0 - show) * 8.0 * k) as i32, w, h); l.sheet(self.cv, r, 12.0);
            self.cv.icon(r.x as f32 + 19.0 * k, r.y as f32 + h as f32 / 2.0, crate::icons::icon(if t.bad { "warning-circle" } else { "check-circle" }), 15.0 * k, if t.bad { l.t.error } else { l.t.palette[2] }, false); self.cv.fit(r.x + l.z(34.0), r.y + h / 2 + l.z(4.6), w - l.z(46.0), &t.text, REGULAR, 13.0 * k, l.t.fg); y -= l.z(8.0);
        }
        if let Some(w) = wake { self.wake(w); }
        if self.painted.is_none() { // A press on nothing: the keyboard is nowhere, and an open list closes.
            let m = &mut *self.mem; if m.inp.pressed > 0 { if m.pop.take().is_none() { m.focus = None; } } if m.pop.is_none() && matches!(m.inp.key, Some((Key::Named(NamedKey::Escape), ..))) { m.focus = None; }
            if let Some(p) = &m.pop { if !m.seen.contains(&p.id) { m.pop = None; self.again = true; } }
        }
    }

    // ---- Lists that open: `pick` keeps one open for a component, and says what was chosen.
    pub(crate) fn popped(&self, id: Id) -> bool { self.mem.pop.as_ref().is_some_and(|p| p.id == id) }
    pub(crate) fn pop(&mut self, id: Id, at: Rect, sel: Option<usize>) { self.mem.pop = Some(Pop { id, sel, r: Rect::new(0, 0, 0, 0), top: 0, at }); self.mem.inp.pressed = 0; self.again = true; }
    /// `at`: what it belongs to; it is at least as wide. `now`: the one with a check mark.
    pub(crate) fn pick(&mut self, id: Id, at: Option<Rect>, items: &[Item], now: Option<usize>) -> Option<usize> {
        self.mem.seen.push(id); if !self.popped(id) { return None; } let at = at.unwrap_or(self.mem.pop.as_ref()?.at); let l = self.look.clone(); let k = l.k; let (pad, win) = (l.z(4.0), self.window);
        let mut w = at.w; for i in items { let n = self.cv.width(&i.label, REGULAR, 12.5 * k) + l.z(if i.icon.is_empty() && now.is_none() { 28.0 } else { 48.0 }) + if i.keys.is_empty() { 0 } else { (i.keys.chars().count() as f32 * 6.6 * k) as i32 + l.z(18.0) }; w = w.max(n); }
        let (one, line) = (l.z(28.0), l.z(9.0)); let mut ys = vec![0]; for i in items { ys.push(ys[ys.len() - 1] + if i.line { line } else { one }); } let all = ys[items.len()]; let below = win.y + win.h - (at.y + at.h) - l.z(12.0); let above = at.y - win.y - l.z(12.0); let up = all + 2 * pad > below && above > below; let h = (all + 2 * pad).min(if up { above } else { below }).max(one);
        let r = Rect::new(at.x.min(win.x + win.w - w - l.z(4.0)).max(win.x), if up { at.y - h - l.z(4.0) } else { at.y + at.h + l.z(4.0) }, w, h); let most = all + 2 * pad - h; let can = |i: usize| !items[i].line && !items[i].off;
        let p = self.mem.pop.as_mut()?; p.r = r; let inp = &mut self.mem.inp; let mut chosen = None; let mut shut = false;
        if let Some((_, y, ..)) = inp.wheel.take() { p.top = (p.top - y as i32).clamp(0, most.max(0)); }
        if let Some((x, y)) = inp.mouse { if r.has(x, y) { self.out.cursor = CursorIcon::Default; let on = ys.windows(2).position(|v| (v[0]..v[1]).contains(&(y - r.y - pad + p.top))).filter(|i| can(*i)); if inp.pressed > 0 || inp.moved { p.sel = on; } if let Some(o) = on { self.mem.hot = Some(ident((id, Some(o)))); } if inp.released && on.is_some() { chosen = on; } inp.pressed = 0; } }
        if let Some((key, text, _)) = inp.key.take() {
            let n = items.len() as i32; let go = |sel: &mut Option<usize>, d: i32, from: i32| { let mut i = from; for _ in 0..n { i = (i + d).rem_euclid(n); if can(i as usize) { *sel = Some(i as usize); break; } } };
            match key { Key::Named(NamedKey::ArrowDown) => { let f = p.sel.map_or(-1, |s| s as i32); go(&mut p.sel, 1, f) } Key::Named(NamedKey::ArrowUp) => { let f = p.sel.map_or(0, |s| s as i32); go(&mut p.sel, -1, f) } Key::Named(NamedKey::Home) => go(&mut p.sel, 1, -1), Key::Named(NamedKey::End) => go(&mut p.sel, -1, 0), Key::Named(NamedKey::Escape | NamedKey::Tab) => shut = true, Key::Named(NamedKey::Enter | NamedKey::Space) => { chosen = p.sel; shut = true; }
                _ => if let Some(c) = text.and_then(|t| t.chars().next()).filter(|c| !c.is_control()) { let from = p.sel.map_or(0, |s| s + 1); let c = c.to_lowercase().next(); if let Some(i) = (0..items.len()).map(|i| (from + i) % items.len()).find(|i| can(*i) && items[*i].label.chars().next().and_then(|x| x.to_lowercase().next()) == c) { p.sel = Some(i); } } }
            if let Some(s) = p.sel { let (a, b) = (ys[s], ys[s + 1] + 2 * pad); p.top = p.top.min(a).max(b - h).clamp(0, most.max(0)); }
        }
        let (sel, top) = (p.sel, p.top); if self.painted == Some(self.mem.layers) { let items = items.to_vec(); self.late.push(Box::new(move |l, cv| {
            l.sheet(cv, r, 14.0); let was = cv.clip; cv.clip = r.inset(l.one()).cut(&was); for (i, it) in items.iter().enumerate() { let y = r.y + pad + ys[i] - top; if y > r.y + r.h || y + one < r.y { continue; } if it.line { cv.fill(Rect::new(r.x + l.z(10.0), y + l.z(4.0), r.w - l.z(20.0), l.one()), l.t.border); continue; }
                let icon = if now.is_some() { if now == Some(i) { "check" } else { "" } } else { &it.icon }; let q = Rect::new(r.x + pad, y, r.w - 2 * pad, one); let label = &it.label; if now.is_some() && icon.is_empty() { l.menu_row(cv, q, " ", label, &it.keys, sel == Some(i), it.bad, it.off); } else { l.menu_row(cv, q, icon, label, &it.keys, sel == Some(i), it.bad, it.off); } } cv.bar(r.inset(l.z(2.0)), top, most, l.k, l.t.fg); cv.clip = was;
        })); }
        if chosen.is_some() || shut { self.mem.pop = None; self.mem.held = None; self.again = true; } chosen
    }
    /// What the right button brings up on what was put last.
    pub fn context(&mut self, items: &[Item]) -> Option<usize> { let l = self.last; let id = ident((l.id, "menu")); if l.right { let (x, y) = self.mem.inp.mouse?; self.pop(id, Rect::new(x, y, 0, 0), None); } self.pick(id, None, items, None) }

    // ---- For the components that take text.
    pub(crate) fn field(&mut self, id: Id, text: &str) -> Field { self.mem.seen.push(id); let f = self.mem.fields.remove(&id).unwrap_or_else(|| Field::new(text, false)); if f.text == text { f } else { Field::new(text, false) } }
    pub(crate) fn keep_field(&mut self, id: Id, f: Field) { self.mem.fields.insert(id, f); }
    pub(crate) fn key(&mut self) -> Option<(Key, Option<String>, ModifiersState)> { self.mem.inp.key.take() }
    pub(crate) fn unkey(&mut self, k: (Key, Option<String>, ModifiersState)) { self.mem.inp.key = Some(k); }
    pub(crate) fn pasted(&mut self) -> Option<String> { self.mem.inp.paste.take() }
    pub(crate) fn mouse(&self) -> (i32, i32) { self.mem.inp.mouse.unwrap_or((-1, -1)) }
    pub(crate) fn here(&self) -> bool { self.layer == self.mem.layers && self.mem.pop.is_none() && self.mem.active && !self.off }
    /// Whether the caret shows now; it asks to be painted when that changes.
    pub(crate) fn caret(&mut self) -> bool { let age = self.now() - self.mem.caret.unwrap_or(self.now()); let n = age.as_millis() / BLINK.as_millis(); let left = BLINK * (n as u32 + 1) - age; self.wake(left); n % 2 == 0 }
    /// This run takes in what happened, and paints nothing.
    pub(crate) fn taking(&self) -> bool { self.painted.is_none() }
    /// The mouse moves with the button down after a single press.
    pub(crate) fn dragging(&self) -> bool { self.mem.inp.down && self.mem.inp.moved && self.mem.clicks == 1 }
    pub(crate) fn wheel(&mut self) -> Option<f32> { self.mem.inp.wheel.take().map(|w| w.1) }
    pub(crate) fn unwheel(&mut self, y: f32) { self.mem.inp.wheel = Some((0.0, y, false, false)); }
    pub fn is_off(&self) -> bool { self.off }
    pub(crate) fn enter(&mut self, on: bool) { self.entered = on; }
    /// Enter was pressed in the field that was put last.
    pub fn entered(&self) -> bool { self.entered }
    pub fn focus(&mut self, id: Id) { self.mem.focus = Some(id); self.mem.caret = self.mem.now; }
    pub(crate) fn natural(&mut self, w: i32) -> i32 { self.w(w) }
    pub(crate) fn in_row(&self) -> bool { self.flow.row.is_some() }
    pub(crate) fn ground(&self) -> Rgb { self.ground }
}
#[derive(Clone, Copy, Default, Debug)] pub struct Touch { pub hover: bool, pub held: bool, /** The button went down on it: 1, or 2 and 3 for a double and a triple click. */ pub pressed: u8, pub clicked: bool, pub right: bool, pub focus: bool }

/// A line of a menu.
#[derive(Clone, Default, Debug)] pub struct Item { pub label: String, pub icon: String, pub keys: String, pub bad: bool, pub off: bool, pub line: bool }
impl Item {
    pub fn new(label: &str) -> Item { Item { label: label.into(), ..Default::default() } }
    /// A line between two groups.
    pub fn line() -> Item { Item { line: true, ..Default::default() } }
    pub fn icon(mut self, name: &str) -> Item { self.icon = name.into(); self }
    /// The shortcut that does the same.
    pub fn keys(mut self, k: &str) -> Item { self.keys = k.into(); self }
    /// It takes something away.
    pub fn danger(mut self) -> Item { self.bad = true; self }
    pub fn off(mut self, off: bool) -> Item { self.off = off; self }
}
