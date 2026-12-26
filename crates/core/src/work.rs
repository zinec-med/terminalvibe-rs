//! A folder's uncommitted work: what is staged and what isn't, by file and by part; taking it in, out or back; commits.
use crate::git::{once, repo};
use crate::util::*;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Lines of one file's changes that are shown.
const LINES: usize = 3000;
/// New files that are looked into. A folder that should have been ignored can have many thousands.
const NEW: usize = 300;
const DIFF: [&str; 7] = ["-c", "core.quotepath=off", "diff", "--no-color", "--no-ext-diff", "--no-renames", "--src-prefix=a/"];
fn hash(b: &[u8]) -> String { use sha1::{Digest, Sha1}; hex(&Sha1::digest(b))[..16].into() }
/// The parts of one file's diff: what is before the first, and each with its "@@" line.
fn parts(d: &[u8]) -> (&[u8], Vec<&[u8]>) {
    let mut at = vec![]; let mut i = 0;
    while i < d.len() { if d[i..].starts_with(b"@@ -") { at.push(i); } i += d[i..].iter().position(|c| *c == b'\n').map_or(d.len() - i, |n| n + 1); }
    let first = at.first().copied().unwrap_or(d.len()); at.push(d.len()); (&d[..first], at.windows(2).map(|w| &d[w[0]..w[1]]).collect())
}
/// A diff cut where another file begins.
fn files(d: &[u8]) -> Vec<&[u8]> {
    let mut at = vec![]; let mut i = 0;
    while i < d.len() { if d[i..].starts_with(b"diff --git ") || d[i..].starts_with(b"diff --cc ") { at.push(i); } i += d[i..].iter().position(|c| *c == b'\n').map_or(d.len() - i, |n| n + 1); }
    at.push(d.len()); at.windows(2).map(|w| &d[w[0]..w[1]]).collect()
}
fn told(root: &Path, d: &[u8], staged: bool, new: &[String]) -> Option<Value> {
    let (head, parts) = parts(d); let head = String::from_utf8_lossy(head); let first = head.lines().next()?;
    let clash = first.strip_prefix("diff --cc "); let rel = match clash { Some(p) => p, None => { let r = first.strip_prefix("diff --git a/")?; &r[r.rfind(" b/")? + 3..] } };
    let made = head.lines().any(|l| l.starts_with("new file mode")); let gone = head.lines().any(|l| l.starts_with("deleted file mode")); let (mut add, mut del, mut text, mut n) = (0, 0, String::new(), 0);
    if clash.is_some() { text = "(both sides changed it: solve the conflict in the file)".into(); } else if head.contains("\nBinary files ") { text = "(binary file changed)".into(); } else if parts.is_empty() && head.contains("\nold mode ") { text = "(only its permissions changed)".into(); }
    for p in &parts { for l in String::from_utf8_lossy(p).split_terminator('\n') { match l.as_bytes().first() { Some(b'+') => add += 1, Some(b'-') => del += 1, _ => {} } if n < LINES { text += l; text.push('\n'); } n += 1; } }
    if n > LINES { text += &format!("… {} more lines", n - LINES); }
    Some(json!({ "path": show(&root.join(rel)), "add": add, "del": del, "patch": text.trim_end_matches('\n'), "staged": staged, "made": made, "gone": gone, "clash": clash.is_some(), "new": new.iter().any(|p| p == rel), "sums": parts.iter().map(|p| hash(p)).collect::<Vec<_>>() }))
}
fn new_files(root: &Path) -> Vec<String> { let r = once(root, &["ls-files", "--others", "--exclude-standard", "-z"], None); r.out.split('\0').filter(|p| !p.is_empty() && !p.ends_with('/')).map(str::to_owned).collect() }
/// An index of our own in which new files exist, so that a diff shows them. The user's is never touched.
struct Tmp(PathBuf);
impl Drop for Tmp { fn drop(&mut self) { let _ = fs::remove_file(&self.0); } }
fn with_new(root: &Path, dir: &Path, new: &[String]) -> Option<(Tmp, Env)> {
    let l: Vec<&str> = new.iter().map(String::as_str).filter(|p| fs::metadata(root.join(p)).is_ok_and(|m| m.is_file() && m.len() < 1 << 20)).take(NEW).collect(); if l.is_empty() { return None; }
    let t = Tmp(std::env::temp_dir().join(format!("terminalvibe-index-{}-{}", std::process::id(), random36(10)))); let _ = fs::copy(dir.join("index"), &t.0); let mut e = env(); e.insert("GIT_INDEX_FILE".into(), show(&t.0)); e.insert("GIT_LITERAL_PATHSPECS".into(), "1".into());
    let mut a = vec!["add", "-N", "--"]; a.extend(l); once(root, &a, Some(&e)).ok.then_some((t, e))
}
fn diff(root: &Path, more: &[&str], e: Option<&Env>) -> Result<Vec<u8>, String> { let mut a = DIFF.to_vec(); a.extend(["--dst-prefix=b/"]); a.extend(more); let r = run("git", &a, Some(root), e, Duration::from_secs(30)); if r.ok { Ok(r.out) } else { Err(r.err.trim().lines().last().unwrap_or("git diff failed").into()) } }
/// The branch others are made from, and where this one left it.
fn base(root: &Path) -> Option<(String, String)> {
    let of = once(root, &["rev-parse", "--abbrev-ref", "origin/HEAD"], None); let first = Some(of.out.trim().to_owned()).filter(|b| of.ok && !b.is_empty() && b != "origin/HEAD");
    first.into_iter().chain(["origin/main", "origin/master", "main", "master"].map(String::from)).find_map(|b| { let r = once(root, &["merge-base", "HEAD", &b], None); r.ok.then(|| (b, r.out.trim().to_owned())) })
}
/// How many lines were added and removed since the last commit.
pub fn sum(cwd: &Path) -> Value {
    let r = once(cwd, &["diff", "HEAD", "--shortstat"], None); let n = |w: &str| r.out.split(',').find(|p| p.contains(w)).and_then(|p| p.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0); let mut add = n("insertion");
    // New files count as well, as long as there aren't many.
    let new = once(cwd, &["ls-files", "-z", "--others", "--exclude-standard", ":/"], None);
    for f in new.out.split('\0').filter(|f| !f.is_empty()).take(100) { let p = cwd.join(f); if std::fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() < 1 << 20) { if let Ok(b) = std::fs::read(&p) { if !b[..b.len().min(8000)].contains(&0) { add += b.iter().filter(|c| **c == b'\n').count() as u64 + b.last().is_some_and(|c| *c != b'\n') as u64; } } } }
    json!([add, n("deletion")])
}
/// The latest commits here, the newest first.
pub fn commits(cwd: &Path) -> Value {
    let r = once(cwd, &["log", "-n", "60", "--no-merges", "--format=%h%x1f%s%x1f%cr"], None); json!(r.out.lines().filter_map(|l| { let mut p = l.split('\u{1f}'); Some(json!({ "id": p.next()?, "text": p.next()?, "when": p.next()? })) }).collect::<Vec<_>>())
}
/// Lines of a file as it is after its changes: `ranges` of first and last. `how`: "staged", a commit, or nothing for the file itself.
pub fn lines(cwd: &Path, path: &str, how: &str, ranges: &Value) -> Value {
    let Some((root, _)) = repo(cwd) else { return json!({ "error": "This folder is not in a Git repository." }) }; let p = normalize(Path::new(path)); let Some(rel) = p.strip_prefix(&root).ok().map(|r| show(r).replace('\\', "/")) else { return json!({ "error": "The file is outside the repository." }) };
    let b = if how.is_empty() { fs::metadata(&p).ok().filter(|m| m.len() < 20 << 20).and_then(|_| fs::read(&p).ok()) } else { let of = if how == "staged" { format!(":{rel}") } else { format!("{how}:{rel}") }; let r = run("git", &["show", &of], Some(&root), None, Duration::from_secs(15)); r.ok.then_some(r.out) };
    let Some(b) = b else { return json!({ "error": "The file could not be read." }) }; let t = String::from_utf8_lossy(&b); let l: Vec<&str> = t.lines().collect();
    json!({ "total": l.len(), "ranges": ranges.as_array().into_iter().flatten().map(|r| { let (a, b) = (r[0].as_u64().unwrap_or(1).max(1) as usize, r[1].as_u64().unwrap_or(0) as usize); json!({ "from": a, "lines": l.get(a - 1..b.min(l.len()).max(a - 1)).unwrap_or(&[]) }) }).collect::<Vec<_>>() })
}
/// What changed: `scope` "git" is what isn't committed, "base" all that the branch adds to the one it came from ("base:x": to x), "commit:x" one commit.
pub fn work(cwd: &Path, scope: &str) -> Value {
    if let Some(c) = scope.strip_prefix("commit:").filter(|c| c.bytes().all(|b| b.is_ascii_hexdigit())) {
        let Some((root, _)) = repo(cwd) else { return json!({ "error": "This folder is not in a Git repository." }) }; let none = once(&root, &["hash-object", "-t", "tree", "--stdin"], None).out.trim().to_owned(); let up = format!("{c}^"); let from = if once(&root, &["rev-parse", "--verify", "-q", &up], None).ok { up } else { none };
        return match diff(&root, &[&from, c], None) { Ok(d) => { let mut v = json!({ "files": files(&d).into_iter().filter_map(|f| told(&root, f, false, &[])).collect::<Vec<_>>(), "branch": crate::git::branch(&show(&root)), "head": true }); let s = hash(v.to_string().as_bytes()); v["sum"] = s.into(); v } Err(e) => json!({ "error": e }) };
    }
    let (scope, to) = scope.split_once(':').unwrap_or((scope, ""));
    let Some((root, dir)) = repo(cwd) else { return json!({ "error": "This folder is not in a Git repository." }) };
    let new = new_files(&root); let own = with_new(&root, &dir, &new); let e = own.as_ref().map(|o| &o.1); let head = once(&root, &["rev-parse", "--verify", "-q", "HEAD"], None).ok; let mut out = vec![]; let mut from = String::new(); let mut own_n = Value::Null;
    let mut put = |d: Result<Vec<u8>, String>, staged: bool| -> Result<(), String> { out.extend(files(&d?).into_iter().filter_map(|f| told(&root, f, staged, &new))); Ok(()) };
    let r = if scope == "base" { match (if to.is_empty() { base(&root) } else { Some(once(&root, &["merge-base", "HEAD", to], None)).filter(|r| r.ok && !to.starts_with('-')).map(|r| (to.to_owned(), r.out.trim().to_owned())) }) { Some((b, at)) => { from = b; own_n = count(&root, &at).into(); put(diff(&root, &[&at], e), false) } None => Err("No main branch to compare with was found.".into()) } } else { put(diff(&root, &["--cached"], None), true).and_then(|_| put(diff(&root, &[], e), false)) };
    if let Err(e) = r { return json!({ "error": e }); }
    // New ones that were too big or too many to look into.
    for p in &new { let p = show(&root.join(p)); if !out.iter().any(|f| f["path"] == p.as_str()) && out.len() < 2000 { out.push(json!({ "path": p, "add": 0, "del": 0, "patch": "(a new file, too big or one of too many to show)", "staged": false, "made": true, "new": true, "sums": [] })); } }
    let up = once(&root, &["rev-list", "--count", "@{upstream}..HEAD"], None); let mut v = json!({ "files": out, "branch": crate::git::branch(&show(&root)), "base": from, "ahead": up.out.trim().parse::<i64>().unwrap_or(0), "up": up.ok, "head": head, "remote": remote(&root), "own": own_n }); if scope == "base" { v["dirty"] = once(&root, &["status", "--porcelain", "-z", "--no-renames", "--untracked-files=all"], None).out.split('\0').filter(|l| !l.is_empty()).count().into(); } let s = hash(v.to_string().as_bytes()); v["sum"] = s.into(); v
}
/// What the branch has committed since it left the one it came from: `at` is where, `own` how many commits, `dirty` how many files aren't committed.
pub fn added(root: &Path) -> Value {
    let Some((b, at)) = base(root) else { return json!({ "error": "No main branch to compare with was found." }) };
    match diff(root, &[&at, "HEAD"], None) { Ok(d) => json!({ "files": files(&d).into_iter().filter_map(|f| told(root, f, false, &[])).collect::<Vec<_>>(), "base": b, "at": at, "own": count(root, &at) }), Err(e) => json!({ "error": e }) }
}
fn count(root: &Path, at: &str) -> i64 { once(root, &["rev-list", "--count", &format!("{at}..HEAD")], None).out.trim().parse().unwrap_or(0) }
fn remote(root: &Path) -> bool { !once(root, &["remote"], None).out.trim().is_empty() }
/// Takes something in, out or back. `do`: stage, unstage, revert (a file, or its part `sum`), stage-all, unstage-all, commit, push, restore.
pub fn act(cwd: &Path, v: &Value) -> Value {
    let err = |e: &str| json!({ "error": if e.trim().is_empty() { "Git could not do it." } else { e.trim() } }); let Some((root, _)) = repo(cwd) else { return err("This folder is not in a Git repository.") };
    let good = |r: crate::git::Git| if r.ok { json!({ "ok": true }) } else { err(&r.error) }; let has_head = || once(&root, &["rev-parse", "--verify", "-q", "HEAD"], None).ok; let what = v["do"].as_str().unwrap_or("");
    let long = |a: &[&str]| { let mut e = env(); e.insert("GIT_TERMINAL_PROMPT".into(), "0".into()); let r = run("git", a, Some(&root), Some(&e), Duration::from_secs(180)); if r.ok { json!({ "ok": true }) } else { let all = format!("{}\n{}", String::from_utf8_lossy(&r.out), r.err); let l: Vec<&str> = all.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("hint:")).collect(); err(&if r.timed_out { "Git took too long.".into() } else { l[l.len().saturating_sub(3)..].join("\n") }) } };
    match what {
        "pull-new" => return crate::words::create(&root, v),
        "stage-all" => return good(once(&root, &["add", "-A"], None)), "unstage-all" => return good(if has_head() { once(&root, &["reset", "-q"], None) } else { once(&root, &["rm", "-r", "-q", "--cached", "."], None) }),
        "commit" => { let m = v["text"].as_str().unwrap_or("").trim(); if m.is_empty() { return err("Write a message first."); } if v["all"] == true { let r = once(&root, &["add", "-A"], None); if !r.ok { return err(&r.error); } } let mut r = long(&["commit", "-m", m]); if r["error"].as_str().is_some_and(|e| e.contains("user.email") || e.contains("auto-detect email")) { return err("Git doesn't know who you are yet. In a terminal: git config --global user.name \"Your name\", and the same with user.email."); } if r["ok"] == true { r["id"] = once(&root, &["rev-parse", "--short", "HEAD"], None).out.trim().into(); } return r; }
        "push" => { let Some(b) = crate::git::branch(&show(&root)) else { return err("No branch to push.") }; if !remote(&root) { return err("This repository has no remote to push to."); } return if once(&root, &["rev-parse", "--verify", "-q", "@{upstream}"], None).ok { long(&["push"]) } else { let l = once(&root, &["remote"], None).out; let to = if l.lines().any(|r| r == "origin") { "origin" } else { l.lines().next().unwrap_or("origin").trim() }; long(&["push", "-u", to, &b]) }; }
        _ => {}
    }
    let p = normalize(Path::new(v["path"].as_str().unwrap_or(""))); let Some(rel) = p.strip_prefix(&root).ok().filter(|r| !r.as_os_str().is_empty()).map(|r| if cfg!(windows) { show(r).replace('\\', "/") } else { show(r) }) else { return err("The file is outside the repository.") };
    if what == "restore" { let r = run("git", &["cat-file", "blob", v["blob"].as_str().filter(|b| b.bytes().all(|c| c.is_ascii_hexdigit())).unwrap_or("x")], Some(&root), None, Duration::from_secs(15)); return if !r.ok { err(&r.err) } else { match fs::write(&p, &r.out) { Ok(_) => json!({ "ok": true }), Err(e) => err(&e.to_string()) } }; }
    let spec = format!(":(top,literal){rel}"); let new = !once(&root, &["ls-files", "--error-unmatch", "--", &spec], None).ok;
    // What the file was, to put it back.
    let kept = if what == "revert" && !new && p.is_file() { let r = once(&root, &["hash-object", "-w", "--no-filters", "--", &show(&p)], None); if !r.ok { return err(&r.error); } Some(r.out.trim().to_owned()) } else { None };
    let mut r = match (what, v["sum"].as_str().filter(|_| !new)) {
        ("stage", None) => good(once(&root, &["add", "-A", "--", &spec], None)),
        ("unstage", None) => good(if has_head() { once(&root, &["reset", "-q", "--", &spec], None) } else { once(&root, &["rm", "-q", "--cached", "--", &spec], None) }),
        ("revert", None) if new => if crate::files::trash(&json!(show(&p))) { json!({ "ok": true, "trashed": true }) } else { err("The file could not be put in the trash.") },
        ("revert", None) => good(once(&root, &["checkout", "--", &spec], None)),
        ("stage" | "unstage" | "revert", Some(sum)) => {
            let mut a = if what == "unstage" { vec!["--cached"] } else { vec![] }; a.extend(["--binary", "--", &spec]); let d = match diff(&root, &a, None) { Ok(d) => d, Err(e) => return err(&e) }; let (head, parts) = parts(&d); let Some(p) = parts.iter().find(|p| hash(p) == sum) else { return err("The file has changed since. Look again and try once more.") };
            let f = Tmp(std::env::temp_dir().join(format!("terminalvibe-part-{}-{}", std::process::id(), random36(10)))); if let Err(e) = fs::write(&f.0, [head, p].concat()) { return err(&e.to_string()); }
            let mut a = vec!["apply", "--whitespace=nowarn"]; if what != "revert" { a.push("--cached"); } if what != "stage" { a.push("-R"); } let f = show(&f.0); a.push(&f); good(once(&root, &a, None))
        }
        _ => err("Unknown")
    };
    if let (Some(k), true) = (kept, r["ok"] == true) { r["blob"] = k.into(); } r
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sh(d: &Path, a: &[&str]) -> String { let mut e = env(); for (k, v) in [("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_AUTHOR_NAME", "a"), ("GIT_AUTHOR_EMAIL", "a@x"), ("GIT_COMMITTER_NAME", "a"), ("GIT_COMMITTER_EMAIL", "a@x")] { e.insert(k.into(), v.into()); } let r = run("git", a, Some(d), Some(&e), Duration::from_secs(20)); assert!(r.ok, "{a:?}: {}", r.err); r.text() }
    fn at(d: &Path, v: Value) -> Value { let r = act(d, &v); assert_eq!(r["ok"], true, "{v}: {r}"); r }
    #[test]
    fn takes_parts_in_out_and_back() {
        let d = std::env::temp_dir().join(format!("tv work é {}", random36(8))); fs::create_dir_all(d.join("sub")).unwrap(); let d = crate::util::real(&d).unwrap(); let f = d.join("sub/né w.txt"); let l = |c: &[(usize, &str)]| (1..=30).map(|n| c.iter().find(|x| x.0 == n).map_or(format!("line {n}"), |x| x.1.into()) + "\n").collect::<String>();
        sh(&d, &["init", "-q", "-b", "main"]); for (k, v) in [("user.name", "a"), ("user.email", "a@x"), ("commit.gpgsign", "false"), ("core.autocrlf", "false")] { sh(&d, &["config", k, v]); }
        // Before the first commit: everything is new, and can go in and out.
        fs::write(&f, l(&[])).unwrap(); let w = work(&d, "git"); assert_eq!((w["files"].as_array().unwrap().len(), &w["files"][0]["new"], &w["files"][0]["add"], &w["head"]), (1, &json!(true), &json!(30), &json!(false)), "{w}"); let p = w["files"][0]["path"].clone(); assert_eq!(p, show(&f).as_str());
        at(&d, json!({ "do": "stage", "path": p })); assert_eq!(work(&d, "git")["files"][0]["staged"], true); at(&d, json!({ "do": "unstage", "path": p })); assert_eq!(work(&d, "git")["files"][0]["staged"], false);
        assert!(act(&d, &json!({ "do": "commit", "text": " " }))["error"].is_string()); at(&d, json!({ "do": "commit", "text": "-first", "all": true })); assert_eq!(work(&d, "git")["files"], json!([]));
        // Two parts: one staged, the other taken back, and that undone.
        let both = l(&[(3, "three"), (25, "twenty five")]); fs::write(&f, &both).unwrap(); let w = work(&d, "git"); let s = w["files"][0]["sums"].as_array().unwrap().clone(); assert_eq!(s.len(), 2);
        at(&d, json!({ "do": "stage", "path": p, "sum": s[1] })); let w = work(&d, "git"); assert_eq!(w["files"].as_array().unwrap().iter().map(|f| (f["staged"] == true, f["patch"].as_str().unwrap().contains("+twenty five"), f["patch"].as_str().unwrap().contains("+three"))).collect::<Vec<_>>(), [(true, true, false), (false, false, true)]);
        let r = at(&d, json!({ "do": "revert", "path": p, "sum": w["files"][1]["sums"][0] })); assert_eq!(fs::read_to_string(&f).unwrap(), l(&[(25, "twenty five")])); at(&d, json!({ "do": "restore", "path": p, "blob": r["blob"] })); assert_eq!(fs::read_to_string(&f).unwrap(), both);
        assert!(act(&d, &json!({ "do": "stage", "path": p, "sum": "0000" }))["error"].as_str().unwrap().contains("changed since"));
        at(&d, json!({ "do": "unstage", "path": p, "sum": w["files"][0]["sums"][0] })); assert_eq!(work(&d, "git")["files"].as_array().unwrap().len(), 1); let r = at(&d, json!({ "do": "revert", "path": p })); assert_eq!(fs::read_to_string(&f).unwrap(), l(&[])); assert!(r["blob"].is_string());
        // A branch against the one it came from, with what isn't committed.
        sh(&d, &["switch", "-q", "-c", "topic"]); fs::write(&f, &both).unwrap(); at(&d, json!({ "do": "stage-all" })); let c = at(&d, json!({ "do": "commit", "text": "second" })); assert!(c["id"].as_str().unwrap().len() >= 4); fs::write(d.join("b.txt"), "x\n").unwrap(); let w = work(&d, "base:main"); assert_eq!(w["base"], "main"); let id = commits(&d)[0]["id"].as_str().unwrap().to_owned(); let w = work(&d, &format!("commit:{id}")); assert_eq!(w["files"].as_array().unwrap().len(), 1, "{w}"); let l = lines(&d, p.as_str().unwrap(), "staged", &json!([[3, 4]])); assert_eq!((&l["total"], &l["ranges"][0]["lines"]), (&json!(30), &json!(["three", "line 4"])), "{l}"); let w = work(&d, "base"); assert_eq!((w["base"].as_str(), w["files"].as_array().unwrap().len()), (Some("main"), 2), "{w}");
        assert!(act(&d, &json!({ "do": "push" }))["error"].as_str().unwrap().contains("no remote")); assert!(act(&d, &json!({ "do": "revert", "path": "/etc/passwd" }))["error"].as_str().unwrap().contains("outside")); fs::remove_dir_all(d).unwrap();
    }
}
