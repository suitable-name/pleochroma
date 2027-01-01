//! Tests of the render-time material resolution and override stack (`render_setup::materials`).

use super::*;

#[test]
fn a_lookup_takes_custom_before_built_in_and_builds_no_table() {
    use crate::optics::materials::TABLE_BUILDS;
    use std::{cell::Cell, ptr};

    let custom = [
        GemMaterial::new_custom("Ruby", 1.9, 0.02, 0.0, [0.0; 3]),
        GemMaterial::new_custom("ruby", 2.0, 0.02, 0.0, [0.0; 3]),
    ];
    let built_in = GemMaterial::built_in();
    let before = TABLE_BUILDS.with(Cell::get);
    let entry = |name| {
        built_in
            .iter()
            .find(|material| material.name == name)
            .expect("built-in entry")
    };

    for (catalog, name, expected) in [
        (custom.as_slice(), "RUBY", &custom[0]),
        (&[][..], "RUBY", entry("Ruby")),
        (custom.as_slice(), "sapphire", entry("Sapphire")),
    ] {
        assert!(ptr::eq(find_material(catalog, name).expect("material"), expected));
    }
    assert!(find_material(&[], "Custom Ruby").is_none());
    assert!(find_material(&[], "").is_none());
    assert!(find_material(&custom, " Ruby").is_none());
    assert_eq!(TABLE_BUILDS.with(Cell::get), before);
}

const OFF: MaterialOverrides = MaterialOverrides {
    inclusion_sigma_s: 0.0,
    c_axis_override: None,
    alpha_axis_override: None,
    edge_rounding_radius: 0.0,
    stone_width_mm: 0.0,
};

fn sized(width_mm: f32) -> MaterialOverrides {
    MaterialOverrides {
        stone_width_mm: width_mm,
        ..OFF
    }
}

/// Every `ModelUnit` built-in (all but the zoned Ametrine, which is `PerMm`) and every
/// legacy-triple color: scale `(W / 7 / K) * (2.0 / w)` for the stone width `W` (7 mm while
/// unset) and the design's model width `w` (`K = MODEL_UNIT_FACE_UP_PATH`; `None` is taken as
/// the reference width 2.0).
#[test]
fn model_unit_materials_scale_with_the_width_over_seven_mm() {
    let mut materials: Vec<GemMaterial> = GemMaterial::all_materials()
        .into_iter()
        .filter(|m| m.absorption_unit == AbsorptionUnit::ModelUnit)
        .collect();
    materials.push(GemMaterial::sapphire().with_body_color([0.2, 0.9, 0.3]));
    materials.push(GemMaterial::new_custom(
        "Fantasy",
        1.7,
        0.02,
        0.0,
        [0.1, 0.4, 0.9],
    ));
    for material in materials {
        assert_eq!(material.absorption_unit, AbsorptionUnit::ModelUnit);
        for model_width in [None, Some(1.0), Some(2.0), Some(4.0)] {
            let ratio = REFERENCE_MODEL_WIDTH / model_width.unwrap_or(REFERENCE_MODEL_WIDTH);
            let expected =
                |width_mm: f64| width_mm / 7.0 / f64::from(MODEL_UNIT_FACE_UP_PATH) * ratio;
            let close = |actual: f32, wanted: f64| {
                (f64::from(actual) - wanted).abs() <= 1e-6 * wanted.abs()
            };
            let unset = apply_material_overrides(material.clone(), &OFF, model_width);
            assert!(
                close(unset.absorption_path_scale, expected(7.0)),
                "{} at model width {model_width:?}: {}",
                material.name,
                unset.absorption_path_scale
            );
            let seven = apply_material_overrides(material.clone(), &sized(7.0), model_width);
            assert_eq!(
                seven.absorption_path_scale, unset.absorption_path_scale,
                "{}",
                material.name
            );
            let big = apply_material_overrides(material.clone(), &sized(10.87), model_width);
            assert!(
                close(big.absorption_path_scale, expected(f64::from(10.87_f32))),
                "{} at model width {model_width:?}: {}",
                material.name,
                big.absorption_path_scale
            );
        }
    }
}

