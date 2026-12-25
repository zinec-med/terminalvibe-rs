//! Task manager and server list, read from /proc in this process: no `ps`, `ss`, `grep` or `sh` is started.
use crate::sys::libc;
use crate::procs;
use crate::util::*;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Instant;

#[derive(Clone, Default, Debug)]
pub struct Proc { pub pid: i32, pub ppid: i32, pub mem: u64, pub cpu: f64, pub start: u64, pub exe: String, pub command: String, pub name: String, pub pane: Option<String> }
pub type Table = HashMap<i32, Proc>;
#[derive(Clone, Debug, PartialEq)]
pub struct Listener { pub address: String, pub port: u16, pub pid: Option<i32>, pub process: Option<String>, pub url: String }
impl Listener { fn json(&self) -> Value { json!({ "address": self.address, "port": self.port, "pid": self.pid, "process": self.process, "url": self.url }) } }

#[cfg(target_os = "macos")]
pub use crate::sys::memory;
#[cfg(target_os = "macos")]
use crate::sys::{pids, processor as sys_cpu};
#[cfg(target_os = "linux")]
fn pids() -> Vec<i32> { std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect() }
#[cfg(target_os = "linux")]
fn page() -> u64 { unsafe { libc::sysconf(libc::_SC_PAGESIZE) as u64 } }
#[cfg(target_os = "linux")]
fn hz() -> f64 { unsafe { libc::sysconf(libc::_SC_CLK_TCK) as f64 } }

/// "node vite.js" → vite.
fn display_name(exe: &str, args: &[String]) -> String {
    let base = crate::sys::base(exe);
    let base = base.strip_suffix(".exe").unwrap_or(base);
    let low = base.to_lowercase();
    let interp = matches!(low.as_str(), "node" | "nodejs" | "ruby" | "perl" | "php" | "deno" | "bun" | "lua" | "java") || low.strip_prefix("python").is_some_and(|r| r.bytes().all(|c| c.is_ascii_digit() || c == b'.'));
    if !interp { return base.into(); }
    let mut it = args.iter().skip(1).peekable();
    while let Some(a) = it.next() {
        if a == "-m" { if let Some(m) = it.peek() { return m.to_string(); } }
        if a.starts_with('-') { continue; }
        let n = crate::sys::base(a.trim_end_matches('/'));
        let n = n.rsplit_once('.').filter(|(s, e)| !s.is_empty() && matches!(*e, "js" | "mjs" | "cjs" | "ts" | "py" | "rb" | "pl" | "lua" | "php" | "sh" | "jar")).map_or(n, |x| x.0);
        return if n.is_empty() { base.into() } else { n.into() };
    }
    base.into()
}
#[cfg(windows)]
fn made(p: &crate::sys::Process) -> Proc {
    let d = crate::sys::details(p.pid, p.start);
    let exe = d.args.first().cloned().unwrap_or_else(|| p.name.clone());
    let command = if d.args.is_empty() { format!("[{}]", p.name) } else { d.args.join(" ").trim().into() };
    Proc { pid: p.pid, ppid: p.ppid, mem: p.mem, cpu: p.cpu, start: p.start, name: if d.args.is_empty() { p.name.clone() } else { display_name(&exe, &d.args) }, exe, command, pane: d.pane.clone() }
}
#[cfg(windows)]
fn read_proc(pid: i32) -> Option<Proc> { crate::sys::list().iter().find(|p| p.pid == pid).map(made) }
#[cfg(windows)]
pub fn table() -> Table { crate::sys::list().iter().map(|p| (p.pid, made(p))).collect() }
#[cfg(target_os = "macos")]
fn read_proc(pid: i32) -> Option<Proc> {
    let p = crate::sys::process(pid)?; let (mem, cpu) = crate::sys::usage(pid); let mut args = procs::argv(pid); if args.is_empty() { args.push(format!("[{}]", p.name)); }
    Some(Proc { pid, ppid: p.ppid, mem, cpu, start: p.start, exe: args[0].clone(), name: display_name(&args[0], &args), command: args.join(" ").trim().into(), pane: None })
}
#[cfg(target_os = "macos")]
pub fn pane_env(pid: i32) -> Option<String> { crate::sys::args_env(pid).1.iter().find_map(|v| v.strip_prefix(b"TERMINALVIBE_PANE_ID=")).map(|v| String::from_utf8_lossy(v).into_owned()).filter(|p| !p.is_empty()) }
#[cfg(target_os = "linux")]
fn read_proc(pid: i32) -> Option<Proc> {
    let b = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
    let s = String::from_utf8_lossy(&b);
    let (open, close) = (s.find('(')?, s.rfind(')')?);
    let f: Vec<&str> = s.get(close + 2..)?.split(' ').collect();
    let n = |i: usize| f.get(i).and_then(|x| x.trim().parse::<u64>().ok()).unwrap_or(0);
    let mut args = procs::argv(pid);
    if args.is_empty() { args.push(format!("[{}]", &s[open + 1..close])); }
    Some(Proc { pid, ppid: n(1) as i32, mem: n(21) * page(), cpu: (n(11) + n(12)) as f64 / hz(), start: n(19), exe: args[0].clone(), name: display_name(&args[0], &args), command: args.join(" ").trim().into(), pane: None })
}
#[cfg(target_os = "linux")]
pub fn pane_env(pid: i32) -> Option<String> {
    let b = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    b.split(|c| *c == 0).find_map(|v| v.strip_prefix(b"TERMINALVIBE_PANE_ID=")).map(|v| String::from_utf8_lossy(v).into_owned()).filter(|p| !p.is_empty())
}
#[cfg(unix)]
pub fn table() -> Table { pids().into_iter().filter_map(|p| { let mut x = read_proc(p)?; x.pane = pane_env(p); Some((p, x)) }).collect() }

