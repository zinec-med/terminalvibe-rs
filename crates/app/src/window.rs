//! The main window: a frameless window with the UI page over the whole of it, see-through, and the browser tabs' pages
//! in a panel underneath.
use crate::util::*;
use crate::{guest, page};
use cef::{rc::*, *};
use serde_json::value::RawValue;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc as Shared;
use tv_core::{config, control, files, util::Res};

pub struct Ui { pub window: Window, pub panel: Panel, overlay: OverlayController, view: BrowserView, loaded: bool, closing: bool, grab: Option<(String, Rect)>, maximized: bool }
thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    static BROWSERS: Cell<i32> = const { Cell::new(0) }; // open pages; Chromium may only be shut down after the last one
    static GONE: Cell<bool> = const { Cell::new(false) };
}
pub fn with<R>(f: impl FnOnce(&mut Ui) -> R) -> Option<R> { UI.with(|u| u.try_borrow_mut().ok()?.as_mut().map(f)) }
/// The UI's browser, for threads that can't see the window.
pub static ID: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
pub fn browser() -> Option<Browser> { with(|u| u.view.clone()).and_then(|v| v.browser()) }
pub fn ui_frame() -> Option<Frame> { browser()?.main_frame() }
pub fn window() -> Option<Window> { with(|u| u.window.clone()) }
pub fn attention() { if let Some(w) = window() { if w.is_active() == 0 && w.is_minimized() != 0 { w.restore(); } } }
pub fn reload() { if let Some(b) = browser() { b.reload(); } }
pub fn focus_ui() { if let Some(v) = with(|u| u.view.clone()) { v.request_focus(); } }
pub fn page_opened() { BROWSERS.with(|b| b.set(b.get() + 1)); }
pub fn page_closed() { BROWSERS.with(|b| b.set(b.get() - 1)); end_if_done(); }
fn end_if_done() { if GONE.with(Cell::get) && BROWSERS.with(Cell::get) <= 0 { quit_message_loop(); } }
/// `#rrggbb` as Chromium takes it.
fn argb(c: &str) -> u32 { let h = c.trim_start_matches('#'); let h = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.to_owned() }; 0xff00_0000 | u32::from_str_radix(h.get(..6).unwrap_or("1e1e2e"), 16).unwrap_or(0x1e1e2e) }

/// Close without asking.
#[cfg(unix)]
pub fn quit() { with(|u| { u.closing = true; u.window.clone() }).map(|w| w.close()); }
pub fn open() { window_create_top_level(Some(&mut Frame_::new())); }

