//! Terminals on Windows (ConPTY). Its pipes can't be waited for together with anything else, so one thread reads and one
//! waits for the program's end; the terminal's own thread sleeps until one of them, an ack or a deadline wakes it.
use crate::flow::{Flow, Utf8Stream};
use crate::sys::{self, wide, Handle};
use crate::util::Env;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering::*};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows_sys::Win32::System::{Console::*, Pipes::CreatePipe, Threading::*};

/// What is still painted after the program has ended.
const EXIT_DRAIN: Duration = Duration::from_millis(1000);
/// Output waiting here before the program has to wait.
const ROOM: usize = 256 << 10;

pub trait Sink: Send + 'static {
    fn data(&mut self, text: String);
    /// The process ended by itself (or was killed) and its output has been delivered.
    fn exit(&mut self, code: i32);
}
/// The terminal itself, apart from its program: where keys go, where its screen comes from, the three handles of the
/// console (its orders, a reference, its process), and the program.
pub struct Ends(pub [Handle; 6]);
/// What an HPCON points to, in every Windows that has them (and in Wine).
#[repr(C)] #[derive(Clone, Copy)] struct Inside { orders: HANDLE, reference: HANDLE, process: HANDLE }
fn copy(h: HANDLE) -> io::Result<Handle> { let mut n = std::ptr::null_mut(); check(unsafe { DuplicateHandle(GetCurrentProcess(), h, GetCurrentProcess(), &mut n, 0, 0, DUPLICATE_SAME_ACCESS) })?; Ok(Handle(n)) }
struct Console(HPCON);
unsafe impl Send for Console {}
/// Older Windows waits here until all output is read.
impl Drop for Console { fn drop(&mut self) { unsafe { ClosePseudoConsole(self.0); } } }
#[derive(Default)]
struct Out { bytes: Vec<u8>, eof: bool, ended: bool, woken: bool }
#[derive(Default)]
struct In { left: Vec<u8>, busy: bool }
pub struct Pty {
    pub pid: i32,
    console: Mutex<Option<Console>>,
    keys: Handle,
    input: Mutex<In>,
    out: Mutex<Out>,
    news: Condvar,
    acked: AtomicUsize,
    waiting: AtomicBool,
    scrollback: Arc<AtomicUsize>,
    rows: AtomicI32,
    cols: AtomicI32,
    stopped: AtomicBool,
    /// Given away: its threads end, its program doesn't. And whether they have ended.
    away: AtomicBool, left: (Mutex<bool>, Condvar), ends: Mutex<Option<(Handle, std::thread::JoinHandle<()>)>>, child: Arc<Handle>,
}
fn check(ok: i32) -> io::Result<()> { if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) } }
fn pipe() -> io::Result<(Handle, Handle)> { let (mut r, mut w) = (std::ptr::null_mut(), std::ptr::null_mut()); check(unsafe { CreatePipe(&mut r, &mut w, std::ptr::null(), 64 << 10) })?; Ok((Handle(r), Handle(w))) }
fn coord(cols: u16, rows: u16) -> COORD { COORD { X: cols.clamp(1, 32000) as i16, Y: rows.clamp(1, 32000) as i16 } }

pub struct Spec<'a> { pub file: &'a Path, pub args: &'a [String], pub cwd: &'a Path, pub env: &'a Env, pub cols: u16, pub rows: u16 }

