use std::collections::HashMap;
use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Wdk::System::Threading::NtQueryInformationProcess;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Threading::*;

pub mod libc {
    pub use ::libc::{time, time_t, tm, SIGINT, SIGTERM};
    extern "C" { #[link_name = "_mktime64"] pub fn mktime(t: *mut tm) -> time_t; }
    pub const SIGHUP: i32 = 1;
    pub const O_NONBLOCK: i32 = 0;
    pub unsafe fn localtime_r(t: *const time_t, o: *mut tm) -> *mut tm { ::libc::localtime_s(o, t); o }
    pub unsafe fn gmtime_r(t: *const time_t, o: *mut tm) -> *mut tm { ::libc::gmtime_s(o, t); o }
    /// A program can only be ended here, not asked to end. 0 asks whether it is there.
    pub unsafe fn kill(pid: i32, sig: i32) -> i32 {
        if pid < 0 { super::kill_tree(-pid); return 0; }
        if sig == 0 { return if super::alive(pid) { 0 } else { -1 }; }
        if super::end(pid) { 0 } else { -1 }
    }
}
/// Files in the user's folder are the user's own already: Windows has no mode bits.
pub mod fs {
    use std::os::windows::fs::MetadataExt as M;
    pub trait OpenOptionsExt { fn mode(&mut self, _: u32) -> &mut Self; fn custom_flags(&mut self, _: i32) -> &mut Self; }
    impl OpenOptionsExt for std::fs::OpenOptions { fn mode(&mut self, _: u32) -> &mut Self { self } fn custom_flags(&mut self, _: i32) -> &mut Self { self } }
    pub trait DirBuilderExt { fn mode(&mut self, _: u32) -> &mut Self; }
    impl DirBuilderExt for std::fs::DirBuilder { fn mode(&mut self, _: u32) -> &mut Self { self } }
    pub trait MetadataExt { fn ino(&self) -> u64; fn dev(&self) -> u64; fn mtime(&self) -> i64; fn mtime_nsec(&self) -> i64; fn ctime(&self) -> i64; fn ctime_nsec(&self) -> i64; }
    const SINCE_1601: i64 = 116_444_736_000_000_000;
    fn ticks(m: &std::fs::Metadata) -> i64 { M::last_write_time(m) as i64 - SINCE_1601 }
    impl MetadataExt for std::fs::Metadata {
        /// When it was made: another file under the same name is another file.
        fn ino(&self) -> u64 { M::creation_time(self) }
        fn dev(&self) -> u64 { 0 }
        fn mtime(&self) -> i64 { ticks(self).div_euclid(10_000_000) }
        fn mtime_nsec(&self) -> i64 { ticks(self).rem_euclid(10_000_000) * 100 }
        fn ctime(&self) -> i64 { self.mtime() }
        fn ctime_nsec(&self) -> i64 { self.mtime_nsec() }
    }
    pub trait FileExt { fn read_at(&self, b: &mut [u8], at: u64) -> std::io::Result<usize>; fn read_exact_at(&self, b: &mut [u8], at: u64) -> std::io::Result<()>; }
    impl FileExt for std::fs::File {
        fn read_at(&self, b: &mut [u8], at: u64) -> std::io::Result<usize> { std::os::windows::fs::FileExt::seek_read(self, b, at) }
        fn read_exact_at(&self, mut b: &mut [u8], mut at: u64) -> std::io::Result<()> { while !b.is_empty() { let n = self.read_at(b, at)?; if n == 0 { return Err(std::io::ErrorKind::UnexpectedEof.into()); } b = &mut b[n..]; at += n as u64; } Ok(()) }
    }
}
pub mod process {
    pub trait CommandExt { fn process_group(&mut self, _: i32) -> &mut Self; fn exec(&mut self) -> std::io::Error; }
    impl CommandExt for std::process::Command {
        fn process_group(&mut self, _: i32) -> &mut Self { self }
        /// Its window is a program of its own: the console gets its prompt back.
        fn exec(&mut self) -> std::io::Error { match self.spawn() { Ok(_) => std::process::exit(0), Err(e) => e } }
    }
    pub trait ExitStatusExt { fn signal(&self) -> Option<i32>; }
    impl ExitStatusExt for std::process::ExitStatus { fn signal(&self) -> Option<i32> { None } }
}

pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> { s.as_ref().encode_wide().chain([0]).collect() }
pub struct Handle(pub HANDLE);
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Drop for Handle { fn drop(&mut self) { if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE { unsafe { CloseHandle(self.0); } } } }
fn open(pid: i32, access: u32) -> Option<Handle> { if pid <= 0 { return None; } let h = unsafe { OpenProcess(access, 0, pid as u32) }; (!h.is_null()).then_some(Handle(h)) }

// ── Starting programs ──
/// npm's `.cmd` files only start `node <script>` or a program: that itself is started, so arguments arrive as they are and
/// no console flashes up. Codex' script starts a program of its own, which is started directly too.
pub fn behind(bin: &Path) -> Option<(PathBuf, Vec<String>)> {
    if !bin.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat")) { return None; }
    let t = std::fs::read_to_string(bin).ok()?;
    let at = crate::util::re!(r#"(?i)"%dp0%\\([^"]+\.(?:js|cjs|mjs|exe))""#).captures_iter(&t).map(|c| c[1].to_owned()).find(|p| !p.eq_ignore_ascii_case("node.exe"))?;
    let to = bin.parent()?.join(&at);
    if at.to_ascii_lowercase().ends_with(".exe") { return Some((to, vec![])); }
    if at.to_ascii_lowercase().replace('/', "\\").ends_with("@openai\\codex\\bin\\codex.js") {
        let own = to.parent()?.parent()?;
        let (pkg, triple) = if cfg!(target_arch = "aarch64") { ("codex-win32-arm64", "aarch64-pc-windows-msvc") } else { ("codex-win32-x64", "x86_64-pc-windows-msvc") };
        for d in [own.join("node_modules\\@openai").join(pkg).join("vendor"), own.parent()?.join(pkg).join("vendor"), own.join("vendor")] { let e = d.join(triple).join("bin\\codex.exe"); if e.is_file() { return Some((e, vec![])); } }
    }
    let node = Some(bin.with_file_name("node.exe")).filter(|n| n.is_file()).or_else(|| crate::util::which("node", &crate::util::env()))?;
    Some((node, vec![to.to_string_lossy().into_owned()]))
}
/// A program without a console window of its own.
pub fn command(file: impl AsRef<OsStr>) -> Command {
    let f = file.as_ref();
    let mut c = match behind(Path::new(f)) { Some((p, a)) => { let mut c = Command::new(p); c.args(a); c } None => Command::new(f) };
    std::os::windows::process::CommandExt::creation_flags(&mut c, CREATE_NO_WINDOW);
    c
}
/// Arguments as one line, the way programs take it apart again.
pub fn line<'a>(args: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::new();
    for a in args {
        if !out.is_empty() { out.push(' '); }
        if !a.is_empty() && !a.contains([' ', '\t', '\n', '\x0b', '"']) { out += a; continue; }
        out.push('"');
        let mut slashes = 0;
        for c in a.chars() {
            if c == '\\' { slashes += 1; } else { if c == '"' { out.extend(std::iter::repeat_n('\\', slashes + 1)); } slashes = 0; }
            out.push(c);
        }
        out.extend(std::iter::repeat_n('\\', slashes));
        out.push('"');
    }
    out
}
pub fn wait_end(pid: i32) { if let Some(h) = open(pid, PROCESS_SYNCHRONIZE) { unsafe { WaitForSingleObject(h.0, INFINITE); } } }
pub fn alive(pid: i32) -> bool { open(pid, PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION).is_some_and(|h| unsafe { WaitForSingleObject(h.0, 0) } == WAIT_TIMEOUT) }
pub fn end(pid: i32) -> bool { open(pid, PROCESS_TERMINATE).is_some_and(|h| unsafe { TerminateProcess(h.0, 1) } != 0) }
/// A program and all it started, the last ones first.
pub fn kill_tree(pid: i32) {
    let all = list();
    let mut l = vec![pid];
    let mut i = 0;
    while i < l.len() { let up = l[i]; for p in all.iter().filter(|p| p.ppid == up) { if !l.contains(&p.pid) { l.push(p.pid); } } i += 1; }
    for p in l.iter().rev() { end(*p); }
}
pub fn random(b: &mut [u8]) { use windows_sys::Win32::Security::Cryptography::*; assert_eq!(unsafe { BCryptGenRandom(std::ptr::null_mut(), b.as_mut_ptr(), b.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }, 0, "no random numbers"); }

/// Being told to stop: Ctrl+C, or the console closing.
pub struct Stop;
static STOP: (Mutex<bool>, std::sync::Condvar) = (Mutex::new(false), std::sync::Condvar::new());
impl Stop {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Stop {
        unsafe extern "system" fn told(_: u32) -> i32 { *STOP.0.lock().unwrap() = true; STOP.1.notify_all(); std::thread::sleep(Duration::from_secs(4)); 1 }
        unsafe { windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(told), 1); }
        Stop
    }
    pub fn wait(&self) { let mut s = STOP.0.lock().unwrap(); while !*s { s = STOP.1.wait(s).unwrap(); } }
}

// ── Processes ──
#[derive(Clone, Debug)]
/// `cpu` in seconds, `start` in 100 ns since 1601, `name` without `.exe`.
pub struct Process { pub pid: i32, pub ppid: i32, pub name: String, pub cpu: f64, pub start: u64, pub mem: u64, /** What of it nobody shares. */ pub own: u64 }
#[link(name = "ntdll")]
extern "system" { fn NtQuerySystemInformation(class: i32, to: *mut c_void, len: u32, need: *mut u32) -> i32; }
fn get<T: Copy>(b: &[u8], at: usize) -> Option<T> { (at + size_of::<T>() <= b.len()).then(|| unsafe { std::ptr::read_unaligned(b.as_ptr().add(at).cast()) }) }

/// Every process, in one question to the system.
pub fn list() -> Vec<Process> {
    let mut b: Vec<u64> = vec![0; 32 << 10];
    let mut need = 0;
    loop {
        let r = unsafe { NtQuerySystemInformation(5, b.as_mut_ptr().cast(), (b.len() * 8) as u32, &mut need) };
        if r == 0 { break; }
        if r != 0xC000_0004u32 as i32 || b.len() > 8 << 20 { return vec![]; }
        b.resize((b.len() * 2).max(need as usize / 8 + 8192), 0);
    }
    let whole = unsafe { std::slice::from_raw_parts(b.as_ptr().cast::<u8>(), b.len() * 8) };
    let (mut out, mut at) = (vec![], 0usize);
    loop {
        let e = &whole[at..];
        let g = |o: usize| get::<u64>(e, o).unwrap_or(0);
        let (len, name) = (get::<u16>(e, 0x38).unwrap_or(0) as usize / 2, g(0x40) as *const u16);
        let name = if name.is_null() || len == 0 { String::new() } else { String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(name, len) }) };
        if g(0x50) != 0 { out.push(Process { pid: g(0x50) as i32, ppid: g(0x58) as i32, name: super::program(&name).to_owned(), cpu: (g(0x28) + g(0x30)) as f64 / 1e7, start: g(0x20), mem: g(0x90), own: g(0x08) }); }
        match get::<u32>(e, 0) { Some(n) if n > 0 => at += n as usize, _ => break }
    }
    // A parent's number can belong to another program by now, started later: that is no parent.
    let born: HashMap<i32, u64> = out.iter().map(|p| (p.pid, p.start)).collect();
    for p in &mut out { if born.get(&p.ppid).is_none_or(|s| *s > p.start) { p.ppid = 0; } }
    out
}
/// The same, at most a tenth of a second old.
pub fn recent() -> Arc<Vec<Process>> {
    static LAST: Mutex<Option<(Instant, Arc<Vec<Process>>)>> = Mutex::new(None);
    let mut l = LAST.lock().unwrap();
    if let Some((_, v)) = l.as_ref().filter(|l| l.0.elapsed() < Duration::from_millis(100)) { return v.clone(); }
    let v = Arc::new(list());
    *l = Some((Instant::now(), v.clone()));
    v
}
pub fn process(pid: i32) -> Option<Process> { recent().iter().find(|p| p.pid == pid).cloned() }

