//! The sites a reply links to: their icons, and the "Sources" window.
use crate::app::{App, Field, Hit};
use crate::font::{MEDIUM, REGULAR};
use crate::icons::icon;
use crate::logos::Logo;
use crate::md::{Block, Line};
use crate::paint::{Canvas, Rect};
use crate::sheet::{Pen, Sheet};
use crate::theme::mix;
use crate::{tell, Ev};
use regex::Regex;
use serde_json::{json, Value};
use std::sync::LazyLock;
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

fn web(l: &str) -> bool { l.starts_with("http://") || l.starts_with("https://") }
/// "https://host:port" of an address.
pub fn origin(l: &str) -> Option<&str> { let at = l.find("://")? + 3; let n = l[at..].find(|c: char| "/?#".contains(c) || c.is_whitespace()).unwrap_or(l.len() - at); (web(l) && n > 0).then(|| &l[..at + n]) }
/// How a site's icon is called among the logos.
pub fn site(l: &str) -> Option<String> { origin(l).map(|o| format!("site:{o}")) }
fn host(l: &str) -> &str { let h = origin(l).map_or(l, |o| &o[o.find("://").unwrap() + 3..]); let h = h.rsplit('@').next().unwrap_or(h); let h = h.rsplit_once(':').filter(|p| p.1.bytes().all(|b| b.is_ascii_digit())).map_or(h, |p| p.0); h.strip_prefix("www.").unwrap_or(h) }
/// A drawing in one gray with nothing around it is drawn in the text's colour. One in many grays is a picture.
pub fn plain(p: &crate::pics::Pic) -> bool {
    let px = crate::logos::fit(&p.px, p.w as usize, p.h as usize, 32); let clear = px.chunks(4).filter(|c| c[3] < 40).count();
    let (lo, hi) = px.chunks(4).filter(|c| c[3] > 200).fold((255, 0), |a, c| (c[1].min(a.0), c[1].max(a.1)));
    clear * 10 > 32 * 32 && hi.saturating_sub(lo) < 64 && !px.chunks(4).any(|c| c[3] >= 40 && c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]) > 28)
}

/// Every web page a reply names, once: address and title.
pub fn all(l: &[Block]) -> Vec<(String, String)> {
    static A: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<a\b[^>]*\bhref\s*=\s*["'](https?://[^"']+)["'][^>]*>(.*?)</a>"#).unwrap()); static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new("<[^>]*>").unwrap());
    static PICK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bRecommendation\(\s*"((?:\\.|[^"\\])*)"\s*,\s*"(https?://[^"]+)""#).unwrap()); static SET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{[^{}]*\}").unwrap());
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"["']?(title|sourceName|url)["']?\s*:\s*"((?:\\.|[^"\\])*)""#).unwrap());
    fn line(l: &Line, out: &mut Vec<(String, String)>) { let mut was: Option<&str> = None; for s in l { let to = s.style.link.as_deref().filter(|l| web(l)); if let Some(to) = to { if was == Some(to) { out.last_mut().unwrap().1 += &s.text; } else { out.push((to.into(), s.text.clone())); } } was = to; } }
    fn of(l: &[Block], out: &mut Vec<(String, String)>) {
        for b in l { match b {
            Block::Text(l) | Block::Quote(l) => l.iter().for_each(|l| line(l, out)), Block::Head(_, l) => line(l, out), Block::List(l) => l.iter().for_each(|i| line(&i.text, out)), Block::Table { rows, .. } => rows.iter().flatten().for_each(|l| line(l, out)), Block::More { title, inner, .. } => { line(title, out); of(inner, out); }
            Block::Html(s, _) => for c in A.captures_iter(s) { out.push((crate::md::entities(&c[1]), crate::md::entities(&TAG.replace_all(&c[2], "")))); },
            Block::Code { tag, text, .. } if matches!(tag.trim(), "openui" | "openui-lang") => { let un = |s: &str| serde_json::from_str::<String>(&format!("\"{s}\"")).unwrap_or_else(|_| s.into());
                let mut l: Vec<(usize, String, String)> = PICK.captures_iter(text).map(|c| (c.get(0).unwrap().start(), un(&c[2]), un(&c[1]))).collect();
                for m in SET.find_iter(text) { let g = |k: &str| NAME.captures_iter(m.as_str()).find(|c| &c[1] == k).map(|c| un(&c[2])).filter(|s| !s.is_empty()); if let Some(u) = g("url").filter(|u| web(u)) { l.push((m.start(), u, g("title").or(g("sourceName")).unwrap_or_default())); } }
                l.sort_by_key(|x| x.0); out.extend(l.into_iter().map(|x| (x.1, x.2))); }
            _ => {}
        } }
    }
    let mut found = vec![]; of(l, &mut found); let mut out: Vec<(String, String)> = vec![]; let key = |s: &str| s.trim_end_matches(['/', '#']).to_owned();
    for (u, t) in found { let t = t.split_whitespace().collect::<Vec<_>>().join(" "); let t = if t == u { String::new() } else { t }; match out.iter_mut().find(|o| key(&o.0) == key(&u)) { Some(o) => if o.1.is_empty() { o.1 = t; }, None => out.push((u, t)) } }
    out
}

