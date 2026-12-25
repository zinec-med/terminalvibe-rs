//! Speech models of one's own choice, from Hugging Face: looked at before anything big is fetched, then kept in
//! ~/.terminalvibe/models, each in a folder of its own with a file that says where it came from (`model.json`).
//! Only public repositories, and only what the engines here can run: Whisper as ONNX, and Vosk's zip files.
use crate::stt::{self, BROKE, SHORT, STOP, STOPPED};
use crate::util::*;
use crate::net;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

const HUB: &str = "https://huggingface.co";
#[derive(Clone, Copy, PartialEq, Debug)] pub enum Kind { Whisper, Vosk }
/// A file of it: where it is there, what it is called here, how big it is, and its sum (SHA-256, only the big ones have one).
#[derive(Clone, Debug)] pub struct Need { pub from: String, pub to: String, pub size: u64, pub sum: String }
/// One size of the same model, or one of several.
#[derive(Clone, Debug)] pub struct Choice { pub id: String, pub label: String, pub size: u64, pub needs: Vec<Need> }
/// What a repository has for us. `about`: what the model is; `work`: how many times what Whisper tiny calculates for the same sound.
#[derive(Clone, Debug)] pub struct Found { pub repo: String, pub rev: String, pub kind: Kind, pub about: String, pub work: f64, pub choices: Vec<Choice>, pub pick: usize }
/// Why not. `other`: a repository that has the same in a way that works.
#[derive(Clone, Debug, PartialEq)] pub struct No { pub why: String, pub other: Option<String> }
impl From<&str> for No { fn from(s: &str) -> No { No { why: s.into(), other: None } } }
impl From<String> for No { fn from(why: String) -> No { No { why, other: None } } }
/// One that is here. `work` as above.
#[derive(Clone, Debug, PartialEq)] pub struct Own { pub id: String, pub repo: String, pub rev: String, pub kind: Kind, pub choice: String, pub about: String, pub size: u64, pub work: f64 }

// ── What was asked for ──
#[derive(Debug, PartialEq)] struct Ask { repo: String, rev: Option<String>, file: Option<String> }
fn repo_ok(r: &str) -> bool { re!(r"^[A-Za-z0-9][\w.-]{0,95}/[A-Za-z0-9][\w.-]{0,95}$").is_match(r) && r.is_ascii() && !r.contains("..") && !r.contains("--") && !r.ends_with('.') }
/// A path in a repository that is asked for as it is, without anything in it that means something else.
fn path_ok(p: &str) -> bool { p.len() < 300 && p.split('/').all(|s| re!(r"^[A-Za-z0-9_][A-Za-z0-9_.+=@-]*$").is_match(s) && !s.contains("..")) }
/// `owner/name`, or a link to it, to one of its branches or to a file in it.
fn asked(text: &str) -> Result<Ask, No> {
    let how = || No::from("Write it as owner/name, such as onnx-community/whisper-base, or paste its huggingface.co link.");
    let t = text.trim(); let t = t.split(['?', '#']).next().unwrap_or("").trim_end_matches('/');
    let bare = t.strip_prefix("https://").or(t.strip_prefix("http://")).unwrap_or(t);
    let host = bare.split('/').next().unwrap_or("").trim_start_matches("www.").to_lowercase();
    let path = if host == "huggingface.co" || host == "hf.co" { bare.split_once('/').map_or("", |p| p.1) } else if bare.len() != t.len() { return Err("Only links to huggingface.co work here.".into()); } else { t };
    let l: Vec<&str> = path.split('/').collect();
    if matches!(l[0], "datasets" | "spaces" | "collections" | "papers") && l.len() > 1 { return Err("That isn't a model on Hugging Face, but another kind of page.".into()); }
    if l.len() < 2 { return Err(how()); }
    let repo = format!("{}/{}", l[0], l[1]); if !repo_ok(&repo) { return Err(how()); }
    let (mut rev, mut file) = (None, None);
    if l.len() > 2 {
        if !matches!(l[2], "tree" | "blob" | "resolve" | "raw") || l.len() < 4 { return Err(how()); }
        if !re!(r"^[A-Za-z0-9][A-Za-z0-9_.%-]*$").is_match(l[3]) || l[3].contains("..") { return Err(how()); }
        rev = Some(l[3].to_owned()); let f = l[4..].join("/"); if !f.is_empty() { if !path_ok(&f) { return Err(how()); } file = Some(f); }
    }
    Ok(Ask { repo, rev, file })
}

