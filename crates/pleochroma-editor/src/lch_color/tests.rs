//! Body color solves, stored selections, swatches and axis editing.

use super::*;
use crate::{EditorSession, material_lookup::design_stone_material};
use pleochroma::{
    color::body_color::lch_to_lab,
    optics::absorption::{AbsorptionBand, AbsorptionTensor},
};
use pleochroma_cut_core::material::color::FANTASY_PATH_UNITS;

const BLUE: [f64; 3] = [50.0, 30.0, 265.0];

fn solved(path_mm: f64) -> LchSolve {
    solve_lch(BLUE, path_mm, &AtomicBool::new(false)).expect("not cancelled")
}

fn lightness(srgb: [f32; 3]) -> f64 {
    srgb_to_lab(srgb.map(f64::from))[0]
}

#[test]
fn picking_the_opened_color_again_moves_nothing() {
    let through_the_screen = |lch: [f64; 3]| {
        let bytes = crate::color_pattern::colors::lch_to_rgb(lch);
        lch_from_srgb(bytes.map(|byte| f64::from(byte) / 255.0))
    };
    for lch in [[45.0, 40.0, 265.0], [60.0, 30.0, 140.0], [50.0, 45.0, 30.0]] {
        let back = through_the_screen(lch);
        assert!((back[0] - lch[0]).abs() <= 1.0, "{lch:?} {back:?}");
        assert!((back[1] - lch[1]).abs() <= 1.0, "{lch:?} {back:?}");
        assert!((back[2] - lch[2]).abs() <= 1.5, "{lch:?} {back:?}");
    }
    // No screen shows this one: it is moved into the range.
    let back = through_the_screen([50.0, 130.0, 265.0]);
    assert!(back[1] < 130.0, "{back:?}");
}

#[test]
fn a_solve_carries_bands_and_four_swatches() {
    let solve = solved(5.0);
    assert!(!solve.bands.is_empty(), "a blue is not colorless");
    assert_eq!(solve.swatches.len(), SWATCH_WIDTHS_MM.len() + 1);
    assert_eq!(swatch_labels(5.0).len(), solve.swatches.len());
    assert!(solve.legacy_triple().iter().all(|v| v.is_finite()));
}

#[test]
fn the_stone_caption_names_the_stone_width() {
    assert_eq!(
        swatch_labels(8.0),
        vec!["3 mm", "5 mm", "10 mm", "This stone 8.0 mm"]
    );
}

#[test]
fn the_same_colour_is_deeper_in_a_larger_stone() {
    let solve = solved(5.0);
    let [at3, at5, at10, _] = [
        solve.swatches[0],
        solve.swatches[1],
        solve.swatches[2],
        solve.swatches[3],
    ];
    assert!(lightness(at10) < lightness(at5) && lightness(at5) < lightness(at3));
}

/// The last swatch is the solved color at the stone's own path, not a fixed one: a solve for a
/// path of 12 mm is shown at 12 mm, which differs from the swatch of the 5 mm stone.
#[test]
fn the_swatch_at_the_stones_own_path_is_the_solved_colour() {
    let path_mm = 12.0;
    let solve = solved(path_mm);
    let solution = solve_body_color(
        &BodyColorTarget { lch: BLUE, path_mm },
        &AtomicBool::new(false),
    )
    .expect("not cancelled");
    let amplitudes = solution.amplitudes_per_mm;
    assert_eq!(
        solve.swatches[3],
        body_color_swatches(&amplitudes, &[path_mm])[0]
    );
    assert_ne!(solve.swatches[3], solve.swatches[1], "not the 5 mm swatch");
    assert!(solve.reachable, "the typed blue is reachable at 12 mm");
}

#[test]
fn a_cancelled_solve_returns_none() {
    assert!(solve_lch(BLUE, 5.0, &AtomicBool::new(true)).is_none());
}

#[test]
fn applying_stores_bands_and_triple_and_a_repeat_is_not_an_edit() {
    let solve = solved(5.0);
    let plain = MaterialSelection::none();
    let stored = recoloured_with_solve(&plain, &solve).expect("a new color is an edit");
    assert_eq!(stored.body_color_override, Some(solve.legacy_triple()));
    assert_eq!(stored.body_color_bands_override, Some(solve.bands.clone()));
    assert!(recoloured_with_solve(&stored, &solve).is_none());
}

mod ranks;
mod swatches;

