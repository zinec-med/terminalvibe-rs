//! Speech models for dictation (Vosk): downloaded once into ~/.terminalvibe/models, and given to the page as
//! tvmodel://vosk/<name>.zip (the sites that have them don't let a page fetch them).
use crate::util::*;
use crate::{host, net};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

const CHUNK: u64 = 8 << 20;
pub(crate) fn dir() -> PathBuf { config_dir().join("models") }
pub(crate) fn valid(n: &str) -> bool { re!(r"(?i)^vosk-model-[a-z0-9][\w.-]*$").is_match(n) }
/// The file behind tvmodel://vosk/<name>.zip.
pub fn file(name: &str) -> Option<PathBuf> { valid(name).then(|| dir().join(format!("{name}.zip"))) }
fn sources(n: &str) -> [String; 3] { [format!("https://huggingface.co/localstack/vosk-models/resolve/main/{n}.zip"), format!("https://huggingface.co/super-boy/vosk-models/resolve/main/{n}.zip"), format!("https://alphacephei.com/vosk/models/{n}.zip")] }
/// A download cut short can still end "cleanly": the length alone proves nothing, the zip's own end does.
fn whole(p: &Path) -> bool {
    let go = || -> std::io::Result<bool> {
        let mut f = File::open(p)?;
        let size = f.metadata()?.len();
        if size < 22 { return Ok(false); }
        let (mut head, mut tail) = ([0; 4], vec![]);
        f.read_exact(&mut head)?;
        f.seek(SeekFrom::Start(size.saturating_sub(65557)))?;
        f.read_to_end(&mut tail)?;
        Ok(head == *b"PK\x03\x04" && memchr::memmem::find(&tail, b"PK\x05\x06").is_some())
    };
    go().unwrap_or(false)
}
type Got = ureq::http::Response<ureq::Body>;
fn get(url: &str, auth: Option<&str>, range: Option<(u64, u64)>) -> Res<Got> {
    let mut q = net::agent().get(url).config().timeout_global(None).timeout_connect(Some(Duration::from_secs(20))).timeout_recv_response(Some(Duration::from_secs(60))).http_status_as_error(false).build();
    // (It isn't sent on to where the answer points.)
    if let Some(a) = auth { q = q.header("Authorization", a); }
    if let Some((a, b)) = range { q = q.header("Range", format!("bytes={a}-{b}")); }
    q.call().map_err(|e| e.to_string())
}
fn header(r: &Got, k: &str) -> String { r.headers().get(k).and_then(|v| v.to_str().ok()).unwrap_or("").into() }
pub(crate) const SHORT: &str = "Download was cut short";
pub(crate) const BROKE: &str = "The connection broke off";
/// Whoever wants the download under way to end sets this; the next one starts with it unset.
pub static STOP: AtomicBool = AtomicBool::new(false);
pub const STOPPED: &str = "Download was stopped";
/// Which parts of a file are here, for a later try: their numbers, one after the other, in a file beside it.
struct Kept { at: PathBuf, have: std::collections::HashSet<u64>, to: Mutex<File> }
impl Kept {
    fn of(part: &Path, total: u64) -> Option<Kept> {
        let at = part.with_file_name(format!("{}.have", part.file_name()?.to_str()?));
        let old = part.metadata().is_ok_and(|m| m.len() == total);
        let have = if old { std::fs::read(&at).unwrap_or_default().chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as u64).collect() } else { Default::default() };
        let to = Mutex::new(std::fs::OpenOptions::new().create(true).write(true).append(old).truncate(!old).open(&at).ok()?);
        Some(Kept { at, have, to })
    }
}
/// Servers slow each connection down: where they allow it, the file comes in parts, six at a time. A part that fails is asked for again.
/// `keep`: what came of a big file stays when the rest doesn't, and the next try goes on from there.
pub(crate) fn fetch(url: &str, part: &Path, keep: bool, right: &dyn Fn(&Path) -> bool, tell: &(dyn Fn(u64, u64) + Sync)) -> Res<()> { fetch_until(&STOP, url, part, keep, right, tell) }
/// The same, for what isn't a speech model: `stop` ends it.
pub(crate) fn fetch_until(stop: &AtomicBool, url: &str, part: &Path, keep: bool, right: &dyn Fn(&Path) -> bool, tell: &(dyn Fn(u64, u64) + Sync)) -> Res<()> { fetch_as(stop, None, url, part, keep, right, tell) }
/// The same, for what is given to some only: `auth` says who asks.
pub(crate) fn fetch_as(stop: &AtomicBool, auth: Option<&str>, url: &str, part: &Path, keep: bool, right: &dyn Fn(&Path) -> bool, tell: &(dyn Fn(u64, u64) + Sync)) -> Res<()> {
    let bad = |r: &Got| format!("Download failed (HTTP {})", r.status().as_u16());
    let io = |e: std::io::Error| e.to_string();
    let probe = get(url, auth, Some((0, 0)))?;
    if !probe.status().is_success() { return Err(bad(&probe)); }
    let total: u64 = header(&probe, "content-range").rsplit_once('/').and_then(|t| t.1.parse().ok()).unwrap_or(0);
    let parts = probe.status() == 206 && total > 2 * CHUNK;
    let kept = if keep && parts { Kept::of(part, total) } else { None };
    let out = std::fs::OpenOptions::new().create(true).write(true).truncate(kept.as_ref().is_none_or(|k| k.have.is_empty())).open(part).map_err(io)?;
    if kept.is_some() { out.set_len(total).map_err(io)?; }
    let size = |i: u64| CHUNK.min(total - i * CHUNK);
    let have = |i: u64| kept.as_ref().is_some_and(|k| k.have.contains(&i));
    let got = AtomicU64::new(if parts { (0..total.div_ceil(CHUNK)).filter(|i| have(*i)).map(size).sum() } else { 0 });
    // How much came, and what ended it early.
    let copy = |r: Got, mut at: u64, total: u64| -> (u64, Option<String>) {
        let (mut b, from, mut r) = (vec![0; 128 << 10], at, r.into_body().into_reader());
        loop {
            if stop.load(SeqCst) { return (at - from, Some(STOPPED.into())); }
            let n = match r.read(&mut b) { Ok(0) => return (at - from, None), Ok(n) => n, Err(e) => return (at - from, Some(e.to_string())) };
            if let Err(e) = crate::sys::write_all_at(&out, &b[..n], at) { return (at - from, Some(e.to_string())); }
            at += n as u64; tell(got.fetch_add(n as u64, SeqCst) + n as u64, total);
        }
    };
    if parts {
        drop(probe);
        let next = AtomicUsize::new(0);
        let failed = Mutex::new(None);
        std::thread::scope(|s| for _ in 0..total.div_ceil(CHUNK).min(6) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, SeqCst) as u64;
                let a = i * CHUNK;
                if a >= total || failed.lock().unwrap().is_some() { return; }
                if have(i) { continue; }
                let once = || -> Res<()> {
                    let r = get(url, auth, Some((a, a + size(i) - 1)))?;
                    if r.status() != 206 { return Err(bad(&r)); }
                    let (n, e) = copy(r, a, total);
                    if e.is_none() && n == size(i) { return Ok(()); }
                    got.fetch_sub(n, SeqCst);
                    Err(e.unwrap_or(BROKE.into()))
                };
                let mut r = once();
                for wait in [500, 1500, 4000] { if r.is_ok() || stop.load(SeqCst) || failed.lock().unwrap().is_some() { break; } std::thread::sleep(Duration::from_millis(wait)); r = once(); }
                match r { Ok(()) => if let Some(k) = &kept { let _ = k.to.lock().unwrap().write_all(&(i as u32).to_le_bytes()); }, Err(e) => { failed.lock().unwrap().get_or_insert(e); return; } }
            });
        });
        if let Some(e) = failed.into_inner().unwrap() { return Err(if stop.load(SeqCst) { STOPPED.into() } else { e }); }
    } else {
        // Parts are refused, so this is all of it; or the file is small: all of it at once.
        let r = if probe.status() == 206 { get(url, auth, None)? } else { probe };
        if !r.status().is_success() { return Err(bad(&r)); }
        let total = header(&r, "content-length").parse().unwrap_or(0);
        let (n, e) = copy(r, 0, total);
        if let Some(e) = e { return Err(e); }
        if total > 0 && n != total { return Err(BROKE.into()); }
    }
    (&out).flush().map_err(io)?;
    // All of it is here now, right or not: nothing to go on from.
    if let Some(k) = kept { let _ = std::fs::remove_file(k.at); }
    if right(part) { Ok(()) } else { Err(SHORT.into()) }
}
fn download(name: &str, to: &Path, urls: &[String]) -> Res<()> {
    std::fs::create_dir_all(to.parent().unwrap()).map_err(|e| e.to_string())?;
    let part = to.with_file_name(format!("{name}.zip.part"));
    let last = Mutex::new(0);
    let tell = |received: u64, total: u64| { let Ok(mut l) = last.try_lock() else { return }; if now_ms() - *l > 200 { *l = now_ms(); host::emit("stt:progress", &json!({ "name": name, "received": received, "total": total })); } };
    let mut e = "Download failed".to_owned();
    for u in urls {
        match fetch(u, &part, false, &whole, &tell).and_then(|_| std::fs::rename(&part, to).map_err(|e| e.to_string())) { Ok(()) => return Ok(()), Err(x) => { e = x; let _ = std::fs::remove_file(&part); if STOP.load(SeqCst) { break; } } }
    }
    Err(e)
}
/// {url} once the model is here, downloaded the first time; or {error}.
pub fn model(name: &Value) -> Value {
    static ONE: LazyLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = LazyLock::new(Default::default);
    let Some((n, f)) = name.as_str().and_then(|n| Some((n, file(n)?))) else { return json!({ "error": "Unknown speech model" }) };
    let one = ONE.lock().unwrap().entry(n.into()).or_default().clone(); // who asks meanwhile waits for the same download
    let _one = one.lock().unwrap();
    if !whole(&f) { if let Err(e) = download(n, &f, &sources(n)) { return json!({ "error": e }); } }
    json!({ "url": format!("tvmodel://vosk/{n}.zip") })
}
pub fn list() -> Value {
    std::fs::read_dir(dir()).into_iter().flatten().flatten().filter_map(|f| { let n = f.file_name().to_str()?.strip_suffix(".zip")?.to_owned(); (valid(&n) && whole(&f.path())).then(|| Value::from(n)) }).collect()
}

