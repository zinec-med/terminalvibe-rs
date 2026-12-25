//! What the text of a terminal points to: web addresses, picture files, and the "[Image #1]" and "[Pasted text #2 +8 lines]"
//! agents print for what was pasted. The mouse over one underlines it and shows what it is; Ctrl+click opens it.
use crate::app::{set_clip, App, Hit, Pane};
use crate::chatmenu::name_of;
use crate::font::{MEDIUM, REGULAR};
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::pics::{decode, Pic};
use crate::sheet::Sheet;
use crate::term::{self, Screen};
use crate::theme::mix;
use crate::{tell, Ev};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Line, Point};
use alacritty_terminal::term::TermMode;
use regex::Regex;
use serde_json::{json, Value};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

#[derive(Clone, PartialEq, Debug)] pub enum What { Web(String), File(String), Image { n: i64, draft: bool, later: usize }, Paste { n: i64, lines: i64 } }
/// `cells`: the line, counted from the first kept, and the cells from and to. `prompt`: the message it belongs to.
#[derive(Clone, PartialEq, Debug)] pub struct Ref { pub what: What, pub label: String, pub prompt: String, pub cells: Vec<(i64, usize, usize)> }
/// What was pasted into a terminal, the newest last: an agent that hasn't sent it yet has it nowhere else.
#[derive(Default)] pub struct Pasted { pub texts: Vec<String>, pub files: Vec<String> }
/// What one turned out to be. A picture comes with where it is from.
#[derive(Debug)] pub enum Found { Pic(Pic, String), Text(String), Bad(String) }
enum Shows { Waits, Pic(Rc<Pic>, i32, i32), Text(Vec<String>, String), Bad(String) }
/// The one under the mouse. `src`: what the big view opens.
pub struct Over { pub tab: String, at: (i32, i32), pub is: Ref, turn: u64, mouse: (i32, i32), shows: Option<Shows>, src: Option<Found>, open: bool }
static TURN: AtomicU64 = AtomicU64::new(1);

impl Pasted {
    pub fn add(&mut self, t: &str) { let t = t.replace("\r\n", "\n").replace('\r', "\n"); for (_, _, p) in pictures(&t) { self.file(p); } self.texts.push(t); if self.texts.len() > 20 { self.texts.remove(0); } }
    pub fn file(&mut self, p: String) { self.files.push(p); if self.files.len() > 20 { self.files.remove(0); } }
}

