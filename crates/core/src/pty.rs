//! Terminals: one thread per PTY, asleep in `poll` until there is output, input to write, an ack, a deadline, or the
//! shell exits. No locks are held while data moves, and nothing is polled on a timer.
use crate::flow::{Flow, Utf8Stream};
use crate::util::Env;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const EXIT_DRAIN: Duration = Duration::from_millis(200);

pub trait Sink: Send + 'static {
    fn data(&mut self, text: String);
    /// The process ended by itself (or was killed) and its output has been delivered.
    fn exit(&mut self, code: i32);
}

pub struct Pty {
    pub pid: i32,
    master: OwnedFd,
    wake: OwnedFd,
    waker: OwnedFd,
    #[cfg_attr(target_os = "linux", allow(dead_code))] gone: AtomicBool, // its program has ended, where no descriptor tells
    input: Mutex<Vec<u8>>,
    acked: AtomicUsize,
    waiting: AtomicBool, // the flow is behind: an ack must wake the thread
    scrollback: Arc<AtomicUsize>,
    rows: AtomicI32,
    cols: AtomicI32,
    stopped: AtomicBool,
    /// Given away: its thread ends, its program doesn't. And whether it has ended.
    away: AtomicBool, left: (Mutex<bool>, std::sync::Condvar),
}

/// The terminal itself, apart from its program: who has it has the terminal.
pub struct Ends(pub OwnedFd);
/// Wait for either. True: there is something at the first, and nothing at the second.
pub fn either(a: RawFd, b: RawFd) -> bool { loop { let mut l = [pollfd(a, libc::POLLIN), pollfd(b, libc::POLLIN)]; if ready(&mut l, -1) >= 0 { if l[1].revents != 0 { return false; } if l[0].revents != 0 { return true; } } } }
fn check(r: i32) -> io::Result<i32> { if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r) } }
/// What wakes the thread of a terminal: where it listens, and where to knock.
fn waker() -> io::Result<(OwnedFd, OwnedFd)> {
    unsafe {
        #[cfg(target_os = "linux")] { let w = OwnedFd::from_raw_fd(check(libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK))?); Ok((w.try_clone()?, w)) }
        #[cfg(not(target_os = "linux"))] { let mut p = [0; 2]; check(libc::pipe(p.as_mut_ptr()))?; for f in p { libc::fcntl(f, libc::F_SETFD, libc::FD_CLOEXEC); libc::fcntl(f, libc::F_SETFL, libc::O_NONBLOCK); } Ok((OwnedFd::from_raw_fd(p[0]), OwnedFd::from_raw_fd(p[1]))) }
    }
}
/// `poll`. On macOS that doesn't work with terminals, so `select` stands in there.
fn ready(l: &mut [libc::pollfd], wait: i32) -> i32 {
    #[cfg(not(target_os = "macos"))] return unsafe { libc::poll(l.as_mut_ptr(), l.len() as _, wait) };
    #[cfg(target_os = "macos")] unsafe {
        let (mut r, mut w): (libc::fd_set, libc::fd_set) = std::mem::zeroed(); let mut top = -1;
        for p in l.iter_mut() { p.revents = 0; if p.fd < 0 || p.fd as usize >= libc::FD_SETSIZE { continue; } if p.events & libc::POLLIN != 0 { libc::FD_SET(p.fd, &mut r); } if p.events & libc::POLLOUT != 0 { libc::FD_SET(p.fd, &mut w); } top = top.max(p.fd); }
        let mut t = libc::timeval { tv_sec: (wait / 1000) as _, tv_usec: (wait % 1000 * 1000) as _ }; let n = libc::select(top + 1, &mut r, &mut w, std::ptr::null_mut(), if wait < 0 { std::ptr::null_mut() } else { &mut t });
        if n > 0 { for p in l.iter_mut().filter(|p| p.fd >= 0 && (p.fd as usize) < libc::FD_SETSIZE) { if libc::FD_ISSET(p.fd, &r) { p.revents |= libc::POLLIN; } if libc::FD_ISSET(p.fd, &w) { p.revents |= libc::POLLOUT; } } } n
    }
}
fn pollfd(fd: RawFd, events: i16) -> libc::pollfd { libc::pollfd { fd, events, revents: 0 } }

