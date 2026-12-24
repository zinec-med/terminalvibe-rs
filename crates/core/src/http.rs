//! A small HTTP/1.1 server for this machine's own clients: one thread per connection.
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::time::Duration;

pub struct Request { pub method: String, pub target: String, pub headers: HashMap<String, String>, pub body: Vec<u8> }
impl Request {
    pub fn header(&self, k: &str) -> &str { self.headers.get(k).map_or("", String::as_str) }
    pub fn path(&self) -> &str { self.target.split('?').next().unwrap() }
    pub fn query(&self, k: &str) -> Option<String> { url::form_urlencoded::parse(self.target.split_once('?')?.1.as_bytes()).find(|q| q.0 == k).map(|q| q.1.into_owned()) }
}
pub struct Reply { pub status: u16, pub headers: Vec<(&'static str, String)>, pub body: Vec<u8> }
impl Reply {
    pub fn new(status: u16, kind: &str, body: impl Into<Vec<u8>>) -> Reply { Reply { status, headers: vec![("Content-Type", kind.into())], body: body.into() } }
    pub fn json(status: u16, v: &serde_json::Value) -> Reply { Reply::new(status, "application/json", v.to_string()) }
    pub fn with(mut self, k: &'static str, v: impl Into<String>) -> Reply { self.headers.push((k, v.into())); self }
}
fn reason(s: u16) -> &'static str { match s { 200 => "OK", 204 => "No Content", 206 => "Partial Content", 301 | 302 => "Found", 304 => "Not Modified", 400 => "Bad Request", 401 => "Unauthorized", 403 => "Forbidden", 404 => "Not Found", 413 => "Payload Too Large", 502 => "Bad Gateway", _ => "Status" } }

pub enum Read1 { Got(Request), End, TooLarge }
/// The next request of a connection. Its head may take 64 KiB, its body `max`.
pub fn read(r: &mut BufReader<TcpStream>, max: usize) -> Read1 {
    let mut line = |max: u64| -> Option<String> { let mut s = vec![]; r.by_ref().take(max).read_until(b'\n', &mut s).ok()?; s.ends_with(b"\n").then(|| String::from_utf8_lossy(&s).trim_end().to_owned()) };
    let Some(first) = line(16 << 10) else { return Read1::End };
    let mut p = first.split(' ');
    let (Some(method), Some(target)) = (p.next(), p.next()) else { return Read1::End };
    let mut headers = HashMap::new();
    let mut size = 0;
    loop {
        let Some(l) = line(16 << 10) else { return Read1::End };
        if l.is_empty() { break; }
        size += l.len();
        if size > 64 << 10 { return Read1::TooLarge; }
        if let Some((k, v)) = l.split_once(':') { headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned()); }
    }
    let mut body = vec![];
    if headers.get("transfer-encoding").is_some_and(|t| t.eq_ignore_ascii_case("chunked")) {
        loop {
            let mut s = String::new();
            if r.by_ref().take(64).read_line(&mut s).is_err() { return Read1::End; }
            let Ok(n) = usize::from_str_radix(s.trim().split(';').next().unwrap(), 16) else { return Read1::End };
            if body.len() + n > max { return Read1::TooLarge; }
            let at = body.len();
            body.resize(at + n + 2, 0);
            if r.read_exact(&mut body[at..]).is_err() { return Read1::End; }
            body.truncate(at + n);
            if n == 0 { break; }
        }
    } else if let Some(n) = headers.get("content-length") {
        let Ok(n) = n.parse::<usize>() else { return Read1::End };
        if n > max { return Read1::TooLarge; }
        body.resize(n, 0);
        if r.read_exact(&mut body).is_err() { return Read1::End; }
    }
    Read1::Got(Request { method: method.into(), target: target.into(), headers, body })
}
pub fn write(s: &mut TcpStream, r: &Reply, head: bool, keep: bool) -> std::io::Result<()> {
    let mut o = format!("HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: {}\r\n", r.status, reason(r.status), r.body.len(), if keep { "keep-alive" } else { "close" }).into_bytes();
    for (k, v) in &r.headers { o.extend(format!("{k}: {}\r\n", v.replace(['\r', '\n'], " ")).as_bytes()); }
    o.extend(b"\r\n");
    if !head { o.extend(&r.body); }
    s.write_all(&o)
}
/// Answer every request of every connection with `f`. `f` may take the connection over (a WebSocket) by returning None.
pub fn serve(l: TcpListener, max: usize, f: impl Fn(Request, &mut BufReader<TcpStream>) -> Option<Reply> + Send + Sync + 'static) {
    let f = std::sync::Arc::new(f);
    std::thread::spawn(move || for s in l.incoming() {
        let Ok(s) = s else { std::thread::sleep(Duration::from_millis(20)); continue };
        let f = f.clone();
        std::thread::spawn(move || {
            let _ = s.set_nodelay(true);
            let _ = s.set_read_timeout(Some(Duration::from_secs(60)));
            let Ok(mut out) = s.try_clone() else { return };
            let mut r = BufReader::new(s);
            loop {
                let q = match read(&mut r, max) { Read1::Got(q) => q, Read1::End => break, Read1::TooLarge => { let _ = write(&mut out, &Reply::json(413, &serde_json::json!({ "error": "Request too large" })), false, false); break } };
                let (keep, head) = (!q.header("connection").eq_ignore_ascii_case("close"), q.method == "HEAD");
                let Some(a) = f(q, &mut r) else { return };
                if write(&mut out, &a, head, keep).is_err() || !keep { break; }
            }
            let _ = out.shutdown(Shutdown::Both);
        });
    });
}
