//! Files the chat and the Files tab show, open and change.
use crate::sys::libc;
use crate::util::*;
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use crate::sys::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// `~/…` or an absolute path; None for anything else.
pub fn local(v: &Value) -> Option<PathBuf> { v.as_str().filter(|s| s.len() <= 4096).map(expand_home).filter(|p| p.is_absolute()).map(|p| normalize(&p)) }
fn ext(p: &Path) -> String { p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default() }

pub fn kind(v: &Value) -> Value { match abs(v).and_then(|p| p.metadata().ok()) { Some(m) if m.is_dir() => "dir".into(), Some(_) => "file".into(), None => Value::Null } }
/// Folders first, then files, by name. .git is left out. `~` is the home folder: a phone doesn't know where that is.
pub fn list_dir(v: &Value) -> Value {
    let Some(rd) = abs(v).or_else(|| (v == "~").then(crate::util::home)).and_then(|d| fs::read_dir(d).ok()) else { return Value::Null };
    let mut l: Vec<(bool, String, PathBuf)> = rd.flatten().filter(|e| e.file_name() != ".git").map(|e| (e.file_type().is_ok_and(|t| t.is_dir()), e.file_name().to_string_lossy().into_owned(), e.path())).collect();
    l.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| natural_cmp(&a.1, &b.1)));
    l.into_iter().map(|(d, n, p)| json!({ "name": n, "path": p, "dir": d })).collect()
}
fn plain_name(v: &Value) -> Option<&str> { v.as_str().filter(|n| !n.is_empty() && *n != "." && *n != ".." && !n.contains('/') && !(cfg!(windows) && n.contains(['\\', ':']))) }
pub fn rename(file: &Value, name: &Value) -> bool {
    let (Some(f), Some(n)) = (abs(file), plain_name(name)) else { return false };
    let to = f.with_file_name(n);
    fs::symlink_metadata(&to).is_err() && fs::rename(f, to).is_ok()
}
pub fn create(dir: &Value, name: &Value, is_dir: bool) -> Value {
    let (Some(d), Some(n)) = (abs(dir), plain_name(name)) else { return false.into() };
    let to = d.join(n);
    let r = if is_dir { fs::create_dir(&to) } else { fs::OpenOptions::new().write(true).create_new(true).open(&to).map(|_| ()) };
    if r.is_ok() { json!(to) } else { false.into() }
}