impl App {
    /// Fetch the icons that something wanted to draw.
    pub fn site_icons(&mut self) {
        for o in std::mem::take(&mut self.logos.sites.want) { std::thread::spawn(move || { let p = crate::chat::api("favicon:get", &[json!(o)]).ok().and_then(|v| crate::pics::decode(&crate::pics::bytes(v.as_str()?)?)).filter(|p| p.w > 0 && p.h > 0); tell(Ev::Site(o, p)); }); }
    }
    pub fn site_came(&mut self, o: String, p: Option<crate::pics::Pic>) { if p.is_some() { for c in self.chats.values_mut() { c.news = true; } if self.sheet.is_some() { self.all = true; } } self.logos.learn_site(o, p); }
    pub fn show_sources(&mut self, chat: &str, l: Vec<(String, String)>) { if !l.is_empty() { self.open_sheet(Box::new(Sources { chat: chat.into(), l, field: Field::default(), at: 0, top: 0, tall: 0, seen: Rect::default(), follow: false })); } }
}
/// A site's icon, or the one that stands in for it.
pub fn draw(a: &mut App, cv: &mut Canvas, x: i32, y: i32, n: i32, other: (&str, f32, u32), l: &str, c: u32) { match site(l).and_then(|s| a.logos.get(&s, n).map(|l| match l { Logo::Shape(m) => Logo::Shape(m.clone()), Logo::Picture(p) => Logo::Picture(p.clone()) })) { Some(l) => cv.logo(x, y, n, &l, c), None => cv.icon(x as f32 + n as f32 / 2.0, y as f32 + n as f32 / 2.0, icon(other.0), other.1, other.2, false) } }

