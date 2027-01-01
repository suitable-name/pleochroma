//! Exact principal-mode capacity checks across material, base and nested zone tensors.

use super::{
    super::GpuGemMaterial,
    GemMaterial, GpuZoneDecline,
    tests::{half_space, rows, zoning_with},
};
use crate::optics::absorption::AbsorptionBand;
use glam::DVec3;

#[test]
fn each_principal_band_set_has_the_same_limit_in_preflight_and_direct_encoding() {
    use crate::{
        geometry::cuts::StandardGemCuts,
        optics::raytracer::{Camera, LightingPreset, surface::SurfaceScene},
        renderer::{
            frame_scene::FrameScene,
            gpu_backend::{GpuSceneDecline, admission},
        },
    };

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let host = GemMaterial::by_name("Peridot").expect("biaxial host");
    let bands = |count| {
        rows(count)
            .into_iter()
            .map(|[center, fwhm, peak]| AbsorptionBand::new(center, fwhm, peak))
            .collect()
    };

    for target in 0..3 {
        for mode in 0..3 {
            let mut material = host.clone();
            if target != 0 {
                material = material.with_zoning(zoning_with(vec![half_space(DVec3::X, 0.0, 0.4)]));
            }
            for count in [7, 8, 9] {
                let tensor = match target {
                    0 => &mut material.absorption,
                    1 => &mut material.zoning.as_mut().expect("zoning").base.tensor,
                    _ => {
                        &mut material.zoning.as_mut().expect("zoning").zones[0]
                            .absorption
                            .tensor
                    }
                };
                tensor.is_pleochroic = true;
                match mode {
                    0 => tensor.o_ray = bands(count),
                    1 => tensor.e_ray = bands(count),
                    _ => tensor.beta_ray = Some(bands(count)),
                }
                let scene = FrameScene {
                    camera: &camera,
                    width: 1,
                    height: 1,
                    planes: &planes,
                    facet_finishes: &[],
                    material: &material,
                    max_bounces: 1,
                    environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
                };
                let route = admission::admit(&scene, &[], SurfaceScene::IDEAL, None);
                let encoded = GpuGemMaterial::try_encode(&material);
                if count == 9 {
                    let reason = GpuZoneDecline::TooManyBands;
                    assert!(matches!(route, Err(GpuSceneDecline::Zone(got)) if got == reason));
                    assert!(matches!(encoded, Err(got) if got == reason));
                    continue;
                }
                assert!(
                    route.is_ok(),
                    "target {target}, mode {mode}, count {count}: {:?}",
                    route.err()
                );
                let gpu = encoded.expect("seven and eight bands fit");
                let counts = if target == 2 {
                    let zone = &gpu.zones.absorption[0];
                    [
                        zone.o_ray_band_count,
                        zone.e_ray_band_count,
                        zone.beta_ray_band_count,
                    ]
                } else {
                    [
                        gpu.o_ray_band_count,
                        gpu.e_ray_band_count,
                        gpu.beta_ray_band_count,
                    ]
                };
                assert_eq!(
                    counts[mode],
                    u32::try_from(count).expect("a band count fits u32"),
                    "target {target}, mode {mode}"
                );
            }
        }
    }
}
