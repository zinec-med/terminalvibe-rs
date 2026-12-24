//! Agent skills: the bundled one is installed and kept current; any of the user's can be switched off by moving its folder
//! out of the agents' reach.
use crate::util::*;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

const NAME: &str = "terminalvibe-orchestration";
const FILES: [(&str, &[u8], u32); 3] = [
    ("SKILL.md", include_bytes!("../../../assets/skills/terminalvibe-orchestration/SKILL.md"), 0o644),
    ("scripts/tv.js", include_bytes!("../../../assets/skills/terminalvibe-orchestration/scripts/tv.js"), 0o755),
    ("agents/openai.yaml", include_bytes!("../../../assets/skills/terminalvibe-orchestration/agents/openai.yaml"), 0o644)];
const CONFLICT: &str = "Both active and inactive copies exist. Resolve these copies before toggling.";

struct Root { id: &'static str, label: &'static str, dir: PathBuf }
struct Skills { home: PathBuf, roots: Vec<Root> } // the first two get the bundled skill
fn skills(home: PathBuf, env: &Env) -> Skills {
    let v = |k: &str, d: PathBuf| env.get(k).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or(d);
    let mut roots: Vec<Root> = vec![];
    for r in [Root { id: "claude", label: "Claude", dir: v("CLAUDE_CONFIG_DIR", home.join(".claude")).join("skills") },
        Root { id: "codex", label: "Shared", dir: home.join(".agents/skills") },
        Root { id: "opencode", label: "OpenCode", dir: v("XDG_CONFIG_HOME", home.join(".config")).join("opencode/skills") },
        Root { id: "antigravity", label: "Antigravity", dir: v("ANTIGRAVITY_CONFIG_DIR", home.join(".gemini/config")).join("skills") },
        Root { id: "gemini", label: "Gemini", dir: home.join(".gemini/skills") }] {
        if roots.len() < 2 || !roots.iter().any(|o| normalize(&o.dir) == normalize(&r.dir)) { roots.push(r); }
    }
    Skills { home, roots }
}
fn exists(p: &Path) -> bool { fs::symlink_metadata(p).is_ok() }
fn valid(e: &str) -> bool { !e.is_empty() && e.len() <= 120 && !e.starts_with('.') && e != NAME && e.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.@+-".contains(&c)) }
fn skill_file(entry: &Path) -> Option<PathBuf> {
    let m = entry.metadata().ok()?;
    if m.is_dir() { Some(entry.join("SKILL.md")).filter(|p| exists(p)) } else { (m.is_file() && entry.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"))).then(|| entry.into()) }
}
fn squeeze(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ") }
/// The front matter's description, else the first line of prose.
fn describe(raw: &str) -> String {
    let raw = raw.replace("\r\n", "\n");
    let front = raw.strip_prefix("---\n").and_then(|r| r.find("\n---").map(|i| (&r[..i], &r[i + 4..])));
    if let Some((fm, _)) = front {
        let lines: Vec<&str> = fm.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            let Some(v) = l.strip_prefix("description").and_then(|r| r.trim_start().strip_prefix(':')) else { continue };
            let mut v = v.trim().to_owned();
            if matches!(v.as_str(), "" | ">" | "|" | ">-" | "|-") { v = lines[i + 1..].iter().take_while(|l| l.trim().is_empty() || l.starts_with([' ', '\t'])).map(|l| l.trim()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" "); }
            let v = v.strip_prefix(['"', '\'']).unwrap_or(&v);
            let v = squeeze(v.strip_suffix(['"', '\'']).unwrap_or(v));
            if !v.is_empty() { return v; }
        }
    }
    front.map_or(raw.as_str(), |f| f.1).lines().map(str::trim).find(|t| !t.is_empty() && !t.starts_with('#') && !t.starts_with("```") && !t.starts_with("---")).map(|t| squeeze(t).chars().take(220).collect()).unwrap_or_default()
}
fn description(p: &Path) -> String {
    use std::io::Read;
    let mut b = vec![];
    let _ = fs::File::open(p).and_then(|f| f.take(4096).read_to_end(&mut b));
    describe(&String::from_utf8_lossy(&b))
}

impl Skills {
    fn off(&self, r: &Root, name: &str) -> PathBuf { self.home.join(".terminalvibe/disabled-skills").join(r.id).join(name) }
    fn list(&self) -> Value {
        let own = &self.roots[..2];
        let state: Vec<(bool, bool)> = own.iter().map(|r| (exists(&r.dir.join(NAME)), exists(&self.off(r, NAME)))).collect();
        let file = own.iter().find_map(|r| skill_file(&r.dir.join(NAME)));
        let mut desc = file.as_ref().map(|f| description(f)).unwrap_or_default();
        if desc.is_empty() { desc = describe(&String::from_utf8_lossy(FILES[0].1)); }
        let mut out = vec![json!({ "id": "all", "name": NAME, "description": desc, "bundled": true, "sources": ["Claude", "Shared"], "path": own.iter().map(|r| show(&r.dir.join(NAME))).collect::<Vec<_>>().join("\n"),
            "skillFile": file.map(|f| show(&f)).unwrap_or_default(), "installed": state.iter().any(|s| s.0 || s.1), "enabled": state.iter().all(|s| s.0), "conflict": state.iter().any(|s| s.0 && s.1) })];
        struct Rec { entry: String, desc: String, sources: Vec<&'static str>, paths: Vec<String>, file: PathBuf, active: usize, conflict: bool }
        let mut all: Vec<Rec> = vec![];
        for r in &self.roots {
            let names = |d: &Path| -> Vec<String> { let mut v: Vec<String> = fs::read_dir(d).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| valid(n)).collect(); v.sort(); v };
            let (on, off) = (names(&r.dir), names(&self.off(r, "")));
            for n in on.iter().chain(off.iter().filter(|n| !on.contains(n))) {
                let active = on.contains(n);
                let path = if active { r.dir.join(n) } else { self.off(r, n) };
                let Some(file) = skill_file(&path) else { continue };
                let i = all.iter().position(|x| x.entry == *n).unwrap_or_else(|| { all.push(Rec { entry: n.clone(), desc: String::new(), sources: vec![], paths: vec![], file: file.clone(), active: 0, conflict: false }); all.len() - 1 });
                let x = &mut all[i];
                if !x.sources.contains(&r.label) { x.sources.push(r.label); }
                x.paths.push(show(&path));
                if x.desc.is_empty() { x.desc = description(&file); }
                if active { x.file = file; x.active += 1; }
                x.conflict |= active && off.contains(n);
            }
        }
        let name = |x: &Rec| x.entry.strip_suffix(".md").or(x.entry.strip_suffix(".MD")).unwrap_or(&x.entry).to_owned();
        all.sort_by_key(|x| name(x).to_lowercase());
        out.extend(all.iter().map(|x| json!({ "id": format!("skill:{}", x.entry), "name": name(x), "description": x.desc, "bundled": false, "sources": x.sources, "path": x.paths.join("\n"), "skillFile": x.file, "installed": true, "enabled": x.active > 0, "conflict": x.conflict })));
        out.into()
    }
    fn set(&self, id: &str, on: bool) -> Res<()> {
        let (name, roots): (&str, Vec<&Root>) = match id.strip_prefix("skill:") {
            Some(e) if valid(e) => (e, self.roots.iter().filter(|r| exists(&r.dir.join(e)) || exists(&self.off(r, e))).collect()),
            Some(_) => return Err("Unknown skill".into()),
            None => (NAME, self.roots.iter().take(if id == "all" { 2 } else { self.roots.len() }).filter(|r| id == "all" || r.id == id).collect()),
        };
        if roots.is_empty() { return Err(if name == NAME { "Unknown skill provider" } else { "Unknown skill" }.into()); }
        if roots.iter().any(|r| exists(&r.dir.join(name)) && exists(&self.off(r, name))) { return Err(CONFLICT.into()); }
        for r in roots {
            let (a, b) = (r.dir.join(name), self.off(r, name));
            let (from, to) = if on { (b, a) } else { (a, b) };
            if exists(&to) { continue; }
            fs::create_dir_all(to.parent().unwrap()).map_err(|e| e.to_string())?;
            if exists(&from) { fs::rename(from, to).map_err(|e| e.to_string())?; } // keeps the user's own files and links as they are
            else if on && name == NAME {
                // Written elsewhere first, so no agent finds half an installation.
                let tmp = r.dir.with_file_name(format!(".terminalvibe-install-{}", random36(6)));
                let done = write_bundled(&tmp).and_then(|_| fs::rename(&tmp, &to));
                let _ = fs::remove_dir_all(&tmp);
                done.map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
}
fn write_bundled(dir: &Path) -> std::io::Result<()> {
    for (f, bytes, mode) in FILES {
        let p = dir.join(f);
        if fs::read(&p).is_ok_and(|b| b == bytes) { continue; }
        fs::create_dir_all(p.parent().unwrap())?;
        fs::write(&p, bytes)?;
        crate::sys::set_mode(&p, mode)?;
    }
    Ok(())
}
/// The bundled skill's files, whether or not it is installed for an agent.
pub fn folder() -> Option<PathBuf> { let d = config_dir().join("skill").join(NAME); write_bundled(&d).ok().map(|_| d) }
pub fn list() -> Value { skills(home(), &env()).list() }
pub fn set_enabled(id: &Value, on: &Value) -> Res<Value> {
    let on = on.as_bool().ok_or("enabled must be a boolean")?;
    let s = skills(home(), &env());
    s.set(id.as_str().unwrap_or(""), on)?;
    Ok(s.list())
}
/// Bring installed copies up to date; links and the user's extra files are left alone.
pub fn sync() { for r in &skills(home(), &env()).roots[..2] { let d = r.dir.join(NAME); if fs::symlink_metadata(&d).is_ok_and(|m| m.is_dir()) { let _ = write_bundled(&d); } } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn install_disable_and_list() {
        let h = std::env::temp_dir().join(format!("tv-skills-{}", random36(8)));
        fs::create_dir_all(h.join(".claude/skills/mine")).unwrap();
        fs::write(h.join(".claude/skills/mine/SKILL.md"), "---\nname: mine\ndescription: >-\n  Does\n  things\n---\nbody").unwrap();
        let s = skills(h.clone(), &Env::new());
        s.set("all", true).unwrap();
        assert!(h.join(".agents/skills").join(NAME).join("scripts/tv.js").exists());
        s.set("skill:mine", false).unwrap();
        assert!(!h.join(".claude/skills/mine").exists() && h.join(".terminalvibe/disabled-skills/claude/mine/SKILL.md").exists());
        let l = s.list();
        assert_eq!((l[0]["enabled"].as_bool(), l[1]["name"].as_str(), l[1]["description"].as_str(), l[1]["enabled"].as_bool()), (Some(true), Some("mine"), Some("Does things"), Some(false)));
        assert!(s.set("skill:../x", true).is_err() && s.set("nope", true).is_err());
        fs::create_dir_all(h.join(".claude/skills/mine")).unwrap();
        assert_eq!(s.set("skill:mine", true).unwrap_err(), CONFLICT);
        fs::remove_dir_all(h).unwrap();
    }
}
