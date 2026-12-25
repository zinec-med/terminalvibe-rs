//! What macOS tells about running programs, in place of Linux's /proc.
use super::libc;
use std::path::PathBuf;

pub struct Process { pub pid: i32, pub ppid: i32, pub pgrp: i32, pub tpgid: i32, /** When it started, in microseconds since 1970. */ pub start: u64, pub name: String, pub ended: bool, pub execed: bool, pub uid: u32 }
fn text(b: &[libc::c_char]) -> String { let b: Vec<u8> = b.iter().take_while(|c| **c != 0).map(|c| *c as u8).collect(); String::from_utf8_lossy(&b).into_owned() }
/// One of `proc_pidinfo`'s answers.
fn info<T>(pid: i32, what: i32) -> Option<T> { unsafe { let mut v: T = std::mem::zeroed(); let n = std::mem::size_of::<T>() as i32; (libc::proc_pidinfo(pid, what, 0, (&raw mut v).cast(), n) == n).then_some(v) } }
pub fn pids() -> Vec<i32> {
    unsafe {
        let n = libc::proc_listallpids(std::ptr::null_mut(), 0); if n <= 0 { return vec![]; }
        let mut l = vec![0i32; n as usize + 64]; let n = libc::proc_listallpids(l.as_mut_ptr().cast(), (l.len() * 4) as i32); l.truncate(n.max(0) as usize); l.retain(|p| *p > 0); l
    }
}
pub fn process(pid: i32) -> Option<Process> {
    let i: libc::proc_bsdinfo = info(pid, libc::PROC_PIDTBSDINFO)?; let long = text(&i.pbi_name);
    Some(Process { pid, ppid: i.pbi_ppid as i32, pgrp: i.pbi_pgid as i32, tpgid: i.e_tpgid as i32, start: i.pbi_start_tvsec * 1_000_000 + i.pbi_start_tvusec, name: if long.is_empty() { text(&i.pbi_comm) } else { long }, ended: i.pbi_status == 5, execed: i.pbi_flags & 0x4000 != 0, uid: i.pbi_uid })
}
/// Its memory in bytes (what Activity Monitor shows) and its processor time in seconds.
pub fn usage(pid: i32) -> (u64, f64) {
    static TICK: std::sync::LazyLock<f64> = std::sync::LazyLock::new(|| unsafe { let mut t: libc::mach_timebase_info = std::mem::zeroed(); #[allow(deprecated)] libc::mach_timebase_info(&mut t); if t.denom == 0 { 1e-9 } else { t.numer as f64 / t.denom as f64 * 1e-9 } });
    unsafe { let mut r: libc::rusage_info_v2 = std::mem::zeroed(); if libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, (&raw mut r).cast()) != 0 { return (0, 0.0); } (r.ri_phys_footprint, (r.ri_user_time + r.ri_system_time) as f64 * *TICK) }
}
/// Its command line and environment. Only the user's own programs tell.
pub fn args_env(pid: i32) -> (Vec<String>, Vec<Vec<u8>>) {
    let b = unsafe {
        let mut most = 0i32; let mut n = 4; if libc::sysctl([libc::CTL_KERN, libc::KERN_ARGMAX].as_mut_ptr(), 2, (&raw mut most).cast(), &mut n, std::ptr::null_mut(), 0) != 0 { most = 1 << 20; }
        let mut b = vec![0u8; most as usize]; let mut n = b.len(); if libc::sysctl([libc::CTL_KERN, libc::KERN_PROCARGS2, pid].as_mut_ptr(), 3, b.as_mut_ptr().cast(), &mut n, std::ptr::null_mut(), 0) != 0 { return Default::default(); } b.truncate(n); b
    };
    split(&b)
}
/// How many arguments, the program's path, zeros, the arguments, the environment.
fn split(b: &[u8]) -> (Vec<String>, Vec<Vec<u8>>) {
    let Some(n) = b.get(..4) else { return Default::default() }; let n = i32::from_ne_bytes(n.try_into().unwrap()).max(0) as usize; let b = &b[4..]; let Some(e) = b.iter().position(|c| *c == 0) else { return Default::default() };
    let b = &b[e..]; let b = &b[b.iter().position(|c| *c != 0).unwrap_or(b.len())..]; let mut l = b.split(|c| *c == 0); let args = l.by_ref().take(n).map(|a| String::from_utf8_lossy(a).into_owned()).collect(); (args, l.take_while(|v| !v.is_empty()).map(<[u8]>::to_vec).collect())
}
pub fn cwd(pid: i32) -> Option<PathBuf> { let i: libc::proc_vnodepathinfo = info(pid, libc::PROC_PIDVNODEPATHINFO)?; let p: Vec<libc::c_char> = i.pvi_cdir.vip_path.iter().flatten().copied().collect(); let p = text(&p); (!p.is_empty()).then(|| p.into()) }
pub fn exe(pid: i32) -> Option<PathBuf> { let mut b = [0u8; 4096]; let n = unsafe { libc::proc_pidpath(pid, b.as_mut_ptr().cast(), b.len() as u32) }; (n > 0).then(|| String::from_utf8_lossy(&b[..n as usize]).into_owned().into()) }
/// (address, port, program) of every listening TCP socket.
/// Wait for the end of a program that isn't our child.
pub fn wait_other(pid: i32) { unsafe { let k = libc::kqueue(); if k < 0 { return; } let e = libc::kevent { ident: pid as _, filter: libc::EVFILT_PROC, flags: libc::EV_ADD | libc::EV_ONESHOT, fflags: libc::NOTE_EXIT, data: 0, udata: std::ptr::null_mut() }; let mut o = e; libc::kevent(k, &e, 1, &mut o, 1, std::ptr::null()); libc::close(k); } }
pub fn listening() -> Vec<(String, u16, i32)> { std::process::Command::new("/usr/sbin/lsof").args(["-nP", "-iTCP", "-sTCP:LISTEN", "-Fpn"]).stderr(std::process::Stdio::null()).output().map(|o| listed(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default() }
fn listed(t: &str) -> Vec<(String, u16, i32)> {
    let (mut pid, mut out) = (0, vec![]); for l in t.lines() { if let Some(p) = l.strip_prefix('p') { pid = p.parse().unwrap_or(0); } else if let Some((a, p)) = l.strip_prefix('n').and_then(|n| n.rsplit_once(':')) { if let Ok(p) = p.parse() { let x = (a.trim_matches(['[', ']']).to_owned(), p, pid); if !out.contains(&x) { out.push(x); } } } } out
}
/// All memory, and what programs can still get.
pub fn memory() -> (u64, u64) {
    unsafe {
        let mut all = 0u64; let mut n = 8; libc::sysctlbyname(c"hw.memsize".as_ptr(), (&raw mut all).cast(), &mut n, std::ptr::null_mut(), 0);
        let mut v: libc::vm_statistics64 = std::mem::zeroed(); let mut n = (std::mem::size_of_val(&v) / 4) as u32; #[allow(deprecated)] let r = libc::host_statistics64(libc::mach_host_self(), libc::HOST_VM_INFO64, (&raw mut v).cast(), &mut n);
        (all, if r == 0 { (v.free_count as u64 + v.inactive_count as u64 + v.purgeable_count as u64) * libc::sysconf(libc::_SC_PAGESIZE) as u64 } else { 0 })
    }
}
/// The processors' time so far: idle, and all of it.
pub fn processor() -> (u64, u64) {
    extern "C" { fn host_statistics(host: u32, what: i32, out: *mut i32, n: *mut u32) -> i32; }
    let mut t = [0i32; 4]; let mut n = 4; #[allow(deprecated)] let r = unsafe { host_statistics(libc::mach_host_self(), 3, t.as_mut_ptr(), &mut n) }; if r != 0 { return (0, 0); }
    let t = t.map(|x| x as u32 as u64); (t[2], t.iter().sum())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn itself() {
        let me = std::process::id() as i32; let p = process(me).unwrap(); assert!(pids().contains(&me)); assert!(p.ppid > 0 && !p.ended && p.start > 1_600_000_000_000_000); assert_eq!(cwd(me).unwrap().canonicalize().unwrap(), std::env::current_dir().unwrap().canonicalize().unwrap());
        assert_eq!(exe(me).unwrap().canonicalize().unwrap(), std::env::current_exe().unwrap().canonicalize().unwrap()); let (m, _) = usage(me); assert!(m > 100_000 && m < 1 << 34, "{m}"); let (a, f) = memory(); assert!(a >= 1 << 30 && f > 0 && f < a, "{a} {f}"); let (i, a) = processor(); assert!(a > i && i > 0);
        let mut c = std::process::Command::new("/bin/sleep").arg("5").env("TERMINALVIBE_PANE_ID", "x y").spawn().unwrap(); std::thread::sleep(std::time::Duration::from_millis(200)); let (args, env) = args_env(c.id() as i32); let _ = c.kill(); let _ = c.wait(); assert_eq!(args.last().unwrap(), "5"); assert!(env.contains(&b"TERMINALVIBE_PANE_ID=x y".to_vec()), "{env:?}");
        let s = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); let port = s.local_addr().unwrap().port(); assert!(listening().contains(&("127.0.0.1".into(), port, me)), "{:?}", listening());
    }
    #[test] fn answers() { assert_eq!(listed("p12\nn*:80\nn127.0.0.1:3000\np9\nn[::1]:5173\n"), [("*".into(), 80, 12), ("127.0.0.1".into(), 3000, 12), ("::1".into(), 5173, 9)]); }
}
