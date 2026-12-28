//! Painting the window, as the original's style sheet has it.
use crate::app::*;
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::paint::{Canvas, Rect};
use crate::term::{self, Caret};
use crate::theme::{mix, Rgb};

/// Paint what changed. Returns whether that is all of it, else which parts.
pub fn paint(a: &mut App, px: &mut [u32], age: u8) -> (bool, Vec<Rect>) { let r = paint_(a, px, age); if a.hand_due() { a.all = true; paint_(a, px, 1); return (true, vec![]); } r }
/// All of it worked out again, but only these pixels painted: see roll.rs.
pub fn again(a: &mut App, px: &mut [u32], limit: Rect) {
    let (w, h) = a.size; let whole = Rect::new(0, 0, w, h); let held = match (&a.drag, &a.hover) { (Some(crate::app::Drag::Rail(r, _)), _) => Some(*r), (None, Hit::Rail(x, y)) => Some((*x, *y)), _ => None }; let dark = !a.blink_on;
    let over = a.sheet.is_some() || a.past.is_some(); let act = a.active(); let mut fonts = std::mem::replace(&mut a.fonts, crate::font::Fonts::none());
    if over { let b = &a.motion.behind; let r = limit.cut(&whole); if let (true, Some(d)) = (px.is_empty(), &mut fonts.deck) { d.back_of(crate::deck::BEHIND, r); } else { for y in r.y..r.y + r.h { let s = (y * w + r.x) as usize; px[s..s + r.w as usize].copy_from_slice(&b.px[s..s + r.w as usize]); } } a.hits.truncate(b.hits); }
    let mut cv = Canvas::new(px, w, whole, &mut fonts); cv.limit = Some(limit); (cv.held, cv.dark) = (held, dark);
    if over { let frost = a.motion.behind.frost; cv.skip = frost; overlay(a, &mut cv, frost); a.writes = std::mem::take(&mut cv.typed); a.spot = cv.spot; let new = std::mem::take(&mut cv.areas); a.areas.truncate(a.low); a.areas.extend(new); }
    else {
        a.hits.clear(); a.spins.clear(); let sweep = a.sweep.take(); let mut done = vec![]; chrome(a, &mut cv);
        for i in 0..a.panes.len() { if !a.panes[i].sub { pane(a, &mut cv, i, true, 1, &act, &mut done); let r = a.panes[i].rect; maxed(a, &mut cv, i, &[r]); } }
        a.sweep = sweep; let new = std::mem::take(&mut cv.areas); a.noted(new, true, &[]); if cv.spot.is_some() { a.spot = cv.spot; }
    }
    a.reels = std::mem::take(&mut cv.reels); a.fonts = fonts;
}
fn paint_(a: &mut App, px: &mut [u32], age: u8) -> (bool, Vec<Rect>) {
    let held = match (&a.drag, &a.hover) { (Some(crate::app::Drag::Rail(r, _)), _) => Some(*r), (None, Hit::Rail(x, y)) => Some((*x, *y)), _ => None }; let dark = !a.blink_on;
    let (w, h) = a.size;
    let whole = Rect::new(0, 0, w, h);
    let over = a.menu.is_some() || a.dialog.is_some() || a.find.is_some() || a.past.is_some() || a.tip.is_some() || a.refer.is_some() || a.dropped_note.is_some() || a.attach_on.is_some() || a.lift.as_ref().is_some_and(|l| l.1) || a.toasts.any() || a.sheet.is_some() || a.turn_shown() || a.numbers.is_some() || a.peek || a.motion.peep.is_some();
    let mut fonts = std::mem::replace(&mut a.fonts, crate::font::Fonts::none());
    // Only what is over the window changed: the window itself is as it was.
    let quick = a.motion.behind.on && !a.all && !a.near && age == 1 && !a.news() && a.motion.behind.px.len() == px.len(); let near = std::mem::take(&mut a.near); a.top = false;
    if quick {
        let b = &a.motion.behind; if let (true, Some(d)) = (px.is_empty(), &mut fonts.deck) { d.back_of(crate::deck::BEHIND, whole); d.all_new(true); } else { px.copy_from_slice(&b.px); } let (n, frost) = (b.hits, b.frost); a.hits.truncate(n); let mut cv = Canvas::new(px, w, whole, &mut fonts); cv.skip = frost; cv.under = std::mem::take(&mut a.covers); for u in &mut cv.under { u.holes.truncate(u.low); } (cv.held, cv.dark) = (held, dark);
        if over { overlay(a, &mut cv, frost); a.writes = std::mem::take(&mut cv.typed); a.spot = cv.spot; a.beam = cv.beam.take(); let new = std::mem::take(&mut cv.areas); a.popped.append(&mut cv.pops); a.areas.truncate(a.low); a.areas.extend(new); a.reels = std::mem::take(&mut cv.reels); } else { a.motion.behind = Default::default(); } a.covers = std::mem::take(&mut cv.under);
        a.fonts = fonts; a.all = std::mem::take(&mut a.again); return (true, vec![]);
    }
    let all = a.all || near || a.repaint || age != 1 || over; a.repaint = false;
    let mut cv = Canvas::new(px, w, whole, &mut fonts); (cv.held, cv.dark) = (held, dark); if !all { cv.under = std::mem::take(&mut a.covers); for u in &mut cv.under { u.holes.truncate(u.low); u.low = 0; } }
    let mut done: Vec<Rect> = vec![];
    if all { if let Some(d) = cv.deck() { d.all_new(false); } a.hits.clear(); a.spins.clear(); a.sweep = None; chrome(a, &mut cv); } else { if let Some((r, was)) = &a.sweep { sweep(&mut cv, *r, was, a.theme.accent); done.push(*r); } for (r, g, c) in &a.spins { cv.fill(*r, *g); crate::shelf::spinner(&mut cv, *r, *c, crate::shelf::turn()); done.push(*r); } }
    let act = a.active();
    let everything = all;
    for i in 0..a.panes.len() {
        if a.panes[i].sub { continue; }
        // A window over the others is painted again where something under it was.
        let (rect, k) = (a.panes[i].rect, a.scale);
        let float = a.panes[i].float.then(|| a.panes[i].tab.clone().unwrap());
        let reach = crate::groups::window_reach(rect, k);
        let under: Vec<Rect> = if float.is_some() && !all { done.iter().map(|d| d.cut(&reach)).filter(|d| d.w > 0 && d.h > 0).collect() } else { vec![] };
        let all = everything || !under.is_empty();
        let kept = if float.is_some() && all {
            if everything { crate::groups::window_shade(&mut cv, rect, k); } else { for u in &under { cv.clip = *u; crate::groups::window_shade(&mut cv, rect, k); } cv.clip = whole; done.push(rect); }
            let kept = std::mem::take(&mut a.hits); let mut h = vec![]; crate::groups::window(a, &mut cv, rect, float.as_ref().unwrap(), &mut h); a.hits = h; Some(kept)
        } else { None };
        let n = done.len(); pane(a, &mut cv, i, all, age, &act, &mut done); let new = if all { vec![rect] } else { done[n..].to_vec() }; maxed(a, &mut cv, i, &new);
        if let (Some(mut kept), Some(t)) = (kept, float) {
            let mut new = std::mem::take(&mut a.hits); new.insert(0, (rect, Hit::Float(t.clone())));
            if everything { kept.append(&mut new); } else if let Some(at) = kept.iter().position(|h| h.1 == Hit::Float(t.clone())) { let end = kept[at + 1..].iter().position(|h| matches!(h.1, Hit::Float(_))).map_or(kept.len(), |n| at + 1 + n); kept.splice(at..end, new); }
            a.hits = kept;
        }
    }
    let new = std::mem::take(&mut cv.areas); a.popped.append(&mut cv.pops); a.noted(new, all, &done); if all { a.spot = None; a.beam = None; a.reels = std::mem::take(&mut cv.reels); } else { cv.reels.clear(); }
    for u in &mut cv.under { u.low = u.holes.len(); }
    if over {
        let b = &mut a.motion.behind; let mut kept = std::mem::take(&mut b.px); kept.clear(); kept.extend_from_slice(cv.px); if let Some(d) = cv.deck() { d.keep_of(crate::deck::BEHIND, whole); } (b.hits, b.on, b.frost, b.at) = (a.hits.len(), true, false, Some(std::time::Instant::now())); cv.kept = Some(kept);
        cv.typed.clear(); overlay(a, &mut cv, false); a.writes = std::mem::take(&mut cv.typed); let new = std::mem::take(&mut cv.areas); a.popped.append(&mut cv.pops); a.areas.extend(new); a.reels = std::mem::take(&mut cv.reels); a.motion.behind.px = cv.kept.take().unwrap_or_default();
    } else if a.motion.behind.on { a.motion.behind = Default::default(); }
    a.covers = std::mem::take(&mut cv.under); if cv.spot.is_some() { a.spot = cv.spot; a.beam = cv.beam.take(); } a.fonts = fonts;
    #[cfg(debug_assertions)] middles(a);
    a.all = std::mem::take(&mut a.again);
    if all { (true, vec![]) } else { (false, done) }
}

/// With TV_CENTRE set: tells which icons are not in the middle of the button they are in, and where they are drawn.
#[cfg(debug_assertions)] fn middles(a: &App) {
    static TOLD: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(vec![]); let l = std::mem::take(&mut *crate::paint::ICONS_AT.lock().unwrap()); if std::env::var_os("TV_CENTRE").is_none() { return; }
    for (x, y, size, code, at) in l {
        let Some((r, h)) = a.hits.iter().filter(|h| h.0.has(x as i32, y as i32)).min_by_key(|h| h.0.w as i64 * h.0.h as i64) else { continue }; if r.h as f32 > 64.0 * a.scale { continue; }
        let (dx, dy) = (x - r.x as f32 - r.w as f32 / 2.0, y - r.y as f32 - r.h as f32 / 2.0); let square = (r.w as f32) < 1.5 * r.h as f32; if dy.abs() <= 0.51 && (!square || dx.abs() <= 0.51) { continue; }
        let s = format!("[centre] {}:{} U+{code:x} {size:.1} in {}x{} off {} {dy:+.2} {:.60}", at.file(), at.line(), r.w, r.h, if square { format!("{dx:+.2}") } else { "-".into() }, format!("{h:?}")); let mut t = TOLD.lock().unwrap(); if !t.contains(&s) { eprintln!("{s}"); t.push(s); }
    }
}

