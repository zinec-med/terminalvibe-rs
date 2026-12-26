//! Every call the page can make on the backend, by channel name.
use crate::transcript::truthy;
use crate::util::*;
use crate::*;
use serde_json::value::RawValue;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};

pub type Reply = Box<dyn FnOnce(Res<String>) + Send>;
/// Channels the window itself answers (menus, dialogs, clipboard, browser tabs...).
pub type Window = fn(&str, &[Value]) -> Option<Res<Value>>;
static WINDOW: OnceLock<Window> = OnceLock::new();
pub fn set_window(w: Window) { let _ = WINDOW.set(w); }

/// Quick calls run one after another, in the order they were made: a write lands after the create before it, and the
/// state on disk is the last one sent. The others get a thread each, so a slow `git` never holds up typing.
fn ordered(ch: &str, a: &[Box<RawValue>]) -> bool {
    match ch {
        "terminal:create" => !a.first().is_some_and(|s| s.get().contains("\"acpResume\"") || s.get().contains("\"opencode\"")),
        "terminal:session-context" | "terminal:workspace-context" | "config:writeImages" => false,
        "shell:set-default" | "lowmem:set" | "process:alive" | "agent:result" | "secret:resolve" | "window:focus" => true,
        _ => ["terminal:", "config:", "profiles:", "browser:", "settings:", "app:"].iter().any(|p| ch.starts_with(p)),
    }
}
pub fn handle(ch: String, args: Vec<Box<RawValue>>, reply: Reply) {
    static WORKER: OnceLock<Mutex<Sender<(String, Vec<Box<RawValue>>, Reply)>>> = OnceLock::new();
    let work = |ch: String, a: Vec<Box<RawValue>>, reply: Reply| {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(&ch, &a))).unwrap_or_else(|_| Err("Internal error".into()));
        reply(r);
    };
    if ch.starts_with("chat-sdk:") {
        // What a message or Stop does at once happens in the order the page asked for it; the rest takes its time.
        static CHAT: OnceLock<Mutex<Sender<(String, Vec<Box<RawValue>>, Reply)>>> = OnceLock::new();
        let w = CHAT.get_or_init(|| {
            let (tx, rx) = channel::<(String, Vec<Box<RawValue>>, Reply)>();
            std::thread::Builder::new().name("chat".into()).spawn(move || for (ch, a, reply) in rx {
                let a: Vec<Value> = a.iter().map(|a| serde_json::from_str(a.get()).unwrap_or_default()).collect();
                let safe = |f: Box<dyn FnOnce() -> Res<Value>>| std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err("Internal error".into())).map(|v| v.to_string());
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| chat::begin(&ch, &a))) {
                    Ok(chat::Reply::Now(r)) => reply(r.map(|v| v.to_string())),
                    Ok(chat::Reply::Later(f)) => { std::thread::spawn(move || reply(safe(f))); }
                    Err(_) => reply(Err("Internal error".into())),
                }
            }).unwrap();
            Mutex::new(tx)
        });
        let _ = w.lock().unwrap().send((ch, args, reply));
        return;
    }
    if !ordered(&ch, &args) { std::thread::spawn(move || work(ch, args, reply)); return; }
    let w = WORKER.get_or_init(|| {
        let (tx, rx) = channel::<(String, Vec<Box<RawValue>>, Reply)>();
        std::thread::Builder::new().name("api".into()).spawn(move || for (ch, a, r) in rx { work(ch, a, r); }).unwrap();
        Mutex::new(tx)
    });
    let _ = w.lock().unwrap().send((ch, args, reply));
}

fn themes(name: &Value) -> Option<PathBuf> { name.as_str().filter(|n| !n.is_empty() && !n.contains(['/', '\\', '\0'])).map(|n| config_dir().join("themes").join(format!("{n}.json"))) }
fn dir(v: &Value) -> Option<PathBuf> { v.as_str().filter(|s| !s.is_empty()).map(expand_home) }
fn strings(v: &Value) -> Vec<String> { v.as_array().into_iter().flatten().filter_map(|s| s.as_str().map(Into::into)).collect() }
fn n(v: &Value) -> u16 { v.as_f64().map_or(0, |n| n as u16) }

