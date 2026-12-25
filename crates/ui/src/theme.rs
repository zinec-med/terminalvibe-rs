//! Colours: the original's themes, and what its style sheet derives from them.
use serde_json::Value;

pub type Rgb = u32; // 0xRRGGBB
#[derive(Clone, PartialEq)]
pub struct Theme {
    pub bg: Rgb, pub fg: Rgb, pub cursor: Rgb, pub selection: Rgb, pub palette: [Rgb; 16],
    pub accent: Rgb, pub muted: Rgb, pub dim: Rgb, pub border: Rgb, pub sidebar: Rgb, pub surface: Rgb, pub hover: Rgb, pub active: Rgb, pub line: Rgb, pub line_side: Rgb,
    pub error: Rgb,
}
pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let f = |s: u32| { let (x, y) = ((a >> s & 255) as f32, (b >> s & 255) as f32); ((x + (y - x) * t).round() as u32) << s };
    f(16) | f(8) | f(0)
}
pub fn hex(s: &str) -> Option<Rgb> { let h = s.trim().strip_prefix('#')?; if !h.is_ascii() || h.len() < 6 { return None; } u32::from_str_radix(&h[..6], 16).ok() }
fn luminance(c: Rgb) -> f32 {
    let f = |s: u32| { let v = (c >> s & 255) as f32 / 255.0; if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } };
    f(16) * 0.2126 + f(8) * 0.7152 + f(0) * 0.0722
}
pub fn dark(c: Rgb) -> bool { luminance(c) < 0.4 }
fn contrast(a: Rgb, b: Rgb) -> f32 { let (a, b) = (luminance(a), luminance(b)); (a.max(b) + 0.05) / (a.min(b) + 0.05) }

