//! Terminals that go on while the app is closed. When it closes it hands them to a small process of its own (`pty-keep`),
//! which holds them and what they print, and gives them back to the next start. While the app runs there is no such
//! process, and nothing stands between it and its terminals.
use crate::pty::Ends;
use crate::util::{config_dir, show, Res};
use serde_json::{json, Value};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const WORD: &str = "pty-keep";
/// So much of what is printed meanwhile is kept, of each.
const MOST: usize = 4 << 20;
fn dir() -> PathBuf { config_dir().join("run") }
/// A terminal on its way: what is known of it, what is on its screen, and the terminal itself, unless its program has ended.
pub struct Kept { pub about: Value, pub text: Vec<u8>, pub ends: Option<Ends> }
impl Kept { pub fn str(&self, k: &str) -> &str { self.about[k].as_str().unwrap_or("") } pub fn num(&self, k: &str) -> i64 { self.about[k].as_i64().unwrap_or(0) } }

fn put(l: &mut impl Write, v: &Value, text: &[u8]) -> io::Result<()> { let h = v.to_string(); l.write_all(&(h.len() as u32).to_le_bytes())?; l.write_all(&(text.len() as u32).to_le_bytes())?; l.write_all(h.as_bytes())?; l.write_all(text)?; l.flush() }
fn get(l: &mut impl Read) -> io::Result<(Value, Vec<u8>)> {
    let mut n = [0u8; 8]; l.read_exact(&mut n)?; let of = |i: usize| u32::from_le_bytes(n[i..i + 4].try_into().unwrap()) as usize; let (h, t) = (of(0), of(4)); if h > 1 << 20 || t > 1 << 30 { return Err(io::ErrorKind::InvalidData.into()); }
    let mut b = vec![0; h]; l.read_exact(&mut b)?; let mut text = vec![0; t]; l.read_exact(&mut text)?; Ok((serde_json::from_slice(&b).map_err(io::Error::other)?, text))
}

