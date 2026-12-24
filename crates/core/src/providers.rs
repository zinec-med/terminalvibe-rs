//! Settings > Providers: per-agent overrides in ~/.terminalvibe/providers.json, applied wherever an agent CLI is started,
//! and the agents' versions and updates.
use crate::net;
use crate::util::*;
use serde_json::{json, Map, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

// The config folder each CLI reads from a variable. It goes into our own environment, so the transcript readers and
// agents started by hand in a terminal use the same account.
const CONFIG_ENV: [(&str, &str); 2] = [("claude", "CLAUDE_CONFIG_DIR"), ("codex", "CODEX_HOME")];
static CONFIG: RwLock<Option<Value>> = RwLock::new(None);
fn file() -> PathBuf { config_dir().join("providers.json") }
fn id_of(bin: &str) -> &str { if bin == "agy" { "antigravity" } else { bin } }

pub fn sanitize(raw: &Value) -> Value {
    let mut out = Map::new();
    for (id, c) in raw.as_object().into_iter().flatten() {
        if id.is_empty() || id.len() > 64 || id == "." || id == ".." || id == "__proto__" || !c.is_object() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)) { continue; }
        let text = |k: &str| c[k].as_str().filter(|s| s.len() <= 4096).map(str::trim).filter(|s| !s.is_empty());
        let one_of = |k: &str, l: &[&str]| c[k].as_str().filter(|s| l.contains(s)).map(str::to_owned);
        let mut p = Map::new();
        if let Some(e) = c["enabled"].as_bool() { p.insert("enabled".into(), e.into()); } // unset: on when installed
        if let Some(b) = text("bin") { p.insert("bin".into(), b.into()); }
        if let Some(s) = one_of("source", &["acp-registry", "local"]) { p.insert("source".into(), s.into()); }
        if let Some(a) = c["agentId"].as_str().filter(|a| a.len() <= 128 && a.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit()) && a.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))) { p.insert("agentId".into(), a.into()); }
        if let Some(d) = one_of("distribution", &["auto", "binary", "npx", "uvx"]) { p.insert("distribution".into(), d.into()); }
        if let Some(n) = text("name").filter(|n| n.chars().count() <= 80) { p.insert("name".into(), n.into()); }
        if CONFIG_ENV.iter().any(|e| e.0 == id) { if let Some(d) = text("configDir") { p.insert("configDir".into(), d.into()); } }
        let args: Vec<&str> = c["args"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|a| !a.is_empty() && a.len() <= 4096).take(64).collect();
        if !args.is_empty() { p.insert("args".into(), json!(args)); }
        let env: Map<String, Value> = c["env"].as_object().into_iter().flatten().filter(|(k, v)| crate::secrets::is_env_name(k) && v.as_str().is_some_and(|v| v.len() <= 16384)).take(64).map(|(k, v)| (k.clone(), v.clone())).collect();
        // Names whose values the settings page hides (display only: still plain text in the file).
        let mut secret: Vec<&str> = vec![];
        for s in c["secret"].as_array().into_iter().flatten().filter_map(Value::as_str) { if env.contains_key(s) && !secret.contains(&s) { secret.push(s); } }
        if !env.is_empty() { p.insert("env".into(), env.clone().into()); }
        if !secret.is_empty() { p.insert("secret".into(), json!(secret)); }
        if !p.is_empty() { out.insert(id.clone(), p.into()); }
    }
    out.into()
}
fn apply(cfg: &Value) {
    static ORIGINAL: OnceLock<Vec<Option<String>>> = OnceLock::new();
    let own = ORIGINAL.get_or_init(|| CONFIG_ENV.iter().map(|(_, k)| env_var(k)).collect());
    let mut e = env_store().write().unwrap();
    for ((id, key), own) in CONFIG_ENV.iter().zip(own) {
        match cfg[*id]["configDir"].as_str().map(|d| show(&expand_home(d))).or_else(|| own.clone()) { Some(d) => { e.insert(key.to_string(), d); } None => { e.remove(*key); } }
    }
}
pub fn load() -> Value {
    if let Some(c) = CONFIG.read().unwrap().as_ref() { return c.clone(); }
    let c = sanitize(&crate::config::read_json(&file()).unwrap_or_default());
    apply(&c);
    *CONFIG.write().unwrap() = Some(c.clone());
    c
}
pub fn save(raw: &Value) -> Res<Value> {
    let c = sanitize(raw);
    std::fs::create_dir_all(config_dir()).map_err(|e| e.to_string())?;
    if !crate::config::write_json(&file(), &c) { return Err("Could not write providers.json".into()); }
    { let _ = crate::sys::set_mode(&file(), 0o600); } // it can hold keys
    VERSIONS.lock().unwrap().clear(); // a changed binary must be asked again
    apply(&c);
    *CONFIG.write().unwrap() = Some(c.clone());
    Ok(c)
}
pub fn env_for(id: &str, mut base: Env) -> Env {
    for (k, v) in load()[id]["env"].as_object().into_iter().flatten() { base.insert(k.clone(), v.as_str().unwrap_or("").into()); }
    base
}
pub fn args_for(id: &str) -> Vec<String> { load()[id]["args"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(Into::into)).collect() }

