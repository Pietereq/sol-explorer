//! Archives as folders (double click a .zip / .7z), extracting from them, and the
//! "find duplicates" / "compare folders" result lists.
use crate::workspace::Workspace;
use ek_core::virt::Virtual;
use ek_core::{CancelToken, Entry};
use gpui::Context;
use std::path::{Path, PathBuf};

/// (archive, inside path) of an item listed inside an archive.
pub fn archive_item(p: &Path) -> Option<(PathBuf, String)> {
    match Virtual::parse(p)? {
        Virtual::Archive(f, inner) if !inner.is_empty() => Some((f, inner)),
        _ => None,
    }
}

/// A private temporary folder for files taken out of an archive (to open or copy).
fn temp_dir_for(archive: &Path) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    archive.hash(&mut h);
    std::time::SystemTime::now().hash(&mut h);
    std::env::temp_dir().join("Eksplorator").join(format!("{:x}", h.finish()))
}

impl Workspace {
    /// The archive the active tab is inside, if any.
    pub fn current_archive(&self) -> Option<PathBuf> {
        match Virtual::parse(&self.current_dir())? {
            Virtual::Archive(f, _) => Some(f),
            _ => None,
        }
    }

    /// Double click: archives open like folders, files inside them are extracted and opened.
    /// Returns `false` when the item is ordinary (the caller opens it).
    pub fn open_special(&mut self, e: &Entry, cx: &mut Context<Self>) -> bool {
        if !e.is_dir() && ek_core::archive::is_archive(&e.path) && !ek_core::virt::is_virtual(&e.path) {
            self.navigate(Virtual::Archive(e.path.to_path_buf(), String::new()).to_path(), cx);
            return true;
        }
        let Some((file, inner)) = archive_item(&e.path) else { return false };
        if e.is_dir() {
            return false; // a folder inside: plain navigation to its virtual path
        }
        let dest = temp_dir_for(&file);
        self.extract_then(file, vec![inner], dest, cx, |_, out, cx| {
            if let Some(p) = out.first() {
                crate::workspace::open_bg(p.clone(), cx);
            }
        });
        true
    }

    /// Extract in the background, then run `then` with the top-level paths written.
    pub fn extract_then(
        &mut self,
        file: PathBuf,
        inners: Vec<String>,
        dest: PathBuf,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Workspace, Vec<PathBuf>, &mut Context<Self>) + 'static,
    ) {
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let task = cx.background_spawn(async move {
            std::fs::create_dir_all(&dest)?;
            ek_core::archive::extract(&file, &inners, &dest, &CancelToken::new())
        });
        self._bg.push(cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |ws, cx| match res {
                Ok(out) => then(ws, out, cx),
                Err(e) => {
                    ws.warnings.push(format!("Nie udało się wypakować z „{name}”: {e}"));
                    cx.notify();
                }
            });
        }));
    }

    /// Selected items inside the archive the tab shows: (archive, inside paths).
    fn selected_in_archive(&self) -> Option<(PathBuf, Vec<String>)> {
        let mut file = None;
        let mut inners = Vec::new();
        for p in self.selected_paths() {
            let (f, i) = archive_item(&p)?;
            file = Some(f);
            inners.push(i);
        }
        Some((file?, inners))
    }

    /// Ctrl+C inside an archive: take the items out to a temporary folder and copy those.
    pub fn copy_from_archive(&mut self, cx: &mut Context<Self>) -> bool {
        if self.current_archive().is_none() {
            return false;
        }
        let Some((file, inners)) = self.selected_in_archive() else { return true };
        self.extract_then(file.clone(), inners, temp_dir_for(&file), cx, |ws, out, _| {
            if let Err(e) = ek_shell::clipboard_set_files(&out, false) {
                ws.warnings.push(e);
            }
        });
        true
    }

    /// Extract the selection (or, outside an archive, the selected archives) into `dest`.
    pub fn extract_to(&mut self, dest: PathBuf, cx: &mut Context<Self>) {
        if let Some((file, inners)) = self.selected_in_archive() {
            self.extract_then(file, inners, dest.clone(), cx, move |ws, _, cx| ws.reload_dir(&dest, cx));
            return;
        }
        // Whole archives: each into a folder named after it, next to it or in `dest`.
        for a in self.selected_paths().into_iter().filter(|p| ek_core::archive::is_archive(p)) {
            let stem = a.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "archiwum".into());
            let Ok(items) = ek_core::archive::list(&a, 0) else { continue };
            let top: Vec<String> = ek_core::archive::children(&items, "").iter().map(|i| i.path.clone()).collect();
            let target = dest.join(ek_core::unique_name(&dest, &stem));
            let reload = dest.clone();
            self.extract_then(a, top, target, cx, move |ws, _, cx| ws.reload_dir(&reload, cx));
        }
    }

    /// Where "Wypakuj tutaj" puts things: the folder holding the archive.
    pub fn extract_here(&mut self, cx: &mut Context<Self>) {
        let dest = match self.current_archive() {
            Some(f) => f.parent().map(Path::to_path_buf),
            None => Some(self.current_dir()),
        };
        if let Some(d) = dest.filter(|d| !d.as_os_str().is_empty() && !ek_core::virt::is_virtual(d)) {
            self.extract_to(d, cx);
        }
    }

    pub fn find_duplicates_in(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        if dir.as_os_str().is_empty() || ek_core::virt::is_virtual(&dir) {
            return;
        }
        let path = Virtual::Duplicates(dir).to_path();
        self.open_tab(path, cx);
        // Copies of one file have one size: biggest first keeps them together.
        let t = self.tabs.active_tab_mut();
        t.sort.key = ek_core::SortKey::Size;
        t.sort.ascending = false;
        let id = self.active_id();
        self.recompute(id, cx);
    }

    pub fn compare_folders(&mut self, left: PathBuf, right: PathBuf, cx: &mut Context<Self>) {
        let ok = |p: &Path| !p.as_os_str().is_empty() && !ek_core::virt::is_virtual(p);
        if ok(&left) && ok(&right) && left != right {
            self.open_tab(Virtual::Compare(left, right).to_path(), cx);
        }
    }

    /// Two panes: compare their folders.
    pub fn compare_panes(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.dual else {
            self.warnings.push("Włącz dwa panele (Ctrl+Shift+D), żeby porównać ich foldery.".into());
            cx.notify();
            return;
        };
        let dir_of = |ws: &Workspace, id: u64| ws.tabs.tabs.iter().find(|t| t.id == id).map(|t| t.history.current().to_path_buf());
        if let (Some(l), Some(r)) = (dir_of(self, d.left), dir_of(self, d.right)) {
            self.compare_folders(l, r, cx);
        }
    }

    /// Text for the location column of result lists: the item's note, else its folder.
    pub fn result_note(&self, e: &Entry) -> String {
        if let Some(n) = self.active_view().and_then(|v| v.notes.get(&e.path)) {
            return n.clone();
        }
        if let Some((file, inner)) = archive_item(&e.path) {
            let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            return match inner.rsplit_once('/') {
                Some((dir, _)) => format!("{name}/{dir}"),
                None => name,
            };
        }
        e.path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_inside_archives_are_recognised() {
        let zip = std::env::temp_dir().join("a.zip");
        let p = Virtual::Archive(zip.clone(), "docs/x.txt".into()).to_path();
        assert_eq!(archive_item(&p), Some((zip.clone(), "docs/x.txt".into())));
        assert_eq!(archive_item(&Virtual::Archive(zip, String::new()).to_path()), None, "the archive's top is not an item");
        assert_eq!(archive_item(Path::new("/tmp/x.txt")), None);
    }
}

