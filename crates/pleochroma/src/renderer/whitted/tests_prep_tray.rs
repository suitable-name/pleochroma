//! The lit backdrop tray through the Ray-Traced preparation: the leaf, the windows of a stone,
//! the ASET table and the frosted mean.

use glam::Vec3;

use super::{
    WhittedEnv, WhittedPrep, frost,
    tests_prep::{aset_table_reference, close, integrated_rgb},
    tint,
};
use crate::{
    geometry::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, LightingPreset,
            environment::{ShadowTray, sample_studio_environment_with_rig_shadow_tray},
        },
        studio_rig::StudioRig,
    },
    renderer::{engine::RayOptions, frame_scene::FrameScene},
};

/// A camera ray that misses the stone and a ray that leaves it both use `leaf`, which sees the
/// lit tray below the horizon.
#[test]
fn the_primary_miss_equals_the_leaf() {
    let preset = LightingPreset::IsoHemisphere;
    let tray = 0.81;
    let source = preset.studio(1.3, 0.85, 0.95).with_backdrop(tray);
    let env = WhittedEnv::new(source);
    // Straight down is far below the horizon band and outside the head-shadow cone.
    close(
        env.leaf(Vec3::NEG_Y, Vec3::Y),
        tint::illuminant_rgb(source) * (tray * 1.3),
        1.0e-5,
    );
    // The whole chain: a 1x1 frame with no stone looks along the camera's forward axis.
    let camera = Camera::new(0.6, std::f32::consts::FRAC_PI_2 - 0.01, 3.0, 42.0)
        .expect("a fixed pose is a valid camera");
    let material = GemMaterial::diamond();
    let scene = FrameScene {
        camera: &camera,
        width: 1,
        height: 1,
        planes: &[],
        facet_finishes: &[],
        material: &material,
        max_bounces: 12,
        environment: source,
    };
    let prep = WhittedPrep::new(
        &scene,
        Fluorescence::none(),
        RayOptions {
            aa_taps: 1,
            fire: false,
        },
    )
    .expect("prep");
    let soa = crate::optics::raytracer::build_plane_soa(&[]);
    let pixel = super::whitted_tap_xyz(
        &scene,
        crate::geometry::tool::PreparedTools::none(),
        &soa,
        &prep,
        0,
        0,
        None,
    );
    let expected = prep.rgb_to_xyz * WhittedEnv::new(source).leaf(camera.forward, -camera.forward);
    close(pixel, expected, expected.abs().max_element() * 1.0e-3);
}

/// Under the grading dome the lit tray replaces the empty ground below the horizon: pixels the
/// stone covers gain light and none loses any. The surround is the tray itself.
#[test]
fn a_window_shows_the_backdrop() {
    let planes = StandardGemCuts::emerald_cut();
    let soa = crate::optics::raytracer::build_plane_soa(&planes);
    let material = GemMaterial::new_custom("clear", 1.57, 0.0, 0.0, [0.0; 3]);
    let camera = Camera::new(0.0, std::f32::consts::FRAC_PI_2 - 0.01, 3.2, 42.0)
        .expect("a fixed pose is a valid camera");
    let tray = 0.9;
    let lit = |backdrop: f32| {
        let environment = LightingPreset::IsoHemisphere
            .studio(1.0, 0.85, 0.95)
            .with_backdrop(backdrop);
        let scene = FrameScene {
            camera: &camera,
            width: 32,
            height: 32,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 64,
            environment,
        };
        let prep = WhittedPrep::new(
            &scene,
            Fluorescence::none(),
            RayOptions {
                aa_taps: 1,
                fire: false,
            },
        )
        .expect("prep");
        (0..32_u32 * 32)
            .map(|pixel| {
                let mut hit = None;
                let xyz = crate::renderer::whitted::whitted_tap_xyz(
                    &scene,
                    crate::geometry::tool::PreparedTools::none(),
                    &soa,
                    &prep,
                    pixel,
                    0,
                    Some(&mut hit),
                );
                (xyz.y, hit.is_some())
            })
            .collect::<Vec<_>>()
    };
    let as_lit = lit(0.0);
    let tray_lit = lit(tray);
    let mut stone = 0_usize;
    let (mut as_lit_sum, mut tray_sum) = (0.0_f32, 0.0_f32);
    let (mut surround_sum, mut as_lit_surround) = (0.0_f32, 0.0_f32);
    let mut surround = 0_usize;
    for (dark, bright) in as_lit.iter().zip(&tray_lit) {
        assert_eq!(dark.1, bright.1, "the tray never moves the silhouette");
        assert!(
            bright.0 >= dark.0.abs().mul_add(-1.0e-5, dark.0),
            "a pixel lost light: {} -> {}",
            dark.0,
            bright.0
        );
        if bright.1 {
            stone += 1;
            as_lit_sum += dark.0;
            tray_sum += bright.0;
        } else {
            surround += 1;
            surround_sum += bright.0;
            as_lit_surround += dark.0;
        }
    }
    assert!(
        stone > 100 && surround > 20,
        "{stone} stone, {surround} surround"
    );
    let (stone_f, surround_f) = (stone as f32, surround as f32);
    assert!(
        tray_sum / stone_f > 1.005 * (as_lit_sum / stone_f),
        "windows must show the tray: {} vs {}",
        tray_sum / stone_f,
        as_lit_sum / stone_f
    );
    // As Lit has no light below the horizon, so the surround must read dark.
    assert!(
        as_lit_surround / surround_f < 0.01 * (surround_sum / surround_f),
        "As Lit has nothing below the horizon: {as_lit_surround} vs {surround_sum}"
    );
    // Looking straight down the surround is the tray; a window must read at least a fifth of it.
    assert!(
        tray_sum / stone_f > 0.2 * (surround_sum / surround_f),
        "windows read as light, not as holes: {} vs {}",
        tray_sum / stone_f,
        surround_sum / surround_f
    );
}

