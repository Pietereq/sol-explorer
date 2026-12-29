//! "Mapa rozmiarów": what takes the space in a folder, drawn as a treemap.
//! Click a folder to go into it; right click shows the item in the list.

use crate::modal::{Btn, button};
use crate::theme::{Elevation, Raised, tokens};
use crate::workspace::Workspace;
use ek_core::treemap::{Node, squarify};
use ek_core::{CancelToken, EntryKind, format_size};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{AnyElement, Context, MouseButton, Task, Window, div, prelude::*, px, rgb};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// Block colours, all dark enough for white text.
const COLORS: [u32; 8] = [0x2f7fa8, 0x5a51a0, 0x1f7864, 0x965a33, 0x873d63, 0x3f6e40, 0x3d5a8c, 0x8a6d23];
/// Rectangles drawn at most; the rest would be slivers.
const MAX_BLOCKS: usize = 150;

pub struct DiskMap {
    root: PathBuf,
    tree: Node,
    /// Folder names from the root to what is shown.
    path: Vec<String>,
    files: Arc<AtomicUsize>,
    cancel: CancelToken,
    scanning: bool,
    hover: Option<String>,
    _task: Task<()>,
}

impl Drop for DiskMap {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Workspace {
    pub fn open_disk_map(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        if dir.as_os_str().is_empty() || ek_core::virt::is_virtual(&dir) {
            return self.warn(ek_core::tr("Mapa rozmiarów działa dla folderów i dysków. Wejdź najpierw do któregoś.", "The size map works for folders and drives. Open one first."), cx);
        }
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| dir.to_string_lossy().into_owned());
        let files = Arc::new(AtomicUsize::new(0));
        let cancel = CancelToken::new();
        let (tx, mut rx) = mpsc::unbounded::<Node>();
        {
            let (dir, files, cancel) = (dir.clone(), files.clone(), cancel.clone());
            std::thread::spawn(move || {
                // Loose files of the top folder first, then each subfolder as it is done.
                let mut dirs = Vec::new();
                let (mut rest, mut rest_n) = (0u64, 0usize);
                ek_core::list_dir(&dir, 1024, &cancel, &mut |ev| {
                    if let ek_core::ListEvent::Batch(entries) = ev {
                        for e in entries {
                            match e.kind {
                                EntryKind::Dir if !e.denied => dirs.push(e),
                                EntryKind::File if e.size >= 4 << 20 => {
                                    let _ = tx.unbounded_send(Node { name: e.name.to_string(), size: e.size, ..Node::default() });
                                }
                                EntryKind::File => {
                                    rest += e.size;
                                    rest_n += 1;
                                }
                                _ => {}
                            }
                        }
                    }
                });
                if rest > 0 {
                    let _ = tx.unbounded_send(Node { name: ek_core::trf!("Małe pliki ({rest_n})", "Small files ({rest_n})"), size: rest, rest: true, ..Node::default() });
                }
                // A few folders at a time: one huge folder must not hold back the rest.
                let next = AtomicUsize::new(0);
                std::thread::scope(|s| {
                    for _ in 0..4 {
                        s.spawn(|| {
                            while let Some(e) = dirs.get(next.fetch_add(1, Ordering::Relaxed)) {
                                if cancel.is_cancelled() {
                                    break;
                                }
                                let node = ek_core::treemap::scan(&e.path, e.name.to_string(), &cancel, &files);
                                let _ = tx.unbounded_send(node);
                            }
                        });
                    }
                });
            });
        }
        let task = cx.spawn(async move |this, cx| {
            let mut open = true;
            while open {
                cx.background_executor().timer(Duration::from_millis(250)).await;
                let mut new = Vec::new();
                loop {
                    match rx.try_recv() {
                        Ok(n) => new.push(n),
                        Err(e) => {
                            open = !e.is_closed();
                            break;
                        }
                    }
                }
                let alive = this.update(cx, |ws, cx| {
                    let Some(m) = ws.disk_map.as_mut() else { return false };
                    if !new.is_empty() {
                        let mut children = std::mem::take(&mut m.tree.children);
                        children.append(&mut new);
                        m.tree = Node::dir(std::mem::take(&mut m.tree.name), children);
                    }
                    m.scanning = open;
                    cx.notify();
                    true
                });
                if !matches!(alive, Ok(true)) {
                    break;
                }
            }
            // The channel closed: drain what arrived last.
            while let Some(n) = rx.next().await {
                let _ = this.update(cx, |ws, _| {
                    if let Some(m) = ws.disk_map.as_mut() {
                        m.tree.children.push(n);
                    }
                });
            }
        });
        self.disk_map = Some(DiskMap { root: dir, tree: Node::dir(name, Vec::new()), path: Vec::new(), files, cancel, scanning: true, hover: None, _task: task });
        cx.notify();
    }

    pub fn close_disk_map(&mut self, cx: &mut Context<Self>) {
        self.disk_map = None;
        cx.notify();
    }

