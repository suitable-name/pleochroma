use glam::{Mat3, Vec3};
use pleochroma_formats::asc::parse_asc;
use pleochroma_vault::test_designs::{self, TestDesign};

use super::{
    WhittedDecline, WhittedEnv, WhittedPrep, frost, tests_frost::reference_mean, tint,
    tint::BinnedAbsorption,
};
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
            camera::FACE_UP_PITCH, environment::sample_studio_environment_with_rig_shadow,
        },
        studio_rig::StudioRig,
    },
    render_setup::MODEL_UNIT_FACE_UP_PATH,
    renderer::{engine::RayOptions, env_map::EnvironmentMap, frame_scene::FrameScene},
};

/// The scoped-thread examples (`exit_collection_checks`, `bounce_cost`) share a
/// prepared material, a Ray-Traced prep and a frame scene across threads, so each must stay
/// `Sync`. A field that is not (a `Cell`, an `Rc`) fails the build of this test.
#[test]
fn the_shared_render_inputs_stay_sync() {
    fn assert_sync<T: Sync>() {}
    assert_sync::<WhittedPrep<'static>>();
    assert_sync::<FrameScene<'static>>();
    assert_sync::<crate::optics::raytracer::transport::PreparedMaterial<'static>>();
}

pub(super) fn close(actual: Vec3, expected: Vec3, tolerance: f32) {
    let error = (actual - expected).abs();
    assert!(
        error.max_element() <= tolerance,
        "{actual:?} != {expected:?}: {error:?}"
    );
}

