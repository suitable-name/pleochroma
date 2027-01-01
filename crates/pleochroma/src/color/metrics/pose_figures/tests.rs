//! The one function of the pose figures and its two halves.

use glam::Vec3;
use pleochroma_vault::test_designs::TestDesign;

use super::{
    super::{
        ledger::{
            Leaf, LeafKind, LedgerSink, RigSky,
            test_stones::{colorless, library, plate, roof, table_up_ledger},
        },
        model::FACE_GRID,
    },
    *,
};
use crate::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        raytracer::{FacetFinish, LightingPreset, camera::FACE_UP_PITCH},
    },
};

const FACE_UP: (f32, f32) = (0.0, FACE_UP_PITCH);

fn stone_of(planes: &[GpuFacetPlane]) -> FinishedStone<'_> {
    FinishedStone::polished(StoneGeometry::planes_only(planes))
}

fn d_line(observed: &ObservedOpticalMetrics) -> DLineMetrics {
    observed.d_line.value.expect("the pose has figures")
}

fn active(observed: &ObservedOpticalMetrics) -> ActiveEnergy {
    d_line(observed).active_energy.expect("energy figures")
}

fn near(actual: f32, expected: f32, tolerance: f32) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} against {expected}"
    );
}

/// A library design, or without the library the standard round brilliant.
fn some_design() -> Vec<GpuFacetPlane> {
    library(TestDesign::RoundTrichecker12).unwrap_or_else(StandardGemCuts::standard_round_brilliant)
}

/// A table 2 wide and 6 long at `y = 0.5` over two slopes at 45 degrees that meet in a ridge
/// from `z = -2` to `z = 2`, closed by two more facets at 45 degrees at the ends of the long
/// axis: a hipped roof. The end facets are the planes 3 and 4.
fn hipped_roof() -> Vec<GpuFacetPlane> {
    let part = std::f32::consts::FRAC_1_SQRT_2;
    [
        (Vec3::Y, 0.5),
        (Vec3::new(-part, -part, 0.0), 0.5 * part),
        (Vec3::new(part, -part, 0.0), 0.5 * part),
        (Vec3::new(0.0, -part, part), 2.5 * part),
        (Vec3::new(0.0, -part, -part), 2.5 * part),
    ]
    .into_iter()
    .map(|(normal, offset)| GpuFacetPlane::new(normal, -offset))
    .collect()
}

/// The figures reach the ends of an elongated stone. Fails when the cells cover only the
/// disc of the short axis, so that frosting a facet at the end of the long axis changes
/// nothing.
///
/// Every table-up ray of the polished hipped roof is reflected twice at 45 degrees and leaves
/// straight up, so Brilliance without a head is `1 - R0` with `R0 = (0.54 / 2.54)^2`. The end
/// facets lie under `|z| > |x| + 2`, a sixth of the face.
#[test]
fn the_tester_shape_is_measured_to_its_ends() {
    let planes = hipped_roof();
    let material = colorless(1.54);
    let finishes = [
        FacetFinish::Polished,
        FacetFinish::Polished,
        FacetFinish::Polished,
        FacetFinish::Frosted,
        FacetFinish::Frosted,
    ];
    let polished = stone_of(&planes);
    let frosted = FinishedStone::new(StoneGeometry::planes_only(&planes), &finishes);
    let brilliance = |stone| {
        let trace = trace_pose_set(
            stone,
            &material,
            FACE_UP,
            FACE_GRID,
            MetricsWanted::CONSUMED_ONLY,
        );
        d_line(&sum_pose_figures(&trace, &Sky::standard(), Head::none())).brilliance_pct
    };
    let (smooth, ground) = (brilliance(polished), brilliance(frosted));
    near(smooth, 95.480, 0.2);
    assert!((smooth - ground).abs() > 1.0, "{smooth} and {ground}");
}

/// Brilliance is the energy the eye gets back. Fails when a returned ray counts as a
/// whole one whatever it carries, which would give the Roof 100.
///
/// Every table-up ray of the Roof is reflected twice and leaves straight up: Brilliance is
/// `1 - R0` and Glare `R0 = (0.54 / 2.54)^2 = 0.045198`.
#[test]
fn table_up_brilliance_is_energy() {
    let stone = roof(1.54);
    let trace = trace_pose_set(
        stone_of(&stone.planes),
        &stone.material,
        FACE_UP,
        FACE_GRID,
        MetricsWanted::CONSUMED_ONLY,
    );
    let energy = active(&sum_pose_figures(&trace, &Sky::standard(), Head::none()));
    near(energy.brilliance_pct, 95.480, 0.2);
    near(energy.glare_pct, 4.520, 0.2);
}

