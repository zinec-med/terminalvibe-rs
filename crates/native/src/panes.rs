//! Panes as tmux has them: set out in one go, typed into all at once, told apart by a number, moved and sized with keys; and tabs that were closed come back.
use crate::app::App;
use crate::font::MEDIUM;
use crate::model::{uuid, Group, Node, Split, Tab, Ws};
use crate::paint::{Canvas, Rect};
use crate::term;
use crate::theme::mix;
use alacritty_terminal::{grid::Dimensions, index::{Column, Line}, term::{cell::Flags, Term, TermMode}, vte::ansi::{Color, NamedColor}};
use serde_json::{json, Map};
use std::time::{Duration, Instant};
use winit::event::KeyEvent;
use winit::keyboard::Key;

#[derive(Clone, Copy, PartialEq, Debug)] pub enum Plan { Columns, Rows, MainLeft, MainTop, Tiled }
pub const PLANS: [(Plan, &str, &str, &str); 5] = [(Plan::Columns, "layoutColumns", "Layout: even columns", "columns"), (Plan::Rows, "layoutRows", "Layout: even rows", "rows"), (Plan::MainLeft, "layoutMainLeft", "Layout: this pane left, the others beside it", "sidebar-simple"), (Plan::MainTop, "layoutMainTop", "Layout: this pane on top, the others below", "square-split-vertical"), (Plan::Tiled, "layoutTiled", "Layout: tiles", "squares-four")];
/// How long the numbers stay.
const NUMBERS: Duration = Duration::from_secs(4);
/// The step of a pane that is sized with keys.
const STEP: f32 = 32.0;

fn row(kids: Vec<Node>, row: bool, sizes: Option<Vec<f64>>) -> Node {
    if kids.len() == 1 { return kids.into_iter().next().unwrap(); }
    let n = kids.len(); Node::Split(Split { id: format!("split-{}", uuid()), row, sizes: sizes.unwrap_or(vec![100.0 / n as f64; n]), kids, raw: Map::new() })
}
/// The same panes, in their order, set out by a plan. `main`: the one that gets the most room, where one does.
pub fn plan(l: Vec<Group>, p: Plan, main: usize) -> Option<Node> {
    if l.is_empty() { return None; } let n = l.len(); let mut l: Vec<Node> = l.into_iter().map(Node::Group).collect();
    Some(match p {
        Plan::Columns | Plan::Rows => row(l, p == Plan::Columns, None),
        Plan::MainLeft | Plan::MainTop => { let m = l.remove(main.min(n - 1)); if l.is_empty() { return Some(m); } let left = p == Plan::MainLeft; row(vec![m, row(l, !left, None)], left, Some(vec![60.0, 40.0])) }
        Plan::Tiled => { let cols = (n as f64).sqrt().ceil() as usize; let mut rows = vec![]; while !l.is_empty() { let rest = l.split_off(cols.min(l.len())); rows.push(row(std::mem::replace(&mut l, rest), true, None)); } row(rows, false, None) }
    })
}
/// Which plan it follows now, whatever its sizes.
pub fn plan_of(n: &Node) -> Option<Plan> {
    let mut l = vec![]; n.groups(&mut l); let ids: Vec<&str> = l.iter().map(|g| g.id.as_str()).collect();
    fn same(a: &Node, b: &Node) -> bool { match (a, b) { (Node::Group(a), Node::Group(b)) => a.id == b.id, (Node::Split(a), Node::Split(b)) => a.row == b.row && a.kids.len() == b.kids.len() && a.kids.iter().zip(&b.kids).all(|(a, b)| same(a, b)), _ => false } }
    let bare = || ids.iter().map(|i| Group { id: (*i).into(), active: String::new(), tabs: vec![], raw: Map::new() }).collect::<Vec<_>>();
    PLANS.iter().map(|p| p.0).find(|p| plan(bare(), *p, 0).is_some_and(|x| same(&x, n)))
}
/// Every pane as wide as the others beside it, and as high as those below it.
pub fn spread(n: &mut Node) {
    fn many(n: &Node, row: bool) -> usize { match n { Node::Group(_) => 1, Node::Split(s) => { let l = s.kids.iter().map(|k| many(k, row)); if s.row == row { l.sum() } else { l.max().unwrap_or(1) } } } }
    if let Node::Split(s) = n { let l: Vec<usize> = s.kids.iter().map(|k| many(k, s.row)).collect(); let t: usize = l.iter().sum(); s.sizes = l.iter().map(|k| *k as f64 * 100.0 / t as f64).collect(); for k in &mut s.kids { spread(k); } }
}
/// The panes change places: each gets what the one `by` places before it had.
fn turn(n: &mut Node, by: usize) {
    let mut l = vec![]; n.groups(&mut l); let mut l: Vec<Group> = l.into_iter().cloned().collect(); if l.is_empty() { return; } let many = l.len(); l.rotate_right(by % many); put(n, &mut l.into_iter());
}
fn put(n: &mut Node, l: &mut impl Iterator<Item = Group>) { match n { Node::Group(g) => if let Some(x) = l.next() { *g = x; }, Node::Split(s) => for k in &mut s.kids { put(k, l); } } }

