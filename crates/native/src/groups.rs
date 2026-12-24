//! Tab groups inside a tab bar, locked terminals, tabs that float over the workspace, and where a dragged tab goes.
use crate::app::{Act, App, Drag, Hit, Pane, CLOSE, HEAD};
use crate::ask::Dialog;
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::menu::Item;
use crate::model::{uuid, Group, Node, Tab};
use crate::paint::{Canvas, Rect};
use crate::theme::{hex, mix, Rgb};
use serde_json::{json, Value};
use tv_core::terms;

pub const COLOURS: [&str; 7] = ["#89b4fa", "#a6e3a1", "#f38ba8", "#f9e2af", "#cba6f7", "#fab387", "#f5c2e7"];
/// Sides of a floating window that are pulled; none: all of it moves.
const N: u8 = 1; const S: u8 = 2; const E: u8 = 4; const W: u8 = 8;
/// Where in a pane a tab is dropped: a half of it.
#[derive(Clone, Copy, PartialEq, Debug)] pub enum Half { Left, Right, Top, Bottom }
#[derive(Clone, Copy, PartialEq, Debug)] pub enum Lane { Fold, Edit, Free, Shut }

impl Tab {
    pub fn floats(&self) -> bool { self.raw.get("float").is_some_and(Value::is_object) }
    /// Its window, in parts of a hundred of the workspace: left, top, width, height.
    fn spot(&self) -> [f64; 4] { let f = &self.raw["float"]; ["left", "top", "width", "height"].map(|k| f[k].as_f64().filter(|n| n.is_finite()).unwrap_or(40.0).clamp(0.0, 100.0)) }
    pub fn lane(&self) -> Option<&str> { self.str("tabGroupId") }
}
impl Group {
    pub fn lanes(&self) -> &[Value] { self.raw.get("tabGroups").and_then(Value::as_array).map_or(&[], |l| l) }
    pub fn lane(&self, id: &str) -> Option<&Value> { self.lanes().iter().find(|l| l["id"] == id) }
    fn lane_mut(&mut self, id: &str) -> Option<&mut Value> { self.raw.get_mut("tabGroups")?.as_array_mut()?.iter_mut().find(|l| l["id"] == id) }
    /// The thread of this bar that a side chat stands beside, in its panel. None: the side chat has a tab of its own.
    pub fn host(&self, t: &Tab) -> Option<&str> {
        let up = |t: &Tab| { let s = &t.raw.get("chat")?["side"]; if t.floats() || s["panel"] == false { return None; } let p = s["parentId"].as_str()?; self.tabs.iter().find(|x| x.id != t.id && (x.id == p || x.raw.get("chat").is_some_and(|c| c["storeId"] == p))) };
        // A side chat asked from a side chat stands with it.
        let mut h = up(t)?; for _ in 0..8 { match up(h) { Some(n) if n.id != t.id => h = n, _ => break } } Some(&h.id)
    }
    /// Whether the bar shows a tab: it doesn't float, and its group isn't folded.
    pub fn on_bar(&self, t: &Tab) -> bool { !t.floats() && self.host(t).is_none() && t.lane().and_then(|l| self.lane(l)).is_none_or(|l| l["collapsed"] != true) }
    /// Groups without tabs go, tabs forget groups that are gone, and a group's tabs stand together where its first one is.
    /// A bar's last tab doesn't float, and the one it shows doesn't either.
    pub fn settle(&mut self) {
        if self.tabs.iter().all(Tab::floats) { for t in &mut self.tabs { t.raw.remove("float"); } }
        if self.tabs.iter().any(|t| t.id == self.active && t.floats()) || !self.tabs.iter().any(|t| t.id == self.active) { if let Some(t) = self.tabs.iter().find(|t| !t.floats()) { self.active = t.id.clone(); } }
        if self.lanes().is_empty() && !self.tabs.iter().any(|t| t.lane().is_some()) { self.raw.remove("tabGroups"); return; }
        let mut lanes = self.lanes().to_vec();
        for t in &mut self.tabs { if t.lane().is_some_and(|l| !lanes.iter().any(|x| x["id"] == l)) { t.raw.remove("tabGroupId"); } }
        lanes.retain(|l| self.tabs.iter().any(|t| t.lane() == l["id"].as_str() && t.lane().is_some()));
        let mut l = std::mem::take(&mut self.tabs);
        while !l.is_empty() {
            let t = l.remove(0); let lane = t.lane().map(str::to_owned); self.tabs.push(t);
            if let Some(lane) = lane { let (mut a, b): (Vec<Tab>, Vec<Tab>) = l.into_iter().partition(|t| t.lane() == Some(&lane)); self.tabs.append(&mut a); l = b; }
        }
        if lanes.is_empty() { self.raw.remove("tabGroups"); } else { self.raw.insert("tabGroups".into(), json!(lanes)); }
    }
    pub fn fold(&mut self, id: &str, on: bool) { if let Some(l) = self.lane_mut(id) { l["collapsed"] = json!(on); } }
    /// Put a group's tabs, or one tab, before or after what another tab belongs to.
    fn carry(&mut self, lane: &str, by: &str, after: bool) -> bool {
        let to = self.tabs.iter().find(|t| t.id == by).and_then(|t| t.lane()).map(str::to_owned);
        if to.as_deref() == Some(lane) { return false; }
        let (move_, mut rest): (Vec<Tab>, Vec<Tab>) = std::mem::take(&mut self.tabs).into_iter().partition(|t| t.lane() == Some(lane));
        let in_it = |t: &Tab| t.id == by || to.is_some() && t.lane() == to.as_deref();
        let i = if after { rest.iter().rposition(in_it).map(|i| i + 1) } else { rest.iter().position(in_it) }.unwrap_or(rest.len());
        rest.splice(i..i, move_); self.tabs = rest; true
    }
}
pub fn lane_colour(l: &Value, else_: Rgb) -> Rgb { l["color"].as_str().and_then(hex).unwrap_or(else_) }
/// How wide a group's button in the bar is.
pub fn chip_width(cv: &mut Canvas, l: &Value, n: usize, k: f32) -> i32 {
    let (z, name) = (|v: f32| (v * k).round() as i32, l["name"].as_str().unwrap_or(""));
    z(34.0) + if name.is_empty() { 0 } else { z(6.0) + cv.width(name, MEDIUM, 12.0 * k).min(z(140.0)) } + if l["collapsed"] == true { z(6.0) + cv.width(&n.to_string(), REGULAR, 11.0 * k) } else { 0 }
}
/// That button, with the whole group's ground under it.
pub fn chip(cv: &mut Canvas, l: &Value, n: usize, all: Rect, w: i32, hot: bool, ground: Rgb, k: f32, dim: Rgb) {
    let z = |v: f32| (v * k).round() as i32;
    let c = lane_colour(l, 0x89b4fa);
    cv.fill(all, mix(ground, c, 0.09));
    if hot { cv.fill(Rect { w, ..all }, mix(mix(ground, c, 0.09), c, 0.14)); }
    let shut = l["collapsed"] == true;
    cv.icon((all.x + z(17.0)) as f32, all.y as f32 + 15.5 * k, icon(if shut { "folder-simple" } else { "folder-open" }), 14.0 * k, c, false);
    let (mut x, name) = (all.x + z(30.0), l["name"].as_str().unwrap_or(""));
    if !name.is_empty() { let w = cv.width(name, MEDIUM, 12.0 * k).min(z(140.0)); cv.fit(x, all.y + z(19.8), w + 1, name, MEDIUM, 12.0 * k, c); x += w + z(6.0); }
    if shut { cv.text(x, all.y + z(19.5), &n.to_string(), REGULAR, 11.0 * k, dim); }
}
/// What stands over the top of a locked terminal, until it is put away.
pub fn lock_note(a: &App, area: Rect) -> Rect { Rect { h: a.z(30.0).min(area.h), ..area } }
pub fn paint_lock(a: &mut App, cv: &mut Canvas, area: Rect, tab: &str, hits: bool) {
    let (t, k, r) = (a.theme.clone(), a.scale, lock_note(a, area));
    let z = |v: f32| (v * k).round() as i32;
    let ground = mix(t.bg, t.accent, 0.12);
    cv.fill(r, mix(ground, t.accent, 0.45)); cv.fill(r.inset(z(1.0).max(1)), ground);
    cv.icon((r.x + z(19.0)) as f32, r.y as f32 + 15.0 * k, icon("lock-simple"), 12.0 * k, t.accent, false);
    cv.fit(r.x + z(33.0), r.y + z(19.3), r.w - z(70.0), "Terminal locked \u{2014} typing is disabled", SEMIBOLD, 12.0 * k, t.accent);
    let (b, hit) = (Rect::new(r.x + r.w - z(29.0), r.y + z(5.0), z(20.0), z(20.0)), Hit::LockShut(tab.into()));
    cv.icon(b.x as f32 + b.w as f32 / 2.0, r.y as f32 + 15.0 * k, CLOSE, 12.0 * k, if a.hover == hit { t.accent } else { mix(ground, t.accent, 0.8) }, false);
    if hits { a.hits.push((b, hit)); }
}
/// A floating tab's window, without what is in it.
pub fn window(a: &App, cv: &mut Canvas, r: Rect, tab: &str, hits: &mut Vec<(Rect, Hit)>) {
    let (t, k) = (&a.theme, a.scale);
    let z = |v: f32| (v * k).round() as i32;
    cv.round(r, 16.0 * k, t.bg, 1.0, 4.0); cv.frame(r, 16.0 * k, k.max(1.0), mix(t.bg, t.fg, 0.14));
    let top = Rect { h: z(25.0), ..r };
    let hot = matches!(&a.hover, Hit::Grip(x, 0) if x == tab);
    if let Some(x) = a.tab(tab) { cv.fit(r.x + z(13.0), r.y + z(17.5), r.w / 2 - z(26.0), x.label(), MEDIUM, 12.0 * k, t.muted); }
    cv.icon(r.x as f32 + r.w as f32 / 2.0, r.y as f32 + 13.0 * k, icon("dots-six"), 14.0 * k, if hot { t.fg } else { t.dim }, false);
    hits.push((top, Hit::Grip(tab.into(), 0)));
    let (e, c) = (z(6.0), z(12.0));
    let (right, low) = (r.x + r.w, r.y + r.h);
    for (r, d) in [(Rect { h: z(3.0), ..r }, N), (Rect { y: low - e, h: e, ..r }, S), (Rect { x: right - e, w: e, ..r }, E), (Rect { w: e, ..r }, W),
        (Rect::new(right - c, r.y, c, c), N | E), (Rect::new(r.x, r.y, c, c), N | W), (Rect::new(right - c, low - c, c, c), S | E), (Rect::new(r.x, low - c, c, c), S | W)] { hits.push((r, Hit::Grip(tab.into(), d))); }
    for (i, (ic, hit)) in [(icon("arrow-square-in"), Hit::Dock(tab.into())), (CLOSE, Hit::TabClose(tab.into()))].into_iter().enumerate() { if i == 1 && a.stays(tab) { continue; }
        let b = Rect::new(right - z(47.0) + z(22.0) * i as i32, r.y + z(3.0), z(20.0), z(20.0)); let hot = a.hover == hit;
        if hot { cv.round(b, 6.0 * k, t.hover, 1.0, 4.0); }
        cv.icon(b.x as f32 + b.w as f32 / 2.0, b.y as f32 + b.h as f32 / 2.0, ic, 13.0 * k, if hot { t.fg } else { t.muted }, false);
        hits.push((b, hit));
    }
}
pub fn window_shade(cv: &mut Canvas, r: Rect, k: f32) { cv.shadow(r, 16.0 * k, 80.0 * k, (32.0 * k) as i32, 0.4); cv.shadow(r, 16.0 * k, 24.0 * k, (8.0 * k) as i32, 0.4); }
/// All that a floating window's shadow reaches.
pub fn window_reach(r: Rect, k: f32) -> Rect { r.inset(-((112.0 * k) as i32)) }

