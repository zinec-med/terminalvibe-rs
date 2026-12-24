//! Whisper, in Rust from end to end: the same small model for every language that the original has its page run, on the processor
//! (rten picks what that can do by itself). What it hears goes in as a picture of 30 seconds of sound, and comes out word by word.
use rten::{Model, NodeId, Value, ValueOrView};
use rten_tensor::prelude::*;
use rten_tensor::{NdTensor, Tensor};
use serde_json::Value as Json;
use std::collections::HashSet;

const FFT: usize = 400; const HOP: usize = 160; const MELS: usize = 80; const FRAMES: usize = 3000;
const END: i32 = 50257; const START: i32 = 50258; const TONGUES: std::ops::RangeInclusive<i32> = 50259..=50357; const WRITE: i32 = 50359; const NO_TIMES: i32 = 50363;
/// No sentence of 15 seconds is longer; what goes on is Whisper repeating itself.
const MOST: usize = 160;

pub struct Whisper { enc: Model, dec: Model, words: Vec<Vec<u8>>, never: HashSet<i32>, not_first: HashSet<i32>, mel: Vec<Vec<(usize, f32)>>, pasts: Vec<(NodeId, NodeId, bool)>, tongues: Vec<f32> }

/// GPT-2's way to write any byte as a letter one can see.
fn bytes_of(s: &str) -> Vec<u8> {
    s.chars().filter_map(|c| { let c = c as u32; let seen = |b: u32| (33..=126).contains(&b) || (161..=172).contains(&b) || (174..=255).contains(&b); if seen(c) { Some(c as u8) } else if c >= 256 { (0..256u32).filter(|b| !seen(*b)).nth(c as usize - 256).map(|b| b as u8) } else { None } }).collect()
}
/// Which part of the spectrum each of the 80 bands hears, and how well (Slaney's scale, as Whisper was taught with).
fn bands() -> Vec<Vec<(usize, f32)>> {
    let hz = |m: f64| if m < 15.0 { m * 200.0 / 3.0 } else { 1000.0 * ((m - 15.0) * 6.4f64.ln() / 27.0).exp() }; let top = 15.0 + (8.0f64).ln() * 27.0 / 6.4f64.ln(); let at: Vec<f64> = (0..MELS + 2).map(|i| hz(top * i as f64 / (MELS + 1) as f64)).collect();
    (0..MELS).map(|m| { let (a, b, c) = (at[m], at[m + 1], at[m + 2]); (0..=FFT / 2).filter_map(|i| { let f = i as f64 * 16000.0 / FFT as f64; let v = ((f - a) / (b - a)).min((c - f) / (c - b)); (v > 0.0).then(|| (i, (v * 2.0 / (c - a)) as f32)) }).collect() }).collect()
}
/// Cut in halves as long as that goes, then the plain way (25 is the rest of 400).
fn fourier(x: &[f32], out: &mut [(f32, f32)]) {
    let n = x.len(); if n == 1 { out[0] = (x[0], 0.0); return; }
    if n % 2 == 1 { for (k, o) in out.iter_mut().enumerate() { *o = x.iter().enumerate().fold((0.0, 0.0), |s, (i, v)| { let a = -2.0 * std::f32::consts::PI * ((k * i) % n) as f32 / n as f32; (s.0 + v * a.cos(), s.1 + v * a.sin()) }); } return; }
    let half = |o: usize| x.iter().skip(o).step_by(2).copied().collect::<Vec<_>>(); let (mut e, mut o) = (vec![(0.0, 0.0); n / 2], vec![(0.0, 0.0); n / 2]); fourier(&half(0), &mut e); fourier(&half(1), &mut o);
    for k in 0..n / 2 { let a = -2.0 * std::f32::consts::PI * k as f32 / n as f32; let (c, s) = (a.cos(), a.sin()); let t = (c * o[k].0 - s * o[k].1, c * o[k].1 + s * o[k].0); out[k] = (e[k].0 + t.0, e[k].1 + t.1); out[k + n / 2] = (e[k].0 - t.0, e[k].1 - t.1); }
}
/// The sound as the model sees it: 80 bands by 3000 moments.
fn picture(s: &[f32], mel: &[Vec<(usize, f32)>]) -> Vec<f32> {
    let hann: Vec<f32> = (0..FFT).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / FFT as f32).cos()).collect(); let mut m = vec![-10.0f32; MELS * FRAMES]; let half = FFT as i64 / 2; let mut spec = vec![(0.0, 0.0); FFT]; let mut x = vec![0.0; FFT];
    for t in 0..FRAMES.min(s.len() / HOP + 3) {
        for (i, v) in x.iter_mut().enumerate() { let at = ((t * HOP) as i64 + i as i64 - half).unsigned_abs() as usize; *v = s.get(at).copied().unwrap_or(0.0) * hann[i]; }
        fourier(&x, &mut spec); for (b, l) in mel.iter().enumerate() { let e: f32 = l.iter().map(|(i, w)| (spec[*i].0 * spec[*i].0 + spec[*i].1 * spec[*i].1) * w).sum(); m[b * FRAMES + t] = e.max(1e-10).log10(); }
    }
    let top = m.iter().copied().fold(f32::MIN, f32::max) - 8.0; for v in &mut m { *v = (v.max(top) + 4.0) / 4.0; } m
}

