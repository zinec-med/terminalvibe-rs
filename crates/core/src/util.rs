//! Small helpers shared by every module.
use crate::sys::libc;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub type Env = BTreeMap<String, String>;
pub type Res<T> = Result<T, String>;

/// A pattern, compiled once.
macro_rules! re { ($s:expr) => {{ static R: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new($s).unwrap()); &*R }} }
pub(crate) use re;

pub fn home() -> PathBuf {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).filter(|h| !h.is_empty()).map(PathBuf::from).unwrap_or_else(|| "/".into())).clone()
}
pub fn config_dir() -> PathBuf { home().join(".terminalvibe") }

/// This process's environment as programs we start see it. A copy, because the login shell's PATH and the agents' config
/// folders are merged in while other threads run, and changing the real one then is unsound.
pub fn env_store() -> &'static RwLock<Env> {
    static ENV: OnceLock<RwLock<Env>> = OnceLock::new();
    ENV.get_or_init(|| {
        let mut e: Env = std::env::vars_os().filter_map(|(k, v)| { let k = k.into_string().ok()?; Some((if cfg!(windows) && k.eq_ignore_ascii_case("PATH") { "PATH".into() } else { k }, v.into_string().ok()?)) }).collect();
        e.remove("ARGV0"); // the AppImage runtime exports it, and zsh would use it as argv[0] of every command
        RwLock::new(e)
    })
}
pub fn env() -> Env { env_store().read().unwrap().clone() }
pub fn env_var(key: &str) -> Option<String> { env_store().read().unwrap().get(key).filter(|v| !v.is_empty()).cloned() }

pub fn now_ms() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    crate::sys::random(&mut b);
    b
}
pub fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }
pub fn uuid() -> String {
    let mut b: [u8; 16] = random_bytes();
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let h = hex(&b);
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}
pub fn base36(mut n: u64) -> String {
    let mut out = vec![];
    loop {
        out.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize]);
        n /= 36;
        if n == 0 { break; }
    }
    out.reverse();
    String::from_utf8(out).unwrap()
}
pub fn random36(len: usize) -> String { random_bytes::<16>().iter().take(len).map(|b| b"0123456789abcdefghijklmnopqrstuvwxyz"[(b % 36) as usize] as char).collect() }

/// `~` and `~/…` → the home folder.
pub fn expand_home(p: &str) -> PathBuf {
    if p == "~" { return home(); }
    match p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\").filter(|_| cfg!(windows))) { Some(rest) => home().join(rest), None => p.into() }
}
/// `.` and `..` resolved without touching the disk (Node's path.normalize / path.resolve).
pub fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => { if !out.pop() { out.push(".."); } if out.as_os_str().is_empty() { out.push("/"); } }
            c => out.push(c),
        }
    }
    out
}
/// The system, as Node calls it.
pub fn platform() -> &'static str { match std::env::consts::OS { "macos" => "darwin", "windows" => "win32", o => o } }
/// Where a path really leads, written the usual way.
pub fn real(p: impl AsRef<Path>) -> std::io::Result<PathBuf> { let r = std::fs::canonicalize(p)?; Ok(match r.to_str().and_then(|s| s.strip_prefix(r"\\?\")).filter(|s| cfg!(windows) && s.as_bytes().get(1) == Some(&b':')) { Some(s) => s.into(), None => r }) }
pub fn resolve(p: &str) -> PathBuf { normalize(&std::env::current_dir().unwrap_or_default().join(p)) }
/// An absolute path argument, normalized; None for anything else.
pub fn abs(v: &Value) -> Option<PathBuf> { v.as_str().map(Path::new).filter(|p| p.is_absolute()).map(normalize) }
pub fn show(p: &Path) -> String { p.to_string_lossy().into_owned() }

pub fn b64(b: &[u8]) -> String { use base64::Engine; base64::engine::general_purpose::STANDARD.encode(b) }
pub fn unb64(s: &str) -> Option<Vec<u8>> { use base64::Engine; base64::engine::general_purpose::STANDARD.decode(s).ok() }
/// As programs write it: with or without what fills up its end, and with bits there that say nothing.
pub fn unb64_loose(s: &str) -> Option<Vec<u8>> { use base64::{alphabet, engine::{general_purpose::{GeneralPurpose, GeneralPurposeConfig}, DecodePaddingMode::Indifferent}, Engine}; GeneralPurpose::new(&alphabet::STANDARD, GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true).with_decode_padding_mode(Indifferent)).decode(s).ok() }

/// Bytes the page sent: base64 text (see the bridge in crates/app/ui/bridge.js).
pub fn bytes_arg(v: &Value) -> Option<Vec<u8>> { v.get("$b64").and_then(Value::as_str).and_then(unb64) }

/// Natural, case-insensitive order (localeCompare with numeric + base sensitivity).
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Less,
            (_, None) => return Greater,
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let num = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = it.next_if(char::is_ascii_digit) { s.push(c); }
                    s.trim_start_matches('0').to_owned()
                };
                let (m, n) = (num(&mut x), num(&mut y));
                match m.len().cmp(&n.len()).then(m.cmp(&n)) { Equal => {} o => return o }
            }
            (Some(p), Some(q)) => {
                // ICU puts punctuation before digits before letters.
                let class = |c: char| if c.is_alphabetic() { 2 } else if c.is_numeric() { 1 } else { 0 };
                match class(p).cmp(&class(q)).then_with(|| p.to_lowercase().cmp(q.to_lowercase())) { Equal => { x.next(); y.next(); } o => return o }
            }
        }
    }
}

