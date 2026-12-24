//! PTY → renderer output: batching, flow control, and skipping what nobody can see.
//!
//! * Batching: the first chunk goes out at once (keystroke echo); what follows within 5ms is one message.
//! * Flow control: the page acks every chunk once xterm has parsed it. Past HIGH unacked units nothing is sent until the
//!   backlog is below LOW, so a flood cannot bury the page and Ctrl+C stays responsive.
//! * Skipping: while the page is behind, waiting plain lines that later ones push out of the scrollback are dropped. The
//!   terminal ends up exactly as if it had parsed them: only text, tabs, line ends and colours are ever dropped, colours in
//!   force are carried over, and any other control sequence is delivered with everything before it.
//!
//! `Flow` is a plain state machine owned by one PTY thread (see pty.rs); time is passed in, so tests need no clock.
use std::time::{Duration, Instant};

pub const HIGH: usize = 100_000;
static WINDOW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(HIGH);
/// How much may be on its way unread. A screen that reads fast can have more than a web page.
pub fn set_window(units: usize) { WINDOW.store(units, std::sync::atomic::Ordering::Relaxed); }
fn high() -> usize { WINDOW.load(std::sync::atomic::Ordering::Relaxed) }
fn low() -> usize { high() / 2 }
const STALL: Duration = Duration::from_millis(5000);
const BATCH: usize = 32_768;
const BATCH_WAIT: Duration = Duration::from_millis(5);
const HOLD: usize = 262_144;
const KEEP_MAX: usize = 20_000;

/// JavaScript's `string.length`, which is what the page acks.
pub fn utf16_len(s: &str) -> usize {
    if s.is_ascii() { s.len() } else { s.chars().map(char::len_utf16).sum() }
}

fn floor_boundary(s: &str, mut at: usize) -> usize {
    if at >= s.len() { return s.len(); }
    while !s.is_char_boundary(at) { at -= 1; }
    at
}

/// The escape sequence `text` ends in the middle of ("" when it ends between sequences), at most 256 bytes of it.
pub fn open_sequence(text: &str) -> &str {
    let Some(at) = text.as_bytes().iter().rposition(|b| *b == 0x1b) else { return "" };
    let tail = &text[at..];
    let b = tail.as_bytes();
    let done = match b.get(1) {
        None => false,
        Some(b'[') => {
            let i = b[2..].iter().position(|c| !(0x20..=0x3f).contains(c));
            i.is_some()
        }
        Some(b']') => b.contains(&7),
        Some(b'P' | b'_' | b'^' | b'X') => false, // ends with its own escape sequence (ST)
        Some(_) => b[1..].iter().any(|c| !(0x20..=0x2f).contains(c)),
    };
    if done { "" } else { &tail[..floor_boundary(tail, 256)] }
}

/// Anything but text, tab, CR, LF and SGR colours?
fn not_plain(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c >= 0x20 && c != 0x7f {
            // C1 controls are U+0080–U+009F: C2 80–C2 9F in UTF-8.
            if c == 0xc2 && b.get(i + 1).is_some_and(|n| *n < 0xa0) { return true; }
            i += 1;
            continue;
        }
        match c {
            b'\t' | b'\n' | b'\r' => i += 1,
            0x1b => {
                if b.get(i + 1) != Some(&b'[') { return true; }
                i += 2;
                while b.get(i).is_some_and(|c| c.is_ascii_digit() || *c == b';' || *c == b':') { i += 1; }
                if b.get(i) != Some(&b'm') { return true; }
                i += 1;
            }
            _ => return true,
        }
    }
    false
}

