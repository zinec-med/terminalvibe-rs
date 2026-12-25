#!/usr/bin/env python3
"""Can a phone control this app here? Starts it with a home of its own and does what the phone does.
  python scripts/release/phone-look.py path/to/terminalvibe-native [port]
The app must need no phone or agent for it: only what the window and this computer give is asked."""
import json, os, struct, subprocess, sys, tempfile, time, urllib.error, urllib.request
from pathlib import Path

app, port = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 17695
home = Path(tempfile.mkdtemp()).resolve(); work = home / "work"; work.mkdir()
(home / ".terminalvibe").mkdir()
key = "look0123456789abcdef0123"
(home / ".terminalvibe" / "mobile.json").write_text(json.dumps({"port": port, "enabled": True, "token": key}))
(work / "hello.txt").write_text("one\n")
for c in (["init", "-q"], ["add", "."], ["-c", "user.name=a", "-c", "user.email=a@example.com", "commit", "-qm", "First"]):
    subprocess.run(["git", "-C", str(work), *c], check=True)
(work / "hello.txt").write_text("two\n")
env = {**os.environ, "HOME": str(home), "USERPROFILE": str(home)}
net = urllib.request.build_opener(urllib.request.ProxyHandler({}))
failed = []

def raw(path, body=None, token=key, wait=40):
    q = urllib.request.Request(f"http://127.0.0.1:{port}/api/{path}", None if body is None else json.dumps(body).encode(), {"Authorization": f"Bearer {token}", "Content-Type": "application/json"})
    try: return net.open(q, timeout=wait).read()
    except urllib.error.HTTPError as e: raise RuntimeError(f"{path}: {e.code} {e.read().decode()[:300]}") from None
def window(what, *a): return json.loads(raw(f"window/{what}", {"args": a}) or "null")
def ask(what, *a): return json.loads(raw("do", {"what": what, "args": a}) or "null")
def look(since=0):
    b = raw(f"screen?viewer=look&since={since}&width=0"); n = struct.unpack("<I", b[:4])[0]; h = json.loads(b[4:4 + n])
    assert sum(p["size"] for p in h["parts"]) == len(b) - 4 - n, "the picture is cut"
    return h
def until(what, f, wait=30):
    end = time.time() + wait
    while True:
        try: v = f()
        except (RuntimeError, OSError): v = None
        if v: return v
        assert time.time() < end, f"{what} didn't come"
        time.sleep(0.4)
def check(name):
    def run(f):
        try: print(f"ok      {name}  {f() or ''}", flush=True)
        except Exception as e: failed.append(name); print(f"FAILED  {name}: {type(e).__name__} {e}", flush=True)
    return run
def value(name): return next(r["value"] for c in window("settings") for g in c["groups"] for r in g["rows"] if r.get("key") == name)

p = subprocess.Popen([app], env=env, cwd=work)
try:
    until("the app", lambda: raw("ping"), 60); time.sleep(3)
    @check("only with the token")
    def _():
        try: raw("can", token="wrong")
        except RuntimeError as e: assert " 401 " in str(e), e
        else: raise AssertionError("anyone may")
    @check("it can be controlled")
    def _(): c = json.loads(raw("can")); assert c["window"]; return f'{len(c["window"]["methods"])} methods, {len(c["do"])} operations'
    @check("its picture")
    def _(): h = look(); assert h["parts"]; return {k: v for k, v in h.items() if k in ("w", "h", "n")}
    @check("a new tab, and only what changed of the picture")
    def _():
        n = look()["n"]; made = window("new", "terminal"); assert made["tab"] in json.dumps(window("tree"))
        until("a change", lambda: look(n)["parts"]); assert window("menu", "tab", made["tab"])["menu"]
    @check("typing into its terminal")
    def _():
        # The same words for every shell. The shell may still start: typed again until it answers.
        def typed():
            window("hand", [{"t": "text", "s": f"echo typed > \"{home / 'typed.txt'}\""}, {"t": "key", "k": "Enter"}]); time.sleep(2)
            return (home / "typed.txt").exists()
        until("what was typed", typed, 60)
    @check("a click")
    def _():
        h = look(); w = window("hand", [{"t": "move", "x": h["w"] / 2, "y": h["h"] / 2}, {"t": "down", "x": h["w"] / 2, "y": h["h"] / 2, "b": 2}, {"t": "up", "x": h["w"] / 2, "y": h["h"] / 2, "b": 2}])
        assert w is True, w
        until("the menu", lambda: look(h["n"])["parts"]); window("hand", [{"t": "key", "k": "Escape"}])
    @check("a setting, there and back")
    def _():
        was = value("cursorBlink"); window("set", "cursorBlink", not was); assert value("cursorBlink") is (not was)
        window("set", "cursorBlink", was); assert value("cursorBlink") is was
    @check("files")
    def _(): assert "hello.txt" in json.dumps(ask("fs:list-dir", str(work)))
    @check("Git")
    def _(): v = ask("git:status", str(work)); assert "hello.txt" in json.dumps(v), v
    @check("tasks")
    def _(): v = ask("tasks:list"); assert v, v
    @check("shells")
    def _(): v = ask("shell:list"); assert v, v; return len(v)
    @check("commands, themes, snippets, history, usage")
    def _():
        assert window("commands") and window("themes"); window("snippets"); window("history"); ask("usage:stats")
    @check("it still runs")
    def _(): time.sleep(1); assert p.poll() is None, f"it ended with {p.returncode}"
    log = home / ".terminalvibe" / "native-error.log"
    if log.exists(): print(log.read_text(errors="replace")[-3000:])
finally:
    subprocess.run(["taskkill", "/T", "/F", "/PID", str(p.pid)], capture_output=True) if os.name == "nt" else p.terminate()
sys.exit(f"Failed: {', '.join(failed)}" if failed else 0)
