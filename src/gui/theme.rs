//! The app's light and dark palettes (`theme.json`), switched with the OS appearance.

use gpui_kit::component::{Theme, ThemeRegistry};
use gpui_kit::{App, Window};

const THEMES: &str = include_str!("theme.json");
const LIGHT: &str = "RemotePlayForever Light";
const DARK: &str = "RemotePlayForever Dark";

/// Register both palettes and apply the one matching the window's appearance.
pub fn install(window: &mut Window, cx: &mut App) {
    let registry = ThemeRegistry::global_mut(cx);
    if let Err(e) = registry.load_themes_from_str(THEMES) {
        crate::runner::log(&format!("Theme load failed: {e:#}"));
    }
    let light = registry.themes().get(LIGHT).cloned();
    let dark = registry.themes().get(DARK).cloned();

    let theme = Theme::global_mut(cx);
    if let Some(light) = light {
        theme.light_theme = light;
    }
    if let Some(dark) = dark {
        theme.dark_theme = dark;
    }
    sync(window, cx);
}

/// Follow the OS light/dark setting.
pub fn sync(window: &mut Window, cx: &mut App) {
    Theme::sync_system_appearance(Some(window), cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_palettes_parse_with_their_names() {
        let set: serde_json::Value = serde_json::from_str(THEMES).unwrap();
        let themes = set["themes"].as_array().unwrap();
        let names: Vec<_> = themes.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, [LIGHT, DARK]);
        let modes: Vec<_> = themes.iter().map(|t| t["mode"].as_str().unwrap()).collect();
        assert_eq!(modes, ["light", "dark"]);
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