/// Band colors and physics recipes are `PerMm`: `W / model_width`, 7 mm when no size is set.
#[test]
fn per_mm_materials_scale_with_the_width_over_the_model_width() {
    let banded = GemMaterial::sapphire().with_body_color_bands(&[[550.0, 60.0, 0.3]], 1.0);
    assert_eq!(banded.absorption_unit, AbsorptionUnit::PerMm);
    let model_width = 2.1_f64;
    let unset = apply_material_overrides(banded.clone(), &OFF, Some(model_width));
    assert!((f64::from(unset.absorption_path_scale) - 7.0 / model_width).abs() < 1e-5);
    let sized_up = apply_material_overrides(banded.clone(), &sized(10.87), Some(model_width));
    assert!((f64::from(sized_up.absorption_path_scale) - 10.87 / model_width).abs() < 1e-5);
    // No measurable width: the material keeps the scale it has.
    let unmeasured = apply_material_overrides(banded.clone(), &sized(10.87), None);
    assert_eq!(
        unmeasured.absorption_path_scale,
        banded.absorption_path_scale
    );
    assert!(needs_model_width(&banded));
    // Every material reads the model width: a `ModelUnit` one for the reference-width rescale.
    assert!(needs_model_width(&GemMaterial::sapphire()));
}

/// An unmeasurable arrangement leaves a `ModelUnit` material at the calibrated look (taken as
/// the reference width), never at the raw scale 1.0; a degenerate width (zero, negative, NaN)
/// does the same.
#[test]
fn a_model_unit_material_without_a_measurable_width_keeps_the_reference_look() {
    for width_mm in [0.0_f32, 7.0, 10.87] {
        let reference =
            absorption_path_scale_for(AbsorptionUnit::ModelUnit, width_mm, Some(2.0)).expect("set");
        for model_width in [None, Some(0.0), Some(-1.0), Some(f64::NAN)] {
            assert_eq!(
                absorption_path_scale_for(AbsorptionUnit::ModelUnit, width_mm, model_width),
                Some(reference),
                "{width_mm} mm, model width {model_width:?}"
            );
        }
    }
}

/// The inclusion coefficient is the caller's number untouched: the size never reaches it.
#[test]
fn the_stone_size_never_changes_the_scattering_coefficient() {
    let with = |width_mm: f32| {
        apply_material_overrides(
            GemMaterial::sapphire(),
            &MaterialOverrides {
                inclusion_sigma_s: 0.2,
                stone_width_mm: width_mm,
                ..OFF
            },
            Some(2.0),
        )
    };
    assert_eq!(with(0.0).scattering_sigma_s, 0.2);
    assert_eq!(with(5.0).scattering_sigma_s, 0.2);
    assert_eq!(with(12.0).scattering_sigma_s, 0.2);
}

#[test]
fn effective_width_defaults_to_seven_mm() {
    assert_eq!(effective_stone_width_mm(0.0), 7.0);
    assert_eq!(effective_stone_width_mm(5.0), 5.0);
    assert_eq!(effective_stone_width_mm(f32::INFINITY), 7.0);
    assert_eq!(effective_stone_width_mm(f32::NAN), 7.0);
}

#[test]
fn unusable_axis_overrides_are_dropped_and_non_unit_ones_normalised() {
    assert_eq!(usable_axis(Vec3::ZERO), None);
    assert_eq!(usable_axis(Vec3::new(f32::NAN, 0.0, 0.0)), None);
    assert_eq!(usable_axis(Vec3::Y), Some(Vec3::Y));
    let scaled = usable_axis(Vec3::new(0.0, 3.0, 0.0)).expect("a non-zero axis");
    assert!((scaled.length() - 1.0).abs() < 1e-6);
}

/// A finite override too long to square keeps its direction and builds a material that
/// passes admission. Dropping it (on `!len_sq.is_finite()`) would keep the stored `+Y`.
#[test]
fn an_axis_override_too_long_to_square_keeps_its_direction() {
    assert_eq!(usable_axis(Vec3::new(1.0e20, 0.0, 0.0)), Some(Vec3::X));
    let oblique = usable_axis(Vec3::new(3.0e20, 0.0, -4.0e20)).expect("a direction");
    assert!(
        (oblique - Vec3::new(0.6, 0.0, -0.8)).length() < 1e-6,
        "{oblique:?}"
    );
    let material = apply_material_overrides(
        GemMaterial::sapphire(),
        &MaterialOverrides {
            c_axis_override: Some(Vec3::new(1.0e20, 0.0, 0.0)),
            ..OFF
        },
        Some(2.0),
    );
    assert_eq!(material.c_axis, Vec3::X);
    assert_eq!(material.validate(), Ok(()));
}

