//! Windows 11 style command bar ("Nowy ▾ | ✂ ⧉ 📋 ✎ 🗑 | Sortuj ▾ | Wyświetl ▾ | ⋯"),
//! an alternative to the icon toolbar (Ustawienia → Układ → Pasek narzędzi).
use crate::a11y::{Accessible, toggled};
use crate::assets::icon;
use crate::theme::{Tokens, tokens};
use crate::workspace::Workspace;
use ek_core::settings::SidePane;
use ek_core::{GroupBy, SortKey, SortSpec, ViewLevel};
use gpui::{
    AnyElement, ClickEvent, Context, Pixels, Point, SharedString, Window, anchored, deferred, div,
    prelude::*, px,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropdownKind {
    New,
    Sort,
    View,
    More,
    /// Right-click menu of a tab in the sidebar.
    Tab(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropAction {
    NewFolder,
    NewTextFile,
    SortBy(SortKey),
    Ascending(bool),
    Group(GroupBy),
    View(ViewLevel),
    ToggleHidden,
    ToggleCheckboxes,
    ToggleDual,
    Pane(SidePane),
    SelectAll,
    InvertSelection,
    Properties,
    Settings,
    /// The search window (Ctrl+Shift+F).
    Search,
    FindDuplicates,
    ComparePanes,
    Undo,
    Redo,
    DiskMap,
    Tidy,
    RestoreTabs,
    /// Exit completely, also the background Win+E helper.
    Quit,
    DuplicateTab(u64),
    TabToWindow(u64),
    CloseTab(u64),
    CloseOtherTabs(u64),
    ReopenTab,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DropItem {
    Item { label: &'static str, icon: Option<&'static str>, checked: bool, action: DropAction },
    Header(&'static str),
    Separator,
}

pub struct Dropdown {
    pub kind: DropdownKind,
    pub anchor: Point<Pixels>,
}

/// What a dropdown shows for the current tab state (pure, tested).
/// What the "Pokaż" part of the view menu shows as checked.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shown {
    pub hidden: bool,
    pub checkboxes: bool,
    pub pane: SidePane,
    /// A closed tab can be reopened (Ctrl+Shift+T).
    pub has_closed: bool,
    /// More than one tab is open.
    pub many_tabs: bool,
    /// Two panes side by side.
    pub dual: bool,
    /// Tabs come back on the next start.
    pub restore_tabs: bool,
}

/// Menu icon for a view level.
pub fn view_icon(l: ViewLevel) -> &'static str {
    match l {
        ViewLevel::Details => "layout-list",
        ViewLevel::List => "list",
        ViewLevel::Tiles | ViewLevel::Content => "rows-3",
        ViewLevel::MediumIcons | ViewLevel::SmallIcons => "grid-2x2",
        _ => "layout-grid",
    }
}

pub fn dropdown_items(kind: DropdownKind, sort: SortSpec, view: ViewLevel, group: GroupBy, shown: Shown) -> Vec<DropItem> {
    use DropItem::*;
    let item = |label, icon, checked, action| Item { label, icon, checked, action };
    match kind {
        DropdownKind::New => vec![
            item("Folder", Some("folder-plus"), false, DropAction::NewFolder),
            item(ek_core::tr("Dokument tekstowy", "Text document"), Some("file-plus"), false, DropAction::NewTextFile),
        ],
        DropdownKind::Sort => {
            let mut v: Vec<DropItem> = [SortKey::Name, SortKey::Modified, SortKey::Kind, SortKey::Size]
                .into_iter()
                .map(|k| item(sort_label(k), None, sort.key == k, DropAction::SortBy(k)))
                .collect();
            v.push(Separator);
            v.push(item(ek_core::tr("Rosnąco", "Ascending"), None, sort.ascending, DropAction::Ascending(true)));
            v.push(item(ek_core::tr("Malejąco", "Descending"), None, !sort.ascending, DropAction::Ascending(false)));
            v.push(Separator);
            v.push(Header(ek_core::tr("Grupuj według", "Group by")));
            v.extend(GroupBy::ALL.into_iter().map(|g| item(g.label(), None, g == group, DropAction::Group(g))));
            v
        }
        DropdownKind::View => {
            let mut v: Vec<DropItem> =
                ViewLevel::MENU.into_iter().map(|l| item(l.label(), Some(view_icon(l)), l == view, DropAction::View(l))).collect();
            v.push(Separator);
            v.push(item(ek_core::tr("Okienko szczegółów", "Details pane"), Some("info"), shown.pane == SidePane::Details, DropAction::Pane(SidePane::Details)));
            v.push(item(ek_core::tr("Okienko podglądu", "Preview pane"), Some("panel-right"), shown.pane == SidePane::Preview, DropAction::Pane(SidePane::Preview)));
            v.push(item(ek_core::tr("Dwa panele", "Two panes"), Some("columns-2"), shown.dual, DropAction::ToggleDual));
            v.push(Separator);
            v.push(Header(ek_core::tr("Pokaż", "Show")));
            v.push(item(ek_core::tr("Pola wyboru elementów", "Item check boxes"), Some("square-check-big"), shown.checkboxes, DropAction::ToggleCheckboxes));
            v.push(item(ek_core::tr("Ukryte elementy", "Hidden items"), Some("eye"), shown.hidden, DropAction::ToggleHidden));
            v
        }
        DropdownKind::Tab(id) => {
            let mut v = vec![
                item(ek_core::tr("Duplikuj kartę", "Duplicate tab"), Some("copy"), false, DropAction::DuplicateTab(id)),
                item(ek_core::tr("Przenieś do nowego okna", "Move to new window"), Some("external-link"), false, DropAction::TabToWindow(id)),
            ];
            if shown.many_tabs {
                v.push(Separator);
                v.push(item(ek_core::tr("Zamknij kartę", "Close tab"), Some("x"), false, DropAction::CloseTab(id)));
                v.push(item(ek_core::tr("Zamknij inne karty", "Close other tabs"), None, false, DropAction::CloseOtherTabs(id)));
            }
            if shown.has_closed {
                v.push(Separator);
                v.push(item(ek_core::tr("Przywróć zamkniętą kartę", "Reopen closed tab"), Some("rotate-ccw"), false, DropAction::ReopenTab));
            }
            v
        }
        DropdownKind::More => vec![
            item(ek_core::tr("Zaznacz wszystko", "Select all"), Some("square-check-big"), false, DropAction::SelectAll),
            item(ek_core::tr("Odwróć zaznaczenie", "Invert selection"), None, false, DropAction::InvertSelection),
            Separator,
            item(ek_core::tr("Szukaj na wszystkich dyskach", "Search all drives"), Some("search"), false, DropAction::Search),
            item(ek_core::tr("Znajdź duplikaty w tym folderze", "Find duplicates in this folder"), Some("files"), false, DropAction::FindDuplicates),
            item(ek_core::tr("Porównaj foldery z dwóch paneli", "Compare the folders in both panes"), Some("git-compare"), false, DropAction::ComparePanes),
            Separator,
            item(ek_core::tr("Cofnij ostatnią operację  (Ctrl+Z)", "Undo last operation  (Ctrl+Z)"), Some("rotate-ccw"), false, DropAction::Undo),
            item(ek_core::tr("Ponów cofniętą operację  (Ctrl+Y)", "Redo undone operation  (Ctrl+Y)"), Some("rotate-cw"), false, DropAction::Redo),
            item(ek_core::tr("Mapa rozmiarów folderu", "Folder size map"), Some("layout-grid"), false, DropAction::DiskMap),
            item(ek_core::tr("Posprzątaj ten folder…", "Tidy up this folder…"), Some("layers"), false, DropAction::Tidy),
            item(ek_core::tr("Przywracaj karty po starcie", "Restore tabs at startup"), None, shown.restore_tabs, DropAction::RestoreTabs),
            Separator,
            item(ek_core::tr("Właściwości", "Properties"), None, false, DropAction::Properties),
            item(ek_core::tr("Ustawienia", "Settings"), Some("settings"), false, DropAction::Settings),
            Separator,
            item(ek_core::tr("Zakończ Sol Explorer", "Quit Sol Explorer"), Some("x"), false, DropAction::Quit),
        ],
    }
}

impl Workspace {
    pub(crate) fn open_dropdown(&mut self, kind: DropdownKind, ev: &ClickEvent, cx: &mut Context<Self>) {
        let was = self.dropdown.as_ref().map(|d| d.kind);
        self.dropdown = (was != Some(kind)).then(|| Dropdown { kind, anchor: ev.position() });
        self.menu = None;
        cx.notify();
    }

    /// Open a menu at a point (right-click menus that reuse the dropdown look).
    pub(crate) fn open_dropdown_at(&mut self, kind: DropdownKind, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        self.dropdown = Some(Dropdown { kind, anchor: at });
        self.menu = None;
        cx.notify();
    }

    pub fn run_drop_action(&mut self, a: DropAction, window: &mut Window, cx: &mut Context<Self>) {
        self.dropdown = None;
        let id = self.active_id();
        match a {
            DropAction::NewFolder => self.new_folder(cx),
            DropAction::NewTextFile => self.new_text_file(cx),
            DropAction::SortBy(k) => {
                self.tabs.active_tab_mut().sort.key = k;
                self.recompute(id, cx);
            }
            DropAction::Ascending(asc) => {
                self.tabs.active_tab_mut().sort.ascending = asc;
                self.recompute(id, cx);
            }
            DropAction::Group(g) => self.set_group(g, cx),
            DropAction::View(v) => self.set_view(v, cx),
            DropAction::ToggleHidden => self.toggle_hidden(cx),
            DropAction::ToggleDual => self.toggle_dual(cx),
            DropAction::ToggleCheckboxes => {
                self.settings.layout.item_checkboxes = !self.settings.layout.item_checkboxes;
                self.save_settings();
            }
            DropAction::Pane(p) => {
                self.settings.layout.side_pane = self.settings.layout.side_pane.toggled(p);
                self.save_settings();
            }
            DropAction::SelectAll => {
                let entries = self.active_view().map(|v| v.visible_entries()).unwrap_or_default();
                self.tabs.active_tab_mut().selection.select_all(&entries);
            }
            DropAction::InvertSelection => {
                let entries = self.active_view().map(|v| v.visible_entries()).unwrap_or_default();
                let sel = &mut self.tabs.active_tab_mut().selection;
                let before: std::collections::HashSet<_> = sel.paths().into_iter().collect();
                sel.clear();
                for e in entries.iter().filter(|e| !before.contains(&e.path)) {
                    sel.toggle(e.path.clone());
                }
            }
            DropAction::Properties => {
                let mut p = self.selected_paths();
                if p.is_empty() {
                    p.push(self.current_dir());
                }
                ek_shell::reveal_properties(&p);
            }
            DropAction::Settings => self.toggle_settings(window, cx),
            DropAction::Search => self.open_search(window, cx),
            DropAction::FindDuplicates => {
                let d = self.current_dir();
                self.find_duplicates_in(d, cx)
            }
            DropAction::ComparePanes => self.compare_panes(cx),
            DropAction::Undo => {
                self.list_focus.focus(window, cx);
                self.undo_or_redo(false, window, cx)
            }
            DropAction::Redo => {
                self.list_focus.focus(window, cx);
                self.undo_or_redo(true, window, cx)
            }
            DropAction::DiskMap => {
                let d = self.current_dir();
                self.open_disk_map(d, cx)
            }
            DropAction::Tidy => self.ask_tidy(cx),
            DropAction::RestoreTabs => self.toggle_restore_tabs(cx),
            DropAction::Quit => {
                if self.may_close(cx) {
                    cx.quit();
                }
            }
            DropAction::DuplicateTab(t) => self.duplicate_tab(t, cx),
            DropAction::TabToWindow(t) => self.tab_to_window(t, cx),
            DropAction::CloseTab(t) => self.close_tab(t, cx),
            DropAction::CloseOtherTabs(t) => self.close_other_tabs(t, cx),
            DropAction::ReopenTab => self.reopen_tab(cx),
        }
        cx.notify();
    }

    pub(crate) fn cmd_button(&self, id: &'static str, ic: &'static str, label: Option<&'static str>, enabled: bool, dropdown: bool, t: &Tokens) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .control(gpui::Role::Button, label.unwrap_or_else(|| crate::a11y::icon_button_name(id)), t)
            .h(px(32.))
            .px(t.spacing)
            .flex()
            .flex_none()
            .items_center()
            .gap(t.sp_half())
            .rounded(t.radius)
            .when(enabled, |d| d.cursor_pointer().hover(|s| s.bg(t.hover)))
            .when(!enabled, |d| d.opacity(0.4))
            .child(icon(ic, px(16.), t.text))
            .when_some(label, |d, l| d.child(l))
            .when(dropdown, |d| d.child(icon("chevron-down", px(12.), t.text_muted)))
    }

    /// The command bar row (below the path bar).
    pub fn render_command_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let has_sel = !self.tabs.active_tab().selection.is_empty();
        let in_folder = !self.current_dir().as_os_str().is_empty();
        let tab = self.tabs.active_tab();
        let view_icon = view_icon(tab.view);
        let sep = || div().w(px(1.)).h(px(20.)).mx(t.sp_half()).bg(t.border);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .px(t.spacing)
            .py(t.sp_half())
            .border_b_1()
            .border_color(t.border)
            .child(
                self.cmd_button("cb-new", "plus", Some(ek_core::tr("Nowy", "New")), in_folder, true, &t)
                    .on_click(cx.listener(|ws, ev, _, cx| ws.open_dropdown(DropdownKind::New, ev, cx))),
            )
            .child(sep())
            .child(self.cmd_button("cb-cut", "scissors", None, has_sel, false, &t).on_click(cx.listener(|ws, _, _, cx| {
                ws.copy(true, cx);
                cx.notify()
            })))
            .child(self.cmd_button("cb-copy", "copy", None, has_sel, false, &t).on_click(cx.listener(|ws, _, _, cx| {
                ws.copy(false, cx);
                cx.notify()
            })))
            .child(self.cmd_button("cb-paste", "clipboard-paste", None, in_folder, false, &t).on_click(cx.listener(|ws, _, _, cx| ws.paste(cx))))
            .child(self.cmd_button("cb-rename", "pencil", None, has_sel, false, &t).on_click(cx.listener(|ws, _, w, cx| ws.begin_rename(w, cx))))
            .child(self.cmd_button("cb-delete", "trash-2", None, has_sel, false, &t).on_click(cx.listener(|ws, _, _, cx| ws.delete(false, cx))))
            .child(sep())
            .child(
                self.cmd_button("cb-sort", "arrow-up-down", Some(ek_core::tr("Sortuj", "Sort")), true, true, &t)
                    .on_click(cx.listener(|ws, ev, _, cx| ws.open_dropdown(DropdownKind::Sort, ev, cx))),
            )
            .child(
                self.cmd_button("cb-view", view_icon, Some(ek_core::tr("Wyświetl", "View")), true, true, &t)
                    .on_click(cx.listener(|ws, ev, _, cx| ws.open_dropdown(DropdownKind::View, ev, cx))),
            )
            .child(sep())
            .child(
                self.cmd_button("cb-more", "ellipsis", None, true, false, &t)
                    .on_click(cx.listener(|ws, ev, _, cx| ws.open_dropdown(DropdownKind::More, ev, cx))),
            )
    }

    pub fn render_dropdown(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.dropdown.as_ref()?;
        let t = tokens(cx).clone();
        let tab = self.tabs.active_tab();
        let shown = Shown {
            hidden: self.settings.show_hidden,
            checkboxes: self.settings.layout.item_checkboxes,
            pane: self.settings.layout.side_pane,
            has_closed: self.tabs.has_closed(),
            many_tabs: self.tabs.tabs.len() > 1,
            dual: self.dual.is_some(),
            restore_tabs: self.settings.restore_tabs,
        };
        let items = dropdown_items(d.kind, tab.sort, tab.view, tab.group, shown);
        let mut col = div()
            .id("cb-dropdown")
            .role(gpui::Role::Menu)
            .min_w(px(220.))
            .p(t.sp_half())
            .rounded(t.radius)
            .bg(t.bg_elevated)
            .border_1()
            .border_color(t.border)
            .shadow_lg()
            .flex()
            .flex_col()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
        for (i, it) in items.into_iter().enumerate() {
            col = match it {
                DropItem::Separator => col.child(div().my(px(3.)).h(px(1.)).bg(t.border)),
                DropItem::Header(h) => col.child(div().px(t.spacing).pt(t.sp_half()).pb(px(2.)).text_size(t.font_size * 0.82).text_color(t.text_muted).child(h)),
                DropItem::Item { label, icon: ic, checked, action } => col.child(
                    div()
                        .id(SharedString::from(format!("cb-item-{i}")))
                        .control(gpui::Role::MenuItem, label, &t)
                        .when(checked, |d| d.aria_toggled(toggled(true)))
                        .h(t.row_height)
                        .px(t.spacing)
                        .flex()
                        .items_center()
                        .gap(t.spacing)
                        .rounded(t.radius / 1.5)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.hover))
                        .child(div().w(px(16.)).flex_none().when_some(ic, |d, n| d.child(icon(n, px(16.), t.text_muted))))
                        .child(div().flex_1().child(label))
                        .child(div().w(px(14.)).flex_none().when(checked, |d| d.child(icon("check", px(14.), t.accent))))
                        .on_click(cx.listener(move |ws, _, w, cx| ws.run_drop_action(action, w, cx))),
                ),
            };
        }
        Some(deferred(anchored().position(d.anchor).snap_to_window_with_margin(px(8.)).child(div().mt(px(6.)).child(col))).with_priority(1).into_any_element())
    }
}

