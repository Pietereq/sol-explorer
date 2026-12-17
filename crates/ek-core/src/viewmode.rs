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
}

impl ViewLevel {
    pub const ALL: [ViewLevel; 6] = [
        ViewLevel::Details,
        ViewLevel::List,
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
            ViewLevel::Tiles => Some((272.0, 64.0_f32.max(row_h * 2.0))),
            // icon + room for two lines of name under it
            _ => self.grid_icon_px().map(|i| (i + 44.0, i + 56.0)),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ViewLevel::Details => "Szczegóły",
            ViewLevel::List => "Lista",
            ViewLevel::Tiles => "Kafelki",
            ViewLevel::MediumIcons => "Średnie ikony",
            ViewLevel::LargeIcons => "Duże ikony",
            ViewLevel::ExtraLargeIcons => "Bardzo duże ikony",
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
            GroupBy::None => "Brak",
            GroupBy::Modified => "Data modyfikacji",
            GroupBy::Kind => "Typ",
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
        let sizes: Vec<(f32, f32)> = ViewLevel::ALL[3..].iter().map(|v| v.cell_size(24.0).unwrap()).collect();
        assert!(sizes.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1));
        for v in &ViewLevel::ALL[3..] {
            let (w, h) = v.cell_size(24.0).unwrap();
            let icon = v.grid_icon_px().unwrap();
            assert!(w > icon && h > icon + 30.0, "{v:?} leaves room for the name");
        }
        assert!(ViewLevel::Tiles.cell_size(24.0).unwrap().1 >= 64.0, "48 px icon + padding");
    }
}
