//! The desktop window. Chromium shows the original UI; everything behind it is tv-core.
#![cfg_attr(windows, windows_subsystem = "windows")]
mod guest;
mod models;
mod os;
mod page;
mod ui;
mod util;
mod window;
use cef::{args::Args, rc::*, *};
use util::*;

wrap_app! { struct App_; impl App {
    fn on_before_command_line_processing(&self, process: Option<&CefString>, line: Option<&mut CommandLine>) {
        let Some(c) = line.filter(|_| given(process).is_empty()) else { return };
        for k in ["no-first-run", "no-default-browser-check", "disable-session-crashed-bubble", "disable-component-update", "disable-background-networking", "disable-backgrounding-occluded-windows", "disable-sync", "disable-domain-reliability", "no-pings"] { c.append_switch(Some(&s(k))); }
        // The network service in this process saves one more.
        if cfg!(target_os = "linux") { c.append_switch_with_value(Some(&s("enable-features")), Some(&s("NetworkServiceInProcess2"))); }
        // Chromium's own sign-in, clock and search: without these, the app asks nothing of anyone at launch.
        c.append_switch_with_value(Some(&s("allow-browser-signin")), Some(&s("false")));
        c.append_switch_with_value(Some(&s("gaia-url")), Some(&s("http://127.0.0.1:1/"))); // it asks for the signed-in accounts anyway: nobody is there
        // SpareRenderer…: Chromium keeps an empty page process ready for the next tab, 20 MB that Electron does not hold either.
        c.append_switch_with_value(Some(&s("disable-features")), Some(&s("BackForwardCache,SpareRendererForSitePerProcess,AutofillServerCommunication,AimServerEligibilityEnabled,AimServerRequestOnStartupEnabled,AimEnabled,NetworkTimeServiceQuerying,PreconnectToSearch,OptimizationHints,MediaRouter,Translate")));
        c.append_switch_with_value(Some(&s("host-resolver-rules")), Some(&s(&ui::rule())));
        if tv_core::config::low_memory() { c.append_switch(Some(&s("disable-gpu"))); }
        // On Windows the desktop itself may put the layers together, and then the pages under the see-through UI stay black.
        if cfg!(windows) { c.append_switch(Some(&s("disable-direct-composition"))); }
    }
    fn on_register_custom_schemes(&self, r: Option<&mut SchemeRegistrar>) { models::announce(r); }
    fn browser_process_handler(&self) -> Option<BrowserProcessHandler> { Some(Main::new()) }
    fn render_process_handler(&self) -> Option<RenderProcessHandler> { Some(page::Renderer::new()) }
} }
wrap_browser_process_handler! { struct Main; impl BrowserProcessHandler {
    fn on_context_initialized(&self) { models::serve(); window::open(); std::thread::spawn(tv_core::terms::start_early); }
} }

struct Page;
impl tv_core::host::Host for Page {
    fn emit(&self, channel: &str, json: String) { page::emit(channel, &json); }
    fn emit_all(&self, channel: &str, json: String) { page::emit_all(channel, &json); }
    fn attention(&self) { on_ui(window::attention); }
    fn page(&self, code: String) -> tv_core::util::Res<serde_json::Value> {
        let (tx, rx) = std::sync::mpsc::channel();
        on_ui(move || match window::browser() { Some(b) => guest::evaluate(&b, &code, Box::new(move |r| { let _ = tx.send(r); })), None => drop(tx) });
        rx.recv_timeout(std::time::Duration::from_secs(120)).unwrap_or_else(|_| Err(tv_core::host::NO_PAGE.into()))
    }
    fn reload(&self) { on_ui(window::reload); }
}

/// What this process has freed goes back to the system.
pub fn give_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe { libc::malloc_trim(0); }
}
/// Like Electron, tell nobody what is visited or saved: Chromium asks Google about every download otherwise.
pub fn keep_quiet(b: &Browser) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let Some(c) = b.host().and_then(|h| h.request_context()) else { return };
    ONCE.call_once(|| quiet(&c));
}
fn quiet(c: &RequestContext) {
    for k in ["safebrowsing.enabled", "safebrowsing.enhanced", "safebrowsing.scout_reporting_enabled", "search.suggest_enabled", "alternate_error_pages.enabled"] {
        let Some(mut v) = value_create() else { return };
        v.set_bool(0);
        let mut e = CefString::from(" "); // a null one is refused
        if c.set_preference(Some(&CefString::from(k)), Some(&mut v), Some(&mut e)) == 0 { eprintln!("[quiet] {k}: {e}"); }
    }
}

