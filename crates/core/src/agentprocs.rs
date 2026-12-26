//! What a chat's agent left running. Everything an agent starts inherits TERMINALVIBE_PANE_ID, a detached server too,
//! so the chat can list those, show their addresses and stop them; and see the same conversation open elsewhere.
use crate::sys::libc;
use crate::util::*;
#[cfg(unix)]
use crate::procs;
use crate::{tasks, terms};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
struct Proc { pid: i32, ppid: i32, comm: String, mine: bool, ticks: u64, args: Arc<Vec<String>>, cwd: Option<PathBuf>, started: f64 }
type All = HashMap<i32, Proc>;

/// Every process, with those of this pane marked. The page asks twice a second: a scan serves for 750 ms, and a
/// process's environment and command line are read once while it keeps its start time and name.
#[cfg(windows)]
fn scan(pane: &str) -> Arc<All> {
    Arc::new(crate::sys::list().into_iter().map(|p| { let d = crate::sys::details(p.pid, p.start); (p.pid, Proc { pid: p.pid, ppid: p.ppid, comm: p.name, mine: d.pane.as_deref() == Some(pane), ticks: (p.cpu * 100.0) as u64, args: Arc::new(d.args.clone()), cwd: None, started: p.start as f64 / 1e4 - 11_644_473_600_000.0 }) }).collect())
}
#[cfg(target_os = "macos")]
fn scan(pane: &str) -> Arc<All> {
    type Memo = HashMap<i32, ((u64, String), Option<String>, Arc<Vec<String>>)>;
    static LAST: Mutex<Option<(String, Instant, Arc<All>)>> = Mutex::new(None); static MEMO: LazyLock<Mutex<Memo>> = LazyLock::new(Default::default); let mut last = LAST.lock().unwrap();
    if let Some((_, _, a)) = last.as_ref().filter(|l| l.0 == pane && l.1.elapsed() < Duration::from_millis(750)) { return a.clone(); }
    let (mut all, mut memo, mut old, me) = (All::new(), Memo::new(), MEMO.lock().unwrap(), unsafe { libc::getuid() });
    for pid in crate::sys::pids() {
        let Some(s) = crate::sys::process(pid) else { continue }; let mut p = Proc { pid, ppid: s.ppid, comm: s.name, ..Default::default() };
        if s.uid == me && !s.ended {
            let key = (s.start, p.comm.clone()); let m = old.remove(&pid).filter(|m| m.0 == key).unwrap_or_else(|| (key, tasks::pane_env(pid), Arc::new(procs::argv(pid)))); p.args = m.2.clone();
            if m.1.as_deref() == Some(pane) { p.mine = true; p.ticks = (crate::sys::usage(pid).1 * 100.0) as u64; if p.args.is_empty() { p.args = Arc::new(vec![p.comm.clone()]); } p.cwd = crate::sys::cwd(pid); p.started = s.start as f64 / 1000.0; }
            // One that has just begun may still be what started it, and is that no longer a moment later.
            if now_ms() as f64 - s.start as f64 / 1000.0 > 3000.0 { memo.insert(pid, m); }
        }
        all.insert(pid, p);
    }
    *old = memo; let all = Arc::new(all); *last = Some((pane.into(), Instant::now(), all.clone())); all
}
#[cfg(target_os = "linux")]
fn scan(pane: &str) -> Arc<All> {
    type Memo = HashMap<i32, (String, Option<String>, Arc<Vec<String>>)>;
    static LAST: Mutex<Option<(String, Instant, Arc<All>)>> = Mutex::new(None);
    static MEMO: LazyLock<Mutex<Memo>> = LazyLock::new(Default::default);
    static BOOT: LazyLock<f64> = LazyLock::new(|| std::fs::read_to_string("/proc/stat").ok().and_then(|s| s.lines().find_map(|l| l.strip_prefix("btime ")?.trim().parse::<f64>().ok())).unwrap_or(0.0) * 1000.0);
    let mut last = LAST.lock().unwrap(); // a second asker waits for the first one's scan
    if let Some((_, _, a)) = last.as_ref().filter(|l| l.0 == pane && l.1.elapsed() < Duration::from_millis(750)) { return a.clone(); }
    let (mut all, mut memo, mut old) = (All::new(), Memo::new(), MEMO.lock().unwrap());
    for pid in std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok()) {
        let Ok(st) = std::fs::read(format!("/proc/{pid}/stat")) else { continue };
        let st = String::from_utf8_lossy(&st);
        let (Some(open), Some(close)) = (st.find('('), st.rfind(')')) else { continue };
        let f: Vec<&str> = st[close + 2..].split(' ').collect();
        let n = |i: usize| f.get(i).and_then(|x| x.parse::<u64>().ok()).unwrap_or(0);
        let mut p = Proc { pid, ppid: n(1) as i32, comm: st[open + 1..close].into(), ticks: n(11) + n(12), ..Default::default() };
        if pid != 2 && p.ppid != 2 && f[0] != "Z" { // not the kernel's own, nor one that ended and waits to be reaped
            let key = format!("{}\0{}", n(19), p.comm);
            let m = old.remove(&pid).filter(|m| m.0 == key).unwrap_or_else(|| (key, tasks::pane_env(pid), Arc::new(procs::argv(pid).into_iter().filter(|a| !a.is_empty()).collect())));
            p.args = m.2.clone();
            if m.1.as_deref() == Some(pane) {
                p.mine = true;
                if p.args.is_empty() { p.args = Arc::new(vec![p.comm.clone()]); }
                p.cwd = std::fs::read_link(format!("/proc/{pid}/cwd")).ok();
                p.started = *BOOT + n(19) as f64 * 10.0;
            }
            memo.insert(pid, m);
        }
        all.insert(pid, p);
    }
    *old = memo;
    let all = Arc::new(all);
    *last = Some((pane.into(), Instant::now(), all.clone()));
    all
}