#[test]
fn a_colourless_solve_stores_no_bands() {
    let mut solve = solved(5.0);
    solve.bands.clear();
    let stored = recoloured_with_solve(&MaterialSelection::none(), &solve)
        .expect("a colorless color is an edit");
    assert_eq!(stored.body_color_bands_override, None);
    assert_eq!(stored.body_color_override, Some(solve.legacy_triple()));
}

#[test]
fn reopening_seeds_the_sliders_from_the_stored_colour() {
    let width = 5.0;
    let solve = solve_lch(BLUE, face_up_path_mm(Some(width)), &AtomicBool::new(false))
        .expect("not cancelled");
    let stored = recoloured_with_solve(&MaterialSelection::none(), &solve).expect("edit");
    let [l, c, h] = lch_from_material(&stored, width).expect("has a color");
    assert!((l - BLUE[0]).abs() < 6.0, "L* {l}");
    assert!((c - BLUE[1]).abs() < 10.0, "C* {c}");
    let hue_gap = ((h - BLUE[2] + 180.0).rem_euclid(360.0) - 180.0).abs();
    assert!(hue_gap < 15.0, "h {h}");
    assert_eq!(lch_from_material(&MaterialSelection::none(), width), None);
}

/// The `L*a*b*` of a tensor's unpolarised body color at `path_mm` under D65.
fn lab_of(tensor: &AbsorptionTensor, path_mm: f64) -> [f64; 3] {
    let srgb = body_colors(tensor, path_mm, Illuminant::D65)
        .unpolarised
        .srgb
        .map(|byte| f64::from(byte) / 255.0);
    srgb_to_lab(srgb)
}

fn with_rows(rows: &[[f32; 3]]) -> MaterialSelection {
    MaterialSelection::none().with_body_color_bands(None, Some(rows.to_vec()), None)
}

fn lab_distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (d0, d1, d2) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    d2.mul_add(d2, d1.mul_add(d1, d0 * d0)).sqrt()
}

#[test]
fn a_wavelength_domain_row_seeds_from_its_own_spectrum() {
    let rows = [[620.0_f32, 45.0, 0.3]];
    let width = 5.0;
    let path = face_up_path_mm(Some(width));
    let own = AbsorptionTensor::isotropic(vec![AbsorptionBand::new(620.0, 45.0, 0.3)]);
    let own_lab = lab_of(&own, path);
    let [l, c, h] = lch_from_material(&with_rows(&rows), width).expect("has a color");
    let [own_l, _own_c, own_h] = lab_to_lch(own_lab);
    let hue_gap = ((h - own_h + 180.0).rem_euclid(360.0) - 180.0).abs();
    assert!(hue_gap < 5.0, "h {h} vs its own spectrum {own_h}");
    assert!((l - own_l).abs() < 2.0, "L* {l} vs {own_l}");
    assert!(c > 0.0);

    // The comparison spectrum: 0.3 on the nearest basis band (620 nm, energy domain).
    let basis = AbsorptionTensor::isotropic(body_color_bands([0.0, 0.0, 0.0, 0.0, 0.0, 0.3, 0.0]));
    let basis_lab = lab_of(&basis, path);
    assert!(
        lab_distance(own_lab, basis_lab) > 1.0,
        "the wavelength Gaussian {own_lab:?} and the basis band {basis_lab:?} are different spectra"
    );
}

#[test]
fn an_off_basis_centre_still_seeds() {
    let [_l, c, _h] =
        lch_from_material(&with_rows(&[[700.0, 45.0, 1.0]]), 5.0).expect("an off-basis row seeds");
    assert!(c > 0.0, "C* {c}");
}

#[test]
fn duplicate_centres_add_up() {
    let row = [540.0_f32, 45.0, 0.1];
    let [one, _, _] = lch_from_material(&with_rows(&[row]), 5.0).expect("one row");
    let [two, _, _] = lch_from_material(&with_rows(&[row, row]), 5.0).expect("two rows");
    assert!(
        two < one,
        "two identical rows are darker: L* {two} vs {one}"
    );
}

#[test]
fn a_triple_only_design_seeds_from_the_triple() {
    let with_triple = MaterialSelection::none().with_body_color(Some([0.2, 0.4, 2.8]));
    assert!(lch_from_material(&with_triple, 5.0).is_some());
}

#[test]
fn a_legacy_triple_seeds_the_color_of_this_stone() {
    let triple = [0.2_f32, 0.4, 2.8];
    let legacy = MaterialSelection::none().with_body_color(Some(triple));
    let at_seven = lch_from_material(&legacy, 7.0).expect("a legacy triple seeds");
    let at_twelve = lch_from_material(&legacy, 12.0).expect("a legacy triple seeds");
    assert!(
        at_twelve[0] < at_seven[0],
        "12 mm {at_twelve:?} vs 7 mm {at_seven:?}"
    );
    let tensor = AbsorptionTensor::isotropic(legacy_rgb_bands(triple));
    let reference =
        lch_of_body_color(&body_colors(&tensor, FANTASY_PATH_UNITS, Illuminant::D65).unpolarised);
    assert_eq!(at_seven, reference);
}

