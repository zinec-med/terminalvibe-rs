//! The files of a chat's folder in the panel beside it: one folder at a time, and what is in a file.
use crate::app::{set_clip, Act, App, Drag, Field};
use crate::ask::Dialog;
use crate::chat::api;
use crate::code::{self, Ink, Line, Row, Sel};
use crate::flow;
use crate::font::{MEDIUM, REGULAR};
use crate::icons::icon;
use crate::menu::{Item, Menu};
use crate::model::Tab;
use crate::paint::{Canvas, Rect};
use crate::panel::{address, base, Part, Ui, View};
use crate::pics::Pic;
use crate::theme::mix;
use crate::{tell, Ev};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

struct Entry { name: String, path: String, dir: bool }
/// A sheet of numbers: rows by their number, what is in them, and whether it is a number.
pub struct Grid { name: String, rows: Vec<(u32, Vec<(String, bool)>)>, cols: usize, cut: bool, wide: Vec<i32>, top: i32, left: i32, room: Rect }
enum Shown { Nothing, Waits, Text { lines: Vec<Line>, rows: Vec<Row>, cols: usize, sel: Option<Sel> }, Pic(Pic, Option<Pic>), Grid(Vec<Grid>), Note(String, bool), Media(String) }
#[derive(Clone, PartialEq)] enum El { Crumb(String), Filter, NewFile, NewDir, Refresh, Copy, CopyFile, Code, Reveal, Row(usize), At(usize), Field, Clear, Apart, Text, Grid(usize), /** The list, behind its rows: where there is none, too. */ Ground }
pub struct Files {
    root: String, dir: String, pub file: Option<String>, pub line: usize, list: Vec<Entry>, state: u8, sel: Option<usize>, want: Option<String>, git: HashMap<String, char>, dirs: HashMap<String, char>, known: bool,
    filter: Option<Field>, all: Option<Vec<String>>, tops: HashMap<String, i32>, top: i32, tall: i32, turn: u64, shown: Shown, copied: Option<(std::time::Instant, bool)>, room: Rect, els: Vec<El>, seek: bool,
}
/// What was read of files, on its way to its page.
static READ: Mutex<Vec<(u64, Shown)>> = Mutex::new(vec![]);
static TURN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
const DIM: &str = " node_modules dist release build .git .next .nuxt .cache out coverage __pycache__ target .venv venv ";

fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
fn norm(p: &str) -> &str { let q = p.trim_end_matches(['/', '\\']); if q.is_empty() { "/" } else { q } }
fn sep(root: &str) -> char { if root.contains('\\') && !root.contains('/') { '\\' } else { '/' } }
fn within(root: &str, p: &str) -> bool { p == root || p.strip_prefix(root).is_some_and(|r| root == "/" || r.starts_with(['/', '\\'])) }
fn rel<'p>(root: &str, p: &'p str) -> &'p str { if p != root && within(root, p) { p[root.len()..].trim_start_matches(['/', '\\']) } else { p } }
/// The folder above, no higher than the chat's own when it is in there.
fn above(root: &str, p: &str) -> Option<String> {
    if p == root || p == "/" || p.len() == 2 && p.ends_with(':') { return None; } let i = p.rfind(['/', '\\'])?; let up = if i == 0 { "/" } else { &p[..i] }; Some(if within(root, p) && up.len() < root.len() { root } else { up }.into())
}
/// A path's parts, and where each leads.
fn crumbs(root: &str, p: &str) -> Vec<(String, String)> {
    let mut l = vec![]; let (mut at, rest) = if within(root, p) { l.push((base(root).to_owned(), root.to_owned())); (root.to_owned(), rel(root, p)) } else { (String::new(), p) }; if p == root { return l; }
    for s in rest.split(['/', '\\']).filter(|s| !s.is_empty()) { if at.is_empty() { at = if p.starts_with('/') { format!("/{s}") } else { s.into() }; } else { if !at.ends_with(['/', '\\']) { at.push(sep(p)); } at += s; } l.push((s.into(), at.clone())); } l
}
fn send(host: &str, what: &'static str, v: Value) { tell(Ev::Chat(host.into(), "beside", json!({ "page": "files", "what": what, "v": v }))); }

/// Commas or tabs between, quotes around what has them in it.
fn table(t: &str, by: char, name: &str) -> Grid {
    let (most, wide) = (2000, 100); let (mut rows, mut row, mut cell, mut quoted, mut cut): (Vec<Vec<String>>, Vec<String>, String, bool, bool) = (vec![], vec![], String::new(), false, false); let mut c = t.chars().peekable();
    let end = |row: &mut Vec<String>, cell: &mut String, cut: &mut bool| { let x = std::mem::take(cell); if row.len() < wide { row.push(x); } else if !x.is_empty() { *cut = true; } };
    while rows.len() < most { let Some(x) = c.next() else { break };
        if quoted { if x == '"' { if c.peek() == Some(&'"') { cell.push('"'); c.next(); } else { quoted = false; } } else { cell.push(x); } } else if x == '"' && cell.is_empty() { quoted = true; } else if x == by { end(&mut row, &mut cell, &mut cut); }
        else if x == '\r' || x == '\n' { if x == '\r' && c.peek() == Some(&'\n') { c.next(); } end(&mut row, &mut cell, &mut cut); let r = std::mem::take(&mut row); if r.iter().any(|c| !c.is_empty()) { rows.push(r); } } else { cell.push(x); } }
    if c.peek().is_some() { cut = true; } else if !cell.is_empty() || !row.is_empty() { end(&mut row, &mut cell, &mut cut); if row.iter().any(|c| !c.is_empty()) { rows.push(row); } }
    let number = |v: &str| { let v = v.trim(); let v = v.strip_prefix('-').unwrap_or(v); let (a, b) = v.split_once('.').map_or((v, None), |(a, b)| (a, Some(b))); let d = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()); d(a) && b.is_none_or(d) };
    Grid::of(name, rows.into_iter().enumerate().map(|(i, r)| (i as u32 + 1, r.into_iter().map(|c| { let n = number(&c); (c, n) }).collect())).collect(), cut)
}
impl Grid {
    fn of(name: &str, mut rows: Vec<(u32, Vec<(String, bool)>)>, cut: bool) -> Grid {
        let cols = rows.iter().map(|r| r.1.len()).max().unwrap_or(0); if !rows.is_empty() { let mut n = rows.last().unwrap().0; while rows.len() < 60 { n += 1; rows.push((n, vec![])); } }
        Grid { name: name.into(), rows, cols, cut, wide: vec![], top: 0, left: 0, room: Rect::default() }
    }
}
fn letters(mut i: usize) -> String { let mut s = String::new(); i += 1; while i > 0 { s.insert(0, (b'A' + ((i - 1) % 26) as u8) as char); i = (i - 1) / 26; } s }
/// A day of Excel's, and a time when it has one.
fn day(v: f64, time: bool, day: bool, old: bool) -> String {
    let v = if old { v + 1462.0 } else { v }; let ms = ((v - 25569.0) * 86_400_000.0).round() as i64; let (d, s) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000) / 1000);
    let z = d + 719_468; let era = z.div_euclid(146_097); let doe = z.rem_euclid(146_097); let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365; let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); let mp = (5 * doy + 2) / 153; let (dd, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 }); let y = yoe + era * 400 + (m <= 2) as i64;
    let t = format!("{:02}:{:02}", s / 3600, s / 60 % 60); if !day { t } else if time && s > 0 { format!("{y:04}-{m:02}-{dd:02} {t}") } else { format!("{y:04}-{m:02}-{dd:02}") }
}
/// The sheets of a workbook, from what it has inside.
fn sheets(parts: &Value) -> Option<Vec<Grid>> {
    use tv_ui::resvg::usvg::roxmltree::{Document, Node}; let doc = |n: &str| Document::parse(parts[n].as_str()?).ok(); let all = |n: Node, t: &str| -> String { n.descendants().filter(|x| x.has_tag_name_any(t)).filter_map(|x| x.text()).collect() };
    let kids = |n: &Node, t: &'static str| -> Vec<(usize, String)> { let _ = (n, t); vec![] }; let _ = kids;
    let shared: Vec<String> = doc("xl/sharedStrings.xml").map(|d| d.root_element().children().filter(|n| n.tag_name().name() == "si").map(|s| s.children().map(|c| match c.tag_name().name() { "t" => c.text().unwrap_or("").to_owned(), "r" => all(c, "t"), _ => String::new() }).collect()).collect()).unwrap_or_default();
    // Which styles mean a day, and which a time.
    let mut days: Vec<Option<(bool, bool)>> = vec![]; if let Some(d) = doc("xl/styles.xml") {
        let own: HashMap<u32, String> = d.descendants().filter(|n| n.tag_name().name() == "numFmt").filter_map(|n| Some((n.attribute("numFmtId")?.parse().ok()?, n.attribute("formatCode")?.to_owned()))).collect();
        if let Some(x) = d.descendants().find(|n| n.tag_name().name() == "cellXfs") { for n in x.children().filter(|n| n.tag_name().name() == "xf") { let id: u32 = n.attribute("numFmtId").and_then(|n| n.parse().ok()).unwrap_or(0); days.push(match own.get(&id) { Some(f) => { let mut s = String::new(); let mut q = false; let mut c = f.chars(); while let Some(x) = c.next() { match x { '"' => q = !q, '\\' => { c.next(); } '[' if !q => { for y in c.by_ref() { if y == ']' { break; } } } x if !q => s.push(x.to_ascii_lowercase()), _ => {} } } let (d, t) = (s.contains(['y', 'd']), s.contains(['h', 's'])); (d || t).then_some((d, t)) } None => match id { 14..=17 => Some((true, false)), 22 => Some((true, true)), 18..=21 | 45..=47 => Some((false, true)), _ => None } }); } }
    }
    let rels: HashMap<String, String> = doc("xl/_rels/workbook.xml.rels")?.descendants().filter(|n| n.tag_name().name() == "Relationship").filter_map(|n| Some((n.attribute("Id")?.to_owned(), n.attribute("Target")?.to_owned()))).collect(); let book = doc("xl/workbook.xml")?; let old = book.descendants().any(|n| n.tag_name().name() == "workbookPr" && matches!(n.attribute("date1904"), Some("1" | "true")));
    Some(book.descendants().filter(|n| n.tag_name().name() == "sheet").map(|s| {
        let name = s.attribute("name").unwrap_or("Sheet"); let id = s.attributes().find(|a| a.name() == "id" && a.namespace().is_some()).map(|a| a.value()).unwrap_or(""); let to = rels.get(id).map(|t| format!("xl/{}", t.trim_start_matches('/').trim_start_matches("xl/"))).unwrap_or_default(); let (mut rows, mut cut, mut no) = (vec![], false, 0u32);
        if let Some(d) = doc(&to) { let l: Vec<Node> = d.descendants().filter(|n| n.tag_name().name() == "row").collect(); cut = l.len() > 2000;
            for r in l.into_iter().take(2000) { no = r.attribute("r").and_then(|r| r.parse().ok()).unwrap_or(no + 1); let mut cells: Vec<(String, bool)> = vec![]; let mut at = 0usize;
                for c in r.children().filter(|n| n.tag_name().name() == "c") {
                    let col = c.attribute("r").map(|r| r.bytes().take_while(u8::is_ascii_uppercase).fold(0usize, |n, b| n * 26 + (b - b'A') as usize + 1)).filter(|n| *n > 0).map_or(at, |n| n - 1); at = col + 1; if col >= 100 { cut = true; break; }
                    let v = c.children().find(|n| n.tag_name().name() == "v").and_then(|v| v.text()).unwrap_or(""); let t = c.attribute("t").unwrap_or("n"); let num = t == "n" && !v.is_empty();
                    let text = match t { "s" => v.parse::<usize>().ok().and_then(|i| shared.get(i).cloned()).unwrap_or_default(), "inlineStr" => c.children().find(|n| n.tag_name().name() == "is").map(|n| all(n, "t")).unwrap_or_default(), "b" => if v == "1" { "TRUE" } else { "FALSE" }.into(), _ => match (num, v.parse::<f64>(), c.attribute("s").and_then(|s| s.parse::<usize>().ok()).and_then(|s| days.get(s).copied().flatten())) { (true, Ok(n), Some((d, t))) => day(n, t, d, old), _ => v.to_owned() } };
                    if cells.len() <= col { cells.resize(col + 1, (String::new(), false)); } cells[col] = (text, num);
                } if cells.iter().any(|c| !c.0.is_empty()) { rows.push((no, cells)); } } }
        Grid::of(name, rows, cut) }).collect())
}
trait Named { fn has_tag_name_any(&self, t: &str) -> bool; }
impl Named for tv_ui::resvg::usvg::roxmltree::Node<'_, '_> { fn has_tag_name_any(&self, t: &str) -> bool { self.tag_name().name() == t } }
/// What of a file can be shown. None: it is a folder.
fn read(p: &str) -> Option<Shown> {
    let ext = base(p).rsplit_once('.').map_or(String::new(), |e| e.1.to_lowercase()); let has = |l: &str| !ext.is_empty() && format!(" {l} ").contains(&format!(" {ext} ")); let get = |ch: &str, a: &[Value]| api(ch, a).unwrap_or_default(); let mut why = Value::Null;
    if has("xlsx xlsm") { let o = get("fs:office-preview", &[json!(p)]); if let Some(g) = Some(&o["parts"]).filter(|p| p.is_object()).and_then(sheets) { return Some(Shown::Grid(g)); } why = if o["error"].is_string() { o } else { json!({ "error": format!("Couldn’t preview this .{ext} file"), "external": true }) }; }
    else if has("xlsb xls ods numbers doc docx docm odt rtf pages ppt pptx pptm odp key") { why = json!({ "error": format!(".{ext} files can’t be previewed here"), "external": true }); }
    if why.is_null() {
        let r = get("fs:attachment-preview", &[json!(p)]);
        if let Some(t) = r["text"].as_str() { if has("csv tsv") { return Some(Shown::Grid(vec![table(t, if ext == "tsv" { '\t' } else { ',' }, base(p))])); } return Some(Shown::Text { lines: code::lines(t, &ext), rows: vec![], cols: 0, sel: None }); }
        if r["error"] == "Not a file" { if std::path::Path::new(p).is_dir() { return None; } return Some(Shown::Note("This file doesn’t exist".into(), false)); }
        let i = get("fs:read-image", &[json!(p), json!({ "media": true })]); let kind = st(&i, "mediaType"); if kind == "application/pdf" || kind.starts_with("video/") || kind.starts_with("audio/") { return Some(Shown::Media(address(p))); }
        if let Some(pic) = i["data"].as_str().and_then(tv_core::util::unb64).and_then(|b| crate::pics::decode(&b)) { return Some(Shown::Pic(pic, None)); }
        why = if i["error"] == "too-large" { json!({ "error": "File is too large to preview (20 MB limit)", "external": ext == "pdf" }) } else { r };
    }
    Some(Shown::Note(why["error"].as_str().unwrap_or("Couldn’t read this file").into(), why["external"] == true))
}

