//! The label of a hand-built path, against hand numbers and against the class of a cell of
//! one leaf.

use super::*;
use crate::{
    color::metrics::{
        RigSky,
        ledger::{CellClass, cell_budget, test_stones::traced_leaf},
    },
    optics::raytracer::LightingPreset,
    renderer::env_map::EnvironmentMap,
};

/// The Grading tray with its 16 degree head, the dome about `+y`.
fn tray() -> EnvironmentSource<'static> {
    LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95)
}

fn lighting() -> AttributionLighting {
    AttributionLighting::new(tray())
}

/// The unit direction `deg` degrees from `+y` toward `+x`.
fn at_angle(deg: f32) -> Vec3 {
    let (sin, cos) = deg.to_radians().sin_cos();
    Vec3::new(sin, cos, 0.0)
}

/// A path that entered and left for good through a facet of the outward `normal` toward `dir`.
fn exiting(normal: Vec3, dir: Vec3) -> PathEvents {
    let exit = ExitEvent {
        facet: 1,
        normal,
        dir: dir.normalize(),
        bounce: 2,
    };
    PathEvents {
        first_facet: Some((0, true)),
        first_exit: Some(exit),
        final_exit: Some(exit),
        stay: StoneStay::Entered,
        termination: Some(PathTermination::Escaped),
        ..PathEvents::default()
    }
}

/// The class of `events` for an observer straight above the stone.
fn above(events: &PathEvents, light: &AttributionLighting) -> Option<SpectralClass> {
    classify_path(events, Vec3::Y, light)
}

const fn extinct(reason: ExtinctionReason) -> SpectralClass {
    SpectralClass::Extinct(reason)
}

/// 200 unit directions spread evenly over the sphere, from the top down.
fn sphere() -> impl Iterator<Item = Vec3> {
    (0..200_u16).map(|k| {
        let step = (f32::from(k) + 0.5) / 100.0;
        let y = 1.0 - step;
        let radius = ((1.0 - y) * (1.0 + y)).sqrt();
        let (sin, cos) = (f32::from(k) * 2.4).sin_cos();
        Vec3::new(radius * cos, y, radius * sin)
    })
}

#[test]
fn a_path_with_no_facet_event_is_a_miss() {
    assert_eq!(above(&PathEvents::default(), &lighting()), None);
}

#[test]
fn an_outside_reflection_is_glare_whatever_happened_after() {
    let events = PathEvents {
        first_facet: Some((4, false)),
        termination: Some(PathTermination::Escaped),
        ..PathEvents::default()
    };
    assert_eq!(
        above(&events, &lighting()),
        Some(SpectralClass::SurfaceGlare)
    );
}

#[test]
fn a_path_through_a_down_facing_facet_is_windowed() {
    for dir in [at_angle(5.0), Vec3::NEG_Y, Vec3::Y] {
        assert_eq!(
            above(&exiting(Vec3::NEG_Y, dir), &lighting()),
            Some(SpectralClass::Windowed),
            "{dir}"
        );
    }
}

#[test]
fn a_lit_path_outside_the_head_is_returned() {
    assert_eq!(
        above(&exiting(Vec3::Y, at_angle(40.0)), &lighting()),
        Some(SpectralClass::Returned)
    );
}

#[test]
fn a_path_into_the_head_is_observer_shadow() {
    assert_eq!(
        above(&exiting(Vec3::Y, Vec3::Y), &lighting()),
        Some(extinct(ExtinctionReason::ObserverShadow))
    );
}

/// The soft edge of the 16 degree head runs from the cosine of 18 to that of 14 degrees. At 15
/// degrees `t = (cos 15 - cos 18) / (cos 14 - cos 18) = 0.773` and the visibility
/// `1 - t^2 (3 - 2 t) = 0.131` is below 0.18; at 16 degrees `t = 0.530` and it is 0.454.
#[test]
fn the_head_edge_follows_the_luminance_factor() {
    let light = lighting();
    assert_eq!(
        above(&exiting(Vec3::Y, at_angle(15.0)), &light),
        Some(extinct(ExtinctionReason::ObserverShadow))
    );
    assert_eq!(
        above(&exiting(Vec3::Y, at_angle(16.0)), &light),
        Some(SpectralClass::Returned)
    );
}

