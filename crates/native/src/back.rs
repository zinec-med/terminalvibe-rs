//! Pictures behind the terminals: one over the whole workspace, or a tab's own. And the pictures of the saved state: it
//! names them, and they are files beside it.
use crate::app::App;
use crate::ask::File;
use crate::paint::{Canvas, Rect};
use crate::theme::{mix, Rgb};
use serde_json::{json, Value};
use std::rc::Rc;

/// A picture as it stands in the window, already mixed with the terminal's own colour.
pub struct Back { key: String, pub rect: Rect, px: Vec<u32>, id: u64 }
impl Back {
    pub fn draw(&self, cv: &mut Canvas, r: Rect) {
        let q = r.cut(&self.rect).cut(&cv.room());
        if q.w <= 0 || q.h <= 0 { return; }
        if let Some(d) = cv.deck() { return d.known(self.id, self.rect, q, || self.px.iter().map(|p| p | 0xff << 24).collect(), 0.0, 2.0, 1.0); }
        for y in q.y..q.y + q.h { let from = ((y - self.rect.y) * self.rect.w + q.x - self.rect.x) as usize; let to = (y * cv.w + q.x) as usize; cv.px[to..to + q.w as usize].copy_from_slice(&self.px[from..from + q.w as usize]); }
    }
}
fn part(v: &Value, else_: f64) -> f64 { v.as_f64().unwrap_or(else_).clamp(0.0, 1.0) }
/// The name the original gives a picture: FNV-1a over its address, and what kind it is.
fn name(url: &str) -> String {
    let h = url.encode_utf16().fold(0x811c9dc5u32, |h, c| (h ^ c as u32).wrapping_mul(0x01000193));
    let kind = url.strip_prefix("data:").and_then(|u| u.split([';', ',']).next()).unwrap_or("").to_lowercase();
    let ext: String = match kind.strip_prefix("image/") { Some("jpeg") => "jpg".into(), Some("svg+xml") => "svg".into(), Some(k) => k.chars().filter(char::is_ascii_alphanumeric).collect(), None => String::new() };
    format!("{h:08x}.{}", if ext.is_empty() { "img" } else { &ext })
}
/// Every picture a state names.
fn names(v: &Value, out: &mut Vec<Value>) { match v { Value::Object(m) => match m.get("image") { Some(i) if m.len() == 1 && i.is_string() => out.push(json!({ "id": i })), _ => m.values().for_each(|v| names(v, out)) }, Value::Array(l) => l.iter().for_each(|v| names(v, out)), _ => {} } }

impl App {
    /// A picture becomes a file; the state keeps its name.
    pub fn keep_picture(&mut self, url: &str) -> Value {
        let id = name(url);
        // Files that nothing names are thrown away then: what isn't saved yet has to be told too.
        let mut l = vec![json!({ "id": id, "dataUrl": url })]; let mut v = json!({}); self.model.write(&mut v); names(&v, &mut l); names(&self.set, &mut l);
        if let Some(d) = &self.dialog { if let Some((_, i)) = &d.icon { names(i, &mut l); } }
        if tv_core::files::write_images(&json!(l)).as_array().is_some_and(|w| w.iter().any(|w| *w == id)) { json!({ "image": id }) } else { json!(url) }
    }
    /// The picture behind a tab, if there is one.
    pub fn back_of(&mut self, tab: &str, area: Rect) -> Option<Rc<Back>> {
        let mode = self.set["backgroundMode"].as_str()?;
        let all = part(&self.set["backgroundOpacity"], 0.85);
        let (src, rect, thick) = match mode {
            "global" => (&self.set["globalBackgroundImage"], self.full_rect(), all),
            "per-workspace" => { let w = self.model.now()?; (w.raw.get("bgImage")?, self.full_rect(), part(w.raw.get("bgOpacity").unwrap_or(&Value::Null), all)) }
            "per-tab" => { let w = self.model.now()?; (w.tab(tab)?.raw.get("bgImage")?, area, part(w.raw.get("bgOpacity").unwrap_or(&Value::Null), all)) }
            _ => return None,
        };
        if rect.w <= 0 || rect.h <= 0 { return None; }
        let id = src["image"].as_str().or(src.as_str()).filter(|s| !s.is_empty())?;
        let bg = self.theme.bg; let tail = &id[..id.floor_char_boundary(400)];
        let key = format!("{tail} {} {rect:?} {thick} {bg:x}", id.len());
        if let Some(b) = self.backs.iter().find(|b| b.key == key) { return Some(b.clone()); }
        let pic = crate::pics::load(src)?.sized(rect.w, rect.h, false);
        let px = pic.px.chunks_exact(4).map(|p| mix(bg, (p[0] as Rgb) << 16 | (p[1] as Rgb) << 8 | p[2] as Rgb, (1.0 - thick as f32) * p[3] as f32 / 255.0)).collect();
        let b = Rc::new(Back { id: { use std::hash::{Hash, Hasher}; let mut h = std::hash::DefaultHasher::new(); (&key, rect.w, rect.h).hash(&mut h); h.finish() }, key, rect, px });
        if self.backs.len() >= 6 { self.backs.remove(0); }
        self.backs.push(b.clone()); Some(b)
    }
    pub fn back_file(&mut self, what: File, p: &std::path::Path) {
        let Some(s) = crate::pics::address(p, 2560) else { return self.say("This file isn't a picture") };
        let s = self.keep_picture(&s); self.set_back(&what, Some(s));
    }
    pub fn unback(&mut self, what: &File) { self.set_back(what, None); }
    fn set_back(&mut self, what: &File, s: Option<Value>) {
        let all = self.set["backgroundOpacity"].clone();
        match what {
            File::TabBack(t) => if let Some(t) = self.model.of_tab(t).and_then(|w| w.holder(t)).and_then(|g| g.tabs.iter_mut().find(|x| x.id == *t)) { match s { Some(s) => t.set("bgImage", s), None => { t.raw.remove("bgImage"); } } },
            File::WsBack(w) => if let Some(w) = self.model.ws.iter_mut().find(|x| x.id == *w) { match s { Some(s) => { w.raw.insert("bgImage".into(), s); if all.is_number() { w.raw.insert("bgOpacity".into(), all); } } None => { w.raw.remove("bgImage"); w.raw.remove("bgOpacity"); } } },
            File::Back => self.choose("globalBackgroundImage", s.unwrap_or(json!(""))), File::ChatBack => self.choose("chatBackgroundImage", s.unwrap_or(json!(""))),
            _ => {}
        }
        self.all = true; self.touch();
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn names() {
        // As the original's own functions name them (node: fnv1a and imgRefId of app.js).
        assert_eq!([super::name("data:image/png;base64,AAAA"), super::name("data:image/svg+xml;base64,é"), super::name("data:,x")].join(" "), include_str!("../assets/names.txt").trim());
    }
}
