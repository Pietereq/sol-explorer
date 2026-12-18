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
