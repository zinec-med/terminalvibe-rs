//! The one that reads aloud with NeuTTS (tv_core::tts): this program once more, with no window, for one text. It speaks while it still
//! makes the rest. Its end gives all it took in memory back, and ends the sound at once.
//!
//! In: the text. Out: nothing, or why it didn't work.
use libloading::Library;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::io::Read;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{sync_channel, SyncSender};
use tv_core::tts;

/// The word this program is started with for it; the language comes after it.
pub const WORD: &str = "read-this-aloud";
/// So many samples a second, in one channel, is what it makes.
const RATE: u32 = 24000;
type P = *mut c_void;
/// As in its neutts.h.
#[repr(C)] struct Options { threads: c_int, data: *const c_char, neural: c_int, telemetry: c_int, later: [c_int; 4] }
type Heard = unsafe extern "C" fn(*const f32, usize, P) -> c_int;

pub fn run(lang: &str) -> i32 {
    let mut t = String::new(); let _ = std::io::stdin().read_to_string(&mut t); match read(lang, &t) { Ok(()) => 0, Err(e) => { println!("{e}"); 1 } }
}
fn read(lang: &str, text: &str) -> Result<(), String> {
    if let Some(e) = tts::cannot() { return Err(format!("{e}.")); }
    // Before its library is there, and with no other thread yet: it counts how it is used, and that is nobody's business.
    unsafe { std::env::set_var("NEUTTS_TELEMETRY", "0"); std::env::set_var("DO_NOT_TRACK", "1"); }
    let dir = tts::dir(); let (voice, says) = tts::voice(lang).ok_or("There is no voice for this language.")?; let bad = |e: libloading::Error| format!("The voice engine failed to load: {e}");
    #[cfg(windows)] let l: Library = unsafe { libloading::os::windows::Library::load_with_flags(dir.join(tts::LIB), libloading::os::windows::LOAD_WITH_ALTERED_SEARCH_PATH) }.map_err(bad)?.into();
    #[cfg(not(windows))] let l = unsafe { Library::new(dir.join(tts::LIB)) }.map_err(bad)?;
    macro_rules! get { ($n:literal) => { *unsafe { l.get($n) }.map_err(bad)? } }
    let why: unsafe extern "C" fn() -> *const c_char = get!(b"neutts_last_error\0"); let ok = |s: c_int| if s == 0 { Ok(()) } else { let p = unsafe { why() }; Err(if p.is_null() { format!("The voice engine failed ({s}).") } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }) };
    let standard: unsafe extern "C" fn() -> Options = get!(b"neutts_options_default\0"); let open: unsafe extern "C" fn(*const c_char, *const c_char, *const Options, *mut P) -> c_int = get!(b"neutts_model_open\0");
    let voiced: unsafe extern "C" fn(P, *const c_char, *const c_char, *const c_char, *mut P) -> c_int = get!(b"neutts_voice_open\0"); let speak: unsafe extern "C" fn(P, P, *const c_char, *const c_char, u64, Heard, P, *mut P) -> c_int = get!(b"neutts_synthesize_stream\0");
    // It gets names inside its own folder only: so there is no "é" of a user's name in them.
    std::env::set_current_dir(&dir).map_err(|e| e.to_string())?; let c = |s: &str| CString::new(s.replace('\0', "")).unwrap(); let data = c("neutts-data"); let file = voice.file_name().and_then(|n| n.to_str()).map(|n| c(&format!("voices/{n}"))).ok_or("That voice isn't here.")?;
    let mut o = unsafe { standard() }; o.data = data.as_ptr(); o.telemetry = 0; let (mut model, mut who) = (null_mut(), null_mut()); let lang = c(lang);
    ok(unsafe { open(c(tts::SPEAKS).as_ptr(), c(tts::SOUNDS).as_ptr(), &o, &mut model) })?; ok(unsafe { voiced(model, file.as_ptr(), c(&says).as_ptr(), lang.as_ptr(), &mut who) })?;
    // What is made waits here until it is heard: about half a minute of it, and no more is made before some of that is gone.
    let (tx, rx) = sync_channel::<Vec<i16>>(380); let player = std::thread::spawn(move || -> Result<(), String> { let mut out: Option<out::Out> = None; for b in rx { if out.is_none() { let mut o = out::Out::open()?; /* a loudspeaker that wakes up may swallow the first moment: that is of silence */ for _ in 0..2 { o.put(&vec![0; RATE as usize / 12])?; } out = Some(o); } out.as_mut().unwrap().put(&b)?; } if let Some(o) = &mut out { o.rest(); } Ok(()) });
    let mut r = Ok(()); for t in tts::pieces(text) { let t = c(&t); r = ok(unsafe { speak(model, who, t.as_ptr(), lang.as_ptr(), 0, made, (&tx as *const SyncSender<Vec<i16>>) as P, null_mut()) }); if r.is_err() { break; } }
    drop(tx); let played = player.join().unwrap_or_else(|_| Err("The sound stopped by itself.".into()));
    // (Closing a model takes a while, and the end of this program does it as well.)
    std::mem::forget(l); played.and(r)
}
/// Some more of it is made. 0: no more, nobody hears it.
unsafe extern "C" fn made(s: *const f32, n: usize, to: P) -> c_int {
    if n == 0 { return 1; } let (s, to) = unsafe { (std::slice::from_raw_parts(s, n), &*(to as *const SyncSender<Vec<i16>>)) };
    for p in s.chunks(RATE as usize / 12) { if to.send(p.iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16).collect()).is_err() { return 0; } } 1
}