impl Whisper {
    pub fn load() -> Result<Whisper, String> {
        let dir = tv_core::stt::whisper_dir(); if !tv_core::stt::whisper_here() { return Err("Whisper isn't downloaded.".into()); } let bad = |e: &dyn std::fmt::Display| format!("Whisper could not be loaded: {e}");
        let model = |n: &str| Model::load_file(dir.join(n)).map_err(|e| bad(&e)); let json = |n: &str| std::fs::read(dir.join(n)).ok().and_then(|b| serde_json::from_slice::<Json>(&b).ok()).ok_or_else(|| bad(&format!("{n} can't be read")));
        let (enc, dec, vocab, set) = (model("encoder.onnx")?, model("decoder.onnx")?, json("vocab.json")?, json("generation_config.json")?);
        let mut words = vec![]; for (w, i) in vocab.as_object().into_iter().flatten() { let i = i.as_u64().unwrap_or(0) as usize; if i >= 1 << 17 { continue; } if words.len() <= i { words.resize(i + 1, vec![]); } words[i] = bytes_of(w); }
        let of = |k: &str| set[k].as_array().into_iter().flatten().filter_map(|v| v.as_i64().map(|v| v as i32)).collect::<HashSet<_>>();
        let name = |id: &NodeId| dec.node_info(*id).and_then(|n| n.name().map(str::to_owned)).unwrap_or_default(); let mut pasts = vec![];
        for i in dec.input_ids() { let n = name(i); if let Some(r) = n.strip_prefix("past_key_values.") { pasts.push((*i, dec.node_id(&format!("present.{r}")).map_err(|e| bad(&e))?, r.contains("encoder"))); } }
        let w = Whisper { enc, dec, words, never: of("suppress_tokens"), not_first: of("begin_suppress_tokens"), mel: bands(), pasts, tongues: vec![] }; Ok(w)
    }
    /// One step: these words in, what may come next out; `kept` is what it remembers of the words before.
    fn step(&self, ids: &[i32], heard: &Tensor<f32>, kept: &mut Vec<Value>) -> Result<Vec<f32>, String> {
        let bad = |e: rten::RunError| e.to_string(); let id = |n: &str| self.dec.node_id(n).map_err(bad); let first = kept.is_empty(); if first { *kept = self.pasts.iter().map(|p| { let i = self.dec.node_info(p.0).and_then(|n| n.shape()); let size = |at: usize, or: usize| i.as_ref().and_then(|s| match s.get(at) { Some(rten::Dimension::Fixed(n)) => Some(*n), _ => None }).unwrap_or(or); Tensor::<f32>::zeros(&[1, size(1, 6), 0, size(3, 64)]).into() }).collect(); }
        let words = NdTensor::from_data([1, ids.len()], ids.to_vec()); let flag = NdTensor::from_data([1], vec![!first as i32]); let mut l: Vec<(NodeId, ValueOrView)> = vec![(id("input_ids")?, words.view().into()), (id("encoder_hidden_states")?, heard.view().into())]; if let Ok(f) = id("use_cache_branch") { l.push((f, flag.view().into())); }
        for (p, v) in self.pasts.iter().zip(kept.iter()) { l.push((p.0, v.as_view().into())); }
        let want: Vec<NodeId> = std::iter::once(id("logits")?).chain(self.pasts.iter().map(|p| p.1)).collect(); let mut out = self.dec.run(l, &want, None).map_err(bad)?.into_iter(); let logits: Tensor<f32> = out.next().ok_or("nothing came")?.try_into().map_err(|_| "not numbers".to_owned())?;
        // What it heard stays as it was the first time: later steps don't give that again.
        for ((p, k), v) in self.pasts.iter().zip(kept.iter_mut()).zip(out) { if first || !p.2 { *k = v; } }
        let n = *logits.shape().last().unwrap_or(&0); let all = logits.to_vec(); Ok(all[all.len() - n..].to_vec())
    }
    /// Somebody else may speak now, in another language.
    pub fn fresh(&mut self) { self.tongues.clear(); }
    /// What is said in up to 30 seconds of sound.
    pub fn write_down(&mut self, s: &[f32]) -> Result<String, String> {
        let bad = |e: rten::RunError| e.to_string(); let see = Tensor::from_data(&[1, MELS, FRAMES], picture(s, &self.mel)); let (i, o) = (self.enc.input_ids()[0], self.enc.output_ids()[0]);
        let heard: Tensor<f32> = self.enc.run(vec![(i, see.view().into())], &[o], None).map_err(bad)?.into_iter().next().ok_or("nothing came")?.try_into().map_err(|_| "not numbers".to_owned())?;
        let best = |l: &[f32], ok: &dyn Fn(i32) -> bool| (0..l.len() as i32).filter(|i| ok(*i)).max_by(|a, b| l[*a as usize].total_cmp(&l[*b as usize])).unwrap_or(END);
        let l = self.step(&[START], &heard, &mut vec![])?; 
        // Two words can sound like any language: all that was said since the start counts.
        let top = TONGUES.map(|i| l[i as usize]).fold(f32::MIN, f32::max); let sum = TONGUES.map(|i| (l[i as usize] - top).exp()).sum::<f32>().ln(); self.tongues.resize(l.len(), 0.0); for i in TONGUES { self.tongues[i as usize] += l[i as usize] - top - sum; } let tongue = best(&self.tongues, &|i| TONGUES.contains(&i));
        let mut kept = vec![]; let mut l = self.step(&[START, tongue, WRITE, NO_TIMES], &heard, &mut kept)?; let mut said: Vec<i32> = vec![];
        loop {
            let first = said.is_empty(); let t = best(&l, &|i| i <= END && !self.never.contains(&i) && !(first && self.not_first.contains(&i))); if t == END || said.len() >= MOST { break; } said.push(t);
            // The same few words for the fourth time: it hears nothing any more.
            if let Some(n) = (1..=12).find(|n| said.len() >= 4 * n && (1..4).all(|k| said[said.len() - n..] == said[said.len() - (k + 1) * n..said.len() - k * n])) { said.truncate(said.len() - 3 * n); break; }
            l = self.step(&[t], &heard, &mut kept)?;
        }
        let b: Vec<u8> = said.iter().filter_map(|t| self.words.get(*t as usize)).flatten().copied().collect(); Ok(String::from_utf8_lossy(&b).trim().to_owned())
    }
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn sees_sound() {
        let mut out = vec![(0.0, 0.0); FFT]; let x: Vec<f32> = (0..FFT).map(|i| (2.0 * std::f32::consts::PI * 10.0 * i as f32 / FFT as f32).cos()).collect(); fourier(&x, &mut out); let size: Vec<f32> = out.iter().map(|c| (c.0 * c.0 + c.1 * c.1).sqrt()).collect(); assert!((size[10] - 200.0).abs() < 0.1 && size[11] < 0.1 && size[50] < 0.1, "{:?}", &size[8..13]);
        // As librosa has them: the first band's peak, and that a band is as much as it is wide.
        let b = bands(); assert_eq!(b.len(), 80); assert!((b[0][0].1 - 0.024862).abs() < 1e-4 && b[0][0].0 == 1, "{:?}", b[0]); assert!(b[79].iter().all(|x| x.0 > 180));
        let tone: Vec<f32> = (0..16000).map(|i| 0.5 * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 16000.0).sin()).collect(); let p = picture(&tone, &b); let at = (0..MELS).max_by(|a, c| p[a * FRAMES + 50].total_cmp(&p[c * FRAMES + 50])).unwrap(); assert!((26..=29).contains(&at), "{at}"); assert!(p[at * FRAMES + 50] > p[at * FRAMES + 500] + 1.5);
        assert_eq!(bytes_of("Ġhé"), [b' ', b'h', 0xe9]); assert_eq!(String::from_utf8(bytes_of("Ã©t")).unwrap(), "ét");
    }
    /// With the model at hand: `WHISPER_WAV=file.wav`.
    #[test] #[ignore] fn hears() { let t = std::time::Instant::now(); tv_core::stt::whisper(&|_, _| ()).unwrap(); println!("fetched in {:?}", t.elapsed()); let b = std::fs::read(std::env::var("WHISPER_WAV").unwrap()).unwrap(); let s: Vec<f32> = b[44..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect(); let mut w = Whisper::load().unwrap(); let t = std::time::Instant::now(); println!("{} ({:?})", w.write_down(&s).unwrap(), t.elapsed()); }
}
