//! The app's terminals: which PTY belongs to which tab, what a tab starts, and what happens when it ends.
use crate::host;
use crate::notify;
use crate::procs;
use crate::providers;
use crate::pty::{self, Pty};
use crate::shells::{self, Shell};
use crate::tasks::Root;
use crate::util::*;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

#[derive(Deserialize, Default, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct Spec {
    pub id: String, pub cols: Option<u16>, pub rows: Option<u16>, pub cwd: Option<String>, pub argv: Option<Vec<String>>, pub executable: Option<String>,
    pub replace_idle: Option<Value>, pub replace_claude: Option<Value>, pub return_to_shell: Option<Value>, pub inherit_from_id: Option<String>, pub shell: Option<String>, pub restore_only: Option<Value>,
    pub provider: Option<String>, pub secret_grant: Option<String>, pub acp_resume: Option<Value>,
    #[serde(skip)] pub opencode_config: Option<String>,
}
fn yes(v: &Option<Value>) -> bool { matches!(v, Some(Value::Bool(true))) }

/// What a terminal's thread and the page's calls share.
#[derive(Default)]
struct Shared { gone: AtomicBool, seq: AtomicU64, out_at: AtomicU64, in_at: AtomicU64, has_command: AtomicBool, waiting: Mutex<Option<Vec<String>>>, folder: Mutex<Option<PathBuf>> }
struct Term { pty: Arc<Pty>, shared: Arc<Shared>, ssh: Option<String>, early: Option<(String, u64)>, notify: notify::State, ticked: Option<(u64, u64)>, /** What the programs in it find the app by. */ control: Option<String> }
static TERMS: LazyLock<Mutex<HashMap<String, Term>>> = LazyLock::new(Default::default);
static SCROLLBACK: LazyLock<Arc<AtomicUsize>> = LazyLock::new(Default::default);
static DEFAULT_SHELL: Mutex<String> = Mutex::new(String::new());
static CONTROL_FILE: OnceLock<PathBuf> = OnceLock::new();

pub fn set_control_file(p: PathBuf) { let _ = CONTROL_FILE.set(p); }
pub fn set_scrollback(n: usize) { SCROLLBACK.store(n, Relaxed); }
pub fn set_default_shell(id: &str) { *DEFAULT_SHELL.lock().unwrap() = id.into(); }
fn pty_of(id: &str) -> Option<Arc<Pty>> { TERMS.lock().unwrap().get(id).map(|t| t.pty.clone()) }
pub fn pid(id: &str) -> Option<i32> { pty_of(id).map(|p| p.pid) }

