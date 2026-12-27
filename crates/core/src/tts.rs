//! A voice that reads answers aloud on this computer: NeuTTS Mini 1 (Neuphonic, NeuTTS Open License 1.1), in ~/.terminalvibe/voices.
//! Its engine is the library its makers publish for Python on PyPI, that very file and no other; the model comes from Hugging Face,
//! where it is given only to an account that accepted its licence. So it takes a token, which is used for this and kept nowhere.
use crate::stt::{self, STOPPED};
use crate::{net, util::*};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};

/// Whoever wants the download under way to end sets this.
pub static STOP: AtomicBool = AtomicBool::new(false);
/// Where its licence is read and accepted, and where a token is made.
pub const PAGE: &str = "https://huggingface.co/neuphonic/neutts-mini-1";
pub const TOKENS: &str = "https://huggingface.co/settings/tokens";
const REV: &str = "0d00c58515ae2063ef41a9781a64005a0bab6ed0";
pub const SPEAKS: &str = "neutts-backbone-q8_0.gguf";
pub const SOUNDS: &str = "neutts-decoder-q8_0.gguf";
const MODEL: [(&str, u64, &str); 2] = [(SOUNDS, 24_452_704, "3d08dd4dc9ba827b15aa14dc6e3f84bf5fee78d72f4e70ceb204090025bdc72d"), (SPEAKS, 54_083_840, "03385d49ed39ff33cb560cb996b4d687c2bd504d9f9cc4bc1e829ee6deb7c119")];
/// The engine for this kind of computer: where on PyPI, how big, and its sum.
const ENGINE: Option<(&str, u64, &str)> =
    if cfg!(all(windows, target_arch = "x86_64")) { Some(("ab/93/a9ae0dc467f7ed2c48e56345baae5c0401154996defda403fae23230592a/neutts-2.0.1-py3-none-win_amd64.whl", 10_689_759, "32365bbc0da068cff984c03591e3e5c38aeb89910306ea00002c4676917115b9")) }
    else if cfg!(all(target_os = "linux", target_arch = "x86_64")) { Some(("1a/12/829998f8c98b59d02ef16d8d37abf54298c004bf969e349a823a224c41ff/neutts-2.0.1-py3-none-manylinux_2_27_x86_64.manylinux_2_28_x86_64.whl", 11_192_565, "fcd679b7a0c96fd3c76f417a00dfbf998758d9ea111354b85f90563f12f3c3d9")) }
    else if cfg!(all(target_os = "linux", target_arch = "aarch64")) { Some(("8b/d8/4aa650addd3a9dd88bc37ac219073641a58855db69f19ce49734ac17bf4a/neutts-2.0.1-py3-none-manylinux_2_27_aarch64.manylinux_2_28_aarch64.whl", 10_882_777, "0342b5bb11134322873d29cf8ab0f118139b65dd06a362fc28c40d9a77aa3dc7")) }
    else if cfg!(all(target_os = "macos", target_arch = "aarch64")) { Some(("a0/8b/190ba35689ca06a38648db4191c75497f50a3190ad6f1d6e7e1b7c8e40f0/neutts-2.0.1-py3-none-macosx_11_0_arm64.whl", 9_989_854, "70d7bbab02e3ddc6d646acc1afeb31b5015ab15a8fbcc936f87f1574d814b8dc")) }
    else { None };
pub const LIB: &str = if cfg!(windows) { "neutts.dll" } else if cfg!(target_os = "macos") { "libneutts.dylib" } else { "libneutts.so" };
/// The first voice of each language it speaks. (Japanese needs a dictionary of another 107 MB, which isn't fetched.)
const VOICES: [(&str, &str); 8] = [("en", "amelia"), ("fr", "camille"), ("de", "jonas"), ("es", "lucia"), ("it", "giulia"), ("pt", "rafael"), ("ko", "minji"), ("zh", "wei")];

