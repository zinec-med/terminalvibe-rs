//! The Agent Client Protocol (Antigravity's `agy acp`, and any registry or local agent): JSON-RPC 2.0 over stdio. The
//! agent's own history can't be read, so the conversation is recorded in ~/.terminalvibe/acp/<session id>.jsonl. Model,
//! thinking level and permission mode are options of the session, set before each turn.
use crate::sys::libc;
use super::*;
use crate::transcript::{is_delegate, iso, json_input, short, text, tool_output, tool_summary};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

const DETAIL: usize = 4000;
#[derive(Default)]
pub struct Tool { pub id: String, pub name: String, title: String, pub input: Option<Value>, pub output: Option<Value>, started: bool, shaped: bool, ended: bool }
#[derive(Default)]
pub struct State {
    pub record: bool, full: bool, replaying: bool,
    /// Whether it takes pictures, and those that go with the next message.
    pub sees: bool, pub pictures: Vec<Value>,
    config: Vec<Value>, applied: Map<String, Value>, models: Vec<String>, window: f64,
    skills: Option<Vec<Skill>>, listed: Arc<(Mutex<bool>, Condvar)>,
    said: Option<(&'static str, String)>, pub tools: Vec<Tool>,
    /// The question tool's call this turn ends with, and those already shown.
    pub question: Option<(String, Option<Vec<asks::Question>>)>, pub asked: HashSet<String>,
    active: Option<Arc<AtomicBool>>, // set when a steer ends the running turn
}

// ── Options ──
fn list(v: &Value) -> &[Value] { v.as_array().map_or(&[], Vec::as_slice) }
fn values(o: &Value) -> Vec<&Value> { list(&o["options"]).iter().flat_map(|o| if o["options"].is_array() { list(&o["options"]).iter().collect() } else { vec![o] }).filter(|o| !o["value"].is_null()).collect() }
fn model_option(c: &[Value]) -> Option<&Value> { c.iter().find(|c| c["category"] == "model" || c["id"] == "model") }
fn effort_option(c: &[Value]) -> Option<&Value> { c.iter().find(|c| c["category"] == "thought_level").or_else(|| ["thought_level", "effort"].iter().find_map(|i| c.iter().find(|c| c["id"] == *i))) }
pub fn efforts(c: &[Value]) -> Value {
    let o = effort_option(c);
    let e: Vec<String> = o.map(values).unwrap_or_default().iter().map(|o| text(&o["value"])).collect();
    let own = o.map(|o| &o["currentValue"]).filter(|v| truthy(v)).map(text).or(e.first().cloned()).unwrap_or("default".into());
    json!({ "efforts": if e.is_empty() { vec!["default".into()] } else { e }, "defaultEffort": own })
}
/// The models an agent offers: as an option of the session, or (most registry agents) as a list of their own.
fn models(config: &[Value], available: &[Value]) -> Option<Value> {
    let e = efforts(config);
    let first = |m: &Value, ks: &[&str]| ks.iter().map(|k| &m[*k]).find(|v| truthy(v)).map(text).unwrap_or_default();
    let mut l: Vec<(String, String)> = model_option(config).map(values).unwrap_or_default().iter().map(|o| (text(&o["value"]), first(o, &["name", "value"]))).collect();
    if l.is_empty() { l = available.iter().map(|m| (first(m, &["modelId", "id"]), first(m, &["name", "modelId", "id"]))).filter(|m| !m.0.is_empty()).collect(); }
    (!l.is_empty()).then(|| l.into_iter().map(|(id, name)| json!({ "id": id, "name": name, "efforts": e["efforts"], "defaultEffort": e["defaultEffort"] })).collect())
}
fn applied_of(c: &[Value]) -> Map<String, Value> { c.iter().filter_map(|c| Some((c["id"].as_str()?.to_owned(), c["currentValue"].clone()))).collect() }
impl State {
    fn configure(&mut self, options: &Value) { self.config = list(options).to_vec(); }
    /// Its options came anew: the model and mode set some other way stay as they are.
    fn renew(&mut self, options: &Value, model: Option<Value>) {
        let mode = self.applied.remove("mode");
        self.configure(options);
        self.applied = applied_of(&self.config);
        if let Some(m) = model { self.applied.insert("model".into(), m); }
        if let Some(m) = mode { self.applied.insert("mode".into(), m); }
    }
    fn model(&self) -> Option<&Value> { self.applied.get("model").filter(|m| truthy(m)) }
}
fn say_efforts(c: &Core, model: &Value) { let mut e = efforts(&c.acp.config); e["harness"] = c.harness.clone().into(); e["model"] = model.clone(); c.say("model-efforts", e); }

// ── Start ──
pub fn start(s: &Shared, st: Start) -> Res<Value> {
    let full = st.opts["options"]["access"] == "full";
    let (file, args) = match &st.launch {
        Some((f, a)) => (f.clone(), a.clone()), // its Full access is an answer to each request, not a flag
        None => (st.bin.clone(), [vec!["acp".to_owned()], if full { vec!["--dangerously-skip-permissions".into()] } else { vec![] }, st.args.clone()].concat()),
    };
    {
        let mut c = lock(s);
        if st.opts["options"].is_object() { c.options = st.opts["options"].clone(); }
        (c.cwd, c.env) = (st.cwd(), Arc::new(st.env.clone()));
        c.acp = State { record: st.transcripts, full, ..Default::default() };
    }
    launch(s, &file, args, &st.cwd(), &st.env, message)?;
    let hi = rpc(s, "initialize", json!({ "protocolVersion": 1, "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false }, "clientInfo": { "name": "terminalvibe", "title": "TerminalVibe", "version": env!("CARGO_PKG_VERSION") } }), None)?;
    lock(s).acp.sees = hi["agentCapabilities"]["promptCapabilities"]["image"] == true;
    // An agent that refuses our subagent tool still opens the session without it.
    let can = &hi["agentCapabilities"]["mcpCapabilities"]; let all: Vec<Value> = st.mcp.iter().filter(|m| m["type"].as_str().is_none_or(|t| can[t] == true)).cloned().collect();
    let open = |method: &str, id: Option<&str>| {
        let p = |mcp: &[Value]| { let mut p = json!({ "cwd": st.cwd(), "mcpServers": mcp }); if let Some(i) = id { p["sessionId"] = i.into(); } p };
        rpc(s, method, p(&all), None).or_else(|e| if all.len() > 1 { rpc(s, method, p(&all[..1]), None) } else { Err(e) }).or_else(|e| if all.is_empty() { Err(e) } else { rpc(s, method, p(&[]), None) })
    };
    let (r, id) = match st.str("resume") {
        Some(id) => (open("session/resume", Some(id)).or_else(|_| {
            // An agent that only loads replays the history, which is recorded already.
            lock(s).acp.replaying = true;
            let r = open("session/load", Some(id));
            lock(s).acp.replaying = false;
            r
        })?, id.to_owned()),
        None => { let r = open("session/new", None)?; let id = r["sessionId"].as_str().ok_or("The agent did not open a session")?.to_owned(); (r, id) }
    };
    let found = {
        let mut c = lock(s);
        c.acp.configure(&r["configOptions"]);
        c.acp.applied = applied_of(&c.acp.config);
        if truthy(&r["modes"]["currentModeId"]) { c.acp.applied.insert("mode".into(), r["modes"]["currentModeId"].clone()); }
        let l = list(&r["models"]["availableModels"]);
        c.acp.models = l.iter().filter_map(|m| m["modelId"].as_str().or(m["id"].as_str())).filter(|m| !m.is_empty()).map(Into::into).collect();
        if truthy(&r["models"]["currentModelId"]) { c.acp.applied.insert("model".into(), text(&r["models"]["currentModelId"]).into()); }
        c.opened(&id);
        let m = models(&c.acp.config, l);
        if let Some(m) = &m { c.say("models", json!({ "models": m })); }
        m
    };
    apply(s);
    Ok(json!({ "ok": true, "sessionId": id, "models": found }))
}
/// Set the picks the next turn runs with; only changes are sent.
fn apply(s: &Shared) {
    let (o, model, effort) = { let c = lock(s); (c.options.clone(), model_option(&c.acp.config).map_or("model".into(), |m| text(&m["id"])), effort_option(&c.acp.config).map(|m| text(&m["id"]))) };
    set(s, &model, &o["model"]);
    // Another model may bring other options.
    match effort.or_else(|| effort_option(&lock(s).acp.config).map(|m| text(&m["id"]))) { Some(e) => set(s, &e, &o["effort"]), None => { set(s, "thought_level", &o["effort"]); set(s, "effort", &o["effort"]); } }
    let mode = {
        let c = lock(s);
        o["access"].as_str().filter(|m| !m.is_empty() && *m != "full" && !c.acp.full && c.acp.applied.get("mode").is_none_or(|a| a != m)).map(|m| (m.to_owned(), json!({ "sessionId": c.id, "modeId": m })))
    };
    if let Some((m, p)) = mode { if rpc(s, "session/set_mode", p, None).is_ok() { lock(s).acp.applied.insert("mode".into(), m.into()); } }
}
fn set(s: &Shared, id: &str, v: &Value) {
    if !truthy(v) || *v == "default" { return; }
    let (sid, offered, own) = {
        let c = lock(s);
        if c.acp.applied.get(id) == Some(v) { return; }
        (c.id.clone(), c.acp.config.iter().any(|c| c["id"] == id && values(c).iter().any(|x| text(&x["value"]) == text(v))), id == "model" && c.acp.models.iter().any(|m| v == m))
    };
    if offered {
        let Ok(r) = rpc(s, "session/set_config_option", json!({ "sessionId": sid, "configId": id, "value": v }), None) else { return };
        let mut c = lock(s);
        c.acp.applied.insert(id.into(), v.clone());
        if r["configOptions"].is_array() { c.acp.configure(&r["configOptions"]); if id == "model" { say_efforts(&c, v); } }
    } else if own {
        // No such option: this agent switches models with a call of its own.
        let Ok(r) = rpc(s, "session/set_model", json!({ "sessionId": sid, "modelId": v }), None) else { return };
        let mut c = lock(s);
        c.acp.applied.insert("model".into(), v.clone());
        if r["configOptions"].is_array() { c.acp.renew(&r["configOptions"], Some(v.clone())); say_efforts(&c, v); }
    }
}

// ── The transcript ──
pub fn append(dir_ok: bool, id: &str, item: Value) {
    if !dir_ok || !re!(r"^[\w.:-]+$").is_match(id) || id.starts_with('.') { return; }
    append_to(&crate::threads::acp_file(id), item);
}
/// Add one line to a transcript file.
pub fn append_to(f: &std::path::Path, mut item: Value) {
    if item["ts"].is_null() { item["ts"] = iso(now_ms() as f64).into(); }
    let open = || std::fs::OpenOptions::new().create(true).append(true).open(f);
    let r = open().or_else(|_| { std::fs::create_dir_all(f.parent().unwrap())?; open() }).and_then(|mut o| o.write_all(format!("{item}\n").as_bytes()));
    if let Err(e) = r { eprintln!("[chat] transcript: {e}"); }
}
pub fn record(c: &mut Core, mut item: Value) {
    if c.acp.replaying || !c.acp.record { return; }
    if item["ts"].is_null() { item["ts"] = iso(now_ms() as f64).into(); }
    if zcode::waits(c, &item) { return; }
    if let Some(id) = &c.id { append(true, id, item); }
}
pub fn flush(c: &mut Core) { if let Some((role, t)) = c.acp.said.take() { if !t.trim().is_empty() { record(c, json!({ "role": role, "text": t.trim() })); } } }
/// The agent's words as they come, recorded once something else follows.
pub fn say(c: &mut Core, role: &'static str, t: &str) {
    if c.acp.said.as_ref().is_some_and(|s| s.0 != role) { flush(c); }
    c.acp.said.get_or_insert((role, String::new())).1.push_str(t);
}
pub fn tool<'a>(c: &'a mut Core, id: &str) -> &'a mut Tool {
    let l = &mut c.acp.tools;
    let i = l.iter().position(|t| t.id == id).unwrap_or_else(|| { l.push(Tool { id: id.into(), name: "tool".into(), ..Default::default() }); l.len() - 1 });
    &mut l[i]
}
pub fn delegate_input(v: &Value) -> Value { let i = json_input(v); if i.is_null() { json!({}) } else { i } }
pub fn pretty(v: &Value) -> String { v.as_str().map_or_else(|| serde_json::to_string_pretty(v).unwrap_or_default(), Into::into) }
/// `started`: a subagent's call, shown while it runs. Its end is recorded under the same callId.
pub fn record_tool(c: &mut Core, t: &Tool, error: bool, started: bool) {
    let none = json!({});
    let input = t.input.as_ref().filter(|i| !i.is_null()).unwrap_or(&none);
    let title = if t.title.is_empty() { tool_summary(input) } else { t.title.clone() };
    let mut i = json!({ "role": "tool", "name": t.name, "summary": short(&title, 200), "detail": short(&pretty(input), DETAIL) });
    if is_delegate(&t.name) { i["input"] = delegate_input(input); i["callId"] = t.id.clone().into(); }
    if let Some(o) = t.output.as_ref().filter(|_| !started) { i["output"] = tool_output(o).into(); }
    if error { i["error"] = true.into(); }
    record(c, i);
}
/// It died in the middle of a turn: what it said and did stays, and the turn is marked as cut short.
pub fn crashed(c: &mut Core, why: Option<&str>) {
    flush(c);
    for t in std::mem::take(&mut c.acp.tools) { record_tool(c, &t, true, false); }
    record(c, json!({ "role": "interrupt", "reason": "crash", "text": why.unwrap_or("") }));
}

// ── What it sends ──
pub fn message(c: &mut Core, m: &Value) {
    if c.answered(m) { return; }
    if m["method"] == "session/update" { return update(c, &m["params"]["update"]); }
    if m["id"].is_null() { return; }
    let id = m["id"].clone();
    let reply = |c: &Core, id: &Value, r: Value| c.write(&json!({ "jsonrpc": "2.0", "id": id, "result": r }));
    // No files or terminal were offered: the agent uses its own tools.
    if m["method"] != "session/request_permission" { return c.write(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("TerminalVibe does not handle {}", text(&m["method"])) } })); }
    if let Some(r) = asks::acp_auto(&m["params"], c.acp.full) { return reply(c, &id, r); }
    let (o, no) = (m["params"]["options"].clone(), json!({ "outcome": { "outcome": "cancelled" } }));
    let (rid, off) = (id.clone(), no.clone());
    c.ask(&asks::acp_permission(&m["params"]), move |c, a| {
        let pick = a["index"].as_u64().and_then(|i| o.get(i as usize));
        reply(c, &rid, pick.map_or(no, |o| json!({ "outcome": { "outcome": "selected", "optionId": o["optionId"] } })))
    }).cancel = Some(Box::new(move |c| reply(c, &id, off)));
}
fn update(c: &mut Core, u: &Value) {
    let kind = u["sessionUpdate"].as_str().unwrap_or("");
    match kind {
        "available_commands_update" => {
            // Antigravity lists its own controls among its commands and skills.
            let own = |n: &str| c.harness == "antigravity" && ["goal", "compact", "schedule", "browser", "plan", "swarm"].contains(&n);
            c.acp.skills = Some(list(&u["availableCommands"]).iter().filter(|k| k["name"].as_str().is_some_and(|n| re!(r"^[A-Za-z0-9_:.-]+$").is_match(n) && !own(n))).map(|k| Map::from_iter(["name", "description"].iter().filter(|f| !k[**f].is_null()).map(|f| (f.to_string(), k[*f].clone())))).collect());
            *c.acp.listed.0.lock().unwrap() = true;
            return c.acp.listed.1.notify_all();
        }
        "usage_update" => {
            let n = |v: &Value| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok());
            let (used, max) = (n(&u["used"]).unwrap_or(0.0), n(&u["size"]).unwrap_or(0.0));
            if max <= 0.0 { return; }
            c.acp.window = max;
            if used > 0.0 {
                let mut i = json!({ "role": "usage", "used": u["used"], "max": u["size"] });
                if let Some(m) = c.acp.model() { i["model"] = m.clone(); }
                if u["cost"]["amount"].is_number() { i["cost"] = u["cost"]["amount"].clone(); }
                record(c, i);
            }
            return;
        }
        "config_option_update" if u["configOptions"].is_array() => {
            let old = c.acp.applied.get("model").cloned();
            c.acp.renew(&u["configOptions"], None);
            let m = model_option(&c.acp.config).and_then(|m| c.acp.applied.get(m["id"].as_str()?)).filter(|v| !v.is_null()).map(|v| text(v).into()).or(old);
            if let Some(m) = m { c.acp.applied.insert("model".into(), m); }
            let l: Vec<Value> = c.acp.models.iter().map(|m| json!({ "modelId": m })).collect();
            if let Some(m) = models(&c.acp.config, &l) { c.say("models", json!({ "models": m })); }
            if let Some(m) = c.acp.model().cloned() { say_efforts(c, &m); }
            return;
        }
        _ => {}
    }
    if c.acp.replaying { return; }
    match kind { "agent_message_chunk" => c.word(u["content"]["text"].as_str().unwrap_or("")), "tool_call" => c.word("\n"), _ => {} }
    match kind {
        "agent_message_chunk" | "agent_thought_chunk" => say(c, if kind == "agent_message_chunk" { "assistant" } else { "thinking" }, if u["content"]["type"] == "text" { u["content"]["text"].as_str().unwrap_or("") } else { "" }),
        "tool_call" | "tool_call_update" => { if kind == "tool_call" { flush(c); } tool_update(c, u) }
        _ => {}
    }
}
fn tool_update(c: &mut Core, u: &Value) {
    let id = text(&u["toolCallId"]);
    let old = c.acp.tools.iter().position(|t| t.id == id);
    let name = [&u["name"]].into_iter().find(|n| truthy(n)).map(text).or(old.map(|i| c.acp.tools[i].name.clone())).unwrap_or_else(|| if truthy(&u["kind"]) { text(&u["kind"]) } else { "tool".into() });
    let args = [&u["rawInput"], &u["args"]].into_iter().find(|v| !v.is_null());
    let failed = u["status"] == "failed";
    let mine = c.acp.question.as_ref().is_some_and(|q| q.0 == id);
    if asks::is_question_tool(&name) || c.acp.asked.contains(&id) || mine {
        if let Some(i) = old { c.acp.tools.remove(i); }
        // The end of a question already shown arrives with the next turn.
        if c.acp.asked.contains(&id) { return; }
        if failed { c.acp.asked.insert(id); if mine { c.acp.question = None; } return; }
        let q = args.and_then(asks::tool_questions);
        if q.is_some() || !mine { c.acp.question = Some((id, q)); }
        return;
    }
    let t = tool(c, &id);
    // Updates often carry a kind and no name: a named tool keeps its own.
    if truthy(&u["name"]) { t.name = text(&u["name"]); } else if t.name == "tool" && truthy(&u["kind"]) { t.name = text(&u["kind"]); }
    if truthy(&u["title"]) { t.title = text(&u["title"]); }
    if let Some(a) = args { t.input = Some(a.clone()); }
    if let Some(o) = [&u["rawOutput"], &u["content"]].into_iter().find(|v| !v.is_null()) { t.output = Some(o.clone()); }
    if failed || u["status"] == "completed" {
        let i = c.acp.tools.iter().position(|t| t.id == id).unwrap();
        let t = c.acp.tools.remove(i);
        record_tool(c, &t, failed, false);
    } else if t.input.is_some() && is_delegate(&t.name) {
        // A subagent, shown running; again once a later update first brings its prompt.
        let shaped = truthy(&delegate_input(t.input.as_ref().unwrap())["prompt"]);
        if !t.started || (shaped && !t.shaped) {
            (t.started, t.shaped) = (true, shaped);
            let i = c.acp.tools.iter().position(|t| t.id == id).unwrap();
            let t = std::mem::take(&mut c.acp.tools[i]);
            record_tool(c, &t, false, true);
            c.acp.tools[i] = t;
        }
    }
}
pub fn list_skills(s: &Shared) -> Vec<Skill> {
    let listed = { let c = lock(s); if let Some(l) = &c.acp.skills { return l.clone(); } c.acp.listed.clone() };
    drop(listed.1.wait_timeout_while(listed.0.lock().unwrap(), Duration::from_millis(1500), |d| !*d));
    lock(s).acp.skills.clone().unwrap_or_default()
}

