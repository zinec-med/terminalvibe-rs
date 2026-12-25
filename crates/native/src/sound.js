// What plays in a document without being heard, and what is heard that is no file (a call): for whoever counts what plays (see sound.rs).
// Muted by the app (only where the browser can't do it): whatever starts, or goes loud again, is muted too.
globalThis.__tvSounds ??= say => {
  const plays = new Set(), mine = new Set(); let hush = false, told = '', tries = 0, t1 = 0, t2 = 0;
  const count = () => {
    let quiet = 0, live = 0; for (const e of plays) { if (e.paused || e.ended) { plays.delete(e); continue; } const off = e.muted || !e.volume; if (e.srcObject?.getAudioTracks) { if (!off && e.srcObject.getAudioTracks().some(t => t.enabled && !t.muted && t.readyState === 'live')) live++; } else if (off && e.webkitAudioDecodedByteCount) quiet++; }
    if (told !== (told = quiet + ' ' + live)) say(quiet, live);
  };
  const calm = e => { if (!e.muted && tries++ < 200) { mine.add(e); e.muted = true; } };
  const soon = () => { count(); clearTimeout(t1); t1 = setTimeout(count, 500); };
  const all = () => document.querySelectorAll('audio, video');
  for (const k of ['playing', 'volumechange', 'pause', 'ended', 'emptied']) document.addEventListener(k, ({ target: e }) => {
    if (!(e instanceof HTMLMediaElement)) return; const on = k === 'playing' || k === 'volumechange'; if (on && hush) calm(e); if (k === 'playing') plays.add(e);
    // (The browser tells up to a second later that something stopped.)
    if (on) soon(); else { clearTimeout(t2); t2 = setTimeout(count, 1500); }
  }, true);
  globalThis.__tvHush = on => { hush = on; tries = 0; if (on) all().forEach(calm); else { for (const e of mine) e.muted = false; mine.clear(); } };
  for (const e of all()) if (!e.paused) plays.add(e); if (plays.size) soon();
};