fn size_of(cols: u16, rows: u16) -> libc::winsize { let c = crate::terms::CELL.load(Relaxed); let n = |a: u32, b: u16| (a * b as u32).min(u16::MAX as u32) as u16; libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: n(c >> 16, cols), ws_ypixel: n(c & 0xffff, rows) } }
fn open(cols: u16, rows: u16) -> io::Result<(OwnedFd, OwnedFd)> {
    let (mut m, mut s) = (0, 0);
    let mut size = size_of(cols, rows);
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        t.c_iflag = libc::ICRNL | libc::IXON | libc::IXANY | libc::IMAXBEL | libc::BRKINT | libc::IUTF8;
        t.c_oflag = libc::OPOST | libc::ONLCR;
        t.c_cflag = libc::CREAD | libc::CS8 | libc::HUPCL;
        t.c_lflag = libc::ICANON | libc::ISIG | libc::IEXTEN | libc::ECHO | libc::ECHOE | libc::ECHOK | libc::ECHOKE | libc::ECHOCTL;
        for (i, c) in [(libc::VEOF, 4), (libc::VEOL, 0xff), (libc::VEOL2, 0xff), (libc::VERASE, 0x7f), (libc::VWERASE, 23), (libc::VKILL, 21), (libc::VREPRINT, 18),
            (libc::VINTR, 3), (libc::VQUIT, 0x1c), (libc::VSUSP, 26), (libc::VSTART, 17), (libc::VSTOP, 19), (libc::VLNEXT, 22), (libc::VDISCARD, 15), (libc::VMIN, 1), (libc::VTIME, 0)] { t.c_cc[i] = c; }
        // Left at 0 they'd be Ctrl+Space, which would stop the program.
        #[cfg(target_os = "macos")] for (i, c) in [(libc::VDSUSP, 25), (libc::VSTATUS, 20)] { t.c_cc[i] = c; }
        libc::cfsetspeed(&mut t, libc::B38400);
        check(libc::openpty(&mut m, &mut s, std::ptr::null_mut(), &mut t, &mut size))?;
        let fds = (OwnedFd::from_raw_fd(m), OwnedFd::from_raw_fd(s));
        check(libc::fcntl(m, libc::F_SETFD, libc::FD_CLOEXEC))?;
        check(libc::fcntl(s, libc::F_SETFD, libc::FD_CLOEXEC))?;
        check(libc::fcntl(m, libc::F_SETFL, libc::O_NONBLOCK))?;
        Ok(fds)
    }
}

pub struct Spec<'a> { pub file: &'a Path, pub args: &'a [String], pub cwd: &'a Path, pub env: &'a Env, pub cols: u16, pub rows: u16 }