fn main() {
    os::frugal();
    let _ = api_hash(cef::sys::CEF_API_VERSION_LAST, 0);
    let args = Args::new();
    let mut app = App_::new();
    let code = execute_process(Some(args.as_main_args()), Some(&mut app), std::ptr::null_mut());
    if code >= 0 { std::process::exit(code); }

    use tv_core::*;
    providers::load(); // CLAUDE_CONFIG_DIR and CODEX_HOME, before anything reads transcripts
    config::ensure_dirs();
    config::init_active();
    let o = cli::parse(&std::env::args().skip(1).collect::<Vec<_>>());
    if let Err(e) = cli::prepare(&o) { eprintln!("[cli] {e}"); std::process::exit(1); }
    providers::merge_shell_path();
    host::set(Page);
    tv_core::page::set_wire(guest::Wire);
    api::set_window(clipboard_call);

    let (data, _lock) = os::data_dir();
    ui::serve();
    // A loopback DevTools port only when asked for: it has no authentication (TERMINALVIBE_BROWSER_HARNESS=on).
    let port = std::env::args().find_map(|a| a.strip_prefix("--remote-debugging-port=")?.parse().ok())
        .or_else(|| (util::env_var("TERMINALVIBE_BROWSER_HARNESS").as_deref() == Some("on")).then(|| util::env_var("TERMINALVIBE_CDP_PORT").and_then(|p| p.parse().ok()).filter(|p| *p > 0).or_else(free_port)).flatten());
    let control = control::start(port);
    match &control { Ok(c) => terms::set_control_file(c.file.clone()), Err(e) => eprintln!("[agent-control] {e}") }

    let settings = Settings { no_sandbox: (!os::sandboxed() || std::env::args().any(|a| a == "--no-sandbox")).into(), remote_debugging_port: port.map_or(0, Into::into), root_cache_path: s(&data.to_string_lossy()), persist_session_cookies: 1, log_severity: LogSeverity::ERROR, background_color: 0, ..Default::default() };
    if initialize(Some(args.as_main_args()), Some(&settings), Some(&mut app), std::ptr::null_mut()) == 0 { eprintln!("Chromium could not start."); std::process::exit(1); }
    #[cfg(unix)] stop_when_told();
    run_message_loop();
    voice::cancel();
    pilot::close_all();
    chat::stop_all();
    terms::close_all();
    git::login_cancel();
    shells::remove_hooks();
    config::end_cli();
    drop(control);
    shutdown();
}
/// Asked to end from outside: as if the window was closed, without questions.
#[cfg(unix)]
fn stop_when_told() {
    use std::os::fd::AsRawFd;
    static END: std::sync::LazyLock<(std::io::PipeReader, std::io::PipeWriter)> = std::sync::LazyLock::new(|| std::io::pipe().expect("a pipe"));
    extern "C" fn end(_n: i32) { unsafe { libc::write(END.1.as_raw_fd(), [1u8].as_ptr().cast(), 1); } }
    let _ = &*END;
    unsafe { for n in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] { libc::signal(n, end as extern "C" fn(i32) as usize); } }
    std::thread::spawn(|| { let mut b = 0u8; while unsafe { libc::read(END.0.as_raw_fd(), (&mut b as *mut u8).cast(), 1) } < 0 {} on_ui(window::quit); });
}
/// The system clipboard, on a thread of its own: another program may be slow to hand its contents over.
pub fn clip<R: Send + 'static>(f: impl FnOnce(&mut arboard::Clipboard) -> R + Send + 'static) -> std::sync::mpsc::Receiver<Option<R>> {
    static C: std::sync::Mutex<Option<arboard::Clipboard>> = std::sync::Mutex::new(None); // kept: on X11 it serves what was copied
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || { let mut c = C.lock().unwrap(); if c.is_none() { *c = arboard::Clipboard::new().ok(); } let _ = tx.send(c.as_mut().map(f)); });
    rx
}
fn clipboard_call(ch: &str, a: &[serde_json::Value]) -> Option<tv_core::util::Res<serde_json::Value>> {
    use serde_json::{json, Value};
    let wait = |r: std::sync::mpsc::Receiver<Option<Value>>| Some(Ok(r.recv_timeout(std::time::Duration::from_secs(5)).ok().flatten().unwrap_or_default()));
    match ch {
        "clipboard:write-text" => { let t = a.first().and_then(Value::as_str).unwrap_or("").to_owned(); wait(clip(move |c| { let _ = if t.is_empty() { c.clear() } else { c.set_text(t) }; Value::Null })) }
        "clipboard:read-text" => wait(clip(|c| json!(c.get_text().unwrap_or_default()))),
        "clipboard:paste-image" => wait(clip(|c| {
            // A terminal can't show a picture: it gets the path of a file with it.
            let Ok(i) = c.get_image() else { return Value::Null };
            let p = std::env::temp_dir().join(format!("terminalvibe-{}.png", tv_core::util::now_ms()));
            image::save_buffer(&p, &i.bytes, i.width as u32, i.height as u32, image::ExtendedColorType::Rgba8).map_or(Value::Null, |_| json!(p))
        })),
        _ => None,
    }
}
fn free_port() -> Option<u16> { Some(std::net::TcpListener::bind(("127.0.0.1", 0)).ok()?.local_addr().ok()?.port()) }