/// A kept trace summed under another light is a fresh evaluation under it. Fails when a sum
/// changes the trace, or reads something of the light it was not handed.
#[test]
fn summing_a_kept_trace_is_a_fresh_evaluation() {
    let planes = some_design();
    let material = GemMaterial::diamond();
    let trace = trace_pose_set(
        stone_of(&planes),
        &material,
        FACE_UP,
        16,
        MetricsWanted::ALL,
    );
    let mut brilliances = Vec::new();
    for sky in [Sky::standard(), Sky::fading_dome(), Sky::mid_dome()] {
        for head in [Head::soft(16.0), Head::none()] {
            let kept = sum_pose_figures(&trace, &sky, head);
            let fresh = evaluate_pose_figures(
                stone_of(&planes),
                &material,
                FACE_UP,
                16,
                &sky,
                head,
                MetricsWanted::ALL,
            );
            assert_eq!(kept, fresh);
            brilliances.push(d_line(&kept).brilliance_pct.to_bits());
        }
    }
    brilliances.sort_unstable();
    brilliances.dedup();
    assert!(brilliances.len() > 1, "no light moved Brilliance");
}

#[test]
fn the_cancellable_pose_keeps_all_five_anchored_views_and_figure_bits() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let planes = some_design();
    let mut finishes = vec![FacetFinish::Polished; planes.len()];
    finishes[0] = FacetFinish::Frosted;
    let stone = FinishedStone::new(StoneGeometry::planes_only(&planes), &finishes);
    let material = GemMaterial::diamond();
    let eval = PreparedEval::new_finished(stone, &material).expect("a closed brilliant");
    let plain = trace_pose_set_prepared(eval.stone(), &eval, FACE_UP, 16, MetricsWanted::ALL);
    let frames = eval.pose_probe().requests();
    assert_eq!(frames.len(), 5);
    let gated = PreparedEval::new_finished(stone, &material).expect("the same brilliant");
    let trace = trace_prepared_while(
        gated.stone(),
        &gated,
        FACE_UP,
        16,
        MetricsWanted::ALL,
        Some(&|| false),
    )
    .expect("an uncancelled set");
    assert_eq!(gated.pose_probe().requests(), frames);
    let head = Head::soft(16.0);
    for sky in [Sky::standard(), Sky::fading_dome()] {
        let expected = sum_pose_figures(&plain, &sky, head);
        let measured = sum_pose_figures_while(&trace, &sky, head, || false)
            .expect("an uncancelled sum");
        assert_eq!(measured, expected);
        assert!(measured.fire_and_scintillation.measured_value().is_some());
        assert_eq!(
            d_line(&measured).brilliance_pct.to_bits(),
            d_line(&expected).brilliance_pct.to_bits(),
        );
    }

    let polls = AtomicUsize::new(0);
    let interrupted = trace_pose_set_cancellable(
        stone,
        &material,
        FACE_UP,
        16,
        MetricsWanted::ALL,
        &|| polls.fetch_add(1, Ordering::Relaxed) >= 10,
    );
    assert!(interrupted.is_none());
    assert!(polls.into_inner() > 10);
    assert!(sum_pose_figures_while(&trace, &Sky::standard(), head, || true).is_none());
}

/// The core set traces the pose alone and the full set its rock too, and another light
/// traces nothing. Fails when a sum traces, the core set traces the rock, or a trace starts a
/// thread of its own.
#[test]
fn the_core_set_traces_one_pose() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let here = std::thread::current().id();
    for (wanted, poses) in [(MetricsWanted::CONSUMED_ONLY, 1), (MetricsWanted::ALL, 5)] {
        let eval = PreparedEval::new_finished(stone_of(&planes), &material).expect("planes");
        let trace = trace_pose_set_prepared(eval.stone(), &eval, FACE_UP, 16, wanted);
        assert_eq!(eval.pose_probe().requests().len(), poses);
        assert!(
            eval.pose_probe()
                .events()
                .iter()
                .all(|event| event.thread == here)
        );
        let first = sum_pose_figures(&trace, &Sky::standard(), Head::soft(16.0));
        let second = sum_pose_figures(&trace, &Sky::fading_dome(), Head::none());
        assert_eq!(eval.pose_probe().requests().len(), poses);
        assert_ne!(first.d_line, second.d_line);
        if wanted == MetricsWanted::ALL {
            let fire = first
                .fire_and_scintillation
                .measured_value()
                .expect("Fire is measured");
            assert!(fire.scintillation_pct.is_some() && fire.rock_difference.is_some());
        } else {
            assert_eq!(
                first.fire_and_scintillation.coverage.status,
                ObservationStatus::Unavailable(ObservationReason::NotRequested)
            );
        }
    }
}