/// An infinite stone width is "not set" for both units, so a `ModelUnit` material keeps the
/// calibrated scale (never the raw 1.0) and the face-up swatch path stays finite; a zero or
/// non-unit axis override never reaches the material as given.
#[test]
fn an_infinite_stone_width_and_unusable_axes_are_hardened_at_the_setup_edge() {
    use crate::optics::materials::variants::face_up_swatch_path;
    for unit in [AbsorptionUnit::ModelUnit, AbsorptionUnit::PerMm] {
        assert_eq!(
            absorption_path_scale_for(unit, f32::INFINITY, Some(2.0)),
            absorption_path_scale_for(unit, 0.0, Some(2.0)),
            "{unit:?}"
        );
        assert!(
            face_up_swatch_path(unit, f32::INFINITY).is_finite(),
            "{unit:?}"
        );
        assert_eq!(
            face_up_swatch_path(unit, f32::INFINITY),
            face_up_swatch_path(unit, 0.0),
            "{unit:?}"
        );
    }
    let turned = |axis: Vec3| {
        apply_material_overrides(
            GemMaterial::sapphire(),
            &MaterialOverrides {
                c_axis_override: Some(axis),
                ..OFF
            },
            Some(2.0),
        )
        .c_axis
    };
    let stored = GemMaterial::sapphire().c_axis;
    assert_eq!(turned(Vec3::ZERO), stored, "a zero axis is dropped");
    let long = turned(Vec3::new(0.0, 0.0, 4.0));
    assert!(
        (long.length() - 1.0).abs() < 1e-6,
        "{long:?} is a unit axis"
    );
}

// ---- regression locks ----

/// The unit decision of every built-in, written out. A new material fails
/// `every_built_in_has_a_deliberate_absorption_unit` until it is added here (or to
/// `ZONED_BUILT_IN_UNITS` when it is a zoned one): choose `ModelUnit` only for
/// absorption tuned per model unit for a ~7 mm stone, `PerMm` for a physical per-millimetre
/// one.
const BUILT_IN_UNITS: &[(&str, AbsorptionUnit)] = &[
    ("Diamond", AbsorptionUnit::ModelUnit),
    ("Sapphire", AbsorptionUnit::ModelUnit),
    ("Ruby", AbsorptionUnit::ModelUnit),
    ("Emerald", AbsorptionUnit::ModelUnit),
    ("Zircon", AbsorptionUnit::ModelUnit),
    ("Alexandrite", AbsorptionUnit::ModelUnit),
    ("Topaz", AbsorptionUnit::ModelUnit),
    ("Spinel", AbsorptionUnit::ModelUnit),
    ("Quartz", AbsorptionUnit::ModelUnit),
    ("Tourmaline", AbsorptionUnit::ModelUnit),
    ("Tanzanite", AbsorptionUnit::ModelUnit),
    ("Synthetic Moissanite", AbsorptionUnit::ModelUnit),
    ("Cubic Zirconia", AbsorptionUnit::ModelUnit),
    ("Aquamarine", AbsorptionUnit::ModelUnit),
    ("Morganite", AbsorptionUnit::ModelUnit),
    ("Chrysoberyl (Yellow)", AbsorptionUnit::ModelUnit),
    ("Amethyst", AbsorptionUnit::ModelUnit),
    ("Citrine", AbsorptionUnit::ModelUnit),
    ("Pyrope Garnet", AbsorptionUnit::ModelUnit),
    ("Almandine Garnet", AbsorptionUnit::ModelUnit),
    ("Spessartine Garnet", AbsorptionUnit::ModelUnit),
    (
        "Color-Change Garnet (Pyrope-Spessartine)",
        AbsorptionUnit::ModelUnit,
    ),
    ("Grossular Garnet (Tsavorite)", AbsorptionUnit::ModelUnit),
    ("Andradite Garnet (Demantoid)", AbsorptionUnit::ModelUnit),
    ("Peridot", AbsorptionUnit::ModelUnit),
    ("YAG", AbsorptionUnit::ModelUnit),
    ("GGG", AbsorptionUnit::ModelUnit),
    ("Benitoite", AbsorptionUnit::ModelUnit),
    ("Andalusite", AbsorptionUnit::ModelUnit),
    ("Opal", AbsorptionUnit::ModelUnit),
    ("Glass (N-BK7)", AbsorptionUnit::ModelUnit),
    ("Glass (F2)", AbsorptionUnit::ModelUnit),
    ("Rutile", AbsorptionUnit::ModelUnit),
    ("Precious Opal (White)", AbsorptionUnit::ModelUnit),
    ("Precious Opal (Black)", AbsorptionUnit::ModelUnit),
    ("Labradorite", AbsorptionUnit::ModelUnit),
    ("Moonstone", AbsorptionUnit::ModelUnit),
    ("Titanite (Sphene)", AbsorptionUnit::ModelUnit),
    ("Nanosital", AbsorptionUnit::ModelUnit),
];

