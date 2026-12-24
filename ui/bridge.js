// Runs in the UI page before its own scripts. It gives the original preload.js, which follows unchanged, the few
// Electron objects it uses, on top of one native function: `native(text)` sends, `native(fn)` receives.
const handlers = new Map(); // channel -> Set(listener)
const calls = new Map(); // id -> { ok, fail, channel }
let nextCall = 1;
const bytes = v => {
  const b = v instanceof ArrayBuffer ? new Uint8Array(v) : new Uint8Array(v.buffer, v.byteOffset, v.byteLength);
  return { $b64: b.toBase64 ? b.toBase64() : btoa(Array.from(b, c => String.fromCharCode(c)).join('')) };
};
const pack = (_k, v) => v instanceof ArrayBuffer || ArrayBuffer.isView(v) ? bytes(v) : v;
const post = (channel, args, id) => native(JSON.stringify({ i: id, c: channel, a: args }, pack));
// Agents write statements (const…, loops, a last line with the value) where the page takes one expression. Like a
// console: the value of the last expression is the result, unless the code returns one itself.
const parses = src => { try { new Function(src); return true; } catch { return false; } };
function scriptBody(code, call = '') {
  if (typeof code !== 'string' || !code.trim()) return code;
  const src = code.replace(/[;\s]+$/, '');
  if (parses(`(async(tv)=>(${src}\n))`)) return call ? `const __v=(${src}\n);return typeof __v==='function'?__v(${call}):__v` : `return (${src}\n)`;
  if (!parses(`(async(tv)=>{${code}\n})`)) try { new Function(`(async(tv)=>{\n${code}\n})`); } catch (err) { throw new Error(`The code does not parse: ${err.message}`); }
  for (let i = src.length - 1, tries = 0; i >= 0 && tries < 60; i--) {
    if (!';\n}'.includes(src[i])) continue;
    tries++;
    const tail = src.slice(i + 1);
    if (tail.trim() && parses(`(async(tv)=>(${tail}\n))`) && parses(`(async(tv)=>{${src.slice(0, i + 1)}\n})`)) return `${src.slice(0, i + 1)}\nreturn (${tail}\n)`;
  }
  return code;
}
const evalExpression = code => typeof code !== 'string' || parses(`(async()=>(${code.replace(/;\s*$/, '')}))`) ? code : `(async()=>{${scriptBody(code)}\n})()`;
// The agents' tool server marks what was written that way.
function prepareCode(req) {
  const p = req?.params;
  if (!p?.script) return true;
  delete p.script;
  try { if (req.method === 'run') p.code = scriptBody(p.code, 'tv'); else p.expression = evalExpression(p.expression);
    if (!p.parseOnly) return true;
    post('agent:result', [{ id: req.id, result: { expression: p.expression } }]); return false; } // for the other driver (harness.rs)
  catch (e) { post('agent:result', [{ id: req.id, error: e.message }]); return false; }
}
const emit = (channel, ...args) => {
  if (channel === 'agent:request' && !prepareCode(args[0])) return;
  for (const f of [...(handlers.get(channel) || [])]) { try { f({}, ...args); } catch (e) { console.error(e); } }
};
const invoke = (channel, ...args) => new Promise((ok, fail) => { const id = nextCall++; calls.set(id, { ok, fail, channel }); post(channel, args, id); });
native(text => {
  for (const [kind, key, value, more] of JSON.parse(text)) {
    if (kind === 'v') { if (more) emit(key, ...value); else emit(key, value); continue; }
    const c = calls.get(key);
    if (!c) continue;
    calls.delete(key);
    if (kind === 'r') c.ok(value); else c.fail(new Error(`Error invoking remote method '${c.channel}': Error: ${value}`));
  }
});
const ipcRenderer = {
  invoke, send: (channel, ...args) => post(channel, args),
  on(channel, f) { if (!handlers.has(channel)) handlers.set(channel, new Set()); handlers.get(channel).add(f); return this; },
  removeListener(channel, f) { handlers.get(channel)?.delete(f); return this; },
};
// A file dropped or dragged in: Chromium keeps its path from the page, the window sees it when the drag enters.
let dragged = [];
ipcRenderer.on('tv:dragged', (_e, files) => { dragged = files; });
const electron = {
  ipcRenderer,
  contextBridge: { exposeInMainWorld: (name, api) => { Object.defineProperty(window, name, { value: Object.freeze(api), enumerable: true }); } },
  webFrame: { isWordMisspelled: () => false, getWordSuggestions: () => [] }, // the window's own spell checker does this
  webUtils: { getPathForFile: f => dragged.find(p => p.slice(p.lastIndexOf('/') + 1) === f.name) || '' },
};
const process = { platform: PLATFORM };
const require = () => electron;