wrap_panel_delegate! { struct Plain {} impl ViewDelegate {} impl PanelDelegate {} }
wrap_window_delegate! { struct Frame_ {} impl ViewDelegate {
    fn minimum_size(&self, _v: Option<&mut View>) -> Size { Size { width: 600, height: 400 } }
} impl PanelDelegate {} impl WindowDelegate {
    fn on_window_created(&self, w: Option<&mut Window>) {
        let Some(w) = w else { return };
        w.set_title(Some(&s("TerminalVibe")));
        if let Some(mut i) = image_create() { if i.add_png(1.0, Some(include_bytes!("../../../ui/icon.png"))) != 0 { w.set_window_icon(Some(&mut i)); w.set_window_app_icon(Some(&mut i)); } }
        let bg = argb(&config::boot_bg());
        w.set_background_color(bg);
        w.set_to_fill_layout();
        let Some(panel) = panel_create(Some(&mut Plain::new())) else { return };
        panel.set_background_color(bg);
        w.add_child_view(Some(&mut View::from(&panel)));
        let settings = BrowserSettings { background_color: 0, ..Default::default() };
        let Some(view) = browser_view_create(Some(&mut UiClient::new()), Some(&s(&crate::ui::url())), Some(&settings), None, None, Some(&mut UiView::new())) else { return };
        let Some(overlay) = w.add_overlay_view(Some(&mut View::from(&view)), DockingMode::CUSTOM, 1) else { return };
        let b = w.bounds();
        overlay.set_bounds(Some(&Rect { x: 0, y: 0, width: b.width, height: b.height }));
        overlay.set_visible(1);
        UI.with(|u| *u.borrow_mut() = Some(Ui { window: w.clone(), panel, overlay, view: view.clone(), loaded: false, closing: false, grab: None, maximized: false }));
        w.show();
        view.request_focus();
    }
    fn on_window_bounds_changed(&self, w: Option<&mut Window>, b: Option<&Rect>) {
        let (Some(w), Some(b)) = (w, b) else { return };
        let on = w.is_maximized() != 0;
        if with(|u| { u.overlay.set_bounds(Some(&Rect { x: 0, y: 0, width: b.width, height: b.height })); std::mem::replace(&mut u.maximized, on) != on }) == Some(true) { page::emit("tv:maximized", &on.to_string()); }
        guest::rearrange();
    }
    // The page asks about running work first; it answers with app:close-confirmed.
    fn can_close(&self, _w: Option<&mut Window>) -> i32 {
        if with(|u| u.closing || !u.loaded).unwrap_or(true) { return 1; }
        page::emit("app:confirm-close", "null");
        0
    }
    fn on_window_destroyed(&self, _w: Option<&mut Window>) {
        guest::destroy_all();
        control::page_loading();
        UI.with(|u| u.borrow_mut().take());
        GONE.with(|g| g.set(true));
        end_if_done();
    }
    fn initial_bounds(&self, _w: Option<&mut Window>) -> Rect {
        let a = display_get_primary().map(|d| d.work_area()).unwrap_or(Rect { x: 0, y: 0, width: 1200, height: 684 });
        let (w, h) = (1200.min(a.width), 684.min(a.height));
        Rect { x: a.x + (a.width - w) / 2, y: a.y + (a.height - h) / 2, width: w, height: h }
    }
    fn can_resize(&self, _w: Option<&mut Window>) -> i32 { 1 }
    fn can_maximize(&self, _w: Option<&mut Window>) -> i32 { 1 }
    fn can_minimize(&self, _w: Option<&mut Window>) -> i32 { 1 }
    fn is_frameless(&self, _w: Option<&mut Window>) -> i32 { 1 }
    fn window_runtime_style(&self) -> RuntimeStyle { RuntimeStyle::ALLOY }
} }