#[cfg(unix)] mod way {
    use super::*;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::os::unix::net::{UnixListener, UnixStream};
    pub type Line = UnixStream;
    pub struct Door(UnixListener);
    fn at() -> PathBuf { dir().join("keep.sock") }
    pub fn open() -> io::Result<Door> { let _ = std::fs::remove_file(at()); UnixListener::bind(at()).map(Door) }
    impl Door { pub fn next(&self) -> io::Result<Line> { self.0.accept().map(|x| x.0) } }
    pub fn call() -> io::Result<Line> { UnixStream::connect(at()) }
    pub fn shut() { let _ = std::fs::remove_file(at()); }
    /// The terminal goes along with one byte.
    pub fn send(l: &mut Line, e: &Ends, _other: i64) -> io::Result<()> { hand(l, e.0.as_raw_fd()) }
    fn hand(l: &Line, fd: RawFd) -> io::Result<()> { unsafe {
        let mut b = [1u8]; let mut v = libc::iovec { iov_base: b.as_mut_ptr().cast(), iov_len: 1 }; let mut c = [0u64; 8]; let mut m: libc::msghdr = std::mem::zeroed();
        (m.msg_iov, m.msg_iovlen, m.msg_control) = (&mut v, 1, c.as_mut_ptr().cast()); m.msg_controllen = libc::CMSG_SPACE(size_of::<RawFd>() as u32) as _;
        let h = libc::CMSG_FIRSTHDR(&m); ((*h).cmsg_level, (*h).cmsg_type, (*h).cmsg_len) = (libc::SOL_SOCKET, libc::SCM_RIGHTS, libc::CMSG_LEN(size_of::<RawFd>() as u32) as _); std::ptr::write_unaligned(libc::CMSG_DATA(h).cast::<RawFd>(), fd);
        if libc::sendmsg(l.as_raw_fd(), &m, 0) == 1 { Ok(()) } else { Err(io::Error::last_os_error()) }
    } }
    pub fn receive(l: &mut Line, _other: i64) -> io::Result<Ends> { unsafe {
        let mut b = [0u8]; let mut v = libc::iovec { iov_base: b.as_mut_ptr().cast(), iov_len: 1 }; let mut c = [0u64; 8]; let mut m: libc::msghdr = std::mem::zeroed();
        (m.msg_iov, m.msg_iovlen, m.msg_control, m.msg_controllen) = (&mut v, 1, c.as_mut_ptr().cast(), size_of_val(&c) as _);
        if libc::recvmsg(l.as_raw_fd(), &mut m, 0) != 1 { return Err(io::Error::last_os_error()); } let h = libc::CMSG_FIRSTHDR(&m); if h.is_null() || (*h).cmsg_type != libc::SCM_RIGHTS { return Err(io::ErrorKind::InvalidData.into()); }
        let fd = std::ptr::read_unaligned(libc::CMSG_DATA(h).cast::<RawFd>()); libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC); Ok(Ends(OwnedFd::from_raw_fd(fd)))
    } }
    /// Read what it prints till someone wants it (`stop`) or nothing holds it any more. True: that is so.
    pub struct Stop(std::io::PipeWriter);
    impl Stop { pub fn now(&self, _t: &std::thread::JoinHandle<bool>) { let _ = (&self.0).write_all(&[1]); } }
    pub fn stop() -> io::Result<(Stop, std::io::PipeReader)> { std::io::pipe().map(|(r, w)| (Stop(w), r)) }
    pub fn listen(e: &Ends, until: std::io::PipeReader, mut heard: impl FnMut(&[u8])) -> bool {
        let mut b = vec![0u8; 64 << 10]; let fd = e.0.as_raw_fd();
        loop {
            if !crate::pty::either(fd, until.as_raw_fd()) { return false; }
            let n = unsafe { libc::read(fd, b.as_mut_ptr().cast(), b.len()) }; if n > 0 { heard(&b[..n as usize]); continue; }
            if n < 0 && matches!(io::Error::last_os_error().raw_os_error(), Some(libc::EAGAIN | libc::EINTR)) { continue; } return true;
        }
    }
}
#[cfg(windows)] mod way {
    use super::*;
    use crate::sys::Handle;
    use std::net::{TcpListener, TcpStream};
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{Foundation::*, Storage::FileSystem::ReadFile, System::{Threading::*, IO::CancelSynchronousIo}};
    pub type Line = TcpStream;
    pub struct Door(TcpListener, String);
    fn at() -> PathBuf { dir().join("keep.json") }
    pub fn open() -> io::Result<Door> { let l = TcpListener::bind(("127.0.0.1", 0))?; let t = crate::util::hex(&crate::util::random_bytes::<32>()); std::fs::write(at(), json!({ "port": l.local_addr()?.port(), "token": t }).to_string())?; Ok(Door(l, t)) }
    impl Door { /** Only who can read our file is let in. */ pub fn next(&self) -> io::Result<Line> { let mut l = self.0.accept()?.0; l.set_read_timeout(Some(Duration::from_secs(5)))?; let mut t = vec![0; self.1.len()]; l.read_exact(&mut t)?; if t != self.1.as_bytes() { return Err(io::ErrorKind::PermissionDenied.into()); } l.set_read_timeout(None)?; Ok(l) } }
    pub fn call() -> io::Result<Line> { let v = crate::config::read_json(&at()).ok_or(io::ErrorKind::NotFound)?; let mut l = TcpStream::connect_timeout(&(std::net::Ipv4Addr::LOCALHOST, v["port"].as_u64().unwrap_or(0) as u16).into(), Duration::from_millis(400)).inspect_err(|_| shut())?; l.write_all(v["token"].as_str().unwrap_or("").as_bytes())?; Ok(l) }
    pub fn shut() { let _ = std::fs::remove_file(at()); }
    /// The app puts copies of its handles into the keeper, and takes them out of it: the keeper only has their numbers.
    pub fn send(l: &mut Line, e: &Ends, other: i64) -> io::Result<()> {
        if other == 0 { return put(l, &json!(e.0.iter().map(|h| h.0 as i64).collect::<Vec<_>>()), &[]); }
        let p = Handle(unsafe { OpenProcess(PROCESS_DUP_HANDLE, 0, other as u32) }); if p.0.is_null() { return Err(io::Error::last_os_error()); } let mut o = vec![];
        for h in &e.0 { let mut n = std::ptr::null_mut(); if unsafe { DuplicateHandle(GetCurrentProcess(), h.0, p.0, &mut n, 0, 0, DUPLICATE_SAME_ACCESS) } == 0 { return Err(io::Error::last_os_error()); } o.push(n as i64); } put(l, &json!(o), &[])
    }
    pub fn receive(l: &mut Line, other: i64) -> io::Result<Ends> {
        let v = get(l)?.0; let l: Vec<HANDLE> = v.as_array().into_iter().flatten().filter_map(Value::as_i64).map(|n| n as HANDLE).collect(); if l.len() != 6 { return Err(io::ErrorKind::InvalidData.into()); } let own = if other == 0 { l } else {
            let p = Handle(unsafe { OpenProcess(PROCESS_DUP_HANDLE, 0, other as u32) }); if p.0.is_null() { return Err(io::Error::last_os_error()); }
            l.into_iter().map(|h| { let mut n = std::ptr::null_mut(); if unsafe { DuplicateHandle(p.0, h, GetCurrentProcess(), &mut n, 0, 0, DUPLICATE_SAME_ACCESS) } == 0 { Err(io::Error::last_os_error()) } else { Ok(n) } }).collect::<io::Result<_>>()? };
        let mut i = own.into_iter().map(Handle); Ok(Ends(std::array::from_fn(|_| i.next().unwrap())))
    }
    pub struct Stop(Arc<std::sync::atomic::AtomicBool>);
    impl Stop { pub fn now(&self, t: &std::thread::JoinHandle<bool>) { self.0.store(true, std::sync::atomic::Ordering::SeqCst); while !t.is_finished() { unsafe { CancelSynchronousIo(t.as_raw_handle() as _); } std::thread::sleep(Duration::from_millis(5)); } } }
    pub fn stop() -> io::Result<(Stop, Arc<std::sync::atomic::AtomicBool>)> { let a = Arc::new(false.into()); Ok((Stop(Arc::clone(&a)), a)) }
    pub fn listen(e: &Ends, until: Arc<std::sync::atomic::AtomicBool>, mut heard: impl FnMut(&[u8])) -> bool {
        let mut b = vec![0u8; 64 << 10];
        loop { let mut n = 0; let ok = unsafe { ReadFile(e.0[1].0, b.as_mut_ptr(), b.len() as u32, &mut n, std::ptr::null_mut()) } != 0; if ok { heard(&b[..n as usize]); } if until.load(std::sync::atomic::Ordering::SeqCst) { return false; } if !ok { return true; } }
    }
}
use way::Line;

