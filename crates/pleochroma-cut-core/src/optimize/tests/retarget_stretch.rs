//! A stretch of the whole stone along its axis moves the pinned table and culet with the
//! sloped facets: a request that lets their depths move gets it, one that does not leaves them.
//! The request is the editor's Retarget search of the standard round brilliant at 1.72.

use super::fixtures::brilliant;
use crate::{
    MaterialSelection,
    design::{Design, hinge::tier_hinges, is_horizontal_angle},
    meet_preservation::PreservationPolicy,
    optics_hints::{MAX_RETARGET_ANGLE_DEG, MIN_RETARGET_ANGLE_DEG, critical_angle_deg},
    optimize::{
        CANONICAL_LIGHTING_PRESET, ObjectivePreset, OptimizeConfig, OptimizeOptions, SearchHooks,
        ShapeTarget,
        candidate::{apply_free_angles, shape_figures},
        families::axial_preference,
        free_tier_indices_with,
        look::{LookBaseline, LookGuard},
        optimize_design_with, project_preserved_design_report,
        space::{SearchSpace, measure_anchors},
    },
};
use pleochroma::{
    geometry::{
        meet_solver::{Block, SolveControl, classify_blocks},
        stone_metrics::{SolidStatus, build_solid_mesh_and_measure},
    },
    optics::{absorption::AbsorptionTensor, dispersion::DispersionModel, materials::GemMaterial},
};
use std::sync::Arc;

const INDEX: f64 = 1.72;
const TABLE: usize = 0;
const PAVILION_MAIN: usize = 5;
const CULET: usize = 7;

fn stone() -> Design {
    let mut design = brilliant();
    design.material = MaterialSelection {
        refractive_index_override: Some(INDEX),
        ..MaterialSelection::none()
    };
    design.ensure_tier_ids();
    design
}

/// The material the editor gives a typed index of [`INDEX`].
fn typed_material() -> GemMaterial {
    let mut gem = GemMaterial::new_custom_with_dispersion(
        "Custom RI 1.7200",
        DispersionModel::Cauchy {
            a: 1.72,
            b: 0.0,
            c: 0.0,
        },
        0.0,
        [0.0; 3],
    );
    gem.absorption = AbsorptionTensor::isotropic(Vec::new());
    gem
}

/// The options of the editor's search of `design` from the design as it is, with the table and
/// the culet in the request when `flats` is set.
fn request(design: &Design, flats: bool) -> OptimizeOptions {
    let solved = design.solve().expect("the brilliant solves");
    let planes = design.planes_from_solved(&solved);
    let (SolidStatus::Closed(mesh), Some(metrics)) = build_solid_mesh_and_measure(&planes) else {
        panic!("the brilliant closes");
    };
    let (table_percent, crown_to_pavilion) = shape_figures(&metrics, &mesh, &planes);
    let blocks = classify_blocks(&design.meet_tier_inputs());
    let mut options = OptimizeOptions {
        vary_anchored: true,
        min_girdle_fraction: Some(0.5),
        min_girdle_thinnest_fraction: Some(0.5),
        keep_candidates: 2,
        shape_target: Some(ShapeTarget {
            table_percent,
            crown_to_pavilion,
            weight: 0.5,
        }),
        anchor_hinges: tier_hinges(design, &solved)
            .iter()
            .map(|(&tier, hinge)| (tier, hinge.point))
            .collect(),
        only_tiers: Some(
            (0..design.tiers.len())
                .filter(|&i| {
                    blocks[i] != Block::Girdle
                        && (flats || !is_horizontal_angle(design.tiers[i].angle_deg))
                })
                .collect(),
        ),
        look_guard: Some(LookGuard::DEFAULT),
        look_baseline: LookBaseline::measure_solved(design, &solved).map(Arc::new),
        preservation_policy: PreservationPolicy::RETARGET,
        ..OptimizeOptions::default()
    };
    for index in free_tier_indices_with(design, &options) {
        let angle = design.tiers[index].angle_deg;
        let magnitude = angle.abs();
        let mut low = (magnitude - 6.0).max(MIN_RETARGET_ANGLE_DEG);
        let high = (magnitude + 6.0).min(MAX_RETARGET_ANGLE_DEG - 0.5);
        if blocks[index] == Block::Pavilion {
            // The design is safe by more than the two degrees a floor asks for at most.
            low = low.max((critical_angle_deg(INDEX) + 2.0).min(magnitude));
        }
        let bounds = if angle.is_sign_negative() {
            (-high, -low)
        } else {
            (low, high)
        };
        options.angle_bounds.insert(index, bounds);
    }
    options
}

#[test]
fn a_stretch_is_kept_only_when_the_table_and_culet_may_move() {
    let design = stone();
    let stretched = axial_preference(&design, 0.93).expect("a preference");
    let control = SolveControl::default();
    let project = |flats| {
        let options = request(&design, flats);
        project_preserved_design_report(&design, &stretched, &options, &control).result
    };
    let whole = project(true).expect("a whole stretch keeps every meet");
    for tier in [TABLE, CULET] {
        assert_ne!(whole.tiers[tier].constraint, design.tiers[tier].constraint);
    }
    // With both depths held the pavilion rises above the culet, and no correction of the
    // angles in the trust region puts the meets back.
    let held = project(false);
    assert!(held.is_err(), "{held:?}");
}

#[test]
fn a_turn_of_the_pavilion_main_is_followed_when_the_culet_may_move() {
    let design = stone();
    let options = request(&design, true);
    let solved = design.solve().expect("the brilliant solves");
    let planes = design.planes_from_solved(&solved);
    let free = free_tier_indices_with(&design, &options);
    let anchors = measure_anchors(&design, &options, &free, &solved, &planes);
    let space = SearchSpace::new(&options, anchors);
    let turned = apply_free_angles(&design, &[PAVILION_MAIN], &[-40.0], &space)
        .expect("the main turns about its hinge");
    let kept =
        project_preserved_design_report(&design, &turned, &options, &SolveControl::default())
            .result
            .expect("the other facets and the culet follow the main");
    let angle = kept.tiers[PAVILION_MAIN].angle_deg;
    assert!((angle + 40.0).abs() < 0.5, "the turn was undone: {angle}");
}

#[test]
fn the_search_reaches_the_flatter_stone() {
    let design = stone();
    let config = OptimizeConfig {
        weights: ObjectivePreset::Balanced.weights(),
        seed: 0,
        max_evaluations: 24,
        lighting: CANONICAL_LIGHTING_PRESET,
        ..OptimizeConfig::default()
    };
    let options = request(&design, true);
    let result = optimize_design_with(
        &design,
        &typed_material(),
        &config,
        &options,
        &SearchHooks::default(),
    )
    .expect("the brilliant optimizes");
    // The start rates 33.17 and the stretch by 0.93, which keeps its shape, 29.8.
    let best = result.candidates.first().expect("a better stone");
    assert!(best.score < 31.0, "{}", best.score);
}
