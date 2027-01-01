//! A prepared pass either starts a new frame or extends a synchronous prefix.
//! Streamed passes use a private fresh frame because the emitter can swap its own
//! buffer at any time.

use super::{
    DECLINE_SCENE_ON_CPU, SampleSpan, TraceOutcome, prepared, scene_camera, scene_uses_gpu,
    trace_path_timed, whitted,
};
use crate::assets::TrayRef;
use glam::Vec3;
use pleochroma::{
    optics::raytracer::FrameSolveReport,
    renderer::gpu_backend::{GpuAccumulate, GpuBackend, GpuPass},
};
use std::sync::atomic::AtomicBool;

pub enum Frame<'a> {
    Fresh(&'a mut [Vec3]),
    Prefix {
        sum: &'a mut [Vec3],
        filter: &'a mut dyn FnMut(&mut [Vec3]),
    },
}

impl Frame<'_> {
    fn gpu(
        &mut self,
        gpu: &GpuBackend,
        pass: GpuPass<'_>,
        cancel: &AtomicBool,
        lost: &mut FrameSolveReport,
    ) -> GpuAccumulate {
        let outcome = match self {
            Self::Fresh(buffer) => {
                gpu.try_accumulate_geom_surface_cancellable(pass, buffer, cancel, lost)
            }
            Self::Prefix { sum, filter } => {
                gpu.try_accumulate_filtered(pass, sum, cancel, filter, lost)
            }
        };
        #[cfg(test)]
        if matches!(outcome, GpuAccumulate::Done) {
            record_target(self.buffer());
        }
        outcome
    }

    pub(super) const fn buffer(&self) -> &[Vec3] {
        match self {
            Self::Fresh(buffer) => buffer,
            Self::Prefix { sum, .. } => sum,
        }
    }

    pub(super) fn cancel(&mut self) {
        if let Self::Fresh(buffer) = self {
            buffer.fill(Vec3::ZERO);
        }
    }
}

/// [`super::trace_samples_with_gpu_into`] over a [`prepared::CpuKit`] built once by the caller
/// ([`prepared::with_cpu_kit`]), for a loop of sub-batches of one request: the surfaces,
/// finishes, material, plane table, zone kernels and CPU threads are not rebuilt for each of
/// them.
pub fn trace_samples_with_gpu_prepared(
    gpu: &GpuBackend,
    prep: &prepared::CpuKit<'_>,
    (first_sample, samples): (u32, u32),
    threads: usize,
    cancel: &AtomicBool,
    mut frame: Frame<'_>,
    tray: TrayRef<'_>,
) -> TraceOutcome {
    let scene = prep.scene();
    if scene.engine.is_ray() {
        return whitted::trace_frame_counted(
            scene,
            tray,
            (first_sample, samples),
            (threads, gpu.adapter_label().is_some()),
            cancel,
            frame,
            prep.rows(),
        );
    }
    let width = scene.width;
    let height = scene.height;
    if samples == 0 || width == 0 || height == 0 {
        return TraceOutcome::Done;
    }

    let camera = match scene_camera(scene) {
        Ok(camera) => camera,
        Err(error) => {
            return TraceOutcome::Refused(format!("the scene's camera is not valid: {error}"));
        }
    };
    // The studio rig, or the HDR map the request path resolved -- see
    // `crate::assets::resolved_hdr_map`.
    let hdr_map = crate::assets::resolved_hdr_map(scene);
    let environment = crate::assets::environment_for(scene, hdr_map.as_deref(), tray, &camera);

    // The frosting as `resolve_facet_finishes` expands it. The CPU fallback resolves the same
    // finishes, so a GPU decline cannot change the polish. Scenes the GPU cannot trace
    // (fluorescence, a UV lamp, too many tools) go to the CPU below. Concave tools go to the
    // GPU with the scene (`scene.tools`).
    let gpu_scene = prep.gpu_scene(&camera, environment);
    let mut gpu_lost = FrameSolveReport::default();
    let outcome = if scene_uses_gpu(scene, gpu) {
        // The facet surfaces, machine and abraded edge travel with the GPU request.
        frame.gpu(
            gpu,
            GpuPass {
                scene: &gpu_scene,
                tools: &scene.tools,
                surface: &prep.surface_scene(),
                sample_offset: first_sample,
                spp: samples,
            },
            cancel,
            &mut gpu_lost,
        )
    } else {
        GpuAccumulate::Declined(DECLINE_SCENE_ON_CPU)
    };
    match outcome {
        GpuAccumulate::Done => {
            prep.add_gpu_lost(gpu_lost);
            note_gpu_readback("path", scene, (first_sample, samples));
            return TraceOutcome::Done;
        }
        GpuAccumulate::Cancelled => return TraceOutcome::Cancelled,
        GpuAccumulate::Declined(reason) => {
            tracing::debug!(reason, "GPU declined, the CPU renders this request");
        }
        GpuAccumulate::Refused(error) => {
            tracing::warn!(%error, "GPU refused the request, the CPU renders it");
        }
    }

    // On decline the GPU has committed nothing. Fall back with the original target.
    let traced = trace_path_timed(
        prep,
        SampleSpan::new(first_sample, samples),
        threads,
        &camera,
        environment,
        frame,
        cancel,
    );
    if traced.done {
        TraceOutcome::Done
    } else {
        TraceOutcome::Cancelled
    }
}

/// Report a nonempty GPU pass after its readback has been committed to the caller's sums.
pub(super) fn note_gpu_readback(
    engine: &str,
    scene: &pleochroma_net::SceneState,
    (first, count): (u32, u32),
) {
    let (width, height) = (scene.width, scene.height);
    tracing::debug!(
        "Worker GPU readback complete: engine={engine} width={width} height={height} first={first} count={count}"
    );
}

#[cfg(test)]
thread_local! {
    static TARGETS: std::cell::RefCell<Option<Vec<usize>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) fn record_target(buffer: &[Vec3]) {
    TARGETS.with_borrow_mut(|seen| {
        if let Some(targets) = seen {
            targets.push(buffer.as_ptr() as usize);
        }
    });
}

#[cfg(test)]
pub fn dispatch_targets<T>(trace: impl FnOnce() -> T) -> (T, Vec<usize>) {
    TARGETS.set(Some(Vec::new()));
    let result = trace();
    (result, TARGETS.take().unwrap())
}
