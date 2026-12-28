//! OpenCode through `opencode serve`: its events carry the messages, tools and questions. Its own history is only in a
//! database, so the session records what the chat shows, as for ACP agents.
use crate::sys::libc;
use super::opencode_api::{Client, LOST};
use super::*;
use crate::transcript::{is_delegate, iso, num, opencode_files, short, text, tool_output, tool_summary, truthy};
use std::collections::HashSet;

const START: Duration = Duration::from_secs(30);
#[derive(Default)]
pub struct State {
    pub client: Option<Arc<Client>>,
    user: HashSet<String>, parts: Vec<(String, &'static str, String, String)>, tools: Vec<(String, Value)>,
    done_tools: HashSet<String>, done_parts: HashSet<String>, started: HashSet<String>, shaped: HashSet<String>,
    children: HashSet<String>, // subagents' sessions: their steps go to transcripts of their own
    jobs: Vec<(String, Value)>, ended: HashMap<String, (&'static str, Option<String>)>,
    usage: HashSet<String>, cost: f64, limits: HashMap<String, f64>,
    error: Option<String>, status: bool, posting: bool, pending_idle: bool, aborted: bool, turn: u64,
    pub turn_ended: Option<Sender<()>>,
    /// How much of each answer went to the session's ear.
    heard: HashMap<String, usize>,
}
fn list(v: &Value) -> &[Value] { v.as_array().map_or(&[], Vec::as_slice) }

// ── The server ──
struct Server { client: Client, proc: Proc }
fn serve(bin: &str, env: &Env, cwd: &str, end: impl FnOnce(Exit) + Send + 'static) -> Res<Server> {
    let password = hex(&random_bytes::<32>());
    let mut env = env.clone();
    env.extend([("OPENCODE_SERVER_USERNAME", "opencode"), ("OPENCODE_SERVER_PASSWORD", &*password), ("OPENCODE_PASSWORD", &*password)].map(|(k, v)| (k.to_owned(), v.to_owned())));
    let (tx, rx) = channel::<Option<(String, bool)>>();
    let gone = tx.clone();
    let args = ["serve", "--hostname=127.0.0.1", "--port=0"].map(String::from);
    // 2.x drops the "opencode " in front, and has another API.
    let line = move |l: &[u8]| if let Some(m) = std::str::from_utf8(l).ok().and_then(|l| re!(r"^(opencode )?server listening on (http://127\.0\.0\.1:\d+)\s*$").captures(l)) { let _ = tx.send(Some((m[2].into(), m.get(1).is_none()))); };
    let (proc, _) = spawn(bin, &args, Some(Path::new(cwd)), &env, false, false, line, move |e| { let _ = gone.send(None); end(e); })?;
    let at = match rx.recv_timeout(START) { Ok(Some(a)) => a, r => { proc.signal(libc::SIGTERM); return Err(if r.is_ok() { "OpenCode server exited" } else { "OpenCode server did not start in time" }.into()) } };
    Ok(Server { client: Client::new(&at.0, &password, at.1, cwd), proc })
}
pub fn models(bin: &str, env: &Env, cwd: &str) -> Res<Value> {
    static ONE: Mutex<()> = Mutex::new(()); // servers starting side by side slow each other down past the limit
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let s = serve(bin, env, cwd, |_| ())?;
    let r = s.client.providers(30);
    s.proc.signal(libc::SIGTERM);
    let (all, on) = r?;
    let mut l: Vec<(String, Value)> = all.iter().filter(|p| on.contains(&p["id"])).flat_map(|p| p["models"].as_object().into_iter().flatten().map(move |(_, m)| {
        let v = &m["variants"];
        let mut e = vec!["default".to_owned()];
        for i in v.as_array().map(|a| a.iter().filter_map(|v| v["id"].as_str().map(Into::into)).collect::<Vec<String>>()).unwrap_or_else(|| v.as_object().into_iter().flatten().map(|x| x.0.clone()).collect()) { if !i.is_empty() && !e.contains(&i) { e.push(i); } }
        let name = format!("{} · {}", text(&m["name"]), text(&p["name"]));
        (name.clone(), json!({ "id": format!("{}/{}", text(&p["id"]), text(&m["id"])), "name": name, "efforts": e, "defaultEffort": "default" }))
    })).collect();
    l.sort_by(|a, b| natural_cmp(&a.0, &b.0));
    Ok(l.into_iter().map(|x| x.1).collect())
}
/// OpenCode allows every tool by default, so a chat would always have full access: the risky ones ask, and the chat's
/// pick answers. What the user denied stays denied. 1.x calls the shell "bash", 2.x "shell".
pub fn ask_config(content: &str) -> String {
    let mut c = serde_json::from_str::<Value>(content).ok().filter(Value::is_object).unwrap_or_else(|| json!({}));
    let mut p = match &c["permission"] { Value::String(s) => Map::from_iter([("*".into(), s.clone().into())]), Value::Object(o) => o.clone(), _ => Map::new() };
    for k in ["edit", "write", "patch", "multiedit", "apply_patch", "bash", "shell", "webfetch", "external_directory"] { if p.get(k).is_none_or(|v| v != "deny") { p.insert(k.into(), "ask".into()); } }
    c["permission"] = p.into();
    c.to_string()
}
/// Models that think before every answer unless they are told not to, which takes them longer than the answer: said the way
/// each takes it. Only for work in a page, and unless a level was picked.
/// Models whose service doesn't know that switch.
static PLAIN: Mutex<Vec<String>> = Mutex::new(vec![]);
/// Whether an error is about the switch; from then on it is left out.
pub fn stumbled(model: &str, e: &str) -> bool { let mut l = PLAIN.lock().unwrap(); let new = quick_of(model) != json!({}) && !l.iter().any(|m| m == model) && re!(r"(?i)thinking|reasoning|parameter|unknown|unrecogni|unsupported|not permitted|extra inputs|invalid|bad request|400|422").is_match(e); if new { l.push(model.into()); } new }
fn quick(model: &str, effort: &str) -> Value { if !matches!(effort, "" | "low" | "default" | "none" | "minimal") || PLAIN.lock().unwrap().iter().any(|m| m == model) { json!({}) } else { quick_of(model) } }
fn quick_of(model: &str) -> Value {
    let m = model.to_lowercase();
    if m.starts_with("openrouter/") { return if re!(r"deepseek|glm|kimi|qwen|minimax|mimo").is_match(&m) { json!({ "reasoning": { "enabled": false } }) } else { json!({}) }; }
    if re!(r"deepseek|glm|kimi").is_match(&m) { return json!({ "thinking": { "type": "disabled" } }); }
    if re!(r"qwen").is_match(&m) { return json!({ "enable_thinking": false }); }
    json!({})
}
pub fn start(s: &Shared, st: Start) -> Res<Value> {
    let mut env = st.env.clone();
    let conf = ask_config(env.get("OPENCODE_CONFIG_CONTENT").map_or("", |c| c));
    // One that only answers is offered no tool at all.
    let conf = if st.str("aside").is_some() { let mut v: Value = serde_json::from_str(&conf).unwrap_or(json!({})); v["permission"] = v["permission"].as_object().map(|o| o.keys().map(|k| (k.clone(), "deny".into())).chain([("*".to_owned(), "deny".into())]).collect::<Map<_, _>>()).unwrap_or_default().into();
        // Its own instructions are for coding, long, and read again with every turn; and no title is needed.
        v["agent"]["page"] = json!({ "mode": "primary", "prompt": st.str("aside").unwrap_or(""), "permission": { "*": "deny" }, "options": quick(st.opts["options"]["model"].as_str().unwrap_or(""), st.opts["options"]["effort"].as_str().unwrap_or("")) });
        v["agent"]["title"] = json!({ "disable": true });
        v.to_string()
    } else { conf };
    env.insert("OPENCODE_CONFIG_CONTENT".into(), conf);
    let cwd = if st.cwd().is_empty() { show(&home()) } else { st.cwd() };
    {
        let mut c = lock(s);
        if st.opts["options"].is_object() { c.options = st.opts["options"].clone(); }
        (c.cwd, c.env, c.acp.record) = (cwd.clone(), Arc::new(env.clone()), st.transcripts);
    }
    let me = Arc::downgrade(s);
    let v = serve(&st.bin, &env, &cwd, move |e| if let Some(s) = me.upgrade() { let mut c = lock(&s); let code = e.code; c.oc.turn_ended = None; c.dead_with(code, code.filter(|n| *n != 0).map(|n| format!("OpenCode exited with code {n}"))); })?;
    let client = Arc::new(v.client);
    {
        let mut c = lock(s);
        if c.stopped { v.proc.signal(libc::SIGTERM); return Err("Stopped".into()); }
        (c.proc, c.oc.client, c.alive) = (Some(v.proc), Some(client.clone()), true);
    }
    // The turn lives on the server and this stream tells how it goes: one that ends is opened again, never an error.
    let (me, cl) = (Arc::downgrade(s), client.clone());
    std::thread::spawn(move || {
        let alive = || me.upgrade().is_some_and(|s| lock(&s).alive);
        while alive() {
            cl.events(|e| { let Some(s) = me.upgrade() else { return false }; let mut c = lock(&s); if c.alive { event(&mut c, &e); } c.alive });
            if alive() { std::thread::sleep(Duration::from_millis(500)); }
        }
    });
    let id = match (st.str("resume"), st.str("fork")) { (Some(r), _) => client.get(r), (_, Some(f)) => client.fork(f), _ => client.create() }?;
    lock(s).opened(&id);
    Ok(json!({ "ok": true, "sessionId": id }))
}

// ── Events ──
fn failure(e: &Value) -> Option<String> { [&e["data"]["message"], &e["message"], e].into_iter().find_map(|v| v.as_str().filter(|s| !s.is_empty())).map(|s| short(s, 400)) }
fn event(c: &mut Core, e: &Value) {
    let (kind, p) = (e["type"].as_str().unwrap_or(""), &e["properties"]);
    if let Some(sid) = p["sessionID"].as_str().filter(|s| !s.is_empty() && c.id.as_deref() != Some(s)) {
        // A subagent's session adds its messages and steps, and never ends the turn. What it asks is asked here: it has
        // nobody else, and would wait forever.
        if !c.oc.children.contains(sid) || !matches!(kind, "message.updated" | "message.part.updated" | "permission.asked" | "permission.replied" | "question.asked" | "question.replied" | "question.rejected") { return; }
    }
    let idle = |c: &mut Core| if c.oc.posting { c.oc.pending_idle = true } else if c.waiting > 0 { let e = c.oc.error.clone().filter(|_| !c.oc.aborted); end_turn(c, e) };
    match kind {
        "message.updated" => {
            let i = &p["info"];
            if i["role"] == "user" { c.oc.user.insert(text(&i["id"])); }
            else if i["role"] == "assistant" && (truthy(&i["time"]["completed"]) || truthy(&i["finish"])) {
                flush(c);
                // 1.x: the message's tokens and cost (2.x sends session.usage).
                if truthy(&i["time"]["completed"]) && truthy(&i["tokens"]) && i["sessionID"].as_str() == c.id.as_deref() && c.oc.usage.insert(text(&i["id"])) {
                    c.oc.cost += i["cost"].as_f64().unwrap_or(0.0);
                    let model = (truthy(&i["providerID"]) && truthy(&i["modelID"])).then(|| format!("{}/{}", text(&i["providerID"]), text(&i["modelID"])));
                    usage(c, &i["tokens"], Some(c.oc.cost), model);
                }
            }
        }
        "session.usage" => usage(c, &p["tokens"], p["cost"].as_f64(), p["model"].as_str().map(Into::into)),
        "session.compacting" => c.compact(true),
        "session.compacted" => { c.compact(false); record(c, json!({ "role": "event", "kind": "compact" }), None); }
        "session.job" => {
            let (j, id) = (&p["job"], text(&p["job"]["id"]));
            if id.is_empty() { return; }
            if j["status"] != "running" { return end_job(c, &id, j["status"].as_str().unwrap_or(""), None, j); }
            if !c.oc.ended.contains_key(&id) { merge(c, &id, j.clone(), true); say_tasks(c); }
        }
        "session.background" => {
            end_job(c, &text(&p["id"]), p["state"].as_str().unwrap_or(""), Some(text(&p["text"])), &json!({ "kind": p["kind"], "title": p["description"], "command": p["command"] }));
            // Its result is posted to the agent, which answers it: a turn of its own, unless a running one takes it in.
            if c.waiting == 0 { c.waiting = 1; c.work(); }
        }
        "message.part.updated" => part(c, &p["part"]),
        // Newer ones tell only what was added.
        "message.part.delta" if c.ear.is_some() && p["field"] == "text" => { let (id, d) = (text(&p["partID"]), p["delta"].as_str().unwrap_or("")); if c.oc.parts.iter().any(|x| x.0 == id && x.1 == "assistant") { c.word(d); *c.oc.heard.entry(id).or_default() += d.len(); } }
        "permission.asked" => permission(c, p),
        "question.asked" => questions(c, text(&p["id"]), Arc::new(p["questions"].clone()), 0, vec![]),
        "permission.replied" | "question.replied" | "question.rejected" => { let id = &p["requestID"]; c.close_asks(|a| a.request == *id); }
        "session.error" => if let Some(e) = failure(&p["error"]) { c.oc.error = Some(e); },
        "session.status" => {
            c.oc.status = true; // 1.x sends session.idle too: one idle a turn, or it would end the next one
            let st = &p["status"];
            if st["type"] == "idle" { idle(c); }
            else if st["type"] == "retry" {
                let m = [&st["message"], &st["action"]["message"]].into_iter().find(|v| truthy(v)).map_or("OpenCode could not continue".into(), |v| short(&text(v), 400));
                // A retry with an action (quota, sign-in) never recovers: say why instead of working on forever.
                if truthy(&st["action"]) && c.waiting > 0 { end_turn(c, Some(m)); } else if c.oc.error.is_none() { c.oc.error = Some(m); }
            }
        }
        "session.idle" if !c.oc.status => idle(c),
        _ => {}
    }
}
fn part(c: &mut Core, p: &Value) {
    if truthy(&p["messageID"]) && c.oc.user.contains(&text(&p["messageID"])) { return; }
    let id = text(&p["id"]);
    match p["type"].as_str().unwrap_or("") {
        k @ ("text" | "reasoning") => {
            if k == "text" && (truthy(&p["synthetic"]) || truthy(&p["ignored"])) { return; }
            let new = (id.clone(), if k == "text" { "assistant" } else { "thinking" }, text(&p["text"]), text(&p["sessionID"]));
            if k == "text" && new.3 == c.id.as_deref().unwrap_or("") { let n = c.oc.heard.get(&id).copied().unwrap_or(0); if let Some(t) = new.2.get(n..) { c.word(t); c.oc.heard.insert(id.clone(), n + t.len()); } }
            match c.oc.parts.iter_mut().find(|x| x.0 == id) { Some(x) => *x = new, None => c.oc.parts.push(new) }
            if truthy(&p["time"]["end"]) { record_part(c, &id); }
        }
        "tool" => {
            match c.oc.tools.iter_mut().find(|t| t.0 == id) { Some(t) => t.1 = p.clone(), None => c.oc.tools.push((id.clone(), p.clone())) }
            let (st, input) = (&p["state"], &p["state"]["input"]);
            let status = st["status"].as_str().unwrap_or("");
            if let Some(child) = st["metadata"]["sessionId"].as_str().filter(|s| !s.is_empty() && p["tool"] == "task") {
                c.oc.children.insert(child.into());
                // Each call shows running, a follow-up to the same subagent too, with its prompt in the subagent's thread.
                if status == "running" && c.oc.started.insert(id.clone()) {
                    record_tool(c, p, true, None);
                    if truthy(&input["prompt"]) { record(c, json!({ "role": "user", "text": text(&input["prompt"]) }), Some(child)); }
                }
                // The call returned and it works on: its result ends it, not the turn's end.
                if truthy(&st["metadata"]["background"]) && !c.oc.ended.contains_key(child) {
                    c.oc.tools.retain(|t| t.0 != id);
                    merge(c, child, json!({ "kind": "subagent", "startedAt": now_ms(), "title": text(&input["description"]), "id": child, "part": p }), false);
                    say_tasks(c);
                }
            }
            // A subagent of ours: shown running too, and again once its prompt is there.
            if is_delegate(p["tool"].as_str().unwrap_or("")) && status == "running" {
                let shaped = acp::delegate_input(input)["prompt"].as_str().is_some_and(|t| !t.trim().is_empty());
                if !c.oc.started.contains(&id) || (shaped && !c.oc.shaped.contains(&id)) {
                    c.oc.started.insert(id.clone());
                    if shaped { c.oc.shaped.insert(id.clone()); }
                    record_tool(c, p, true, None);
                }
            }
            if status == "completed" || status == "error" {
                flush(c);
                c.oc.tools.retain(|t| t.0 != id);
                record_tool(c, p, false, None);
                // A command in the background shows running until its job ends.
                if let Some(sh) = st["metadata"]["shellID"].as_str().filter(|s| status == "completed" && truthy(&input["background"]) && !s.is_empty() && !c.oc.ended.contains_key(*s)) {
                    merge(c, sh, json!({ "kind": "shell", "startedAt": now_ms(), "title": text([&input["description"], &input["command"]].into_iter().find(|v| truthy(v)).unwrap_or(&Value::Null)), "id": sh, "part": p }), false);
                    say_tasks(c);
                }
            }
        }
        _ => {}
    }
}

// ── Background jobs (2.x): a command or a subagent that outlives its call ──
fn merge(c: &mut Core, id: &str, new: Value, wins: bool) {
    let i = c.oc.jobs.iter().position(|j| j.0 == id).unwrap_or_else(|| { c.oc.jobs.push((id.into(), json!({}))); c.oc.jobs.len() - 1 });
    let j = &mut c.oc.jobs[i].1;
    for (k, v) in new.as_object().unwrap() { if wins || j[k].is_null() || k == "id" || k == "part" { j[k] = v.clone(); } }
}
fn end_job(c: &mut Core, id: &str, status: &str, said: Option<String>, info: &Value) {
    if id.is_empty() || c.oc.ended.contains_key(id) { return; }
    let st = if status.starts_with("complete") || status.starts_with("succe") { "completed" } else if status.contains("fail") || status.contains("error") { "failed" } else { "stopped" };
    c.oc.ended.insert(id.into(), (st, said.clone()));
    let job = c.oc.jobs.iter().position(|j| j.0 == id).map(|i| c.oc.jobs.remove(i).1).unwrap_or_default();
    say_tasks(c);
    if truthy(&job["part"]) { c.oc.done_tools.remove(&text(&job["part"]["id"])); record_tool(c, &job["part"], false, Some((st, said.clone()))); }
    let of = |k: &str| [&job[k], &info[k]].into_iter().find(|v| truthy(v)).map(text).unwrap_or_default();
    let mut i = json!({ "role": "event", "kind": if of("kind") == "subagent" { "agent" } else { "bg" }, "status": st, "text": short(&said.unwrap_or_default(), 400), "title": of("title"), "command": of("command") });
    if c.busy { i["inTurn"] = true.into(); }
    record(c, i, None);
}
fn say_tasks(c: &Core) {
    let l: Vec<Value> = c.oc.jobs.iter().map(|(_, j)| {
        let meta = &j["part"]["state"]["metadata"];
        let sub = j["kind"] == "subagent" || j["part"]["tool"] == "task";
        let first = |l: &[&Value]| l.iter().find(|v| truthy(v)).map_or(Value::Null, |v| (*v).clone());
        json!({ "id": j["id"], "description": if truthy(&j["title"]) { j["title"].clone() } else { "Background task".into() }, "startedAt": if truthy(&j["startedAt"]) { j["startedAt"].clone() } else { now_ms().into() }, "toolUseId": j["part"]["id"], "output": first(&[&j["file"], &meta["file"]]),
            "kind": if sub { "subagent".into() } else if truthy(&j["kind"]) { j["kind"].clone() } else if truthy(&j["part"]) { "shell".into() } else { Value::Null }, "sessionId": first(&[&meta["sessionId"], if sub { &j["id"] } else { &Value::Null }]) })
    }).collect();
    c.say("tasks", json!({ "tasks": l }));
}
pub fn stop_task(c: &Core, id: &str) { if c.oc.jobs.iter().any(|j| j.0 == id) { let id = id.to_owned(); with(c, move |o| o.cancel_job(&id)); } }
/// Tell the server something, off the lock.
fn with(c: &Core, f: impl FnOnce(&Client) + Send + 'static) { if let Some(o) = c.oc.client.clone() { std::thread::spawn(move || f(&o)); } }

// ── The transcript ──
fn record(c: &Core, item: Value, sid: Option<&str>) { if let Some(id) = sid.filter(|s| c.oc.children.contains(*s)).or(c.id.as_deref()) { acp::append(c.acp.record, id, item); } }
fn record_part(c: &mut Core, id: &str) {
    if c.oc.done_parts.contains(id) { return; }
    let Some(i) = c.oc.parts.iter().position(|p| p.0 == id) else { return };
    let (id, role, t, sid) = c.oc.parts.remove(i);
    if t.trim().is_empty() { return; }
    c.oc.done_parts.insert(id);
    record(c, json!({ "role": role, "text": t.trim() }), Some(&sid));
}
fn flush(c: &mut Core) { for id in c.oc.parts.iter().map(|p| p.0.clone()).collect::<Vec<_>>() { record_part(c, &id); } }
/// Tokens of a model call (the context it filled) and the session's cost so far, for the chat's context meter.
fn usage(c: &mut Core, t: &Value, cost: Option<f64>, model: Option<String>) {
    let n = |v: &Value| v.as_f64().unwrap_or(0.0);
    let l = [n(&t["input"]), n(&t["cache"]["read"]), n(&t["cache"]["write"]), n(&t["output"]) + n(&t["reasoning"])];
    let used: f64 = l.iter().sum();
    let mut i = json!({ "role": "usage" });
    if let Some(x) = cost { i["cost"] = num(x); }
    if used == 0.0 { if cost.is_some() { record(c, i, None); } return; }
    i["used"] = num(used);
    i["turn"] = json!({ "input": num(l[0]), "cacheRead": num(l[1]), "cacheWrite": num(l[2]), "output": num(l[3]) });
    let Some(m) = model else { return record(c, i, None) };
    i["model"] = m.clone().into();
    let (known, me, cl, id) = (c.oc.limits.get(&m).copied(), c.shared(), c.oc.client.clone(), c.id.clone().unwrap_or_default());
    let put = move |c: &mut Core, max: f64| { if max > 0.0 { i["max"] = num(max); } record(c, i, None); };
    match (known, me, cl) {
        (Some(max), ..) => put(c, max),
        // The model's context window, asked once.
        (_, Some(s), Some(cl)) => { std::thread::spawn(move || { let max = cl.context_limit(&id, m.split_once('/').unwrap_or(("", &m))); let mut c = lock(&s); if max > 0.0 { c.oc.limits.insert(m, max); } put(&mut c, max); }); }
        _ => put(c, 0.0),
    }
}
/// `started`: a subagent's call while it runs; its result is recorded again under the same callId. `end`: a background
/// job's end, which updates its call the same way.
fn record_tool(c: &mut Core, p: &Value, started: bool, end: Option<(&'static str, Option<String>)>) {
    let id = text(&p["id"]);
    if c.oc.done_tools.contains(&id) { return; }
    let (st, none) = (&p["state"], json!({}));
    let input = if st["input"].is_null() { &none } else { &st["input"] };
    let (meta, tool) = (&st["metadata"], if truthy(&p["tool"]) { text(&p["tool"]) } else { "tool".into() });
    let (ok, bad) = (st["status"] == "completed", st["status"] == "error");
    // Only a finished call is final: one recorded at the turn's end may still get its result.
    if !started && (end.is_some() || ok || bad) { c.oc.done_tools.insert(id.clone()); }
    let from = st["time"]["start"].as_f64().filter(|t| *t > 0.0 && *t < 8.64e15);
    let job = end.clone().or_else(|| c.oc.ended.get(meta["shellID"].as_str()?).cloned());
    let mut i = json!({ "role": "tool", "callId": id, "name": tool });
    if let Some(f) = ok.then(|| opencode_files(&tool, input, meta, &c.cwd)).flatten() { i["files"] = f; }
    i["summary"] = short(&if truthy(&st["title"]) { text(&st["title"]) } else { tool_summary(input) }, 200).into();
    i["detail"] = short(&acp::pretty(input), 4000).into();
    let agent = tool == "task" && truthy(&meta["sessionId"]);
    if agent {
        let ms = if end.is_some() { Some(from.map_or(0.0, |f| now_ms() as f64 - f)) } else { st["time"]["end"].as_f64().filter(|e| *e > 0.0).zip(from).map(|(e, f)| e - f) };
        let status = if started || (truthy(&meta["background"]) && end.is_none()) { "running" } else if let Some(e) = &end { e.0 } else if bad { "failed" } else { "completed" };
        i["agent"] = json!({ "toolUseId": id, "sessionId": meta["sessionId"], "type": if truthy(&input["subagent_type"]) { text(&input["subagent_type"]) } else { "general".into() }, "description": text([&input["description"], &st["title"]].into_iter().find(|v| truthy(v)).unwrap_or(&Value::Null)),
            "prompt": text(&input["prompt"]), "model": meta["model"]["modelID"], "status": status, "ms": ms.map(num) });
    }
    if truthy(&input["background"]) && truthy(&meta["shellID"]) {
        i["bg"] = json!({ "command": text(&input["command"]), "description": text(&input["description"]), "status": job.as_ref().map_or("running", |j| j.0), "taskId": meta["shellID"], "file": if truthy(&meta["file"]) { meta["file"].clone() } else { Value::Null }, "startedAt": iso(from.unwrap_or(now_ms() as f64)) });
        if job.is_some() { i["bg"]["endedAt"] = iso(now_ms() as f64).into(); }
    }
    if is_delegate(&tool) { i["input"] = acp::delegate_input(input); }
    // Code tools carry their result as blocks (a screenshot's path rides in the text).
    let mut out = match &job {
        Some((_, Some(t))) => Some(tool_output(&t.clone().into())),
        _ if ok && !st["output"].is_null() => Some(tool_output(&st["output"])),
        _ if ok && st["content"].is_array() => Some(tool_output(&list(&st["content"]).iter().map(|c| text(&c["text"])).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n").into())),
        _ => None,
    };
    // A subagent's report comes wrapped.
    if agent { out = out.map(|o| if o.is_empty() { o } else { re!(r"<task_result>\n?((?s:.*?))\n?</task_result>").captures(&o).map_or(o.trim().into(), |m| m[1].trim().into()) }); }
    if let Some(o) = out.filter(|_| !started) { i["output"] = o.into(); }
    if bad { i["error"] = true.into(); if truthy(&st["error"]) { i["output"] = tool_output(&st["error"]).into(); } }
    record(c, i, p["sessionID"].as_str());
}

// ── Asks ──
fn permission(c: &mut Core, p: &Value) {
    let id = text(&p["id"]);
    if let Some(r) = asks::opencode_auto(c.option("access"), p["permission"].as_str().unwrap_or("")) { return with(c, move |o| o.permission(&id, r, None)); }
    let (ask, replies) = asks::opencode_permission(p);
    let (one, two) = (id.clone(), id);
    let a = c.ask(&ask, move |c, a| {
        let r = a["index"].as_u64().and_then(|i| replies.get(i as usize).copied()).unwrap_or("reject");
        let said = a["text"].as_str().filter(|t| !t.is_empty()).map(str::to_owned);
        with(c, move |o| o.permission(&one, r, said.as_deref()));
    });
    a.request = p["id"].clone();
    a.cancel = Some(Box::new(move |c| with(c, move |o| o.permission(&two, "reject", None))));
}
fn questions(c: &mut Core, id: String, l: Arc<Value>, i: usize, mut said: Vec<Vec<String>>) {
    let Some(q) = l.get(i) else { return with(c, move |o| o.answer(&id, said)) };
    let mut q = q.clone();
    let multi = truthy(&q["multiple"]);
    q["multiSelect"] = multi.into();
    let ask = asks::question(&q);
    let (own, rid, no, next) = (ask.clone(), id.clone(), id.clone(), l.clone());
    let a = c.ask(&ask, move |c, a| { said.push(asks::picked(&own, a, multi)); questions(c, rid, next, i + 1, said); });
    a.request = id.into();
    a.cancel = Some(Box::new(move |c| with(c, move |o| o.no_answer(&no))));
}
pub fn list_skills(s: &Shared) -> Vec<Skill> {
    let (cl, cwd, env) = { let c = lock(s); (c.oc.client.clone(), c.cwd.clone(), c.env.clone()) };
    complete::dedupe([cl.map(|c| c.skills()).unwrap_or_default(), complete::opencode_skills(&cwd, &env)].concat())
}

// ── Turns ──
pub fn send(c: &mut Core, msg: String, steer: bool, images: &Value) {
    let mut parts = vec![json!({ "type": "text", "text": msg })];
    parts.extend(list(images).iter().map(|i| json!({ "type": "file", "mime": i["mediaType"], "url": format!("data:{};base64,{}", text(&i["mediaType"]), text(&i["data"])) })));
    let rev = c.rev;
    // A prompt posted in the middle of a turn is taken in by it: one idle ends both.
    if let Some(s) = c.shared().filter(|_| steer && c.busy && c.waiting > 0 && c.id.is_some()) {
        record(c, json!({ "role": "user", "text": msg }), None);
        std::thread::spawn(move || {
            { let mut c = lock(&s); if !c.alive || rev != c.rev { return; } c.oc.posting = true; }
            let r = post(&s, &msg, parts);
            let mut c = lock(&s);
            c.oc.posting = false;
            if let Some(e) = r.err().or_else(|| c.oc.error.clone()) { if !c.oc.aborted && c.waiting > 0 { end_turn(&mut c, Some(e)); } }
            else if c.waiting == 0 { c.waiting = 1; c.work(); }
            else { c.oc.pending_idle = false; }
        });
        return;
    }
    c.waiting += 1;
    c.work();
    c.enqueue(move |s| {
        let (tx, over) = channel();
        let n = {
            let mut c = lock(s);
            if !c.alive || rev != c.rev { return c.skipped(); }
            // An error between turns must not fail this one.
            (c.oc.turn_ended, c.oc.aborted, c.oc.error, c.oc.pending_idle, c.oc.posting) = (Some(tx), false, None, false, true);
            c.oc.turn += 1;
            record(&c, json!({ "role": "user", "text": msg }), None);
            c.oc.turn
        };
        let r = post(s, &msg, parts);
        {
            let mut c = lock(s);
            // The turn may be over already, and the next message on its way.
            if n == c.oc.turn {
                c.oc.posting = false;
                let off = std::mem::take(&mut c.oc.aborted);
                if let Some(e) = r.err().or_else(|| c.oc.error.clone()) { end_turn(&mut c, (!off).then_some(e)); }
                else if std::mem::take(&mut c.oc.pending_idle) { end_turn(&mut c, None); }
                else { c.oc.aborted = off; }
            }
        }
        let _ = over.recv(); // the idle event, or the server's end
    });
}
/// "/compact" compacts, "/name args" runs one of OpenCode's own commands, anything else is a prompt, its $skills named
/// for the skill tool.
fn post(s: &Shared, msg: &str, mut parts: Vec<Value>) -> Res<()> {
    let (cl, id, cwd, env, model, variant, plan) = { let c = lock(s); (c.oc.client.clone().ok_or(LOST)?, c.id.clone().unwrap_or_default(), c.cwd.clone(), c.env.clone(), c.pick("model").map(str::to_owned), c.pick("effort").map(str::to_owned), c.option("access") == "plan") };
    let model = model.as_deref().and_then(|m| m.split_once('/'));
    let variant = variant.as_deref().filter(|_| model.is_some());
    let aside = lock(s).ear.is_some();
    let variant = variant.filter(|v| !(aside && matches!(*v, "low" | "minimal" | "none") && quick(&format!("{}/{}", model.map_or("", |m| m.0), model.map_or("", |m| m.1)), "low") != json!({})));
    let agent = if aside { Some("page") } else { plan.then_some("plan") };
    let done = |v: Value| failure(&v["info"]["error"]).map_or(Ok(()), Err);
    if let Some(m) = re!(r"^/([\w:./-]+)(?:\s+((?s:.*)))?$").captures(msg.trim()).filter(|_| parts.len() == 1) {
        if &m[1] == "compact" { return cl.summarize(&id, model).and_then(done); }
        if complete::commands("opencode", &cwd, &env).iter().any(|c| c.get("custom").is_some_and(truthy) && c.get("name").is_some_and(|n| *n == m[1])) { return cl.command(&id, model, variant, agent, &m[1], m.get(2).map_or("", |a| a.as_str())).and_then(done); }
    }
    let mut names = refs(s, msg);
    if !names.is_empty() {
        let l = list_skills(s);
        let mut seen = HashSet::new();
        names.retain(|n| has(&l, n).is_some() && seen.insert(*n));
        if !names.is_empty() { parts[0]["text"] = format!("{msg}\n\n(Load and follow the skill{} {} with your skill tool.)", if names.len() > 1 { "s" } else { "" }, names.iter().map(|n| format!("\"{n}\"")).collect::<Vec<_>>().join(", ")).into(); }
    }
    cl.prompt(&id, model, variant, agent, &parts)
}
fn end_turn(c: &mut Core, error: Option<String>) {
    if c.waiting == 0 { return; } // ended already
    c.oc.turn_ended = None;
    flush(c);
    if let Some(s) = c.shared() { std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(800)); flush(&mut lock(&s)); }); } // a last word can come after the end
    for (_, p) in std::mem::take(&mut c.oc.tools) { record_tool(c, &p, false, None); }
    c.waiting -= 1;
    if c.waiting == 0 { c.idle(error); } else if let Some(e) = error { c.say("idle", json!({ "error": e })); }
}
pub fn interrupt(c: &mut Core) {
    c.rev += 1;
    c.oc.aborted = true;
    c.cancel_asks();
    if let Some(id) = c.id.clone() { with(c, move |o| o.abort(&id)); }
}
#[test] fn thinks_no_longer_than_asked() {
    assert_eq!(quick("deepseek/deepseek-v4.1-flash", "low")["thinking"]["type"], "disabled");
    assert_eq!(quick("openrouter/deepseek/deepseek-v4.1-flash", "")["reasoning"]["enabled"], false);
    assert_eq!(quick("deepseek/deepseek-v4.1-flash", "high"), json!({}));
    assert_eq!(quick("openai/gpt-5", "low"), json!({}));
    assert!(!stumbled("zai/glm-9", "The network is down") && stumbled("zai/glm-9", "Unknown parameter: thinking") && !stumbled("zai/glm-9", "Unknown parameter: thinking"));
    assert_eq!(quick("zai/glm-9", "low"), json!({}));
}
