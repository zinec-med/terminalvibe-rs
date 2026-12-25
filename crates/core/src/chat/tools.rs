//! What a chat's agent gets from TerminalVibe: an MCP server with our tools (subagents, the browser beside the chat,
//! secrets), and the words that tell the agent about them. Its settings ride in the agent's environment, none secret.
use super::*;
use crate::skills;

const NOTE: &str = "Pick the harness the user names, else any installed one.";
pub const BRIEF: &str = include_str!("../../data/agents/openui-brief.md");
pub const GUIDE: &str = include_str!("../../data/agents/openui-guide.md");
pub const INSTRUCTIONS: &str = include_str!("../../data/agents/instructions.txt");
const CLIS: [&str; 3] = ["codex", "claude", "opencode"];
const FORWARD: [&str; 8] = ["TERMINALVIBE_DELEGATE_HARNESS", "TERMINALVIBE_DELEGATE_LAUNCH", "TERMINALVIBE_DELEGATE_ACCESS", "TERMINALVIBE_DELEGATE_ACCESS_FILE", "TERMINALVIBE_DELEGATE_CWD", "TERMINALVIBE_DATA_DIR", "TERMINALVIBE_CONTROL_FILE", "TERMINALVIBE_PANE_ID"];

fn noted(t: &str, own: &str) -> String { if CLIS.contains(&own) { t.replace(NOTE, &format!("Your own harness is \"{own}\": use it unless the user names another.")) } else { t.into() } }
pub fn rules(own: &str) -> String { if own == "claude" { include_str!("../../data/agents/rules-claude.md").into() } else { noted(include_str!("../../data/agents/rules.md"), own) } }
pub fn codex_instructions() -> String { format!("{INSTRUCTIONS}\n\n{}\n\n{BRIEF}", rules("codex")) }
/// The tools as an agent sees them. In a read-only chat a subagent only reads too: said so, so that it needn't ask.
pub fn list(own: &str, read_only: bool) -> Vec<Value> {
    let mut l: Vec<Value> = serde_json::from_str(include_str!("../../data/agents/tools.json")).unwrap();
    for t in &mut l {
        match t["name"].as_str().unwrap() {
            "delegate_task" => { t["description"] = noted(t["description"].as_str().unwrap(), own).into(); (t["annotations"]["readOnlyHint"], t["annotations"]["destructiveHint"]) = (read_only.into(), (!read_only).into()); }
            "browser_navigate" if own == "claude" => { let d = t["description"].as_str().unwrap().split_once("Opens").unwrap().1.to_owned(); t["description"] = format!("For a single look or click; a task of several steps goes to delegate_task browser:true instead, which is far faster. Opens{d}").into(); }
            _ => {}
        }
    }
    l
}

/// The chat's permission pick as a subagent's. A headless one can't ask, so it never gets more than the chat allows
/// without asking: Ask first is read only, but in Claude Code, which asks before the tool runs.
pub fn access(harness: &str, a: &str) -> &'static str {
    match a { "full" | "bypassPermissions" => "full", "plan" | "read-only" => "read-only", _ if harness == "claude" => "edits", "workspace-write" | "auto" | "accept-edits" | "acceptEdits" => "edits", _ => "read-only" }
}
fn put(f: &Path, t: &str) { let _ = std::fs::write(f, t).or_else(|_| { std::fs::create_dir_all(f.parent().unwrap_or(f))?; std::fs::write(f, t) }); }
/// Read by the server on every call: a change in the chat applies to the next subagent.
pub fn write_access(f: &Path, harness: &str, a: &Value) { if !a.is_null() { put(f, access(harness, a.as_str().unwrap_or(""))); } }
/// The chat's model, for a subagent on the same harness.
pub fn write_model(f: &Path, harness: &str, o: &Value) {
    if o["model"].is_null() && o["effort"].is_null() { return; }
    let pick = |k: &str| o[k].as_str().filter(|v| *v != "default").unwrap_or("");
    let (m, e) = (pick("model"), pick("effort"));
    put(&f.with_extension("model"), &format!("{harness} {m}{}", if harness == "opencode" && !m.is_empty() && !e.is_empty() { format!("#{e}") } else { String::new() }));
}

