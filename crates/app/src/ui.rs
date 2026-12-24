//! http://tv.localhost/<version>/: the UI's own files. Chromium keeps compiled scripts only for pages it got over HTTP
//! and holds in its cache, not for file://, and the UI is a megabyte of script. So they come from here once, over the
//! loopback, and from Chromium's cache from then on; other files have another <version>, and so another address.
//! Whoever else asks here can only get these files, the same ones that everybody has.
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, OnceLock};
use std::time::Duration;

const SITE: &str = "http://tv.localhost/";
static DIR: LazyLock<PathBuf> = LazyLock::new(tv_core::config::ui_dir);
static VERSION: LazyLock<String> = LazyLock::new(|| {
    use std::hash::{Hash, Hasher};
    fn walk(d: &Path, out: &mut Vec<(PathBuf, u64, Option<std::time::SystemTime>)>) {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() { walk(&e.path(), out) } else { out.push((e.path(), m.len(), m.modified().ok())) }
        }
    }
    let mut l = vec![];
    walk(&DIR, &mut l);
    l.sort();
    #[allow(deprecated)] let mut h = std::hash::SipHasher::new(); // the same from one start to the next
    (env!("CARGO_PKG_VERSION"), l).hash(&mut h);
    format!("{:016x}", h.finish())
});
static PORT: OnceLock<u16> = OnceLock::new();

pub fn url() -> String { format!("{SITE}{}/index.html", *VERSION) }
/// The UI's page, whatever the version: a page's own process can't look at the disk.
pub fn is_ui(url: &str) -> bool { url.split(['?', '#']).next().and_then(|u| u.strip_prefix(SITE)).and_then(|u| u.split_once('/')).is_some_and(|(_, f)| f == "index.html") }
pub fn is_ours(origin: &str) -> bool { origin.trim_end_matches('/') == SITE.trim_end_matches('/') }
/// Before Chromium starts. What it is told with --host-resolver-rules.
pub fn serve() {
    let l = TcpListener::bind(("127.0.0.1", 0)).expect("no loopback port for the UI");
    let _ = PORT.set(l.local_addr().unwrap().port());
    std::thread::Builder::new().name("ui".into()).stack_size(256 << 10).spawn(move || for c in l.incoming().flatten() {
        let _ = std::thread::Builder::new().name("ui-file".into()).stack_size(256 << 10).spawn(move || { let _ = answer(c); });
    }).unwrap();
}
pub fn rule() -> String { format!("MAP tv.localhost:80 127.0.0.1:{}", PORT.get().copied().unwrap_or(0)) }

fn answer(c: TcpStream) -> std::io::Result<()> {
    c.set_read_timeout(Some(Duration::from_secs(10)))?;
    c.set_write_timeout(Some(Duration::from_secs(10)))?;
    let (mut r, mut line, mut host) = (BufReader::new((&c).take(16 << 10)), String::new(), false);
    r.read_line(&mut line)?;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 || h.trim().is_empty() { break; }
        if h.to_ascii_lowercase().trim() == "host: tv.localhost" { host = true; }
    }
    let f = line.strip_prefix("GET ").and_then(|l| l.split(' ').next()).filter(|_| host).and_then(file);
    let mut w = &c;
    match f {
        Some((b, k)) => { write!(w, "HTTP/1.1 200 OK\r\nContent-Type: {k}\r\nContent-Length: {}\r\nCache-Control: max-age=31536000, immutable\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n", b.len())?; w.write_all(&b) }
        None => write!(w, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"),
    }
}
/// The file at a path, when it is of this version and lies in the UI's folder.
fn file(path: &str) -> Option<(Vec<u8>, &'static str)> {
    let p = path.split('?').next()?.strip_prefix('/')?.strip_prefix(VERSION.as_str())?.strip_prefix('/')?;
    let p = tv_core::util::real(DIR.join(p)).ok().filter(|p| p.starts_with(&*DIR))?;
    let kind = match p.extension()?.to_str()? {
        "html" => "text/html; charset=utf-8", "js" => "text/javascript; charset=utf-8", "css" => "text/css; charset=utf-8", "json" => "application/json", "svg" => "image/svg+xml", "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg", "webp" => "image/webp", "ico" => "image/x-icon", "woff2" => "font/woff2", "woff" => "font/woff", "ttf" => "font/ttf", "wasm" => "application/wasm", "wav" => "audio/wav", "txt" => "text/plain", _ => "application/octet-stream",
    };
    Some((std::fs::read(&p).ok()?, kind))
}