/// What a terminal shows and keeps, with its colours, as something it can be told again.
pub fn told<T>(t: &Term<T>, most: usize) -> String {
    fn hue(c: Color, back: bool) -> String { let b = if back { 10 } else { 0 }; match c {
        Color::Named(n) => { let n = n as usize; if n < 8 { format!("{}", 30 + b + n) } else if n < 16 { format!("{}", 82 + b + n) } else { match n { n if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&n) => format!("{}", 30 + b + n - NamedColor::DimBlack as usize), _ => format!("{}", 39 + b) } } }
        Color::Indexed(i) => format!("{};5;{i}", 38 + b), Color::Spec(c) => format!("{};2;{};{};{}", 38 + b, c.r, c.g, c.b) } }
    let g = t.grid(); let (end, w) = (t.bottommost_line().0, g.columns()); let top = t.topmost_line().0.max(end + 1 - most as i32);
    let plain = (Color::Named(NamedColor::Foreground), Color::Named(NamedColor::Background), Flags::empty()); let kept = Flags::BOLD | Flags::DIM | Flags::ITALIC | Flags::UNDERLINE | Flags::INVERSE | Flags::STRIKEOUT;
    let (mut out, mut now, mut blank) = (String::new(), plain, 0);
    for l in top..=end {
        let r = &g[Line(l)]; let wrapped = r[Column(w - 1)].flags.contains(Flags::WRAPLINE);
        let len = if wrapped { w } else { (0..w).rev().find(|c| { let x = &r[Column(*c)]; !matches!(x.c, ' ' | '\0' | '\t') || x.bg != plain.1 }).map_or(0, |c| c + 1) };
        if len == 0 && !wrapped { blank += 1; continue; } for _ in 0..blank { out.push_str("\r\n"); } blank = 0;
        for c in 0..len {
            let x = &r[Column(c)]; if x.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) { continue; }
            let look = (x.fg, x.bg, x.flags & kept);
            if look != now { now = look; out.push_str("\x1b[0"); for (f, n) in [(Flags::BOLD, 1), (Flags::DIM, 2), (Flags::ITALIC, 3), (Flags::UNDERLINE, 4), (Flags::INVERSE, 7), (Flags::STRIKEOUT, 9)] { if look.2.contains(f) { out.push_str(&format!(";{n}")); } }
                if look.0 != plain.0 { out.push(';'); out.push_str(&hue(look.0, false)); } if look.1 != plain.1 { out.push(';'); out.push_str(&hue(look.1, true)); } out.push('m'); }
            out.push(if x.c < ' ' { ' ' } else { x.c }); if let Some(z) = x.zerowidth() { out.extend(z.iter().filter(|c| !crate::graph::is_mark(**c))); }
        }
        if !wrapped { if now != plain { now = plain; out.push_str("\x1b[0m"); } out.push_str("\r\n"); }
    }
    if now != plain { out.push_str("\x1b[0m"); } out
}

