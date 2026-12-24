//! Project threads: the agents' own transcripts, joined into one history per thread, with TerminalVibe's copy of it in
//! ~/.terminalvibe/threads/<id>/ (thread.json, history.json, preview.json, handoff.xml, images/, attachments/).
use crate::transcript::*;
use crate::util::*;
use crate::{config, context::claude_dir, files, procs, providers};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::hash::{Hash, Hasher};
use crate::sys::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

const PREVIEW_ITEMS: usize = 100;
type Items = Arc<Vec<Item>>;

// ── One session's history ──
#[derive(Default)]
struct Read { id: Option<String>, items: Vec<Item>, ctx: Option<Value>, model: Option<String>, turn: Option<Value>, unsupported: bool, src: Option<Value> }
fn is_id(s: &str) -> bool { (8..=64).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') }
fn edit(items: &mut [Item], i: usize) -> &mut Value { Arc::make_mut(&mut items[i]) }
fn file_stamp(p: &Path) -> Value { match p.metadata() { Ok(m) => json!({ "path": p, "size": m.len(), "mtimeMs": num(mtime(&m)) }), Err(_) => json!({ "path": p, "size": -1, "mtimeMs": 0 }) } }
fn dir_stamp(p: &Path) -> Value { json!({ "path": p, "dir": true, "mtimeMs": p.metadata().map_or(json!(-1), |m| num(mtime(&m))) }) }
/// The latest step of another session, for the row of the call that started it.
fn latest(all: &[Item]) -> Value {
    if all.len() < 2 { return Value::Null; } // the first is the prompt
    let x = &all[all.len() - 1];
    let mut o = Map::new();
    for k in ["role", "name", "summary"] { if let Some(v) = x.get(k) { o.insert(k.into(), v.clone()); } }
    if let Some(t) = x["text"].as_str() { o.insert("text".into(), cut(t, 300).into()); }
    o.insert("ts".into(), x["ts"].clone());
    o.insert("steps".into(), all.len().into());
    Value::Object(o)
}
fn running(i: &Value) -> bool { i["bg"]["status"] == "running" }

/// Files found missing are not looked for again for 10 s, unless their folder changed.
type Miss = LazyLock<Mutex<HashMap<String, (Instant, f64)>>>;
fn missed(m: &Miss, key: &str, dir: &Path) -> bool { m.lock().unwrap().get(key).is_some_and(|(at, t)| at.elapsed() < Duration::from_secs(10) && *t == dir.metadata().map_or(-1.0, |m| mtime(&m))) }
fn miss(m: &Miss, key: String, dir: &Path) { let mut m = m.lock().unwrap(); if m.len() > 256 { m.clear(); } m.insert(key, (Instant::now(), dir.metadata().map_or(-1.0, |m| mtime(&m)))); }

static CLAUDE: LazyLock<Mutex<HashMap<String, PathBuf>>> = LazyLock::new(Default::default);
fn project_folder(cwd: &str) -> PathBuf { claude_dir().join("projects").join(show(&resolve(cwd)).chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>()) }
/// The transcript of a Claude session.
pub fn claude_file(id: &str, cwd: Option<&str>) -> Option<PathBuf> {
    static MISSING: Miss = LazyLock::new(Default::default);
    if let Some(p) = CLAUDE.lock().unwrap().get(id).filter(|p| p.exists()) { return Some(p.clone()); }
    let root = claude_dir().join("projects");
    let name = format!("{id}.jsonl");
    let direct = cwd.map(|c| project_folder(c).join(&name)).filter(|p| p.exists());
    let key = format!("{}\0{id}", root.display());
    if direct.is_none() && missed(&MISSING, &key, &root) { return None; }
    let found = direct.or_else(|| std::fs::read_dir(&root).ok()?.flatten().map(|e| e.path().join(&name)).find(|p| p.exists()));
    match &found { Some(p) => { CLAUDE.lock().unwrap().insert(id.into(), p.clone()); } None => miss(&MISSING, key, &root) }
    found
}
/// The newest transcript of a folder since the session started, that no other session claimed.
fn find_claude(cwd: &str, since: f64, exclude: &[String]) -> Option<String> {
    let mut l: Vec<(f64, String, PathBuf)> = std::fs::read_dir(project_folder(cwd)).ok()?.flatten().filter_map(|e| { let id = e.file_name().to_str()?.strip_suffix(".jsonl")?.to_owned(); if exclude.contains(&id) { return None; } Some((mtime(&e.metadata().ok()?), id, e.path())) }).filter(|x| x.0 >= since).collect();
    l.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (_, id, p) = l.into_iter().next()?;
    CLAUDE.lock().unwrap().insert(id.clone(), p);
    Some(id)
}
/// Each subagent keeps its own transcript, and a meta file naming the Agent call that started it.
fn subagents(dir: &Path) -> HashMap<String, (Value, PathBuf)> {
    static SEEN: LazyLock<Mutex<HashMap<PathBuf, (f64, u64, Value)>>> = LazyLock::new(Default::default);
    let mut out = HashMap::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        let Some(base) = p.to_str().and_then(|p| p.strip_suffix(".meta.json")).map(str::to_owned) else { continue };
        let Ok(m) = e.metadata() else { continue };
        let known = SEEN.lock().unwrap().get(&p).filter(|x| x.0 == mtime(&m) && x.1 == m.len()).map(|x| x.2.clone());
        let v = known.unwrap_or_else(|| { let v = config::read_json(&p).unwrap_or_default(); let mut s = SEEN.lock().unwrap(); if s.len() > 512 { s.clear(); } s.insert(p.clone(), (mtime(&m), m.len(), v.clone())); v });
        if let Some(id) = v["toolUseId"].as_str().filter(|i| !i.is_empty()) { out.insert(id.to_owned(), (v.clone(), format!("{base}.jsonl").into())); }
    }
    out
}
fn claude_subagents(items: &mut [Item], dir: &Path) {
    let calls: Vec<usize> = (0..items.len()).filter(|i| items[*i]["agent"].is_object()).collect();
    if calls.is_empty() { return; }
    let metas = subagents(dir);
    for i in calls {
        let Some((m, file)) = items[i]["agent"]["toolUseId"].as_str().and_then(|t| metas.get(t)) else { continue };
        let last = read::<Claude<true>>(file).ok().map(|o| latest(&o.items));
        let a = &mut edit(items, i)["agent"];
        if !truthy(&a["model"]) { a["model"] = m["model"].clone(); }
        if a["status"] == "running" && truthy(&m["finished"]) { a["status"] = "completed".into(); }
        if let Some(l) = last { a["last"] = l; }
    }
}
/// A running background command's latest output: the last lines of the file it is written to.
fn background_tails(items: &mut [Item]) {
    for i in 0..items.len() {
        if !running(&items[i]) { continue; }
        let Some(p) = items[i]["bg"]["file"].as_str().filter(|p| re!(r"/tasks/[\w-]+\.output$|/opencode/shell/\w+/sh_\w+\.out$").is_match(p)).map(str::to_owned) else { continue };
        let Some((size, b)) = tail(Path::new(&p), 6000) else { continue };
        let t = String::from_utf8_lossy(&b);
        let t = if size > b.len() as u64 { t.split_once('\n').map(|x| x.1).filter(|r| !r.is_empty()).unwrap_or(&t) } else { &t };
        let t = re!(r"\x1b\[[0-9;?]*[A-Za-z]").replace_all(t, "");
        let l: Vec<&str> = t.split('\n').collect();
        let bg = &mut edit(items, i)["bg"];
        bg["size"] = size.into();
        bg["tail"] = l[l.len().saturating_sub(40)..].join("\n").into();
        bg["tailSize"] = size.into();
    }
}
/// The size of a file and its last `n` bytes.
pub fn tail(p: &Path, n: u64) -> Option<(u64, Vec<u8>)> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(p).ok()?;
    let size = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(size.saturating_sub(n))).ok()?;
    let mut b = vec![];
    f.take(n).read_to_end(&mut b).ok()?;
    Some((size, b))
}
fn bg_stamps(items: &[Item]) -> impl Iterator<Item = Value> + '_ { items.iter().filter(|x| running(x)).filter_map(|x| Some(file_stamp(Path::new(x["bg"]["file"].as_str().filter(|f| !f.is_empty())?)))) }

