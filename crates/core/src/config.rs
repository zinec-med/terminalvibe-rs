//! ~/.terminalvibe: state files, profiles, themes, images, and small flags.
use crate::util::*;
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static ACTIVE: Mutex<Option<String>> = Mutex::new(None); // None: the legacy single state.json
static CLI_PROFILE: Mutex<Option<String>> = Mutex::new(None); // a profile made for one launch, deleted when it ends

fn themes_dir() -> PathBuf { config_dir().join("themes") }
fn images_dir() -> PathBuf { config_dir().join("images") }
fn profiles_dir() -> PathBuf { config_dir().join("profiles") }
fn meta_file() -> PathBuf { config_dir().join("profiles.json") }

/// The UI's own files: next to the program, or in the source tree.
pub fn ui_dir() -> PathBuf {
    let exe = std::env::current_exe().ok().and_then(|e| crate::util::real(e).ok()).and_then(|e| e.parent().map(|d| d.join("ui")));
    exe.filter(|d| d.join("index.html").exists()).map(|d| crate::util::real(d).unwrap_or_default()).unwrap_or_else(|| crate::util::real(concat!(env!("CARGO_MANIFEST_DIR"), "/../../ui/dist")).unwrap_or_default())
}
pub fn ensure_dirs() {
    for d in [themes_dir(), images_dir(), profiles_dir()] { if let Err(e) = fs::create_dir_all(&d) { eprintln!("[config] failed to create {}: {e}", d.display()); } }
}
pub fn read_json(p: &Path) -> Option<Value> { serde_json::from_slice(&fs::read(p).ok()?).ok() }
pub fn write_text(p: &Path, text: &str) -> bool {
    // To a new file first: a crash or a full disk while writing must not cost the user their workspaces.
    let real = crate::util::real(p).unwrap_or_else(|_| p.into());
    let tmp = real.with_extension(format!("tmp-{}", random36(6)));
    let done = fs::write(&tmp, text).and_then(|_| { if let Ok(m) = fs::metadata(&real) { fs::set_permissions(&tmp, m.permissions())?; } fs::rename(&tmp, &real) });
    if let Err(e) = &done { let _ = fs::remove_file(&tmp); eprintln!("[config] write failed: {}: {e}", p.display()); }
    done.is_ok()
}
pub fn write_json(p: &Path, v: &Value) -> bool { write_text(p, &serde_json::to_string_pretty(v).unwrap()) }

