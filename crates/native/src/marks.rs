//! A terminal read with the keyboard: from prompt to prompt, a cursor of its own that marks and copies (the keys are vi's, as in tmux's copy mode), and what was copied before.
use crate::app::{Act, App};
use crate::font::MEDIUM;
use crate::paint::{Canvas, Rect};
use crate::term::{self, Screen};
use crate::theme::mix;
use alacritty_terminal::{grid::{Dimensions, Scroll}, index::{Column, Line, Point, Side}, selection::{Selection, SelectionType}, term::TermMode, vi_mode::ViMotion as V};
use std::sync::{atomic::Ordering::SeqCst, Mutex};
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

/// Stands in the first cell of a prompt's line, where an accent would.
pub const PROMPT: char = '\u{103001}'; const FAILED: char = '\u{103002}';
impl Screen {
    fn asks(&self, l: Line) -> bool { self.term.grid()[l][Column(0)].zerowidth().is_some_and(|z| z.contains(&PROMPT)) }
    /// Marks the line a prompt began on, once something is written there.
    pub fn mark_prompt(&mut self) {
        let Some(n) = self.asked else { return }; if self.mode().contains(TermMode::ALT_SCREEN) { return; } let l = Line((n - self.term.grid().history_size() as i64) as i32); let c = self.term.grid().cursor.point;
        if l < self.term.topmost_line() || l > self.term.bottommost_line() { self.asked = None; return; } if c.line == l && c.column.0 == 0 { return; }
        self.asked = None; if !self.asks(l) { self.term.grid_mut()[l][Column(0)].push_zerowidth(PROMPT); }
    }
    /// How the command at the last prompt ended.
    pub fn ended(&mut self, code: i32) { self.code = code; if code == 0 { return; } let mut l = self.term.grid().cursor.point.line; let top = self.term.topmost_line(); while l > top && !self.asks(l) { l -= 1i32; } if self.asks(l) && !self.failed(l) { self.term.grid_mut()[l][Column(0)].push_zerowidth(FAILED); } }
    pub fn failed(&self, l: Line) -> bool { self.term.grid()[l][Column(0)].zerowidth().is_some_and(|z| z.contains(&FAILED)) }
    fn prompts(&self) -> Vec<i32> { (self.term.topmost_line().0..=self.term.bottommost_line().0).filter(|l| self.asks(Line(*l))).collect() }
    /// Its end: before the next prompt, without the empty lines there.
    fn block_end(&self, l: &[i32], i: usize) -> i32 { let mut e = l.get(i + 1).map_or(self.term.bottommost_line().0, |n| n - 1); while e > l[i] && self.empty(e) { e -= 1; } e }
    fn empty(&self, l: i32) -> bool { self.letters(Line(l)).0.iter().all(|c| matches!(c, ' ' | '\0')) }
    fn take_lines(&mut self, a: i32, b: i32) { let mut s = Selection::new(SelectionType::Lines, Point::new(Line(a), Column(0)), Side::Left); s.update(Point::new(Line(b), self.term.last_column()), Side::Right); self.term.selection = Some(s); }
    /// The command before or after the one that is marked, or from the last one on: marked with its output, and in sight.
    pub fn to_prompt(&mut self, back: bool) -> bool {
        let l = self.prompts(); if l.is_empty() { return false; } let now = self.term.selection.as_ref().and_then(|s| s.to_range(&self.term)).and_then(|r| l.iter().position(|p| *p == r.start.line.0));
        let i = match (now, back) { (Some(i), true) => i.saturating_sub(1), (Some(i), false) => i + 1, (None, true) => l.len().saturating_sub(2), (None, false) => l.len() }; if i + 1 >= l.len() && !back { self.term.selection = None; self.to_bottom(); return true; }
        self.take_lines(l[i], self.block_end(&l, i)); let off = self.term.grid().display_offset() as i32; let (top, low) = (-off, self.size.rows as i32 - 1 - off); let e = self.block_end(&l, i);
        if l[i] < top || e > low && l[i] > top { let to = -l[i]; self.term.scroll_display(Scroll::Delta(to - off)); } true
    }
    /// What the last command that is over had to say.
    pub fn last_output(&self) -> Option<String> {
        let l = self.prompts(); if l.len() < 2 { return None; } let i = l.len() - 2; let mut a = l[i]; let e = self.block_end(&l, i); while a < e && self.wraps(Line(a)) { a += 1; } a += 1; if a > e { return None; }
        Some(self.term.bounds_to_string(Point::new(Line(a), Column(0)), Point::new(Line(e), self.term.last_column())).replace(crate::graph::is_mark, "")).filter(|t| !t.trim().is_empty())
    }
    pub fn reads(&self) -> bool { self.mode().contains(TermMode::VI) }
    pub fn read_on(&mut self, on: bool) { if on != self.reads() { self.term.toggle_vi_mode(); if !on { self.term.selection = None; self.to_bottom(); } } }
    fn go(&mut self, m: V) { self.term.vi_motion(m); self.follow(); }
    fn follow(&mut self) { let p = self.term.vi_mode_cursor.point; if let Some(s) = &mut self.term.selection { s.update(p, Side::Right); s.include_all(); } }
    fn mark(&mut self, ty: SelectionType) { let p = self.term.vi_mode_cursor.point; match &mut self.term.selection { Some(s) if s.ty == ty => self.term.selection = None, Some(s) => s.ty = ty, None => { let mut s = Selection::new(ty, p, Side::Left); s.include_all(); self.term.selection = Some(s); } } }
    fn page(&mut self, n: i32) { let p = self.term.vi_mode_cursor.point; let to = (p.line.0 - n).clamp(self.term.topmost_line().0, self.term.bottommost_line().0); self.term.scroll_display(Scroll::Delta(n)); self.term.vi_goto_point(Point::new(Line(to), p.column)); self.follow(); }
    /// A match that is marked: the cursor goes there.
    fn to_match(&mut self) { if let Some(r) = self.term.selection.as_ref().and_then(|s| s.to_range(&self.term)) { self.term.selection = None; self.term.vi_goto_point(r.start); } }
    /// A key in copy mode. Yes and no: whether it goes on. The text: what was copied.
    pub fn read_key(&mut self, k: &Key, m: ModifiersState, sought: &str) -> (bool, Option<String>) {
        let rows = self.size.rows as i32; let ctrl = m.control_key();
        let c = match k { Key::Character(c) => c.chars().next().unwrap_or(' '), Key::Named(NamedKey::Space) => ' ', Key::Named(n) => match n {
            NamedKey::ArrowLeft => 'h', NamedKey::ArrowDown => 'j', NamedKey::ArrowUp => 'k', NamedKey::ArrowRight => 'l', NamedKey::Home => '0', NamedKey::End => '$', NamedKey::Enter => 'y', NamedKey::PageUp => { self.page(rows - 1); return (true, None); } NamedKey::PageDown => { self.page(1 - rows); return (true, None); }
            NamedKey::Escape => { return (self.term.selection.take().is_some(), None); } _ => return (true, None) }, _ => return (true, None) };
        match (ctrl, c) {
            (true, 'u') => self.page(rows / 2), (true, 'd') => self.page(-(rows / 2)), (true, 'b') => self.page(rows - 1), (true, 'f') => self.page(1 - rows), (true, 'v') => self.mark(SelectionType::Block), (true, 'c') => return (false, None), (true, _) => {}
            (_, 'h') => self.go(V::Left), (_, 'j') => self.go(V::Down), (_, 'k') => self.go(V::Up), (_, 'l') => self.go(V::Right), (_, '0') => self.go(V::First), (_, '$') => self.go(V::Last), (_, '^') => self.go(V::FirstOccupied),
            (_, 'H') => self.go(V::High), (_, 'M') => self.go(V::Middle), (_, 'L') => self.go(V::Low), (_, 'w') => self.go(V::SemanticRight), (_, 'b') => self.go(V::SemanticLeft), (_, 'e') => self.go(V::SemanticRightEnd), (_, 'W') => self.go(V::WordRight), (_, 'B') => self.go(V::WordLeft), (_, 'E') => self.go(V::WordRightEnd),
            (_, '%') => self.go(V::Bracket), (_, '{') => self.go(V::ParagraphUp), (_, '}') => self.go(V::ParagraphDown), (_, 'g') => { self.term.vi_goto_point(Point::new(self.term.topmost_line(), Column(0))); self.follow(); } (_, 'G') => { self.term.vi_goto_point(Point::new(self.term.bottommost_line(), Column(0))); self.follow(); }
            (_, '[' | ']') => { let at = self.term.vi_mode_cursor.point.line.0; let l = self.prompts(); if let Some(p) = if c == '[' { l.iter().rev().find(|p| **p < at) } else { l.iter().find(|p| **p > at) } { self.term.vi_goto_point(Point::new(Line(*p), Column(0))); self.follow(); } }
            (_, 'v' | ' ') => self.mark(SelectionType::Simple), (_, 'V') => self.mark(SelectionType::Lines), (_, 'n' | 'N') if !sought.is_empty() => { let p = self.term.vi_mode_cursor.point; let mut s = Selection::new(SelectionType::Simple, p, Side::Left); s.include_all(); self.term.selection = Some(s); if self.find(sought, c == 'n') { self.to_match(); } else { self.term.selection = None; } }
            (_, 'y') => return (false, self.copy_clean()), (_, 'q' | 'i') => return (false, None), _ => {}
        } (true, None)
    }
}