/// A tab that was closed: where it was, and what its terminal had said.
pub struct Gone { tab: Tab, ws: String, group: String, at: usize, chat: bool, text: String }
const GONE: usize = 12;

impl Gone { /** The tab, and what its terminal is told first. */ pub fn again(self) -> (Tab, String) { (self.tab, self.text) } }
impl App {
    pub fn plans(&mut self, p: Plan, here: bool) {
        let min = self.z(120.0); let Some(area) = self.panes.iter().filter(|p| !p.sub && !p.float).map(|p| p.rect).reduce(|a, b| { let (x, y) = (a.x.min(b.x), a.y.min(b.y)); Rect::new(x, y, (a.x + a.w).max(b.x + b.w) - x, (a.y + a.h).max(b.y + b.h) - y) }) else { return };
        let Some(w) = self.model.now_mut() else { return }; let l: Vec<Group> = w.groups().into_iter().cloned().collect(); let n = l.len(); if n < 2 { return self.say("Split first: there is one pane"); }
        let main = if here { w.focused().and_then(|f| l.iter().position(|g| g.id == f.id)).unwrap_or(0) } else { 0 };
        let side = (n as f64).sqrt().ceil() as i32; let room = match p { Plan::Columns => area.w / n as i32 >= min, Plan::Rows => area.h / n as i32 >= min, Plan::MainLeft => area.h / (n as i32 - 1) >= min, Plan::MainTop => area.w / (n as i32 - 1) >= min, Plan::Tiled => area.w / side >= min && area.h / side >= min };
        if !room { return self.say("Not enough space"); } w.max = None; w.layout = plan(l, p, main); self.changed();
    }
    /// The next of the plans, as tmux's Ctrl+B Space.
    pub fn next_plan(&mut self) {
        let was = self.model.now().and_then(|w| w.layout.as_ref()).and_then(plan_of); let i = was.and_then(|p| PLANS.iter().position(|x| x.0 == p)).map_or(0, |i| i + 1); let ids = |a: &App| a.model.now().and_then(|w| w.layout.as_ref()).map(|l| l.write().to_string());
        // One without the room for it, or that looks the same, is passed over.
        let before = ids(self); for n in 0..PLANS.len() { let p = PLANS[(i + n) % PLANS.len()]; if Some(p.0) == was { continue; } self.plans(p.0, false); if ids(self) != before { return self.say(p.2); } }
    }
    pub fn spread(&mut self) { if let Some(l) = self.model.now_mut().and_then(|w| w.layout.as_mut()) { l.free(); spread(l); } self.changed(); }
    /// The panes go round (`by` places), or this one changes places with its neighbour.
    pub fn turn(&mut self, on: bool) { let Some(w) = self.model.now_mut() else { return }; let n = w.groups().len(); if n < 2 { return; } if let Some(l) = &mut w.layout { turn(l, if on { 1 } else { n - 1 }); } self.changed(); }
    pub fn trade(&mut self, on: bool) {
        let Some(w) = self.model.now_mut() else { return }; let mut l: Vec<Group> = w.groups().into_iter().cloned().collect(); let n = l.len(); if n < 2 { return; } let Some(i) = w.focused().and_then(|f| l.iter().position(|g| g.id == f.id)) else { return };
        l.swap(i, (i + if on { 1 } else { n - 1 }) % n); if let Some(x) = &mut w.layout { put(x, &mut l.into_iter()); } self.changed();
    }
    /// What is typed goes to every terminal that shows, until this is asked for again or Esc is pressed.
    pub fn type_all(&mut self) {
        if self.picked.len() > 1 { self.unpick(); return self.say("Typing in one terminal again"); }
        let l: Vec<String> = self.panes.iter().filter(|p| p.tv.is_some()).filter_map(|p| p.tab.clone()).filter(|t| !self.locked(t) && self.model.ws.iter().any(|w| w.tab(t).is_some_and(|t| !t.web()))).collect();
        if l.len() < 2 { return self.say("There is one terminal here: nothing to type into together"); }
        let n = l.len(); if self.active_tv().is_none_or(|a| !l.contains(&a.0)) { self.focus(&l[0].clone()); } self.picked = l; self.all = true; self.say(&format!("What you type goes to {n} terminals. Esc ends it"));
    }
    /// Where one was before this one, in this workspace: among all tabs, or those that show.
    pub fn last_seat(&mut self, shown: bool) {
        let now = self.owner(); let t = self.recent.iter().rev().find(|t| Some(*t) != now.as_ref() && if shown { self.pane(t).is_some() } else { self.model.now().is_some_and(|w| w.tab(t).is_some()) }).cloned(); if let Some(t) = t { self.focus(&t); }
    }
    /// The border at the side of this pane goes a step: the one right of it or under it, or else the one before it.
    pub fn grow(&mut self, dx: i32, dy: i32) {
        let Some(p) = self.owner().and_then(|a| self.pane(&a)).filter(|p| !p.float).map(|p| p.rect) else { return }; let (row, step, near) = (dx != 0, self.z(STEP) * (dx + dy), self.z(crate::app::SASH) + 2);
        let touch = |s: &Rect, far: bool| if row { s.y < p.y + p.h && s.y + s.h > p.y && if far { (s.x - p.x - p.w).abs() <= near } else { (s.x + s.w - p.x).abs() <= near } } else { s.x < p.x + p.w && s.x + s.w > p.x && if far { (s.y - p.y - p.h).abs() <= near } else { (s.y + s.h - p.y).abs() <= near } };
        let Some(i) = [true, false].iter().find_map(|f| self.sashes.iter().position(|s| s.row == row && touch(&s.rect, *f))) else { return }; self.free_sizes(i); self.pull_by(i, step as f64);
    }

