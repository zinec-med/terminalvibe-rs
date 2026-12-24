//! Profiles: each has its own workspaces and settings. Choosing one puts the window's tabs away and opens the other's.
use crate::app::{Act, App, Hit, IMAGE, PENCIL, PLUS, TRASH};
use crate::ask::{Dialog, Kind};
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::menu::{Item, Menu};
use crate::paint::{Canvas, Rect};
use crate::sheet::{Pen, Sheet};
use crate::theme::mix;
use serde_json::{json, Value};
use tv_core::config;
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

const BOX: u32 = 100; const MORE: u32 = 1000;
pub struct Profiles { meta: Value, sel: usize, cols: usize, top: i32, tall: i32 }

/// The original's picture for a profile without one: 5 × 5, the same on both sides, always the same for a name.
fn dots(seed: &str) -> (u32, [bool; 15]) {
    const COLOURS: [u32; 12] = [0x5b9cf6, 0xe5559f, 0xe85a3c, 0x34c789, 0xebb038, 0x9d74f7, 0x36bfd4, 0xf0843c, 0x84cc3b, 0xf05d7b, 0x6f7cf7, 0x2ec4b6];
    let mut h = seed.encode_utf16().fold(2166136261u32, |h, c| (h ^ c as u32).wrapping_mul(16777619));
    let mut next = || {
        h = h.wrapping_add(0x6d2b79f5);
        let mut t = (h ^ h >> 15).wrapping_mul(1 | h);
        t = t.wrapping_add((t ^ t >> 7).wrapping_mul(61 | t)) ^ t;
        (t ^ t >> 14) as f64 / 4294967296.0
    };
    let c = COLOURS[(next() * 12.0) as usize];
    let mut b = [false; 15];
    for _ in 0..16 {
        let (mut count, mut rows, mut cols) = (0, 0, 0u32);
        for y in 0..5 { let mut lit = false; for x in 0..3 { let on = next() < 0.5; b[y * 3 + x] = on; if on { lit = true; count += if x == 2 { 1 } else { 2 }; cols |= 1 << x; } } rows += lit as i32; }
        if (9..=17).contains(&count) && rows >= 4 && cols.count_ones() > 1 { break; }
    }
    (c, b)
}
impl Profiles {
    pub fn new() -> Profiles { let meta = config::profiles_list(); let sel = Self::at(&meta, &meta["active"]).unwrap_or(0); Profiles { meta, sel, cols: 1, top: 0, tall: 0 } }
    fn at(m: &Value, id: &Value) -> Option<usize> { m["profiles"].as_array()?.iter().position(|p| p["id"] == *id) }
    fn list(&self) -> &[Value] { self.meta["profiles"].as_array().map_or(&[], |l| l) }
    fn menu(&mut self, a: &mut App, n: usize, at: (i32, i32), right: bool) {
        let Some(p) = self.list().get(n) else { return };
        let act = |w: &str| Act::Sheet(format!("{w}:{}", p["id"].as_str().unwrap_or("")));
        let mut l = vec![Item::new(PENCIL, "Edit profile", act("edit"))];
        if p["id"] != self.meta["default"] { l.push(Item::new(icon("star"), "Set as default profile", act("default"))); }
        if p["avatar"].as_str().is_some_and(|s| !s.is_empty()) { l.push(Item::new(IMAGE, "Remove picture", act("bare"))); }
        l.push(Item { off: self.list().len() < 2, ..Item::new(TRASH, "Delete profile", act("ask")).bad() });
        a.open_items(Menu { right, ..Menu::new(at, l) });
    }
    /// Whether the list stays open.
    fn pick(&mut self, a: &mut App, n: usize) -> bool {
        self.sel = n;
        match self.list().get(n) {
            Some(p) => { let id = p["id"].as_str().unwrap_or("").to_owned(); a.act(Act::Profile(id), false); false }
            None => { a.ask_line(Dialog { icon: Some((Kind::Picture, json!(""))), need: true, ..Dialog::line("Profile name", "", Act::Sheet("new:".into())) }); true }
        }
    }
}
impl Sheet for Profiles {
    fn paint(&mut self, a: &mut App, cv: &mut Canvas) {
        let p = Pen::of(a); let (t, k, z, one) = (p.t.clone(), p.k, |v: f32| p.z(v), p.one()); let (w, h) = a.size;
        let all = Rect::new(0, 0, w, h);
        cv.fill(all, t.bg); a.hits.push((all, Hit::Sheet(0))); a.hits.push((Rect::new(0, 0, w, z(crate::app::TITLE)), Hit::Title));
        let list = self.list().to_vec();
        let n = list.len() + 1; let (bw, bh, gap) = (z(156.0), z(158.0), z(12.0));
        self.cols = (((w * 4 / 5 + gap) / (bw + gap)).max(1) as usize).min(n);
        let rows = n.div_ceil(self.cols) as i32;
        let tall = z(26.0) + z(24.0) + rows * bh + (rows - 1) * gap;
        self.tall = (tall + z(48.0) - all.h).max(0); self.top = self.top.clamp(0, self.tall);
        let was = cv.clip; cv.clip = all.cut(&was);
        let mut y = if self.tall > 0 { all.y + z(24.0) - self.top } else { (h - tall) / 2 };
        let l = "Choose a profile"; let lw = cv.width(l, SEMIBOLD, 18.0 * k); cv.text((w - lw) / 2, y + z(19.4), l, SEMIBOLD, 18.0 * k, t.fg);
        y += z(50.0);
        for i in 0..n {
            let (row, col) = ((i / self.cols) as i32, (i % self.cols) as i32);
            let here = if row == rows - 1 { n as i32 - row * self.cols as i32 } else { self.cols as i32 };
            let x = (w - here * bw - (here - 1) * gap) / 2 + col * (bw + gap);
            let b = Rect::new(x, y + row * (bh + gap), bw, bh);
            let (part, who) = (BOX + i as u32, list.get(i));
            let (over, dots_on) = (p.on(part), p.on(MORE + i as u32)); let hot = over || dots_on;
            let now = who.is_some_and(|v| v["id"] == self.meta["active"]);
            if self.sel == i { cv.round(b.inset(-z(4.0)), 23.0 * k, mix(t.bg, t.accent, 0.6), 1.0, 4.0); cv.round(b.inset(-z(2.0)), 21.0 * k, t.bg, 1.0, 4.0); }
            if hot { cv.round(b, 19.0 * k, t.hover, 1.0, 4.0); } else if who.is_some() { cv.round(b, 19.0 * k, t.sidebar, 1.0, 4.0); }
            if now { cv.frame(b, 19.0 * k, k, t.accent); } else if hot { cv.frame(b, 19.0 * k, k, t.muted); }
            a.hits.push((b.cut(&cv.clip), Hit::Sheet(part)));
            let c = Rect::new(b.x + (bw - z(64.0)) / 2, b.y + z(25.0), z(64.0), z(64.0));
            let label = who.map_or("New profile", |v| v["name"].as_str().unwrap_or("Profile"));
            match who {
                None => { cv.ring(c, k, t.border); cv.icon(c.x as f32 + 32.0 * k, c.y as f32 + 32.0 * k, PLUS, 28.0 * k, if hot { t.fg } else { t.muted }, false); }
                Some(v) => if let Some(pic) = a.pics.get(&v["avatar"], c.w, c.h) { cv.picture(c, pic, c.w as f32 / 2.0, 2.0, 1.0); }
                    else {
                        cv.round(c, 32.0 * k, if hot { mix(t.bg, t.fg, 0.16) } else { t.surface }, 1.0, 2.0);
                        let (colour, bits) = dots(v["id"].as_str().filter(|s| !s.is_empty()).unwrap_or(label)); let q = z(7.0).max(1); let (x0, y0) = (c.x + (c.w - 5 * q) / 2, c.y + (c.h - 5 * q) / 2);
                        for (i, _) in bits.iter().enumerate().filter(|b| *b.1) { let (x, y) = ((i % 3) as i32, (i / 3) as i32); cv.fill(Rect::new(x0 + x * q, y0 + y * q, q, q), colour); cv.fill(Rect::new(x0 + (4 - x) * q, y0 + y * q, q, q), colour); }
                    }
            }
            let lw = cv.width(label, MEDIUM, 13.0 * k).min(z(132.0)); cv.fit(b.x + (bw - lw) / 2, c.y + z(90.0), z(132.0), label, MEDIUM, 13.0 * k, t.fg);
            if who.is_some_and(|v| v["id"] == self.meta["default"]) { let l = "Default"; let lw = cv.width(l, REGULAR, 12.0 * k); cv.text(b.x + (bw - lw) / 2, c.y + z(112.2), l, REGULAR, 12.0 * k, t.dim); }
            if who.is_some() && (hot || self.sel == i) {
                let m = Rect::new(b.x + bw - z(8.0) - z(28.0) - one, b.y + z(8.0) + one, z(28.0), z(28.0));
                if dots_on { cv.round(m, 10.0 * k, mix(t.bg, t.fg, 0.16), 1.0, 4.0); }
                cv.icon(m.x as f32 + 14.0 * k, m.y as f32 + 14.0 * k, icon("dots-three-vertical"), 16.0 * k, if dots_on { t.fg } else { t.dim }, false);
                a.hits.push((m.cut(&cv.clip), Hit::Sheet(MORE + i as u32)));
            }
        }
        let under = z(crate::app::TITLE); cv.bar(Rect::new(0, under, w - z(4.0), h - under), self.top, self.tall, k, t.fg); cv.clip = was;
        crate::view::window_buttons(a, cv);
    }
    fn click(&mut self, a: &mut App, part: u32, _n: u8) -> bool {
        match part {
            MORE.. => { let n = (part - MORE) as usize; self.sel = n; if let Some(r) = a.hits.iter().rev().find(|h| h.1 == Hit::Sheet(part)).map(|h| h.0) { self.menu(a, n, (r.x + r.w, r.y + r.h + (4.0 * a.scale) as i32), true); } }
            BOX.. => return self.pick(a, (part - BOX) as usize),
            _ => {}
        }
        true
    }
    fn right(&mut self, a: &mut App, part: u32, at: (i32, i32)) { if part >= BOX { let n = (part - if part >= MORE { MORE } else { BOX }) as usize; self.menu(a, n, at, false); } }
    fn key(&mut self, a: &mut App, e: &KeyEvent, _m: ModifiersState) -> bool {
        let n = self.list().len() + 1;
        let Key::Named(k) = &e.logical_key else { return true };
        match k {
            NamedKey::Escape => return false,
            NamedKey::ArrowRight => self.sel = (self.sel + 1) % n, NamedKey::ArrowLeft => self.sel = (self.sel + n - 1) % n,
            NamedKey::ArrowDown => self.sel = (self.sel + self.cols) % n, NamedKey::ArrowUp => self.sel = (self.sel + n * self.cols - self.cols) % n,
            NamedKey::Enter | NamedKey::Space => return self.pick(a, self.sel),
            _ => {}
        }
        true
    }
    fn wheel(&mut self, _a: &mut App, by: i32) { self.top = (self.top - by).clamp(0, self.tall); }
    fn did(&mut self, a: &mut App, what: &str) -> bool {
        let (what, id) = what.split_once(':').unwrap_or((what, ""));
        let who = self.list().iter().find(|p| p["id"] == id).cloned().unwrap_or_default(); let name = who["name"].as_str().unwrap_or("").to_owned();
        let said = a.said.clone(); let pic = said.icon.unwrap_or(json!(""));
        match what {
            "edit" => a.ask_line(Dialog { icon: Some((Kind::Picture, who["avatar"].clone())), need: true, ..Dialog::line("Edit profile", &name, Act::Sheet(format!("name:{id}"))) }),
            "name" => self.meta = config::profile_update(&json!({ "id": id, "name": said.text, "avatar": pic })),
            "bare" => self.meta = config::profile_update(&json!({ "id": id, "avatar": "" })),
            "default" => self.meta = config::profile_set_default(id),
            "ask" => a.ask_line(Dialog { label: format!("Delete profile \"{name}\"?"), ok: "OK", ready: true, act: Act::Sheet(format!("delete:{id}")), ..Default::default() }),
            "delete" => { let was = self.meta["active"].clone(); self.meta = config::profile_delete(id); self.sel = self.sel.min(self.list().len()); if was == id { a.other_profile(None); return false; } }
            "new" => { self.meta = config::profile_create(&json!({ "name": said.text, "avatar": pic })); let id = self.list().last().and_then(|p| p["id"].as_str()).unwrap_or("").to_owned(); a.act(Act::Profile(id), false); return false; }
            _ => {}
        }
        true
    }
    fn tip(&self, _a: &App, part: u32) -> Option<String> { Some(match part { MORE.. => "Profile options".into(), _ => return None }) }
}
#[cfg(test)]
mod tests { #[test] fn always_the_same() { let (a, b) = (super::dots("default"), super::dots("default")); assert_eq!(a, b); assert_ne!(a.1, super::dots("work").1); } }
