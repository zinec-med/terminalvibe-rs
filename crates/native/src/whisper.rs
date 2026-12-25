//! Whisper, in Rust from end to end, on the processor (rten picks what that can do by itself): the same small model for every language
//! that the original has its page run, or one from Hugging Face (tv_core::hub), whose own files say how it differs. What it hears goes in as a picture of 30 seconds of sound, and comes out word by word.
use rten::{Model, NodeId, Value, ValueOrView};
use rten_tensor::prelude::*;
use rten_tensor::{NdTensor, Tensor};
use serde_json::Value as Json;
use std::collections::HashSet;

const FFT: usize = 400; const HOP: usize = 160; 
/// The words that aren't words. `write`, `tongues`: a model that knows but one language isn't told either.
#[derive(Debug, PartialEq, Clone)] struct Signs { end: i32, start: i32, tongues: Vec<i32>, write: Option<i32>, no_times: i32 }
impl Signs {
    /// `set`: generation_config.json, `c`: config.json. What neither says follows from how many words there are, as all of OpenAI's have them.
    fn of(set: &Json, c: &Json) -> Signs {
        let n = |k: &str| set[k].as_i64().or(c[k].as_i64()).map(|v| v as i32); let words = c["vocab_size"].as_i64().unwrap_or(51865) as i32; let many = set["is_multilingual"].as_bool().unwrap_or(words >= 51865); let count = (words - 51765 - many as i32).clamp(1, 200);
        let end = n("eos_token_id").unwrap_or(50256 + many as i32); let start = n("decoder_start_token_id").unwrap_or(end + 1); let write = set["task_to_id"]["transcribe"].as_i64().map_or(start + count + 2, |v| v as i32);
        let mut tongues: Vec<i32> = set["lang_to_id"].as_object().into_iter().flatten().filter_map(|l| l.1.as_i64().map(|v| v as i32)).collect(); if tongues.is_empty() { tongues = (start + 1..=start + count).collect(); } tongues.sort(); if !many { tongues.clear(); }
        Signs { end, start, tongues, write: many.then_some(write), no_times: n("no_timestamps_token_id").unwrap_or(start + count + 6) }
    }
}
/// No sentence of 15 seconds is longer; what goes on is Whisper repeating itself.
const MOST: usize = 160;

pub struct Whisper { enc: Model, dec: Model, words: Vec<Vec<u8>>, never: HashSet<i32>, not_first: HashSet<i32>, mel: Vec<Vec<(usize, f32)>>, /** How many moments of 10 ms it sees at once. */ frames: usize, signs: Signs, /** Its heads, and how wide each is. */ heads: (usize, usize), pasts: Vec<(NodeId, NodeId, bool)>, tongues: Vec<f32> }