fn claude_segment(seg: &Value, exclude: &[String]) -> Read {
    let cwd = seg["cwd"].as_str().filter(|c| !c.is_empty());
    let id = seg["sessionId"].as_str().filter(|s| !s.is_empty()).map(str::to_owned).or_else(|| find_claude(cwd?, f(&seg["since"]), exclude));
    let Some(id) = id.filter(|i| is_id(i)) else { return Read::default() };
    let Some(file) = claude_file(&id, cwd) else { return Read { id: Some(id), ..Default::default() } };
    let dir = file.with_extension("").join("subagents");
    // A subagent's thread: its own transcript, read only.
    if let Some(sub) = seg["subagent"].as_str().filter(|s| !s.is_empty()) {
        let mut items = subagents(&dir).get(sub).and_then(|m| read::<Claude<true>>(&m.1).ok()).unwrap_or_default().items;
        claude_subagents(&mut items, &dir);
        return Read { id: Some(id), items, ..Default::default() };
    }
    let src = [file_stamp(&file), dir_stamp(&dir)]; // before the reading: what is written meanwhile is read next time
    let o = read::<Claude<false>>(&file).unwrap_or_default();
    let mut items = o.items;
    claude_subagents(&mut items, &dir);
    let stamps: Vec<Value> = src.into_iter().chain(bg_stamps(&items)).collect();
    background_tails(&mut items);
    Read { id: Some(id), items, ctx: o.last.map(|l| claude_context(&l, o.session.as_ref())), src: Some(json!({ "files": stamps })), ..Default::default() }
}

