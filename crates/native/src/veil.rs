//! Streamer mode: what others are not to see. Emails and the names in home folders are smudged on the screen and leave the
//! program as a token; pasted back here, a token is what it stood for.
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;
pub use tv_ui::veil::*;

static EMAILS: AtomicBool = AtomicBool::new(false); static USERS: AtomicBool = AtomicBool::new(false);
/// The names seen in home folders, in small letters.
static KNOWN: Mutex<Vec<String>> = Mutex::new(vec![]);
/// Tokens given out and what they stand for, the oldest first; and what a name looks like in a chat.
static TOKENS: Mutex<Vec<(String, String)>> = Mutex::new(vec![]); static MASKS: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

pub fn set(on: bool, emails: bool, users: bool) -> bool { let new = [(&EMAILS, on && emails), (&USERS, on && users)]; let mut other = set_on(on); for (a, v) in new { other |= a.swap(v, Relaxed) != v; } other }
pub fn emails() -> bool { EMAILS.load(Relaxed) }
pub fn users() -> bool { USERS.load(Relaxed) }

fn veil(c: char) -> char { char::from_u32(VEIL + if (c as u32) < 0x1000 { c as u32 } else { 'x' as u32 }).unwrap() }
/// All of it is smudged.
pub fn whole(t: &str) -> String { let n = t.chars().count(); t.chars().enumerate().map(|(i, c)| { let v = veil(c) as u32; if n < 2 || i > 0 && i + 1 < n { v } else { v - VEIL + if i == 0 { FIRST } else { LAST } } }).filter_map(char::from_u32).collect() }
fn sep(c: u8) -> bool { c == b'/' || c == b'\\' }
/// Where the names in home folders are.
fn homes(t: &str) -> Vec<(usize, usize)> {
    let (b, mut out, mut i) = (t.as_bytes(), vec![], 0);
    while i < b.len() {
        if !sep(b[i]) { i += 1; continue; } i += 1;
        let Some(n) = ["home", "users"].iter().find(|w| b.len() > i + w.len() && b[i..i + w.len()].eq_ignore_ascii_case(w.as_bytes()) && sep(b[i + w.len()])).map(|w| w.len()) else { continue };
        let mut a = i + n; while a < b.len() && sep(b[a]) { a += 1; }
        let e = t[a..].find(|c: char| c.is_whitespace() || "\\/\"'<>\u{1b}".contains(c)).map_or(b.len(), |n| a + n); if e > a { out.push((a, e)); } i = e.max(i + 1);
    }
    out
}
/// Remember the names in it. True: there was a new one.
pub fn learn(t: &str) -> bool {
    if !t.contains(['/', '\\']) { return false; } let mut new = false;
    for (a, e) in homes(t) {
        let n = t[a..e].trim_end_matches(['.', ',', ';', ':']); let l = n.to_lowercase(); if n.chars().count() < 2 || n.contains('*') || ["public", "shared", "default", "defaultuser0"].contains(&&*l) { continue; }
        let mut k = KNOWN.lock().unwrap(); if !k.contains(&l) { k.push(l); new = true; }
    }
    new
}
fn wordy(c: char) -> bool { c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') }
/// What of a line is private, in letters: from, to, and whether it is a name.
pub fn marks(l: &[char]) -> Vec<(usize, usize, bool)> {
    let mut out: Vec<(usize, usize, bool)> = vec![];
    if emails() { let mut from = 0; for i in 0..l.len() { if l[i] != '@' || i < from { continue; } let mut a = i; while a > from && (wordy(l[a - 1]) || l[a - 1] == '+') { a -= 1; }
        let mut e = i + 1; while e < l.len() && (l[e].is_ascii_alphanumeric() || l[e] == '-' || l[e] == '.' && l[e - 1] != '.' && l[e - 1] != '@') { e += 1; }
        let end = (i + 2..e).rev().filter(|d| l[*d] == '.').find_map(|d| { let n = l[d + 1..e].iter().take_while(|c| c.is_ascii_alphabetic()).count(); (n >= 2).then_some(d + 1 + n) }); if let (true, Some(e)) = (a < i, end) { out.push((a, e, false)); from = e; } } }
    if users() { for n in KNOWN.lock().unwrap().iter() { let n: Vec<char> = n.chars().collect(); let mut i = 0; while i + n.len() <= l.len() { let e = i + n.len();
        if l[i..e].iter().zip(&n).all(|(a, b)| a == b || a.to_lowercase().eq([*b])) && (i == 0 || !wordy(l[i - 1])) && l.get(e).is_none_or(|c| !wordy(*c)) && !out.iter().any(|m| m.0 < e && i < m.1) { out.push((i, e, true)); i = e; } else { i += 1; } } } }
    out.sort(); out
}
fn hex() -> String { crate::model::uuid().replace('-', "")[..12].to_owned() }
fn token(kind: &str, v: &str) -> String {
    let t = if kind == "user" { format!("[user-{}]", hex()) } else { format!("[email-{}]", &tv_core::util::sha256_hex(v.as_bytes())[..12]) };
    let mut l = TOKENS.lock().unwrap(); l.retain(|x| x.0 != t); l.push((t.clone(), v.into())); if l.len() > 500 { l.remove(0); } t
}
/// The name of a home folder as a chat shows it.
fn mask(n: &str) -> String { MASKS.lock().unwrap().get_or_insert_default().entry(n.into()).or_insert_with(hex).clone() }
/// Commands, their output and paths in a chat.
pub fn work(t: &str) -> Cow<'_, str> {
    if !users() { return t.into(); } let h = homes(t); if h.is_empty() { return t.into(); }
    let (mut out, mut at) = (String::new(), 0); for (a, e) in h { out += &t[at..a]; out += &whole(&mask(&t[a..e])); at = e; } out += &t[at..]; out.into()
}
/// The name of a terminal's tab.
pub fn label(t: &str, cwd: &str) -> String {
    if !users() { return t.into(); } learn(cwd); learn(t); let l: Vec<char> = t.chars().collect(); let m: Vec<_> = marks(&l).into_iter().filter(|m| m.2).collect(); if m == [(0, l.len(), true)] { return whole(t); }
    l.iter().enumerate().map(|(i, c)| if m.iter().any(|m| m.0 <= i && i < m.1) { '*' } else { *c }).collect()
}
/// An address other than this computer's.
pub fn address(t: &str) -> bool { on() && t.split(|c: char| !c.is_ascii_digit() && c != '.').any(|p| { let n: Vec<_> = p.split('.').collect(); n.len() == 4 && n.iter().all(|n| n.len() < 4 && n.parse::<u8>().is_ok()) && p != "127.0.0.1" && p != "0.0.0.0" }) }
/// Text on its way to the clipboard.
pub fn clean(t: &str, terminal: bool) -> String {
    let mut t = t.to_owned();
    if veiled(&t) { let back: String = t.chars().map(|c| behind(c).unwrap_or(c)).collect(); let names: Vec<(String, String)> = MASKS.lock().unwrap().iter().flatten().map(|(n, m)| (n.clone(), m.clone())).collect(); t = back; for (n, m) in names { if t.contains(&m) { t = t.replace(&m, &token("user", &n)); } } }
    let mut l: Vec<(usize, usize, &str)> = vec![]; if users() { l.extend(homes(&t).into_iter().filter(|h| !t[h.0..].starts_with("[user-")).map(|(a, e)| (a, e, "user"))); }
    if terminal && (emails() || users()) { let c: Vec<char> = t.chars().collect(); let at: Vec<usize> = t.char_indices().map(|c| c.0).chain([t.len()]).collect(); for (a, e, u) in marks(&c) { let (a, e) = (at[a], at[e]); if !l.iter().any(|x| x.0 < e && a < x.1) { l.push((a, e, if u { "user" } else { "email" })); } } }
    l.sort(); for (a, e, kind) in l.into_iter().rev() { let k = token(kind, &t[a..e]); t.replace_range(a..e, &k); } t
}
/// All of a piece of something private.
pub fn piece(t: &str, user: bool) -> String { token(if user { "user" } else { "email" }, t) }
/// Text that comes back in.
pub fn unveil(t: &str) -> String { if !t.contains("[user-") && !t.contains("[email-") { return t.into(); } let mut t = t.to_owned(); for (k, v) in TOKENS.lock().unwrap().iter() { if t.contains(k.as_str()) { t = t.replace(k.as_str(), v); } } t }

