//! Shells and SSH hosts offered for new tabs, and the hooks that make a shell report its folder.
use crate::util::*;
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use crate::sys::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const NOT_INTERACTIVE: [&str; 7] = ["nologin", "false", "git-shell", "tmux", "screen", "rbash", "systemd-home-fallback-shell"];

#[derive(Clone, Debug, PartialEq)]
pub enum Shell { Local(String), Ssh(String),
    /// Windows' shells go by a name. `home`: arguments for starting in its own home folder.
    Named { id: String, label: String, command: String, args: Vec<String>, home: Vec<String> } }
impl Shell {
    pub fn json(&self) -> Value {
        match self {
            Shell::Local(c) => json!({ "id": c, "label": c.rsplit('/').next(), "command": c }),
            Shell::Named { id, label, command, .. } => json!({ "id": id, "label": label, "command": command }),
            Shell::Ssh(h) => json!({ "id": format!("ssh:{h}"), "label": format!("ssh {h}"), "ssh": h }),
        }
    }
}
#[cfg(windows)]
fn windows_shells() -> Vec<Shell> {
    let dir = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty()).map(PathBuf::from);
    let system = dir("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()).join("System32");
    let under = |k: &str, p: &str| dir(k).map(|d| d.join(p));
    let git = [("ProgramFiles", r"Git\bin\bash.exe"), ("ProgramFiles(x86)", r"Git\bin\bash.exe"), ("LOCALAPPDATA", r"Programs\Git\bin\bash.exe")];
    let mut v: Vec<Shell> = [("powershell", "Windows PowerShell", Some(system.join(r"WindowsPowerShell\v1.0\powershell.exe"))), ("pwsh", "PowerShell 7", under("ProgramFiles", r"PowerShell\7\pwsh.exe")),
        ("cmd", "Command Prompt", dir("ComSpec").or_else(|| Some(system.join("cmd.exe")))), ("git-bash", "Git Bash", git.iter().find_map(|g| under(g.0, g.1).filter(|p| p.exists())))]
        .into_iter().filter_map(|(id, label, c)| Some(Shell::Named { id: id.into(), label: label.into(), command: show(&c.filter(|c| c.exists())?), args: vec![], home: vec![] })).collect();
    let wsl = system.join("wsl.exe");
    if wsl.exists() { v.extend(distros(&wsl).into_iter().map(|n| Shell::Named { id: format!("wsl:{n}"), label: n.clone(), command: show(&wsl), args: vec!["-d".into(), n], home: vec!["--cd".into(), "~".into()] })); }
    v
}
/// WSL's systems. Asking starts WSL, which can take seconds: that happens in the background, once a minute at most.
#[cfg(windows)]
fn distros(wsl: &Path) -> Vec<String> {
    static KNOWN: Mutex<(Option<Instant>, Vec<String>)> = Mutex::new((None, vec![]));
    let mut k = KNOWN.lock().unwrap();
    if k.0.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
        k.0 = Some(Instant::now());
        let w = show(wsl);
        std::thread::spawn(move || { let r = run(&w, &["-l", "-q"], None, None, Duration::from_secs(15)); KNOWN.lock().unwrap().1 = if r.ok { parse_wsl(&r.out) } else { vec![] }; });
    }
    k.1.clone()
}
/// wsl.exe prints UTF-16. Docker's systems are its own, not shells.
#[cfg(windows)]
fn parse_wsl(out: &[u8]) -> Vec<String> {
    let t = String::from_utf16_lossy(&out.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>());
    t.lines().map(|l| l.replace(['\0', '\u{feff}'], "").trim().to_owned()).filter(|l| !l.is_empty() && !l.to_lowercase().starts_with("docker-desktop")).collect()
}
/// What a tab starts when nothing else is chosen.
#[cfg(windows)]
pub fn standard() -> PathBuf { match windows_shells().into_iter().next() { Some(Shell::Named { command, .. }) => command.into(), _ => "cmd.exe".into() } }
#[cfg(unix)]
pub fn standard() -> PathBuf { env_var("SHELL").unwrap_or_else(|| "/bin/bash".into()).into() }
#[cfg_attr(windows, allow(dead_code))]
fn local_shells(etc: &str) -> Vec<Shell> {
    let mut seen = vec![];
    let mut out = vec![];
    for c in etc.lines().map(str::trim).filter(|c| c.starts_with('/')) {
        let name = c.rsplit('/').next().unwrap_or("");
        if NOT_INTERACTIVE.contains(&name) || seen.contains(&name) || !Path::new(c).exists() { continue; }
        seen.push(name);
        out.push(Shell::Local(c.into()));
    }
    out
}
pub fn list() -> Vec<Shell> {
    #[cfg(windows)] let mut v = windows_shells();
    #[cfg(unix)] let mut v = local_shells(&fs::read_to_string("/etc/shells").unwrap_or_default());
    v.extend(ssh_hosts(&fs::read_to_string(ssh_config()).unwrap_or_default()).into_iter().map(Shell::Ssh));
    v
}
/// None when a saved shell is gone: the caller uses the system default.
pub fn find(id: &str) -> Option<Shell> {
    // A saved SSH tab still opens if its Host line was removed from ~/.ssh/config.
    if let Some(h) = id.strip_prefix("ssh:") { return plain_host(h).then(|| Shell::Ssh(h.into())); }
    // A saved WSL tab opens before WSL has told what it has.
    #[cfg(windows)] if let Some(n) = id.strip_prefix("wsl:").filter(|n| !n.is_empty() && !n.starts_with('-')) { return windows_shells().into_iter().find(|s| matches!(s, Shell::Named { id: i, .. } if i == id)).or_else(|| Some(Shell::Named { id: id.into(), label: n.into(), command: show(&which("wsl", &env())?), args: vec!["-d".into(), n.into()], home: vec!["--cd".into(), "~".into()] })); }
    list().into_iter().find(|s| matches!(s, Shell::Local(c) | Shell::Named { id: c, .. } if c == id))
}

