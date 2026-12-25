pub use ::libc;
pub mod fs { pub use std::os::unix::fs::{DirBuilderExt, FileExt, MetadataExt, OpenOptionsExt, PermissionsExt}; }
pub mod process { pub use std::os::unix::process::{CommandExt, ExitStatusExt}; }
pub fn command(file: impl AsRef<std::ffi::OsStr>) -> std::process::Command { std::process::Command::new(file) }
/// End a program and everything in its group. Its leader's number is the group's.
pub fn kill_tree(pid: i32) { unsafe { if libc::kill(-pid, libc::SIGTERM) != 0 { libc::kill(pid, libc::SIGTERM); } } }
/// Wait for a program's end without collecting it, so that its number stays its own.
pub fn wait_end(pid: i32) { unsafe { let mut i = std::mem::zeroed(); while libc::waitid(libc::P_PID, pid as u32, &mut i, libc::WEXITED | libc::WNOWAIT) < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {} } }
pub fn random(b: &mut [u8]) { use std::io::Read; std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(b)).expect("/dev/urandom"); }

/// Being told to stop. Made before any thread starts, so that only `wait` gets the signals.
pub struct Stop(libc::sigset_t);
impl Stop {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Stop { unsafe { let mut s: libc::sigset_t = std::mem::zeroed(); libc::sigemptyset(&mut s); for n in [libc::SIGTERM, libc::SIGINT, libc::SIGQUIT, libc::SIGHUP] { libc::sigaddset(&mut s, n); } libc::pthread_sigmask(libc::SIG_BLOCK, &s, std::ptr::null_mut()); Stop(s) } }
    pub fn wait(&self) { let mut n = 0; unsafe { libc::sigwait(&self.0, &mut n); } }
}
/// This computer's addresses in its networks.
pub fn addresses() -> Vec<std::net::Ipv4Addr> {
    let mut out = vec![];
    unsafe {
        let mut l = std::ptr::null_mut();
        if libc::getifaddrs(&mut l) != 0 { return out; }
        let mut p = l;
        while let Some(a) = p.as_ref() {
            if !a.ifa_addr.is_null() && i32::from((*a.ifa_addr).sa_family) == libc::AF_INET && a.ifa_flags & libc::IFF_LOOPBACK as u32 == 0 {
                out.push(std::net::Ipv4Addr::from(u32::from_be((*a.ifa_addr.cast::<libc::sockaddr_in>()).sin_addr.s_addr)));
            }
            p = a.ifa_next;
        }
        libc::freeifaddrs(l);
    }
    out
}
pub fn hostname() -> String { let mut b = [0u8; 256]; unsafe { libc::gethostname(b.as_mut_ptr().cast(), 255); } String::from_utf8_lossy(b.split(|c| *c == 0).next().unwrap()).into() }
pub fn set_mode(p: &std::path::Path, mode: u32) -> std::io::Result<()> { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)) }
pub fn write_all_at(f: &std::fs::File, b: &[u8], at: u64) -> std::io::Result<()> { std::os::unix::fs::FileExt::write_all_at(f, b, at) }
#[cfg(target_os = "linux")]
pub fn cwd(pid: i32) -> Option<std::path::PathBuf> { std::fs::read_link(format!("/proc/{pid}/cwd")).ok() }