/// Under a tray the Ray-Traced leaf equals the CPU rig's `_tray` lookup for every lit model and
/// Studio rig, in the head-shadow settings the scene can carry, below, inside and above the
/// horizon band.
#[test]
fn the_studio_leaf_with_a_tray_is_g_times_the_illuminant() {
    let rig = StudioRig::new(0.85, 0.95);
    let observer = Vec3::new(0.6, 0.4, 1.0).normalize();
    for preset in LightingPreset::ALL {
        if preset == LightingPreset::Aset || preset.is_uv_lamp() {
            continue;
        }
        for shadow_degrees in [0.0, 18.0, 45.0] {
            for tray in [0.05, 0.81, 3.2] {
                let source = preset
                    .studio(1.3, 0.85, 0.95)
                    .with_head_shadow(shadow_degrees)
                    .with_backdrop(tray);
                let env = WhittedEnv::new(source);
                for k in 0_u16..37 {
                    let y = f32::from(k).mul_add(2.0 / 36.0, -1.0);
                    let phi = f32::from(k) * 2.399_963_1;
                    let r = y.mul_add(-y, 1.0).max(0.0).sqrt();
                    let dir = Vec3::new(r * phi.cos(), y, r * phi.sin());
                    let reference = integrated_rgb(|w| {
                        sample_studio_environment_with_rig_shadow_tray(
                            dir,
                            w,
                            preset,
                            1.3,
                            &rig,
                            observer,
                            ShadowTray {
                                shadow: crate::optics::raytracer::head_shadow_cosines(
                                    shadow_degrees,
                                ),
                                tray,
                                sky_axis: Vec3::Y,
                            },
                        )
                    });
                    close(
                        env.leaf(dir, observer),
                        reference,
                        reference.abs().max_element().max(1.0e-5) * 1.0e-3,
                    );
                }
            }
        }
    }
}

/// The ASET table is built from the tray-aware lookup, so its below-horizon rows read the tray.
#[test]
fn the_aset_table_shows_the_tray_below_the_horizon() {
    let preset = LightingPreset::Aset;
    let tray = 0.81;
    let env = WhittedEnv::new(preset.studio(1.0, 0.85, 0.95).with_backdrop(tray));
    let as_lit = WhittedEnv::new(preset.studio(1.0, 0.85, 0.95));
    let rig = StudioRig::new(0.85, 0.95);
    for y in [-0.9_f32, -0.5, -0.2, 0.0, 0.2, 0.6, 0.98] {
        let dir = Vec3::new(y.mul_add(-y, 1.0).sqrt(), y, 0.0);
        let reference = aset_table_reference(y, |dir, w| {
            sample_studio_environment_with_rig_shadow_tray(
                dir,
                w,
                preset,
                1.0,
                &rig,
                Vec3::ZERO,
                ShadowTray {
                    shadow: crate::optics::raytracer::DEFAULT_HEAD_SHADOW_COSINES,
                    tray,
                    sky_axis: Vec3::Y,
                },
            )
        });
        close(env.leaf(dir, Vec3::Z), reference, 2.0e-3);
    }
    assert!(env.leaf(Vec3::NEG_Y, Vec3::Z).max_element() > 0.1);
    close(as_lit.leaf(Vec3::NEG_Y, Vec3::Z), Vec3::ZERO, 1.0e-6);
}

/// A frosted facet pointing down averages the environment over its cosine lobe, which includes
/// the tray.
#[test]
fn frost_of_a_downward_facet_sees_the_tray() {
    let tray = 0.81;
    let source = LightingPreset::IsoHemisphere
        .studio(1.0, 0.85, 0.95)
        .with_backdrop(tray);
    let env = WhittedEnv::new(source);
    let mean = frost::mean(&env, Vec3::NEG_Y, Vec3::Y);
    close(
        mean,
        tint::illuminant_rgb(source) * tray,
        tint::illuminant_rgb(source).max_element() * tray * 0.03,
    );
    let as_lit = WhittedEnv::new(LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95));
    assert!(frost::mean(&as_lit, Vec3::NEG_Y, Vec3::Y).max_element() < 0.05);
}
