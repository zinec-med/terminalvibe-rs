//! Claude Code headless: `claude -p` with stream-json both ways, its permission prompts answered over stdin.
use super::*;
use crate::transcript::text;
use std::collections::{HashSet, VecDeque};

#[derive(Default)]
pub struct State {
    steers: HashSet<String>, // sent mid-turn, not taken in yet
    held: bool, stopping: bool, access: Value,
    tools: VecDeque<(String, String)>, tasks: Vec<Value>,
}
fn mode(access: &Value) -> &str { match access.as_str() { None | Some("" | "default") => "manual", Some(a) => a } }

pub fn start(s: &Shared, st: Start) -> Res<Value> {
    let mut args: Vec<String> = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--replay-user-messages", "--permission-prompt-tool", "stdio", "--allow-dangerously-skip-permissions"].map(Into::into).into();
    let mut it = st.opts["argv"].as_array().into_iter().flatten().map(text);
    while let Some(a) = it.next() { if a == "--permission-mode" { it.next(); } else { args.push(a); } }
    let access = st.opts["access"].clone();
    args.extend(["--permission-mode".into(), mode(&access).into()]);
    args.extend(st.args.iter().cloned());
    { let mut c = lock(s); c.claude.access = access; c.cwd = st.cwd(); c.env = Arc::new(st.env.clone()); }
    // A failed start is told by the exit event, as it would be a moment later.
    if launch(s, &st.bin, args, &st.cwd(), &st.env, message).is_ok() { let mut i = json!({ "subtype": "initialize" }); if st.opts["options"]["suggest"] == true { i["promptSuggestions"] = true.into(); } control(&mut lock(s), i); }
    Ok(json!({ "ok": true }))
}
fn control(c: &mut Core, r: Value) { c.seq += 1; c.write(&json!({ "type": "control_request", "request_id": format!("tv-{}", c.seq), "request": r })); }
/// Something lives only in this process (a schedule, another MCP server's state, a worktree, "allow for this session"):
/// resuming would not bring it back, so the page never puts this chat's idle agent to sleep.
fn hold(c: &mut Core) { if !c.claude.held { c.claude.held = true; c.say("hold", Value::Null); } }
fn blocks(m: &Value) -> &[Value] { m["message"]["content"].as_array().map_or(&[], Vec::as_slice) }