/// The zoned built-ins: the zoned Ametrine is a physical, per-millimetre material (its zones
/// are chromophore recipes).
const ZONED_BUILT_IN_UNITS: &[(&str, AbsorptionUnit)] = &[("Ametrine", AbsorptionUnit::PerMm)];

/// Optical density of `material` at `lambda_nm` over `path_units` model units, as the tracer
/// computes it: summed band absorption (ordinary ray) times `absorption_path_scale` times the
/// path.
fn density(material: &GemMaterial, lambda_nm: f32, path_units: f32) -> f64 {
    let alpha: f32 = material
        .absorption
        .o_ray
        .iter()
        .map(|band| band.evaluate(lambda_nm))
        .sum();
    f64::from(alpha) * f64::from(material.absorption_path_scale) * f64::from(path_units)
}

fn transmittance(material: &GemMaterial, lambda_nm: f32, path_units: f32) -> f64 {
    (-density(material, lambda_nm, path_units)).exp()
}

#[test]
fn every_built_in_has_a_deliberate_absorption_unit() {
    let materials = GemMaterial::all_materials();
    let decisions = || BUILT_IN_UNITS.iter().chain(ZONED_BUILT_IN_UNITS);
    for material in &materials {
        let decided = decisions()
            .find(|(name, _)| *name == material.name)
            .unwrap_or_else(|| {
                panic!(
                    "built-in {} has no entry in BUILT_IN_UNITS: decide its absorption unit",
                    material.name
                )
            });
        assert_eq!(material.absorption_unit, decided.1, "{}", material.name);
    }
    assert_eq!(
        materials.len(),
        decisions().count(),
        "BUILT_IN_UNITS / ZONED_BUILT_IN_UNITS lists a material that no longer exists"
    );
}

/// For every built-in: unset and 7 mm give the identical material, 14 mm is exactly twice
/// the optical density of 7 mm, and a `ModelUnit` built-in at model width 1.0 has exactly twice
/// the scale it has at the reference width 2.0 (an unmeasurable width is the reference width).
#[test]
fn every_built_in_scales_with_size_and_reference_width() {
    for material in GemMaterial::all_materials() {
        let model_unit = material.absorption_unit == AbsorptionUnit::ModelUnit;
        // A `PerMm` built-in (the zoned Ametrine) has the scale `W / model_width` and an
        // unmeasurable width (`None`) leaves its scale alone, so the `None` case only applies
        // to a `ModelUnit` one.
        for model_width in [None, Some(1.0), Some(2.0), Some(3.7)] {
            if !model_unit && model_width.is_none() {
                let untouched = apply_material_overrides(material.clone(), &OFF, None);
                assert_eq!(
                    untouched.absorption_path_scale, material.absorption_path_scale,
                    "{}: an unmeasurable width must leave a PerMm scale alone",
                    material.name
                );
                continue;
            }
            let unset = apply_material_overrides(material.clone(), &OFF, model_width);
            let seven = apply_material_overrides(material.clone(), &sized(7.0), model_width);
            let fourteen = apply_material_overrides(material.clone(), &sized(14.0), model_width);
            assert_eq!(unset, seven, "{}: unset != 7 mm", material.name);
            if model_unit {
                let at = |w: Option<f64>| {
                    apply_material_overrides(material.clone(), &sized(7.0), w).absorption_path_scale
                };
                assert_eq!(at(None), at(Some(2.0)), "{}: None != 2.0", material.name);
                assert_eq!(
                    at(Some(1.0)),
                    2.0 * at(Some(2.0)),
                    "{}: width 1.0 is not twice width 2.0",
                    material.name
                );
            }
            assert_eq!(
                fourteen.absorption_path_scale,
                2.0 * seven.absorption_path_scale,
                "{}",
                material.name
            );
            for lambda in [450.0_f32, 530.0, 650.0] {
                assert_eq!(
                    density(&fourteen, lambda, 5.0),
                    2.0 * density(&seven, lambda, 5.0),
                    "{} at {lambda} nm",
                    material.name
                );
            }
        }
    }
}

