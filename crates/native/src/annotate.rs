//! Marks on a picture that is about to be sent: boxes, arrows, lines, a pen, light and words. Saved as a new picture.
use crate::app::{App, Hit};
use crate::edit::{Asks, Edit};
use crate::font::{Fonts, MEDIUM, SEMIBOLD};
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::pics::Pic;
use crate::sheet::{Pen, Sheet};
use crate::theme::{mix, Rgb};
use serde_json::json;
use std::rc::Rc;
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

#[derive(Clone, Copy, PartialEq, Debug)] pub enum Tool { Select, Rect, Ellipse, Arrow, Line, Pen, Light, Text }
/// `p`: where it starts and ends, or every place the pen was. In dots of the picture.
#[derive(Clone, PartialEq, Debug)] pub struct Mark { tool: Tool, c: Rgb, w: f32, p: Vec<(f32, f32)>, text: String }
/// `end`: the corner that is pulled (which of the two gives x, and which y).
struct Pull { end: Option<(usize, usize)>, at: (f32, f32), was: Vec<Mark>, edit: bool }
struct Typing { edit: Edit, at: (f32, f32), of: Option<usize> }

const TOOLS: [(Tool, &str, &str, &str); 8] = [(Tool::Select, "cursor", "Select, move and resize", "v"), (Tool::Rect, "square", "Box", "b"), (Tool::Ellipse, "circle", "Ellipse", "o"), (Tool::Arrow, "arrow-up-right", "Arrow", "a"), (Tool::Line, "line-segment", "Line", "l"), (Tool::Pen, "pencil-simple-line", "Pen", "p"), (Tool::Light, "highlighter", "Highlight", "h"), (Tool::Text, "text-t", "Text", "t")];
const COLORS: [(Rgb, &str); 6] = [(0xef4444, "Red"), (0xf59e0b, "Amber"), (0x22c55e, "Green"), (0x3b82f6, "Blue"), (0xffffff, "White"), (0x111111, "Black")];
const WIDTHS: [(f32, &str); 3] = [(0.6, "Thin stroke"), (1.0, "Medium stroke"), (1.8, "Thick stroke")];
const PIC: u32 = 2; const TOOL: u32 = 10; const STYLE: u32 = 20; const UNDO: u32 = 21; const REDO: u32 = 22; const DEL: u32 = 23; const CANCEL: u32 = 24; const SAVE: u32 = 25; const COLOR: u32 = 30; const WIDTH: u32 = 40;