/// GPT-2's way to write any byte as a letter one can see.
fn bytes_of(s: &str) -> Vec<u8> {
    s.chars().filter_map(|c| { let c = c as u32; let seen = |b: u32| (33..=126).contains(&b) || (161..=172).contains(&b) || (174..=255).contains(&b); if seen(c) { Some(c as u8) } else if c >= 256 { (0..256u32).filter(|b| !seen(*b)).nth(c as usize - 256).map(|b| b as u8) } else { None } }).collect()
}
/// Which part of the spectrum each of the 80 or 128 bands hears, and how well (Slaney's scale, as Whisper was taught with).
fn bands(n: usize) -> Vec<Vec<(usize, f32)>> {
    let hz = |m: f64| if m < 15.0 { m * 200.0 / 3.0 } else { 1000.0 * ((m - 15.0) * 6.4f64.ln() / 27.0).exp() }; let top = 15.0 + (8.0f64).ln() * 27.0 / 6.4f64.ln(); let at: Vec<f64> = (0..n + 2).map(|i| hz(top * i as f64 / (n + 1) as f64)).collect();
    (0..n).map(|m| { let (a, b, c) = (at[m], at[m + 1], at[m + 2]); (0..=FFT / 2).filter_map(|i| { let f = i as f64 * 16000.0 / FFT as f64; let v = ((f - a) / (b - a)).min((c - f) / (c - b)); (v > 0.0).then(|| (i, (v * 2.0 / (c - a)) as f32)) }).collect() }).collect()
}
/// Cut in halves as long as that goes, then the plain way (25 is the rest of 400).
fn fourier(x: &[f32], out: &mut [(f32, f32)]) {
    let n = x.len(); if n == 1 { out[0] = (x[0], 0.0); return; }
    if n % 2 == 1 { for (k, o) in out.iter_mut().enumerate() { *o = x.iter().enumerate().fold((0.0, 0.0), |s, (i, v)| { let a = -2.0 * std::f32::consts::PI * ((k * i) % n) as f32 / n as f32; (s.0 + v * a.cos(), s.1 + v * a.sin()) }); } return; }
    let half = |o: usize| x.iter().skip(o).step_by(2).copied().collect::<Vec<_>>(); let (mut e, mut o) = (vec![(0.0, 0.0); n / 2], vec![(0.0, 0.0); n / 2]); fourier(&half(0), &mut e); fourier(&half(1), &mut o);
    for k in 0..n / 2 { let a = -2.0 * std::f32::consts::PI * k as f32 / n as f32; let (c, s) = (a.cos(), a.sin()); let t = (c * o[k].0 - s * o[k].1, c * o[k].1 + s * o[k].0); out[k] = (e[k].0 + t.0, e[k].1 + t.1); out[k + n / 2] = (e[k].0 - t.0, e[k].1 - t.1); }
}
/// The sound as the model sees it: its bands by its moments, 3000 for 30 seconds.
fn picture(s: &[f32], mel: &[Vec<(usize, f32)>], frames: usize) -> Vec<f32> {
    let hann: Vec<f32> = (0..FFT).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / FFT as f32).cos()).collect(); let mut m = vec![-10.0f32; mel.len() * frames]; let half = FFT as i64 / 2; let mut spec = vec![(0.0, 0.0); FFT]; let mut x = vec![0.0; FFT];
    for t in 0..frames.min(s.len() / HOP + 3) {
        for (i, v) in x.iter_mut().enumerate() { let at = ((t * HOP) as i64 + i as i64 - half).unsigned_abs() as usize; *v = s.get(at).copied().unwrap_or(0.0) * hann[i]; }
        fourier(&x, &mut spec); for (b, l) in mel.iter().enumerate() { let e: f32 = l.iter().map(|(i, w)| (spec[*i].0 * spec[*i].0 + spec[*i].1 * spec[*i].1) * w).sum(); m[b * frames + t] = e.max(1e-10).log10(); }
    }
    let top = m.iter().copied().fold(f32::MIN, f32::max) - 8.0; for v in &mut m { *v = (v.max(top) + 4.0) / 4.0; } m
}