/// Dynamic ACP providers configured in providers.json.
pub fn acp_providers() -> Vec<Value> {
    load().as_object().into_iter().flatten().filter(|(_, c)| c["source"].is_string()).map(|(id, c)| {
        let agent = c["agentId"].as_str().unwrap_or(id);
        json!({ "id": id, "name": c["name"].as_str().unwrap_or(agent), "source": c["source"], "agentId": agent, "distribution": c["distribution"].as_str().unwrap_or("auto"), "bin": c["bin"] })
    }).collect()
}

/// Where each agent's command is: PATH, then the folders installers use that a desktop session often lacks.
pub fn find_command(name: &str, env: &Env) -> Option<PathBuf> { find_bin(name, env) }
fn find_bin(name: &str, env: &Env) -> Option<PathBuf> {
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)) { return None; }
    which(name, env).or_else(|| {
        let h = home();
        let mut e = Env::new();
        e.insert("PATH".into(), if cfg!(windows) { format!(r"{0}\.local\bin;{0}\.bun\bin;{1}\npm", h.display(), std::env::var("APPDATA").unwrap_or_default()) } else { format!("{0}/.local/bin:{0}/.bun/bin:{0}/.npm-global/bin:/usr/local/bin", h.display()) });
        which(name, &e)
    })
}
fn resolve_bin(bin: &str, env: &Env) -> Option<PathBuf> { if crate::sys::is_path(bin) { Some(expand_home(bin)).filter(|p| p.is_file()) } else { find_bin(bin, env) } }
/// { name: path | null }. A disabled provider is not found, a set binary replaces the lookup.
pub fn detect(names: &[String], env: &Env, include_disabled: bool) -> Map<String, Value> {
    let cfg = load();
    let mut out = Map::new();
    for n in names {
        let c = &cfg[id_of(n)];
        let p = if c["enabled"] == false && !include_disabled { None } else if let Some(b) = c["bin"].as_str() { resolve_bin(b, env) } else { find_bin(n, env) };
        out.insert(n.clone(), json!(p));
    }
    for p in acp_providers() {
        let id = p["id"].as_str().unwrap();
        let ok = cfg[id]["enabled"] != false || include_disabled;
        let s = if ok { crate::acp::inspect(&cfg[id], id, env) } else { Value::Null };
        out.insert(id.into(), if s["status"] == "ready" { s["path"].clone() } else { Value::Null });
    }
    out
}
pub fn detect_one(name: &str, env: &Env) -> Option<String> { detect(&[name.to_owned()], env, false).get(name)?.as_str().map(Into::into) }

