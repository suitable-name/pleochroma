//! Optimize must score the material described in the first progress line.

use super::blue_sapphire;
use crate::{
    material_lookup::MaterialProblem,
    optimize_view::{OptimizeMaterial, optimize_start_status, prepare_optimize_material},
    solve_policy::design_to_gpu_planes_from_solved,
    test_support::brilliant_session,
};
use pleochroma::{
    cast::f64_to_f32,
    geometry::meet_solver::{SolveStrategy, SolvedTier},
    optics::materials::{GemMaterial, OpticalCharacter, body_color::BODY_COLOR_PRESETS},
    render_setup::{
        MODEL_UNIT_FACE_UP_PATH, material_for_stone, material_for_stone_oriented,
        measure_model_width,
    },
};
use pleochroma_cut_core::{
    CrystalAxis, Design, MaterialSelection,
    material::pattern::{PatternAxis, TemplateId, follow_noted_pattern, template},
};

const START: &str = "Optimizing... 0 evaluations, 0.0s elapsed";
const GUESSED: &str = "Rated as Sapphire, guessed from the refractive index 1.7600.";
const TYPED: &str = "Rated using the typed refractive index 1.7600.";

fn starting_stone() -> (Design, Vec<SolvedTier>) {
    let mut design = brilliant_session().design;
    design.meta.refractive_index = 1.76;
    design.material = MaterialSelection::none();
    let solved = design.solve().expect("the brilliant solves");
    (design, solved)
}

fn prepare(
    design: &Design,
    solved: &[SolvedTier],
    custom: &[GemMaterial],
) -> Result<OptimizeMaterial, String> {
    let before = design.clone();
    let result = prepare_optimize_material(design, solved, custom);
    assert_eq!(design, &before);
    result
}

fn assert_start(material: &OptimizeMaterial, note: Option<&str>, status: &str) {
    assert_eq!(material.source_note.as_deref(), note);
    assert_eq!(
        optimize_start_status(material.source_note.as_deref()),
        status
    );
}

#[test]
fn a_named_custom_material_starts_without_a_note() {
    let (mut design, solved) = starting_stone();
    let mut custom = blue_sapphire();
    custom.name = "My blue".to_owned();
    design.material.name = Some(custom.name.clone());
    design.girdle_diameter_mm = Some(11.0);
    let planes = design_to_gpu_planes_from_solved(&design, &solved);
    let prepared = prepare(&design, &solved, std::slice::from_ref(&custom)).expect("custom");
    assert_start(&prepared, None, START);
    assert_eq!(prepared.gem, material_for_stone(custom, 11.0, &planes));
}

#[test]
fn a_schedule_guess_keeps_the_absorbing_dispersive_sapphire() {
    let (mut design, solved) = starting_stone();
    let planes = design_to_gpu_planes_from_solved(&design, &solved);
    let sapphire = GemMaterial::sapphire();
    assert_ne!(
        sapphire.absorption.o_ray,
        [] as [pleochroma::optics::absorption::AbsorptionBand; 0]
    );
    assert_ne!(
        sapphire.dispersion.evaluate(400.0),
        sapphire.dispersion.evaluate(700.0)
    );
    let mut shadow = GemMaterial::diamond();
    shadow.name = "Sapphire".to_owned();
    for width in [None, Some(11.0)] {
        design.girdle_diameter_mm = width;
        let expected = material_for_stone(
            sapphire.clone(),
            f64_to_f32(width.unwrap_or_default()),
            &planes,
        );
        let prepared = prepare(&design, &solved, std::slice::from_ref(&shadow)).expect("guess");
        assert_start(&prepared, Some(GUESSED), &format!("{START}. {GUESSED}"));
        assert_eq!(prepared.gem, expected);
    }
}

#[test]
fn a_typed_index_stays_flat_and_identified_with_or_without_color() {
    let (mut design, solved) = starting_stone();
    design.material.refractive_index_override = Some(1.76);
    design.girdle_diameter_mm = Some(11.0);
    let plain = prepare(&design, &solved, &[]).expect("typed index");
    assert_start(&plain, Some(TYPED), &format!("{START}. {TYPED}"));
    assert_eq!(plain.gem.optical_character, OpticalCharacter::Isotropic);
    assert_eq!(
        plain.gem.absorption.o_ray,
        [] as [pleochroma::optics::absorption::AbsorptionBand; 0]
    );

    let blue = BODY_COLOR_PRESETS[1].absorption_rgb;
    design.material = design.material.with_body_color(Some(blue));
    let colored = prepare(&design, &solved, &[]).expect("typed index with color");
    assert_start(&colored, Some(TYPED), &format!("{START}. {TYPED}"));
    assert_eq!(colored.gem.absorption, blue_sapphire().absorption);
    for gem in [plain.gem, colored.gem] {
        assert_eq!(gem.dispersion.evaluate(400.0), 1.76);
        assert_eq!(gem.dispersion.evaluate(700.0), 1.76);
    }
}

