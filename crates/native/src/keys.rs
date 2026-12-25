//! What a key means to a program in a terminal, as xterm says it.
use alacritty_terminal::term::TermMode;
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

pub fn bytes(e: &KeyEvent, m: ModifiersState, mode: TermMode) -> Option<Vec<u8>> {
    let (shift, ctrl, alt) = (m.shift_key(), m.control_key(), m.alt_key());
    let n = 1 + shift as u8 + 2 * alt as u8 + 4 * ctrl as u8;
    let esc = |b: &[u8]| { let mut v = if alt { vec![27] } else { vec![] }; v.extend(b); Some(v) };
    let app = mode.contains(TermMode::APP_CURSOR);
    let cur = |c: char| Some(if n > 1 { format!("\x1b[1;{n}{c}") } else if app { format!("\x1bO{c}") } else { format!("\x1b[{c}") }.into_bytes());
    let tilde = |k: u8| Some(if n > 1 { format!("\x1b[{k};{n}~") } else { format!("\x1b[{k}~") }.into_bytes());
    let f = |c: char| Some(if n > 1 { format!("\x1b[1;{n}{c}") } else { format!("\x1bO{c}") }.into_bytes());
    if let Key::Named(k) = &e.logical_key {
        return match k {
            NamedKey::Enter => esc(b"\r"), NamedKey::Backspace => esc(if ctrl { b"\x08" } else { b"\x7f" }), NamedKey::Escape => esc(b"\x1b"),
            NamedKey::Tab => if shift { Some(b"\x1b[Z".into()) } else { esc(b"\t") },
            NamedKey::Space => esc(if ctrl { b"\0" } else { b" " }),
            NamedKey::ArrowUp => cur('A'), NamedKey::ArrowDown => cur('B'), NamedKey::ArrowRight => cur('C'), NamedKey::ArrowLeft => cur('D'), NamedKey::Home => cur('H'), NamedKey::End => cur('F'),
            NamedKey::Insert => tilde(2), NamedKey::Delete => tilde(3), NamedKey::PageUp => tilde(5), NamedKey::PageDown => tilde(6),
            NamedKey::F1 => f('P'), NamedKey::F2 => f('Q'), NamedKey::F3 => f('R'), NamedKey::F4 => f('S'),
            NamedKey::F5 => tilde(15), NamedKey::F6 => tilde(17), NamedKey::F7 => tilde(18), NamedKey::F8 => tilde(19), NamedKey::F9 => tilde(20), NamedKey::F10 => tilde(21), NamedKey::F11 => tilde(23), NamedKey::F12 => tilde(24),
            _ => None,
        };
    }
    if m.super_key() { return None; }
    if ctrl {
        let k = match e.key_without_modifiers() { Key::Character(c) => c.chars().next()?, _ => return None };
        let shown = match &e.logical_key { Key::Character(c) => c.chars().next(), _ => None };
        // AltGr counts as Ctrl+Alt on some systems: what it types goes in as it is.
        for k in [k.to_ascii_lowercase(), shown.unwrap_or(k)] {
            let c = match k { 'a'..='z' => k as u8 & 31, '@' | '2' | ' ' => 0, '[' | '3' => 27, '\\' | '4' => 28, ']' | '5' => 29, '^' | '6' => 30, '_' | '-' | '/' | '7' => 31, '?' | '8' => 127, _ => continue };
            return esc(&[c]);
        }
        return None;
    }
    e.text.as_ref().filter(|t| !t.is_empty()).and_then(|t| esc(t.as_bytes()))
}
/// A key as the app's saved shortcuts name it.
pub fn is(e: &KeyEvent, m: ModifiersState, s: &serde_json::Value) -> bool {
    let on = |k: &str| s[k] == true;
    let Some(k) = s["key"].as_str().filter(|k| !k.is_empty()) else { return false };
    if on("ctrl") != m.control_key() || on("shift") != m.shift_key() || on("alt") != m.alt_key() || on("meta") != m.super_key() { return false; }
    match &e.logical_key {
        Key::Named(NamedKey::Space) => k == "Space" || k == " ",
        Key::Named(n) => format!("{n:?}") == k,
        Key::Character(c) => c.to_lowercase() == k.to_lowercase() || digit(e).is_some_and(|d| k == d) || matches!(e.key_without_modifiers(), Key::Character(c) if c.to_lowercase() == k.to_lowercase()),
        _ => false,
    }
}
/// The number on a key of the upper row, also where the keyboard types it with shift (AZERTY).
pub fn digit(e: &KeyEvent) -> Option<String> { let winit::keyboard::PhysicalKey::Code(c) = e.physical_key else { return None }; format!("{c:?}").strip_prefix("Digit").map(str::to_owned) }
/// Keys and a letter as the saved state has them.
pub fn with(m: ModifiersState, key: &str) -> serde_json::Value { let mut v = serde_json::json!({ "ctrl": m.control_key(), "shift": m.shift_key(), "alt": m.alt_key(), "meta": m.super_key(), "key": key }); v["label"] = label(&v).into(); v }
pub fn label(s: &serde_json::Value) -> String {
    let mut l: Vec<String> = [("ctrl", "Ctrl"), ("alt", "Alt"), ("shift", "Shift"), ("meta", "Meta")].iter().filter(|k| s[k.0] == true).map(|k| k.1.into()).collect();
    match s["key"].as_str().filter(|k| !k.is_empty()) { Some(k) => l.push(if k.chars().count() == 1 { k.to_uppercase() } else { k.trim_start_matches("Arrow").into() }), None if s.get("key").is_some_and(|k| k.is_null()) => l.clear(), None => {} }
    l.join("+")
}
/// What a shortcut is until the user changes it. None: there is none.
pub fn standard(name: &str) -> Option<serde_json::Value> {
    let l = crate::SHORTCUTS.iter().find(|s| s.0 == name)?.1; let on = |k: &str| l.split('+').any(|p| p == k); let k = l.rsplit('+').next()?;
    Some(serde_json::json!({ "ctrl": on("Ctrl"), "shift": on("Shift"), "alt": on("Alt"), "meta": false, "key": k, "label": l }))
}
pub fn same(a: &serde_json::Value, b: &serde_json::Value) -> bool { ["ctrl", "shift", "alt", "meta"].iter().all(|k| (a[k] == true) == (b[k] == true)) && a["key"].as_str().unwrap_or("").eq_ignore_ascii_case(b["key"].as_str().unwrap_or("")) }
