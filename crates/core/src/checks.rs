//! The pull request of the branch a folder is on: how its checks go, what a failed one wrote, and merging it. Through the user's own gh.
use crate::git::{gh_env, https};
use crate::util::*;
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

pub(crate) fn gh(cwd: &Path, args: &[&str], secs: u64) -> Res<String> {
    let r = run("gh", args, Some(cwd), Some(&gh_env()), Duration::from_secs(secs));
    if r.ok { return Ok(r.text()); }
    Err(if r.missing { "Install the GitHub CLI (gh) to use pull requests.".into() } else if r.timed_out { "The GitHub request timed out.".into() } else { r.err.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("The GitHub request failed.").to_owned() })
}
fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
/// One check, whoever runs it: ok, bad, run or skip.
fn check(c: &Value) -> Option<Value> {
    let (name, group, url) = (c["name"].as_str().or(c["context"].as_str())?, st(c, "workflowName"), c["detailsUrl"].as_str().or(c["targetUrl"].as_str()).unwrap_or(""));
    let how = if let Some(s) = c["state"].as_str() { match s { "SUCCESS" => "ok", "FAILURE" | "ERROR" => "bad", _ => "run" } } else if c["status"] != "COMPLETED" { "run" } else { match st(c, "conclusion") { "SUCCESS" => "ok", "NEUTRAL" | "SKIPPED" | "STALE" => "skip", _ => "bad" } };
    Some(json!({ "name": name, "group": group, "state": how, "url": if https(&json!({ "url": url })) { url } else { "" }, "at": c["startedAt"].as_str().or(c["createdAt"].as_str()).unwrap_or("") }))
}
/// What gh tells, in the app's words. A check that ran again counts once, as it went last.
fn shape(v: &Value) -> Value {
    let mut l: Vec<Value> = vec![]; for c in v["statusCheckRollup"].as_array().into_iter().flatten().filter_map(check) { match l.iter_mut().find(|x| x["name"] == c["name"] && x["group"] == c["group"]) { Some(x) => if st(&c, "at") >= st(x, "at") { *x = c; }, None => l.push(c) } }
    let n = |s: &str| l.iter().filter(|c| c["state"] == s).count(); let (ok, bad, run) = (n("ok"), n("bad"), n("run")); let state = st(v, "state");
    let ready = state == "OPEN" && v["isDraft"] != true && bad == 0 && run == 0 && matches!(st(v, "mergeStateStatus"), "CLEAN" | "HAS_HOOKS");
    let why = match st(v, "mergeStateStatus") { _ if v["isDraft"] == true => "It is a draft", "DIRTY" => "It has conflicts", "BEHIND" => "It is behind its base", _ if v["reviewDecision"] == "CHANGES_REQUESTED" => "Changes are asked for", _ if v["reviewDecision"] == "REVIEW_REQUIRED" => "It waits for a review", "BLOCKED" if run == 0 && bad == 0 => "GitHub doesn't allow it yet", _ => "" };
    json!({ "number": v["number"], "title": v["title"], "url": v["url"], "state": state, "sha": v["headRefOid"], "branch": v["headRefName"], "ok": ok, "bad": bad, "run": run, "checks": l, "ready": ready, "why": why })
}
pub fn pull(cwd: &Path) -> Value {
    match gh(cwd, &["pr", "view", "--json", "number,title,url,state,isDraft,mergeStateStatus,reviewDecision,statusCheckRollup,headRefOid,headRefName"], 20) {
        Ok(t) => match serde_json::from_str::<Value>(&t) { Ok(v) if https(&v) => shape(&v), _ => json!({ "error": "Could not read the pull request." }) },
        Err(e) if e.contains("no pull requests found") => json!({ "none": true }), Err(e) => json!({ "error": e }),
    }
}
/// The end of what the failed checks wrote, for those that GitHub itself runs.
pub fn logs(cwd: &Path, urls: &Value) -> Value {
    let job = regex::Regex::new(r"^https://github\.com/([\w.-]+/[\w.-]+)/actions/runs/\d+/job/(\d+)").unwrap(); let mut out = vec![];
    for u in urls.as_array().into_iter().flatten().filter_map(Value::as_str).take(4) { let t = job.captures(u).and_then(|c| gh(cwd, &["run", "view", "--repo", &c[1], "--job", &c[2], "--log-failed"], 40).ok()).map(|t| tail(&t)).unwrap_or_default(); out.push(json!({ "url": u, "text": t })); }
    json!(out)
}
/// Without what gh puts before every line, and only the last ones.
fn tail(t: &str) -> String {
    let l: Vec<&str> = t.lines().map(|l| { let r = l.splitn(3, '\t').nth(2).unwrap_or(l).trim_start_matches('\u{feff}'); if r.len() > 28 && r.as_bytes()[4] == b'-' && r.as_bytes()[10] == b'T' { r.split_once(' ').map_or("", |x| x.1) } else { r } }).filter(|l| !l.trim().is_empty()).collect();
    let mut n = 0; let from = l.iter().rposition(|l| { n += l.len() + 1; n > 6000 }).map_or(0, |i| i + 1).max(l.len().saturating_sub(100)); l[from..].join("\n")
}
/// Merge it as it is now: not if something was pushed since it was looked at.
pub fn merge(cwd: &Path, o: &Value) -> Value {
    let way = match st(o, "way") { "squash" => "--squash", "rebase" => "--rebase", _ => "--merge" }; let (n, sha) = (o["number"].as_u64().unwrap_or(0).to_string(), st(o, "sha")); if n == "0" || sha.is_empty() { return json!({ "error": "Which pull request?" }); }
    match gh(cwd, &["pr", "merge", &n, way, "--match-head-commit", sha], 60) { Ok(_) => json!({ "ok": true }), Err(e) => json!({ "error": e }) }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn shapes() {
        let run = |n: &str, s: &str, c: &str, at: &str| json!({ "__typename": "CheckRun", "name": n, "workflowName": "CI", "status": s, "conclusion": c, "detailsUrl": "https://github.com/a/b/actions/runs/1/job/2", "startedAt": at });
        let pr = |l: Vec<Value>, m: &str| json!({ "number": 5, "url": "https://github.com/a/b/pull/5", "state": "OPEN", "isDraft": false, "mergeStateStatus": m, "statusCheckRollup": l, "headRefOid": "abc" });
        let v = shape(&pr(vec![run("build", "COMPLETED", "FAILURE", "1"), run("build", "COMPLETED", "SUCCESS", "2"), run("lint", "COMPLETED", "SKIPPED", "1"), json!({ "context": "deploy", "state": "PENDING", "targetUrl": "javascript:x" })], "BLOCKED"));
        assert_eq!((v["ok"].as_u64(), v["bad"].as_u64(), v["run"].as_u64(), v["ready"].as_bool()), (Some(1), Some(0), Some(1), Some(false))); assert_eq!(v["checks"][2]["url"], "");
        assert_eq!(shape(&pr(vec![run("build", "COMPLETED", "SUCCESS", "2")], "CLEAN"))["ready"], true); assert_eq!(shape(&pr(vec![run("build", "COMPLETED", "TIMED_OUT", "2")], "UNSTABLE"))["bad"], 1); assert_eq!(shape(&pr(vec![], "DIRTY"))["why"], "It has conflicts");
    }
    #[test] fn tails() { assert_eq!(tail("build\tRun\t2026-12-25T04:22:26.2272840Z error: no\nbuild\tRun\t2026-12-25T04:22:27.2272840Z \nplain\n"), "error: no\nplain"); let long = "x\n".repeat(500); assert_eq!(tail(&long).lines().count(), 100); }
}
