//! Key names as agents write them ("Enter", "Ctrl+Shift+z", "w+d", "KeyA") and what the DevTools protocol calls them.
use crate::util::*;
use serde_json::{json, Value};

pub const SHIFT: u8 = 8; pub const CTRL: u8 = 2; pub const ALT: u8 = 1; pub const META: u8 = 4;
const MOD: u8 = if cfg!(target_os = "macos") { META } else { CTRL };
/// In the order they are pressed.
pub const MODS: [(u8, &str); 4] = [(CTRL, "Control"), (SHIFT, "Shift"), (ALT, "Alt"), (META, "Meta")];
pub fn modifier(raw: &str) -> Option<u8> {
    Some(match raw.trim().to_lowercase().as_str() { "ctrl" | "control" | "ctl" => CTRL, "shift" => SHIFT, "alt" | "option" | "opt" => ALT, "meta" | "cmd" | "command" | "super" | "win" | "os" => META, "mod" | "cmdorctrl" | "commandorcontrol" => MOD, _ => return None })
}
const SPECIAL: &[(&str, &str)] = &[("enter", "Return"), ("return", "Return"), ("esc", "Escape"), ("escape", "Escape"), ("tab", "Tab"), ("backspace", "Backspace"), ("bksp", "Backspace"), ("delete", "Delete"), ("del", "Delete"), ("insert", "Insert"), ("ins", "Insert"),
    ("space", "Space"), ("spacebar", "Space"), (" ", "Space"), ("arrowup", "Up"), ("up", "Up"), ("arrowdown", "Down"), ("down", "Down"), ("arrowleft", "Left"), ("left", "Left"), ("arrowright", "Right"), ("right", "Right"), ("home", "Home"), ("end", "End"),
    ("pageup", "PageUp"), ("pgup", "PageUp"), ("pagedown", "PageDown"), ("pgdn", "PageDown"), ("capslock", "CapsLock"), ("numlock", "NumLock"), ("scrolllock", "ScrollLock"), ("printscreen", "PrintScreen"), ("pause", "Pause"), ("contextmenu", "ContextMenu"),
    ("control", "Control"), ("ctrl", "Control"), ("shift", "Shift"), ("alt", "Alt"), ("option", "Alt"), ("meta", "Meta"), ("cmd", "Meta"), ("command", "Meta"), ("super", "Meta"), ("plus", "+"), ("minus", "-")];
const PAIRS: &[(char, char)] = &[('!', '1'), ('@', '2'), ('#', '3'), ('$', '4'), ('%', '5'), ('^', '6'), ('&', '7'), ('*', '8'), ('(', '9'), (')', '0'), ('_', '-'), ('+', '='), ('{', '['), ('}', ']'), ('|', '\\'), (':', ';'), ('"', '\''), ('<', ','), ('>', '.'), ('?', '/'), ('~', '`')];
fn base(c: char) -> Option<char> { PAIRS.iter().find(|p| p.0 == c).map(|p| p.1) }
fn shifted(c: char) -> char { PAIRS.iter().find(|p| p.1 == c).map_or(c.to_ascii_uppercase(), |p| p.0) }

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Key { pub code: String, pub text: Option<String>, pub shifted: bool, pub modifier: Option<u8>, pub unicode: bool }
/// A key and what is held around it.
#[derive(Debug, Default)]
pub struct Chord { pub key: Key, pub mods: u8, pub held: Vec<Key> }

