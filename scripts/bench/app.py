#!/usr/bin/env python3
"""The whole app against the original, from outside: real keys in, real pixels out, on a virtual display.
With terminalvibe-native in the same folder, that too.
WEB=1: browser tabs instead of terminals.
Usage: app.py <original checkout> <folder with terminalvibe-desktop> [runs]     Needs Xvfb, openbox, xdotool."""
import ctypes, ctypes.util, glob, json, mmap, os, shutil, signal, statistics, struct, subprocess, sys, tempfile, time
ORIG, RUST, RUNS = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2]), int(sys.argv[3]) if len(sys.argv) > 3 else 3
TMP = tempfile.mkdtemp(prefix='tv-bench-'); DISP = ':93'; W, H = 1280, 800
NAMES = ['original', 'rust'] + (['native'] if os.path.exists(RUST + '/terminalvibe-native') else [])
if os.environ.get('APPS'): NAMES = os.environ['APPS'].split()
os.environ['DISPLAY'] = DISP
if subprocess.run(['pgrep', '-x', 'electron|terminalvibe-(de|na)'], capture_output=True).stdout: sys.exit('Another copy is running: memory and times would be off.')
procs = [subprocess.Popen(['Xvfb', DISP, '-screen', '0', f'{W}x{H}x24', '-fbdir', TMP], stderr=subprocess.DEVNULL)]
time.sleep(1); procs.append(subprocess.Popen(['openbox'], stderr=subprocess.DEVNULL)); time.sleep(.5)
fb = mmap.mmap(os.open(TMP + '/Xvfb_screen0', os.O_RDONLY), 0, prot=mmap.PROT_READ)
hd = struct.unpack('>25I', fb[:100]); OFF, LINE = hd[0] + hd[19] * 12, hd[12]
def area(x, y, w, h): return b''.join(fb[OFF + (y + i) * LINE + x * 4: OFF + (y + i) * LINE + (x + w) * 4] for i in range(h))
X, T = ctypes.CDLL(ctypes.util.find_library('X11') or 'libX11.so.6'), ctypes.CDLL('libXtst.so.6')
X.XOpenDisplay.restype = ctypes.c_void_p; X.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
T.XTestFakeKeyEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]; X.XFlush.argtypes = [ctypes.c_void_p]
T.XTestFakeMotionEvent.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_ulong]; T.XTestFakeButtonEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
D = X.XOpenDisplay(None)
def key(sym, shift=False):
    c, s = X.XKeysymToKeycode(D, sym), X.XKeysymToKeycode(D, 0xffe1)
    if shift: T.XTestFakeKeyEvent(D, s, 1, 0)
    T.XTestFakeKeyEvent(D, c, 1, 0); T.XTestFakeKeyEvent(D, c, 0, 0)
    if shift: T.XTestFakeKeyEvent(D, s, 0, 0)
    X.XFlush(D)
def click(x, y): T.XTestFakeMotionEvent(D, -1, x, y, 0); T.XTestFakeButtonEvent(D, 1, 1, 0); T.XTestFakeButtonEvent(D, 1, 0, 0); X.XFlush(D)
def tree(pid):
    kids = {}
    for p in filter(str.isdigit, os.listdir('/proc')):
        try: kids.setdefault(int(open(f'/proc/{p}/stat').read().rsplit(') ', 1)[1].split()[1]), []).append(int(p))
        except OSError: pass
    out, todo = [], [pid]
    while todo:
        p = todo.pop()
        try: name = open(f'/proc/{p}/cmdline').read()
        except OSError: continue
        if 'bash' in name.split('\0')[0]: continue # shells are not the app
        out.append(p); todo += kids.get(p, [])
    return out
def cpu(pid):
    t = 0
    for p in tree(pid):
        try: f = open(f'/proc/{p}/stat').read().rsplit(') ', 1)[1].split(); t += int(f[11]) + int(f[12])
        except OSError: pass
    return t * 1000 / os.sysconf('SC_CLK_TCK')
def pss(pid):
    t = 0
    for p in tree(pid):
        try: t += next(int(l.split()[1]) for l in open(f'/proc/{p}/smaps_rollup') if l.startswith('Pss:'))
        except (OSError, StopIteration): pass
    return t / 1024
