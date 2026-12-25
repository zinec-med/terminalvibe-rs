//! The live parts of replies: charts and forms (OpenUI), laid-out HTML, diagrams, formulas. The original's own code draws them
//! (assets/blocks.html and .z), in a page of the browser engine that is there only while a reply has one. Charts, forms and HTML are
//! shown from that page, each at its place in the chat; diagrams and formulas become pictures, which are kept.
use crate::app::{App, Hit};
use crate::chat::On;
use crate::flow::{Kind, Lay, Live, Op};
use crate::paint::{Canvas, Rect};
use crate::sheet::{Pen, Sheet};
use crate::theme::mix;
use crate::{tell, Ev};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tv_core::http::{Reply, Request};
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

pub const PAGE: &str = "#blocks";
/// As high as the page gets, in points: what is more than that is not drawn.
const MOST: f32 = 8000.0;
fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
pub fn hash(kind: &str, src: &str) -> u64 { use std::hash::{Hash, Hasher}; let mut h = std::hash::DefaultHasher::new(); (kind, src).hash(&mut h); h.finish() & 0xffff_ffff_ffff }

/// Where the page finds itself and what it draws with. The same address each time if it can be: the browser keeps things by that.
fn base() -> Option<&'static str> {
    static AT: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    AT.get_or_init(|| {
        let l = std::net::TcpListener::bind(("127.0.0.1", 47653)).or_else(|_| std::net::TcpListener::bind(("127.0.0.1", 0))).ok()?; let key = tv_core::util::random36(24); let at = format!("http://127.0.0.1:{}/{key}/", l.local_addr().ok()?.port()); let own = format!("/{key}/b/");
        std::thread::spawn(move || tv_core::http::serve(l, 48 << 20, move |q, _| match q.path().strip_prefix(&own) { Some(p) => Some(serve(p, &q)), None => Some(Reply::new(404, "text/plain", "")) })); Some(at)
    }).as_deref()
}
/// How the page has them: which picture of it this is, and where each is and how high (points).
struct Plan { gen: u32, h: f32, at: HashMap<u64, (f32, f32)> }
/// A block near what shows: in which chat, how wide, and whether its form is over.
#[derive(Clone, PartialEq)] pub struct Near { pub id: u64, pub kind: Kind, pub src: Rc<str>, pub w: i32, pub near: bool, pub lock: bool }
#[derive(Default)] pub struct Blocks {
    ready: bool, want: Vec<String>, plans: VecDeque<Plan>, told: String, size: (f32, f32), rest: Option<Instant>,
    /// By chat: what it has. By block: how high it is; -1: it is not one.
    pub near: HashMap<String, Vec<Near>>, pub tall: HashMap<u64, f32>,
    /// Pictures that are being drawn: which chats wait for them.
    drawing: HashMap<String, (Rc<str>, Vec<String>)>,
    /// Where each was painted last, and what of it shows. Which one the mouse is on. Whether the user types in one, and has typed in any.
    pub shown: Vec<(String, u64, Rect, Rect)>, pub at: Option<(String, u64)>, pub typing: bool, used: bool, pub failed: bool, pub dirty: bool,
    /// A block in a window of its own: its chat, itself, how wide, its title.
    pub big: Option<(String, Near, String)>,
    /// What showed when the page was closed because nobody used it: it stays on the screen.
    still: Option<(crate::web::Picture, Plan)>, frozen: bool, touched: Option<Instant>,
}
/// By this its chat's name differs from the others.
const BIG: &str = "\u{1}big";