impl App {
    fn bar_of(&mut self, tab: &str) -> Option<&mut Group> { self.model.of_tab(tab)?.holder(tab) }
    pub fn locked(&self, tab: &str) -> bool { self.tab(tab).is_some_and(|t| t.is("locked")) }
    /// What the user types, pastes or does with the mouse in a terminal: nothing where it is locked.
    /// With more than one picked, it goes to all of them; but not what is about one pane, such as where its mouse is.
    pub fn send(&self, tab: &str, b: &[u8]) {
        if self.locked(tab) { return; }
        terms::write(tab, b);
        let own = b.starts_with(b"\x1b[<") || b.starts_with(b"\x1b[M") || b == b"\x1b[I" || b == b"\x1b[O";
        if self.picked.len() > 1 && !own { for t in self.picked.iter().filter(|t| *t != tab && !self.locked(t)) { terms::write(t, b); } }
    }
    /// A terminal is picked, or no longer.
    pub fn pick(&mut self, tab: &str) { if !self.tab(tab).is_some_and(|t| !t.web()) { return; } if self.picked.iter().any(|t| t == tab) { self.picked.retain(|t| t != tab); } else { self.picked.push(tab.into()); } self.all = true; }
    pub fn unpick(&mut self) -> bool { let any = !self.picked.is_empty(); self.picked.clear(); self.all |= any; any }
    /// The letters of one terminal grow or shrink by a pixel.
    pub fn zoom(&mut self, tab: &str, by: i32) {
        let now = self.zooms.get(tab).map_or_else(|| self.set["fontSize"].as_f64().unwrap_or(14.0) as i32, |z| z.0);
        let new = (now + by).clamp(8, 32);
        if new == now { return; }
        let t = self.type_of(new as f32); self.zooms.insert(tab.into(), (new, t)); self.layout();
        self.toast(crate::toasts::Toast::new(crate::toasts::Kind::Plain, format!("{new}px")).named("zoom").lasting(800));
    }
    pub fn ty_of(&self, tab: &str) -> crate::term::Type { self.zooms.get(tab).map_or(self.ty, |z| z.1) }
    pub fn lock(&mut self, tab: &str) {
        self.unnoted.remove(tab);
        if let Some(t) = self.tab_mut(tab) { if t.is("locked") { t.raw.remove("locked"); } else { t.set("locked", json!(true)); } }
        self.all = true; self.touch();
    }
    /// The tab in use, as the last of those used.
    pub fn note(&mut self) {
        let Some(t) = self.current() else { return };
        if self.recent.last() == Some(&t) { return; }
        self.recent.retain(|x| *x != t); self.recent.push(t);
        if self.recent.len() > 300 { self.recent.remove(0); }
    }
    /// The tab of a bar that was used last, other than `not`.
    pub fn last_docked(&self, bar: &Group, not: &str) -> Option<String> { let ok = |t: &&Tab| t.id != not && !t.floats(); self.recent.iter().rev().find_map(|r| bar.tabs.iter().filter(ok).find(|t| t.id == *r)).or(bar.tabs.iter().find(ok)).map(|t| t.id.clone()) }

