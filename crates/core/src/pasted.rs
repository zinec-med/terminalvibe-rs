//! What "[Image #1]" and "[Pasted text #1 +20 lines]" in a terminal stand for, from the agents' local history. Read only.
use crate::context::claude_dir;
use crate::procs::is_uuid;
use crate::transcript::mtime;
use crate::util::*;
use memchr::memmem;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use crate::sys::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

/// Where an image is in a transcript: its number, its message's text, the line's bytes and the part of that line.
#[derive(Clone)]
struct Item { id: i64, text: String, part: usize, path: Option<String>, start: u64, len: usize }
#[derive(Clone, Default)]
struct Index { ino: u64, done: u64, mark: Vec<u8>, seq: i64, items: Vec<Item> }
type Extract = fn(&Value, &mut i64) -> Vec<Item>;
const MARK: u64 = 64; // the bytes just before `done`, to notice a file that was rewritten, not appended to
fn read_at(f: &mut std::fs::File, at: u64, n: usize) -> std::io::Result<Vec<u8>> { let mut b = vec![]; f.seek(SeekFrom::Start(at))?; f.take(n as u64).read_to_end(&mut b)?; Ok(b) }
/// A transcript's images. A file is read once; after that only what was added to it.
fn index(file: &Path, needle: &str, extract: Extract) -> Option<Vec<Item>> {
    static SEEN: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<Index>>>>> = LazyLock::new(Default::default);
    let slot = SEEN.lock().unwrap().entry(file.into()).or_default().clone();
    let mut ix = slot.lock().unwrap();
    let mut f = std::fs::File::open(file).ok()?;
    let m = f.metadata().ok().filter(|m| m.is_file())?;
    let n = MARK.min(ix.done);
    if m.ino() != ix.ino || m.len() < ix.done || read_at(&mut f, ix.done - n, n as usize).ok()? != ix.mark { *ix = Index { ino: m.ino(), ..Default::default() }; }
    if m.len() == ix.done { return Some(ix.items.clone()); }
    let b = read_at(&mut f, ix.done, (m.len() - ix.done) as usize).ok()?;
    let end = memchr::memrchr(b'\n', &b).map_or(0, |i| i + 1);
    let find = memmem::Finder::new(needle);
    let scan = |from: usize, to: usize, seq: &mut i64| {
        let (mut out, mut at) = (vec![], from);
        while at < to {
            // Straight to the next line that has the word.
            let Some(hit) = find.find(&b[at..to]).map(|i| at + i) else { break };
            let start = memchr::memrchr(b'\n', &b[at..hit]).map_or(at, |i| at + i + 1);
            let stop = memchr::memchr(b'\n', &b[hit..to]).map_or(to, |i| hit + i);
            if let Ok(row) = serde_json::from_slice(&b[start..stop]) { out.extend(extract(&row, seq).into_iter().map(|i| Item { start: ix.done + start as u64, len: stop - start, ..i })); }
            at = stop + 1;
        }
        out
    };
    let mut seq = ix.seq;
    let new = scan(0, end, &mut seq);
    let tail = scan(end, b.len(), &mut { seq }); // an unfinished last line counts now, and is read again next time
    ix.items.extend(new);
    ix.seq = seq;
    ix.done += end as u64;
    let n = MARK.min(ix.done);
    ix.mark = read_at(&mut f, ix.done - n, n as usize).ok()?;
    Some(ix.items.iter().cloned().chain(tail).collect())
}
fn row(file: &Path, i: &Item) -> Option<Value> { serde_json::from_slice(&read_at(&mut std::fs::File::open(file).ok()?, i.start, i.len).ok()?).ok() }
fn norm(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ") }
fn start(s: &str, n: usize) -> String { s.chars().take(n).collect() }
fn number(v: &Value) -> Option<i64> { let n = v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())?; (n >= 1.0 && n.fract() == 0.0).then_some(n as i64) }
/// The newest transcripts first, unreadable ones last.
fn by_age(mut l: Vec<PathBuf>) -> Vec<PathBuf> { l.sort_by_cached_key(|p| std::cmp::Reverse(p.metadata().map_or(0, |m| (mtime(&m) * 1000.0) as i64))); l }

