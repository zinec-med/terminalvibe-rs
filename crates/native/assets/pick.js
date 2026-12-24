  function pickPageElement(accent) {
    return new Promise(resolve => {
      window.__tvPickCancel?.();
      const box = document.createElement('div');
      box.style.cssText = `position:fixed;z-index:2147483647;pointer-events:none;display:none;box-sizing:border-box;border:2px solid ${accent};background:color-mix(in srgb,${accent} 15%,transparent);border-radius:2px`;
      document.documentElement.appendChild(box);
      // Crosshair everywhere while picking. A constructed sheet: a page's CSP can block an injected <style>.
      const cursor = new CSSStyleSheet();
      cursor.replaceSync('*, *::before, *::after { cursor: crosshair !important; }');
      document.adoptedStyleSheets = [...document.adoptedStyleSheets, cursor];
      const esc =s => (window.CSS?.escape ? CSS.escape(s) : s);
      const selectorOf = el => {
        const parts = [];
        for (let n = el; n && n.nodeType === 1 && n !== document.documentElement && parts.length < 6; n = n.parentElement) {
          if (n.id && document.querySelectorAll('#' + esc(n.id)).length === 1) { parts.unshift('#' + esc(n.id)); break; }
          let part = n.localName;
          const same = n.parentElement ? [...n.parentElement.children].filter(c => c.localName === n.localName) : [];
          if (same.length > 1) part += `:nth-of-type(${same.indexOf(n) + 1})`;
          parts.unshift(part);
        }
        return parts.join(' > ');
      };
      const move = e => {
        const r = e.target.getBoundingClientRect();
        Object.assign(box.style, { display: 'block', left: r.left + 'px', top: r.top + 'px', width: r.width + 'px', height: r.height + 'px' });
      };
      const swallow = e => { e.preventDefault(); e.stopPropagation(); e.stopImmediatePropagation(); };
      const swallowed = ['mousedown', 'mouseup', 'pointerdown', 'pointerup', 'auxclick', 'dblclick'];
      const done = value => {
        removeEventListener('mousemove', move, true);
        removeEventListener('click', click, true);
        removeEventListener('keydown', key, true);
        swallowed.forEach(t => removeEventListener(t, swallow, true));
        box.remove();
        document.adoptedStyleSheets = document.adoptedStyleSheets.filter(s => s !== cursor);
        delete window.__tvPickCancel;
        // Two frames so the highlight is off the screen before the app captures the element.
        requestAnimationFrame(() => requestAnimationFrame(() => resolve(value)));
      };
      const click = e => {
        swallow(e);
        const el = e.target, html = el.outerHTML;
        const r = el.getBoundingClientRect(), x = Math.max(0, r.left), y = Math.max(0, r.top);
        const rect = { x: Math.floor(x), y: Math.floor(y), width: Math.ceil(Math.min(innerWidth, r.right) - x), height: Math.ceil(Math.min(innerHeight, r.bottom) - y), of: innerWidth };
        done({ url: location.href, selector: selectorOf(el), rect,
          text: (el.innerText || '').trim().replace(/\s+/g, ' ').slice(0, 500),
          html: html.length > 4000 ? html.slice(0, 4000) + '\n<!-- … truncated -->' : html });
      };
      const key = e => { if (e.key === 'Escape') { swallow(e); done(null); } };
      addEventListener('mousemove', move, true);
      addEventListener('click', click, true);
      addEventListener('keydown', key, true);
      swallowed.forEach(t => addEventListener(t, swallow, true));
      window.__tvPickCancel = () => done(null);
    });
  }
