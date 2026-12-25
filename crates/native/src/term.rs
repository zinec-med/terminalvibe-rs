//! A terminal's screen. Its program's output is read into it on the terminal's own thread; the window only paints.
use crate::paint::{Canvas, Rect};
use crate::theme::{mix, Rgb, Theme};
use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Direction, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionRange, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::search::RegexSearch;
use alacritty_terminal::term::{Config, Osc52, Term, TermDamage, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, CursorStyle, NamedColor, Processor, Rgb as VRgb};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Arc, LazyLock, Mutex, RwLock};
use tv_core::terms;

pub struct Said { id: String, title: Arc<Mutex<Option<String>>> }
static COLOURS: Mutex<Option<Theme>> = Mutex::new(None);
pub fn colours() -> Option<Theme> { COLOURS.lock().unwrap().clone() }
pub fn set_colours(t: &Theme) { *COLOURS.lock().unwrap() = Some(t.clone()); }
thread_local! { /** What it said before is read again: nobody waits for an answer to that. */ static MUTE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
impl EventListener for Said {
    fn send_event(&self, e: Event) {
        if MUTE.get() && !matches!(e, Event::Title(_)) { return; }
        match e {
            // It can show pictures too.
            Event::PtyWrite(t) => terms::write(&self.id, if t == "\x1b[?6c" { b"\x1b[?62;4;9;22c" } else { t.as_bytes() }),
            Event::Bell => { crate::alerts::ring(&self.id); crate::news(); }
            Event::Title(t) => *self.title.lock().unwrap() = Some(t),
            Event::ColorRequest(i, f) => if let Some(t) = &*COLOURS.lock().unwrap() {
                let c = match i { 0..=255 => t.index(i as u8), 257 => t.bg, 258 => t.cursor, _ => t.fg };
                terms::write(&self.id, f(VRgb { r: (c >> 16) as u8, g: (c >> 8) as u8, b: c as u8 }).as_bytes());
            },
            _ => {}
        }
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Size { pub cols: usize, pub rows: usize }
impl Dimensions for Size { fn total_lines(&self) -> usize { self.rows } fn screen_lines(&self) -> usize { self.rows } fn columns(&self) -> usize { self.cols } }

pub struct Screen { /** The number of the line where a prompt began that is not marked yet. */ pub asked: Option<i64>, /** When Enter was pressed at the prompt, and what the last command ended with. */ pub began: i64, pub code: i32, /** How the last command ended, and how long it took. */ pub ran: (i32, i64), pub term: Term<Said>, parser: Processor, pub size: Size, veil: std::cell::RefCell<crate::veil::Seen>,
    /// How large a cell is, in the window's own pixels; the pictures that are there, the oldest first; and whether the last one is new on the screen.
    pub cell: (f32, f32), pics: Vec<(u32, Arc<crate::graph::Pic>)>, last_pic: u32, /** Which of them have a name of their own: the picture, its name, its place's, and its layer. */ named: Vec<(u32, u32, u32, i32)>, /** Those that letters in the text hold. */ held: Vec<(u32, u32, Arc<crate::graph::Pic>)>, fresh: bool, /** The rows that show as marked, and the marks in them. */ lit: Option<(SelectionRange, i32)>,
    /// What was pasted here; and the cells that are underlined, as the mouse is over a link: a line's number, from and to.
    pub pasted: crate::refs::Pasted, pub marked: Vec<(i64, usize, usize)> }
pub struct Tv { pub screen: FairMutex<Screen>, /// The size its program knows, and when it was told: what it draws then is shown once it is done.
    pub told: std::sync::atomic::AtomicU32, pub quiet: std::sync::atomic::AtomicI64, pub news: AtomicBool, pub at: std::sync::atomic::AtomicI64, /** How far its program is, as `progress::At` packs it. */ pub prog: std::sync::atomic::AtomicU32, queue: Mutex<(bool, VecDeque<String>)>, graph: Mutex<crate::graph::Graph>, pub title: Arc<Mutex<Option<String>>>, /** The end of what came last: a mark can come in two pieces. */ tail: Mutex<String> }
static ALL: LazyLock<RwLock<HashMap<String, Arc<Tv>>>> = LazyLock::new(Default::default);
pub fn get(id: &str) -> Option<Arc<Tv>> { ALL.read().unwrap().get(id).cloned() }
/// The window may have changed its size while the program was starting: tell it the one it has now.
pub fn agree(id: &str) { if let Some(v) = get(id) { let n = v.told.load(SeqCst); if n != 0 { terms::resize(id, (n >> 16) as u16, n as u16); } } }
pub fn forget(id: &str) { ALL.write().unwrap().remove(id); }

pub struct Look { pub scrollback: usize, pub cursor: CursorShape, pub blink: bool }
pub fn open(id: &str, size: Size, look: &Look) -> Arc<Tv> {
    let title = Arc::new(Mutex::new(None));
    let c = Config { scrolling_history: look.scrollback, default_cursor_style: CursorStyle { shape: look.cursor, blinking: look.blink }, osc52: Osc52::Disabled, ..Default::default() };
    let t = Arc::new(Tv { told: Default::default(), tail: Default::default(), quiet: Default::default(), screen: FairMutex::new(Screen { asked: None, began: 0, code: 0, ran: (0, 0), term: Term::new(c, &size, Said { id: id.into(), title: title.clone() }), parser: Processor::new(), size, veil: Default::default(), cell: (8.0, 17.0), pics: vec![], last_pic: 0, named: vec![], held: vec![], fresh: false, lit: None, pasted: Default::default(), marked: vec![] }), news: AtomicBool::new(true), at: Default::default(), prog: Default::default(), queue: Default::default(), graph: Default::default(), title });
    ALL.write().unwrap().insert(id.into(), t.clone());
    t
}
/// Output of a terminal's program. A little (an echoed key) is read into its screen right here; a flood on a thread of
/// its own, so that taking it from the program and reading it overlap. `news` is called when the window has to look.
pub fn data(id: &str, text: String, news: fn()) {
    crate::alerts::heard(id, &text); let Some(t) = get(id) else { return };
    let mut q = t.queue.lock().unwrap();
    if !q.0 && text.len() < 8192 && t.graph.try_lock().is_ok_and(|g| !g.busy()) { drop(q); t.read(id, &text); if !t.news.swap(true, SeqCst) { news(); } return; }
    q.1.push_back(text);
    if q.0 { return; }
    q.0 = true;
    drop(q);
    let id = id.to_owned();
    std::thread::spawn(move || loop {
        let mut q = t.queue.lock().unwrap();
        let Some(text) = q.1.pop_front() else { q.0 = false; return };
        drop(q);
        t.read(&id, &text);
        if !t.news.swap(true, SeqCst) { news(); }
    });
}
/// What the shell says of the command before its prompt.
const ENDED: &str = "\x1b]133;D;";
const PROMPT: &str = "\x1b]133;A";
/// Whether the shell came to its prompt, and nothing gave the window a title after that.
fn at_prompt(t: &str) -> bool { t.rfind(PROMPT).is_some_and(|i| !["\x1b]0;", "\x1b]2;"].iter().any(|k| t[i..].contains(k))) }
#[test] fn prompts() { assert!(at_prompt("x\x1b]0;vim\x07\x1b]133;A\x07$ ") && !at_prompt("\x1b]133;A\x07\x1b]0;me@pc: ~/a\x07$ ") && !at_prompt("$ ls")); }
impl Tv {
    #[cfg(test)] pub fn reading(&self) -> bool { self.reads() }
    /// Whether some of what came isn't read yet.
    pub fn reads(&self) -> bool { self.queue.lock().unwrap().0 }
    /// Tell it what it said before.
    pub fn again(&self, id: &str, text: &str) { MUTE.set(true); self.say(id, text); MUTE.set(false); }
    /// What is on the screen now, line by line.
    pub fn rows(&self) -> Vec<String> { let s = self.screen.lock(); (0..s.size.rows as i32).map(|y| (0..s.size.cols).map(|x| s.term.grid()[Line(y)][Column(x)].c).collect::<String>().trim_end().to_owned()).collect() }
    /// Whether it is drawing itself again after its size changed: half of that would flicker.
    pub fn redraws(&self) -> bool { let q = self.quiet.load(Relaxed); if q == 0 { return false; } let now = crate::chat::now(); let at = self.at.load(Relaxed); if now - q > 150 || at >= q && now - at > 24 && !self.screen.lock().bare() || at < q && now - q > 40 { self.quiet.store(0, Relaxed); return false; } true }
    fn read(&self, id: &str, text: &str) {
        self.at.store(crate::chat::now(), Relaxed); let mut g = self.graph.lock().unwrap(); if g.plain(text) { drop(g); self.say(id, text); return terms::ack(id, tv_core::flow::utf16_len(text)); }
        use crate::graph::Bit;
        for b in g.split(text) {
            let (cell, area) = { let s = self.screen.lock(); (s.cell, (s.cell.0 * s.size.cols as f32, s.cell.1 * s.size.rows as f32)) }; let tell = |t: String| terms::write(id, t.as_bytes());
            match b {
                Bit::Text(t) => self.say(id, &t), Bit::Sixel(d) => if let Some(p) = crate::graph::sixel(&d, g.colours) { self.screen.lock().picture(p, g.scrolls); }, Bit::Iip(d) => if let Some(p) = crate::graph::iip(&d, cell, area) { self.screen.lock().picture(p, g.scrolls); },
                Bit::Kitty(d) => for x in g.kitty.take(&d, cell) { use crate::kitty::Do; match x { Do::Put(p) => self.screen.lock().put(p), Do::Gone(w) => self.screen.lock().gone(w), Do::Say(t) => if !MUTE.get() { tell(t) } } },
                Bit::Ask(p) => if let Some(t) = g.answer(&p, area) { tell(t); }, Bit::Cell => tell(format!("\x1b[6;{:.0};{:.0}t", cell.1, cell.0)), Bit::Area => tell(format!("\x1b[4;{:.0};{:.0}t", area.1, area.0)),
            }
        }
        terms::ack(id, tv_core::flow::utf16_len(text));
    }
    pub fn say(&self, id: &str, text: &str) {
        let mut left = text; while !left.is_empty() { let mut n = left.len().min(16 << 10); while !left.is_char_boundary(n) { n -= 1; } let part; (part, left) = left.split_at(n); let mut s = self.screen.lock(); let s = &mut *s; s.feed(part); crate::phone::heard(id, part); }
        // At its prompt a shell's tab is named after the folder it is in, whatever the last program or the shell called itself.
        let mut tail = self.tail.lock().unwrap(); let seen = tail.len(); tail.push_str(text); if at_prompt(&tail) && tail.rfind(PROMPT).is_some_and(|i| i + PROMPT.len() > seen) { if let Some(d) = terms::folder(id) { *self.title.lock().unwrap() = Some(d.display().to_string()); } }
        use crate::progress::{said, At}; if !MUTE.get() && tail.contains("\x1b]") { let was = At::unpack(self.prog.load(Relaxed)); if let Some(p) = said(&tail, seen, PROMPT, was) { self.prog.store(At::pack(p), Relaxed); } }
        let mut i = tail.len().saturating_sub(15); while !tail.is_char_boundary(i) { i += 1; } tail.drain(..i);
    }
}
/// A cell without the piece of a picture that is over it.
fn bare(x: &Cell) -> Cell { let mut n = Cell { c: x.c, fg: x.fg, bg: x.bg, flags: x.flags, extra: None }; n.set_hyperlink(x.hyperlink()); n }
/// Which picture a holder's color names.
fn holds(c: Color, high: i32) -> u32 { (high as u32) << 24 | match c { Color::Spec(c) => (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32, Color::Indexed(n) => n as u32, Color::Named(n) => n as u32 & 255 } }
impl Screen {
    fn cells(p: &crate::graph::Pic) -> (usize, usize) { let n = |a: f32, b: f32| ((a / b - 0.01).ceil() as usize).max(1); (n(p.show.0, p.cell.0), n(p.show.1, p.cell.1)) }
    /// One that has a name, over what is written there.
    fn put(&mut self, p: crate::kitty::Put) {
        use alacritty_terminal::vte::ansi::Handler;
        if self.parser.sync_bytes_count() > 0 { self.parser.stop_sync(&mut self.term); } let mut pic = p.pic; pic.cell = self.cell;
        if p.held { self.held.retain(|h| (h.0, h.1) != (p.id, p.place)); if self.held.len() > 255 { self.held.remove(0); } self.held.push((p.id, p.place, Arc::new(pic))); self.fresh = true; return; }
        // The same place again: it moves.
        if p.place != 0 { self.gone(crate::kitty::Gone::One(p.id, p.place)); } let (cols, rows) = Self::cells(&pic); let id = self.room_for(pic); self.named.retain(|n| n.0 != id); self.named.push((id, p.id, p.place, p.layer));
        let at = self.term.grid().cursor.point; let from = at.column.0; let end = (from + cols).min(self.size.cols);
        for r in 0..rows {
            let l = if p.stay { at.line + r } else { self.term.grid().cursor.point.line }; if l.0 >= self.size.rows as i32 { break; }
            for c in from..end { let mut x = bare(&self.term.grid()[l][Column(c)]); for m in crate::graph::mark(id, r as u32, (c - from) as u32) { x.push_zerowidth(m); } self.term.grid_mut()[l][Column(c)] = x; }
            if !p.stay && r + 1 < rows { self.term.linefeed(); }
        }
        if !p.stay { self.term.goto_col(end.min(self.size.cols - 1)); } self.fresh = true;
    }
    /// Those that go: their letters are seen again.
    fn gone(&mut self, g: crate::kitty::Gone) {
        use crate::kitty::Gone::*; let cur = self.term.grid().cursor.point; let one = |id: u32, place: u32, i: u32, p: u32| i == id && (place == 0 || p == place);
        match g { One(i, p) => self.held.retain(|h| !one(i, p, h.0, h.1)), Range(a, b) => self.held.retain(|h| h.0 < a || h.0 > b), _ => {} }
        let ids: Vec<u32> = match g {
            One(i, p) => self.named.iter().filter(|n| one(i, p, n.1, n.2)).map(|n| n.0).collect(), Range(a, b) => self.named.iter().filter(|n| (a..=b).contains(&n.1)).map(|n| n.0).collect(), Layer(z) => self.named.iter().filter(|n| n.3 == z).map(|n| n.0).collect(),
            _ => { let at = |y: i32, c: usize| match g { Cursor => (y, c) == (cur.line.0, cur.column.0), Cell(cx, cy, _) => (y + 1, c + 1) == (cy as i32, cx as usize), Column(x) => c + 1 == x as usize, Row(r) => y + 1 == r as i32, _ => true };
                let g_ = self.term.grid(); let mut l: Vec<u32> = (0..self.size.rows as i32).flat_map(|y| (0..self.size.cols).map(move |c| (y, c))).filter(|(y, c)| at(*y, *c)).filter_map(|(y, c)| crate::graph::marked(g_[Line(y)][alacritty_terminal::index::Column(c)].zerowidth()).map(|m| m.0)).collect(); l.sort(); l.dedup(); l.retain(|i| self.named.iter().any(|n| n.0 == *i && !matches!(g, Cell(_, _, Some(z)) if z != n.3))); l }
        };
        if ids.is_empty() { return; } let mut l = self.term.topmost_line(); let last = self.term.bottommost_line();
        while l <= last { for c in 0..self.size.cols { let x = &self.term.grid()[l][alacritty_terminal::index::Column(c)]; if x.extra.is_some() && crate::graph::marked(x.zerowidth()).is_some_and(|m| ids.contains(&m.0)) { let x = bare(x); self.term.grid_mut()[l][alacritty_terminal::index::Column(c)] = x; } } l += 1i32; }
        self.pics.retain(|p| !ids.contains(&p.0)); self.named.retain(|n| !ids.contains(&n.0)); self.fresh = true;
    }
    /// A picture where the cursor is: its cells are marked, and the cursor ends on its last line.
    fn picture(&mut self, mut p: crate::graph::Pic, scrolls: bool) {
        use alacritty_terminal::vte::ansi::Handler;
        if self.parser.sync_bytes_count() > 0 { self.parser.stop_sync(&mut self.term); }
        p.cell = self.cell; let (cols, rows) = Self::cells(&p); let id = self.room_for(p);
        let at = self.term.grid().cursor.point; let from = if scrolls { at.column.0 } else { 0 }; let bg = self.term.grid().cursor.template.bg;
        for r in 0..rows {
            let l = if scrolls { self.term.grid().cursor.point.line } else { Line(r as i32) };
            for c in 0..cols.min(self.size.cols - from) { let mut x = Cell { bg, ..Cell::default() }; for m in crate::graph::mark(id, r as u32, c as u32) { x.push_zerowidth(m); } self.term.grid_mut()[l][Column(from + c)] = x; }
            if scrolls { if r + 1 < rows { self.term.linefeed(); } } else if r + 1 >= self.size.rows { break; }
        }
        self.fresh = true;
    }
    /// Its number, once it is kept.
    fn room_for(&mut self, p: crate::graph::Pic) -> u32 {
        let id = self.last_pic + 1; self.last_pic = id % 0xfff;
        // At most 32 MB of them: the oldest go. And those no cell shows any more.
        let mut sum: usize = p.weight() + self.pics.iter().map(|p| p.1.weight()).sum::<usize>(); if sum > 4 << 20 && !self.pics.is_empty() { let g = self.term.grid(); let mut used = std::collections::HashSet::new(); let mut l = self.term.topmost_line(); while l <= self.term.bottommost_line() { for c in 0..self.size.cols { let x = &g[l][Column(c)]; if x.extra.is_some() { used.extend(crate::graph::marked(x.zerowidth()).map(|m| m.0)); } } l += 1i32; } self.pics.retain(|p| used.contains(&p.0) || { sum -= p.1.weight(); false }); }
        while sum > 32 << 20 && !self.pics.is_empty() { sum -= self.pics.remove(0).1.weight(); } self.pics.retain(|p| p.0 != id); self.pics.push((id, Arc::new(p))); let pics = &self.pics; self.named.retain(|n| n.0 != id && pics.iter().any(|p| p.0 == n.0)); id
    }
    /// Text for the screen. Where it says that a prompt begins, that line is remembered.
    fn feed(&mut self, mut t: &str) {
        while let Some(i) = t.find(PROMPT) { let (a, b) = t.split_at(i + PROMPT.len()); self.parser.advance(&mut self.term, a.as_bytes()); self.mark_prompt(); if let Some(c) = a.rfind(ENDED).and_then(|i| a[i + ENDED.len()..].split('\x07').next()?.parse().ok()) { self.ended(c); } if self.began != 0 { let took = crate::chat::now() - std::mem::take(&mut self.began); self.ran = (std::mem::take(&mut self.code), took); } self.asked = Some(self.nth(self.term.grid().cursor.point.line)); t = b; }
        self.parser.advance(&mut self.term, t.as_bytes()); if self.asked.is_some() { self.mark_prompt(); }
    }
    /// A program that never ended its synchronized update: show what there is.
    pub fn late(&mut self) -> bool {
        let Some(at) = self.parser.sync_timeout().sync_timeout() else { return false };
        if at <= std::time::Instant::now() { self.parser.stop_sync(&mut self.term); return false; }
        true
    }
    pub fn resize(&mut self, s: Size) { if s != self.size { self.size = s; self.term.resize(s); } }
    pub fn mode(&self) -> TermMode { *self.term.mode() }
    pub fn scroll(&mut self, n: i32) { self.term.scroll_display(Scroll::Delta(n)); }
    pub fn to_bottom(&mut self) -> bool { let was = self.term.grid().display_offset() != 0; if was { self.term.scroll_display(Scroll::Bottom); } was }
    pub fn point(&self, row: i32, col: i32) -> Point { Point::new(Line(row.clamp(0, self.size.rows as i32 - 1) - self.term.grid().display_offset() as i32), Column(col.clamp(0, self.size.cols as i32 - 1) as usize)) }
    pub fn select(&mut self, clicks: u8, p: Point, right: bool) {
        let ty = match clicks { 2 => SelectionType::Semantic, 3 => SelectionType::Lines, _ => SelectionType::Simple };
        let side = if right { Side::Right } else { Side::Left };
        let mut s = Selection::new(ty, p, side);
        if clicks > 1 { s.include_all(); }
        self.term.selection = Some(s);
    }
    pub fn extend(&mut self, p: Point, right: bool) { if let Some(s) = &mut self.term.selection { s.update(p, if right { Side::Right } else { Side::Left }); } }
    pub fn select_all(&mut self) {
        let (a, b) = (Point::new(self.term.topmost_line(), Column(0)), Point::new(self.term.bottommost_line(), self.term.last_column()));
        let mut s = Selection::new(SelectionType::Simple, a, Side::Left); s.update(b, Side::Right);
        self.term.selection = Some(s);
    }
    pub fn copy(&self) -> Option<String> { self.term.selection_to_string().map(|t| if t.contains(crate::graph::is_mark) { t.replace(crate::graph::is_mark, "") } else { t }).map(|t| if t.contains(crate::kitty::HOLDER) { crate::kitty::without(&t) } else { t }).filter(|t| !t.is_empty()) }
    /// A line's number, counted from the first that is kept.
    pub fn nth(&self, l: Line) -> i64 { self.term.grid().history_size() as i64 + l.0 as i64 }
    /// A line's letters and the cells they are in.
    pub fn wraps(&self, l: Line) -> bool { self.term.grid()[l][self.term.last_column()].flags.contains(Flags::WRAPLINE) }
    /// A line's letters and the cells they are in.
    pub fn letters(&self, l: Line) -> (Vec<char>, Vec<usize>) { let r = &self.term.grid()[l]; (0..self.size.cols).filter(|c| !r[Column(*c)].flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)).map(|c| (r[Column(c)].c, c)).unzip() }
    /// What is private on a line: the cells from and to, whether it is a name, whether the user has it shown.
    fn private(&self, l: Line) -> Vec<(usize, usize, bool, bool)> {
        let (t, cells) = self.letters(l); let m = crate::veil::marks(&t); if m.is_empty() { return vec![]; } let n = self.nth(l); let mut v = self.veil.borrow_mut();
        m.into_iter().filter_map(|(a, e, user)| {
            let (x, end) = (cells[a], cells.get(e).copied().unwrap_or(self.size.cols));
            // What the user types is theirs: a name in it stays as it is.
            if user { return (!v.typed.iter().any(|(y, at, before)| *y == n && x >= *at && t[..cells.iter().take_while(|c| **c < *at).count()].iter().copied().eq(before.chars()))).then_some((x, end, true, false)); }
            let what: String = t[a..e].iter().collect(); let mut shown = v.shown.iter().any(|s| s.0 == n && s.1 == x && s.2 == what);
            // Written again on another line: what was shown stays shown.
            if !shown { if let Some(i) = v.shown.iter().position(|s| s.2 == what && !self.holds(s)) { v.shown[i] = (n, x, what); shown = true; } } Some((x, end, false, shown))
        }).collect()
    }
    fn holds(&self, s: &(i64, usize, String)) -> bool { let l = Line((s.0 - self.term.grid().history_size() as i64) as i32); l >= self.term.topmost_line() && l <= self.term.bottommost_line() && { let (t, cells) = self.letters(l); cells.iter().position(|c| *c == s.1).is_some_and(|i| t[i..].iter().copied().take(s.2.chars().count()).eq(s.2.chars())) } }
    /// Keys go to the program: from the cursor on, the line is the user's.
    pub fn typing(&mut self, keys: &[u8]) {
        if self.began == 0 && keys.contains(&b'\r') { self.began = crate::chat::now(); }
        if !crate::veil::users() { return; } let p = self.term.grid().cursor.point; let n = self.nth(p.line); let mut v = self.veil.borrow_mut();
        if !v.going || v.typed.last().is_none_or(|t| t.0 != n) { let (t, cells) = self.letters(p.line); let before = t.iter().zip(&cells).filter(|c| *c.1 < p.column.0).map(|c| *c.0).collect(); if p.column.0 > 0 { v.typed.push((n, p.column.0, before)); } if v.typed.len() > 64 { v.typed.remove(0); } }
        v.going = !keys.iter().any(|k| matches!(k, b'\r' | b'\n'));
    }
    /// The address under a cell, when addresses are hidden: whether it is shown now.
    pub fn address(&self, p: Point) -> Option<bool> { if !crate::veil::emails() { return None; } self.private(p.line).into_iter().find(|m| !m.2 && (m.0..m.1).contains(&p.column.0)).map(|m| m.3) }
    pub fn reveal(&mut self, p: Point) { let Some(m) = self.private(p.line).into_iter().find(|m| !m.2 && (m.0..m.1).contains(&p.column.0)) else { return }; let n = self.nth(p.line); let (t, cells) = self.letters(p.line); let what: String = t.iter().zip(&cells).filter(|c| (m.0..m.1).contains(c.1)).map(|c| *c.0).collect(); let mut v = self.veil.borrow_mut(); if m.3 { v.shown.retain(|s| !(s.0 == n && s.1 == m.0)); } else { v.shown.push((n, m.0, what)); if v.shown.len() > 64 { v.shown.remove(0); } } }
    /// The selection as it may leave: a piece of something private is all hidden.
    pub fn copy_clean(&self) -> Option<String> {
        let t = self.copy()?; if !crate::veil::emails() && !crate::veil::users() { return Some(t); } let r = self.term.selection.as_ref()?.to_range(&self.term)?;
        for l in [r.start.line, r.end.line] { for m in self.private(l) { let a = if l == r.start.line { r.start.column.0 } else { 0 }; let e = if l == r.end.line { r.end.column.0 + 1 } else { self.size.cols }; if m.0 < e && a < m.1 && (m.0 < a || m.1 > e) { return Some(crate::veil::piece(&t, m.2)); } } }
        Some(crate::veil::clean(&t, true))
    }
    /// Find text, from the last match on, and select it.
    pub fn find(&mut self, what: &str, back: bool) -> bool {
        if what.is_empty() { self.term.selection = None; return true; }
        let quoted: String = what.chars().flat_map(|c| [Some('\\').filter(|_| c.is_ascii_punctuation()), Some(c)]).flatten().collect();
        let Ok(mut re) = RegexSearch::new(&format!("(?i){quoted}")) else { return false };
        let (from, dir, side) = match self.term.selection.as_ref().and_then(|s| s.to_range(&self.term)) {
            Some(r) => if back { (r.start, Direction::Left, Side::Right) } else { (r.end, Direction::Right, Side::Left) },
            None => (Point::new(self.term.bottommost_line(), self.term.last_column()), Direction::Left, Side::Right),
        };
        let from = if dir == Direction::Left { from.sub(&self.term, alacritty_terminal::index::Boundary::None, 1) } else { from.add(&self.term, alacritty_terminal::index::Boundary::None, 1) };
        let Some(m) = self.term.search_next(&mut re, from, dir, side, None) else { return false };
        let mut s = Selection::new(SelectionType::Simple, *m.start(), Side::Left); s.update(*m.end(), Side::Right);
        self.term.selection = Some(s);
        self.term.scroll_to_point(*m.start());
        true
    }
    /// The web address at a cell, and the cells it is in: a program's own link, or one in the text.
    pub fn link_at(&self, p: Point) -> Option<(String, Vec<(i64, usize, usize)>)> {
        let g = self.term.grid();
        let wrapped = |l: Line| l >= self.term.topmost_line() && l < self.term.bottommost_line() && self.wraps(l);
        let (mut a, mut b) = (p.line, p.line);
        while wrapped(a - 1i32) { a -= 1i32; }
        while wrapped(b) { b += 1i32; }
        let (mut t, mut at, mut l, mut cells) = (String::new(), 0, a, vec![]);
        while l <= b { let n = self.nth(l); for c in 0..self.size.cols { if l == p.line && c == p.column.0 { at = t.len(); } let x = &g[l][Column(c)]; if !x.flags.contains(Flags::WIDE_CHAR_SPACER) { cells.push((t.len(), n, c)); t.push(x.c); } } l += 1i32; }
        let put = |i: &mut dyn Iterator<Item = (i64, usize)>| { let mut o: Vec<(i64, usize, usize)> = vec![]; for (y, x) in i { match o.last_mut() { Some(c) if c.0 == y => c.2 = x + 1, _ => o.push((y, x, x + 1)) } } o };
        if let Some(h) = g[p].hyperlink() {
            let same = |c: &(usize, i64, usize)| g[Line((c.1 - g.history_size() as i64) as i32)][Column(c.2)].hyperlink().as_ref() == Some(&h); let i = cells.iter().position(|c| c.0 >= at).unwrap_or(0);
            let f = cells[..=i].iter().rposition(|c| !same(c)).map_or(0, |i| i + 1); let e = cells[i..].iter().position(|c| !same(c)).map_or(cells.len(), |k| i + k); return Some((h.uri().into(), put(&mut cells[f.min(i)..e.max(i + 1)].iter().map(|c| (c.1, c.2)))));
        }
        let end = |c: char| c.is_whitespace() || c.is_control() || "\"'<>`|{}".contains(c);
        let s = t[..at].rfind(end).map_or(0, |i| i + t[i..].chars().next().unwrap().len_utf8());
        let e = t[at..].find(end).map_or(t.len(), |i| at + i);
        let word = t.get(s..e)?;
        let from = ["https://", "http://"].iter().filter_map(|k| word.find(k)).min()?; let word = &word[from..]; let from = s + from;
        let mut word = word.trim_end_matches(['.', ',', ';', ':', '!', '?']);
        while word.ends_with(')') && word.matches(')').count() > word.matches('(').count() { word = &word[..word.len() - 1]; }
        if !(from..from + word.len()).contains(&at) { return None; }
        Some((word.into(), put(&mut cells.iter().filter(|c| (from..from + word.len()).contains(&c.0)).map(|c| (c.1, c.2)))))
    }
    /// Which rows of the screen have changed since they were painted.
    pub fn damage(&mut self, rows: &mut Vec<bool>) {
        rows.resize(self.size.rows, false);
        match self.term.damage() { TermDamage::Full => rows.fill(true), TermDamage::Partial(l) => for d in l { if let Some(r) = rows.get_mut(d.line) { *r = true; } } }
        // What is marked isn't text that changed: the rows that were marked, and those that are now.
        let off = self.term.grid().display_offset() as i32; let now = self.term.selection.as_ref().and_then(|l| l.to_range(&self.term)).map(|r| (r, off));
        if now != self.lit { for (r, off) in [self.lit, now].into_iter().flatten() { let last = rows.len() as i32 - 1; for y in (r.start.line.0 + off).max(0)..=(r.end.line.0 + off).min(last) { rows[y as usize] = true; } } self.lit = now; }
        if std::mem::take(&mut self.fresh) { rows.fill(true); } self.term.reset_damage();
    }
    pub fn cursor_blinks(&self) -> bool { self.term.cursor_style().blinking && self.mode().contains(TermMode::SHOW_CURSOR) }
    /// Nothing is on it: it was just cleared.
    pub fn bare(&self) -> bool { self.term.grid().display_iter().all(|c| c.c == ' ' || c.c == '\0') }
    pub fn cursor_row(&self) -> Option<usize> { let r = self.term.grid().cursor.point.line.0 + self.term.grid().display_offset() as i32; (r >= 0 && (r as usize) < self.size.rows).then_some(r as usize) }
}

/// How a terminal's letters are set.
#[derive(Clone, Copy)]
pub struct Type { pub size: f32, pub w: i32, pub h: i32, pub base: i32, pub px: i32 }
pub enum Caret { Full, Hollow, Hidden }

fn colour(c: Color, bold: bool, s: &Screen, t: &Theme) -> Rgb {
    let own = |i: usize| s.term.colors()[i].map(|c| (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32);
    match c {
        Color::Spec(c) => (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32,
        Color::Indexed(i) => { let i = if bold && i < 8 { i + 8 } else { i }; own(i as usize).unwrap_or_else(|| t.index(i)) }
        Color::Named(n) => match n as usize {
            i @ 0..16 => { let i = if bold && i < 8 { i + 8 } else { i }; own(i).unwrap_or(t.palette[i]) }
            i if n == NamedColor::Background => own(i).unwrap_or(t.bg),
            i if n == NamedColor::Cursor => own(i).unwrap_or(t.cursor),
            _ => own(NamedColor::Foreground as usize).unwrap_or(t.fg),
        },
    }
}
/// Paint rows of a terminal whose cells start at (x, y). `area` is the pane, up to its edges.
#[allow(clippy::too_many_arguments)]
pub fn paint(cv: &mut Canvas, s: &Screen, t: &Theme, ty: Type, area: Rect, x: i32, y: i32, rows: &dyn Fn(usize) -> bool, caret: Caret, back: Option<&crate::back::Back>) {
    let g = s.term.grid();
    let off = g.display_offset() as i32;
    let bg0 = colour(Color::Named(NamedColor::Background), false, s, t);
    let sel = s.term.selection.as_ref().and_then(|l| l.to_range(&s.term));
    let reads = s.reads(); let cur = if reads { s.term.vi_mode_cursor.point } else { g.cursor.point };
    let shape = if reads { CursorShape::Block } else if s.mode().contains(TermMode::SHOW_CURSOR) { s.term.cursor_style().shape } else { CursorShape::Hidden };
    let mut line: Vec<(Rgb, Rgb)> = Vec::with_capacity(s.size.cols);
    if crate::veil::users() { for r in (0..s.size.rows).filter(|r| rows(*r)) { if crate::veil::learn(&s.letters(Line(r as i32 - off)).0.into_iter().collect::<String>()) { crate::veil::NEWS.store(true, SeqCst); } } }
    for r in (0..s.size.rows).filter(|r| rows(*r)) {
        let (l, top) = (Line(r as i32 - off), y + r as i32 * ty.h);
        let strip = Rect::new(area.x, top, area.w, ty.h).cut(&area);
        match back { Some(b) => b.draw(cv, strip), None => cv.fill(strip, bg0) }
        if s.failed(l) { cv.round(Rect::new(area.x + 2 * ty.px, top + 2 * ty.px, 2 * ty.px, ty.h - 4 * ty.px).cut(&area), ty.px as f32, t.error, 1.0, 2.0); }
        let row = &g[l];
        let caret_at = (l == cur.line && !matches!(caret, Caret::Hidden)).then_some(cur.column.0);
        line.clear();
        for c in 0..s.size.cols {
            let cell: &Cell = &row[Column(c)];
            let f = cell.flags;
            let (mut fg, mut bg) = (colour(cell.fg, f.contains(Flags::BOLD), s, t), colour(cell.bg, false, s, t));
            if f.contains(Flags::INVERSE) { std::mem::swap(&mut fg, &mut bg); }
            if f.contains(Flags::DIM) { fg = mix(bg, fg, 0.5); }
            if sel.is_some_and(|k| k.contains(Point::new(l, Column(c)))) { bg = if f.contains(Flags::INVERSE) || bg != bg0 { mix(bg, t.selection, 0.5) } else { t.selection }; }
            if f.contains(Flags::HIDDEN) { fg = bg; }
            if caret_at == Some(c) && shape == CursorShape::Block && matches!(caret, Caret::Full) { (fg, bg) = (t.bg, colour(Color::Named(NamedColor::Cursor), false, s, t)); }
            line.push((fg, bg));
        }
        let mut c = 0;
        while c < line.len() {
            let (from, bg) = (c, line[c].1);
            while c < line.len() && line[c].1 == bg { c += 1; }
            if bg != bg0 { cv.fill(Rect::new(x + from as i32 * ty.w, top, (c - from) as i32 * ty.w, ty.h).cut(&area), bg); }
        }
        let n = s.nth(l); let marked = s.marked.iter().find(|m| m.0 == n);
        for (c, (fg, _)) in line.iter().enumerate() {
            let (cell, cx, f) = (&row[Column(c)], x + c as i32 * ty.w, row[Column(c)].flags);
            if f.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) { continue; }
            let w = if f.contains(Flags::WIDE_CHAR) { 2 * ty.w } else { ty.w };
            let here = Rect::new(cx, top, w, ty.h).cut(&area);
            if cell.c != ' ' && cell.c != '\t' && cell.c != crate::kitty::HOLDER && !drawn(cv, cell.c, Rect::new(cx, top, w, ty.h), here, *fg, ty.px) {
                cv.letter(cx, top + ty.base, cell.c, f.contains(Flags::BOLD), f.contains(Flags::ITALIC), ty.size, *fg, strip);
                for z in cell.zerowidth().into_iter().flatten().filter(|z| !matches!(**z, '\u{200d}' | '\u{fe00}'..='\u{fe0f}') && !crate::graph::is_mark(**z)) { cv.letter(cx, top + ty.base, *z, false, false, ty.size, *fg, strip); }
            }
            let bar = |cv: &mut Canvas, dy: i32, c: Rgb| cv.fill(Rect::new(cx, top + dy, w, ty.px).cut(&area), c);
            let under = cell.underline_color().map_or(*fg, |c| colour(c, false, s, t));
            let u = ty.base + ty.px;
            if f.contains(Flags::DOUBLE_UNDERLINE) { bar(cv, u - ty.px, under); bar(cv, u + ty.px, under); }
            else if f.contains(Flags::UNDERCURL) { for i in 0..w { let k = (cx + i - x) / ty.px % 4; let dy = [0, 1, 2, 1][k as usize] * ty.px; cv.fill(Rect::new(cx + i, top + u - ty.px + dy, 1, ty.px).cut(&area), under); } }
            else if f.intersects(Flags::DOTTED_UNDERLINE | Flags::DASHED_UNDERLINE) { let n = if f.contains(Flags::DOTTED_UNDERLINE) { 2 } else { 5 }; for i in (0..w).filter(|i| (cx + i - x) / ty.px % (n + n / 2) < n - n / 2) { cv.fill(Rect::new(cx + i, top + u, 1, ty.px).cut(&area), under); } }
            else if f.contains(Flags::UNDERLINE) || cell.hyperlink().is_some() || marked.is_some_and(|m| (m.1..m.2).contains(&c)) { bar(cv, u, under); }
            if f.contains(Flags::STRIKEOUT) { bar(cv, ty.base - (ty.size * 0.3) as i32, *fg); }
            if caret_at == Some(c) {
                let col = colour(Color::Named(NamedColor::Cursor), false, s, t);
                match (shape, &caret) {
                    (CursorShape::Hidden, _) | (CursorShape::Block, Caret::Full) | (_, Caret::Hidden) => {}
                    (_, Caret::Hollow) | (CursorShape::HollowBlock, _) => { let b = Rect::new(cx, top, w, ty.h); for e in [Rect { h: ty.px, ..b }, Rect { w: ty.px, ..b }, Rect { y: b.y + b.h - ty.px, h: ty.px, ..b }, Rect { x: b.x + b.w - ty.px, w: ty.px, ..b }] { cv.fill(e.cut(&area), col); } }
                    (CursorShape::Beam, _) => cv.fill(Rect::new(cx, top, ty.px, ty.h).cut(&area), col),
                    (CursorShape::Underline, _) => cv.fill(Rect::new(cx, top + ty.h - ty.px, w, ty.px).cut(&area), col),
                }
            }
        }
        if !s.pics.is_empty() { for c in 0..s.size.cols { let e = &row[Column(c)]; if e.extra.is_none() { continue; } let Some((id, pr, pc)) = crate::graph::marked(e.zerowidth()) else { continue }; let Some(p) = s.pics.iter().find(|p| p.0 == id) else { continue }; let (pw, _, px) = p.1.at(ty.w, ty.h); cv.tile(Rect::new(x + c as i32 * ty.w, top, ty.w, ty.h), &area, &px, pw, pc * ty.w, pr * ty.h); } }
        if !s.held.is_empty() { let mut left: Option<(usize, Color, (i32, i32, i32))> = None; for c in 0..s.size.cols {
            let e = &row[Column(c)]; if e.c != crate::kitty::HOLDER { continue; } let at = crate::kitty::held(e.zerowidth().unwrap_or(&[]), left.filter(|l| l.0 + 1 == c && l.1 == e.fg).map(|l| l.2)); left = Some((c, e.fg, at)); let id = holds(e.fg, at.2); let place = e.underline_color().map_or(0, |c| holds(c, 0));
            if let Some(p) = s.held.iter().rev().find(|h| h.0 == id && (place == 0 || h.1 == place)) { let (pw, ph, px) = p.2.at(ty.w, ty.h); if at.1 * ty.w < pw && at.0 * ty.h < ph { cv.tile(Rect::new(x + c as i32 * ty.w, top, ty.w, ty.h), &area, &px, pw, at.1 * ty.w, at.0 * ty.h); } }
        } }
        if crate::veil::on() { let was = cv.clip; cv.clip = strip.cut(&was); for m in s.private(l) { if !m.3 { let r = Rect::new(x + m.0 as i32 * ty.w, top, (m.1 - m.0) as i32 * ty.w, ty.h); for (i, c) in line.iter().enumerate().take(m.1).skip(m.0) { cv.fill(Rect { x: x + i as i32 * ty.w, w: ty.w, ..r }, c.1); } cv.hush(Rect { y: r.y + ty.px, h: r.h - 2 * ty.px, ..r }, ty.size, line.get(m.0).map_or(t.fg, |c| c.0), (true, true), r.x); } } cv.clip = was; }
    }
}

/// Weights of the arms of U+2500.. (up, right, down, left): 1 light, 2 heavy, 3 double.
const ARMS: &[u8] = b"0101020210102020010102021010202001010202101020200110021001200220001100120021002211001200210022001001100220012002\
1110121021101120212022101220222010111012201110212021201210222022\
0111011202110212012101220221022211011102120112022101210222012202\
1111111212111212211111212121211222111122122122121222212222212222\
01010202101020200303303003100130033000130031003313003100330010033001300313103130333010133031303303130131033313033101330313133131\
3333";
const LAST: &[u8] = b"000110000100001000022000020000200201102001022010";
/// Lines, blocks and arrows are drawn, not set: they have to meet across cells whatever the font.
fn drawn(cv: &mut Canvas, c: char, b: Rect, clip: Rect, fg: Rgb, px: i32) -> bool {
    let n = c as u32;
    let was = cv.clip;
    let (cx, cy) = (b.x + (b.w - px + 1) / 2, b.y + (b.h - px) / 2);
    let arms = |n: usize, t: &[u8]| std::array::from_fn::<u8, 4, _>(|i| t[n * 4 + i] - b'0');
    let part = |k: i32, of: i32| (k as f32 / 8.0 * of as f32).round() as i32;
    let a = match n {
        0x2500..=0x256c => arms(n as usize - 0x2500, ARMS),
        0x2574..=0x257f => arms(n as usize - 0x2574, LAST),
        0x256d..=0x2573 | 0x2580..=0x259f | 0xe0b0..=0xe0b3 => [0; 4],
        _ => return false,
    };
    cv.clip = clip.cut(&was);
    let (l, t, r, bt) = (b.x as f32, b.y as f32, (b.x + b.w) as f32, (b.y + b.h) as f32);
    let (mx, my, w) = (cx as f32 + px as f32 / 2.0, cy as f32 + px as f32 / 2.0, px as f32);
    match n {
        0x256d..=0x2570 => {
            let (right, down) = (n == 0x256d || n == 0x2570, n == 0x256d || n == 0x256e);
            let rad = (b.w.min(b.h) as f32 / 2.0).floor();
            let (ox, oy) = (if right { mx + rad } else { mx - rad }, if down { my + rad } else { my - rad });
            let q = |i: i32| { let a = i as f32 / 8.0 * std::f32::consts::FRAC_PI_2; (ox + if right { -rad } else { rad } * a.cos(), oy + if down { -rad } else { rad } * a.sin()) };
            for i in 0..8 { cv.stroke(q(i), q(i + 1), w, fg); }
            let (y0, y1) = if down { (oy, bt) } else { (t, oy) };
            cv.fill(Rect::new(cx, y0.round() as i32, px, (y1 - y0).round() as i32), fg);
            let (x0, x1) = if right { (ox, r) } else { (l, ox) };
            cv.fill(Rect::new(x0.round() as i32, cy, (x1 - x0).round() as i32, px), fg);
        }
        0x2571..=0x2573 => { if n != 0x2572 { cv.stroke((l, bt), (r, t), w, fg); } if n != 0x2571 { cv.stroke((l, t), (r, bt), w, fg); } }
        0x2580 => cv.fill(Rect { h: part(4, b.h), ..b }, fg),
        0x2581..=0x2588 => { let h = part(n as i32 - 0x2580, b.h); cv.fill(Rect { y: b.y + b.h - h, h, ..b }, fg) }
        0x2589..=0x258f => cv.fill(Rect { w: part(0x2590 - n as i32, b.w).max(1), ..b }, fg),
        0x2590 => { let h = part(4, b.w); cv.fill(Rect { x: b.x + h, w: b.w - h, ..b }, fg) }
        0x2591..=0x2593 => for y in 0..b.h / px { for x in 0..b.w / px {
            let one_in = |k: i32| y % 2 == 0 && x % k == y % 4 / 2 * (k / 2);
            if match n { 0x2591 => one_in(4), 0x2592 => one_in(2), _ => !one_in(2) } { cv.fill(Rect::new(b.x + x * px, b.y + y * px, px, px), fg); }
        } },
        0x2594 => cv.fill(Rect { h: part(1, b.h).max(1), ..b }, fg),
        0x2595 => { let w = part(1, b.w).max(1); cv.fill(Rect { x: b.x + b.w - w, w, ..b }, fg) }
        0x2596..=0x259f => {
            let q = [4u8, 8, 1, 13, 9, 7, 11, 2, 6, 14][n as usize - 0x2596]; // upper left, upper right, lower left, lower right
            let (hw, hh) = (part(4, b.w), part(4, b.h));
            for (i, k) in [Rect::new(b.x, b.y, hw, hh), Rect::new(b.x + hw, b.y, b.w - hw, hh), Rect::new(b.x, b.y + hh, hw, b.h - hh), Rect::new(b.x + hw, b.y + hh, b.w - hw, b.h - hh)].into_iter().enumerate() { if q >> i & 1 == 1 { cv.fill(k, fg); } }
        }
        0xe0b0 => cv.poly(&[(l, t), (r, (t + bt) / 2.0), (l, bt)], fg),
        0xe0b2 => cv.poly(&[(r, t), (l, (t + bt) / 2.0), (r, bt)], fg),
        0xe0b1 => { cv.stroke((l, t), (r, (t + bt) / 2.0), w, fg); cv.stroke((r, (t + bt) / 2.0), (l, bt), w, fg); }
        0xe0b3 => { cv.stroke((r, t), (l, (t + bt) / 2.0), w, fg); cv.stroke((l, (t + bt) / 2.0), (r, bt), w, fg); }
        _ => {
            let o = px; // how far a double line's two are from the middle
            for (i, k) in a.into_iter().enumerate().filter(|k| k.1 > 0) {
                let (vertical, forward) = (i % 2 == 0, i == 1 || i == 2);
                let (mid, across, end) = if vertical { (cy, cx, if forward { b.y + b.h } else { b.y }) } else { (cx, cy, if forward { b.x + b.w } else { b.x }) };
                let side = [a[if vertical { 3 } else { 0 }], a[if vertical { 1 } else { 2 }]]; // what leaves the middle to either side
                let mut line = |shift: i32, back: i32, t: i32| {
                    let (p, q) = if forward { (mid - back, end) } else { (end, mid + px + back) };
                    if q > p { cv.fill(if vertical { Rect::new(across + shift, p, t, q - p) } else { Rect::new(p, across + shift, q - p, t) }, fg); }
                };
                let reach = |s: [u8; 2]| if s.contains(&3) { o } else if s.contains(&2) { px } else { 0 };
                match k {
                    3 => for (j, s) in [(0, -o), (1, o)] { line(s, if side[j] == 3 { -o } else if side[1 - j] == 3 { o } else { reach(side) }, px); },
                    2 => line(-px, px, px * 3),
                    _ => line(0, reach(side), px),
                }
            }
        }
    }
    cv.clip = was;
    true
}
#[cfg(test)]
mod tests { #[test] fn tables() { assert_eq!(super::ARMS.len(), 4 * 0x6d); assert_eq!(super::LAST.len(), 4 * 12); } }

#[test] fn marks_show_on_every_line() {
    let v = open("t-marks", Size { cols: 20, rows: 6 }, &Look { scrollback: 100, cursor: CursorShape::Block, blink: false }); v.say("t-marks", "one\r\ntwo\r\nthree\r\nfour\r\n> "); let mut s = v.screen.lock();
    let mut rows = vec![]; let mut new = |s: &mut Screen| { rows.clear(); s.damage(&mut rows); (0..4).filter(|r| rows[*r]).collect::<Vec<_>>() }; new(&mut s); assert!(new(&mut s).is_empty());
    let (a, b) = (s.point(1, 0), s.point(2, 3)); s.select(1, a, false); s.extend(b, true); assert_eq!(new(&mut s), [1, 2]); assert_eq!(s.copy().as_deref(), Some("two\nthre")); assert!(new(&mut s).is_empty());
    let c = s.point(1, 2); s.extend(c, true); assert_eq!(new(&mut s), [1, 2], "the line it left is cleared"); s.term.selection = None; assert_eq!(new(&mut s), [1]); drop(s); forget("t-marks");
}