/// The band of light that crosses the open tab while its agent works.
fn sweep(cv: &mut Canvas, r: Rect, was: &[u32], c: Rgb) {
    let p = (crate::chat::now() % 1400) as f32 / 1400.0; let e = if p < 0.5 { 2.0 * p * p } else { 1.0 - 2.0 * (1.0 - p) * (1.0 - p) }; let half = r.w as f32 / 2.0; let at = half * (3.0 * e - 1.0);
    let light: Vec<f32> = (0..r.w).map(|x| { let d = (x as f32 + 0.5 - at) / half; if (0.0..=1.0).contains(&d) { 0.25 * (1.0 - (2.0 * d - 1.0).abs()) } else { 0.0 } }).collect();
    if let Some(d) = cv.deck() { d.back(crate::deck::SWEEP, r); for (x, l) in light.iter().enumerate().filter(|l| *l.1 > 0.0) { d.quad(Rect::new(r.x + x as i32, r.y, 1, r.h), [0.0; 4], [0.0; 4], c, *l, crate::deck::FILL, 0); } return; }
    for y in 0..r.h { let row = &was[(y * r.w) as usize..][..r.w as usize]; let to = &mut cv.px[((r.y + y) * cv.w + r.x) as usize..][..r.w as usize]; for ((t, w), l) in to.iter_mut().zip(row).zip(&light) { *t = if *l > 0.0 { mix(*w, c, *l) } else { *w }; } }
}

/// What a pane shows, or what is new of it.
/// The speaker over a tab's icon, while its page makes sound or is muted.
pub fn speaker(cv: &mut Canvas, t: &crate::theme::Theme, k: f32, b: Rect, mute: bool, hot: bool, ground: Rgb) {
    if hot { cv.round(b, 6.0 * k, mix(ground, t.fg, 0.1), 1.0, 4.0); }
    cv.icon(b.x as f32 + b.w as f32 / 2.0, b.y as f32 + b.h as f32 / 2.0, crate::icons::icon(if mute { "speaker-x" } else { "speaker-high" }), 14.0 * k, if !mute { t.accent } else if hot { t.fg } else { t.muted }, false);
}
pub fn pane(a: &mut App, cv: &mut Canvas, i: usize, all: bool, age: u8, act: &Option<String>, done: &mut Vec<Rect>) {
        let p = &a.panes[i];
        let (area, tab, tv) = (p.area, p.tab.clone(), p.tv.clone());
        let Some(tv) = tv else { if tab.as_ref().is_some_and(|t| a.is_chat(t)) { let id = tab.unwrap(); let n = done.len(); crate::chatview::paint(a, cv, a.cuts.get(&id).map_or(area, |c| c.chat), &id, all, age, done); let news = done.len() > n; crate::panel::paint(a, cv, &id, all, news, age, act, done); } else if tab.as_ref().is_some_and(|t| a.web.page(t).is_some()) { web(a, cv, area, &tab.unwrap(), all, age, done); } else if all { other(a, cv, area, tab); } return };
        if let Some(id) = tab.as_ref().filter(|t| a.cli.contains_key(*t) && a.cuts.contains_key(*t)) { crate::panel::paint(a, cv, id, all, false, age, act, done); }
        let focused = act.is_some() && tab == *act;
        let (x, y) = a.grid_origin(area);
        if all { cv.fill(area, a.theme.bg); a.hits.insert(0, (area, Hit::Term(tab.clone().unwrap()))); }
        let ty = a.ty_of(tab.as_ref().unwrap()); let back = a.back_of(tab.as_ref().unwrap(), area); let p = &a.panes[i];
        if let (true, Some(b)) = (all, &back) { b.draw(cv, area); }
        let (rows, last) = (&p.rows, &p.last);
        let want = |r: usize| all || rows.get(r) == Some(&true) || age == 2 && last.get(r) == Some(&true);
        let caret = if !focused || !a.focused || a.dialog.is_some() || a.finding() || a.sheet.is_some() { Caret::Hollow } else if a.blink_on { Caret::Full } else { Caret::Hidden };
        let s = tv.screen.lock();
        term::paint(cv, &s, &a.theme, ty, area, x, y, &want, caret, back.as_deref()); if let Some(r) = crate::marks::read_tag(cv, &a.theme, a.scale, &s, area) { if !all { done.push(r); } }
        let n = s.size.rows;
        drop(s);
        let id = tab.clone().unwrap();
        if let Some(t) = a.thumb(area, &tv) {
            let strip = Rect::new(t.x - a.z(2.0), area.y, area.x + area.w - t.x + a.z(2.0), area.h);
            let hot = a.hover == Hit::Thumb(tab.clone().unwrap());
            if all { a.hits.push((t, Hit::Thumb(tab.unwrap()))); } else { cv.fill(strip, a.theme.bg); if let Some(b) = &back { b.draw(cv, strip); } done.push(strip); if let Some(h) = a.hits.iter_mut().find(|h| h.1 == Hit::Thumb(tab.clone().unwrap())) { h.0 = t; } else { a.again = true; } }
            cv.round(t, a.scale * 3.0, a.theme.fg, if hot { 0.25 } else { 0.12 }, 2.0);
        }
        if !all { let mut r = 0; while r < n { let from = r; while r < n && want(r) { r += 1; } if r > from { done.push(Rect::new(area.x, y + from as i32 * ty.h, area.w, (r - from) as i32 * ty.h).cut(&area)); } r += 1; } }
        if a.picked.contains(&id) { let c = a.theme.palette[3]; cv.dashes(area, a.z(2.0), c); }
        if a.locked(&id) && !a.unnoted.contains(&id) { let r = crate::groups::lock_note(a, area); if all || (0..n).any(|w| want(w) && y + w as i32 * ty.h < r.y + r.h) { crate::groups::paint_lock(a, cv, area, &id, all); if !all { done.push(r); } } }
        let p = &mut a.panes[i];
        std::mem::swap(&mut p.rows, &mut p.last);
        p.rows.clear(); p.rows.resize(n, false);
        if all { p.last.clear(); p.last.resize(n, true); }
    }