fn state_path_of(id: &str) -> Option<PathBuf> {
    (!id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')).then(|| profiles_dir().join(format!("{id}.json")))
}
/// What a profile has saved, as text.
pub fn state_of(id: &str) -> Option<String> { fs::read_to_string(state_path_of(id)?).ok() }
pub fn state_path() -> PathBuf { ACTIVE.lock().unwrap().as_deref().and_then(state_path_of).unwrap_or_else(|| config_dir().join("state.json")) }
pub fn activate(id: Option<String>) { *ACTIVE.lock().unwrap() = id; }

pub fn read_meta() -> Value {
    let none = || json!({ "active": null, "default": null, "profiles": [] });
    let Some(mut m) = read_json(&meta_file()).filter(|m| m["profiles"].is_array()) else { return none() };
    // Exactly one default, and it must be a real profile.
    if !m["profiles"].as_array().unwrap().is_empty() && !has(&m, m["default"].as_str().unwrap_or("")) {
        m["default"] = m["profiles"][0]["id"].clone();
        write_json(&meta_file(), &m);
    }
    m
}
pub fn has(meta: &Value, id: &str) -> bool { meta["profiles"].as_array().is_some_and(|p| p.iter().any(|p| p["id"] == id)) }
fn save(meta: Value) -> Value { write_json(&meta_file(), &meta); meta }

pub fn init_active() {
    let m = read_meta();
    if let Some(id) = m["active"].as_str().filter(|i| state_path_of(i).is_some()) { activate(Some(id.into())); }
}
/// A launch from the command line (`new`, `create`): the state goes to `profile`, or to a throw-away one.
pub fn begin_cli(profile: Option<&str>, state: &Value) {
    let mut meta = read_meta();
    match profile.filter(|p| has(&meta, p)) {
        Some(p) => { activate(Some(p.into())); meta["active"] = p.into(); save(meta); }
        None => {
            if let Some(p) = profile { eprintln!("[cli] profile not found: {p}"); }
            let id = format!("_cli_{}", base36(now_ms()));
            *CLI_PROFILE.lock().unwrap() = Some(id.clone());
            activate(Some(id));
        }
    }
    write_json(&state_path(), state);
}
pub fn end_cli() { if let Some(p) = CLI_PROFILE.lock().unwrap().take().as_deref().and_then(state_path_of) { let _ = fs::remove_file(p); } }

/// The state file as text, for the page to parse. None when there is none, or it is damaged.
pub fn read_state() -> Option<Box<serde_json::value::RawValue>> { serde_json::from_slice(&fs::read(state_path()).ok()?).ok() }

/// The page writes its whole state often. It arrives as JSON and goes to disk as the same bytes: only the few settings the
/// backend itself uses are looked at.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct StateHints { pub boot_bg: Option<Value>, pub notify_on_command_finish: Option<Value> }

pub fn boot_bg() -> String { fs::read_to_string(config_dir().join("boot-bg")).ok().map(|s| s.trim().to_owned()).filter(|s| is_hex_colour(s)).unwrap_or_else(|| "#1e1e2e".into()) }
fn is_hex_colour(s: &str) -> bool { s.strip_prefix('#').is_some_and(|h| (3..=8).contains(&h.len()) && h.bytes().all(|c| c.is_ascii_hexdigit())) }
pub fn save_boot_bg(bg: &str) {
    static LAST: Mutex<String> = Mutex::new(String::new());
    let mut last = LAST.lock().unwrap();
    if is_hex_colour(bg) && *last != bg { last.clear(); last.push_str(bg); let _ = fs::write(config_dir().join("boot-bg"), bg); }
}

pub fn low_memory() -> bool { fs::read_to_string(config_dir().join("lowmem")).is_ok_and(|s| s.trim() == "1") }
pub fn set_low_memory(on: bool) { let f = config_dir().join("lowmem"); if on { let _ = fs::write(f, "1"); } else { let _ = fs::remove_file(f); } }

// ── Profiles ──
fn cut(s: &str, n: usize) -> String { s.chars().take(n).collect() }
pub fn profiles_list() -> Value {
    let mut m = read_meta();
    if m["profiles"].as_array().unwrap().is_empty() {
        // First run: what was saved before profiles existed becomes the default one.
        m = json!({ "active": "default", "default": "default", "profiles": [{ "id": "default", "name": "Default", "avatar": "" }] });
        let _ = fs::copy(config_dir().join("state.json"), profiles_dir().join("default.json"));
        return save(m);
    }
    m
}
pub fn profile_create(a: &Value) -> Value {
    let id = format!("{}-{}", base36(now_ms()), random36(6));
    let mut m = read_meta();
    let name = a["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Profile");
    m["profiles"].as_array_mut().unwrap().push(json!({ "id": id, "name": cut(name, 40), "avatar": a["avatar"].as_str().unwrap_or("") }));
    write_json(&state_path_of(&id).unwrap(), &json!({}));
    save(m)
}
pub fn profile_update(a: &Value) -> Value {
    let mut m = read_meta();
    let Some(p) = m["profiles"].as_array_mut().unwrap().iter_mut().find(|p| p["id"] == a["id"] && !p["id"].is_null()) else { return m };
    if let Some(n) = a["name"].as_str() { p["name"] = cut(n, 40).into(); }
    if let Some(v) = a.get("avatar") { p["avatar"] = v.clone(); }
    save(m)
}
pub fn profile_delete(id: &str) -> Value {
    let mut m = read_meta();
    let list = m["profiles"].as_array_mut().unwrap();
    if list.len() <= 1 { return m; } // never the last one
    list.retain(|p| p["id"] != id);
    let first = list[0]["id"].clone();
    if m["active"] == id { m["active"] = first.clone(); }
    if m["default"] == id { m["default"] = first; }
    if ACTIVE.lock().unwrap().as_deref() == Some(id) { activate(m["active"].as_str().map(Into::into)); }
    if let Some(p) = state_path_of(id) { let _ = fs::remove_file(p); }
    save(m)
}
pub fn profile_set_default(id: &str) -> Value {
    let mut m = read_meta();
    if !has(&m, id) { return m; }
    m["default"] = id.into();
    save(m)
}
/// Make `id` the active profile; false when there is no such profile.
pub fn profile_switch(id: &str) -> bool {
    let mut m = read_meta();
    if !has(&m, id) { return false; }
    m["active"] = id.into();
    save(m);
    activate(Some(id.into()));
    true
}
