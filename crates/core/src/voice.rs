//! Dictation with Claude Code's own voice mode (/voice). Only its interactive form has that, so a hidden one runs in tap
//! mode: Space starts and stops the recording; Claude Code records and writes it down with its own sign-in. The text
//! comes back through a UserPromptSubmit hook that blocks the prompt: it reaches no model and no chat.
use crate::http::{self, Read1, Reply};
use crate::pty::{self, Pty};
use crate::util::*;
use crate::{host, providers, shells};
use serde_json::{json, Value};
use std::io::BufReader;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Words are often spaced by moving the cursor, not by spaces.
fn plain(s: &str) -> String {
    let s = re!(r"\x1b\[[\d;]*[CGHf]").replace_all(s, " ");
    let s = re!(r"\x1b\][^\x07\x1b]*(\x07|\x1b\\)").replace_all(&s, "");
    let s = re!(r"\x1b\[[0-9;?<>=]*[ -/]*[@-~]").replace_all(&s, "");
    re!(r"\s+").replace_all(&s, " ").into_owned()
}
#[derive(Default)]
struct State { out: String, text: Option<String>, transcript: Option<PathBuf>, recording: bool, stopping: bool, ended: bool }
#[derive(Default)]
struct Session { state: Mutex<State>, closed: AtomicBool, pty: OnceLock<Arc<Pty>>, port: OnceLock<u16> }
static LIVE: Mutex<Option<Arc<Session>>> = Mutex::new(None);

impl Session {
    fn over(&self) -> bool { self.closed.load(SeqCst) }
    fn close(&self) {
        if self.closed.swap(true, SeqCst) { return; }
        { let mut l = LIVE.lock().unwrap(); if l.as_ref().is_some_and(|l| std::ptr::eq(&**l, self)) { *l = None; } }
        if let Some(p) = self.port.get() { let _ = TcpStream::connect(("127.0.0.1", *p)); } // ends its server
        if let Some(p) = self.pty.get() { p.kill(); }
    }
    fn seen(&self) -> String { plain(&self.state.lock().unwrap().out) }
    fn write(&self, s: &str) { if let Some(p) = self.pty.get() { p.write(s.as_bytes()); } }
    /// The screen, the hook and an exit can each end the wait.
    fn until(&self, ms: u64, test: impl Fn(&Session) -> bool) -> bool {
        let end = Instant::now() + Duration::from_millis(ms);
        while !self.over() && Instant::now() < end { if test(self) { return true; } wait(25); }
        false
    }
}
struct Screen(Arc<Session>);
impl pty::Sink for Screen {
    fn data(&mut self, t: String) {
        if let Some(p) = self.0.pty.get() { p.ack(crate::flow::utf16_len(&t)); }
        let mut s = self.0.state.lock().unwrap();
        s.out.push_str(&t);
        // Claude Code ends a recording by itself after a minute of silence or ten minutes: the composer has to follow.
        if s.recording && !s.stopping && re!(r"(?i)dictation stopped").is_match(&plain(&s.out)) { s.ended = true; s.recording = false; host::emit("claude-voice:ended", &Value::Null); }
    }
    fn exit(&mut self, _code: i32) { self.0.close(); }
}
fn wait(ms: u64) { std::thread::sleep(Duration::from_millis(ms)); }