/// A part of the original's code or style.
pub fn asset(n: &str) -> Option<Vec<u8>> { unpack(include_bytes!("../assets/blocks.z"), n) }
/// The fonts, by the names the original's style has for them.
pub fn font(n: &str) -> Option<Vec<u8>> { let r = serve(&if n.starts_with("lucide") { n.to_owned() } else { format!("fonts/{n}") }, &Request { method: "GET".into(), target: String::new(), headers: Default::default(), body: vec![] }); (r.status == 200).then_some(r.body) }
pub fn unpack(b: &[u8], n: &str) -> Option<Vec<u8>> {
    let mut i = 2; let mut at = 0; let mut found = None;
    for _ in 0..u16::from_le_bytes([b[0], b[1]]) { let l = b[i] as usize; let name = &b[i + 1..i + 1 + l]; let z = u32::from_le_bytes(b[i + 1 + l..i + 5 + l].try_into().ok()?) as usize; if name == n.as_bytes() { found = Some((at, z)); } at += z; i += 5 + l; }
    let (at, z) = found?; miniz_oxide::inflate::decompress_to_vec(&b[i + at..i + at + z]).ok()
}
/// What the page asks for, and what it tells.
pub fn serve(p: &str, q: &Request) -> Reply {
    let none = || Reply::new(404, "text/plain", ""); let given = || q.target.split_once('?').map(|x| unquoted(x.1)).unwrap_or_default();
    let text = |v: Value| match v.as_str() { Some(t) => Reply::new(200, "text/plain; charset=utf-8", t), None => Reply::new(404, "text/plain", "") };
    match p {
        "" => Reply::new(200, "text/html; charset=utf-8", include_str!("../assets/blocks.html")),
        "say" => { if let Ok(v) = serde_json::from_slice(&q.body) { tell(Ev::Chat(String::new(), "blocks", v)); } Reply::new(204, "text/plain", "") }
        "fonts/GeistSans.woff2" => Reply::new(200, "font/ttf", &include_bytes!("../../ui/assets/GeistSans.ttf")[..]), "fonts/GeistSans-Medium.woff2" => Reply::new(200, "font/ttf", &include_bytes!("../../ui/assets/GeistSans-Medium.ttf")[..]),
        "fonts/GeistSans-Semibold.woff2" => Reply::new(200, "font/ttf", &include_bytes!("../../ui/assets/GeistSans-Semibold.ttf")[..]), "fonts/GeistMono.woff2" => Reply::new(200, "font/ttf", &include_bytes!("../../ui/assets/GeistMono.ttf")[..]),
        "lucide.woff2" => miniz_oxide::inflate::decompress_to_vec(include_bytes!("../../ui/assets/lucide.z")).map_or_else(|_| none(), |b| Reply::new(200, "font/ttf", b)),
        "preview" => text(tv_core::net::preview_image(&given())), "search" => text(tv_core::net::image_search(&given())),
        // Only pictures: nothing else of the computer gets into the page.
        "file" => { let p = given(); let p = match p.strip_prefix("~/") { Some(r) => tv_core::util::home().join(r), None => p.into() }; let kind = match p.extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref() { Some("png") => "image/png", Some("jpg" | "jpeg") => "image/jpeg", Some("gif") => "image/gif", Some("webp") => "image/webp", Some("avif") => "image/avif", Some("bmp") => "image/bmp", Some("svg") => "image/svg+xml", _ => return none() };
            match std::fs::metadata(&p).ok().filter(|m| m.is_file() && m.len() < 32 << 20).and_then(|_| std::fs::read(&p).ok()) { Some(b) => Reply::new(200, kind, b), None => none() } }
        p => match asset(p) { Some(b) => Reply::new(200, match p.rsplit('.').next() { Some("js") => "text/javascript; charset=utf-8", Some("css") => "text/css; charset=utf-8", _ => "font/woff2" }, b).with("Cache-Control", "max-age=86400"), None => none() },
    }
}

