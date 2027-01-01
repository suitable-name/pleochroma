//! Tests of the material scaling at model scales, the scoring material and the design Crystal
//! Axis (`render_setup::materials`). The shared fixtures are in `tests.rs`.

use super::*;

/// The standard round brilliant with every plane offset multiplied by `q` (normals unchanged):
/// the same stone normalised `q` times as large, its measured model width `q` times as large.
fn round_brilliant_scaled(q: f32) -> Vec<GpuFacetPlane> {
    crate::geometry::cuts::StandardGemCuts::standard_round_brilliant()
        .into_iter()
        .map(|plane| GpuFacetPlane {
            normal: plane.normal,
            d: plane.d * q,
        })
        .collect()
}

/// A measured width is passed in, and the planes entry measures
/// on every call: no hidden per-thread memo serves a second call or another design.
#[test]
fn a_measured_width_is_passed_in_and_the_planes_entry_measures_on_every_call() {
    use crate::render_setup::stone_width::model_width_measurements_on_this_thread as measured;
    let design_a = round_brilliant_scaled(1.0);
    let design_b = round_brilliant_scaled(2.0);
    let materials = scale_test_materials();

    // 1. The planes entry measures on every call.
    let before = measured();
    let first = material_for_stone_oriented(materials[0].clone(), 7.0, &design_a, None);
    let second = material_for_stone_oriented(materials[0].clone(), 7.0, &design_a, None);
    assert_eq!(measured() - before, 2, "two calls, two measurements");
    assert_eq!(first, second);

    // 2. One measurement, then five scaled materials with no further measurement, each equal
    // to the planes entry.
    let width = measure_model_width(&design_a);
    let before = measured();
    let all = [
        materials[0].clone(),
        materials[1].clone(),
        materials[2].clone(),
        GemMaterial::diamond(),
        GemMaterial::sapphire(),
    ];
    let carried: Vec<GemMaterial> = all
        .iter()
        .map(|material| material_for_measured_stone(material.clone(), 7.0, width, None))
        .collect();
    assert_eq!(measured() - before, 0, "a carried width measures nothing");
    for (material, carried) in all.iter().zip(&carried) {
        let planes = material_for_stone_oriented(material.clone(), 7.0, &design_a, None);
        assert_eq!(
            carried.absorption_path_scale.to_bits(),
            planes.absorption_path_scale.to_bits()
        );
        assert_eq!(*carried, planes);
    }

    // 3. Order independence: A, B, A.
    let scale_of = |planes: &[GpuFacetPlane]| {
        material_for_stone_oriented(materials[0].clone(), 7.0, planes, None)
            .absorption_path_scale
            .to_bits()
    };
    let (a1, b, a2) = (
        scale_of(&design_a),
        scale_of(&design_b),
        scale_of(&design_a),
    );
    assert_eq!(a1, a2);
    let expected_b = material_for_measured_stone(
        materials[0].clone(),
        7.0,
        measure_model_width(&design_b),
        None,
    );
    assert_eq!(b, expected_b.absorption_path_scale.to_bits());
    assert_ne!(a1, b, "the two designs have different widths");

    // 4. No measurable width: the same material from both entries.
    for material in &materials {
        assert_eq!(
            material_for_measured_stone(material.clone(), 7.0, None, None),
            material_for_stone_oriented(material.clone(), 7.0, &[], None)
        );
    }
}

/// One material of every kind that matters: a built-in `ModelUnit`, a toolbar color preset on
/// Cubic Zirconia (`ModelUnit`), and a band color (`PerMm`).
fn scale_test_materials() -> Vec<GemMaterial> {
    let materials = vec![
        GemMaterial::emerald(),
        GemMaterial::by_name("Cubic Zirconia")
            .expect("built-in")
            .with_body_color(green_preset()),
        GemMaterial::sapphire().with_body_color_bands(&[[550.0, 60.0, 0.3]], 1.0),
    ];
    assert_eq!(materials[0].absorption_unit, AbsorptionUnit::ModelUnit);
    assert_eq!(materials[1].absorption_unit, AbsorptionUnit::ModelUnit);
    assert_eq!(materials[2].absorption_unit, AbsorptionUnit::PerMm);
    materials
}

/// The same physical stone normalised at model scales 0.5, 1 and 2 has the same optical depth
/// along the same physical ray: a model-space path of `q * p` units in the `q`-scaled design
/// is the path of `p` units in the original, and must integrate to the same absorption.
#[test]
fn equal_physical_stones_at_model_scales_half_one_two_have_equal_optical_depth() {
    let widths: Vec<(f32, f64)> = [0.5_f32, 1.0, 2.0]
        .into_iter()
        .map(|q| {
            let width = measure_model_width(&round_brilliant_scaled(q)).expect("measurable");
            (q, width)
        })
        .collect();
    let (_, width_one) = widths[1];
    for material in scale_test_materials() {
        for width_mm in [7.0_f32, 10.87] {
            let reference =
                apply_material_overrides(material.clone(), &sized(width_mm), Some(width_one));
            for &(q, width_q) in &widths {
                let scaled =
                    apply_material_overrides(material.clone(), &sized(width_mm), Some(width_q));
                for lambda in [450.0_f32, 530.0, 650.0] {
                    let path = MODEL_UNIT_FACE_UP_PATH;
                    let expected = density(&reference, lambda, path);
                    let actual = density(&scaled, lambda, q * path);
                    assert!(
                        (actual - expected).abs() <= 1e-6 * expected.abs().max(1e-12),
                        "{} at {width_mm} mm, model scale {q}, {lambda} nm: {actual} vs {expected}",
                        material.name
                    );
                }
            }
        }
    }
}

