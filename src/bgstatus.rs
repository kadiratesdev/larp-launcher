//! Off-thread status refresh: heavy filesystem checks (hashing, directory scans) never run on the
//! render thread. The UI keeps showing the last result and swaps in the new one when it arrives.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

static PENDING: AtomicUsize = AtomicUsize::new(0);

/// True while any background status job is running (the UI repaints shortly to pick the result up).
pub fn any_pending() -> bool {
    PENDING.load(Ordering::Relaxed) > 0
}

/// Run f on a worker thread and count it as pending until it returns.
pub fn spawn_tracked(f: impl FnOnce() + Send + 'static) {
    PENDING.fetch_add(1, Ordering::Relaxed);
    std::thread::spawn(move || {
        f();
        PENDING.fetch_sub(1, Ordering::Relaxed);
    });
}

pub struct Pending<T> {
    rx: Option<Receiver<T>>,
    redo: bool,
}

impl<T> Default for Pending<T> {
    fn default() -> Self {
        Pending { rx: None, redo: false }
    }
}

impl<T: Send + 'static> Pending<T> {
    /// The finished result, if the job is done.
    pub fn take(&mut self) -> Option<T> {
        let rx = self.rx.as_ref()?;
        match rx.try_recv() {
            Ok(v) => {
                self.rx = None;
                Some(v)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.rx = None;
                None
            }
        }
    }

    /// Should a new job start now? force = something changed, stale = the timer ran out.
    /// A forced request while a job runs is remembered and starts the next job right after it.
    pub fn want(&mut self, force: bool, stale: bool) -> bool {
        if self.rx.is_some() {
            if force {
                self.redo = true;
            }
            return false;
        }
        let go = force || stale || self.redo;
        self.redo = false;
        go
    }

    pub fn start(&mut self, f: impl FnOnce() -> T + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        spawn_tracked(move || {
            let _ = tx.send(f());
        });
    }
}
