//! The worker that runs the denoise passes of the remote picture.
//!
//! One [`LatestWorker`] owns the denoiser and its buffers, so at most one pass runs at a time
//! and the newest request wins. A newer request ends the running pass through the worker's
//! flag, so the new picture does not wait for the old one; a picture that goes without a
//! successor (a drag, a discarded lane, denoising switched off) is cancelled. The buffers,
//! several hundred megabytes at 4K, stay only while the next pass is certain: between two
//! passes of a picture that still gets samples.

use super::{
    compositing::{AccumSnapshot, render_merged_frame},
    generation::{PendingDenoiseGeneration, PictureId},
};
use crate::{
    bridge::{
        frame_cache::guide_pass::GuideBuffers,
        pixel_buffer::{Pixels, shared_pixels},
        render_thread::DenoiseScratch,
        sample_cursor::SumsCopy,
    },
    gui::latest_worker::{LatestWorker, Turn},
};
use glam::Vec3;
use pleochroma::renderer::denoise::AtrousDenoiser;
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

/// Everything one pass needs on the worker thread, owned rather than borrowed since the pass
/// outlives the redraw that asked for it.
pub(super) struct DenoiseGenerationJob {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) samples_done: u32,
    /// No more samples come for this picture.
    pub(super) last: bool,
    pub(super) buffer: SumsCopy,
    /// A test holds the pass in flight: it starts once the sender is dropped.
    #[cfg(test)]
    pub(super) hold: Option<std::sync::mpsc::Receiver<()>>,
    pub(super) guides: Arc<GuideBuffers>,
}

/// Runs the denoise passes of the remote picture: one at a time, the newest first.
pub(super) struct DenoiseWorker {
    worker: LatestWorker<Pass>,
    buffers: Arc<KeptBuffers>,
}

/// One request: the job, the slot its picture goes to and what to tell once it is there.
struct Pass {
    job: DenoiseGenerationJob,
    result: Arc<Mutex<Option<Pixels>>>,
    on_ready: Box<dyn FnOnce() + Send>,
}

/// The denoiser and its scratch buffers.
#[derive(Default)]
struct PassBuffers {
    denoiser: AtrousDenoiser,
    averaged: Vec<Vec3>,
    filtered: Vec<Vec3>,
}

/// The buffers between two passes of one picture; empty while no further pass is expected.
#[derive(Default)]
struct KeptBuffers(Mutex<PassBuffers>);

impl KeptBuffers {
    /// Takes what is kept and leaves empty buffers.
    fn take(&self) -> PassBuffers {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Keeps `buffers` for the next pass, unless this was the `last` one of its picture or the
    /// pass was cancelled. The flag is read under the lock.
    fn put_back(&self, buffers: PassBuffers, cancel: &AtomicBool, last: bool) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !last && !cancel.load(Ordering::Relaxed) {
            *kept = buffers;
        }
    }

    /// Frees what is kept.
    fn clear(&self) {
        drop(self.take());
    }
}

impl DenoiseWorker {
    /// A worker whose thread starts with the first pass.
    pub(super) fn new() -> Self {
        let buffers = Arc::new(KeptBuffers::default());
        let kept = Arc::clone(&buffers);
        let worker = LatestWorker::new(
            "remote-denoise",
            |_: &Pass| (),
            move |pass: Pass, turn: &Turn| run_pass(pass, turn.flag(), &kept),
            |(), _: &str| {
                // Nothing to answer: the panic is logged, and the pending pass stays, so the
                // redraw does not start the same pass again and again.
            },
        );
        Self { worker, buffers }
    }

    /// Asks for one pass over `job` for `picture`. It replaces a waiting pass and ends a running
    /// one. `on_ready` runs on the worker thread right after the result is stored.
    ///
    /// # Errors
    ///
    /// The operating system refused the worker thread.
    pub(super) fn start(
        &self,
        picture: PictureId,
        job: DenoiseGenerationJob,
        on_ready: impl FnOnce() + Send + 'static,
    ) -> std::io::Result<PendingDenoiseGeneration> {
        let result = Arc::new(Mutex::new(None));
        let samples = job.samples_done;
        let pass = Pass {
            job,
            result: Arc::clone(&result),
            on_ready: Box::new(on_ready),
        };
        self.worker.submit(pass).map_err(|refused| refused.error)?;
        Ok(PendingDenoiseGeneration {
            picture,
            samples,
            result,
        })
    }

    /// Ends the running pass, drops the waiting one and frees the kept buffers.
    pub(super) fn cancel(&self) {
        // In this order: a pass that ends in between either sees the raised flag under the lock
        // or has its buffers cleared after it.
        drop(self.worker.cancel());
        self.buffers.clear();
    }
}

/// Runs one pass on the worker thread. A cancelled pass stores nothing and tells nobody.
fn run_pass(pass: Pass, cancel: &AtomicBool, kept: &KeptBuffers) {
    let Pass {
        job,
        result,
        on_ready,
    } = pass;
    // Taken at the start, so that a panic leaves empty buffers behind.
    let mut buffers = kept.take();
    #[cfg(test)]
    if let Some(hold) = &job.hold {
        // Returns when the test drops its sender.
        let _ = hold.recv();
    }
    let last = job.last;
    let (width, height) = (job.width, job.height);
    let bytes = merged_bytes(job, &mut buffers, cancel);
    kept.put_back(buffers, cancel, last);
    // Made here, so that the window thread only shows it.
    let Some(pixels) = bytes.and_then(|bytes| shared_pixels(&bytes, width, height)) else {
        return;
    };
    *result.lock().unwrap_or_else(PoisonError::into_inner) = Some(pixels);
    on_ready();
}

/// The denoised bytes of `job`, `None` when cancelled. The job, with its copy of the sums and
/// its guides, is gone when this returns, so a redraw that follows finds only one copy.
fn merged_bytes(
    job: DenoiseGenerationJob,
    buffers: &mut PassBuffers,
    cancel: &AtomicBool,
) -> Option<Vec<u8>> {
    let DenoiseGenerationJob {
        width,
        height,
        samples_done,
        buffer,
        guides,
        ..
    } = job;
    render_merged_frame(
        AccumSnapshot {
            width,
            height,
            samples_done,
            buffer: &buffer,
        },
        &guides,
        &mut DenoiseScratch {
            denoiser: &mut buffers.denoiser,
            avg_color_buf: &mut buffers.averaged,
            filtered_buf: &mut buffers.filtered,
        },
        cancel,
    )
}

/// A job of 6 x 5 pixels and 4 samples over `buffer`, for the tests of the orchestrator.
#[cfg(test)]
pub(super) fn sample_job(
    buffer: SumsCopy,
    hold: Option<std::sync::mpsc::Receiver<()>>,
) -> DenoiseGenerationJob {
    let planes = pleochroma::geometry::cuts::StandardGemCuts::standard_round_brilliant();
    let camera = pleochroma::optics::raytracer::Camera::new(
        0.60,
        0.45,
        2.4,
        pleochroma::optics::raytracer::DEFAULT_FOV_DEG,
    )
    .expect("a fixed pose is a valid camera");
    DenoiseGenerationJob {
        width: 6,
        height: 5,
        samples_done: 4,
        last: false,
        buffer,
        hold,
        guides: Arc::new(crate::bridge::frame_cache::guide_pass::generate_guide_buffers(
            6, 5, &camera, &planes,
        )),
    }
}

#[cfg(test)]
mod tests;
