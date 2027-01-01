//! The thread that draws the History tab's pictures.
//!
//! One thread, one request at a time, so it never competes with the solver or the renderer
//! for more than one core. The UI thread never waits for it:
//!
//! - [`Worker::request`] only pushes a key on a short queue and wakes the thread;
//! - the thread takes the NEWEST request first (the rows on screen now, not the ones a fast
//!   scroll already left behind), works out the design at that step from the current
//!   [`RenderSnapshot`], solves and draws it;
//! - [`Worker::take_finished`] hands the finished pictures back, whenever the UI thread asks.
//!
//! The queue is bounded: past [`MAX_QUEUED`] the oldest request is dropped and reported
//! back as [`Outcome::Stale`], so its row simply asks again the next time it is shown.
//! A request whose design the current snapshot no longer holds (the history moved on) is
//! answered the same way instead of drawing the wrong design.

use super::{
    render::{NoPicture, Pixels, ThumbRenderer, render_step},
    thumbs::ThumbKey,
};
use crate::gui::thread_start::start_thread;
use pleochroma_editor::HistorySnapshot;
use std::{
    io,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
};

/// How many requests may wait for the thread. A little more than the rows that fit on a
/// screen, so a fast scroll overflows it only with rows long since scrolled away.
pub(super) const MAX_QUEUED: usize = 48;

/// The design and history a picture is worked out from.
pub(super) struct RenderSnapshot {
    /// The picture edge in physical pixels.
    edge_px: u32,
    session: HistorySnapshot,
}

impl RenderSnapshot {
    /// A snapshot of `session`, drawing at `edge_px`.
    #[must_use]
    pub(super) const fn new(edge_px: u32, session: HistorySnapshot) -> Self {
        Self { edge_px, session }
    }

    /// Where the design `key` names stands in this snapshot's history: `None` for another size,
    /// another document or a design the history does not hold.
    #[must_use]
    pub(super) fn position_of(&self, key: &ThumbKey) -> Option<usize> {
        if key.edge_px != self.edge_px {
            return None;
        }
        self.session.position_of(&key.design)
    }
}

/// How one request ended.
pub(super) enum Outcome {
    /// The picture.
    Ready(Pixels),
    /// There is no picture of the design at that step, and why.
    None(NoPicture),
    /// The request no longer matches the history; ask again if the row is still shown.
    Stale,
}

/// A finished request.
pub(super) struct Finished {
    pub(super) key: ThumbKey,
    pub(super) outcome: Outcome,
}

/// Requests waiting for the thread, newest last.
#[derive(Debug, Default)]
pub(super) struct WorkQueue {
    pending: Vec<ThumbKey>,
}

impl WorkQueue {
    /// Adds a request, unless the same one already waits. Beyond [`MAX_QUEUED`] the oldest
    /// request is dropped and returned.
    pub(super) fn push(&mut self, key: ThumbKey) -> Option<ThumbKey> {
        if self.pending.contains(&key) {
            return None;
        }
        self.pending.push(key);
        (self.pending.len() > MAX_QUEUED).then(|| self.pending.remove(0))
    }

    /// Takes the newest request.
    pub(super) fn pop_newest(&mut self) -> Option<ThumbKey> {
        self.pending.pop()
    }

    /// How many requests wait.
    #[cfg(test)]
    pub(super) const fn len(&self) -> usize {
        self.pending.len()
    }
}

/// Everything the UI thread and the worker thread share, behind one mutex. The worker holds
/// the mutex only for bookkeeping, never while it solves or draws.
#[derive(Default)]
struct State {
    queue: WorkQueue,
    snapshot: Option<Arc<RenderSnapshot>>,
    finished: Vec<Finished>,
    closed: bool,
}

struct Shared {
    state: Mutex<State>,
    /// Signalled when a request is queued or the worker is closed.
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Blocks until there is a request; `None` once the worker is closed.
    fn next_job(&self) -> Option<(ThumbKey, Option<Arc<RenderSnapshot>>)> {
        let mut state = self
            .wake
            .wait_while(self.lock(), |state| {
                state.queue.pending.is_empty() && !state.closed
            })
            .unwrap_or_else(PoisonError::into_inner);
        if state.closed {
            return None;
        }
        let key = state.queue.pop_newest()?;
        Some((key, state.snapshot.clone()))
    }