pub struct Output { pub ok: bool, pub code: Option<i32>, pub out: Vec<u8>, pub err: String, pub timed_out: bool, pub missing: bool }
impl Output { pub fn text(&self) -> String { String::from_utf8_lossy(&self.out).into_owned() } }

/// Run a program to its end, or kill it at the timeout. Its stdin is empty.
pub fn run(file: &str, args: &[&str], cwd: Option<&Path>, env: Option<&Env>, timeout: Duration) -> Output { run_told(file, args, cwd, env, timeout, |_| {}) }
/// The same, and `told` its number once it runs.
pub fn run_told(file: &str, args: &[&str], cwd: Option<&Path>, env: Option<&Env>, timeout: Duration, told: impl FnOnce(i32)) -> Output {
    let mut c = crate::sys::command(file);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(d) = cwd { c.current_dir(d); }
    let own;
    let env = match env { Some(e) => e, None => { own = self::env(); &own } };
    c.env_clear().envs(env);
    // std looks a bare name up in *our* PATH unless told otherwise.
    if !crate::sys::is_path(file) { if let Some(p) = which(file, env) { let mut d = crate::sys::command(p); d.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).env_clear().envs(env); if let Some(x) = cwd { d.current_dir(x); } c = d; } }
    let fail = |missing, err: String| Output { ok: false, code: None, out: vec![], err, timed_out: false, missing };
    let mut child = match c.spawn() { Ok(c) => c, Err(e) => return fail(e.kind() == std::io::ErrorKind::NotFound && cwd.is_none_or(Path::is_dir), e.to_string()) };
    let mut stderr = child.stderr.take().unwrap();
    let errs = std::thread::spawn(move || { let mut b = vec![]; let _ = stderr.read_to_end(&mut b); String::from_utf8_lossy(&b).into_owned() });
    let mut stdout = child.stdout.take().unwrap();
    let pid = child.id() as i32;
    told(pid);
    let done = std::sync::Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let watch = done.clone();
    let killer = std::thread::spawn(move || {
        let end = Instant::now() + timeout;
        let mut d = watch.0.lock().unwrap();
        while !*d {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() { unsafe { libc::kill(pid, libc::SIGTERM); } return true; }
            d = watch.1.wait_timeout(d, left).unwrap().0;
        }
        false
    });
    let mut out = vec![];
    let _ = stdout.read_to_end(&mut out);
    let err = errs.join().unwrap_or_default();
    *done.0.lock().unwrap() = true;
    done.1.notify_all();
    let timed_out = killer.join().unwrap_or(false);
    let status = child.wait().ok();
    Output { ok: status.is_some_and(|s| s.success()) && !timed_out, code: status.and_then(|s| s.code()), out, err, timed_out, missing: false }
}

/// `p` when it is a program.
#[cfg(unix)]
fn runs(p: &Path) -> Option<PathBuf> { use crate::sys::fs::PermissionsExt; p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).then(|| p.into()) }
/// Here the ending says what a program is: npm's `claude` beside `claude.cmd` is for other shells. A program of the
/// Microsoft Store is a link that can't be followed.
#[cfg(windows)]
fn runs(p: &Path) -> Option<PathBuf> { (p.extension().is_some_and(|e| ["com", "exe", "bat", "cmd"].iter().any(|x| e.eq_ignore_ascii_case(x))) && p.symlink_metadata().is_ok_and(|m| !m.is_dir())).then(|| p.into()) }
/// A command name on `env`'s PATH (or a path as it is), when it is an executable file.
pub fn which(name: &str, env: &Env) -> Option<PathBuf> {
    let ok = |p: &Path| runs(p).or_else(|| cfg!(windows).then(|| ["com", "exe", "bat", "cmd"].iter().find_map(|e| { let mut f = p.as_os_str().to_owned(); f.push("."); f.push(e); runs(Path::new(&f)) }))?);
    if crate::sys::is_path(name) { return ok(Path::new(name)); }
    std::env::split_paths(env.get("PATH")?).filter(|d| !d.as_os_str().is_empty()).find_map(|d| ok(&d.join(name)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_and_order() {
        assert_eq!(normalize(Path::new("/a/./b/../c")), Path::new("/a/c"));
        assert_eq!(normalize(Path::new("/../..")), Path::new("/"));
        let mut v = vec!["file10", "File2", "_x", "a"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["_x", "a", "File2", "file10"]);
        assert_eq!(uuid().len(), 36);
    }
    #[cfg(unix)]
    #[test]
    fn run_times_out() {
        let o = run("sleep", &["5"], None, None, Duration::from_millis(50));
        assert!(o.timed_out && !o.ok);
        assert!(run("no-such-program-tv", &[], None, None, Duration::from_secs(1)).missing);
        assert_eq!(run("echo", &["hi"], None, None, Duration::from_secs(5)).text(), "hi\n");
    }
}

pub fn sha256_hex(b: &[u8]) -> String { use sha2::Digest; sha2::Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect() }