    // ── Floating ──
    pub fn can_float(&self, tab: &str) -> bool { self.model.now().and_then(|w| w.groups().into_iter().find(|g| g.tabs.iter().any(|t| t.id == tab))).is_some_and(|g| g.tabs.iter().any(|t| t.id == tab && !t.floats()) && g.tabs.iter().any(|t| t.id != tab && !t.floats())) }
    pub fn float(&mut self, tab: &str) {
        if !self.can_float(tab) { return; }
        let n = self.model.now().map_or(0, |w| w.tabs().iter().filter(|t| t.floats()).count()) as f64;
        let next = self.model.now().and_then(|w| w.groups().into_iter().find(|g| g.tabs.iter().any(|t| t.id == tab))).filter(|g| g.active == tab).and_then(|g| self.last_docked(g, tab));
        if let Some(t) = self.tab_mut(tab) { t.set("float", json!({ "left": (50.0 - n * 3.0).max(0.0), "top": (8.0 + n * 3.0).min(30.0), "width": 45, "height": 60 })); }
        if let (Some(n), Some(g)) = (next, self.bar_of(tab)) { g.active = n; }
        self.front.push(tab.into()); if let Some(w) = self.model.now_mut() { w.active = tab.into(); }
        self.changed();
    }
    pub fn dock_tab(&mut self, tab: &str) {
        if self.web_back(tab) { return; }
        if let Some(t) = self.tab_mut(tab) { t.raw.remove("float"); }
        if let Some(g) = self.bar_of(tab) { g.active = tab.into(); }
        if let Some(w) = self.model.now_mut() { w.active = tab.into(); }
        self.changed();
    }
    /// Which windows float over the workspace, the front one last: the tab, its window, and the room in it.
    pub fn floating(&self, full: Rect) -> Vec<(String, Tab, Rect, Rect)> {
        let Some(w) = self.model.now() else { return vec![] };
        let mut l: Vec<_> = w.groups().into_iter().flat_map(|g| g.tabs.iter().filter(|t| t.floats()).map(|t| (g.id.clone(), t.clone()))).collect();
        l.sort_by_key(|(_, t)| self.front.iter().position(|f| *f == t.id));
        l.into_iter().map(|(g, t)| {
            let [x, y, pw, ph] = t.spot();
            let at = |v: f64, n: i32| (v * n as f64 / 100.0).round() as i32;
            let (w, h) = (at(pw, full.w).max(self.z(240.0)), at(ph, full.h).max(self.z(160.0)));
            let r = Rect::new(full.x + at(x, full.w), full.y + at(y, full.h), w, h);
            let m = self.z(3.0);
            (g, t, r, Rect::new(r.x + m, r.y + self.z(25.0), r.w - 2 * m, r.h - self.z(25.0) - m))
        }).collect()
    }
    pub fn grip(&mut self, tab: &str, sides: u8) {
        self.to_front(tab); self.focus(tab);
        if let Some(b) = self.tab(tab).filter(|t| t.floats()).map(|t| t.spot()) { self.drag = Some(Drag::Grip(tab.into(), sides, self.pointer(), b)); }
        self.all = true;
    }
    pub fn to_front(&mut self, tab: &str) { if self.front.last().is_none_or(|t| t != tab) { self.front.retain(|t| t != tab); self.front.push(tab.into()); self.layout(); } }
    pub fn pull_grip(&mut self, tab: &str, d: u8, from: (i32, i32), b: [f64; 4]) {
        let full = self.full_rect(); let (x, y) = self.pointer();
        let part = |n: i32, of: i32| n as f64 * 100.0 / of.max(1) as f64;
        let (dx, dy, lw, lh) = (part(x - from.0, full.w), part(y - from.1, full.h), part(self.z(240.0), full.w), part(self.z(160.0), full.h));
        let [mut l, mut t, mut w, mut h] = b;
        let held = |v: f64, lo: f64, hi: f64| v.min(hi).max(lo);
        if d == 0 { (l, t) = (held(l + dx, 0.0, 100.0 - w), held(t + dy, 0.0, 100.0 - h)); }
        if d & E != 0 { w = held(w + dx, lw, 100.0 - l); } if d & S != 0 { h = held(h + dy, lh, 100.0 - t); }
        if d & W != 0 { let r = l + w; l = held(l + dx, 0.0, r - lw); w = r - l; } if d & N != 0 { let low = t + h; t = held(t + dy, 0.0, low - lh); h = low - t; }
        if let Some(x) = self.tab_mut(tab) { x.set("float", json!({ "left": l, "top": t, "width": w, "height": h })); }
        self.layout(); self.touch();
    }

