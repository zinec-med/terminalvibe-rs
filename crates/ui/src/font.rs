//! Letters: outlines into small grey pictures, each made once. The app's own fonts are in the program; the system's
//! are looked at when a letter is missing from those, or the user has chosen another font.
use std::collections::HashMap;
use swash::scale::{image::Content, Render, ScaleContext, Source, StrikeWith};
use swash::shape::ShapeContext;
use swash::zeno::{Format, Transform, Vector};
use swash::{CacheKey, FontRef};

/// Added to a weight: slanted.
pub const ITALIC: usize = 8;
pub const REGULAR: usize = 0; pub const MEDIUM: usize = 1; pub const SEMIBOLD: usize = 2; pub const ICONS: usize = 3; const MONO: usize = 4;
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key { face: u16, glyph: u16, size: u16, sub: u8, bold: bool, italic: bool }
pub struct Glyph { pub left: i32, pub top: i32, pub w: i32, pub h: i32, pub color: bool, pub data: Box<[u8]>, /** Where the graphics card has it: see deck.rs. */ pub spot: std::cell::Cell<(u32, u16, u16)> }
enum Data { Own(&'static [u8]), System(fontdb::ID) }
struct Face { data: Data, offset: u32, key: CacheKey }
pub struct Fonts { lucide: Option<usize>, /** What is to be drawn, where the graphics card does it: it goes wherever the letters go. */ pub deck: Option<Box<crate::deck::Deck>>,
    faces: Vec<Face>, db: Option<fontdb::Database>, glyphs: HashMap<Key, Option<Glyph>>, lines: HashMap<u64, (Vec<(Key, i32)>, f32)>, cuts: HashMap<u64, Option<std::rc::Rc<str>>>,
    /// The terminal's faces: regular, bold, italic, bold italic, each with what has to be faked.
    mono: [(usize, bool, bool); 4], found: HashMap<(char, bool), Option<usize>>, spare: Vec<usize>, own: HashMap<String, (u64, fontdb::ID)>,
    scale: ScaleContext, shape: ShapeContext,
    /// Which picture a letter has in a font of the system: finding out opens its file, and a terminal asks for each letter of each frame.
    ids: std::cell::RefCell<HashMap<(usize, char), u16>>,
}
impl Face {
    fn with<R>(&self, db: Option<&fontdb::Database>, f: impl FnOnce(FontRef) -> R) -> Option<R> {
        match self.data {
            Data::Own(d) => Some(f(FontRef { data: d, offset: self.offset, key: self.key })),
            Data::System(id) => db?.with_face_data(id, |d, _| f(FontRef { data: d, offset: self.offset, key: self.key })),
        }
    }
}
/// A font file as the shapes are read from it: web fonts are packed.
pub fn plain(b: Vec<u8>) -> Option<Vec<u8>> { let b = match b.get(..4)? { b"wOFF" => wuff::decompress_woff1(&b).ok()?, b"wOF2" => wuff::decompress_woff2(&b).ok()?, _ => b }; FontRef::from_index(&b, 0)?; Some(b) }
fn is_rtl_char(c: char) -> bool {
    matches!(c as u32,
        0x0590..=0x08FF | // Hebrew, Arabic, Syriac, Arabic Supplement, Thaana, NKo, Samaritan, Mandaic, Arabic Extended
        0xFB1D..=0xFDFF | // Hebrew & Arabic Presentation Forms-A
        0xFE70..=0xFEFF | // Arabic Presentation Forms-B
        0x200F | 0x202A..=0x202E | 0x2066..=0x2069 // BiDi control marks
    )
}
fn run_script(s: &str) -> swash::text::Script {
    use swash::text::{Codepoint, Script};
    s.chars().map(Codepoint::script).find(|sc| !matches!(sc, Script::Common | Script::Inherited | Script::Unknown)).unwrap_or(Script::Latin)
}
impl Fonts {
    pub fn new() -> Fonts {
        let own = |d: &'static [u8]| { let f = FontRef::from_index(d, 0).expect("a font"); Face { data: Data::Own(d), offset: f.offset, key: f.key } };
        let faces = vec![own(include_bytes!("../assets/GeistSans.ttf")), own(include_bytes!("../assets/GeistSans-Medium.ttf")), own(include_bytes!("../assets/GeistSans-Semibold.ttf")), own(include_bytes!("../assets/icons.ttf")), own(include_bytes!("../assets/GeistMono.ttf"))];
        Fonts { faces, db: None, glyphs: HashMap::new(), lines: HashMap::new(), cuts: HashMap::new(), mono: Self::GEIST, found: HashMap::new(), spare: vec![], own: HashMap::new(), deck: None, lucide: None, scale: ScaleContext::new(), shape: ShapeContext::new(), ids: Default::default() }
    }
    /// Nothing, for while the real ones are lent out.
    pub fn none() -> Fonts { Fonts { faces: vec![], db: None, glyphs: HashMap::new(), lines: HashMap::new(), cuts: HashMap::new(), mono: Self::GEIST, found: HashMap::new(), spare: vec![], own: HashMap::new(), deck: None, lucide: None, scale: ScaleContext::new(), shape: ShapeContext::new(), ids: Default::default() } }
    const GEIST: [(usize, bool, bool); 4] = [(MONO, false, false), (MONO, true, false), (MONO, false, true), (MONO, true, true)];
    fn db(&mut self) -> &fontdb::Database { self.db.get_or_insert_with(|| { let mut d = fontdb::Database::new(); d.load_system_fonts(); d }) }
    fn add(&mut self, id: fontdb::ID) -> Option<usize> {
        let (offset, key) = self.db().with_face_data(id, |d, i| FontRef::from_index(d, i as usize).map(|f| (f.offset, f.key)))??;
        self.faces.push(Face { data: Data::System(id), offset, key });
        Some(self.faces.len() - 1)
    }
    /// The fonts the user brought along: name, and the file as an address.
    pub fn own_fonts(&mut self, v: &serde_json::Value) {
        let Some(m) = v.as_object() else { self.own.clear(); return };
        self.own.retain(|n, _| m.keys().any(|k| k.replace(['\'', '"'], "").trim() == n));
        for (n, f) in m {
            let (n, url) = (n.replace(['\'', '"'], "").trim().to_owned(), f["dataUrl"].as_str().unwrap_or("")); let mark = { use std::hash::{Hash, Hasher}; let mut h = std::hash::DefaultHasher::new(); url.hash(&mut h); h.finish() };
            if self.own.get(&n).is_some_and(|o| o.0 == mark) { continue; }
            let Some(d) = url.split_once(',').and_then(|u| crate::pic::unb64(u.1)).and_then(plain) else { continue };
            self.db(); let id = self.db.as_mut().unwrap().load_font_source(fontdb::Source::Binary(std::sync::Arc::new(d))); if let Some(id) = id.first() { self.own.insert(n, (mark, *id)); }
        }
    }
    /// The terminal's font, from a CSS list of names.
    pub fn set_terminal_font(&mut self, list: &str) {
        (self.mono, self.found) = (Self::GEIST, HashMap::new());
        for name in list.split(',').map(|n| n.trim().trim_matches(['\'', '"'])) {
            if name == "Geist Mono" { return; }
            if name.is_empty() || name == "monospace" { continue; }
            if let Some(id) = self.own.get(name).map(|o| o.1) { if let Some(f) = self.add(id) { self.mono = [(f, false, false), (f, true, false), (f, false, true), (f, true, true)]; return; } }
            let pick = |db: &fontdb::Database, w: u16, i: bool| db.query(&fontdb::Query { families: &[fontdb::Family::Name(name)], weight: fontdb::Weight(w), stretch: fontdb::Stretch::Normal, style: if i { fontdb::Style::Italic } else { fontdb::Style::Normal } })
                .and_then(|id| db.face(id)).map(|f| (f.id, w > 500 && f.weight.0 < 600, i && f.style == fontdb::Style::Normal));
            let ids = [(400, false), (700, false), (400, true), (700, true)].map(|(w, i)| pick(self.db(), w, i));
            if ids[0].is_none() { continue; }
            let faces = ids.map(|f| f.and_then(|(id, b, i)| Some((self.add(id)?, b, i))));
            if let [Some(a), b, c, d] = faces { self.mono = [a, b.unwrap_or((a.0, true, false)), c.unwrap_or((a.0, false, true)), d.unwrap_or((a.0, true, true))]; return; }
        }
    }
    fn glyph_id(&self, face: usize, c: char) -> u16 {
        let look = || self.faces[face].with(self.db.as_ref(), |f| f.charmap().map(c)).unwrap_or(0); if let Data::Own(_) = self.faces[face].data { return look(); }
        if let Some(g) = self.ids.borrow().get(&(face, c)) { return *g; } let g = look(); let mut ids = self.ids.borrow_mut(); if ids.len() > 20000 { ids.clear(); } ids.insert((face, c), g); g
    }
    /// Width of a terminal cell, and how far its letters reach up and down, for a size in pixels.
    pub fn cell(&self, size: f32) -> (f32, f32, f32) {
        self.faces[self.mono[0].0].with(self.db.as_ref(), |f| {
            let m = f.metrics(&[]).scale(size);
            (f.glyph_metrics(&[]).scale(size).advance_width(f.charmap().map('W')), m.ascent, m.descent)
        }).unwrap_or((size * 0.6, size, size * 0.25))
    }
    /// A face that has the letter, among the system's. `mono`: prefer monospaced (terminal) vs proportional (UI/RTL).
    fn elsewhere(&mut self, c: char, mono: bool) -> Option<usize> {
        if let Some(f) = self.found.get(&(c, mono)) { return *f; }
        let mut f = self.spare.iter().copied().find(|f| self.glyph_id(*f, c) != 0);
        if f.is_none() || (!mono && f.is_some_and(|i| matches!(self.faces[i].data, Data::System(id) if self.db.as_ref().and_then(|d| d.face(id)).is_some_and(|fi| fi.monospaced)))) {
            let emoji = matches!(c as u32, 0x1f000..=0x1faff);
            let rank = |x: &fontdb::FaceInfo| { let n = x.families.first().map_or("", |f| f.0.as_str()); (n.contains("Emoji") != emoji, x.style != fontdb::Style::Normal, x.weight.0.abs_diff(400), x.monospaced != mono, !n.contains("Noto"), !n.contains("Segoe"), !n.contains("DejaVu")) };
            let mut l: Vec<_> = self.db().faces().map(|x| (rank(x), x.id)).collect();
            l.sort_by_key(|x| x.0);
            let db = self.db();
            let id = l.into_iter().map(|x| x.1).find(|id| db.with_face_data(*id, |d, i| FontRef::from_index(d, i as usize).is_some_and(|f| f.charmap().map(c) != 0)) == Some(true));
            if let Some(added) = id.and_then(|id| self.add(id)) {
                f = Some(added);
                self.spare.push(added);
            }
        }
        self.found.insert((c, mono), f);
        f
    }
    /// The picture of a letter in the terminal.
    pub fn terminal(&mut self, c: char, bold: bool, italic: bool, size: f32) -> Option<&Glyph> {
        let (mut face, mut b, mut i) = self.mono[bold as usize + 2 * italic as usize];
        let mut g = self.glyph_id(face, c);
        if g == 0 { let f = self.elsewhere(c, true)?; (face, b, i) = (f, bold, italic); g = self.glyph_id(f, c); }
        self.glyph(Key { face: face as u16, glyph: g, size: (size * 16.0) as u16, sub: 0, bold: b, italic: i })
    }
    pub fn icon(&mut self, c: u32, size: f32, sub: u8) -> Option<&Glyph> { if c >= crate::icons::LETTERED { return self.lettered((c - crate::icons::LETTERED) as usize, size, sub); } let ch = char::from_u32(c)?; let (mut face, mut g) = (ICONS, self.glyph_id(ICONS, ch));
        if g == 0 { if self.lucide.is_none() { let d = crate::icons::font(); let f = FontRef::from_index(d, 0)?; self.lucide = Some(self.faces.len()); self.faces.push(Face { data: Data::Own(d), offset: f.offset, key: f.key }); } face = self.lucide?; g = self.glyph_id(face, ch); }
        self.glyph(Key { face: face as u16, glyph: g, size: (size * 16.0) as u16, sub, bold: false, italic: false }) }
    /// The icon of a kind of file: a sheet, and letters that say which.
    fn lettered(&mut self, i: usize, size: f32, sub: u8) -> Option<&Glyph> {
        let t = *crate::icons::LETTERS.get(i)?; let k = Key { face: u16::MAX, glyph: i as u16, size: (size * 16.0) as u16, sub, bold: false, italic: false };
        if !self.glyphs.contains_key(&k) {
            use resvg::tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform}; let _ = FillRule::Winding;
            let n = size.ceil() as i32 + 2; let u = size / 24.0; let (dx, dy) = ((sub & 3) as f32 / 4.0, 1.0 - (sub >> 2) as f32 / 4.0 + (n as f32 - 2.0 - size));
            let mut m = Pixmap::new(n as u32, n as u32)?; let mut p = PathBuilder::new(); const C: f32 = 0.8954; // how far a corner's handles are off, for its two units
            p.move_to(14.0, 2.0); p.line_to(6.0, 2.0); p.cubic_to(6.0 - 2.0 + C, 2.0, 4.0, 4.0 - 2.0 + C, 4.0, 4.0); p.line_to(4.0, 20.0); p.cubic_to(4.0, 22.0 - C, 6.0 - 2.0 + C, 22.0, 6.0, 22.0); p.line_to(18.0, 22.0); p.cubic_to(20.0 - C, 22.0, 20.0, 22.0 - C, 20.0, 20.0); p.line_to(20.0, 8.0); p.close(); p.move_to(14.0, 2.0); p.line_to(14.0, 8.0); p.line_to(20.0, 8.0);
            let mut ink = Paint::default(); ink.set_color_rgba8(255, 255, 255, 255); ink.anti_alias = true;
            m.stroke_path(&p.finish()?, &ink, &Stroke { width: 1.85, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() }, Transform::from_scale(u, u).post_translate(dx, dy), None);
            let mut px: Vec<u8> = m.pixels().iter().map(|p| p.alpha()).collect();
            let points = match t.len() { 1 | 2 => 7.6, 3 => 6.6, _ => 5.2 } * u; let (l, wide) = self.line(t, SEMIBOLD, points); let x = 12.0 * u + dx - wide / 2.0; let base = ((17.6 * u + dy) * 4.0).round() as i32; let up = (base + 3).div_euclid(4);
            for (g, at) in l { let s = (x * 4.0).round() as i32 + at * 4 + g.sub as i32; let g = Key { sub: s.rem_euclid(4) as u8 | ((up * 4 - base) as u8) << 2, bold: true, ..g }; let at = s.div_euclid(4); if let Some(g) = self.glyph(g) { for y in 0..g.h { for x in 0..g.w { let (tx, ty) = (at + g.left + x, up - g.top + y); if tx >= 0 && ty >= 0 && tx < n && ty < n { let d = &mut px[(ty * n + tx) as usize]; *d = (*d).max(g.data[(y * g.w + x) as usize]); } } } } }
            self.glyphs.insert(k, Some(Glyph { left: 0, top: n - 1, w: n, h: n, color: false, data: px.into(), spot: Default::default() }));
        }
        self.glyphs.get(&k)?.as_ref()
    }
    pub fn glyph(&mut self, k: Key) -> Option<&Glyph> {
        if !self.glyphs.contains_key(&k) {
            if self.glyphs.len() > 6000 { self.glyphs.clear(); }
            let (face, scale) = (&self.faces[k.face as usize], &mut self.scale);
            let size = k.size as f32 / 16.0;
            let g = face.with(self.db.as_ref(), |f| {
                let mut s = scale.builder(f).size(size).hint(false).build();
                let mut r = Render::new(&[Source::ColorOutline(0), Source::ColorBitmap(StrikeWith::BestFit), Source::Outline]);
                r.format(Format::Alpha).offset(Vector::new((k.sub & 3) as f32 / 4.0, (k.sub >> 2) as f32 / 4.0));
                if k.bold { r.embolden(size / 45.0); } // as much as Chromium does
                if k.italic { r.transform(Some(Transform::new(1.0, 0.0, 0.25, 1.0, 0.0, 0.0))); }
                r.render(&mut s, k.glyph)
            }).flatten().map(|i| Glyph { left: i.placement.left, top: i.placement.top, w: i.placement.width as i32, h: i.placement.height as i32, color: i.content == Content::Color, data: i.data.into(), spot: Default::default() });
            self.glyphs.insert(k, g);
        }
        self.glyphs.get(&k)?.as_ref()
    }
    /// What of a text fits in a width, with an ellipsis. None: all of it. What was found is kept: a list that scrolls asks for each frame.
    pub fn cut(&mut self, t: &str, w: i32, weight: usize, size: f32) -> Option<std::rc::Rc<str>> {
        use std::hash::{Hash, Hasher}; let mut h = std::hash::DefaultHasher::new(); (t, w, weight, size.to_bits()).hash(&mut h); let h = h.finish(); if let Some(c) = self.cuts.get(&h) { return c.clone(); }
        // No letter is as narrow as this: more of a long text needn't be looked at.
        let most = (w.max(0) as f32 / (size * 0.15)) as usize + 8; let ends: Vec<usize> = t.char_indices().map(|c| c.0).chain([t.len()]).take(most + 1).collect(); let all = ends.last() == Some(&t.len()); let mut wide = |s: &str| self.line_of(s, weight, size).1.ceil() as i32;
        // (Sums of rounded distances may be a pixel off: that takes no letters away.)
        let c = if all && wide(t) <= w + if w > 0 { (size * 0.12).round() as i32 } else { 0 } { None } else {
            let made = |n: usize| format!("{}…", t[..ends[n]].trim_end()); let (mut a, mut b) = (0, ends.len() - all as usize); while a + 1 < b { let m = (a + b) / 2; if wide(&made(m)) <= w { a = m; } else { b = m; } }
            Some(if a == 0 && wide("…") > w { "".into() } else { made(a).into() })
        };
        if self.cuts.len() > 1500 { self.cuts.clear(); } self.cuts.insert(h, c.clone()); c
    }
    /// Letters of the interface, one after another: which, and where from the start. And the width of all.
    pub fn line(&mut self, t: &str, weight: usize, size: f32) -> (Vec<(Key, i32)>, f32) {
        use std::hash::{Hash, Hasher}; let mut h = std::hash::DefaultHasher::new(); (t, weight, size.to_bits()).hash(&mut h); let h = h.finish(); if let Some(l) = self.lines.get(&h) { return l.clone(); }
        let l = self.line_of(t, weight, size); if self.lines.len() > 1500 { self.lines.clear(); } self.lines.insert(h, l.clone()); l
    }
    fn shape_run(&mut self, slice: &str, face: usize, rtl: bool, italic: bool, size: f32, q: u16, out: &mut Vec<(Key, i32)>, x: &mut f32) {
        let dir = if rtl { swash::shape::Direction::RightToLeft } else { swash::shape::Direction::LeftToRight };
        let script = run_script(slice);
        let mut clusters: Vec<Vec<(u16, f32, f32)>> = vec![];
        let (faces, db, shape) = (&self.faces, self.db.as_ref(), &mut self.shape);
        let shaped = faces[face].with(db, |f| {
            let mut s = shape.builder(f).script(script).direction(dir).size(size).build();
            s.add_str(slice);
            s.shape_with(|c| {
                let mut cg = Vec::with_capacity(c.glyphs.len());
                for g in c.glyphs { cg.push((g.id, g.x, g.advance)); }
                if !cg.is_empty() { clusters.push(cg); }
            });
        }).is_some();
        if !shaped { return; }
        // Swash outputs RTL clusters in logical order; reverse clusters (not intra-cluster glyphs) for visual left-to-right placement.
        if rtl { clusters.reverse(); }
        for cg in clusters {
            for (gid, gx, adv) in cg {
                let s = ((*x + gx) * 4.0).round() as i32;
                out.push((Key { face: face as u16, glyph: gid, size: q, sub: s.rem_euclid(4) as u8, bold: false, italic }, s.div_euclid(4)));
                *x += adv;
            }
        }
    }
    fn line_of(&mut self, t: &str, weight: usize, size: f32) -> (Vec<(Key, i32)>, f32) {
        let bare: String; let t = if crate::veil::veiled(t) { bare = t.chars().map(|c| crate::veil::behind(c).unwrap_or(c)).collect(); &bare } else { t };
        let (weight, italic) = (weight & 7, weight & ITALIC != 0);
        let (mut out, mut x) = (vec![], 0f32);
        let q = (size * 16.0) as u16;
        let place = |out: &mut Vec<(Key, i32)>, face: usize, glyph: u16, x: f32| { let s = (x * 4.0).round() as i32; out.push((Key { face: face as u16, glyph, size: q, sub: s.rem_euclid(4) as u8, bold: false, italic }, s.div_euclid(4))); };
        let has_rtl = t.chars().any(is_rtl_char);
        let mut missing = false;
        if !has_rtl {
            let shape = &mut self.shape;
            self.faces[weight].with(None, |f| {
                let mut s = shape.builder(f).size(size).build();
                s.add_str(t);
                s.shape_with(|c| for g in c.glyphs { missing |= g.id == 0; place(&mut out, weight, g.id, x + g.x); x += g.advance; });
            });
            if !missing { return (out, x); }
            (x, _) = (0.0, out.clear());
        }
        // BiDi reordering (UAX #9) + per-run OpenType shaping with swash on fallback fonts.
        let bidi = unicode_bidi::BidiInfo::new(t, None);
        for para in &bidi.paragraphs {
            let (levels, runs) = bidi.visual_runs(para, para.range.clone());
            for run in runs {
                let rtl = levels[run.start].is_rtl();
                let slice = &t[run];
                // Split into contiguous same-face sub-runs, keeping spaces/marks on the active RTL face when supported.
                let mut parts: Vec<(usize, usize, usize)> = vec![];
                let mut cur_face: Option<usize> = None;
                let mut start = 0usize;
                for (i, c) in slice.char_indices() {
                    let face = if rtl {
                        if let Some(cf) = cur_face.filter(|&cf| cf != weight && self.glyph_id(cf, c) != 0) { cf }
                        else if is_rtl_char(c) || self.glyph_id(weight, c) == 0 { self.elsewhere(c, false).unwrap_or(weight) }
                        else { weight }
                    } else if self.glyph_id(weight, c) != 0 { weight } else { self.elsewhere(c, false).unwrap_or(weight) };
                    if cur_face != Some(face) {
                        if let Some(cf) = cur_face { parts.push((start, i, cf)); }
                        cur_face = Some(face);
                        start = i;
                    }
                }
                if let Some(cf) = cur_face { parts.push((start, slice.len(), cf)); }
                if rtl { parts.reverse(); }
                for (a, b, face) in parts {
                    self.shape_run(&slice[a..b], face, rtl, italic, size, q, &mut out, &mut x);
                }
            }
        }
        (out, x)
    }
}

#[cfg(test)] mod tests {
    /// A terminal asks for every letter of every frame: a font of the system is opened once for each letter, not each time.
    #[test] fn asks_a_font_once() {
        let mut f = super::Fonts::new(); let Some(name) = f.db().faces().find(|x| x.monospaced && x.style == fontdb::Style::Normal).and_then(|x| x.families.first()).map(|n| n.0.clone()) else { return };
        f.set_terminal_font(&name); if f.mono[0].0 < 5 { return; } let ask = |f: &mut super::Fonts| ['a', 'W', '0', '~'].map(|c| f.terminal(c, false, false, 14.0).map(|g| (g.w, g.h, g.data.len())));
        let first = ask(&mut f); assert!(first.iter().all(Option::is_some), "{name}"); f.db = None; // no way to its file any more
        assert_eq!(ask(&mut f), first);
    }
    #[test] fn rtl_bidi_and_script_detection() {
        assert!(super::is_rtl_char('ت') && super::is_rtl_char('س') && !super::is_rtl_char('a'));
        assert_eq!(super::run_script("تست."), swash::text::Script::Arabic);
        // Pure Arabic sentence with trailing punctuation is a single RTL run (swash cluster reversal puts '.' on visual left).
        let s = "تست.";
        let bidi = unicode_bidi::BidiInfo::new(s, None);
        let (levels, runs) = bidi.visual_runs(&bidi.paragraphs[0], bidi.paragraphs[0].range.clone());
        assert_eq!(runs.len(), 1);
        assert!(levels[runs[0].start].is_rtl());
        // Arabic with embedded LTR digits reorders into visual left-to-right runs: " عالم", "123", "مرحبا ".
        let m = "مرحبا 123 عالم";
        let bidi = unicode_bidi::BidiInfo::new(m, None);
        let (levels, runs) = bidi.visual_runs(&bidi.paragraphs[0], bidi.paragraphs[0].range.clone());
        assert_eq!(runs.len(), 3);
        assert_eq!(&m[runs[0].clone()], " عالم");
        assert!(levels[runs[0].start].is_rtl());
        assert_eq!(&m[runs[1].clone()], "123");
        assert!(!levels[runs[1].start].is_rtl());
        assert_eq!(&m[runs[2].clone()], "مرحبا ");
        assert!(levels[runs[2].start].is_rtl());
    }
}
