//! The dialog in the middle: a question, a warning, or a line to type, with an icon and a colour to choose where that belongs.
use crate::app::{Act, App, Field, Hit, SEARCH, WARN};
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::{self, icon};
use crate::paint::{Canvas, Rect};
use crate::theme::{hex, mix, Rgb};
use crate::view::{field, wrap};
use serde_json::{json, Value};
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

/// `title`: a warning, with the text under it; names in it stand between \u{1} and \u{2}. `ready`: Enter means yes.
#[derive(Default)]
pub struct Dialog {
    pub title: Option<std::borrow::Cow<'static, str>>, pub ready: bool, pub label: String, pub field: Option<Field>, pub ok: &'static str, pub danger: bool, pub act: Act,
    /// An icon before the label, what an empty field says, a word at the bottom left, and whether nothing is no answer.
    pub mark: u32, pub hold: &'static str, pub hint: String, pub need: bool,
    pub icon: Option<(Kind, Value)>, pub color: Option<String>, pub pop: Pop,
    /// What runs in what is about to close, and what follows it. `again`: the name under which it isn't asked any more, and whether that is ticked.
    pub procs: Vec<Proc>, pub tail: String, pub again: Option<(&'static str, bool)>,
    /// There is nothing to say no to.
    pub lone: bool,
    /// The one it came from, which is there again after it.
    pub under: Option<Box<Dialog>>,
}
/// A program, as a chip: `bin` has its logo, `agent` its colour.
#[derive(Default, Clone, Debug, PartialEq)] pub struct Proc { pub name: String, pub bin: String, pub agent: Option<Rgb>, pub meta: String, pub tip: String, pub pid: i64 }
#[derive(Clone, Copy, PartialEq)] pub enum Kind { Glyph, Picture }
#[derive(Default)] pub enum Pop { #[default] None, Icons { field: Field, top: i32, list: Vec<usize>, tall: i32 }, Color { hue: f32, sat: f32, val: f32, alpha: f32, field: Field } }
/// What a line, colour and icon came to.
#[derive(Default, Clone)] pub struct Said { pub text: String, pub color: Option<String>, pub icon: Option<Value> }
/// What a chosen file is for.
#[derive(Clone, PartialEq, Debug)] pub enum File { Icon, TabBack(String), WsBack(String), Back, ChatBack, Theme, Font, Folder, Attach(String), ChatDir(String), Project, /** A thread, to another folder. */ Move(String), Page(String, Wish) }
/// What a page wants of the file dialog.
#[derive(Clone, PartialEq, Debug)] pub struct Wish { pub many: bool, pub folder: bool, pub kinds: Vec<String> }

pub const SWATCHES: [&str; 8] = ["", "#f38ba8", "#fab387", "#f9e2af", "#a6e3a1", "#89b4fa", "#cba6f7", "#f5c2e7"];
/// The ready colours of a dialog; for the app's own ground and text, ones that suit them.
fn swatches(act: &Act, dark: bool) -> [&'static str; 8] {
    match act {
        Act::Tint("bg") if dark => ["", "#000000", "#11111b", "#1a1b26", "#1c1917", "#0f1a17", "#1f1420", "#232730"], Act::Tint("bg") => ["", "#ffffff", "#faf7f2", "#f1f5f9", "#f3f7f0", "#fdf2f4", "#f3f0fa", "#e9ecef"],
        Act::Tint("fg") if dark => ["", "#ffffff", "#e6e1d6", "#cdd6f4", "#c9d1d9", "#d4e4d4", "#f0d9e4", "#b8c0cc"], Act::Tint("fg") => ["", "#000000", "#1f2328", "#3b322a", "#24344d", "#22382c", "#4a2435", "#4b5563"],
        _ => SWATCHES,
    }
}
const ICON: u32 = 1; const CLEAR: u32 = 2; const SWATCH: u32 = 10; const OWN: u32 = 18; const GROUND: u32 = 20; const FIND: u32 = 21; const HEX: u32 = 22; const SHADE: u32 = 23; const HUE: u32 = 24; const ALPHA: u32 = 25; const DONE: u32 = 26; const CELL: u32 = 100; const AGAIN: u32 = 27; const PROC: u32 = 30; const MOST: usize = 6;

/// Hue in turns, the rest 0 to 1.
fn rgb(h: f32, s: f32, v: f32) -> Rgb { let f = |n: f32| { let k = (n + h * 6.0) % 6.0; ((v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0).round() as u32 }; f(5.0) << 16 | f(3.0) << 8 | f(1.0) }
fn hsv(c: Rgb) -> (f32, f32, f32) {
    let [r, g, b] = [16, 8, 0].map(|s| (c >> s & 255) as f32 / 255.0); let (hi, lo) = (r.max(g).max(b), r.min(g).min(b)); let d = hi - lo;
    let h = if d == 0.0 { 0.0 } else if hi == r { ((g - b) / d).rem_euclid(6.0) } else if hi == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    (h / 6.0, if hi == 0.0 { 0.0 } else { d / hi }, hi)
}
fn code(h: f32, s: f32, v: f32, a: f32) -> String { let c = rgb(h, s, v); if a >= 0.998 { format!("#{c:06x}") } else { format!("#{c:06x}{:02x}", (a * 255.0).round() as u8) } }
pub fn glyph(v: &Value) -> Option<u32> { if v["lucide"].is_string() { v["cp"].as_u64().map(|c| c as u32) } else { v["phosphor"].as_str().map(icon).filter(|c| *c != 0) } }

impl Dialog {
    pub fn line(label: &str, text: &str, act: Act) -> Dialog { Dialog { ready: true, label: label.into(), field: Some(Field { text: text.into(), cur: text.len(), all: !text.is_empty(), ..Default::default() }), ok: "OK", act, ..Default::default() } }
    pub fn can(&self) -> bool { !self.need || self.field.as_ref().is_none_or(|f| !f.text.trim().is_empty()) }
    pub fn said(&self) -> Said { Said { text: self.field.as_ref().map_or(String::new(), |f| f.text.trim().into()), color: self.color.clone(), icon: self.icon.as_ref().map(|i| i.1.clone()) } }
    fn find(&mut self) {
        let Pop::Icons { field, top, list, .. } = &mut self.pop else { return };
        let q = field.text.trim().to_lowercase().split_whitespace().collect::<Vec<_>>().join("-");
        (*top, *list) = (0, icons::all().iter().enumerate().filter(|(_, n)| n.0.contains(&q)).map(|n| n.0).collect());
    }
    fn mix(&mut self) { if let Pop::Color { hue, sat, val, alpha, field } = &mut self.pop { let c = code(*hue, *sat, *val, *alpha); *field = Field { cur: c.len(), text: c.clone(), all: false, ..Default::default() }; self.color = Some(c); } }
    fn typed(&mut self) {
        match &mut self.pop {
            Pop::Icons { .. } => self.find(),
            Pop::Color { hue, sat, val, alpha, field } => if let (Some(c), 7 | 9) = (hex(&field.text), field.text.trim().len()) { (*hue, *sat, *val) = hsv(c); *alpha = field.text.trim().get(7..9).and_then(|a| u8::from_str_radix(a, 16).ok()).map_or(1.0, |a| a as f32 / 255.0); self.color = Some(field.text.trim().to_lowercase()); },
            Pop::None => {}
        }
    }
    pub fn typing(&mut self) -> Option<&mut Field> { match &mut self.pop { Pop::Icons { field, .. } | Pop::Color { field, .. } => Some(field), Pop::None => self.field.as_mut() } }
}
impl App {
    pub fn ask_cursor(&self, p: u32) -> u8 { match p { FIND | HEX => 1, GROUND | PROC..CELL => 2, _ => 0 } }
    pub fn ask_line(&mut self, d: Dialog) { self.menu = None; self.dialog = Some(d); self.untip(); self.all = true; }
    /// No to it.
    pub fn ask_shut(&mut self) {
        if let Some((Act::PageSaid, again)) = self.dialog.as_ref().map(|d| (d.act.clone(), matches!(d.again, Some((_, true))))) { self.page_answer(false, "", again); }
        if let Some(Act::Path(File::Page(t, _))) = self.dialog.as_ref().map(|d| d.act.clone()) { self.web.say(&t, "files", json!({ "files": [] })); } self.dialog = self.dialog.take().and_then(|d| d.under).map(|d| *d); self.all = true; }
    pub fn ask_text(&mut self, t: &str) { if let Some(d) = &mut self.dialog { if let Some(f) = d.typing() { f.put(t); d.typed(); } } self.all = true; }
    pub fn ask_key(&mut self, e: &KeyEvent, m: ModifiersState) {
        self.all = true;
        let Some(d) = &mut self.dialog else { return };
        if !matches!(d.pop, Pop::None) {
            match (&e.logical_key, &d.pop) {
                (Key::Named(NamedKey::Escape), _) | (Key::Named(NamedKey::Enter), Pop::Color { .. }) => d.pop = Pop::None,
                (Key::Named(NamedKey::Enter), Pop::Icons { list, .. }) => if !list.is_empty() { self.ask_click(CELL); },
                _ => { if let Some(f) = d.typing() { f.key(e, m); } d.typed(); }
            }
            return;
        }
        match &e.logical_key {
            Key::Named(NamedKey::Escape) => self.ask_shut(),
            Key::Named(NamedKey::Enter) => if d.ready { if d.can() { self.answer(); } } else { self.ask_shut() },
            Key::Named(NamedKey::Tab | NamedKey::ArrowLeft | NamedKey::ArrowRight) if d.field.is_none() => d.ready = !d.ready || d.lone,
            _ => if let Some(f) = &mut d.field { f.key(e, m); }
        }
    }
    pub fn ask_press(&mut self, h: Hit) {
        self.all = true;
        let Some(d) = &mut self.dialog else { return };
        let open = !matches!(d.pop, Pop::None);
        match h {
            Hit::Ask(p) => self.ask_click(p),
            _ if open => d.pop = Pop::None, // beside it: closes that alone
            Hit::Ok => if d.can() { self.answer() },
            Hit::Cancel | Hit::Outside => self.ask_shut(),
            _ => {}
        }
    }
    fn ask_click(&mut self, p: u32) {
        let dark = self.dark();
        let Some(d) = &mut self.dialog else { return };
        match p {
            ICON => match d.icon {
                Some((Kind::Glyph, ref now)) if matches!(d.pop, Pop::None) => {
                    let at = now["lucide"].as_str().and_then(|n| icons::all().iter().position(|i| i.0 == n)).unwrap_or(0) as i32;
                    d.pop = Pop::Icons { field: Field::default(), top: 0, list: vec![], tall: 0 }; d.find();
                    if let Pop::Icons { top, .. } = &mut d.pop { *top = ((at / 8 * 38 - 105).max(0) as f32 * self.scale) as i32; }
                }
                Some((Kind::Picture, _)) => crate::files::choose(File::Icon),
                _ => d.pop = Pop::None,
            },
            CLEAR => if let Some(i) = &mut d.icon { i.1 = json!(""); },
            OWN => {
                let now = d.color.clone().filter(|c| hex(c).is_some()).unwrap_or_else(|| match d.act { Act::Tint(k) => format!("#{:06x}", match k { "bg" => self.theme.bg, "fg" => self.theme.fg, _ => self.theme.accent }), _ => "#89b4fa".into() });
                let (hue, sat, val) = hsv(hex(&now).unwrap());
                d.pop = Pop::Color { hue, sat, val, alpha: now.get(7..9).and_then(|a| u8::from_str_radix(a, 16).ok()).map_or(1.0, |a| a as f32 / 255.0), field: Field { cur: now.len(), all: true, text: now, ..Default::default() } };
            }
            SWATCH..OWN => { d.color = Some(swatches(&d.act, dark)[(p - SWATCH) as usize].into()); d.pop = Pop::None; }
            SHADE..=ALPHA => { self.ask_drag(p); self.drag_ask(p); }
            DONE => d.pop = Pop::None, AGAIN => if let Some(a) = &mut d.again { a.1 = !a.1; },
            CELL.. => { let got = if let Pop::Icons { list, .. } = &d.pop { list.get((p - CELL) as usize).map(|i| &icons::all()[*i]) } else { None }; if let Some((n, c)) = got { d.icon = Some((Kind::Glyph, json!({ "lucide": n, "cp": c }))); d.pop = Pop::None; } }
            _ => {}
        }
    }
    /// The pointer goes over the colours with the button down.
    pub fn ask_drag(&mut self, p: u32) {
        let Some(r) = self.hits.iter().rev().find(|h| h.1 == Hit::Ask(p)).map(|h| h.0) else { return };
        let (x, y) = self.pointer();
        let Some(d) = &mut self.dialog else { return };
        let pad = if p == SHADE { 0 } else { (8.0 * self.scale) as i32 }; // the bars are taller to the mouse than to the eye
        let fx = ((x - r.x - pad) as f32 / (r.w - 2 * pad).max(1) as f32).clamp(0.0, 1.0); let fy = ((y - r.y) as f32 / r.h.max(1) as f32).clamp(0.0, 1.0);
        if let Pop::Color { hue, sat, val, alpha, .. } = &mut d.pop { match p { SHADE => (*sat, *val) = (fx, 1.0 - fy), HUE => *hue = fx.min(0.9999), _ => *alpha = fx } }
        d.mix(); self.all = true;
    }
    pub fn ask_wheel(&mut self, by: i32) { if let Some(Dialog { pop: Pop::Icons { top, tall, .. }, .. }) = &mut self.dialog { *top = (*top - by).clamp(0, *tall); self.all = true; } }
    pub fn ask_tip(&self, p: u32) -> Option<String> {
        let d = self.dialog.as_ref()?;
        if (PROC..CELL).contains(&p) { let i = (p - PROC) as usize; return if i < MOST { d.procs.get(i).map(|p| p.tip.clone()).filter(|t| !t.is_empty()) } else { Some(d.procs.iter().skip(MOST).map(|p| if p.tip.is_empty() { p.name.as_str() } else { &p.tip }).collect::<Vec<_>>().join(", ")) }; }
        Some(match p { ICON if d.icon.as_ref()?.0 == Kind::Glyph => "Choose an icon".into(), ICON => "Choose a picture".into(), CLEAR => "Remove icon".into(), SWATCH => "None".into(), SWATCH..OWN if matches!(d.act, Act::Tint("bg" | "fg")) => swatches(&d.act, self.dark())[(p - SWATCH) as usize].into(), SWATCH..OWN => ["", "Red", "Orange", "Yellow", "Green", "Blue", "Purple", "Pink"].get((p - SWATCH) as usize)?.to_string(), OWN => "Custom color…".into(),
            CELL.. => { let Pop::Icons { list, .. } = &d.pop else { return None }; icons::all()[*list.get((p - CELL) as usize)?].0.clone() } _ => return None })
    }
    /// The system's dialog answered; where it has none, the file's path is asked for here.
    pub fn file_came(&mut self, what: File, r: Result<Vec<std::path::PathBuf>, ()>) {
        match (r, &what) {
            // It hears of none, too: until then it takes no other click on its button.
            (Ok(l), File::Page(t, _)) => self.web.say(t, "files", json!({ "files": l.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>() })), (Ok(l), File::Attach(t)) if !l.is_empty() => { let t = t.clone(); self.all = true; self.chat_attach(&t, l) }
            (Ok(l), _) => for p in l { self.filed(what.clone(), &p) },
            (Err(()), _) => { let under = self.dialog.take().map(Box::new); self.ask_line(Dialog { hold: match &what { File::Theme => "/home/me/theme.json", File::Font => "/home/me/font.ttf", File::Folder | File::Project | File::Move(_) | File::ChatDir(_) => "/home/me/projects", File::Page(_, w) if w.folder => "/home/me/projects", File::Page(..) | File::Attach(_) => "/home/me/file.txt", _ => "/home/me/picture.png" }, need: true, under, hint: "Install zenity or kdialog to choose it in a window".into(), ..Dialog::line(match &what { File::Theme => "Theme file", File::Font => "Font file", File::Folder | File::Project | File::Move(_) | File::ChatDir(_) => "Folder", File::Page(_, w) if w.folder => "Folder", File::Page(..) | File::Attach(_) => "File", _ => "Picture file" }, "", Act::Path(what)) }); }
        }
    }
    /// A theme of the user's: checked, and kept with the app's settings under a name that is free.
    pub fn import_theme(&mut self, p: &std::path::Path) -> Result<String, String> {
        let v: Value = std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).ok_or("This file isn't a theme: it has to be JSON")?;
        let colour = |v: &Value| v.as_str().is_some_and(|s| s.strip_prefix('#').is_some_and(|h| matches!(h.len(), 6 | 8) && h.bytes().all(|c| c.is_ascii_hexdigit())));
        if !colour(&v["bg"]) || !colour(&v["fg"]) || !v["palette"].as_array().is_some_and(|l| l.len() == 16 && l.iter().all(colour)) { return Err("Use a theme JSON with bg, fg, and 16 palette colors in hex format (#RRGGBB).".into()); }
        for k in ["cursor", "selection"] { if !v[k].is_null() && !colour(&v[k]) { return Err(format!("Invalid {k} color. Use hex format (#RRGGBB).")); } }
        let mut ui = json!({});
        for k in ["accent", "border", "multiSelect", "tabActiveBg", "tabHoverBg", "dimText", "mutedText", "sidebarBg", "surfaceBg", "hoverBg", "activeBg"] { let c = &v["ui"][k]; if c.is_null() { continue; } if !colour(c) { return Err(format!("Invalid {k} color. Use hex format (#RRGGBB).")); } ui[k] = c.clone(); }
        let text = |k: &str| v[k].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        let base = text("name").or(text("label")).unwrap_or_else(|| p.file_stem().map_or("Imported theme".into(), |s| s.to_string_lossy().into())).replace(['/', '\\', '\0', ':', '*', '?', '"', '<', '>', '|'], "-");
        let d = tv_core::util::config_dir().join("themes"); let own = crate::theme::Theme::list();
        let name = (1..).map(|n| if n == 1 { base.clone() } else { format!("{base} ({n})") }).find(|n| own[n].is_null() && !d.join(format!("{n}.json")).exists()).unwrap();
        let or = |k: &str, e: &Value| if v[k].is_null() { e.clone() } else { v[k].clone() };
        let t = json!({ "label": name, "bg": v["bg"], "fg": v["fg"], "cursor": or("cursor", &v["fg"]), "selection": or("selection", &v["bg"]), "palette": v["palette"], "swatches": [v["bg"], v["fg"], if ui["accent"].is_null() { &v["palette"][4] } else { &ui["accent"] }], "ui": ui, "_custom": true });
        let _ = std::fs::create_dir_all(&d);
        if !tv_core::config::write_text(&d.join(format!("{name}.json")), &serde_json::to_string_pretty(&t).unwrap()) { return Err("Could not save the theme".into()); }
        self.choose("theme", json!(name)); Ok(format!("“{name}” imported and selected."))
    }
    /// A font of the user's: it stays in the saved state, as the original keeps it.
    pub fn import_font(&mut self, p: &std::path::Path) -> Result<(), String> {
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default(); let format = match ext.as_str() { "ttf" => "truetype", "otf" => "opentype", "woff" => "woff", "woff2" => "woff2", _ => return Err("Fonts are TTF, OTF, WOFF or WOFF2 files".into()) };
        let b = std::fs::read(p).map_err(|e| e.to_string())?; if crate::font::plain(b.clone()).is_none() { return Err("This font can't be read".into()); }
        let name = p.file_stem().map_or(String::new(), |s| s.to_string_lossy().into_owned()); let mut f = self.set["customFonts"].clone(); if !f.is_object() { f = json!({}); }
        f[&name] = json!({ "name": name, "dataUrl": format!("data:font/{ext};base64,{}", tv_core::util::b64(&b)), "format": format });
        self.choose("customFonts", f); Ok(())
    }
    /// A file came from the system's dialog, or its path was typed.
    pub fn filed(&mut self, what: File, p: &std::path::Path) {
        self.all = true;
        match what {
            File::Icon => match (crate::pics::address(p, 64), &mut self.dialog) { (Some(s), Some(d)) if d.icon.is_some() => d.icon = Some((Kind::Picture, json!(s))), (None, _) => self.say("This file isn't a picture"), _ => {} },
            File::Theme => { let e = match self.import_theme(p) { Ok(n) => format!("ok:{n}"), Err(e) => e }; self.sheet(|s, a| s.did(a, &format!("theme:{e}"))); }
            File::Font => if let Err(e) = self.import_font(p) { self.say(&e); },
            File::Folder => { self.choose("defaultTerminalPath", json!(p.to_string_lossy())); self.sheet(|s, a| s.did(a, "folder")); }
            File::Attach(t) => self.chat_attach(&t, vec![p.to_path_buf()]), File::Project => { self.chat_in(Some(p.to_string_lossy().into_owned())); } File::Move(t) => self.move_thread(&t, &p.to_string_lossy()), File::ChatDir(t) => self.chat_act(&t, &format!("cwd:{}", p.to_string_lossy())),
            File::Page(t, _) => self.web.say(&t, "files", json!({ "files": [p.to_string_lossy()] })),
            w => self.back_file(w, p),
        }
    }
}

pub fn paint(a: &mut App, cv: &mut Canvas) {
    let Some(mut d) = a.dialog.take() else { return };
    let (t, k, (w, h)) = (a.theme.clone(), a.scale, a.size);
    let z = |v: f32| (v * k).round() as i32; let one = z(1.0).max(1);
    let edge = mix(t.bg, t.fg, 0.14);
    cv.shade(Rect::new(0, 0, w, h), 0, 0.5);
    a.hits.push((Rect::new(0, 0, w, h), Hit::Outside));
    let (dw, side) = if d.title.is_some() { (z(420.0), 18.0) } else { (z(440.0), 16.0) };
    let dw = dw.min(w - z(16.0)).max(z(120.0));
    let line = d.title.is_some() && d.field.is_some(); // a question with a line to write on under it
    let mut lines: Vec<_> = if d.field.is_some() && !line { vec![] } else { d.label.split('\n').flat_map(|l| wrap(cv, l, dw - z(2.0 * side), 13.0 * k)).collect() }; if line && d.label.is_empty() { lines.clear(); }
    let most = ((h - z(260.0)) / z(20.0)).max(2) as usize; if lines.len() > most { lines.truncate(most); lines.last_mut().unwrap().push(("…".into(), false)); }
    let tail = if d.tail.is_empty() { vec![] } else { wrap(cv, &d.tail, dw - z(2.0 * side), 13.0 * k) };
    // The chips, in rows: where each lies from the first one's corner.
    let room = dw - z(2.0 * side); let mut chips: Vec<(Rect, String, String)> = vec![]; { let (mut x, mut y) = (0, 0); let more = d.procs.len().saturating_sub(MOST);
        for (name, meta) in d.procs.iter().take(MOST).map(|p| (p.name.clone(), p.meta.clone())).chain((more > 0).then(|| (format!("+{more}"), String::new()))) {
            let plain = chips.len() == MOST; let m = if meta.is_empty() { 0 } else { z(6.6 * meta.chars().count() as f32) + z(5.0) }; let n = (z(if plain { 16.0 } else { 33.0 }) + cv.width(&name, REGULAR, 12.0 * k) + m).min(room);
            if x > 0 && x + n > room { x = 0; y += z(30.0); } chips.push((Rect::new(x, y, n, z(24.0)), name, meta)); x += n + z(6.0);
        } }
    let block = chips.last().map_or(0, |c| c.0.y + c.0.h + z(16.0));
    let top = if d.title.is_some() { block + z(20.0 * tail.len() as f32) } else { 0 } + z(match (&d.title, &d.field) { (Some(_), _) => 18.0 + 26.0 + 16.0 + 20.0 * lines.len() as f32, (_, Some(_)) => 52.0, _ => 32.0 + 20.0 * lines.len() as f32 }) + if line { z(42.0) } else { 0 } + one;
    let body = top + if d.color.is_some() { z(73.0) } else { 0 };
    let r = Rect::new((w - dw) / 2, (h - body - z(45.0) + 1) / 2, dw, body + z(45.0));
    a.hits.push((r, Hit::Inside));
     cv.round(r, 19.0 * k, t.surface, 1.0, 4.0);
    let was = cv.clip; cv.clip = Rect { h: body, ..r }.cut(&was); cv.round(r, 19.0 * k, t.bg, 1.0, 4.0); cv.clip = was;
    cv.fill(Rect::new(r.x, r.y + body, r.w, one), t.line); if body > top { cv.fill(Rect::new(r.x, r.y + top, r.w, one), t.line); } cv.frame(r, 19.0 * k, k, edge);
    let mut x = r.x + z(side) + if d.field.is_some() && !line { one } else { 0 };
    let mut under = Rect::default();
    if let Some(f) = d.field.as_ref().filter(|_| !line) {
        if let Some((kind, v)) = &d.icon {
            let b = Rect::new(x, r.y + z(12.0), z(30.0), z(30.0)); under = b;
            let hot = matches!(a.hover, Hit::Ask(ICON | CLEAR));
            cv.round(b, 16.0 * k, t.hover, 1.0, 4.0); if hot { cv.frame(b, 16.0 * k, k, t.muted); }
            let (cx, cy) = (b.x as f32 + 15.0 * k, b.y as f32 + 15.0 * k);
            let some = glyph(v).is_some() || v.as_str().is_some_and(|s| !s.is_empty());
            a.hits.push((b, Hit::Ask(ICON)));
            if let Some(g) = glyph(v) { cv.icon(cx, cy, g, 18.0 * k, t.fg, false); }
            else if let Some(p) = a.pics.get(v, b.w, b.h) { cv.picture(b, p, 11.0 * k, 4.0, 1.0); }
            else { cv.icon(cx, cy, icon(if *kind == Kind::Glyph { "shapes" } else { "image" }), 16.0 * k, t.dim, false); }
            if some { let c = Rect::new(b.x + b.w - z(9.0), b.y - z(6.0), z(15.0), z(15.0)); cv.round(c, 7.5 * k, t.bg, 1.0, 2.0); cv.ring(c, k, t.border); cv.icon(c.x as f32 + 7.5 * k, c.y as f32 + 7.5 * k, crate::app::CLOSE, 9.0 * k, if a.hover == Hit::Ask(CLEAR) { t.fg } else { t.muted }, false); a.hits.push((c, Hit::Ask(CLEAR))); }
            x += z(42.0);
        }
        let mw = if d.mark != 0 { z(18.0) } else { 0 };
        let lw = cv.width(&d.label, MEDIUM, 12.0 * k) + z(16.0) + mw; cv.round(Rect::new(x, r.y + z(15.0), lw, z(24.0)), 10.0 * k, t.hover, 1.0, 4.0);
        if d.mark != 0 { cv.icon(x as f32 + 14.0 * k, r.y as f32 + 27.0 * k, d.mark, 13.0 * k, t.muted, false); }
        cv.text(x + z(8.0) + mw, r.y + z(31.2), &d.label, MEDIUM, 12.0 * k, t.muted); x += lw + z(12.0);
        if f.text.is_empty() && !d.hold.is_empty() { cv.text(x, r.y + z(31.4), d.hold, REGULAR, 14.0 * k, t.dim); }
        field(cv, f, x, r.y + z(31.4), r.x + r.w - x - z(16.0), 14.0 * k, &t, k);
    }
    let mut own = Rect::default();
    if let Some(c) = &d.color {
        let y = r.y + top;
        cv.text(r.x + one + z(16.0), y + z(24.4), if matches!(d.act, Act::Tint(_)) { "Without one: the theme's own" } else { "Tab color" }, MEDIUM, 12.0 * k, t.muted);
        let ready = swatches(&d.act, a.dark()); let set = ready.iter().position(|s| s == c);
        for i in 0..9u32 {
            let b = Rect::new(r.x + one + z(16.0 + 32.0 * i as f32), y + z(37.0), z(24.0), z(24.0)); let part = SWATCH + i;
            let on = set.map_or(8, |s| s as u32) == i;
            if on && i != 0 { cv.round(b.inset(-z(4.0)), 16.0 * k, t.accent, 1.0, 2.0); cv.round(b.inset(-z(2.0)), 14.0 * k, t.bg, 1.0, 2.0); }
            let (cx, cy) = (b.x as f32 + 12.0 * k, b.y as f32 + 12.0 * k);
            if i == 8 && !on { cv.wheel(cx, cy, 12.0 * k, |f| WHEEL.windows(2).nth((f * 8.0) as usize).map_or(WHEEL[0], |p| mix(p[0], p[1], f * 8.0 % 1.0))); cv.text(b.x + z(9.0), b.y + z(17.0), "+", REGULAR, 11.0 * k, mix(0xc8c8c8, t.muted, 0.5)); cv.text(b.x + z(9.0), b.y + z(16.0), "+", REGULAR, 11.0 * k, t.muted); }
            else { cv.round(b, 12.0 * k, if i == 8 { hex(c).unwrap_or(t.bg) } else { hex(ready[i as usize]).unwrap_or(t.bg) }, 1.0, 2.0); if matches!(d.act, Act::Tint("bg" | "fg")) { cv.ring(b, k, mix(t.bg, t.fg, 0.25)); } }
            if i == 0 { cv.ring(b, k, t.border); cv.icon(cx, cy, crate::app::CLOSE, 11.0 * k, t.muted, false); }
            if a.hover == Hit::Ask(part) && (!on || i == 0) { cv.ring(b, k, t.muted); }
            if i == 8 { own = b; }
            a.hits.push((b, Hit::Ask(part)));
        }
    }
    let mut y = r.y + one + z(16.0);
    if let Some(l) = &d.title { y += z(2.0); cv.icon(x as f32 + 8.0 * k, y as f32 + 10.0 * k, if d.mark != 0 { d.mark } else { WARN }, 16.0 * k, if d.mark != 0 { t.muted } else { t.error }, false); cv.text(x + z(24.0), y + z(15.0), l, SEMIBOLD, 14.0 * k, t.fg); y += z(26.0); }
    let mut rows = |cv: &mut Canvas, y: &mut i32, l: Vec<Vec<(String, bool)>>| for l in l { let mut x = x; for (word, strong) in l { x += cv.text(x, *y + z(13.9), &word, if strong { MEDIUM } else { REGULAR }, 13.0 * k, if strong || d.title.is_none() { t.fg } else { t.muted }); } *y += z(20.0); };
    rows(cv, &mut y, lines);
    if let Some(f) = d.field.as_ref().filter(|_| line) { let b = Rect::new(x, y + z(8.0), r.w - z(2.0 * side), z(34.0)); cv.round(b, 12.0 * k, t.surface, 1.0, 4.0); cv.frame(b, 12.0 * k, k, t.accent); field(cv, f, b.x + z(12.0), b.y + z(21.8), b.w - z(24.0), 13.0 * k, &t, k); y += z(42.0); }
    let from = y + z(8.0); y += block;
    for (i, (c, name, meta)) in chips.iter().enumerate() {
        let b = Rect { x: x + c.x, y: from + c.y, ..*c }; cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); cv.frame(b, 10.0 * k, k, t.line); let mut x = b.x + z(8.0);
        if let Some(p) = d.procs.get(i).filter(|_| i < MOST) { let c = p.agent.unwrap_or(t.muted); match a.logos.get(&p.bin, z(12.0)) { Some(l) => cv.logo(x, b.y + z(6.0), z(12.0), l, c), None => cv.icon(x as f32 + 6.0 * k, b.y as f32 + 12.0 * k, icon("terminal-window"), 12.0 * k, c, false) } x += z(17.0); }
        let m = if meta.is_empty() { 0 } else { z(6.6 * meta.chars().count() as f32) + z(5.0) }; let n = b.x + b.w - z(8.0) - m - x; cv.fit(x, b.y + z(16.2), n + one, name, REGULAR, 12.0 * k, if i < MOST { t.fg } else { t.muted });
        if m > 0 { cv.mono(b.x + b.w - z(8.0) - m + z(5.0), b.y + z(16.0), m, meta, 11.0 * k, t.dim); } a.hits.push((b, Hit::Ask(PROC + i as u32)));
    }
    rows(cv, &mut y, tail);
    let (mut right, y) = (r.x + r.w - z(12.0), r.y + body + one + z(10.0));
    for (l, hit) in [(d.ok, Hit::Ok), ("Cancel", Hit::Cancel)] {
        if d.lone && hit == Hit::Cancel { continue; }
        let (hot, ok) = (a.hover == hit, hit == Hit::Ok);
        let bw = cv.width(l, MEDIUM, 13.0 * k) + z(22.0); let b = Rect::new(right - bw, y, bw, z(24.0));
        let (mut fill, mut line, mut c) = match (ok, d.danger) { (false, _) => (if hot { t.hover } else { t.surface }, t.border, t.fg), (true, false) => { let f = if hot { mix(t.accent, 0xffffff, 0.15) } else { t.accent }; (f, f, 0x0d1017) }, _ => (mix(t.surface, t.error, if hot { 0.16 } else { 0.08 }), mix(t.surface, t.error, if hot { 0.65 } else { 0.4 }), t.error) };
        if ok && !d.can() { for v in [&mut fill, &mut line, &mut c] { *v = mix(t.surface, *v, 0.45); } }
        if a.keyed && d.field.is_none() && ok == d.ready { cv.round(b.inset(-z(4.0)), 14.0 * k, mix(t.surface, if d.danger && ok { t.error } else { t.accent }, 0.6), 1.0, 4.0); cv.round(b.inset(-z(2.0)), 12.0 * k, t.surface, 1.0, 4.0); }
        cv.round(b, 10.0 * k, fill, 1.0, 4.0); cv.frame(b, 10.0 * k, k, line); cv.text(b.x + z(11.0), b.y + z(16.4), l, MEDIUM, 13.0 * k, c);
        a.hits.push((b, hit)); right -= bw + z(8.0);
    }
    if let Some((_, on)) = d.again {
        let l = if matches!(d.act, Act::PageSaid) { "No more from this page" } else { "Don't ask again" }; let b = Rect::new(r.x + z(16.0), y + z(5.0), z(14.0), z(14.0)); let all = Rect::new(b.x - z(4.0), y, z(30.0) + cv.width(l, REGULAR, 12.0 * k), z(24.0)); let hot = a.hover == Hit::Ask(AGAIN);
        tv_ui::Look::new(t.clone(), k).check(cv, b, on as u8 as f32, false, tv_ui::State { hot: hot as u8 as f32, ..Default::default() }); cv.text(b.x + z(22.0), y + z(16.2), l, REGULAR, 12.0 * k, if hot { t.fg } else { t.dim }); a.hits.push((all, Hit::Ask(AGAIN)));
    }
    if !d.hint.is_empty() { cv.fit(r.x + z(16.0), y + z(16.6), right - r.x - z(24.0), &d.hint, REGULAR, 12.0 * k, t.dim); }
    let now = d.icon.as_ref().and_then(|i| i.1["lucide"].as_str()).map(str::to_owned);
    match &mut d.pop {
        Pop::None => {}
        Pop::Icons { field: f, top, list, tall } => {
            let (pw, ph) = (z(316.0), if list.is_empty() { z(86.0) } else { z(294.0) });
            let mut y = under.y + under.h + z(6.0); if y + ph > h - z(8.0) { y = (under.y - z(6.0) - ph).max(z(8.0).min(h - ph)); }
            let p = Rect::new(under.x.min(w - pw - z(8.0)).max(z(8.0)), y, pw, ph);
            a.hits.push((p, Hit::Ask(GROUND)));
            cv.shadow(p, 10.0 * k, 24.0 * k, z(8.0), 0.33); cv.round(p, 10.0 * k, t.bg, 1.0, 4.0); cv.frame(p, 10.0 * k, k, t.border);
            let s = Rect::new(p.x + one + z(4.0), p.y + one + z(4.0), pw - 2 * (one + z(4.0)), z(32.0));
            let on = !f.off.get(); if on { cv.frame(s.inset(-z(3.0)), 13.0 * k, 3.0 * k, mix(t.bg, t.accent, 0.22)); } cv.round(s, 10.0 * k, t.sidebar, 1.0, 4.0); cv.frame(s, 10.0 * k, k, if on { t.accent } else { t.border });
            cv.icon(s.x as f32 + 17.0 * k, s.y as f32 + 16.0 * k, SEARCH, 14.0 * k, t.muted, false);
            if f.text.is_empty() { cv.text(s.x + z(33.0), s.y + z(20.6), "Search icons", REGULAR, 13.0 * k, t.dim); }
            field(cv, f, s.x + z(33.0), s.y + z(20.6), s.w - z(43.0), 13.0 * k, &t, k); a.hits.push((s, Hit::Ask(FIND)));
            let g = Rect::new(s.x, s.y + s.h + z(4.0), s.w, z(248.0));
            if list.is_empty() { let l = "No icons match"; let lw = cv.width(l, REGULAR, 12.0 * k); cv.text(p.x + (pw - lw) / 2, g.y + z(26.0), l, REGULAR, 12.0 * k, t.dim); }
            else {
                *tall = (list.len() as i32 + 7) / 8 * z(38.0) - z(2.0) - g.h; *tall = (*tall).max(0); *top = (*top).clamp(0, *tall);
                let was = cv.clip; cv.clip = g.cut(&was); let (step, cell) = ((g.w - z(6.0) + z(2.0)) as f32 / 8.0, (g.w - z(6.0) + z(2.0)) / 8 - z(2.0));
                let first = (*top / z(38.0)) as usize * 8;
                for (n, i) in list.iter().enumerate().skip(first).take(72) {
                    let (name, c) = &icons::all()[*i]; let b = Rect::new(g.x + (step * (n % 8) as f32).round() as i32, g.y + (n / 8) as i32 * z(38.0) - *top, cell, z(36.0));
                    if b.y > g.y + g.h { break; }
                    let on = a.hover == Hit::Ask(CELL + n as u32) || now.as_ref() == Some(name);
                    if on { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } cv.icon(b.x as f32 + b.w as f32 / 2.0, b.y as f32 + 18.0 * k, *c, 16.0 * k, if on { t.fg } else { t.muted }, false);
                    a.hits.push((b.cut(&cv.clip), Hit::Ask(CELL + n as u32)));
                }
                cv.clip = was;
                cv.bar(g, *top, *tall, k, t.fg);
            }
        }
        Pop::Color { hue, sat, val, alpha, field: f } => {
            let (pw, ph) = (z(200.0), z(220.0));
            let mut y = own.y + own.h + z(9.0); if y + ph > h - z(8.0) { y = (own.y - z(9.0) - ph).max(0); }
            let p = Rect::new((own.x - z(85.0)).min(w - pw - z(8.0)).max(z(8.0)), y, pw, ph);
            a.hits.push((p, Hit::Ask(GROUND)));
            cv.shadow(p, 0.0, 20.0 * k, z(5.0), 0.4); cv.fill(p, t.border); cv.fill(p.inset(one), t.sidebar);
            let g = Rect::new(p.x + one, p.y + one, pw - 2 * one, z(100.0)); let full = rgb(*hue, 1.0, 1.0);
            cv.each(g, |x, y| { let (s, v) = (x as f32 / (g.w - 1).max(1) as f32, 1.0 - y as f32 / (g.h - 1).max(1) as f32); mix(0, mix(0xffffff, full, s), v) }); a.hits.push((g, Hit::Ask(SHADE)));
            let (mx, my) = (g.x + (g.w as f32 * *sat) as i32, g.y + (g.h as f32 * (1.0 - *val)) as i32); let c = rgb(*hue, *sat, *val);
            let was = cv.clip; cv.clip = Rect { y: g.y - z(6.0), h: g.h + z(12.0), ..p }.cut(&was); let m = Rect::new(mx - z(6.0), my - z(6.0), z(12.0), z(12.0)); cv.fill(m, 0xffffff); cv.fill(m.inset(one), c); cv.clip = was;
            let bar = |y: f32| Rect::new(p.x + z(21.0), p.y + z(y), pw - z(42.0), z(8.0));
            let (b1, b2) = (bar(121.0), bar(139.0));
            cv.each(b1, |x, _| rgb(x as f32 / b1.w as f32, 1.0, 1.0));
            let q = z(4.0).max(1); let ground = t.sidebar; cv.each(b2, |x, y| mix(if (x / q + y / q) % 2 == 0 { 0x888888 } else { ground }, c, x as f32 / b2.w as f32));
            for (b, v, c, part) in [(b1, *hue, full, HUE), (b2, *alpha, c, ALPHA)] { let m = Rect::new(b.x + (b.w as f32 * v) as i32 - z(8.0), b.y - z(4.0), z(16.0), z(16.0)); cv.fill(m, 0xffffff); cv.fill(m.inset(2 * one), c); a.hits.push((Rect::new(b.x - z(8.0), b.y - z(4.0), b.w + z(16.0), z(16.0)), Hit::Ask(part))); }
            let q = Rect::new(p.x + z(21.0), p.y + z(167.0), z(32.0), z(32.0)); cv.fill(q, if a.hover == Hit::Ask(DONE) { t.hover } else { t.border }); cv.icon(q.x as f32 + 16.0 * k, q.y as f32 + 16.0 * k, crate::app::CHECK, 14.0 * k, t.fg, false); a.hits.push((q, Hit::Ask(DONE)));
            let b = Rect::new(p.x + z(61.0), q.y, z(118.0), z(32.0)); cv.fill(b, t.accent); cv.fill(b.inset(one), t.surface); let tw = cv.width(&f.text, REGULAR, 13.0 * k);
            field(cv, f, b.x + ((b.w - tw) / 2).max(z(6.0)), b.y + z(20.6), b.w - z(12.0), 13.0 * k, &t, k); a.hits.push((b, Hit::Ask(HEX)));
        }
    }
    a.dialog = Some(d);
}
const WHEEL: [Rgb; 9] = [0xf38ba8, 0xfab387, 0xf9e2af, 0xa6e3a1, 0x89dceb, 0x89b4fa, 0xcba6f7, 0xf5c2e7, 0xf38ba8];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colours() { for c in [0u32, 0xffffff, 0x89b4fa, 0xff0000, 0x00ff01, 0x123456, 0xf38ba8, 0x808080] { let (h, s, v) = hsv(c); assert_eq!(rgb(h, s, v), c, "{c:06x}"); } assert_eq!((code(0.0, 1.0, 1.0, 1.0), code(0.0, 1.0, 1.0, 0.5)), ("#ff0000".into(), "#ff000080".into())); }
    #[test]
    fn names() { let l = icons::all(); assert!(l.len() > 2000 && l.windows(2).all(|p| p[0].0 < p[1].0) && l.iter().any(|n| n.0 == "rocket")); }
}