#[test]
fn every_seed_is_inside_the_slider_ranges() {
    let strong = MaterialSelection::none().with_body_color(Some([5.0, 5.0, 0.0]));
    for width in [7.0, 12.0] {
        let [l, c, h] = lch_from_material(&strong, width).expect("a legacy triple seeds");
        assert!((0.0..=100.0).contains(&l), "L* {l}");
        assert!(c <= MAX_CHROMA, "C* {c}");
        assert!((0.0..360.0).contains(&h), "h {h}");
    }
}

#[test]
fn a_picked_colour_is_clamped_into_the_slider_ranges() {
    let [l, c, h] = lch_from_srgb([0.0, 0.0, 1.0]);
    assert!((0.0..=100.0).contains(&l));
    assert!((0.0..=MAX_CHROMA).contains(&c));
    assert!((0.0..360.0).contains(&h));
    let round_trip = lch_to_lab(lch_from_srgb([0.5, 0.5, 0.5]));
    assert!(round_trip[0] > 40.0 && round_trip[0] < 60.0);
}

#[test]
fn swatch_bytes_clamp_and_round() {
    assert_eq!(swatch_bytes([0.0, 1.0, 0.5]), [0, 255, 128]);
    assert_eq!(swatch_bytes([-0.2, 1.7, 0.0]), [0, 255, 0]);
    assert_eq!(
        swatch_bytes([f32::NEG_INFINITY, f32::INFINITY, f32::NAN]),
        [0, 255, 0]
    );
}

#[test]
fn the_badge_names_the_distance_when_not_reachable() {
    assert!(badge_text(0.8, true).starts_with("Reachable"));
    assert!(badge_text(7.2, false).contains("7.2"));
}

#[test]
fn the_badge_does_not_blame_the_size() {
    assert!(!badge_text(7.2, false).contains("size"));
}

#[test]
fn applying_a_solve_clears_the_stone_pattern() {
    use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};
    let pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    let patterned = MaterialSelection::none().with_color_pattern(Some(pattern));
    assert!(patterned.color_pattern_override.is_some());
    let stored = recoloured_with_solve(&patterned, &solved(5.0)).expect("an edit");
    assert!(stored.color_pattern_override.is_none());
}

/// The Custom Color editor solves at the path the render traces through the stone: the face-up
/// path of a per-millimetre material on the stone's own width (9.905 mm for the unset 7 mm
/// stone).
#[test]
fn the_solver_path_is_the_renders_face_up_path() {
    assert_eq!(
        face_up_path_mm(None).to_bits(),
        face_up_swatch_path(AbsorptionUnit::PerMm, 7.0).to_bits()
    );
    assert_eq!(
        face_up_path_mm(Some(8.0)).to_bits(),
        face_up_swatch_path(AbsorptionUnit::PerMm, 8.0).to_bits()
    );
}

/// A stored solve resolves to a `PerMm` material and the renderer supplies the scale
/// (girdle 5 mm over a model width of 2 = 2.5 mm per model unit). The color of that
/// material at the reference path (7.5 mm = 3 model units) matches the editor's swatch
/// within Delta E 2000 of 2.
#[test]
fn a_stored_solve_renders_as_a_per_mm_material_matching_the_swatch() {
    use pleochroma::{
        color::body_color::delta_e_2000,
        optics::materials::AbsorptionUnit,
        render_setup::{MaterialOverrides, apply_material_overrides},
    };
    let path_mm = 7.5;
    let solve = solved(path_mm);
    let base = MaterialSelection {
        name: Some("Diamond".to_string()),
        ..MaterialSelection::none()
    };
    let stored = recoloured_with_solve(&base, &solve).expect("a new color is an edit");
    let mut design = EditorSession::fresh().design;
    design.material = stored;
    let gem = design_stone_material(&design, &[])
        .expect("named diamond with a stored solve")
        .rendered(5.0);
    assert_eq!(gem.absorption_unit, AbsorptionUnit::PerMm);

    let sized = apply_material_overrides(
        gem,
        &MaterialOverrides {
            inclusion_sigma_s: 0.0,
            c_axis_override: None,
            alpha_axis_override: None,
            edge_rounding_radius: 0.0,
            stone_width_mm: 5.0,
        },
        Some(2.0),
    );
    assert!((sized.absorption_path_scale - 2.5).abs() < 1e-6);
    let model_path = 3.0_f64;
    let mm = f64::from(sized.absorption_path_scale) * model_path;
    let rendered = body_colors(&sized.absorption, mm, Illuminant::D65).unpolarised;
    let rendered_lab = srgb_to_lab(rendered.srgb.map(|v| f64::from(v) / 255.0));
    let swatch = *solve.swatches.last().expect("the stone's own swatch");
    let swatch_lab = srgb_to_lab(swatch.map(f64::from));
    let delta_e = delta_e_2000(rendered_lab, swatch_lab);
    assert!(delta_e < 2.0, "rendered vs swatch Delta E {delta_e}");
}

