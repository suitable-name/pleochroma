//! A bounded CPU-rate probe, run on its own thread.
use super::{BackendFrame, owned_frame::OwnedFrame};
use crate::gui::thread_start::start_thread;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

pub(super) struct Calibration {
    task: Option<JoinHandle<Option<(u64, f64)>>>,
    cancel: Arc<AtomicBool>,
}
impl Calibration {
    pub(super) fn start(
        key: u64,
        frame: &BackendFrame<'_>,
        shared_hdr: Option<&Arc<pleochroma::renderer::env_map::EnvironmentMap>>,
    ) -> Self {
        let owned = OwnedFrame::new(frame, shared_hdr);
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let task = start_thread("cpu-calibration", move || {
            let _lease = pleochroma::renderer::tonemap::live_cpu_budget::single_core_lease();
            let _trace_lease = pleochroma::renderer::tonemap::live_cpu_budget::trace_lease();
            super::super::scanline::measure_cpu_rate(&owned.as_frame(), &worker_cancel)
                .map(|rate| (key, rate))
        });
        // Refused, the probe counts as finished without a rate, so a later poll starts another.
        let task = task
            .inspect_err(|error| {
                tracing::warn!("the CPU rate could not be measured: no worker thread ({error})");
            })
            .ok();
        Self { task, cancel }
    }
    pub(super) fn finished(&self) -> bool {
        self.task.as_ref().is_none_or(JoinHandle::is_finished)
    }
    pub(super) fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }
    pub(super) fn finish(mut self) -> Option<(u64, f64)> {
        self.task.take()?.join().ok().flatten()
    }
}

impl Drop for Calibration {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::{super::status_tests::frame, *};
    use crate::harness_support::refuse_next_thread;
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        optics::{
            materials::GemMaterial,
            raytracer::{Camera, DEFAULT_FOV_DEG},
        },
    };

    #[test]
    fn a_refused_calibration_counts_as_finished_and_the_next_one_starts() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let camera =
            Camera::new(0.0, 0.0, 5.0, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
        let frame = frame(&camera, &planes, &material, 8, 1);

        let fault = refuse_next_thread("cpu-calibration");
        let refused = Calibration::start(1, &frame, None);
        assert!(fault.reached());
        assert!(refused.finished());
        assert!(refused.finish().is_none());

        assert!(Calibration::start(1, &frame, None).task.is_some());
    }
}