/// How thick, and how big its words are, in a picture that size.
fn sizes(w: i32, h: i32) -> (f32, f32) { let n = w.min(h) as f32; ((n / 220.0).round().max(3.0), (n / 26.0).round().max(16.0)) }
impl Mark {
    fn far(&self) -> f32 { let (a, b) = (self.p[0], self.p[self.p.len() - 1]); (a.0 - b.0).hypot(a.1 - b.1) }
    fn letters(&self, fs: f32) -> f32 { fs * if self.w < 0.9 { 0.75 } else if self.w > 1.5 { 1.5 } else { 1.0 } }
    fn bounds(&self, f: &mut Fonts, fs: f32) -> [f32; 4] {
        if self.tool == Tool::Text { let s = self.letters(fs); let w = self.text.split('\n').map(|l| f.line(l, SEMIBOLD, s).1).fold(0.0, f32::max); let (x, y) = self.p[0]; return [x, y, x + w, y + self.text.split('\n').count() as f32 * s * 1.2]; }
        self.p.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)])
    }
    /// The corners to pull it by: which end gives x, which y.
    fn ends(&self) -> Vec<(usize, usize)> { match self.tool { Tool::Arrow | Tool::Line => vec![(0, 0), (1, 1)], Tool::Rect | Tool::Ellipse | Tool::Light => vec![(0, 0), (1, 0), (0, 1), (1, 1)], _ => vec![] } }
    /// On a canvas where the picture's corner is at `o` and its dots are `k` times as big.
    fn draw(&self, cv: &mut Canvas, o: (f32, f32), k: f32, base: f32, fs: f32) {
        let at = |p: (f32, f32)| (o.0 + p.0 * k, o.1 + p.1 * k); let lw = base * self.w * k; let (a, b) = (at(self.p[0]), at(self.p[self.p.len() - 1])); let c = self.c; let (l, t, r, e) = (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1));
        match self.tool {
            Tool::Text => { let s = self.letters(fs) * k; let edge = (s / 7.0).max(2.0 * k) * 0.36; let dark = if c == 0x111111 { 0xffffff } else { 0 }; for (i, line) in self.text.split('\n').enumerate() { let (x, y) = (a.0.round() as i32, (a.1 + (i as f32 * 1.2 + 0.92) * s).round() as i32); for n in 0..12 { let g = n as f32 * 0.5236; cv.text(x + (g.cos() * edge).round() as i32, y + (g.sin() * edge).round() as i32, line, SEMIBOLD, s, dark); } cv.text(x, y, line, SEMIBOLD, s, c); } }
            Tool::Light => cv.shade(Rect::new(l.round() as i32, t.round() as i32, (r - l).round() as i32, (e - t).round() as i32), c, 0.35),
            Tool::Rect => for (p, q) in [((l, t), (r, t)), ((r, t), (r, e)), ((r, e), (l, e)), ((l, e), (l, t))] { cv.stroke(p, q, lw, c); },
            Tool::Ellipse => { let (x, y, w, h) = ((l + r) / 2.0, (t + e) / 2.0, (r - l) / 2.0, (e - t) / 2.0); let n = ((w + h) / 3.0).clamp(24.0, 240.0) as i32; let at = |i: i32| { let g = i as f32 / n as f32 * std::f32::consts::TAU; (x + w * g.cos(), y + h * g.sin()) }; for i in 0..n { cv.stroke(at(i), at(i + 1), lw, c); } }
            Tool::Line => cv.stroke(a, b, lw, c), Tool::Pen => for q in self.p.windows(2) { cv.stroke(at(q[0]), at(q[1]), lw, c); },
            Tool::Arrow => { let g = (b.1 - a.1).atan2(b.0 - a.0); let head = lw * 4.5; cv.stroke(a, (b.0 - g.cos() * head * 0.8, b.1 - g.sin() * head * 0.8), lw, c); cv.poly(&[b, (b.0 - head * (g - 0.45).cos(), b.1 - head * (g - 0.45).sin()), (b.0 - head * (g + 0.45).cos(), b.1 - head * (g + 0.45).sin())], c); }
            Tool::Select => {}
        }
    }
}
pub struct Annotate { chat: String, list: Vec<String>, at: usize, pic: Rc<Pic>, small: Option<(i32, i32, Pic)>, tool: Tool, c: Rgb, w: f32, l: Vec<Mark>, cur: Option<Mark>, sel: Option<usize>, pull: Option<Pull>, typing: Option<Typing>, past: Vec<Vec<Mark>>, next: Vec<Vec<Mark>>, pop: bool, r: Rect, over: bool }
/// The picture with its marks, as a file's bytes.
fn save(p: &Pic, l: &[Mark], f: &mut Fonts) -> Option<Vec<u8>> {
    let mut px: Vec<u32> = p.px.chunks_exact(4).map(|c| (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect(); let was = px.clone(); let (base, fs) = sizes(p.w, p.h);
    { let mut cv = Canvas::new(&mut px, p.w, Rect::new(0, 0, p.w, p.h), f); for m in l { m.draw(&mut cv, (0.0, 0.0), 1.0, base, fs); } }
    // What was clear stays clear where nothing was drawn.
    let out: Vec<u8> = px.iter().zip(&was).zip(p.px.chunks_exact(4)).flat_map(|((n, o), c)| [(n >> 16) as u8, (n >> 8) as u8, *n as u8, if n == o { c[3] } else { 255 }]).collect();
    let mut b = std::io::Cursor::new(vec![]); image::RgbaImage::from_raw(p.w as u32, p.h as u32, out)?.write_to(&mut b, image::ImageFormat::Png).ok()?; Some(b.into_inner())
}
impl Annotate {
    pub fn new(chat: &str, list: Vec<String>, at: usize, pic: Rc<Pic>) -> Annotate { Annotate { chat: chat.into(), list, at, pic, small: None, tool: Tool::Rect, c: COLORS[0].0, w: 1.0, l: vec![], cur: None, sel: None, pull: None, typing: None, past: vec![], next: vec![], pop: false, r: Rect::default(), over: false } }
    fn k(&self) -> f32 { self.r.w as f32 / self.pic.w as f32 }
    fn place(&self, a: &App) -> (f32, f32) { let m = a.pointer(); ((m.0 - self.r.x) as f32 / self.k(), (m.1 - self.r.y) as f32 / self.k()) }
    fn commit(&mut self, was: Vec<Mark>) { if was != self.l { self.past.push(was); self.next.clear(); } }
    fn pick(&self, f: &mut Fonts, p: (f32, f32), near: f32) -> Option<usize> {
        let (base, fs) = sizes(self.pic.w, self.pic.h);
        self.l.iter().rposition(|m| if matches!(m.tool, Tool::Arrow | Tool::Line) { let (a, b) = (m.p[0], m.p[1]); let d = (b.0 - a.0, b.1 - a.1); let t = (((p.0 - a.0) * d.0 + (p.1 - a.1) * d.1) / (d.0 * d.0 + d.1 * d.1).max(1.0)).clamp(0.0, 1.0); (p.0 - a.0 - t * d.0).hypot(p.1 - a.1 - t * d.1) <= near + base * m.w } else { let b = m.bounds(f, fs); p.0 >= b[0] - near && p.0 <= b[2] + near && p.1 >= b[1] - near && p.1 <= b[3] + near })
    }
    fn write(&mut self, at: (f32, f32), of: Option<usize>) { let mut edit = Edit::default(); if let Some(m) = of.map(|i| &self.l[i]) { self.c = m.c; self.w = m.w; edit.set(&m.text); edit.from = 0; } self.sel = None; self.typing = Some(Typing { edit, at, of }); }
    fn written(&mut self, keep: bool) {
        let Some(t) = self.typing.take() else { return }; if !keep { return; } let text = t.edit.text.trim_end().to_owned(); let was = self.l.clone();
        match t.of { Some(i) if text.trim().is_empty() => { self.l.remove(i); } Some(i) => { let (c, w) = (self.c, self.w); let m = &mut self.l[i]; m.text = text; m.c = c; m.w = w; } None if !text.trim().is_empty() => self.l.push(Mark { tool: Tool::Text, c: self.c, w: self.w, p: vec![t.at], text }), None => {} } self.commit(was);
    }
    fn restyle(&mut self, c: Option<Rgb>, w: Option<f32>) { if let Some(c) = c { self.c = c; } if let Some(w) = w { self.w = w; } if let Some(i) = self.sel { let was = self.l.clone(); let m = &mut self.l[i]; if let Some(c) = c { m.c = c; } if let Some(w) = w.filter(|_| m.tool != Tool::Light) { m.w = w; } self.commit(was); } }
    fn undo(&mut self) { if let Some(l) = self.past.pop() { self.next.push(std::mem::replace(&mut self.l, l)); self.sel = None; } }
    fn redo(&mut self) { if let Some(l) = self.next.pop() { self.past.push(std::mem::replace(&mut self.l, l)); self.sel = None; } }
    fn drop_mark(&mut self) { if let Some(i) = self.sel.take() { let was = self.l.clone(); self.l.remove(i); self.commit(was); } }
    fn to(&mut self, t: Tool) { self.written(true); self.tool = t; if t != Tool::Select { self.sel = None; } }
    fn keep(&mut self, a: &mut App) -> bool {
        self.written(true); let old = &self.list[self.at]; let name = old.rsplit(['/', '\\']).next().unwrap_or("image"); let name = format!("{}.png", name.rsplit_once('.').map_or(name, |n| n.0));
        let Some(b) = save(&self.pic, &self.l, &mut a.fonts) else { a.say("Could not save the annotated image"); return true }; match tv_core::threads::save_attachment(&a.thread_key(&self.chat), &json!(name), &json!({ "$b64": tv_core::util::b64(&b) })) { Ok(p) if p.is_string() => { a.swap_pic(&self.chat, old, p.as_str().unwrap(), b.len()); false } _ => { a.say("Could not save the annotated image"); true } }
    }
}
impl App {
    /// The marked picture goes instead of the one it was.
    fn swap_pic(&mut self, id: &str, old: &str, new: &str, size: usize) { if let Some(c) = self.chats.get_mut(id) { for f in &mut c.files { if f["path"] == old { f["path"] = json!(new); f["size"] = json!(size); f["image"] = json!(true); f.as_object_mut().unwrap().remove("preview"); } } c.chips(); c.news = true; } self.keep_draft(id); self.redraw_chat(id); }
}
impl Sheet for Annotate {
    fn cursor(&self, _a: &App, p: u32) -> u8 { match p { 0 => 2, PIC => match self.tool { Tool::Select => 2, Tool::Text => 1, _ => 4 }, _ => 0 } }
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| (v * k).round() as i32; let (sw, sh) = a.size; cv.shade(Rect::new(0, 0, sw, sh), mix(0, t.bg, 0.2), 0.84); a.hits.push((Rect::new(0, 0, sw, sh), Hit::Sheet(0)));
        let f = (sw as f32 * 0.92 / self.pic.w as f32).min(sh as f32 * 0.78 / self.pic.h as f32).min(k); let (w, h) = (((self.pic.w as f32 * f).round() as i32).max(1), ((self.pic.h as f32 * f).round() as i32).max(1)); let r = Rect::new((sw - w) / 2, (sh - h) / 2, w, h); self.r = r; let f = self.k();
        if self.small.as_ref().is_none_or(|s| (s.0, s.1) != (w, h)) { self.small = Some((w, h, self.pic.sized(w, h, false))); } cv.shadow(r, 16.0 * k, 24.0 * k, z(8.0), 0.5); cv.picture(r, &self.small.as_ref().unwrap().2, 16.0 * k, 4.0, 1.0); a.hits.push((r, Hit::Sheet(PIC)));
        let clip = cv.clip; cv.clip = r.cut(&clip); let (base, fs) = sizes(self.pic.w, self.pic.h); let o = (r.x as f32, r.y as f32); let hide = self.typing.as_ref().and_then(|t| t.of); for (i, m) in self.l.iter().enumerate() { if hide != Some(i) { m.draw(cv, o, f, base, fs); } } if let Some(m) = &self.cur { m.draw(cv, o, f, base, fs); }
        if let Some(m) = self.sel.and_then(|i| self.l.get(i)) { let b = m.bounds(cv.fonts, fs); let pad = z(6.0) + (base * m.w * f / 2.0) as i32; let at = |x: f32, y: f32| ((o.0 + x * f) as i32, (o.1 + y * f) as i32); if !matches!(m.tool, Tool::Arrow | Tool::Line) { let (p0, p1) = (at(b[0], b[1]), at(b[2], b[3])); cv.dashes(Rect::new(p0.0 - pad, p0.1 - pad, p1.0 - p0.0 + 2 * pad, p1.1 - p0.1 + 2 * pad), z(1.5).max(1), t.accent); }
            for e in m.ends() { let q = at(m.p[e.0].0, m.p[e.1].1); let n = z(4.5); let b = Rect::new(q.0 - n, q.1 - n, 2 * n, 2 * n); cv.fill(b.inset(-1), t.accent); cv.fill(b.inset(1), 0xffffff); } }
        cv.clip = clip;
        if let Some(q) = &mut self.typing {
            let m = Mark { tool: Tool::Text, c: self.c, w: self.w, p: vec![q.at], text: String::new() }; let s = m.letters(fs) * f; let lh = s * 1.2; let none = q.edit.text.is_empty(); let l: Vec<String> = if none { vec!["Type here".into()] } else { q.edit.text.split('\n').map(str::to_owned).collect() }; let wide = l.iter().map(|l| cv.width(l, SEMIBOLD, s)).max().unwrap_or(0); let (x, y) = ((o.0 + q.at.0 * f) as i32, (o.1 + q.at.1 * f) as i32);
            let b = Rect::new(x - z(5.0), y - z(1.0), wide + z(14.0), (l.len() as f32 * lh).ceil() as i32 + z(2.0)); cv.shade(b, t.bg, 0.35); cv.frame(b, 6.0 * k, k, t.accent); let sel = q.edit.sel(); let mut from = 0;
            for (i, l) in l.iter().enumerate() { let base = y + ((i as f32 * 1.2 + 0.92) * s).round() as i32; let top = y + (i as f32 * lh) as i32; if !none && !sel.is_empty() && sel.start < from + l.len() + 1 && sel.end > from { let (f, e) = (sel.start.max(from) - from, sel.end.min(from + l.len()) - from); let (fx, ex) = (cv.width(&l[..f], SEMIBOLD, s), cv.width(&l[..e], SEMIBOLD, s)); cv.shade(Rect::new(x + fx, top, ex - fx, lh as i32), t.accent, 0.4); }
                cv.text(x, base, l, SEMIBOLD, s, if none { mix(t.bg, self.c, 0.5) } else { self.c }); let cur = q.edit.cur; if a.blink_on && if none { i == 0 } else { cur >= from && cur <= from + l.len() } { let cx = if none { 0 } else { cv.width(&l[..cur - from], SEMIBOLD, s) }; cv.fill(Rect::new(x + cx, top + z(1.0), z(1.5).max(1), lh as i32 - z(2.0)), self.c); } from += l.len() + 1; }
        }
        // The buttons: tools, style, history, and what ends it.
        let b = z(28.0); let gap = z(2.0); let line = z(5.0); let ready = !self.l.is_empty() || self.typing.is_some(); let (cw, vw) = (cv.width("Cancel", MEDIUM, 13.0 * k) + z(22.0), cv.width("Save", MEDIUM, 13.0 * k) + z(42.0)); let g1 = 8 * b + 7 * gap + 2 * (line + gap) + z(4.0); let g2 = z(12.0 + 8.0 + 14.0 + 8.0 + 12.0 + 14.0 + 4.0); let g3 = 3 * b + 3 * gap + line + z(4.0); let g4 = z(4.0) + cw + z(4.0) + vw; let gs = z(4.0);
        let w = g1 + g2 + g3 + g4 + 3 * gs + z(8.0); let two = w > sw - z(32.0); let bw = if two { g1.max(g2 + g3 + g4 + 2 * gs) + z(8.0) } else { w }; let bh = z(if two { 78.0 } else { 42.0 }); let r = Rect::new((sw - bw) / 2, sh - z(16.0) - bh, bw, bh);
        cv.shadow(r, 16.0 * k, 24.0 * k, z(8.0), 0.33); cv.round(r, 16.0 * k, t.bg, 1.0, 4.0); cv.frame(r, 16.0 * k, k, t.border); a.hits.push((r, Hit::Sheet(0))); let ground = mix(t.bg, t.fg, 0.06); let y = r.y + z(5.0); let mut x = r.x + z(4.0);
        cv.round(Rect::new(x, y, g1, z(32.0)), 11.0 * k, ground, 1.0, 4.0); let mut bx = x + gap;
        for (i, q) in TOOLS.iter().enumerate() { if i == 1 || i == 7 { cv.fill(Rect::new(bx + line / 2, y + z(9.0), p.one(), z(14.0)), t.line); bx += line + gap; } let c = Rect::new(bx, y + gap, b, b); let part = TOOL + i as u32; let (on, hot) = (self.tool == q.0, p.on(part)); if on { cv.round(c, 10.0 * k, mix(t.bg, t.fg, 0.16), 1.0, 4.0); } else if hot { cv.round(c, 10.0 * k, t.hover, 1.0, 4.0); } let ink = if on || hot { t.fg } else { t.muted }; cv.icon(c.x as f32 + 14.0 * k, c.y as f32 + 14.0 * k, icon(q.1), 15.0 * k, ink, false); let clip = cv.clip; cv.letter(c.x + b - z(7.0), c.y + b - z(1.5), (b'1' + i as u8) as char, false, false, 10.0 * k, if on || hot { t.muted } else { t.dim }, clip); a.hits.push((c, Hit::Sheet(part))); bx += b + gap; }
        let (y, mut x2) = if two { (y + z(36.0), r.x + z(4.0)) } else { (y, x + g1 + gs) }; x = x2; let (ink, wide) = self.sel.and_then(|i| self.l.get(i)).map_or((self.c, self.w), |m| (m.c, m.w));
        cv.round(Rect::new(x, y, g2, z(32.0)), 11.0 * k, ground, 1.0, 4.0); let c = Rect::new(x + gap, y + gap, g2 - 2 * gap, b); if p.on(STYLE) || self.pop { cv.round(c, 10.0 * k, t.hover, 1.0, 4.0); } let mid = c.y + b / 2; cv.round(Rect::new(c.x + z(8.0), mid - z(6.0), z(12.0), z(12.0)), 6.0 * k, ink, 1.0, 2.0); let bar = |v: f32| z((v * 2.5).round()).max(1); cv.round(Rect::new(c.x + z(28.0), mid - bar(wide) / 2, z(14.0), bar(wide)), bar(wide) as f32 / 2.0, t.fg, 1.0, 2.0); cv.icon(c.x as f32 + 56.0 * k, mid as f32, icon("caret-down"), 12.0 * k, t.muted, false); a.hits.push((c, Hit::Sheet(STYLE))); let style = c.x; x2 += g2 + gs;
        cv.round(Rect::new(x2, y, g3, z(32.0)), 11.0 * k, ground, 1.0, 4.0); let mut bx = x2 + gap; for (part, ic, ok) in [(UNDO, "arrow-u-up-left", !self.past.is_empty()), (REDO, "arrow-u-up-right", !self.next.is_empty()), (DEL, "trash", self.sel.is_some())] { if part == DEL { cv.fill(Rect::new(bx + line / 2, y + z(9.0), p.one(), z(14.0)), t.line); bx += line + gap; } let c = Rect::new(bx, y + gap, b, b); let hot = ok && p.on(part); let bad = hot && part == DEL; if hot { cv.round(c, 10.0 * k, if bad { mix(t.bg, t.error, 0.12) } else { t.hover }, 1.0, 4.0); } cv.icon(c.x as f32 + 14.0 * k, c.y as f32 + 14.0 * k, icon(ic), 15.0 * k, if bad { t.error } else if hot { t.fg } else if ok { t.muted } else { mix(ground, t.muted, 0.4) }, false); if ok { a.hits.push((c, Hit::Sheet(part))); } bx += b + gap; }
        x2 += g3 + gs + z(4.0); let c = Rect::new(x2, y + gap, cw, b); if p.on(CANCEL) { cv.round(c, 11.0 * k, t.hover, 1.0, 4.0); } cv.frame(c, 11.0 * k, k, t.border); cv.text(c.x + z(11.0), c.y + z(18.6), "Cancel", MEDIUM, 13.0 * k, t.fg); a.hits.push((c, Hit::Sheet(CANCEL)));
        let c = Rect::new(x2 + cw + z(4.0), y + gap, vw, b); let ink = if ready { cv.round(c, 11.0 * k, if p.on(SAVE) { mix(t.accent, 0xffffff, 0.15) } else { t.accent }, 1.0, 4.0); a.hits.push((c, Hit::Sheet(SAVE))); 0x0d1017 } else { cv.frame(c, 11.0 * k, k, t.border); mix(t.bg, t.muted, 0.6) }; cv.icon(c.x as f32 + 18.0 * k, c.y as f32 + 14.0 * k, icon("check"), 14.0 * k, ink, false); cv.text(c.x + z(31.0), c.y + z(18.6), "Save", MEDIUM, 13.0 * k, ink);
        if self.pop {
            let w = 6 * b + 5 * gap + z(8.0); let q = Rect::new(style - gap, y - z(10.0) - z(73.0), w, z(73.0)); cv.shadow(q, 16.0 * k, 24.0 * k, z(8.0), 0.33); cv.round(q, 16.0 * k, t.bg, 1.0, 4.0); cv.frame(q, 16.0 * k, k, t.border); a.hits.push((q, Hit::Sheet(0))); let (c0, w0) = self.sel.and_then(|i| self.l.get(i)).map_or((self.c, self.w), |m| (m.c, m.w));
            for (i, (c, _)) in COLORS.iter().enumerate() { let r = Rect::new(q.x + z(4.0) + i as i32 * (b + gap), q.y + z(4.0), b, b); let part = COLOR + i as u32; let on = c0 == *c; if on || p.on(part) { cv.round(r, 10.0 * k, t.hover, 1.0, 4.0); } let s = Rect::new(r.x + z(7.0), r.y + z(7.0), z(14.0), z(14.0)); if on { cv.round(s.inset(-z(3.0)), 10.0 * k, t.fg, 1.0, 2.0); cv.round(s.inset(-z(2.0)), 9.0 * k, t.bg, 1.0, 2.0); } cv.round(s, 7.0 * k, *c, 1.0, 2.0); cv.frame(s, 7.0 * k, k, mix(*c, t.fg, 0.25)); a.hits.push((r, Hit::Sheet(part))); }
            cv.fill(Rect::new(q.x + z(8.0), q.y + z(36.0), q.w - z(16.0), p.one()), t.line); let each = (q.w - z(8.0) - 2 * gap) / 3; for (i, (v, _)) in WIDTHS.iter().enumerate() { let r = Rect::new(q.x + z(4.0) + i as i32 * (each + gap), q.y + z(41.0), each, b); let part = WIDTH + i as u32; let on = w0 == *v || p.on(part); if on { cv.round(r, 10.0 * k, t.hover, 1.0, 4.0); } let h = bar(*v); cv.round(Rect::new(r.x + (r.w - z(14.0)) / 2, r.y + (b - h) / 2, z(14.0), h), h as f32 / 2.0, if on { t.fg } else { t.muted }, 1.0, 2.0); a.hits.push((r, Hit::Sheet(part))); }
        }
    }
    fn click(&mut self, a: &mut App, part: u32, n: u8) -> bool {
        a.all = true; a.caret();
        match part {
            PIC => {
                self.pop = false; if self.typing.is_some() { self.written(true); return true; } let p = self.place(a); let near = 8.0 * a.scale / self.k(); let hit = self.pick(&mut a.fonts, p, near); let text = hit.filter(|i| self.l[*i].tool == Tool::Text);
                if n == 2 { if let Some(i) = text { let at = self.l[i].p[0]; self.write(at, Some(i)); return true; } }
                match self.tool {
                    Tool::Select => { let end = self.sel.and_then(|i| self.l[i].ends().into_iter().find(|e| { let m = &self.l[i].p; (m[e.0].0 - p.0).hypot(m[e.1].1 - p.1) <= near })); if end.is_none() { self.sel = hit; } if self.sel.is_some() { self.pull = Some(Pull { end, at: p, was: self.l.clone(), edit: false }); a.drag_ask(PIC); } }
                    Tool::Text => match text { Some(i) => { self.sel = Some(i); self.pull = Some(Pull { end: None, at: p, was: self.l.clone(), edit: true }); a.drag_ask(PIC); } None => self.write(p, None) },
                    t => { self.sel = None; self.cur = Some(Mark { tool: t, c: self.c, w: self.w, p: vec![p, p], text: String::new() }); a.drag_ask(PIC); }
                }
            }
            STYLE => self.pop = !self.pop, UNDO => self.undo(), REDO => self.redo(), DEL => self.drop_mark(), CANCEL => { let v = crate::viewer::Viewer::new(&self.chat, self.list.clone(), self.at).draft(); a.open_sheet(Box::new(v)); return true; } SAVE => return self.keep(a),
            n if (TOOL..TOOL + 8).contains(&n) => { self.pop = false; self.to(TOOLS[(n - TOOL) as usize].0); } n if (COLOR..COLOR + 6).contains(&n) => self.restyle(Some(COLORS[(n - COLOR) as usize].0), None), n if (WIDTH..WIDTH + 3).contains(&n) => self.restyle(None, Some(WIDTHS[(n - WIDTH) as usize].0)),
            _ => self.pop = false,
        } true
    }
    fn drag(&mut self, a: &mut App, _part: u32) {
        let p = self.place(a); a.all = true;
        if let (Some(d), Some(i)) = (&mut self.pull, self.sel) { let m = &mut self.l[i]; if let Some(e) = d.end { m.p[e.0].0 = p.0; m.p[e.1].1 = p.1; } else { let (x, y) = (p.0 - d.at.0, p.1 - d.at.1); d.at = p; for q in &mut m.p { q.0 += x; q.1 += y; } } }
        else if let Some(m) = &mut self.cur { if m.tool == Tool::Pen { m.p.push(p); } else { m.p[1] = p; } }
    }
    fn dropped(&mut self, a: &mut App, _part: u32) {
        a.all = true; if let Some(d) = self.pull.take() { if d.edit && d.was == self.l { if let Some(i) = self.sel { let at = self.l[i].p[0]; self.write(at, Some(i)); } } else { self.commit(d.was); if d.edit { self.sel = None; } } return; }
        // A click alone draws nothing.
        if let Some(m) = self.cur.take().filter(|m| m.far() > sizes(self.pic.w, self.pic.h).0 * 2.0 || m.tool == Tool::Pen && m.p.len() > 6) { let was = self.l.clone(); self.l.push(m); self.commit(was); }
    }
    fn text(&mut self, a: &mut App, t: &str) { if let Some(q) = &mut self.typing { q.edit.put(t); a.all = true; a.caret(); } }
    fn key(&mut self, a: &mut App, e: &KeyEvent, m: ModifiersState) -> bool {
        a.all = true; a.caret();
        if let Some(q) = &mut self.typing { match &e.logical_key { Key::Named(NamedKey::Enter) if !m.shift_key() => self.written(true), Key::Named(NamedKey::Escape) => self.written(false), _ => { q.edit.lay(&mut a.fonts, 1e6, 16.0); match q.edit.key(&mut a.fonts, e, m) { Asks::Copy(t) | Asks::Cut(t) => crate::app::set_clip(t, false), Asks::Paste => crate::app::paste(String::new(), false), _ => {} } } } return true; }
        match &e.logical_key { Key::Named(NamedKey::Escape) => return self.click(a, CANCEL, 1), Key::Named(NamedKey::Delete | NamedKey::Backspace) => self.drop_mark(),
            Key::Character(c) => { let c = c.to_lowercase(); if m.control_key() { match c.as_str() { "z" if m.shift_key() => self.redo(), "y" => self.redo(), "z" => self.undo(), _ => {} } } else if let Some(t) = TOOLS.iter().enumerate().find(|(i, t)| t.3 == c || c == (i + 1).to_string()) { self.to(t.1.0); } } _ => {} } true
    }
    fn tip(&self, _a: &App, part: u32) -> Option<String> { Some(match part { STYLE => "Colour and stroke".into(), UNDO => "Undo (Ctrl+Z)".into(), REDO => "Redo (Ctrl+Shift+Z)".into(), DEL => "Delete selected mark (Del)".into(), CANCEL => "Cancel (Esc)".into(), SAVE => "Save the annotated image".into(), n if (TOOL..TOOL + 8).contains(&n) => { let t = TOOLS[(n - TOOL) as usize]; format!("{} — {} or {}", t.2, t.3.to_uppercase(), n - TOOL + 1) } n if (COLOR..COLOR + 6).contains(&n) => COLORS[(n - COLOR) as usize].1.into(), n if (WIDTH..WIDTH + 3).contains(&n) => WIDTHS[(n - WIDTH) as usize].1.into(), _ => return None }) }
    fn over(&self) -> bool { self.over }
}
#[cfg(test)] mod tests { use super::*;
    #[test] fn drawn() {
        let p = Pic { w: 100, h: 80, px: [10, 10, 10, 0].repeat(8000) }; let m = |t, p: &[(f32, f32)], s: &str| Mark { tool: t, c: 0xef4444, w: 1.0, p: p.to_vec(), text: s.into() }; let mut f = Fonts::new();
        let l = [m(Tool::Rect, &[(10.0, 10.0), (60.0, 50.0)], ""), m(Tool::Light, &[(80.0, 60.0), (70.0, 70.0)], ""), m(Tool::Text, &[(20.0, 20.0)], "Hi\nyou")]; let b = save(&p, &l, &mut f).unwrap(); let q = crate::pics::decode(&b).unwrap(); let at = |x: i32, y: i32| { let i = ((y * 100 + x) * 4) as usize; q.px[i..i + 4].to_vec() };
        assert_eq!((at(30, 10), at(5, 5)), (vec![0xef, 0x44, 0x44, 255], vec![10, 10, 10, 0])); assert!(at(75, 65)[0] > 60 && at(75, 65)[3] == 255);
        let mut a = Annotate::new("", vec![], 0, Rc::new(p)); a.l = l.to_vec(); assert_eq!((a.pick(&mut f, (75.0, 65.0), 1.0), a.pick(&mut f, (95.0, 5.0), 1.0)), (Some(1), None)); a.sel = Some(1); a.drop_mark(); assert_eq!(a.l.len(), 2); a.undo(); assert_eq!(a.l.len(), 3); a.redo(); assert_eq!(a.l.len(), 2);
    }
}