pub(super) fn integrated_rgb(spectrum: impl Fn(f32) -> f32) -> Vec3 {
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
            let xyz = Vec3::new(
                crate::cast::f64_to_f32(xyz[0]),
                crate::cast::f64_to_f32(xyz[1]),
                crate::cast::f64_to_f32(xyz[2]),
            );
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
pub(super) fn aset_table_reference(y: f32, spectrum: impl Fn(Vec3, f32) -> f32) -> Vec3 {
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

/// The contrast view's table is built about `+Y` and read at the height about the sky
/// axis. Under a sky tipped 40 degrees a direction reads what the table-up sky reads for that
/// direction tipped back. Fails if the lookup keeps `dir.y`, and if the axis is applied twice
/// (a table built about the axis and read about it again reads the direction tipped back
/// twice).
#[test]
fn the_aset_table_is_read_about_the_axis() {
    let tip = Mat3::from_rotation_x(40.0_f32.to_radians());
    let upright = LightingPreset::Aset.studio(1.0, 0.85, 0.95);
    // `for_viewer` takes the viewing direction, the negative of the axis.
    let tipped = upright.for_viewer(-(tip * Vec3::Y));
    assert!((tipped.sky_axis() - tip * Vec3::Y).length() < 1e-6);
    let (upright, tipped) = (
        WhittedEnv::new(upright),
        WhittedEnv::new(tipped).into_owned(),
    );
    let (mut ignored, mut doubled) = (0.0_f32, 0.0_f32);
    for step in 0..360_u16 {
        let angle = f32::from(step).to_radians();
        // A circle tilted out of the plane of the tip, so every height of both skies occurs.
        let dir = Vec3::new(0.6 * angle.sin(), angle.cos(), 0.8 * angle.sin());
        let got = tipped.leaf(dir, Vec3::Z);
        close(got, upright.leaf(tip.transpose() * dir, Vec3::Z), 1.0e-3);
        ignored = ignored.max((got - upright.leaf(dir, Vec3::Z)).abs().max_element());
        let twice = upright.leaf(tip.transpose() * (tip.transpose() * dir), Vec3::Z);
        doubled = doubled.max((got - twice).abs().max_element());
    }
    assert!(ignored > 0.05, "the control without the axis: {ignored}");
    assert!(doubled > 0.05, "the control with the axis twice: {doubled}");
}

/// A preparation belongs to the sky axis it was built for. A pan keeps the axis, a turn
/// of the camera does not: `is_for` says so in every build, which is what a cache asks before
/// it uses a kept preparation; a debug build also catches the use itself.
#[test]
fn a_preparation_is_for_one_axis() {
    let material = GemMaterial::diamond();
    let planes = StandardGemCuts::standard_round_brilliant();
    let still = Camera::new(0.35, 0.9, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let panned = Camera::new(0.35, 0.9, 5.0, 18.0)
        .expect("a fixed pose is a valid camera")
        .with_pan([0.4, -0.3]);
    let turned = Camera::new(0.35, 0.5, 5.0, 18.0).expect("a fixed pose is a valid camera");
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        let scene = |camera| {
            FrameScene {
                camera,
                width: 4,
                height: 4,
                planes: &planes,
                facet_finishes: &[],
                material: &material,
                max_bounces: 4,
                environment: preset.studio(1.0, 0.85, 0.95),
            }
            .lit_for_viewer()
        };
        let built_for = scene(&still);
        let prep = WhittedPrep::new(&built_for, Fluorescence::none(), RayOptions::default())
            .expect("prepared")
            .into_owned();
        assert_eq!(prep.sky_axis(), -still.forward);
        assert!(prep.is_for(&built_for.environment));
        assert!(
            prep.is_for(&scene(&panned).environment),
            "{preset:?}: a pan"
        );
        assert!(
            !prep.is_for(&scene(&turned).environment),
            "{preset:?}: a turn"
        );
        #[cfg(debug_assertions)]
        assert_stale_use_panics(&scene(&turned), &prep);
    }
    // A lighting that does not follow the viewer: any camera fits.
    let tent = |camera| {
        FrameScene {
            camera,
            width: 4,
            height: 4,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 4,
            environment: LightingPreset::LightTent.studio(1.0, 0.85, 0.95),
        }
        .lit_for_viewer()
    };
    let prep = WhittedPrep::new(&tent(&still), Fluorescence::none(), RayOptions::default())
        .expect("prepared");
    assert!(prep.is_for(&tent(&turned).environment));
}

/// Every checked use of `prep` with `stale`, a scene of another axis, panics.
#[cfg(debug_assertions)]
fn assert_stale_use_panics(scene: &FrameScene<'_>, prep: &WhittedPrep<'_>) {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let soa = crate::optics::raytracer::build_plane_soa(scene.planes);
    let tools = crate::geometry::tool::PreparedTools::none();
    let tap = catch_unwind(AssertUnwindSafe(|| {
        super::whitted_tap_xyz(scene, tools, &soa, prep, 0, 0, None)
    }));
    assert!(tap.is_err(), "one tap took a stale preparation");
    let frame = catch_unwind(AssertUnwindSafe(|| {
        let range = crate::renderer::frame_scene::SampleRange::new(0, 1);
        super::whitted_pixels_interleaved_geom(scene, &[], &soa, prep, 0, 1, range)
    }));
    assert!(frame.is_err(), "a partition took a stale preparation");
    #[cfg(feature = "gpu")]
    {
        let uniform = catch_unwind(AssertUnwindSafe(|| {
            crate::renderer::buffers::whitted::GpuWhittedParams::new(scene, 0, prep)
        }));
        assert!(uniform.is_err(), "the uniform took a stale preparation");
    }
}

/// With the camera table up the grading tray lit for the viewer draws the picture
/// of the tray over the table, within 1e-6 per channel: the axis differs from `+Y` by the
/// rounding of the quarter turn only. The brilliant always, a library design when the library
/// is there.
#[test]
fn the_table_up_camera_draws_todays_grading_tray() {
    let mut stones = vec![StandardGemCuts::standard_round_brilliant()];
    if let Some(text) = test_designs::asc(TestDesign::RoundTrichecker12) {
        let schedule = parse_asc(&text).expect("the library design parses");
        stones.push(StandardGemCuts::from_asc_schedule(&schedule));
    }
    let camera = Camera::new(0.0, FACE_UP_PITCH, 5.0, 25.0).expect("a fixed pose is valid");
    let material = GemMaterial::diamond();
    let ray = RayOptions::default().sanitized();
    for planes in &stones {
        let today = FrameScene {
            camera: &camera,
            width: 48,
            height: 48,
            planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 24,
            environment: LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95),
        };
        let soa = crate::optics::raytracer::build_plane_soa(planes);
        let draw = |scene: FrameScene<'_>| {
            let prep = WhittedPrep::new(&scene, Fluorescence::none(), ray).expect("prepared");
            let range = crate::renderer::frame_scene::SampleRange::new(0, 1);
            super::whitted_pixels_interleaved_geom(&scene, &[], &soa, &prep, 0, 1, range)
        };
        let lit = today.lit_for_viewer();
        assert!((lit.environment.sky_axis() - Vec3::Y).length() < 1e-6);
        for (pixel, (a, b)) in draw(today).into_iter().zip(draw(lit)).enumerate() {
            close(b, a, 1.0e-6);
            assert!(a.is_finite(), "pixel {pixel}");
        }
    }
}