/// Codex has no --session-id flag: without a known id, the newest rollout of this folder that started after the session.
fn codex_segment(seg: &Value, exclude: &[String]) -> Read {
    static FILES: LazyLock<Mutex<HashMap<PathBuf, PathBuf>>> = LazyLock::new(Default::default);
    static MISSING: Miss = LazyLock::new(Default::default);
    let root = env_var("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".codex")).join("sessions");
    let id = seg["sessionId"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    let done = |o: Out, file: &Path, stamp: Value| {
        let id = o.id.clone().or(id.clone());
        if let Some(i) = &id { let mut l = FILES.lock().unwrap(); if l.len() > 256 { l.clear(); } l.insert(root.join(i), file.into()); }
        Read { id, items: o.items, ctx: o.ctx, model: o.model, turn: o.turn, src: Some(json!({ "files": [stamp] })), ..Default::default() }
    };
    if let Some(p) = id.as_ref().and_then(|i| FILES.lock().unwrap().get(&root.join(i)).cloned()) { let st = file_stamp(&p); if let Ok(o) = read::<Codex>(&p) { return done(o, &p, st); } }
    let since = f(&seg["since"]);
    let now = now_ms() as f64;
    let day = |ms: f64| { let (y, m, d) = local_day(ms); root.join(format!("{y}/{m:02}/{d:02}")) };
    let today = day(now);
    let key = id.as_ref().map(|i| show(&root.join(i)));
    let none = || Read { id: id.clone(), ..Default::default() };
    if key.as_ref().is_some_and(|k| missed(&MISSING, k, &today)) { return none(); }
    let mut days: Vec<PathBuf> = vec![];
    let mut t = ((if since > 0.0 { since } else { now }) - 86400000.0).max(0.0);
    while t < now { let d = day(t); if days.last() != Some(&d) { days.push(d); } t += 6.0 * 3600000.0; }
    if days.last() != Some(&today) { days.push(today.clone()); }
    // A known session's file lies in the day it started: those days first.
    let mut found: Vec<(f64, PathBuf)> = vec![];
    let (head, rest) = days.split_at(if id.is_some() { days.len().min(3) } else { days.len() });
    for part in [head, rest] {
        for e in part.iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten()) {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if name.ends_with(".jsonl") && id.as_ref().is_none_or(|i| name.contains(i.as_str())) { if let Ok(m) = e.metadata() { found.push((mtime(&m), e.path())); } }
        }
        if !found.is_empty() { break; }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let cwd = resolve(seg["cwd"].as_str().unwrap_or(""));
    for (t, p) in found {
        if id.is_none() && t < since { break; }
        let st = file_stamp(&p);
        let Ok(o) = read::<Codex>(&p) else { continue };
        if id.is_none() && (resolve(o.cwd.as_deref().unwrap_or("")) != cwd || o.id.as_ref().is_some_and(|i| exclude.contains(i))) { continue; }
        return done(o, &p, st);
    }
    if let Some(k) = key { miss(&MISSING, k, &today); }
    none()
}

/// What the chat recorded for an agent whose own history isn't readable.
pub fn acp_file(id: &str) -> PathBuf { config_dir().join("acp").join(format!("{id}.jsonl")) }
pub fn opencode_db() -> PathBuf { env_var("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/share")).join("opencode/opencode.db") }
fn db_stamp(p: &Path) -> Value {
    let Ok(m) = p.metadata() else { return Value::Null };
    let wal = PathBuf::from(format!("{}-wal", p.display())).metadata().map_or(String::new(), |w| format!("{}:{}", w.len(), num(mtime(&w))));
    json!(format!("{}:{}:{}:{wal}", m.ino(), m.len(), num(mtime(&m))))
}
/// OpenCode 2.x run in a terminal: its own database. Without a known id, the session used in this folder since then.
fn opencode_transcript(id: Option<&str>, seg: &Value, exclude: &[String]) -> Read {
    type Seen = HashMap<String, (Value, Option<i64>, Option<String>, Vec<Item>)>;
    static SEEN: LazyLock<Mutex<Seen>> = LazyLock::new(Default::default);
    let file = opencode_db();
    let stamp = db_stamp(&file);
    let src = json!({ "path": file, "stamp": stamp });
    let give = |id: Option<String>, items: Vec<Item>| Read { id, items, src: Some(src.clone()), ..Default::default() };
    if stamp.is_null() { return give(id.map(Into::into), vec![]); }
    let cwd = seg["cwd"].as_str().unwrap_or("");
    let since = f(&seg["since"]);
    let key = match id { Some(i) => format!("{}\0{i}", file.display()), None => format!("{}\0\0{}:{since}:{}", file.display(), show(&resolve(cwd)), exclude.join(",")) };
    let known = SEEN.lock().unwrap().get(&key).cloned();
    if let Some((s, _, i, l)) = &known { if *s == stamp { return give(i.clone(), l.clone()); } }
    let go = || -> rusqlite::Result<(Option<String>, Option<i64>, Vec<Item>)> {
        use rusqlite::{Connection, OpenFlags, OptionalExtension};
        let db = Connection::open_with_flags(&file, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        db.busy_timeout(Duration::from_secs(2))?;
        let (id, used) = match id {
            Some(i) => match db.query_row("SELECT time_updated FROM session_v2 WHERE id = ?", [i], |r| r.get::<_, Option<i64>>(0)).optional()? { Some(t) => (i.to_owned(), t), None => return Ok((Some(i.into()), None, vec![])) },
            None => {
                let mut q = db.prepare("SELECT id, time_updated FROM session_v2 WHERE directory = ? AND parent_id IS NULL AND time_updated >= ? ORDER BY time_updated DESC")?;
                let l = q.query_map((show(&resolve(cwd)), since as i64), |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))?.collect::<Result<Vec<_>, _>>()?;
                match l.into_iter().find(|x| !exclude.contains(&x.0)) { Some(x) => x, None => return Ok((None, None, vec![])) }
            }
        };
        if let Some((_, t, i, l)) = &known { if t.is_some() && *t == used && i.as_deref() == Some(&id) { return Ok((Some(id), used, l.clone())); } }
        let mut p = Acp::default();
        let mut q = db.prepare("SELECT type, time_created, data FROM session_message WHERE session_id = ? AND type IN ('user', 'assistant') ORDER BY seq")?;
        let mut rows = q.query([&id])?;
        while let Some(r) = rows.next()? {
            let Ok(d) = serde_json::from_str::<Value>(&r.get::<_, String>(2)?) else { continue };
            let ts = iso(r.get::<_, i64>(1)? as f64);
            if r.get::<_, String>(0)? == "user" { p.row(json!({ "role": "user", "text": d["text"], "ts": ts })); continue; }
            for part in d["content"].as_array().into_iter().flatten() {
                match part["type"].as_str().unwrap_or("") {
                    "text" => p.row(json!({ "role": "assistant", "text": part["text"], "ts": ts })),
                    "reasoning" => p.row(json!({ "role": "thinking", "text": part["text"], "ts": ts })),
                    "tool" => {
                        let (s, name) = (&part["state"], part["name"].as_str().unwrap_or(""));
                        let failed = s["status"] == "error";
                        let out = s["content"].as_array().into_iter().flatten().map(|c| c["text"].as_str().unwrap_or("")).collect::<Vec<_>>().join("\n");
                        let mut i = json!({ "role": "tool", "name": name, "summary": tool_summary(&s["input"]), "detail": tool_detail(&s["input"]), "ts": ts });
                        if is_delegate(name) { i["input"] = json_input(&s["input"]); }
                        if !out.is_empty() { i["output"] = out.into(); }
                        if failed { i["error"] = true.into(); } else if let Some(x) = opencode_files(name, &s["input"], &s["metadata"], cwd) { i["files"] = x; }
                        p.row(i);
                    }
                    _ => {}
                }
            }
        }
        Ok((Some(id), used, p.out().items))
    };
    match go() {
        Ok((id, used, items)) => { if id.is_some() { let mut s = SEEN.lock().unwrap(); if s.len() >= 64 { s.clear(); } s.insert(key, (stamp, used, id.clone(), items.clone())); } give(id, items) }
        Err(e) => { eprintln!("[threads] opencode history: {e}"); Read { id: id.map(Into::into), ..Default::default() } }
    }
}
fn acp_segment(seg: &Value, exclude: &[String]) -> Read {
    let known = seg["sessionId"].as_str().filter(|s| is_id(s));
    let own = (seg["harness"] == "opencode").then(|| opencode_transcript(known, seg, exclude));
    let Some(id) = known.map(str::to_owned).or_else(|| own.as_ref()?.id.clone()) else { return Read { unsupported: own.is_none(), ..Default::default() } };
    let agy = (seg["harness"] == "antigravity").then(|| home().join(".gemini/antigravity-cli/brain").join(&id).join(".system_generated/logs/transcript.jsonl"));
    let file = acp_file(&id);
    let mut stamps = vec![file_stamp(&file)];
    let agy = agy.map(|p| { stamps.push(file_stamp(&p)); read::<Agy>(&p).unwrap_or_default() }).filter(|a| a.ctx.is_some());
    let there = stamps[0]["size"] != -1;
    let o = if there { read::<Acp>(&file).unwrap_or_default() } else { Out::default() };
    let mut items = o.items;
    stamps.extend(bg_stamps(&items));
    background_tails(&mut items);
    let mut src = json!({ "v": 2, "files": stamps });
    let mut ctx = agy.and_then(|a| a.ctx);
    if let Some(own) = own {
        src["db"] = own.src.unwrap_or_default();
        // A terminal session continued in the chat: what was said before the chat started recording comes first. Where
        // both have the first prompts, the copies the recording starts with are dropped from the database's side.
        match items.first().and_then(|i| i["ts"].as_str()).and_then(time) {
            Some(from) => {
                let mut pre: Vec<Item> = own.items.into_iter().filter(|x| x["ts"].as_str().and_then(time).is_some_and(|t| t < from)).collect();
                let same = |a: &Value, b: &Value| {
                    let (Some(x), Some(y)) = (a["text"].as_str(), b["text"].as_str()) else { return false };
                    let (x, y) = (x.trim(), y.trim());
                    a["role"] == b["role"] && (x == y || (x.len().min(y.len()) >= 20 && (x.contains(y) || y.contains(x))))
                };
                let k = (1..=pre.len().min(items.len()).min(25)).rev().find(|k| pre[pre.len() - k..].iter().zip(&items).all(|(a, b)| same(a, b))).unwrap_or(0);
                pre.truncate(pre.len() - k);
                pre.append(&mut items);
                items = pre;
            }
            None if !there => items = own.items,
            None => {}
        }
    }
    // A subagent (OpenCode's task tool) has its own recording: the row shows its latest step.
    for i in 0..items.len() {
        let Some(p) = items[i]["agent"]["sessionId"].as_str().filter(|s| is_id(s)).map(acp_file) else { continue };
        if let Ok(o) = read::<Acp>(&p) { edit(&mut items, i)["agent"]["last"] = latest(&o.items); }
    }
    match (&mut ctx, o.ctx) {
        (Some(c), a) => {
            let max = a.as_ref().map(|a| f(&a["max"])).filter(|m| *m > 0.0).unwrap_or(o.max);
            if max > 0.0 { c["max"] = num(max); }
            if let Some(cost) = a.map(|a| a["session"]["cost"].clone()).filter(|c| !c.is_null()) { c["session"]["cost"] = cost; }
        }
        (c, a) => *c = a,
    }
    let model = ctx.as_ref().and_then(|c| c["model"].as_str()).map(Into::into);
    Read { id: Some(id), items, ctx, model, src: Some(src), ..Default::default() }
}
fn read_segment(seg: &Value, exclude: &[String]) -> Read {
    let h = seg["harness"].as_str().unwrap_or("");
    let mut r = match h {
        "claude" => claude_segment(seg, exclude),
        "codex" => codex_segment(seg, exclude),
        // An added ACP provider records its chat as Antigravity's sessions do.
        _ if ["antigravity", "opencode", "zcode"].contains(&h) || truthy(&providers::load()[h]["source"]) => acp_segment(seg, exclude),
        _ => Read { unsupported: true, ..Default::default() },
    };
    delegated(&mut r.items);
    if r.items.iter().any(|x| (running(x) && !truthy(&x["bg"]["file"])) || x["agent"]["status"] == "running") { r.src = None; }
    r
}

// ── delegate_task: a subagent on another harness ──
// Its run file (~/.terminalvibe/subagents/<key>.json) names the session it runs in: that session is its thread.
pub fn delegate_key(harness: &str, prompt: &str) -> String { use sha1::Digest; hex(&sha1::Sha1::digest(format!("{harness}\0{prompt}")))[..20].into() }
pub fn delegate_harness(h: &str) -> Option<&'static str> { match re!(r"[\s_]+").replace_all(&h.trim().to_lowercase(), "-").as_ref() { "codex" => Some("codex"), "claude" | "claude-code" => Some("claude"), "opencode" | "open-code" => Some("opencode"), _ => None } }
fn harness_name(h: &str) -> &str { match h { "codex" => "Codex", "claude" => "Claude Code", _ => "OpenCode" } }
fn delegated(items: &mut [Item]) {
    let mut calls: Vec<(usize, Value, String)> = vec![];
    for i in 0..items.len() {
        let x = &items[i];
        if x["role"] != "tool" || !x["name"].as_str().is_some_and(is_delegate) { continue; }
        let mut input = json_input(&x["input"]);
        if let Some(h) = input["harness"].as_str().and_then(delegate_harness) { input["harness"] = h.into(); }
        edit(items, i)["input"] = input.clone();
        if let (Some(h @ ("codex" | "claude" | "opencode")), Some(p)) = (input["harness"].as_str(), input["prompt"].as_str()) { let k = delegate_key(h, p.trim()); calls.push((i, input, k)); }
    }
    if calls.is_empty() { return; }
    let dir = config_dir().join("subagents");
    let keys: HashSet<&str> = calls.iter().map(|c| &*c.2).collect();
    let mut runs: HashMap<String, Vec<Value>> = HashMap::new();
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let n = e.file_name();
        let Some((k, _)) = n.to_str().filter(|n| n.ends_with(".json")).and_then(|n| n.split_once('.')) else { continue };
        if keys.contains(k) { if let Some(r) = config::read_json(&e.path()).filter(Value::is_object) { runs.entry(k.into()).or_default().push(r); } }
    }
    for l in runs.values_mut() { l.sort_by(|a, b| f(&a["startedAt"]).total_cmp(&f(&b["startedAt"]))); }
    // A finished call names its session in its result: that run. One still running: the earliest run started after it
    // that no other call has, the one with its model first.
    let session = |i: usize| re!(r"^\[[^\]\n]+ session ([^\s\]·]+)[^\]\n]*\]\n").captures(items[i]["output"].as_str()?).map(|c| c[1].to_owned());
    let trimmed = |v: &Value| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    let sids: Vec<Option<String>> = calls.iter().map(|c| session(c.0)).collect();
    let mut claimed: HashSet<(&str, usize)> = HashSet::new();
    let mut pick: Vec<Option<Value>> = vec![None; calls.len()];
    for named in [true, false] {
        for (n, (i, input, key)) in calls.iter().enumerate() {
            let Some(l) = runs.get(key) else { continue };
            if pick[n].is_some() || sids[n].is_some() != named { continue; }
            let free = |x: &usize| !claimed.contains(&(&**key, *x));
            let at = if named { (0..l.len()).filter(free).find(|x| l[*x]["sessionId"].as_str() == sids[n].as_deref()) } else {
                let from = items[*i]["ts"].as_str().and_then(time).unwrap_or(0.0) - 5000.0;
                let pool: Vec<usize> = (0..l.len()).filter(free).filter(|x| f(&l[*x]["startedAt"]) >= from).collect();
                let want = trimmed(&input["model"]);
                pool.iter().copied().find(|x| trimmed(&l[*x]["model"]) == want).or(pool.first().copied())
            };
            if let Some(x) = at { claimed.insert((key, x)); pick[n] = Some(l[x].clone()); }
        }
    }
    let mut seen: HashMap<String, u32> = HashMap::new();
    for (n, (i, input, key)) in calls.iter().enumerate() {
        let (harness, run, sid) = (input["harness"].as_str().unwrap(), pick[n].as_ref(), &sids[n]);
        let at = items[*i]["ts"].as_str().and_then(time);
        // One id per call: parallel calls in one message share a time (and a prompt).
        let base = format!("tv-{key}-{}", num(at.filter(|t| *t != 0.0).unwrap_or(n as f64)));
        let count = seen.entry(base.clone()).and_modify(|c| *c += 1).or_insert(1);
        let id = if *count > 1 { format!("{base}-{count}") } else { base };
        // The report, without its session line and run footer.
        let mut out = items[*i]["output"].as_str().map(|o| { let o = re!(r"^\[[^\]\n]+ session [^\]\n]+\]\n").replace(o, ""); re!(r"\n\[terminalvibe subagent [^\]\n]+\]\s*$").replace(&o, "").into_owned() });
        let gone = |r: &Value| !r["pid"].as_i64().is_some_and(|p| p > 1 && procs::alive(p as i32));
        let status = run.map(|r| if r["status"] == "running" && gone(r) { "stopped" } else { r["status"].as_str().unwrap_or("") });
        let started = out.as_ref().is_some_and(|o| re!(r"^\[terminalvibe subagent [^\]\n]+ started\]").is_match(o));
        if let (Some(r), Some(st)) = (run, status) {
            let failed = || format!("The subagent failed: {}", r["error"].as_str().filter(|e| !e.is_empty()).unwrap_or("failed"));
            // A background call returned at once with a marker: its report is the run file's.
            if started || (out.is_none() && matches!(st, "completed" | "failed")) { out = match st { "completed" => Some(text(&r["report"])), "failed" => Some(failed()), "stopped" => Some("The subagent failed: Stopped".into()), _ => None }; }
        }
        let bad = out.as_ref().is_some_and(|o| o.starts_with("The subagent failed:"));
        let stopped = out.as_ref().is_some_and(|o| o.strip_prefix("The subagent failed: Stopped").is_some_and(|r| !r.starts_with(|c: char| c.is_alphanumeric())));
        let state = if stopped { "stopped" } else { match status {
            Some("running") => "running", Some("completed") => "completed", Some("stopped") if out.is_some() && !started => "failed", Some("stopped") => "stopped", Some(_) => "failed",
            None if truthy(&items[*i]["error"]) || bad => "failed", None if out.is_some() => "completed", None => "running",
        } };
        let r = run.unwrap_or(&Value::Null);
        let sid = r["sessionId"].as_str().map(str::to_owned).filter(|s| !s.is_empty()).or(sid.clone());
        let since = if f(&r["startedAt"]) > 0.0 { r["startedAt"].clone() } else { at.map_or(Value::Null, num) };
        let mut a = json!({ "toolUseId": id, "harness": harness, "sessionId": sid, "type": harness_name(harness), "description": text(&input["description"]), "prompt": input["prompt"],
            "model": trimmed(&input["model"]).or(trimmed(&r["model"])), "since": since, "status": state,
            "ms": if f(&r["endedAt"]) > 0.0 && f(&r["startedAt"]) > 0.0 { num(f(&r["endedAt"]) - f(&r["startedAt"])) } else { Value::Null }, "last": null });
        if let Some(s) = sid {
            let c = read_segment(&json!({ "harness": harness, "sessionId": s, "since": since }), &[]);
            a["last"] = latest(&c.items);
            if a["model"].is_null() { a["model"] = c.model.map(Into::into).or(c.ctx.map(|c| c["model"].clone())).unwrap_or_default(); }
        }
        let x = edit(items, *i).as_object_mut().unwrap();
        match out { Some(o) => { x.insert("output".into(), o.into()); } None => { x.shift_remove("output"); } }
        x.insert("agent".into(), a);
    }
}

