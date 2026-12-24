//! Model ids of the harnesses, from each one's own source: an agent can't guess them.
use super::runs::{child_env, title, HARNESSES};
use crate::transcript::text;
use crate::util::*;
use serde_json::Value;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

type Model = (String, String);
pub struct List { models: Option<Vec<Model>>, source: String }
fn claude() -> Vec<Model> { let v: Vec<Value> = serde_json::from_str(include_str!("../../data/agents/claude-models.json")).unwrap(); v.iter().map(|m| (text(&m["id"]), text(&m["name"]))).collect() }
/// The resolved program of an enabled harness, and its first arguments.
pub fn launch(h: &str) -> Option<(String, Vec<String>)> {
    let v: Value = serde_json::from_str(&env_var("TERMINALVIBE_DELEGATE_LAUNCH")?).ok()?;
    Some((v[h]["file"].as_str().filter(|f| !f.is_empty())?.into(), v[h]["args"].as_array().into_iter().flatten().map(text).collect()))
}
fn codex(env: &Env) -> (Option<Vec<Model>>, String) {
    let f = env.get("CODEX_HOME").filter(|h| !h.is_empty()).map_or_else(|| home().join(".codex"), Into::into).join("models_cache.json");
    let l: Option<Vec<Model>> = crate::config::read_json(&f).map(|d| d["models"].as_array().into_iter().flatten().filter(|m| m["visibility"] == "list").filter_map(|m| { let s = m["slug"].as_str().filter(|s| !s.is_empty())?; Some((s.into(), m["display_name"].as_str().filter(|n| !n.is_empty()).unwrap_or(s).into())) }).collect());
    (l.filter(|l| !l.is_empty()), show(&f))
}
fn opencode(env: &Env, cwd: &str) -> Option<Vec<Model>> {
    let (file, args) = launch("opencode")?;
    let args: Vec<&str> = args.iter().map(|a| &**a).chain(["models"]).collect();
    let o = run(&file, &args, Some(Path::new(cwd)), Some(env), Duration::from_secs(8));
    if o.timed_out { return None; }
    let mut l: Vec<Model> = vec![];
    for m in o.text().lines().map(str::trim).filter(|l| re!(r"^\S+/\S+$").is_match(l)) { if !l.iter().any(|x| x.0 == m) { l.push((m.into(), m.into())); } }
    Some(l).filter(|l| !l.is_empty())
}
/// A minute old at most. Those who ask at once wait for one answer.
type Slot = (String, Instant, Arc<OnceLock<Arc<List>>>);
fn list(h: &str, env: &Env, cwd: &str) -> Arc<List> {
    static CACHE: LazyLock<Mutex<Vec<Slot>>> = LazyLock::new(Default::default);
    let key = format!("{h}\0{}\0{cwd}", env.get("CODEX_HOME").map_or("", |s| s));
    let slot = { let mut c = CACHE.lock().unwrap(); c.retain(|s| s.1.elapsed() < Duration::from_secs(60)); match c.iter().find(|s| s.0 == key) { Some(s) => s.2.clone(), None => { let s = Arc::new(OnceLock::new()); c.push((key, Instant::now(), s.clone())); s } } };
    slot.get_or_init(|| Arc::new(match h {
        "claude" => List { models: Some(claude()), source: String::new() },
        "codex" => { let (models, source) = codex(env); List { models, source } }
        _ => List { models: opencode(env, cwd), source: "`opencode models`".into() },
    })).clone()
}
pub fn list_text(h: &Value) -> Option<String> {
    let one = |h: &str| -> String {
        let r = list(h, &child_env(h), &super::cwd());
        let Some(l) = &r.models else { return format!("{}: model list unavailable (source: {}); delegate_task will pass the model through unchecked — use a provider/model id for OpenCode, a gpt-… id for Codex.", title(h), r.source) };
        let head = if h == "claude" { "Claude Code aliases (each is the latest model of its family; a full claude-* id also works):".into() } else { format!("{} models (source: {}):", title(h), r.source) };
        std::iter::once(head).chain(l.iter().map(|(id, n)| if n == id { format!("- {id}") } else { format!("- {id} ({n})") })).collect::<Vec<_>>().join("\n")
    };
    if h.is_null() { let l: Vec<String> = std::thread::scope(|s| HARNESSES.map(|x| s.spawn(move || one(x.0))).map(|t| t.join().unwrap_or_default()).into()); return Some(l.join("\n")); }
    HARNESSES.iter().find(|x| *h == x.0).map(|x| one(x.0))
}
fn choices(l: &[String]) -> String { if l.len() > 40 { format!("{}, … ({} total — call list_models)", l[..40].join(", "), l.len()) } else { l.join(", ") } }
/// The agent's model as the harness takes it. None: the harness's default.
pub fn normalize(h: &str, raw: Option<&str>, env: &Env, cwd: &str) -> Res<Option<String>> {
    let Some(m) = raw.map(str::trim).filter(|m| !m.is_empty() && !m.eq_ignore_ascii_case("default")) else { return Ok(None) };
    let unknown = |l: &[String]| Err(format!("Unknown {} model \"{m}\". Valid models: {}. Call list_models for the current list, or omit model for the harness default.", title(h), choices(l)));
    if m.contains(char::is_whitespace) { return Err(format!("Invalid {} model \"{m}\": model ids contain no spaces. Call list_models for the valid models.", title(h))); }
    let ids: Vec<String> = list(h, env, cwd).models.iter().flatten().map(|x| x.0.clone()).collect();
    let hit = |b: &str| ids.iter().find(|i| *i == b).or_else(|| ids.iter().find(|i| i.eq_ignore_ascii_case(b))).cloned();
    match h {
        "claude" => match hit(m) {
            Some(i) => Ok(Some(i)),
            None if re!(r"(?i)^claude-[a-z0-9][a-z0-9.\-]*(\[\d+[mk]\])?$").is_match(m) => Ok(Some(m.to_lowercase())),
            None => unknown(&[ids, vec!["claude-<full model id, e.g. claude-opus-4-5-20250929>".into()]].concat()),
        },
        "codex" => if ids.is_empty() { Ok(Some(m.into())) } else { hit(m).map_or_else(|| unknown(&ids), |i| Ok(Some(i))) },
        _ => {
            // provider/model[#variant]
            let (base, variant) = m.find('#').map_or((m, ""), |i| m.split_at(i));
            if !base.contains('/') {
                let low = base.to_lowercase();
                let of = |f: &dyn Fn(&str) -> bool| ids.iter().filter(|i| f(&i.split_once('/').map_or("", |x| x.1).to_lowercase())).cloned().collect::<Vec<_>>();
                let mut l = of(&|s| s == low);
                if l.is_empty() { l = of(&|s| s.starts_with(&low)); }
                return match &l[..] {
                    [one] => Ok(Some(format!("{one}{variant}"))),
                    [] => Err(format!("OpenCode model \"{m}\" needs a provider: pass provider/model as listed by list_models (for example opencode/hy4-flash-free), or omit model for the harness default.")),
                    _ => Err(format!("\"{m}\" matches several OpenCode models: {}. Pass the full provider/model id.", choices(&l))),
                };
            }
            if ids.is_empty() { Ok(Some(m.into())) } else { hit(base).map_or_else(|| unknown(&ids), |i| Ok(Some(format!("{i}{variant}")))) }
        }
    }
}
