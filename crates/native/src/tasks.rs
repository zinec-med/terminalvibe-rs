//! The task manager: what runs in the terminals, by workspace, with its processor time, memory and ports.
use crate::ask::Dialog;
use crate::menu::{Item, Menu};
use crate::app::{Act, App, Field, Hit, CLOSE, OUT, SEARCH, TERMINAL};
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::paint::{Canvas, Rect};
use crate::sheet::{ask, Pen, Sheet};
use crate::theme::{hex, mix, Rgb};
use crate::view::mono;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};
use tv_core::{chat, tasks, terms};
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

const POLL: Duration = Duration::from_millis(1500);
const HISTORY: usize = 40; // 60 s
const AGENTS: [&str; 13] = ["claude", "codex", "gemini", "agy", "opencode", "cursor-agent", "copilot", "amp", "qwen", "aider", "zcode", "goose", "crush"];
// The parts. A row has four: itself, open its port, go to its tab, end it.
const DONE: u32 = 1; const FIND: u32 = 2; const KIND: u32 = 10; const VIEW: u32 = 20; const SORT: u32 = 30; const GROUP: u32 = 1000; const ROW: u32 = 10_000;

#[derive(Clone)]
struct Task { key: String, term: String, name: String, command: String, pid: i64, cpu: f64, mem: u64, kids: u64, ports: Vec<(u64, String)>, own: bool }
impl Task {
    fn of(v: &Value) -> Task {
        let s = |k: &str| v[k].as_str().unwrap_or("").to_owned();
        Task { key: s("key"), term: s("termId"), name: s("name"), command: s("command"), pid: v["pid"].as_i64().unwrap_or(0), cpu: v["cpu"].as_f64().unwrap_or(0.0), mem: v["mem"].as_u64().unwrap_or(0), kids: v["children"].as_u64().unwrap_or(0),
            ports: v["ports"].as_array().into_iter().flatten().map(|p| (p["port"].as_u64().unwrap_or(0), p["url"].as_str().unwrap_or("").into())).collect(), own: v["self"] == true }
    }
}
/// Where a process belongs: the group's id and name, its tab's name, and whether there is a tab to go to.
struct Place { ws: String, label: String, tab: String, real: bool }
fn place(a: &App, term: &str) -> Place {
    for w in &a.model.ws {
        let label = w.raw.get("label").and_then(Value::as_str).unwrap_or("Workspace").to_owned();
        if let Some(t) = w.tab(term) { return Place { ws: w.id.clone(), label, tab: t.label().into(), real: true }; }
        if w.id == term { return Place { ws: w.id.clone(), label, tab: "Chat".into(), real: true }; }
    }
    let (ws, label, tab) = if term == "app" { ("tm:app", "TerminalVibe", "App") } else { ("tm:background", "Background", "Terminal closed") };
    Place { ws: ws.into(), label: label.into(), tab: tab.into(), real: false }
}
#[derive(Default)]
pub struct Tasks {
    list: Option<Vec<Task>>, cpu: f64, used: u64, total: u64, find: Field, kind: u32, graph: bool, by_cpu: bool, sel: Option<String>, folded: HashSet<String>, note: String, busy: bool, next: Option<Instant>, top: i32, tall: i32, follow: bool, still: Option<Instant>,
    past: VecDeque<HashMap<String, f64>>, sys: VecDeque<(f64, f64, f64)>, colours: HashMap<String, Rgb>,
    rows: Vec<String>, groups: Vec<String>,
}
fn roots() -> Vec<tasks::Root> { [terms::roots(), chat::roots()].concat() }
/// What takes the most of it in our terminals and chats.
pub fn most() -> Value { let v = tasks::list(roots()); v["tasks"].as_array().into_iter().flatten().filter(|t| t["self"] != true).max_by_key(|t| t["mem"].as_u64().unwrap_or(0)).cloned().unwrap_or_default() }
pub fn memory(b: u64) -> String { let m = b as f64 / 1048576.0; if m >= 1024.0 { format!("{:.1} GB", m / 1024.0) } else { format!("{m:.0} MB") } }
fn percent(c: f64) -> String { if c < 0.1 { "0%".into() } else if c < 10.0 { format!("{c:.1}%") } else { format!("{c:.0}%") } }
/// Colours far from each other, one after the other.
fn hue(i: usize) -> Rgb {
    let (h, s, l) = ((i as f64 * 137.508) % 360.0, 0.65, 0.6 - (i / 24) as f64 * 0.08);
    let a = s * f64::min(l, 1.0 - l);
    let f = |n: f64| { let k = (n + h / 30.0) % 12.0; (255.0 * (l - a * (-1f64).max((k - 3.0).min(9.0 - k).min(1.0)))).round() as u32 };
    f(0.0) << 16 | f(8.0) << 8 | f(4.0)
}
fn parts(c: Rgb) -> [f64; 3] { [16, 8, 0].map(|s| (c >> s & 255) as f64) }
fn near(a: Rgb, b: Rgb) -> bool { let (a, b) = (parts(a), parts(b)); (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt() < 80.0 }
fn vivid(c: Rgb) -> bool { let p = parts(c); let (lo, hi) = (p.iter().copied().fold(255.0, f64::min), p.iter().copied().fold(0.0, f64::max)); hi > 90.0 && hi - lo > 50.0 }
/// Boxes as big as their values, close to square (a squarified treemap), in rows along the short side.
fn squares(l: &[f64], r: (f64, f64, f64, f64)) -> Vec<(f64, f64, f64, f64)> {
    let ((mut x, mut y, mut w, mut h), all) = (r, l.iter().sum::<f64>());
    if all <= 0.0 || w <= 0.0 || h <= 0.0 { return vec![(x, y, 0.0, 0.0); l.len()]; }
    let a: Vec<f64> = l.iter().map(|v| v * w * h / all).collect();
    let worst = |row: &[f64], side: f64| { let s: f64 = row.iter().sum(); row.iter().map(|i| (side * side * i / (s * s)).max(s * s / (side * side * i))).fold(0.0, f64::max) };
    let (mut out, mut from) = (vec![], 0);
    while from < a.len() {
        let side = w.min(h); let mut to = from + 1;
        while to < a.len() && worst(&a[from..=to], side) <= worst(&a[from..to], side) { to += 1; }
        let s: f64 = a[from..to].iter().sum();
        if w >= h { let rw = s / h; let mut yy = y; for i in &a[from..to] { out.push((x, yy, rw, i / rw)); yy += i / rw; } x += rw; w = (w - rw).max(1e-6); }
        else { let rh = s / w; let mut xx = x; for i in &a[from..to] { out.push((xx, y, i / rh, rh)); xx += i / rh; } y += rh; h = (h - rh).max(1e-6); }
        from = to;
    }
    out
}

impl Tasks {
    pub fn new() -> Tasks { Tasks { next: Some(Instant::now()), ..Default::default() } }
    fn load(&mut self) { if !self.busy { self.busy = true; ask("tasks", || tasks::list(roots())); } }
    fn colour(&mut self, key: &str, name: &str) -> Rgb {
        if let Some(c) = self.colours.get(key) { return *c; }
        let used: Vec<Rgb> = self.colours.values().copied().collect();
        let c = crate::logos::brand(name).and_then(hex).filter(|c| vivid(*c) && !used.iter().any(|u| near(*u, *c)))
            .or_else(|| (0..96).map(hue).find(|c| !used.iter().any(|u| near(*u, *c)))).or_else(|| (96..400).map(hue).find(|c| !used.contains(c))).unwrap_or(0x8888ff);
        self.colours.insert(key.into(), c); c
    }
    /// What the filter leaves, with where it belongs.
    fn shown(&self, a: &App) -> Vec<(Task, Place)> {
        let q = self.find.text.trim().to_lowercase();
        self.list.iter().flatten().map(|t| (t.clone(), place(a, &t.term))).filter(|(t, p)| (self.kind != 1 || !t.ports.is_empty()) && (self.kind != 2 || AGENTS.contains(&t.name.to_lowercase().as_str()))
            && (q.is_empty() || format!("{} {} {} {} {}", t.name, t.command, t.pid, t.ports.iter().map(|p| p.0.to_string()).collect::<Vec<_>>().join(" "), p.tab).to_lowercase().contains(&q))).collect()
    }
    fn task(&self, key: &str) -> Option<Task> { self.list.iter().flatten().find(|t| t.key == key).cloned() }
    fn go(&self, a: &mut App, t: &Task) -> bool {
        let p = place(a, &t.term);
        if !p.real { return true; }
        a.sheet = None; a.go(&p.ws); if t.term != p.ws { a.focus(&t.term); }
        false
    }
    fn open(&self, a: &mut App, t: &Task) -> bool { let Some(p) = t.ports.first() else { return self.go(a, t) }; a.new_web(None, &p.1, None); false }
    fn end(&self, a: &mut App, t: &Task) {
        if t.own { return; }
        let kids = match t.kids { 0 => String::new(), 1 => " and 1 child process".into(), n => format!(" and {n} child processes") };
        a.dialog = Some(Dialog { ready: true, label: format!("End {} (PID {}){kids}?", t.name, t.pid), ok: "End process", danger: true, act: Act::Sheet(format!("end:{}", t.key)), ..Default::default() });
    }
    /// The three small charts: the whole computer's processor and memory, and what runs here.
    fn ribbon(&self, a: &App, cv: &mut Canvas, p: &Pen, r: Rect) {
        let (t, k, z) = (&p.t, p.k, |v| p.z(v));
        cv.fill(r, mix(t.bg, t.fg, 0.03)); cv.fill(Rect { y: r.y + r.h - p.one(), h: p.one(), ..r }, t.line);
        let live = self.list.iter().flatten();
        let (cpu, mem, n, ports) = live.fold((0.0, 0, 0, 0), |s, t| (s.0 + t.cpu, s.1 + t.mem, s.2 + 1, s.3 + t.ports.len()));
        let known = self.list.is_some();
        let dash = |s: String| if known { s } else { "–".into() };
        let wide = [r.w as f32 / 2.85, r.w as f32 / 2.85, r.w as f32 * 0.85 / 2.85];
        let pct = if self.total > 0 { format!("{:.0}% · ", self.used as f64 / self.total as f64 * 100.0) } else { String::new() };
        let cells = [("CPU", dash(percent(self.cpu)), format!("TerminalVibe {}", dash(percent(cpu))), t.palette[4]), ("Memory", dash(memory(self.used)), format!("{pct}TerminalVibe {}", dash(memory(mem))), t.palette[2]),
            ("Processes", n.to_string(), format!("{ports} port{} · {}", if ports == 1 { "" } else { "s" }, if n > 0 { "active" } else { "idle" }), t.palette[6])];
        let mut x = r.x as f32;
        for (i, (label, value, sub, c)) in cells.into_iter().enumerate() {
            let cell = Rect::new(x as i32, r.y, wide[i] as i32, r.h);
            if i > 0 { cv.fill(Rect { w: p.one(), h: r.h - p.one(), ..cell }, t.line); }
            let (left, right) = (cell.x + z(if i == 0 { 20.0 } else { 16.0 }), cell.x + cell.w - z(if i == 2 { 20.0 } else { 16.0 }));
            let sw = if a.size.0 < z(600.0) { 0 } else { z(match (a.size.0 < z(760.0), i) { (true, 2) => 48.0, (true, _) => 64.0, (_, 2) => 72.0, _ => 108.0 }) };
            let lw = cv.text(left, r.y + z(25.0), label, MEDIUM, 11.5 * k, t.muted);
            cv.text(left + lw + z(6.0), r.y + z(25.0), &value, SEMIBOLD, 14.0 * k, t.fg);
            cv.fit(left, r.y + z(47.0), right - left - sw - z(12.0), &sub, REGULAR, 11.0 * k, t.dim);
            if sw > 0 {
                let vals: Vec<f64> = self.sys.iter().map(|s| [s.0, s.1, s.2][i]).collect();
                let most = if i == 1 { 100.0 } else { (vals.iter().copied().fold(25.0, f64::max) * 1.15).min(100.0) };
                spark(cv, Rect::new(right - sw, r.y + z(13.5), sw, z(36.0)), &vals, most, c, i == 2 && n == 0 && vals.iter().all(|v| *v <= 0.0), p);
            }
            x += wide[i];
        }
    }
    fn list(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, r: Rect, shown: Vec<(Task, Place)>) {
        let (t, k, z) = (&p.t, p.k, |v| p.z(v));
        let narrow = a.size.0 < z(760.0);
        let (gap, wc, wm, wp) = if narrow { (z(8.0), z(52.0), z(72.0), 0) } else { (z(12.0), z(64.0), z(168.0), z(88.0)) };
        let right = r.x + r.w - z(16.0);
        let port_x = right - z(92.0) - gap - wp; let mem_r = port_x - gap; let cpu_r = mem_r - wm - gap;
        // The names of the columns.
        let base = r.y + z(20.0);
        cv.text(r.x + z(64.0), base, "Name", REGULAR, 11.5 * k, t.dim);
        for (i, (l, at, w)) in [("Memory", mem_r, wm), ("CPU", cpu_r, wc)].into_iter().enumerate() {
            let part = SORT + i as u32; let on = self.by_cpu == (i == 1);
            p.end(cv, at, base, l, REGULAR, 11.5, if on || p.on(part) { t.fg } else { t.dim }); a.hits.push((Rect::new(at - w, r.y, w, z(32.0)), Hit::Sheet(part)));
        }
        if !narrow { cv.text(port_x, base, "Port", REGULAR, 11.5 * k, t.dim); }
        cv.fill(Rect::new(r.x, r.y + z(32.0) - p.one(), r.w, p.one()), t.line);
        let r = Rect { y: r.y + z(32.0), h: r.h - z(32.0), ..r };
        let mut groups: Vec<(String, String, bool, Vec<(Task, Place)>)> = vec![];
        for x in shown { match groups.iter_mut().find(|g| g.0 == x.1.ws) { Some(g) => g.3.push(x), None => groups.push((x.1.ws.clone(), x.1.label.clone(), x.1.real, vec![x])) } }
        let most = groups.iter().flat_map(|g| &g.3).map(|x| x.0.mem).max().unwrap_or(1).max(1);
        let was = cv.clip; cv.clip = r.cut(&was);
        let mut y = r.y + z(4.0) - self.top;
        for (id, label, real, mut rows) in groups {
            let closed = self.folded.contains(&id) && self.find.text.trim().is_empty();
            if self.by_cpu { rows.sort_by(|a, b| b.0.cpu.total_cmp(&a.0.cpu)); } else { rows.sort_by_key(|x| std::cmp::Reverse(x.0.mem)); }
            y += z(4.0);
            let part = GROUP + self.groups.len() as u32; self.groups.push(id.clone());
            let b = Rect::new(r.x + z(8.0), y, r.w - z(16.0), z(32.0));
            if p.on(part) { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); }
            cv.icon(b.x as f32 + 17.0 * k, b.y as f32 + 16.0 * k, icon(if closed { "caret-right" } else { "caret-down" }), 14.0 * k, t.muted, false);
            let mut x = b.x + z(32.0);
            if !real { cv.icon(x as f32 + 7.0 * k, b.y as f32 + 16.0 * k, icon(if id == "tm:app" { "terminal-window" } else { "clock" }), 14.0 * k, t.muted, false); x += z(22.0); }
            cv.fit(x, b.y + z(20.6), cpu_r - x, &label, MEDIUM, 13.0 * k, t.fg);
            p.end(cv, mem_r, b.y + z(20.0), &memory(rows.iter().map(|x| x.0.mem).sum()), REGULAR, 12.0, t.muted);
            a.hits.push((b.cut(&cv.clip), Hit::Sheet(part)));
            y += z(32.0);
            if closed { continue; }
            for (task, at) in rows {
                let part = ROW + 4 * self.rows.len() as u32; self.rows.push(task.key.clone());
                if self.sel.is_none() { self.sel = Some(task.key.clone()); }
                let on = self.sel.as_ref() == Some(&task.key);
                let b = Rect::new(r.x + z(28.0), y, r.w - z(36.0), z(40.0));
                if on && std::mem::take(&mut self.follow) { let d = if b.y < r.y { b.y - r.y - z(40.0) } else if b.y + b.h > r.y + r.h { b.y + b.h - r.y - r.h + z(8.0) } else { 0 }; if d != 0 { self.top += d; a.all = true; self.next.get_or_insert(Instant::now()); } }
                y += b.h;
                if b.y + b.h < r.y || b.y > r.y + r.h { continue; }
                if on { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); }
                a.hits.push((b.cut(&cv.clip), Hit::Sheet(part)));
                logo(a, cv, p, b.x + z(12.0), b.y + z(12.0), &task.name);
                let (x, mid, room) = (b.x + z(44.0), b.y + z(24.6), cpu_r - wc - gap - b.x - z(44.0));
                let nw = cv.width(&task.name, MEDIUM, 13.0 * k).min(room * 6 / 10); cv.fit(x, mid, nw + 1, &task.name, MEDIUM, 13.0 * k, t.fg);
                let kids = match task.kids { 0 => String::new(), 1 => " · 1 child".into(), n => format!(" · {n} children") };
                cv.fit(x + nw + z(8.0), mid, room - nw - z(8.0), &format!("{}{kids}", at.tab), REGULAR, 12.0 * k, t.muted);
                p.end(cv, cpu_r, mid, &percent(task.cpu), REGULAR, 13.0, t.fg);
                let l = memory(task.mem); p.end(cv, mem_r, mid, &l, REGULAR, 13.0, t.fg);
                if !narrow {
                    let m = Rect::new(mem_r - wm, b.y + z(18.0), wm - cv.width(&l, REGULAR, 13.0 * k) - z(10.0), z(4.0));
                    cv.round(m, 2.0 * k, if on { mix(t.hover, t.fg, 0.08) } else { t.hover }, 1.0, 2.0); cv.round(Rect { w: ((m.w as f64 * task.mem as f64 / most as f64) as i32).max(z(2.0)), ..m }, 2.0 * k, mix(t.bg, t.accent, 0.7), 1.0, 2.0);
                    if let Some(q) = task.ports.first() { let l = if task.ports.len() > 1 { format!(":{} +{}", q.0, task.ports.len() - 1) } else { format!(":{}", q.0) }; mono(cv, port_x, mid, wp, &l, 12.0 * k, t.muted); }
                }
                if !on { continue; }
                let mut x = b.x + b.w - z(8.0);
                for (n, i, able) in [(3, icon("stop-circle"), !task.own), (2, TERMINAL, at.real), (1, OUT, !task.ports.is_empty())] { if able { x -= z(28.0); p.button(a, cv, Rect::new(x, b.y + z(6.0), z(28.0), z(28.0)), i, part + n, n == 3); x -= z(2.0); } }
            }
        }
        cv.clip = was;
        self.tall = (y + self.top + z(8.0) - r.y - r.h).max(0); self.top = self.top.clamp(0, self.tall);
        cv.reel(r, self.top, 0, p.z(20.0)); p.bar(cv, r, self.top, self.tall);
    }
    /// The memory map, the processor's last minute, and what is what.
    fn chart(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, r: Rect, mut l: Vec<(Task, Place)>) {
        let (t, k, z) = (&p.t, p.k, |v| p.z(v));
        l.sort_by_key(|x| std::cmp::Reverse(x.0.mem));
        let side = if a.size.0 < z(760.0) { 0 } else { z(280.0) };
        let m = Rect::new(r.x + z(20.0), r.y + z(12.0), r.w - side - z(40.0), r.h - z(24.0));
        let head = |cv: &mut Canvas, y: i32, l: &str, hint: &str| { cv.text(m.x, y + z(18.6), l, MEDIUM, 13.0 * k, t.fg); p.end(cv, m.x + m.w, y + z(18.0), hint, REGULAR, 11.5, t.dim); };
        head(cv, m.y, "Memory map", "Area = memory");
        let free = (m.h - 2 * z(32.0) - z(12.0) - z(20.0)).max(0);
        let map = Rect::new(m.x - z(2.0), m.y + z(32.0), m.w + z(4.0), (free * 3 / 5).max(z(140.0).min(free)));
        let colours: Vec<Rgb> = l.iter().map(|x| self.colour(&x.0.key, &x.0.name)).collect();
        if self.sel.as_ref().is_none_or(|s| !l.iter().any(|x| x.0.key == *s)) { self.sel = l.first().map(|x| x.0.key.clone()); }
        self.rows = l.iter().map(|x| x.0.key.clone()).collect();
        let vals: Vec<f64> = l.iter().map(|x| x.0.mem.max(1) as f64).collect();
        for (i, (x, y, w, h)) in squares(&vals, (map.x as f64, map.y as f64, map.w as f64, map.h as f64)).into_iter().enumerate() {
            let (task, at) = &l[i]; let (c, on) = (colours[i], self.sel.as_ref() == Some(&task.key));
            let b = Rect::new(x.round() as i32, y.round() as i32, (x + w).round() as i32 - x.round() as i32, (y + h).round() as i32 - y.round() as i32); let q = b.inset(z(2.0));
            if q.w < 2 || q.h < 2 { continue; }
            let rad = (14.0 * k).min(q.w.min(q.h) as f32 / 2.0);
            cv.round(q, rad, mix(t.bg, c, if on { 0.4 } else { 0.28 }), 1.0, 4.0); cv.frame(q, rad, if on { 2.0 * k } else { k }, if on { c } else { mix(t.bg, c, 0.68) });
            a.hits.push((b, Hit::Sheet(ROW + 4 * i as u32)));
            let tiny = b.w < z(72.0) || b.h < z(44.0); let (px, py) = if tiny { (z(8.0), z(6.0)) } else { (z(14.0), z(12.0)) };
            let was = cv.clip; cv.clip = q.cut(&was);
            cv.fit(b.x + px, b.y + py + z(14.6), b.w - 2 * px, &task.name, SEMIBOLD, 13.0 * k, t.fg);
            if !tiny { cv.fit(b.x + px, b.y + py + z(36.0), b.w - 2 * px, &format!("{} · {}", memory(task.mem), at.tab), REGULAR, 12.0 * k, mix(mix(t.bg, c, 0.28), t.fg, 0.7)); }
            cv.clip = was;
        }
        let y = map.y + map.h + z(12.0);
        head(cv, y, "CPU", &percent(self.list.iter().flatten().map(|t| t.cpu).sum()));
        let c = Rect::new(m.x, y + z(32.0), m.w, (m.y + m.h - z(20.0) - y - z(32.0)).max(0));
        // One over the other, in the map's order from the top.
        let n = self.past.len();
        let sums = self.past.iter().map(|h| l.iter().map(|x| h.get(&x.0.key).copied().unwrap_or(0.0)).sum::<f64>()).fold(5.0, f64::max) * 1.1;
        if n > 0 { for px in 0..c.w {
            let at = px as f64 / (c.w - 1).max(1) as f64 * (HISTORY - 1) as f64 - (HISTORY - n) as f64;
            if at < 0.0 && !(n == 1 && px == c.w - 1) { continue; }
            let (i, f) = ((at.max(0.0) as usize).min(n - 1), at.max(0.0).fract());
            let (h0, h1) = (&self.past[i], &self.past[(i + 1).min(n - 1)]);
            let mut low = 0.0;
            for (x, col) in l.iter().zip(&colours).rev() {
                let g = |h: &HashMap<String, f64>| h.get(&x.0.key).copied().unwrap_or(0.0);
                let v = g(h0) + (g(h1) - g(h0)) * f; let high = low + v;
                let (y0, y1) = (c.y + c.h - (high / sums * c.h as f64).round() as i32, c.y + c.h - (low / sums * c.h as f64).round() as i32);
                cv.shade(Rect::new(c.x + px, y0, 1, y1 - y0), *col, 0.55); cv.shade(Rect::new(c.x + px, y0 - p.one(), 1, p.one()), *col, 1.0);
                low = high;
            }
        } }
        cv.fill(Rect::new(c.x, c.y + c.h, c.w, p.one()), t.line);
        cv.text(c.x, c.y + c.h + z(15.0), "60 s", REGULAR, 10.5 * k, t.dim); p.end(cv, c.x + c.w, c.y + c.h + z(15.0), "now", REGULAR, 10.5, t.dim);
        if side == 0 { return; }
        let s = Rect::new(r.x + r.w - side, r.y, side, r.h);
        cv.fill(Rect { w: p.one(), ..s }, t.line);
        let was = cv.clip; cv.clip = s.cut(&was);
        let mut y = s.y + z(12.0) - self.top;
        for (i, (task, _)) in l.iter().enumerate() {
            let b = Rect::new(s.x + z(8.0) + p.one(), y, s.w - z(16.0) - p.one(), z(32.0)); y += z(34.0);
            let on = self.sel.as_ref() == Some(&task.key);
            if on && std::mem::take(&mut self.follow) { let d = if b.y < s.y { b.y - s.y - z(12.0) } else if b.y + b.h > s.y + s.h { b.y + b.h - s.y - s.h + z(12.0) } else { 0 }; if d != 0 { self.top += d; self.next.get_or_insert(Instant::now()); } }
            if b.y + b.h < s.y || b.y > s.y + s.h { continue; }
            if on { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); }
            cv.round(Rect::new(b.x + z(10.0), b.y + z(11.0), z(10.0), z(10.0)), 5.0 * k, colours[i], 1.0, 4.0);
            logo(a, cv, p, b.x + z(30.0), b.y + z(8.0), &task.name);
            let end = b.x + b.w - z(10.0);
            p.end(cv, end, b.y + z(20.6), &memory(task.mem), REGULAR, 13.0, t.fg); let c = percent(task.cpu); let cw = cv.width(&c, REGULAR, 12.0 * k); cv.text(end - z(74.0) - cw, b.y + z(20.6), &c, REGULAR, 12.0 * k, t.muted);
            cv.fit(b.x + z(56.0), b.y + z(20.6), end - z(84.0) - cw - b.x - z(56.0), &task.name, MEDIUM, 13.0 * k, t.fg);
            a.hits.push((b.cut(&cv.clip), Hit::Sheet(ROW + 4 * i as u32)));
        }
        cv.clip = was;
        self.tall = (y + self.top + z(10.0) - s.y - s.h).max(0); self.top = self.top.clamp(0, self.tall);
        cv.reel(s, self.top, 0, p.z(20.0)); p.bar(cv, s, self.top, self.tall);
    }
}
fn logo(a: &mut App, cv: &mut Canvas, p: &Pen, x: i32, y: i32, name: &str) {
    let n = p.z(16.0);
    if let Some(l) = a.logos.get(name, n) { cv.logo(x, y, n, l, p.t.muted); } else { cv.icon((x + n / 2) as f32, (y + n / 2) as f32, TERMINAL, 16.0 * p.k, p.t.muted, false); }
}
fn spark(cv: &mut Canvas, r: Rect, v: &[f64], most: f64, c: Rgb, idle: bool, p: &Pen) {
    let (one, h) = (p.one(), r.h as f64);
    let mut x = r.x; while x < r.x + r.w { cv.shade(Rect::new(x, r.y + r.h / 2, p.z(2.0).min(r.x + r.w - x), one), p.t.fg, 0.1); x += p.z(5.0); }
    cv.fill(Rect::new(r.x, r.y + r.h - one, r.w, one), p.t.line);
    if idle { let mut x = r.x; while x < r.x + r.w { cv.fill(Rect::new(x, r.y + r.h - 2 * one, p.z(3.0).min(r.x + r.w - x), one), c); x += p.z(6.0); } return; }
    if v.is_empty() { return; }
    let y = |v: f64| r.y as f64 + h - 1.5 * p.k as f64 - v.clamp(0.0, most) / most * (h - 5.0 * p.k as f64);
    let pts: Vec<(f64, f64)> = if v.len() == 1 { vec![((r.w - p.z(6.0)) as f64, y(v[0])), (r.w as f64, y(v[0]))] } else { v.iter().enumerate().map(|(i, x)| ((HISTORY - v.len() + i) as f64 / (HISTORY - 1) as f64 * r.w as f64, y(*x))).collect() };
    for w in pts.windows(2) {
        for px in w[0].0 as i32..w[1].0 as i32 { let f = (px as f64 - w[0].0) / (w[1].0 - w[0].0); let top = (w[0].1 + (w[1].1 - w[0].1) * f).round() as i32; cv.shade(Rect::new(r.x + px, top, 1, r.y + r.h - top), c, 0.16); }
        cv.stroke((r.x as f32 + w[0].0 as f32, w[0].1 as f32), (r.x as f32 + w[1].0 as f32, w[1].1 as f32), 1.5 * p.k, c);
    }
}