/// Doubling the physical width doubles the optical depth at every model scale, for `ModelUnit`
/// and `PerMm` materials alike.
#[test]
fn doubling_physical_width_doubles_optical_depth_at_every_model_scale() {
    for material in scale_test_materials() {
        for model_width in [1.0_f64, 2.0, 4.0] {
            let seven = apply_material_overrides(material.clone(), &sized(7.0), Some(model_width));
            let fourteen =
                apply_material_overrides(material.clone(), &sized(14.0), Some(model_width));
            for lambda in [450.0_f32, 530.0, 650.0] {
                let one = density(&seven, lambda, MODEL_UNIT_FACE_UP_PATH);
                let two = density(&fourteen, lambda, MODEL_UNIT_FACE_UP_PATH);
                assert!(
                    (-2.0_f64).mul_add(one, two).abs() <= 1e-6 * one.abs().max(1e-12),
                    "{} at model width {model_width}, {lambda} nm: {two} vs 2 x {one}",
                    material.name
                );
            }
        }
    }
}

/// Prints the measured model width of each library test design, so the owner can see how far
/// real designs sit from the reference width 2.0 (and so how far their colored renders move).
/// Run with `--ignored --nocapture`; the designs come from the library
/// (`pleochroma_vault::test_designs`) and a missing one is skipped.
#[test]
#[ignore = "prints the model widths of the library test designs; run with --ignored --nocapture"]
fn print_model_widths_of_bundled_asc_fixtures() {
    use crate::geometry::cuts::StandardGemCuts;
    use pleochroma_formats::asc::parse_asc;
    use pleochroma_vault::test_designs::{self, TestDesign};
    let fixtures = [
        ("trichecker12", TestDesign::RoundTrichecker12),
        ("forfun", TestDesign::ForFun),
        ("texasstar", TestDesign::LargeTexasStar),
        ("shah", TestDesign::ShahReplica),
    ];
    for (name, design) in fixtures {
        let Some(content) = test_designs::asc(design) else {
            continue;
        };
        let schedule = parse_asc(&content).expect("the library design parses");
        let planes = StandardGemCuts::from_asc_schedule(&schedule);
        let width = measure_model_width(&planes);
        let ratio = width.map(|w| REFERENCE_MODEL_WIDTH / w);
        println!("{name}: model width {width:?}, ModelUnit rescale {ratio:?}");
    }
}

/// A stone sized for scoring outside the render loop (`material_for_stone`: tone, tilt,
/// comparisons, the optimizer) is the very material the render uses, for a built-in, a legacy
/// triple and a per-mm material.
#[test]
fn the_scoring_material_equals_the_render_material_for_a_sized_stone() {
    use crate::{geometry::cuts::StandardGemCuts, render_setup::measure_model_width};
    let planes = StandardGemCuts::standard_round_brilliant();
    let width = measure_model_width(&planes);
    let materials = [
        GemMaterial::emerald(),
        GemMaterial::sapphire().with_body_color([0.2, 0.9, 0.3]),
        GemMaterial::sapphire().with_body_color_bands(&[[550.0, 60.0, 0.3]], 1.0),
    ];
    for material in materials {
        for width_mm in [0.0_f32, 7.0, 10.87] {
            assert_eq!(
                material_for_stone(material.clone(), width_mm, &planes),
                apply_material_overrides(material.clone(), &sized(width_mm), width),
                "{} at {width_mm} mm",
                material.name
            );
        }
    }
}

/// Per-mm materials: scale is `W / model_width`, 7 mm while unset, whatever made the bands
/// (L*C*h or library band rows, a physics recipe tensor).
#[test]
fn per_mm_materials_scale_with_width_over_model_width_whatever_made_them() {
    let bands = GemMaterial::sapphire().with_body_color_bands(&[[460.0, 45.0, 0.25]], 3.5);
    let physics = GemMaterial::sapphire().with_chromophore_absorption(bands.absorption.clone());
    for material in [bands, physics] {
        assert_eq!(material.absorption_unit, AbsorptionUnit::PerMm);
        for model_width in [1.0_f64, 2.0, 3.7] {
            let unset = apply_material_overrides(material.clone(), &OFF, Some(model_width));
            assert!((f64::from(unset.absorption_path_scale) - 7.0 / model_width).abs() < 1e-5);
            let big = apply_material_overrides(material.clone(), &sized(10.87), Some(model_width));
            let expected = f64::from(10.87_f32) / model_width;
            assert!((f64::from(big.absorption_path_scale) - expected).abs() < 1e-5);
        }
    }
}

