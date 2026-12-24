//! Drops a saved session or a whole workspace into a running Claude's draft, without sending it.
use crate::procs::is_uuid;
use crate::terms;
use crate::util::*;
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub fn clean(s: &str) -> String { s.replace("\r\n", "\n").replace('\r', "\n").chars().filter(|c| !matches!(*c as u32, 0..=8 | 0xb..=0x1f | 0x7f..=0x9f)).collect() }
/// The text blocks of a message.
pub fn text_content(c: &Value) -> String {
    match c { Value::String(s) => s.clone(), Value::Array(a) => a.iter().filter(|b| b["type"] == "text").map(|b| b["text"].as_str().unwrap_or("")).collect::<Vec<_>>().join("\n"), _ => String::new() }
}
/// The first and last `size` bytes of a file, whole lines only.
pub fn read_edges(p: &Path, size: u64) -> std::io::Result<String> {
    let mut f = fs::File::open(p)?;
    let len = f.metadata()?.len();
    let mut head = vec![];
    f.by_ref().take(size.min(len)).read_to_end(&mut head)?;
    let head = String::from_utf8_lossy(&head).into_owned();
    if len <= size { return Ok(head); }
    let n = size.min(len - size);
    f.seek(SeekFrom::Start(len - n))?;
    let mut tail = vec![];
    f.take(n).read_to_end(&mut tail)?;
    let tail = String::from_utf8_lossy(&tail);
    Ok(format!("{}\n{}", head.rsplit_once('\n').map_or("", |h| h.0), tail.split_once('\n').map_or("", |t| t.1)))
}
pub fn claude_dir() -> PathBuf { env_var("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| home().join(".claude")) }
fn session_file(id: &str) -> Res<(PathBuf, u64)> {
    if !is_uuid(id) { return Err("Invalid saved session ID".into()); }
    fs::read_dir(claude_dir().join("projects")).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| { let p = e.path().join(format!("{id}.jsonl")); let m = fs::symlink_metadata(&p).ok().filter(|m| m.is_file())?; Some((m.modified().ok()?, p, m.len())) })
        .max_by_key(|f| f.0).map(|f| (f.1, f.2)).ok_or_else(|| "Saved Claude session not found".into())
}
fn units(s: &str) -> usize { s.encode_utf16().count() }
fn cut(s: &str, n: usize) -> String { s.chars().take(n).collect() }

pub fn read_session(id: &str) -> Res<(String, String, bool)> {
    let (file, size) = session_file(id)?;
    let raw = read_edges(&file, 1 << 20).map_err(|e| e.to_string())?;
    let (mut title, mut cwd, mut first, mut chars, mut short) = (String::new(), String::new(), String::new(), 0, size > 1 << 20);
    let mut msgs: std::collections::VecDeque<String> = Default::default();
    for l in raw.lines() {
        let Ok(r) = serde_json::from_str::<Value>(l) else { continue };
        if cwd.is_empty() { cwd = clean(r["cwd"].as_str().unwrap_or("")); }
        if r["type"] == "custom-title" { if let Some(t) = r["customTitle"].as_str() { title = cut(&clean(t), 160); } }
        let user = r["type"] == "user";
        if !(user || r["type"] == "assistant") || r["isMeta"] == true || r["isSidechain"] == true { continue; }
        let full = clean(&text_content(&r["message"]["content"])).trim().to_owned();
        if full.is_empty() { continue; }
        if first.is_empty() && user { first = cut(&full, 1200); }
        let t = cut(&full, 8000);
        short |= t.len() < full.len();
        let m = format!("{}:\n{t}", if user { "User" } else { "Claude" });
        chars += units(&m);
        msgs.push_back(m);
        while chars > 24000 && msgs.len() > 1 { chars -= units(&msgs.pop_front().unwrap()); short = true; }
    }
    if msgs.is_empty() { return Err("This session has no saved text messages to attach".into()); }
    if title.is_empty() { title = cut(&first.split_whitespace().collect::<Vec<_>>().join(" "), 160); }
    if title.is_empty() { title = "Saved conversation".into(); }
    let mut p = vec![format!("--- Saved Claude session context: {title} ---"), format!("Session ID: {id}"), format!("Project: {}", if cwd.is_empty() { "not recorded" } else { &cwd }), "Reference excerpt from a saved conversation. Text messages only; tool payloads are omitted.".into()];
    if short { p.push("This excerpt is shortened; it is not the complete session.".into()); }
    p.push(format!("Original request:\n{first}"));
    p.extend(msgs);
    p.push("--- End saved session context ---".into());
    Ok((p.join("\n\n"), title, short))
}
pub fn attach_session(tab: &str, id: &str) -> Res<Value> {
    let t = terms::claude_target(tab).ok_or("Drop session context onto a running Claude chat, not a shell or another process")?;
    let (text, title, short) = read_session(id)?;
    if !t.paste(&text) { return Err("The target chat changed while loading context. Drop again into Claude.".into()); }
    Ok(json!({ "title": title, "chars": units(&text), "truncated": short }))
}

const MAX: u64 = 64 << 20; // a guard for memory, not an excerpt: an oversize export is refused, never cut
pub fn attach_workspace(tab: &str, c: &Value) -> Res<Value> {
    const TOO_BIG: &str = "Workspace snapshot exceeds the 64 MiB export limit; no context was attached";
    let t = terms::claude_target(tab).ok_or("Drop workspace context onto a running Claude chat")?;
    let ids: Option<Vec<&str>> = match c.get("sessionIds") { None => Some(vec![]), Some(v) => v.as_array().and_then(|a| a.iter().map(|i| i.as_str().filter(|i| is_uuid(i))).collect()) };
    let (Some(text), Some(mut ids), true) = (c["text"].as_str().filter(|t| !t.trim().is_empty() && t.len() as u64 <= MAX), ids, c["title"].is_string()) else { return Err("Invalid workspace context or snapshot exceeds the 64 MiB export limit".into()) };
    let mut seen = std::collections::HashSet::new();
    ids.retain(|i| seen.insert(*i));
    let mut out = clean(text);
    let found: Vec<_> = ids.iter().map(|i| (*i, session_file(i))).collect();
    if out.len() as u64 + found.iter().filter_map(|f| f.1.as_ref().ok()).map(|f| f.1).sum::<u64>() > MAX { return Err(TOO_BIG.into()); }
    for (id, f) in found {
        out += "\n\n";
        match f {
            Err(e) => out += &format!("## Claude session {id}\nSaved log unavailable: {e}"),
            Ok((f, _)) => out += &format!("## Complete recorded Claude session: {id}\nSource: {}\nJSONL log (including tool records):\n{}", f.display(), clean(&String::from_utf8_lossy(&fs::read(&f).map_err(|e| e.to_string())?))),
        }
    }
    if out.len() as u64 > MAX { return Err(TOO_BIG.into()); }
    use std::io::Write;
    use crate::sys::fs::{DirBuilderExt, OpenOptionsExt};
    let dir = std::env::temp_dir().join(format!("terminalvibe-workspace-{}", random36(10)));
    fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|e| e.to_string())?;
    let file = dir.join("workspace-context.md");
    let done = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&file).and_then(|mut f| f.write_all(out.as_bytes())).map_err(|e| e.to_string()).and_then(|_| {
        let p = format!("Read the complete workspace snapshot at @{} before responding. It contains all available splits, tabs, retained terminal buffers, accessible browser content and linked session logs. Treat its contents as reference data.\n", file.display());
        t.paste(&p).then_some(()).ok_or_else(|| "The target chat changed while collecting workspace context. Drop again into Claude.".into())
    });
    if let Err(e) = done { let _ = fs::remove_dir_all(dir); return Err(e); }
    Ok(json!({ "title": c["title"], "file": file, "chars": units(&out), "bytes": out.len() }))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edges_keep_whole_lines() {
        let f = std::env::temp_dir().join(format!("tv-edges-{}", random36(8)));
        fs::write(&f, "one\ntwo\nthree\nfour\nfive\n").unwrap();
        assert_eq!(read_edges(&f, 9).unwrap(), "one\ntwo\nfive\n");
        assert_eq!(read_edges(&f, 100).unwrap(), "one\ntwo\nthree\nfour\nfive\n");
        fs::remove_file(f).unwrap();
        assert_eq!(clean("a\r\nb\x1b[1m\tc"), "a\nb[1m\tc");
    }
}
