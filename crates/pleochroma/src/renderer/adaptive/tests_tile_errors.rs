//! Tests of the tile-error entry of the adaptive pass driver (`pending_check`,
//! `finish_pass_with_tile_errors`), which the GPU-resident run reports through.
//!
//! No GPU is needed: the noises are the CPU's own, or synthetic.

use glam::Vec3;

use super::{
    AdaptiveRun, NoiseMetric, Pass,
    metric::live_tile_noises,
    tests_support::{HEIGHT, WIDTH, clean_left_noisy_right, settings, trace_pass},
};

#[test]
fn feeding_the_cpu_tile_errors_equals_finish_pass() {
    for offset in [0_u32, 1, 5] {
        let make = || {
            AdaptiveRun::new(settings(8, 16, 64, 0.05), WIDTH, HEIGHT)
                .expect("valid")
                .with_sample_offset(offset)
        };
        let (mut by_buffers, mut by_errors) = (make(), make());
        let pixels = (WIDTH * HEIGHT) as usize;
        let (mut sum, mut half) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
        let mut passes = 0;
        loop {
            let a = by_buffers.next_pass();
            let b = by_errors.next_pass();
            assert_eq!(a, b, "offset {offset}, pass {passes}");
            let Some(pass) = a else { break };
            trace_pass(&pass, WIDTH, &clean_left_noisy_right, &mut sum, &mut half);

            let noises = by_errors.pending_check().map(|check| {
                live_tile_noises(
                    &sum,
                    &half,
                    &check.live,
                    (check.samples, check.odd_samples),
                    1.0,
                    NoiseMetric::AbsoluteDeltaE,
                )
            });
            by_buffers.finish_pass(&sum, &half, 1.0);
            by_errors.finish_pass_with_tile_errors(&noises.unwrap_or_default());

            assert_eq!(
                by_buffers.map(),
                by_errors.map(),
                "offset {offset}, pass {passes}"
            );
            assert_eq!(by_buffers.samples_done(), by_errors.samples_done());
            passes += 1;
        }
        assert!(passes > 2, "the run takes several passes");
        assert!(
            by_buffers.map().live_count() < 3,
            "some tile stopped, so the comparison covers a decision"
        );
        assert_eq!(by_buffers.pixel_counts(), by_errors.pixel_counts());
        assert_eq!(by_buffers.samples_traced(), by_errors.samples_traced());
    }
}

#[test]
fn no_check_is_pending_below_the_minimum_and_the_counts_follow_the_offset() {
    let mut run = AdaptiveRun::new(settings(8, 24, 64, 0.3), WIDTH, HEIGHT)
        .expect("valid")
        .with_sample_offset(3);
    assert_eq!(run.pending_check(), None, "no pass is pending yet");

    let mut checks = Vec::new();
    while run.next_pass().is_some() {
        checks.push(
            run.pending_check()
                .map(|c| (c.live.indices().len(), c.samples, c.odd_samples)),
        );
        run.finish_pass_with_tile_errors(&[1.0e9, 1.0e9, 1.0e9]);
    }
    // Passes of 8 samples from the absolute index 3: the odd indices among 3..11 are
    // 3, 5, 7, 9 (four), and so on; the check starts at 24 samples.
    assert_eq!(
        checks,
        vec![
            None,
            None,
            Some((3, 24, 12)),
            Some((3, 32, 16)),
            Some((3, 40, 20)),
            Some((3, 48, 24)),
            Some((3, 56, 28)),
            Some((3, 64, 32)),
        ]
    );
}

#[test]
fn a_pass_closed_without_errors_below_the_minimum_changes_nothing_else() {
    let mut run = AdaptiveRun::new(settings(8, 16, 64, 0.3), WIDTH, HEIGHT).expect("valid");
    assert!(run.next_pass().is_some());
    run.finish_pass_with_tile_errors(&[]);
    assert_eq!(run.samples_done(), 8);
    assert_eq!(run.map().live_count(), 3);
    // Nothing is pending any more: a second report is a no-op.
    run.finish_pass_with_tile_errors(&[0.0, 0.0, 0.0]);
    assert_eq!(run.samples_done(), 8);
}