/// The zoned built-in is `PerMm`: the scale is `W / model_width` (7 mm while unset), and the
/// size step leaves the zones exactly as they were.
#[test]
fn the_zoned_built_in_scales_with_the_width_over_the_model_width() {
    let ametrine = GemMaterial::ametrine();
    assert!(needs_model_width(&ametrine));
    let unset = apply_material_overrides(ametrine.clone(), &OFF, Some(2.0));
    assert!(
        (unset.absorption_path_scale - 3.5).abs() < 1e-6,
        "7 mm / 2.0"
    );
    let ten = apply_material_overrides(ametrine, &sized(10.0), Some(2.0));
    assert!(
        (ten.absorption_path_scale - 5.0).abs() < 1e-6,
        "10 mm / 2.0"
    );
    let zoning = crate::optics::materials::ametrine_zoning();
    assert_eq!(unset.zoning.as_ref(), Some(&zoning));
    assert_eq!(ten.zoning.as_ref(), Some(&zoning));
}

/// A custom material's families (resolved in its stored orientation) follow a design's own Crystal
/// Axis; a design that sets none leaves them as they are.
#[test]
fn custom_families_follow_the_design_crystal_axis() {
    use crate::optics::inclusions::{CrystalDir, CrystalFrame, Family, FamilyKind};
    let family = Family {
        kind: FamilyKind::Needle,
        dir: CrystalDir::AlongC,
        sigma: 0.2,
        p: 2,
        lobe: 0.05,
        rho: 0.0,
    };
    let mut material = GemMaterial::sapphire();
    material.c_axis = Vec3::Y;
    let material = material.with_inclusions(CrystalFrame::new(Vec3::Y, None).resolve(&[family]));

    let untouched = apply_material_overrides(material.clone(), &OFF, None);
    assert_eq!(untouched.inclusions, material.inclusions);

    let overrides = MaterialOverrides {
        c_axis_override: Some(Vec3::X),
        ..OFF
    };
    let turned = apply_material_overrides(material, &overrides, None);
    let needle = turned.oriented_inclusions().expect("silk").families()[0].dir;
    assert!((needle - Vec3::X).length() < 1e-5, "{needle:?}");
}

/// A custom labradorite's lamella normal turns with the design's Crystal Axis, as a family
/// direction does.
#[test]
fn a_custom_lamella_normal_follows_the_design_crystal_axis() {
    use crate::optics::inclusions::bragg::{LABRADORITE_NORMAL, StructureKind, StructureSpec};
    let spec = StructureSpec::default_for("Labradorite").expect("labradorite default");
    let mut material = GemMaterial::sapphire();
    material.c_axis = Vec3::Y;
    let material = material.with_structure_spec_as(StructureKind::Labradorite, &spec);
    let before = material
        .oriented_inclusions()
        .expect("set")
        .structure()
        .expect("structure");
    let stored = CrystalFrame::new(Vec3::Y, None).direction(LABRADORITE_NORMAL);
    assert!((before.normal - stored).length() < 1e-5, "stored frame");

    let overrides = MaterialOverrides {
        c_axis_override: Some(Vec3::X),
        ..OFF
    };
    let turned = apply_material_overrides(material, &overrides, None);
    let normal = turned
        .oriented_inclusions()
        .and_then(|set| set.structure())
        .expect("structure")
        .normal;
    let expected = CrystalFrame::new(Vec3::X, None).direction(LABRADORITE_NORMAL);
    assert!(
        (normal - expected).length() < 1e-5,
        "{normal:?} vs {expected:?}"
    );
}

/// The built-in Ametrine's sector boundary follows the design's Crystal Axis: with the axis in
/// the girdle plane the boundary still runs straight down through the table, along the axis line.
#[test]
fn the_ametrine_boundary_follows_the_design_crystal_axis() {
    use glam::DVec3;
    let ametrine = GemMaterial::ametrine();
    let stored = ametrine.zoning.as_ref().expect("zoned").frame;
    assert_eq!(stored, ZoneFrame::IDENTITY, "through the table by default");
    assert_eq!(
        apply_material_overrides(ametrine.clone(), &OFF, None)
            .zoning
            .expect("zoned")
            .frame,
        ZoneFrame::IDENTITY
    );
    for axis in [Vec3::X, Vec3::Z, Vec3::new(0.6, 0.0, 0.8)] {
        let overrides = MaterialOverrides {
            c_axis_override: Some(axis),
            ..OFF
        };
        let frame = apply_material_overrides(ametrine.clone(), &overrides, None)
            .zoning
            .expect("zoned")
            .frame;
        let axis = axis.as_dvec3().normalize();
        assert!(
            frame.direction(DVec3::Y).dot(axis).abs() > 1.0 - 1e-9,
            "{axis:?}"
        );
        let normal = frame.direction(DVec3::X);
        assert!(
            normal.y.abs() < 1e-12,
            "boundary through the table: {normal:?}"
        );
        assert!(normal.dot(axis).abs() < 1e-9, "boundary contains the axis");
    }
}