impl Files {
    pub fn new(root: &str) -> Files { let root = norm(root).to_owned(); Files { dir: root.clone(), root, file: None, line: 0, list: vec![], state: 0, sel: None, want: None, git: HashMap::new(), dirs: HashMap::new(), known: false, filter: None, all: None, tops: HashMap::new(), top: 0, tall: 0, turn: 0, shown: Shown::Nothing, copied: None, room: Rect::default(), els: vec![], seek: false } }
    /// What it shows: a file, or a folder.
    pub fn place(&self) -> &str { self.file.as_deref().unwrap_or(&self.dir) }
    /// The page that plays or shows a file for it.
    pub fn media(&self) -> Option<String> { match &self.shown { Shown::Media(t) => Some(t.clone()), _ => None } }
    fn next(&mut self) -> u64 { self.turn = TURN.fetch_add(1, std::sync::atomic::Ordering::Relaxed); self.turn }
    fn leave(&mut self, a: &mut App) { if self.file.is_none() && self.query().is_empty() { self.tops.insert(self.dir.clone(), self.top); } if let Shown::Media(t) = std::mem::replace(&mut self.shown, Shown::Nothing) { a.extras.remove(&t); a.web.close(&t); } }
    /// Show a folder. `sel`: what is marked in it; `git`: ask git again.
    pub fn to_dir(&mut self, a: &mut App, host: &str, dir: Option<&str>, sel: Option<&str>, git: bool) {
        self.leave(a); self.file = None; self.line = 0; let d = norm(dir.unwrap_or(&self.dir)).to_owned(); if dir.is_some() && self.filter.is_some() { self.filter = None; } if d != self.dir || self.state == 0 { self.list.clear(); self.state = 0; } self.dir = d.clone(); self.sel = None; self.want = sel.map(|s| norm(s).to_owned()); self.top = self.tops.get(&d).copied().unwrap_or(0);
        let (turn, root, ask, host) = (self.next(), self.root.clone(), git || !self.known, host.to_owned()); std::thread::spawn(move || { let l = api("fs:list-dir", &[json!(d)]).unwrap_or_default(); send(&host, "list", json!({ "turn": turn, "list": l })); if ask { send(&host, "git", api("git:status", &[json!(root)]).unwrap_or_default()); } });
    }
    pub fn to_file(&mut self, a: &mut App, host: &str, path: &str, line: usize) {
        self.leave(a); self.file = Some(path.into()); self.line = line; self.seek = line > 0; self.top = 0; self.shown = Shown::Waits; let (turn, p, host) = (self.next(), path.to_owned(), host.to_owned());
        if self.state == 0 { if let Some(d) = above(&self.root, norm(path)) { self.dir = d; } } std::thread::spawn(move || match read(&p) { Some(s) => { READ.lock().unwrap().push((turn, s)); send(&host, "view", json!(turn)); } None => send(&host, "dir", json!([turn, p])) });
    }
    fn up(&mut self, a: &mut App, host: &str) { if let Some(f) = self.file.clone() { let d = above(&self.root, norm(&f)); self.to_dir(a, host, d.as_deref(), Some(&f), false); } else if let Some(d) = above(&self.root, &self.dir) { let was = self.dir.clone(); self.to_dir(a, host, Some(&d), Some(&was), false); } }
    fn query(&self) -> String { self.filter.as_ref().map_or(String::new(), |f| f.text.trim().to_lowercase()) }
    fn found(&self) -> Vec<Entry> { let q = self.query(); let s = sep(&self.root); self.all.iter().flatten().filter(|f| f.to_lowercase().contains(&q)).take(80).map(|f| Entry { name: f.clone(), path: format!("{}{s}{}", self.root.trim_end_matches(s), f.replace('/', &s.to_string())), dir: false }).collect() }
    fn filter(&mut self, host: &str, on: bool) { if self.file.is_some() { return; } self.top = 0; self.sel = None; if !on { self.filter = None; self.top = self.tops.get(&self.dir).copied().unwrap_or(0); return; } if self.filter.is_none() { self.filter = Some(Field::default()); } if self.all.is_none() { self.ask_all(host); } }
    fn ask_all(&self, host: &str) { let (r, host) = (self.root.clone(), host.to_owned()); std::thread::spawn(move || send(&host, "all", api("chat:files", &[json!(r)]).unwrap_or_default())); }
    fn again(&mut self, a: &mut App, host: &str) { let s = self.sel.and_then(|i| self.list.get(i)).map(|e| e.path.clone()); let f = self.filter.clone(); let top = self.top; self.all = None; self.to_dir(a, host, None, s.as_deref(), true); self.filter = f; self.top = top; if self.filter.is_some() { self.ask_all(host); } }
    fn mention(&self, a: &mut App, host: &str, p: &str) { let r = rel(&self.root, p).to_owned(); if r.is_empty() { return; } let r = if r.contains(' ') { format!("\"{r}\"") } else { r }; a.write_in(host, &format!("@{r} ")); }
    fn open(&mut self, a: &mut App, host: &str, i: usize) { let l; let e = if self.query().is_empty() { self.list.get(i) } else { l = self.found(); l.get(i) }; let Some(e) = e else { return }; let (p, d) = (e.path.clone(), e.dir); self.sel = Some(i); if d { self.to_dir(a, host, Some(&p), None, false); } else { self.to_file(a, host, &p, 0); } }
    fn el(&mut self, a: &mut App, cv: &Canvas, u: &Ui, r: Rect, e: El) -> Part { let p = Part::El(self.els.len() as u32); self.els.push(e); u.hit(a, cv, r, p); p }
    fn part(&self) -> Part { Part::El(self.els.len() as u32) }
    fn see(&mut self, u: i32, i: usize) { let (y, h) = (i as i32 * u, self.room.h); self.top = self.top.min(y).max(y + u + u / 2 - h).max(0); }
    /// The letter under the mouse.
    fn letter(&self, a: &App, u: f32) -> Option<(usize, usize)> { let Shown::Text { lines, rows, .. } = &self.shown else { return None }; let (x, y) = a.pointer(); let i = ((y - self.room.y + self.top) as f32 / (20.0 * u) - 0.4).floor().max(0.0) as usize; let r = *rows.get(i.min(rows.len().checked_sub(1)?))?; let step = 7.5 * u; Some((r.line as usize, code::at(&lines[r.line as usize], r, (x - self.room.x) as f32 - gutter(lines.len(), u), step))) }

