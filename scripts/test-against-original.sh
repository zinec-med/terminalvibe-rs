#!/bin/bash
# Runs the original app's own end-to-end tests with its server.js and tool server swapped for the Rust programs.
# Usage: scripts/test-against-original.sh <TerminalVibe checkout with node_modules>
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd); orig=$(cd "$1" && pwd); tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
bin=${TV_BIN:-$here/target/release}
tar -C "$orig" --exclude=./node_modules --exclude=./.git -cf - . | tar -C "$tmp" -xf -
ln -s "$orig/node_modules" "$tmp/node_modules"
cat > "$tmp/server.js" <<JS
const c = require('child_process').spawn('$bin/terminalvibe-server', [], { stdio: 'inherit' });
for (const s of ['SIGTERM', 'SIGINT', 'SIGHUP']) process.on(s, () => c.kill(s));
c.on('exit', code => process.exit(code ?? 0));
JS
mv "$tmp/electron/delegate-mcp.js" "$tmp/electron/delegate-mcp-original.js"
cat > "$tmp/electron/delegate-mcp.js" <<JS
if (require.main !== module) module.exports = require('./delegate-mcp-original.js');
else {
  const c = require('child_process').spawn('$bin/terminalvibe', ['mcp-tools'], { stdio: 'inherit' });
  for (const s of ['SIGTERM', 'SIGINT', 'SIGHUP']) process.on(s, () => c.kill(s));
  c.on('exit', code => process.exit(code ?? 0));
}
JS
cd "$tmp"
# These tests exit with 0 even when the program under test dies halfway: only their last line says that they finished.
run() { node "scripts/test-$1.js" 2>&1 | tee "$tmp/out.log"; grep -q "$2" "$tmp/out.log" || { echo "test-$1 stopped before its end"; exit 1; }; }
run agent-control '^Agent control: .* passed$'; run delegate-mcp '^PASS: delegate-mcp'; run secrets '^PASS: secret vault'
if [ -n "${DISPLAY:-}" ]; then run file-drop '^PASS: Electron preload'; else echo "file-drop test skipped: no display"; fi