/// An unmeasurable plane arrangement (`model_width` `None`) scales a `ModelUnit`
/// material exactly as the reference width does and leaves a `PerMm` material's scale untouched.
#[test]
fn unmeasurable_model_width_scales_model_unit_and_spares_per_mm() {
    let model_unit = GemMaterial::all_materials()
        .into_iter()
        .find(|m| m.absorption_unit == AbsorptionUnit::ModelUnit)
        .expect("a ModelUnit built-in");
    let unmeasured = apply_material_overrides(model_unit.clone(), &OFF, None);
    let at_reference =
        apply_material_overrides(model_unit.clone(), &OFF, Some(REFERENCE_MODEL_WIDTH));
    assert_eq!(unmeasured, at_reference, "{}", model_unit.name);
    assert_ne!(
        unmeasured.absorption_path_scale, 1.0,
        "{}: the ModelUnit calibration scale must apply",
        model_unit.name
    );

    let per_mm = GemMaterial::all_materials()
        .into_iter()
        .find(|m| m.absorption_unit == AbsorptionUnit::PerMm)
        .expect("a PerMm built-in (the zoned Ametrine)");
    let unsized_scale = per_mm.absorption_path_scale;
    for overrides in [&OFF, &sized(14.0)] {
        let result = apply_material_overrides(per_mm.clone(), overrides, None);
        assert_eq!(
            result.absorption_path_scale, unsized_scale,
            "{}: a PerMm scale must stay untouched without a model width",
            per_mm.name
        );
    }
}

fn green_preset() -> [f32; 3] {
    crate::optics::materials::body_color::BODY_COLOR_PRESETS
        .iter()
        .find(|preset| preset.label.to_ascii_lowercase().contains("green"))
        .expect("a green body-color preset")
        .absorption_rgb
}

/// `material` with the stored (uncalibrated) scale 1.0: the "per model unit" numbers the swatch
/// is tuned on.
fn bare(material: GemMaterial) -> GemMaterial {
    material.with_absorption_path_scale(1.0)
}

/// The transmittance the swatch shows over ONE model unit at `lambda_nm`.
fn one_unit_swatch_transmittance(material: &GemMaterial, lambda_nm: f32) -> f64 {
    transmittance(&bare(material.clone()), lambda_nm, 1.0)
}

/// A 10.87 mm green cubic zirconia must not render black. The swatch shows the absorption over
/// one model unit; the render integrates it over the face-up path (`K` units, scale
/// `10.87 / 7 / K`).
///
/// Arithmetic (green preset `[2.2, 0.2, 2.0]`: the stone's alpha at 550 nm is about 1.34 per
/// unit): the 1-unit swatch has `T1 = exp(-1.34) = 0.26`, so the face-up transmittance is
/// `T = T1^(10.87/7) = 0.125`. A design of model width `w` raises that exponent by `2.0 / w`,
/// since the same physical stone is a longer path per model unit. The floor 0.05 is well below.
#[test]
fn regression_green_cubic_zirconia_at_10_87_mm_is_not_black() {
    let green = GemMaterial::by_name("Cubic Zirconia")
        .expect("built-in")
        .with_body_color(green_preset());
    let t1 = one_unit_swatch_transmittance(&green, 550.0);
    for model_width in [1.8, 2.0, 2.2] {
        let expected = t1.powf(f64::from(10.87_f32 / 7.0) * REFERENCE_MODEL_WIDTH / model_width);
        let stone = apply_material_overrides(green.clone(), &sized(10.87), Some(model_width));
        let t_green = transmittance(&stone, 550.0, MODEL_UNIT_FACE_UP_PATH);
        assert!(
            (t_green / expected - 1.0).abs() < 1e-3,
            "model width {model_width}: green T {t_green} vs analytic {expected}"
        );
        assert!(
            t_green > 0.05,
            "model width {model_width}: green T {t_green} (old behaviour: 3e-5)"
        );
        assert!(t_green > transmittance(&stone, 450.0, MODEL_UNIT_FACE_UP_PATH));
        assert!(t_green > transmittance(&stone, 650.0, MODEL_UNIT_FACE_UP_PATH));
    }
}