/// The block with a program's folder, command line and variables, in its own memory.
struct Inside { h: Handle, at: usize }
impl Inside {
    fn of(pid: i32) -> Option<Inside> {
        let h = open(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ)?;
        let mut b = [0usize; 6];
        if unsafe { NtQueryInformationProcess(h.0, 0, b.as_mut_ptr().cast(), size_of_val(&b) as u32, std::ptr::null_mut()) } != 0 || b[1] == 0 { return None; }
        let mut i = Inside { h, at: 0 };
        i.at = i.word(b[1] + 0x20)?;
        (i.at != 0).then_some(i)
    }
    fn bytes(&self, at: usize, n: usize) -> Option<Vec<u8>> { let (mut b, mut got) = (vec![0u8; n], 0); (unsafe { ReadProcessMemory(self.h.0, at as *const c_void, b.as_mut_ptr().cast(), n, &mut got) } != 0 && got == n).then_some(b) }
    fn word(&self, at: usize) -> Option<usize> { get(&self.bytes(at, 8)?, 0) }
    fn wide(&self, at: usize, bytes: usize) -> Option<Vec<u16>> { Some(self.bytes(at, bytes & !1)?.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect()) }
    fn text(&self, off: usize) -> Option<Vec<u16>> { let n = get::<u16>(&self.bytes(self.at + off, 2)?, 0)? as usize; if n == 0 { return Some(vec![]); } self.wide(self.word(self.at + off + 8)?, n) }
}
/// The folder a program works in. PowerShell keeps its own to itself.
pub fn cwd(pid: i32) -> Option<PathBuf> { let t = Inside::of(pid)?.text(0x38)?; let p = PathBuf::from(std::ffi::OsString::from_wide(&t)); let s = p.to_string_lossy(); Some(if s.len() > 3 { s.trim_end_matches('\\').into() } else { p }) }
pub fn split(line: &[u16]) -> Vec<String> {
    if line.is_empty() { return vec![]; }
    let l: Vec<u16> = line.iter().copied().chain([0]).collect();
    let mut n = 0;
    unsafe {
        let v = windows_sys::Win32::UI::Shell::CommandLineToArgvW(l.as_ptr(), &mut n);
        if v.is_null() { return vec![]; }
        let out = (0..n as usize).map(|i| { let p = *v.add(i); let mut e = 0; while *p.add(e) != 0 { e += 1; } String::from_utf16_lossy(std::slice::from_raw_parts(p, e)) }).collect();
        LocalFree(v.cast());
        out
    }
}
/// A program's arguments, and the pane it was started in.
#[derive(Default, Debug)]
pub struct Details { pub args: Vec<String>, pub pane: Option<String> }
/// They don't change: read once for each program.
pub fn details(pid: i32, start: u64) -> Arc<Details> {
    type Memo = HashMap<i32, (u64, Arc<Details>, Instant)>;
    static MEMO: LazyLock<Mutex<Memo>> = LazyLock::new(Default::default);
    let mut m = MEMO.lock().unwrap();
    if let Some(e) = m.get_mut(&pid).filter(|e| e.0 == start) { e.2 = Instant::now(); return e.1.clone(); }
    if m.len() > 2000 { m.retain(|_, e| e.2.elapsed() < Duration::from_secs(60)); }
    let mut d = Details::default();
    if let Some(i) = Inside::of(pid) {
        d.args = i.text(0x70).map(|t| split(&t)).unwrap_or_default();
        let env = i.word(i.at + 0x80).zip(i.word(i.at + 0x3F0)).filter(|(p, n)| *p != 0 && *n < 1 << 20).and_then(|(p, n)| i.wide(p, n)).unwrap_or_default();
        let key: Vec<u16> = "TERMINALVIBE_PANE_ID=".encode_utf16().collect();
        d.pane = env.split(|c| *c == 0).find_map(|v| v.strip_prefix(&key[..])).map(String::from_utf16_lossy).filter(|p| !p.is_empty());
    }
    let d = Arc::new(d);
    m.insert(pid, (start, d.clone(), Instant::now()));
    d
}
pub fn args(pid: i32) -> Vec<String> { process(pid).map(|p| details(pid, p.start).args.clone()).unwrap_or_default() }
/// Who has a file open.
pub fn holder(file: &Path) -> Option<i32> {
    use windows_sys::Win32::System::RestartManager::*;
    if !file.exists() { return None; }
    let (mut s, mut key) = (0u32, [0u16; 40]);
    unsafe {
        if RmStartSession(&mut s, 0, key.as_mut_ptr()) != 0 { return None; }
        let f = wide(file);
        let (mut need, mut n, mut why) = (0u32, 4u32, 0u32);
        let mut l: [RM_PROCESS_INFO; 4] = std::mem::zeroed();
        let ok = RmRegisterResources(s, 1, &f.as_ptr(), 0, std::ptr::null(), 0, std::ptr::null()) == 0 && RmGetList(s, &mut need, &mut n, l.as_mut_ptr(), &mut why) == 0;
        RmEndSession(s);
        (ok && n > 0).then(|| l[0].Process.dwProcessId as i32)
    }
}

