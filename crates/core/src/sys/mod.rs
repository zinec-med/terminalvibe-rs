//! What Linux, macOS and Windows do each in their own way. The rest of the code uses Unix's names; on Windows this gives them a meaning.
#[cfg(unix)] mod unix;
#[cfg(unix)] pub use unix::*;
#[cfg(target_os = "macos")] mod mac;
#[cfg(target_os = "macos")] pub use mac::*;
#[cfg(windows)] mod windows;
#[cfg(windows)] pub use windows::*;

/// The last part of a path, a program's own way of writing it.
pub fn base(p: &str) -> &str { if cfg!(windows) { p.rsplit(['/', '\\']).next().unwrap_or(p) } else { p.rsplit('/').next().unwrap_or(p) } }
/// A program's name: without folder, and on Windows without `.exe`.
pub fn program(p: &str) -> &str { let b = base(p); if cfg!(windows) && b.len() > 4 && b.is_char_boundary(b.len() - 4) && b[b.len() - 4..].eq_ignore_ascii_case(".exe") { &b[..b.len() - 4] } else { b } }
/// Is this a path, not a name to look up?
pub fn is_path(p: &str) -> bool { p.contains('/') || cfg!(windows) && (p.contains('\\') || p.as_bytes().get(1) == Some(&b':')) }

/// The end of this program at once, whatever its threads are at: an orderly end waits for some of them, now and then for ever.
pub fn leave() -> ! {
    use std::io::Write; let _ = std::io::stdout().flush();
    #[cfg(windows)] unsafe { use windows_sys::Win32::System::Threading::*; TerminateProcess(GetCurrentProcess(), 0); }
    #[cfg(unix)] unsafe { libc::_exit(0) }
    #[allow(unreachable_code)] std::process::exit(0)
}