/// The Ray-Traced uniform carries the sky axis on every path, `+y` for an HDR map and
/// the test constant, beside the optic axis and the tray mirror, which are other fields. No
/// device is needed. Fails if a path leaves the axis zero or writes it over another field.
#[cfg(feature = "gpu")]
#[test]
fn the_uniform_writes_the_sky_axis_on_every_path() {
    use crate::{
        optics::raytracer::environment::TrayMirror, renderer::buffers::whitted::GpuWhittedParams,
    };

    /// A one-pixel frame without a stone, under `environment`.
    fn one_pixel_scene<'a>(
        camera: &'a Camera,
        material: &'a GemMaterial,
        environment: EnvironmentSource<'a>,
    ) -> FrameScene<'a> {
        FrameScene {
            camera,
            width: 1,
            height: 1,
            planes: &[],
            facet_finishes: &[],
            material,
            max_bounces: 1,
            environment,
        }
    }

    let camera = Camera::new(0.35, 0.9, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::by_name("Ruby").expect("built-in material");
    let map = EnvironmentMap::uniform(4, 2, [1.0; 3]);
    let uniform = |environment: EnvironmentSource<'_>| {
        let scene = one_pixel_scene(&camera, &material, environment);
        let prep = WhittedPrep::new(&scene, Fluorescence::none(), RayOptions::default())
            .expect("prepared");
        let params = GpuWhittedParams::new(&scene, 0, &prep);
        let optic = prep.absorption.axis.extend(0.0).to_array();
        assert_eq!(params.axis.map(f32::to_bits), optic.map(f32::to_bits));
        params
    };
    let bits = |v: [f32; 4]| v.map(f32::to_bits);
    let up = bits([0.0, 1.0, 0.0, 0.0]);
    let axis = Vec3::new(2.0 / 7.0, 3.0 / 7.0, 6.0 / 7.0);
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        let params = uniform(preset.studio(1.0, 0.85, 0.95).for_viewer(-axis));
        assert_eq!(bits(params.sky_axis), bits([axis.x, axis.y, axis.z, 0.0]));
        assert_ne!(bits(params.sky_axis), bits(params.axis), "{preset:?}");
        assert_eq!(bits(params.tray_mirror), [0; 4], "{preset:?}");
        assert_eq!(bits(uniform(preset.studio(1.0, 0.85, 0.95)).sky_axis), up);
    }
    let mirror = TrayMirror::new(-1.0, 0.5).expect("a valid mirror");
    let tent = uniform(
        LightingPreset::LightTent
            .studio(1.0, 0.85, 0.95)
            .with_backdrop(0.81)
            .with_tray_mirror(Some(mirror)),
    );
    assert_eq!(bits(tent.sky_axis), up);
    assert_eq!(bits(tent.tray_mirror), bits([1.0, -1.0, 0.5, 0.0]));
    assert_eq!(bits(uniform(EnvironmentSource::hdr(&map)).sky_axis), up);
    // The test constant: a preparation of its own, for a scene about `+y`.
    let constant = WhittedPrep::for_tests(1.5, Vec3::ZERO, Vec3::ONE, 1, 1);
    let tent_sky = LightingPreset::LightTent.studio(1.0, 0.85, 0.95);
    let tent_scene = one_pixel_scene(&camera, &material, tent_sky);
    let params = GpuWhittedParams::new(&tent_scene, 0, &constant);
    assert_eq!(params.modes[1], 3);
    assert_eq!(bits(params.sky_axis), up);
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

