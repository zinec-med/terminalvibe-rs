// Runs in the page: what stands on its canvas (no specs), or draws on it. null: no canvas of any size. Excalidraw takes
// shapes themselves; on any other canvas the answer is { strokes }, which the host draws with the mouse. Places are pixels
// of the view, as in clicks.
(specs, look) => {
  const NAMES = { black: ['#1e1e1e', '#343a40'], gray: ['#868e96', '#ced4da'], grey: ['#868e96', '#ced4da'], white: ['#ffffff', '#ffffff'], red: ['#e03131', '#ff8787'], pink: ['#c2255c', '#faa2c1'], purple: ['#9c36b5', '#da77f2'], blue: ['#1971c2', '#74c0fc'], cyan: ['#0c8599', '#66d9e8'], teal: ['#099268', '#63e6be'], green: ['#2f9e44', '#69db7c'], yellow: ['#f08c00', '#ffe066'], orange: ['#e8590c', '#ffa94d'], brown: ['#846358', '#a1887f'] };
  const color = (c, i) => !c ? null : /^#[0-9a-f]{3,8}$/i.test(c) ? c : (NAMES[c.toLowerCase()] || [])[i] || null;
  const root = document.querySelector('.excalidraw');
  let app = null;
  if (root) {
    const key = Object.keys(root).find(k => k.startsWith('__reactFiber$'));
    for (let f = key && root[key]; f; f = f.return) { const n = f.stateNode; if (n && n.scene && typeof n.scene.getNonDeletedElements === 'function' && typeof n.updateScene === 'function' && n.state) { app = n; break; } }
  }
  const big = [...document.querySelectorAll('canvas')].map(c => c.getBoundingClientRect()).filter(r => r.width > 250 && r.height > 200).sort((a, b) => b.width * b.height - a.width * a.height)[0];
  if (!app && !big) return null;
  const r0 = Math.round;
  if (!app) {
    if (look) return { app: '', area: [r0(big.left), r0(big.top), r0(big.right), r0(Math.max(big.top + 200, Math.min(big.bottom, innerHeight - 190)))] };
    const strokes = [], left = [];
    for (const s of specs) {
      const p = s.at, w = s.w, h = s.h;
      if (s.kind === 'rect') strokes.push([[p[0][0], p[0][1]], [p[0][0] + w, p[0][1]], [p[0][0] + w, p[0][1] + h], [p[0][0], p[0][1] + h], [p[0][0], p[0][1]]]);
      else if (s.kind === 'diamond') strokes.push([[p[0][0] + w / 2, p[0][1]], [p[0][0] + w, p[0][1] + h / 2], [p[0][0] + w / 2, p[0][1] + h], [p[0][0], p[0][1] + h / 2], [p[0][0] + w / 2, p[0][1]]]);
      else if (s.kind === 'ellipse') strokes.push(Array.from({ length: 37 }, (_, i) => [p[0][0] + w / 2 + Math.cos(i * Math.PI / 18) * w / 2, p[0][1] + h / 2 + Math.sin(i * Math.PI / 18) * h / 2]));
      else if (s.kind === 'text' || !p || p.length < 2) left.push(s.line);
      else {
        strokes.push(s.closed ? [...p, p[0]] : p);
        if (s.kind === 'arrow') { const b = p[p.length - 1], a = p[p.length - 2], d = Math.atan2(b[1] - a[1], b[0] - a[0]), e = k => [b[0] - 14 * Math.cos(d + k), b[1] - 14 * Math.sin(d + k)]; strokes.push([e(0.5), b, e(-0.5)]); }
      }
      if (s.text && s.kind !== 'text') left.push(s.line);
    }
    const keep = (v, a, b) => r0(Math.max(a + 2, Math.min(b - 2, v)));
    return { strokes: strokes.map(l => l.map(q => [keep(q[0], big.left, big.right), keep(q[1], big.top, Math.min(big.bottom, innerHeight))])), left };
  }
  const st = app.state, zoom = (st.zoom && st.zoom.value) || 1, ox = st.offsetLeft || 0, oy = st.offsetTop || 0;
  const inX = x => (x - ox) / zoom - st.scrollX, inY = y => (y - oy) / zoom - st.scrollY, outX = x => r0((x + st.scrollX) * zoom + ox), outY = y => r0((y + st.scrollY) * zoom + oy);
  const now = () => app.scene.getNonDeletedElements();
  const label = e => { const t = now().find(t => t.type === 'text' && t.containerId === e.id); return t ? t.originalText || t.text : ''; };
  if (look) {
    const W = st.width || innerWidth, H = st.height || innerHeight, all = now().filter(e => !e.containerId);
    return { app: 'Excalidraw', area: [ox + 20, oy + 80, ox + W - 20, oy + Math.max(260, H - 200)], count: all.length, items: all.slice(-60).map(e => { const t = e.type === 'text' ? e.text : label(e); return `${e.type === 'rectangle' ? 'rect' : e.type} ${outX(Math.min(e.x, e.x + (e.points ? Math.min(...e.points.map(p => p[0])) : 0)))},${outY(Math.min(e.y, e.y + (e.points ? Math.min(...e.points.map(p => p[1])) : 0)))} ${r0(e.width * zoom)}x${r0(e.height * zoom)}${t ? ' ' + JSON.stringify(t.replace(/\s+/g, ' ').slice(0, 60)) : ''}`; }) };
  }
  const rnd = () => Math.floor(Math.random() * 2 ** 31), id = () => Array.from({ length: 21 }, () => 'abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789'[Math.floor(Math.random() * 62)]).join('');
  const made = [], left = [], font = st.currentItemFontFamily || 5, pen = document.createElement('canvas').getContext('2d'), family = { 1: 'Virgil', 2: 'Helvetica', 3: 'Cascadia', 5: 'Excalifont', 6: 'Nunito', 7: '"Lilita One"', 8: '"Comic Shanns"' }[font] || 'Excalifont';
  const base = (type, x, y, w, h, s) => ({ id: id(), type, x, y, width: w, height: h, angle: 0, strokeColor: color(s.color, 0) || '#1e1e1e', backgroundColor: color(s.fill, 1) || 'transparent', fillStyle: 'solid', strokeWidth: s.thick ? 4 : s.thin ? 1 : 2, strokeStyle: s.dashed ? 'dashed' : 'solid', roughness: 1, opacity: 100, groupIds: [], frameId: null, roundness: null, seed: rnd(), version: 1, versionNonce: rnd(), isDeleted: false, boundElements: [], updated: Date.now(), link: null, locked: false });
  const size = (t, px) => { pen.font = `${px}px ${family}, sans-serif`; const l = t.split('\n'); return [Math.max(...l.map(x => pen.measureText(x).width)) + 2, l.length * px * 1.25]; };
  const wrap = (t, px, w) => t.split('\n').map(l => { const out = ['']; for (const word of l.split(' ')) { const a = out[out.length - 1], b = a ? a + ' ' + word : word; if (a && size(b, px)[0] > w) out.push(word); else out[out.length - 1] = b; } return out.join('\n'); }).join('\n');
  const words = (t, px, x, y, s, box) => { const shown = box ? wrap(t, px, box.room) : t, [w, h] = size(shown, px); const e = base('text', box ? x - w / 2 : x, box ? y - h / 2 : y, w, h, { color: s.ink }); return Object.assign(e, { fontSize: px, fontFamily: font, text: shown, originalText: t, textAlign: box ? 'center' : 'left', verticalAlign: box ? 'middle' : 'top', containerId: box ? box.id : null, autoResize: true, lineHeight: 1.25 }); };
  const find = t => { const k = t.trim().toLowerCase(), all = [...now(), ...made]; const of = f => { const x = all.find(e => e.type === 'text' && f((e.originalText || e.text).trim().toLowerCase())); return x && (x.containerId ? all.find(e => e.id === x.containerId) : x); }; return of(x => x === k) || of(x => x.includes(k)); };
  // Where the line between two middles leaves a shape.
  const edge = (e, x, y) => { const cx = e.x + e.width / 2, cy = e.y + e.height / 2, dx = x - cx, dy = y - cy, a = e.width / 2, b = e.height / 2; if (!dx && !dy) return [cx, cy]; const k = e.type === 'ellipse' ? 1 / Math.hypot(dx / a, dy / b) : e.type === 'diamond' ? 1 / (Math.abs(dx) / a + Math.abs(dy) / b) : 1 / Math.max(Math.abs(dx) / a, Math.abs(dy) / b), l = Math.hypot(dx, dy), g = 5 / l; return [cx + dx * (k + g), cy + dy * (k + g)]; };
  for (const s of specs) {
    if (s.kind === 'clear') { app.updateScene({ elements: [], captureUpdate: 'IMMEDIATELY', commitToHistory: true }); made.length = 0; continue; }
    if (s.kind === 'erase') { const e = find(s.text); if (!e) { left.push(s.line); continue; } const gone = x => x.id === e.id || x.containerId === e.id; for (let i = made.length; i--;) if (gone(made[i])) made.splice(i, 1); app.updateScene({ elements: now().filter(x => !gone(x)), captureUpdate: 'IMMEDIATELY', commitToHistory: true }); continue; }
    if (s.kind === 'text') { made.push(words(s.text || '', s.size || 24, inX(s.at[0][0]), inY(s.at[0][1]), { ink: s.color })); continue; }
    if (['rect', 'ellipse', 'diamond'].includes(s.kind)) {
      const e = base(s.kind === 'rect' ? 'rectangle' : s.kind, inX(s.at[0][0]), inY(s.at[0][1]), s.w / zoom, s.h / zoom, s);
      if (s.kind === 'rect' && s.round) e.roundness = { type: 3 };
      made.push(e);
      if (s.text) { const k = s.kind === 'rect' ? 1 : s.kind === 'ellipse' ? 0.7 : 0.5, px = s.size || 20, room = Math.max(20, e.width * k - 10); const t = words(s.text, px, e.x + e.width / 2, e.y + e.height / 2, {}, { id: e.id, room }); if (t.height > e.height * k - 8) { const more = t.height / k + 10 - e.height; e.height += more; t.y += more / 2; } e.boundElements.push({ type: 'text', id: t.id }); made.push(t); }
      continue;
    }
    let pts = (s.at || []).map(p => [inX(p[0]), inY(p[1])]), a = null, b = null;
    if (s.from) { a = find(s.from); b = find(s.to); if (!a || !b || a === b) { left.push(s.line + (a ? b ? '' : ` (nothing is called "${s.to}")` : ` (nothing is called "${s.from}")`)); continue; } const m = e => [e.x + e.width / 2, e.y + e.height / 2], p = edge(a, ...m(b)), q = edge(b, ...m(a)); pts = [p, q]; }
    if (pts.length < 2) { left.push(s.line); continue; }
    if (s.closed) pts.push(pts[0]);
    const xs = pts.map(p => p[0]), ys = pts.map(p => p[1]), type = s.kind === 'pen' ? 'freedraw' : s.kind;
    const e = base(type, pts[0][0], pts[0][1], Math.max(...xs) - Math.min(...xs), Math.max(...ys) - Math.min(...ys), s);
    Object.assign(e, { points: pts.map(p => [p[0] - pts[0][0], p[1] - pts[0][1]]), lastCommittedPoint: null });
    if (type === 'freedraw') Object.assign(e, { pressures: [], simulatePressure: true });
    else Object.assign(e, { startBinding: null, endBinding: null, startArrowhead: null, endArrowhead: type === 'arrow' ? 'arrow' : null, roundness: s.curved ? { type: 2 } : null });
    if (type === 'arrow') e.elbowed = false; if (type === 'line') e.polygon = !!s.closed;
    if (a) {
      const tie = (o, p) => { const fixed = [(p[0] - o.x) / (o.width || 1), (p[1] - o.y) / (o.height || 1)]; o.boundElements = [...(o.boundElements || []), { type: 'arrow', id: e.id }]; o.version++; o.versionNonce = rnd(); return { elementId: o.id, focus: 0, gap: 5, fixedPoint: fixed, mode: 'orbit' }; };
      e.startBinding = tie(a, pts[0]); e.endBinding = tie(b, pts[pts.length - 1]);
    }
    made.push(e);
    if (s.text && type !== 'freedraw') { const m = pts.length % 2 ? pts[(pts.length - 1) / 2] : [(pts[pts.length / 2 - 1][0] + pts[pts.length / 2][0]) / 2, (pts[pts.length / 2 - 1][1] + pts[pts.length / 2][1]) / 2]; const t = words(s.text, s.size || 16, m[0], m[1], {}, { id: e.id, room: Math.max(60, e.width * 0.8) }); if (type === 'arrow') e.boundElements.push({ type: 'text', id: t.id }); else t.containerId = null; made.push(t); }
  }
  if (made.length) app.updateScene({ elements: [...now(), ...made], captureUpdate: 'IMMEDIATELY', commitToHistory: true });
  return { drawn: made.length, left };
}