/// Plain output without the lines that `keep` later ones push out; None when nothing can go. Cut before a line end, so the
/// row it opens is made with the same colours.
pub fn skip_lines(text: &str, keep: usize) -> Option<String> {
    let b = text.as_bytes();
    let mut at = b.len();
    let mut n = 0;
    while n < keep {
        // the previous "\r\n" starting before `at`
        let mut i = at.min(b.len().saturating_sub(1));
        loop {
            if i == 0 { return None; }
            i -= 1;
            if b[i] == b'\r' && b.get(i + 1) == Some(&b'\n') { break; }
        }
        if i == 0 { return None; }
        at = i;
        n += 1;
    }
    let gone = &text[..at];
    let reset = gone.rfind("\x1b[0m").into_iter().chain(gone.rfind("\x1b[m")).max().unwrap_or(0);
    let mut colours = String::new();
    let mut rest = &gone[reset..];
    while let Some(e) = rest.find('\x1b') {
        let end = rest[e..].find('m').map(|m| e + m + 1)?;
        colours.push_str(&rest[e..end]);
        rest = &rest[end..];
    }
    if colours.len() > 4096 { return None; }
    colours.push_str(&text[at..]);
    Some(colours)
}

#[derive(Default)]
pub struct Flow {
    unacked: usize,
    held: String,
    open: String,
    fixed: usize, // leading bytes of `held` that must be delivered as they are
    limit: usize,
    pub blocked: bool,
    pub paused: bool,
    batch_at: Option<Instant>,
    stall_at: Option<Instant>,
    /// rows + scrollback + 1; 0 until the page says (nothing is skipped then)
    pub keep_lines: usize,
}

impl Flow {
    pub fn new() -> Self { Flow { limit: HOLD, ..Default::default() } }

    fn can_skip(&self) -> usize { if self.keep_lines <= KEEP_MAX { self.keep_lines } else { 0 } }
    fn most(&self) -> usize { (HOLD * 2).max((self.can_skip() * 200).min(4_000_000)) }

    fn emit(&mut self, data: String, out: &mut impl FnMut(String)) {
        self.unacked += utf16_len(&data);
        out(data);
    }

    fn flush(&mut self, now: Instant, out: &mut impl FnMut(String)) {
        while !self.held.is_empty() && self.unacked <= high() {
            // Never cut inside an escape sequence: lines may be dropped right after what was sent.
            let n = if self.held.len() < BATCH * 2 { self.held.len() } else {
                let cut = floor_boundary(&self.held, BATCH);
                let n = floor_boundary(&self.held, cut - open_sequence(&self.held[..cut]).len());
                if n == 0 { cut } else { n }
            };
            let rest = self.held.split_off(n);
            let data = std::mem::replace(&mut self.held, rest);
            self.fixed = self.fixed.saturating_sub(n);
            self.emit(data, out);
        }
        self.blocked = self.unacked > high();
        if self.held.is_empty() { self.limit = HOLD; }
        if self.paused && (if self.fixed > 0 || self.held.is_empty() { self.unacked + self.fixed < low() } else { self.held.len() < self.most() / 2 }) {
            self.paused = false;
        }
        // Acks get lost when a window reloads mid-flood: no ack for STALL means start over.
        if !self.blocked && !self.paused { self.stall_at = None } else { self.stall_at.get_or_insert(now + STALL); }
    }

    fn shed(&mut self, cut_len: usize) {
        let keep = self.can_skip();
        let end = self.fixed.max(self.held.len().saturating_sub(cut_len));
        if keep == 0 { return; }
        if let Some(kept) = skip_lines(&self.held[self.fixed..end], keep) { self.held.replace_range(self.fixed..end, &kept); }
        self.limit = HOLD.max(self.held.len() * 2);
    }

    pub fn data(&mut self, data: String, now: Instant, out: &mut impl FnMut(String)) {
        if data.is_empty() { return; }
        let cut = std::mem::take(&mut self.open);
        let first = self.held.is_empty();
        self.open = if cut.is_empty() { open_sequence(&data).to_owned() } else { open_sequence(&format!("{cut}{data}")).to_owned() };
        if first && self.batch_at.is_none() && !self.blocked {
            self.emit(data, out);
            self.batch_at = Some(now + BATCH_WAIT);
            if self.unacked > high() { self.flush(now, out); }
            return;
        }
        // A sequence cut by the chunk edge is judged once it is whole, with the chunk that ends it.
        let joined;
        let text: &str = if first || cut.is_empty() { &data } else { joined = format!("{cut}{data}"); &joined };
        let whole = &text[..floor_boundary(text, text.len().saturating_sub(self.open.len()))]; // `open` is only the start of a long one
        let as_is = self.can_skip() == 0 || (first && !cut.is_empty()) || self.open.len() >= 253 || not_plain(whole);
        if as_is && self.blocked && self.fixed == 0 { self.shed(cut.len()); }
        self.held.push_str(&data);
        if as_is {
            self.fixed = self.held.len() - if self.open.len() < data.len().min(253) { self.open.len() } else { 0 };
        }
        if !self.blocked {
            if self.held.len() >= BATCH { self.flush(now, out); }
            return;
        }
        if self.held.len() > self.limit { self.shed(self.open.len()); }
        if (self.fixed > 0 || self.held.len() > self.most()) && !self.paused {
            self.paused = true;
            self.stall_at.get_or_insert(now + STALL);
        }
    }