pub fn message(c: &mut Core, m: &Value) {
    let (kind, sub) = (m["type"].as_str().unwrap_or(""), m["subtype"].as_str().unwrap_or(""));
    match kind {
        "assistant" => {
            for b in blocks(m).iter().filter(|b| b["type"] == "tool_use" && truthy(&b["id"])) {
                let n = text(&b["name"]);
                // Which tool starts a background task: a subagent's can be opened, a command's can't.
                if ["Cron", "ScheduleWakeup", "Monitor", "EnterWorktree"].iter().any(|p| n.starts_with(p)) || (n.starts_with("mcp__") && !n.starts_with("mcp__terminalvibe__")) { hold(c); }
                c.claude.tools.push_back((text(&b["id"]), n));
                if c.claude.tools.len() > 512 { c.claude.tools.pop_front(); }
            }
            c.work();
        }
        "system" if sub == "init" => if let Some(id) = m["session_id"].as_str().filter(|i| !i.is_empty() && c.id.as_deref() != Some(i)) { c.opened(id); },
        "system" if sub == "status" => {
            if m["status"] == "requesting" || m["status"] == "compacting" { c.work(); }
            c.compact(m["status"] == "compacting");
        }
        // Claude echoes each message once it takes it in. A steer too late for the running turn becomes a turn of its
        // own after this one, so the session stays busy until every steer is taken.
        "user" if truthy(&m["isReplay"]) => { c.claude.steers.remove(m["uuid"].as_str().unwrap_or("")); }
        "result" => {
            let failed = truthy(&m["is_error"]);
            if failed { c.claude.steers.clear(); }
            // A turn the user stopped ends with an error result: that is the stop, not a failure to report.
            let stopped = std::mem::take(&mut c.claude.stopping);
            if c.claude.steers.is_empty() {
                let list = m["errors"].as_array().map(|e| e.iter().map(text).collect::<Vec<_>>().join("\n")).unwrap_or_default();
                c.idle((failed && !stopped).then(|| [text(&m["result"]), list, text(&m["subtype"])].into_iter().find(|t| !t.is_empty()).unwrap_or_default()));
            }
        }
        // What the person may want to say next, a moment after the turn.
        "prompt_suggestion" => { let t = text(&m["suggestion"]); if !t.trim().is_empty() { c.say("idea", json!({ "text": t.trim() })); } return; }
        "control_request" => return on_control(c, m),
        _ => {}
    }
    track_tasks(c, m, kind, sub);
}
/// Background tasks Claude started: the chat shows them until they end, when Claude itself starts a new turn.
fn track_tasks(c: &mut Core, m: &Value, kind: &str, sub: &str) {
    let t = &mut c.claude.tasks;
    let before = t.len();
    let changed = match (kind, sub) {
        ("system", "task_started") if m["is_backgrounded"] != false && truthy(&m["task_id"]) => {
            let tool = c.claude.tools.iter().find(|x| m["tool_use_id"] == *x.0).map(|x| &*x.1).filter(|n| !n.is_empty());
            let new = json!({ "id": m["task_id"], "description": if truthy(&m["description"]) { text(&m["description"]) } else { "Background task".into() }, "startedAt": now_ms(), "toolUseId": if truthy(&m["tool_use_id"]) { m["tool_use_id"].clone() } else { Value::Null }, "output": null,
                "kind": match tool { Some("Agent" | "Task") => Some("subagent"), Some(_) => Some("shell"), None => None }, "sessionId": c.id });
            match t.iter_mut().find(|x| x["id"] == m["task_id"]) { Some(x) => *x = new, None => t.push(new) }
            true
        }
        ("user", _) if !t.is_empty() => {
            // The output file is named only in the tool's result.
            let mut any = false;
            for b in blocks(m).iter().filter(|b| b["type"] == "tool_result") {
                let Some(t) = t.iter_mut().find(|t| t["toolUseId"] == b["tool_use_id"]) else { continue };
                let said = match &b["content"] { Value::Array(a) => a.iter().map(|x| text(&x["text"])).collect(), v => v.as_str().unwrap_or("").to_owned() };
                if let Some(f) = re!(r"(?m)Output is being written to: (.+?)(?:\.\s|\s*$)").captures(&said) { t["output"] = f[1].into(); any = true; }
            }
            any
        }
        ("system", "task_notification") => { t.retain(|x| x["id"] != m["task_id"]); t.len() != before }
        ("system", "task_updated") if truthy(&m["patch"]["status"]) && m["patch"]["status"] != "running" => { t.retain(|x| x["id"] != m["task_id"]); t.len() != before }
        ("system", "background_tasks_changed") => { let live: Vec<&Value> = m["tasks"].as_array().into_iter().flatten().map(|x| &x["task_id"]).collect(); t.retain(|x| live.contains(&&x["id"])); t.len() != before }
        _ => false,
    };
    if changed { c.say("tasks", json!({ "tasks": c.claude.tasks })); }
}
pub fn stop_task(c: &mut Core, id: &str) { if c.claude.tasks.iter().any(|t| t["id"] == id) { control(c, json!({ "subtype": "stop_task", "task_id": id })); } }

