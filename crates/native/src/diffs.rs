//! What a chat's replies changed, in the panel beside it: file by file, line by line, with a comment on any line.
use crate::app::{paste, set_clip, App, Drag};
use crate::code::{self, Ink, Line, Row};
use crate::edit::{Asks, Edit, Kind};
use crate::flow;
use crate::font::{MEDIUM, REGULAR};
use crate::icons::icon;
use crate::md::Tone;
use crate::menu::{Item, Menu};
use crate::paint::{Canvas, Rect};
use crate::panel::{Part, Ui, View};
use crate::theme::{mix, Rgb};
use serde_json::{json, Value};
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

/// `op`: ' ', '+', '-', '\\' (no newline there) or '@' (where the next lines are). `marks`: the letters that changed.
struct Entry { op: char, old: u32, new: u32, line: Line, marks: Vec<(u32, u32)> }
struct File { path: String, name: String, dir: String, add: i64, del: i64, made: bool, guessed: bool, open: bool, gone: bool, clash: bool, new: bool, staged: bool, sums: Vec<String>, raw: String, list: Vec<Entry>, rows: Vec<Row>, /** Of each line, where its rows are; what stands beside what; and for which width and look that is. */ at: Vec<(u32, u32)>, bands: Vec<Band>, laid: (usize, bool, bool, usize) }
/// What stands in one line across: a line of the file's changes, or two side by side. `same`: they are the same, before and after.
#[derive(Clone, Copy, PartialEq, Debug)] struct Band { a: usize, b: usize, same: bool, n: usize }
/// What is looked for in the changes: where it is (file, line, letters), and at which one is. `opened`: the file unfolded only for it.
struct Look { q: Edit, l: Vec<(usize, usize, u32, u32)>, at: usize, on: bool, room: Rect, opened: Option<usize> }
/// A comment on a line. `find`: it comes from a review, how bad it is and in a few words what; `edit` then only shows the rest.
struct Note { file: usize, line: usize, edit: Edit, room: Rect, find: Option<(u8, String)> }
#[derive(Clone, Copy, PartialEq)] enum El { Fold, Scope, Again, Msg, Commit, Push, /** An agent writes the message. */ Write, /** The pull request: a draft or not, to make, to see. */ Draft, New, See, /** A review: to ask for, to stop, all of it to the agent, all of it away; one finding to the agent. */ Review, Halt, Mend, Wipe, Next, Fix(usize), /** All that is staged, or all that isn't. */ All(bool), /** In or out; back: of a file, or of the part that begins at a line. */ Move(usize, usize), Back(usize, usize), Head(usize), Line(usize, usize), Add(usize, usize), Text(usize), Cancel(usize), Put(usize), /** How they are shown, and what is looked for in them. */ How, Seek, Up, Down, Shut }
pub struct Diffs { look: Option<Look>,  key: String, chat: String, cwd: String, files: Vec<File>, digits: usize, gut: i32, notes: Vec<Note>, on: Option<usize>, top: i32, tall: i32, room: Rect, els: Vec<El>, target: Option<(usize, usize)>, seek: bool, pub work: Option<crate::review::Work> }
/// The whole of a file, for a button about it.
const WHOLE: usize = usize::MAX;
/// No line there.
const NO: usize = usize::MAX;
/// Side by side, and without what only moved letters apart.
fn how() -> (bool, bool) { let s = tv_core::store::get("terminalvibe.changes").unwrap_or_default(); (s.contains("split"), s.contains("space")) }

fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
fn patch(f: &Value) -> String { match f["patches"].as_array() { Some(l) => l.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n"), None => st(f, "patch").into() } }
/// "@@ -a,b +c,d @@": where a part is.
fn place(h: &str) -> Option<[u32; 4]> {
    let r = h.strip_prefix("@@ -")?; let (a, r) = r.split_once(" +")?; let (b, _) = r.split_once(" @@")?; let two = |s: &str| -> Option<(u32, u32)> { match s.split_once(',') { Some((a, b)) => Some((a.parse().ok()?, b.parse().ok()?)), None => Some((s.parse().ok()?, 1)) } }; let (a, b) = (two(a)?, two(b)?); Some([a.0, a.1, b.0, b.1])
}
/// Whether a file's changes have a line in them.
pub fn covers(f: &Value, line: usize) -> bool { let n = line as u32; patch(f).lines().filter_map(place).any(|p| n >= p[0] && n < p[0] + p[1] || n >= p[2] && n < p[2] + p[3]) }
/// What two lines don't have in common: letters of the first, letters of the second.
fn differ(a: &[char], b: &[char]) -> (Vec<(u32, u32)>, Vec<(u32, u32)>) {
    let p = a.iter().zip(b).take_while(|x| x.0 == x.1).count(); let s = a[p..].iter().rev().zip(b[p..].iter().rev()).take_while(|x| x.0 == x.1).count(); let (x, y) = (&a[p..a.len() - s], &b[p..b.len() - s]); let (n, m) = (x.len(), y.len());
    let whole = |n: usize| if n > 0 { vec![(p as u32, (p + n) as u32)] } else { vec![] }; if n == 0 || m == 0 || n * m > 250_000 { return (whole(n), whole(m)); }
    let w = m + 1; let mut t = vec![0u16; (n + 1) * w]; for i in (0..n).rev() { for j in (0..m).rev() { t[i * w + j] = if x[i] == y[j] { t[(i + 1) * w + j + 1] + 1 } else { t[(i + 1) * w + j].max(t[i * w + j + 1]) }; } }
    let (mut i, mut j, mut l, mut r) = (0, 0, vec![], vec![]); let put = |v: &mut Vec<(u32, u32)>, i: usize| { let i = (p + i) as u32; match v.last_mut() { Some(l) if l.1 == i => l.1 += 1, _ => v.push((i, i + 1)) } };
    while i < n || j < m { if i < n && j < m && x[i] == y[j] { i += 1; j += 1; } else if i < n && (j == m || t[(i + 1) * w + j] >= t[i * w + j + 1]) { put(&mut l, i); i += 1; } else { put(&mut r, j); j += 1; } } (l, r)
}
/// Which lines of these two lists are the same but for the space in them, in order.
fn alike(a: &[&Entry], b: &[&Entry]) -> Vec<(usize, usize)> {
    let (n, m) = (a.len(), b.len()); if n == 0 || m == 0 || n * m > 250_000 { return vec![]; } let s = |e: &&Entry| e.line.chars.iter().filter(|c| !c.is_whitespace() && **c != code::FILL).collect::<String>(); let (x, y): (Vec<_>, Vec<_>) = (a.iter().map(s).collect(), b.iter().map(s).collect());
    let w = m + 1; let mut t = vec![0u16; (n + 1) * w]; for i in (0..n).rev() { for j in (0..m).rev() { t[i * w + j] = if x[i] == y[j] { t[(i + 1) * w + j + 1] + 1 } else { t[(i + 1) * w + j].max(t[i * w + j + 1]) }; } }
    let (mut i, mut j, mut l) = (0, 0, vec![]); while i < n && j < m { if x[i] == y[j] { l.push((i, j)); i += 1; j += 1; } else if t[(i + 1) * w + j] >= t[i * w + j + 1] { i += 1; } else { j += 1; } } l
}
/// What stands beside what, and in which order. `hide`: what differs only in its space is the same, and a part with nothing else goes; `keep`: but for these lines.
fn bands(l: &[Entry], split: bool, hide: bool, keep: &dyn Fn(usize) -> bool) -> Vec<Band> {
    let mut out: Vec<Band> = vec![]; let (mut i, mut part, mut some) = (0, 0, true); let one = |a, b, same| Band { a, b, same, n: 1 };
    let shut = |out: &mut Vec<Band>, part: usize, some: bool| if !some && !out[part..].iter().any(|b| [b.a, b.b].iter().any(|l| *l != NO && keep(*l))) { out.truncate(part); };
    while i < l.len() {
        if l[i].op == '@' { shut(&mut out, part, some); (part, some) = (out.len(), !hide); out.push(one(i, NO, false)); i += 1; continue; } if l[i].op == '\\' { out.push(one(i, NO, false)); i += 1; continue; } if !matches!(l[i].op, '-' | '+') { out.push(one(i, i, true)); i += 1; continue; }
        let j = i + l[i..].iter().take_while(|e| e.op == '-').count(); let k = j + l[j..].iter().take_while(|e| e.op == '+').count(); let mut same = if hide { alike(&l[i..j].iter().collect::<Vec<_>>(), &l[j..k].iter().collect::<Vec<_>>()) } else { vec![] }; same.push((j - i, k - j)); let (mut a, mut b) = (i, j);
        for (x, y) in same { let (ea, eb) = (i + x, j + y); some |= ea > a || eb > b; if split { for n in 0..(ea - a).max(eb - b) { out.push(one(if a + n < ea { a + n } else { NO }, if b + n < eb { b + n } else { NO }, false)); } } else { out.extend((a..ea).map(|n| one(n, NO, false)).chain((b..eb).map(|n| one(NO, n, false)))); } if ea < j && eb < k { out.push(one(ea, eb, true)); } (a, b) = (ea + 1, eb + 1); }
        i = k;
    } shut(&mut out, part, some); out
}
fn file(f: &Value, cwd: &str) -> File {
    let path = st(f, "path"); let base = cwd.trim_end_matches(['/', '\\']); let rel = if !base.is_empty() && path.len() > base.len() && path.is_char_boundary(base.len()) && path[..base.len()].eq_ignore_ascii_case(base) && path[base.len()..].starts_with(['/', '\\']) { &path[base.len() + 1..] } else { path }; let (dir, name) = rel.rsplit_once(['/', '\\']).unwrap_or(("", rel));
    let mut parts: Vec<(String, Vec<String>)> = vec![]; for l in patch(f).split('\n') { let l = l.trim_end_matches('\r'); if l.starts_with("@@") { parts.push((l.into(), vec![])); } else { if parts.is_empty() { parts.push(Default::default()); } parts.last_mut().unwrap().1.push(if l.starts_with([' ', '+', '-', '\\']) { l.into() } else { format!(" {l}") }); } }
    for p in &mut parts { while p.1.last().is_some_and(|l| l == " ") { p.1.pop(); } } let made = parts.iter().all(|p| place(&p.0).is_none() && p.1.iter().all(|l| l.starts_with('+'))); let mut guessed = false; let mut list: Vec<Entry> = vec![];
    // In the colours of its language, each line on its own: what is before it isn't known.
    let ext = name.rsplit_once('.').map_or(String::new(), |e| e.1.to_lowercase());
    for (h, l) in parts.into_iter().filter(|p| !p.1.is_empty()) {
        let n = l.iter().filter(|l| !l.starts_with('-')).count(); let at = place(&h); if at.is_none() && !made { guessed = true; } let (mut a, mut b) = at.map_or((1, 1), |p| (p[0].max(1), p[2].max(1))); let head = if at.is_some() { h } else if made { format!("@@ -0,0 +1,{n} @@") } else { format!("@@{}", h.strip_prefix("@@").unwrap_or("")) };
        list.push(Entry { op: '@', old: 0, new: 0, line: Line::new(&[(head, Tone::Plain)]), marks: vec![] });
        for l in l { let op = l.chars().next().unwrap(); let mut e = Entry { op, old: 0, new: 0, line: if op == '\\' { Line::new(&[(l[1..].to_owned(), Tone::Plain)]) } else { code::line(&l[1..], &ext) }, marks: vec![] };
            match op { '-' => { e.old = a; a += 1; } '+' => { e.new = b; b += 1; } '\\' => {} _ => { (e.old, e.new) = (a, b); a += 1; b += 1; } } list.push(e); }
    }
    let mut i = 0; while i < list.len() { let j = i + list[i..].iter().take_while(|e| e.op == '-').count(); let k = j + list[j..].iter().take_while(|e| e.op == '+').count(); if j > i && k - j == j - i { for n in 0..j - i { let (l, r) = differ(&list[i + n].line.chars, &list[j + n].line.chars); list[i + n].marks = l; list[j + n].marks = r; } } i = k.max(i + 1); }
    File { path: path.into(), name: name.into(), dir: dir.into(), add: f["add"].as_i64().unwrap_or(0), del: f["del"].as_i64().unwrap_or(0), made: made || f["made"] == true, guessed, open: false, gone: f["gone"] == true, clash: f["clash"] == true, new: f["new"] == true, staged: f["staged"] == true, sums: f["sums"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_owned)).collect(), raw: patch(f), list, rows: vec![], at: vec![], bands: vec![], laid: (0, false, false, 0) }
}
fn digits(l: &[File]) -> usize { l.iter().filter(|f| !f.guessed).flat_map(|f| &f.list).map(|e| e.old.max(e.new)).max().unwrap_or(0).to_string().len().max(3) }
impl Diffs {
    /// `key`: the reply these are of, or "all". `chat`: where comments go.
    pub fn new(key: &str, files: &[Value], cwd: &str, chat: &str) -> Diffs {
        let files: Vec<File> = files.iter().map(|f| file(f, cwd)).collect(); let digits = digits(&files);
        Diffs { look: None, key: key.into(), chat: chat.into(), cwd: cwd.into(), files, digits, gut: 0, notes: vec![], on: None, top: 0, tall: 0, room: Rect::default(), els: vec![], target: None, seek: false, work: None }
    }
    // ── Find ──
    fn find(&mut self, a: &mut App) { let k = self.look.get_or_insert_with(|| Look { q: Edit::default(), l: vec![], at: 0, on: true, room: Rect::default(), opened: None }); k.on = true; let n = k.q.text.len(); (k.q.from, k.q.cur) = (0, n); self.on = None; if let Some(w) = &mut self.work { w.on = false; } a.caret(); }
    /// Look for it. `by`: go to the next, or the one before; 0: to the first from here on. None: only see where it is.
    fn search(&mut self, by: Option<i32>) {
        let Some(k) = &mut self.look else { return }; let low = |c: char| c.to_lowercase().next().unwrap_or(c); let q: Vec<char> = k.q.text.chars().map(low).collect(); let was = k.l.get(k.at).copied(); let here = was.map(|w| (w.0, w.1, w.2)).or(self.target.map(|t| (t.0, t.1, 0))).unwrap_or_default();
        if !matches!(by, Some(n) if n != 0) { k.l.clear(); if !q.is_empty() { for (i, f) in self.files.iter().enumerate() { for (n, e) in f.list.iter().enumerate().filter(|(_, e)| !matches!(e.op, '@' | '\\')) { let c = &e.line.chars; let mut p = 0; while p + q.len() <= c.len() { if c[p..].iter().zip(&q).all(|(a, b)| low(*a) == *b) { k.l.push((i, n, p as u32, (p + q.len()) as u32)); p += q.len(); } else { p += 1; } } } } } k.at = k.l.iter().position(|x| (x.0, x.1, x.2) >= here).unwrap_or(0); }
        else if !k.l.is_empty() { k.at = (k.at as i32 + by.unwrap()).rem_euclid(k.l.len() as i32) as usize; }
        if by.is_none() { return; } let to = k.l.get(k.at).copied(); if let Some(o) = k.opened.filter(|o| to.is_none_or(|t| t.0 != *o)) { if let Some(f) = self.files.get_mut(o) { f.open = false; } k.opened = None; }
        self.target = None; if let Some(t) = to { let f = &mut self.files[t.0]; if !f.open { f.open = true; k.opened = Some(t.0); } self.target = Some((t.0, t.1)); self.seek = true; }
    }
    fn unlook(&mut self) { self.look = None; }
    fn look_at(&self, a: &mut App) -> usize { let (x, _) = a.pointer(); let k = self.look.as_ref().unwrap(); k.q.hit(&mut a.fonts, (x - k.room.x) as f32 - 11.0 * a.scale, 0) }
    /// The row of a file's changes, or its half when they are side by side. `nums`: the numbers in its margin, and where each ends.
    #[allow(clippy::too_many_arguments)] fn cell(&mut self, a: &mut App, cv: &mut Canvas, u: &Ui, q: Rect, i: usize, l: usize, op: char, nums: &[(u32, i32)], gut: i32, x: i32, mouse: Option<(i32, i32)>) {
        let (t, k, one) = (&u.t, u.k, u.one()); let z = |v: f32| u.z(v); let (high, step) = (z(20.0), 7.5 * k); let e = &self.files[i].list[l]; let (g, ng, mg, c) = ink_of(u, op); if op != ' ' && op != '\\' { cv.fill(q, g); } cv.fill(Rect { w: gut, ..q }, ng); let hit = self.target == Some((i, l)); let nc = if hit || op == '+' || op == '-' { t.fg } else { t.dim };
        if !self.files[i].guessed { for (v, right) in nums { if *v > 0 { let s = v.to_string(); u.mono(cv, right - z(8.0) - (s.len() as f32 * step).round() as i32, q.y, 20.0, &s, 12.5, nc); } } } if op == '+' || op == '-' { u.mono(cv, q.x + gut + z(8.0), q.y, 20.0, &op.to_string(), 12.5, c); }
        let none = (0u32, 0u32); let here = self.look.as_ref().and_then(|k| k.l.get(k.at)).filter(|m| (m.0, m.1) == (i, l)).map_or(none, |m| (m.2, m.3)); let found: Vec<(u32, u32)> = self.look.as_ref().map_or(vec![], |k| { let n = k.l.partition_point(|m| (m.0, m.1) < (i, l)); k.l[n..].iter().take_while(|m| (m.0, m.1) == (i, l)).map(|m| (m.2, m.3)).collect() });
        let marks: &[(u32, u32)] = if op == ' ' { &[] } else { &e.marks }; let ink = Ink { t, size: 12.5 * k, fg: if op == '@' || op == '\\' { t.dim } else { t.fg }, ground: g, sel: None, lead: high }; let w = flow::warning(t); let was = cv.clip; cv.clip = q.cut(&was); let at = self.files[i].at[l];
        for (n, r) in self.files[i].rows[at.0 as usize..at.1 as usize].iter().enumerate() { let y = q.y + n as i32 * high; if y + high > was.y && y < was.y + was.h { code::paint(cv, &e.line, *r, l, x, y + z(10.0 + 12.5 * 0.355), y, &ink, &[(marks, mg), (&found, mix(t.bg, w, 0.3)), (&[here], mix(t.bg, w, 0.6))]); } } cv.clip = was;
        if hit { let c = mix(t.bg, t.accent, 0.55); cv.fill(Rect { h: one, ..q }, c); cv.fill(Rect { y: q.y + q.h - one, h: one, ..q }, c); }
        if op != '@' { self.el(a, cv, u, q, El::Line(i, l)); let p = Part::El(self.els.len() as u32); self.els.push(El::Add(i, l)); if mouse.is_some_and(|m| q.cut(&cv.clip).has(m.0, m.1)) { let s = Rect::new(q.x + gut + z(3.0), q.y + z(1.0), z(18.0), z(18.0)); cv.pops.push(s.cut(&cv.clip)); u.hit(a, cv, s, p); cv.round(s, 6.0 * k, if u.hot(a, p) { mix(t.accent, 0xffffff, 0.15) } else { t.accent }, 1.0, 4.0); cv.icon(s.x as f32 + 9.0 * k, s.y as f32 + 9.0 * k, icon("plus"), 12.0 * k, 0x0d1017, false); } }
    }
    fn again(&mut self) { if let Some(w) = &mut self.work { w.soon(); } }
    pub fn folder(&self) -> String { self.cwd.clone() }
    /// The folder was looked at: what is unfolded and written stays, as far as it is still there.
    fn renew(&mut self, l: &[Value]) {
        let old = std::mem::replace(&mut self.files, l.iter().map(|f| file(f, &self.cwd)).collect()); let mut to = vec![None; old.len()]; self.digits = digits(&self.files); self.target = None;
        for (i, o) in old.iter().enumerate() { let at = self.files.iter().position(|f| f.path == o.path && f.staged == o.staged).or_else(|| self.files.iter().position(|f| f.path == o.path)); if let Some(f) = at.map(|j| &mut self.files[j]) { f.open |= o.open; to[i] = at; } }
        let (mut on, files) = (None, &self.files); let was = self.on; let mut n = 0; let mut k = 0; self.notes.retain_mut(|x| { let mine = was == Some(k); k += 1; let Some(j) = to[x.file] else { return false }; let (a, b) = (&old[x.file], &files[j]); let text = |e: &Entry| e.line.chars.clone();
            let line = if a.raw == b.raw { Some(x.line) } else { let e = &a.list[x.line]; b.list.iter().enumerate().filter(|(_, o)| o.op == e.op && text(o) == text(e)).min_by_key(|(_, o)| (o.new.max(o.old) as i64 - e.new.max(e.old) as i64).abs()).map(|x| x.0) }; let Some(l) = line else { return false }; (x.file, x.line) = (j, l); if mine { on = Some(n); } n += 1; true }); self.on = on; if let Some(k) = &mut self.look { k.opened = None; } self.search(None);
    }
    /// Which part of its file a line is the head of.
    fn part(&self, f: usize, l: usize) -> Option<&String> { let f = &self.files[f]; f.sums.get(f.list[..l].iter().filter(|e| e.op == '@').count()) }
    fn git(&mut self, a: &mut App, host: &str, v: Value) { a.work_act(host, &format!("d:{}", self.key), &self.cwd, v); }
    /// A button about a file or a part of it. `back`: its changes go.
    fn does(&mut self, a: &mut App, host: &str, f: usize, l: usize, back: bool) {
        let x = &self.files[f]; let mut v = json!({ "do": if back { "revert" } else if x.staged { "unstage" } else { "stage" }, "path": x.path }); if l != WHOLE { let Some(s) = self.part(f, l) else { return }; v["sum"] = json!(s); }
        if back && l == WHOLE { let n = x.name.clone(); let new = x.new; return a.warn(if new { "Delete this new file?" } else { "Take back all changes in this file?" }, if new { format!("\u{1}{n}\u{2} goes to the trash.") } else { format!("What isn't staged in \u{1}{n}\u{2} goes.") }, if new { "Delete" } else { "Take back" }, crate::app::Act::Beside(host.into(), format!("git|{v}"))); } self.git(a, host, v);
    }
    /// A finding under its line.
    fn found(&mut self, a: &mut App, cv: &mut Canvas, u: &Ui, q: Rect, j: usize, level: u8, title: &str) {
        let (t, k, one) = (&u.t, u.k, u.one()); let z = |v: f32| u.z(v); let (c, name) = match level { 0 => (t.error, "Bug"), 1 => (flow::warning(t), "Risk"), _ => (t.muted, "Small") }; cv.fill(q, t.sidebar); cv.fill(Rect { h: one, ..q }, t.line); cv.fill(Rect { y: q.y + q.h - one, h: one, ..q }, t.line); cv.fill(Rect { w: z(3.0), ..q }, c);
        let x = q.x + z(16.0); let y = q.y + one + z(8.0); cv.icon(x as f32 + 7.0 * k, y as f32 + 10.0 * k, icon(if level == 2 { "info" } else { "warning-circle" }), 15.0 * k, c, false); let w = cv.width(name, REGULAR, 11.0 * k); u.text(cv, q.x + q.w - z(14.0) - w, y, 20.0, name, REGULAR, 11.0, t.muted); u.fit(cv, Rect::new(x + z(22.0), y, q.w - z(66.0) - w, z(20.0)), title, MEDIUM, 13.0, t.fg);
        let area = Rect::new(x - z(11.0), y + z(22.0) - z(7.0), q.w - z(10.0), self.notes[j].room.h + z(14.0)); if !self.notes[j].edit.text.is_empty() { write(cv, u, &self.notes[j].edit, area, false, false, ""); }
        let y = q.y + q.h - one - z(36.0); let p = Part::El(self.els.len() as u32); self.els.push(El::Fix(j)); let x = crate::review::word_at(a, cv, u, x, y, "wrench", "Fix this one", p, false) + z(8.0); let p = Part::El(self.els.len() as u32); self.els.push(El::Cancel(j)); crate::review::word_at(a, cv, u, x, y, "", "Dismiss", p, false);
    }
    /// What a review found goes on the lines it is about.
    fn finds(&mut self, l: &[Value]) {
        self.notes.retain(|n| n.find.is_none()); self.on = None; let same = |a: &str, b: &str| { let n = |s: &str| s.replace('\\', "/"); let (a, b) = (n(a), n(b)); a == b || a.ends_with(&format!("/{}", b.trim_start_matches("./").trim_start_matches('/'))) }; let mut first = None;
        for v in l { let line = v["line"].as_u64().unwrap_or(0) as u32; let far = |f: &File| f.list.iter().enumerate().filter(|(_, e)| e.new > 0 && e.op != '@').map(|(i, e)| (e.new.abs_diff(line), i)).min().unwrap_or((u32::MAX, 0)); let Some((_, at, i)) = self.files.iter().enumerate().filter(|(_, f)| same(&f.path, st(v, "path"))).map(|(i, f)| { let (d, at) = far(f); (d, at, i) }).min() else { continue };
            if self.files[i].list.is_empty() { continue; } let mut edit = Edit::default(); edit.set(st(v, "body")); self.notes.push(Note { file: i, line: at, edit, room: Rect::default(), find: Some((v["level"].as_u64().unwrap_or(1) as u8, st(v, "title").into())) }); self.files[i].open = true; if first.is_none_or(|f| (i, at) < f) { first = Some((i, at)); } }
        self.target = None; if let Some(f) = first { self.target = Some(f); self.seek = true; }
    }
    /// Findings go to the agent: one, or all.
    fn mend(&mut self, a: &mut App, one: Option<usize>) {
        let mut l: Vec<usize> = (0..self.notes.len()).filter(|i| self.notes[*i].find.is_some() && one.is_none_or(|o| o == *i)).collect(); if l.is_empty() { return; } l.sort_by_key(|i| self.notes[*i].find.as_ref().unwrap().0); let base = self.cwd.trim_end_matches(['/', '\\']);
        let tell = |i: usize| { let n = &self.notes[i]; let f = &self.files[n.file]; let p = f.path.strip_prefix(base).unwrap_or(&f.path).trim_start_matches(['/', '\\']); let e = &f.list[n.line]; format!("**{}**\n`{p}:{}`\n{}", n.find.as_ref().unwrap().1, e.new.max(1), n.edit.text) };
        let t = if l.len() == 1 { format!("A review of the changes found this. See whether it is right; if it is, fix it.\n\n{}", tell(l[0])) } else { format!("A review of the changes found these {} things. See of each whether it is right, and fix those that are.\n\n{}", l.len(), l.iter().enumerate().map(|(n, i)| format!("{}. {}", n + 1, tell(*i).replace('\n', "\n   "))).collect::<Vec<_>>().join("\n\n")) };
        a.hand(&self.chat, &t); match one { Some(i) => self.drop_note(i), None => { self.notes.retain(|n| n.find.is_none()); self.on = None; } }
    }
    pub fn review(&mut self, a: &mut App, host: &str) { let Some(w) = self.work.as_mut().filter(|w| w.review.is_none()) else { return }; w.review = Some(std::time::Instant::now()); a.work_review(host, w.scope, &self.cwd, &self.chat); }
    /// What the button beside the message does.
    fn commit(&mut self, a: &mut App, host: &str) {
        if !self.work.as_ref().is_some_and(|w| w.scope == "base") { return self.commits(a, host); }
        let Some(w) = self.work.as_mut().filter(|w| !w.busy && w.own > 0) else { return }; let m = w.msg.text.trim().to_owned(); if m.is_empty() { w.on = true; self.on = None; return a.caret(); } w.busy = true; let draft = w.draft; self.git(a, host, json!({ "do": "pull-new", "text": m, "draft": draft }));
    }
    fn commits(&mut self, a: &mut App, host: &str) { let all = !self.files.iter().any(|f| f.staged); let Some(w) = self.work.as_mut().filter(|w| !w.busy) else { return }; let m = w.msg.text.trim().to_owned(); if m.is_empty() { w.on = true; self.on = None; return a.caret(); } w.busy = true; self.git(a, host, json!({ "do": "commit", "text": m, "all": all })); }
    fn msg_at(&self, a: &mut App) -> usize { let (x, y) = a.pointer(); let k = a.scale; let w = self.work.as_ref().unwrap(); let r = w.room; w.msg.hit(&mut a.fonts, (x - r.x) as f32 - 11.0 * k, (((y - r.y) as f32 / k - 7.0) / 20.0).floor() as i32) }
    pub fn name(&self) -> String { if let Some(w) = &self.work { return w.title(); } let n = self.files.len(); format!("{n} changed file{}", if n == 1 { "" } else { "s" }) }
    pub fn sum(&self) -> String { format!("{} (+{} \u{2212}{})", self.name(), self.files.iter().map(|f| f.add).sum::<i64>(), self.files.iter().map(|f| f.del).sum::<i64>()) }
    /// Unfold a file and go to its line.
    pub fn seek(&mut self, is: &dyn Fn(&str) -> bool, line: usize) { let Some(i) = self.files.iter().position(|f| is(&f.path)) else { return }; let f = &mut self.files[i]; f.open = true; let n = line as u32; let at = (n > 0 && !f.guessed).then(|| f.list.iter().position(|e| (if e.new > 0 { e.new } else { e.old }) == n && e.op != '@')).flatten(); self.target = Some((i, at.unwrap_or(usize::MAX))); self.seek = true; }
    pub fn cursor(&self, i: u32, x: i32) -> u8 { match self.els.get(i as usize) { Some(El::Text(_) | El::Msg | El::Seek) => 1, Some(El::Line(..)) => if x < self.room.x + self.gut { 2 } else { 1 }, _ => 0 } }
    pub fn types(&self) -> bool { self.look.as_ref().is_some_and(|k| k.on) || self.on.is_some() || self.work.as_ref().is_some_and(|w| w.on) }
    fn el(&mut self, a: &mut App, cv: &Canvas, u: &Ui, r: Rect, e: El) -> Part { let p = Part::El(self.els.len() as u32); self.els.push(e); u.hit(a, cv, r, p); p }
    fn drop_note(&mut self, i: usize) { self.notes.remove(i); self.on = match self.on { Some(o) if o == i => None, Some(o) if o > i => Some(o - 1), o => o }; }
    /// A line's comment goes into the message.
    fn put(&mut self, a: &mut App, i: usize) {
        let n = &self.notes[i]; let text = n.edit.text.trim().to_owned(); if text.is_empty() { self.on = Some(i); return; } let f = &self.files[n.file]; let e = &f.list[n.line]; let line = if f.guessed { 0 } else if e.new > 0 { e.new } else { e.old }; let tail = if line > 0 { format!(":{line}") } else { String::new() };
        let p = f.path.clone(); let mention = format!("@{}{tail}", if p.contains(char::is_whitespace) { format!("\"{p}\"") } else { p.clone() }); let abs = if p.starts_with(['/', '\\']) || p.as_bytes().get(1) == Some(&b':') || self.cwd.is_empty() { p.clone() } else { format!("{}/{p}", self.cwd.trim_end_matches(['/', '\\'])) };
        let chip = json!({ "at": true, "mention": mention, "name": format!("{}{tail}", crate::panel::base(&p)), "path": abs, "diff": p, "line": if line > 0 { json!(line) } else { json!("") }, "diffKey": self.key }); self.drop_note(i); let id = self.chat.clone();
        if let Some(c) = a.chats.get_mut(&id) { if !c.files.iter().any(|f| f["mention"] == mention.as_str()) { c.files.push(chip); } } a.write_in(&id, &format!("{mention} {text} "));
    }
    fn caret_at(&self, a: &mut App, i: usize) -> usize { let (x, y) = a.pointer(); let k = a.scale; let n = &self.notes[i]; let r = n.room; n.edit.hit(&mut a.fonts, (x - r.x) as f32 - 11.0 * k, (((y - r.y) as f32 / k - 7.0) / 20.0).floor() as i32) }
}
fn ink_of(u: &Ui, op: char) -> (Rgb, Rgb, Rgb, Rgb) { let t = &u.t; match op { '+' => { let c = flow::success(t); (mix(t.bg, c, 0.12), mix(t.bg, c, 0.24), mix(t.bg, c, 0.34), c) } '-' => (mix(t.bg, t.error, 0.12), mix(t.bg, t.error, 0.24), mix(t.bg, t.error, 0.34), t.error), '@' => (mix(t.bg, t.accent, 0.08), mix(t.bg, t.accent, 0.16), t.bg, t.dim), _ => (t.bg, t.sidebar, t.bg, t.dim) } }
impl View for Diffs {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas, u: &Ui, r: Rect) {
        self.els.clear(); let (t, k, one) = (u.t.clone(), u.k, u.one()); let z = |v: f32| u.z(v); let was = cv.clip; let sum = |f: &dyn Fn(&File) -> i64| self.files.iter().map(f).sum::<i64>(); let (add, del, n) = (sum(&|f| f.add), sum(&|f| f.del), self.files.len());
        // What it is of, and a button that folds it all.
        let mut x = r.x + z(12.0); let git = self.work.is_some(); if git || a.in_git(&self.chat) { let l = self.work.as_ref().map_or("Changes".into(), |w| w.title()); let w = cv.width(&l, MEDIUM, 13.0 * k).min(r.w / 2); let b = Rect::new(x - z(6.0), r.y + z(7.0), w + z(28.0), z(26.0)); let p = self.el(a, cv, u, b, El::Scope); if u.hot(a, p) { cv.round(b, 9.0 * k, t.hover, 1.0, 4.0); } u.fit(cv, Rect::new(x, r.y, w + 2, z(40.0)), &l, MEDIUM, 13.0, t.fg); cv.icon((x + w) as f32 + 11.0 * k, r.y as f32 + 20.0 * k, icon("caret-down"), 11.0 * k, t.muted, false); x += w + z(26.0); } else { x += u.text(cv, x, r.y, 40.0, "Changes", MEDIUM, 13.0, t.fg) + z(8.0); }
        if git { let b = Rect::new(r.x + r.w - z(66.0), r.y + z(6.0), z(28.0), z(28.0)); let p = Part::El(self.els.len() as u32); self.els.push(El::Again); u.button(a, cv, b, "arrow-clockwise", p, false); let p = Part::El(self.els.len() as u32); self.els.push(El::Review); u.button(a, cv, Rect { x: b.x - z(30.0), ..b }, "list-checks", p, self.work.as_ref().is_some_and(|w| w.review.is_some())); } x += u.mono(cv, x, r.y, 40.0, &format!("+{add}"), 11.0, flow::success(&t)) + z(8.0); x += u.mono(cv, x, r.y, 40.0, &format!("\u{2212}{del}"), 11.0, t.error) + z(8.0); let p = self.el(a, cv, u, Rect::new(r.x + r.w - z(36.0), r.y + z(6.0), z(28.0), z(28.0)), El::Fold); let q = Rect::new(r.x + r.w - z(if git { 126.0 } else { 66.0 }), r.y + z(6.0), z(28.0), z(28.0)); let more = Part::El(self.els.len() as u32); self.els.push(El::How); u.button(a, cv, q, "columns", more, false); u.fit(cv, Rect::new(x, r.y, r.x + r.w - z(if git { 134.0 } else { 74.0 }) - x, z(40.0)), &format!("{n} file{}", if n == 1 { "" } else { "s" }), REGULAR, 11.0, t.dim); u.button(a, cv, Rect::new(r.x + r.w - z(36.0), r.y + z(6.0), z(28.0), z(28.0)), "arrows-in-line-vertical", p, false);
        cv.fill(Rect::new(r.x, r.y + z(40.0) - one, r.w, one), t.line); let mut low = z(40.0); let (split, hide) = how(); let blink = a.blink_on;
        if let Some(mut w) = self.look.take() {
            let y = r.y + low; let q = Rect::new(r.x + z(12.0), y + z(6.0), (r.w - z(24.0) - z(92.0)).max(z(60.0)), z(32.0)); w.room = q; w.q.lay(cv.fonts, 100_000.0, 13.0 * k); let on = u.keys && w.on; crate::sheet::entry(cv, q, &t, k, 12.0, on, false); let count = if w.q.text.is_empty() { String::new() } else if w.l.is_empty() { "No results".into() } else { format!("{}/{}", w.at + 1, w.l.len()) }; let cw = cv.width(&count, REGULAR, 12.0 * k); let was = cv.clip; cv.clip = Rect { w: q.w - cw - z(20.0), ..q }.cut(&was); write(cv, u, &w.q, q, on, blink, "Find in changes"); cv.clip = was; u.text(cv, q.x + q.w - cw - z(11.0), q.y, 32.0, &count, REGULAR, 12.0, t.dim);
            self.el(a, cv, u, q, El::Seek); let mut x = q.x + q.w + z(8.0); for (ic, e) in [("arrow-up", El::Up), ("arrow-down", El::Down), ("x", El::Shut)] { let p = Part::El(self.els.len() as u32); self.els.push(e); u.button(a, cv, Rect::new(x, y + z(8.0), z(28.0), z(28.0)), ic, p, false); x += z(28.0); } self.look = Some(w); low += z(44.0); cv.fill(Rect::new(r.x, r.y + low - one, r.w, one), t.line);
        }
        // The message and what to do with it.
        let staged = self.files.iter().filter(|f| f.staged).count(); let keys = u.keys; if let Some(mut w) = self.work.take() {
            if w.scope == "git" && w.error.is_empty() && (n > 0 || w.ahead > 0 || w.busy || !w.msg.text.is_empty()) {
                let mut y = r.y + low + z(10.0); let inner = (r.w - z(24.0) - z(22.0)) as f32; if n > 0 { w.msg.lay(cv.fonts, inner, 13.0 * k); let tall = ((w.msg.lines.len().clamp(1, 8) as f32 * 20.0 * k) as i32 + z(14.0)).min(r.h / 2); let q = Rect::new(r.x + z(12.0), y, r.w - z(24.0), tall); w.room = q; crate::sheet::entry(cv, q, &t, k, 12.0, keys && w.on, false); write(cv, u, &w.msg, q, keys && w.on, blink, &format!("What changed on {}", if w.branch.is_empty() { "this branch" } else { &w.branch })); self.el(a, cv, u, q, El::Msg); y += tall + z(8.0); }
                let mut right = r.x + r.w - z(12.0); let next = |s: &mut Self, e: El| { let p = Part::El(s.els.len() as u32); s.els.push(e); p }; if n > 0 { let p = next(self, El::Write); crate::review::word_at(a, cv, u, r.x + z(12.0), y, "magic-wand", if w.writing { "Writing…" } else { "Write it" }, p, w.busy || w.writing); let l = if w.busy { "Working…".into() } else if staged > 0 { format!("Commit {staged} staged") } else { "Commit all".into() }; let p = next(self, El::Commit); right = crate::review::word(a, cv, u, right, y, "", &l, p, true, w.busy || w.msg.text.trim().is_empty()) - z(8.0); }
                if w.head && w.far && (w.ahead > 0 || !w.up) { let l = if w.up { format!("Push {}", w.ahead) } else { "Publish branch".into() }; let p = next(self, El::Push); crate::review::word(a, cv, u, right, y, "arrow-up", &l, p, false, w.busy); } y += z(26.0) + z(10.0); low = y - r.y; cv.fill(Rect::new(r.x, y - one, r.w, one), t.line);
            } else if w.scope == "base" && w.error.is_empty() && w.head && w.far && w.own > 0 && w.branch != w.base.strip_prefix("origin/").unwrap_or(&w.base) {
                // The pull request: the one there is, or a new one.
                let mut y = r.y + low + z(10.0); let next = |s: &mut Self, e: El| { let p = Part::El(s.els.len() as u32); s.els.push(e); p }; let right = r.x + r.w - z(12.0);
                if let Some((l, title)) = a.pr_of(&self.cwd).filter(|p| p.v["state"] == "OPEN").map(|p| (format!("Show #{}", p.v["number"]), st(&p.v, "title").to_owned())) { let p = next(self, El::See); let left = crate::review::word(a, cv, u, right, y, "git-pull-request", &l, p, false, false); u.fit(cv, Rect::new(r.x + z(12.0), y, left - r.x - z(20.0), z(26.0)), &title, MEDIUM, 13.0, t.fg); }
                else {
                    let inner = (r.w - z(24.0) - z(22.0)) as f32; w.msg.lay(cv.fonts, inner, 13.0 * k); let tall = ((w.msg.lines.len().clamp(3, 12) as f32 * 20.0 * k) as i32 + z(14.0)).min(r.h / 2); let q = Rect::new(r.x + z(12.0), y, r.w - z(24.0), tall); w.room = q; crate::sheet::entry(cv, q, &t, k, 12.0, keys && w.on, false); write(cv, u, &w.msg, q, keys && w.on, blink, "Title of the pull request, then what it does"); self.el(a, cv, u, q, El::Msg); y += tall + z(8.0);
                    let p = next(self, El::New); let end = crate::review::word(a, cv, u, right, y, "", if w.busy { "Working…" } else { "Create pull request" }, p, true, w.busy || w.msg.text.trim().is_empty()); let p = next(self, El::Write); let x = crate::review::word_at(a, cv, u, r.x + z(12.0), y, "magic-wand", if w.writing { "Writing…" } else { "Write it" }, p, w.busy || w.writing) + z(14.0);
                    let l = "Draft"; let wide = cv.width(l, REGULAR, 12.0 * k); if x + wide + z(24.0) < end { let b = Rect::new(x, y, wide + z(24.0), z(26.0)); self.el(a, cv, u, b, El::Draft); let m = Rect::new(x, y + z(5.5), z(15.0), z(15.0)); if w.draft { cv.round(m, 4.5 * k, t.accent, 1.0, 4.0); cv.icon(m.x as f32 + 7.5 * k, m.y as f32 + 7.5 * k, icon("check"), 10.0 * k, 0x0d1017, true); } else { cv.frame(m, 4.5 * k, k, t.border); } u.text(cv, x + z(22.0), y, 26.0, l, REGULAR, 12.0, t.fg); }
                    if w.dirty > 0 { y += z(30.0); let l = if w.dirty == 1 { "One file isn't committed, and stays out of it".to_owned() } else { format!("{} files aren't committed, and stay out of it", w.dirty) }; u.fit(cv, Rect::new(r.x + z(14.0), y, r.w - z(28.0), z(20.0)), &l, REGULAR, 12.0, t.muted); y -= z(6.0); }
                } y += z(26.0) + z(10.0); low = y - r.y; cv.fill(Rect::new(r.x, y - one, r.w, one), t.line);
            } self.work = Some(w); }
        // A review that goes on, or what it found.
        let (count, since) = (self.notes.iter().filter(|n| n.find.is_some()).count(), self.work.as_ref().and_then(|w| w.review)); if count > 0 || since.is_some() {
            let y = r.y + low; let right = r.x + r.w - z(12.0); let mut b = |s: &mut Self, a: &mut App, cv: &mut Canvas, right: i32, l: &str, e: El| { let p = Part::El(s.els.len() as u32); s.els.push(e); crate::review::word(a, cv, u, right, y + z(7.0), "", l, p, false, false) };
            let (l, left) = if let Some(at) = since { let n = at.elapsed().as_secs(); (if n < 60 { format!("The agent reads the changes… {n}s") } else { format!("The agent reads the changes… {}m {}s", n / 60, n % 60) }, b(self, a, cv, right, "Stop", El::Halt)) } else { let x = b(self, a, cv, right, "Dismiss all", El::Wipe) - z(8.0); (if count == 1 { "One finding".into() } else { format!("{count} findings") }, b(self, a, cv, x, if count == 1 { "Fix it" } else { "Fix all" }, El::Mend)) };
            let q = Rect::new(r.x + z(12.0), y, left - r.x - z(20.0), z(40.0)); let w = cv.width(&l, MEDIUM, 13.0 * k).min(q.w); if since.is_none() { let b = Rect::new(q.x - z(6.0), y + z(7.0), w + z(30.0), z(26.0)); let p = self.el(a, cv, u, b, El::Next); if u.hot(a, p) { cv.round(b, 9.0 * k, t.hover, 1.0, 4.0); } cv.icon((q.x + w) as f32 + 12.0 * k, y as f32 + 20.0 * k, icon("caret-down"), 11.0 * k, t.muted, false); } u.fit(cv, q, &l, MEDIUM, 13.0, t.fg); low += z(40.0); cv.fill(Rect::new(r.x, r.y + low - one, r.w, one), t.line);
        }
        let b = Rect { y: r.y + low, h: (r.h - low).max(0), ..r }; if let Some(w) = &self.work { if n == 0 { crate::review::note(cv, u, b, if !w.error.is_empty() { &w.error } else if !w.known { "Looking…" } else if w.scope == "git" { "Everything is committed" } else { "This branch adds nothing yet" }); } } self.room = b; cv.clip = b.cut(&was); u.hit(a, cv, b, Part::Ground);
        let (head, high) = (z(28.0), z(20.0)); let (over, under) = (z(2.0) + one, one + z(6.0)); let step = 7.5 * k; let num = (self.digits as f32 * step + 16.0 * k).round() as i32; let wide = if split { b.w / 2 } else { b.w }; let gut = if split { num } else { num * 2 }; self.gut = gut; let left = gut + (2.0 * step + 8.0 * k).round() as i32; let fits = |w: i32| ((w - left) as f32 / step - 16.0 / 7.5).max(4.0) as usize; let (cols, across) = (fits(wide), fits(b.w));
        // Where everything is.
        let note_h = |n: &Note| if n.find.is_some() { n.room.h + z(76.0) + one * 2 } else { z(16.0) + n.room.h.max(z(68.0)) + z(40.0) + one * 2 }; let inner = (b.w - z(24.0) - z(22.0)) as f32; for n in &mut self.notes { if n.find.is_some() { n.edit.lay(cv.fonts, inner - z(10.0) as f32, 13.0 * k); n.room.h = if n.edit.text.is_empty() { 0 } else { (n.edit.lines.len() as f32 * 20.0 * k) as i32 }; continue; } n.edit.lay(cv.fonts, inner, 13.0 * k); n.room.h = z(68.0).max((n.edit.lines.len().max(1) as f32 * 20.0 * k) as i32 + z(14.0)); }
        let own = self.work.as_ref().is_some_and(|w| w.scope == "git"); let (sec, mut secs, mut ends) = (z(30.0), vec![], vec![]); let mut starts = vec![]; let mut y = z(6.0); let mut side = None; let mut go = None; for (i, f) in self.files.iter_mut().enumerate() { if own && side != Some(f.staged) { side = Some(f.staged); secs.push((y, f.staged)); y += sec; } starts.push(y); let y0 = y; y += head; if f.open { y += over; let mark = self.target.filter(|t| hide && t.0 == i).map_or(0, |t| t.1.wrapping_add(1)) + if hide { self.notes.iter().filter(|n| n.file == i).map(|n| n.line * 31 + 7).sum() } else { 0 };
            if f.laid != (cols, split, hide, mark) || f.at.len() != f.list.len() { f.laid = (cols, split, hide, mark); f.rows.clear(); f.at.clear(); for (i, e) in f.list.iter().enumerate() { let n = f.rows.len() as u32; code::wrap(i as u32, &e.line.chars, if e.op == '@' { if own { across.saturating_sub(6).max(8) } else { across + 2 } } else if e.op == '\\' { across } else { cols }, &mut f.rows); f.at.push((n, f.rows.len() as u32)); }
                let (notes, target) = (&self.notes, self.target); f.bands = bands(&f.list, split, hide, &|l| target == Some((i, l)) || notes.iter().any(|n| (n.file, n.line) == (i, l))); let tall = |l: usize| if l == NO { 0 } else { (f.at[l].1 - f.at[l].0) as usize }; for b in &mut f.bands { b.n = if b.same && !split { tall(b.b) } else { tall(b.a).max(tall(b.b)) }; } } let rows: usize = f.bands.iter().map(|b| b.n).sum::<usize>().max((hide && !f.list.is_empty()) as usize);
            if self.seek && self.target.is_some_and(|t| t.0 == i) { let l = self.target.unwrap().1; go = Some(match f.bands.iter().position(|b| b.a == l || b.b == l) { Some(n) => y + f.bands[..n].iter().map(|b| b.n).sum::<usize>() as i32 * high + high / 2 - b.h / 2, None => y0 }); } y += rows as i32 * high + self.notes.iter().filter(|n| n.file == i).map(note_h).sum::<i32>() + under; } y += one; ends.push(y); }
        self.tall = y + z(16.0); if let Some(g) = go { self.top = g; self.seek = false; } self.top = self.top.clamp(0, (self.tall - b.h).max(0)); let dark = crate::theme::dark(t.bg); let mouse = a.pointer(); let quiet = a.drag.is_some();
        for (y, staged) in secs { let y = b.y + y - self.top; if y + sec < b.y || y > b.y + b.h { continue; } let n = self.files.iter().filter(|f| f.staged == staged).count(); let x = b.x + z(12.0); let w = u.text(cv, x, y, 30.0, if staged { "Staged" } else { "Not staged" }, MEDIUM, 12.0, t.muted); u.text(cv, x + w + z(7.0), y, 30.0, &n.to_string(), REGULAR, 11.0, t.dim);
            let l = if staged { "Unstage all" } else { "Stage all" }; let w = cv.width(l, REGULAR, 12.0 * k); let q = Rect::new(b.x + b.w - w - z(24.0), y + z(4.0), w + z(16.0), z(22.0)); let p = self.el(a, cv, u, q, El::All(staged)); let hot = u.hot(a, p); if hot { cv.round(q, 8.0 * k, t.hover, 1.0, 4.0); } u.text(cv, q.x + z(8.0), q.y, 22.0, l, REGULAR, 12.0, if hot { t.fg } else { t.muted }); }
        for i in 0..self.files.len() {
            let y0 = b.y + starts[i] - self.top; let end = b.y + ends[i] - self.top; if end < b.y || y0 > b.y + b.h { continue; }
            if self.files[i].open {
                // Its lines, under its head: that one stays while they pass.
                let body = Rect { y: b.y.max(y0.min(b.y) + head), ..b }; let body = Rect { h: b.y + b.h - body.y, ..body }; cv.clip = Rect { y: (y0 + head).max(b.y), h: (b.y + b.h - (y0 + head).max(b.y)).max(0), ..b }.cut(&was); let _ = body; cv.fill(Rect::new(b.x, y0 + head + over - one, b.w, one), t.line); let mut y = y0 + head + over; let rows = self.files[i].bands.clone(); let m = (!quiet).then_some(mouse); if rows.is_empty() && hide && !self.files[i].list.is_empty() { u.text(cv, b.x + z(16.0), y, 20.0, "Only whitespace changed", REGULAR, 12.0, t.dim); y += high; }
                for band in rows {
                    let tall = band.n as i32 * high; let (l, lb) = (if band.a == NO { band.b } else { band.a }, band.b); let e = &self.files[i].list[l]; let op = if band.same { ' ' } else { e.op };
                    if y + tall > b.y && y < b.y + b.h {
                        let q = Rect::new(b.x, y, b.w, tall); let old = if band.a == NO { 0 } else { self.files[i].list[band.a].old }; let new = if lb == NO { 0 } else { self.files[i].list[lb].new };
                        if matches!(op, '@' | '\\') { self.cell(a, cv, u, q, i, l, op, &[], if split { num } else { 2 * num }, b.x + gut + z(8.0), m); }
                        else if split {
                            for (at, n, line, x, w) in [(band.a, old, '-', b.x, wide), (lb, new, '+', b.x + wide, b.w - wide)] { let q = Rect::new(x, y, w, tall); if at == NO { cv.fill(q, mix(t.bg, t.fg, 0.025)); continue; } self.cell(a, cv, u, q, i, at, if band.same { ' ' } else { line }, &[(n, x + num)], num, x + left, m); }
                            cv.fill(Rect::new(b.x + wide, y, one, tall), t.line);
                        } else { self.cell(a, cv, u, q, i, if band.same { lb } else { l }, op, &[(old, b.x + num), (new, b.x + 2 * num)], 2 * num, b.x + left, m); }
                        if op == '@' && own && !self.files[i].new && !self.files[i].clash && self.part(i, l).is_some() {
                            let staged = self.files[i].staged; let mut right = b.x + b.w - z(10.0); for (ic, e) in [(if staged { "minus" } else { "plus" }, El::Move(i, l)), ("arrow-u-up-left", El::Back(i, l))] { if staged && matches!(e, El::Back(..)) { continue; } let s = Rect::new(right - z(24.0), y, z(24.0), z(20.0)); let p = self.el(a, cv, u, s, e); let hot = u.hot(a, p); cv.round(s, 6.0 * k, if hot { t.hover } else { ink_of(u, '@').0 }, 1.0, 4.0); cv.icon(s.x as f32 + 12.0 * k, s.y as f32 + 10.0 * k, icon(ic), 12.0 * k, if hot { t.fg } else { t.muted }, false); right -= z(26.0); }
                        }
                    }
                    y += tall;
                    for j in 0..self.notes.len() { if self.notes[j].file != i || self.notes[j].line != band.a && self.notes[j].line != lb { continue; }
                        if let Some((level, title)) = self.notes[j].find.clone() { let h = note_h(&self.notes[j]); if y + h > b.y && y < b.y + b.h { self.found(a, cv, u, Rect::new(b.x, y, b.w, h), j, level, &title); } y += h; continue; }
                        let h = note_h(&self.notes[j]); let q = Rect::new(b.x, y, b.w, h); cv.fill(q, t.sidebar); cv.fill(Rect { h: one, ..q }, t.line); cv.fill(Rect { y: q.y + h - one, h: one, ..q }, t.line); let area = Rect::new(q.x + z(12.0), q.y + one + z(8.0), q.w - z(24.0), self.notes[j].room.h); self.notes[j].room = area; let on = u.keys && self.on == Some(j);
                        crate::sheet::entry(cv, area, &t, k, 16.0, on, false); write(cv, u, &self.notes[j].edit, area, on, a.blink_on, "Leave a comment"); self.el(a, cv, u, area, El::Text(j)); let mut right = area.x + area.w; let by = area.y + area.h + z(8.0);
                        for (l, e) in [("Add to message", El::Put(j)), ("Cancel", El::Cancel(j))] { let w = cv.width(l, MEDIUM, 13.0 * k) + z(26.0); let s = Rect::new(right - w, by, w, z(32.0)); let p = self.el(a, cv, u, s, e); let hot = u.hot(a, p); let go = matches!(e, El::Put(_)); if go { cv.round(s, 10.0 * k, if hot { mix(t.accent, 0xffffff, 0.15) } else { t.accent }, 1.0, 4.0); } else { if hot { cv.round(s, 10.0 * k, t.hover, 1.0, 4.0); } cv.frame(s, 10.0 * k, k, t.border); } u.text(cv, s.x + z(13.0), s.y, 32.0, l, MEDIUM, 13.0, if go { 0x0d1017 } else { t.fg }); right -= w + z(8.0); }
                        y += h;
                    }
                }
                cv.fill(Rect::new(b.x, y, b.w, one), t.line);
                cv.clip = b.cut(&was);
            }
            let f = &self.files[i]; let hy = if f.open { y0.max(b.y).min(end - head - one) } else { y0 }; let q = Rect::new(b.x + z(6.0), hy, b.w - z(12.0), head); let e0 = self.els.len() as u32; let acts = own && !f.clash; let on_btn = acts && (1..3).any(|n| u.hot(a, Part::El(e0 + n))); let p = Part::El(e0); let hot = u.hot(a, p) || on_btn; if f.open { cv.fill(Rect { x: b.x, w: b.w, ..q }, t.bg); } let g = if hot || f.open { cv.round(q, 10.0 * k, t.hover, 1.0, 4.0); t.hover } else { t.bg };
            let cy = q.y as f32 + 14.0 * k; cv.icon(q.x as f32 + 13.0 * k, cy, icon(if f.open { "caret-down" } else { "caret-right" }), 12.0 * k, if hot { t.fg } else { t.dim }, false); let (ic, c) = flow::file_icon(&f.name, dark); cv.icon(q.x as f32 + 34.0 * k, cy, icon(ic), 14.0 * k, c, false);
            let mut right = q.x + q.w - z(10.0) - z(6.6); u.mono(cv, right, q.y, 28.0, if f.clash { "!" } else if f.gone { "D" } else if f.made { "A" } else { "M" }, 11.0, if f.gone || f.clash { t.error } else if f.made { t.palette[2] } else { t.palette[3] }); let s = format!("+{} \u{2212}{}", f.add, f.del); let btns = right - z(6.0); right -= z(6.0) + (s.chars().count() as f32 * 6.6 * k).ceil() as i32; u.mono(cv, right, q.y, 28.0, &s, 11.0, t.dim); right -= z(6.0);
            let x = q.x + z(48.0); let w = (cv.width(&f.name, REGULAR, 13.0 * k) + one).min(right - x); u.fit(cv, Rect::new(x, q.y, w, head), &f.name, REGULAR, 13.0, t.fg); let (dx, fits) = (x + w + z(6.0), ((right - x - w - z(6.0)) as f32 / (6.6 * k)).floor() as i32); if !f.dir.is_empty() && fits > 2 { let n = f.dir.chars().count() as i32; let d: String = if n <= fits { f.dir.clone() } else { std::iter::once('…').chain(f.dir.chars().skip((n - fits + 1) as usize)).collect() }; u.mono(cv, dx, q.y, 28.0, &d, 11.0, mix(g, t.dim, 0.9)); }
            let staged = f.staged; self.el(a, cv, u, q, El::Head(i)); cv.fill(Rect::new(b.x, end - one, b.w, one), t.line);
            if acts { let mut right = btns; if hot { let w = z(if staged { 30.0 } else { 58.0 }).max(btns - right); cv.fill(Rect::new(btns - w - z(40.0), q.y + z(3.0), w + z(40.0), q.h - z(6.0)), g); } for (ic, e) in [(if staged { "minus" } else { "plus" }, El::Move(i, WHOLE)), ("arrow-u-up-left", El::Back(i, WHOLE))] { let s = Rect::new(right - z(26.0), q.y + z(2.0), z(26.0), z(24.0)); let p = Part::El(self.els.len() as u32); self.els.push(e); if hot && !(staged && matches!(e, El::Back(..))) { u.button(a, cv, s, ic, p, false); right -= z(28.0); } } }
        }
        cv.clip = was; u.bar(cv, b, self.top, self.tall);
    }
    fn click(&mut self, a: &mut App, host: &str, i: u32, n: u8) {
        let e = self.els.get(i as usize).copied(); if !matches!(e, Some(El::Msg)) { if let Some(w) = &mut self.work { w.on = false; } } if !matches!(e, Some(El::Seek)) { if let Some(k) = &mut self.look { k.on = false; } }
        match e {
            Some(El::Scope) => { let id = self.chat.clone(); a.scope_menu(host, &id, &self.key); } Some(El::Again) => self.again(),
            Some(El::How) => { let (s, w) = how(); let it = |l: &'static str, what: &str, on: bool| Item { check: Some(on), ..Item::new(0, l, crate::app::Act::Beside(host.into(), format!("{what}|"))) }; let at = a.pointer(); a.open_items(Menu::new(at, vec![it("Side by side", "how-split", s), it("Hide whitespace changes", "how-space", w), Item { sep: true, keys: "Ctrl+F".into(), ..Item::new(icon("magnifying-glass"), "Find in changes", crate::app::Act::Beside(host.into(), "find|".into())) }])); }
            Some(El::Seek) => { self.on = None; let at = self.look_at(a); let shift = a.mods.shift_key(); if let Some(k) = &mut self.look { k.on = true; k.q.point(at, n, shift); } a.caret(); if n < 2 { a.drag = Some(Drag::Beside(host.into(), 5, 0)); } } Some(El::Up) => self.search(Some(-1)), Some(El::Down) => self.search(Some(1)), Some(El::Shut) => self.unlook(),
            Some(El::Msg) => { self.on = None; let at = self.msg_at(a); let shift = a.mods.shift_key(); if let Some(w) = &mut self.work { w.on = true; w.msg.point(at, n, shift); } a.caret(); if n < 2 { a.drag = Some(Drag::Beside(host.into(), 5, 0)); } }
            Some(El::Write) => if let Some(w) = self.work.as_mut().filter(|w| !w.writing) { w.writing = true; a.work_write(host, &format!("d:{}", self.key), &self.cwd, &self.chat); }, Some(El::Draft) => if let Some(w) = &mut self.work { w.draft = !w.draft; },
            Some(El::See) => if let Some(v) = a.pr_of(&self.cwd).map(|p| format!("pull:{}|{}", p.v["number"], st(&p.v, "url"))) { a.act(crate::app::Act::Chat(self.chat.clone(), v), true); },
            Some(El::Review) => self.review(a, host), Some(El::Halt) => { if let Some(w) = &mut self.work { w.review = None; } let n = format!("{host}|d:{}", self.key); std::thread::spawn(move || { let _ = crate::chat::api("git:review-stop", &[json!(n)]); }); }
            Some(El::Next) => { let mut l: Vec<(usize, usize)> = self.notes.iter().filter(|n| n.find.is_some()).map(|n| (n.file, n.line)).collect(); l.sort(); if let Some(t) = l.iter().find(|x| self.target.is_some_and(|t| **x > t)).or(l.first()).copied() { self.files[t.0].open = true; self.target = Some(t); self.seek = true; } }
            Some(El::Mend) => self.mend(a, None), Some(El::Wipe) => { self.notes.retain(|n| n.find.is_none()); self.on = None; } Some(El::Fix(j)) => self.mend(a, Some(j)),
            Some(El::Commit | El::New) => self.commit(a, host), Some(El::Push) => { if let Some(w) = &mut self.work { w.busy = true; } self.git(a, host, json!({ "do": "push" })); } Some(El::All(s)) => self.git(a, host, json!({ "do": if s { "unstage-all" } else { "stage-all" } })),
            Some(El::Move(f, l)) => self.does(a, host, f, l, false), Some(El::Back(f, l)) => self.does(a, host, f, l, true),
            Some(El::Fold) => { for f in &mut self.files { f.open = false; } self.top = 0; } Some(El::Head(i)) => { let f = &mut self.files[i]; f.open = !f.open; }
            Some(El::Add(f, l)) => { self.on = Some(match self.notes.iter().position(|n| n.file == f && n.line == l && n.find.is_none()) { Some(i) => i, None => { self.notes.push(Note { file: f, line: l, edit: Edit::default(), room: Rect::default(), find: None }); self.notes.len() - 1 } }); a.caret(); }
            Some(El::Text(j)) => { self.on = Some(j); let at = self.caret_at(a, j); let shift = a.mods.shift_key(); self.notes[j].edit.point(at, n, shift); a.caret(); if n < 2 { a.drag = Some(Drag::Beside(host.into(), 5, 0)); } }
            Some(El::Cancel(j)) => self.drop_note(j), Some(El::Put(j)) => self.put(a, j), _ => self.on = None
        }
    }
    fn right(&mut self, a: &mut App, host: &str, i: u32) {
        let f = match self.els.get(i as usize) { Some(El::Head(f) | El::Line(f, _) | El::Add(f, _) | El::Move(f, _) | El::Back(f, _)) => *f, _ => return }; let line = if let Some(El::Line(_, l)) = self.els.get(i as usize) { let e = &self.files[f].list[*l]; if self.files[f].guessed { 0 } else { e.new.max(if e.new == 0 { e.old } else { 0 }) } } else { 0 }; let p = &self.files[f].path; let abs = if p.starts_with(['/', '\\']) || p.as_bytes().get(1) == Some(&b':') { p.clone() } else { format!("{}/{p}", self.cwd.trim_end_matches(['/', '\\'])) };
        let it = |ic: &str, l: &'static str, s: String| Item::new(icon(ic), l, crate::app::Act::Beside(host.into(), s)); let mut l = vec![it("file-text", "Open file", format!("goto|{line}|{abs}")), Item { logo: Some(("@vscode".into(), 0x0078d4)), ..it("code", "Open in VS Code", format!("code|{abs}")) }, it("folder-open", "Show in folder", format!("reveal|{abs}")), Item { sep: true, ..it("copy", "Copy path", format!("copy|{abs}")) }]; if let Some(El::Line(f, n)) = self.els.get(i as usize) { let e = &self.files[*f].list[*n]; l.push(it("copy", "Copy line", format!("copy|{}", e.line.text(0, usize::MAX)))); } if self.work.as_ref().is_some_and(|w| w.scope == "git") && !self.files[f].clash { let x = &self.files[f]; let n = l.len(); let git = |d: &str| format!("git|{}", json!({ "do": d, "path": x.path })); if x.staged { l.push(it("minus", "Unstage file", git("unstage"))); } else { l.push(it("plus", "Stage file", git("stage"))); l.push(it("arrow-u-up-left", if x.new { "Delete file" } else { "Take back changes" }, format!("back|{f}"))); } l[n].sep = true; }
        let at = a.pointer(); a.open_items(Menu::new(at, l));
    }
    fn key(&mut self, a: &mut App, host: &str, e: &KeyEvent, m: ModifiersState) -> bool {
        if m.control_key() && !m.alt_key() && matches!(&e.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("f")) { self.find(a); return true; }
        if let Some(k) = self.look.as_mut().filter(|k| k.on) {
            match &e.logical_key { Key::Named(NamedKey::Escape) => { self.unlook(); return true; } Key::Named(NamedKey::Enter) => { self.search(Some(if m.shift_key() { -1 } else { 1 })); return true; } _ => {} }
            let had = k.q.text.clone(); match k.q.key(&mut a.fonts, e, m) { Asks::Copy(t) | Asks::Cut(t) => set_clip(t, false), Asks::Paste => paste(format!("panel:{host}"), false), Asks::Not => return false, _ => {} } if had != k.q.text { self.search(Some(0)); } a.caret(); return true;
        }
        if let Some(j) = self.on.filter(|j| *j < self.notes.len()) {
            match &e.logical_key { Key::Named(NamedKey::Escape) => { self.drop_note(j); return true; } Key::Named(NamedKey::Enter) if m.control_key() || m.super_key() => { self.put(a, j); return true; } _ => {} }
            let n = &mut self.notes[j]; match n.edit.key(&mut a.fonts, e, m) { Asks::Copy(t) | Asks::Cut(t) => set_clip(t, false), Asks::Paste => paste(format!("panel:{host}"), false), Asks::Not => return false, _ => {} } a.caret(); return true;
        }
        if let Some(w) = self.work.as_mut().filter(|w| w.on) {
            match &e.logical_key { Key::Named(NamedKey::Escape) => { w.on = false; return true; } Key::Named(NamedKey::Enter) if m.control_key() || m.super_key() => { self.commit(a, host); return true; } _ => {} }
            match w.msg.key(&mut a.fonts, e, m) { Asks::Copy(t) | Asks::Cut(t) => set_clip(t, false), Asks::Paste => paste(format!("panel:{host}"), false), Asks::Not => return false, _ => {} } a.caret(); return true;
        }
        let (row, page) = (a.z(20.0) * 2, self.room.h - a.z(40.0)); let by = match &e.logical_key { Key::Named(k) => match k { NamedKey::ArrowDown => row, NamedKey::ArrowUp => -row, NamedKey::PageDown | NamedKey::Space => page, NamedKey::PageUp => -page, NamedKey::Home => -self.tall, NamedKey::End => self.tall, _ => return false }, _ => return false }; self.wheel(a, 0, by); true
    }
    fn text(&mut self, _a: &mut App, t: &str) { if let Some(k) = self.look.as_mut().filter(|k| k.on) { k.q.put(&t.replace(['\n', '\r'], " ")); self.search(Some(0)); } else if let Some(n) = self.on.and_then(|j| self.notes.get_mut(j)) { n.edit.put(t); } else if let Some(w) = self.work.as_mut().filter(|w| w.on) { w.msg.put(t); } }
    fn wheel(&mut self, _a: &mut App, _x: i32, y: i32) { self.top = (self.top + y).clamp(0, (self.tall - self.room.h).max(0)); }
    fn drag(&mut self, a: &mut App) { if self.look.as_ref().is_some_and(|k| k.on) { let at = self.look_at(a); self.look.as_mut().unwrap().q.point(at, 1, true); } else if let Some(j) = self.on.filter(|j| *j < self.notes.len()) { let at = self.caret_at(a, j); self.notes[j].edit.point(at, 1, true); } else if self.work.as_ref().is_some_and(|w| w.on) { let at = self.msg_at(a); self.work.as_mut().unwrap().msg.point(at, 1, true); } }
    fn did(&mut self, a: &mut App, host: &str, what: &str, v: &str, _said: Option<&str>) { if what == "find" { return self.find(a); } if let Some(w) = what.strip_prefix("how-") { let (mut s, mut h) = how(); if w == "split" { s = !s; } else { h = !h; } tv_core::store::set("terminalvibe.changes", Some(&format!("{} {}", if s { "split" } else { "" }, if h { "space" } else { "" }))); return; } if what == "git" { if let Ok(v) = serde_json::from_str(v) { self.git(a, host, v); } return; } if what == "back" { if let Some(f) = v.parse().ok().filter(|f| *f < self.files.len()) { self.does(a, host, f, WHOLE, true); } return; } if what == "goto" { if let Some((n, p)) = v.split_once('|') { crate::tell(crate::Ev::Chat(host.into(), "beside", json!({ "page": "", "what": "open", "path": p, "line": n.parse::<u64>().unwrap_or(0) }))); let _ = a; } } }
    fn told(&mut self, a: &mut App, _host: &str, what: &str, v: &Value) {
        let Some(w) = &mut self.work else { return }; match what { "work" => if w.take(v) { let l = v["files"].as_array().cloned().unwrap_or_default(); self.renew(&l); },
            "review" => { if w.review.take().is_none() || v["stopped"] == true { return; } let l = v["finds"].as_array(); match l { Some(l) if l.is_empty() => a.toast(crate::toasts::Toast::new(crate::toasts::Kind::Good, "The review found nothing wrong")), Some(l) => { self.finds(l); let n = self.notes.iter().filter(|n| n.find.is_some()).count(); if n < l.len() { let k = l.len() - n; a.say(&if k == 1 { "One finding is about a file that isn't here".into() } else { format!("{k} findings are about files that aren't here") }); } } None => a.toast(crate::toasts::Toast::new(crate::toasts::Kind::Bad, "No review").more(st(v, "error")).lasting(8000)) } }
            "wrote" => { w.writing = false; if let Some(t) = v["text"].as_str() { if w.msg.text.trim().is_empty() { w.msg.set(t); } else { w.msg.swap(0..w.msg.text.len(), t, t.len()); } w.on = true; self.on = None; a.caret(); } else { a.toast(crate::toasts::Toast::new(crate::toasts::Kind::Bad, "Nothing was written").more(st(v, "error")).lasting(8000)); } }
            _ => { w.busy = false; if (v["asked"]["do"] == "commit" || v["asked"]["do"] == "pull-new") && v["r"]["ok"] == true { w.msg.clear(); w.on = false; } self.again(); a.work_did(v); } }
    }
    fn tip(&self, i: u32) -> Option<String> { Some(match self.els.get(i as usize)? { El::Again => "Look again".into(), El::How => "How they are shown".into(), El::Up => "Previous (Shift+Enter)".into(), El::Down => "Next (Enter)".into(), El::Shut => "Close (Esc)".into(), El::Move(f, l) => format!("{} this {}", if self.files[*f].staged { "Unstage" } else { "Stage" }, if *l == WHOLE { "file" } else { "part" }), El::Back(f, l) => if *l == WHOLE && self.files[*f].new { "Delete this new file".into() } else { format!("Take back this {}", if *l == WHOLE { "file" } else { "part" }) }, El::Commit => "Commit (Ctrl+Enter)".into(), El::New => "Push the branch and open a pull request (Ctrl+Enter)".into(), El::Next => "Next finding".into(), El::Review => "Let the chat's agent review these changes".into(), El::Write => "The chat's agent writes it from the changes".into(), El::Fold => "Collapse files".into(), El::Head(i) => self.files[*i].path.clone(), El::Add(..) => "Comment".into(), _ => return None }) }
}
/// Text one types in, in a box of its own.
fn write(cv: &mut Canvas, u: &Ui, e: &Edit, r: Rect, on: bool, blink: bool, hold: &str) {
    let (t, k) = (&u.t, u.k); let size = 13.0 * k; let (x, y0) = (r.x + u.z(11.0), r.y + u.z(7.0)); let was = cv.clip; cv.clip = r.inset(u.one()).cut(&was); if e.text.is_empty() { u.text(cv, x, y0, 20.0, hold, REGULAR, 13.0, t.dim); } let s = e.sel(); let sc = mix(t.bg, t.accent, 0.35); let lead = u.z(20.0);
    for (i, l) in e.lines.iter().enumerate() { let y = y0 + (i as f32 * 20.0 * k).round() as i32; let end = l.pieces.last().map_or(0.0, |p| p.x + p.w);
        if !s.is_empty() && s.start < l.at.end && s.end > l.at.start { let spot = |cv: &mut Canvas, n: usize| { let (r, x) = e.spot(cv.fonts, n); if r == i { x } else { end } }; let from = if s.start <= l.at.start { 0.0 } else { spot(cv, s.start) }; let to = if s.end >= l.at.end { end + 4.0 * k } else { spot(cv, s.end) }; cv.fill(Rect::new(x + from as i32, y, (to - from).ceil() as i32, lead), sc); }
        for p in &l.pieces { let c = if p.kind == Kind::Word { t.accent } else { t.fg }; let _ = size; u.text(cv, x + p.x.round() as i32, y, 20.0, &e.text[p.at.clone()], REGULAR, 13.0, c); } }
    if on && blink { let (row, cx) = e.caret(cv.fonts); cv.fill(Rect::new(x + cx.round() as i32, y0 + (row as f32 * 20.0 * k).round() as i32 + u.z(2.0), u.one(), lead - u.z(4.0)), t.fg); } cv.clip = was;
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn beside() {
        let f = file(&json!({ "path": "a", "patch": "@@ -1,4 +1,4 @@\n one\n-two\n-  three\n+TWO\n+three\n+four\n@@ -9,1 +9,1 @@\n-x  y\n+x y" }), ""); let s = |split, hide, keep: usize| bands(&f.list, split, hide, &|l| l == keep).iter().map(|b| (if b.a == NO { 0 } else { b.a }, if b.b == NO { 0 } else { b.b }, b.same)).collect::<Vec<_>>();
        assert_eq!(s(false, false, 99), [(0, 0, false), (1, 1, true), (2, 0, false), (3, 0, false), (0, 4, false), (0, 5, false), (0, 6, false), (7, 0, false), (8, 0, false), (0, 9, false)]);
        assert_eq!(s(true, false, 99), [(0, 0, false), (1, 1, true), (2, 4, false), (3, 5, false), (0, 6, false), (7, 0, false), (8, 9, false)]);
        assert_eq!(s(true, true, 99), [(0, 0, false), (1, 1, true), (2, 4, false), (3, 5, true), (0, 6, false)]); assert_eq!(s(false, true, 9).len(), 8);
        let mut d = Diffs::new("all", &[json!({ "path": "a", "patch": "@@ -1 +1 @@\n-two two\n+Two" }), json!({ "path": "b", "patch": "@@ -1 +1 @@\n+two" })], "", ""); d.look = Some(Look { q: Edit::default(), l: vec![], at: 0, on: true, room: Rect::default(), opened: None }); d.look.as_mut().unwrap().q.set("TWO"); d.search(Some(0));
        assert_eq!((d.look.as_ref().unwrap().l.len(), d.target, d.files[0].open), (4, Some((0, 1)), true)); d.search(Some(-1)); assert_eq!((d.target, d.files[0].open, d.files[1].open), (Some((1, 1)), false, true));
    }
    #[test] fn parts() {
        let f = file(&json!({ "path": "/w/src/a.rs", "patch": "@@ -3,2 +3,3 @@ fn a\n one\n-let x = 1;\n+let x = 2;\n+more\n \n" }), "/w"); assert_eq!((f.name.as_str(), f.dir.as_str(), f.made, f.guessed), ("a.rs", "src", false, false)); assert_eq!(f.list.iter().map(|e| (e.op, e.old, e.new)).collect::<Vec<_>>(), [('@', 0, 0), (' ', 3, 3), ('-', 4, 0), ('+', 0, 4), ('+', 0, 5)]); assert!(f.list[2].marks.is_empty());
        let f = file(&json!({ "path": "b", "patches": ["+a", "+b"] }), ""); assert!(f.made && !f.guessed); assert_eq!(f.list[0].line.text(0, 99), "@@ -0,0 +1,2 @@"); assert_eq!(f.list[2].new, 2); let f = file(&json!({ "path": "c", "patch": "@@\n-ab c\n+ab d" }), ""); assert!(f.guessed); assert_eq!((f.list[1].marks.clone(), f.list[2].marks.clone()), (vec![(3, 4)], vec![(3, 4)]));
        assert!(covers(&json!({ "patch": "@@ -3,2 +10,3 @@\n" }), 12)); assert!(!covers(&json!({ "patch": "@@ -3,2 +10,3 @@\n" }), 6)); let c = |s: &str| s.chars().collect::<Vec<_>>(); assert_eq!(differ(&c("foo(a)"), &c("foo(a, b)")).1, [(5, 8)]);
    }
}
