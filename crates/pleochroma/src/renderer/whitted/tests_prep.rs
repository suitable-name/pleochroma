use glam::{DVec3, Vec3};

use super::{WhittedDecline, WhittedEnv, WhittedPrep, frost, tint, tint::BinnedAbsorption};
use crate::{
    color::{
        ColorSpace,
        body_color::{Illuminant, body_colors},
        cie1931::cie_1931_cmf,
    },
    geometry::StandardGemCuts,
    optics::{
        absorption::AbsorptionBand,
        fluorescence::{EmissionBand, Fluorescence, FluorescentEmitter},
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, LightingPreset, apply_von_kries_white_balance,
            environment::{
                sample_studio_environment_with_rig_shadow,
                sample_studio_environment_with_rig_shadow_tray,
            },
        },
        studio_rig::StudioRig,
    },
    render_setup::MODEL_UNIT_FACE_UP_PATH,
    renderer::{engine::RayOptions, env_map::EnvironmentMap, frame_scene::FrameScene},
};

fn close(actual: Vec3, expected: Vec3, tolerance: f32) {
    let error = (actual - expected).abs();
    assert!(
        error.max_element() <= tolerance,
        "{actual:?} != {expected:?}: {error:?}"
    );
}

fn integrated_rgb(spectrum: impl Fn(f32) -> f32) -> Vec3 {
    let mut sum = Vec3::ZERO;
    for wavelength in (380_u16..=780).step_by(5) {
        let wavelength = f32::from(wavelength);
        sum += Vec3::from_array(cie_1931_cmf(wavelength)) * (spectrum(wavelength) * 5.0);
    }
    ColorSpace::Srgb.xyz_to_linear(sum / crate::color::cie1931::CIE_1931_Y_INTEGRAL_5NM)
}

/// The binned transmission of one mode alone (isotropic), for comparing against spectra.
fn single_mode(
    bands: &[AbsorptionBand],
    path_scale: f32,
    environment: EnvironmentSource<'_>,
) -> BinnedAbsorption {
    BinnedAbsorption::new(&[bands], None, path_scale, environment)
}

/// The reference: the 5 nm spectral integral of the illuminant through `length` model units,
/// over the illuminant's white, unclamped (a saturated stone is negative in a channel).
fn spectral_transmission(
    bands: &[AbsorptionBand],
    path_scale: f32,
    preset: LightingPreset,
    length: f32,
) -> Vec3 {
    let white = integrated_rgb(|w| preset.spectral_power(w));
    let transmitted = integrated_rgb(|w| {
        let coefficient: f32 = bands.iter().map(|band| band.evaluate(w)).sum();
        preset.spectral_power(w) * (-coefficient.max(0.0) * path_scale * length).exp()
    });
    transmitted / white
}

/// The bins must follow the spectrum at every path length, not only the face-up path they are
/// fitted at. 0.02 bounds the 10 nm binning error over these materials (0.010 at most, reached
/// by ruby at a quarter path).
#[test]
fn the_binned_tint_follows_the_spectrum_at_every_path_length() {
    let mut negative_channels = 0;
    for name in ["Ruby", "Sapphire", "Emerald", "Tanzanite", "Peridot"] {
        let material = GemMaterial::by_name(name).expect("built-in material");
        let scale = material.absorption_path_scale;
        for preset in [LightingPreset::IsoHemisphere, LightingPreset::Incandescent] {
            let environment = preset.studio(1.0, 0.85, 0.95);
            let modes = [
                Some(material.absorption.o_ray.as_slice()),
                Some(material.absorption.e_ray.as_slice()),
                material.absorption.beta_ray.as_deref(),
            ];
            for bands in modes.into_iter().flatten() {
                let binned = single_mode(bands, scale, environment);
                for paths in [0.25_f32, 0.5, 1.0, 2.0, 4.0, 8.0] {
                    let length = paths * MODEL_UNIT_FACE_UP_PATH;
                    let expected = spectral_transmission(bands, scale, preset, length);
                    negative_channels += usize::from(expected.min_element() < -0.01);
                    close(binned.transmission(length, 0.0), expected, 0.02);
                }
            }
        }
    }
    // The unclamped path is exercised: emerald's green lies outside the sRGB gamut.
    assert!(negative_channels > 0);
}

