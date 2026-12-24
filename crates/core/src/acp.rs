//! The ACP Registry: agents are found in its index (never a hard-coded list), resolved to a distribution for this machine
//! (binary, npx or uvx), installed on demand into ~/.terminalvibe/tools/<id>/<version>/<target>/, and started over stdio.
use crate::net;
use crate::providers;
use crate::util::*;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

const URL: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
const FRESH: Duration = Duration::from_secs(300);
macro_rules! re { ($n:ident, $s:expr) => { static $n: LazyLock<Regex> = LazyLock::new(|| Regex::new($s).unwrap()); } }
re!(NPX, r"(?i)^(?:@[^/@\s]+/[^@\s]+|[a-z0-9][a-z0-9._-]*)@v?[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$");
re!(UVX, r"(?i)^[a-z0-9][a-z0-9._-]*(?:@|==)v?[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$");
re!(ID, r"^[a-z0-9][a-z0-9._-]*$");
re!(VERSION, r"^[A-Za-z0-9][A-Za-z0-9._+-]*$");
re!(ANSI, r"\x1b\[[0-9;?]*[ -/]*[@-~]");

fn https(v: &Value) -> Option<&str> { v.as_str().filter(|s| s.len() <= 2048 && url::Url::parse(s).is_ok_and(|u| u.scheme() == "https" && u.username().is_empty() && u.password().is_none())) }
fn list(v: &Value, n: usize, max: usize) -> Option<Vec<&str>> { let a = v.as_array().filter(|a| a.len() <= n)?; a.iter().map(|x| x.as_str().filter(|s| s.len() <= max)).collect() }
fn vars(v: &Value) -> Value { v.as_object().into_iter().flatten().filter(|(k, v)| !k.is_empty() && k.len() <= 256 && !k.contains(|c: char| c == '=' || c.is_whitespace()) && v.as_str().is_some_and(|v| v.len() <= 1024)).map(|(k, v)| (k.clone(), v.clone())).collect::<Map<_, _>>().into() }

/// One agent of the index; an invalid one is dropped, not fatal.
fn normalize_agent(r: &Value) -> Option<Value> {
    let text = |k: &str, n: usize| r[k].as_str().filter(|s| s.chars().count() <= n);
    let full = |k: &str, n: usize| text(k, n).map(str::trim).filter(|s| !s.is_empty());
    let (id, name, version, description) = (text("id", 128).filter(|i| ID.is_match(i))?, full("name", 160)?, full("version", 128).filter(|v| VERSION.is_match(v))?, text("description", 1024)?);
    let mut a = json!({ "id": id, "name": name, "version": version, "description": description, "distribution": {} });
    if let Some(l) = list(&r["authors"], 16, 256) { a["authors"] = json!(l); }
    for k in ["website", "repository", "icon"] { if let Some(u) = https(&r[k]) { a[k] = u.into(); } }
    let d = &r["distribution"];
    let mut bin = Map::new();
    for (target, t) in d["binary"].as_object().into_iter().flatten() {
        let (Some(archive), Some(cmd)) = (https(&t["archive"]), t["cmd"].as_str().filter(|c| c.len() <= 1024 && !c.trim().is_empty())) else { continue };
        let mut e = json!({ "archive": archive, "cmd": cmd, "args": list(&t["args"], 64, 1024).unwrap_or_default(), "env": vars(&t["env"]) });
        if let Some(s) = t["sha256"].as_str().filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())) { e["sha256"] = s.to_lowercase().into(); }
        bin.insert(target.clone(), e);
    }
    if !bin.is_empty() { a["distribution"]["binary"] = bin.into(); }
    for (k, ok) in [("npx", &*NPX), ("uvx", &*UVX)] {
        if let Some(p) = d[k]["package"].as_str().filter(|p| ok.is_match(p)) { a["distribution"][k] = json!({ "package": p, "args": list(&d[k]["args"], 64, 1024).unwrap_or_default(), "env": vars(&d[k]["env"]) }); }
    }
    Some(a)
}
fn normalize_index(raw: &Value) -> Res<Vec<Value>> { Ok(raw["agents"].as_array().filter(|a| a.len() <= 1024).ok_or("ACP Registry returned an invalid index.")?.iter().filter_map(normalize_agent).collect()) }

