//! The HTTP API of `opencode serve`. 2.x replaced 1.x's API and events: its events are translated to 1.x ones, so that
//! a session works with either.
use super::*;
use crate::transcript::text;
use std::collections::HashSet;
use url::form_urlencoded::byte_serialize;

fn list(v: &Value) -> &[Value] { v.as_array().map_or(&[], Vec::as_slice) }
fn enc(s: &str) -> String { byte_serialize(s.as_bytes()).collect::<String>().replace('+', "%20") }
pub const LOST: &str = "connection lost";

/// requestID → its session, and a form's fields: needed to reply.
type Asks = Mutex<HashMap<String, (String, Vec<Value>)>>;
pub struct Client { base: String, auth: String, pub v2: bool, cwd: String, http: ureq::Agent, asks: Asks, agents: Mutex<HashMap<String, String>> }
impl Client {
    pub fn new(base: &str, password: &str, v2: bool, cwd: &str) -> Client {
        // No connection is kept for the next request: one sent on a kept one was left unanswered for minutes by opencode.
        let http = ureq::Agent::config_builder().proxy(None).http_status_as_error(false).max_idle_connections(0).max_idle_connections_per_host(0).build().new_agent();
        Client { base: base.into(), auth: format!("Basic {}", b64(format!("opencode:{password}").as_bytes())), v2, cwd: cwd.into(), http, asks: Default::default(), agents: Default::default() }
    }
    fn url(&self, route: &str, dir: bool) -> String { if dir { format!("{}{route}?{}={}", self.base, if self.v2 { "location%5Bdirectory%5D" } else { "directory" }, enc(&self.cwd)) } else { format!("{}{route}", self.base) } }
    fn open(&self, method: &str, url: &str, body: Option<&Value>, secs: Option<u64>) -> Res<ureq::http::Response<ureq::Body>> {
        let req = ureq::http::Request::builder().method(method).uri(url).header("Authorization", &self.auth);
        let lost = |_| LOST.to_owned();
        let conf = |c: ureq::Agent| c; // one agent, its limits per request
        let http = conf(self.http.clone());
        let limit = secs.map(Duration::from_secs);
        match body {
            Some(b) => { let r = req.header("Content-Type", "application/json").body(b.to_string()).map_err(|e| e.to_string())?; http.run(http.configure_request(r).timeout_global(limit).build()).map_err(lost) }
            None => { let r = req.body(()).map_err(|e| e.to_string())?; http.run(http.configure_request(r).timeout_global(limit).build()).map_err(lost) }
        }
    }
    fn api(&self, method: &str, route: &str, dir: bool, body: Option<Value>, secs: Option<u64>) -> Res<Value> {
        let url = self.url(route, dir);
        let mut r = self.open(method, &url, body.as_ref(), secs)?;
        let mut raw = vec![];
        r.body_mut().as_reader().read_to_end(&mut raw).map_err(|_| LOST.to_owned())?;
        let v: Value = serde_json::from_slice(&raw).unwrap_or_default();
        if r.status().is_success() { return Ok(v); }
        let said = [&v["data"]["message"], &v["message"], &v["error"]["message"], &v["name"]].into_iter().find_map(|m| m.as_str().filter(|m| !m.is_empty()));
        Err(said.map_or_else(|| format!("OpenCode request failed ({})", r.status().as_u16()), Into::into))
    }
    fn at(&self, id: &str, more: &str) -> String { format!("{}/session/{}{more}", if self.v2 { "/api" } else { "" }, enc(id)) }
    fn info(&self, r: Value) -> Res<String> { (if self.v2 { &r["data"]["id"] } else { &r["id"] }).as_str().filter(|i| !i.is_empty()).map(Into::into).ok_or("OpenCode did not open a session".into()) }