def wait(f, secs, step=.002):
    end = time.time() + secs
    while time.time() < end:
        if f(): return True
        time.sleep(step)
    return False
with open(TMP + '/log.txt', 'w') as f:
    for i in range(200000): f.write(f'\x1b[2m12:0{i % 10}:{10 + i % 50}\x1b[0m \x1b[32m✓\x1b[0m built src/components/panel-{i}.tsx \x1b[1m{i * 7 % 900}ms\x1b[0m\n')
open(TMP + '/main.js', 'w').write(f"const {{app}}=require('electron');Object.defineProperty(app,'isPackaged',{{get:()=>true}});require('module')._load({json.dumps(ORIG + '/electron/main.js')},module,false);")
open(TMP + '/flood.sh', 'w').write(f'a=$(date +%s%N); cat {TMP}/log.txt; b=$(date +%s%N); clear; echo $(( (b-a)/1000 )) > {TMP}/flood; sleep .3\n')
# FLAGS=--disable-gpu: Chromium's plain software painter. The default: WebGL in software, which costs ~80 ms a frame.
SOFT = ['--no-sandbox'] + os.environ.get('FLAGS', '--use-angle=swiftshader --enable-unsafe-swiftshader --ignore-gpu-blocklist').split()
PAGE = b"""<!doctype html><title>Page</title><body style="margin:0;background:#1fa35c;height:6000px;background:linear-gradient(#1fa35c 700px,#c03030 700px)">
<input autofocus style="position:absolute;left:20px;top:20px;width:500px;height:30px;font:16px monospace;border:0;outline:0">"""
def serve():
    import http.server, threading
    class Get(http.server.BaseHTTPRequestHandler):
        def do_GET(q): q.send_response(200); q.send_header('Content-Type', 'text/html'); q.send_header('Content-Length', str(len(PAGE))); q.end_headers(); q.wfile.write(PAGE)
        def log_message(*a): pass
    h = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Get); threading.Thread(target=h.serve_forever, daemon=True).start(); return h.server_port
PORT = serve() if os.environ.get('WEB') else 0
def combo(sym, *mods):
    for m in mods: T.XTestFakeKeyEvent(D, X.XKeysymToKeycode(D, m), 1, 0)
    key(sym)
    for m in mods[::-1]: T.XTestFakeKeyEvent(D, X.XKeysymToKeycode(D, m), 0, 0)
    X.XFlush(D)