// ── Turns ──
/// Questions that ended a turn (Antigravity's ask_question), asked in the tray; the answers are the next message.
fn ask_questions(c: &mut Core, q: Arc<Vec<asks::Question>>, i: usize, mut said: Vec<String>) {
    if !c.alive { return; }
    let Some(x) = q.get(i) else {
        let t = asks::answers(&q, &said);
        if !t.is_empty() { if c.harness == "zcode" { zcode::send(c, t, false) } else { send(c, t, false) } }
        return;
    };
    let who = match &*c.harness { "antigravity" => "Antigravity", "zcode" => "ZCode", _ => "The agent" };
    let ask = asks::tool_question(x, i, q.len(), &format!("{who} has a question"));
    let (own, multi, all) = (ask.clone(), x.multi, q.clone());
    c.ask(&ask, move |c, a| { said.push(asks::picked(&own, a, multi).join(", ").trim().into()); ask_questions(c, all, i + 1, said); }).tool = true;
}
pub fn send(c: &mut Core, text: String, steer: bool) {
    c.close_asks(|a| a.tool);
    let (rev, was) = (c.rev, c.busy);
    c.waiting += 1;
    c.work();
    // There is no steering in ACP: the running turn is cancelled, and this message follows with all that was done so far.
    if steer && was {
        if let Some(a) = &c.acp.active { a.store(true, Relaxed); }
        c.cancel_asks();
        cancel(c);
    }
    c.enqueue(move |s| {
        let me = Arc::new(AtomicBool::new(false));
        {
            let mut c = lock(s);
            if !c.alive || rev != c.rev { return c.skipped(); }
            c.acp.active = Some(me.clone());
            record(&mut c, json!({ "role": "user", "text": text }));
            if is_compact(&text) { c.compact(true); } // no event says so: the turn is it
        }
        let r = turn(s, &text, rev, &me);
        let mut c = lock(s);
        let off = me.load(Relaxed) || rev != c.rev;
        if c.alive { end_turn(&mut c, match r { Ok(why) => why, Err(e) => (!off).then_some(e) }); } // its end was told already
        if c.acp.active.as_ref().is_some_and(|a| Arc::ptr_eq(a, &me)) { c.acp.active = None; }
    });
}
fn turn(s: &Shared, msg: &str, rev: u64, me: &AtomicBool) -> Res<Option<String>> {
    apply(s);
    let refs = if msg.trim_start().starts_with('/') { vec![] } else { refs(s, msg) };
    let mut prompt = msg.to_owned();
    if !refs.is_empty() {
        let native = list_skills(s);
        let (agy, cwd, env) = { let c = lock(s); (c.harness == "antigravity", c.cwd.clone(), c.env.clone()) };
        let own = if agy { complete::agy_skills(&cwd, &env) } else { complete::agent_skills(&cwd) };
        prompt = as_command(msg, &refs, &complete::dedupe([native.clone(), own.clone()].concat()));
        if !agy { let extra: Vec<&str> = refs.into_iter().filter(|r| has(&native, r).is_none()).collect(); prompt = with_paths(prompt, &extra, &own); }
    }
    let (id, pictures) = { let mut c = lock(s); if !c.alive || rev != c.rev || me.load(Relaxed) { return Ok(None); } (c.id.clone(), std::mem::take(&mut c.acp.pictures)) };
    let mut blocks = vec![json!({ "type": "text", "text": prompt })];
    if lock(s).acp.sees { blocks.extend(pictures.iter().map(|p| json!({ "type": "image", "mimeType": p["mediaType"], "data": p["data"] }))); }
    let r = rpc(s, "session/prompt", json!({ "sessionId": id, "prompt": blocks }), None)?;
    let n = |k: &str| r["usage"][k].as_f64().unwrap_or(0.0);
    let num = crate::transcript::num;
    let (input, read, write, out) = (n("inputTokens"), n("cachedReadTokens"), n("cachedWriteTokens"), n("outputTokens"));
    if input + read + write + out > 0.0 {
        let mut c = lock(s);
        let mut i = json!({ "role": "usage", "turn": { "input": num(input), "cacheRead": num(read), "cacheWrite": num(write), "output": num(out) } });
        if c.acp.window > 0.0 { i["max"] = num(c.acp.window); }
        if let Some(m) = c.acp.model() { i["model"] = m.clone(); }
        record(&mut c, i);
    }
    Ok(r["stopReason"].as_str().filter(|r| !["", "end_turn", "cancelled"].contains(r)).map(|r| format!("stopped ({r})")))
}
pub fn end_turn(c: &mut Core, error: Option<String>) {
    flush(c);
    // What is left is recorded. A subagent's call stays known: its end can come after the turn, for the same row.
    for mut t in std::mem::take(&mut c.acp.tools) {
        if asks::is_question_tool(&t.name) { continue; }
        if !t.ended { record_tool(c, &t, false, false); t.ended = true; }
        if is_delegate(&t.name) { c.acp.tools.push(t); }
    }
    let q = c.acp.question.take();
    if let Some((id, _)) = &q { c.acp.asked.insert(id.clone()); }
    c.waiting = c.waiting.saturating_sub(1);
    if c.waiting == 0 {
        // The question comes before the idle: the chat then waits for the answer and sends nothing it had queued.
        if let (None, Some((_, Some(q)))) = (&error, q) { ask_questions(c, Arc::new(q), 0, vec![]); }
        c.idle(error);
    } else if let Some(e) = error { c.say("idle", json!({ "error": e })); } // another message still runs
}
fn cancel(c: &Core) { if let Some(id) = &c.id { c.write(&json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": id } })); } }
pub fn interrupt(c: &mut Core) {
    c.rev += 1;
    c.cancel_asks();
    if c.busy || c.acp.active.is_some() { cancel(c); }
}
pub fn set_access(c: &mut Core, access: &Value) {
    // Full access is a start flag: the chat restarts on the next message when that changes.
    if (*access == "full") != c.acp.full { return; }
    c.options["access"] = access.clone();
    if !c.busy { if let Some(s) = c.shared() { std::thread::spawn(move || apply(&s)); } }
}

// ── Asking without a chat ──
/// Open a session, read something from it, close it. An unused session isn't kept.
pub fn probe<T>(harness: &str, st: Start, read: impl FnOnce(&Shared, &Value) -> T) -> Res<T> {
    let s = Core::new("acp-probe", harness, None);
    let late = Arc::downgrade(&s);
    std::thread::spawn(move || { std::thread::sleep(Duration::from_secs(8)); if let Some(s) = late.upgrade() { let c = lock(&s); if let Some(p) = &c.proc { p.signal(libc::SIGTERM); } } });
    let r = start(&s, st).map(|r| read(&s, &r));
    end_probe(s);
    r
}
fn end_probe(s: Shared) {
    { let mut c = lock(&s); if let Some(id) = c.id.clone() { drop(c.request("session/close", json!({ "sessionId": id }))); } }
    std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(300)); lock(&s).stop(); });
}
/// The thinking levels of one model, for agents that tell them only once it is picked. The session asked stays open for
/// 20 seconds, while the user looks through the list.
pub fn model_efforts(harness: &str, model: &str) -> Value {
    type Slot = Arc<Mutex<(Option<Shared>, u64)>>;
    static OPEN: LazyLock<Mutex<HashMap<String, Slot>>> = LazyLock::new(Default::default);
    let conf = &providers::load()[harness];
    if model.is_empty() || model == "default" || !truthy(&conf["source"]) { return Value::Null; }
    let slot = OPEN.lock().unwrap().entry(harness.into()).or_default().clone();
    let mut g = slot.lock().unwrap();
    if !g.0.as_ref().is_some_and(|s| lock(s).alive) {
        let s = Core::new("effort-probe", harness, None);
        if acp_start(harness, conf, "effort-probe", false).and_then(|st| start(&s, st)).is_err() { lock(&s).stop(); return Value::Null; }
        g.0 = Some(s);
    }
    let s = g.0.clone().unwrap();
    let (id, opt, own) = { let c = lock(&s); (c.id.clone(), model_option(&c.acp.config).map_or("model".into(), |m| text(&m["id"])), c.acp.models.iter().any(|m| m == model)) };
    let mut r = rpc(&s, "session/set_config_option", json!({ "sessionId": id, "configId": opt, "value": model }), Some(15)).unwrap_or_default();
    if !r["configOptions"].is_array() && own { r = rpc(&s, "session/set_model", json!({ "sessionId": id, "modelId": model }), Some(15)).unwrap_or_default(); }
    if r["configOptions"].is_array() { lock(&s).acp.configure(&r["configOptions"]); }
    g.1 += 1;
    let (n, slot) = (g.1, slot.clone());
    std::thread::spawn(move || { std::thread::sleep(Duration::from_secs(20)); let mut g = slot.lock().unwrap(); if g.1 == n { if let Some(s) = g.0.take() { lock(&s).stop(); } } });
    if r["configOptions"].is_array() { efforts(list(&r["configOptions"])) } else { Value::Null }
}