    pub fn create(&self) -> Res<String> { self.info(if self.v2 { self.api("POST", "/api/session", false, Some(json!({ "location": { "directory": self.cwd } })), None) } else { self.api("POST", "/session", true, None, None) }?) }
    pub fn get(&self, id: &str) -> Res<String> { self.info(self.api("GET", &self.at(id, ""), !self.v2, None, None)?) }
    pub fn fork(&self, id: &str) -> Res<String> { self.info(self.api("POST", &self.at(id, "/fork"), !self.v2, self.v2.then(|| json!({})), None)?) }
    pub fn remove(&self, id: &str) { let _ = self.api("DELETE", &self.at(id, ""), !self.v2, None, Some(5)); }
    pub fn abort(&self, id: &str) { let _ = self.api("POST", &self.at(id, if self.v2 { "/interrupt" } else { "/abort" }), !self.v2, None, Some(30)); }
    /// In 2.x the model and agent belong to the session, not to a prompt.
    fn select(&self, id: &str, model: Option<(&str, &str)>, variant: Option<&str>, agent: Option<&str>) -> Res<()> {
        if let Some((p, m)) = model { let mut b = json!({ "providerID": p, "id": m }); if let Some(v) = variant { b["variant"] = v.into(); } self.api("POST", &self.at(id, "/model"), false, Some(json!({ "model": b })), None)?; }
        let agent = agent.unwrap_or("build");
        if self.agents.lock().unwrap().get(id).is_none_or(|a| a != agent) {
            self.api("POST", &self.at(id, "/agent"), false, Some(json!({ "agent": agent })), None)?;
            self.agents.lock().unwrap().insert(id.into(), agent.into());
        }
        Ok(())
    }
    /// Answers at once in both versions; the events tell how the turn goes.
    pub fn prompt(&self, id: &str, model: Option<(&str, &str)>, variant: Option<&str>, agent: Option<&str>, parts: &[Value]) -> Res<()> {
        let b = if self.v2 {
            self.select(id, model, variant, agent)?;
            let mut b = json!({ "text": parts.iter().find(|p| p["type"] == "text").map(|p| &p["text"]) });
            let f: Vec<Value> = parts.iter().filter(|p| p["type"] == "file").map(|p| json!({ "uri": p["url"] })).collect();
            if !f.is_empty() { b["files"] = f.into(); }
            b
        } else {
            let mut b = json!({ "parts": parts });
            if let Some((p, m)) = model { b["model"] = json!({ "providerID": p, "modelID": m }); if let Some(v) = variant { b["variant"] = v.into(); } }
            if let Some(a) = agent { b["agent"] = a.into(); }
            b
        };
        self.api("POST", &self.at(id, if self.v2 { "/prompt" } else { "/prompt_async" }), !self.v2, Some(b), None).map(|_| ())
    }
    /// One of OpenCode's own commands, its template filled in by the server.
    pub fn command(&self, id: &str, model: Option<(&str, &str)>, variant: Option<&str>, agent: Option<&str>, name: &str, args: &str) -> Res<Value> {
        if self.v2 { self.select(id, model, variant, agent)?; return self.api("POST", &self.at(id, "/command"), false, Some(json!({ "name": name, "text": args })), None).map(|_| Value::Null); }
        let mut b = json!({ "command": name, "arguments": args });
        if let Some((p, m)) = model { b["model"] = format!("{p}/{m}").into(); if let Some(v) = variant { b["variant"] = v.into(); } }
        if let Some(a) = agent { b["agent"] = a.into(); }
        self.api("POST", &self.at(id, "/command"), true, Some(b), None)
    }
    pub fn summarize(&self, id: &str, model: Option<(&str, &str)>) -> Res<Value> {
        if self.v2 { return self.api("POST", &self.at(id, "/compact"), false, Some(json!({})), None).map(|_| Value::Null); }
        self.api("POST", &self.at(id, "/summarize"), true, model.map(|(p, m)| json!({ "providerID": p, "modelID": m })), None)
    }
    pub fn context_limit(&self, id: &str, model: (&str, &str)) -> f64 {
        // The newer server tells the session's own window; where it says none, the model list has the model's.
        if self.v2 { if let Some(n) = self.api("GET", &format!("/api/experimental/session/{}/context/usage", enc(id)), false, None, Some(30)).ok().and_then(|v| v["data"]["window"]["limit"].as_f64()).filter(|n| *n > 0.0) { return n; } }
        self.providers(30).ok().and_then(|(all, _)| all.iter().find(|p| p["id"] == model.0)?["models"][model.1]["limit"]["context"].as_f64()).unwrap_or(0.0)
    }
    fn asked(&self, id: &str) -> (String, Vec<Value>) { self.asks.lock().unwrap().remove(id).unwrap_or_default() }
    pub fn permission(&self, id: &str, reply: &str, message: Option<&str>) {
        let mut b = json!({ if self.v2 { "decision" } else { "reply" }: reply });
        if let Some(m) = message { b["message"] = m.into(); }
        let route = if self.v2 { self.at(&self.asked(id).0, &format!("/permission/{}/reply", enc(id))) } else { format!("/permission/{}/reply", enc(id)) };
        let _ = self.api("POST", &route, !self.v2, Some(b), Some(30));
    }
    pub fn answer(&self, id: &str, answers: Vec<Vec<String>>) {
        let _ = if self.v2 { let (s, f) = self.asked(id); self.api("POST", &self.at(&s, &format!("/form/{}/reply", enc(id))), false, Some(json!({ "answer": form_answer(&f, &answers) })), Some(30)) } else { self.api("POST", &format!("/question/{}/reply", enc(id)), true, Some(json!({ "answers": answers })), Some(30)) };
    }
    pub fn no_answer(&self, id: &str) {
        let _ = if self.v2 { self.api("DELETE", &self.at(&self.asked(id).0, &format!("/form/{}", enc(id))), false, None, Some(30)) } else { self.api("POST", &format!("/question/{}/reject", enc(id)), true, None, Some(30)) };
    }
    pub fn cancel_job(&self, id: &str) { if self.v2 { let _ = self.api("POST", &format!("/api/experimental/job/{}/cancel", enc(id)), false, Some(json!({})), Some(30)); } }
    pub fn skills(&self) -> Vec<Skill> {
        let r = self.api("GET", if self.v2 { "/api/skill" } else { "/skill" }, true, None, Some(30)).unwrap_or_default();
        list(if self.v2 { &r["data"] } else { &r }).iter().filter_map(|k| {
            let n = k["id"].as_str().filter(|i| !i.is_empty()).or(k["name"].as_str())?;
            let mut m = Map::from_iter([("name".into(), n.into())]);
            if !k["description"].is_null() { m.insert("description".into(), k["description"].clone()); }
            re!(r"^[A-Za-z0-9_:.-]+$").is_match(n).then_some(m)
        }).collect()
    }
    /// Every provider with its models, and the ids of those connected.
    pub fn providers(&self, secs: u64) -> Res<(Vec<Value>, Vec<Value>)> {
        if !self.v2 { let r = self.api("GET", "/provider", true, None, Some(secs))?; return Ok((list(&r["all"]).to_vec(), list(&r["connected"]).to_vec())); }
        // The catalog fills in after the server starts, with no sign of being done: wait until it holds still for a second.
        let end = std::time::Instant::now() + Duration::from_secs(secs);
        let (mut last, mut same, mut got) = (String::new(), 0, (Value::Null, Value::Null));
        for _ in 0..20 {
            if std::time::Instant::now() > end { return Err("OpenCode request timed out".into()); }
            got = (self.api("GET", "/api/provider", true, None, Some(secs))?, self.api("GET", "/api/model", true, None, Some(secs))?);
            let n = list(&got.1["data"]).len();
            let sig = format!("{}|{n}", list(&got.0["data"]).iter().map(|p| text(&p["id"])).collect::<Vec<_>>().join(","));
            same = if n > 0 && sig == last { same + 1 } else { 0 };
            if same >= 2 { break; }
            last = sig;
            std::thread::sleep(Duration::from_millis(500));
        }
        let all = catalog(list(&got.0["data"]), list(&got.1["data"]));
        let ids = all.iter().map(|p| p["id"].clone()).collect();
        Ok((all, ids))
    }
    /// Read the server's events until its connection ends or `f` says so.
    pub fn events(&self, mut f: impl FnMut(Value) -> bool) {
        let Ok(mut r) = self.open("GET", &self.url(if self.v2 { "/api/event" } else { "/event" }, true), None, None) else { return };
        if !r.status().is_success() { return; }
        let mut t = Translator::default();
        let mut b = BufReader::with_capacity(64 << 10, r.body_mut().as_reader());
        let mut line = vec![];
        loop {
            line.clear();
            if !b.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) { return; }
            let Some(e) = line.strip_prefix(b"data:").and_then(|l| serde_json::from_slice::<Value>(l).ok()) else { continue };
            for e in if self.v2 { t.translate(&e, &self.asks) } else { vec![e] } { if !f(e) { return; } }
        }
    }
}
/// Labels back to a form's values, typed per field.
pub fn form_answer(fields: &[Value], answers: &[Vec<String>]) -> Value {
    fields.iter().enumerate().map(|(i, f)| {
        let v: Vec<Value> = answers.get(i).into_iter().flatten().map(|l| list(&f["options"]).iter().find(|o| o["label"] == **l).map(|o| &o["value"]).filter(|v| !v.is_null()).cloned().unwrap_or_else(|| l.clone().into())).collect();
        let first = v.first().cloned();
        (text(&f["key"]), match f["type"].as_str() {
            Some("multiselect") => v.into(),
            Some("boolean") => (first == Some("Yes".into())).into(),
            Some("number" | "integer") => first.and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())).map_or(Value::Null, crate::transcript::num),
            _ => first.unwrap_or("".into()),
        })
    }).collect::<Map<_, _>>().into()
}
/// Models grouped by provider. One the provider list doesn't show yet still gets its models; only those turned off are left out.
pub fn catalog(providers: &[Value], models: &[Value]) -> Vec<Value> {
    let mut all: Vec<Value> = vec![];
    for m in models {
        let p = providers.iter().find(|p| p["id"] == m["providerID"]);
        if m["enabled"] == false || p.is_some_and(|p| p["activation"] == "disabled") { continue; }
        let i = all.iter().position(|a| a["id"] == m["providerID"]).unwrap_or_else(|| { all.push(json!({ "id": m["providerID"], "name": p.map(|p| &p["name"]).filter(|n| truthy(n)).unwrap_or(&m["providerID"]), "models": {} })); all.len() - 1 });
        all[i]["models"][text(&m["id"])] = m.clone();
    }
    all
}