/// The form for callers that hold no preparation is the one that does. Fails when the two
/// prepare or trace differently.
#[test]
fn the_public_form_is_the_prepared_form() {
    let planes = some_design();
    let material = GemMaterial::diamond();
    let eval = PreparedEval::new_finished(stone_of(&planes), &material).expect("planes");
    for (sky, head) in [
        (Sky::standard(), Head::soft(16.0)),
        (Sky::even_dome(), Head::none()),
    ] {
        let public = evaluate_pose_figures(
            stone_of(&planes),
            &material,
            FACE_UP,
            16,
            &sky,
            head,
            MetricsWanted::ALL,
        );
        let prepared = evaluate_pose_figures_prepared(
            eval.stone(),
            &eval,
            FACE_UP,
            16,
            &sky,
            head,
            MetricsWanted::ALL,
        );
        let halves = sum_pose_figures(
            &trace_pose_set(
                stone_of(&planes),
                &material,
                FACE_UP,
                16,
                MetricsWanted::ALL,
            ),
            &sky,
            head,
        );
        assert!(public.d_line.value.is_some());
        assert_eq!(public, prepared);
        assert_eq!(public, halves);
    }
}

/// The grid of a trace is the grid its Contrast figure is computed from. Fails when the
/// printed grid is read under another light than the figure.
#[test]
fn the_grid_of_a_trace_is_the_grid_of_its_figure() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let trace = trace_pose_set(
        stone_of(&planes),
        &GemMaterial::diamond(),
        FACE_UP,
        FACE_GRID,
        MetricsWanted::CONSUMED_ONLY,
    );
    let mut grids = Vec::new();
    for (sky, head) in [
        (Sky::standard(), Head::soft(16.0)),
        (Sky::even_dome(), Head::hard(10.0)),
    ] {
        let grid = pose_lightness_grid(&trace, &sky, head).expect("a grid");
        let figures = d_line(&sum_pose_figures(&trace, &sky, head));
        assert_eq!(grid.contrast().to_bits(), figures.aset.contrast.to_bits());
        assert_eq!(grid.grid(), FACE_GRID);
        let values = grid.lightness().iter().flatten().count();
        let samples = figures.active_energy.expect("energy figures").samples;
        assert_eq!(u32::try_from(values), Ok(samples));
        grids.push(grid);
    }
    assert_ne!(grids[0], grids[1]);
}

/// What a request cannot be traced for is refused before a view is traced, and the grids
/// 1 and 256 are taken. Fails when a grid is clamped or traced before it is checked.
#[test]
fn pose_input_domain_and_retained_results() {
    let stone = plate(1.54);
    let eval = stone.prepare();
    let request = |pose, grid| {
        trace_pose_set_prepared(
            eval.stone(),
            &eval,
            pose,
            grid,
            MetricsWanted::CONSUMED_ONLY,
        )
    };
    let status = |trace: &PoseTrace| {
        assert!(pose_lightness_grid(trace, &Sky::standard(), Head::none()).is_none());
        let observed = sum_pose_figures(trace, &Sky::standard(), Head::none());
        assert_eq!(observed.d_line.value, None);
        observed.d_line.coverage.status
    };
    let invalid = ObservationStatus::Failed(ObservationReason::InvalidInput);
    for grid in [0, 257, u16::MAX] {
        assert_eq!(status(&request(FACE_UP, grid)), invalid, "{grid}");
        let public = trace_pose_set(
            stone_of(&stone.planes),
            &stone.material,
            FACE_UP,
            grid,
            MetricsWanted::ALL,
        );
        assert_eq!(status(&public), invalid, "{grid}");
    }
    assert_eq!(
        status(&request((f32::NAN, FACE_UP_PITCH), 16)),
        ObservationStatus::Failed(ObservationReason::NonFinite)
    );
    assert_eq!(eval.pose_probe().requests().len(), 0);

    for grid in [1_u16, 256] {
        let trace = request(FACE_UP, grid);
        let lightness =
            pose_lightness_grid(&trace, &Sky::standard(), Head::none()).expect("a grid");
        let side = usize::from(grid);
        assert_eq!(lightness.lightness().len(), side * side);
        let observed = sum_pose_figures(&trace, &Sky::standard(), Head::none());
        assert!(observed.d_line.coverage.is_measured(), "{grid}");
    }
    assert_eq!(eval.pose_probe().requests().len(), 2);
}

