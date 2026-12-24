//! The agents a chat can run: their models, thinking levels, permission modes, and what a chat has picked.
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use tv_core::store;

#[derive(Clone, PartialEq, Debug)] pub struct Model { pub id: String, pub name: String, pub efforts: Vec<String>, pub effort: String, pub fast: Option<String> }
#[derive(Clone, PartialEq, Debug)] pub struct Pick { pub harness: String, pub model: String, pub effort: String, pub access: String, pub fast: bool, pub ultra: bool }
/// id, name, program, the colour of its logo.
pub const AGENTS: [(&str, &str, &str, u32); 11] = [("claude", "Claude Code", "claude", 0xd97757), ("codex", "Codex", "codex", 0), ("gemini", "Gemini CLI", "gemini", 0x8e75b2), ("antigravity", "Antigravity CLI", "agy", 0), ("opencode", "OpenCode", "opencode", 0), ("cursor-agent", "Cursor Agent", "cursor-agent", 0),
    ("copilot", "Copilot CLI", "copilot", 0), ("amp", "Amp", "amp", 0), ("qwen", "Qwen Code", "qwen", 0x6950ef), ("aider", "Aider", "aider", 0), ("zcode", "ZCode", "zcode", 0)];
pub type Access = (&'static str, &'static str, &'static str);
/// What is known of the agents here. `found`: the programs that are installed; None: not looked yet.
#[derive(Default, Clone)] pub struct Agents { pub found: Option<HashMap<String, Option<String>>>, pub threads_dir: String, pub acp: Vec<(String, String)>, pub lists: HashMap<String, Vec<Model>>, pub asked: bool, pub looks: Option<std::time::Instant>, pub loading: HashSet<String>, pub failed: HashMap<String, String>, pub asked_at: HashMap<String, std::time::Instant> }

fn read(v: &Value) -> Vec<Model> {
    v.as_array().into_iter().flatten().filter_map(|m| { let id = m["id"].as_str()?; let efforts: Vec<String> = m["efforts"].as_array().into_iter().flatten().filter_map(|e| Some(e.as_str()?.to_owned())).collect();
        Some(Model { id: id.into(), name: m["name"].as_str().unwrap_or(id).into(), effort: m["defaultEffort"].as_str().unwrap_or("default").into(), efforts: if efforts.is_empty() { vec!["default".into()] } else { efforts }, fast: m["fastTier"].as_str().map(Into::into) }) }).collect()
}
fn claude() -> Vec<Model> {
    let l = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>(); let all = ["low", "medium", "high", "xhigh", "max"];
    let mut out: Vec<Model> = [("opus", "Claude Opus 5.6"), ("sonnet", "Claude Sonnet 5.6"), ("haiku", "Claude Haiku 5.5"), ("fable", "Claude Fable 5.2")].map(|(id, n)| Model { id: id.into(), name: n.into(), efforts: l(&all), effort: "medium".into(), fast: None }).into();
    for (id, n, e) in [("opus-5-5", "Opus 5.5", &all[..]), ("opus-5", "Opus 5", &all), ("opus-4-8", "Opus 4.8", &all), ("opus-4-7", "Opus 4.7", &all), ("opus-4-6", "Opus 4.6", &["low", "medium", "high", "max"]), ("sonnet-5-5", "Sonnet 5.5", &all), ("sonnet-5", "Sonnet 5", &all), ("haiku-4-5", "Haiku 4.5", &[]), ("fable-5-1", "Fable 5.1", &all), ("fable-5", "Fable 5", &all)] {
        let mut efforts = l(&["default"]); efforts.extend(l(e)); out.push(Model { id: format!("claude-{id}"), name: format!("Claude {n}"), efforts, effort: "default".into(), fast: None });
    }
    out
}
pub fn effort_name(e: &str) -> String { match e { "default" => "Default".into(), "low" => "Low".into(), "medium" => "Medium".into(), "high" => "High".into(), "xhigh" => "Extra High".into(), "max" => "Max".into(), "ultra" => "Ultra".into(), e => e.split(['-', '_', ' ']).filter(|w| !w.is_empty()).map(|w| { let mut c = w.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str()) }).collect::<Vec<_>>().join(" ") } }
/// A model's name without the names of the services it came through.
pub fn clean(raw: &str, short: bool) -> String {
    let s = raw.trim().rsplit('/').next().unwrap_or(raw).trim();
    let s = if short { s.split_once(": ").filter(|p| (2..=24).contains(&p.0.len()) && p.0.chars().all(|c| c.is_ascii_alphanumeric() || "._ -".contains(c))).map_or(s, |p| p.1.trim()) } else { s };
    if s.is_empty() { raw.into() } else { s.into() }
}
impl Agents {
    /// What starting one needs, on another thread.
    pub fn light(&self) -> Agents { self.clone() }
    pub fn name<'a>(&'a self, id: &'a str) -> &'a str { AGENTS.iter().find(|a| a.0 == id).map(|a| a.1).or(self.acp.iter().find(|a| a.0 == id).map(|a| a.1.as_str())).unwrap_or(id) }
    /// Whose error "Name: …" is.
    pub fn whose(&self, m: &str) -> Option<(&str, &str)> { AGENTS.iter().map(|a| (a.0, a.1)).chain(self.acp.iter().map(|a| (a.0.as_str(), a.1.as_str()))).find(|a| m.strip_prefix(a.1).is_some_and(|r| r.starts_with(": "))) }
    pub fn bin<'a>(&self, id: &'a str) -> &'a str { AGENTS.iter().find(|a| a.0 == id).map_or(id, |a| a.2) }
    pub fn ink(&self, id: &str, fg: u32) -> u32 { AGENTS.iter().find(|a| a.0 == id).map(|a| a.3).filter(|c| *c > 0).unwrap_or(fg) }
    pub fn is_acp(&self, id: &str) -> bool { self.acp.iter().any(|a| a.0 == id) }
    pub fn known(&self, id: &str) -> bool { AGENTS.iter().any(|a| a.0 == id) || self.is_acp(id) }
    /// Speaks a protocol of its own; the others run in the tab's terminal.
    pub fn structured(&self, id: &str) -> bool { matches!(id, "claude" | "codex" | "antigravity" | "opencode" | "zcode") || self.is_acp(id) }
    /// Takes another model or level with every message, without starting again.
    pub fn per_turn(&self, id: &str, from: &str, to: &str) -> bool { matches!(id, "codex" | "opencode") || (id == "antigravity" || self.is_acp(id)) && (from == "full") == (to == "full") }
    /// The agents to offer: those installed, once that is known.
    pub fn offered(&self) -> Vec<String> { AGENTS.iter().filter(|a| a.0 != "gemini").map(|a| a.0.to_owned()).chain(self.acp.iter().map(|a| a.0.clone())).filter(|id| self.found.as_ref().is_none_or(|f| f.get(self.bin(id)).is_some_and(Option::is_some))).collect() }
    pub fn models(&self, id: &str) -> Vec<Model> {
        let one = |id: &str, name: String| Model { id: id.into(), name, efforts: vec!["default".into()], effort: "default".into(), fast: None };
        let list = |k: &str| self.lists.get(k).cloned().unwrap_or_default();
        let l = match id { "claude" => claude(), "opencode" => { let mut l = vec![one("default", "OpenCode default".into())]; l.extend(list(id)); l } "zcode" => { let mut l = vec![one("default", "ZCode default".into())]; l.extend(list(id)); l } _ => list(id) };
        if l.is_empty() { vec![one("default", self.name(id).into())] } else { l }
    }
    pub fn access(&self, id: &str) -> &'static [Access] {
        const ASK: Access = ("default", "Ask first", "shield");
        match id {
            "claude" => &[ASK, ("auto", "Auto", "magic-wand"), ("acceptEdits", "Accept edits", "pencil-simple"), ("plan", "Plan only", "list-checks"), ("bypassPermissions", "Full access", "shield-slash")],
            "codex" => &[ASK, ("read-only", "Read only", "eye"), ("workspace-write", "Workspace write", "pencil-simple"), ("full", "Full access", "shield-slash")],
            "antigravity" | "opencode" => &[ASK, ("auto", "Auto", "magic-wand"), ("accept-edits", "Accept edits", "pencil-simple"), ("plan", "Plan only", "list-checks"), ("full", "Full access", "shield-slash")],
            "zcode" => &[("build", "Default", "shield"), ("plan", "Plan only", "list-checks"), ("yolo", "Full access", "shield-slash")],
            id if self.is_acp(id) => &[ASK, ("full", "Full access", "shield-slash")], _ => &[("default", "Default", "shield")],
        }
    }
    /// Lists the page and this window saved: shown at once, before the agents are asked.
    pub fn saved(&mut self) {
        let get = |k: &str| store::get(k).and_then(|s| serde_json::from_str::<Value>(&s).ok()).unwrap_or(Value::Null);
        let mut put = |id: &str, l: Vec<Model>| if !l.is_empty() { self.lists.insert(id.into(), l); };
        put("antigravity", read(&get("tv-agy-models")));
        if let Some(l) = get("tv-opencode-models-v2").as_object().and_then(|o| o.values().next_back()) { put("opencode", read(l)); }
        for (id, _) in &self.acp.clone() { let l = read(&get(&format!("tv-acp-models-{id}"))); if !l.is_empty() { self.lists.insert(id.clone(), l); } }
    }
    /// The levels an agent told of one of its models.
    pub fn levels(&mut self, h: &str, m: &str, v: &Value) {
        let e: Vec<String> = v["efforts"].as_array().into_iter().flatten().filter_map(|e| Some(e.as_str()?.to_owned())).collect(); if e.is_empty() { return; } let Some(l) = self.lists.get_mut(h) else { return }; let Some(x) = l.iter_mut().find(|x| x.id == m) else { return };
        x.efforts = e; if let Some(d) = v["defaultEffort"].as_str() { x.effort = d.into(); }
        store::set_json(&format!("tv-acp-models-{h}"), &Value::Array(l.iter().map(|m| json!({ "id": m.id, "name": m.name, "efforts": m.efforts, "defaultEffort": m.effort })).collect()));
    }
    pub fn learned(&mut self, id: &str, v: &Value, cwd: &str) {
        let l = read(v); if l.is_empty() { return; } self.lists.insert(id.into(), l);
        match id { "codex" | "zcode" => {} "antigravity" => store::set_json("tv-agy-models", v), "opencode" => { let mut all = store::get("tv-opencode-models-v2").and_then(|s| serde_json::from_str::<Value>(&s).ok()).filter(Value::is_object).unwrap_or(json!({})); let o = all.as_object_mut().unwrap(); o.shift_remove(cwd); o.insert(cwd.into(), v.clone()); while o.len() > 5 { let k = o.keys().next().unwrap().clone(); o.shift_remove(&k); } store::set_json("tv-opencode-models-v2", &all); } id => store::set_json(&format!("tv-acp-models-{id}"), v) }
    }
    /// What a chat runs with. Its own picks, or its last agent's, or the last picks made anywhere: with full access.
    pub fn pick(&self, chat: &Value) -> Pick {
        let last = chat["segments"].as_array().into_iter().flatten().rev().find(|s| s["used"] == true);
        let own = if chat["opts"].is_object() { chat["opts"].clone() } else if let Some(s) = last { json!({ "harness": s["harness"], "model": s["model"], "effort": s["effort"] }) }
            else { let mut o = store::get("tv-chat-opts").and_then(|s| serde_json::from_str::<Value>(&s).ok()).filter(|o| o.is_object() && o["harness"] != "gemini").unwrap_or(json!({})); o["access"] = Value::Null; o };
        self.fix(Pick { harness: own["harness"].as_str().unwrap_or("claude").into(), model: own["model"].as_str().unwrap_or("default").into(), effort: own["effort"].as_str().unwrap_or("default").into(), access: own["access"].as_str().unwrap_or("").into(), fast: own["fast"] == true, ultra: own["ultra"] == true })
    }
    /// Only what this agent and model have.
    pub fn fix(&self, mut o: Pick) -> Pick {
        if !self.known(&o.harness) { o.harness = "claude".into(); }
        let l = self.models(&o.harness);
        if !l.iter().any(|m| m.id == o.model) && !(o.harness == "opencode" && o.model.contains('/')) { o.model = l[0].id.clone(); }
        let m = l.iter().find(|m| m.id == o.model).unwrap_or(&l[0]);
        if o.effort != "default" && !m.efforts.contains(&o.effort) { o.effort = if m.efforts.contains(&m.effort) { m.effort.clone() } else { "default".into() }; }
        let a = self.access(&o.harness); if !a.iter().any(|a| a.0 == o.access) { o.access = a.iter().find(|a| a.1 == "Full access").map_or("default", |a| a.0).into(); }
        let (fast, ultra) = self.can(&o); o.fast &= fast; o.ultra &= ultra; o
    }
    /// Fast mode, Ultracode.
    pub fn can(&self, o: &Pick) -> (bool, bool) { (o.harness == "claude" || self.models(&o.harness).iter().any(|m| m.id == o.model && m.fast.is_some()), o.harness == "claude") }
    pub fn model_name(&self, o: &Pick, short: bool) -> String {
        let m = self.models(&o.harness).into_iter().find(|m| m.id == o.model); let default = o.model == "default";
        // "claude-opus-4-5-20251101", which isn't listed.
        let by_id = || { let mut p = o.model.strip_prefix("claude-")?.split('[').next()?.split('-'); let f = p.next().filter(|f| ["opus", "sonnet", "haiku", "fable"].contains(f))?; let v: Vec<&str> = p.take_while(|n| n.len() < 3 && n.bytes().all(|b| b.is_ascii_digit())).collect(); Some(format!("Claude {}{} {}", f[..1].to_uppercase(), &f[1..], v.join(".")).trim_end().to_owned()) };
        let mut raw = match m { None if o.harness == "claude" && !default && by_id().is_some() => by_id().unwrap(), Some(m) if !default => m.name, _ if o.harness == "opencode" && !default => o.model.clone(), _ => self.name(&o.harness).into() };
        if short { if let Some(i) = raw.rfind(" · ").filter(|i| *i > 0) { raw.truncate(i); } if o.harness == "claude" && !default { return raw.trim_start_matches("Claude ").into(); } }
        if !default && (self.is_acp(&o.harness) || raw.contains('/')) { clean(&raw, short) } else { raw }
    }
    /// The level as shown: the model's own when none was picked.
    pub fn effort_of(&self, harness: &str, model: &str, effort: &str) -> String { let e = if effort.is_empty() || effort == "default" { self.models(harness).into_iter().find(|m| m.id == model).map_or("default".into(), |m| m.effort) } else { effort.into() }; if e == "default" { String::new() } else { effort_name(&e) } }
    pub fn turn_options(&self, o: &Pick) -> Value { let mut v = json!({ "model": o.model, "effort": o.effort, "access": o.access }); if o.harness == "codex" && o.fast { if let Some(f) = self.models("codex").into_iter().find(|m| m.id == o.model).and_then(|m| m.fast) { v["serviceTier"] = json!(f); } } v }
    /// How Claude Code is started, in a chat and in the terminal; the others in the terminal.
    pub fn argv(&self, o: &Pick, sid: &str, resume: bool, fork: Option<&str>) -> Vec<String> {
        let mut a: Vec<String> = vec![]; let mut add = |l: &[&str]| a.extend(l.iter().map(|s| s.to_string())); let (model, effort) = (o.model != "default", o.effort != "default"); let on = resume && !sid.is_empty();
        match o.harness.as_str() {
            "claude" => {
                if model { add(&["--model", &o.model]); } if effort { add(&["--effort", &o.effort]); } if !self.threads_dir.is_empty() { add(&["--add-dir", &self.threads_dir]); }
                add(&["--permission-mode", if o.access == "default" { "manual" } else { &o.access }]);
                let full = o.access == "bypassPermissions"; if o.fast || o.ultra || full { let mut s = json!({}); if o.fast { s["fastMode"] = json!(true); } if o.ultra { s["ultracode"] = json!(true); } if full { s["skipDangerousModePermissionPrompt"] = json!(true); } add(&["--settings", &s.to_string()]); }
                if let Some(f) = fork { add(&["--resume", f, "--fork-session"]); } add(&[if resume { "--resume" } else { "--session-id" }, sid]);
            }
            "codex" => {
                if on { add(&["resume", sid]); } else if let Some(f) = fork { add(&["fork", f]); } add(&["-c", "check_for_update_on_startup=false"]); if model { add(&["-m", &o.model]); } if effort { add(&["-c", &format!("model_reasoning_effort=\"{}\"", o.effort)]); }
                if o.access == "full" { add(&["--dangerously-bypass-approvals-and-sandbox"]); } else { add(&["-a", "on-request", "-s", if o.access == "workspace-write" { "workspace-write" } else { "read-only" }]); }
                if let Some(t) = self.turn_options(o)["serviceTier"].as_str() { add(&["-c", &format!("service_tier=\"{t}\"")]); }
            }
            "antigravity" => { if model { add(&["--model", &o.model]); } if effort { add(&["--effort", &o.effort]); } if o.access == "full" { add(&["--dangerously-skip-permissions"]); } else if o.access != "default" { add(&["--mode", &o.access]); } if on { add(&["--conversation", sid]); } }
            "opencode" => { if model { add(&["--model", &o.model]); } match o.access.as_str() { "auto" | "full" => add(&["--auto"]), "plan" => add(&["--agent", "plan"]), _ => {} } if let Some(f) = fork { add(&["--session", f, "--fork"]); } else if on { add(&["--session", sid]); } }
            "zcode" => { add(&["--mode", &o.access]); if on { add(&["--resume", sid]); } }
            _ => {}
        }
        a
    }
}
impl Pick { pub fn value(&self) -> Value { json!({ "harness": self.harness, "model": self.model, "effort": self.effort, "access": self.access, "fast": self.fast, "ultra": self.ultra }) } }

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn picks() {
        let a = Agents::default(); let p = a.pick(&json!({ "opts": { "harness": "claude", "model": "opus", "effort": "nope", "access": "x" } }));
        assert_eq!((p.model.as_str(), p.effort.as_str(), p.access.as_str()), ("opus", "medium", "bypassPermissions")); assert_eq!(a.model_name(&p, true), "Opus 5.6"); let q = Pick { model: "claude-opus-4-5-20251101".into(), ..p.clone() }; assert_eq!(a.model_name(&q, true), "Opus 4.5");
        assert_eq!(a.argv(&p, "s", false, None), ["--model", "opus", "--effort", "medium", "--permission-mode", "bypassPermissions", "--settings", "{\"skipDangerousModePermissionPrompt\":true}", "--session-id", "s"]);
        assert_eq!(clean("Kilo Gateway/NVIDIA: Nemotron", true), "Nemotron"); assert_eq!(effort_name("very-high"), "Very High");
    }
}
