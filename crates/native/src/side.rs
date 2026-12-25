//! The sidebar: workspaces and folders, those pinned first, and moving them about.
use crate::app::*;
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::model::Ws;
use crate::paint::{Canvas, Rect};
use crate::theme::{hex, mix};
use serde_json::json;

/// What is dragged, or where it would go: a folder or a workspace; before it, into it, or after it.
#[derive(Clone, PartialEq, Debug)] pub struct Spot { pub folder: bool, pub id: String, pub at: i8 }

/// Its icon: a glyph, a picture, or none.
fn mark(a: &App, pics: &mut crate::pics::Pics, cv: &mut Canvas, ws: &Ws, x: i32, y: i32, n: i32, c: u32) -> bool {
    let Some(v) = ws.raw.get("icon") else { return false };
    if let Some(g) = crate::ask::glyph(v) { cv.icon(x as f32 + n as f32 / 2.0, y as f32 + n as f32 / 2.0, g, n as f32 * 0.82, c, false); return true; }
    let r = Rect::new(x, y, n, n);
    let Some(p) = pics.get(v, n, n) else { return false };
    cv.picture(r, p, 4.0 * a.scale, 2.0, 1.0); true
}
/// The sidebar put away: a narrow strip with the workspaces' icons or numbers.
pub fn strip(a: &App, cv: &mut Canvas, hits: &mut Vec<(Rect, Hit)>, pics: &mut crate::pics::Pics) {
    let (t, k) = (&a.theme, a.scale);
    let z = |v: f32| (v * k).round() as i32;
    let (one, w, top, h) = (z(1.0).max(1), z(STRIP), z(TITLE), a.size.1); let swap = a.shelf_swap(); let x0 = if swap { a.size.0 - w } else { 0 };
    cv.fill(Rect::new(x0, top, w, h - top), t.sidebar); cv.fill(Rect::new(if swap { x0 } else { w - one }, top, one, h - top), t.line_side); let x0 = x0 + if swap { one } else { 0 };
    for (y, icon, hit) in [(z(39.0), PLUS, Hit::AddWs), (h - z(36.0), 0xe154, Hit::Settings)] {
        let r = Rect::new(x0 + z(6.0), y, z(30.0), z(30.0)); let hot = a.hover == hit;
        if hot { cv.fill(r, t.hover); } cv.icon(r.x as f32 + 15.0 * k, r.y as f32 + 15.0 * k, icon, 16.0 * k, if hot { t.fg } else { t.muted }, false); hits.push((r, hit));
    }
    for (i, ws) in a.model.shown().into_iter().enumerate() {
        let r = Rect::new(x0 + z(6.0), z(72.0 + 34.0 * i as f32), z(30.0), z(30.0));
        if r.y + r.h > h - z(40.0) { break; }
        let (on, hit) = (ws.id == a.model.active, Hit::Ws(ws.id.clone())); let hot = a.hover == hit;
        let colour = ws.raw.get("color").and_then(|c| c.as_str()).and_then(hex);
        if on || hot { cv.round(r, 6.0 * k, colour.map_or(t.hover, |c| mix(t.hover, c, 0.12)), 1.0, 4.0); } else if let Some(c) = colour { cv.round(r, 6.0 * k, mix(t.sidebar, c, 0.10), 1.0, 4.0); }
        let c = if on || hot { t.fg } else { t.muted };
        if !mark(a, pics, cv, ws, r.x + z(6.0), r.y + z(6.0), z(18.0), c) { let n = (i + 1).to_string(); let nw = cv.width(&n, SEMIBOLD, 11.0 * k); cv.text(r.x + (r.w - nw + 1) / 2, r.y + z(19.0), &n, SEMIBOLD, 11.0 * k, c); }
        hits.push((r, hit));
    }
}
pub fn side(a: &App, cv: &mut Canvas, hits: &mut Vec<(Rect, Hit)>, logos: &mut crate::logos::Logos, pics: &mut crate::pics::Pics) -> i32 {
    let (t, k) = (&a.theme, a.scale);
    let z = |v: f32| (v * k).round() as i32;
    let one = z(1.0).max(1);
    let (w, top, h) = (z(a.side_w), z(TITLE), a.size.1); let (swap, sx, low) = (a.shelf_swap(), a.side_x(), a.shelf_low());
    cv.fill(Rect::new(sx, top, w, h - top), if low.is_some() { t.bg } else { t.sidebar }); cv.fill(Rect::new(if swap { sx } else { w - one }, top, one, h - top), t.line_side);
    let gut = Rect::new(if swap { sx - z(SASH) } else { w }, top, z(SASH), h - top);
    if a.side { cv.fill(gut, if a.hover == Hit::Edge { t.accent } else { t.line }); hits.push((gut, Hit::Edge)); }
    // With the chats under them, the workspaces are on an island of their own.
    let isle = low.map(|l| Rect::new(z(6.0), top + z(6.0), l.w, l.y - z(7.0) - top - z(6.0))); if let Some(i) = isle { cv.round(i, 16.0 * k, t.sidebar, 1.0, 4.0); cv.frame(i, 16.0 * k, k, t.line_side); }
    let (x0, down, all) = if isle.is_some() { (z(7.0), z(7.0), w) } else { (if swap { sx + one } else { 0 }, 0, w) }; let w = if isle.is_some() { w - z(14.0) } else { w }; let gap = if isle.is_some() { 2.0 } else { 4.0 };
    cv.text(x0 + z(14.0), top + down + z(26.0), "Workspaces", SEMIBOLD, 11.0 * k, t.muted);
    let mut button = |cv: &mut Canvas, r: Rect, icon: u32, hit: Hit| { let hot = a.hover == hit; if hot { cv.round(r, 10.0 * k, t.hover, 1.0, 4.0); } cv.icon(r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0, icon, 16.0 * k, if hot { t.fg } else { t.muted }, false); hits.push((r, hit)); };
    button(cv, Rect::new(x0 + w - z(72.0), z(39.0) + down, z(30.0), z(30.0)), PLUS, Hit::AddWs); button(cv, Rect::new(x0 + w - z(38.0), z(39.0) + down, z(30.0), z(30.0)), 0xe0d9, Hit::AddFolder);
    let foot = Rect::new(if swap { sx + one } else { 0 }, h - z(49.0), all - one, z(49.0)); let lone = isle.is_some() as i32;
    if isle.is_none() { cv.fill(Rect { h: one, ..foot }, t.line_side); } button(cv, Rect::new(foot.x + z(6.0) + lone * z(6.0), foot.y + z(8.0) + lone * z(1.0), z(34.0), z(34.0)), 0xe154, Hit::Settings);
    let was = cv.clip; let from = z(74.0) + down; cv.clip = match isle { Some(i) => Rect::new(i.x + one, from, i.w - 2 * one, i.y + i.h - one - from), None => Rect::new(x0, from, w - one, foot.y - from) }.cut(&was);
    let clip = cv.clip;
    let slid = a.side_top as f32 / k;
    let procs = a.set["showWsProcs"] != false;
    let line = |cv: &mut Canvas, r: Rect, at: i8| cv.fill(Rect::new(r.x, if at < 0 { r.y } else { r.y + r.h - z(2.0) }, r.w, z(2.0)), t.accent);
    let mut row = |cv: &mut Canvas, hits: &mut Vec<(Rect, Hit)>, ws: &Ws, y: f32, inner: bool| -> f32 {
        let x = if inner { 31.0 } else { 7.0 };
        let mut runs: Vec<(&str, usize)> = vec![];
        if procs { for p in ws.tabs().iter().filter_map(|t| a.running.get(&t.id)) { match runs.iter_mut().find(|r| r.0 == p) { Some(r) => r.1 += 1, None => runs.push((p, 1)) } } }
        let lines = runs.len().min(4) as f32;
        let tall = if lines > 0.0 { 40.0 + 18.0 * lines } else { 40.0 };
        let r = Rect::new(x0 + z(x), z(y), w - one - z(x) - z(7.0), z(tall));
        if r.y > clip.y + clip.h || r.y + r.h < clip.y { return tall + if inner { 2.0 } else { gap }; }
        let up = if lines > 0.0 { z(2.0) } else { 0 };
        let hit = Hit::Ws(ws.id.clone());
        let (on, hot) = (ws.id == a.model.active, a.hover == hit);
        let colour = ws.raw.get("color").and_then(|c| c.as_str()).and_then(hex);
        if on || hot { cv.round(r, 10.0 * k, colour.map_or(t.hover, |c| mix(t.hover, c, 0.12)), 1.0, 4.0); } else if let Some(c) = colour { cv.round(r, 10.0 * k, mix(t.sidebar, c, 0.10), 1.0, 4.0); }
        let into = a.side_spot.as_ref().filter(|s| !s.folder && s.id == ws.id).map(|s| s.at);
        if into == Some(0) { cv.round(r, 10.0 * k, mix(t.sidebar, t.accent, 0.14), 1.0, 4.0); cv.frame(r, 10.0 * k, k, t.accent); }
        let c = if on || hot { t.fg } else { t.muted };
        let pinned = !inner && ws.raw.get("pinned").is_some_and(|p| p == true);
        let left = if mark(a, pics, cv, ws, r.x + z(10.0), r.y + z(12.0) - up, z(16.0), c) { z(34.0) } else { z(10.0) };
        cv.fit(r.x + left, r.y + z(24.0) - up, r.w - left - z(if pinned { 56.0 } else { 38.0 }), ws.label(), MEDIUM, 13.0 * k, c);
        if pinned { cv.icon((r.x + r.w) as f32 - 42.0 * k, r.y as f32 + 20.0 * k - up as f32, icon("push-pin-simple"), 10.0 * k, mix(if on || hot { t.hover } else { t.sidebar }, t.accent, 0.7), false); }
        if ws.tabs().iter().any(|t| a.alerts.contains(&t.id)) { cv.round(Rect::new(r.x + r.w - z(9.0), r.y + z(8.0), z(6.0), z(6.0)), 3.0 * k, crate::flow::warning(t), 1.0, 2.0); }
        let n = ws.tabs().len().to_string(); let nw = cv.width(&n, SEMIBOLD, 11.0 * k); cv.text(r.x + r.w - z(20.0) - nw / 2, r.y + z(24.0) - up, &n, SEMIBOLD, 11.0 * k, t.muted);
        for (i, (p, n)) in runs.iter().enumerate().take(4) {
            let (x, y) = (r.x + left, r.y + z(32.0 + 18.0 * i as f32));
            if i == 3 { cv.text(x + z(18.0), y + z(13.0), &format!("+{}", runs.len() - 3), MEDIUM, 12.0 * k, t.dim); break; }
            match logos.get(p, z(12.0)) { Some(l) => cv.logo(x, y + z(3.0), z(12.0), l, t.muted), None => cv.icon(x as f32 + 6.0 * k, y as f32 + 9.0 * k, TERMINAL, 12.0 * k, t.muted, false) }
            let mut x = x + z(18.0);
            if *n > 1 { x += cv.text(x, y + z(13.0), &n.to_string(), MEDIUM, 12.0 * k, t.dim) + z(6.0); }
            let mut end = r.x + r.w - z(10.0); if let Some(p) = a.progress_of(&ws.tabs(), p) { let s = format!("{}%", p.n); let w = cv.width(&s, REGULAR, 11.5 * k); cv.text(end - w, y + z(13.0), &s, REGULAR, 11.5 * k, crate::progress::tint(p, t)); end -= w + z(8.0); }
            cv.fit(x, y + z(13.0), end - x, crate::logos::agent(p).unwrap_or(p), REGULAR, 12.0 * k, t.muted);
        }
        if let Some(at @ (-1 | 1)) = into { line(cv, r, at); }
        hits.push((r.cut(&clip), hit));
        tall + if inner { 2.0 } else { gap }
    };
    let mut y = 82.0 + isle.is_some() as i32 as f32 - slid;
    let (pins, rest) = a.model.tops();
    let shut = a.set["pinnedCollapsed"] == true;
    for (n, (list, pinned)) in [(&pins, true), (&rest, false)].into_iter().enumerate() {
        if n == 0 && !pins.is_empty() {
            let r = Rect::new(x0, z(y), w - one, z(22.0)); let hot = a.hover == Hit::Pins; let c = if hot { t.fg } else { t.muted };
            cv.icon(x0 as f32 + 15.0 * k, r.y as f32 + 12.0 * k, icon(if shut { "caret-right" } else { "caret-down" }), 10.0 * k, c, false);
            cv.text(x0 + z(24.0), r.y + z(15.8), "Pinned", MEDIUM, 11.0 * k, c);
            let l = pins.len().to_string(); let lw = cv.width(&l, MEDIUM, 11.0 * k); cv.text(x0 + w - one - z(27.0) - lw / 2, r.y + z(15.8), &l, MEDIUM, 11.0 * k, mix(t.sidebar, c, 0.7));
            hits.push((r.cut(&clip), Hit::Pins)); y += 26.0;
        }
        for (folder, id) in list.iter().filter(|_| !(pinned && shut)) {
            if !folder { if let Some(ws) = a.model.ws.iter().find(|w| w.id == *id) { y += row(cv, hits, ws, y, false); } continue; }
            let Some(f) = a.model.folder(id) else { continue };
            let inside: Vec<_> = a.model.ws.iter().filter(|w| w.folder() == Some(id)).collect();
            let r = Rect::new(x0 + z(7.0), z(y + 2.0), w - one - z(14.0), z(36.0));
            let hot = matches!(&a.hover, Hit::Folder(i) | Hit::FolderAdd(i) | Hit::FolderMore(i) if i == id);
            let into = a.side_spot.as_ref().filter(|s| s.folder && s.id == *id).map(|s| s.at);
            if into == Some(0) { cv.round(r, 10.0 * k, mix(t.sidebar, t.accent, 0.14), 1.0, 4.0); cv.frame(r, 10.0 * k, k, t.accent); } else if hot || into.is_some() { cv.round(r, 10.0 * k, t.hover, 1.0, 4.0); }
            let (folded, own) = (f["collapsed"] == true, f["color"].as_str().and_then(hex));
            cv.icon(x0 as f32 + 24.5 * k, r.y as f32 + 18.0 * k, icon(if folded { "folder" } else { "folder-open" }), 15.0 * k, own.unwrap_or(crate::flow::folder(crate::theme::dark(t.bg))), false);
            let pin = f["pinned"] == true;
            cv.fit(x0 + z(40.0), r.y + z(22.0), r.w - z(if hot { 92.0 } else if pin { 88.0 } else { 70.0 }), f["label"].as_str().unwrap_or("Folder"), MEDIUM, 13.0 * k, own.unwrap_or(t.fg));
            hits.push((r.cut(&clip), Hit::Folder(id.clone())));
            if hot {
                for (i, (c, hit)) in [(PLUS, Hit::FolderAdd(id.clone())), (icon("dots-three"), Hit::FolderMore(id.clone()))].into_iter().enumerate() {
                    let b = Rect::new(r.x + r.w - z(60.0) + z(28.0 * i as f32), r.y + z(4.0), z(28.0), z(28.0)); let on = a.hover == hit;
                    if on { cv.round(b, 10.0 * k, t.surface, 1.0, 4.0); } cv.icon(b.x as f32 + 14.0 * k, b.y as f32 + 14.0 * k, c, 15.0 * k, if on { t.fg } else { t.muted }, false); hits.push((b.cut(&clip), hit));
                }
            } else {
                if pin { cv.icon((r.x + r.w) as f32 - 42.0 * k, r.y as f32 + 18.0 * k, icon("push-pin-simple"), 10.0 * k, mix(t.sidebar, t.accent, 0.7), false); }
                let n = inside.len().to_string(); let nw = cv.width(&n, REGULAR, 11.0 * k); cv.text(r.x + r.w - z(20.0) - nw / 2, r.y + z(22.0), &n, REGULAR, 11.0 * k, t.dim);
            }
            let start = y; y += 40.0;
            // Put away, a folder still shows the workspace that is open.
            let inside: Vec<_> = inside.into_iter().filter(|w| !folded || w.id == a.model.active).collect();
            if !inside.is_empty() { let from = y; for ws in inside { y += row(cv, hits, ws, y, true); } cv.fill(Rect::new(x0 + z(24.0), z(from + 2.0), one, z(y - from - 9.0)), t.line_side); }
            if let Some(at @ (-1 | 1)) = into { line(cv, Rect::new(x0, z(start), w - one, z(y - start)), at); }
            y += gap;
        }
        if n == 0 && !pins.is_empty() { cv.fill(Rect::new(x0 + z(8.0), z(y + 4.0), w - one - z(16.0), one), t.border); y += 13.0; }
    }
    let tall = (z(y + slid + 4.0) - (clip.y + clip.h)).max(0);
    cv.reel(Rect::new(x0, clip.y, w - one, clip.h), a.side_top.min(tall), 0, 0); cv.bar(Rect::new(x0, clip.y, w - one, clip.h), a.side_top.min(tall), tall, k, t.fg);
    cv.clip = was;
    tall
}