    // ── Groups in the bar ──
    /// A tab joins a group of its bar; None: a new one, which is named next.
    pub fn join(&mut self, tab: &str, to: Option<String>) {
        let Some(g) = self.bar_of(tab) else { return };
        let (bar, new) = (g.id.clone(), to.is_none());
        let id = to.unwrap_or_else(|| {
            let free = COLOURS.iter().find(|c| !g.lanes().iter().any(|l| l["color"] == **c)).unwrap_or(&COLOURS[0]);
            let (id, mut l) = (format!("tg-{}", uuid()), g.lanes().to_vec()); l.push(json!({ "id": id, "name": "", "color": free, "collapsed": false }));
            g.raw.insert("tabGroups".into(), json!(l)); id
        });
        if let Some(t) = g.tabs.iter_mut().find(|t| t.id == tab) { t.set("tabGroupId", json!(id)); }
        g.fold(&id, false); g.settle(); self.changed();
        if new { self.name_lane(bar, id, "New group"); }
    }
    /// Out of its group, from the group's end.
    pub fn part(&mut self, tab: &str) {
        let Some(g) = self.bar_of(tab) else { return };
        let Some(i) = g.tabs.iter().position(|t| t.id == tab) else { return };
        let mut t = g.tabs.remove(i); let lane = t.raw.remove("tabGroupId");
        let at = g.tabs.iter().rposition(|x| x.raw.get("tabGroupId") == lane.as_ref()).map_or(i, |n| n + 1);
        g.tabs.insert(at, t); g.settle(); self.changed();
    }
    fn name_lane(&mut self, bar: String, id: String, title: &str) {
        let Some(l) = self.model.now().and_then(|w| w.groups().into_iter().find(|g| g.id == bar)).and_then(|g| g.lane(&id)).cloned() else { return };
        self.ask_line(Dialog { mark: icon("folder-open"), hold: "Group name", color: Some(l["color"].as_str().unwrap_or("").into()), ..Dialog::line(title, l["name"].as_str().unwrap_or(""), Act::LaneName(bar, id)) });
    }
    pub fn lane_named(&mut self, bar: &str, id: &str, name: &str, colour: Option<String>) {
        if let Some(l) = self.model.now_mut().and_then(|w| w.group_mut(&|g| g.id == bar)).and_then(|g| g.lane_mut(id)) { l["name"] = json!(name); if let Some(c) = colour { l["color"] = json!(c); } }
        self.all = true;
    }
    pub fn lane(&mut self, bar: &str, id: &str, what: Lane, sure: bool) {
        let Some(g) = self.model.now().and_then(|w| w.groups().into_iter().find(|g| g.id == bar)).cloned() else { return };
        let Some(l) = g.lane(id) else { return };
        let ids: Vec<String> = g.tabs.iter().filter(|t| t.lane() == Some(id)).map(|t| t.id.clone()).collect();
        match what {
            Lane::Fold => {
                let shut = l["collapsed"] != true;
                // Folding hides the tab in use: the nearest one outside takes over. There is none: it stays open.
                if shut && ids.contains(&g.active) {
                    let i = g.tabs.iter().position(|t| t.id == ids[0]).unwrap();
                    let Some(to) = g.tabs[i..].iter().chain(g.tabs[..i].iter().rev()).find(|t| t.lane() != Some(id) && g.on_bar(t)).map(|t| t.id.clone()) else { return };
                    self.focus(&to);
                }
                if let Some(g) = self.model.now_mut().and_then(|w| w.group_mut(&|g| g.id == bar)) { g.fold(id, shut); }
                self.all = true; self.touch();
            }
            Lane::Edit => self.name_lane(bar.into(), id.into(), "Edit group"),
            Lane::Free => { if let Some(g) = self.model.now_mut().and_then(|w| w.group_mut(&|g| g.id == bar)) { for t in &mut g.tabs { if t.lane() == Some(id) { t.raw.remove("tabGroupId"); } } g.settle(); } self.all = true; self.touch(); }
            Lane::Shut if !sure => { let n = self.spare(ids.clone()).len(); if n == 0 { return self.lane(bar, id, Lane::Free, true); } if n < ids.len() { return self.warn("Delete group?", format!("The group will go, and {n} of its {} tabs will be closed: a workspace keeps at least one terminal or chat.", ids.len()), "Delete group", Act::Lane(bar.into(), id.into(), Lane::Shut)); } let name = l["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Unnamed group"); self.warn("Delete group?", format!("\u{1}{name}\u{2} and its {n} tab{} will be closed.", if n == 1 { "" } else { "s" }), "Delete group", Act::Lane(bar.into(), id.into(), Lane::Shut)); }
            Lane::Shut => { self.act(Act::CloseMany(ids), true); self.lane(bar, id, Lane::Free, true); }
        }
    }
    pub fn lane_menu(&self, bar: &str, id: &str) -> Vec<Item> {
        let shut = self.model.now().and_then(|w| w.groups().into_iter().find(|g| g.id == bar)).and_then(|g| g.lane(id)).is_some_and(|l| l["collapsed"] == true);
        let act = |w: Lane| Act::Lane(bar.into(), id.into(), w);
        vec![Item::new(icon(if shut { "folder-open" } else { "folder-simple" }), if shut { "Expand group" } else { "Collapse group" }, act(Lane::Fold)), Item::new(icon("pencil-simple"), "Edit group", act(Lane::Edit)), Item::new(icon("folder-minus"), "Ungroup", act(Lane::Free)), Item::new(icon("trash"), "Delete group", act(Lane::Shut)).bad()]
    }
    /// What a tab's menu says about groups.
    pub fn join_menu(&self, bar: &Group, tab: &Tab) -> Vec<Item> {
        let others: Vec<&Value> = bar.lanes().iter().filter(|l| l["id"].as_str() != tab.lane()).collect();
        let new = |l: &'static str| Item::new(icon("folder-plus"), l, Act::Join(tab.id.clone(), None));
        let mut l = vec![if others.is_empty() { new("Add to new group") } else {
            let sub = std::iter::once(new("New group")).chain(others.iter().map(|l| Item { tint: Some(lane_colour(l, 0x89b4fa)), ..Item::new(icon("folder-simple"), l["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Unnamed group").to_owned(), Act::Join(tab.id.clone(), l["id"].as_str().map(str::to_owned))) })).collect();
            Item { sub, ..Item::new(icon("folder-plus"), "Add to group", Act::Nothing) }
        }];
        if tab.lane().is_some() { l.push(Item::new(icon("folder-minus"), "Remove from group", Act::Part(tab.id.clone()))); }
        l
    }