/// Start a program on a new terminal. `scrollback`: the longest history any terminal keeps (0: unknown, nothing is skipped).
pub fn spawn(spec: Spec, scrollback: Arc<AtomicUsize>, sink: impl Sink) -> io::Result<Arc<Pty>> {
    let (cols, rows) = (spec.cols.max(1), spec.rows.max(1));
    let (master, slave) = open(cols, rows)?;
    let mut c = Command::new(spec.file);
    c.args(spec.args).current_dir(spec.cwd).env_clear().envs(spec.env)
        .stdin(Stdio::from(slave.try_clone()?)).stdout(Stdio::from(slave.try_clone()?)).stderr(Stdio::from(slave));
    unsafe {
        c.pre_exec(|| {
            check(libc::setsid())?;
            check(libc::ioctl(0, libc::TIOCSCTTY as _, 0))?;
            // Chromium blocks and ignores signals in this process; a shell must start with the defaults.
            let mut none: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut none);
            libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
            for s in 1..32 { if s != libc::SIGKILL && s != libc::SIGSTOP { libc::signal(s, libc::SIG_DFL); } }
            Ok(())
        });
    }
    let child = c.spawn()?;
    drop(c); // closes our copies of the terminal's other end: its hang-up is how we learn everything has exited
    let pid = child.id() as i32;
    run(master, pid, Some(child), cols, rows, scrollback, sink)
}
/// One that was given back.
pub fn adopt(e: Ends, pid: i32, cols: u16, rows: u16, scrollback: Arc<AtomicUsize>, sink: impl Sink) -> io::Result<Arc<Pty>> {
    // The program that leads the terminal is still the one we knew, not another with its number.
    if unsafe { libc::tcgetsid(e.0.as_raw_fd()) } != pid { return Err(io::ErrorKind::NotFound.into()); }
    unsafe { check(libc::fcntl(e.0.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK))?; } run(e.0, pid, None, cols, rows, scrollback, sink)
}
fn run(master: OwnedFd, pid: i32, child: Option<Child>, cols: u16, rows: u16, scrollback: Arc<AtomicUsize>, sink: impl Sink) -> io::Result<Arc<Pty>> {
    let (wake, waker) = waker()?;
    let pty = Arc::new(Pty { pid, master, wake, waker, gone: AtomicBool::new(false), input: Mutex::default(), acked: AtomicUsize::new(0), waiting: AtomicBool::new(false), scrollback,
        rows: AtomicI32::new(rows.into()), cols: AtomicI32::new(cols.into()), stopped: AtomicBool::new(false), away: AtomicBool::new(false), left: Default::default() });
    let p = pty.clone();
    std::thread::Builder::new().name(format!("pty-{pid}")).stack_size(256 * 1024).spawn(move || p.serve(child, sink))?;
    Ok(pty)
}

impl Pty {
    fn wake(&self) { let one = 1u64; unsafe { libc::write(self.waker.as_raw_fd(), (&raw const one).cast(), 8); } }

