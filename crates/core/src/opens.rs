//! Pages that programs in a terminal open (a dev server, a login) come in a tab here. Such programs ask $BROWSER or xdg-open: for our terminals those are small scripts that start this program again, which asks the app.
use crate::util::*;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

pub const WORD: &str = "open-page";
/// The programs whose place we take.
const NAMES: [&str; 3] = if cfg!(target_os = "macos") { ["open", "xdg-open", "sensible-browser"] } else { ["xdg-open", "sensible-browser", "x-www-browser"] };
static ON: AtomicBool = AtomicBool::new(false);
fn dir() -> PathBuf { config_dir().join("run").join("open") }
fn quoted(s: &str) -> String { format!("'{}'", s.replace('\'', "'\\''")) }
/// Whether terminals that start from now on do this. Not on Windows, where programs ask the system itself.
pub fn set(on: bool) { ON.store(cfg!(unix) && on && scripts().is_ok(), SeqCst); }
fn scripts() -> std::io::Result<()> {
    let d = dir(); std::fs::create_dir_all(&d)?; let exe = quoted(&show(&std::env::current_exe()?)); let me = quoted(&show(&d));
    for n in std::iter::once(WORD).chain(NAMES) {
        let f = d.join(n); let own = n == WORD; let t = format!("#!/bin/sh\n# TerminalVibe: pages open in a tab of the app\nP={exe}\nif [ -x \"$P\" ]; then exec \"$P\" {WORD} {} \"$@\"; fi\nPATH=$(printf %s \"$PATH\" | tr : '\\n' | grep -vxF {me} | paste -sd: -)\nexport PATH\nunset BROWSER\nexec {} \"$@\"\n", if own { "-" } else { n }, if own { NAMES[0] } else { n });
        if std::fs::read_to_string(&f).is_ok_and(|o| o == t) { continue; } let new = d.join(format!(".{n}-{}", random36(6))); std::fs::write(&new, t)?; #[cfg(unix)] std::fs::set_permissions(&new, crate::sys::fs::PermissionsExt::from_mode(0o755))?; std::fs::rename(new, f)?;
    } Ok(())
}
/// What a terminal's programs need for it.
pub fn into(e: &mut Env) {
    if !ON.load(SeqCst) { return; } let d = show(&dir()); if let Some(b) = e.insert("BROWSER".into(), show(&dir().join(WORD))).filter(|b| !b.is_empty() && !b.starts_with(&d)) { e.insert("TERMINALVIBE_BROWSER".into(), b); }
    let p = e.get("PATH").cloned().unwrap_or_default(); if !p.split(':').any(|x| x == d) { e.insert("PATH".into(), if p.is_empty() { d } else { format!("{d}:{p}") }); }
}
fn page(a: &str) -> bool { url::Url::parse(a).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host()) }
/// `open-page AS ARGS…`: AS is whose place this takes, or "-". What isn't one web page is left to the real program.
pub fn run(args: &[String]) -> i32 {
    let (name, args) = args.split_first().map_or(("-", &[][..]), |(n, a)| (n.as_str(), a));
    if let [u] = args { if page(u) { if let Some(p) = env_var("TERMINALVIBE_PANE_ID") {
        let plan: Value = json!({ "anchorPaneId": p, "placement": { "mode": "tab", "own": true }, "layout": { "name": "page", "type": "browser", "url": u } }); if crate::mcp::control::rpc("launch", plan).is_ok() { return 0; } } } }
    // The real one, which must not find us again.
    let d = show(&dir()); let mut e = env(); if let Some(p) = e.get("PATH").map(|p| p.split(':').filter(|x| *x != d).collect::<Vec<_>>().join(":")) { e.insert("PATH".into(), p); } let own = e.remove("TERMINALVIBE_BROWSER"); match &own { Some(b) => { e.insert("BROWSER".into(), b.clone()); } None => { e.remove("BROWSER"); } }
    let l: Vec<String> = if name == "-" { own.into_iter().chain(NAMES.map(Into::into)).collect() } else { vec![name.into()] };
    let Some(p) = l.iter().find_map(|n| which(n, &e)) else { eprintln!("{}: not found", l[0]); return 127 }; match crate::sys::command(p).args(args).env_clear().envs(&e).status() { Ok(s) => s.code().unwrap_or(1), Err(e) => { eprintln!("{e}"); 126 } }
}
#[cfg(all(test, unix))] mod tests {
    use super::*;
    #[test] fn only_pages() { for (u, ok) in [("http://localhost:3000", true), ("https://a.b/c?d=1&e", true), ("file:///etc/passwd", false), ("/home/a b.pdf", false), ("mailto:a@b", false), ("--help", false)] { assert_eq!(page(u), ok, "{u}"); } }
}
