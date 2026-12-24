//! Outgoing HTTP: page icons and previews, image search, the GitHub API.
use crate::util::*;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use url::Url;

pub fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
        ureq::Agent::config_builder().tls_config(tls).http_status_as_error(false).user_agent(concat!("TerminalVibe/", env!("CARGO_PKG_VERSION"))).build().new_agent()
    })
}
pub struct Page { pub status: u16, pub kind: String, pub url: String, pub body: Vec<u8> }
pub fn get(url: &str, headers: &[(&str, &str)], secs: u64, max: u64) -> Option<Page> {
    use ureq::ResponseExt;
    let mut r = agent().get(url).config().timeout_global(Some(Duration::from_secs(secs))).build();
    for (k, v) in headers { r = r.header(*k, *v); }
    let mut r = r.call().ok()?;
    let kind = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").split(';').next().unwrap_or("").trim().to_lowercase();
    let mut body = vec![];
    std::io::Read::read_to_end(&mut std::io::Read::take(r.body_mut().as_reader(), max), &mut body).ok()?;
    Some(Page { status: r.status().as_u16(), kind, url: r.get_uri().to_string(), body })
}
pub fn get_json(url: &str, headers: &[(&str, &str)], secs: u64) -> Option<Value> { get(url, headers, secs, 32 << 20).filter(|p| p.status < 300).and_then(|p| serde_json::from_slice(&p.body).ok()) }