struct Sink { id: String, shared: Arc<Shared>, spec: Spec, cwd: PathBuf }
impl pty::Sink for Sink {
    fn data(&mut self, text: String) {
        if self.shared.gone.load(SeqCst) { return; }
        if cfg!(windows) { if let Some(d) = told_folder(&text) { *self.shared.folder.lock().unwrap() = Some(d); } }
        if let Some(w) = self.shared.waiting.lock().unwrap().as_mut() { w.push(text); return; }
        self.shared.out_at.store(now_ms(), Relaxed);
        self.shared.seq.fetch_add(1, Relaxed);
        send_data(&self.id, text);
    }
    fn exit(&mut self, code: i32) {
        let size = {
            let mut t = TERMS.lock().unwrap();
            // Closed or replaced: this end is nobody's business any more, and cannot resurrect the tab.
            if !t.get(&self.id).is_some_and(|x| Arc::ptr_eq(&x.shared, &self.shared)) { return; }
            t.remove(&self.id).unwrap().pty.size()
        };
        if let (Some(exe), true) = (&self.spec.executable, yes(&self.spec.return_to_shell)) {
            host::emit("terminal:agent-exit", &json!({ "id": self.id, "name": exe }));
            let back = Spec { id: self.id.clone(), cols: Some(size.0), rows: Some(size.1), cwd: Some(show(&self.cwd)), ..Spec::default() };
            if create(back) { return; }
        }
        host::emit("terminal:exit", &json!({ "id": self.id, "code": code }));
    }
}
/// The folder a shell on Windows tells with each prompt (OSC 7), the last one in `t`.
fn told_folder(t: &str) -> Option<PathBuf> {
    let i = t.rfind("\x1b]7;file://")?;
    let u = &t[i + 11..];
    let u = &u[..u.find(['\x07', '\x1b'])?];
    let p = u[u.find('/')? + 1..].as_bytes();
    let (mut b, mut i) = (vec![], 0);
    while i < p.len() { match p.get(i + 1..i + 3).filter(|_| p[i] == b'%').and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()) { Some(c) => { b.push(c); i += 3; } None => { b.push(p[i]); i += 1; } } }
    Some(String::from_utf8(b).ok()?.trim_start_matches('/').replace('/', "\\").into())
}
/// The folder a terminal's shell is in.
fn folder_of(t: &Term) -> Option<PathBuf> { let told = t.shared.folder.lock().unwrap().clone(); if cfg!(windows) { told.or_else(|| crate::sys::cwd(t.pty.pid)) } else { crate::sys::cwd(t.pty.pid) } }
pub fn folder(id: &str) -> Option<PathBuf> {
    #[cfg(windows)] {
        let (pid, told) = { let t = TERMS.lock().unwrap(); let t = t.get(id)?; let f = t.shared.folder.lock().unwrap().clone(); (t.pty.pid, f) };
        told.filter(|d| d.is_dir()).or_else(|| crate::sys::cwd(pid))
    }
    #[cfg(unix)] crate::sys::cwd(pid(id)?)
}
fn send_data(id: &str, text: String) { host::data(id, text); }

pub fn pane_env(id: &str) -> Vec<(String, String)> {
    let mut v = vec![("TERMINALVIBE_PANE_ID".into(), id.into())];
    v.extend(CONTROL_FILE.get().map(|f| ("TERMINALVIBE_CONTROL_FILE".into(), show(f))));
    v
}
fn unquote(s: &str) -> &str { let s = s.trim(); let s = s.strip_prefix(['"', '\'']).unwrap_or(s); s.strip_suffix(['"', '\'']).unwrap_or(s) }
/// The idle shell of a tab may be replaced; a running Claude only when asked.
fn replaceable(i: &procs::Info, claude: bool) -> bool { !i.running || (claude && is_claude(i)) }
pub fn is_claude(i: &procs::Info) -> bool { i.running && i.name.as_deref().is_some_and(|n| matches!(n.to_lowercase().as_str(), "claude" | "claude-code")) }

/// Start (or restart) a tab's terminal. False when it could not be started, or must not replace what is there.
pub fn create(spec: Spec) -> bool { start(spec, false).inspect_err(|e| if !e.is_empty() { eprintln!("[pty] create failed: {e}") }).is_ok() }