/// Paths of pictures in a text, quoted or bare, and where: from and to, in letters.
pub fn pictures(t: &str) -> Vec<(usize, usize, String)> {
    static PATH: LazyLock<Regex> = LazyLock::new(|| { let q = r#"((?:~|[a-z]:)?[\\/][^'"\n]*?\.(?:png|jpe?g|gif|webp|bmp))"#; Regex::new(&format!(r#"(?i)'{q}'|"{q}"|((?:~|[a-z]:)?[\\/][^\s'"`()<>\[\]{{}}|]*)"#)).unwrap() });
    static END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.(?:png|jpe?g|gif|webp|bmp)$").unwrap());
    let (mut out, mut from) = (vec![], 0);
    while let Some(m) = PATH.captures_at(t, from) {
        let (s, e) = if let Some(b) = m.get(3) {
            let before = t[..b.start()].chars().next_back(); let w = b.as_str(); let e = if END.is_match(w) { w.len() } else { let c = w.trim_end_matches(['.', ',', ':', ';', '!', '?']); if w.len() - c.len() == 1 && END.is_match(c) { c.len() } else { 0 } };
            if e == 0 || before.is_some_and(|c| c.is_ascii_alphanumeric() || "_.:/~\\-".contains(c)) { from = b.start() + b.as_str().chars().next().map_or(1, char::len_utf8); if e == 0 && before.is_none_or(|c| c.is_whitespace()) { from = b.end().max(from); } continue; }
            (b.start(), b.start() + e)
        } else { let b = m.get(1).or(m.get(2)).unwrap(); (b.start(), b.end()) };
        from = m.get(0).unwrap().end(); let n = t[..s].chars().count(); out.push((n, n + t[s..e].chars().count(), t[s..e].into()));
    }
    out
}

/// Rows put together: the letters, and the cell each is in.
#[derive(Default)] struct Joined { t: Vec<char>, at: Vec<Option<(i64, usize)>> }
impl Joined {
    fn cells(&self, from: usize, to: usize) -> Vec<(i64, usize, usize)> { let mut l: Vec<(i64, usize, usize)> = vec![]; for (y, x) in self.at[from..to].iter().flatten() { match l.last_mut() { Some(c) if c.0 == *y => c.2 = x + 1, _ => l.push((*y, *x, x + 1)) } } l }
    fn cut(&mut self, n: usize) { self.t.truncate(n); self.at.truncate(n); }
    fn trimmed(&self) -> usize { self.t.iter().rposition(|c| !c.is_whitespace()).map_or(0, |i| i + 1) }
}
impl Screen {
    fn all_rows(&self) -> (i32, i32) { (self.term.topmost_line().0, self.term.bottommost_line().0) }
    /// A row for reading: blanks are spaces.
    fn row_of(&self, l: i32) -> (Vec<char>, Vec<Option<(i64, usize)>>) { let (mut t, c) = self.letters(Line(l)); for x in &mut t { if x.is_control() { *x = ' '; } } let n = self.nth(Line(l)); (t, c.into_iter().map(|c| Some((n, c))).collect()) }
    fn goes_on(&self, l: i32) -> bool { l > self.all_rows().0 && self.wraps(Line(l - 1)) }
    fn says(&self, l: i32) -> String { self.row_of(l).0.into_iter().collect::<String>().trim_end().into() }
    /// What is at a cell.
    pub fn refer(&self, p: Point) -> Option<Ref> {
        if let Some((l, cells)) = self.link_at(p) { return Some(Ref { what: What::Web(l), label: String::new(), prompt: String::new(), cells }); }
        let here = (self.nth(p.line), p.column.0); let on = |c: &Vec<(i64, usize, usize)>| c.iter().any(|c| c.0 == here.0 && (c.1..c.2).contains(&here.1)); let (top, end) = self.all_rows(); let y = p.line.0;
        self.chip(y, top, end, &on).or_else(|| self.pic_path(y, top, end, &on))
    }
    /// "[Image #1]" and its like. They wrap in the middle of a word or at a space, and an agent pads its box to the edge: any blank between two rows counts as one.
    fn chip(&self, y: i32, top: i32, end: i32, on: &dyn Fn(&Vec<(i64, usize, usize)>) -> bool) -> Option<Ref> {
        static CHIP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[(?:Image #(\d+)|Pasted text #(\d+)(?: \+(\d+) lines?)?)\]").unwrap()); static SENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*[❯›>]\s+(.*\S)").unwrap()); static LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*[❯›](\s|$)").unwrap());
        let mut j = Joined::default();
        for l in (y - 2).max(top)..=(y + 2).min(end) {
            let (t, at) = self.row_of(l); let (keep, lead) = (j.trimmed(), t.iter().take_while(|c| c.is_whitespace()).count()); let mut skip = 0;
            if !j.t.is_empty() && (!self.goes_on(l) || keep < j.t.len() || lead > 0) { j.cut(keep); j.t.push(' '); j.at.push(None); skip = lead; }
            j.t.extend(&t[skip..]); j.at.extend(&at[skip..]);
        }
        let s: String = j.t.iter().collect();
        for m in CHIP.captures_iter(&s) {
            let w = m.get(0).unwrap(); let from = s[..w.start()].chars().count(); let cells = j.cells(from, from + w.as_str().chars().count()); if !on(&cells) { continue; }
            // The message is the nearest prompt line at or above it. None below: this is the box, not sent yet.
            let (mut prompt, mut at) = (String::new(), y); for l in ((y - 39).max(top)..=y).rev() { if let Some(p) = SENT.captures(&self.says(l)) { (prompt, at) = (p[1].into(), l); break; } }
            let below: Vec<i32> = (at.max(y) + 1..=end).filter(|l| LINE.is_match(&self.says(*l))).collect(); let later = below.iter().take(below.len().saturating_sub(1)).filter(|l| SENT.captures(&self.says(**l)).is_some_and(|p| p[1] == prompt)).count();
            let n = |i: usize| m.get(i).and_then(|x| x.as_str().parse().ok()).unwrap_or(0);
            return Some(if m.get(1).is_some() { Ref { what: What::Image { n: n(1), draft: below.is_empty(), later }, label: format!("Image #{}", &m[1]), prompt, cells } } else { Ref { what: What::Paste { n: n(2), lines: n(3) }, label: format!("Pasted text #{}", &m[2]), prompt, cells } });
        }
        None
    }
    /// A picture's path. One that an agent broke over two rows itself is put together again, if there is such a file.
    fn pic_path(&self, y: i32, top: i32, end: i32, on: &dyn Fn(&Vec<(i64, usize, usize)>) -> bool) -> Option<Ref> {
        static OPEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^['"(]?(?:~|[A-Za-z]:)?[\\/][^\s'"`()<>\[\]{}|]*$"#).unwrap()); static DONE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.(?:png|jpe?g|gif|webp|bmp)$").unwrap());
        let (mut j, mut glued) = (Joined::default(), vec![]);
        for l in (y - 8).max(top)..=(y + 8).min(end) {
            let (t, at) = self.row_of(l); let on = self.goes_on(l); let lead = t.iter().take_while(|c| c.is_whitespace()).count(); let mut skip = 0;
            if !j.t.is_empty() && (!on || lead > 0) {
                let keep = j.trimmed(); let from = j.t[..keep].iter().rposition(|c| c.is_whitespace()).map_or(0, |i| i + 1); let tail: String = j.t[from..keep].iter().collect();
                if OPEN.is_match(&tail) && !DONE.is_match(&tail) && t.get(lead).is_some_and(|c| !"'\"`()<>[]{}|".contains(*c)) { j.cut(keep); glued.push(keep); skip = lead; } else if !on { j.t.push('\n'); j.at.push(None); }
            }
            j.t.extend(&t[skip..]); j.at.extend(&at[skip..]);
        }
        for (a, b, p) in pictures(&j.t.iter().collect::<String>()) {
            let cells = j.cells(a, b); if !on(&cells) { continue; } if glued.iter().any(|g| a < *g && *g < b) && tv_core::files::read_image(&json!(p), &json!({ "probe": true }))["ok"] != true { return None; }
            return Some(Ref { label: name_of(&p).into(), what: What::File(p), prompt: String::new(), cells });
        }
        None
    }
}

/// Read what one points to. `other`: another agent than Claude Code, whose own notes say nothing of it.
fn load(r: &Ref, had: (Vec<String>, Vec<String>), other: bool, sid: Value, cwd: Value) -> Found {
    let none = || Found::Bad(format!("{} wasn’t found in this pane or Claude’s history", r.label)); let data = |v: &Value| Some(format!("data:{};base64,{}", v["mediaType"].as_str()?, v["data"].as_str()?)); let shown = |s: String| crate::pics::bytes(&s).and_then(|b| decode(&b)).map(|p| Found::Pic(p, s));
    let file = |p: &str| { let v = tv_core::files::read_image(&json!(p), &Value::Null); match v["data"].as_str().and_then(tv_core::util::unb64).and_then(|b| decode(&b)) { Some(pic) => Found::Pic(pic, p.into()), None => Found::Bad(match v["error"].as_str() { Some("too-large") => format!("Too large to preview ({} MB)", (v["size"].as_f64().unwrap_or(0.0) / 1048576.0).round()), Some("missing") => "File not found".into(), Some("denied") => "Permission denied".into(), Some("not-image") => "Not an image file".into(), Some("invalid") => "Only absolute or ~/ paths can be previewed".into(), _ => "Couldn’t read this file".into() }) } };
    match &r.what {
        What::File(p) => file(p), What::Web(_) => none(),
        What::Paste { n, lines } => {
            if let Some(t) = had.0.iter().rev().find(|t| t.matches('\n').count() as i64 == *lines) { return Found::Text(t.clone()); } if other { return none(); }
            tv_core::pasted::claude_paste(&json!({ "n": n, "lines": lines, "prompt": r.prompt })).as_str().map_or_else(none, |t| Found::Text(t.replace("\r\n", "\n").replace('\r', "\n")))
        }
        What::Image { n, draft, later } => {
            // Not sent yet: the pictures of the box, in the order of their numbers, are the last ones pasted here.
            if let (true, Some(last)) = (*draft, had.1.last()) { let mut l: Vec<i64> = Regex::new(r"\[Image #(\d+)\]").unwrap().captures_iter(&r.prompt).filter_map(|m| m[1].parse().ok()).collect(); l.sort(); let p = l.iter().position(|x| x == n).filter(|_| l.len() <= had.1.len()).map_or(last, |i| &had.1[had.1.len() - l.len() + i]); if let f @ Found::Pic(..) = file(p) { return f; } }
            let v = if other { tv_core::pasted::codex_image(&json!({ "n": n, "prompt": r.prompt, "files": had.1, "later": later })) } else { tv_core::pasted::claude_image(&json!({ "sessionId": sid, "cwd": cwd, "n": n, "prompt": r.prompt })) };
            data(&v).and_then(shown).unwrap_or_else(none)
        }
    }
}

impl App {
    /// Look at what is under the mouse. `new`: also when it is in the same cell as before.
    pub fn refer_look(&mut self, new: bool) {
        let at = match &self.hover { Hit::Term(t) if self.menu.is_none() && self.drag.is_none() => self.cell(t).map(|c| (t.clone(), (c.0, c.1))), _ => None };
        let Some((t, at)) = at else { return self.refer_drop() }; if !new && self.refer.as_ref().map_or(self.refer_at == Some(at), |o| o.tab == t && o.at == at) { return; } self.refer_at = Some(at);
        let r = term::get(&t).and_then(|v| { let s = v.screen.lock(); if at.0 < 0 || at.1 < 0 || at.0 >= s.size.rows as i32 || at.1 >= s.size.cols as i32 { return None; } s.refer(s.point(at.0, at.1)) });
        let Some(r) = r else { return self.refer_drop() };
        if let Some(o) = &mut self.refer { if o.tab == *t && o.is == r { o.at = at; return; } }
        self.refer_drop(); self.refer_at = Some(at); let turn = TURN.fetch_add(1, SeqCst); let web = matches!(r.what, What::Web(_));
        if let Some(v) = term::get(&t) { v.screen.lock().marked = r.cells.clone(); } self.refer_rows(&t, &r);
        self.refer = Some(Over { tab: t, at, is: r, turn, mouse: self.pointer(), shows: (!web).then_some(Shows::Waits), src: None, open: false }); if !web { self.untip(); self.all = true; self.refer_load(turn); }
    }
    fn refer_load(&mut self, turn: u64) {
        let Some(o) = &self.refer else { return }; let Some(v) = term::get(&o.tab) else { return }; let r = o.is.clone(); let had = { let s = v.screen.lock(); (s.pasted.texts.clone(), s.pasted.files.clone()) };
        let other = self.last_agent.get(&o.tab).is_some_and(|a| *a != "claude"); let of = o.tab.clone();
        let (sid, cwd) = if self.is_chat(&of) { let c = self.chat_of(&of); (c["segments"].as_array().and_then(|l| l.iter().rev().find(|s| s["sessionId"].is_string())).map_or(Value::Null, |s| s["sessionId"].clone()), json!(self.chat_cwd(&of))) } else { let tab = self.model.of_tab(&of).and_then(|w| w.tab(&of)); let own = |k: &str| tab.as_ref().and_then(|t| t.str(k)).map_or(Value::Null, |s| json!(s)); (own("claudeSessionId"), own("cwd")) };
        std::thread::spawn(move || tell(Ev::Refer(turn, load(&r, had, other, sid, cwd))));
    }
    /// The rows it is on are painted anew.
    fn refer_rows(&mut self, tab: &str, r: &Ref) { let Some(v) = term::get(tab) else { return }; let (first, rows) = { let s = v.screen.lock(); (s.nth(s.point(0, 0).line), s.size.rows) }; if let Some(p) = self.panes.iter_mut().find(|p: &&mut Pane| p.tab.as_deref() == Some(tab)) { p.rows.resize(rows, false); for c in &r.cells { if let Some(x) = usize::try_from(c.0 - first).ok().and_then(|i| p.rows.get_mut(i)) { *x = true; } } self.tick = true; } }
    pub fn refer_drop(&mut self) { self.refer_at = None; let Some(o) = self.refer.take() else { return }; if let Some(v) = term::get(&o.tab) { v.screen.lock().marked.clear(); } self.refer_rows(&o.tab, &o.is); if o.shows.is_some() { self.all = true; } }
    /// It was read.
    pub fn refer_found(&mut self, turn: u64, f: Found) {
        let k = self.scale; let Some(o) = self.refer.as_mut().filter(|o| o.turn == turn) else { return }; if std::mem::take(&mut o.open) { return self.refer_view(f); }
        let commas = |n: usize| { let s = n.to_string(); s.chars().enumerate().fold(String::new(), |mut o, (i, c)| { if i > 0 && (s.len() - i) % 3 == 0 { o.push(','); } o.push(c); o }) };
        let s = match &f {
            Found::Pic(p, _) => { let s = (350.0 / p.w as f32).min(260.0 / p.h as f32).min(1.0) * k; Shows::Pic(Rc::new(p.sized(((p.w as f32 * s) as i32).max(1), ((p.h as f32 * s) as i32).max(1), false)), p.w, p.h) }
            Found::Text(t) => { let l: Vec<&str> = t.split('\n').collect(); let info = format!("{} lines · {} chars", l.len(), commas(t.encode_utf16().count())); let mut v: Vec<String> = l.iter().take(18).map(|l| l.chars().take(600).collect()).collect(); if l.len() > 18 { v.push("…".into()); } Shows::Text(v, info) }
            Found::Bad(m) => Shows::Bad(m.clone()),
        };
        // The picture itself isn't kept: it is read again when it is opened.
        if o.shows.is_some() { o.shows = Some(s); } o.src = Some(match f { Found::Pic(_, s) => Found::Pic(Pic { w: 0, h: 0, px: vec![] }, s), f => f }); self.all = true;
    }
    fn refer_view(&mut self, f: Found) {
        let tab = self.refer.as_ref().map(|o| o.tab.clone()).unwrap_or_default(); self.refer_drop();
        match f { Found::Pic(_, s) => self.open_sheet(Box::new(crate::viewer::Viewer::new(&tab, vec![s.strip_prefix("~/").map_or(s.clone(), |r| tv_core::util::home().join(r).to_string_lossy().into_owned())], 0))), Found::Text(t) => self.open_sheet(Box::new(Paper::new(&t))), Found::Bad(m) => self.say(&m) }
    }
    /// A press on what the text points to. True: it is dealt with.
    pub fn refer_press(&mut self, tab: &str) -> bool {
        self.refer_look(true); let (ctrl, alt, shift) = (self.mods.control_key(), self.mods.alt_key(), self.mods.shift_key()); let Some(o) = self.refer.as_mut().filter(|o| o.tab == tab) else { return false };
        if !ctrl || alt { if o.shows.take().is_some() { self.all = true; } if shift || !term::get(tab).is_some_and(|v| v.screen.lock().mode().intersects(TermMode::MOUSE_MODE)) { return false; } self.focus(tab); return true; }
        if let What::Web(l) = &o.is.what { let l = l.clone(); self.refer_drop(); self.open_term_link(tab, &l); return true; }
        match o.src.take() { Some(f) => self.refer_view(f), None => o.open = true } true
    }
    /// Something is under the mouse that opens.
    pub fn refers(&self) -> bool { self.refer.is_some() }

    /// The little window at the mouse.
    pub fn refer_paint(&mut self, cv: &mut Canvas) {
        let Some(o) = &self.refer else { return }; let Some(s) = &o.shows else { return }; let (t, k) = (self.theme.clone(), self.scale); let z = |v: f32| (v * k).round() as i32; let (sw, sh) = self.size; let sz = 11.0 * k; let line = z(15.4); let one = z(1.0).max(1);
        let hint = "Ctrl+click to open"; let title = &o.is.label; let gap = z(8.0); let tail = |cv: &mut Canvas, l: &str, w: i32, weight: usize| { if cv.width(l, weight, sz) <= w { return l.to_owned(); } let mut c: Vec<char> = l.chars().collect(); while !c.is_empty() { c.pop(); let s = c.iter().collect::<String>() + "…"; if cv.width(&s, weight, sz) <= w { return s; } } String::new() };
        // Inside its border and the 4 around: what it shows, then the words under it.
        let ms = 11.5 * k; let (cw, lh) = (0.6 * ms, z(17.25)); let (w, h, rows): (i32, i32, Vec<String>) = match s {
            Shows::Waits | Shows::Bad(_) => { let l = if let Shows::Bad(m) = s { m } else { title }; let most = z(350.0) - z(34.0); let l = crate::view::wrap(cv, l, most, sz).into_iter().map(|l| l.into_iter().map(|p| p.0).collect::<String>()).collect::<Vec<_>>(); let w = l.iter().map(|l| cv.width(l, MEDIUM, sz)).max().unwrap_or(0); (w + z(34.0), z(8.0) + line * l.len().max(1) as i32, l) }
            Shows::Pic(p, ..) => (p.w.max(z(110.0)), p.h, vec![]),
            Shows::Text(l, _) => { let most = ((z(510.0).min(sw - z(26.0)) - z(20.0)) as f32 / cw) as usize; let l: Vec<String> = l.iter().flat_map(|l| folded(l, most)).collect(); let n = (z(264.0) / lh) as usize; let w = l.iter().map(|l| l.chars().count()).max().unwrap_or(0); (((w as f32 * cw).ceil() as i32 + z(20.0)).max(z(110.0)), l.len().min(n) as i32 * lh + z(16.0), l.into_iter().take(n).collect()) }
        };
        let info = match s { Shows::Pic(_, pw, ph) => format!("{pw}×{ph}"), Shows::Text(_, i) => i.clone(), _ => String::new() }; let two = !info.is_empty() && cv.width(&info, REGULAR, sz) + gap + cv.width(hint, REGULAR, sz) > w - z(12.0); let foot = if info.is_empty() { 0 } else { z(8.0) + line * if two { 3 } else { 2 } + z(2.0) * if two { 2 } else { 1 } };
        let (bw, bh) = (w + 2 * (z(4.0) + one), h + foot + 2 * (z(4.0) + one)); let mut y = o.mouse.1 + z(14.0); if y + bh > sh - z(8.0) { y = (o.mouse.1 - bh - z(10.0)).max(z(8.0)); } let x = (o.mouse.0 - z(12.0)).min(sw - bw - z(8.0)).max(z(8.0));
        let r = Rect::new(x, y, bw, bh); let rad = 16.0 * k; cv.shadow(r, rad, 24.0 * k, z(8.0), 0.33); cv.round(r, rad, t.bg, 1.0, 4.0); cv.frame(r, rad, k, t.border); let (x, y) = (r.x + one + z(4.0), r.y + one + z(4.0));
        match s {
            Shows::Waits | Shows::Bad(_) => { let bad = matches!(s, Shows::Bad(_)); cv.icon((x + z(6.0)) as f32 + 7.0 * k, (y + h / 2 + z(2.0)) as f32, icon(if bad { "warning-circle" } else { "circle-notch" }), 14.0 * k, if bad { t.error } else { t.dim }, false); for (i, l) in rows.iter().enumerate() { cv.text(x + z(28.0), y + z(6.0) + i as i32 * line + z(11.6), l, MEDIUM, sz, t.muted); } return; }
            Shows::Pic(p, ..) => cv.picture(Rect::new(x, y, p.w, p.h), p, 10.0 * k, 4.0, 1.0),
            Shows::Text(..) => { cv.round(Rect::new(x, y, w, h), 10.0 * k, t.surface, 1.0, 4.0); let clip = cv.clip; for (i, l) in rows.iter().enumerate() { let mut lx = (x + z(10.0)) as f32; for c in l.chars() { if c != ' ' { cv.letter(lx.round() as i32, y + z(8.0) + i as i32 * lh + z(12.4), c, false, false, ms, t.fg, clip); } lx += cw; } } }
        }
        let mut b = y + h + z(6.0) + z(11.6); let l = tail(cv, title, w - z(12.0), MEDIUM); cv.text(x + z(6.0), b, &l, MEDIUM, sz, t.muted); b += line + z(2.0); cv.text(x + z(6.0), b, &info, REGULAR, sz, t.dim); if two { b += line + z(2.0); } let hw = cv.width(hint, REGULAR, sz); cv.text(x + w - z(6.0) - hw, b, hint, REGULAR, sz, t.dim);
    }

    /// Files dropped on a terminal: their paths are typed there.
    pub fn drop_on_term(&mut self, id: &str, l: &[std::path::PathBuf]) {
        if term::get(id).is_none() || l.is_empty() || self.model.of_tab(id).and_then(|w| w.tab(id)).is_some_and(|t| t.is("locked")) { return; } let shell = self.shell_of(id); let codex = l.iter().any(|p| crate::md::is_image(&p.to_string_lossy())) && self.last_agent.get(id) == Some(&"codex") && self.running.contains_key(id); let mut plain = vec![];
        // Codex takes a quoted path for a picture when it is all that is pasted.
        for p in l { let p = p.to_string_lossy(); if codex && crate::md::is_image(&p) { self.pasted(id, &crate::app::quoted(&p, &shell, true)); } else { plain.push(crate::app::quoted(&p, &shell, false)); } }
        if !plain.is_empty() { self.pasted(id, &(plain.join(" ") + " ")); } self.focus(id);
        let s = if l.len() == 1 { "File added to draft".into() } else { format!("{} files added to draft", l.len()) }; self.term_note(id, &s, crate::snapshot::Kind::Done, 4000);
    }
    pub fn note_tick(&mut self, now: Instant) -> Option<Instant> { let u = self.dropped_note.as_ref()?.until; if u <= now { self.dropped_note = None; self.all = true; return None; } Some(u) }
    pub fn note_paint(&mut self, cv: &mut Canvas) {
        let Some(crate::snapshot::Note { id, text: s, kind, .. }) = &self.dropped_note else { return }; let Some(p) = self.panes.iter().find(|p| p.tab.as_ref() == Some(id)) else { return }; let (t, k) = (&self.theme, self.scale); let z = |v: f32| (v * k).round() as i32;
        let most = z(356.0).min(p.area.w * 9 / 10); let part = tv_ui::wrap::wrap(cv.fonts, s, most - z(56.0), MEDIUM, 13.0 * k); let l: Vec<&str> = part.into_iter().map(|r| s[r].trim_end()).collect(); let w = l.iter().map(|l| cv.width(l, MEDIUM, 13.0 * k)).max().unwrap_or(0) + z(28.0 + 26.0 + 2.0); let h = z(30.0) + z(20.0) * l.len().max(1) as i32;
        let r = Rect::new(p.area.x + p.area.w - w - z(12.0), p.area.y + z(12.0), w, h); let rad = 16.0 * k; cv.shadow(r, rad, 12.0 * k, z(4.0), 0.2); cv.round(r, rad, t.surface, 1.0, 4.0); cv.frame(r, rad, k, t.line);
        for (i, l) in l.iter().enumerate() { cv.text(r.x + z(41.0), r.y + z(29.6) + z(20.0) * i as i32, l, MEDIUM, 13.0 * k, t.fg); }
        let ic = Rect::new(r.x + z(15.0), r.y + z(17.0), z(16.0), z(16.0)); let (name, c) = match kind { crate::snapshot::Kind::Busy => { crate::shelf::spinner(cv, ic, t.muted, crate::shelf::turn()); let s = (ic, t.surface, t.muted); self.spins.push(s); return; } crate::snapshot::Kind::Done => ("check-circle", t.palette[2]), crate::snapshot::Kind::Bad => ("warning-circle", t.error) };
        cv.icon(ic.x as f32 + 8.0 * k, r.y as f32 + 25.0 * k, icon(name), 16.0 * k, c, false);
    }
    /// A picture from the clipboard, kept in a file. Claude Code takes it from the clipboard itself when it gets its key for that; others get the path.
    pub fn pasted_pic(&mut self, id: &str, p: &str) {
        let now = tv_core::terms::running(id); let agent = if now["running"] == true { now["name"].as_str().and_then(crate::cli::agent_of) } else { None };
        if agent == Some("claude") { if let Some(v) = term::get(id) { v.screen.lock().pasted.file(p.into()); } self.send(id, if cfg!(windows) { b"\x1bv" } else { b"\x16" }); self.caret(); } else { let q = crate::app::quoted(p, &self.shell_of(id), agent == Some("codex")); self.pasted(id, &q); }
    }
    pub fn shell_of(&mut self, id: &str) -> String { self.model.of_tab(id).and_then(|w| w.tab(id)).and_then(|t| t.str("shell")).or(self.set["defaultShell"].as_str()).unwrap_or("").to_owned() }
}
/// A line broken where the room ends.
fn folded(l: &str, most: usize) -> Vec<String> { let c: Vec<char> = l.replace('\t', "        ").chars().collect(); if c.is_empty() { return vec![String::new()]; } let mut out = vec![]; let mut i = 0; let most = most.max(8); while i < c.len() { let mut e = (i + most).min(c.len()); if e < c.len() { if let Some(b) = c[i..e].iter().rposition(|c| *c == ' ').filter(|b| *b > 0) { e = i + b + 1; } } out.push(c[i..e].iter().collect()); i = e; } out }

/// A pasted text, large. Its words can be marked and copied.
struct Paper { lines: Vec<String>, rows: Vec<(usize, String)>, cols: usize, top: i32, tall: i32, room: Rect, cell: (f32, i32), sel: Option<((usize, usize), (usize, usize))> }
impl Paper {
    fn new(t: &str) -> Paper { Paper { lines: t.split('\n').map(str::to_owned).collect(), rows: vec![], cols: 0, top: 0, tall: 0, room: Rect::default(), cell: (1.0, 1), sel: None } }
    fn at(&self, a: &App) -> (usize, usize) { let m = a.pointer(); let y = ((m.1 - self.room.y + self.top) / self.cell.1.max(1)).clamp(0, self.rows.len().max(1) as i32 - 1) as usize; let x = ((m.0 - self.room.x) as f32 / self.cell.0).round().max(0.0) as usize; (y, x.min(self.rows.get(y).map_or(0, |r| r.1.chars().count()))) }
    fn copy(&self) -> Option<String> { let (a, b) = self.sel.map(|(a, b)| if a <= b { (a, b) } else { (b, a) }).filter(|s| s.0 != s.1)?; let mut o = String::new(); for y in a.0..=b.0 { let r = self.rows.get(y)?; if y > a.0 && r.0 != self.rows[y - 1].0 { o.push('\n'); } let (f, t) = (if y == a.0 { a.1 } else { 0 }, if y == b.0 { b.1 } else { usize::MAX }); o.extend(r.1.chars().skip(f).take(t.saturating_sub(f))); } Some(o) }
}
impl Sheet for Paper {
    fn cursor(&self, _a: &App, _p: u32) -> u8 { 1 }
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let (t, k) = (a.theme.clone(), a.scale); let z = |v: f32| (v * k).round() as i32; let (sw, sh) = a.size; let ms = 12.5 * k; let (cw, lh) = (0.6 * ms, z(19.4)); cv.shade(Rect::new(0, 0, sw, sh), mix(0, t.bg, 0.2), 0.84); a.hits.push((Rect::new(0, 0, sw, sh), Hit::Outside));
        let w = z(900.0).min((sw as f32 * 0.92) as i32); let cols = ((w - z(38.0)) as f32 / cw) as usize; if cols != self.cols { self.cols = cols; self.rows = self.lines.iter().enumerate().flat_map(|(i, l)| folded(l, cols).into_iter().map(move |r| (i, r))).collect(); self.sel = None; }
        self.tall = self.rows.len() as i32 * lh; let h = (self.tall + z(34.0)).min((sh as f32 * 0.86) as i32); let r = Rect::new((sw - w) / 2, (sh - h) / 2, w, h); let rad = 16.0 * k; cv.shadow(r, rad, 24.0 * k, z(8.0), 0.5); cv.round(r, rad, t.bg, 1.0, 4.0); cv.frame(r, rad, k, t.border); a.hits.push((r, Hit::Sheet(1)));
        let room = r.inset(z(1.0).max(1)); self.room = Rect::new(r.x + z(19.0), r.y + z(17.0), w - z(38.0), h - z(34.0)); self.cell = (cw, lh); self.top = self.top.clamp(0, (self.tall - self.room.h).max(0)); let was = cv.clip; cv.clip = room; let sel = self.sel.map(|(a, b)| if a <= b { (a, b) } else { (b, a) });
        for (i, (_, l)) in self.rows.iter().enumerate() { let y = self.room.y + i as i32 * lh - self.top; if y + lh < room.y || y > room.y + room.h { continue; }
            if let Some((f, to)) = sel.filter(|s| s.0 .0 <= i && i <= s.1 .0) { let n = l.chars().count(); let (f, to) = (if i == f.0 { f.1 } else { 0 }, if i == to.0 { to.1 } else { n + 1 }); cv.fill(Rect::new(self.room.x + (f as f32 * cw) as i32, y, ((to.saturating_sub(f)) as f32 * cw) as i32, lh).cut(&room), t.selection); }
            let mut x = self.room.x as f32; for c in l.chars() { if c != ' ' { cv.letter(x.round() as i32, y + z(14.0), c, false, false, ms, t.fg, room); } x += cw; } }
        cv.bar(room, self.top, self.tall - self.room.h, k, t.fg); cv.clip = was;
    }
    fn click(&mut self, a: &mut App, part: u32, n: u8) -> bool { if part == 1 { let p = self.at(a); self.sel = Some(if n >= 3 { ((p.0, 0), (p.0, usize::MAX >> 1)) } else if n == 2 { let c: Vec<char> = self.rows.get(p.0).map_or(vec![], |r| r.1.chars().collect()); let word = |c: &char| c.is_alphanumeric() || *c == '_'; let f = c[..p.1.min(c.len())].iter().rposition(|c| !word(c)).map_or(0, |i| i + 1); let t = c[p.1.min(c.len())..].iter().position(|c| !word(c)).map_or(c.len(), |i| p.1 + i); ((p.0, f), (p.0, t)) } else { (p, p) }); a.drag_ask(1); } true }
    fn drag(&mut self, a: &mut App, _p: u32) { let (m, k) = (a.pointer().1, a.scale); if m < self.room.y { self.top -= (20.0 * k) as i32; } else if m > self.room.y + self.room.h { self.top += (20.0 * k) as i32; } let p = self.at(a); if let Some(s) = &mut self.sel { s.1 = p; } }
    fn wheel(&mut self, _a: &mut App, by: i32) { self.top += by; }
    fn key(&mut self, a: &mut App, e: &KeyEvent, m: ModifiersState) -> bool {
        let page = self.room.h - self.cell.1;
        match &e.logical_key { Key::Named(NamedKey::Escape) => return false, Key::Named(NamedKey::PageDown | NamedKey::Space) => self.top += page, Key::Named(NamedKey::PageUp) => self.top -= page, Key::Named(NamedKey::ArrowDown) => self.top += self.cell.1 * 2, Key::Named(NamedKey::ArrowUp) => self.top -= self.cell.1 * 2, Key::Named(NamedKey::Home) => self.top = 0, Key::Named(NamedKey::End) => self.top = self.tall,
            Key::Character(c) if m.control_key() => match c.to_lowercase().as_str() { "c" => if let Some(t) = self.copy() { set_clip(t, false); a.say("Copied"); }, "a" => self.sel = Some(((0, 0), (self.rows.len().max(1) - 1, self.rows.last().map_or(0, |r| r.1.chars().count())))), _ => {} }, _ => {} } true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn found(t: &str) -> Vec<String> { pictures(t).into_iter().map(|p| p.2).collect() }
    #[test] fn paths() {
        assert_eq!(found("see /tmp/a.png, ~/b c.png and C:\\x\\y.JPG!"), ["/tmp/a.png", "C:\\x\\y.JPG"]);
        assert_eq!(found("'/tmp/my shot.png' \"~/two words.webp\""), ["/tmp/my shot.png", "~/two words.webp"]);
        assert!(found("https://x.org/a.png a~/b.png /tmp/a.pngx /tmp/a.txt x/a.png").is_empty());
        assert_eq!(found("(/a/b.gif) `/c.bmp` é /d.jpeg"), ["/a/b.gif", "/c.bmp", "/d.jpeg"]); let p = &pictures("é /d.png")[0]; assert_eq!((p.0, p.1), (2, 8));
    }
    #[test] fn chips() {
        let v = term::open("t-refs", term::Size { cols: 20, rows: 12 }, &term::Look { scrollback: 100, cursor: alacritty_terminal::vte::ansi::CursorShape::Block, blink: false });
        term::data("t-refs", "\u{276f} fix [Image #2] ok\r\n\r\ndone\r\n\u{276f} and [Pasted text #1 +3 lines]\r\n/tmp/aaa/bbb/ccc/ddd/e.png x\r\n".into(), || {});
        while v.reading() { std::thread::sleep(Duration::from_millis(2)); } let s = v.screen.lock(); let at = |r, c| s.refer(s.point(r, c));
        let a = at(0, 8).unwrap(); assert_eq!((a.what, a.prompt.as_str(), a.cells), (What::Image { n: 2, draft: false, later: 0 }, "fix [Image #2] ok", vec![(0, 6, 16)])); assert!(at(0, 2).is_none());
        let b = at(4, 3).unwrap(); assert_eq!(b.what, What::Paste { n: 1, lines: 3 }); assert_eq!(b.cells.len(), 2); assert_eq!(at(3, 10).unwrap(), b);
        assert_eq!(at(6, 1).unwrap().what, What::File("/tmp/aaa/bbb/ccc/ddd/e.png".into()));
    }
}
