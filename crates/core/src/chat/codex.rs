//! Codex through `codex app-server`: JSON-RPC over stdio, what its editor extension uses.
use crate::sys::libc;
use super::*;
use crate::transcript::text;

#[derive(Default)]
pub struct State { turn: Option<String>, /** The answer whose words have come already. */ told: String }
type Rest = Box<dyn FnOnce(&Shared) -> Res<()> + Send>;

/// The permission pick: approval policy, a thread's sandbox, a turn's sandbox. Ask first says so too, over the
/// inherited config and earlier turns: reads are free, writes need an approval.
fn access(a: &str) -> (&'static str, &'static str, Value) {
    match a {
        "full" => ("never", "danger-full-access", json!({ "type": "dangerFullAccess" })),
        "workspace-write" => ("on-request", "workspace-write", json!({ "type": "workspaceWrite", "writableRoots": [], "networkAccess": false, "excludeSlashTmp": false, "excludeTmpdirEnvVar": false })),
        _ => ("on-request", "read-only", json!({ "type": "readOnly", "networkAccess": false })),
    }
}
fn picks(c: &Core, effort: bool) -> Value {
    let mut p = json!({});
    if let Some(m) = c.pick("model") { p["model"] = m.into(); }
    if let Some(e) = c.pick("effort").filter(|_| effort) { p["effort"] = e.into(); }
    if truthy(&c.options["serviceTier"]) { p["serviceTier"] = c.options["serviceTier"].clone(); }
    p
}
fn initialize(s: &Shared, st: &Start) -> Res<()> {
    lock(s).cwd = st.cwd();
    launch(s, &st.bin, [vec!["app-server".to_owned()], st.args.clone()].concat(), &st.cwd(), &st.env, message)?;
    rpc(s, "initialize", json!({ "clientInfo": { "name": "terminalvibe", "title": "TerminalVibe", "version": env!("CARGO_PKG_VERSION") } }), None)?;
    lock(s).write(&json!({ "method": "initialized", "params": {} }));
    Ok(())
}
pub fn start(s: &Shared, st: Start) -> Res<Value> {
    let mut p = { let mut c = lock(s); if st.opts["options"].is_object() { c.options = st.opts["options"].clone(); } picks(&c, false) };
    let (policy, sandbox, _) = access(st.opts["options"]["access"].as_str().unwrap_or(""));
    p["cwd"] = st.cwd().into();
    p["approvalPolicy"] = policy.into();
    p["sandbox"] = sandbox.into();
    let aside = st.str("aside"); if aside.is_some() { p["ephemeral"] = true.into(); }
    p["developerInstructions"] = aside.map_or_else(tools::codex_instructions, Into::into).into();
    initialize(s, &st)?;
    let method = match (st.str("resume"), st.str("fork")) { (None, None) => "thread/start", (r, f) => { p["threadId"] = r.or(f).into(); p["excludeTurns"] = true.into(); if r.is_some() { "thread/resume" } else { "thread/fork" } } };
    let r = rpc(s, method, p, None)?;
    let id = r["thread"]["id"].as_str().ok_or("Codex did not open a thread")?;
    let mut c = lock(s);
    if let Some(d) = r["thread"]["cwd"].as_str().filter(|d| !d.is_empty()) { c.cwd = d.into(); }
    c.opened(id);
    Ok(json!({ "ok": true, "sessionId": id }))
}
pub fn list_skills(s: &Shared) -> Res<Vec<Skill>> {
    let cwd = lock(s).cwd.clone();
    let r = rpc(s, "skills/list", json!({ "cwds": if cwd.is_empty() { vec![] } else { vec![cwd] } }), Some(5))?;
    let mut seen = std::collections::HashSet::new();
    Ok(r["data"][0]["skills"].as_array().into_iter().flatten().filter_map(|k| {
        let (n, p) = (k["name"].as_str()?, k["path"].as_str().filter(|p| !p.is_empty())?);
        if !truthy(&k["enabled"]) || !re!(r"^[A-Za-z0-9_:.-]+$").is_match(n) || !seen.insert(n.to_owned()) { return None; }
        let low = p.to_lowercase();
        let source = if low.contains("/plugins/cache/") { Some("app") } else if low.contains("/skills/.system/") { Some("system") } else { match k["scope"].as_str() { Some("user") => Some("personal"), Some("repo") => Some("project"), Some("system" | "admin") => Some("system"), _ => None } };
        let mut m = Map::from_iter([("name".into(), n.into()), ("path".into(), p.into())]);
        if !k["description"].is_null() { m.insert("description".into(), k["description"].clone()); }
        if let Some(x) = source { m.insert("source".into(), x.into()); }
        Some(m)
    }).collect())
}
/// The skills of a folder no chat is open in.
pub fn probe_skills(st: Start) -> Res<Vec<Skill>> {
    let s = Core::new("probe", "codex", None);
    let late = Arc::downgrade(&s);
    std::thread::spawn(move || { std::thread::sleep(Duration::from_secs(10)); if let Some(s) = late.upgrade() { let c = lock(&s); if let Some(p) = &c.proc { p.signal(libc::SIGTERM); } } });
    let r = initialize(&s, &st).and_then(|_| list_skills(&s));
    let mut c = lock(&s);
    if let Some(p) = &c.proc { p.signal(libc::SIGTERM); }
    c.stop();
    r
}
pub fn message(c: &mut Core, m: &Value) {
    if c.answered(m) { return; }
    if !m["id"].is_null() { return on_request(c, m); }
    let p = &m["params"];
    let compacting = p["item"]["type"] == "contextCompaction";
    match m["method"].as_str().unwrap_or("") {
        "turn/started" => { if let Some(i) = p["turn"]["id"].as_str() { c.codex.turn = Some(i.into()); } c.work(); }
        "turn/completed" => {
            if p["turn"]["id"].as_str().is_none_or(|i| c.codex.turn.as_deref() == Some(i)) { c.codex.turn = None; }
            let e = &p["turn"]["error"]["message"];
            c.idle((p["turn"]["status"] == "failed").then(|| if truthy(e) { text(e) } else { "The turn failed".into() }));
        }
        "item/agentMessage/delta" => { c.codex.told = text(&p["itemId"]); c.word(p["delta"].as_str().unwrap_or("")); }
        "item/completed" if p["item"]["type"] == "agentMessage" => { if c.codex.told != text(&p["item"]["id"]) { c.word(p["item"]["text"].as_str().unwrap_or("")); } c.word("\n"); }
        "item/started" if compacting => c.compact(true),
        "item/completed" if compacting => c.compact(false),
        "serverRequest/resolved" => { let id = p["requestId"].clone(); c.close_asks(|a| a.request == id); }
        _ => {}
    }
}
fn reply(c: &Core, id: &Value, r: Value) { c.write(&json!({ "id": id, "result": r })); }
fn on_request(c: &mut Core, m: &Value) {
    let (id, method) = (m["id"].clone(), m["method"].as_str().unwrap_or(""));
    if method == "item/tool/requestUserInput" { return questions(c, id, Arc::new(m["params"]["questions"].clone()), 0, Map::new()); }
    let Some((ask, mut replies, other)) = asks::codex(method, &m["params"]) else { return c.write(&json!({ "id": id, "error": { "code": -32601, "message": format!("TerminalVibe does not handle {method}") } })) };
    let rid = id.clone();
    c.ask(&ask, move |c, a| { let r = a["index"].as_u64().map(|i| i as usize).filter(|i| *i < replies.len()).map_or(other, |i| replies.swap_remove(i)); reply(c, &rid, r) }).request = id;
}
fn questions(c: &mut Core, id: Value, l: Arc<Value>, i: usize, mut answers: Map<String, Value>) {
    let Some(q) = l.get(i) else { return reply(c, &id, json!({ "answers": answers })) };
    let own = truthy(&q["question"]);
    let mut o: Vec<Value> = q["options"].as_array().into_iter().flatten().map(|o| json!({ "label": text(&o["label"]), "desc": text(&o["description"]) })).collect();
    if truthy(&q["isOther"]) || o.is_empty() { o.push(json!({ "label": asks::INPUT, "input": true })); }
    let title = [&q["question"], &q["header"]].into_iter().find(|v| truthy(v)).map_or("Codex has a question".into(), text);
    let ask = json!({ "question": title, "header": if own { text(&q["header"]) } else { String::new() }, "detail": [], "options": o });
    let (mine, name, rid, next) = (ask.clone(), text(&q["id"]), id.clone(), l.clone());
    c.ask(&ask, move |c, a| { answers.insert(name, json!({ "answers": asks::picked(&mine, a, false) })); questions(c, rid, next, i + 1, answers); }).request = id;
}

