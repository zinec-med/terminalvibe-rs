//! Colours: the user's theme, one of the library's or a file of their own.
use serde_json::Value;
pub use tv_ui::theme::*;

/// From the app's saved state: theme and light or dark.
pub fn of(state: &Value) -> Theme {
    let name = state["theme"].as_str().unwrap_or("graphite"); let own = Theme::list();
    let custom = Some(name).filter(|n| !n.contains(['/', '\\'])).and_then(|n| tv_core::config::read_json(&tv_core::util::config_dir().join("themes").join(format!("{n}.json")))).unwrap_or_default();
    // "system" can't be asked without a desktop portal: dark.
    let t = [&own[name], &custom, &own["graphite"]].into_iter().find(|t| t["bg"].is_string()).unwrap(); Theme::from_json(t, state["colorScheme"] != "light")
}
