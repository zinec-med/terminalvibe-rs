//! Chat agents driven through their own protocols instead of a terminal: Claude Code's stream-json, `codex app-server`,
//! the Agent Client Protocol, OpenCode's server, and ZCode one process a turn. One session per chat tab (its key). The
//! page reads the conversation from the agents' transcripts; from here it gets only a few events:
//!   session · busy · idle {error?} · ask {ask} · ask-done {id} · mode · compacting · tasks · hold · models · exit {error?}
pub mod acp;
pub mod asks;
pub mod claude;
pub mod codex;
pub mod opencode;
pub mod opencode_api;
pub mod tools;
pub mod zcode;
use crate::sys::libc;
use crate::transcript::{text, truthy};
use crate::util::*;
use crate::{complete, host, providers, shells, terms};
use complete::Skill;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, Weak};
use std::time::Duration;

const LINE_MAX: usize = 16 << 20;

// ── The agent's process ──
pub struct Proc { pub pid: i32, ended: Arc<Mutex<bool>> }
impl Proc {
    pub fn signal(&self, sig: i32) {
        if *self.ended.lock().unwrap() { return; }
        // On Windows an agent is often a script that started the real one: that would stay behind.
        #[cfg(windows)] if sig == libc::SIGTERM { return crate::sys::kill_tree(self.pid); }
        unsafe { libc::kill(self.pid, sig); }
    }
    /// End a program started with `spawn_group`, and what it started.
    pub fn kill_group(&self) { if !*self.ended.lock().unwrap() { unsafe { libc::kill(-self.pid, libc::SIGTERM); } } }
}
#[derive(Clone, Default)]
pub struct Exit { pub code: Option<i32>, pub signal: Option<i32>, pub stderr: String }
pub fn signal_name(n: i32) -> String { match n { 1 => "SIGHUP", 2 => "SIGINT", 3 => "SIGQUIT", 4 => "SIGILL", 6 => "SIGABRT", 7 => "SIGBUS", 8 => "SIGFPE", 9 => "SIGKILL", 11 => "SIGSEGV", 13 => "SIGPIPE", 15 => "SIGTERM", n => return format!("signal {n}") }.into() }
/// Each line of a stream, as long as it isn't endless: a program that never writes a newline must not fill the memory.
fn lines(r: impl Read, mut f: impl FnMut(&[u8])) {
    let (mut r, mut line) = (BufReader::with_capacity(64 << 10, r), Vec::new());
    loop {
        let b = match r.fill_buf() { Ok(b) if !b.is_empty() => b, Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue, _ => break };
        let (n, whole) = match memchr::memchr(b'\n', b) { Some(i) => (i + 1, true), None => (b.len(), false) };
        line.extend_from_slice(&b[..n]);
        r.consume(n);
        if whole { f(line.trim_ascii()); line.clear(); if line.capacity() > 1 << 20 { line = Vec::new(); } } else if line.len() > LINE_MAX { line.clear(); }
    }
    if !line.is_empty() { f(line.trim_ascii()); }
}
/// Start a program. `line` gets each line of its output, `end` its exit once that output is read. Lines sent to the
/// returned sender are written to its stdin, which ends when the sender is dropped.
pub fn spawn(file: &str, args: &[String], cwd: Option<&Path>, env: &Env, stdin: bool, keep_err: bool, line: impl FnMut(&[u8]) + Send + 'static, end: impl FnOnce(Exit) + Send + 'static) -> Res<(Proc, Option<Sender<String>>)> { spawn_as(false, file, args, cwd, env, stdin, keep_err, line, end) }
/// The same, in a process group of its own: `kill_group` ends it with all it started.
pub fn spawn_group(file: &str, args: &[String], cwd: Option<&Path>, env: &Env, stdin: bool, keep_err: bool, line: impl FnMut(&[u8]) + Send + 'static, end: impl FnOnce(Exit) + Send + 'static) -> Res<(Proc, Option<Sender<String>>)> { spawn_as(true, file, args, cwd, env, stdin, keep_err, line, end) }
#[allow(clippy::too_many_arguments)]
fn spawn_as(group: bool, file: &str, args: &[String], cwd: Option<&Path>, env: &Env, stdin: bool, keep_err: bool, mut line: impl FnMut(&[u8]) + Send + 'static, end: impl FnOnce(Exit) + Send + 'static) -> Res<(Proc, Option<Sender<String>>)> {
    let missing = || format!("spawn {file} ENOENT");
    let mut c = crate::sys::command(which(file, env).ok_or_else(missing)?);
    c.args(args).env_clear().envs(env).stdin(if stdin { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(if keep_err { Stdio::piped() } else { Stdio::null() });
    if let Some(d) = cwd.filter(|d| !d.as_os_str().is_empty()) { c.current_dir(d); }
    if group { crate::sys::process::CommandExt::process_group(&mut c, 0); }
    let mut c = c.spawn().map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { missing() } else { format!("spawn {file}: {e}") })?;
    let pid = c.id() as i32;
    let tx = c.stdin.take().map(|mut i| {
        // A thread of its own: an agent that doesn't read must not hold up the session.
        let (tx, rx) = channel::<String>();
        std::thread::spawn(move || for l in rx { if i.write_all(l.as_bytes()).is_err() { break; } });
        tx
    });
    let (done, read) = channel::<()>();
    let err = Arc::new(Mutex::new(Vec::<u8>::new()));
    if let Some(mut e) = c.stderr.take() {
        let (err, done) = (err.clone(), done.clone());
        std::thread::spawn(move || {
            let mut b = [0; 4096];
            while let Ok(n) = e.read(&mut b) { if n == 0 { break; } let mut v = err.lock().unwrap(); v.extend_from_slice(&b[..n]); let l = v.len(); if l > 4000 { v.drain(..l - 4000); } }
            drop(done);
        });
    }
    let out = c.stdout.take().unwrap();
    std::thread::spawn(move || { lines(out, |l| if !l.is_empty() { line(l) }); drop(done); });
    let ended = Arc::new(Mutex::new(false));
    let over = ended.clone();
    std::thread::spawn(move || {
        // Seen as ended before it is reaped, so that a late kill never reaches another process with its number.
        crate::sys::wait_end(pid as i32);
        // What it said last comes first. Not for long: something it started may keep its output open.
        let _ = read.recv_timeout(Duration::from_millis(500));
        let mut o = over.lock().unwrap();
        let st = c.wait().ok();
        *o = true;
        drop(o);
        use crate::sys::process::ExitStatusExt;
        end(Exit { code: st.and_then(|s| s.code()), signal: st.and_then(|s| s.signal()), stderr: String::from_utf8_lossy(&err.lock().unwrap()).into_owned() });
    });
    Ok((Proc { pid, ended }, tx))
}

// ── A session ──
type Done = Box<dyn FnOnce(&mut Core, &Value) + Send>;
type Cancel = Box<dyn FnOnce(&mut Core) + Send>;
pub struct Ask { id: String, pub request: Value, pub tool: bool, done: Done, pub cancel: Option<Cancel> }
pub type Shared = Arc<Mutex<Core>>;
type Emit = Arc<dyn Fn(Value) + Send + Sync>;
pub type Ear = Arc<dyn Fn(&str) + Send + Sync>;
type Job = Box<dyn FnOnce(&Shared) + Send>;
/// What a session is started with.
#[derive(Clone, Default)]
pub struct Start { pub bin: String, pub opts: Value, pub env: Env, pub args: Vec<String>, pub mcp: Vec<Value>, pub launch: Option<(String, Vec<String>)>, pub transcripts: bool }
impl Start {
    fn str(&self, k: &str) -> Option<&str> { self.opts[k].as_str().filter(|s| !s.is_empty()) }
    fn cwd(&self) -> String { self.str("cwd").unwrap_or("").into() }
}
#[derive(Default)]
pub struct Core {
    pub key: String, pub harness: String, emit: Option<Emit>, me: Weak<Mutex<Core>>,
    /// Hears the agent's words as they are written.
    ear: Option<Ear>,
    silent: bool, stopped: bool, pub alive: bool, pub busy: bool, compacting: bool, dead: Option<String>,
    pub id: Option<String>, pub cwd: String, pub env: Arc<Env>, pub options: Value,
    asks: Vec<Ask>, seq: u64, pending: HashMap<u64, Sender<Res<Value>>>, rpc: u64,
    proc: Option<Proc>, tx: Option<Sender<String>>, queue: Option<Sender<Job>>, access_file: Option<PathBuf>,
    /// Times Stop was pressed: what was asked for before the last one is off.
    pub rev: u64, pub waiting: usize,
    pub claude: claude::State, pub codex: codex::State, pub acp: acp::State, pub oc: opencode::State, pub z: zcode::State,
}
impl Core {
    fn new(key: &str, harness: &str, emit: Option<Emit>) -> Shared {
        Arc::new_cyclic(|me| Mutex::new(Core { key: key.into(), harness: harness.into(), emit, me: me.clone(), options: json!({}), ..Default::default() }))
    }
    pub fn shared(&self) -> Option<Shared> { self.me.upgrade() }
    /// A stopped session says nothing more: its exit must not reach the one replacing it in the same tab.
    pub fn say(&self, kind: &str, data: Value) {
        let Some(e) = self.emit.as_ref().filter(|_| !self.silent) else { return };
        let mut o = Map::from_iter([("key".into(), self.key.clone().into()), ("type".into(), kind.into())]);
        if let Value::Object(d) = data { o.extend(d); }
        e(o.into());
    }
    pub fn word(&self, t: &str) { if let Some(e) = self.ear.as_ref().filter(|_| !self.silent && !t.is_empty()) { e(t); } }
    pub fn opened(&mut self, id: &str) { self.id = Some(id.into()); self.say("session", json!({ "sessionId": id })); }
    pub fn write(&self, v: &Value) { if let Some(t) = self.tx.as_ref().filter(|_| self.alive) { let _ = t.send(format!("{v}\n")); } }
    /// The agent is summarizing its context, asked to or on its own.
    pub fn compact(&mut self, on: bool) { if self.compacting != on { self.compacting = on; self.say("compacting", json!({ "on": on })); } }
    pub fn work(&mut self) { if !self.busy { self.busy = true; self.say("busy", Value::Null); } }
    pub fn idle(&mut self, error: Option<String>) { self.compact(false); self.busy = false; self.say("idle", error.map_or(Value::Null, |e| json!({ "error": e }))); }
    /// Nothing ran after all.
    pub fn rest(&mut self) { if self.busy { self.idle(None); } }
    /// One less turn to wait for, that never started.
    pub fn skipped(&mut self) { self.waiting = self.waiting.saturating_sub(1); if self.waiting == 0 { self.rest(); } }
    pub fn ask(&mut self, ask: &Value, done: impl FnOnce(&mut Core, &Value) + Send + 'static) -> &mut Ask {
        self.seq += 1;
        let id = self.seq.to_string();
        let mut o = ask.clone();
        o["id"] = id.clone().into();
        o["multi"] = truthy(&ask["multi"]).into();
        if !truthy(&ask["header"]) { o.as_object_mut().unwrap().remove("header"); }
        self.say("ask", json!({ "ask": o }));
        self.asks.push(Ask { id, request: Value::Null, tool: false, done: Box::new(done), cancel: None });
        self.asks.last_mut().unwrap()
    }
    /// { index } a choice, { indices } the ticked ones, { text } a typed answer.
    pub fn respond(&mut self, id: &str, a: &Value) -> bool {
        let Some(i) = self.asks.iter().position(|x| x.id == id) else { return false };
        let k = self.asks.remove(i);
        self.say("ask-done", json!({ "id": k.id }));
        (k.done)(self, if a.is_null() { &Value::Bool(false) } else { a });
        true
    }
    /// Take asks back, without an answer.
    pub fn close_asks(&mut self, which: impl Fn(&Ask) -> bool) {
        let (gone, keep) = std::mem::take(&mut self.asks).into_iter().partition(|a| which(a));
        self.asks = keep;
        for a in gone { let a: Ask = a; self.say("ask-done", json!({ "id": a.id })); }
    }
    pub fn cancel_asks(&mut self) { for a in std::mem::take(&mut self.asks) { if let Some(c) = a.cancel { c(self); } self.say("ask-done", json!({ "id": a.id })); } }
    /// Send a request; its answer, or why there is none, comes over the channel.
    pub fn request(&mut self, method: &str, params: Value) -> Receiver<Res<Value>> {
        let (tx, rx) = channel();
        if !self.alive { let _ = tx.send(Err(self.dead.clone().unwrap_or_else(|| if self.harness == "codex" { "Codex is not running" } else { "The agent is not running" }.into()))); return rx; }
        self.rpc += 1;
        self.pending.insert(self.rpc, tx);
        let mut m = json!({ "id": self.rpc, "method": method, "params": params });
        if self.harness != "codex" { m["jsonrpc"] = "2.0".into(); }
        self.write(&m);
        rx
    }
    /// A response to one of our requests?
    pub fn answered(&mut self, m: &Value) -> bool {
        if m["id"].is_null() || !m["method"].is_null() { return false; }
        if let Some(tx) = m["id"].as_u64().and_then(|i| self.pending.remove(&i)) {
            let e = &m["error"];
            let _ = tx.send(if truthy(e) { Err(e["message"].as_str().filter(|s| !s.is_empty()).unwrap_or(if self.harness == "codex" { "Codex error" } else { "Agent error" }).into()) } else { Ok(m["result"].clone()) });
        }
        true
    }
    fn dead_with(&mut self, code: Option<i32>, why: Option<String>) -> bool {
        if !self.alive { return false; }
        let mid = self.busy;
        (self.alive, self.busy) = (false, false);
        self.asks.clear();
        self.tx = None;
        self.queue = None;
        if mid && !matches!(&*self.harness, "claude" | "codex" | "opencode") { acp::crashed(self, why.as_deref()); }
        self.dead = Some(why.clone().unwrap_or_else(|| "The agent exited".into()));
        for (_, p) in self.pending.drain() { let _ = p.send(Err(self.dead.clone().unwrap())); }
        self.say("exit", json!({ "code": code, "error": why, "midTurn": mid }));
        true
    }
    /// An exit is an error when it failed, was killed or cut a turn short; a clean idle one isn't.
    fn gone(&mut self, e: Exit) {
        let tail = || { let l: Vec<&str> = e.stderr.trim().split('\n').collect(); l[l.len().saturating_sub(3)..].join("\n") };
        let why = match (e.code, e.signal) { (Some(c), _) if c != 0 => Some(tail()).filter(|t| !t.is_empty()).or(Some(format!("exited with code {c}"))), (_, Some(s)) => Some(format!("crashed ({})", signal_name(s))), _ => self.busy.then(|| "exited in the middle of a turn".into()) };
        self.dead_with(e.code, why);
    }
    fn stop(&mut self) {
        (self.silent, self.stopped) = (true, true);
        self.queue = None;
        if let Some(p) = &self.proc { if self.harness == "zcode" { p.signal(libc::SIGINT); } }
        if self.harness == "zcode" { self.alive = false; return; }
        if self.harness == "opencode" { self.alive = false; self.busy = false; self.oc.turn_ended = None; if let Some(p) = self.proc.take() { p.signal(libc::SIGTERM); } return; }
        self.tx = None; // its stdin ends
        if let Some(p) = self.proc.take() { std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(1500)); p.signal(libc::SIGTERM); }); }
    }
    /// Run something after what was queued before it, off the lock.
    pub fn enqueue(&mut self, job: impl FnOnce(&Shared) + Send + 'static) {
        if self.queue.is_none() && !self.stopped {
            let (tx, rx) = channel::<Job>();
            let me = self.me.clone();
            std::thread::spawn(move || for j in rx { let Some(s) = me.upgrade() else { break }; j(&s); });
            self.queue = Some(tx);
        }
        if let Some(q) = &self.queue { let _ = q.send(Box::new(job)); }
    }
    pub fn option(&self, k: &str) -> &str { self.options[k].as_str().unwrap_or("") }
    /// A pick other than the agent's own default.
    pub fn pick(&self, k: &str) -> Option<&str> { Some(self.option(k)).filter(|v| !v.is_empty() && *v != "default") }
    fn set_access(&mut self, access: &Value) {
        match &*self.harness { "claude" => claude::set_access(self, access), "codex" | "opencode" | "zcode" => { self.options["access"] = access.clone(); } _ => acp::set_access(self, access) }
    }
    fn interrupt(&mut self) {
        match &*self.harness { "claude" => claude::interrupt(self), "codex" => codex::interrupt(self), "opencode" => opencode::interrupt(self), "zcode" => zcode::interrupt(self), _ => acp::interrupt(self) }
    }
}
pub fn lock(s: &Shared) -> MutexGuard<'_, Core> { s.lock().unwrap_or_else(|e| e.into_inner()) }
/// A request, waited for. Never call it with the session locked.
pub fn rpc(s: &Shared, method: &str, params: Value, secs: Option<u64>) -> Res<Value> {
    let rx = lock(s).request(method, params);
    let gone = || Err("The agent exited".to_owned());
    match secs {
        None => rx.recv().unwrap_or_else(|_| gone()),
        Some(n) => rx.recv_timeout(Duration::from_secs(n)).unwrap_or_else(|e| if e == RecvTimeoutError::Timeout { Err(format!("Codex did not respond to {method}")) } else { gone() }),
    }
}
/// Start the session's program, its messages going to `on`.
pub fn launch(s: &Shared, file: &str, args: Vec<String>, cwd: &str, env: &Env, on: fn(&mut Core, &Value)) -> Res<()> {
    let mut c = lock(s);
    if c.stopped { return Err("Stopped".into()); }
    c.alive = true;
    let (me, end) = (Arc::downgrade(s), Arc::downgrade(s));
    let line = move |l: &[u8]| if let (Some(s), Ok(v)) = (me.upgrade(), serde_json::from_slice::<Value>(l)) { on(&mut lock(&s), &v); };
    match spawn(file, &args, Some(Path::new(cwd)), env, true, true, line, move |e| if let Some(s) = end.upgrade() { lock(&s).gone(e); }) {
        Ok((p, tx)) => { (c.proc, c.tx) = (Some(p), tx); Ok(()) }
        Err(e) => { c.dead_with(Some(1), Some(e.clone())); Err(e) }
    }
}

