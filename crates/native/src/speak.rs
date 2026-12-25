//! An answer read aloud, by the voice the system has: speech-dispatcher or eSpeak on Linux, Windows' own, `say` on a Mac.
use crate::app::{Act, App};
use crate::md::{self, Block};
use crate::toasts::{Kind, Toast};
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
    const L: [(&str, &str); 6] = [("en", " the and is of to in that it for you with this are was not "), ("fr", " le la les des et est une que dans pour vous pas sur avec ce du au "), ("es", " el los las y es una que por para con del se no como esta "), ("de", " der die das und ist ein eine nicht mit auf für den von zu sie "), ("it", " il lo gli e è una che di per con non della sono questo "), ("pt", " o os as e é uma que para com não do da em você isso ")];
    let words: Vec<String> = t.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).take(400).map(|w| format!(" {} ", w.to_lowercase())).collect();
    let mut best = ("en", 0); for (id, small) in L { let n = words.iter().filter(|w| small.contains(w.as_str())).count(); if n > best.1 { best = (id, n); } } best.0
}
/// The program that says what it is given, and whether that is as base64.
fn program(lang: &str) -> Option<(Command, bool, bool)> {
    #[cfg(windows)] {
        use std::os::windows::process::CommandExt; let c = match lang { "fr" => "fr-FR", "es" => "es-ES", "de" => "de-DE", "it" => "it-IT", "pt" => "pt-BR", "ar" => "ar-SA", _ => "en-US" };
        let s = format!("Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; try {{ $s.SelectVoiceByHints('NotSet', 'NotSet', 0, [Globalization.CultureInfo]'{c}') }} catch {{}}; $s.Speak([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String([Console]::In.ReadToEnd().Trim())))");
        let mut p = Command::new("powershell.exe"); p.args(["-NoProfile", "-NonInteractive", "-Command", &s]).creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW); return Some((p, true, false));
    }
    #[cfg(target_os = "macos")] { let _ = lang; let mut p = Command::new("say"); p.args(["-f", "-"]); return Some((p, false, false)); }
    #[cfg(all(unix, not(target_os = "macos")))] {
        let env = std::env::vars().collect(); let has = |n: &str| tv_core::util::which(n, &env);
        if let Some(b) = has("spd-say") { let mut p = Command::new(b); p.args(["-w", "-e", "-l", lang]); return Some((p, false, true)); }
        let b = has("espeak-ng").or_else(|| has("espeak"))?; let mut p = Command::new(b); p.args(["-v", lang, "--stdin"]); Some((p, false, false))
    }
}
impl App {
    /// Read this aloud; the same again stops it.
    pub fn speak(&mut self, id: &str, text: &str) {
        let same = self.voice.take().is_some_and(|v| v.text == text); self.untoast("voice"); if same { return; }
        let t = heard(text); if t.is_empty() { return self.say("There is nothing to read in this answer"); }
        let Some((mut p, coded, dispatcher)) = program(tongue(&t)) else { return self.toast(Toast::new(Kind::Info, "No voice found on this computer").more("Install speech-dispatcher or espeak-ng, then try again").lasting(8000)) };
        let mut c = match p.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() { Ok(c) => c, Err(e) => return self.toast(Toast::new(Kind::Bad, "Could not read this aloud").more(&e.to_string())) };
        if let Some(mut i) = c.stdin.take() { let t = if coded { tv_core::util::b64(t.as_bytes()) } else { t }; std::thread::spawn(move || { let _ = i.write_all(t.as_bytes()); }); }
        let n = crate::chat::now() as u64; let child = Arc::new(Mutex::new(c)); self.voice = Some(Voice { n, text: text.into(), child: child.clone(), dispatcher });
        let tab = id.to_owned(); std::thread::spawn(move || loop { std::thread::sleep(Duration::from_millis(200)); let r = child.lock().map(|mut c| c.try_wait()); match r { Ok(Ok(None)) => {} Ok(Ok(Some(s))) => return crate::tell(crate::Ev::Chat(tab, "spoken", json!({ "n": n, "ok": s.success() }))), _ => return } });
        self.toast(Toast::new(Kind::Busy, "Reading aloud").named("voice").with("Stop", Act::Chat(id.into(), "hush".into())));
    }
    pub fn hush(&mut self) { self.voice = None; self.untoast("voice"); }
    /// It came to its end, or never got a word out.
    pub fn spoken(&mut self, v: &serde_json::Value) { if self.voice.as_ref().is_none_or(|x| Some(x.n) != v["n"].as_u64()) { return; } self.hush(); if v["ok"] != true { self.toast(Toast::new(Kind::Bad, "The system's voice could not read this")); } }
}
#[cfg(test)] mod tests {
    #[test] fn heard() { assert_eq!(super::heard("# Title\n\nSome **bold** `x`.\n\n```sh\nrm -rf\n```\n\n- one\n- two"), "Title\nSome bold x.\none\ntwo"); assert_eq!(super::heard("```\na\n```"), ""); }
    #[test] fn tongue() { for (l, t) in [("en", "This is the way to do it, and it works."), ("fr", "Voici la liste des fichiers, et le test est dans ce dossier."), ("es", "El archivo es para los tests y no se cambia."), ("de", "Das ist nicht die Datei, und der Test läuft mit."), ("ar", "هذا هو الملف الذي تم تغييره")] { assert_eq!(super::tongue(t), l, "{t}"); } }
}