/// Same check for plain Emerald and Ruby at 10.87 mm: the face-up transmittance equals the
/// 1-unit swatch raised to `10.87 / 7`, and the own color channel stays above the opposite one.
///
/// Emerald (alpha at 530 nm about 0.57 per unit) gives `T = exp(-0.57 * 1.553) = 0.41`, and the
/// 0.2 floor is well below it. Ruby has no absolute floor beyond 0.05: its swatch T is already
/// high, so the analytic equality is the real check.
#[test]
fn regression_emerald_and_ruby_at_10_87_mm_stay_colored() {
    let factor = f64::from(10.87_f32 / 7.0);
    let emerald = apply_material_overrides(GemMaterial::emerald(), &sized(10.87), Some(2.0));
    let green = transmittance(&emerald, 530.0, MODEL_UNIT_FACE_UP_PATH);
    let expected = one_unit_swatch_transmittance(&GemMaterial::emerald(), 530.0).powf(factor);
    assert!(
        (green / expected - 1.0).abs() < 1e-3,
        "emerald {green} vs {expected}"
    );
    assert!(
        green > 0.2,
        "emerald green T {green} (old behaviour: 0.012)"
    );
    assert!(green > 1.5 * transmittance(&emerald, 650.0, MODEL_UNIT_FACE_UP_PATH));
    let ruby = apply_material_overrides(GemMaterial::ruby(), &sized(10.87), Some(2.0));
    let red = transmittance(&ruby, 650.0, MODEL_UNIT_FACE_UP_PATH);
    let expected = one_unit_swatch_transmittance(&GemMaterial::ruby(), 650.0).powf(factor);
    assert!(
        (red / expected - 1.0).abs() < 1e-3,
        "ruby {red} vs {expected}"
    );
    assert!(red > 0.05, "ruby red T {red}");
    assert!(red > 1.5 * transmittance(&ruby, 530.0, MODEL_UNIT_FACE_UP_PATH));
}

/// The face-up path, in model units, of a stone whose design has the model width `model_width`:
/// `K` model units for the reference-width stone, scaling with the stone's size in model space.
fn face_up_path_units(model_width: f64) -> f64 {
    f64::from(MODEL_UNIT_FACE_UP_PATH) * model_width / REFERENCE_MODEL_WIDTH
}

/// The calibration itself: unset size and 7 mm render, over `K` units of path, exactly the
/// 1-unit swatch transmittance, for every `ModelUnit` built-in (not the per-millimetre
/// Ametrine) and for every toolbar color preset, on a reference-width design.
#[test]
fn unset_and_seven_mm_face_up_path_renders_the_one_unit_swatch() {
    unset_and_seven_mm_face_up_path_renders_the_one_unit_swatch_at(2.0);
}

/// The same calibration on a design normalised twice as large: the stone is twice as large in
/// model space, so its face-up path is `K * 2` model units and the colors are unchanged.
#[test]
fn unset_and_seven_mm_face_up_path_renders_the_one_unit_swatch_at_double_model_width() {
    unset_and_seven_mm_face_up_path_renders_the_one_unit_swatch_at(4.0);
}

fn unset_and_seven_mm_face_up_path_renders_the_one_unit_swatch_at(model_width: f64) {
    use crate::optics::materials::body_color::BODY_COLOR_PRESETS;
    let mut materials: Vec<GemMaterial> = GemMaterial::all_materials()
        .into_iter()
        .filter(|m| m.absorption_unit == AbsorptionUnit::ModelUnit)
        .collect();
    for preset in &BODY_COLOR_PRESETS {
        materials.push(
            GemMaterial::by_name("Cubic Zirconia")
                .expect("built-in")
                .with_body_color(preset.absorption_rgb),
        );
    }
    for material in materials {
        assert_eq!(material.absorption_unit, AbsorptionUnit::ModelUnit);
        for overrides in [OFF, sized(7.0)] {
            let stone = apply_material_overrides(material.clone(), &overrides, Some(model_width));
            let path_units = crate::cast::f64_to_f32(face_up_path_units(model_width));
            for lambda in [420.0_f32, 450.0, 500.0, 530.0, 580.0, 620.0, 650.0, 700.0] {
                let face_up = density(&stone, lambda, path_units);
                let swatch = density(&bare(material.clone()), lambda, 1.0);
                assert!(
                    (face_up - swatch).abs() <= 1e-5 * swatch.max(1.0),
                    "{} at {lambda} nm: face-up density {face_up} vs swatch {swatch}",
                    material.name
                );
            }
        }
    }
}