static VERSIONS: Mutex<Vec<(String, Instant, Option<String>)>> = Mutex::new(vec![]);
/// `--version` of an agent ("2.4.2"), kept for two minutes.
pub fn version(bin: &str, env: &Env) -> Option<String> {
    if let Some((_, _, v)) = VERSIONS.lock().unwrap().iter().find(|(b, at, _)| b == bin && at.elapsed() < Duration::from_secs(120)) { return v.clone(); }
    let r = run(bin, &["--version"], None, Some(env), Duration::from_secs(8));
    let v = r.ok.then(|| regex::Regex::new(r"\d+\.\d+[\w.+-]*").unwrap().find(&r.text()).map(|m| m.as_str().to_owned())).flatten();
    let mut l = VERSIONS.lock().unwrap();
    l.retain(|x| x.0 != bin);
    l.push((bin.into(), Instant::now(), v.clone()));
    v
}
pub fn status(names: &[String], env: &Env) -> Value {
    let found: Vec<(String, Value)> = detect(names, env, true).into_iter().collect();
    let cfg = load();
    let agents: Map<String, Value> = crate::git::par(&found, 8, |(n, p)| {
        if cfg[n]["source"].is_string() {
            // An npx runner's --version would be npm's: these report their registry state instead.
            let i = crate::acp::inspect(&cfg[n], n, env);
            return (n.clone(), json!({ "path": i["path"], "version": i["version"], "state": i["status"], "distribution": i["distribution"], "runner": i["runner"] }));
        }
        (n.clone(), json!({ "path": p, "version": p.as_str().and_then(|p| version(p, env)) }))
    }).into_iter().collect();
    json!({ "config": cfg, "agents": agents })
}