impl Lay<'_> {
    /// A live block where the pen is. False: it is none, or it can't be drawn here.
    pub fn live(&mut self, kind: Kind, src: &str, x: f32, w: f32) -> bool {
        if self.pics.no_live { return false; } let id = hash(kind.name(), src); let wide = (w / self.k).round().max(1.0) as i32;
        let l = self.pics.live.entry(id).or_insert_with(|| Live { kind, src: src.into(), w: wide, h: None }); l.w = wide; if l.h.is_some_and(|h| h < 0.0) { return false; }
        let h = (l.h.unwrap_or(120.0) * self.k).round() as i32; let r = Rect::new(x.round() as i32, self.y.round() as i32, w.round() as i32, h); self.p.ops.push(Op::Live(r, id)); self.p.live.push((r, id)); self.y = r.y as f32 + h as f32; true
    }
    /// A diagram or a formula: a picture that is drawn once. None: it comes later. An error: it can't be drawn.
    pub fn drawn(&mut self, kind: &str, src: &str, size: f32, c: u32) -> Result<Option<(Rc<str>, f32, f32, f32)>, ()> {
        if self.pics.no_live { return Err(()); } let key: Rc<str> = format!("\u{1}{kind}\u{1}{size}\u{1}{c:06x}\u{1}{src}").into();
        match self.pics.all.get(&key) { Some(None) => Err(()), Some(Some(_)) => Ok(self.pics.sizes.get(&key).map(|s| (key.clone(), s.0, s.1, s.2))), None => { if !self.pics.want.contains(&key) { self.pics.want.push(key.clone()); } Ok(None) } }
    }
    /// A block of code that is a picture: that, or the code. It moves with the mouse, and grows with the wheel.
    pub fn figure(&mut self, kind: &str, tag: &str, text: &str, x: f32, w: f32, key: &str, open: &dyn Fn(&str) -> bool) {
        let k = self.k; let fold = format!("{key}:code"); let y0 = self.y; let code = open(&fold);
        let plain = kind == "svg" && !["<text", "<foreignObject", "<style", "<image", "<use", "currentColor"].iter().any(|t| text.contains(t)); let size = plain.then(|| crate::pics::svg_size(text)).flatten();
        let got = if let Some((pw, ph)) = size { let src: Rc<str> = format!("data:image/svg+xml;base64,{}", tv_core::util::b64(text.as_bytes())).into(); match self.pics.all.get(&src) { Some(None) => Err(()), Some(Some(_)) => Ok(Some((src, pw, ph, 0.0))), None => { if !self.pics.want.contains(&src) { self.pics.want.push(src); } Ok(None) } } } else { self.drawn(kind, text, 13.0, self.t.fg) };
        let Ok(got) = got else { return self.code(tag, text, x, w, key) };
        if code { self.code(tag, text, x, w, key); } else {
            let one = self.z(1.0).max(1); let pad = 13.0 * k; let (pw, ph) = got.as_ref().map_or((0.0, 60.0 * k), |g| { let s = ((w - 2.0 * pad) / (g.1 * k)).min(360.0 / g.2); let s = if kind == "mermaid" { s } else { s.min(1.0) }; (g.1 * k * s, g.2 * k * s) }); let _ = one;
            let r = Rect::new(x as i32, self.y as i32, w as i32, (ph + 2.0 * pad) as i32); self.p.ops.push(Op::Round(r, 16.0 * k, self.t.surface)); if let Some(g) = got { self.p.ops.push(Op::Fig { r: Rect::new(r.x + pad as i32, r.y + pad as i32, r.w - 2 * pad as i32, r.h - 2 * pad as i32), w: pw as i32, h: ph as i32, src: g.0, key: key.into() }); self.p.hits.push((r, crate::flow::Do::Act("pan", key.into()))); } self.p.ops.push(Op::Frame(r, 16.0 * k, self.t.line)); self.y += r.h as f32;
        }
        let r = Rect::new(x as i32, y0 as i32, w as i32, (self.y - y0) as i32); let b = Rect::new(r.x + r.w - self.z(30.0), r.y + self.z(6.0), self.z(24.0), self.z(24.0)); let step = self.z(28.0);
        if code { // its own copy button makes room
            self.p.ops.pop(); self.p.hits.pop(); self.p.tips.pop();
        }
        self.tool(r, Rect { x: b.x - step, ..b }, "copy", 13.0, "Copy code", crate::flow::Do::Copy(text.into())); self.tool(r, b, if code { "eye" } else { "code" }, 13.0, if code { "Preview" } else { "Show code" }, crate::flow::Do::Fold(fold));
        if !code { let y = r.y + r.h - self.z(30.0); for (i, (n, tip, what)) in [("corners-in", "Reset view", "reset"), ("magnifying-glass-plus", "Zoom in", "in"), ("magnifying-glass-minus", "Zoom out", "out")].into_iter().enumerate() { self.tool(r, Rect { x: b.x - i as i32 * step, y, ..b }, n, 13.0, tip, crate::flow::Do::Act("figure", format!("{what}:{key}"))); } }
    }
    /// What the user answered in a form: a label over quiet pills, or over a text.
    pub fn answers(&mut self, src: &str, x: f32, w: f32) {
        let k = self.k; let rows = rows(src); if rows.is_empty() { return; } let (bg, fg) = (self.t.bg, self.t.fg);
        self.y += 10.0 * k; let one = self.z(1.0).max(1); self.p.ops.push(Op::Fill(Rect::new(x as i32, self.y as i32, w as i32, one), self.t.line)); self.y += one as f32;
        for (label, text) in rows {
            self.y += 10.0 * k; let look = crate::flow::Look { size: 11.5, lh: 15.0, weight: crate::font::REGULAR, c: self.t.dim, sent: true }; let line = |t: &str| vec![crate::md::Span { text: t.into(), style: Default::default() }]; self.rich(&line(&label), x, w, look); self.br(); self.y += 4.0 * k;
            let parts: Vec<&str> = if text.contains('\n') { vec![] } else { text.split(", ").map(str::trim).filter(|p| !p.is_empty()).collect() };
            if !parts.is_empty() && parts.iter().all(|p| p.chars().count() <= 48) {
                let mut at = x; let h = 20.0 * k; for p in parts { let n = self.width(p, crate::font::REGULAR, 11.5 * k) + 14.0 * k; if at > x && at + n > x + w { at = x; self.y += h + 4.0 * k; } self.p.ops.push(Op::Round(Rect::new(at as i32, self.y as i32, n.min(w) as i32, h as i32), 6.0 * k, mix(bg, fg, 0.22))); let b = self.base(self.y + 2.0 * k, 16.0, 11.5, false); self.fit(at + 7.0 * k, b, w - 14.0 * k, p, crate::font::REGULAR, 11.5, fg); at += n + 4.0 * k; } self.y += h;
            } else {
                let at = self.p.ops.len(); let y = self.y; self.y += 6.0 * k; for l in text.lines() { self.rich(&line(l), x + 9.0 * k, w - 18.0 * k, crate::flow::Look { size: 12.5, lh: 18.0, weight: crate::font::REGULAR, c: fg, sent: true }); self.br(); } self.y += 6.0 * k; self.p.ops.insert(at, Op::Round(Rect::new(x as i32, y as i32, w as i32, (self.y - y) as i32), 10.0 * k, answer(self.t)));
            }
        }
    }
}
/// The ground of an answer in words. Its box is as wide as the message, which gets as wide as its words.
pub fn answer(t: &crate::theme::Theme) -> u32 { mix(t.bg, t.fg, 0.14) }
/// A form's answers as they are read: from what its button sent.
fn rows(src: &str) -> Vec<(String, String)> {
    let Ok(a) = serde_json::from_str::<Value>(src) else { return vec![] }; let s = |v: &Value| match v { Value::String(s) => s.trim().to_owned(), Value::Null => String::new(), Value::Array(l) => l.iter().map(|v| v.as_str().map_or(v.to_string(), Into::into)).collect::<Vec<_>>().join(", "), v => v.to_string() };
    let of = |v: &Value| -> Vec<(String, String)> { v.as_object().into_iter().flatten().map(|(k, v)| (k.clone(), s(v))).collect() };
    let mut l: Vec<(String, String)> = match a["answers"].as_array().filter(|l| !l.is_empty()) { Some(l) => l.iter().filter(|r| r.is_array()).map(|r| (s(&r[0]), s(&r[1]))).collect(), None => of(&a["values"]) }; if l.is_empty() { l = of(&a["context"]); } l.retain(|r| !r.1.is_empty()); l
}
fn unquoted(t: &str) -> String { let b = t.as_bytes(); let (mut o, mut i) = (vec![], 0); while i < b.len() { match (b[i], b.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok())) { (b'%', Some(c)) => { o.push(c); i += 3; } (c, _) => { o.push(c); i += 1; } } } String::from_utf8_lossy(&o).into_owned() }

