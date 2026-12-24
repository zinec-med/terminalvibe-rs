//! Questions with choices, as the chat's answer tray shows them, and what each agent wants back.
use crate::transcript::{short, text, truthy};
use serde_json::{json, Value};

pub const INPUT: &str = "Type something";
const AGAIN: &str = "Yes, and don't ask again";
fn list(v: &Value) -> &[Value] { v.as_array().map_or(&[], Vec::as_slice) }
fn or<'a>(a: &'a Value, b: &'a Value) -> &'a Value { if truthy(a) { a } else { b } }
fn yes_no(l: &[&str]) -> Value { l.iter().map(|x| json!({ "label": x })).collect() }

/// A tool's input in a line or none.
fn summary(i: &Value) -> Vec<Value> {
    if truthy(&i["command"]) { return vec![short(&text(&i["command"]), 400).into()]; }
    if let Some(v) = ["file_path", "notebook_path", "path", "url", "pattern"].iter().map(|k| &i[*k]).find(|v| truthy(v)) { return vec![v.clone()]; }
    if i.is_null() || i.as_object().is_some_and(|o| o.is_empty()) { return vec![]; }
    vec![short(&i.to_string(), 300).into()]
}
/// Claude Code's AskUserQuestion, and any other tool's question in that shape.
pub fn question(q: &Value) -> Value {
    let multi = truthy(&q["multiSelect"]);
    let mut o: Vec<Value> = list(&q["options"]).iter().map(|o| json!({ "label": text(&o["label"]), "desc": if truthy(&o["description"]) { o["description"].clone() } else { "".into() } })).collect();
    o.push(json!({ "label": INPUT, "desc": "", "input": true }));
    if multi { o.push(json!({ "label": "Submit", "submit": true })); }
    let own = truthy(&q["question"]);
    let title = or(&q["question"], &q["header"]);
    json!({ "question": if truthy(title) { title.clone() } else { "Claude has a question".into() }, "header": if own && truthy(&q["header"]) { q["header"].clone() } else { "".into() }, "detail": [], "multi": multi, "options": o })
}
/// What was picked, as text: the typed answer, the ticked labels, or the one label.
pub fn picked(ask: &Value, a: &Value, multi: bool) -> Vec<String> {
    let label = |i: &Value| ask["options"].get(i.as_u64()? as usize)?["label"].as_str().filter(|l| !l.is_empty()).map(str::to_owned);
    if !a["text"].is_null() { return vec![text(&a["text"])]; }
    if multi { return list(&a["indices"]).iter().filter_map(label).collect(); }
    vec![label(&a["index"]).unwrap_or_default()]
}
pub fn label(ask: &Value, a: &Value) -> String { a["index"].as_u64().and_then(|i| ask["options"].get(i as usize)?["label"].as_str()).unwrap_or("").into() }

