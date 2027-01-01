//! Cancellable spectral frame dispatch and measured CPU/GPU work sharing.

use super::{
    super::pass_end::PassEnd,
    super::scanline::{
        render_frame_scanlines_cancellable, render_frame_scanlines_with_threads_cancellable,
    },
    BackendFrame, FrameOutputs, ViewportGpu,
    pacing::HybridPacing,
    waits_for_card,
};
#[cfg(feature = "render-bench")]
use super::{BenchmarkObservation, PhaseTimer};
use crate::{gui::thread_start::start_scoped, settings::model::LocalComputeTarget};
use pleochroma::renderer::gpu_backend::{
    GpuAccumulate, GpuRouteDecline, scene_decline_with_tray_mirror, scene_decline_with_tray_shadow,
};
use std::{
    hash::{DefaultHasher, Hash},
    sync::atomic::{AtomicBool, Ordering},
};

/// Decline reason: the thread that ran the GPU share panicked.
pub(super) const DECLINE_GPU_THREAD_PANICKED: &str = "The GPU render thread panicked";

/// Uncancellable form of [`accumulate_frame_samples_cancellable`] for the equivalence tests.
#[cfg(test)]
pub(in crate::bridge::render_thread) fn accumulate_frame_samples(
    backend: &mut ViewportGpu,
    frame: &BackendFrame<'_>,
    outputs: &mut FrameOutputs<'_>,
    hybrid: &mut HybridPacing,
    target: LocalComputeTarget,
) {
    accumulate_frame_samples_cancellable(
        backend,
        frame,
        outputs,
        hybrid,
        target,
        &AtomicBool::new(false),
    );
}

/// Adds exactly the requested sample range, or says that it was cancelled or that the scene
/// cannot be drawn.
///
/// `outputs.accum` is the pass's own radiance buffer, zeroed (`PassBudget::begin`): a failed
/// GPU attempt puts it back to that before the CPU traces the missing samples.
///
/// A cancelled GPU request never falls through to the CPU and never marks a healthy
/// device lost. CPU and guide cancellation may leave partial output; the render loop
/// discards that stale accumulation before reading the next camera snapshot.
pub(in crate::bridge::render_thread) fn accumulate_frame_samples_cancellable(
    backend: &mut ViewportGpu,
    frame: &BackendFrame<'_>,
    outputs: &mut FrameOutputs<'_>,
    hybrid: &mut HybridPacing,
    target: LocalComputeTarget,
    cancel: &AtomicBool,
) -> PassEnd {
    #[cfg(feature = "render-bench")]
    {
        backend.observation = BenchmarkObservation::default();
    }
    if cancel.load(Ordering::Relaxed) {
        return PassEnd::Cancelled;
    }
    hybrid.prepare_frame(frame);
    // The tray note is that of this frame only.
    backend.card.tray = None;
    if target == LocalComputeTarget::Cpu || backend.has_no_card() || !frame.routes_to_gpu() {
        // Nothing polls the preparation worker on this route, so its banner text would stay.
        backend.clear_preparing_status();
        #[cfg(feature = "render-bench")]
        if target != LocalComputeTarget::Cpu {
            let reason = if backend.has_no_card() {
                "Path GPU unavailable or disabled"
            } else {
                "Path scene is unsupported by GPU admission"
            };
            backend.observation.fallback(reason);
        }
        return cpu_frame(backend, frame, outputs, hybrid, cancel);
    }
    // The preparation worker acquires the device on first use. Until it is done, `backend.gpu`
    // is a disabled stand-in that supports neither the stone shadow nor the tray reflection, so
    // the tray checks below must come after it: checked first, a shadowed or mirrored scene
    // never starts the preparation and stays on the CPU for good.
    if waits_for_card(
        target == LocalComputeTarget::Gpu,
        backend.card.lost.is_some(),
    ) {
        if !backend.wait_preparation(frame, cancel) {
            return PassEnd::Cancelled;
        }
    } else if !backend.poll_preparation(frame) {
        // Compilation and recovery never block the first useful CPU image.
        return cpu_frame(backend, frame, outputs, hybrid, cancel);
    }
    // The first preparation may have found that there is no card.
    if backend.has_no_card() {
        return cpu_frame(backend, frame, outputs, hybrid, cancel);
    }
    // A device or pipeline that cannot run the tray variant of the megakernel traces a shadowed or
    // mirrored frame on the CPU, and says so.
    backend.card.tray = tray_decline(backend, frame);
    if backend.card.tray.is_some() {
        return cpu_frame(backend, frame, outputs, hybrid, cancel);
    }
    if target == LocalComputeTarget::CpuGpu {
        // Calibration runs on one bounded worker and never contributes samples to accumulation.
        hybrid.poll_calibration(frame, backend.shared_hdr.as_ref());
        if cancel.load(Ordering::Relaxed) {
            return PassEnd::Cancelled;
        }
        if let Some(gpu_share) = hybrid.gpu_share(frame.spp) {
            return hybrid_frame(backend, frame, outputs, hybrid, gpu_share, cancel);
        }
        if hybrid.prefer_cpu() {
            return cpu_frame(backend, frame, outputs, hybrid, cancel);
        }
    }
    let start = std::time::Instant::now();
    #[cfg(feature = "render-bench")]
    {
        backend.observation.route = "gpu";
    }
    match backend.try_accumulate_cancellable(frame, outputs, cancel) {
        GpuAccumulate::Done => {
            hybrid.observe_gpu_only(frame.spp, start.elapsed());
            PassEnd::Done(())
        }
        GpuAccumulate::Cancelled => PassEnd::Cancelled,
        GpuAccumulate::Declined(reason) => {
            tracing::debug!(reason, "GPU declined, the CPU renders this frame");
            cpu_frame(backend, frame, outputs, hybrid, cancel)
        }
        GpuAccumulate::Refused(error) => {
            tracing::warn!(%error, "GPU refused the frame, the CPU renders it");
            cpu_frame(backend, frame, outputs, hybrid, cancel)
        }
    }
}