    // ── Numbers ──
    pub fn number(&mut self) { if self.numbered().len() < 2 { return; } self.numbers = Some(Instant::now() + NUMBERS); self.top = true; self.all = true; }
    /// The panes in their order, with where each is.
    fn numbered(&self) -> Vec<(String, Rect)> { let Some(w) = self.model.now() else { return vec![] }; w.groups().iter().filter_map(|g| { let p = self.panes.iter().find(|p| !p.sub && !p.float && p.group == g.id)?; Some((p.tab.clone()?, p.rect)) }).collect() }
    pub fn numbers_tick(&mut self, now: Instant) -> Option<Instant> { let t = self.numbers?; if t <= now { self.unnumber(); return None; } Some(t) }
    pub fn unnumber(&mut self) -> bool { let on = self.numbers.take().is_some(); self.all |= on; on }
    /// A key while the numbers show: a digit goes to its pane, any other only ends it.
    pub fn number_key(&mut self, e: &KeyEvent) -> bool {
        if !self.unnumber() { return false; } let n = match &e.logical_key { Key::Character(c) => c.parse::<usize>().ok(), _ => None }.or_else(|| crate::keys::digit(e)?.parse().ok());
        if let Some(t) = n.and_then(|n| self.numbered().get(if n == 0 { 9 } else { n - 1 }).map(|p| p.0.clone())) { self.focus(&t); } true
    }
    pub fn paint_numbers(&mut self, cv: &mut Canvas) {
        if self.numbers.is_none() { return; } let (t, k, now) = (self.theme.clone(), self.scale, self.owner()); let z = |v: f32| (v * k).round() as i32;
        for (i, (tab, r)) in self.numbered().into_iter().enumerate().take(10) {
            let on = Some(&tab) == now.as_ref(); let l = format!("{}", (i + 1) % 10); let sz = (r.h.min(r.w) as f32 * 0.4).clamp(20.0 * k, 72.0 * k); let w = cv.width(&l, MEDIUM, sz); let size = self.pane(&tab).and_then(|p| p.tv.as_ref()).map(|v| { let s = v.screen.lock().size; format!("{}×{}", s.cols, s.rows) }); let (bw, bh) = ((w + z(28.0)).max((sz * 1.3) as i32), (sz * 1.3) as i32 + if size.is_some() { z(16.0) } else { 0 });
            let b = Rect::new(r.x + (r.w - bw) / 2, r.y + (r.h - bh) / 2, bw, bh); cv.round(b, 16.0 * k, t.surface, 0.94, 4.0); cv.frame(b, 16.0 * k, if on { 2.0 * k } else { k }, if on { t.accent } else { mix(t.surface, t.fg, 0.25) });
            cv.text(b.x + (bw - w) / 2, b.y + (sz * 1.0) as i32, &l, MEDIUM, sz, if on { t.accent } else { t.fg }); if let Some(s) = size { let w = cv.width(&s, MEDIUM, 11.0 * k); cv.text(b.x + (bw - w) / 2, b.y + b.h - z(9.0), &s, MEDIUM, 11.0 * k, t.muted); }
        }
    }

