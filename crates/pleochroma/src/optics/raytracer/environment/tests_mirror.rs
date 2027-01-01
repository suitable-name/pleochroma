//! The glossy tray on an [`EnvironmentSource`]: its scope, the builders, and the directional
//! lookups it must not change.

use super::{
    EnvironmentSource, LightingPreset, TrayMirror, TrayShadowKey, TrayShadowMap,
    tests_shadow::{assert_same_as_reference, sphere_dirs},
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{DEFAULT_HEAD_SHADOW_DEG, Ray, TraceRay, hash_u32, trace_spectral_ray},
    },
    renderer::env_map::EnvironmentMap,
};
use glam::Vec3;

fn mirror() -> Option<TrayMirror> {
    TrayMirror::new(-0.5, 0.04)
}

/// The two lightings that stay with the viewer and the two one-line lamps carry no tray.
const fn without_tray_options(preset: LightingPreset) -> bool {
    matches!(
        preset,
        LightingPreset::IsoHemisphere
            | LightingPreset::Aset
            | LightingPreset::UvLamp365
            | LightingPreset::UvLamp395
    )
}

#[test]
fn the_mirror_is_carried_only_by_a_studio_rig_with_a_backdrop() {
    assert!(mirror().is_some());
    for preset in LightingPreset::ALL {
        let plain = preset.studio(1.0, 0.3, 0.9);
        assert!(plain.tray_mirror().is_none(), "{preset:?}: default is off");
        // As Lit (no backdrop): attached but not read.
        let as_lit = plain.with_backdrop(0.0).with_tray_mirror(mirror());
        assert!(as_lit.tray_mirror().is_none(), "{preset:?}: backdrop 0");
        let lit = plain.with_backdrop(0.23).with_tray_mirror(mirror());
        let carried = if without_tray_options(preset) {
            None
        } else {
            mirror()
        };
        assert_eq!(lit.tray_mirror(), carried, "{preset:?}: backdrop > 0");
        // Detaching returns to off.
        assert!(lit.with_tray_mirror(None).tray_mirror().is_none());
    }
}

/// A shadow map and a mirror attached by hand to a light that stays with the viewer have
/// no effect on the CPU lookups or on a traced path: before the backdrop, after it, or written
/// into the description itself. The paper stays as it is. Fails if any reader takes the map or
/// the mirror past the scope; the light tent, which takes both, is the control.
#[test]
fn an_attached_map_and_mirror_have_no_effect_under_a_viewer_lighting() {
    let map = TrayShadowMap::from_parts(
        -0.9,
        [0.0; 2],
        3.0,
        1,
        vec![0.05; 20],
        vec![[0.05; 3]],
        TrayShadowKey(1),
    );
    let planes = StandardGemCuts::emerald_cut();
    let material = GemMaterial::diamond();
    // Rays that miss the stone and rays that cross it, all heading for the tray.
    let traced = |environment: EnvironmentSource<'_>| -> Vec<[u32; 3]> {
        (0..32_u32)
            .map(|i| {
                let x = ((i % 8) as f32).mul_add(0.4, -1.4);
                let z = ((i / 8) as f32).mul_add(0.2, -0.3);
                trace_spectral_ray(
                    TraceRay {
                        initial_ray: Ray {
                            origin: Vec3::new(x, 2.5, z),
                            dir: Vec3::new(0.05, -1.0, 0.03).normalize(),
                        },
                        max_bounces: 16,
                        environment,
                        rng_seed: hash_u32(i),
                        hero_rand: 0.5,
                    },
                    &planes,
                    &material,
                    None,
                )
                .to_array()
                .map(f32::to_bits)
            })
            .collect()
    };
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        let bare = preset.studio(1.0, 0.84, 1.2);
        let plain = bare.with_backdrop(0.9);
        let before = bare
            .with_tray_shadow(Some(&map))
            .with_tray_mirror(mirror())
            .with_backdrop(0.9);
        let after = plain
            .with_tray_shadow(Some(&map))
            .with_tray_mirror(mirror());
        let literal = EnvironmentSource::Studio {
            preset,
            exposure: 1.0,
            light_yaw: 0.84,
            light_pitch: 1.2,
            backdrop: 0.9,
            surface_glare: 1.0,
            head_shadow_deg: DEFAULT_HEAD_SHADOW_DEG,
            sky_axis: Vec3::Y,
            tray_shadow: Some(&map),
            tray_mirror: mirror(),
        };
        let want = traced(plain);
        for environment in [before, after, literal] {
            assert!(environment.tray_shadow().is_none(), "{preset:?}");
            assert!(environment.tray_mirror().is_none(), "{preset:?}");
            for dir in sphere_dirs() {
                for origin in [Vec3::ZERO, Vec3::Y, Vec3::new(0.5, -0.2, 0.3)] {
                    assert_same_as_reference(environment, plain, dir, origin);
                }
            }
            assert_eq!(traced(environment), want, "{preset:?}");
        }
        assert_ne!(want, traced(bare), "{preset:?}: the paper is lit");
    }
    let tent = LightingPreset::LightTent
        .studio(1.0, 0.84, 1.2)
        .with_backdrop(0.9);
    assert_ne!(
        traced(tent.with_tray_shadow(Some(&map))),
        traced(tent),
        "the control: the light tent reads the map"
    );
    assert_ne!(
        traced(tent.with_tray_mirror(mirror())),
        traced(tent),
        "the control: the light tent reads the mirror"
    );
}