impl App {
    /// Where what is dragged would go in the sidebar, if it may.
    pub fn side_spot_at(&self, what: &Spot) -> Option<Spot> {
        let (x, y) = self.pointer();
        if !self.in_side(x) || y < self.z(74.0) { return None; }
        let list: Vec<(Rect, Spot)> = self.hits.iter().filter_map(|(r, h)| Some((*r, match h { Hit::Ws(i) => Spot { folder: false, id: i.clone(), at: 0 }, Hit::Folder(i) => Spot { folder: true, id: i.clone(), at: 0 }, _ => return None }))).collect();
        let (r, s) = list.iter().min_by_key(|(r, _)| if r.has(x, y) { -1 } else { (y - r.y - r.h / 2).abs() })?;
        if s.id == what.id { return None; }
        let part = (y - r.y) as f32 / r.h.max(1) as f32; let half = if part < 0.5 { -1 } else { 1 };
        let within = |id: &str| self.model.ws.iter().find(|w| w.id == id).and_then(|w| w.folder());
        if what.folder { // a folder goes beside what is at the top level
            return Some(match within(&s.id) { Some(f) if f == what.id => return None, Some(f) => Spot { folder: true, id: f.into(), at: 1 }, None => Spot { at: half, ..s.clone() } });
        }
        if !s.folder { return Some(Spot { at: half, ..s.clone() }); }
        let open = self.model.folder(&s.id).is_some_and(|f| f["collapsed"] != true) && self.model.ws.iter().any(|w| w.folder() == Some(&s.id));
        let at = if open { if part < 0.5 { -1 } else if part <= 1.05 { 0 } else { 1 } } else if part < 0.34 { -1 } else if part < 0.66 { 0 } else { 1 };
        Some(Spot { at, ..s.clone() })
    }
    pub fn side_drop(&mut self, what: &Spot, to: &Spot) { if self.model.put(what.folder, &what.id, to.folder, &to.id, to.at) { self.all = true; self.touch(); } }
    pub fn pin(&mut self, folder: bool, id: &str) {
        if folder { if let Some(f) = self.model.folders.iter_mut().find(|f| f["id"] == id) { let on = f["pinned"] != true; if on { f["pinned"] = json!(true); } else if let Some(o) = f.as_object_mut() { o.remove("pinned"); } } }
        else if let Some(w) = self.model.ws.iter_mut().find(|w| w.id == id) { if w.raw.remove("pinned").is_none_or(|p| p != true) { w.raw.insert("pinned".into(), json!(true)); } }
        self.all = true; self.touch();
    }
}
