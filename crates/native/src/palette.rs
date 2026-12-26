//! One place to find things: open tabs, chats, commands, snippets, pages visited.
use crate::app::{Act, App, Field, SEARCH, TRASH};
use crate::font::{MEDIUM, REGULAR};
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::sheet::{Pen, Sheet};
use crate::theme::mix;
use crate::view::{field, mono};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

#[derive(Clone, Copy, PartialEq)] pub enum Mode { Tabs, Threads, Commands, Snippets, History, Projects, Clips }
use Mode::*;
const MODES: [(Mode, &str, &str); 5] = [(Tabs, "Tabs", "Search tabs…"), (Threads, "Threads", "Search inside all threads…"), (Commands, "Commands", "Type a command…"), (Snippets, "Snippets", "Search snippets… (Ctrl+Enter runs)"), (History, "History", "Search browser history…")];
const BACK: u32 = 2; const MODE: u32 = 10; const FIND: u32 = 1; const ROW: u32 = 100; // a row has two: itself, and its bin

#[derive(Clone)]
enum Run { Key(&'static str), Settings, NewWs, Mode(Mode), Tab(String, String), Ws(String), Snippet(usize), NewSnippet, Page(String), Forget, Thread(String), In(Option<String>), /** Something in the panel beside the chat. */ Beside(&'static str), Folder, NewProject(String), Clip(usize), /** The thread that shows goes to another project. */ Move, Goal, End }
struct Row { sub: String, was: (String, String), cwd: Option<String>, label: String, meta: String, code: bool, icon: &'static str, search: String, run: Run, del: Option<usize>, last: bool }
impl Row {
    fn new(label: impl Into<String>, icon: &'static str, run: Run) -> Row { let label = label.into(); Row { sub: String::new(), was: Default::default(), cwd: None, search: label.clone(), label, meta: String::new(), code: false, icon, run, del: None, last: false } }
    fn meta(mut self, m: impl Into<String>, code: bool) -> Row { (self.meta, self.code) = (m.into(), code); self }
}
/// How well the letters of `q` are found in `t`, in their order: less is better, none if they aren't.
pub fn score(q: &str, t: &str) -> Option<u32> {
    let (q, t): (Vec<char>, Vec<char>) = (q.to_lowercase().chars().collect(), t.to_lowercase().chars().collect());
    let (mut n, mut run, mut sum) = (0, 0, 0);
    for (i, c) in t.iter().enumerate() {
        if n == q.len() { break; }
        if *c == q[n] { n += 1; sum += if i == 0 || t[i - 1] == ' ' { 0 } else if run > 0 { 1 } else { 3 }; run += 1; } else { run = 0; }
    }
    (n == q.len()).then_some(sum)
}
const SNIPPETS: &str = "terminalvibe.snippets";
const FIRST: [(&str, &str); 8] = [("Git status", "git status"), ("Git log (graph)", "git log --oneline --graph --decorate -20"), ("Git pull", "git pull"), ("List files", "ls -la"), ("Disk usage", "df -h"), ("Docker containers", "docker ps"), ("npm install", "npm install"), ("npm run dev", "npm run dev")];
pub fn snippets() -> Vec<Value> { tv_core::store::json(SNIPPETS).and_then(|v| v.as_array().cloned()).unwrap_or_else(|| FIRST.iter().map(|s| json!({ "name": s.0, "cmd": s.1 })).collect()) }
pub fn keep(l: Vec<Value>) { tv_core::store::set_json(SNIPPETS, &Value::Array(l)); }
pub fn add_snippet(name: &str, cmd: &str) { let mut l = snippets(); l.push(json!({ "name": name, "cmd": cmd })); keep(l); }

pub struct Palette { mode: Mode, field: Field, all: Vec<Row>, list: Vec<usize>, sel: usize, top: i32, tall: i32, follow: bool, look_at: Option<Instant>, asked: u64, seeking: bool, /** The thread a project is looked for. */ goes: Option<String> }
impl Palette {
    pub fn new(a: &App, mode: Mode) -> Palette { let mut p = Palette { mode, field: Field::default(), all: vec![], list: vec![], sel: 0, top: 0, tall: 0, follow: false, look_at: None, asked: 0, seeking: false, goes: None }; p.gather(a); p }
    pub fn moving(a: &App, id: &str) -> Palette { let mut p = Palette::new(a, Projects); p.goes = Some(id.into()); let was = a.thread_dir(id); p.all.retain(|r| !matches!(&r.run, Run::NewProject(_)) && !matches!(&r.run, Run::In(d) if d.as_deref().unwrap_or("") == was)); if let Some(i) = p.all.iter().position(|r| matches!(&r.run, Run::In(None))) { let r = p.all.remove(i); let n = p.all.iter().filter(|r| matches!(&r.run, Run::In(_))).count(); p.all.insert(n, r); } p.look(); p }
    fn gather(&mut self, a: &App) {
        self.all = match self.mode {
            Tabs => a.model.ws.iter().flat_map(|w| w.tabs().into_iter().map(|t| Row::new(t.label(), if t.web() { "globe-hemisphere-west" } else { "terminal-window" }, Run::Tab(w.id.clone(), t.id.clone())).meta(w.label(), false)).collect::<Vec<_>>()).collect(),
            Threads => crate::shelf::found(a).into_iter().map(|t| Row { sub: t.2.clone(), was: (t.2, t.3.clone()), search: t.4, ..Row::new(t.1, "chat-circle-text", Run::Thread(t.0)).meta(t.3, false) }).collect(),
            Projects => {
                let mut l: Vec<Row> = crate::shelf::projects(a).into_iter().map(|d| { let n = crate::shelf::folder(&d); Row { sub: format!("Local · {d}"), search: format!("{n} {d}"), cwd: Some(d.clone()), ..Row::new(n, "folder", Run::In(Some(d))) } }).collect();
                l.insert(l.len().min(1), Row::new("No project", "selection", Run::In(None))); l.push(Row { last: true, ..Row::new("Choose folder…", "folder-plus", Run::Folder) });
                let d = a.model.now().and_then(|w| w.raw.get("cwd").and_then(Value::as_str)).unwrap_or("").trim_end_matches(['/', '\\']).to_owned(); let up = d.rfind(['/', '\\']).map_or(String::new(), |i| d[..i].to_owned());
                l.push(Row { last: true, sub: "Start a new Git repository from a name".into(), ..Row::new("New project", "folder-git", Run::NewProject(up)) }); l
            }
            Clips => crate::marks::clips().into_iter().enumerate().map(|(i, t)| { let one = t.split_whitespace().collect::<Vec<_>>().join(" "); let n = t.trim_end().lines().count(); Row { del: Some(i), search: one.chars().take(4000).collect(), ..Row::new(one.chars().take(200).collect::<String>(), "clipboard-text", Run::Clip(i)).meta(if n > 1 { format!("{n} lines") } else { String::new() }, false) } }).collect(),
            Commands => {
                let k = |l: &str, key: &'static str, i| Row::new(l, i, Run::Key(key)).meta(a.key_label(key), true);
                let streamer = format!("Streamer mode: {}", if a.set["streamer"]["enabled"] == true { "Turn off" } else { "Turn on" });
                let mut l = vec![k("New terminal", "newTerminal", "plus"), k("Close terminal", "closeTerminal", "x"), k("Split horizontal", "splitH", "columns"), k("Split vertical", "splitV", "rows"), k("New browser tab", "browserTab", "globe-hemisphere-west"), k("New chat", "newChat", "chats-circle"), k("Search in terminal", "search", "magnifying-glass"),
                    k("Go to tab…", "tabSearch", "browsers"), Row::new("Search all threads…", "chats-circle", Run::Mode(Threads)), Row::new("New chat in a project…", "folder-plus", Run::Mode(Projects)), k("Snippets…", "snippets", "lightning"), Row::new("Browser history…", "clock-counter-clockwise", Run::Mode(History)), k("Next tab", "nextTab", "arrow-right"), k("Move tab right", "moveTabRight", "arrow-line-right"),
                    k("Move tab left", "moveTabLeft", "arrow-left"), k("Previous tab", "prevTab", "arrow-left"), k("Next workspace", "nextWorkspace", "caret-double-down"), k("Previous workspace", "prevWorkspace", "caret-double-up"), k("Maximize / restore tab", "maximizeTab", "arrows-out"), k("Toggle sidebar", "toggleSidebar", "sidebar-simple"),
                    k("Switch profile…", "profiles", "user-switch"), Row::new("New workspace", "folder-plus", Run::NewWs), k(&streamer, "streamerMode", "eye-slash"), Row::new("Open settings", "gear", Run::Settings)];
                for (key, icon) in [("reopenTab", "arrow-counter-clockwise"), ("typeAll", "keyboard"), ("chatDetail", "list-checks"), ("paneNumbers", "list-ordered"), ("nextLayout", "layout-grid"), ("spreadPanes", "equal"), ("layoutColumns", "columns"), ("layoutRows", "rows"), ("layoutMainLeft", "sidebar-simple"), ("layoutMainTop", "square-split-vertical"), ("layoutTiled", "squares-four"), ("swapNext", "arrow-left-right"), ("swapPrev", "arrow-left-right"), ("rotatePanes", "arrows-clockwise"), ("prevPrompt", "arrow-up"), ("nextPrompt", "arrow-down-to-line"), ("copyOutput", "copy"), ("copyMode", "text-aa"), ("pasteHistory", "clipboard-text"), ("restartTerminal", "arrow-clockwise"), ("saveOutput", "download-simple"), ("logOutput", "file-text"), ("watchTalk", "bell"), ("watchHush", "bell"), ("nextAlert", "bell"), ("openWork", "git-diff"), ("reviewWork", "list-checks"), ("pickModel", "robot"), ("effortUp", "arrow-up-to-line"), ("effortDown", "arrow-down-to-line"), ("nextAccess", "shield"), ("shortcutList", "keyboard"), ("lastPane", "arrow-u-up-left"), ("lastTab", "arrow-u-up-left"), ("growLeft", "arrow-left-to-line"), ("growRight", "arrow-right-to-line"), ("growUp", "arrow-up-to-line"), ("growDown", "arrow-down-to-line")] { if let Some(s) = crate::SHORTCUTS.iter().find(|s| s.0 == key) { l.push(k(s.2, key, icon)); } }
                if a.active().is_some_and(|t| a.is_chat(&t) && a.can_move(&t)) { l.push(Row::new("Move thread to project…", "folder-open", Run::Move)); }
                if a.active().is_some_and(|t| a.is_chat(&t) && a.in_git(&t)) { l.push(Row::new("All changes of this branch", "git-branch", Run::Beside("start|6"))); }
                if a.active().is_some_and(|t| a.is_chat(&t)) { l.push(Row::new("What this chat changed", "git-diff", Run::Beside("start|3"))); l.push(Row::new("Files beside the chat", "folder", Run::Beside("start|1"))); l.push(Row::new("Browser beside the chat", "globe", Run::Beside("start|2"))); l.push(Row::new("Side chat", "chat-circle-dots", Run::Beside("start|0"))); l.push(Row::new("Open the chat's folder in…", "code", Run::Beside("about"))); l.push(Row::new("Set a goal for this chat…", "target", Run::Goal)); }
                if a.keeps_terms() { l.push(Row::new("Quit and end all terminals", "power", Run::End)); }
                l.extend(a.model.ws.iter().map(|w| Row::new(format!("Workspace: {}", w.label()), "squares-four", Run::Ws(w.id.clone()))));
                l
            }
            Snippets => {
                let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_owned();
                let mut l: Vec<Row> = snippets().iter().enumerate().map(|(i, v)| Row { del: Some(i), ..Row::new(s(v, "name"), "lightning", Run::Snippet(i)).meta(s(v, "cmd"), true) }).collect();
                l.push(Row { last: true, ..Row::new("New snippet…", "plus", Run::NewSnippet) }); l
            }
            History => {
                let h = crate::web::history(); let n = h.len();
                let mut l: Vec<Row> = h.iter().enumerate().map(|(i, v)| {
                    let (u, t) = (v["url"].as_str().unwrap_or(""), v["title"].as_str().unwrap_or(""));
                    let short = u.trim_start_matches("https://").trim_start_matches("http://"); let short = short.strip_prefix("www.").unwrap_or(short);
                    Row { del: Some(i), search: format!("{t} {u}"), ..Row::new(if t.is_empty() { u } else { t }, "clock-counter-clockwise", Run::Page(u.into())).meta(short, true) }
                }).collect();
                if n > 0 { l.push(Row { last: true, ..Row::new("Clear browsing history", "trash", Run::Forget).meta(format!("{n} entries"), false) }); }
                l
            }
        };
        self.look();
    }
    fn look(&mut self) {
        let q = &self.field.text;
        let mut l: Vec<(u32, usize)> = self.all.iter().enumerate().filter_map(|(i, r)| Some((if r.last { if !q.is_empty() && self.mode != Projects { return None; } 1_000_000_000 } else if q.is_empty() { 0 } else { score(q, &r.search)? }, i))).collect();
        if matches!(self.mode, History | Projects | Threads | Clips) { l.sort(); } else { l.sort_by_cached_key(|x| (x.0, self.all[x.1].label.to_lowercase(), x.1)); }
        self.list = l.into_iter().map(|x| x.1).collect(); (self.sel, self.top) = (0, 0);
    }
    fn to(&mut self, a: &App, m: Mode) { self.mode = m; self.gather(a); self.seek(); }
    /// The chats' own words are searched a moment after the last key.
    fn seek(&mut self) { self.asked += 1; self.look_at = None; self.seeking = false; if self.mode != Threads { return; } if self.field.text.trim().is_empty() { self.hits(&Value::Null); } else { self.seeking = true; self.look_at = Some(Instant::now() + Duration::from_millis(120)); } }
    fn hits(&mut self, v: &Value) {
        for r in &mut self.all { let Run::Thread(id) = &r.run else { continue }; let h = v.as_array().and_then(|l| l.iter().find(|h| h["id"] == id.as_str())); (r.sub, r.meta) = match h { Some(h) => { let n = h["matches"].as_u64().unwrap_or(1); (format!("{}: {}", match h["role"].as_str() { Some("user") => "You", Some("assistant") => "Reply", Some("tool") => "Tool", Some("thinking") => "Thought", Some("event") => "Event", _ => "Match" }, h["snippet"].as_str().unwrap_or("")), format!("{} · {}", if n >= 99 { "99+".into() } else { n.to_string() }, r.was.1)) } None => r.was.clone() }; }
        let q = self.field.text.clone(); let mut l: Vec<(u32, usize)> = self.all.iter().enumerate().filter_map(|(i, r)| { let s = if q.is_empty() { Some(0) } else { score(&q, &r.search) }; let hit = r.meta != r.was.1; match (hit, s) { (true, s) => Some((s.unwrap_or(50).min(50), i)), (_, Some(s)) => Some((s, i)), _ => None } }).collect(); l.sort(); self.list = l.into_iter().map(|x| x.1).collect(); (self.sel, self.top) = (0, 0);
    }
    fn pick(&mut self, a: &mut App, i: usize, ctrl: bool) -> bool {
        let Some(run) = self.list.get(i).map(|i| self.all[*i].run.clone()) else { return true };
        match run {
            Run::Key(k) => { a.shortcut(k); } Run::Beside(k) => if let Some(t) = a.active() { let h = a.panel_host(&t); if k == "about" { a.about_menu(&t); } else { a.beside_does(&h, k, None); } }, Run::Settings => a.click(crate::app::Hit::Settings, 1), Run::NewWs => a.act(Act::NewWs(None), false),
            Run::Mode(m) => { self.field = Field::default(); self.to(a, m); return true; }
            Run::Tab(w, t) => { a.go(&w); a.focus(&t); } Run::Ws(w) => a.go(&w),
            Run::Snippet(i) => if let (Some(c), Some((t, _))) = (snippets().get(i).and_then(|s| s["cmd"].as_str().map(str::to_owned)), a.active_tv()) { a.pasted(&t, &c); if ctrl { a.send(&t, b"\r"); } },
            Run::Clip(i) => if let Some(t) = crate::marks::clips().get(i) { let to = a.active().map(|t| if a.is_chat(&t) { format!("chat:{t}") } else if a.web.page(&t).is_some() { format!("page:{t}") } else { t }); if let Some(to) = to { crate::app::tell_paste(to, t.clone()); } },
            Run::NewSnippet => a.prompt("Snippet name", "", Act::SnippetName),
            Run::Page(u) => match a.active().filter(|t| a.web.page(t).is_some()) { Some(t) => a.navigate(&t, &u), None => a.new_web(None, &u, None) },
            Run::Forget => a.act(Act::Forget, false), Run::Thread(id) => { a.open_thread(&id); let q = self.field.text.trim().to_owned(); if self.mode == Threads && !q.is_empty() { a.find_there(q); } } Run::In(d) => match self.goes.take() { Some(id) => a.move_thread(&id, d.as_deref().unwrap_or("")), None => { a.chat_in(d); } }, Run::Folder => crate::files::choose(match self.goes.take() { Some(id) => crate::ask::File::Move(id), None => crate::ask::File::Project }),
            Run::End => { a.end_all = true; a.ask_quit(); }
            Run::Goal => if let Some(id) = a.active() { a.goal_ask(&id); },
            Run::Move => if let Some(id) = a.active() { let p = Palette::moving(a, &id); *self = p; return true; },
            Run::NewProject(up) => { let h = tv_core::util::show(&tv_core::util::home()); let d = if up.is_empty() { "~".into() } else { up.strip_prefix(&h).map_or(up.clone(), |r| format!("~{r}")) }; a.ask_line(crate::ask::Dialog { mark: icon("folder-simple-plus"), hold: "name", hint: format!("in {d}"), need: true, ok: "Create", ..crate::ask::Dialog::line("New project", "", Act::NewProject(up)) }); }
        }
        false
    }
    fn drop(&mut self, a: &App, i: usize) {
        let Some(n) = self.list.get(i).and_then(|i| self.all[*i].del) else { return };
        if self.mode == Clips { crate::marks::unclip(n); } else if self.mode == Snippets { let mut l = snippets(); l.remove(n); keep(l); } else { let mut l = crate::web::history(); if n < l.len() { l.remove(n); } crate::web::save_history(l); }
        self.gather(a);
    }
}
impl Sheet for Palette {
    fn cursor(&self, _a: &App, p: u32) -> u8 { match p { 0 => 2, FIND => 1, _ => 0 } }
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (t, k, z) = (p.t.clone(), p.k, |v| p.z(v)); let (sw, sh) = a.size;
        cv.frost(0.533);
        a.hits.push((Rect::new(0, 0, sw, sh), crate::app::Hit::Outside));
        let one = p.one();
        let pro = self.mode == Projects; let lead = if pro { z(24.0) } else { 0 };
        let h = |r: &Row| if !r.sub.is_empty() { z(48.0) } else if pro { z(36.0) } else if r.del.is_some() { z(36.0) } else { z(34.0) };
        let rows: i32 = self.list.iter().map(|i| h(&self.all[*i])).sum::<i32>() + lead;
        let room = if self.list.is_empty() { z(96.0) } else { (rows + z(12.0)).min(sh * 48 / 100) };
        let w = z(if pro { 576.0 } else { 640.0 }).min(sw - z(24.0)).max(1);
        let r = Rect::new((sw - w) / 2, sh * 14 / 100, w, z(if pro { 52.0 } else { 86.0 }) + 2 * one + room + z(36.0));
         cv.round(r, 19.0 * k, t.bg, 1.0, 4.0);
        let was = cv.clip; cv.clip = r.cut(&was);
        a.hits.push((r, crate::app::Hit::Sheet(0)));
        let picked = mix(t.bg, t.fg, 0.085);
        // Where to look.
        let mut mx = r.x + z(12.0); let my = r.y + z(56.0);
        for (i, (mode, l, _)) in MODES.iter().enumerate().filter(|_| !pro) {
            let lw = cv.width(l, MEDIUM, 12.5 * k); let b = Rect::new(mx, my, lw + z(20.0), z(26.0)); mx += b.w + z(4.0); let part = MODE + i as u32; let on = *mode == self.mode;
            if on { cv.round(b, 9.5 * k, mix(t.bg, t.fg, 0.11), 1.0, 4.0); } else if p.on(part) { cv.round(b, 9.5 * k, t.hover, 1.0, 4.0); }
            cv.text(b.x + z(10.0), b.y + z(17.4), l, MEDIUM, 12.5 * k, if on || p.on(part) { t.fg } else { t.muted });
            a.hits.push((b, crate::app::Hit::Sheet(part)));
        }
        let y = r.y + one;
        cv.icon(r.x as f32 + if pro { 29.0 } else { 25.0 } * k, y as f32 + if pro { 26.0 } else { 27.0 } * k, if pro { icon("arrow-left") } else { SEARCH }, 16.0 * k, if pro && p.on(BACK) { t.fg } else { t.dim }, false);
        let (x, fw) = (r.x + z(if pro { 51.0 } else { 43.0 }), r.w - z(if pro { 68.0 } else { 60.0 }));
        if self.field.text.is_empty() { cv.text(x, y + z(31.0), MODES.iter().find(|m| m.0 == self.mode).map_or(if self.goes.is_some() { "Move the thread to…" } else if self.mode == Clips { "Paste something copied before…" } else { "Search projects…" }, |m| m.2), REGULAR, 14.0 * k, t.dim); }
        field(cv, &self.field, x, y + z(31.0), fw, 14.0 * k, &t, k);
        a.hits.push((Rect::new(r.x, y, r.w, z(52.0)), crate::app::Hit::Sheet(FIND)));
        if pro { a.hits.push((Rect::new(r.x + z(17.0), y + z(14.0), z(24.0), z(24.0)), crate::app::Hit::Sheet(BACK))); } else { cv.fill(Rect::new(r.x, r.y + z(52.0) - one, r.w, one), t.line); }
        let list = Rect::new(r.x + one, r.y + one + z(if pro { 52.0 } else { 86.0 }), r.w - 2 * one, room);
        self.tall = (rows + z(12.0) - room).max(0);
        if std::mem::take(&mut self.follow) { let at: i32 = self.list[..self.sel.min(self.list.len())].iter().map(|i| h(&self.all[*i])).sum::<i32>() + lead; let n = self.list.get(self.sel).map_or(0, |i| h(&self.all[*i])); if self.sel == 0 { self.top = 0; } else if at + z(6.0) < self.top { self.top = at + z(6.0); } else if at + n + z(6.0) > self.top + room { self.top = at + n + z(6.0) - room; } }
        self.top = self.top.clamp(0, self.tall);
        if self.list.is_empty() {
            let l = if self.mode == Threads && self.seeking { "Searching threads…" } else if !self.field.text.is_empty() { "No matches. Try a different search or category." } else { match self.mode { Tabs => "No open tabs. Open a terminal to get started.", Threads => "No threads yet.", Clips => "Nothing was copied here yet.", _ => "Nothing here yet." } };
            let lw = cv.width(l, REGULAR, 13.0 * k); cv.text(r.x + (r.w - lw) / 2, list.y + z(52.0), l, REGULAR, 13.0 * k, t.dim);
        }
        let all = cv.clip; cv.clip = list.cut(&all);
        let mut y = list.y + z(6.0) - self.top; if pro { cv.text(list.x + z(16.0), y + z(15.6), "Projects", REGULAR, 12.0 * k, t.dim); y += lead; }
        for (n, i) in self.list.iter().enumerate() {
            let row = &self.all[*i];
            let b = Rect::new(list.x + z(6.0), y, list.w - z(12.0) - if self.tall > 0 { z(6.0) } else { 0 }, h(row)); y += b.h;
            if b.y + b.h < list.y || b.y > list.y + list.h { continue; }
            let on = n == self.sel; let mid = b.y + b.h / 2;
            if on { cv.round(b, 10.0 * k, picked, 1.0, 4.0); }
            a.hits.push((b.cut(&cv.clip), crate::app::Hit::Sheet(ROW + 2 * n as u32)));
            let (cwd, ic) = (row.cwd.clone(), row.icon); let pic = cwd.and_then(|d| a.project_icon(&d)); let n = z(15.0); let q = Rect::new(b.x + z(10.0), mid - n / 2, n, n);
            if !pic.is_some_and(|v| a.pics.get(&v, n, n).map(|p| cv.picture(q, p, 6.0 * k, 4.0, 1.0)).is_some()) { cv.icon(b.x as f32 + 17.5 * k, mid as f32, icon(ic), 15.0 * k, if on { t.fg } else { t.dim }, false); }
            let mut right = b.x + b.w - z(10.0);
            if row.del.is_some() {
                let d = Rect::new(right - z(26.0), mid - z(13.0), z(26.0), z(26.0)); let part = ROW + 2 * n as u32 + 1;
                if on || p.on(part) { if p.on(part) { cv.round(d, 10.0 * k, mix(picked, t.error, 0.14), 1.0, 4.0); } cv.icon(d.x as f32 + 13.0 * k, d.y as f32 + 13.0 * k, TRASH, 14.0 * k, if p.on(part) { t.error } else { t.fg }, false); a.hits.push((d.cut(&cv.clip), crate::app::Hit::Sheet(part))); }
                right -= z(36.0);
            }
            let most = b.w * if row.code { 36 } else { 45 } / 100; let sz = 12.0 * k;
            if row.code && !row.meta.is_empty() && row.meta.chars().count() < 24 && (row.meta.contains('+') || row.meta.chars().count() < 4) && self.mode == Commands {
                // Each key has its cap.
                for l in row.meta.split('+').rev() { let l = if l.is_empty() { "+" } else { l }; let kw = cv.width(l, MEDIUM, 10.5 * k); let q = Rect::new(right - (kw + z(10.0)).max(z(20.0)), mid - z(10.0), (kw + z(10.0)).max(z(20.0)), z(20.0)); cv.round(q, 6.0 * k, mix(t.bg, t.fg, if on { 0.15 } else { 0.08 }), 1.0, 4.0); cv.text(q.x + (q.w - kw) / 2, mid + z(3.8), l, MEDIUM, 10.5 * k, t.muted); right = q.x - z(3.0); }
            } else if row.code {
                let one = 7.2 * k; let n = row.meta.chars().count() as f32 * one;
                let l = if n as i32 > most { crate::view::cut_to(&row.meta, (most as f32 / one) as usize) } else { row.meta.clone() };
                let mw = (l.chars().count() as f32 * one).ceil() as i32; mono(cv, right - mw, mid + z(4.2), mw + 1, &l, sz, t.dim); right -= mw;
            } else { let mw = cv.width(&row.meta, REGULAR, sz).min(most); cv.fit(right - mw, mid + z(4.2), mw + 1, &row.meta, REGULAR, sz, t.dim); right -= mw; }
            let x = b.x + z(if pro { 34.0 } else { 35.0 }); let up = if row.sub.is_empty() { 0 } else { z(8.0) }; cv.fit(x, mid + z(4.6) - up, right - z(10.0) - x, &row.label, REGULAR, 13.0 * k, t.fg); if up > 0 { cv.fit(x, mid + z(14.2), right - z(10.0) - x, &row.sub, REGULAR, 12.0 * k, t.dim); }
        }
        cv.reel(list, self.top, 0, 0); p.bar(cv, list, self.top, self.tall);
        let f = Rect::new(r.x, list.y + list.h, r.w, r.y + r.h - list.y - list.h); cv.clip = f.cut(&all); cv.round(r, 19.0 * k, mix(t.bg, t.fg, 0.06), 1.0, 4.0); cv.clip = all;
        cv.fill(Rect { h: one, ..f }, t.line);
        let key = |cv: &mut Canvas, x: i32, l: &str| { let kw = (l.chars().count() as f32 * 6.6 * k) as i32 + z(12.0).max(z(20.0) - (l.chars().count() as f32 * 6.6 * k) as i32); let b = Rect::new(x, f.y + z(9.0), kw, z(20.0)); cv.round(b, 6.0 * k, mix(t.bg, t.fg, 0.1), 1.0, 4.0); cv.frame(b, 6.0 * k, k, t.border); mono(cv, x + (kw - (l.chars().count() as f32 * 6.6 * k) as i32) / 2, b.y + z(13.8), kw, l, 11.0 * k, t.muted); kw };
        let (base, sz) = (f.y + z(23.2), 12.0 * k);
        let mut x = f.x + z(16.0);
        x += key(cv, x, "↑") + z(6.0); x += key(cv, x, "↓") + z(6.0); x += cv.text(x, base, "Navigate", REGULAR, sz, t.dim) + z(6.0); x += key(cv, x, "Enter") + z(9.0); cv.text(x, base, if pro { "Select" } else if self.mode == Clips { "Paste" } else { "Open" }, REGULAR, sz, t.dim);
        let cw = cv.width("Close", REGULAR, sz); let x = f.x + f.w - z(16.0) - cw; cv.text(x, base, "Close", REGULAR, sz, t.dim); key(cv, x - z(6.0) - z(31.8), "Esc");
        cv.clip = was; p.edge(cv, r);
    }
    fn click(&mut self, a: &mut App, part: u32, _n: u8) -> bool {
        match part { BACK => false, MODE..=14 => { self.to(a, MODES[(part - MODE) as usize].0); true } ROW.. if (part - ROW) % 2 == 1 => { self.drop(a, ((part - ROW) / 2) as usize); true } ROW.. => { let c = a.mods.control_key(); self.pick(a, ((part - ROW) / 2) as usize, c) } _ => true }
    }
    fn hover(&mut self, _a: &mut App, part: u32) { if part >= ROW { self.sel = ((part - ROW) / 2) as usize; } }
    fn wheel(&mut self, _a: &mut App, by: i32) { self.top = (self.top - by).clamp(0, self.tall); }
    fn typing(&mut self) -> Option<&mut Field> { Some(&mut self.field) }
    fn text(&mut self, _a: &mut App, t: &str) { self.field.put(t); self.look(); self.seek(); }
    fn key(&mut self, a: &mut App, e: &KeyEvent, m: ModifiersState) -> bool {
        match &e.logical_key {
            Key::Named(NamedKey::Escape) => return false,
            Key::Named(NamedKey::ArrowDown) => { self.sel = (self.sel + 1).min(self.list.len().saturating_sub(1)); self.follow = true; }
            Key::Named(NamedKey::ArrowUp) => { self.sel = self.sel.saturating_sub(1); self.follow = true; }
            Key::Named(NamedKey::Enter) => return self.pick(a, self.sel, m.control_key()),
            Key::Named(NamedKey::Tab) if self.mode != Projects => { let i = MODES.iter().position(|x| x.0 == self.mode).unwrap(); self.to(a, MODES[(i + if m.shift_key() { 4 } else { 1 }) % 5].0); }
            _ => { if self.mode != Projects { for (n, mode) in [("tabSearch", Tabs), ("commandPalette", Commands), ("snippets", Snippets)] { if a.is_key(e, n) { self.to(a, mode); return true; } } } let was = self.field.text.clone(); self.field.key(e, m); if was != self.field.text { self.look(); self.seek(); } }
        }
        true
    }
    fn tick(&mut self, a: &mut App, now: Instant) -> Option<Instant> {
        let t = self.look_at?; if t > now { return Some(t); } self.look_at = None; let (n, q) = (self.asked, self.field.text.trim().to_owned()); let ids: Vec<String> = self.all.iter().filter_map(|r| if let Run::Thread(i) = &r.run { Some(i.clone()) } else { None }).collect(); let _ = a;
        crate::sheet::ask("found", move || json!({ "n": n, "v": tv_core::threads::search(&q, &json!(ids)) })); None
    }
    fn told(&mut self, _a: &mut App, what: &str, v: Value) { if what == "found" && self.mode == Threads && v["n"] == self.asked { self.seeking = false; self.hits(&v["v"]); } }
    fn tip(&self, _a: &App, part: u32) -> Option<String> { (part >= ROW && (part - ROW) % 2 == 1).then(|| if self.mode == Snippets { "Delete snippet" } else { "Remove from history" }.into()) }
}
#[cfg(test)]
mod tests {
    use super::score;
    #[test] fn fuzzy() { assert_eq!(score("gs", "Git status"), Some(0)); assert_eq!(score("git", "Git status"), Some(2)); assert_eq!(score("xz", "Git"), None); assert!(score("st", "Git status") < score("ts", "Git status").or(Some(99))); }
}
