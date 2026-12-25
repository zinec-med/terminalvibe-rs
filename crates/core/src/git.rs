//! Git and GitHub: status, snapshots, turn diffs, worktrees, pull requests.
use crate::shells::terminal_env;
use crate::util::*;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Clone)]
pub struct Git { pub ok: bool, pub out: String, pub error: String }

pub(crate) fn once(cwd: &Path, args: &[&str], env: Option<&Env>) -> Git {
    let r = run("git", args, Some(cwd), env, Duration::from_secs(15));
    let line = r.err.trim().lines().last().unwrap_or("").to_owned();
    let error = if r.ok { String::new() } else if !line.is_empty() { line } else if r.timed_out { "git took too long".into() } else if r.missing { "git is not installed".into() } else { format!("git {} failed", args.first().unwrap_or(&"")) };
    Git { ok: r.ok, out: r.text(), error }
}
/// Several panes of one folder refresh at once: identical runs in flight are one run. Never a cache, so a change is seen.
pub fn git(cwd: &Path, args: &[&str]) -> Git {
    type Slot = Arc<(Mutex<Option<Git>>, Condvar)>;
    static FLIGHT: Mutex<Option<HashMap<String, Slot>>> = Mutex::new(None);
    let key = format!("{}\0{}", cwd.display(), args.join("\0"));
    let (slot, mine) = {
        let mut f = FLIGHT.lock().unwrap();
        let f = f.get_or_insert_with(HashMap::new);
        match f.get(&key) { Some(s) => (s.clone(), false), None => { let s = Slot::default(); f.insert(key.clone(), s.clone()); (s, true) } }
    };
    if !mine { return slot.1.wait_while(slot.0.lock().unwrap(), |r| r.is_none()).unwrap().clone().unwrap(); }
    let r = once(cwd, args, None);
    FLIGHT.lock().unwrap().as_mut().unwrap().remove(&key);
    *slot.0.lock().unwrap() = Some(r.clone());
    slot.1.notify_all();
    r
}

/// The work tree holding `cwd` and its git folder, without starting git.
pub(crate) fn repo(cwd: &Path) -> Option<(PathBuf, PathBuf)> {
    let cwd = crate::util::real(cwd).ok()?;
    for dir in cwd.ancestors() {
        let dot = dir.join(".git");
        let Ok(m) = fs::metadata(&dot) else { continue };
        if m.is_dir() { return Some((dir.into(), dot)); }
        // A worktree or submodule has a .git file pointing at its real git folder.
        let t = fs::read_to_string(&dot).ok()?;
        return Some((dir.into(), normalize(&dir.join(t.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim()))));
    }
    None
}
/// Current branch, or the short commit when detached.
pub fn branch(cwd: &str) -> Option<String> {
    let head = fs::read_to_string(repo(&resolve(cwd))?.1.join("HEAD")).ok()?;
    let head = head.trim();
    Some(head.strip_prefix("ref: refs/heads/").map(Into::into).unwrap_or_else(|| head.chars().take(7).collect()))
}

/// { absolute path: 'M' | 'A' | 'D' | 'U' } of the changed files.
pub fn status(cwd: &Path) -> Value {
    let Some((top, _)) = repo(cwd) else { return json!({}) };
    let r = git(cwd, &["status", "--porcelain", "-z", "--untracked-files=all"]);
    if !r.ok { return json!({}); }
    parse_status(&top, &r.out)
}
fn parse_status(top: &Path, out: &str) -> Value {
    let mut map = serde_json::Map::new();
    let mut it = out.split('\0');
    while let Some(p) = it.next() {
        if p.len() < 4 { continue; }
        let (xy, rel) = (&p[..2], &p[3..]);
        if xy.starts_with(['R', 'C']) { it.next(); } // a rename's old path follows it
        let k = if xy == "??" { "U" } else if xy.contains('A') { "A" } else if xy.contains('D') { "D" } else { "M" };
        map.insert(show(&top.join(rel)), k.into());
    }
    map.into()
}