/// Swatch == render at 5, 7 and 10.87 mm: the color of the 1-unit absorption over the swatch
/// path `width / 7` (what the swatch shows) is the color of the sized material over
/// `K` face-up units (what the render integrates), for every preset, on a reference-width design.
#[test]
fn the_swatch_equals_the_render_material_at_every_size() {
    the_swatch_equals_the_render_material_at_every_size_for(2.0);
}

/// The same on a design normalised twice as large: the render path is `K * 2` model units.
#[test]
fn the_swatch_equals_the_render_material_at_every_size_at_double_model_width() {
    the_swatch_equals_the_render_material_at_every_size_for(4.0);
}

fn the_swatch_equals_the_render_material_at_every_size_for(model_width: f64) {
    use crate::{
        color::body_color::{Illuminant, body_colors},
        optics::materials::body_color::BODY_COLOR_PRESETS,
    };
    for preset in &BODY_COLOR_PRESETS {
        let material = GemMaterial::by_name("Cubic Zirconia")
            .expect("built-in")
            .with_body_color(preset.absorption_rgb);
        for width_mm in [5.0_f32, 7.0, 10.87] {
            let stone =
                apply_material_overrides(material.clone(), &sized(width_mm), Some(model_width));
            let render = body_colors(
                &stone.absorption,
                face_up_path_units(model_width) * f64::from(stone.absorption_path_scale),
                Illuminant::D65,
            )
            .unpolarised;
            let swatch = body_colors(
                &bare(material.clone()).absorption,
                f64::from(width_mm) / 7.0,
                Illuminant::D65,
            )
            .unpolarised;
            for (r, s) in render.lab.iter().zip(swatch.lab) {
                assert!(
                    (r - s).abs() < 1e-3,
                    "{} at {width_mm} mm: render {:?} vs swatch {:?}",
                    preset.label,
                    render.lab,
                    swatch.lab
                );
            }
        }
    }
}

/// Per-mm materials are physically calibrated: the face-up constant never reaches them.
#[test]
fn the_calibration_constant_never_reaches_per_mm_materials() {
    for (width_mm, model_width) in [(0.0_f32, 2.0_f64), (7.0, 2.0), (10.87, 2.0), (10.87, 3.5)] {
        let scale = absorption_path_scale_for(AbsorptionUnit::PerMm, width_mm, Some(model_width))
            .expect("a measurable width");
        let expected = f64::from(effective_stone_width_mm(width_mm)) / model_width;
        assert!((f64::from(scale) - expected).abs() < 1e-5, "{width_mm} mm");
    }
}

/// [`stone_width_for_scale`] undoes [`absorption_path_scale_for`] for both units, so a sized
/// material's stone width is recovered from its scale alone.
#[test]
fn the_stone_width_comes_back_from_the_scale_of_either_unit() {
    for unit in [AbsorptionUnit::ModelUnit, AbsorptionUnit::PerMm] {
        for (width_mm, model_width) in [(7.0_f32, 2.0_f64), (5.2, 2.0), (10.87, 2.2), (18.0, 3.5)] {
            let scale = absorption_path_scale_for(unit, width_mm, Some(model_width))
                .expect("a measurable width");
            let back = stone_width_for_scale(unit, scale, Some(model_width)).expect("a width");
            assert!(
                (back - width_mm).abs() < 1e-4 * width_mm,
                "{unit:?} {width_mm} mm on {model_width}: got {back}"
            );
        }
    }
    // An unset width is the 7 mm it stands for.
    let unset = absorption_path_scale_for(AbsorptionUnit::ModelUnit, 0.0, None).expect("scale");
    let back = stone_width_for_scale(AbsorptionUnit::ModelUnit, unset, None).expect("a width");
    assert!(
        (back - PHYSICS_DEFAULT_STONE_WIDTH_MM).abs() < 1e-4,
        "{back}"
    );
    assert_eq!(
        stone_width_for_scale(AbsorptionUnit::PerMm, 1.5, None),
        None
    );
    assert_eq!(
        stone_width_for_scale(AbsorptionUnit::ModelUnit, 0.0, None),
        None
    );
    assert_eq!(
        stone_width_for_scale(AbsorptionUnit::PerMm, f32::NAN, Some(2.0)),
        None
    );
}

