//! Tests of the adaptive pass driver, with synthetic samples instead of a path tracer.

use glam::Vec3;

use super::{
    AdaptiveRun, AdaptiveSettings, AdaptiveSettingsError, LiveTiles,
    tests_metric::unit,
    tests_support::{HEIGHT, WIDTH, clean_left_noisy_right, settings, trace_pass},
};

#[test]
fn an_invalid_setting_is_rejected_when_the_run_starts() {
    let bad = settings(64, 32, 128, 0.05);
    assert!(matches!(
        AdaptiveRun::new(bad, WIDTH, HEIGHT),
        Err(AdaptiveSettingsError::SampleCounts { .. })
    ));
}

#[test]
fn the_last_pass_is_shortened_so_the_total_never_exceeds_the_cap() {
    // One tile of noise that never meets the target; max 100 is not a multiple of 32.
    let mut run = AdaptiveRun::new(settings(32, 32, 100, 1e-6), 16, 16).expect("valid");
    let value = |x: u32, y: u32, s: u32| Vec3::splat(unit(y * 16 + x, s));
    let (mut sum, mut half) = (vec![Vec3::ZERO; 256], vec![Vec3::ZERO; 256]);
    let mut seen = Vec::new();
    while let Some(pass) = run.next_pass() {
        seen.push((pass.first_sample, pass.spp));
        trace_pass(&pass, 16, &value, &mut sum, &mut half);
        run.finish_pass(&sum, &half, 1.0);
    }
    assert_eq!(seen, vec![(0, 32), (32, 32), (64, 32), (96, 4)]);
    assert_eq!(run.samples_done(), 100);
    assert_eq!(run.pixel_spp(5, 5), 100);
    assert_eq!(run.samples_traced(), 100 * 256);
    assert!(run.next_pass().is_none());
}

#[test]
fn nothing_is_checked_before_the_minimum_samples() {
    // Exactly equal halves would stop at the first check; the first check is at min_spp.
    let mut run = AdaptiveRun::new(settings(8, 32, 64, 0.05), 16, 16).expect("valid");
    let value = |_: u32, _: u32, _: u32| Vec3::splat(0.5);
    let (mut sum, mut half) = (vec![Vec3::ZERO; 256], vec![Vec3::ZERO; 256]);
    let mut live_after_pass = Vec::new();
    while let Some(pass) = run.next_pass() {
        trace_pass(&pass, 16, &value, &mut sum, &mut half);
        run.finish_pass(&sum, &half, 1.0);
        live_after_pass.push(run.map().live_count());
    }
    assert_eq!(live_after_pass, vec![1, 1, 1, 0]);
    assert_eq!(run.samples_done(), 32);
}

#[test]
fn a_run_with_an_odd_first_sample_still_pairs_the_halves_correctly() {
    // Constant samples: the halves agree only if the driver counts the odd absolute indices
    // of `5..5 + n` right (it is `ceil(n / 2)` when the run starts on an odd index and n is
    // odd, here n = 15 with 8 odd indices).
    let run = AdaptiveRun::new(settings(5, 15, 60, 0.05), 16, 16)
        .expect("valid")
        .with_sample_offset(5);
    let value = |_: u32, _: u32, _: u32| Vec3::splat(0.5);
    let image = run.run_with(1.0, |pass, sum, half| {
        trace_pass(pass, 16, &value, sum, half);
    });
    assert!(image.counts.iter().all(|&c| c == 15), "stops at min_spp");
}

#[test]
fn asking_twice_gives_the_same_pass_and_finishing_without_a_pass_does_nothing() {
    let mut run = AdaptiveRun::new(settings(16, 16, 64, 0.05), 16, 16).expect("valid");
    let (sum, half) = (vec![Vec3::ZERO; 256], vec![Vec3::ZERO; 256]);
    run.finish_pass(&sum, &half, 1.0);
    assert_eq!(run.samples_done(), 0);
    let first = run.next_pass().expect("a pass");
    assert_eq!(run.next_pass(), Some(first));
    assert_eq!(run.samples_done(), 0);
}

