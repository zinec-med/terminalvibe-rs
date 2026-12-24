//! Pictures: PNG, JPEG, WebP, GIF, BMP, ICO and SVG into plain pixels, and those into any size.

#[derive(Debug, Clone)] pub struct Pic { pub w: i32, pub h: i32, pub px: Vec<u8> } // RGBA
/// Files a drawing names are not opened.
/// A drawing that says only how high or how wide it is: the other follows from what it shows, as in browsers.
fn whole(t: &str) -> std::borrow::Cow<'_, str> {
    static SIDES: std::sync::LazyLock<(regex::Regex, regex::Regex, regex::Regex)> = std::sync::LazyLock::new(|| { let r = |s: &str| regex::Regex::new(s).unwrap(); (r(r"(?s)<svg\b[^>]*>"), r(r#"\s(width|height)\s*=\s*["']\s*([\d.]+)(?:px)?\s*["']"#), r(r#"\sviewBox\s*=\s*["']\s*[-\d.]+[\s,]+[-\d.]+[\s,]+([\d.]+)[\s,]+([\d.]+)"#)) });
    let Some(head) = SIDES.0.find(t) else { return t.into() }; let h = head.as_str(); let any = |k: &str| h.contains(&format!(" {k}=")) || h.contains(&format!("\n{k}=")) || h.contains(&format!("\t{k}=")); if any("width") && any("height") { return t.into(); }
    let (Some(side), Some(b)) = (SIDES.1.captures(h), SIDES.2.captures(h)) else { return t.into() }; let n = |s: &str| s.parse::<f32>().unwrap_or(0.0); let (v, bw, bh) = (n(&side[2]), n(&b[1]), n(&b[2])); if v <= 0.0 || bw <= 0.0 || bh <= 0.0 { return t.into(); }
    let more = if &side[1] == "height" { format!(" width=\"{}\"", v * bw / bh) } else { format!(" height=\"{}\"", v * bh / bw) }; let at = head.start() + 4; format!("{}{more}{}", &t[..at], &t[at..]).into()
}
fn tree(t: &str) -> Option<resvg::usvg::Tree> { let t = &*whole(t); let mut o = resvg::usvg::Options::default(); o.image_href_resolver.resolve_string = Box::new(|_, _| None); resvg::usvg::Tree::from_str(t, &o).ok() }
/// A drawing, fitted into `w` × `h`; `ink` is what it calls the text's colour.
pub fn svg_size(t: &str) -> Option<(f32, f32)> { tree(t).map(|t| (t.size().width(), t.size().height())) }
pub fn svg(t: &str, w: i32, h: i32, ink: u32) -> Option<Pic> {
    use resvg::tiny_skia::{Pixmap, Transform};
    let tree = tree(&t.replace("currentColor", &format!("#{ink:06x}")))?; let s = tree.size(); let k = (w as f32 / s.width()).min(h as f32 / s.height());
    let mut m = Pixmap::new(w.clamp(1, 8192) as u32, h.clamp(1, 8192) as u32)?; resvg::render(&tree, Transform::from_scale(k, k).post_translate((w as f32 - s.width() * k) / 2.0, (h as f32 - s.height() * k) / 2.0), &mut m.as_mut());
    Some(Pic { w: m.width() as i32, h: m.height() as i32, px: m.pixels().iter().flat_map(|p| { let c = p.demultiply(); [c.red(), c.green(), c.blue(), c.alpha()] }).collect() })
}
/// As big as it says, at least 512 on its longer side.
fn drawing(b: &[u8]) -> Option<Pic> { let t = std::str::from_utf8(b).ok().filter(|t| t.contains("<svg"))?; let s = tree(t)?.size(); let k = (512.0 / s.width().max(s.height())).clamp(1.0, 64.0).min(4096.0 / s.width().max(s.height())); svg(t, (s.width() * k) as i32, (s.height() * k) as i32, 0) }
pub fn decode(b: &[u8]) -> Option<Pic> {
    if let Some(p) = drawing(b) { return Some(p); }
    let mut r = image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format().ok()?;
    let mut most = image::Limits::default(); most.max_alloc = Some(512 << 20); r.limits(most);
    let i = r.decode().ok()?.into_rgba8();
    Some(Pic { w: i.width() as i32, h: i.height() as i32, px: i.into_raw() })
}
impl Pic {
    /// Scaled so that it covers `w` × `h` and cut around its middle, or (`whole`) fits inside.
    pub fn sized(&self, w: i32, h: i32, whole: bool) -> Pic {
        let (sw, sh) = (self.w.max(1) as f32, self.h.max(1) as f32);
        let k = if whole { (w as f32 / sw).min(h as f32 / sh) } else { (w as f32 / sw).max(h as f32 / sh) };
        let (w, h) = if whole { (((sw * k).round() as i32).max(1), ((sh * k).round() as i32).max(1)) } else { (w.max(1), h.max(1)) };
        let (ox, oy, s) = ((sw - w as f32 / k) / 2.0, (sh - h as f32 / k) / 2.0, 1.0 / k);
        let mut px = vec![0; (w * h * 4) as usize];
        for y in 0..h { for x in 0..w {
            let (x0, y0) = ((ox + x as f32 * s).max(0.0), (oy + y as f32 * s).max(0.0)); let (x1, y1) = ((x0 + s).min(sw), (y0 + s).min(sh));
            let o = &mut px[((y * w + x) * 4) as usize..][..4];
            if s <= 1.0 { // bigger than it is: between its pixels
                let (fx, fy) = ((x0 + s / 2.0 - 0.5).max(0.0), (y0 + s / 2.0 - 0.5).max(0.0)); let (ix, iy) = (fx as i32, fy as i32); let (tx, ty) = (fx - ix as f32, fy - iy as f32);
                let at = |x: i32, y: i32, c: usize| self.px[((y.min(self.h - 1) * self.w + x.min(self.w - 1)) * 4) as usize + c] as f32;
                for c in 0..4 { o[c] = ((at(ix, iy, c) * (1.0 - tx) + at(ix + 1, iy, c) * tx) * (1.0 - ty) + (at(ix, iy + 1, c) * (1.0 - tx) + at(ix + 1, iy + 1, c) * tx) * ty) as u8; }
                continue;
            }
            let (mut sum, mut all) = ([0f32; 4], 0f32);
            for sy in y0 as i32..(y1.ceil() as i32).min(self.h) { for sx in x0 as i32..(x1.ceil() as i32).min(self.w) {
                let k = (((sx + 1) as f32).min(x1) - (sx as f32).max(x0)) * (((sy + 1) as f32).min(y1) - (sy as f32).max(y0));
                let p = &self.px[((sy * self.w + sx) * 4) as usize..][..4]; let a = p[3] as f32 * k; all += k;
                for c in 0..3 { sum[c] += p[c] as f32 * a; } sum[3] += a;
            } }
            for c in 0..3 { o[c] = (sum[c] / sum[3].max(0.001)) as u8; } o[3] = (sum[3] / all.max(0.001)) as u8;
        } }
        Pic { w, h, px }
    }
}
impl Pic {
    /// Left and right change places; then a quarter to the right, `n` times.
    pub fn turned(&self, n: u8, flip: bool) -> Pic {
        let (w, h) = if n % 2 == 1 { (self.h, self.w) } else { (self.w, self.h) }; let mut px = Vec::with_capacity(self.px.len());
        for y in 0..h { for x in 0..w { let (a, b) = match n % 4 { 0 => (x, y), 1 => (y, self.h - 1 - x), 2 => (self.w - 1 - x, self.h - 1 - y), _ => (self.w - 1 - y, x) }; let a = if flip { self.w - 1 - a } else { a }; let i = ((b * self.w + a) * 4) as usize; px.extend_from_slice(&self.px[i..i + 4]); } }
        Pic { w, h, px }
    }
    /// The part that shows in a window `w` × `h` when it is drawn `k` times as big with its corner at `x`, `y` of it.
    pub fn window(&self, k: f32, x: f32, y: f32, w: i32, h: i32) -> Pic {
        let mut px = vec![0; (w * h * 4) as usize];
        let cols: Vec<(usize, usize, u32)> = (0..w).map(|i| { let f = ((i as f32 + 0.5 - x) / k - 0.5).clamp(0.0, (self.w - 1) as f32); let a = f as usize; (a * 4, (a + 1).min(self.w as usize - 1) * 4, ((f - a as f32) * 256.0) as u32) }).collect();
        for j in 0..h { let f = ((j as f32 + 0.5 - y) / k - 0.5).clamp(0.0, (self.h - 1) as f32); let a = f as usize; let b = (a + 1).min(self.h as usize - 1); let v = ((f - a as f32) * 256.0) as u32; let row = self.w as usize * 4; let (r0, r1) = (&self.px[a * row..(a + 1) * row], &self.px[b * row..(b + 1) * row]); let out = &mut px[(j * w * 4) as usize..][..w as usize * 4];
            for (o, (p, q, u)) in out.chunks_exact_mut(4).zip(&cols) { for c in 0..4 { let t = r0[p + c] as u32 * (256 - u) + r0[q + c] as u32 * u; let d = r1[p + c] as u32 * (256 - u) + r1[q + c] as u32 * u; o[c] = ((t * (256 - v) + d * v) >> 16) as u8; } } }
        Pic { w, h, px }
    }
}
#[cfg(test)] #[test] fn one_side_is_enough() {
    let f = |h: &str| svg_size(&format!(r#"<svg xmlns="http://www.w3.org/2000/svg" {h}><path d="M0 0h9v9z"/></svg>"#)).unwrap();
    assert_eq!(f(r#"height="16" viewBox="0 0 40 40""#), (16.0, 16.0)); assert_eq!(f(r#"viewBox="0 0 40 20" width="10""#), (10.0, 5.0)); assert_eq!(f(r#"viewBox="0 0 40 20""#), (40.0, 20.0)); assert_eq!(f(r#"width="3" height="4" viewBox="0 0 40 20""#), (3.0, 4.0));
}
/// Base64, as in `data:` addresses.
pub fn unb64(s: &str) -> Option<Vec<u8>> { use base64::Engine; base64::engine::general_purpose::STANDARD.decode(s).ok() }