#[test]
fn synthetic_tile_errors_stop_tiles_by_the_shared_decision() {
    let mut run = AdaptiveRun::new(settings(8, 8, 64, 0.05), WIDTH, HEIGHT).expect("valid");

    // Pass 1: the middle tile is noisy, so its neighbours (2x target = 0.1 exceeded) stay.
    assert!(run.next_pass().is_some());
    run.finish_pass_with_tile_errors(&[0.01, 0.2, 0.01]);
    assert_eq!(run.map().live_count(), 3);

    // Pass 2: everything is calm, every tile stops.
    assert!(run.next_pass().is_some());
    run.finish_pass_with_tile_errors(&[0.01, 0.01, 0.01]);
    assert_eq!(run.map().live_count(), 0);
    assert!(run.next_pass().is_none());
    assert_eq!(run.samples_done(), 16);
}

#[test]
fn a_missing_error_counts_as_unmeasured_and_never_converges() {
    let mut run = AdaptiveRun::new(settings(8, 8, 64, 0.05), WIDTH, HEIGHT).expect("valid");
    assert!(run.next_pass().is_some());
    // Only the first tile reports; the other two are unmeasured and keep everything alive
    // (the first tile's neighbour is unmeasured).
    run.finish_pass_with_tile_errors(&[0.0]);
    assert_eq!(run.map().live_count(), 3);
}

#[test]
fn a_nan_error_never_converges_and_holds_its_neighbour() {
    let mut run = AdaptiveRun::new(settings(8, 8, 64, 0.05), WIDTH, HEIGHT).expect("valid");
    assert!(run.next_pass().is_some());
    // Tile 0 is NaN, so it stays live and its neighbour 1 is held; tile 2 has calm neighbours.
    run.finish_pass_with_tile_errors(&[f32::NAN, 0.0, 0.0]);
    assert_eq!(run.map().live_tiles().indices(), [0, 1]);
    // Missing entries count as infinite, so both tiles stay live.
    assert!(run.next_pass().is_some());
    run.finish_pass_with_tile_errors(&[]);
    assert_eq!(run.map().live_tiles().indices(), [0, 1]);
}

#[test]
fn an_infinite_error_never_converges_and_holds_its_neighbour() {
    let mut run = AdaptiveRun::new(settings(8, 8, 64, 0.05), WIDTH, HEIGHT).expect("valid");
    assert!(run.next_pass().is_some());
    run.finish_pass_with_tile_errors(&[0.0, 0.0, f32::INFINITY]);
    assert_eq!(run.map().live_tiles().indices(), [1, 2]);
}

#[test]
fn an_overflowed_pixel_sum_reads_as_zero_noise() {
    // The documented tradeoff: more samples cannot repair an f32 overflow, so the pixel reports
    // no error and its tile can stop.
    let mut run = AdaptiveRun::new(settings(8, 8, 64, 0.05), WIDTH, HEIGHT).expect("valid");
    assert!(run.next_pass().is_some());
    let pixels = (WIDTH * HEIGHT) as usize;
    let (mut sum, half) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
    sum[0] = Vec3::splat(f32::INFINITY);
    run.finish_pass(&sum, &half, 1.0);
    assert_eq!(run.map().state(0).map(|state| state.error), Some(0.0));
}

#[test]
fn the_cpu_reference_noises_follow_the_live_tile_order() {
    let live = super::LiveTiles::from_indices(WIDTH, HEIGHT, 16, vec![2, 0]);
    let pixels = (WIDTH * HEIGHT) as usize;
    let (mut sum, mut half) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
    let pass = Pass {
        first_sample: 0,
        spp: 8,
        live: live.clone(),
    };
    trace_pass(&pass, WIDTH, &clean_left_noisy_right, &mut sum, &mut half);
    let noises = live_tile_noises(&sum, &half, &live, (8, 4), 1.0, NoiseMetric::AbsoluteDeltaE);
    assert_eq!(noises.len(), 2);
    assert!(
        noises[0] < 1e-3,
        "tile 0 is constant, so its halves agree: {noises:?}"
    );
    assert!(noises[1] > 0.05, "tile 2 is noisy: {noises:?}");
}
