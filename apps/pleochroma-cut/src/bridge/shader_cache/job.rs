//! The job that builds the cache.
//!
//! Every kernel the live view does not need compiles off the viewport's device, so it never holds
//! the live render: every material type of the catalog (`catalogue_steps`), with and without the
//! tray, with every kernel family. The job's own second device is the lane of
//! `fill_disk_cache_in_parallel`, which adds helper devices on their own threads
//! (`compile_threads`) to compile several steps at once.
//! These only fill the disk cache, from which the viewport's device loads them when it needs
//! them. A device without a disk cache (anything but Vulkan with the folder `main` sets) skips
//! them, because that work is lost at exit.

use super::{
    Bar, Finish, Handoff,
    plan::{ALL_FAMILIES, Plan, Step, count, steps, warm_step_of},
};
use pleochroma::renderer::gpu_backend::{
    GpuBackend, GpuWarmUp,
    warm_plan::{
        StandInScene, StepDone, WarmStep, catalogue_steps, compile_threads,
        fill_disk_cache_in_parallel,
    },
    whitted::WhittedGpuBackend,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

/// Notes one finished step of the disk-cache-only pass in the job's progress. Called from
/// whichever thread ran the step, so it only touches the locked state.
fn record_background(handoff: &Handoff, background: &[WarmStep], done: StepDone) {
    tracing::info!(
        material = background
            .get(done.index)
            .map_or("", |step| step.material.name.as_str()),
        tray = background.get(done.index).is_some_and(|step| step.tray),
        shared = false,
        fresh = done.fresh,
        on_lane = done.on_lane,
        outcome = ?done.outcome,
        "shader cache step"
    );
    // Only a step with nothing left to build counts: a cancelled or failed one does not.
    handoff.update(|state| {
        state.progress.fresh |= done.fresh;
        if done.outcome.is_settled() {
            state.progress.path.done += 1;
        }
    });
}

/// Decline reason: the catalogue has no stand-in scene for the step.
const DECLINE_NO_STEP: &str = "The catalog has no stand-in scene for this step";

/// Warms one shared step on the viewport's device. Returns `false` when the walk must stop (a
/// cancel or a lost device leaves the step unbuilt).
fn warm_shared_step(
    handoff: &Handoff,
    plan: &Plan,
    catalogue: &[WarmStep],
    gpu: &Arc<GpuBackend>,
    step: Step,
    cancel: &AtomicBool,
) -> bool {
    let warm = warm_step_of(catalogue, step);
    let started = Instant::now();
    let compiled = GpuBackend::fresh_pipeline_compiles();
    let outcome = warm
        .as_ref()
        .map_or(GpuWarmUp::Failed(DECLINE_NO_STEP), |warm| {
            StandInScene::new(warm).warm(gpu, plan.families(step), cancel)
        });
    let fresh = GpuBackend::fresh_pipeline_compiles() > compiled;
    if fresh {
        handoff.update(|state| state.progress.fresh = true);
    }
    tracing::info!(
        material = warm.as_ref().map_or("", |warm| warm.material.name.as_str()),
        tray = step.tray,
        shared = step.shared,
        fresh,
        ?outcome,
        elapsed_ms = started.elapsed().as_millis(),
        "shader cache step"
    );
    record_shared(handoff, outcome, gpu.is_lost())
}

/// Notes one finished step of the viewport's device. `false` when the walk must stop (a cancel
/// or a lost device leaves the step unbuilt). A failed step is not counted, and the next one
/// still gets its try.
fn record_shared(handoff: &Handoff, outcome: GpuWarmUp, device_lost: bool) -> bool {
    if outcome == GpuWarmUp::Cancelled || device_lost {
        return false;
    }
    if outcome.is_settled() {
        handoff.update(|state| state.progress.path.done += 1);
    }
    true
}

/// How the Path-Traced build ended. A step that failed was never counted, so `done` reaches
/// `total` only when nothing is left to build.
pub(super) const fn path_end(usable: bool, viewport_lost: bool, done: u32, total: u32) -> Bar {
    if !usable || viewport_lost {
        Bar::UNAVAILABLE
    } else if done == total {
        Bar::ready(total)
    } else {
        Bar::stopped(done, total)
    }
}

/// Fills the disk cache with the background steps on a second device.
fn fill_background(handoff: &Handoff, background: &[WarmStep], cancel: &AtomicBool) {
    let lane = GpuBackend::acquire();
    if lane.adapter_label().is_none() {
        tracing::warn!(
            "the shader cache build has no usable device; the rest compiles on first use"
        );
        return;
    }
    let threads = compile_threads();
    tracing::info!(
        threads,
        steps = background.len(),
        "shader cache: filling the disk cache"
    );
    fill_disk_cache_in_parallel(&lane, background, ALL_FAMILIES, threads, cancel, |done| {
        record_background(handoff, background, done);
    });
    if lane.is_lost() {
        let reason = lane.last_lost_reason();
        tracing::warn!(
            ?reason,
            "the shader cache build lost its device; the rest compiles on first use"
        );
    }
}

/// Builds the cache: the Ray-Traced kernel, then the Path-Traced steps of `plan`. Stops between
/// steps once `cancel` is set, or when a device is lost or cannot be acquired.
pub(super) fn run(handoff: &Handoff, plan: &Plan, cancel: &AtomicBool) {
    let _finish = Finish(handoff);
    handoff.update(|state| state.progress.ray = Bar::running(0, 1));
    // The disk cache counts every kernel it did not have (`fresh_pipeline_compiles`): a rise over
    // a stretch of work means that work compiled from source.
    let compiled = GpuBackend::fresh_pipeline_compiles();
    let ray = WhittedGpuBackend::acquire();
    let ray_ready = ray.adapter_label().is_some();
    let ray_fresh = ray_ready && GpuBackend::fresh_pipeline_compiles() > compiled;
    handoff.update(|state| {
        state.ray_pending = false;
        state.ray = ray_ready.then_some(ray);
        state.progress.fresh |= ray_fresh;
        state.progress.ray = if ray_ready {
            Bar::ready(1)
        } else {
            Bar::UNAVAILABLE
        };
    });
    if cancel.load(Ordering::Acquire) {
        return;
    }

    handoff.update(|state| state.progress.path = Bar::running(0, 0));
    let catalogue = catalogue_steps(plan.open.as_ref());
    let materials = catalogue.iter().filter(|step| !step.tray).count();
    let gpu = Arc::new(GpuBackend::acquire());
    let usable = gpu.adapter_label().is_some();
    let persistent = gpu.persists_pipelines();
    let order = if usable {
        steps(materials, plan.tray, plan.tray_first, persistent)
    } else {
        Vec::new()
    };
    let total = count(order.len());
    handoff.update(|state| {
        state.path_pending = false;
        state.path = usable.then(|| Arc::clone(&gpu));
        state.progress.persistent = usable.then_some(persistent);
        // A device that keeps no cache compiles every kernel at every start: always fresh.
        state.progress.fresh |= usable && !persistent;
        state.progress.path = if usable {
            Bar::running(0, total)
        } else {
            Bar::UNAVAILABLE
        };
    });
    for &step in order.iter().take_while(|step| step.shared) {
        if cancel.load(Ordering::Acquire) || gpu.is_lost() {
            break;
        }
        if !warm_shared_step(handoff, plan, &catalogue, &gpu, step, cancel) {
            break;
        }
    }
    // Every other kernel only fills the disk cache. The job's own second device is the lane of
    // the parallel warm-up, so the viewport's device never waits behind these compiles.
    let background: Vec<WarmStep> = order
        .iter()
        .filter(|step| !step.shared)
        .filter_map(|&step| warm_step_of(&catalogue, step))
        .collect();
    if !background.is_empty() && !cancel.load(Ordering::Acquire) && !gpu.is_lost() {
        fill_background(handoff, &background, cancel);
    }
    let done = handoff.progress().path.done;
    let lost = gpu.is_lost();
    handoff.update(|state| state.progress.path = path_end(usable, lost, done, total));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::shader_cache::plan::tests::{shadow_plan, shared};

    #[test]
    fn a_failed_step_is_not_counted_as_built() {
        let handoff = Handoff::default();
        handoff.update(|state| state.progress.path = Bar::running(0, 3));
        for (outcome, fresh) in [
            (GpuWarmUp::Built, true),
            (GpuWarmUp::NotNeeded("x"), false),
            (GpuWarmUp::Failed("x"), false),
            (GpuWarmUp::Cancelled, false),
        ] {
            let done = StepDone {
                index: 0,
                outcome,
                fresh,
                on_lane: true,
            };
            record_background(&handoff, &[], done);
        }
        assert_eq!(handoff.progress().path.done, 2);
        assert!(handoff.progress().fresh);

        let handoff = Handoff::default();
        handoff.update(|state| state.progress.path = Bar::running(0, 9));
        for (outcome, lost, answer, done) in [
            (GpuWarmUp::Built, false, true, 1),
            (GpuWarmUp::NotNeeded("x"), false, true, 2),
            (GpuWarmUp::Failed("x"), false, true, 2),
            (GpuWarmUp::Cancelled, false, false, 2),
            (GpuWarmUp::Built, true, false, 2),
        ] {
            assert_eq!(
                record_shared(&handoff, outcome, lost),
                answer,
                "{outcome:?} {lost}"
            );
            assert_eq!(handoff.progress().path.done, done, "{outcome:?} {lost}");
        }

        // The empty catalogue has no such step: it is not counted, and the walk goes on.
        assert!(warm_shared_step(
            &handoff,
            &shadow_plan(),
            &[],
            &Arc::new(GpuBackend::disabled()),
            shared(false),
            &AtomicBool::new(false),
        ));
        assert_eq!(handoff.progress().path.done, 2);
    }
}
