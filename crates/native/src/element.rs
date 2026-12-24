//! An element picked in a web page: the window that asks what should change about it, its chip in a chat, and the card over that.
use crate::app::{paste, set_clip, App, Hit};
use crate::edit::{Asks, Edit};
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::panel::Ui;
use crate::pics::Pic;
use crate::sheet::{Pen, Sheet};
use crate::theme::mix;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
pub fn tag(e: &Value) -> String { let t: String = st(e, "html").strip_prefix('<').unwrap_or("").chars().take_while(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect(); if t.is_empty() { "element".into() } else { t } }
/// The element as an agent gets it.
fn words(e: &Value) -> String { let mut l = vec![format!("Element on {}", st(e, "url")), format!("Selector: {}", st(e, "selector"))]; if !st(e, "text").is_empty() { l.push(format!("Text: \"{}\"", st(e, "text"))); } l.push(format!("```html\n{}\n```", st(e, "html"))); l.join("\n\n") }
/// With what should change before it.
pub fn told(e: &Value) -> String { let ask = st(e, "ask").trim(); if ask.is_empty() { words(e) } else { format!("{ask}\n\n{}", words(e)) } }
/// The last one that was copied: pasted into a chat, it becomes a chip.
static LAST: std::sync::Mutex<Option<(String, Value)>> = std::sync::Mutex::new(None);
/// A chip for it, with a number that is free.
fn chip(e: &Value, files: &[Value], text: &str) -> (Value, String) {
    let n = files.iter().filter_map(|f| st(f, "mention").strip_prefix("[Element ")).chain(text.split("[Element ").skip(1)).filter_map(|t| t.split(']').next()?.parse::<u32>().ok()).max().unwrap_or(0) + 1; let m = format!("[Element {n}]");
    let ask = st(e, "ask").split_whitespace().collect::<Vec<_>>().join(" "); let name = if ask.is_empty() { format!("<{}> {}", tag(e), [st(e, "text"), st(e, "selector")].into_iter().find(|t| !t.is_empty()).unwrap_or("")) } else { ask }; let name = if name.chars().count() > 40 { name.chars().take(39).chain(['…']).collect() } else { name };
    (json!({ "at": true, "element": { "url": e["url"], "selector": e["selector"], "text": e["text"], "html": e["html"], "ask": st(e, "ask"), "shot": e["shot"] }, "mention": m, "name": name }), m)
}
/// The end of a long word, after "…".
fn tail(cv: &mut Canvas, t: &str, w: i32, size: f32) -> String { let _ = &cv; let fits = (w as f32 / (0.6 * size)).floor() as usize; let n = t.chars().count(); if n <= fits { t.into() } else { std::iter::once('…').chain(t.chars().skip(n + 1 - fits.max(1))).collect() } }
/// It fills its place, what is too much of it cut off.
fn cover(p: &Pic, w: i32, h: i32) -> Pic { p.sized(w, h, false) }

impl App {
    pub fn picked(&mut self, page: &str, v: &Value) {
        let chat = self.host_of(page).filter(|h| self.is_chat(h)); self.caret(); self.open_sheet(Box::new(Pick { chat, page: page.into(), el: v.clone(), edit: Edit::default(), pic: None, small: None, at: Some(Instant::now() + Duration::from_millis(90)), room: Rect::default(), k: 1.0 }));
    }
    pub fn add_element(&mut self, id: &str, e: &Value) {
        self.go_to(id); let Some(c) = self.chats.get_mut(id) else { return }; let (f, m) = chip(e, &c.files, &c.edit.text); let t = c.edit.text.trim_end(); let t = if t.is_empty() { format!("{m} ") } else { format!("{t} {m} ") }; c.files.push(f); c.edit.set(&t); c.chips(); c.news = true; self.keep_draft(id); self.redraw_chat(id); self.caret();
    }
    /// What is pasted is the last copied element: its chip goes in instead.
    pub fn element_pasted(&mut self, id: &str, t: &str) -> bool {
        let Some((_, e)) = LAST.lock().unwrap().clone().filter(|l| l.0.trim() == t.replace("\r\n", "\n").trim()) else { return false }; let Some(c) = self.chats.get_mut(id) else { return false };
        let (f, m) = chip(&e, &c.files, &c.edit.text); let cur = c.edit.sel(); let gap = if cur.start > 0 && !c.edit.text[..cur.start].ends_with(char::is_whitespace) { " " } else { "" }; c.files.push(f); c.edit.put(&format!("{gap}{m} ")); c.chips(); c.news = true; self.keep_draft(id); self.redraw_chat(id); self.caret(); true
    }
    pub fn element_card(&mut self, id: &str, e: &Value) { let (x, y) = self.pointer(); let at = self.name_at(id).unwrap_or(Rect::new(x, y, 0, 0)); self.open_sheet(Box::new(Card { chat: id.into(), el: e.clone(), at, pics: Default::default(), ring: false })); }
}

const CLOSE: u32 = 1; const SHOT: u32 = 2; const TEXT: u32 = 3; const COPY: u32 = 4; const ADD: u32 = 5; const VIEW: u32 = 6;
struct Pick { chat: Option<String>, page: String, el: Value, edit: Edit, pic: Option<Pic>, small: Option<Pic>, at: Option<Instant>, room: Rect, k: f32 }
impl Pick {
    /// What the page shows of it, now that the frame around it is gone.
    fn shoot(&mut self, a: &App) {
        let n = |k: &str| self.el["rect"][k].as_f64().unwrap_or(0.0); let Some(p) = a.web.pages.get(&self.page).and_then(|p| p.pic.as_ref()) else { return }; let wide = n("of"); if wide <= 0.0 { return; } let k = p.w as f64 / wide; let r = Rect::new((n("x") * k) as i32, (n("y") * k) as i32, (n("width") * k).ceil() as i32, (n("height") * k).ceil() as i32).cut(&Rect::new(0, 0, p.w, p.h)); if r.w < 1 || r.h < 1 { return; }
        let mut px = vec![0u32; (r.w * r.h) as usize]; p.draw(&mut px, r.w, -r.x, -r.y, Rect::new(0, 0, r.w, r.h)); let pic = Pic { w: r.w, h: r.h, px: px.iter().flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8, 255]).collect() }; let pic = if pic.w > 640 { pic.sized(640, (pic.h * 640 / pic.w).max(1), false) } else { pic };
        let mut b = std::io::Cursor::new(vec![]); let rgb: Vec<u8> = pic.px.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect(); let jpeg = image::RgbImage::from_raw(pic.w as u32, pic.h as u32, rgb).is_some_and(|i| i.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut b, 85)).is_ok());
        if jpeg { self.el["shot"] = json!(format!("data:image/jpeg;base64,{}", tv_core::util::b64(b.get_ref()))); self.pic = Some(pic); }
    }
    fn done(&mut self) -> Value { self.el["ask"] = json!(self.edit.text.trim()); self.el.clone() }
    fn copy(&mut self, a: &mut App) { let e = self.done(); let t = told(&e); set_clip(t.clone(), false); *LAST.lock().unwrap() = Some((t, e)); a.say("Copied: paste it into an agent or the chat"); }
    fn add(&mut self, a: &mut App) { match self.chat.clone().filter(|c| a.chats.contains_key(c)) { Some(c) => { let e = self.done(); a.add_element(&c, &e); } None => self.copy(a) } }
    fn spot(&self, a: &mut App) -> usize { let (x, y) = a.pointer(); self.edit.hit(&mut a.fonts, (x - self.room.x) as f32, ((y - self.room.y + self.edit.top) as f32 / (20.0 * self.k)).floor() as i32) }
}
impl Sheet for Pick {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let one = p.one(); self.k = k; let u = Ui { t: t.clone(), k, host: String::new(), keys: false };
        let w = z(520.0).min(a.size.0 - z(48.0)); let iw = w - 2 * (z(20.0) + one) - z(24.0) - 2 * one; self.edit.lay(cv.fonts, iw as f32, 13.0 * k); let all = (self.edit.lines.len().max(1) as f32 * 20.0 * k).ceil() as i32; let th = all.clamp(z(60.0), z(240.0));
        let h = th + z(214.0); let r = p.page(a, cv, 520.0, h as f32 / k, 24.0); let g = t.surface; cv.round(r, 19.0 * k, g, 1.0, 4.0); cv.frame(r, 19.0 * k, k, t.border); let x = r.x + one + z(20.0); let w = r.w - 2 * (one + z(20.0)); let mut y = r.y + one + z(16.0);
        u.text(cv, x, y, 28.0, "Edit element", SEMIBOLD, 15.0, t.fg); let b = Rect::new(x + w - z(22.0), y, z(28.0), z(28.0)); p.button(a, cv, b, icon("x"), CLOSE, false); y += z(40.0) + z(2.0);
        let q = Rect::new(x, y + z(2.0), z(56.0), z(56.0)); if let Some(pic) = &self.pic { let s = self.small.get_or_insert_with(|| cover(pic, q.w, q.h)); cv.picture(q, s, 16.0 * k, 4.0, 1.0); cv.frame(q, 16.0 * k, k, if p.on(SHOT) { t.muted } else { t.line }); a.hits.push((q, Hit::Sheet(SHOT))); } else { cv.round(q, 16.0 * k, t.hover, 1.0, 4.0); cv.icon(q.x as f32 + 28.0 * k, q.y as f32 + 28.0 * k, icon("selection-all"), 20.0 * k, t.dim, false); }
        let (ix, right) = (q.x + q.w + z(14.0), x + w); let name = tag(&self.el); let what = st(&self.el, "text"); let what = if what.is_empty() { format!("{name} element") } else { what.to_owned() }; u.fit(cv, Rect::new(ix, y, right - ix, z(20.0)), &what, MEDIUM, 13.0, t.fg); y += z(23.0);
        let n = (name.chars().count() as f32 * 6.6 * k).ceil() as i32 + z(10.0); cv.round(Rect::new(ix, y, n, z(18.0)), 6.0 * k, t.hover, 1.0, 4.0); u.mono(cv, ix + z(5.0), y, 18.0, &name, 11.0, t.fg); let url = st(&self.el, "url"); let host = crate::web::host(url).unwrap_or(url.into()); u.fit(cv, Rect::new(ix + n + z(6.0), y, right - ix - n - z(6.0), z(18.0)), host.strip_prefix("www.").unwrap_or(&host), REGULAR, 12.0, t.muted); y += z(21.0);
        let s = tail(cv, st(&self.el, "selector"), right - ix, 11.0 * k); u.mono(cv, ix, y, 16.0, &s, 11.0, t.dim); y += z(16.0) + z(4.0) + z(12.0);
        // What is written, like in a chat.
        let c = Rect::new(x, y, w, th + z(56.0) + 2 * one); let bg = mix(t.bg, t.fg, 0.05); cv.frame(c.inset(-z(3.0)), 29.0 * k, 3.0 * k, mix(g, t.accent, 0.22)); cv.round(c, 26.0 * k, bg, 1.0, 4.0); cv.frame(c, 26.0 * k, k, t.accent);
        let i = Rect::new(c.x + one + z(12.0), c.y + one + z(10.0), iw, th); self.room = i; a.hits.push((Rect { h: th + z(16.0), y: c.y, ..c }, Hit::Sheet(TEXT))); cv.typed.push(i); let e = &mut self.edit; let lead = 20.0 * k; let (row, cx) = e.caret(cv.fonts);
        if e.last_seen() != Some(e.cur) { let y = (row as f32 * lead) as i32; e.top = e.top.min(y).max(y + lead.ceil() as i32 - th); e.see(); } e.top = e.top.clamp(0, (all - th).max(0)); let was = cv.clip; cv.clip = i.inset(-z(2.0)).cut(&was); if e.text.is_empty() { u.text(cv, i.x, i.y, 20.0, "Describe the change (optional)", REGULAR, 13.0, t.dim); }
        let (s, sc) = (e.sel(), mix(bg, t.accent, 0.35)); for (n, l) in e.lines.iter().enumerate() {
            let y = i.y + (n as f32 * lead).round() as i32 - e.top; if y + lead as i32 <= i.y || y >= i.y + th { continue; } let end = l.pieces.last().map_or(0.0, |p| p.x + p.w);
            if !s.is_empty() && s.start < l.at.end && s.end > l.at.start { let mut spot = |m: usize| { let (r, x) = e.spot(cv.fonts, m); if r == n { x } else { end } }; let from = if s.start <= l.at.start { 0.0 } else { spot(s.start) }; let to = if s.end >= l.at.end { end + 4.0 * k } else { spot(s.end) }; cv.fill(Rect::new(i.x + from as i32, y, (to - from).ceil() as i32, lead.ceil() as i32), sc); }
            for p in &l.pieces { u.text(cv, i.x + p.x.round() as i32, y, 20.0, &e.text[p.at.clone()], REGULAR, 13.0, t.fg); }
        }
        if a.blink_on { cv.fill(Rect::new(i.x + cx.round() as i32, i.y + (row as f32 * lead).round() as i32 - e.top + z(2.0), one, z(16.0)), t.fg); } cv.clip = was;
        let by = i.y + th + z(6.0); let mut hx = c.x + one + z(12.0); for key in ["Ctrl", "Enter"] { let n = ((key.len() as f32 * 6.3 * k).ceil() as i32 + z(8.0)).max(z(18.0)) + 2 * one; let q = Rect::new(hx, by + z(7.0), n, z(18.0)); cv.round(q, 6.0 * k, t.bg, 1.0, 4.0); cv.frame(q, 6.0 * k, k, t.border); u.mono(cv, q.x + one + z(4.0), q.y, 18.0, key, 10.5, t.muted); hx += n + z(3.0); }
        let chat = self.chat.is_some(); u.text(cv, hx + z(3.0), by, 32.0, if chat { "to add to chat" } else { "to copy" }, REGULAR, 11.0, t.dim); let m = Rect::new(c.x + c.w - one - z(8.0) - z(32.0), by, z(32.0), z(32.0)); let main = if chat { ADD } else { COPY };
        cv.round(m, 16.0 * k, if p.on(main) { mix(bg, t.fg, 0.85) } else { t.fg }, 1.0, 2.0); cv.icon(m.x as f32 + m.w as f32 / 2.0, m.y as f32 + m.h as f32 / 2.0, icon(if chat { "chat-circle-plus" } else { "copy" }), 16.0 * k, t.bg, false); a.hits.push((m, Hit::Sheet(main))); if chat { p.button(a, cv, Rect::new(m.x - z(34.0), by + z(2.0), z(28.0), z(28.0)), icon("copy"), COPY, false); }
    }
    fn click(&mut self, a: &mut App, part: u32, n: u8) -> bool {
        match part { CLOSE => return false, COPY => { self.copy(a); return false; } ADD => { self.add(a); return false; } SHOT => { let l = vec![st(&self.el, "shot").to_owned()]; let c = self.chat.clone().unwrap_or_default(); a.view_pics(&c, l, 0, false); return false; } TEXT => { let (at, shift) = (self.spot(a), a.mods.shift_key()); self.edit.point(at, n, shift); a.caret(); if n < 2 { a.drag_ask(TEXT); } } _ => {} } true
    }
    fn drag(&mut self, a: &mut App, part: u32) { if part == TEXT { let at = self.spot(a); self.edit.point(at, 1, true); } }
    fn key(&mut self, a: &mut App, e: &KeyEvent, m: ModifiersState) -> bool {
        match &e.logical_key { Key::Named(NamedKey::Escape) => return false, Key::Named(NamedKey::Enter) if m.control_key() || m.super_key() => { self.add(a); return false; } Key::Named(NamedKey::Tab) => return true, _ => {} }
        match self.edit.key(&mut a.fonts, e, m) { Asks::Copy(t) | Asks::Cut(t) => set_clip(t, false), Asks::Paste => paste(String::new(), false), _ => {} } a.caret(); true
    }
    fn text(&mut self, _a: &mut App, t: &str) { self.edit.put(t); }
    fn cursor(&self, _a: &App, part: u32) -> u8 { match part { 0 => 2, TEXT => 1, _ => 0 } }
    fn wheel(&mut self, _a: &mut App, by: i32) { self.edit.top -= by; }
    fn tip(&self, _a: &App, part: u32) -> Option<String> { Some(match part { CLOSE => "Close (Esc)".into(), COPY if self.chat.is_some() => "Copy prompt".into(), COPY => "Copy prompt (Ctrl+Enter)".into(), ADD => "Add to chat (Ctrl+Enter)".into(), SHOT => "Open the picture".into(), _ => return None }) }
    fn tick(&mut self, a: &mut App, now: Instant) -> Option<Instant> { let at = self.at?; if now < at { return Some(at); } self.at = None; self.shoot(a); a.all = true; None }
}

