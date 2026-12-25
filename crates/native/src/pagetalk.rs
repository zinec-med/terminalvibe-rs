//! What was said in the "Ask the browser" bar, laid out as a chat is: what was asked in a bubble, and under it the
//! answer, which its agent's name folds away.
use crate::flow::{self, Do, Lay, Look, Op, Part, Shown};
use crate::font::{Fonts, MEDIUM, REGULAR};
use crate::md::{self, Block, Span, Style};
use crate::paint::Rect;
use crate::theme::{mix, Rgb, Theme};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

/// The height of an answer's name row, and of the row of one that is worked on.
pub const ROW: f32 = 28.0;
#[derive(Clone, Copy, Default, PartialEq, Hash)] pub enum Kind { #[default] Plain, Live, Bad, /** Nothing was answered, and nothing needs to be: it was sent while the agent worked on another. */ None }
/// A question and what came of it. `text`: empty where only the answer shows. `at`: when it was sent, 0 for what nobody asked for.
pub struct Turn<'a> { pub at: i64, pub text: &'a str, pub bin: &'a str, pub ink: Rgb, pub name: &'a str, pub say: &'a str, pub kind: Kind, pub shut: bool }
/// `open`: what is unfolded within answers. `slid`: how far wide things in them are scrolled. `zone`: what of it the mouse was on.
#[derive(Default)] pub struct Talk { laid: HashMap<(i64, bool), (u64, Rc<Part>)>, pub pics: Shown, pub open: HashSet<String>, pub slid: HashMap<String, (i32, i32)>, pub zone: u64, pub cursor: winit::window::CursorIcon }
/// Which answer a folding row is for.
pub fn folds(key: &str) -> Option<i64> { key.strip_prefix("turn:")?.parse().ok() }
impl Talk {
    /// One turn, laid out again only when it changed.
    pub fn part(&mut self, x: &Turn, f: &mut Fonts, t: &Theme, k: f32, w: i32) -> Rc<Part> {
        let mut h = DefaultHasher::new(); (x.text.len(), x.say.len(), x.name, x.kind, x.shut, x.ink, w, k.to_bits(), t.bg, t.fg, t.accent, self.open.len()).hash(&mut h); if x.kind == Kind::Live { x.say.hash(&mut h); }
        let (key, sig) = ((x.at, x.text.is_empty()), h.finish()); if let Some(p) = self.laid.get(&key).filter(|p| p.0 == sig) { return p.1.clone(); }
        (self.pics.no_live, self.pics.no_run) = (true, true); let mut l = Lay::new(f, t, k, &mut self.pics); lay(&mut l, x, w as f32, &self.open); let p = Rc::new(l.done()); self.pics.want.clear(); self.laid.insert(key, (sig, p.clone())); p
    }
    /// Those that are no more.
    pub fn keep(&mut self, is: impl Fn(i64) -> bool) { self.laid.retain(|k, _| k.1 || is(k.0)); }
}
fn lay(l: &mut Lay, x: &Turn, w: f32, open: &HashSet<String>) {
    let k = l.k; let look = Look { size: 13.0, lh: 20.8, weight: REGULAR, c: l.t.fg, sent: false };
    if !x.text.is_empty() {
        let y = l.y; let room = w * 0.85 - 28.0 * k; let said = Block::Text(x.text.split('\n').map(|s| vec![Span { text: s.into(), style: Style::default() }]).collect());
        let mut n = Lay::new(l.f, l.t, k, l.pics); n.blocks(&[said], 0.0, room, look, "", &|_| false); let p = n.done(); let wide = crate::thread::wide_of(l.f, l.t, k, &p).min(room).ceil();
        let r = Rect::new((w - wide - 28.0 * k) as i32, y as i32, (wide + 28.0 * k).ceil() as i32, p.h + l.z(20.0)); l.p.ops.push(Op::Round(r, 26.0 * k, mix(l.t.bg, l.t.fg, 0.09))); l.y = y + 10.0 * k; l.take(p, (w - wide - 14.0 * k) as i32); l.y = (r.y + r.h) as f32;
        // While the mouse is on it: when that was, and what to do with it.
        let zone = Rect::new(0, y as i32, w as i32, r.h + l.z(28.0)); l.y += 4.0 * k; let n = l.z(24.0); let end = when(l, zone, w, x.at); let b = Rect::new(end - n, l.y as i32, n, n);
        l.tool(zone, b, "copy", 13.0, "Copy message", Do::Copy(x.text.into())); l.tool(zone, Rect { x: b.x - n, ..b }, "pencil-simple", 13.0, "Edit and ask again", Do::Act("again", x.at.to_string())); l.y += 24.0 * k;
    }
    let y = l.y; let zone = Rect::new(0, y as i32, w as i32, l.z(ROW)); let base = l.base(y, ROW, 12.5, false);
    match x.kind {
        Kind::None => {}
        // The circle that turns is drawn apart: only that is new from picture to picture.
        Kind::Live => { l.fit(22.0 * k, base, w - 22.0 * k, x.say, REGULAR, 12.5, l.t.muted); l.y = y + l.z(ROW) as f32; }
        _ if x.say.is_empty() => { l.icon(0.0, y + ROW / 2.0 * k, "minus-circle", 14.0, l.t.dim); l.say(22.0 * k, base, "No answer", REGULAR, 12.5, l.t.dim); l.y = y + l.z(ROW) as f32; }
        _ => {
            let can = x.at != 0; if can { l.p.hits.push((zone, Do::Fold(format!("turn:{}", x.at)))); }
            l.over(zone, |l, hot| {
                let c = if hot && can { l.t.fg } else { l.t.muted }; let n = l.z(15.0); l.p.ops.push(Op::Logo(0, (y + (ROW / 2.0 - 7.5) * k).round() as i32, n, x.bin.into(), x.ink)); let e = 22.0 * k + l.fit(22.0 * k, base, w - 130.0 * k, x.name, MEDIUM, 12.5, c);
                if can { l.icon(e + 6.0 * k, y + ROW / 2.0 * k, if x.shut { "caret-right" } else { "caret-down" }, 12.0, c); }
            });
            let end = if can { l.y = y + 2.0 * k; when(l, zone, w, x.at) } else { w as i32 }; let n = l.z(24.0); l.tool(zone, Rect::new(end - n, (y + 2.0 * k) as i32, n, n), "copy", 13.0, "Copy answer", Do::Copy(x.say.into())); l.y = y + l.z(ROW) as f32;
            if x.shut { return; }
            l.y += 2.0 * k; let bad = x.kind == Kind::Bad; let in_ = if bad { l.icon(0.0, l.y + 10.4 * k, "warning-circle", 14.0, l.t.error); 22.0 * k } else { 0.0 };
            let look = if bad { Look { c: l.t.error, ..look } } else { look }; l.blocks(&md::reply(x.say), in_, w - in_, look, &format!("a{}", x.at), &|k| open.contains(k)); l.y += 4.0 * k;
        }
    }
}
/// The time at the end of a row of 24, while the mouse is in `zone`. Where it begins.
fn when(l: &mut Lay, zone: Rect, w: f32, at: i64) -> i32 {
    let k = l.k; let t = crate::thread::clock(at); let n = l.width(&t, REGULAR, 11.0 * k); let base = l.base(l.y, 24.0, 11.0, false); let x = w - n;
    l.p.ops.push(Op::Over(zone, vec![Op::Text { x, base, t: t.into(), weight: REGULAR, size: 11.0 * k, c: l.t.dim, at: flow::NONE, whole: 0 }], vec![])); (x - 6.0 * k) as i32
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn answers_fold() {
        let (mut f, t, mut c) = (Fonts::new(), crate::theme::of(&serde_json::json!({})), Talk::default()); let long = "One **bold** word.\n\n- a list\n- of two\n\n```\ncode\n```"; let mut x = Turn { at: 7, text: "go on", bin: "codex", ink: 0, name: "Codex", say: long, kind: Kind::Plain, shut: false };
        let open = c.part(&x, &mut f, &t, 1.0, 500); assert!(open.text.contains("bold word") && !open.text.contains("**")); assert!(open.hits.iter().any(|h| matches!(&h.1, Do::Fold(k) if folds(k) == Some(7)))); assert!(open.hits.iter().any(|h| matches!(&h.1, Do::Copy(s) if &**s == long)));
        assert!(Rc::ptr_eq(&open, &c.part(&x, &mut f, &t, 1.0, 500))); x.shut = true; let shut = c.part(&x, &mut f, &t, 1.0, 500); assert!(shut.h < open.h - 60 && !shut.text.contains("bold") && shut.text.contains("go on"));
        // Without a question there is only the answer; one that is worked on is a row.
        x.text = ""; assert_eq!(c.part(&x, &mut f, &t, 1.0, 500).h, ROW as i32); x.kind = Kind::Live; assert_eq!(c.part(&x, &mut f, &t, 1.0, 500).h, ROW as i32); assert_eq!(folds("other"), None);
        c.keep(|_| false); assert_eq!(c.laid.len(), 1);
    }
}
