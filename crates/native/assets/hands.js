// What the original's page code (hands.z) finds around it: timers, the app's calls, the browser tabs and the pages
// beside chats. All of it is carried out in Rust (hands.rs, pointer.rs).
const window = globalThis, document = { hidden: false, getElementById: () => null };
const actOnBrowserPage = Object.assign(() => {}, { _tvSrc: __act }), snapshotBrowserPage = Object.assign(() => {}, { _tvSrc: __snapshot });
const waits = new Map(), timers = new Map();
let count = 0;
const native = (op, ...a) => new Promise((ok, no) => { const id = ++count; waits.set(id, [ok, no]); __native(id, op, JSON.stringify(a)); });
globalThis.__done = (id, ok, v) => { const w = waits.get(id); waits.delete(id); if (w) ok ? w[0](v === '' ? undefined : JSON.parse(v)) : w[1](new Error(v)); };
globalThis.setTimeout = (f, ms = 0, ...a) => { const id = ++count; timers.set(id, () => f(...a)); __timer(id, Math.max(0, Number(ms) || 0)); return id; };
globalThis.clearTimeout = id => { timers.delete(id); };
globalThis.__fire = id => { const f = timers.get(id); timers.delete(id); f?.(); };
globalThis.requestAnimationFrame = f => setTimeout(f, 16);
globalThis.URL = class URL { constructor(t) { const r = __url(String(t)); if (!r) throw new TypeError('Invalid URL'); Object.assign(this, JSON.parse(r)); } toString() { return this.href; } };
const page_call = (ch, target, ...a) => native('page', ch, [target, ...a]);
const plain = o => JSON.parse(JSON.stringify(o ?? null));
window.electronAPI = {
  browserInput: (t, op) => page_call('browser:input', t, op), browserInputAbort: t => page_call('browser:input-abort', t),
  browserRun: (t, o) => page_call('browser:run', t, o), browserCapture: (t, o) => page_call('browser:capture', t, o),
  browserFrames: (t, outline) => page_call('browser:frames', t, outline), browserLogs: t => page_call('browser:logs', t),
  browserNetIdle: (t, o) => page_call('browser:net-idle', t, o), browserTargetId: t => page_call('browser:targetId', t),
  onBrowserCursorEvent: () => {},
};

