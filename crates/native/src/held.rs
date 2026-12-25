//! Terminals that go on while the app is closed: what the app gives to their keeper when it closes, and takes back.
use crate::app::App;
use crate::panes::told;
use crate::term::{self, Size, Tv};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::{cell::Cell, TermMode};
use std::collections::HashSet;
use std::sync::{atomic::Ordering::SeqCst, Arc, Mutex};
use std::time::{Duration, Instant};
use tv_core::{keeper::{self, Kept}, terms};

/// Those on their way back: their size is still the one they had.
static BACK: Mutex<Option<HashSet<String>>> = Mutex::new(None);
pub fn returns(id: &str) -> bool { BACK.lock().unwrap().as_ref().is_some_and(|b| b.contains(id)) }

/// All a terminal shows and keeps, its cursor and its modes, as text that makes another one the same.
pub fn whole(v: &Tv) -> String {
    let title = v.title.lock().unwrap().clone(); let mut s = v.screen.lock(); let m = s.mode(); let shape = s.term.cursor_style(); let alt = m.contains(TermMode::ALT_SCREEN);
    let page = |s: &term::Screen| { let t = &s.term; let mut o = told(t, 1 << 20); let g = t.grid(); let w = g.columns(); let (mut l, mut blank) = (t.bottommost_line(), 0); let plain = Cell::default().bg;
        while l >= t.topmost_line() && (0..w).all(|c| { let x = &g[l][Column(c)]; matches!(x.c, ' ' | '\0' | '\t') && x.bg == plain }) { blank += 1; l -= 1; }
        // As many lines as there are, so that what is on top of the screen is on top again.
        if blank == 0 { if o.ends_with("\r\n") { o.truncate(o.len() - 2); } } else { for _ in 1..blank { o.push_str("\r\n"); } } let at = g.cursor.point; o + &format!("\x1b[{};{}H", at.line.0.max(0) + 1, at.column.0 + 1) };
    let mut o = if alt { let a = page(&s); s.term.swap_alt(); page(&s) + "\x1b[?1049h\x1b[H" + &a } else { page(&s) };
    for (f, n) in [(TermMode::BRACKETED_PASTE, 2004), (TermMode::APP_CURSOR, 1), (TermMode::FOCUS_IN_OUT, 1004), (TermMode::MOUSE_REPORT_CLICK, 1000), (TermMode::MOUSE_DRAG, 1002), (TermMode::MOUSE_MOTION, 1003), (TermMode::UTF8_MOUSE, 1005), (TermMode::SGR_MOUSE, 1006)] { if m.contains(f) { o += &format!("\x1b[?{n}h"); } }
    for (f, n) in [(TermMode::SHOW_CURSOR, 25), (TermMode::LINE_WRAP, 7), (TermMode::ALTERNATE_SCROLL, 1007)] { if !m.contains(f) { o += &format!("\x1b[?{n}l"); } } if m.contains(TermMode::APP_KEYPAD) { o += "\x1b="; }
    use alacritty_terminal::vte::ansi::CursorShape::*; let n = match shape.shape { Block => 2, Underline => 4, Beam => 6, _ => 0 }; if n > 0 { o += &format!("\x1b[{} q", n - shape.blinking as u8); } if let Some(t) = title { o += &format!("\x1b]2;{}\x07", t.replace(|c: char| c.is_control(), "")); } o
}
impl App {
    pub fn keeps_terms(&self) -> bool { crate::settings::value(self, "keepTerminals") == true && !self.end_all }
    /// The tabs whose terminals go on.
    pub fn keepable(&self) -> Vec<String> { self.model.ws.iter().flat_map(|w| w.tabs()).filter(|t| !t.web() && !self.is_chat(&t.id) && terms::pid(&t.id).is_some()).map(|t| t.id.clone()).collect() }
    /// The app closes, or another profile opens: they go to their keeper.
    pub fn give_terms(&self) {
        if !self.keeps_terms() { return; } let from = Instant::now();
        for id in self.keepable() {
            let Some(mut k) = terms::let_go(&id) else { continue }; let Some(v) = term::get(&id) else { continue }; while v.reads() && from.elapsed() < Duration::from_secs(4) { std::thread::sleep(Duration::from_millis(2)); }
            k.text = whole(&v).into_bytes(); if let Err(e) = keeper::give(&k) { eprintln!("[keep] {e}"); keeper::end(k.num("pid") as i32); }
        }
    }
    /// At the start, and when a profile opens: those of its tabs come back.
    pub fn take_terms(&mut self) {
        let l = keeper::list(); if l.is_empty() { if !self.keeps_terms() { keeper::tidy(); } return; }
        for x in l {
            let Some(id) = x["id"].as_str() else { continue }; if term::get(id).is_some() { continue; }
            if self.model.of_tab(id).is_none() { if !in_a_profile(id) { keeper::forget(id); } continue; }
            let Some(k) = keeper::take(id) else { continue }; self.come_back(id, k);
        }
    }
    fn come_back(&mut self, id: &str, mut k: Kept) {
        let size = Size { cols: k.num("cols").clamp(2, 1000) as usize, rows: k.num("rows").clamp(1, 1000) as usize }; let text = String::from_utf8_lossy(&k.text).into_owned();
        if let Err(e) = terms::take_back(&mut k) {
            // It ended meanwhile: what it said is there, and a new shell starts under it.
            if e != "It has ended" { eprintln!("[keep] {id}: {e}"); } crate::app::AGAIN.lock().unwrap().insert(id.into(), lines(&text) + "\x1b[0m\r\n\x1b[2m[Ended while the app was closed]\x1b[0m\r\n"); return;
        }
        let v = term::open(id, size, &self.look); BACK.lock().unwrap().get_or_insert_default().insert(id.into()); let id = id.to_owned();
        std::thread::spawn(move || { v.again(&id, &text); terms::go_on(&id); let full = v.screen.lock().mode().contains(TermMode::ALT_SCREEN); if full && size.rows > 2 { terms::resize(&id, size.cols as u16, size.rows as u16 - 1); std::thread::sleep(Duration::from_millis(80)); terms::resize(&id, size.cols as u16, size.rows as u16); }
            v.told.store((size.cols as u32) << 16 | size.rows as u32, SeqCst); if let Some(b) = &mut *BACK.lock().unwrap() { b.remove(&id); } crate::tell(crate::Ev::Freed); v.news.store(true, SeqCst); crate::news(); });
    }
}
/// Of a program that filled the screen, only what was there before it.
fn lines(t: &str) -> String { t.split("\x1b[?1049h").next().unwrap_or("").to_owned() }
fn in_a_profile(id: &str) -> bool { let m = tv_core::config::profiles_list(); m["profiles"].as_array().into_iter().flatten().filter_map(|p| p["id"].as_str()).any(|p| tv_core::config::state_of(p).is_some_and(|t| t.contains(id))) }
#[cfg(test)] mod tests {
    use super::*;
    fn like(t: &str) -> (Arc<Tv>, Arc<Tv>) {
        let o = |id: &str| term::open(id, Size { cols: 20, rows: 5 }, &term::Look { scrollback: 100, cursor: alacritty_terminal::vte::ansi::CursorShape::Block, blink: false }); let n = t.len(); let (a, b) = (format!("t-held-a{n}"), format!("t-held-b{n}"));
        let x = o(&a); x.say(&a, t); let see = |v: &Tv| { let rows = v.rows(); let s = v.screen.lock(); (rows, s.term.grid().cursor.point, s.term.history_size(), s.mode()) }; let was = see(&x); let said = whole(&x); let y = o(&b); y.again(&b, &said);
        let is = see(&y); assert_eq!(was, is, "{t:?} {said:?}"); term::forget(&a); term::forget(&b); (x, y)
    }
    #[test] fn the_same_again() {
        for t in ["", "$ ", "one\r\ntwo\r\n$ ", "a\r\n\r\n\r\nb", "1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n$ x\x1b[D", "x\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n\x1b[2J\x1b[Htop", "this line is longer than twenty letters, much longer\r\n$ ", "\x1b[41mred\x1b[K\x1b[0m\r\n$ ", "漢字 wide\r\n\x1b[?2004h\x1b[?25l$ "] { like(t); }
        let (_, y) = like("before\r\n$ vi\r\n\x1b[?1049h\x1b[?1h\x1b[2;3Hfull"); assert!(y.rows()[1].contains("full")); y.say("t-held-x", "\x1b[?1049l"); assert_eq!(y.rows()[0], "before");
    }
}