/// A stone without planes and one whose planes close no solid have no numbers. Fails when
/// either is traced or reports a figure.
#[test]
fn a_stone_without_geometry_is_not_traced() {
    let material = GemMaterial::diamond();
    let none = ObservationStatus::Unavailable(ObservationReason::NoGeometry);
    let observed = evaluate_pose_figures(
        stone_of(&[]),
        &material,
        FACE_UP,
        FACE_GRID,
        &Sky::standard(),
        Head::none(),
        MetricsWanted::ALL,
    );
    assert_eq!(observed.d_line.value, None);
    assert_eq!(observed.d_line.coverage.status, none);
    assert_eq!(observed.fire_and_scintillation.coverage.status, none);
    let kept = trace_pose_set(
        stone_of(&[]),
        &material,
        FACE_UP,
        FACE_GRID,
        MetricsWanted::ALL,
    );
    assert_eq!(
        sum_pose_figures(&kept, &Sky::standard(), Head::none()),
        observed
    );

    let open = [GpuFacetPlane::new(Vec3::Y, -0.5)];
    let eval = PreparedEval::new_finished(stone_of(&open), &material).expect("there is a plane");
    let observed = evaluate_pose_figures_prepared(
        eval.stone(),
        &eval,
        FACE_UP,
        FACE_GRID,
        &Sky::standard(),
        Head::none(),
        MetricsWanted::CONSUMED_ONLY,
    );
    assert_eq!(observed.d_line.coverage.status, none);
    assert_eq!(eval.pose_probe().requests().len(), 0);
}

/// A kept trace gives a second light its own figures, here Glare past a head that is no
/// rung of the ladder. Fails when the figures of the pose's head are read off the ladder.
///
/// The Plate is seen tilted by 30 degrees. Its table mirrors the eye's ray 60 degrees away from
/// the eye, past the head of 12 degrees, with the unpolarized Fresnel reflectance at 30 degrees
/// of `n = 1.54`: `(0.254261^2 + 0.170148^2) / 2 = 0.046800`. The wall that shows mirrors it
/// below the horizon. The table takes `8 cos 30 = 6.928` of the outline's `6.928 + sin 30`, so
/// Glare is 4.37 %.
#[test]
fn kept_and_fresh_have_independent_controls() {
    let stone = plate(1.54);
    let eval = stone.prepare();
    let pose = (0.0, FACE_UP_PITCH - 30.0_f32.to_radians());
    let trace = trace_pose_set_prepared(eval.stone(), &eval, pose, FACE_GRID, MetricsWanted::ALL);
    // A head of 70 degrees reaches past the mirrored ray.
    let hidden = active(&sum_pose_figures(
        &trace,
        &Sky::standard(),
        Head::hard(70.0),
    ));
    near(hidden.glare_pct, 0.0, 1e-3);
    let under_head = active(&sum_pose_figures(
        &trace,
        &Sky::standard(),
        Head::soft(12.0),
    ));
    near(under_head.glare_pct, 4.37, 0.15);
    assert_eq!(eval.pose_probe().requests().len(), 5);
}

/// A leaf that leaves along `dir` with `weight`, through the front.
fn leaf(dir: Vec3, weight: f32, kind: LeafKind) -> Leaf {
    Leaf {
        dir,
        weight,
        exit_cos: 1.0,
        len: 1.0,
        exit_facet: 0,
        reflections: 0,
        kind,
        down_facing: false,
        ray: 0,
        guest: false,
        unsplit: false,
        path_start: 0,
        path_len: 0,
    }
}

/// The unit direction `deg` degrees from `+y` toward `+x`.
fn tilted(deg: f32) -> Vec3 {
    let (sin, cos) = deg.to_radians().sin_cos();
    Vec3::new(sin, cos, 0.0)
}

