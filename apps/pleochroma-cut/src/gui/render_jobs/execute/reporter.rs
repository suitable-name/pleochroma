//! The frame loop's progress, handed on to a job sink with the time left and the encode share.

use super::count_u32;
use crate::gui::{
    progress_eta::{EtaEstimator, PercentSteps},
    tilt::video_export::frames::{FrameProgress, FrameReporter},
};
use pleochroma_render_jobs::{JobProgress, JobSink, JobStage};
use std::time::Instant;

/// Forwards the frame loop's progress to a job sink.
pub(super) struct SinkReporter<'a> {
    pub(super) sink: &'a mut dyn JobSink,
    pub(super) eta: EtaEstimator,
    /// Frames on disk, including the ones that were there before this run.
    pub(super) frames_done: usize,
    /// This run's rendering work done as of the next saved frame
    /// (`frames::FrameReporter::work_done`): the time estimate follows it, since copied
    /// frames cost nothing.
    pub(super) work: Option<f64>,
    /// A frame of this run lost light to a failed field solve.
    pub(super) lost_light: bool,
    /// The encode is posted once for each whole percent.
    pub(super) percent: PercentSteps,
    /// The clock; a test hands in its own.
    pub(super) now: &'a dyn Fn() -> Instant,
}

impl<'a> SinkReporter<'a> {
    /// A reporter whose estimate counts from now: nothing of this run is done yet.
    pub(super) fn starting(
        sink: &'a mut dyn JobSink,
        frames_done: usize,
        now: &'a dyn Fn() -> Instant,
    ) -> Self {
        let mut eta = EtaEstimator::default();
        eta.observe(now(), 0.0);
        Self {
            sink,
            eta,
            frames_done,
            work: None,
            lost_light: false,
            percent: PercentSteps::default(),
            now,
        }
    }

    /// Says that `share` of the finished frames is encoded: every frame is done, so the bar is
    /// full, and the stage carries the share.
    pub(super) fn encode_progress(&mut self, share: f32) {
        let Some(share) = self.percent.step(share) else {
            return;
        };
        let done = count_u32(self.frames_done);
        self.sink.progress(&JobProgress {
            frames_done: done,
            frames_total: done,
            fraction: 1.0,
            eta_secs: None,
            stage: Some(JobStage::Encoding { fraction: share }),
            note: None,
        });
    }

    pub(super) fn report(
        &mut self,
        frames_done: usize,
        total: usize,
        fraction: f32,
        stage: Option<JobStage>,
        note: Option<String>,
    ) {
        let eta_secs = self.eta.eta((self.now)()).map(|left| left.as_secs_f64());
        self.sink.progress(&JobProgress {
            frames_done: count_u32(frames_done),
            frames_total: count_u32(total),
            fraction,
            eta_secs,
            stage,
            note,
        });
    }
}

impl FrameReporter for SinkReporter<'_> {
    fn frame_progress(&mut self, progress: FrameProgress) {
        self.lost_light |= progress.lost_light;
        let total = progress.total;
        let overall = (self.frames_done as f32 + progress.fraction) / total.max(1) as f32;
        self.report(
            self.frames_done,
            total,
            overall,
            progress.stage,
            progress.note,
        );
    }

    fn frame_saved(&mut self, _index: usize, frames_done: usize, total: usize, _secs: f32) {
        self.frames_done = frames_done;
        let by_count = frames_done as f64 / total.max(1) as f64;
        let work = self.work.take().unwrap_or(by_count);
        self.eta.observe((self.now)(), work);
        self.report(
            frames_done,
            total,
            frames_done as f32 / total.max(1) as f32,
            None,
            None,
        );
        self.sink
            .frame_finished(count_u32(frames_done), count_u32(total));
    }

    fn work_done(&mut self, fraction: f64) {
        self.work = Some(fraction);
    }
}