fn rank(a: &Value, q: &str) -> Option<u32> {
    let q = q.trim().to_lowercase();
    if q.is_empty() { return Some(100); }
    let t = |k: &str| a[k].as_str().unwrap_or("").to_lowercase();
    let (id, name, desc) = (t("id"), t("name"), t("description"));
    let authors = a["authors"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(" ").to_lowercase();
    let terms: Vec<&str> = q.split_whitespace().collect();
    let both = format!("{id} {name}");
    let tokens: Vec<&str> = both.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()).collect();
    let all = |f: &dyn Fn(&str) -> bool| terms.iter().all(|t| f(t));
    if id == q || name == q { Some(0) } else if id.starts_with(&q) || name.starts_with(&q) { Some(10) } else if all(&|t| tokens.iter().any(|k| k.starts_with(t))) { Some(20) }
    else if all(&|t| id.contains(t) || name.contains(t)) { Some(30) } else if all(&|t| authors.contains(t)) { Some(40) } else if all(&|t| format!("{id} {name} {authors} {desc}").contains(t)) { Some(50) } else { None }
}
fn search_in(agents: &[Value], q: &str) -> Value {
    let mut l: Vec<(u32, &Value)> = agents.iter().filter_map(|a| Some((rank(a, q)?, a))).collect();
    l.sort_by(|x, y| x.0.cmp(&y.0).then_with(|| x.1["id"].as_str().cmp(&y.1["id"].as_str())));
    l.iter().map(|(_, a)| {
        let kinds: Vec<_> = ["binary", "npx", "uvx"].into_iter().filter(|k| a["distribution"][*k].is_object()).collect();
        json!({ "id": a["id"], "name": a["name"], "version": a["version"], "description": a["description"], "authors": a["authors"].as_array().cloned().unwrap_or_default(), "website": a["website"], "repository": a["repository"], "icon": a["icon"], "distributions": kinds })
    }).collect()
}

fn target() -> Option<String> {
    let os = match std::env::consts::OS { "macos" => "darwin", o @ ("linux" | "windows") => o, _ => return None };
    let cpu = match std::env::consts::ARCH { c @ ("aarch64" | "x86_64") => c, _ => return None };
    Some(format!("{os}-{cpu}{}", if cfg!(target_env = "musl") { "-musl" } else { "" }))
}
struct Dist { kind: &'static str, target: String, e: Value }
fn distribution(a: &Value, preference: &str, over: bool) -> Option<Dist> {
    let d = &a["distribution"];
    let t = target().unwrap_or_default();
    let mut targets = vec![t.clone()];
    if t == "windows-aarch64" { targets.push("windows-x86_64".into()); }
    if over { targets.push(t.replace("-musl", "")); }
    for k in ["binary", "npx", "uvx"].into_iter().filter(|k| preference == "auto" || preference == *k) {
        if k == "binary" { if let Some(t) = targets.iter().find(|t| d["binary"][t.as_str()].is_object()) { return Some(Dist { kind: k, target: t.clone(), e: d["binary"][t.as_str()].clone() }); } }
        else if d[k].is_object() { return Some(Dist { kind: k, target: String::new(), e: d[k].clone() }); }
    }
    None
}
/// A registry path as safe relative segments; None when it would escape its folder.
fn segments(cmd: &str) -> Option<PathBuf> {
    let n = cmd.trim().replace('\\', "/");
    let n = n.strip_prefix("./").unwrap_or(&n);
    let s: Vec<&str> = n.split('/').filter(|s| !s.is_empty()).collect();
    if s.is_empty() || n.starts_with('/') || n.as_bytes().get(1) == Some(&b':') || s.iter().any(|s| *s == "." || *s == "..") { return None; }
    Some(s.iter().collect())
}

struct Settings<'a> { agent: String, over: &'a str, preference: &'a str, local: bool }
fn settings<'a>(s: &'a Value, id: &str) -> Settings<'a> {
    let t = |k: &str| s[k].as_str().map(str::trim).filter(|v| !v.is_empty());
    Settings { agent: t("agentId").or_else(|| t("id")).unwrap_or(id).into(), over: t("commandPath").or_else(|| t("bin")).unwrap_or(""), preference: t("distribution").unwrap_or("auto"), local: s["source"] == "local" }
}
fn find(command: &str, env: &Env) -> Option<String> {
    if crate::sys::is_path(command) { return Some(expand_home(command)).filter(|p| p.is_file()).map(|p| show(&p)); }
    providers::find_command(command, env).map(|p| show(&p))
}

