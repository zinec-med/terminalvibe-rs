//! Scrolling without painting it all again: what moves as one, and how its pixels move.
use crate::paint::{Canvas, Rect};
/// What moves as one when it is scrolled: `r` is all of the place, `core` the part whose pixels may be moved (not rounded corners), `top` how far it is scrolled.
#[derive(Clone, Copy, PartialEq, Debug)] pub struct Reel { pub r: Rect, pub core: Rect, pub top: i32 }
/// The pixels of `r` go up by `by` (down when less than nothing).
pub fn shift(px: &mut [u32], w: i32, r: Rect, by: i32) {
    if by == 0 || by.abs() >= r.h { return; } let n = r.w as usize; let at = |y: i32| (y * w + r.x) as usize;
    if by > 0 { for y in r.y..r.y + r.h - by { px.copy_within(at(y + by)..at(y + by) + n, at(y)); } } else { for y in (r.y - by..r.y + r.h).rev() { px.copy_within(at(y + by)..at(y + by) + n, at(y)); } }
}
impl Canvas<'_> {
    /// What is painted next scrolls in `r`, `top` of it above. `head` and `foot`: how much there stays as it is, such as round corners.
    pub fn reel(&mut self, r: Rect, top: i32, head: i32, foot: i32) { self.reels.push(Reel { r, core: Rect { y: r.y + head, h: (r.h - head - foot).max(0), ..r }, top }); }
}