fn re(s: &str) -> regex::Regex { regex::Regex::new(s).unwrap() }
fn tags<'a>(html: &'a str, name: &str) -> Vec<&'a str> { re(&format!(r"(?i)<{name}\b[^>]*>")).find_iter(html).map(|m| m.as_str()).collect() }
fn attr(tag: &str, name: &str) -> Option<String> { re(&format!(r#"(?i)\b{name}\s*=\s*["']([^"']+)["']"#)).captures(tag).map(|c| c[1].replace("&amp;", "&")) }

/// Answers kept for the last 64 questions; one thread asks, others with the same question wait.
fn memo(cache: &Mutex<Vec<(String, Value)>>, key: &str, f: impl FnOnce() -> Value) -> Value {
    if let Some((_, v)) = cache.lock().unwrap().iter().find(|(k, _)| k == key) { return v.clone(); }
    let v = f();
    let mut c = cache.lock().unwrap();
    if c.len() >= 64 { c.remove(0); }
    c.push((key.into(), v.clone()));
    v
}
/// A web page's preview picture (what link previews show), as an https URL.
pub fn preview_image(href: &str) -> Value { static C: Mutex<Vec<(String, Value)>> = Mutex::new(vec![]); memo(&C, href, || page_preview(href).into()) }
fn public(u: &Url) -> bool {
    use url::Host::*;
    // Never probe the user's own machine or network for a link an agent supplied.
    u.scheme() == "https" && match u.host() { Some(Domain(d)) => !d.eq_ignore_ascii_case("localhost") && !d.ends_with(".localhost"), Some(Ipv4(a)) => !(a.is_private() || a.is_loopback() || a.is_link_local() || a.octets()[0] == 0), _ => false }
}
fn page_preview(href: &str) -> Option<String> {
    let u = Url::parse(href).ok().filter(public)?;
    let p = get(u.as_str(), &[], 6, 400 * 1024).filter(|p| p.status < 300 && p.kind.contains("html"))?;
    find_preview(&String::from_utf8_lossy(&p.body), &Url::parse(&p.url).ok()?)
}
fn find_preview(html: &str, base: &Url) -> Option<String> {
    let m: HashMap<String, String> = tags(html, "meta").into_iter().rev().filter_map(|t| Some((attr(t, "property").or_else(|| attr(t, "name"))?.to_lowercase(), attr(t, "content")?))).collect();
    ["og:image:secure_url", "og:image", "og:image:url", "twitter:image", "twitter:image:src"].iter().filter_map(|k| base.join(m.get(*k)?).ok()).find(|u| u.scheme() == "https").map(Into::into)
}
/// A picture for a query, from keyless official APIs: Wikimedia Commons, then Openverse.
pub fn image_search(q: &str) -> Value {
    static C: Mutex<Vec<(String, Value)>> = Mutex::new(vec![]);
    let q: String = q.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
    if q.is_empty() { return Value::Null; }
    memo(&C, &q, || {
        let h = [("Api-User-Agent", "TerminalVibe/1.0 (desktop app)")]; // Wikimedia asks API clients to name themselves
        let https = |v: &Value| v.as_str().filter(|u| u.starts_with("https://")).map(str::to_owned);
        let enc = |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
        let c = get_json(&format!("https://commons.wikimedia.org/w/api.php?action=query&format=json&generator=search&gsrsearch={}&gsrnamespace=6&gsrlimit=5&prop=imageinfo&iiprop=url|mime&iiurlwidth=640", enc(&format!("{q} filetype:bitmap"))), &h, 6).unwrap_or_default();
        let mut pages: Vec<&Value> = c["query"]["pages"].as_object().into_iter().flat_map(|m| m.values()).collect();
        pages.sort_by_key(|p| p["index"].as_i64());
        let hit = pages.iter().map(|p| &p["imageinfo"][0]).filter(|i| ["image/jpeg", "image/png", "image/webp"].iter().any(|t| i["mime"] == *t)).find_map(|i| https(&i["thumburl"]));
        hit.or_else(|| get_json(&format!("https://api.openverse.org/v1/images/?q={}&page_size=5&mature=false", enc(&q)), &h, 6)?["results"].as_array()?.iter().find_map(|r| https(&r["thumbnail"]))).into()
    })
}
/// A site's icon as a data URL: the one its home page declares, else /favicon.ico.
pub fn favicon(origin: &str) -> Value {
    let Some(base) = Url::parse(origin).ok().filter(|u| u.scheme().starts_with("http")) else { return Value::Null };
    let icon = |href: &str| -> Option<String> {
        let u = base.join(href).ok().filter(|u| u.scheme().starts_with("http"))?;
        let p = get(u.as_str(), &[], 5, 256 * 1024 + 1).filter(|p| p.status < 300 && !p.body.is_empty() && p.body.len() <= 256 * 1024)?;
        let path = u.path().to_lowercase();
        if p.kind.starts_with("text/") || p.kind.contains("json") || p.kind.contains("javascript") { return None; } // an app's HTML fallback is not an icon
        if p.body.trim_ascii_start().starts_with(b"<") && !p.kind.contains("svg") && !path.contains("svg") { return None; }
        let mime = if p.kind.starts_with("image/") { p.kind.as_str() } else if path.ends_with(".svg") { "image/svg+xml" } else if path.ends_with(".png") { "image/png" } else { "image/x-icon" };
        Some(format!("data:{mime};base64,{}", b64(&p.body)))
    };
    let html = base.join("/").ok().and_then(|u| get(u.as_str(), &[], 5, 200 * 1024)).filter(|p| p.status < 300 && p.kind.contains("html")).map(|p| String::from_utf8_lossy(&p.body).into_owned()).unwrap_or_default();
    icon_links(&html).iter().find_map(|h| icon(h)).or_else(|| icon("/favicon.ico")).into()
}
fn icon_links(html: &str) -> Vec<String> {
    let mut l: Vec<(bool, String)> = tags(html, "link").into_iter().filter_map(|t| {
        let rel = attr(t, "rel")?.to_lowercase();
        rel.split_whitespace().any(|r| r == "icon" || r == "apple-touch-icon").then_some((rel.contains("apple"), attr(t, "href")?))
    }).collect();
    l.sort_by_key(|x| x.0);
    l.into_iter().map(|x| x.1).collect()
}

const PROJECT_ICONS: [&str; 21] = ["favicon.svg", "favicon.ico", "favicon.png", "public/favicon.svg", "public/favicon.ico", "public/favicon.png", "app/favicon.ico", "app/favicon.png", "app/icon.svg",
    "app/icon.png", "app/icon.ico", "src/favicon.ico", "src/favicon.svg", "src/app/favicon.ico", "src/app/icon.svg", "src/app/icon.png", "assets/icon.svg", "assets/icon.png", "assets/logo.svg", "assets/logo.png", ".idea/icon.svg"];
/// A project's own icon as a data URL: well-known files first, then the one its page declares.
pub fn project_icon(root: &std::path::Path) -> Option<String> {
    let read = |rel: &str| -> Option<String> {
        let f = normalize(&root.join(rel));
        let t = match f.extension()?.to_str()?.to_lowercase().as_str() { "svg" => "image/svg+xml", "png" => "image/png", "ico" => "image/x-icon", "jpg" | "jpeg" => "image/jpeg", "webp" => "image/webp", "gif" => "image/gif", _ => return None };
        let ok = f.starts_with(root) && f.metadata().is_ok_and(|m| m.is_file() && m.len() <= 512 * 1024);
        ok.then(|| std::fs::read(&f).ok()).flatten().map(|b| format!("data:{t};base64,{}", b64(&b)))
    };
    if let Some(d) = PROJECT_ICONS.iter().find_map(|r| read(r)) { return Some(d); }
    for rel in ["index.html", "public/index.html", "src/index.html", "app/routes/__root.tsx", "src/routes/__root.tsx", "app/root.tsx", "src/root.tsx"] {
        let Ok(src) = std::fs::read_to_string(root.join(rel)) else { continue };
        let href = tags(&src, "link").into_iter().find(|t| attr(t, "rel").is_some_and(|r| matches!(r.to_lowercase().as_str(), "icon" | "shortcut icon"))).and_then(|t| attr(t, "href"))
            .or_else(|| re(r#"(?i)\brel\s*:\s*["'](?:icon|shortcut icon)["']"#).is_match(&src).then(|| re(r#"(?i)\bhref\s*:\s*["']([^"'?#]+)"#).captures(&src).map(|c| c[1].to_owned())).flatten());
        let Some(h) = href else { continue };
        let h = h.split(['?', '#']).next().unwrap().trim();
        if h.starts_with("//") || re(r"(?i)^[a-z]+:").is_match(h) { continue; }
        let h = h.strip_prefix('/').unwrap_or(h);
        let near = std::path::Path::new(rel).parent().unwrap().join(h);
        if let Some(d) = [format!("public/{h}"), show(&near), h.into()].iter().find_map(|c| read(c)) { return Some(d); }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_metadata() {
        let b = Url::parse("https://x.example/a/b").unwrap();
        assert_eq!(find_preview(r#"<meta name="twitter:image" content="https://t/1.png"><meta property='og:image' content='/i.png?a=1&amp;b=2'>"#, &b).unwrap(), "https://x.example/i.png?a=1&b=2");
        assert_eq!(icon_links(r#"<link rel="apple-touch-icon" href="/a.png"><LINK href=/x rel="stylesheet"><link href="/i.svg" rel="shortcut icon">"#), ["/i.svg", "/a.png"]);
        for u in ["http://a.example", "https://localhost/x", "https://192.168.1.1/", "https://[::1]/", "https://169.254.1.1/"] { assert!(!public(&Url::parse(u).unwrap()), "{u}"); }
    }
}