impl Whisper {
    /// `name`: one from Hugging Face, or the small one of ours.
    pub fn load(name: &str) -> Result<Whisper, String> {
        let dir = if tv_core::hub::is_own(name) { tv_core::hub::one(name).map(|m| m.dir()) } else { tv_core::stt::whisper_here().then(tv_core::stt::whisper_dir) }.ok_or("Whisper isn't downloaded.")?; Whisper::load_from(&dir)
    }
    fn load_from(dir: &std::path::Path) -> Result<Whisper, String> {
        let bad = |e: &dyn std::fmt::Display| format!("Whisper could not be loaded: {e}");
        let model = |n: &str| Model::load_file(dir.join(n)).map_err(|e| bad(&e)); let json = |n: &str| std::fs::read(dir.join(n)).ok().and_then(|b| serde_json::from_slice::<Json>(&b).ok()).ok_or_else(|| bad(&format!("{n} can't be read")));
        let or = |n: &str| if dir.join(n).is_file() { json(n) } else { Ok(Json::Null) };
        // The newer ones have their words in another file. Ours has no config.json: nothing in it differs.
        let (set, c, sees) = (or("generation_config.json")?, or("config.json")?, or("preprocessor_config.json")?); let vocab = if dir.join("vocab.json").is_file() { json("vocab.json")? } else { json("tokenizer.json")?["model"]["vocab"].take() }; let (enc, dec) = (model("encoder.onnx")?, model("decoder.onnx")?); let set = if set.is_null() { c.clone() } else { set };
        let mels = c["num_mel_bins"].as_u64().or(sees["feature_size"].as_u64()).unwrap_or(80) as usize; let frames = c["max_source_positions"].as_u64().unwrap_or(1500) as usize * 2; if !matches!(mels, 80 | 128) || !(1500..=3000).contains(&frames) { return Err(bad(&"it takes sound in another shape")); }
        let count = c["decoder_attention_heads"].as_u64().unwrap_or(6).max(1) as usize; let heads = (count, c["d_model"].as_u64().unwrap_or(384) as usize / count);
        let mut words = vec![]; for (w, i) in vocab.as_object().into_iter().flatten() { let i = i.as_u64().unwrap_or(0) as usize; if i >= 1 << 17 { continue; } if words.len() <= i { words.resize(i + 1, vec![]); } words[i] = bytes_of(w); }
        let of = |k: &str| set[k].as_array().into_iter().flatten().filter_map(|v| v.as_i64().map(|v| v as i32)).collect::<HashSet<_>>();
        let name = |id: &NodeId| dec.node_info(*id).and_then(|n| n.name().map(str::to_owned)).unwrap_or_default(); let mut pasts = vec![];
        for i in dec.input_ids() { let n = name(i); if let Some(r) = n.strip_prefix("past_key_values.") { pasts.push((*i, dec.node_id(&format!("present.{r}")).map_err(|e| bad(&e))?, r.contains("encoder"))); } }
        let w = Whisper { enc, dec, words, never: of("suppress_tokens"), not_first: of("begin_suppress_tokens"), mel: bands(mels), frames, signs: Signs::of(&set, &c), heads, pasts, tongues: vec![] }; if w.pasts.is_empty() { return Err(bad(&"its decoder keeps nothing of what it said")); } Ok(w)
    }
    /// One step: these words in, what may come next out; `kept` is what it remembers of the words before.
    fn step(&self, ids: &[i32], heard: &Tensor<f32>, kept: &mut Vec<Value>) -> Result<Vec<f32>, String> {
        let bad = |e: rten::RunError| e.to_string(); let id = |n: &str| self.dec.node_id(n).map_err(bad); let first = kept.is_empty(); if first { *kept = self.pasts.iter().map(|p| { let i = self.dec.node_info(p.0).and_then(|n| n.shape()); let size = |at: usize, or: usize| i.as_ref().and_then(|s| match s.get(at) { Some(rten::Dimension::Fixed(n)) => Some(*n), _ => None }).unwrap_or(or); Tensor::<f32>::zeros(&[1, size(1, self.heads.0), 0, size(3, self.heads.1)]).into() }).collect(); }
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
        let bad = |e: rten::RunError| e.to_string(); let see = Tensor::from_data(&[1, self.mel.len(), self.frames], picture(s, &self.mel, self.frames)); let (i, o) = (self.enc.input_ids()[0], self.enc.output_ids()[0]);
        let heard: Tensor<f32> = self.enc.run(vec![(i, see.view().into())], &[o], None).map_err(bad)?.into_iter().next().ok_or("nothing came")?.try_into().map_err(|_| "not numbers".to_owned())?;
        let best = |l: &[f32], ok: &dyn Fn(i32) -> bool| (0..l.len() as i32).filter(|i| ok(*i)).max_by(|a, b| l[*a as usize].total_cmp(&l[*b as usize])).unwrap_or(self.signs.end);
        let sg = self.signs.clone(); let mut begin = vec![sg.start];
        if !sg.tongues.is_empty() {
            let l = self.step(&[sg.start], &heard, &mut vec![])?; let it: Vec<i32> = sg.tongues.iter().copied().filter(|i| (*i as usize) < l.len()).collect();
            // Two words can sound like any language: all that was said since the start counts.
            let top = it.iter().map(|i| l[*i as usize]).fold(f32::MIN, f32::max); let sum = it.iter().map(|i| (l[*i as usize] - top).exp()).sum::<f32>().ln(); self.tongues.resize(l.len(), 0.0); for i in &it { self.tongues[*i as usize] += l[*i as usize] - top - sum; } begin.push(best(&self.tongues, &|i| it.contains(&i)));
        }
        begin.extend(sg.write); begin.push(sg.no_times); let mut kept = vec![]; let mut l = self.step(&begin, &heard, &mut kept)?; let mut said: Vec<i32> = vec![];
        loop {
            let first = said.is_empty(); let t = best(&l, &|i| i <= sg.end && !self.never.contains(&i) && !(first && self.not_first.contains(&i))); if t == sg.end || said.len() >= MOST { break; } said.push(t);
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
        let b = bands(80); assert_eq!(b.len(), 80); assert!((b[0][0].1 - 0.024862).abs() < 1e-4 && b[0][0].0 == 1, "{:?}", b[0]); assert!(b[79].iter().all(|x| x.0 > 180));
        let tone: Vec<f32> = (0..16000).map(|i| 0.5 * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 16000.0).sin()).collect(); let p = picture(&tone, &b, 3000); let at = (0..80).max_by(|a, c| p[a * 3000 + 50].total_cmp(&p[c * 3000 + 50])).unwrap(); assert!((26..=29).contains(&at), "{at}"); assert!(p[at * 3000 + 50] > p[at * 3000 + 500] + 1.5);
        // The large ones hear in 128 bands, over the same range.
        let b = bands(128); assert_eq!(b.len(), 128); assert!((b[127].last().unwrap().0) >= 198 && b.iter().all(|x| !x.is_empty()), "{:?}", b[127]); let p = picture(&tone, &b, 3000); let at = (0..128).max_by(|a, c| p[a * 3000 + 50].total_cmp(&p[c * 3000 + 50])).unwrap(); assert!((41..=46).contains(&at), "{at}");
        assert_eq!(bytes_of("Ġhé"), [b' ', b'h', 0xe9]); assert_eq!(String::from_utf8(bytes_of("Ã©t")).unwrap(), "ét");
    }
    /// As the files of the models on Hugging Face have them (whisper-tiny, whisper-tiny.en, whisper-large-v3-turbo), and with nothing said but how many words there are.
    #[test] fn signs() {
        let tongues = |n: i64| (0..n).map(|i| (format!("<|{i}|>"), Json::from(50259 + i))).collect::<serde_json::Map<_, _>>(); let j = |s: &str| serde_json::from_str::<Json>(s).unwrap();
        let mut many = j(r#"{"decoder_start_token_id":50258,"eos_token_id":50257,"is_multilingual":true,"no_timestamps_token_id":50363,"task_to_id":{"transcribe":50359,"translate":50358}}"#); many["lang_to_id"] = tongues(99).into(); let tiny = Signs { end: 50257, start: 50258, tongues: (50259..=50357).collect(), write: Some(50359), no_times: 50363 }; assert_eq!(Signs::of(&many, &Json::Null), tiny); assert_eq!(Signs::of(&Json::Null, &j(r#"{"vocab_size":51865}"#)), tiny);
        let en = j(r#"{"decoder_start_token_id":50257,"eos_token_id":50256,"is_multilingual":false,"no_timestamps_token_id":50362}"#); let one = Signs { end: 50256, start: 50257, tongues: vec![], write: None, no_times: 50362 }; assert_eq!(Signs::of(&en, &j(r#"{"vocab_size":51864}"#)), one); assert_eq!(Signs::of(&Json::Null, &j(r#"{"vocab_size":51864}"#)), one);
        let mut v3 = j(r#"{"decoder_start_token_id":50258,"eos_token_id":50257,"is_multilingual":true,"no_timestamps_token_id":50364,"task_to_id":{"transcribe":50360,"translate":50359}}"#); v3["lang_to_id"] = tongues(100).into(); let large = Signs { end: 50257, start: 50258, tongues: (50259..=50358).collect(), write: Some(50360), no_times: 50364 }; let c = j(r#"{"vocab_size":51866,"num_mel_bins":128}"#); assert_eq!(Signs::of(&v3, &c), large); assert_eq!(Signs::of(&Json::Null, &c), large);
    }
    /// With the model at hand: `WHISPER_WAV=file.wav,other.wav`, and one of Hugging Face with `WHISPER_REPO=owner/name` and, to choose, `WHISPER_SORT=q4`.
    #[test] #[ignore] fn hears() {
        let t = std::time::Instant::now(); let env = |k: &str| std::env::var(k).ok();
        let name = match env("WHISPER_REPO") { Some(r) => { let f = tv_core::hub::look(&r).unwrap(); let n = env("WHISPER_SORT").map_or(f.pick, |s| f.choices.iter().position(|c| c.id == s).unwrap()); println!("{} {} {} · {:.1} times the work · {} bytes", f.repo, f.about, f.choices[n].id, f.work, f.choices[n].size); tv_core::hub::download(&f, n, &|_, _| ()).unwrap() } None => { tv_core::stt::whisper(&|_, _| ()).unwrap(); "whisper-tiny".into() } };
        println!("fetched in {:?}", t.elapsed()); let t = std::time::Instant::now(); let memory = || std::fs::read_to_string("/proc/self/status").unwrap_or_default().lines().filter(|l| l.starts_with("VmRSS") || l.starts_with("VmHWM")).collect::<Vec<_>>().join(" "); let mut w = Whisper::load(&name).unwrap(); println!("loaded in {:?}, {}", t.elapsed(), memory());
        for f in env("WHISPER_WAV").unwrap().split(',') { let b = std::fs::read(f).unwrap(); let s: Vec<f32> = b[44..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect(); w.fresh(); let t = std::time::Instant::now(); println!("{f}: {} ({:?})", w.write_down(&s).unwrap(), t.elapsed()); } println!("{}", memory());
    }
}
