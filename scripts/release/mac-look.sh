#!/bin/bash
# Starts the packed Mac app on the build computer, takes a picture of it and checks that it lives and has a shell.
set -uo pipefail
cd "$(dirname "$0")/../.."
dmg=$(ls release/*.dmg); at=$(mktemp -d); hdiutil attach -nobrowse -readonly -mountpoint "$at" "$dmg" >/dev/null || exit 1
export HOME=$(mktemp -d) TERMINALVIBE_FRAMES=1
"$at/TerminalVibe.app/Contents/MacOS/terminalvibe-native" > "$HOME/out.txt" 2>&1 & pid=$!
sleep 12; ok=0
if kill -0 $pid; then echo "It runs."; else echo "It ended."; ok=1; fi
ps -A -o pid,ppid,rss,command | awk -v p=$pid '$1 == p || $2 == p'
pgrep -P $pid >/dev/null || { echo "No shell under it."; ok=1; }
screencapture -x release/mac-look.png || true
# A small one in the log, for who reads only that.
sips -Z 1000 -s format jpeg -s formatOptions 45 release/mac-look.png --out "$HOME/small.jpg" >/dev/null 2>&1 && { echo "LOOK-START"; base64 -b 2000 -i "$HOME/small.jpg"; echo "LOOK-END"; }
cat "$HOME/out.txt" "$HOME/.terminalvibe/native-error.log" 2>/dev/null
kill $pid; sleep 2; ! kill -0 $pid 2>/dev/null || { echo "It didn't end when asked to."; ok=1; }
hdiutil detach "$at" >/dev/null; exit $ok
