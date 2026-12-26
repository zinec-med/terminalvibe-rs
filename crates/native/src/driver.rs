//! Web pages through a browser the user has: Chrome, Edge, Brave, Chromium and the like. Its windows are taken into this
//! program's (see `embed`), where that can't be it has none and sends pictures. It runs with a profile of its own, and is driven over a pipe only it and this program have (Chromium's DevTools protocol, nothing
//! listens on the network). To the rest of the app it is `terminalvibe-web`: the same orders, the same news.
use crate::pics::Pic;
use crate::{tell, Ev};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicU32, Ordering::*};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// Which engine is in use: what an earlier one still says is not listened to.
pub static TURN: AtomicU32 = AtomicU32::new(0);
const WATCH: &str = include_str!("watch.js");
/// Text a page copies by itself.
const COPY: &str = "(() => { const c = globalThis.Clipboard?.prototype; if (!c?.writeText) return; const say = t => document.dispatchEvent(new CustomEvent('__tv-copy', { detail: String(t) })), a = c.writeText, b = c.write; c.writeText = function (t) { say(t); return a.call(this, t); }; c.write = function (l) { try { for (const i of l) if (i.types.includes('text/plain')) i.getType('text/plain').then(x => x.text()).then(say, () => {}); } catch {} return b.call(this, l); }; })()";
/// What a page opens by itself gets a window, not a tab in its own one: both can be seen at once here.
const OPEN: &str = "(() => { const open = window.open; window.open = function (u, t, f) { return open.call(this, ...(arguments.length ? [u] : []), ...(arguments.length > 1 || !f ? [t ?? '_blank'] : []), f ? /popup|width|height/i.test(f) ? f : f + ',popup' : 'popup'); }; })()";
/// Developer tools get a connection that goes through here.
const LINK: &str = "(() => { let open; class Line extends EventTarget { constructor() { super(); this.readyState = 0; open = this; setTimeout(() => { this.readyState = 1; this.tell(new Event('open')); }); } tell(e) { this['on' + e.type]?.(e); this.dispatchEvent(e); } send(t) { __tvSend(t); } close() { this.readyState = 3; this.tell(new CloseEvent('close')); } } Object.assign(Line, { CONNECTING: 0, OPEN: 1, CLOSING: 2, CLOSED: 3 }); window.WebSocket = Line; window.__tvGot = t => open?.tell(new MessageEvent('message', { data: t })); })()";

// ── Which browsers there are ──
static LAST: std::sync::Mutex<Option<(Instant, Vec<(String, PathBuf)>)>> = std::sync::Mutex::new(None);
/// Another one is there now, or one less.
pub fn forget() { *LAST.lock().unwrap() = None; }
/// Their names and programs.
pub fn browsers() -> Vec<(String, PathBuf)> {
    // The settings ask for each picture they draw: the disk is asked every few seconds.
    let mut l = LAST.lock().unwrap(); if let Some((at, l)) = &*l { if at.elapsed() < Duration::from_secs(20) { return l.clone(); } } let new = look(); *l = Some((Instant::now(), new.clone())); new
}
fn look() -> Vec<(String, PathBuf)> {
    let mut l: Vec<(String, PathBuf)> = vec![];
    #[cfg(windows)] {
        let dirs: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"].iter().filter_map(|v| std::env::var_os(v)).map(PathBuf::from).collect();
        for (name, p) in [("Google Chrome", r"Google\Chrome\Application\chrome.exe"), ("Microsoft Edge", r"Microsoft\Edge\Application\msedge.exe"), ("Brave", r"BraveSoftware\Brave-Browser\Application\brave.exe"), ("Vivaldi", r"Vivaldi\Application\vivaldi.exe"), ("Chromium", r"Chromium\Application\chrome.exe")] { if let Some(p) = dirs.iter().map(|d| d.join(p)).find(|p| p.is_file()) { l.push((name.into(), p)); } }
    }
    #[cfg(target_os = "macos")] {
        let dirs = [PathBuf::from("/Applications"), tv_core::util::home().join("Applications")];
        for (name, app) in [("Google Chrome", "Google Chrome"), ("Microsoft Edge", "Microsoft Edge"), ("Brave", "Brave Browser"), ("Vivaldi", "Vivaldi"), ("Chromium", "Chromium")] { if let Some(p) = dirs.iter().map(|d| d.join(format!("{app}.app/Contents/MacOS/{app}"))).find(|p| p.is_file()) { l.push((name.into(), p)); } }
    }
    #[cfg(target_os = "linux")] {
        let env = tv_core::util::env();
        for (name, files) in [("Google Chrome", &["google-chrome-stable", "google-chrome", "google-chrome-beta"][..]), ("Chromium", &["chromium", "chromium-browser"]), ("Brave", &["brave-browser", "brave-browser-stable", "brave"]), ("Microsoft Edge", &["microsoft-edge-stable", "microsoft-edge"]), ("Vivaldi", &["vivaldi-stable", "vivaldi"])] { if let Some(p) = files.iter().find_map(|f| tv_core::util::which(f, &env)) { l.push((name.into(), p)); } }
    }
    if let Some(p) = tv_core::engine::exe() { l.insert(0, ("Chromium (downloaded)".into(), p)); } l
}
/// Another one, should this one not start.
pub fn better(exe: &Path) -> Option<(String, PathBuf)> { browsers().into_iter().find(|b| b.1 != exe) }
/// Where it keeps its pages' data. (A snap may not look into hidden folders.)
fn profile(exe: &Path) -> PathBuf {
    if tv_core::engine::is_own(exe) { return tv_core::util::config_dir().join("browsers/downloaded"); }
    let name: String = exe.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let real = std::fs::canonicalize(exe).unwrap_or(exe.into()); let snap = real.starts_with("/snap") || real.ends_with("bin/snap") || std::fs::read(&real).is_ok_and(|b| b.len() < 20_000 && b.windows(9).any(|w| w == b"/snap/bin"));
    if snap { tv_core::util::home().join("snap/chromium/common/terminalvibe") } else { tv_core::util::config_dir().join("browsers").join(name) }
}