/// The program and its command line. Batch files are run by the command prompt.
fn launch(file: &Path, args: &[String]) -> (std::path::PathBuf, String) {
    let own = sys::behind(file);
    let (file, first) = own.unwrap_or_else(|| (file.into(), vec![]));
    let name = file.to_string_lossy().into_owned();
    let l = sys::line([name.as_str()].into_iter().chain(first.iter().map(String::as_str)).chain(args.iter().map(String::as_str)));
    let batch = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    // Wine's programs don't find the terminal by themselves.
    let l = if sys::wine() { l + " <CON >CON 2>&1" } else if batch { l } else { return (file, l) };
    let cmd = std::env::var("ComSpec").unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into());
    let l = format!("{} /d /s /c \"{l}\"", sys::line([cmd.as_str()]));
    (cmd.into(), l)
}
/// Start a program on a new terminal. `scrollback`: the longest history any terminal keeps (0: unknown, nothing is skipped).
pub fn spawn(spec: Spec, scrollback: Arc<AtomicUsize>, sink: impl Sink) -> io::Result<Arc<Pty>> {
    let (cols, rows) = (spec.cols.max(1), spec.rows.max(1));
    let ((keys_out, keys), (screen, screen_in)) = (pipe()?, pipe()?);
    let mut con: HPCON = 0;
    let r = unsafe { CreatePseudoConsole(coord(cols, rows), keys_out.0, screen_in.0, 0, &mut con) };
    if r < 0 { return Err(io::Error::from_raw_os_error(r)); }
    let con = Console(con);
    drop((keys_out, screen_in)); // the terminal has its own: the end of its output is how we learn it is gone
    let (file, line) = launch(spec.file, spec.args);
    let (file, mut line, cwd) = (wide(&file), wide(line), wide(spec.cwd));
    let mut vars: Vec<(&String, &String)> = spec.env.iter().filter(|(k, _)| !k.is_empty() && !k.contains('\0')).collect();
    vars.sort_by_key(|(k, _)| k.to_uppercase());
    let mut env: Vec<u16> = vars.iter().flat_map(|(k, v)| wide(format!("{k}={}", v.replace('\0', "")))).collect();
    env.extend([0, 0]);
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    unsafe {
        let mut n = 0;
        InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut n);
        let mut list = vec![0usize; n / 8 + 1];
        let mut si: STARTUPINFOEXW = std::mem::zeroed();
        si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES; // none of our own input and output, but the terminal's
        si.lpAttributeList = list.as_mut_ptr().cast();
        check(InitializeProcThreadAttributeList(si.lpAttributeList, 1, 0, &mut n))?;
        let ok = check(UpdateProcThreadAttribute(si.lpAttributeList, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize, con.0 as *const _, size_of::<HPCON>(), std::ptr::null_mut(), std::ptr::null()))
            .and_then(|_| check(CreateProcessW(file.as_ptr(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT, env.as_ptr().cast(), cwd.as_ptr(), &si.StartupInfo, &mut pi)));
        DeleteProcThreadAttributeList(si.lpAttributeList);
        ok?;
    }
    drop(Handle(pi.hThread));
    run(con, keys, screen, Handle(pi.hProcess), pi.dwProcessId as i32, cols, rows, scrollback, sink)
}
/// One that was given back.
pub fn adopt(e: Ends, pid: i32, cols: u16, rows: u16, scrollback: Arc<AtomicUsize>, sink: impl Sink) -> io::Result<Arc<Pty>> {
    use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapAlloc}; let [keys, screen, orders, reference, process, child] = e.0;
    if unsafe { WaitForSingleObject(child.0, 0) } != WAIT_TIMEOUT { return Err(io::ErrorKind::NotFound.into()); }
    // Closing the console frees this.
    let con = unsafe { let p = HeapAlloc(GetProcessHeap(), 0, size_of::<Inside>()).cast::<Inside>(); if p.is_null() { return Err(io::ErrorKind::OutOfMemory.into()); } p.write(Inside { orders: orders.0, reference: reference.0, process: process.0 }); std::mem::forget((orders, reference, process)); Console(p as HPCON) };
    run(con, keys, screen, child, pid, cols, rows, scrollback, sink)
}
#[allow(clippy::too_many_arguments)]
fn run(con: Console, keys: Handle, screen: Handle, child: Handle, pid: i32, cols: u16, rows: u16, scrollback: Arc<AtomicUsize>, sink: impl Sink) -> io::Result<Arc<Pty>> {
    let (child, again) = (Arc::new(child), copy(screen.0)?);
    let pty = Arc::new(Pty { pid, console: Mutex::new(Some(con)), keys, input: Mutex::default(), out: Mutex::default(), news: Condvar::new(), acked: AtomicUsize::new(0), waiting: AtomicBool::new(false), scrollback,
        rows: AtomicI32::new(rows.into()), cols: AtomicI32::new(cols.into()), stopped: AtomicBool::new(false), away: AtomicBool::new(false), left: Default::default(), ends: Mutex::default(), child: child.clone() });
    let thread = |name: &str, f: Box<dyn FnOnce() + Send>| std::thread::Builder::new().name(format!("{name}-{pid}")).stack_size(128 * 1024).spawn(f);
    let p = pty.clone();
    let reads = thread("read", Box::new(move || p.read(screen)))?; *pty.ends.lock().unwrap() = Some((again, reads));
    let p = pty.clone();
    let c = child.clone();
    thread("wait", Box::new(move || { unsafe { WaitForSingleObject(c.0, INFINITE); } p.out.lock().unwrap().ended = true; p.news.notify_all(); }))?;
    let p = pty.clone();
    thread("pty", Box::new(move || p.serve(&child, sink)))?;
    Ok(pty)
}