// ── The computer ──
/// Address, port and owner of everything that waits for connections.
pub fn listeners() -> Vec<(String, u16, i32)> {
    use windows_sys::Win32::NetworkManagement::IpHelper::*;
    let table = |v6: bool| unsafe {
        let mut n = 0u32;
        let fam = if v6 { 23 } else { 2 };
        GetExtendedTcpTable(std::ptr::null_mut(), &mut n, 0, fam, TCP_TABLE_OWNER_PID_LISTENER, 0);
        let mut b = vec![0u64; n as usize / 8 + 512];
        n = (b.len() * 8) as u32;
        if GetExtendedTcpTable(b.as_mut_ptr().cast(), &mut n, 0, fam, TCP_TABLE_OWNER_PID_LISTENER, 0) != 0 { b.fill(0); }
        b
    };
    let port = |p: u32| u16::from_be(p as u16);
    let mut out = vec![];
    let (a, b) = (table(false), table(true));
    unsafe {
        let t = a.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>();
        for r in std::slice::from_raw_parts((&raw const (*t).table).cast::<MIB_TCPROW_OWNER_PID>(), (*t).dwNumEntries as usize) { out.push((std::net::Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes()).to_string(), port(r.dwLocalPort), r.dwOwningPid as i32)); }
        let t = b.as_ptr().cast::<MIB_TCP6TABLE_OWNER_PID>();
        for r in std::slice::from_raw_parts((&raw const (*t).table).cast::<MIB_TCP6ROW_OWNER_PID>(), (*t).dwNumEntries as usize) { let i = std::net::Ipv6Addr::from(r.ucLocalAddr); out.push((i.to_ipv4_mapped().map_or(i.to_string(), |m| m.to_string()), port(r.dwLocalPort), r.dwOwningPid as i32)); }
    }
    out
}
/// Time the processors were idle, and all of it.
pub fn processor() -> (u64, u64) {
    let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 3];
    unsafe { let p = t.as_mut_ptr(); GetSystemTimes(p, p.add(1), p.add(2)); }
    let v = t.map(|f| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64);
    (v[0], v[1] + v[2]) // the kernel's time counts the idle one in
}
/// All memory, and what is free.
pub fn memory() -> (u64, u64) {
    use windows_sys::Win32::System::SystemInformation::*;
    unsafe { let mut m: MEMORYSTATUSEX = std::mem::zeroed(); m.dwLength = size_of::<MEMORYSTATUSEX>() as u32; GlobalMemoryStatusEx(&mut m); (m.ullTotalPhys, m.ullAvailPhys) }
}
pub fn addresses() -> Vec<std::net::Ipv4Addr> {
    use windows_sys::Win32::NetworkManagement::IpHelper::*;
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    let mut out = vec![];
    unsafe {
        let mut n = 64u32 << 10;
        let mut b = vec![0u64; n as usize / 8];
        if GetAdaptersAddresses(AF_INET as u32, GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER, std::ptr::null(), b.as_mut_ptr().cast(), &mut n) != 0 { return out; }
        let mut p = b.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while let Some(a) = p.as_ref() {
            let mut u = a.FirstUnicastAddress;
            while let Some(x) = u.as_ref() {
                if a.IfType != 24 && a.OperStatus == 1 && !x.Address.lpSockaddr.is_null() { out.push(std::net::Ipv4Addr::from((*x.Address.lpSockaddr.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr.to_ne_bytes())); }
                u = x.Next;
            }
            p = a.Next;
        }
    }
    out
}
/// Not Windows itself, but Wine.
pub fn wine() -> bool {
    use windows_sys::Win32::System::LibraryLoader::*;
    static IS: LazyLock<bool> = LazyLock::new(|| unsafe { let h = GetModuleHandleA(c"ntdll.dll".as_ptr().cast()); !h.is_null() && GetProcAddress(h, c"wine_get_version".as_ptr().cast()).is_some() });
    *IS
}
pub fn hostname() -> String { std::env::var("COMPUTERNAME").unwrap_or_default() }
/// Open with the program Windows has for it.
pub fn shell_open(target: &str) -> bool {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let (o, t) = (wide("open"), wide(target));
    unsafe { ShellExecuteW(std::ptr::null_mut(), o.as_ptr(), t.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) as isize > 32 }
}
pub fn reveal(p: &Path) -> bool {
    let mut c = Command::new("explorer.exe");
    std::os::windows::process::CommandExt::raw_arg(&mut c, format!("/select,\"{}\"", p.display()));
    c.spawn().is_ok()
}
/// To the Recycle Bin.
pub fn recycle(p: &Path) -> bool {
    use windows_sys::Win32::UI::Shell::*;
    let mut f = wide(p); f.push(0);
    let mut o: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    (o.wFunc, o.pFrom, o.fFlags) = (FO_DELETE, f.as_ptr(), (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI) as u16);
    (unsafe { SHFileOperationW(&mut o) }) == 0 && o.fAnyOperationsAborted == 0
}
pub fn set_mode(_: &Path, _: u32) -> std::io::Result<()> { Ok(()) }
pub fn write_all_at(f: &std::fs::File, mut b: &[u8], mut at: u64) -> std::io::Result<()> { while !b.is_empty() { let n = std::os::windows::fs::FileExt::seek_write(f, b, at)?; if n == 0 { return Err(std::io::ErrorKind::WriteZero.into()); } b = &b[n..]; at += n as u64; } Ok(()) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sees_processes() {
        let me = std::process::id() as i32;
        std::env::set_var("TERMINALVIBE_PANE_ID", "test-pane");
        let mut c = command("cmd.exe");
        let mut c = c.args(["/k", "rem", "a b"]).current_dir("C:\\windows").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
        let pid = c.id() as i32;
        std::thread::sleep(Duration::from_millis(500));
        let l = list();
        let p = l.iter().find(|p| p.pid == pid).expect("the child is listed");
        assert_eq!((p.ppid, p.name.to_lowercase()), (me, "cmd".into()));
        assert!(p.start > 0 && p.mem > 0, "{p:?}");
        let d = details(pid, p.start);
        assert_eq!((d.args[1..].to_vec(), d.pane.as_deref()), (vec!["/k".to_string(), "rem".into(), "a b".into()], Some("test-pane")));
        assert_eq!(cwd(pid).unwrap().to_string_lossy().to_lowercase(), "c:\\windows");
        assert!(alive(pid));
        kill_tree(pid);
        c.wait().unwrap();
        assert!(!alive(pid) && alive(me));
    }
    #[test]
    fn sees_the_computer() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let own = listeners().into_iter().find(|l| l.0 == "127.0.0.1" && l.1 == port).expect("our own port").2;
        assert!(own == std::process::id() as i32 || wine() && own == 0); // Wine doesn't always know whose it is
        let (t, f) = memory(); assert!(t > f && f > 0);
        let (i, a) = processor(); assert!(a >= i && a > 0);
        assert!(!hostname().is_empty());
        let mut b = [0; 16]; random(&mut b); assert_ne!(b, [0; 16]);
    }
    #[test]
    fn arguments_survive() {
        let a = ["a b", "", "c\"d", "e\\", "f g\\", "h\\\"i"];
        let l: Vec<u16> = line(["x.exe"].into_iter().chain(a)).encode_utf16().collect();
        assert_eq!(split(&l)[1..], a.map(String::from));
    }
    #[test]
    fn npm_files_are_looked_through() {
        let d = std::env::temp_dir().join(format!("tv-npm-{}", crate::util::random36(8)));
        std::fs::create_dir_all(d.join("node_modules\\x")).unwrap();
        std::fs::write(d.join("node.exe"), "").unwrap();
        std::fs::write(d.join("tool"), "#!/bin/sh\n").unwrap();
        std::fs::write(d.join("tool.cmd"), "@ECHO off\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n)\r\n\"%_prog%\"  \"%dp0%\\node_modules\\x\\cli.js\" %*\r\n").unwrap();
        std::fs::write(d.join("own.cmd"), "\"%dp0%\\node_modules\\x\\own.exe\" %*\r\n").unwrap();
        let env = crate::util::Env::from([("PATH".into(), d.to_string_lossy().into_owned())]);
        let f = crate::util::which("tool", &env).unwrap();
        assert_eq!(f, d.join("tool.cmd"));
        assert_eq!(behind(&f), Some((d.join("node.exe"), vec![d.join("node_modules\\x\\cli.js").to_string_lossy().into_owned()])));
        assert_eq!(behind(&d.join("own.cmd")), Some((d.join("node_modules\\x\\own.exe"), vec![])));
        std::fs::remove_dir_all(d).unwrap();
    }
}