/// Linux: the sound server's own simple way, else ALSA.
#[cfg(target_os = "linux")]
mod out {
    use super::*;
    use std::ffi::{c_long, c_uint};
    #[repr(C)] struct Spec { format: c_int, rate: u32, channels: u8 }
    #[repr(C)] struct Room { max: u32, target: u32, pre: u32, least: u32, part: u32 }
    enum Way { Pulse { write: unsafe extern "C" fn(P, *const c_void, usize, *mut c_int) -> c_int, drain: unsafe extern "C" fn(P, *mut c_int) -> c_int }, Alsa { write: unsafe extern "C" fn(P, *const c_void, usize) -> c_long, again: unsafe extern "C" fn(P, c_int, c_int) -> c_int, drain: unsafe extern "C" fn(P) -> c_int } }
    pub struct Out { p: P, way: Way, _lib: Library }
    impl Out {
        pub fn open() -> Result<Out, String> { Out::pulse().or_else(Out::alsa).ok_or_else(|| "No loudspeaker was found.".into()) }
        fn pulse() -> Option<Out> { unsafe {
            let l = Library::new("libpulse-simple.so.0").ok()?; let new: unsafe extern "C" fn(*const c_char, *const c_char, c_int, *const c_char, *const c_char, *const Spec, *const c_void, *const Room, *mut c_int) -> P = *l.get(b"pa_simple_new\0").ok()?;
            let way = Way::Pulse { write: *l.get(b"pa_simple_write\0").ok()?, drain: *l.get(b"pa_simple_drain\0").ok()? };
            // A quarter of a second lies ready: enough not to break off, and it starts soon.
            let mut e = 0; let p = new(null(), c"TerminalVibe".as_ptr(), 1, null(), c"Reading aloud".as_ptr(), &Spec { format: 3, rate: RATE, channels: 1 }, null(), &Room { max: u32::MAX, target: RATE / 2, pre: u32::MAX, least: u32::MAX, part: u32::MAX }, &mut e); (!p.is_null()).then(|| Out { p, way, _lib: l })
        } }
        fn alsa() -> Option<Out> { unsafe {
            let l = Library::new("libasound.so.2").ok()?; let open: unsafe extern "C" fn(*mut P, *const c_char, c_int, c_int) -> c_int = *l.get(b"snd_pcm_open\0").ok()?; let set: unsafe extern "C" fn(P, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int = *l.get(b"snd_pcm_set_params\0").ok()?;
            let way = Way::Alsa { write: *l.get(b"snd_pcm_writei\0").ok()?, again: *l.get(b"snd_pcm_recover\0").ok()?, drain: *l.get(b"snd_pcm_drain\0").ok()? }; let mut p = null_mut(); if open(&mut p, c"default".as_ptr(), 0, 0) < 0 || set(p, 2, 3, 1, RATE, 1, 250_000) < 0 { return None; } Some(Out { p, way, _lib: l })
        } }
        pub fn put(&mut self, b: &[i16]) -> Result<(), String> { let gone = || Err("The sound output went away.".to_owned()); match &self.way {
            Way::Pulse { write, .. } => { let mut e = 0; if unsafe { write(self.p, b.as_ptr().cast(), b.len() * 2, &mut e) } < 0 { return gone(); } }
            Way::Alsa { write, again, .. } => { let (mut at, mut bad) = (0, 0); while at < b.len() { let n = unsafe { write(self.p, b[at..].as_ptr().cast(), b.len() - at) }; if n > 0 { at += n as usize; bad = 0; } else { bad += 1; if bad > 5 || n < 0 && unsafe { again(self.p, n as c_int, 1) } < 0 { return gone(); } } } }
        } Ok(()) }
        /// Wait until all is heard.
        pub fn rest(&mut self) { unsafe { match &self.way { Way::Pulse { drain, .. } => { let mut e = 0; drain(self.p, &mut e); } Way::Alsa { drain, .. } => { drain(self.p); } } } }
    }
}
/// Windows: whatever plays sound there, eight pieces ahead at most.
#[cfg(windows)]
mod out {
    use super::*;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Media::Audio::*;
    use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    const N: usize = 8; const SIZE: u32 = std::mem::size_of::<WAVEHDR>() as u32;
    /// The pieces stay where they are for as long as Windows reads in them.
    pub struct Out { h: HWAVEOUT, bell: HANDLE, at: usize, heads: Box<[WAVEHDR; N]>, room: [Vec<i16>; N] }
    impl Out {
        pub fn open() -> Result<Out, String> { unsafe {
            let bell = CreateEventW(null(), 0, 0, null()); let f = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 1, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * 2, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0 }; let mut h: HWAVEOUT = std::mem::zeroed();
            let e = waveOutOpen(&mut h, WAVE_MAPPER, &f, bell as usize, 0, CALLBACK_EVENT); if e != 0 { return Err(format!("Windows gives no loudspeaker (error {e}).")); } Ok(Out { h, bell, at: 0, heads: Box::new(std::mem::zeroed()), room: Default::default() })
        } }
        /// The piece at `i` is heard. (One that was never used is.)
        fn free(&mut self, i: usize) -> Result<(), String> { unsafe { let d: *mut WAVEHDR = &mut self.heads[i]; if (*d).lpData.is_null() { return Ok(()); } let mut n = 0; while std::ptr::read_volatile(std::ptr::addr_of!((*d).dwFlags)) & WHDR_DONE == 0 { WaitForSingleObject(self.bell, 100); n += 1; if n > 60 { return Err("The sound output went away.".into()); } } waveOutUnprepareHeader(self.h, d, SIZE); *d = std::mem::zeroed(); Ok(()) } }
        pub fn put(&mut self, b: &[i16]) -> Result<(), String> { let i = self.at; self.free(i)?; self.room[i] = b.to_vec(); let d = &mut self.heads[i]; d.lpData = self.room[i].as_mut_ptr().cast(); d.dwBufferLength = b.len() as u32 * 2; self.at = (i + 1) % N; if unsafe { waveOutPrepareHeader(self.h, d, SIZE) != 0 || waveOutWrite(self.h, d, SIZE) != 0 } { return Err("The sound output went away.".into()); } Ok(()) }
        /// (What was read from the last piece is still on its way to the loudspeaker for a moment.)
        pub fn rest(&mut self) { for i in 0..N { let _ = self.free(i); } std::thread::sleep(std::time::Duration::from_millis(200)); }
    }
}
/// macOS: an audio queue, which gives each piece back once it was heard.
#[cfg(target_os = "macos")]
mod out {
    use super::*;
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::time::Duration;
    #[repr(C)] struct Format { rate: f64, id: u32, flags: u32, packet: u32, frames: u32, frame: u32, channels: u32, bits: u32, zero: u32 }
    #[repr(C)] struct Buffer { room: u32, data: *mut i16, bytes: u32, user: P, most: u32, packets: P, n: u32 }
    #[link(name = "AudioToolbox", kind = "framework")] unsafe extern "C" {
        fn AudioQueueNewOutput(f: *const Format, back: unsafe extern "C" fn(P, P, *mut Buffer), user: P, run: P, mode: P, flags: u32, q: *mut P) -> i32; fn AudioQueueAllocateBuffer(q: P, n: u32, b: *mut *mut Buffer) -> i32;
        fn AudioQueueEnqueueBuffer(q: P, b: *mut Buffer, n: u32, d: P) -> i32; fn AudioQueueStart(q: P, at: P) -> i32;
    }
    const N: usize = 8; const MOST: usize = RATE as usize / 12;
    unsafe extern "C" fn back(user: P, _: P, b: *mut Buffer) { unsafe { let _ = (*(user as *const Sender<usize>)).send(b as usize); } }
    pub struct Out { q: P, free: Receiver<usize>, n: usize, _tx: Box<Sender<usize>> }
    impl Out {
        pub fn open() -> Result<Out, String> { unsafe {
            let (tx, free) = channel(); let tx = Box::new(tx); let none = null_mut(); let mut q = none; let f = Format { rate: RATE as f64, id: 0x6c70_636d, flags: 4 | 8, packet: 2, frames: 1, frame: 2, channels: 1, bits: 16, zero: 0 };
            let e = AudioQueueNewOutput(&f, back, (&*tx as *const Sender<usize>) as P, none, none, 0, &mut q); if e != 0 { return Err(format!("macOS gives no loudspeaker (error {e}).")); }
            for _ in 0..N { let mut b = null_mut(); if AudioQueueAllocateBuffer(q, MOST as u32 * 2, &mut b) != 0 { return Err("No loudspeaker was found.".into()); } let _ = tx.send(b as usize); } Ok(Out { q, free, n: 0, _tx: tx })
        } }
        fn next(&mut self) -> Result<*mut Buffer, String> { self.free.recv_timeout(Duration::from_secs(6)).map(|b| b as *mut Buffer).map_err(|_| "The sound output went away.".into()) }
        pub fn put(&mut self, s: &[i16]) -> Result<(), String> { let b = self.next()?; let n = s.len().min(MOST); unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), (*b).data, n); (*b).bytes = n as u32 * 2; if AudioQueueEnqueueBuffer(self.q, b, 0, null_mut()) != 0 { return Err("The sound output went away.".into()); } self.n += 1; if self.n == 2 { AudioQueueStart(self.q, null_mut()); } } Ok(()) }
        pub fn rest(&mut self) { if self.n == 1 { unsafe { AudioQueueStart(self.q, null_mut()); } } for _ in 0..N { if self.next().is_err() { break; } } std::thread::sleep(Duration::from_millis(250)); }
    }
}