#[derive(Default)]
pub struct Setup { pub args: Vec<String>, pub env: Env, pub servers: Vec<Value>, pub access_file: Option<PathBuf> }
/// Add our server to the agent's own ones.
pub fn setup(harness: &str, generic: bool, key: &str, o: &Value, env: &Env) -> Setup {
    if !generic && !matches!(harness, "claude" | "codex" | "opencode" | "antigravity") { return Setup::default(); }
    use sha1::Digest;
    let found = providers::detect(&CLIS.map(Into::into), env, false);
    let launch: Map<String, Value> = found.iter().filter(|(_, b)| truthy(b)).map(|(n, b)| (n.clone(), json!({ "file": b, "args": [] }))).collect();
    let dir = config_dir().join("delegate");
    let file = dir.join(format!("{}.access", &hex(&sha1::Sha1::digest(key))[..16]));
    let picked = &o["access"];
    write_access(&file, harness, if picked.is_null() { &Value::Bool(false) } else { picked });
    write_model(&file, harness, o);
    let mut own: Env = [("TERMINALVIBE_DELEGATE_HARNESS", harness.to_owned()), ("TERMINALVIBE_DELEGATE_LAUNCH", json!(launch).to_string()), ("TERMINALVIBE_DELEGATE_ACCESS", access(harness, picked.as_str().unwrap_or("")).into()),
        ("TERMINALVIBE_DELEGATE_ACCESS_FILE", show(&file)), ("TERMINALVIBE_DELEGATE_CWD", o["cwd"].as_str().unwrap_or("").into()), ("TERMINALVIBE_DATA_DIR", show(&config_dir()))].map(|(k, v)| (k.to_owned(), v)).into();
    for k in ["TERMINALVIBE_CONTROL_FILE", "TERMINALVIBE_PANE_ID"] { if let Some(v) = env.get(k) { own.insert(k.into(), v.clone()); } }
    // Without a harness there is nothing to say about subagents.
    let rules = if launch.is_empty() { String::new() } else { rules(harness) };
    let (command, args) = (server(), ["mcp-tools"]); let theirs = crate::mcps::on();
    let mut s = Setup { access_file: Some(file), ..Default::default() };
    match harness {
        "claude" => {
            s.args = vec!["--mcp-config".into(), json!({ "mcpServers": { "terminalvibe": { "type": "stdio", "command": command, "args": args } } }).to_string()]; s.args.extend(crate::mcps::for_claude(&theirs));
            if !rules.is_empty() { s.args.extend(["--append-system-prompt".into(), rules]); }
            own.insert("MCP_TOOL_TIMEOUT".into(), "3600000".into());
            s.env = own;
        }
        "codex" => {
            // A JSON string is a valid TOML one. Codex passes few variables on to MCP servers: these by name, their values
            // never in the arguments. Approved: a subagent never gets more than the chat's own pick.
            let c = |k: &str, v: Value| ["-c".to_owned(), format!("mcp_servers.terminalvibe.{k}={v}")];
            s.args = [c("command", json!(command)), c("args", json!(args)), c("env_vars", json!(FORWARD)), c("tool_timeout_sec", json!(3600)), c("default_tools_approval_mode", json!("approve"))].concat();
            s.args.extend(crate::mcps::for_codex(&theirs, &mut own));
            if !rules.is_empty() { s.args.extend(["-c".into(), "features.multi_agent=false".into()]); } // its own never show in the chat
            s.env = own;
        }
        "opencode" => {
            let mut c = env.get("OPENCODE_CONFIG_CONTENT").and_then(|c| serde_json::from_str::<Value>(c).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
            if !c["mcp"].is_object() { c["mcp"] = json!({}); }
            for (k, v) in crate::mcps::for_opencode(&theirs) { c["mcp"][k] = v; }
            c["mcp"]["terminalvibe"] = json!({ "type": "local", "command": [&*command, args[0]], "enabled": true, "timeout": 3600000 });
            // 2.x would hide these tools behind a script tool, and a subagent started from one has no row in the chat.
            if crate::terms::opencode_v2(o["bin"].as_str().unwrap_or(""), env) { c["mcp"]["terminalvibe"]["codemode"] = false.into(); }
            if !rules.is_empty() {
                let f = dir.join("opencode-rules.md");
                put(&f, &rules);
                let mut l = c["instructions"].as_array().cloned().unwrap_or_default();
                l.push(json!(f));
                c["instructions"] = l.into();
            }
            own.insert("OPENCODE_CONFIG_CONTENT".into(), c.to_string());
            s.env = own;
        }
        // ACP takes them as a session opens, the environment as name and value pairs.
        _ => s.servers = vec![json!({ "name": "terminalvibe", "command": command, "args": args, "env": own.iter().map(|(k, v)| json!({ "name": k, "value": v })).collect::<Vec<_>>() })].into_iter().chain(crate::mcps::for_acp(&theirs)).collect(),
    }
    s
}
/// What agents start for their tools: the command line program next to the desktop one. The native app answers them itself.
pub fn server() -> String { let e = std::env::current_exe().unwrap_or_default(); if e.file_stem().is_some_and(|n| n == "terminalvibe-native") { return show(&e); } show(&Some(e.with_file_name(if cfg!(windows) { "terminalvibe.exe" } else { "terminalvibe" })).filter(|p| p.exists()).unwrap_or(e)) }
/// Claude Code keeps only the last --append-system-prompt: the user's own (Settings > Providers) and ours become one.
pub fn join_system_prompt(args: Vec<String>) -> Vec<String> {
    const FLAG: &str = "--append-system-prompt";
    let (mut texts, mut rest) = (vec![], vec![]);
    let mut it = args.into_iter().peekable();
    while let Some(a) = it.next() {
        if a == FLAG && it.peek().is_some() { texts.push(it.next().unwrap()); }
        else if let Some(t) = a.strip_prefix(FLAG).and_then(|t| t.strip_prefix('=')) { texts.push(t.into()); }
        else { rest.push(a); }
    }
    if !texts.is_empty() { rest.extend([FLAG.into(), texts.join("\n\n")]); }
    rest
}
/// The orchestration skill's text, and where its files are.
pub fn guide() -> Option<String> {
    let d = skills::folder()?;
    let t = std::fs::read_to_string(d.join("SKILL.md")).ok()?.replace("\r\n", "\n");
    let body = t.strip_prefix("---\n").and_then(|r| r.split_once("\n---\n")).map_or(&*t, |r| r.1);
    Some(format!("Skill directory: {}\nRun its client as: node {} <command> (paths like scripts/tv.js below are relative to the skill directory).\n\n{body}", d.display(), json!(d.join("scripts/tv.js"))))
}