// ── SSH hosts ──
// A host name reaches ssh as an argument and comes back from saved tabs, so only plain names pass: no options, no shell syntax.
fn plain_host(h: &str) -> bool { !h.is_empty() && !h.starts_with('-') && h.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.@:%-".contains(&c)) }
fn ssh_config() -> PathBuf { home().join(".ssh/config") }

/// `Key value` or `Key = value` → the value, when the line's key is `key` (any case).
fn directive<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let l = line.trim_start();
    if !l.get(..key.len())?.eq_ignore_ascii_case(key) { return None; }
    let r = &l[key.len()..];
    let t = r.trim_start();
    let v = match t.strip_prefix('=') { Some(v) => v.trim(), None if t.len() < r.len() => t.trim(), None => return None };
    (!v.is_empty()).then_some(v)
}
fn ssh_hosts(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for n in text.lines().filter_map(|l| directive(l, "Host")).flat_map(str::split_whitespace) { if plain_host(n) && !out.iter().any(|o| o == n) { out.push(n.into()); } }
    out
}
struct Block { top: usize, start: usize, end: usize }
/// The block of a host with its own `Host <name>` line, with the comments right above it, and without the trailing blank
/// lines and comments that introduce the next one. A name shared on one line isn't ours to edit.
fn block(lines: &[&str], name: &str) -> Option<Block> {
    let start = lines.iter().position(|l| directive(l, "Host").is_some_and(|v| v.eq_ignore_ascii_case(name)))?;
    let head = |l: &str| { let l = l.trim_start().to_ascii_lowercase(); ["host", "match"].iter().any(|k| l.strip_prefix(k).is_some_and(|r| !r.starts_with(|c: char| c.is_alphanumeric() || c == '_'))) };
    let (mut end, mut top) = (start + 1, start);
    while end < lines.len() && !head(lines[end]) { end += 1; }
    while end > start + 1 && { let l = lines[end - 1].trim_start(); l.is_empty() || l.starts_with('#') } { end -= 1; }
    while top > 0 && lines[top - 1].trim_start().starts_with('#') { top -= 1; }
    Some(Block { top, start, end })
}
const KEYS: [&str; 3] = ["HostName", "User", "Port"];
pub fn ssh_list() -> Value {
    let text = fs::read_to_string(ssh_config()).unwrap_or_default();
    let lines: Vec<&str> = text.split('\n').collect();
    ssh_hosts(&text).into_iter().map(|name| {
        let b = block(&lines, &name);
        let body = b.as_ref().map_or(&[][..], |b| &lines[b.start + 1..b.end]);
        let v = KEYS.map(|k| body.iter().find_map(|l| directive(l, k)).and_then(|v| v.split_whitespace().next()).unwrap_or(""));
        json!({ "name": name, "hostName": v[0], "user": v[1], "port": v[2], "editable": b.is_some() })
    }).collect()
}
/// Writes through a symlink (dotfile managers link ~/.ssh/config), keeps the file private, and leaves the previous version next to it.
fn write_ssh(text: &str, before: Option<&str>) -> Res<()> {
    let real = crate::util::real(ssh_config()).unwrap_or_else(|_| ssh_config());
    let put = |p: PathBuf, t: &str| fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(p).and_then(|mut f| f.write_all(t.as_bytes()));
    let with = |e: &str| { let mut o = real.clone().into_os_string(); o.push(e); PathBuf::from(o) };
    let go = || -> std::io::Result<()> {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(real.parent().unwrap())?;
        if let Some(b) = before { put(with(".terminalvibe.bak"), b)?; }
        let tmp = with(&format!(".tv-{}.tmp", std::process::id()));
        put(tmp.clone(), text)?;
        fs::rename(tmp, &real)
    };
    go().map_err(|e| e.to_string())
}
/// Every field is checked against a strict pattern: a newline or space would let one write extra config lines (a ProxyCommand runs code).
fn check_ssh(a: &Value) -> Res<(String, [String; 3])> {
    let t = |k: &str| match &a[k] { Value::String(s) => s.trim().to_owned(), Value::Number(n) => n.to_string(), _ => String::new() };
    let (name, host, port) = (t("name"), t("host"), t("port"));
    if !plain_host(&name) { return Err("Name can use letters, digits, \".\", \"-\" and \"_\"".into()); }
    let (user, hn) = host.split_once('@').unwrap_or(("", &host));
    let word = |s: &str, extra: &[u8]| s.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c) || extra.contains(&c));
    if hn.is_empty() || hn.starts_with('-') || !word(hn, b":") || !word(user, b"") || (host.contains('@') && user.is_empty()) { return Err("Host must look like user@192.168.1.10 or example.com".into()); }
    if !port.is_empty() && !(port.bytes().all(|c| c.is_ascii_digit()) && port.parse::<u32>().is_ok_and(|p| (1..=65535).contains(&p))) { return Err("Port must be a number from 1 to 65535".into()); }
    let port = if port == "22" { String::new() } else { port.clone() }; // ssh's default
    Ok((name, [hn.into(), user.into(), port]))
}
fn save_text(a: &Value, old: &str, text: &str) -> Res<String> {
    let (name, values) = check_ssh(a)?;
    if ssh_hosts(text).iter().any(|h| h.eq_ignore_ascii_case(&name) && !h.eq_ignore_ascii_case(old)) { return Err(format!("A host named {name} already exists")); }
    if old.is_empty() {
        let mut t = text.to_owned();
        if !t.is_empty() { if !t.ends_with('\n') { t.push('\n'); } t.push('\n'); }
        t += &format!("Host {name}\n");
        for (k, v) in KEYS.iter().zip(&values).filter(|(_, v)| !v.is_empty()) { t += &format!("  {k} {v}\n"); }
        return Ok(t);
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let b = block(&lines, old).ok_or_else(|| format!("{old} can only be edited in ~/.ssh/config"))?;
    let lead = |l: &str| l[..l.len() - l.trim_start().len()].to_owned();
    let mut body: Vec<String> = lines[b.start + 1..b.end].iter().map(|l| l.to_string()).collect();
    let indent = body.iter().map(|l| (lead(l), l)).find(|(i, l)| !i.is_empty() && !l.trim().is_empty()).map_or("  ".into(), |(i, _)| i);
    for (k, v) in KEYS.iter().zip(&values) {
        match (body.iter().position(|l| directive(l, k).is_some()), v.is_empty()) {
            (Some(i), false) => body[i] = format!("{}{k} {v}", lead(&body[i])),
            (Some(i), true) => { body.remove(i); }
            (None, false) => { let at = if *k == "HostName" { 0 } else { body.len() }; body.insert(at, format!("{indent}{k} {v}")); }
            _ => {}
        }
    }
    let mut out: Vec<String> = lines[..b.start].iter().map(|l| l.to_string()).collect();
    out.push(format!("{}Host {name}", lead(lines[b.start])));
    out.extend(body);
    out.extend(lines[b.end..].iter().map(|l| l.to_string()));
    Ok(out.join("\n"))
}
/// An error message, or null once written.
pub fn ssh_save(a: &Value, old: &str) -> Value {
    let before = fs::read_to_string(ssh_config()).ok();
    json!(save_text(a, old, before.as_deref().unwrap_or("")).and_then(|t| write_ssh(&t, before.as_deref())).err())
}
pub fn ssh_remove(name: &str) -> Value {
    let before = fs::read_to_string(ssh_config()).unwrap_or_default();
    let mut lines: Vec<&str> = before.split('\n').collect();
    let Some(b) = block(&lines, name) else { return format!("{name} can only be removed in ~/.ssh/config").into() };
    lines.drain(b.top..b.end);
    let mut t = lines.join("\n");
    while t.contains("\n\n\n") { t = t.replace("\n\n\n", "\n\n"); }
    json!(write_ssh(t.trim_start_matches('\n'), Some(&before)).err())
}
/// BatchMode never waits on a prompt, so a host that asks for a password still answers: "Permission denied" means the
/// server was reached, which is what this tests.
pub fn ssh_test(name: &str) -> Value {
    if !plain_host(name) { return json!({ "ok": false, "message": "Invalid host name" }); }
    let t = Instant::now();
    let r = run("ssh", &["-o", "BatchMode=yes", "-o", "ConnectTimeout=8", name, "true"], None, None, Duration::from_secs(15));
    let ms = t.elapsed().as_millis() as u64;
    let line = r.err.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("");
    if r.ok { return json!({ "ok": true, "ms": ms, "message": "Connected" }); }
    if line.to_lowercase().contains("permission denied") { return json!({ "ok": true, "ms": ms, "message": "Reachable, asks for a password or key" }); }
    let line = line.strip_prefix("ssh:").map_or(line, str::trim_start);
    let m = if r.timed_out { "No answer in 15s" } else if r.missing { "ssh is not installed" } else if line.is_empty() { "Connection failed" } else { line };
    json!({ "ok": false, "ms": ms, "message": m })
}

#[cfg(unix)]
const SSH_RECONNECT: &str = concat!("n=0; while :; do printf \"\\033[2mConnecting to %s...\\033[0m\\r\\n\" \"$0\"; ssh -t -o ConnectTimeout=10 -o ServerAliveInterval=15 -o ServerAliveCountMax=3 \"$0\" \"$1\"; s=$?; ",
    "[ $s -eq 255 ] || exit $s; n=$((n+1)); ",
    "printf \"\\033[2mNo connection to %s (attempt %d). Retrying in 5s, Ctrl+C to stop.\\033[0m\\r\\n\\r\\n\" \"$0\" $n; sleep 5; done");
fn session(pane: &str) -> String { format!("tv-{}", pane.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').take(8).collect::<String>()) }
/// The remote side attaches (or creates) a tmux session named after the pane, so a restart or a dropped connection comes
/// back to the same session. Without tmux on the host it is a plain login shell.
pub fn ssh_launch(host: &str, pane: &str) -> (PathBuf, Vec<String>) {
    let remote = format!("command -v tmux >/dev/null 2>&1 && exec tmux new-session -A -s {} || exec \"$SHELL\" -l", session(pane));
    #[cfg(windows)] return ("ssh".into(), ["-t", "-o", "ConnectTimeout=10", "-o", "ServerAliveInterval=15", "-o", "ServerAliveCountMax=3", host, &remote].map(String::from).into());
    #[cfg(unix)] ("/bin/sh".into(), vec!["-c".into(), SSH_RECONNECT.into(), host.into(), remote])
}
/// Closing the tab ends the remote session too; quitting the app leaves it for the next launch.
pub fn ssh_end(host: &str, pane: &str) {
    let (h, c) = (host.to_owned(), format!("tmux kill-session -t {}", session(pane)));
    std::thread::spawn(move || run("ssh", &["-o", "BatchMode=yes", &h, &c], None, None, Duration::from_secs(20)));
}

// ── Environment and startup files of a new terminal ──

/// Child programs must detect this terminal, not the one that launched us.
pub fn terminal_env(base: &Env) -> Env {
    let mut e = base.clone();
    for k in ["KITTY_WINDOW_ID", "KITTY_PID", "KONSOLE_VERSION", "KONSOLE_DBUS_SESSION", "KONSOLE_DBUS_WINDOW", "KONSOLE_DBUS_SERVICE", "ITERM_SESSION_ID",
        "ITERM_PROFILE", "WEZTERM_EXECUTABLE", "WEZTERM_PANE", "WEZTERM_UNIX_SOCKET", "GHOSTTY_RESOURCES_DIR", "WT_Session", "WT_SESSION", "WARP_HONOR_PS1",
        "VSCODE_INJECTION", "TABBY_CONFIG_DIRECTORY", "COLUMNS", "LINES",
        // Started from an agent: agents opened here must run as their own top-level sessions, or Claude Code turns transcript saving off.
        "CLAUDECODE", "CLAUDE_CODE_CHILD_SESSION", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_SESSION_ID", "CLAUDE_CODE_SESSION_ATTENDED", "CLAUDE_CODE_MESSAGING_SOCKET",
        "CLAUDE_CODE_MESSAGING_TOKEN", "CLAUDE_PID", "CLAUDE_AGENT_SDK_VERSION", "CODEX_SANDBOX", "CODEX_SANDBOX_NETWORK_DISABLED", "T3CODE_THREAD_ID"] { e.remove(k); }
    for (k, v) in [("TERM", "xterm-256color"), ("COLORTERM", "truecolor"), ("TERM_PROGRAM", "TerminalVibe"), ("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION")),
        // Claude Code only wraps redraws in synchronized output for terminals it knows; the page honours it.
        ("CLAUDE_CODE_FORCE_SYNC_OUTPUT", "1")] { e.insert(k.into(), v.into()); }
    e.entry("CLAUDE_CODE_NO_FLICKER".into()).or_insert_with(|| "1".into()); // full-screen Claude Code by default
    e
}

// Windows can't be asked for PowerShell's folder: it tells it after each prompt. Given as an argument, because script files
// can be forbidden; profiles still load, and the user's prompt runs first so that it sees $?.
#[cfg(windows)]
const POWERSHELL: &str = "$__tvPrompt=$function:prompt;$global:__tvLast=0;function global:prompt{$ok=$?;$n=$global:LASTEXITCODE;$h=(Get-History -Count 1).Id;$d='';if($h -and $h -ne $global:__tvLast){$global:__tvLast=$h;$c=0;if(!$ok){$c=1;if($n){$c=$n}};$d=[char]27+']133;D;'+$c+[char]7};if(!$ok){Write-Error '' -ErrorAction Ignore};$p=& $__tvPrompt;[Console]::Write($d+[char]27+']7;file:///'+[uri]::EscapeDataString((Get-Location -PSProvider FileSystem).ProviderPath)+[char]7+[char]27+']133;A'+[char]7);$global:LASTEXITCODE=$n;$p}";
// WSL's shells tell a Windows path, so that a new tab of any shell can start there.
#[cfg(windows)]
const WSL_DIR: &str = "  local dir\n  dir=\"$(wslpath -w \"$PWD\" 2>/dev/null)\"\n";
#[cfg(windows)]
const WSL_TELL: &str = r##"  [ -z "$dir" ] || printf "\e]7;file:///%s\a" "${dir//\%/%25}"
"##;
#[cfg(windows)]
const WSL_LOGIN: &str = "[ ! -r /etc/profile ] || source /etc/profile\nif [ -r ~/.bash_profile ]; then source ~/.bash_profile; elif [ -r ~/.bash_login ]; then source ~/.bash_login; elif [ -r ~/.profile ]; then source ~/.profile; fi\n";
// Without the files, or in another shell, it still opens.
#[cfg(windows)]
const WSL_START: &str = r##"shell=$(getent passwd "$(id -un)" | cut -d: -f7); [ -r "$TV_WSL_DIR/bashrc" ] && case "$shell" in */zsh) export ZDOTDIR="$TV_WSL_DIR"; exec "$shell" -l;; */bash) exec "$shell" --rcfile "$TV_WSL_DIR/bashrc";; esac; exec "${shell:-/bin/sh}" -l"##;
/// The files of Git Bash and of WSL's shells, made from those of Linux.
#[cfg(windows)]
fn windows_files(kind: &str) -> Vec<(&'static str, String)> {
    let cut = |t: &str, from: &str, to: &str, new: &str| { let i = t.find(from).unwrap(); let j = i + t[i..].find(to).unwrap(); format!("{}{new}{}", &t[..i], &t[j..]) };
    let report = "  printf \"\\e]133;A";
    if kind == "bash" { return vec![("bashrc", format!("source /etc/profile\n{}", BASHRC.replacen("dir=\"$PWD\"", "dir=\"/$(pwd -W)\"", 1)))]; }
    let rc = cut(&cut(&cut(BASHRC, "# Inter", "__terminal", WSL_LOGIN), "  local dir", "  [ -z", WSL_DIR), "  printf \"\\e]7", report, WSL_TELL);
    vec![("bashrc", rc), (".zshenv", format!("unset ZDOTDIR\n{ZSHENV}export ZDOTDIR=\"$TV_WSL_DIR\"\n")), (".zprofile", ZPROFILE.into()), (".zshrc", cut(ZSHRC, "  printf \"\\e]7", report, &format!("{WSL_DIR}{WSL_TELL}")))]
}
const BASHRC: &str = r##"# Interactive tabs load bashrc once; login profiles may source it again.
[ ! -r ~/.bashrc ] || source ~/.bashrc
# What a command ended with. PS0 is only used for a line that has one.
PS0="${PS0-}"'${PWD:$((__terminal_vibe_ran=1)):0}'
__terminal_vibe_cwd() {
  local code=$?
  local dir="$PWD"
  [ -z "${__terminal_vibe_ran-}" ] || printf "\e]133;D;%s\a" "$code"
  __terminal_vibe_ran=
  printf "\e]7;file://%s%s\a" "${HOSTNAME:-localhost}" "${dir// /%20}"
  printf "\e]133;A\a"
  return "$code"
}
if [[ $(declare -p PROMPT_COMMAND 2>/dev/null) == "declare -a "* ]]; then
  PROMPT_COMMAND=(__terminal_vibe_cwd "${PROMPT_COMMAND[@]}")
else
  PROMPT_COMMAND="__terminal_vibe_cwd${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
fi
"##;
// zsh uses ZDOTDIR for both startup files and completion caches: the user's folder is restored before their files run, or
// Oh My Zsh rebuilds a completion dump for every tab. The compinit stub does the same for Ubuntu's /etc/zsh/zshrc.
const ZSHENV: &str = r##"[[ ! -r ${ZDOTDIR:-$HOME}/.zshenv ]] || source "${ZDOTDIR:-$HOME}/.zshenv"
typeset -g __terminal_vibe_zdotdir_set=${+ZDOTDIR}
typeset -g __terminal_vibe_zdotdir=${ZDOTDIR-}
compinit() { unfunction compinit; autoload -Uz compinit; local ZDOTDIR=$__terminal_vibe_zdotdir; compinit "$@" }
"##;
const ZPROFILE: &str = "[[ ! -r ${__terminal_vibe_zdotdir:-$HOME}/.zprofile ]] || source \"${__terminal_vibe_zdotdir:-$HOME}/.zprofile\"\n";
const ZSHRC: &str = r##"if (( __terminal_vibe_zdotdir_set )); then
  export ZDOTDIR=$__terminal_vibe_zdotdir
else
  unset ZDOTDIR
fi
[[ $functions[compinit] != *__terminal_vibe_zdotdir* ]] || { unfunction compinit; autoload -Uz compinit }
unset __terminal_vibe_zdotdir_set __terminal_vibe_zdotdir
[[ ! -r ${ZDOTDIR:-$HOME}/.zshrc ]] || source "${ZDOTDIR:-$HOME}/.zshrc"
__terminal_vibe_ran() { typeset -g __terminal_vibe_ran=1 }
__terminal_vibe_cwd() {
  local code=$?
  [[ -z ${__terminal_vibe_ran-} ]] || printf "\e]133;D;%s\a" $code
  __terminal_vibe_ran=
  printf "\e]7;file://${HOST:-localhost}${PWD}\a"
  printf "\e]133;A\a"
}
precmd_functions=(__terminal_vibe_cwd $precmd_functions)
preexec_functions+=(__terminal_vibe_ran)
"##;

#[derive(Default)]
pub struct Startup { pub args: Vec<String>, pub env: Vec<(String, String)> }

/// One private folder with the hook files for the whole app, removed when it exits: they are the same for every tab.
static HOOKS: Mutex<Option<PathBuf>> = Mutex::new(None);
/// The folder with the files of one kind of shell, in the app's own.
#[cfg(windows)]
fn hooks(kind: &str) -> std::io::Result<PathBuf> {
    let mut slot = HOOKS.lock().unwrap();
    let top = match slot.as_ref().filter(|d| d.exists()) { Some(d) => d.clone(), None => { let d = std::env::temp_dir().join(format!("tv-shell-{}", random36(10))); fs::create_dir(&d)?; *slot = Some(d.clone()); d } };
    let dir = top.join(kind);
    if !dir.join("bashrc").exists() { fs::create_dir_all(&dir)?; for (n, t) in windows_files(kind) { fs::write(dir.join(n), t)?; } }
    Ok(dir)
}
#[cfg(unix)]
fn hooks(env: &Env) -> std::io::Result<PathBuf> {
    let mut slot = HOOKS.lock().unwrap();
    if let Some(d) = slot.as_ref().filter(|d| d.join("bashrc").exists()) { return Ok(d.clone()); }
    let dir = std::env::temp_dir().join(format!("tv-shell-{}", random36(10)));
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let q = |v: &str| format!("'{}'", v.replace('\'', "'\\''"));
    let own = env.get("ZDOTDIR").map_or("unset ZDOTDIR".into(), |z| format!("export ZDOTDIR={}", q(z)));
    let zshenv = format!("{own}\n{ZSHENV}export ZDOTDIR={}\n", q(&show(&dir)));
    for (n, t) in [("bashrc", BASHRC), (".zshenv", &zshenv), (".zprofile", ZPROFILE), (".zshrc", ZSHRC)] {
        fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(dir.join(n))?.write_all(t.as_bytes())?;
    }
    *slot = Some(dir.clone());
    Ok(dir)
}
pub fn remove_hooks() { if let Some(d) = HOOKS.lock().unwrap().take() { let _ = fs::remove_dir_all(d); } }

#[cfg(windows)]
pub fn startup(shell: &Path, env: &Env) -> Startup {
    let args = |a: &[&str]| a.iter().map(|a| a.to_string()).collect();
    match &*crate::sys::program(&show(shell)).to_lowercase() {
        "powershell" | "pwsh" => Startup { args: args(&["-NoExit", "-Command", POWERSHELL]), env: vec![] },
        "cmd" => Startup { args: vec![], env: vec![("PROMPT".into(), format!(r"$e]7;file:///$P$e\$e]133;A$e\{}", env.get("PROMPT").map_or("$P$G", |p| p)))] },
        "bash" => hooks("bash").map_or_else(|_| Startup::default(), |d| Startup { args: vec!["--rcfile".into(), show(&d.join("bashrc"))], env: vec![] }),
        "wsl" => hooks("wsl").map_or_else(|_| Startup::default(), |d| Startup { args: args(&["-e", "sh", "-c", WSL_START]), env: vec![("TV_WSL_DIR".into(), show(&d)), ("WSLENV".into(), env.get("WSLENV").filter(|w| !w.is_empty()).map_or("TV_WSL_DIR/p".into(), |w| format!("{w}:TV_WSL_DIR/p")))] }),
        _ => Startup::default(),
    }
}
#[cfg(unix)]
/// Arguments and variables that make this shell report its folder and prompts. The user's own config is never touched.
pub fn startup(shell: &Path, env: &Env) -> Startup {
    let name = shell.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if name != "bash" && name != "zsh" { return Startup::default(); }
    let Ok(dir) = hooks(env) else { return Startup::default() };
    if name == "bash" { Startup { args: vec!["--rcfile".into(), show(&dir.join("bashrc"))], env: vec![] } }
    else { Startup { args: vec![], env: vec![("ZDOTDIR".into(), show(&dir))] } }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn windows_files_and_lists() {
        let u: Vec<u8> = "Ubuntu\r\ndocker-desktop\r\nDebian 12\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(parse_wsl(&u), ["Ubuntu", "Debian 12"]);
        assert!(windows_files("bash")[0].1.contains(r#"local dir="/$(pwd -W)""#));
        for (n, t) in windows_files("wsl") { if n.ends_with("rc") { assert!(t.contains("wslpath -w") && t.contains(r#"printf "\e]133;A"#) && !t.contains("HOST") , "{n}: {t}"); } }
        assert!(matches!(&list()[..], [Shell::Named { id, .. }, ..] if id == "powershell" || id == "cmd"));
    }
    #[test]
    fn ssh_config_edits_keep_everything_else() {
        let t = "# work\nHost a b\n  User x\n\n# mine\nHost box\n\tHostName 1.2.3.4\n\tIdentityFile ~/k\n\n# next\nHost *\n  Compression yes\n";
        assert_eq!(ssh_hosts(t), ["a", "b", "box"]);
        let e = save_text(&json!({"name":"box2","host":"me@h.example","port":"2222"}), "box", t).unwrap();
        assert_eq!(e, t.replace("Host box\n\tHostName 1.2.3.4\n\tIdentityFile ~/k\n", "Host box2\n\tHostName h.example\n\tIdentityFile ~/k\n\tUser me\n\tPort 2222\n"));
        assert!(save_text(&json!({"name":"a","host":"h"}), "a", t).unwrap_err().contains("only be edited"));
        assert!(save_text(&json!({"name":"x","host":"h\n ProxyCommand x"}), "", t).is_err());
        assert!(save_text(&json!({"name":"-o","host":"h"}), "", t).is_err());
        assert!(save_text(&json!({"name":"BOX","host":"h"}), "", t).unwrap_err().contains("exists"));
        assert!(save_text(&json!({"name":"n","host":"h","port":"22"}), "", "").unwrap() == "Host n\n  HostName h\n");
    }
    #[cfg(unix)]
    #[test]
    fn hooks_run_in_real_shells() {
        for sh in ["/bin/bash", "/usr/bin/zsh", "/bin/zsh"].map(Path::new).into_iter().filter(|p| p.exists()) {
            let e = env();
            let s = startup(sh, &e);
            let mut full = terminal_env(&e);
            full.extend(s.env);
            let mut a = s.args;
            a.extend(["-i".into(), "-c".into(), "__terminal_vibe_cwd".into()]);
            let a: Vec<&str> = a.iter().map(String::as_str).collect();
            let out = run(&show(sh), &a, Some(Path::new("/tmp")), Some(&full), Duration::from_secs(10)).text();
            assert!(out.contains("\x1b]7;file://") && out.contains("/tmp\x07\x1b]133;A\x07"), "{sh:?}: {out:?}");
        }
    }
}