// ── $skill names in a message ──
/// The skills a message names. What an aside is shown comes from web pages: it names none.
fn refs<'a>(s: &Shared, t: &'a str) -> Vec<&'a str> { if lock(s).ear.is_some() { vec![] } else { skill_refs(t) } }
/// The names after a `$`, where they stand as words of their own.
pub fn skill_refs(t: &str) -> Vec<&str> {
    let (mut out, mut i) = (vec![], 0);
    while let Some(p) = t[i..].find('$') {
        let at = i + p;
        i = at + 1;
        if !t[..at].chars().next_back().is_none_or(|c| c.is_whitespace() || "([{".contains(c)) { continue; }
        let rest = &t[i..];
        for (k, _) in rest.char_indices().take_while(|(_, c)| c.is_ascii_alphanumeric() || "_:.-".contains(*c)) {
            let mut after = rest[k + 1..].chars();
            let ends = match after.next() { None => true, Some('.') => after.next().is_none_or(char::is_whitespace), Some(c) => c.is_whitespace() || ",!?;)]}".contains(c) };
            if ends { out.push(&rest[..=k]); i += k + 1; break; }
        }
    }
    out
}
pub fn has<'a>(l: &'a [Skill], name: &str) -> Option<&'a Skill> { l.iter().find(|s| s.get("name").is_some_and(|n| n == name)) }
fn skill_path(s: &Skill) -> Option<&str> { s.get("path")?.as_str().filter(|p| !p.is_empty()) }
/// As a slash command with the whole message as its arguments, so that the transcript still has what was typed.
pub fn as_command(text: &str, refs: &[&str], l: &[Skill]) -> String { refs.iter().find(|r| has(l, r).is_some()).map_or(text.into(), |r| format!("/{r} {text}")) }
/// Name the skills' files, for an agent that doesn't know these skills itself.
pub fn with_paths(text: String, refs: &[&str], l: &[Skill]) -> String {
    let mut n: Vec<String> = vec![];
    for r in refs { if let Some(p) = l.iter().rev().find(|s| s.get("name").is_some_and(|n| n == r) && skill_path(s).is_some()).and_then(skill_path) { let x = format!("\"{r}\" ({p})"); if !n.contains(&x) { n.push(x); } } }
    if n.is_empty() { text } else { format!("{text}\n\n(Read and follow the skill{} {}.)", if n.len() > 1 { "s" } else { "" }, n.join(", ")) }
}
pub fn is_compact(t: &str) -> bool { t.trim() == "/compact" }

