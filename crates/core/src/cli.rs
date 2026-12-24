//! `terminalvibe new|create|list|close|attach`: tab specs and YAML files become the saved state the window opens with.
use crate::config;
use crate::util::*;
use serde_json::{json, Map, Value};
use std::io::Read;

pub const USAGE: &str = include_str!("cli_usage.txt");

#[derive(Debug, PartialEq, Clone)]
pub enum Op { Tab(String), Split(&'static str, String), Back }
#[derive(Debug, PartialEq, Clone, Default)]
pub struct Workspace { pub name: Option<String>, pub ops: Vec<Op> }
#[derive(Debug, PartialEq, Clone, Default)]
pub struct Opts { pub cmd: Option<String>, pub profile: Option<String>, pub cwd: Option<String>, pub workspaces: Vec<Workspace>, pub file: Option<String>, pub filters: Vec<String>, pub name: Option<String> }

pub fn parse(argv: &[String]) -> Opts {
    let help = argv.iter().any(|a| a == "--help" || a == "-h");
    let at = argv.iter().position(|a| !a.starts_with('-'));
    let mut o = Opts::default();
    if help { o.cmd = Some("help".into()); return o; }
    let Some(at) = at else { return o };
    let cmd = argv[at].clone();
    let rest: Vec<String> = argv.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, a)| a.clone()).collect();
    o.cmd = Some(cmd.clone());
    let mut it = rest.into_iter();
    while let Some(f) = it.next() {
        match (cmd.as_str(), f.as_str()) {
            (_, "--profile") => o.profile = it.next(),
            (_, "--cwd") => o.cwd = it.next(),
            ("new", "--workspace") => o.workspaces.push(Workspace { name: it.next(), ops: vec![] }),
            ("new", "-t" | "--tab" | "-s" | "--split" | "--split-back") => {
                if o.workspaces.is_empty() { if f == "--split-back" { continue; } o.workspaces.push(Workspace::default()); }
                let ops = &mut o.workspaces.last_mut().unwrap().ops;
                match f.as_str() {
                    "--split-back" => ops.push(Op::Back),
                    "-t" | "--tab" => ops.extend(it.next().map(Op::Tab)),
                    _ => { let row = it.next().is_some_and(|d| d.starts_with('h')); ops.extend(it.next().map(|s| Op::Split(if row { "row" } else { "column" }, s))); }
                }
            }
            ("new", _) if !f.starts_with('-') && o.workspaces.is_empty() => o.workspaces.push(Workspace { name: Some(f), ops: vec![] }),
            ("create", "-f" | "--file") => o.file = it.next(),
            ("create", "-w" | "--workspace") => o.filters.extend(it.next()),
            ("close" | "attach", _) if !f.starts_with('-') && o.name.is_none() => o.name = Some(f),
            _ => {}
        }
    }
    o
}

fn id(prefix: &str) -> String { format!("{prefix}-{}-{}", base36(now_ms()), random36(6)) }

/// Quote-aware split of a tab's command.
pub fn split_args(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut quote) = (vec![], String::new(), None);
    for c in s.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => quote = Some(c),
            (None, ' ' | '\t') => if !cur.is_empty() { out.push(std::mem::take(&mut cur)); },
            (None, c) => cur.push(c),
        }
    }
    if !cur.is_empty() { out.push(cur); }
    out
}

fn browser(label: &str, url: Option<&str>) -> Value { json!({ "id": id("br"), "label": label, "type": "browser", "url": url.filter(|u| !u.is_empty()).unwrap_or("about:blank") }) }
fn terminal(label: &str, cmd: Option<&str>, cwd: Option<&str>) -> Value {
    let mut e = json!({ "id": id("tm"), "label": label, "type": "terminal", "pending": true });
    if let Some(c) = cmd.filter(|c| !c.trim().is_empty()) { e["argv"] = json!(split_args(c)); }
    if let Some(c) = cwd { e["cwd"] = c.into(); }
    e
}
/// "name" | "name:type" | "name:type:cmd_or_url"
fn from_spec(s: &str, cwd: Option<&str>) -> Value {
    if let Some((label, rest)) = s.split_once(':').filter(|(l, _)| !l.is_empty()) {
        let (kind, arg) = rest.split_once(':').map_or((rest, None), |(k, a)| (k, Some(a)));
        if kind == "browser" { return browser(label, arg); }
        if kind == "terminal" { return terminal(label, arg, cwd); }
    }
    terminal(s, None, cwd)
}
fn group(entry: Value) -> Value { json!({ "type": "group", "id": id("g"), "activeTermId": entry["id"], "_history": [], "terminals": [entry] }) }
fn split(direction: &str, children: Vec<Value>) -> Value {
    let size = json!(100.0 / children.len() as f64);
    let size = if size == json!(50.0) { json!(50) } else { size };
    json!({ "type": "split", "id": id("sp"), "direction": direction, "sizes": vec![size; children.len()], "children": children })
}