#[test]
fn an_hdr_map_never_carries_a_mirror() {
    let map = EnvironmentMap::from_rgb(4, 2, vec![[0.5, 0.4, 0.3]; 8])
        .expect("self-consistent by construction");
    let env = EnvironmentSource::hdr_at(&map, 1.5).with_tray_mirror(mirror());
    assert!(env.tray_mirror().is_none());
    assert_eq!(env.exposure().to_bits(), 1.5_f32.to_bits());
    assert!(env.hdr_map().is_some());
}

#[test]
fn every_builder_keeps_the_mirror() {
    let env = LightingPreset::LightTent
        .studio(1.0, 0.3, 0.9)
        .with_backdrop(0.23)
        .with_tray_mirror(mirror());
    assert_eq!(env.with_backdrop(0.7).tray_mirror(), mirror());
    assert_eq!(env.with_head_shadow(12.0).tray_mirror(), mirror());
    assert_eq!(env.with_surface_glare(0.5).tray_mirror(), mirror());
    assert_eq!(env.with_tray_shadow(None).tray_mirror(), mirror());
    // And the other way round: a mirror attached last leaves the other fields alone.
    let before = LightingPreset::LightTent
        .studio(2.0, 0.3, 0.9)
        .with_backdrop(0.4)
        .with_head_shadow(12.0)
        .with_surface_glare(0.5);
    let after = before.with_tray_mirror(mirror());
    assert_eq!(after.exposure().to_bits(), before.exposure().to_bits());
    assert_eq!(
        after.head_shadow_deg().to_bits(),
        before.head_shadow_deg().to_bits()
    );
    assert_eq!(
        after.surface_glare().to_bits(),
        before.surface_glare().to_bits()
    );
    assert_eq!(after.lighting_preset(), before.lighting_preset());
}

#[test]
fn without_a_mirror_the_lookups_are_unchanged() {
    for preset in LightingPreset::ALL {
        let plain = preset.studio(1.2, 0.84, 1.2).with_backdrop(0.7);
        // `None` and `Some` alike: the directional lookups never read the mirror.
        for env in [
            plain.with_tray_mirror(None),
            plain.with_tray_mirror(mirror()),
        ] {
            for dir in sphere_dirs() {
                for origin in [Vec3::ZERO, Vec3::Y, Vec3::new(4.0, -0.2, 2.0)] {
                    assert_same_as_reference(env, plain, dir, origin);
                }
            }
        }
    }
}