// ── What is there ──
fn json_at(url: &str) -> Result<(u16, Value), No> {
    let p = net::get(url, &[], 30, 16 << 20).ok_or("Hugging Face can't be reached. Is this computer online?")?;
    Ok((p.status, serde_json::from_slice(&p.body).unwrap_or(Value::Null)))
}
/// The files of a repository that we may ask for: path, size and sum.
fn files(v: &Value) -> Vec<(String, u64, String)> {
    v["siblings"].as_array().into_iter().flatten().filter_map(|f| { let sum = f["lfs"]["sha256"].as_str().filter(|s| s.len() == 64).unwrap_or(""); Some((f["rfilename"].as_str().filter(|p| path_ok(p))?.to_owned(), f["size"].as_u64()?, sum.to_owned())) }).collect()
}
/// The sizes our engine runs, by what a file's name ends with (each tried). Not among them: bnb4, whose way to multiply it doesn't have, and
/// fp16, whose decoders on Hugging Face it doesn't get to load.
const SORTS: [(&str, &str); 5] = [("quantized", "8-bit"), ("int8", "8-bit"), ("q4", "4-bit"), ("q4f16", "4-bit and 16-bit"), ("", "Full, 32-bit")];
fn whispers(l: &[(String, u64, String)]) -> Vec<Choice> {
    let find = |p: &str| l.iter().find(|f| f.0 == p); let mut out: Vec<Choice> = vec![];
    for dir in ["onnx/", ""] {
        for (sort, label) in SORTS {
            let tail = if sort.is_empty() { String::new() } else { format!("_{sort}") };
            let mut needs = vec![];
            for (name, to) in [("encoder_model", "encoder.onnx"), ("decoder_model_merged", "decoder.onnx")] {
                let base = format!("{name}{tail}.onnx"); let Some(f) = find(&format!("{dir}{base}")) else { break }; needs.push(Need { from: f.0.clone(), to: to.into(), size: f.1, sum: f.2.clone() });
                // Weights in files beside it: those are looked for by the name they have there.
                for f in l.iter().filter(|f| f.0.strip_prefix(dir).and_then(|n| n.strip_prefix(&base)).is_some_and(|n| re!(r"^(_data|\.data)(_\d+)?$").is_match(n))) { needs.push(Need { from: f.0.clone(), to: f.0[dir.len()..].into(), size: f.1, sum: f.2.clone() }); }
            }
            if !needs.iter().any(|n| n.to == "decoder.onnx") || out.iter().any(|c| c.needs.len() == needs.len() && c.needs.iter().zip(&needs).all(|(a, b)| !a.sum.is_empty() && a.sum == b.sum)) { continue; }
            if out.iter().any(|c| c.id == if sort.is_empty() { "full" } else { sort }) { continue; }
            // int8 is mostly the same as quantized once more, a few bytes apart.
            let size: u64 = needs.iter().map(|n| n.size).sum(); if sort == "int8" && out.iter().any(|c| c.id == "quantized" && c.size.abs_diff(size) <= size / 100) { continue; }
            out.push(Choice { id: if sort.is_empty() { "full" } else { sort }.into(), label: label.into(), size, needs });
        }
    }
    out.sort_by_key(|c| c.size); out
}
fn vosks(l: &[(String, u64, String)]) -> Vec<Choice> {
    let mut out: Vec<Choice> = l.iter().filter_map(|f| { let n = f.0.rsplit('/').next()?.strip_suffix(".zip")?; (stt::valid(n) && !n.starts_with("vosk-model-spk") && !n.ends_with(".part") && !n.contains("..")).then(|| Choice { id: n.into(), label: n.into(), size: f.1, needs: vec![Need { from: f.0.clone(), to: "model.zip".into(), size: f.1, sum: f.2.clone() }] }) }).collect();
    out.sort_by(|a, b| a.id.cmp(&b.id)); out.dedup_by(|a, b| a.id == b.id); out
}
/// What it calculates for each 30 seconds of sound, by the sizes in its config: against Whisper tiny.
fn work(c: &Value) -> f64 {
    let of = |layers: f64, d: f64, t: f64| layers * (12.0 * d * d * t + 2.0 * t * t * d); let n = |k: &str, or: f64| c[k].as_f64().unwrap_or(or);
    of(n("encoder_layers", 4.0), n("d_model", 384.0), n("max_source_positions", 1500.0)) / of(4.0, 384.0, 1500.0)
}
/// What our Whisper can't do of what a config says.
fn fits(c: &Value) -> Result<(), String> {
    let kind = c["model_type"].as_str().unwrap_or("unknown"); if kind != "whisper" { return Err(format!("It is a model of another kind (\"{}\"). Only Whisper and Vosk models run here.", kind.chars().take(40).collect::<String>())); }
    let (mel, long) = (c["num_mel_bins"].as_u64().unwrap_or(80), c["max_source_positions"].as_u64().unwrap_or(1500)); if !matches!(mel, 80 | 128) || !(750..=1500).contains(&long) { return Err("It is a Whisper model that takes sound in another shape than the usual one.".into()); } Ok(())
}
const LOOK_FOR: &str = "Look for a Whisper model as ONNX, with files called encoder_model and decoder_model_merged, or for a Vosk zip file.";
/// Why nothing in it runs here.
fn why_not(l: &[(String, u64, String)], v: &Value) -> String {
    let has = |f: &dyn Fn(&str) -> bool| l.iter().any(|x| f(&x.0.to_lowercase())); let base = |p: &str| p.rsplit('/').next().unwrap_or(p).to_owned();
    let kind = v["config"]["model_type"].as_str().or(v["pipeline_tag"].as_str()).unwrap_or(""); let speech = matches!(kind, "whisper" | "automatic-speech-recognition" | "");
    let what = if has(&|p| base(p).starts_with("decoder_model_merged") && p.ends_with(".onnx")) && has(&|p| base(p).starts_with("encoder_model")) { "Its ONNX files come only in sizes that don't run here: it needs those that end in quantized, int8, q4, q4f16, or in nothing.".into() }
        else if has(&|p| base(p).starts_with("decoder_model") && p.ends_with(".onnx")) && has(&|p| base(p).starts_with("encoder_model")) { "Its ONNX files have no merged decoder (decoder_model_merged), which is what runs here.".into() }
        else if !speech && kind.len() < 60 { format!("It isn't a speech model that runs here (\"{kind}\").") }
        else if has(&|p| p.ends_with(".onnx")) { "Its ONNX files are made for another program: they have no encoder_model and decoder_model_merged.".into() }
        else if has(&|p| p.ends_with(".gguf") || base(p).starts_with("ggml") && p.ends_with(".bin")) { "It has GGML files, which only whisper.cpp runs.".into() }
        else if has(&|p| p.ends_with(".safetensors") || p.ends_with(".bin") || p.ends_with(".pt") || p.ends_with(".msgpack")) { "It has the weights for Python only (safetensors or PyTorch), and no ONNX files.".into() }
        else { "There is no speech model in it that runs here.".to_owned() };
    format!("{what} {LOOK_FOR}")
}
/// Look at what a repository has. Nothing big is fetched.
pub fn look(text: &str) -> Result<Found, No> { look_at(HUB, text) }
fn look_at(hub: &str, text: &str) -> Result<Found, No> {
    let ask = asked(text)?; let gone = || No::from(format!("There is no public repository {}. It is misspelt, or private: those need access, which TerminalVibe can't ask for.", ask.repo));
    let (code, v) = json_at(&format!("{hub}/api/models/{}{}?blobs=true", ask.repo, ask.rev.as_ref().map(|r| format!("/revision/{r}")).unwrap_or_default()))?;
    match code { 200 => {} 404 if ask.rev.is_some() => return Err(format!("{} isn't there in the version of that link.", ask.repo).into()), 401 | 403 | 404 => return Err(gone()), 429 => return Err("Hugging Face got too many questions from this network. Try again in a few minutes.".into()), n => return Err(format!("Hugging Face answered with an error (HTTP {n}). Try again later.").into()) }
    let repo = v["id"].as_str().filter(|r| repo_ok(r)).ok_or_else(gone)?.to_owned(); let rev = v["sha"].as_str().filter(|s| re!(r"^[0-9a-f]{40}$").is_match(s)).ok_or("Hugging Face didn't say which version of it is the current one.")?.to_owned();
    if v["private"] == true || !matches!(&v["gated"], Value::Null | Value::Bool(false)) { return Err(format!("{repo} is only for accounts it gave access to. TerminalVibe downloads without an account.").into()); }
    if v["disabled"] == true { return Err(format!("Hugging Face has blocked {repo}.").into()); }
    let l = files(&v); let mut choices = whispers(&l); let (mut kind, mut about, mut amount) = (Kind::Whisper, String::new(), 1.0);
    if !choices.is_empty() {
        let get = |p: &str| -> Result<Value, No> { match json_at(&format!("{hub}/{repo}/resolve/{rev}/{p}"))? { (200, v) if v.is_object() => Ok(v), _ => Err(format!("The file {p} of {repo} can't be read.").into()) } };
        let words = ["vocab.json", "tokenizer.json"].iter().find(|w| l.iter().any(|f| f.0 == **w)); let (Some(words), true) = (words, l.iter().any(|f| f.0 == "config.json")) else { return Err("Its ONNX files come without config.json and vocab.json, which say how to use them.".into()) };
        let c = get("config.json")?; fits(&c)?; amount = work(&c);
        let small: Vec<Need> = l.iter().filter(|f| f.0 == *words || matches!(&*f.0, "config.json" | "generation_config.json" | "preprocessor_config.json")).map(|f| Need { from: f.0.clone(), to: f.0.clone(), size: f.1, sum: f.2.clone() }).collect(); for c in &mut choices { c.size += small.iter().map(|n| n.size).sum::<u64>(); c.needs.extend(small.clone()); }
        about = if english(&c) { "Whisper · English only" } else { "Whisper · 99 languages" }.into(); if c["vocab_size"] == 51866 { about = "Whisper · 100 languages".into(); }
    } else {
        choices = vosks(&l); kind = Kind::Vosk; if !choices.is_empty() { about = "Vosk".into(); amount = 0.0; }
    }
    if choices.is_empty() {
        // Somebody may have made of it what we need.
        let name = repo.split('/').nth(1).unwrap_or(""); let other = format!("onnx-community/{name}"); let other = (other != repo && v["config"]["model_type"] == "whisper" && json_at(&format!("{hub}/api/models/{other}?blobs=true")).is_ok_and(|(c, v)| c == 200 && !whispers(&files(&v)).is_empty())).then_some(other); return Err(No { why: why_not(&l, &v), other });
    }
    let by_link = ask.file.as_ref().and_then(|f| choices.iter().position(|c| c.needs[..].iter().any(|n| n.from == *f && n.from != "config.json"))); // Of the Vosk ones each knows another language: then the smallest says nothing.
    let least = choices.iter().position(|c| kind == Kind::Vosk && c.id.contains("-en-")).or((0..choices.len()).min_by_key(|i| (choices[*i].size, *i))).unwrap_or(0);
    Ok(Found { repo, rev, kind, about, work: amount, pick: by_link.unwrap_or(least), choices })
}
/// Whether it knows no other language, by its config: those have a word less.
pub fn english(c: &Value) -> bool { c["vocab_size"].as_u64().is_some_and(|n| n <= 51864) }

