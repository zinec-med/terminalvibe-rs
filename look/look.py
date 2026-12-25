import base64, ctypes, io, json, os, pathlib, subprocess, sys, threading, time, http.server, functools
from ctypes import wintypes as w
from PIL import ImageGrab
u = ctypes.windll.user32; u.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
here = pathlib.Path(__file__).parent
http.server.SimpleHTTPRequestHandler.log_message = lambda *a: None
s = http.server.ThreadingHTTPServer(('127.0.0.1', 8123), functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(here))); threading.Thread(target=s.serve_forever, daemon=True).start()
P = ctypes.WINFUNCTYPE(ctypes.c_bool, w.HWND, w.LPARAM)
u.GetParent.restype = u.GetAncestor.restype = w.HWND
def about(h):
    c = ctypes.create_unicode_buffer(80); u.GetClassNameW(h, c, 80); r = w.RECT(); u.GetWindowRect(h, ctypes.byref(r)); pid = w.DWORD(); u.GetWindowThreadProcessId(h, ctypes.byref(pid)); cl = w.DWORD(); ctypes.windll.dwmapi.DwmGetWindowAttribute(h, 14, ctypes.byref(cl), 4)
    return f"{h:#x} {c.value} pid {pid.value} at {r.left},{r.top} {r.right-r.left}x{r.bottom-r.top} visible {bool(u.IsWindowVisible(h))} style {u.GetWindowLongW(h,-16)&0xffffffff:08x} ex {u.GetWindowLongW(h,-20)&0xffffffff:08x} cloaked {cl.value}"
def tree(top):
    l = []
    def one(h, _): l.append(h); return True
    u.EnumChildWindows(top, P(one), 0); print('  ', about(top))
    for h in l:
        d, p = 1, u.GetAncestor(h, 1)
        while p and p != top and d < 9: d += 1; p = u.GetAncestor(p, 1)
        print('  ' * (d + 1), about(h))
def ours(pid):
    l = []
    def one(h, _):
        x = w.DWORD(); u.GetWindowThreadProcessId(h, ctypes.byref(x))
        if x.value == pid and u.IsWindowVisible(h): l.append(h)
        return True
    u.EnumWindows(P(one), 0); return l
def shot(name):
    i = ImageGrab.grab(); n = i.size; i.thumbnail((760, 760)); b = io.BytesIO(); i.convert('RGB').save(b, 'JPEG', quality=60); t = base64.b64encode(b.getvalue()).decode()
    print(f'IMG {name} {n}'); [print('B64 ' + t[k:k+900]) for k in range(0, len(t), 900)]; print('END')
pf, px = os.environ['ProgramFiles'], os.environ['ProgramFiles(x86)']
B = {'chrome': pf + r'\Google\Chrome\Application\chrome.exe', 'edge': px + r'\Microsoft\Edge\Application\msedge.exe'}
B['brave'] = next((p for p in (pf + r'\BraveSoftware\Brave-Browser\Application\brave.exe', os.environ['LOCALAPPDATA'] + r'\BraveSoftware\Brave-Browser\Application\brave.exe') if os.path.exists(p)), pf + r'\brave.exe')
warp = '--ignore-gpu-blocklist --use-angle=d3d11-warp --enable-gpu-rasterization'
RUNS = json.loads((here / 'runs.json').read_text())
home = pathlib.Path(os.environ['USERPROFILE']) / '.terminalvibe' / 'profiles'; home.mkdir(parents=True, exist_ok=True)
def profile(exe, url):
    g = {"type": "group", "id": "group-1", "activeTermId": "t1", "history": [], "terminals": [{"id": "t1", "label": "browser 1", "type": "browser", "url": url}]}
    (home / 'default.json').write_text(json.dumps({"activeWsId": "w1", "folders": [], "sideOrder": [{"t": "ws", "id": "w1"}], "workspaces": [{"id": "w1", "label": "Main", "activeTermId": "t1", "layout": g}], "sidebarExpanded": True, "sidebarWidth": 200, "browserEngine": "custom", "browserPath": exe}))
def crash():
    q = "Get-WinEvent -FilterHashtable @{LogName='Application';ProviderName='Application Error'} -MaxEvents 1 | Format-List Message"
    print(subprocess.run(['powershell', '-NoProfile', '-Command', q], capture_output=True, text=True).stdout[:900])