    pub fn render_disk_map(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.disk_map.as_ref()?;
        let t = tokens(cx).clone();
        let shown = m.tree.at(&m.path).unwrap_or(&m.tree);
        let mut dir = m.root.clone();
        dir.extend(&m.path);

        let view = window.viewport_size();
        let (w, h) = ((f32::from(view.width) - 80.0).max(200.0), (f32::from(view.height) - 190.0).max(150.0));
        let blocks: Vec<&Node> = shown.children.iter().filter(|c| c.size > 0).take(MAX_BLOCKS).collect();
        let rects = squarify(&blocks.iter().map(|b| b.size).collect::<Vec<_>>(), w, h);
        let total = shown.size.max(1);

        let mut map = div().relative().w(px(w)).h(px(h)).overflow_hidden();
        for (i, (node, r)) in blocks.iter().zip(rects).enumerate() {
            let color = if node.rest { 0x555a66 } else { COLORS[i % COLORS.len()] };
            let name = node.name.clone();
            let size = format_size(node.size);
            let info = format!("{}{} — {size} ({:.1}%)", node.name, if node.is_dir { "\\" } else { "" }, node.size as f64 * 100.0 / total as f64);
            let (is_dir, rest) = (node.is_dir, node.rest);
            let (into, target, show_dir) = (name.clone(), dir.join(&name), dir.clone());
            map = map.child(
                div()
                    .id(("tm", i))
                    .role(gpui::Role::Button)
                    .aria_label(info.clone())
                    .absolute()
                    .left(px(r.x))
                    .top(px(r.y))
                    .w(px((r.w - 2.0).max(1.0)))
                    .h(px((r.h - 2.0).max(1.0)))
                    .rounded(px(3.))
                    .bg(rgb(color))
                    .text_color(rgb(0xffffff))
                    .overflow_hidden()
                    .when(is_dir, |d| d.cursor_pointer())
                    .hover(|s| s.opacity(0.82))
                    .when(r.w > 46.0 && r.h > 18.0, |d| {
                        d.px(px(5.))
                            .py(px(2.))
                            .child(div().truncate().font_weight(gpui::FontWeight::SEMIBOLD).child(name.clone()))
                            .when(r.h > 38.0, |d| d.child(div().truncate().child(size.clone())))
                    })
                    .on_hover(cx.listener(move |ws, over: &bool, _, cx| {
                        if let Some(m) = ws.disk_map.as_mut()
                            && *over
                        {
                            m.hover = Some(info.clone());
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        if let Some(m) = ws.disk_map.as_mut()
                            && is_dir
                        {
                            m.path.push(into.clone());
                            m.hover = None;
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |ws, _, _, cx| {
                            ws.close_disk_map(cx);
                            ws.navigate(show_dir.clone(), cx);
                            if !rest {
                                let id = ws.active_id();
                                ws.set_pending_select(id, target.clone());
                            }
                        }),
                    ),
            );
        }

        let status = if m.scanning {
            ek_core::trf!("Liczę… {} plików", "Counting… {} files", crate::search_ui::group_digits(m.files.load(Ordering::Relaxed)))
        } else if blocks.is_empty() {
            ek_core::tr("Ten folder nic nie zajmuje (albo brak dostępu).", "This folder takes up no space (or access is denied).").to_string()
        } else {
            ek_core::tr("Kliknij folder, żeby wejść. Prawy przycisk pokazuje element na liście.", "Click a folder to go in. Right-click shows the item in the list.").to_string()
        };
        let can_up = !m.path.is_empty();
        let open_dir = dir.clone();
        let card = div()
            .id("diskmap-card")
            .p(t.spacing * 1.5)
            .rounded(t.radius * 1.5)
            .bg(t.bg_elevated)
            .border_1()
            .raised(&t, Elevation::High)
            .flex()
            .flex_col()
            .gap(t.spacing)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.spacing)
                    .w(px(w))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(format!("{} — {}", dir.to_string_lossy(), format_size(shown.size))),
                    )
                    .when(can_up, |d| {
                        d.child(button("tm-up", ek_core::tr("W górę", "Up"), Btn::Plain, &t).on_click(cx.listener(|ws, _, _, cx| {
                            if let Some(m) = ws.disk_map.as_mut() {
                                m.path.pop();
                                m.hover = None;
                                cx.notify();
                            }
                        })))
                    })
                    .child(button("tm-open", ek_core::tr("Otwórz folder", "Open folder"), Btn::Plain, &t).on_click(cx.listener(move |ws, _, _, cx| {
                        ws.close_disk_map(cx);
                        ws.navigate(open_dir.clone(), cx);
                    })))
                    .child(button("tm-close", ek_core::tr("Zamknij", "Close"), Btn::Primary, &t).on_click(cx.listener(|ws, _, _, cx| ws.close_disk_map(cx)))),
            )
            .child(map)
            .child(div().w(px(w)).truncate().text_color(t.text_muted).child(m.hover.clone().unwrap_or(status)));
        Some(
            div()
                .id("diskmap")
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui::black().opacity(0.45))
                .flex()
                .items_center()
                .justify_center()
                .child(card)
                .into_any_element(),
        )
    }
}