/// Calibration of [`MODEL_UNIT_FACE_UP_PATH`] on the standard round brilliant and the emerald
/// cut (green stone, light tent, table-up), each rescaled by `REFERENCE_MODEL_WIDTH / its model
/// width` to the units of a reference-width stone.
///
/// The constant stands for the single path whose color is the color of the stone, so the path
/// whose Beer-Lambert lightness equals that of the returned light must be within 20 % of it at
/// the median. The mean path of the returned light is longer in every cut, since transmission
/// is convex in the path, and stays of the same order. The failure message prints every
/// measured value so the owner can re-pin the constant.
#[test]
fn model_unit_face_up_path_matches_the_measured_cuts() {
    use crate::{
        color::{
            body_color::{Illuminant, body_colors},
            metrics::evaluate_gem_optical_metrics_with_tone,
        },
        geometry::cuts::StandardGemCuts,
        optics::raytracer::LightingPreset,
        render_setup::measure_model_width,
    };
    use std::{f32::consts::FRAC_PI_2, fmt::Write as _};

    let environment = LightingPreset::LightTent.studio(1.0, 0.85, 0.95);
    let cuts = [
        (
            "round brilliant",
            StandardGemCuts::standard_round_brilliant(),
        ),
        ("emerald cut", StandardGemCuts::emerald_cut()),
    ];
    let green = bare(
        GemMaterial::by_name("Cubic Zirconia")
            .expect("built-in")
            .with_body_color(green_preset()),
    );
    let mut mean_paths = Vec::new();
    let mut equivalent_paths = Vec::new();
    let mut report = String::new();
    for (name, planes) in &cuts {
        // `mean_path_units` is independent of the absorption (the path histogram is collected
        // before any color), so the green stone gives the colorless stone's path too.
        let (_, tone) =
            evaluate_gem_optical_metrics_with_tone(planes, &green, 0.0, FRAC_PI_2, environment);
        let tone = tone.value.expect("the tone is measured");
        // The single path (model units) whose D65 lightness equals the mixture's, by bisection
        // (lightness falls monotonically with the path).
        let (mut low, mut high) = (0.01_f64, 80.0_f64);
        for _ in 0..60 {
            let mid = f64::midpoint(low, high);
            let l_star = body_colors(&green.absorption, mid, Illuminant::D65)
                .unpolarised
                .lab[0];
            if l_star > f64::from(tone.l_star) {
                low = mid;
            } else {
                high = mid;
            }
        }
        // Both paths are in the cut's own model units; the constant is in units of a
        // `REFERENCE_MODEL_WIDTH`-wide stone, so rescale by `REFERENCE_MODEL_WIDTH / width`.
        let rescale = REFERENCE_MODEL_WIDTH
            / measure_model_width(planes).expect("a standard cut has a measurable width");
        let equivalent = f64::midpoint(low, high) * rescale;
        let mean_path = f64::from(tone.mean_path_units) * rescale;
        let _ = write!(
            report,
            "{name}: mean_path_units {mean_path:.3} (rescale {rescale:.4}), \
             mixture-equivalent path {equivalent:.2}; ",
        );
        assert!(mean_path > equivalent, "{report}");
        mean_paths.push(mean_path);
        equivalent_paths.push(equivalent);
    }
    let median = |values: &mut Vec<f64>| {
        values.sort_by(f64::total_cmp);
        let mid = values.len() / 2;
        if values.len().is_multiple_of(2) {
            f64::midpoint(values[mid - 1], values[mid])
        } else {
            values[mid]
        }
    };
    let mean_median = median(&mut mean_paths);
    let equivalent_median = median(&mut equivalent_paths);
    let constant = f64::from(MODEL_UNIT_FACE_UP_PATH);
    // The owner re-pins the constant from this line (`--nocapture`).
    println!(
        "MODEL_UNIT_FACE_UP_PATH {constant}: {report}mean median {mean_median:.3}, \
         equivalent median {equivalent_median:.3}"
    );
    assert!(
        (constant / equivalent_median - 1.0).abs() <= 0.20,
        "MODEL_UNIT_FACE_UP_PATH {constant} is not within 20 % of the median path of the same \
             lightness {equivalent_median:.2} ({report}mean median {mean_median:.2}): re-pin it"
    );
    assert!(
        mean_median < 2.0 * constant,
        "MODEL_UNIT_FACE_UP_PATH {constant} is far from the mean path {mean_median:.2} \
             ({report}equivalent median {equivalent_median:.2})"
    );
}

mod scaling;
