//! Tests of the zone-resolved tint shared by the Ray-Traced engine and the stone shadow.

use glam::Vec3;

use super::{ZonePath, ZonedTint};
use crate::optics::{materials::GemMaterial, raytracer::LightingPreset};

fn ametrine() -> GemMaterial {
    let mut material = GemMaterial::by_name("Ametrine").expect("built-in ametrine");
    material.absorption_path_scale = 8.0;
    material
}

/// A segment is split over the zones by the tracer's own kernel, base zone first, and the
/// axis-weighted share follows each zone's length.
#[test]
fn a_segment_splits_over_the_zones_it_crosses() {
    let environment = LightingPreset::LightTent.studio(1.0, 0.0, 0.0);
    let tint = ZonedTint::new(&ametrine(), environment).expect("zoned");
    // x runs from -0.25 (amethyst) across the boundary x = 0 to about 0.18 (citrine), along a
    // direction at 60 degrees to the optic axis +Y.
    let dir = Vec3::new(0.866_025_4, 0.5, 0.0);
    let from = Vec3::new(-0.25, 0.0, 0.0);
    let to = from + dir * 0.5;
    let path = tint.segment(from, to, dir, 0.5);
    assert!(path.length[0] > 0.0 && path.length[1] > 0.0, "{path:?}");
    assert!((path.length[0] + path.length[1] - 0.5).abs() < 1.0e-6);
    for zone in 0..2 {
        let share = 0.25 * path.length[zone];
        assert!((path.axial[zone] - share).abs() < 1.0e-6);
    }
    assert!(path.length[2..].iter().all(|&length| length == 0.0));
}

/// Continuing a path adds length and axial share zone by zone.
#[test]
fn a_zone_path_accumulates_per_zone() {
    let mut path = ZonePath::EMPTY;
    let mut step = ZonePath::EMPTY;
    step.length[1] = 0.25;
    step.axial[1] = 0.125;
    path.add(&step);
    path.add(&step);
    assert_eq!(path.length[1], 0.5);
    assert_eq!(path.axial[1], 0.25);
    assert_eq!(path.length[0], 0.0);
}

/// `renders_zones` says exactly what `ZonedTint::new` gives, for every way a
/// zoned material can lose its zones, so the web and Android admission cannot disagree with the
/// engine.
#[test]
fn renders_zones_agrees_with_the_tint() {
    let environment = LightingPreset::LightTent.studio(1.0, 0.0, 0.0);
    let zoned = ametrine();
    let mut cases = vec![("Ametrine", zoned.clone())];
    let mut plain = zoned.clone();
    plain.zoning = None;
    cases.push(("no zoning", plain));
    let mut per_model_unit = zoned.clone();
    per_model_unit.absorption_unit = crate::optics::materials::AbsorptionUnit::ModelUnit;
    cases.push(("model unit", per_model_unit));
    let mut no_scale = zoned.clone();
    no_scale.absorption_path_scale = 0.0;
    cases.push(("scale 0", no_scale));
    let mut nan_scale = zoned.clone();
    nan_scale.absorption_path_scale = f32::NAN;
    cases.push(("scale NaN", nan_scale));
    let mut invalid = zoned;
    invalid.zoning.as_mut().expect("zoned").boundary_softness_mm = -1.0;
    cases.push(("invalid zoning", invalid));
    for (name, material) in &cases {
        assert_eq!(
            super::renders_zones(material),
            ZonedTint::new(material, environment).is_some(),
            "{name}"
        );
    }
    assert!(super::renders_zones(&cases[0].1));
    assert!(!super::renders_zones(&cases[5].1));
}

/// A material with no zones the tracer uses has no zoned tint, so it keeps the unzoned one.
#[test]
fn a_material_without_usable_zones_has_no_zoned_tint() {
    let environment = LightingPreset::LightTent.studio(1.0, 0.0, 0.0);
    let zoned = ametrine();
    let mut plain = zoned.clone();
    plain.zoning = None;
    assert!(ZonedTint::new(&plain, environment).is_none());
    let mut per_model_unit = zoned.clone();
    per_model_unit.absorption_unit = crate::optics::materials::AbsorptionUnit::ModelUnit;
    assert!(ZonedTint::new(&per_model_unit, environment).is_none());
    let mut no_scale = zoned.clone();
    no_scale.absorption_path_scale = 0.0;
    assert!(ZonedTint::new(&no_scale, environment).is_none());
    let mut invalid = zoned;
    invalid.zoning.as_mut().expect("zoned").boundary_softness_mm = -1.0;
    assert!(ZonedTint::new(&invalid, environment).is_none());
}