// ── A session that is no chat ──
/// How a turn of it ended.
pub type Over = Arc<dyn Fn(Option<String>) + Send + Sync>;
/// An agent that only answers: `system` is all it is told about itself, it gets no tools of ours, what it asks for is
/// refused, and nothing is recorded. Its words go to `ear`, a turn's end to `over`.
pub fn aside(harness: &str, bin: &str, cwd: &str, options: &Value, system: &str, ear: Ear, over: Over) -> Res<Shared> {
    let me: Arc<Mutex<Weak<Mutex<Core>>>> = Default::default();
    let to = me.clone();
    let s = Core::new(&format!("aside-{}", random36(10)), harness, Some(Arc::new(move |v| match v["type"].as_str() {
        Some("idle") => over(v["error"].as_str().map(Into::into)),
        Some("exit") if v["midTurn"] == true => over(Some(v["error"].as_str().unwrap_or("The agent ended").into())),
        // Off the lock it is told under.
        Some("ask") => { let (s, id) = (to.lock().unwrap().upgrade(), text(&v["ask"]["id"])); std::thread::spawn(move || if let Some(s) = s { lock(&s).respond(&id, &Value::Bool(false)); }); }
        _ => {}
    })));
    *me.lock().unwrap() = Arc::downgrade(&s);
    lock(&s).ear = Some(ear);
    let conf = providers::load()[harness].clone();
    let run = || -> Res<Value> {
        let mut st = if matches!(harness, "codex" | "antigravity" | "opencode" | "zcode") { Start { bin: bin.into(), env: providers::env_for(harness, shells::terminal_env(&env())), args: providers::args_for(harness), ..Default::default() } } else if truthy(&conf["source"]) { acp_start(harness, &conf, "aside", true)? } else { return Err("This agent can't be asked this way.".into()) };
        st.env.insert("PWD".into(), cwd.into());
        st.opts = json!({ "cwd": cwd, "options": options, "aside": system });
        match harness { "codex" => codex::start(&s, st), "opencode" => opencode::start(&s, st), "zcode" => zcode::start(&s, st), _ => acp::start(&s, st) }
    };
    match run() { Ok(_) => Ok(s), Err(e) => { lock(&s).stop(); Err(if e.is_empty() { "Could not start the agent".into() } else { e }) } }
}
/// Its next message, with pictures ({ mediaType, data }) where the agent takes them.
pub fn aside_send(s: &Shared, msg: String, pictures: &[Value]) {
    let mut c = lock(s);
    if !c.alive { let why = c.dead.clone(); return c.idle(Some(why.unwrap_or_else(|| "The agent ended".into()))); }
    match &*c.harness.clone() {
        "codex" => {
            let files: Vec<Value> = pictures.iter().filter_map(|p| { use base64::Engine as _; let f = Path::new(&c.cwd).join(format!("look-{}.{}", random36(8), if p["mediaType"] == "image/png" { "png" } else { "jpg" })); std::fs::write(&f, base64::engine::general_purpose::STANDARD.decode(p["data"].as_str()?).ok()?).ok()?; Some(show(&f).into()) }).collect();
            let job = codex::send(&mut c, msg, false, &json!(files));
            drop(c);
            let s = s.clone();
            if let Ok(job) = job { std::thread::spawn(move || { let _ = job(&s); std::thread::sleep(Duration::from_secs(60)); for f in files { let _ = std::fs::remove_file(f.as_str().unwrap_or("")); } }); }
        }
        "opencode" => opencode::send(&mut c, msg, false, &json!(pictures)),
        "zcode" => zcode::send(&mut c, msg, false),
        _ => { c.acp.pictures = pictures.to_vec(); acp::send(&mut c, msg, false); }
    }
}
/// Whether pictures reach it.
pub fn aside_sees(s: &Shared) -> bool { let c = lock(s); match &*c.harness { "codex" | "opencode" => true, "zcode" => false, _ => c.acp.sees } }
pub fn aside_interrupt(s: &Shared) { lock(s).interrupt(); }
pub fn aside_pid(s: &Shared) -> Option<i32> { lock(s).proc.as_ref().map(|p| p.pid) }
/// It is over, and leaves no session in the agent's own list where that can be had.
pub fn aside_stop(s: Shared) {
    std::thread::spawn(move || {
        let gone = { let mut c = lock(&s); c.silent = true; let id = c.id.clone(); match &*c.harness { "opencode" => id.zip(c.oc.client.clone()), "codex" | "zcode" => None, _ => { if let Some(id) = id { drop(c.request("session/close", json!({ "sessionId": id }))); } None } } };
        if let Some((id, cl)) = gone { cl.remove(&id); }
        lock(&s).stop();
    });
}

