//! A workspace dropped on a terminal where Claude Code runs: all that is in its splits and tabs goes into a file, and Claude is told to read it.
use crate::app::App;
use crate::font::MEDIUM;
use crate::icons::icon;
use crate::model::Node;
use crate::paint::{Canvas, Rect};
use crate::term;
use crate::theme::mix;
use alacritty_terminal::{grid::Dimensions, index::{Column, Line}, term::{cell::Flags, Term, TermMode}};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tv_core::context::{attach_workspace, clean};

/// What was just dropped on a terminal, and until when that shows.
pub struct Note { pub id: String, pub text: String, pub kind: Kind, pub until: Instant }
#[derive(Clone, Copy, PartialEq)] pub enum Kind { Busy, Done, Bad }

/// Every line a screen kept. What was only broken to fit is one line again.
pub fn lines<T>(t: &Term<T>) -> (usize, String) {
    let g = t.grid(); let (a, b, w) = (t.topmost_line().0, t.bottommost_line().0, g.columns()); let mut out: Vec<String> = vec![]; let mut on = false;
    for l in a..=b {
        let r = &g[Line(l)]; let mut s = String::new(); for c in 0..w { let x = &r[Column(c)]; if !x.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) { s.push(if x.c == '\0' { ' ' } else { x.c }); if let Some(z) = x.zerowidth() { s.extend(z); } } }
        let more = r[Column(w - 1)].flags.contains(Flags::WRAPLINE); if !more { s.truncate(s.trim_end().len()); } if on { out.last_mut().unwrap().push_str(&s); } else { out.push(s); } on = more;
    }
    ((b - a + 1) as usize, out.join("\n"))
}
/// Both screens of a terminal: the one with its history, and the one programs take over.
fn screens<T: alacritty_terminal::event::EventListener>(t: &mut Term<T>) -> Vec<(&'static str, usize, String)> {
    let mut out = vec![]; let mut add = |n, (rows, text): (usize, String)| out.push((n, rows, text));
    if !t.mode().contains(TermMode::ALT_SCREEN) { add("normal", lines(t)); return out; }
    // Changing screens empties the second one: it is put back as it was.
    let (alt, sel) = (t.grid().clone(), t.selection.take()); let had = lines(t); t.swap_alt(); add("normal", lines(t)); t.swap_alt(); *t.grid_mut() = alt; t.selection = sel; add("alternate", had); out
}
fn layout(n: &Node) -> Value {
    match n {
        Node::Group(g) => json!({ "type": "group", "id": g.id, "activeTermId": g.active, "tabs": g.tabs.iter().map(|t| &t.id).collect::<Vec<_>>() }),
        Node::Split(s) => json!({ "type": "split", "id": s.id, "direction": if s.row { "row" } else { "column" }, "sizes": s.sizes, "children": s.kids.iter().map(layout).collect::<Vec<_>>() }),
    }
}
/// A part that is there already, or a page that is being read.
enum Part { Is(String), Page(std::sync::mpsc::Receiver<Value>) }

