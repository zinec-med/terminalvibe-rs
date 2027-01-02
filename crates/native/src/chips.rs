//! What a link or a chip is about: its icon, its colour, and a short name for an address that has none.
use crate::flow::{self, file_icon};
use crate::theme::{dark, mix, Rgb, Theme};
use serde_json::Value;

/// `name`: what an address shows when it is its own label. `site`: the site's own icon stands there once it is known, `icon` until then.
#[derive(Clone, PartialEq, Debug)] pub struct Chip { pub icon: &'static str, pub c: Rgb, pub name: Option<String>, pub site: bool }
/// Around what a chip shows, its icon, and where its words begin: in points.
pub const PAD: f32 = 5.0; pub const ICON: f32 = 13.0; pub const LEAD: f32 = PAD + ICON + 4.0;

/// The colours of the kinds. Each is a pair: on a dark ground, and on a light one.
#[derive(Clone, Copy)] enum Hue { Blue, Sky, Cyan, Teal, Green, Lime, Yellow, Orange, Red, Pink, Purple, Indigo, Grey }
impl Hue { fn of(self, on_dark: bool) -> Rgb { let (a, b) = match self { Hue::Blue => (0x5ca8e6, 0x2574b8), Hue::Sky => (0x7cc4f8, 0x1b7fbd), Hue::Cyan => (0x56c8e0, 0x128ca6), Hue::Teal => (0x5bc0a8, 0x1d8a72), Hue::Green => (0x69c183, 0x2e8b52), Hue::Lime => (0xa6cf62, 0x5f8a1a), Hue::Yellow => (0xe5c04b, 0x9a7200), Hue::Orange => (0xe8935a, 0xc05a1e), Hue::Red => (0xe86f78, 0xc43b47), Hue::Pink => (0xea85c0, 0xbb3d88), Hue::Purple => (0xb08de6, 0x7a4eb8), Hue::Indigo => (0x8f9bf5, 0x4b55c4), Hue::Grey => (0x9aabb4, 0x5b6b74) }; if on_dark { a } else { b } } }

/// What its words are written with, and what it stands on.
pub fn ink(c: Rgb, t: &Theme) -> Rgb { mix(c, t.fg, if dark(t.bg) { 0.25 } else { 0.4 }) }
pub fn ground(c: Rgb, on: Rgb) -> Rgb { mix(on, c, 0.15) }