/// A Custom Color of a design with no girdle width set: the stone is drawn at the 7 mm default,
/// so the solve is at the render's face-up path for that width (`face_up_path_mm(None)`,
/// 9.905 mm) and the stored per-millimetre variant renders as the swatch the editor showed.
#[test]
fn a_custom_color_of_a_design_without_a_girdle_renders_as_its_swatch() {
    use pleochroma::{
        color::body_color::delta_e_2000,
        render_setup::{MODEL_UNIT_FACE_UP_PATH, MaterialOverrides, apply_material_overrides},
    };
    let solve =
        solve_lch(BLUE, face_up_path_mm(None), &AtomicBool::new(false)).expect("not cancelled");
    let width = stone_width_mm(None);
    let swatch = *solve.swatches.last().expect("the stone's own swatch");
    let choice = custom_choice(TensorRank::Isotropic, &[solve], width).expect("one row");
    let base = MaterialSelection {
        name: Some("Diamond".to_string()),
        ..MaterialSelection::none()
    };
    let stored = recoloured_with_choice(&base, choice).expect("a new color is an edit");
    let mut design = EditorSession::fresh().design;
    design.material = stored;
    let gem = design_stone_material(&design, &[])
        .expect("named diamond with a stored custom color")
        .rendered(width);
    assert_eq!(gem.absorption_unit, AbsorptionUnit::PerMm);
    let sized = apply_material_overrides(
        gem,
        &MaterialOverrides {
            inclusion_sigma_s: 0.0,
            c_axis_override: None,
            alpha_axis_override: None,
            edge_rounding_radius: 0.0,
            stone_width_mm: 0.0,
        },
        Some(2.0),
    );
    let mm = f64::from(sized.absorption_path_scale) * f64::from(MODEL_UNIT_FACE_UP_PATH);
    let rendered = body_colors(&sized.absorption, mm, Illuminant::D65).unpolarised;
    let rendered_lab = srgb_to_lab(rendered.srgb.map(|v| f64::from(v) / 255.0));
    let swatch_lab = srgb_to_lab(swatch.map(f64::from));
    let delta_e = delta_e_2000(rendered_lab, swatch_lab);
    assert!(delta_e < 2.0, "rendered vs swatch Delta E {delta_e}");
}

/// A design with `LCh` bands and a stored `absorption_path_scale_override` (24.5) renders
/// at `W / model_width`: the stored number is ignored for a per-millimetre material, the
/// renderer supplies the scale.
#[test]
fn an_old_stored_path_scale_is_ignored_for_a_banded_colour() {
    use pleochroma::render_setup::{MaterialOverrides, apply_material_overrides};
    let solve = solved(5.0);
    let old_file = MaterialSelection {
        name: Some("Diamond".to_string()),
        ..MaterialSelection::none()
    }
    .with_body_color_bands(Some(solve.legacy_triple()), Some(solve.bands), Some(24.5));
    assert_eq!(old_file.absorption_path_scale_override, Some(24.5));
    let mut design = EditorSession::fresh().design;
    design.material = old_file;
    let gem = design_stone_material(&design, &[])
        .expect("named diamond with legacy bands")
        .rendered(10.87);
    // Before the render step the stored scale is still on the material...
    assert_eq!(gem.absorption_path_scale, 24.5);
    let overrides = |stone_width_mm| MaterialOverrides {
        inclusion_sigma_s: 0.0,
        c_axis_override: None,
        alpha_axis_override: None,
        edge_rounding_radius: 0.0,
        stone_width_mm,
    };
    // ...and the render replaces it: W / model_width, 7 mm while no size is set.
    let sized = apply_material_overrides(gem.clone(), &overrides(10.87), Some(2.0));
    assert!((f64::from(sized.absorption_path_scale) - 10.87 / 2.0).abs() < 1e-5);
    let unsized_ = apply_material_overrides(gem, &overrides(0.0), Some(2.0));
    assert!((unsized_.absorption_path_scale - 3.5).abs() < 1e-6);
}