impl Theme {
    /// One that comes with this library: "graphite" and the others of `Theme::names`.
    pub fn named(name: &str, dark: bool) -> Theme { let own = Self::list(); Theme::from_json(if own[name]["bg"].is_string() { &own[name] } else { &own["graphite"] }, dark) }
    pub fn names() -> Vec<&'static str> { Self::list().as_object().into_iter().flatten().map(|t| t.0.as_str()).collect() }
    /// All that come with it, as they are written down.
    pub fn list() -> &'static Value { static L: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| serde_json::from_str(include_str!("../assets/themes.json")).unwrap()); &L }
    /// From "bg", "fg", "palette" and "ui": a theme made for the dark is turned into a light one when `dark` is false, and the other way round.
    pub fn from_json(t: &Value, dark: bool) -> Theme {
        let c = |v: &Value| v.as_str().and_then(hex);
        let (mut bg, mut fg) = (c(&t["bg"]).unwrap_or(0x0d1017), c(&t["fg"]).unwrap_or(0xe8ecf4));
        let mut palette: [Rgb; 16] = std::array::from_fn(|i| c(&t["palette"][i]).unwrap_or(fg));
        let ui = |k: &str| c(&t["ui"][k]);
        let mut accent = ui("accent").unwrap_or(palette[4]);
        let (mut cursor, mut selection) = (c(&t["cursor"]).unwrap_or(fg), c(&t["selection"]).unwrap_or(0x273249));
        let foreign = (luminance(bg) < 0.4) != dark;
        let (mut muted, mut dim, mut border) = (ui("mutedText"), ui("dimText"), ui("border"));
        if foreign {
            (bg, fg) = if dark { (0x10131a, 0xe8ecf4) } else { (0xf7f8fb, 0x202432) };
            let readable = |c: Rgb, ratio: f32| (0..=20).map(|i| mix(c, fg, i as f32 / 20.0)).find(|c| contrast(*c, bg) >= ratio).unwrap_or(fg);
            accent = readable(accent, 4.5);
            for p in &mut palette { *p = readable(*p, 3.0); }
            (cursor, selection) = (accent, if dark { 0x303b55 } else { 0xd8dff5 });
            (muted, dim, border) = if dark { (Some(0xa0a9bb), Some(0x8994a8), Some(0x2a3240)) } else { (Some(0x505b70), Some(0x667085), Some(0xd9dde6)) };
        }
        let ui = |k: &str| if foreign { None } else { ui(k) };
        let border = border.unwrap_or(if dark { 0x2a3240 } else { 0xd9dde6 });
        let sidebar = ui("sidebarBg").unwrap_or(mix(bg, fg, 0.03));
        let error = if dark { 0xf07882 } else { 0xb52c42 };
        Theme {
            bg, fg, cursor, selection, palette, accent, border, sidebar, error,
            muted: muted.unwrap_or(if dark { 0xa0a9bb } else { 0x505b70 }), dim: dim.unwrap_or(if dark { 0x707b90 } else { 0x667085 }),
            surface: ui("surfaceBg").unwrap_or(mix(bg, fg, 0.06)), hover: ui("hoverBg").unwrap_or(mix(bg, fg, 0.10)), active: ui("activeBg").unwrap_or(mix(bg, accent, 0.14)),
            line: mix(bg, border, 0.65), line_side: mix(sidebar, border, 0.65),
        }
    }
    /// The same with colours of the user's own: what is made from them goes along.
    pub fn tinted(mut self, bg: Option<Rgb>, fg: Option<Rgb>, accent: Option<Rgb>) -> Theme {
        if bg.is_none() && fg.is_none() && accent.is_none() { return self; }
        if let Some(c) = accent { (self.cursor, self.accent) = (c, c); }
        if let Some(c) = fg { if self.cursor == self.fg { self.cursor = c; } self.fg = c; }
        if bg.is_some() || fg.is_some() {
            self.bg = bg.unwrap_or(self.bg); let (b, f) = (self.bg, self.fg);
            // Quieter words stay readable on whatever ground was chosen.
            let quiet = |ratio: f32| (0..=20).rev().map(|i| mix(f, b, i as f32 / 20.0)).find(|c| contrast(*c, b) >= ratio).unwrap_or(f);
            (self.muted, self.dim) = (quiet(6.0), quiet(4.0)); self.border = mix(b, f, 0.14); self.sidebar = mix(b, f, 0.03); self.surface = mix(b, f, 0.06); self.hover = mix(b, f, 0.10);
            self.line = mix(b, self.border, 0.65); self.line_side = mix(self.sidebar, self.border, 0.65); self.error = if dark(b) { 0xf07882 } else { 0xb52c42 };
        }
        self.active = mix(self.bg, self.accent, 0.14); self.selection = mix(self.bg, self.accent, 0.28); self
    }
    /// As a file of its own, the way the others are written down.
    pub fn to_json(&self, label: &str) -> Value {
        let h = |c: Rgb| format!("#{c:06x}");
        serde_json::json!({ "label": label, "bg": h(self.bg), "fg": h(self.fg), "cursor": h(self.cursor), "selection": h(self.selection), "palette": self.palette.map(h), "swatches": [h(self.bg), h(self.fg), h(self.accent)], "_custom": true,
            "ui": { "accent": h(self.accent), "border": h(self.border), "dimText": h(self.dim), "mutedText": h(self.muted), "sidebarBg": h(self.sidebar), "surfaceBg": h(self.surface), "hoverBg": h(self.hover), "activeBg": h(self.active) } })
    }
    /// One of the terminal's 256 colours.
    pub fn index(&self, i: u8) -> Rgb {
        match i {
            0..16 => self.palette[i as usize],
            16..232 => { let i = i as u32 - 16; let f = |v: u32| if v == 0 { 0 } else { v * 40 + 55 }; f(i / 36) << 16 | f(i / 6 % 6) << 8 | f(i % 6) }
            _ => (i as u32 - 232) * 10 * 0x010101 + 0x080808,
        }
    }
}