pub struct Question { pub question: String, pub header: String, pub multi: bool, pub options: Vec<(String, String)> }
pub fn is_question_tool(n: &str) -> bool { ["ask_question", "ask_user_question", "AskUserQuestion"].iter().any(|x| x.eq_ignore_ascii_case(n)) }
/// The questions of a tool that ends the turn to ask them (Antigravity, ZCode).
pub fn tool_questions(i: &Value) -> Option<Vec<Question>> {
    let parsed = i.as_str().and_then(|s| serde_json::from_str(s).ok());
    let i = parsed.as_ref().unwrap_or(i);
    let one = [i.clone()];
    let raw = match &i["questions"] { Value::Array(a) => a, _ if truthy(&i["question"]) => &one[..], _ => return None };
    let trim = |v: &Value| text(v).trim().to_owned();
    let first = |o: &Value, ks: &[&str]| ks.iter().map(|k| &o[*k]).find(|v| !v.is_null()).map(text).unwrap_or_default();
    let q: Vec<Question> = raw.iter().filter(|q| q.is_object()).filter_map(|q| {
        let options: Vec<(String, String)> = list(&q["options"]).iter().filter_map(|o| match o { Value::String(s) => Some((s.trim().to_owned(), String::new())), Value::Object(_) => Some((first(o, &["label", "name", "value"]).trim().into(), first(o, &["description", "desc"]))), _ => None }).filter(|o| !o.0.is_empty()).collect();
        let multi = ["is_multi_select", "multiSelect", "multiple"].iter().map(|k| &q[*k]).find(|v| !v.is_null()).is_some_and(truthy);
        let q = Question { question: trim(or(&q["question"], &q["prompt"])), header: trim(&q["header"]), multi, options };
        (!q.question.is_empty() || !q.header.is_empty() || !q.options.is_empty()).then_some(q)
    }).collect();
    (!q.is_empty()).then_some(q)
}
pub fn tool_question(q: &Question, i: usize, total: usize, fallback: &str) -> Value {
    let header = if !q.header.is_empty() { q.header.clone() } else if total > 1 { format!("Question {} of {total}", i + 1) } else { String::new() };
    let title = [&*q.question, &*q.header, fallback].into_iter().find(|s| !s.is_empty()).unwrap_or("");
    question(&json!({ "question": title, "header": header, "multiSelect": q.multi, "options": q.options.iter().map(|o| json!({ "label": o.0, "description": o.1 })).collect::<Vec<_>>() }))
}
pub fn answers(q: &[Question], a: &[String]) -> String {
    let at = |i: usize| a.get(i).map_or("", String::as_str);
    if q.len() <= 1 { return at(0).trim().into(); }
    q.iter().enumerate().map(|(i, q)| format!("{}. {}: {}", i + 1, [q.question.clone(), q.header.clone(), format!("Question {}", i + 1)].into_iter().find(|s| !s.is_empty()).unwrap(), at(i))).collect::<Vec<_>>().join("\n").trim().into()
}
/// Claude Code wants to use a tool.
pub fn claude_permission(r: &Value) -> Value {
    if r["tool_name"] == "ExitPlanMode" {
        let plan: Vec<String> = text(&r["input"]["plan"]).split('\n').filter(|l| !l.is_empty()).take(6).map(|l| short(l, 200)).collect();
        return json!({ "question": "Start with this plan?", "detail": plan, "options": yes_no(&["Yes, start", "No, keep planning"]) });
    }
    let name = text(or(&r["display_name"], &r["tool_name"]));
    let mut d: Vec<Value> = vec![];
    if truthy(&r["description"]) && r["description"] != *name { d.push(short(&text(&r["description"]), 200).into()); }
    d.extend(summary(&r["input"]));
    if truthy(&r["decision_reason"]) { d.push(short(&text(&r["decision_reason"]), 300).into()); }
    let o: &[&str] = if list(&r["permission_suggestions"]).is_empty() { &["Yes", "No"] } else { &["Yes", AGAIN, "No"] };
    json!({ "question": format!("Allow {name}?"), "detail": d, "options": yes_no(o) })
}
fn codex_word(d: &str) -> &str { match d { "accept" => "Yes", "acceptForSession" => "Yes, for this session", "decline" => "No", "cancel" => "No, and stop", d => d } }
/// Codex asks for an approval: the question, and its reply to each choice (the last one when nothing was picked).
pub fn codex(method: &str, p: &Value) -> Option<(Value, Vec<Value>, Value)> {
    let title = |v: &Value, or: &str| short(&if truthy(v) { text(v) } else { or.into() }, 300);
    let decisions = |l: &[Value]| -> (Value, Vec<Value>) {
        let l: Vec<(String, Value)> = l.iter().filter_map(|d| match d { Value::String(s) => Some((codex_word(s).into(), d.clone())), d if truthy(&d["acceptWithExecpolicyAmendment"]) => Some(("Yes, and don't ask again for this command".into(), d.clone())), _ => None }).collect();
        (l.iter().map(|x| json!({ "label": x.0 })).collect(), l.into_iter().map(|x| json!({ "decision": x.1 })).collect())
    };
    let all = ["accept", "acceptForSession", "decline", "cancel"].map(Value::from);
    let no = json!({ "decision": "decline" });
    Some(match method {
        "item/commandExecution/requestApproval" => {
            let own = list(&p["availableDecisions"]);
            let (o, r) = decisions(if own.is_empty() { &all } else { own });
            let d: Vec<String> = [short(&if truthy(&p["command"]) { text(&p["command"]) } else { String::new() }, 400), text(&p["cwd"])].into_iter().filter(|s| !s.is_empty()).collect();
            (json!({ "question": title(&p["reason"], "Run this command?"), "detail": d, "options": o }), r, no)
        }
        "item/fileChange/requestApproval" => { let (o, r) = decisions(&all); (json!({ "question": title(&p["reason"], "Allow these file changes?"), "detail": if truthy(&p["grantRoot"]) { vec![&p["grantRoot"]] } else { vec![] }, "options": o }), r, no) }
        "item/permissions/requestApproval" => {
            let want = if truthy(&p["permissions"]) { p["permissions"].clone() } else { json!({}) };
            let no = json!({ "permissions": {}, "scope": "turn" });
            (json!({ "question": title(&p["reason"], "Grant Codex extra permissions?"), "detail": [short(&want.to_string(), 300)], "options": yes_no(&["Yes, for this turn", "No"]) }), vec![json!({ "permissions": want, "scope": "turn" })], no)
        }
        "mcpServer/elicitation/request" => (json!({ "question": title(or(&p["message"], &p["request"]["message"]), "An MCP server asks for confirmation"), "detail": [], "options": yes_no(&["Accept", "Decline"]) }), vec![json!({ "action": "accept", "content": {} })], json!({ "action": "decline" })),
        _ => return None,
    })
}
/// An ACP permission request: its own choices, in order.
pub fn acp_permission(p: &Value) -> Value {
    let t = &p["toolCall"];
    let what = match t["kind"].as_str() { Some("execute") => "this command".into(), Some("edit") => "this edit".into(), Some("delete") => "this deletion".into(), _ if truthy(&t["name"]) => text(&t["name"]), _ => "this action".to_owned() };
    let mut d: Vec<String> = vec![];
    for x in std::iter::once(&t["title"]).chain(list(&t["locations"]).iter().map(|l| &l["path"])).filter(|x| truthy(x)) { let x = short(&text(x), 300); if !d.contains(&x) { d.push(x); } }
    json!({ "question": format!("Allow {what}?"), "detail": d, "options": list(&p["options"]).iter().map(|o| json!({ "label": text(or(&o["name"], &o["optionId"])) })).collect::<Vec<_>>() })
}
/// Allowed without asking: everything under Full access, and always a tool that only updates the agent's own plan.
/// "Once" where offered, so that no lasting rule lands in the user's settings.
pub fn acp_auto(p: &Value, full: bool) -> Option<Value> {
    if !full && text(&p["toolCall"]["name"]).trim() != "update_steps" { return None; }
    let o = list(&p["options"]);
    let is = |o: &Value, k: &str| o[k].as_str().is_some_and(|s| s.eq_ignore_ascii_case("allow"));
    let a = o.iter().find(|o| o["kind"] == "allow_once").or_else(|| o.iter().find(|o| o["kind"].as_str().is_some_and(|k| k.to_lowercase().starts_with("allow")))).or_else(|| o.iter().find(|o| is(o, "optionId") || is(o, "name")))?;
    Some(json!({ "outcome": { "outcome": "selected", "optionId": a["optionId"] } }))
}
/// OpenCode's permission request, and the reply each choice sends.
pub fn opencode_permission(p: &Value) -> (Value, Vec<&'static str>) {
    let mut d: Vec<String> = vec![];
    for x in list(&p["patterns"]).iter().map(text).chain(p["metadata"]["description"].as_str().map(|s| short(s, 300))) { if !d.contains(&x) { d.push(x); } }
    d.truncate(4);
    let (o, r): (&[&str], _) = if list(&p["always"]).is_empty() { (&["Yes", "No"], vec!["once", "reject"]) } else { (&["Yes", AGAIN, "No"], vec!["once", "always", "reject"]) };
    (json!({ "question": format!("Allow {}?", if truthy(&p["permission"]) { text(&p["permission"]) } else { "this action".into() }), "detail": d, "options": yes_no(o) }), r)
}
/// The chat's permission pick answers for the user, and only ever "once".
pub fn opencode_auto(access: &str, permission: &str) -> Option<&'static str> {
    match access {
        "auto" | "full" => Some("once"),
        "plan" => Some("reject"),
        "accept-edits" if ["edit", "write", "patch", "multiedit", "apply_patch", "applypatch"].iter().any(|p| p.eq_ignore_ascii_case(permission)) => Some("once"),
        _ => None,
    }
}