#[test]
fn a_preset_pick_after_a_custom_one_drops_the_bands() {
    let solve = solved(5.0);
    let stored = recoloured_with_solve(&MaterialSelection::none(), &solve).expect("edit");
    let preset = stored.with_body_color(Some([0.2, 0.4, 2.8]));
    assert_eq!(preset.body_color_bands_override, None);
}

const GREEN: [f64; 3] = [60.0, 35.0, 140.0];

fn solved_at(lch: [f64; 3]) -> LchSolve {
    solve_lch(lch, 5.0, &AtomicBool::new(false)).expect("not cancelled")
}

#[test]
fn the_rows_follow_the_hosts_rank() {
    let labels =
        |rank| -> Vec<&'static str> { axis_rows(rank).iter().map(|row| row.label).collect() };
    assert_eq!(labels(TensorRank::Isotropic), ["Color"]);
    assert_eq!(
        labels(TensorRank::Uniaxial),
        ["Along the Axis", "Across the Axis"]
    );
    assert_eq!(
        labels(TensorRank::Biaxial),
        ["\u{3b1}", "\u{3b2}", "\u{3b3}"]
    );
    for rank in [
        TensorRank::Isotropic,
        TensorRank::Uniaxial,
        TensorRank::Biaxial,
    ] {
        for row in axis_rows(rank) {
            assert!(!row.hint.is_empty() && !row.short.is_empty());
            assert!(
                !row.hint.contains(concat!("col", "our")),
                "user-facing text says color"
            );
        }
    }
}

/// Custom on a uniaxial host (Sapphire) is a pleochroic tensor of the host's rank, on an
/// isotropic host (Diamond) an isotropic one: a pleochroic stone never becomes isotropic.
#[test]
fn a_custom_color_has_the_rank_of_its_host() {
    use pleochroma::optics::materials::variants::{ColorVariant, VariantProvenance, tensor_rank};
    let sapphire = GemMaterial::sapphire();
    let diamond = GemMaterial::diamond();
    let solves = [solved_at(BLUE), solved_at(GREEN)];

    let choice = custom_choice(host_rank(&sapphire), &solves, 5.0).expect("two rows");
    assert!(choice.absorption.is_pleochroic);
    assert!(choice.absorption.beta_ray.is_none());
    assert_eq!(tensor_rank(&choice.absorption), TensorRank::Uniaxial);
    assert_eq!(choice.key, CUSTOM_VARIANT_KEY);
    assert_eq!(choice.label, CUSTOM_VARIANT_LABEL);
    assert_eq!(choice.unit, AbsorptionUnit::PerMm);
    // The choice stores the stone width it was solved for (one meaning for every variant).
    assert!((choice.reference_path_mm - 5.0).abs() < 1e-6);
    // The two directions carry the two picked colors, not one color twice.
    assert_ne!(choice.absorption.o_ray, choice.absorption.e_ray);
    // The result is a variant the host accepts.
    let as_variant = ColorVariant {
        key: choice.key.clone(),
        label: choice.label.clone(),
        material: sapphire.name.clone(),
        absorption: choice.absorption.clone(),
        unit: choice.unit,
        reference_path_mm: choice.reference_path_mm,
        provenance: VariantProvenance::User,
    };
    assert_eq!(as_variant.validate_for(&sapphire), Ok(()));

    let one = custom_choice(host_rank(&diamond), &solves[..1], 5.0).expect("one row");
    assert!(!one.absorption.is_pleochroic);
    assert_eq!(tensor_rank(&one.absorption), TensorRank::Isotropic);
    // A solve count that does not match the rank is refused, never padded.
    assert!(custom_choice(TensorRank::Biaxial, &solves, 5.0).is_none());
    assert!(custom_choice(TensorRank::Isotropic, &solves, 5.0).is_none());
}

#[test]
fn a_biaxial_host_gets_three_sets() {
    let solves = [
        solved_at(BLUE),
        solved_at(GREEN),
        solved_at([55.0, 40.0, 30.0]),
    ];
    let choice = custom_choice(TensorRank::Biaxial, &solves, 5.0).expect("three rows");
    assert!(choice.absorption.is_pleochroic);
    assert!(choice.absorption.beta_ray.is_some());
}