/// What was copied here, the newest last. Only in memory.
static CLIPS: Mutex<Vec<String>> = Mutex::new(vec![]);
const CLIPS_KEPT: usize = 30;
pub fn copied(t: &str) { if t.trim().is_empty() || t.len() > 1 << 20 { return; } let mut l = CLIPS.lock().unwrap(); l.retain(|x| x != t); l.push(t.into()); if l.len() > CLIPS_KEPT { l.remove(0); } }
pub fn clips() -> Vec<String> { CLIPS.lock().unwrap().iter().rev().cloned().collect() }
pub fn unclip(i: usize) { let mut l = CLIPS.lock().unwrap(); if i < l.len() { let n = l.len() - 1 - i; l.remove(n); } }

impl App {
    pub fn to_prompt(&mut self, back: bool) -> bool {
        if let Some(id) = self.chat_active() { self.to_mine(&id, back); return true; } let Some((_, v)) = self.active_tv() else { return false }; let ok = { let mut s = v.screen.lock(); if s.mode().contains(TermMode::ALT_SCREEN) { return false; } s.to_prompt(back) }; if !ok { self.toast(crate::toasts::Toast::new(crate::toasts::Kind::Plain, "No prompt was seen in this terminal yet").named("prompt")); } v.news.store(true, SeqCst); self.all = true; true
    }
    pub fn read_mode(&mut self) -> bool { let Some((_, v)) = self.active_tv() else { return false }; let on = { let mut s = v.screen.lock(); let on = !s.reads(); s.read_on(on); on }; v.news.store(true, SeqCst); self.all = true; if on && tv_core::store::get("terminalvibe.copy-mode").is_none() { tv_core::store::set("terminalvibe.copy-mode", Some("1")); self.say("Arrows or h j k l move, v marks, y copies, / finds, q leaves"); } true }
    /// A key while the terminal is read. No: it isn't.
    pub fn read_key(&mut self, e: &KeyEvent) -> bool {
        let Some((id, v)) = self.active_tv() else { return false }; if !v.screen.lock().reads() { return false; } if matches!(e.logical_key, Key::Named(NamedKey::Shift | NamedKey::Control | NamedKey::Alt | NamedKey::AltGraph | NamedKey::Super)) { return true; }
        self.all = true; v.news.store(true, SeqCst); if matches!(&e.logical_key, Key::Character(c) if c == "/" || c == "?") { self.act(Act::Find(id), false); return true; }
        let (on, t) = { let mut s = v.screen.lock(); let (on, t) = s.read_key(&e.logical_key, self.mods, &self.sought); if !on { s.read_on(false); } (on, t) }; let _ = on; if let Some(t) = t { crate::app::set_clip(t, false); self.say("Copied"); } true
    }
    /// The search field was left: `n` goes on with what it looked for.
    pub fn sought_is(&mut self, tab: &str, t: &str) { if let Some(v) = term::get(tab) { let mut s = v.screen.lock(); if s.reads() { s.to_match(); self.sought = t.into(); } } }
}
/// The note in the corner of a terminal that is read with the keyboard.
pub fn read_tag(cv: &mut Canvas, t: &crate::theme::Theme, k: f32, s: &Screen, area: Rect) -> Option<Rect> {
    if !s.reads() { return None; } let z = |v: f32| (v * k).round() as i32; let g = s.term.grid(); let l = format!("Copy mode  {}/{}", g.display_offset(), g.history_size()); let w = cv.width(&l, MEDIUM, 11.0 * k); let r = Rect::new(area.x + area.w - w - z(30.0), area.y + z(6.0), w + z(16.0), z(22.0));
    cv.fill(r, t.bg); cv.round(r, 7.0 * k, mix(t.surface, t.accent, 0.2), 1.0, 2.0); cv.text(r.x + z(8.0), r.y + z(15.0), &l, MEDIUM, 11.0 * k, t.fg); Some(r)
}