/// A kept trace of a ledger written by hand, seen from `+y`: one entry per cell of a square of
/// `grid` x `grid`, `None` for a cell off the stone, with the unresolved share of each.
fn hand_trace(grid: u16, cells: &[Option<(&[Leaf], f32)>]) -> PoseTrace {
    let mut ledger = table_up_ledger(grid, 1.0, 1.0);
    let positions = (0..grid).flat_map(|j| (0..grid).map(move |i| (i, j)));
    for ((i, j), cell) in positions.zip(cells) {
        match cell {
            Some((leaves, unresolved)) => ledger.cell(i, j, leaves, &[], &[], *unresolved),
            None => ledger.miss(i, j),
        }
    }
    PoseTrace {
        wanted: MetricsWanted::CONSUMED_ONLY,
        traced: Ok(Box::new(TracedPose { ledger, rock: None })),
    }
}

/// The energy figures of the pose's own sky and head are no rung of the ladder. Fails
/// when the sum takes them from the ladder, or mixes up two of them.
///
/// One cell, seen from `+y`, under the fading dome (`L` = cosine to the eye) with a hard head
/// of 12 degrees: a refracted leaf at 60 degrees with weight 1/2, refracted leaves at 13 and at
/// 11 degrees with 1/8 each, a glare leaf at 60 degrees with 1/8, and 1/8 unresolved. The head
/// blocks the leaf at 11 degrees only, so Brilliance is `100 (0.5 cos 60 + 0.125 cos 13)` =
/// `37.17963`, Glare `6.25` and head shadow `12.5 cos 11 = 12.27034`. The ladder without a head
/// sees both narrow leaves, `49.44997`; the soft head of 16 degrees hides both, `25`.
#[test]
fn active_energy_is_not_a_ladder_sample() {
    let leaves = [
        leaf(tilted(60.0), 0.5, LeafKind::Refracted),
        leaf(tilted(13.0), 0.125, LeafKind::Refracted),
        leaf(tilted(11.0), 0.125, LeafKind::Refracted),
        leaf(tilted(-60.0), 0.125, LeafKind::Glare),
    ];
    let trace = hand_trace(1, &[Some((&leaves, 0.125))]);
    let figures = d_line(&sum_pose_figures(
        &trace,
        &Sky::fading_dome(),
        Head::hard(12.0),
    ));
    let energy = figures.active_energy.expect("energy figures");
    near(energy.brilliance_pct, 37.179_63, 1e-3);
    near(energy.glare_pct, 6.25, 1e-3);
    near(energy.brightness_pct, 43.429_63, 1e-3);
    near(energy.head_shadow_pct, 12.270_34, 1e-3);
    near(energy.unresolved_pct, 12.5, 1e-3);
    assert!(energy.unresolved_bounds_error);
    assert_eq!(figures.budget, None);
    let ladder = figures.ladder.expect("a dome has a ladder");
    near(ladder.brilliance[0], 49.449_97, 1e-3);
    near(ladder.brilliance[2], 25.0, 1e-3);
}

/// Under a rig the pose's figures are those of the scene's head, the ladder's rungs have
/// their own, and a rig whose picture has no head has no ladder. Fails when the sum applies a
/// head of its own to a rig, or gives a headless rig a ladder.
///
/// The one leaf leaves 10 degrees from the eye, inside the scene's head of 16 degrees.
#[test]
fn a_rig_keeps_its_own_head_and_a_headless_rig_has_no_ladder() {
    let leaves = [leaf(tilted(10.0), 1.0, LeafKind::Refracted)];
    let trace = hand_trace(1, &[Some((&leaves, 0.0))]);
    let tent = LightingPreset::LightTent.studio(1.0, 0.85, 0.95);
    let rig = Sky::Rig(RigSky::new(&tent).expect("the tent lights white paper"));
    let figures = d_line(&sum_pose_figures(&trace, &rig, Head::none()));
    let energy = figures.active_energy.expect("energy figures");
    let ladder = figures.ladder.expect("the tent has a head");
    near(ladder.brilliance[2], energy.brilliance_pct, 1e-3);
    assert!(
        ladder.brilliance[0] > energy.brilliance_pct + 1.0,
        "{ladder:?}"
    );
    let with_head = active(&sum_pose_figures(&trace, &rig, Head::soft(30.0)));
    assert_eq!(with_head, energy);

    let studio_lamps = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    let bare = Sky::Rig(RigSky::new(&studio_lamps).expect("the ring lights white paper"));
    let figures = d_line(&sum_pose_figures(&trace, &bare, Head::none()));
    assert!(figures.active_energy.is_some());
    assert_eq!(figures.ladder, None);
}