fn folder() -> std::path::PathBuf { tv_core::util::config_dir().join("cache").join("drawn") }
fn kept(key: &str) -> std::path::PathBuf { folder().join(format!("{:012x}", hash("", key))) }
/// A picture that was drawn before: its size in points, where its line of text is, and itself.
fn keep_read(key: &str) -> Option<((f32, f32, f32), crate::pics::Pic)> { let b = std::fs::read(kept(key)).ok()?; let i = b.iter().position(|c| *c == b'\n')?; let v: Value = serde_json::from_slice(&b[..i]).ok()?; let n = |k: &str| v[k].as_f64().unwrap_or(0.0) as f32; Some(((n("w"), n("h"), n("base")), crate::pics::decode(&b[i + 1..])?)) }
fn keep(key: &str, v: &Value, png: &[u8]) {
    let d = folder(); let _ = std::fs::create_dir_all(&d); let mut b = json!({ "w": v["w"], "h": v["h"], "base": v["base"] }).to_string().into_bytes(); b.push(b'\n'); b.extend_from_slice(png); let _ = std::fs::write(kept(key), b);
    let mut l: Vec<_> = std::fs::read_dir(&d).into_iter().flatten().flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect(); if l.len() > 400 { l.sort(); for x in &l[..l.len() - 300] { let _ = std::fs::remove_file(&x.1); } }
}

