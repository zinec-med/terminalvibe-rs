//! ZCode's models and provider files. Its command line takes no model flag: a turn gets a copy of the user's provider
//! file with the model picked in it.
use crate::transcript::{mtime, truthy};
use crate::util::*;
use crate::config::read_json;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn v2() -> PathBuf { home().join(".zcode/v2") }
/// The reasoning levels of a model: ZCode's own rules, the last match wins.
fn levels() -> impl Fn(&str) -> Vec<Value> {
    let mut dirs = vec![v2().join("runtime/provider")];
    for _ in 0..3 { dirs = dirs.iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path())).collect(); }
    let newest = dirs.into_iter().map(|d| d.join("zcode-builtin.json")).filter_map(|p| Some((mtime(&p.metadata().ok()?), p))).max_by(|a, b| a.0.total_cmp(&b.0));
    let rules = newest.and_then(|n| read_json(&n.1)).unwrap_or_default();
    let rules: Vec<(regex::Regex, Vec<Value>)> = rules["config"]["modelConfigRules"]["modelRules"].as_array().into_iter().flatten().filter_map(|r| {
        let v = r["config"]["optionSpecs"]["reasoningLevel"]["values"].as_array().filter(|v| !v.is_empty())?;
        Some((regex::Regex::new(&format!("(?i)^(?:{})$", r["modelMatch"].as_str()?)).ok()?, v.clone()))
    }).collect();
    move |m| rules.iter().rev().find(|r| r.0.is_match(m)).map_or_else(|| vec![json!("disabled"), json!("enabled")], |r| r.1.clone())
}
/// The user's own providers. Account plans are left out: the command line doesn't see the desktop's account and would
/// quietly run another model.
pub fn models() -> Value {
    let (c, levels) = (read_json(&v2().join("provider_config.json")).unwrap_or_default(), levels());
    let mut out = vec![];
    for p in c["config"]["providerConfigRules"]["providerRules"].as_array().into_iter().flatten() {
        let Some(id) = p["providerId"].as_str().filter(|i| !i.is_empty() && !i.contains('/') && p["enabled"] != false) else { continue };
        let c = &p["config"];
        for m in c["modelOrder"].as_array().filter(|l| !l.is_empty()).or(c["personalModelIds"].as_array()).into_iter().flatten().filter_map(Value::as_str) {
            let v = levels(m);
            // On or off is the model's own default: only real levels are offered.
            let toggle = v.iter().any(|x| x == "disabled");
            out.push(json!({ "id": format!("{id}/{m}"), "name": format!("{m} · {}", p["providerName"].as_str().filter(|n| !n.is_empty()).unwrap_or("ZCode")), "efforts": if toggle { vec![json!("default")] } else { v.clone() }, "defaultEffort": if toggle { json!("default") } else { v.last().cloned().unwrap_or_default() } }));
        }
    }
    out.into()
}
/// Write the copy for "provider/model". Only the user can read it: it holds their API keys.
pub fn provider_file(file: &Path, model: &str, effort: &str) -> bool {
    use std::io::Write;
    use crate::sys::fs::OpenOptionsExt;
    let Some((p, m)) = model.split_once('/').filter(|x| !x.0.is_empty()) else { return false };
    let v = levels()(m);
    let level = v.iter().find(|x| *x == effort).or(v.last()).cloned().unwrap_or_default();
    let mut c = read_json(&v2().join("provider_config.json")).filter(truthy).unwrap_or_else(|| json!({ "schemaVersion": 1, "config": { "providerConfigRules": { "providerRules": [] }, "modelConfigRules": { "providerModelRules": [], "manualProviderModelRules": [] } } }));
    if !c["config"].is_object() { return false; }
    c["config"]["defaultModelSelection"] = json!({ "providerId": p, "modelId": m, "options": { "reasoningLevel": level } });
    if let Some(d) = file.parent() { let _ = std::fs::create_dir_all(d); }
    let _ = std::fs::remove_file(file); // so that it is made anew with its mode
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(file).and_then(|mut f| f.write_all(c.to_string().as_bytes())).is_ok()
}