/// A key the user typed while an agent has the page: it is for the app.
pub fn type_to_ui(e: KeyEvent) {
    focus_ui();
    let Some(h) = browser().and_then(|b| b.host()) else { return };
    later(0, move || {
        h.send_key_event(Some(&e));
        if e.type_ == KeyEventType::RAWKEYDOWN && e.character >= 32 && e.modifiers & (CTRL | ALT | META) == 0 { h.send_key_event(Some(&KeyEvent { type_: KeyEventType::CHAR, windows_key_code: e.character.into(), ..e })); }
    });
}
/// Paint nothing where the UI paints nothing. A debugger that was attached to the UI takes this back when it leaves,
/// and the UI would cover the browser tabs, so it is said again while there are any.
pub fn clear() { if let Some(h) = browser().and_then(|b| b.host()) { guest::tell_page(&h, "Emulation.setDefaultBackgroundColorOverride", &json!({ "color": { "r": 0, "g": 0, "b": 0, "a": 0 } })); } }
wrap_browser_view_delegate! { struct UiView {} impl ViewDelegate {} impl BrowserViewDelegate {
    fn browser_runtime_style(&self) -> RuntimeStyle { RuntimeStyle::ALLOY }
    fn on_browser_created(&self, _v: Option<&mut BrowserView>, _b: Option<&mut Browser>) {
        clear();
    }
} }
wrap_client! { struct UiClient; impl Client {
    fn life_span_handler(&self) -> Option<LifeSpanHandler> { Some(UiLife::new()) }
    fn load_handler(&self) -> Option<LoadHandler> { Some(UiLoad::new()) }
    fn request_handler(&self) -> Option<RequestHandler> { Some(UiRequests::new()) }
    fn drag_handler(&self) -> Option<DragHandler> { Some(UiDrag::new()) }
    fn permission_handler(&self) -> Option<PermissionHandler> { Some(UiPermits::new()) }
    fn keyboard_handler(&self) -> Option<KeyboardHandler> { Some(UiKeys::new()) }
    fn context_menu_handler(&self) -> Option<ContextMenuHandler> { Some(UiMenu::new()) }
    fn on_process_message_received(&self, b: Option<&mut Browser>, f: Option<&mut Frame>, _from: ProcessId, m: Option<&mut ProcessMessage>) -> i32 { page::received(b, f, m).into() }
} }
wrap_permission_handler! { struct UiPermits; impl PermissionHandler {
    // Dictation records with the microphone. This client shows nothing but the UI.
    fn on_request_media_access_permission(&self, _b: Option<&mut Browser>, _f: Option<&mut Frame>, from: Option<&CefString>, what: u32, c: Option<&mut MediaAccessCallback>) -> i32 {
        let Some(c) = c.filter(|_| crate::ui::is_ours(&given(from))) else { return 0 };
        c.cont(what);
        1
    }
} }
wrap_life_span_handler! { struct UiLife; impl LifeSpanHandler {
    fn on_after_created(&self, b: Option<&mut Browser>) { if let Some(b) = b { crate::keep_quiet(b); ID.store(b.identifier(), std::sync::atomic::Ordering::SeqCst); } page_opened(); }
    fn on_before_close(&self, _b: Option<&mut Browser>) { page_closed(); }
    fn on_before_popup(&self, _b: Option<&mut Browser>, _f: Option<&mut Frame>, _id: i32, url: Option<&CefString>, _n: Option<&CefString>, _d: WindowOpenDisposition, _g: i32, _p: Option<&PopupFeatures>, _w: Option<&mut WindowInfo>, _c: Option<&mut Option<Client>>, _s: Option<&mut BrowserSettings>, _e: Option<&mut Option<DictionaryValue>>, _j: Option<&mut i32>) -> i32 { files::open_external(&json!(given(url))); 1 }
} }
wrap_load_handler! { struct UiLoad; impl LoadHandler {
    fn on_load_start(&self, _b: Option<&mut Browser>, f: Option<&mut Frame>, _t: TransitionType) {
        if !f.is_some_and(|f| f.is_main() != 0) { return; }
        with(|u| u.loaded = false);
        control::page_loading();
        guest::destroy_all(); // the page that held them is gone
    }
    fn on_load_end(&self, _b: Option<&mut Browser>, f: Option<&mut Frame>, _code: i32) {
        if !f.is_some_and(|f| f.is_main() != 0) { return; }
        with(|u| u.loaded = true);
        control::page_loaded();
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| { std::thread::spawn(|| { tv_core::mobile::start(); tv_core::skills::sync(); }); });
        later(2500, page::trim); // what the start took and no longer needs
    }
} }
wrap_request_handler! { struct UiRequests; impl RequestHandler {
    // The window only ever shows the UI: a link out of it opens in the user's browser.
    fn on_before_browse(&self, _b: Option<&mut Browser>, f: Option<&mut Frame>, r: Option<&mut Request>, _gesture: i32, _redirect: i32) -> i32 {
        let (Some(f), Some(r)) = (f, r) else { return 0 };
        let u = text(r.url());
        if f.is_main() == 0 || page::is_ui(&u) { return 0; }
        files::open_external(&json!(u));
        1
    }
    fn on_render_process_terminated(&self, _b: Option<&mut Browser>, _s: TerminationStatus, _c: i32, e: Option<&CefString>) { eprintln!("[window] the UI's process ended: {}", given(e)); page::reset(); later(300, reload); }
} }
wrap_drag_handler! { struct UiDrag; impl DragHandler {
    fn on_drag_enter(&self, _b: Option<&mut Browser>, d: Option<&mut DragData>, _m: DragOperationsMask) -> i32 {
        let mut l = CefStringList::new();
        if d.is_some_and(|d| d.is_file() != 0 && d.file_paths(Some(&mut l)) != 0) { page::emit("tv:dragged", &json!(l.into_iter().collect::<Vec<_>>()).to_string()); }
        0
    }
} }
pub const SHIFT: u32 = 1 << 1; pub const CTRL: u32 = 1 << 2; pub const ALT: u32 = 1 << 3; pub const META: u32 = 1 << 7;
pub fn is_devtools_key(e: &KeyEvent) -> bool { e.windows_key_code == 0x7b || (e.windows_key_code == 0x49 && e.modifiers & CTRL != 0 && e.modifiers & SHIFT != 0) }
wrap_keyboard_handler! { struct UiKeys; impl KeyboardHandler {
    fn on_pre_key_event(&self, b: Option<&mut Browser>, e: Option<&KeyEvent>, _os: Option<&mut crate::os::Event>, _s: Option<&mut i32>) -> i32 {
        let (Some(h), Some(e)) = (b.and_then(|b| b.host()), e) else { return 0 };
        if e.type_ != KeyEventType::RAWKEYDOWN || !is_devtools_key(e) { return 0; }
        if h.has_dev_tools() != 0 { h.close_dev_tools(); } else { h.show_dev_tools(None, None, None, None); }
        1
    }
} }
wrap_context_menu_handler! { struct UiMenu; impl ContextMenuHandler {
    // Only the chat's message field has a menu of the window's: spelling and editing. The rest of the UI draws its own.
    fn on_before_context_menu(&self, b: Option<&mut Browser>, f: Option<&mut Frame>, p: Option<&mut ContextMenuParams>, m: Option<&mut MenuModel>) {
        if let Some(m) = m { m.clear(); }
        let (Some(b), Some(f), Some(p)) = (b, f, p) else { return };
        if p.is_editable() == 0 { return; }
        let mut l = CefStringList::new();
        p.dictionary_suggestions(Some(&mut l));
        let word = text(p.misspelled_word());
        let can = |f: u32| p.edit_state_flags().as_ref().0 as u32 & f != 0;
        let mut items: Vec<Item> = vec![];
        if !word.is_empty() {
            for w in l { let h = b.host(); items.push(Item::new(&w.clone(), move || if let Some(h) = &h { h.replace_misspelling(Some(&s(&w))); })); }
            let h = b.host();
            items.push(Item::new("Add to dictionary", move || if let Some(h) = &h { h.add_word_to_dictionary(Some(&s(&word))); }));
            items.push(Item::Line);
        }
        let act = |f: &Frame, g: fn(&Frame)| { let f = f.clone(); move || g(&f) };
        items.push(Item::new("Cut", act(f, |f| f.cut())).enabled(can(edit::CAN_CUT)));
        items.push(Item::new("Copy", act(f, |f| f.copy())).enabled(can(edit::CAN_COPY)));
        items.push(Item::new("Paste", act(f, |f| f.paste())).enabled(can(edit::CAN_PASTE)));
        items.push(Item::Line);
        items.push(Item::new("Select All", act(f, |f| f.select_all())).enabled(can(edit::CAN_SELECT_ALL)));
        let at = (p.xcoord(), p.ycoord());
        let shown = Shared::new(RefCell::new(Some(items)));
        let ask = format!("!!document.elementFromPoint({},{})?.closest('#sbr-thread-input-links')", at.0, at.1);
        guest::evaluate(b, &ask, Box::new(move |v| if v == Ok(json!(true)) { if let Some(i) = shown.borrow_mut().take() { popup(i, at, || {}); } }));
    }
} }

