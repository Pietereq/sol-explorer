//! Window layout: sidebar, toolbar, columns, density.

use serde::{Deserialize, Deserializer, Serialize};

use super::theme::clamp_or;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    #[default]
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarSection {
    Tabs,
    Favorites,
    Drives,
    Recent,
}

impl SidebarSection {
    pub const ALL: [SidebarSection; 4] = [
        SidebarSection::Tabs,
        SidebarSection::Favorites,
        SidebarSection::Drives,
        SidebarSection::Recent,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolbarButton {
    Back,
    Forward,
    Up,
    Refresh,
    NewFolder,
    Cut,
    Copy,
    Paste,
    Rename,
    Delete,
    ToggleHidden,
    Settings,
}

impl ToolbarButton {
    pub const ALL: [ToolbarButton; 12] = [
        ToolbarButton::Back,
        ToolbarButton::Forward,
        ToolbarButton::Up,
        ToolbarButton::Refresh,
        ToolbarButton::NewFolder,
        ToolbarButton::Cut,
        ToolbarButton::Copy,
        ToolbarButton::Paste,
        ToolbarButton::Rename,
        ToolbarButton::Delete,
        ToolbarButton::ToggleHidden,
        ToolbarButton::Settings,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnKind {
    Name,
    Size,
    Modified,
    Kind,
}

impl ColumnKind {
    pub const ALL: [ColumnKind; 4] = [
        ColumnKind::Name,
        ColumnKind::Size,
        ColumnKind::Modified,
        ColumnKind::Kind,
    ];

    pub fn default_width(self) -> f32 {
        match self {
            ColumnKind::Name => 340.0,
            ColumnKind::Size => 100.0,
            ColumnKind::Modified => 150.0,
            ColumnKind::Kind => 130.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Column {
    pub kind: ColumnKind,
    pub width: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    Compact,
    #[default]
    Normal,
    Comfortable,
}

impl Density {
    /// Row height for this density given the theme's base `row_height`.
    pub fn row_height(self, base: f32) -> f32 {
        match self {
            Density::Compact => (base * 0.8).round(),
            Density::Normal => base,
            Density::Comfortable => (base * 1.25).round(),
        }
    }
}

pub const MIN_SIDEBAR_WIDTH: f32 = 120.0;
pub const MAX_SIDEBAR_WIDTH: f32 = 640.0;
pub const MIN_COLUMN_WIDTH: f32 = 40.0;

/// Explorer's details / preview pane on the right of the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidePane {
    #[default]
    None,
    Details,
    Preview,
}

impl SidePane {
    /// Menu behaviour: choosing the pane that is open closes it.
    pub fn toggled(self, pick: SidePane) -> SidePane {
        if self == pick { SidePane::None } else { pick }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolbarStyle {
    #[default]
    Icons,
    CommandBar,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabsPosition {
    InList,
    #[default]
    Bottom,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    /// Icon-only toolbar (Arke-like) or Windows 11 style command bar with labels.
    pub toolbar_style: ToolbarStyle,
    /// Tabs as a sidebar section, or pinned at the bottom of the sidebar.
    pub tabs_position: TabsPosition,
    /// View and grouping new tabs start with.
    pub default_view: crate::viewmode::ViewLevel,
    pub default_group: crate::viewmode::GroupBy,
    /// Smooth animations (menus, panels, hover); off = instant.
    pub animations: bool,
    /// Check boxes on items for selecting with the mouse alone.
    pub item_checkboxes: bool,
    /// Folder tree under each drive in the sidebar, following the current folder.
    pub folder_tree: bool,
    /// Pane on the right of the list (Explorer's details / preview pane).
    pub side_pane: SidePane,
    pub sidebar_visible: bool,
    pub sidebar_side: Side,
    pub sidebar_width: f32,
    /// Shown sections in display order; hidden ones are omitted.
    #[serde(deserialize_with = "lenient_vec")]
    pub sidebar_sections: Vec<SidebarSection>,
    /// Shown toolbar buttons in display order.
    #[serde(deserialize_with = "lenient_vec")]
    pub toolbar: Vec<ToolbarButton>,
    /// Shown details-view columns in display order.
    #[serde(deserialize_with = "lenient_vec")]
    pub columns: Vec<Column>,
    pub density: Density,
    pub status_bar: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            toolbar_style: ToolbarStyle::Icons,
            tabs_position: TabsPosition::Bottom,
            default_view: Default::default(),
            default_group: Default::default(),
            animations: true,
            item_checkboxes: false,
            folder_tree: true,
            side_pane: SidePane::None,
            sidebar_visible: true,
            sidebar_side: Side::Left,
            sidebar_width: 240.0,
            sidebar_sections: SidebarSection::ALL.to_vec(),
            toolbar: vec![
                ToolbarButton::Back,
                ToolbarButton::Forward,
                ToolbarButton::Up,
                ToolbarButton::Refresh,
                ToolbarButton::NewFolder,
                ToolbarButton::Cut,
                ToolbarButton::Copy,
                ToolbarButton::Paste,
                ToolbarButton::Rename,
                ToolbarButton::Delete,
            ],
            columns: ColumnKind::ALL
                .iter()
                .map(|&kind| Column {
                    kind,
                    width: kind.default_width(),
                })
                .collect(),
            density: Density::Normal,
            status_bar: true,
        }
    }
}

impl Layout {
    /// Removes duplicates, clamps widths, and guarantees the Name column exists and is first.
    pub fn sanitize(&mut self) {
        self.sidebar_width = clamp_or(
            self.sidebar_width,
            MIN_SIDEBAR_WIDTH,
            MAX_SIDEBAR_WIDTH,
            240.0,
        );
        dedup_by_key(&mut self.sidebar_sections, |s| *s);
        dedup_by_key(&mut self.toolbar, |b| *b);
        dedup_by_key(&mut self.columns, |c| c.kind);
        for c in &mut self.columns {
            c.width = clamp_or(c.width, MIN_COLUMN_WIDTH, 4000.0, c.kind.default_width());
        }
        match self.columns.iter().position(|c| c.kind == ColumnKind::Name) {
            Some(0) => {}
            Some(i) => {
                let name = self.columns.remove(i);
                self.columns.insert(0, name);
            }
            None => self.columns.insert(
                0,
                Column {
                    kind: ColumnKind::Name,
                    width: ColumnKind::Name.default_width(),
                },
            ),
        }
    }
}

fn dedup_by_key<T, K: PartialEq>(v: &mut Vec<T>, key: impl Fn(&T) -> K) {
    let mut seen: Vec<K> = Vec::with_capacity(v.len());
    v.retain(|item| {
        let k = key(item);
        if seen.contains(&k) {
            false
        } else {
            seen.push(k);
            true
        }
    });
}

/// Deserializes a list, skipping items that don't parse (e.g. a section name from a newer
/// version), so one unknown value doesn't throw away the whole settings file.
pub(crate) fn lenient_vec<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let raw = Vec::<toml::Value>::deserialize(d)?;
    Ok(raw.into_iter().filter_map(|v| v.try_into().ok()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_pane_defaults_off_and_round_trips() {
        assert_eq!(Layout::default().side_pane, SidePane::None);
        let l: Layout = toml::from_str("side_pane = \"preview\"").unwrap();
        assert_eq!(l.side_pane, SidePane::Preview);
        assert_eq!(SidePane::Details.toggled(SidePane::Details), SidePane::None, "picking the open pane closes it");
        assert_eq!(SidePane::Details.toggled(SidePane::Preview), SidePane::Preview);
        assert_eq!(SidePane::None.toggled(SidePane::Details), SidePane::Details);
    }

    #[test]
    fn folder_tree_on_by_default_also_for_old_files() {
        assert!(Layout::default().folder_tree);
        let l: Layout = toml::from_str("item_checkboxes = true").unwrap();
        assert!(l.folder_tree);
        let l: Layout = toml::from_str("folder_tree = false").unwrap();
        assert!(!l.folder_tree);
    }

    #[test]
    fn item_checkboxes_default_off_and_round_trip() {
        assert!(!Layout::default().item_checkboxes);
        let l: Layout = toml::from_str("item_checkboxes = true").unwrap();
        assert!(l.item_checkboxes);
        let back: Layout = toml::from_str(&toml::to_string(&l).unwrap()).unwrap();
        assert!(back.item_checkboxes);
    }

    #[test]
    fn layout_defaults() {
        let l = Layout::default();
        assert!(l.sidebar_visible && l.status_bar);
        assert_eq!(l.sidebar_side, Side::Left);
        assert_eq!(
            l.sidebar_sections,
            [
                SidebarSection::Tabs,
                SidebarSection::Favorites,
                SidebarSection::Drives,
                SidebarSection::Recent
            ]
        );
        assert_eq!(l.columns[0].kind, ColumnKind::Name);
        assert_eq!(l.columns.len(), 4);
        // The sidebar has its own settings button; the toolbar no longer repeats it.
        assert!(!l.toolbar.contains(&ToolbarButton::Settings));
        assert_eq!(l.toolbar.first(), Some(&ToolbarButton::Back));
        assert_eq!(l.toolbar.last(), Some(&ToolbarButton::Delete));
    }

    #[test]
    fn unknown_enum_values_are_skipped() {
        let l: Layout = toml::from_str(
            "sidebar_sections = [\"drives\", \"weather\", \"favorites\"]\n\
             toolbar = [\"back\", \"teleport\"]\n\
             columns = [{ kind = \"size\", width = 90.0 }, { kind = \"owner\", width = 50.0 }]\n",
        )
        .unwrap();
        assert_eq!(
            l.sidebar_sections,
            [SidebarSection::Drives, SidebarSection::Favorites]
        );
        assert_eq!(l.toolbar, [ToolbarButton::Back]);
        assert_eq!(
            l.columns,
            [Column {
                kind: ColumnKind::Size,
                width: 90.0
            }]
        );
    }

    #[test]
    fn sanitize_dedups_and_clamps() {
        let mut l = Layout {
            sidebar_width: 5.0,
            sidebar_sections: vec![SidebarSection::Drives, SidebarSection::Drives],
            toolbar: vec![ToolbarButton::Up, ToolbarButton::Up],
            columns: vec![
                Column {
                    kind: ColumnKind::Size,
                    width: 1.0,
                },
                Column {
                    kind: ColumnKind::Size,
                    width: 80.0,
                },
            ],
            ..Layout::default()
        };
        l.sanitize();
        assert!(l.sidebar_width >= 120.0);
        assert_eq!(l.sidebar_sections, [SidebarSection::Drives]);
        assert_eq!(l.toolbar, [ToolbarButton::Up]);
        // Name column is mandatory and goes first.
        assert_eq!(l.columns[0].kind, ColumnKind::Name);
        assert_eq!(l.columns.len(), 2);
        assert!(l.columns[1].width >= 40.0);
    }
}
