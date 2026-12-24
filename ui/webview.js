// <webview>: in this window a browser tab's page is a native view of its own, under this (see-through) page. The element
// reports where it is, cuts a hole in what is painted behind it, and passes the pointer on. It has the methods and events
// of Electron's element that the UI uses.
const guests = new Map(); // id -> element
let nextGuest = 2; // 1 is this page
const guestCall = (op, id, ...args) => post('tv:guest', [op, id, ...args]);
const CURSORS = ['default', 'crosshair', 'pointer', 'text', 'wait', 'help', 'e-resize', 'n-resize', 'ne-resize', 'nw-resize', 's-resize', 'se-resize', 'sw-resize', 'w-resize', 'ns-resize', 'ew-resize', 'nesw-resize', 'nwse-resize', 'col-resize', 'row-resize',
  'all-scroll', 'all-scroll', 'all-scroll', 'all-scroll', 'all-scroll', 'all-scroll', 'all-scroll', 'all-scroll', 'all-scroll', 'move', 'vertical-text', 'cell', 'context-menu', 'alias', 'progress', 'no-drop', 'copy', 'none', 'not-allowed', 'zoom-in', 'zoom-out', 'grab', 'grabbing'];

class Guest {
  constructor(el) {
    this.el = el; this.id = 0; this.url = ''; this.title = ''; this.zoom = 0; this.back = this.forward = this.ready = this.muted = false; this.sent = '';
    // Stands for the element: added to and removed from the document with it.
    this.probe = nativeCreate('tv-guest-probe');
    this.probe.hidden = true;
    this.probe.guest = this;
    el.append(this.probe);
    this.shadow = { querySelector: () => (this.frame ||= nativeCreate('iframe')) }; // what Electron keeps inside its element
    this.pointer();
  }
  need() { if (!this.id) throw new Error('The WebView must be attached to the DOM and the dom-ready event emitted before this method can be called.'); return this.id; }
  attach() {
    if (this.id || !this.el.isConnected || !this.src) return;
    this.id = nextGuest++; this.ready = false; this.sent = '';
    guests.set(this.id, this.el);
    guestCall('create', this.id, this.src);
    track();
  }
  detach() {
    if (!this.id) return;
    guests.delete(this.id);
    guestCall('destroy', this.id);
    this.id = 0; this.ready = false;
    track();
  }
  load(url) { this.src = url; if (this.id) guestCall('load', this.id, url); else this.attach(); }
  fire(type, detail) { this.el.dispatchEvent(Object.assign(new Event(type, { cancelable: true }), detail)); }
  event(e) {
    const { type, id, ...d } = e;
    if (type === 'state') { this.back = d.back; this.forward = d.forward; this.loading = d.loading; this.fire(d.loading ? 'did-start-loading' : 'did-stop-loading', {}); return; }
    if (type === 'cursor') { this.el.style.cursor = CURSORS[d.cursor] || 'default'; return; }
    if (type === 'focus') { if (document.activeElement !== this.el) HTMLElement.prototype.focus.call(this.el, { preventScroll: true }); this.fire('focus', {}); return; }
    if (type === 'did-navigate' || type === 'did-navigate-in-page') this.url = d.url;
    if (type === 'page-title-updated') this.title = d.title;
    if (type === 'dom-ready') this.ready = true;
    if (type === 'devtools-closed') this.devtools = false;
    if (type === 'render-process-gone') this.ready = false;
    this.fire(type, d);
  }
  pointer() {
    const el = this.el;
    const at = e => { const r = el.getBoundingClientRect(); return [Math.round(e.clientX - r.x), Math.round(e.clientY - r.y), (e.shiftKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.altKey ? 4 : 0) | (e.metaKey ? 8 : 0) | (e.buttons << 4)]; };
    let next = null, frame = 0;
    const flush = () => { cancelAnimationFrame(frame); frame = 0; if (next && this.id) guestCall('move', this.id, ...next, 0); next = null; };
    el.addEventListener('pointerdown', e => { try { el.setPointerCapture(e.pointerId); } catch {} });
    el.addEventListener('mousemove', e => { next = at(e); frame ||= requestAnimationFrame(flush); });
    el.addEventListener('mouseleave', e => { flush(); if (this.id) guestCall('move', this.id, ...at(e), 1); });
    el.addEventListener('mousedown', e => { flush(); e.preventDefault(); if (!this.id) return; el.focus({ preventScroll: true }); guestCall('button', this.id, ...at(e), e.button, 0, Math.max(1, e.detail)); });
    el.addEventListener('mouseup', e => { flush(); if (this.id) guestCall('button', this.id, ...at(e), e.button, 1, Math.max(1, e.detail)); });
    el.addEventListener('wheel', e => { e.preventDefault(); if (!this.id) return; const k = e.deltaMode ? 40 : 1; guestCall('wheel', this.id, ...at(e), Math.round(-e.deltaX * k), Math.round(-e.deltaY * k)); }, { passive: false });
    el.addEventListener('contextmenu', e => e.preventDefault());
  }
}
const cdp = (id, method, params = {}) => ipcRenderer.invoke('tv:cdp', id, method, params);
const guestOf = el => el._tvGuest;
class WebView extends HTMLElement {
  get src() { return guestOf(this).src || ''; }
  set src(v) { nativeSetAttribute.call(this, 'src', String(v)); guestOf(this).load(String(v)); }
  setAttribute(k, v) { if (String(k).toLowerCase() === 'src') this.src = v; else super.setAttribute(k, v); }
  get shadowRoot() { return guestOf(this).shadow; }
  focus(o) { super.focus(o); const g = guestOf(this); if (g.id) guestCall('focus', g.id); }
  blur() { super.blur(); guestCall('focus', 1); }
  getWebContentsId() { return guestOf(this).need(); }
  getURL() { const g = guestOf(this); g.need(); return g.url || g.src || ''; }
  getTitle() { const g = guestOf(this); g.need(); return g.title; }
  loadURL(url) { const g = guestOf(this); g.need(); g.load(String(url)); return Promise.resolve(); }
  reload() { guestCall('reload', guestOf(this).need(), false); }
  reloadIgnoringCache() { guestCall('reload', guestOf(this).need(), true); }
  stop() { guestCall('stop', guestOf(this).need()); }
  goBack() { guestCall('back', guestOf(this).need()); }
  goForward() { guestCall('forward', guestOf(this).need()); }
  canGoBack() { const g = guestOf(this); g.need(); return g.back; }
  canGoForward() { const g = guestOf(this); g.need(); return g.forward; }
  isLoading() { return !!guestOf(this).loading; }
  getZoomLevel() { const g = guestOf(this); g.need(); return g.zoom; }
  setZoomLevel(n) { const g = guestOf(this); g.need(); g.zoom = Number(n) || 0; guestCall('zoom', g.id, g.zoom); }
  getZoomFactor() { return 1.2 ** this.getZoomLevel(); }
  setZoomFactor(f) { this.setZoomLevel(Math.log(f) / Math.log(1.2)); }
  setAudioMuted(on) { const g = guestOf(this); g.need(); g.muted = !!on; guestCall('mute', g.id, g.muted); }
  isAudioMuted() { return guestOf(this).muted; }
  isDevToolsOpened() { return !!guestOf(this).devtools; }
  openDevTools() { guestCall('devtools', guestOf(this).need(), true); guestOf(this).devtools = true; }
  closeDevTools() { guestCall('devtools', guestOf(this).need(), false); }
  findInPage(text, o = {}) { const g = guestOf(this); g.find = (g.find || 0) + 1; guestCall('find', g.need(), String(text), o.forward !== false, !!o.matchCase, !!o.findNext); return g.find; }
  stopFindInPage(action) { guestCall('find-stop', guestOf(this).need(), action === 'clearSelection'); }
  async executeJavaScript(code, gesture = false) {
    const r = await cdp(guestOf(this).need(), 'Runtime.evaluate', { expression: String(code), awaitPromise: true, returnByValue: true, userGesture: !!gesture });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text || 'Script failed to execute');
    return r.result?.value;
  }
  insertCSS(css) { return this.executeJavaScript(`{ const s = document.createElement('style'); s.textContent = ${JSON.stringify(css)}; document.documentElement.append(s); }`); }
  async capturePage(rect) {
    const clip = rect && { x: rect.x, y: rect.y, width: rect.width, height: rect.height, scale: 1 };
    const { data } = await cdp(guestOf(this).need(), 'Page.captureScreenshot', { format: 'png', ...(clip ? { clip } : {}) });
    return { isEmpty: () => !data, toDataURL: () => `data:image/png;base64,${data}`, toPNG: () => Uint8Array.from(atob(data), c => c.charCodeAt(0)) };
  }
}
const nativeCreate = document.createElement.bind(document);
const nativeSetAttribute = Element.prototype.setAttribute;
document.createElement = (name, options) => {
  const el = nativeCreate(name, options);
  if (String(name).toLowerCase() === 'webview') { Object.setPrototypeOf(el, WebView.prototype); el.tabIndex = -1; Object.defineProperty(el, '_tvGuest', { value: new Guest(el) }); }
  return el;
};
customElements.define('tv-guest-probe', class extends HTMLElement {
  connectedCallback() { this.guest?.attach(); }
  disconnectedCallback() { this.guest?.detach(); } // moved or removed: Electron ends the page too, and starts a new one
});
ipcRenderer.on('tv:guest', (_e, e) => { const el = guests.get(e.id); if (el) guestOf(el).event(e); });