    fn head(&mut self, a: &mut App, cv: &mut Canvas, u: &Ui, r: Rect) {
        let (t, k) = (u.t.clone(), u.k); let one = u.one(); cv.fill(Rect { y: r.y + r.h - one, h: one, ..r }, t.line); let mut right = r.x + r.w - u.z(8.0); let on = self.filter.is_some(); let done = self.copied.filter(|c| c.0.elapsed().as_millis() < 1500).map(|c| c.1);
        let l: Vec<(&str, El, bool)> = if self.file.is_some() { vec![("folder-open", El::Reveal, false), ("", El::Code, false), (if done == Some(false) { "check" } else { "copy" }, El::Copy, false), (if done == Some(true) { "check" } else { "files" }, El::CopyFile, false)] } else { vec![("arrow-clockwise", El::Refresh, false), ("folder-simple-plus", El::NewDir, false), ("plus", El::NewFile, false), ("magnifying-glass", El::Filter, on)] };
        for (ic, e, on) in l { right -= u.z(28.0); let b = Rect::new(right, r.y + u.z(4.0) - one / 2, u.z(28.0), u.z(28.0)); let p = self.part(); u.button(a, cv, b, ic, p, on); if e == El::Code { let s = u.z(14.0); if let Some(l) = a.logos.get("@vscode", s) { cv.logo(b.x + (b.w - s) / 2, b.y + (b.h - s) / 2, s, l, 0x0078d4); } } self.els.push(e); right -= u.z(4.0); }
        let l = crumbs(&self.root, norm(self.place())); let x0 = r.x + u.z(6.0); let room = right - x0; let was = cv.clip; cv.clip = Rect::new(x0, r.y, room.max(0), r.h).cut(&was); let n = l.len(); let sz = 12.5 * k;
        let mut wide: Vec<i32> = l.iter().enumerate().map(|(i, c)| if i + 1 == n { cv.width(&c.0, MEDIUM, sz) } else { cv.width(&c.0, REGULAR, sz).min(u.z(148.0)) } + u.z(12.0)).collect(); let seps = u.z(15.0) * (n as i32 - 1); let free = room - seps - wide.last().unwrap_or(&0); let folders: i32 = wide[..n.saturating_sub(1)].iter().sum(); if folders > free && folders > 0 { for w in &mut wide[..n - 1] { *w = (*w as f32 * free.max(0) as f32 / folders as f32) as i32; } }
        let mut x = x0; for (i, (name, to)) in l.into_iter().enumerate() { if i > 0 { cv.icon(x as f32 + 7.5 * k, r.y as f32 + 17.5 * k, icon("caret-right"), 11.0 * k, mix(t.bg, t.dim, 0.55), false); x += u.z(15.0); } let b = Rect::new(x, r.y + u.z(5.0), wide[i], u.z(26.0)); let last = i + 1 == n; if !last { let p = self.el(a, cv, u, b, El::Crumb(to)); let hot = u.hot(a, p); if hot { cv.round(b, 6.0 * k, t.hover, 1.0, 4.0); } u.fit(cv, Rect { x: b.x + u.z(6.0), w: b.w - u.z(10.0), ..b }, &name, REGULAR, 12.5, if hot { t.fg } else { t.dim }); } else { u.text(cv, b.x + u.z(6.0), b.y, 26.0, &name, MEDIUM, 12.5, t.fg); } x += wide[i]; } cv.clip = was;
    }
    fn rows(&mut self, a: &mut App, cv: &mut Canvas, u: &Ui, r: Rect) {
        let (t, k) = (u.t.clone(), u.k); let searching = !self.query().is_empty(); let l = if searching { self.found() } else { std::mem::take(&mut self.list) }; self.room = r; self.el(a, cv, u, r, El::Ground);
        if l.is_empty() { if searching { if self.all.is_some() { u.empty(a, cv, r, "magnifying-glass", "No matching files", &[]); } } else { match self.state { 1 => u.empty(a, cv, r, "folder-open", "This folder is empty", &[]), 2 => u.empty(a, cv, r, "warning-circle", "Couldn’t read this folder", &[]), _ => {} } } return; }
        let h = u.z(28.0); self.tall = l.len() as i32 * h + u.z(28.0); self.top = self.top.clamp(0, (self.tall - r.h).max(0)); let dark = crate::theme::dark(t.bg);
        for (i, e) in l.iter().enumerate() {
            let b = Rect::new(r.x + u.z(6.0), r.y + u.z(4.0) + i as i32 * h - self.top, r.w - u.z(12.0), h); if b.y + b.h < r.y || b.y > r.y + r.h { continue; } let p = self.el(a, cv, u, b, El::Row(i)); let at = self.part(); if !e.dir { self.els.push(El::At(i)); } let hot = u.hot(a, p) || u.hot(a, at) && !e.dir; if hot || self.sel == Some(i) { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); }
            let dim = e.dir && DIM.contains(&format!(" {} ", e.name)); let g = if hot { t.hover } else { t.bg }; let f = |c| if dim { mix(g, c, 0.48) } else { c }; let (ic, c) = flow::file_icon(if e.dir { "/" } else { &e.name }, dark); cv.icon(b.x as f32 + 16.0 * k, b.y as f32 + 14.0 * k, icon(ic), 14.0 * k, f(c), false);
            let mut right = b.x + b.w - u.z(8.0); if e.dir { cv.icon(right as f32 - 7.0 * k, b.y as f32 + 14.0 * k, icon("caret-right"), 12.0 * k, f(if hot { t.muted } else { mix(g, t.dim, 0.7) }), false); right -= u.z(22.0); }
            if let Some(s) = if e.dir { self.dirs.get(norm(&e.path)) } else { self.git.get(&e.path) } { let c = match s { 'A' | 'U' => t.palette[2], 'D' => t.error, _ => t.palette[3] }; let w = u.z(6.6); u.mono(cv, right - w, b.y, 28.0, &s.to_string(), 11.0, f(c)); right -= w + u.z(8.0); }
            if !e.dir && hot { let q = Rect::new(right - u.z(20.0), b.y + u.z(4.0), u.z(20.0), u.z(20.0)); let on = u.hot(a, at); cv.round(q, 6.0 * k, mix(g, t.fg, if on { 0.18 } else { 0.1 }), 1.0, 4.0); u.mono(cv, q.x + u.z(6.7), q.y, 20.0, "@", 11.0, if on { t.fg } else { t.muted }); u.hit(a, cv, q, at); right -= u.z(28.0); }
            let x = b.x + u.z(32.0); if searching { let (d, n) = e.name.rsplit_once('/').unwrap_or(("", &e.name)); let w = cv.width(n, REGULAR, 12.5 * k).min(right - x); u.fit(cv, Rect::new(x, b.y, w + 1, h), n, REGULAR, 12.5, t.fg); u.fit(cv, Rect::new(x + w + u.z(6.0), b.y, right - x - w - u.z(6.0), h), d, REGULAR, 11.0, t.dim); } else { u.fit(cv, Rect::new(x, b.y, right - x, h), &e.name, REGULAR, 12.5, f(t.fg)); }
        }
        if !searching { self.list = l; } u.bar(cv, r, self.top, self.tall);
    }
    fn view(&mut self, a: &mut App, cv: &mut Canvas, u: &Ui, r: Rect) {
        let (t, k) = (u.t.clone(), u.k); self.room = r; let target = self.line;
        match &mut self.shown {
            Shown::Text { lines, rows, cols, sel } => {
                let g = gutter(lines.len(), k); let size = 12.5 * k; let step = 0.6 * size; let n = ((r.w as f32 - g - 16.0 * k) / step).max(4.0) as usize; if *cols != n { *cols = n; rows.clear(); for (i, l) in lines.iter().enumerate() { code::wrap(i as u32, &l.chars, n, rows); } }
                let h = 20.0 * k; let pad = 8.0 * k; self.tall = (rows.len() as f32 * h + pad + 24.0 * k) as i32; if std::mem::take(&mut self.seek) { if let Some(i) = rows.iter().position(|x| x.line as usize + 1 == target) { self.top = (i as f32 * h + pad + h / 2.0) as i32 - r.h / 2; } } self.top = self.top.clamp(0, (self.tall - r.h).max(0));
                let from = ((self.top as f32 - pad) / h).floor().max(0.0) as usize; let digits = lines.len().to_string().len().max(3);
                for (i, x) in rows.iter().enumerate().skip(from) { let y = r.y + (i as f32 * h + pad).round() as i32 - self.top; if y > r.y + r.h { break; } let high = u.z(20.0); let hit = x.line as usize + 1 == target; let ground = if hit { mix(t.bg, t.accent, 0.12) } else { t.bg }; if hit { cv.fill(Rect::new(r.x, y, r.w, high), ground); }
                    if x.from == 0 { let no = (x.line + 1).to_string(); let nx = r.x + (g - 12.0 * k - no.len() as f32 * step).round() as i32; u.mono(cv, nx, y, 20.0, &no, 12.5, if hit { t.fg } else { t.dim }); } let ink = Ink { t: &t, size, fg: t.fg, ground, sel: *sel, lead: high }; code::paint(cv, &lines[x.line as usize], *x, x.line as usize, r.x + g as i32, y + u.z(10.0 + 12.5 * 0.355), y, &ink, &[]); }
                let _ = digits; self.el(a, cv, u, r, El::Text); u.bar(cv, r, self.top, self.tall);
            }
            Shown::Pic(p, fit) => { let (w, h) = ((r.w - u.z(32.0)).max(1), (r.h - u.z(32.0)).max(1)); let s = (w as f32 / p.w as f32).min(h as f32 / p.h as f32).min(k.max(1.0)); let (w, h) = (((p.w as f32 * s) as i32).max(1), ((p.h as f32 * s) as i32).max(1)); if fit.as_ref().is_none_or(|f| f.w != w || f.h != h) { *fit = Some(p.sized(w, h, true)); } let f = fit.as_ref().unwrap(); cv.picture(Rect::new(r.x + (r.w - f.w) / 2, r.y + (r.h - f.h) / 2, f.w, f.h), f, 10.0 * k, 4.0, 1.0); }
            Shown::Note(m, out) => { let m = m.clone(); let i = self.els.len() as u32; let mut l = vec![]; if *out { l.push(("Open in default app", Part::El(i))); self.els.push(El::Apart); } l.push(("Show in folder", Part::El(self.els.len() as u32))); self.els.push(El::Reveal); u.empty(a, cv, r, "warning-circle", &m, &l); }
            Shown::Grid(l) => { let mut l = std::mem::take(l); let n = l.len().max(1) as i32; let h = (r.h / n).max(u.z(240.0)); self.tall = h * n; self.top = self.top.clamp(0, (self.tall - r.h).max(0)); for (i, g) in l.iter_mut().enumerate() { let q = Rect::new(r.x, r.y + i as i32 * h - self.top, r.w, h); if i > 0 { cv.fill(Rect { h: u.one(), ..q }, t.line); } self.el(a, cv, u, q, El::Grid(i)); grid(g, cv, u, q); } self.shown = Shown::Grid(l); }
            _ => {}
        }
    }
}
fn gutter(n: usize, k: f32) -> f32 { n.to_string().len().max(3) as f32 * 7.5 * k + 20.0 * k }
/// One sheet: its name, letters across, numbers down.
fn grid(g: &mut Grid, cv: &mut Canvas, u: &Ui, r: Rect) {
    let (t, k, one) = (&u.t, u.k, u.one()); let was = cv.clip; let mut y = r.y; let h = u.z(33.0); u.fit(cv, Rect::new(r.x + u.z(12.0), y, r.w - u.z(24.0), h), &g.name, MEDIUM, 13.0, t.fg); y += h; cv.fill(Rect::new(r.x, y - one, r.w, one), t.line); if g.rows.is_empty() { u.text(cv, r.x + u.z(12.0), y, 34.0, "Empty sheet", REGULAR, 12.0, t.muted); return; }
    let foot = if g.cut { u.z(28.0) } else { 0 }; let room = Rect::new(r.x, y, r.w, (r.y + r.h - y - foot).max(0)); if g.cut { u.text(cv, r.x + u.z(12.0), room.y + room.h, 28.0, "Showing the first 2,000 rows and 100 columns — the rest is not shown.", REGULAR, 11.5, t.muted); }
    let sz = 12.5 * k; if g.wide.is_empty() { g.wide = vec![u.z(34.0); g.cols]; for (_, c) in g.rows.iter().take(400) { for (i, c) in c.iter().enumerate() { if !c.0.is_empty() && g.wide[i] < u.z(320.0) { let l = c.0.split('\n').next().unwrap(); let w = cv.width(l, REGULAR, sz) + u.z(17.0); g.wide[i] = g.wide[i].max(w).min(u.z(320.0)); } } } }
    let first = (cv.width(&g.rows.last().unwrap().0.to_string(), MEDIUM, 11.0 * k) + u.z(17.0)).max(u.z(30.0)); let sum: i32 = g.wide.iter().sum(); let more = (room.w - first - sum).max(0); let n = g.cols.max(1) as i32; let line = u.z(29.0); let top = u.z(27.0);
    let high = g.rows.len() as i32 * line + top; g.room = room; g.top = g.top.clamp(0, (high - room.h).max(0)); g.left = g.left.clamp(0, (first + sum - room.w).max(0)); let wide: Vec<i32> = g.wide.iter().enumerate().map(|(i, w)| w + more * (i as i32 + 1) / n - more * i as i32 / n).collect();
    let body = Rect::new(room.x + first, room.y + top, room.w - first, room.h - top); let from = (g.top / line) as usize; for (i, (no, cells)) in g.rows.iter().enumerate().skip(from) {
        let y = body.y + i as i32 * line - g.top; if y > body.y + body.h { break; } cv.clip = body.cut(&was); let mut x = body.x - g.left; for (c, w) in wide.iter().enumerate() { if x + w > body.x && x < body.x + body.w { if let Some((s, num)) = cells.get(c).filter(|s| !s.0.is_empty()) { let s = s.split('\n').next().unwrap(); let q = Rect::new(x + u.z(8.0), y, w - u.z(16.0), line); if *num { let n = cv.width(s, REGULAR, sz); u.fit(cv, Rect { x: q.x + (q.w - n).max(0), ..q }, s, REGULAR, 12.5, t.fg); } else { u.fit(cv, Rect { w: q.w + 1, ..q }, s, REGULAR, 12.5, t.fg); } } cv.fill(Rect::new(x + w - one, y, one, line), t.line); } x += w; } cv.fill(Rect::new(body.x, y + line - one, body.w, one), t.line);
        cv.clip = Rect { x: room.x, w: first, ..body }.cut(&was); let q = Rect::new(room.x, y, first, line); cv.fill(q, t.surface); cv.fill(Rect { y: y + line - one, h: one, ..q }, t.line); cv.fill(Rect { x: q.x + q.w - one, w: one, ..q }, t.line); let l = no.to_string(); let n = (l.len() as f32 * 6.6 * k) as i32; u.mono(cv, q.x + (q.w - n) / 2, y, 29.0, &l, 11.0, t.dim);
    }
    cv.clip = Rect { h: top, ..room }.cut(&was); cv.fill(Rect { h: top, ..room }, t.surface); cv.clip = Rect::new(body.x, room.y, body.w, top).cut(&was); let mut x = body.x - g.left; for (c, w) in wide.iter().enumerate() { if x + w > body.x && x < body.x + body.w { let l = letters(c); let n = (l.len() as f32 * 6.6 * k) as i32; u.mono(cv, x + (w - n) / 2, room.y, 27.0, &l, 11.0, t.dim); cv.fill(Rect::new(x + w - one, room.y, one, top), t.line); } x += w; } cv.clip = was.cut(&room); cv.fill(Rect::new(room.x, room.y + top - one, room.w, one), t.line); cv.fill(Rect::new(room.x + first - one, room.y, one, top), t.line);
    u.bar(cv, Rect { y: room.y + top, h: room.h - top, ..room }, g.top, high - top); cv.clip = was;
}
impl View for Files {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas, u: &Ui, r: Rect) {
        self.els.clear(); let h = u.z(36.0); self.head(a, cv, u, Rect { h, ..r }); let mut y = r.y + h; let was = cv.clip;
        if self.file.is_none() { if let Some(f) = self.filter.clone() {
            let b = Rect::new(r.x + u.z(8.0), y + u.z(6.0), r.w - u.z(16.0), u.z(28.0)); u.field(cv, b, u.keys); self.el(a, cv, u, b, El::Field); cv.icon(b.x as f32 + 15.0 * u.k, b.y as f32 + 14.0 * u.k, icon("magnifying-glass"), 13.0 * u.k, u.t.dim, false); let (x, w) = (b.x + u.z(28.0), b.w - u.z(56.0)); let at = b.y + u.z(18.2);
            if f.text.is_empty() { cv.text(x, at, "Filter files…", REGULAR, 12.0 * u.k, u.t.dim); } if u.keys { crate::view::field(cv, &f, x, at, w, 12.0 * u.k, &u.t, u.k); } else { cv.fit(x, at, w, &f.text, REGULAR, 12.0 * u.k, u.t.fg); }
            if !f.text.is_empty() { let q = Rect::new(b.x + b.w - u.z(26.0), b.y + u.z(4.0), u.z(20.0), u.z(20.0)); let p = self.el(a, cv, u, q, El::Clear); let hot = u.hot(a, p); if hot { cv.round(q, 6.0 * u.k, u.t.hover, 1.0, 4.0); } cv.icon(q.x as f32 + 10.0 * u.k, q.y as f32 + 10.0 * u.k, icon("x"), 12.0 * u.k, if hot { u.t.fg } else { u.t.dim }, false); }
            y += u.z(40.0) + u.one(); cv.fill(Rect::new(r.x, y - u.one(), r.w, u.one()), u.t.line);
        } }
        let b = Rect { y, h: (r.y + r.h - y).max(0), ..r }; cv.clip = b.cut(&was); if self.file.is_some() { self.view(a, cv, u, b); } else { self.rows(a, cv, u, b); } cv.clip = was;
    }
    fn click(&mut self, a: &mut App, host: &str, i: u32, n: u8) {
        let Some(e) = self.els.get(i as usize).cloned() else { return }; let act = |s: &str| Act::Beside(host.into(), s.into());
        match e {
            El::Crumb(p) => self.to_dir(a, host, Some(&p), None, false), El::Filter => self.filter(host, self.filter.is_none()), El::Refresh => self.again(a, host), El::Field => {} El::Clear => { if let Some(f) = &mut self.filter { *f = Field::default(); } self.sel = None; self.top = 0; }
            El::NewFile | El::NewDir => { let d = e == El::NewDir; a.ask_line(Dialog { mark: icon(if d { "folder-simple-plus" } else { "plus" }), hold: if d { "folder-name" } else { "file.js" }, ..Dialog::line(if d { "New folder" } else { "New file" }, "", act(&format!("{}|{}", if d { "mkdir" } else { "mkfile" }, self.dir))) }); }
            El::Copy | El::CopyFile => { let file = e == El::CopyFile; if file { crate::app::clip_file(self.place().into()) } else { set_clip(self.place().into(), false) } self.copied = Some((std::time::Instant::now(), file)); let h = host.to_owned(); std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(1550)); send(&h, "again", Value::Null); }); } El::Code => { let p = json!(self.place()); std::thread::spawn(move || api("shell:open-in-vscode", &[p])); } El::Reveal => crate::chatmenu::reveal(self.place()), El::Apart => { let p = json!(self.place()); std::thread::spawn(move || api("shell:open-document", &[p])); }
            El::Row(i) => self.open(a, host, i), El::At(i) => { let l; let p = if self.query().is_empty() { self.list.get(i) } else { l = self.found(); l.get(i) }.map(|e| e.path.clone()); if let Some(p) = p { self.mention(a, host, &p); } }
            El::Text => { let Some(at) = self.letter(a, a.scale) else { return }; let shift = a.mods.shift_key(); if let Shown::Text { lines, sel, .. } = &mut self.shown { *sel = Some(match (n, &sel) { (2, _) => { let (x, y) = code::word(&lines[at.0], at.1); Sel { a: (at.0, x), b: (at.0, y) } } (3, _) => Sel { a: (at.0, 0), b: if at.0 + 1 < lines.len() { (at.0 + 1, 0) } else { (at.0, lines[at.0].chars.len()) } }, (_, Some(s)) if shift => Sel { a: s.a, b: at }, _ => Sel { a: at, b: at } }); } if n > 1 { a.drag = Some(Drag::Beside(host.into(), 9, 0)); } } El::Grid(_) | El::Ground => {}
        }
    }
    fn right(&mut self, a: &mut App, host: &str, i: u32) {
        let act = |s: String| Act::Beside(host.into(), s); let it = |ic: &str, l: &'static str, s: String| Item::new(icon(ic), l, act(s)); let sep = |x: Item| Item { sep: true, ..x };
        let l = match self.els.get(i as usize) {
            Some(El::Row(i) | El::At(i)) => { let l; let searching = !self.query().is_empty(); let e = if searching { l = self.found(); l.get(*i) } else { self.list.get(*i) }; let Some(e) = e else { return }; self.sel = Some(*i); let p = &e.path; let d = if e.dir { p.clone() } else { above(&self.root, p).unwrap_or(self.root.clone()) };
                let mut l = vec![if e.dir { it("folder-open", "Expand / collapse", format!("dir|{p}")) } else { it("file-text", "Open", format!("file|{p}")) }]; if !e.dir { l.push(it("at", "Mention in chat", format!("at|{p}"))); } if e.dir { l.extend([sep(it("plus", "New file", format!("askfile|{d}"))), it("folder-simple-plus", "New folder", format!("askdir|{d}"))]); } l.extend([Item { logo: Some(("@vscode".into(), 0x0078d4)), ..it("code", "Open in VS Code", format!("code|{p}")) }, it("folder-open", "Show in folder", format!("reveal|{p}")), sep(it("files", if e.dir { "Copy folder" } else { "Copy file" }, format!("copyfile|{p}"))), it("copy", "Copy path", format!("copy|{p}")), it("copy", "Copy relative path", format!("copy|{}", rel(&self.root, p))), sep(it("pencil-simple", "Rename", format!("rename|{p}"))), Item { danger: true, ..it("trash", "Move to trash", format!("trash|{p}")) }]); l }
            Some(El::Text) => vec![Item { off: self.picked().is_none(), keys: "Ctrl+C".into(), ..it("copy", "Copy", "copysel|".into()) }, Item { keys: "Ctrl+A".into(), ..it("selection-all", "Select all", "allsel|".into()) }],
            Some(El::Ground) => { let d = self.place().to_owned(); vec![it("plus", "New file", format!("askfile|{d}")), it("folder-simple-plus", "New folder", format!("askdir|{d}")), sep(it("magnifying-glass", "Search files", "find|".into())), it("arrow-clockwise", "Refresh", "redo|".into()), Item { sep: true, logo: Some(("@vscode".into(), 0x0078d4)), ..it("code", "Open in VS Code", format!("code|{d}")) }, it("folder-open", "Show in folder", format!("reveal|{d}")), it("copy", "Copy path", format!("copy|{d}"))] }
            _ => return };
        let at = a.pointer(); a.open_items(Menu::new(at, l));
    }
    fn key(&mut self, a: &mut App, host: &str, e: &KeyEvent, m: ModifiersState) -> bool {
        let row = (28.0 * a.scale).round() as i32; let typing = self.file.is_none() && self.filter.is_some(); let ctrl = m.control_key() && !m.alt_key(); let c = if let Key::Character(c) = &e.logical_key { c.to_lowercase() } else { String::new() }; let n = if self.query().is_empty() { self.list.len() } else { self.found().len() };
        match &e.logical_key {
            Key::Named(NamedKey::ArrowLeft) if m.alt_key() => self.up(a, host), Key::Named(NamedKey::Escape) if typing => self.filter(host, false), Key::Character(_) if ctrl && c == "f" => self.filter(host, true),
            Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp) if self.file.is_none() => { if n == 0 { return true; } let d = e.logical_key == Key::Named(NamedKey::ArrowDown); let i = match self.sel { None => if d { 0 } else { n - 1 }, Some(i) => if d { (i + 1).min(n - 1) } else { i.saturating_sub(1) } }; self.sel = Some(i); self.see(row, i); }
            Key::Named(NamedKey::Enter) if self.file.is_none() => self.open(a, host, self.sel.unwrap_or(0)),
            _ if typing => { let Some(f) = &mut self.filter else { return true }; let was = f.text.clone(); f.key(e, m); if f.text != was { self.sel = None; self.top = 0; } }
            Key::Named(NamedKey::Backspace) => self.up(a, host), Key::Named(NamedKey::ArrowLeft) if self.file.is_none() => self.up(a, host),
            Key::Named(NamedKey::ArrowRight) if self.file.is_none() => if let Some(i) = self.sel.filter(|i| self.list.get(*i).is_some_and(|e| e.dir)) { self.open(a, host, i); },
            Key::Named(NamedKey::F2) => if let Some(p) = self.sel.and_then(|i| self.list.get(i)).map(|e| e.path.clone()) { self.did(a, host, "rename", &p, None); }, Key::Named(NamedKey::Delete) => if let Some(p) = self.sel.and_then(|i| self.list.get(i)).map(|e| e.path.clone()) { self.did(a, host, "trash", &p, None); },
            Key::Character(_) if ctrl && (c == "c" || c == "a") => self.did(a, host, if c == "c" { "copysel" } else { "allsel" }, "", None),
            Key::Named(k) => { let page = self.room.h - 2 * row; let by = match k { NamedKey::ArrowDown => row, NamedKey::ArrowUp => -row, NamedKey::PageDown | NamedKey::Space => page, NamedKey::PageUp => -page, NamedKey::Home => -self.tall, NamedKey::End => self.tall, _ => return false }; self.wheel(a, 0, by); }
            _ => return false,
        } true
    }
    fn text(&mut self, _a: &mut App, t: &str) { if self.file.is_none() { if let Some(f) = &mut self.filter { f.put(t); self.sel = None; self.top = 0; } } }
    fn wheel(&mut self, a: &mut App, x: i32, y: i32) {
        let p = a.pointer(); if let Shown::Grid(l) = &mut self.shown { if let Some(g) = l.iter_mut().find(|g| g.room.has(p.0, p.1)) { g.top += y; g.left += x; return; } } self.top = (self.top + y).clamp(0, (self.tall - self.room.h).max(0));
    }
    fn drag(&mut self, a: &mut App) { let y = a.pointer().1; if y < self.room.y { self.top -= 20; } else if y > self.room.y + self.room.h { self.top += 20; } self.top = self.top.clamp(0, (self.tall - self.room.h).max(0)); let Some(at) = self.letter(a, a.scale) else { return }; if let Shown::Text { sel: Some(s), .. } = &mut self.shown { s.b = at; } }
    fn did(&mut self, a: &mut App, host: &str, what: &str, v: &str, said: Option<&str>) {
        let run = |ch: &'static str, args: Vec<Value>, name: String| { let h = host.to_owned(); let ch = ch.to_owned(); std::thread::spawn(move || { let r = api(&ch, &args).unwrap_or_default(); send(&h, "made", json!([ch, r, name])); }); };
        let ask = |a: &mut App, l: &'static str, t: &str, ic: &str, w: &str, hold: &'static str| a.ask_line(Dialog { mark: icon(ic), hold, ..Dialog::line(l, t, Act::Beside(host.into(), format!("{w}|{v}"))) });
        match (what, said.map(str::trim)) {
            ("up", _) => self.up(a, host), ("dir", _) => self.to_dir(a, host, Some(v), None, false), ("file", _) => self.to_file(a, host, v, 0), ("at", _) => self.mention(a, host, v), ("askfile", _) => ask(a, "New file", "", "plus", "mkfile", "file.js"), ("askdir", _) => ask(a, "New folder", "", "folder-simple-plus", "mkdir", "folder-name"),
            ("mkfile" | "mkdir", Some(n)) if !n.is_empty() => run("fs:create", vec![json!(v), json!(n), json!(what == "mkdir")], n.into()), ("rename", None) => ask(a, "Rename", base(v), "pencil-simple", "rename", ""), ("rename", Some(n)) => if !n.is_empty() && n != base(v) { run("fs:rename", vec![json!(v), json!(n)], n.into()); },
            ("trash", _) => a.warn("Move to trash?", format!("Move “{}” to the trash?", base(v)), "Move to trash", Act::Beside(host.into(), format!("trashed|{v}"))), ("trashed", _) => run("fs:trash", vec![json!(v)], base(v).into()),
            ("find", _) => self.filter(host, true), ("redo", _) => self.again(a, host), ("copysel", _) => if let Some(t) = self.picked() { set_clip(t, false); }, ("allsel", _) => if let Shown::Text { lines, sel, .. } = &mut self.shown { *sel = Some(Sel { a: (0, 0), b: (lines.len() - 1, lines.last().map_or(0, |l| l.chars.len())) }); }, _ => {}
        }
    }
    fn told(&mut self, a: &mut App, host: &str, what: &str, v: &Value) {
        match what {
            "list" if v["turn"].as_u64() == Some(self.turn) => { self.state = if v["list"].is_array() { 1 } else { 2 }; self.list = v["list"].as_array().into_iter().flatten().map(|e| Entry { name: st(e, "name").into(), path: st(e, "path").into(), dir: e["dir"] == true }).collect(); if let Some(w) = self.want.take() { self.sel = self.list.iter().position(|e| norm(&e.path) == w); if let Some(i) = self.sel { self.see((28.0 * a.scale).round() as i32, i); } } }
            "git" => { self.known = true; self.git = v.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.chars().next()?))).collect(); self.dirs.clear(); for (p, s) in &self.git { let mut d = norm(p); while let Some(i) = d.rfind(['/', '\\']) { d = &d[..i]; if d.len() <= self.root.len() { break; } if *s == 'M' || !self.dirs.contains_key(d) { self.dirs.insert(d.into(), *s); } } } }
            "all" => self.all = Some(v.as_array().or(v["files"].as_array()).into_iter().flatten().filter(|f| f["dir"] != true).filter_map(|f| f["rel"].as_str().or(f.as_str()).map(str::to_owned)).collect()),
            "view" => { let mut l = READ.lock().unwrap(); let Some(i) = l.iter().position(|r| Some(r.0) == v.as_u64()) else { return }; let (n, s) = l.remove(i); drop(l); if n != self.turn { return; } self.shown = match s { Shown::Media(u) => { let mut t = Tab::new(None, Some(base(self.place()).into())); t.set("type", json!("browser")); t.set("url", json!(u)); t.set("bare", json!(true)); let id = t.id.clone(); a.extras.insert(id.clone(), t); Shown::Media(id) } s => s }; }
            "dir" if v[0].as_u64() == Some(self.turn) => { let p = st1(v, 1); self.to_dir(a, host, Some(&p), None, false); }
            "made" => { let bad = v[1].is_null() || v[1] == false; let n = st1(v, 2); match v[0].as_str() { Some("fs:create") if bad => a.say(&format!("Could not create {n}")), Some("fs:rename") if bad => a.say(&format!("Could not rename it to {n}")), Some("fs:trash") if bad => a.say(&format!("Could not move {n} to the trash")), Some("fs:create") => { self.all = None; let p = st1(v, 1); if std::path::Path::new(&p).is_dir() { self.to_dir(a, host, Some(&p), None, true); } else { self.known = false; self.to_file(a, host, &p, 0); self.state = 0; } return; } _ => {} } self.again(a, host); }
            _ => {}
        }
    }
    fn tip(&self, i: u32) -> Option<String> {
        let entry = |i: usize| if self.query().is_empty() { self.list.get(i).map(|e| e.path.clone()) } else { self.found().get(i).map(|e| e.path.clone()) };
        Some(match self.els.get(i as usize)? { El::Crumb(p) => p.clone(), El::Filter => "Filter files (Ctrl+F)".into(), El::NewFile => "New file".into(), El::NewDir => "New folder".into(), El::Refresh => "Refresh".into(), El::Copy => "Copy path".into(), El::CopyFile => "Copy file".into(), El::Code => "Open in VS Code".into(), El::Reveal if self.file.is_some() && !matches!(self.shown, Shown::Note(..)) => "Show in folder".into(), El::Row(i) => entry(*i)?, El::At(_) => "Mention in chat".into(), El::Clear => "Clear filter".into(), _ => return None })
    }
    fn words(&self) -> bool { matches!(self.shown, Shown::Text { sel: Some(_), .. }) && self.file.is_some() }
}
fn st1(v: &Value, i: usize) -> String { v[i].as_str().unwrap_or("").into() }
impl Files { fn picked(&self) -> Option<String> { let Shown::Text { lines, sel: Some(s), .. } = &self.shown else { return None }; s.text(lines.iter().enumerate()) } }
impl App {
    /// Words into a chat's message, after what is there.
    pub fn write_in(&mut self, id: &str, t: &str) { self.focus(id); let Some(c) = self.chats.get_mut(id) else { return }; let gap = if c.edit.text.is_empty() || c.edit.text.ends_with(char::is_whitespace) { "" } else { " " }; let new = format!("{}{gap}{t}", c.edit.text); c.edit.set(&new); c.chips(); c.news = true; self.keep_draft(id); self.redraw_chat(id); self.caret(); }
/// What the mouse looks like over a part of a panel: 0 a hand, 1 for text, 2 an arrow.
    pub fn beside_cursor(&self, h: &str, p: Part) -> u8 {
        let i = match p { Part::El(i) => i, Part::Ground | Part::Strip | Part::TermStrip => return 2, _ => return 0 }; let Some(p) = self.beside.get(h).and_then(|b| b.pages.get(b.at)) else { return 2 };
        match &p.kind { crate::panel::Kind::Files(f) => match f.els.get(i as usize) { Some(El::Text | El::Field) => 1, Some(El::Grid(_)) => 2, _ => 0 }, crate::panel::Kind::Diff(d) => d.cursor(i, self.pointer().0), _ => 2 }
    }
    /// The search of its files.
    pub fn panel_field(&mut self, h: &str) -> Option<&mut Field> { let b = self.beside.get_mut(h)?; match &mut b.pages.get_mut(b.at)?.kind { crate::panel::Kind::Files(f) if f.seek => f.filter.as_mut(), _ => None } }
    /// Whether what one types goes to a comment in a panel: its caret blinks.
    pub fn panel_types(&self) -> bool { self.panel_active().and_then(|h| self.beside.get(&h)).and_then(|b| b.pages.get(b.at)).is_some_and(|p| matches!(&p.kind, crate::panel::Kind::Diff(d) if d.types())) }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn places() {
        assert_eq!(above("/a/b", "/a/b/c/d.txt").as_deref(), Some("/a/b/c")); assert_eq!(above("/a/b", "/a/b"), None); assert_eq!(above("/a/b", "/x").as_deref(), Some("/")); assert_eq!(above("C:\\p", "C:\\p\\src").as_deref(), Some("C:\\p"));
        assert_eq!(crumbs("/a/b", "/a/b/c/d").iter().map(|c| &*c.1).collect::<Vec<_>>(), ["/a/b", "/a/b/c", "/a/b/c/d"]); assert_eq!(crumbs("/a/b", "/x/y").iter().map(|c| &*c.1).collect::<Vec<_>>(), ["/x", "/x/y"]); assert_eq!(crumbs("/a/b", "/a/b").len(), 1); assert_eq!(crumbs("C:\\p", "C:\\p\\src")[1].1, "C:\\p\\src"); assert!(!within("/a/b", "/a/bc"));
    }
    #[test] fn tables() {
        let g = table("a,\"b, \"\"c\"\"\"\r\n-1.5,x\n\n", ',', "t"); assert_eq!(g.cols, 2); assert_eq!(g.rows[0].1[1].0, "b, \"c\""); assert_eq!(g.rows[1].1[0], ("-1.5".into(), true)); assert_eq!(g.rows.len(), 60); assert!(!g.cut);
        assert_eq!((letters(0), letters(25), letters(26), letters(701)), ("A".into(), "Z".into(), "AA".into(), "ZZ".into())); assert_eq!(day(45658.0, false, true, false), "2025-01-01"); assert_eq!(day(45658.5, true, true, false), "2025-01-01 12:00");
        let p = json!({ "xl/workbook.xml": r#"<workbook xmlns:r="u"><sheets><sheet name="One" r:id="r1"/></sheets></workbook>"#, "xl/_rels/workbook.xml.rels": r#"<R><Relationship Id="r1" Target="worksheets/sheet1.xml"/></R>"#, "xl/sharedStrings.xml": "<sst><si><t>Name</t></si><si><r><t>a</t></r><r><t>b</t></r></si></sst>", "xl/styles.xml": r#"<s><cellXfs><xf numFmtId="0"/><xf numFmtId="14"/></cellXfs></s>"#, "xl/worksheets/sheet1.xml": r#"<w><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1" t="s"><v>1</v></c></row><row r="3"><c r="B3" s="1"><v>45658</v></c></row></sheetData></w>"# });
        let g = sheets(&p).unwrap(); assert_eq!((g[0].name.as_str(), g[0].cols, g[0].rows[1].0), ("One", 3, 3)); assert_eq!(g[0].rows[0].1[2].0, "ab"); assert_eq!(g[0].rows[1].1[1].0, "2025-01-01");
    }
}
