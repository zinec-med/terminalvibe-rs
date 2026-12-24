#!/usr/bin/env python3
"""Makes crates/native/assets/hands.z: how agents act on a web page (steps, waiting, checks, what is reported).
It is the original's own code, taken from its app.js.   make-hands.py /path/to/TerminalVibe"""
import re, sys, zlib, pathlib
src = (pathlib.Path(sys.argv[1]) / 'app.js').read_text()
def between(a, b, t=src):
    i = t.index(a); return t[i:t.index(b, i)]
helpers = between('  async function runInGuest(', '  async function handleAgentRequest(')
body = between('  async function handleAgentRequest(', "  systemColorScheme.addEventListener('change'")
# Panes are the window's business; what is left is all about pages.
body = body.replace(between('    const describe = wsp =>', '    const found = p.paneId', body), '')
body = re.sub(r'    const found = p\.paneId[^\n]*\n[^\n]*\n[^\n]*\n[^\n]*\n[^\n]*\n', '    const t = paneOf(p);\n    const wsp = { id: t.wsId };\n', body, count=1)
body = body.replace(between("    if (method === 'resize' || method === 'place') {", "    if (method === 'browserTarget') {", body), '')
body = body.replace(between("    if (method === 'closeTab') {", "    if (method === 'navigate') {", body), '')
body = body.replace(between("    if (method === 'send') {", "    throw new Error('Unknown method');", body), '')
act = (pathlib.Path(sys.argv[1]) / 'browser-act.js').read_text()
i = act.index('  function browserWaitUntilProgram('); ends = [act.index(f, act.index('  function browserEvalProgram(')) for f in ['\n  }\n']]
js = helpers + body + act[i:ends[0] + 5]
# (Comments and indents are for the original's readers.)
js = re.sub(r'(?m)^\s*//[^\n]*\n', '', js)
js = re.sub(r'(?m)^[ \t]+', '', js)
out = pathlib.Path(__file__).parent.parent / 'crates/native/assets/hands.z'
z = zlib.compressobj(9, zlib.DEFLATED, -15); d = z.compress(js.encode()) + z.flush()
out.write_bytes(d); print(len(js), '->', len(d))
if len(sys.argv) > 2: pathlib.Path(sys.argv[2]).write_text(js)