struct State { index: Option<Vec<Value>>, at: Option<Instant>, probes: BTreeMap<String, bool> }
static STATE: Mutex<State> = Mutex::new(State { index: None, at: None, probes: BTreeMap::new() });
static FETCH: Mutex<()> = Mutex::new(());
static INSTALL: Mutex<()> = Mutex::new(());
fn cache_file() -> PathBuf { config_dir().join("acp-registry/registry.json") }
fn cached() -> Option<Vec<Value>> {
    let mut s = STATE.lock().unwrap();
    if s.index.is_none() { s.index = crate::config::read_json(&cache_file()).and_then(|v| normalize_index(&v).ok()); }
    s.index.clone()
}
/// The latest index; when the network fails, what is in memory or on disk.
fn index(force: bool) -> Res<Vec<Value>> {
    let _one = FETCH.lock().unwrap();
    if !force { let s = STATE.lock().unwrap(); if let (Some(i), Some(at)) = (&s.index, s.at) { if at.elapsed() < FRESH { return Ok(i.clone()); } } }
    let got = net::get(URL, &[], 30, (1 << 20) + 1).filter(|p| p.status < 300).ok_or_else(|| format!("Could not fetch the ACP Registry index from {URL}."))
        .and_then(|p| if p.body.len() > 1 << 20 { Err("ACP Registry index is too large.".into()) } else { serde_json::from_slice::<Value>(&p.body).map_err(|e| e.to_string()).and_then(|v| normalize_index(&v)).map(|i| (i, p.body)) });
    match got {
        Ok((i, body)) => {
            let _ = fs::create_dir_all(cache_file().parent().unwrap());
            crate::config::write_text(&cache_file(), &String::from_utf8_lossy(&body));
            let mut s = STATE.lock().unwrap();
            (s.index, s.at) = (Some(i.clone()), Some(Instant::now()));
            Ok(i)
        }
        Err(e) => cached().ok_or(e),
    }
}
pub fn search(q: &str) -> Res<Value> { Ok(search_in(&index(false)?, q)) }