    fn finish(&self, finished: Finished) {
        self.lock().finished.push(finished);
    }
}

/// The handle the UI thread holds. Dropping it ends the thread once it finishes the request
/// it is on.
pub(super) struct Worker {
    shared: Arc<Shared>,
    /// The thread was started.
    running: bool,
}

impl Worker {
    /// A worker without a thread; the first [`Self::request`] starts it.
    #[must_use]
    pub(super) fn new() -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            wake: Condvar::new(),
        });
        Self {
            shared,
            running: false,
        }
    }

    /// Replaces the snapshot requests are worked out from.
    pub(super) fn set_snapshot(&self, snapshot: Arc<RenderSnapshot>) {
        self.shared.lock().snapshot = Some(snapshot);
    }

    /// Queues a picture, starting the thread when it does not run yet. Never blocks on the
    /// thread's work.
    ///
    /// # Errors
    ///
    /// The system refused the thread. Nothing is queued then, and the next request tries
    /// again.
    pub(super) fn request(&mut self, key: ThumbKey) -> io::Result<()> {
        if !self.running {
            let shared = Arc::clone(&self.shared);
            start_thread("history-thumbnails", move || run(&shared))?;
            self.running = true;
        }
        {
            let mut state = self.shared.lock();
            if let Some(dropped) = state.queue.push(key) {
                state.finished.push(Finished {
                    key: dropped,
                    outcome: Outcome::Stale,
                });
            }
        }
        self.shared.wake.notify_one();
        Ok(())
    }

    /// How many requests wait for the thread.
    #[cfg(test)]
    pub(super) fn queued(&self) -> usize {
        self.shared.lock().queue.len()
    }

    /// Takes every request the thread has finished since the last call.
    pub(super) fn take_finished(&self) -> Vec<Finished> {
        std::mem::take(&mut self.shared.lock().finished)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.wake.notify_all();
    }
}

/// The thread's loop.
fn run(shared: &Shared) {
    let mut renderer = ThumbRenderer::default();
    while let Some((key, snapshot)) = shared.next_job() {
        let outcome = answer(&mut renderer, snapshot.as_deref(), &key);
        shared.finish(Finished { key, outcome });
    }
}