// ── Fetching ──
/// What it is called here: its folder, and what stands in the settings.
fn id_ok(n: &str) -> bool { n.is_ascii() && n.len() < 240 && re!(r"^hf--[A-Za-z0-9][\w.-]*--[A-Za-z0-9][\w.-]*--[A-Za-z0-9][\w.-]*$").is_match(n) && !n.contains("..") && !n.ends_with(".part") && !n.ends_with('.') }
/// Whether a name means one of these, here or not.
pub fn is_own(n: &str) -> bool { n.starts_with("hf--") }
impl Found { pub fn id(&self, n: usize) -> String { format!("hf--{}--{}", self.repo.replace('/', "--"), self.choices[n].id) } }
fn sum(p: &Path) -> Option<String> { use sha2::{Digest, Sha256}; let (mut f, mut h, mut b) = (std::fs::File::open(p).ok()?, Sha256::new(), vec![0; 1 << 20]); loop { let n = std::io::Read::read(&mut f, &mut b).ok()?; if n == 0 { break; } h.update(&b[..n]); } Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect()) }
/// All files under a folder with their sizes, as `model.json` has them.
fn inside(d: &Path, at: &str, out: &mut serde_json::Map<String, Value>) { for f in std::fs::read_dir(d).into_iter().flatten().flatten() { let (Some(n), Ok(m)) = (f.file_name().to_str().map(|n| format!("{at}{n}")), f.metadata()) else { continue }; if m.is_dir() { inside(&f.path(), &format!("{n}/"), out); } else if n != "model.json" && path_ok(&n) { out.insert(n, json!(m.len())); } } }
/// Fetch one. `tell`: how much of how much is here. What came before it was cut short is still there for the next try; what was stopped by `stt::STOP` is thrown away.
pub fn download(f: &Found, n: usize, tell: &(dyn Fn(u64, u64) + Sync)) -> Res<String> { let r = download_at(HUB, &stt::dir(), f, n, tell); sweep(); r }
fn download_at(hub: &str, dir: &Path, f: &Found, n: usize, tell: &(dyn Fn(u64, u64) + Sync)) -> Res<String> {
    let c = f.choices.get(n).ok_or("Unknown speech model")?; let id = f.id(n); if !id_ok(&id) || !repo_ok(&f.repo) { return Err("Its name can't be used for a folder.".into()); }
    let io = |e: std::io::Error| match e.kind() { std::io::ErrorKind::StorageFull => "The disk is full.".to_owned(), _ => e.to_string() }; let (to, tmp) = (dir.join(&id), dir.join(format!("{id}.part")));
    let note = tmp.join("rev"); if std::fs::read_to_string(&note).is_ok_and(|r| r != f.rev) { let _ = std::fs::remove_dir_all(&tmp); } std::fs::create_dir_all(&tmp).map_err(io)?; std::fs::write(&note, &f.rev).map_err(io)?;
    let go = || -> Res<()> {
        let had = AtomicU64::new(0); let mut l: Vec<&Need> = c.needs.iter().collect(); l.sort_by_key(|n| n.size); // what is small shows at once whether it works at all
        for n in l {
            let (at, part) = (tmp.join(&n.to), tmp.join(format!("{}.part", n.to))); if !at.metadata().is_ok_and(|m| m.len() == n.size) {
                let right = |p: &Path| p.metadata().is_ok_and(|m| m.len() == n.size) && (n.sum.is_empty() || sum(p).as_deref() == Some(&*n.sum));
                stt::fetch(&format!("{hub}/{}/resolve/{}/{}", f.repo, f.rev, n.from), &part, true, &right, &|got, _| tell(had.load(SeqCst) + got.min(n.size), c.size)).map_err(|e| if e == SHORT { let _ = std::fs::remove_file(&part); "What came isn't the file it should be.".to_owned() } else if e.contains("os error 28") || e.contains("os error 112") { "The disk is full.".into() } else { let e = if ["io:", "timeout", "host not found", "Connection "].iter().any(|s| e.starts_with(s)) { BROKE } else { &e }; format!("{}. What came is kept: try again to go on from there.", e.trim_end_matches('.')) })?;
                std::fs::rename(&part, &at).map_err(io)?;
            }
            had.fetch_add(n.size, SeqCst); tell(had.load(SeqCst), c.size);
        }
        if STOP.load(SeqCst) { return Err(STOPPED.into()); }
        if f.kind == Kind::Vosk { open_vosk(&tmp)?; } let _ = std::fs::remove_file(&note); let mut all = serde_json::Map::new(); inside(&tmp, "", &mut all); let size: u64 = all.values().filter_map(Value::as_u64).sum();
        let v = json!({ "from": format!("{HUB}/{}/tree/{}", f.repo, f.rev), "repo": f.repo, "revision": f.rev, "kind": if f.kind == Kind::Vosk { "vosk" } else { "whisper" }, "choice": c.id, "about": f.about, "work": f.work, "size": size, "fetched": now_ms(), "files": all });
        std::fs::write(tmp.join("model.json"), serde_json::to_vec_pretty(&v).unwrap()).map_err(io)?; let _ = std::fs::remove_dir_all(&to); std::fs::rename(&tmp, &to).map_err(io)
    };
    match go() { Ok(()) => Ok(id), Err(e) => { if STOP.load(SeqCst) { let _ = std::fs::remove_dir_all(&tmp); return Err(STOPPED.into()); } Err(e) } }
}
/// The zip becomes the folder `model`, which is the one with the acoustic model in it.
fn open_vosk(tmp: &Path) -> Res<()> {
    let zip = tmp.join("model.zip"); let all = tmp.join("all"); let _ = std::fs::remove_dir_all(&all); let b = std::fs::read(&zip).map_err(|e| e.to_string())?; stt::unpack(&b, &all, |n| Some(n.to_owned()))?; drop(b);
    let is = |d: &Path| d.join("am/final.mdl").is_file() || d.join("final.mdl").is_file(); let at = std::iter::once(all.clone()).chain(std::fs::read_dir(&all).into_iter().flatten().flatten().map(|f| f.path())).find(|d| is(d)).ok_or("There is no Vosk speech model in that zip file.").inspect_err(|_| { let _ = std::fs::remove_dir_all(tmp); })?;
    let to = tmp.join("model"); let _ = std::fs::remove_dir_all(&to); std::fs::rename(&at, &to).map_err(|e| e.to_string())?; let _ = std::fs::remove_dir_all(&all); let _ = std::fs::remove_file(&zip); Ok(())
}
/// What a download left that nobody went on with for a day.
fn sweep() { for f in std::fs::read_dir(stt::dir()).into_iter().flatten().flatten() { let n = f.file_name(); let Some(n) = n.to_str() else { continue }; if n.starts_with("hf--") && n.ends_with(".part") { let old = std::fs::read_dir(f.path()).into_iter().flatten().flatten().filter_map(|f| f.metadata().ok()?.modified().ok()).max().is_none_or(|t| t.elapsed().is_ok_and(|t| t.as_secs() > 86400)); if old { let _ = std::fs::remove_dir_all(f.path()); } } } }