    pub fn write(&self, data: &[u8]) {
        let mut q = self.input.lock().unwrap();
        // Straight to the terminal while nothing is queued: a keystroke costs one system call.
        let mut sent = 0;
        if q.is_empty() { sent = unsafe { libc::write(self.master.as_raw_fd(), data.as_ptr().cast(), data.len()) }.max(0) as usize; }
        if sent < data.len() { q.extend_from_slice(&data[sent..]); drop(q); self.wake(); }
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
        let size = size_of(cols, rows);
        unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ, &size); }
    }
    /// Hang up, as closing a terminal window does. Nothing more is delivered.
    pub fn kill(&self) {
        if !self.stopped.swap(true, SeqCst) { unsafe { libc::kill(self.pid, libc::SIGHUP); } }
        self.wake();
    }

    /// Give the terminal away: what it said so far is delivered, the rest is for who has it then.
    pub fn detach(&self) -> io::Result<Ends> {
        let e = Ends(self.master.try_clone()?); self.away.store(true, SeqCst); self.stopped.store(true, SeqCst); self.wake();
        let (g, w) = self.left.1.wait_timeout_while(self.left.0.lock().unwrap(), Duration::from_secs(3), |l| !*l).unwrap(); drop(g); if w.timed_out() { return Err(io::ErrorKind::TimedOut.into()); } Ok(e)
    }

    fn serve(self: Arc<Self>, child: Option<Child>, mut sink: impl Sink) {
        let fd = self.master.as_raw_fd();
        #[cfg(target_os = "linux")] let pidfd = unsafe { libc::syscall(libc::SYS_pidfd_open, self.pid, 0) } as i32;
        // No descriptor for a program elsewhere: another thread waits for its end.
        #[cfg(not(target_os = "linux"))] let pidfd = { let (me, ours) = (self.clone(), child.is_some()); let _ = std::thread::Builder::new().stack_size(64 * 1024).spawn(move || { if ours { crate::sys::wait_end(me.pid); } else { crate::sys::wait_other(me.pid); } me.gone.store(true, SeqCst); me.wake(); }); -1 };
        let _pidfd = (pidfd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(pidfd) });
        let mut flow = Flow::new();
        let mut utf8 = Utf8Stream::default();
        let mut buf = vec![0u8; 65536];
        let mut drain_until: Option<Instant> = None; // the shell has exited; what it left behind may still arrive
        let mut hung_up = false;
        while !hung_up && !self.stopped.load(SeqCst) {
            let now = Instant::now();
            if drain_until.is_some_and(|t| t <= now) { break; }
            self.waiting.store(flow.blocked || flow.paused, SeqCst);
            let acked = self.acked.swap(0, SeqCst);
            let keep = self.scrollback.load(Relaxed);
            flow.keep_lines = if keep > 0 { keep + self.rows.load(Relaxed) as usize + 1 } else { 0 };
            flow.ack(acked, now, &mut |d| sink.data(d));
            let typing = !self.input.lock().unwrap().is_empty();
            let read = if flow.paused && drain_until.is_none() { 0 } else { libc::POLLIN };
            let mut fds = [pollfd(if read == 0 && !typing { -1 } else { fd }, read | if typing { libc::POLLOUT } else { 0 }), pollfd(self.wake.as_raw_fd(), libc::POLLIN),
                pollfd(if drain_until.is_some() { -1 } else { pidfd }, libc::POLLIN)];
            let wait = flow.deadline().into_iter().chain(drain_until).min().map_or(-1, |t| (t.saturating_duration_since(now).as_micros().div_ceil(1000)) as i32);
            if ready(&mut fds, wait) < 0 { continue; } // interrupted
            if fds[1].revents != 0 { let mut n = [0u64; 64]; unsafe { libc::read(fds[1].fd, (&raw mut n).cast(), 512); } }
            if fds[2].revents != 0 || drain_until.is_none() && self.gone.load(SeqCst) { drain_until = Some(Instant::now() + EXIT_DRAIN); }
            if fds[0].revents & libc::POLLOUT != 0 {
                let mut q = self.input.lock().unwrap();
                let n = unsafe { libc::write(fd, q.as_ptr().cast(), q.len()) };
                if n > 0 { q.drain(..n as usize); }
            }
            if fds[0].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 && read != 0 {
                // The kernel hands a PTY out ≤4KB at a time: take all there is, so a flood is few large messages.
                let mut len = 0;
                while len < buf.len() {
                    let n = unsafe { libc::read(fd, buf[len..].as_mut_ptr().cast(), buf.len() - len) };
                    if n > 0 { len += n as usize; continue; }
                    // EIO: the last program holding the terminal is gone.
                    if n == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EIO) { hung_up = true; }
                    break;
                }
                if len > 0 { flow.data(utf8.push(&buf[..len]), Instant::now(), &mut |d| sink.data(d)); }
                else if drain_until.is_some() { break; } // exited, and nothing is left
            }
            flow.tick(Instant::now(), &mut |d| sink.data(d));
        }
        if self.away.load(SeqCst) { flow.end(&mut |d| sink.data(d)); *self.left.0.lock().unwrap() = true; self.left.1.notify_all(); return; }
        let stopped = self.stopped.load(SeqCst);
        if !stopped { flow.end(&mut |d| sink.data(d)); }
        // The terminal can close before its program ends (a daemon closing stdio): wait for the program itself.
        let Some(mut child) = child else {
            // Not our child: how it ended is not told.
            if !stopped || self.away.load(SeqCst) { #[cfg(target_os = "linux")] if pidfd >= 0 { ready(&mut [pollfd(pidfd, libc::POLLIN)], -1); } #[cfg(not(target_os = "linux"))] while !self.gone.load(SeqCst) { std::thread::sleep(Duration::from_millis(50)); } }
            return sink.exit(0);
        };
        let status = child.wait().ok();
        use std::os::unix::process::ExitStatusExt;
        let code = status.map_or(-1, |s| s.code().unwrap_or_else(|| s.signal().map_or(-1, |_| 0)));
        sink.exit(code);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver, Sender};
    struct Chan(Sender<Result<String, i32>>);
    impl Sink for Chan {
        fn data(&mut self, t: String) { let _ = self.0.send(Ok(t)); }
        fn exit(&mut self, c: i32) { let _ = self.0.send(Err(c)); }
    }
    fn sh(script: &str, keep: usize) -> (Arc<Pty>, Receiver<Result<String, i32>>) {
        let (tx, rx) = channel();
        let args = ["-c".to_string(), script.to_string()];
        let env = crate::util::env();
        (spawn(Spec { file: Path::new("/bin/sh"), args: &args, cwd: Path::new("/tmp"), env: &env, cols: 80, rows: 24 }, Arc::new(AtomicUsize::new(keep)), Chan(tx)).unwrap(), rx)
    }
    fn collect(p: &Pty, rx: Receiver<Result<String, i32>>, ack: bool) -> (String, i32) {
        let mut all = String::new();
        loop {
            match rx.recv_timeout(Duration::from_secs(20)).expect("terminal went silent") {
                Ok(t) => { if ack { p.ack(crate::flow::utf16_len(&t)); } all.push_str(&t); }
                Err(c) => return (all, c),
            }
        }
    }
    #[test]
    fn output_and_exit_code() {
        let (p, rx) = sh("tty >/dev/null && printf 'héllo'; pwd; exit 3", 0);
        let tmp = Path::new("/tmp").canonicalize().unwrap(); // (/private/tmp on a Mac)
        assert_eq!(collect(&p, rx, true), (format!("héllo{}\r\n", tmp.display()), 3));
    }
    #[test]
    fn input_resize_and_ctrl_c() {
        let (p, rx) = sh("read x; echo got $x; stty size; sleep 30", 0);
        p.resize(100, 40);
        p.write(b"abc\n");
        let mut all = String::new();
        while !all.contains("40 100") { all.push_str(&rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap()); }
        assert!(all.contains("got abc"));
        std::thread::sleep(Duration::from_millis(500)); // bash goes on if stty is just ending: it takes the Ctrl+C for stty's
        p.write(b"\x03");
        assert!(collect(&p, rx, true).0.contains("^C"));
    }
    #[test]
    fn exit_is_seen_while_a_daemon_holds_the_terminal() {
        let t = Instant::now();
        let (p, rx) = sh("sleep 5 & echo done", 0);
        assert!(collect(&p, rx, true).0.contains("done"));
        assert!(t.elapsed() < Duration::from_secs(2));
    }
    #[test]
    fn large_paste_does_not_block() {
        let (p, rx) = sh("stty raw -echo; head -c 300000 | wc -c", 0);
        std::thread::sleep(Duration::from_millis(100));
        p.write(&vec![b'a'; 300_000]);
        assert!(collect(&p, rx, true).0.contains("300000"));
    }
    #[test]
    fn a_flood_nobody_reads_ends_with_the_last_lines() {
        let (p, rx) = sh("seq 1 300000", 1000);
        std::thread::sleep(Duration::from_millis(300)); // no acks meanwhile
        let (all, code) = collect(&p, rx, true);
        assert_eq!(code, 0);
        let last: Vec<_> = all.lines().rev().take(1000).collect();
        assert_eq!(last[0], "300000");
        assert_eq!(last[999], "299001");
    }
    #[test]
    fn kill_hangs_up() {
        let (p, rx) = sh("sleep 60", 0);
        p.kill();
        collect(&p, rx, true);
    }
}
