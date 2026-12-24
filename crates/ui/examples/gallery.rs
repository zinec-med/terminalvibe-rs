//! Every component of tv-ui in one window: `cargo run --release -p tv-ui --example gallery`.
//! With `--shot DIR` it opens no window, and writes a picture of each page.
#![cfg_attr(windows, windows_subsystem = "windows")]
use tv_ui::{run, Entry, Item, Options, Theme, Tone, Ui};

const PAGES: [(&str, &str); 6] = [("mouse-pointer-click", "Buttons"), ("text-cursor-input", "Fields"), ("list-checks", "Choices"), ("list", "Lists"), ("bell", "Messages"), ("palette", "Themes")];
struct Gallery {
    page: usize, find: String, presses: u32, name: String, email: String, pass: String, note: String, number: f64, wifi: bool, sync: bool, mail: bool, size: usize, shell: usize, view: usize, tab: usize, volume: f32, files: Vec<String>, chosen: usize, ask: bool, rename: Option<(usize, String)>, theme: usize, dark: bool, done: f32,
}
impl Default for Gallery {
    fn default() -> Self {
        Gallery { page: 0, find: String::new(), presses: 0, name: "Terminal".into(), email: "not an address".into(), pass: "secret".into(), note: "Several lines, which wrap where the field ends.\n\nEnter makes a new one.".into(), number: 14.0, wifi: true, sync: false, mail: true, size: 1, shell: 0, view: 0, tab: 0, volume: 0.6, files: ["Cargo.toml", "README.md", "build.rs", "main.rs", "theme.rs"].map(String::from).into(), chosen: 1, ask: false, rename: None, theme: Theme::names().iter().position(|n| *n == "graphite").unwrap_or(0), dark: true, done: 0.35 }
    }
}
impl Gallery {
    fn view(&mut self, ui: &mut Ui) {
        ui.split(200.0, |ui, side| if side == 0 { ui.pad(10.0, |ui| self.side(ui)) } else { ui.scroll(None, |ui| ui.pad(24.0, |ui| ui.centre(680.0, |ui| self.main(ui)))) });
        let mut open = self.ask;
        ui.dialog(&mut open, "Delete the file?", 380.0, |ui| {
            let name = self.files.get(self.chosen).cloned().unwrap_or_default(); ui.paragraph(&format!("“{name}” goes from the list. This is only an example: nothing is deleted.")); ui.space(6.0);
            ui.row(|ui| ui.right(|ui| { if ui.button("Cancel") { self.ask = false; } if ui.danger("Delete") { self.ask = false; self.files.retain(|f| *f != name); self.chosen = 0; ui.toast(&format!("{name} is gone"), false); } }));
        });
        self.ask &= open; let mut open = self.rename.is_some();
        ui.dialog(&mut open, "Rename", 340.0, |ui| if let Some((i, name)) = &mut self.rename { let i = *i; ui.input(name, "Name"); let enter = ui.entered(); let ok = !name.trim().is_empty(); let name = name.clone(); ui.row(|ui| ui.right(|ui| ui.disabled(!ok, |ui| if ui.primary("Rename") || enter && ok { self.files[i] = name; self.rename = None; }))); });
        if !open { self.rename = None; }
    }
    fn side(&mut self, ui: &mut Ui) {
        ui.gap(3.0); ui.search(&mut self.find, "Search"); ui.space(6.0);
        for (i, (icon, name)) in PAGES.iter().enumerate() { if Ui::matches(name, &self.find) && ui.item(icon, name, "", self.page == i) { self.page = i; } }
    }
    fn main(&mut self, ui: &mut Ui) {
        ui.title_text(PAGES[self.page].1); ui.space(4.0);
        match self.page {
            0 => {
                ui.card(|ui| { ui.heading("What a button is for"); ui.row(|ui| { if ui.primary("Save") { self.presses += 1; } if ui.button("Open") { self.presses += 1; } if ui.button_as("New file", "plus", Tone::Plain) { self.presses += 1; } if ui.danger("Delete") { self.presses += 1; } if ui.button_as("Skip", "", Tone::Ghost) { self.presses += 1; } });
                    ui.row(|ui| { ui.dim(&format!("Pressed {} times. Tab and Space work too.", self.presses)); if self.presses > 0 { if ui.link("Reset") { self.presses = 0; } } }); });
                ui.card(|ui| { ui.heading("Icons, menus, and what can't be used now"); ui.row(|ui| { ui.icon_button("copy"); ui.tip("Copy"); ui.icon_button("gear"); ui.tip("Settings");
                    let l = [Item::new("Rename").icon("pencil").keys("F2"), Item::new("Copy").icon("copy").keys("Ctrl+C"), Item::new("Move").icon("folder").off(true), Item::line(), Item::new("Delete").icon("trash").danger()]; if let Some(n) = ui.menu("More", "caret-down", &l) { ui.toast(&format!("{} was chosen", l[n].label), false); }
                    ui.disabled(true, |ui| { ui.primary("Save"); ui.button("Open"); }); }); });
            }
            1 => {
                ui.columns(&[1.0, 1.0], |ui, i| if i == 0 { ui.strong("Name"); ui.input(&mut self.name, "What it is called"); } else { ui.strong("Email"); let bad = !self.email.is_empty() && !self.email.contains('@'); ui.entry(&mut self.email, Entry::hint("you@example.com").icon("mail").bad(bad)); if bad { let c = ui.look.t.error; ui.coloured("There is no @ in it.", c); } });
                ui.columns(&[1.0, 1.0], |ui, i| if i == 0 { ui.strong("Password"); ui.password(&mut self.pass, "Password"); } else { ui.strong("Letter size"); ui.number(&mut self.number, 8.0, 32.0, 0.5); }); ui.strong("Note"); ui.text_area(&mut self.note, "Write something", 5); ui.dim("The mouse, Shift and the arrows mark text; Ctrl+C, X, V, Z, Y and A do what they do everywhere.");
            }
            2 => {
                ui.card(|ui| { ui.switch("Wireless", &mut self.wifi); ui.divider(); ui.disabled(!self.wifi, |ui| { ui.switch("Synchronise in the background", &mut self.sync); }); ui.divider(); ui.row(|ui| { ui.label("Volume"); ui.right(|ui| { ui.dim(&format!("{:.0} %", self.volume * 100.0)); ui.wide(160.0).slider(&mut self.volume, 0.0, 1.0, 0.05); }); });
                    ui.divider(); ui.row(|ui| { ui.label("Shell"); ui.right(|ui| { ui.select(&mut self.shell, &["PowerShell", "Command Prompt", "Git Bash", "Ubuntu"]); }); }); });
                ui.columns(&[1.0, 1.0], |ui, i| if i == 0 { ui.strong("Letters"); ui.radio("Small", &mut self.size, 0); ui.radio("Medium", &mut self.size, 1); ui.radio("Large", &mut self.size, 2); } else { ui.strong("Tell me by"); ui.checkbox("Mail", &mut self.mail); let mut never = false; ui.disabled(true, |ui| { ui.checkbox("Letter", &mut never); }); });
                ui.segmented(&mut self.view, &["List", "Grid", "Columns"]); ui.tabs(&mut self.tab, &["Overview", "Changes", "History"]); ui.dim(["All of it at a glance.", "What is new.", "What was."][self.tab]);
            }
            3 => {
                ui.strong("Files"); ui.dim("The right mouse button brings up a menu."); let l = self.files.clone();
                ui.card(|ui| { ui.gap(2.0); ui.each(&l, |f| f.clone(), |ui, i, f| { if ui.item("file-text", f, "", self.chosen == i) { self.chosen = i; } match ui.context(&[Item::new("Rename").icon("pencil"), Item::line(), Item::new("Delete").icon("trash").danger()]) { Some(0) => self.rename = Some((i, f.clone())), Some(_) => { self.chosen = i; self.ask = true; } None => {} } }); });
                ui.fold("A hundred thousand rows", true, |ui| ui.rows(100_000, 30.0, Some(210.0), |ui, i| { ui.item("hash", &format!("Row {}", i + 1), &format!("{} KB", i * 7 % 991), false); }));
            }
            4 => {
                ui.notice("Everything is saved.", Tone::Good); ui.notice("This takes a while. You can go on working, and will be told when it is done.", Tone::Plain); ui.notice("The disk is nearly full.", Tone::Warn); ui.notice("The server didn't answer.", Tone::Danger);
                ui.row(|ui| { ui.badge("New", Tone::Primary); ui.badge("Done", Tone::Good); ui.badge("Waiting", Tone::Warn); ui.badge("Failed", Tone::Danger); ui.badge("Draft", Tone::Plain); ui.space(8.0); ui.spinner(); ui.dim("Working"); }); ui.progress(self.done, Tone::Plain);
                ui.row(|ui| { if ui.button("A bit further") { self.done = if self.done >= 1.0 { 0.0 } else { self.done + 0.13 }; } if ui.button("Show a message") { ui.toast("Saved to notes.txt", false); } if ui.button("Show an error") { ui.toast("That didn't work", true); } if ui.button("Ask") { self.ask = true; } });
                ui.code("let mut on = true;\nui.switch(\"Wireless\", &mut on);");
            }
            _ => {
                let names = Theme::names(); let mut hit = false; ui.row(|ui| { hit |= ui.select(&mut self.theme, &names); hit |= ui.button_as(if self.dark { "Dark" } else { "Light" }, if self.dark { "moon" } else { "sun" }, Tone::Plain) && { self.dark = !self.dark; true }; }); if hit { ui.set_theme(Theme::named(names[self.theme], self.dark)); }
                let t = ui.look.t.clone(); ui.row(|ui| { ui.gap(6.0); for c in t.palette.iter().take(8).chain([&t.accent]) { let c = *c; ui.custom(44.0, 44.0, |cv, r, l, s| cv.round(r.inset(-(s.hot * 2.0 * l.k) as i32), 12.0 * l.k, c, 1.0, 4.0)); ui.tip(&format!("#{c:06x}")); } }); ui.paragraph("These squares are a component of the example's own: a size, and a function that paints it. Themes are the ones TerminalVibe has, and any other can be read from JSON.");
            }
        }
    }
}
fn main() {
    let mut g = Gallery::default(); let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--shot") {
        let dir = std::path::PathBuf::from(args.get(i + 1).map_or(".", |s| s)); for (light, tail) in [(false, ""), (true, "-light")] { for (p, (_, name)) in PAGES.iter().enumerate() { let mut g = Gallery { page: p, dark: !light, ..Default::default() }; let mut s = tv_ui::stage::Stage::new(1840, 1240, 2.0, move |ui: &mut Ui| g.view(ui)); if light { s.look.t = Theme::named("graphite", false); } s.rest(); s.save(&dir.join(format!("{}{tail}.png", name.to_lowercase()))).unwrap(); } } return;
    }
    let o = Options::new("tv-ui gallery").size(920.0, 620.0).gpu(!args.iter().any(|a| a == "--no-gpu")); if let Err(e) = run(o, move |ui| g.view(ui)) { eprintln!("{e}"); }
}