impl Pty {
    fn wake(&self) { self.out.lock().unwrap().woken = true; self.news.notify_all(); }
    fn read(&self, from: Handle) {
        let mut b = vec![0u8; 64 << 10];
        loop {
            let mut n = 0;
            let ok = unsafe { ReadFile(from.0, b.as_mut_ptr(), b.len() as u32, &mut n, std::ptr::null_mut()) } != 0;
            let mut o = self.out.lock().unwrap();
            if self.away.load(SeqCst) { o.bytes.extend_from_slice(&b[..if ok { n as usize } else { 0 }]); o.eof = true; self.news.notify_all(); return; }
            if !ok { o.eof = true; self.news.notify_all(); return; }
            // Read on after the end: closing the terminal waits for that.
            if self.stopped.load(SeqCst) { continue; }
            o.bytes.extend_from_slice(&b[..n as usize]);
            self.news.notify_all();
            while o.bytes.len() >= ROOM && !self.stopped.load(SeqCst) && !self.away.load(SeqCst) { o = self.news.wait(o).unwrap(); }
        }
    }
    fn put(&self, mut d: &[u8]) { while !d.is_empty() { let mut n = 0; if unsafe { WriteFile(self.keys.0, d.as_ptr(), d.len() as u32, &mut n, std::ptr::null_mut()) } == 0 || n == 0 { return; } d = &d[n as usize..]; } }
    pub fn write(self: &Arc<Self>, data: &[u8]) {
        let mut q = self.input.lock().unwrap();
        // Keystrokes go straight in; a paste could fill the pipe, and must not hold up the window.
        if !q.busy && data.len() <= 4096 { return self.put(data); }
        q.left.extend_from_slice(data);
        if std::mem::replace(&mut q.busy, true) { return; }
        let p = self.clone();
        std::thread::spawn(move || loop { let d = { let mut q = p.input.lock().unwrap(); if q.left.is_empty() || p.stopped.load(SeqCst) { q.busy = false; return; } std::mem::take(&mut q.left) }; p.put(&d); });
    }
    pub fn ack(&self, n: usize) {
        self.acked.fetch_add(n, SeqCst);
        if self.waiting.load(SeqCst) { self.wake(); }
    }
    pub fn size(&self) -> (u16, u16) { (self.cols.load(Relaxed) as u16, self.rows.load(Relaxed) as u16) }
    pub fn resize(&self, cols: u16, rows: u16) {
        if cols == 0 || rows == 0 { return; }
        self.cols.store(cols.into(), Relaxed);
        self.rows.store(rows.into(), Relaxed);
        if let Some(c) = &*self.console.lock().unwrap() { unsafe { ResizePseudoConsole(c.0, coord(cols, rows)); } }
    }
    /// Hang up, as closing a terminal window does. Nothing more is delivered.
    pub fn kill(&self) { self.stopped.store(true, SeqCst); self.wake(); }
    /// Give the terminal away: what it said so far is delivered, the rest is for who has it then.
    pub fn detach(&self) -> io::Result<Ends> {
        use std::os::windows::io::AsRawHandle; use windows_sys::Win32::{Storage::FileSystem::{GetFileType, FILE_TYPE_PIPE}, System::IO::CancelSynchronousIo};
        let e = { let c = self.console.lock().unwrap(); let c = c.as_ref().ok_or(io::ErrorKind::NotFound)?; let i = unsafe { *(c.0 as *const Inside) }; if unsafe { GetFileType(i.orders) } != FILE_TYPE_PIPE { return Err(io::ErrorKind::Unsupported.into()); }
            let screen = self.ends.lock().unwrap().as_ref().map(|e| copy(e.0.0)).ok_or(io::ErrorKind::NotFound)??; Ends([copy(self.keys.0)?, screen, copy(i.orders)?, copy(i.reference)?, copy(i.process)?, copy(self.child.0)?]) };
        self.away.store(true, SeqCst); let reads = self.ends.lock().unwrap().take().ok_or(io::ErrorKind::NotFound)?.1; let end = Instant::now() + Duration::from_secs(3);
        while !reads.is_finished() { unsafe { CancelSynchronousIo(reads.as_raw_handle() as _); } self.news.notify_all(); if Instant::now() > end { return Err(io::ErrorKind::TimedOut.into()); } std::thread::sleep(Duration::from_millis(2)); }
        let (g, w) = self.left.1.wait_timeout_while(self.left.0.lock().unwrap(), Duration::from_secs(3), |l| !*l).unwrap(); drop(g); if w.timed_out() { return Err(io::ErrorKind::TimedOut.into()); } Ok(e)
    }
    /// Everything in the terminal is told that its window closes.
    fn close(&self) { if let Some(c) = self.console.lock().unwrap().take() { std::thread::spawn(move || drop(c)); } }