/// Independent reference: the physical body color of each eigenmode from
/// `body_colors` (1 nm grid, f64, its own illuminant and path handling) in linear
/// sRGB under D65, which `IsoHemisphere` uses as its illuminant.
#[test]
fn the_tint_matches_the_independent_body_color_reference() {
    let preset = LightingPreset::IsoHemisphere;
    let environment = preset.studio(1.0, 0.85, 0.95);
    for name in ["Ruby", "Sapphire", "Emerald", "Tanzanite", "Peridot"] {
        let material = GemMaterial::by_name(name).expect("built-in material");
        let path_mm = f64::from(material.absorption_path_scale * MODEL_UNIT_FACE_UP_PATH);
        let colors = body_colors(&material.absorption, path_mm, Illuminant::D65);
        let reference = |xyz: [f64; 3]| {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "f64 reference to f32 render"
            )]
            let xyz = Vec3::new(xyz[0] as f32, xyz[1] as f32, xyz[2] as f32);
            ColorSpace::Srgb.xyz_to_linear(xyz)
        };
        let tinted = |bands: &[AbsorptionBand]| {
            single_mode(bands, material.absorption_path_scale, environment)
                .transmission(MODEL_UNIT_FACE_UP_PATH, 0.0)
        };
        close(
            tinted(&material.absorption.o_ray),
            reference(colors.o_ray.xyz),
            6.0e-3,
        );
        close(
            tinted(&material.absorption.e_ray),
            reference(colors.e_ray.xyz),
            6.0e-3,
        );
        if let (Some(beta), Some(color)) = (&material.absorption.beta_ray, colors.beta_ray) {
            close(tinted(beta), reference(color.xyz), 6.0e-3);
        }
    }
}

#[test]
fn the_uniaxial_tint_follows_the_axis() {
    let material = GemMaterial::by_name("Emerald").expect("built-in material");
    let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    let bands = &material.absorption;
    let scale = material.absorption_path_scale;
    let uniaxial = BinnedAbsorption::new(
        &[&bands.o_ray, &bands.e_ray],
        Some(Vec3::Y),
        scale,
        environment,
    );
    let o = single_mode(&bands.o_ray, scale, environment);
    let e = single_mode(&bands.e_ray, scale, environment);
    assert!((uniaxial.axial(Vec3::Y, 2.0) - 2.0).abs() < 1.0e-7);
    assert!((uniaxial.axial(Vec3::NEG_Y, 2.0) - 2.0).abs() < 1.0e-7);
    assert!(uniaxial.axial(Vec3::X, 2.0).abs() < 1.0e-7);
    let length = MODEL_UNIT_FACE_UP_PATH;
    // Along the axis both waves are ordinary; across it the two split the light evenly.
    close(
        uniaxial.transmission(length, length),
        o.transmission(length, 0.0),
        1.0e-5,
    );
    close(
        uniaxial.transmission(length, 0.0),
        (o.transmission(length, 0.0) + e.transmission(length, 0.0)) * 0.5,
        1.0e-5,
    );
}

#[test]
fn a_colorless_material_has_no_tint() {
    let material = GemMaterial::diamond();
    let absorption = single_mode(
        &material.absorption.o_ray,
        1.0,
        LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95),
    );
    assert_eq!(absorption, BinnedAbsorption::NONE);
    assert_eq!(absorption.transmission(50.0, 10.0), Vec3::ONE);
}

/// The bin weights split the illuminant's white exactly: no path, no tint.
#[test]
fn an_empty_path_transmits_white() {
    let material = GemMaterial::by_name("Emerald").expect("built-in material");
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Incandescent] {
        let absorption = single_mode(
            &material.absorption.o_ray,
            material.absorption_path_scale,
            preset.studio(1.0, 0.85, 0.95),
        );
        close(absorption.transmission(0.0, 0.0), Vec3::ONE, 1.0e-5);
    }
}