/// A measured zero is a figure and a pose off the stone is none. Fails when a dark cell
/// reads as unavailable, or a pose without a cell on the stone reads as zero.
#[test]
fn a_dark_pose_measures_zero_and_a_missed_one_nothing() {
    let back = [Leaf {
        down_facing: true,
        ..leaf(Vec3::NEG_Y, 1.0, LeafKind::Refracted)
    }];
    let dark = hand_trace(1, &[Some((&back, 0.0))]);
    let observed = sum_pose_figures(&dark, &Sky::standard(), Head::none());
    assert!(observed.d_line.coverage.is_measured());
    assert_eq!(
        d_line(&observed).brilliance_pct.to_bits(),
        0.0_f32.to_bits()
    );

    let missed = hand_trace(2, &[None, None, None, None]);
    let observed = sum_pose_figures(&missed, &Sky::standard(), Head::none());
    assert_eq!(observed.d_line.value, None);
    assert_eq!(
        observed.d_line.coverage.status,
        ObservationStatus::Unavailable(ObservationReason::NoHits)
    );
    assert!(pose_lightness_grid(&missed, &Sky::standard(), Head::none()).is_none());
}

/// Every figure of a pose is a mean over the same cells, those on the stone whose light is
/// finite. Fails when a sum counts the cell that is no sample, or divides by the cells on the
/// stone.
///
/// Four cells: a whole leaf straight up, a leaf whose weight is no number, a cell off the
/// stone, and half a leaf straight up with the other half unresolved. Under the standard
/// without a head Brilliance is `100 (1 + 0.5) / 2 = 75`.
#[test]
fn every_figure_counts_the_same_samples() {
    let whole = [leaf(Vec3::Y, 1.0, LeafKind::Refracted)];
    let broken = [leaf(Vec3::Y, f32::NAN, LeafKind::Refracted)];
    let half = [leaf(Vec3::Y, 0.5, LeafKind::Refracted)];
    let trace = hand_trace(
        2,
        &[
            Some((&whole, 0.0)),
            Some((&broken, 0.0)),
            None,
            Some((&half, 0.5)),
        ],
    );
    let observed = sum_pose_figures(&trace, &Sky::standard(), Head::none());
    assert_eq!(
        observed.d_line.coverage,
        ObservationCoverage::new(
            ObservationStatus::Estimated(ObservationReason::PartialCoverage),
            2,
            3,
        )
    );
    let figures = d_line(&observed);
    near(figures.brilliance_pct, 75.0, 1e-3);
    assert_eq!(figures.active_energy.expect("energy figures").samples, 2);
    assert_eq!(figures.budget.expect("a budget").samples, 2);
    let areas = figures.appearance.expect("area figures");
    near(
        areas.lit_pct + areas.window_pct + areas.extinct_pct,
        100.0,
        1e-3,
    );
    let zones = figures.aset;
    near(
        zones.red_pct + zones.green_pct + zones.blue_pct + zones.leak_pct + zones.lost_pct,
        100.0,
        1e-3,
    );
    let grid = pose_lightness_grid(&trace, &Sky::standard(), Head::none()).expect("a grid");
    assert_eq!(grid.lightness().iter().flatten().count(), 2);
}

/// The side records of the leaves are kept for a stone whose tone needs them and for no
/// other. Fails when a pleochroic stone is traced without them, or a plain one pays for them.
#[test]
fn a_plain_stone_keeps_no_side_records() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let mut pleochroic = GemMaterial::sapphire();
    pleochroic.absorption = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::new(580.0, 60.0, 0.5)],
        vec![AbsorptionBand::new(450.0, 50.0, 0.5)],
    );
    for (material, keeps) in [(GemMaterial::diamond(), false), (pleochroic, true)] {
        let trace = trace_pose_set(
            stone_of(&planes),
            &material,
            FACE_UP,
            16,
            MetricsWanted::CONSUMED_ONLY,
        );
        let ledger = &trace.traced.as_ref().expect("traced").ledger;
        assert_ne!(ledger.leaves.len(), 0);
        assert_eq!(
            ledger.paths.len(),
            if keeps { ledger.leaves.len() } else { 0 }
        );
    }
}

/// A kept trace can be handed between the workers of a pool.
#[test]
fn a_kept_trace_crosses_threads() {
    const fn crosses<T: Send + Sync + 'static>() {}
    crosses::<PoseTrace>();
}