pub fn start(mut s: Spec, early: bool) -> Res<()> {
    static ONE: Mutex<()> = Mutex::new(()); // creations are one at a time
    let _one = ONE.lock().unwrap();
    let id = s.id.clone();
    let (ahead, there) = { let t = TERMS.lock().unwrap(); let x = t.get(&id); (x.is_some_and(|x| x.early.is_some()), x.is_some()) };
    if yes(&s.restore_only) && there && !ahead { return Ok(()); }
    let secret = match s.secret_grant.take() { Some(g) => Some(crate::secrets::consume_grant(&g).ok_or("")?), None => None };
    if s.replace_idle.as_ref().is_some_and(|v| v != false && !v.is_null()) && there && !replaceable(&procs::running_info(pid(&id).unwrap_or(0)), yes(&s.replace_claude)) { return Err(String::new()); }

    // Where it starts: the folder a neighbour is in now, the one asked for, else home.
    let wanted = s.inherit_from_id.as_deref().and_then(|i| if cfg!(windows) { folder(i) } else { pid(i).and_then(procs::working_directory) }).or_else(|| s.cwd.as_deref().map(unquote).filter(|c| !c.is_empty()).map(expand_home));
    let at_home = wanted.is_none();
    let cwd = wanted.filter(|d| d.is_dir()).unwrap_or_else(home);

    let argv = s.argv.take().filter(|a| !a.is_empty());
    let explicit = s.executable.is_some() || argv.is_some();
    let found = if explicit { None } else { s.shell.as_deref().and_then(shells::find).or_else(|| shells::find(&DEFAULT_SHELL.lock().unwrap())) };
    let (mut file, mut args, mut ssh) = (PathBuf::new(), vec![], None);
    match &found { Some(Shell::Ssh(h)) => { (file, args) = shells::ssh_launch(h, &id); ssh = Some(h.clone()); } Some(Shell::Local(c)) => file = c.into(), None => {}
        Some(Shell::Named { command, args: a, home, .. }) => { file = command.into(); args = a.clone(); if at_home { args.extend(home.iter().cloned()); } } }
    if file.as_os_str().is_empty() { file = shells::standard(); }

    // An agent the chat starts gets its provider's variables and arguments (Settings > Providers).
    let agent = s.provider.as_deref().filter(|_| s.executable.is_some());
    let base = shells::terminal_env(&env());
    let mut e = match agent { Some(a) => providers::env_for(a, base), None => base };
    let mut argv = argv;
    if let Some(a) = agent { let more = providers::args_for(a); if !more.is_empty() { argv.get_or_insert_default().extend(more); } }
    if let Some(c) = s.opencode_config.take() { e.insert("OPENCODE_CONFIG_CONTENT".into(), c); }

    let plain = !explicit && ssh.is_none() && secret.is_none();
    let key = format!("{}\0{}\0{}", file.display(), args.join("\0"), cwd.display());
    if ahead {
        // The shell this tab restores may have been started at launch, before the page was up.
        let t = TERMS.lock().unwrap().remove(&id);
        if let Some(mut t) = t {
            let same = plain && t.early.as_ref().is_some_and(|x| x.0 == key);
            if !same { drop_term(t, false); } else {
                t.early = None;
                if let (Some(c), Some(r)) = (s.cols, s.rows) { if t.pty.size() != (c, r) { t.pty.resize(c, r); } }
                let mut w = t.shared.waiting.lock().unwrap();
                for d in w.take().into_iter().flatten() { send_data(&id, d); }
                drop(w);
                TERMS.lock().unwrap().insert(id, t);
                return Ok(());
            }
        }
    } else if there { if let Some(t) = TERMS.lock().unwrap().remove(&id) { drop_term(t, false); } }

    if plain { let st = shells::startup(&file, &e); args.extend(st.args); e.extend(st.env); }
    e.extend(secret.into_iter().flatten());
    e.extend(pane_env(&id)); if ssh.is_none() { crate::opens::into(&mut e); }
    // WSL hands a variable on to Linux only when this names it.
    if cfg!(windows) { let w = e.get("WSLENV").filter(|w| !w.is_empty()).map_or("TERMINALVIBE_PANE_ID".into(), |w| format!("{w}:TERMINALVIBE_PANE_ID")); e.insert("WSLENV".into(), w); }
    let exe = s.executable.as_ref().map(PathBuf::from).unwrap_or(file);
    let exe = which(&exe.to_string_lossy(), &e).ok_or_else(|| format!("{} was not found", exe.display()))?;
    let shared = Arc::new(Shared { has_command: explicit.into(), waiting: Mutex::new(early.then(Vec::new)), ..Default::default() });
    let sink = Sink { id: id.clone(), shared: shared.clone(), spec: s.clone(), cwd: cwd.clone() };
    // Held while it starts: a program that ends at once must find its tab.
    let mut terms = TERMS.lock().unwrap();
    let pty = pty::spawn(pty::Spec { file: &exe, args: argv.as_deref().unwrap_or(&args), cwd: &cwd, env: &e, cols: s.cols.filter(|c| *c > 0).unwrap_or(80), rows: s.rows.filter(|r| *r > 0).unwrap_or(24) }, SCROLLBACK.clone(), sink).map_err(|e| e.to_string())?;
    let stamp = now_ms();
    terms.insert(id.clone(), Term { pty, shared: shared.clone(), ssh, early: early.then_some((key, stamp)), notify: Default::default(), ticked: None, control: CONTROL_FILE.get().map(|f| show(f)) });
    drop(terms);
    watch();
    if early {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(20)); // its tab never came
            let mut t = TERMS.lock().unwrap();
            if t.get(&id).is_some_and(|x| x.early.is_some() && Arc::ptr_eq(&x.shared, &shared)) { drop_term(t.remove(&id).unwrap(), false); }
        });
    }
    Ok(())
}
/// Take a terminal out of here without ending it. What it said up to now is delivered first.
pub fn let_go(id: &str) -> Option<crate::keeper::Kept> {
    let t = TERMS.lock().unwrap().remove(id)?; let cwd = folder_of(&t); let (cols, rows) = t.pty.size();
    match t.pty.detach() { Ok(e) => Some(crate::keeper::Kept { about: json!({ "id": id, "pid": t.pty.pid, "cols": cols, "rows": rows, "cwd": cwd.map(|d| show(&d)), "ssh": t.ssh, "control": t.control, "used": t.shared.has_command.load(Relaxed) }), text: vec![], ends: Some(e) }), Err(e) => { eprintln!("[keep] {e}"); drop_term(t, false); None } }
}
/// It is given back. What it says is held till `go_on`, as what it said before comes first.
pub fn take_back(k: &mut crate::keeper::Kept) -> Res<()> {
    let id = k.str("id").to_owned(); let e = k.ends.take().ok_or("It has ended")?; let text = |s: &str| Some(k.str(s).to_owned()).filter(|t| !t.is_empty()); let cwd = text("cwd").map(PathBuf::from).unwrap_or_else(home); let (cols, rows) = (k.num("cols") as u16, k.num("rows") as u16);
    let shared = Arc::new(Shared { has_command: (k.about["used"] == true).into(), waiting: Mutex::new(Some(vec![])), folder: Mutex::new(Some(cwd.clone())), ..Default::default() }); let spec = Spec { id: id.clone(), cols: Some(cols), rows: Some(rows), ..Default::default() };
    // Its programs know the app by the file it had then: that one tells where it is now.
    let control = text("control"); if let (Some(old), Some(new)) = (&control, CONTROL_FILE.get()) { if Path::new(old) != new.as_path() && Path::new(old).parent() == new.parent() { let _ = std::fs::copy(new, old); } }
    let mut terms = TERMS.lock().unwrap(); let pty = pty::adopt(e, k.num("pid") as i32, cols, rows, SCROLLBACK.clone(), Sink { id: id.clone(), shared: shared.clone(), spec, cwd }).map_err(|e| e.to_string())?;
    if let Some(t) = terms.insert(id, Term { pty, shared, ssh: text("ssh"), early: None, notify: Default::default(), ticked: None, control }) { drop_term(t, false); } drop(terms); watch(); Ok(())
}
pub fn go_on(id: &str) { let s = TERMS.lock().unwrap().get(id).map(|t| t.shared.clone()); if let Some(s) = s { let mut w = s.waiting.lock().unwrap(); for d in w.take().into_iter().flatten() { send_data(id, d); } } }
fn drop_term(t: Term, closed: bool) {
    t.shared.gone.store(true, SeqCst);
    t.pty.kill();
    let _ = closed;
}

