//! Holds the design library of the newest window, and records who reads it for a Save
//! (`ui-harness` only).
//!
//! A scenario holds the library while it saves or exports and then checks that the window thread
//! goes on: a vault read on that thread waits for the hold to end.

use super::REGISTERED;
use std::{
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread::{JoinHandle, ThreadId},
    time::Duration,
};

/// The threads that started a Save preparation's vault read, in order.
static PREPARATION_THREADS: Mutex<Vec<ThreadId>> = Mutex::new(Vec::new());

/// The design library held by another thread; dropping it releases the library.
pub struct DesignLibraryHold {
    release: Option<mpsc::Sender<()>>,
    released: Arc<AtomicBool>,
    holder: Option<JoinHandle<()>>,
}

impl DesignLibraryHold {
    /// Whether the library is still held: `false` once the holder's limit ran out.
    #[must_use]
    pub fn still_held(&self) -> bool {
        !self.released.load(Ordering::SeqCst)
    }
}

impl Drop for DesignLibraryHold {
    fn drop(&mut self) {
        drop(self.release.take());
        if let Some(holder) = self.holder.take()
            && holder.join().is_err()
        {
            tracing::error!("The thread holding the design library panicked");
        }
    }
}

/// Holds the design library until the returned value is dropped, at the longest for `limit` (so a
/// read on the window thread ends in a failed check instead of a hang).
///
/// `None` without a window or when the library is not free within `limit`. UI thread only.
#[must_use]
pub fn hold_design_library(limit: Duration) -> Option<DesignLibraryHold> {
    let db = REGISTERED.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|registered| Weak::upgrade(&registered.database))
    })?;
    let released = Arc::new(AtomicBool::new(false));
    let released_by_holder = Arc::clone(&released);
    let (locked, held) = mpsc::channel();
    let (release, release_asked) = mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        let guard = db.lock().unwrap_or_else(PoisonError::into_inner);
        if locked.send(()).is_err() {
            return;
        }
        // Ends on the drop of the sender as well as on the limit.
        let _ = release_asked.recv_timeout(limit);
        released_by_holder.store(true, Ordering::SeqCst);
        drop(guard);
    });
    held.recv_timeout(limit).ok()?;
    Some(DesignLibraryHold {
        release: Some(release),
        released,
        holder: Some(holder),
    })
}

/// The vault reads the exports' workers started since the process began.
static EXPORT_READS: AtomicUsize = AtomicUsize::new(0);

/// Called by an export's worker right before it reads the vault under the library's lock.
pub fn note_export_vault_read() {
    EXPORT_READS.fetch_add(1, Ordering::SeqCst);
}

/// How many vault reads of export workers started since the process began.
#[must_use]
pub fn export_vault_reads() -> usize {
    EXPORT_READS.load(Ordering::SeqCst)
}

/// Called by the Save preparation right before it reads the vault.
pub fn note_save_preparation_reading() {
    PREPARATION_THREADS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(std::thread::current().id());
}

/// The threads of every Save preparation that reached its vault read since the process began.
#[must_use]
pub fn save_preparation_threads() -> Vec<ThreadId> {
    PREPARATION_THREADS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}
