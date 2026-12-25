//! Words about changes, written by the small model of an agent: the message of a commit, a pull request's title and text. And opening that pull request.
use crate::agentcli::{answer, question};
use crate::git::{once, repo};
use crate::util::*;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Mutex;

/// So much of the changes is given, and so much of one file.
const ALL: usize = 12_000;
const ONE: usize = 3_000;
const TEMPLATES: [&str; 6] = [".github/pull_request_template.md", ".github/PULL_REQUEST_TEMPLATE.md", "pull_request_template.md", "PULL_REQUEST_TEMPLATE.md", "docs/pull_request_template.md", "docs/PULL_REQUEST_TEMPLATE.md"];
fn cut(t: &str, n: usize) -> &str { if t.len() <= n { return t; } let mut i = n; while !t.is_char_boundary(i) { i -= 1; } let t = &t[..i]; t.rfind('\n').map_or(t, |i| &t[..i]) }
/// The changes, not more than an agent needs: of a long file its beginning.
fn brief(files: &Value, root: &Path) -> String { briefly(files, root, ALL, ONE) }
fn briefly(files: &Value, root: &Path, all: usize, most: usize) -> String {
    let base = show(root); let mut t = String::new(); let l: Vec<&Value> = files.as_array().into_iter().flatten().collect();
    for f in &l { let p = f["path"].as_str().unwrap_or(""); let p = p.strip_prefix(base.as_str()).unwrap_or(p).trim_start_matches(['/', '\\']); t += &format!("{} {p} (+{} -{})\n", if f["made"] == true { "new" } else if f["gone"] == true { "deleted" } else { "changed" }, f["add"], f["del"]); if t.len() > all / 3 { t += "…\n"; break; } }
    let one = (all / l.len().max(1)).clamp(400, most).max(if l.len() < 4 { all / l.len().max(1) } else { 0 });
    for f in &l { if t.len() > all { break; } let p = f["path"].as_str().unwrap_or(""); let d = f["patch"].as_str().unwrap_or(""); if d.is_empty() { continue; } let c = cut(d, one); t += &format!("\n--- {}\n{c}\n{}", p.strip_prefix(base.as_str()).unwrap_or(p).trim_start_matches(['/', '\\']), if c.len() < d.len() { "… (more)\n" } else { "" }); } t
}
/// What it said between the marks, or all of it.
fn inside(t: &str) -> String {
    let t = t.trim(); let t = match (t.rfind("<message>"), t.rfind("</message>")) { (Some(a), Some(b)) if a < b => &t[a + 9..b], _ => t }.trim();
    let t = match t.strip_prefix("```") { Some(r) => r.split_once('\n').map_or("", |x| x.1).trim_end().trim_end_matches("```"), None => t }; t.trim().to_owned()
}
/// `what`: "commit", of what is staged or else of all, or "pull", of what the branch adds.
pub fn write(cwd: &Path, what: &str, harness: &str, model: &Value, base: &Env) -> Value {
    let err = |e: &str| json!({ "error": e }); let Some((root, _)) = repo(cwd) else { return err("This folder is not in a Git repository.") }; let pull = what == "pull";
    let w = if pull { crate::work::added(&root) } else { crate::work::work(&root, "git") }; if let Some(e) = w["error"].as_str() { return err(e); }
    let files = if !pull { chosen(&w) } else { w["files"].clone() };
    if files.as_array().is_none_or(Vec::is_empty) { return err("There are no changes to write about."); } let d = brief(&files, &root);
    let ask = if pull {
        let log = once(&root, &["log", "--no-merges", "--format=- %s%n%b", &format!("{}..HEAD", w["at"].as_str().unwrap_or("HEAD"))], None).out; let form = TEMPLATES.iter().find_map(|p| std::fs::read_to_string(root.join(p)).ok()).filter(|t| !t.trim().is_empty());
        format!("Write a pull request for the changes below. The first line is its title: what it does, at most 70 characters, no Markdown. Then an empty line, then the description in Markdown: what changes for whoever reads it and why, short, only what the changes show; say nothing about tests that weren't run.{} Reply only with it, between <message> and </message>.\n\nCommits:\n{}\n\nChanges:\n{d}", form.map_or(String::new(), |f| format!(" Use the headings of the repository's template, and leave out the parts that you know nothing about:\n\n{}\n\n", cut(&f, 3000))), cut(&log, 3000))
    } else {
        let log = once(&root, &["log", "-12", "--no-merges", "--format=- %s"], None).out;
        format!("Write a Git commit message for the changes below. The first line says what the commit does, at most 72 characters, no full stop, in the way the recent commits are written. Only if that doesn't say enough: an empty line, and a few short lines about what and why. Reply only with the message, between <message> and </message>.\n\nRecent commits:\n{}\n\nChanges:\n{d}", if log.is_empty() { "(none yet)" } else { cut(&log, 1500) })
    };
    match answer(harness, &ask, model, base).map(|t| inside(&t)).filter(|t| !t.is_empty()) { Some(t) => json!({ "text": t }), None => err("The agent gave no answer. Is it signed in?") }
}
/// A pull request of the branch as it is committed: `text` has its title in the first line. The branch is pushed first.
pub fn create(root: &Path, v: &Value) -> Value {
    let err = |e: &str| json!({ "error": e }); let t = v["text"].as_str().unwrap_or("").trim(); let (title, body) = t.split_once('\n').unwrap_or((t, "")); let (title, body) = (title.trim().trim_start_matches("# "), body.trim()); if title.is_empty() { return err("Write a title in the first line."); }
    let w = crate::work::added(root); if let Some(e) = w["error"].as_str() { return err(e); } let base = w["base"].as_str().unwrap_or(""); let base = base.strip_prefix("origin/").unwrap_or(base); let Some(branch) = crate::git::branch(&show(root)) else { return err("No branch.") };
    if branch == base { return err(&format!("You are on {base} itself. Make a branch first.")); } if w["own"].as_i64() == Some(0) { return err("Nothing is committed on this branch yet."); }
    let p = crate::work::act(root, &json!({ "do": "push" })); if p["error"].is_string() { return p; }
    let (a, b, c, d) = (format!("--title={title}"), format!("--body={body}"), format!("--base={base}"), format!("--head={branch}")); let mut l = vec!["pr", "create", &a, &b, &c, &d]; if v["draft"] == true { l.push("--draft"); }
    match crate::checks::gh(root, &l, 60) { Ok(t) => { let url = t.lines().rev().map(str::trim).find(|l| l.starts_with("https://")).unwrap_or(""); json!({ "ok": true, "url": url, "number": url.rsplit('/').next().and_then(|n| n.parse::<u64>().ok()) }) } Err(e) => err(&e) }
}
/// Files that a commit would take: those that are staged, or all if none is.
fn chosen(w: &Value) -> Value { let l = w["files"].as_array().cloned().unwrap_or_default(); if l.iter().any(|f| f["staged"] == true) { json!(l.into_iter().filter(|f| f["staged"] == true).collect::<Vec<_>>()) } else { json!(l) } }