/// A horizontal table cuts a closed block without moving the four vertical
/// sides. All normal components, offsets and the caliper width are exact.
#[test]
fn the_four_unit_block_halves_the_reference_scale() {
    use crate::test_support::tier_with_indices;
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{PreformSpec, ScheduleMeta};

    let table = tier_with_indices("Table", 0.0, &[], MeetConstraint::ScaleReference(1.0));
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        vec![table],
    );
    design.meta.refractive_index = 1.76;
    design.girdle_diameter_mm = Some(6.5);
    design.material =
        MaterialSelection::none().with_body_color(Some(BODY_COLOR_PRESETS[1].absorption_rgb));
    let solved = design.solve().expect("pinned table");
    let planes = design_to_gpu_planes_from_solved(&design, &solved);
    assert_eq!(measure_model_width(&planes), Some(4.0));
    let scaled = prepare(&design, &solved, &[]).expect("table on a block");
    assert_eq!(
        scaled.gem.absorption_path_scale,
        6.5 / 7.0 / MODEL_UNIT_FACE_UP_PATH * (2.0 / 4.0)
    );
}

/// At y=0 the ideal girdle admits a unit disk (even the lower breaks
/// have mast 0.68 > sin(42.5°)), and opposite axial sides cap its width
/// at two. Each normal is normalized in f32. Allow four epsilons for
/// length error (dot, sqrt, reciprocal and product) and four for the
/// small tilt and azimuth errors at those axial sides. The scale itself
/// is checked exactly, including the final rounding after the f64 ratio.
fn brilliant_width(planes: &[pleochroma::geometry::GpuFacetPlane], ideal: f64) -> f64 {
    let measured = measure_model_width(planes).expect("closed brilliant");
    assert!((measured - ideal).abs() <= ideal * 8.0 * f64::from(f32::EPSILON));
    measured
}

#[test]
fn a_stone_size_scales_the_material_to_the_design_width() {
    let (mut design, solved) = starting_stone();
    let planes = design_to_gpu_planes_from_solved(&design, &solved);
    let blue = BODY_COLOR_PRESETS[1].absorption_rgb;
    let bands = [[560.0, 80.0, 0.4]];
    for width in [None, Some(6.5)] {
        design.girdle_diameter_mm = width;
        let mm = width.unwrap_or(7.0);
        let sizing = f64_to_f32(width.unwrap_or_default());

        // The legacy triple is calibrated at a girdle width of 7 mm.
        design.material = MaterialSelection::none().with_body_color(Some(blue));
        let color = prepare(&design, &solved, &[]).expect("legacy color");
        assert_start(&color, Some(GUESSED), &format!("{START}. {GUESSED}"));
        assert_eq!(
            color.gem,
            material_for_stone(blue_sapphire(), sizing, &planes)
        );
        let measured = brilliant_width(&planes, 2.0);
        let reference_scale = f64_to_f32(mm) / 7.0 / MODEL_UNIT_FACE_UP_PATH;
        assert_eq!(
            color.gem.absorption_path_scale,
            f64_to_f32(f64::from(reference_scale) * (2.0 / measured))
        );

        if width.is_some() {
            // Double the rough too, so no new intersection with a preform
            // face can change the outline. Scaling by two is exact in binary.
            let mut large = design.clone();
            large.preform.half_width *= 2.0;
            large.preform.depth *= 2.0;
            let mut doubled = solved.clone();
            for tier in &mut doubled {
                tier.mast *= 2.0;
            }
            let wide = design_to_gpu_planes_from_solved(&large, &doubled);
            let wide_width = brilliant_width(&wide, 4.0);
            assert_eq!(wide_width, 2.0 * measured);
            let scaled = prepare(&large, &doubled, &[]).expect("doubled brilliant");
            assert_eq!(
                scaled.gem.absorption_path_scale,
                f64_to_f32(f64::from(reference_scale) * (2.0 / wide_width))
            );
            assert_eq!(
                scaled.gem.absorption_path_scale,
                color.gem.absorption_path_scale * 0.5
            );
        }

        // Band strengths are per millimeter. The supplied masts set the model width.
        design.material =
            MaterialSelection::none().with_body_color_bands(None, Some(bands.to_vec()), Some(1.0));
        let mut smaller = solved.clone();
        for tier in &mut smaller {
            tier.mast *= 0.9;
        }
        let scaled = design_to_gpu_planes_from_solved(&design, &smaller);
        assert_ne!(measure_model_width(&planes), measure_model_width(&scaled));
        for (solve, gpu) in [(&solved, &planes), (&smaller, &scaled)] {
            let model_width = measure_model_width(gpu).expect("closed brilliant");
            let banded = prepare(&design, solve, &[]).expect("banded color");
            let base = GemMaterial::sapphire().with_body_color_bands(&bands, 1.0);
            assert_eq!(banded.gem, material_for_stone(base, sizing, gpu));
            assert_eq!(
                banded.gem.absorption_path_scale,
                f64_to_f32(mm / model_width)
            );
        }
    }
}