#[test]
fn white_balance_matches_the_tracer() {
    let camera = Camera::new(0.6, 0.45, 3.5, 42.0).expect("a fixed pose is a valid camera");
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
    let camera = Camera::new(0.6, 0.45, 3.5, 42.0).expect("a fixed pose is a valid camera");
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

/// The frosted facet's 256-direction quadrature against the brute-force integral, on lit
/// environments that are not uniform: a smooth Studio preset, a Studio preset with lights, and a
/// smooth HDR map. The bounds are relative to the largest channel of the reference: the 256
/// golden-spiral directions resolve the smooth sources to a few percent and the lights to about a
/// tenth. Each bound is 1.5 times the worst error measured on Linux, rounded
/// up to two significant digits.
///
/// The importance-sampled quadrature of the frosted mean has to keep these bounds; the
/// smoothness under a turning map is pinned by `tests_frost`.
#[test]
fn frost_quadrature_matches_a_brute_force_cosine_integral_on_lit_environments() {
    for (label, worst, bound) in quadrature_worst_relative() {
        assert!(
            worst <= bound,
            "{label}: the quadrature is {worst} off the integral, relative (allowed {bound})"
        );
    }
}

// measured 0.0141 on Linux; bound = 1.5 x, rounded up to two significant digits.
const ISO_HEMISPHERE_BOUND: f32 = 0.022;
// measured 0.0119 on Linux; bound = 1.5 x, rounded up to two significant digits.
const LIGHT_TENT_BOUND: f32 = 0.018;
// measured 0.0083 on Linux; bound = 1.5 x, rounded up to two significant digits.
const HDR_MAP_BOUND: f32 = 0.013;

/// For each lit source of the quadrature test: its label, the worst error of the frosted mean
/// against the brute-force integral over the test normals (relative to the larger of the
/// reference's largest channel and 1e-3), and the bound the test allows.
fn quadrature_worst_relative() -> [(&'static str, f32, f32); 3] {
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
            ISO_HEMISPHERE_BOUND,
        ),
        (
            "light tent",
            LightingPreset::LightTent.studio(1.0, 0.85, 0.95),
            LIGHT_TENT_BOUND,
        ),
        ("hdr map", EnvironmentSource::hdr(&map), HDR_MAP_BOUND),
    ];
    sources.map(|(label, source, bound)| {
        let env = WhittedEnv::new(source);
        let worst = normals
            .iter()
            .map(|&normal| {
                let reference = reference_mean(&env, normal, observer);
                let quadrature = frost::mean(&env, normal, observer);
                let error = (quadrature - reference).abs().max_element();
                error / reference.abs().max_element().max(1.0e-3)
            })
            .fold(0.0_f32, f32::max);
        (label, worst, bound)
    })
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
    let camera = Camera::new(0.6, 0.45, 3.5, 42.0).expect("a fixed pose is a valid camera");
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

/// A `max_bounces` of `u32::MAX` is clamped to `MAX_DEPTH`, so a branch trapped in total
/// internal reflection ends on the CPU, and in the shader through `WT_MAX_DEPTH`
/// (`wt_depth_cap`), which `the_shader_depth_limit_is_the_cpu_depth_limit` pins.
#[test]
fn an_unbounded_bounce_count_is_clamped_to_the_chain_depth_limit() {
    let camera = Camera::new(0.0, 0.0, 3.0, 42.0).expect("a fixed pose is a valid camera");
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
