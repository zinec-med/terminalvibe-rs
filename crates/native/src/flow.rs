//! Text that is laid out once and painted often: what a chat's messages are made of.
use crate::chips;
use crate::font::{Fonts, ITALIC, MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::md::{self, Block, Line, Span, Style, Tone};
use crate::paint::{Canvas, Rect};
use crate::pics::Pic;
use crate::theme::{mix, Rgb, Theme};
use std::collections::HashMap;
use std::rc::Rc;

/// What a click does.
#[derive(Clone, PartialEq, Debug)]
pub enum Do { Fold(String), Link(Rc<str>), Copy(Rc<str>), Run(Rc<str>), Pic(Rc<str>), Fork(usize, usize), Reply(Rc<str>, String), Diff(String), Undo(String), Older, Sub(usize, usize), Skill(String), Thread(String), Act(&'static str, String) }
pub enum Op {
    /// `whole`: how long the text is that stands here cut short; 0 when it is all there.
    Text { x: f32, base: i32, t: Box<str>, weight: usize, size: f32, c: Rgb, at: u32, whole: u32 },
    Mono { x: f32, base: i32, t: Box<str>, size: f32, c: Rgb, italic: bool, bold: bool, at: u32 },
    Fill(Rect, Rgb), Round(Rect, f32, Rgb), Frame(Rect, f32, Rgb), Dash(Rect, f32, Rgb), Icon(f32, f32, u32, f32, Rgb), Logo(i32, i32, i32, String, Rgb), /** A site's icon; the one named last until it is known. */ Site(i32, i32, i32, String, Rgb, (&'static str, Rgb)), Pic(Rect, f32, bool, Rc<str>), Spin(f32, f32, f32, Rgb), Path(Vec<(f32, f32)>, f32, Rgb), Shine { x: f32, base: i32, t: Box<str>, weight: usize, size: f32 },
    /// While the mouse is in the place: the first; else the second.
    Over(Rect, Vec<Op>, Vec<Op>),
    /// A part of a chip without words: marked with the text from one place to another.
    Sel(Rect, u32, u32),
    /// Seen while the mouse is in any of the places: the line under a link that goes over several lines.
    Links(Vec<Rect>, Vec<Op>),
    /// A thing with its own scrolling.
    Box(Box<Inner>),
    /// A part that the browser engine draws.
    Live(Rect, u64),
    /// A picture that the user moves and zooms in its place: how large it is there by itself.
    Fig { r: Rect, w: i32, h: i32, src: Rc<str>, key: String },
}
/// `fade`: 0 for none, else the edges with more beyond fade into this colour. `end`: starts at its end, and stays there.
pub struct Inner { pub fade: bool, pub end: bool, pub key: String, pub r: Rect, pub wide: i32, pub part: Part, /** Its words, in the text of what it is in: they are marked and found there. */ pub text: (usize, usize) }
pub const NONE: u32 = u32::MAX;
/// The widest that a link or a chip gets.
pub const CHIP: f32 = 280.0;
#[derive(Default)] pub struct Part { pub h: i32, pub ops: Vec<Op>, pub hits: Vec<(Rect, Do)>, pub tips: Vec<(Rect, String)>, pub text: String, pub moves: bool, pub said: Vec<Said>, pub live: Vec<(Rect, u64)>, /** Somebody wrote it: it has a mark at the left. */ pub asks: bool, /** Where that is in it. */ pub asked: (i32, i32), pub at: i64 }
/// A message in a part: which of its operations and what of its text. `mine`: the user wrote it.
#[derive(Clone, Copy)] pub struct Said { pub ops: (usize, usize), pub text: (usize, usize), pub mine: bool }
/// Words to be seen: `ink`: what they are written with then.
#[derive(Clone, Copy)] pub struct Mark { pub from: usize, pub to: usize, pub c: Rgb, pub ink: Option<Rgb> }
/// Pictures by their address: none yet, or it can't be shown.
impl Shown {
    /// How large a picture's file is, in words. Looked up away from here: nothing the first time.
    fn weight(&mut self, path: &str) -> Option<String> {
        let n = match self.heavy.get(path) { Some(n) => (*n)?, None => { self.heavy.insert(path.into(), None); self.want.push(format!("\u{2}{path}").into()); return None; } };
        Some(if n < 1024 { format!("{n}B") } else if n < 1 << 20 { format!("{}KB", (n as f64 / 1024.0).round()) } else { format!("{:.1}MB", n as f64 / 1048576.0) })
    }
}
#[derive(Default)] pub struct Shown { /** A picture's file, and the copy that the message carries. */ pub same: HashMap<Rc<str>, Rc<str>>, pub heavy: HashMap<Rc<str>, Option<u64>>, pub small: std::cell::RefCell<HashMap<(Rc<str>, i32, i32, bool), Rc<Pic>>>, pub all: HashMap<Rc<str>, Option<Pic>>, pub want: Vec<Rc<str>>, pub sizes: HashMap<Rc<str>, (f32, f32, f32)>, pub live: HashMap<u64, Live>, pub no_live: bool, /** There is no terminal at hand to run code in. */ pub no_run: bool, pub views: HashMap<String, (f32, f32, f32)> }
/// `w`, `h`: in points; less than nothing: it can't be drawn, and shows as text.
pub struct Live { pub kind: Kind, pub src: Rc<str>, pub w: i32, pub h: Option<f32> }
#[derive(Clone, Copy, PartialEq)] pub enum Kind { Ui, Html, Big }
impl Kind { pub fn name(self) -> &'static str { match self { Kind::Ui => "openui", Kind::Html => "html", Kind::Big => "expand" } } }
/// What painting needs to know about now.
pub struct Now<'a> { pub mouse: Option<(i32, i32)>, pub sel: Option<(usize, usize)>, pub slid: &'a HashMap<String, (i32, i32)>, pub time: f32, pub sel_c: Rgb, pub marks: &'a [Mark], pub pics: &'a Shown, pub logos: &'a mut crate::logos::Logos, pub t: &'a Theme, pub k: f32, pub seen: Vec<(u64, Rect, Rect)> }

/// What a part of a line says: an address that is its own label says it in a few words.
pub fn says(s: &Span) -> std::borrow::Cow<'_, str> { match &s.style.link { Some(l) if **l == *s.text && chips::is_web(l) => chips::name(l).into(), _ => s.text.as_str().into() } }
pub fn success(t: &Theme) -> Rgb { if crate::theme::dark(t.bg) { 0x4fc6a0 } else { 0x168060 } }
pub fn warning(t: &Theme) -> Rgb { if crate::theme::dark(t.bg) { 0xe5b54a } else { 0x9a6a00 } }
pub fn folder(dark: bool) -> Rgb { if dark { 0xdcb67a } else { 0xb88428 } }
/// A file's icon, and its colour.
pub fn file_icon(p: &str, dark: bool) -> (&'static str, Rgb) {
    let p = p.split('#').next().unwrap(); let p = { let q = p.trim_end_matches(|c: char| c.is_ascii_digit() || c == ':'); if q.len() < p.len() && p[q.len()..].starts_with(':') { q } else { p } };
    let c = |a: Rgb, b: Rgb| if dark { a } else { b };
    if p.ends_with(['/', '\\']) { return ("folder", c(0xdcb67a, 0xb88428)); }
    let base = p.rsplit(['/', '\\']).next().unwrap_or("").to_lowercase(); let ext = base.rsplit_once('.').map_or("", |e| e.1);
    let ext = if ext.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') { ext } else { "" };
    let (yellow, blue, cyan, orange, green, teal, red, purple, grey) = (c(0xe5c04b, 0xb58900), c(0x5ca8e6, 0x2574b8), c(0x56c8e0, 0x128ca6), c(0xe3824c, 0xc95b22), c(0x69c183, 0x2e8b52), c(0x5bc0a8, 0x1d8a72), c(0xe06c75, 0xc43b47), c(0xa882dd, 0x7a4eb8), c(0x80929a, 0x64747d));
    let named = |n: &str| base == n || base.strip_prefix(n).is_some_and(|r| r.starts_with('.')); let env = named(".env");
    let kind = if env { "file-env" } else { match ext {
        "js" | "mjs" | "cjs" => "file-js", "jsx" => "file-jsx", "ts" | "mts" | "cts" => "file-ts", "tsx" => "file-tsx", "html" | "htm" => "file-html", "xml" => "file-xml", "css" | "scss" | "sass" | "less" => "file-css", "md" | "mdx" | "rst" => "file-md", "json" | "jsonc" | "json5" => "file-json",
        "yml" | "yaml" => "file-yml", "env" | "ini" | "toml" | "conf" | "cfg" => "file-env", "py" => "file-py", "rs" => "file-rs", "go" => "file-go", "c" | "h" => "file-c", "cpp" | "cc" | "hpp" => "file-cpp", "cs" => "file-cs", "java" | "kt" | "kts" | "scala" => "file-java", "rb" => "file-rb", "php" => "file-php",
        "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "cmd" => "file-sh", "vue" => "file-vue", "svelte" => "file-svelte", "csv" | "tsv" => "file-csv", "sql" | "db" | "sqlite" | "sqlite3" | "parquet" => "file-sql", "svg" => "file-svg", "pdf" => "file-pdf", "txt" | "log" => "file-txt",
        "xlsx" | "xls" | "xlsm" | "xlsb" | "ods" | "numbers" => "file-xls", "docx" | "doc" | "docm" | "odt" | "rtf" | "pages" => "file-doc", "ppt" | "pptx" | "pptm" | "odp" | "key" => "file-ppt", "mp3" | "wav" | "ogg" | "oga" | "opus" | "flac" | "m4a" | "aac" => "file-audio", "mp4" | "m4v" | "mov" | "webm" | "mkv" | "avi" | "ogv" => "file-video",
        "png" => "file-png", "jpg" | "jpeg" => "file-jpg", "gif" | "webp" | "bmp" | "avif" | "ico" => "file-image", "zip" | "gz" | "tar" | "tgz" | "rar" | "7z" | "xz" | "bz2" => "file-archive", "" => "file", _ => "file-code",
    } };
    let ink = match ext {
        "js" | "mjs" | "cjs" | "json" | "jsonc" | "json5" | "svg" => yellow, "ts" | "mts" | "cts" | "css" | "scss" | "sass" | "less" | "py" | "c" | "h" | "cpp" | "cc" | "hpp" | "cs" | "md" | "mdx" | "txt" | "rst" | "log" => blue, "jsx" | "tsx" | "go" => cyan,
        "html" | "htm" | "xml" | "rs" | "gitignore" | "gitattributes" | "gitmodules" | "gitkeep" | "zip" | "gz" | "tar" | "tgz" | "rar" | "7z" | "xz" | "bz2" => orange, "vue" | "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "cmd" | "sql" | "db" | "sqlite" | "sqlite3" | "parquet" => green,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "avif" | "heic" => teal, "java" | "kt" | "kts" | "scala" | "rb" | "pdf" | "svelte" => red,
        "php" | "yml" | "yaml" | "toml" | "ini" | "env" | "conf" | "lock" | "cfg" | "npmrc" | "nvmrc" | "eslintrc" | "prettierrc" | "babelrc" | "editorconfig" | "dockerignore" | "mp3" | "wav" | "ogg" | "flac" | "m4a" | "aac" | "mp4" | "mov" | "webm" | "mkv" | "avi" | "ogv" | "m4v" => purple,
        "doc" | "docx" | "docm" | "odt" | "rtf" | "pages" => c(0x4b8fe8, 0x1f5fb8), "ppt" | "pptx" | "pptm" | "odp" | "key" => c(0xe26d47, 0xc44720), "xls" | "xlsx" | "xlsm" | "xlsb" | "ods" | "numbers" => c(0x3fb96c, 0x1d7a42), "csv" | "tsv" => c(0x8fd18b, 0x469b57),
        _ if env || base == "lock" || base.ends_with(".lock") || base.ends_with("-lock") => purple, _ if named("dockerfile") || named("license") => blue, _ if base == "makefile" => green, _ => grey,
    };
    (kind, ink)
}
pub fn tone(t: &Theme, o: Tone, base: Rgb) -> (Rgb, bool) {
    let p = &t.palette;
    match o { Tone::Plain => (base, false), Tone::Key => (p[6], false), Tone::Str => (p[2], false), Tone::Num | Tone::Type => (p[3], false), Tone::Var => (p[5], false), Tone::Name => (p[4], false), Tone::Op => (p[1], false), Tone::Punct | Tone::Here => (t.muted, false), Tone::Note => (t.dim, true) }
}

pub struct Lay<'a> { pub f: &'a mut Fonts, pub t: &'a Theme, pub k: f32, pub p: Part, pub y: f32, pub pics: &'a mut Shown, spots: Vec<(Vec<Rect>, Vec<Op>)> }
/// The filled triangle of a chat that goes on.
pub const PLAY: u32 = 0xfffff0;
struct Run { link: usize, x: f32, w: f32, t: String, whole: Option<String>, st: Style, lead: f32, pic: Option<(Rc<str>, f32, f32, f32)>, /** A link that ends with these words, if they end here. */ shuts: bool, /** Whether a code's box begins and ends here: one that goes on in the next line is cut. */ ends: (bool, bool) }
/// Whether a line may end between two letters, as browsers do it: after a space, a hyphen or a question mark, before a bracket that opens after a sign, and between the letters of scripts that write no spaces.
fn breaks(before: char, a: char, b: char) -> bool {
    let whole = |c: char| matches!(c as u32, 0x2e80..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff | 0xff66..=0xff9d | 0x1f300..=0x1faff | 0x20000..=0x3ffff);
    let shuts = matches!(b, '!' | ',' | '.' | '/' | ':' | ';' | '?' | ']' | '}' | ')' | ' ' | '\n' | '…' | '\u{3001}' | '\u{3002}' | '」' | '』' | '）' | '！' | '，' | '：' | '；' | '？' | '》' | '】');
    match a { ' ' | '\n' => true, _ if shuts => false, '-' => before != ' ' && before != '-', '–' => true, '?' => !matches!(b, '"' | '\''), '!' | '"' | '#' | '%' | '&' | ')' | '*' | '+' | ',' | '.' | ':' | ';' | '=' | '>' | '\\' | ']' | '|' | '}' | '~' => matches!(b, '(' | '<' | '[' | '{'),
        '「' | '『' | '（' | '《' | '【' => false, '，' | '。' | '、' | '！' | '？' | '）' | '」' | '』' | '：' | '；' => true, _ => whole(a) && !matches!(b, '"' | '\'' | '’' | '”') || whole(b) && !matches!(a, '(' | '[' | '{' | '“' | '‘' | '"' | '\'') }
}
/// A text's parts between which a line may end.
fn words(t: &str) -> Vec<&str> {
    let mut out = vec![]; let (mut from, mut before, mut a) = (0, ' ', None); for (i, c) in t.char_indices() { if let Some(a) = a { if breaks(before, a, c) { out.push(&t[from..i]); from = i; } before = a; } a = Some(c); }
    out.push(&t[from..]); out
}
fn weight(s: &Style, l: Look) -> usize { (if s.bold { SEMIBOLD } else { l.weight }) | if s.italic { ITALIC } else { 0 } }
/// A link's icon and colour: those it was given, else by where it goes.
fn chip(given: Option<&(String, Rgb)>, to: &str, t: &Theme) -> chips::Chip { let c = chips::link(to, t); match given { Some((i, _)) if i == "image" => chips::file(&serde_json::json!({ "image": true }), t), Some((i, _)) if i == "folder" => chips::Chip { icon: "folder", c: folder(crate::theme::dark(t.bg)), ..c }, _ => c } }
/// How a paragraph looks.
#[derive(Clone, Copy)] pub struct Look { pub size: f32, pub lh: f32, pub weight: usize, pub c: Rgb, pub sent: bool }
impl<'a> Lay<'a> {
    pub fn new(f: &'a mut Fonts, t: &'a Theme, k: f32, pics: &'a mut Shown) -> Lay<'a> { Lay { f, t, k, p: Part::default(), y: 0.0, pics, spots: vec![] } }
    pub fn z(&self, v: f32) -> i32 { (v * self.k).round() as i32 }
    pub fn done(mut self) -> Part {
        #[cfg(debug_assertions)] if std::env::var_os("TV_CENTRE").is_some() { for o in &self.p.ops { if let Op::Icon(x, y, code, size, _) = o { if let Some((r, d)) = self.p.hits.iter().filter(|h| h.0.has(*x as i32, *y as i32)).min_by_key(|h| h.0.w * h.0.h) {
            let (dx, dy) = (x - r.x as f32 - r.w as f32 / 2.0, y - r.y as f32 - r.h as f32 / 2.0); let square = (r.w as f32) < 1.5 * r.h as f32; if (r.h as f32) < 64.0 * self.k && (dy.abs() > 0.51 || square && dx.abs() > 0.51) { eprintln!("[centre] flow U+{code:x} {size:.1} in {}x{} off {} {dy:+.2} {:.60}", r.w, r.h, if square { format!("{dx:+.2}") } else { "-".into() }, format!("{d:?}")); }
        } } } }
        self.p.h = self.y.ceil() as i32; self.p
    }
    pub fn width(&mut self, t: &str, weight: usize, size: f32) -> f32 { self.f.line(t, weight, size).1 }
    /// Where the letters stand in a line of a height.
    pub fn base(&self, y: f32, lh: f32, size: f32, mono: bool) -> i32 { let s = size * self.k; let (a, d) = if mono { ((0.955 * s).round(), (0.245 * s).round()) } else { ((0.92 * s).round(), (0.22 * s).round()) }; (y + (lh * self.k - a - d) / 2.0 + a).round() as i32 }
    /// Text to be selected and copied goes with the rest that is.
    fn note(&mut self, t: &str) -> u32 { let at = self.p.text.len() as u32; self.p.text += t; at }
    pub fn br(&mut self) { if !self.p.text.is_empty() && !self.p.text.ends_with('\n') { self.p.text.push('\n'); } }
    pub fn say(&mut self, x: f32, base: i32, t: &str, weight: usize, size: f32, c: Rgb) -> f32 { let s = size * self.k; let w = self.width(t, weight, s); self.p.ops.push(Op::Text { x, base, t: t.into(), weight, size: s, c, at: NONE, whole: 0 }); w }
    /// One line that has to fit: cut with an ellipsis. Its width.
    pub fn fit(&mut self, x: f32, base: i32, w: f32, t: &str, weight: usize, size: f32, c: Rgb) -> f32 { let s = size * self.k; let t = cut(self.f, t, weight, s, w); self.say(x, base, &t, weight, size, c) }
    pub fn mono(&mut self, x: f32, base: i32, w: f32, t: &str, size: f32, c: Rgb) -> f32 {
        let step = 0.6 * size * self.k; let n = t.chars().count(); let room = (w / step).max(0.0) as usize;
        let t: String = if n > room { t.chars().take(room.saturating_sub(1)).chain(['…']).collect() } else { t.into() };
        let n = t.chars().count() as f32; self.p.ops.push(Op::Mono { x, base, t: t.into(), size: size * self.k, c, italic: false, bold: false, at: NONE }); n * step
    }
    pub fn icon(&mut self, x: f32, cy: f32, name: &str, size: f32, c: Rgb) { let s = size * self.k; self.p.ops.push(Op::Icon(x + s / 2.0, cy, icon(name), s, c)); }

    /// Styled text onto lines of a width, from where the pen is.
    pub fn rich(&mut self, spans: &[Span], x0: f32, w: f32, l: Look) {
        // A link looks like one, also when its words were written as code.
        let own: Vec<Span>; let spans = if spans.iter().any(|s| s.style.link.is_some() && s.style.code) { own = spans.iter().cloned().map(|mut s| { s.style.code &= s.style.link.is_none(); s }).collect(); &own[..] } else { spans };
        let (k, size) = (self.k, l.size * self.k); let mut x = 0f32; let mut runs: Vec<Run> = vec![];
        for (nth, s) in spans.iter().enumerate() {
            // A formula: one picture among the words; until it is there, as it was written.
            let shuts = s.style.link.is_some() && spans.get(nth + 1).is_none_or(|n| n.style.link != s.style.link || n.style.chip.is_some()); let mut flat; let mut s = s; if s.style.math {
                match self.drawn("line", &s.text, l.size, l.c) { Ok(Some((key, pw, ph, b))) => { let n = (pw - 2.0) * k; if x > 0.0 && x + n > w { self.wrapped(&mut runs, x0, l); x = 0.0; } runs.push(Run { link: 0, x, w: n, t: s.text.clone(), whole: None, st: s.style.clone(), lead: 0.0, pic: Some((key, pw * k, ph * k, b * k)), shuts, ends: (true, true) }); x += n; continue; } Err(()) => { flat = s.clone(); flat.text = md::math(&s.text); s = &flat; } _ => {} }
            }
            let mono = s.style.code || s.style.math; let sz = if s.style.small { size * 0.85 } else if s.style.code { size - k } else { size };
            let weight = if s.style.bold { SEMIBOLD } else { l.weight } | if s.style.italic { ITALIC } else { 0 };
            let step = 0.6 * sz; let pad = if s.style.code { 5.0 * k } else { 0.0 }; let close = if shuts { chips::PAD * k } else { pad };
            // The icon of a link or a chip stays with its first word.
            let goes_on = s.style.chip.is_none() && s.style.link.is_some() && nth > 0 && spans[nth - 1].style.link == s.style.link && spans[nth - 1].style.chip.is_none();
            let lead = if s.style.chip.is_some() || s.style.link.is_some() && !goes_on { chips::LEAD * k } else { 0.0 };
            if s.style.link.is_some() && !(goes_on && !self.spots.is_empty()) { self.spots.push(Default::default()); } let link = if s.style.link.is_some() { self.spots.len() } else { 0 };
            let mut first = true;
            // A chip, or an address: never wider than this, however long it is.
            let glued = s.style.chip.is_some() || lead > 0.0 && !s.text.is_empty() && !s.text.contains(char::is_whitespace) && spans.get(nth + 1).is_none_or(|n| n.style.link != s.style.link);
            let short = if glued { let t = cut(self.f, &says(s), weight, sz, (CHIP * k).min(w - lead - close)); if t.len() != s.text.len() || *t != s.text { Some(t) } else { None } } else { None };
            let heavy = if s.style.chip.as_ref().is_some_and(|c| c.0 == "image") { s.style.link.as_deref().and_then(|p| self.pics.weight(p)) } else { None };
            if let Some(t) = short.or_else(|| heavy.as_ref().map(|_| s.text.clone())) {
                let n = self.f.line(&t, weight, sz).1; let more = heavy.as_ref().map_or(0.0, |t| 4.0 * k + self.f.line(t, weight, size * 0.85).1); let tail = more + close + self.tail(spans, nth, l, size); if x > 0.0 && x + lead + n + tail > w { self.wrapped(&mut runs, x0, l); x = 0.0; }
                runs.push(Run { link, x: x + lead, w: n, t, whole: Some(s.text.clone()), st: s.style.clone(), lead, pic: None, shuts, ends: (true, true) }); x += lead + n; if let Some(t) = heavy { runs.push(Run { link, x: x + 4.0 * k, w: more - 4.0 * k, t, whole: Some(String::new()), st: Style { small: true, chip: None, ..s.style.clone() }, lead: 0.0, pic: None, shuts, ends: (true, true) }); x += more; } x += close; continue;
            }
            let words: Vec<&str> = if glued { vec![&s.text] } else { words(&s.text) }; let last = words.len() - 1; let tail = self.tail(spans, nth, l, size);
            for (i, word) in words.into_iter().enumerate() {
                let (word, end) = match word.strip_suffix('\n') { Some(x) => (x, true), None => (word, false) };
                let bare = word.trim_end_matches(' ');
                let wide = |f: &mut Fonts, t: &str| if mono { t.chars().map(cells).sum::<usize>() as f32 * step } else { f.line(t, weight, sz).1 };
                let (n, full) = (wide(self.f, bare), wide(self.f, word)); let extra = if first { lead + pad } else { 0.0 };
                if x > 0.0 && x + extra + n + if i == last { close + tail } else { 0.0 } > w { self.wrapped(&mut runs, x0, l); x = 0.0; }
                if extra + n > w && w > 4.0 * size {
                    // Longer than a line: cut where the line ends.
                    let mut from = 0; let mut at = x + extra; let mut start = if first { Some(lead) } else { None };
                    let mut piece = String::new(); let mut px = at;
                    for (i, c) in word.char_indices() { let cw = wide(self.f, &word[i..i + c.len_utf8()]); if at + cw > w && i > from { runs.push(Run { link, x: px, w: at - px, t: std::mem::take(&mut piece), whole: None, st: s.style.clone(), lead: start.take().unwrap_or(0.0), pic: None, shuts, ends: (first && from == 0, false) }); self.wrapped(&mut runs, x0, l); at = 0.0; px = 0.0; from = i; } piece.push(c); at += cw; }
                    runs.push(Run { link, x: px, w: at - px, t: piece, whole: None, st: s.style.clone(), lead: start.unwrap_or(0.0), pic: None, shuts, ends: (first && from == 0, i == last) }); x = at;
                } else {
                    let same = !first && runs.last().is_some_and(|r| r.st == s.style);
                    if same { let r = runs.last_mut().unwrap(); r.t += word; r.w += full; r.ends.1 = i == last; x += full; }
                    else { runs.push(Run { link, x: x + extra, w: full, t: word.into(), whole: None, st: s.style.clone(), lead: if first { lead } else { 0.0 }, pic: None, shuts, ends: (first, i == last) }); x += extra + full; }
                }
                first = false;
                if end { self.wrapped(&mut runs, x0, l); self.br(); x = 0.0; }
            }
            x += close;
        }
        self.wrapped(&mut runs, x0, l); for (r, on) in std::mem::take(&mut self.spots) { self.p.ops.push(Op::Links(r, on)); }
    }
    /// How wide what follows is that can't go to the next line alone: a comma after a link.
    fn tail(&mut self, spans: &[Span], from: usize, l: Look, size: f32) -> f32 {
        let end = |t: &str| { let mut c = t.chars().rev(); let b = c.next(); (c.next().unwrap_or(' '), b.unwrap_or(' ')) }; let k = self.k; let mut was = end(&spans[from].text); let mut sum = 0.0;
        for (i, s) in spans.iter().enumerate().skip(from + 1) {
            if s.style.math || s.style.chip.is_some() { break; } let Some(c) = s.text.chars().next() else { continue }; if breaks(was.0, was.1, c) { break; }
            let l0 = words(&s.text); let t = l0[0].trim_end_matches([' ', '\n']); let sz = if s.style.small { size * 0.85 } else if s.style.code { size - k } else { size };
            sum += if s.style.code { t.chars().map(cells).sum::<usize>() as f32 * 0.6 * sz + 10.0 * k } else { self.f.line(t, if s.style.bold { SEMIBOLD } else { l.weight } | if s.style.italic { ITALIC } else { 0 }, sz).1 };
            if s.style.link.is_some() && spans[i - 1].style.link != s.style.link { sum += chips::LEAD * k; } if l0.len() > 1 || t.len() < l0[0].len() { break; } was = end(&s.text);
        }
        sum
    }
    fn wrapped(&mut self, runs: &mut Vec<Run>, x0: f32, l: Look) {
        let k = self.k; let lh = l.lh * k; let on = self.base(0.0, l.lh, l.size, false) as f32;
        // A formula higher than the line makes room for itself.
        let (mut up, mut down) = (0f32, 0f32); for r in runs.iter() { if let Some(p) = &r.pic { up = up.max(p.3 - on); down = down.max(p.2 - p.3 - (lh - on)); } } self.y += up.round(); let y = self.y;
        let runs: Vec<Run> = std::mem::take(runs);
        // What a link stands on, in its colour: one for each line it is on, whatever its words look like. The mouse draws a line around it.
        let under = if l.sent { mix(self.t.bg, self.t.fg, 0.09) } else { self.t.bg };
        let mut pills: Vec<(usize, usize, Rect)> = vec![]; let mut i = 0; while i < runs.len() {
            let from_run = i; let a = &runs[i]; let n = runs[i..].iter().take_while(|r| r.link == a.link).count(); let z = &runs[i + n - 1]; i += n; let Some(to) = a.st.link.as_deref().filter(|_| a.link > 0) else { continue };
            let c = chip(a.st.chip.as_ref(), to, self.t).c; let from = if a.lead > 0.0 { a.x - a.lead } else { a.x - 3.0 * k }; let end = if z.shuts && z.ends.1 { z.x + z.w + chips::PAD * k } else { let t = z.t.trim_end_matches(' '); z.x + if t.len() < z.t.len() && z.pic.is_none() { self.f.line(t, weight(&z.st, l), if z.st.small { l.size * 0.85 * k } else { l.size * k }).1 } else { z.w } + 3.0 * k };
            let h = (l.size * 1.42 * k).min(lh - k).round(); let left = (x0 + from).round() as i32; /* Its end is where what follows begins. */ let b = Rect::new(left, (y + (lh - h) / 2.0).round() as i32, (x0 + end).round() as i32 - left, h as i32); if b.w < self.z(6.0) { continue; } pills.push((from_run, i - 1, b));
            self.p.ops.push(Op::Round(b, 6.0 * k, chips::ground(c, under))); if let Some(s) = self.spots.get_mut(a.link - 1) { s.0.push(b); s.1.push(Op::Frame(b, 6.0 * k, mix(under, c, 0.6))); }
        }
        let mut told = (0, 0); for (i, r) in runs.into_iter().enumerate() {
            let x = x0 + r.x; let mono = r.st.code || r.st.math; let size = if r.st.small { l.size * 0.85 } else if r.st.code { l.size - 1.0 } else { l.size };
            let base = self.base(y, l.lh, l.size, false); let tail = r.whole.as_deref() == Some(""); let at = self.note(r.whole.as_ref().unwrap_or(&r.t)); let whole = r.whole.as_ref().map_or(0, |t| t.len() as u32);
            if let Some((key, w, h, b)) = r.pic { self.p.ops.push(Op::Pic(Rect::new(x.round() as i32, base - b.round() as i32, w.round() as i32, h.round() as i32), -1.0, false, key)); continue; }
            // A chip is marked with its icon and to its edges, not only its words.
            if let Some((a, z, b)) = pills.iter().find(|p| p.0 <= i && i <= p.1) {
                let (n, all) = (self.p.text.len() as u32, whole > 0); if !tail { told = (at, n); } let (f, e) = told; let one = |p: u32| (p, p + 1); let (first, last) = if all || tail { (told, told) } else { (one(f), one(e.max(f + 1) - 1)) };
                let px = l.size * k; let (l, m, w) = (b.x, x.round() as i32, (x + r.w).floor() as i32); let end = b.x + b.w; let mut put = |x: i32, to: i32, p: (u32, u32)| if to > x { self.p.ops.push(Op::Sel(Rect::new(x, base - (px * 1.15) as i32, to - x, (px * 1.55) as i32), p.0, p.1)); };
                if tail { put(m - (4.0 * k).ceil() as i32, if i == *z { end } else { w }, told); } else { if i == *a { put(l, m, first); } if i == *z { put(w, end, last); } }
            }
            let at = if tail { NONE } else { at };
            let of = r.st.link.as_deref().map(|to| chip(r.st.chip.as_ref(), to, self.t)); let web = r.st.link.as_deref().is_some_and(chips::is_web);
            let c = if let Some(o) = &of { chips::ink(o.c, self.t) } else if r.st.strike { self.t.muted } else { l.c };
            if r.st.code {
                let (from, to) = (x - if r.ends.0 { 5.0 * k } else { 0.0 }, x + r.w + if r.ends.1 { 5.0 * k } else { 0.0 }); let c = mix(self.t.bg, self.t.fg, if l.sent { 0.17 } else { 0.09 });
                let b = Rect::new(from.round() as i32, (y + (lh - 16.0 * k) / 2.0).floor() as i32, (to - from).round() as i32, self.z(16.0)); let half = b.w / 2;
                if r.ends != (false, false) { self.p.ops.push(Op::Round(b, 6.0 * k, c)); } if !r.ends.0 { self.p.ops.push(Op::Fill(Rect { w: half + 1, ..b }, c)); } if !r.ends.1 { self.p.ops.push(Op::Fill(Rect { x: b.x + half, w: b.w - half, ..b }, c)); }
            }
            if r.st.mark { let b = Rect::new(x.round() as i32, y as i32 + self.z(2.0), r.w.round() as i32, lh as i32 - self.z(4.0)); let c = mix(self.t.bg, warning(self.t), 0.3); self.p.ops.push(Op::Round(b, 4.0 * k, c)); }
            if let Some(o) = of.filter(|_| r.lead > 0.0) {
                let (ic, col, ix) = (o.icon, o.c, x - r.lead + chips::PAD * k);
                if let Some(s) = r.st.link.as_deref().filter(|_| o.site).and_then(crate::sources::site) { let n = self.z(chips::ICON); self.p.ops.push(Op::Site(ix.round() as i32, (y + (lh - n as f32) / 2.0).round() as i32, n, s, self.t.fg, (ic, col))); }
                else if let Some(src) = r.st.link.as_deref().filter(|_| ic == "image").map(|p| self.pics.same.get(p).map_or(p, |s| s).to_owned()).filter(|p| matches!(self.pics.all.get(p.as_str()), Some(Some(_)))) { let n = self.z(chips::ICON); self.p.ops.push(Op::Pic(Rect::new(ix.round() as i32, (y + (lh - n as f32) / 2.0).round() as i32, n, n), 4.0 * k, true, src.into())); }
                else { self.icon(ix, y + lh / 2.0, ic, chips::ICON, col); }
            }
            let line = |on: &mut Vec<Op>, dy: f32, c: Rgb| on.push(Op::Fill(Rect::new(x.round() as i32, base + (dy * k).round() as i32, r.w.round() as i32, (k.round() as i32).max(1)), c));
            if mono { self.p.ops.push(Op::Mono { x, base, t: r.t.as_str().into(), size: size * k, c, italic: r.st.math || r.st.italic, bold: r.st.bold, at }); }
            else { let weight = weight(&r.st, l); self.p.ops.push(Op::Text { x, base, t: r.t.as_str().into(), weight, size: size * k, c, at, whole }); }
            if r.st.strike { line(&mut self.p.ops, -l.size * 0.3, c); } if r.st.under { line(&mut self.p.ops, 2.0, c); }
            if let Some(to) = &r.st.link {
                let zone = Rect::new((x - r.lead) as i32, y as i32, (r.w + r.lead + if r.shuts && r.ends.1 { chips::PAD * k } else { 0.0 }) as i32 + 1, lh as i32);
                if let Some(p) = to.strip_prefix("skill:") { self.p.hits.push((zone, Do::Skill(p.into()))); } else if let Some(p) = to.strip_prefix("thread:") { self.p.hits.push((zone, Do::Thread(p.into()))); }
                else { self.p.hits.push((zone, Do::Link(to.clone()))); let tip = if web || r.st.chip.is_some() { to.strip_prefix("cite:").unwrap_or(to).to_owned() } else { to.rsplit(['/', '\\']).find(|s| !s.is_empty()).unwrap_or(to).to_owned() }; self.p.tips.push((zone, tip)); }
            }
        }
        self.y += lh + down.round();
    }
    /// Lines in the fixed-width font, each part in its colour; what is wider scrolls, or goes on below when it wraps.
    pub fn lines(&mut self, l: &[(String, Tone)], x: f32, w: f32, size: f32, lh: f32, c: Rgb, wrap: bool) -> f32 {
        let step = 0.6 * size * self.k; let room = if wrap { ((w / step) as usize).max(4) } else { usize::MAX }; let (mut col, mut most) = (0usize, 0usize); let sz = size * self.k;
        for (t, o) in l { for (i, line) in t.split('\n').enumerate() {
            if i > 0 { self.p.text.push('\n'); self.y += lh * self.k; col = 0; }
            let (c, italic) = tone(self.t, *o, c); let mut s = String::new(); let mut from = col;
            let put = |me: &mut Lay, s: &mut String, from: usize| if !s.is_empty() { let at = me.note(s); let base = me.base(me.y, lh, size, true); me.p.ops.push(Op::Mono { x: x + from as f32 * step, base, t: std::mem::take(s).into(), size: sz, c, italic, bold: false, at }); };
            // Words stay whole where they can.
            for word in if wrap { line.split_inclusive(' ').collect::<Vec<_>>() } else { vec![line] } {
                let n: usize = word.trim_end().chars().map(cells).sum();
                if wrap && col > 0 && col + n > room && n < room { put(self, &mut s, from); self.y += lh * self.k; col = 0; from = 0; }
                for ch in word.chars() { let n = if ch == '\t' { 4 - col % 4 } else { cells(ch) }; if col + n > room { if ch == ' ' { s.push(ch); continue; } put(self, &mut s, from); self.y += lh * self.k; col = 0; from = 0; } if ch == '\t' { for _ in 0..n { s.push(' '); } } else { s.push(ch); } col += n; most = most.max(col); }
            }
            put(self, &mut s, from);
        } }
        self.y += lh * self.k; self.br(); most as f32 * step
    }
    /// A thing of its own with a height it may not pass: what is over that scrolls.
    pub fn boxed(&mut self, key: &str, x: f32, w: f32, most: Option<f32>, tall: bool, f: impl FnOnce(&mut Lay) -> f32) -> Rect {
        let y = self.y; let mut l = Lay { f: self.f, t: self.t, k: self.k, p: Part::default(), y: 0.0, pics: self.pics, spots: vec![] };
        let wide = f(&mut l).ceil() as i32; let mut part = l.done(); let most = most.map(|m| (m * self.k) as i32); let h = match most { Some(m) if tall => m, Some(m) => part.h.min(m), None => part.h };
        let r = Rect::new(x.round() as i32, y.round() as i32, w.round() as i32, h);
        if wide <= r.w && part.h <= h {
            // It fits: part of the rest.
            let (dx, dy, at) = (r.x, r.y, self.p.text.len() as u32); shift(&mut part, dx, dy, at); self.p.keep(&part.said); self.p.ops.append(&mut part.ops); self.p.hits.append(&mut part.hits); self.p.tips.append(&mut part.tips); self.p.live.append(&mut part.live); self.p.text += &part.text; self.p.moves |= part.moves;
        } else { self.p.moves |= part.moves; let from = self.p.text.len(); self.p.text += &std::mem::take(&mut part.text); let text = (from, self.p.text.len()); self.p.ops.push(Op::Box(Box::new(Inner { fade: false, end: false, key: key.into(), r, wide: wide.max(r.w), part, text }))); }
        self.y = y + h as f32; r
    }
    /// Put something laid out apart in, where the pen is.
    pub fn take(&mut self, mut p: Part, x: i32) { let (y, at) = (self.y.round() as i32, self.p.text.len() as u32); shift(&mut p, x, y, at); self.p.keep(&p.said); self.p.ops.append(&mut p.ops); self.p.hits.append(&mut p.hits); self.p.tips.append(&mut p.tips); self.p.live.append(&mut p.live); self.p.text += &p.text; self.p.moves |= p.moves; self.y += p.h as f32; }
    /// Drawn one way with the mouse over a place, another without.
    pub fn over(&mut self, zone: Rect, f: impl Fn(&mut Lay, bool)) { let y = self.y; let was = std::mem::take(&mut self.p.ops); f(self, true); let on = std::mem::take(&mut self.p.ops); self.y = y; f(self, false); let off = std::mem::replace(&mut self.p.ops, was); self.p.ops.push(Op::Over(zone, on, off)); }
    pub fn last_box(&mut self) -> Option<&mut Inner> { match self.p.ops.last_mut() { Some(Op::Box(b)) => Some(b), _ => None } }
    pub fn shine(&mut self, x: f32, base: i32, t: &str, weight: usize, size: f32) -> f32 { let s = size * self.k; let w = self.width(t, weight, s); self.p.ops.push(Op::Shine { x, base, t: t.into(), weight, size: s }); self.p.moves = true; w }
    fn space(&mut self, last: &mut Option<f32>, top: f32) { if let Some(b) = *last { self.y += b.max(top) * self.k; } }
    /// Markdown's blocks. `key`: what its scrolling and folding is known by.
    pub fn blocks(&mut self, b: &[Block], x: f32, w: f32, l: Look, key: &str, open: &dyn Fn(&str) -> bool) {
        let k = self.k; let mut last: Option<f32> = None; let count = b.len().wrapping_sub(1);
        let more = |b: &Block| match b { Block::Text(l) => l.iter().flatten().any(|s| s.style != md::Style::default() || s.text.contains("://")), _ => true }; let own = !key.contains('/'); let (first, end) = if own { (b.iter().position(more), b.iter().rposition(more)) } else { (None, None) };
        if own { if let Some(Block::Head(h, _)) = b.first() { self.y += if *h < 3 { 16.0 } else { 12.0 } * k; } }
        for (n, b) in b.iter().enumerate() {
            // In a message itself, the first and the last thing that is more than plain words have no room of their own on that side (a list keeps that of its lines).
            let bare = if matches!(b, Block::List(_)) { 3.0 } else { 0.0 }; let top = |v: f32| if first == Some(n) && !matches!(b, Block::Head(..)) { bare } else { v };
            self.br(); let key = format!("{key}/{n}"); let mut ui = false; // OpenUI keeps its room everywhere
            match b {
                Block::Text(lines) => { self.space(&mut last, top(0.0)); for s in lines { if s.is_empty() { self.y += l.lh * k; self.p.text.push('\n'); } else { self.rich(s, x, w, l); self.br(); } } last = Some(0.0); }
                Block::Head(h, s) => { let (size, top) = match h { 1 => (18.0, 16.0), 2 => (15.0, 16.0), _ => (l.size, 12.0) }; self.space(&mut last, top); self.rich(s, x, w, Look { size, lh: size * 1.35, weight: SEMIBOLD, ..l }); last = Some(8.0); }
                Block::Rule => { self.space(&mut last, top(8.0)); let r = Rect::new(x as i32, self.y.round() as i32, w as i32, self.z(1.0).max(1)); self.p.ops.push(Op::Fill(r, self.t.line)); self.y += k; last = Some(8.0); }
                Block::List(items) => {
                    // The room around its lines counts at the very start and end too.
                    if last.is_none() { self.y += 3.0 * k; } self.space(&mut last, top(8.0));
                    for (i, it) in items.iter().enumerate() {
                        if i > 0 { self.y += 3.0 * k; }
                        let left = x + (20.0 + 22.0 * it.depth as f32) * k; let cy = self.y + l.lh * k / 2.0;
                        match it.num {
                            Some(n) => { let t = format!("{n}."); let base = self.base(self.y, l.lh, l.size, false); let tw = self.width(&t, REGULAR, l.size * k); self.p.ops.push(Op::Text { x: left - tw - 3.4 * k, base, t: t.clone().into(), weight: REGULAR, size: l.size * k, c: self.t.muted, at: NONE, whole: 0 }); self.p.text += &format!("{}{t} ", "  ".repeat(it.depth)); }
                            None => { let d = (4.0 * k).round().max(3.0); let r = Rect::new((left - 13.0 * k - d / 2.0).round() as i32, (cy - d / 2.0 + 0.5 * k).round() as i32, d as i32, d as i32); self.p.ops.push(if it.depth == 0 { Op::Round(r, -1.0, self.t.muted) } else { Op::Frame(r, -1.0, self.t.muted) }); self.p.text += &format!("{}- ", "  ".repeat(it.depth)); }
                        }
                        self.rich(&it.text, left + 2.0 * k, w - (left + 2.0 * k - x), l); self.br();
                    }
                    if n == count { self.y += 3.0 * k; } last = Some(8.0);
                }
                Block::Quote(lines) => {
                    self.space(&mut last, top(8.0)); let y = self.y; self.y += 2.0 * k; let q = Look { c: mix(self.t.bg, l.c, 0.85), ..l };
                    for s in lines { if s.is_empty() { self.y += l.lh * k; } else { self.rich(s, x + 12.0 * k, w - 12.0 * k, q); } self.br(); }
                    self.y += 2.0 * k; self.p.ops.push(Op::Fill(Rect::new(x as i32, y as i32, self.z(2.0), (self.y - y) as i32), self.t.border)); last = Some(8.0);
                }
                Block::Math(m) => { self.space(&mut last, top(8.0)); let (c, size) = (l.c, l.size); if let Ok(Some((key, pw, ph, _))) = self.drawn("block", m, size, c) { let s = (w / (pw * k)).min(1.0); let (pw, ph) = (pw * k * s, ph * k * s); let at = self.note(m); let _ = at; self.p.ops.push(Op::Pic(Rect::new((x + (w - pw) / 2.0).round() as i32, self.y.round() as i32, pw.round() as i32, ph.round() as i32), -1.0, false, key)); self.y += ph.round(); last = Some(8.0); continue; } let t = crate::md::math(m); for s in t.lines() { let n = s.chars().count() as f32 * 0.6 * 14.0 * k; let base = self.base(self.y, 24.0, 14.0, true); let at = self.note(s); self.p.ops.push(Op::Mono { x: x + ((w - n) / 2.0).max(0.0), base, t: s.into(), size: 14.0 * k, c: l.c, italic: true, bold: false, at }); self.y += 24.0 * k; } last = Some(8.0); }
                Block::Code { tag, text, closed } => {
                    let name = tag.trim().to_lowercase(); if *closed && name == "openui-action" { self.answers(text, x, w); last = Some(8.0); continue; } ui = *closed && matches!(&*name, "openui" | "openui-lang"); self.space(&mut last, if ui { 12.0 } else { top(8.0) });
                    if ui && self.live(Kind::Ui, text, x, w) {} else if *closed && name == "mermaid" && !text.trim().is_empty() { self.figure("mermaid", tag, text, x, w, &key, open); } else if matches!(&*name, "svg" | "xml" | "html" | "") && text.len() <= 200_000 && is_svg(text) { self.figure("svg", tag, text, x, w, &key, open); } else { self.code(tag, text, x, w, &key); } last = Some(if ui { 12.0 } else { 8.0 });
                }
                Block::Html(t, plain) => { if l.sent || !{ self.space(&mut last, top(8.0)); self.live(Kind::Html, t, x, w) } { self.blocks(plain, x, w, l, &key, open); } last = Some(8.0); }
                Block::Table { align, rows, source } => { self.space(&mut last, top(8.0)); self.table(align, rows, source, x, w, l, &key); last = Some(8.0); }
                Block::Image { src, .. } => { self.space(&mut last, top(8.0)); self.image(&src.as_str().into(), x, w, 240.0); last = Some(8.0); }
                Block::More { title, open: was, inner } => {
                    self.space(&mut last, top(8.0)); let on = open(&key) != *was; let r = Rect::new(x as i32, self.y as i32, w as i32, self.z(32.0));
                    self.icon(x + 2.0 * k, self.y + 16.0 * k, if on { "caret-down" } else { "caret-right" }, 12.0, self.t.muted); self.y += 6.0 * k; self.rich(title, x + 22.0 * k, w - 22.0 * k, Look { weight: MEDIUM, ..l }); self.y = self.y.max((r.y + r.h) as f32); self.p.hits.push((r, Do::Fold(key.clone())));
                    if on { self.y += 4.0 * k; self.blocks(inner, x + 22.0 * k, w - 22.0 * k, l, &key, open); self.y += 6.0 * k; } last = Some(8.0);
                }
            }
            if end == Some(n) && !ui { last = Some(bare); }
        }
        self.br();
    }
    /// A small button that shows while the mouse is over what it belongs to.
    pub fn tool(&mut self, zone: Rect, b: Rect, name: &str, size: f32, tip: &str, act: Do) {
        let k = self.k; let (cx, cy) = (b.x as f32 + b.w as f32 / 2.0, b.y as f32 + b.h as f32 / 2.0); let i = |c| Op::Icon(cx, cy, icon(name), size * k, c);
        self.p.ops.push(Op::Over(zone, vec![Op::Over(b, vec![Op::Round(b, 10.0 * k, self.t.hover), i(self.t.fg)], vec![i(self.t.muted)])], vec![])); self.p.hits.push((b, act)); self.p.tips.push((b, tip.into()));
    }
    pub fn code(&mut self, tag: &str, text: &str, x: f32, w: f32, key: &str) {
        let k = self.k; let y = self.y; let at = self.p.ops.len(); let label = tag.split([' ', '\t', '{']).next().unwrap_or("");
        self.y += 10.0 * k; if !label.is_empty() { let b = self.base(self.y, 16.0, 11.0, false); self.say(x + 12.0 * k, b, label, MEDIUM, 11.0, self.t.dim); self.y += 22.0 * k; }
        let c = self.t.fg; let tones = md::code(text, tag);
        self.boxed(key, x + 12.0 * k, w - 24.0 * k, None, false, |l| l.lines(&tones, 0.0, 0.0, 12.0, 20.8, c, false)); self.y += 10.0 * k;
        let r = Rect::new(x as i32, y as i32, w as i32, (self.y - y) as i32); self.p.ops.insert(at, Op::Round(r, 13.0 * k, mix(self.t.bg, self.t.fg, 0.05)));
        let b = Rect::new(r.x + r.w - self.z(30.0), r.y + self.z(6.0), self.z(24.0), self.z(24.0)); self.tool(r, b, "copy", 13.0, "Copy code", Do::Copy(text.into()));
        if matches!(label, "sh" | "bash" | "zsh" | "shell" | "console" | "shellsession" | "fish" | "powershell" | "ps1" | "pwsh" | "cmd" | "bat") && !text.trim().is_empty() && !self.pics.no_run { self.tool(r, Rect { x: b.x - self.z(28.0), ..b }, "play", 13.0, "Run in terminal", Do::Run(text.into())); }
    }
    /// How wide each column of a table would like to be, and has to be.
    fn columns(&mut self, n: usize, rows: &[Vec<Line>], size: f32) -> (Vec<f32>, Vec<f32>) {
        let k = self.k; let (mut most, mut least) = (vec![0f32; n], vec![0f32; n]);
        for (i, r) in rows.iter().enumerate() { for (c, s) in r.iter().enumerate() {
            let (mut all, mut one) = (0f32, 0f32);
            for p in s { let wt = if i == 0 || p.style.bold { SEMIBOLD } else { REGULAR }; let mut wide = |t: &str| if p.style.code && p.style.link.is_none() { t.chars().map(cells).sum::<usize>() as f32 * 0.6 * (size - 1.0) * k } else { self.f.line(t, wt, size * k).1 };
                let extra = if p.style.link.is_some() { (chips::LEAD + chips::PAD) * k } else if p.style.code { 10.0 * k } else { 0.0 }; let t = says(p); all += wide(&t) + extra; for word in t.split(' ') { one = one.max(wide(word) + extra); } }
            most[c] = most[c].max(all + 16.0 * k + 1.0); least[c] = least[c].max(one.min(260.0 * k) + 16.0 * k + 1.0);
        } }
        (most, least)
    }
    fn table(&mut self, align: &[u8], rows: &[Vec<Line>], source: &str, x: f32, w: f32, l: Look, key: &str) {
        let k = self.k; let n = align.len().max(rows[0].len()); let size = l.size - 0.5; let y0 = self.y; let (most, least) = self.columns(n, rows, size);
        let (sm, sl): (f32, f32) = (most.iter().sum(), least.iter().sum());
        let cols: Vec<f32> = if sm <= w { most.iter().map(|m| m * w / sm.max(1.0)).collect() } else if sl >= w { least.clone() } else { (0..n).map(|i| least[i] + (w - sl) * (most[i] - least[i]) / (sm - sl)).collect() };
        let total: f32 = cols.iter().sum(); let line = self.t.line;
        self.boxed(key, x, w, None, false, |me| {
            for (i, r) in rows.iter().enumerate() {
                let y = me.y; let mut end = y; let mut cx = 0f32;
                for (c, s) in r.iter().enumerate() {
                    me.y = y + 8.0 * k; let from = me.p.ops.len(); let hits = me.p.hits.len(); let room = cols[c] - 16.0 * k; let look = Look { size, lh: size * 1.6, weight: if i == 0 { SEMIBOLD } else { REGULAR }, ..l };
                    if s.is_empty() { me.y += size * 1.6 * k; } else { me.rich(s, cx, room, look); }
                    // Set to the middle or the right, line by line.
                    let a = align.get(c).copied().unwrap_or(0); if a > 0 { let ends: Vec<(i32, f32)> = me.p.ops[from..].iter().filter_map(|o| match o { Op::Text { x, base, t, weight, size, .. } => Some((*base, x + me.f.line(t.trim_end(), *weight, *size).1)), Op::Mono { x, base, t, size, .. } => Some((*base, x + t.trim_end().chars().count() as f32 * 0.6 * size)), _ => None }).collect();
                        let one = ends.iter().all(|e| e.0 == ends[0].0); let right = ends.iter().map(|e| e.1).fold(0.0, f32::max); let by = |base: i32| { let r = if one { right } else { ends.iter().filter(|e| e.0 == base).map(|e| e.1).fold(0.0, f32::max) }; let d = (cx + room - r).max(0.0); if a == 1 { d / 2.0 } else { d } };
                        let lead = by(ends.first().map_or(0, |e| e.0)); for o in &mut me.p.ops[from..] { let d = if let Op::Text { base, .. } | Op::Mono { base, .. } = o { by(*base) } else { lead }; slide(o, d, 0, 0); } for h in &mut me.p.hits[hits..] { h.0.x += lead as i32; } }
                    if c + 1 < r.len() { me.p.text.push('\t'); }
                    end = end.max(me.y); cx += cols[c];
                }
                me.y = end + 8.0 * k; me.p.ops.push(Op::Fill(Rect::new(0, me.y.round() as i32, total.round() as i32, me.z(1.0).max(1)), line)); me.y += k; me.p.text.push('\n');
            }
            // As wide as its place is not too wide, whatever is lost in counting.
            if total <= w + 1.0 { 0.0 } else { total }
        });
        self.y += 4.0 * k; let b = Rect::new((x + w) as i32 - self.z(24.0), self.y as i32, self.z(24.0), self.z(24.0)); self.y += 24.0 * k;
        let zone = Rect::new(x as i32, y0 as i32, w as i32, (self.y - y0) as i32); self.tool(zone, b, "copy", 13.0, "Copy table as markdown", Do::Copy(source.into())); self.tool(zone, Rect { x: b.x - self.z(26.0), ..b }, "image", 13.0, "Copy table as a picture", Do::Act("shot", source.into()));
    }
    /// A picture, as large as it is up to a height.
    pub fn image(&mut self, src: &Rc<str>, x: f32, w: f32, most: f32) {
        let k = self.k;
        let (pw, ph) = match self.pics.all.get(src) { Some(Some(p)) => (p.w as f32 * k, p.h as f32 * k), Some(None) => { let base = self.base(self.y, 20.0, 12.0, false); self.icon(x, self.y + 10.0 * k, "image-broken", 14.0, self.t.dim); self.fit(x + 20.0 * k, base, w - 20.0 * k, src.rsplit(['/', '\\']).next().unwrap_or(src), REGULAR, 12.0, self.t.dim); self.y += 20.0 * k; return; } None => { if !self.pics.want.contains(src) { self.pics.want.push(src.clone()); } (160.0 * k, 90.0 * k) } };
        let s = (w / pw).min(most * k / ph).min(1.0); let r = Rect::new(x as i32, self.y as i32, (pw * s) as i32, (ph * s) as i32);
        self.p.ops.push(Op::Pic(r, 13.0 * k, false, src.clone())); self.p.hits.push((r, Do::Pic(src.clone()))); self.y += r.h as f32;
    }
}
/// A table as a picture of its own, sharp and as wide as it likes to be.
pub fn table_pic(f: &mut Fonts, t: &Theme, k: f32, source: &str) -> Option<Pic> {
    let k = k.max(2.0); let b = md::parse(source); let Some(Block::Table { align, rows, source }) = b.iter().find(|b| matches!(b, Block::Table { .. })) else { return None }; let look = Look { size: 13.0, lh: 20.8, weight: REGULAR, c: t.fg, sent: false };
    let mut pics = Shown::default(); let mut l = Lay::new(f, t, k, &mut pics); let n = align.len().max(rows[0].len()); let (most, least) = l.columns(n, rows, look.size - 0.5); let w = most.iter().sum::<f32>().min(1100.0 * k).max(least.iter().sum()).ceil();
    l.table(align, rows, source, 0.0, w, look, "shot"); l.y -= 28.0 * k; let mut p = l.done(); p.hits.clear(); let pad = (16.0 * k) as i32; let (w, h) = (w as i32 + pad * 2, p.h + pad * 2); if w > 16000 || h > 16000 || w as i64 * h as i64 > 60_000_000 { return None; }
    let mut px = vec![t.bg; (w * h) as usize]; let deck = f.deck.take(); { let mut cv = Canvas::new(&mut px, w, Rect::new(0, 0, w, h), f); let mut logos = Default::default(); paint(&p, &mut cv, pad, pad, &mut Now { mouse: None, sel: None, slid: &HashMap::new(), time: 0.0, sel_c: t.accent, marks: &[], pics: &pics, logos: &mut logos, t, k, seen: vec![] }); } f.deck = deck;
    Some(Pic { w, h, px: px.iter().flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8, 255]).collect() })
}
fn is_svg(t: &str) -> bool { let t = t.trim(); let t = if t.starts_with("<?xml") { t.split_once("?>").map_or(t, |x| x.1.trim_start()) } else { t }; let b = t.as_bytes(); b.len() > 11 && b[..4].eq_ignore_ascii_case(b"<svg") && matches!(b[4], b' ' | b'>' | b'\n' | b'\t') && b[b.len() - 6..].eq_ignore_ascii_case(b"</svg>") }
pub fn cells(c: char) -> usize { let c = c as u32; if c < 0x300 { 1 } else if matches!(c, 0x300..=0x36f | 0x200b..=0x200f | 0xfe00..=0xfe0f | 0x20d0..=0x20ff) { 0 } else if matches!(c, 0x1100..=0x115f | 0x2e80..=0x303e | 0x3041..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe6f | 0xff00..=0xff60 | 0xffe0..=0xffe6 | 0x1f300..=0x1f64f | 0x1f680..=0x1f6ff | 0x1f900..=0x1f9ff | 0x20000..=0x3fffd) { 2 } else { 1 } }
/// So many characters of a text of even ones.
pub fn cells_cut(t: &str, n: usize) -> String { if t.chars().count() <= n { t.into() } else { t.chars().take(n.saturating_sub(1)).chain(['…']).collect() } }
/// A text on two lines at the most, the second with an ellipsis when there is more.
pub fn two(f: &mut Fonts, t: &str, size: f32, w: f32) -> Vec<String> {
    let t = t.split_whitespace().collect::<Vec<_>>().join(" "); let t: String = t.chars().take(800).collect(); if f.line(&t, REGULAR, size).1 <= w { return vec![t]; }
    let mut end = 0; for (i, _) in t.match_indices(' ') { if f.line(&t[..i], REGULAR, size).1 > w { break; } end = i; }
    // A word as long as the line is cut where that ends.
    if end == 0 { for (i, c) in t.char_indices() { let n = i + c.len_utf8(); if end > 0 && f.line(&t[..n], REGULAR, size).1 > w { break; } end = n; } }
    let rest = cut(f, t[end..].trim_start(), REGULAR, size, w); vec![t[..end].to_owned(), rest]
}
/// How wide the card of a reply would be with all on one line, up to what matters.
pub fn replied_wide(f: &mut Fonts, q: &str, k: f32) -> f32 { let t: String = q.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(400).collect(); 21.0 * k + f.line(&t, REGULAR, 12.0 * k).1.max(20.0 * k + f.line("Reply", MEDIUM, 12.0 * k).1) }
impl Lay<'_> {
    /// What a message answers to, at the top of its bubble.
    pub fn replied(&mut self, q: &str, x: f32, w: f32) {
        let k = self.k; let l = two(self.f, q, 12.0 * k, w - 20.0 * k); let y = self.y.round(); let n = l.len() as f32; let r = Rect::new(x as i32, y as i32, w as i32, self.z(32.0 + 16.0 * n)); let m = self.t.muted; let fg = self.t.fg;
        self.p.ops.push(Op::Round(r, 13.0 * k, mix(self.t.bg, fg, 0.18))); self.p.ops.push(Op::Round(Rect::new(r.x + self.z(5.0), r.y + self.z(8.0), self.z(2.0), r.h - self.z(16.0)), k, m));
        self.icon(x + 12.0 * k, y + 14.0 * k, "reply", 14.0, m); let b = self.base(y + 6.0 * k, 16.0, 12.0, false); self.say(x + 32.0 * k, b, "Reply", MEDIUM, 12.0, m);
        let base: Vec<i32> = (0..l.len()).map(|i| self.base(y + (24.0 + 16.0 * i as f32) * k, 16.0, 12.0, false)).collect(); self.over(r, |s, hot| for (t, b) in l.iter().zip(&base) { s.say(x + 12.0 * k, *b, t, REGULAR, 12.0, if hot { fg } else { m }); });
        self.p.hits.push((r, Do::Link(format!("reply:{q}").into()))); self.p.tips.push((r, q.to_owned())); self.y = (r.y + r.h) as f32 + 4.0 * k;
    }
}
pub fn cut(f: &mut Fonts, t: &str, weight: usize, size: f32, w: f32) -> String {
    if f.line(t, weight, size).1 <= w { return t.into(); }
    let ends: Vec<usize> = t.char_indices().map(|c| c.0).collect(); let (mut a, mut b) = (0, ends.len());
    while a + 1 < b { let m = (a + b) / 2; if f.line(&format!("{}…", t[..ends[m]].trim_end()), weight, size).1 <= w { a = m; } else { b = m; } }
    format!("{}…", t[..ends.get(a).copied().unwrap_or(0)].trim_end())
}
fn slide(o: &mut Op, dx: f32, dy: i32, by: u32) {
    let ix = dx.round() as i32; let mv = |r: &mut Rect| { r.x += ix; r.y += dy; };
    match o {
        Op::Text { x, base, at, .. } | Op::Mono { x, base, at, .. } => { *x += dx; *base += dy; if *at != NONE { *at += by; } }
        Op::Shine { x, base, .. } => { *x += dx; *base += dy; }
        Op::Fill(r, _) | Op::Round(r, ..) | Op::Frame(r, ..) | Op::Dash(r, ..) | Op::Pic(r, ..) | Op::Live(r, _) | Op::Fig { r, .. } => mv(r), Op::Icon(x, y, ..) | Op::Spin(x, y, ..) => { *x += dx; *y += dy as f32; } Op::Logo(x, y, ..) | Op::Site(x, y, ..) => { *x += ix; *y += dy; }
        Op::Path(p, ..) => for q in p { q.0 += dx; q.1 += dy as f32; }, Op::Over(r, a, b) => { mv(r); for o in a.iter_mut().chain(b) { slide(o, dx, dy, by); } } Op::Sel(r, a, b) => { mv(r); *a += by; *b += by; } Op::Links(l, a) => { l.iter_mut().for_each(mv); for o in a { slide(o, dx, dy, by); } } Op::Box(b) => { mv(&mut b.r); b.text.0 += by as usize; b.text.1 += by as usize; }
    }
}
fn shift(p: &mut Part, dx: i32, dy: i32, by: u32) { for o in &mut p.ops { slide(o, dx as f32, dy, by); } for h in &mut p.hits { h.0.x += dx; h.0.y += dy; } for h in &mut p.tips { h.0.x += dx; h.0.y += dy; } for h in &mut p.live { h.0.x += dx; h.0.y += dy; } }

