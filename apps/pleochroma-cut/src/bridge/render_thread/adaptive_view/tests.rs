//! Tests of the adaptive viewport view: the rules that decide when it applies, the run's life
//! (start, reset, restart), and a real CPU run over a small stone.

use super::*;
use crate::bridge::render_thread::gpu_backend::PassStage;
use crate::bridge::adaptive_tiles::TileGauge;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, build_plane_soa, surface::SurfaceScene},
    },
    renderer::{
        adaptive::{AdaptiveRun, LiveTiles, Pass},
        cpu_frame::trace_live_tiles_surface,
        frame_scene::{FrameScene, SampleRange, StoneExtras},
    },
};
use std::sync::atomic::Ordering;

/// A frame of 3 x 3 tiles: the stone fills the middle, the corners are background.
const SIZE: (u32, u32) = (48, 48);

/// Runs `check` on a frame of the standard brilliant in a daylight studio.
fn with_frame<R>(check: impl FnOnce(&BackendFrame<'_>) -> R) -> R {
    with_frame_of(&spinel(), check)
}

fn spinel() -> GemMaterial {
    GemMaterial::by_name("Spinel").expect("Spinel is a built-in material")
}

/// [`with_frame`] with the stone in `material`.
fn with_frame_of<R>(material: &GemMaterial, check: impl FnOnce(&BackendFrame<'_>) -> R) -> R {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.3, 0.4, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let frame = BackendFrame {
        width: SIZE.0,
        height: SIZE.1,
        yaw: 0.3,
        pitch: 0.4,
        distance: 5.0,
        camera: &camera,
        planes: &planes,
        tools: &[],
        fluorescence: Fluorescence::none(),
        facet_finishes: &[],
        surface: SurfaceScene::IDEAL,
        ray_surface_words: &[],
        material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        spp: 1,
        sample_offset: 0,
        scene_generation: None,
    };
    check(&frame)
}

fn want(reset: bool, first_pass_done: bool, cap: u32) -> Wanted {
    Wanted {
        applies: true,
        reset,
        first_pass_done,
        size: SIZE,
        cap,
    }
}

fn samples_done(view: &AdaptiveView) -> u32 {
    view.engaged
        .as_ref()
        .expect("a run is engaged")
        .run
        .samples_done()
}

#[test]
fn the_viewport_settings_are_valid_and_use_the_standard_preset() {
    for cap in 1..=130 {
        let settings = viewport_settings(cap, standard_target_noise());
        assert_eq!(settings.validate(), Ok(()), "cap {cap}");
        assert_eq!(settings.max_spp, cap);
    }
    for cap in [MIN_ADAPTIVE_CAP, 100, 128, 512, 4096] {
        let settings = viewport_settings(cap, standard_target_noise());
        assert_eq!(settings.min_spp, VIEWPORT_MIN_SPP, "cap {cap}");
        assert_eq!(settings.pass_spp, 16);
        assert_eq!(settings.tile, 16);
    }
    assert!(
        (standard_target_noise() - TARGET_NOISE_PRESETS[DEFAULT_TARGET_NOISE_PRESET].1).abs()
            < f32::EPSILON
    );
    assert_eq!(
        TARGET_NOISE_PRESETS[DEFAULT_TARGET_NOISE_PRESET].0,
        "Standard"
    );
}

#[test]
fn the_adaptive_path_applies_only_to_a_still_local_path_traced_view() {
    let still = RenderPhase::Final;
    assert!(applies(true, false, false, still));
    assert!(!applies(false, false, false, still), "preference off");
    assert!(!applies(true, true, false, still), "Ray-Traced");
    assert!(!applies(true, false, true, still), "a remote lane");
    assert!(!applies(true, false, false, RenderPhase::Moving));
    assert!(!applies(true, false, false, RenderPhase::Bootstrap));
}

#[test]
fn a_view_the_adaptive_path_does_not_apply_to_never_engages() {
    let mut view = AdaptiveView::default();
    for reset in [true, false, false] {
        let off = Wanted {
            applies: false,
            ..want(reset, true, 128)
        };
        assert!(!view.sync(off));
        assert!(!view.is_engaged());
        assert!(!view.is_finished());
        assert_eq!(view.samples_shown(), 0);
        assert_eq!(view.picture_samples(), 0);
    }
}

#[test]
fn a_run_starts_after_the_first_ordinary_pass_and_a_change_starts_it_over() {
    with_frame(|frame| {
        let cancel = AtomicBool::new(false);
        let mut view = AdaptiveView::default();

        // The frame of a reset has no ordinary pass yet: the ordinary path runs it.
        assert!(!view.sync(want(true, false, 128)));
        assert!(!view.is_engaged());
        // The next still frame starts the run, and keeps it.
        assert!(view.sync(want(false, true, 128)));
        assert!(view.sync(want(false, true, 128)));
        assert_eq!(samples_done(&view), 0);
        assert_eq!(
            view.picture_samples(),
            0,
            "no pass yet: the ordinary image shows"
        );
        assert_eq!(view.samples_shown(), 1);

        assert_eq!(
            view.trace_pass_on(None, frame, &cancel),
            PassOutcome::Traced
        );
        assert_eq!(samples_done(&view), 16);
        assert_eq!(view.samples_shown(), 16);
        assert!(view.picture_samples() > 0);
        assert!(
            view.sync(want(false, true, 128)),
            "kept while nothing changes"
        );
        assert_eq!(samples_done(&view), 16);

        // A pose, design, lighting or size change is a reset: the run is dropped, and the
        // new one starts from zero after the ordinary first pass.
        assert!(!view.sync(want(true, false, 128)));
        assert!(!view.is_engaged());
        assert!(view.sync(want(false, true, 128)));
        assert_eq!(samples_done(&view), 0);
        assert_eq!(view.picture_samples(), 0);

        // Another frame size starts the run over too.
        assert_eq!(
            view.trace_pass_on(None, frame, &cancel),
            PassOutcome::Traced
        );
        assert!(view.sync(Wanted {
            size: (32, 32),
            ..want(false, true, 128)
        }));
        assert_eq!(samples_done(&view), 0);

        // The preference going off, or the engine leaving the path tracer, drops it.
        let off = Wanted {
            applies: false,
            ..want(false, true, 128)
        };
        assert!(!view.sync(off));
        assert!(!view.is_engaged());
    });
}

#[test]
fn a_run_refused_for_its_settings_leaves_the_ordinary_accumulation_alone() {
    let mut view = AdaptiveView::with_target_noise(2.0);
    assert!(
        !view.sync(want(false, true, 128)),
        "a relative target of 2 is refused"
    );
    assert!(!view.is_engaged());
    assert!(!view.sync(want(false, true, 128)), "and stays refused");
    // A reset clears the refusal (the next accumulation tries again).
    assert!(!view.sync(want(true, false, 128)));
    assert!(!view.refused);
}

#[test]
fn a_cancelled_pass_leaves_the_run_and_its_buffers_untouched() {
    with_frame(|frame| {
        let mut view = AdaptiveView::default();
        assert!(view.sync(want(false, true, 128)));
        let cancel = AtomicBool::new(true);
        assert_eq!(
            view.trace_pass_on(None, frame, &cancel),
            PassOutcome::Cancelled
        );
        assert_eq!(samples_done(&view), 0);
        assert!(view.buffers.sum.iter().all(|value| *value == Vec3::ZERO));
        assert!(view.buffers.half_b.iter().all(|value| *value == Vec3::ZERO));
        assert_eq!(view.picture_samples(), 0);

        // The same pass is asked for again and traces once the cancellation is gone.
        cancel.store(false, Ordering::Relaxed);
        assert_eq!(
            view.trace_pass_on(None, frame, &cancel),
            PassOutcome::Traced
        );
        assert_eq!(samples_done(&view), 16);
    });
}

/// Fails when a cancel after the first staged tile costs more than the pass that was running.
#[test]
fn a_cpu_pass_cut_off_in_the_middle_leaves_the_run_as_it_was() {
    with_frame(|frame| {
        let calm = AtomicBool::new(false);
        let mut cut = AdaptiveView::default();
        let mut whole = AdaptiveView::default();
        for view in [&mut cut, &mut whole] {
            assert!(view.sync(want(false, true, 128)));
            for _ in 0..2 {
                assert_eq!(view.trace_pass_on(None, frame, &calm), PassOutcome::Traced);
            }
        }
        let (sum, half_b) = (cut.buffers.sum.clone(), cut.buffers.half_b.clone());
        let cancel = AtomicBool::new(false);
        // One thread and nine tiles; the hook cuts the pass after the first staged one.
        let outcome = cut.trace_pass_with(
            None,
            frame,
            None,
            &cancel,
            |frame, pass, stage, cache, cancel| {
                cpu_pass::trace_live_pass_tiles(
                    frame,
                    pass,
                    stage,
                    cache,
                    (cancel, 1, &TileGauge::default(), &mut || {
                        cancel.store(true, Ordering::Relaxed);
                    }),
                )
            },
        );
        assert_eq!(outcome, PassOutcome::Cancelled);
        assert!(cut.is_engaged());
        assert_eq!(samples_done(&cut), 32);
        assert_eq!(cut.buffers.sum, sum);
        assert_eq!(cut.buffers.half_b, half_b);
        assert!(
            cut.buffers
                .stage
                .iter()
                .any(|&(total, _)| total != Vec3::ZERO),
            "a tile was traced"
        );

        for view in [&mut cut, &mut whole] {
            assert_eq!(view.trace_pass_on(None, frame, &calm), PassOutcome::Traced);
            assert_eq!(samples_done(view), 48);
        }
        assert_eq!(cut.buffers.sum, whole.buffers.sum);
        assert_eq!(cut.buffers.half_b, whole.buffers.half_b);
    });
}

/// Fails when the staged pairs are added anywhere but to the pixels of the live tiles.
#[test]
fn a_finished_stage_is_added_only_where_tiles_are_live() {
    let pass = Pass {
        first_sample: 0,
        spp: 1,
        live: LiveTiles::from_indices(48, 48, 16, vec![4]),
    };
    let nine = (Vec3::splat(9.0), Vec3::splat(9.0));
    let mut stage = vec![nine; 2304];
    let pairs = vec![(Vec3::ONE, Vec3::splat(0.5)); 256];
    cpu_pass::stage_tile(&pass, 0, &pairs, &mut stage);
    let written = stage.clone();
    cpu_pass::stage_tile(&pass, 0, &pairs, &mut stage);
    cpu_pass::stage_tile(&pass, 1, &pairs, &mut stage);
    assert_eq!(stage, written);

    let mut sum = vec![Vec3::splat(2.0); 2304];
    let mut half_b = sum.clone();
    cpu_pass::commit_stage(&pass, &stage, (&mut sum, &mut half_b));
    for (pixel, (total, odd)) in sum.iter().zip(&half_b).enumerate() {
        let inside = (16..32).contains(&(pixel % 48)) && (16..32).contains(&(pixel / 48));
        let (want_sum, want_half) = if inside { (3.0, 2.5) } else { (2.0, 2.0) };
        assert_eq!(*total, Vec3::splat(want_sum), "pixel {pixel}");
        assert_eq!(*odd, Vec3::splat(want_half), "pixel {pixel}");
    }
}

/// Fails if the real viewport pass holds more than four tile buffers per thread, or if merging
/// tile by tile changes a sum a tile's stop depends on.
#[test]
fn a_view_pass_holds_four_tiles_per_thread_and_stops_tiles_as_the_reference_does() {
    with_frame(|frame| {
        let cancel = AtomicBool::new(false);
        let mut produced =
            AdaptiveRun::new(viewport_settings(64, 0.9), SIZE.0, SIZE.1).expect("valid settings");
        let mut reference = produced.clone();
        let reference_frame = FrameScene {
            camera: frame.camera,
            width: frame.width,
            height: frame.height,
            planes: frame.planes,
            facet_finishes: frame.facet_finishes,
            material: frame.material,
            max_bounces: frame.max_bounces,
            environment: frame.environment,
        };
        let plane_soa = build_plane_soa(frame.planes);
        let pixels = (SIZE.0 * SIZE.1) as usize;
        let (mut sum, mut half_b) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
        let (mut want_sum, mut want_half) = (sum.clone(), half_b.clone());
        let gauge = TileGauge::default();
        let mut stage = Vec::new();
        while let Some(pass) = produced.next_pass() {
            assert_eq!(
                reference.next_pass().as_ref(),
                Some(&pass),
                "the same tiles go on"
            );
            // One thread: at most four of the nine tiles are alive.
            let ended = cpu_pass::trace_live_pass_tiles(
                frame,
                &pass,
                &mut stage,
                None,
                (&cancel, 1, &gauge, &mut || {}),
            );
            assert!(matches!(ended, cpu_pass::CpuPass::Finished(_)));
            cpu_pass::commit_stage(&pass, &stage, (&mut sum, &mut half_b));
            trace_live_tiles_surface(
                &reference_frame,
                StoneExtras {
                    tools: frame.tools,
                    fluorescence: frame.fluorescence,
                    surface: frame.surface,
                },
                &plane_soa,
                &pass.live,
                SampleRange::new(pass.first_sample, pass.spp),
                &mut want_sum,
                &mut want_half,
            )
            .expect("a valid frame");
            assert_eq!(sum, want_sum);
            assert_eq!(half_b, want_half);
            produced.finish_pass(&sum, &half_b, CHECK_SCALE);
            reference.finish_pass(&want_sum, &want_half, CHECK_SCALE);
        }
        assert_eq!(reference.next_pass(), None);
        assert_eq!(produced.pixel_counts(), reference.pixel_counts());
        // Four tiles of 16 x 16 pixels, two colors of three floats each.
        assert!(gauge.peak_bytes() > 0 && gauge.peak_bytes() <= 4 * 16 * 16 * 24);
        assert_eq!(gauge.live_bytes(), 0);
    });
}

#[test]
fn a_cpu_viewport_run_stops_background_tiles_before_the_cap_and_shows_each_pixels_own_mean() {
    const CAP: u32 = 64;
    with_frame(|frame| {
        let cancel = AtomicBool::new(false);
        // A loose target: the empty corners of the frame are clean after the minimum. A tile
        // stops only when its eight neighbours are within twice the target, and every corner of
        // this 3 x 3 frame touches the stone's tile, whose worst pixel reads near 1 on the
        // relative scale; 0.9 puts that limit at 1.8.
        let mut view = AdaptiveView::with_target_noise(0.9);
        assert!(view.sync(want(false, true, CAP)));
        for _ in 0..=CAP {
            if view.is_finished() {
                break;
            }
            assert_eq!(
                view.trace_pass_on(None, frame, &cancel),
                PassOutcome::Traced
            );
        }
        assert!(view.is_finished());
        assert_eq!(view.samples_shown(), CAP, "finished reads as the full cap");
        assert_eq!(
            view.trace_pass_on(None, frame, &cancel),
            PassOutcome::Finished
        );

        let engaged = view.engaged.as_ref().expect("a run is engaged");
        let counts = engaged.run.pixel_counts();
        assert_eq!(counts.len(), (SIZE.0 * SIZE.1) as usize);
        assert!(
            counts
                .iter()
                .all(|&count| (VIEWPORT_MIN_SPP..=CAP).contains(&count)),
            "no tile stops before the minimum or runs past the cap"
        );
        assert!(
            counts.iter().any(|&count| count < CAP),
            "some tile stopped before the cap"
        );

        // The picture shows every pixel's sum over that pixel's own count.
        let mut picture = Vec::new();
        view.write_sum(&mut picture);
        assert_eq!(picture.len(), counts.len());
        let samples = f32::from(u16::try_from(view.picture_samples()).expect("a small count"));
        for ((shown, sum), &count) in picture.iter().zip(&view.buffers.sum).zip(&counts) {
            let count = f32::from(u16::try_from(count).expect("a small count"));
            let (shown, own) = (*shown / samples, *sum / count);
            assert!(
                (shown - own).abs().max_element() <= 1e-5 * own.abs().max_element(),
                "{shown} vs {own}"
            );
        }
        // The sample counts add up to what was traced.
        let traced: u64 = counts.iter().map(|&count| u64::from(count)).sum();
        assert_eq!(traced, engaged.run.samples_traced());
    });
}

/// A material the CPU tracer refuses.
fn broken_material() -> GemMaterial {
    spinel().with_scattering(0.5, f32::NAN)
}

/// Fails when a pass that traced nothing counts its samples.
#[test]
fn a_pass_that_cannot_be_traced_is_not_booked() {
    let cancel = AtomicBool::new(false);
    let mut view = AdaptiveView::default();
    assert!(view.sync(want(false, true, 128)));
    with_frame(|frame| {
        assert_eq!(
            view.trace_pass_on(None, frame, &cancel),
            PassOutcome::Traced
        );
    });
    with_frame_of(&broken_material(), |frame| {
        assert_eq!(
            view.trace_pass_on(None, frame, &cancel),
            PassOutcome::Refused
        );
    });
    assert!(!view.is_engaged());
    assert_eq!(view.picture_samples(), 0);
    assert!(!view.sync(want(false, true, 128)), "given up");
    assert!(!view.sync(want(true, false, 128)));
    assert!(view.sync(want(false, true, 128)), "a reset tries again");
    assert_eq!(samples_done(&view), 0);
}

/// One CPU pass with one thread and an empty stage.
fn tiles_once(frame: &BackendFrame<'_>, pass: &Pass, cancelled: bool) -> cpu_pass::CpuPass {
    cpu_pass::trace_live_pass_tiles(
        frame,
        pass,
        &mut Vec::new(),
        None,
        (
            &AtomicBool::new(cancelled),
            1,
            &TileGauge::default(),
            &mut || {},
        ),
    )
}

/// Fails when a pass that traced nothing reads as finished although there was something to add.
#[test]
fn a_cpu_pass_says_why_it_traced_nothing() {
    let pass = |spp, live| Pass {
        first_sample: 0,
        spp,
        live,
    };
    let all = || LiveTiles::all(48, 48, 16);
    let nothing = cpu_pass::CpuPass::Finished(FrameSolveReport::default());
    with_frame(|frame| {
        assert_eq!(
            tiles_once(frame, &pass(1, LiveTiles::all(32, 32, 16)), false),
            cpu_pass::CpuPass::Unavailable(
                "the live tiles describe another frame size".to_owned()
            )
        );
        assert_eq!(tiles_once(frame, &pass(0, all()), false), nothing);
        let none = LiveTiles::from_indices(48, 48, 16, vec![]);
        assert_eq!(tiles_once(frame, &pass(1, none), false), nothing);
        assert_eq!(
            tiles_once(frame, &pass(1, all()), true),
            cpu_pass::CpuPass::Cancelled
        );
    });
    with_frame_of(&broken_material(), |frame| {
        let ended = tiles_once(frame, &pass(1, all()), false);
        assert!(
            matches!(&ended, cpu_pass::CpuPass::Unavailable(reason) if !reason.is_empty()),
            "{ended:?}"
        );
    });
}

#[test]
fn only_a_traced_pass_lands() {
    assert!(PassOutcome::Traced.landed());
    assert!(PassOutcome::Finished.landed());
    assert!(!PassOutcome::Cancelled.landed());
    assert!(!PassOutcome::Refused.landed());
    assert!(!PassOutcome::Dropped.landed());
}

/// The sums of a run are thrown away with it, the settings are not refused, and a new run is
/// traced by the processor.
#[test]
fn an_adaptive_pass_whose_card_fails_drops_the_run() {
    with_frame(|frame| {
        let cancel = AtomicBool::new(false);
        let mut view = AdaptiveView::default();
        assert!(view.sync(want(true, true, 128)));
        assert_eq!(
            view.trace_pass_on(None, frame, &cancel),
            PassOutcome::Traced
        );

        let mut viewport = ViewportGpu::without_card();
        viewport.fail_passes_at(Some(PassStage::BeforeRadiance));
        let outcome = view.trace_pass_on(Some((&mut viewport, false)), frame, &cancel);
        assert_eq!(outcome, PassOutcome::Dropped);
        assert!(!outcome.landed());
        assert!(!view.is_engaged());

        assert!(view.sync(want(false, true, 128)));
        viewport.fail_passes_at(None);
        assert_eq!(
            view.trace_pass_on(Some((&mut viewport, false)), frame, &cancel),
            PassOutcome::Traced
        );
    });
}

#[test]
fn a_view_without_a_traced_pass_has_no_picture_of_its_own() {
    let mut view = AdaptiveView::default();
    let mut out = vec![Vec3::ONE];
    view.write_sum(&mut out);
    assert_eq!(view.picture_samples(), 0);
    assert_eq!(out, [] as [Vec3; 0]);

    assert!(view.sync(want(false, true, 128)));
    out = vec![Vec3::ONE];
    view.write_sum(&mut out);
    assert_eq!(view.picture_samples(), 0);
    assert_eq!(out, vec![Vec3::ZERO; 2304]);

    with_frame(|frame| {
        assert_eq!(
            view.trace_pass_on(None, frame, &AtomicBool::new(false)),
            PassOutcome::Traced
        );
    });
    out = vec![Vec3::ONE];
    view.write_sum(&mut out);
    assert_eq!(view.picture_samples(), 16);
    assert_eq!(out.len(), 2304);
    assert!(out.iter().any(|value| *value != Vec3::ZERO));
}

#[test]
fn a_pass_is_as_long_as_the_time_between_two_pictures_allows() {
    assert_eq!(longest_pass(None), 0);
    assert_eq!(longest_pass(Some(Duration::from_micros(900))), 133);
    assert_eq!(longest_pass(Some(DENOISE_MIN_INTERVAL)), 1);
    assert_eq!(longest_pass(Some(Duration::from_secs(1))), 0);
    assert_eq!(longest_pass(Some(Duration::ZERO)), u32::MAX);
    assert_eq!(longest_pass(Some(Duration::from_nanos(1))), 120_000_000);
}

/// Fails when a new still pose allocates its sums again or starts from the old ones.
#[test]
fn a_new_run_takes_the_buffers_of_the_last_one() {
    let mut view = AdaptiveView::default();
    assert!(view.sync(want(false, true, 128)));
    with_frame(|frame| {
        assert_eq!(
            view.trace_pass_on(None, frame, &AtomicBool::new(false)),
            PassOutcome::Traced
        );
    });
    let sum = view.buffers.sum.as_ptr();
    let half_b = view.buffers.half_b.as_ptr();
    assert!(!view.sync(want(true, false, 128)));
    assert!(view.sync(want(false, true, 128)));
    assert_eq!(view.buffers.sum.as_ptr(), sum);
    assert_eq!(view.buffers.half_b.as_ptr(), half_b);
    assert_eq!(view.buffers.sum, vec![Vec3::ZERO; 2304]);
    assert_eq!(view.buffers.half_b, vec![Vec3::ZERO; 2304]);
    assert_eq!(samples_done(&view), 0);
}

/// Fails when the speed of one engine limits or lengthens a pass of the other. The card here
/// does nothing and declines, so no graphics card is touched.
#[test]
fn the_engine_that_traced_a_pass_is_the_one_that_is_measured() {
    with_frame(|frame| {
        let cancel = AtomicBool::new(false);
        let mut view = AdaptiveView::default();
        assert!(view.sync(want(false, true, 128)));
        assert_eq!(
            view.trace_pass_on(None, frame, &cancel),
            PassOutcome::Traced
        );
        let engaged = view.engaged.as_ref().expect("a run is engaged");
        assert!(engaged.cpu_sample.is_some());
        assert!(engaged.gpu_sample.is_none());

        let mut view = AdaptiveView::default();
        assert!(view.sync(want(false, true, 128)));
        let mut card = ViewportGpu::without_card();
        assert_eq!(
            view.trace_pass_on(Some((&mut card, true)), frame, &cancel),
            PassOutcome::Traced
        );
        assert_eq!(samples_done(&view), 16);
        let engaged = view.engaged.as_ref().expect("a run is engaged");
        assert!(engaged.cpu_sample.is_some());
        assert!(engaged.gpu_sample.is_none());
        assert!(!engaged.gpu_usable);
    });
}

/// Fails when a change of the sample count throws traced samples away.
#[test]
fn a_new_sample_count_keeps_the_adaptive_samples() {
    with_frame(|frame| {
        let cancel = AtomicBool::new(false);
        let mut view = AdaptiveView::default();
        assert!(view.sync(want(false, true, 128)));
        for _ in 0..2 {
            assert_eq!(
                view.trace_pass_on(None, frame, &cancel),
                PassOutcome::Traced
            );
        }
        assert_eq!(samples_done(&view), 32);

        assert!(view.sync(want(false, true, 256)));
        assert_eq!(samples_done(&view), 32);
        assert!(!view.is_finished());

        assert!(view.sync(want(false, true, 32)));
        assert!(view.is_finished());
        assert_eq!(view.samples_shown(), 32);
        assert_eq!(
            view.trace_pass_on(None, frame, &cancel),
            PassOutcome::Finished
        );
        assert_eq!(samples_done(&view), 32);

        assert!(view.sync(want(false, true, 128)));
        assert!(!view.is_finished());
        assert_eq!(
            view.trace_pass_on(None, frame, &cancel),
            PassOutcome::Traced
        );
        assert_eq!(samples_done(&view), 48);
    });
}

#[test]
fn a_cap_the_run_cannot_take_ends_it() {
    let mut view = AdaptiveView::default();
    assert!(view.sync(want(false, true, 128)));
    with_frame(|frame| {
        assert_eq!(
            view.trace_pass_on(None, frame, &AtomicBool::new(false)),
            PassOutcome::Traced
        );
    });
    assert!(!view.sync(want(false, true, 20)));
    assert!(!view.is_engaged());
    assert!(view.sync(want(false, true, 128)));
    assert_eq!(samples_done(&view), 0);
}

#[test]
fn no_run_starts_below_the_smallest_cap() {
    for (cap, starts) in [(0, false), (63, false), (64, true), (4096, true)] {
        let mut view = AdaptiveView::default();
        assert_eq!(view.sync(want(false, true, cap)), starts, "cap {cap}");
    }
    let mut view = AdaptiveView::default();
    assert!(view.sync(want(false, true, MIN_ADAPTIVE_CAP)));
    with_frame(|frame| {
        for _ in 0..2 {
            assert_eq!(
                view.trace_pass_on(None, frame, &AtomicBool::new(false)),
                PassOutcome::Traced
            );
        }
    });
    assert!(view.sync(want(false, true, 32)), "the run that exists is kept");
    assert_eq!(samples_done(&view), 32);
}