#[cfg(test)] mod tests {
    use super::*;
    fn screen(id: &str, t: &str) -> std::sync::Arc<term::Tv> { let v = term::open(id, term::Size { cols: 20, rows: 5 }, &term::Look { scrollback: 100, cursor: alacritty_terminal::vte::ansi::CursorShape::Block, blink: false }); v.say(id, t); term::forget(id); v }
    const A: &str = "\x1b]133;A\x07";
    #[test] fn from_prompt_to_prompt() {
        let v = screen("t-prompts", &format!("{A}$ ls\r\none\r\ntwo\r\n{A}$ seq 4\r\n1\r\n2\r\n3\r\n4\r\n\r\n{A}")); v.say("t-prompts", "$ "); let mut s = v.screen.lock(); assert_eq!(s.prompts().len(), 3); assert_eq!(s.last_output().unwrap().trim_end(), "1\n2\n3\n4");
        assert!(s.to_prompt(true)); assert_eq!(s.copy().unwrap(), "$ seq 4\n1\n2\n3\n4\n"); assert!(s.to_prompt(true)); assert_eq!(s.copy().unwrap(), "$ ls\none\ntwo\n"); assert_eq!(s.point(0, 0).line, s.term.selection.as_ref().unwrap().to_range(&s.term).unwrap().start.line);
        s.to_prompt(true); s.to_prompt(false); assert!(s.copy().unwrap().starts_with("$ seq")); s.to_prompt(false); assert!(s.term.selection.is_none() && s.term.grid().display_offset() == 0);
        // Another width breaks lines elsewhere: the marks go with them.
        let z = s.size; s.resize(term::Size { cols: 5, ..z }); assert_eq!(s.prompts().len(), 3); s.resize(z); assert_eq!(s.prompts().len(), 3);
    }
    #[test] fn failed_commands() {
        let v = screen("t-failed", &format!("{A}$ x\r\nno\r\n\x1b]133;D;127\x07{A}$ ls\r\none\r\n\x1b]133;D;0\x07{A}$ ")); let s = v.screen.lock(); let l = s.prompts(); assert_eq!(l.iter().map(|l| s.failed(Line(*l))).collect::<Vec<_>>(), [true, false, false]);
    }
    #[test] fn copies_with_keys() {
        let v = screen("t-read", "alpha beta\r\ngamma delta\r\n$ "); let mut s = v.screen.lock(); s.read_on(true); let mut k = |s: &mut Screen, t: &str| { let mut r = (true, None); for c in t.chars() { r = s.read_key(&Key::Character(c.to_string().into()), ModifiersState::empty(), "beta"); } r };
        assert_eq!(k(&mut s, "k0wvey"), (false, Some("delta".into()))); s.term.selection = None; assert_eq!(k(&mut s, "g0Vjy").1.unwrap(), "alpha beta\ngamma delta\n"); s.term.selection = None; k(&mut s, "Gn"); assert_eq!(k(&mut s, "vey").1.unwrap(), "beta");
        s.read_on(false); assert!(!s.reads() && s.term.selection.is_none());
    }
}
