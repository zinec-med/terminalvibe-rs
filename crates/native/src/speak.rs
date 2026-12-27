//! An answer read aloud, by one of the voices there are (voices.rs): NeuTTS, or the system's: speech-dispatcher or eSpeak on Linux,
//! Windows' own, `say` on a Mac.
use crate::app::{Act, App};
use crate::md::{self, Block};
use crate::toasts::{Kind, Toast};
use crate::voices::{self, program, Reader};
use serde_json::json;
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What is being read: which one it is, its text, and the program that reads it.
pub struct Voice { n: u64, text: String, child: Arc<Mutex<Child>>, dispatcher: bool }
impl Drop for Voice {
    fn drop(&mut self) {
        if let Ok(mut c) = self.child.lock() { let over = matches!(c.try_wait(), Ok(Some(_))); if !over { let _ = c.kill(); let _ = c.wait(); if self.dispatcher { let _ = Command::new("spd-say").arg("-C").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|mut c| c.wait()); } } }
    }
}
/// What of an answer is worth hearing: no code, no tables of it.
pub fn heard(t: &str) -> String { let l: Vec<Block> = md::parse(t).into_iter().filter(|b| !matches!(b, Block::Code { .. } | Block::Html(..) | Block::Math(_) | Block::Rule)).collect(); md::words(&l).trim().to_owned() }
/// The language of a text, by its small words.
pub fn tongue(t: &str) -> &'static str {
    let arabic = t.chars().filter(|c| ('\u{600}'..='\u{6ff}').contains(c)).count(); if arabic * 3 > t.chars().filter(|c| c.is_alphabetic()).count() && arabic > 0 { return "ar"; }
    // (Japanese has signs of its own between the Chinese ones.)
    let n = |a: char, b: char| t.chars().filter(|c| (a..=b).contains(c)).count(); let (kana, hangul, han) = (n('\u{3040}', '\u{30ff}'), n('\u{ac00}', '\u{d7af}'), n('\u{4e00}', '\u{9fff}')); if (kana + hangul + han) * 3 > t.chars().filter(|c| c.is_alphabetic()).count() && kana + hangul + han > 0 { return if hangul > kana + han { "ko" } else if kana * 10 > han { "ja" } else { "zh" }; }
    const L: [(&str, &str); 6] = [("en", " the and is of to in that it for you with this are was not "), ("fr", " le la les des et est une que dans pour vous pas sur avec ce du au "), ("es", " el los las y es una que por para con del se no como esta "), ("de", " der die das und ist ein eine nicht mit auf für den von zu sie "), ("it", " il lo gli e è una che di per con non della sono questo "), ("pt", " o os as e é uma que para com não do da em você isso ")];
    let words: Vec<String> = t.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).take(400).map(|w| format!(" {} ", w.to_lowercase())).collect();
    let mut best = ("en", 0); for (id, small) in L { let n = words.iter().filter(|w| small.contains(w.as_str())).count(); if n > best.1 { best = (id, n); } } best.0
}
/// The program that says what it is given, and whether that is as base64.
fn command(r: Reader, lang: &str) -> Option<(Command, bool)> {
    match r {
        Reader::Neutts => {
            // On Linux an update may have put another file in this one's place: that one still is what runs.
            let mut p = Command::new(if cfg!(target_os = "linux") { "/proc/self/exe".into() } else { std::env::current_exe().ok()? }); p.args([crate::aloud::WORD, lang]);
            #[cfg(windows)] { use std::os::windows::process::CommandExt; p.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW); } Some((p, false))
        }
        #[cfg(windows)] Reader::System => {
            use std::os::windows::process::CommandExt; let c = match lang { "fr" => "fr-FR", "es" => "es-ES", "de" => "de-DE", "it" => "it-IT", "pt" => "pt-BR", "ar" => "ar-SA", "ko" => "ko-KR", "zh" => "zh-CN", "ja" => "ja-JP", _ => "en-US" };
            let s = format!("Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; try {{ $s.SelectVoiceByHints('NotSet', 'NotSet', 0, [Globalization.CultureInfo]'{c}') }} catch {{}}; $s.Speak([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String([Console]::In.ReadToEnd().Trim())))");
            let mut p = Command::new("powershell.exe"); p.args(["-NoProfile", "-NonInteractive", "-Command", &s]).creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW); Some((p, true))
        }
        #[cfg(not(windows))] Reader::System => { let mut p = Command::new("say"); p.args(["-f", "-"]); Some((p, false)) }
        Reader::Dispatcher => { let mut p = Command::new(program("spd-say")?); p.args(["-w", "-e", "-l", lang]); Some((p, false)) }
        Reader::Espeak => { let mut p = Command::new(program("espeak-ng").or_else(|| program("espeak"))?); p.args(["-v", if lang == "zh" { "cmn" } else { lang }, "--stdin"]); Some((p, false)) }
    }
}
impl App {
    /// Read this aloud; the same again stops it.
    pub fn speak(&mut self, id: &str, text: &str) {
        let same = self.voice.take().is_some_and(|v| v.text == text); self.untoast("voice"); if same { return; }
        let t = heard(text); if t.is_empty() { return self.say("There is nothing to read in this answer"); } let lang = tongue(&t); let chosen = crate::settings::value(self, "thread.readAloud");
        match voices::pick(chosen.as_str().unwrap_or(""), lang, &voices::here()) {
            Ok(r) => self.read_with(r, id, text, t, lang), Err(false) => self.open_voices(Some((id.into(), text.into()))),
            Err(true) => self.toast(Toast::new(Kind::Info, "This voice doesn't know the language").more("Get another one to have this answer read aloud.").with("Voices", Act::Chat(id.into(), "voices".into())).lasting(8000)),
        }
    }
    /// Hear how one sounds.
    pub fn try_voice(&mut self, r: Reader) { const T: &str = "Hello! This is how answers sound when I read them to you."; let same = self.voice.take().is_some_and(|v| v.text == r.id()); self.untoast("voice"); if !same { self.read_with(r, "", r.id(), T.into(), "en"); } }
    fn read_with(&mut self, r: Reader, id: &str, text: &str, t: String, lang: &str) {
        let Some((mut p, coded)) = command(r, lang) else { return self.toast(Toast::new(Kind::Bad, "Could not read this aloud").more(&format!("{} isn't here any more.", r.name()))) };
        let mut c = match p.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() { Ok(c) => c, Err(e) => return self.toast(Toast::new(Kind::Bad, "Could not read this aloud").more(&e.to_string())) };
        if let Some(mut i) = c.stdin.take() { let t = if coded { tv_core::util::b64(t.as_bytes()) } else { t }; std::thread::spawn(move || { let _ = i.write_all(t.as_bytes()); }); }
        // Only ours says there why it failed.
        let out = c.stdout.take().map(|mut o| std::thread::spawn(move || { let mut s = String::new(); let _ = std::io::Read::read_to_string(&mut o, &mut s); s }));
        let n = crate::chat::now() as u64; let child = Arc::new(Mutex::new(c)); self.voice = Some(Voice { n, text: text.into(), child: child.clone(), dispatcher: r == Reader::Dispatcher });
        let tab = id.to_owned(); std::thread::spawn(move || loop { std::thread::sleep(Duration::from_millis(200)); let r2 = child.lock().map(|mut c| c.try_wait()); match r2 { Ok(Ok(None)) => {} Ok(Ok(Some(s))) => { let why = if s.success() || r != Reader::Neutts { String::new() } else { out.and_then(|o| o.join().ok()).unwrap_or_default() }; return crate::tell(crate::Ev::Chat(tab, "spoken", json!({ "n": n, "ok": s.success(), "why": why.trim() }))) } _ => return } });
        self.toast(Toast::new(Kind::Busy, "Reading aloud").named("voice").with("Stop", Act::Chat(id.into(), "hush".into())));
    }
    pub fn hush(&mut self) { self.voice = None; self.untoast("voice"); }
    /// It came to its end, or never got a word out.
    pub fn spoken(&mut self, v: &serde_json::Value) { if self.voice.as_ref().is_none_or(|x| Some(x.n) != v["n"].as_u64()) { return; } self.hush(); if v["ok"] != true { let w = v["why"].as_str().unwrap_or(""); let t = Toast::new(Kind::Bad, "The voice could not read this"); self.toast(if w.is_empty() { t } else { t.more(w).lasting(8000) }); } }
}
#[cfg(test)] mod tests {
    #[test] fn heard() { assert_eq!(super::heard("# Title\n\nSome **bold** `x`.\n\n```sh\nrm -rf\n```\n\n- one\n- two"), "Title\nSome bold x.\none\ntwo"); assert_eq!(super::heard("```\na\n```"), ""); }
    #[test] fn tongue() { for (l, t) in [("en", "This is the way to do it, and it works."), ("fr", "Voici la liste des fichiers, et le test est dans ce dossier."), ("es", "El archivo es para los tests y no se cambia."), ("de", "Das ist nicht die Datei, und der Test läuft mit."), ("ar", "هذا هو الملف الذي تم تغييره"), ("ko", "이 파일은 어제 바뀌었습니다 README"), ("zh", "这个文件昨天改了 README"), ("ja", "このファイルは昨日変更されました")] { assert_eq!(super::tongue(t), l, "{t}"); } }
}