/// Leaving downward through an up-facing facet reads the dark half of the dome: the former side
/// exit is now want of light.
#[test]
fn a_path_below_the_horizon_is_insufficient_illumination() {
    let down = Vec3::new(0.75_f32.sqrt(), -0.5, 0.0);
    assert_eq!(
        above(&exiting(Vec3::Y, down), &lighting()),
        Some(extinct(ExtinctionReason::InsufficientIllumination))
    );
}

/// The Grading tray seen along `-x` has its zenith along `+x`: a direction below the horizon of
/// the untilted dome is then lit, and one above it is dark.
#[test]
fn a_tilted_sky_reads_the_dome_about_its_own_axis() {
    let tilted = AttributionLighting::new(tray().for_viewer(Vec3::NEG_X));
    let low = exiting(Vec3::Y, Vec3::new(0.6, -0.8, 0.0));
    let high = exiting(Vec3::Y, Vec3::new(-0.6, 0.8, 0.0));
    assert_eq!(above(&low, &tilted), Some(SpectralClass::Returned));
    assert_eq!(
        above(&low, &lighting()),
        Some(extinct(ExtinctionReason::InsufficientIllumination))
    );
    assert_eq!(
        above(&high, &tilted),
        Some(extinct(ExtinctionReason::InsufficientIllumination))
    );
    assert_eq!(above(&high, &lighting()), Some(SpectralClass::Returned));
}

/// A black map gives white paper no light: every path through an up-facing facet is dark for
/// want of light, and a window stays a window.
#[test]
fn a_path_without_white_paper_is_insufficient_illumination() {
    let black = EnvironmentMap::uniform(16, 8, [0.0; 3]);
    let environment = EnvironmentSource::hdr(&black);
    assert!(metric_sky(&environment).is_none());
    let light = AttributionLighting::new(environment);
    assert_eq!(
        above(&exiting(Vec3::Y, at_angle(40.0)), &light),
        Some(extinct(ExtinctionReason::InsufficientIllumination))
    );
    assert_eq!(
        above(&exiting(Vec3::NEG_Y, at_angle(40.0)), &light),
        Some(SpectralClass::Windowed)
    );
}

/// Under a studio rig a direction that sees less than 0.18 of white paper, with and without
/// the head, is dark for want of light.
#[test]
fn an_unlit_exit_under_a_rig_is_insufficient_illumination() {
    for preset in [LightingPreset::DarkSpotlight, LightingPreset::Daylight] {
        let environment = preset.studio(1.0, 0.85, 0.95);
        let rig = RigSky::new(&environment).expect("the rig lights white paper");
        let dir = sphere()
            .find(|&dir| {
                dir.y > 0.0
                    && dir.y < 0.9
                    && rig.factor(dir, Vec3::Y) < 0.18
                    && rig.factor_open(dir, Vec3::Y) < 0.18
            })
            .unwrap_or_else(|| panic!("{preset:?}: some upward direction is unlit"));
        assert_eq!(
            above(
                &exiting(Vec3::Y, dir),
                &AttributionLighting::new(environment)
            ),
            Some(extinct(ExtinctionReason::InsufficientIllumination)),
            "{preset:?}: {dir}"
        );
    }
}

/// A path and a cell that holds its direction as one leaf of the whole light never
/// disagree, and no direction is a side exit.
///
/// The independent side is the cell budget and its class. All four outcomes occur. Fails when
/// a threshold, the clamp or the cause of a dark path differs.
#[test]
fn a_path_agrees_with_a_cell_of_one_leaf() {
    let light = lighting();
    let (sky, head) = metric_sky(&tray()).expect("the tray lights white paper");
    let mut leaf = traced_leaf();
    let mut seen = [0_u32; 4];
    for dir in sphere() {
        for (normal, down_facing) in [(Vec3::Y, false), (Vec3::NEG_Y, true)] {
            leaf.dir = dir;
            leaf.weight = 1.0;
            leaf.down_facing = down_facing;
            let budget = cell_budget(&[leaf], 0.0, &sky, Vec3::Y, Vec3::Y, head);
            let (kind, expected) = match budget.class() {
                CellClass::Window => (0, SpectralClass::Windowed),
                CellClass::Lit => (1, SpectralClass::Returned),
                CellClass::Extinct { by_head: true } => {
                    (2, SpectralClass::Extinct(ExtinctionReason::ObserverShadow))
                }
                CellClass::Extinct { by_head: false } => (
                    3,
                    SpectralClass::Extinct(ExtinctionReason::InsufficientIllumination),
                ),
            };
            seen[kind] += 1;
            assert_eq!(
                above(&exiting(normal, dir), &light),
                Some(expected),
                "{dir}"
            );
        }
    }
    assert!(seen.iter().all(|&count| count > 0), "{seen:?}");
}