pub fn is_web(l: &str) -> bool { l.starts_with("http://") || l.starts_with("https://") }
/// "mailto:" and its like. Neither a drive ("C:\") nor a line ("a.rs:12").
fn scheme(l: &str) -> Option<&str> { let (s, rest) = l.split_once(':')?; (s.len() > 1 && s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-".contains(&b)) && (s == "tel" || !rest.starts_with(|c: char| c.is_ascii_digit()))).then_some(s) }

/// By where it goes.
pub fn link(to: &str, t: &Theme) -> Chip {
    let d = dark(t.bg); let of = |icon, h: Hue| Chip { icon, c: h.of(d), name: None, site: false };
    if is_web(to) { return web(to, d); } if to.starts_with("cite:") { return Chip { c: t.accent, ..of("quotes", Hue::Indigo) }; } if to.starts_with("thread:") { return of("chats-circle", Hue::Green); }
    if let Some(s) = to.strip_prefix("skill:") { return if s.starts_with('/') { of("terminal", Hue::Orange) } else { of("lightning", Hue::Yellow) }; }
    if to.starts_with('#') { return of("hash", Hue::Grey); }
    match scheme(to) { Some("mailto") => of("mail", Hue::Pink), Some("tel" | "sms") => of("phone", Hue::Green), None | Some("file") => { let (icon, c) = file_icon(to, d); Chip { icon, c, name: None, site: false } } _ => of("link", Hue::Indigo) }
}
/// What was put into the text that is written.
pub fn file(f: &Value, t: &Theme) -> Chip {
    let d = dark(t.bg); let has = |k: &str| match &f[k] { Value::Null | Value::Bool(false) => false, Value::String(s) => !s.is_empty(), _ => true }; let s = |k: &str| f[k].as_str().unwrap_or("");
    let of = |icon, h: Hue| Chip { icon, c: h.of(d), name: None, site: false }; let by = |p: &str| { let (icon, c) = file_icon(p, d); Chip { icon, c, name: None, site: false } };
    if has("cite") { link("cite:", t) } else if f["element"].is_object() { of("selection-all", Hue::Purple) } else if has("url") { link(s("url"), t) } else if has("thread") { link("thread:", t) } else if has("image") { of("image", Hue::Teal) }
    else if has("skill") { link(if f["skill"] == "command" { "skill:/" } else { "skill:$" }, t) } else if has("dir") { by("x/") } else if f.is_null() { of("file", Hue::Grey) } else { by(s("name")) }
}
/// An address as a few words: "rust-lang/rust#123", "example.com/blog".
pub fn name(u: &str) -> String { web(u, true).name.unwrap_or_else(|| u.into()) }

fn web(u: &str, d: bool) -> Chip {
    let rest = u.split_once("://").map_or(u, |x| x.1); let cut = rest.find(['/', '?', '#']).unwrap_or(rest.len()); let (auth, tail) = rest.split_at(cut); let port = auth.rsplit('@').next().unwrap_or(auth); let low = port.to_lowercase();
    let host = low.strip_prefix("www.").unwrap_or(&low); let bare = host.rsplit_once(':').filter(|p| p.1.bytes().all(|b| b.is_ascii_digit())).map_or(host, |p| p.0);
    let path = tail.split(['?', '#']).next().unwrap_or(""); let hash = tail.split_once('#').map_or("", |x| x.1); let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect(); let last = segs.last().copied().unwrap_or("");
    let plain = { let all = format!("{host}{}", segs.iter().map(|s| format!("/{s}")).collect::<String>()); if all.chars().count() > 44 && segs.len() > 1 { format!("{host}/…/{last}") } else { all } };
    let of = |icon, h: Hue| Chip { icon, c: h.of(d), name: Some(plain.clone()), site: true }; let named = |icon, h: Hue, n: String| Chip { name: Some(n), ..of(icon, h) };
    let on = |l: &[&str]| l.iter().any(|h| bare == *h || bare.strip_suffix(h).is_some_and(|r| r.ends_with('.')));
    // This computer, or one beside it.
    let mut ip = bare.split('.').map(|n| n.parse::<u8>().ok()); let ip = (ip.next().flatten(), ip.next().flatten(), ip.next().flatten(), ip.next().flatten(), ip.next());
    if bare == "localhost" || bare.ends_with(".localhost") || bare.starts_with("[::1]") || matches!(ip, (Some(a), Some(b), Some(_), Some(_), None) if a == 127 || a == 10 || a == 0 || a == 192 && b == 168 || a == 172 && (16..32).contains(&b)) { return of("server", Hue::Lime); }
    if let Some(c) = code(bare, &segs, hash, &of, &named, d) { return c; }
    // A file that is no page.
    let ext = last.rsplit_once('.').map(|e| e.1.to_lowercase()).unwrap_or_default(); if segs.len() > 1 || !segs.is_empty() && !ext.is_empty() { if let "pdf" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "avif" | "zip" | "gz" | "tgz" | "7z" | "rar" | "csv" | "xls" | "xlsx" | "doc" | "docx" | "ppt" | "pptx" | "mp3" | "wav" | "mp4" | "webm" | "mov" | "json" | "xml" | "txt" | "md" = &*ext { let (icon, c) = file_icon(last, d); return Chip { icon, c, name: Some(last.into()), site: false }; } }
    let first = segs.first().copied().unwrap_or("");
    if on(&["docs.google.com"]) { let (p, n) = match first { "spreadsheets" => ("x.xlsx", "Google Sheet"), "presentation" => ("x.pptx", "Google Slides"), "forms" => return named("list-checks", Hue::Purple, "Google Form".into()), _ => ("x.docx", "Google Doc") }; let (icon, c) = file_icon(p, d); return Chip { icon, c, name: Some(n.into()), site: false }; }
    if on(&["drive.google.com", "dropbox.com", "onedrive.live.com", "box.com", "wetransfer.com"]) { return of("hard-drives", Hue::Sky); }
    if on(&["youtube.com", "youtu.be"]) && (matches!(first, "watch" | "shorts" | "live" | "embed") || bare == "youtu.be" && !first.is_empty()) { return named("circle-play", Hue::Red, "YouTube video".into()); }
    if on(&["youtube.com", "youtu.be", "vimeo.com", "twitch.tv", "loom.com", "dailymotion.com", "netflix.com"]) { return of("circle-play", Hue::Red); }
    if on(&["spotify.com", "soundcloud.com", "music.apple.com", "bandcamp.com"]) { return of("music", Hue::Green); }
    if on(&["figma.com", "dribbble.com", "behance.net", "sketch.com", "canva.com", "framer.com", "awwwards.com", "penpot.app"]) { return of("pen-tool", Hue::Pink); }
    if on(&["stackoverflow.com", "stackexchange.com", "superuser.com", "serverfault.com", "askubuntu.com", "quora.com"]) { return of("message-circle-question", Hue::Orange); }
    if on(&["reddit.com", "news.ycombinator.com", "lobste.rs", "discourse.org", "producthunt.com"]) { return of("messages-square", Hue::Orange); }
    if on(&["slack.com", "discord.com", "discord.gg", "t.me", "telegram.org", "teams.microsoft.com", "whatsapp.com", "zoom.us", "meet.google.com"]) { return of("chat-circle-text", Hue::Purple); }
    if on(&["x.com", "twitter.com", "linkedin.com", "bsky.app", "mastodon.social", "threads.net", "threads.com", "instagram.com", "facebook.com", "tiktok.com"]) { return of("at", Hue::Sky); }
    // "linear.app/team/issue/ENG-12/its-title", "team.atlassian.net/browse/ENG-12".
    if on(&["linear.app", "atlassian.net", "trello.com", "asana.com", "clickup.com", "monday.com", "shortcut.com", "youtrack.cloud"]) { let key = segs.iter().find(|s| s.split_once('-').is_some_and(|(a, n)| !a.is_empty() && a.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))); return key.map_or_else(|| of("square-kanban", Hue::Indigo), |k| named("square-kanban", Hue::Indigo, (*k).into())); }
    if on(&["notion.so", "notion.site", "coda.io", "evernote.com", "obsidian.md", "medium.com", "substack.com", "dev.to", "hashnode.dev"]) { return of("notebook-text", Hue::Lime); }
    if on(&["npmjs.com", "pypi.org", "crates.io", "rubygems.org", "packagist.org", "nuget.org", "pkg.go.dev", "hub.docker.com", "mvnrepository.com", "jsr.io", "pub.dev", "hex.pm", "flathub.org", "formulae.brew.sh"]) {
        let n = match (bare, &segs[..]) { ("npmjs.com", ["package", a, b, ..]) if a.starts_with('@') => Some(format!("{a}/{b}")), ("npmjs.com", ["package", a, ..]) | ("pypi.org", ["project", a, ..]) | ("crates.io", ["crates", a, ..]) | ("rubygems.org", ["gems", a, ..]) | ("pub.dev", ["packages", a, ..]) | ("hub.docker.com", ["_", a, ..]) => Some((*a).to_owned()), ("hub.docker.com", ["r", a, b, ..]) => Some(format!("{a}/{b}")), _ => None };
        return n.map_or_else(|| of("package", Hue::Orange), |n| named("package", Hue::Orange, n));
    }
    if on(&["claude.ai", "anthropic.com", "openai.com", "chatgpt.com", "gemini.google.com", "huggingface.co", "perplexity.ai", "openrouter.ai", "ollama.com", "mistral.ai", "opencode.ai"]) && !bare.starts_with("docs.") && !bare.starts_with("platform.") { return of("sparkle", Hue::Purple); }
    if on(&["vercel.com", "netlify.com", "cloudflare.com", "console.aws.amazon.com", "console.cloud.google.com", "portal.azure.com", "heroku.com", "fly.io", "railway.app", "render.com", "supabase.com", "digitalocean.com", "sentry.io"]) && !bare.starts_with("docs.") && !bare.starts_with("developers.") { return of("cloud", Hue::Cyan); }
    if on(&["arxiv.org", "doi.org", "scholar.google.com", "acm.org", "ieee.org", "nature.com"]) { return of("graduation-cap", Hue::Teal); }
    if on(&["maps.google.com", "maps.app.goo.gl", "openstreetmap.org"]) || on(&["google.com"]) && first == "maps" { return of("map-pin", Hue::Green); }
    if ["docs.", "doc.", "developer.", "developers.", "devdocs.", "learn.", "wiki.", "help.", "support.", "api.", "reference."].iter().any(|p| bare.starts_with(p)) || on(&["docs.rs", "readthedocs.io", "readthedocs.org", "wikipedia.org", "mdn.io", "man7.org", "w3.org", "ietf.org", "rfc-editor.org", "gitbook.io", "cppreference.com"]) || matches!(first, "docs" | "doc" | "documentation" | "wiki" | "manual" | "reference") { return of("book-open", Hue::Blue); }
    of("globe", Hue::Cyan)
}
/// GitHub and the others that hold repositories. A repository has the site's icon; a pull request, an issue, a commit or a file in it has its own: they would all look the same.
fn code(host: &str, segs: &[&str], hash: &str, of: &dyn Fn(&'static str, Hue) -> Chip, named: &dyn Fn(&'static str, Hue, String) -> Chip, d: bool) -> Option<Chip> {
    if host == "gist.github.com" { return Some(of("file-code", Hue::Grey)); }
    let (lab, hue) = match host { "github.com" => (false, Hue::Grey), "bitbucket.org" => (false, Hue::Blue), "codeberg.org" | "gitea.com" => (false, Hue::Sky), h if h == "gitlab.com" || h.starts_with("gitlab.") => (true, Hue::Orange), _ => return None };
    // GitLab's projects can lie in groups of groups: a "-" ends the name.
    let (at, more) = match segs.iter().position(|s| *s == "-") { Some(i) if lab && i > 1 => (&segs[..i], &segs[i + 1..]), _ => segs.split_at(segs.len().min(2)) };
    if at.len() < 2 || matches!(at[0], "orgs" | "features" | "settings" | "marketplace" | "topics" | "sponsors" | "about" | "login" | "apps" | "explore" | "search" | "users") { return Some(of(if at.len() == 1 { "user" } else { "folder-git" }, hue)); }
    let repo = at.join("/"); let n = more.get(1).copied().unwrap_or(""); let num = !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    if matches!(more.first().copied().unwrap_or(""), "pull" | "pulls" | "pull-requests" | "merge_requests" | "issues" | "work_items" | "commit" | "commits" | "compare" | "discussions" | "actions" | "pipelines" | "jobs" | "releases" | "tags" | "wiki" | "blob" | "raw" | "blame" | "src" | "tree" | "branches") { let c = part(&repo, more, n, num, lab, hash, hue, named, d); return Some(Chip { site: false, ..c }); }
    Some(named("folder-git", hue, repo))
}
#[allow(clippy::too_many_arguments)]
fn part(repo: &str, more: &[&str], n: &str, num: bool, lab: bool, hash: &str, hue: Hue, named: &dyn Fn(&'static str, Hue, String) -> Chip, d: bool) -> Chip {
    let short = |s: &str| s.chars().take(7).collect::<String>();
    match more.first().copied().unwrap_or("") {
        "pull" | "pulls" | "pull-requests" | "merge_requests" => named("git-pull-request", Hue::Purple, if !num { format!("{repo} pull requests") } else if lab { format!("{repo}!{n}") } else { format!("{repo}#{n}") }),
        "issues" | "work_items" => named("circle-dot", Hue::Green, if num { format!("{repo}#{n}") } else { format!("{repo} issues") }),
        "commit" | "commits" => named("git-commit", Hue::Yellow, if n.len() >= 7 && n.bytes().all(|b| b.is_ascii_hexdigit()) { format!("{repo}@{}", short(n)) } else { format!("{repo} commits") }),
        "compare" => named("git-diff", Hue::Yellow, format!("{repo} {n}").trim_end().into()), "discussions" => named("messages-square", Hue::Pink, if num { format!("{repo}#{n}") } else { format!("{repo} discussions") }),
        "actions" | "pipelines" | "jobs" => { let run = more.iter().skip(1).find(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())); named("workflow", Hue::Blue, run.map_or_else(|| format!("{repo} actions"), |r| format!("{repo} run {r}"))) }
        "releases" | "tags" => { let tag = more.iter().skip(1).find(|s| !matches!(**s, "tag" | "latest" | "download")); named("tag", Hue::Teal, tag.map_or_else(|| format!("{repo} releases"), |t| format!("{repo} {t}"))) }
        "wiki" => named("book-open", Hue::Blue, format!("{repo} wiki")),
        "blob" | "raw" | "blame" | "src" if more.len() > 2 => { let f = more[more.len() - 1]; let (icon, c) = file_icon(f, d); let line = hash.strip_prefix('L').map(|l| l.chars().take_while(|c| c.is_ascii_digit()).collect::<String>()).filter(|l| !l.is_empty()).map_or(String::new(), |l| format!(":{l}")); Chip { icon, c, name: Some(format!("{f}{line}")), site: false } }
        "tree" if more.len() > 2 => Chip { c: flow::folder(d), ..named("folder", hue, format!("{repo}/{}", more[2..].join("/"))) }, "tree" | "branches" => named("git-branch", Hue::Cyan, if n.is_empty() { format!("{repo} branches") } else { format!("{repo} {n}") }),
        _ => named("folder-git", hue, repo.into()),
    }
}

#[cfg(test)] mod tests {
    use super::*;
    fn at(u: &str) -> (&'static str, String) { let c = web(u, true); (c.icon, c.name.unwrap()) }
    #[test] fn addresses_by_kind() {
        for (u, icon, name) in [
            ("https://github.com/rust-lang/rust/pull/12345/files#diff-1", "git-pull-request", "rust-lang/rust#12345"), ("https://github.com/rust-lang/rust/issues/77#issuecomment-1", "circle-dot", "rust-lang/rust#77"), ("https://github.com/a/b/issues", "circle-dot", "a/b issues"),
            ("https://github.com/a/b/commit/0123456789abcdef", "git-commit", "a/b@0123456"), ("https://github.com/a/b/actions/runs/991/job/5", "workflow", "a/b run 991"), ("https://github.com/a/b/releases/tag/v1.2", "tag", "a/b v1.2"), ("https://github.com/a/b/blob/main/src/lib.rs#L20-L30", "file-rs", "lib.rs:20"),
            ("https://github.com/a/b/tree/main", "git-branch", "a/b main"), ("https://github.com/a/b/tree/main/src", "folder", "a/b/src"), ("https://github.com/a/b", "folder-git", "a/b"), ("https://github.com/a", "user", "github.com/a"), ("https://gitlab.com/g/sub/p/-/merge_requests/9", "git-pull-request", "g/sub/p!9"),
            ("http://localhost:3000/login?x=1", "server", "localhost:3000/login"), ("http://192.168.1.4:80", "server", "192.168.1.4:80"), ("https://www.youtube.com/watch?v=1", "circle-play", "YouTube video"), ("https://youtube.com/@someone", "circle-play", "youtube.com/@someone"), ("https://docs.rs/serde/latest/serde/", "book-open", "docs.rs/serde/latest/serde"),
            ("https://www.npmjs.com/package/@a/b", "package", "@a/b"), ("https://linear.app/acme/issue/ENG-12/a-title", "square-kanban", "ENG-12"), ("https://docs.google.com/spreadsheets/d/1/edit", "file-xls", "Google Sheet"), ("https://x.com/a/status/1", "at", "x.com/a/status/1"), ("https://example.com/a/spec.PDF?v=2", "file-pdf", "spec.PDF"),
            ("https://example.com", "globe", "example.com"), ("https://notx.com/a", "globe", "notx.com/a"), ("https://example.com/some/very/long/path/that/keeps/going?with=query", "globe", "example.com/…/going"), ("https://", "globe", ""), ("https://é.example/ü", "globe", "é.example/ü"),
        ] { assert_eq!(at(u), (icon, name.to_owned()), "{u}"); }
    }
    #[test] fn sites_have_their_own_icon() {
        for u in ["https://claude.ai/code/session_1", "https://www.youtube.com/watch?v=1", "https://docs.rs/serde", "https://github.com/a/b", "https://github.com/a", "https://linear.app/a/issue/ENG-1", "https://www.npmjs.com/package/x", "http://localhost:3000", "https://example.com"] { assert!(web(u, true).site, "{u}"); }
        for u in ["https://github.com/a/b/pull/1", "https://github.com/a/b/issues/1", "https://github.com/a/b/commit/0123456789", "https://github.com/a/b/blob/main/x.rs", "https://example.com/a.pdf", "https://docs.google.com/spreadsheets/d/1"] { assert!(!web(u, true).site, "{u}"); }
    }
    #[test] fn what_is_no_address() {
        let t = crate::theme::of(&serde_json::json!({})); let i = |l: &str| link(l, &t).icon;
        assert_eq!(["mailto:a@b.c", "tel:123", "#part", "vscode://file/x", "main.rs:12", "C:\\a\\b.rs", "httpd.conf", "src/", "file:///a/b.py", "skill:/review", "skill:$x", "thread:1", "cite:q"].map(i), ["mail", "phone", "hash", "link", "file-rs", "file-rs", "file-env", "folder", "file-py", "terminal", "lightning", "chats-circle", "quotes"]);
    }
    /// A name alone is not enough: some have no drawing in the font.
    #[test] fn icons_are_there() {
        let mut f = crate::font::Fonts::new(); let src = include_str!("chips.rs").split("#[cfg(test)]").next().unwrap(); let mut n = 0;
        for i in ["of(\"", "named(\""].iter().flat_map(|p| src.split(p).skip(1)).map(|s| s.split('"').next().unwrap()).chain(["user", "folder-git"]) { if i.bytes().all(|b| b.is_ascii_lowercase() || b == b'-') { n += 1; assert!(f.icon(crate::icons::icon(i), 26.0, 0).is_some_and(|g| g.w > 0), "{i}"); } } assert!(n > 30);
    }
}
