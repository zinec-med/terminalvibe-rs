//! Text that is not to be read: letters from Unicode's last private plane are painted as a bar of grain, as wide as the letters would be.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
static ON: AtomicBool = AtomicBool::new(false);
/// Whether text is looked through for such letters at all. True: that is new.
pub fn set_on(on: bool) -> bool { ON.swap(on, Relaxed) != on }
/// From here on in Unicode's last private plane: a letter to be painted smudged.
pub const VEIL: u32 = 0x10f000;
/// The same for the first and the last of them, where the bar over them is round.
pub const FIRST: u32 = 0x10d000; pub const LAST: u32 = 0x10e000;
pub fn on() -> bool { ON.load(Relaxed) }
/// The letter behind a veiled one.
pub fn behind(c: char) -> Option<char> { let n = c as u32; if (FIRST..VEIL + 0x1000).contains(&n) { char::from_u32((n - FIRST) % 0x1000) } else { None } }
/// Is it the first, is it the last?
pub fn ends(c: char) -> (bool, bool) { let n = c as u32; ((FIRST..LAST).contains(&n), (LAST..VEIL).contains(&n)) }
pub fn veiled(t: &str) -> bool { t.contains(|c| behind(c).is_some()) }