fn layout(ops: &[Op], cwd: Option<&str>) -> Option<Value> {
    let mut root: Option<Value> = None;
    let mut depth = 0; // splits from the root to the pane the next op applies to: always the second child
    fn cur(root: &mut Value, depth: usize) -> &mut Value { (0..depth).fold(root, |n, _| &mut n["children"][1]) }
    for op in ops {
        match (op, &mut root) {
            (Op::Tab(s), None) => root = Some(group(from_spec(s, cwd))),
            (Op::Tab(s), Some(r)) => {
                // After --split-back the cursor is on a split: its first pane takes the tab.
                let mut n = cur(r, depth);
                while n["type"] == "split" { n = &mut n["children"][0]; }
                n["terminals"].as_array_mut().unwrap().push(from_spec(s, cwd));
            }
            (Op::Split(_, s), None) => root = Some(group(from_spec(s, cwd))),
            (Op::Split(d, s), Some(r)) => {
                let n = cur(r, depth);
                let old = n.take();
                *n = split(d, vec![old, group(from_spec(s, cwd))]);
                depth += 1;
            }
            (Op::Back, _) => depth = depth.saturating_sub(1),
        }
    }
    root
}
fn first_term(n: &Value) -> Value { if n["type"] == "group" { n["terminals"][0]["id"].clone() } else { first_term(&n["children"][0]) } }

fn state(list: Vec<(Option<String>, Value)>) -> Value {
    let (mut workspaces, mut order) = (vec![], vec![]);
    for (i, (name, layout)) in list.into_iter().enumerate() {
        let ws = id("ws");
        let label = name.filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Workspace {}", i + 1));
        workspaces.push(json!({ "id": ws, "label": label, "activeTermId": first_term(&layout), "layout": layout }));
        order.push(json!({ "t": "ws", "id": ws }));
    }
    let active = workspaces.first().map_or(Value::Null, |w| w["id"].clone());
    json!({ "theme": "catppuccin-mocha", "workspaces": workspaces, "folders": [], "sideOrder": order, "activeWsId": active })
}

fn yaml_layout(tab: &Value, cwd: Option<&str>) -> Value {
    if tab["split"].is_object() {
        let mut own = tab.clone();
        own["split"] = Value::Null;
        let mut children = vec![yaml_layout(&own, cwd)];
        children.extend(tab["split"]["panes"].as_array().into_iter().flatten().map(|p| yaml_layout(p, cwd)));
        return split(if tab["split"]["direction"] == "horizontal" { "row" } else { "column" }, children);
    }
    let text = |k: &str| match &tab[k] { Value::String(s) if !s.is_empty() => Some(s.clone()), v @ (Value::Number(_) | Value::Bool(_)) => Some(v.to_string()), _ => None };
    let name = text("name");
    group(if tab["type"] == "browser" { browser(name.as_deref().unwrap_or("browser"), text("url").as_deref()) }
        else { terminal(name.as_deref().unwrap_or("term"), text("command").or_else(|| text("cmd")).as_deref(), cwd) })
}
pub fn state_from_yaml(text: &str, filters: &[String], cwd: Option<&str>) -> Res<Value> {
    let data: Value = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
    let list = data["workspaces"].as_array().or(data.as_array()).cloned().unwrap_or_default();
    let mut out = vec![];
    for w in list {
        let name = w["name"].as_str().map(str::to_owned);
        if !filters.is_empty() && !name.as_ref().is_some_and(|n| filters.contains(n)) { continue; }
        let mut layout: Option<Value> = None;
        for t in w["tabs"].as_array().into_iter().flatten() {
            let mut node = yaml_layout(t, cwd);
            layout = Some(match layout {
                None => node,
                Some(mut l) if l["type"] == "group" && node["type"] == "group" => { l["terminals"].as_array_mut().unwrap().append(node["terminals"].as_array_mut().unwrap()); l }
                Some(l) => split("column", vec![l, node]),
            });
        }
        out.extend(layout.map(|l| (name, l)));
    }
    Ok(state(out))
}

