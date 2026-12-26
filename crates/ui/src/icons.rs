//! Icons by the names the original uses for them (its style sheet, vendor/lucide/icons.css). Generated.
/// Kinds of files: a sheet with letters on it. These are drawn, not in the font: the first has this number.
pub const LETTERED: u32 = 0xf0000;
pub const STOP: u32 = 0xe083;
pub const LETTERS: [&str; 32] = ["JS", "JSX", "TS", "TSX", "HTML", "XML", "CSS", "MD", "JSON", "YML", "ENV", "PY", "RS", "GO", "C", "C++", "C#", "JAVA", "RB", "PHP", "SH", "VUE", "SVL", "SQL", "TXT", "PDF", "XLS", "CSV", "DOC", "PPT", "SVG", "ZIP"];
/// A name TerminalVibe uses (Phosphor's), or any of Lucide's: those are looked up when the first is asked for. 0: there is none.
pub fn icon(name: &str) -> u32 { NAMES.binary_search_by(|n| n.0.cmp(name)).map_or_else(|_| lucide(name), |i| NAMES[i].1) }
fn lucide(name: &str) -> u32 { static BY: std::sync::OnceLock<std::collections::HashMap<&str, u32>> = std::sync::OnceLock::new(); if name.trim().is_empty() { return 0; } BY.get_or_init(|| all().iter().map(|i| (i.0.as_str(), i.1)).collect()).get(name).copied().unwrap_or(0) }
static NAMES: [(&str, u32); 231] = [
    ("activity", 0xe038), ("archive", 0xe041), ("arrow-bend-down-right", 0xe0a2), ("arrow-bend-up-left", 0xe0a7), ("arrow-circle-up", 0xe07b),
    ("arrow-clockwise", 0xe149), ("arrow-counter-clockwise", 0xe148), ("arrow-elbow-up-right", 0xe0a8), ("arrow-left", 0xe048), ("arrow-line-right", 0xe459),
    ("arrow-right", 0xe049), ("arrow-square-in", 0xe4b5), ("arrow-square-out", 0xe0b9), ("arrow-u-up-left", 0xe2a1), ("arrow-u-up-right", 0xe2a0), ("arrow-up", 0xe04a),
    ("arrow-up-right", 0xe04d), ("arrows-clockwise", 0xe145), ("arrows-down-up", 0xe046), ("arrows-in-line-vertical", 0xe228), ("arrows-left-right", 0xe24a),
    ("arrows-out", 0xe21a), ("at", 0xe04e), ("brackets-curly", 0xe36a), ("brain", 0xe3c6), ("browser", 0xe426), ("browsers", 0xe426), ("caret-double-down", 0xe071),
    ("caret-double-up", 0xe074), ("caret-down", 0xe06d), ("caret-left", 0xe06e), ("caret-right", 0xe06f), ("caret-up", 0xe070), ("chart-bar", 0xe2a3),
    ("chat-circle-dots", 0xe565), ("chat-circle-plus", 0xe567), ("chat-circle-text", 0xe116), ("chats-circle", 0xe40d), ("check", 0xe06c), ("check-circle", 0xe226),
    ("chevron-down", 0xe06d), ("chevron-up", 0xe070), ("chevrons-down-up", 0xe228), ("chevrons-up-down", 0xe211), ("circle", 0xe076), ("circle-dot", 0xe345),
    ("circle-half", 0xe09d), ("circle-notch", 0xe10a), ("clipboard-text", 0xe086), ("clock", 0xe087), ("clock-counter-clockwise", 0xe1f5), ("cloud", 0xe088),
    ("code", 0xe093), ("columns", 0xe098), ("columns-2", 0xe098), ("copy", 0xe09e), ("corners-in", 0xe11a), ("corners-out", 0xe112), ("cursor", 0xe1c3),
    ("desktop", 0xe11d), ("dot", 0xe44f), ("dots-six", 0xe0ea), ("dots-six-vertical", 0xe0eb), ("dots-three", 0xe0b6), ("dots-three-vertical", 0xe0b7),
    ("download-simple", 0xe0b2), ("eraser", 0xe28f), ("eye", 0xe0ba), ("eye-slash", 0xe0bb), ("faders-horizontal", 0xe29a), ("file", 0xe0c0),
    ("file-archive", LETTERED + 31), ("file-audio", 0xe31a), ("file-c", LETTERED + 14), ("file-code", 0xe0c3), ("file-cpp", LETTERED + 15), ("file-cs", LETTERED + 16),
    ("file-css", LETTERED + 6), ("file-csv", LETTERED + 27), ("file-diff", 0xe317), ("file-doc", LETTERED + 28), ("file-env", LETTERED + 10), ("file-go", LETTERED + 13),
    ("file-html", LETTERED + 4), ("file-image", 0xe31c), ("file-ini", 0xe316), ("file-java", LETTERED + 17), ("file-jpg", 0xe31c), ("file-js", LETTERED + 0),
    ("file-json", LETTERED + 8), ("file-jsx", LETTERED + 1), ("file-md", LETTERED + 7), ("file-pdf", LETTERED + 25), ("file-php", LETTERED + 19), ("file-png", 0xe31c),
    ("file-ppt", LETTERED + 29), ("file-py", LETTERED + 11), ("file-rb", LETTERED + 18), ("file-rs", LETTERED + 12), ("file-sh", LETTERED + 20),
    ("file-sql", LETTERED + 23), ("file-svelte", LETTERED + 22), ("file-svg", LETTERED + 30), ("file-text", 0xe0cc), ("file-ts", LETTERED + 2),
    ("file-tsx", LETTERED + 3), ("file-txt", LETTERED + 24), ("file-video", 0xe321), ("file-vue", LETTERED + 21), ("file-xls", LETTERED + 26), ("file-xml", LETTERED + 5),
    ("file-yml", LETTERED + 9), ("flask-conical", 0xe0d5), ("flip-horizontal", 0xe360), ("folder", 0xe0d7), ("folder-git", 0xe409), ("folder-minus", 0xe0d8),
    ("folder-open", 0xe247), ("folder-plus", 0xe0d9), ("folder-simple", 0xe0d7), ("folder-simple-plus", 0xe0d9), ("folder-tree", 0xe33c), ("folders", 0xe33f),
    ("funnel-simple", 0xe460), ("gauge", 0xe1bf), ("gear", 0xe154), ("gear-six", 0xe154), ("git-branch", 0xe0e2), ("git-commit", 0xe0e3), ("git-diff", 0xe317),
    ("git-fork", 0xe28d), ("git-merge", 0xe0e4), ("git-pull-request", 0xe0e5), ("globe", 0xe0e8), ("globe-hemisphere-west", 0xe1f3), ("hammer", 0xe0ec),
    ("hand-pointing", 0xe1e8), ("hand-wave", 0xe1d7), ("hard-drives", 0xe0ed), ("highlighter", 0xe0f4), ("image", 0xe0f6), ("image-broken", 0xe1c0), ("infinity", 0xe1e7),
    ("info", 0xe0f9), ("keyboard", 0xe284), ("layout-dashboard", 0xe1c1), ("lightning", 0xe1b4), ("line-segment", 0xe51d), ("linux-logo", 0xe181), ("list", 0xe106),
    ("list-checks", 0xe1d0), ("lock", 0xe10b), ("lock-simple", 0xe10b), ("lock-simple-open", 0xe10c), ("magic-wand", 0xe357), ("magnifying-glass", 0xe151),
    ("magnifying-glass-minus", 0xe1b7), ("magnifying-glass-plus", 0xe1b6), ("microphone", 0xe118), ("minus-circle", 0xe07e), ("note-pencil", 0xe172),
    ("open-ai-logo", 0xe1bb), ("panel-bottom", 0xe42c), ("panel-right-close", 0xe432), ("panel-right-open", 0xe434), ("paperclip", 0xe12d), ("pause", 0xe12e),
    ("pencil-simple", 0xe1f9), ("pencil-simple-line", 0xe130), ("picture-in-picture", 0xe3af), ("pilcrow", 0xe3a3), ("play", 0xe13c), ("plus", 0xe13d),
    ("push-pin", 0xe259), ("push-pin-simple", 0xe259), ("push-pin-slash", 0xe2b6), ("puzzle-piece", 0xe29c), ("question", 0xe082), ("quotes", 0xe239), ("reply", 0xe22a),
    ("robot", 0xe1bb), ("rows", 0xe439), ("rows-2", 0xe439), ("selection", 0xe1cb), ("selection-all", 0xe509), ("server", 0xe153), ("shapes", 0xe4b3), ("shield", 0xe158),
    ("shield-slash", 0xe15a), ("sidebar-right", 0xe431), ("sidebar-simple", 0xe12a), ("sign-in", 0xe10d), ("sliders-horizontal", 0xe29a), ("sort-ascending", 0xe04c),
    ("sort-descending", 0xe047), ("sparkle", 0xe47e), ("speaker-high", 0xe1ab), ("speaker-x", 0xe1ac), ("square", 0xe167), ("square-activity", 0xe4b4),
    ("square-dashed-mouse-pointer", 0xe509), ("square-dot", 0xe16e), ("square-minus", 0xe171), ("square-plus", 0xe173), ("square-split-horizontal", 0xe098),
    ("square-split-vertical", 0xe439), ("squares-four", 0xe0ff), ("stack", 0xe529), ("star", 0xe176), ("stop", 0xe167), ("stop-circle", 0xe083), ("sun", 0xe178),
    ("terminal", 0xe181), ("terminal-window", 0xe20a), ("text-aa", 0xe198), ("text-t", 0xe198), ("text-wrap", 0xe248), ("timer", 0xe1e0), ("trash", 0xe18e),
    ("trend-down", 0xe190), ("trend-up", 0xe191), ("user", 0xe19f), ("user-circle", 0xe461), ("user-switch", 0xe46a), ("users", 0xe1a4), ("warning", 0xe193),
    ("warning-circle", 0xe077), ("wrench", 0xe1b1), ("x", 0xe1b2), ("x-circle", 0xe084), ("x-square", 0xe175),
];
/// Every icon of the full set, by name.
pub fn all() -> &'static [(String, u32)] {
    static ALL: std::sync::OnceLock<Vec<(String, u32)>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| { let b = miniz_oxide::inflate::decompress_to_vec(include_bytes!("../assets/lucide-names.z")).unwrap_or_default(); String::from_utf8_lossy(&b).lines().filter_map(|l| { let (n, c) = l.split_once(' ')?; Some((n.into(), u32::from_str_radix(c, 16).ok()?)) }).collect() })
}
/// The font with all of them, unpacked when one is needed that isn't in the small one.
pub fn font() -> &'static [u8] { static ALL: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new(); ALL.get_or_init(|| miniz_oxide::inflate::decompress_to_vec(include_bytes!("../assets/lucide.z")).unwrap_or_default()) }
/// The name of one of these by its code, for who draws it with pictures of its own (the phone app).
pub fn name_of(code: u32) -> Option<&'static str> { if code == 0 { return None; } NAMES.iter().find(|n| n.1 == code).map(|n| n.0).or_else(|| all().iter().find(|n| n.1 == code).map(|n| n.0.as_str())) }
