//! Fills "virtual folders" (tag lists, search results, duplicates, comparisons,
//! archive contents). Runs on a background thread like a folder listing.

use ek_core::labels::Labels;
use ek_core::listing::ListEvent;
use ek_core::virt::{Virtual, entry_for};
use ek_core::CancelToken;

pub struct Inputs {
    pub labels: Labels,
}

pub fn produce(v: Virtual, inp: Inputs, cancel: &CancelToken, out: &mut dyn FnMut(ListEvent)) {
    let entries = match v {
        Virtual::Tag(c) => inp.labels.tagged(c).iter().filter_map(|p| entry_for(p)).collect::<Vec<_>>(),
        Virtual::Search(text, scope) => {
            let si = crate::search_ui::index();
            if si.index.read().unwrap().is_empty() {
                let msg = if si.building.load(std::sync::atomic::Ordering::SeqCst) {
                    "Indeks plików jest jeszcze budowany. Odśwież (F5) za chwilę."
                } else {
                    "Brak indeksu plików. Otwórz wyszukiwanie (Ctrl+Shift+F), żeby go zbudować."
                };
                out(ListEvent::Error(msg.into()));
                return;
            }
            let scope = (!scope.as_os_str().is_empty()).then_some(scope);
            crate::search_ui::search(&text, scope.as_deref(), crate::search_ui::TAB_HITS).iter().map(crate::search_ui::hit_entry).collect()
        }
        _ => {
            out(ListEvent::Error("Ten widok nie jest jeszcze gotowy.".into()));
            return;
        }
    };
    if cancel.is_cancelled() {
        return;
    }
    let total = entries.len();
    if !entries.is_empty() {
        out(ListEvent::Batch(entries));
    }
    out(ListEvent::Done { total });
}