// ── Thread folders ──
fn thread_dir(id: &str) -> Res<PathBuf> { if (1..=64).contains(&id.len()) && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') { Ok(config_dir().join("threads").join(id)) } else { Err("Invalid thread id".into()) } }
/// Composer attachments stay with the thread, so draft and transcript paths outlive a cleaned temp folder.
pub fn save_attachment(id: &str, name: &Value, bytes: &Value) -> Res<Value> {
    use crate::sys::fs::DirBuilderExt;
    let root = thread_dir(id)?.join("attachments");
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&root).map_err(|e| e.to_string())?;
    files::save_dropped(name, bytes, &root)
}
/// Pasted pictures become files in the thread's folder: the panel and the handoff get paths, not base64.
fn save_images(dir: &Path, items: &mut [Item]) {
    static SAVED: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Default::default);
    for i in 0..items.len() {
        let Some(l) = items[i]["images"].as_array().filter(|l| l.iter().any(Value::is_object)) else { continue };
        let paths: Vec<Value> = l.iter().filter_map(|im| {
            if im.is_string() { return Some(im.clone()); }
            let p = dir.join("images").join(im["name"].as_str()?);
            if !SAVED.lock().unwrap().contains(&p) {
                if !p.exists() { std::fs::create_dir_all(p.parent()?).ok()?; std::fs::write(&p, unb64(im["data"].as_str()?)?).ok()?; } // a failed save drops the preview, never the history
                SAVED.lock().unwrap().insert(p.clone());
            }
            Some(json!(p))
        }).collect();
        // Not a change of the item itself: a copy without the pixels.
        let mut m = Map::new();
        for (k, v) in items[i].as_object().unwrap() { m.insert(k.clone(), if k == "images" { Value::Null } else { v.clone() }); }
        m["images"] = paths.into();
        items[i] = Arc::new(Value::Object(m));
    }
}
/// A session of a thread: what is known of it, and its items.
#[derive(Clone, Default)]
pub struct Seg { pub meta: Map<String, Value>, pub items: Items }
fn since_key(m: &Value) -> String { m.as_f64().map_or_else(|| text(m), |n| num(n).to_string()) }
fn seg_key(harness: &Value, since: &Value) -> String { format!("{}:{}", text(harness), since_key(since)) }
fn same(a: &Items, b: &Items) -> bool { Arc::ptr_eq(a, b) || (a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| Arc::ptr_eq(a, b) || a == b)) }
fn write_seg(o: &mut String, m: &Map<String, Value>, items: &[Item], skip: &[&str]) {
    o.push('{');
    for (k, v) in m { if !skip.contains(&&**k) { let _ = write!(o, "{}:{v},", json!(k)); } }
    o.push_str("\"items\":[");
    for (i, it) in items.iter().enumerate() { if i > 0 { o.push(','); } let _ = write!(o, "{it}"); }
    o.push_str("]}");
}
fn segs_json(l: &[Seg], skip: &[&str]) -> String { let mut o = String::from("["); for (i, s) in l.iter().enumerate() { if i > 0 { o.push(','); } write_seg(&mut o, &s.meta, &s.items, skip); } o.push(']'); o }

