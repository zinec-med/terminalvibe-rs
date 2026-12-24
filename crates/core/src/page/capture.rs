//! Pictures of a page: whole or a part, small enough for a model, and saying how to get from a picture to a click.
use super::{js_round, run, Frame, Page};
use crate::util::*;
use image::{codecs::jpeg::JpegEncoder, imageops, RgbImage};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect { pub x: f64, pub y: f64, pub width: f64, pub height: f64 }
impl Rect {
    pub fn of(v: &Value) -> Option<Rect> { let n = |k: &str| v[k].as_f64().or_else(|| v[k].as_str()?.trim().parse().ok()); Some(Rect { x: n("x")?, y: n("y")?, width: n("width")?, height: n("height")? }) }
}
/// A page as it is painted now: every canvas, video and frame of another site included.
pub struct Shot { pub image: RgbImage, pub width: f64, pub height: f64, pub dpr: f64 }
fn size(p: &Page) -> std::sync::mpsc::Receiver<Res<Value>> { p.start(&Frame::default(), "[innerWidth, innerHeight, devicePixelRatio || 1]", true) }
pub fn take(p: &Page, timeout: u64) -> Res<Shot> {
    let info = size(p);
    let start = Instant::now();
    let late = || format!("Screenshot timed out after {timeout}ms");
    let (mut asked, mut again, mut failed) = (vec![], Instant::now(), 0);
    let png = 'got: loop {
        if p.gone() { return Err("Browser page is not ready".into()); }
        if start.elapsed().as_millis() as u64 >= timeout { return Err(late()); }
        // A request can get stuck while the page isn't being painted: ask anew every second, and take what comes first.
        if asked.is_empty() || Instant::now() >= again { again = Instant::now() + Duration::from_secs(1); asked.push(p.send(None, "Page.captureScreenshot", json!({ "format": "png", "optimizeForSpeed": true }))); }
        let n = asked.len() as u64;
        let mut lost = None;
        for (i, rx) in asked.iter().enumerate() {
            match rx.recv_timeout(Duration::from_millis(50 / n)) {
                Ok(Ok(v)) => match v["data"].as_str().filter(|d| !d.is_empty()).and_then(unb64) { Some(b) => break 'got b, None => lost = Some((i, "Browser page has no painted frame yet".to_owned())) },
                Ok(Err(e)) => lost = Some((i, e)),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => lost = Some((i, "Browser page is not ready".into())),
                Err(_) => {}
            }
        }
        // Going back or forth, the page has no picture for a moment.
        if let Some((i, e)) = lost { asked.remove(i); failed += 1; if failed > 3 { return Err(e); } std::thread::sleep(Duration::from_millis([30, 150, 450][failed - 1])); }
    };
    let image = image::load_from_memory_with_format(&png, image::ImageFormat::Png).map_err(|e| e.to_string())?.into_rgb8();
    let v = info.recv_timeout(Duration::from_millis(600)).ok().and_then(Result::ok).and_then(|v| super::value(v).ok()).unwrap_or_default();
    let z = p.zoom_factor();
    let n = |i: usize, or: f64| v[i].as_f64().filter(|n| *n > 0.0).unwrap_or(or);
    Ok(Shot { width: n(0, js_round(f64::from(image.width()) / z)), height: n(1, js_round(f64::from(image.height()) / z)), dpr: n(2, 0.0), image })
}
impl Shot {
    /// The part of the picture that shows a rectangle of the page.
    pub fn part(&self, r: Rect) -> (u32, u32, u32, u32) {
        let (kx, ky) = (f64::from(self.image.width()) / self.width, f64::from(self.image.height()) / self.height);
        let x = js_round(r.x * kx).clamp(0.0, f64::from(self.image.width() - 1));
        let y = js_round(r.y * ky).clamp(0.0, f64::from(self.image.height() - 1));
        let to = |from: f64, end: f64, max: u32| (js_round(end) - from).clamp(1.0, f64::from(max) - from) as u32;
        (x as u32, y as u32, to(x, (r.x + r.width) * kx, self.image.width()), to(y, (r.y + r.height) * ky, self.image.height()))
    }
}
fn encode(i: &RgbImage, png: bool, quality: u8) -> Vec<u8> {
    let mut b = vec![];
    if png { let _ = i.write_to(&mut std::io::Cursor::new(&mut b), image::ImageFormat::Png); } else { let _ = JpegEncoder::new_with_quality(&mut b, quality).encode_image(i); }
    b
}
/// A caller that passes the last picture's hash gets none if it would be the same.
pub fn hash(b: &[u8]) -> String {
    let (mut h1, mut h2) = (0x811c_9dc5u32, 0x0100_0193 ^ b.len() as u32);
    for x in b { let x = u32::from(*x); h1 = (h1 ^ x).wrapping_mul(0x0100_0193); h2 = (h2 ^ (x + 1)).wrapping_mul(0x85eb_ca6b); }
    format!("{h1:08x}{h2:08x}")
}
fn capture(p: &Page, o: &Value) -> Res<Value> {
    let n = |k: &str, or: f64| Some(js_round(o[k].as_f64().unwrap_or(0.0))).filter(|n| *n != 0.0).unwrap_or(or);
    let zoom = p.zoom_factor();
    // A grid answers in text: one character per cell, for boards and other things drawn on a canvas.
    if o["grid"].is_object() {
        let mut g = o["grid"].clone();
        if !g["rect"].is_object() { g["rect"] = o["rect"].clone(); }
        let c = run::read_grid(p, &g, "grid", None)?;
        let mut out = json!({ "cols": c.cols, "rows": c.rows });
        if let Some(r) = Rect::of(&g["rect"]) { out["rect"] = g["rect"].clone(); let two = |n: f64| js_round(n * 100.0) / 100.0; out["cell"] = json!({ "w": two(r.width / c.cols as f64), "h": two(r.height / c.rows as f64) }); }
        for (k, v) in run::grid_text(&c, g["tolerance"].as_f64().unwrap_or(28.0)).as_object().unwrap() { out[k] = v.clone(); }
        return Ok(json!({ "grid": out, "zoom": zoom }));
    }
    let png = o["format"] == "png";
    let quality = n("quality", 65.0).clamp(10.0, 100.0) as u8;
    let s = take(p, o["timeoutMs"].as_f64().map_or(5000.0, |t| t.clamp(1000.0, 60000.0)) as u64)?;
    let rect = o["rect"].is_object().then(|| Rect::of(&o["rect"])).flatten();
    let mut max = n("maxWidth", 1024.0).clamp(100.0, 2560.0);
    // A picture of the whole page has one pixel per CSS pixel, whatever the zoom or the display: agents read a position
    // off it and click there. Very wide pages, and a width that was asked for, still scale down.
    let exact = rect.is_none() && o["maxWidth"].is_null() && s.width >= 100.0;
    if exact { max = s.width.min(1440.0); }
    let whole = match rect { Some(r) => { let (x, y, w, h) = s.part(r); imageops::crop_imm(&s.image, x, y, w, h).to_image() } None => s.image.clone() };
    let fit = |w: f64| { let h = js_round(f64::from(whole.height()) * w / f64::from(whole.width())).max(1.0); imageops::resize(&whole, w as u32, h as u32, imageops::FilterType::Triangle) };
    let wide = f64::from(whole.width());
    let mut img = if wide > max || (exact && wide < max && max == s.width) { fit(max) } else { whole.clone() };
    let mut b = encode(&img, png, quality);
    if let Some(limit) = o["maxBytes"].as_f64().filter(|m| !png && *m > 0.0) {
        let mut w = f64::from(img.width());
        for _ in 0..3 {
            if b.len() as f64 <= limit || w <= 100.0 { break; }
            w = (w * 0.75).floor().max(100.0);
            let (i, _) = (if wide > w { fit(w) } else { whole.clone() }, ());
            let e = encode(&i, false, quality);
            if e.len() >= b.len() { break; }
            (img, b) = (i, e);
        }
    }
    let view = json!({ "w": s.width, "h": s.height });
    let css = rect.map(|r| Rect { x: js_round(r.x.max(0.0)), y: js_round(r.y.max(0.0)), width: js_round(r.width).max(1.0), height: js_round(r.height).max(1.0) });
    let scale = js_round(f64::from(img.width()) / css.map_or(s.width, |r| r.width) * 10000.0) / 10000.0;
    let h = hash(&b);
    let extra = |o: &mut Value, clipped: bool| {
        if s.dpr > 0.0 { o["dpr"] = s.dpr.into(); }
        if let Some(r) = css { if clipped { o["clipped"] = true.into(); } o["rect"] = json!({ "x": r.x, "y": r.y, "width": r.width, "height": r.height }); }
        o["hash"] = h.clone().into();
    };
    let mut c = json!({ "viewport": view, "image": { "w": img.width(), "h": img.height() }, "scale": scale, "zoom": zoom });
    extra(&mut c, false);
    let same = o["sinceHash"] == *h;
    let mut m = json!({ "mimeType": if png { "image/png" } else { "image/jpeg" }, "width": img.width(), "height": img.height(), "viewport": view, "zoom": zoom, "scale": scale });
    extra(&mut m, true);
    m["coords"] = c;
    if same { m["unchanged"] = true.into(); } else { m["data"] = b64(&b).into(); }
    Ok(whole_numbers(m))
}
/// 1200.0 reads as 1200, as JavaScript writes it.
pub fn whole_numbers(v: Value) -> Value {
    match v {
        Value::Number(n) => n.as_f64().filter(|_| n.is_f64()).filter(|f| f.fract() == 0.0 && f.abs() < 9e15).map_or(Value::Number(n), |f| (f as i64).into()),
        Value::Array(l) => l.into_iter().map(whole_numbers).collect(),
        Value::Object(o) => o.into_iter().map(|(k, v)| (k, whole_numbers(v))).collect(),
        v => v,
    }
}
/// Several that ask for the same picture at once share it.
pub fn shared(p: &Page, o: &Value) -> Res<Value> {
    type Flight = Arc<(Mutex<Option<Res<Value>>>, Condvar)>;
    static ON: LazyLock<Mutex<HashMap<String, Flight>>> = LazyLock::new(Default::default);
    let key = format!("{}{o}", p.id);
    let (f, mine) = { let mut m = ON.lock().unwrap(); match m.get(&key) { Some(f) => (f.clone(), false), None => { let f = Flight::default(); m.insert(key.clone(), f.clone()); (f, true) } } };
    if !mine { return f.1.wait_while(f.0.lock().unwrap(), |r| r.is_none()).unwrap().clone().unwrap(); }
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| capture(p, o))).unwrap_or_else(|_| Err("The screenshot failed".into()));
    ON.lock().unwrap().remove(&key);
    *f.0.lock().unwrap() = Some(r.clone());
    f.1.notify_all();
    r
}
