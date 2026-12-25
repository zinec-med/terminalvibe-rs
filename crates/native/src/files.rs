//! Choosing a file with the system's own dialog, on a thread as it stays open as long as the user likes.
use crate::ask::File;
use crate::{tell, Ev};
use std::path::PathBuf;

pub fn choose(what: File) { if crate::glass::wish(&what) { return; } std::thread::spawn(move || { let r = match what { File::Theme => ask("Choose a theme", &["json"], false), File::Font => ask("Choose a font", &["ttf", "otf", "woff", "woff2"], true), File::Folder => folder("Choose the default folder"), File::Project | File::Move(_) => folder("Choose the project folder"), File::ChatDir(_) => folder("Choose the folder to work in"), File::Attach(_) => ask("Attach files", &[], true), File::Page(_, ref w) if w.folder => folder("Choose a folder"), File::Page(_, ref w) => ask(if w.many { "Choose files" } else { "Choose a file" }, &w.kinds.iter().map(|k| &**k).collect::<Vec<_>>(), w.many), _ => ask("Choose a picture", &["png", "jpg", "jpeg", "gif", "webp", "bmp"], false) }; tell(Ev::File(what, r)); }); }
/// macOS: its own dialogs, asked for with AppleScript.
#[cfg(target_os = "macos")]
fn script(s: &str) -> Result<Vec<PathBuf>, ()> {
    let o = std::process::Command::new("/usr/bin/osascript").args(["-e", "on run", "-e", s, "-e", "if class of r is not list then set r to {r}", "-e", "set o to \"\"", "-e", "repeat with f in r", "-e", "set o to o & POSIX path of f & linefeed", "-e", "end repeat", "-e", "return o", "-e", "end run"]).stdin(std::process::Stdio::null()).output().map_err(|_| ())?;
    if o.status.success() { return Ok(String::from_utf8_lossy(&o.stdout).lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect()); }
    if String::from_utf8_lossy(&o.stderr).contains("-128") { Ok(vec![]) } else { Err(()) } // -128: the user closed it
}
#[cfg(target_os = "macos")]
fn ask(title: &str, kinds: &[&str], many: bool) -> Result<Vec<PathBuf>, ()> { let t = if kinds.is_empty() { String::new() } else { format!(" of type {{{}}}", kinds.iter().map(|k| format!("\"{k}\"")).collect::<Vec<_>>().join(", ")) }; script(&format!("set r to choose file with prompt \"{title}\"{t}{}", if many { " with multiple selections allowed" } else { "" })) }
#[cfg(target_os = "macos")]
fn folder(title: &str) -> Result<Vec<PathBuf>, ()> { script(&format!("set r to choose folder with prompt \"{title}\"")) }
/// The files; none when the user chose none. An error: there is no dialog to show.
#[cfg(target_os = "linux")]
fn ask(title: &str, kinds: &[&str], many: bool) -> Result<Vec<PathBuf>, ()> {
    let all = kinds.iter().flat_map(|k| [format!("*.{k}"), format!("*.{}", k.to_uppercase())]).collect::<Vec<_>>().join(" "); let (own, kde) = (format!("--file-filter={all}"), if all.is_empty() { "*".into() } else { format!("{all}\n*") });
    let mut z = vec!["--file-selection", "--title", title]; if many { z.extend(["--multiple", "--separator=\n"]); } if !all.is_empty() { z.extend([&own, "--file-filter=All files | *"]); }
    let mut k = vec!["--title", title, "--getopenfilename", ".", &kde]; if many { k.extend(["--multiple", "--separate-output"]); } shown(&z, &k)
}
#[cfg(target_os = "linux")]
fn folder(title: &str) -> Result<Vec<PathBuf>, ()> { shown(&["--file-selection", "--directory", "--title", title], &["--title", title, "--getexistingdirectory", "."]) }
#[cfg(target_os = "linux")]
fn shown(zenity: &[&str], kdialog: &[&str]) -> Result<Vec<PathBuf>, ()> {
    let env = tv_core::util::env();
    let run = |name: &str, args: &[&str]| -> Option<Vec<PathBuf>> {
        let o = std::process::Command::new(tv_core::util::which(name, &env)?).args(args).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok()?;
        if !matches!(o.status.code(), Some(0 | 1)) { return None; } // it couldn't be shown
        Some(if o.status.success() { String::from_utf8_lossy(&o.stdout).lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect() } else { vec![] })
    };
    let kde = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.contains("KDE"));
    let (z, k) = (|| run("zenity", zenity), || run("kdialog", kdialog));
    if kde { k().or_else(z) } else { z().or_else(k) }.ok_or(())
}
#[cfg(windows)]
fn ask(title: &str, kinds: &[&str], many: bool) -> Result<Vec<PathBuf>, ()> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let all = kinds.iter().map(|k| format!("*.{k}")).collect::<Vec<_>>().join(";");
    let (filter, title) = (wide(&if all.is_empty() { "*.*\0*.*\0".into() } else { format!("{all}\0{all}\0*.*\0*.*\0") }), wide(title));
    let mut buf = vec![0u16; if many { 65536 } else { 4096 }];
    let ok = unsafe {
        let mut o: OPENFILENAMEW = std::mem::zeroed();
        o.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        (o.lpstrFilter, o.lpstrTitle, o.lpstrFile, o.nMaxFile) = (filter.as_ptr(), title.as_ptr(), buf.as_mut_ptr(), buf.len() as u32);
        o.Flags = OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER | OFN_HIDEREADONLY | if many { OFN_ALLOWMULTISELECT } else { 0 };
        GetOpenFileNameW(&mut o)
    };
    if ok == 0 { return if unsafe { CommDlgExtendedError() } == 0 { Ok(vec![]) } else { Err(()) }; }
    // Several: their folder first, then each name.
    let l: Vec<PathBuf> = buf.split(|c| *c == 0).take_while(|p| !p.is_empty()).map(|p| std::ffi::OsString::from_wide(p).into()).collect();
    Ok(if l.len() > 1 { l[1..].iter().map(|n| l[0].join(n)).collect() } else { l })
}
#[cfg(windows)]
fn folder(title: &str) -> Result<Vec<PathBuf>, ()> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::{System::Com::*, UI::Shell::*};
    let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
    let mut buf = vec![0u16; 4096];
    let ok = unsafe {
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let mut b: BROWSEINFOW = std::mem::zeroed();
        (b.lpszTitle, b.ulFlags) = (title.as_ptr(), BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX);
        let id = SHBrowseForFolderW(&b); if id.is_null() { return Ok(vec![]); }
        let ok = SHGetPathFromIDListEx(id, buf.as_mut_ptr(), buf.len() as u32, 0); CoTaskMemFree(id as _); ok
    };
    if ok == 0 { return Ok(vec![]); }
    let n = buf.iter().position(|c| *c == 0).unwrap_or(0);
    Ok(vec![std::ffi::OsString::from_wide(&buf[..n]).into()])
}
