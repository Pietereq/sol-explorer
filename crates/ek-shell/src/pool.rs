//! Two worker threads for shell image work (icons, thumbnails). On Windows each thread is a
//! COM single-threaded apartment: `IShellItemImageFactory` and many icon/thumbnail handlers
//! (favicons of `.url`, Store app shortcuts) only behave in an STA.
//!
//! The queue is LIFO and bounded: while scrolling, the newest requests (what is on screen
//! now) run first, and the oldest are dropped. A dropped job is still called, with
//! `false`, so its owner can forget it was pending.
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// Bounded stack: `push` past capacity drops the oldest item; `pop` takes the newest.
pub(crate) struct LifoQueue<T> {
    items: VecDeque<T>,
    cap: usize,
}

impl<T> LifoQueue<T> {
    pub(crate) fn new(cap: usize) -> Self {
        LifoQueue { items: VecDeque::new(), cap: cap.max(1) }
    }
    /// Returns the item dropped to make room, if any.
    pub(crate) fn push(&mut self, t: T) -> Option<T> {
        self.items.push_back(t);
        if self.items.len() > self.cap { self.items.pop_front() } else { None }
    }
    pub(crate) fn pop(&mut self) -> Option<T> {
        self.items.pop_back()
    }
}

type Job = Box<dyn FnOnce(bool) + Send>;
type Shared = Arc<(Mutex<LifoQueue<Job>>, Condvar)>;

const THREADS: usize = 2;
const QUEUE: usize = 256;

fn shared() -> &'static Shared {
    static POOL: OnceLock<Shared> = OnceLock::new();
    POOL.get_or_init(|| {
        let s: Shared = Arc::new((Mutex::new(LifoQueue::new(QUEUE)), Condvar::new()));
        for i in 0..THREADS {
            let s = s.clone();
            let _ = std::thread::Builder::new().name(format!("ek-image-{i}")).spawn(move || {
                #[cfg(windows)]
                crate::util::ensure_com(true);
                loop {
                    let job = {
                        let (lock, cv) = &*s;
                        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            if let Some(j) = q.pop() {
                                break j;
                            }
                            q = cv.wait(q).unwrap_or_else(|e| e.into_inner());
                        }
                    };
                    job(true);
                }
            });
        }
        s
    })
}

/// Run `job(true)` on one of the image threads (STA on Windows). If the queue overflows,
/// the oldest waiting job is called with `false` on the calling thread instead of running.
pub fn run_on_image_thread(job: impl FnOnce(bool) + Send + 'static) {
    let (lock, cv) = &**shared();
    let dropped = lock.lock().unwrap_or_else(|e| e.into_inner()).push(Box::new(job));
    cv.notify_one();
    if let Some(d) = dropped {
        d(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn lifo_drops_oldest() {
        let mut q = LifoQueue::new(2);
        assert_eq!(q.push(1), None);
        assert_eq!(q.push(2), None);
        assert_eq!(q.push(3), Some(1));
        assert_eq!(q.pop(), Some(3));
        assert_eq!(q.pop(), Some(2));
        assert_eq!(q.pop(), None);
    }

    #[test]
    fn jobs_run_on_named_worker_threads() {
        let (tx, rx) = mpsc::channel();
        run_on_image_thread(move |run| {
            let name = std::thread::current().name().map(str::to_string);
            let _ = tx.send((run, name));
        });
        let (run, name) = rx.recv_timeout(Duration::from_secs(5)).expect("job ran");
        assert!(run);
        assert!(name.unwrap_or_default().starts_with("ek-image-"));
    }
}