fn help(file: &str, args: &[&str], env: &Env) -> String {
    let mut a = args.to_vec();
    a.push("--help");
    let r = run(file, &a, None, Some(env), Duration::from_secs(6));
    ANSI.replace_all(&format!("{}\n{}", r.text(), r.err), "").into_owned()
}
fn local_names(a: &Value) -> Vec<String> {
    let mut v: Vec<String> = a["distribution"]["binary"].as_object().into_iter().flatten().filter_map(|(_, e)| e["cmd"].as_str()).map(|c| c.replace('\\', "/").rsplit('/').next().unwrap_or("").trim_end_matches(".exe").to_owned()).collect();
    v.push(a["id"].as_str().unwrap_or("").into());
    let mut seen = vec![];
    v.retain(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c)) && !seen.contains(n) && { seen.push(n.clone()); true });
    v
}
/// Does this CLI know the argument that makes it an ACP agent? A same-named other program, or one too old, does not.
fn help_knows(help: &str, args: &Value, name: &str) -> bool {
    match args[0].as_str() { None => name.to_lowercase().contains("acp"), Some(a) => Regex::new(&format!(r"(?m)(^|[^\w-]){}($|[^\w-])", regex::escape(a.split('=').next().unwrap()))).unwrap().is_match(help) }
}
fn probe_key(a: &Value, p: &str) -> String { format!("{}\0{}\0{p}", a["id"], a["version"]) }
fn tools_dir() -> PathBuf { config_dir().join("tools") }
/// An agent already on this machine runs instead of a download, once its --help has vouched for it.
fn probe_local(a: &Value, s: &Settings, env: &Env) {
    if s.preference != "auto" || !s.over.is_empty() { return; }
    let Some(d) = distribution(a, "auto", false) else { return };
    for n in local_names(a) {
        let Some(p) = find(&n, env).filter(|p| !Path::new(p).starts_with(tools_dir())) else { continue };
        let k = probe_key(a, &p);
        let known = STATE.lock().unwrap().probes.get(&k).copied();
        let ok = known.unwrap_or_else(|| { let ok = help_knows(&help(&p, &[], env), &d.e["args"], &n); STATE.lock().unwrap().probes.insert(k, ok); ok });
        if ok { return; }
    }
}
fn install_dir(a: &Value, target: &str) -> PathBuf { tools_dir().join(a["id"].as_str().unwrap()).join(a["version"].as_str().unwrap().replace('+', "%2B")).join(target) }

