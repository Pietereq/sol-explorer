//! How a folder is shown: the zoom ladder (Ctrl+scroll, like Explorer) and grouping.
use serde::{Deserialize, Serialize};

/// Zoom ladder, smallest to largest. Ctrl+scroll up moves right, down moves left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewLevel {
    /// Details table with columns.
    #[default]
    Details,
    /// Compact multi-column list of names.
    List,
    /// Icon + name + type/size beside it.
    Tiles,
    /// Grid of icons: thumbnails for images/videos from here up.
    MediumIcons,
    LargeIcons,
    ExtraLargeIcons,
    /// Rows of 16 px icons flowing left to right (Explorer's "Małe ikony").
    SmallIcons,
    /// One full-width row per item: icon, name and type, date and size on the right.
    Content,
}

/// Grouping a folder opens with when nothing is remembered for it. Downloads
/// group by date like in Windows, unless the user chose another default.
pub fn default_group_for(dir: &std::path::Path, downloads: Option<&std::path::Path>, default: GroupBy) -> GroupBy {
    if default == GroupBy::None && downloads == Some(dir) {
        return GroupBy::Modified;
    }
    default
}

impl ViewLevel {
    /// Every view, in the order of Explorer's "Wyświetl" menu.
    pub const MENU: [ViewLevel; 8] = [
        ViewLevel::ExtraLargeIcons,
        ViewLevel::LargeIcons,
        ViewLevel::MediumIcons,
        ViewLevel::SmallIcons,
        ViewLevel::List,
        ViewLevel::Details,
        ViewLevel::Tiles,
        ViewLevel::Content,
    ];

    /// One edge-to-edge row per item (no columns to wrap into).
    pub fn full_width(self) -> bool {
        self == ViewLevel::Content
    }

    /// The Ctrl+scroll ladder, smallest to largest.
    pub const ALL: [ViewLevel; 7] = [
        ViewLevel::Details,
        ViewLevel::List,
        ViewLevel::SmallIcons,
        ViewLevel::Tiles,
        ViewLevel::MediumIcons,
        ViewLevel::LargeIcons,
        ViewLevel::ExtraLargeIcons,
    ];

    /// One step bigger (Ctrl+scroll up / Ctrl+=); stays at the end.
    pub fn zoom_in(self) -> Self {
        let i = Self::ALL.iter().position(|&v| v == self).unwrap_or(0);
        Self::ALL[(i + 1).min(Self::ALL.len() - 1)]
    }

    /// One step smaller (Ctrl+scroll down / Ctrl+-); stays at the start.
    pub fn zoom_out(self) -> Self {
        let i = Self::ALL.iter().position(|&v| v == self).unwrap_or(0);
        Self::ALL[i.saturating_sub(1)]
    }

    /// Icon edge in logical pixels for grid levels; `None` for row-based levels.
    pub fn grid_icon_px(self) -> Option<f32> {
        match self {
            ViewLevel::MediumIcons => Some(64.0),
            ViewLevel::LargeIcons => Some(112.0),
            ViewLevel::ExtraLargeIcons => Some(184.0),
            _ => None,
        }
    }

    /// Whether this level shows thumbnails (photos, videos) instead of type icons.
    pub fn thumbnails(self) -> bool {
        self.grid_icon_px().is_some()
    }

    /// Cell size (width, height) in logical pixels of a wrapped level for rows `row_h` tall;
    /// `None` for Details (a table, not a wrapped grid).
    pub fn cell_size(self, row_h: f32) -> Option<(f32, f32)> {
        match self {
            ViewLevel::Details => None,
            ViewLevel::List => Some((240.0, row_h)),
            ViewLevel::SmallIcons => Some((200.0, row_h)),
            // width is the whole list; see `full_width`
            ViewLevel::Content => Some((0.0, 56.0_f32.max(row_h * 2.4))),
            ViewLevel::Tiles => Some((272.0, 64.0_f32.max(row_h * 2.0))),
            // icon + room for two lines of name under it
            _ => self.grid_icon_px().map(|i| (i + 44.0, i + 56.0)),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ViewLevel::Details => crate::tr("Szczegóły", "Details"),
            ViewLevel::List => crate::tr("Lista", "List"),
            ViewLevel::Tiles => crate::tr("Kafelki", "Tiles"),
            ViewLevel::MediumIcons => crate::tr("Średnie ikony", "Medium icons"),
            ViewLevel::LargeIcons => crate::tr("Duże ikony", "Large icons"),
            ViewLevel::ExtraLargeIcons => crate::tr("Bardzo duże ikony", "Extra large icons"),
            ViewLevel::SmallIcons => crate::tr("Małe ikony", "Small icons"),
            ViewLevel::Content => crate::tr("Zawartość", "Content"),
        }
    }
}

/// Grouping of a folder's entries (Explorer's "Grupuj według").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupBy {
    #[default]
    None,
    /// Dzisiaj / Wczoraj / Wcześniej w tym tygodniu / … by modification date.
    Modified,
    /// Folders, then by file type.
    Kind,
}

