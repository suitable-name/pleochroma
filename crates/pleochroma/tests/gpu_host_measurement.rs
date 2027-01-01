#![cfg(not(target_arch = "wasm32"))]
//! The measurement logic of the GPU host benchmarks (`pleochroma::renderer::gpu::bench_measurement`)
//! under a scripted divan harness. The target needs the features `gpu` and `gpu-bench-telemetry`.

use std::{cell::Cell, time::Duration};

use divan::{Bencher, Divan, counter::ItemsCount};
use glam::Vec3;
use pleochroma::{
    optics::raytracer::Estimator,
    renderer::{
        gpu::{
            bench_measurement::{
                Buffers, Completion, FrameExpectation, Workload, completed_gpu_pass, measure,
                measure_setup, run_gpu_case, summary,
            },
            frame::{FrameDispatch, FramePath, material_class},
        },
        gpu_backend::GpuAccumulate,
    },
};

/// The divan glue of `benches/gpu_host/measurement.rs`: the harness repeats the iteration body.
fn bench_gpu(
    bencher: Bencher<'_, '_>,
    case: &str,
    workload: Workload,
    with_half: bool,
    run: impl FnMut(u32, &mut Buffers) -> Result<Completion, String>,
) {
    run_gpu_case(case, workload, with_half, run, |tuples, iteration| {
        bencher
            .counter(ItemsCount::new(tuples))
            .bench_local(iteration);
    });
}

const WORK: Workload = Workload {
    engine: "scripted GPU",
    width: 3,
    height: 2,
    spp: 2,
    calls: 2,
};

#[derive(Clone, Copy)]
enum Step {
    Good,
    Decline,
    Lost,
    Cancel,
    Fallback,
    Short,
    Stale,
    MissingHalf,
}

impl Step {
    fn dispatch(self, frame: &mut Buffers) -> Result<Completion, String> {
        match self {
            Self::Decline => {
                return completed_gpu_pass(GpuAccumulate::Declined("fixture"), WORK.engine, 0);
            }
            Self::Lost => return Err("device lost during synchronized readback".into()),
            Self::Cancel => return completed_gpu_pass(GpuAccumulate::Cancelled, WORK.engine, 0),
            _ => (),
        }
        if !matches!(self, Self::Stale) {
            frame.sums.fill(Vec3::splat(1.0));
            if !matches!(self, Self::MissingHalf) {
                frame.half.fill(Vec3::splat(0.5));
            }
        }
        Ok(Completion {
            engine: if matches!(self, Self::Fallback) {
                "CPU fallback"
            } else {
                WORK.engine
            },
            tuples: if matches!(self, Self::Short) { 23 } else { 24 },
        })
    }
}

#[test]
fn scripted_post_warmup_failures_do_not_change_synchronized_sample_statistics() {
    let clock = Cell::new(Duration::ZERO);
    let mut frame = Buffers::default();
    let mut iteration = |step: Step, milliseconds| {
        frame.reset(WORK, true);
        measure(
            WORK,
            || clock.get(),
            || {
                clock.set(clock.get() + Duration::from_millis(milliseconds));
                step.dispatch(&mut frame)
            },
        )
        .and_then(|elapsed| frame.validate(WORK, true).map(|()| elapsed))
    };
    assert_eq!(
        iteration(Step::Good, 200).unwrap(),
        Duration::from_millis(200)
    );
    let mut kept = Vec::new();
    for (step, milliseconds, error) in [
        (Step::Good, 20, None),
        (Step::Decline, 1, Some("declined")),
        (Step::Good, 30, None),
        (Step::Lost, 2, Some("device lost")),
        (Step::Good, 40, None),
        (Step::Cancel, 3, Some("cancelled")),
        (Step::Good, 50, None),
        (Step::Fallback, 4, Some("CPU fallback")),
        (Step::Good, 60, None),
        (Step::Short, 5, Some("completed 23 tuples, expected 24")),
        (Step::Good, 70, None),
        (Step::Stale, 6, Some("no signal")),
        (Step::Good, 80, None),
        (Step::MissingHalf, 7, Some("no signal")),
    ] {
        let measured = iteration(step, milliseconds);
        if let Some(expected) = error {
            let actual = measured.unwrap_err();
            assert!(actual.contains(expected), "{actual}");
        } else {
            kept.push(measured.unwrap());
        }
    }
    let reference = [20, 30, 40, 50, 60, 70, 80].map(Duration::from_millis);
    assert_eq!(kept, reference);
    let median = Duration::from_millis(50);
    let minimum = Duration::from_millis(20);
    let maximum = Duration::from_millis(80);
    let mad = Duration::from_millis(20);
    assert_eq!(summary(&kept), Some((median, minimum, maximum, mad)));
}

#[test]
fn benchmark_audit_rejects_mismatched_paths_splits_estimators_and_specializations() {
    let expected = FrameExpectation {
        path: FramePath::Staged(vec![5, 12, 32]),
        estimator: Estimator::ExitCollection,
        pipeline_class: material_class::ISOTROPIC,
    };
    let correct = FrameDispatch {
        path: FramePath::Staged(vec![5, 12, 32]),
        estimator: Estimator::ExitCollection,
        pipeline_class: material_class::ISOTROPIC,
        tuples: 12,
    };
    let valid = expected
        .check(&[correct.clone(), correct.clone()], WORK.engine)
        .unwrap();
    assert_eq!(valid.tuples, 24);
    for (mutant, message) in [
        (
            FrameDispatch {
                path: FramePath::Megakernel,
                ..correct.clone()
            },
            "Megakernel",
        ),
        (
            FrameDispatch {
                path: FramePath::Staged(vec![5, 32]),
                ..correct.clone()
            },
            "[5, 32]",
        ),
        (
            FrameDispatch {
                estimator: Estimator::Branching,
                ..correct.clone()
            },
            "estimator",
        ),
        (
            FrameDispatch {
                pipeline_class: material_class::GENERIC,
                ..correct.clone()
            },
            "pipeline class",
        ),
    ] {
        let error = expected
            .check(&[correct.clone(), mutant], WORK.engine)
            .err()
            .expect("reject a single mismatched chunk");
        assert!(error.contains(message), "{error}");
    }
}

thread_local! {
    static SCRIPT: Cell<Step> = const { Cell::new(Step::Good) };
    static MEASURED: Cell<u32> = const { Cell::new(0) };
}

#[divan::bench(sample_size = 1, sample_count = 7)]
fn scripted_divan_iteration(bencher: Bencher) {
    assert_eq!(measure_setup("fixture", "setup", || 3), 3);
    bench_gpu(bencher, "fixture", WORK, true, |offset, frame| {
        if offset == 0 {
            Step::Good
        } else {
            MEASURED.set(MEASURED.get() + 1);
            SCRIPT.get()
        }
        .dispatch(frame)
    });
}

#[test]
fn divan_rejects_an_invalid_iteration_after_successful_warmup() {
    SCRIPT.set(Step::Good);
    Divan::default().test_benches();
    assert_eq!(MEASURED.get(), 1);
    for fault in [
        Step::Decline,
        Step::Lost,
        Step::Cancel,
        Step::Fallback,
        Step::Short,
        Step::Stale,
        Step::MissingHalf,
    ] {
        SCRIPT.set(fault);
        MEASURED.set(0);
        let rejected = std::panic::catch_unwind(|| Divan::default().test_benches());
        assert!(rejected.is_err(), "Divan returned accepted statistics");
        assert_eq!(MEASURED.get(), 1, "the failure happened after warm-up");
    }
}
