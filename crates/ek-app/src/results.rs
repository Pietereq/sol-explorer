//! Fills "virtual folders" (tag lists, search results, duplicates, comparisons,
//! archive contents). Runs on a background thread like a folder listing.

use ek_core::labels::Labels;
use ek_core::listing::ListEvent;
use ek_core::virt::{Virtual, entry_for};
use ek_core::{CancelToken, Entry, EntryKind, format_size};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub struct Inputs {
    pub labels: Labels,
}

pub type Send = Arc<dyn Fn(ListEvent) + std::marker::Send + Sync>;

/// While `work` runs, report `status(count)` every 300 ms.
fn with_progress<R>(send: &Send, status: impl Fn(usize) -> String + std::marker::Send + 'static, work: impl FnOnce(&AtomicUsize) -> R) -> R {
    let count = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let ticker = {
        let (count, stop, send) = (count.clone(), stop.clone(), send.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                send(ListEvent::Status(status(count.load(Ordering::Relaxed))));
                std::thread::sleep(Duration::from_millis(300));
            }
        })
    };
    let r = work(&count);
    stop.store(true, Ordering::Relaxed);
    let _ = ticker.join();
    r
}

/// An entry for an item inside an archive (its path is the virtual archive path).
fn archive_entry(file: &std::path::Path, it: &ek_core::archive::ArcItem) -> Entry {
    let name = it.name().to_string();
    let ext = match name.rfind('.') {
        Some(i) if i > 0 && !it.is_dir => name[i + 1..].to_lowercase(),
        _ => String::new(),
    };
    let path = Virtual::Archive(file.to_path_buf(), it.path.clone()).to_path();
    Entry {
        name: Arc::from(name.as_str()),
        path: Arc::from(path.as_path()),
        kind: if it.is_dir { EntryKind::Dir } else { EntryKind::File },
        size: it.size,
        modified: it.modified,
        hidden: false,
        system: false,
        readonly: true,
        denied: false,
        ext: Arc::from(ext),
    }
}

pub fn produce(v: Virtual, inp: Inputs, cancel: &CancelToken, send: Send) {
    let mut notes: Vec<(PathBuf, String)> = Vec::new();
    let entries: Vec<Entry> = match v {
        Virtual::Tag(c) => inp.labels.tagged(c).iter().filter_map(|p| entry_for(p)).collect(),
        Virtual::Search(text, scope) => {
            let si = crate::search_ui::index();
            if si.index.read().unwrap().is_empty() {
                let msg = if si.building.load(Ordering::SeqCst) {
                    ek_core::tr("Indeks plików jest jeszcze budowany. Odśwież (F5) za chwilę.", "The file index is still being built. Refresh (F5) in a moment.")
                } else {
                    ek_core::tr("Brak indeksu plików. Otwórz wyszukiwanie (Ctrl+Shift+F), żeby go zbudować.", "There is no file index. Open search (Ctrl+Shift+F) to build it.")
                };
                send(ListEvent::Error(msg.into()));
                return;
            }
            let scope = (!scope.as_os_str().is_empty()).then_some(scope);
            crate::search_ui::search(&text, scope.as_deref(), crate::search_ui::TAB_HITS).iter().map(crate::search_ui::hit_entry).collect()
        }
        Virtual::Duplicates(dir) => {
            let groups = with_progress(&send, |n| ek_core::trf!("Szukam duplikatów… sprawdzono {} plików", "Looking for duplicates… {} files checked", crate::search_ui::group_digits(n)), |count| {
                ek_core::dupes::find_duplicates(&dir, cancel, count)
            });
            if groups.is_empty() && !cancel.is_cancelled() {
                send(ListEvent::Error(ek_core::tr("Nie znaleziono duplikatów.", "No duplicates found.").into()));
                return;
            }
            let mut out = Vec::new();
            for (i, g) in groups.iter().enumerate() {
                for f in &g.files {
                    if let Some(e) = entry_for(f) {
                        let where_ = f.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                        notes.push((f.clone(), ek_core::trf!("Grupa {} · {}× · do odzyskania {} · {where_}", "Group {} · {}× · {} to free up · {where_}", i + 1, g.files.len(), format_size(g.wasted()))));
                        out.push(e);
                    }
                }
            }
            out
        }
        Virtual::Compare(left, right) => {
            send(ListEvent::Status(ek_core::tr("Porównuję foldery…", "Comparing folders…").into()));
            let diffs = ek_core::compare::compare_dirs(&left, &right, cancel);
            if diffs.is_empty() && !cancel.is_cancelled() {
                send(ListEvent::Error(ek_core::tr("Foldery mają tę samą zawartość.", "The folders have the same contents.").into()));
                return;
            }
            diffs
                .iter()
                .filter_map(|d| {
                    use ek_core::compare::DiffKind::*;
                    // Show the side that has the item (the newer one when both do).
                    let side = match d.kind {
                        OnlyRight | NewerRight => &right,
                        _ => &left,
                    };
                    let p = side.join(&d.rel);
                    let e = entry_for(&p)?;
                    let rel_dir = d.rel.parent().map(|x| x.to_string_lossy().into_owned()).filter(|x| !x.is_empty());
                    let note = match rel_dir {
                        Some(r) => format!("{} · {r}", d.kind.label()),
                        None => d.kind.label().to_string(),
                    };
                    notes.push((p, note));
                    Some(e)
                })
                .collect()
        }
        Virtual::Archive(file, inner) => match ek_core::archive::list(&file, chrono::Local::now().offset().local_minus_utc()) {
            Ok(items) => ek_core::archive::children(&items, &inner).into_iter().map(|it| archive_entry(&file, it)).collect(),
            Err(e) => {
                send(ListEvent::Error(ek_core::trf!("Nie można otworzyć archiwum: {e}", "Cannot open the archive: {e}")));
                return;
            }
        },
    };
    if cancel.is_cancelled() {
        return;
    }
    let total = entries.len();
    if !notes.is_empty() {
        send(ListEvent::Notes(notes));
    }
    if !entries.is_empty() {
        send(ListEvent::Batch(entries));
    }
    send(ListEvent::Done { total });
}