#[derive(Clone, Default)]
struct Saved { stamp: String, size: u64, segs: Arc<Vec<Seg>>, sources: Value, hash: u64 }
struct Written { metadata: String, items: Vec<Items>, hash: u64, at: u64 }
struct Latest { rev: u64, key: String, about: String, segs: Vec<Seg>, shape: String, since: u64, track: Vec<Vec<u64>> }
/// What is remembered of the threads read lately, the oldest dropped first.
struct Recent<T> { l: Vec<(PathBuf, T)>, most: usize }
impl<T> Recent<T> {
    const fn new(most: usize) -> Self { Recent { l: vec![], most } }
    fn get(&mut self, k: &Path) -> Option<&T> { let i = self.l.iter().position(|x| x.0 == k)?; let x = self.l.remove(i); self.l.push(x); self.l.last().map(|x| &x.1) }
    fn put(&mut self, k: &Path, v: T) { self.forget(k); if self.l.len() >= self.most { self.l.remove(0); } self.l.push((k.into(), v)); }
    fn forget(&mut self, k: &Path) { self.l.retain(|x| x.0 != k); }
}
static SAVED: Mutex<Recent<Saved>> = Mutex::new(Recent::new(8));
static WRITTEN: Mutex<Recent<Written>> = Mutex::new(Recent::new(8));
static LATEST: Mutex<Recent<Latest>> = Mutex::new(Recent::new(8));
fn hash(b: &[u8]) -> u64 { let mut h = std::hash::DefaultHasher::new(); b.hash(&mut h); h.finish() }
fn history_stamp(dir: &Path) -> Option<(String, u64)> { let m = dir.join("history.json").metadata().ok()?; Some((format!("{}:{}:{}:{}.{}", m.ino(), m.len(), mtime(&m), m.ctime(), m.ctime_nsec()), m.len())) }
fn keep_saved(dir: &Path, s: Saved) {
    let mut c = SAVED.lock().unwrap();
    c.put(dir, s);
    while c.l.len() > 1 && c.l.iter().map(|x| x.1.size).sum::<u64>() > 16 << 20 { c.l.remove(0); }
}
fn parse_saved(raw: &[u8]) -> Option<(Vec<Seg>, Value)> {
    let mut d: Value = serde_json::from_slice(raw).ok()?;
    // Valid JSON of the wrong shape must not poison every later read.
    let segs = d["segments"].as_array_mut().map(std::mem::take).unwrap_or_default().into_iter().filter_map(|s| match s { Value::Object(mut m) => { let items = match m.shift_remove("items") { Some(Value::Array(a)) => a.into_iter().map(Arc::new).collect(), _ => vec![] }; Some(Seg { meta: m, items: Arc::new(items) }) } _ => None }).collect();
    Some((segs, d["sources"].take()))
}
fn saved(dir: &Path) -> Saved {
    let Some((stamp, size)) = history_stamp(dir) else { SAVED.lock().unwrap().forget(dir); return Saved::default() };
    if let Some(s) = SAVED.lock().unwrap().get(dir).filter(|s| s.stamp == stamp) { return s.clone(); }
    let Some((raw, (segs, sources))) = std::fs::read(dir.join("history.json")).ok().and_then(|r| { let p = parse_saved(&r)?; Some((r, p)) }) else { SAVED.lock().unwrap().forget(dir); return Saved::default() };
    let s = Saved { stamp, size, segs: Arc::new(segs), sources, hash: hash(&raw) };
    keep_saved(dir, s.clone());
    s
}
/// Has nothing a saved session was read from changed since?
fn unchanged(src: &Value, old: &Seg) -> bool {
    if !src.is_object() || old.items.is_empty() || old.items.iter().any(|x| (running(x) && !truthy(&x["bg"]["file"])) || x["agent"]["status"] == "running") { return false; }
    src["files"].as_array().into_iter().flatten().all(|x| {
        let p = Path::new(x["path"].as_str().unwrap_or(""));
        let now = if x["dir"] == true { dir_stamp(p) } else { file_stamp(p) };
        f(&now["mtimeMs"]) == f(&x["mtimeMs"]) && f(&now["size"]) == f(&x["size"])
    }) && (!src["db"].is_object() || (src["v"] == 2 && db_stamp(Path::new(src["db"]["path"].as_str().unwrap_or(""))) == src["db"]["stamp"]))
}
fn latest_items(segs: &[Seg], mut budget: usize) -> Vec<Seg> {
    let mut out = segs.to_vec();
    for s in out.iter_mut().rev() {
        if s.items.len() > budget { let n = s.items.len() - budget; s.meta.insert("trimmed".into(), n.into()); s.items = Arc::new(s.items[n..].to_vec()); }
        budget -= s.items.len();
    }
    out
}
fn preview_json(segs: &[Seg]) -> Option<String> {
    if segs.iter().all(|s| s.items.is_empty()) { return None; }
    let mut l = latest_items(segs, PREVIEW_ITEMS);
    for s in &mut l { let t = s.meta.get("trimmed").cloned().unwrap_or(json!(0)); s.meta.insert("previewOffset".into(), t); }
    Some(segs_json(&l, &[]))
}

/// One sync or delete at a time per thread folder: a delete during a sync must not have the folder written again.
fn lock_dir(dir: &Path) -> Arc<Mutex<()>> {
    static L: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = LazyLock::new(Default::default);
    let mut l = L.lock().unwrap();
    if l.len() > 64 { l.retain(|_, v| Arc::strong_count(v) > 1); }
    l.entry(dir.into()).or_default().clone()
}
/// The chat's 1 s refresh writes the saved copy at most this often while a reply streams: it is a copy of the
/// transcripts, megabytes long. Everything else (opening, handoff, fork, search) writes right away.
const SAVE_EVERY: u64 = 10_000;
static LATE: LazyLock<Mutex<HashMap<PathBuf, Value>>> = LazyLock::new(Default::default);
fn save_later(dir: &Path, meta: &Value) {
    if LATE.lock().unwrap().insert(dir.into(), meta.clone()).is_some() { return; }
    let dir = dir.to_owned();
    std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(SAVE_EVERY)); let m = LATE.lock().unwrap().remove(&dir); if let Some(m) = m { let _ = sync(&m, false); } });
}
/// Write what is still waiting to be written.
pub fn flush() { let l: Vec<Value> = LATE.lock().unwrap().drain().map(|x| x.1).collect(); for m in l { let _ = sync(&m, false); } }

