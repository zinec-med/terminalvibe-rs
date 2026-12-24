//! `cargo test --release -p tv-native speed -- --nocapture --ignored`: how fast output is read into a screen.
#[test] #[ignore]
fn speed() {
    use crate::term::*;
    let t: String = (0..200000).map(|i| format!("\x1b[2m12:0{}:{}\x1b[0m \x1b[32m✓\x1b[0m built src/components/panel-{i}.tsx \x1b[1m{}ms\x1b[0m\r\n", i % 10, 10 + i % 50, i * 7 % 900)).collect();
    let l = Look { scrollback: 10000, cursor: alacritty_terminal::vte::ansi::CursorShape::Block, blink: true };
    open("s", Size { cols: 130, rows: 34 }, &l);
    let at = std::time::Instant::now();
    let mut rest = &t[..];
    while !rest.is_empty() { let mut n = rest.len().min(65536); while !rest.is_char_boundary(n) { n -= 1; } data("s", rest[..n].into(), || {}); rest = &rest[n..]; }
    while get("s").unwrap().reading() { std::thread::yield_now(); }
    println!("{} MB in {:?}", t.len() / 1_000_000, at.elapsed());
}