pub fn resolve(raw: &str) -> Key {
    let c = re!(r"^(?:Key([A-Z])|Digit(\d))$").captures(raw);
    let k = c.map_or(raw.to_owned(), |c| c.get(1).map(|l| l.as_str().to_lowercase()).unwrap_or_else(|| c[2].to_owned()));
    let low = k.to_lowercase();
    if let Some((_, code)) = SPECIAL.iter().find(|s| s.0 == low) {
        let text = match *code { "Space" => Some(" ".into()), "Return" => Some("Return".into()), _ => None };
        return Key { code: (*code).into(), text, modifier: MODS.iter().find(|m| m.1 == *code).map(|m| m.0), ..Default::default() };
    }
    if re!(r"^f([1-9]|1\d|2[0-4])$").is_match(&low) { return Key { code: low.to_uppercase(), ..Default::default() }; }
    let mut it = k.chars();
    let (Some(ch), None) = (it.next(), it.next()) else { return Key { code: k, ..Default::default() } };
    let text = Some(k.clone());
    if ch.is_ascii_uppercase() { return Key { code: low, text, shifted: true, ..Default::default() }; }
    if let Some(b) = base(ch) { return Key { code: b.into(), text, shifted: true, ..Default::default() }; }
    Key { code: k, text, unicode: !(' '..='~').contains(&ch), ..Default::default() }
}
/// Keys that are no modifiers can be held too: Space to pan, letters and arrows in games.
fn held(raw: &str, place: &str) -> Res<Key> {
    let low = raw.to_lowercase();
    if re!(r"^([ -~]|f([1-9]|1\d|2[0-4]))$").is_match(&low) || SPECIAL.iter().any(|s| s.0 == low) { Ok(resolve(raw)) } else { Err(format!("Unknown key \"{raw}\" in {place}")) }
}
/// `modifiers` may name ordinary keys as well (["Space"] for Space+drag).
pub fn split(l: &Value) -> Res<(u8, Vec<Key>)> {
    let (mut m, mut h) = (0, vec![]);
    for k in l.as_array().into_iter().flatten() { let k = crate::transcript::text(k); match modifier(&k) { Some(x) => m |= x, None => h.push(held(&k, "modifiers")?) } }
    Ok((m, h))
}
pub fn parse(s: &str, extra: &Value) -> Res<Chord> {
    if s.is_empty() { return Err("key is required".into()); }
    if s.ends_with('+') && s != "+" && !s.ends_with("++") { return Err(format!("Invalid trailing \"+\" in key \"{s}\" — use \"{s}+\" or \"Plus\"")); }
    let mut parts: Vec<&str> = if s == "+" { vec!["+"] } else if let Some(r) = s.strip_suffix("++") { r.split('+').filter(|p| !p.is_empty()).chain(["+"]).collect() } else { s.split('+').map(|p| if p == " " { p } else { p.trim() }).filter(|p| !p.is_empty()).collect() };
    let main = parts.pop().ok_or("key is required")?;
    let (mut mods, mut hold) = split(extra)?;
    for p in parts { match modifier(p) { Some(m) => mods |= m, None => hold.push(held(p, &format!("key \"{s}\""))?) } }
    let mut key = resolve(main);
    // Sent anyway, an unknown name presses nothing and still looks like a success.
    let known = key.text.is_some() || key.modifier.is_some() || SPECIAL.iter().any(|x| x.1.eq_ignore_ascii_case(&key.code)) || re!(r"(?i)^(F\d+|num(\d|add|sub|mult|div|dec)|volume(up|down|mute)|media\w+)$").is_match(&key.code);
    if !known { return Err(format!("Unknown key \"{main}\" (use names like Enter, ArrowLeft, Space, F2, or the character itself)")); }
    if let (Some(m), false) = (key.modifier, hold.is_empty()) { mods |= m; key = hold.pop().unwrap(); } // "w+Shift" is "Shift+w"
    Ok(Chord { key, mods, held: hold })
}

