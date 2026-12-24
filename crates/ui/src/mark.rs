//! Small square marks: a shape that takes the colour of the text, or a picture with its own.
pub enum Logo { Shape(Vec<u8>), Picture(Vec<u8>) }
impl Logo {
    /// The same without its colours and half as strong, for one that rests. A shape takes its colour from who draws it.
    pub fn grey(&self) -> Logo {
        match self { Logo::Shape(m) => Logo::Shape(m.clone()), Logo::Picture(p) => Logo::Picture(p.chunks_exact(4).flat_map(|p| { let l = ((p[0] as u32 * 2126 + p[1] as u32 * 7152 + p[2] as u32 * 722) / 10000) as u8; [l, l, l, p[3] / 2] }).collect()) }
    }
}
/// A picture made `n` pixels wide and high.
pub fn fit(src: &[u8], w: usize, h: usize, n: i32) -> Vec<u8> {
    let mut out = vec![0; (n * n * 4) as usize];
    if w == 0 || h == 0 || src.len() < w * h * 4 { return out; }
    let (kx, ky) = (w as f32 / n as f32, h as f32 / n as f32);
    for y in 0..n { for x in 0..n {
        let (mut sum, mut all) = ([0f32; 4], 0.0);
        let (x0, y0, x1, y1) = (x as f32 * kx, y as f32 * ky, (x + 1) as f32 * kx, (y + 1) as f32 * ky);
        for sy in y0 as usize..(y1.ceil() as usize).min(h) { for sx in x0 as usize..(x1.ceil() as usize).min(w) {
            let k = (((sx + 1) as f32).min(x1) - (sx as f32).max(x0)) * (((sy + 1) as f32).min(y1) - (sy as f32).max(y0));
            let p = &src[(sy * w + sx) * 4..]; let a = p[3] as f32 * k; all += k;
            for c in 0..3 { sum[c] += p[c] as f32 * a; } sum[3] += a;
        } }
        let o = &mut out[((y * n + x) * 4) as usize..][..4];
        for c in 0..3 { o[c] = (sum[c] / sum[3].max(0.001)) as u8; } o[3] = (sum[3] / all) as u8;
    } }
    out
}
