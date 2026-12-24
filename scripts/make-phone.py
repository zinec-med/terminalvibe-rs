#!/usr/bin/env python3
"""Makes crates/native/assets/phone.z: what the phone app loads from the native app to draw terminals and OpenUI blocks, beside
what blocks.z has already. The original's own files.   make-phone.py /path/to/TerminalVibe"""
import os, struct, sys, zlib
src = sys.argv[1]; out = os.path.join(os.path.dirname(os.path.abspath(__file__)), '../crates/native/assets/phone.z')
names = ['style.css', 'workspace.css', 'vendor/lucide/icons.css', 'vendor/xterm/xterm.css'] + ['vendor/xterm/xterm%s.js' % n for n in ('', '-addon-fit', '-addon-unicode11', '-addon-webgl', '-addon-canvas')]
def read(n):
    d = open(os.path.join(src, n), 'rb').read()
    # The style of OpenUI blocks is in a file the phone's page doesn't ask for.
    return d + b'\n' + read('workspace-late.css') if n == 'workspace.css' else d
body = b''; head = b''
for n in names:
    c = zlib.compressobj(9, zlib.DEFLATED, -15); z = c.compress(read(n)) + c.flush(); body += z; head += struct.pack('<B', len(n)) + n.encode() + struct.pack('<I', len(z))
open(out, 'wb').write(struct.pack('<H', len(names)) + head + body); print(len(names), 'files,', os.path.getsize(out), 'bytes')