/** A page as the original's <webview>. */
class WebView {
  constructor(page) { this.page = page; this.tagName = 'WEBVIEW'; this.heard = new Map(); }
  getWebContentsId() { return this.page.wc; }
  getURL() { return this.page.url; }
  getTitle() { return this.page.title; }
  canGoBack() { return this.page.back; }
  canGoForward() { return this.page.forward; }
  get clientWidth() { return this.page.w; }
  get clientHeight() { return this.page.h; }
  goBack() { __say(this.page.key, 'back', '{}'); }
  goForward() { __say(this.page.key, 'forward', '{}'); }
  reload() { __say(this.page.key, 'reload', '{}'); }
  stop() { __say(this.page.key, 'stop', '{}'); }
  async loadURL(url) { this.page.go(url); }
  set src(url) { this.page.go(url); }
  focus() {}
  blur() {}
  addEventListener(n, f) { let l = this.heard.get(n); if (!l) this.heard.set(n, l = new Set()); l.add(f); }
  removeEventListener(n, f) { this.heard.get(n)?.delete(f); }
  tell(n, e) { for (const f of [...this.heard.get(n) || []]) f(e); }
  async executeJavaScript(code) {
    const p = this.page;
    if (!p.up) {
      if (!p.url || p.url === 'about:blank') throw new Error('Browser page has not been opened or loaded');
      await new Promise((ok, no) => {
        const over = setTimeout(() => done(new Error('Browser page is not ready')), 20000);
        const done = e => { clearTimeout(over); for (const n of ['did-navigate', 'dom-ready', 'did-stop-loading']) this.removeEventListener(n, good); this.removeEventListener('did-fail-load', bad); e ? no(e) : ok(); };
        const good = () => done(), bad = e => { if (e?.errorCode !== -3) done(new Error(e?.errorDescription || 'Load failed')); };
        for (const n of ['did-navigate', 'dom-ready', 'did-stop-loading']) this.addEventListener(n, good);
        this.addEventListener('did-fail-load', bad);
      });
    }
    const r = await native('cdp', p.wc, 'Runtime.evaluate', { expression: String(code), awaitPromise: true, returnByValue: true, userGesture: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text || 'Script failed to execute');
    return r.result?.value;
  }
}

// ── The cursor over a page: what the page code calls on its host ──
function cursorHost(host, page) {
  const say = (what, o = {}) => __say(page.key, what, JSON.stringify({ icon: host._agentIconHtml || '', ...o }));
  const gone = new Map(); // notes: what to do when one is taken away
  let batch = null, single = null, timer = 0, asking = false, seq = 0, still = 0, busy = false, shown = false, notes = 0;
  const stop = () => { seq++; clearTimeout(timer); timer = 0; batch = single = null; asking = false; };
  const next = (ms, n) => { clearTimeout(timer); timer = setTimeout(() => void look(n), ms); };
  // The cursor and the notes stay on what they mean while the page scrolls: looked at often while it moves.
  async function look(n) {
    timer = 0;
    if (n !== seq || asking || (!batch && !single)) return;
    if (!shown || busy) return next(shown ? 120 : 1000, n);
    asking = true;
    let moving = false;
    try {
      const s = batch ? await batch().catch(() => null) : await single().then(aim => aim?.found ? { cur: aim, moving: aim.moving } : null, () => null);
      if (n !== seq) return;
      if (s && !s.__tvError) { moving = !!s.moving; if (s.cur || s.notes) say('follow', { cur: s.cur, notes: s.notes, moving }); }
    } finally {
      asking = false;
      if (n === seq && (batch || single)) { still = moving ? 0 : still + 1; next(moving ? 24 : still > 8 ? 1000 : 300, n); }
    }
  }
  const start = () => { if (!timer && !asking) next(80, seq); };
  Object.assign(host, {
    _liveAgentCursor() {},
    _animateAgentCursor: aim => { shown = true; return native('animate', page.key, { icon: host._agentIconHtml || '', ...plain(aim) }); },
    _agentCursorPulse: kind => say('pulse', { kind }),
    _setAgentCursorPressed: on => say('pressed', { on: !!on }),
    _setAgentBusy: on => { on = !!on; const was = busy; busy = on; if (on) shown = true; say('busy', { on }); if (was && !on && (batch || single)) next(16, seq); },
    _agentStepFailed: (label, reason) => say('failed', { label, reason }),
    _agentOpening: url => { shown = true; say('opening', { url }); },
    _hideAgentCursor: (now, o) => { if (!now) return; stop(); say('hide', plain(o) || {}); },
    _clearAgentAnnotations: () => { say('unnote'); },
    _agentAnnotate: s => {
      if (!s?.viewport?.w || !s?.viewport?.h || typeof s.text !== 'string' || !s.text) return false;
      const id = String(s.id || 'main').slice(0, 40);
      gone.get(id)?.(); gone.delete(id);
      if (s.onRemove) gone.set(id, s.onRemove);
      shown = true; say('note', { ...plain(s), id }); start();
      return true;
    },
    _followAgentTarget: f => { single = typeof f === 'function' ? f : null; if (single) start(); },
    _followAgentBatch: f => { batch = typeof f === 'function' ? f : null; if (batch) start(); },
    _stopAgentFollow: stop,
    _noteGone: id => { gone.get(id)?.(); gone.delete(id); },
    _over: () => { shown = false; stop(); },
  });
}

// ── The tabs and pages there are ──
const panes = new Map(), pages = new Map();
function pageOf(s, owner) {
  let p = pages.get(s.key);
  if (!p) {
    p = { key: s.key, up: false, go(url) { this.url = url; this.up = false; __say(this.key, 'go', JSON.stringify({ url })); } };
    p.view = new WebView(p);
    if (owner.type === 'browser') { p.host = owner; owner.page = p; }
    else {
      p.host = p;
      p.querySelector = q => q.includes('webview') ? p.view : q.includes('url') ? { get value() { return p.url; }, set value(_) {} } : { clientWidth: p.w, clientHeight: p.h };
    }
    cursorHost(p.host, p);
    pages.set(s.key, p);
  }
  const { takeover, left, ...rest } = s;
  Object.assign(p, rest);
  if (takeover !== undefined) p.host._tvTakeover = takeover;
  if (left !== undefined) p.host._tvLeft = left;
  p._webTabId = s.tabId; p._webReady = true;
  return p;
}
globalThis.__sync = json => {
  const s = JSON.parse(json);
  let t = panes.get(s.id);
  if (!t) {
    t = { id: s.id, type: s.type };
    if (s.type === 'browser') {
      t.browserContainer = { querySelector: q => q.includes('surface') ? t.page?.view : { clientWidth: t.page?.w, clientHeight: t.page?.h }, classList: { contains: () => !!t.page?.hidden } };
      t._loadUrl = async url => { t.url = url; t.page.go(url); };
    } else t.threadHistory = true;
    panes.set(s.id, t);
  }
  t.wsId = s.wsId; t.seen = s.seen; t.pages = s.pages.map(p => pageOf(p, t));
  if (t.page) t.url = t.page.url;
};
/** Something happened in a page. */
globalThis.__event = (key, name, json) => {
  const p = pages.get(key), e = JSON.parse(json);
  if (!p) return;
  if (name === 'closed') { p.host._over(); pages.delete(key); for (const t of panes.values()) t.pages = t.pages?.filter(x => x !== p); return; }
  if (name === 'takeover') { p.host._tvTakeover = e.on; if (e.on) { stopBrowserRun(p.host, 'The user took control of the page'); page_call('browser:input-abort', { webContentsId: p.wc }).catch(() => {}); } return; }
  if (name === 'over') return p.host._over();
  if (name === 'stop-run') { stopBrowserRun(p.host, e.reason); page_call('browser:input', { webContentsId: p.wc }, { op: 'releaseAll', silentCursor: true }).catch(() => {}); return; }
  if (name === 'note-gone') return p.host._noteGone(e.id);
  if (name === 'state') { Object.assign(p, e); return; }
  if (e.url !== undefined) p.url = e.url;
  if (name === 'did-navigate' || name === 'did-navigate-in-page' || name === 'did-fail-load') p.up = true;
  if (p.host.type === 'browser') p.host.url = p.url;
  p.view.tell(name, e);
};
const paneOf = p => { const t = panes.get(p.paneId); if (!t) throw new Error('Unknown paneId'); return t; };
const agentWebTabId = p => p?._webTabId || null;
const chatPanelWebPages = t => t?.pages || [];
const panelHostSeen = t => !!t.seen;
const activateChatPanelTab = (page, byAgent) => { for (const t of panes.values()) if (t.pages?.includes(page)) for (const p of t.pages) { p.hidden = p !== page; if (p === page) p._tvLeft = false; } __say(page.key, 'front', '{}'); };
function chatPanelWebPage(t, tabId) {
  const l = chatPanelWebPages(t);
  if (!l.length) return null;
  if (!tabId) return l.find(p => !p.hidden) || l[0];
  const p = l.find(p => agentWebTabId(p) === String(tabId));
  if (!p) return null;
  if (p.hidden && !p._tvLeft && panelHostSeen(t)) activateChatPanelTab(p, true);
  return p;
}
const chatPanelWebUrl = t => chatPanelWebPage(t)?.url || null;
const openChatBrowserPanel = (t, url) => { const p = pageOf({ ...JSON.parse(__new(t.id, url)), url, title: '', w: 1, h: 1, back: false, forward: false }, t); for (const o of t.pages) o.hidden = true; t.pages.push(p); p.hidden = !t.seen; return p; };
const agentCardIcon = (caller, owner, as) => as || 'pane:' + (caller || owner.id);
const registerLiveAgentCursor = (nt, host) => { if (host) host._agentCursorNativeTarget = nt; };
const stopBrowserRun = (host, reason) => { const nt = host?._agentCursorNativeTarget; if (nt) window.electronAPI.browserRun(nt, { stopAny: true, reason }).catch(() => {}); };
const chatRightPanelHost = t => t;
const saveState = () => {};
globalThis.__ask = json => {
  const { id, method, params } = JSON.parse(json);
  handleAgentRequest({ method, params }).then(result => __answer(JSON.stringify({ id, result: result ?? null })), e => __answer(JSON.stringify({ id, error: String(e?.message || e) || 'Unknown error' })));
};