/// OpenCode 2.x has another TUI and server than 1.x.
pub fn opencode_v2(bin: &str, env: &Env) -> bool { providers::version(bin, env).and_then(|v| v.split('.').next()?.parse::<u32>().ok()).is_some_and(|m| m >= 2) }

/// `terminal:create` from the page.
pub fn create_from_page(v: Value) -> bool {
    let Ok(mut s) = serde_json::from_value::<Spec>(v) else { return false };
    if s.id.is_empty() { return false; }
    let e = || providers::env_for(s.provider.as_deref().unwrap_or(""), shells::terminal_env(&env()));
    if let (Some("opencode"), Some(exe)) = (s.provider.as_deref(), s.executable.as_deref()) {
        // OpenCode 2.x's TUI flags differ from 1.x's.
        if opencode_v2(exe, &e()) {
            let (a, c) = crate::opencode::tui_launch(s.argv.clone().unwrap_or_default(), e().get("OPENCODE_CONFIG_CONTENT").map(String::as_str));
            (s.argv, s.opencode_config) = (Some(a), c);
        }
    }
    if let (Some(r), Some(p)) = (s.acp_resume.take().filter(Value::is_object), s.provider.clone()) {
        let env = e();
        let cfg = providers::load()[&p].clone();
        let exe = s.executable.clone().or_else(|| cfg["source"].is_string().then(|| crate::acp::launch(&cfg, &p, &env, false).ok().map(|l| l.file)).flatten());
        if let Some(x) = exe { s.argv.get_or_insert_default().extend(crate::acp::resume_args(&x, &r, &env)); s.executable = Some(x); }
    }
    create(s)
}
/// At launch: start the shells the page is about to restore, so their startup files run while it loads.
pub fn start_early() {
    let Some(st) = crate::config::read_json(&crate::config::state_path()) else { return };
    if let Some(d) = st["defaultShell"].as_str() { set_default_shell(d); }
    fn visit(n: &Value, out: &mut Vec<Spec>) {
        for c in n["children"].as_array().into_iter().flatten() { visit(c, out); }
        let Some(t) = n["terminals"].as_array().and_then(|l| l.iter().find(|t| t["id"] == n["activeTermId"])) else { return };
        let set = |k: &str| !matches!(t[k], Value::Null | Value::Bool(false)) && t[k] != "";
        let text = |k: &str| t[k].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
        let ssh = text("shell").unwrap_or_else(|| DEFAULT_SHELL.lock().unwrap().clone()).starts_with("ssh:");
        if set("type") || set("threadHistory") || set("dead") || set("argv") || ssh || out.len() >= 4 { return; }
        if let Some(id) = text("id") { out.push(Spec { id, cwd: text("cwd"), shell: text("shell"), ..Default::default() }); }
    }
    let mut l = vec![];
    if let Some(w) = st["workspaces"].as_array().and_then(|w| w.iter().find(|w| w["id"] == st["activeWsId"])) { visit(&w["layout"], &mut l); }
    for s in l { let _ = start(s, true); }
}

