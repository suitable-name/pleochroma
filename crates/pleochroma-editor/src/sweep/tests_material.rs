//! The catalog selection is shared. Its absorption scale belongs to one solve.

use super::{
    Cancelled, RowMetrics, ScoreOutcome, ScoredDesign, StoneMaterial, SweepOptions, plan_sweep,
    plan_sweep_2d, score_design, score_design_with_profiles, score_prepared_design_with_profiles,
    sweep_tier_angle, sweep_two_tier_angles, test_support::range,
};
use crate::{
    material_lookup::resolve_stone_material,
    metric_deltas::average_axis_profiles,
    solve_policy::design_to_gpu_planes_from_solved,
    test_support::{tier, tier_with_indices},
};
use pleochroma::{
    cast::f64_to_f32,
    color::metrics::{
        AxisProfile, FinishedStone, GemOpticalMetrics, canonical_environment,
        evaluate_all_axes_profiles_stepped_finished_threaded,
        evaluate_gem_optical_metrics_finished,
        evaluate_gem_optical_metrics_with_tone_finished_core,
    },
    geometry::{GpuFacetPlane, StoneGeometry, meet_solver::MeetConstraint},
    optics::materials::GemMaterial,
    render_setup::{material_for_stone_oriented, measure_model_width},
};
use pleochroma_cut_core::{
    BuiltinMaterials, CrystalAxis, Design, MaterialSelection, PreformSpec, ScheduleMeta,
};
use std::{f32::consts::FRAC_PI_2, sync::atomic::AtomicBool};

fn named(name: &str) -> MaterialSelection {
    MaterialSelection {
        name: Some(name.to_owned()),
        ..MaterialSelection::none()
    }
}

/// The scored design of an outcome that scored.
fn scored_design(outcome: Result<ScoreOutcome, Cancelled>) -> ScoredDesign {
    match outcome {
        Ok(ScoreOutcome::Scored(scored)) => *scored,
        Ok(ScoreOutcome::NoStone(reason)) => panic!("the design scores: {reason}"),
        Err(Cancelled) => panic!("not cancelled"),
    }
}

const WIDTH_MM: f64 = 11.0;
const CROWN: usize = 1;
const PAVILION: usize = 2;

fn target() -> MaterialSelection {
    named("Sapphire").with_body_color_bands(None, Some(vec![[550.0, 100.0, 0.12]]), Some(24.5))
}

// With no vertical girdle tier the crown and pavilion meet at the widest
// ring. Moving either tier changes its radius even though every mast is pinned.
fn fixture() -> (Design, StoneMaterial) {
    use MeetConstraint::ScaleReference;

    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        vec![
            tier_with_indices("Table", 0.0, &[], ScaleReference(0.18)),
            tier("Crown", 25.0, ScaleReference(0.33)),
            tier("Pavilion", -41.0, ScaleReference(0.38)),
        ],
    );
    design.ensure_tier_ids();
    design.material = named("Diamond");
    design.girdle_diameter_mm = Some(WIDTH_MM);
    design.render_effects.c_axis_override_enabled = true;
    design.render_effects.c_axis_tilt_deg = 90.0;
    design.render_effects.c_axis_azimuth_deg = 0.0;
    let material =
        resolve_stone_material(&target(), design.meta.refractive_index, &BuiltinMaterials)
            .expect("absorbing sapphire");
    (design, material)
}

// An independent rendering of the target, bypassing both editor preparation
// and sweep scoring. Check the physical conversion against the measured width.
fn sized(planes: &[GpuFacetPlane]) -> GemMaterial {
    let width = measure_model_width(planes).expect("closed stone");
    let base = target().apply_overrides_at_width(GemMaterial::sapphire(), WIDTH_MM);
    let gem = material_for_stone_oriented(
        base,
        f64_to_f32(WIDTH_MM),
        planes,
        Some((CrystalAxis::slider_direction(90.0, 0.0), None)),
    );
    assert_ne!(
        gem.absorption.o_ray,
        [] as [pleochroma::optics::absorption::AbsorptionBand; 0]
    );
    assert_eq!(
        gem.absorption_path_scale.to_bits(),
        f64_to_f32(WIDTH_MM / width).to_bits()
    );
    gem
}