enum In { Order(Value), Got(Vec<u8>), Ack(String, i64), Over }
/// The window's end of the line: whole lines of orders.
struct Line(Sender<In>, Vec<u8>);
impl Write for Line {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { self.1.extend_from_slice(b); while let Some(i) = self.1.iter().position(|c| *c == b'\n') { let l: Vec<u8> = self.1.drain(..=i).collect(); if let Ok(v) = serde_json::from_slice(&l) { self.0.send(In::Order(v)).map_err(|_| std::io::ErrorKind::BrokenPipe)?; } } Ok(b.len()) }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

/// Two of them can't share a profile: a second window of this program gets another one.
fn own(dir: PathBuf) -> std::io::Result<(PathBuf, std::fs::File)> {
    for n in 1..20 {
        let d = if n == 1 { dir.clone() } else { dir.with_file_name(format!("{}-{n}", dir.file_name().unwrap_or_default().to_string_lossy())) }; std::fs::create_dir_all(&d)?;
        // (One that is just ending gets a moment.)
        let f = std::fs::File::create(d.join("in-use"))?; for _ in 0..if n == 1 { 10 } else { 1 } { match f.try_lock() { Ok(()) => return Ok((d, f)), Err(std::fs::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(80)), Err(std::fs::TryLockError::Error(_)) => return Ok((d, f)) } }
    }
    Err(std::io::Error::other("all its profiles are in use"))
}
/// The number of its version, before it starts.
fn version(exe: &Path) -> Option<u32> {
    let major = |t: &str| { let (n, rest) = t.split_once('.')?; (rest.split('.').count() == 3 && rest.bytes().all(|b| b.is_ascii_digit() || b == b'.')).then(|| n.parse::<u32>().ok())? };
    if tv_core::engine::is_own(exe) { return tv_core::engine::version().as_deref().and_then(major); }
    // On Windows it doesn't say: the files of each version are in a folder with its name.
    if cfg!(windows) { return std::fs::read_dir(exe.parent()?).ok()?.flatten().filter(|e| e.path().is_dir()).filter_map(|e| major(&e.file_name().to_string_lossy())).max(); }
    let mut c = tv_core::sys::command(exe).arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?; let end = Instant::now() + Duration::from_secs(3);
    while c.try_wait().ok()?.is_none() { if Instant::now() > end { let _ = c.kill(); let _ = c.wait(); return None; } std::thread::sleep(Duration::from_millis(4)); }
    let mut t = String::new(); c.stdout.take()?.read_to_string(&mut t).ok()?; t.split_whitespace().find_map(major)
}
/// Who the browser is, as it said itself the last time: `{ version, agent }`. Asked again for another version.
fn identity(dir: &Path) -> Value { std::fs::read(dir.join("identity.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null) }
/// How big the user's screen is, in pixels.
pub static SCREEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// What it said last, should it stop.
static WORDS: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(vec![]);
/// Why it stopped, as well as can be told.
pub fn why(code: Option<std::process::ExitStatus>) -> String {
    let t = String::from_utf8_lossy(&WORDS.lock().unwrap()).into_owned(); let find = |w: &[&str]| t.lines().rev().find(|l| w.iter().any(|w| l.contains(w)) && !l.to_lowercase().contains("dbus")); let last = find(&["FATAL", "rror while loading"]).or_else(|| find(&["ERROR"]));
    // [123:123:1225/010203.4:FATAL:some/file.cc:12] What was wrong.
    let last = last.map(|l| l.split_once("] ").map_or(l, |x| x.1).trim().chars().take(220).collect::<String>()).filter(|l| !l.is_empty());
    #[cfg(unix)] let end = code.map(|c| { use std::os::unix::process::ExitStatusExt; c.signal().map_or_else(|| format!("code {}", c.code().unwrap_or(0)), |n| format!("signal {n}")) });
    #[cfg(windows)] let end = code.and_then(|c| c.code()).map(|c| if c < 0 { format!("code 0x{:08X}", c as u32) } else { format!("code {c}") });
    match (end, last) { (Some(e), Some(l)) => format!("It ended with {e}: {l}"), (Some(e), None) => format!("It ended with {e}."), (None, Some(l)) => l, _ => String::new() }
}
/// The program itself. Brave's is behind a script that hides how it ended.
fn real(exe: &Path) -> PathBuf {
    if !cfg!(target_os = "linux") { return exe.into(); } let to = std::fs::canonicalize(exe).unwrap_or(exe.into()); let starts = |p: &Path, w: &[u8]| { let mut b = [0u8; 4]; std::fs::File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_ok() && b.starts_with(w) };
    let own = to.with_file_name("brave"); if to.file_name().is_some_and(|n| n.to_string_lossy().starts_with("brave")) && starts(&to, b"#!") && starts(&own, b"\x7fELF") { own } else { exe.into() }
}
/// An empty profile next to the usual one, once a browser didn't start with that. Which one it is now is in a file beside them.
fn anew(dir: &Path, stage: u32) -> (PathBuf, Option<(PathBuf, u32)>) {
    let note = dir.with_extension("now"); let n = std::fs::read_to_string(&note).ok().and_then(|t| t.trim().parse::<u32>().ok()).unwrap_or(0); let name = |n: u32| if n == 0 { dir.to_path_buf() } else { dir.with_file_name(format!("{}-new{n}", dir.file_name().unwrap_or_default().to_string_lossy())) };
    if stage < 2 { return (name(n), None); } let to = name(n + 1); if stage == 2 { let _ = std::fs::remove_dir_all(&to); } (to, Some((note, n + 1)))
}
/// Before it starts: one of ours that still has this profile is ended (a second one would only hand over to it and stop), and what it had open the last time is
/// forgotten. That is never shown again here, and Brave 1.101 doesn't start with it after it was ended the hard way.
fn ready(dir: &Path) {
    let mut l: Vec<i32> = vec![]; let kept = std::fs::read_to_string(dir.join("running")).unwrap_or_default(); let mut kept = kept.split_whitespace().filter_map(|n| n.parse::<u64>().ok()); let (pid, _start) = (kept.next().unwrap_or(0) as i32, kept.next().unwrap_or(0));
    #[cfg(windows)] if pid > 4 && tv_core::sys::list().iter().any(|p| p.pid == pid && p.start == _start) { l.push(pid); }
    #[cfg(unix)] { let lock = std::fs::read_link(dir.join("SingletonLock")).ok().and_then(|t| t.to_string_lossy().rsplit('-').next()?.parse::<i32>().ok()); let mine = format!("--user-data-dir={}", dir.display()); for p in [Some(pid), lock].into_iter().flatten() { if p > 1 && !l.contains(&p) && tv_core::procs::argv(p).contains(&mine) { l.push(p); } } }
    if !l.is_empty() {
        let end = Instant::now() + Duration::from_millis(1200); let left = |l: &[i32]| l.iter().any(|p| tv_core::procs::alive(*p)); #[cfg(unix)] for p in &l { unsafe { libc::kill(*p, libc::SIGTERM); } }
        while left(&l) && Instant::now() < end { std::thread::sleep(Duration::from_millis(15)); }
        for p in l.iter().filter(|p| tv_core::procs::alive(**p)) { #[cfg(unix)] unsafe { libc::kill(*p, libc::SIGKILL); } #[cfg(windows)] tv_core::sys::kill_tree(*p); } std::thread::sleep(Duration::from_millis(30));
    }
    for n in ["Sessions", "Sessions_Encrypted"] { let _ = std::fs::remove_dir_all(dir.join("Default").join(n)); }
    // Brave asks an archive about each page that isn't found, for a button nobody sees here. (There is an option against it, but some versions, 1.90 for one, stop at their first window with it.)
    if dir.file_name().is_some_and(|n| n.to_string_lossy().contains("brave")) {
        let f = dir.join("Default").join("Preferences"); let t = std::fs::read_to_string(&f); let v = match &t { Ok(t) => serde_json::from_str::<Value>(t).ok(), Err(_) => Some(json!({})) };
        if let Some(mut v) = v.filter(|v| v.is_object() && v["brave"]["wayback_machine_enabled"] != false) { if v["brave"].is_null() { v["brave"] = json!({}); } if v["brave"].is_object() { v["brave"]["wayback_machine_enabled"] = false.into(); let _ = std::fs::create_dir_all(dir.join("Default")); let _ = std::fs::write(&f, v.to_string()); } }
    }
}
/// What it takes to have this browser draw in its window (see `drawn`), as found out before: for this version of it.
pub fn draws(exe: &Path) -> u32 { let t = std::fs::read_to_string(profile(exe).with_extension("drawn")).unwrap_or_default(); t.split_once(' ').filter(|t| t.0 == build(exe)).and_then(|t| t.1.trim().parse().ok()).unwrap_or(0) }
pub fn drew(exe: &Path, way: u32) { let f = profile(exe).with_extension("drawn"); if way == 0 { let _ = std::fs::remove_file(f); } else { let _ = std::fs::write(f, format!("{} {way}", build(exe))); } }
/// Another one is there after each update.
fn build(exe: &Path) -> String { std::fs::metadata(real(exe)).ok().map_or(String::new(), |m| format!("{}-{}", m.len(), m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |t| t.as_secs()))) }
/// What it keeps only to draw and load faster: it makes that anew. (Damaged, it leaves pages blank: https://github.com/brave/brave-browser/issues/62762)
fn undraw(dir: &Path) {
    for n in ["Cache", "Code Cache", "GPUCache", "DawnGraphiteCache", "DawnWebGPUCache"] { let _ = std::fs::remove_dir_all(dir.join("Default").join(n)); } for n in ["GPUPersistentCache", "GraphiteDawnCache", "GrShaderCache", "ShaderCache"] { let _ = std::fs::remove_dir_all(dir.join(n)); }
}
/// Before it starts with windows in ours: no zoom of its own, and in Brave no strip of buttons beside each page (3: never).
fn settle_in(dir: &Path, brave: bool) {
    let f = dir.join("Default/Preferences"); let had = std::fs::read(&f); let mut v = match &had { Ok(b) => match serde_json::from_slice::<Value>(b) { Ok(v) if v.is_object() => v, _ => return }, Err(e) if brave && e.kind() == std::io::ErrorKind::NotFound => json!({}), Err(_) => return };
    let zoomed = v.pointer_mut("/partition/per_host_zoom_levels").and_then(Value::as_object_mut).is_some_and(|m| { let had = !m.is_empty(); m.clear(); had }); let strip = brave && v.pointer("/brave/sidebar/sidebar_show_option") != Some(&json!(3)); if !zoomed && !strip { return; }
    if strip { if !v["brave"].is_object() { v["brave"] = json!({}); } if !v["brave"]["sidebar"].is_object() { v["brave"]["sidebar"] = json!({}); } v["brave"]["sidebar"]["sidebar_show_option"] = 3.into(); } if had.is_err() { let _ = std::fs::create_dir_all(dir.join("Default")); } let _ = std::fs::write(&f, v.to_string());
}
/// Start it. `k`: the window's scale.
/// What was asked for of a page's window: `clip` in the page's own pixels from the corner of what is seen, as big as the engine would have made it.
fn part(png: &str, with: &Value, k: f64, z: f64) -> Option<String> {
    let all = image::load_from_memory(&tv_core::util::unb64(png)?).ok()?.to_rgb8(); let (w, h) = (all.width() as f64, all.height() as f64); let c = &with["clip"]; let f = |n: &str| c[n].as_f64(); let to = k * z;
    let (x, y) = ((f("x").unwrap_or(0.0) * to).round().clamp(0.0, w - 1.0), (f("y").unwrap_or(0.0) * to).round().clamp(0.0, h - 1.0)); let (cw, ch) = (f("width").map_or(w, |v| (v * to).round()).clamp(1.0, w - x), f("height").map_or(h, |v| (v * to).round()).clamp(1.0, h - y));
    let by = f("scale").unwrap_or(1.0) / z; let n = |v: f64| (v * by).round().max(1.0) as u32; let mut p = image::imageops::crop_imm(&all, x as u32, y as u32, cw as u32, ch as u32).to_image();
    if (by - 1.0).abs() > 0.001 { p = image::imageops::resize(&p, n(cw), n(ch), if by < 1.0 { image::imageops::FilterType::Triangle } else { image::imageops::FilterType::CatmullRom }); }
    let mut o = std::io::Cursor::new(vec![]); if with["format"] == "jpeg" { image::codecs::jpeg::JpegEncoder::new_with_quality(&mut o, with["quality"].as_f64().unwrap_or(80.0).clamp(1.0, 100.0) as u8).encode_image(&p).ok()?; } else { p.write_to(&mut o, if with["format"] == "webp" { image::ImageFormat::WebP } else { image::ImageFormat::Png }).ok()?; }
    Some(tv_core::util::b64(&o.into_inner()))
}
/// `own`: its windows are to be in ours. `stage`: how often it has stopped before it said anything. The second time it gets only what it can't do without, from the third on an empty profile too.
pub fn start(exe: &Path, k: f32, turn: u32, own_windows: bool, stage: u32, way: u32) -> std::io::Result<(Child, Box<dyn Write + Send>)> {
    let (theirs, to) = std::io::pipe()?; let (mut from, out) = std::io::pipe()?;
    let mut c = tv_core::sys::command(real(exe)); let (dir, fresh) = anew(&profile(exe), stage); let (dir, lock) = own(dir)?; ready(&dir); if way == crate::drawn::FRESH { undraw(&dir); } WORDS.lock().unwrap().clear();
    #[cfg(unix)] unsafe {
        use std::os::{fd::AsRawFd, unix::process::CommandExt}; let (a, b) = (theirs.as_raw_fd(), out.as_raw_fd());
        c.pre_exec(move || { let (a, b) = (libc::fcntl(a, libc::F_DUPFD_CLOEXEC, 10), libc::fcntl(b, libc::F_DUPFD_CLOEXEC, 10)); if a < 0 || b < 0 || libc::dup2(a, 3) < 0 || libc::dup2(b, 4) < 0 { return Err(std::io::Error::last_os_error()); } Ok(()) });
    }
    #[cfg(windows)] {
        use std::os::windows::io::AsRawHandle; use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT}; let l = [theirs.as_raw_handle(), out.as_raw_handle()];
        for h in l { if unsafe { SetHandleInformation(h as _, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 { return Err(std::io::Error::last_os_error()); } }
        c.arg(format!("--remote-debugging-io-pipes={},{}", l[0] as usize, l[1] as usize));
    }
    if own_windows { c.args(["--kiosk", "--window-position=-32000,-32000", "--disable-infobars"]); if cfg!(unix) { c.arg("--ozone-platform=x11"); } } else { c.arg("--headless=new"); }
    // (On Windows Brave hides each new window from the system until it paints that window's frame. In ours it has none: it would stay hidden, unseen and deaf to the mouse.)
    c.args(["--remote-debugging-pipe", "--no-first-run", "--no-default-browser-check", "--no-startup-window", "--disable-backgrounding-occluded-windows", "--hide-crash-restore-bubble"]);
    // On Windows some start themselves once more, and lose the line to us: as somebody else when this program is run by an administrator, or (Edge) to be rid of a compatibility mode.
    if cfg!(windows) { c.args(["--do-not-de-elevate", "--edge-skip-compat-layer-relaunch"]); }
    if way == crate::drawn::PLAIN { c.arg("--disable-direct-composition"); }
    // A browser that hasn't been updated for a while says so in a bubble over the page. It is updated as ever, just not from here.
    c.arg("--simulate-outdated-no-au=Tue, 31 Dec 2099 23:59:59 GMT");
    if stage > 0 { c.arg("--disable-features=BackForwardCache,CalculateNativeWinOcclusion,Translate,BraveWorkaroundNewWindowFlash"); }
    else {
        c.args(["--disable-component-update", "--disable-background-networking", "--disable-sync", "--disable-domain-reliability", "--no-pings", "--disable-extensions", "--disable-features=BackForwardCache,SpareRendererForSitePerProcess,AutofillServerCommunication,AimServerEligibilityEnabled,AimServerRequestOnStartupEnabled,AimEnabled,NetworkTimeServiceQuerying,PreconnectToSearch,OptimizationHints,MediaRouter,Translate,CalculateNativeWinOcclusion,PreloadTopChromeWebUI,BraveWorkaroundNewWindowFlash,InitialWebUI,WebUIReloadButton,WebUIOmniboxPopup",
            // Parts of it nobody sees here, each a process of its own.
            "--disable-component-extensions-with-background-pages", "--disable-default-apps"]);
        if exe.file_stem().is_some_and(|n| n.to_string_lossy().to_lowercase().contains("brave")) { c.args(["--disable-brave-rewards-extension", "--disable-webtorrent-extension", "--disable-brave-update"]); }
    }
    c.arg(format!("--user-data-dir={}", dir.display())).arg(format!("--force-device-scale-factor={k}"));
    // It is the user who browses: without this, a browser with another program at its controls tells each page that a robot is there, and sites answer
    // with their "are you human" pages. While an agent does steer a page, that page is told so (`steered`).
    c.arg("--disable-blink-features=AutomationControlled");
    // Without a window it adds "Headless" to its name. (With this alone it would leave out the rest of what it says of itself: see `settle`.)
    // Its own zoom, which it keeps for each site, would come on top of ours.
    if own_windows { settle_in(&dir, exe.file_stem().is_some_and(|n| n.to_string_lossy().to_lowercase().contains("brave"))); }
    let v = if own_windows { None } else { version(exe) }; let mut said = identity(&dir); let agent = if own_windows { json!({}) } else if v.is_some() && said["version"].as_u64() == v.map(u64::from) { said["agent"].take() } else { Value::Null }; if let Some(n) = agent["userAgent"].as_str() { c.arg(format!("--user-agent={n}")); }
    let s = SCREEN.load(Relaxed); if s > 0 && !own_windows { c.arg(format!("--screen-info={{{}x{}}}", s >> 32, s as u32)); }
    if !crate::web::engine_gpu() && !own_windows { c.arg("--disable-gpu"); }
    if stage == 0 && tv_core::config::low_memory() { c.args(["--renderer-process-limit=1", "--process-per-site", "--enable-low-end-device-mode"]); }
    if std::env::args().any(|a| a == "--no-sandbox") { c.arg("--no-sandbox"); }
    let mut says = None; if std::env::var_os("TERMINALVIBE_WEB_LOG").is_none() { let (from, to) = std::io::pipe()?; c.stderr(to); says = Some(from); }
    let child = c.stdin(Stdio::null()).stdout(Stdio::null()).spawn()?; drop((theirs, out, c));
    if let Some(mut from) = says { std::thread::spawn(move || { let mut b = [0u8; 2048]; while let Ok(n @ 1..) = from.read(&mut b) { if TURN.load(SeqCst) != turn { continue; } let mut w = WORDS.lock().unwrap(); w.extend_from_slice(&b[..n]); if w.len() > 8192 { let cut = w.len() - 4096; w.drain(..cut); } } }); }
    { let (dir, pid) = (dir.clone(), child.id()); std::thread::spawn(move || { #[cfg(windows)] let start = tv_core::sys::list().iter().find(|p| p.pid == pid as i32).map_or(0, |p| p.start); #[cfg(unix)] let start = 0; let _ = std::fs::write(dir.join("running"), format!("{pid} {start}")); }); }
    let (tx, rx) = channel(); let pid = child.id(); let got = tx.clone(); let catcher = own_windows.then(|| crate::embed::Catcher::new(pid)).flatten();
    std::thread::spawn(move || {
        let (mut b, mut part, mut seen) = (vec![0u8; 1 << 16], Vec::<u8>::new(), 0);
        while let Ok(n @ 1..) = from.read(&mut b) { part.extend_from_slice(&b[..n]); while let Some(i) = part[seen..].iter().position(|c| *c == 0) { let rest = part.split_off(seen + i + 1); part.pop(); if got.send(In::Got(std::mem::replace(&mut part, rest))).is_err() { return; } seen = 0; } seen = part.len(); }
        let _ = got.send(In::Over); if TURN.load(SeqCst) == turn { tell(Ev::WebOver(pid)); }
    });
    let (pics, frames) = channel(); { let back = tx.clone(); std::thread::spawn(move || draw(frames, back, turn)); }
    let mut d = Driver { catcher, own: own_windows, taken: HashMap::new(), twice: vec![], to: Box::new(to), n: OWN, wait: HashMap::new(), pages: HashMap::new(), lines: HashMap::new(), worlds: HashMap::new(), marks: HashMap::new(), frames: HashMap::new(), k, turn, zooms: HashMap::new(), pics, held: vec![], dir, agent, downloads: HashMap::new(), opened: None, over: false, late: Some(Instant::now() + Duration::from_secs(20)), look: None, fresh };
    std::thread::spawn(move || { d.run(rx); drop(lock); }); Ok((child, Box::new(Line(tx, vec![]))))
}

// ── Pictures ──
struct Frame { page: String, line: String, ack: Option<i64>, data: String, /** An exact picture (else a quick one), and whether nothing has moved since. */ exact: Option<bool> }
/// The last exact picture of a page.
struct Exact { page: String, w: i32, h: i32, px: Vec<u32> }
/// A quick picture is a little off everywhere, letters most of all. Wherever it only tells what an exact one had already, that one stays: nothing shimmers around what moves.
fn mend(new: &mut [u32], old: &[u32], w: usize, h: usize) {
    const B: usize = 16;
    for y in (0..h).step_by(B) { let tall = B.min(h - y); for x in (0..w).step_by(B) {
        let wide = B.min(w - x); let (mut l, mut u, mut v) = (0i32, 0i32, 0i32); let mut far = 0i32;
        for r in y..y + tall {
            let at = r * w + x; for (a, b) in new[at..at + wide].iter().zip(&old[at..at + wide]) {
                let d = |s: u32| (a >> s & 255) as i32 - (b >> s & 255) as i32; let (r, g, b) = (d(16), d(8), d(0)); let y = (r * 77 + g * 150 + b * 29) >> 8; far = far.max(y.abs()); l += y; u += b - y; v += r - y;
            }
            if far > 24 { break; }
        }
        let n = (wide * tall) as i32; if far > 24 || l.abs() > n || u.abs() > n * 2 || v.abs() > n * 2 { continue; }
        for r in y..y + tall { let at = r * w + x; new[at..at + wide].copy_from_slice(&old[at..at + wide]); }
    } }
}
fn draw(rx: Receiver<Frame>, back: Sender<In>, turn: u32) {
    let mut before = Instant::now(); let mut exact: Vec<Exact> = vec![];
    while let Ok(f) = rx.recv() {
        // Only the last one of each page counts.
        let mut l = vec![f]; while let Ok(f) = rx.try_recv() { if let Some(i) = l.iter().position(|x| x.page == f.page) { let old = l.remove(i); if let Some(n) = old.ack { let _ = back.send(In::Ack(old.line, n)); } } l.push(f); }
        for f in l {
            // The next is made while this one is taken apart.
            if let Some(n) = f.ack { let _ = back.send(In::Ack(f.line, n)); }
            let at = Instant::now(); let Some(mut p) = tv_core::util::unb64(&f.data).and_then(|b| pixels(&b)) else { continue };
            if f.exact.is_some() { exact.retain(|e| e.page != f.page); exact.truncate(1); exact.insert(0, Exact { page: f.page.clone(), w: p.0, h: p.1, px: p.2.clone() }); }
            else if let Some(e) = exact.iter().find(|e| e.page == f.page && (e.w, e.h) == (p.0, p.1)) { mend(&mut p.2, &e.px, p.0 as usize, p.1 as usize); }
            if *crate::FRAMES { crate::note(format!("[cast] {} {}x{} {} KB unpack={:.1} since={:.1}", if f.data.starts_with("/9j") { "jpeg" } else { "exact" }, p.0, p.1, f.data.len() * 3 / 4096, at.elapsed().as_secs_f64() * 1000.0, (at - before).as_secs_f64() * 1000.0)); before = at; }
            if TURN.load(SeqCst) != turn { return; }
            if f.exact != Some(false) { tell(Ev::WebPic(f.page, p.0, p.1, p.2)); }
        }
    }
}
fn pixels(b: &[u8]) -> Option<(i32, i32, Vec<u32>)> {
    let i = image::load_from_memory(b).ok()?; let (w, h) = (i.width() as i32, i.height() as i32);
    let px = match &i { image::DynamicImage::ImageRgb8(i) => i.as_raw().chunks_exact(3).map(|p| (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32).collect(), _ => i.to_rgba8().as_raw().chunks_exact(4).map(|p| (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32).collect() };
    Some((w, h, px))
}

#[derive(Default)] struct Page {
    /// Its first address has arrived. A page that is still empty must not be told that it has the keyboard: loading an address right after that crashes it.
    here: bool,
    /// It crashed before showing anything, and was opened once more.
    retried: bool,
    popup: bool,
    /// Its session, and what waits for it. `frame`: its name in the browser. `world`: where our script runs in it.
    line: Option<String>, waiting: Vec<Value>, frame: String, world: Option<i64>, w: i32, h: i32, k: f32, shown: bool, focus: bool, zoom: f64, loading: bool, back: Option<i64>, forward: Option<i64>, closing: bool,
    /// Where the mouse is, and when the user last did something. What is dragged.
    /// What plays in it, and whether that was told; whether the user muted it, and the players it shows nowhere that were muted then.
    sound: crate::sound::Sound, loud: bool, mute: bool, hushed: Vec<(String, String)>,
    at: (f64, f64), touched: Option<Instant>, /** When an agent last did something to it. */ steered: Option<Instant>, behind: bool, /** Whose dialog waits for an answer, and how many there were. */ says: Option<String>, said: u64, drag: Option<Value>,
    /// Big pictures come in a quicker, less exact way while things move; an exact one follows. When.
    /** Pictures of another size than it should have, one after another. */ wrong: u32, calm: Option<Instant>, again: Option<Instant>, exact: Option<u64>, asked: Option<Instant>, exact_at: Option<Instant>, second: Option<String>, url: String, find: u64,
    /// Whose developer tools it shows, or: the session of those that look at it, and who shows them.
    /// Its window, once it is found; until when it is looked for, and when next. `direct`: it is in the app, and draws there by itself.
    win: Option<u64>, /** When to see whether that is the right one. */ sure: Option<Instant>, /** How often it didn't look so. */ doubt: u8, /** Steps of the wheel with Ctrl held, that wait for the page to listen; until when it does. */ turns: Option<Vec<Value>>, turned: Option<Instant>, /** Nobody has seen it for a while then. */ rest: Option<Instant>, direct: bool, hunt: Option<(Instant, Instant)>, /** Where it was opened from. */ from: Option<String>,
    of: Option<String>, watched: bool, tools: Option<(String, String)>, chooser: Option<(String, Value)>, pick: Option<(String, i64)>,
}
type Then = Box<dyn FnOnce(&mut Driver, Value) + Send>;
struct Driver { /** Takes the browser's windows, when they go into ours, and which page each is of, by the browser's numbers for them. */ catcher: Option<crate::embed::Catcher>, own: bool, taken: HashMap<i64, String>, /** Pages whose window was looked for a second time. */ twice: Vec<String>, to: Box<dyn Write + Send>, n: u64, wait: HashMap<u64, Then>, pages: HashMap<String, Page>,
    /// Sessions: the page each belongs to, and what it is for.
    lines: HashMap<String, (String, Kind)>, /** Where our script runs: in every frame of each session. */ worlds: HashMap<String, Vec<i64>>, /** The scripts that tell pages an agent is at work. */ marks: HashMap<String, String>, frames: HashMap<String, String>, k: f32, turn: u32, zooms: HashMap<String, f64>, pics: Sender<Frame>, /** What waits until we know who the browser is. */ held: Vec<Value>, dir: PathBuf, agent: Value, downloads: HashMap<String, (String, PathBuf)>, opened: Option<(String, String, Instant)>, over: bool,
    /// When it should have said something.
    late: Option<Instant>, /** When to see whether it opened something else. */ look: Option<Instant>, /** Where to note that this profile is the one from now on, once it has answered. */ fresh: Option<(PathBuf, u32)> }
#[derive(Clone, Copy, PartialEq)] enum Kind { Page, Frame, Tools, /** Where the exact pictures of a page come from. */ Second }

/// Chromium's own flags for keys held, as the DevTools protocol counts them.
fn held(m: i64) -> i64 { (m >> 3 & 1) | (m >> 2 & 1) << 1 | (m >> 7 & 1) << 2 | (m >> 1 & 1) << 3 }
fn buttons(m: i64) -> i64 { (m >> 4 & 1) | (m >> 6 & 1) << 1 | (m >> 5 & 1) << 2 }
/// CSS's names for cursors as Chromium numbers them.
fn cursor(n: &str) -> u32 { match n { "crosshair" => 1, "pointer" => 2, "text" => 3, "wait" => 4, "help" => 5, "e-resize" => 6, "n-resize" => 7, "ne-resize" => 8, "nw-resize" => 9, "s-resize" => 10, "se-resize" => 11, "sw-resize" => 12, "w-resize" => 13, "ns-resize" => 14, "ew-resize" => 15, "nesw-resize" => 16, "nwse-resize" => 17, "col-resize" => 18, "row-resize" => 19, "all-scroll" => 20, "move" => 29, "vertical-text" => 30, "cell" => 31, "context-menu" => 32, "alias" => 33, "progress" => 34, "no-drop" => 35, "copy" => 36, "none" => 37, "not-allowed" => 38, "zoom-in" => 39, "zoom-out" => 40, "grab" => 41, "grabbing" => 42, _ => 0 } }
fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }

impl Driver {
    fn say(&self, id: &str, mut v: Value) { v["page"] = id.into(); if TURN.load(SeqCst) == self.turn { tell(Ev::Web(v)); } }
    fn write(&mut self, v: &Value) { let mut b = v.to_string().into_bytes(); b.push(0); let _ = self.to.write_all(&b); }
    /// An order to the browser (`line` empty) or to a page.
    fn send(&mut self, line: &str, method: &str, params: Value, then: Option<Then>) -> u64 {
        self.n += 1; let mut v = json!({ "id": self.n, "method": method, "params": params }); if !line.is_empty() { v["sessionId"] = line.into(); } if let Some(t) = then { self.wait.insert(self.n, t); } self.write(&v); self.n
    }
    fn go(&mut self, line: &str, method: &str, params: Value) { self.send(line, method, params, None); }
    fn ask(&mut self, line: &str, method: &str, params: Value, then: impl FnOnce(&mut Driver, Value) + Send + 'static) { self.send(line, method, params, Some(Box::new(then))); }
    /// Our script in a page, in its own world.
    fn call(&mut self, id: &str, code: &str, then: impl FnOnce(&mut Driver, Value) + Send + 'static) { let Some((l, w)) = self.pages.get(id).and_then(|p| Some((p.line.clone()?, p.world?))) else { return }; self.ask(&l, "Runtime.evaluate", json!({ "expression": code, "contextId": w, "returnByValue": true, "userGesture": true, "awaitPromise": true }), |d, v| then(d, v["result"]["result"]["value"].clone())); }

    fn run(&mut self, rx: Receiver<In>) {
        self.ask("", "Browser.getVersion", json!({}), |d, v| {
            d.late = None; if let Some((f, n)) = d.fresh.take() { let turn = d.turn; std::thread::spawn(move || { std::thread::sleep(Duration::from_secs(8)); if TURN.load(SeqCst) == turn { let _ = std::fs::write(f, n.to_string()); } }); } d.say("", json!({ "is": "here" })); if !d.agent.is_null() { return; }
            let v = &v["result"]; let major = st(v, "product").rsplit('/').next().unwrap_or("").split('.').next().unwrap_or("").to_owned(); let ua = st(v, "userAgent").replace("HeadlessChrome", "Chrome");
            d.ask("", "Target.createTarget", json!({ "url": "chrome://version", "background": true }), move |d, v| { let t = st(&v["result"], "targetId").to_owned(); d.ask("", "Target.attachToTarget", json!({ "targetId": t, "flatten": true }), move |d, v| { let l = st(&v["result"], "sessionId").to_owned(); d.meet(l, t, ua, major, 40); }); });
        });
        self.go("", "Target.setDiscoverTargets", json!({ "discover": true }));
        let dir = Some(tv_core::util::home().join("Downloads")).filter(|d| d.is_dir()).unwrap_or(tv_core::util::home());
        self.go("", "Browser.setDownloadBehavior", json!({ "behavior": "allowAndName", "downloadPath": dir, "eventsEnabled": true }));
        loop {
            let next = self.pages.values().flat_map(|p| [p.calm, p.sure, p.again, p.hunt.map(|h| h.1), p.rest]).flatten().chain(self.late).chain(self.look).min();
            let m = match next { Some(t) => rx.recv_timeout(t.saturating_duration_since(Instant::now())), None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
            match m {
                Ok(In::Order(v)) => if self.agent.is_null() && v["do"] != "end" { self.held.push(v); } else { self.order(v); } Ok(In::Got(b)) => if let Ok(v) = serde_json::from_slice::<Value>(&b) { self.got(v); }, Ok(In::Ack(l, n)) => self.go(&l, "Page.screencastFrameAck", json!({ "sessionId": n })),
                Err(RecvTimeoutError::Timeout) => {} Ok(In::Over) | Err(_) => return,
            }
            if self.late.take_if(|t| *t <= Instant::now()).is_some() { for v in std::mem::take(&mut self.held) { if v["do"] == "open" { self.say(st(&v, "page"), json!({ "is": "failed", "url": v["url"], "text": "the browser doesn't answer" })); } } for (id, p) in &self.pages { self.say(id, json!({ "is": "failed", "url": p.url, "text": "the browser doesn't answer" })); } }
            let now = Instant::now(); let l: Vec<String> = self.pages.iter_mut().filter(|p| p.1.hunt.is_some_and(|h| h.1 <= now)).map(|(id, p)| { if let Some(h) = &mut p.hunt { h.1 = now + Duration::from_millis(400); } id.clone() }).collect(); for id in l { self.hunt(&id); }
            // It keeps all it is and does, but not what it only has to be quick on the screen.
            let l: Vec<String> = self.pages.iter_mut().filter_map(|(_, p)| p.rest.take_if(|t| *t <= now).and(p.line.clone())).collect(); for l in l { self.go(&l, "Memory.simulatePressureNotification", json!({ "level": "critical" })); self.go(&l, "HeapProfiler.collectGarbage", json!({})); }
            /* (Not while a page has no window yet, or maybe the wrong one.) */ if self.look.is_some_and(|t| t <= now) && self.pages.values().any(|p| p.hunt.is_some() || p.sure.is_some()) { self.look = Some(now + Duration::from_millis(200)); }
            if self.look.take_if(|t| *t <= now).is_some() && self.catcher.as_ref().is_some_and(|c| c.others()) { self.look = Some(now + Duration::from_millis(300)); }
            let l: Vec<String> = self.pages.iter_mut().filter_map(|(id, p)| p.sure.take_if(|t| *t <= now).map(|_| id.clone())).collect(); for id in l { self.sure(&id); }
            let l: Vec<String> = self.pages.iter().filter(|p| p.1.calm.is_some_and(|t| t <= now)).map(|p| p.0.clone()).collect(); for id in l { self.exact(&id); }
            let l: Vec<String> = self.pages.iter_mut().filter_map(|(id, p)| p.again.take_if(|t| *t <= now).map(|_| id.clone())).collect(); for id in l { self.cast(&id); }
        }
    }
    /// What the browser says of itself in one of its own pages: every page gets the same to hear, as from any window of it.
    fn meet(&mut self, line: String, target: String, ua: String, major: String, left: u32) {
        let code = "navigator.userAgentData ? navigator.userAgentData.getHighEntropyValues(['architecture', 'bitness', 'fullVersionList', 'model', 'platformVersion', 'wow64', 'formFactors']) : null";
        self.ask(&line.clone(), "Runtime.evaluate", json!({ "expression": code, "awaitPromise": true, "returnByValue": true }), move |d, v| {
            let mut m = v["result"]["result"]["value"].clone(); let good = m["brands"].is_array();
            if !good && left > 0 { std::thread::sleep(Duration::from_millis(25)); return d.meet(line, target, ua, major, left - 1); }
            d.go("", "Target.closeTarget", json!({ "targetId": target }));
            if !good { m = json!({ "brands": [{ "brand": "Chromium", "version": major }], "platform": if cfg!(windows) { "Windows" } else { "Linux" }, "platformVersion": "", "architecture": if cfg!(target_arch = "aarch64") { "arm" } else { "x86" }, "model": "", "mobile": false }); }
            for l in ["brands", "fullVersionList"] { for b in m[l].as_array_mut().into_iter().flatten() { if b["brand"] == "HeadlessChrome" { b["brand"] = "Google Chrome".into(); } } }
            d.agent = json!({ "userAgent": ua, "userAgentMetadata": m }); if good { let _ = std::fs::write(d.dir.join("identity.json"), json!({ "version": major.parse::<u64>().ok(), "agent": d.agent }).to_string()); }
            for v in std::mem::take(&mut d.held) { d.order(v); }
        });
    }
    /// All of a page just as it is: once it is still, and now and then while something in it keeps moving. A second line to the page asks for one picture, so that the quick ones go on as they were.
    fn exact(&mut self, id: &str) {
        let Some(p) = self.pages.get_mut(id) else { return }; p.calm = None; let now = Instant::now(); if !p.shown || p.direct || p.line.is_none() || p.asked.is_some_and(|t| now - t < Duration::from_secs(3)) { return; } p.asked = Some(now); p.exact_at = Some(now);
        let id = id.to_owned(); if let Some(l) = p.second.clone() { return self.look(&l); }
        let t = p.frame.clone(); self.ask("", "Target.attachToTarget", json!({ "targetId": t, "flatten": true }), move |d, v| { let l = st(&v["result"], "sessionId").to_owned(); let Some(p) = d.pages.get_mut(&id).filter(|_| !l.is_empty()) else { return }; p.second = Some(l.clone()); d.lines.insert(l.clone(), (id, Kind::Second)); d.go(&l, "Page.enable", json!({})); d.look(&l); });
    }
    fn look(&mut self, l: &str) { self.go(l, "Page.startScreencast", json!({ "format": "png" })); }

    // ── Pages ──
    fn make(&mut self, id: &str, url: &str) {
        let id = id.to_owned(); let url = url.to_owned(); let mut with = json!({ "url": "about:blank", "newWindow": true }); if self.own && cfg!(windows) { (with["left"], with["top"]) = (json!(-32000), json!(-32000)); }
        self.ask("", "Target.createTarget", with, move |d, v| { let t = st(&v["result"], "targetId").to_owned(); if t.is_empty() { return d.say(&id, json!({ "is": "failed", "url": url, "text": st(&v["error"], "message") })); } d.join(&id, &t, Some(url)); });
    }
    fn join(&mut self, id: &str, target: &str, url: Option<String>) {
        if let Some(p) = self.pages.get_mut(id) { p.frame = target.into(); } let (id, target) = (id.to_owned(), target.to_owned());
        self.ask("", "Target.attachToTarget", json!({ "targetId": target, "flatten": true }), move |d, v| {
            let l = st(&v["result"], "sessionId").to_owned(); if l.is_empty() { return; } let Some(p) = d.pages.get_mut(&id) else { return d.go("", "Target.closeTarget", json!({ "targetId": target })) }; p.line = Some(l.clone()); let of = p.of.clone(); let waiting = std::mem::take(&mut p.waiting); d.lines.insert(l.clone(), (id.clone(), Kind::Page));
            if d.own { let now = Instant::now(); if let Some(p) = d.pages.get_mut(&id) { p.hunt = Some((now + Duration::from_secs(8), now)); } }
            if of.is_none() { d.settle(&l); d.go(&l, "Page.setInterceptFileChooserDialog", json!({ "enabled": true })); if !d.own { d.go(&l, "Input.setInterceptDrags", json!({ "enabled": true })); } }
            else { d.go(&l, "Page.enable", json!({})); d.go(&l, "Runtime.enable", json!({})); d.go(&l, "Runtime.addBinding", json!({ "name": "__tvSend" })); d.go(&l, "Page.addScriptToEvaluateOnNewDocument", json!({ "source": LINK })); }
            d.size(&id); d.focus(&id); d.cast(&id);
            if let Some(u) = of.map(|_| "devtools://devtools/bundled/devtools_app.html?ws=page".to_owned()).or(url) {
                // Not before it knows its name: a page that begins before that reads the wrong one.
                if !d.own && d.pages.get(&id).is_some_and(|p| p.of.is_none()) { let (i, a) = (id.clone(), d.agent.clone()); d.ask(&l, "Emulation.setUserAgentOverride", a, move |d, _| if d.pages.contains_key(&i) { d.open(&i, &u) }); }
                // Not before our scripts are in it: loading an address doesn't wait for them.
                else { let i = id.clone(); d.ask(&l, "Runtime.evaluate", json!({ "expression": "0" }), move |d, _| if d.pages.contains_key(&i) { d.open(&i, &u) }); }
            }
            if !d.own { d.say(&id, json!({ "is": "ready" })); } for v in waiting { d.order(v); }
        });
    }
    /// Which of the browser's windows is this page's? The one that is as wide as the browser says.
    fn hunt(&mut self, id: &str) {
        let Some(p) = self.pages.get(id).filter(|p| p.hunt.is_some()) else { return }; let (t, id) = (p.frame.clone(), id.to_owned()); if p.hunt.is_some_and(|h| h.0 <= Instant::now()) { self.say(&id, json!({ "is": "windowless" })); if let Some(p) = self.pages.get_mut(&id) { p.hunt = None; } return; }
        let l = self.catcher.as_ref().map(|c| c.waiting()).unwrap_or_default();
        self.ask("", "Browser.getWindowForTarget", json!({ "targetId": t }), move |d, v| {
            let (n, wide) = (v["result"]["windowId"].as_i64().unwrap_or(-1), v["result"]["bounds"]["width"].as_f64().unwrap_or(-9.0) * d.k as f64);
            // It opened as a tab in the window of another page: it gets one of its own.
            if d.taken.get(&n).is_some_and(|o| *o != id && d.pages.contains_key(o)) { let Some(p) = d.pages.get_mut(&id) else { return }; (p.hunt, p.line) = (None, None); let t = std::mem::take(&mut p.frame); let u = p.url.clone(); d.lines.retain(|_, l| l.0 != id); d.go("", "Target.closeTarget", json!({ "targetId": t })); return d.make(&id, &u); }
            if std::env::var_os("TV_WEB_TRACE").is_some() { eprintln!("[hunt] {id} browser window {n} is {wide} wide, {}; waiting: {l:?}", st(&v["result"]["bounds"], "windowState")); }
            let (w, h) = match d.pages.get(&id) { Some(p) => (p.w, p.h), None => return }; let now = Instant::now();
            // To try out what happens then: `TERMINALVIBE_WEB_WRONG=1` takes a window of another page at first.
            let wrong = std::env::var_os("TERMINALVIBE_WEB_WRONG").is_some() && !d.twice.contains(&id);
            let Some(win) = l.first().filter(|_| wrong && l.len() > 1).map(|w| w.0).or_else(|| l.iter().find(|w| (w.1 as f64 - wide).abs() <= d.k as f64 + 0.5).map(|w| w.0)).or_else(|| {
                // It may go on telling a size it once had. If there is only one, and only one page without, those two belong together.
                let since = d.pages[&id].hunt.map_or(0, |h| 8000u128.saturating_sub(h.0.saturating_duration_since(now).as_millis())); /* On Windows there is an empty window before the one with the page, which may take its time. */ (since > if cfg!(windows) { 5000 } else { 150 } && l.len() == 1 && d.pages.values().filter(|p| p.hunt.is_some()).count() == 1).then(|| l[0].0)
            }) else { if v["result"]["bounds"]["windowState"].as_str().is_some_and(|s| s != "normal") { d.go("", "Browser.setWindowBounds", json!({ "windowId": n, "bounds": { "windowState": "normal" } })); } if let Some(h) = d.pages.get_mut(&id).and_then(|p| p.hunt.as_mut()) { h.1 = now + Duration::from_millis(8); } return };
            d.taken.insert(n, id.clone()); if let Some(c) = &d.catcher { c.claim(win, w, h); } if let Some(p) = d.pages.get_mut(&id) { (p.win, p.hunt) = (Some(win), None); }
            d.look = Some(now + Duration::from_secs(1)); if cfg!(windows) { if let Some(p) = d.pages.get_mut(&id) { p.sure = Some(now + Duration::from_millis(700)); } }
            d.ask("", "Browser.setWindowBounds", json!({ "windowId": n, "bounds": { "windowState": "fullscreen" } }), move |d, _| { let Some((w, h, direct)) = d.pages.get(&id).map(|p| (p.w, p.h, p.direct)) else { return }; if let Some(c) = &d.catcher { c.full(win, w, h); } d.say(&id, json!({ "is": "ready", "win": if direct { json!(win) } else { Value::Null } })); if !direct { d.cast(&id); } });
        });
    }
    /// Is the window that was taken for it the right one? Then the browser says it is as big as we made it. If not, it is looked for once more.
    fn sure(&mut self, id: &str) {
        let Some((t, w)) = self.pages.get(id).filter(|p| p.win.is_some()).map(|p| (p.frame.clone(), p.w)) else { return }; let id = id.to_owned();
        self.ask("", "Browser.getWindowForTarget", json!({ "targetId": t }), move |d, v| {
            let wide = v["result"]["bounds"]["width"].as_f64().unwrap_or(0.0) * d.k as f64; let Some(p) = d.pages.get_mut(&id).filter(|p| p.w == w) else { return }; if wide <= 0.0 { return; } if (wide - w as f64).abs() <= 2.0 * d.k as f64 + 1.0 { p.doubt = 0; return; }
            // On its way to fill the screen it says for a moment that it is as wide as that: only what it keeps saying counts.
            if d.twice.contains(&id) { return; } p.doubt += 1; if p.doubt < 4 { p.sure = Some(Instant::now() + Duration::from_millis(500)); return; } p.doubt = 0; d.twice.push(id.clone()); eprintln!("[web] another window than the page's was taken: the page is {wide} wide, not {w}"); let now = Instant::now(); let old = p.win.take(); p.hunt = Some((now + Duration::from_secs(8), now)); if let Some(c) = &d.catcher { c.again(old); }
        });
    }
    /// Its window shows nothing: out of the full screen and into it again, as if it had just come.
    fn nudge(&mut self, id: &str) {
        let (Some(n), Some(win)) = (self.taken.iter().find(|t| t.1 == id).map(|t| *t.0), self.pages.get(id).and_then(|p| p.win)) else { return }; let id = id.to_owned(); let size = move |d: &Driver, id: &str| if let (Some(c), Some((w, h))) = (&d.catcher, d.pages.get(id).map(|p| (p.w, p.h))) { c.size(win, w - 1, h); c.full(win, w, h); };
        // (On Windows it would come to the front with that, as a program of its own.)
        if cfg!(windows) { return size(self, &id); } let to = move |s: &str| json!({ "windowId": n, "bounds": { "windowState": s } }); self.ask("", "Browser.setWindowBounds", to("normal"), move |d, _| d.ask("", "Browser.setWindowBounds", to("fullscreen"), move |d, _| size(d, &id)));
    }
    /// What every page, and every frame that has a process of its own, is told at first.
    fn settle(&mut self, l: &str) {
        self.go(l, "Page.enable", json!({})); self.go(l, "Runtime.enable", json!({})); self.go(l, "Media.enable", json!({})); self.go(l, "Runtime.addBinding", json!({ "name": "__tv", "executionContextName": "terminalvibe" }));
        self.go(l, "Page.addScriptToEvaluateOnNewDocument", json!({ "source": format!("{}globalThis.__tvOwn = {};{WATCH}", crate::sound::SCRIPT, self.own), "worldName": "terminalvibe", "runImmediately": true })); self.go(l, "Page.addScriptToEvaluateOnNewDocument", json!({ "source": if self.own { OPEN } else { COPY }, "runImmediately": true }));
        self.go(l, "Target.setAutoAttach", json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true, "filter": [{ "type": "iframe" }] })); if !self.own && !self.agent.is_null() { let a = self.agent.clone(); self.go(l, "Emulation.setUserAgentOverride", a); }
    }
    /// The same thing for the page, but a browser with a window would also put a bar of its own over it: there the page is told by a line of ours.
    fn mark(&mut self, l: &str, on: bool) {
        if !self.own { return self.go(l, "Emulation.setAutomationOverride", json!({ "enabled": on })); }
        if !on { if let Some(n) = self.marks.remove(l) { self.go(l, "Page.removeScriptToEvaluateOnNewDocument", json!({ "identifier": n })); } }
        let code = format!("Object.defineProperty(Navigator.prototype, 'webdriver', {{ get: () => {on}, configurable: true, enumerable: true }})"); self.go(l, "Runtime.evaluate", json!({ "expression": code }));
        if on { let me = l.to_owned(); self.ask(l, "Page.addScriptToEvaluateOnNewDocument", json!({ "source": code }), move |d, v| if let Some(n) = v["result"]["identifier"].as_str() { d.marks.insert(me, n.into()); }); }
    }
    /// A new document of a muted page.
    fn hushed(&mut self, id: &str, l: &str, n: i64) { if self.pages.get(id).is_some_and(|p| p.mute) { self.go(l, "Runtime.evaluate", json!({ "expression": "globalThis.__tvHush?.(true)", "contextId": n })); } }
    /// Something plays, or stopped to: whether that can be heard.
    fn heard(&mut self, id: &str) {
        let Some(p) = self.pages.get_mut(id) else { return }; let on = p.sound.loud();
        if std::mem::replace(&mut p.loud, on) != on { self.say(id, json!({ "is": "sound", "on": on })); }
    }
    /// The browser has no way to mute a tab from here: every player in it is, and only those go loud again.
    fn hush(&mut self, id: &str, on: bool) {
        let Some(p) = self.pages.get_mut(id) else { return }; p.mute = on; let held = if on { vec![] } else { std::mem::take(&mut p.hushed) };
        for (l, o) in held { self.go(&l, "Runtime.callFunctionOn", json!({ "objectId": o, "functionDeclaration": "function () { for (const e of this) e.muted = false; }" })); self.go(&l, "Runtime.releaseObjectGroup", json!({ "objectGroup": "tv-mute" })); }
        let l: Vec<String> = self.lines.iter().filter(|l| l.1 .0 == id && l.1 .1 != Kind::Tools).map(|l| l.0.clone()).collect();
        for l in l { for w in self.worlds.get(&l).cloned().unwrap_or_default() { self.go(&l, "Runtime.evaluate", json!({ "expression": format!("globalThis.__tvHush?.({on})"), "contextId": w })); } if on { self.hidden(id, &l); } }
    }
    /// The players a page shows nowhere: only the engine knows of them.
    fn hidden(&mut self, id: &str, l: &str) {
        fn word(v: &Value, k: &str) -> Option<String> { v["result"][k]["objectId"].as_str().map(str::to_owned) } const OF: &str = "tv-mute"; let (id, l) = (id.to_owned(), l.to_owned());
        self.ask(&l.clone(), "Runtime.evaluate", json!({ "expression": "HTMLMediaElement.prototype", "objectGroup": OF }), move |d, v| if let Some(o) = word(&v, "result") {
            d.ask(&l.clone(), "Runtime.queryObjects", json!({ "prototypeObjectId": o, "objectGroup": OF }), move |d, v| if let Some(o) = word(&v, "objects") {
                d.ask(&l.clone(), "Runtime.callFunctionOn", json!({ "objectId": o, "objectGroup": OF, "functionDeclaration": "function () { return this.filter(e => { try { return !e.isConnected && !e.muted && (e.muted = true); } catch {} }); }" }), move |d, v| if let (Some(o), Some(p)) = (word(&v, "result"), d.pages.get_mut(&id)) { p.hushed.push((l, o)); if !p.mute { d.hush(&id, false); } });
            });
        });
    }
    /// Whether an agent steers a page, which the page may know.
    fn steer(&mut self, id: &str, on: bool) { let l: Vec<String> = self.lines.iter().filter(|l| l.1 .0 == id && l.1 .1 != Kind::Tools).map(|l| l.0.clone()).collect(); for l in l { self.mark(&l, on); } }
    fn open(&mut self, id: &str, url: &str) {
        let Some(l) = self.pages.get_mut(id).and_then(|p| { p.url = url.into(); p.line.clone() }) else { return }; let (id, url) = (id.to_owned(), url.to_owned()); let mut with = json!({ "url": url }); if let Some(f) = self.pages.get_mut(&id).and_then(|p| p.from.take()) { with["referrer"] = f.into(); }
        self.ask(&l, "Page.navigate", with, move |d, v| { let t = v["result"]["errorText"].as_str().or(v["error"]["message"].as_str()).unwrap_or("").to_owned(); if !t.is_empty() && !t.contains("ERR_ABORTED") { d.say(&id, json!({ "is": "failed", "url": url, "text": t })); } });
    }
    fn wide(&self, p: &Page) -> (i32, i32) { let n = |v: i32| ((v as f32 / self.k).ceil() as i32).max(1); (n(p.w), n(p.h)) }
    fn size(&mut self, id: &str) { let Some((l, (w, h))) = self.pages.get(id).and_then(|p| Some((p.line.clone()?, self.wide(p)))) else { return }; if self.own { if let (Some(c), Some(p)) = (&self.catcher, self.pages.get(id)) { if let Some(win) = p.win.filter(|_| !p.direct) { c.size(win, p.w, p.h); } } } else { self.go(&l, "Emulation.setVisibleSize", json!({ "width": w, "height": h })); } self.zoomed(id); }
    /// The window may have come to a screen of another scale: the page's zoom makes up for it.
    fn zoomed(&mut self, id: &str) {
        // As a browser zooms: the page is laid out in fewer or more pixels of its own, which are drawn that much bigger or smaller.
        // (With another deviceScaleFactor as well, frames of other sites come out too narrow.)
        let z = self.full(id); let Some(l) = self.pages.get(id).and_then(|p| p.line.clone()) else { return };
        // In a window of its own a page that isn't zoomed is left just as it is.
        if self.own && (z - 1.0).abs() < 0.001 { return self.go(&l, "Emulation.clearDeviceMetricsOverride", json!({})); }
        self.go(&l, "Emulation.setDeviceMetricsOverride", json!({ "width": 0, "height": 0, "deviceScaleFactor": 0, "scale": z, "mobile": false }));
    }
    /// How much bigger the page is drawn than the engine would by itself.
    fn full(&self, id: &str) -> f64 { self.pages.get(id).map_or(1.0, |p| p.zoom.max(0.01) * (p.k / self.k) as f64) }
    fn focus(&mut self, id: &str) { let Some((l, on)) = self.pages.get(id).and_then(|p| Some((p.line.clone()?, p.focus && p.here))) else { return }; self.go(&l, "Emulation.setFocusEmulationEnabled", json!({ "enabled": on })); if on && !self.own { self.go(&l, "Page.bringToFront", json!({})); } }
    fn cast(&mut self, id: &str) {
        let Some((l, on)) = self.pages.get(id).filter(|p| !p.direct).and_then(|p| Some((p.line.clone()?, p.shown))) else { return }; self.go(&l, "Page.stopScreencast", json!({}));
        // While a page is being replaced it can't be done: a little later, then.
        if on { let id = id.to_owned(); self.ask(&l, "Page.startScreencast", json!({ "format": "jpeg", "quality": 92 }), move |d, v| if !v["error"].is_null() { if let Some(p) = d.pages.get_mut(&id) { p.again = Some(Instant::now() + Duration::from_millis(150)); } }); }
    }
    fn state(&mut self, id: &str) {
        let Some(l) = self.pages.get(id).and_then(|p| p.line.clone()) else { return }; let id = id.to_owned();
        self.ask(&l, "Page.getNavigationHistory", json!({}), move |d, v| {
            let v = &v["result"]; let Some(l) = v["entries"].as_array() else { return }; let n = v["currentIndex"].as_i64().unwrap_or(0); let e = |i: i64| l.get(usize::try_from(i).ok()?).filter(|e| !crate::web::is_blank(st(e, "url")))?["id"].as_i64(); let Some(p) = d.pages.get_mut(&id) else { return }; (p.back, p.forward) = (e(n - 1), e(n + 1));
            let s = json!({ "is": "state", "loading": p.loading, "back": p.back.is_some(), "forward": p.forward.is_some(), "zoom": p.zoom.max(0.01).ln() / 1.2f64.ln() }); d.say(&id, s);
        });
    }

    // ── What the window says ──
    fn order(&mut self, v: Value) {
        let (what, id) = (st(&v, "do").to_owned(), st(&v, "page").to_owned()); let n = |k: &str| v[k].as_f64().unwrap_or(0.0);
        match &*what {
            "end" => { self.over = true; return self.go("", "Browser.close", json!({})); }
            "open" => { let zoom = crate::web::host(st(&v, "url")).and_then(|h| self.zooms.get(&h).copied()).unwrap_or(1.0); self.pages.insert(id.clone(), Page { shown: true, zoom, k: n("k") as f32, w: n("w") as i32, h: n("h") as i32, url: st(&v, "url").into(), direct: v["win"].is_u64(), from: v["from"].as_str().map(str::to_owned), ..Default::default() }); return self.make(&id, st(&v, "url")); }
            "tools" => {
                if let Some(x) = v["x"].as_f64() { let of = st(&v, "of").to_owned(); if self.pages.contains_key(&id) { return self.inspect(&of, x, n("y")); } if let Some(p) = self.pages.get_mut(&of) { p.chooser = Some(("spot".into(), json!([x, n("y")]))); } }
                if self.pages.contains_key(&id) || v["apart"] == true { return; }
                self.pages.insert(id.clone(), Page { shown: true, zoom: 1.0, k: n("k") as f32, w: n("w") as i32, h: n("h") as i32, of: Some(st(&v, "of").into()), direct: v["win"].is_u64(), ..Default::default() });
                let (of, me) = (st(&v, "of").to_owned(), id.clone()); let Some(t) = self.pages.get(&of).map(|p| p.frame.clone()) else { return };
                return self.ask("", "Target.attachToTarget", json!({ "targetId": t, "flatten": true }), move |d, v| { let l = st(&v["result"], "sessionId").to_owned(); if l.is_empty() { return; } d.lines.insert(l.clone(), (me.clone(), Kind::Tools)); if let Some(p) = d.pages.get_mut(&of) { p.tools = Some((l, me.clone())); } d.make(&me, ""); });
            }
            _ => {}
        }
        let Some(p) = self.pages.get_mut(&id) else { return };
        match &*what { "size" => { if v["w"].is_number() { (p.w, p.h) = (n("w") as i32, n("h") as i32); } if v["k"].is_number() { p.k = n("k") as f32; } } "show" => { p.shown = v["on"] == true; p.rest = (!p.shown).then(|| Instant::now() + Duration::from_secs(30)); } "focus" => p.focus = v["on"] == true, "zoom" => { p.zoom = 1.2f64.powf(n("level")); if let Some(h) = crate::web::host(&p.url) { self.zooms.insert(h, p.zoom); } } _ => {} }
        let Some(l) = p.line.clone() else { if what == "close" { self.pages.remove(&id); return; } if !matches!(&*what, "size" | "show" | "focus" | "zoom") { p.waiting.push(v); } return };
        if matches!(&*what, "press" | "key" | "type") {
            p.touched = Some(Instant::now());
            // The user is at it again.
            if p.steered.take_if(|t| t.elapsed() > Duration::from_secs(60)).is_some() { self.steer(&id, false); }
        }
        let Some(p) = self.pages.get_mut(&id) else { return };
        // A window that a page writes itself never gets an address, and one may have loaded before we were there.
        if what == "press" && p.popup && !std::mem::replace(&mut p.here, true) { self.focus(&id); } let Some(p) = self.pages.get_mut(&id) else { return };
        let (r, zoom) = (p.k / self.k, p.zoom.max(0.01)); let (x, y) = (n("x") * r as f64, n("y") * r as f64); let m = v["m"].as_i64().unwrap_or(0); let mods = held(m);
        match &*what {
            "size" => self.size(&id), "mute" => self.hush(&id, v["on"] == true), "nudge" => self.nudge(&id), "focus" => self.focus(&id), "zoom" => self.zoomed(&id), "go" => self.open(&id, st(&v, "url")), "show" => { if p.shown && !self.own { self.go(&l, "Page.bringToFront", json!({})); } self.cast(&id); }
            "close" => { p.closing = true; let (t, of, tools) = (p.frame.clone(), p.of.clone(), p.tools.take()); if let Some((_, page)) = tools { self.order(json!({ "do": "close", "page": page })); } if let Some(of) = of { if let Some((l, _)) = self.pages.get_mut(&of).and_then(|p| p.tools.take()) { self.lines.remove(&l); self.go("", "Target.detachFromTarget", json!({ "sessionId": l })); } } self.go("", "Target.closeTarget", json!({ "targetId": t })); }
            "back" | "forward" => if let Some(e) = if what == "back" { p.back } else { p.forward } { self.go(&l, "Page.navigateToHistoryEntry", json!({ "entryId": e })); },
            "said" => if let Some(p) = self.pages.get_mut(&id) { if v["n"] == p.said { if let Some(l) = p.says.take() { self.go(&l, "Page.handleJavaScriptDialog", json!({ "accept": v["ok"], "promptText": st(&v, "text") })); } } },
            "reload" => self.go(&l, "Page.reload", json!({})), "fresh" => self.go(&l, "Page.reload", json!({ "ignoreCache": true })), "stop" => self.go(&l, "Page.stopLoading", json!({})), "unfill" => self.go(&l, "Runtime.evaluate", json!({ "expression": "document.fullscreenElement && document.exitFullscreen()" })),
            "undo" | "redo" | "all" => { let c = if what == "all" { "selectAll" } else { &what }; self.go(&l, "Input.dispatchKeyEvent", json!({ "type": "rawKeyDown", "commands": [c] })); }
            "take" | "copy" | "cut" => { let cut = what == "cut" || v["cut"] == true; let i = id.clone(); self.call(&id, "__tvPicked()", move |d, t| { if t.as_str().is_some_and(|t| !t.is_empty()) { d.say(&i, json!({ "is": "taken", "text": t })); if cut { d.go(&l, "Input.dispatchKeyEvent", json!({ "type": "rawKeyDown", "commands": ["delete"] })); } } }); }
            "type" => self.go(&l, "Input.insertText", json!({ "text": v["text"] })),
            "move" => {
                p.at = (x, y); if v["out"] == true { return self.go(&l, "Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": -1, "y": -1 })); }
                if let Some(d) = p.drag.clone() { return self.go(&l, "Input.dispatchDragEvent", json!({ "type": "dragOver", "x": x, "y": y, "data": d, "modifiers": mods })); }
                let b = buttons(m); self.go(&l, "Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": x, "y": y, "modifiers": mods, "buttons": b, "button": if b & 1 != 0 { "left" } else if b & 2 != 0 { "right" } else if b & 4 != 0 { "middle" } else { "none" } }));
            }
            "press" => {
                p.at = (x, y); let up = v["up"] == true; if !up { p.behind = n("b") == 1.0 || mods & 2 != 0; }
                if let Some(d) = p.drag.take_if(|_| up) { self.go(&l, "Input.dispatchDragEvent", json!({ "type": "drop", "x": x, "y": y, "data": d, "modifiers": mods })); self.say(&id, json!({ "is": "cursor", "cursor": 0 })); }
                self.go(&l, "Input.dispatchMouseEvent", json!({ "type": if up { "mouseReleased" } else { "mousePressed" }, "x": x, "y": y, "modifiers": mods, "buttons": buttons(m), "button": match n("b") as i32 { 1 => "middle", 2 => "right", _ => "left" }, "clickCount": n("n").max(1.0) as i32 }));
            }
            // With Ctrl it would zoom by itself as well as we do. A page can only keep it from that with listeners that slow down all its scrolling: they are there for a moment.
            "wheel" if self.own && mods & 2 != 0 && !p.turned.is_some_and(|t| t > Instant::now()) => { if let Some(l) = &mut p.turns { return l.push(v); } p.turns = Some(vec![v]); let own: Vec<(String, i64)> = self.lines.iter().filter(|x| x.1 .0 == id && matches!(x.1 .1, Kind::Page | Kind::Frame)).flat_map(|x| self.worlds.get(x.0).into_iter().flatten().map(|n| (x.0.clone(), *n))).collect();
                let left = std::sync::Arc::new(AtomicU32::new(own.len() as u32)); for (l, n) in own { let (id, left) = (id.clone(), left.clone()); self.ask(&l, "Runtime.evaluate", json!({ "expression": "__tvTurns()", "contextId": n, "awaitPromise": true }), move |d, _| if left.fetch_sub(1, Relaxed) == 1 { let Some(p) = d.pages.get_mut(&id) else { return }; p.turned = Some(Instant::now() + Duration::from_secs(2)); for v in p.turns.take().unwrap_or_default() { d.order(v); } }); } }
            "wheel" => self.go(&l, "Input.dispatchMouseEvent", json!({ "type": "mouseWheel", "x": x, "y": y, "modifiers": mods, "deltaX": -n("dx") / zoom, "deltaY": -n("dy") / zoom })),
            "key" => {
                if p.drag.is_some() && n("vk") == 27.0 { let d = p.drag.take(); return self.go(&l, "Input.dispatchDragEvent", json!({ "type": "dragCancel", "x": x, "y": y, "data": d })); }
                let up = v["up"] == true; let t = st(&v, "text"); let mut e = json!({ "type": if up { "keyUp" } else if t.is_empty() { "rawKeyDown" } else { "keyDown" }, "modifiers": mods, "windowsVirtualKeyCode": v["vk"], "nativeVirtualKeyCode": v["vk"], "key": v["key"], "code": v["name"], "autoRepeat": m >> 13 & 1 == 1, "isKeypad": m >> 9 & 1 == 1 });
                if !up && !t.is_empty() { e["text"] = t.into(); e["unmodifiedText"] = t.into(); } self.go(&l, "Input.dispatchKeyEvent", e);
            }
            "drop" => { let d = json!({ "items": [], "files": v["files"], "dragOperationsMask": 1 }); for t in ["dragEnter", "dragOver", "drop"] { self.go(&l, "Input.dispatchDragEvent", json!({ "type": t, "x": x, "y": y, "data": d, "modifiers": mods })); } }
            "find" => { p.find += 1; let (n, i) = (p.find, id.clone()); self.call(&id, &format!("__tvFind({}, {}, {})", v["text"].as_str().map_or(json!(""), |t| json!(t)), v["back"] == true, v["next"] == true), move |d, r| if r.is_object() && d.pages.get(&i).is_some_and(|p| p.find == n) { d.say(&i, json!({ "is": "found", "count": r["count"], "at": r["at"] })); }); }
            "picked" => if let Some((l, w)) = p.pick.take() { self.go(&l, "Runtime.evaluate", json!({ "expression": format!("__tvPick({})", v["i"].as_i64().unwrap_or(0)), "contextId": w, "userGesture": true })); },
            "files" => if let Some((l, n)) = p.chooser.take().filter(|_| v["files"].as_array().is_some_and(|f| !f.is_empty())) { self.go(&l, "DOM.setFileInputFiles", json!({ "files": v["files"], "backendNodeId": n })); },
            "image" => { let (i, src) = (id.clone(), st(&v, "src").to_owned()); self.load(&id, st(&v, "src"), move |d, b| {
                let svg = |b: &[u8]| String::from_utf8_lossy(&b[..b.len().min(4096)]).contains("<svg"); if let Some(p) = b.as_ref().filter(|b| !svg(b)).and_then(|b| crate::pics::decode(b)) { if TURN.load(SeqCst) == d.turn { tell(Ev::WebCopy(p)); } return; }
                // What only a browser can draw (SVG, AVIF), or has (blob:).
                let from = b.map_or(src, |b| { let kind = if svg(&b) { "image/svg+xml" } else { "image/avif" }; format!("data:{kind};base64,{}", tv_core::util::b64(&b)) }); let code = format!("__tvDraw({})", json!(from)); let j = i.clone();
                d.call(&i, &code, move |d, t| match t.as_str().and_then(tv_core::util::unb64).and_then(|b| crate::pics::decode(&b)) { Some(p) => if TURN.load(SeqCst) == d.turn { tell(Ev::WebCopy(p)); }, None => d.say(&j, json!({ "is": "noimage" })) });
            }); }
            "cdp" => { let s = &v["send"]; let (n, i) = (s["id"].clone(), id.clone()); let l = s["sessionId"].as_str().unwrap_or(&l).to_owned();
                if n.as_u64().is_some_and(|n| n >= crate::hands::OURS) && p.steered.replace(Instant::now()).is_none() { self.steer(&id, true); } let Some(p) = self.pages.get_mut(&id) else { return };
                // From the first of an agent's commands on, it hears what happens there; and first of the frames there are.
                if n.as_u64().is_some_and(|n| n >= crate::hands::OURS) && !std::mem::replace(&mut p.watched, true) { let f: Vec<(String, String)> = self.lines.iter().filter(|x| x.1 .0 == id && x.1 .1 == Kind::Frame).filter_map(|x| Some((x.0.clone(), self.frames.get(x.0)?.clone()))).collect(); for (l, t) in f { self.say(&id, json!({ "is": "cdp", "got": { "method": "Target.attachedToTarget", "params": { "sessionId": l, "targetInfo": { "type": "iframe", "targetId": t } } } })); } }
                let mut with = s["params"].clone();
                // Agents point at the page's own pixels: a browser's zoom is reckoned with by itself, this one isn't.
                let z = self.full(&id); if matches!(st(s, "method"), "Input.dispatchMouseEvent" | "Input.dispatchDragEvent") && s["sessionId"].is_null() { for k in ["x", "y"] { if let Some(n) = with[k].as_f64() { with[k] = json!(n * z); } } } for k in ["deltaX", "deltaY"] { if let Some(n) = with[k].as_f64() { with[k] = json!(n / z); } }
                // A picture of a part of a page, or of one that is zoomed, makes the engine lay the page out anew for a moment: in a window that is seen, it flashes at another size.
                // So the window's own picture is asked for, and the rest is done here.
                if self.own && st(s, "method") == "Page.captureScreenshot" && s["sessionId"].is_null() && with["captureBeyondViewport"] != true && (with["clip"].is_object() || (z - 1.0).abs() > 0.001) {
                    if n.as_u64().is_none_or(|n| n < crate::hands::OURS) && with["clip"].is_null() { with["fromSurface"] = false.into(); } else {
                        let (k, turn, first, line) = (self.k as f64, self.turn, with.clone(), l.clone());
                        return self.ask(&l, "Page.captureScreenshot", json!({ "format": "png", "optimizeForSpeed": true, "fromSurface": false }), move |d, r| {
                            let Some(c) = r["result"]["data"].as_str().map(str::to_owned) else { return d.ask(&line, "Page.captureScreenshot", first, move |d, mut r| { r["id"] = n; d.say(&i, json!({ "is": "cdp", "got": r })); }) };
                            std::thread::spawn(move || { let got = match part(&c, &first, k, z) { Some(c) => json!({ "id": n, "result": { "data": c } }), None => json!({ "id": n, "error": { "message": "The page's picture couldn't be read" } }) }; if TURN.load(SeqCst) == turn { tell(Ev::Web(json!({ "page": i, "is": "cdp", "got": got }))); } });
                        });
                    }
                }
                self.ask(&l, st(s, "method"), with, move |d, mut r| { r["id"] = n; d.say(&i, json!({ "is": "cdp", "got": r })); }); }
            _ => {}
        }
    }
    fn inspect(&mut self, of: &str, x: f64, y: f64) { let z = self.pages.get(of).map_or(1.0, |p| p.zoom.max(0.01)); let (x, y) = (x / z, y / z); let Some((l, page)) = self.pages.get(of).and_then(|p| p.tools.clone()) else { return }; self.ask(&l, "DOM.getNodeForLocation", json!({ "x": x as i64, "y": y as i64, "includeUserAgentShadowDOM": false }), move |d, v| if let Some(n) = v["result"]["backendNodeId"].as_i64() { d.deliver(&page, &json!({ "method": "Overlay.inspectNodeRequested", "params": { "backendNodeId": n } })); }); }
    fn deliver(&mut self, tools: &str, v: &Value) { if let Some(l) = self.pages.get(tools).and_then(|p| p.line.clone()) { self.go(&l, "Runtime.evaluate", json!({ "expression": format!("__tvGot({})", Value::String(v.to_string())), "silent": true })); } }
    /// A file of the page's, the way the page itself would get it.
    fn load(&mut self, id: &str, url: &str, then: impl FnOnce(&mut Driver, Option<Vec<u8>>) + Send + 'static) {
        if url.starts_with("data:") { let b = crate::pics::bytes(url); return then(self, b); }
        let Some((l, f)) = self.pages.get(id).and_then(|p| Some((p.line.clone()?, p.frame.clone()))) else { return };
        self.ask(&l.clone(), "Network.loadNetworkResource", json!({ "frameId": f, "url": url, "options": { "disableCache": false, "includeCredentials": true } }), move |d, v| { let r = &v["result"]["resource"]; match r["stream"].as_str().filter(|_| r["success"] == true) { Some(s) => { let s = s.to_owned(); d.drain(l, s, vec![], Box::new(then)); } None => then(d, None) } });
    }
    fn drain(&mut self, l: String, s: String, mut b: Vec<u8>, then: Box<dyn FnOnce(&mut Driver, Option<Vec<u8>>) + Send>) {
        self.ask(&l.clone(), "IO.read", json!({ "handle": s }), move |d, v| { let r = &v["result"]; let t = st(r, "data"); if r["base64Encoded"] == true { b.extend(tv_core::util::unb64(t).unwrap_or_default()); } else { b.extend(t.as_bytes()); } if r["eof"] == false && b.len() < 64 << 20 { d.drain(l, s, b, then) } else { d.go(&l, "IO.close", json!({ "handle": s })); then(d, Some(b)) } });
    }

    // ── What the browser says ──
    fn got(&mut self, mut v: Value) {
        if std::env::var_os("TV_WEB_TRACE").is_some() { eprintln!("[cdp] {}", v.to_string().chars().take(260).collect::<String>()); }
        let line = st(&v, "sessionId").to_owned(); let known = self.lines.get(&line).cloned();
        if let Some((page, Kind::Second)) = &known { if v["id"].is_null() {
            let p = &v["params"]; if v["method"] != "Page.screencastFrame" { return; } self.go(&line, "Page.stopScreencast", json!({})); let want = self.pages.get(page).map(|p| self.wide(p)); let Some(g) = self.pages.get_mut(page) else { return }; if g.asked.take().is_none() { return; }
            let of = |k: &str| p["metadata"][k].as_f64().unwrap_or(0.0); if want.is_some_and(|w| (of("deviceWidth") - w.0 as f64).abs() > 1.5 || (of("deviceHeight") - w.1 as f64).abs() > 1.5) { g.calm = Some(Instant::now() + Duration::from_millis(160)); return; }
            let Value::String(data) = &p["data"] else { return }; let _ = self.pics.send(Frame { page: page.clone(), line, ack: None, data: data.clone(), exact: Some(g.calm.is_none()) }); return;
        } }
        // What the developer tools asked for, or want to know.
        if let Some((tools, Kind::Tools)) = &known {
            if let Some(t) = v["id"].as_u64().and_then(|n| if n >= OWN { self.wait.remove(&n) } else { None }) { return t(self, v); }
            if v["method"] == "Target.attachedToTarget" { self.lines.insert(st(&v["params"], "sessionId").into(), (tools.clone(), Kind::Tools)); }
            let of = self.pages.get(tools).and_then(|p| p.of.clone()).unwrap_or_default(); if self.pages.get(&of).and_then(|p| p.tools.as_ref()).is_some_and(|t| t.0 == line) { v.as_object_mut().unwrap().remove("sessionId"); } let t = tools.clone(); return self.deliver(&t, &v);
        }
        if let Some(n) = v["id"].as_u64() { if let Some(t) = self.wait.remove(&n) { t(self, v); } return; }
        if let Some((page, kind)) = known.as_ref().filter(|k| k.1 != Kind::Tools) { let m = st(&v, "method"); if self.pages.get(page).is_some_and(|p| p.watched) && (tv_core::page::wants(m) || matches!(m, "Page.navigatedWithinDocument" | "Page.domContentEventFired" | "Page.loadEventFired" | "Page.frameStoppedLoading")) { let mut g = json!({ "method": m, "params": v["params"] }); if *kind == Kind::Frame { g["sessionId"] = json!(line); } self.say(page, json!({ "is": "cdp", "got": g })); }
            // What the page writes to its console.
            if self.pages.get(page).is_some_and(|p| p.of.is_none()) { let p = &v["params"]; let one = |a: &Value| match &a["value"] { Value::String(t) => t.clone(), Value::Null => a["description"].as_str().or(a["unserializableValue"].as_str()).or(a["subtype"].as_str()).unwrap_or("undefined").to_owned(), v => v.to_string() };
                let c = match m { "Runtime.consoleAPICalled" => Some((match st(p, "type") { "error" | "assert" => "error", "warning" => "warning", "debug" => "debug", _ => "info" }, p["args"].as_array().into_iter().flatten().map(one).collect::<Vec<_>>().join(" "), p["stackTrace"]["callFrames"][0].clone())), "Runtime.exceptionThrown" => { let e = &p["exceptionDetails"]; Some(("error", format!("{} {}", st(e, "text"), e["exception"]["description"].as_str().unwrap_or("")).trim().to_owned(), e.clone())) } _ => None };
                if let Some((level, text, at)) = c { self.say(page, json!({ "is": "console", "level": level, "text": text.chars().take(4000).collect::<String>(), "from": at["url"], "line": at["lineNumber"].as_i64().unwrap_or(0) + 1 })); } } }
        let p = v["params"].take(); let what = st(&v, "method"); let id = known.as_ref().map(|k| k.0.clone()).unwrap_or_default(); let main = known.as_ref().is_some_and(|k| k.1 == Kind::Page); let mine = |d: &Driver, f: &str| main && d.pages.get(&id).is_some_and(|p| p.frame == f);
        match what {
            "Page.screencastFrame" => {
                let Value::String(data) = &p["data"] else { return }; let n = p["sessionId"].as_i64().unwrap_or(0);
                // The browser lays out its (unseen) window anew when it likes, and the page takes that size: it gets its own back, and that picture isn't shown.
                let z = self.full(&id).max(0.01); let of = |v: &Value| v.as_f64().unwrap_or(0.0); let was = (of(&p["metadata"]["deviceWidth"]), of(&p["metadata"]["deviceHeight"])); let want = self.pages.get(&id).map_or((0, 0), |p| self.wide(p));
                if *crate::FRAMES && self.pages.get(&id).is_some_and(|p| p.wrong == 0 && (was.0 as i32 - want.0).abs() > 1) { crate::note(format!("[size] {was:?} for {want:?} zoom {z}")); }
                if want.0 > 1 && ((was.0 - want.0 as f64).abs() > 1.5 || (was.1 - want.1 as f64).abs() > 1.5) && self.pages.get_mut(&id).is_some_and(|p| { p.wrong += 1; p.wrong < 12 }) { self.go(&line, "Page.screencastFrameAck", json!({ "sessionId": n })); return self.size(&id); }
                if let Some(p) = self.pages.get_mut(&id) { p.wrong = 0; } let Some(g) = self.pages.get_mut(&id) else { return };
                use std::hash::{Hash, Hasher}; let mut s = std::hash::DefaultHasher::new(); data.hash(&mut s); let same = g.exact.replace(s.finish()) == Some(s.finish());
                if same { return self.go(&line, "Page.screencastFrameAck", json!({ "sessionId": n })); }
                let now = Instant::now(); g.calm = Some(now + Duration::from_millis(160)); let late = g.exact_at.get_or_insert(now).elapsed() > Duration::from_millis(1500) && !g.touched.is_some_and(|t| now - t < Duration::from_millis(600));
                let _ = self.pics.send(Frame { page: id.clone(), line, ack: Some(n), data: data.clone(), exact: None }); if late { self.exact(&id); if let Some(g) = self.pages.get_mut(&id) { g.calm = Some(now + Duration::from_millis(160)); } }
            }
            "Media.playerEventsAdded" | "Media.playerPropertiesChanged" if known.is_some() => { let Some(g) = self.pages.get_mut(&id) else { return }; let went = g.sound.event(&line, &what, &p) == Some(true); if went && g.mute { self.hidden(&id, &line); } self.heard(&id); }
            "Page.frameNavigated" if p["frame"]["parentId"].is_null() && !main && known.is_some() => { if let Some(g) = self.pages.get_mut(&id) { g.sound.gone(&line); } self.heard(&id); }
            "Page.frameNavigated" if p["frame"]["parentId"].is_null() && main => {
                if let Some(g) = self.pages.get_mut(&id) { g.sound = Default::default(); g.hushed.clear(); } self.heard(&id);
                let f = &p["frame"]; let url = format!("{}{}", st(f, "url"), st(f, "urlFragment")); let Some(g) = self.pages.get_mut(&id) else { return }; (g.pick, g.drag, g.exact) = (None, None, None); let first = !crate::web::is_blank(&url) && !std::mem::replace(&mut g.here, true); let tools = g.of.is_some(); if first { self.focus(&id); } if tools { return; }
                if let Some(u) = f["unreachableUrl"].as_str().map(str::to_owned) { let i = id.clone(); self.ask(&line, "Runtime.evaluate", json!({ "expression": "globalThis.loadTimeDataRaw?.errorCode || ''" }), move |d, v| { let t = st(&v["result"]["result"], "value").to_owned(); d.say(&i, json!({ "is": "failed", "url": u, "text": if t.is_empty() { "ERR_FAILED".into() } else { t } })); }); }
                else { let g = self.pages.get_mut(&id).unwrap(); let (old, now) = (crate::web::host(&g.url), crate::web::host(&url)); g.url = url.clone(); if old != now { let z = now.and_then(|h| self.zooms.get(&h).copied()).unwrap_or(1.0); if g.zoom != z { g.zoom = z; self.zoomed(&id); } } self.say(&id, json!({ "is": "went", "url": url })); } self.state(&id);
            }
            "Page.navigatedWithinDocument" if mine(self, st(&p, "frameId")) => { self.say(&id, json!({ "is": "url", "url": p["url"] })); self.state(&id); }
            "Page.frameStartedLoading" | "Page.frameStoppedLoading" if mine(self, st(&p, "frameId")) => {
                let Some(g) = self.pages.get_mut(&id) else { return }; if g.of.is_some() { return; } g.loading = what.contains("Started"); let s = json!({ "is": "state", "loading": g.loading, "back": g.back.is_some(), "forward": g.forward.is_some(), "zoom": g.zoom.max(0.01).ln() / 1.2f64.ln() }); if g.loading { self.say(&id, s); } else {
                    // (Starting over while a page is being replaced would end the pictures.)
                    g.calm = Some(Instant::now() + Duration::from_millis(160)); self.state(&id);
                }
            }
            "Page.windowOpen" => self.opened = Some((id, st(&p, "url").into(), Instant::now())),
            // No "leave this page?".
            "Page.javascriptDialogOpening" if p["type"] == "beforeunload" => self.go(&line, "Page.handleJavaScriptDialog", json!({ "accept": true })),
            "Page.javascriptDialogOpening" => if let Some(g) = self.pages.get_mut(&id) { g.said += 1; let n = g.said; g.says = Some(line.clone()); self.say(&id, json!({ "is": "dialog", "n": n, "kind": p["type"], "text": p["message"], "value": p["defaultPrompt"], "from": p["url"] })); }
            "Page.javascriptDialogClosed" => if self.pages.get_mut(&id).is_some_and(|g| g.says.take().is_some()) { self.say(&id, json!({ "is": "dialog-gone" })); },
            "Page.fileChooserOpened" => if let Some(g) = self.pages.get_mut(&id) { let node = p["backendNodeId"].clone(); g.chooser = Some((line.clone(), node.clone())); let many = p["mode"] == "selectMultiple";
                // What it takes stands in the element.
                self.ask(&line, "DOM.describeNode", json!({ "backendNodeId": node }), move |d, v| {
                    let l: Vec<&str> = v["result"]["node"]["attributes"].as_array().into_iter().flatten().filter_map(Value::as_str).collect(); let of = |k: &str| l.chunks(2).find(|c| c[0] == k).map(|c| c.get(1).copied().unwrap_or(""));
                    d.say(&id, json!({ "is": "file", "many": many, "folder": of("webkitdirectory").is_some(), "kinds": kinds(of("accept").unwrap_or("")) }));
                });
            },
            "Input.dragIntercepted" => if let Some(g) = self.pages.get_mut(&id) { let (d, (x, y)) = (p["data"].clone(), g.at); g.drag = Some(d.clone()); self.go(&line, "Input.dispatchDragEvent", json!({ "type": "dragEnter", "x": x, "y": y, "data": d })); self.say(&id, json!({ "is": "cursor", "cursor": 42 })); },
            "Runtime.executionContextDestroyed" => if let (Some(l), Some(n)) = (self.worlds.get_mut(&line), p["executionContextId"].as_i64()) { l.retain(|x| *x != n); if let Some(g) = self.pages.get_mut(&id) { g.sound.left(&line, n); } self.heard(&id); }, "Runtime.executionContextsCleared" => { self.worlds.remove(&line); }
            "Runtime.executionContextCreated" if !main && known.is_some() => if p["context"]["name"] == "terminalvibe" { if let Some(n) = p["context"]["id"].as_i64() { self.worlds.entry(line.clone()).or_default().push(n); self.hushed(&id, &line, n); } },
            "Runtime.executionContextCreated" if main => { let c = &p["context"]; if let Some(n) = c["id"].as_i64().filter(|_| c["name"] == "terminalvibe") { self.worlds.entry(line.clone()).or_default().push(n); self.hushed(&id, &line, n); } if c["name"] == "terminalvibe" && mine(self, st(&c["auxData"], "frameId")) { if let Some(g) = self.pages.get_mut(&id) { g.world = c["id"].as_i64(); } } }
            "Runtime.bindingCalled" => self.told(&id, &line, &p, main),
            "Target.attachedToTarget" if known.is_some() => { let l = st(&p, "sessionId").to_owned(); let steered = self.pages.get(&id).is_some_and(|p| p.steered.is_some()); self.lines.insert(l.clone(), (id, Kind::Frame)); self.frames.insert(l.clone(), st(&p["targetInfo"], "targetId").into()); self.settle(&l); if steered { self.mark(&l, true); } }
            "Target.detachedFromTarget" => { let l = st(&p, "sessionId"); if let Some((id, _)) = self.lines.remove(l) { if let Some(g) = self.pages.get_mut(&id) { g.sound.gone(l); } self.heard(&id); } self.worlds.remove(st(&p, "sessionId")); self.frames.remove(st(&p, "sessionId")); }
            "Target.targetCreated" => {
                let t = &p["targetInfo"]; if t["type"] != "page" || self.pages.values().any(|g| g.frame == st(t, "targetId")) { return; } let (from, url) = match (&self.opened, t["openerId"].as_str()) { (o, Some(f)) => { let Some(i) = self.pages.iter().find(|g| g.1.frame == f).map(|g| g.0.clone()) else { return }; let u = o.as_ref().filter(|o| o.0 == i).map_or(st(t, "url").to_owned(), |o| o.1.clone()); (i, u) } (Some(o), None) if o.2.elapsed() < Duration::from_secs(2) && !crate::web::is_blank(st(t, "url")) => (o.0.clone(), o.1.clone()), _ => return };
                self.opened = None; let g = &self.pages[&from]; let n = Page { popup: true, shown: true, direct: self.own, url: url.clone(), from: Some(g.url.clone()), zoom: 1.0, w: g.w, h: g.h, k: g.k, ..Default::default() }; let behind = g.behind; let new = format!("popup-{:x}-{}", crate::chat::now(), self.n); self.pages.insert(new.clone(), n); self.say(&from, json!({ "is": "tab", "new": new, "url": url, "behind": behind, "own": self.own })); let t = st(t, "targetId").to_owned(); self.join(&new, &t, None);
            }
            "Target.targetInfoChanged" => { let t = &p["targetInfo"]; if let Some(i) = self.pages.iter().find(|g| g.1.frame == st(t, "targetId") && g.1.of.is_none()).map(|g| g.0.clone()) { if !st(t, "title").is_empty() && st(t, "url") != "about:blank" { self.say(&i, json!({ "is": "title", "title": t["title"] })); } } }
            "Target.targetDestroyed" => { let t = st(&p, "targetId"); if let Some(i) = self.pages.iter().find(|g| g.1.frame == t).map(|g| g.0.clone()) { self.pages.remove(&i); self.taken.retain(|_, o| *o != i); self.lines.retain(|_, l| l.0 != i || l.1 == Kind::Tools); if !self.over { self.say(&i, json!({ "is": "closed" })); } } }
            "Target.targetCrashed" => { let t = st(&p, "targetId"); if let Some(i) = self.pages.iter().find(|g| g.1.frame == t).map(|g| g.0.clone()) { let g = self.pages.get_mut(&i).unwrap(); if !g.here && g.of.is_none() && !crate::web::is_blank(&g.url) && !std::mem::replace(&mut g.retried, true) { let u = g.url.clone(); return self.open(&i, &u); } self.say(&i, json!({ "is": "gone" })); } }
            "Browser.downloadWillBegin" => { let dir = Some(tv_core::util::home().join("Downloads")).filter(|d| d.is_dir()).unwrap_or(tv_core::util::home()); self.downloads.insert(st(&p, "guid").into(), (st(&p, "suggestedFilename").into(), dir)); }
            "Browser.downloadProgress" if p["state"] != "inProgress" => if let Some((name, dir)) = self.downloads.remove(st(&p, "guid")) {
                let name = name.replace(if cfg!(windows) { &['/', '\\', ':', '*', '?', '"', '<', '>', '|'][..] } else { &['/'] }, "_"); let name = if name.trim_matches('.').is_empty() { "download".into() } else { name };
                if p["state"] != "completed" { return self.say("", json!({ "is": "unsaved", "name": name })); } let (stem, ext) = name.rsplit_once('.').filter(|x| !x.0.is_empty()).map_or((&*name, String::new()), |(a, b)| (a, format!(".{b}")));
                let to = (0..).map(|n| dir.join(if n == 0 { name.clone() } else { format!("{stem} ({n}){ext}") })).find(|p| !p.exists()).unwrap(); let ok = std::fs::rename(dir.join(st(&p, "guid")), &to).is_ok(); self.say("", if ok { json!({ "is": "saved", "path": to }) } else { json!({ "is": "unsaved", "name": name }) });
            },
            _ => {}
        }
    }
    /// What our script saw in a page, or an order of the developer tools' page.
    fn told(&mut self, id: &str, line: &str, p: &Value, main: bool) {
        let t = st(p, "payload");
        if p["name"] == "__tvSend" {
            let Some(of) = self.pages.get(id).and_then(|p| p.of.clone()) else { return }; let Some((l, _)) = self.pages.get(&of).and_then(|p| p.tools.clone()) else { return }; let Ok(mut v) = serde_json::from_str::<Value>(t) else { return };
            if v["sessionId"].is_null() { v["sessionId"] = l.into(); } self.write(&v);
            // The last thing the tools ask for before they are ready to show an element.
            if v["method"] == "Overlay.setShowViewportSizeOnResize" { if let Some((_, s)) = self.pages.get_mut(&of).and_then(|p| p.chooser.take_if(|c| c.0 == "spot")) { self.inspect(&of, s[0].as_f64().unwrap_or(0.0), s[1].as_f64().unwrap_or(0.0)); } }
            return;
        }
        let Ok(mut v) = serde_json::from_str::<Value>(t) else { return }; let r = self.k as f64 / self.pages.get(id).map_or(1.0, |p| p.k.max(0.1)) as f64; let full = self.full(id); let Some(g) = self.pages.get_mut(id) else { return };
        match st(&v, "is") {
            // A link that would open a tab: a page is made for it, and learns where it was followed.
            "follow" => { let n = Page { shown: true, direct: true, url: st(&v, "url").into(), from: Some(g.url.clone()), zoom: crate::web::host(st(&v, "url")).and_then(|h| self.zooms.get(&h).copied()).unwrap_or(1.0), w: g.w, h: g.h, k: g.k, ..Default::default() }; self.n += 1; let new = format!("popup-{:x}-{}", crate::chat::now(), self.n); self.pages.insert(new.clone(), n); self.say(id, json!({ "is": "tab", "new": new, "url": v["url"], "behind": v["behind"], "own": true })); self.make(&new, st(&v, "url")); }
            "cursor" if g.drag.is_none() => { let c = cursor(st(&v, "name")); self.say(id, json!({ "is": "cursor", "cursor": c })); } "tip" | "wheelzoom" | "wheels" | "full" => self.say(id, v),
            "menu" => { v["x"] = json!((g.at.0 * r) as i64); v["y"] = json!((g.at.1 * r) as i64); v["words"] = json!([]); self.say(id, v); }
            "pick" => { let o = if v["inner"] == true { g.at } else { (0.0, 0.0) }; for (k, o) in [("x", o.0), ("y", o.1)] { v[k] = json!(((v[k].as_f64().unwrap_or(0.0) * full + o) * r) as i64); } g.pick = p["executionContextId"].as_i64().map(|c| (line.to_owned(), c)); self.say(id, v); }
            "quiet" => { if let (Some(c), Some(n)) = (p["executionContextId"].as_i64(), v["n"].as_i64()) { g.sound.silent(line, c, n, v["live"].as_i64().unwrap_or(0)); } self.heard(id); }
            // Only what the user did a moment ago may fill the clipboard.
            "copied" if g.touched.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) => self.say(id, json!({ "is": "taken", "text": v["text"] })),
            "icon" if main => { let (u, i) = (st(&v, "url").to_owned(), id.to_owned()); if !u.is_empty() { self.load(id, &u, move |d, b| if let Some(p) = b.and_then(|b| crate::pics::decode(&b)) { let p: Pic = if p.w > 64 || p.h > 64 { p.sized(64, 64, true) } else { p }; d.say(&i, json!({ "is": "icon", "w": p.w, "h": p.h, "px": p.px.iter().map(|b| format!("{b:02x}")).collect::<String>() })); }); } }
            _ => {}
        }
    }
}
/// The endings of the files that an element's `accept` means; none when one of them can't be told.
fn kinds(accept: &str) -> Vec<String> {
    let mut l: Vec<String> = vec![];
    for a in accept.split(',').map(|a| a.trim().to_lowercase()).filter(|a| !a.is_empty()) {
        let e: &[&str] = match &*a {
            "image/*" => &["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "avif", "ico", "tif", "tiff", "heic"], "video/*" => &["mp4", "webm", "mov", "mkv", "avi", "ogv", "m4v"], "audio/*" => &["mp3", "wav", "ogg", "oga", "opus", "flac", "m4a", "aac", "weba"],
            "image/jpeg" => &["jpg", "jpeg"], "image/svg+xml" => &["svg"], "image/tiff" => &["tif", "tiff"], "text/plain" => &["txt"], "text/markdown" => &["md"], "text/html" => &["html", "htm"], "text/javascript" => &["js", "mjs"], "audio/mpeg" => &["mp3"], "video/quicktime" => &["mov"],
            "application/vnd.ms-excel" => &["xls"], "application/msword" => &["doc"], "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => &["xlsx"], "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => &["docx"],
            "image/png" | "image/gif" | "image/webp" | "image/bmp" | "image/avif" | "text/csv" | "text/css" | "application/json" | "application/pdf" | "application/zip" | "application/xml" | "text/xml" | "video/mp4" | "video/webm" | "audio/wav" | "audio/ogg" => { l.push(a.rsplit('/').next().unwrap_or("").into()); continue }
            _ => { match a.strip_prefix('.').filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c))) { Some(e) => { l.push(e.into()); continue } None => return vec![] } }
        };
        l.extend(e.iter().map(|e| e.to_string()));
    }
    l.sort(); l.dedup(); l
}
/// The developer tools count their own messages from one on; ours for the same session begin here.
const OWN: u64 = 1 << 30;
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn flags() { assert_eq!((held(1 << 1), held(1 << 2), held(1 << 3), held(1 << 7)), (8, 2, 1, 4)); assert_eq!((buttons(1 << 4), buttons(1 << 5), buttons(1 << 6)), (1, 4, 2)); assert_eq!((cursor("pointer"), cursor("auto")), (2, 0)); }
    #[test] fn mended() {
        let (w, h) = (40, 20); let old: Vec<u32> = (0..w * h).map(|i| if i % 7 == 0 { 0x202020 } else { 0xf0f0f0 }).collect(); let mut new: Vec<u32> = old.iter().enumerate().map(|(i, p)| if i % 2 == 0 { p + 0x030303 } else { p - 0x030303 }).collect();
        for y in 0..4 { for x in 17..20 { new[y * w + x] = 0xff0000; } } mend(&mut new, &old, w, h);
        assert_eq!(new[0], old[0]); assert_eq!(new[w * h - 1], old[w * h - 1]); assert_eq!(new[17], 0xff0000); assert_ne!(new[10 * w + 20], old[10 * w + 20]); // what changed comes with all of its block
        let mut tint: Vec<u32> = vec![0xf0f0f0; w * h]; mend(&mut tint, &vec![0xf5f5f5; w * h], w, h); assert_eq!(tint[0], 0xf0f0f0); // a hover's faint ground is no error
    }
    #[test] fn accepted() { assert_eq!(kinds(".json, image/jpeg,.PNG"), ["jpeg", "jpg", "json", "png"]); assert!(kinds("").is_empty() && kinds("foo/bar,.txt").is_empty() && kinds(".a b;c").is_empty()); }
}
