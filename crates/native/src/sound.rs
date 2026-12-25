//! Whether a page makes sound, from what the engine tells about its players. The window uses it for an installed browser, and
//! `terminalvibe-web` for the built-in engine once that says that something can be heard: it doesn't say when that ends.
use serde_json::Value;
use std::collections::HashMap;

/// Goes in front of what runs in every document; `__tvSounds(say)` starts it there.
pub const SCRIPT: &str = include_str!("sound.js");

/// `plays`: by session and player, whether it plays and has sound. `silent`: by session and document, how many of them can't be heard,
/// and how many calls can. `runs`: sound a page makes by itself, by session and context.
#[derive(Default)]
pub struct Sound { plays: HashMap<(String, String), (bool, bool)>, silent: HashMap<(String, i64), (i64, i64)>, runs: HashMap<(String, String), bool> }
impl Sound {
    /// Something a session tells. `Some`: it was about sound; true when a player started.
    pub fn event(&mut self, line: &str, method: &str, p: &Value) -> Option<bool> {
        let st = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_owned(); let at = || (line.to_owned(), st(p, "playerId")); let mut went = false;
        match method {
            "Media.playerEventsAdded" => for e in p["events"].as_array().into_iter().flatten() {
                let e: Value = serde_json::from_str(e["value"].as_str().unwrap_or("")).unwrap_or_default();
                match e["event"].as_str().unwrap_or("") { "kPlay" => { self.plays.entry(at()).or_default().0 = true; went = true; } "kPause" => self.plays.entry(at()).or_default().0 = false, "kWebMediaPlayerDestroyed" => { self.plays.remove(&at()); } _ => {} }
            },
            "Media.playerPropertiesChanged" => for e in p["properties"].as_array().into_iter().flatten() { if e["name"] == "kAudioTracks" { self.plays.entry(at()).or_default().1 = !matches!(e["value"].as_str().unwrap_or(""), "" | "[]"); } },
            "WebAudio.contextCreated" | "WebAudio.contextChanged" => { let c = &p["context"]; if c["contextType"] == "realtime" { self.runs.insert((line.into(), st(c, "contextId")), c["contextState"] == "running"); } }
            "WebAudio.contextWillBeDestroyed" => { self.runs.remove(&(line.into(), st(p, "contextId"))); }
            _ => return None,
        }
        Some(went)
    }
    pub fn silent(&mut self, line: &str, document: i64, quiet: i64, live: i64) { self.silent.insert((line.into(), document), (quiet, live)); }
    pub fn left(&mut self, line: &str, document: i64) { self.silent.remove(&(line.to_owned(), document)); }
    /// A session's page is another one now, or it is gone.
    pub fn gone(&mut self, line: &str) { self.plays.retain(|k, _| k.0 != line); self.silent.retain(|k, _| k.0 != line); self.runs.retain(|k, _| k.0 != line); }
    /// A player or a call that can be heard.
    pub fn loud(&self) -> bool { self.plays.values().filter(|p| p.0 && p.1).count() as i64 > self.silent.values().map(|s| s.0).sum() || self.silent.values().any(|s| s.1 > 0) }
    pub fn any(&self) -> bool { !self.plays.is_empty() }
    /// Whether the page could be making sound by itself.
    pub fn runs(&self) -> bool { self.runs.values().any(|r| *r) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn hears() {
        let mut s = Sound::default(); let ev = |k: &str| json!({ "playerId": "a", "events": [{ "value": format!("{{\"event\":\"{k}\"}}") }] });
        assert_eq!(s.event("l", "Media.playerEventsAdded", &ev("kPlay")), Some(true)); assert!(!s.loud(), "no sound in it so far");
        s.event("l", "Media.playerPropertiesChanged", &json!({ "playerId": "a", "properties": [{ "name": "kAudioTracks", "value": "[{}]" }] })); assert!(s.loud());
        s.silent("l", 1, 1, 0); assert!(!s.loud(), "muted by the page"); s.silent("l", 1, 0, 0); assert!(s.loud());
        s.event("l", "Media.playerEventsAdded", &ev("kEnded")); assert!(s.loud(), "it may start over"); s.event("l", "Media.playerEventsAdded", &ev("kPause")); assert!(!s.loud());
        s.silent("m", 2, 0, 1); assert!(s.loud(), "a call"); s.gone("m"); assert!(!s.loud()); assert_eq!(s.event("l", "Page.loadEventFired", &json!({})), None);
        s.event("l", "WebAudio.contextCreated", &json!({ "context": { "contextId": "c", "contextType": "realtime", "contextState": "running" } })); assert!(s.runs() && !s.loud()); s.gone("l"); assert!(!s.runs());
    }
}
