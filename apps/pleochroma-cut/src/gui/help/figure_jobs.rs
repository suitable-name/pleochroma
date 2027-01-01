//! The help window's picture decoding, off the UI thread.
//!
//! Opening a chapter builds its page at once, with captions where pictures are still to
//! come. The pictures of the chapter are decoded on one worker (the newest chapter wins, an
//! older one is abandoned between two pictures, as is the running one when the window's
//! loader is dropped) and each is handed back as it is ready.

use super::figures::{self, Pixels};
use crate::gui::latest_worker::{LatestWorker, Turn};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

/// The pictures one chapter still needs.
struct FigureJob {
    chapter: usize,
    generation: u64,
    names: Vec<&'static str>,
}

/// The worker and the number of the newest request.
pub(super) struct FigureLoader {
    worker: LatestWorker<FigureJob>,
    newest: Arc<AtomicU64>,
    deliver: Arc<Delivery>,
}

/// What the worker reports for each picture: the chapter and request it was asked for, the
/// picture's table name and its pixels (`None` when it did not decode).
pub(super) type Delivery = dyn Fn(usize, u64, &'static str, Option<Pixels>) + Send + Sync;

impl FigureLoader {
    /// Starts the worker; `deliver` runs on it for each decoded picture.
    pub(super) fn spawn(
        deliver: impl Fn(usize, u64, &'static str, Option<Pixels>) + Send + Sync + 'static,
    ) -> Self {
        Self::spawn_with(deliver, figures::decode_named)
    }

    fn spawn_with(
        deliver: impl Fn(usize, u64, &'static str, Option<Pixels>) + Send + Sync + 'static,
        decode: impl Fn(&'static str) -> Option<Pixels> + Send + 'static,
    ) -> Self {
        let newest = Arc::new(AtomicU64::new(0));
        let worker_newest = Arc::clone(&newest);
        let failed_newest = Arc::clone(&newest);
        let deliver: Arc<Delivery> = Arc::new(deliver);
        let worker_deliver = Arc::clone(&deliver);
        let failed_deliver = Arc::clone(&deliver);
        let missing: Arc<Mutex<VecDeque<&'static str>>> = Arc::default();
        let failed_missing = Arc::clone(&missing);
        // A name leaves `missing` as it is handed over, so a panic reports only the rest.
        let delivered_from = Arc::clone(&missing);
        let tracked = move |chapter: usize,
                            generation: u64,
                            name: &'static str,
                            pixels: Option<Pixels>| {
            delivered_from
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pop_front();
            worker_deliver(chapter, generation, name, pixels);
        };
        let worker = LatestWorker::new(
            "help-figures",
            |job: &FigureJob| (job.chapter, job.generation),
            move |job: FigureJob, turn: &Turn| {
                *missing.lock().unwrap_or_else(PoisonError::into_inner) =
                    job.names.iter().copied().collect();
                run_job(
                    &job,
                    || worker_newest.load(Ordering::Acquire) != job.generation || turn.superseded(),
                    &decode,
                    &tracked,
                );
                missing
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clear();
            },
            move |(chapter, generation), _| {
                let names = std::mem::take(
                    &mut *failed_missing.lock().unwrap_or_else(PoisonError::into_inner),
                );
                deliver_missing(&failed_newest, chapter, generation, names, &*failed_deliver);
            },
        );
        Self { worker, newest, deliver }
    }

    /// Asks for the pictures `names` of `chapter`, replacing whatever was asked before.
    /// Returns the request number the deliveries will carry.
    pub(super) fn request(&self, chapter: usize, names: Vec<&'static str>) -> u64 {
        let generation = self.newest.fetch_add(1, Ordering::AcqRel) + 1;
        if !names.is_empty()
            && let Err(refused) = self.worker.submit(FigureJob {
                chapter,
                generation,
                names,
            })
        {
            tracing::warn!(error = %refused.error, "Could not start the help figure worker.");
            deliver_missing(&self.newest, chapter, generation, refused.request.names, &*self.deliver);
        }
        generation
    }

    /// Whether `generation` is still the newest request.
    pub(super) fn is_current(&self, generation: u64) -> bool {
        self.newest.load(Ordering::Acquire) == generation
    }
}

/// Decodes and delivers the pictures in order until `stopped` answers `true`.
fn run_job(
    job: &FigureJob,
    stopped: impl Fn() -> bool,
    decode: &dyn Fn(&'static str) -> Option<Pixels>,
    deliver: &Delivery,
) {
    for &name in &job.names {
        if stopped() {
            break;
        }
        let pixels = decode(name);
        if stopped() {
            break;
        }
        deliver(job.chapter, job.generation, name, pixels);
    }
}

fn deliver_missing(
    newest: &AtomicU64,
    chapter: usize,
    generation: u64,
    names: impl IntoIterator<Item = &'static str>,
    deliver: &Delivery,
) {
    for name in names {
        if newest.load(Ordering::Acquire) != generation {
            break;
        }
        deliver(chapter, generation, name, None);
    }
}

#[cfg(test)]
mod tests;