// ── Native menus ──
pub enum Item { Line, Do { label: String, on: bool, checked: Option<bool>, key: String, act: Box<dyn FnOnce()> }, More(String, Vec<Item>) }
impl Item {
    pub fn new(label: &str, act: impl FnOnce() + 'static) -> Item { Item::Do { label: label.into(), on: true, checked: None, key: String::new(), act: Box::new(act) } }
    pub fn enabled(mut self, v: bool) -> Item { if let Item::Do { on, .. } = &mut self { *on = v; } self }
    pub fn keys(mut self, v: &str) -> Item { if let Item::Do { key, .. } = &mut self { *key = v.into(); } self }
}
type Acts = Shared<RefCell<Vec<Option<Box<dyn FnOnce()>>>>>;
wrap_menu_model_delegate! { struct Chosen { acts: Acts, closed: Shared<RefCell<Option<Box<dyn FnOnce()>>>> } impl MenuModelDelegate {
    fn execute_command(&self, _m: Option<&mut MenuModel>, id: i32, _f: EventFlags) { let a = self.acts.borrow_mut().get_mut((id - 100) as usize).and_then(Option::take); if let Some(a) = a { a(); } }
    fn menu_closed(&self, _m: Option<&mut MenuModel>) { let c = self.closed.clone(); later(100, move || { let f = c.borrow_mut().take(); if let Some(f) = f { f(); } }); } // the click may come after
} }
/// Show a menu at a point of the window; `closed` runs once it is gone, after what was chosen.
pub fn popup(items: Vec<Item>, at: (i32, i32), closed: impl FnOnce() + 'static) {
    let acts: Acts = Default::default();
    fn fill(m: &MenuModel, items: Vec<Item>, acts: &Acts) {
        for i in items {
            let id = 100 + acts.borrow().len() as i32;
            match i {
                Item::Line => { m.add_separator(); }
                Item::More(label, l) => { acts.borrow_mut().push(None); if let Some(sub) = m.add_sub_menu(id, Some(&s(&label))) { fill(&sub, l, acts); } }
                Item::Do { label, on, checked, key, act } => {
                    let label = s(&label.replace('&', "&&"));
                    if let Some(c) = checked { m.add_check_item(id, Some(&label)); m.set_checked(id, c.into()); } else { m.add_item(id, Some(&label)); }
                    m.set_enabled(id, on.into());
                    let parts: Vec<&str> = key.split('+').collect();
                    let has = |n: &[&str]| parts.iter().any(|p| n.contains(p)) as i32;
                    if let Some(code) = parts.last().and_then(|k| key_code(k)) { m.set_accelerator(id, code, has(&["Shift"]), has(&["Ctrl", "Control", "CmdOrCtrl"]), has(&["Alt"])); }
                    acts.borrow_mut().push(Some(act));
                }
            }
        }
    }
    let Some(w) = window() else { return closed() };
    let Some(mut m) = menu_model_create(Some(&mut Chosen::new(acts.clone(), Shared::new(RefCell::new(Some(Box::new(closed))))))) else { return };
    fill(&m, items, &acts);
    let o = w.client_area_bounds_in_screen();
    w.show_menu(Some(&mut m), Some(&Point { x: o.x + at.0, y: o.y + at.1 }), MenuAnchorPosition::TOPLEFT);
}
fn key_code(k: &str) -> Option<i32> {
    let c = k.chars().next()?;
    match k { _ if k.len() == 1 && c.is_ascii_alphanumeric() => Some(c.to_ascii_uppercase() as i32), "Enter" | "Return" => Some(13), "Delete" => Some(46), "Backspace" => Some(8), "Tab" => Some(9), "Escape" | "Esc" => Some(27), _ => k.strip_prefix('F').and_then(|n| n.parse::<i32>().ok()).filter(|n| (1..=24).contains(n)).map(|n| 111 + n) }
}
fn items_of(v: &Value, answer: &Shared<dyn Fn(Value)>) -> Vec<Item> {
    v.as_array().into_iter().flatten().map(|i| {
        let label = i["label"].as_str().unwrap_or("").to_owned();
        if i["type"] == "separator" { return Item::Line; }
        if i["submenu"].is_array() { return Item::More(label, items_of(&i["submenu"], answer)); }
        let (id, a) = (i["id"].clone(), answer.clone());
        Item::Do { label, on: true, checked: (i["checked"] == true).then_some(true), key: i["accelerator"].as_str().filter(|k| k.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'+')).unwrap_or("").into(), act: Box::new(move || a(id)) }
    }).collect()
}

