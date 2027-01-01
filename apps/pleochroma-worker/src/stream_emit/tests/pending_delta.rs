//! Tests for [`PendingDelta`]'s coalescing and swap behavior.

use super::fixtures::tiny_scene;
use crate::{render_core, stream_emit::emitter::PendingDelta};
use glam::Vec3;

#[test]
fn coalesced_deltas_sum_identically_to_un_coalesced_ones() {
    let scene = tiny_scene();
    let pixel_count = scene.width as usize * scene.height as usize;

    let a = render_core::trace_samples(&scene, 0, 3, 1);
    let b = render_core::trace_samples(&scene, 3, 5, 1);

    let mut pending = PendingDelta::new(pixel_count);
    pending.add(0, 3, &a);
    pending.add(3, 5, &b);
    let mut spare = vec![Vec3::ZERO; pixel_count];
    let (first_sample, samples) = pending.swap_with(&mut spare).unwrap();
    assert_eq!(first_sample, 0);
    assert_eq!(samples, 8);
    let coalesced = spare;

    let direct = render_core::trace_samples(&scene, 0, 8, 1);
    for (c, d) in coalesced.iter().zip(&direct) {
        let diff = (*c - *d).abs();
        let scale = c.abs().max(d.abs()).max(Vec3::splat(1e-6));
        assert!((diff / scale).max_element() < 1e-3, "c={c:?} d={d:?}");
    }
}

const BAD_PIXELS: [Vec3; 3] = [
    Vec3::new(f32::NAN, 1.0, 1.0),
    Vec3::new(1.0, f32::INFINITY, 1.0),
    Vec3::ONE,
];

/// The tracer clears a NaN or infinite pixel where it folds a sub-batch into the shared
/// sum (`Reporter::fold_and_notify`), so it never reaches the pending delta and cannot poison
/// the sum of every later sample; the cleared pixels are counted.
#[test]
fn a_non_finite_sub_batch_pixel_is_cleared_where_the_tracer_folds_it() {
    use crate::stream_emit::tracer::{Reporter, SharedState, take_traced_range};

    let state = std::sync::Arc::new(std::sync::Mutex::new(SharedState::new(3)));
    let (progress_tx, _progress_rx) = std::sync::mpsc::channel();
    let reporter = Reporter::new(&state, &progress_tx);
    let mut produced = 0;

    let mut bad = BAD_PIXELS.to_vec();
    reporter.fold_and_notify(0, 1, &mut bad, &mut produced);
    reporter.fold_and_notify(1, 1, &mut vec![Vec3::ONE; 3], &mut produced);

    assert_eq!(reporter.non_finite_pixels(), 2);
    assert_eq!(produced, 2);
    let traced = take_traced_range(&state);
    assert_eq!(traced.done, 2);
    assert_eq!(traced.sum, vec![Vec3::ONE, Vec3::ONE, Vec3::splat(2.0)]);
}

/// All three insertion paths reject a non-finite pixel and accumulate finite pixels exactly.
#[test]
fn a_non_finite_pixel_reaching_the_pending_delta_trips_its_assertion() {
    type Insert = fn(&mut PendingDelta, u32, u32, &[Vec3]);
    let paths: [(&str, Insert, u32); 3] = [
        ("add", PendingDelta::add, 7),
        ("add_set", PendingDelta::add_set, 5),
        ("add_owned", |pending, first, samples, pixels| {
            pending.add_owned(first, samples, &mut pixels.to_vec());
        }, 7),
    ];
    let prefix = [Vec3::new(1.0, 2.0, 3.0), Vec3::new(3.0, 2.0, 1.0)];
    let suffix = [Vec3::ONE, Vec3::splat(2.0)];
    for (name, insert, next) in paths {
        let mut pending = PendingDelta::new(prefix.len());
        insert(&mut pending, 5, 2, &prefix);
        insert(&mut pending, next, 3, &suffix);
        let (sum, range) = pending.into_parts();
        assert_eq!(sum, [Vec3::new(2.0, 3.0, 4.0), Vec3::new(5.0, 4.0, 3.0)], "{name}");
        assert_eq!(range, Some((5, 5)), "{name}");

        for (invalid, pixel) in [("NaN", BAD_PIXELS[0]), ("infinity", BAD_PIXELS[1])] {
            let panic = std::panic::catch_unwind(|| {
                let mut pending = PendingDelta::new(2);
                insert(&mut pending, 5, 2, &[Vec3::ONE, pixel]);
            })
            .expect_err("the invalid contribution must panic");
            let message = panic
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| panic.downcast_ref::<String>().map(String::as_str));
            assert_eq!(
                message,
                Some("a contribution with a non-finite pixel reached the pending delta"),
                "{name}: {invalid}"
            );
        }
    }
}

/// A delta nothing was added to hands out an all-zero buffer and no range.
#[test]
fn an_untouched_delta_is_all_zero_and_has_no_range() {
    let (sum, range) = PendingDelta::new(4).into_parts();
    assert_eq!(sum, vec![Vec3::ZERO; 4]);
    assert_eq!(range, None);
}

/// Taking a finished range moves the pending buffer without copying it. The tests
/// below separately check the destinations used during actual dispatch.
#[test]
fn a_synchronous_trace_returns_the_pending_buffer_itself() {
    use crate::stream_emit::tracer::{SharedState, take_traced_range};

    let state = std::sync::Mutex::new(SharedState::new(4));
    let chunk = [Vec3::ONE; 4];
    let pending_at = {
        let mut guard = state.lock().unwrap();
        guard.pending_delta.add(0, 2, &chunk);
        guard.pending_delta.add(2, 3, &chunk);
        guard.pending_delta.buffer_ptr()
    };

    let traced = take_traced_range(&state);

    assert_eq!(traced.sum.as_ptr(), pending_at, "the buffer was moved out");
    assert_eq!(traced.sum, vec![Vec3::splat(2.0); 4]);
    assert_eq!(traced.done, 5);
    assert!(!traced.panicked && traced.failed.is_none());
}