// ── Whisper ──
/// The files of onnx-community/whisper-tiny that are needed: where each is there, what it is called here, and how big it is at least.
const WHISPER: [(&str, &str, u64); 4] = [("onnx/encoder_model_quantized.onnx", "encoder.onnx", 5 << 20), ("onnx/decoder_model_merged_quantized.onnx", "decoder.onnx", 20 << 20), ("vocab.json", "vocab.json", 100 << 10), ("generation_config.json", "generation_config.json", 100)];
pub fn whisper_dir() -> PathBuf { dir().join("whisper-tiny") }
pub fn whisper_here() -> bool { let d = whisper_dir(); WHISPER.iter().all(|f| d.join(f.1).metadata().is_ok_and(|m| m.len() >= f.2)) }
/// Fetch it. `tell`: how much of how much is here.
pub fn whisper(tell: &(dyn Fn(u64, u64) + Sync)) -> Res<()> {
    let d = whisper_dir(); std::fs::create_dir_all(&d).map_err(|e| e.to_string())?; let had = AtomicU64::new(0);
    for (from, to, least) in WHISPER {
        let (to, part) = (d.join(to), d.join(format!("{to}.part"))); if to.metadata().is_ok_and(|m| m.len() >= least) { continue; }
        // The two big ones are 41 MB together, whichever is under way.
        fetch(&format!("https://huggingface.co/onnx-community/whisper-tiny/resolve/ff4177021cc41f7db950912b73ea4fdf7d01d8e7/{from}"), &part, false, &|p: &Path| p.metadata().is_ok_and(|m| m.len() > 0), &|got, _| tell(had.load(SeqCst) + got, 42 << 20)).inspect_err(|_| { let _ = std::fs::remove_file(&part); })?;
        let n = part.metadata().map(|m| m.len()).unwrap_or(0); if n < least { let _ = std::fs::remove_file(&part); return Err(SHORT.into()); } had.fetch_add(n, SeqCst); std::fs::rename(&part, &to).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// ── TinyASR (TelegramMessenger/TinyASR, Apache-2.0, downloaded on demand) ──
const TINYASR_REV: &str = "0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239";
const TINYASR_VAD_GZ: &str = "silero_vad.onnx.gz";
const TINYASR_VAD: &str = "silero_vad.onnx";
const TINYASR_VAD_MIN: u64 = 500 << 10;
const TINYASR_MODEL_MIN: u64 = 20 << 20;

pub struct TinyAsrPack {
    pub id: &'static str,
    pub lang: &'static str,
    pub label: &'static str,
    pub file: &'static str,
    pub mb: u32,
}
/// Quantized INT4 TinyASR language packs on Hugging Face. Multiple languages can share one `.tzf` file on disk.
pub const TINYASR_PACKS: &[TinyAsrPack] = &[
    TinyAsrPack { id: "tinyasr-en", lang: "en", label: "TinyASR · English (Fast)", file: "en-ru-uk.tzf", mb: 34 },
    TinyAsrPack { id: "tinyasr-ar", lang: "ar", label: "TinyASR · Arabic (Fast)", file: "ar.tzf", mb: 32 },
    TinyAsrPack { id: "tinyasr-fr", lang: "fr", label: "TinyASR · French (Fast)", file: "fr-de.tzf", mb: 33 },
    TinyAsrPack { id: "tinyasr-es", lang: "es", label: "TinyASR · Spanish (Fast)", file: "en-es-it-pt.tzf", mb: 33 },
    TinyAsrPack { id: "tinyasr-de", lang: "de", label: "TinyASR · German (Fast)", file: "fr-de.tzf", mb: 33 },
    TinyAsrPack { id: "tinyasr-pt", lang: "pt", label: "TinyASR · Portuguese (Fast)", file: "en-es-it-pt.tzf", mb: 33 },
    TinyAsrPack { id: "tinyasr-it", lang: "it", label: "TinyASR · Italian (Fast)", file: "en-es-it-pt.tzf", mb: 33 },
    TinyAsrPack { id: "tinyasr-ru", lang: "ru", label: "TinyASR · Russian (Fast)", file: "en-ru-uk.tzf", mb: 34 },
    TinyAsrPack { id: "tinyasr-uk", lang: "uk", label: "TinyASR · Ukrainian (Fast)", file: "en-ru-uk.tzf", mb: 34 },
    TinyAsrPack { id: "tinyasr-zh", lang: "zh", label: "TinyASR · Chinese (Fast)", file: "zh.tzf", mb: 38 },
    TinyAsrPack { id: "tinyasr-ja", lang: "ja", label: "TinyASR · Japanese (Fast)", file: "ja.tzf", mb: 39 },
    TinyAsrPack { id: "tinyasr-ko", lang: "ko", label: "TinyASR · Korean (Fast)", file: "ko.tzf", mb: 38 },
    TinyAsrPack { id: "tinyasr-hi", lang: "hi", label: "TinyASR · Hindi (Fast)", file: "hi-mr-ur.tzf", mb: 32 },
    TinyAsrPack { id: "tinyasr-tr", lang: "tr", label: "TinyASR · Turkish (Fast)", file: "tr-az.tzf", mb: 32 },
    TinyAsrPack { id: "tinyasr-pl", lang: "pl", label: "TinyASR · Polish (Fast)", file: "pl-cs-sk.tzf", mb: 32 },
    TinyAsrPack { id: "tinyasr-nl", lang: "nl", label: "TinyASR · Dutch (Fast)", file: "nl-sv-no-da-is-af.tzf", mb: 39 },
    TinyAsrPack { id: "tinyasr-vi", lang: "vi", label: "TinyASR · Vietnamese (Fast)", file: "vi.tzf", mb: 37 },
    TinyAsrPack { id: "tinyasr-id", lang: "id", label: "TinyASR · Indonesian (Fast)", file: "id-ms.tzf", mb: 32 },
    TinyAsrPack { id: "tinyasr-fa", lang: "fa", label: "TinyASR · Persian (Fast)", file: "fa.tzf", mb: 36 },
    TinyAsrPack { id: "tinyasr-th", lang: "th", label: "TinyASR · Thai (Fast)", file: "th-lo.tzf", mb: 37 },
];
pub fn tinyasr_pack(id: &str) -> Option<&'static TinyAsrPack> { TINYASR_PACKS.iter().find(|p| p.id == id) }
pub fn is_tinyasr(id: &str) -> bool { tinyasr_pack(id).is_some() }
pub fn tinyasr_dir() -> PathBuf { dir().join("tinyasr") }
pub fn tinyasr_files(id: &str) -> Option<(PathBuf, PathBuf, &'static str)> {
    let p = tinyasr_pack(id)?;
    let d = tinyasr_dir();
    Some((d.join(p.file), d.join(TINYASR_VAD), p.lang))
}
pub fn tinyasr_here(id: &str) -> bool {
    let Some((asr, vad, _)) = tinyasr_files(id) else { return false };
    asr.metadata().is_ok_and(|m| m.len() >= TINYASR_MODEL_MIN) && vad.metadata().is_ok_and(|m| m.len() >= TINYASR_VAD_MIN)
}
fn gunzip_file(src: &Path, dst: &Path) -> Res<u64> {
    let tmp = dst.with_file_name(format!("{}.tmp-{}", dst.file_name().and_then(|n| n.to_str()).unwrap_or("x"), random36(6)));
    let r = (|| -> std::io::Result<u64> {
        let mut gz = flate2::read::GzDecoder::new(File::open(src)?);
        let mut out = File::create(&tmp)?;
        let n = std::io::copy(&mut gz, &mut out)?;
        out.flush()?;
        Ok(n)
    })();
    match r {
        Ok(n) => {
            std::fs::rename(&tmp, dst).map_err(|e| { let _ = std::fs::remove_file(&tmp); e.to_string() })?;
            Ok(n)
        }
        Err(e) => { let _ = std::fs::remove_file(&tmp); Err(format!("Could not unpack model: {e}")) }
    }
}
/// Download a TinyASR language pack (and shared Silero VAD) on demand from Hugging Face.
pub fn tinyasr(id: &str, tell: &(dyn Fn(u64, u64) + Sync)) -> Res<()> {
    let p = tinyasr_pack(id).ok_or("Unknown TinyASR speech model.")?;
    let d = tinyasr_dir();
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let total = (p.mb as u64) << 20;
    let had = AtomicU64::new(0);
    let items: [(String, &str, u64); 2] = [
        (TINYASR_VAD_GZ.to_owned(), TINYASR_VAD, TINYASR_VAD_MIN),
        (format!("{}.gz", p.file), p.file, TINYASR_MODEL_MIN),
    ];
    for (remote, local, least) in items {
        let dst = d.join(local);
        if dst.metadata().is_ok_and(|m| m.len() >= least) { continue; }
        let gz = d.join(format!("{remote}.part"));
        let url = format!("https://huggingface.co/TelegramMessenger/TinyASR/resolve/{TINYASR_REV}/models/{remote}");
        fetch(&url, &gz, false, &|f: &Path| f.metadata().is_ok_and(|m| m.len() > 0), &|got, _| tell(had.load(SeqCst) + got, total)).inspect_err(|_| { let _ = std::fs::remove_file(&gz); })?;
        let compressed = gz.metadata().map(|m| m.len()).unwrap_or(0);
        let unpacked = gunzip_file(&gz, &dst);
        let _ = std::fs::remove_file(&gz);
        let n = unpacked?;
        if n < least { let _ = std::fs::remove_file(&dst); return Err(SHORT.into()); }
        had.fetch_add(compressed, SeqCst);
    }
    Ok(())
}

pub const TINYLID: &str = "tinylid";
const TINYLID_FILE: &str = "tinylid.bin";
const TINYLID_GZ: &str = "tinylid.bin.gz";
const TINYLID_MIN: u64 = 1 << 20;

pub fn tinylid_files() -> (PathBuf, PathBuf) {
    let d = tinyasr_dir();
    (d.join(TINYLID_FILE), d.join(TINYASR_VAD))
}
pub fn tinylid_here() -> bool {
    let (lid, vad) = tinylid_files();
    lid.metadata().is_ok_and(|m| m.len() >= TINYLID_MIN) && vad.metadata().is_ok_and(|m| m.len() >= TINYASR_VAD_MIN)
}
/// Download TinyLID (~4 MiB, 78 languages) and shared Silero VAD on demand from Hugging Face.
pub fn tinylid(tell: &(dyn Fn(u64, u64) + Sync)) -> Res<()> {
    let d = tinyasr_dir();
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let total = 5u64 << 20;
    let had = AtomicU64::new(0);
    let items: [(&str, &str, u64); 2] = [
        (TINYASR_VAD_GZ, TINYASR_VAD, TINYASR_VAD_MIN),
        (TINYLID_GZ, TINYLID_FILE, TINYLID_MIN),
    ];
    for (remote, local, least) in items {
        let dst = d.join(local);
        if dst.metadata().is_ok_and(|m| m.len() >= least) { continue; }
        let gz = d.join(format!("{remote}.part"));
        let url = format!("https://huggingface.co/TelegramMessenger/TinyASR/resolve/{TINYASR_REV}/models/{remote}");
        fetch(&url, &gz, false, &|f: &Path| f.metadata().is_ok_and(|m| m.len() > 0), &|got, _| tell(had.load(SeqCst) + got, total)).inspect_err(|_| { let _ = std::fs::remove_file(&gz); })?;
        let compressed = gz.metadata().map(|m| m.len()).unwrap_or(0);
        let unpacked = gunzip_file(&gz, &dst);
        let _ = std::fs::remove_file(&gz);
        let n = unpacked?;
        if n < least { let _ = std::fs::remove_file(&dst); return Err(SHORT.into()); }
        had.fetch_add(compressed, SeqCst);
    }
    Ok(())
}
/// ISO 639-1 language code for built-in TinyASR and Vosk speech models (for TinyLID auto-routing).
pub fn model_lang(id: &str) -> Option<&'static str> {
    if let Some(p) = tinyasr_pack(id) { return Some(p.lang); }
    match id {
        "vosk-model-small-en-us-0.15" | "vosk-model-small-en-in-0.4" => Some("en"),
        "vosk-model-small-ar-0.3" | "vosk-model-small-ar-tn-0.1-linto" => Some("ar"),
        "vosk-model-small-fr-0.22" => Some("fr"),
        "vosk-model-small-es-0.42" => Some("es"),
        "vosk-model-small-de-0.15" => Some("de"),
        "vosk-model-small-it-0.22" => Some("it"),
        "vosk-model-small-pt-0.3" => Some("pt"),
        "vosk-model-small-nl-0.22" => Some("nl"),
        "vosk-model-small-ru-0.22" => Some("ru"),
        "vosk-model-small-uk-v3-small" => Some("uk"),
        "vosk-model-small-pl-0.22" => Some("pl"),
        "vosk-model-small-tr-0.3" => Some("tr"),
        "vosk-model-small-fa-0.42" => Some("fa"),
        "vosk-model-small-hi-0.22" => Some("hi"),
        "vosk-model-small-cn-0.22" => Some("zh"),
        "vosk-model-small-ja-0.22" => Some("ja"),
        "vosk-model-small-ko-0.22" => Some("ko"),
        "vosk-model-small-vn-0.4" => Some("vi"),
        _ => None,
    }
}

/// Everything in a zip that `want` gives a name to, into a folder. It is there whole or not at all.
pub(crate) fn unpack(b: &[u8], to: &Path, want: impl Fn(&str) -> Option<String>) -> Res<()> {
    let go = |tmp: &Path| -> Option<usize> {
        let u16_ = |i: usize| Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize);
        let u32_ = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize);
        let last = b.len().checked_sub(22)?;
        let end = (last.saturating_sub(65535)..=last).rev().find(|i| u32_(*i) == Some(0x06054b50))?;
        let (mut at, mut made, mut much) = (u32_(end + 16)?, 0, 64usize << 20);
        for _ in 0..u16_(end + 10)? {
            if u32_(at)? != 0x02014b50 { return None; }
            let (method, size, all, n, local) = (u16_(at + 10)?, u32_(at + 20)?, u32_(at + 24)?, u16_(at + 28)?, u32_(at + 42)?);
            let name = String::from_utf8_lossy(b.get(at + 46..at + 46 + n)?).into_owned();
            at += 46 + n + u16_(at + 30)? + u16_(at + 32)?;
            if name.ends_with('/') { continue; }
            let Some(name) = want(&name) else { continue };
            // No honest one gets that much bigger.
            much += all; if much > (128 << 20) + b.len() * 30 { return None; }
            // Never beside the folder, whatever the file says.
            if name.is_empty() || name.contains(['\\', ':']) || name.split('/').any(|p| p.is_empty() || p == "." || p == "..") { return None; }
            let start = local + 30 + u16_(local + 26)? + u16_(local + 28)?;
            let data = b.get(start..start + size)?;
            let f = tmp.join(&name);
            std::fs::create_dir_all(f.parent()?).ok()?;
            let mut out = File::create(&f).ok()?;
            let n = match method { 0 => std::io::copy(&mut &data[..], &mut out), 8 => std::io::copy(&mut flate2::read::DeflateDecoder::new(data).take(all as u64 + 1), &mut out), _ => return None }.ok()?;
            if n != all as u64 { return None; }
            made += 1;
        }
        Some(made)
    };
    let tmp = to.with_file_name(format!("{}.part-{}", to.file_name().and_then(|n| n.to_str()).unwrap_or("x"), random36(6)));
    let ok = go(&tmp).is_some_and(|n| n > 0) && { let _ = std::fs::remove_dir_all(to); std::fs::rename(&tmp, to).is_ok() || to.is_dir() };
    let _ = std::fs::remove_dir_all(&tmp);
    if ok { Ok(()) } else { Err("Could not unpack it. Is the disk full?".into()) }
}
/// A model unpacked, as the native engine reads it: the folder it is in, and its name there.
pub fn unpacked(name: &str) -> Res<(PathBuf, String)> {
    if let Some(m) = crate::hub::one(name) { return Ok((m.dir(), "model".into())); }
    let zip = file(name).ok_or("Unknown speech model")?;
    let to = dir().join(name);
    if !to.is_dir() {
        let b = std::fs::read(&zip).map_err(|_| "That speech model isn't downloaded.")?;
        unpack(&b, &to, |n| n.split_once('/').map(|n| n.1.to_owned()))?;
    }
    Ok((dir(), name.into()))
}
/// Vosk itself, as its makers publish it for Python (Apache-2.0): this very file and no other.
const ENGINE: Option<(&str, &str)> =
    if cfg!(all(windows, target_arch = "x86_64")) { Some(("c0/4c/deb0861f7da9696f8a255f1731bb73e9412cca29c4b3888a3fcb2a930a59/vosk-0.3.45-py3-none-win_amd64.whl", "6994ddc68556c7e5730c3b6f6bad13320e3519b13ce3ed2aa25a86724e7c10ac")) }
    else if cfg!(all(target_os = "linux", target_arch = "x86_64")) { Some(("fc/ca/83398cfcd557360a3d7b2d732aee1c5f6999f68618d1645f38d53e14c9ff/vosk-0.3.45-py3-none-manylinux_2_12_x86_64.manylinux2010_x86_64.whl", "25e025093c4399d7278f543568ed8cc5460ac3a4bf48c23673ace1e25d26619f")) }
    else if cfg!(target_os = "macos") { Some(("44/19/5e8299237bc2005c3d155d3b48adba6fd6484465ad5c970302fc1d37947d/vosk-0.3.44-py3-none-macosx_10_6_universal2.whl", "029d0b3d6a5cff874c575b8a5814a4cccfb37608cff52e846c02a8c67a882801")) }
    else if cfg!(all(target_os = "linux", target_arch = "aarch64")) { Some(("a4/23/3130a69fa0bf4f5566a52e415c18cd854bf561547bb6505666a6eb1bb625/vosk-0.3.45-py3-none-manylinux2014_aarch64.whl", "54efb47dd890e544e9e20f0316413acec7f8680d04ec095c6140ab4e70262704")) }
    else { None };
