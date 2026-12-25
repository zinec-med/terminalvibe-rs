//! A browser only for the pages in this program: Chrome for Testing, the Chromium that Google builds for other programs to use. It is fetched when the
//! user asks for it, into this program's own folder. It never updates by itself, so that is offered here.
use crate::{stt, util::*};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

type Res<T> = Result<T, String>;
/// Ends the download that is under way.
pub static STOP: AtomicBool = AtomicBool::new(false);
/// What the newest one is: Google's list, and the place it is made in.
const LISTS: [&str; 2] = ["https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions-with-downloads.json", "https://raw.githubusercontent.com/GoogleChromeLabs/chrome-for-testing/main/data/last-known-good-versions-with-downloads.json"];
const FROM: &str = "https://storage.googleapis.com/chrome-for-testing-public/";
/// Google's name for this kind of computer. None: it has nothing for it.
pub fn platform() -> Option<&'static str> {
    Some(match (std::env::consts::OS, std::env::consts::ARCH) { ("windows", "x86_64" | "aarch64") => "win64", ("linux", "x86_64") => "linux64", ("linux", "aarch64") => "linux-arm64", ("macos", "aarch64") => "mac-arm64", ("macos", "x86_64") => "mac-x64", _ => return None })
}
pub fn dir() -> PathBuf { config_dir().join("chromium") }
fn version_ok(v: &str) -> bool { v.split('.').count() == 4 && v.len() < 30 && v.split('.').all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) }
/// The program in the folder of a version.
fn program(d: &Path) -> PathBuf { d.join(if cfg!(windows) { "chrome.exe" } else if cfg!(target_os = "macos") { "Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing" } else { "chrome" }) }
/// The version that is here.
pub fn version() -> Option<String> { version_at(&dir()) }
fn version_at(d: &Path) -> Option<String> { std::fs::read_to_string(d.join("current")).ok().map(|t| t.trim().to_owned()).filter(|v| version_ok(v) && program(&d.join(v)).is_file()) }
pub fn exe() -> Option<PathBuf> { let d = dir(); version_at(&d).map(|v| program(&d.join(v))) }
/// Whether a program is this one, in any version.
pub fn is_own(exe: &Path) -> bool { exe.starts_with(dir()) }
pub struct Latest { pub version: String, pub url: String }
fn pick(v: &Value, platform: &str) -> Option<Latest> {
    let v = &v["channels"]["Stable"]; let version = v["version"].as_str().filter(|v| version_ok(v))?.to_owned();
    // Only from Google's own place for them, whatever the list says.
    let url = v["downloads"]["chrome"].as_array()?.iter().find(|d| d["platform"] == platform)?["url"].as_str().filter(|u| u.starts_with(&format!("{FROM}{version}/{platform}/")) && u.ends_with(".zip"))?.to_owned(); Some(Latest { version, url })
}
pub fn latest() -> Res<Latest> {
    let p = platform().ok_or("There is no Chromium to download for this kind of computer.")?;
    LISTS.iter().find_map(|l| pick(&crate::net::get_json(l, &[], 15)?, p)).ok_or_else(|| "Google's list of versions can't be reached. Is this computer online?".into())
}
/// Fetch the newest one, and have it be the one from now on. `tell`: how much of how much is here; the same twice: it is being unpacked.
pub fn download(tell: &(dyn Fn(u64, u64) + Sync)) -> Res<PathBuf> { let l = latest()?; if STOP.load(SeqCst) { return Err(stt::STOPPED.into()); } install(&dir(), &l, tell) }
fn install(d: &Path, l: &Latest, tell: &(dyn Fn(u64, u64) + Sync)) -> Res<PathBuf> {
    let io = |e: std::io::Error| match e.kind() { std::io::ErrorKind::StorageFull => "The disk is full.".to_owned(), _ => e.to_string() }; let to = d.join(&l.version);
    if !program(&to).is_file() {
        std::fs::create_dir_all(d).map_err(io)?; let zip = d.join(format!("{}.zip.part", l.version)); let all = std::sync::atomic::AtomicU64::new(0);
        stt::fetch_until(&STOP, &l.url, &zip, true, &|p| { let n = all.load(SeqCst); p.metadata().is_ok_and(|m| m.len() > 0 && (n == 0 || m.len() == n)) }, &|got, of| { all.store(of, SeqCst); tell(got, of); }).map_err(|e| {
            if STOP.load(SeqCst) { let _ = std::fs::remove_file(&zip); let _ = std::fs::remove_file(d.join(format!("{}.zip.part.have", l.version))); return stt::STOPPED.to_owned(); }
            if e.contains("os error 28") || e.contains("os error 112") { "The disk is full.".into() } else { format!("{}. What came is kept: try again to go on from there.", e.trim_end_matches('.')) } })?;
        let n = all.load(SeqCst); tell(n, n); let r = open(&zip, &to); let _ = std::fs::remove_file(&zip); r?;
    }
    std::fs::write(d.join("current"), &l.version).map_err(io)?; sweep(d); Ok(program(&to))
}
fn open(zip: &Path, to: &Path) -> Res<()> {
    // Its programs on a Mac are signed as folders with links in them, which the system's own tool brings back as they were.
    if cfg!(target_os = "macos") {
        let tmp = to.with_extension("new"); let _ = std::fs::remove_dir_all(&tmp); let ok = std::process::Command::new("/usr/bin/ditto").arg("-xk").arg(zip).arg(&tmp).status().is_ok_and(|s| s.success());
        let at = std::fs::read_dir(&tmp).into_iter().flatten().flatten().map(|f| f.path()).find(|p| program(p).is_file()); let r = at.filter(|_| ok).and_then(|p| std::fs::rename(p, to).ok()); let _ = std::fs::remove_dir_all(&tmp); return r.ok_or_else(|| "Could not unpack it. Is the disk full?".into());
    }
    let b = std::fs::read(zip).map_err(|e| e.to_string())?; stt::unpack(&b, to, |n| n.split_once('/').map(|n| n.1.to_owned()))?; drop(b);
    #[cfg(unix)] runs(to);
    // Its sandbox may look into this folder only once that was allowed: its own setup does it.
    #[cfg(windows)] { let s = to.join("setup.exe"); if s.is_file() { let mut a = std::ffi::OsString::from("--configure-browser-in-directory="); a.push(to); let _ = crate::sys::command(&s).arg(a).current_dir(to).status(); } }
    if program(to).is_file() { Ok(()) } else { let _ = std::fs::remove_dir_all(to); Err("There was no browser in what came.".into()) }
}
/// Our way to unpack doesn't keep what may be run: programs and scripts may.
#[cfg(unix)] fn runs(d: &Path) {
    use std::{io::Read, os::unix::fs::PermissionsExt};
    for f in std::fs::read_dir(d).into_iter().flatten().flatten() { let p = f.path(); if p.is_dir() { runs(&p); continue; } let mut b = [0u8; 4]; if std::fs::File::open(&p).and_then(|mut f| f.read_exact(&mut b)).is_ok() && (b == *b"\x7fELF" || b.starts_with(b"#!")) { let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)); } }
}
/// Versions from before. (One that still runs stays until the next time.)
fn sweep(d: &Path) {
    let Some(now) = version_at(d) else { return }; for f in std::fs::read_dir(d).into_iter().flatten().flatten() { let n = f.file_name(); let Some(n) = n.to_str() else { continue }; if n != "current" && !n.starts_with(&now) { if f.path().is_dir() { let _ = std::fs::remove_dir_all(f.path()); } else { let _ = std::fs::remove_file(f.path()); } } }
}
/// Not to be started any more: its files go next.
pub fn retire() { let _ = std::fs::remove_file(dir().join("current")); }
pub fn remove() -> Res<()> { let d = dir(); let _ = std::fs::remove_file(d.join("current")); std::fs::remove_dir_all(&d).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e.to_string()) }) }

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test] fn only_from_google() {
        let l = |v: &str, u: &str| json!({ "channels": { "Stable": { "version": v, "downloads": { "chrome": [{ "platform": "win64", "url": u }] } } } }); let good = format!("{FROM}159.0.8154.112/win64/chrome-win64.zip");
        assert_eq!(pick(&l("159.0.8154.112", &good), "win64").unwrap().version, "159.0.8154.112"); assert!(pick(&l("159.0.8154.112", &good), "linux64").is_none());
        for (v, u) in [("159.0.8154.112", "https://example.com/chrome-win64.zip"), ("158.0.1.2", good.as_str()), ("../../x", good.as_str()), ("1.2.3", good.as_str())] { assert!(pick(&l(v, u), "win64").is_none(), "{v} {u}"); }
    }
    #[test] fn old_ones_go() {
        let d = std::env::temp_dir().join(format!("tv-engine-{}", random36(8))); for v in ["1.0.0.1", "2.0.0.1"] { let p = program(&d.join(v)); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, "x").unwrap(); }
        assert_eq!(version_at(&d), None); std::fs::write(d.join("current"), "2.0.0.1\n").unwrap(); std::fs::write(d.join("1.0.0.1.zip.part"), "x").unwrap(); sweep(&d);
        assert_eq!(version_at(&d).as_deref(), Some("2.0.0.1")); assert!(!d.join("1.0.0.1").exists() && !d.join("1.0.0.1.zip.part").exists() && d.join("2.0.0.1").exists()); std::fs::remove_dir_all(d).unwrap();
    }
}