/// The message is taken at once; what is returned talks to Codex about it.
pub fn send(c: &mut Core, text: String, steer: bool, images: &Value) -> Res<Rest> {
    // As a prompt "/compact" would be plain text: it is a request of its own, and runs as a turn.
    if is_compact(&text) {
        if c.codex.turn.is_some() { return Err("Codex can compact once its turn ends".into()); }
        c.work();
        let p = json!({ "threadId": c.id });
        return Ok(Box::new(move |s| { if let Err(e) = rpc(s, "thread/compact/start", p, None) { lock(s).idle(Some(e)); } Ok(()) }));
    }
    let mut input = vec![json!({ "type": "text", "text": text, "text_elements": [] })];
    input.extend(images.as_array().into_iter().flatten().map(|p| json!({ "type": "localImage", "path": p })));
    let rev = c.rev;
    c.work();
    Ok(Box::new(move |s| turn(s, text, input, steer, rev).inspect_err(|e| { let mut c = lock(s); if c.alive { c.idle(Some(e.clone())); } })))
}
fn turn(s: &Shared, text: String, mut input: Vec<Value>, steer: bool, rev: u64) -> Res<()> {
    let mut names = refs(s, &text);
    if !names.is_empty() {
        let cwd = lock(s).cwd.clone();
        let l = complete::dedupe([list_skills(s).unwrap_or_default(), complete::agent_skills(&cwd)].concat());
        let mut seen = std::collections::HashSet::new();
        names.retain(|n| seen.insert(*n));
        input.extend(names.iter().filter_map(|n| Some(json!({ "type": "skill", "name": n, "path": skill_path(has(&l, n)?)? }))));
    }
    let running = { let mut c = lock(s); if rev != c.rev { if c.codex.turn.is_none() { c.rest(); } return Ok(()); } c.codex.turn.clone().filter(|_| steer) };
    let id = lock(s).id.clone();
    // When the turn has ended meanwhile, it starts a new one.
    if let Some(t) = running { if rpc(s, "turn/steer", json!({ "threadId": id, "expectedTurnId": t, "input": input }), None).is_ok() { return Ok(()); } }
    let p = {
        let c = lock(s);
        if rev != c.rev { return Ok(()); }
        let (policy, _, sandbox) = access(c.option("access"));
        let mut p = picks(&c, true);
        (p["threadId"], p["input"], p["approvalPolicy"], p["sandboxPolicy"]) = (json!(id), input.into(), policy.into(), sandbox);
        p
    };
    let r = rpc(s, "turn/start", p, None)?;
    let mut c = lock(s);
    // Its end may have been told already, before this answer was read.
    if let Some(i) = r["turn"]["id"].as_str().filter(|_| c.busy) { c.codex.turn = Some(i.into()); }
    if rev != c.rev { interrupt_turn(&mut c); }
    Ok(())
}
pub fn interrupt(c: &mut Core) { c.rev += 1; interrupt_turn(c); }
fn interrupt_turn(c: &mut Core) { if let Some(t) = &c.codex.turn { let p = json!({ "threadId": c.id, "turnId": t }); drop(c.request("turn/interrupt", p)); } }