pub fn call(ch: &str, raw: &[Box<RawValue>]) -> Res<String> {
    // The page's whole state passes through as the text it already is.
    match (ch, raw.first()) {
        ("config:readState", _) => return Ok(config::read_state().map_or("null".into(), |s| s.get().to_owned())),
        ("threads:history" | "threads:history-since" | "threads:history-preview", Some(m)) => {
            let arg = |i: usize| raw.get(i).and_then(|v| serde_json::from_str(v.get()).ok()).unwrap_or_default();
            let meta: Value = serde_json::from_str(m.get()).unwrap_or_default();
            return match ch { "threads:history" => threads::history(&meta), "threads:history-since" => threads::history_since(&meta, &arg(1)), _ => threads::preview(&meta) };
        }
        ("chat:files", Some(d)) => return Ok(complete::files(&serde_json::from_str(d.get()).unwrap_or_default()).to_string()),
        ("config:writeState", Some(s)) => {
            let hints: config::StateHints = serde_json::from_str(s.get()).unwrap_or_default();
            if let Some(bg) = hints.boot_bg.as_ref().and_then(Value::as_str) { config::save_boot_bg(bg); }
            let ok = config::write_text(&config::state_path(), s.get());
            terms::set_notify(s.get().starts_with('{') && hints.notify_on_command_finish != Some(Value::Bool(false)));
            return Ok(ok.to_string());
        }
        _ => {}
    }
    let args: Vec<Value> = raw.iter().map(|a| serde_json::from_str(a.get()).unwrap_or_default()).collect();
    let a = |i: usize| args.get(i).unwrap_or(&Value::Null);
    let s = |i: usize| a(i).as_str().unwrap_or("");
    let null = Value::Null;
    let env = || shells::terminal_env(&env());
    let unit = |_: ()| Value::Null;
    let nothing = || json!({ "ok": false, "error": "No project folder" });
    Ok(match ch {
        // Settings, profiles, themes
        "config:getPath" => json!(config_dir()),
        "config:readCustomThemes" => config::read_json(&config_dir().join("custom-themes.json")).unwrap_or_default(),
        "config:writeCustomThemes" => config::write_json(&config_dir().join("custom-themes.json"), a(0)).into(),
        "config:readThemeFile" => themes(a(0)).and_then(|p| config::read_json(&p)).unwrap_or_default(),
        "config:writeThemeFile" => themes(a(0)).is_some_and(|p| { let _ = std::fs::create_dir_all(p.parent().unwrap()); config::write_json(&p, a(1)) }).into(),
        "config:deleteThemeFile" => themes(a(0)).is_some_and(|p| !p.exists() || std::fs::remove_file(p).is_ok()).into(),
        "config:listThemeFiles" => { let mut l: Vec<String> = std::fs::read_dir(config_dir().join("themes")).into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(Into::into)).collect(); l.sort(); json!(l) }
        "config:writeImages" => files::write_images(a(0)),
        "config:readImage" => files::read_stored_image(a(0)),
        "profiles:list" => config::profiles_list(),
        "profiles:create" => config::profile_create(a(0)),
        "profiles:update" => config::profile_update(a(0)),
        "profiles:delete" => config::profile_delete(s(0)),
        "profiles:setDefault" => config::profile_set_default(s(0)),
        "profiles:switchInPlace" => config::profile_switch(s(0)).into(),
        "profiles:switch" => { let ok = config::profile_switch(s(0)); if ok { host::reload(); } ok.into() }
        "lowmem:set" => unit(config::set_low_memory(a(0) == true)),
        // Terminals
        "terminal:create" => terms::create_from_page(a(0).clone()).into(),
        "terminal:write" => { let d = &a(0)["data"]; let id = a(0)["id"].as_str().unwrap_or(""); match bytes_arg(d) { Some(b) => terms::write(id, &b), None => terms::write(id, d.as_str().unwrap_or("").as_bytes()) }; null }
        "terminal:ack" => unit(terms::ack(a(0)["id"].as_str().unwrap_or(""), a(0)["n"].as_u64().unwrap_or(0) as usize)),
        "terminal:resize" => { let (c, r) = (n(&a(0)["cols"]), n(&a(0)["rows"])); if c > 0 && r > 0 { terms::resize(a(0)["id"].as_str().unwrap_or(""), c, r); } null }
        "terminal:close" => { chat::stop(s(0)); unit(terms::close(s(0))) }
        "terminal:kill-all" => unit(terms::close_all()),
        "terminal:scrollback" => unit(terms::set_scrollback(a(0).as_u64().unwrap_or(0) as usize)),
        "terminal:hasRunningProcess" => terms::running(s(0)),
        "terminal:agent-settings" => terms::pid(s(0)).map_or(json!({}), |p| procs::pty_agent_settings(s(1), p)),
        "terminal:session-context" => context::attach_session(s(0), s(1))?,
        "terminal:workspace-context" => context::attach_workspace(s(0), a(1))?,
        "process:alive" => a(0).as_i64().filter(|p| *p > 1 && *p < i32::MAX as i64).is_some_and(|p| procs::alive(p as i32)).into(),
        "shell:set-default" => unit(terms::set_default_shell(s(0))),
        "shell:list" => shells::list().iter().map(shells::Shell::json).collect(),
        "ssh:hosts" => shells::ssh_list(),
        "ssh:save-host" => shells::ssh_save(a(0), s(1)),
        "ssh:remove-host" => shells::ssh_remove(s(0)),
        "ssh:test-host" => shells::ssh_test(s(0)),
        // Files
        "fs:path-kind" => files::kind(a(0)),
        "fs:list-dir" => files::list_dir(a(0)),
        "fs:rename" => files::rename(a(0), a(1)).into(),
        "fs:create" => files::create(a(0), a(1), a(2) == true),
        "fs:trash" => files::trash(a(0)).into(),
        "fs:attachment-preview" => files::text_preview(a(0)),
        "fs:office-preview" => files::office_preview(a(0)),
        "fs:attachment-info" => files::info(a(0)),
        "fs:read-image" => files::read_image(a(0), a(1)),
        "file:save-temp" => files::save_dropped(a(0), a(1), &std::env::temp_dir())?,
        "file:resolve" => json!(a(0).as_str().map(resolve).filter(|p| p.exists())),
        "shell:open-external" => { files::open_external(a(0)); null }
        "shell:show-in-folder" => unit(files::reveal(a(0))),
        "shell:open-in-vscode" => files::open_in_vscode(a(0)).into(),
        "shell:open-document" => files::open_document(a(0)).into(),
        // Git and GitHub
        "git:branch" => json!(git::branch(s(0))),
        "git:status" => dir(a(0)).map_or(null, |d| git::status(&d)),
        "git:branches" => dir(a(0)).map_or(null, |d| git::branches(&d)),
        "git:checkout" => match dir(a(0)) { Some(d) if !s(1).is_empty() && !s(1).starts_with('-') => git::checkout(&d, s(1)), _ => json!({ "ok": false, "error": "Invalid branch" }) },
        "git:snapshot" => json!(dir(a(0)).and_then(|d| git::snapshot(&d))),
        "git:turn-diff" => git::turn_diff(s(0), s(1), s(2)),
        "git:undo-turn" => dir(a(0)).map_or_else(nothing, |d| git::undo_turn(&d, s(1), s(2), &strings(a(3)))),
        "git:work" => dir(a(0)).map_or(null, |d| crate::work::work(&d, s(1))),
        "git:sum" => dir(a(0)).map_or(null, |d| crate::work::sum(&d)),
        "git:commits" => dir(a(0)).map_or(null, |d| crate::work::commits(&d)),
        "git:lines" => dir(a(0)).map_or(null, |d| crate::work::lines(&d, s(1), s(2), a(3))),
        "git:act" => dir(a(0)).map_or_else(nothing, |d| crate::work::act(&d, a(1))),
        "git:write" => dir(a(0)).map_or_else(nothing, |d| crate::words::write(&d, s(1), s(2), a(3), &env())),
        "git:review" => dir(a(0)).map_or_else(nothing, |d| crate::words::review(&d, s(1), s(2), a(3), s(4), &env())),
        "git:review-stop" => { crate::words::stop(s(0)); null }
        "git:worktree-add" => dir(a(0)).map_or_else(nothing, |d| git::worktree_add(&d, "tv/")),
        "git:pull" => dir(a(0)).map_or(null, |d| crate::checks::pull(&d)),
        "git:pull-logs" => dir(a(0)).map_or(null, |d| crate::checks::logs(&d, a(1))),
        "git:pull-merge" => dir(a(0)).map_or(null, |d| crate::checks::merge(&d, a(1))),
        "git:issues" => dir(a(0)).map_or(null, |d| git::issues(&d)),
        "git:pull-requests" => dir(a(0)).map_or(null, |d| git::pull_requests(&d)),
        "github:all-pull-requests" => git::all_pull_requests(a(0), s(1)),
        "github:login-start" => git::login_start(),
        "github:login-wait" => git::login_wait(),
        "github:login-cancel" => unit(git::login_cancel()),
        "github:login-open" => { files::open("https://github.com/login/device"); null }
        "project:create" => git::project_create(s(0), s(1)),
        "project:icon" => json!(abs(a(0)).and_then(|d| net::project_icon(&d))),
        // Web
        "favicon:get" => net::favicon(s(0)),
        "page:preview-image" => net::preview_image(s(0)),
        "image:search" => net::image_search(s(0)),
        // Processes and servers
        "servers:list" => tasks::servers(),
        "servers:kill" => tasks::kill_server(a(0))?,
        "tasks:list" => tasks::list([terms::roots(), chat::roots()].concat()),
        "tasks:end" => tasks::end(a(0), [terms::roots(), chat::roots()].concat())?,
        // Agents
        "skills:list" => skills::list(),
        "skills:set-enabled" => skills::set_enabled(a(0), a(1))?,
        "providers:status" => providers::status(&strings(a(0)), &env()),
        "providers:save" => providers::save(a(0))?,
        "providers:check-updates" => providers::check_updates(&env()),
        "providers:update-agent" => { let id = s(0).to_owned(); providers::update_agent(&id, &env(), &|mut p| { p["id"] = id.as_str().into(); host::emit("providers:update-progress", &p) }) }
        "acp-registry:search" => acp::search(s(0))?,
        "acp-registry:prepare" => { let id = a(0)["agentId"].clone(); acp::prepare(a(0), &env(), &|st| host::emit("acp-registry:progress", &json!({ "agentId": id, "stage": st })))? }
        "acp-registry:login" => acp::login(a(0), &env()),
        "acp-registry:icon" => acp::icon(s(0)),
        "threads:agents" => { let d = config_dir().join("threads"); let _ = std::fs::create_dir_all(&d); json!({ "found": providers::detect(&strings(a(0)), &env(), false), "threadsDir": d, "acpProviders": providers::acp_providers() }) }
        "threads:save-attachment" => threads::save_attachment(s(0), a(1), a(2))?,
        "threads:search" => threads::search(s(0), a(1)),
        "threads:subagent-status" => threads::subagent_status(a(0), s(1)),
        "threads:handoff" => json!(threads::handoff(a(0))?),
        "threads:fork" => threads::fork(a(0))?,
        "threads:delete" => {
            // A scratch thread's folder goes with it: only a direct child of the scratch folder is ever removed.
            if let Some(d) = abs(a(1)).filter(|d| d.parent() == Some(&config_dir().join("scratch"))) { let _ = std::fs::remove_dir_all(d); }
            let kept = if a(2).is_object() { git::worktree_remove(a(2)) } else { None };
            threads::delete(s(0))?;
            json!({ "worktreeKept": kept })
        }
        "threads:scratch" => { let d = config_dir().join("scratch").join(uuid()); std::fs::create_dir_all(&d).map_err(|e| e.to_string())?; json!(d) }
        "chat:models" => codex_models(),
        "chat:commands" => json!(complete::commands(s(0), s(1), &providers::env_for(s(0), env()))),
        "chat:bg-procs" => agentprocs::list(s(0), truthy(a(1))),
        "chat:bg-stop" => agentprocs::stop(s(0), a(1))?,
        "chat:busy-elsewhere" => agentprocs::elsewhere(s(0), &strings(a(1))),
        "chat:title" => agentcli::title(s(0), s(1), a(2), s(3), &env()),
        "agent:release-session" => agentprocs::release(s(0), s(1))?,
        "agent-login:start" => agentcli::login_start(s(0), if s(1).is_empty() { s(0) } else { s(1) }, &providers::env_for(s(0), env())),
        "agent-login:wait" => agentcli::login_wait(),
        "agent-login:code" => agentcli::login_code(s(0)).into(),
        "agent-login:cancel" => unit(agentcli::login_cancel()),
        "agent-login:open" => { if let Some(u) = agentcli::login_page() { files::open(&u); } null }
        "usage:limits" => agentcli::limits(a(0) == true, &env()),
        "usage:stats" => usage::stats(a(0), a(1) == true),
        "history:claude-image" => pasted::claude_image(a(0)),
        "history:claude-paste" => pasted::claude_paste(a(0)),
        "history:codex-image" => pasted::codex_image(a(0)),
        "chat:runs" => a(0).as_str().map_or(json!([]), mcp::runs::of_chat),
        "chat:run-stop" => mcp::runs::stop(s(0), s(1)).into(),
        "browser:pilot" => crate::pilot::command(s(0), a(1), s(2))?,
        _ if ch.starts_with("chat-sdk:") => match chat::begin(ch, &args) { chat::Reply::Now(r) => r?, chat::Reply::Later(f) => f()? },
        "mobile:pairing" => mobile::pairing(),
        "mobile:new-token" => mobile::renew(),
        "mobile:firewall" => mobile::firewall(),
        "mobile:allow-firewall" => mobile::allow_firewall(),
        "stt:model" => stt::model(a(0)),
        "stt:list" => stt::list(),
        "claude-voice:start" => voice::start(a(0), a(1) == true),
        "claude-voice:stop" => voice::stop(a(0) == true),
        "agent:result" => unit(control::result(a(0))),
        "secret:resolve" => unit(control::secret_resolve(a(0))),
        _ => match WINDOW.get().and_then(|w| w(ch, &args)) { Some(r) => r?, None => return Err(format!("{ch} is not in the Rust version yet")) },
    }.to_string())
}

/// Codex's own model list, what its /model picker shows.
fn codex_models() -> Value {
    let d = config::read_json(&env_var("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".codex")).join("models_cache.json"));
    let Some(d) = d else { return json!({ "codex": [] }) };
    let text = |v: &Value| v.as_str().unwrap_or("").to_owned();
    let l: Vec<Value> = d["models"].as_array().into_iter().flatten().filter(|m| m["slug"].as_str().is_some_and(|s| !s.is_empty()) && m["visibility"] == "list").map(|m| {
        let fast = Some(text(&m["service_tiers"][0]["id"])).filter(|t| !t.is_empty() && t.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)));
        let efforts: Vec<String> = m["supported_reasoning_levels"].as_array().into_iter().flatten().map(|l| text(&l["effort"])).filter(|e| !e.is_empty() && e.bytes().all(|c| c.is_ascii_lowercase())).collect();
        json!({ "id": m["slug"], "name": m["display_name"].as_str().filter(|n| !n.is_empty()).unwrap_or(m["slug"].as_str().unwrap()), "efforts": efforts, "defaultEffort": text(&m["default_reasoning_level"]), "fastTier": fast })
    }).collect();
    json!({ "codex": l })
}