/// Takes the prompt from Claude Code's hook, and blocks it.
fn hook(s: Arc<Session>, l: TcpListener, route: String, id: String) {
    std::thread::spawn(move || for c in l.incoming() {
        if s.over() { break; }
        let Ok(mut c) = c else { continue };
        let _ = c.set_read_timeout(Some(Duration::from_secs(10)));
        let Ok(r) = c.try_clone() else { continue };
        let Read1::Got(q) = http::read(&mut BufReader::new(r), 16 << 20) else { continue };
        if q.method != "POST" || q.target != route { let _ = http::write(&mut c, &Reply::new(404, "text/plain", ""), false, false); continue; }
        let _ = http::write(&mut c, &Reply::json(200, &json!({ "decision": "block", "reason": "Dictated", "hookSpecificOutput": { "hookEventName": "UserPromptSubmit", "suppressOriginalPrompt": true } })), false, false);
        let m: Value = serde_json::from_slice(&q.body).unwrap_or_default();
        let mut st = s.state.lock().unwrap();
        st.transcript = m["transcript_path"].as_str().map(PathBuf::from).filter(|p| p.file_name().is_some_and(|n| *n == *format!("{id}.jsonl")));
        st.text = Some(m["prompt"].as_str().unwrap_or("").trim().into());
    });
}
fn error(e: impl Into<String>) -> Value { json!({ "error": e.into() }) }
pub fn start(bin: &Value, trust: bool) -> Value {
    let Some(bin) = bin.as_str().filter(|b| !b.is_empty()) else { return error("Claude Code is not installed.") };
    cancel();
    let s = Arc::new(Session::default());
    *LIVE.lock().unwrap() = Some(s.clone());
    begin(&s, bin, trust, &config_dir().join("voice")).unwrap_or_else(|e| { s.close(); error(e) })
}
fn begin(s: &Arc<Session>, bin: &str, trust: bool, dir: &Path) -> Res<Value> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (id, route) = (uuid(), format!("/{}", uuid()));
    let l = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
    let port = l.local_addr().map_err(|e| e.to_string())?.port();
    let _ = s.port.set(port);
    hook(s.clone(), l, route.clone(), id.clone());
    let settings = json!({ "voice": { "enabled": true, "mode": "tap" }, "hooks": { "UserPromptSubmit": [{ "hooks": [{ "type": "http", "url": format!("http://127.0.0.1:{port}{route}"), "onFailure": "block", "timeout": 10 }] }] } });
    let mut e = providers::env_for("claude", shells::terminal_env(&env()));
    e.insert("CLAUDE_CODE_NO_FLICKER".into(), "0".into());
    let file = which(bin, &e).ok_or("Claude Code could not be started.")?;
    let args: Vec<String> = ["--session-id", &id, "--settings", &settings.to_string(), "--strict-mcp-config", "--tools", ""].map(Into::into).into();
    if s.over() { return Ok(error("Dictation was cancelled.")); }
    let p = pty::spawn(pty::Spec { file: &file, args: &args, cwd: dir, env: &e, cols: 200, rows: 30 }, Arc::new(AtomicUsize::new(0)), Screen(s.clone())).map_err(|e| e.to_string())?;
    let _ = s.pty.set(p.clone());
    // The blocked prompt's session is no chat to list. Whoever ends this, its file goes once Claude Code has.
    { let (s, p) = (s.clone(), p.clone()); std::thread::spawn(move || { while crate::procs::alive(p.pid) { if s.over() { p.kill(); } wait(200); } if let Some(t) = s.state.lock().unwrap().transcript.take() { let _ = std::fs::remove_file(t); } }); }
    if s.over() { p.kill(); }

    let asks = |s: &Session| re!(r"(?i)trust this folder").is_match(&s.seen());
    s.until(15000, |s| asks(s) || s.seen().contains('❯'));
    if asks(s) {
        if !trust { s.close(); return Ok(json!({ "trust": true, "dir": dir })); } // only the user answers this one
        // Claude Code draws the question again just after it appears and moves the choice back to No: Enter waits until Yes stays.
        let yes = || re!(r"❯ ?(?:\d\. ?)?(Yes|No)\b").captures_iter(&s.seen()).last().is_some_and(|c| &c[1] == "Yes");
        for _ in 0..8 { if s.over() { break; } if !yes() { s.write("\x1b[B"); } wait(500); if yes() { break; } }
        if s.over() || !yes() { s.close(); return Ok(error(format!("Claude Code could not trust {}. Run claude in that folder once and choose Yes.", dir.display()))); }
        s.state.lock().unwrap().out.clear();
        s.write("\r");
        s.until(15000, |s| s.seen().contains('❯') && !asks(s));
    }
    wait(400); // the prompt is drawn a moment before it takes keys
    if s.over() { return Ok(error("Claude Code quit before it could record.")); }
    if re!(r"(?i)Not logged in").is_match(&s.seen()) { s.close(); return Ok(error("Claude Code is not signed in. Run /login in Claude Code, then try again.")); }
    s.state.lock().unwrap().out.clear();
    s.write(" ");
    if !s.until(8000, |s| re!(r"\bREC\b").is_match(&s.seen())) {
        let why = re!(r"(?i)(/voice (needs|isn.t)[^.─]*|Voice mode (needs|isn.t|couldn.t)[^.─]*|No audio[^.─]*)").find(&s.seen()).map(|m| format!("{}.", m.as_str().trim()));
        s.close();
        return Ok(error(why.unwrap_or_else(|| "Claude Code did not start recording. Run /voice in Claude Code to check your sign-in and microphone.".into())));
    }
    let mut st = s.state.lock().unwrap();
    st.out.clear();
    st.recording = true;
    Ok(json!({ "ok": true }))
}
/// `keep`: wait for the text. Otherwise the recording is thrown away.
pub fn stop(keep: bool) -> Value {
    let Some(s) = LIVE.lock().unwrap().clone() else { return error("Claude Code stopped recording.") };
    if !keep { s.close(); return json!({ "text": "" }); }
    let ended = { let mut st = s.state.lock().unwrap(); st.stopping = true; st.out.clear(); st.ended };
    if !ended { s.write(" "); }
    let done = |s: &Session| s.state.lock().unwrap().text.is_some() || re!(r"(?i)No speech|No audio|Nothing heard|Dictation (stopped|cancelled|failed)").is_match(&s.seen());
    // Three words or more submit themselves. Fewer, or words kept after Claude Code stopped by itself, wait for Enter.
    let mut hit = s.until(if ended { 50 } else { 2500 }, done);
    for _ in 0..3 { if hit || s.over() { break; } s.write("\r"); hit = s.until(1000, done); }
    let t = s.state.lock().unwrap().text.clone();
    if t.is_some() { wait(200); } // let Claude Code take the block before it goes
    s.close();
    if hit { json!({ "text": t.unwrap_or_default() }) } else { error("Claude Code did not return a transcript.") }
}
/// The page went away or the app quits: never leave a microphone on.
pub fn cancel() { let s = LIVE.lock().unwrap().clone(); if let Some(s) = s { s.close(); } }

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    /// A stand-in for Claude Code: asks for trust, records, and posts what it "heard" to the hook.
    fn fake(d: &Path, ask: bool, words: &str) -> String {
        use crate::sys::fs::PermissionsExt;
        let f = d.join("claude");
        std::fs::write(&f, format!(r#"#!/usr/bin/env python3
import sys,json,tty,re,urllib.request,time
a=sys.argv; s=json.loads(a[a.index('--settings')+1]); sid=a[a.index('--session-id')+1]
tty.setraw(0); o=lambda t:(sys.stdout.write(t),sys.stdout.flush())
k=lambda:sys.stdin.read(1)
if {ask}:
    o('Do you\x1b[2Ctrust this folder?\r\n1. Yes\r\n❯ 2. No')
    while k()!='\x1b': pass
    k();k(); o('\r\n❯ 1. Yes\r\n2. No')
    while k()!='\r': pass
o('\x1b[2J❯ ')
while k()!=' ': pass
o('\x1b[31m● REC\x1b[0m')
while k()!=' ': pass
if len('{words}'.split())<3:
    while k()!='\r': pass
b=json.dumps({{'prompt':' {words} ','transcript_path':'{d}/'+sid+'.jsonl'}}).encode()
open('{d}/'+sid+'.jsonl','w').write('x')
r=urllib.request.build_opener(urllib.request.ProxyHandler({{}})).open(urllib.request.Request(s['hooks']['UserPromptSubmit'][0]['hooks'][0]['url'],b,{{'content-type':'application/json'}}))
assert json.load(r)['decision']=='block'
time.sleep(30)
"#, ask = if ask { "True" } else { "False" }, d = d.display())).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        show(&f)
    }
    #[test]
    fn dictates() {
        let d = std::env::temp_dir().join(format!("tv-voice-{}", random36(8)));
        std::fs::create_dir_all(&d).unwrap();
        let go = |bin: &str, trust| { let s = Arc::new(Session::default()); *LIVE.lock().unwrap() = Some(s.clone()); begin(&s, bin, trust, &d.join("v")).unwrap() };
        let bin = fake(&d, true, "open the settings page");
        assert_eq!(go(&bin, false)["trust"], true);
        assert!(LIVE.lock().unwrap().is_none());
        assert_eq!(go(&bin, true), json!({ "ok": true }));
        assert_eq!(stop(true), json!({ "text": "open the settings page" }));
        let bin = fake(&d, false, "yes");
        assert_eq!(go(&bin, false), json!({ "ok": true }));
        assert_eq!(stop(true), json!({ "text": "yes" }));
        go(&bin, false);
        assert_eq!(stop(false), json!({ "text": "" }));
        assert_eq!(stop(true)["error"], "Claude Code stopped recording.");
        // The sessions it left are gone with it.
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end && std::fs::read_dir(&d).unwrap().flatten().any(|f| f.path().extension().is_some_and(|e| e == "jsonl")) { wait(50); }
        assert!(!std::fs::read_dir(&d).unwrap().flatten().any(|f| f.path().extension().is_some_and(|e| e == "jsonl")));
        let _ = std::fs::remove_dir_all(&d);
    }
}
