//! What changed, in the panel beside a chat: file after file, line by line, with a comment on any of them. What a file's changes are is in `hunks`.
use crate::app::{paste, set_clip, App, Drag};
use crate::code::{self, Ink};
use crate::edit::{Asks, Edit, Kind};
use crate::flow;
use crate::font::{MEDIUM, REGULAR};
pub use crate::hunks::covers;
use crate::hunks::{tree, Band, File, Fit, Seen, Twig, NO};
use crate::icons::icon;
use crate::menu::{Item, Menu};
use crate::paint::{Canvas, Rect};
use crate::panel::{Part, Ui, View};
use crate::theme::{mix, Rgb};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

/// What is looked for in the changes: where it is (file, line, letters), and at which one is. `opened`: the file unfolded only for it.
struct Look { q: Edit, l: Vec<(usize, usize, u32, u32)>, at: usize, on: bool, room: Rect, opened: Option<usize> }
/// A comment on lines, from `from` to `line`. `find`: it comes from a review, how bad it is and in a few words what; `edit` then only shows the rest.
struct Note { file: usize, from: usize, line: usize, edit: Edit, room: Rect, find: Option<(u8, String)> }
#[derive(Clone, Copy, PartialEq)] enum El { Fold, Scope, /** What the branch is compared with. */ Base, Again, Msg, Commit, Push, /** An agent writes the message. */ Write, /** The pull request: a draft or not, to make, to see. */ Draft, New, See, /** A review: to ask for, to stop, all of it to the agent, all of it away; one finding to the agent. */ Review, Halt, Mend, Wipe, Next, Fix(usize), /** All that is staged, or all that isn't. */ All(bool), /** In or out; back: of a file, or of the part a line is in. */ Move(usize, usize), Back(usize, usize), Head(usize), /** Its path to the clipboard. */ Copy(usize), Line(usize, usize), Add(usize, usize), /** Lines that aren't shown: before which; all of them (0), some from above (1) or from below (2). */ More(usize, usize, u8), Text(usize), Cancel(usize), Put(usize), /** How they are shown: one of `HOW`, or the menu with all; and what is looked for in them. */ How(usize), Menu, Seek, Up, Down, Shut, /** The list of files. */ Dir(usize), Leaf(usize) }
pub struct Diffs { look: Option<Look>, key: String, chat: String, cwd: String, files: Vec<File>, digits: usize, gut: i32, notes: Vec<Note>, on: Option<usize>, top: i32, tall: i32, /** Along long lines that aren't broken. */ side: i32, wide: i32, room: Rect, els: Vec<El>, target: Option<(usize, usize)>, seek: bool, pub work: Option<crate::review::Work>,
    /// The lines that show, as they show. Lines marked for a comment: file, first, last. The list of files: folders shut, its lines, where it is, how far down and how tall.
    seen: HashMap<(usize, usize), Rc<Seen>>, pick: Option<(usize, usize, usize)>, shut: HashSet<String>, twigs: Option<Vec<Twig>>, list: Rect, list_top: i32, list_tall: i32, starts: Vec<(i32, i32)>, fit: (usize, u32) }
/// The whole of a file, for a button about it.
const WHOLE: usize = usize::MAX;
/// Files with more lines than this are folded at first.
const LONG: usize = 1500;
/// Ways to show them, as they are kept: the word, its name, and the icon.
const HOW: [(&str, &str, &str); 5] = [("split", "Side by side", "columns-2"), ("nowrap", "Don't break long lines", "text-wrap"), ("space", "Hide whitespace changes", "pilcrow"), ("notests", "Hide test files", "flask-conical"), ("tree", "List of files", "folder-tree")];
fn how() -> [bool; 5] { let s = tv_core::store::get("terminalvibe.changes").unwrap_or_default(); HOW.map(|h| s.split(' ').any(|w| w == h.0)) }
fn how_flip(i: usize) { let mut h = how(); h[i] = !h[i]; tv_core::store::set("terminalvibe.changes", Some(&HOW.iter().zip(h).filter(|x| x.1).map(|x| x.0.0).collect::<Vec<_>>().join(" "))); }

fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
fn digits(l: &[File]) -> usize { l.iter().filter(|f| !f.guessed).flat_map(|f| &f.list).map(|e| e.old.max(e.new)).max().unwrap_or(0).to_string().len().max(3) }
impl Diffs {
    /// `key`: the reply these are of, or "all". `chat`: where comments go.
    pub fn new(key: &str, files: &[Value], cwd: &str, chat: &str) -> Diffs {
        let files: Vec<File> = files.iter().map(|f| fresh(f, cwd)).collect(); let digits = digits(&files);
        Diffs { look: None, key: key.into(), chat: chat.into(), cwd: cwd.into(), files, digits, gut: 0, notes: vec![], on: None, top: 0, tall: 0, side: 0, wide: 0, room: Rect::default(), els: vec![], target: None, seek: false, work: None, seen: HashMap::new(), pick: None, shut: HashSet::new(), twigs: None, list: Rect::default(), list_top: 0, list_tall: 0, starts: vec![], fit: (0, 0) }
    }
    // ── Find ──
    fn find(&mut self, a: &mut App) { let k = self.look.get_or_insert_with(|| Look { q: Edit::default(), l: vec![], at: 0, on: true, room: Rect::default(), opened: None }); k.on = true; let n = k.q.text.len(); (k.q.from, k.q.cur) = (0, n); self.on = None; if let Some(w) = &mut self.work { w.on = false; } a.caret(); }
    /// Look for it. `by`: go to the next, or the one before; 0: to the first from here on. None: only see where it is.
    fn search(&mut self, by: Option<i32>) {
        let Some(k) = &mut self.look else { return }; let low = |c: char| c.to_lowercase().next().unwrap_or(c); let q: Vec<char> = k.q.text.chars().map(low).collect(); let was = k.l.get(k.at).copied(); let here = was.map(|w| (w.0, w.1, w.2)).or(self.target.map(|t| (t.0, t.1, 0))).unwrap_or_default();
        if !matches!(by, Some(n) if n != 0) { k.l.clear(); if !q.is_empty() { for (i, f) in self.files.iter().enumerate() { for n in (0..f.list.len()).filter(|n| !matches!(f.list[*n].op, b'@' | b'\\')) { let c = &f.plain(n).chars; let mut p = 0; while p + q.len() <= c.len() { if c[p..].iter().zip(&q).all(|(a, b)| low(*a) == *b) { k.l.push((i, n, p as u32, (p + q.len()) as u32)); p += q.len(); } else { p += 1; } } } } } k.at = k.l.iter().position(|x| (x.0, x.1, x.2) >= here).unwrap_or(0); }
        else if !k.l.is_empty() { k.at = (k.at as i32 + by.unwrap()).rem_euclid(k.l.len() as i32) as usize; }
        if by.is_none() { return; } let to = k.l.get(k.at).copied(); if let Some(o) = k.opened.filter(|o| to.is_none_or(|t| t.0 != *o)) { if let Some(f) = self.files.get_mut(o) { f.open = false; } k.opened = None; }
        self.target = None; if let Some(t) = to { let f = &mut self.files[t.0]; if !f.open { f.open = true; k.opened = Some(t.0); } self.target = Some((t.0, t.1)); self.seek = true; }
    }
    fn unlook(&mut self) { self.look = None; }
    fn look_at(&self, a: &mut App) -> usize { let (x, _) = a.pointer(); let k = self.look.as_ref().unwrap(); k.q.hit(&mut a.fonts, (x - k.room.x) as f32 - 11.0 * a.scale, 0) }
    /// One line of a file's changes, or its half when they are side by side. `num`: its number.
    #[allow(clippy::too_many_arguments)] fn cell(&mut self, a: &mut App, cv: &mut Canvas, u: &Ui, q: Rect, i: usize, l: usize, op: u8, num: u32, gut: i32, mouse: Option<(i32, i32)>) {
        let (t, k, one) = (&u.t, u.k, u.one()); let z = |v: f32| u.z(v); let (high, size) = (z(20.0), 12.5 * k); let step = 0.6 * size; let (g, mg, c) = ink_of(u, op); let was = cv.clip; let on = self.pick.is_some_and(|p| p.0 == i && (p.1.min(p.2)..=p.1.max(p.2)).contains(&l)) || self.notes.iter().any(|n| n.file == i && n.find.is_none() && (n.from..=n.line).contains(&l));
        let g = if on { mix(g, t.accent, 0.16) } else { g }; cv.fill(q, g); let bar = z(4.0); if on { cv.fill(Rect { w: bar, ..q }, t.accent); } else if op == b'+' { cv.fill(Rect { w: bar, ..q }, c); } else if op == b'-' { let n = z(2.0).max(1); let mut y = q.y + (q.y.rem_euclid(2 * n) != 0) as i32 * (2 * n - q.y.rem_euclid(2 * n)); while y < q.y + q.h { cv.fill(Rect::new(q.x, y, bar, n.min(q.y + q.h - y)), c); y += 2 * n; } }
        if !self.files[i].guessed && num > 0 { let s = num.to_string(); u.mono(cv, q.x + gut - z(15.0) - (s.len() as f32 * step).round() as i32, q.y, 20.0, &s, 12.0, if op == b' ' { t.dim } else { c }); }
        let seen = match self.seen.get(&(i, l)) { Some(s) => s.clone(), None => { let s = Rc::new(self.files[i].seen(l)); self.seen.insert((i, l), s.clone()); s } };
        let here = self.look.as_ref().and_then(|k| k.l.get(k.at)).filter(|m| (m.0, m.1) == (i, l)).map_or((0, 0), |m| (m.2, m.3)); let found: Vec<(u32, u32)> = self.look.as_ref().map_or(vec![], |k| { let n = k.l.partition_point(|m| (m.0, m.1) < (i, l)); k.l[n..].iter().take_while(|m| (m.0, m.1) == (i, l)).map(|m| (m.2, m.3)).collect() });
        let ink = Ink { t, size, fg: if op == b'\\' { t.dim } else { t.fg }, ground: g, sel: None, lead: high }; let w = flow::warning(t); let x0 = q.x + gut; cv.clip = Rect { x: x0, w: q.x + q.w - x0, ..q }.cut(&was); let x = x0 + z(4.0) - self.side;
        for (n, r) in seen.rows.iter().enumerate() { let y = q.y + n as i32 * high; if y + high <= was.y || y >= was.y + was.h { continue; }
            // The words that are other ones stand on a ground of their own.
            if op != b' ' { for m in &seen.marks { let (f, e) = (m.0.max(r.from), m.1.min(r.to)); if f >= e { continue; } let at = |n: u32| (seen.line.chars[r.from as usize..n as usize].iter().map(|c| if *c == code::FILL { 1 } else { flow::cells(*c) }).sum::<usize>() as f32 * step).round() as i32; let (f, e) = (at(f), at(e)); cv.round(Rect::new(x + f - one, y + z(1.5), e - f + 2 * one, high - z(3.0)), 5.0 * k, mg, 1.0, 4.0); } }
            code::paint(cv, &seen.line, *r, l, x, y + z(10.0 + 12.5 * 0.355), y, &ink, &[(&found, mix(t.bg, w, 0.3)), (&[here], mix(t.bg, w, 0.6))]); } cv.clip = was;
        if self.target == Some((i, l)) { let c = mix(t.bg, t.accent, 0.55); cv.fill(Rect { h: one, ..q }, c); cv.fill(Rect { y: q.y + q.h - one, h: one, ..q }, c); }
        self.el(a, cv, u, q, El::Line(i, l)); let p = Part::El(self.els.len() as u32); self.els.push(El::Add(i, l)); if mouse.is_some_and(|m| q.cut(&cv.clip).has(m.0, m.1)) { let s = Rect::new(q.x + gut - z(14.0), q.y + z(1.0), z(18.0), z(18.0)); cv.pops.push(s.cut(&cv.clip)); u.hit(a, cv, s, p); cv.round(s, 6.0 * k, if u.hot(a, p) { mix(t.accent, 0xffffff, 0.15) } else { t.accent }, 1.0, 4.0); cv.icon(s.x as f32 + 9.0 * k, s.y as f32 + 9.0 * k, icon("plus"), 12.0 * k, 0x0d1017, false); }
    }
    /// Lines that didn't change and aren't shown: how many, and buttons that bring them.
    #[allow(clippy::too_many_arguments)] fn skip(&mut self, a: &mut App, cv: &mut Canvas, u: &Ui, q: Rect, i: usize, l: usize, gut: i32) {
        let (t, k) = (&u.t, u.k); let z = |v: f32| u.z(v); let ground = mix(t.bg, t.fg, 0.045); cv.fill(q, ground); let f = &self.files[i]; let Some(g) = f.gap(l) else { return }; let live = self.work.is_some();
        let words = match g.n { Some(1) => "1 unmodified line".to_owned(), Some(n) => format!("{n} unmodified lines"), None => "More unmodified lines".to_owned() }; let about = if l == NO { String::new() } else { f.str(l).to_owned() }; let mut hot = false;
        if live { let p = self.el(a, cv, u, q, El::More(i, l, if g.n.is_none() { 1 } else { 0 })); hot = u.hot(a, p); let long = g.n.is_none_or(|n| n > 20); let above = g.new > 1; let acts: &[(&str, u8)] = if !long { &[("chevrons-up-down", 0)] } else if l == NO { &[("chevron-down", 1)] } else if above { &[("chevron-down", 1), ("chevron-up", 2)] } else { &[("chevron-up", 2)] };
            let w = z(22.0); let mut x = q.x + (gut - w * acts.len() as i32) / 2; for (ic, n) in acts { let b = Rect::new(x, q.y + z(1.0), w, q.h - z(2.0)); let p = self.el(a, cv, u, b, El::More(i, l, *n)); let on = u.hot(a, p); if on { cv.round(b, 7.0 * k, t.hover, 1.0, 4.0); } hot |= on; cv.icon(b.x as f32 + b.w as f32 / 2.0, b.y as f32 + b.h as f32 / 2.0, icon(ic), 13.0 * k, if on { t.fg } else { t.muted }, false); x += w; } }
        let x = q.x + gut + z(4.0); let w = u.text(cv, x, q.y, 24.0, &words, REGULAR, 11.5, if hot { t.fg } else { t.muted }); if !about.is_empty() { let x = x + w + z(14.0); let n = ((q.x + q.w - z(12.0) - x) as f32 / (0.6 * 11.0 * k)) as usize; if n > 6 { u.mono(cv, x, q.y, 24.0, &flow::cells_cut(&about, n), 11.0, t.dim); } }
    }
    fn again(&mut self) { if let Some(w) = &mut self.work { w.soon(); } }
    pub fn folder(&self) -> String { self.cwd.clone() }
    /// The folder was looked at: what is unfolded and written stays, as far as it is still there.
    fn renew(&mut self, l: &[Value]) {
        let mut old = std::mem::replace(&mut self.files, l.iter().map(|f| fresh(f, &self.cwd)).collect()); let mut to = vec![None; old.len()]; (self.target, self.pick, self.twigs) = (None, None, None); self.seen.clear();
        for (i, o) in old.iter().enumerate() { let at = self.files.iter().position(|f| f.path == o.path && f.staged == o.staged).or_else(|| self.files.iter().position(|f| f.path == o.path)); if let Some(f) = at.map(|j| &mut self.files[j]) { f.open = o.open; to[i] = at; } }
        let (mut on, files) = (None, &self.files); let was = self.on; let mut n = 0; let mut k = 0; self.notes.retain_mut(|x| { let mine = was == Some(k); k += 1; let Some(j) = to[x.file] else { return false }; let (a, b) = (&old[x.file], &files[j]);
            let find = |l: usize| if a.same_as(b) { Some(l) } else { let e = &a.list[l]; let t = a.str(l); (0..b.list.len()).filter(|n| b.list[*n].op == e.op && b.str(*n) == t).min_by_key(|n| { let o = &b.list[*n]; (o.new.max(o.old) as i64 - e.new.max(e.old) as i64).abs() }) }; let (Some(f), Some(l)) = (find(x.from), find(x.line)) else { return false }; (x.file, x.from, x.line) = (j, f.min(l), l); if mine { on = Some(n); } n += 1; true }); self.on = on;
        // The same as before: with all that was unfolded in it.
        for (i, o) in old.drain(..).enumerate() { if let Some(f) = to[i].map(|j| &mut self.files[j]).filter(|f| f.same_as(&o)) { f.stay(o); } } self.digits = digits(&self.files);
        if let Some(k) = &mut self.look { k.opened = None; } self.search(None);
    }
    /// Some of the lines that aren't shown are read from the file as it is there.
    fn more(&mut self, a: &mut App, host: &str, i: usize, l: usize, way: u8) {
        let f = &self.files[i]; let (Some(g), Some(w)) = (f.gap(l), &self.work) else { return }; let from = match &w.what[..] { "git" => if f.staged { "staged" } else { "" }, s => s.strip_prefix("commit:").unwrap_or("") }.to_owned();
        let (a0, b0) = match (way, g.n) { (0, Some(n)) => (g.new, g.new + n - 1), (2, Some(n)) => (g.new + n.saturating_sub(20), g.new + n - 1), (_, Some(n)) => (g.new, g.new + n.min(20) - 1), _ => (g.new, g.new + 19) }; let q = json!({ "path": f.path, "staged": f.staged, "line": if l == NO { json!(null) } else { json!(l) }, "old": g.old, "new": g.new, "way": way }); let _ = a;
        let (h, key, cwd) = (host.to_owned(), format!("d:{}", self.key), self.cwd.clone()); std::thread::spawn(move || { let r = crate::chat::api("git:lines", &[json!(cwd), q["path"].clone(), json!(from), json!([[a0, b0]])]).unwrap_or_else(|e| json!({ "error": e })); crate::tell(crate::Ev::Chat(h, "beside", json!({ "page": key, "what": "lines", "v": { "q": q, "r": r } }))); });
    }
    /// Those lines came.
    fn grown(&mut self, a: &mut App, v: &Value) {
        let (q, r) = (&v["q"], &v["r"]); if let Some(e) = r["error"].as_str() { return a.say(e); } let n = |k: &str| q[k].as_u64().unwrap_or(0); let l = q["line"].as_u64().map_or(NO, |l| l as usize); let Some(i) = self.files.iter().position(|f| f.path == st(q, "path") && f.staged == (q["staged"] == true)) else { return }; let f = &mut self.files[i];
        let Some(g) = f.gap(l).filter(|g| g.old as u64 == n("old") && g.new as u64 == n("new")) else { return }; f.total = r["total"].as_u64().map(|t| t as u32); let part = &r["ranges"][0]; let lines: Vec<&str> = part["lines"].as_array().into_iter().flatten().filter_map(Value::as_str).collect(); let from = part["from"].as_u64().unwrap_or(1) as u32; let up = n("way") == 2 && l != NO;
        let at = if l == NO { f.list.len() } else if up { l + 1 } else { l }; let many = f.grow(at, &g, from, &lines); if up { f.starts(l, g.old + (from - g.new), from); } f.gaps.clear(); f.anew();
        let push = |x: &mut usize| if *x != NO && *x >= at { *x += many; }; for x in self.notes.iter_mut().filter(|x| x.file == i) { push(&mut x.from); push(&mut x.line); } if let Some(t) = self.target.as_mut().filter(|t| t.0 == i) { push(&mut t.1); } self.pick = None; self.seen.clear(); self.digits = digits(&self.files); self.search(None);
        // What was under the button stays where it was, when the new lines came above it.
        if up { self.top += many as i32 * a.z(20.0); }
    }
    fn git(&mut self, a: &mut App, host: &str, v: Value) { a.work_act(host, &format!("d:{}", self.key), &self.cwd, v); }
    /// A button about a file or a part of it. `back`: its changes go.
    fn does(&mut self, a: &mut App, host: &str, f: usize, l: usize, back: bool) {
        let x = &self.files[f]; let mut v = json!({ "do": if back { "revert" } else if x.staged { "unstage" } else { "stage" }, "path": x.path }); if l != WHOLE { let Some((_, s)) = x.part(l) else { return }; v["sum"] = json!(s); }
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
        for v in l { let line = v["line"].as_u64().unwrap_or(0) as u32; let far = |f: &File| f.list.iter().enumerate().filter(|(_, e)| e.new > 0 && e.op != b'@').map(|(i, e)| (e.new.abs_diff(line), i)).min().unwrap_or((u32::MAX, 0)); let Some((_, at, i)) = self.files.iter().enumerate().filter(|(_, f)| same(&f.path, st(v, "path"))).map(|(i, f)| { let (d, at) = far(f); (d, at, i) }).min() else { continue };
            if self.files[i].list.is_empty() { continue; } let mut edit = Edit::default(); edit.set(st(v, "body")); self.notes.push(Note { file: i, from: at, line: at, edit, room: Rect::default(), find: Some((v["level"].as_u64().unwrap_or(1) as u8, st(v, "title").into())) }); self.files[i].open = true; if first.is_none_or(|f| (i, at) < f) { first = Some((i, at)); } }
        self.target = None; if let Some(f) = first { self.target = Some(f); self.seek = true; }
    }
    /// Findings go to the agent: one, or all.
    fn mend(&mut self, a: &mut App, one: Option<usize>) {
        let mut l: Vec<usize> = (0..self.notes.len()).filter(|i| self.notes[*i].find.is_some() && one.is_none_or(|o| o == *i)).collect(); if l.is_empty() { return; } l.sort_by_key(|i| self.notes[*i].find.as_ref().unwrap().0); let base = self.cwd.trim_end_matches(['/', '\\']);
        let tell = |i: usize| { let n = &self.notes[i]; let f = &self.files[n.file]; let p = f.path.strip_prefix(base).unwrap_or(&f.path).trim_start_matches(['/', '\\']); let e = &f.list[n.line]; format!("**{}**\n`{p}:{}`\n{}", n.find.as_ref().unwrap().1, e.new.max(1), n.edit.text) };
        let t = if l.len() == 1 { format!("A review of the changes found this. See whether it is right; if it is, fix it.\n\n{}", tell(l[0])) } else { format!("A review of the changes found these {} things. See of each whether it is right, and fix those that are.\n\n{}", l.len(), l.iter().enumerate().map(|(n, i)| format!("{}. {}", n + 1, tell(*i).replace('\n', "\n   "))).collect::<Vec<_>>().join("\n\n")) };
        a.hand(&self.chat, &t); match one { Some(i) => self.drop_note(i), None => { self.notes.retain(|n| n.find.is_none()); self.on = None; } }
    }
    pub fn review(&mut self, a: &mut App, host: &str) { let Some(w) = self.work.as_mut().filter(|w| w.review.is_none()) else { return }; w.review = Some(std::time::Instant::now()); a.work_review(host, &w.what, &self.cwd, &self.chat); }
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
    pub fn seek(&mut self, is: &dyn Fn(&str) -> bool, line: usize) { let Some(i) = self.files.iter().position(|f| is(&f.path)) else { return }; let f = &mut self.files[i]; f.open = true; let n = line as u32; let at = (n > 0 && !f.guessed).then(|| f.list.iter().position(|e| (if e.new > 0 { e.new } else { e.old }) == n && e.op != b'@')).flatten(); self.target = Some((i, at.unwrap_or(usize::MAX))); self.seek = true; }
    pub fn cursor(&self, i: u32, x: i32) -> u8 { match self.els.get(i as usize) { Some(El::Text(_) | El::Msg | El::Seek) => 1, Some(El::Line(..)) => { let half = if how()[0] { self.room.w / 2 } else { self.room.w }; if (x - self.room.x) % half.max(1) < self.gut { 0 } else { 2 } } _ => 0 } }
    pub fn types(&self) -> bool { self.look.as_ref().is_some_and(|k| k.on) || self.on.is_some() || self.work.as_ref().is_some_and(|w| w.on) }
    fn el(&mut self, a: &mut App, cv: &Canvas, u: &Ui, r: Rect, e: El) -> Part { let p = Part::El(self.els.len() as u32); self.els.push(e); u.hit(a, cv, r, p); p }
    fn drop_note(&mut self, i: usize) { self.notes.remove(i); self.on = match self.on { Some(o) if o == i => None, Some(o) if o > i => Some(o - 1), o => o }; }
    /// A line's comment goes into the message.
    fn put(&mut self, a: &mut App, i: usize) {
        let n = &self.notes[i]; let text = n.edit.text.trim().to_owned(); if text.is_empty() { self.on = Some(i); return; } let f = &self.files[n.file]; let e = &f.list[n.line]; let line = if f.guessed { 0 } else if e.new > 0 { e.new } else { e.old }; let tail = if line > 0 { format!(":{line}") } else { String::new() };
        let span = if n.from < n.line && !f.guessed { let o = &f.list[n.from]; let (a, b) = (if o.new > 0 { o.new } else { o.old }, line); if a < b { format!("(lines {a} to {b}) ") } else { String::new() } } else { String::new() }; let p = f.path.clone(); let mention = format!("@{}{tail}", if p.contains(char::is_whitespace) { format!("\"{p}\"") } else { p.clone() }); let abs = if p.starts_with(['/', '\\']) || p.as_bytes().get(1) == Some(&b':') || self.cwd.is_empty() { p.clone() } else { format!("{}/{p}", self.cwd.trim_end_matches(['/', '\\'])) };
        let chip = json!({ "at": true, "mention": mention, "name": format!("{}{tail}", crate::panel::base(&p)), "path": abs, "diff": p, "line": if line > 0 { json!(line) } else { json!("") }, "diffKey": self.key }); self.drop_note(i); let id = self.chat.clone();
        if let Some(c) = a.chats.get_mut(&id) { if !c.files.iter().any(|f| f["mention"] == mention.as_str()) { c.files.push(chip); } } a.write_in(&id, &format!("{mention} {span}{text} "));
    }
    fn caret_at(&self, a: &mut App, i: usize) -> usize { let (x, y) = a.pointer(); let k = a.scale; let n = &self.notes[i]; let r = n.room; n.edit.hit(&mut a.fonts, (x - r.x) as f32 - 11.0 * k, (((y - r.y) as f32 / k - 7.0) / 20.0).floor() as i32) }
}fn f_len(f: &File) -> usize { f.bands.len() }
/// Where the other side has no line: slanted strokes.
fn hatch(cv: &mut Canvas, q: Rect, k: f32, t: &crate::theme::Theme) {
    cv.fill(q, mix(t.bg, t.fg, 0.015)); let c = mix(t.bg, t.fg, 0.12); let gap = (8.0 * k).round().max(4.0) as i32; let one = k.round().max(1.0) as i32; let r = q.cut(&cv.clip);
    let mut y = r.y; while y < r.y + r.h { let mut x = r.x + (gap - (r.x + y).rem_euclid(gap)) % gap; while x < r.x + r.w { cv.fill(Rect::new(x, y, one, one), c); x += gap; } y += one; }
}
fn fresh(f: &Value, cwd: &str) -> File { let mut f = File::new(f, cwd); f.open = f.list.len() <= LONG; f }
/// The ground of a line, of what is another word in it, and its colour.
fn ink_of(u: &Ui, op: u8) -> (Rgb, Rgb, Rgb) { let t = &u.t; let of = |c: Rgb| (mix(t.bg, c, 0.10), mix(t.bg, c, 0.30), c); match op { b'+' => of(flow::success(t)), b'-' => of(t.error), _ => (t.bg, t.bg, t.dim) } }
/// How tall the head of a file is, in points.
const HEAD: f32 = 34.0;
impl Diffs {
    pub fn changed(&mut self) { self.seen.clear(); self.twigs = None; self.side = 0; self.pick = None; }
    fn can_review(&self) -> bool { self.work.as_ref().is_some_and(|w| w.scope != "commit" && w.review.is_none()) }
    /// What it is of, how much, and the ways to see it. What there is no room for is in the menu at its end.
    fn bar(&mut self, a: &mut App, cv: &mut Canvas, u: &Ui, r: Rect, h: [bool; 5]) {
        let (t, k) = (&u.t, u.k); let z = |v: f32| u.z(v); let git = self.work.is_some(); let (add, del) = self.files.iter().filter(|f| !(h[3] && f.test)).fold((0, 0), |s, f| (s.0 + f.add, s.1 + f.del)); let mut x = r.x + z(8.0);
        let mut pick = |me: &mut Diffs, a: &mut App, cv: &mut Canvas, l: &str, most: i32, e: El| { let w = cv.width(l, MEDIUM, 13.0 * k).min(most); let b = Rect::new(x, r.y + z(6.0), w + z(32.0), z(28.0)); let p = me.el(a, cv, u, b, e); let hot = u.hot(a, p); if hot { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } u.fit(cv, Rect::new(x + z(9.0), r.y, w + 2, z(40.0)), l, MEDIUM, 13.0, t.fg); cv.icon((x + w) as f32 + 19.0 * k, r.y as f32 + 20.0 * k, icon("caret-down"), 12.0 * k, if hot { t.fg } else { t.muted }, false); x += b.w + z(2.0); };
        let vs = self.work.as_ref().filter(|w| w.scope == "base" && !w.base.is_empty()).map(|w| if r.w > z(620.0) && !w.branch.is_empty() { format!("{} \u{2192} {}", w.branch, w.base) } else { format!("vs {}", w.base) }); let l = self.work.as_ref().map_or(match &self.key[..] { "all" => "This chat".to_owned(), _ => "One turn".to_owned() }, |w| w.title()); if git || a.in_git(&self.chat) || self.key != "git" { pick(self, a, cv, &l, r.w / 3, El::Scope); } if let Some(l) = vs { pick(self, a, cv, &l, r.w * 2 / 5, El::Base); }
        // From the right: the menu, then as many as fit.
        let mut right = r.x + r.w - z(8.0); let q = |right: i32| Rect::new(right - z(28.0), r.y + z(6.0), z(28.0), z(28.0)); let p = Part::El(self.els.len() as u32); self.els.push(El::Menu); u.button(a, cv, q(right), "dots-three", p, false); right -= z(28.0);
        let s = format!("+{add}"); let d = format!("\u{2212}{del}"); let nums = z(8.0) * 3 + ((s.len() + d.chars().count()) as f32 * 0.6 * 11.5 * k) as i32; let tests = self.files.iter().any(|f| f.test);
        let mut l: Vec<(&str, El, bool)> = vec![]; if self.list.w > 0 || r.w > z(TREE + 300.0) { l.push(("folder-tree", El::How(4), h[4])); } if tests { l.push(("flask-conical", El::How(3), h[3])); } l.push(("pilcrow", El::How(2), h[2])); l.push(("text-wrap", El::How(1), !h[1])); l.push(("columns-2", El::How(0), h[0])); l.push((if self.files.iter().any(|f| f.open) { "chevrons-down-up" } else { "chevrons-up-down" }, El::Fold, false)); if git { l.push(("arrow-clockwise", El::Again, false)); }
        let room = ((right - x - nums) / z(28.0).max(1)).max(0) as usize; for want in [El::How(3), El::How(2), El::How(1), El::How(4), El::Again, El::How(0), El::Fold] { if l.len() <= room { break; } l.retain(|x| x.1 != want); }
        for (ic, e, on) in l {
            // One column or two: both are there, the one that counts stands out.
            if e == El::How(0) && right - z(62.0) > x + nums { let b = Rect::new(right - z(60.0), r.y + z(7.0), z(56.0), z(26.0)); cv.round(b, 9.0 * k, mix(t.bg, t.fg, 0.06), 1.0, 4.0); for (n, ic) in ["rows-2", "columns-2"].into_iter().enumerate() { let s = Rect::new(b.x + z(2.0) + n as i32 * z(26.0), b.y + z(2.0), z(26.0), z(22.0)); let is = (n == 1) == on; let p = if is { None } else { Some(self.el(a, cv, u, s, El::How(0))) }; if is { cv.round(s, 7.0 * k, mix(t.bg, t.fg, 0.16), 1.0, 4.0); } cv.icon(s.x as f32 + 13.0 * k, s.y as f32 + 11.0 * k, icon(ic), 14.0 * k, if is || p.is_some_and(|p| u.hot(a, p)) { t.fg } else { t.muted }, false); } right -= z(64.0); continue; }
            let p = Part::El(self.els.len() as u32); self.els.push(e); u.button(a, cv, q(right), ic, p, on); right -= z(28.0);
        }
        if right - x > nums { let x = right - nums + z(8.0); let w = u.mono(cv, x, r.y, 40.0, &s, 11.5, flow::success(t)); u.mono(cv, x + w + z(8.0), r.y, 40.0, &d, 11.5, t.error); }
    }
    /// The files in their folders, at the right.
    fn leaves(&mut self, a: &mut App, cv: &mut Canvas, u: &Ui, r: Rect, hide: bool, now: Option<usize>) {
        let (t, k, one) = (&u.t, u.k, u.one()); let z = |v: f32| u.z(v); let was = cv.clip; cv.clip = r.cut(&was); u.hit(a, cv, r, Part::Ground); cv.fill(Rect { w: one, ..r }, t.line); let r = Rect { x: r.x + one, w: r.w - one, ..r }; if self.twigs.is_none() { self.twigs = Some(tree(&self.files.iter().enumerate().filter(|f| !(hide && f.1.test)).map(|f| (f.0, f.1.rel().replace('\\', "/"))).collect::<Vec<_>>(), &self.shut)); }
        let twigs = self.twigs.take().unwrap(); let high = z(26.0); let n = self.files.iter().filter(|f| !(hide && f.test)).count(); let w = u.text(cv, r.x + z(14.0), r.y, 34.0, "Files", MEDIUM, 12.0, t.muted); u.text(cv, r.x + z(20.0) + w, r.y, 34.0, &n.to_string(), REGULAR, 11.5, t.dim);
        let b = Rect { y: r.y + z(34.0), h: r.h - z(34.0), ..r }; self.list = b; self.list_tall = twigs.len() as i32 * high + z(8.0); self.list_top = self.list_top.clamp(0, (self.list_tall - b.h).max(0)); cv.clip = b.cut(&was); let from = (self.list_top / high).max(0) as usize; let dark = crate::theme::dark(t.bg);
        for (i, x) in twigs.iter().enumerate().skip(from).take((b.h / high) as usize + 2) {
            let q = Rect::new(b.x + z(6.0), b.y + i as i32 * high - self.list_top, b.w - z(12.0), high); let p = self.el(a, cv, u, q, if x.dir.is_some() { El::Dir(i) } else { El::Leaf(x.at) }); let hot = u.hot(a, p); let is = x.dir.is_none() && now == Some(x.at); if hot || is { cv.round(q.inset(0), 8.0 * k, if is { mix(t.bg, t.fg, 0.09) } else { t.hover }, 1.0, 4.0); }
            let left = q.x + z(8.0) + (x.deep as i32).min(8) * z(12.0); let cy = q.y as f32 + 13.0 * k; let mut right = q.x + q.w - z(8.0);
            if x.dir.is_some() { cv.icon(left as f32 + 6.0 * k, cy, icon(if x.shut { "caret-right" } else { "caret-down" }), 12.0 * k, t.dim, false); u.fit(cv, Rect::new(left + z(16.0), q.y, right - left - z(16.0), high), &x.name, REGULAR, 12.5, t.muted); continue; }
            let f = &self.files[x.at]; let c = if f.gone || f.clash { t.error } else if f.made { flow::success(t) } else { t.fg }; let (ic, ink) = flow::file_icon(&f.name, dark); cv.icon(left as f32 + 6.0 * k, cy, icon(ic), 13.0 * k, ink, false); right -= z(7.0); u.mono(cv, right, q.y, 26.0, f.letter(), 11.0, if f.gone || f.clash { t.error } else if f.made { flow::success(t) } else { flow::warning(t) }); u.fit(cv, Rect::new(left + z(18.0), q.y, right - z(6.0) - left - z(18.0), high), &x.name, REGULAR, 12.5, if f.staged { mix(c, t.muted, 0.4) } else { c });
        }
        cv.clip = was; u.bar(cv, b, self.list_top, self.list_tall); self.twigs = Some(twigs);
    }
    /// The head of a file: folded or not, what happened to it, its path, how much of it, and with the mouse on it what can be done.
    fn head(&mut self, a: &mut App, cv: &mut Canvas, u: &Ui, q: Rect, i: usize, own: bool, over: bool) {
        let (t, k, one) = (&u.t, u.k, u.one()); let z = |v: f32| u.z(v); let f = &self.files[i]; let (open, staged, rel, name) = (f.open, f.staged, f.rel(), f.name.len()); let acts = own && !f.clash; let p = self.el(a, cv, u, q, El::Head(i)); let hot = u.hot(a, p) || over; let g = if hot { mix(t.bg, t.fg, 0.05) } else { mix(t.bg, t.fg, 0.018) }; cv.fill(q, g); cv.fill(Rect { h: one, ..q }, t.line); if open { cv.fill(Rect { y: q.y + q.h - one, h: one, ..q }, mix(t.bg, t.fg, 0.06)); }
        let cy = q.y as f32 + HEAD / 2.0 * k; cv.icon(q.x as f32 + 17.0 * k, cy, icon(if open { "caret-down" } else { "caret-right" }), 13.0 * k, if hot { t.fg } else { t.muted }, false); let f = &self.files[i]; let (ic, c) = if f.clash { ("warning-circle", t.error) } else if f.gone { ("square-minus", t.error) } else if f.made { ("square-plus", flow::success(t)) } else { ("square-dot", mix(t.accent, t.fg, 0.1)) }; cv.icon(q.x as f32 + 37.0 * k, cy, icon(ic), 14.0 * k, c, false);
        let (add, del) = (f.add, f.del); let mut right = q.x + q.w - z(14.0); for (n, s, c) in [(del, "\u{2212}", t.error), (add, "+", flow::success(t))] { if n == 0 && add + del > 0 { continue; } let s = format!("{s}{n}"); let w = (s.chars().count() as f32 * 0.6 * 11.5 * k).ceil() as i32; u.mono(cv, right - w, q.y, HEAD, &s, 11.5, c); right -= w + z(8.0); }
        let mut l: Vec<(&str, El)> = vec![]; if hot { if acts { l.push((if staged { "minus" } else { "plus" }, El::Move(i, WHOLE))); if !staged { l.push(("arrow-u-up-left", El::Back(i, WHOLE))); } } l.push(("copy", El::Copy(i))); }
        for (ic, e) in l { let b = Rect::new(right - z(26.0), q.y + z(4.0), z(26.0), z(26.0)); if b.x < q.x + z(80.0) { break; } let p = Part::El(self.els.len() as u32); self.els.push(e); u.button(a, cv, b, ic, p, false); right -= z(28.0); }
        // The folder is quieter than the name, and goes first when there is no room.
        let x = q.x + z(52.0); let room = right - z(6.0) - x; if room <= 0 { return; } let dir = &rel[..rel.len() - name]; let nw = cv.width(&rel[rel.len() - name..], MEDIUM, 12.5 * k) + one; let dw = cv.width(dir, REGULAR, 12.5 * k); let mut at = x;
        if !dir.is_empty() && nw + z(30.0) < room { if dw + nw <= room { at += u.text(cv, x, q.y, HEAD, dir, REGULAR, 12.5, t.muted); } else { let c: Vec<char> = dir.chars().collect(); let mut n = 0; while n < c.len() && { let s: String = std::iter::once('…').chain(c[n..].iter().copied()).collect(); cv.width(&s, REGULAR, 12.5 * k) + nw > room } { n += 1; } let s: String = std::iter::once('…').chain(c[n..].iter().copied()).collect(); at += u.text(cv, x, q.y, HEAD, &s, REGULAR, 12.5, t.muted); } }
        u.fit(cv, Rect::new(at, q.y, (x + room - at).min(nw + 2), q.h), &rel[rel.len() - name..], MEDIUM, 12.5, t.fg);
    }
    /// The box a comment is written in, under its line.
    fn remark(&mut self, a: &mut App, cv: &mut Canvas, u: &Ui, q: Rect, j: usize) {
        let (t, k, one) = (&u.t, u.k, u.one()); let z = |v: f32| u.z(v); cv.fill(q, mix(t.bg, t.fg, 0.018)); cv.fill(Rect { w: z(4.0), ..q }, t.accent); let card = Rect::new(q.x + z(14.0), q.y + z(8.0), (q.w - z(28.0)).min(z(640.0)), q.h - z(16.0)); cv.round(card, 13.0 * k, mix(t.bg, t.fg, 0.05), 1.0, 4.0); let on = u.keys && self.on == Some(j); cv.frame(card, 13.0 * k, k, if on { mix(t.bg, t.accent, 0.7) } else { mix(t.bg, t.fg, 0.14) });
        let area = Rect::new(card.x + z(2.0), card.y + z(4.0), card.w - z(4.0), self.notes[j].room.h); self.notes[j].room = area; write(cv, u, &self.notes[j].edit, area, on, a.blink_on, "Leave a comment"); self.el(a, cv, u, area, El::Text(j)); let mut right = card.x + card.w - z(8.0); let by = card.y + card.h - z(34.0); let empty = self.notes[j].edit.text.trim().is_empty();
        let n = &self.notes[j]; let f = &self.files[n.file]; let num = |l: usize| { let e = &f.list[l]; if e.new > 0 { e.new } else { e.old } }; let (x, y) = (num(n.from), num(n.line)); if !f.guessed && y > 0 { let l = if x < y { format!("Lines {x} to {y}") } else { format!("Line {y}") }; u.text(cv, card.x + z(13.0), by, 26.0, &l, REGULAR, 11.5, t.dim); }
        for (l, e) in [("Add to message", El::Put(j)), ("Cancel", El::Cancel(j))] { let main = matches!(e, El::Put(_)); let p = Part::El(self.els.len() as u32); self.els.push(e); right = crate::review::word(a, cv, u, right, by, "", l, p, main, main && empty) - z(6.0); } let _ = one;
    }
}
const TREE: f32 = 230.0;
impl View for Diffs {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas, u: &Ui, r: Rect) {
        self.els.clear(); let (t, k, one) = (u.t.clone(), u.k, u.one()); let z = |v: f32| u.z(v); let was = cv.clip; let h = how(); let [split, nowrap, hide, notests, tree] = h; let n = self.files.len(); let whole = r; u.hit(a, cv, r, Part::Ground); self.bar(a, cv, u, Rect { h: z(40.0), ..r }, h);
        let r = if tree && n > 0 && whole.w > z(TREE + 300.0) { let q = Rect::new(r.x + r.w - z(TREE), r.y + z(40.0), z(TREE), r.h - z(40.0)); let y = self.top; let now = self.starts.partition_point(|s| s.0 <= y).checked_sub(1); self.leaves(a, cv, u, q, notests, now); Rect { w: r.w - q.w, ..r } } else { self.list = Rect::default(); r };
        cv.fill(Rect::new(whole.x, r.y + z(40.0) - one, whole.w, one), t.line); let mut low = z(40.0); let blink = a.blink_on;
        cv.fill(Rect::new(r.x, r.y + z(40.0) - one, r.w, one), t.line); let mut low = z(40.0); let blink = a.blink_on;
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
            } else if w.what == "base" && w.error.is_empty() && w.head && w.far && w.own > 0 && w.branch != w.base.strip_prefix("origin/").unwrap_or(&w.base) {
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
        let b = Rect { y: r.y + low, h: (r.h - low).max(0), ..r }; if let Some(w) = &self.work { if n == 0 { crate::review::note(cv, u, b, if !w.error.is_empty() { &w.error } else if !w.known { "Looking…" } else if w.scope == "git" { "Everything is committed" } else if w.scope == "commit" { "Nothing changed in this commit" } else { "This branch adds nothing yet" }); } } self.room = b; cv.clip = b.cut(&was); u.hit(a, cv, b, Part::Ground);
        let (head, high, sep) = (z(HEAD), z(20.0), z(24.0)); let step = 7.5 * k; let gut = (self.digits as f32 * step + 28.0 * k).round() as i32; self.gut = gut; let half = if split { b.w / 2 } else { b.w }; let cols = if nowrap { 0 } else { ((half - gut - z(16.0)) as f32 / step).max(8.0) as usize };
        // Where everything is.
        let note_h = |n: &Note| if n.find.is_some() { n.room.h + z(76.0) + one * 2 } else { n.room.h + z(58.0) }; let inner = b.w as f32 - 54.0 * k; for n in &mut self.notes { if n.find.is_some() { n.edit.lay(cv.fonts, inner, 13.0 * k); n.room.h = if n.edit.text.is_empty() { 0 } else { (n.edit.lines.len() as f32 * 20.0 * k) as i32 }; continue; } n.edit.lay(cv.fonts, inner.min(612.0 * k), 13.0 * k); n.room.h = z(54.0).max((n.edit.lines.len().max(1) as f32 * 20.0 * k) as i32 + z(14.0)); }
        let own = self.work.as_ref().is_some_and(|w| w.scope == "git"); let live = self.work.is_some(); let (sec, mut secs) = (z(32.0), vec![]); let mut starts = Vec::with_capacity(n); let (mut y, mut side, mut go, mut wide) = (0, None, None, 0); let (notes, target, seek) = (&self.notes, self.target, self.seek);
        for (i, f) in self.files.iter_mut().enumerate() {
            if notests && f.test { starts.push((y, y)); continue; } if own && side != Some(f.staged) { side = Some(f.staged); secs.push((y, f.staged)); y += sec; } let y0 = y; y += head;
            if f.open {
                let mut mark = live as usize; for (j, n) in notes.iter().enumerate().filter(|n| n.1.file == i) { mark = mark.wrapping_mul(31).wrapping_add(n.line * 7919 + note_h(n) as usize * 13 + j); } if let Some(t) = target.filter(|t| hide && t.0 == i) { mark = mark.wrapping_mul(31).wrapping_add(t.1); }
                f.live = live; f.lay(Fit { cols, split, hide, row: high, sep, mark }, &|l| target == Some((i, l)) || notes.iter().any(|n| (n.file, n.line) == (i, l)), &|b: &Band| notes.iter().filter(|n| n.file == i && b.has(n.line)).map(note_h).sum()); wide = wide.max(f.wide);
                if let Some(t) = target.filter(|t| seek && t.0 == i) { go = Some(match f.bands.iter().position(|b| b.has(t.1)) { Some(n) => y + f.tops[n] + high / 2 - b.h / 2, None => y0 }); } y += f.high().max(if f.bands.is_empty() && !f.list.is_empty() { sep } else { 0 });
            } else if let Some(t) = target.filter(|t| seek && t.0 == i) { let _ = t; go = Some(y0); }
            starts.push((y0, y));
        }
        self.tall = y + z(24.0); self.wide = if nowrap { (wide as f32 * step) as i32 + z(16.0) - (half - gut) } else { 0 }.max(0); self.side = self.side.min(self.wide); if let Some(g) = go { self.top = g; self.seek = false; } self.top = self.top.clamp(0, (self.tall - b.h).max(0)); let mouse = a.pointer(); let quiet = a.drag.is_some(); let m = (!quiet && b.has(mouse.0, mouse.1)).then_some(mouse);
        for (y, staged) in secs { let y = b.y + y - self.top; if y + sec < b.y || y > b.y + b.h { continue; } let n = self.files.iter().filter(|f| f.staged == staged).count(); let x = b.x + z(14.0); let w = u.text(cv, x, y, 32.0, if staged { "Staged" } else { "Not staged" }, MEDIUM, 12.0, t.muted); u.text(cv, x + w + z(7.0), y, 32.0, &n.to_string(), REGULAR, 11.5, t.dim);
            let l = if staged { "Unstage all" } else { "Stage all" }; let w = cv.width(l, MEDIUM, 12.0 * k); let q = Rect::new(b.x + b.w - w - z(24.0), y + z(5.0), w + z(16.0), z(22.0)); let p = self.el(a, cv, u, q, El::All(staged)); let hot = u.hot(a, p); if hot { cv.round(q, 8.0 * k, t.hover, 1.0, 4.0); } u.text(cv, q.x + z(8.0), q.y, 22.0, l, MEDIUM, 12.0, if hot { t.fg } else { t.muted }); }
        let old = std::mem::take(&mut self.seen); let fit = (cols, u.k.to_bits()); self.seen = if self.fit == fit { old } else { self.fit = fit; HashMap::new() }; let mut shown: HashSet<(usize, usize)> = HashSet::new();
        for i in 0..n {
            let (y0, end) = (b.y + starts[i].0 - self.top, b.y + starts[i].1 - self.top); if end <= b.y || y0 >= b.y + b.h || starts[i].0 == starts[i].1 { continue; } let f = &self.files[i];
            if f.open {
                let y1 = y0 + head; cv.clip = Rect { y: y1.max(b.y), h: (b.y + b.h - y1.max(b.y)).max(0), ..b }.cut(&was); if f.bands.is_empty() && !f.list.is_empty() { u.text(cv, b.x + gut + z(4.0), y1, 24.0, "Only whitespace changed", REGULAR, 11.5, t.dim); }
                let from = f.tops.partition_point(|t| *t <= b.y - y1).saturating_sub(1);
                for n in from..f_len(&self.files[i]) {
                    let f = &self.files[i]; let band = f.bands[n]; let y = y1 + f.tops[n]; if y >= b.y + b.h { break; } let tall = band.n as i32 * high; let (l, lb) = (if band.left() == NO { band.right() } else { band.left() }, band.right()); let e = f.list[l]; let op = if band.same { b' ' } else { e.op };
                    let num = |l: usize, new: bool| if l == NO { 0 } else { let e = &f.list[l]; if new { e.new } else { e.old } };
                    if op == b'@' { let h = f.tops[n + 1] - f.tops[n]; if h > 0 { self.skip(a, cv, u, Rect::new(b.x, y, b.w, h), i, l, gut); } continue; }
                    if op == b'\\' { self.cell(a, cv, u, Rect::new(b.x, y, b.w, tall), i, l, op, 0, gut, None); shown.insert((i, l)); }
                    else if split {
                        for (at, n, line, x, w) in [(band.left(), num(band.left(), false), b'-', b.x, half), (lb, num(lb, true), b'+', b.x + half, b.w - half)] { let q = Rect::new(x, y, w, tall); if at == NO { hatch(cv, q, k, &t); continue; } self.cell(a, cv, u, q, i, at, if band.same { b' ' } else { line }, n, gut, m); shown.insert((i, at)); }
                        cv.fill(Rect::new(b.x + half, y, one, tall), t.line);
                    } else { let at = if band.same { lb } else { l }; let v = num(at, op != b'-'); self.cell(a, cv, u, Rect::new(b.x, y, b.w, tall), i, at, op, v, gut, m); shown.insert((i, at)); }
                    let mut y = y + tall; for j in 0..self.notes.len() { if self.notes[j].file != i || !band.has(self.notes[j].line) { continue; } let h = note_h(&self.notes[j]); if y + h > b.y && y < b.y + b.h { let q = Rect::new(b.x, y, b.w, h); if let Some((level, title)) = self.notes[j].find.clone() { self.found(a, cv, u, q, j, level, &title); } else { self.remark(a, cv, u, q, j); } } y += h; }
                }
                let f = &self.files[i]; if f.gap(NO).is_some() && !f.bands.is_empty() { let y = y1 + f.tops[f.bands.len()]; if y < b.y + b.h { self.skip(a, cv, u, Rect::new(b.x, y, b.w, sep), i, NO, gut); } }
                // In or out, for the part the mouse is in.
                let f = &self.files[i]; if own && !f.new && !f.clash { if let Some((_, my)) = m.filter(|m| m.1 > y1) { for p in 0..f.sums.len() { let Some((x, to)) = f.span(p) else { continue }; let (from, till) = (y1 + f.tops[x], y1 + f.tops[to + 1]); if my < from || my >= till { continue; }
                    let l = if f.bands[x].left() == NO { f.bands[x].right() } else { f.bands[x].left() }; let l: Vec<(&str, El)> = if f.staged { vec![("minus", El::Move(i, l))] } else { vec![("plus", El::Move(i, l)), ("arrow-u-up-left", El::Back(i, l))] }; let w = z(26.0) * l.len() as i32 + z(4.0); let q = Rect::new(b.x + b.w - w - z(14.0), from.max(b.y + head) + z(2.0), w, z(28.0)); cv.pops.push(q.cut(&cv.clip)); cv.round(q, 9.0 * k, mix(t.bg, t.fg, 0.10), 1.0, 4.0); cv.frame(q, 9.0 * k, k, mix(t.bg, t.fg, 0.18));
                    for (n, (ic, e)) in l.into_iter().rev().enumerate() { let p = Part::El(self.els.len() as u32); self.els.push(e); let s = Rect::new(q.x + z(2.0) + n as i32 * z(26.0), q.y + z(2.0), z(26.0), z(24.0)); u.button(a, cv, s, ic, p, false); } break; } } }
                cv.clip = b.cut(&was);
            }
            // The head stays while its lines pass.
            let hy = if self.files[i].open { y0.max(b.y).min(end - head) } else { y0 }; let q = Rect::new(b.x, hy, b.w, head); let over = m.is_some_and(|m| q.has(m.0, m.1)); self.head(a, cv, u, q, i, own, over);
        }
        if n > 0 && y > 0 { cv.fill(Rect::new(b.x, b.y + y - self.top, b.w, one), t.line); }
        self.seen.retain(|k, _| shown.contains(k)); self.starts = starts; cv.clip = was; u.bar(cv, b, self.top, self.tall);
    }
    fn click(&mut self, a: &mut App, host: &str, i: u32, n: u8) {
        let e = self.els.get(i as usize).copied(); if !matches!(e, Some(El::Msg)) { if let Some(w) = &mut self.work { w.on = false; } } if !matches!(e, Some(El::Seek)) { if let Some(k) = &mut self.look { k.on = false; } }
        match e {
            Some(El::Scope) => { let id = self.chat.clone(); a.scope_menu(host, &id, &self.key); } Some(El::Again) => self.again(),
            Some(El::Base) => { let id = self.chat.clone(); let now = self.work.as_ref().map_or(String::new(), |w| w.base.clone()); a.base_menu(host, &id, &self.cwd, &now); }
            Some(El::How(i)) => { how_flip(i); self.changed(); } Some(El::Menu) => { let h = how(); let act = |s: String| crate::app::Act::Beside(host.into(), s); let mut l: Vec<Item> = HOW.iter().enumerate().map(|(i, x)| Item { check: Some(h[i]), ..Item::new(0, x.1, act(format!("how|{i}"))) }).collect(); l.push(Item { sep: true, keys: "Ctrl+F".into(), ..Item::new(icon("magnifying-glass"), "Find in changes", act("find|".into())) }); if self.can_review() { l.push(Item::new(icon("list-checks"), "Review with the agent", act("review|".into()))); } let at = a.pointer(); a.open_items(Menu::new(at, l)); }
            Some(El::More(i, l, way)) => self.more(a, host, i, l, way), Some(El::Copy(i)) => { set_clip(self.files[i].rel(), false); a.say("Copied the path"); }
            Some(El::Dir(i)) => { if let Some(d) = self.twigs.as_ref().and_then(|t| t.get(i)).and_then(|t| t.dir.clone()) { if !self.shut.remove(&d) { self.shut.insert(d); } self.twigs = None; } } Some(El::Leaf(i)) => { self.files[i].open = true; self.target = Some((i, NO)); self.seek = true; }
            Some(El::Line(f, l)) => { self.on = None; let r = self.room; let half = if how()[0] { r.w / 2 } else { r.w }; if (a.pointer().0 - r.x) % half.max(1) < self.gut { let from = if a.mods.shift_key() { self.pick.filter(|p| p.0 == f).map_or(l, |p| p.1) } else { l }; self.pick = Some((f, from, l)); a.drag = Some(Drag::Beside(host.into(), 5, 0)); } else { self.pick = None; } }
            Some(El::Seek) => { self.on = None; let at = self.look_at(a); let shift = a.mods.shift_key(); if let Some(k) = &mut self.look { k.on = true; k.q.point(at, n, shift); } a.caret(); if n < 2 { a.drag = Some(Drag::Beside(host.into(), 5, 0)); } } Some(El::Up) => self.search(Some(-1)), Some(El::Down) => self.search(Some(1)), Some(El::Shut) => self.unlook(),
            Some(El::Msg) => { self.on = None; let at = self.msg_at(a); let shift = a.mods.shift_key(); if let Some(w) = &mut self.work { w.on = true; w.msg.point(at, n, shift); } a.caret(); if n < 2 { a.drag = Some(Drag::Beside(host.into(), 5, 0)); } }
            Some(El::Write) => if let Some(w) = self.work.as_mut().filter(|w| !w.writing) { w.writing = true; a.work_write(host, &format!("d:{}", self.key), &self.cwd, &self.chat); }, Some(El::Draft) => if let Some(w) = &mut self.work { w.draft = !w.draft; },
            Some(El::See) => if let Some(v) = a.pr_of(&self.cwd).map(|p| format!("pull:{}|{}", p.v["number"], st(&p.v, "url"))) { a.act(crate::app::Act::Chat(self.chat.clone(), v), true); },
            Some(El::Review) => self.review(a, host), Some(El::Halt) => { if let Some(w) = &mut self.work { w.review = None; } let n = format!("{host}|d:{}", self.key); std::thread::spawn(move || { let _ = crate::chat::api("git:review-stop", &[json!(n)]); }); }
            Some(El::Next) => { let mut l: Vec<(usize, usize)> = self.notes.iter().filter(|n| n.find.is_some()).map(|n| (n.file, n.line)).collect(); l.sort(); if let Some(t) = l.iter().find(|x| self.target.is_some_and(|t| **x > t)).or(l.first()).copied() { self.files[t.0].open = true; self.target = Some(t); self.seek = true; } }
            Some(El::Mend) => self.mend(a, None), Some(El::Wipe) => { self.notes.retain(|n| n.find.is_none()); self.on = None; } Some(El::Fix(j)) => self.mend(a, Some(j)),
            Some(El::Commit | El::New) => self.commit(a, host), Some(El::Push) => { if let Some(w) = &mut self.work { w.busy = true; } self.git(a, host, json!({ "do": "push" })); } Some(El::All(s)) => self.git(a, host, json!({ "do": if s { "unstage-all" } else { "stage-all" } })),
            Some(El::Move(f, l)) => self.does(a, host, f, l, false), Some(El::Back(f, l)) => self.does(a, host, f, l, true),
            Some(El::Fold) => { let any = self.files.iter().any(|f| f.open); for f in &mut self.files { f.open = !any; } self.top = 0; } Some(El::Head(i)) => { let f = &mut self.files[i]; f.open = !f.open; if !f.open { if let Some(s) = self.starts.get(i) { self.top = self.top.min(s.0); } } }
            Some(El::Add(f, l)) => { let (x, y) = self.pick.take().filter(|p| p.0 == f && (p.1.min(p.2)..=p.1.max(p.2)).contains(&l)).map_or((l, l), |p| (p.1.min(p.2), p.1.max(p.2))); self.on = Some(match self.notes.iter().position(|n| (n.file, n.line) == (f, y) && n.find.is_none()) { Some(i) => i, None => { self.notes.push(Note { file: f, from: x, line: y, edit: Edit::default(), room: Rect::default(), find: None }); self.notes.len() - 1 } }); a.caret(); }
            Some(El::Text(j)) => { self.on = Some(j); let at = self.caret_at(a, j); let shift = a.mods.shift_key(); self.notes[j].edit.point(at, n, shift); a.caret(); if n < 2 { a.drag = Some(Drag::Beside(host.into(), 5, 0)); } }
            Some(El::Cancel(j)) => self.drop_note(j), Some(El::Put(j)) => self.put(a, j), _ => (self.on, self.pick) = (None, None)
        }
    }
    fn right(&mut self, a: &mut App, host: &str, i: u32) {
        let f = match self.els.get(i as usize) { Some(El::Head(f) | El::Line(f, _) | El::Add(f, _) | El::Move(f, _) | El::Back(f, _) | El::Copy(f) | El::Leaf(f)) => *f, _ => return }; let line = if let Some(El::Line(_, l)) = self.els.get(i as usize) { let e = &self.files[f].list[*l]; if self.files[f].guessed { 0 } else { e.new.max(if e.new == 0 { e.old } else { 0 }) } } else { 0 }; let p = &self.files[f].path; let abs = if p.starts_with(['/', '\\']) || p.as_bytes().get(1) == Some(&b':') { p.clone() } else { format!("{}/{p}", self.cwd.trim_end_matches(['/', '\\'])) };
        let it = |ic: &str, l: &'static str, s: String| Item::new(icon(ic), l, crate::app::Act::Beside(host.into(), s)); let mut l = vec![it("file-text", "Open file", format!("goto|{line}|{abs}")), Item { logo: Some(("@vscode".into(), 0x0078d4)), ..it("code", "Open in VS Code", format!("code|{abs}")) }, it("folder-open", "Show in folder", format!("reveal|{abs}")), Item { sep: true, ..it("copy", "Copy path", format!("copy|{abs}")) }]; if let Some(El::Line(f, n)) = self.els.get(i as usize) { l.push(it("copy", "Copy line", format!("copy|{}", self.files[*f].str(*n)))); } if self.work.as_ref().is_some_and(|w| w.scope == "git") && !self.files[f].clash { let x = &self.files[f]; let n = l.len(); let git = |d: &str| format!("git|{}", json!({ "do": d, "path": x.path })); if x.staged { l.push(it("minus", "Unstage file", git("unstage"))); } else { l.push(it("plus", "Stage file", git("stage"))); l.push(it("arrow-u-up-left", if x.new { "Delete file" } else { "Take back changes" }, format!("back|{f}"))); } l[n].sep = true; }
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
        if m.control_key() && matches!(&e.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("c")) { if let Some((f, a, b)) = self.pick { let f = &self.files[f]; let t: Vec<&str> = (a.min(b)..=a.max(b)).filter(|l| !matches!(f.list[*l].op, b'@' | b'\\')).map(|l| f.str(l)).collect(); set_clip(t.join("\n"), false); return true; } } if matches!(&e.logical_key, Key::Named(NamedKey::Escape)) && self.pick.take().is_some() { return true; }
        let (row, page) = (a.z(20.0) * 2, self.room.h - a.z(40.0)); let by = match &e.logical_key { Key::Named(k) => match k { NamedKey::ArrowDown => row, NamedKey::ArrowUp => -row, NamedKey::PageDown | NamedKey::Space => page, NamedKey::PageUp => -page, NamedKey::Home => -self.tall, NamedKey::End => self.tall, _ => return false }, _ => return false }; self.wheel(a, 0, by); true
    }
    fn text(&mut self, _a: &mut App, t: &str) { if let Some(k) = self.look.as_mut().filter(|k| k.on) { k.q.put(&t.replace(['\n', '\r'], " ")); self.search(Some(0)); } else if let Some(n) = self.on.and_then(|j| self.notes.get_mut(j)) { n.edit.put(t); } else if let Some(w) = self.work.as_mut().filter(|w| w.on) { w.msg.put(t); } }
    fn wheel(&mut self, a: &mut App, x: i32, y: i32) {
        let (px, py) = a.pointer(); if self.list.has(px, py) { self.list_top = (self.list_top + y).clamp(0, (self.list_tall - self.list.h).max(0)); return; }
        if x != 0 { self.side = (self.side + x).clamp(0, self.wide); } self.top = (self.top + y).clamp(0, (self.tall - self.room.h).max(0));
    }
    fn drag(&mut self, a: &mut App) { if self.look.as_ref().is_some_and(|k| k.on) { let at = self.look_at(a); self.look.as_mut().unwrap().q.point(at, 1, true); } else if let Some(j) = self.on.filter(|j| *j < self.notes.len()) { let at = self.caret_at(a, j); self.notes[j].edit.point(at, 1, true); } else if self.work.as_ref().is_some_and(|w| w.on) { let at = self.msg_at(a); self.work.as_mut().unwrap().msg.point(at, 1, true); }
        else if let Some(p) = self.pick { let (_, y) = a.pointer(); let r = self.room; if y < r.y + a.z(24.0) { self.top = (self.top - a.z(12.0)).max(0); } else if y > r.y + r.h - a.z(24.0) { self.top = (self.top + a.z(12.0)).min((self.tall - r.h).max(0)); } let Some(s) = self.starts.get(p.0) else { return }; let f = &self.files[p.0]; let at = y - r.y + self.top - s.0 - a.z(HEAD); let n = f.tops.partition_point(|t| *t <= at).saturating_sub(1).min(f.bands.len().saturating_sub(1)); let Some(b) = f.bands.get(n) else { return }; let l = if b.right() == NO { b.left() } else { b.right() }; if b.n > 0 { self.pick = Some((p.0, p.1, l)); } } }
    fn did(&mut self, a: &mut App, host: &str, what: &str, v: &str, _said: Option<&str>) { if what == "find" { return self.find(a); } if what == "how" { if let Ok(i) = v.parse::<usize>() { if i < HOW.len() { how_flip(i); self.changed(); } } return; } if what == "review" { return self.review(a, host); } if what == "git" { if let Ok(v) = serde_json::from_str(v) { self.git(a, host, v); } return; } if what == "back" { if let Some(f) = v.parse().ok().filter(|f| *f < self.files.len()) { self.does(a, host, f, WHOLE, true); } return; } if what == "goto" { if let Some((n, p)) = v.split_once('|') { crate::tell(crate::Ev::Chat(host.into(), "beside", json!({ "page": "", "what": "open", "path": p, "line": n.parse::<u64>().unwrap_or(0) }))); let _ = a; } } }
    fn told(&mut self, a: &mut App, _host: &str, what: &str, v: &Value) {
        if what == "lines" { return self.grown(a, v); } let Some(w) = &mut self.work else { return }; match what { "work" => if w.take(v) { let l = v["files"].as_array().cloned().unwrap_or_default(); self.renew(&l); },
            "review" => { if w.review.take().is_none() || v["stopped"] == true { return; } let l = v["finds"].as_array(); match l { Some(l) if l.is_empty() => a.toast(crate::toasts::Toast::new(crate::toasts::Kind::Good, "The review found nothing wrong")), Some(l) => { self.finds(l); let n = self.notes.iter().filter(|n| n.find.is_some()).count(); if n < l.len() { let k = l.len() - n; a.say(&if k == 1 { "One finding is about a file that isn't here".into() } else { format!("{k} findings are about files that aren't here") }); } } None => a.toast(crate::toasts::Toast::new(crate::toasts::Kind::Bad, "No review").more(st(v, "error")).lasting(8000)) } }
            "wrote" => { w.writing = false; if let Some(t) = v["text"].as_str() { if w.msg.text.trim().is_empty() { w.msg.set(t); } else { w.msg.swap(0..w.msg.text.len(), t, t.len()); } w.on = true; self.on = None; a.caret(); } else { a.toast(crate::toasts::Toast::new(crate::toasts::Kind::Bad, "Nothing was written").more(st(v, "error")).lasting(8000)); } }
            _ => { w.busy = false; if (v["asked"]["do"] == "commit" || v["asked"]["do"] == "pull-new") && v["r"]["ok"] == true { w.msg.clear(); w.on = false; } self.again(); a.work_did(v); } }
    }
    fn tip(&self, i: u32) -> Option<String> { Some(match self.els.get(i as usize)? { El::Again => "Look again".into(), El::How(i) => match i { 0 => if how()[0] { "One column" } else { "Side by side" }, 1 => if how()[1] { "Break long lines" } else { "Don't break long lines" }, 2 => if how()[2] { "Show whitespace changes" } else { "Hide whitespace changes" }, 3 => if how()[3] { "Show test files" } else { "Hide test files" }, _ => if how()[4] { "Hide the list of files" } else { "List of files" } }.into(), El::Menu => "More".into(), El::Scope => "Which changes".into(), El::Base => "What it is compared with".into(), El::Copy(_) => "Copy path".into(), El::More(_, _, w) => match w { 0 => "Show them", 1 => "Show 20 more below", _ => "Show 20 more above" }.into(), El::Leaf(i) => self.files[*i].rel(), El::Up => "Previous (Shift+Enter)".into(), El::Down => "Next (Enter)".into(), El::Shut => "Close (Esc)".into(), El::Move(f, l) => format!("{} this {}", if self.files[*f].staged { "Unstage" } else { "Stage" }, if *l == WHOLE { "file" } else { "part" }), El::Back(f, l) => if *l == WHOLE && self.files[*f].new { "Delete this new file".into() } else { format!("Take back this {}", if *l == WHOLE { "file" } else { "part" }) }, El::Commit => "Commit (Ctrl+Enter)".into(), El::New => "Push the branch and open a pull request (Ctrl+Enter)".into(), El::Next => "Next finding".into(), El::Review => "Let the chat's agent review these changes".into(), El::Write => "The chat's agent writes it from the changes".into(), El::Fold => if self.files.iter().any(|f| f.open) { "Collapse all files" } else { "Expand all files" }.into(), El::Head(i) => self.files[*i].path.clone(), El::Add(..) => "Comment".into(), _ => return None }) }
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
    #[test] fn finds_words() {
        let mut d = Diffs::new("all", &[json!({ "path": "a", "patch": "@@ -1 +1 @@\n-two two\n+Two" }), json!({ "path": "b", "patch": "@@ -1 +1 @@\n+two" })], "", ""); for f in &mut d.files { f.open = false; } d.look = Some(Look { q: Edit::default(), l: vec![], at: 0, on: true, room: Rect::default(), opened: None }); d.look.as_mut().unwrap().q.set("TWO"); d.search(Some(0));
        assert_eq!((d.look.as_ref().unwrap().l.len(), d.target, d.files[0].open), (4, Some((0, 1)), true)); d.search(Some(-1)); assert_eq!((d.target, d.files[0].open, d.files[1].open), (Some((1, 1)), false, true));
    }
    #[test] fn stays() {
        let v = |n: &str| json!({ "path": "/w/a", "patch": format!("@@ -5,3 +5,3 @@\n x\n-old\n+{n}\n y") }); let mut d = Diffs::new("git", &[v("new")], "/w", ""); d.files[0].open = false; d.notes.push(Note { file: 0, from: 1, line: 3, edit: Edit::default(), room: Rect::default(), find: None });
        d.renew(&[json!({ "path": "/w/0", "patch": "+a" }), v("new")]); assert_eq!((d.notes[0].file, d.notes[0].line, d.files[1].open), (1, 3, false)); d.renew(&[v("other")]); assert!(d.notes.is_empty());
    }
}