// ── The desktop ──
/// Start a program of the user's desktop on its own: it outlives this app, with the environment the app was started with.
pub fn detach(file: &str, args: &[&str]) -> bool {
    use crate::sys::process::CommandExt;
    let Some(bin) = which(file, &env()) else { return false };
    let mut c = crate::sys::command(bin);
    c.args(args).env_clear().envs(env()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    c.spawn().map(|mut c| { std::thread::spawn(move || c.wait()); }).is_ok()
}
pub fn open(target: &str) -> bool { #[cfg(windows)] return crate::sys::shell_open(target); #[cfg(not(windows))] if cfg!(target_os = "macos") { detach("open", &[target]) } else { detach("xdg-open", &[target]) || detach("gio", &["open", target]) } }
pub fn open_external(v: &Value) -> bool { v.as_str().is_some_and(|u| { let l = u.to_ascii_lowercase(); (l.starts_with("http://") || l.starts_with("https://")) && open(u) }) }
/// Reveal only, never open: a chat link's target could be an executable.
pub fn reveal(v: &Value) {
    let Some(p) = local(v) else { return };
    #[cfg(windows)] { crate::sys::reveal(&p); }
    #[cfg(not(windows))] {
    if cfg!(target_os = "macos") { detach("open", &["-R", &show(&p)]); return; }
    let uri = url::Url::from_file_path(&p).map(String::from).unwrap_or_default();
    let r = run("dbus-send", &["--session", "--print-reply", "--reply-timeout=3000", "--dest=org.freedesktop.FileManager1", "/org/freedesktop/FileManager1", "org.freedesktop.FileManager1.ShowItems", &format!("array:string:{uri}"), "string:"], None, None, std::time::Duration::from_secs(5));
    if !r.ok { if let Some(d) = p.parent() { open(&show(d)); } }
    }
}
pub fn trash(v: &Value) -> bool {
    let Some(p) = abs(v).filter(|p| fs::symlink_metadata(p).is_ok()) else { return false };
    #[cfg(windows)] return crate::sys::recycle(&p);
    #[cfg(not(windows))] { if run("gio", &["trash", "--", &show(&p)], None, None, std::time::Duration::from_secs(30)).ok { return true; }
    trash_into(&p, &env_var("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/share")).join("Trash")).is_ok() }
}
#[cfg(not(windows))]
/// The freedesktop.org trash, for desktops without gio. Only within one disk: a move, never a copy and delete.
fn trash_into(p: &Path, trash: &Path) -> std::io::Result<()> {
    for d in ["files", "info"] { fs::DirBuilder::new().recursive(true).mode(0o700).create(trash.join(d))?; }
    let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let (mut n, mut i) = (name.clone(), 1);
    let (mut info, info_path) = loop {
        let f = trash.join("info").join(format!("{n}.trashinfo"));
        match fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&f) {
            Ok(h) if fs::symlink_metadata(trash.join("files").join(&n)).is_err() => break (h, f),
            Ok(_) => { let _ = fs::remove_file(&f); }
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e),
            Err(_) => {}
        }
        i += 1;
        n = format!("{name}.{i}");
    };
    let path = url::Url::from_file_path(p).map(|u| u.path().to_owned()).unwrap_or_default();
    let t = unsafe { let t = libc::time(std::ptr::null_mut()); let mut tm = std::mem::zeroed(); libc::localtime_r(&t, &mut tm); tm };
    write!(info, "[Trash Info]\nPath={path}\nDeletionDate={:04}-{:02}-{:02}T{:02}:{:02}:{:02}\n", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec)?;
    fs::rename(p, trash.join("files").join(n)).inspect_err(|_| { let _ = fs::remove_file(info_path); })
}
/// Editors that open a folder or a file: their command and name.
const EDITORS: [(&str, &str); 9] = [("code", "VS Code"), ("cursor", "Cursor"), ("windsurf", "Windsurf"), ("zed", "Zed"), ("codium", "VSCodium"), ("subl", "Sublime Text"), ("idea", "IntelliJ IDEA"), ("webstorm", "WebStorm"), ("fleet", "Fleet")];
/// Those that are installed here.
pub fn editors() -> Vec<(&'static str, &'static str)> { let e = env(); EDITORS.into_iter().filter(|x| which(x.0, &e).is_some()).collect() }
pub fn open_in(editor: &str, path: &str) -> bool { EDITORS.iter().any(|e| e.0 == editor) && detach(editor, &[path]) }
pub fn open_in_vscode(v: &Value) -> bool { abs(v).is_some() && detach("code", &["-g", v.as_str().unwrap()]) }
/// Only documents open in their own app, never scripts or executables.
pub fn open_document(v: &Value) -> bool {
    const OK: [&str; 21] = ["pdf", "doc", "docx", "docm", "odt", "rtf", "pages", "xls", "xlsx", "xlsm", "xlsb", "ods", "numbers", "csv", "tsv", "ppt", "pptx", "pptm", "odp", "key", ""];
    local(v).is_some_and(|p| { let e = ext(&p); !e.is_empty() && OK.contains(&e.as_str()) && p.is_file() && open(&show(&p)) })
}

