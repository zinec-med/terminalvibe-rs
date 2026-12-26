//! Pictures in the window: icons and backgrounds, kept in the saved state as `data:` addresses. Decoded once for a size.
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

pub use tv_ui::pic::*;
#[derive(Default)] pub struct Pics(HashMap<(u64, i32, i32), Option<Pic>>);

/// The bytes of a `data:` address.
pub fn bytes(src: &str) -> Option<Vec<u8>> { let (head, body) = src.strip_prefix("data:")?.split_once(',')?; if head.ends_with(";base64") { return tv_core::util::unb64(body); }
    let (b, mut o, mut i) = (body.as_bytes(), vec![], 0); while i < b.len() { let two = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()); if let Some(c) = two { o.push(c); i += 3; } else { o.push(b[i]); i += 1; } } Some(o)
}
impl Pics {
    /// `src`: an address, the name of a picture beside the saved state, or a file by its path.
    pub fn get(&mut self, src: &serde_json::Value, w: i32, h: i32) -> Option<&Pic> {
        let id = src["image"].as_str().or(src["file"].as_str()).or(src.as_str()).filter(|s| !s.is_empty())?;
        let mut s = std::hash::DefaultHasher::new(); (id.len(), &id.as_bytes()[..id.len().min(3000)], &id.as_bytes()[id.len().saturating_sub(300)..]).hash(&mut s);
        if self.0.len() > 200 { self.0.clear(); }
        self.0.entry((s.finish(), w, h)).or_insert_with(|| load(src).map(|p| p.sized(w, h, false))).as_ref()
    }
}
pub fn load(src: &serde_json::Value) -> Option<Pic> { if let Some(f) = src["file"].as_str() { return decode(&std::fs::read(f).ok()?); } let s = src["image"].as_str().map(|_| tv_core::files::read_stored_image(&src["image"])); decode(&bytes(s.as_ref().unwrap_or(src).as_str()?)?) }
/// A picture file as an address for the saved state, no bigger than `most` pixels when that makes it smaller.
pub fn address(file: &std::path::Path, most: i32) -> Option<String> {
    let b = std::fs::read(file).ok()?;
    let kind = match image::guess_format(&b) { Ok(f) => f.to_mime_type(), Err(_) if b.windows(4).take(400).any(|w| w == b"<svg") => "image/svg+xml", Err(_) => return None };
    let plain = format!("data:{kind};base64,{}", tv_core::util::b64(&b));
    if !matches!(kind, "image/png" | "image/jpeg" | "image/bmp") { return Some(plain); }
    let p = decode(&b)?;
    let p = if p.w.max(p.h) > most { p.sized(most, most, true) } else { p };
    let mut out = std::io::Cursor::new(vec![]);
    image::RgbaImage::from_raw(p.w as u32, p.h as u32, p.px)?.write_to(&mut out, image::ImageFormat::Png).ok()?;
    let small = format!("data:image/png;base64,{}", tv_core::util::b64(out.get_ref()));
    Some(if small.len() < plain.len() { small } else { plain })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn there_and_back() {
        let f = std::env::temp_dir().join(format!("tv-pic-{}.png", std::process::id()));
        image::RgbaImage::from_fn(300, 100, |x, _| image::Rgba([if x < 150 { 255 } else { 0 }, 0, 9, 255])).save(&f).unwrap();
        let a = address(&f, 64).unwrap(); std::fs::remove_file(&f).unwrap();
        let p = decode(&bytes(&a).unwrap()).unwrap(); assert_eq!((p.w, p.h), (64, 21));
        let mut all = Pics::default(); let v = |s: &str| serde_json::json!(s); let c = all.get(&v(&a), 20, 20).unwrap(); assert!((c.w, c.h) == (20, 20) && c.px[0] > 250 && c.px[19 * 4] < 5);
        assert!(all.get(&v(&a), 200, 90).is_some() && all.get(&v("data:image/png;base64,AAAA"), 9, 9).is_none() && all.get(&v(""), 9, 9).is_none());
    }
}
