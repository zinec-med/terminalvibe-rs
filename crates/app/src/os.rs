//! What a program with Chromium in it needs from the system, on Linux and on Windows.
use std::fs::File;
use std::path::PathBuf;

/// The system's own message about a key.
#[allow(dead_code)]
#[cfg(unix)] pub type Event = cef::sys::XEvent;
#[allow(dead_code)]
#[cfg(windows)] pub type Event = cef::sys::MSG;
/// Chromium as a library takes its memory from the system's allocator, which keeps what was freed for itself. Few arenas,
/// and big pieces that go straight back. It holds for the processes that start from this one, too.
pub fn frugal() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe { libc::mallopt(libc::M_ARENA_MAX, 2); libc::mallopt(libc::M_TRIM_THRESHOLD, 128 << 10); libc::mallopt(libc::M_MMAP_THRESHOLD, 128 << 10); }
}
/// Chromium has no sandbox for root. On Windows it needs a start program from Google, which these builds don't have.
pub fn sandboxed() -> bool {
    #[cfg(unix)] return unsafe { libc::geteuid() } != 0;
    #[cfg(windows)] false
}
/// Chromium lets one process at a time use a data folder, and several windows of the app may be open: each takes the
/// first folder nobody holds. The lock goes with the process.
pub fn data_dir() -> (PathBuf, File) {
    let set = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) { set("LOCALAPPDATA").or_else(|| set("USERPROFILE")) } else { set("XDG_CONFIG_HOME").or_else(|| set("HOME").map(|h| h.join(".config"))) }.unwrap_or_default().join("terminalvibe-rs");
    std::fs::create_dir_all(&base).expect("cannot create the browser data folder");
    (0..).find_map(|n| {
        let f = File::options().create(true).truncate(false).write(true).open(base.join(format!("browser-{n}.lock"))).ok()?;
        f.try_lock().ok().map(|_| (base.join(format!("browser-{n}")), f))
    }).unwrap()
}
