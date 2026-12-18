//! Instant search over all drives (Ctrl+Shift+F). A name index is built in the
//! background (saved next to the settings, so the next start can search at once);
//! the search window shows results while you type; "all results" opens them as a tab.
use crate::assets::icon;
use crate::text_input::{InputEvent, TextInput};
use crate::theme::{Raised, tokens};
use crate::workspace::Workspace;
use ek_core::search::{Hit, NameIndex, Query};
use ek_core::virt::Virtual;
use ek_core::{CancelToken, Entry, EntryKind};
use gpui::{AnyElement, Context, Entity, Focusable, KeyDownEvent, SharedString, Subscription, Task, Window, div, prelude::*, px};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime};

/// Shown in the search window; the results tab shows many more.
const QUICK_HITS: usize = 60;
pub const TAB_HITS: usize = 10_000;
/// An index older than this is rebuilt (in the background) when the search opens.
const STALE_AFTER: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub struct SearchIndex {
    pub index: RwLock<Arc<NameIndex>>,
    pub building: AtomicBool,
    /// Folders read by the build in progress.
    pub folders_read: AtomicUsize,
    built_at: Mutex<Option<Instant>>,
}

pub fn index() -> &'static SearchIndex {
    static I: OnceLock<SearchIndex> = OnceLock::new();
    I.get_or_init(SearchIndex::default)
}

fn roots() -> Vec<PathBuf> {
    ek_shell::drives().into_iter().filter(|d| d.kind == ek_core::DriveKind::Fixed).map(|d| d.root).collect()
}

/// Load the saved index (first time) and rebuild it if it is missing or old.
pub fn ensure_fresh(settings_dir: PathBuf) {
    let si = index();
    let stale = si.built_at.lock().unwrap().is_none_or(|t| t.elapsed() > STALE_AFTER);
    if !stale || si.building.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::Builder::new()
        .name("ek-search-index".into())
        .spawn(move || {
            let file = settings_dir.join("index.bin");
            if si.index.read().unwrap().is_empty()
                && let Some(saved) = NameIndex::load(&file)
            {
                *si.index.write().unwrap() = Arc::new(saved);
            }
            si.folders_read.store(0, Ordering::Relaxed);
            let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(2, 6);
            let fresh = NameIndex::build(&roots(), threads, &CancelToken::new(), &si.folders_read);
            let _ = std::fs::create_dir_all(&settings_dir);
            let _ = fresh.save(&file);
            *si.index.write().unwrap() = Arc::new(fresh);
            *si.built_at.lock().unwrap() = Some(Instant::now());
            si.building.store(false, Ordering::SeqCst);
        })
        .ok();
}

/// Search the current index (blocking; call off the UI thread for big indexes).
pub fn search(text: &str, scope: Option<&Path>, limit: usize) -> Vec<Hit> {
    let idx = index().index.read().unwrap().clone();
    idx.search(&Query::parse(text), scope, limit, SystemTime::now())
}

pub fn hit_entry(h: &Hit) -> Entry {
    let name = h.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = match name.rfind('.') {
        Some(i) if i > 0 && !h.is_dir => name[i + 1..].to_lowercase(),
        _ => String::new(),
    };
    Entry {
        name: Arc::from(name.as_str()),
        path: Arc::from(h.path.as_path()),
        kind: if h.is_dir { EntryKind::Dir } else { EntryKind::File },
        size: h.size,
        modified: h.modified,
        hidden: false,
        system: false,
        readonly: false,
        denied: false,
        ext: Arc::from(ext),
    }
}

pub struct SearchPalette {
    input: Entity<TextInput>,
    text: String,
    /// The folder the search opened in; `here` limits results to it.
    folder: PathBuf,
    here: bool,
    hits: Vec<Hit>,
    sel: usize,
    generation: u64,
    _subs: Vec<Subscription>,
    _task: Option<Task<()>>,
    _ticker: Option<Task<()>>,
}