/// Draws the picture `key` names from `snapshot`, or says why not.
///
/// A panic in the solver or the renderer is logged and answered as a fault, so one bad design
/// cannot silence the thread.
fn answer(
    renderer: &mut ThumbRenderer,
    snapshot: Option<&RenderSnapshot>,
    key: &ThumbKey,
) -> Outcome {
    let Some(snapshot) = snapshot else {
        return Outcome::Stale;
    };
    let Some(position) = snapshot.position_of(key) else {
        return Outcome::Stale;
    };
    match renderer
        .guarded(|renderer| render_step(renderer, &snapshot.session, position, key.edge_px))
    {
        Ok(pixels) => Outcome::Ready(pixels),
        Err(why) => Outcome::None(why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::Edit;
    use pleochroma_editor::{EditorSession, HistoryDesignId};
    use std::{
        thread,
        time::{Duration, Instant},
    };

    fn key(design: &HistoryDesignId) -> ThumbKey {
        ThumbKey {
            design: design.clone(),
            edge_px: 32,
        }
    }

    /// `count` different keys of one document.
    fn keys(count: usize) -> Vec<ThumbKey> {
        let mut session = EditorSession::fresh();
        for step in 1..count {
            session
                .apply(Edit::SetPreformYOffset {
                    y_offset: 0.05f64.mul_add(step as f64, 0.1),
                })
                .expect("edit must apply");
        }
        session.history_identities().iter().map(key).collect()
    }

    /// A session with two steps and a snapshot for it.
    fn two_step_snapshot() -> (EditorSession, Arc<RenderSnapshot>) {
        let mut session = EditorSession::fresh();
        for offset in [0.1, 0.2] {
            session
                .apply(Edit::SetPreformYOffset { y_offset: offset })
                .expect("edit must apply");
        }
        let snapshot = Arc::new(RenderSnapshot::new(32, session.history_snapshot()));
        (session, snapshot)
    }

    fn wait_for(worker: &Worker, count: usize) -> Vec<Finished> {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut all = Vec::new();
        while all.len() < count && Instant::now() < deadline {
            all.extend(worker.take_finished());
            thread::sleep(Duration::from_millis(5));
        }
        all
    }

    #[test]
    fn the_queue_hands_out_the_newest_request_first_and_ignores_duplicates() {
        let mut queue = WorkQueue::default();
        let keys = keys(3);
        for key in &keys {
            assert!(queue.push(key.clone()).is_none());
        }
        assert!(queue.push(keys[1].clone()).is_none());
        assert_eq!(queue.len(), 3);
        assert_eq!(queue.pop_newest(), Some(keys[2].clone()));
        assert_eq!(queue.pop_newest(), Some(keys[1].clone()));
        assert_eq!(queue.pop_newest(), Some(keys[0].clone()));
        assert_eq!(queue.pop_newest(), None);
    }

    #[test]
    fn an_overflowing_queue_drops_its_oldest_request() {
        let mut queue = WorkQueue::default();
        let keys = keys(MAX_QUEUED + 1);
        for key in &keys[..MAX_QUEUED] {
            assert!(queue.push(key.clone()).is_none());
        }
        assert_eq!(queue.push(keys[MAX_QUEUED].clone()), Some(keys[0].clone()));
        assert_eq!(queue.len(), MAX_QUEUED);
    }

    #[test]
    fn a_snapshot_places_a_request_by_its_design() {
        let (mut session, snapshot) = two_step_snapshot();
        let ids = session.history_identities();
        assert_eq!(snapshot.position_of(&key(&ids[0])), Some(0));
        assert_eq!(snapshot.position_of(&key(&ids[1])), Some(1));
        assert_eq!(snapshot.position_of(&key(&ids[2])), Some(2));

        let mut other_size = key(&ids[1]);
        other_size.edge_px = 64;
        assert_eq!(snapshot.position_of(&other_size), None);
        let other = EditorSession::fresh().history_identities();
        assert_eq!(snapshot.position_of(&key(&other[0])), None);

        session.jump_to(1).expect("jump must work");
        session
            .apply(Edit::SetPreformYOffset { y_offset: 0.9 })
            .expect("edit must apply");
        let replaced = RenderSnapshot::new(32, session.history_snapshot());
        assert_eq!(replaced.position_of(&key(&ids[2])), None);
    }

    #[test]
    fn the_thread_draws_requested_steps_and_stale_requests_are_answered_not_drawn() {
        let (session, snapshot) = two_step_snapshot();
        let ids = session.history_identities();
        let mut worker = Worker::new();
        worker.set_snapshot(snapshot);
        worker.request(key(&ids[2])).expect("the thread starts");
        let stale = key(&EditorSession::fresh().history_identities()[0]);
        worker.request(stale.clone()).expect("the thread starts");
        let finished = wait_for(&worker, 2);
        assert_eq!(finished.len(), 2, "both requests were answered");
        for done in finished {
            if done.key == stale {
                assert!(matches!(done.outcome, Outcome::Stale));
            } else {
                assert!(matches!(done.outcome, Outcome::Ready(ref pixels) if pixels.width() == 32));
            }
        }
    }

    #[test]
    fn a_request_without_any_snapshot_is_answered_stale() {
        let mut worker = Worker::new();
        worker
            .request(key(&EditorSession::fresh().history_identities()[0]))
            .expect("the thread starts");
        let finished = wait_for(&worker, 1);
        assert_eq!(finished.len(), 1);
        assert!(matches!(finished[0].outcome, Outcome::Stale));
    }
}