// ── The page's calls ──
static SESSIONS: LazyLock<Mutex<HashMap<String, Shared>>> = LazyLock::new(Default::default);
fn find(key: &str) -> Option<Shared> { SESSIONS.lock().unwrap().get(key).cloned() }
fn live(key: &str) -> Option<Shared> { find(key).filter(|s| lock(s).alive) }
pub fn stop(key: &str) { let s = SESSIONS.lock().unwrap().remove(key); if let Some(s) = s { lock(&s).stop(); } }
pub fn stop_all() { let l: Vec<Shared> = SESSIONS.lock().unwrap().drain().map(|x| x.1).collect(); for s in l { lock(&s).stop(); } }
/// The same when the app ends, with whoever doesn't go by itself ended: a turn under way must not run on without anybody to see it.
pub fn close_all() {
    let l: Vec<Proc> = SESSIONS.lock().unwrap().values().filter_map(|s| lock(s).proc.as_ref().map(|p| Proc { pid: p.pid, ended: p.ended.clone() })).collect();
    stop_all();
    let left = || l.iter().any(|p| !*p.ended.lock().unwrap()); let wait = |ms: u64| { let end = std::time::Instant::now() + Duration::from_millis(ms); while left() && std::time::Instant::now() < end { std::thread::sleep(Duration::from_millis(10)); } };
    wait(1200); for p in &l { p.signal(libc::SIGTERM); } wait(800);
    #[cfg(unix)] for p in &l { p.signal(libc::SIGKILL); }
}
/// The chat's agent process, which isn't something the agent left running.
pub fn pid(key: &str) -> Option<i32> { let s = find(key)?; let c = lock(&s); c.proc.as_ref().filter(|_| c.alive).map(|p| p.pid) }
pub fn roots() -> Vec<crate::tasks::Root> { let k: Vec<String> = SESSIONS.lock().unwrap().keys().cloned().collect(); k.into_iter().filter_map(|id| Some(crate::tasks::Root { pid: pid(&id)?, id, app: false })).collect() }
fn env_of(key: &str, harness: &str) -> Env { let mut e = providers::env_for(harness, shells::terminal_env(&env())); e.extend(terms::pane_env(key)); e }