// ── Window frame ──
// The window has no frame of the system's: these are its buttons, its drag strip and its edges.
const FRAME_CSS = `
html { color-scheme: light !important; } /* a dark root is painted even where the page is empty, over the browser tabs */
body { color-scheme: var(--tv-scheme, dark); }
.titlebar-overlay-gap { width: 120px !important; }
#settings-overlay, #usage-overlay, #pulls-overlay { padding-top: 40px !important; }
#tv-frame { position: fixed; top: 0; right: 0; z-index: 2147483646; display: flex; height: 31px; -webkit-app-region: no-drag; }
#tv-frame button { all: unset; display: grid; place-items: center; width: 40px; height: 31px; color: #cdd6f4; }
#tv-frame button:hover { background: color-mix(in srgb, currentColor 14%, transparent); }
#tv-frame button:last-child:hover { background: #e5484d; color: #fff; }
.tv-edge { position: fixed; z-index: 2147483647; -webkit-app-region: no-drag; }
webview { display: flex; background: transparent !important; outline: none; }
`;
const icon = d => `<svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.1"><path d="${d}"/></svg>`;
const isDragStrip = el => { for (; el instanceof Element; el = el.parentElement) { const r = getComputedStyle(el).webkitAppRegion; if (r === 'drag') return true; if (r === 'no-drag') return false; } return false; };
function follow(e, edge) { // the window follows the pointer until it is released
  const x = e.screenX, y = e.screenY;
  let last = null, frame = 0, started = false;
  const move = ev => {
    if (!started && Math.hypot(ev.screenX - x, ev.screenY - y) < 3) return;
    if (!started) { started = true; post('tv:window', ['grab', edge]); }
    last = ev;
    frame ||= requestAnimationFrame(() => { frame = 0; post('tv:window', ['drag', last.screenX - x, last.screenY - y]); });
  };
  const end = () => { removeEventListener('pointermove', move, true); removeEventListener('pointerup', end, true); removeEventListener('blur', end); };
  addEventListener('pointermove', move, true);
  addEventListener('pointerup', end, true);
  addEventListener('blur', end);
}
let mouse = { x: 0, y: 0 };
addEventListener('mousemove', e => { mouse = { x: e.clientX, y: e.clientY }; }, { capture: true, passive: true });
addEventListener('mousedown', e => {
  mouse = { x: e.clientX, y: e.clientY };
  if (e.button !== 0 || !isDragStrip(e.target)) return;
  if (e.detail === 2) post('tv:window', ['maximize']); else follow(e, '');
}, true);
function buildFrame() {
  document.documentElement.style.setProperty('--tv-scheme', getComputedStyle(document.documentElement).colorScheme.replace('normal', 'light'));
  const style = document.createElement('style');
  style.textContent = FRAME_CSS;
  document.head.append(style);
  const box = document.createElement('div');
  box.id = 'tv-frame';
  for (const [name, label, d] of [['minimize', 'Minimize', 'M0 5h10'], ['maximize', 'Maximize', 'M.5.5h9v9h-9z'], ['close', 'Close', 'M0 0l10 10M10 0L0 10']]) {
    const b = document.createElement('button');
    b.title = label; b.setAttribute('aria-label', label); b.innerHTML = icon(d); b.tabIndex = -1;
    b.addEventListener('mousedown', e => e.preventDefault()); // the terminal keeps the focus
    b.addEventListener('click', () => post('tv:window', [name]));
    box.append(b);
  }
  document.body.append(box);
  for (const [edge, css] of [['n', 'top:0;left:8px;right:8px;height:4px'], ['s', 'bottom:0;left:8px;right:8px;height:4px'], ['w', 'left:0;top:8px;bottom:8px;width:4px'], ['e', 'right:0;top:8px;bottom:8px;width:4px'],
    ['nw', 'top:0;left:0;width:8px;height:8px'], ['ne', 'top:0;right:0;width:8px;height:8px'], ['sw', 'bottom:0;left:0;width:8px;height:8px'], ['se', 'bottom:0;right:0;width:8px;height:8px']]) {
    const d = document.createElement('div');
    d.className = 'tv-edge'; d.style.cssText = `${css};cursor:${edge}-resize`;
    d.addEventListener('mousedown', e => { if (e.button === 0) { e.preventDefault(); e.stopPropagation(); follow(e, edge); } });
    document.body.append(d);
  }
  ipcRenderer.on('tv:maximized', (_e, on) => { box.children[1].innerHTML = icon(on ? 'M2.5 2.5v-2h7v7h-2M.5 2.5h7v7h-7z' : 'M.5.5h9v9h-9z'); for (const d of document.querySelectorAll('.tv-edge')) d.hidden = on; });
}
const plainInvoke = ipcRenderer.invoke;
ipcRenderer.invoke = (channel, ...args) => channel === 'context-menu:popup' ? plainInvoke(channel, ...args, mouse) : plainInvoke(channel, ...args);
addEventListener('DOMContentLoaded', buildFrame, { once: true });
