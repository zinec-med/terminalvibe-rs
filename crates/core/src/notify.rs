//! "A command or an agent's response finished" for one terminal, one poll step at a time.
//! Codex stays in the foreground between turns, so its response is finished when its output stops. Claude Code is
//! detected from its terminal title instead, by the page.
use crate::procs::Info;
use serde_json::{json, Value};

const AGENT_QUIET_MS: u64 = 2500; // silence that ends a response
const AGENT_MIN_MS: i64 = 1500; // shorter output runs are typing echo and redraws

#[derive(Default)]
pub struct State { pub was_busy: bool, pub name: Option<String>, pub agent_since: u64 }

fn is_codex(n: &str) -> bool {
    n.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("codex")) && !n[5..].starts_with(|c: char| c.is_alphanumeric() || c == '_')
}

pub fn step(cur: &mut State, info: &Info, out: u64, input: u64, has_command: bool, now: u64) -> Option<Value> {
    // Shell profiles and prompt setup run foreground helpers before the first command.
    if !has_command { return None; }
    if !info.running {
        let ev = cur.was_busy.then(|| json!({ "kind": "command", "name": cur.name }));
        *cur = State::default();
        return ev;
    }
    cur.was_busy = true;
    if info.name.is_some() { cur.name.clone_from(&info.name); }
    if !cur.name.as_deref().is_some_and(is_codex) { return None; }
    if now.saturating_sub(out) < AGENT_QUIET_MS {
        if cur.agent_since == 0 { cur.agent_since = now; }
        return None;
    }
    if cur.agent_since == 0 { return None; }
    // Measured from the last keystroke, so typing never counts.
    let finished = out as i64 - cur.agent_since.max(input) as i64 >= AGENT_MIN_MS;
    cur.agent_since = 0;
    finished.then(|| json!({ "kind": "agent", "name": cur.name }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn commands_and_codex_turns() {
        let busy = |n: &str| Info { running: true, name: Some(n.into()) };
        let mut s = State::default();
        assert!(step(&mut s, &busy("make"), 0, 0, false, 1).is_none());
        assert!(step(&mut s, &busy("make"), 0, 0, true, 2).is_none());
        assert_eq!(step(&mut s, &Info::default(), 0, 0, true, 3).unwrap()["name"], "make");
        assert!(step(&mut s, &busy("codex"), 10_000, 9_000, true, 10_000).is_none());
        assert!(step(&mut s, &busy("codex"), 13_000, 9_000, true, 13_100).is_none());
        assert_eq!(step(&mut s, &busy("codex"), 13_000, 9_000, true, 16_000).unwrap()["kind"], "agent");
    }
}