    // ── Dropping ──
    /// The bar under the mouse, and the tab of it whose middle is nearest: whether the mouse is right of that.
    fn near(&self) -> Option<(String, Option<(String, bool)>)> {
        let (x, y) = self.pointer();
        let p = self.panes.iter().find(|p| !p.float && !p.sub && Rect { h: self.z(HEAD), ..p.rect }.has(x, y))?;
        let near = self.hits.iter().filter(|h| h.0.y == p.rect.y && h.0.x >= p.rect.x && h.0.x < p.rect.x + p.rect.w && h.0.w > 0).filter_map(|h| if let Hit::Tab(t) = &h.1 { Some((h.0.x + h.0.w / 2, t)) } else { None }).min_by_key(|h| (h.0 - x).abs());
        Some((p.group.clone(), near.map(|(m, t)| (t.clone(), x > m))))
    }
    /// A dragged tab: into a bar at a place, or beside what a pane shows.
    pub fn drop_spot(&self) -> Option<(String, usize)> {
        let (bar, near) = self.near()?;
        // Where its left side is nearest to where one would come.
        if let (Some((_, x)), Some(l)) = (self.ghost_at(), self.motion.bars.get(&bar)) { return l.iter().min_by_key(|s| (s.1 - x).abs()).map(|s| (bar, s.0)); }
        let g = self.model.now()?.groups().into_iter().find(|g| g.id == bar)?;
        Some((bar.clone(), near.and_then(|(t, after)| Some(g.tabs.iter().position(|x| x.id == t)? + after as usize)).unwrap_or(g.tabs.len())))
    }
    pub fn half_spot(&self, tab: &str) -> Option<(String, Half)> {
        let (x, y) = self.pointer();
        if self.panes.iter().any(|p| p.float && p.rect.has(x, y)) { return None; }
        let p = self.panes.iter().find(|p| !p.float && !p.sub && p.area.has(x, y))?;
        // The only tab of a bar has nothing to stand beside there.
        if self.model.now()?.groups().iter().any(|g| g.id == p.group && g.tabs.len() == 1 && g.tabs[0].id == tab) { return None; }
        let (w, h) = (p.area.w.max(1) as f32, p.area.h.max(1) as f32); let (l, t) = ((x - p.area.x) as f32 / w, (y - p.area.y) as f32 / h);
        let near = [(l, Half::Left), (1.0 - l, Half::Right), (t, Half::Top), (1.0 - t, Half::Bottom)].into_iter().min_by(|a, b| a.0.total_cmp(&b.0))?.1;
        Some((p.group.clone(), near))
    }
    pub fn half_rect(p: &Pane, h: Half) -> Rect {
        let a = p.area; let (w, t) = (a.w / 2, a.h / 2);
        match h { Half::Left => Rect { w, ..a }, Half::Right => Rect { x: a.x + w, w: a.w - w, ..a }, Half::Top => Rect { h: t, ..a }, Half::Bottom => Rect { y: a.y + t, h: a.h - t, ..a } }
    }
    pub fn drop_here(&mut self, t: &str) {
        self.all = true;
        let near = self.near().and_then(|n| n.1).map(|n| n.0);
        if let Some((g, i)) = self.drop_at.take() {
            let Some(w) = self.model.now_mut() else { return };
            let lane = near.filter(|n| n != t).map(|n| w.tab(&n).and_then(|n| n.lane().map(str::to_owned)));
            let Some(from) = w.holder(t) else { return };
            let at = from.tabs.iter().position(|x| x.id == t).unwrap();
            let (same, mut tab) = (from.id == g, from.tabs.remove(at));
            if !same && from.active == t { if let Some(n) = from.tabs.get(at.saturating_sub(1)) { from.active = n.id.clone(); } }
            let i = if same && i > at { i - 1 } else { i };
            // Beside a tab of a group it joins that group.
            match lane { Some(Some(l)) => tab.set("tabGroupId", json!(l)), Some(None) => { tab.raw.remove("tabGroupId"); } None => if !same { tab.raw.remove("tabGroupId"); } }
            tab.raw.remove("float");
            if let Some(to) = w.group_mut(&|x| x.id == g) { let i = i.min(to.tabs.len()); to.active = t.into(); to.tabs.insert(i, tab); }
            w.active = t.into();
            w.layout = w.layout.take().and_then(Node::tidy);
            self.changed();
        } else if let Some((g, half)) = self.drop_half.take() {
            let row = matches!(half, Half::Left | Half::Right);
            let small = self.panes.iter().find(|p| p.group == g).is_none_or(|p| (if row { p.rect.w } else { p.rect.h }) < self.z(100.0));
            if small { self.say("Not enough space"); let n = self.model.now().and_then(|w| w.groups().into_iter().find(|x| x.id == g)).map_or(0, |g| g.tabs.len()); self.drop_at = Some((g, n)); return self.drop_here(t); }
            let Some(w) = self.model.now_mut() else { return };
            let Some(from) = w.holder(t) else { return };
            let at = from.tabs.iter().position(|x| x.id == t).unwrap();
            let mut tab = from.tabs.remove(at); for k in ["tabGroupId", "float"] { tab.raw.remove(k); }
            if from.active == t { if let Some(n) = from.tabs.get(at.saturating_sub(1)) { from.active = n.id.clone(); } }
            (w.max, w.active) = (None, t.into());
            w.layout = w.layout.take().map(|l| l.divide(&g, Group::of(tab), row, matches!(half, Half::Left | Half::Top))).and_then(Node::tidy);
            self.changed();
        }
    }
    /// A dragged group: the line where it goes, in its own bar.
    pub fn lane_spot(&self, bar: &str, lane: &str) -> Option<(String, bool, Rect)> {
        let (x, _) = self.pointer();
        let g = self.model.now()?.groups().into_iter().find(|g| g.id == bar)?;
        if self.near()?.0 != bar { return None; }
        let key = |h: &Hit| match h { Hit::Tab(t) => g.tabs.iter().find(|x| x.id == *t).map(|t| t.lane().map_or(t.id.clone(), str::to_owned)), Hit::Lane(b, l) if b == bar => Some(l.clone()), _ => None };
        let mut blocks: Vec<(String, Rect)> = vec![];
        for (r, h) in &self.hits { if r.w == 0 { continue; } let Some(k) = key(h) else { continue }; match blocks.iter_mut().find(|b| b.0 == k) { Some(b) => { let l = b.1.x.min(r.x); b.1.w = (b.1.x + b.1.w).max(r.x + r.w) - l; b.1.x = l; } None => blocks.push((k, *r)) } }
        let (k, r) = blocks.into_iter().min_by_key(|(_, r)| (r.x + r.w / 2 - x).abs())?;
        if k == lane { return None; }
        let after = x > r.x + r.w / 2;
        let first = g.tabs.iter().find(|t| t.id == k || t.lane() == Some(&k))?.id.clone();
        Some((first, after, Rect { x: if after { r.x + r.w - self.z(1.0) } else { r.x }, w: self.z(2.0), ..r }))
    }
    pub fn drop_lane(&mut self, bar: &str, lane: &str) {
        if let Some((by, after, _)) = self.lane_at.take() { if self.model.now_mut().and_then(|w| w.group_mut(&|g| g.id == bar)).is_some_and(|g| g.carry(lane, &by, after)) { self.touch(); } }
        self.all = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn bar(s: &str) -> Group {
        // "a b1 c1 d2": a tab's name, and the group it is in.
        let tabs: Vec<Tab> = s.split(' ').map(|w| { let mut t = Tab::new(None, Some(w[..1].into())); t.id = w[..1].into(); if w.len() > 1 { t.set("tabGroupId", json!(w[1..])); } t }).collect();
        let mut g = Group::of(tabs[0].clone()); g.tabs = tabs; g.raw.insert("tabGroups".into(), json!([{ "id": "1" }, { "id": "2" }])); g
    }
    fn say(g: &Group) -> String { g.tabs.iter().map(|t| format!("{}{}", t.id, t.lane().unwrap_or(""))).collect::<Vec<_>>().join(" ") }
    #[test]
    fn groups() {
        let mut g = bar("a b1 c d1 e9"); g.settle();
        assert_eq!((say(&g), g.lanes().len()), ("a b1 d1 c e".into(), 1));
        let mut g = bar("a1 b1 c d2 e2 f"); g.settle();
        assert!(!g.carry("1", "b", true) && g.carry("1", "d", true)); assert_eq!(say(&g), "c d2 e2 a1 b1 f");
        assert!(g.carry("2", "f", true)); assert_eq!(say(&g), "c a1 b1 f d2 e2"); assert!(g.carry("2", "b", false)); assert_eq!(say(&g), "c d2 e2 a1 b1 f");
        g.fold("1", true); assert!(!g.on_bar(&g.tabs[3]) && g.on_bar(&g.tabs[0]));
        for t in &mut g.tabs { t.set("float", json!({})); } g.settle(); assert!(!g.tabs.iter().any(Tab::floats));
        g.active = "c".into(); g.tabs[0].set("float", json!({ "left": 1 })); g.settle(); assert_eq!(g.active, "d");
    }
}