/// Refresh a thread's folder from the agents' transcripts and give its full history. A session whose transcript is gone
/// keeps the copy saved earlier.
fn sync(meta: &Value, polled: bool) -> Res<Vec<Seg>> {
    let dir = thread_dir(meta["id"].as_str().unwrap_or(""))?;
    let l = lock_dir(&dir);
    let _l = l.lock().unwrap_or_else(|e| e.into_inner());
    let all = meta["segments"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let segs = &all[all.len().saturating_sub(20)..];
    let old = saved(&dir);
    let of = |s: &Value| old.segs.iter().find(|o| seg_key(&o.meta.get("harness").cloned().unwrap_or_default(), &o.meta.get("since").cloned().unwrap_or_default()) == seg_key(&s["harness"], &s["since"]));
    let mut claimed: Vec<String> = segs.iter().filter_map(|s| s["sessionId"].as_str().filter(|s| !s.is_empty()).map(Into::into)).collect();
    enum Got { Reused, New(Read) }
    let one = |s: &Value, claimed: &[String]| { let mut r = read_segment(s, claimed); save_images(&dir, &mut r.items); r };
    // Sessions with a known id don't depend on each other.
    let mut got: Vec<Option<Got>> = crate::git::par(segs, 8, |s| {
        if s["frozen"] == true { return Some(Got::New(Read { unsupported: truthy(&s["unsupported"]), ..Default::default() })); }
        let id = s["sessionId"].as_str().filter(|s| !s.is_empty())?;
        if of(s).is_some_and(|o| unchanged(&old.sources[format!("{}:{id}", seg_key(&s["harness"], &s["since"]))], o)) { return Some(Got::Reused); }
        Some(Got::New(one(s, &claimed)))
    });
    let mut reused = !segs.is_empty();
    let mut sources = Map::new();
    let mut merged: Vec<Seg> = vec![];
    for (s, g) in segs.iter().zip(&mut got) {
        let o = of(s);
        let key = seg_key(&s["harness"], &s["since"]);
        let g = g.take().unwrap_or_else(|| { let r = one(s, &claimed); if let Some(i) = &r.id { if !claimed.contains(i) { claimed.push(i.clone()); } } Got::New(r) });
        let mut m = Map::from_iter([("harness".to_owned(), s["harness"].clone())]);
        let before = |k: &str| o.and_then(|o| o.meta.get(k)).filter(|v| truthy(v)).cloned();
        let nz = |v: &Value| if truthy(v) { v.clone() } else { Value::Null };
        let fixed = |m: &mut Map<String, Value>, id: Value, used: Value, unsupported: bool, turn: Option<Value>, ctx: Option<Value>| {
            m.insert("sessionId".into(), id);
            if let Some(v) = s.get("since") { m.insert("since".into(), v.clone()); }
            m.insert("model".into(), nz(&s["model"])); m.insert("usedModel".into(), used); m.insert("effort".into(), nz(&s["effort"])); m.insert("handoff".into(), truthy(&s["handoff"]).into());
            if s["frozen"] == true { m.insert("frozen".into(), true.into()); }
            if unsupported { m.insert("unsupported".into(), true.into()); }
            if let Some(t) = turn { m.insert("turnState".into(), t); }
            if let Some(c) = ctx { m.insert("ctx".into(), c); }
        };
        match g {
            Got::Reused => {
                let id = s["sessionId"].clone();
                let k = format!("{key}:{}", text(&id));
                sources.insert(k.clone(), old.sources[&k].clone());
                fixed(&mut m, before("sessionId").unwrap_or(id), before("usedModel").unwrap_or_default(), false, before("turnState"), before("ctx"));
                merged.push(Seg { meta: m, items: o.unwrap().items.clone() });
            }
            Got::New(r) => {
                reused &= s["frozen"] == true;
                let empty = r.items.is_empty();
                if let (Some(src), Some(i), false) = (r.src, &r.id, empty) { sources.insert(format!("{key}:{i}"), src); }
                let used = r.model.map(Into::into).or(r.ctx.as_ref().map(|c| c["model"].clone()).filter(truthy)).or(if empty { before("usedModel") } else { None }).unwrap_or_default();
                fixed(&mut m, r.id.map(Into::into).unwrap_or_else(|| before("sessionId").filter(|_| !truthy(&s["sessionId"])).unwrap_or_else(|| nz(&s["sessionId"]))), used, r.unsupported, r.turn, r.ctx);
                merged.push(Seg { meta: m, items: match o { Some(o) if empty => o.items.clone(), _ => Arc::new(r.items) } });
            }
        }
    }
    let bare = |m: &Map<String, Value>| Value::Object(m.iter().filter(|x| x.0 != "unsupported").map(|(k, v)| (k.clone(), v.clone())).collect());
    let or_null = |k: &str| if truthy(&meta[k]) { meta[k].clone() } else { Value::Null };
    let title = match text(&meta["title"]) { t if t.is_empty() => "New thread".into(), t => t };
    let thread = json!({ "id": meta["id"], "title": title, "projectId": or_null("projectId"), "cwd": or_null("cwd"), "createdAt": or_null("createdAt"), "segments": merged.iter().map(|s| bare(&s.meta)).collect::<Vec<_>>() });
    let metadata = thread.to_string();
    let items: Vec<Items> = merged.iter().map(|s| s.items.clone()).collect();
    let file = dir.join("thread.json");
    let prior = WRITTEN.lock().unwrap().get(&dir).map(|w| (w.metadata == metadata, w.items.len() == items.len() && w.items.iter().zip(&items).all(|(a, b)| same(a, b)), w.hash, w.at));
    if reused && !old.stamp.is_empty() && old.segs.len() == merged.len() && prior.as_ref().is_none_or(|p| p.0) && (prior.is_some() || file.exists()) {
        if prior.is_none() { WRITTEN.lock().unwrap().put(&dir, Written { metadata, items, hash: old.hash, at: 0 }); }
        return Ok(merged);
    }
    if prior.as_ref().is_some_and(|p| p.0 && p.1) { return Ok(merged); }
    if polled && prior.as_ref().is_some_and(|p| now_ms() - p.3 < SAVE_EVERY) { save_later(&dir, meta); return Ok(merged); }
    let mut history = format!("{{\"segments\":{}", segs_json(&merged, &["unsupported"]));
    if !sources.is_empty() { let _ = write!(history, ",\"sources\":{}", Value::Object(sources.clone())); }
    history.push('}');
    let h = hash(history.as_bytes());
    let on_disk = prior.is_none() && old.hash == h && !old.stamp.is_empty() && file.exists();
    let (meta_new, hist_new) = (!prior.as_ref().is_some_and(|p| p.0), prior.as_ref().is_none_or(|p| p.2 != h));
    if !on_disk {
        let e = |e: std::io::Error| e.to_string();
        std::fs::create_dir_all(&dir).map_err(e)?;
        if meta_new { config::write_json(&file, &thread); }
        if hist_new {
            config::write_text(&dir.join("history.json"), &history);
            if history.len() > 128 * 1024 { if let Some(p) = preview_json(&merged) {
                let keys: Vec<String> = merged.iter().map(|s| seg_key(&s.meta["harness"], s.meta.get("since").unwrap_or(&Value::Null))).collect();
                config::write_text(&dir.join("preview.json"), &format!("{{\"historySize\":{},\"keys\":{},\"preview\":{p}}}", history.len(), json!(keys)));
            } }
            if let Some((stamp, size)) = history_stamp(&dir) {
                let segs = merged.iter().map(|s| Seg { meta: match bare(&s.meta) { Value::Object(m) => m, _ => Map::new() }, items: s.items.clone() }).collect();
                keep_saved(&dir, Saved { stamp, size, segs: Arc::new(segs), sources: Value::Object(sources), hash: h });
            }
        }
    }
    WRITTEN.lock().unwrap().put(&dir, Written { metadata, items, hash: h, at: now_ms() });
    Ok(merged)
}

/// The saved tail, without waiting for the agents' transcripts or writing files.
pub fn preview(meta: &Value) -> Res<String> {
    let dir = thread_dir(meta["id"].as_str().unwrap_or(""))?;
    let all = meta["segments"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let segs = &all[all.len().saturating_sub(20)..];
    let null = || Ok("null".to_owned());
    let Some((stamp, size)) = history_stamp(&dir).filter(|_| !segs.is_empty()) else { return null() };
    let warm = SAVED.lock().unwrap().get(&dir).is_some_and(|s| s.stamp == stamp);
    if !warm && size > 128 * 1024 {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Kept { history_size: u64, keys: Vec<String>, preview: Box<serde_json::value::RawValue> }
        if let Some(k) = std::fs::read(dir.join("preview.json")).ok().and_then(|b| serde_json::from_slice::<Kept>(&b).ok()) {
            if k.history_size == size && k.keys.len() == segs.len() && k.keys.iter().zip(segs).all(|(k, s)| *k == seg_key(&s["harness"], &s["since"])) { return Ok(k.preview.get().to_owned()); }
        }
    }
    let old = saved(&dir);
    let l: Vec<Seg> = segs.iter().map(|s| old.segs.iter().find(|o| o.meta.get("harness") == s.get("harness") && since_key(o.meta.get("since").unwrap_or(&Value::Null)) == since_key(&s["since"])).cloned().unwrap_or_default()).collect();
    preview_json(&l).map_or_else(null, Ok)
}

/// A thread's history, and the revision it is at.
fn with_rev(meta: &Value, polled: bool) -> Res<(u64, Vec<Seg>)> {
    static REV: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let merged = sync(meta, polled)?;
    let dir = thread_dir(meta["id"].as_str().unwrap_or(""))?;
    let key = meta.to_string();
    let about = merged.iter().map(|s| { let g = |k: &str| s.meta.get(k).cloned().unwrap_or_default(); format!("{}|{}|{}|{}|{}", g("sessionId"), g("usedModel"), g("turnState"), f(&g("ctx")["used"]), f(&g("ctx")["max"])) }).collect::<Vec<_>>().join(";");
    let mut c = LATEST.lock().unwrap();
    let prev = c.l.iter().position(|x| x.0 == dir).map(|i| c.l.remove(i).1);
    if let Some(p) = prev.as_ref().filter(|p| p.key == key && p.about == about && p.segs.len() == merged.len() && p.segs.iter().zip(&merged).all(|(a, b)| same(&a.items, &b.items))) {
        let r = (p.rev, p.segs.clone());
        c.put(&dir, prev.unwrap());
        return Ok(r);
    }
    let rev = REV.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    // For each item, the revision it last changed in: a reader of revision R only needs the items changed since.
    let shape = merged.iter().map(|s| seg_key(&s.meta["harness"], s.meta.get("since").unwrap_or(&Value::Null))).collect::<Vec<_>>().join("\n");
    let from = prev.filter(|p| p.shape == shape);
    let track = merged.iter().enumerate().map(|(i, s)| s.items.iter().enumerate().map(|(j, it)| from.as_ref().and_then(|p| { let o = p.segs[i].items.get(j)?; (Arc::ptr_eq(o, it) || o == it).then(|| p.track[i][j]) }).unwrap_or(rev)).collect()).collect();
    c.put(&dir, Latest { rev, key, about, segs: merged.clone(), shape, since: from.map_or(rev, |p| p.since), track });
    Ok((rev, merged))
}
pub fn history(meta: &Value) -> Res<String> { Ok(segs_json(&with_rev(meta, false)?.1, &[])) }
/// `have`: the revision the caller has, or { rev, patch: true } when it kept that revision's items. It then gets each
/// session without its items, plus how many it has now and the [index, item] pairs that changed.
pub fn history_since(meta: &Value, have: &Value) -> Res<String> {
    let rev = if have.is_object() { &have["rev"] } else { have }.as_u64().unwrap_or(0);
    let (now, segs) = with_rev(meta, rev > 0)?;
    if rev > 0 && now == rev { return Ok(format!("{{\"unchanged\":true,\"rev\":{now}}}")); }
    if truthy(&have["patch"]) {
        let mut c = LATEST.lock().unwrap();
        if let Some(l) = c.get(&thread_dir(meta["id"].as_str().unwrap_or(""))?).filter(|l| l.rev == now && rev >= l.since) {
            let mut o = format!("{{\"rev\":{now},\"patch\":[");
            for (i, s) in segs.iter().enumerate() {
                if i > 0 { o.push(','); }
                o.push('{');
                for (k, v) in &s.meta { let _ = write!(o, "{}:{v},", json!(k)); }
                let _ = write!(o, "\"count\":{},\"changed\":[", s.items.len());
                let mut first = true;
                for (j, it) in s.items.iter().enumerate() { if l.track[i][j] > rev { let _ = write!(o, "{}[{j},{it}]", if first { "" } else { "," }); first = false; } }
                o.push_str("]}");
            }
            o.push_str("]}");
            return Ok(o);
        }
    }
    Ok(format!("{{\"rev\":{now},\"segments\":{}}}", segs_json(&segs, &[])))
}
/// Live state of one subagent call, for that subagent's own thread view.
pub fn subagent_status(meta: &Value, call: &str) -> Value {
    if call.is_empty() || !meta.is_object() { return Value::Null; }
    let Ok((_, segs)) = with_rev(meta, false) else { return Value::Null };
    segs.iter().flat_map(|s| s.items.iter()).map(|x| &x["agent"]).find(|a| a["toolUseId"] == call || (truthy(&a["harness"]) && a["sessionId"] == call))
        .map_or(Value::Null, |a| json!({ "status": a["status"], "since": if truthy(&a["since"]) { a["since"].clone() } else { Value::Null }, "last": a["last"] }))
}

const HANDOFF: [&str; 3] = [
    "This is the conversation so far in this TerminalVibe thread, from earlier coding agents. Treat it as your own memory: the user is continuing the same work with you.",
    "Use it silently: never tell the user you read it, never recap or summarize it, and never comment on how much or how little it contains.",
    "Answer the user's latest message directly; bring in earlier details only when they matter for it.",
];
fn xml(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") }
fn attr(s: &str) -> String { xml(s).replace('"', "&quot;") }
/// The full history as XML, so the thread's next agent starts with the whole context.
pub fn handoff(meta: &Value) -> Res<PathBuf> {
    let segs = sync(meta, false)?;
    let mut o = format!("<terminalvibe_handoff project=\"{}\">\n<instructions>\n{}\n</instructions>\n<conversation>\n", attr(meta["cwd"].as_str().filter(|c| !c.is_empty()).unwrap_or("unknown")), HANDOFF.map(|l| format!("- {l}")).join("\n"));
    for s in &segs {
        let h = text(&s.meta["harness"]);
        let model = s.meta.get("model").and_then(Value::as_str).filter(|m| *m != "default");
        let _ = writeln!(o, "<session agent=\"{}\"{}{}>", attr(meta["names"][&h].as_str().unwrap_or(&h)), model.map_or(String::new(), |m| format!(" model=\"{}\"", attr(m))), if s.meta.contains_key("unsupported") && s.items.is_empty() { " transcript=\"unavailable\"" } else { "" });
        for it in s.items.iter() {
            let role = it["role"].as_str().unwrap_or("");
            if role == "thinking" { continue; } // the previous agent's private reasoning stays out
            let sum = it["summary"].as_str().unwrap_or("");
            if role == "tool" && re!(r"(?i)/\.terminalvibe/(?:threads/[^/]+/handoff\.(?:xml|md)|handoffs/)").is_match(sum) { continue; } // so does reading an earlier handoff
            if role == "tool" { let _ = writeln!(o, "<tool name=\"{}\"{}>{}</tool>", attr(&text(&it["name"])), if truthy(&it["error"]) { " failed=\"true\"" } else { "" }, xml(sum)); continue; }
            let _ = writeln!(o, "<message role=\"{role}\">\n{}\n{}</message>", xml(&text(&it["text"])), it["images"].as_array().into_iter().flatten().map(|p| format!("<image path=\"{}\"/>\n", attr(&text(p)))).collect::<String>());
        }
        o.push_str("</session>\n");
    }
    o.push_str("</conversation>\n</terminalvibe_handoff>\n");
    let dir = thread_dir(meta["id"].as_str().unwrap_or(""))?;
    let file = dir.join("handoff.xml");
    std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&file, o)).map_err(|e| e.to_string())?;
    Ok(file)
}
/// A new thread whose history is the parent's, up to and including one message. Its sessions are frozen copies and its
/// pictures its own, so deleting the parent never breaks it.
pub fn fork(q: &Value) -> Res<Value> {
    let (meta, id) = (&q["meta"], q["id"].as_str().unwrap_or(""));
    let dir = thread_dir(id)?;
    if meta["id"] == id { return Err("Invalid thread id".into()); }
    let mut segs = sync(meta, false)?;
    let n = |k: &str| q[k].as_u64().or_else(|| q[k].as_str()?.parse().ok()).map(|n| n as usize);
    let (Some(seg), Some(item)) = (n("seg"), n("item")) else { return Err("Invalid fork point".into()) };
    if segs.get(seg).is_none_or(|s| item >= s.items.len()) { return Err("Invalid fork point".into()); }
    std::fs::create_dir_all(dir.join("images")).map_err(|e| e.to_string())?;
    segs.truncate(seg + 1);
    let mut copied: HashMap<PathBuf, bool> = HashMap::new();
    for (i, s) in segs.iter_mut().enumerate() {
        s.meta.insert("frozen".into(), true.into());
        let mut items = if i == seg { s.items[..=item].to_vec() } else { s.items.to_vec() };
        for it in &mut items {
            let Some(l) = it["images"].as_array().filter(|l| !l.is_empty()) else { continue };
            let l: Vec<Value> = l.iter().filter_map(|p| { let p = Path::new(p.as_str()?); let to = dir.join("images").join(p.file_name()?); copied.entry(to.clone()).or_insert_with(|| std::fs::copy(p, &to).is_ok()).then(|| json!(to)) }).collect();
            Arc::make_mut(it)["images"] = l.into();
        }
        s.items = Arc::new(items);
    }
    let bare = |skip: &[&str]| -> Vec<Value> { segs.iter().map(|s| Value::Object(s.meta.iter().filter(|x| !skip.contains(&&**x.0)).map(|(k, v)| (k.clone(), v.clone())).collect())).collect() };
    let or_null = |k: &str| if truthy(&meta[k]) { meta[k].clone() } else { Value::Null };
    let title = q["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Fork");
    let thread = json!({ "id": id, "title": title, "projectId": or_null("projectId"), "cwd": or_null("cwd"), "createdAt": now_ms(), "forkOf": { "id": meta["id"], "seg": seg, "item": item }, "segments": bare(&["unsupported"]) });
    if !config::write_json(&dir.join("thread.json"), &thread) || !config::write_text(&dir.join("history.json"), &format!("{{\"segments\":{}}}", segs_json(&segs, &["unsupported"]))) { return Err("The fork could not be saved".into()); }
    Ok(bare(&[]).into())
}
/// Deleting a thread deletes its folder; the agents' own transcripts stay.
pub fn delete(id: &str) -> Res<()> {
    let dir = thread_dir(id)?;
    let l = lock_dir(&dir);
    let _l = l.lock().unwrap_or_else(|e| e.into_inner());
    LATE.lock().unwrap().remove(&dir); // or a late save would bring the folder back
    WRITTEN.lock().unwrap().forget(&dir);
    SAVED.lock().unwrap().forget(&dir);
    LATEST.lock().unwrap().forget(&dir);
    match std::fs::remove_dir_all(&dir) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()), _ => Ok(()) }
}