fn inspect_in(index: &[Value], s: &Settings, env: &Env) -> Value {
    let Some(a) = index.iter().find(|a| a["id"] == s.agent.as_str()) else { return json!({ "status": "not_found", "agentId": s.agent, "path": null }) };
    let docs = if a["website"].is_string() { &a["website"] } else { &a["repository"] };
    let Some(d) = distribution(a, s.preference, !s.over.is_empty()) else { return json!({ "status": "unsupported", "agentId": s.agent, "version": a["version"], "path": null, "documentationUrl": docs }) };
    let mut out = json!({ "agentId": s.agent, "version": a["version"], "distribution": d.kind, "documentationUrl": docs, "path": null });
    let (status, path) = if !s.over.is_empty() {
        let p = find(s.over, env);
        if p.is_none() { out["runner"] = s.over.into(); }
        (if p.is_some() { "ready" } else { "missing_runner" }, p)
    } else if let Some(p) = (s.preference == "auto").then(|| local_names(a).iter().filter_map(|n| find(n, env)).find(|p| STATE.lock().unwrap().probes.get(&probe_key(a, p)) == Some(&true))).flatten() {
        out["distribution"] = "installed on this PC".into();
        out["version"] = Value::Null;
        out["local"] = true.into();
        ("ready", Some(p))
    } else if d.kind == "binary" {
        let p = d.e["cmd"].as_str().and_then(segments).map(|c| install_dir(a, &d.target).join(c)).filter(|p| p.exists());
        (if p.is_some() { "ready" } else { "unprepared" }, p.map(|p| show(&p)))
    } else {
        out["runner"] = d.kind.into();
        let p = find(d.kind, env);
        (if p.is_some() { "ready" } else { "missing_runner" }, p)
    };
    out["status"] = status.into();
    out["path"] = json!(path);
    out
}
fn inspect_command(s: &Settings, env: &Env) -> Value {
    if s.over.is_empty() { return json!({ "status": "unconfigured", "distribution": "local", "agentId": "" }); }
    let p = find(s.over, env);
    json!({ "status": if p.is_some() { "ready" } else { "missing_runner" }, "distribution": "local", "agentId": s.over, "version": null, "path": p })
}
/// Against what is known already, without the network. A copy on this machine not asked yet is asked in the background.
pub fn inspect(v: &Value, id: &str, env: &Env) -> Value {
    let s = settings(v, id);
    if s.local { return inspect_command(&s, env); }
    let Some(i) = cached() else { return json!({ "status": "unknown", "agentId": s.agent, "path": null }) };
    if let Some(a) = i.iter().find(|a| a["id"] == s.agent.as_str()).cloned() {
        let (v, id, env) = (v.clone(), id.to_owned(), env.clone());
        std::thread::spawn(move || probe_local(&a, &settings(&v, &id), &env));
    }
    inspect_in(&i, &s, env)
}
fn inspect_now(s: &Settings, env: &Env, force: bool) -> Value {
    if s.local { return inspect_command(s, env); }
    if s.agent.is_empty() { return json!({ "status": "unconfigured", "agentId": "" }); }
    match index(force) {
        Err(e) => json!({ "status": "unavailable", "agentId": s.agent, "path": null, "error": e }),
        Ok(i) => { if let Some(a) = i.iter().find(|a| a["id"] == s.agent.as_str()) { probe_local(a, s, env); } inspect_in(&i, s, env) }
    }
}
/// Install the agent when it is a download that isn't there yet.
pub fn prepare(v: &Value, env: &Env, on: &dyn Fn(&str)) -> Res<Value> {
    let _one = INSTALL.lock().unwrap();
    let s = settings(v, "");
    let r = inspect_now(&s, env, true);
    if r["status"] != "unprepared" { return Ok(r); }
    let i = index(false)?;
    let a = i.iter().find(|a| a["id"] == s.agent.as_str()).ok_or("The agent left the registry.")?;
    let d = distribution(a, s.preference, false).ok_or("No distribution for this platform.")?;
    let Some(exe) = d.e["cmd"].as_str().and_then(segments) else { let mut r = r; r["status"] = "unsupported".into(); return Ok(r) };
    on("downloading");
    let name = a["name"].as_str().unwrap();
    let archive = d.e["archive"].as_str().unwrap();
    let staging = tools_dir().join(format!(".staging-{}-{}", s.agent, random36(8)));
    fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let done = download(archive, &staging.join(".archive"), name, d.e["sha256"].as_str()).and_then(|_| {
        on("extracting");
        unpack(archive, &staging, &exe, name)?;
        on("installing");
        let to = install_dir(a, &d.target);
        let _ = fs::remove_dir_all(&to);
        fs::create_dir_all(to.parent().unwrap()).and_then(|_| fs::rename(&staging, to)).map_err(|e| e.to_string())
    });
    if let Err(e) = done { let _ = fs::remove_dir_all(staging); return Err(e); }
    Ok(inspect_in(&i, &s, env))
}
fn download(url: &str, to: &Path, name: &str, sha: Option<&str>) -> Res<()> {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Write};
    let mut r = net::agent().get(url).config().timeout_global(Some(Duration::from_secs(1200))).build().call().map_err(|e| format!("Could not download {name} ({e})."))?;
    if r.status().as_u16() >= 300 { return Err(format!("Could not download {name} ({}).", r.status().as_u16())); }
    let (mut f, mut h, mut b, mut n) = (fs::File::create(to).map_err(|e| e.to_string())?, Sha256::new(), vec![0; 1 << 16], 0u64);
    let mut body = r.body_mut().as_reader();
    loop {
        let k = body.read(&mut b).map_err(|e| format!("Could not download {name} ({e})."))?;
        if k == 0 { break; }
        n += k as u64;
        if n > 1 << 30 { return Err(format!("{name} download is too large.")); }
        h.update(&b[..k]);
        f.write_all(&b[..k]).map_err(|e| e.to_string())?;
    }
    if sha.is_some_and(|s| s != hex(&h.finalize())) { return Err(format!("Downloaded {name} failed its SHA-256 check.")); }
    Ok(())
}
fn unpack(url: &str, dir: &Path, exe: &Path, name: &str) -> Res<()> {
    let (file, out) = (show(&dir.join(".archive")), show(dir));
    let l = url.to_lowercase();
    let zip = l.ends_with(".zip");
    let five = Duration::from_secs(300);
    if zip || [".tar.gz", ".tgz", ".tar.bz2"].iter().any(|e| l.ends_with(e)) {
        let tar = run("tar", &["-tf", &file], None, None, five);
        let listing = if tar.ok { tar } else if zip { run("unzip", &["-Z1", &file], None, None, five) } else { tar };
        if !listing.ok { return Err("Could not inspect the downloaded archive.".into()); }
        if !listing.text().lines().map(str::trim).filter(|e| !e.is_empty()).all(|e| e == "./" || segments(e).is_some()) { return Err(format!("Downloaded {name} archive contains unsafe paths.")); }
        let x = run("tar", &["-xf", &file, "-C", &out], None, None, five);
        if !x.ok && !(zip && run("unzip", &["-o", &file, "-d", &out], None, None, five).ok) { return Err(format!("Could not unpack {name}: {}", x.err.trim())); }
        let _ = fs::remove_file(&file);
    } else {
        let to = dir.join(exe);
        fs::create_dir_all(to.parent().unwrap()).and_then(|_| fs::rename(&file, to)).map_err(|e| e.to_string())?;
    }
    let to = dir.join(exe);
    if !to.is_file() { return Err(format!("Downloaded {name} archive did not contain {}.", exe.display())); }
    crate::sys::set_mode(&to, 0o755).map_err(|e| e.to_string())
}