#[test]
fn stopped_tiles_leave_the_passes_and_the_counts_follow() {
    let mut run = AdaptiveRun::new(settings(16, 16, 64, 0.05), WIDTH, HEIGHT).expect("valid");
    let pixels = (WIDTH * HEIGHT) as usize;
    let (mut sum, mut half) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
    let mut live_per_pass = Vec::new();
    while let Some(pass) = run.next_pass() {
        live_per_pass.push(pass.live.indices().to_vec());
        trace_pass(&pass, WIDTH, &clean_left_noisy_right, &mut sum, &mut half);
        run.finish_pass(&sum, &half, 1.0);
    }
    // Tile 0 stops at the first check (16 samples); tile 1 is held by its noisy neighbour 2.
    assert_eq!(
        live_per_pass,
        vec![vec![0, 1, 2], vec![1, 2], vec![1, 2], vec![1, 2]]
    );

    let counts = run.pixel_counts();
    assert_eq!(counts[0], 16);
    assert_eq!(counts[15 + 15 * WIDTH as usize], 16);
    assert_eq!(counts[16], 64);
    assert_eq!(counts[47], 64);
    assert_eq!(run.samples_traced(), 16 * 256 + 64 * 512);
    assert_eq!(
        run.samples_traced(),
        counts.iter().map(|&c| u64::from(c)).sum::<u64>()
    );
    // The stopped tile's pixels were not touched after it stopped.
    assert_eq!(sum[0].to_array(), [8.0; 3]);
}

#[test]
fn resolve_divides_each_pixel_by_its_own_count() {
    let mut run = AdaptiveRun::new(settings(16, 16, 64, 0.05), WIDTH, HEIGHT).expect("valid");
    let pixels = (WIDTH * HEIGHT) as usize;
    let (mut sum, mut half) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
    while let Some(pass) = run.next_pass() {
        trace_pass(&pass, WIDTH, &clean_left_noisy_right, &mut sum, &mut half);
        run.finish_pass(&sum, &half, 1.0);
    }
    let resolved = run.resolve(&sum);
    assert_eq!(resolved.len(), pixels);
    // Stopped, clean: the mean of its 16 samples, exactly.
    assert_eq!(resolved[3].to_array(), [0.5; 3]);
    // Still live: the mean of its own 64 samples (not of 16, and not of a frame-wide count).
    let (x, y) = (40_u32, 3_u32);
    let expected: f32 = (0..64).map(|s| unit(y * WIDTH + x, s) * 4.0).sum::<f32>() / 64.0;
    let got = resolved[(y * WIDTH + x) as usize].x;
    assert!((got - expected).abs() < 1e-4, "{got} vs {expected}");
}

#[test]
fn run_with_returns_the_image_the_manual_loop_builds() {
    let image = AdaptiveRun::new(settings(16, 16, 64, 0.05), WIDTH, HEIGHT)
        .expect("valid")
        .run_with(1.0, |pass, sum, half| {
            trace_pass(pass, WIDTH, &clean_left_noisy_right, sum, half);
        });
    assert_eq!((image.width, image.height), (WIDTH, HEIGHT));
    assert_eq!(image.counts[0], 16);
    assert_eq!(image.counts[47], 64);
    assert_eq!(image.samples_traced, 16 * 256 + 64 * 512);
    assert_eq!(image.pixels[3].to_array(), [0.5; 3]);
    // The odd-index half of a noisy pixel is a strict subset of its sum.
    let noisy = (3 * WIDTH + 40) as usize;
    let odd: f32 = (0_u32..64)
        .filter(|s| !s.is_multiple_of(2))
        .map(|s| unit(3 * WIDTH + 40, s) * 4.0)
        .sum();
    assert!((image.half_b[noisy].x - odd).abs() < 1e-3);
    assert!(image.half_b[noisy].x < image.sum[noisy].x);
}

#[test]
fn a_run_is_deterministic() {
    let render = || {
        AdaptiveRun::new(settings(16, 16, 64, 0.05), WIDTH, HEIGHT)
            .expect("valid")
            .run_with(1.0, |pass, sum, half| {
                trace_pass(pass, WIDTH, &clean_left_noisy_right, sum, half);
            })
    };
    assert_eq!(render(), render());
}

/// The pass ends of a run that never converges (one noisy tile), with or without growing passes.
fn pass_ends(settings: AdaptiveSettings, growing: bool, longest: Option<u32>) -> Vec<u32> {
    let run = AdaptiveRun::new(settings, 16, 16).expect("valid");
    let mut run = if growing {
        run.with_growing_passes()
    } else {
        run
    };
    let value = |x: u32, y: u32, s: u32| Vec3::splat(unit(y * 16 + x, s));
    let (mut sum, mut half) = (vec![Vec3::ZERO; 256], vec![Vec3::ZERO; 256]);
    let mut ends = Vec::new();
    loop {
        let next = match longest {
            Some(longest) => run.next_pass_within(longest),
            None => run.next_pass(),
        };
        let Some(pass) = next else {
            break;
        };
        assert!(pass.spp <= run.largest_pass(), "pass {} too long", pass.spp);
        trace_pass(&pass, 16, &value, &mut sum, &mut half);
        run.finish_pass(&sum, &half, 1.0);
        ends.push(run.samples_done());
    }
    ends
}