// ── Search over every saved history ──
fn snippet(flat: &str, r: &regex::Regex) -> Option<String> {
    let m = r.find(flat)?;
    let back = flat[..m.start()].char_indices().rev().nth(41).map_or(0, |x| x.0);
    let on = flat[m.end()..].char_indices().nth(76).map_or(flat.len(), |x| m.end() + x.0);
    Some(format!("{}{}{}", if back > 0 { "…" } else { "" }, flat[back..on].trim(), if on < flat.len() { "…" } else { "" }))
}
fn scan(segs: &[Seg], r: &regex::Regex) -> Option<Value> {
    let (mut n, mut best): (usize, Option<(u8, &str, &str)>) = (0, None);
    for it in segs.iter().flat_map(|s| s.items.iter()) {
        let role = it["role"].as_str().unwrap_or("");
        let rank = match role { "usage" => continue, "user" => 0, "assistant" => 1, "tool" => 2, "thinking" => 3, "event" => 4, _ => 5 };
        for t in if role == "tool" { &["summary", "detail", "output", "name"][..] } else { &["text"] }.iter().filter_map(|k| it[*k].as_str()) {
            let c = if n < 99 { r.find_iter(t).take(99 - n).count() } else { r.is_match(t) as usize };
            if c > 0 && best.is_none_or(|b| rank < b.0) { best = Some((rank, role, t)); }
            n = (n + c).min(99);
        }
    }
    let (_, role, t) = best?;
    Some(json!({ "matches": n, "role": role, "snippet": snippet(&flat(t), r)? }))
}
pub fn search(query: &str, ids: &Value) -> Value {
    let q = query.trim();
    if q.is_empty() { return json!([]); }
    flush();
    let words: Vec<String> = q.split(' ').map(regex::escape).collect();
    let Ok(r) = regex::RegexBuilder::new(&words.join(r"\s+")).case_insensitive(true).build() else { return json!([]) };
    // The same words as they stand in a JSON file, to pass over those without them unparsed.
    let raw: Vec<String> = q.split_whitespace().map(|w| { let j = json!(w).to_string(); regex::escape(&j[1..j.len() - 1]) }).collect();
    let quick = regex::bytes::RegexBuilder::new(&raw.join(r"(?:\s|\\[nrt])+")).case_insensitive(true).build().ok();
    let ids: Vec<String> = match ids.as_array() { Some(l) => l.iter().filter(|i| truthy(i)).map(text).collect(), None => std::fs::read_dir(config_dir().join("threads")).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect() };
    let hits = crate::git::par(&ids, 8, |id| {
        let dir = thread_dir(id).ok()?;
        let warm = SAVED.lock().unwrap().l.iter().find(|x| x.0 == dir).map(|x| x.1.segs.clone());
        let segs = match warm { Some(s) => s, None => { let b = std::fs::read(dir.join("history.json")).ok()?; if quick.as_ref().is_some_and(|q| !q.is_match(&b)) { return None; } Arc::new(parse_saved(&b)?.0) } };
        let mut h = scan(&segs, &r)?;
        let mut o = Map::from_iter([("id".to_owned(), json!(id))]);
        o.append(h.as_object_mut()?);
        Some(Value::Object(o))
    });
    hits.into_iter().flatten().take(60).collect()
}