/// A terminal's tab as it is called here.
pub fn tab(t: &crate::model::Tab) -> String { if users() && t.plain() { label(t.label(), t.str("cwd").unwrap_or("")) } else { t.label().into() } }
/// A name was learned while painting: what is painted already has to be looked at again.
pub static NEWS: AtomicBool = AtomicBool::new(false);
/// What is private on a terminal's screen, and what of it was shown or typed.
#[derive(Default)] pub struct Seen { pub shown: Vec<(i64, usize, String)>, pub typed: Vec<(i64, usize, String)>, pub going: bool }

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn hides_and_brings_back() {
        let c = |t: &str| marks(&t.chars().collect::<Vec<_>>()).into_iter().map(|m| t.chars().skip(m.0).take(m.1 - m.0).collect::<String>()).collect::<Vec<_>>();
        set(true, true, true); learn("cd /home/Med/x C:\\Users\\Ann-Lee\\ /home/public/a");
        assert_eq!(c("a.b+c@mail.example.com, x@y z@q.c med@box MED-1 /home/med/ ann-lee"), ["a.b+c@mail.example.com", "med", "med", "ann-lee"]);
        assert_eq!((label("med", ""), label("~ med", "")), (whole("med"), "~ ***".into())); assert_eq!(behind(whole("m").chars().next().unwrap()), Some('m'));
        let t = "ls /home/med/a.txt and me@example.com"; let k = clean(t, true); assert!(k.starts_with("ls /home/[user-") && k.contains("/a.txt and [email-") && !k.contains("med"), "{k}"); assert_eq!(unveil(&k), t);
        let w = work("cat \"/home/med/x\"").into_owned(); assert!(veiled(&w) && !w.contains("med")); let k = clean(&w, false); assert!(k.contains("/home/[user-"), "{k}"); assert_eq!(unveil(&k), "cat \"/home/med/x\"");
        assert!(address("http://192.168.1.4:80") && !address("http://127.0.0.1:80") && !address("1.2.3")); set(false, true, true); assert!(c("a@b.com med").is_empty() && work(t) == t);
    }
}