// ── Previews ──
const MAX_TEXT: u64 = 2 << 20;
const MAX_OFFICE: u64 = 20 << 20;
/// A regular file's bytes. Opened without blocking and checked once open: a FIFO or device would never end.
fn read_regular(p: &Path, max: u64) -> Result<Vec<u8>, &'static str> {
    let f = fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(p).map_err(|e| if e.kind() == std::io::ErrorKind::PermissionDenied { "denied" } else { "missing" })?;
    if !f.metadata().is_ok_and(|m| m.is_file()) { return Err("not-file"); }
    let mut b = vec![];
    f.take(max + 1).read_to_end(&mut b).map_err(|_| "missing")?;
    if b.len() as u64 > max { Err("too-large") } else { Ok(b) }
}
pub fn text_preview(v: &Value) -> Value {
    let e = |m: &str| json!({ "error": m });
    let Some(p) = local(v) else { return e("Invalid path") };
    match read_regular(&p, MAX_TEXT) {
        Err("not-file") => e("Not a file"),
        Err("too-large") => e("File is too large to preview (2 MB limit)"),
        Err(_) => e("Cannot preview this file as text"),
        Ok(b) if b.contains(&0) => e("Binary files cannot be previewed"),
        Ok(b) => String::from_utf8(b).map_or_else(|_| e("Cannot preview this file as text"), |t| json!({ "text": t.strip_prefix('\u{feff}').unwrap_or(&t) })),
    }
}
/// .xlsx / .xlsm: the XML parts the page needs to draw the sheets.
pub fn office_preview(v: &Value) -> Value {
    let e = |m: String, ext| if ext { json!({ "error": m, "external": true }) } else { json!({ "error": m }) };
    let Some(p) = local(v) else { return e("Invalid path".into(), false) };
    let kind = ext(&p);
    if kind != "xlsx" && kind != "xlsm" { return e("Not an Office file".into(), false); }
    let want = |n: &str| n.strip_prefix("xl/").is_some_and(|r| matches!(r, "workbook.xml" | "_rels/workbook.xml.rels" | "sharedStrings.xml" | "styles.xml") || r.strip_prefix("worksheets/").is_some_and(|w| w.ends_with(".xml") && w.len() > 4 && !w.contains('/')));
    match read_regular(&p, MAX_OFFICE) {
        Err("not-file") => e("Not a file".into(), false),
        Err("too-large") => e("File is too large to preview (20 MB limit)".into(), true),
        r => r.ok().and_then(|b| unzip(&b, want)).map_or_else(|| e(format!("Couldn’t preview this .{kind} file"), true), |parts| json!({ "kind": kind, "parts": parts })),
    }
}
/// Entries whose name matches, as text. Stored and deflated only, as Office writes them; capped, so no zip bombs.
fn unzip(b: &[u8], want: impl Fn(&str) -> bool) -> Option<Value> {
    let u16_ = |i: usize| Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize);
    let u32_ = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize);
    let last = b.len().checked_sub(22)?;
    let end = (last.saturating_sub(65535)..=last).rev().find(|i| u32_(*i) == Some(0x06054b50))?;
    let mut at = u32_(end + 16)?;
    let mut parts = serde_json::Map::new();
    for _ in 0..u16_(end + 10)? {
        if u32_(at)? != 0x02014b50 { return None; }
        let (method, size, n, local) = (u16_(at + 10)?, u32_(at + 20)?, u16_(at + 28)?, u32_(at + 42)?);
        let name = String::from_utf8_lossy(b.get(at + 46..at + 46 + n)?).into_owned();
        at += 46 + n + u16_(at + 30)? + u16_(at + 32)?;
        if !want(&name) || (method != 0 && method != 8) { continue; }
        let start = local + 30 + u16_(local + 26)? + u16_(local + 28)?;
        let data = b.get(start..start + size)?;
        let mut out = vec![];
        if method == 0 { out.extend(data); } else { flate2::read::DeflateDecoder::new(data).take(MAX_OFFICE + 1).read_to_end(&mut out).ok()?; }
        if out.len() as u64 > MAX_OFFICE { return None; }
        parts.insert(name, String::from_utf8_lossy(&out).into_owned().into());
    }
    Some(parts.into())
}
fn media_type(e: &str) -> Option<&'static str> {
    Some(match e { "wav" => "audio/wav", "mp3" => "audio/mpeg", "ogg" | "oga" | "opus" => "audio/ogg", "flac" => "audio/flac", "m4a" => "audio/mp4", "aac" => "audio/aac", "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm", "mov" => "video/quicktime", "mkv" => "video/x-matroska", "ogv" => "video/ogg", "avif" => "image/avif", "ico" => "image/x-icon", "pdf" => "application/pdf", _ => return None })
}
pub fn sniff_image(b: &[u8]) -> Option<&'static str> {
    if b.len() < 12 { return None; }
    if b.starts_with(b"\x89PNG") { Some("image/png") } else if b.starts_with(&[0xff, 0xd8, 0xff]) { Some("image/jpeg") } else if b.starts_with(b"GIF8") { Some("image/gif") }
    else if b.starts_with(b"RIFF") && &b[8..12] == b"WEBP" { Some("image/webp") } else if b.starts_with(b"BM") { Some("image/bmp") } else { None }
}
/// Terminal output is untrusted: only a regular file whose bytes really are an image is returned, anything else gets a reason.
/// SVG, audio and video only for callers that ask.
pub fn read_image(v: &Value, o: &Value) -> Value {
    let e = |m: &str| json!({ "error": m });
    let Some(p) = local(v) else { return e("invalid") };
    let x = ext(&p);
    let svg = o["svg"] == true && x == "svg";
    let media = if o["media"].as_bool() == Some(true) { media_type(&x) } else { None };
    if !svg && media.is_none() && !matches!(x.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp") { return e("invalid"); }
    if o["probe"].as_bool() == Some(true) { return if p.is_file() { json!({ "ok": true }) } else { e("missing") }; } // existence only
    if let Some(n) = p.metadata().ok().filter(|m| m.is_file() && m.len() > 20 << 20).map(|m| m.len()) { return json!({ "error": "too-large", "size": n }); }
    let b = match read_regular(&p, 20 << 20) { Ok(b) => b, Err("not-file") => return e("missing"), Err(m) => return e(m) };
    let t = media.or_else(|| if svg { is_svg(&b).then_some("image/svg+xml") } else { sniff_image(&b) });
    t.map_or_else(|| e("not-image"), |t| json!({ "mediaType": t, "data": b64(&b), "size": b.len() }))
}
fn is_svg(b: &[u8]) -> bool {
    regex::Regex::new(r"(?is)^\u{feff}?\s*(<\?xml[^>]*>\s*)?(<!--.*?-->\s*)*(<!DOCTYPE[^>]*>\s*)?<svg[\s>]").unwrap().is_match(&String::from_utf8_lossy(&b[..b.len().min(4096)]))
}
pub fn info(v: &Value) -> Value { local(v).and_then(|p| p.metadata().ok()).filter(|m| m.is_file()).map_or(Value::Null, |m| json!({ "size": m.len() })) }

/// A file dropped on a terminal from another app: kept in its own private folder, under its own name.
pub fn save_dropped(name: &Value, bytes: &Value, root: &Path) -> Res<Value> {
    let b = bytes_arg(bytes).filter(|b| b.len() <= 64 << 20).ok_or("Dropped files must be at most 64 MiB each")?;
    let name = name.as_str().filter(|n| !n.contains('\0')).ok_or("Invalid dropped filename")?.replace('\\', "/");
    let base = name.trim_end_matches('/').rsplit('/').next().filter(|n| !matches!(*n, "" | "." | "..")).unwrap_or("drop");
    let dir = root.join(format!("terminalvibe-drop-{}", random36(8)));
    let file = dir.join(base);
    let go = || { fs::DirBuilder::new().mode(0o700).create(&dir)?; fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&file)?.write_all(&b) };
    go().map_err(|e: std::io::Error| { let _ = fs::remove_dir_all(&dir); e.to_string() })?;
    Ok(json!(file))
}