/// A key's DOM name, its place on the keyboard and its Windows code.
pub fn dom(k: &str, shift: bool) -> (String, String, u32) {
    let of = |a: &str, b: &str, n: u32| (a.to_owned(), b.to_owned(), n);
    match k {
        "Return" => return of("Enter", "Enter", 13), "Escape" => return of(k, k, 27), "Tab" => return of(k, k, 9), "Backspace" => return of(k, k, 8), "Delete" => return of(k, k, 46), "Insert" => return of(k, k, 45), "Space" => return of(" ", k, 32),
        "Up" => return of("ArrowUp", "ArrowUp", 38), "Down" => return of("ArrowDown", "ArrowDown", 40), "Left" => return of("ArrowLeft", "ArrowLeft", 37), "Right" => return of("ArrowRight", "ArrowRight", 39), "Home" => return of(k, k, 36), "End" => return of(k, k, 35),
        "PageUp" => return of(k, k, 33), "PageDown" => return of(k, k, 34), "Control" => return of(k, "ControlLeft", 17), "Shift" => return of(k, "ShiftLeft", 16), "Alt" => return of(k, "AltLeft", 18), "Meta" => return of(k, "MetaLeft", 91),
        "CapsLock" => return of(k, k, 20), "NumLock" => return of(k, k, 144), "ScrollLock" => return of(k, k, 145), "PrintScreen" => return of(k, k, 44), "Pause" => return of(k, k, 19), "ContextMenu" => return of(k, k, 93),
        _ => {}
    }
    let mut it = k.chars();
    if let (Some(c), None) = (it.next(), it.next()) {
        let key = if shift { shifted(c) } else { c.to_ascii_lowercase() }.to_string();
        let up = c.to_ascii_uppercase();
        if c.is_ascii_alphabetic() { return (key, format!("Key{up}"), up as u32); }
        if c.is_ascii_digit() { return (key, format!("Digit{c}"), c as u32); }
        let p = match c { '-' => ("Minus", 189), '=' => ("Equal", 187), '[' => ("BracketLeft", 219), ']' => ("BracketRight", 221), '\\' => ("Backslash", 220), ';' => ("Semicolon", 186), '\'' => ("Quote", 222), ',' => ("Comma", 188), '.' => ("Period", 190), '/' => ("Slash", 191), '`' => ("Backquote", 192), _ => return (k.into(), String::new(), 0) };
        return (key, p.0.into(), p.1);
    }
    if let Some(n) = k.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) { return (k.into(), k.into(), 111 + n); }
    (k.into(), String::new(), 0)
}
/// The text a key press puts in, as its own event.
pub fn text_event(t: &str, mods: u8) -> Value {
    let mut it = t.chars();
    let t = match (it.next(), it.next()) { _ if t == "Return" => "\r".into(), (Some(c), None) if mods & SHIFT != 0 => shifted(c).to_string(), _ => t.to_owned() };
    json!({ "type": "char", "modifiers": mods, "text": t })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys() {
        let p = |s: &str| parse(s, &Value::Null).map(|c| (c.key.code, c.key.text, c.key.shifted, c.mods, c.held.into_iter().map(|k| k.code).collect::<Vec<_>>()));
        let ok = |code: &str, text: Option<&str>, sh: bool, mods: u8, held: &[&str]| Ok((code.to_owned(), text.map(str::to_owned), sh, mods, held.iter().map(|h| h.to_string()).collect::<Vec<_>>()));
        assert_eq!(p("Enter"), ok("Return", Some("Return"), false, 0, &[]));
        assert_eq!(p("Ctrl+Shift+z"), ok("z", Some("z"), false, CTRL | SHIFT, &[]));
        assert_eq!(p("Ctrl++"), ok("=", Some("+"), true, CTRL, &[]));
        assert_eq!(p("w+d"), ok("d", Some("d"), false, 0, &["w"]));
        assert_eq!(p("w+Shift"), ok("w", Some("w"), false, SHIFT, &[]));
        assert_eq!(p("KeyZ"), ok("z", Some("z"), false, 0, &[]));
        assert_eq!(p("Space+ArrowRight"), ok("Right", None, false, 0, &["Space"]));
        assert!(p("Ctrl+").unwrap_err().contains("trailing"));
        assert!(p("Blah").unwrap_err().starts_with("Unknown key"));
        assert!(resolve("é").unicode);
        assert_eq!(dom("1", true), ("!".into(), "Digit1".into(), 49));
        assert_eq!(text_event("A", SHIFT)["text"], "A");
        assert_eq!(text_event("!", SHIFT)["text"], "!");
    }
}