/// The sentence for the stone shadow or tray reflection that the prepared card cannot trace,
/// `None` when it can, the frame has neither, or there is no card. The renderer is asked only
/// when the frame carries the feature, since that takes its lock.
fn tray_decline(backend: &ViewportGpu, frame: &BackendFrame<'_>) -> Option<&'static str> {
    if !backend.gpu.has_renderer() {
        return None;
    }
    let environment = frame.environment;
    if environment.tray_shadow().is_some()
        && scene_decline_with_tray_shadow(environment, backend.gpu.supports_tray_shadow())
            .is_some()
    {
        return Some(GpuRouteDecline::STONE_SHADOW_MESSAGE);
    }
    if environment.tray_mirror().is_some()
        && scene_decline_with_tray_mirror(environment, backend.gpu.supports_tray_mirror())
            .is_some()
    {
        return Some(GpuRouteDecline::TRAY_REFLECTION_MESSAGE);
    }
    None
}

fn cpu_frame(
    backend: &mut ViewportGpu,
    frame: &BackendFrame<'_>,
    outputs: &mut FrameOutputs<'_>,
    hybrid: &mut HybridPacing,
    cancel: &AtomicBool,
) -> PassEnd {
    #[cfg(feature = "render-bench")]
    let timer = PhaseTimer::start("path_cpu_radiance_and_guides", false);
    #[cfg(feature = "render-bench")]
    {
        backend.observation.route = "cpu";
    }
    let start = std::time::Instant::now();
    let (accum, guides) = outputs.split();
    let completed = render_frame_scanlines_cancellable(frame, (accum, Some(guides)), cancel);
    #[cfg(feature = "render-bench")]
    timer.finish(&mut backend.observation);
    backend.invalidate_guide_cache();
    let report = match completed {
        PassEnd::Done(report) => report,
        other => return other.map(|_| ()),
    };
    backend.note_cpu_range(report, (frame.sample_offset, frame.spp));
    HybridPacing::blend(&mut hybrid.cpu_rate, frame.spp, start.elapsed());
    PassEnd::Done(())
}

/// Both engines trace disjoint sample ranges. Only a complete pair is merged.
fn hybrid_frame(
    backend: &mut ViewportGpu,
    frame: &BackendFrame<'_>,
    outputs: &mut FrameOutputs<'_>,
    hybrid: &mut HybridPacing,
    gpu_share: u32,
    cancel: &AtomicBool,
) -> PassEnd {
    #[cfg(feature = "render-bench")]
    {
        backend.observation.route = "hybrid";
    }
    let cpu_share = frame.spp - gpu_share;
    hybrid.prepare_scratch(frame.width as usize * frame.height as usize);
    let cpu_threads = pleochroma::renderer::tonemap::live_cpu_budget::partition().0;
    #[cfg(feature = "render-bench")]
    let mut cpu_phase = None;
    let (gpu_result, cpu_done, cpu_time) = std::thread::scope(|scope| {
        let gpu_task = start_scoped("live-gpu-half", scope, || {
            let start = std::time::Instant::now();
            let gpu_frame = frame.share(0, gpu_share);
            let result = backend.try_accumulate_cancellable(&gpu_frame, outputs, cancel);
            (result, start.elapsed())
        });
        #[cfg(feature = "render-bench")]
        tracing::info!(target: "pleochroma_cut::render_bench", phase = "path_hybrid_cpu_radiance_and_guides", overlaps = true, "phase_begin");
        let start = std::time::Instant::now();
        let cpu_done = render_frame_scanlines_with_threads_cancellable(
            &frame.share(gpu_share, cpu_share),
            (&mut hybrid.cpu_scratch, None),
            cpu_threads,
            cancel,
        );
        let cpu_time = start.elapsed();
        #[cfg(feature = "render-bench")]
        {
            cpu_phase = Some(PhaseTimer::completed(
                "path_hybrid_cpu_radiance_and_guides",
                cpu_time,
                true,
            ));
        }
        let gpu_result = match gpu_task {
            Ok(task) => Some(task.join()),
            Err(error) => {
                tracing::warn!(
                    %error,
                    "no thread for the graphics card's half; the processor traces it"
                );
                None
            }
        };
        (gpu_result, cpu_done, cpu_time)
    });
    #[cfg(feature = "render-bench")]
    backend.observation.phases.extend(cpu_phase);
    let gpu = gpu_result.map(|joined| gpu_task_outcome(backend, outputs, joined, cpu_time));
    #[cfg(feature = "render-bench")]
    if !matches!(
        gpu,
        Some((GpuAccumulate::Done | GpuAccumulate::Cancelled, _))
    ) {
        backend.observation.route = "cpu";
    }
    if matches!(gpu, Some((GpuAccumulate::Cancelled, _))) || cancel.load(Ordering::Relaxed) {
        return PassEnd::Cancelled;
    }
    // The two halves only count together.
    let report = match cpu_done {
        PassEnd::Done(report) => report,
        other => return other.map(|_| ()),
    };
    backend.note_cpu_range(report, (frame.sample_offset + gpu_share, cpu_share));
    for (pixel, extra) in outputs.accum.iter_mut().zip(&hybrid.cpu_scratch) {
        *pixel += *extra;
    }
    match gpu {
        Some((GpuAccumulate::Done, gpu_time)) => {
            HybridPacing::blend(&mut hybrid.gpu_rate, gpu_share, gpu_time);
            HybridPacing::blend(&mut hybrid.cpu_rate, cpu_share, cpu_time);
            PassEnd::Done(())
        }
        Some(_) => {
            hybrid.gpu_dead = true;
            cpu_gpu_share(backend, frame, outputs, gpu_share, cancel)
        }
        // Nothing is wrong with the card: the next pass splits again.
        None => cpu_gpu_share(backend, frame, outputs, gpu_share, cancel),
    }
}

/// The GPU task's result of a hybrid frame. A task that panicked outside its own guarded pass
/// may have left the pass buffer half written: the buffer is zeroed, as the pass got it,
/// instead of the CPU range being added to the GPU's a second time; the GPU backend is
/// retired and the outcome is a decline.
pub(super) fn gpu_task_outcome(
    backend: &mut ViewportGpu,
    outputs: &mut FrameOutputs<'_>,
    gpu_result: std::thread::Result<(GpuAccumulate, std::time::Duration)>,
    cpu_time: std::time::Duration,
) -> (GpuAccumulate, std::time::Duration) {
    gpu_result.unwrap_or_else(|_| {
        outputs.accum.fill(glam::Vec3::ZERO);
        tracing::error!("GPU render thread panicked mid-frame; retiring the GPU backend");
        backend.retire();
        #[cfg(feature = "render-bench")]
        backend.note_benchmark_gpu_decline();
        (
            GpuAccumulate::Declined(DECLINE_GPU_THREAD_PANICKED),
            cpu_time,
        )
    })
}

/// Renders the sample range the GPU did not trace on the CPU. A declined or discarded GPU
/// pass leaves the buffer zeroed, as it got it, so only the missing range is rendered here;
/// the CPU share must not be duplicated.
fn cpu_gpu_share(
    backend: &mut ViewportGpu,
    frame: &BackendFrame<'_>,
    outputs: &mut FrameOutputs<'_>,
    gpu_share: u32,
    cancel: &AtomicBool,
) -> PassEnd {
    #[cfg(feature = "render-bench")]
    let timer = PhaseTimer::start("path_cpu_missing_gpu_sample_range", false);
    let (accum, guides) = outputs.split();
    let completed = render_frame_scanlines_cancellable(
        &frame.share(0, gpu_share),
        (accum, Some(guides)),
        cancel,
    );
    #[cfg(feature = "render-bench")]
    timer.finish(&mut backend.observation);
    backend.invalidate_guide_cache();
    completed.map(|report| backend.note_cpu_range(report, (frame.sample_offset, gpu_share)))
}

/// The part of a workload identity that every tracer shares: the picture size, the bounce
/// limit, the stone, the camera's distance and field of view, and the lighting without its
/// sky axis. It reads no material.
pub(in crate::bridge::render_thread) fn hash_workload_view(
    frame: &BackendFrame<'_>,
    hash: &mut DefaultHasher,
) {
    (frame.width, frame.height, frame.max_bounces).hash(hash);
    pleochroma::render_setup::hash_geometry(frame.stone()).hash(hash);
    // Illumination and camera coverage change path costs even for the same mesh.
    (frame.distance.to_bits(), frame.camera.fov_tan.to_bits()).hash(hash);
    match frame.environment {
        pleochroma::optics::raytracer::EnvironmentSource::Studio {
            preset,
            exposure,
            light_yaw,
            light_pitch,
            backdrop,
            surface_glare,
            head_shadow_deg,
            sky_axis: _,
            tray_shadow,
            tray_mirror,
        } => {
            if let Some(map) = tray_shadow {
                map.key().hash(hash);
            }
            // A mirror changes the path costs (floor bounces), so it is part of the workload. An
            // absent one hashes nothing.
            if let Some(mirror) = tray_mirror {
                [mirror.plane_y(), mirror.reflectance()]
                    .map(f32::to_bits)
                    .hash(hash);
            }
            format!("{preset:?}").hash(hash);
            [
                exposure,
                light_yaw,
                light_pitch,
                backdrop,
                surface_glare,
                head_shadow_deg,
            ]
            .map(f32::to_bits)
            .hash(hash);
        }
        pleochroma::optics::raytracer::EnvironmentSource::HdrMap { map, .. } => {
            std::ptr::from_ref(map).hash(hash);
        }
    }
}

#[cfg(test)]
mod tests;