/// One question at a time per key; whoever asks the same meanwhile gets its answer.
fn shared_answer(key: String, f: impl FnOnce() -> Res<Value>) -> Res<Value> {
    type Slot = Arc<(Mutex<Option<Res<Value>>>, Condvar)>;
    static RUNNING: LazyLock<Mutex<HashMap<String, Slot>>> = LazyLock::new(Default::default);
    let (slot, first) = { let mut r = RUNNING.lock().unwrap(); match r.get(&key) { Some(s) => (s.clone(), false), None => { let s = Slot::default(); r.insert(key.clone(), s.clone()); (s, true) } } };
    if first {
        let v = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err("Internal error".into()));
        RUNNING.lock().unwrap().remove(&key);
        *slot.0.lock().unwrap() = Some(v.clone());
        slot.1.notify_all();
        return v;
    }
    let g = slot.1.wait_while(slot.0.lock().unwrap(), |v| v.is_none()).unwrap();
    g.clone().unwrap()
}
fn models(harness: &str, bin: &Value, cwd: &Value) -> Res<Value> {
    if let ("opencode", Some(bin)) = (harness, bin.as_str()) {
        let dir = abs(cwd).filter(|d| d.exists()).unwrap_or_else(home);
        return shared_answer(format!("opencode\0{bin}\0{}", show(&dir)), || opencode::models(bin, &env_of("models-probe", harness), &show(&dir)));
    }
    if harness == "zcode" { return Ok(crate::zcode::models()); }
    let conf = &providers::load()[harness];
    if truthy(&conf["source"]) {
        // Never downloads an agent just to list its models: starting a chat does.
        return shared_answer(format!("acp\0{harness}"), || Ok(acp_start(harness, conf, "models-probe", false).and_then(|s| acp::probe(harness, s, |_, r| r["models"].clone())).ok().filter(truthy).unwrap_or(json!([]))));
    }
    let Some(bin) = bin.as_str().filter(|_| harness == "antigravity") else { return Ok(json!([])) };
    static KEPT: LazyLock<Mutex<HashMap<String, Value>>> = LazyLock::new(Default::default);
    if let Some(v) = KEPT.lock().unwrap().get(bin) { return Ok(v.clone()); }
    shared_answer(format!("agy\0{bin}"), || {
        let s = Start { bin: bin.into(), opts: json!({ "cwd": std::env::temp_dir() }), env: env_of("models-probe", harness), ..Default::default() };
        Ok(match acp::probe(harness, s, |_, r| r["models"].clone()) { Ok(v) => { let v = if v.is_null() { json!([]) } else { v }; KEPT.lock().unwrap().insert(bin.into(), v.clone()); v } Err(_) => json!([]) })
    })
}
/// How to start a provider's ACP agent.
fn acp_start(harness: &str, conf: &Value, key: &str, install: bool) -> Res<Start> {
    let mut env = env_of(key, harness);
    let l = crate::acp::launch(conf, harness, &env, install)?;
    env.extend(l.env);
    Ok(Start { opts: json!({ "cwd": std::env::temp_dir() }), env, launch: Some((l.file, l.args)), ..Default::default() })
}
fn skills(harness: &str, key: &str, bin: &Value, cwd: &Value) -> Value {
    let s = live(key);
    let own = s.as_ref().map(|s| { let c = lock(s); (c.harness.clone(), c.cwd.clone(), c.id.is_some()) });
    let dir = abs(cwd).map(|d| show(&d)).or_else(|| own.as_ref().map(|o| o.1.clone()).filter(|c| !c.is_empty())).unwrap_or_else(|| show(&home()));
    let env = || env_of(key, harness);
    let with = |l: Vec<Skill>| complete::dedupe([l, if harness == "antigravity" { complete::agy_skills(&dir, &env()) } else { complete::agent_skills(&dir) }].concat());
    if harness == "claude" { return json!(complete::claude_skills(&dir, &env())); }
    // The open session knows best, as long as it is in this folder.
    let same = s.filter(|_| own.is_some_and(|o| o.0 == harness && o.2 && cwd.as_str().is_none_or(|c| c.is_empty() || c == o.1)));
    if harness == "opencode" { return json!(same.map_or_else(|| complete::opencode_skills(&dir, &env()), |s| opencode::list_skills(&s))); }
    if let Some(s) = same { return json!(with(if harness == "codex" { codex::list_skills(&s).unwrap_or_default() } else { acp::list_skills(&s) })); }
    if harness == "zcode" { return json!(complete::agent_skills(&dir)); }
    let bin = bin.as_str().map(|b| Start { bin: b.into(), opts: json!({ "cwd": dir }), env: env(), ..Default::default() });
    match (harness, bin) {
        ("antigravity", b) => json!(with(b.and_then(|b| acp::probe(harness, b, |s, _| acp::list_skills(s)).ok()).unwrap_or_default())),
        ("codex", Some(b)) => json!(codex::probe_skills(b).map_or_else(|_| complete::agent_skills(&dir), with)),
        _ => json!(complete::agent_skills(&dir)),
    }
}
pub enum Reply { Now(Res<Value>), Later(Box<dyn FnOnce() -> Res<Value> + Send>) }
use Reply::*;
fn later(f: impl FnOnce() -> Res<Value> + Send + 'static) -> Reply { Later(Box::new(f)) }
fn failed(e: impl Into<String>) -> Value { json!({ "ok": false, "error": e.into() }) }

fn start(key: &str, o: &Value) -> Reply {
    let harness = o["harness"].as_str().unwrap_or("").to_owned();
    let known = matches!(&*harness, "claude" | "codex" | "antigravity" | "opencode" | "zcode");
    let conf = if known || harness.is_empty() { Value::Null } else { providers::load()[&harness].clone() };
    let generic = truthy(&conf["source"]);
    if (!known && !generic) || key.is_empty() || (!generic && !o["bin"].is_string()) { return Now(Ok(failed("Unsupported agent"))); }
    stop(key);
    if let Some(d) = o["cwd"].as_str().filter(|d| !d.is_empty() && !Path::new(d).exists()) { return Now(Ok(failed(format!("The project folder no longer exists: {d}")))); }
    let s = Core::new(key, &harness, Some(Arc::new(|v| host::emit("chat-sdk:event", &v))));
    SESSIONS.lock().unwrap().insert(key.into(), s.clone());
    let (key, o) = (key.to_owned(), o.clone());
    later(move || {
        let run = || -> Res<Value> {
            let mut st = if generic { acp_start(&harness, &conf, &key, true)? } else { Start { bin: o["bin"].as_str().unwrap_or("").into(), env: env_of(&key, &harness), ..Default::default() } };
            let mcp = tools::setup(&harness, generic, &key, &o, &st.env);
            lock(&s).access_file = mcp.access_file;
            st.env.extend(mcp.env);
            if !generic { st.args = [providers::args_for(&harness), mcp.args].concat(); }
            if harness == "claude" { st.args = tools::join_system_prompt(st.args); }
            (st.opts, st.mcp, st.transcripts) = (o.clone(), mcp.servers, true);
            match &*harness { "claude" => claude::start(&s, st), "codex" => codex::start(&s, st), "opencode" => opencode::start(&s, st), "zcode" => zcode::start(&s, st), _ => acp::start(&s, st) }
        };
        Ok(run().unwrap_or_else(|e| { lock(&s).stop(); failed(if e.is_empty() { "Could not start the agent".into() } else { e }) }))
    })
}
fn send(key: &str, text: String, o: &Value) -> Reply {
    let Some(s) = live(key) else { return Now(Ok(failed("The agent is not running"))) };
    let mut c = lock(&s);
    if let Some(f) = &c.access_file { tools::write_access(f, &c.harness, &o["options"]["access"]); tools::write_model(f, &c.harness, &o["options"]); }
    let ok = || Now(Ok(json!({ "ok": true })));
    let steer = truthy(&o["steer"]);
    if truthy(&o["options"]) && c.harness != "claude" { c.options = o["options"].clone(); }
    match &*c.harness.clone() {
        "claude" => { claude::send(&mut c, text, &o["images"]); ok() }
        "codex" => {
            let job = codex::send(&mut c, text, steer, &o["images"]);
            drop(c);
            match job { Err(e) => Now(Ok(failed(e))), Ok(job) => later(move || Ok(match job(&s) { Ok(()) => json!({ "ok": true }), Err(e) => failed(e) })) }
        }
        "opencode" => { opencode::send(&mut c, text, steer, &o["images"]); ok() }
        "zcode" => { zcode::send(&mut c, text, steer); ok() }
        _ => { acp::send(&mut c, text, steer); ok() }
    }
}
/// A call whose first part has run, in the order the page made it; the rest may take a while.
pub fn begin(ch: &str, a: &[Value]) -> Reply {
    let null = Value::Null;
    let a = |i: usize| a.get(i).unwrap_or(&null);
    let s = |i: usize| a(i).as_str().unwrap_or("");
    let done = || Now(Ok(true.into()));
    match ch {
        "chat-sdk:start" => start(s(0), a(1)),
        "chat-sdk:send" => send(s(0), crate::transcript::text(a(1)), a(2)),
        "chat-sdk:interrupt" => { if let Some(x) = live(s(0)) { lock(&x).interrupt(); } done() }
        "chat-sdk:stop-task" => { if let Some(x) = live(s(0)) { let mut c = lock(&x); if c.harness == "claude" { claude::stop_task(&mut c, s(1)); } else if c.harness == "opencode" { opencode::stop_task(&c, s(1)); } } done() }
        "chat-sdk:respond" => { let id = crate::transcript::text(a(1)); Now(Ok(live(s(0)).is_some_and(|x| lock(&x).respond(&id, a(2))).into())) }
        "chat-sdk:set-access" => { if let Some(x) = live(s(0)) { let mut c = lock(&x); c.set_access(a(1)); if let Some(f) = &c.access_file { tools::write_access(f, &c.harness, a(1)); } } done() }
        "chat-sdk:stop" => { stop(s(0)); done() }
        "chat-sdk:status" => Now(Ok(live(s(0)).map_or(json!({ "alive": false }), |x| { let c = lock(&x); json!({ "alive": true, "busy": c.busy, "sessionId": c.id, "harness": c.harness }) }))),
        "chat-sdk:models" => { let (h, b, d) = (s(0).to_owned(), a(1).clone(), a(2).clone()); later(move || models(&h, &b, &d)) }
        "chat-sdk:model-efforts" => { let (h, m) = (s(0).to_owned(), s(1).to_owned()); later(move || Ok(acp::model_efforts(&h, &m))) }
        "chat-sdk:skills" => { let (h, k, b, d) = (s(0).to_owned(), s(1).to_owned(), a(2).clone(), a(3).clone()); later(move || Ok(skills(&h, &k, &b, &d))) }
        _ => Now(Err(format!("{ch} is not in the Rust version yet"))),
    }
}

#[cfg(test)]
mod tests;