#[test]
fn the_studio_leaf_is_g_times_the_illuminant() {
    let rig = StudioRig::new(0.85, 0.95);
    let observer = Vec3::new(0.6, 0.4, 1.0).normalize();
    for preset in LightingPreset::ALL {
        if preset == LightingPreset::Aset || preset.is_uv_lamp() {
            continue;
        }
        for shadow_degrees in [0.0, 18.0, 45.0] {
            let source = preset
                .studio(1.3, 0.85, 0.95)
                .with_head_shadow(shadow_degrees);
            let env = WhittedEnv::new(source);
            for k in 0_u16..37 {
                let y = f32::from(k).mul_add(2.0 / 36.0, -1.0);
                let phi = f32::from(k) * 2.399_963_1;
                let r = y.mul_add(-y, 1.0).max(0.0).sqrt();
                let dir = Vec3::new(r * phi.cos(), y, r * phi.sin());
                let reference = integrated_rgb(|w| {
                    sample_studio_environment_with_rig_shadow(
                        dir,
                        w,
                        preset,
                        1.3,
                        &rig,
                        observer,
                        crate::optics::raytracer::head_shadow_cosines(shadow_degrees),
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

/// The reference for the 1024-row ASET table: the spectral integral at the two rows bracketing
/// `y`, linearly interpolated as `WhittedEnv::leaf` does. The zone edges are smoothsteps 0.04
/// wide in `y`, so interpolation alone differs from the integral at an arbitrary `y` inside an
/// edge by up to 9e-3 on a blue channel of 5.0. At a row itself the reference is the integral at
/// that `y`.
fn aset_table_reference(y: f32, spectrum: impl Fn(Vec3, f32) -> f32) -> Vec3 {
    let at_row = |row: f32| {
        let row_y = (row / 1023.0).mul_add(2.0, -1.0);
        let dir = Vec3::new(row_y.mul_add(-row_y, 1.0).max(0.0).sqrt(), row_y, 0.0);
        integrated_rgb(|w| spectrum(dir, w))
    };
    let position = (y.clamp(-1.0, 1.0) + 1.0) * 511.5;
    let lower = position.floor();
    at_row(lower).lerp(at_row((lower + 1.0).min(1023.0)), position - lower)
}

#[test]
fn the_aset_table_matches_the_spectral_integral() {
    let preset = LightingPreset::Aset;
    let env = WhittedEnv::new(preset.studio(1.0, 0.85, 0.95));
    let rig = StudioRig::new(0.85, 0.95);
    let rows = [1000_u16, 1020].map(|row| (f32::from(row) / 1023.0).mul_add(2.0, -1.0));
    for y in [-0.9_f32, -0.2, 0.0, 0.2, 0.4, 0.6, 0.8, 0.98]
        .into_iter()
        .chain(rows)
    {
        let dir = Vec3::new(y.mul_add(-y, 1.0).sqrt(), y, 0.0);
        let reference = aset_table_reference(y, |dir, w| {
            crate::optics::raytracer::sample_studio_environment_with_rig(
                dir,
                w,
                preset,
                1.0,
                &rig,
                Vec3::ZERO,
            )
        });
        close(env.leaf(dir, Vec3::Z), reference, 2.0e-3);
    }
}

#[test]
fn the_hdr_leaf_is_the_map_radiance_and_can_outlive_the_source() {
    let expected = Vec3::new(0.3, 0.7, 1.2);
    let owned = {
        let map = EnvironmentMap::uniform(4, 2, expected.to_array());
        let env = WhittedEnv::new(EnvironmentSource::hdr(&map));
        close(env.leaf(Vec3::Z, Vec3::Y), expected, 1.0e-6);
        env.into_owned()
    };
    close(owned.leaf(Vec3::NEG_X, Vec3::Y), expected, 1.0e-6);
}

/// The scene exposure scales the HDR leaf (exactly, for a power of two), before and after the
/// environment is detached from its scene; exposure 1 is the plain map.
#[test]
fn the_hdr_leaf_is_lit_at_the_scene_exposure() {
    let map = EnvironmentMap::uniform(4, 2, [0.3, 0.7, 1.2]);
    let plain = WhittedEnv::new(EnvironmentSource::hdr(&map));
    let doubled = WhittedEnv::new(EnvironmentSource::hdr_at(&map, 2.0));
    for dir in [Vec3::Z, Vec3::NEG_X, Vec3::new(0.3, -0.8, 0.52).normalize()] {
        let base = plain.leaf(dir, Vec3::Y);
        assert_eq!(base.to_array(), map.radiance_rgb(dir));
        assert_eq!(
            doubled.leaf(dir, Vec3::Y).to_array(),
            (base * 2.0).to_array()
        );
    }
    let owned = WhittedEnv::new(EnvironmentSource::hdr_at(&map, 0.5)).into_owned();
    close(
        owned.leaf(Vec3::Z, Vec3::Y),
        Vec3::new(0.15, 0.35, 0.6),
        1.0e-6,
    );
}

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
    let camera = Camera::new(0.6, std::f32::consts::FRAC_PI_2 - 0.01, 3.0, 42.0);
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
    let pixel = super::whitted_tap_xyz(&scene, &[], &soa, &prep, 0, 0, None);
    let expected = prep.rgb_to_xyz * WhittedEnv::new(source).leaf(camera.forward, -camera.forward);
    close(pixel, expected, expected.abs().max_element() * 1.0e-3);
}

/// Under the grading dome the lit tray replaces the empty ground below the girdle: pixels the
/// stone covers gain light and none loses any. The surround is the tray itself.
#[test]
fn a_window_shows_the_backdrop() {
    let planes = StandardGemCuts::emerald_cut();
    let soa = crate::optics::raytracer::build_plane_soa(&planes);
    let material = GemMaterial::new_custom("clear", 1.57, 0.0, 0.0, [0.0; 3]);
    let camera = Camera::new(0.0, std::f32::consts::FRAC_PI_2 - 0.01, 3.2, 42.0);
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
                let xyz =
                    super::whitted_tap_xyz(&scene, &[], &soa, &prep, pixel, 0, Some(&mut hit));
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
    #[expect(clippy::cast_precision_loss, reason = "pixel counts are tiny")]
    let (stone_f, surround_f) = (stone as f32, surround as f32);
    assert!(
        tray_sum / stone_f > 1.005 * (as_lit_sum / stone_f),
        "windows must show the tray: {} vs {}",
        tray_sum / stone_f,
        as_lit_sum / stone_f
    );
    // As Lit has no light below the girdle, so the surround must read dark.
    assert!(
        as_lit_surround / surround_f < 0.01 * (surround_sum / surround_f),
        "As Lit has nothing below the girdle: {as_lit_surround} vs {surround_sum}"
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
                            crate::optics::raytracer::head_shadow_cosines(shadow_degrees),
                            tray,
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
                crate::optics::raytracer::DEFAULT_HEAD_SHADOW_COSINES,
                tray,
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

#[test]
fn white_balance_matches_the_tracer() {
    let camera = Camera::new(0.6, 0.45, 3.5, 42.0);
    let material = GemMaterial::diamond();
    let planes = StandardGemCuts::standard_round_brilliant();
    let environment = LightingPreset::Incandescent.studio(1.0, 0.85, 0.95);
    let scene = FrameScene {
        camera: &camera,
        width: 1,
        height: 1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 64,
        environment,
    };
    let prep = WhittedPrep::new(&scene, Fluorescence::none(), RayOptions::default()).unwrap();
    let rgb = tint::illuminant_rgb(environment);
    let xyz = apply_von_kries_white_balance(
        prep.rgb_to_xyz * rgb,
        prep.white_balance.expect("Planckian white balance"),
    );
    let displayed = ColorSpace::Srgb.xyz_to_linear(xyz);
    assert!((displayed.max_element() - displayed.min_element()) / displayed.max_element() < 0.01);
}

#[test]
fn uv_lamps_and_fluorescence_decline() {
    let camera = Camera::new(0.6, 0.45, 3.5, 42.0);
    let material = GemMaterial::diamond();
    let scene = |environment| FrameScene {
        camera: &camera,
        width: 1,
        height: 1,
        planes: &[],
        facet_finishes: &[],
        material: &material,
        max_bounces: 12,
        environment,
    };
    for preset in [LightingPreset::UvLamp365, LightingPreset::UvLamp395] {
        assert!(matches!(
            WhittedPrep::new(
                &scene(preset.studio(1.0, 0.0, 0.0)),
                Fluorescence::none(),
                RayOptions::default()
            ),
            Err(WhittedDecline::UvLamp)
        ));
    }
    let fluorescence = Fluorescence::new(vec![FluorescentEmitter {
        excitation: vec![AbsorptionBand::new(400.0, 20.0, 1.0)],
        emission: vec![EmissionBand::new(550.0, 20.0, 1.0)],
        quantum_yield: 0.5,
    }]);
    assert!(matches!(
        WhittedPrep::new(
            &scene(LightingPreset::LightTent.studio(1.0, 0.0, 0.0)),
            &fluorescence,
            RayOptions::default()
        ),
        Err(WhittedDecline::Fluorescence)
    ));
}

#[test]
fn frost_of_a_uniform_environment_is_the_environment() {
    let rgb = Vec3::new(0.2, 0.6, 1.7);
    let env = WhittedEnv::for_tests(rgb);
    for normal in [
        Vec3::X,
        Vec3::Y,
        Vec3::Z,
        Vec3::new(0.4, -0.7, 0.2).normalize(),
    ] {
        close(frost::mean(&env, normal, Vec3::Z), rgb, 2.0e-6);
    }
}

/// The cosine-weighted mean of `env.leaf` over the hemisphere of `normal`, by brute force on a
/// 1 degree grid (midpoints in the polar angle and the azimuth, solid-angle weights).
fn cosine_mean_reference(env: &WhittedEnv<'_>, normal: Vec3, observer: Vec3) -> Vec3 {
    let normal = normal.as_dvec3();
    let mut sum = DVec3::ZERO;
    let mut weights = 0.0_f64;
    for polar in 0_u16..180 {
        let theta = (f64::from(polar) + 0.5).to_radians();
        let (sin_theta, cos_theta) = theta.sin_cos();
        for azimuth in 0_u16..360 {
            let phi = (f64::from(azimuth) + 0.5).to_radians();
            let direction = DVec3::new(sin_theta * phi.cos(), cos_theta, sin_theta * phi.sin());
            let cosine = direction.dot(normal);
            if cosine <= 0.0 {
                continue;
            }
            let weight = cosine * sin_theta;
            sum += env.leaf(direction.as_vec3(), observer).as_dvec3() * weight;
            weights += weight;
        }
    }
    (sum / weights).as_vec3()
}

/// The frosted facet's 256-direction quadrature against the brute-force integral, on lit
/// environments that are not uniform: a smooth Studio preset, a Studio preset with lights, and a
/// smooth HDR map. The bounds are relative to the largest channel of the reference: the 256
/// golden-spiral directions resolve the smooth sources to a few percent and the lights to about a
/// tenth; they are first-run bounds, not measured ones.
#[test]
fn frost_quadrature_matches_a_brute_force_cosine_integral_on_lit_environments() {
    let observer = Vec3::Z;
    let normals = [
        Vec3::Y,
        Vec3::X,
        Vec3::new(0.4, -0.7, 0.2).normalize(),
        Vec3::new(-0.3, 0.2, 0.9).normalize(),
    ];
    // Periodic in the azimuth, so the map has no seam.
    let pixels: Vec<[f32; 3]> = (0..8_u16)
        .flat_map(|y| {
            (0..16_u16).map(move |x| {
                let u = f32::from(x) / 16.0;
                let v = f32::from(y) / 8.0;
                let wave = (std::f32::consts::TAU * u).sin();
                [
                    wave.mul_add(0.5, v.mul_add(0.3, 0.8)),
                    wave.mul_add(0.3, v.mul_add(0.5, 0.7)),
                    v.mul_add(0.9, 0.2),
                ]
            })
        })
        .collect();
    let map = EnvironmentMap::from_rgb(16, 8, pixels).expect("self-consistent by construction");
    let sources = [
        (
            "iso hemisphere",
            LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95),
            0.03,
        ),
        (
            "light tent",
            LightingPreset::LightTent.studio(1.0, 0.85, 0.95),
            0.12,
        ),
        ("hdr map", EnvironmentSource::hdr(&map), 0.03),
    ];
    for (label, source, relative) in sources {
        let env = WhittedEnv::new(source);
        for normal in normals {
            let reference = cosine_mean_reference(&env, normal, observer);
            let quadrature = frost::mean(&env, normal, observer);
            let allowed = reference.abs().max_element().max(1.0e-3) * relative;
            let error = (quadrature - reference).abs().max_element();
            assert!(
                error <= allowed,
                "{label}, normal {normal:?}: {quadrature:?} vs {reference:?} (allowed {allowed})"
            );
        }
    }
}

/// A NaN path scale is no absorption, not a black stone; zero and negative are none as well, and
/// an infinite scale is not mistaken for NaN.
#[test]
fn a_nan_path_scale_gives_no_absorption() {
    let bands = [AbsorptionBand::new(600.0, 40.0, 1.0)];
    let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    for scale in [f32::NAN, 0.0, -1.0] {
        assert_eq!(single_mode(&bands, scale, environment).modes, 0, "{scale}");
    }
    assert_eq!(single_mode(&bands, 1.0, environment).modes, 1);
    assert_eq!(single_mode(&bands, f32::INFINITY, environment).modes, 1);
}

#[test]
fn the_fire_probe_constants_are_pinned() {
    assert_eq!(
        super::prep::FIRE_PROBE_WAVELENGTHS_NM,
        [615.0, 545.0, 465.0]
    );
    assert_eq!(super::prep::FIRE_MIN_INDEX_SPREAD, 1.0e-5);
}

#[test]
fn one_chain_when_fire_is_off_or_dispersion_is_negligible() {
    let camera = Camera::new(0.6, 0.45, 3.5, 42.0);
    let dispersive = GemMaterial::diamond();
    let constant = GemMaterial::new_custom("Constant", 1.5, 0.0, 0.0, [0.0; 3]);
    for (material, fire, expected) in [
        (&dispersive, false, 1),
        (&constant, true, 1),
        (&dispersive, true, 3),
    ] {
        let scene = FrameScene {
            camera: &camera,
            width: 1,
            height: 1,
            planes: &[],
            facet_finishes: &[],
            material,
            max_bounces: 12,
            environment: LightingPreset::LightTent.studio(1.0, 0.0, 0.0),
        };
        let prep = WhittedPrep::new(
            &scene,
            Fluorescence::none(),
            RayOptions { aa_taps: 8, fire },
        )
        .unwrap();
        assert_eq!(prep.chain_count, expected);
        if expected == 1 {
            assert_eq!(
                prep.chains[0].n.to_bits(),
                material.dispersion.n_d().to_bits()
            );
            assert_eq!(prep.chains[0].mask, Vec3::ONE);
        }
    }
}

#[test]
fn an_unbounded_bounce_count_is_clamped_to_the_chain_depth_limit() {
    let camera = Camera::new(0.0, 0.0, 3.0, 42.0);
    let material = GemMaterial::diamond();
    let scene = FrameScene {
        camera: &camera,
        width: 1,
        height: 1,
        planes: &[],
        facet_finishes: &[],
        material: &material,
        max_bounces: u32::MAX,
        environment: LightingPreset::LightTent.studio(1.0, 0.0, 0.0),
    };
    let prep = WhittedPrep::new(&scene, Fluorescence::none(), RayOptions::default()).unwrap();
    assert_eq!(prep.max_depth, super::MAX_DEPTH);
    let scene = FrameScene {
        max_bounces: 12,
        ..scene
    };
    let prep = WhittedPrep::new(&scene, Fluorescence::none(), RayOptions::default()).unwrap();
    assert_eq!(prep.max_depth, 12);
}

#[test]
fn the_approximation_list_names_what_the_engine_leaves_out() {
    use crate::optics::raytracer::{
        FacetFinish,
        surface::{FacetSurface, SurfaceScene},
    };

    fn frame<'a>(camera: &'a Camera, material: &'a GemMaterial) -> FrameScene<'a> {
        FrameScene {
            camera,
            width: 1,
            height: 1,
            planes: &[],
            facet_finishes: &[],
            material,
            max_bounces: 12,
            environment: LightingPreset::LightTent.studio(1.0, 0.0, 0.0),
        }
    }

    let camera = Camera::new(0.0, 0.0, 3.0, 42.0);
    let clear = GemMaterial::new_custom("clear", 1.57, 0.0, 0.0, [0.0; 3]);
    let clear_frame = frame(&camera, &clear);
    assert_eq!(
        super::approximations(&clear_frame, &SurfaceScene::IDEAL),
        [] as [super::WhittedApproximation; 0]
    );

    let ametrine = GemMaterial::by_name("Ametrine").expect("zoned built-in");
    let listed = super::approximations(&frame(&camera, &ametrine), &SurfaceScene::IDEAL);
    assert!(listed.contains(&super::WhittedApproximation::Zoning));

    // A ground word renders once folded into the finishes; a polish roughness is listed.
    let ground = [FacetSurface::ground(0.3, 0.0)];
    let surface = SurfaceScene {
        facet_surfaces: &ground,
        ..SurfaceScene::IDEAL
    };
    let merged = super::merged_finishes(&clear_frame, &surface);
    assert_eq!(merged.as_ref(), [FacetFinish::Frosted]);
    assert_eq!(
        super::approximations(&clear_frame, &surface),
        [] as [super::WhittedApproximation; 0]
    );
    let rough = [FacetSurface::polished(50.0, 1.0)];
    let surface = SurfaceScene {
        facet_surfaces: &rough,
        ..SurfaceScene::IDEAL
    };
    assert_eq!(
        super::approximations(&clear_frame, &surface),
        [super::WhittedApproximation::SurfaceFinish]
    );
}
