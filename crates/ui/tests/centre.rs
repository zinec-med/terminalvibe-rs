//! Every icon's ink stands where the icon is said to be: as far from the middle as it was drawn, not further.
use tv_ui::{font::Fonts, icons::icon};
#[test] fn icons_are_centred() {
    let mut f = Fonts::new(); let mut bad = vec![];
    for n in ["pilcrow", "text-wrap", "columns", "rows", "plus", "x", "caret-down", "caret-right", "arrow-up", "dots-three", "dots-three-vertical", "info", "copy", "microphone", "gear", "magnifying-glass", "arrow-clockwise", "trash", "sidebar-simple"] {
        for size in [12.0f32, 13.0, 14.0, 15.0, 16.0, 17.5, 20.0] {
            let g = f.icon(icon(n), size, 0).unwrap(); let (mut sx, mut sy, mut s, mut x0, mut x1, mut y0, mut y1) = (0.0, 0.0, 0.0f32, i32::MAX, 0, i32::MAX, 0);
            for y in 0..g.h { for x in 0..g.w { let a = g.data[(y * g.w + x) as usize] as f32; if a > 40.0 { x0 = x0.min(x); x1 = x1.max(x + 1); y0 = y0.min(y); y1 = y1.max(y + 1); } sx += a * (x as f32 + 0.5); sy += a * (y as f32 + 0.5); s += a; } } let _ = (sx, sy, s);
            let (cx, cy) = (g.left as f32 + (x0 + x1) as f32 / 2.0 - size / 2.0, g.top as f32 - (y0 + y1) as f32 / 2.0 - size / 2.0);
            if cx.abs() > 0.6 || cy.abs() > 0.6 { bad.push(format!("{n} {size}: {cx:+.1} {cy:+.1}")); }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
