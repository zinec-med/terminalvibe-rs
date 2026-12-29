//! Dictation via Claude Code's interactive `/voice` TUI was removed to avoid PTY-scraping and
//! staying strictly within Anthropic's Terms of Service. Use built-in local Whisper or Vosk dictation instead.
use serde_json::{json, Value};

const DISABLED: &str = "Claude Code voice dictation is disabled to stay within Anthropic's Terms of Service. Use local Whisper or Vosk dictation instead.";

pub fn start(_bin: &Value, _trust: bool) -> Value { json!({ "error": DISABLED }) }
pub fn stop(_keep: bool) -> Value { json!({ "error": DISABLED }) }
pub fn cancel() {}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_without_pty() {
        assert!(start(&json!("claude"), true)["error"].as_str().unwrap().contains("Terms of Service"));
        assert!(stop(true)["error"].as_str().unwrap().contains("Terms of Service"));
        cancel();
    }
}