#[test]
fn the_stones_pattern_follows_the_authored_axis() {
    let (mut design, solved) = starting_stone();
    design.material.name = Some("Sapphire".to_owned());
    design.girdle_diameter_mm = Some(11.0);
    design.render_effects.c_axis_override_enabled = true;
    design.render_effects.c_axis_tilt_deg = 90.0;
    design.render_effects.c_axis_azimuth_deg = 0.0;
    let mut pattern = template(TemplateId::Bicolor, PatternAxis::FollowsCrystalAxis);
    for at in pattern.unsolved_colors() {
        pattern.set_color_bands(at, vec![[520.0, 40.0, 0.3]]);
    }
    design.material.color_pattern_override = Some(pattern);
    let base = design
        .material
        .apply_overrides_at_width(GemMaterial::sapphire(), 11.0);
    assert!(base.zoning.is_some());
    let planes = design_to_gpu_planes_from_solved(&design, &solved);
    let axis = CrystalAxis::slider_direction(90.0, 0.0);
    let mut expected = material_for_stone_oriented(base, 11.0, &planes, Some((axis, None)));
    follow_noted_pattern(&mut expected);
    let prepared = prepare(&design, &solved, &[]).expect("patterned sapphire");
    assert_start(&prepared, None, START);
    assert_eq!(prepared.gem.c_axis, axis);
    assert_eq!(prepared.gem, expected);
}

#[test]
fn material_errors_prevent_a_start_even_on_a_valid_stone() {
    let (mut design, solved) = starting_stone();
    design.material.name = Some("Deleted".to_owned());
    for typed in [None, Some(1.76)] {
        design.material.refractive_index_override = typed;
        assert_eq!(
            prepare(&design, &solved, &[]),
            Err(MaterialProblem::NotInCatalog("Deleted".to_owned()).sentence())
        );
    }
    design.material = MaterialSelection::none();
    design.meta.refractive_index = 1.90;
    assert_eq!(
        prepare(&design, &solved, &[]),
        Err(MaterialProblem::NoMaterial(1.90).sentence())
    );

    design.meta.refractive_index = 1.76;
    for invalid in [1.0, 1.0 + f64::EPSILON, f64::MAX] {
        design.material.refractive_index_override = Some(invalid);
        assert_eq!(
            prepare(&design, &solved, &[]),
            Err(MaterialProblem::InvalidRefractiveIndex(invalid).sentence())
        );
    }
}

#[test]
fn an_invalid_supplied_solve_cannot_be_replaced_by_a_fresh_one() {
    let (design, solved) = starting_stone();
    assert!(prepare(&design, &solved, &[]).is_ok());
    assert!(prepare(&design, &solved[1..], &[]).is_err());
    let mut failed = solved.clone();
    failed[0].strategy = SolveStrategy::Failed;
    assert_eq!(
        prepare(&design, &failed, &[]),
        Err("The solver could not place 1 tier.".to_owned())
    );

    // Finite, aligned masts alone cannot prove that the cut stone has volume.
    for mast in [0.0, 100.0] {
        let mut invalid = solved.clone();
        for tier in &mut invalid {
            tier.mast = mast;
        }
        assert!(prepare(&design, &invalid, &[]).is_err());
    }
}
