//! OpenCode 2.x: what differs from 1.x.
use serde_json::{json, Value};

/// 1.x arguments for the 2.x TUI, which reads the model and agent from its config, and that only with --standalone.
/// It has no --fork: a side chat forked from a session starts a new one.
pub fn tui_launch(argv: Vec<String>, config: Option<&str>) -> (Vec<String>, Option<String>) {
    let mut c = config.and_then(|c| serde_json::from_str::<Value>(c).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    let mut out = vec!["--standalone".to_owned()];
    let mut it = argv.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--model" | "-m" => if let Some(v) = it.next() { c["model"] = v.into(); },
            "--agent" => if let Some(v) = it.next() { c["default_agent"] = v.into(); },
            "--fork" => if let Some(i) = out.iter().rposition(|x| x == "--session") { out.drain(i..(i + 2).min(out.len())); },
            _ => out.push(a),
        }
    }
    (out, Some(c.to_string()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn tui_launch() {
        let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(super::tui_launch(v(&["--model", "p/m", "--agent", "plan", "--session", "s1"]), Some(r#"{"mcp":{}}"#)), (v(&["--standalone", "--session", "s1"]), Some(r#"{"mcp":{},"model":"p/m","default_agent":"plan"}"#.into())));
        assert_eq!(super::tui_launch(v(&["--auto", "--session", "f", "--fork"]), Some("bad")).0, v(&["--standalone", "--auto"]));
    }
}