impl Workspace {
    pub fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = &self.search {
            p.input.read(cx).focus_handle(cx).focus(window, cx);
            return;
        }
        if self.settings.search_index {
            ensure_fresh(self.settings_dir.clone());
        }
        let input = cx.new(|cx| TextInput::new("Szukaj na wszystkich dyskach…", cx));
        let subs = vec![cx.subscribe_in(&input, window, |ws, _, ev: &InputEvent, w, cx| match ev {
            InputEvent::Changed(t) => {
                if let Some(p) = ws.search.as_mut() {
                    p.text = t.to_string();
                }
                ws.run_search(cx);
            }
            InputEvent::Cancel => ws.close_search(w, cx),
            InputEvent::Submit(_) | InputEvent::Blur => {}
        })];
        input.read(cx).focus_handle(cx).focus(window, cx);
        let folder = self.current_dir();
        // While the index is being built, refresh the status and the results.
        let ticker = cx.spawn(async move |this, cx| {
            let mut was_building = index().building.load(Ordering::SeqCst);
            loop {
                cx.background_executor().timer(Duration::from_millis(400)).await;
                let building = index().building.load(Ordering::SeqCst);
                let alive = this.update(cx, |ws, cx| {
                    if ws.search.is_none() {
                        return false;
                    }
                    if was_building && !building {
                        ws.run_search(cx);
                    }
                    if building {
                        cx.notify();
                    }
                    true
                });
                was_building = building;
                if !matches!(alive, Ok(true)) {
                    break;
                }
            }
        });
        self.search = Some(SearchPalette {
            input,
            text: String::new(),
            here: false,
            folder: if ek_core::virt::is_virtual(&folder) { PathBuf::new() } else { folder },
            hits: Vec::new(),
            sel: 0,
            generation: 0,
            _subs: subs,
            _task: None,
            _ticker: Some(ticker),
        });
        cx.notify();
    }

    pub fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search = None;
        self.list_focus.focus(window, cx);
        cx.notify();
    }

    fn search_scope(p: &SearchPalette) -> Option<PathBuf> {
        (p.here && !p.folder.as_os_str().is_empty()).then(|| p.folder.clone())
    }

    fn run_search(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.search.as_mut() else { return };
        p.generation += 1;
        let generation = p.generation;
        let text = p.text.clone();
        let scope = Self::search_scope(p);
        let task = cx.background_spawn(async move { search(&text, scope.as_deref(), QUICK_HITS) });
        p._task = Some(cx.spawn(async move |this, cx| {
            let hits = task.await;
            let _ = this.update(cx, |ws, cx| {
                if let Some(p) = ws.search.as_mut()
                    && p.generation == generation
                {
                    p.hits = hits;
                    p.sel = 0;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    /// Enter: open; Ctrl+Enter: show in its folder; Alt+Enter: all results in a tab.
    fn search_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.search.as_mut() else { return };
        let m = ev.keystroke.modifiers;
        match ev.keystroke.key.as_str() {
            "down" => p.sel = (p.sel + 1).min(p.hits.len().saturating_sub(1)),
            "up" => p.sel = p.sel.saturating_sub(1),
            "enter" if m.alt => self.search_all(window, cx),
            "enter" => {
                if let Some(h) = p.hits.get(p.sel).cloned() {
                    self.open_hit(&h, m.control, window, cx);
                }
            }
            "escape" => self.close_search(window, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn open_hit(&mut self, h: &Hit, reveal: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.close_search(window, cx);
        if reveal {
            self.reveal_in_folder(h.path.clone(), cx);
        } else {
            self.open_entry(&hit_entry(h), cx);
        }
    }

    fn search_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.search.as_ref() else { return };
        if p.text.trim().is_empty() {
            return;
        }
        let path = Virtual::Search(p.text.trim().to_string(), Self::search_scope(p).unwrap_or_default()).to_path();
        self.close_search(window, cx);
        self.open_tab(path, cx);
    }

    /// Open the item's folder with the item selected.
    pub fn reveal_in_folder(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(dir) = path.parent().map(Path::to_path_buf) else { return };
        self.navigate(dir, cx);
        let id = self.active_id();
        self.set_pending_select(id, path);
    }

    pub fn render_search(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.search.as_ref()?;
        let t = tokens(cx).clone();
        let si = index();
        let building = si.building.load(Ordering::SeqCst);
        let count = si.index.read().unwrap().len();
        let status = match (building, count) {
            (true, 0) => format!("Buduję indeks… przeczytano {} folderów", si.folders_read.load(Ordering::Relaxed)),
            (true, n) => format!("{} elementów w indeksie · odświeżam ({} folderów)", group_digits(n), si.folders_read.load(Ordering::Relaxed)),
            (false, 0) if !self.settings.search_index => "Indeks jest wyłączony w ustawieniach.".into(),
            (false, n) => format!("{} elementów w indeksie", group_digits(n)),
        };
        let folder_name = crate::platform::display_name(&p.folder);
        let can_here = !p.folder.as_os_str().is_empty();
        let chip = |id: &'static str, label: String, on: bool| {
            div()
                .id(id)
                .px(t.spacing)
                .h(px(24.))
                .flex()
                .items_center()
                .rounded(t.radius)
                .cursor_pointer()
                .text_size(t.font_size * 0.9)
                .when(on, |d| d.bg(t.accent).text_color(t.accent_text))
                .when(!on, |d| d.hover(|s| s.bg(t.hover)).text_color(t.text_muted))
                .child(label)
        };
        let mut list = div().id("search-hits").flex().flex_col().max_h(px(420.)).overflow_y_scroll();
        for (i, h) in p.hits.iter().enumerate() {
            let e = hit_entry(h);
            let parent = h.path.parent().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
            let hit = h.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("hit-{i}")))
                    .px(t.spacing)
                    .h(t.row_height * 1.35)
                    .flex()
                    .items_center()
                    .gap(t.spacing)
                    .rounded(t.radius)
                    .cursor_pointer()
                    .when(i == p.sel, |d| d.bg(t.selection))
                    .when(i != p.sel, |d| d.hover(|s| s.bg(t.hover)))
                    .child(self.entry_icon(&e, px(20.), &t, cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(e.name.to_string()))
                            .child(div().truncate().text_size(t.font_size * 0.82).text_color(t.text_muted).child(parent)),
                    )
                    .children(self.entry_dots(&e, &t))
                    .on_click(cx.listener(move |ws, ev: &gpui::ClickEvent, w, cx| {
                        let reveal = ev.modifiers().control;
                        ws.open_hit(&hit, reveal, w, cx)
                    })),
            );
        }
        let empty = if p.text.trim().is_empty() {
            Some("Wpisz nazwę. Filtry: ext:pdf  size:>10mb  data:tydzień  typ:folder  *.jpg")
        } else if p.hits.is_empty() && !(building && count == 0) {
            Some("Nic nie znaleziono.")
        } else {
            None
        };
        let card = div()
            .id("search-card")
            .w(px(680.))
            .mt(px(70.))
            .p(t.spacing)
            .rounded(t.radius * 1.5)
            .bg(t.bg_elevated)
            .border_1()
            .raised(&t, crate::theme::Elevation::High)
            .flex()
            .flex_col()
            .gap(t.sp_half())
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .capture_key_down(cx.listener(|ws, ev: &KeyDownEvent, w, cx| ws.search_key(ev, w, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.spacing)
                    .px(t.spacing)
                    .h(px(40.))
                    .rounded(t.radius)
                    .border_1()
                    .border_color(t.accent)
                    .bg(t.bg)
                    .child(icon("search", px(18.), t.text_muted))
                    .child(div().flex_1().child(p.input.clone())),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(chip("search-all", "Wszędzie".into(), !p.here).on_click(cx.listener(|ws, _, _, cx| {
                        if let Some(p) = ws.search.as_mut() {
                            p.here = false;
                        }
                        ws.run_search(cx);
                    })))
                    .when(can_here, |d| {
                        d.child(chip("search-here", format!("W: {folder_name}"), p.here).on_click(cx.listener(|ws, _, _, cx| {
                            if let Some(p) = ws.search.as_mut() {
                                p.here = true;
                            }
                            ws.run_search(cx);
                        })))
                    }),
            )
            .when_some(empty, |d, msg| d.child(div().px(t.spacing).py(t.spacing).text_color(t.text_muted).child(msg)))
            .when(!p.hits.is_empty(), |d| d.child(list))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .gap(t.spacing)
                    .px(t.spacing)
                    .pt(t.sp_half())
                    .border_t_1()
                    .border_color(t.border)
                    .text_size(t.font_size * 0.82)
                    .text_color(t.text_muted)
                    .child(status)
                    .child("Enter otwórz · Ctrl+Enter pokaż w folderze · Alt+Enter wszystkie wyniki"),
            );
        Some(
            div()
                .absolute()
                .inset_0()
                .bg(gpui::black().opacity(0.3))
                .flex()
                .justify_center()
                .items_start()
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|ws, _, w, cx| ws.close_search(w, cx)))
                .child(card)
                .into_any_element(),
        )
    }
}

/// "1 234 567".
pub fn group_digits(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('\u{a0}');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_are_grouped_by_three() {
        assert_eq!(group_digits(7), "7");
        assert_eq!(group_digits(1234), "1\u{a0}234");
        assert_eq!(group_digits(1234567), "1\u{a0}234\u{a0}567");
    }

    #[test]
    fn hits_become_entries() {
        let h = Hit { path: PathBuf::from("/a/Raport.PDF"), is_dir: false, size: 9, modified: None };
        let e = hit_entry(&h);
        assert_eq!((&*e.name, &*e.ext, e.size, e.kind), ("Raport.PDF", "pdf", 9, EntryKind::File));
    }
}
