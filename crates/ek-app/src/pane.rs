//! Explorer's details pane and preview pane, on the right of the file list.

use crate::icons;
use crate::theme::Tokens;
use crate::workspace::Workspace;
use ek_core::settings::SidePane;
use ek_core::{Entry, format_size, kind_label, preview, size_state_text};
use gpui::{AnyElement, Context, FontWeight, SharedString, Window, div, prelude::*, px};
use std::path::Path;
use std::sync::Arc;

pub const PANE_W: f32 = 300.0;

/// Text preview of one file: `None` while loading, `Some(None)` for binary.
#[derive(Default)]
pub struct PaneState {
    text: Option<(Arc<Path>, Option<Option<String>>)>,
}

impl Workspace {
    fn pane_entries(&self) -> Vec<Entry> {
        let Some(v) = self.active_view() else { return vec![] };
        self.tabs
            .active_tab()
            .selection
            .paths()
            .iter()
            .filter_map(|p| v.position_of(p).and_then(|i| v.entry(i).cloned()))
            .collect()
    }

    /// Start reading the text preview of `path` unless it is loaded or loading.
    fn ensure_text(&mut self, path: &Arc<Path>, cx: &mut Context<Self>) -> Option<Option<String>> {
        if let Some((p, state)) = &self.pane.text {
            if p == path {
                return state.clone();
            }
        }
        self.pane.text = Some((path.clone(), None));
        let p = path.clone();
        cx.spawn(async move |this, cx| {
            let read = p.clone();
            let text = cx
                .background_spawn(async move {
                    use std::io::Read;
                    let mut buf = Vec::with_capacity(preview::MAX_BYTES);
                    std::fs::File::open(&*read).ok()?.take(preview::MAX_BYTES as u64).read_to_end(&mut buf).ok()?;
                    preview::text_preview(&buf)
                })
                .await;
            let _ = this.update(cx, |ws, cx| {
                if ws.pane.text.as_ref().is_some_and(|(q, _)| *q == p) {
                    ws.pane.text = Some((p, Some(text)));
                    cx.notify();
                }
            });
        })
        .detach();
        None
    }

    pub(crate) fn render_side_pane(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let mode = self.settings.layout.side_pane;
        if mode == SidePane::None {
            return None;
        }
        let entries = self.pane_entries();
        let scale = window.scale_factor();
        let body: AnyElement = match (mode, entries.as_slice()) {
            (SidePane::Preview, [e]) => self.preview_of(e, scale, t, cx),
            (SidePane::Preview, _) => hint("Zaznacz plik, aby wyświetlić podgląd.", t),
            (_, [e]) => self.details_of(e, scale, t, cx),
            (_, []) => {
                let n = self.active_view().map_or(0, |v| v.visible.len());
                let dir = self.current_dir();
                let name = crate::platform::display_name(&dir);
                div()
                    .flex()
                    .flex_col()
                    .gap(t.sp_half())
                    .child(div().text_size(t.font_size * 1.15).font_weight(FontWeight::MEDIUM).child(name))
                    .child(muted(format!("Elementy: {n}"), t))
                    .into_any_element()
            }
            (_, many) => {
                let files: u64 = many.iter().filter(|e| !e.is_dir()).map(|e| e.size).sum();
                div()
                    .flex()
                    .flex_col()
                    .gap(t.sp_half())
                    .child(div().text_size(t.font_size * 1.15).font_weight(FontWeight::MEDIUM).child(format!("Zaznaczono elementów: {}", many.len())))
                    .child(muted(format!("Rozmiar plików: {}", format_size(files)), t))
                    .into_any_element()
            }
        };
        Some(
            div()
                .id("side-pane")
                .w(px(PANE_W))
                .flex_none()
                .h_full()
                .min_h_0()
                .overflow_y_scroll()
                .border_l_1()
                .border_color(t.border)
                .p(t.spacing * 1.5)
                .child(body)
                .into_any_element(),
        )
    }

    fn big_picture(&self, e: &Entry, box_px: f32, scale: f32, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let pic = match icons::thumbnail(e, box_px, scale, cx) {
            Some(th) => icons::thumbnail_element(&th, box_px, scale, t),
            None => icons::icon(e, px(box_px * 0.55), t, cx),
        };
        div().w_full().h(px(box_px)).flex().items_center().justify_center().child(pic).into_any_element()
    }

    fn details_of(&self, e: &Entry, scale: f32, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let size = if e.is_dir() { size_state_text(self.sizes.state(&e.path)) } else { format_size(e.size) };
        let modified = crate::file_list::modified_text(e);
        let location = e.path.parent().map(|p| p.display().to_string()).unwrap_or_default();
        let row = |k: &'static str, v: String| {
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(muted(k.to_string(), t))
                .child(div().text_size(t.font_size * 0.95).child(SharedString::from(v)))
        };
        div()
            .flex()
            .flex_col()
            .gap(t.spacing)
            .child(self.big_picture(e, 180.0, scale, t, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_size(t.font_size * 1.1).font_weight(FontWeight::MEDIUM).child(e.name.to_string()))
                    .child(muted(kind_label(e).to_string(), t)),
            )
            .child(div().h(px(1.)).bg(t.border))
            .when(!size.is_empty(), |d| d.child(row("Rozmiar", size)))
            .when(!modified.is_empty(), |d| d.child(row("Data modyfikacji", modified)))
            .when(e.readonly, |d| d.child(row("Atrybuty", "Tylko do odczytu".into())))
            .child(row("Lokalizacja", location))
            .into_any_element()
    }

    fn preview_of(&mut self, e: &Entry, scale: f32, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        if !e.is_dir() && ek_shell::has_thumbnail(&e.ext) {
            return div()
                .flex()
                .flex_col()
                .gap(t.spacing)
                .child(self.big_picture(e, PANE_W - 40.0, scale, t, cx))
                .child(muted(e.name.to_string(), t))
                .into_any_element();
        }
        if !e.is_dir() && preview::is_text_ext(&e.ext) {
            let body = match self.ensure_text(&e.path, cx) {
                None => muted("Wczytywanie…".into(), t),
                Some(None) => hint("Tego pliku nie da się pokazać jako tekst.", t),
                Some(Some(text)) => div()
                    .font_family("Consolas")
                    .text_size(t.font_size * 0.85)
                    .whitespace_normal()
                    .child(SharedString::from(text))
                    .into_any_element(),
            };
            return div().flex().flex_col().gap(t.sp_half()).child(muted(e.name.to_string(), t)).child(body).into_any_element();
        }
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(t.spacing)
            .child(icons::icon(e, px(72.), t, cx))
            .child(hint("Brak dostępnego podglądu.", t))
            .into_any_element()
    }
}

fn muted(s: String, t: &Tokens) -> AnyElement {
    div().text_color(t.text_muted).text_size(t.font_size * 0.9).child(SharedString::from(s)).into_any_element()
}

fn hint(s: &'static str, t: &Tokens) -> AnyElement {
    div().w_full().pt(px(40.)).flex().justify_center().text_color(t.text_muted).child(s).into_any_element()
}