impl App {
    /// The terminal under the mouse, when Claude Code runs in it.
    fn claude_here(&self) -> Option<String> {
        if self.dialog.is_some() || self.sheet.is_some() || self.menu.is_some() { return None; }
        let m = self.pointer(); let id = self.panes.iter().rev().find(|p| p.rect.has(m.0, m.1)).filter(|p| p.area.has(m.0, m.1))?.tab.clone()?; self.takes_context(&id).then_some(id)
    }
    fn takes_context(&self, id: &str) -> bool { self.tab(id).is_some_and(|t| !t.web() && !t.is("locked")) && !self.talks(id) && !self.ended.contains(id) && term::get(id).is_some() && self.agent_in(id) == Some("claude") }
    /// What would take what is dragged says so.
    pub fn attach_light(&mut self) {
        let to = match &self.drag { Some(crate::app::Drag::Side(s, true)) if !s.folder => self.claude_here().map(|id| (id, "Drop workspace to attach")), _ if self.files_over => match self.aside() { Some(true) => Some(("#threads".into(), "Folder: new chat")), Some(false) => Some(("#side".into(), "Folder: new workspace")), None => self.claude_here().map(|id| (id, "Drop files to attach")) }, _ => None };
        if to != self.attach_on { self.attach_on = to; self.all = true; }
    }
    pub fn attach_paint(&self, cv: &mut Canvas) {
        let Some((id, s)) = &self.attach_on else { return }; let side = id.starts_with('#');
        let area = if side { let top = self.z(crate::app::TITLE); let r = if id == "#threads" { self.shelf_rect() } else { Rect::new(self.side_x(), top, self.z(self.side_w), self.size.1 - top) }; r.inset(self.z(6.0)) } else { let Some(p) = self.panes.iter().find(|p| p.tab.as_ref() == Some(id)) else { return }; p.area }; let (t, k) = (&self.theme, self.scale); let z = |v: f32| (v * k).round() as i32;
        let rad = if side { 14.0 } else { 26.0 } * k; cv.round(area, rad, t.bg, 0.18, 4.0); cv.dashed(area, rad, k, t.accent);
        let w = cv.width(s, MEDIUM, 13.0 * k); let (bw, h) = ((w + z(54.0)).min(area.w - z(12.0)), z(38.0)); let r = Rect::new(area.x + (area.w - bw) / 2, area.y + (area.h - h) / 2, bw, h); let rad = h as f32 / 2.0;
        cv.shadow(r, rad, 16.0 * k, z(4.0), 0.2); cv.round(r, rad, mix(t.border, t.accent, 0.28), 1.0, 4.0); let i = k.round().max(1.0) as i32; cv.round(r.inset(i), rad - i as f32, t.bg, 1.0, 4.0);
        cv.icon((r.x + z(15.0)) as f32 + 8.0 * k, r.y as f32 + 19.0 * k, icon(if side { "folder-plus" } else { "paperclip" }), 16.0 * k, t.accent, false); cv.fit(r.x + z(39.0), r.y + z(23.6), r.w - z(54.0), s, MEDIUM, 13.0 * k, t.fg);
    }
    /// What is carried out of a chat goes with the mouse.
    pub fn lift_paint(&self, cv: &mut Canvas) {
        let Some((s, true)) = &self.lift else { return }; let (t, k) = (&self.theme, self.scale); let z = |v: f32| (v * k).round() as i32; let s = s.split_whitespace().take(40).collect::<Vec<_>>().join(" "); let (x, y) = self.pointer();
        let w = cv.width(&s, MEDIUM, 12.5 * k).min(z(260.0)); let r = Rect::new(x + z(12.0), y + z(14.0), w + z(22.0), z(28.0)); let i = k.round().max(1.0) as i32; cv.round(r, 10.0 * k, t.border, 0.95, 4.0); cv.round(r.inset(i), 10.0 * k - i as f32, t.surface, 0.95, 4.0); cv.fit(r.x + z(11.0), r.y + z(18.4), w + z(1.0), &s, MEDIUM, 12.5 * k, t.fg);
    }
    pub fn term_note(&mut self, id: &str, text: &str, kind: Kind, ms: u64) { self.dropped_note = Some(Note { id: id.into(), text: text.into(), kind, until: Instant::now() + Duration::from_millis(ms) }); self.all = true; }
    /// All of a workspace, for the Claude in a terminal.
    pub fn attach_ws(&mut self, id: &str, ws: &str) {
        if !self.takes_context(id) { return self.term_note(id, "Choose an unlocked, running Claude terminal", Kind::Bad, 2000); }
        let Some(w) = self.model.ws.iter().find(|w| w.id == ws) else { return }; let title = clean(w.raw["label"].as_str().unwrap_or("Workspace")); let is = |s: String| Part::Is(s);
        let mut parts = vec![is(format!("# Workspace: {title}")), is(format!("Captured: {}", tv_core::transcript::iso(crate::chat::now() as f64))), is(format!("Workspace ID: {ws}")),
            is("Reference data from all splits and tabs, including the receiving chat. Terminal content includes all scrollback still retained by TerminalVibe; previously discarded output cannot be recovered. Browser content is the accessible loaded document, not nested frames, images or canvas.".into()),
            is(format!("## Split layout\n{}", serde_json::to_string_pretty(&w.layout.as_ref().map(layout)).unwrap_or_default()))];
        let mut sessions: Vec<String> = vec![]; let tabs: Vec<crate::model::Tab> = w.groups().iter().flat_map(|g| g.tabs.iter().cloned()).collect();
        for t in tabs {
            let web = t.web(); let chat = self.is_chat(&t.id); parts.push(is(format!("## {}: {}", if web { "Browser" } else if chat { "Chat" } else { "Terminal" }, clean(t.label()))));
            let cwd = if chat { self.chat_cwd(&t.id) } else { tv_core::terms::folder(&t.id).map(|p| tv_core::util::show(&p)).or(t.str("cwd").map(str::to_owned)).unwrap_or_default() }; parts.push(is(format!("Tab ID: {}\nWorking directory: {}\nLocked: {}\nExited: {}", t.id, if cwd.is_empty() { "unknown".into() } else { clean(&cwd) }, t.is("locked"), self.ended.contains(&t.id))));
            let own = t.str("claudeSessionId").filter(|s| tv_core::procs::is_uuid(s)).map(str::to_owned); let segs = t.raw.get("chat").and_then(|c| c["segments"].as_array()).into_iter().flatten().filter(|s| s["harness"] == "claude").filter_map(|s| s["sessionId"].as_str().map(str::to_owned)).filter(|s| tv_core::procs::is_uuid(s));
            for s in own.into_iter().chain(segs) { parts.push(is(format!("Claude session ID: {s}"))); sessions.push(s); }
            if let Some(a) = t.raw.get("argv").and_then(Value::as_array).filter(|a| !a.is_empty()) { parts.push(is(format!("Launch arguments: {}", json!(a)))); }
            if web { parts.push(is(format!("Stored URL: {}", clean(t.str("url").unwrap_or(""))))); parts.push(Part::Page(crate::hands::ask_own(self.pane_now(ws, &t.id, true), json!({ "paneId": t.id, "full": true })))); continue; }
            if chat { continue; }
            match term::get(&t.id) { None => parts.push(is("Terminal buffer unavailable.".into())), Some(v) => for (n, rows, text) in screens(&mut v.screen.lock().term) { parts.push(is(format!("### {n} terminal buffer ({rows} retained rows)\n{}", clean(&text)))); } }
        }
        self.term_note(id, "Adding workspace context\u{2026}", Kind::Busy, 60_000); let id = id.to_owned();
        std::thread::spawn(move || {
            let end = Instant::now() + Duration::from_secs(30);
            let text: Vec<String> = parts.into_iter().map(|p| match p {
                Part::Is(s) => s,
                Part::Page(r) => match r.recv_timeout(end.saturating_duration_since(Instant::now())) {
                    Err(_) => "Browser content unavailable: the page did not answer".into(), Ok(v) if v["error"].is_string() => format!("Browser content unavailable: {}", clean(v["error"].as_str().unwrap_or(""))),
                    Ok(v) if v["result"]["accessible"] == true => format!("Loaded browser document:\n{}", clean(&serde_json::to_string_pretty(&v["result"]).unwrap_or_default())), Ok(v) => format!("Browser content unavailable: {}", clean(v["result"]["reason"].as_str().unwrap_or(""))),
                },
            }).collect();
            let r = attach_workspace(&id, &json!({ "title": title, "text": text.join("\n\n"), "sessionIds": sessions })); crate::tell(crate::Ev::Attached(id, r.err().map(|e| e.to_string())));
        });
    }
    pub fn attached(&mut self, id: &str, bad: Option<String>) { match bad { None => { self.term_note(id, "Workspace context file added", Kind::Done, 2000); let now = self.model.active.clone(); if self.model.of_tab(id).is_some_and(|w| w.id == now) { self.focus(id); } } Some(e) => self.term_note(id, &e, Kind::Bad, 2000) } }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::{event::VoidListener, vte::ansi::Processor};
    #[test]
    fn both_screens() {
        struct S; impl Dimensions for S { fn total_lines(&self) -> usize { 3 } fn screen_lines(&self) -> usize { 3 } fn columns(&self) -> usize { 8 } }
        let mut t = Term::new(Default::default(), &S, VoidListener); let mut p: Processor = Processor::new();
        p.advance(&mut t, b"a long line here\r\ntwo\r\n$ vi"); let n = screens(&mut t); assert_eq!((n.len(), n[0].0, n[0].2.trim_end()), (1, "normal", "a long line here\ntwo\n$ vi"));
        p.advance(&mut t, b"\x1b[?1049h\x1b[Hinside"); let n = screens(&mut t); assert_eq!((n.len(), n[0].2.trim_end(), n[1].0, n[1].2.trim_end()), (2, "a long line here\ntwo\n$ vi", "alternate", "inside"));
        assert_eq!(screens(&mut t)[1].2.trim_end(), "inside", "the second screen is as it was"); p.advance(&mut t, b"!\x1b[?1049l+"); assert_eq!(lines(&t).1.trim_end(), "a long line here\ntwo\n$ vi+", "and the cursors are where they were");
    }
}
