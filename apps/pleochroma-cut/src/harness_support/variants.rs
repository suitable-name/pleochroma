//! Holds the render context of the newest window and counts the listings of the Variants view
//! (`ui-harness` only).
//!
//! A scenario holds the context while a comparison is asked for and then checks that the window
//! thread goes on: a lock taken on that thread waits for the hold to end.

use super::{REGISTERED, thread_gate::ThreadGate};
use std::{
    sync::{
        Arc, PoisonError, Weak,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::Duration,
};

/// How often the variants were asked for, over all windows of the process.
static LISTINGS: AtomicUsize = AtomicUsize::new(0);

/// Holds the completed read of a variant list before the worker hands it to the window.
pub static LIST_ANSWERS: ThreadGate = ThreadGate::new();

/// Counts one listing of the variants.
pub fn note_listing() {
    LISTINGS.fetch_add(1, Ordering::SeqCst);
}

/// How many listings of the variants were asked for so far.
#[must_use]
pub fn listings() -> usize {
    LISTINGS.load(Ordering::SeqCst)
}

/// The render context held by another thread; dropping it releases the context.
pub struct RenderContextHold {
    release: Option<mpsc::Sender<()>>,
    released: Arc<AtomicBool>,
    holder: Option<JoinHandle<()>>,
}

impl RenderContextHold {
    /// Whether the context is still held: `false` once the holder's limit ran out.
    #[must_use]
    pub fn still_held(&self) -> bool {
        !self.released.load(Ordering::SeqCst)
    }
}

impl Drop for RenderContextHold {
    fn drop(&mut self) {
        drop(self.release.take());
        if let Some(holder) = self.holder.take()
            && holder.join().is_err()
        {
            tracing::error!("The thread holding the render context panicked");
        }
    }
}

/// Holds the render context until the value is dropped, at the longest for `limit`. `None` without
/// a window or when the context is not free within `limit`. UI thread only.
#[must_use]
pub fn hold_render_context(limit: Duration) -> Option<RenderContextHold> {
    let render_ctx = REGISTERED.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|registered| registered.render_ctx.as_ref())
            .and_then(Weak::upgrade)
    })?;
    let released = Arc::new(AtomicBool::new(false));
    let released_by_holder = Arc::clone(&released);
    let (locked, held) = mpsc::channel();
    let (release, release_asked) = mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        let guard = render_ctx.lock().unwrap_or_else(PoisonError::into_inner);
        if locked.send(()).is_err() {
            return;
        }
        // Ends on the drop of the sender as well as on the limit.
        let _ = release_asked.recv_timeout(limit);
        released_by_holder.store(true, Ordering::SeqCst);
        drop(guard);
    });
    held.recv_timeout(limit).ok()?;
    Some(RenderContextHold {
        release: Some(release),
        released,
        holder: Some(holder),
    })
}