/// The speech engine, fetched the first time.
pub fn engine() -> Res<PathBuf> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let to = dir().join("engine-vosk-0.3.45");
    let lib = to.join(if cfg!(windows) { "libvosk.dll" } else if cfg!(target_os = "macos") { "libvosk.dyld" } else { "libvosk.so" });
    if lib.is_file() { return Ok(lib); }
    let (at, sum) = ENGINE.ok_or("There is no speech engine for this kind of computer. Whisper works on every one.")?;
    let bad = |e: &str| format!("Could not get the speech engine: {e}");
    let p = net::get(&format!("https://files.pythonhosted.org/packages/{at}"), &[], 600, 64 << 20).filter(|p| p.status == 200).ok_or_else(|| bad("the download failed. It needs the internet the first time."))?;
    use sha2::{Digest, Sha256};
    if Sha256::digest(&p.body).iter().map(|b| format!("{b:02x}")).collect::<String>() != sum { return Err(bad("the file that came is not the right one.")); }
    std::fs::create_dir_all(dir()).map_err(|e| bad(&e.to_string()))?;
    unpack(&p.body, &to, |n| n.strip_prefix("vosk/").filter(|n| n.ends_with(".dll") || n.ends_with(".so") || n.ends_with(".dyld")).map(Into::into)).map_err(|e| bad(&e))?;
    if lib.is_file() { Ok(lib) } else { Err(bad("it isn't in what was downloaded.")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{serve, Reply};
    #[test]
    fn downloads() {
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        let zip = |n: usize| { let mut b = b"PK\x03\x04".to_vec(); b.extend((0..n).map(|i| (i * 7 % 251) as u8)); b.extend(b"PK\x05\x06"); b.extend([0; 18]); Arc::new(b) };
        let (big, small) = (zip(20 << 20), zip(1000));
        let (b2, s2) = (big.clone(), small.clone());
        serve(l, 1000, move |q, _| {
            let f = if q.target.contains("big") { &b2 } else { &s2 };
            if q.target.contains("missing") { return Some(Reply::new(404, "text/plain", "no")); }
            if q.target.contains("cut") { return Some(Reply::new(200, "application/zip", f[..500].to_vec())); }
            let r = q.header("range").strip_prefix("bytes=").and_then(|r| r.split_once('-')).filter(|_| !q.target.contains("plain"));
            Some(match r { Some((a, b)) => { let (a, b): (usize, usize) = (a.parse().unwrap(), b.parse().unwrap()); Reply::new(206, "application/zip", f[a..=b].to_vec()).with("Content-Range", format!("bytes {a}-{b}/{}", f.len())) } None => Reply::new(200, "application/zip", f.to_vec()) })
        });
        let d = std::env::temp_dir().join(format!("tv-stt-{}", random36(8)));
        for (path, want) in [("big", &big), ("small", &small), ("plain-small", &small), ("plain-big", &big)] {
            let to = d.join(format!("{path}.zip"));
            // A source that fails is followed by the next one.
            download(path, &to, &[format!("{at}/missing"), format!("{at}/cut"), format!("{at}/{path}")]).unwrap();
            assert!(std::fs::read(&to).unwrap() == **want, "{path}");
        }
        assert_eq!(download("x", &d.join("x.zip"), &[format!("{at}/cut")]).unwrap_err(), SHORT);
        assert!(!d.join("x.zip.part").exists());
        assert!(!valid("../x") && !valid("vosk-model-a/b") && valid("vosk-model-small-en-us-0.15"));
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn unpacks_and_stays_inside() {
        // One stored file; the names in both places of the zip.
        let zip = |name: &str, body: &[u8]| {
            let (n, len) = ((name.len() as u16).to_le_bytes(), (body.len() as u32).to_le_bytes()); let mut b = b"PK\x03\x04".to_vec(); b.extend([0; 14]); b.extend(len); b.extend(len); b.extend(n); b.extend([0; 2]); b.extend(name.as_bytes()); b.extend(body);
            let dir = b.len() as u32; b.extend(b"PK\x01\x02"); b.extend([0; 16]); b.extend(len); b.extend(len); b.extend(n); b.extend([0; 12]); b.extend(0u32.to_le_bytes()); b.extend(name.as_bytes());
            let size = b.len() as u32 - dir; b.extend(b"PK\x05\x06"); b.extend([0, 0, 0, 0, 1, 0, 1, 0]); b.extend(size.to_le_bytes()); b.extend(dir.to_le_bytes()); b.extend([0; 2]); b
        };
        let d = std::env::temp_dir().join(format!("tv-zip-{}", random36(8))); std::fs::create_dir_all(&d).unwrap(); let all = |n: &str| Some(n.to_owned());
        unpack(&zip("am/final.mdl", b"hello"), &d.join("m"), all).unwrap(); assert_eq!(std::fs::read(d.join("m/am/final.mdl")).unwrap(), b"hello");
        for bad in ["../x", "a/../../x", "/x", "C:x", "a\\x"] { assert!(unpack(&zip(bad, b"no"), &d.join("b"), all).is_err(), "{bad}"); } assert!(unpack(b"nothing", &d.join("b"), all).is_err());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1); let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn tinyasr_packs_and_gunzip() {
        use flate2::{write::GzEncoder, Compression};
        assert!(is_tinyasr("tinyasr-en") && is_tinyasr("tinyasr-ar") && !is_tinyasr("vosk-model-small-en-us-0.15"));
        let (asr, vad, lang) = tinyasr_files("tinyasr-en").unwrap();
        assert_eq!((asr.file_name().unwrap(), vad.file_name().unwrap(), lang), (std::ffi::OsStr::new("en-ru-uk.tzf"), std::ffi::OsStr::new("silero_vad.onnx"), "en"));
        let d = std::env::temp_dir().join(format!("tv-tinyasr-{}", random36(8)));
        std::fs::create_dir_all(&d).unwrap();
        let gz = d.join("sample.tzf.gz");
        let dst = d.join("sample.tzf");
        let mut enc = GzEncoder::new(File::create(&gz).unwrap(), Compression::fast());
        enc.write_all(b"tinyasr-payload-12345").unwrap();
        enc.finish().unwrap();
        assert_eq!(gunzip_file(&gz, &dst).unwrap(), 21);
        assert_eq!(std::fs::read(&dst).unwrap(), b"tinyasr-payload-12345");
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn tinylid_and_model_lang() {
        let (lid, vad) = tinylid_files();
        assert_eq!(lid.file_name().unwrap(), std::ffi::OsStr::new("tinylid.bin"));
        assert_eq!(vad.file_name().unwrap(), std::ffi::OsStr::new("silero_vad.onnx"));
        assert_eq!(model_lang("tinyasr-ar"), Some("ar"));
        assert_eq!(model_lang("vosk-model-small-fr-0.22"), Some("fr"));
        assert_eq!(model_lang("vosk-model-small-cn-0.22"), Some("zh"));
        assert_eq!(model_lang("whisper-tiny-multilingual"), None);
    }
}
