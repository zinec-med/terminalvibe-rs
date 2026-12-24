# tv-ui

The user interface framework TerminalVibe's native app is made with. Ready components, no browser, no web page, no markup:
a window is a Rust function. It draws with the processor on Linux, and with Direct3D 11 on Windows (with the processor where there is no graphics card).

```no_run
use tv_ui::{run, Options, Ui};

fn main() {
    let (mut name, mut loud, mut greeted) = (String::new(), false, 0);
    run(Options::new("Hello").size(420.0, 260.0), move |ui: &mut Ui| {
        ui.pad(20.0, |ui| {
            ui.heading("Who is there?");
            ui.input(&mut name, "Your name");
            ui.switch("Loudly", &mut loud);
            ui.row(|ui| {
                if ui.primary("Greet") { greeted += 1; ui.toast(&format!("Hello {name}{}", if loud { "!" } else { "" }), false); }
                ui.dim(&format!("Greeted {greeted} times"));
            });
        });
    }).unwrap();
}
```

See all components at once: `cargo run --release -p tv-ui --example gallery`. Its source, `examples/gallery.rs`, shows how each is used.

## How it works

The function is run whenever something happens, and says from top to bottom what there is. A component takes what it changes
(`&mut loud`) and answers whether the user did something. There is nothing to bind, to subscribe to or to update: change your
data, and the next run shows it. While nothing happens nothing runs, and no picture is drawn.

- A component is known by the line it is called from. In a loop over things that can be sorted or removed, use `ui.each(&list, |x| key, …)` or `ui.id(key, …)`.
- Sizes are in points; the screen's scale is taken care of.
- Tab, Shift+Tab, Space, Enter, the arrows and Escape work in all of them.
- The function is run several times for a frame. Don't count on how often, and do nothing slow in it.

## Components

| | |
|---|---|
| Text | `label` `strong` `dim` `heading` `title_text` `paragraph` `coloured` `code` `link` `icon` `image` |
| Buttons | `button` `primary` `danger` `icon_button` `button_as(text, icon, Tone)` `menu(text, icon, &[Item])` |
| On or off | `switch` `switch_only` `checkbox` `radio` |
| One of many | `select` `segmented` `tabs` `slider` `item` (a line of a list or sidebar) |
| Typing | `input` `password` `search` `number` `text_area` `entry(&mut text, Entry::hint("…").icon("mail").bad(true))`; `entered()` after one: Enter was pressed in it |
| Telling | `notice` `badge` `progress` `spinner` `toast` `tip` (about the component before it) `context` (its right-click menu) |
| Layout | `row` `right` (in a row) `columns` `split` (sidebar and page) `pad` `centre` `card` `fold` `scroll` `rows` (a hundred thousand of them, if need be) `dialog` `space` `gap` `divider` `disabled` |
| Size of the next one | `ui.wide(160.0).slider(…)` `ui.fill().input(…)` |
| Everything else | `shortcut(true, "s")` `set_theme` `title` `quit` `wake(after)` |

Icons go by their [Lucide](https://lucide.dev/icons) names.

## Your own component

A size, and a function that paints. `State` says how far the mouse is over it (0 to 1), whether it is held, focused or off.

```
# use tv_ui::Ui;
fn colour_button(ui: &mut Ui, colour: u32) -> bool {
    ui.custom(44.0, 44.0, |canvas, r, look, state| {
        canvas.round(r.inset(-look.z(2.0 * state.hot)), 12.0 * look.k, colour, 1.0, 4.0);
    })
}
```

`Canvas` has rectangles, round corners, frames, rings, arcs, lines, polygons, shadows, text, icons and pictures. `Look` draws each of the
ready components at a place you give, for screens that are laid out by hand: TerminalVibe's settings are made that way.

## Themes

`Options::theme(Theme::named("dracula", true))`; `Theme::names()` lists those that come with it, and `Theme::from_json(&json, dark)` reads any other.

## Tests

`stage::Stage` runs a view without a window: press, type, scroll, look at the pixels, or save them as a PNG. See `tests/view.rs`.

## In TerminalVibe

`crates/native/src/page.rs` shows a view as a dialog of the app: implement `Page` and call `a.open_sheet(page.sheet())`.

## What it doesn't do

Screen readers are not told of anything, text is not written from right to left, and input methods for Chinese, Japanese and Korean don't show what is being composed. Windows and Linux only.