pub fn write(id: &str, data: &[u8]) {
    let t = TERMS.lock().unwrap();
    let Some(t) = t.get(id) else { return };
    t.shared.in_at.store(now_ms(), Relaxed);
    if data.iter().any(|b| *b == 13 || *b == 10) { t.shared.has_command.store(true, Relaxed); }
    t.pty.write(data);
}
pub fn ack(id: &str, n: usize) { if let Some(p) = pty_of(id) { p.ack(n); } }
/// How large a cell is on the screen: programs that show pictures ask the system for it.
pub static CELL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub fn resize(id: &str, cols: u16, rows: u16) { if let Some(p) = pty_of(id) { p.resize(cols, rows); } }
pub fn close(id: &str) {
    crate::secrets::revoke_pane(id);
    let Some(t) = TERMS.lock().unwrap().remove(id) else { return };
    if let Some(h) = &t.ssh { shells::ssh_end(h, id); }
    drop_term(t, true);
}
pub fn close_all() {
    crate::secrets::clear();
    let l: Vec<Term> = TERMS.lock().unwrap().drain().map(|t| t.1).collect();
    #[cfg(windows)] let pids: Vec<i32> = l.iter().map(|t| t.pty.pid).collect();
    for t in l { drop_term(t, false); }
    // The threads that close them end with this program: what still runs then is ended.
    #[cfg(windows)] {
        let end = std::time::Instant::now() + Duration::from_millis(1500);
        while std::time::Instant::now() < end && pids.iter().any(|p| crate::sys::alive(*p)) { std::thread::sleep(Duration::from_millis(10)); }
        for p in pids { if crate::sys::alive(p) { crate::sys::kill_tree(p); } }
    }
}
pub fn running(id: &str) -> Value { pid(id).map_or_else(|| json!({ "running": false, "name": null }), procs::running_details) }
pub fn roots() -> Vec<Root> { TERMS.lock().unwrap().iter().map(|(id, t)| Root { id: id.clone(), pid: t.pty.pid, app: false }).collect() }