const KINDS: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];
fn images(row: &Value) -> Vec<&Value> { row["message"]["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "image" && b["source"]["type"] == "base64" && b["source"]["data"].is_string()).map(|b| &b["source"]).collect() }
pub fn claude_image(q: &Value) -> Value {
    let Some(n) = number(&q["n"]) else { return Value::Null };
    let projects = claude_dir().join("projects");
    let sessions = |d: &Path| -> Vec<PathBuf> { std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "jsonl") && p.file_stem().and_then(|s| s.to_str()).is_some_and(is_uuid)).collect() };
    let folders: Vec<PathBuf> = std::fs::read_dir(&projects).into_iter().flatten().flatten().map(|e| e.path()).collect();
    let mut files: Vec<PathBuf> = vec![];
    if let Some(id) = q["sessionId"].as_str().filter(|i| is_uuid(i)) { files.extend(folders.iter().map(|d| d.join(format!("{id}.jsonl"))).filter(|p| p.exists())); }
    if let Some(c) = q["cwd"].as_str().filter(|c| Path::new(c).is_absolute()) { files.extend(by_age(sessions(&projects.join(c.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>())))); }
    // The pane's folder can be out of date, so the newest transcripts anywhere count too, but only when the prompt
    // shown in the terminal is the message holding the image.
    let trusted = files.len();
    let recent = by_age(folders.iter().flat_map(|d| sessions(d)).collect());
    files.extend(recent.into_iter().take(10).filter(|p| !files.contains(p)).collect::<Vec<_>>());
    let want = start(&norm(q["prompt"].as_str().unwrap_or("")), 80);
    let extract: Extract = |row, seq| {
        if row["type"] != "user" { return vec![]; }
        let l = images(row);
        if l.is_empty() { return vec![]; }
        let ids = row["imagePasteIds"].as_array().filter(|i| i.len() == l.len());
        let t = start(&norm(&crate::context::text_content(&row["message"]["content"])), 200);
        l.iter().enumerate().filter_map(|(i, s)| {
            let id = match ids { Some(x) => { let id = x[i].as_i64().unwrap_or(0); *seq = (*seq).max(id); id } None => { *seq += 1; *seq } };
            KINDS.contains(&s["media_type"].as_str()?).then(|| Item { id, text: t.clone(), part: i, path: None, start: 0, len: 0 })
        }).collect()
    };
    let load = |f: &Path, i: &Item| row(f, i).and_then(|r| { let s = *images(&r).get(i.part)?; Some(json!({ "mediaType": s["media_type"], "data": s["data"] })) }).unwrap_or_default();
    let found = crate::git::par(&files, 4, |f| index(f, "\"image\"", extract).unwrap_or_default());
    let mut fallback = None;
    for (i, (f, l)) in files.iter().zip(&found).enumerate() {
        // The latest: numbers start over after /clear in the same file.
        let mut mine = l.iter().rev().filter(|x| x.id == n).peekable();
        let Some(last) = mine.peek().copied() else { continue };
        if !want.is_empty() { if let Some(x) = mine.find(|x| x.text.starts_with(&want)) { return load(f, x); } }
        if i < trusted && fallback.is_none() { fallback = Some((f, last)); }
    }
    fallback.map_or(Value::Null, |(f, i)| load(f, i))
}
/// Prompts sent with a paste are in history.jsonl, the paste inline or in paste-cache/.
pub fn claude_paste(q: &Value) -> Value {
    let (Some(n), Some(prompt)) = (number(&q["n"]), q["prompt"].as_str().filter(|p| !p.trim().is_empty())) else { return Value::Null };
    let breaks = number(&q["lines"]).unwrap_or(0);
    let Ok(b) = std::fs::read(claude_dir().join("history.jsonl")) else { return Value::Null };
    // Recalling a prompt numbers its pastes anew: compared without the numbers.
    let bare = |s: &str| re!(r"\[Pasted text #\d+").replace_all(&norm(s), "[Pasted text #").into_owned();
    let want = start(&bare(prompt), 80);
    let find = memmem::Finder::new("pastedContents");
    for l in b.rsplit(|c| *c == b'\n').filter(|l| find.find(l).is_some()) {
        let Ok(r) = serde_json::from_slice::<Value>(l) else { continue };
        let Some(d) = r["display"].as_str().filter(|d| bare(d).starts_with(&want)) else { continue };
        let refs: Vec<(i64, &str)> = re!(r"\[Pasted text #(\d+)(?: \+(\d+) lines?)?\]").captures_iter(d).filter(|m| m.get(2).map_or(0, |x| x.as_str().parse().unwrap_or(0)) == breaks).map(|m| { let i = m.get(1).unwrap().as_str(); (i.parse().unwrap_or(0), i) }).collect();
        let Some((_, id)) = refs.iter().find(|x| x.0 == n).or(refs.first()) else { continue };
        let p = &r["pastedContents"][*id];
        if p["type"] != "text" { continue; }
        if p["content"].is_string() { return p["content"].clone(); }
        if let Some(h) = p["contentHash"].as_str().filter(|h| (8..=64).contains(&h.len()) && h.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))) { if let Ok(t) = std::fs::read(claude_dir().join("paste-cache").join(format!("{h}.txt"))) { return String::from_utf8_lossy(&t).into(); } }
    }
    Value::Null
}
/// Codex keeps a sent image as `<image name=[Image #N] …>` followed by its data. `later`: how many of the same prompt
/// were sent after this one, since each message counts from #1.
pub fn codex_image(q: &Value) -> Value {
    let (Some(n), Some(prompt)) = (number(&q["n"]), q["prompt"].as_str().filter(|p| !p.trim().is_empty())) else { return Value::Null };
    let later = number(&q["later"]).unwrap_or(0) as usize;
    // A message with a file this pane pasted is certain; the same words can be in any session.
    let own: Vec<&str> = q["files"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let mut dirs = vec![env_var("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".codex")).join("sessions")];
    for _ in 0..3 { dirs = dirs.iter().flat_map(|d| { let mut l: Vec<PathBuf> = std::fs::read_dir(d).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect(); l.sort(); l.into_iter().rev().take(3) }).collect(); }
    let mut files = by_age(dirs.iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "jsonl")).collect());
    files.truncate(10);
    let want = start(&norm(prompt), 80);
    let extract: Extract = |row, _| {
        let p = &row["payload"];
        let Some(l) = p["content"].as_array().filter(|_| p["type"] == "message" && p["role"] == "user") else { return vec![] };
        let t = start(&norm(&l.iter().filter(|b| b["type"] == "input_text").filter_map(|b| b["text"].as_str()).filter(|t| !re!(r"^</?image\b").is_match(t)).collect::<Vec<_>>().join(" ")), 200);
        l.windows(2).enumerate().filter_map(|(i, w)| {
            let tag = w[0]["text"].as_str().filter(|_| w[0]["type"] == "input_text")?;
            let id = re!(r"^<image name=\[Image #(\d+)\]").captures(tag)?[1].parse().ok()?;
            (w[1]["type"] == "input_image" && re!(r"^data:image/(?:png|jpeg|gif|webp);base64,").is_match(w[1]["image_url"].as_str()?)).then(|| Item { id, text: t.clone(), part: i + 1, path: re!(r#" path="([^"]*)""#).captures(tag).map(|m| m[1].into()), start: 0, len: 0 })
        }).collect()
    };
    let load = |f: &Path, i: &Item, own: bool| row(f, i).and_then(|r| {
        let (kind, data) = r["payload"]["content"][i.part]["image_url"].as_str()?.strip_prefix("data:")?.split_once(";base64,")?;
        let mut o = json!({ "mediaType": kind, "data": data });
        if own { o["own"] = true.into(); }
        Some(o)
    }).unwrap_or_default();
    let found = crate::git::par(&files, 4, |f| index(f, "\"input_image\"", extract).unwrap_or_default());
    let mut fallback = None;
    for (f, l) in files.iter().zip(&found) {
        let Some(i) = l.iter().rev().filter(|x| x.id == n && x.text.starts_with(&want)).nth(later) else { continue };
        if i.path.as_deref().is_some_and(|p| own.contains(&p)) { return load(f, i, true); }
        if fallback.is_none() { fallback = Some((f, i)); }
    }
    fallback.map_or(Value::Null, |(f, i)| load(f, i, false))
}