// ── Backgrounds and workspace icons: ~/.terminalvibe/images, named by their content ──
fn image_name(v: &Value) -> Option<&str> { v.as_str().filter(|i| !i.is_empty() && !i.starts_with('.') && i.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))) }
fn data_url(s: &str) -> Option<Vec<u8>> {
    let (head, body) = s.strip_prefix("data:")?.split_once(',')?;
    if head.ends_with(";base64") { unb64(body) } else { Some(url::form_urlencoded::parse(format!("x={}", body.replace('+', "%2B").replace('&', "%26")).as_bytes()).next()?.1.into_owned().into_bytes()) }
}
pub fn write_images(list: &Value) -> Value {
    let dir = config_dir().join("images");
    let _ = fs::create_dir_all(&dir);
    let Some(list) = list.as_array() else { return json!([]) };
    let (mut keep, mut written) = (std::collections::HashSet::new(), vec![]);
    for img in list {
        let Some(id) = image_name(&img["id"]) else { continue };
        keep.insert(id.to_owned());
        let f = dir.join(id);
        if f.exists() || img["dataUrl"].as_str().and_then(data_url).is_some_and(|b| fs::write(f, b).is_ok()) { written.push(id); }
    }
    // Remove what neither this save nor any profile on disk uses. (Every profile: they share the folder.)
    fn refs(v: &Value, keep: &mut std::collections::HashSet<String>) {
        match v {
            Value::Object(m) => match m.get("image").and_then(Value::as_str) { Some(i) if m.len() == 1 => { keep.insert(i.into()); } _ => m.values().for_each(|v| refs(v, keep)) },
            Value::Array(a) => a.iter().for_each(|v| refs(v, keep)),
            _ => {}
        }
    }
    let states: Vec<PathBuf> = fs::read_dir(config_dir().join("profiles")).into_iter().flatten().flatten().map(|e| e.path()).chain([config_dir().join("state.json")]).collect();
    for s in states { if let Some(v) = crate::config::read_json(&s) { refs(&v, &mut keep); } }
    for e in fs::read_dir(&dir).into_iter().flatten().flatten() { if !keep.contains(&*e.file_name().to_string_lossy()) { let _ = fs::remove_file(e.path()); } }
    json!(written)
}
pub fn read_stored_image(id: &Value) -> Value {
    let Some(b) = image_name(id).and_then(|i| fs::read(config_dir().join("images").join(i)).ok()) else { return Value::Null };
    let t = match ext(Path::new(id.as_str().unwrap())).as_str() { "jpg" | "jpeg" => "jpeg", "svg" => "svg+xml", "webp" => "webp", "gif" => "gif", _ => "png" };
    format!("data:image/{t};base64,{}", b64(&b)).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn previews_refuse_what_they_should() {
        let d = std::env::temp_dir().join(format!("tv-files-{}", random36(8)));
        fs::create_dir(&d).unwrap();
        let p = |n: &str| json!(d.join(n));
        fs::write(d.join("a.txt"), "hé").unwrap();
        fs::write(d.join("b.bin"), b"a\0b").unwrap();
        fs::write(d.join("fake.png"), "not really a png file").unwrap();
        fs::write(d.join("x.svg"), "<?xml version='1.0'?>\n<!-- a --><svg xmlns=''/>").unwrap();
        assert_eq!(text_preview(&p("a.txt")), json!({"text":"hé"}));
        assert!(text_preview(&p("b.bin"))["error"].as_str().unwrap().contains("Binary"));
        assert_eq!(text_preview(&json!("rel"))["error"], "Invalid path");
        #[cfg(unix)] {
            let c = std::ffi::CString::new(show(&d.join("fifo.png"))).unwrap();
            unsafe { libc::mkfifo(c.as_ptr(), 0o600) };
            assert_eq!(read_image(&p("fifo.png"), &json!({}))["error"], "missing");
        }
        assert_eq!(read_image(&p("fake.png"), &json!({}))["error"], "not-image");
        assert_eq!(read_image(&p("x.svg"), &json!({}))["error"], "invalid");
        assert_eq!(read_image(&p("x.svg"), &json!({"svg":true}))["mediaType"], "image/svg+xml");
        assert!(rename(&p("a.txt"), &json!("c.txt")) && !rename(&p("c.txt"), &json!("../x")) && !rename(&p("c.txt"), &json!("b.bin")));
        assert_eq!(create(&json!(d), &json!("n"), true), json!(d.join("n")));
        assert_eq!(create(&json!(d), &json!("n"), false), json!(false));
        assert_eq!(list_dir(&json!(d))[0]["name"], "n");
        #[cfg(unix)] trash_into(&d.join("c.txt"), &d.join("T")).unwrap();
        #[cfg(unix)] assert!(d.join("T/files/c.txt").exists() && fs::read_to_string(d.join("T/info/c.txt.trashinfo")).unwrap().contains("/c.txt\nDeletionDate=2"));
        let f = save_dropped(&json!("..\\e/v il.txt"), &json!({"$b64": b64(b"hi")}), &std::env::temp_dir()).unwrap();
        assert!(f.as_str().unwrap().replace('\\', "/").ends_with("/v il.txt"));
        fs::remove_dir_all(Path::new(f.as_str().unwrap()).parent().unwrap()).unwrap();
        fs::remove_dir_all(d).unwrap();
        assert_eq!(data_url("data:image/svg+xml,%3Csvg+a%3E").unwrap(), b"<svg+a>");
    }
}