/// Reviews that go on, by the name of the page that asked.
static GOING: Mutex<Vec<(String, i32)>> = Mutex::new(vec![]);
/// Reads the changes, as `write` has them, and tells what is wrong with them.
pub fn review(cwd: &Path, scope: &str, harness: &str, model: &Value, name: &str, base: &Env) -> Value {
    let err = |e: &str| json!({ "error": e }); let Some((root, _)) = repo(cwd) else { return err("This folder is not in a Git repository.") }; let w = crate::work::work(&root, scope); if let Some(e) = w["error"].as_str() { return err(e); }
    if w["files"].as_array().is_none_or(Vec::is_empty) { return err("There are no changes to look at."); }
    let q = format!("Review the changes below like a careful engineer who knows this repository. Read its files where you need to know more; change nothing. Report only real problems that these changes bring: wrong behaviour, cases that were missed, security, lost data, much slower code. No matters of taste, no praise, nothing that was there before. At most 12, the worst first, and only what you are sure enough of to say when it goes wrong.\n\nReply only with a JSON array between <findings> and </findings>, empty if there is nothing. Each one: {{\"path\": file from the root of the repository, \"line\": number of a line in the new file that the changes show, \"level\": \"bug\", \"risk\" or \"small\", \"title\": what is wrong in under 80 characters, \"body\": one to three sentences: when it goes wrong, and what happens then}}.\n\nChanges:\n{}", briefly(&w["files"], &root, 22_000, 8_000));
    let done = || { let mut l = GOING.lock().unwrap(); let i = l.iter().position(|g| g.0 == name)?; Some(l.remove(i)) }; if GOING.lock().unwrap().iter().any(|g| g.0 == name) { return err("A review of this goes on already."); } GOING.lock().unwrap().push((name.into(), 0));
    let r = question(harness, &q, model, base, Some(&root), |pid| { let mut l = GOING.lock().unwrap(); match l.iter_mut().find(|g| g.0 == name) { Some(g) => g.1 = pid, None => crate::sys::kill_tree(pid) } });
    if done().is_none() { return json!({ "stopped": true }); } match r { Err(e) => err(&e), Ok(t) => match findings(&t) { Some(l) => json!({ "finds": l }), None => err("The agent's answer could not be read.") } }
}
pub fn stop(name: &str) { let mut l = GOING.lock().unwrap(); if let Some(i) = l.iter().position(|g| g.0 == name) { let g = l.remove(i); drop(l); if g.1 > 0 { crate::sys::kill_tree(g.1); } } }
fn findings(t: &str) -> Option<Vec<Value>> {
    let t = match (t.rfind("<findings>"), t.rfind("</findings>")) { (Some(a), Some(b)) if a < b => &t[a + 10..b], _ => t }; let t = &t[t.find('[')?..=t.rfind(']')?]; let v: Vec<Value> = serde_json::from_str(t).ok()?; let s = |v: &Value, k: &str, n: usize| v[k].as_str().unwrap_or("").trim().chars().take(n).collect::<String>();
    Some(v.iter().take(30).filter(|v| !s(v, "title", 1).is_empty() && !s(v, "path", 1).is_empty()).map(|v| json!({ "path": s(v, "path", 500), "line": v["line"].as_u64().or(v["line"].as_str().and_then(|l| l.parse().ok())).unwrap_or(0), "level": match v["level"].as_str() { Some("bug") => 0, Some("small") => 2, _ => 1 }, "title": s(v, "title", 200), "body": s(v, "body", 1500) })).collect())
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn what_is_said() { assert_eq!(inside("Sure!\n<message>\nFix the cart\n\nWhy.\n</message>\nok"), "Fix the cart\n\nWhy."); assert_eq!(inside("```\nFix it\n```"), "Fix it"); assert_eq!(inside("```text\nFix it\n\nMore\n```"), "Fix it\n\nMore"); assert_eq!(inside(" Fix `a` "), "Fix `a`"); }
    #[test] fn finds() {
        let l = findings("I looked.\n<findings>\n[{\"path\":\"a.rs\",\"line\":\"12\",\"level\":\"bug\",\"title\":\"Off by one\",\"body\":\"x [1]\"},{\"path\":\"b\",\"title\":\"\"}]\n</findings>").unwrap(); assert_eq!(l, [json!({ "path": "a.rs", "line": 12, "level": 0, "title": "Off by one", "body": "x [1]" })]);
        assert_eq!(findings("```json\n[]\n```"), Some(vec![])); assert_eq!(findings("I can't."), None);
    }
    #[test] fn not_too_much() {
        let long = "+é line\n".repeat(5000); let f = |p: &str, d: &str| json!({ "path": p, "add": 1, "del": 0, "patch": d }); let t = brief(&json!([f("/w/a.rs", &long), f("/w/b.rs", "+x")]), Path::new("/w")); assert!(t.len() < ALL * 2, "{}", t.len()); assert!(t.starts_with("changed a.rs (+1 -0)\nchanged b.rs")); assert!(t.contains("… (more)") && t.ends_with("--- b.rs\n+x\n"), "{}", &t[t.len() - 50..]);
        let many: Vec<Value> = (0..3000).map(|n| f(&format!("/w/f{n}"), "+x")).collect(); assert!(brief(&json!(many), Path::new("/w")).len() < ALL + 5000);
    }
}
