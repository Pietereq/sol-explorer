//! Embedded assets: Lucide line icons (ISC, see assets/icons/LICENSE-lucide.txt).
use gpui::{AssetSource, Hsla, Pixels, Result, SharedString, Svg, prelude::*, svg};
use std::borrow::Cow;

macro_rules! icons {
    ($($n:literal,)*) => {
        &[$(($n, include_bytes!(concat!("../assets/icons/", $n, ".svg")) as &[u8]),)*]
    };
}

static ICONS: &[(&str, &[u8])] = icons!(
    "arrow-up-down",
    "external-link",
    "rotate-ccw",
    "tag",
    "columns-2",
    "lock",
    "pause",
    "play",
    "refresh-cw",
    "text-cursor-input",
    "files",
    "git-compare",
    "archive",
    "folder-tree",
    "panel-right",
    "info",
    "layout-list",
    "layout-grid",
    "ellipsis",
    "file-plus",
    "list",
    "rows-3",
    "grid-2x2",
    "square-check-big",
    "app-window",
    "arrow-left",
    "arrow-right",
    "arrow-up",
    "check",
    "chevron-down",
    "chevron-right",
    "clipboard-paste",
    "clock",
    "copy",
    "copy-check",
    "download",
    "droplet",
    "eye",
    "eye-off",
    "file",
    "file-text",
    "folder",
    "folder-open",
    "folder-plus",
    "hard-drive",
    "hard-drive-download",
    "house",
    "image",
    "layers",
    "minus",
    "monitor",
    "moon",
    "music",
    "network",
    "palette",
    "panel-left",
    "pencil",
    "pipette",
    "plus",
    "rotate-cw",
    "scissors",
    "search",
    "settings",
    "sliders-horizontal",
    "square",
    "star",
    "sun",
    "sun-moon",
    "trash",
    "trash-2",
    "usb",
    "video",
    "x",
);

/// App icon (PNG) for in-app use: title bar, about.
static APP_ICON: &[u8] = include_bytes!("../assets/app/eksplorator-512.png");

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == "app/eksplorator.png" {
            return Ok(Some(Cow::Borrowed(APP_ICON)));
        }
        let name = path.strip_prefix("icons/").and_then(|p| p.strip_suffix(".svg"));
        Ok(name.and_then(|n| ICONS.iter().find(|(k, _)| *k == n)).map(|(_, b)| Cow::Borrowed(*b)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .map(|(k, _)| SharedString::from(format!("icons/{k}.svg")))
            .filter(|p| p.starts_with(path))
            .collect())
    }
}

/// A line icon tinted with `color`.
pub fn icon(name: &'static str, size: Pixels, color: Hsla) -> Svg {
    svg().path(format!("icons/{name}.svg")).size(size).flex_none().text_color(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_used_in_code_exists() {
        let src = [
            include_str!("pathbar.rs"),
            include_str!("sidebar.rs"),
            include_str!("titlebar.rs"),
            include_str!("jobs_panel.rs"),
            include_str!("tags.rs"),
            include_str!("commandbar.rs"),
            include_str!("settings_view/look.rs"),
            include_str!("settings_view/appearance.rs"),
            include_str!("views.rs"),
            include_str!("pane.rs"),
        ]
        .join("\n");
        // icon("name", ...) call sites
        for part in src.split("icon(\"").skip(1) {
            let name = &part[..part.find('"').unwrap()];
            assert!(Assets.load(&format!("icons/{name}.svg")).unwrap().is_some(), "missing icon {name}");
        }
    }

    #[test]
    fn app_icon_is_embedded() {
        let png = Assets.load("app/eksplorator.png").unwrap().unwrap();
        assert_eq!(&png[1..4], b"PNG");
    }

    #[test]
    fn unknown_asset_is_none() {
        assert!(Assets.load("icons/nope.svg").unwrap().is_none());
        assert!(Assets.load("other/x").unwrap().is_none());
    }
}