    // ── Closed tabs ──
    /// A tab is about to go: kept for a while, to come back.
    pub fn keep_gone(&mut self, id: &str) {
        let chat = self.is_chat(id); let Some(w) = self.model.ws.iter().find(|w| w.tab(id).is_some()) else { return }; let Some((g, at)) = w.groups().into_iter().find_map(|g| Some((g, g.tabs.iter().position(|t| t.id == id)?))) else { return };
        let tab = g.tabs[at].clone(); if tab.is("agentManaged") { return; } let (ws, group) = (w.id.clone(), g.id.clone()); let mut tab = tab; if let (false, Some(d)) = (chat || tab.web(), tv_core::terms::folder(id)) { tab.set("cwd", json!(tv_core::util::show(&d))); }
        let text = if chat || tab.web() { String::new() } else { term::get(id).map_or(String::new(), |v| { let s = v.screen.lock(); if s.mode().contains(TermMode::ALT_SCREEN) { String::new() } else { told(&s.term, 3000) } }) };
        self.gone.retain(|g| g.tab.id != id); self.gone.push(Gone { tab, ws, group, at, chat, text }); if self.gone.len() > GONE { self.gone.remove(0); }
    }
    /// The tab closed last comes back: where it was, or here if that is gone.
    pub fn reopen(&mut self) {
        let Some(g) = self.gone.pop() else { return self.say("No tab was closed yet") }; if g.chat { return self.open_thread(&g.tab.id.clone()); }
        let mut t = g.tab; t.id = uuid(); t.raw.insert("id".into(), json!(t.id)); for k in ["locked", "floating"] { t.raw.remove(k); }
        if !g.text.is_empty() { crate::app::AGAIN.lock().unwrap().insert(t.id.clone(), g.text + "\x1b[0;2m[Reopened]\x1b[0m\r\n"); }
        let id = t.id.clone(); if self.model.ws.iter().any(|w| w.id == g.ws) { self.model.active = g.ws; } let has = self.model.now().is_some_and(|w| w.groups().iter().any(|x| x.id == g.group));
        let Some(w): Option<&mut Ws> = self.model.now_mut() else { return }; let to = if has { g.group } else { w.focused().map(|g| g.id.clone()).unwrap_or_default() }; w.max = w.max.take().filter(|m| *m == to); w.active = id.clone();
        match w.group_mut(&|x| x.id == to) { Some(x) => { let at = g.at.min(x.tabs.len()); x.tabs.insert(at, t); x.active = id; } None => w.layout = Some(Node::Group(Group::of(t))) } self.changed();
    }
    /// The model of the chat in front, how hard it thinks and what it may do, by keys.
    fn pick_key(&mut self, k: &str) -> bool {
        let Some(id) = self.owner().filter(|o| self.talks(o)) else { return false }; let p = self.pick_of(&id);
        match k {
            "pickModel" => { let s = crate::picker::Picker::new(self, &id); self.open_sheet(Box::new(s)); }
            "nextAccess" => { let l: Vec<String> = self.agents.access(&p.harness).iter().filter(|a| a.1 != "Full access").map(|a| a.0.to_string()).collect(); let i = l.iter().position(|a| *a == p.access).map_or(0, |i| (i + 1) % l.len().max(1)); if let Some(a) = l.get(i) { self.chat_act(&id, &format!("access:{a}")); } }
            _ => { let l = self.agents.models(&p.harness); let Some(m) = l.iter().find(|m| m.id == p.model).or(l.first()) else { return true }; if let Some(e) = next_level(&m.efforts, &m.effort, &p.effort, k == "effortUp") { self.chat_act(&id, &format!("effort:{e}")); } }
        } true
    }
    pub fn pane_key(&mut self, k: &str) -> bool {
        match k {
            "nextLayout" => self.next_plan(), "spreadPanes" => self.spread(), "typeAll" => self.type_all(), "paneNumbers" => self.number(), "swapNext" => self.trade(true), "swapPrev" => self.trade(false), "rotatePanes" => self.turn(true),
            "lastPane" => self.last_seat(true), "lastTab" => self.last_seat(false), "growLeft" => self.grow(-1, 0), "growRight" => self.grow(1, 0), "growUp" => self.grow(0, -1), "growDown" => self.grow(0, 1), "reopenTab" => self.reopen(), "prevPrompt" => return self.to_prompt(true), "nextPrompt" => return self.to_prompt(false), "copyMode" => return self.read_mode(), "nextAlert" => self.next_alert(), "newChat" => self.act(crate::app::Act::NewChat(String::new()), false), "reviewWork" => { let Some(h) = self.owner().filter(|o| self.talks(o)) else { return false }; self.review_now(&h); } "openWork" => { let Some(h) = self.owner().filter(|o| self.talks(o)) else { return false }; if self.in_git(&h) { self.open_work(&h, "git"); } else { self.say("This chat's folder is not in a Git repository"); } } "pasteHistory" => self.palette(crate::palette::Mode::Clips),
            "chatDetail" => { let v = crate::settings::value(self, "thread.detail"); let (v, t) = match v.as_str() { Some("answers") => ("steps", "Steps and thoughts are shown"), Some("steps") => ("all", "Everything is shown"), _ => ("answers", "Only answers are shown") }; crate::settings::put(self, "thread.detail", serde_json::json!(v)); self.say(t); self.all = true; }
            "shortcutList" => self.settings_page(Some("shortcuts")), "pickModel" | "effortUp" | "effortDown" | "nextAccess" => return self.pick_key(k),
            "restartTerminal" | "saveOutput" | "logOutput" | "watchTalk" | "watchHush" | "copyOutput" => { let Some((t, _)) = self.active_tv() else { return false }; let k = match k { "restartTerminal" => "restart", "saveOutput" => "saveOutput", "logOutput" => "logOutput", "watchTalk" => "watchTalk", "watchHush" => "watchHush", _ => "copyOutput" }; self.more(&t, k); }
            _ => match PLANS.iter().find(|p| p.1 == k) { Some(p) => self.plans(p.0, true), None => return false },
        } true
    }
}

