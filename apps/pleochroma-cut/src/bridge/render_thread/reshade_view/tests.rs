//! Tests of the instant-lighting cache of the Ray-Traced view: when it is wanted, built and
//! dropped, that a change of lighting keeps it, and that a re-light changes the picture. No
//! adapter needed.

use super::*;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::raytracer::{BACKDROP_GREY, LightingPreset},
    renderer::engine::RenderEngine,
};

const SIZE: (u32, u32) = (24, 24);
const TAPS: u32 = 4;

fn light_tent() -> EnvironmentSource<'static> {
    LightingPreset::LightTent
        .studio(1.0, 0.4, 0.35)
        .with_backdrop(BACKDROP_GREY)
}

fn daylight() -> EnvironmentSource<'static> {
    LightingPreset::Daylight
        .studio(1.6, 0.4, 0.35)
        .with_backdrop(BACKDROP_GREY)
}

/// Runs `check` on a Ray-Traced view of the standard brilliant in `material` under `environment`.
fn with_view<R>(
    material: &GemMaterial,
    environment: EnvironmentSource<'static>,
    check: impl FnOnce(&RayView<'_>) -> R,
) -> R {
    with_view_words(material, environment, &[], check)
}

/// [`with_view`] with the requested surface `words`.
fn with_view_words<R>(
    material: &GemMaterial,
    environment: EnvironmentSource<'static>,
    words: &[FacetSurface],
    check: impl FnOnce(&RayView<'_>) -> R,
) -> R {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.3, 0.4, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let view = RayView {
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
        surface_words: words,
        material,
        max_bounces: 6,
        environment,
        scene_generation: 1,
    };
    check(&view)
}

fn spinel() -> GemMaterial {
    GemMaterial::by_name("Spinel").expect("Spinel is a built-in material")
}

fn want(pose: u64, converged: bool) -> ReshadeWanted {
    ReshadeWanted {
        applies: true,
        pose,
        converged,
        size: SIZE,
    }
}

fn never() -> AtomicBool {
    AtomicBool::new(false)
}

fn ray_engine() -> EngineSpec {
    EngineSpec {
        engine: RenderEngine::RayTraced,
        ..EngineSpec::default()
    }
}

/// The job of scene `generation` (a lighting change is a new scene generation, which keys the
/// Ray-Traced engine's prepared scene).
fn job(taps: u32, generation: u64) -> RelightJob<'static> {
    RelightJob {
        engine: ray_engine(),
        generation,
        shared_hdr: None,
        taps,
    }
}

fn blank() -> Vec<Vec3> {
    vec![Vec3::ZERO; (SIZE.0 * SIZE.1) as usize]
}

fn centre(accum: &[Vec3]) -> Vec3 {
    accum[(SIZE.1 / 2 * SIZE.0 + SIZE.0 / 2) as usize]
}

#[test]
fn the_feature_needs_the_preference_the_ray_engine_and_no_remote_lane() {
    assert!(possible(true, true, false));
    assert!(!possible(false, true, false), "preference off");
    assert!(!possible(true, false, false), "Path-Traced");
    assert!(!possible(true, true, true), "a remote lane is involved");
    assert!(in_final(RenderPhase::Final));
    assert!(!in_final(RenderPhase::Moving));
    assert!(!in_final(RenderPhase::Bootstrap));
}

/// Off means identical: a view the feature does not apply to (the preference off, another engine,
/// another phase) never asks for a build and never holds a cache, whatever the picture does.
#[test]
fn a_view_the_feature_does_not_apply_to_never_builds_or_holds_anything() {
    let mut held = ReshadeView::default();
    for pose in 1..4 {
        let off = ReshadeWanted {
            applies: false,
            ..want(pose, true)
        };
        assert!(!held.sync(off), "pose {pose}");
        assert!(!held.holds(pose));
        assert_eq!(held.built_bytes(), 0);
    }
}

#[test]
fn the_cache_waits_for_a_finished_picture_and_a_lighting_change_keeps_it() {
    let material = spinel();
    with_view(&material, light_tent(), |ray| {
        let mut held = ReshadeView::default();
        assert!(!held.sync(want(1, false)), "taps still coming in");
        assert!(held.sync(want(1, true)), "the picture is finished");
        assert!(held.build(ray, &never()));
        assert!(held.holds(1));
        assert!(held.built_bytes() > 0);
        let bytes = held.built_bytes();

        // A lighting edit leaves the pose number alone: nothing is due and nothing is dropped.
        assert!(!held.sync(want(1, false)));
        assert!(!held.sync(want(1, true)));
        assert!(held.holds(1) && held.is_built());
        assert_eq!(held.built_bytes(), bytes);
        assert!(!held.holds(2), "not the cache of another pose");
    });
}

#[test]
fn a_pose_change_a_new_size_or_a_view_it_no_longer_applies_to_drops_the_cache() {
    let material = spinel();
    with_view(&material, light_tent(), |ray| {
        for dropped_by in ["pose", "size", "applies"] {
            let mut held = ReshadeView::default();
            assert!(held.sync(want(1, true)));
            assert!(held.build(ray, &never()), "{dropped_by}");
            let next = match dropped_by {
                "pose" => want(2, true),
                "size" => ReshadeWanted {
                    size: (SIZE.0 + 1, SIZE.1),
                    ..want(1, true)
                },
                _ => ReshadeWanted {
                    applies: false,
                    ..want(1, true)
                },
            };
            held.sync(next);
            assert!(!held.is_built(), "{dropped_by} drops the cache at once");
            assert_eq!(held.built_bytes(), 0);
        }
    });
}

#[test]
fn a_stone_the_cache_cannot_serve_is_refused_until_the_pose_changes() {
    let mut opal = spinel();
    opal.name = "Precious Opal (White)".to_owned();
    with_view(&opal, light_tent(), |ray| {
        let mut held = ReshadeView::default();
        assert!(held.sync(want(1, true)));
        assert!(!held.build(ray, &never()));
        assert!(held.is_refused());
        assert!(!held.sync(want(1, true)), "no second attempt");
        assert!(!held.holds(1));
        // Another pose forgives it.
        assert!(held.sync(want(2, true)));
        assert!(!held.is_refused());
    });
}

/// A ground surface word is a frosted facet in every Ray-Traced frame of the cut app.
#[test]
fn a_ground_word_reaches_the_frame_a_re_light_draws() {
    let material = spinel();
    let ground = [FacetSurface::ground(0.3, 1.0)];
    with_view_words(&material, light_tent(), &ground, |ray| {
        ray.with_frame((1, 0), |frame| {
            assert!(frame.ray_surface_words[0].is_ground());
            assert_eq!(frame.facet_finishes[0], FacetFinish::Frosted);
            assert!(frame.surface.is_ideal(), "the engine still ignores polish");
        });
        // The path cache refuses a frosted stone, so there is nothing to re-light from.
        let mut held = ReshadeView::default();
        assert!(held.sync(want(1, true)));
        assert!(!held.build(ray, &never()));
        assert!(held.is_refused());
        let mut engine = EngineAccumulator::default();
        let mut accum = blank();
        assert_eq!(
            held.relight(ray, &mut engine, &job(TAPS, 1), &mut accum, &never()),
            Relight::Unavailable
        );
    });
    // The same view without the word still builds a cache.
    with_view(&material, light_tent(), |ray| {
        ray.with_frame((1, 0), |frame| {
            assert_eq!(frame.ray_surface_words.len(), 0);
            assert_eq!(frame.facet_finishes.len(), 0);
        });
        let mut held = ReshadeView::default();
        assert!(held.sync(want(1, true)));
        assert!(held.build(ray, &never()));
        assert!(held.is_built());
    });
}

#[test]
fn a_cancelled_build_leaves_nothing_and_is_tried_again() {
    let material = spinel();
    with_view(&material, light_tent(), |ray| {
        let mut held = ReshadeView::default();
        assert!(held.sync(want(1, true)));
        assert!(!held.build(ray, &AtomicBool::new(true)));
        assert!(!held.is_built());
        assert!(!held.is_refused(), "a cancel is not a refusal");
        assert!(held.sync(want(1, true)), "the next frame asks again");
        assert!(held.build(ray, &never()));
    });
}

#[test]
fn a_new_lighting_re_lights_the_stone_from_the_same_tiles() {
    let material = spinel();
    let mut held = ReshadeView::default();
    let mut engine = EngineAccumulator::default();
    assert!(held.sync(want(1, true)));
    let tent = with_view(&material, light_tent(), |ray| {
        assert!(held.build(ray, &never()));
        let mut accum = blank();
        let outcome = held.relight(ray, &mut engine, &job(TAPS, 1), &mut accum, &never());
        assert_eq!(outcome, Relight::Done);
        accum
    });
    let bytes = held.built_bytes();
    let day = with_view(&material, daylight(), |ray| {
        let mut accum = blank();
        let outcome = held.relight(ray, &mut engine, &job(TAPS, 2), &mut accum, &never());
        assert_eq!(outcome, Relight::Done);
        accum
    });
    assert_eq!(held.built_bytes(), bytes, "new lighting builds nothing");
    assert!(held.holds(1));
    assert!(tent.iter().chain(&day).all(|pixel| pixel.is_finite()));
    assert!(centre(&tent).y > 0.0, "the stone has light");
    assert!(centre(&day).y > 0.0);
    let changed = tent
        .iter()
        .zip(&day)
        .filter(|(a, b)| (a.y - b.y).abs() > 1.0e-3 * a.y.max(1.0e-6))
        .count();
    assert!(
        changed > 20,
        "another preset and exposure: {changed} pixels differ"
    );
}

#[test]
fn the_picture_is_a_sum_of_taps_for_the_display_to_divide() {
    let material = spinel();
    let mut held = ReshadeView::default();
    let mut engine = EngineAccumulator::default();
    assert!(held.sync(want(1, true)));
    with_view(&material, light_tent(), |ray| {
        assert!(held.build(ray, &never()));
        let mut four = blank();
        let mut eight = blank();
        assert_eq!(
            held.relight(ray, &mut engine, &job(4, 1), &mut four, &never()),
            Relight::Done
        );
        assert_eq!(
            held.relight(ray, &mut engine, &job(8, 1), &mut eight, &never()),
            Relight::Done
        );
        // The stone pixel is the same mean times the tap count: twice the taps, twice the sum.
        assert_eq!(centre(&eight), centre(&four) * 2.0);
        let mut short = vec![Vec3::ZERO; blank().len() - 1];
        assert_eq!(
            held.relight(ray, &mut engine, &job(TAPS, 1), &mut short, &never()),
            Relight::Unavailable
        );
    });
}

#[test]
fn with_nothing_held_a_re_light_leaves_the_picture_to_the_ordinary_pass() {
    let material = spinel();
    with_view(&material, light_tent(), |ray| {
        let mut held = ReshadeView::default();
        let mut engine = EngineAccumulator::default();
        let mut accum = blank();
        assert_eq!(
            held.relight(ray, &mut engine, &job(TAPS, 1), &mut accum, &never()),
            Relight::Unavailable
        );
        assert!(accum.iter().all(|pixel| *pixel == Vec3::ZERO), "untouched");
    });
}

#[test]
fn a_cancelled_re_light_says_so() {
    let material = spinel();
    let mut held = ReshadeView::default();
    let mut engine = EngineAccumulator::default();
    assert!(held.sync(want(1, true)));
    with_view(&material, light_tent(), |ray| {
        assert!(held.build(ray, &never()));
        let mut accum = blank();
        assert_eq!(
            held.relight(
                ray,
                &mut engine,
                &job(TAPS, 1),
                &mut accum,
                &AtomicBool::new(true),
            ),
            Relight::Cancelled
        );
        assert!(held.is_built(), "the tiles survive a cancelled pass");
    });
}

#[test]
fn a_re_light_writes_every_pixel_whatever_the_buffer_held() {
    let material = spinel();
    let mut held = ReshadeView::default();
    let mut engine = EngineAccumulator::default();
    assert!(held.sync(want(1, true)));
    with_view(&material, light_tent(), |ray| {
        assert!(held.build(ray, &never()));
        let mut zeroed = blank();
        let mut dirty = vec![Vec3::splat(-9.0); blank().len()];
        for accum in [&mut zeroed, &mut dirty] {
            assert_eq!(
                held.relight(ray, &mut engine, &job(TAPS, 1), accum, &never()),
                Relight::Done
            );
        }
        let bits = |accum: &[Vec3]| -> Vec<[u32; 3]> {
            accum
                .iter()
                .map(|pixel| pixel.to_array().map(f32::to_bits))
                .collect()
        };
        assert_eq!(bits(&zeroed), bits(&dirty));
    });
}