// ── Updates ──
const UPDATES: [(&str, &str); 4] = [("claude", "Claude Code"), ("codex", "Codex"), ("agy", "Antigravity"), ("opencode", "OpenCode")];
fn parts(v: &str) -> Option<([u64; 3], bool)> {
    let c = regex::Regex::new(r"^(\d+)\.(\d+)\.(\d+)(-[\w.-]+)?(?:\+[\w.-]+)?$").unwrap().captures(v)?;
    Some(([c[1].parse().ok()?, c[2].parse().ok()?, c[3].parse().ok()?], c.get(4).is_some()))
}
/// None when either can't be compared.
fn has_update(installed: &str, latest: &str) -> Option<bool> {
    let (a, pre) = parts(installed)?;
    let (b, _) = parts(latest).filter(|b| !b.1)?;
    Some(b > a || (b == a && pre))
}
fn update_url(id: &str, installed: &str) -> Option<String> {
    let pkg = match id {
        "agy" => {
            let os = match std::env::consts::OS { "linux" => "linux", "macos" => "darwin", "windows" => "windows", _ => return None };
            let arch = match std::env::consts::ARCH { "x86_64" => "amd64", "aarch64" => "arm64", _ => return None };
            return Some(format!("https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests/{os}_{arch}.json"));
        }
        "claude" => "%40anthropic-ai%2Fclaude-code", "codex" => "%40openai%2Fcodex", _ if installed.starts_with("1.") => "opencode-ai", _ => "%40opencode%2Fcli" };
    Some(format!("https://registry.npmjs.org/{pkg}/latest"))
}
/// The command that updates one package, typed into a terminal for the user to review and run.
fn managed(manager: &str, pkg: &str) -> Value {
    let safe = regex::Regex::new(r"^(?:@[a-z0-9][\w.-]*/)?[a-zA-Z0-9][\w.+-]*$").unwrap().is_match(pkg);
    let c = match manager { "pacman" => format!("sudo pacman -Sy --needed {pkg}"), "paru" => format!("paru -S --needed {pkg}"), "yay" => format!("yay -S --needed {pkg}"),
        "apt" => format!("sudo apt-get update && sudo apt-get install --only-upgrade {pkg}"), "dnf" => format!("sudo dnf upgrade --refresh {pkg}"), "zypper" => format!("sudo zypper update {pkg}"),
        "apk" => format!("sudo apk add --update --upgrade {pkg}"), "npm" => format!("sudo npm install -g {pkg}@latest"), _ => String::new() };
    if safe && !c.is_empty() { json!({ "managed": manager, "command": c }) } else { json!({ "managed": manager }) }
}
/// How a package-managed install gets updated: the CLI's own updater must not touch these.
fn manager_of(bin: &str, env: &Env) -> Value {
    if !cfg!(target_os = "linux") || !["/bin/", "/sbin/", "/usr/bin/", "/usr/sbin/"].iter().any(|d| bin.starts_with(d)) { return json!({}); }
    let mut e = env.clone();
    e.insert("LC_ALL".into(), "C".into());
    let ask = |f: &str, a: &[&str]| { let r = run(f, a, None, Some(&e), Duration::from_secs(4)); r.ok.then(|| r.text().trim().to_owned()).filter(|s| !s.is_empty()) };
    let has = |n: &str| ["/usr/bin", "/bin", "/usr/sbin"].iter().any(|d| Path::new(d).join(n).exists());
    let real = crate::util::real(bin).map(|p| show(&p)).unwrap_or_else(|_| bin.into());
    let mut files = vec![bin.to_owned(), real.clone()];
    files.dedup();
    for f in &files {
        if let Some(p) = ask("pacman", &["-Qoq", f]) {
            if ask("pacman", &["-Qmq", &p]).is_none() { return managed("pacman", &p); }
            return ["paru", "yay"].iter().find(|h| has(h)).map_or(json!({ "managed": "AUR" }), |h| managed(h, &p)); // foreign packages aren't in the repos
        }
        if let Some(p) = ask("dpkg", &["-S", f]).and_then(|o| regex::Regex::new(r"^([^:,\s]+)(?::[\w-]+)?: ").unwrap().captures(&o).map(|c| c[1].to_owned())) { return managed("apt", &p); }
        if let Some(p) = ask("rpm", &["-qf", "--qf", "%{NAME}", f]) { return managed(if has("dnf") { "dnf" } else if has("zypper") { "zypper" } else { "rpm" }, &p); }
        if let Some(p) = ask("apk", &["info", "-q", "--who-owns", f]) { return managed("apk", &p); }
    }
    regex::Regex::new(r"/node_modules/((?:@[^/]+/)?[^/]+)/").unwrap().captures(&real).map_or(json!({ "managed": "system" }), |c| managed("npm", &c[1]))
}
pub fn check_updates(env: &Env) -> Value {
    VERSIONS.lock().unwrap().clear(); // an agent updated since must not show its old version
    let found = detect(&UPDATES.map(|u| u.0.to_owned()), env, true);
    json!(crate::git::par(&UPDATES, 4, |(id, name)| {
        let Some(bin) = found[*id].as_str() else { return json!({ "id": id, "name": name, "status": "missing" }) };
        let installed = version(bin, env);
        let mut row = json!({ "id": id, "name": name, "installed": installed, "status": "unavailable" });
        for (k, v) in manager_of(bin, env).as_object().unwrap() { row[k] = v.clone(); }
        let Some(i) = installed.filter(|i| parts(i).is_some()) else { return row };
        let Some(latest) = update_url(id, &i).and_then(|u| net::get_json(&u, &[], 8)).and_then(|v| v["version"].as_str().map(str::to_owned)) else { return row };
        if let Some(u) = has_update(&i, &latest) { row["latest"] = latest.into(); row["status"] = if u { "available" } else { "current" }.into(); }
        row
    }))
}