pub fn branches(cwd: &Path) -> Value {
    let r = git(cwd, &["for-each-ref", "--sort=-committerdate", "--format=%(refname:short)", "refs/heads"]);
    if r.ok { r.out.lines().filter(|l| !l.is_empty()).collect() } else { json!([]) }
}
pub fn checkout(cwd: &Path, branch: &str) -> Value {
    if branch.is_empty() || branch.starts_with('-') { return json!({ "ok": false, "error": "Invalid branch" }); }
    let r = once(cwd, &["switch", branch], None);
    if r.ok { json!({ "ok": true }) } else { json!({ "ok": false, "error": r.error }) }
}

/// The folder's working tree as a git tree, so a chat turn's changes can be shown whatever made them. Through a throw-away
/// index (a copy, so unchanged files aren't rehashed): the user's staging area is never touched.
pub fn snapshot(cwd: &Path) -> Option<String> {
    let (_, dir) = repo(cwd)?;
    let tmp = std::env::temp_dir().join(format!("terminalvibe-index-{}-{}", std::process::id(), random36(10)));
    let _ = fs::copy(dir.join("index"), &tmp); // no index yet: starts empty
    let mut e = env();
    e.insert("GIT_INDEX_FILE".into(), show(&tmp));
    let tree = once(cwd, &["add", "-A"], Some(&e)).ok.then(|| once(cwd, &["write-tree"], Some(&e))).filter(|r| r.ok).map(|r| r.out.trim().to_owned());
    let _ = fs::remove_file(tmp);
    tree
}
fn is_tree(s: &str) -> bool { (40..=64).contains(&s.len()) && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) }