// ── Listening TCP sockets ──
#[cfg(target_os = "linux")]
fn hex_addr(s: &str) -> Option<String> {
    let bytes: Vec<u8> = (0..s.len() / 8).map(|i| u32::from_str_radix(&s[i * 8..i * 8 + 8], 16)).collect::<Result<Vec<_>, _>>().ok()?.into_iter().flat_map(u32::to_ne_bytes).collect();
    Some(match bytes.len() { 4 => std::net::Ipv4Addr::from(<[u8; 4]>::try_from(bytes).ok()?).to_string(), 16 => {
        let a = std::net::Ipv6Addr::from(<[u8; 16]>::try_from(bytes).ok()?);
        a.to_ipv4_mapped().map_or(a.to_string(), |m| m.to_string()) } _ => return None })
}
#[cfg(target_os = "linux")]
/// (inode, address, port) of each listening row of /proc/net/tcp{,6}.
fn parse_tcp(text: &str) -> Vec<(u64, String, u16)> {
    text.lines().skip(1).filter_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        if *f.get(3)? != "0A" { return None; }
        let (a, p) = f[1].split_once(':')?;
        Some((f.get(9)?.parse().ok()?, hex_addr(a)?, u16::from_str_radix(p, 16).ok()?))
    }).collect()
}
#[cfg(windows)]
fn listeners_of(_: impl Iterator<Item = i32>) -> Vec<Listener> {
    let all = crate::sys::recent();
    normalize(crate::sys::listeners().into_iter().map(|(a, port, pid)| (a, port, Some(pid).filter(|p| *p > 4), all.iter().find(|p| p.pid == pid).map(|p| p.name.clone()))).collect())
}
#[cfg(target_os = "macos")]
fn listeners_of(_: impl Iterator<Item = i32>) -> Vec<Listener> { normalize(crate::sys::listening().into_iter().map(|(a, port, pid)| (a, port, Some(pid).filter(|p| *p > 0), procs::stat(pid).map(|s| s.comm))).collect()) }
#[cfg(target_os = "linux")]
fn listeners_of(pids: impl Iterator<Item = i32>) -> Vec<Listener> {
    let rows: Vec<_> = ["tcp", "tcp6"].iter().flat_map(|f| parse_tcp(&std::fs::read_to_string(format!("/proc/net/{f}")).unwrap_or_default())).collect();
    let mut owner: HashMap<u64, i32> = HashMap::new();
    let mut left: HashSet<u64> = rows.iter().map(|r| r.0).collect();
    for pid in pids {
        if left.is_empty() { break; }
        for fd in std::fs::read_dir(format!("/proc/{pid}/fd")).into_iter().flatten().flatten() {
            let Ok(t) = std::fs::read_link(fd.path()) else { continue };
            if let Some(i) = t.to_str().and_then(|t| t.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok()) { if left.remove(&i) { owner.insert(i, pid); } }
        }
    }
    normalize(rows.into_iter().map(|(i, a, p)| { let pid = owner.get(&i).copied(); (a, p, pid, pid.and_then(procs::stat).map(|s| s.comm)) }).collect())
}
fn normalize(rows: Vec<(String, u16, Option<i32>, Option<String>)>) -> Vec<Listener> {
    let mut out: Vec<(String, Listener)> = vec![];
    for (address, port, pid, process) in rows {
        if port == 0 { continue; }
        let host = if matches!(address.as_str(), "*" | "0.0.0.0" | "::") { "localhost" } else { &address };
        let auth = if host.contains(':') { format!("[{host}]") } else { host.into() };
        let key = format!("{host}:{port}");
        let url = format!("{}://{auth}:{port}", if port == 443 || port == 8443 { "https" } else { "http" });
        match out.iter_mut().find(|o| o.0 == key) {
            Some((_, l)) => { l.address = address; l.pid = pid.or(l.pid); if process.is_some() { l.process = process; } }
            None => out.push((key, Listener { address, port, pid, process, url })),
        }
    }
    let mut out: Vec<Listener> = out.into_iter().map(|o| o.1).collect();
    out.sort_by(|a, b| a.port.cmp(&b.port).then_with(|| a.address.cmp(&b.address)));
    out
}
pub fn all_servers() -> Vec<Listener> { #[cfg(unix)] return listeners_of(pids().into_iter()); #[cfg(windows)] listeners_of(std::iter::empty()) }
fn me() -> i32 { std::process::id() as i32 }
/// Listening servers started from this app's terminals.
pub fn servers() -> Value {
    all_servers().iter().filter(|s| {
        let mut p = s.pid.and_then(parent);
        for _ in 0..64 { match p { Some(x) if x == me() => return true, Some(x) => p = parent(x), None => return false } }
        false
    }).map(Listener::json).collect()
}
#[cfg(windows)]
pub fn parent(pid: i32) -> Option<i32> { crate::sys::process(pid).map(|p| p.ppid).filter(|p| *p > 0) }
#[cfg(target_os = "macos")]
pub fn parent(pid: i32) -> Option<i32> { crate::sys::process(pid).map(|p| p.ppid).filter(|p| *p > 0) }
#[cfg(target_os = "linux")]
pub fn parent(pid: i32) -> Option<i32> {
    let b = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
    let s = String::from_utf8_lossy(&b);
    s.get(s.rfind(')')? + 2..)?.split(' ').nth(1)?.parse().ok().filter(|p| *p > 0)
}
/// The listener is looked up again first, so a reused pid is never signalled.
pub fn kill_server(a: &Value) -> Res<Value> {
    let (Some(pid), Some(port)) = (a["pid"].as_i64().filter(|p| *p >= 2), a["port"].as_i64()) else { return Err("Invalid server.".into()) };
    if pid as i32 == me() { return Err("This server is TerminalVibe itself.".into()); }
    let live = all_servers().iter().any(|s| s.pid == Some(pid as i32) && s.port as i64 == port);
    if !live || unsafe { libc::kill(pid as i32, libc::SIGTERM) } != 0 { return Err("That server is no longer listening.".into()); }
    Ok(Value::Null)
}

// ── Tasks ──
#[derive(Clone)]
pub struct Root { pub id: String, pub pid: i32, pub app: bool }
type Kids<'a> = HashMap<i32, Vec<&'a Proc>>;
fn child_map(t: &Table) -> Kids<'_> { let mut k: Kids = HashMap::new(); let mut l: Vec<_> = t.values().collect(); l.sort_by_key(|p| p.pid); for p in l { k.entry(p.ppid).or_default().push(p); } k }
/// p and everything it started, without entering another root's tree.
/// What they use together. Programs of many processes share much of it: added up it would count that again for each.
#[cfg(target_os = "macos")]
fn together(l: &[&Proc]) -> u64 { l.iter().map(|p| p.mem).sum() }
#[cfg(target_os = "linux")]
fn together(l: &[&Proc]) -> u64 {
    if l.len() < 2 { return l.iter().map(|p| p.mem).sum(); }
    l.iter().map(|p| std::fs::read_to_string(format!("/proc/{}/smaps_rollup", p.pid)).ok().and_then(|t| t.lines().find_map(|l| l.strip_prefix("Pss:")?.split_whitespace().next()?.parse::<u64>().ok())).map_or(p.mem, |kb| kb * 1024)).sum()
}
#[cfg(windows)]
fn together(l: &[&Proc]) -> u64 {
    if l.len() < 2 { return l.iter().map(|p| p.mem).sum(); }
    let own: HashMap<i32, u64> = crate::sys::list().iter().filter(|p| p.own > 0).map(|p| (p.pid, p.own.min(p.mem))).collect(); let own = |p: &Proc| own.get(&p.pid).copied().unwrap_or(p.mem);
    l.iter().map(|p| own(p)).sum::<u64>() + l.iter().map(|p| p.mem.saturating_sub(own(p))).max().unwrap_or(0)
}
fn tree<'a>(kids: &Kids<'a>, p: &'a Proc, stop: &HashSet<i32>) -> Vec<&'a Proc> {
    let (mut out, mut seen, mut i) = (vec![p], HashSet::from([p.pid]), 0);
    while i < out.len() { for k in kids.get(&out[i].pid).into_iter().flatten() { if !stop.contains(&k.pid) && seen.insert(k.pid) { out.push(k); } } i += 1; }
    out
}
fn is_app(name: &str) -> bool { matches!(name.to_lowercase().as_str(), "electron" | "terminalvibe" | "terminalvibe-app") }
/// A process carrying a pane id its parent doesn't carry heads a tree of that pane's, also once it detached from its
/// terminal. Not the id this app inherited, nor anything under another TerminalVibe, whose panes can have our ids.
fn tagged_roots(t: &Table, me: i32, inherited: Option<&str>) -> Vec<Root> {
    let foreign = |p: &Proc| { let mut q = t.get(&p.ppid); for _ in 0..128 { match q { Some(x) if x.pid == me => return false, Some(x) if is_app(&x.name) => return true, Some(x) => q = t.get(&x.ppid), None => return false } } false };
    let mut v: Vec<Root> = t.values().filter(|p| p.pane.is_some() && p.pane.as_deref() != inherited && t.get(&p.ppid).is_none_or(|q| q.pane != p.pane) && !foreign(p)).map(|p| Root { id: p.pane.clone().unwrap(), pid: p.pid, app: false }).collect();
    v.sort_by_key(|r| r.pid);
    v
}
#[derive(Default)]
struct Sample { elapsed: f64, prev: HashMap<i32, f64>, next: HashMap<i32, f64> }
fn build(roots: &[Root], t: &Table, listeners: &[Listener], s: &mut Sample) -> Vec<Value> {
    let kids = child_map(t);
    let stop: HashSet<i32> = roots.iter().map(|r| r.pid).collect();
    fn workloads<'a>(p: &'a Proc, kids: &Kids<'a>, stop: &HashSet<i32>, out: &mut Vec<&'a Proc>) {
        let base = crate::sys::program(&p.exe).trim_start_matches('-').to_lowercase();
        if !procs::is_shell(&base) && !matches!(&*base, "login" | "conhost" | "openconsole") { out.push(p); return; }
        for k in kids.get(&p.pid).into_iter().flatten() { if !stop.contains(&k.pid) { workloads(k, kids, stop, out); } }
    }
    let mut row = |id: &str, p: &Proc, all: &[&Proc], own: bool| {
        let cpu: f64 = all.iter().map(|q| { s.next.insert(q.pid, q.cpu); s.prev.get(&q.pid).filter(|_| s.elapsed > 0.0).map_or(0.0, |b| ((q.cpu - b) / s.elapsed / cores() as f64 * 100.0).max(0.0)) }).sum();
        let mut ports: Vec<&Listener> = listeners.iter().filter(|l| l.pid.is_some_and(|p| all.iter().any(|q| q.pid == p))).collect();
        ports.sort_by_key(|l| l.port);
        let mut v = json!({ "termId": id, "key": p.pid.to_string(), "pid": p.pid, "name": if own { "TerminalVibe" } else { &p.name }, "command": p.command, "cpu": cpu, "mem": together(all),
            "children": all.len() - 1, "pids": all.iter().map(|q| q.pid).collect::<Vec<_>>(), "ports": ports.iter().map(|l| json!({ "port": l.port, "url": l.url })).collect::<Vec<_>>() });
        if own { v["self"] = true.into(); }
        v
    };
    let (mut out, mut done) = (vec![], HashSet::new());
    for r in roots {
        let Some(top) = t.get(&r.pid).filter(|p| done.insert(p.pid)) else { continue };
        if !r.app { let mut w = vec![]; workloads(top, &kids, &stop, &mut w); for p in w { out.push(row(&r.id, p, &tree(&kids, p, &stop), false)); } continue; }
        // TerminalVibe itself: its own processes as one row, then whatever else it started.
        let (mut own, mut other, mut i) = (vec![top], vec![], 0);
        while i < own.len() {
            for k in kids.get(&own[i].pid).into_iter().flatten() { if stop.contains(&k.pid) { continue; } if k.exe == top.exe || k.name.contains("crashpad") { own.push(k); } else { other.push(*k); } }
            i += 1;
        }
        out.push(row(&r.id, top, &own, true));
        for p in other { out.push(row(&r.id, p, &tree(&kids, p, &stop), false)); }
    }
    out
}
fn cores() -> usize { static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new(); *N.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| n.get())) }

