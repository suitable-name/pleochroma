//! The entry points against the one function of the pose figures: the set each asks for, the
//! sky and head it rates under, its tone, its lightness grid and what it says without figures.

use pleochroma_vault::test_designs::TestDesign;

use super::*;
use crate::{
    color::metrics::{
        canonical_environment,
        ledger::{Head, Sky, poses_on_this_thread, test_stones::library, trace_pose_ledger},
        model::STANDARD_HEAD_DEG,
        pose_figures::evaluate_pose_figures,
        prepared::PREPARES,
    },
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::body_color::BODY_COLOR_PRESETS,
        raytracer::{LightingPreset, camera::FACE_UP_PITCH},
    },
};

/// A tilted pose of the camera, as yaw and pitch.
const TILTED: (f32, f32) = (0.6, 1.2);
const FACE_UP: (f32, f32) = (0.0, FACE_UP_PITCH);

#[test]
fn full_grading_keeps_its_figures_and_stops_during_the_trace() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let planes = StandardGemCuts::standard_round_brilliant();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let gem = GemMaterial::diamond();
    let environment = canonical_environment();
    let pose = FACE_UP;
    let expected = evaluate_gem_optical_metrics_observed(stone, &gem, pose.0, pose.1, environment);
    let measured = evaluate_gem_optical_metrics_observed_while(stone, &gem, pose, environment, &|| false)
        .expect("the uncancelled grading finishes");
    assert_eq!(measured, expected);
    let actual = measured.into_display();
    let expected = expected.into_display();
    assert_eq!(actual.fire_index.to_bits(), expected.fire_index.to_bits());
    assert_eq!(actual.scintillation_pct.to_bits(), expected.scintillation_pct.to_bits());
    assert!(expected.measured && expected.fire_and_scintillation_measured);

    let checkpoints = AtomicUsize::new(0);
    let stopped = evaluate_gem_optical_metrics_observed_while(stone, &gem, pose, environment, &|| {
        checkpoints.fetch_add(1, Ordering::Relaxed) >= 8
    });
    assert!(checkpoints.load(Ordering::Relaxed) > 8, "grading reached the cancellation gate");
    assert!(stopped.is_none(), "grading published no partial observation");
}

/// The twelve public pose functions.
#[derive(Clone, Copy, Debug)]
enum Entry {
    Plain,
    Tone,
    ToneGeom,
    ToneFinished,
    Geom,
    Finished,
    Observed,
    ToneGeomCore,
    ToneFinishedCore,
    CoreObserved,
    GeomCore,
    FinishedCore,
}

const FULL: [Entry; 7] = [
    Entry::Plain,
    Entry::Tone,
    Entry::ToneGeom,
    Entry::ToneFinished,
    Entry::Geom,
    Entry::Finished,
    Entry::Observed,
];

const CORE: [Entry; 5] = [
    Entry::ToneGeomCore,
    Entry::ToneFinishedCore,
    Entry::CoreObserved,
    Entry::GeomCore,
    Entry::FinishedCore,
];

const WITH_TONE: [Entry; 5] = [
    Entry::Tone,
    Entry::ToneGeom,
    Entry::ToneFinished,
    Entry::ToneGeomCore,
    Entry::ToneFinishedCore,
];

type Answer = (GemOpticalMetrics, Option<Observation<FaceUpTone>>);

fn call(
    entry: Entry,
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    (yaw, pitch): (f32, f32),
    env: EnvironmentSource<'_>,
) -> Answer {
    let geom = StoneGeometry::planes_only(planes);
    let stone = FinishedStone::polished(geom);
    let plain = |figures| (figures, None);
    let toned = |(figures, tone)| (figures, Some(tone));
    match entry {
        Entry::Plain => plain(evaluate_gem_optical_metrics(
            planes, material, yaw, pitch, env,
        )),
        Entry::Tone => toned(evaluate_gem_optical_metrics_with_tone(
            planes, material, yaw, pitch, env,
        )),
        Entry::ToneGeom => toned(evaluate_gem_optical_metrics_with_tone_geom(
            geom, material, yaw, pitch, env,
        )),
        Entry::ToneFinished => toned(evaluate_gem_optical_metrics_with_tone_finished(
            stone, material, yaw, pitch, env,
        )),
        Entry::Geom => plain(evaluate_gem_optical_metrics_geom(
            geom, material, yaw, pitch, env,
        )),
        Entry::Finished => plain(evaluate_gem_optical_metrics_finished(
            stone, material, yaw, pitch, env,
        )),
        Entry::Observed => plain(
            evaluate_gem_optical_metrics_observed(stone, material, yaw, pitch, env).into_display(),
        ),
        Entry::ToneGeomCore => toned(evaluate_gem_optical_metrics_with_tone_geom_core(
            geom, material, yaw, pitch, env,
        )),
        Entry::ToneFinishedCore => toned(evaluate_gem_optical_metrics_with_tone_finished_core(
            stone, material, yaw, pitch, env,
        )),
        Entry::CoreObserved => plain(
            evaluate_gem_optical_metrics_core_observed(stone, material, yaw, pitch, env)
                .into_display(),
        ),
        Entry::GeomCore => plain(evaluate_gem_optical_metrics_geom_core(
            geom, material, yaw, pitch, env,
        )),
        Entry::FinishedCore => plain(evaluate_gem_optical_metrics_finished_core(
            stone, material, yaw, pitch, env,
        )),
    }
}

