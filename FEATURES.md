# Features: done and planned

`claude/features` is the native app of `main` with things the original TerminalVibe doesn't have. The ideas come from tmux, Claude Code desktop, Codex and T3 Code.
Agents were tried with stand-ins that speak their protocols, not with real accounts.

- [Done](#done): [terminals](#terminals), [chats](#chats), [pages and the app](#pages-and-the-app)
- [Planned](#planned)
- [Still open](#still-open)

# Done

## Terminals

- Type in several terminals at once; layouts (even, main left or top, tiled), spread evenly, swap and rotate panes, resize them with keys
- Numbers over the panes: press one to go there. Last pane, last tab, reopen the closed tab
- Ctrl+Tab by last use, with a list of the tabs while Ctrl is held. Off at first: Settings > Shortcuts > Ctrl+Tab goes to
- Alerts when a terminal speaks, falls silent or a command ends
- Copy mode with the keyboard (vi keys, search), and a history of what was copied
- Write a terminal's output to a file, or save what it shows
- Previous and next command, with marks for those that failed
- Terminals that go on when the app closes
- Links that programs open go to a tab
- Progress that a program reports (OSC 9;4: winget, cargo, apt and others) as a ring on its tab, in the sidebar, and on the Windows taskbar
- Pictures by the Kitty protocol too (`kitten icat`, yazi, timg, chafa, Neovim plugins), also between letters

## Chats

- A Git worktree for a chat, with a branch prefix, a setup command and `.worktreeinclude`
- Changes: comments on lines sent together, stage or revert a file or a part, a review with findings as cards, commit messages and pull requests written by an agent
- Changes side by side, without what is only whitespace, and a search in them (Ctrl+F)
- To the message of yours before or after, by keys (Ctrl+Shift+Up and Down)
- Pull request checks in the chat, with auto-fix and merge when ready
- Goals, repeating scheduled tasks, and going on when the usage limit resets
- `@` takes files, other threads, projects and models; `#` takes pull requests and issues
- `/fork` goes on in a copy of the thread: `/fork try it another way`
- Edit from an earlier message, reply to an answer, suggested next prompt, read replies aloud
- Threads: pin, unread, snooze (also until the limit resets), move to another project, drop files on them, drop a folder on a sidebar
- Dictation with a speech model of your choice from Hugging Face (Whisper as ONNX, or Vosk): give its name or link, choose the size
- Say in your own words how thread titles are written (Settings > Threads)
- MCP servers in the settings; keys for model and effort; all shortcuts on one page (Ctrl+/)

## Pages and the app

- **A Chromium of its own for tabs**: a button downloads it (Google's Chrome for Testing, about 200 MB) from a tab that has no browser to show its page, or in Settings > General > Chromium for tabs, where it can be updated and removed too.
- Messages of pages (alert, confirm, prompt) as dialogs of the app; a page can take the whole screen
- Your own colors, kept as a theme
- Copy a file itself, not only its path
- The computer stays awake while agents work; a warning when memory runs low

# Planned

None of these is started.

- [ ] `:skill` puts a skill's text into the message (T3 Code)
- [ ] A pasted API key: offer to keep it as a secret (T3 Code)
- [ ] Ctrl+Z in the threads list takes back settle, snooze and unpin (T3 Code)
- [ ] Send a message in the background and start the next one (T3 Code)
- [ ] Numbers on the threads while Ctrl is held, to go to one (T3 Code)
- [ ] `!` at the start of a message runs a command in the chat's folder, and the agent sees what came out (Claude Code desktop)
- [ ] "Open beside" in a thread's menu (Claude Code desktop)
- [ ] A thread in a window of its own. The largest one, so last

# Still open

Small differences from the original TerminalVibe, to check or fix:

- [ ] The title of a page tab may show the site's address instead of the page's title after going to another page
- [ ] The filter menu of the pull requests is a little narrow
- [ ] The hidden sidebar slides in differently
- [ ] Shortcuts of one's own for the next and previous workspace, saved by the original, may not be taken over

Not tried yet:

- Real agent accounts, and dictation with a real microphone
- Windows with a graphics card. The newest features (progress on tabs and the taskbar, Kitty pictures, Ctrl+Tab by last use, going between messages, changes side by side) ran only on Linux; for Windows and macOS they were only compiled
- A real Mac: the app was only built and started on GitHub's machines