// ── What is here ──
impl Own { pub fn dir(&self) -> PathBuf { stt::dir().join(&self.id) } /** "whisper-base". */ pub fn name(&self) -> &str { if self.kind == Kind::Vosk { &self.choice } else { self.repo.rsplit('/').next().unwrap_or(&self.repo) } } }
/// One that is here with all its files.
pub fn one(id: &str) -> Option<Own> { one_at(&stt::dir(), id) }
fn one_at(dir: &Path, id: &str) -> Option<Own> {
    if !id_ok(id) { return None; } let d = dir.join(id); let v: Value = serde_json::from_slice(&std::fs::read(d.join("model.json")).ok()?).ok()?; let s = |k: &str| v[k].as_str().map(str::to_owned);
    let l = v["files"].as_object().filter(|l| !l.is_empty())?; if !l.iter().all(|(n, size)| path_ok(n) && d.join(n).metadata().is_ok_and(|m| Some(m.len()) == size.as_u64())) { return None; }
    let kind = match v["kind"].as_str()? { "whisper" => Kind::Whisper, "vosk" => Kind::Vosk, _ => return None }; Some(Own { id: id.into(), repo: s("repo").filter(|r| repo_ok(r))?, rev: s("revision")?, kind, choice: s("choice")?, about: s("about").unwrap_or_default(), size: v["size"].as_u64().unwrap_or(0), work: v["work"].as_f64().unwrap_or(1.0) })
}
pub fn list() -> Vec<Own> { let mut l: Vec<Own> = std::fs::read_dir(stt::dir()).into_iter().flatten().flatten().filter_map(|f| one(f.file_name().to_str()?)).collect(); l.sort_by(|a, b| (a.repo.to_lowercase(), a.size).cmp(&(b.repo.to_lowercase(), b.size))); l }
/// Delete one. From the first moment on it doesn't count as here.
pub fn remove(id: &str) -> Res<()> { remove_at(&stt::dir(), id) }
fn remove_at(dir: &Path, id: &str) -> Res<()> { if !id_ok(id) { return Err("Unknown speech model".into()); } let (d, gone) = (dir.join(id), dir.join(format!("{id}.part"))); if !d.is_dir() { return Ok(()); } let _ = std::fs::remove_dir_all(&gone); std::fs::rename(&d, &gone).and_then(|_| std::fs::remove_dir_all(&gone)).map_err(|e| format!("Could not delete it: {e}")) }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{serve, Reply};
    use std::sync::{Arc, Mutex};
    #[test] fn what_was_asked() {
        let ok = |t: &str| asked(t).map(|a| (a.repo, a.rev.unwrap_or_default(), a.file.unwrap_or_default())).map_err(|n| n.why); let is = |t: &str, a: &str, b: &str, c: &str| assert_eq!(ok(t), Ok((a.into(), b.into(), c.into())), "{t}");
        is(" onnx-community/whisper-base ", "onnx-community/whisper-base", "", ""); is("https://huggingface.co/onnx-community/whisper-tiny.en/", "onnx-community/whisper-tiny.en", "", ""); is("huggingface.co/a/b?x=1#files", "a/b", "", ""); is("https://hf.co/a/b/tree/main", "a/b", "main", "");
        is("https://huggingface.co/a/b/resolve/main/onnx/decoder_model_merged_q4.onnx?download=true", "a/b", "main", "onnx/decoder_model_merged_q4.onnx"); is("https://www.huggingface.co/a/b/tree/refs%2Fpr%2F1/onnx", "a/b", "refs%2Fpr%2F1", "onnx");
        for bad in ["", "whisper-base", "https://example.com/a/b", "https://huggingface.co.example.com/a/b", "http://127.0.0.1/a/b", "../..", "a/../b", "a/..", "a/b..c", "a/b/c", "a/b/settings/x", "https://huggingface.co/datasets/a/b", "a/b c", "a/b/resolve/main/../../x", "a/b/tree/..", "a\\b/c", "a--b/c", "user@huggingface.co/a/b", "é/b"] { assert!(ok(bad).is_err(), "{bad}"); }
        assert!(id_ok("hf--onnx-community--whisper-tiny.en--quantized") && !id_ok("hf--a--b") && !id_ok("hf--a--b--..") && !id_ok("hf--a/b--c--d") && !id_ok("hf--a--b--c.part") && !id_ok("whisper-tiny") && !path_ok("../x") && !path_ok("/x") && !path_ok("a//b") && !path_ok("C:x") && !path_ok("a\\b") && !path_ok(".git/x") && path_ok("onnx/a_b-c.onnx_data"));
    }
    fn hex(b: &[u8]) -> String { use sha2::{Digest, Sha256}; Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect() }
    fn list_of(l: &[(&str, u64)]) -> Vec<(String, u64, String)> { l.iter().map(|f| (f.0.to_owned(), f.1, String::new())).collect() }
    #[test] fn sizes_to_choose_from() {
        let l = whispers(&list_of(&[("onnx/encoder_model.onnx", 400), ("onnx/encoder_model.onnx_data", 9000), ("onnx/decoder_model_merged.onnx", 2000), ("onnx/encoder_model_quantized.onnx", 100), ("onnx/decoder_model_merged_quantized.onnx", 200), ("onnx/encoder_model_int8.onnx", 100), ("onnx/decoder_model_merged_int8.onnx", 200), ("onnx/decoder_model_merged_q4.onnx", 5), ("onnx/encoder_model_bad.onnx", 1), ("onnx/decoder_model_merged_bad.onnx", 1)]));
        assert_eq!(l.iter().map(|c| (&*c.id, c.size)).collect::<Vec<_>>(), [("quantized", 300), ("full", 11400)]); assert_eq!(l[1].needs[1].to, "encoder_model.onnx_data"); assert!(whispers(&list_of(&[("onnx/encoder_model.onnx", 4), ("onnx/decoder_model.onnx", 4)])).is_empty());
        let l = vosks(&list_of(&[("a/vosk-model-small-ca-0.4.zip", 5), ("vosk-model-spk-0.4.zip", 5), ("other.zip", 5), ("vosk-model-x.part.zip", 5)])); assert_eq!(l.len(), 1); assert_eq!(l[0].id, "vosk-model-small-ca-0.4");
    }
    /// A Hugging Face of our own: from looking to deleting, with everything that goes wrong on the way.
    #[test] fn from_look_to_delete() {
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap(); let at = format!("http://{}", l.local_addr().unwrap()); let rev = "0123456789abcdef0123456789abcdef01234567"; let big: Vec<u8> = (0..(20usize << 20)).map(|i| (i * 7 % 251) as u8).collect(); let asked = Arc::new(Mutex::new(Vec::<(String, String)>::new())); let mode = Arc::new(Mutex::new(""));
        let files: Vec<(&str, Vec<u8>)> = vec![("config.json", br#"{"model_type":"whisper","num_mel_bins":80,"max_source_positions":1500,"vocab_size":51865,"encoder_layers":6,"d_model":512}"#.to_vec()), ("vocab.json", b"{}".to_vec()), ("onnx/encoder_model_quantized.onnx", b"encoder".to_vec()), ("onnx/decoder_model_merged_quantized.onnx", big)];
        let (a2, m2) = (asked.clone(), mode.clone()); let list = json!(files.iter().map(|f| json!({ "rfilename": f.0, "size": f.1.len(), "lfs": if f.0.ends_with(".onnx") { json!({ "sha256": hex(&f.1), "size": f.1.len() }) } else { Value::Null } })).collect::<Vec<_>>());
        serve(l, 1000, move |q, _| {
            let (t, range) = (q.target.split('?').next().unwrap_or("").to_owned(), q.header("range").to_owned()); a2.lock().unwrap().push((t.clone(), range.clone())); let js = |v: Value| Some(Reply::new(200, "application/json", v.to_string().into_bytes()));
            if let Some(r) = t.strip_prefix("/api/models/") { return match r { "a/b" => js(json!({ "id": "a/b", "sha": rev, "gated": false, "private": false, "siblings": list, "config": { "model_type": "whisper" } })), "a/gated" => js(json!({ "id": "a/gated", "sha": rev, "gated": "manual", "siblings": list })), "onnx-community/torch" => js(json!({ "id": r, "sha": rev, "siblings": list })), "a/torch" => js(json!({ "id": r, "sha": rev, "config": { "model_type": "whisper" }, "siblings": [{ "rfilename": "model.safetensors", "size": 5 }] })), "a/ggml" => js(json!({ "id": r, "sha": rev, "pipeline_tag": "automatic-speech-recognition", "siblings": [{ "rfilename": "ggml-base.bin", "size": 5 }] })), _ => Some(Reply::new(401, "application/json", "{}")) }; }
            let f = files.iter().find(|f| t == format!("/a/b/resolve/{rev}/{}", f.0))?; let mode = *m2.lock().unwrap(); let mut body = f.1.clone(); if mode == "other" && f.0.ends_with(".onnx") { body[3] ^= 1; }
            Some(match range.strip_prefix("bytes=").and_then(|r| r.split_once('-')) { Some((a, b)) => { let (a, b): (usize, usize) = (a.parse().unwrap(), b.parse().unwrap()); if mode == "breaks" && a >= 16 << 20 { return Some(Reply::new(503, "text/plain", "no")); } Reply::new(206, "x/y", body[a..=b.min(body.len() - 1)].to_vec()).with("Content-Range", format!("bytes {a}-{b}/{}", body.len())) } None => Reply::new(200, "x/y", body) })
        });
        let why = |t: &str| look_at(&at, t).unwrap_err(); assert!(why("a/none").why.starts_with("There is no public repository a/none.")); assert!(why("a/gated").why.contains("only for accounts")); assert!(why("a/ggml").why.contains("whisper.cpp")); let n = why("a/torch"); assert!(n.why.contains("Python only") && n.other.as_deref() == Some("onnx-community/torch"), "{n:?}");
        assert!(look_at("http://127.0.0.1:1", "a/b").unwrap_err().why.contains("online"));
        let f = look_at(&at, "a/b").unwrap(); assert_eq!((&*f.rev, f.kind, &*f.about, f.choices.len(), f.pick), (rev, Kind::Whisper, "Whisper · 99 languages", 1, 0)); assert!((f.work - 2.4).abs() < 0.1, "{}", f.work);
        let d = std::env::temp_dir().join(format!("tv-hub-{}", random36(8))); let get = || download_at(&at, &d, &f, 0, &|_, _| ()); let id = f.id(0); assert_eq!(id, "hf--a--b--quantized");
        // The end of the big file doesn't come: nothing is there yet, and the next try asks for that end alone.
        *mode.lock().unwrap() = "breaks"; assert!(get().unwrap_err().contains("503")); assert!(one_at(&d, &id).is_none() && !d.join(&id).exists()); *mode.lock().unwrap() = ""; asked.lock().unwrap().clear();
        assert_eq!(get().unwrap(), id); let l: Vec<String> = asked.lock().unwrap().iter().filter(|a| !a.1.is_empty() && a.1 != "bytes=0-0").map(|a| a.1.clone()).collect(); assert_eq!(l, [format!("bytes={}-{}", 16 << 20, (20 << 20) - 1)]);
        let o = one_at(&d, &id).unwrap(); assert_eq!((&*o.repo, &*o.rev, o.name(), o.kind), ("a/b", rev, "b", Kind::Whisper)); assert!(o.size > 20 << 20); assert!(!d.join(format!("{id}.part")).exists() && !d.join(&id).join("rev").exists());
        // A file of it is gone or cut: it isn't here any more.
        std::fs::write(d.join(&id).join("encoder.onnx"), "enc").unwrap(); assert!(one_at(&d, &id).is_none()); assert_eq!(get().unwrap(), id); assert!(one_at(&d, &id).is_some()); remove_at(&d, &id).unwrap(); assert!(one_at(&d, &id).is_none() && std::fs::read_dir(&d).unwrap().count() == 0); assert!(remove_at(&d, "../x").is_err());
        // Another file than the list says.
        *mode.lock().unwrap() = "other"; assert!(get().unwrap_err().contains("isn't the file")); assert!(one_at(&d, &id).is_none()); let _ = std::fs::remove_dir_all(d);
    }
}