/// Every field of the figures, each number in the shortest text that gives back its bits.
fn printed(figures: GemOpticalMetrics) -> String {
    format!("{figures:?}")
}

/// Under the canonical environment every entry point rates under the standard sky and head
/// with its own set. Fails when one of them takes another sky, head, grid or set.
#[test]
fn the_canonical_environment_is_rated_under_the_standard() {
    let environment = canonical_environment();
    let (sky, head) = (Sky::standard(), Head::soft(STANDARD_HEAD_DEG));
    assert_eq!(metric_sky(&environment), Some((sky.clone(), head)));
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let [full, core] = [MetricsWanted::ALL, MetricsWanted::CONSUMED_ONLY].map(|wanted| {
        let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
        let observed =
            evaluate_pose_figures(stone, &material, TILTED, FACE_GRID, &sky, head, wanted);
        assert!(observed.d_line.value.is_some());
        printed(observed.into_display())
    });
    assert_ne!(full, core);
    for (entries, expected) in [(&FULL[..], &full), (&CORE[..], &core)] {
        for &entry in entries {
            let (figures, _) = call(entry, &planes, &material, TILTED, environment);
            assert_eq!(&printed(figures), expected, "{entry:?}");
        }
    }
}

/// The seven functions without `_core` trace the pose and the four views of its rock, the
/// five others the pose alone. Fails when a function asks for the other set, or traces twice for
/// its tone.
#[test]
fn the_seven_full_and_the_five_core_functions_ask_for_their_set() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let environment = canonical_environment();
    for (entries, poses) in [(&FULL[..], 5), (&CORE[..], 1)] {
        for &entry in entries {
            let (traced, prepared) = (poses_on_this_thread(), PREPARES.with(std::cell::Cell::get));
            let (figures, _) = call(entry, &planes, &material, TILTED, environment);
            assert_eq!(poses_on_this_thread() - traced, poses, "{entry:?}");
            assert_eq!(
                PREPARES.with(std::cell::Cell::get) - prepared,
                1,
                "{entry:?}"
            );
            assert_eq!(figures.fire_and_scintillation_measured, poses == 5);
        }
    }
}

/// The returned fraction of the tone is the Brilliance of the same call. Fails when the tone
/// counts rays of its own.
#[test]
fn the_returned_fraction_is_brilliance() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Quartz")
        .expect("Quartz resolves")
        .with_body_color(BODY_COLOR_PRESETS[1].absorption_rgb);
    for preset in [LightingPreset::RingLights, LightingPreset::Daylight] {
        let environment = preset.studio(1.0, 0.85, 0.95);
        for entry in WITH_TONE {
            let (figures, tone) = call(entry, &planes, &material, FACE_UP, environment);
            let tone = tone
                .and_then(|observation| observation.value)
                .expect("the tone is measured");
            assert!(
                (tone.returned_fraction - figures.brilliance_pct / 100.0).abs() <= 1e-6,
                "{entry:?} {preset:?}: {tone:?} against {figures:?}"
            );
        }
    }
}

/// Three library designs, or without the library the two standard cuts.
fn three_designs() -> Vec<Vec<GpuFacetPlane>> {
    let mut designs: Vec<_> = [
        TestDesign::RoundTrichecker12,
        TestDesign::ForFun,
        TestDesign::LargeTexasStar,
    ]
    .into_iter()
    .filter_map(library)
    .collect();
    if designs.is_empty() {
        designs = vec![
            StandardGemCuts::standard_round_brilliant(),
            StandardGemCuts::emerald_cut(),
        ];
    }
    designs
}

/// The grid of the CLI print is the one Contrast is read from. Fails when the grid is taken
/// under another light, pose or grid size than the figure.
#[test]
fn the_contrast_of_the_grid_is_the_contrast_figure() {
    let material = GemMaterial::diamond();
    let environments = [
        canonical_environment(),
        LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
    ];
    let tilted = (0.0, FACE_UP_PITCH - 30.0_f32.to_radians());
    for planes in three_designs() {
        let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
        for (yaw, pitch) in [FACE_UP, tilted] {
            for environment in environments {
                let grid =
                    evaluate_aset_spot_grid_finished(stone, &material, yaw, pitch, environment)
                        .expect("a stone with planes has a grid");
                let figures = evaluate_gem_optical_metrics_finished(
                    stone,
                    &material,
                    yaw,
                    pitch,
                    environment,
                );
                let contrast = figures.aset.expect("zone shares").contrast;
                assert_eq!(grid.contrast().to_bits(), contrast.to_bits());
                assert_eq!(grid.grid(), FACE_GRID);
                let eval = PreparedEval::new_finished(stone, &material).expect("planes");
                let ledger = trace_pose_ledger(&eval, yaw, pitch, FACE_GRID, Some(1), false)
                    .expect("a solid");
                let on_stone = ledger.cells.iter().filter(|cell| cell.on_stone).count();
                assert_eq!(grid.lightness().iter().flatten().count(), on_stone);
            }
        }
    }
}