fn on_control(c: &mut Core, m: &Value) {
    let id = m["request_id"].clone();
    let r = m["request"].clone();
    if r["subtype"] != "can_use_tool" { return c.write(&json!({ "type": "control_response", "response": { "subtype": "error", "request_id": id, "error": format!("Unsupported request: {}", text(&r["subtype"])) } })); }
    if r["tool_name"] == "AskUserQuestion" { return questions(c, id, Arc::new(r), 0, Map::new()); }
    let ask = asks::claude_permission(&r);
    let (own, rid) = (ask.clone(), id.clone());
    c.ask(&ask, move |c, a| {
        let label = asks::label(&own, a);
        let no = |or: &str| json!({ "behavior": "deny", "message": a["text"].as_str().filter(|t| !t.is_empty()).unwrap_or(or) });
        let yes = json!({ "behavior": "allow", "updatedInput": r["input"] });
        if r["tool_name"] == "ExitPlanMode" {
            if label != "Yes, start" { return reply(c, &rid, no("The user wants to keep planning. Refine the plan.")); }
            reply(c, &rid, yes);
            // Out of plan mode: back to asking first, as Claude Code does after a plan is approved.
            set_access(c, &"default".into());
            return c.say("mode", json!({ "mode": "default" }));
        }
        match &*label {
            "Yes" => reply(c, &rid, yes),
            "Yes, and don't ask again" => { hold(c); let mut y = yes; y["updatedPermissions"] = r["permission_suggestions"].clone(); reply(c, &rid, y) }
            _ => reply(c, &rid, no("The user denied this.")),
        }
    }).cancel = Some(Box::new(move |c| stopped(c, &id)));
}
fn reply(c: &Core, id: &Value, r: Value) { c.write(&json!({ "type": "control_response", "response": { "subtype": "success", "request_id": id, "response": r } })); }
/// Stop was pressed while this request was open: refuse it, so that Claude Code stops waiting on it.
fn stopped(c: &mut Core, id: &Value) { reply(c, id, json!({ "behavior": "deny", "message": "The user stopped this turn.", "interrupt": true })); }
/// AskUserQuestion: one question after the other, then all the answers.
fn questions(c: &mut Core, id: Value, r: Arc<Value>, i: usize, mut answers: Map<String, Value>) {
    let Some(q) = r["input"]["questions"].get(i) else {
        let mut input = r["input"].as_object().cloned().unwrap_or_default();
        input.entry("questions").or_insert(json!([]));
        input.insert("answers".into(), answers.into());
        return reply(c, &id, json!({ "behavior": "allow", "updatedInput": input }));
    };
    let ask = asks::question(q);
    let (own, name, multi, rid, req) = (ask.clone(), text(&q["question"]), truthy(&q["multiSelect"]), id.clone(), r.clone());
    c.ask(&ask, move |c, a| { answers.insert(name, asks::picked(&own, a, multi).join(", ").into()); questions(c, rid, req, i + 1, answers); }).cancel = Some(Box::new(move |c| stopped(c, &id)));
}

pub fn send(c: &mut Core, mut text: String, images: &Value) {
    let refs: Vec<String> = if text.trim_start().starts_with('/') { vec![] } else { skill_refs(&text).into_iter().map(Into::into).collect() };
    if !refs.is_empty() {
        let refs: Vec<&str> = refs.iter().map(String::as_str).collect();
        let out = as_command(&text, &refs, &complete::claude_skills(&c.cwd, &c.env));
        // Skills only in .agents/skills aren't Claude's own commands: it gets the path of their file.
        let shared: Vec<Skill> = complete::agent_skills(&c.cwd).into_iter().filter(|s| skill_path(s).is_some_and(|p| !p.contains("/.claude/"))).collect();
        let own: Vec<&str> = refs.into_iter().filter(|r| has(&shared, r).is_some()).collect();
        text = with_paths(out, &own, &shared);
    }
    let content = match images.as_array().filter(|i| !i.is_empty()) {
        None => json!(text),
        Some(i) => std::iter::once(json!({ "type": "text", "text": text })).chain(i.iter().map(|i| json!({ "type": "image", "source": { "type": "base64", "media_type": i["mediaType"], "data": i["data"] } }))).collect(),
    };
    let uuid = uuid();
    if c.busy { c.claude.steers.insert(uuid.clone()); }
    c.work();
    c.write(&json!({ "type": "user", "message": { "role": "user", "content": content }, "uuid": uuid, "parent_tool_use_id": null, "session_id": c.id.as_deref().unwrap_or("") }));
}
pub fn interrupt(c: &mut Core) {
    c.cancel_asks();
    c.claude.steers.clear();
    if c.busy { c.claude.stopping = true; }
    control(c, json!({ "subtype": "interrupt" }));
}
pub fn set_access(c: &mut Core, access: &Value) {
    if c.claude.access == *access { return; }
    c.claude.access = access.clone();
    control(c, json!({ "subtype": "set_permission_mode", "mode": mode(access) }));
    if let Some(f) = &c.access_file { tools::write_access(f, &c.harness, access); } // no call of the page follows an approved plan
}
