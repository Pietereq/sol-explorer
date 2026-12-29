//! Rozmiary folderów: the three auto-size exceptions and the skip-path list.
use super::{SettingsPage, button, checkbox, heading, input_box, note, row};
use crate::theme::Tokens;
use ek_core::settings::Settings;
use gpui::{AnyElement, Context, SharedString, div, prelude::*};
use std::path::{Path, PathBuf};

/// Adds `p` unless empty or already listed (case-insensitive, trailing separators ignored).
pub fn add_skip_path(list: &mut Vec<PathBuf>, p: &Path) -> bool {
    fn key(p: &Path) -> String {
        p.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase()
    }
    let k = key(p);
    if k.is_empty() || list.iter().any(|x| key(x) == k) {
        return false;
    }
    list.push(p.to_path_buf());
    true
}

impl SettingsPage {
    fn add_path(&mut self, p: PathBuf, cx: &mut Context<Self>) {
        let mut added = false;
        self.edit(cx, |s| added = add_skip_path(&mut s.size_policy.skip_paths, &p));
        self.path_msg = (!added).then(|| ek_core::trf!("{} jest już na liście.", "{} is already on the list.", p.display()));
        cx.notify();
    }

    pub(super) fn add_typed_path(&mut self, text: String, cx: &mut Context<Self>) {
        let raw = text.trim().trim_matches('"');
        if raw.is_empty() {
            return;
        }
        self.path_input.update(cx, |i, cx| i.set_text("", None, cx));
        self.add_path(PathBuf::from(raw), cx);
    }

    pub(super) fn render_sizes(&mut self, s: &Settings, current: &Path, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let p = &s.size_policy;
        let mut out: Vec<AnyElement> = Vec::new();
        out.push(heading(ek_core::tr("Automatyczne liczenie rozmiarów folderów", "Automatic folder sizes"), t));
        out.push(note(ek_core::tr("Zaznaczone miejsca nie są liczone automatycznie — rozmiar policzysz kliknięciem lub skrótem.", "The places ticked here are not calculated automatically: click the size or use the shortcut."), t));
        out.push(
            checkbox("set-skip-network", ek_core::tr("Pomijaj dyski sieciowe", "Skip network drives"), p.skip_network, t)
                .on_click(cx.listener(|pg, _, _, cx| pg.edit(cx, |s| s.size_policy.skip_network = !s.size_policy.skip_network)))
                .into_any_element(),
        );
        out.push(
            checkbox("set-skip-removable", ek_core::tr("Pomijaj dyski wymienne (pendrive, karty)", "Skip removable drives (USB sticks, cards)"), p.skip_removable, t)
                .on_click(cx.listener(|pg, _, _, cx| pg.edit(cx, |s| s.size_policy.skip_removable = !s.size_policy.skip_removable)))
                .into_any_element(),
        );
        out.push(
            checkbox("set-skip-sysroot", ek_core::tr("Pomijaj katalog główny dysku systemowego", "Skip the root of the system drive"), p.skip_system_root, t)
                .on_click(cx.listener(|pg, _, _, cx| pg.edit(cx, |s| s.size_policy.skip_system_root = !s.size_policy.skip_system_root)))
                .into_any_element(),
        );

        out.push(heading(ek_core::tr("Pomijane foldery", "Skipped folders"), t));
        if p.skip_paths.is_empty() {
            out.push(note(ek_core::tr("Brak.", "None."), t));
        }
        for (i, path) in p.skip_paths.iter().enumerate() {
            let target = path.clone();
            out.push(
                div()
                    .flex()
                    .items_center()
                    .gap(t.spacing)
                    .min_h(t.row_height * 1.1)
                    .child(div().flex_1().min_w_0().truncate().child(path.display().to_string()))
                    .child(button(SharedString::from(format!("set-skip-rm-{i}")), ek_core::tr("Usuń", "Delete"), t).on_click(cx.listener(move |pg, _, _, cx| {
                        pg.path_msg = None;
                        pg.edit(cx, |s| s.size_policy.skip_paths.retain(|x| *x != target));
                    })))
                    .into_any_element(),
            );
        }
        let cur = current.to_path_buf();
        let add_cur = button("set-skip-add-current", ek_core::tr("Dodaj bieżący folder", "Add the current folder"), t);
        out.push(
            row(ek_core::tr("Bieżący folder", "Current folder"), t)
                .child(if cur.as_os_str().is_empty() {
                    super::disabled(add_cur).into_any_element()
                } else {
                    add_cur.on_click(cx.listener(move |pg, _, _, cx| pg.add_path(cur.clone(), cx))).into_any_element()
                })
                .child(div().min_w_0().truncate().text_color(t.text_muted).child(if current.as_os_str().is_empty() {
                    ek_core::tr("Ten komputer (brak folderu)", "This PC (no folder)").to_string()
                } else {
                    current.display().to_string()
                }))
                .into_any_element(),
        );
        out.push(
            row(ek_core::tr("Inny folder", "Another folder"), t)
                .child(input_box(&self.path_input, 300., false, t))
                .child(button("set-skip-add", ek_core::tr("Dodaj", "Add"), t).on_click(cx.listener(|pg, _, _, cx| {
                    let text = pg.path_input.read(cx).text().to_string();
                    pg.add_typed_path(text, cx);
                })))
                .into_any_element(),
        );
        if let Some(msg) = &self.path_msg {
            out.push(note(msg.clone(), t));
        }
        div().flex().flex_col().gap(t.sp_half()).children(out).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_once() {
        let mut v = Vec::new();
        assert!(add_skip_path(&mut v, Path::new("D:\\Games")));
        assert!(!add_skip_path(&mut v, Path::new("d:\\games\\")));
        assert!(!add_skip_path(&mut v, Path::new("")));
        assert!(add_skip_path(&mut v, Path::new("E:\\")));
        assert_eq!(v.len(), 2);
    }
}