// ── Folder picker ──
wrap_run_file_dialog_callback! { struct Picked { id: u64 } impl RunFileDialogCallback {
    fn on_file_dialog_dismissed(&self, l: Option<&mut CefStringList>) { let p = l.and_then(|l| std::mem::take(l).into_iter().next()).filter(|p| !p.is_empty()); page::answer(self.id, Ok(json!(p).to_string())); }
} }

fn frame_call(a: &[Value]) {
    let n = |i: usize| a.get(i).and_then(Value::as_f64).unwrap_or(0.0) as i32;
    let Some(w) = window() else { return };
    match a.first().and_then(Value::as_str).unwrap_or("") {
        "minimize" => w.minimize(),
        "maximize" => if w.is_maximized() != 0 { w.restore() } else { w.maximize() },
        "close" => w.close(),
        "grab" => {
            if w.is_maximized() != 0 { w.restore(); }
            let b = w.bounds();
            with(|u| u.grab = Some((a.get(1).and_then(Value::as_str).unwrap_or("").into(), b)));
        }
        "drag" => {
            let Some((edge, b)) = with(|u| u.grab.clone()).flatten() else { return };
            let (dx, dy, mut r) = (n(1), n(2), b.clone());
            if edge.is_empty() { r.x += dx; r.y += dy; }
            if edge.contains('e') { r.width = (b.width + dx).max(600); }
            if edge.contains('s') { r.height = (b.height + dy).max(400); }
            if edge.contains('w') { r.width = (b.width - dx).max(600); r.x = b.x + b.width - r.width; }
            if edge.contains('n') { r.height = (b.height - dy).max(400); r.y = b.y + b.height - r.height; }
            w.set_bounds(Some(&r));
        }
        _ => {}
    }
}
/// What the page asks of the window. None: not the window's. Some(None): answered later.
pub fn call(ch: &str, a: &[Box<RawValue>], id: Option<u64>) -> Option<Option<Res<Value>>> {
    if !(ch.starts_with("tv:") || ch.starts_with("app:") || ch.starts_with("settings:") || ch.starts_with("browser:") || ["window:focus", "context-menu:popup", "dialog:openDirectory", "memory:trim"].contains(&ch)) { return None; }
    let a: Vec<Value> = a.iter().map(|v| serde_json::from_str(v.get()).unwrap_or_default()).collect();
    let arg = |i: usize| a.get(i).cloned().unwrap_or_default();
    let done = Some(Some(Ok(Value::Null)));
    match ch {
        "tv:window" => frame_call(&a),
        "tv:guest" => guest::call(&a),
        "tv:cdp" => { let (g, m) = (arg(0).as_i64().unwrap_or(0) as i32, arg(1)); guest::cdp(g, m.as_str().unwrap_or(""), &arg(2), Box::new(move |r| if let Some(id) = id { page::answer(id, r.map(|v| v.to_string())); })); return Some(None); }
        "window:focus" => if let Some(w) = window() { if w.is_minimized() != 0 { w.restore(); } w.show(); w.activate(); },
        "app:close-confirmed" => { with(|u| u.closing = true); if let Some(w) = window() { w.close(); } }
        "settings:changed" => page::emit("settings:changed", "null"),
        "settings:open" | "settings:close" => {} // the UI shows its settings in this window
        "memory:trim" => if let Some(h) = browser().and_then(|b| b.host()) { guest::tell_page(&h, "HeapProfiler.collectGarbage", &json!({})); later(1000, page::trim); },
        "context-menu:popup" => {
            let Some(id) = id else { return done };
            let said = Shared::new(Cell::new(false));
            let answer: Shared<dyn Fn(Value)> = Shared::new(move |v: Value| if !said.replace(true) { page::answer(id, Ok(v.to_string())) });
            let at = arg(1);
            let n = |k: &str| at[k].as_f64().unwrap_or(0.0) as i32;
            let items = items_of(&arg(0), &answer);
            popup(items, (n("x"), n("y")), move || answer(Value::Null));
            return Some(None);
        }
        "dialog:openDirectory" => {
            let (Some(id), Some(h)) = (id, browser().and_then(|b| b.host())) else { return done };
            let from = arg(0).as_str().map(|p| tv_core::util::expand_home(p.trim().trim_matches(['"', '\'']))).filter(|p| p.is_dir()).unwrap_or_else(tv_core::util::home);
            h.run_file_dialog(FileDialogMode::OPEN_FOLDER, None, Some(&s(&from.to_string_lossy())), None, Some(&mut Picked::new(id)));
            return Some(None);
        }
        _ => return guest::browser_call(ch, &a, id),
    }
    done
}