/// 2.x events as 1.x ones.
#[derive(Default)]
pub struct Translator { tools: HashMap<String, Value>, inbox: HashMap<String, HashSet<String>>, models: HashMap<String, String>, shells: HashMap<String, String> }
impl Translator {
    pub fn translate(&mut self, e: &Value, asks: &Mutex<HashMap<String, (String, Vec<Value>)>>) -> Vec<Value> {
        let Some(kind) = e["type"].as_str() else { return vec![] };
        let d = &e["data"];
        let sid = text(&d["sessionID"]);
        let ev = |kind: &str, mut p: Value| { if p["sessionID"].is_null() { p["sessionID"] = d["sessionID"].clone(); } json!({ "type": kind, "properties": p }) };
        let one = |kind: &str, p: Value| vec![ev(kind, p)];
        let idle = || ev("session.idle", json!({}));
        let first = |l: [&Value; 3]| l.into_iter().find(|v| truthy(v)).cloned();
        let content = |c: &Value| list(c).iter().filter(|c| c["type"] == "text").map(|c| text(&c["text"])).collect::<Vec<_>>().join("\n");
        if let "session.text.ended" | "session.reasoning.ended" = kind {
            let k = kind.split('.').nth(1).unwrap();
            return one("message.part.updated", json!({ "part": { "id": format!("{}:{k}:{}", text(&d["assistantMessageID"]), text(&d["ordinal"])), "messageID": d["assistantMessageID"], "sessionID": d["sessionID"], "type": k, "text": d["text"], "time": { "end": 1 } } }));
        }
        if let Some(step) = kind.strip_prefix("session.tool.") {
            let id = text(&d["id"]);
            if step == "input.started" {
                // 2.x calls the task tool "subagent".
                self.tools.insert(id, json!({ "id": d["id"], "sessionID": d["sessionID"], "messageID": d["assistantMessageID"], "type": "tool", "tool": if d["name"] == "subagent" { "task".into() } else { d["name"].clone() }, "state": { "input": {}, "metadata": {} } }));
                return vec![];
            }
            let Some(mut t) = self.tools.get(&id).cloned() else { return vec![] };
            let task = t["tool"] == "task";
            let s = &mut t["state"];
            match step {
                "called" => {
                    (s["status"], s["time"], s["input"]) = ("running".into(), json!({ "start": now_ms() }), d["input"].clone());
                    if task { if !s["input"].is_object() { s["input"] = json!({}); } s["input"]["subagent_type"] = d["input"]["agent"].clone(); }
                }
                "progress" | "success" => {
                    for (k, v) in d["metadata"].as_object().into_iter().flatten() { if k == "sessionID" { if truthy(v) { s["metadata"]["sessionId"] = v.clone(); } } else { s["metadata"][k] = v.clone(); } }
                    if let Some(f) = s["metadata"]["shellID"].as_str().and_then(|i| self.shells.get(i)) { s["metadata"]["file"] = f.clone().into(); }
                    if step == "success" {
                        let out = content(&d["content"]);
                        // A subagent whose call returns while it works on is in the background: running until its job ends.
                        if task && d["metadata"]["status"] == "running" { s["metadata"]["background"] = true.into(); } else { s["status"] = "completed".into(); }
                        s["output"] = if task { re!(r"^<subagent [^>]*>\n?|\n?</subagent>\s*$").replace_all(&out, "").into() } else { out.into() };
                        self.tools.remove(&id);
                    }
                }
                "failed" => { s["status"] = "error".into(); s["error"] = [&d["error"]["message"]].into_iter().find(|m| truthy(m)).cloned().unwrap_or("The tool failed".into()); }
                _ => return vec![],
            }
            if s["status"] == "completed" || s["status"] == "error" { s["time"]["end"] = now_ms().into(); self.tools.remove(&id); }
            if let Some(x) = self.tools.get_mut(&id) { *x = t.clone(); }
            return one("message.part.updated", json!({ "part": t }));
        }
        match kind {
            "session.step.started" => { if truthy(&d["model"]) { self.models.insert(sid, format!("{}/{}", text(&d["model"]["providerID"]), text(&d["model"]["id"]))); } vec![] }
            "session.step.ended" => one("session.usage", json!({ "tokens": d["tokens"], "model": self.models.get(&sid) })),
            "session.usage.updated" => one("session.usage", json!({ "cost": d["cost"] })),
            "session.compaction.started" => one("session.compacting", json!({})),
            "session.compaction.ended" => one("session.compacted", json!({})),
            "session.compaction.failed" => one("session.error", json!({ "error": d["error"] })),
            "permission.asked" => {
                asks.lock().unwrap().insert(text(&d["id"]), (sid, vec![]));
                one(kind, json!({ "id": d["id"], "permission": d["action"], "patterns": d["resources"], "always": d["save"], "metadata": if truthy(&d["metadata"]) { d["metadata"].clone() } else { json!({}) } }))
            }
            "permission.replied" => one(kind, d.clone()),
            "form.created" => {
                let f = &d["form"];
                let fields: Vec<Value> = list(&f["fields"]).iter().filter(|f| truthy(f) && !truthy(&f["hidden"])).cloned().collect();
                let q: Vec<Value> = fields.iter().map(|x| json!({ "question": first([&x["description"], &x["title"], &f["title"]]), "header": text(&x["title"]), "multiple": x["type"] == "multiselect",
                    "options": if x["type"] == "boolean" { json!([{ "label": "Yes" }, { "label": "No" }]) } else if x["options"].is_array() { x["options"].clone() } else { json!([]) } })).collect();
                asks.lock().unwrap().insert(text(&f["id"]), (text(&f["sessionID"]), fields));
                one("question.asked", json!({ "id": f["id"], "sessionID": f["sessionID"], "questions": q }))
            }
            "form.replied" | "form.cancelled" => one("question.replied", json!({ "requestID": d["id"] })),
            "session.step.failed" | "session.execution.failed" => {
                let mut l = if d["error"]["type"] == "aborted" { vec![] } else { one("session.error", json!({ "error": d["error"] })) };
                if kind == "session.execution.failed" { l.push(idle()); }
                l
            }
            // A prompt posted while it works waits in the session's inbox. One the running turn didn't take in runs right
            // after it, so the turn isn't over.
            "session.inbox.enqueued" => {
                self.inbox.entry(sid).or_default().insert(text(&d["inboxID"]));
                // A background job's result is posted as a message that starts a turn.
                let said = d["item"]["payload"]["text"].as_str().filter(|_| d["item"]["type"] == "synthetic").unwrap_or("");
                let Some(m) = re!(r"^<background-result ([^>]*)>\n?((?s:.*?))\n?</background-result>\s*$").captures(said) else { return vec![] };
                let attr = |n: &str| re!(r#"\b(\w+)="([^"]*)""#).captures_iter(&m[1]).find(|a| &a[1] == n).map(|a| a[2].to_owned()).unwrap_or_default();
                one("session.background", json!({ "kind": attr("kind"), "id": Some(attr("sessionID")).filter(|s| !s.is_empty()).unwrap_or_else(|| attr("id")), "state": attr("state"), "command": attr("command"), "description": attr("description"), "text": &m[2] }))
            }
            "shell.created" => { if let (Some(i), Some(f)) = (d["info"]["id"].as_str(), d["info"]["file"].as_str()) { self.shells.insert(i.into(), f.into()); } vec![] }
            "experimental.job.updated" => {
                let j = &d["info"];
                let first = |l: &[&str]| l.iter().map(|k| &j[*k]).find(|v| truthy(v)).cloned().unwrap_or("".into());
                one("session.job", json!({ "sessionID": j["sessionID"], "job": { "kind": j["kind"], "id": first(&["childSessionID", "shellID", "id"]), "status": j["status"], "title": first(&["description", "title", "command"]), "command": first(&["command"]),
                    "startedAt": if truthy(&j["time"]["started"]) { j["time"]["started"].clone() } else { now_ms().into() }, "file": j["shellID"].as_str().and_then(|i| self.shells.get(i)) } }))
            }
            "session.inbox.delivered" | "session.inbox.cancelled" => { if let Some(i) = self.inbox.get_mut(&sid) { i.remove(&text(&d["inboxID"])); } vec![] }
            "session.execution.succeeded" if self.inbox.get(&sid).is_none_or(HashSet::is_empty) => vec![idle()],
            "session.execution.interrupted" if d["reason"] != "superseded" => vec![idle()],
            _ => vec![],
        }
    }
}