fn base(p: &str) -> &str { crate::sys::base(p) }
fn argv0(p: &Proc) -> &str { p.args.first().map_or(&p.comm, |a| a) }
/// The process and its parents.
fn up(all: &All, pid: i32) -> impl Iterator<Item = &Proc> { std::iter::successors(all.get(&pid), |p| all.get(&p.ppid)).take(128) }
fn is_shell_name(n: &str) -> bool { re!(r"^-?(ba|z|da|fi|k)?sh$").is_match(n) }
/// Tools' own helpers (signing, credentials, a prompt's git status), not something the agent ran.
fn is_daemon(n: &str) -> bool { re!(r"^(gpg-agent|ssh-agent|scdaemon|dirmngr|keyboxd|dbus-daemon|dbus-launch|git-credential-ca.*|at-spi-bus-laun.*|pulseaudio|pipewire|gitstatusd.*)$").is_match(n) }
/// A chat's agent as the app launches it, or OpenCode's own daemon: the agent, never something it left.
fn is_harness(args: &[String]) -> bool {
    let name = |a: &str| { let b = base(a); b.strip_suffix(".js").or(b.strip_suffix(".exe")).unwrap_or(b).to_owned() };
    let Some(i) = args.iter().take(2).position(|a| ["claude", "codex", "agy", "opencode"].contains(&&*name(a))) else { return false };
    let (a, has) = (&args[i + 1..], |x: &str| args[i + 1..].iter().any(|y| y == x));
    let first = a.first().map_or("", |s| s);
    match &*name(&args[i]) {
        "claude" => has("-p") && has("stream-json"),
        "codex" => first == "app-server",
        "agy" => first == "acp",
        _ => a.join(" ") == "serve --hostname=127.0.0.1 --port=0" || (first == "serve" && has("--service")),
    }
}
/// This app, or the original one: they share ~/.terminalvibe, so their chats have the same pane ids.
fn is_app(comm: &str) -> bool { re!(r"(?i)^(electron|terminalvibe(-desktop|-de)?)$").is_match(comm) }
/// The app's own helper beside an agent (its MCP servers).
fn is_helper(p: &Proc) -> bool { is_app(base(argv0(p))) && p.args.iter().skip(1).any(|a| a.starts_with("mcp-") || (a.ends_with(".js") && a.contains("/electron/"))) }
/// Under another instance of the app.
fn foreign(all: &All, pid: i32) -> bool {
    let me = std::process::id() as i32;
    let mut other = false;
    for p in up(all, pid).skip(1) { if p.pid == me { return false; } other |= is_app(&p.comm); }
    other
}
#[derive(PartialEq, Debug)]
enum Where { Agent, Tool, Out }
/// In a live agent's own tree, or started by one of its commands: those outlive the command, under the agent.
fn inside(all: &All, roots: &HashSet<i32>, pid: i32) -> Where {
    let mut tool = false;
    for p in up(all, pid) {
        if roots.contains(&p.pid) { return if tool { Where::Tool } else { Where::Agent }; }
        if p.pid != pid && is_shell_name(base(argv0(p)).trim_start_matches('-')) && p.args.iter().skip(1).any(|a| re!(r"^-\w*c\w*$").is_match(a)) { tool = true; }
    }
    Where::Out
}
fn valid(id: &str) -> bool { (1..=128).contains(&id.len()) && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-') }
/// The chat's live processes, whose trees are skipped: its agent and its terminal.
fn roots(id: &str) -> Vec<i32> { crate::chat::pid(id).into_iter().chain(terms::pid(id)).collect() }

struct Row { pid: i32, command: String, cwd: Option<PathBuf>, started: f64, urls: Vec<String>, pids: Vec<i32> }
/// `servers`: only what listens on a port. `idle`: the agent isn't in a turn, so what its commands started was left.
fn left(pane: &str, servers: bool, idle: bool) -> Vec<Row> {
    static BY_TOOLS: LazyLock<Mutex<HashMap<String, HashSet<i32>>>> = LazyLock::new(Default::default);
    if !valid(pane) || cfg!(windows) { return vec![]; } // as the original: not on Windows
    let all = scan(pane);
    let own: HashSet<i32> = up(&all, std::process::id() as i32).map(|p| p.pid).collect();
    let roots: HashSet<i32> = roots(pane).into_iter().chain(all.values().filter(|p| p.mine && (is_harness(&p.args) || is_helper(p))).map(|p| p.pid)).collect();
    let mut known = BY_TOOLS.lock().unwrap();
    let mut tools = HashSet::new();
    let kept: HashSet<i32> = all.values().filter(|p| p.mine && !own.contains(&p.pid) && !is_daemon(&p.comm) && !foreign(&all, p.pid)).filter(|p| match inside(&all, &roots, p.pid) {
        Where::Out => true,
        Where::Tool if idle || known.get(pane).is_some_and(|k| k.contains(&p.pid)) => { tools.insert(p.pid); true }
        _ => false,
    }).map(|p| p.pid).collect();
    if servers && idle { if tools.is_empty() { known.remove(pane); } else { known.insert(pane.into(), tools); } }
    // One row per tree: npm -> node -> esbuild.
    let top = |pid: i32| up(&all, pid).filter(|p| kept.contains(&p.pid)).last().map_or(pid, |p| p.pid);
    let now = now_ms() as f64;
    let mut rows: Vec<Row> = kept.iter().map(|p| &all[p]).filter(|p| !kept.contains(&p.ppid) && !(is_shell_name(base(argv0(p))) && p.args.len() <= 1) && now - p.started >= 3000.0)
        .map(|p| Row { pid: p.pid, command: p.args.join(" "), cwd: p.cwd.clone(), started: p.started, urls: vec![], pids: vec![p.pid] }).collect();
    for p in &kept { let t = top(*p); if t != *p { if let Some(r) = rows.iter_mut().find(|r| r.pid == t) { r.pids.push(*p); } } }
    if !rows.is_empty() {
        for l in tasks::all_servers() {
            let Some(p) = l.pid.filter(|p| kept.contains(p)) else { continue };
            let t = top(p);
            if let Some(r) = rows.iter_mut().find(|r| r.pid == t && !r.urls.contains(&l.url)) { r.urls.push(l.url); }
        }
    }
    if servers { rows.retain(|r| !r.urls.is_empty()); }
    rows.sort_by(|a, b| a.started.total_cmp(&b.started));
    rows
}
pub fn list(pane: &str, working: bool) -> Value { left(pane, true, !working).iter().map(|r| json!({ "pid": r.pid, "command": r.command, "cwd": r.cwd, "startedAt": r.started, "urls": r.urls, "pids": r.pids })).collect() }
/// Its whole tree, after checking again that it is this chat's: a pid used anew is never hit.
pub fn stop(pane: &str, pid: &Value) -> Res<Value> {
    let rows = left(pane, false, true);
    let r = rows.iter().find(|r| Some(r.pid as i64) == pid.as_i64()).ok_or("That process is no longer running.")?;
    for p in r.pids.iter().rev() { unsafe { libc::kill(*p, libc::SIGTERM); } }
    Ok(true.into())
}
/// The conversation open outside this app: its session in another process's arguments, or another instance's agent for
/// this chat. Busy while that agent's tree uses the processor, and for 4 s after.
pub fn elsewhere(pane: &str, sessions: &[String]) -> Value {
    static CPU: LazyLock<Mutex<HashMap<i32, (u64, Option<Instant>)>>> = LazyLock::new(Default::default);
    if !valid(pane) || cfg!(windows) { return json!([]); }
    let ids: Vec<&String> = sessions.iter().take(20).filter(|i| i.len() >= 8 && valid(i)).collect();
    let all = scan(pane);
    let me = std::process::id() as i32;
    let agent = |p: &Proc| p.args.iter().take(2).any(|a| re!(r"^(claude|codex|opencode|gemini|agy|amp|cursor-agent|kimi|copilot|qwen|droid|zcode(?:-cli)?)(\.exe)?$").is_match(base(a)));
    let holds = |p: &Proc| p.args.iter().any(|a| ids.iter().any(|i| a.strip_suffix(i.as_str()).is_some_and(|r| r.is_empty() || r.ends_with('='))));
    let flagged: HashSet<i32> = all.values().filter(|p| !is_daemon(&p.comm) && (holds(p) || (p.mine && agent(p) && foreign(&all, p.pid))) && !up(&all, p.pid).any(|x| x.pid == me)).map(|p| p.pid).collect();
    let mut cpu = CPU.lock().unwrap();
    if flagged.is_empty() { cpu.clear(); return json!([]); }
    let mut kids: HashMap<i32, Vec<i32>> = HashMap::new();
    for p in all.values() { kids.entry(p.ppid).or_default().push(p.pid); }
    let mut next = HashMap::new();
    let rows = flagged.iter().map(|p| &all[p]).filter(|p| !flagged.contains(&p.ppid)).map(|p| {
        let (mut ticks, mut todo, mut n) = (0, vec![p.pid], 0);
        while let Some(x) = todo.pop().filter(|_| n < 500) { n += 1; ticks += all.get(&x).map_or(0, |p| p.ticks); todo.extend(kids.get(&x).into_iter().flatten()); }
        let mut active = None;
        if let Some((before, at)) = cpu.get(&p.pid) { active = if ticks.saturating_sub(*before) >= 3 { Some(Instant::now()) } else { *at }; }
        next.insert(p.pid, (ticks, active));
        let command = if p.args.is_empty() { p.comm.clone() } else { p.args.join(" ") };
        json!({ "pid": p.pid, "command": command.chars().take(200).collect::<String>(), "busy": active.is_some_and(|a| a.elapsed() < Duration::from_secs(4)) })
    }).collect();
    *cpu = next;
    rows
}

// ── A Codex conversation locked by another window ──
#[cfg(windows)]
use crate::sys::holder as writer;
#[cfg(windows)]
fn is_codex(pid: i32) -> Res<bool> { Ok(crate::sys::process(pid).is_some_and(|p| p.name.eq_ignore_ascii_case("codex"))) }
#[cfg(target_os = "macos")]
fn is_codex(pid: i32) -> Res<bool> { Ok(crate::sys::exe(pid).is_some_and(|e| base(&show(&e)) == "codex") && crate::sys::process(pid).is_some_and(|p| p.uid == unsafe { libc::getuid() })) }
/// The user's own Codex, not another program that has the file open.
#[cfg(target_os = "linux")]
fn is_codex(pid: i32) -> Res<bool> {
    use crate::sys::fs::MetadataExt;
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).map_err(|e| e.to_string())?;
    Ok(base(show(&exe).trim_end_matches(" (deleted)")) == "codex" && std::fs::metadata(format!("/proc/{pid}")).is_ok_and(|m| m.uid() == unsafe { libc::getuid() }))
}
#[cfg(target_os = "macos")]
fn writer(p: &std::path::Path) -> Option<i32> {
    // Which programs have the file open, and that somebody holds the lock: asked for without taking it for long.
    use std::os::fd::AsRawFd; let f = std::fs::File::open(p).ok()?; if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 { return None; } drop(f);
    let o = std::process::Command::new("/usr/sbin/lsof").args(["-Fp", "--"]).arg(p).output().ok()?; let l: Vec<i32> = String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.strip_prefix('p')?.parse().ok()).collect(); l.iter().copied().find(|p| is_codex(*p) == Ok(true)).or(l.first().copied())
}
#[cfg(target_os = "linux")]
/// Who holds the lock, by the kernel's list: the file can outlive its owner.
fn writer(p: &std::path::Path) -> Option<i32> {
    use crate::sys::fs::MetadataExt;
    let m = p.metadata().ok()?;
    let id = format!("{:02x}:{:02x}:{}", libc::major(m.dev()), libc::minor(m.dev()), m.ino());
    std::fs::read_to_string("/proc/locks").ok()?.lines().find_map(|l| { let f: Vec<&str> = l.split_whitespace().collect(); (f.get(1..4) == Some(&["FLOCK", "ADVISORY", "WRITE"]) && f.get(5)? == &id).then(|| f[4].parse().ok())? })
}
/// Close the other Codex that has this conversation open, so it can go on in this terminal.
pub fn release(session: &str, tab: &str) -> Res<Value> {
    let Some(own) = terms::pid(tab) else { return Ok(false.into()) };
    if !session.is_empty() && (session.len() < 8 || !valid(session)) { return Ok(false.into()); }
    let all = scan(tab);
    let session = if !session.is_empty() { session.to_owned() } else {
        // The one conversation the Codex in this terminal was started with.
        let ids: HashSet<String> = all.values().filter(|p| up(&all, p.pid).any(|x| x.pid == own)).filter_map(|p| {
            let a = p.args.join(" ");
            if !re!(r#"(?i)(?:^|[\\/\s"'])codex(?:\.exe|\.cmd|\.js)?(?:[\s"']|$)"#).is_match(&a) { return None; }
            Some(re!(r#"(?i)(?:^|\s)(?:resume|--resume|--session-id)(?:\s+|=)["']?([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})(?:["'\s]|$)"#).captures(&a)?[1].to_owned())
        }).collect();
        if ids.len() != 1 { return Err("Could not resolve the locked conversation from this terminal. Open its terminal view and retry, or close its other window.".into()); }
        ids.into_iter().next().unwrap()
    };
    let file = env_var("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".codex")).join("thread-writer-locks").join(format!("{session}.lock"));
    let Some(pid) = writer(&file) else { return Ok(true.into()) };
    let within = |a: i32, b: i32| up(&all, a).any(|p| p.pid == b);
    if pid <= 1 || within(pid, own) || within(own, pid) { return Ok(false.into()); }
    if !is_codex(pid)? { return Ok(false.into()); }
    let now = writer(&file);
    if now != Some(pid) || terms::pid(tab) != Some(own) { return Ok(now.is_none().into()); }
    unsafe { libc::kill(pid, libc::SIGTERM); }
    let end = Instant::now() + Duration::from_secs(4);
    while Instant::now() < end { let w = writer(&file); if w != Some(pid) { return Ok(w.is_none().into()); } std::thread::sleep(Duration::from_millis(100)); }
    Ok(false.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn whose_process() {
        let h = |a: &str| is_harness(&a.split(' ').map(Into::into).collect::<Vec<_>>());
        for a in ["/home/u/.local/bin/claude -p --input-format stream-json", "codex app-server --listen stdio://", "node /npm/codex.js app-server", "agy acp", "opencode serve --hostname=127.0.0.1 --port=0", "/usr/bin/opencode serve --service"] { assert!(h(a), "{a}"); }
        for a in ["claude --resume abc", "claude", "codex exec x", "opencode serve", "node server.js"] { assert!(!h(a), "{a}"); }
        let p = |pid, ppid, args: &str| (pid, Proc { pid, ppid, args: Arc::new(args.split(' ').map(Into::into).collect()), ..Default::default() });
        let all: All = [p(10, 1, "claude -p"), p(11, 10, "/usr/bin/zsh -c dev"), p(12, 11, "node dev.js"), p(13, 10, "node mcp.js")].into();
        assert_eq!([10, 11, 12, 13].map(|i| inside(&all, &[10].into(), i)), [Where::Agent, Where::Agent, Where::Tool, Where::Agent]);
        assert_eq!(inside(&all, &[99].into(), 12), Where::Out);
    }
    /// A detached server started with the pane's id is listed with its address, and stopped with its tree.
    #[cfg(unix)]
    #[test]
    fn lists_and_stops_a_server() {
        let pane = format!("tv-test-{}", random36(8));
        let mut c = std::process::Command::new("sh").args(["-c", "python3 -I -m http.server 0 --bind 127.0.0.1 >/dev/null 2>&1; true"]).env("TERMINALVIBE_PANE_ID", &pane).spawn().unwrap();
        let end = Instant::now() + Duration::from_secs(90); // Python asks for its host's name before it listens, which can take long on a Mac
        // Up to 3 s old is not "left running" yet.
        let rows = loop { let r = left(&pane, true, true); /* Both: the shell and what it runs grow old one after the other. */ if r.first().is_some_and(|r| r.pids.len() > 1) || Instant::now() > end { break r; } std::thread::sleep(Duration::from_millis(200)); };
        assert!(!rows.is_empty(), "not listed; seen: {:?}", scan(&pane).values().filter(|p| p.mine).map(|p| (p.pid, p.args.clone())).collect::<Vec<_>>());
        assert_eq!((rows.len(), rows[0].pid, rows[0].pids.len(), rows[0].urls.len()), (1, c.id() as i32, 2, 1));
        stop(&pane, &c.id().into()).unwrap();
        c.wait().unwrap();
        std::thread::sleep(Duration::from_millis(800));
        assert!(left(&pane, false, true).is_empty());
        assert!(stop(&pane, &c.id().into()).is_err());
    }
}
