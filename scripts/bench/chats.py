#!/usr/bin/env python3
"""Memory of each app with 0 to 5 agent chats: the tool server that each app starts for a chat, idle after its handshake.
The agents themselves (claude, codex...) are the same for both and not counted.
Usage: chats.py <original checkout> <folder with terminalvibe-desktop>     Needs a display."""
import subprocess,os,time,json,signal,sys,tempfile
O,RD=map(os.path.abspath,sys.argv[1:3]); S=tempfile.mkdtemp(prefix='tv-chats-'); EL=O+'/node_modules/electron/dist/electron'
open(S+'/main.js','w').write(f"const {{app}}=require('electron');Object.defineProperty(app,'isPackaged',{{get:()=>true}});require('module')._load({json.dumps(O+'/electron/main.js')},null,true)")
for f in (EL,RD+'/libcef.so',RD+'/terminalvibe-desktop'): # both from the disk cache: what is in it counts as mapped
    with open(f,'rb') as h:
        while h.read(1<<20): pass
def pss(p):
    m={l.split(':')[0]:int(l.split()[1])/1024 for l in open(f'/proc/{p}/smaps_rollup') if l.endswith('kB\n')}; return m['Pss'],m['Pss_Anon'],m['Pss_File']
def tree(ps):
    kids={}
    for q in filter(str.isdigit,os.listdir('/proc')):
        try: kids.setdefault(int(open(f'/proc/{q}/stat').read().rsplit(') ',1)[1].split()[1]),[]).append(int(q))
        except OSError: pass
    out=list(ps)
    for q in out: out+=kids.get(q,[])
    return [q for q in out if 'bash' not in open(f'/proc/{q}/cmdline').read().split('\0')[0]]
def total(ps): return tuple(round(sum(x)) for x in zip(*[pss(q) for q in tree(ps)]))
for which in ('original','rust'):
    e=which=='original'; h=f'{S}/{which}'; os.makedirs(h); env={**os.environ,'HOME':h,'XDG_CONFIG_HOME':h+'/.config','SHELL':'/bin/bash'}
    app=subprocess.Popen([EL,'--no-sandbox','--disable-gpu',S+'/main.js'] if e else [RD+'/terminalvibe-desktop','--no-sandbox','--disable-gpu'],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,start_new_session=True)
    time.sleep(5); procs=[]; row=[total([app.pid])[0]]
    cmd=[EL,O+'/electron/delegate-mcp.js'] if e else [RD+'/terminalvibe','mcp-tools']
    for i in range(5):
        p=subprocess.Popen(cmd,env={**env,**({'ELECTRON_RUN_AS_NODE':'1'} if e else {})},stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,start_new_session=True)
        p.stdin.write((json.dumps({'jsonrpc':'2.0','id':1,'method':'initialize','params':{'protocolVersion':'2024-11-05','capabilities':{},'clientInfo':{'name':'t','version':'1'}}})+'\n').encode()); p.stdin.flush()
        t=time.time(); ok=b'serverInfo' in p.stdout.readline(); ms=(time.time()-t)*1000
        assert ok,'no handshake'
        p.stdin.write(b'{"jsonrpc":"2.0","method":"notifications/initialized"}\n{"jsonrpc":"2.0","id":2,"method":"tools/list"}\n'); p.stdin.flush(); n=len(json.loads(p.stdout.readline())['result']['tools'])
        procs.append(p); time.sleep(1); row.append(total([app.pid]+[q.pid for q in procs])[0])
    one=pss(procs[-1].pid)
    print(f"{which:9} app + 0..5 chats: {row} MB | one tool server {one[0]:.0f} MB (anon {one[1]:.0f}), {n} tools, last answer {ms:.0f} ms",flush=True)
    for p in procs: os.killpg(p.pid,signal.SIGKILL)
    os.killpg(app.pid,signal.SIGKILL); time.sleep(1)