impl App {
    /// A picture to be drawn: kept from before, or the page draws it.
    pub fn draw_pic(&mut self, chat: &str, key: &Rc<str>) {
        if let Some((s, p)) = keep_read(key) { return self.drawn_came(chat, key, Some((s, p))); }
        let id = format!("{:012x}", hash("", key)); let d = self.blocks.drawing.entry(id.clone()).or_insert_with(|| (key.clone(), vec![])); if !d.1.iter().any(|c| c == chat) { d.1.push(chat.into()); } if d.1.len() > 1 { return; }
        let p: Vec<&str> = key.splitn(5, '\u{1}').collect(); let js = format!("draw({})", json!({ "id": id, "kind": match p[1] { "mermaid" => "mermaid", "svg" => "svg", _ => "math" }, "block": p[1] == "block", "size": p[2].parse::<f32>().unwrap_or(14.0), "color": format!("#{}", p[3]), "k": (self.scale * 1.5).max(2.0), "src": p[4] }));
        if !self.blocks_do(js) { for c in self.blocks.drawing.remove(&id).map(|d| d.1).unwrap_or_default() { self.drawn_came(&c, key, None); } }
    }
    fn drawn_came(&mut self, chat: &str, key: &Rc<str>, p: Option<((f32, f32, f32), crate::pics::Pic)>) { let (s, p) = p.map_or((None, None), |(s, p)| (Some(s), Some(p))); if let (Some(s), Some(c)) = (s, self.chats.get_mut(chat)) { c.pics.sizes.insert(key.clone(), s); } self.chat_pic(chat, key, p); }
    /// A script in the page, which is opened for it. False: there is no engine.
    fn blocks_do(&mut self, js: String) -> bool {
        if self.web.page(PAGE).is_some_and(|p| p.failed.is_some()) { self.web.close(PAGE); }
        if self.web.page(PAGE).is_none() {
            let b = &mut self.blocks; b.ready = false; b.frozen = false; b.plans.clear(); b.told.clear(); b.want.clear(); b.size = (64.0, 64.0); let Some(at) = base() else { return false }; let k = self.scale; let z = self.z(64.0);
            if self.web.show(PAGE, &format!("{at}b/"), z, z, k).is_err() { self.web.close(PAGE); self.blocks.failed = true; return false; }
        }
        self.blocks.rest = None; if self.blocks.ready { self.web.run(PAGE, 1, &format!("void ({js})")); } else { self.blocks.want.push(js); } self.web.keep = true; self.web.again(); true
    }
    /// The page is on the screen, or draws something.
    pub fn blocks_seen(&self) -> bool { !self.blocks.drawing.is_empty() || !self.blocks.ready || self.blocks.near.values().flatten().any(|n| n.near) }
    /// After painting: what the page should have now.
    pub fn blocks_sync(&mut self) {
        if !std::mem::take(&mut self.blocks.dirty) { return; }
        let open: HashSet<String> = self.hits.iter().filter_map(|h| match &h.1 { Hit::Chat(c, On::Body) => Some(c.clone()), _ => None }).collect(); self.blocks.near.retain(|c, l| open.contains(c) && !l.is_empty()); self.blocks.shown.retain(|s| open.contains(&s.0) || s.0.ends_with(BIG)); if self.sheet.is_none() { self.blocks.big = None; self.blocks.shown.retain(|s| !s.0.ends_with(BIG)); }
        if self.blocks.near.is_empty() {
            if self.web.page(PAGE).is_none() { self.web.keep = false; return; } if !self.blocks.told.is_empty() { self.blocks.told.clear(); } self.web.keep = self.blocks_seen(); self.web.again();
            if self.blocks.drawing.is_empty() && self.blocks.rest.is_none() { self.blocks.rest = Some(Instant::now() + Duration::from_secs(if self.blocks.used { 1800 } else { 30 })); } return;
        }
        self.blocks.rest = None; let t = &self.theme; let c = |c: u32| format!("#{c:06x}"); let light = !crate::theme::dark(t.bg);
        let mut css = format!("--bg:{};--fg:{};--cursor:{};--selection:{};--accent:{};--ws-active-strip:{2};--accent-dim:{}26;", c(t.bg), c(t.fg), c(t.cursor), c(t.selection), c(t.accent), c(t.accent)); for (i, n) in ["red", "green", "yellow", "blue", "magenta", "cyan"].iter().enumerate() { css += &format!("--ansi-{n}:{};", c(t.palette[9 + i])); }
        let mut done = HashSet::new(); let mut l = vec![]; let mut chats: Vec<&String> = self.blocks.near.keys().collect(); chats.sort();
        for chat in chats { let cwd = self.chat_cwd(chat); for n in &self.blocks.near[chat] { if done.insert(n.id) { l.push(json!({ "id": format!("{:012x}", n.id), "kind": n.kind.name(), "src": &*n.src, "w": n.w, "near": n.near, "lock": n.lock, "cwd": cwd })); } } }
        if let Some((chat, n, _)) = &self.blocks.big { l.push(json!({ "id": format!("{:012x}", n.id), "kind": n.kind.name(), "src": &*n.src, "w": n.w, "near": true, "lock": false, "cwd": self.chat_cwd(chat) })); }
        let wide = self.blocks.near.values().flatten().chain(self.blocks.big.as_ref().map(|b| &b.1)).map(|n| n.w).max().unwrap_or(64) as f32; let v = json!({ "list": l, "css": css, "light": light, "still": !self.animates() }).to_string();
        if self.blocks.frozen { if v == self.blocks.told { return; } self.blocks.frozen = false; }
        if v != self.blocks.told { self.blocks.touched = Some(Instant::now()); if !self.blocks_do(format!("set({v})")) { for n in self.blocks.near.values().flatten() { self.blocks.tall.insert(n.id, -1.0); } let ids: Vec<String> = self.blocks.near.keys().cloned().collect(); self.blocks.near.clear(); for id in ids { if let Some(c) = self.chats.get_mut(&id) { c.pics.no_live = true; c.laid.forget(); c.stale = true; c.news = true; } } return; } self.blocks.told = v; }
        self.blocks.size.0 = wide; self.blocks_size(); self.web.keep = self.blocks_seen(); self.web.again();
    }
    fn blocks_size(&mut self) { let (w, h) = self.blocks.size; let (w, h) = (self.z(w), self.z(h.clamp(64.0, MOST))); let k = self.scale; let _ = self.web.show(PAGE, "", w, h, k); }
    /// When to look whether the page can go.
    pub fn blocks_rest(&self) -> Option<Instant> { self.blocks.rest.or(self.freezes()) }
    /// Nobody has used what shows for a while: a picture of it does, and the engine's memory is free.
    fn freezes(&self) -> Option<Instant> { let b = &self.blocks; if b.frozen || b.typing || b.used || b.big.is_some() || !b.drawing.is_empty() || b.near.is_empty() || !b.ready { return None; } Some(b.touched? + Duration::from_secs(45)) }
    fn freeze(&mut self) {
        let Some((p, q)) = self.page_plan() else { self.blocks.touched = Some(Instant::now()); return }; let mut px = vec![0u32; (p.w * p.h) as usize]; p.draw(&mut px, p.w, 0, 0, Rect::new(0, 0, p.w, p.h));
        let still = (crate::web::Picture::own(p.w, p.h, px), Plan { gen: q.gen, h: q.h, at: q.at.clone() }); self.blocks.still = Some(still); let told = std::mem::take(&mut self.blocks.told); self.web.close(PAGE); let b = &mut self.blocks; (b.ready, b.frozen, b.told) = (false, true, told); b.plans.clear(); self.web.keep = false;
    }
    pub fn blocks_end(&mut self) { if self.freezes().is_some_and(|t| t <= Instant::now()) { self.freeze(); } if self.blocks.rest.is_some_and(|t| t <= Instant::now()) { self.blocks.rest = None; self.web.close(PAGE); let b = &mut self.blocks; (b.ready, b.used, b.typing, b.at, b.still) = (false, false, false, None, None); b.plans.clear(); b.told.clear(); } }