fn sort_label(k: SortKey) -> &'static str {
    match k {
        SortKey::Name => ek_core::tr("Nazwa", "Name"),
        SortKey::Size => ek_core::tr("Rozmiar", "Size"),
        SortKey::Modified => ek_core::tr("Data modyfikacji", "Date modified"),
        SortKey::Kind => ek_core::tr("Typ", "Type"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checked(items: &[DropItem]) -> Vec<DropAction> {
        items
            .iter()
            .filter_map(|i| match i {
                DropItem::Item { checked: true, action, .. } => Some(*action),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn tab_menu_offers_close_only_with_other_tabs_and_reopen_only_when_possible() {
        let actions = |shown: Shown| -> Vec<DropAction> {
            dropdown_items(DropdownKind::Tab(7), SortSpec::default(), ViewLevel::Details, GroupBy::None, shown)
                .into_iter()
                .filter_map(|i| if let DropItem::Item { action, .. } = i { Some(action) } else { None })
                .collect()
        };
        assert_eq!(actions(Shown::default()), vec![DropAction::DuplicateTab(7), DropAction::TabToWindow(7)]);
        let all = actions(Shown { many_tabs: true, has_closed: true, ..Shown::default() });
        assert_eq!(
            all,
            vec![
                DropAction::DuplicateTab(7),
                DropAction::TabToWindow(7),
                DropAction::CloseTab(7),
                DropAction::CloseOtherTabs(7),
                DropAction::ReopenTab
            ]
        );
    }

    #[test]
    fn view_menu_lists_every_level_and_checks_the_current_one() {
        let shown = Shown { hidden: true, checkboxes: false, pane: SidePane::Preview, dual: true, ..Shown::default() };
        let items = dropdown_items(DropdownKind::View, SortSpec::default(), ViewLevel::LargeIcons, GroupBy::None, shown);
        let views: Vec<_> = items
            .iter()
            .filter_map(|i| match i {
                DropItem::Item { action: DropAction::View(v), .. } => Some(*v),
                _ => None,
            })
            .collect();
        assert_eq!(views, ViewLevel::MENU.to_vec(), "Explorer's order, all eight");
        assert_eq!(
            checked(&items),
            vec![DropAction::View(ViewLevel::LargeIcons), DropAction::Pane(SidePane::Preview), DropAction::ToggleDual, DropAction::ToggleHidden]
        );
        let all: Vec<_> = items.iter().filter_map(|i| if let DropItem::Item { action, .. } = i { Some(*action) } else { None }).collect();
        for a in [DropAction::Pane(SidePane::Details), DropAction::Pane(SidePane::Preview), DropAction::ToggleDual, DropAction::ToggleCheckboxes, DropAction::ToggleHidden] {
            assert!(all.contains(&a), "{a:?}");
        }
    }

    #[test]
    fn sort_menu_checks_key_direction_and_group() {
        let sort = SortSpec { key: SortKey::Size, ascending: false, dirs_first: true };
        let items = dropdown_items(DropdownKind::Sort, sort, ViewLevel::Details, GroupBy::Modified, Shown::default());
        assert_eq!(
            checked(&items),
            vec![DropAction::SortBy(SortKey::Size), DropAction::Ascending(false), DropAction::Group(GroupBy::Modified)]
        );
    }

    #[test]
    fn new_menu_offers_folder_and_text_file() {
        let items = dropdown_items(DropdownKind::New, SortSpec::default(), ViewLevel::Details, GroupBy::None, Shown::default());
        let actions: Vec<_> = items
            .iter()
            .filter_map(|i| match i {
                DropItem::Item { action, .. } => Some(*action),
                _ => None,
            })
            .collect();
        assert_eq!(actions, vec![DropAction::NewFolder, DropAction::NewTextFile]);
    }
}