/// One colorless direction beside a colored one still gives a valid variant: no band set is
/// empty while another is not.
#[test]
fn a_colorless_row_beside_a_colored_one_stays_valid() {
    // A solve that found nothing to absorb (`bands` is empty for a colorless target).
    let colorless = || {
        let mut solve = solved_at(BLUE);
        solve.bands.clear();
        solve
    };
    let tensor = tensor_from_solves(TensorRank::Uniaxial, &[solved_at(BLUE), colorless()])
        .expect("two rows");
    assert!(!tensor.o_ray.is_empty() && !tensor.e_ray.is_empty());
    // Two colorless rows stay a colorless (empty) pleochroic tensor.
    let none =
        tensor_from_solves(TensorRank::Uniaxial, &[colorless(), colorless()]).expect("two rows");
    assert!(none.o_ray.is_empty() && none.e_ray.is_empty() && none.is_pleochroic);
}

/// A clear ray is stored explicitly as clear, zero absorption, not as a faint stand-in band;
/// the mixed stone stays a valid variant of its host and survives the stored forms (the
/// variant rows and the per-ray band rows of a library row) unchanged.
#[test]
fn a_clear_ray_is_stored_as_explicit_zero_absorption() {
    use pleochroma::optics::{
        absorption::{CLEAR_RAY_ROW, clear_ray_band},
        materials::variants::{ColorVariant, VariantProvenance, VariantTensorRows},
    };
    use pleochroma_cut_core::material::{
        RayBandRows, absorption_ray_bands_from_json, absorption_ray_bands_to_json,
    };
    let mut clear = solved_at(BLUE);
    clear.bands.clear();
    let sapphire = GemMaterial::sapphire();
    let choice =
        custom_choice(TensorRank::Uniaxial, &[solved_at(BLUE), clear], 5.0).expect("two rows");
    let tensor = &choice.absorption;
    assert_eq!(tensor.e_ray, vec![clear_ray_band()]);
    assert!(
        tensor.e_ray.iter().all(|band| band.peak == 0.0),
        "the clear ray absorbs exactly nothing"
    );
    assert!(tensor.o_ray.iter().all(|band| band.peak > 0.0));
    let as_variant = ColorVariant {
        key: choice.key.clone(),
        label: choice.label.clone(),
        material: sapphire.name.clone(),
        absorption: choice.absorption.clone(),
        unit: choice.unit,
        reference_path_mm: choice.reference_path_mm,
        provenance: VariantProvenance::User,
    };
    assert_eq!(as_variant.validate_for(&sapphire), Ok(()));
    // The stored variant rows give the tensor back bit for bit.
    assert_eq!(VariantTensorRows::from_tensor(tensor).to_tensor(), *tensor);
    // The per-ray band rows of a library row keep the clear ray as the explicit row.
    let rays = RayBandRows::from_tensor(tensor).expect("the rows carry the tensor");
    assert_eq!(rays.e, vec![CLEAR_RAY_ROW]);
    let json = absorption_ray_bands_to_json(&rays).expect("a clear ray row is usable");
    let back = absorption_ray_bands_from_json(&json).expect("it reads back");
    assert_eq!(back.to_tensor(), *tensor);
}

/// A file that stores the clear ray as a faint stand-in band still loads as before: the
/// stand-in is an ordinary band with its own tiny amplitude.
#[test]
fn an_old_file_with_a_stand_in_band_for_the_clear_ray_still_loads() {
    use pleochroma_cut_core::material::absorption_ray_bands_from_json;
    let old = r#"{"o":[[460.0,1500.0,0.25]],"e":[[550.0,1000.0,0.0001]]}"#;
    let rays = absorption_ray_bands_from_json(old).expect("the old rows are usable");
    let tensor = rays.to_tensor();
    assert_eq!(tensor.e_ray.len(), 1);
    assert!((tensor.e_ray[0].peak - 1.0e-4).abs() < 1e-9);
    assert!(tensor.is_pleochroic);
}

#[test]
fn the_seed_of_a_pleochroic_host_keeps_its_two_colors() {
    let sapphire = GemMaterial::sapphire();
    let seed = seed_axis_lch(&MaterialSelection::none(), &sapphire, 7.0);
    assert_eq!(seed.len(), 2);
    assert_ne!(seed[0], seed[1], "Sapphire's two rays are different colors");
    assert_eq!(
        seed,
        axis_lch_from_tensor(
            &sapphire.absorption,
            sapphire.absorption_unit,
            TensorRank::Uniaxial,
            7.0
        )
    );
    // An isotropic host seeds one row.
    assert_eq!(
        seed_axis_lch(&MaterialSelection::none(), &GemMaterial::diamond(), 7.0).len(),
        1
    );
}

