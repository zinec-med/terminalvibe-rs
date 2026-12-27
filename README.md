<a id="top"></a>

<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/hero-dark.webp">
  <img src="assets/readme/hero-light.webp" alt="The TerminalVibe logo over its window: a chat with a coding agent, a preview of the page, the dev server and the list of threads">
</picture>

**A desktop workspace for terminals, coding agents and the apps you build.**<br>
[TerminalVibe](https://github.com/Medamine-Bahassou/TerminalVibe), rewritten in Rust: the same look, the same features, no Electron and no Node.

[**Download**](../../releases) · [Features](#features) · [Themes](#themes) · [Shortcuts](#keyboard-shortcuts) · [Speed](#speed-measured) · [Build](#build)

Windows x64 · Linux x64 · macOS 11 or newer

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/speed-dark.webp">
  <img src="assets/readme/speed-light.webp" alt="38 ms to a window with a shell, the original takes 202 and 490. 1.3 ms from key press to pixel, the original 9.4. 29 MB of memory after the start, the original 278. No processor time when idle, the original 20 ms per second">
</picture>

<sub>The native window, median of three starts on a 4-CPU cloud machine without a graphics card. With a web page open it runs a whole Chromium too, and then takes more memory than the original: [all numbers](#speed-measured), also those where the original wins.</sub>

</div>

It keeps an agent's chat, a shell and the page you are building in one window, a layout for each project. Everything is stored on your computer, in the same files as the original (`~/.terminalvibe`), so both versions see the same workspaces, chats, profiles and settings. There is no telemetry and no cloud of its own: agents use their own command line programs and accounts.

> [!NOTE]
> It also has [much that the original doesn’t](FEATURES.md): ideas from tmux, Claude Code desktop, Codex and T3 Code.

## Features

### Chat with coding agents

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/chat-dark.webp">
  <img src="assets/readme/chat-light.webp" alt="A finished turn of an agent with its steps, the model picker, and a question of the agent">
</picture>

- **Pick the agent for each turn**: Claude Code, Codex, Antigravity CLI, OpenCode, or another one from the ACP registry, with the login you already have. Choose model, effort and what it may do; change the agent in the middle of a thread and it is told what was said so far. Cursor, Copilot, Amp, Qwen and Aider run in a terminal.
- **Follow the work**: tool calls and details open in place. Answer questions and permission requests in the chat, steer or stop a turn.
- **Give it what it needs**: images, files, a quoted part of a reply, another thread, `@` for files, `$` for skills, `/` for commands. Dictate with a speech model that works offline.
- **Have answers read aloud**, offline: with NeuTTS Mini 1 (downloaded from the app with your own Hugging Face account), eSpeak NG, Speech Dispatcher, or the voice of Windows or macOS. Choose, hear and delete voices in *Settings → Threads*.
- **Replies you can use**: charts, forms, pickers, tables and buttons ([OpenUI](https://github.com/thesysdev/openui)), diagrams and formulas, right in the chat. A form's button sends your answers back.
- **Subagents** have a row of their own that opens as a thread.

### Threads, queue and schedule

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/threads-dark.webp">
  <img src="assets/readme/threads-light.webp" alt="The threads sidebar beside a workspace, and the window that schedules a message">
</picture>

- Threads of all projects in one sidebar, active and settled, with search, a project filter and the state of each. Drag one into a pane.
- Queue the next message with `Ctrl+Enter`, or send it later with `Alt+Enter`: after a countdown or at a time of day.
- Fork a thread from any reply, find in it with `Ctrl+F`, hand it to another agent.

### Review what changed

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/review-dark.webp">
  <img src="assets/readme/review-light.webp" alt="An agent’s changes as a diff beside the chat, and a side chat">
</picture>

- Each turn's files as a diff beside the chat; comment on a line to send it back. Undo the last turn in a Git project.
- **Side chats** (`/btw`) ask something without disturbing the thread.
- Branch, commit, push, pull and open a pull request from the thread's panel. Run scripts of `package.json`, open the project in your editor.
- Files, changes, a web page or a side chat share the panel next to the chat, with a terminal below.

### Pull requests and issues

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/github-dark.webp">
  <img src="assets/readme/github-light.webp" alt="Open pull requests with labels and checks, and the list of issues">
</picture>

All repositories of your threads in one list: search by text or label, filter by state, sort, and open one in a tab.

### Terminals, splits and workspaces

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/terminals-dark.webp">
  <img src="assets/readme/terminals-light.webp" alt="Neovim, a Git log and a test run in split panes, with the command palette over them">
</picture>

- A workspace for each project, with a name, color, icon, folder and pin. Split any way, mix terminals, chats and web pages, drag tabs between panes and workspaces, group them, let them float, maximize one.
- Type into several terminals at once, copy with the keyboard, spread or rotate panes, and keep programs running while the app is closed.
- Shells with a long searchable scrollback, zoom per tab, links, Unicode, mouse support and images (SIXEL, iTerm2). Shell picker with PowerShell, Git Bash and WSL on Windows; SSH hosts.
- One palette for commands, tabs, threads, snippets and browser history.

### See what runs

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/processes-dark.webp">
  <img src="assets/readme/processes-light.webp" alt="The process list with processor, memory and ports, and the snippets">
</picture>

- The sidebar names the programs in each workspace. **Processes** shows processor, memory and ports, opens a dev server in a tab, goes to its terminal, or ends it.
- A notification, with a sound if you like, when a command or an agent finishes where you aren't looking.
- **Snippets** keep the commands you type again and again.

### A browser next to the code

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/browser-dark.webp">
  <img src="assets/readme/browser-light.webp" alt="A web page with developer tools docked, the browser history, and a question to the page">
</picture>

- Chromium in any split: address field with search, history, find in page, zoom, downloads, PDF and image viewers, developer tools (`F12`) below, beside or in a window. Or [your own browser](#your-own-browser) as the engine.
- **Ask the browser** (`Ctrl+Space`): say what you want done on the page, watch each step, stop with the bar's button. `Esc` closes the bar; the agent goes on. Attach files and pictures (button, paste, drop, `@`), add skills (`$`), pull requests and issues (`#`), or speak. When the agent clicks an upload button, the page gets the attached file. `Ctrl+Enter` keeps a question for when it is done. Any installed agent and model can do it: choose it in the bar. The clock button opens everything you asked as a chat, where each answer folds under its agent's name, and the arrow beside the clock hides or shows that chat; `↑` in the empty bar brings back what you asked before.
  - **Quick with any model.** Plain commands ("open github.com", "click Save", "search for lamps") are done at once, without a model. What was reached once is done again without one while the pages look the same (kept on this computer for 30 days, in `~/.terminalvibe/page-recipes.json`; nothing with a password in the request). Through OpenCode, models such as DeepSeek, GLM, Kimi and Qwen are asked not to think at length, unless you pick a higher level.
  - **Draws.** "Draw a house with a tree" or "a login flow as boxes and arrows": in Excalidraw as real shapes, in one go; on other canvases with the mouse.
- **Agents can use the page**: open the app, click through it, read its errors and take pictures while you watch.
- **Point at an element** and copy it as a prompt.

### Usage, cost and limits

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/usage-dark.webp">
  <img src="assets/readme/usage-light.webp" alt="The estimated cost of 30 days by agent and by kind of token, and the limits of each plan">
</picture>

- What is left of each plan's session and week, when it starts again, and whether you are ahead of an even pace.
- Cost and tokens by day, model and agent, read from the agents' own files on your computer. An estimate at API prices, not a bill.

### Keep private things private

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/privacy-dark.webp">
  <img src="assets/readme/privacy-light.webp" alt="A Git log with names and addresses covered, and the window that asks for a secret">
</picture>

- **Secrets**: an agent asks, you type the value into a masked window. The agent gets the name of the variable only, and the value is taken out of what commands print. It stays in memory until you quit.
- **Streamer mode** covers e-mail addresses and user names in terminals and in the app. A click shows one.

### Make it yours

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/settings-dark.webp">
  <img src="assets/readme/settings-light.webp" alt="Settings for appearance, providers and shortcuts, and the choice of a profile">
</picture>

- Color scheme, themes, fonts, backgrounds for the app, a workspace or a tab. Import themes.
- Every shortcut can be changed, and says when it is taken. Default shell, search engine, sounds, how links open, the graphics card on or off.
- **Profiles** with workspaces, chats and settings of their own.
- **From your phone**: pair it with a code in Settings › Advanced, and read and answer your threads.
- **From the command line**: `terminalvibe new Dev -t "editor:terminal:nvim ." -s v "web:browser:http://localhost:3000"`, or a whole layout from a YAML file.

## Themes

Light, dark, or as the system says:

<img src="assets/readme/modes.webp" alt="One window, half in the dark and half in the light color scheme">

Nine themes, each in both, and your own:

<img src="assets/readme/themes.webp" alt="The window in Graphite, Carbon, Catppuccin Mocha, Dracula, Gruvbox, Tokyo Night, Nord, Solarized and Monochrome, a strip of each in light">

<sub>The projects, people and numbers in the pictures are made up; the agents in them are stand-ins.</sub>

## Get it

The [releases](../../releases) have, for each version:

| System | File | |
| --- | --- | --- |
| Windows | `…-windows-setup.exe` | the installer, for your user only: it asks for no administrator |
| | `…-windows-x64.zip` | the same without installing: unpack, start `terminalvibe-native.exe` |
| Linux | `….AppImage` | one file: make it executable and start it |
| | `terminalvibe_…_amd64.deb` | for Debian and Ubuntu |
| | `…-linux-x64.tar.gz` | a folder to unpack anywhere |
| macOS | `…-mac.dmg` | drag TerminalVibe into Applications |

The files called `light` are the program alone, without the browser engine: browser tabs then use a Chrome, Chromium, Edge, Brave or Vivaldi of the computer.

Nothing is signed by a developer account. Windows says so before the first start: "More info", "Run anyway". On a Mac: System Settings, Privacy & Security, "Open Anyway".

Then: make a workspace and choose its folder, open a **Chat** tab and pick an agent (its command line program has to be installed and signed in), split the pane, and start your dev server in a terminal.

## Keyboard shortcuts

The ones it comes with; change them in Settings › Shortcuts. On a Mac, Command takes the place of Ctrl, and in a terminal of Ctrl+Shift.

| | |
| --- | --- |
| New terminal, close tab | `Ctrl+Shift+T`, `Ctrl+Shift+W` |
| New browser tab | `Ctrl+Shift+B` |
| Split horizontally, vertically | `Ctrl+Shift+D`, `Ctrl+Shift+E` |
| Command palette, tabs, snippets | `Ctrl+Shift+K`, `Ctrl+Shift+O`, `Ctrl+Shift+Y` |
| Find in a terminal, in a chat or page | `Ctrl+Shift+F`, `Ctrl+F` |
| Pane to the left, below, above, to the right | `Alt+H`, `Alt+J`, `Alt+K`, `Alt+L` |
| Next, previous tab | `Ctrl+PageDown`, `Ctrl+PageUp` |
| Next, previous workspace; the first to the ninth | `Ctrl+Alt+PageDown`, `Ctrl+Alt+PageUp`; `Alt+1` to `Alt+9` |
| Move the tab right, left | `Ctrl+Shift+PageDown`, `Ctrl+Shift+PageUp` |
| Maximize or restore | `Ctrl+Shift+M` |
| Select several terminals | `Ctrl+Alt+Click` on each |
| Ask the browser, developer tools, history | `Ctrl+Space`, `F12`, `Ctrl+H` |
| Queue a message, schedule it | `Ctrl+Enter`, `Alt+Enter` |
| Dictate | `Ctrl+Alt+M` |
| Threads, processes | `Ctrl+Shift+H`, `Ctrl+Shift+X` |
| Pull requests, issues, usage | `Ctrl+Shift+G`, `Ctrl+Shift+L`, `Ctrl+Shift+U` |
| Settings, profiles, sidebar | `Ctrl+,`, `Ctrl+Shift+P`, `Ctrl+Shift+S` |
| Quit | `Ctrl+Shift+Q` twice |

## Programs

| Program | What it is |
| --- | --- |
| `terminalvibe-desktop` | the complete app: the original's interface (HTML, CSS, JavaScript), byte for byte, shown by Chromium through [CEF](https://bitbucket.org/chromiumembedded/cef), with everything behind it in Rust |
| `terminalvibe-native` | the native window: workspaces, tabs, splits, terminals and browser tabs. Window and shell in about 38 ms (the original: 202 and 490), 29 MB of memory after the start (the original: 278), about 14 once it has been quiet for a few seconds. See [below](#the-native-window) |
| `terminalvibe-web` | the web pages of the native window: it runs only while a page is open. A browser you have can [take its place](#your-own-browser) |
| `terminalvibe` | the command line (`new`, `create`, `list`, `attach`, `close`); as `terminalvibe mcp-tools`, the tool server for chat agents |
| `terminalvibe-server` | browser mode: open <http://localhost:6969> in any browser |

## Build

Rust 1.89 or newer, and on Debian/Ubuntu `build-essential cmake ninja-build libgtk-3-dev libnss3 libasound2-dev`.

```bash
cargo build --release -p tv-app -p tv-native -p tv-web -p tv-core --bins   # downloads CEF 152 the first time; or set CEF_PATH to a copy
```

The files of a release, in `release/`:

```bash
scripts/release/linux.sh      # AppImage, .deb, .tar.gz. Also needs squashfs-tools
scripts/release/windows.sh    # installer and .zip, built on Linux: rustup target add x86_64-pc-windows-gnu; apt install mingw-w64 mingw-w64-tools nsis zip unzip
scripts/release/mac.sh        # .dmg, on a Mac with Xcode's command line tools
```

GitHub does the same for each push to `main` (Actions, the run, Artifacts). A tag makes a release of them: `git tag v0.9.0 && git push origin v0.9.0`.

`scripts/package.sh` and `scripts/package-windows.sh` pack all programs, the complete app too.

## Test

```bash
cargo test -p tv-core --lib
cargo test -p tv-native
cargo test -p tv-ui --features bench
scripts/test-against-original.sh ../TerminalVibe    # the original's own end-to-end tests, against the Rust programs
scripts/bench/app.py ../TerminalVibe release/TerminalVibe-0.9.0-linux-x64 5   # APPS="native" for one of them
```

## Windows

Built on Linux and tested under Wine, where the installer, the native window, the Command Prompt and browser tabs work. On a real Windows PC the native window took 19–23 MB, and about 184 MB with a page open (Task Manager). The complete app cannot be tested under Wine: Chromium's own windows stop there.

- **No Chromium sandbox.** On Windows it needs a start program from Google's own build that the available packages don't have. A page that breaks into Chromium is held back less than in the original. Use another browser for sites you don't trust.
- The programs are not signed: Windows may warn before the first start.
- Not ported: programs inside WSL in the task manager, and noticing that a command still runs in a WSL tab before it is closed.
- Not tested by its makers: PowerShell, Git Bash and WSL tabs (Wine has none of them).

## macOS

The native window only, without the browser engine: browser tabs use an installed Chrome, Chromium, Edge, Brave or Vivaldi, hidden. It is built, tested and started by GitHub's Macs; nobody has worked with it on a real one yet.

- The Command key does what Ctrl does elsewhere. In a terminal, Ctrl stays the shell's, and Command stands for Ctrl+Shift: ⌘C and ⌘V copy and paste.
- A click on a notification doesn't lead to its tab.
- A page is always a picture that is copied into the window: no other program may draw into it, as it does on Linux and Windows.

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

`scripts/bench/app.py`, median of 3 starts each, in a 4-CPU cloud machine without a graphics card (`FLAGS=--disable-gpu`), the programs of both in the disk cache. Not measured on a real desktop.

| | Original | Rust, complete | Rust, native |
| --- | --- | --- | --- |
| Window on screen | 202 ms | 208 ms | **38 ms** |
| Shell ready | 490 ms | 464 ms | **38 ms** |
| Prompt on screen | 589 ms | 578 ms | **39 ms** |
| CPU to start | 860 ms | 940 ms | **30 ms** |
| Key press to pixel | 9.4 ms | 10.3 ms | **1.3 ms** |
| `cat` of 200,000 lines | 437 ms | 387 ms | **354 ms** |
| CPU for that `cat` | 990 ms | 830 ms | **600 ms** |
| CPU when idle | 20 ms/s | 20 ms/s | **0 ms/s** |
| Memory after start | 278 MB | 379 MB | **29 MB** |
| Memory after that `cat` | 366 MB | 441 MB | **46 MB** |

The native window gives back the parts of its program it doesn't need after 5 quiet seconds: from 29 MB to about 14, measured apart from this table.

The same with browser tabs (`WEB=1`, median of 3, a page from the same computer, the original's own scroll behaviour in all three):

| | Original | Rust, complete | Rust, native |
| --- | --- | --- | --- |
| Memory with a page open | **310 MB** | 415 MB | 346 MB |
| Memory after closing the pages | 295 MB | 385 MB | **24 MB** |
| First page, Enter to picture | 577 ms | **156 ms** | 284 ms |
| Second page, Enter to picture | 578 ms | 145 ms | **76 ms** |
| Key press to pixel in a page | **3.8 ms** | 4.2 ms | 4.0 ms |
| CPU for 2 s of scrolling | **650 ms** | 1060 ms | 800 ms |
| CPU with a page open, idle | 13 ms/s | 17 ms/s | **3 ms/s** |

With a page open there is a whole Chromium in the native app too: it takes more memory than the original there, and more CPU for scrolling. Once the last page is closed, Chromium ends.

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

Chromium draws a page in a window of its own inside this one, as fast as it does anywhere, on Windows, on X11 and, through XWayland, on Wayland. An installed browser does the same: its window is taken in. Where that isn't possible, pages come as pictures. To find out about a problem:

| Variable | What it does |
| --- | --- |
| `TERMINALVIBE_DIRECT=0` | pages as pictures, not in windows of their own |
| `TERMINALVIBE_X11=0` / `1` | on Wayland: stay on it (pages as pictures) / use XWayland |
| `TERMINALVIBE_WEB_GPU=0` / `1` | Chromium without / with the graphics card, whatever Settings › General says |
| `TERMINALVIBE_GDI=1` | on Windows: the app's own window without the graphics card |
| `TERMINALVIBE_WEB_LOG=1` | show what Chromium has to say |

It also has agent chats (messages, tool steps, changes, questions, permissions, queue, schedule, attachments), the threads sidebar, pull requests and issues, usage, the task manager, settings, profiles, the command palette, snippets, tab groups, floating tabs and backgrounds. There is also the panel beside a chat (files, changes, a web page) with the terminal under it, dictation, "Ask the browser", agents that work with panes and pages, secrets, streamer mode, images in terminals, phone access, live blocks in replies, and agents that only run in a terminal.

Don't keep both open for long on the same profile: each saves the workspaces as it knows them, so the last one to save wins.

## Differences from the original

- Pages without a background of their own are white in browser tabs, as in any browser; the original lets the app's dark colour through.
- Chromium's own reports to Google are off, among them the question about every downloaded file (Safe Browsing). Electron doesn't have them, CEF does.
- Web pages in browser tabs can't use the camera, microphone or location: the original allows it without asking.
- Its own right-click menu in pages is Chromium's with the built-in engine, the app's with an installed browser.
- An agent's tab that isn't at work closes without a question, and a workspace always keeps one terminal or chat.
- Dialogs have no blurred background, and the find bar is the app's own.
- Not tested: dictation with a real microphone, spell-check suggestions, chats with the real Codex or OpenCode.

## Others' work in here

`vendor/winit` is winit 0.30.13 (Apache-2.0) with small changes marked `TerminalVibe:`: the keyboard while a page's window has it, and dragging files, links and text in from other programs on X11 and Wayland. The grammars for colouring code come from highlight.js 11 (BSD-3-Clause, `crates/native/assets/highlight.js.LICENSE`). The browser engine is Chromium through CEF (BSD-3-Clause, `LICENSE.chromium.txt` in the packages).

[Back to top](#top)
