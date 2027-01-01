//! The GPU stand-in of the hybrid tests: it traces its share on the CPU, declines it or reports a
//! cancellation, so the split and the calibration probe run without an adapter.

use super::split::{GpuShare, GpuShareRange};
use crate::render_core::{SampleSpan, prepared::with_unpooled_kit, trace_prepared_timed};
use glam::Vec3;
use pleochroma::{optics::raytracer::FrameSolveReport, renderer::gpu_backend::GpuAccumulate};
use pleochroma_net::SceneState;
use std::{
    sync::{Mutex, atomic::AtomicBool},
    time::Duration,
};

/// How the [`CpuTwin`] answers its share.
#[derive(Clone, Copy)]
pub(super) enum Twin {
    Traces,
    Declines,
    Cancels,
}

/// A GPU stand-in that traces its share on the CPU (ignoring `cancel`), declines it or reports a
/// cancellation.
pub(super) struct CpuTwin<'a> {
    pub(super) scene: &'a SceneState,
    pub(super) mode: Twin,
}

/// A GPU stand-in that adds given frames, one per sample from `first_sample` on, and states the
/// times the calibration probe reads, so the probe's sums and split are fixed by the test.
pub struct FixedGpu {
    pub first_sample: u32,
    /// The frame added for sample `first_sample + index`.
    pub frames: [Vec<Vec3>; 2],
    /// The probe's `(GPU, CPU)` times; `None` keeps the measured ones.
    pub times: Option<(Duration, Duration)>,
    /// What sample `first_sample + index` loses to failed crystal boundary solves.
    pub lost: [FrameSolveReport; 2],
}

impl GpuShare for FixedGpu {
    fn accumulate(
        &self,
        share: GpuShareRange<'_, '_, '_>,
        out: &mut [Vec3],
        _cancel: &AtomicBool,
        lost: &mut FrameSolveReport,
    ) -> GpuAccumulate {
        for sample in share.first_sample..share.first_sample + share.samples {
            lost.merge(self.lost[(sample - self.first_sample) as usize].clone());
            let frame = &self.frames[(sample - self.first_sample) as usize];
            for (sum, value) in out.iter_mut().zip(frame) {
                *sum += *value;
            }
        }
        GpuAccumulate::Done
    }

    fn probe_times(&self, measured: Duration) -> (Duration, Option<Duration>) {
        self.times
            .map_or((measured, None), |(gpu, cpu)| (gpu, Some(cpu)))
    }
}

impl GpuShare for CpuTwin<'_> {
    fn accumulate(
        &self,
        share: GpuShareRange<'_, '_, '_>,
        out: &mut [Vec3],
        _cancel: &AtomicBool,
        lost: &mut FrameSolveReport,
    ) -> GpuAccumulate {
        match self.mode {
            Twin::Declines => GpuAccumulate::Declined("test: the twin declines"),
            Twin::Cancels => GpuAccumulate::Cancelled,
            Twin::Traces => {
                let never = AtomicBool::new(false);
                let collected = Mutex::new(FrameSolveReport::default());
                let done = with_unpooled_kit(self.scene, None, |kit| {
                    trace_prepared_timed(
                        &kit.reporting(&collected),
                        SampleSpan::new(share.first_sample, share.samples),
                        1,
                        share.scene.camera,
                        share.scene.environment,
                        out,
                        &never,
                    )
                    .done
                })
                .expect("the test scene's material must prepare");
                if done {
                    lost.merge(crate::blocks::lock::into_inner(collected));
                    GpuAccumulate::Done
                } else {
                    GpuAccumulate::Cancelled
                }
            }
        }
    }
}