#[test]
fn growing_passes_double_to_the_minimum_then_take_an_eighth_of_an_octave() {
    let mut expected: Vec<u32> = vec![16, 32, 64, 128, 256, 512];
    let mut done = 512_u32;
    for (step, until) in [(64, 1024), (128, 2048), (256, 4096), (512, 8192)] {
        while done < until {
            done += step;
            expected.push(done);
        }
    }
    let ends = pass_ends(settings(16, 512, 8192, 1e-6), true, None);
    assert_eq!(ends.len(), 38);
    assert_eq!(ends, expected);
}

#[test]
fn growing_passes_with_a_pass_as_long_as_the_minimum() {
    let mut expected: Vec<u32> = (1..=16).map(|k| k * 64).collect();
    for (step, until) in [(128, 2048), (256, 4096), (512, 8192)] {
        let mut done = *expected.last().expect("not empty");
        while done < until {
            done += step;
            expected.push(done);
        }
    }
    assert_eq!(
        pass_ends(settings(64, 64, 8192, 1e-6), true, None),
        expected
    );
}

#[test]
fn growing_passes_stay_multiples_of_an_odd_pass_size_and_end_at_the_cap() {
    let ends = pass_ends(settings(5, 15, 60, 1e-6), true, None);
    let mut before = 0;
    for &end in &ends {
        assert_eq!((end - before) % 5, 0, "pass ending at {end}");
        before = end;
    }
    assert_eq!(ends.last(), Some(&60));
}

#[test]
fn a_zero_sized_frame_has_no_pass_and_no_counts() {
    let mut run = AdaptiveRun::new(settings(16, 16, 64, 0.05), 0, 0).expect("valid");
    assert!(run.next_pass().is_none());
    assert_eq!(run.pixel_counts(), [] as [u32; 0]);
}

#[test]
fn a_one_pixel_frame_has_one_tile_of_one_pixel() {
    let mut run = AdaptiveRun::new(settings(16, 16, 64, 0.05), 1, 1).expect("valid");
    let pass = run.next_pass().expect("a pass");
    assert_eq!(pass.live.tile_rect(0), (0, 0, 1, 1));
}

/// An index past the last tile gives a clipped rectangle with
/// no area. Fails when an invalid index gets a real tile's rectangle (wrapped or clamped), or
/// when the last tile is not cut at the frame edge.
#[test]
fn a_tile_index_far_outside_the_frame_gives_a_clipped_rectangle() {
    // 40 x 20 pixels in tiles of 16: three columns and two rows, the last 8 x 4 pixels.
    let live = LiveTiles::all(40, 20, 16);
    let first = live.tile_rect(0);
    let last = live.tile_rect(5);
    assert_eq!(first, (0, 0, 16, 16));
    assert_eq!(last, (32, 16, 40, 20));
    let area = |(x0, y0, x1, y1): (u32, u32, u32, u32)| u64::from(x1 - x0) * u64::from(y1 - y0);
    assert_eq!((area(first), area(last)), (256, 32));
    for index in [6, 7, 8, u32::MAX] {
        let rect = live.tile_rect(index);
        let (x0, y0, x1, y1) = rect;
        assert!(x0 <= x1 && x1 <= 40, "tile {index}: x {x0}..{x1}");
        assert!(y0 <= y1 && y1 <= 20, "tile {index}: y {y0}..{y1}");
        assert_eq!(area(rect), 0, "tile {index}: {rect:?}");
    }
}

/// The run ends at the sample-index overflow step and its tiles stay live; an unchecked
/// add wraps and continues.
#[test]
fn a_run_stops_before_the_sample_index_overflows_and_keeps_its_tiles_live() {
    let mut run = AdaptiveRun::new(settings(16, 16, 64, 0.05), 16, 16)
        .expect("valid")
        .with_sample_offset(u32::MAX - 20);
    let first = run.next_pass().expect("a pass");
    assert_eq!(first.first_sample, u32::MAX - 20);
    run.finish_pass_with_tile_errors(&[f32::INFINITY]);
    assert!(
        run.next_pass().is_none(),
        "the next pass would pass u32::MAX"
    );
    assert!(!run.map().is_done(), "stopped by the index, not converged");
}

#[test]
fn without_growing_passes_every_pass_is_pass_spp_long() {
    let ends = pass_ends(settings(16, 512, 8192, 1e-6), false, None);
    assert_eq!(ends.len(), 512);
    assert!(ends.iter().zip(1_u32..).all(|(&end, k)| end == 16 * k));
}

