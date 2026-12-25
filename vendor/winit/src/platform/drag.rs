//! What is dragged in from other programs, where it is while it is dragged, and text as well as files.
//! (Not a part of winit: added for TerminalVibe.)
use std::path::PathBuf;
use std::sync::Mutex;

/// What happens to something that is dragged over the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Dragged {
    /// It is over the window: whether that is text, and where, in the window's pixels.
    Over(bool, i32, i32),
    /// It left the window, or can't be read.
    Gone,
    /// Files were dropped.
    Files(Vec<PathBuf>, i32, i32),
    /// Text was dropped.
    Text(String, i32, i32),
}

type Ear = Box<dyn FnMut(Dragged) + Send>;
static EAR: Mutex<Option<Ear>> = Mutex::new(None);

/// From now on `f` hears of it, and the file events of the window aren't sent.
pub fn listen(f: impl FnMut(Dragged) + Send + 'static) {
    *EAR.lock().unwrap() = Some(Box::new(f));
}

/// Tell who listens. False: nobody does.
pub(crate) fn say(d: Option<Dragged>) -> bool {
    match (&mut *EAR.lock().unwrap(), d) {
        (Some(f), Some(d)) => {
            f(d);
            true
        },
        (e, _) => e.is_some(),
    }
}

/// Files, when all that is listed are files; else what is listed, as text.
#[cfg_attr(not(x11_platform), allow(dead_code))]
pub(crate) fn uris(data: &[u8]) -> Dragged {
    let all = String::from_utf8_lossy(data);
    let l: Vec<&str> =
        all.split(['\r', '\n', '\0']).map(str::trim).filter(|u| !u.is_empty() && !u.starts_with('#')).collect();
    let file = |u: &&str| {
        let p = u.strip_prefix("file://")?;
        // A host may stand before the path.
        let p = &p[p.find('/')?..];
        let b: Vec<u8> = percent_encoding::percent_decode(p.as_bytes()).collect();
        use std::os::unix::ffi::OsStringExt;
        Some(PathBuf::from(std::ffi::OsString::from_vec(b)))
    };
    match l.iter().map(file).collect::<Option<Vec<_>>>() {
        Some(f) if !f.is_empty() => Dragged::Files(f, 0, 0),
        _ if l.is_empty() => Dragged::Gone,
        _ => Dragged::Text(l.join("\n"), 0, 0),
    }
}

#[test]
fn lists() {
    assert_eq!(
        uris(b"# a\r\nfile:///tmp/a%20b\r\nfile://host/c\r\n"),
        Dragged::Files(vec!["/tmp/a b".into(), "/c".into()], 0, 0)
    );
    assert_eq!(uris(b"https://a.b/c%20d\r\n"), Dragged::Text("https://a.b/c%20d".into(), 0, 0));
    assert_eq!(uris(b"\r\n"), Dragged::Gone);
}
