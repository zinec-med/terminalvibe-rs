// Runs in every page of an external browser, in a world of its own: it tells what the window has to draw or do itself.
(() => {
  if (globalThis.__tvPick) return;
  const own = globalThis.__tvOwn; // its window is in the app: what the browser does by itself there needs nobody else
  const say = (is, v) => { try { __tv(JSON.stringify({ is, ...v })); } catch {} };
  const inner = self !== top;
  const el = e => { const t = e.composedPath()[0]; return t?.nodeType === 1 ? t : t?.parentElement; };
  const picked = () => { let e = document.activeElement; while (e?.shadowRoot?.activeElement) e = e.shadowRoot.activeElement; return typeof e?.value === 'string' && e.selectionStart != null && e.type !== 'password' ? e.value.slice(e.selectionStart, e.selectionEnd) : String(getSelection()); };
  globalThis.__tvPicked = picked;
  if (!inner) document.addEventListener('fullscreenchange', () => say('full', { on: !!document.fullscreenElement }));
  let cur = '', tip = '', last = 0;
  const over = e => {
    const now = performance.now(); if (now - last < 30) return; last = now;
    const t = el(e); if (!t) return;
    const s = getComputedStyle(t); let c = s.cursor.split(',').pop().trim();
    if (c === 'auto') {
      c = 'default'; const n = s.userSelect === 'none' ? null : document.caretRangeFromPoint(e.clientX, e.clientY)?.startContainer;
      if (n?.nodeType === 3) { const r = document.createRange(); r.selectNodeContents(n); for (const b of r.getClientRects()) if (e.clientX >= b.left && e.clientX <= b.right && e.clientY >= b.top && e.clientY <= b.bottom) c = 'text'; }
    }
    if (c !== cur) say('cursor', { name: cur = c });
    const h = t.closest('[title]')?.getAttribute('title') || ''; if (h !== tip) say('tip', { text: tip = h });
  };
  // Ctrl and the wheel: once the page has had it and left it, it is for the browser's zoom.
  let turned = 0;
  if (!own) addEventListener('wheel', e => { if (e.ctrlKey && e.isTrusted) setTimeout(() => { if (e.defaultPrevented) return; turned -= e.deltaY / 100; const n = Math.trunc(turned); if (n) { turned -= n; say('wheelzoom', { by: Math.sign(n) }); } }); }, { capture: true, passive: true });
  let ends = 0;
  const turn = e => { if (!e.ctrlKey || !e.isTrusted || e.defaultPrevented) return; e.preventDefault(); turned -= e.deltaY * devicePixelRatio / 100; const n = Math.trunc(turned); if (n) { turned -= n; say('wheelzoom', { by: Math.sign(n) }); } };
  globalThis.__tvTurns = () => new Promise(done => { clearTimeout(ends); ends = setTimeout(() => removeEventListener('wheel', turn), 3000); addEventListener('wheel', turn, { passive: false }); setTimeout(done, 70); requestAnimationFrame(() => requestAnimationFrame(done)); });
  // Whether the page scrolls (or whatever it does) by itself with the wheel.
  let takes = false;
  if (!own) addEventListener('wheel', e => { if (!e.ctrlKey && e.isTrusted) setTimeout(() => { if (e.defaultPrevented !== takes) say('wheels', { takes: takes = e.defaultPrevented }); }); }, { capture: true, passive: true });
  if (!own) addEventListener('mousemove', over, { capture: true, passive: true });
  if (!own) addEventListener('mouseout', e => { if (!e.relatedTarget) { cur = ''; if (tip) say('tip', { text: tip = '' }); } }, { capture: true, passive: true });
  // What would open a tab gets a window of its own, in a tab of the app.
  if (own) for (const k of ['click', 'auxclick']) addEventListener(k, e => {
    if (e.defaultPrevented || !e.isTrusted || e.button > 1 || (e.button === 1) !== (k === 'auxclick')) return; const a = e.composedPath().find(n => n.localName === 'a' && n.href || n.localName === 'area' && n.href); if (!a || a.hasAttribute('download')) return;
    const u = typeof a.href === 'string' ? a.href : a.href.baseVal, behind = e.button === 1 || e.ctrlKey || e.metaKey, t = (a.target || document.querySelector('base[target]')?.target || '').toLowerCase();
    if (!/^(https?|file|blob|data):/i.test(u) || !(behind || e.shiftKey || t === '_blank' && !/\bopener\b/.test(a.rel?.replace('noopener', '') || ''))) return;
    e.preventDefault(); say('follow', { url: u, behind: behind && !e.shiftKey });
  });
  addEventListener('contextmenu', e => {
    if (e.defaultPrevented) return; e.preventDefault();
    const t = el(e), text = picked(), edit = !!t && (t.isContentEditable || t.matches('textarea:not([readonly]),input:not([readonly]):not([type=button]):not([type=checkbox]):not([type=radio]):not([type=submit]):not([type=range])'));
    const image = t?.tagName === 'IMG'; say('menu', { link: t?.closest('a[href]')?.href || '', src: image ? t.currentSrc : '', image, edit, text, can: 19 | (text ? 12 : 0) });
  });
  // A list of choices opens in a small window of its own, which nobody sees here. What Chromium shows there is a list box: the same one is
  // shown in the page, over everything, with the measures and the rules of the original.
  let held, shown;
  const pick = (s, i) => { if (!s?.isConnected || s.selectedIndex === i) return; s.selectedIndex = i; for (const k of ['input', 'change']) s.dispatchEvent(new Event(k, { bubbles: true, composed: k === 'input' })); };
  const shut = () => { const o = shown; shown = null; if (o) { o.away.abort(); o.host.remove(); } };
  const show = s => {
    shut(); const from = s.getBoundingClientRect(), look = getComputedStyle(s);
    let home = s; while (home && !home.matches?.('dialog')) home = home.parentNode ?? home.host; home ??= document.documentElement;
    const host = document.createElement('tv-list'), root = host.attachShadow({ mode: 'closed' }), box = document.createElement('select'), css = new CSSStyleSheet();
    css.replaceSync(`select { display:block; overflow-y:auto; overscroll-behavior:contain; box-sizing:border-box; margin:0; border-radius:0; outline:none; cursor:default }
      option, optgroup { padding-top:4px; padding-inline-end:2px } option { display:block; align-content:center; min-inline-size:24px; min-block-size:24px; box-sizing:border-box; padding-bottom:4px }
      option:checked:enabled, option:checked:enabled:hover { background-color:SelectedItem !important; color:SelectedItemText !important } hr { border-style:none; border-bottom:1px solid black; margin:0 .5em }`);
    root.adoptedStyleSheets = [css];
    const dress = (to, l) => { for (const k in l) if (l[k]) to.style[k] = l[k]; };
    for (const [k, v] of Object.entries({ all: 'initial', position: 'fixed', inset: 'auto', left: '0', top: '0', margin: '0', padding: '0', border: '0', overflow: 'visible', display: 'block', 'z-index': '2147483647', background: 'Canvas', 'color-scheme': 'only ' + (/dark/.test(look.colorScheme) && !(/light/.test(look.colorScheme) && !matchMedia('(prefers-color-scheme: dark)').matches) ? 'dark' : 'light'), direction: look.direction })) host.style.setProperty(k, v, 'important');
    box.size = 20; dress(box, { backgroundColor: look.backgroundColor, color: look.color, textTransform: look.textTransform, fontFamily: look.fontFamily, fontStyle: look.fontStyle, fontVariant: look.fontVariantCaps === 'small-caps' ? 'small-caps' : '', textAlign: look.textAlign });
    // Each choice as the page has it, where it differs. Very long lists do without.
    const own = s.options.length <= 400, rows = [];
    const alike = (from, to, under) => { if (!own) return; const c = getComputedStyle(from); dress(to, { color: c.color !== look.color ? c.color : '', backgroundColor: !/, 0\)$|^transparent$/.test(c.backgroundColor) && c.backgroundColor !== under ? c.backgroundColor : '', fontSize: c.fontSize !== look.fontSize ? c.fontSize : '', fontWeight: c.fontWeight !== '400' ? c.fontWeight : '', fontFamily: c.fontFamily !== look.fontFamily ? c.fontFamily : '', fontStyle: c.fontStyle !== look.fontStyle ? c.fontStyle : '' }); };
    const fill = (from, to) => { for (const e of from.children) {
      if (e.hidden || own && getComputedStyle(e).display === 'none') continue;
      if (e.tagName === 'OPTION') { const o = document.createElement('option'); o.textContent = e.label.trim() || '\xa0'; o.disabled = e.disabled; if (e.title) o.title = e.title; alike(e, o, look.backgroundColor); o.tv = e.index; rows.push(o); to.append(o); }
      else if (e.tagName === 'OPTGROUP') { const g = document.createElement('optgroup'); g.label = e.label; g.disabled = e.disabled; alike(e, g, look.backgroundColor); to.append(g); fill(e, g); }
      else if (e.tagName === 'HR') to.append(document.createElement('hr')); else if (to === box && e.children.length && e.tagName !== 'BUTTON') fill(e, to);
    } };
    fill(s, box); root.append(box); host.popover = 'manual'; home.append(host); try { host.showPopover(); } catch {}
    const scale = host.currentCSSZoom || 1; box.style.fontSize = parseFloat(look.fontSize) * (s.currentCSSZoom || 1) / scale + 'px';
    box.selectedIndex = rows.findIndex(o => o.tv === s.selectedIndex);
    // How big, and where: under it, or over it when there is more room.
    const most = box.offsetHeight, kids = [...box.children].map(c => c.getBoundingClientRect()).filter(r => r.height); const need = kids.length ? (Math.max(...kids.map(r => r.bottom)) - Math.min(...kids.map(r => r.top))) / scale + 2 : 8;
    const W = document.documentElement.clientWidth / scale, H = innerHeight / scale, a = { x: from.left / scale, y: from.top / scale, w: from.width / scale, b: from.bottom / scale };
    const bar = box.offsetWidth - box.clientWidth - 2; let w = box.offsetWidth - Math.max(0, bar), h = Math.min(need, most), below = Math.max(0, H - a.b), above = Math.max(0, a.y); const up = h > below && below < above, room = up ? above : below;
    if (inner && room < Math.min(h, 90)) { host.remove(); return false; }
    h = Math.min(h, room); if (h < need - .5) { box.style.overflowY = 'scroll'; w += Math.max(bar, box.offsetWidth - box.clientWidth - 2); } else box.style.overflowY = 'hidden';
    w = Math.min(Math.max(a.w, Math.ceil(w)), W); let x = a.x; const right = x + a.w - w; if (right >= 0 && (x + w > W || look.direction === 'rtl')) x = right; x = Math.max(0, Math.min(x, W - w));
    dress(box, { width: w + 'px', height: h + 'px' }); host.style.setProperty('left', x + 'px', 'important'); host.style.setProperty('top', (up ? a.y - h : a.b) + 'px', 'important'); box.selectedOptions[0]?.scrollIntoView({ block: 'nearest' });
    // The page knows nothing of it: what happens on it, and the keys, don't get there.
    const away = new AbortController(), self = shown = { host, away }, on = (l, f) => { for (const k of l) addEventListener(k, f, { capture: true, passive: false, signal: away.signal }); };
    const inside = e => e.composedPath().includes(host), at = e => { const o = root.elementFromPoint(e.clientX, e.clientY); return o?.tagName === 'OPTION' ? o : null; };
    const mark = o => { if (o && !o.disabled && !o.parentElement.disabled && !o.selected) { const t = box.scrollTop; o.selected = true; box.scrollTop = t; } };
    const done = () => { const o = box.selectedOptions[0]; shut(); if (o) pick(s, o.tv); };
    const go = (i, d) => { const free = o => !o.disabled && !o.parentElement.disabled; i = Math.max(0, Math.min(rows.length - 1, i)); let k = i; while (rows[k] && !free(rows[k])) k += d; if (!rows[k]) { k = i; while (rows[k] && !free(rows[k])) k -= d; } if (rows[k]) { rows[k].selected = true; rows[k].scrollIntoView({ block: 'nearest' }); } };
    let grab = null, typed = '', when = 0;
    on(['mousemove', 'pointermove'], e => { if (grab && e.type === 'mousemove') { box.scrollTop = grab.t + (e.clientY - grab.y) * box.scrollHeight / box.clientHeight; } if (grab || inside(e)) { if (e.type === 'mousemove') { if (!grab) mark(at(e)); over(e); } e.stopImmediatePropagation(); } });
    on(['mouseover', 'mouseout', 'pointerover', 'pointerout', 'pointerdown', 'pointerup', 'click', 'dblclick', 'auxclick', 'contextmenu'], e => { if (inside(e)) { if (!e.type.startsWith('pointer')) e.preventDefault(); e.stopImmediatePropagation(); } });
    on(['mousedown'], e => { if (inside(e)) { e.preventDefault(); e.stopImmediatePropagation(); if (!at(e) && box.scrollHeight > box.clientHeight) grab = { y: e.clientY, t: box.scrollTop }; return; } const same = el(e)?.closest('select') === s; shut(); if (same) { e.preventDefault(); e.stopImmediatePropagation(); } });
    on(['mouseup'], e => { const o = !grab && inside(e) && !e.button && at(e); if (grab || inside(e)) { e.preventDefault(); e.stopImmediatePropagation(); } grab = null; if (o && !o.disabled && !o.parentElement.disabled) { o.selected = true; done(); } });
    on(['wheel'], e => { if (inside(e)) { e.stopImmediatePropagation(); if (box.scrollHeight <= box.clientHeight) e.preventDefault(); } });
    on(['keyup', 'keypress'], e => { if (e.key !== 'Tab') e.stopImmediatePropagation(); });
    on(['keydown'], e => {
      if (!host.isConnected) return shut(); const k = e.key, i = box.selectedIndex, page = Math.max(1, Math.floor(box.clientHeight / 24) - 1); e.stopImmediatePropagation(); if (k === 'Tab') return done(); e.preventDefault();
      if (k === 'Escape' || k === 'F4' || e.altKey && /^Arrow(Up|Down)$/.test(k)) shut(); else if (k === 'Enter') done();
      else if (k === 'ArrowDown' || k === 'ArrowRight') go(i + 1, 1); else if (k === 'ArrowUp' || k === 'ArrowLeft') go(i - 1, -1); else if (k === 'Home') go(0, 1); else if (k === 'End') go(rows.length - 1, -1); else if (k === 'PageDown') go(i + page, 1); else if (k === 'PageUp') go(i - page, -1);
      else if (k.length === 1 && !e.ctrlKey && !e.metaKey) { const now = performance.now(); typed = now - when > 1000 ? '' : typed; when = now; typed += k.toLowerCase(); const one = [...typed].every(c => c === typed[0]), q = one ? typed[0] : typed, n = rows.length; for (let d = one ? 1 : 0; d <= n; d++) { const o = rows[(Math.max(i, 0) + d) % n]; if (o && !o.disabled && o.text.toLowerCase().startsWith(q)) { go(rows.indexOf(o), 1); break; } } }
    });
    on(['scroll'], e => { if (e.target !== host && e.target.contains?.(s)) shut(); }); on(['resize', 'blur'], e => { if (e.target === window) shut(); }); on(['pagehide'], shut);
    return true;
  };
  const open = (s, e) => {
    held = s; let done = false; try { done = show(s); } catch { shut(); } if (done) return; const r = s.getBoundingClientRect(), by = [e.clientX ?? 0, e.clientY ?? 0];
    // No room in a small frame: the window opens a menu.
    say('pick', { inner, x: r.left - (inner ? by[0] : 0), y: r.bottom - (inner ? by[1] : 0), items: [...s.options].slice(0, 500).filter(o => !o.hidden).map(o => ({ i: o.index, text: o.label.trim(), group: o.parentElement.tagName === 'OPTGROUP' ? o.parentElement.label : '', off: o.disabled || o.parentElement.disabled === true, on: o.selected })) });
  };
  const list = e => { const s = el(e)?.closest('select'); return s && !s.disabled && !s.multiple && s.size < 2 && getComputedStyle(s).appearance !== 'base-select' ? s : null; };
  if (!own) addEventListener('mousedown', e => { if (e.button || e.defaultPrevented) return; const s = list(e); if (s) { e.preventDefault(); s.focus({ preventScroll: true }); open(s, e); } });
  if (!own) addEventListener('keydown', e => { if (e.defaultPrevented || !([' ', 'Enter', 'F4'].includes(e.key) || e.altKey && /^Arrow(Up|Down)$/.test(e.key))) return; const s = list(e); if (s) { e.preventDefault(); open(s, e); } });
  globalThis.__tvPick = i => pick(held, i);
  // What is copied goes to the browser's own clipboard, which is not the computer's.
  if (!own) for (const k of ['copy', 'cut']) addEventListener(k, e => { const text = e.defaultPrevented ? e.clipboardData?.getData('text/plain') : picked(); if (text) say('copied', { text }); });
  document.addEventListener('__tv-copy', e => { if (typeof e.detail === 'string') say('copied', { text: e.detail }); });
  __tvSounds((n, live) => say('quiet', { n, live }));
  if (inner) return;
  globalThis.__tvDraw = src => new Promise(done => { const i = new Image(); i.onerror = () => done(''); i.onload = () => { try { const c = document.createElement('canvas'); [c.width, c.height] = [i.naturalWidth || 300, i.naturalHeight || 150]; c.getContext('2d').drawImage(i, 0, 0, c.width, c.height); done(c.toDataURL().split(',')[1]); } catch { done(''); } }; i.src = src; });
  let icon = '';
  const icons = () => { const l = [...document.querySelectorAll('link[rel~="icon" i]')].map(x => x.href).filter(Boolean); const u = l.at(-1) || (/^https?:/.test(location.href) ? new URL('/favicon.ico', location.href).href : ''); if (u !== icon) say('icon', { url: icon = u }); };
  const ready = () => { icons(); if (document.head) new MutationObserver(icons).observe(document.head, { childList: true, subtree: true, attributes: true, attributeFilter: ['href'] }); };
  if (document.readyState === 'loading') addEventListener('DOMContentLoaded', ready); else ready();
  // Looking for a text: every place gets a colour, and the one that is looked at another.
  let found = [], at = 0, what = '';
  const style = new CSSStyleSheet(); style.replaceSync('::highlight(tv-find){background:#ffe066;color:#000}::highlight(tv-now){background:#ff9632;color:#000}');
  globalThis.__tvFind = (text, back, next) => {
    if (!text) { CSS.highlights.delete('tv-find'); CSS.highlights.delete('tv-now'); found = []; what = ''; return null; }
    if (!next || text !== what) {
      what = text; found = []; at = 0; const nodes = [], w = document.createTreeWalker(document.body || document, NodeFilter.SHOW_TEXT, n => { const p = n.parentElement; return p && !/^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE)$/.test(p.tagName) && p.checkVisibility({ visibilityProperty: true }) ? 1 : 2; });
      let all = '', n, block = null; while ((n = w.nextNode())) { let b = n.parentElement; while (b && getComputedStyle(b).display.startsWith('inline') && b.parentElement) b = b.parentElement; if (b !== block) { all += '\n'; block = b; } nodes.push([all.length, n]); all += n.data; }
      const low = all.toLowerCase(), q = text.toLowerCase(); let k = 0; const spot = (p, end) => { while (k + 1 < nodes.length && nodes[k + 1][0] <= p - end) k++; return [nodes[k][1], Math.min(p - nodes[k][0], nodes[k][1].length)]; };
      if (low.length === all.length) for (let i = low.indexOf(q); i >= 0 && found.length < 5000; i = low.indexOf(q, i + q.length)) { const r = document.createRange(); r.setStart(...spot(i, 0)); r.setEnd(...spot(i + q.length, 1)); found.push(r); }
      const y = found.findIndex(r => r.getBoundingClientRect().bottom > 0); at = Math.max(y, 0);
      if (!document.adoptedStyleSheets.includes(style)) document.adoptedStyleSheets = [...document.adoptedStyleSheets, style];
      CSS.highlights.set('tv-find', new Highlight(...found));
    } else if (found.length) at = (at + (back ? found.length - 1 : 1)) % found.length;
    if (!found.length) { CSS.highlights.delete('tv-now'); return { count: 0, at: 0 }; }
    const now = new Highlight(found[at]); now.priority = 1; CSS.highlights.set('tv-now', now);
    const r = found[at].getBoundingClientRect(); if (r.top < 40 || r.bottom > innerHeight - 40 || r.left < 0 || r.right > innerWidth) found[at].startContainer.parentElement.scrollIntoView({ block: 'center', inline: 'nearest' });
    return { count: found.length, at: at + 1 };
  };
})()