    fn serve(&self, child: &Handle, mut sink: impl Sink) {
        let (mut flow, mut utf8) = (Flow::new(), Utf8Stream::default());
        let mut until: Option<Instant> = None; // the program has ended: its last output is on the way
        while !self.stopped.load(SeqCst) {
            let now = Instant::now();
            if until.is_some_and(|t| t <= now) { break; }
            self.waiting.store(flow.blocked || flow.paused, SeqCst);
            let acked = self.acked.swap(0, SeqCst);
            let keep = self.scrollback.load(Relaxed);
            flow.keep_lines = if keep > 0 { keep + self.rows.load(Relaxed) as usize + 1 } else { 0 };
            flow.ack(acked, now, &mut |d| sink.data(d));
            let take = !flow.paused || until.is_some();
            let due = flow.deadline().into_iter().chain(until).min();
            let (bytes, over, ended) = {
                let mut o = self.out.lock().unwrap();
                while !(o.woken || self.stopped.load(SeqCst) || take && (!o.bytes.is_empty() || o.eof) || o.ended && until.is_none()) {
                    match due.map(|t| t.saturating_duration_since(Instant::now())) { None => o = self.news.wait(o).unwrap(), Some(d) if d.is_zero() => break, Some(d) => o = self.news.wait_timeout(o, d).unwrap().0 }
                }
                o.woken = false;
                let b = if take { std::mem::take(&mut o.bytes) } else { vec![] };
                if b.len() >= ROOM { self.news.notify_all(); }
                (b, o.eof && o.bytes.is_empty(), o.ended)
            };
            if !bytes.is_empty() { flow.data(utf8.push(&bytes), Instant::now(), &mut |d| sink.data(d)); }
            if over { break; }
            // Closing the terminal makes it paint what is left.
            if ended && until.is_none() { until = Some(Instant::now() + EXIT_DRAIN); self.close(); }
            flow.tick(Instant::now(), &mut |d| sink.data(d));
        }
        if self.away.load(SeqCst) { let b = std::mem::take(&mut self.out.lock().unwrap().bytes); if !b.is_empty() { flow.data(utf8.push(&b), Instant::now(), &mut |d| sink.data(d)); } flow.end(&mut |d| sink.data(d)); std::mem::forget(self.console.lock().unwrap().take()); *self.left.0.lock().unwrap() = true; self.left.1.notify_all(); return; }
        if !self.stopped.swap(true, SeqCst) { flow.end(&mut |d| sink.data(d)); }
        self.news.notify_all();
        self.close();
        let mut code = 0u32;
        unsafe {
            // A program that ignores its window closing is ended.
            if WaitForSingleObject(child.0, 5000) == WAIT_TIMEOUT { sys::kill_tree(self.pid); WaitForSingleObject(child.0, 2000); }
            GetExitCodeProcess(child.0, &mut code);
        }
        sink.exit(code as i32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver, Sender};
    struct Chan(Sender<Result<String, i32>>);
    impl Sink for Chan { fn data(&mut self, t: String) { let _ = self.0.send(Ok(t)); } fn exit(&mut self, c: i32) { let _ = self.0.send(Err(c)); } }
    fn cmd(script: &[&str]) -> (Arc<Pty>, Receiver<Result<String, i32>>) {
        let (tx, rx) = channel();
        let args: Vec<String> = script.iter().map(|s| s.to_string()).collect();
        let env = crate::util::env();
        let f = crate::util::which("cmd", &env).expect("cmd");
        (spawn(Spec { file: &f, args: &args, cwd: Path::new("C:\\"), env: &env, cols: 80, rows: 24 }, Arc::new(AtomicUsize::new(0)), Chan(tx)).unwrap(), rx)
    }
    fn collect(p: &Pty, rx: &Receiver<Result<String, i32>>) -> (String, i32) {
        let mut all = String::new();
        loop { match rx.recv_timeout(Duration::from_secs(20)).expect("terminal went silent") { Ok(t) => { p.ack(crate::flow::utf16_len(&t)); all.push_str(&t); } Err(c) => return (all, c) } }
    }
    #[test]
    fn output_folder_and_exit_code() { let (p, rx) = cmd(&["/c", "echo hello & cd & exit 3"]); let (t, c) = collect(&p, &rx); assert!(t.contains("hello") && t.contains("C:\\"), "{t:?}"); assert_eq!(c, 3); }
    #[test]
    fn typing_reaches_the_shell() {
        let (p, rx) = cmd(&[]);
        p.write(b"echo a%OS%b\r");
        let mut all = String::new();
        while !all.contains("aWindows_NTb") { all.push_str(&rx.recv_timeout(Duration::from_secs(10)).expect("no echo").unwrap()); }
        assert_eq!(crate::sys::cwd(p.pid).unwrap(), Path::new("C:\\"));
        p.write(b"exit 5\r");
        assert_eq!(collect(&p, &rx).1, 5);
    }
    #[test]
    fn closing_ends_the_program() { let (p, rx) = cmd(&[]); std::thread::sleep(Duration::from_millis(300)); p.kill(); collect(&p, &rx); assert!(!crate::sys::alive(p.pid)); }
}
