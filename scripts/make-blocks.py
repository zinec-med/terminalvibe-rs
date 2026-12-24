#!/usr/bin/env python3
"""Makes crates/native/assets/blocks.z: what the native app draws the live parts of replies with (OpenUI, HTML, Mermaid, formulas).
It is the original's own code and style, taken from its source folder.   make-blocks.py /path/to/TerminalVibe"""
import re, struct, sys, zlib, os
src = sys.argv[1]; here = os.path.dirname(os.path.abspath(__file__)); out = os.path.join(here, '../crates/native/assets/blocks.z')
read = lambda p: open(os.path.join(src, p), 'rb').read()
app = read('app.js').decode()

def piece(start, end=None):
    """From the line that starts with `start` to its closing line, or up to the line that starts with `end`."""
    a = app.index('\n  ' + start) + 1
    if end: return app[a:app.index('\n  ' + end, a) + 1]
    first = app[a:app.index('\n', a)]
    if first.rstrip().endswith(('{', '(', '[')): b = re.compile(r'\n  [}\])][^\n]*').search(app, a).end()
    else: b = a + len(first)
    return app[a:b] + '\n'
parts = [piece('function escHtml('), piece('const SHELL_FENCE ='), piece("const tk = (cls, t)"), piece('const _hlFenceCache ='), piece('const HL_AUTO ='), piece('function hlFence('),
    piece('const FILE_ICONS = {'), piece('const FILE_COLORS ='), piece('const linkFileIcon ='), piece('function svgPreviewHtml('), piece('function codeBlockHtml(', 'const _mdLiteCache'), piece('const _mdLiteCache ='),
    piece('const MD_HTML_BLOCK =', 'function mdLite('),
    piece('function mdFromDom('), piece('function mdLite(')]
js = '\n'.join(parts)
css = '\n'.join(read(f).decode() for f in ('style.css', 'workspace.css', 'workspace-late.css', 'vendor/lucide/icons.css', 'vendor/tailwind.css'))
css = re.sub(r'/\*.*?\*/', '', css, flags=re.S); css = re.sub(r'\n\s+', '\n', css)
files = {'app.css': css.encode(), 'md.js': js.encode(), 'openui.js': read('openui.js'), 'openui.min.js': read('vendor/openui.min.js'), 'highlight.js': read('vendor/highlight.min.js'), 'mermaid.js': read('vendor/mermaid.min.js'),
    'names.js': read('vendor/lucide/names.js'), 'katex.js': read('vendor/katex/katex.min.js'), 'katex.css': read('vendor/katex/katex.min.css')}
for f in sorted(os.listdir(os.path.join(src, 'vendor/katex/fonts'))):
    if f.endswith('.woff2'): files['fonts/' + f] = read('vendor/katex/fonts/' + f)
body = b''; head = b''
for n, d in files.items():
    c = zlib.compressobj(9, zlib.DEFLATED, -15); z = c.compress(d) + c.flush(); body += z; head += struct.pack('<B', len(n)) + n.encode() + struct.pack('<I', len(z))
open(out, 'wb').write(struct.pack('<H', len(files)) + head + body); print(len(files), 'files,', os.path.getsize(out), 'bytes')