impl GroupBy {
    pub const ALL: [GroupBy; 3] = [GroupBy::None, GroupBy::Modified, GroupBy::Kind];
    pub fn label(self) -> &'static str {
        match self {
            GroupBy::None => crate::tr("Brak", "None"),
            GroupBy::Modified => crate::tr("Data modyfikacji", "Date modified"),
            GroupBy::Kind => crate::tr("Typ", "Type"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_walks_the_ladder_and_clamps() {
        assert_eq!(ViewLevel::Details.zoom_in(), ViewLevel::List);
        assert_eq!(ViewLevel::LargeIcons.zoom_in(), ViewLevel::ExtraLargeIcons);
        assert_eq!(ViewLevel::ExtraLargeIcons.zoom_in(), ViewLevel::ExtraLargeIcons);
        assert_eq!(ViewLevel::Details.zoom_out(), ViewLevel::Details);
        assert_eq!(ViewLevel::MediumIcons.zoom_out(), ViewLevel::Tiles);
    }

    #[test]
    fn grid_sizes_grow_and_thumbnails_start_at_medium() {
        assert_eq!(ViewLevel::Details.grid_icon_px(), None);
        assert_eq!(ViewLevel::Tiles.grid_icon_px(), None);
        let m = ViewLevel::MediumIcons.grid_icon_px().unwrap();
        let l = ViewLevel::LargeIcons.grid_icon_px().unwrap();
        let x = ViewLevel::ExtraLargeIcons.grid_icon_px().unwrap();
        assert!(m < l && l < x);
        assert!(!ViewLevel::Tiles.thumbnails());
        assert!(ViewLevel::MediumIcons.thumbnails());
    }

    #[test]
    fn cells_grow_along_the_ladder() {
        assert_eq!(ViewLevel::Details.cell_size(24.0), None);
        assert_eq!(ViewLevel::List.cell_size(24.0).unwrap().1, 24.0, "list cells are one row tall");
        let grids: Vec<ViewLevel> = ViewLevel::ALL.into_iter().filter(|v| v.grid_icon_px().is_some()).collect();
        let sizes: Vec<(f32, f32)> = grids.iter().map(|v| v.cell_size(24.0).unwrap()).collect();
        assert!(sizes.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1));
        for v in &grids {
            let (w, h) = v.cell_size(24.0).unwrap();
            let icon = v.grid_icon_px().unwrap();
            assert!(w > icon && h > icon + 30.0, "{v:?} leaves room for the name");
        }
        assert!(ViewLevel::Tiles.cell_size(24.0).unwrap().1 >= 64.0, "48 px icon + padding");
    }

    #[test]
    fn small_icons_sit_between_list_and_tiles_on_the_ladder() {
        assert_eq!(ViewLevel::List.zoom_in(), ViewLevel::SmallIcons);
        assert_eq!(ViewLevel::SmallIcons.zoom_in(), ViewLevel::Tiles);
        assert_eq!(ViewLevel::SmallIcons.cell_size(24.0).unwrap().1, 24.0, "one row tall like the list");
        assert!(!ViewLevel::SmallIcons.thumbnails());
    }

    #[test]
    fn content_view_is_one_full_width_column_outside_the_ladder() {
        assert!(ViewLevel::Content.full_width());
        assert!(!ViewLevel::Tiles.full_width());
        assert!(!ViewLevel::ALL.contains(&ViewLevel::Content), "Ctrl+scroll skips it, like Explorer's icon sizes");
        assert_eq!(ViewLevel::Content.zoom_in(), ViewLevel::List);
        assert!(ViewLevel::Content.cell_size(24.0).unwrap().1 >= 56.0);
    }

    #[test]
    fn menu_lists_every_view_in_explorer_order() {
        let labels: Vec<&str> = ViewLevel::MENU.iter().map(|v| v.label()).collect();
        assert_eq!(
            labels,
            ["Bardzo duże ikony", "Duże ikony", "Średnie ikony", "Małe ikony", "Lista", "Szczegóły", "Kafelki", "Zawartość"]
        );
    }

    #[test]
    fn new_views_round_trip_through_settings() {
        #[derive(Serialize, Deserialize)]
        struct W {
            v: ViewLevel,
        }
        for v in ViewLevel::MENU {
            let s = toml::to_string(&W { v }).unwrap();
            assert_eq!(toml::from_str::<W>(&s).unwrap().v, v);
        }
        assert!(toml::to_string(&W { v: ViewLevel::SmallIcons }).unwrap().contains("small_icons"));
    }

    #[test]
    fn downloads_group_by_date_unless_remembered() {
        let dl = std::path::Path::new("/home/u/Downloads");
        assert_eq!(default_group_for(dl, Some(dl), GroupBy::None), GroupBy::Modified);
        assert_eq!(default_group_for(std::path::Path::new("/home/u/Docs"), Some(dl), GroupBy::None), GroupBy::None);
        assert_eq!(default_group_for(dl, None, GroupBy::Kind), GroupBy::Kind);
        assert_eq!(default_group_for(dl, Some(dl), GroupBy::Kind), GroupBy::Kind, "an explicit default wins");
    }
}
