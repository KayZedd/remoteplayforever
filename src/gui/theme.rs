//! A fixed, low-light palette for the launcher and the in-game session dock.

use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};
use gpui_kit::{App, Window};

const THEMES: &str = include_str!("theme.json");
const DARK: &str = "RemotePlayForever Dark";

/// Apply the same theme independently of desktop appearance.
pub fn install(window: &mut Window, cx: &mut App) {
    let registry = ThemeRegistry::global_mut(cx);
    if let Err(e) = registry.load_themes_from_str(THEMES) {
        crate::runner::log(&format!("Theme load failed: {e:#}"));
    }
    let dark = registry.themes().get(DARK).cloned();

    let theme = Theme::global_mut(cx);
    if let Some(dark) = dark {
        theme.dark_theme = dark;
    }
    Theme::change(ThemeMode::Dark, Some(window), cx);
}

/// GPUI defaults to motion enabled. Read the Windows accessibility setting
/// once when opening the app, before any entrance animation is scheduled.
pub fn sync_motion(cx: &mut App) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut enabled = 1i32;
    // SAFETY: this query writes a BOOL into the supplied writable i32.
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0)
    };
    if ok != 0 {
        cx.set_reduce_motion(enabled == 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noir_palette_is_registered_as_dark() {
        let set: serde_json::Value = serde_json::from_str(THEMES).unwrap();
        let themes = set["themes"].as_array().unwrap();
        let names: Vec<_> = themes.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, [DARK]);
        let modes: Vec<_> = themes.iter().map(|t| t["mode"].as_str().unwrap()).collect();
        assert_eq!(modes, ["dark"]);
    }

    #[test]
    fn every_color_is_a_hex_value() {
        let set: serde_json::Value = serde_json::from_str(THEMES).unwrap();
        for theme in set["themes"].as_array().unwrap() {
            for (key, value) in theme["colors"].as_object().unwrap() {
                let hex = value.as_str().unwrap();
                let digits = hex
                    .strip_prefix('#')
                    .unwrap_or_else(|| panic!("{key}: {hex}"));
                assert!(
                    matches!(digits.len(), 6 | 8) && digits.chars().all(|c| c.is_ascii_hexdigit()),
                    "{key}: {hex}"
                );
            }
        }
    }
}
