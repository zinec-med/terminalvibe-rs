(async () => {
  const root = document.querySelector('.excalidraw');
  if (!root) return null;
  await new Promise(r => setTimeout(r, 60));
  let els, st;
  const key = Object.keys(root).find(k => k.startsWith('__reactFiber$'));
  for (let f = key && root[key]; f; f = f.return) {
    const n = f.stateNode;
    if (n && n.scene && typeof n.scene.getNonDeletedElements === 'function' && n.state) { els = n.scene.getNonDeletedElements(); st = n.state; break; }
  }
  if (!els) try { els = JSON.parse(localStorage.getItem('excalidraw')); st = JSON.parse(localStorage.getItem('excalidraw-state')); } catch {}
  if (!Array.isArray(els) || !st) return null;
  const c = (root.querySelector('canvas') || root).getBoundingClientRect();
  return { view: { zoom: (st.zoom && st.zoom.value) || 1, scrollX: st.scrollX || 0, scrollY: st.scrollY || 0, left: c.left, top: c.top, w: innerWidth, h: innerHeight },
    elements: els.filter(e => !e.isDeleted).slice(0, 400).map(e => ({ id: e.id, type: e.type, x: e.x, y: e.y, width: e.width, height: e.height,
      points: e.type === 'arrow' || e.type === 'line' ? e.points : undefined, text: e.text && e.text.slice(0, 80), containerId: e.containerId || undefined,
      from: e.startBinding && e.startBinding.elementId, to: e.endBinding && e.endBinding.elementId })) };
})()