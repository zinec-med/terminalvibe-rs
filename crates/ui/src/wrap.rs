//! Text into lines that fit.
use crate::font::Fonts;
use std::ops::Range;

/// Where the lines of a text are when none may be wider than `w`: at spaces where there are some, inside a word that is too long, and at each line end.
pub fn wrap(f: &mut Fonts, t: &str, w: i32, weight: usize, size: f32) -> Vec<Range<usize>> {
    let mut out = vec![]; let mut from = 0;
    for part in t.split('\n') {
        let end = from + part.len(); let mut a = from;
        loop {
            if fits(f, &t[a..end], w, weight, size) { out.push(a..end); break; }
            // The most letters that fit, then back to the last space among them.
            let ends: Vec<usize> = t[a..end].char_indices().skip(1).map(|c| a + c.0).collect(); let (mut lo, mut hi) = (0, ends.len());
            while lo < hi { let m = (lo + hi) / 2; if fits(f, t[a..ends[m]].trim_end(), w, weight, size) { lo = m + 1; } else { hi = m; } }
            let most = if lo == 0 { ends.first().copied().unwrap_or(end) } else { ends[lo - 1] };
            let cut = if t[most..end].starts_with(' ') { most + 1 } else { t[a..most].rfind(' ').map_or(most, |i| a + i + 1) };
            out.push(a..cut); a = cut; if a >= end { break; }
        }
        from = end + 1;
    }
    out
}
fn fits(f: &mut Fonts, t: &str, w: i32, weight: usize, size: f32) -> bool { t.is_empty() || f.line(t, weight, size).1.ceil() as i32 <= w }

#[test] fn lines() {
    let mut f = Fonts::new(); let mut on = |t: &str, w: i32| wrap(&mut f, t, w, 0, 13.0).into_iter().map(|r| t[r].to_owned()).collect::<Vec<_>>();
    assert_eq!(on("one two", 500), ["one two"]); assert_eq!(on("a\n\nb", 500), ["a", "", "b"]); assert_eq!(on("", 50), [""]);
    let l = on("one two three four five six", 70); assert!(l.len() > 2 && l.concat() == "one two three four five six", "{l:?}"); let l = on("abcdefghijklmnopqrstuvwxyz", 60); assert!(l.len() > 2 && l.concat().len() == 26); assert_eq!(on("wide", 1).concat(), "wide");
}