#[test]
fn no_path_is_a_side_exit() {
    let light = lighting();
    for dir in sphere() {
        for normal in [Vec3::Y, Vec3::NEG_Y, Vec3::X] {
            assert_ne!(
                above(&exiting(normal, dir), &light),
                Some(extinct(ExtinctionReason::SideExit)),
                "{dir}"
            );
        }
    }
}

/// A cell of several leaves has one class, which a path of one of them need not share: a
/// tenth of the light returned and nine tenths out of the back is a window cell, while the path
/// that took the first leaf is returned.
#[test]
fn a_path_of_a_cell_with_several_leaves_need_not_share_its_class() {
    let (sky, head) = metric_sky(&tray()).expect("the tray lights white paper");
    let mut returned = traced_leaf();
    returned.dir = at_angle(40.0);
    returned.weight = 0.1;
    returned.down_facing = false;
    let mut through = returned;
    through.weight = 0.9;
    through.down_facing = true;
    let budget = cell_budget(&[returned, through], 0.0, &sky, Vec3::Y, Vec3::Y, head);
    assert_eq!(budget.class(), CellClass::Window);
    assert_eq!(
        above(&exiting(Vec3::Y, returned.dir), &lighting()),
        Some(SpectralClass::Returned)
    );
}

#[test]
fn the_attribution_is_version_two() {
    assert_eq!(SPECTRAL_ATTRIBUTION_VERSION, 2);
}

/// The label is decided without a second visibility test and lighting verdict.
#[test]
fn the_attribution_names_no_old_path_module() {
    let source = include_str!("../attribution.rs");
    for needle in [
        concat!("visibility", "::"),
        concat!("returned_or", "_reason"),
        concat!("Exit", "Lighting"),
    ] {
        assert!(!source.contains(needle), "{needle}");
    }
}

/// A path with a failed boundary field solve is labelled `Invalid` whatever else it did
/// (it exited downward, and would have read `Windowed`), and one without is unchanged.
#[test]
fn a_path_with_a_failed_field_solve_is_invalid_not_measured_black() {
    let light = lighting();
    let mut windowed = exiting(Vec3::NEG_Y, at_angle(5.0));
    assert_eq!(above(&windowed, &light), Some(SpectralClass::Windowed));
    windowed.field_solve_failed(2);
    assert_eq!(windowed.field_solve_failures, 2);
    assert_eq!(
        above(&windowed, &light),
        Some(extinct(ExtinctionReason::Invalid))
    );
}

#[test]
fn paths_that_never_exit_are_labelled_by_how_they_stopped() {
    let light = lighting();
    let stopped = |termination| {
        let events = PathEvents {
            first_facet: Some((0, true)),
            stay: StoneStay::Entered,
            termination,
            ..PathEvents::default()
        };
        above(&events, &light)
    };
    assert_eq!(
        stopped(Some(PathTermination::HitCap)),
        Some(extinct(ExtinctionReason::BounceBudget))
    );
    assert_eq!(
        stopped(Some(PathTermination::RussianRoulette)),
        Some(extinct(ExtinctionReason::RussianRoulette))
    );
    assert_eq!(
        stopped(Some(PathTermination::ScatterAbsorbed)),
        Some(extinct(ExtinctionReason::ScatterAbsorbed))
    );
    assert_eq!(
        stopped(Some(PathTermination::Escaped)),
        Some(extinct(ExtinctionReason::NoIntersection))
    );
    // A path dropped inside the stone is "no intersection" too.
    assert_eq!(
        stopped(Some(PathTermination::NoExit)),
        Some(extinct(ExtinctionReason::NoIntersection))
    );
    assert_eq!(stopped(None), Some(extinct(ExtinctionReason::Invalid)));
}