#[derive(Clone, Copy)]
enum Interrupt {
    Never,
    Cancel(u32),
    Panic(u32),
}

fn cpu_scenes() -> [pleochroma_net::SceneState; 2] {
    let mut ray = tiny_scene();
    ray.engine.engine = pleochroma::renderer::engine::RenderEngine::RayTraced;
    ray.engine.ray.aa_taps = 4;
    [tiny_scene(), ray]
}

/// Cold ramps begin at one sample. Interrupt inside the actual row collector
/// after it has updated the destination, before it can commit the sample.
fn cpu_range(
    scene: &pleochroma_net::SceneState,
    range: (u32, u32),
    interrupt: Interrupt,
) -> (crate::stream_emit::tracer::TracedRange, Vec<usize>) {
    use crate::{
        assets::TrayPin,
        cli::ComputeMode,
        render_core::row_progress::OnRow,
        stream_emit::{sizing::SubbatchSeeds, tracer::trace_range_counting},
    };
    use pleochroma::renderer::gpu_backend::GpuBackend;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    let mut rows = 0;
    // The request's own counter, which the tracer carries into every CPU pass, runs the
    // interruption after the row it counts.
    let counter = Arc::new(OnRow::new(move || {
        rows += 1;
        match interrupt {
            Interrupt::Cancel(at) if rows == at => flag.store(true, Ordering::Release),
            Interrupt::Panic(at) if rows == at => panic!("collector failure after row {at}"),
            _ => {}
        }
    }));
    let result = render_core::dispatch::dispatch_targets(|| {
        trace_range_counting(
            scene,
            range,
            (1, ComputeMode::OnlyCpu),
            &GpuBackend::disabled(),
            (&cancel, &Arc::new(TrayPin::new(None))),
            (&SubbatchSeeds::isolated(), counter),
        )
    });
    assert_eq!(
        cancel.load(Ordering::Acquire),
        matches!(interrupt, Interrupt::Cancel(_))
    );
    assert_eq!(result.0.panicked, matches!(interrupt, Interrupt::Panic(_)));
    assert!(result.0.failed.is_none());
    result
}

#[test]
fn a_synchronous_cpu_pass_traces_into_the_returned_allocation() {
    for scene in cpu_scenes() {
        let (range, targets) = cpu_range(&scene, (0, 1), Interrupt::Never);
        assert_eq!(range.done, 1);
        assert_eq!(targets, [range.sum.as_ptr() as usize]);
        assert!(range.sum.iter().any(|pixel| *pixel != Vec3::ZERO));
    }
}

#[test]
fn both_cpu_passes_add_into_the_returned_allocation() {
    for scene in cpu_scenes() {
        let (range, targets) = cpu_range(&scene, (0, 2), Interrupt::Never);
        assert_eq!(range.done, 2);
        assert_eq!(targets, [range.sum.as_ptr() as usize; 2]);
        let (first, _) = cpu_range(&scene, (0, 1), Interrupt::Never);
        let (second, _) = cpu_range(&scene, (1, 1), Interrupt::Never);
        assert_eq!((first.done, second.done), (1, 1));
        let expected: Vec<_> = first
            .sum
            .iter()
            .zip(second.sum)
            .map(|(a, b)| *a + b)
            .collect();
        assert_eq!(range.sum, expected);
    }
}

#[test]
fn cancelling_a_first_cpu_pass_discards_every_partial_row() {
    for scene in cpu_scenes() {
        let (range, targets) = cpu_range(&scene, (0, 1), Interrupt::Cancel(1));
        assert_eq!(targets, [range.sum.as_ptr() as usize]);
        assert_eq!(range.done, 0);
        assert_eq!(range.sum, vec![Vec3::ZERO; 16]);
    }
}

fn assert_rollback(interrupt: fn(u32) -> Interrupt) {
    for scene in cpu_scenes() {
        let (prefix, _) = cpu_range(&scene, (0, 1), Interrupt::Never);
        let (range, targets) = cpu_range(&scene, (0, 2), interrupt(scene.height + 2));
        assert_eq!(targets, [range.sum.as_ptr() as usize; 2]);
        assert_eq!(range.done, 1);
        assert_eq!(range.sum, prefix.sum);
    }
}

#[test]
fn cancelling_a_later_cpu_pass_keeps_the_exact_completed_prefix() {
    assert_rollback(Interrupt::Cancel);
}

#[test]
fn a_panic_during_a_later_cpu_pass_keeps_the_exact_completed_prefix() {
    assert_rollback(Interrupt::Panic);
}

#[test]
fn pending_delta_swap_returns_none_when_empty() {
    let mut pending = PendingDelta::new(16);
    let mut spare = vec![Vec3::ZERO; 16];
    assert!(pending.swap_with(&mut spare).is_none());
}

#[test]
fn pending_delta_is_empty_again_immediately_after_a_swap() {
    let scene = tiny_scene();
    let pixel_count = scene.width as usize * scene.height as usize;
    let a = render_core::trace_samples(&scene, 0, 2, 1);

    let mut pending = PendingDelta::new(pixel_count);
    pending.add(0, 2, &a);
    let mut spare_a = vec![Vec3::ZERO; pixel_count];
    assert!(pending.swap_with(&mut spare_a).is_some());
    let mut spare_b = vec![Vec3::ZERO; pixel_count];
    assert!(pending.swap_with(&mut spare_b).is_none());
}