/// The card over a chip.
struct Card { chat: String, el: Value, at: Rect, pics: crate::pics::Pics, ring: bool }
impl Sheet for Card {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let one = p.one(); let u = Ui { t: t.clone(), k, host: String::new(), keys: false }; let (sw, sh) = a.size; a.hits.push((Rect::new(0, 0, sw, sh), Hit::Outside)); let pad = one + z(16.0); let w = z(380.0).min(sw - z(16.0)); let tw = w - 2 * pad; let lh = z(20.0);
        let shot = !st(&self.el, "shot").is_empty(); let ask = st(&self.el, "ask"); let l: Vec<_> = ask.split('\n').filter(|_| !ask.is_empty()).flat_map(|m| { let l = crate::view::wrap(cv, m, tw, 13.0 * k); if l.is_empty() { vec![vec![]] } else { l } }).take(12).collect(); let iw = tw - if shot { z(76.0) } else { 0 };
        let mut text = crate::view::wrap(cv, st(&self.el, "text"), iw, 12.0 * k); let cut = text.len() > 2; text.truncate(2); if cut { text[1].push(("…".into(), false)); } let info = lh + if text.is_empty() { 0 } else { z(6.0) + text.len() as i32 * z(18.0) }; let mid = if shot { info.max(z(64.0)) } else { info };
        let h = 2 * pad + lh + if l.is_empty() { 0 } else { z(8.0) + l.len() as i32 * lh } + z(12.0) + mid + z(48.0); let up = self.at.y - z(8.0) - h; let r = Rect::new((self.at.x + self.at.w / 2 - w / 2).min(sw - w - z(8.0)).max(z(8.0)), if up < z(8.0) { self.at.y + self.at.h + z(8.0) } else { up }, w, h);
        cv.shadow(r, 16.0 * k, 32.0 * k, z(12.0), 0.4); cv.round(r, 16.0 * k, t.surface, 1.0, 4.0); cv.frame(r, 16.0 * k, k, t.border); a.hits.push((r, Hit::Sheet(0))); let x = r.x + pad; let mut y = r.y + pad; u.text(cv, x, y, 20.0, "Edit element", SEMIBOLD, 14.0, t.fg); y += lh;
        if !l.is_empty() { y += z(8.0); let ink = mix(t.bg, t.fg, 0.86); for i in l { let mut tx = x; for (s, _) in i { tx += u.text(cv, tx, y, 20.0, &s, REGULAR, 13.0, ink); } y += lh; } } y += z(12.0); let mut ix = x;
        if shot { let q = Rect::new(x, y, z(64.0), z(64.0)); if let Some(pic) = self.pics.get(&self.el["shot"], q.w, q.h) { cv.picture(q, pic, 13.0 * k, 4.0, 1.0); } cv.frame(q, 13.0 * k, k, if p.on(SHOT) { t.muted } else { t.border }); a.hits.push((q, Hit::Sheet(SHOT))); ix += z(76.0); }
        let n = format!("<{}>", tag(&self.el)); let nw = (n.chars().count() as f32 * 6.9 * k).ceil() as i32 + z(12.0); cv.round(Rect::new(ix, y, nw, lh), 6.0 * k, t.hover, 1.0, 4.0); u.mono(cv, ix + z(6.0), y, 20.0, &n, 11.5, t.fg); let s = tail(cv, st(&self.el, "selector"), iw - nw - z(8.0), 12.0 * k); u.mono(cv, ix + nw + z(8.0), y, 20.0, &s, 12.0, t.muted);
        for (n, i) in text.iter().enumerate() { let mut tx = ix; for (s, _) in i { tx += u.text(cv, tx, y + lh + z(6.0) + n as i32 * z(18.0), 18.0, s, REGULAR, 12.0, t.muted); } } y += mid + z(16.0);
        let b = Rect::new(x, y, cv.width("Open page", MEDIUM, 13.0 * k) + z(24.0) + 2 * one, z(32.0)); let hot = p.on(VIEW); if hot { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } cv.frame(b, 10.0 * k, k, if hot { t.muted } else { t.border }); if self.ring { cv.edge(b.inset(-z(3.0)), 13.0 * k, 2.0 * k, t.accent, 0.6); } u.text(cv, b.x + one + z(12.0), b.y, 32.0, "Open page", MEDIUM, 13.0, t.fg); a.hits.push((b, Hit::Sheet(VIEW)));
    }
    fn click(&mut self, a: &mut App, part: u32, _n: u8) -> bool { match part { VIEW => a.chat_link(&self.chat, st(&self.el, "url")), SHOT => a.view_pics(&self.chat, vec![st(&self.el, "shot").into()], 0, false), _ => return true } false }
    fn key(&mut self, a: &mut App, e: &KeyEvent, _m: ModifiersState) -> bool { match &e.logical_key { Key::Named(NamedKey::Escape) => false, Key::Named(NamedKey::Tab) => { self.ring = true; true } Key::Named(NamedKey::Enter | NamedKey::Space) => self.click(a, VIEW, 1), _ => true } }
    fn cursor(&self, _a: &App, part: u32) -> u8 { if part == 0 { 2 } else { 0 } }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn chips_and_words() {
        let e = json!({ "url": "http://a.b/c", "selector": "#x > p", "text": "Hi", "html": "<my-el class=\"a\">Hi</my-el>", "ask": "Make it\nred" }); assert_eq!(tag(&e), "my-el"); assert_eq!(told(&e), "Make it\nred\n\nElement on http://a.b/c\n\nSelector: #x > p\n\nText: \"Hi\"\n\n```html\n<my-el class=\"a\">Hi</my-el>\n```");
        let (f, m) = chip(&e, &[json!({ "mention": "[Element 4]" })], "see [Element 7]"); assert_eq!((m.as_str(), st(&f, "name")), ("[Element 8]", "Make it red"));
        assert_eq!(crate::chat::message("so [Element 8] ok", &[f]), format!("so \n\n{}\n\n ok", told(&e)));
    }
}