fn pose(planes: &[GpuFacetPlane], gem: &GemMaterial) -> GemOpticalMetrics {
    let measured = evaluate_gem_optical_metrics_finished(
        FinishedStone::polished(StoneGeometry::planes_only(planes)),
        gem,
        0.0,
        FRAC_PI_2,
        canonical_environment(),
    );
    assert!(measured.measured && measured.fire_and_scintillation_measured);
    measured
}

fn profiles(planes: &[GpuFacetPlane], gem: &GemMaterial) -> Vec<AxisProfile> {
    let axes = evaluate_all_axes_profiles_stepped_finished_threaded(
        FinishedStone::polished(StoneGeometry::planes_only(planes)),
        gem,
        None,
        &mut |_| true,
    )
    .expect("the workers start")
    .expect("uninterrupted tilt");
    assert_eq!(axes.len(), 4);
    assert!(axes.iter().all(|axis| axis.measured));
    axes
}

/// The lightness of the face-up tone, as bits. The tone is the one figure of a pose that the
/// absorption scale moves: brilliance, windowing, extinction, fire and scintillation are traced
/// without the stone's body color (they cannot tell a stale scale from a right
/// one, so the sizing is checked on the tone).
fn tone_bits(planes: &[GpuFacetPlane], gem: &GemMaterial) -> u32 {
    let (_, tone) = evaluate_gem_optical_metrics_with_tone_finished_core(
        FinishedStone::polished(StoneGeometry::planes_only(planes)),
        gem,
        0.0,
        FRAC_PI_2,
        canonical_environment(),
    );
    tone.value.expect("the tone is measured").l_star.to_bits()
}

fn pose_bits(metrics: &GemOpticalMetrics) -> [u32; 5] {
    [
        metrics.brilliance_pct,
        metrics.windowing_pct,
        metrics.extinction_pct,
        metrics.fire_index,
        metrics.scintillation_pct,
    ]
    .map(f32::to_bits)
}

fn assert_pose(actual: &RowMetrics, expected: &GemOpticalMetrics) {
    assert_eq!(
        [
            actual.brilliance_pct,
            actual.windowing_pct,
            actual.extinction_pct,
            actual.fire_index,
            actual.scintillation_pct,
        ]
        .map(f32::to_bits),
        pose_bits(expected)
    );
    assert_eq!(actual.aset, expected.aset);
}

fn planes_at(design: &Design, crown: f64, pavilion: f64) -> Vec<GpuFacetPlane> {
    let mut scratch = design.clone();
    scratch.tiers[CROWN].angle_deg = crown;
    scratch.tiers[PAVILION].angle_deg = pavilion;
    let solved = scratch.solve().expect("pinned tiers");
    design_to_gpu_planes_from_solved(&scratch, &solved)
}

