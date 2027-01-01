//! The photons of the stone shadow absorb by the zones of a zoned material.
use super::{
    build::{BuildSettings, build_with_settings},
    photons::band_transmittance,
    zoned::ZonedAbsorptionMap,
    *,
};
use crate::{
    geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
    optics::{
        materials::{GemMaterial, ametrine_zoning},
        raytracer::LightingPreset,
    },
    renderer::whitted::zoned_tint::ZonedTint,
};
use glam::Vec3;
use std::sync::atomic::AtomicBool;

/// The built-in Ametrine on a stone 8 mm per model unit, so its zones absorb visibly.
fn ametrine() -> GemMaterial {
    let mut material = GemMaterial::by_name("Ametrine").expect("built-in ametrine");
    material.absorption_path_scale = 8.0;
    material
}

/// A small deterministic shadow map of `material` under the light tent.
fn small_map(material: &GemMaterial) -> TrayShadowMap {
    let planes = StandardGemCuts::standard_round_brilliant();
    let input = TrayShadowInput {
        geom: StoneGeometry::planes_only(&planes),
        material,
        preset: LightingPreset::LightTent,
        yaw: 0.0,
        pitch: 0.0,
        max_bounces: 8,
    };
    build_with_settings(
        &input,
        TrayShadowQuality::Preview,
        &AtomicBool::new(false),
        &mut |_| {},
        BuildSettings {
            resolution: 17,
            directions: 8,
            photons: 16_384,
            photon_chunk_size: 1_024,
            stream: 0,
            threads: 2,
        },
    )
    .expect("small map")
}

/// The ametrine's amethyst half alone and its citrine half alone, as one-zone materials.
fn single_zone_ametrines() -> (GemMaterial, GemMaterial) {
    let zoning = ametrine_zoning();
    let mut amethyst = zoning.clone();
    amethyst.zones.clear();
    let mut citrine = zoning.clone();
    citrine.base = zoning.zones[0].absorption.clone();
    citrine.zones.clear();
    (
        ametrine().with_zoning(amethyst),
        ametrine().with_zoning(citrine),
    )
}

/// A zoned stone's shadow is not the shadow of its base zone alone, nor of its other zone
/// alone.
#[test]
fn a_zoned_material_shadow_carries_every_zone() {
    let zoned = small_map(&ametrine());
    let (amethyst, citrine) = single_zone_ametrines();
    assert_ne!(zoned.factors, small_map(&amethyst).factors);
    assert_ne!(zoned.factors, small_map(&citrine).factors);
}

/// With no shaped zone the zoned path is the unzoned one, bit for bit (the zoned depth is
/// the same plain `p * length + q * axial` as `band_transmittance`, not a fused multiply-add).
#[test]
fn a_zoning_without_shaped_zones_gives_the_unzoned_shadow() {
    let (zoned, _) = single_zone_ametrines();
    let mut plain = zoned.clone();
    plain.zoning = None;
    assert_eq!(small_map(&zoned).factors, small_map(&plain).factors);
}

/// A segment inside one zone is attenuated by that zone's tensor alone: the base zone's
/// equals the unzoned transmittance bit for bit, the other zone's differs from it. The built-in
/// Ametrine puts amethyst on `x < 0` and citrine on `x >= 0` of an identity zone frame (see
/// `ametrine_zoning`), and the segments here stay on one side each, which the test checks first.
#[test]
fn a_segment_is_attenuated_by_the_zone_it_runs_in() {
    let material = ametrine();
    let environment = LightingPreset::LightTent.studio(1.0, 0.0, 0.0);
    let map = ZonedAbsorptionMap::new(&material, environment).expect("a zoned material");
    let tint = ZonedTint::new(&material, environment).expect("a zoned material");
    let dir = Vec3::X;
    let (base_from, base_to) = (Vec3::new(-0.8, 0.0, 0.0), Vec3::new(-0.2, 0.0, 0.0));
    let (other_from, other_to) = (Vec3::new(0.2, 0.0, 0.0), Vec3::new(0.8, 0.0, 0.0));
    let base_path = tint.segment(base_from, base_to, dir, 0.6);
    let other_path = tint.segment(other_from, other_to, dir, 0.6);
    assert_eq!(
        base_path.length[0], 0.6,
        "the segment lies in the base zone"
    );
    assert_eq!(
        other_path.length[0], 0.0,
        "the segment lies in the other zone"
    );
    let in_base = map.transmittance(base_from, base_to, dir, 0.6);
    let in_other = map.transmittance(other_from, other_to, dir, 0.6);
    let unzoned = band_transmittance(&tint.zones()[0], dir, 0.6);
    assert_eq!(in_base.map(f32::to_bits), unzoned.map(f32::to_bits));
    assert_ne!(in_other.map(f32::to_bits), unzoned.map(f32::to_bits));
    let citrine = band_transmittance(&tint.zones()[1], dir, 0.6);
    assert_eq!(in_other.map(f32::to_bits), citrine.map(f32::to_bits));
}