/// Sapphire's own tensor is per model unit, so the seed reads it at the stone's face-up
/// path (one unit at 7 mm), never at the solver's millimetre path: that path is 5 to 10
/// times the optical density the render gives it and would open every built-in host black.
#[test]
fn a_built_in_hosts_seed_is_its_face_up_color_not_black() {
    let sapphire = GemMaterial::sapphire();
    assert_eq!(sapphire.absorption_unit, AbsorptionUnit::ModelUnit);
    let seed = seed_axis_lch(&MaterialSelection::none(), &sapphire, 7.0);
    let colors = body_colors(&sapphire.absorption, 1.0, Illuminant::D65);
    let expected = [
        lch_of_body_color(&colors.o_ray),
        lch_of_body_color(&colors.e_ray),
    ];
    assert_eq!(seed.len(), 2);
    for (row, (got, want)) in seed.iter().zip(expected).enumerate() {
        assert!(
            (got[0] - want[0]).abs() < 1.0,
            "row {row}: L* {} vs {}",
            got[0],
            want[0]
        );
        assert!(got[0] > 20.0, "row {row} opens black: L* {}", got[0]);
    }
    // A wider stone is deeper (the seed follows the width, like the render).
    let wide = seed_axis_lch(&MaterialSelection::none(), &sapphire, 14.0);
    assert!(
        wide[0][0] < seed[0][0],
        "L* {} vs {}",
        wide[0][0],
        seed[0][0]
    );
}

/// A per-millimetre tensor (a stored Custom Color) is read at the render's face-up path for the
/// stone width, the path its rows were solved at, so it seeds what it solved.
#[test]
fn a_per_millimetre_tensor_is_read_at_the_renders_face_up_path() {
    let tensor = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::energy(450.0, 3000.0, 0.08)],
        vec![AbsorptionBand::energy(620.0, 3000.0, 0.05)],
    );
    let read =
        |width| axis_lch_from_tensor(&tensor, AbsorptionUnit::PerMm, TensorRank::Uniaxial, width);
    let expected = |width: f64| {
        let path = face_up_swatch_path(AbsorptionUnit::PerMm, f64_to_f32(width));
        let colors = body_colors(&tensor, path, Illuminant::D65);
        vec![
            lch_of_body_color(&colors.o_ray),
            lch_of_body_color(&colors.e_ray),
        ]
    };
    assert_eq!(read(7.0), expected(7.0));
    assert_eq!(read(14.0), expected(14.0));
    assert_ne!(read(7.0), read(14.0), "a wider stone is deeper");
}

#[test]
fn the_seed_of_a_variant_is_the_color_of_its_directions() {
    let sapphire = GemMaterial::sapphire();
    let tensor = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::energy(450.0, 3000.0, 0.8)],
        vec![AbsorptionBand::energy(620.0, 3000.0, 0.5)],
    );
    let choice = VariantChoice {
        key: "sapphire.test".to_owned(),
        label: "Test".to_owned(),
        absorption: tensor.clone(),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 7.0,
    };
    let selection = MaterialSelection::none().with_color_variant(Some(choice));
    assert_eq!(
        seed_axis_lch(&selection, &sapphire, 7.0),
        axis_lch_from_tensor(&tensor, AbsorptionUnit::PerMm, TensorRank::Uniaxial, 7.0)
    );
}

/// A per-model-unit variant (such as a copy of a Material Default) is read in its own unit
/// too, so it does not open black either.
#[test]
fn the_seed_of_a_model_unit_variant_is_read_in_its_own_unit() {
    let sapphire = GemMaterial::sapphire();
    let choice = VariantChoice {
        key: "user.old".to_owned(),
        label: "Old Copy".to_owned(),
        absorption: sapphire.absorption.clone(),
        unit: AbsorptionUnit::ModelUnit,
        reference_path_mm: 7.0,
    };
    let selection = MaterialSelection::none().with_color_variant(Some(choice));
    let seed = seed_axis_lch(&selection, &sapphire, 7.0);
    assert_eq!(seed.len(), 2);
    assert_ne!(seed[0], seed[1]);
    assert!(seed.iter().all(|row| row[0] > 20.0), "{seed:?}");
}

#[test]
fn the_stone_width_is_the_girdle_or_seven() {
    assert_eq!(stone_width_mm(Some(10.87)), 10.87);
    for unset in [None, Some(0.0)] {
        assert!((stone_width_mm(unset) - 7.0).abs() < 1e-12);
    }
}

