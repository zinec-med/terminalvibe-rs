//! Suggestions for the chat input: a folder's files (@) and an agent's slash commands (/), built-in and the user's own.
use crate::util::*;
use crate::{config, context::claude_dir, transcript::truthy};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX: usize = 8000;
const SKIP: [&str; 13] = [".git", "node_modules", "dist", "build", "out", ".next", ".cache", "target", "vendor", "__pycache__", ".venv", "venv", "coverage"];

// ── Files ──
fn walk(cwd: &Path) -> Vec<String> {
    let (mut files, mut queue) = (vec![], VecDeque::from([String::new()]));
    while let Some(rel) = queue.pop_front().filter(|_| files.len() < MAX) {
        for (name, e) in entries(&cwd.join(&rel)) {
            let p = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            match e.file_type() { Ok(t) if t.is_dir() => if !SKIP.contains(&&*name) && !name.starts_with('.') { queue.push_back(p) }, Ok(t) if t.is_file() => files.push(p), _ => {} }
        }
    }
    files
}
/// A folder's files, relative: git's list when it is a repository, else a bounded walk. As JSON text, kept for 5 s.
pub fn files(cwd: &Value) -> Arc<str> {
    type Kept = Arc<Mutex<Option<(Instant, Arc<str>)>>>;
    static SEEN: Mutex<Vec<(PathBuf, Kept)>> = Mutex::new(vec![]);
    let Some(cwd) = cwd.as_str().map(PathBuf::from).filter(|p| p.is_absolute()) else { return r#"{"files":[],"dirs":[]}"#.into() };
    let slot = {
        let mut l = SEEN.lock().unwrap();
        match l.iter().find(|x| x.0 == cwd) { Some(x) => x.1.clone(), None => { if l.len() >= 32 { l.remove(0); } let s = Kept::default(); l.push((cwd.clone(), s.clone())); s } }
    };
    let mut slot = slot.lock().unwrap(); // a second asker waits for the first one's answer
    if let Some((_, v)) = slot.as_ref().filter(|x| x.0.elapsed() < Duration::from_secs(5)) { return v.clone(); }
    let o = run("git", &["ls-files", "-co", "--exclude-standard", "-z"], Some(&cwd), None, Duration::from_secs(4));
    let files = if o.ok { String::from_utf8_lossy(&o.out).split('\0').filter(|f| !f.is_empty()).take(MAX).map(Into::into).collect() } else { walk(&cwd) };
    let (mut dirs, mut known) = (vec![], HashSet::new());
    for f in &files { for (i, _) in f.match_indices('/').filter(|x| x.0 > 0) { if known.insert(&f[..i]) { dirs.push(&f[..i]); } } }
    let v: Arc<str> = json!({ "files": files, "dirs": dirs }).to_string().into();
    *slot = Some((Instant::now(), v.clone()));
    v
}

// ── Commands and skills on disk ──
fn entries(d: &Path) -> Vec<(String, std::fs::DirEntry)> {
    let mut l: Vec<_> = std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e)).collect();
    l.sort_by(|a, b| a.0.cmp(&b.0));
    l
}
/// A command file's description: its frontmatter's, else its first line with text.
fn describe(p: &Path) -> String {
    use std::io::Read;
    let mut b = vec![];
    if std::fs::File::open(p).and_then(|f| f.take(4096).read_to_end(&mut b)).is_err() { return String::new(); }
    let t = String::from_utf8_lossy(&b).replace("\r\n", "\n").replace('\r', "\n");
    let front = re!(r"^---\n([\s\S]*?)\n---").captures(&t);
    let body = front.as_ref().map_or(&*t, |m| &t[m[0].len()..]);
    let mut d = front.as_ref().and_then(|m| re!(r#"(?m)^description:\s*["']?(.*?)["']?\s*$"#).captures(m.get(1)?.as_str())).map_or(String::new(), |m| m[1].to_owned());
    // A YAML block (`>-`, `|`): the indented lines under it, folded into one line or kept.
    if re!(r"^[>|][+-]?$").is_match(&d) {
        if let Some(m) = re!(r"(?m)^description:.*\n((?:[ \t]+.*(?:\n|$)|\n)+)").captures(&front.as_ref().unwrap()[1]) { d = m[1].split('\n').map(str::trim).collect::<Vec<_>>().join(if d.starts_with('>') { " " } else { "\n" }).trim_end().to_owned(); }
    }
    let d = if d.is_empty() { body.split('\n').find(|l| !l.trim().is_empty()).unwrap_or("") } else { &d };
    d.trim_start_matches('#').trim().chars().take(1024).collect()
}
pub type Skill = Map<String, Value>;
fn skill(name: String, p: &Path) -> Skill { Map::from_iter([("name".into(), name.into()), ("description".into(), describe(p).into()), ("path".into(), json!(p))]) }
fn with(mut l: Vec<Skill>, k: &str, v: impl Into<Value>) -> Vec<Skill> { let v = v.into(); for s in &mut l { s.insert(k.into(), v.clone()); } l }
fn name(s: &Skill) -> &str { s.get("name").and_then(Value::as_str).unwrap_or("") }
/// The *.md files under a folder, "a:b" for those in sub-folders.
fn md(dir: &Path, prefix: &str, depth: u8) -> Vec<Skill> {
    let mut out = vec![];
    for (n, e) in entries(dir) {
        let p = e.path();
        if p.is_dir() { if depth < 16 { out.extend(md(&p, &format!("{prefix}{n}:"), depth + 1)); } } else if let Some(b) = n.strip_suffix(".md") { out.push(skill(format!("{prefix}{b}"), &p)); }
    }
    out
}
fn skills(dir: &Path) -> Vec<Skill> { entries(dir).into_iter().map(|(n, e)| (n, e.path().join("SKILL.md"))).filter(|x| x.1.exists()).map(|(n, p)| skill(n, &p)).collect() }
fn list(v: &Value) -> Vec<&str> { match v { Value::Array(a) => a.iter().filter_map(Value::as_str).collect(), Value::String(s) if !s.is_empty() => vec![s], _ => vec![] } }
fn json(p: &Path) -> Value { config::read_json(p).unwrap_or_default() }
/// Enabled plugins' commands and skills, "plugin:name" as the terminal shows them.
fn plugins(conf: &Path) -> Vec<Skill> {
    let (installed, on) = (json(&conf.join("plugins/installed_plugins.json")), json(&conf.join("settings.json")));
    let mut out = vec![];
    for (id, l) in installed["plugins"].as_object().into_iter().flatten() {
        let Some(dir) = l[0]["installPath"].as_str().filter(|d| !d.is_empty() && on["enabledPlugins"][id] != false).map(Path::new) else { continue };
        let m = json(&dir.join(".claude-plugin/plugin.json"));
        let plug = m["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(id.split('@').next().unwrap());
        let at = |k: &str| std::iter::once(k).chain(list(&m[k])).map(|p| normalize(&dir.join(p))).collect::<Vec<_>>();
        for mut c in at("commands").iter().flat_map(|d| md(d, "", 0)).chain(at("skills").iter().flat_map(|d| skills(d))) {
            let n = format!("{plug}:{}", name(&c));
            c.insert("source".into(), "app".into());
            c.insert("name".into(), n.into());
            out.push(c);
        }
    }
    out
}
/// One of each name and file; what the first lacks is filled in from later copies.
pub fn dedupe(l: Vec<Skill>) -> Vec<Skill> {
    let (mut out, mut at, mut seen): (Vec<Skill>, HashMap<String, usize>, HashSet<PathBuf>) = Default::default();
    for s in l {
        let n = name(&s);
        if n.is_empty() || !n.bytes().all(|c| c.is_ascii_alphanumeric() || b"_:.-".contains(&c)) { continue; }
        let real = s.get("path").and_then(Value::as_str).filter(|p| !p.is_empty()).map(|p| crate::util::real(p).unwrap_or_else(|_| resolve(p)));
        if let Some(i) = at.get(&n.to_lowercase()) {
            for k in ["description", "path", "source"] { if !out[*i].get(k).is_some_and(truthy) { if let Some(v) = s.get(k).filter(|v| truthy(v)) { out[*i].insert(k.into(), v.clone()); } } }
            seen.extend(real);
            continue;
        }
        if real.as_ref().is_some_and(|r| seen.contains(r)) { continue; }
        at.insert(n.to_lowercase(), out.len());
        seen.extend(real);
        out.push(s);
    }
    out
}
/// The folder's hidden one (.claude, .agents…) and its parents', up to home.
fn project_dirs(cwd: &str, sub: &str) -> Vec<PathBuf> {
    if !Path::new(cwd).is_absolute() { return vec![]; }
    let home = home();
    resolve(cwd).ancestors().take_while(|d| *d != home).map(|d| d.join(sub)).collect()
}
fn from(dir: &Path, source: &str) -> Vec<Skill> { with(skills(&dir.join("skills")), "source", source) }
fn from_all(dirs: Vec<PathBuf>, source: &str) -> Vec<Skill> { dirs.iter().flat_map(|d| from(d, source)).collect() }
pub fn agent_skills(cwd: &str) -> Vec<Skill> {
    dedupe([from_all(project_dirs(cwd, ".agents"), "project"), from_all(project_dirs(cwd, ".agent"), "project"), from(&home().join(".agents"), "personal"), from(&home().join(".agent"), "personal")].concat())
}
fn xdg(env: &Env) -> PathBuf { env.get("XDG_CONFIG_HOME").filter(|d| !d.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(".config")).join("opencode") }
pub fn opencode_skills(cwd: &str, env: &Env) -> Vec<Skill> { dedupe([from_all(project_dirs(cwd, ".opencode"), "project"), from(&xdg(env), "personal"), from(&home().join(".opencode"), "personal"), agent_skills(cwd)].concat()) }

// ── Antigravity ──
fn agy_config(env: &Env) -> PathBuf { env.get("GEMINI_DIR").filter(|d| !d.is_empty()).map(|d| home().join(d)).unwrap_or_else(|| home().join(".gemini")).join("config") }
struct Plugin { name: String, dir: PathBuf, project: bool, manifest: Value }
fn agy_plugins(cwd: &str, env: &Env) -> Vec<Plugin> {
    let global = agy_config(env);
    let ws = [project_dirs(cwd, ".agents"), project_dirs(cwd, ".agent")].concat();
    // config.json turns a plugin on or off over its own plugin.json, the workspace's over the global one.
    let mut over = Map::new();
    for d in std::iter::once(&global).chain(ws.iter().rev()) { if let Value::Object(m) = &json(&d.join("config.json"))["plugins"] { over.extend(m.clone()); } }
    let scan = |root: &Path, project: bool| -> Vec<Plugin> {
        entries(&root.join("plugins")).into_iter().filter(|(n, e)| !n.starts_with('.') && e.path().is_dir()).filter_map(|(n, e)| {
            let dir = e.path();
            let manifest = ["plugin.json", ".antigravity-plugin/plugin.json", ".gemini-plugin/plugin.json"].iter().find_map(|p| config::read_json(&dir.join(p)).filter(|m| m.is_object() || m.is_array())).unwrap_or_default();
            let on = over.get(&n).and_then(|o| o["enabled"].as_bool()).unwrap_or(manifest["disabled"] != true);
            on.then(|| Plugin { name: if truthy(&manifest["name"]) { crate::transcript::text(&manifest["name"]) } else { n }, dir, project, manifest })
        }).collect()
    };
    ws.iter().flat_map(|d| scan(d, true)).chain(scan(&global, false)).collect()
}
pub fn agy_skills(cwd: &str, env: &Env) -> Vec<Skill> {
    let plugs = agy_plugins(cwd, env);
    let of = |project: bool| -> Vec<Skill> {
        plugs.iter().filter(|p| p.project == project).flat_map(|p| {
            let mut dirs: Vec<PathBuf> = vec![];
            for s in std::iter::once("skills").chain(list(&p.manifest["skills"])) { let d = normalize(&p.dir.join(s)); if !dirs.contains(&d) { dirs.push(d); } }
            with(with(dirs.iter().flat_map(|d| skills(d)).collect(), "source", "app"), "plugin", &*p.name)
        }).collect()
    };
    dedupe([from_all(project_dirs(cwd, ".agents"), "project"), from_all(project_dirs(cwd, ".agent"), "project"), of(true), from(&agy_config(env), "personal"), from(&home().join(".agents"), "personal"), from(&home().join(".agent"), "personal"), of(false)].concat())
}
/// Antigravity's MCP servers: its global file's and its enabled plugins'.
pub fn agy_mcp_servers(cwd: &str, env: &Env) -> Map<String, Value> {
    let plugs = agy_plugins(cwd, env);
    let mut out = Map::new();
    let mut add = |file: PathBuf, source: &str, plugin: Option<&str>| {
        for (n, c) in json(&file)["mcpServers"].as_object().into_iter().flatten() {
            let Some(mut c) = c.as_object().filter(|c| c.get("disabled") != Some(&true.into())).cloned() else { continue };
            c.insert("source".into(), source.into());
            if let Some(p) = plugin { c.insert("plugin".into(), p.into()); }
            c.insert("path".into(), json!(file));
            out.insert(n.clone(), c.into());
        }
    };
    add(agy_config(env).join("mcp_config.json"), "personal", None);
    for p in plugs.iter().filter(|p| !p.project) { add(p.dir.join("mcp_config.json"), "app", Some(&p.name)); }
    for p in plugs.iter().filter(|p| p.project).rev() { add(p.dir.join("mcp_config.json"), "project", Some(&p.name)); }
    out
}

// ── Claude Code ──
fn claude_config(env: &Env) -> PathBuf { env.get("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()).map(PathBuf::from).unwrap_or_else(claude_dir) }
fn claude_custom(cwd: &str, conf: &Path) -> Vec<Skill> {
    let own = |d: &Path, source: &str| with([md(&d.join("commands"), "", 0), skills(&d.join("skills"))].concat(), "source", source);
    let mut l: Vec<Skill> = project_dirs(cwd, ".claude").iter().flat_map(|d| own(d, "project")).collect();
    l.extend(own(conf, "personal"));
    // Skills synced from the claude.ai account: skills/synced/<bucket>/<skill>/SKILL.md.
    l.extend(with(entries(&conf.join("skills/synced")).into_iter().filter(|(n, e)| !n.starts_with('.') && e.file_type().is_ok_and(|t| t.is_dir())).flat_map(|(_, e)| skills(&e.path())).collect(), "source", "account"));
    l.extend(plugins(conf));
    l
}
fn table(t: &str) -> Vec<Skill> { t.lines().filter_map(|l| l.split_once('|')).map(|(n, d)| Map::from_iter([("name".into(), n.into()), ("description".into(), d.into())])).collect() }
fn builtin(harness: &str) -> Vec<Skill> {
    match harness {
        "claude" => table(include_str!("../data/claude-commands.txt")),
        "codex" => table(include_str!("../data/codex-commands.txt")),
        // The chat runs OpenCode through its server: only what the server can do.
        "opencode" => table("compact|compact the session to free up context"),
        "antigravity" => table("compact|Summarize the conversation to free up context"),
        _ => vec![],
    }
}
pub fn claude_skills(cwd: &str, env: &Env) -> Vec<Skill> {
    let conf = claude_config(env);
    let mut settings = vec![json(&conf.join("settings.json"))];
    for d in project_dirs(cwd, ".claude").iter().rev() { settings.extend(["settings.json", "settings.local.json"].map(|f| json(&d.join(f)))); }
    let mut over = Map::new();
    for s in &settings { if let Value::Object(m) = &s["skillOverrides"] { over.extend(m.clone()); } }
    let mut l = claude_custom(cwd, &conf);
    l.extend(agent_skills(cwd));
    if !settings.iter().any(|s| s["disableBundledSkills"] == true) { l.extend(with(builtin("claude").into_iter().filter(|c| ["batch", "claude-api", "code-review", "debug", "loop", "run", "simplify", "verify"].contains(&name(c))).collect(), "source", "system")); }
    dedupe(l).into_iter().filter(|s| over.get(name(s)).is_none_or(|v| v != "off")).collect()
}

pub fn commands(harness: &str, cwd: &str, env: &Env) -> Vec<Skill> {
    let own = match harness {
        "claude" => [claude_custom(cwd, &claude_config(env)), agent_skills(cwd)].concat(),
        "codex" => {
            let d = env.get("CODEX_HOME").filter(|d| !d.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(".codex"));
            let mut l = with(md(&d.join("prompts"), "", 0), "source", "personal");
            for c in &mut l { let n = format!("prompts:{}", name(c)); c.insert("name".into(), n.into()); }
            l
        }
        "antigravity" => with(agy_skills(cwd, env), "skill", true),
        "opencode" => {
            let files = |d: &Path, source: &str| with([md(&d.join("command"), "", 0), md(&d.join("commands"), "", 0)].concat(), "source", source);
            let conf = |j: Value, source: &str| -> Vec<Skill> { j["command"].as_object().into_iter().flatten().map(|(n, c)| Map::from_iter([("name".into(), json!(n)), ("description".into(), crate::transcript::text(&c["description"]).into()), ("source".into(), source.into())])).collect() };
            let mut l: Vec<Skill> = project_dirs(cwd, ".opencode").iter().flat_map(|d| [files(d, "project"), conf(json(&d.with_file_name("opencode.json")), "project")].concat()).collect();
            l.extend(files(&xdg(env), "personal"));
            l.extend(files(&home().join(".opencode"), "personal"));
            l.extend(conf(json(&xdg(env).join("opencode.json")), "personal"));
            l.extend(conf(env.get("OPENCODE_CONFIG_CONTENT").and_then(|c| serde_json::from_str(c).ok()).unwrap_or_default(), "personal"));
            l
        }
        _ => vec![],
    };
    // The chat's own: a side question opens a side chat instead of the terminal's overlay.
    let mut chat = table("side|Ask a side question in a new side chat\nbtw|Ask a side question in a new side chat\nfork|Go on in a copy of this thread: /fork try it another way\ngoal|Keep working until a goal is met: /goal all tests pass");
    if ["claude", "codex", "opencode", "antigravity", "cursor-agent"].contains(&harness) { chat.extend(table("login|Sign in to this agent, or switch account")); }
    if ["opencode", "antigravity"].contains(&harness) { chat.extend(table("skills|List available skills")); }
    let mut seen: HashSet<String> = ["model", "effort"].map(Into::into).into(); // the chat's model picker sets these
    [with(own, "custom", true), chat, builtin(harness)].concat().into_iter().filter(|c| seen.insert(name(c).to_owned())).collect()
}