    /// Which arrangement the page's picture shows: a mark in its corner says it.
    fn planned(&self) -> Option<(&crate::web::Picture, &Plan)> { self.page_plan().or(self.blocks.still.as_ref().map(|s| (&s.0, &s.1))) }
    fn page_plan(&self) -> Option<(&crate::web::Picture, &Plan)> { let p = self.web.page(PAGE)?.pic.as_ref()?; let c = p.at(1, 1)?; (c & 0xff == 165).then_some(())?; let g = c >> 8 & 0xffff; Some((p, self.blocks.plans.iter().rev().find(|p| p.gen == g)?)) }
    /// The picture that a block is in, for painting.
    pub fn block_pic(&self) -> Option<&crate::web::Picture> { Some(self.planned()?.0) }
    /// A block's place in the page's picture, in pixels.
    pub fn block_at(&self, id: u64) -> Option<Rect> { let p = self.planned()?.1.at.get(&id).filter(|p| p.0 >= 0.0 && p.1 > 0.0)?; let k = self.scale; Some(Rect::new(0, (p.0 * k).round() as i32, i32::MAX / 4, (p.1 * k).round() as i32)) }
    /// A picture in another size comes, and is often empty at first: until it isn't, the last one shows.
    pub fn blocks_keep(&mut self, id: &str) { if id != PAGE { return; } let Some(q) = self.page_plan().map(|(_, q)| Plan { gen: q.gen, h: q.h, at: q.at.clone() }) else { return }; if let Some(p) = self.web.pages.get_mut(PAGE).and_then(|p| p.pic.take()) { self.blocks.still = Some((p, q)); } }
    /// What the engine says of the page: it has painted, or it is gone.
    pub fn blocks_web(&mut self, is: &str) {
        match is { "paint" | "picture" => { if self.page_plan().is_some() && self.blocks.still.take().is_some() && self.hover == Hit::Page(PAGE.into()) { self.to_page(PAGE, "move", json!({})); } if self.blocks.big.is_some() { self.all = true; } if let Some(p) = self.web.pages.get_mut(PAGE) { p.news.clear(); } let l: HashSet<String> = self.blocks.shown.iter().map(|s| s.0.clone()).chain(self.blocks.near.keys().cloned()).collect(); for c in l { if let Some(c) = self.chats.get_mut(&c) { c.news = true; } } }
            "gone" | "failed" => { self.web.close(PAGE); let b = &mut self.blocks; b.ready = false; b.told.clear(); b.plans.clear(); b.typing = false; for (_, (key, l)) in std::mem::take(&mut b.drawing) { for c in l { self.drawn_came(&c, &key, None); } } self.all = true; } _ => {} }
    }
    /// The block under the mouse: the page's place is counted from it.
    pub fn block_rect(&self) -> Option<Rect> { let (chat, id) = self.blocks.at.as_ref()?; let r = self.blocks.shown.iter().find(|s| s.0 == *chat && s.1 == *id)?.2; let b = self.block_at(*id)?; Some(Rect::new(r.x, r.y - b.y, r.w, r.h + b.y)) }
    pub fn block_under(&mut self) { if matches!(self.drag, Some(crate::app::Drag::Page(..))) { return; } let (x, y) = self.pointer(); if let Some(s) = self.blocks.shown.iter().rev().find(|s| s.3.has(x, y)) { self.blocks.at = Some((s.0.clone(), s.1)); self.blocks_touch(); } }
    /// It is used: the page is there, or comes back.
    fn blocks_touch(&mut self) { let b = &mut self.blocks; b.touched = Some(Instant::now()); if b.frozen { b.told.clear(); b.dirty = true; } }

