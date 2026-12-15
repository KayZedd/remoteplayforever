//! Icon assets: the toolkit's default icon set plus the few extra glyphs this app draws.

use gpui_kit::assets::{Assets, icon_assets};
use gpui_kit::{AssetSource, Result, SharedString};
use std::borrow::Cow;
use std::fmt::Write as _;

icon_assets!(
    ExtraIcons,
    [
        AlarmClock,
        Gamepad2,
        Keyboard,
        Mouse,
        Library,
        Link,
        Users,
        UserPlus,
        CircleStop,
        CircleQuestionMark,
        Monitor,
        Radio,
        Move3d,
        Clipboard,
        Download,
        Trash,
        FolderSearch,
        LayoutGrid,
        List,
        Send
    ]
);

/// Extra icons first, then the default set used by the components.
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == "forever.svg" {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../../assets/forever.svg"
            ))));
        }
        if let Some(index) = SLEEVES.iter().position(|name| *name == path) {
            return Ok(Some(Cow::Owned(sleeve(index).into_bytes())));
        }
        if let Some(data) = ExtraIcons.load(path)? {
            return Ok(Some(data));
        }
        Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut all = ExtraIcons.list(path)?;
        all.extend(Assets.list(path)?);
        Ok(all)
    }
}

// GPUI decodes each of these shared resources once, independent of library size.
// Thin overlapping signal traces give games without Steam artwork a printed sleeve.
const SLEEVES: [&str; 8] = [
    "wave.svg",
    "orbit.svg",
    "echo.svg",
    "fold.svg",
    "pulse.svg",
    "phase.svg",
    "loop.svg",
    "tunnel.svg",
];

pub fn sleeve_path(name: &str) -> &'static str {
    SLEEVES[(crc32fast::hash(name.as_bytes()) >> 4) as usize % SLEEVES.len()]
}

fn sleeve(index: usize) -> String {
    let mut svg = String::from(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="384" height="576" viewBox="0 0 128 192">
        <defs>
          <linearGradient id="silver" x1="0" x2="1" y1="0" y2="0.45">
            <stop stop-color="#48484b"/><stop offset=".27" stop-color="#f8f8f6"/>
            <stop offset=".64" stop-color="#65656a"/><stop offset="1" stop-color="#efefef"/>
          </linearGradient>
          <linearGradient id="black" x2=".35" y2="1">
            <stop stop-color="#38383b"/><stop offset=".76" stop-color="#19191b"/>
          </linearGradient>
        </defs>
        <rect width="128" height="192" fill="url(#black)"/>
        <g fill="none" stroke="url(#silver)" stroke-width="1.05">"##,
    );
    for step in 0..24 {
        let t = step as f32 / 23.;
        let angle = t * std::f32::consts::TAU;
        let (s, c) = angle.sin_cos();
        let (x, y, rx, ry, rotation) = match index {
            0 => (64. + 32. * c, 73. + 16. * s, 18., 38., 32. * s),
            1 => (64., 73., 54., 13. + 11. * c, 180. * t),
            2 => (64., 55. + 36. * t, 48. - 32. * t, 49. - 36. * t, -35.),
            3 => (43. + 42. * t, 73. + 10. * s, 37., 46., 150. * t),
            4 => (64. + 11. * s, 73., 22. + 12. * c, 53., 135. * t),
            5 => (64. + 26. * c, 73. + 26. * s, 27., 27., 0.),
            6 => (64. + 12. * s, 73. + 24. * c, 44., 22., 115. * t),
            _ => (
                64. + 13. * s,
                73. + 14. * c,
                7. + 43. * t,
                8. + 45. * t,
                -30.,
            ),
        };
        write!(svg,r#"<ellipse rx="{rx:.2}" ry="{ry:.2}" transform="translate({x:.2} {y:.2}) rotate({rotation:.2})"/>"#).unwrap();
    }
    svg.push_str("</g></svg>");
    svg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_help_includes_the_combined_question_and_ring_icon() {
        let path = gpui_kit::assets::IconName::CircleQuestionMark.path();
        assert!(AppAssets.load(&path).unwrap().is_some());
    }

    #[test]
    fn fallback_art_is_bounded_and_embedded() {
        for name in SLEEVES {
            let bytes = AppAssets.load(name).unwrap().unwrap();
            let svg = std::str::from_utf8(&bytes).unwrap();
            assert!(svg.len() < 5000 && svg.ends_with("</svg>"));
            assert_eq!(svg.matches("<ellipse ").count(), 24);
        }
        assert_eq!(sleeve_path("RetroArch"), "wave.svg");
    }
}