pub fn dir() -> PathBuf { config_dir().join("voices").join("neutts-mini-1") }
/// All it takes to fetch it, in bytes.
pub fn size() -> u64 { MODEL.iter().map(|m| m.1).sum::<u64>() + ENGINE.map_or(0, |e| e.1) }
/// Why it can't run on this computer, if it can't.
pub fn cannot() -> Option<&'static str> {
    if ENGINE.is_none() { return Some("Not made for this kind of computer"); }
    #[cfg(target_arch = "x86_64")] if !(std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma")) { return Some("Needs a processor with AVX2"); }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))] if !(std::arch::is_aarch64_feature_detected!("dotprod") && std::arch::is_aarch64_feature_detected!("fp16")) { return Some("Needs a newer ARM processor"); }
    None
}
pub fn here() -> bool { here_at(&dir()) }
fn here_at(d: &Path) -> bool { d.join(LIB).is_file() && d.join("voices/voices.json").is_file() && MODEL.iter().all(|m| d.join(m.0).metadata().is_ok_and(|f| f.len() == m.1)) }
pub fn speaks(lang: &str) -> bool { VOICES.iter().any(|v| v.0 == lang) }
/// The file of a language's voice, and what is said in the recording it was made from.
pub fn voice(lang: &str) -> Option<(PathBuf, String)> { voice_at(&dir(), lang) }
fn voice_at(d: &Path, lang: &str) -> Option<(PathBuf, String)> {
    let n = VOICES.iter().find(|v| v.0 == lang)?.1; let d = d.join("voices"); let all: Value = serde_json::from_slice(&std::fs::read(d.join("voices.json")).ok()?).ok()?;
    Some((d.join(format!("{n}.mtv")), all[n]["transcript"].as_str()?.to_owned()))
}
/// The token `hf auth login` keeps on this computer, looked for where Hugging Face's own programs do.
pub fn known_token() -> Option<String> {
    let v = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty()); if let Some(t) = v("HF_TOKEN") { return Some(t.trim().into()); }
    let home = v("HF_HOME").map(PathBuf::from).unwrap_or_else(|| v("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".cache")).join("huggingface")); let at = v("HF_TOKEN_PATH").map(PathBuf::from).unwrap_or_else(|| home.join("token"));
    std::fs::read_to_string(at).ok().map(|t| t.trim().to_owned()).filter(|t| token_ok(t))
}
/// Something that can stand in a header.
pub fn token_ok(t: &str) -> bool { (8..200).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') }

/// Fetch all of it. What came before a break is kept for the next try; what was stopped is thrown away.
pub fn download(token: &str, tell: &(dyn Fn(u64, u64) + Sync)) -> Res<()> { let (at, sum) = ENGINE.map(|e| (format!("https://files.pythonhosted.org/packages/{}", e.0), e.2)).ok_or("It isn't made for this kind of computer.")?; let hub = if cfg!(debug_assertions) { std::env::var("TV_HUB").ok() } else { None }; download_at(hub.as_deref().unwrap_or("https://huggingface.co"), &at, sum, &MODEL, &dir(), token, tell) }
fn download_at(hub: &str, engine: &str, engine_sum: &str, model: &[(&str, u64, &str)], to: &Path, token: &str, tell: &(dyn Fn(u64, u64) + Sync)) -> Res<()> {
    if !token_ok(token) { return Err("That isn't a Hugging Face token. It begins with hf_.".into()); }
    let io = |e: std::io::Error| if e.kind() == std::io::ErrorKind::StorageFull { "The disk is full.".to_owned() } else { e.to_string() }; let tmp = to.with_file_name("neutts-mini-1.part"); std::fs::create_dir_all(&tmp).map_err(io)?; let all = size(); let had = AtomicU64::new(0); let auth = format!("Bearer {token}");
    let go = || -> Res<()> {
        for (name, size, sum) in model {
            let (at, part) = (tmp.join(name), tmp.join(format!("{name}.part"))); if !at.metadata().is_ok_and(|m| m.len() == *size) {
                let right = |p: &Path| p.metadata().is_ok_and(|m| m.len() == *size) && file_sum(p).as_deref() == Some(*sum);
                stt::fetch_as(&STOP, Some(&auth), &format!("{hub}/neuphonic/neutts-mini-1/resolve/{REV}/{name}"), &part, true, &right, &|got, _| tell(had.load(SeqCst) + got.min(*size), all)).map_err(|e| match &*e {
                    "Download failed (HTTP 401)" => "Hugging Face doesn't know that token. Copy it again, or make a new one with read access.".to_owned(), "Download failed (HTTP 403)" => "This account can't open the model yet. Accept its licence on Hugging Face with the same account, and give the token read access to gated repositories.".into(),
                    e if e == stt::SHORT => { let _ = std::fs::remove_file(&part); "What came isn't the file it should be. Try again.".into() } e if e == STOPPED => e.into(), e if e.contains("os error 28") || e.contains("os error 112") => "The disk is full.".into(), e => format!("{}. What came is kept: try again to go on from there.", e.trim_end_matches('.')) })?;
                std::fs::rename(&part, &at).map_err(io)?;
            }
            had.fetch_add(*size, SeqCst); tell(had.load(SeqCst), all);
        }
        if !tmp.join(LIB).is_file() {
            let p = net::get(engine, &[], 600, 64 << 20).filter(|p| p.status == 200).ok_or("The voice engine could not be downloaded from PyPI. Try again: the model is kept.")?; if sum(&p.body) != engine_sum { return Err("The voice engine that came isn't the right file.".into()); }
            stt::unpack(&p.body, &tmp, wanted)?; if !tmp.join(LIB).is_file() { return Err("The voice engine isn't in what was downloaded.".into()); }
        }
        if STOP.load(SeqCst) { return Err(STOPPED.into()); } tell(all, all); let _ = std::fs::remove_dir_all(to); std::fs::rename(&tmp, to).map_err(io)
    };
    go().inspect_err(|_| if STOP.load(SeqCst) { let _ = std::fs::remove_dir_all(&tmp); })
}
/// What of the engine's package is of use here: the library, what it knows about writing, the voices, and the licences.
fn wanted(n: &str) -> Option<String> {
    if let Some(n) = n.strip_prefix("neutts/") { return (n == LIB || n.starts_with("neutts-data/") || n.starts_with("voices/")).then(|| n.to_owned()); } n.split_once(".dist-info/licenses/").map(|n| format!("licenses/{}", n.1))
}
fn sum(b: &[u8]) -> String { use sha2::{Digest, Sha256}; Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect() }
fn file_sum(p: &Path) -> Option<String> { use sha2::{Digest, Sha256}; let (mut f, mut h, mut b) = (std::fs::File::open(p).ok()?, Sha256::new(), vec![0; 1 << 20]); loop { let n = std::io::Read::read(&mut f, &mut b).ok()?; if n == 0 { break; } h.update(&b[..n]); } Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect()) }
/// Take it away. From the first moment on it doesn't count as here.
pub fn remove() -> Res<()> { let (d, gone) = (dir(), dir().with_file_name("neutts-mini-1.gone")); if !d.is_dir() { return Ok(()); } let _ = std::fs::remove_dir_all(&gone); std::fs::rename(&d, &gone).and_then(|_| std::fs::remove_dir_all(&gone)).map_err(|e| format!("Could not delete it: {e}")) }

/// A text in pieces it says in one go: it stops after 30 seconds. They end where a sentence does, or else between words.
pub fn pieces(t: &str) -> Vec<String> {
    let wide = |c: char| ('\u{2e80}'..='\u{9fff}').contains(&c) || ('\u{ac00}'..='\u{d7af}').contains(&c); let mut out: Vec<String> = vec![]; const MOST: usize = 260;
    let weight = |s: &str| s.chars().map(|c| if wide(c) { 4 } else { 1 }).sum::<usize>();
    let mut say = |s: &str| { let s = s.trim(); if s.chars().any(char::is_alphanumeric) { out.push(s.to_owned()); } };
    for line in t.lines() {
        // Sentences first.
        let c: Vec<(usize, char)> = line.char_indices().collect(); let mut l = vec![]; let mut from = 0;
        for (i, (at, ch)) in c.iter().enumerate() { let end = at + ch.len_utf8(); let next = c.get(i + 1).map(|n| n.1); if matches!(ch, '。' | '！' | '？') || matches!(ch, '.' | '!' | '?' | ';' | ':') && next.is_none_or(char::is_whitespace) { l.push(&line[from..end]); from = end; } } l.push(&line[from..]);
        let mut now = String::new();
        for s in l {
            if weight(&now) + weight(s) <= MOST { now.push_str(s); continue; } say(&std::mem::take(&mut now)); if weight(s) <= MOST { now.push_str(s); continue; }
            let mut n = 0; for w in s.split_inclusive(|c: char| c.is_whitespace() || matches!(c, '，' | '、' | '；')) { let k = weight(w); if n + k > MOST && n > 0 { say(&std::mem::take(&mut now)); n = 0; } if k > MOST { for c in w.chars() { n += weight(c.encode_utf8(&mut [0; 4])); now.push(c); if n > MOST { say(&std::mem::take(&mut now)); n = 0; } } } else { now.push_str(w); n += k; } }
        }
        say(&now);
    } out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{serve, Reply};
    #[test] fn cut_in_pieces() {
        assert_eq!(pieces("One. Two!\n\n- \nThree 3.5 is one"), ["One. Two!", "Three 3.5 is one"]); let long = "This is a sentence of forty letters, yes. ".repeat(30); let l = pieces(&long); assert!(l.len() >= 5 && l.iter().all(|p| p.len() <= 260 && p.ends_with("yes.")), "{l:?}"); assert_eq!(l.join(" "), long.trim());
        let l = pieces(&"word ".repeat(400)); assert!(l.iter().all(|p| p.len() <= 260)); assert_eq!(l.join(" "), "word ".repeat(400).trim()); let l = pieces(&"x".repeat(1000)); assert!(l.len() >= 4 && l.concat().len() == 1000); let l = pieces(&"他们在这里。".repeat(60)); assert!(l.iter().all(|p| p.chars().count() <= 65 && p.ends_with('。')), "{l:?}"); assert!(pieces("... --").is_empty());
    }
    #[test] fn of_the_package() { assert_eq!(wanted(&format!("neutts/{LIB}")).as_deref(), Some(LIB)); assert_eq!(wanted("neutts/voices/amelia.mtv").as_deref(), Some("voices/amelia.mtv")); assert_eq!(wanted("neutts-2.0.1.dist-info/licenses/LICENSE").as_deref(), Some("licenses/LICENSE")); assert!(wanted("neutts/_telemetry.py").is_none() && wanted("neutts/samples/paul.pt").is_none()); }
    #[test] fn tokens() { assert!(token_ok("hf_abcdefGHI123") && !token_ok("hf_abc def ghi") && !token_ok("hf_abc\r\nX: y") && !token_ok("")); }
    /// Without a token, with one that may not, and with one that may; and the token goes to nobody but the one it is for.
    #[test] fn fetched() {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(vec![])); let (s2, s3) = (seen.clone(), seen.clone()); let big: Vec<u8> = (0..(17usize << 20)).map(|i| (i % 253) as u8).collect(); let b2 = big.clone();
        let far = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap(); let store = format!("http://localhost:{}", far.local_addr().unwrap().port());
        serve(far, 1000, move |q, _| { s2.lock().unwrap().push(("store", q.header("authorization").to_owned())); Some(match q.header("range").strip_prefix("bytes=").and_then(|r| r.split_once('-')) { Some((a, b)) => { let (a, b): (usize, usize) = (a.parse().unwrap(), b.parse().unwrap()); Reply::new(206, "x/y", b2[a..=b].to_vec()).with("Content-Range", format!("bytes {a}-{b}/{}", b2.len())) } None => Reply::new(200, "x/y", b2.clone()) }) });
        let hub = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap(); let at = format!("http://{}", hub.local_addr().unwrap());
        serve(hub, 1000, move |q, _| { s3.lock().unwrap().push(("hub", q.header("authorization").to_owned())); Some(match &*q.header("authorization") { "Bearer hf_goodgood" => Reply::new(302, "text/plain", "").with("Location", format!("{store}/x")), "Bearer hf_notallowed" => Reply::new(403, "text/plain", "no"), _ => Reply::new(401, "text/plain", "no") }) });
        let d = std::env::temp_dir().join(format!("tv-tts-{}", random36(8))); let to = d.join("neutts-mini-1"); let s = sum(&big); let model = [("a.gguf", big.len() as u64, &*s)]; let get = |t: &str| download_at(&at, &format!("{at}/none"), "", &model, &to, t, &|_, _| ()).unwrap_err();
        assert!(get("nope").contains("begins with hf_")); assert!(get("hf_unknown1").contains("doesn't know")); assert!(get("hf_notallowed").contains("Accept its licence")); assert!(seen.lock().unwrap().iter().all(|s| s.0 == "hub"));
        assert!(get("hf_goodgood").contains("voice engine could not")); assert_eq!(std::fs::read(d.join("neutts-mini-1.part/a.gguf")).unwrap(), big); let l = seen.lock().unwrap(); assert!(l.iter().any(|s| s.0 == "store") && l.iter().all(|s| s.0 == "hub" || s.1.is_empty()), "{l:?}"); let _ = std::fs::remove_dir_all(d);
    }
}
