//! Układ: sidebar, section/toolbar/column order and visibility, status bar.
use super::{SettingsPage, button, checkbox, choice, disabled, heading, note, row, stepper};
use crate::theme::Tokens;
use ek_core::settings::layout::{MAX_SIDEBAR_WIDTH, MIN_SIDEBAR_WIDTH};
use ek_core::settings::{Column, ColumnKind, Settings, Side, SidebarSection, TabsPosition, ToolbarButton, ToolbarStyle};
use gpui::{AnyElement, ClickEvent, Context, SharedString, Window, div, prelude::*};

/// Moves the item whose key is `key` one place up or down. The first `pinned` items never
/// move and nothing moves above them. Returns whether anything changed.
pub fn move_by<T, K: PartialEq>(v: &mut [T], key: K, f: impl Fn(&T) -> K, up: bool, pinned: usize) -> bool {
    let Some(i) = v.iter().position(|x| f(x) == key) else { return false };
    if i < pinned {
        return false;
    }
    let j = if up { i.checked_sub(1) } else { Some(i + 1) };
    match j {
        Some(j) if j >= pinned && j < v.len() => {
            v.swap(i, j);
            true
        }
        _ => false,
    }
}

/// Shows `item` (appended at the end) if hidden, hides it if shown.
pub fn toggle<T: Copy + PartialEq>(v: &mut Vec<T>, item: T) {
    match v.iter().position(|x| *x == item) {
        Some(i) => {
            v.remove(i);
        }
        None => v.push(item),
    }
}

/// Display rows: shown items in their order, then hidden ones in `all` order.
pub fn rows<T: Copy + PartialEq>(shown: &[T], all: &[T]) -> Vec<(T, bool)> {
    let mut out: Vec<(T, bool)> = shown.iter().map(|&x| (x, true)).collect();
    out.extend(all.iter().filter(|x| !shown.contains(x)).map(|&x| (x, false)));
    out
}

/// Shows/hides a column; Name can never be hidden. New columns get their default width.
pub fn toggle_column(cols: &mut Vec<Column>, kind: ColumnKind) {
    if kind == ColumnKind::Name {
        return;
    }
    match cols.iter().position(|c| c.kind == kind) {
        Some(i) => {
            cols.remove(i);
        }
        None => cols.push(Column { kind, width: kind.default_width() }),
    }
}

/// Moves a column; Name stays first.
pub fn move_column(cols: &mut [Column], kind: ColumnKind, up: bool) -> bool {
    let pinned = usize::from(cols.first().is_some_and(|c| c.kind == ColumnKind::Name));
    move_by(cols, kind, |c| c.kind, up, pinned)
}

fn section_label(s: SidebarSection) -> &'static str {
    match s {
        SidebarSection::Tabs => "Karty",
        SidebarSection::Favorites => "Ulubione",
        SidebarSection::Drives => "Dyski",
        SidebarSection::Recent => "Ostatnie",
    }
}

fn column_label(c: ColumnKind) -> &'static str {
    match c {
        ColumnKind::Name => "Nazwa",
        ColumnKind::Size => "Rozmiar",
        ColumnKind::Modified => "Data modyfikacji",
        ColumnKind::Kind => "Typ",
    }
}

/// One reorderable list item: checkbox + label + ↑/↓. `locked` items can't be toggled or moved.
struct Item {
    id: String,
    label: String,
    shown: bool,
    locked: bool,
    first: bool,
    last: bool,
}

type Act = std::rc::Rc<dyn Fn(&mut SettingsPage, &mut Context<SettingsPage>)>;

