//! The `terminalvibe` command. What needs no window is answered here, without Chromium.
use tv_core::sys::process::CommandExt;
use tv_core::{cli, config};
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == tv_core::mcps::WORD) { std::process::exit(tv_core::mcps::run(args.get(1).map_or("", |s| s))); }
    if args.first().is_some_and(|a| a == "mcp-tools") { return tv_core::mcp::serve(); } // started by chat agents
    let o = cli::parse(&args);
    match o.cmd.as_deref() {
        Some("help") => return print!("{}", cli::USAGE),
        Some("list") => { config::ensure_dirs(); return print!("{}", cli::list(&o)); }
        Some("close") => { config::ensure_dirs(); return print!("{}", cli::close(&o)); }
        _ => {}
    }
    let exe = tv_core::util::real(std::env::current_exe().unwrap_or_default()).unwrap_or_default();
    let app = exe.with_file_name(if cfg!(windows) { "terminalvibe-desktop.exe" } else { "terminalvibe-desktop" });
    let e = std::process::Command::new(&app).args(&args).exec();
    eprintln!("Could not start {}: {e}", app.display());
    std::process::exit(1);
}