/// A tab's Claude, to paste into: checked again after the text was collected, which can take a while.
pub struct Target { shared: Arc<Shared>, id: String }
pub fn claude_target(id: &str) -> Option<Target> {
    let t = TERMS.lock().unwrap();
    let t = t.get(id)?;
    is_claude(&procs::running_info(t.pty.pid)).then(|| Target { shared: t.shared.clone(), id: id.into() })
}
impl Target { pub fn paste(&self, text: &str) -> bool { let ok = claude_target(&self.id).is_some_and(|t| Arc::ptr_eq(&t.shared, &self.shared)); if ok { write_quiet(&self.id, &format!("\x1b[200~{}\x1b[201~", text.replace('\n', "\r"))); } ok } }
fn write_quiet(id: &str, s: &str) { if let Some(p) = pty_of(id) { p.write(s.as_bytes()); } }

// ── "A command finished" ──
static NOTIFY: AtomicBool = AtomicBool::new(true);
static NOTIFY_FROM: Mutex<Option<(PathBuf, Option<SystemTime>)>> = Mutex::new(None);
pub fn set_notify(on: bool) { NOTIFY.store(on, Relaxed); let p = crate::config::state_path(); let m = modified(&p); *NOTIFY_FROM.lock().unwrap() = Some((p, m)); }
fn modified(p: &Path) -> Option<SystemTime> { p.metadata().ok()?.modified().ok() }
/// On unless the state file says otherwise. Read again when another program changed the file, or the profile did.
fn notify_on() -> bool {
    let p = crate::config::state_path();
    let now = (p.clone(), modified(&p));
    let mut from = NOTIFY_FROM.lock().unwrap();
    if from.as_ref() != Some(&now) {
        let hints: Option<crate::config::StateHints> = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice(&b).ok());
        NOTIFY.store(hints.is_some_and(|h| h.notify_on_command_finish != Some(Value::Bool(false))), Relaxed);
        *from = Some(now);
    }
    NOTIFY.load(Relaxed)
}
fn watch() {
    static THREAD: OnceLock<std::thread::Thread> = OnceLock::new();
    THREAD.get_or_init(|| std::thread::Builder::new().name("notify".into()).spawn(|| loop {
        if TERMS.lock().unwrap().is_empty() { std::thread::park(); }
        std::thread::sleep(Duration::from_secs(1));
        if notify_on() { tick(); }
    }).unwrap().thread().clone()).unpark();
}
fn tick() {
    let now = now_ms();
    let mut events = vec![];
    for (id, t) in TERMS.lock().unwrap().iter_mut() {
        let (seq, out, input) = (t.shared.seq.load(Relaxed), t.shared.out_at.load(Relaxed), t.shared.in_at.load(Relaxed));
        // A quiet terminal is not looked at: a finish always prints something, or follows output closely.
        let recent = t.notify.was_busy && now.saturating_sub(out) <= 30_000;
        if t.ticked == Some((seq, input)) && t.notify.agent_since == 0 && !recent { continue; }
        t.ticked = Some((seq, input));
        if let Some(mut e) = notify::step(&mut t.notify, &procs::running_info(t.pty.pid), out, input, t.shared.has_command.load(Relaxed), now) { e["id"] = id.as_str().into(); events.push(e); }
    }
    for e in events { host::emit("terminal:finished", &e); }
}
