//! Icon assets: the toolkit's default icon set plus the few extra glyphs this app draws.

use gpui_kit::assets::{Assets, icon_assets};
use gpui_kit::{AssetSource, Result, SharedString};
use std::borrow::Cow;

icon_assets!(
    ExtraIcons,
    [
        Gamepad2,
        Keyboard,
        Mouse,
        Library,
        Link,
        Users,
        UserPlus,
        CircleStop,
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