impl Part {
    /// The last answer in it, as it is read: without the marks it was written with.
    pub fn as_shown(&self) -> Option<&str> { let s = self.said.last().filter(|s| !s.mine)?; Some(self.text.get(s.text.0..s.text.1)?.trim()).filter(|t| !t.is_empty()) }
    /// From one place in the text to another, with all of what shows in other words there.
    pub fn whole(&self, from: usize, to: usize) -> (usize, usize) {
        let (mut a, mut b) = (from, to); for o in &self.ops { match o { Op::Text { at, whole, .. } if *at != NONE && *whole > 0 => { let (f, t) = (*at as usize, (*at + *whole) as usize); if f < to && t > from { (a, b) = (a.min(f), b.max(t)); } } Op::Box(x) if x.text.0 < to && x.text.1 > from => { let n = x.text.0; let (f, t) = x.part.whole(from.saturating_sub(n), to - n); if from > n { a = a.min(f + n); } b = b.max(if to < x.text.1 { t + n } else { b }); } _ => {} } } (a, b)
    }
    /// Before the operations of another part come after these.
    fn keep(&mut self, l: &[Said]) { let (o, t) = (self.ops.len(), self.text.len()); self.said.extend(l.iter().map(|s| Said { ops: (s.ops.0 + o, s.ops.1 + o), text: (s.text.0 + t, s.text.1 + t), mine: s.mine })); }
    /// What the text from one place to another takes up: from where to where across, and its top and end.
    pub fn extent(&self, f: &mut Fonts, from: usize, to: usize) -> Option<(i32, i32, i32, i32)> {
        let mut all: Option<(i32, i32, i32, i32)> = None;
        for o in &self.ops {
            let r = match o {
                Op::Box(b) if b.text.0 < b.text.1 && from < b.text.1 && to > b.text.0 => (b.r.x, b.r.x + b.r.w, b.r.y, b.r.y + b.r.h),
                Op::Text { x, t, size, at, base, .. } | Op::Mono { x, t, size, at, base, .. } if *at != NONE && from < *at as usize + if let Op::Text { whole, .. } = o { t.len().max(*whole as usize) } else { t.len() } && to > *at as usize => {
                    let (at, weight) = (*at as usize, if let Op::Text { weight, .. } = o { Some(*weight) } else { None }); let mut w = |i: usize| { let t = &t[..edge(t, i.saturating_sub(at))]; match weight { Some(w) => f.line(t, w, *size).1, None => t.chars().map(cells).sum::<usize>() as f32 * 0.6 * size } };
                    ((x + w(from)) as i32, (x + w(to)) as i32, base - size.round() as i32, base + (size * 0.3) as i32)
                }
                _ => continue,
            };
            all = Some(all.map_or(r, |a| (a.0.min(r.0), a.1.max(r.1), a.2.min(r.2), a.3.max(r.3))));
        }
        all
    }
    /// Where a place in the text is: from the left, and the line it stands on.
    pub fn spot(&self, f: &mut Fonts, i: usize) -> Option<(f32, i32)> {
        let mut last = None;
        for o in &self.ops { let (x, base, t, size, at, weight) = match o { Op::Box(b) => { if i >= b.text.0 && b.text.0 < b.text.1 { if let Some(q) = b.part.spot(f, i - b.text.0) { last = Some((b.r.x as f32 + q.0.min(b.r.w as f32), b.r.y + q.1.min(b.r.h))); if i < b.text.1 { break; } } } continue; } Op::Text { x, base, t, size, at, weight, .. } => (*x, *base, t, *size, *at, Some(*weight)), Op::Mono { x, base, t, size, at, .. } => (*x, *base, t, *size, *at, None), _ => continue }; if at == NONE || at as usize > i { continue; }
            let n = edge(t, i - at as usize); last = Some((x + match weight { Some(w) => f.line(&t[..n], w, size).1, None => t[..n].chars().map(cells).sum::<usize>() as f32 * 0.6 * size }, base)); if i < at as usize + t.len() { break; } }
        last
    }
}
pub fn paint(p: &Part, cv: &mut Canvas, ox: i32, oy: i32, n: &mut Now) { let mouse = n.mouse.map(|m| (m.0 + ox, m.1 + oy)); draw(&p.ops, cv, ox, oy, n, mouse, n.sel, n.marks); }
#[allow(clippy::too_many_arguments)]
fn draw(ops: &[Op], cv: &mut Canvas, ox: i32, oy: i32, n: &mut Now, mouse: Option<(i32, i32)>, sel: Option<(usize, usize)>, marks: &[Mark]) {
    let (top, end) = (cv.clip.y, cv.clip.y + cv.clip.h); let at = |r: &Rect| Rect::new(r.x + ox, r.y + oy, r.w, r.h); let seen = |r: &Rect| r.y + oy < end && r.y + r.h + oy > top;
    for o in ops {
        match o {
            Op::Text { x, base, t, weight, size, c, at, whole } => { let b = base + oy; let s = *size as i32; if b + s < top || b - 2 * s > end { continue; } let part_of = |sel, at, len| if *whole > 0 { part_of(sel, at, *whole as usize).map(|_| (0, len)) } else { part_of(sel, at, len) };
                if let Some((from, to)) = part_of(sel, *at, t.len()) { let (a, z) = (cv.width(&t[..edge(t, from)], *weight, *size), cv.width(&t[..edge(t, to)], *weight, *size)); cv.fill(Rect::new(x.round() as i32 + ox + a, b - (size * 1.15) as i32, z - a, (size * 1.55) as i32), n.sel_c); }
                let at = |cv: &mut Canvas, m: &Mark| part_of(Some((m.from, m.to)), *at, t.len()).map(|(f, e)| { let (f, e) = (edge(t, f), edge(t, e)); let (a, z) = (cv.width(&t[..f], *weight, *size), cv.width(&t[..e], *weight, *size)); let x = x.round() as i32 + ox + a; cv.fill(Rect::new(x, b - (size * 1.15) as i32, z - a, (size * 1.55) as i32), m.c); (x, f, e) });
                for m in marks.iter().filter(|m| m.ink.is_none()) { at(cv, m); }
                cv.text(x.round() as i32 + ox, b, t, *weight, *size, *c);
                for m in marks { if let Some(c) = m.ink { if let Some((x, f, e)) = at(cv, m) { cv.text(x, b, &t[f..e], *weight, *size, c); } } } }
            Op::Mono { x, base, t, size, c, italic, bold, at } => { let b = base + oy; let s = *size as i32; if b + s < top || b - 2 * s > end { continue; }
                let step = 0.6 * size; let long = |t: &str| t.chars().map(cells).sum::<usize>() as f32 * step;
                if let Some((from, to)) = part_of(sel, *at, t.len()) { let (a, z) = (long(&t[..edge(t, from)]), long(&t[..edge(t, to)])); cv.fill(Rect::new((x + a) as i32 + ox, b - (size * 1.15) as i32, (z - a).ceil() as i32, (size * 1.55) as i32), n.sel_c); }
                let ink = |i: usize| marks.iter().filter(|_| *at != NONE).find(|m| (m.from..m.to).contains(&(*at as usize + i))).and_then(|m| m.ink);
                for m in marks { if let Some((from, to)) = part_of(Some((m.from, m.to)), *at, t.len()) { let (a, z) = (long(&t[..edge(t, from)]), long(&t[..edge(t, to)])); cv.fill(Rect::new((x + a) as i32 + ox, b - (size * 1.15) as i32, (z - a).ceil() as i32, (size * 1.55) as i32), m.c); } }
                let clip = cv.clip; let mut col = 0; for (i, ch) in t.char_indices() { if ch != ' ' { cv.letter((x + col as f32 * step).round() as i32 + ox, b, ch, *bold, *italic, *size, if marks.is_empty() { *c } else { ink(i).unwrap_or(*c) }, clip); } col += cells(ch); } }
            Op::Shine { x, base, t, weight, size } => {
                // Light runs over the words, from left to right.
                let w = cv.width(t, *weight, *size) as f32; let at = (n.time / 1.8).fract(); let mid = w * (at * 2.5 - 0.75); let (mut px, mut cur) = (*x, String::new());
                for (i, ch) in t.char_indices() { cur.push(ch); let nx = x + cv.width(&t[..i + ch.len_utf8()], *weight, *size) as f32; let d = ((px - x + nx - x) / 2.0 - mid).abs() / (w * 0.375).max(1.0); cv.text(px.round() as i32 + ox, base + oy, &cur, *weight, *size, mix(n.t.fg, n.t.dim, d.min(1.0))); cur.clear(); px = nx; } }
            Op::Fill(r, c) => if seen(r) { cv.fill(at(r), *c); },
            Op::Sel(r, from, to) => if seen(r) && sel.is_some_and(|s| s.0 < *to as usize && s.1 > *from as usize) { cv.fill(at(r), n.sel_c); },
            Op::Round(r, rad, c) => if seen(r) { let (rad, p) = if *rad < 0.0 { (r.w as f32 / 2.0, 2.0) } else { (*rad, 4.0) }; cv.round(at(r), rad, *c, 1.0, p); },
            Op::Dash(r, rad, c) => if seen(r) { cv.dashed(at(r), *rad, n.k, *c); },
            Op::Frame(r, rad, c) => if seen(r) { if *rad < 0.0 { cv.ring(at(r), n.k.max(1.0), *c); } else { cv.frame(at(r), *rad, n.k, *c); } },
            Op::Icon(x, y, code, size, c) => { let (x, y) = (x + ox as f32, y + oy as f32); if y + size > top as f32 && y - size < end as f32 { if *code == PLAY { crate::chatview::play(cv, x + size * 0.03, y, size * 0.72, *c); continue; } cv.icon(x, y, *code, *size, *c, false); } }
            Op::Spin(x, y, rad, c) => { let (x, y) = (x + ox as f32, y + oy as f32); let turn = n.time * 6.28; let mut last = None; for i in 0..=14 { let a = turn + i as f32 * 0.33; let p = (x + rad * a.cos(), y + rad * a.sin()); if let Some(l) = last { cv.stroke(l, p, 1.3 * n.k, *c); } last = Some(p); } }
            Op::Path(p, w, c) => for q in p.windows(2) { let f = |p: (f32, f32)| (p.0 + ox as f32, p.1 + oy as f32); cv.stroke(f(q[0]), f(q[1]), *w, *c); },
            Op::Site(x, y, s, name, c, ic) => match n.logos.get(name, *s) { Some(l) => cv.logo(x + ox, y + oy, *s, l, *c), None => cv.icon((x + ox) as f32 + *s as f32 / 2.0, (y + oy) as f32 + *s as f32 / 2.0, icon(ic.0), *s as f32, ic.1, false) },
            Op::Logo(x, y, s, name, c) => { if let Some(l) = n.logos.get(name, *s) { cv.logo(x + ox, y + oy, *s, l, *c); } else if name.starts_with("site:") { cv.icon((x + ox) as f32 + *s as f32 / 2.0, (y + oy) as f32 + *s as f32 / 2.0, icon("globe"), *s as f32, *c, false); } else { cv.icon((x + ox) as f32 + *s as f32 / 2.0, (y + oy) as f32 + *s as f32 / 2.0, icon("robot"), *s as f32, *c, false); } }
            Op::Pic(r, rad, fill, src) => if seen(r) { let r = at(r); match n.pics.all.get(src) { Some(Some(p)) => { let key = (src.clone(), r.w, r.h, *fill); let q = n.pics.small.borrow().get(&key).cloned(); let q = q.unwrap_or_else(|| { let q = Rc::new(p.sized(r.w, r.h, !*fill)); let mut l = n.pics.small.borrow_mut(); if l.len() > 24 { l.clear(); } l.insert(key, q.clone()); q }); cv.picture(r, &q, rad.max(0.0), 4.0, 1.0); if *rad < 0.0 { continue; } } _ => cv.round(r, *rad, mix(n.t.bg, n.t.fg, 0.05), 1.0, 4.0) } cv.frame(r, *rad, n.k, n.t.line); },
            Op::Fig { r, w, h, src, key } => if seen(r) { if let Some(Some(p)) = n.pics.all.get(src) {
                let room = at(r); let (dx, dy, s) = n.pics.views.get(key).copied().unwrap_or((0.0, 0.0, 1.0)); let (w, h) = ((*w as f32 * s).round().max(1.0) as i32, (*h as f32 * s).round().max(1.0) as i32); let o = Rect::new(room.x + (room.w - w) / 2 + dx as i32, room.y + (room.h - h) / 2 + dy as i32, w, h); let q = (12.0 * n.k) as i32; let was = cv.clip; cv.clip = Rect::new(room.x - q, room.y - q, room.w + 2 * q, room.h + 2 * q).cut(&was);
                if s <= 2.0 { let id = (src.clone(), w, h, false); let got = n.pics.small.borrow().get(&id).cloned(); let q = got.unwrap_or_else(|| { let q = Rc::new(p.sized(w, h, true)); let mut l = n.pics.small.borrow_mut(); if l.len() > 24 { l.clear(); } l.insert(id, q.clone()); q }); cv.picture(o, &q, 0.0, 4.0, 1.0); }
                else { let z = w as f32 / p.w as f32; let c = o.cut(&cv.clip); if c.w > 0 && c.h > 0 { cv.picture(c, &p.window(z, (o.x - c.x) as f32, (o.y - c.y) as f32, c.w, c.h), 0.0, 4.0, 1.0); } } cv.clip = was;
            } },
            Op::Live(r, id) => if seen(r) { let r = at(r); let part = r.cut(&cv.clip); if part.w > 0 && part.h > 0 { n.seen.push((*id, r, part)); } },
            Op::Links(l, on) => if mouse.is_some_and(|m| l.iter().any(|r| r.has(m.0 - ox, m.1 - oy))) { draw(on, cv, ox, oy, n, mouse, sel, &[]) },
            Op::Over(r, on, off) => draw(if mouse.is_some_and(|m| r.has(m.0 - ox, m.1 - oy)) { on } else { off }, cv, ox, oy, n, mouse, sel, &[]),
            Op::Box(b) => if seen(&b.r) {
                let r = at(&b.r); let (sx, sy) = b.at(n.slid); let was = cv.clip; cv.clip = r.cut(&was);
                if cv.clip.w > 0 && cv.clip.h > 0 {
                    draw(&b.part.ops, cv, r.x - sx, r.y - sy, n, mouse.filter(|m| r.has(m.0, m.1)), sel.and_then(|s| b.within(s.0, s.1)), &marks.iter().filter_map(|m| b.within(m.from, m.to).map(|t| Mark { from: t.0, to: t.1, ..*m })).collect::<Vec<_>>());
                    if b.fade && b.part.h > r.h {
                        let deep = ((48.0 * n.k) as i32).min(r.h / 2); let bg = n.t.bg; let q = Rect { x: r.x - (8.0 * n.k) as i32, w: r.w + (2.0 * n.k) as i32, ..r }; let was = cv.clip; cv.clip = Rect { x: q.x, w: q.w, ..was };
                        cv.fades(q, sy, b.part.h - r.h, deep, bg); cv.clip = was;
                    }
                    let bar = (6.0 * n.k) as i32; let c = mix(n.t.bg, n.t.fg, 0.2);
                    if b.part.h > r.h { let h = (r.h * r.h / b.part.h).max(bar * 4).min(r.h); let y = r.y + (r.h - h) * sy / (b.part.h - r.h).max(1); cv.round(Rect::new(r.x + r.w - bar, y, bar, h), bar as f32 / 2.0, c, 1.0, 2.0); }
                    if b.wide > r.w && mouse.is_some_and(|m| r.has(m.0, m.1)) { let w = (r.w * r.w / b.wide).max(bar * 4).min(r.w); let x = r.x + (r.w - w) * sx / (b.wide - r.w).max(1); cv.round(Rect::new(x, r.y + r.h - bar / 2, w, bar / 2), bar as f32 / 4.0, c, 1.0, 2.0); }
                }
                cv.clip = was;
            },
        }
    }
}
fn edge(t: &str, n: usize) -> usize { let mut n = n.min(t.len()); while !t.is_char_boundary(n) { n -= 1; } n }
fn part_of(sel: Option<(usize, usize)>, at: u32, len: usize) -> Option<(usize, usize)> { let (a, b) = sel?; if at == NONE { return None; } let at = at as usize; let (f, t) = (a.max(at), b.min(at + len)); (f < t).then(|| (f - at, t - at)) }
/// What is under a point, innermost first.
pub fn hit<'p, T>(p: &'p Part, x: i32, y: i32, slid: &HashMap<String, (i32, i32)>, of: &dyn Fn(&'p Part) -> &'p Vec<(Rect, T)>) -> Option<&'p T> {
    for o in &p.ops { if let Op::Box(b) = o { if b.r.has(x, y) { let (sx, sy) = b.at(slid); if let Some(h) = hit(&b.part, x - b.r.x + sx, y - b.r.y + sy, slid, of) { return Some(h); } } } }
    of(p).iter().rev().find(|h| h.0.has(x, y)).map(|h| &h.1)
}
/// The hint of what is here, and where that is.
pub fn hint(p: &Part, x: i32, y: i32, slid: &HashMap<String, (i32, i32)>) -> Option<(Rect, String)> {
    for o in &p.ops { if let Op::Box(b) = o { if b.r.has(x, y) { let (sx, sy) = b.at(slid); if let Some((r, t)) = hint(&b.part, x - b.r.x + sx, y - b.r.y + sy, slid) { return Some((Rect::new(r.x + b.r.x - sx, r.y + b.r.y - sy, r.w, r.h), t)); } } } }
    p.tips.iter().rev().find(|h| h.0.has(x, y)).cloned()
}
impl Inner {
    /// What of that part of the text around is in it.
    fn within(&self, from: usize, to: usize) -> Option<(usize, usize)> { let (f, t) = (from.max(self.text.0), to.min(self.text.1)); (f < t).then(|| (f - self.text.0, t - self.text.0)) }
    /// How far it is scrolled.
    pub fn at(&self, slid: &HashMap<String, (i32, i32)>) -> (i32, i32) { let m = (self.wide - self.r.w, self.part.h - self.r.h); let (x, y) = slid.get(&self.key).copied().unwrap_or((0, if self.end { m.1 } else { 0 })); (x.clamp(0, m.0.max(0)), y.clamp(0, m.1.max(0))) } }