const PATCH_MAX_LINES: usize = 400;
/// One file of the chat's changed-files card.
pub fn file_change(path: &str, lines: &[&str]) -> Value {
    let count = |c| lines.iter().filter(|l| l.starts_with(c)).count();
    let mut patch = lines[..lines.len().min(PATCH_MAX_LINES)].join("\n");
    if lines.len() > PATCH_MAX_LINES { patch += &format!("\n… {} more lines", lines.len() - PATCH_MAX_LINES); }
    json!({ "path": path, "add": count('+'), "del": count('-'), "patch": patch })
}
fn parse_diff(root: &Path, out: &str) -> Value {
    let mut files: Vec<(String, Vec<&str>, bool)> = vec![];
    for line in out.split('\n') {
        if let Some(i) = line.strip_prefix("diff --git a/").and_then(|r| r.rfind(" b/").map(|i| i + 13)) { files.push((show(&root.join(&line[i + 3..])), vec![], false)); continue; }
        let Some((_, lines, body)) = files.last_mut() else { continue };
        if line.starts_with("@@") { *body = true; }
        else if !*body && line.starts_with("Binary files") { lines.push("(binary file changed)"); continue; }
        if *body && !line.is_empty() { lines.push(line); }
    }
    files.iter().map(|(p, l, _)| file_change(p, l)).collect()
}
/// Files changed between two snapshots. Two trees always differ the same way, so each answer is kept on disk.
pub fn turn_diff(cwd: &str, from: &str, to: &str) -> Value {
    if !is_tree(from) || !is_tree(to) { return Value::Null; }
    use sha1::{Digest, Sha1};
    let dir = config_dir().join("turn-diffs");
    let cwd = resolve(cwd);
    let file = dir.join(format!("{}.json", hex(&Sha1::digest(format!("{}\0{from}..{to}", cwd.display())))));
    if let Some(v) = crate::config::read_json(&file) { return v; }
    let Some((root, _)) = repo(&cwd) else { return Value::Null };
    // Line-ending-only changes are noise, not edits.
    let d = git(&cwd, &["-c", "core.quotepath=off", "diff", "--no-color", "--no-ext-diff", "--no-renames", "--src-prefix=a/", "--dst-prefix=b/", "--ignore-cr-at-eol", from, to]);
    if !d.ok { return Value::Null; }
    let v = parse_diff(&root, &d.out);
    let text = v.to_string();
    if text.len() < 1 << 20 { let _ = fs::create_dir_all(&dir).and_then(|_| fs::write(file, text)); }
    v
}
/// Reverse-apply a turn's diff, limited to the card's files. git apply is all-or-nothing: a file edited since makes the
/// whole undo fail instead of half-applying.
pub fn undo_turn(cwd: &Path, from: &str, to: &str, paths: &[String]) -> Value {
    let err = |e: &str| json!({ "error": e });
    if !is_tree(from) || !is_tree(to) || paths.is_empty() { return err("Nothing to undo."); }
    let Some((root, dir)) = repo(cwd) else { return err("Not a git repository.") };
    let mut specs = vec![];
    for p in paths {
        let p = normalize(Path::new(p));
        let Some(rel) = p.strip_prefix(&root).ok().or_else(|| p.strip_prefix(cwd.ancestors().find(|a| crate::util::real(a).is_ok_and(|c| c == root))?).ok()) else { return err("A file is outside the repository.") };
        specs.push(format!(":(top,literal){}", rel.display()));
    }
    let mut args = vec!["diff", "--binary", "--no-color", "--no-ext-diff", "--no-renames", "--src-prefix=a/", "--dst-prefix=b/", from, to, "--"];
    args.extend(specs.iter().map(String::as_str));
    let d = run("git", &args, Some(&root), None, Duration::from_secs(15)); // bytes: a patch need not be UTF-8
    if !d.ok { return err(d.err.trim().lines().last().unwrap_or("git diff failed")); }
    if d.out.iter().all(u8::is_ascii_whitespace) { return err("Nothing to undo."); }
    let patch = dir.join("terminalvibe-undo.patch");
    if let Err(e) = fs::write(&patch, &d.out) { return err(&e.to_string()); }
    let a = once(&root, &["apply", "-R", &show(&patch)], None);
    let _ = fs::remove_file(patch);
    if a.ok { json!({ "ok": true }) } else { err(&a.error) }
}