pub struct Launch { pub file: String, pub args: Vec<String>, pub env: Vec<(String, String)> }
/// How to start the agent for a chat, installing it first if need be.
pub fn launch(v: &Value, id: &str, env: &Env, install: bool) -> Res<Launch> {
    let s = settings(v, id);
    let extra = v["args"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|a| !a.is_empty()).map(str::to_owned);
    let mut r = inspect_now(&s, env, false);
    if r["status"] == "unprepared" && install { r = prepare(v, env, &|_| {})?; }
    let id = &s.agent;
    match r["status"].as_str().unwrap_or("") {
        "ready" => {}
        "unconfigured" if s.local => return Err("No local ACP command set.".into()),
        "missing_runner" if s.local => return Err(format!("Local ACP command not found: {}", s.over)),
        "unconfigured" => return Err("No ACP agent selected.".into()),
        "not_found" => return Err(format!("ACP agent not found in the registry: {id}")),
        "unsupported" => return Err(format!("ACP agent has no distribution for this platform: {id}")),
        "missing_runner" => return Err(format!("ACP agent needs {} on PATH: {id}", r["runner"].as_str().unwrap_or("a package runner"))),
        "unprepared" => return Err(format!("ACP agent is not installed yet: {id}")),
        _ => return Err(r["error"].as_str().unwrap_or("The ACP Registry could not be read.").into()),
    }
    let file = r["path"].as_str().unwrap().to_owned();
    if s.local { return Ok(Launch { file, args: extra.collect(), env: vec![] }); }
    let i = index(false)?;
    let d = i.iter().find(|a| a["id"] == id.as_str()).and_then(|a| distribution(a, s.preference, !s.over.is_empty())).ok_or_else(|| format!("ACP agent has no distribution for this platform: {id}"))?;
    let mut args = if r["local"] == true { vec![] } else { runner_args(&d) };
    args.extend(d.e["args"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(str::to_owned)));
    args.extend(extra);
    Ok(Launch { file, args, env: d.e["env"].as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").into())).collect() })
}
fn runner_args(d: &Dist) -> Vec<String> { let p = || d.e["package"].as_str().unwrap_or("").to_owned(); match d.kind { "npx" => vec!["-y".into(), p()], "uvx" => vec![p()], _ => vec![] } }

/// (command, description) rows of a CLI's --help.
fn help_commands(text: &str, program: &str, prefix: &[&str]) -> Vec<(String, String)> {
    re!(HEADER, r"^\s*([A-Za-z][A-Za-z ]*):\s*$");
    re!(ROW, r"^\s{2,}(\S(?:.*?\S)?)\s{2,}(\S.*)$");
    re!(WORD, r"(?i)^[a-z][a-z0-9-]*$");
    let (mut rows, mut section): (Vec<(Vec<String>, String)>, Option<String>) = (vec![], None);
    for l in text.lines().map(str::trim_end) {
        if let Some(h) = HEADER.captures(l) { section = Some(h[1].to_lowercase()); continue; }
        if section.as_ref().is_some_and(|s| !s.split(' ').any(|w| w == "command" || w == "commands")) { continue; }
        let Some(m) = ROW.captures(l).filter(|m| !m[1].starts_with('-')) else { continue };
        let t: Vec<String> = m[1].split_whitespace().filter(|t| WORD.is_match(t)).map(str::to_lowercase).collect();
        if !t.is_empty() { rows.push((t, m[2].into())); }
    }
    let Some(first) = rows.first().map(|r| r.0[0].clone()) else { return vec![] };
    let prog = crate::sys::program(program).to_lowercase();
    let all = |t: &str| rows.iter().all(|r| r.0[0] == t);
    // Some CLIs print every command with their own name ("kilo auth").
    if all(&prog) || (prefix.is_empty() && all(&first)) { for r in &mut rows { r.0.remove(0); } }
    rows.into_iter().filter_map(|(t, d)| { let t = if prefix.is_empty() { &t[..] } else { t.strip_prefix(prefix.iter().map(|p| p.to_string()).collect::<Vec<_>>().as_slice())? }; Some((t.first()?.clone(), d)) }).collect()
}
fn login_args(file: &str, prefix: &[&str], env: &Env) -> Option<Vec<String>> {
    let is_login = |c: &(String, String)| matches!(c.0.as_str(), "login" | "signin" | "sign-in" | "log-in");
    let top = help_commands(&help(file, prefix, env), file, &[]);
    if let Some(c) = top.iter().find(|c| is_login(c)) { return Some(vec![c.0.clone()]); }
    if let Some(a) = top.iter().find(|c| matches!(c.0.as_str(), "auth" | "authentication" | "account" | "accounts" | "oauth")) {
        let mut p = prefix.to_vec();
        p.push(&a.0);
        let sub = help_commands(&help(file, &p, env), file, &[&a.0]);
        return Some(sub.iter().find(|c| is_login(c)).map_or(vec![a.0.clone()], |l| vec![a.0.clone(), l.0.clone()]));
    }
    re!(HINT, r"(?i)\b(?:log ?in|sign ?in|authenticate|authentication)\b");
    top.iter().find(|c| HINT.is_match(&c.1) && !matches!(c.0.as_str(), "status" | "list" | "show" | "logout" | "whoami" | "version" | "help")).map(|c| vec![c.0.clone()])
}
/// The command that opens this provider's own sign-in in a terminal, read from its help.
pub fn login(v: &Value, env: &Env) -> Value {
    let s = settings(v, "");
    let r = inspect_now(&s, env, false);
    let (Some(file), true) = (r["path"].as_str(), r["status"] == "ready") else { return Value::Null };
    let prefix = if s.local || !s.over.is_empty() || r["local"] == true { vec![] } else { cached().and_then(|i| distribution(i.iter().find(|a| a["id"] == s.agent.as_str())?, s.preference, false)).map(|d| runner_args(&d)).unwrap_or_default() };
    let p: Vec<&str> = prefix.iter().map(String::as_str).collect();
    login_args(file, &p, env).map_or(Value::Null, |a| { let args = [prefix.clone(), a].concat(); json!({ "file": file, "args": args }) })
}
/// Only the registry's own SVG logos, for the dialog to draw inline.
pub fn icon(u: &str) -> Value {
    let ok = url::Url::parse(u).is_ok_and(|u| u.scheme() == "https" && u.host_str() == Some("cdn.agentclientprotocol.com") && u.path().ends_with(".svg"));
    ok.then(|| net::get(u, &[], 10, 256 * 1024 + 1)).flatten().filter(|p| p.status < 300 && p.body.len() <= 256 * 1024).and_then(|p| String::from_utf8(p.body).ok()).filter(|t| t.contains("<svg")).into()
}
/// Arguments that make an agent's own terminal UI resume a chat's session, as far as its --help knows them.
pub fn resume_args(file: &str, r: &Value, env: &Env) -> Vec<String> {
    let h = help(file, &[], env);
    let flag = |l: &[&'static str]| l.iter().find(|f| Regex::new(&format!(r"(?m)(?:^|[\s,]){f}\b")).unwrap().is_match(&h)).copied();
    let set = |k: &str| r[k].as_str().filter(|v| !v.is_empty() && *v != "default");
    let mut a: Vec<String> = vec![];
    if let (Some(f), Some(v)) = (flag(&["--model"]), set("model")) { a.extend([f.into(), v.into()]); }
    if let (Some(f), Some(v)) = (flag(&["--effort", "--reasoning-effort"]), set("effort")) { a.extend([f.into(), v.into()]); }
    if let (Some(f), true) = (flag(&["--auto", "--dangerously-skip-permissions"]), r["access"] == "full") { a.push(f.into()); }
    if let (Some(f), Some(v)) = (flag(&["--session", "--resume", "--conversation"]), r["sessionId"].as_str().filter(|v| !v.is_empty())) { a.extend([f.into(), v.into()]); }
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] // the original's own cases (acp-registry.js)
    fn registry_rules() {
        let i = normalize_index(&json!({"agents":[
            {"id":"kilo","name":"Kilo","version":"1.2.3","description":"The open source coding agent","authors":["Kilo Code"],"distribution":{"binary":{"linux-x86_64":{"archive":"https://example.com/kilo.tar.gz","cmd":"./kilo","args":["acp"]}},"npx":{"package":"@kilocode/cli@1.2.3","args":["acp"]}}},
            {"id":"zed-acp","name":"Zed","version":"2.0.0","description":"Editor agent","distribution":{"uvx":{"package":"zed-acp@2.0.0"}}},
            {"id":"bad id","name":"","version":"..","description":5,"distribution":{}}]})).unwrap();
        assert_eq!(i.len(), 2);
        assert_eq!((rank(&i[0], "kilo"), rank(&i[0], "kil"), rank(&i[0], "coding"), rank(&i[0], "missing")), (Some(0), Some(10), Some(50), None));
        assert_eq!(search_in(&i, "")[1]["id"], "zed-acp");
        assert_eq!(distribution(&i[0], "npx", false).unwrap().e["package"], "@kilocode/cli@1.2.3");
        assert!(distribution(&i[1], "binary", false).is_none());
        assert_eq!(segments("./bin/kilo.exe").unwrap(), Path::new("bin/kilo.exe"));
        assert!(segments("../evil").is_none() && segments("/abs").is_none() && segments("C:\\x").is_none());
        assert!(help_knows("Commands:\n  kilo acp   start the ACP server", &json!(["acp"]), "kilo") && !help_knows("  --experimental-acp", &json!(["acp"]), "x"));
        let h = "Commands:\n  kilo auth     manage credentials\n  kilo run      go\nOptions:\n  login   not a command\n";
        assert_eq!(help_commands(h, "/usr/bin/kilo", &[]).iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["auth", "run"]);
        assert_eq!(help_commands("Commands:\n  kilo auth login   sign in\n", "kilo", &["auth"])[0].0, "login");
    }
}