/// One that is held.
struct Held { about: Value, text: Arc<Mutex<Vec<u8>>>, ends: Arc<Ends>, stop: way::Stop, thread: std::thread::JoinHandle<bool> }
impl Held {
    fn new(about: Value, text: Vec<u8>, ends: Ends) -> io::Result<Held> {
        let (text, ends) = (Arc::new(Mutex::new(text)), Arc::new(ends)); let (stop, until) = way::stop()?; let (t, e) = (text.clone(), ends.clone());
        let thread = std::thread::Builder::new().stack_size(128 << 10).spawn(move || way::listen(&e, until, |b| heard(&mut t.lock().unwrap(), b)))?; Ok(Held { about, text, ends, stop, thread })
    }
    fn end(self) -> (Value, Vec<u8>, Option<Ends>) { self.stop.now(&self.thread); let over = self.thread.join().unwrap_or(true); let t = std::mem::take(&mut *self.text.lock().unwrap()); (self.about, t, Arc::into_inner(self.ends).filter(|_| !over)) }
}
/// The oldest goes when it is too much, up to the end of a line.
fn heard(t: &mut Vec<u8>, b: &[u8]) { if t.len() + b.len() > MOST { let n = (t.len() + b.len()).saturating_sub(MOST / 2).min(t.len()); let n = n + memchr::memchr(b'\n', &t[n..]).map_or(0, |i| i + 1); t.drain(..n); } t.extend_from_slice(b); }

