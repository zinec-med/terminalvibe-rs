//! Menus: what the right button and the "more" buttons open. An item may open a second menu beside it.
use crate::app::{Act, App, Hit, CHECK, SEARCH};
use crate::font::REGULAR;
use crate::paint::{Canvas, Rect};
use crate::theme::{mix, Rgb};
use crate::view::mono;
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

#[derive(Default)]
pub struct Item { /** Shown beside it when the mouse rests there. */ pub tip: String, pub icon: u32, pub label: std::borrow::Cow<'static, str>, pub keys: String, pub act: Act, pub danger: bool, pub sep: bool, pub sub: Vec<Item>, pub tint: Option<Rgb>, pub logo: Option<(String, Rgb)>,
    /// It is what is chosen now: nothing to do.
    pub on: bool, pub off: bool,
    /// On or off, and the menu stays. `picked`: the one that counts now. Its own picture.
    pub check: Option<bool>, pub picked: bool, pub aside: Option<(&'static str, Act)>, pub pic: Option<serde_json::Value> }
/// `right`: `at` is its right edge. `open`: the item whose own menu shows.
#[derive(Default)] pub struct Menu { pub at: (i32, i32), pub right: bool, pub up: bool, pub items: Vec<Item>, pub sel: Option<usize>, pub open: Option<usize>,
    /// What is written over the items, to find one, and what it says while empty.
    pub find: Option<(crate::app::Field, &'static str)>,
    /// The last ones stay under the others, which move when there are too many. What it says when nothing is found.
    /** One of them is chosen now: it stays lit, and can be chosen again. */ pub pick: bool, /** The chat and its button that opened it, which stays lit. */ pub chip: Option<(String, &'static str)>,
    pub tail: usize, pub none: &'static str, pub top: i32, pub by_key: bool }
/// Blocks crossed out: a chat that answers in plain text.
pub const SLASHED: u32 = u32::MAX;
pub fn slashed(cv: &mut Canvas, x: f32, y: f32, size: f32, c: u32, ground: u32) { cv.icon(x, y, crate::icons::icon("squares-four"), size, c, false); let (d, w) = (size * 0.442, size / 14.0); for (w, c) in [(3.5 * w, ground), (1.5 * w, c)] { cv.stroke((x - d, y + d), (x + d, y - d), w, c); } }
/// Items of the second menu count on from here.
const SUB: usize = 1000;
/// What an item offers beside itself.
const ASIDE: usize = 2000;
impl Item {
    pub fn new(icon: u32, label: impl Into<std::borrow::Cow<'static, str>>, act: Act) -> Item { Item { icon, label: label.into(), act, ..Default::default() } }
    pub fn bad(self) -> Item { Item { danger: true, sep: true, ..self } }
    pub fn red(self) -> Item { Item { danger: true, ..self } }
}
impl Menu {
    pub fn new(at: (i32, i32), items: Vec<Item>) -> Menu { Menu { at, items, ..Default::default() } }
    pub fn item(&self, n: usize) -> Option<&Item> { if n < SUB { self.items.get(n) } else { self.items.get(self.open?)?.sub.get(n - SUB) } }
    /// Another menu for an item, whether it is open or not.
    pub fn other(&mut self, at: usize, l: Vec<Item>) { if self.open == Some(at) && self.sel.is_some_and(|s| s >= SUB + l.len()) { self.sel = Some(at); } self.items[at].sub = l; }
    fn stays(&self, n: usize) -> bool { n + self.tail >= self.items.len() }
    fn shows(&self, i: &Item) -> bool { self.find.as_ref().is_none_or(|f| i.label.to_lowercase().contains(f.0.text.trim().to_lowercase().as_str())) }
    fn take(mut self, n: usize) -> Option<Act> { let mut l = if n < SUB { self.items } else { std::mem::take(&mut self.items.get_mut(self.open?)?.sub) }; let n = n % SUB; if n < l.len() { Some(l.swap_remove(n).act) } else { None } }
    pub fn over(&mut self, n: usize) { let n = if n >= ASIDE { n - ASIDE } else { n }; self.sel = Some(n); if n < SUB { self.open = self.items.get(n).filter(|i| !i.sub.is_empty() && !i.off).map(|_| n); } }
}
impl App {
    /// Whether a menu is open that this button of a chat opened.
    pub fn lit_chip(&self, id: &str, b: &str) -> bool { self.menu.as_ref().is_some_and(|m| m.chip.as_ref().is_some_and(|c| c.0 == id && c.1 == b)) }
    pub fn menu_off(&self, n: usize) -> bool { self.menu.as_ref().is_some_and(|m| m.item(n).is_some_and(|i| i.on && !m.pick || i.off)) }
    pub fn open_items(&mut self, m: Menu) { self.untip(); let m = if m.pick { Menu { sel: m.items.iter().position(|i| i.on), ..m } } else { m }; self.menu = (!m.items.is_empty()).then_some(m); self.all = true; }
    pub fn menu_wheel(&mut self, by: i32) { if let Some(m) = &mut self.menu { m.top -= by; m.sel = None; self.all = true; } }
    pub fn menu_click(&mut self, n: usize) {
        self.untip();
        if n >= ASIDE { if let Some(a) = self.menu.take().and_then(|mut m| m.items.get_mut(n - ASIDE)?.aside.take()) { self.act(a.1, false); } self.all = true; return; }
        let Some(m) = &mut self.menu else { return };
        let Some(i) = m.item(n) else { return };
        if i.on && !m.pick || i.off { return; }
        if let (Some(c), act) = (i.check, i.act.clone()) { if let Some(i) = m.items.get_mut(n) { i.check = Some(!c); } self.act(act, false); self.all = true; return; }
        if !i.sub.is_empty() { m.over(n); self.all = true; return; }
        if let Some(a) = self.menu.take().and_then(|m| m.take(n)) { self.act(a, false); }
        self.all = true;
    }
    pub fn menu_key(&mut self, e: &KeyEvent) {
        let Some(m) = &mut self.menu else { return };
        m.by_key = true; if let (Some(f), false) = (&mut m.find, matches!(e.logical_key, Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp | NamedKey::Enter | NamedKey::Escape))) { let was = f.0.text.clone(); f.0.key(e, self.mods); if was != f.0.text { m.sel = (0..m.items.len() - m.tail).find(|i| m.shows(&m.items[*i])); } self.all = true; return; }
        let Key::Named(k) = &e.logical_key else { return };
        let inner = m.sel.is_some_and(|s| s >= SUB);
        let base = if inner { SUB } else { 0 };
        let l: Vec<usize> = (0..if inner { m.open.and_then(|o| m.items.get(o)).map_or(0, |i| i.sub.len()) } else { m.items.len() }).map(|n| n + base).filter(|n| m.item(*n).is_some_and(|i| !i.off && (inner || m.stays(*n) || m.shows(i)))).collect();
        let step = |by: usize, first: usize| m.sel.and_then(|s| l.iter().position(|x| *x == s)).map_or(l.get(first).copied(), |i| l.get((i + by) % l.len()).copied());
        match k {
            NamedKey::ArrowDown => m.sel = step(1, 0), NamedKey::ArrowUp => m.sel = step(l.len().max(1) - 1, l.len().max(1) - 1),
            NamedKey::ArrowRight => if let Some(s) = m.sel.filter(|s| !inner && m.items.get(*s).is_some_and(|i| !i.sub.is_empty())) { m.open = Some(s); m.sel = Some(SUB); },
            NamedKey::ArrowLeft => if inner { m.sel = m.open.take(); },
            NamedKey::Enter | NamedKey::Space => if let Some(s) = m.sel { if !inner && m.items.get(s).is_some_and(|i| !i.sub.is_empty()) { m.open = Some(s); m.sel = Some(SUB); } else { return self.menu_click(s); } },
            NamedKey::Escape => self.menu = None, _ => return,
        }
        self.all = true;
    }
}
fn row(i: &Item, k: f32) -> i32 { (28.0 * k).round() as i32 + if i.sep { (9.0 * k).round() as i32 } else { 0 } }
impl Menu {
    fn rows(&self, k: f32) -> i32 { let n: i32 = self.items[..self.items.len() - self.tail].iter().filter(|i| self.shows(i)).map(|i| row(i, k)).sum(); if n == 0 && !self.none.is_empty() { (50.0 * k) as i32 } else { n } }
    /// How tall it is, in a window that has `room`: all of it, the part that moves, and what stays under that.
    fn tall(&self, k: f32, room: i32) -> (i32, i32, i32) {
        let z = |v: f32| (v * k).round() as i32; let edge = z(8.0) + 2 * z(1.0).max(1) + if self.find.is_some() { z(39.0) } else { 0 }; let tail: i32 = self.items[self.items.len() - self.tail..].iter().map(|i| row(i, k)).sum(); let most = (room - edge - tail).max(z(28.0)); let body = self.rows(k).min(if self.find.is_some() { most.min(z(288.0)) } else { most }); (edge + body + tail, body, tail)
    }
    fn over_by(&self, k: f32, body: i32) -> i32 { (self.rows(k) - body).max(0) }
}
fn wide(a: &App, cv: &mut Canvas, l: &[Item], pick: bool) -> (i32, i32) {
    let k = a.scale; let z = |v: f32| (v * k).round() as i32; let one = z(1.0).max(1);
    let (mut w, mut h) = (0, z(8.0) + 2 * one);
    for i in l { let more = if !i.sub.is_empty() || i.on && pick { z(26.0) } else if i.on || i.check.is_some() { z(34.0) } else if i.keys.is_empty() { 0 } else { (i.keys.chars().count() as f32 * 6.6 * k) as i32 + z(20.0) }; w = w.max(cv.width(&i.label, REGULAR, 12.5 * k) + more + z(16.0 + 22.0 + 10.0)); h += z(28.0) + if i.sep { z(9.0) } else { 0 }; }
    (w, h)
}
fn list(a: &mut App, cv: &mut Canvas, hits: &mut Vec<(Rect, Hit)>, r: Rect, l: &[Item], base: usize, m: &Menu) -> i32 {
    let (t, k) = (&a.theme.clone(), a.scale); let z = |v: f32| (v * k).round() as i32; let one = z(1.0).max(1);
    hits.push((r, Hit::Inside));
    let ground = mix(t.bg, t.fg, 0.05);
    cv.shadow(r, 10.0 * k, 24.0 * k, z(8.0), 0.33); cv.round(r, 10.0 * k, ground, 1.0, 4.0); cv.frame(r, 10.0 * k, k, t.border);
    let (mut y, mut at) = (r.y + z(4.0) + one, 0);
    if let (Some((f, hold)), 0) = (&m.find, base) { let b = r.y + one + z(24.6); cv.icon(r.x as f32 + 20.0 * k, r.y as f32 + 21.5 * k, SEARCH, 14.0 * k, t.muted, false); if f.text.is_empty() { cv.text(r.x + z(35.0), b, hold, REGULAR, 12.5 * k, t.dim); } crate::view::field(cv, f, r.x + z(35.0), b, r.w - z(45.0), 12.5 * k, t, k); cv.fill(Rect::new(r.x + z(4.0), r.y + z(38.0), r.w - z(8.0), one), t.line); y = r.y + z(43.0); }
    let was = cv.clip; let (_, body, tail) = m.tall(k, r.h); let list = Rect::new(r.x, y, r.w, body); let over = m.over_by(k, body); if base == 0 && l.len() > m.tail { cv.clip = list.cut(&was); y -= m.top; if !m.none.is_empty() && !l[..l.len() - m.tail].iter().any(|i| m.shows(i)) { let n = cv.width(m.none, REGULAR, 12.0 * k); cv.text(r.x + (r.w - n) / 2, y + z(29.0), m.none, REGULAR, 12.0 * k, t.muted); } }
    for (n, i) in l.iter().enumerate() {
        if base == 0 && m.tail > 0 && n + m.tail == l.len() { cv.clip = was; y = list.y + body; }
        if base == 0 && !m.stays(n) && !m.shows(i) { continue; } let _ = tail;
        if i.sep && n > 0 { cv.fill(Rect::new(r.x + one, y + z(4.0), r.w - 2 * one, one), t.line); y += z(9.0); }
        let b = Rect::new(r.x + z(4.0) + one, y, r.w - z(8.0) - 2 * one, z(28.0));
        let lit = if m.pick { i.on || m.sel == Some(n) } else { !i.on && !i.off && (m.sel == Some(n + base) || base == 0 && m.open == Some(n) || i.picked) }; let red = !m.pick && lit && i.danger || i.keys == "Risk";
        if lit { cv.round(b, 10.0 * k, if i.danger && !m.pick { mix(ground, t.error, 0.14) } else { t.hover }, 1.0, 4.0); }
        let c = if red { t.error } else if i.off { t.dim } else if i.on && !m.pick { t.muted } else { t.fg }; let faint = if m.pick { t.muted } else { mix(ground, t.muted, 0.7) };
        let pic = i.pic.as_ref().is_some_and(|v| { let n = z(14.0); let q = Rect::new(b.x + z(8.0), b.y + z(7.0), n, n); a.pics.get(v, n, n).map(|p| cv.picture(q, p, 3.0 * k, 4.0, 1.0)).is_some() });
        if i.icon == SLASHED { slashed(cv, b.x as f32 + 15.0 * k, b.y as f32 + 14.0 * k, 14.0 * k, faint, if lit { t.hover } else { ground }); }
        else if i.icon != 0 && !pic && !i.logo.as_ref().is_some_and(|l| a.logos.get(&l.0, z(14.0)).is_some()) { cv.icon(b.x as f32 + 15.0 * k, b.y as f32 + 14.0 * k, i.icon, 14.0 * k, i.tint.unwrap_or(if red { t.error } else if lit && !m.pick { t.fg } else { faint }), false); }
        if i.picked { let q = Rect::new(b.x + z(15.0), b.y + z(12.0), z(11.0), z(11.0)); cv.round(q, 5.5 * k, if lit { t.hover } else { ground }, 1.0, 2.0); cv.icon(q.x as f32 + 5.5 * k, q.y as f32 + 5.5 * k, crate::icons::icon("check-circle"), 10.0 * k, t.accent, false); }
        if let Some((n, c)) = &i.logo { let _ = c; a.logos.get(n, z(14.0)).map(|l| cv.logo(b.x + z(8.0), b.y + z(7.0), z(14.0), l, *c)); }
        cv.fit(b.x + z(30.0), b.y + z(18.4), b.w - z(38.0), &i.label, REGULAR, 12.5 * k, c);
        let mark = if !i.sub.is_empty() { crate::icons::icon("caret-right") } else if i.on && !m.pick || i.check == Some(true) { CHECK } else { 0 };
        if let (Some((l, _)), true) = (&i.aside, lit) { let w = cv.width(l, crate::font::SEMIBOLD, 11.0 * k) + z(10.0); let q = Rect::new(b.x + b.w - z(6.0) - w, b.y + z(5.0), w, z(18.0)); let on = a.hover == Hit::Item(n + ASIDE); cv.fill(Rect::new(q.x - z(6.0), b.y + z(2.0), w + z(6.0), b.h - z(4.0)), t.hover); cv.round(q, 6.0 * k, if on { mix(t.accent, 0xffffff, 0.15) } else { t.accent }, 1.0, 4.0); cv.text(q.x + z(5.0), q.y + z(12.8), l, crate::font::SEMIBOLD, 11.0 * k, 0x0d1017); }
        if mark != 0 { cv.icon((b.x + b.w) as f32 - 15.0 * k, b.y as f32 + 14.0 * k, mark, if i.sub.is_empty() { 14.0 } else { 11.0 } * k, if i.sub.is_empty() { t.dim } else if lit { t.fg } else { faint }, false); }
        else if !i.keys.is_empty() { let kw = (i.keys.chars().count() as f32 * 6.6 * k).round() as i32; mono(cv, b.x + b.w - z(8.0) - kw, b.y + z(18.0), kw + z(4.0), &i.keys, 11.0 * k, t.dim); }
        if base == 0 && m.open == Some(n) { at = b.y; }
        hits.push((b.cut(&cv.clip), Hit::Item(n + base))); if let (Some((l, _)), true) = (&i.aside, lit) { let w = cv.width(l, crate::font::SEMIBOLD, 11.0 * k) + z(10.0); hits.push((Rect::new(b.x + b.w - z(6.0) - w, b.y + z(5.0), w, z(18.0)).cut(&cv.clip), Hit::Item(n + ASIDE))); } y += z(28.0);
    }
    cv.clip = was; if base == 0 { cv.bar(list, m.top, over, k, t.fg); }
    at
}
pub fn paint(a: &mut App, cv: &mut Canvas) {
    let Some(mut m) = a.menu.take() else { return };
    let (k, (w, h)) = (a.scale, a.size); let z = |v: f32| (v * k).round() as i32;
    let mut hits = vec![(Rect::new(0, 0, w, h), Hit::Outside)];
    let (mw, mh) = wide(a, cv, &m.items, m.pick); let mw = if m.find.is_some() { mw.max(z(232.0)) } else if m.pick { mw.clamp(z(180.0), z(360.0)) } else { mw.max(z(200.0)) }; let _ = mh; let (mh, body, _) = m.tall(k, h - z(8.0)); let over = m.over_by(k, body); if std::mem::take(&mut m.by_key) { if let Some(s) = m.sel.filter(|s| *s < m.items.len() - m.tail) { let top: i32 = m.items[..s].iter().filter(|i| m.shows(i)).map(|i| row(i, k)).sum(); m.top = m.top.clamp((top + row(&m.items[s], k) - body).max(0), top); } } m.top = m.top.clamp(0, over);
    let x = if m.right { m.at.0 - mw } else { m.at.0 };
    let r = Rect::new(x.min(w - mw - z(4.0)).max(0), (if m.up { m.at.1 - mh } else { m.at.1 }).min(h - mh - z(4.0)).max(0), mw, mh);
    let y = list(a, cv, &mut hits, r, &m.items, 0, &m);
    if let Some(i) = m.open.and_then(|o| m.items.get(o)) {
        let (sw, sh) = wide(a, cv, &i.sub, false); let sw = sw.max(z(200.0)).min(z(280.0));
        let x = r.x + r.w - z(3.0); let x = if x + sw > w { (r.x - sw + z(3.0)).max(0) } else { x };
        let s = Rect::new(x, (y - z(5.0)).min(h - sh - z(4.0)).max(0), sw, sh);
        list(a, cv, &mut hits, s, &i.sub, SUB, &m);
    }
    a.hits.append(&mut hits); a.menu = Some(m);
}
