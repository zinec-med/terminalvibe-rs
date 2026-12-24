function pageRuntime(key, main, findBoard) {
  const queue = [], pending = new Map();
  let seq = 0, wake = null, stopped = null, inputSent = false, ups = 0, upsWanted = 0, upWake = null;
  const push = m => { queue.push(m); if (wake) { const w = wake; wake = null; w(queue.splice(0)); } };
  const sleepRaw = ms => new Promise(r => setTimeout(r, ms));
  const onUp = e => { if (e.isTrusted) { ups++; upWake?.(); } };
  for (const t of ['keyup', 'pointerup']) addEventListener(t, onUp, { capture: true, passive: true });
  const call = (op, args) => {
    if (stopped) return Promise.reject(new Error(stopped));
    return new Promise((resolve, reject) => { const id = ++seq; pending.set(id, { resolve, reject }); push({ id, op, args }); });
  };
  // Input resolves once the page's own handlers have run (or after a short cap when the page hides the events).
  const input = async (op, args) => {
    const res = await call(op, args);
    inputSent = true;
    upsWanted += res?.ups || 0;
    if (ups < upsWanted) await Promise.race([new Promise(r => { upWake = () => { if (ups >= upsWanted) r(); }; }), sleepRaw(40)]);
    upWake = null; upsWanted = ups;
    await new Promise(r => { const c = new MessageChannel(); c.port1.onmessage = r; c.port2.postMessage(0); });
    return res?.value;
  };
  const point = (x, y) => {
    if (x && typeof x === 'object') {
      if (x.nodeType === 1) { const r = x.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; }
      return { x: x.x, y: x.y };
    }
    return { x, y };
  };
  const tv = {
    async frame(opts = {}) {
      // A frame taken right after input must already show it.
      if (inputSent) { inputSent = false; await Promise.race([new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))), sleepRaw(500)]); } // the cap is for a page that doesn't paint; a slow one needs the time
      const rect = opts.rect && opts.rect.nodeType === 1 ? (r => ({ x: r.x, y: r.y, width: r.width, height: r.height }))(opts.rect.getBoundingClientRect()) : opts.rect;
      const f = await call('frame', { ...opts, rect: rect && { x: rect.x, y: rect.y, width: rect.width, height: rect.height } });
      const bin = atob(f.rgb), px = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) px[i] = bin.charCodeAt(i);
      const at = (c, r) => { const i = (r * f.cols + c) * 3; return [px[i], px[i + 1], px[i + 2]]; };
      return {
        cols: f.cols, rows: f.rows, rgb: px, at,
        hex: (c, r) => '#' + at(c, r).map(v => v.toString(16).padStart(2, '0')).join(''),
        // Brightest channel (0–255) and colourfulness (0–255): enough to tell a piece from a dark or grey background.
        max: (c, r) => Math.max(...at(c, r)),
        sat: (c, r) => { const p = at(c, r); return Math.max(...p) - Math.min(...p); },
        map: fn => Array.from({ length: f.rows }, (_, r) => Array.from({ length: f.cols }, (_, c) => fn(at(c, r), c, r))),
        get text() { if (!f.text) throw new Error('f.text is only there up to 16384 cells; use f.at for a picture this big'); return f.text.rows; },
        palette: f.text?.palette,
      };
    },
    // The rect of a board of cols×rows square cells, in CSS pixels, ready for tv.frame({rect, cols, rows}); null if none is seen.
    async findGrid({ cols, rows, rect, minCell } = {}) {
      if (!(cols > 0 && rows > 0)) throw new Error('tv.findGrid needs cols and rows');
      const f = await tv.frame({ rect }), b = findBoard(f.rgb, f.cols, f.rows, cols, rows, minCell);
      const o = rect?.nodeType === 1 ? rect.getBoundingClientRect() : rect;
      return b && { x: b.x + Math.max(0, o?.x || 0), y: b.y + Math.max(0, o?.y || 0), width: b.width, height: b.height, cell: b.cell, score: Math.round(b.score * 100) / 100 };
    },
    press: (key, opts) => input('press', { ...opts, keys: Array.isArray(key) ? key : [key] }),
    down: key => input('down', { key }),
    up: key => input('up', { key }),
    type: text => input('type', { text: String(text) }),
    click: (x, y, opts) => input('click', { ...(x && typeof x === 'object' ? y : opts), ...point(x, y) }),
    move: (x, y) => input('move', point(x, y)),
    mouseDown: (x, y, opts) => input('mouseDown', { ...(x && typeof x === 'object' ? y : opts), ...point(x, y) }),
    mouseUp: (x, y, opts) => input('mouseUp', { ...(x && typeof x === 'object' ? y : opts), ...point(x, y) }),
    drag: (points, opts) => input('drag', { ...opts, points: Array.from(points || [], p => point(p)) }),
    wheel: (x, y, dx, dy) => input('wheel', { x, y, dx, dy }),
    sleep: async ms => { await sleepRaw(Math.max(0, ms || 0)); if (stopped) throw new Error(stopped); },
    async until(fn, opts = {}) {
      const end = performance.now() + (opts.timeoutMs ?? 5000);
      for (;;) {
        const v = await fn();
        if (v) return v;
        if (performance.now() >= end) return null;
        await tv.sleep(opts.everyMs ?? 16);
      }
    },
    log: (...a) => { push({ op: 'log', text: a.map(v => { if (typeof v === 'string') return v; try { return JSON.stringify(v); } catch { return String(v); } }).join(' ').slice(0, 1000) }); },
    get stopped() { return !!stopped; },
  };
  const settle = m => { for (const t of ['keyup', 'pointerup']) removeEventListener(t, onUp, { capture: true }); push(m); };
  const result = v => { if (v === undefined) return null; try { const s = JSON.stringify(v); return s === undefined ? String(v) : s.length > 50000 ? s.slice(0, 50000) + '…[truncated]' : JSON.parse(s); } catch { return String(v); } };
  Object.defineProperty(window, key, { configurable: true, enumerable: false, value: (replies, stop) => {
    if (stop && !stopped) { stopped = stop; for (const p of pending.values()) p.reject(new Error(stop)); pending.clear(); }
    for (const m of replies || []) { const p = pending.get(m.id); if (!p) continue; pending.delete(m.id); if (m.error) p.reject(new Error(m.error)); else p.resolve(m.value); }
    return queue.length ? queue.splice(0) : new Promise(r => { wake = r; });
  } });
  Promise.resolve().then(() => main(tv)).then(v => settle({ op: 'done', value: result(v) }), e => settle({ op: 'fail', error: String((e && e.stack) || e).slice(0, 2000) }));
}