impl Sheet for Tasks {
    fn cursor(&self, _a: &App, p: u32) -> u8 { match p { 0 => 2, FIND => 1, _ => 0 } }
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (k, z) = (p.k, |v| p.z(v)); let t = p.t.clone();
        let outer = p.page(a, cv, 1280.0, 840.0, 32.0);
        let was = cv.clip; cv.clip = outer.cut(&was); let r = outer.inset(p.one());
        (self.rows, self.groups) = (vec![], vec![]);
        // The bar at the top: what doesn't fit goes, from the least needed.
        let bar = Rect { h: z(56.0), ..r };
        let mut x = r.x + z(20.0) + cv.text(r.x + z(20.0), r.y + z(33.4), "Processes", SEMIBOLD, 15.0 * k, t.fg) + z(12.0);
        let (kinds, right) = (["All", "Servers", "Agents"], r.x + r.w - z(12.0));
        let fixed = kinds.iter().map(|l| cv.width(l, MEDIUM, 12.5 * k) + z(20.0)).sum::<i32>() + z(10.0) + z(68.0) + 2 * z(12.0) + z(40.0);
        let fw = z(280.0).min(right - x - fixed).max(z(120.0));
        p.search(a, cv, Rect::new(x, r.y + z(12.0), fw, z(32.0)), &self.find, "Filter by name, port or PID", FIND); x += fw + z(12.0);
        x += p.choice(a, cv, x, r.y + z(12.0), &std::array::from_fn::<_, 3, _>(|i| (kinds[i], 0, KIND + i as u32, self.kind == i as u32))) + z(12.0);
        x += p.choice(a, cv, x, r.y + z(12.0), &[("List", icon("list"), VIEW, !self.graph), ("Memory map", icon("layout-dashboard"), VIEW + 1, self.graph)]);
        p.button(a, cv, Rect::new(right - z(28.0), r.y + z(14.0), z(28.0), z(28.0)), CLOSE, DONE, false);
        if right - x > z(120.0) { p.end(cv, right - z(40.0), r.y + z(32.4), "60s live", REGULAR, 12.0, t.muted); }
        cv.fill(Rect { y: bar.y + bar.h - p.one(), h: p.one(), ..bar }, t.line);
        let foot = Rect { y: r.y + r.h - z(44.0), h: z(44.0), ..r };
        let shown = self.shown(a);
        let graph = self.graph && !shown.is_empty();
        let mut body = Rect { y: bar.y + bar.h, h: foot.y - bar.y - bar.h, ..r };
        if !graph { self.ribbon(a, cv, &p, Rect { h: z(64.0), ..body }); body = Rect { y: body.y + z(64.0), h: body.h - z(64.0), ..body }; }
        if self.sel.as_ref().is_some_and(|s| !shown.iter().any(|x| x.0.key == *s)) { self.sel = None; }
        if graph { self.chart(a, cv, &p, body, shown); }
        else if shown.is_empty() {
            self.list(a, cv, &p, body, vec![]);
            let l = if self.list.is_none() { "Loading processes…" } else if !self.find.text.trim().is_empty() || self.kind != 0 { "No processes match." } else { "Nothing is running in your terminals." };
            let w = cv.width(l, REGULAR, 12.0 * k); cv.text(r.x + (r.w - w) / 2, body.y + z(32.0 + 62.0), l, REGULAR, 12.0 * k, t.dim);
        } else { self.list(a, cv, &p, body, shown); }
        // The foot, whose corners are the page's.
        let c = cv.clip; cv.clip = Rect { h: foot.h + p.one(), ..foot }.cut(&c); cv.round(outer, 19.0 * k, mix(t.bg, t.fg, 0.06), 1.0, 4.0); cv.clip = c;
        cv.fill(Rect { h: p.one(), ..foot }, t.line);
        let dw = p.word(a, cv, right, foot.y + z(10.0), "Close", DONE);
        let mut x = foot.x + z(20.0);
        if a.size.0 >= z(760.0) { for (key, l) in [("↑↓", "Move"), ("↵", "Open"), ("⇧↵", "Go to tab"), ("Del", "End")] {
            let w = cv.width(key, REGULAR, 10.5 * k) + z(10.0);
            cv.round(Rect::new(x, foot.y + z(13.0), w, z(18.0)), 6.0 * k, t.hover, 1.0, 4.0); cv.text(x + z(5.0), foot.y + z(25.8), key, REGULAR, 10.5 * k, t.muted);
            x += w + z(6.0); x += cv.text(x, foot.y + z(26.4), l, REGULAR, 12.0 * k, t.muted) + z(16.0);
        } }
        if !self.note.is_empty() { let n = self.note.clone(); cv.fit(x, foot.y + z(26.4), right - dw - z(12.0) - x, &n, REGULAR, 12.0 * k, t.error); }
        cv.clip = was;
        p.edge(cv, outer);
    }
    fn click(&mut self, a: &mut App, part: u32, _n: u8) -> bool {
        match part {
            DONE => return false,
            KIND..=12 => { self.kind = part - KIND; self.top = 0; }
            VIEW | 21 => { self.graph = part != VIEW; self.sel = None; self.top = 0; }
            SORT | 31 => self.by_cpu = part != SORT,
            GROUP..ROW => if let Some(g) = self.groups.get((part - GROUP) as usize) { if !self.folded.remove(g) { self.folded.insert(g.clone()); } },
            ROW.. => if let Some(t) = self.rows.get(((part - ROW) / 4) as usize).and_then(|k| self.task(k)) { match (part - ROW) % 4 { 3 => self.end(a, &t), 2 => return self.go(a, &t), _ => return self.open(a, &t) } },
            _ => {}
        }
        true
    }
    fn right(&mut self, a: &mut App, part: u32, at: (i32, i32)) {
        let Some(t) = part.checked_sub(ROW).and_then(|n| self.rows.get((n / 4) as usize)).and_then(|k| self.task(k)) else { return };
        self.sel = Some(t.key.clone());
        let i = |icon, label: &'static str, what: &str, danger| Item { icon, label: label.into(), keys: String::new(), act: Act::Sheet(format!("{what}:{}", t.key)), danger, sep: danger, ..Default::default() };
        let mut l = vec![];
        if !t.ports.is_empty() { l.push(i(OUT, "Open in browser tab", "open", false)); }
        if place(a, &t.term).real { l.push(i(TERMINAL, "Go to tab", "tab", false)); }
        if !t.ports.is_empty() { l.push(i(crate::app::COPY, "Copy URL", "url", false)); } l.push(i(crate::app::COPY, "Copy command", "command", false)); l.push(i(crate::app::COPY, "Copy PID", "pid", false));
        if !t.own { l.push(i(icon("stop-circle"), "End process", "ask", true)); }
        a.menu = Some(Menu::new(at, l));
    }
    fn hover(&mut self, _a: &mut App, part: u32) {
        if self.still.is_some_and(|t| t.elapsed() < Duration::from_millis(800)) { return; }
        if let Some(k) = part.checked_sub(ROW).and_then(|n| self.rows.get((n / 4) as usize)) { self.sel = Some(k.clone()); }
    }
    fn wheel(&mut self, _a: &mut App, by: i32) { self.top = (self.top - by).clamp(0, self.tall); }
    fn typing(&mut self) -> Option<&mut Field> { Some(&mut self.find) }
    fn text(&mut self, _a: &mut App, t: &str) { self.find.put(t); self.top = 0; }
    fn key(&mut self, a: &mut App, e: &KeyEvent, m: ModifiersState) -> bool {
        let at = self.sel.as_ref().and_then(|s| self.rows.iter().position(|r| r == s));
        let task = self.sel.as_ref().and_then(|s| self.task(s));
        match &e.logical_key {
            Key::Named(NamedKey::Escape) => return false,
            Key::Named(k @ (NamedKey::ArrowDown | NamedKey::ArrowUp)) => { let n = self.rows.len(); if n > 0 { let i = at.map_or(0, |i| if *k == NamedKey::ArrowDown { (i + 1) % n } else { (i + n - 1) % n }); self.sel = Some(self.rows[i].clone()); self.follow = true; self.still = Some(Instant::now()); } }
            Key::Named(NamedKey::Enter) => if let Some(t) = task { return if m.shift_key() { self.go(a, &t) } else { self.open(a, &t) }; },
            Key::Named(NamedKey::Delete) if self.find.cur == self.find.text.len() && !self.find.all => if let Some(t) = task { self.end(a, &t); },
            _ => { let was = self.find.text.clone(); self.find.key(e, m); if was != self.find.text { self.top = 0; } }
        }
        true
    }
    fn did(&mut self, a: &mut App, what: &str) -> bool {
        let Some((what, key)) = what.split_once(':') else { return true };
        if what == "end" {
            let key = key.to_owned(); self.note.clear();
            ask("ended", move || tasks::end(&json!(key), roots()).err().map_or(Value::Null, |e| json!(e.to_string())));
            return true;
        }
        let Some(t) = self.task(key) else { return true };
        match what { "open" => return self.open(a, &t), "tab" => return self.go(a, &t), "ask" => self.end(a, &t), "url" => { if let Some(p) = t.ports.first() { crate::app::set_clip(p.1.clone(), false); a.say("Copied"); } } "pid" => { crate::app::set_clip(t.pid.to_string(), false); a.say("Copied"); } "command" => { crate::app::set_clip(t.command, false); a.say("Copied"); } _ => {} }
        true
    }
    fn told(&mut self, _a: &mut App, what: &str, v: Value) {
        if what == "ended" { self.note = v.as_str().unwrap_or("").into(); self.next = Some(Instant::now() + Duration::from_millis(400)); return; }
        if what != "tasks" { return; }
        self.busy = false;
        let l: Vec<Task> = v["tasks"].as_array().into_iter().flatten().map(Task::of).collect();
        let s = &v["system"];
        (self.cpu, self.used, self.total) = (s["cpu"].as_f64().unwrap_or(0.0), s["memUsed"].as_u64().unwrap_or(0), s["memTotal"].as_u64().unwrap_or(0));
        self.past.push_back(l.iter().map(|t| (t.key.clone(), t.cpu)).collect());
        self.sys.push_back((self.cpu, if self.total > 0 { self.used as f64 / self.total as f64 * 100.0 } else { 0.0 }, l.iter().map(|t| t.cpu).sum()));
        while self.past.len() > HISTORY { self.past.pop_front(); } while self.sys.len() > HISTORY { self.sys.pop_front(); }
        self.colours.retain(|k, _| l.iter().any(|t| t.key == *k));
        self.list = Some(l);
        self.next = Some(Instant::now() + POLL);
    }
    fn tick(&mut self, _a: &mut App, now: Instant) -> Option<Instant> { if self.next.is_some_and(|t| t <= now) { self.next = None; self.load(); } self.next }
    fn tip(&self, _a: &App, part: u32) -> Option<String> {
        if let Some(n) = part.checked_sub(ROW) { let t = self.rows.get((n / 4) as usize).and_then(|k| self.task(k))?; return Some(match n % 4 { 1 => "Open in browser tab".into(), 2 => "Go to tab".into(), 3 => "End process".into(), _ => t.command }); }
        Some(match part { DONE => "Close", VIEW => "List", 21 => "Memory map", _ => return None }.into())
    }
}
#[allow(unused_imports)] use SEARCH as _;

#[cfg(test)]
mod tests {
    #[test] fn map_covers_all() {
        let l = [900.0, 300.0, 200.0, 50.0, 1.0];
        let r = super::squares(&l, (10.0, 20.0, 600.0, 260.0));
        assert_eq!(r.len(), 5);
        assert!((r.iter().map(|b| b.2 * b.3).sum::<f64>() - 600.0 * 260.0).abs() < 1.0);
        for b in &r { assert!(b.0 >= 9.99 && b.1 >= 19.99 && b.0 + b.2 <= 610.01 && b.1 + b.3 <= 280.01); }
    }
    #[test] fn colours_differ() { assert_eq!(super::hue(0), 0xdb5757); assert!(!super::near(super::hue(0), super::hue(1))); }
}