/// The state `new` and `create` open with.
pub fn launch_state(o: &Opts) -> Res<Value> {
    if o.cmd.as_deref() == Some("create") {
        let file = o.file.as_deref().ok_or("create needs -f FILE (or -f - for stdin)")?;
        let mut text = String::new();
        if file == "-" { std::io::stdin().read_to_string(&mut text).map_err(|e| e.to_string())?; }
        else { text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?; }
        return state_from_yaml(&text, &o.filters, o.cwd.as_deref());
    }
    Ok(state(o.workspaces.iter().filter_map(|w| Some((w.name.clone(), layout(&w.ops, o.cwd.as_deref())?))).collect()))
}

fn select(o: &Opts) -> Option<Map<String, Value>> {
    let meta = config::read_meta();
    let active = o.profile.as_deref().filter(|p| config::has(&meta, p)).or(if o.profile.is_none() { meta["active"].as_str() } else { None });
    config::activate(active.map(Into::into));
    match config::read_json(&config::state_path()) { Some(Value::Object(m)) if m.get("workspaces").is_some_and(Value::is_array) => Some(m), _ => None }
}
fn find(state: &Map<String, Value>, name: &str) -> Option<usize> { state["workspaces"].as_array()?.iter().position(|w| w["label"] == name) }

pub fn list(o: &Opts) -> String {
    let Some(st) = select(o) else { return "No workspaces.\n".into() };
    fn walk(n: &Value, out: &mut Vec<String>) {
        if n["type"] == "group" { for t in n["terminals"].as_array().into_iter().flatten() { out.push(format!("{}{}", t["label"].as_str().unwrap_or(""), if t["type"] == "browser" { " (browser)" } else { "" })); } }
        else { for c in n["children"].as_array().into_iter().flatten() { walk(c, out); } }
    }
    let mut out = String::new();
    for w in st["workspaces"].as_array().unwrap() {
        let mut names = vec![];
        walk(&w["layout"], &mut names);
        out += w["label"].as_str().unwrap_or("");
        if !names.is_empty() { out += " — "; out += &names.join(", "); }
        out.push('\n');
    }
    if out.is_empty() { "No workspaces.\n".into() } else { out }
}
pub fn close(o: &Opts) -> String {
    let name = o.name.as_deref().unwrap_or("");
    let Some(mut st) = select(o) else { return "No state.\n".into() };
    let Some(i) = find(&st, name) else { return format!("Workspace \"{name}\" not found.\n") };
    let list = st["workspaces"].as_array_mut().unwrap();
    let gone = list.remove(i)["id"].clone();
    let first = list.first().map_or(Value::Null, |w| w["id"].clone());
    if st.get("activeWsId") == Some(&gone) { st["activeWsId"] = first; }
    if let Some(Value::Array(s)) = st.get_mut("sideOrder") { s.retain(|x| x["id"] != gone); }
    config::write_json(&config::state_path(), &Value::Object(st));
    format!("Closed \"{name}\".\n")
}
/// What the window needs done before it opens.
pub fn prepare(o: &Opts) -> Res<()> {
    match o.cmd.as_deref() { Some("new" | "create") => { let s = launch_state(o)?; config::begin_cli(o.profile.as_deref(), &s); Ok(()) } Some("attach") => attach(o), _ => Ok(()) }
}
/// Make a workspace the one the window opens on.
pub fn attach(o: &Opts) -> Res<()> {
    let name = o.name.as_deref().unwrap_or("");
    let mut st = select(o).ok_or("No state.")?;
    let i = find(&st, name).ok_or_else(|| format!("Workspace \"{name}\" not found."))?;
    let id = st["workspaces"][i]["id"].clone();
    st.insert("activeWsId".into(), id);
    config::write_json(&config::state_path(), &Value::Object(st));
    Ok(())
}