    /// What the page itself tells.
    pub fn blocks_said(&mut self, v: Value) {
        let id = u64::from_str_radix(st(&v, "id"), 16).unwrap_or(0); let chat = self.blocks.near.iter().find(|(_, l)| l.iter().any(|n| n.id == id)).map(|x| x.0.clone()).or_else(|| self.blocks.at.as_ref().map(|a| a.0.trim_end_matches(BIG).to_owned())).unwrap_or_default();
        if self.blocks.big.is_some() && matches!(st(&v, "is"), "link" | "run" | "image") { self.blocks.big = None; self.sheet = None; self.all = true; }
        match st(&v, "is") {
            "ready" => { self.blocks.ready = true; for js in std::mem::take(&mut self.blocks.want) { self.web.run(PAGE, 1, &format!("void ({js})")); } }
            "laid" => {
                let at: HashMap<u64, (f32, f32)> = v["at"].as_object().into_iter().flatten().filter_map(|(k, p)| Some((u64::from_str_radix(k, 16).ok()?, (p[0].as_f64()? as f32, p[1].as_f64()? as f32)))).collect(); let h = v["h"].as_f64().unwrap_or(64.0) as f32;
                for (id, p) in &at { if p.1 != 0.0 { self.blocks.tall.insert(*id, p.1); } }
                for (chat, l) in &self.blocks.near { let Some(c) = self.chats.get_mut(chat) else { continue }; let mut new = false; for n in l { if let (Some(p), Some(x)) = (at.get(&n.id), c.pics.live.get_mut(&n.id)) { if p.1 != 0.0 && x.h != Some(p.1) { x.h = Some(p.1); new = true; } } } if new { c.laid.forget(); c.stale = true; } c.news = true; }
                self.blocks.plans.push_back(Plan { gen: v["gen"].as_u64().unwrap_or(0) as u32, h, at }); if self.blocks.plans.len() > 12 { self.blocks.plans.pop_front(); } let h = self.blocks.plans.back().map_or(h, |p| p.h); self.blocks.size.1 = h; if !self.blocks.told.is_empty() { self.blocks_size(); }
            }
            "drawn" => { let Some((key, l)) = self.blocks.drawing.remove(st(&v, "id")) else { return }; let png = v["data"].as_str().and_then(tv_core::util::unb64); let p = png.as_ref().and_then(|b| crate::pics::decode(b)); if let (Some(b), Some(_)) = (&png, &p) { keep(&key, &v, b); }
                let n = |k: &str| v[k].as_f64().unwrap_or(0.0) as f32; for c in l { let q = p.as_ref().map(|p| ((n("w"), n("h"), n("base")), crate::pics::Pic { w: p.w, h: p.h, px: p.px.clone() })); self.drawn_came(&c, &key, q); } self.blocks.dirty = true; }
            "typing" => { self.blocks.typing = v["on"] == true; if v["on"] == true { self.blocks.used = true; } self.redraw_chat(&chat); }
            "link" => self.chat_link(&chat, st(&v, "to")), "copy" => { crate::app::set_clip(st(&v, "text").into(), false); self.say("Copied"); } "run" => self.run_code(&chat, st(&v, "text")),
            "image" => { let s = st(&v, "src"); let s = s.rsplit_once("/file?").map(|x| x.1).or(s.strip_prefix("file?")).map_or(s.to_owned(), unquoted); self.view_pics(&chat, vec![s], 0, false); }
            "send" => self.send_text(&chat, st(&v, "text")),
            "expand" => if let Some(n) = self.blocks.near.get(&chat).and_then(|l| l.iter().find(|n| n.id == id)).cloned() { let big = Near { id: hash("expand", &n.src), kind: Kind::Big, near: true, ..n }; self.blocks.big = Some((chat, big, String::new())); self.open_sheet(Box::new(Big { top: 0, tall: 0 })); }
            "titled" => { if let Some(b) = &mut self.blocks.big { b.2 = st(&v, "text").into(); self.all = true; } }
            _ => {}
        }
    }
    /// Give the agent a message, as if it was typed; it waits while the agent works.
    pub fn send_text(&mut self, id: &str, text: &str) {
        let Some(c) = self.chats.get_mut(id) else { return }; let busy = c.work().is_some() || c.starting.is_some() || c.sending; c.stick = true; let m = json!({ "id": crate::model::uuid(), "text": text, "typed": text, "files": [], "at": crate::chat::now(), "after": crate::chat::now() });
        if busy { self.chat_set(id, |c| { let o = c.as_object_mut().unwrap(); if !o.get("queuedMessages").is_some_and(|q| q.as_array().is_some_and(|q| !q.is_empty())) { o.remove("queuePaused"); o.insert("queuedMessages".into(), json!([])); } o["queuedMessages"].as_array_mut().unwrap().push(m); }); self.redraw_chat(id); } else { self.deliver(id, m, false, false); }
    }
    pub fn block_hits(&self, chat: &str) -> Vec<(Rect, Hit)> { self.blocks.shown.iter().filter(|s| s.0 == chat).map(|s| (s.3, Hit::Page(PAGE.into()))).collect() }
    pub fn block_menu(&mut self) { if let Some((c, _)) = self.blocks.at.clone() { self.chat_right(&c, &On::Body); } }
}
/// Laid-out HTML in a window of its own, as large as the program's allows.
struct Big { top: i32, tall: i32 }
impl Sheet for Big {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let Some((chat, n, title)) = a.blocks.big.clone() else { return }; let one = p.one();
        let w = z(1200.0).min(a.size.0 - z(48.0)); let wide = ((w - 2 * one) as f32 / k - 40.0).round() as i32; if n.w != wide { if let Some(b) = &mut a.blocks.big { b.1.w = wide; } a.blocks.dirty = true; }
        let at = a.block_at(n.id); let high = at.map_or(z(60.0), |r| r.h); let r = p.page(a, cv, 1200.0, ((high + z(49.0) + z(40.0)) as f32 / k) + 2.0, 24.0);
        let title = crate::flow::cut(cv.fonts, if title.is_empty() { "HTML" } else { &title }, crate::font::SEMIBOLD, 15.0 * k, (r.w - z(80.0)) as f32); cv.text(r.x + z(21.0), r.y + z(30.0), &title, crate::font::SEMIBOLD, 15.0 * k, t.fg); let x = Rect::new(r.x + r.w - z(41.0), r.y + z(11.0), z(28.0), z(28.0)); p.button(a, cv, x, crate::icons::icon("x"), 1, false);
        cv.fill(Rect::new(r.x + one, r.y + z(49.0), r.w - 2 * one, one), t.line); let body = Rect::new(r.x + one, r.y + z(50.0), r.w - 2 * one, r.h - z(50.0) - one); self.tall = (high + z(40.0) - body.h).max(0); self.top = self.top.clamp(0, self.tall);
        if let Some(at) = at { let q = Rect::new(body.x + z(20.0), body.y + z(20.0) - self.top, z(n.w as f32), at.h); let part = q.cut(&body); if let Some(p) = a.block_pic() { p.paint(cv, q.x, q.y - at.y, part); } let id = format!("{chat}{BIG}"); a.blocks.shown.retain(|s| s.0 != id); a.blocks.shown.push((id, n.id, q, part)); a.hits.push((part, Hit::Sheet(2))); }
        cv.bar(body, self.top, self.tall, k, t.fg); p.edge(cv, r);
    }
    fn click(&mut self, a: &mut App, part: u32, n: u8) -> bool { if part == 1 { a.blocks.big = None; a.blocks.dirty = true; return false; } if part == 2 && a.big_at() { a.to_page(PAGE, "press", json!({ "b": 0, "n": n })); a.to_page(PAGE, "press", json!({ "b": 0, "n": n, "up": true })); } true }
    fn key(&mut self, a: &mut App, e: &KeyEvent, _m: ModifiersState) -> bool { match &e.logical_key { Key::Named(NamedKey::Escape) => { a.blocks.big = None; a.blocks.dirty = true; return false; } Key::Named(n @ (NamedKey::ArrowDown | NamedKey::ArrowUp)) => self.wheel(a, if *n == NamedKey::ArrowDown { -40 } else { 40 }), Key::Named(n @ (NamedKey::PageDown | NamedKey::PageUp)) => self.wheel(a, if *n == NamedKey::PageDown { -400 } else { 400 }), _ => {} } true }
    fn hover(&mut self, a: &mut App, part: u32) { self.roams(a, part); }
    fn roams(&mut self, a: &mut App, part: u32) -> bool { if part == 2 && a.big_at() { a.to_page(PAGE, "move", json!({})); } false }
    fn cursor(&self, a: &App, part: u32) -> u8 { match part { 2 => if a.web.page(PAGE).is_some_and(|p| crate::web::cursor(p.cursor) == winit::window::CursorIcon::Pointer) { 0 } else { 2 }, 0 => 2, _ => 0 } }
    fn wheel(&mut self, _a: &mut App, by: i32) { self.top = (self.top - by).clamp(0, self.tall); }
    fn tip(&self, _a: &App, part: u32) -> Option<String> { (part == 1).then(|| "Close".into()) }
}
impl App { fn big_at(&mut self) -> bool { let Some(s) = self.blocks.shown.iter().find(|s| s.0.ends_with(BIG)) else { return false }; self.blocks.at = Some((s.0.clone(), s.1)); true } }
#[test] fn assets_are_there() { for n in ["app.css", "md.js", "openui.js", "openui.min.js", "highlight.js", "mermaid.js", "names.js", "katex.js", "katex.css", "fonts/KaTeX_Main-Regular.woff2"] { assert!(asset(n).is_some_and(|b| b.len() > 1000), "{n}"); } assert!(asset("x").is_none()); }
#[test] fn answers_are_read() {
    let r = |s| rows(s).into_iter().map(|r| format!("{}={}", r.0, r.1)).collect::<Vec<_>>().join(";");
    assert_eq!(r(r#"{"values":{"a":"x"},"answers":[["Name","Kim"],["None",""]]}"#), "Name=Kim"); assert_eq!(r(r#"{"values":{"b":["u","v"]}}"#), "b=u, v"); assert_eq!(r(r#"{"context":{"n":3}}"#), "n=3"); assert_eq!(r("no"), "");
    assert_eq!(unquoted("%2Fa%20b%"), "/a b%");
}
#[test] fn laid_out_html_is_apart() {
    use crate::md::{reply, Block}; let t = "One\n<div style=\"display:flex\"><div>a</div><div>b</div></div>\nTwo <b>x</b>";
    let b = reply(t); assert_eq!(b.len(), 3); assert!(matches!(&b[1], Block::Html(s, _) if s.ends_with("b</div></div>"))); assert!(!crate::md::parse(t).iter().any(|b| matches!(b, Block::Html(..))));
    for t in ["<div>plain</div>", "<div style=\"display:flex\">open", "`<div style=\"display:flex\">x</div>`", "```html\n<div style=\"display:flex\">x</div>\n```"] { assert!(!reply(t).iter().any(|b| matches!(b, Block::Html(..))), "{t}"); }
}
