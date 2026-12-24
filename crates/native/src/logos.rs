//! Logos of known programs, from the original's files: outlines, and the agents' pictures (48 px).
use serde_json::Value;
use std::collections::HashMap;
use std::sync::LazyLock;
use swash::zeno::{Mask, Transform};

/// Agents: command and name.
const AGENTS: [(&str, &str); 11] = [("agy", "Antigravity CLI"), ("aider", "Aider"), ("amp", "Amp"), ("claude", "Claude Code"), ("codex", "Codex"), ("copilot", "Copilot CLI"), ("cursor-agent", "Cursor Agent"), ("gemini", "Gemini CLI"), ("opencode", "OpenCode"), ("qwen", "Qwen Code"), ("zcode", "ZCode")];
/// Drawn in the text's colour.
const PLAIN: [&str; 5] = ["codex", "opencode", "cursor-agent", "copilot", "zcode"];
static PICTURES: &[u8] = include_bytes!("../assets/agents.rgba");
static PATHS: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(include_str!("../assets/logos.json")).unwrap());

pub use tv_ui::mark::{fit, Logo};
#[derive(Default)] pub struct Logos { made: HashMap<(String, i32), Option<Logo>>, own: HashMap<String, String>, pub sites: Sites }
/// Icons of web sites by "https://host", and whether each is drawn in the text's colour. `want`: to be fetched.
#[derive(Default)] pub struct Sites { pub want: Vec<String>, asked: std::collections::HashSet<String>, got: HashMap<String, (crate::pics::Pic, bool)> }
/// Those of the ACP Registry, by an agent's id.
static LISTED: LazyLock<Value> = LazyLock::new(|| miniz_oxide::inflate::decompress_to_vec(include_bytes!("../assets/acp-icons.z")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default());
fn key(name: &str) -> String { name.to_lowercase().trim_end_matches(|c: char| c.is_ascii_digit() || c == '.').into() }
pub fn agent(name: &str) -> Option<&'static str> { AGENTS.iter().find(|a| a.0 == name.to_lowercase()).map(|a| a.1) }
/// What stands for a shell, for `get`.
pub fn shell(id: &str, label: &str) -> String {
    if matches!(id, "powershell" | "pwsh") { return "@powershell".into(); } if id.starts_with("ssh:") { return "@server".into(); } let l = label.to_lowercase();
    let m = PATHS["shells"].as_array().into_iter().flatten().find(|s| s[0].as_str().and_then(|r| regex::Regex::new(r).ok()).is_some_and(|r| r.is_match(&l))).and_then(|s| s[1].as_str()).filter(|m| PATHS["marks"][*m].is_string());
    format!("@{}", m.unwrap_or(if id.starts_with("wsl:") { "linux" } else { "terminal" }))
}
/// A program's own colour ("#rrggbb"), if it isn't black or gray.
pub fn brand(name: &str) -> Option<&'static str> { let k = key(name); PATHS["colors"][PATHS["alias"][&k].as_str().unwrap_or(&k)].as_str() }
impl Logos {
    pub fn has(&self, name: &str) -> bool { let k = key(name); self.own.contains_key(name) || LISTED[name].is_string() || PATHS["alias"][&k].is_string() || AGENTS.iter().any(|a| a.0 == k) }
    pub fn learn(&mut self, name: &str, svg: &str) { self.own.insert(name.into(), svg.into()); self.made.retain(|k, _| k.0 != name); }
    pub fn learn_site(&mut self, o: String, p: Option<crate::pics::Pic>) { if let Some(p) = p { let own = crate::sources::plain(&p); let id = format!("site:{o}"); self.made.retain(|k, _| k.0 != id); self.sites.got.insert(o, (p, own)); } }
    /// A square picture `n` pixels wide.
    pub fn get(&mut self, name: &str, n: i32) -> Option<&Logo> {
        if let Some(o) = name.strip_prefix("site:") {
            let Some((p, own)) = self.sites.got.get(o) else { if self.sites.asked.insert(o.into()) { self.sites.want.push(o.into()); } return None };
            return self.made.entry((name.into(), n)).or_insert_with(|| {
                // Not square: it stands in the middle. Its corners are round.
                let side = p.w.max(p.h); let mut sq = vec![0; (side * side * 4) as usize]; let (dx, dy) = ((side - p.w) / 2, (side - p.h) / 2); for y in 0..p.h { let (s, d) = ((y * p.w * 4) as usize, (((y + dy) * side + dx) * 4) as usize); let w = (p.w * 4) as usize; sq[d..d + w].copy_from_slice(&p.px[s..s + w]); }
                let mut out = fit(&sq, side as usize, side as usize, n); if *own { return Some(Logo::Shape(out.chunks(4).map(|p| p[3]).collect())); }
                let rad = (n as f32 * 0.43).min(n as f32 / 2.0); for (i, q) in out.chunks_mut(4).enumerate() { let (x, y) = ((i as i32 % n) as f32 + 0.5, (i as i32 / n) as f32 + 0.5); let d = |v: f32| (rad - v.min(n as f32 - v)).max(0.0) / rad; let e = (d(x).powi(4) + d(y).powi(4)).powf(0.25); q[3] = (q[3] as f32 * ((1.0 - e) * rad + 0.5).clamp(0.0, 1.0)) as u8; } Some(Logo::Picture(out))
            }).as_ref();
        }
        self.made.entry((name.into(), n)).or_insert_with(|| {
            // swash's own reader of outlines doesn't know arcs written short ("0 003.4"): resvg does.
            let draw = |d: &str| crate::pics::svg(&format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="{d}"/></svg>"#), n, n, 0xffffff).map(|p| Logo::Shape(p.px.chunks(4).map(|p| p[3]).collect()));
            if name == "*star" { let mut m = vec![0; (n * n) as usize]; Mask::new("M 234.3 114.1 l -45.1 39.4 13.5 58.6 a 16 16 0 0 1 -23.8 17.3 L 128 198.3 l -50.8 30.8 a 16 16 0 0 1 -23.9 -17.3 l 13.5 -58.5 -45.1 -39.4 a 16 16 0 0 1 9.1 -28.1 l 59.5 -5.1 23.2 -55.3 a 16 16 0 0 1 29.5 0 l 23.3 55.3 59.4 5.1 a 16 16 0 0 1 9.1 28.1 z").size(n as u32, n as u32).transform(Some(Transform::scale(n as f32 / 256.0, n as f32 / 256.0))).render_into(&mut m, None); return Some(Logo::Shape(m)); }
            if let Some(m) = name.strip_prefix('@') { return draw(PATHS["marks"][m].as_str()?); }
            let k = key(name);
            if let Some(i) = AGENTS.iter().position(|a| a.0 == k) {
                let out = fit(&PICTURES[i * 48 * 48 * 4..], 48, 48, n);
                return Some(if PLAIN.contains(&k.as_str()) { Logo::Shape(out.chunks(4).map(|p| p[3]).collect()) } else { Logo::Picture(out) });
            }
            let Some(d) = PATHS["alias"][&k].as_str().and_then(|a| PATHS["paths"][a].as_str()) else { return crate::pics::svg(self.own.get(name).map(String::as_str).filter(|s| !s.is_empty()).or(LISTED[name].as_str())?, n, n, 0xffffff).map(|p| Logo::Shape(p.px.chunks(4).map(|p| p[3]).collect())); };
            draw(d)
        }).as_ref()
    }
}
#[cfg(test)] mod tests {
    use super::*;
    /// Every outline there is draws something, and stays within its square.
    #[test] fn all_draw() {
        let mut l = Logos::default(); let mut bad = vec![]; let n = 48;
        for m in PATHS["marks"].as_object().unwrap().keys().map(|k| format!("@{k}")).chain(PATHS["alias"].as_object().unwrap().keys().cloned()) {
            let part = match l.get(&m, n) { Some(Logo::Shape(p)) => p.iter().map(|v| *v as f32 / 255.0).sum::<f32>() / (n * n) as f32, Some(Logo::Picture(p)) => p.chunks(4).map(|p| p[3] as f32 / 255.0).sum::<f32>() / (n * n) as f32, None => 0.0 };
            if std::env::var("SHOW").is_ok() { println!("{m} {part:.2}"); } if !(0.05..0.95).contains(&part) { bad.push(format!("{m} {part:.3}")); }
        }
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!([("wsl:Ubuntu", "Ubuntu"), ("wsl:Ubuntu-24.04", "Ubuntu-24.04"), ("wsl:Mint", "Mint"), ("git-bash", "Git Bash")].map(|s| shell(s.0, s.1)), ["@ubuntu", "@ubuntu", "@linux", "@git"]);
    }
}