impl SettingsPage {
    fn item_row(&self, it: Item, toggle: Act, up: Act, down: Act, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let cb = checkbox(format!("{}-toggle", it.id), it.label.clone(), it.shown, t);
        let cb = if it.locked {
            cb.opacity(0.6).cursor_default()
        } else {
            cb.on_click(cx.listener(move |p, _: &ClickEvent, _: &mut Window, cx| toggle(p, cx)))
        };
        let arrow = |suffix: &str, glyph: &'static str, enabled: bool, act: Act, cx: &mut Context<Self>| {
            let b = button(SharedString::from(format!("{}-{suffix}", it.id)), glyph, t).w(t.row_height);
            if enabled {
                b.on_click(cx.listener(move |p, _: &ClickEvent, _: &mut Window, cx| act(p, cx)))
            } else {
                disabled(b)
            }
        };
        let movable = it.shown && !it.locked;
        let up_btn = arrow("up", "↑", movable && !it.first, up, cx);
        let down_btn = arrow("down", "↓", movable && !it.last, down, cx);
        div()
            .flex()
            .items_center()
            .gap(t.sp_half())
            .child(div().w(gpui::px(260.)).child(cb))
            .child(up_btn)
            .child(down_btn)
            .when(it.locked, |d| d.child(note("zawsze pierwsza", t)))
            .into_any_element()
    }

    pub(super) fn render_layout(&mut self, s: &Settings, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let l = &s.layout;
        let mut out: Vec<AnyElement> = Vec::new();

        out.push(heading("Panel boczny", t));
        out.push(
            checkbox("set-sidebar-visible", "Pokaż panel boczny", l.sidebar_visible, t)
                .on_click(cx.listener(|p, _, _, cx| p.edit(cx, |s| s.layout.sidebar_visible = !s.layout.sidebar_visible)))
                .into_any_element(),
        );
        out.push(
            row("Strona", t)
                .child(choice("set-side-left", "Lewa", l.sidebar_side == Side::Left, t).on_click(cx.listener(|p, _, _, cx| p.edit(cx, |s| s.layout.sidebar_side = Side::Left))))
                .child(choice("set-side-right", "Prawa", l.sidebar_side == Side::Right, t).on_click(cx.listener(|p, _, _, cx| p.edit(cx, |s| s.layout.sidebar_side = Side::Right))))
                .into_any_element(),
        );
        let width = |d: f32| {
            Box::new(cx.listener(move |p: &mut SettingsPage, _: &ClickEvent, _: &mut Window, cx: &mut Context<SettingsPage>| {
                p.edit(cx, |s| s.layout.sidebar_width = super::appearance::step(s.layout.sidebar_width, d, MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH))
            })) as super::Click
        };
        out.push(row("Szerokość", t).child(stepper("set-sidebar-width", format!("{:.0} px", l.sidebar_width), t, width(-20.), width(20.))).into_any_element());

        out.push(
            row("Karty", t)
                .child(choice("set-tabs-bottom", "Przypięte na dole", l.tabs_position == TabsPosition::Bottom, t).on_click(cx.listener(|p, _, _, cx| p.edit(cx, |s| s.layout.tabs_position = TabsPosition::Bottom))))
                .child(choice("set-tabs-list", "Jako sekcja", l.tabs_position == TabsPosition::InList, t).on_click(cx.listener(|p, _, _, cx| p.edit(cx, |s| s.layout.tabs_position = TabsPosition::InList))))
                .into_any_element(),
        );
        out.push(note("Sekcje (np. „Ostatnie”) wyłączysz i ułożysz poniżej.", t));

        out.push(
            checkbox("set-folder-tree", "Drzewo folderów pod dyskami", l.folder_tree, t)
                .on_click(cx.listener(|p, _, _, cx| p.edit(cx, |s| s.layout.folder_tree = !s.layout.folder_tree)))
                .into_any_element(),
        );
        out.push(note("Drzewo samo rozwija się do otwartego folderu i zwija, gdy z niego wyjdziesz. Gałęzie rozwinięte strzałką zostają otwarte.", t));

        out.push(heading("Sekcje panelu bocznego", t));
        let secs = rows(&l.sidebar_sections, &SidebarSection::ALL);
        let n_shown = l.sidebar_sections.len();
        for (i, (sec, shown)) in secs.into_iter().enumerate() {
            let it = Item { id: format!("set-sec-{sec:?}"), label: section_label(sec).into(), shown, locked: false, first: i == 0, last: i + 1 == n_shown };
            out.push(self.item_row(
                it,
                std::rc::Rc::new(move |p, cx| p.edit(cx, |s| toggle(&mut s.layout.sidebar_sections, sec))),
                std::rc::Rc::new(move |p, cx| p.edit(cx, |s| { move_by(&mut s.layout.sidebar_sections, sec, |x| *x, true, 0); })),
                std::rc::Rc::new(move |p, cx| p.edit(cx, |s| { move_by(&mut s.layout.sidebar_sections, sec, |x| *x, false, 0); })),
                t,
                cx,
            ));
        }

        out.push(heading("Pasek narzędzi", t));
        out.push(
            row("Styl", t)
                .child(choice("set-tbstyle-icons", "Ikony", l.toolbar_style == ToolbarStyle::Icons, t).on_click(cx.listener(|p, _, _, cx| p.edit(cx, |s| s.layout.toolbar_style = ToolbarStyle::Icons))))
                .child(choice("set-tbstyle-cmd", "Pasek poleceń (jak w Windows)", l.toolbar_style == ToolbarStyle::CommandBar, t).on_click(cx.listener(|p, _, _, cx| p.edit(cx, |s| s.layout.toolbar_style = ToolbarStyle::CommandBar))))
                .into_any_element(),
        );

        out.push(heading("Przyciski paska narzędzi", t));
        let btns = rows(&l.toolbar, &ToolbarButton::ALL);
        let n_shown = l.toolbar.len();
        for (i, (b, shown)) in btns.into_iter().enumerate() {
            let (glyph, label) = crate::pathbar::glyph(b);
            let it = Item { id: format!("set-tb-{b:?}"), label: format!("{glyph}  {label}"), shown, locked: false, first: i == 0, last: i + 1 == n_shown };
            out.push(self.item_row(
                it,
                std::rc::Rc::new(move |p, cx| p.edit(cx, |s| toggle(&mut s.layout.toolbar, b))),
                std::rc::Rc::new(move |p, cx| p.edit(cx, |s| { move_by(&mut s.layout.toolbar, b, |x| *x, true, 0); })),
                std::rc::Rc::new(move |p, cx| p.edit(cx, |s| { move_by(&mut s.layout.toolbar, b, |x| *x, false, 0); })),
                t,
                cx,
            ));
        }
        if !l.toolbar.contains(&ToolbarButton::Settings) {
            out.push(note("Ustawienia otworzysz też przyciskiem na dole panelu bocznego lub skrótem (domyślnie Ctrl+,).", t));
        }

        out.push(heading("Kolumny listy", t));
        let shown_kinds: Vec<ColumnKind> = l.columns.iter().map(|c| c.kind).collect();
        let n_shown = shown_kinds.len();
        for (i, (k, shown)) in rows(&shown_kinds, &ColumnKind::ALL).into_iter().enumerate() {
            let locked = k == ColumnKind::Name;
            let it = Item { id: format!("set-col-{k:?}"), label: column_label(k).into(), shown, locked, first: i <= 1, last: i + 1 == n_shown };
            out.push(self.item_row(
                it,
                std::rc::Rc::new(move |p, cx| p.edit(cx, |s| toggle_column(&mut s.layout.columns, k))),
                std::rc::Rc::new(move |p, cx| p.edit(cx, |s| { move_column(&mut s.layout.columns, k, true); })),
                std::rc::Rc::new(move |p, cx| p.edit(cx, |s| { move_column(&mut s.layout.columns, k, false); })),
                t,
                cx,
            ));
        }

        out.push(heading("Zaznaczanie", t));
        out.push(
            checkbox("set-item-checkboxes", "Pola wyboru przy plikach", l.item_checkboxes, t)
                .on_click(cx.listener(|p, _, _, cx| p.edit(cx, |s| s.layout.item_checkboxes = !s.layout.item_checkboxes)))
                .into_any_element(),
        );
        out.push(note("Kliknięcie pola zaznacza lub odznacza plik bez trzymania Ctrl. Pole w nagłówku zaznacza wszystko. Przeciągnięcie myszą od pustego miejsca zaznacza prostokątem (z Ctrl dokłada lub odejmuje).", t));

        out.push(heading("Pasek stanu", t));
        out.push(
            checkbox("set-status-bar", "Pokaż pasek stanu", l.status_bar, t)
                .on_click(cx.listener(|p, _, _, cx| p.edit(cx, |s| s.layout.status_bar = !s.layout.status_bar)))
                .into_any_element(),
        );
        div().flex().flex_col().gap(t.sp_half()).children(out).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ek_core::settings::{Layout, SidebarSection as S};

    #[test]
    fn move_up_and_down() {
        let mut v = vec![S::Tabs, S::Favorites, S::Drives];
        assert!(move_by(&mut v, S::Drives, |s| *s, true, 0));
        assert_eq!(v, [S::Tabs, S::Drives, S::Favorites]);
        assert!(move_by(&mut v, S::Tabs, |s| *s, false, 0));
        assert_eq!(v, [S::Drives, S::Tabs, S::Favorites]);
        assert!(!move_by(&mut v, S::Drives, |s| *s, true, 0), "already first");
        assert!(!move_by(&mut v, S::Favorites, |s| *s, false, 0), "already last");
        assert!(!move_by(&mut v, S::Recent, |s| *s, true, 0), "not shown");
    }

    #[test]
    fn pinned_items_stay() {
        let mut v = vec![1, 2, 3];
        assert!(!move_by(&mut v, 2, |x| *x, true, 1));
        assert!(!move_by(&mut v, 1, |x| *x, false, 1));
        assert!(move_by(&mut v, 3, |x| *x, true, 1));
        assert_eq!(v, [1, 3, 2]);
    }

    #[test]
    fn toggling_and_rows() {
        let mut v = vec![S::Tabs, S::Drives];
        toggle(&mut v, S::Tabs);
        assert_eq!(v, [S::Drives]);
        toggle(&mut v, S::Recent);
        assert_eq!(v, [S::Drives, S::Recent]);
        assert_eq!(
            rows(&v, &S::ALL),
            [(S::Drives, true), (S::Recent, true), (S::Tabs, false), (S::Favorites, false)]
        );
    }

    #[test]
    fn name_column_is_fixed() {
        let mut cols = Layout::default().columns;
        toggle_column(&mut cols, ColumnKind::Name);
        assert_eq!(cols[0].kind, ColumnKind::Name);
        assert_eq!(cols.len(), 4);
        assert!(!move_column(&mut cols, ColumnKind::Name, false));
        assert!(!move_column(&mut cols, ColumnKind::Size, true));
        assert!(move_column(&mut cols, ColumnKind::Kind, true));
        let kinds: Vec<_> = cols.iter().map(|c| c.kind).collect();
        assert_eq!(kinds, [ColumnKind::Name, ColumnKind::Size, ColumnKind::Kind, ColumnKind::Modified]);
        toggle_column(&mut cols, ColumnKind::Size);
        assert!(!cols.iter().any(|c| c.kind == ColumnKind::Size));
        toggle_column(&mut cols, ColumnKind::Size);
        let last = cols.last().unwrap();
        assert_eq!((last.kind, last.width), (ColumnKind::Size, ColumnKind::Size.default_width()));
    }
}