/// { stage, percent } from a line of an updater's output.
fn progress(line: &str, last: &Value) -> Option<Value> {
    let t = regex::Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]").unwrap().replace_all(line, "").trim().to_owned();
    let phase = regex::Regex::new(r"(?i)^[✓✔⠋→*=> ]*(downloading|verifying|extracting|installing)\b").unwrap().captures(&t).map(|c| c[1].to_lowercase());
    let pct = regex::Regex::new(r"(?:^|\s)(\d{1,3}(?:\.\d+)?)\s*%").unwrap().captures(&t).and_then(|c| c[1].parse::<f64>().ok()).filter(|p| *p <= 100.0);
    if phase.is_none() && pct.is_none() { return None; }
    let stage = phase.or_else(|| (last["stage"] == "downloading").then(|| "downloading".into()))?;
    let pct = pct.map_or(Value::Null, |p| if p.fract() == 0.0 { json!(p as u64) } else { json!(p) });
    Some(json!({ "stage": stage, "percent": pct }))
}
fn largest_file(dir: &Path) -> u64 {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| if e.file_type().is_ok_and(|t| t.is_dir()) { largest_file(&e.path()) } else { e.metadata().map_or(0, |m| m.len()) }).max().unwrap_or(0)
}
pub fn update_agent(id: &str, env: &Env, on: &(dyn Fn(Value) + Sync)) -> Value {
    static BUSY: AtomicBool = AtomicBool::new(false);
    let err = |e: &str| json!({ "error": e });
    if !UPDATES.iter().any(|u| u.0 == id) { return err("Unknown agent harness."); }
    let Some(bin) = detect(&[id.to_owned()], env, true)[id].as_str().map(str::to_owned) else { return err("The installed executable could not be found.") };
    if manager_of(&bin, env)["managed"].is_string() { return err("This installation must be updated through its package manager."); }
    if BUSY.swap(true, SeqCst) { return err("Another agent update is already running."); }
    // Codex's installer downloads into `mktemp -d`; a private TMPDIR makes that measurable. Both CLIs download silently
    // when piped, so the growing file is the only sign of progress.
    let tmp = (id == "codex").then(|| std::env::temp_dir().join(format!("tv-update-{}", random36(8)))).filter(|d| std::fs::create_dir(d).is_ok());
    let mut e = env.clone();
    if let Some(t) = &tmp { for k in ["TMPDIR", "TMP", "TEMP"] { e.insert(k.into(), show(t)); } }
    let r = update_run(id, &bin, &e, tmp.as_deref(), on);
    if let Some(t) = tmp { let _ = std::fs::remove_dir_all(t); }
    BUSY.store(false, SeqCst);
    r
}
fn update_run(id: &str, bin: &str, env: &Env, tmp: Option<&Path>, on: &(dyn Fn(Value) + Sync)) -> Value {
    let Ok(mut child) = crate::sys::command(bin).arg(if id == "opencode" { "upgrade" } else { "update" }).env_clear().envs(env).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() else { return json!({ "error": "The updater could not be started." }) };
    let last = Mutex::new(Value::Null);
    let pipes: [Box<dyn Read + Send>; 2] = [Box::new(child.stdout.take().unwrap()), Box::new(child.stderr.take().unwrap())];
    let staging = env.get("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".cache")).join("claude/staging");
    let pid = child.id();
    let size = || match tmp {
        Some(t) => largest_file(t),
        None if id == "claude" => std::fs::read_dir(&staging).into_iter().flatten().flatten().find(|e| e.file_name().to_string_lossy().contains(&format!(".{pid}."))).map_or(0, |e| largest_file(&e.path())), // <version>.<its pid>.*
        None => 0,
    };
    std::thread::scope(|s| {
        for mut p in pipes {
            let last = &last;
            s.spawn(move || {
                let (mut b, mut rest) = ([0; 4096], String::new());
                while let Ok(n @ 1..) = p.read(&mut b) {
                    rest.push_str(&String::from_utf8_lossy(&b[..n]));
                    while let Some(i) = rest.find(['\r', '\n']) {
                        let line: String = rest.drain(..=i).collect();
                        let mut l = last.lock().unwrap();
                        if let Some(n) = progress(&line, &l).filter(|n| *n != *l) { *l = n.clone(); on(n); }
                    }
                }
            });
        }
        let (start, mut at, mut bytes) = (Instant::now(), Instant::now(), 0);
        loop {
            // Agent binaries are hundreds of MB, so allow slow connections.
            if start.elapsed() > Duration::from_secs(30 * 60) { let _ = child.kill(); let _ = child.wait(); return json!({ "error": "The update timed out. Run the updater in a terminal." }); }
            if let Ok(Some(st)) = child.try_wait() { return if st.success() { json!({}) } else { json!({ "error": "The updater failed. Check the installation method for this agent." }) }; }
            std::thread::sleep(Duration::from_millis(100));
            if at.elapsed() < Duration::from_secs(1) { continue; }
            let mut l = last.lock().unwrap();
            if l["stage"].is_null() || l["stage"] == "downloading" {
                let n = size();
                if n == 0 && bytes > 0 { *l = json!({ "stage": "installing", "percent": null }); on(l.clone()); } // moved into place
                else if n > 0 { on(json!({ "stage": "downloading", "percent": l["percent"], "bytes": n, "speed": n.saturating_sub(bytes) as f64 / at.elapsed().as_secs_f64() })); }
                bytes = n;
            }
            at = Instant::now();
        }
    })
}

/// A desktop-launched app doesn't get the PATH that ~/.zshrc builds, so agent CLIs are not found: merge in the PATH of the
/// user's interactive shell. It can take seconds, so the one it gave last time is used and it is asked again later.
pub fn merge_shell_path() {
    if cfg!(windows) { return; } // programs get the whole PATH here
    let file = config_dir().join("shell-path");
    let own = env_var("PATH").unwrap_or_default();
    let apply = move |p: &str| {
        let mut l: Vec<&str> = vec![];
        for d in p.split(':').chain(own.split(':')) { if !d.is_empty() && !l.contains(&d) { l.push(d); } }
        env_store().write().unwrap().insert("PATH".into(), l.join(":"));
    };
    let known = std::fs::read_to_string(&file).ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    if let Some(k) = &known { apply(k); }
    std::thread::spawn(move || {
        if known.is_some() { std::thread::sleep(Duration::from_secs(8)); }
        let r = run(&env_var("SHELL").unwrap_or_else(|| "/bin/sh".into()), &["-ilc", "echo \"__TV_PATH__$PATH\""], None, None, Duration::from_secs(8));
        if let Some(p) = r.text().split("__TV_PATH__").nth(1).and_then(|p| p.lines().next()).filter(|p| !p.is_empty()) { apply(p); let _ = std::fs::write(file, p); }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] // the original's own cases (providers.js)
    fn sanitizes_like_the_original() {
        assert_eq!(sanitize(&json!({"codex":{"enabled":true},"claude":{"enabled":false,"bin":"  ","configDir":"~/.claude_work","args":["--chrome",5,""],"env":{"ANTHROPIC_API_KEY":"k","bad key":"x","N":1},"secret":["ANTHROPIC_API_KEY","MISSING","ANTHROPIC_API_KEY"]},
            "opencode":{"configDir":"/x"},"../evil":{"bin":"x"},"amp":{}})), json!({"codex":{"enabled":true},"claude":{"enabled":false,"configDir":"~/.claude_work","args":["--chrome"],"env":{"ANTHROPIC_API_KEY":"k"},"secret":["ANTHROPIC_API_KEY"]}}));
        assert_eq!(sanitize(&json!({"kilo":{"enabled":true,"source":"acp-registry","agentId":"kilo","distribution":"auto","name":"Kilo"},"badsrc":{"source":"elsewhere","distribution":"weekly"}})), json!({"kilo":{"enabled":true,"source":"acp-registry","agentId":"kilo","distribution":"auto","name":"Kilo"}}));
        assert_eq!((has_update("1.2.3", "1.10.0"), has_update("2.0.0", "1.9.9"), has_update("1.0.0-b1", "1.0.0"), has_update("1.0", "1.0.1"), has_update("1.0.0", "2.0.0-rc")), (Some(true), Some(false), Some(true), None, None));
        assert_eq!(managed("apt", "x; rm -rf"), json!({"managed":"apt"}));
        assert_eq!(progress("\x1b[2K✓ Downloading 42%", &Value::Null), Some(json!({"stage":"downloading","percent":42})));
        assert_eq!(progress("  57.5 %", &json!({"stage":"downloading"})), Some(json!({"stage":"downloading","percent":57.5})));
        assert_eq!(progress("50%", &Value::Null), None);
    }
}