// ── Where the pages are ──
const ROUND = Math.round;
let watching = null, settling = 0;
/** Look now, and on every frame for a while after something moved: panes slide and are dragged. */
function track() { settling = performance.now() + 400; if (!watching?.frame) step(); }
function step() {
  watching ||= { frame: 0, timer: 0, seen: new Set(), ro: new ResizeObserver(track) };
  for (const el of watching.seen) if (guests.get(guestOf(el).id) !== el) { watching.ro.unobserve(el); watching.seen.delete(el); }
  for (const el of guests.values()) if (!watching.seen.has(el)) { watching.seen.add(el); watching.ro.observe(el); }
  const moved = place();
  if (moved) settling = performance.now() + 400;
  clearTimeout(watching.timer);
  watching.frame = 0;
  if (!guests.size) return;
  if (performance.now() < settling) watching.frame = requestAnimationFrame(step); else watching.timer = setTimeout(step, 200);
}
for (const t of ['resize', 'transitionrun', 'animationstart', 'pointerdown', 'scroll', 'click', 'keydown']) addEventListener(t, () => { if (guests.size) track(); }, { capture: true, passive: true });
let lastHoles = '';
function place() {
  const holes = [];
  let moved = false;
  for (const el of guests.values()) {
    const g = guestOf(el), r = el.getBoundingClientRect();
    const box = { x: ROUND(r.x), y: ROUND(r.y), w: ROUND(r.right) - ROUND(r.x), h: ROUND(r.bottom) - ROUND(r.y) };
    const there = box.w > 0 && box.h > 0 && el.checkVisibility({ visibilityProperty: true });
    const shown = there && el.checkVisibility({ opacityProperty: true }) && box.x < innerWidth && box.y < innerHeight && box.x + box.w > 0 && box.y + box.h > 0;
    const mode = shown ? 1 : there ? 2 : 0; // 2: see-through, for an agent that works in a tab nobody looks at
    const key = `${box.x},${box.y},${box.w},${box.h},${mode}`;
    if (key !== g.sent) { g.sent = key; moved = true; guestCall('place', g.id, box.x, box.y, box.w, box.h, mode); }
    if (shown) holes.push({ el, ...box });
  }
  const key = holes.map(h => guestOf(h.el).sent).join('|') + getComputedStyle(document.documentElement).getPropertyValue('--bg') + document.documentElement.className + document.body.className;
  if (moved || key !== lastHoles || holes.some(covered)) { lastHoles = key; punch(holes); }
  return moved;
}
// What is painted behind a page's place would hide it. Each such background is drawn as strips around the holes instead.
/** Has the UI painted something behind a page since the hole was cut? */
function covered(h) {
  const bad = el => punched.has(el) ? !ours(el) : !CLEAR.test(getComputedStyle(el).backgroundColor);
  for (let el = h.el.parentElement; el; el = el.parentElement) if (bad(el)) return true;
  return below(h).some(bad);
}
/** The layers under a page. Some are missed while a dialog is open, as they take no pointer then: hence the look at every step. */
function below(h) {
  const stack = document.elementsFromPoint(h.x + h.w / 2, h.y + h.h / 2), i = stack.indexOf(h.el);
  return i < 0 ? [] : stack.slice(i + 1);
}
const CLEAR = /, 0\)$|\/ 0\)$|^transparent$/;
const ours = el => el.style.getPropertyPriority('background-color') === 'important' || el.style.getPropertyPriority('clip-path') === 'important';
const punched = new Map(); // element -> the inline background it had
function punch(holes) {
  const behind = new Map(); // element -> its holes
  for (const [el, old] of punched) if (ours(el)) { for (const [k, v] of Object.entries(old)) if (v) el.style.setProperty(k, ...v); else el.style.removeProperty(k); }
  punched.clear();
  for (const h of holes) {
    const add = el => { if (!behind.has(el)) behind.set(el, []); behind.get(el).push(h); };
    for (let el = h.el.parentElement; el; el = el.parentElement) add(el);
    // Layers that are no ancestors but lie below it (a pane's background picture).
    for (const el of below(h)) if (!behind.has(el) && !el.contains(h.el)) add(el);
  }
  const keep = (el, ...keys) => punched.set(el, Object.fromEntries(keys.map(k => [k, el.style.getPropertyValue(k) ? [el.style.getPropertyValue(k), el.style.getPropertyPriority(k)] : null])));
  const todo = [];
  for (const [el, list] of behind) {
    const c = getComputedStyle(el), image = c.backgroundImage !== 'none', color = c.backgroundColor;
    if (!image && CLEAR.test(color)) continue;
    const r = el.getBoundingClientRect(), bl = parseFloat(c.borderLeftWidth) || 0, bt = parseFloat(c.borderTopWidth) || 0;
    const root = el === document.documentElement || el === document.body; // painted on the whole window
    const W = root ? innerWidth : r.width - bl - (parseFloat(c.borderRightWidth) || 0), H = root ? innerHeight : r.height - bt - (parseFloat(c.borderBottomWidth) || 0);
    todo.push([el, color, image || !el.contains(list[0].el), strips(W, H, list.map(h => [h.x - (root ? 0 : r.x + bl), h.y - (root ? 0 : r.y + bt), h.w, h.h]))]);
  }
  for (const [el, color, clip, s] of todo) {
    if (clip && !el.contains(holes.find(h => behind.get(el).includes(h)).el)) {
      keep(el, 'clip-path');
      el.style.setProperty('clip-path', `path(evenodd, "${s.map(([x, y, w, h]) => `M${x} ${y}h${w}v${h}h${-w}z`).join('')}")`, 'important');
      continue;
    }
    keep(el, 'background-color', 'background-image', 'background-position', 'background-size', 'background-repeat', 'background-attachment', 'background-origin');
    const set = (k, v) => el.style.setProperty(k, v, 'important');
    set('background-color', 'transparent');
    set('background-image', s.length ? s.map(() => `linear-gradient(${color},${color})`).join() : 'none');
    set('background-position', s.map(([x, y]) => `${x}px ${y}px`).join() || '0 0');
    set('background-size', s.map(([, , w, h]) => `${w}px ${h}px`).join() || 'auto');
    set('background-repeat', 'no-repeat'); set('background-attachment', 'scroll'); set('background-origin', 'padding-box');
  }
}
/** A W×H box without the holes, as rectangles. */
function strips(W, H, holes) {
  const ys = [...new Set([0, H, ...holes.flatMap(h => [h[1], h[1] + h[3]])])].filter(y => y >= 0 && y <= H).sort((a, b) => a - b), out = [];
  for (let i = 1; i < ys.length; i++) {
    const y = ys[i - 1], h = ys[i] - y;
    let x = 0;
    for (const [hx, , hw] of holes.filter(o => o[1] <= y && o[1] + o[3] >= ys[i]).sort((a, b) => a[0] - b[0])) { if (hx > x) out.push([x, y, Math.min(hx, W) - x, h]); x = Math.max(x, hx + hw); }
    if (x < W) out.push([x, y, W - x, h]);
  }
  return out.filter(r => r[2] > 0 && r[3] > 0);
}