/// One step up or down from how hard it thinks; nothing at the end.
fn next_level(all: &[String], own: &str, now: &str, up: bool) -> Option<String> {
    let at = |e: &str| all.iter().position(|x| x == e); let i = at(now).filter(|_| now != "default").or_else(|| at(own)).or_else(|| at(now))?; let e = all.get(if up { i + 1 } else { i.checked_sub(1)? })?; Some(if e == own { "default".into() } else { e.clone() })
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn no_key_twice() {
        let mut had = std::collections::HashMap::new(); for (id, key, _) in crate::SHORTCUTS { if !key.is_empty() { if let Some(o) = had.insert(key.to_lowercase(), id) { panic!("{key} is {o} and {id}"); } } }
    }
    #[test] fn levels() {
        let l: Vec<String> = ["low", "medium", "high"].map(Into::into).into(); let n = |e: &str, up| super::next_level(&l, "medium", e, up); assert_eq!((n("default", true).as_deref(), n("default", false).as_deref()), (Some("high"), Some("low"))); assert_eq!((n("low", true).as_deref(), n("high", false).as_deref()), (Some("default"), Some("default"))); assert_eq!((n("high", true), n("low", false)), (None, None));
        let l = vec!["default".to_string(), "low".into()]; assert_eq!(super::next_level(&l, "default", "default", true).as_deref(), Some("low")); assert_eq!(super::next_level(&l, "default", "low", false).as_deref(), Some("default"));
    }
    fn groups(n: usize) -> Vec<Group> { (0..n).map(|i| Group { id: format!("g{i}"), active: String::new(), tabs: vec![], raw: Map::new() }).collect() }
    fn ids(n: &Node) -> Vec<String> { let mut l = vec![]; n.groups(&mut l); l.iter().map(|g| g.id.clone()).collect() }
    #[test] fn plans_keep_every_pane() {
        for n in 1..=9 { for p in PLANS { let l = plan(groups(n), p.0, 0).unwrap(); assert_eq!(ids(&l), groups(n).iter().map(|g| g.id.clone()).collect::<Vec<_>>(), "{p:?} {n}"); if n > 3 { assert_eq!(plan_of(&l), Some(p.0)); } } }
        assert_eq!(ids(&plan(groups(4), Plan::MainLeft, 2).unwrap()), ["g2", "g0", "g1", "g3"]);
        let Node::Split(s) = plan(groups(5), Plan::Tiled, 0).unwrap() else { panic!() }; assert!(!s.row && s.kids.len() == 2 && matches!(&s.kids[0], Node::Split(s) if s.kids.len() == 3));
    }
    #[test] fn spread_counts_what_is_within() {
        let mut n = row(vec![Node::Group(groups(1).remove(0)), row(groups(3).into_iter().map(Node::Group).collect(), true, Some(vec![80.0, 10.0, 10.0]))], true, Some(vec![90.0, 10.0])); spread(&mut n);
        let Node::Split(s) = n else { panic!() }; assert_eq!(s.sizes, [25.0, 75.0]); let Node::Split(s) = &s.kids[1] else { panic!() }; assert!(s.sizes.iter().all(|x| (x - 33.3).abs() < 0.1));
    }
    #[test] fn panes_go_round() { let mut n = plan(groups(4), Plan::Tiled, 0).unwrap(); turn(&mut n, 1); assert_eq!(ids(&n), ["g3", "g0", "g1", "g2"]); turn(&mut n, 3); assert_eq!(ids(&n), ["g0", "g1", "g2", "g3"]); }
    #[test] fn a_screen_is_told_again() {
        let v = |id: &str, t: &str| { let v = term::open(id, term::Size { cols: 20, rows: 9 }, &term::Look { scrollback: 100, cursor: alacritty_terminal::vte::ansi::CursorShape::Block, blink: false }); v.say(id, t); term::forget(id); v }; let said = "plain \x1b[1;31mred\x1b[0m\r\n\r\n\x1b[38;2;1;2;3;44mrgb\x1b[0m wide 漢字\r\nthis line is longer than twenty letters\r\n$ "; let a = v("t-told", said); let a = a.screen.lock(); let t = told(&a.term, 100);
        let b = v("t-again", &t); let b = b.screen.lock(); let l = |s: &term::Screen| (0..5).map(|r| (0..20).map(|c| { let x = &s.term.grid()[Line(r)][Column(c)]; (x.c, x.fg, x.bg, x.flags) }).collect::<Vec<_>>()).collect::<Vec<_>>(); assert_eq!(l(&a), l(&b), "{t:?}");
    }
}
