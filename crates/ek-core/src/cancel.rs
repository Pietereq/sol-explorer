use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Default)]
struct Flags {
    cancelled: AtomicBool,
    paused: AtomicBool,
}

/// Cheap, clonable cancel/pause flags shared between the UI and background work.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<Flags>);

/// How often a paused job looks at its flags again.
const PAUSE_POLL: Duration = Duration::from_millis(40);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Relaxed)
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Relaxed)
    }
    pub fn pause(&self) {
        self.0.paused.store(true, Ordering::Relaxed)
    }
    pub fn resume(&self) {
        self.0.paused.store(false, Ordering::Relaxed)
    }
    pub fn is_paused(&self) -> bool {
        self.0.paused.load(Ordering::Relaxed)
    }
    /// Called by work between steps: waits while paused, then reports whether
    /// to stop. Cancelling a paused job wakes it up.
    pub fn checkpoint(&self) -> bool {
        while self.is_paused() && !self.is_cancelled() {
            std::thread::sleep(PAUSE_POLL);
        }
        self.is_cancelled()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn clones_share_state() {
        let a = CancelToken::new();
        let b = a.clone();
        assert!(!b.is_cancelled());
        a.cancel();
        assert!(b.is_cancelled());
    }

    #[test]
    fn checkpoint_waits_while_paused_and_continues_on_resume() {
        let t = CancelToken::new();
        assert!(!t.checkpoint(), "not paused, not cancelled: go on");
        t.pause();
        assert!(t.is_paused());
        let worker = t.clone();
        let h = std::thread::spawn(move || {
            let start = Instant::now();
            let stop = worker.checkpoint();
            (stop, start.elapsed())
        });
        std::thread::sleep(Duration::from_millis(200));
        t.resume();
        let (stop, waited) = h.join().unwrap();
        assert!(!stop);
        assert!(waited >= Duration::from_millis(150), "waited {waited:?}");
    }

    #[test]
    fn cancelling_a_paused_job_stops_it() {
        let t = CancelToken::new();
        t.pause();
        let worker = t.clone();
        let h = std::thread::spawn(move || worker.checkpoint());
        std::thread::sleep(Duration::from_millis(80));
        t.cancel();
        assert!(h.join().unwrap(), "checkpoint reports cancel");
    }
}