/// A light that gives white paper none.
fn without_white_paper() -> EnvironmentSource<'static> {
    let environment = LightingPreset::UvLamp365.studio(1.0, 0.85, 0.95);
    assert!(metric_sky(&environment).is_none());
    environment
}

/// Without a reference there is no grid. Fails when a grid is read under a sky that was made
/// up for the environment.
#[test]
fn the_grid_is_unavailable_without_white_paper() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let (yaw, pitch) = FACE_UP;
    let grid = evaluate_aset_spot_grid_finished(
        stone,
        &GemMaterial::diamond(),
        yaw,
        pitch,
        without_white_paper(),
    );
    assert_eq!(grid, None);
}

/// Every entry point says `reason` for this request, with no figures and no tone, and asks the
/// tracer for no pose.
fn assert_no_numbers(
    planes: &[GpuFacetPlane],
    environment: EnvironmentSource<'_>,
    reason: ObservationReason,
    poses: [usize; 2],
) {
    let material = GemMaterial::diamond();
    let status = ObservationStatus::Unavailable(reason);
    for (entries, poses) in [(&FULL[..], poses[0]), (&CORE[..], poses[1])] {
        for &entry in entries {
            let traced = poses_on_this_thread();
            let (figures, tone) = call(entry, planes, &material, FACE_UP, environment);
            assert_eq!(poses_on_this_thread() - traced, poses, "{entry:?}");
            assert_eq!(figures.status, Some(status), "{entry:?}");
            assert!(!figures.measured && !figures.fire_and_scintillation_measured);
            assert!(figures.aset.is_none() && figures.active_energy.is_none());
            if let Some(tone) = tone {
                assert_eq!(tone.value, None, "{entry:?}");
                assert_eq!(tone.coverage.status, status, "{entry:?}");
            }
        }
    }
    let stone = FinishedStone::polished(StoneGeometry::planes_only(planes));
    let (yaw, pitch) = FACE_UP;
    let full = evaluate_gem_optical_metrics_observed(stone, &material, yaw, pitch, environment);
    let core =
        evaluate_gem_optical_metrics_core_observed(stone, &material, yaw, pitch, environment);
    assert_eq!(full.d_line.value, None);
    assert_eq!(core.d_line.value, None);
    assert_eq!(full.fire_and_scintillation.coverage.status, status);
    assert_eq!(
        core.fire_and_scintillation.coverage.status,
        ObservationStatus::Unavailable(ObservationReason::NotRequested)
    );
}

/// A stone that closes no solid has no geometry. Fails when it is traced or reads as a
/// measured zero.
#[test]
fn a_stone_without_an_outline_is_unavailable_for_no_geometry() {
    let one_plane = [GpuFacetPlane::new(glam::Vec3::Y, -0.5)];
    for planes in [&[][..], &one_plane[..]] {
        assert_no_numbers(
            planes,
            canonical_environment(),
            ObservationReason::NoGeometry,
            [0, 0],
        );
    }
}

/// A view in which no cell meets the stone has no numbers. Fails when its empty sums come
/// out as figures of zero.
///
/// A box 0.05 wide at `x = 20`: the square about the origin reaches 1 percent past it, so its
/// 48 cells are `2 x 1.01 x 20.025 / 48 = 0.843` wide. Their outermost centers along x sit at
/// 19.80 and their innermost along z at 0.42 from the axis, so none meets the box.
#[test]
fn a_pose_that_misses_the_stone_has_no_numbers() {
    use glam::Vec3;
    let planes = [
        (Vec3::X, 20.025),
        (Vec3::NEG_X, -19.975),
        (Vec3::Y, 0.025),
        (Vec3::NEG_Y, 0.025),
        (Vec3::Z, 0.025),
        (Vec3::NEG_Z, 0.025),
    ]
    .map(|(normal, distance)| GpuFacetPlane::new(normal, -distance));
    assert_no_numbers(
        &planes,
        canonical_environment(),
        ObservationReason::NoHits,
        [5, 1],
    );
}

/// A light that gives white paper none is a missing reference, and nothing is prepared or
/// traced for it. Fails when a sky is made up for it.
#[test]
fn an_environment_without_white_paper_is_a_missing_reference() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let prepared = PREPARES.with(std::cell::Cell::get);
    assert_no_numbers(
        &planes,
        without_white_paper(),
        ObservationReason::MissingReference,
        [0, 0],
    );
    assert_eq!(PREPARES.with(std::cell::Cell::get), prepared);
}