def web(p, ox, oy, r):
    """A page: how fast it comes, how fast it follows keys and wheel, what it takes, and what is left of that after closing it."""
    green = lambda: area(ox + 500, oy + 300, 1, 1)[:3] == bytes((0x5c, 0xa3, 0x1f))
    def visit(q):
        for c in f'127.0.0.1:{PORT}/{q}': key(ord(c), c == ':'); time.sleep(.008)
        time.sleep(.3); t = time.perf_counter(); key(0xff0d)
        if not wait(green, 15): raise RuntimeError('no page')
        return (time.perf_counter() - t) * 1000
    combo(ord('b'), 0xffe3, 0xffe1); time.sleep(.8)
    r['first page: Enter to picture, ms'] = visit('a'); time.sleep(5)
    r['memory with a page, MB'] = pss(p.pid)
    c = cpu(p.pid); time.sleep(3); r['idle CPU with a page, ms per s'] = (cpu(p.pid) - c) / 3
    def lat(line, act, n):
        l = []
        for i in range(n):
            was = area(*line); t = time.perf_counter(); act(i)
            if wait(lambda: area(*line) != was, 1, .0002): l.append((time.perf_counter() - t) * 1000)
            time.sleep(.12 + i % 7 * .004)
        return statistics.median(l) if len(l) > n / 2 else float('nan')
    click(ox + 400, oy + 104 + 35); time.sleep(.4)
    if os.environ.get('SHOT'): subprocess.run(['import', '-window', 'root', os.environ['SHOT'] + 'web-' + str(p.args[0]).split('/')[-1] + '.png'])
    r['key to pixel in a page, ms'] = lat((ox + 215, oy + 124, 520, 30), lambda i: key(ord('x')), 30)
    T.XTestFakeMotionEvent(D, -1, ox + 600, oy + 400, 0)
    def wheel(i): b = 5 if i % 2 == 0 else 4; T.XTestFakeButtonEvent(D, b, 1, 0); T.XTestFakeButtonEvent(D, b, 0, 0); X.XFlush(D)
    c = cpu(p.pid)
    for i in range(60): wheel(0 if i // 15 % 2 == 0 else 1); time.sleep(.033)
    time.sleep(.5); r['2 s of scrolling: CPU, ms'] = cpu(p.pid) - c
    combo(ord('b'), 0xffe3, 0xffe1); time.sleep(.8); r['second page: Enter to picture, ms'] = visit('b')
    def left(): # pages in the saved workspaces
        n = 0
        for f in glob.glob(f'{TMP}/{AT["now"]}/.terminalvibe/**/*.json', recursive=True):
            try: t = open(f).read()
            except OSError: continue
            if '"workspaces"' in t: n += t.count(f'127.0.0.1:{PORT}/')
        return n
    for i in range(6):
        if not left(): break
        click(ox + 360, oy + 47); time.sleep(.3); click(ox + 500, oy + 86); time.sleep(.2); combo(ord('w'), 0xffe3, 0xffe1); time.sleep(.6); key(0xff09); key(0xff0d); time.sleep(1.2)
    if left() or green(): raise RuntimeError('a page stayed open')
    time.sleep(7); r['memory after closing the pages, MB'] = pss(p.pid)
    if os.environ.get('SHOT'): subprocess.run(['import', '-window', 'root', os.environ['SHOT'] + 'closed-' + str(p.args[0]).split('/')[-1] + '.png'])
AT = {} # where each app's window comes up
def find():
    ids = subprocess.run(['xdotool', 'search', '--onlyvisible', '--name', '^TerminalVibe$'], capture_output=True, text=True).stdout.split()
    if not ids: return None
    g = dict(l.split('=') for l in subprocess.run(['xdotool', 'getwindowgeometry', '--shell', ids[-1]], capture_output=True, text=True).stdout.split())
    return int(g['X']), int(g['Y'])
def run(name):
    home = f'{TMP}/{name}'
    AT['now'] = name
    if PORT: # no tabs left from the last time, neither in the file nor in the page's own storage
        for d in [home + '/.terminalvibe', *glob.glob(home + '/.config/**/Local Storage', recursive=True)]: shutil.rmtree(d, ignore_errors=True)
    os.makedirs(home, exist_ok=True)
    open(home + '/.bashrc', 'w').write(f"PS1='READY$ '\nPROMPT_COMMAND='[ -e {TMP}/live ] || date +%s%N > {TMP}/live'\nalias f='bash {TMP}/flood.sh'\n")
    for f in ('live', 'flood'):
        if os.path.exists(f'{TMP}/{f}'): os.remove(f'{TMP}/{f}')
    env = {k: v for k, v in os.environ.items() if not k.startswith(('TERMINALVIBE', 'CLAUDE', 'ELECTRON'))}
    env.update(HOME=home, XDG_CONFIG_HOME=home + '/.config', SHELL='/bin/bash')
    cmd = [ORIG + '/node_modules/electron/dist/electron', *SOFT, TMP + '/main.js'] if name == 'original' else [RUST + '/terminalvibe-desktop', *SOFT] if name == 'rust' else [RUST + '/terminalvibe-native']
    blank = area(300, 300, 4, 4); r = {}; t0 = time.time()
    p = subprocess.Popen(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    try:
        if not wait(lambda: area(300, 300, 4, 4) != blank, 20): raise RuntimeError('no window')
        r['start: window on screen, ms'] = (time.time() - t0) * 1000
        wait(lambda: os.path.exists(TMP + '/live') and os.path.getsize(TMP + '/live') > 0, 20)
        r['start: shell ready, ms'] = int(open(TMP + '/live').read()) / 1e6 - t0 * 1000
        if name not in AT: time.sleep(3); AT[name] = find() or (0, 0); print(name, 'window at', AT[name])
        ox, oy = AT[name]; line = (ox + 208, oy + 68, 700, 20)
        # The prompt is painted: light text in the pane's top left corner.
        def light(): a = area(ox + 208, oy + 68, 60, 20); return sum(1 for i in range(0, len(a), 4) if a[i] > 150 and a[i + 1] > 150 and a[i + 2] > 150)
        if not wait(lambda: light() > 25, 20): raise RuntimeError('no prompt')
        r['start: prompt on screen, ms'] = (time.time() - t0) * 1000
        r['start: CPU used, ms'] = cpu(p.pid)
        if os.environ.get('ONLY') == 'start': time.sleep(1.5); return r
        time.sleep(6)
        r['memory after start, MB'] = pss(p.pid)
        c = cpu(p.pid); time.sleep(3); r['idle CPU, ms per s'] = (cpu(p.pid) - c) / 3
        if PORT: web(p, ox, oy, r); return r
        click(ox + 600, oy + 400); time.sleep(.3); key(ord('c')); key(ord('l')); key(ord('e')); key(ord('a')); key(ord('r')); key(0xff0d); time.sleep(.6)
        if os.environ.get('SHOT'): subprocess.run(['import', '-window', 'root', os.environ['SHOT'] + name + '.png'])
        lat = []
        for i in range(40):
            was = area(*line); t = time.perf_counter(); key(ord('x'))
            if wait(lambda: area(*line) != was, 1, .0002): lat.append((time.perf_counter() - t) * 1000)
            time.sleep(.045 + i % 7 * .004)
        r['key to pixel, ms'] = statistics.median(lat) if lat else float('nan')
        key(0xffe3); T.XTestFakeKeyEvent(D, X.XKeysymToKeycode(D, 0xffe3), 1, 0); key(ord('u')); T.XTestFakeKeyEvent(D, X.XKeysymToKeycode(D, 0xffe3), 0, 0); X.XFlush(D); time.sleep(.2)
        c = cpu(p.pid); key(ord('f')); key(0xff0d)
        if not wait(lambda: os.path.exists(TMP + '/flood') and os.path.getsize(TMP + '/flood') > 0, 30, .01): raise RuntimeError('flood never ended')
        r['cat 200,000 lines, ms'] = int(open(TMP + '/flood').read()) / 1000; time.sleep(1.0)
        r['cat 200,000 lines: CPU, ms'] = cpu(p.pid) - c
        r['memory after cat, MB'] = pss(p.pid)
    except RuntimeError: subprocess.run(['import', '-window', 'root', f'/tmp/tv-bench-{name}.png'], stderr=subprocess.DEVNULL); raise
    finally:
        os.killpg(p.pid, signal.SIGTERM); 
        try: p.wait(4)
        except subprocess.TimeoutExpired: os.killpg(p.pid, signal.SIGKILL); p.wait()
        time.sleep(.6)
    return r
for f in (ORIG + '/node_modules/electron/dist/electron', RUST + '/libcef.so', RUST + '/terminalvibe-desktop'): # what is in the disk cache counts as mapped: the same for all
    with open(f, 'rb') as h:
        while h.read(1 << 20): pass
res = {}
try:
    for i in range(RUNS + 1): # the first run of each only fills its caches
        for n in (NAMES if i % 2 == 0 else NAMES[::-1]):
            try: r = run(n)
            except RuntimeError as e: print(n, 'failed:', e); continue
            if i:
                for k, v in r.items(): res.setdefault(k, {}).setdefault(n, []).append(v)
    print(f'{"median of " + str(RUNS):32}' + ''.join(f'{n:>10}' for n in NAMES))
    for k, v in res.items():
        m = [statistics.median(v.get(n, [float('nan')])) for n in NAMES]
        print(f'{k:32}' + ''.join(f'{x:10.1f}' for x in m) + '   ' + ' '.join(str([round(x) for x in v.get(n, [])]) for n in NAMES))
finally:
    for p in procs[::-1]: p.kill()
    shutil.rmtree(TMP, ignore_errors=True)