    pub fn ack(&mut self, n: usize, now: Instant, out: &mut impl FnMut(String)) {
        if n == 0 { return; }
        self.unacked = self.unacked.saturating_sub(n);
        if self.stall_at.is_some() { self.stall_at = Some(now + STALL); }
        if (self.blocked || self.paused) && self.unacked < low() { self.flush(now, out); }
    }

    /// When `tick` next has something to do.
    pub fn deadline(&self) -> Option<Instant> { self.batch_at.into_iter().chain(self.stall_at).min() }

    pub fn tick(&mut self, now: Instant, out: &mut impl FnMut(String)) {
        if self.batch_at.is_some_and(|t| t <= now) {
            self.batch_at = None;
            if !self.blocked { self.flush(now, out); }
        }
        if self.stall_at.is_some_and(|t| t <= now) {
            self.stall_at = None;
            self.unacked = 0;
            self.flush(now, out);
        }
    }

    /// The process is gone: hand over what is left, however far behind the page is.
    pub fn end(&mut self, out: &mut impl FnMut(String)) {
        self.shed(self.open.len());
        let mut rest = std::mem::take(&mut self.held);
        while !rest.is_empty() {
            let tail = rest.split_off(floor_boundary(&rest, BATCH));
            out(std::mem::replace(&mut rest, tail));
        }
        self.batch_at = None;
        self.stall_at = None;
    }
}

/// UTF-8 decoding across read boundaries: a character cut between two reads stays whole.
#[derive(Default)]
pub struct Utf8Stream { tail: Vec<u8> }