def debug(exe):
    import glob, re
    d = glob.glob(r'C:\Program Files (x86)\Windows Kits\10\Debuggers\x64\cdb.exe'); print('cdb', d)
    if not d: return
    try: o = subprocess.run([d[0], '-g', '-G', '-c', '.echo HERE; r; kn 40; lm; q', str(exe)], capture_output=True, text=True, timeout=60, env=dict(os.environ, _NT_SYMBOL_PATH='')).stdout
    except subprocess.TimeoutExpired as e: print('no crash in cdb', (e.stdout or b'')[-1500:]); return
    print(o[-7000:]); a = subprocess.run(['where', 'addr2line'], capture_output=True, text=True).stdout.split('\n')[0].strip() or r'C:\mingw64\bin\addr2line.exe'
    n = re.findall(r'terminalvibe_native\+0x([0-9a-f]+)', o); b = subprocess.run([a.replace('addr2line', 'objdump'), '-p', str(exe)], capture_output=True, text=True).stdout; m = re.search(r'ImageBase\s+([0-9a-f]+)', b); base = int(m[1], 16) if m else 0x140000000
    for x in n: print(x, subprocess.run([a, '-Cfie', str(exe), hex(base + int(x, 16))], capture_output=True, text=True).stdout.replace('\n', ' | '))
def touch():
    # Clicks the button, types in the field and turns the wheel, as a hand would: page places are for 820x580 at 204,147.
    def go(x, y): u.SetCursorPos(204 + x, 147 + y); time.sleep(.15); u.mouse_event(1, 1, 0, 0, 0); time.sleep(.15)
    def click(): u.mouse_event(2, 0, 0, 0, 0); time.sleep(.05); u.mouse_event(4, 0, 0, 0, 0); time.sleep(.4)
    go(90, 60); click(); click(); go(90, 130); click()
    for c in 'HELLO': u.keybd_event(ord(c), 0, 0, 0); time.sleep(.03); u.keybd_event(ord(c), 0, 2, 0); time.sleep(.05)
    go(400, 400)
    for _ in range(3): u.mouse_event(0x800, 0, 0, ctypes.c_ulong(-120 & 0xffffffff), 0); time.sleep(.3)
    time.sleep(1)
for r in RUNS:
    exe = B[r['browser']]; print(f"\n===== {r['name']}: {exe} {os.path.exists(exe)}", flush=True)
    profile(exe, r.get('url', 'http://127.0.0.1:8123/page.html'))
    n = home.parent / 'browsers' / 'brave.anyway'; n.parent.mkdir(exist_ok=True); n.unlink(missing_ok=True)
    if not r.get('shun'): n.write_text('')
    if r.get('clean'): import shutil; shutil.rmtree(n.parent / 'brave', ignore_errors=True); (n.parent / 'brave.draws').unlink(missing_ok=True)
    env = dict(os.environ, TV_WEB_TRACE='1', TERMINALVIBE_WEB_LOG='1', LOOK_FLAGS=(warp if r.get('warp') else '') + ' ' + r.get('flags', ''), **r.get('env', {}))
    if 'stage' in r: env['LOOK_STAGE'] = str(r['stage'])
    log = open(here / 'log.txt', 'w+', encoding='utf8', errors='replace'); p = subprocess.Popen([str(next((here.parent / r.get('app', 'app')).rglob('terminalvibe-native.exe')))], env=env, stdout=log, stderr=log)
    t = 0
    for at in r.get('shots', [8, 16]): time.sleep(at - t); t = at; shot(f"{r['name']}-{at}"); (touch(), shot(f"{r['name']}-touched")) if at == r.get('shots', [16])[-1] else None
    e = home.parent / 'native-error.log'; print('exit code', p.poll(), e.read_text(errors='replace')[:1500] if e.exists() else ''); [print('file', f) for f in home.parent.iterdir()]
    if p.poll() is not None: crash(); debug(p.args[0])
    for h in ours(p.pid): tree(h)
    subprocess.run(['taskkill', '/T', '/F', '/PID', str(p.pid)], capture_output=True); time.sleep(2); log.seek(0); x = [l[:260].rstrip() for l in log if '[cdp]' not in l]; print('\n'.join(x[:90])); sys.stdout.flush()