/// A worktree in the way the user wants them (`how`: "prefix" of its branch, "setup" to run in it), with the files that Git leaves out and .worktreeinclude names.
/// "warn": what went wrong after it was made.
pub fn worktree_new(cwd: &Path, how: &Value, told: impl Fn(&str)) -> Value {
    let mut v = worktree_add(cwd, how["prefix"].as_str().unwrap_or("tv/")); if v["ok"] != true { return v; }
    let (Some((from, _)), Some(to), Some(at)) = (repo(cwd), v["root"].as_str().map(PathBuf::from), v["path"].as_str().map(PathBuf::from)) else { return v }; let mut warn = vec![];
    if from.join(INCLUDE).is_file() { told("Copying files to the worktree"); if let Err(e) = bring(&from, &to) { warn.push(format!("Not all files of {INCLUDE} were copied: {e}")); } }
    if let Some(c) = how["setup"].as_str().map(str::trim).filter(|c| !c.is_empty()) {
        told("Setting up the worktree"); let mut e = env(); e.insert("TERMINALVIBE_PROJECT".into(), show(&from)); e.insert("TERMINALVIBE_WORKTREE".into(), show(&to));
        let (sh, a) = if cfg!(windows) { ("powershell.exe", vec!["-NoProfile", "-NonInteractive", "-Command", c]) } else { ("/bin/sh", vec!["-c", c]) }; let r = run(sh, &a, Some(&at), Some(&e), Duration::from_secs(900));
        if !r.ok { let t = format!("{}\n{}", r.text(), r.err); let last = t.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or(""); warn.push(if r.timed_out { "The set-up command took too long, and was stopped".into() } else { format!("The set-up command failed: {}", last.chars().take(300).collect::<String>()) }); }
    }
    if !warn.is_empty() { v["warn"] = warn.join(". ").into(); } v
}
const INCLUDE: &str = ".worktreeinclude";
/// Copies what .worktreeinclude names (as .gitignore does) and Git ignores. What is neither ignored nor committed stays where it is.
fn bring(from: &Path, to: &Path) -> Result<usize, String> {
    let l = |a: &[&str]| { let r = once(from, a, None); if r.ok { Ok(r.out.split('\0').filter(|p| !p.is_empty() && !p.ends_with('/')).map(str::to_owned).collect::<Vec<_>>()) } else { Err(r.error) } };
    let named = l(&["ls-files", "--others", "--ignored", &format!("--exclude-from={INCLUDE}"), "-z"])?; let seen: std::collections::HashSet<String> = l(&["ls-files", "--others", "--exclude-standard", "-z"])?.into_iter().collect(); let mut n = 0; let mut bad = None;
    for p in named.iter().filter(|p| !seen.contains(*p)) {
        let (a, b) = (from.join(p), to.join(p)); if b.exists() || a.starts_with(to) { continue; } let r = b.parent().map_or(Ok(()), fs::create_dir_all).and_then(|_| { #[cfg(unix)] if let Ok(t) = fs::read_link(&a) { return std::os::unix::fs::symlink(t, &b); } fs::copy(&a, &b).map(|_| ()) });
        match r { Ok(_) => n += 1, Err(e) => bad = Some(format!("{p}: {e}")) }
    }
    bad.map_or(Ok(n), Err)
}
/// A thread's own worktree: a new branch <prefix><id> from HEAD, in ~/.terminalvibe/worktrees/<id>/<repo name>.
pub fn worktree_add(cwd: &Path, prefix: &str) -> Value {
    let err = |e: String| json!({ "ok": false, "error": e });
    let Some((root, _)) = repo(cwd) else { return err("The project folder is not a git repository.".into()) };
    if !git(cwd, &["rev-parse", "--verify", "-q", "HEAD"]).ok { return err("The project has no commits yet.".into()); }
    once(cwd, &["worktree", "prune"], None); // forget worktrees whose folders were deleted by hand
    let id = hex(&random_bytes::<4>());
    let branch = format!("{}{id}", prefix.trim());
    let dir = config_dir().join("worktrees").join(&id).join(root.file_name().unwrap_or("repo".as_ref()));
    if let Err(e) = fs::create_dir_all(dir.parent().unwrap()) { return err(e.to_string()); }
    let r = once(cwd, &["worktree", "add", "-b", &branch, &show(&dir), "HEAD"], None);
    if !r.ok { let _ = fs::remove_dir_all(dir.parent().unwrap()); return err(r.error); }
    // Started from a subfolder: the same one of the worktree, if git tracks it.
    let sub = crate::util::real(cwd).ok().and_then(|c| Some(dir.join(c.strip_prefix(&root).ok()?))).filter(|s| s.exists());
    json!({ "ok": true, "root": dir, "path": sub.unwrap_or_else(|| dir.clone()), "branch": branch })
}
/// Only a worktree TerminalVibe made. Git refuses one with uncommitted or untracked files, and its branch goes only when it
/// is merged. None when it's gone, else the reason it stays.
pub fn worktree_remove(w: &Value) -> Option<String> {
    let own = regex::Regex::new(r"/\.terminalvibe/worktrees/[0-9a-f]{8}/[^/]+/?$").unwrap();
    let tv = |b: &str| b.len() >= 8 && b.is_char_boundary(b.len() - 8) && b[b.len() - 8..].bytes().all(|c| c.is_ascii_hexdigit());
    let dir = PathBuf::from(w["root"].as_str().filter(|d| own.is_match(d) && Path::new(d).is_absolute())?);
    if !dir.exists() {
        // Deleted by hand: drop git's stale record of it, and its branch if merged.
        if let Some(p) = w["project"].as_str().map(Path::new).filter(|p| p.exists()) {
            if once(p, &["worktree", "prune"], None).ok { if let Some(b) = w["branch"].as_str().filter(|b| tv(b)) { once(p, &["branch", "-d", b], None); } }
        }
        let _ = fs::remove_dir(dir.parent()?);
        return None;
    }
    let i = git(&dir, &["rev-parse", "--path-format=absolute", "--show-toplevel", "--git-common-dir", "--abbrev-ref", "HEAD"]);
    if !i.ok { return Some(i.error); }
    let mut l = i.out.lines();
    let (top, common, branch) = (l.next()?, Path::new(l.next()?), l.next()?);
    let r = once(common, &["worktree", "remove", top], None);
    if !r.ok { return Some(if r.error.contains("modified or untracked") { "it has uncommitted changes".into() } else { r.error }); }
    let _ = fs::remove_dir(dir.parent()?);
    if tv(branch) { once(common, &["branch", "-d", branch], None); }
    None
}
pub fn project_create(parent: &str, name: &str) -> Value {
    let err = |e: String| json!({ "ok": false, "error": e });
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\']) { return err("Enter a folder name, not a path.".into()); }
    let dir = if parent.is_empty() { home() } else { parent.into() }.join(name);
    if let Err(e) = fs::create_dir(&dir) { return err(if e.kind() == std::io::ErrorKind::AlreadyExists { format!("{} already exists.", dir.display()) } else { e.to_string() }); }
    let r = once(&dir, &["init"], None);
    if r.ok { json!({ "ok": true, "path": dir }) } else { err(r.error) }
}

// ── GitHub, through the user's own gh ──
pub(crate) fn gh_env() -> Env { let mut e = terminal_env(&env()); e.insert("GH_PROMPT_DISABLED".into(), "1".into()); e }
fn gh(args: &[&str]) -> Res<String> {
    let r = run("gh", args, Some(&home()), Some(&gh_env()), Duration::from_secs(15));
    if r.ok { return Ok(r.text()); }
    Err(if r.missing { "Install the GitHub CLI (gh) to use pull requests.".into() } else if r.timed_out { "The GitHub request timed out.".into() }
        else { r.err.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("The GitHub request failed.").to_owned() })
}
fn origin(url: &str) -> Option<String> {
    let c = regex::Regex::new(r"(?i)github\.com[:/]([\w.-]+)/([\w.-]+?)(?:\.git)?/?$").unwrap().captures(url.trim())?;
    Some(format!("{}/{}", &c[1], &c[2]))
}
fn github_repo(cwd: &Path) -> Option<String> { let r = git(cwd, &["remote", "get-url", "origin"]); if r.ok { origin(&r.out) } else { None } }
pub(crate) fn https(v: &Value) -> bool { v["url"].as_str().is_some_and(|u| u.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://"))) }

/// The open issues of a project's repository, the newest hundred.
pub fn issues(cwd: &Path) -> Value {
    let Some(repo) = github_repo(cwd) else { return json!({ "error": "No github.com origin remote found for this project." }) };
    let l: Vec<Value> = match gh(&["issue", "list", "--repo", &repo, "--state", "open", "--limit", "100", "--json", "number,title,url"]).map(|o| serde_json::from_str(&o)) {
        Ok(Ok(l)) => l,
        _ => match crate::net::get_json(&format!("https://api.github.com/repos/{repo}/issues?state=open&per_page=100"), &[("Accept", "application/vnd.github+json")], 15) {
            Some(Value::Array(l)) => l.iter().filter(|p| p["pull_request"].is_null()).map(|p| json!({ "number": p["number"], "title": p["title"], "url": p["html_url"] })).collect(),
            _ => return json!({ "error": "Could not load issues." }),
        },
    };
    json!({ "issues": l.into_iter().filter(https).collect::<Vec<_>>() })
}
pub fn pull_requests(cwd: &Path) -> Value {
    let Some(repo) = github_repo(cwd) else { return json!({ "error": "No github.com origin remote found for this project." }) };
    let pulls: Vec<Value> = match gh(&["api", "--hostname", "github.com", "--paginate", "--jq", ".[] | {number,title,url:.html_url,draft}", &format!("repos/{repo}/pulls?state=open&per_page=100")]) {
        Ok(out) => match out.lines().filter(|l| !l.is_empty()).map(serde_json::from_str).collect() { Ok(p) => p, Err(_) => return json!({ "error": "Could not read the pull request results." }) },
        // gh needs a login even for public repos; GitHub's API doesn't.
        Err(e) => match crate::net::get_json(&format!("https://api.github.com/repos/{repo}/pulls?state=open&per_page=100"), &[("Accept", "application/vnd.github+json")], 15) {
            Some(Value::Array(l)) => l.iter().map(|p| json!({ "number": p["number"], "title": p["title"], "url": p["html_url"], "draft": p["draft"] })).collect(),
            _ if e.contains("gh auth login") => return json!({ "error": "Sign in to GitHub to see pull requests for this repo.", "auth": true }),
            _ => return json!({ "error": e }),
        },
    };
    json!({ "pulls": pulls.into_iter().filter(https).collect::<Vec<_>>() })
}
/// Every open PR (or issue) of the GitHub repos behind the given folders.
pub fn all_pull_requests(cwds: &Value, kind: &str) -> Value {
    let Some(list) = cwds.as_array() else { return json!({ "error": "No projects." }) };
    let mut dirs: Vec<PathBuf> = list.iter().filter_map(abs).collect();
    dirs.sort();
    dirs.dedup();
    let mut repos: Vec<String> = par(&dirs, 20, |d| github_repo(d)).into_iter().flatten().collect();
    repos.sort();
    repos.dedup();
    if repos.is_empty() { return json!({ "repos": repos, "pulls": [] }); }
    let me = match gh(&["api", "user", "--jq", ".login"]) {
        Ok(m) => m, Err(e) if e.contains("gh auth login") => return json!({ "auth": true, "error": "Sign in to GitHub to see pull requests." }), Err(e) => return json!({ "error": e }) };
    let (cmd, fields) = if kind == "issues" { ("issue", "number,title,url,author,createdAt,updatedAt,labels,assignees") } else { ("pr", "number,title,url,author,isDraft,createdAt,updatedAt,headRefName,labels,reviewDecision,reviewRequests") };
    let results = par(&repos, 16, |r| gh(&[cmd, "list", "--repo", r, "--state", "open", "--limit", "100", "--json", fields]).and_then(|o| serde_json::from_str::<Vec<Value>>(&o).map_err(|e| e.to_string())));
    let (mut pulls, mut errors) = (vec![], vec![]);
    for (repo, r) in repos.iter().zip(results) {
        match r { Ok(l) => pulls.extend(l.into_iter().filter(https).map(|mut p| { p["repo"] = repo.as_str().into(); p })), Err(e) => errors.push(format!("{repo}: {e}")) }
    }
    json!({ "me": me.trim(), "repos": repos, "pulls": pulls, "errors": errors })
}

// Sign-in: gh's browser login without a TTY prints a one-time code, then waits until it's entered on GitHub.
#[derive(Default)]
struct Login { child: Mutex<Option<Child>>, state: Mutex<(Option<String>, Option<Value>)>, changed: Condvar }
static LOGIN: Mutex<Option<Arc<Login>>> = Mutex::new(None);
pub fn login_cancel() { if let Some(l) = LOGIN.lock().unwrap().as_ref() { if let Some(c) = l.child.lock().unwrap().as_mut() { let _ = c.kill(); } } }
pub fn login_start() -> Value {
    login_cancel();
    let e = gh_env();
    let Some(bin) = which("gh", &e) else { return json!({ "error": "Install the GitHub CLI (gh) to sign in." }) };
    let mut child = match crate::sys::command(bin).args(["auth", "login", "--web", "--hostname", "github.com"]).env_clear().envs(&e).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
        Ok(c) => c, Err(e) => return json!({ "error": e.to_string() }) };
    let login = Arc::new(Login::default());
    let text = Arc::new(Mutex::new(String::new()));
    let pipes: [Box<dyn Read + Send>; 2] = [Box::new(child.stdout.take().unwrap()), Box::new(child.stderr.take().unwrap())];
    *login.child.lock().unwrap() = Some(child);
    *LOGIN.lock().unwrap() = Some(login.clone());
    let readers = pipes.map(|mut p| {
        let (login, text) = (login.clone(), text.clone());
        std::thread::spawn(move || {
            let code = regex::Regex::new(r"\b([A-Z0-9]{4}-[A-Z0-9]{4})\b").unwrap();
            let mut b = [0; 4096];
            while let Ok(n @ 1..) = p.read(&mut b) {
                let mut t = text.lock().unwrap();
                t.push_str(&String::from_utf8_lossy(&b[..n]));
                if let Some(c) = code.captures(&t) { login.state.lock().unwrap().0.get_or_insert(c[1].into()); login.changed.notify_all(); }
            }
        })
    });
    let l = login.clone();
    std::thread::spawn(move || {
        for r in readers { let _ = r.join(); }
        let ok = loop {
            if let Some(s) = l.child.lock().unwrap().as_mut().and_then(|c| c.try_wait().ok().flatten()) { break s.success(); }
            std::thread::sleep(Duration::from_millis(50));
        };
        let last = text.lock().unwrap().trim().lines().last().unwrap_or("Sign-in was cancelled.").to_owned();
        l.state.lock().unwrap().1 = Some(if ok { json!({ "ok": true }) } else { json!({ "error": last }) });
        l.changed.notify_all();
    });
    let s = login.changed.wait_while(login.state.lock().unwrap(), |s| s.0.is_none() && s.1.is_none()).unwrap();
    s.0.as_ref().map(|c| json!({ "code": c })).or_else(|| s.1.clone()).unwrap()
}
pub fn login_wait() -> Value {
    let Some(l) = LOGIN.lock().unwrap().clone() else { return json!({ "error": "No sign-in in progress." }) };
    let s = l.changed.wait_while(l.state.lock().unwrap(), |s| s.1.is_none()).unwrap();
    s.1.clone().unwrap()
}

/// `f` over `items`, at most `n` at a time, answers in order.
pub fn par<T: Sync, R: Send>(items: &[T], n: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|s| for _ in 0..n.min(items.len()) {
        s.spawn(|| loop { let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed); let Some(x) = items.get(i) else { break }; *out[i].lock().unwrap() = Some(f(x)); });
    });
    out.into_iter().map(|m| m.into_inner().unwrap().unwrap()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn repo_dir() -> PathBuf {
        let d = crate::util::real(std::env::temp_dir()).unwrap().join(format!("tv-git-{}", random36(8)));
        fs::create_dir(&d).unwrap();
        for a in [&["init", "-q", "-b", "main"][..], &["config", "user.email", "t@example.invalid"], &["config", "user.name", "t"], &["config", "commit.gpgsign", "false"]] { assert!(once(&d, a, None).ok); }
        fs::write(d.join("a.txt"), "one\ntwo\n").unwrap();
        fs::create_dir(d.join("sub")).unwrap();
        fs::write(d.join("sub/b.txt"), "b\n").unwrap();
        assert!(once(&d, &["add", "."], None).ok && once(&d, &["commit", "-qm", "x"], None).ok);
        d
    }
    #[cfg(unix)]
    #[test]
    fn a_worktree_gets_what_it_needs() {
        let d = repo_dir(); let w = |p: &str, t: &str| { let f = d.join(p); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, t).unwrap(); };
        w(".gitignore", ".env*\nnode_modules/\nsecret/\n"); w(INCLUDE, "# mine\n.env*\n!.env.old\nsecret/\nnotes.txt\n"); for f in [".env", ".env.old", "sub/.env.local", "secret/né w.key", "node_modules/a/b.js", "notes.txt"] { w(f, f); } assert!(once(&d, &["add", ".gitignore", INCLUDE], None).ok && once(&d, &["commit", "-qm", "y"], None).ok);
        let v = worktree_new(&d.join("sub"), &json!({ "prefix": "me/", "setup": "pwd; echo \"$TERMINALVIBE_PROJECT\" > made; exit 3" }), |_| {}); assert_eq!(v["ok"], true, "{v}"); let to = PathBuf::from(v["root"].as_str().unwrap());
        assert!(v["branch"].as_str().unwrap().starts_with("me/")); assert_eq!(v["path"], show(&to.join("sub")).as_str()); assert!(v["warn"].as_str().unwrap().starts_with("The set-up command failed"), "{v}");
        for (f, there) in [(".env", true), (".env.old", false), ("sub/.env.local", true), ("secret/né w.key", true), ("node_modules/a/b.js", false), ("notes.txt", false)] { assert_eq!(to.join(f).exists(), there, "{f}"); } assert_eq!(fs::read_to_string(to.join("sub/made")).unwrap().trim(), show(&d));
        fs::remove_file(to.join("sub/made")).unwrap(); assert_eq!(worktree_remove(&json!({ "root": v["root"], "branch": v["branch"], "project": show(&d) })), None); assert!(!to.exists() && !once(&d, &["branch", "--list", "me/*"], None).out.contains("me/")); fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn a_turn_is_diffed_undone_and_never_staged() {
        let d = repo_dir();
        assert_eq!(branch(&show(&d.join("sub"))).unwrap(), "main");
        let from = snapshot(&d).unwrap();
        fs::write(d.join("a.txt"), "one\nTWO\n").unwrap();
        fs::write(d.join("new file.txt"), "n\n").unwrap(); fs::write(d.join("été.txt"), "n\n").unwrap();
        let st = status(&d.join("sub"));
        assert_eq!(st, json!({ show(&d.join("a.txt")): "M", show(&d.join("new file.txt")): "U", show(&d.join("été.txt")): "U" }));
        let to = snapshot(&d).unwrap();
        assert!(once(&d, &["diff", "--cached", "--quiet"], None).ok, "staging area untouched");
        let v = turn_diff(&show(&d), &from, &to);
        assert_eq!((v[0]["add"].as_u64(), v[0]["del"].as_u64(), v[0]["patch"].as_str()), (Some(1), Some(1), Some("@@ -1,2 +1,2 @@\n one\n-two\n+TWO")));
        assert_eq!(v.as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap().to_owned()).collect::<Vec<_>>(), ["a.txt", "new file.txt", "été.txt"].map(|n| show(&d.join(n))));
        assert_eq!(undo_turn(&d, &from, &to, &["/etc/passwd".into()])["error"], "A file is outside the repository.");
        assert_eq!(undo_turn(&d, &from, &to, &[show(&d.join("a.txt")), show(&d.join("new file.txt"))]), json!({"ok":true}));
        assert_eq!(fs::read_to_string(d.join("a.txt")).unwrap(), "one\ntwo\n");
        assert!(!d.join("new file.txt").exists());
        assert_eq!(checkout(&d, "-x")["ok"], false);
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn origins() {
        assert_eq!(origin("git@github.com:a/b.git\n").unwrap(), "a/b");
        assert_eq!(origin("https://github.com/a/b.c/").unwrap(), "a/b.c");
        assert!(origin("https://gitlab.com/a/b").is_none());
    }
}