impl Utf8Stream {
    pub fn push(&mut self, bytes: &[u8]) -> String {
        let owned;
        let all: &[u8] = if self.tail.is_empty() { bytes } else {
            let mut v = std::mem::take(&mut self.tail);
            v.extend_from_slice(bytes);
            owned = v;
            &owned
        };
        let mut keep = 0;
        for back in 1..=all.len().min(3) {
            let c = all[all.len() - back];
            if c & 0xc0 == 0x80 { continue; }
            let need = if c >= 0xf0 { 4 } else if c >= 0xe0 { 3 } else if c >= 0xc0 { 2 } else { 1 };
            if need > back { keep = back; }
            break;
        }
        let (now, later) = all.split_at(all.len() - keep);
        self.tail = later.to_vec();
        String::from_utf8_lossy(now).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Any bytes, in any pieces, with any pace of reading: nothing breaks, and without skipping nothing is lost.
    #[test]
    fn garbage() {
        let mut seed = 7u64;
        let mut next = |n: usize| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) as usize % n };
        for round in 0..60 {
            let (mut f, mut u, now) = (Flow::new(), Utf8Stream::default(), Instant::now());
            if round % 2 == 1 { f.keep_lines = 20; }
            let (mut sent, mut got) = (String::new(), String::new());
            for _ in 0..40 {
                let mut b: Vec<u8> = (0..next(70_000)).map(|_| match next(12) { 0 => 0x1b, 1 => b'[', 2 => b'\n', 3 => 0xe2, 4 => 0x9c, 5 => 0x93, 6 => b']', _ => next(256) as u8 }).collect();
                if next(3) == 0 { b = "é漢\r\n".repeat(next(20_000)).into(); if next(2) == 0 { b.splice(0..0, *b"\x1b]"); } }
                let t = u.push(&b); sent.push_str(&t);
                let mut n = 0;
                f.data(t, now, &mut |d| { n += utf16_len(&d); got.push_str(&d); });
                let n = n.min(next(120_000)); f.ack(n, now, &mut |d| got.push_str(&d));
                f.tick(now + Duration::from_millis(next(9) as u64), &mut |d| got.push_str(&d));
            }
            f.end(&mut |d| got.push_str(&d));
            if round % 2 == 0 { assert!(sent == got); }
        }
    }

    #[test]
    fn sequences() {
        assert_eq!(open_sequence("abc"), "");
        assert_eq!(open_sequence("abc\x1b"), "\x1b");
        assert_eq!(open_sequence("abc\x1b[31"), "\x1b[31");
        assert_eq!(open_sequence("abc\x1b[31m"), "");
        assert_eq!(open_sequence("\x1b]0;title"), "\x1b]0;title");
        assert_eq!(open_sequence("\x1b]0;title\x07"), "");
        assert_eq!(open_sequence("\x1b(B"), "");
        assert_eq!(open_sequence("\x1b("), "\x1b(");
        assert!(not_plain("a\x1b[2J"));
        assert!(not_plain("\u{9b}"));
        assert!(!not_plain("é → \x1b[1;31mred\x1b[0m\r\n\t"));
    }

    #[test]
    fn skipping_keeps_the_last_lines_and_colours() {
        let text: String = (0..100).map(|i| format!("\x1b[3{}mline {i}\r\n", i % 8)).collect();
        let kept = skip_lines(&text, 10).unwrap();
        assert!(kept.ends_with("line 99\r\n"));
        assert_eq!(kept.matches("\r\n").count(), 10);
        assert!(kept.starts_with("\x1b[30m"));
        assert!(skip_lines("a\r\nb\r\n", 5).is_none());
    }

    /// A flood with a slow reader: nothing is lost but plain lines beyond the scrollback, and memory stays bounded.
    #[test]
    fn flood_ends_with_the_same_screen() {
        let mut f = Flow::new();
        f.keep_lines = 1000;
        let t0 = Instant::now();
        let (mut got, mut unacked, mut peak) = (String::new(), 0usize, 0usize);
        let mut all = String::new();
        for i in 0..200_000 {
            let line = format!("row {i} some text here\r\n");
            all.push_str(&line);
            let now = t0 + Duration::from_micros(i as u64);
            f.data(line, now, &mut |d| { unacked += utf16_len(&d); got.push_str(&d); });
            peak = peak.max(f.held.len());
            if i % 5000 == 0 { let n = std::mem::take(&mut unacked); f.ack(n, now, &mut |d| { unacked += utf16_len(&d); got.push_str(&d); }); }
        }
        f.end(&mut |d| got.push_str(&d));
        // 1000 rows: 999 finished lines and the one the cursor is on.
        let last = |s: &str| s.lines().rev().take(999).map(str::to_owned).collect::<Vec<_>>();
        assert_eq!(last(&got), last(&all));
        assert!(peak < 4_000_000);
    }

    #[test]
    fn control_sequences_are_never_dropped_and_pause() {
        let mut f = Flow::new();
        f.keep_lines = 100;
        let now = Instant::now();
        let mut got = String::new();
        let mut sent = String::new();
        for i in 0..20_000 { let s = format!("\x1b[{}Hcell {i}", i % 50); sent.push_str(&s); f.data(s, now, &mut |d| got.push_str(&d)); }
        assert!(f.paused && f.blocked);
        f.end(&mut |d| got.push_str(&d));
        assert_eq!(got, sent);
    }

    #[test]
    fn stall_recovers() {
        let mut f = Flow::new();
        let now = Instant::now();
        let mut n = 0;
        f.data("x".repeat(HIGH + 1), now, &mut |d| n += d.len());
        f.data("later".into(), now, &mut |d| n += d.len());
        assert!(f.blocked);
        f.tick(now + Duration::from_secs(6), &mut |d| n += d.len());
        assert_eq!(n, HIGH + 6);
    }

    #[test]
    fn utf8_across_reads() {
        let mut u = Utf8Stream::default();
        let s = "a→🦀é".as_bytes();
        let out: String = s.chunks(1).map(|c| u.push(c)).collect();
        assert_eq!(out, "a→🦀é");
    }
}