#[test]
fn a_limit_shortens_growing_passes_in_whole_steps() {
    let limited = |longest| pass_ends(settings(16, 512, 8192, 1e-6), true, longest);

    let ends = limited(Some(100));
    let mut before = 0;
    for &end in &ends {
        assert!(end - before <= 96, "pass ending at {end}");
        assert_eq!((end - before) % 16, 0, "pass ending at {end}");
        before = end;
    }
    assert_eq!(
        ends.get(..9),
        Some(&[16, 32, 64, 128, 224, 320, 416, 512, 576][..])
    );
    assert_eq!(ends.last(), Some(&8192));

    for longest in [0, 15] {
        let ends = limited(Some(longest));
        assert_eq!(ends.len(), 512, "limit {longest}");
        assert!(ends.iter().zip(1_u32..).all(|(&end, k)| end == 16 * k));
    }

    let free = limited(None);
    assert_eq!(free.len(), 38);
    assert_eq!(limited(Some(u32::MAX)), free);

    // Asked again with another limit before the pass is finished.
    let mut run = AdaptiveRun::new(settings(16, 512, 8192, 1e-6), 16, 16)
        .expect("valid")
        .with_growing_passes();
    for _ in 0..3 {
        run.next_pass().expect("a pass");
        run.finish_pass_with_tile_errors(&[]);
    }
    assert_eq!(run.samples_done(), 64);
    let short = run.next_pass_within(0).expect("a short pass");
    assert_eq!((short.first_sample, short.spp), (64, 16));
    let long = run.next_pass().expect("the run's own pass");
    assert_eq!((long.first_sample, long.spp), (64, 64));
    run.finish_pass_with_tile_errors(&[]);
    assert_eq!(run.samples_done(), 128);
}

#[test]
fn a_new_cap_continues_the_run_and_keeps_stopped_tiles_stopped() {
    let mut run = AdaptiveRun::new(settings(16, 16, 64, 0.05), WIDTH, HEIGHT).expect("valid");
    let pixels = (WIDTH * HEIGHT) as usize;
    let (mut sum, mut half) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
    while let Some(pass) = run.next_pass() {
        trace_pass(&pass, WIDTH, &clean_left_noisy_right, &mut sum, &mut half);
        run.finish_pass(&sum, &half, 1.0);
    }
    assert!(run.next_pass().is_none());

    assert_eq!(run.set_max_spp(96), Ok(()));
    let pass = run.next_pass().expect("the run goes on");
    assert_eq!((pass.first_sample, pass.spp), (64, 16));
    assert_eq!(pass.live.indices(), [1, 2]);
    assert_eq!(run.pixel_spp(0, 0), 16);

    assert_eq!(
        run.set_max_spp(8),
        Err(AdaptiveSettingsError::SampleCounts {
            pass_spp: 16,
            min_spp: 16,
            max_spp: 8,
        })
    );
    assert_eq!(run.settings().max_spp, 96);
    assert_eq!(run.next_pass(), Some(pass));

    assert_eq!(run.set_max_spp(96), Ok(()));
    run.finish_pass(&sum, &half, 1.0);
    assert_eq!(run.samples_done(), 64, "the pending pass was dropped");
}

#[test]
fn the_running_sum_gives_every_pixel_its_own_mean_at_one_count() {
    let mut run = AdaptiveRun::new(settings(16, 16, 64, 0.05), WIDTH, HEIGHT).expect("valid");
    let pixels = (WIDTH * HEIGHT) as usize;
    let (mut sum, mut half) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
    while let Some(pass) = run.next_pass() {
        trace_pass(&pass, WIDTH, &clean_left_noisy_right, &mut sum, &mut half);
        run.finish_pass(&sum, &half, 1.0);
    }

    let mut out = Vec::new();
    run.running_sum_into(&sum, &mut out);
    let storage = out.as_ptr();
    run.running_sum_into(&sum, &mut out);
    assert_eq!(out.as_ptr(), storage, "the storage is reused");

    assert_eq!(out.len(), 768);
    for (index, (total, mean)) in out.iter().zip(run.resolve(&sum)).enumerate() {
        let got = *total / 64.0;
        assert!(
            (got - mean).abs().max_element() <= 1e-5 * mean.abs().max_element(),
            "pixel {index}: {got} vs {mean}"
        );
    }
    assert_eq!(out[3], Vec3::splat(32.0));
    let width = WIDTH as usize;
    for (index, (total, own)) in out.iter().zip(&sum).enumerate() {
        if index % width >= 16 {
            assert_eq!(total, own, "pixel {index} of a live tile");
        }
    }

    let fresh = AdaptiveRun::new(settings(16, 16, 64, 0.05), WIDTH, HEIGHT).expect("valid");
    fresh.running_sum_into(&sum, &mut out);
    assert_eq!(out, sum, "no pass yet: copied");
    run.running_sum_into(&sum[..10], &mut out);
    assert_eq!(out.len(), 10);
}