/// `at`: which of those that match is chosen.
pub struct Sources { chat: String, l: Vec<(String, String)>, field: Field, at: usize, top: i32, tall: i32, seen: Rect, follow: bool }
const FIELD: u32 = 1; const OPEN: u32 = 2; const OTHER: u32 = 3; const CLOSE: u32 = 4; const ROW: u32 = 100;
impl Sources {
    fn shown(&self) -> Vec<usize> { let q = self.field.text.trim().to_lowercase(); (0..self.l.len()).filter(|i| { let (u, t) = &self.l[*i]; q.is_empty() || format!("{}{} {u}", if t.is_empty() { host(u) } else { t }, host(u)).to_lowercase().contains(&q) }).collect() }
    fn open(&self, a: &mut App, at: usize, other: bool) -> bool { let Some(i) = self.shown().get(at).copied() else { return true }; let u = self.l[i].0.clone(); a.sheet = None; let id = self.chat.clone(); a.chat_web(&id, &u, other); false }
}
impl Sheet for Sources {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (t, k) = (p.t.clone(), p.k); let z = |v: f32| p.z(v); let one = p.one(); let sh = a.size.1; let l = self.shown(); self.at = self.at.min(l.len().saturating_sub(1));
        let rows = if l.is_empty() { 48.0 } else { 32.0 * l.len() as f32 }; let h = (2.0 + 53.0 + 8.0 + rows + 41.0).min(560.0).min(sh as f32 / k - 96.0); let r = p.below(a, cv, 440.0, h, 16.0, 16.0); let was = cv.clip;
        // How many, and the field.
        let chip = format!("Sources {}", self.l.len()); let n = cv.width(&chip, MEDIUM, 12.0 * k); let c = Rect::new(r.x + one + z(16.0), r.y + one + z(14.0), n + z(16.0), z(24.0)); cv.round(c, 10.0 * k, t.hover, 1.0, 4.0); cv.text(c.x + z(8.0), c.y + z(16.2), &chip, MEDIUM, 12.0 * k, t.muted);
        let x = c.x + c.w + z(12.0); let w = r.x + r.w - z(17.0) - x; let base = r.y + one + z(30.9); if self.field.text.is_empty() { cv.text(x, base, "Filter…", REGULAR, 14.0 * k, t.dim); } crate::view::field(cv, &self.field, x, base, w, 14.0 * k, &t, k); a.hits.push((Rect::new(x, r.y, w, z(52.0)), Hit::Sheet(FIELD))); cv.fill(Rect::new(r.x, r.y + one + z(52.0), r.w, one), t.line);
        let foot = r.y + r.h - one - z(41.0); let y0 = r.y + one + z(53.0); let list = Rect::new(r.x + one, y0, r.w - 2 * one, foot - y0); self.seen = list; let rh = z(32.0); self.tall = l.len() as i32 * rh + z(8.0);
        let most = (self.tall - list.h).max(0); if std::mem::take(&mut self.follow) { let y = self.at as i32 * rh; self.top = self.top.max(y + rh + z(8.0) - list.h).min(y); } self.top = self.top.clamp(0, most); cv.clip = list.cut(&was);
        if l.is_empty() { let s = "No sources match."; let n = cv.width(s, REGULAR, 12.0 * k); cv.text(list.x + (list.w - n) / 2, y0 + z(33.0), s, REGULAR, 12.0 * k, t.dim); }
        for (n, i) in l.iter().enumerate() {
            let b = Rect::new(list.x + z(4.0), y0 + z(4.0) + n as i32 * rh - self.top, list.w - z(8.0), rh); if b.y + rh <= list.y || b.y >= list.y + list.h { continue; } let (u, name) = &self.l[*i]; let name = if name.is_empty() { host(u) } else { name };
            if n == self.at { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } draw(a, cv, b.x + z(10.0), b.y + z(8.0), z(16.0), ("globe", 14.0 * k, t.muted), u, t.muted);
            let room = b.w - z(56.0); let cell = 11.5 * k * 0.6; let hw = ((host(u).chars().count() as f32 * cell).ceil() as i32).min((b.w - z(20.0)) * 45 / 100); let x = b.x + z(36.0); cv.fit(x, b.y + z(20.5), room - hw, name, MEDIUM, 13.0 * k, t.fg); crate::view::mono(cv, b.x + b.w - z(10.0) - hw, b.y + z(20.0), hw + one, host(u), 11.5 * k, t.dim); a.hits.push((b.cut(&cv.clip), Hit::Sheet(ROW + n as u32)));
        }
        cv.clip = was; cv.reel(list, self.top, 0, 0); cv.bar(list, self.top, most, k, t.fg);
        // The keys.
        let f = Rect::new(r.x, foot, r.w, r.y + r.h - foot); cv.clip = f.cut(&was); cv.round(Rect::new(r.x, foot - z(40.0), r.w, f.h + z(40.0)), 19.0 * k, t.surface, 1.0, 4.0); cv.fill(Rect::new(r.x, foot, r.w, one), t.line); cv.clip = was; let mut right = r.x + r.w - one - z(16.0); let other = if a.set["terminalLinkTarget"] == "external" { "In app" } else { "Browser" };
        for (keys, label, part) in [("Esc", "Close", CLOSE), ("⇧↵", other, OTHER), ("↵", "Open", OPEN)] {
            let n = cv.width(label, REGULAR, 12.0 * k); let kw = ((keys.chars().count() as f32 * 6.6 * k).ceil() as i32 + z(12.0)).max(z(20.0)); let b = Rect::new(right - n - z(6.0) - kw, foot + one + z(8.0), n + z(6.0) + kw, z(24.0)); let y = b.y + z(3.0); let key = Rect::new(b.x, y, kw, z(18.0)); cv.round(key, 6.0 * k, t.hover, 1.0, 4.0); cv.frame(key, 6.0 * k, k, t.border);
            let tw = (keys.chars().count() as f32 * 6.6 * k).round() as i32; crate::view::mono(cv, key.x + (kw - tw) / 2, y + z(12.8), tw + z(4.0), keys, 11.0 * k, t.muted); cv.text(b.x + kw + z(6.0), b.y + z(16.2), label, REGULAR, 12.0 * k, if p.on(part) { t.fg } else { t.dim }); a.hits.push((b.inset(-z(4.0)), Hit::Sheet(part))); right = b.x - z(16.0);
        }
        cv.frame(r, 19.0 * k, k, mix(t.bg, t.fg, 0.14));
    }
    fn click(&mut self, a: &mut App, part: u32, n: u8) -> bool { let flip = a.mods.shift_key(); match part { OPEN | OTHER => self.open(a, self.at, part == OTHER), CLOSE => false, FIELD => { self.field.all = n > 1; true } i if i >= ROW => self.open(a, (i - ROW) as usize, flip), _ => true } }
    fn key(&mut self, a: &mut App, e: &KeyEvent, m: ModifiersState) -> bool {
        let n = self.shown().len(); match &e.logical_key { Key::Named(NamedKey::Escape) => return false, Key::Named(NamedKey::Enter) => return self.open(a, self.at, m.shift_key()), Key::Named(d @ (NamedKey::ArrowDown | NamedKey::ArrowUp)) => { if n > 0 { self.at = (self.at + if *d == NamedKey::ArrowDown { 1 } else { n - 1 }) % n; self.follow = true; } } _ => { let was = self.field.text.clone(); self.field.key(e, m); if self.field.text != was { self.at = 0; self.top = 0; } } }
        true
    }
    fn typing(&mut self) -> Option<&mut Field> { Some(&mut self.field) }
    fn text(&mut self, _a: &mut App, t: &str) { self.field.put(&t.replace(['\n', '\r'], " ")); self.at = 0; self.top = 0; }
    fn hover(&mut self, _a: &mut App, part: u32) { if part >= ROW { self.at = (part - ROW) as usize; } }
    fn wheel(&mut self, _a: &mut App, by: i32) { self.top = (self.top - by).clamp(0, (self.tall - self.seen.h).max(0)); }
    fn cursor(&self, _a: &App, part: u32) -> u8 { match part { 0 => 2, FIELD => 1, _ => 0 } }
    fn tip(&self, _a: &App, part: u32) -> Option<String> { let i = part.checked_sub(ROW)?; Some(self.l[*self.shown().get(i as usize)?].0.clone()) }
}
pub fn packed(l: &[(String, String)]) -> String { json!(l).to_string() }
pub fn unpacked(s: &str) -> Vec<(String, String)> { serde_json::from_str::<Value>(s).ok().and_then(|v| Some(v.as_array()?.iter().filter_map(|x| Some((x[0].as_str()?.to_owned(), x[1].as_str()?.to_owned()))).collect())).unwrap_or_default() }