/// A non-finite or non-positive girdle width is no width set: the stone is the 7 mm default and
/// its face-up path is the default path.
#[test]
fn a_non_finite_girdle_is_the_default_stone() {
    for bad in [Some(f64::INFINITY), Some(f64::NAN), Some(-1.0)] {
        assert_eq!(stone_width_mm(bad), 7.0, "{bad:?}");
    }
    assert_eq!(face_up_path_mm(Some(f64::INFINITY)), face_up_path_mm(None));
}

#[test]
fn a_width_of_zero_is_the_default_width() {
    let default = f64::from(pleochroma::render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM);
    for (width, expected) in [(0.0, default), (-1.0, default), (6.5, 6.5), (f32::NAN, default)] {
        assert_eq!(shown_stone_width_mm(width), expected, "{width}");
    }
}

/// "Convert": a legacy single color seeds every row of a pleochroic host with it.
#[test]
fn a_legacy_color_seeds_every_row() {
    let legacy = MaterialSelection::none().with_body_color(Some([0.2, 0.4, 2.8]));
    let seed = seed_axis_lch(&legacy, &GemMaterial::sapphire(), 3.5);
    assert_eq!(seed.len(), 2);
    assert_eq!(seed[0], seed[1]);
    assert_eq!(Some(seed[0]), lch_from_material(&legacy, 3.5));
}

#[test]
fn solving_the_rows_reuses_an_unchanged_one() {
    let cancel = AtomicBool::new(false);
    let first = solve_axes(&[BLUE, GREEN], &[], 5.0, &cancel).expect("not cancelled");
    assert_eq!(first.len(), 2);
    let previous: Vec<Option<LchSolve>> = first.iter().cloned().map(Some).collect();
    let moved = [BLUE, [60.0, 35.0, 150.0]];
    let second = solve_axes(&moved, &previous, 5.0, &cancel).expect("not cancelled");
    assert_eq!(second[0], first[0], "the unchanged row is kept");
    assert_ne!(second[1], first[1]);
    assert_eq!(second[1].lch, moved[1]);
    assert!(solve_axes(&moved, &[], 5.0, &AtomicBool::new(true)).is_none());
}

#[test]
fn a_stored_custom_color_replaces_the_pattern_and_a_repeat_is_not_an_edit() {
    use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};
    let solves = [solved_at(BLUE), solved_at(GREEN)];
    let choice = custom_choice(TensorRank::Uniaxial, &solves, 5.0).expect("two rows");
    let patterned = MaterialSelection::none().with_color_pattern(Some(template(
        TemplateId::Watermelon,
        PatternAxis::TABLE_NORMAL,
    )));
    let stored = recoloured_with_choice(&patterned, choice.clone()).expect("an edit");
    assert!(stored.color_pattern_override.is_none());
    assert_eq!(stored.color_variant_override.as_ref(), Some(&choice));
    assert!(recoloured_with_choice(&stored, choice).is_none());
}

#[test]
fn color_families_name_the_basic_hues() {
    assert_eq!(color_family([50.0, 30.0, 265.0]), Some("Blue"));
    assert_eq!(color_family([60.0, 35.0, 140.0]), Some("Green"));
    assert_eq!(color_family([85.0, 60.0, 95.0]), Some("Yellow"));
    assert_eq!(color_family([50.0, 60.0, 35.0]), Some("Red"));
    assert_eq!(color_family([98.0, 2.0, 0.0]), Some("Colorless"));
    assert_eq!(color_family([50.0, 2.0, 0.0]), Some("Gray"));
    assert_eq!(
        color_family([50.0, 30.0, 625.0]),
        Some("Blue"),
        "the hue wraps"
    );
    assert_eq!(color_family(lch_from_srgb([0.0, 0.0, 1.0])), Some("Blue"));
    assert_eq!(color_family([50.0, 30.0, 315.0]), Some("Violet"));
    assert_eq!(color_family([50.0, 30.0, f64::NAN]), None);
    assert_eq!(color_family([f64::INFINITY, 30.0, 100.0]), None);
}

#[test]
fn a_body_colors_lch_is_inside_the_slider_ranges() {
    let tensor = AbsorptionTensor::isotropic(vec![AbsorptionBand::energy(450.0, 3000.0, 2.0)]);
    let color = body_colors(&tensor, 5.0, Illuminant::D65).unpolarised;
    let [l, c, h] = lch_of_body_color(&color);
    assert!((0.0..=100.0).contains(&l) && (0.0..=MAX_CHROMA).contains(&c));
    assert!((0.0..360.0).contains(&h));
}