/// The process that holds them. It ends once it has none.
pub fn run() {
    let door = match way::open() { Ok(d) => d, Err(e) => { eprintln!("[keep] {e}"); return; } }; let all: Arc<Mutex<(Vec<Held>, Instant)>> = Arc::new(Mutex::new((vec![], Instant::now() + Duration::from_secs(10))));
    { let all = all.clone(); std::thread::spawn(move || loop { std::thread::sleep(Duration::from_secs(1)); let a = all.lock().unwrap(); if !a.0.is_empty() { drop(a); std::thread::sleep(Duration::from_secs(4)); } else if a.1 < Instant::now() { way::shut(); std::process::exit(0); } }); }
    loop { let Ok(mut l) = door.next() else { std::thread::sleep(Duration::from_millis(20)); continue }; if let Ok((q, text)) = get(&mut l) { let _ = answer(&mut l, &mut all.lock().unwrap(), q, text); } }
}
fn answer(l: &mut Line, a: &mut (Vec<Held>, Instant), q: Value, text: Vec<u8>) -> io::Result<()> {
    let own = json!({ "keeper": std::process::id() }); let id = q["id"].as_str().unwrap_or("").to_owned(); a.1 = Instant::now() + Duration::from_secs(2); let at = a.0.iter().position(|h| h.about["id"] == id.as_str());
    match q["do"].as_str().unwrap_or("") {
        "list" => { let mut o = own; o["all"] = a.0.iter().map(|h| { let mut v = h.about.clone(); v["ended"] = json!(h.thread.is_finished()); v }).collect(); put(l, &o, &[]) }
        "give" => { put(l, &own, &[])?; let e = way::receive(l, 0)?; if let Some(i) = at { a.0.remove(i).end(); } a.0.push(Held::new(q["about"].clone(), text, e)?); put(l, &own, &[]) }
        "take" => { let Some(i) = at else { return put(l, &json!({ "none": true }), &[]) }; let (about, t, e) = a.0.remove(i).end(); let mut o = own; o["about"] = about; o["there"] = json!(e.is_some()); put(l, &o, &t)?; if let Some(e) = &e { way::send(l, e, 0)?; } let _ = get(l); Ok(()) }
        "end" => { if let Some(i) = at { let (about, _, e) = a.0.remove(i).end(); if e.is_some() { end(about["pid"].as_i64().unwrap_or(0) as i32); } } put(l, &own, &[]) }
        _ => Ok(()),
    }
}
/// Hang up, as closing a terminal window does.
pub fn end(pid: i32) { if pid > 1 { #[cfg(unix)] unsafe { libc::kill(pid, libc::SIGHUP); } #[cfg(windows)] crate::sys::kill_tree(pid); } }

/// The keeper that is there, or a new one. It runs from a copy: the app's own file can be replaced meanwhile.
fn keeper() -> io::Result<Line> {
    if let Ok(l) = way::call() { return Ok(l); }
    use crate::sys::fs::DirBuilderExt; std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir())?;
    let own = crate::util::real(std::env::current_exe()?).unwrap_or_default(); let exe = dir().join(if cfg!(windows) { "terminalvibe-keep.exe" } else { "terminalvibe-keep" });
    let stamp = |p: &std::path::Path| p.metadata().ok().map(|m| (m.len(), m.modified().ok())); if stamp(&own).map(|s| s.0) != stamp(&exe).map(|s| s.0) || stamp(&own).and_then(|s| s.1) > stamp(&exe).and_then(|s| s.1) { let new = exe.with_extension("new"); std::fs::copy(&own, &new)?; std::fs::rename(&new, &exe)?; }
    let mut c = Command::new(&exe); c.arg(WORD).current_dir(dir()).env_remove("TERMINALVIBE_PANE_ID").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)] unsafe { use std::os::unix::process::CommandExt; c.pre_exec(|| { libc::setsid(); let mut none: libc::sigset_t = std::mem::zeroed(); libc::sigemptyset(&mut none); libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut()); for s in [libc::SIGHUP, libc::SIGINT, libc::SIGPIPE] { libc::signal(s, libc::SIG_IGN); } Ok(()) }); }
    #[cfg(windows)] { use std::os::windows::process::CommandExt; c.creation_flags(0x0800_0000 | 0x0000_0200); } // no window, a group of its own
    way::shut(); c.spawn()?; let end = Instant::now() + Duration::from_secs(5); loop { std::thread::sleep(Duration::from_millis(10)); match way::call() { Ok(l) => return Ok(l), Err(e) if Instant::now() > end => return Err(e), _ => {} } }
}
/// The app's side: one goes to the keeper.
pub fn give(k: &Kept) -> Res<()> {
    let go = || -> io::Result<()> { let e = k.ends.as_ref().ok_or(io::ErrorKind::NotFound)?; let mut l = keeper()?; put(&mut l, &json!({ "do": "give", "id": k.about["id"], "about": k.about }), &k.text)?; let n = get(&mut l)?.0["keeper"].as_i64().unwrap_or(0); way::send(&mut l, e, n)?; get(&mut l).map(drop) }; go().map_err(|e| e.to_string())
}
/// What it holds. Nothing: there is no keeper.
pub fn list() -> Vec<Value> { let go = || -> io::Result<Value> { let mut l = way::call()?; put(&mut l, &json!({ "do": "list" }), &[])?; Ok(get(&mut l)?.0) }; go().ok().and_then(|v| v["all"].as_array().cloned()).unwrap_or_default() }
pub fn take(id: &str) -> Option<Kept> {
    let go = || -> io::Result<Option<Kept>> { let mut l = way::call()?; put(&mut l, &json!({ "do": "take", "id": id }), &[])?; let (v, text) = get(&mut l)?; if v["none"] == true { return Ok(None); } let ends = if v["there"] == true { Some(way::receive(&mut l, v["keeper"].as_i64().unwrap_or(0))?) } else { None }; put(&mut l, &json!({}), &[])?; Ok(Some(Kept { about: v["about"].clone(), text, ends })) }; go().inspect_err(|e| eprintln!("[keep] {e}")).ok()?
}
pub fn forget(id: &str) { let go = || -> io::Result<()> { let mut l = way::call()?; put(&mut l, &json!({ "do": "end", "id": id }), &[])?; get(&mut l).map(drop) }; let _ = go(); }
/// Nothing is to be kept any more: the copy goes too.
pub fn tidy() { if way::call().is_err() { let _ = std::fs::remove_file(dir().join(if cfg!(windows) { "terminalvibe-keep.exe" } else { "terminalvibe-keep" })); } }
pub fn folder() -> String { show(&dir()) }

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn messages() { let mut b = vec![]; put(&mut b, &json!({ "a": 1 }), b"hi\n").unwrap(); let (v, t) = get(&mut &b[..]).unwrap(); assert_eq!((v["a"].as_i64(), &t[..]), (Some(1), &b"hi\n"[..])); assert!(get(&mut &b[..7]).is_err()); }
    #[test] fn the_oldest_goes() { let mut t = vec![]; let l = b"0123456789abcde\n"; for _ in 0..MOST / 16 + 1000 { heard(&mut t, l); } assert!(t.len() <= MOST && t.len() >= MOST / 2 - 16); assert!(t.starts_with(l) && t.ends_with(l)); heard(&mut t, &vec![b'x'; MOST]); assert!(t.ends_with(b"x")); }
}