#[test] fn sources_are_found() {
    let l = all(&crate::md::reply("See [The **docs**](https://a.example/x) and https://b.example/ and [again](https://a.example/x/).\n- [file](src/a.rs)\n\n```openui\nroot = Card([p], [{title: \"T \\\"q\\\"\", url: \"https://c.example\"}])\np = Recommendation(\"Pick\", \"https://d.example/1\", \"x\")\n```"));
    assert_eq!(l.iter().map(|x| format!("{}={}", x.0, x.1)).collect::<Vec<_>>(), ["https://a.example/x=The docs", "https://b.example/=", "https://c.example=T \"q\"", "https://d.example/1=Pick"]);
    assert_eq!(unpacked(&packed(&l)), l); assert_eq!(origin("https://a.example:80/x?y"), Some("https://a.example:80")); assert_eq!(host("https://www.a.example:80/x"), "a.example"); assert_eq!(site("src/a.rs"), None);
    let p = |c: [u8; 4]| crate::pics::Pic { w: 4, h: 4, px: (0..16).flat_map(|i| if i < 6 { [0; 4] } else { c }).collect() }; assert!(plain(&p([20, 20, 20, 255]))); assert!(!plain(&p([200, 20, 20, 255]))); let mut two = p([60, 60, 60, 255]); two.px[32..].chunks_mut(4).take(4).for_each(|c| c.copy_from_slice(&[230, 230, 230, 255])); assert!(!plain(&two));
}