/// Scroll what is under a point, the innermost that can go that way. False: nothing did.
pub fn scroll(p: &Part, x: i32, y: i32, dx: i32, dy: i32, slid: &mut HashMap<String, (i32, i32)>) -> bool {
    for o in &p.ops { if let Op::Box(b) = o { if b.r.has(x, y) {
        let (sx, sy) = b.at(slid); if scroll(&b.part, x - b.r.x + sx, y - b.r.y + sy, dx, dy, slid) { return true; }
        let to = ((sx + dx).clamp(0, (b.wide - b.r.w).max(0)), (sy + dy).clamp(0, (b.part.h - b.r.h).max(0))); if to == (sx, sy) { return false; }
        // At its end again: stay with what comes.
        if b.end && to.1 == b.part.h - b.r.h { slid.remove(&b.key); } else { slid.insert(b.key.clone(), to); } return true;
    } } }
    false
}
/// The things that look different with the mouse here, as one number.
pub fn zones(p: &Part, x: i32, y: i32, slid: &HashMap<String, (i32, i32)>) -> u64 {
    fn of(l: &[Op], x: i32, y: i32, slid: &HashMap<String, (i32, i32)>, h: &mut u64) { for (i, o) in l.iter().enumerate() { match o { Op::Links(l, _) => if l.iter().any(|r| r.has(x, y)) { *h = h.wrapping_mul(1099511628211) ^ (i as u64 + 1); }, Op::Over(r, on, off) => { let is = r.has(x, y); if is { *h = h.wrapping_mul(1099511628211) ^ (i as u64 + 1); } of(if is { on } else { off }, x, y, slid, h); } Op::Box(b) if b.r.has(x, y) => { *h = h.wrapping_mul(1099511628211) ^ (i as u64 + 1); let (sx, sy) = b.at(slid); of(&b.part.ops, x - b.r.x + sx, y - b.r.y + sy, slid, h); } _ => {} } } }
    let mut h = 14695981039346656037; of(&p.ops, x, y, slid, &mut h); h
}
/// Whether there are words here that can be marked.
pub fn words_at(p: &Part, f: &mut Fonts, x: i32, y: i32, slid: &HashMap<String, (i32, i32)>) -> bool {
    p.ops.iter().any(|o| { let (ox, base, size, at) = match o { Op::Text { x, base, size, at, .. } | Op::Mono { x, base, size, at, .. } => (*x, *base, *size, *at), Op::Box(b) if b.r.has(x, y) => { let (sx, sy) = b.at(slid); return words_at(&b.part, f, x - b.r.x + sx, y - b.r.y + sy, slid); } _ => return false };
        if at == NONE || y < base - (size * 1.1) as i32 || y > base + (size * 0.4) as i32 || (x as f32) < ox { return false; }
        x as f32 <= ox + match o { Op::Text { t, weight, .. } => f.line(t, *weight, size).1, Op::Mono { t, .. } => t.chars().map(cells).sum::<usize>() as f32 * 0.6 * size, _ => 0.0 } })
}
/// The place in the text nearest to a point.
pub fn place(p: &Part, f: &mut Fonts, x: i32, y: i32, slid: &HashMap<String, (i32, i32)>) -> usize {
    let mut best: Option<((i32, i32), usize)> = None;
    for o in &p.ops {
        if let Op::Box(b) = o { if b.text.0 < b.text.1 {
            let near = |v: i32, from: i32, n: i32| v.clamp(from, from + (n - 1).max(0)); let (nx, ny) = (near(x, b.r.x, b.r.w), near(y, b.r.y, b.r.h)); let far = ((y - ny).abs(), (x - nx).abs()); if best.is_some_and(|b| far >= b.0) { continue; }
            let (sx, sy) = b.at(slid); best = Some((far, b.text.0 + place(&b.part, f, nx - b.r.x + sx, ny - b.r.y + sy, slid)));
        } continue; }
        let (ox, base, t, size, at, weight) = match o { Op::Text { x, base, t, size, at, weight, .. } => (*x, *base, t, *size, *at, Some(*weight)), Op::Mono { x, base, t, size, at, .. } => (*x, *base, t, *size, *at, None), _ => continue }; if at == NONE { continue; }
        let (top, end) = (base - (size * 1.2) as i32, base + (size * 0.45) as i32); let dy = if y < top { top - y } else if y > end { y - end } else { 0 };
        let w = match weight { Some(w) => f.line(t, w, size).1, None => t.chars().map(cells).sum::<usize>() as f32 * 0.6 * size }; let fx = x as f32; let dx = if fx < ox { ox - fx } else if fx > ox + w { fx - ox - w } else { 0.0 };
        if best.is_some_and(|b| (dy, dx as i32) >= b.0) { continue; }
        let mut n = 0; let mut px = ox; for (i, c) in t.char_indices() { let e = i + c.len_utf8(); let nx = ox + match weight { Some(w) => f.line(&t[..e], w, size).1, None => t[..e].chars().map(cells).sum::<usize>() as f32 * 0.6 * size }; if fx < (px + nx) / 2.0 { break; } n = e; px = nx; }
        // What shows in other words than it stands for is marked as one thing: before it, or after all of it.
        if let Op::Text { whole, .. } = o { if *whole > 0 { n = if fx < ox + w / 2.0 { 0 } else { *whole as usize }; } }
        best = Some(((dy, dx as i32), at as usize + n));
    }
    best.map_or(0, |b| b.1)
}
#[cfg(test)] mod link_tests {
    use super::*;
    fn lay(src: &str, w: f32) -> Part { let (mut f, t, mut pics) = (Fonts::new(), crate::theme::of(&serde_json::json!({})), Shown::default()); let mut l = Lay::new(&mut f, &t, 1.0, &mut pics); let look = Look { size: 13.0, lh: 20.8, weight: REGULAR, c: t.fg, sent: false }; l.blocks(&md::parse(src), 0.0, w, look, "", &|_| false); l.done() }
    fn shown(p: &Part) -> String { p.ops.iter().filter_map(|o| if let Op::Text { t, .. } = o { Some(&**t) } else { None }).collect() }
    #[test] fn addresses_are_short_and_copied_whole() {
        let u = "https://github.com/a/b/pull/7"; let p = lay(&format!("see {u}, ok"), 600.0); assert_eq!(shown(&p), "see a/b#7, ok"); assert_eq!(p.text.trim_end(), format!("see {u}, ok")); assert!(p.hits.iter().any(|h| h.1 == Do::Link(u.into())));
        // In or beside the chip: all of it, or none.
        let mut f = Fonts::new(); let r = p.hits[0].0; let none = HashMap::new(); let (a, b) = (place(&p, &mut f, r.x + 24, r.y + 9, &none), place(&p, &mut f, r.x + r.w - 8, r.y + 9, &none)); assert_eq!(&p.text[a..b], u); let at = p.text.find("github").unwrap(); let (a, b) = p.whole(at, at + 6); assert_eq!(&p.text[a..b], u); assert_eq!(p.whole(0, 3), (0, 3));
        // A label somebody wrote stays; code in one is no code.
        let p = lay("[`x.rs`](src/x.rs) and [my words](https://example.com/a)", 600.0); assert_eq!(shown(&p), "x.rs and my words"); assert!(!p.ops.iter().any(|o| matches!(o, Op::Mono { .. })));
        let p = lay(&format!("| a | b |\n|---|---|\n| one | {u} |"), 600.0); let at = p.text.find("github").unwrap(); let (a, b) = p.whole(at, at + 6); assert_eq!(&p.text[a..b], u);
    }
    #[test] fn a_chip_is_marked_to_its_edges() {
        for src in ["a https://github.com/a/b/pull/7 b", "a [x y](src/x.rs) b"] { let p = lay(src, 600.0); let pill = p.ops.iter().find_map(|o| if let Op::Round(r, ..) = o { Some(*r) } else { None }).unwrap(); let l: Vec<_> = p.ops.iter().filter_map(|o| if let Op::Sel(r, a, b) = o { Some((*r, *a as usize, *b as usize)) } else { None }).collect();
            assert_eq!(l.len(), 2); assert_eq!((l[0].0.x, l[1].0.x + l[1].0.w), (pill.x, pill.x + pill.w)); let (from, to) = (2, p.text.trim_end().len() - 2); assert!(l.iter().all(|s| s.1 >= from && s.2 <= to && s.1 < s.2), "{l:?}"); }
    }
    #[test] fn a_link_over_lines_stands_on_each() {
        let p = lay("before [a label of **many bold** words that does not fit on one line at all](https://example.com) after", 160.0); let l: Vec<&Rect> = p.ops.iter().filter_map(|o| if let Op::Round(r, ..) = o { Some(r) } else { None }).collect();
        assert!(l.len() > 2 && l.windows(2).all(|r| r[1].y >= r[0].y + r[0].h), "{l:?}"); assert!(l.iter().all(|r| r.x >= -3 && r.x + r.w <= 164), "{l:?}"); let Some(Op::Links(zones, on)) = p.ops.iter().find(|o| matches!(o, Op::Links(..))) else { panic!() }; assert_eq!((zones.len(), on.len()), (l.len(), l.len()));
        for w in 30..240 { lay("a https://example.com/a/very/long/way/to/go, [b `c` d](x.rs:12) $x$ [](https://a.b) <https://é.b/ü>", w as f32); }
    }
}