#[test]
fn each_row_and_cell_sizes_the_resolved_target_for_its_own_planes() {
    let (design, material) = fixture();
    let original = material.clone();
    let crown = range(25.0, 55.0, 30.0);
    let pavilion = range(41.0, 50.0, 9.0);
    let plan = plan_sweep(&design, CROWN, crown).expect("crown sweep");
    let grid = plan_sweep_2d(&design, CROWN, &crown, PAVILION, &pavilion).expect("grid");
    let cancel = AtomicBool::new(false);
    let options = SweepOptions {
        workers: 2,
        tilt_average: true,
    };
    let rows = sweep_tier_angle(&design, &plan, &material, &options, &cancel, &|_, _| {});
    let cells = sweep_two_tier_angles(&design, &grid, &material, &options, &cancel, &|_, _| {});
    assert_eq!(rows.rows.len(), 2);
    assert_eq!(cells.cells.len(), 4);

    let first = planes_at(&design, 25.0, -41.0);
    let first_gem = sized(&first);
    for cell in &cells.cells {
        let planes = planes_at(&design, cell.angle_a, cell.angle_b);
        let gem = sized(&planes);
        let direct = pose(&planes, &gem);
        let axes = profiles(&planes, &gem);
        let expected = average_axis_profiles(&axes).expect("measured tilt");
        let actual = cell.metrics.as_ref().expect("scored cell");
        assert_pose(actual, &direct);
        assert_eq!(actual.tilt, Some(expected));
        if cell.row == 0 {
            let row = &rows.rows[cell.col];
            assert_eq!(row.angle_deg.to_bits(), cell.angle_a.to_bits());
            assert_eq!(row.metrics.as_ref(), Some(actual));
        }
        if cell.row == 0 && cell.col == 1 {
            assert_ne!(measure_model_width(&planes), measure_model_width(&first));
            assert_ne!(
                gem.absorption_path_scale.to_bits(),
                first_gem.absorption_path_scale.to_bits()
            );
            assert_ne!(tone_bits(&planes, &gem), tone_bits(&planes, &first_gem));
        }
    }
    assert_eq!(material, original);
}

#[test]
fn both_supplied_scorers_size_the_supplied_masts_and_keep_the_same_profiles() {
    let (design, material) = fixture();
    let mut supplied = design.solve().expect("pinned tiers");
    let original = design_to_gpu_planes_from_solved(&design, &supplied);
    for tier in &mut supplied {
        tier.mast *= 0.6;
    }
    let planes = design_to_gpu_planes_from_solved(&design, &supplied);
    assert_ne!(measure_model_width(&planes), measure_model_width(&original));
    let gem = sized(&planes);
    let direct = pose(&planes, &gem);
    let axes = profiles(&planes, &gem);
    let original_gem = sized(&original);
    assert_ne!(tone_bits(&planes, &gem), tone_bits(&planes, &original_gem));

    let cancel = AtomicBool::new(false);
    let options = SweepOptions {
        workers: 1,
        tilt_average: true,
    };
    let run = || {
        scored_design(score_design_with_profiles(
            &design,
            Some(&supplied),
            &material,
            &options,
            &cancel,
        ))
    };
    let scored = run();
    assert_pose(&scored.metrics, &direct);
    assert_eq!(scored.metrics.tilt, average_axis_profiles(&axes));
    assert_eq!(scored.profiles, Some(axes));
    let metrics = score_design(&design, Some(&supplied), &material, &options, &cancel);
    assert_eq!(metrics, Ok(ScoreOutcome::Scored(Box::new(scored.clone()))));

    // Interleave a fresh solve with the supplied one to expose a cached scale.
    let quick = SweepOptions {
        tilt_average: false,
        ..options
    };
    let ordinary = scored_design(score_design(&design, None, &material, &quick, &cancel));
    assert_pose(&ordinary.metrics, &pose(&original, &original_gem));
    assert_eq!(run(), scored);
}

#[test]
fn a_prepared_single_stone_retains_the_callers_physical_width() {
    let (mut design, _) = fixture();
    let solved = design.solve().expect("pinned tiers");
    let planes = design_to_gpu_planes_from_solved(&design, &solved);
    let gem = sized(&planes);
    let direct = pose(&planes, &gem);
    let axes = profiles(&planes, &gem);

    // The caller prepared this geometry for a different finished size.
    // Reapplying the design's width would silently change its absorption.
    design.girdle_diameter_mm = Some(3.0);
    let resized = pleochroma::render_setup::material_for_stone(gem.clone(), 3.0, &planes);
    assert_ne!(tone_bits(&planes, &gem), tone_bits(&planes, &resized));
    let options = SweepOptions {
        workers: 1,
        tilt_average: true,
    };
    let scored = scored_design(score_prepared_design_with_profiles(
        &design,
        &solved,
        &gem,
        &options,
        &AtomicBool::new(false),
    ));
    assert_pose(&scored.metrics, &direct);
    assert_eq!(scored.metrics.tilt, average_axis_profiles(&axes));
    assert_eq!(scored.profiles, Some(axes));
}
