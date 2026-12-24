# TerminalVibe in Rust

[TerminalVibe](https://github.com/Medamine-Bahassou/TerminalVibe) 0.9.0 without Electron and Node: the same window, the same features, with everything behind the interface rewritten in Rust. The interface itself (HTML, CSS, JavaScript) is the original's, byte for byte, shown by Chromium through [CEF](https://bitbucket.org/chromiumembedded/cef).

It reads and writes the same files (`~/.terminalvibe`), so both versions see the same workspaces, chats, profiles and settings.

**Platforms: Linux x64 and Windows x64.** macOS is not ported. For Windows, see [below](#windows).

| Program | What it is |
| --- | --- |
| `terminalvibe-desktop` | the complete app |
| `terminalvibe-native` | the native window: workspaces, tabs, splits, terminals and browser tabs. 10 MB of memory, on screen in 24 ms. See [below](#the-native-window) |
| `terminalvibe-web` | the web pages of the native window: it runs only while a page is open. A browser you have can [take its place](#your-own-browser) |
| `terminalvibe` | the command line (`new`, `create`, `list`, `attach`, `close`); as `terminalvibe mcp-tools`, the tool server for chat agents |
| `terminalvibe-server` | browser mode: open <http://localhost:6969> in any browser |

## Build

Rust 1.89 or newer, and on Debian/Ubuntu `build-essential cmake ninja-build libgtk-3-dev libnss3 libasound2-dev`.

```bash
cargo build --release -p tv-app -p tv-native -p tv-web -p tv-core --bins   # downloads CEF 152 the first time; or set CEF_PATH to a copy
scripts/package.sh                                  # release/: a folder, a .tar.gz and a .deb
```

For Windows, on the same Linux machine: `rustup target add x86_64-pc-windows-gnu`, `apt install mingw-w64 mingw-w64-tools zip unzip`, then `scripts/package-windows.sh`: a folder and a .zip in `release/`.

## Test

```bash
cargo test -p tv-core --lib
cargo test -p tv-native
scripts/test-against-original.sh ../TerminalVibe    # the original's own end-to-end tests, against the Rust programs
scripts/bench/app.py ../TerminalVibe release/TerminalVibe-0.9.0-linux-x64 5   # APPS="native" for one of them
```

## Windows

Built on Linux and tested under Wine, where the native window, the Command Prompt and browser tabs work. On a real Windows PC the native window took 19–23 MB, and about 184 MB with a page open (Task Manager). The complete app cannot be tested under Wine: Chromium's own windows stop there.

- **No Chromium sandbox.** On Windows it needs a start program from Google's own build that the available packages don't have. A page that breaks into Chromium is held back less than in the original. Use another browser for sites you don't trust.
- The programs are not signed: Windows may warn before the first start.
- Not ported: programs inside WSL in the task manager, and noticing that a command still runs in a WSL tab before it is closed.
- Not tested: PowerShell, Git Bash and WSL tabs (Wine has none of them).

## Layout

| Path | Role |
| --- | --- |
| `crates/core` | everything without a window: terminals, chats with agents, Git, usage, history, tasks, secrets, control server, phone access, browser work for agents |
| `crates/app` | the window: CEF, browser tabs, docked DevTools, menus, dialogs, clipboard |
| `crates/web` | the web pages of the native window: Chromium without a window, drawing into shared memory |
| `crates/ui` | `tv-ui`, the UI framework the native window is made with: drawing, fonts, themes and ready components, for other programs too. [Guide](crates/ui/README.md) |
| `crates/native` | the native window: layout, terminals, chats, keys, on `alacritty_terminal` and `tv-ui` |
| `ui/dist` | the original's built interface. To update it: `node scripts/build-dist.js` in the original, then copy its `dist/` here |
| `ui/preload.js` | the original's `window.electronAPI`, unchanged; `ui/bridge.js` stands in for Electron's IPC under it, `ui/webview.js` for `<webview>` |

Chromium's sandbox is on, except for root or with `--no-sandbox`. The DevTools port is closed unless you ask for it (`--remote-debugging-port=`, or `TERMINALVIBE_BROWSER_HARNESS=on`): unlike in the original, no other program on the computer can take over your browser tabs through it.

## Speed, measured

`scripts/bench/app.py`, median of 5 starts each, in a 4-CPU cloud machine without a graphics card (`FLAGS=--disable-gpu`), the programs of both in the disk cache. Not measured on a real desktop.

| | Original | Rust, complete | Rust, native |
| --- | --- | --- | --- |
| Window on screen | 149 ms | 152 ms | **24 ms** |
| Shell ready | 363 ms | 334 ms | **24 ms** |
| Prompt on screen | 451 ms | 429 ms | **24 ms** |
| CPU to start | 590 ms | 620 ms | **10 ms** |
| Key press to pixel | 8.1 ms | 8.5 ms | **1.0 ms** |
| `cat` of 200,000 lines | 288 ms | 245 ms | **218 ms** |
| CPU for that `cat` | 650 ms | 510 ms | **320 ms** |
| Memory after start | 324 MB | 351 MB | **10 MB** |
| Memory after that `cat` | 411 MB | 404 MB | **28 MB** |

About 150 ms of the `cat` is the system's own: no terminal can be faster than that. The native window still lacks a few features of the other two.

The same with browser tabs (`WEB=1`, median of 3, a page from the same computer, the original's own scroll behaviour in all three):

| | Original | Rust, complete | Rust, native |
| --- | --- | --- | --- |
| Memory with a page open | 357 MB | 389 MB | **273 MB** |
| Memory after closing the pages | 341 MB | 359 MB | **10 MB** |
| First page, Enter to picture | 555 ms | **143 ms** | 167 ms |
| Second page, Enter to picture | 556 ms | 140 ms | **47 ms** |
| Key press to pixel in a page | **3.1 ms** | 3.6 ms | 3.6 ms |
| CPU for 2 s of scrolling | **490 ms** | 800 ms | 760 ms |
| CPU with a page open, idle | 10 ms/s | 13 ms/s | **0 ms/s** |

Scrolling a page costs the native window more than the original: Chromium composes every frame in main memory, and the window copies it from there.

The start is that of the third launch and later: Chromium keeps compiled scripts from then on (`crates/app/src/ui.rs`).

Each agent chat adds a tool server: `scripts/bench/chats.py`, MB in all, without the agents themselves:

| Chats | 0 | 1 | 2 | 3 | 4 | 5 |
| --- | --- | --- | --- | --- | --- | --- |
| Original | 305 | 328 | 345 | 364 | 382 | 401 |
| Rust | 349 | 357 | 357 | 358 | 359 | 361 |

Nearly all of the memory at the start is Chromium, in both. An Electron window with nothing but this UI on the Rust backend takes about 305 MB, WebKitGTK 366 MB or more: another web engine doesn't help.

The work behind the window: opening an 11 MB chat 99 -> 25 ms, searching history 16.5 -> 1.3 ms, usage statistics 353 -> 29 ms.

## The native window

`terminalvibe-native` looks like the app and uses the same saved workspaces, theme, fonts and shortcuts. It has workspaces and folders, tabs, splits, maximizing, dragging of tabs and dividers, search, links, mouse support, the list of running programs, tooltips, and the app's menus and questions. It runs on X11 and Wayland.

**Browser tabs.** The toolbar, menus, history and find bar are drawn by the window itself; only the page comes from Chromium, in a program of its own (`terminalvibe-web`) that starts with the first page and ends five seconds after the last one is closed. A browser tab has the address field with search, back, forward, reload, zoom, find in page, history, the page's menu, spelling suggestions, the element picker, developer tools (docked or in a window), downloads to `~/Downloads`, sites' icons, and links that open in new tabs. Sign-ins and cookies are those of the complete app.

<a id="your-own-browser"></a>**Your own browser instead.** Settings › General › Browser engine offers the browsers found on the computer (Chrome, Chromium, Brave, Edge, Vivaldi) and any other program based on Chromium; Firefox can't be used. The browser runs hidden, with a profile of its own in `~/.terminalvibe/browsers`, so its bookmarks, extensions and sign-ins aren't in the tabs. It is driven through a private pipe and opens no network port. If `terminalvibe-web` isn't next to `terminalvibe-native`, an installed browser is used by itself: the one file is then enough. Missing with it: spelling suggestions, the choosers of date and color fields, and developer tools in a window of their own.

Pages are drawn by the processor, not the graphics card: that takes less memory, and the picture is needed in main memory anyway. WebGL pages (3D, some maps) don't work that way; `TERMINALVIBE_WEB_GPU=1 terminalvibe-native` turns the graphics card on. `TERMINALVIBE_WEB_LOG=1` shows what Chromium has to say.

It also has agent chats (messages, tool steps, changes, questions, permissions, queue, schedule, attachments), the threads sidebar, pull requests and issues, usage, the task manager, settings, profiles, the command palette, snippets, tab groups, floating tabs and backgrounds. There is also the panel beside a chat (files, changes, a web page) with the terminal under it, dictation, "Ask the browser", agents that work with panes and pages, secrets, streamer mode, images in terminals, phone access, live blocks in replies, and agents that only run in a terminal.

On Windows it has so far been tested only under Wine, not on a real computer by its author. The browser engine that comes with it runs there without Chromium's sandbox. Still open: some details of the settings' imports, SSH hosts and sign-ins have not been checked against the original.

Don't keep both open for long on the same profile: each saves the workspaces as it knows them, so the last one to save wins.

## Differences from the original

- Pages without a background of their own are white in browser tabs, as in any browser; the original lets the app's dark colour through.
- Chromium's own reports to Google are off, among them the question about every downloaded file (Safe Browsing). Electron doesn't have them, CEF does.
- Web pages in browser tabs can't use the camera, microphone or location: the original allows it without asking.
- Not tested: dictation with a real microphone, downloading a speech model, the folder dialog, spell-check suggestions, chats with Codex or OpenCode.
