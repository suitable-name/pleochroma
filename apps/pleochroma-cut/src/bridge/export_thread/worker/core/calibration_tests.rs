//! The calibration of the hybrid split, seen through a whole render.

use super::{
    cancel_tests::{Card, EDGE, with_scripted_ctx},
    *,
};
#[cfg(feature = "gpu")]
use crate::bridge::gpu_test_support::adapter_or_skip;
use pleochroma::renderer::gpu_backend::GpuAccumulate;
use std::sync::PoisonError;

/// What one render on a scripted card left behind.
struct Run {
    completed: bool,
    /// The `(first_sample, spp)` of every call of the card.
    asked: Vec<(u32, u32)>,
    /// The split the render carries to the next picture.
    split: Option<f64>,
    /// The samples of the last progress report.
    last: u32,
}

/// The job of a local render of `samples` samples of the 8 x 8 picture of `scene`.
fn job_of<'a>(scene: &'a SceneSnapshot, cancel: &'a AtomicBool, samples: u32) -> RenderJob<'a> {
    RenderJob {
        scene,
        cam_yaw: scene.yaw,
        cam_pitch: scene.pitch,
        width: EDGE,
        height: EDGE,
        samples_per_pixel: samples,
        sample_offset: 0,
        compute_target: ComputeTarget::LocalOnly,
        worker: None,
        cancel,
    }
}

/// Renders `samples` samples on a card that takes the first 41 batches it is offered.
fn render_of(samples: u32, local_compute: LocalComputeTarget) -> Run {
    let card = Card {
        script: vec![GpuAccumulate::Done; 41],
        ..Card::default()
    };
    let never = AtomicBool::new(false);
    with_scripted_ctx(&card, &never, |ctx| {
        let job = job_of(ctx.scene, &never, samples);
        let mut carry = AccumulationCarry::default();
        let mut last = 0;
        let rendered = render_on_ctx(ctx, &job, local_compute, &mut carry, |report| {
            if let ExportProgress::Tracing(tick) = report {
                last = tick.samples_done;
            }
        });
        Run {
            completed: rendered.is_ok(),
            asked: ctx
                .gpu_probe
                .asked
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
            split: carry.hybrid_frac,
            last,
        }
    })
}

#[test]
fn a_render_with_enough_samples_measures_the_split() {
    let run = render_of(80, LocalComputeTarget::CpuGpu);

    assert!(run.completed);
    assert!(run.asked.starts_with(&[(0, 1), (1, 1)]), "{:?}", run.asked);
    assert!(run.split.is_some());
    assert_eq!(run.last, 80);
}

/// Both sides of the limit of 8 samples, and a compute choice that has nothing to split.
#[test]
fn a_render_with_too_few_samples_measures_nothing() {
    for (samples, local_compute, measured) in [
        (7, LocalComputeTarget::CpuGpu, false),
        (8, LocalComputeTarget::CpuGpu, true),
        (80, LocalComputeTarget::Gpu, false),
    ] {
        let run = render_of(samples, local_compute);

        assert!(run.completed, "{samples} samples");
        assert_eq!(run.split.is_some(), measured, "{samples} samples");
    }
}

#[cfg(feature = "gpu")]
#[test]
fn a_render_with_a_real_card_measures_the_split() {
    let gpu = GpuBackend::acquire();
    if !adapter_or_skip(&gpu) {
        return;
    }
    let scene = super::cancel_tests::capture();
    let never = AtomicBool::new(false);
    let mut carry = AccumulationCarry::default();
    let rendered = with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (scene.yaw, scene.pitch),
            size: (EDGE, EDGE),
            gpu: &gpu,
            ray_gpu: None,
            cancel: &never,
        },
        |ctx| {
            let ctx = ctx.expect("the context is built");
            let job = job_of(ctx.scene, &never, 32);
            render_on_ctx(ctx, &job, LocalComputeTarget::CpuGpu, &mut carry, |_| {})
        },
    );

    let Ok(done) = rendered else {
        panic!("the render completes");
    };
    assert!(done.accum.iter().all(|pixel| pixel.is_finite()));
    assert!(done.accum.iter().any(|pixel| *pixel != Vec3::ZERO));
    assert!(carry.hybrid_frac.is_some());
}