struct Before { at: Instant, cpu: HashMap<i32, f64>, sys: (u64, u64) }
static BEFORE: Mutex<Option<Before>> = Mutex::new(None);
#[cfg(windows)]
use crate::sys::processor as sys_cpu;
#[cfg(windows)]
pub fn memory() -> (u64, u64) { crate::sys::memory() }
#[cfg(target_os = "linux")]
/// All memory, and what is free.
pub fn memory() -> (u64, u64) {
    let mem = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kb = |k: &str| mem.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix(':')?.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0) * 1024;
    (kb("MemTotal"), kb("MemAvailable"))
}
#[cfg(target_os = "linux")]
fn sys_cpu() -> (u64, u64) {
    let s = std::fs::read_to_string("/proc/stat").unwrap_or_default();
    let v: Vec<u64> = s.lines().next().unwrap_or("").split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
    let g = |i| v.get(i).copied().unwrap_or(0);
    (g(3), g(0) + g(1) + g(2) + g(3) + g(5))
}
fn all_roots(t: &Table, mut roots: Vec<Root>) -> Vec<Root> { roots.extend(tagged_roots(t, me(), env_var("TERMINALVIBE_PANE_ID").as_deref())); roots.push(Root { id: "app".into(), pid: me(), app: true }); roots }
pub fn list(roots: Vec<Root>) -> Value {
    let t = table();
    let l = listeners_of(t.keys().copied());
    let mut before = BEFORE.lock().unwrap();
    let mut s = before.as_mut().map_or_else(Sample::default, |b| Sample { elapsed: b.at.elapsed().as_secs_f64(), prev: std::mem::take(&mut b.cpu), next: HashMap::new() });
    let tasks = build(&all_roots(&t, roots), &t, &l, &mut s);
    let sys = sys_cpu();
    let cpu = before.as_ref().map_or(0.0, |b| { let d = sys.1.saturating_sub(b.sys.1); if d == 0 { 0.0 } else { ((1.0 - sys.0.saturating_sub(b.sys.0) as f64 / d as f64) * 100.0).clamp(0.0, 100.0) } });
    *before = Some(Before { at: Instant::now(), cpu: s.next, sys });
    let (total, free) = memory();
    json!({ "tasks": tasks, "system": { "cpu": cpu, "memUsed": total.saturating_sub(free), "memTotal": total, "cores": cores() } })
}
/// End a task and everything it started: only a row listed right now, never TerminalVibe itself.
pub fn end(key: &Value, roots: Vec<Root>) -> Res<Value> {
    let key = key.as_str().map(str::to_owned).unwrap_or_else(|| key.to_string());
    let t = table();
    let rows = build(&all_roots(&t, roots), &t, &[], &mut Sample::default());
    let r = rows.iter().find(|r| r["key"] == key.as_str()).ok_or("That process is no longer running.")?;
    if r["self"] == true { return Err("That is TerminalVibe itself.".into()); }
    for p in r["pids"].as_array().unwrap().iter().rev().filter_map(Value::as_i64) {
        // Still the process that was listed, not one that reused its pid.
        if read_proc(p as i32).is_some_and(|x| Some(x.start) == t.get(&(p as i32)).map(|o| o.start)) { unsafe { libc::kill(p as i32, libc::SIGTERM); } }
    }
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(pid: i32, ppid: i32, command: &str, mem: u64, cpu: f64, pane: Option<&str>) -> (i32, Proc) {
        let a: Vec<String> = command.split(' ').map(Into::into).collect();
        (pid, Proc { pid, ppid, mem, cpu, start: pid as u64, exe: a[0].clone(), name: display_name(&a[0], &a), command: command.into(), pane: pane.map(Into::into) })
    }
    #[test] // the original's own fixture (tasks.js)
    fn rows_like_the_original() {
        let t: Table = [p(1, 0, "/sbin/init", 1, 0., None), p(50, 1, "/opt/electron .", 100, 0., None), p(60, 50, "-bash", 10, 0., Some("t1")), p(61, 60, "node vite.js", 1000, 1.5, Some("t1")), p(62, 61, "esbuild --service", 5, 0., Some("t1")),
            p(70, 1, "node server.js", 500, 0., Some("t1")), p(80, 1, "/opt/electron .", 100, 0., None), p(81, 80, "-bash", 10, 0., Some("t1")), p(90, 1, "bash", 10, 0., Some("outer")),
            p(55, 50, "/opt/electron --type=renderer", 20, 0., None), p(56, 50, "git status", 3, 0., None)].into();
        let r = tagged_roots(&t, 50, Some("outer"));
        assert_eq!(r.iter().map(|r| r.pid).collect::<Vec<_>>(), [60, 70]);
        let l = normalize(vec![("0.0.0.0".into(), 3000, Some(70), None), ("::".into(), 3000, None, None)]);
        assert_eq!(l.len(), 1);
        let mut all = r;
        all.push(Root { id: "app".into(), pid: 50, app: true });
        let mut s = Sample { elapsed: 1.0, prev: [(61, 0.5)].into(), next: HashMap::new() };
        let v = build(&all, &t, &l, &mut s);
        let brief: Vec<_> = v.iter().map(|r| (r["name"].as_str().unwrap(), r["mem"].as_u64().unwrap(), r["children"].as_u64().unwrap(), r["ports"].as_array().unwrap().len())).collect();
        assert_eq!(brief, [("vite", 1005, 1, 0), ("server", 500, 0, 1), ("TerminalVibe", 120, 1, 0), ("git", 3, 0, 0)]);
        assert_eq!((v[0]["cpu"].as_f64().unwrap() * cores() as f64).round(), 100.0);
        assert_eq!(display_name("python3", &["python3", "-m", "http.server"].map(String::from)), "http.server");
    }
    #[cfg(unix)]
    #[test]
    fn finds_this_process_listening() {
        let s = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = s.local_addr().unwrap().port();
        let l = all_servers();
        let l = l.iter().find(|l| l.port == port).unwrap();
        assert_eq!((l.pid, l.address.as_str()), (Some(me()), "127.0.0.1"));
        assert!(kill_server(&json!({"pid": me(), "port": port})).is_err());
        assert!(list(vec![])["tasks"].as_array().unwrap().iter().any(|t| t["self"] == true));
    }
}
