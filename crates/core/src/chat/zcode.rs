//! ZCode: its command line has no published protocol for a session, so each turn runs headless and goes on with
//! --resume. The transcript is written here, as for ACP agents.
use crate::sys::libc;
use super::*;
use crate::transcript::text;

#[derive(Default)]
pub struct State { bin: String, args: Vec<String>, conf: PathBuf, early: Vec<Value>, stopping: bool, error: Option<String> }

pub fn start(s: &Shared, st: Start) -> Res<Value> {
    use sha1::Digest;
    let mut c = lock(s);
    if c.stopped { return Err("Stopped".into()); }
    c.acp.record = st.transcripts;
    if st.opts["options"].is_object() { c.options = st.opts["options"].clone(); }
    (c.cwd, c.env) = (st.cwd(), Arc::new(st.env.clone()));
    c.z = State { conf: config_dir().join("zcode").join(format!("{}.json", &hex(&sha1::Sha1::digest(&c.key))[..16])), bin: st.bin.clone(), args: st.args.clone(), ..Default::default() };
    c.alive = true; // no process between turns
    if let Some(r) = st.str("resume") { c.opened(r); }
    Ok(json!({ "ok": true, "sessionId": c.id, "models": null }))
}
/// A first turn's records wait for the id ZCode picks.
pub fn waits(c: &mut Core, item: &Value) -> bool { let w = c.harness == "zcode" && c.id.is_none(); if w { c.z.early.push(item.clone()); } w }
fn message(c: &mut Core, m: &Value) {
    if let Some(id) = m["sessionId"].as_str().filter(|i| !i.is_empty() && c.id.is_none()) { c.opened(id); for i in std::mem::take(&mut c.z.early) { acp::record(c, i); } }
    let p = &m["payload"];
    let call = text(&p["toolCallId"]);
    let failed = p["result"]["success"] == false;
    match (m["type"].as_str().unwrap_or(""), p["kind"].as_str().unwrap_or("")) {
        ("model.streaming", "text_delta") if c.ear.is_some() => c.word(p["delta"].as_str().unwrap_or("")),
        ("model.streaming", k @ ("text_delta" | "reasoning_delta")) => acp::say(c, if k == "text_delta" { "assistant" } else { "thinking" }, p["delta"].as_str().unwrap_or("")),
        ("model.streaming", "tool_call") if !call.is_empty() => {
            acp::flush(c);
            let name = if truthy(&p["toolName"]) { text(&p["toolName"]) } else { "tool".into() };
            if asks::is_question_tool(&name) { if !c.acp.asked.contains(&call) { if let Some(q) = asks::tool_questions(&p["input"]) { c.acp.question = Some((call, Some(q))); } } return; }
            acp::tool(c, &call).name = name;
            acp::tool(c, &call).input = Some(if p["input"].is_null() { json!({}) } else { p["input"].clone() });
        }
        ("tool.updated", "result") => {
            if c.acp.question.as_ref().is_some_and(|q| q.0 == call) { if failed { c.acp.asked.insert(call); c.acp.question = None; } return; }
            if let Some(i) = c.acp.tools.iter().position(|t| t.id == call) {
                let mut t = c.acp.tools.remove(i);
                t.output = Some(if p["result"]["content"].is_null() { "".into() } else { p["result"]["content"].clone() });
                acp::record_tool(c, &t, failed, false);
            }
        }
        ("turn.failed", _) => c.z.error = Some(p["error"]["message"].as_str().filter(|s| !s.is_empty()).unwrap_or("The turn failed").into()),
        ("turn.completed", _) => c.z.error = None,
        _ => {}
    }
}
pub fn send(c: &mut Core, text: String, steer: bool) {
    c.close_asks(|a| a.tool);
    let (rev, was) = (c.rev, c.busy);
    c.waiting += 1;
    c.work();
    // One prompt per process: a steer ends the running turn, and its prompt goes on with the session right away.
    if steer && was { halt(c); }
    c.enqueue(move |s| {
        let (tx, over) = channel::<()>();
        {
            let mut c = lock(s);
            if !c.alive || rev != c.rev { return c.skipped(); }
            acp::record(&mut c, json!({ "role": "user", "text": text }));
            let mode = Some(c.option("access")).filter(|a| ["plan", "build", "edit", "yolo", "guarded"].contains(a)).unwrap_or("yolo").to_owned();
            let mut env = (*c.env).clone();
            if let Some(m) = c.pick("model") { if crate::zcode::provider_file(&c.z.conf, m, c.option("effort")) { env.insert("ZCODE_PERSONAL_PROVIDER_CONFIG_FILE".into(), show(&c.z.conf)); } }
            let cwd = if c.cwd.is_empty() { show(&home()) } else { c.cwd.clone() };
            // --prompt=… so that a message starting with "-" isn't read as a flag. No tools that would wait for an answer.
            let mut args: Vec<String> = [&*format!("--prompt={text}"), "--output-format", "stream-json", "--no-color", "--mode", &mode, "--cwd", &cwd, "--disallowed-tools", "AskUserQuestion EnterPlanMode ExitPlanMode"].map(Into::into).into();
            if let Some(i) = &c.id { args.extend(["--resume".into(), i.clone()]); }
            args.extend(c.z.args.iter().cloned());
            c.z.error = None;
            let (me, end) = (Arc::downgrade(s), Arc::downgrade(s));
            let line = move |l: &[u8]| if let (Some(s), Ok(v)) = (me.upgrade(), serde_json::from_slice::<Value>(l)) { message(&mut lock(&s), &v); };
            let bin = c.z.bin.clone();
            let r = spawn(&bin, &args, Some(Path::new(&cwd)), &env, false, true, line, move |e| {
                if let Some(s) = end.upgrade() {
                    let mut c = lock(&s);
                    c.proc = None;
                    let stopping = std::mem::take(&mut c.z.stopping);
                    // Its stderr ends in a stack trace: the first line with an error names the problem.
                    let why = c.z.error.take().or_else(|| e.code.filter(|n| *n != 0 && !stopping).map(|n| e.stderr.lines().find(|l| l.to_lowercase().contains("error")).map_or(format!("exited with code {n}"), |l| l.trim().into())));
                    acp::end_turn(&mut c, why);
                }
                let _ = tx.send(());
            });
            match r { Ok((p, _)) => c.proc = Some(p), Err(e) => { c.z.stopping = false; return acp::end_turn(&mut c, Some(e)); } }
        }
        let _ = over.recv();
    });
}
fn halt(c: &mut Core) { if let Some(p) = &c.proc { p.signal(libc::SIGINT); c.z.stopping = true; } }
pub fn interrupt(c: &mut Core) { c.rev += 1; c.close_asks(|a| a.tool); halt(c); }
