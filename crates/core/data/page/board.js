function findBoard(px, w, h, cols, rows, minCell = 6) {
  const edge = (i, j) => Math.max(Math.abs(px[i] - px[j]), Math.abs(px[i + 1] - px[j + 1]), Math.abs(px[i + 2] - px[j + 2])) > 24;
  // Running counts of edge pixels down every column border and along every row border: any side is one subtraction.
  const V = new Uint16Array(w * (h + 1)), H = new Uint16Array(h * (w + 1));
  for (let x = 1; x < w; x++) for (let y = 0, o = x * (h + 1); y < h; y++) V[o + y + 1] = V[o + y] + edge((y * w + x) * 3, (y * w + x - 1) * 3);
  for (let y = 1; y < h; y++) for (let x = 0, o = y * (w + 1); x < w; x++) H[o + x + 1] = H[o + x] + edge((y * w + x) * 3, ((y - 1) * w + x) * 3);
  const v = (x, y, n) => (V[x * (h + 1) + y + n] - V[x * (h + 1) + y]) / n, hz = (y, x, n) => (H[y * (w + 1) + x + n] - H[y * (w + 1) + x]) / n;
  const min = 0.55;
  let best = null;
  for (let W = Math.ceil(cols * minCell); W < w - 1; W++) {
    const T = Math.round(W * rows / cols);
    if (T > h - 2) break;
    const ok = x => V[x * (h + 1) + h] >= T * min;
    for (let x = 1; x + W < w; x++) {
      if (!ok(x) || !ok(x + W)) continue;
      for (let y = 1; y + T < h; y++) {
        const l = v(x, y, T); if (l < min) continue;
        const r = v(x + W, y, T); if (r < min) continue;
        const t = hz(y, x, W); if (t < min) continue;
        const b = hz(y + T, x, W); if (b < min) continue;
        let inner = 0;
        for (let c = 1; c < cols; c++) inner += v(Math.round(x + c * W / cols), y, T);
        for (let c = 1; c < rows; c++) inner += hz(Math.round(y + c * T / rows), x, W);
        const sides = l * r * t * b, score = sides + inner / Math.max(1, cols + rows - 2);
        if (!best || score > best.score) best = { x, y, width: W, height: T, cell: W / cols, sides, score };
      }
    }
  }
  return best && (best.sides > 0.5 || best.score > 0.8) ? best : null;
}
