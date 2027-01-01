//! GPU preparations: their times for Render Details, and giving up one that does not end.

use std::sync::atomic::Ordering;

use pleochroma::diag;

use super::{Shared, relock};
use crate::{render::RenderStatus, viewport::render_view::PreparationTime};

/// What Render Details needs to know about the latest GPU preparation.
#[derive(Default)]
pub(super) struct PrepTrack {
    /// `process_ms()` when a preparing status was first seen, while one is on.
    began_ms: Option<u64>,
    /// The step, and its counts, seen last while preparing.
    last_step: Option<(diag::PrepareStep, u32, u32)>,
    /// The preparation that ended, or was abandoned.
    last: Option<PreparationTime>,
}

impl Shared {
    /// Notes that the `render-aux` queue entered a scene preparation. Returns the token the
    /// matching [`Self::end_aux_prepare`] must present.
    pub(in crate::render) fn begin_aux_prepare(&self) -> u64 {
        let token = self.aux_token.load(Ordering::Acquire);
        self.aux_preparing.store(true, Ordering::Release);
        token
    }

    /// Notes that the preparation of `token` ended. An abandoned preparation that ends late
    /// presents an old token and changes nothing.
    pub(in crate::render) fn end_aux_prepare(&self, token: u64) {
        if self.aux_token.load(Ordering::Acquire) == token {
            self.aux_preparing.store(false, Ordering::Release);
        }
    }

    /// Whether the `render-aux` queue is inside a scene preparation.
    #[cfg(test)]
    pub(in crate::render) fn aux_preparing(&self) -> bool {
        self.aux_preparing.load(Ordering::Acquire)
    }

    /// Gives up the scene preparation in flight: its token is void from now on. Returns
    /// whether there was one.
    pub(in crate::render) fn abandon_aux_prepare(&self) -> bool {
        let was = self.aux_preparing.swap(false, Ordering::AcqRel);
        if was {
            self.aux_token.fetch_add(1, Ordering::AcqRel);
        }
        was
    }

    /// The render thread indexes that are inside a GPU trace now.
    pub(in crate::render) fn gpu_workers(&self) -> Vec<usize> {
        self.worker_gpu
            .iter()
            .enumerate()
            .filter(|(_, busy)| busy.load(Ordering::Acquire))
            .map(|(index, _)| index)
            .collect()
    }

    /// Marks thread `index` as inside (or out of) a GPU trace, if `generation` still owns it.
    pub(in crate::render) fn set_worker_gpu(&self, index: usize, generation: u64, busy: bool) {
        if self.worker_generation(index) == generation
            && let Some(flag) = self.worker_gpu.get(index)
        {
            flag.store(busy, Ordering::Release);
        }
    }

    /// The generation of the thread that owns render thread `index` (0 for the first).
    pub(in crate::render) fn worker_generation(&self, index: usize) -> u64 {
        self.worker_generation
            .get(index)
            .map_or(0, |generation| generation.load(Ordering::Acquire))
    }

    /// Gives render thread `index` to a new thread: the old one leaves its loop when its
    /// trace ends. Returns the new generation.
    pub(in crate::render) fn supersede_worker(&self, index: usize) -> u64 {
        if let Some(flag) = self.worker_gpu.get(index) {
            flag.store(false, Ordering::Release);
        }
        self.worker_generation.get(index).map_or(0, |generation| {
            generation.fetch_add(1, Ordering::AcqRel) + 1
        })
    }

    /// Notes what `status` says about a preparation: when it began, and its time once it
    /// ended. The UI's polling of the status is what drives it, so the time is as exact as
    /// the poll interval.
    pub(super) fn track_preparation(&self, status: &RenderStatus) {
        let now = diag::process_ms();
        let mut track = relock(&self.preparation);
        if let RenderStatus::Preparing {
            step, done, total, ..
        } = status
        {
            track.began_ms.get_or_insert(now);
            track.last_step = Some((*step, *done, *total));
        } else if let Some(began) = track.began_ms.take() {
            track.last_step = None;
            track.last = Some(PreparationTime {
                seconds: u32::try_from(now.saturating_sub(began) / 1000).unwrap_or(u32::MAX),
                stopped_in: None,
            });
        }
    }

    /// Records that the preparation in flight was abandoned, with the step it stopped in.
    pub(in crate::render) fn note_preparation_abandoned(&self) {
        let now = diag::process_ms();
        let progress = diag::prepare_progress();
        let mut track = relock(&self.preparation);
        let began = track.began_ms.take().unwrap_or(progress.start_ms);
        let stopped_in = track.last_step.take().or_else(|| {
            (progress.step != diag::PrepareStep::Idle).then_some((
                progress.step,
                progress.done,
                progress.total,
            ))
        });
        track.last = Some(PreparationTime {
            seconds: u32::try_from(now.saturating_sub(began) / 1000).unwrap_or(u32::MAX),
            stopped_in,
        });
    }

    /// The latest preparation that ended or was abandoned.
    pub(in crate::render) fn last_preparation(&self) -> Option<PreparationTime> {
        relock(&self.preparation).last.clone()
    }
}

/// The status of a GPU step in flight: its step, counts and whole seconds so far.
pub(super) fn preparing_status(progress: &diag::PrepareProgress) -> RenderStatus {
    let elapsed_ms = diag::process_ms().saturating_sub(progress.start_ms);
    RenderStatus::Preparing {
        step: progress.step,
        done: progress.done,
        total: progress.total,
        elapsed_s: u32::try_from(elapsed_ms / 1000).unwrap_or(u32::MAX),
    }
}