// ---------- context menu entries ----------

use crate::theme::Tokens;
use gpui::{AnyElement, SharedString, div, prelude::*, px};

fn menu_item(id: &'static str, label: impl Into<SharedString>, t: &Tokens) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px(t.spacing)
        .h(t.row_height)
        .flex()
        .items_center()
        .rounded(t.radius / 1.5)
        .cursor_pointer()
        .hover(|s| s.bg(t.hover))
        .child(label.into())
}

impl Workspace {
    /// Extract / duplicates / compare entries for the item menu (empty when none apply).
    pub fn render_tool_items(&self, paths: &[PathBuf], t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out: Vec<AnyElement> = Vec::new();
        let in_archive = self.current_archive().is_some();
        let archives = !in_archive && paths.iter().any(|p| ek_core::archive::is_archive(p) && p.is_file());
        if in_archive || archives {
            out.push(
                menu_item("m-extract-here", if in_archive { "Wypakuj obok archiwum" } else { "Wypakuj tutaj" }, t)
                    .on_click(cx.listener(|ws, _, _, cx| {
                        ws.menu = None;
                        ws.extract_here(cx);
                    }))
                    .into_any_element(),
            );
            if let Some(dest) = self.other_pane_dir() {
                out.push(
                    menu_item("m-extract-other", "Wypakuj do drugiego panelu", t)
                        .on_click(cx.listener(move |ws, _, _, cx| {
                            ws.menu = None;
                            ws.extract_to(dest.clone(), cx);
                        }))
                        .into_any_element(),
                );
            }
        }
        let dirs: Vec<PathBuf> = if in_archive { Vec::new() } else { paths.iter().filter(|p| !ek_core::virt::is_virtual(p) && p.is_dir()).cloned().collect() };
        if dirs.len() == 1 && paths.len() == 1 {
            let d = dirs[0].clone();
            out.push(
                menu_item("m-dupes", "Znajdź duplikaty w folderze", t)
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        ws.menu = None;
                        ws.find_duplicates_in(d.clone(), cx);
                    }))
                    .into_any_element(),
            );
        }
        if dirs.len() == 2 && paths.len() == 2 {
            let (a, b) = (dirs[0].clone(), dirs[1].clone());
            out.push(
                menu_item("m-compare", "Porównaj te foldery", t)
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        ws.menu = None;
                        ws.compare_folders(a.clone(), b.clone(), cx);
                    }))
                    .into_any_element(),
            );
        }
        if !out.is_empty() {
            out.insert(0, div().my(px(3.)).h(px(1.)).bg(t.border).into_any_element());
        }
        out
    }
}