/// The one pane that fills the workspace has a frame, and says so in its corner. `new`: what of it was painted just now.
fn maxed(a: &App, cv: &mut Canvas, i: usize, new: &[Rect]) {
    let p = &a.panes[i]; if p.float || p.sub || a.filled.is_some() || !a.is_max(&p.group) { return; } let (r, k, t) = (p.rect, a.scale, &a.theme); let z = |v: f32| (v * k).round() as i32; let (two, one) = (z(2.0).max(1), z(1.0).max(1)); let was = cv.clip;
    let tag = a.max_tag(r, cv.width("Maximized", MEDIUM, 11.0 * k)); let left = tag.x < r.x + r.w / 2; let line = mix(t.surface, t.accent, 0.35);
    for n in new { cv.clip = n.cut(&was); if cv.clip.w <= 0 || cv.clip.h <= 0 { continue; }
        for e in [Rect { h: two, ..r }, Rect { y: r.y + r.h - two, h: two, ..r }, Rect { y: r.y + two, h: r.h - 2 * two, w: two, ..r }, Rect { x: r.x + r.w - two, y: r.y + two, w: two, h: r.h - 2 * two }] { cv.shade(e, t.accent, 0.7); }
        // One of its corners is round: the others are beyond what shows.
        let c = tag.cut(&cv.clip); cv.clip = c; let b = if left { Rect { x: tag.x - z(12.0), w: tag.w + z(12.0), h: tag.h + z(12.0), ..tag } } else { Rect { w: tag.w + z(12.0), h: tag.h + z(12.0), ..tag } }; cv.fill(Rect { x: if left { tag.x } else { tag.x + z(6.0) }, w: tag.w - z(6.0), ..tag }, t.surface); cv.round(b, 6.0 * k, t.surface, 1.0, 4.0); cv.frame(b, 6.0 * k, one as f32, line);
        cv.text(tag.x + z(8.0), tag.y + z(14.0), "Maximized", MEDIUM, 11.0 * k, t.accent);
    } cv.clip = was;
}
/// A tab this window can't show.
fn other(a: &mut App, cv: &mut Canvas, r: Rect, tab: Option<String>) {
    cv.fill(r, a.theme.bg);
    let Some(t) = tab else { return };
    let l = if a.model.now().and_then(|w| w.tab(&t)).is_some() { "This tab opens in the complete app" } else { return };
    let (sz, mid) = (13.0 * a.scale, (r.x + r.w / 2, r.y + r.h / 2));
    cv.icon(mid.0 as f32, (mid.1 - a.z(26.0)) as f32, CHAT, 20.0 * a.scale, a.theme.dim, false);
    let w = cv.width(l, REGULAR, sz); cv.text(mid.0 - w / 2, mid.1 + a.z(5.0), l, REGULAR, sz, a.theme.muted);
}
/// A browser tab: its toolbar, and the picture of its page.
fn web(a: &mut App, cv: &mut Canvas, area: Rect, tab: &str, all: bool, age: u8, done: &mut Vec<Rect>) {
    let (t, k) = (a.theme.clone(), a.scale);
    let z = |v: f32| (v * k).round() as i32;
    let one = z(1.0).max(1);
    let (page, more) = a.page_rects(tab, area);
    if all && page.y > area.y {
        let r = Rect { h: page.y.min(more.as_ref().map_or(page.y, |m| m.1.y)) - area.y, ..area };
        cv.fill(r, t.sidebar); cv.fill(Rect { y: r.y + r.h - one, h: one, ..r }, t.line_side);
        let mut hits = vec![];
        let hov = a.hover.clone();
        let held = a.page_blocked(tab); let p = a.web.page(tab).unwrap();
        let (none, y) = (crate::web::is_blank(&p.url), r.y + z(5.5));
        let mut button = |cv: &mut Canvas, x: i32, icon: u32, on: On, able: bool, lit: bool| {
            let (b, hit) = (Rect::new(x, y, z(28.0), z(28.0)), Hit::Web(tab.to_owned(), on));
            let able = able && (!held || matches!(on, On::Ask | On::Out | On::Float | On::More)); let hot = able && hov == hit;
            let (hot, lit) = if icon == DOTS { (hot || lit, false) } else { (hot, lit) }; if hot || lit { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); }
            cv.icon(b.x as f32 + b.w as f32 / 2.0, b.y as f32 + b.h as f32 / 2.0, icon, 15.0 * k, if lit { t.accent } else if hot { t.fg } else if able { t.muted } else { mix(t.sidebar, if held { t.muted } else { t.dim }, 0.45) }, false);
            if able { hits.push((b, hit)); }
        };
        // Beside a chat the bar is slimmer, and has everything at any width.
        let side = a.extras.contains_key(tab); let floats = side && a.pane(tab).is_some_and(|p| p.float); let step = z(if side { 30.0 } else { 32.0 }); let gap = step - z(28.0);
        let mut x = r.x + z(6.0);
        for (icon, on, able) in [(0xe06e, On::Back, p.back || side), (0xe06f, On::Forward, p.forward || side), (if p.loading { CLOSE } else { RELOAD }, On::Reload, !none || side)] { button(cv, x, icon, on, able, false); x += step; }
        let mut right = r.x + r.w - z(if side { 6.0 } else { 8.0 });
        // In a narrow pane the address comes first: buttons it has no room for go, from the left.
        let room = ((right - x - z(100.0)) / z(32.0)).clamp(1, 4) as usize; let room = if side { 5 } else { room };
        for (icon, on, able, lit) in [(DOTS, On::More, true, a.lit_chip(tab, "more")), (OUT, On::Out, !none || side, false), (crate::icons::icon("picture-in-picture"), On::Float, true, false), (0xe509, On::Pick, !none || side, p.picking), (0xe47e, On::Ask, true, a.asks_open(tab))].into_iter().filter(|b| match b.1 { On::Float => side && !floats, On::Out => !floats, _ => true }).take(room) { right -= z(28.0); button(cv, right, icon, on, able, lit); right -= gap; }
        if !side && p.zoomed() && right - x > z(150.0) {
            let l = format!("{}%", p.zoom); let w = cv.width(&l, REGULAR, 11.0 * k) + z(16.0); right -= w;
            let (b, hit) = (Rect::new(right, y, w, z(28.0)), Hit::Web(tab.to_owned(), On::Zoom)); let hot = hov == hit;
            if hot { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } cv.text(b.x + z(8.0), b.y + z(18.0), &l, REGULAR, 11.0 * k, if hot { t.fg } else { t.muted }); hits.push((b, hit)); right -= z(4.0);
        }
        let f = if side { Rect::new(x + z(4.0), y, (right - x - z(8.0)).max(z(20.0)), z(28.0)) } else { Rect::new(x + z(4.0), r.y + z(4.5), (right - x - z(4.0)).max(z(20.0)), z(30.0)) };
        let on = a.bar.as_deref() == Some(tab);
        let hit = Hit::Web(tab.to_owned(), On::Url);
        crate::sheet::entry(cv, f, &t, k, 16.0, on, hov == hit);
        let (tx, base, w, us) = if side { (f.x + z(11.0), f.y + z(18.2), f.w - z(22.0), 12.0 * k) } else { (f.x + z(13.0), f.y + z(19.4), f.w - z(26.0), 12.5 * k) };
        if p.bar.text.is_empty() { mono(cv, tx, base, w, "Search or enter URL\u{2026}", us, t.dim); }
        if on { mono_field(cv, &p.bar, tx, base, w, us, &t, k); } else { mono(cv, tx, base, w, &p.bar.text, us, t.fg); }
        hits.push((f, hit));
        a.hits.splice(0..0, hits);
        if let Some((s, _)) = &more { let hit = Hit::ToolSash(tab.into()); cv.fill(*s, if hov == hit { t.accent } else { t.line }); a.hits.push((*s, hit)); }
    }
    let spots = [Some((tab.to_owned(), page)), more.map(|m| (crate::web::tools(tab), m.1))];
    for (id, r) in spots.into_iter().flatten() {
        if all { let mut l = vec![(r, Hit::Page(id.clone()))]; let mut f = std::mem::replace(cv.fonts, crate::font::Fonts::none()); l.extend(a.over_hits(&id, r, &mut f)); l.extend(a.pilot_hits(&id, r, &mut f)); *cv.fonts = f; a.hits.splice(0..0, l); }
        let (mid, sz) = ((r.x + r.w / 2, r.y + r.h / 2), 13.0 * k);
        let Some(p) = a.web.pages.get_mut(&id) else { if all { cv.fill(r, t.bg); } continue };
        let here = p.pic.as_ref().filter(|_| !p.off());
        let (direct, loading) = (p.direct, p.loading); let fault = p.failed.clone(); let note = if fault.is_some() { "!".into() } else if crate::web::is_blank(&p.url) && !id.ends_with("#tools") { "Enter a URL or search term above".into() } else { String::new() };
        let news = if all && cv.deck().is_some() { p.news.clone() } else { vec![] }; let mut parts: Vec<Rect> = if all { vec![r] } else { let l = if age == 2 { &p.last[..] } else { &[] }; p.news.iter().chain(l).map(|n| Rect { x: n.x + r.x, y: n.y + r.y, ..*n }.cut(&r)).filter(|n| n.w > 0 && n.h > 0).collect() };
        p.last = if all { vec![Rect::new(0, 0, r.w, r.h)] } else { std::mem::take(&mut p.news) }; p.news.clear();
        if !note.is_empty() {
            if parts.is_empty() { continue; }
            cv.fill(r, t.bg);
            if let Some(f) = fault { broken(a, cv, &id, r, &f); } else {
                cv.icon(mid.0 as f32, (mid.1 - z(32.0)) as f32, GLOBE, 28.0 * k, t.dim, false);
                let w = cv.width(&note, REGULAR, sz).min(r.w - z(24.0)); cv.fit(mid.0 - w / 2, mid.1 + z(5.0), w + z(2.0), &note, REGULAR, sz, t.muted);
            }
            parts = vec![r];
        } else if let Some(c) = here {
            // A page that is still being drawn at its new size leaves a part free.
            if all && c.w > 0 && c.h > 0 && (c.w < r.w || c.h < r.h) { let seen = r.cut(&cv.whole()); for y in seen.y..seen.y + seen.h { let from = if y - r.y < c.h { c.w } else { 0 }; let ink = c.at(c.w - 1, (y - r.y).min(c.h - 1)).unwrap_or(0xffffff) & 0xffffff; cv.fill(Rect::new(r.x + from, y, r.w - from, 1), ink); } }
            for n in &parts { c.page(cv, &id, r.x, r.y, *n, all, &news); }
        } else { for n in &parts { cv.fill(*n, t.bg); } }
        // From here on it is what lies over the page.
        if direct && !parts.is_empty() { cv.cover(&id, r); }
        if loading && !id.ends_with("#tools") && !parts.is_empty() {
            let at = (tv_core::util::now_ms() % 1600) as f32 / 1600.0;
            let (from, to) = ((at * 1.4 - 0.4).clamp(0.0, 1.0), (at * 1.4).clamp(0.0, 1.0));
            cv.fill(Rect::new(r.x + (from * r.w as f32) as i32, r.y, ((to - from) * r.w as f32) as i32, z(2.0)), t.accent);
        }
        // What an agent does there, and the bar to ask one, lie over it.
        let laid = direct && a.laid(&id); if laid && !parts.is_empty() {
            // On a layer over the page's window, but for what one can click.
            let under = std::mem::take(&mut cv.under); for n in &parts { a.over_paint(cv, &id, r, *n); a.pilot_paint(cv, &id, r, *n); } cv.under = under;
            let mut f = std::mem::replace(cv.fonts, crate::font::Fonts::none()); let l: Vec<Rect> = a.over_solid(&id, r, &mut f).into_iter().chain(a.pilot_solid(&id, r, &mut f)).collect(); *cv.fonts = f; a.lay.solid(&id, l); a.lay.new.push((id.clone(), r, all, parts.clone()));
        }
        if !laid && (a.over.contains_key(&id) || a.asks_open(&id)) && a.web.page(&id).is_some_and(|p| !p.direct || p.pic.is_some()) { for n in &parts { if parts.len() > 1 { if let Some(c) = a.web.page(&id).and_then(|p| p.pic.as_ref().filter(|_| p.failed.is_none())) { c.paint(cv, r.x, r.y, *n); } } a.over_paint(cv, &id, r, *n); a.pilot_paint(cv, &id, r, *n); } }
        if !all { done.append(&mut parts); }
    }
}
/// What is there instead of a page: what went wrong, and what can be done.
fn broken(a: &mut App, cv: &mut Canvas, id: &str, r: Rect, f: &crate::web::Fault) {
    use crate::web::Fault; let (t, k) = (a.theme.clone(), a.scale); let z = |v: f32| (v * k).round() as i32; let side = a.extras.contains_key(id) || id.ends_with("#tools"); let was = cv.clip; cv.clip = r.cut(&was); let mid = r.x + r.w / 2;
    let url = a.web.page(id).map(|p| p.url.clone()).unwrap_or_default(); let own = |u: &str| crate::web::host(u).unwrap_or_else(|| u.to_owned());
    let other = match f { Fault::Engine(_) if !a.web.alien => None, Fault::Engine(_) => a.web.exe().and_then(|e| crate::driver::better(&e)), _ => None };
    let get = matches!(f, Fault::Absent) || matches!(f, Fault::Engine(_)) && a.web.alien && !a.web.exe().is_some_and(|e| tv_core::engine::is_own(&e)) && crate::getweb::can(); let coming = a.engine_get.filter(|_| get);
    // Size, height and colour of each line; the address in the letters of code.
    let (head, lines, again): (String, Vec<(String, f32, bool)>, &str) = match f {
        Fault::Reach(u, _) if side => (format!("Can\u{2019}t reach {}", own(if u.is_empty() { &url } else { u })), vec![], "Try again"),
        Fault::Reach(u, why) => { let off = ["CONNECT", "TIMED_OUT", "NOT_RESOLVED", "UNREACHABLE"].iter().any(|w| why.contains(w)); ("Can't reach this page".into(), vec![(if u.is_empty() { url.clone() } else { u.clone() }, 12.0, true), (if off { "Cannot connect to the site. It may be offline or unreachable." } else { "Failed to load page." }.into(), 12.0, false), (why.trim_start_matches("net::").to_owned(), 12.0, false)], "Try again") }
        Fault::Crash => ("This page crashed".into(), if side { vec![] } else { vec![("The browser process for this tab stopped responding.".into(), 13.0, false)] }, if side { "Try again" } else { "Reload" }),
        Fault::Absent => ("Tabs need a browser to show pages".into(), vec![("There is none on this computer yet. TerminalVibe can download Chromium for it, about 200 MB: Google's Chrome for Testing. It stays in TerminalVibe's own folder, and can be removed in the settings.".into(), 13.0, false)], "Try again"),
        Fault::Engine(l) => ("The page can't be shown".into(), vec![(l.clone(), 13.0, false)], "Try again"),
    };
    let wide = (r.w - z(48.0)).min(z(420.0)).max(1); let rows: Vec<(String, f32, bool)> = lines.into_iter().flat_map(|(l, s, m)| if m { let n = ((wide as f32 / (0.6 * s * k)) as usize).max(4); let c: Vec<char> = l.chars().take(n * 4).collect(); c.chunks(n).map(|c| (c.iter().collect(), s, true)).collect::<Vec<_>>() } else { wrap(cv, &l, wide, s * k).into_iter().map(|l| (l.into_iter().map(|w| w.0).collect::<String>().trim_end().to_owned(), s, false)).collect() }).collect();
    let (ic, hs, gap) = if side { (20.0, 13.0, 12.0) } else { (32.0, 15.0, 12.0) }; let tall = z(ic) + z(gap) + z(20.0) + rows.len() as i32 * z(20.0) + if rows.is_empty() { 0 } else { z(8.0) } + z(12.0) + z(32.0); let mut y = r.y + ((r.h - tall) / 2).max(z(12.0));
    cv.icon(mid as f32, y as f32 + ic * k / 2.0, WARN, ic * k, if *f == Fault::Crash && !side { t.error } else { t.dim }, false); y += z(ic) + z(gap);
    let (w, weight, c) = if side { (REGULAR, REGULAR, t.muted) } else { (SEMIBOLD, SEMIBOLD, t.fg) }; let hw = cv.width(&head, w, hs * k).min(wide); cv.fit(mid - hw / 2, y + z(14.6), hw + z(2.0), &head, weight, hs * k, c); y += z(20.0); if !rows.is_empty() { y += z(8.0); }
    for (l, s, m) in rows { if m { let w = (l.chars().count() as f32 * 0.6 * s * k) as i32; mono(cv, mid - w / 2, y + z(14.2), w + z(8.0), &l, s * k, t.muted); } else { let w = cv.width(&l, REGULAR, s * k); cv.text(mid - w / 2, y + z(14.2), &l, REGULAR, s * k, if s > 12.0 { t.muted } else { t.dim }); } y += z(20.0); }
    y += z(12.0); let look = tv_ui::Look::new(t.clone(), k); let away = matches!(f, Fault::Reach(..)) && !side; let mut l = vec![]; if away { l.push(("Open in browser", "arrow-square-out", crate::app::On::Away)); } let swap = other.as_ref().map(|b| format!("Use {}", b.0)); if let Some(s) = &swap { l.push((s, "", crate::app::On::Swap)); }
    if let Some(g) = coming {
        // How far it is, in place of the buttons.
        let line = g.words(); let n = cv.width(&line, REGULAR, 13.0 * k); let s = look.button_width(cv, "Stop", ""); let w = z(200.0).min(wide - s - z(12.0)); let x = mid - (w + z(12.0) + s) / 2;
        cv.round(Rect::new(x, y + z(6.0), w, z(4.0)), 2.0 * k, t.line, 1.0, 4.0); let done = (w as f32 * g.part()) as i32; if done > 0 { cv.round(Rect::new(x, y + z(6.0), done.max(z(4.0)), z(4.0)), 2.0 * k, t.accent, 1.0, 4.0); }
        cv.fit(x, y + z(27.0), w.min(n + z(2.0)), &line, REGULAR, 12.0 * k, t.muted); let b = Rect::new(x + w + z(12.0), y, s, z(32.0)); let hit = Hit::Web(id.to_owned(), crate::app::On::Halt); look.button(cv, b, "Stop", "", tv_ui::look::Tone::Plain, tv_ui::State { hot: (a.hover == hit) as u8 as f32, ..Default::default() }); if !a.hits.iter().any(|h| h.1 == hit) { a.hits.push((b, hit)); }
        cv.clip = was; return;
    }
    let main = if *f == Fault::Absent { crate::app::On::Get } else { crate::app::On::Retry }; if get { l.push((if *f == Fault::Absent { "Download" } else { "Download Chromium" }, "download-simple", crate::app::On::Get)); }
    l.push((again, "", crate::app::On::Retry));
    let ws: Vec<i32> = l.iter().map(|b| look.button_width(cv, b.0, b.1)).collect(); let mut x = mid - (ws.iter().sum::<i32>() + z(8.0) * (l.len() as i32 - 1)) / 2;
    for ((s, i, on), w) in l.into_iter().zip(ws) { let b = Rect::new(x, y, w, z(32.0)); let hit = Hit::Web(id.to_owned(), on); let tone = if on == main && !side && *f != Fault::Crash { tv_ui::look::Tone::Primary } else { tv_ui::look::Tone::Plain }; look.button(cv, b, s, i, tone, tv_ui::State { hot: (a.hover == hit) as u8 as f32, ..Default::default() }); if !a.hits.iter().any(|h| h.1 == hit) { a.hits.push((b, hit)); } x += w + z(8.0); }
    cv.clip = was;
}
pub fn cut_to(t: &str, n: usize) -> String { if t.chars().count() > n { t.chars().take(n.saturating_sub(1)).chain(['\u{2026}']).collect() } else { t.into() } }
/// A line in the terminal's letters, cut off where the room ends.
pub fn mono(cv: &mut Canvas, x: i32, base: i32, w: i32, text: &str, sz: f32, c: Rgb) { cv.mono(x, base, w, text, sz, c); }
fn mono_field(cv: &mut Canvas, f: &Field, x: i32, base: i32, w: i32, sz: f32, t: &crate::theme::Theme, k: f32) { f.paint(cv, x, base, w, sz, 0.6 * sz, t, k); }
/// How wide the window's own buttons are together: as the system draws them, 46 points each on Windows and 32 elsewhere.
pub const CAPS: f32 = if cfg!(windows) { 138.0 } else { 96.0 };
/// Minimize, maximize and close, as Chromium draws them for the system: also over what covers the whole window.
pub fn window_buttons(a: &mut App, cv: &mut Canvas) {
    let (t, k, w) = (a.theme.clone(), a.scale, a.size.0); let win = cfg!(windows); let dark = crate::theme::dark(t.bg);
    let z = |v: f32| (v * k).round() as i32; let one = z(1.0).max(1); let each = CAPS / 3.0; let two = if win { one } else { z(2.0).max(2) };
    for (i, hit) in [Hit::Min, Hit::Max, Hit::Close].into_iter().enumerate() {
        let x = w - z(CAPS - each * i as f32); let r = Rect::new(x, 0, w - z(CAPS - each * (i + 1) as f32) - x, z(TITLE) - one);
        let down = matches!(&a.drag, Some(crate::app::Drag::Cap(h)) if *h == hit); let hot = a.hover == hit && (down || a.drag.is_none()); let red = win && i == 2 && hot; let base = if dark { 0xffffff } else { 0 };
        let c = if red { 0xffffff } else if dark { 0xcdd6f4 } else { t.fg };
        if hot { if red { cv.fill(r, if down { 0xb3271c } else { 0xc42b1c }); } else if win { cv.shade(r, base, if down { 0.2 } else { 0.1 }); } else { let d = z(28.0); cv.round(Rect::new(r.x + (r.w - d) / 2, z(2.0), d, d), d as f32 / 2.0, base, if down { 0.13 } else { 0.077 }, 2.0); } }
        // The signs are 10 points large, on whole pixels.
        let n = z(10.0); let q = Rect::new(r.x + (r.w - n) / 2, z(16.0) - n / 2, n, n);
        let hoop = |cv: &mut Canvas, q: Rect, l: i32| if win { cv.frame(q, 1.5 * k, l as f32, c); } else { for e in [Rect { h: l, ..q }, Rect { w: l, ..q }, Rect { y: q.y + q.h - l, h: l, ..q }, Rect { x: q.x + q.w - l, w: l, ..q }] { cv.fill(e, c); } };
        match i {
            0 if win => cv.fill(Rect::new(q.x, q.y + n / 2, n, one), c), 0 => cv.fill(Rect::new(q.x, q.y + n - two, n, two), c),
            1 if !a.maximized => hoop(cv, q, two),
            1 => { let s = z(if win { 8.0 } else { 7.0 }); hoop(cv, Rect::new(q.x + n - s, q.y, s, s), two); let g = z(2.0);
                if win { let b = Rect::new(q.x, q.y + g, s, s); let was = cv.clip; for part in [Rect { w: g, ..b }, Rect { y: b.y + s - g, h: g, ..b }, Rect { w: s - g, y: b.y + s - g - one, h: g + one, ..b }] { cv.clip = part.cut(&was); hoop(cv, b, one); } cv.clip = was; }
                else { cv.fill(Rect::new(q.x, q.y + g, two, n - g), c); cv.fill(Rect::new(q.x, q.y + n - two, n - g, two), c); } }
            _ => { let (x0, y0, x1, y1) = (q.x as f32, q.y as f32, (q.x + n) as f32, (q.y + n) as f32); let i = if win { 0.0 } else { 0.7 * k }; let l = if win { 1.1 } else { 2.0 } * k; cv.stroke((x0 + i, y0 + i), (x1 - i, y1 - i), l, c); cv.stroke((x1 - i, y0 + i), (x0 + i, y1 - i), l, c); }
        }
        #[cfg(windows)] if i == 1 { crate::caption::place(r); }
        a.hits.push((r, hit));
    }
}
fn chrome(a: &mut App, cv: &mut Canvas) {
    let t = a.theme.clone();
    let (w, h, k) = (a.size.0, a.size.1, a.scale);
    let z = |v: f32| (v * k).round() as i32;
    let one = z(1.0).max(1);
    let hov = a.hover.clone();
    let is = |h: &Hit| *h == hov;
    let mut hits: Vec<(Rect, Hit)> = vec![];
    cv.fill(Rect::new(0, 0, w, h), t.bg); if a.filled.is_some() { return; }
    // Title bar
    let bar = Rect::new(0, 0, w, z(TITLE));
    cv.fill(bar, t.sidebar); cv.fill(Rect { y: bar.h - one, h: one, ..bar }, t.line_side);
    hits.push((bar, Hit::Title));
    let s = 19.7 / 440.0 * k;
    let p = |x: f32, y: f32| (12.0 * k + (x - 30.0) * s, 9.0 * k + (y - 55.0) * s);
    cv.poly(&[p(35.0, 60.0), p(315.0, 200.0), p(35.0, 340.0), p(35.0, 260.0), p(155.0, 200.0), p(35.0, 140.0)], t.fg);
    for y in [60.0, 260.0] { cv.poly(&[p(228.0, y), p(465.0, y), p(465.0, y + 80.0), p(228.0, y + 80.0)], t.fg); }
    let button = |cv: &mut Canvas, hits: &mut Vec<(Rect, Hit)>, r: Rect, icon: u32, size: f32, on: bool, mirror: bool, h: Hit, off: Rgb| {
        let hot = is(&h);
        if on { cv.round(r, 10.0 * k, t.active, 1.0, 4.0); } else if hot { cv.round(r, 10.0 * k, t.hover, 1.0, 4.0); }
        cv.icon(r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0, icon, size * k, if hot || on { t.fg } else { off }, mirror);
        hits.push((r, h));
    };
    button(cv, &mut hits, Rect::new(z(39.7), z(1.5), z(28.0), z(28.0)), 0xe12a, 15.0, a.side, false, Hit::Toggle, t.muted);
    let left = a.shelf_left();
    for (i, (icon, hit, m)) in [(0xe1a4, Hit::Users, false), (0xe4b4, Hit::Tasks, false), (0xe12a, Hit::Threads, true)].into_iter().take(if left { 2 } else { 3 }).enumerate() { let on = hit == Hit::Threads && a.shelf_open(); button(cv, &mut hits, Rect::new(w - z(CAPS + if left { 74.0 } else { 110.0 }) + z(36.0 * i as f32), z(1.5), z(28.0), z(28.0)), icon, 15.0, on, m, hit, t.muted); }
    let kept = std::mem::take(&mut a.hits); window_buttons(a, cv); hits.extend(std::mem::replace(&mut a.hits, kept));
    let mut logos = std::mem::take(&mut a.logos);
    let mut pics = std::mem::take(&mut a.pics);
    let moving = a.slid_to(0); let clip = cv.clip; if let Some(n) = moving { let r = Rect::new(if a.shelf_swap() { w - n } else { 0 }, z(TITLE), n, h - z(TITLE)); cv.clip = r; cv.fill(r, t.sidebar); }
    if a.side || moving.is_some() && a.set["sidebarMode"] == "hidden" { let tall = crate::side::side(a, cv, &mut hits, &mut logos, &mut pics); a.side_tall = tall; if a.side_top > tall { a.side_top = tall; a.again = true; } } else if a.side_px() > 0 { crate::side::strip(a, cv, &mut hits, &mut pics); } cv.clip = clip;
    (a.logos, a.pics) = (logos, pics);
    if a.shelf_px() > 0 || a.shelf_left() && a.side { let clip = cv.clip; if let Some(n) = a.slid_to(1) { cv.clip = Rect::new(if a.shelf_swap() { 0 } else { w - n }, z(TITLE), n, h - z(TITLE)); } crate::shelf::paint(a, cv, &mut hits); cv.clip = clip; }
    // Groups
    let (now, act) = (a.model.now().cloned(), a.owner());
    let mut logos = std::mem::take(&mut a.logos);
    let mut slides = vec![]; let mut turns = vec![];
    let agent = |id: &str| a.running.get(id).filter(|p| crate::logos::agent(p).is_some()); let flips: std::collections::HashMap<String, u8> = a.panes.iter().filter(|p| !p.float && !p.sub).filter_map(|p| Some((p.group.clone(), a.flips(p.tab.as_ref()?)))).collect();
    let sz = 13.0 * k;
    for p in a.panes.iter().filter(|p| !p.float && !p.sub) {
        let Some(g) = now.as_ref().and_then(|w| w.groups().into_iter().find(|g| g.id == p.group)) else { continue };
        let focused = g.tabs.iter().any(|t| Some(&t.id) == act.as_ref());
        let head = Rect { h: z(HEAD), ..p.rect };
        let soft = |c: Rgb, on: Rgb| if focused { c } else { mix(on, c, 0.85) };
        let hb = soft(t.sidebar, t.bg);
        cv.fill(head, hb); cv.fill(Rect { y: head.y + head.h - one, h: one, ..head }, soft(t.line_side, t.bg));
        hits.push((head, Hit::Bar(g.id.clone())));
        let small = p.rect.w < z(300.0);
        let flip = flips.get(&g.id).copied().unwrap_or(0); let split = now.as_ref().is_some_and(|w| w.max.is_some() || w.groups().len() > 1); let aw = if small { z(73.0) } else if split { z(169.0) } else { z(137.0) } + if flip > 0 { z(32.0) } else { 0 };
        let tabs = Rect { w: (head.w - aw).max(0), ..head };
        let was = cv.clip; cv.clip = tabs;
        let widths: Vec<i32> = g.tabs.iter().map(|x| if !g.on_bar(x) { 0 } else { (cv.width(&crate::veil::tab(x), MEDIUM, sz) + z(12.0) + z(34.0) + if agent(&x.id).is_some() || !x.plain() { z(20.0) } else { 0 } + if x.is("locked") { z(21.0) } else { 0 } + if a.progress.contains_key(&x.id) { z(20.0) } else { 0 }).clamp(z(100.0), z(220.0)) }).collect();
        // The button of a group stands before its first tab.
        let chips: Vec<i32> = g.tabs.iter().enumerate().map(|(i, x)| match x.lane().filter(|l| i == 0 || g.tabs[i - 1].lane() != Some(l)).and_then(|l| Some((l, g.lane(l)?))) { Some((l, v)) => crate::groups::chip_width(cv, v, g.tabs.iter().filter(|t| t.lane() == Some(l)).count(), k), None => 0 }).collect();
        let total: i32 = widths.iter().chain(&chips).sum();
        // More tabs than fit: they slide, and the active one is brought into sight.
        let far = (total - tabs.w).max(0);
        let mut slid = a.slid.get(&g.id).cloned().unwrap_or_default();
        let wide = g.tabs.iter().position(|t| t.id == g.active).map_or(0, |i| widths[i]);
        if slid.1 != g.active || slid.2 != tabs.w || slid.3 != wide {
            let i = g.tabs.iter().position(|t| t.id == g.active).unwrap_or(0);
            let (from, room) = (widths[..i].iter().chain(&chips[..=i]).sum::<i32>(), z(18.0));
            slid.0 = slid.0.clamp((from + widths[i] + room - tabs.w).max(0), (from - room).max((from + widths[i] + room - tabs.w).max(0)));
        }
        slid = (slid.0.clamp(0, far), g.active.clone(), tabs.w, wide);
        let mut x = tabs.x - slid.0;
        // One that is dragged is with the mouse: the others make room where it would go.
        let held = if let Some(crate::app::Drag::Tab(t, true)) = &a.drag { a.motion.ghost.is_some().then(|| t.clone()) } else { None }; let gap = held.as_ref().and_then(|_| a.drop_at.as_ref()).filter(|d| d.0 == g.id).and_then(|d| Some((d.1, a.ghost_at()?.0))); let mut spots: Vec<(usize, i32)> = vec![]; let mut flat = x;
        for (i, tab) in g.tabs.iter().enumerate() {
            let tw = if held.as_ref() == Some(&tab.id) { 0 } else { widths[i] }; if tw > 0 { if gap.is_some_and(|p| p.0 == i || p.0 < i && spots.last().is_none_or(|s| s.0 < p.0)) { x += gap.unwrap().1; } spots.push((i, flat)); flat += tw + chips[i]; }
            let lane = tab.lane().and_then(|l| g.lane(l));
            if let (Some(v), true) = (lane, chips[i] > 0) {
                let n = g.tabs[i..].iter().take_while(|t| t.lane() == tab.lane()).count();
                let r = Rect::new(x, head.y, chips[i] + widths[i..i + n].iter().sum::<i32>(), head.h - one);
                let hit = Hit::Lane(g.id.clone(), tab.lane().unwrap().into());
                crate::groups::chip(cv, v, n, r, chips[i], is(&hit), hb, k, soft(t.dim, hb));
                hits.push((Rect { w: chips[i], ..r }.cut(&tabs), hit)); x += chips[i];
            }
            if tw == 0 { continue; }
            let r = Rect::new(a.motion.place(&tab.id, x), head.y, tw, head.h - one);
            let on = tab.id == g.active;
            let hot = matches!(&hov, Hit::Tab(i) | Hit::TabClose(i) | Hit::Sound(i) if *i == tab.id);
            let colour = tab.str("color").and_then(crate::theme::hex);
            let lane = lane.map(|l| crate::groups::lane_colour(l, t.accent));
            let base = |on: bool| match lane { Some(l) => mix(if on { t.bg } else { hb }, l, if on { 0.16 } else { 0.14 }), None => if on { t.bg } else { t.hover } };
            let ground = colour.map_or(if on || hot { base(on && !hot || lane.is_some() && on) } else { hb }, |c| mix(if hot { t.hover } else if on { t.bg } else { lane.map_or(hb, |l| mix(hb, l, 0.09)) }, c, if on { 0.22 } else { 0.12 }));
            if on { cv.fill(r, ground); if focused { cv.fill(Rect { y: r.y + r.h - z(2.0) - one, h: z(2.0) + one, ..r }, t.accent); if let Some(c) = colour.or(lane) { cv.fill(Rect { y: r.y + r.h - one, h: one, ..r }, c); } } } else if hot || colour.is_some() { cv.fill(r, ground); }
            let c = soft(if on { t.fg } else if hot { t.fg } else { t.muted }, if on { t.bg } else { hb });
            let shut = (on || hot) && !a.stays(&tab.id);
            let icon = if tab.str("type") == Some("browser") { GLOBE } else if !tab.plain() { CHAT } else { 0 };
            let mut tx = r.x + z(12.0);
            if tab.is("locked") { cv.icon(tx as f32 + 5.5 * k, r.y as f32 + 15.0 * k, crate::icons::icon("lock-simple"), 11.0 * k, soft(t.accent, hb), false); tx += z(21.0); }
            let loud = a.sounds(&tab.id); let own = a.web.page(&tab.id).is_some(); let mut spot = tx + z(6.5);
            if loud.is_some() && own { tx += z(20.0); }
            else if let Some(p) = a.web.page(&tab.id).and_then(|p| p.icon.clone()) { cv.logo(tx, r.y + z(9.0), z(13.0), &crate::logos::Logo::Picture(p), c); tx += z(20.0); }
            else if let Some(l) = tab.raw.get("chat").map(|c| a.agents.pick(c).harness).and_then(|h| Some((a.agents.ink(&h, c), logos.get(a.agents.bin(&h), z(13.0))?))) {
                let live = a.chats.get(&tab.id).and_then(|c| c.live.as_ref()); let v = &tab.raw["chat"]; let yes = |k: &str| v[k] == true; let (ty, y) = (tx, r.y + z(9.0)); if a.agent_runs(&tab.id) { cv.logo(tx, y, z(13.0), l.1, l.0); } else { cv.logo(tx, y, z(13.0), &l.1.grey(), t.dim); } tx += z(20.0);
                // How its last answer went, at the logo's corner, until it was seen.
                let ask = live.is_some_and(|l| l.ask.is_some()); let b = if ask { Some(("question", t.accent)) } else if crate::shelf::quota(v).is_some() { Some(("warning-circle", crate::flow::warning(&t))) } else if yes("lastFailed") || yes("unseenError") { Some(("warning-circle", t.error)) } else if yes("unread") { Some(("bell", t.accent)) } else if yes("unseenCompletion") { Some(("check-circle", crate::flow::success(&t))) } else { None };
                if let Some((i, c)) = b { let q = Rect::new(ty + z(7.5), y + z(7.5), z(11.0), z(11.0)); cv.round(q, 5.5 * k, if on || hot { if on { t.active } else { t.hover } } else { hb }, 1.0, 2.0); cv.icon(q.x as f32 + 5.5 * k, q.y as f32 + 5.5 * k, crate::icons::icon(i), 10.0 * k, c, false); } }
            else if icon != 0 { cv.icon(tx as f32 + 7.0 * k, r.y as f32 + 15.0 * k, icon, 14.0 * k, c, false); tx += z(20.0); }
            else if let Some(l) = agent(&tab.id).and_then(|p| logos.get(p, z(13.0))) { let ink = a.agent_in(&tab.id).map_or(c, |h| a.agents.ink(h, c)); cv.logo(tx, r.y + z(9.0), z(13.0), l, ink); tx += z(20.0); }
            if let Some(p) = a.progress.get(&tab.id) { let g = if on { t.bg } else if hot { ground } else { hb }; crate::progress::ring(cv, tx as f32 + 6.5 * k, r.y as f32 + 15.5 * k, k, *p, &t, g); if p.how == crate::progress::How::Unknown { let q = Rect::new(tx, r.y + z(9.0), z(13.0), z(13.0)); if q.cut(&tabs) == q { turns.push((q, g, t.accent)); } } tx += z(20.0); }
            cv.fit(tx, r.y + z(19.0), r.x + r.w - tx - z(34.0), &crate::veil::tab(tab), if on { MEDIUM } else { REGULAR }, sz, c);
            hits.push((r.cut(&tabs), Hit::Tab(tab.id.clone())));
            if let Some(mute) = loud {
                // A chat's: over the end of its name, which fades away under it.
                if !own { let room = r.x + r.w - tx - z(34.0); let end = tx + cv.width(&crate::veil::tab(tab), if on { MEDIUM } else { REGULAR }, sz).min(room); spot = end - z(10.0); let g = if on || hot || colour.is_some() { ground } else { hb }; let (y, h) = (r.y + z(6.0), z(18.0)); cv.fill(Rect::new(end - z(20.0), y, z(20.0) + 1, h), g); let n = z(12.0); for i in 0..n { cv.shade(Rect::new(end - z(20.0) - n + i, y, 1, h), g, (i as f32 + 0.5) / n as f32); } }
                let b = Rect::new(spot - z(10.0), r.y + z(5.0), z(20.0), z(20.0)); let hit = Hit::Sound(tab.id.clone()); let h = is(&hit); speaker(cv, &t, k, b, mute, h, ground); hits.push((b.cut(&tabs), hit));
            }
            {
                let (c0, cr) = ((r.x + r.w - z(16.0), r.y + z(15.0)), z(20.0));
                let b = Rect::new(c0.0 - cr / 2, c0.1 - cr / 2, cr, cr);
                if !shut && a.alerts.contains(&tab.id) { cv.round(Rect::new(c0.0 - z(3.0), c0.1 - z(3.0), z(7.0), z(7.0)), 3.5 * k, crate::flow::warning(&t), 1.0, 2.0); }
                if shut {
                    let hit = Hit::TabClose(tab.id.clone()); if !on { cv.pops.push(b.cut(&tabs)); }
                    let hot = is(&hit);
                    if hot { cv.round(b, 10.0 * k, mix(if on { t.bg } else { t.hover }, t.error, 0.2), 1.0, 4.0); }
                    let (c, q) = (if hot { t.error } else { soft(t.muted, t.bg) }, 2.2 * k); let (cx, cy) = (c0.0 as f32, c0.1 as f32 - 0.5 * k);
                    cv.stroke((cx - q, cy - q), (cx + q, cy + q), 1.25 * k, c); cv.stroke((cx + q, cy - q), (cx - q, cy + q), 1.25 * k, c);
                    hits.push((b.cut(&tabs), hit));
                }
            }
            if tab.raw.get("chat").is_some() && a.chats.get_mut(&tab.id).and_then(|c| c.work()).is_some_and(|w| !w.wait) { let q = r.cut(&tabs); if on && a.animates() && q.w > 0 && !p.float && !a.panes.iter().any(|f| f.float && { let c = f.rect.cut(&q); c.w > 0 && c.h > 0 }) { let q = q.cut(&cv.whole()); let was: Vec<u32> = if let Some(d) = cv.deck() { d.keep(crate::deck::SWEEP, q); vec![] } else { (q.y..q.y + q.h).flat_map(|y| cv.px[(y * cv.w + q.x) as usize..][..q.w as usize].to_vec()).collect() }; sweep(cv, q, &was, t.accent); a.sweep = Some((q, was)); } else { let c = cv.clip; cv.clip = q; cv.shade(q, t.accent, 0.09); cv.clip = c; } }
            x += tw;
        }
        spots.push((g.tabs.len(), flat)); a.motion.bars.insert(g.id.clone(), spots);
        if let (Some((_, _, r)), Some(crate::app::Drag::Lane(b, ..))) = (&a.lane_at, &a.drag) { if *b == g.id { cv.fill(*r, t.accent); } }
        for (right, on) in [(false, slid.0 > 0), (true, slid.0 < far)] {
            if !on { continue; }
            let r = Rect::new(if right { tabs.x + tabs.w - z(18.0) } else { tabs.x }, tabs.y, z(18.0), tabs.h - one);
            let hit = Hit::Slide(g.id.clone(), if right { 1 } else { -1 } * (tabs.w * 4 / 5));
            let hot = is(&hit);
            cv.fill(r, if hot { t.hover } else { t.surface }); cv.fill(Rect { x: if right { r.x } else { r.x + r.w - one }, w: one, ..r }, t.border);
            let (cx, cy, q, c) = (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0, 3.0 * k * if right { 1.0 } else { -1.0 }, if hot { t.fg } else { t.muted });
            cv.stroke((cx - q / 2.0, cy - 3.0 * k), (cx + q / 2.0, cy), 1.3 * k, c); cv.stroke((cx + q / 2.0, cy), (cx - q / 2.0, cy + 3.0 * k), 1.3 * k, c);
            hits.push((r, hit));
        }
        slides.push((g.id.clone(), slid));
        cv.clip = was;
        let ax = head.x + head.w - aw;
        cv.fill(Rect::new(ax, head.y, one, head.h - one), soft(t.border, hb));
        let g = g.id.clone();
        let max = now.as_ref().is_some_and(|w| w.max.is_some());
        let l = if small { vec![(PLUS, Hit::Plus(g.clone())), (DOTS, Hit::More(g))] } else { vec![(PLUS, Hit::Plus(g.clone())), (GLOBE, Hit::Globe(g.clone())), (SPLIT_H, Hit::Right(g.clone())), (SPLIT_V, Hit::Down(g.clone())), (if max { SMALL } else { FULL }, Hit::Full(g))] };
        let mut l = l; /* One pane alone fills the place already. */ if !split { l.retain(|b| !matches!(b.1, Hit::Full(_))); } let l = if flip > 0 { let mut l = l; let Hit::Plus(g) = l[0].1.clone() else { unreachable!() }; l.push((crate::icons::icon(if flip == 1 { "terminal-window" } else { "chats-circle" }), Hit::Flip(g))); l } else { l };
        for (i, (icon, hit)) in l.into_iter().enumerate() { button(cv, &mut hits, Rect::new(ax + z(7.0) + z(32.0 * i as f32), head.y + z(1.5), z(28.0), z(28.0)), icon, 15.0, false, false, hit, soft(t.muted, hb)); }
    }
    a.logos = logos;
    a.spins.extend(turns); a.slid = slides.into_iter().collect();
    for (i, s) in a.sashes.iter().enumerate() { cv.fill(s.rect, if hov == Hit::Sash(i) { t.accent } else { t.line }); hits.push((s.rect, Hit::Sash(i))); }
    // The panes' own hits come first: what is above them wins.
    hits.append(&mut a.hits); a.hits = hits;
}
pub fn field(cv: &mut Canvas, f: &Field, x: i32, base: i32, w: i32, sz: f32, t: &crate::theme::Theme, k: f32) { f.paint(cv, x, base, w, sz, 0.0, t, k); }
/// Words onto lines, with which of them stand out.
pub fn wrap(cv: &mut Canvas, t: &str, w: i32, sz: f32) -> Vec<Vec<(String, bool)>> {
    let (mut out, mut x, mut strong): (Vec<Vec<(String, bool)>>, i32, bool) = (vec![vec![]], 0, false);
    for word in t.split_inclusive(' ') {
        let mut parts: Vec<(String, bool)> = vec![(String::new(), strong)];
        for c in word.chars() { match c { '\u{1}' | '\u{2}' => { strong = c == '\u{1}'; parts.push((String::new(), strong)); } c => parts.last_mut().unwrap().0.push(c) } }
        parts.retain(|p| !p.0.is_empty());
        let n: i32 = parts.iter().map(|p| cv.width(&p.0, if p.1 { MEDIUM } else { REGULAR }, sz)).sum();
        // A word longer than a line, such as a path, is cut where the line ends.
        if n > w { for (p, b) in parts { for c in p.chars() { let c = c.to_string(); let n = cv.width(&c, if b { MEDIUM } else { REGULAR }, sz); if x > 0 && x + n > w { out.push(vec![]); x = 0; } x += n; let l = out.last_mut().unwrap(); match l.last_mut() { Some(q) if q.1 == b => q.0.push_str(&c), _ => l.push((c, b)) } } } continue; }
        if x > 0 && x + n > w { out.push(vec![]); x = 0; }
        x += n; out.last_mut().unwrap().extend(parts);
    }
    out
}
/// `frosted`: what is under a sheet is there already.
fn overlay(a: &mut App, cv: &mut Canvas, frosted: bool) {
    let (t, k, (w, h)) = (a.theme.clone(), a.scale, a.size);
    let z = |v: f32| (v * k).round() as i32;
    let one = z(1.0).max(1);
    if !frosted { if let Some(f) = &a.find { if let Some(p) = a.panes.iter().find(|p| p.tab.as_ref() == Some(&f.tab)) {
        let bw = z(320.0).min(p.area.w - z(16.0));
        let top = if a.web.page(&f.tab).is_some() { z(BAR) } else { 0 };
        // A chat's is as wide as the chat, beside its corner buttons.
        let chat = a.talks(&f.tab); let r = if chat { Rect::new(p.area.x + z(10.0), p.area.y + z(5.0), p.area.w - z(94.0), z(40.0)) } else { Rect::new(p.area.x + p.area.w - bw - z(12.0), p.area.y + top + z(8.0), bw, z(40.0)) };
        if chat { let r = Rect { y: r.y + z(3.0), h: z(34.0), ..r }; crate::sheet::entry(cv, r, &t, k, 16.0, !f.field.off.get(), false); }
        else { cv.shadow(r, 16.0 * k, 24.0 * k, z(8.0), 0.33); cv.round(r, 16.0 * k, t.bg, 1.0, 4.0); cv.frame(r, 16.0 * k, k, t.border); }
        cv.icon(r.x as f32 + 19.0 * k, r.y as f32 + 20.0 * k, SEARCH, 14.0 * k, t.muted, false);
        let bad = !f.found && !f.field.text.is_empty() && !chat;
        let room = r.w - z(36.0) - z(94.0) - if a.web.page(&f.tab).is_some() || a.talks(&f.tab) { z(60.0) } else { 0 };
        if f.field.text.is_empty() { cv.text(r.x + z(37.0), r.y + z(24.6), if a.talks(&f.tab) { "Find in history" } else { "Search" }, REGULAR, 13.0 * k, 0x9ca3af); }
        field(cv, &f.field, r.x + z(36.0), r.y + z(24.6), room, 13.0 * k, &if bad { crate::theme::Theme { fg: t.error, ..t.clone() } } else { t.clone() }, k);
        if let Some(l) = a.found_in(&f.tab) { let w = cv.width(&l, REGULAR, 11.0 * k); cv.text(r.x + r.w - z(98.0) - w, r.y + z(24.0), &l, REGULAR, 11.0 * k, t.dim); }
        if let Some((at, n)) = a.web.page(&f.tab).and_then(|p| p.found).filter(|_| !f.field.text.is_empty()) { let l = if n == 0 { "No results".into() } else { format!("{at}/{n}") }; let w = cv.width(&l, REGULAR, 11.0 * k); cv.text(r.x + r.w - z(98.0) - w, r.y + z(24.0), &l, REGULAR, 11.0 * k, t.dim); }
        a.hits.push((r, Hit::Inside));
        for (i, (c, hit)) in [(0xe070, Hit::FindPrev), (0xe06d, Hit::FindNext), (CLOSE, Hit::FindClose)].into_iter().enumerate() {
            let b = Rect::new(r.x + r.w - z(92.0) + z(29.0 * i as f32), r.y + z(6.0), z(28.0), z(28.0)); let hot = a.hover == hit;
            if hot { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } cv.icon(b.x as f32 + 14.0 * k, b.y as f32 + 14.0 * k, c, 14.0 * k, if hot { t.fg } else { t.muted }, false); a.hits.push((b, hit));
        }
    } } }
    if let Some(d) = a.past.as_ref().filter(|_| !frosted) { if let Some(p) = a.panes.iter().find(|p| p.tab.as_ref() == Some(&d.tab)) {
        let top = p.area.y + z(BAR);
        let area = a.page_rects(&d.tab, p.area).0;
        let dw = z(340.0).min(area.w * 9 / 10);
        let r = Rect::new(area.x + area.w - dw, top, dw, area.y + area.h - top);
        let was = cv.clip; cv.clip = Rect { y: top, h: r.h, ..area }.cut(&was);
        cv.shadow(Rect { x: r.x - z(8.0), y: r.y - z(20.0), w: r.w + z(40.0), h: r.h + z(40.0) }, 0.0, 24.0 * k, 0, 0.27);
        cv.fill(r, t.surface); cv.fill(Rect { w: one, ..r }, t.line);
        let mut hits = vec![(r, Hit::Past(Past::Body))];
        let hov = a.hover.clone();
        cv.text(r.x + z(16.0), r.y + z(33.0), "History", SEMIBOLD, 14.0 * k, t.fg);
        let x_button = |cv: &mut Canvas, b: Rect, h: Past| { let hot = hov == Hit::Past(h); if hot { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } cv.icon(b.x as f32 + b.w as f32 / 2.0, b.y as f32 + b.h as f32 / 2.0, CLOSE, 15.0 * k, if hot { t.fg } else { t.muted }, false); (b, Hit::Past(h)) };
        hits.push(x_button(cv, Rect::new(r.x + r.w - z(40.0), r.y + z(14.0), z(28.0), z(28.0)), Past::Close));
        let f = Rect::new(r.x + z(12.0), r.y + z(52.0), r.w - z(24.0), z(32.0));
        crate::sheet::entry(cv, f, &t, k, 16.0, true, false);
        cv.icon(f.x as f32 + 17.0 * k, f.y as f32 + 16.0 * k, SEARCH, 14.0 * k, t.dim, false);
        if d.field.text.is_empty() { cv.text(f.x + z(33.0), f.y + z(20.6), "Search history", REGULAR, 13.0 * k, t.dim); }
        field(cv, &d.field, f.x + z(33.0), f.y + z(20.6), f.w - z(43.0), 13.0 * k, &t, k);
        let list = Rect { y: r.y + z(92.0), h: r.h - z(92.0) - z(53.0), ..r };
        let whole = cv.clip; cv.clip = list.cut(&whole);
        let (mut y, mut day) = (list.y - d.top, String::new());
        let row_h = z(12.0 + 18.0 + 15.5);
        for i in &d.list {
            let h = &d.all[*i];
            let (label, time) = crate::web::when(h["ts"].as_i64().unwrap_or(0));
            if label != day { cv.text(r.x + z(16.0), y + z(23.0), &label, MEDIUM, 11.5 * k, t.dim); y += z(31.0); day = label; }
            if y + row_h > list.y && y < list.y + list.h {
                let b = Rect::new(r.x + z(6.0), y, r.w - z(12.0), row_h);
                let on = matches!(hov, Hit::Past(Past::Row(n) | Past::Del(n)) if n == *i);
                if on { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); }
                let (url, title) = (h["url"].as_str().unwrap_or(""), h["title"].as_str().filter(|t| !t.is_empty()));
                let room = b.w - z(20.0) - z(44.0);
                cv.fit(b.x + z(10.0), y + z(20.0), room, title.unwrap_or(url), MEDIUM, 13.0 * k, t.fg);
                let u = url.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.");
                mono(cv, b.x + z(10.0), y + z(35.0), room, &cut_to(u, (room as f32 / (6.6 * k)) as usize), 11.0 * k, t.dim);
                hits.push((b.cut(&list), Hit::Past(Past::Row(*i))));
                if on { let (q, h) = x_button(cv, Rect::new(b.x + b.w - z(32.0), y + (row_h - z(28.0)) / 2, z(28.0), z(28.0)), Past::Del(*i)); hits.push((q.cut(&list), h)); }
                else { let w = cv.width(&time, REGULAR, 11.0 * k); cv.text(b.x + b.w - z(10.0) - w, y + z(26.0), &time, REGULAR, 11.0 * k, t.dim); }
            }
            y += row_h;
        }
        if d.list.is_empty() { let l = if d.all.is_empty() { "No history yet" } else { "No matches" }; let w = cv.width(l, REGULAR, 12.0 * k); cv.text(r.x + (r.w - w) / 2, list.y + z(44.0), l, REGULAR, 12.0 * k, t.muted); }
        let tall = (y + d.top + z(8.0) - list.y - list.h).max(0); cv.reel(list, d.top, 0, 0); cv.bar(Rect { w: list.w - z(4.0), ..list }, d.top, tall, k, t.fg);
        cv.clip = whole;
        let fy = r.y + r.h - z(53.0); cv.fill(Rect::new(r.x + one, fy, r.w - one, one), t.line);
        let (l, able) = ("Clear history", !d.all.is_empty()); let hit = Hit::Past(Past::Clear); let hot = able && hov == hit;
        let b = Rect::new(r.x + z(12.0), fy + z(11.0), cv.width(l, MEDIUM, 12.0 * k) + z(26.0), z(32.0));
        if hot { cv.round(b, 10.0 * k, mix(t.surface, t.error, 0.12), 1.0, 4.0); } cv.frame(b, 10.0 * k, k, if hot { mix(t.surface, t.error, 0.4) } else { t.border });
        cv.text(b.x + z(13.0), b.y + z(20.2), l, MEDIUM, 12.0 * k, if able { t.error } else { mix(t.surface, t.error, 0.4) }); hits.push((b, hit));
        cv.clip = was;
        a.hits.append(&mut hits); a.past.as_mut().unwrap().tall = tall;
    } }
    let px = a.peep_px(); if (a.peek || px.is_some()) && !frosted {
        // On its way it is painted whole and seen in part. One that goes takes no clicks.
        let gone = !std::mem::replace(&mut a.peek, true); let kept = (a.side_top, a.side_tall); let was = cv.clip;
        let r = Rect::new(a.side_x(), z(TITLE), z(a.side_w), h - z(TITLE)); let seen = px.map_or(r, |n| Rect::new(if a.shelf_swap() { r.x + r.w - n } else { r.x }, r.y, n, r.h)); cv.shadow(seen, 0.0, 24.0 * k, z(4.0), 0.45); cv.clip = seen.cut(&was); let (mut hits, mut logos, mut pics) = (vec![(r, Hit::Inside)], std::mem::take(&mut a.logos), std::mem::take(&mut a.pics));
        a.side_tall = crate::side::side(a, cv, &mut hits, &mut logos, &mut pics); if a.side_top > a.side_tall { a.side_top = a.side_tall; a.again = true; } (a.logos, a.pics) = (logos, pics); if a.shelf_left() { crate::shelf::paint(a, cv, &mut hits); } cv.clip = was; if gone { (a.peek, a.side_top, a.side_tall) = (false, kept.0, kept.1); } else { a.hits.append(&mut hits); }
    }
    let n = a.hits.len(); if let Some(mut s) = a.sheet.take() { s.paint(a, cv); a.sheet = Some(s); } if cv.frosted && !frosted { (a.motion.behind.frost, a.motion.behind.hits) = (true, n); cv.frosted = false; }
    crate::ask::paint(a, cv);
    crate::menu::paint(a, cv);
    if let Some((at, beside, tip)) = &a.tip {
        let (rich, sz) = (*beside, if *beside { 12.5 } else { 12.0 } * k);
        let (px, py, lh) = if rich { (z(13.0), z(11.0), z(17.0)) } else { (z(10.0), z(6.0), z(16.0)) };
        let most = z(if rich { 320.0 } else { 360.0 }).min(w - z(8.0)) - 2 * px;
        let lines = tip.head.lines().flat_map(|l| wrap(cv, l, most, sz)).collect::<Vec<_>>();
        let wide = |cv: &mut Canvas, l: &Vec<(String, bool)>| l.iter().map(|p| cv.width(&p.0, if rich { MEDIUM } else { REGULAR }, sz)).sum::<i32>();
        let mut tw = lines.iter().map(|l| wide(cv, l)).max().unwrap_or(0).min(most);
        for t in tip.rows.iter().map(|r| &r.1).chain(&tip.programs) { tw = tw.max(cv.width(t, REGULAR, 12.0 * k) + z(22.0)).min(most); }
        for g in &tip.agents { let e = if g.3.is_empty() { 0 } else { cv.width(&g.3, REGULAR, 12.0 * k) + z(16.0) }; tw = tw.max(cv.width(&g.2, REGULAR, 12.0 * k) + z(22.0) + e).min(most); }
        let rows: Vec<(u32, Vec<String>)> = tip.rows.iter().map(|r| (r.0, wrap(cv, &r.1, most - z(22.0), 12.0 * k).into_iter().map(|l| l.into_iter().map(|p| p.0).collect::<String>()).collect())).collect(); let folds: usize = rows.iter().map(|r| r.1.len().max(1) - 1).sum();
        let more = (tip.rows.len() + tip.programs.len() + tip.agents.len()) as i32 * z(21.0) + folds as i32 * z(16.0) + if tip.programs.is_empty() && tip.agents.is_empty() { 0 } else { z(13.0) } + if rich { z(6.0) } else { 0 };
        let (tw, th) = (tw + 2 * px, lines.len() as i32 * lh + 2 * py + more);
        let (x, y) = if *beside { (if at.x + at.w + z(6.0) + tw > w { at.x - tw - z(6.0) } else { at.x + at.w + z(6.0) }, at.y.min(h - th - z(4.0))) } else { let y = at.y - th - z(6.0); (at.x + at.w / 2 - tw / 2, if y < if at.y < z(HEAD) { z(4.0) } else { z(HEAD) + z(4.0) } { at.y + at.h + z(6.0) } else { y }) };
        let r = Rect::new(x.min(w - tw - z(4.0)).max(z(4.0)), y.max(z(4.0)), tw, th);
        cv.shadow(r, 10.0 * k, 18.0 * k, z(6.0), 0.4); cv.round(r, 10.0 * k, t.surface, 1.0, 4.0); cv.frame(r, 10.0 * k, k, t.border);
        let mut y = r.y + py;
        for l in lines { let mut x = r.x + px; for (p, _) in l { x += cv.text(x, y + (lh as f32 * 0.76) as i32, &p, if rich { MEDIUM } else { REGULAR }, sz, t.fg); } y += lh; }
        if rich { y += z(6.0); }
        for (icon, l) in &rows { if *icon != 0 { cv.icon((r.x + px) as f32 + 7.0 * k, y as f32 + 10.0 * k, *icon, 14.0 * k, t.dim, false); } for (n, l) in l.iter().enumerate() { cv.text(r.x + px + z(22.0), y + z(14.6) + n as i32 * z(16.0), l, REGULAR, 12.0 * k, t.muted); } y += z(21.0) + (l.len().max(1) as i32 - 1) * z(16.0); }
        if !tip.programs.is_empty() || !tip.agents.is_empty() { cv.fill(Rect::new(r.x + px, y + z(6.0), r.w - 2 * px, one), t.line); y += z(13.0); }
        for g in &tip.agents { if let Some(l) = a.logos.get(&g.0, z(14.0)) { cv.logo(r.x + px, y + z(3.0), z(14.0), l, g.1); } else { cv.icon((r.x + px) as f32 + 7.0 * k, y as f32 + 10.0 * k, crate::icons::icon("robot"), 14.0 * k, g.1, false); } cv.text(r.x + px + z(22.0), y + z(14.6), &g.2, REGULAR, 12.0 * k, t.muted); let e = cv.width(&g.3, REGULAR, 12.0 * k); cv.text(r.x + r.w - px - e, y + z(14.6), &g.3, REGULAR, 12.0 * k, t.dim); y += z(21.0); }
        for p in &tip.programs { if let Some(l) = a.logos.get(p, z(14.0)) { cv.logo(r.x + px, y + z(3.0), z(14.0), l, t.muted); } else { cv.icon((r.x + px) as f32 + 7.0 * k, y as f32 + 10.0 * k, TERMINAL, 14.0 * k, t.dim, false); } cv.text(r.x + px + z(22.0), y + z(14.6), p, REGULAR, 12.0 * k, t.muted); y += z(21.0); }
    }
    a.paint_numbers(cv); a.turn_paint(cv); a.lift_paint(cv); a.attach_paint(cv); a.note_paint(cv); a.refer_paint(cv); if a.toasts.any() { crate::toasts::paint(a, cv); }
}

/// Something personal, made unreadable: soft bars instead of the words.
pub fn veil(cv: &mut Canvas, r: Rect, c: Rgb, k: f32) { for (i, a) in [(2, 0.10), (1, 0.12), (0, 0.16), (-2, 0.14)] { cv.round(r.inset(-(i as f32 * k) as i32), 5.0 * k, c, a, 4.0); } }
/// A path without the user's name, while that is hidden.
pub fn hidden(a: &crate::app::App, p: &str) -> String {
    if a.set["streamerSettings"]["enabled"] != true || a.set["streamerSettings"]["usernames"] == false { return p.into(); }
    let h = tv_core::util::show(&tv_core::util::home()); p.strip_prefix(&h).map_or_else(|| p.into(), |r| format!("~{r}"))
}
