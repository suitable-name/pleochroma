//! The figures against the program's picture.
//!
//! The picture is the Ray-Traced engine's: a colorless stone seen table-up from far away, glare
//! on, exposure 1, no tone curve, the tray off. Its value is the mean linear luminance of the
//! pixels that show the stone, divided by the white of the comparison. The figure is
//! Brightness under the same light without the closed back, since the picture lights a ray by
//! its direction alone.

use glam::Vec3;

use super::{
    Head, RigSky, Sky,
    sky::{Dome, Law},
    test_stones::colorless,
};
use crate::{
    color::metrics::{
        FACE_GRID, FinishedStone, MetricsWanted, PoseTrace, STANDARD_ANCHOR, StoneOutline,
        sum_pose_figures, trace_pose_set,
    },
    geometry::{
        cuts::StandardGemCuts,
        plane::GpuFacetPlane,
        tool::{PreparedTools, StoneGeometry},
    },
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, LightingPreset, build_plane_soa,
            camera::FACE_UP_PITCH,
            color::apply_von_kries_white_balance,
            environment::{
                StudioLights, rig_irradiance_over_pi, sample_environment_channel_with_basis,
            },
            studio_spec_power,
        },
    },
    render_setup::Backdrop,
    renderer::{
        engine::RayOptions,
        env_map::SpectralBasis,
        frame_scene::FrameScene,
        whitted::{WhittedPrep, whitted_tap_xyz},
    },
};

/// Pixels across the picture.
const SIDE: u32 = 128;
/// The distance of the camera in outline radii: far enough for parallel rays.
///
/// The rays at the rim of the stone are off the axis by `1 / 600` rad, 0.1 degrees. At a tenth
/// of the distance they are off by a degree, and with a head of 16 degrees the picture of the
/// round brilliant is then 2.8 points brighter than the parallel view.
const DISTANCE_RADII: f32 = 600.0;
/// The half height of the picture at the stone, in outline radii.
const FRAME_RADII: f32 = 1.1;
/// The light pose of every lighting of these comparisons.
const LIGHT: (f32, f32) = (0.85, 0.95);
/// The wavelength a rig's geometry is read at; the geometry is the same at every wavelength.
const PROBE_NM: f32 = 550.0;

/// The mean luminance of the stone's pixels against a white of 1, and how many they are.
struct Picture {
    luminance: f64,
    pixels: usize,
}

/// The picture of the stone of `planes` under `environment`, table-up, against `white`: the
/// luminance of white in this light, given the scene's preparation.
fn picture(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    white: impl Fn(&WhittedPrep<'_>) -> f64,
) -> Picture {
    picture_at(FACE_UP_PITCH, planes, material, environment, white)
}

/// [`picture`] with the camera at `pitch`.
fn picture_at(
    pitch: f32,
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    white: impl Fn(&WhittedPrep<'_>) -> f64,
) -> Picture {
    let radius = StoneOutline::measure(planes).radius();
    let fov = 2.0 * (FRAME_RADII / DISTANCE_RADII).atan().to_degrees();
    let camera = Camera::new(0.0, pitch, DISTANCE_RADII * radius, fov)
        .expect("a fixed pose is a valid camera");
    let scene = FrameScene {
        camera: &camera,
        width: SIDE,
        height: SIDE,
        planes,
        facet_finishes: &[],
        material,
        max_bounces: 64,
        environment,
    };
    let options = RayOptions {
        aa_taps: 1,
        fire: false,
    };
    let prep = WhittedPrep::new(&scene, Fluorescence::none(), options).expect("a supported scene");
    let soa = build_plane_soa(planes);
    let (mut sum, mut pixels) = (0.0_f64, 0_usize);
    for pixel in 0..SIDE * SIDE {
        let mut hit = None;
        let xyz = whitted_tap_xyz(
            &scene,
            PreparedTools::none(),
            &soa,
            &prep,
            pixel,
            0,
            Some(&mut hit),
        );
        if hit.is_some() {
            sum += f64::from(xyz.y);
            pixels += 1;
        }
    }
    assert!(pixels > 1000, "the mask holds {pixels} pixels");
    let mean = sum / f64::from(u32::try_from(pixels).expect("a picture's pixels"));
    Picture {
        luminance: mean / white(&prep),
        pixels,
    }
}

/// The picture's luminance of the light from the zenith of its sky, without a head.
fn zenith_luminance(prep: &WhittedPrep<'_>) -> f64 {
    let mut xyz = prep.rgb_to_xyz * prep.env.leaf(prep.sky_axis(), Vec3::ZERO);
    if let Some(scale) = prep.white_balance {
        xyz = apply_von_kries_white_balance(xyz, scale);
    }
    f64::from(xyz.y)
}

/// The picture's luminance of white paper under the rig of `preset`: its luminance of the
/// zenith, over the rig's geometry there, times the renderer's metering of the paper.
fn paper_luminance(prep: &WhittedPrep<'_>, preset: LightingPreset) -> f64 {
    let (yaw, pitch) = LIGHT;
    let bare = preset.studio(1.0, yaw, pitch).with_head_shadow(0.0);
    let lights = StudioLights::new(yaw, pitch, bare.head_shadow_deg());
    let probe = sample_environment_channel_with_basis(
        bare,
        Vec3::Y,
        PROBE_NM,
        &SpectralBasis::at(PROBE_NM),
        Some(&lights),
        Vec3::ZERO,
    );
    let geometry = f64::from(probe) / f64::from(studio_spec_power(preset, PROBE_NM));
    zenith_luminance(prep) / geometry * f64::from(rig_irradiance_over_pi(preset, yaw, pitch))
}

/// The kept trace of the table-up view of the stone.
fn table_up(planes: &[GpuFacetPlane], material: &GemMaterial) -> PoseTrace {
    view_at(FACE_UP_PITCH, planes, material)
}

/// The kept trace of the view of the stone at `pitch`.
fn view_at(pitch: f32, planes: &[GpuFacetPlane], material: &GemMaterial) -> PoseTrace {
    trace_pose_set(
        FinishedStone::polished(StoneGeometry::planes_only(planes)),
        material,
        (0.0, pitch),
        FACE_GRID,
        MetricsWanted::CONSUMED_ONLY,
    )
}

/// Brightness of `trace` under `sky` and `head`, as a share of white.
fn brightness(trace: &PoseTrace, sky: &Sky, head: Head) -> f64 {
    let observed = sum_pose_figures(trace, sky, head);
    let figures = observed.d_line.value.expect("the pose has figures");
    let energy = figures.active_energy.expect("energy figures");
    f64::from(energy.brightness_pct) / 100.0
}

/// Prints one comparison with the stone's closed-back term, and holds it to `tolerance`. A
/// white that is wrong by a factor of two does not pass.
fn compare(name: &str, picture: &Picture, open: f64, closed: f64, tolerance: f64) {
    eprintln!(
        "{name}: picture {:.4} over {} pixels, figure {open:.4}, closed-back term {:.4}",
        picture.luminance,
        picture.pixels,
        open - closed
    );
    assert!(
        (picture.luminance - open).abs() <= tolerance,
        "{name}: picture {}, figure {open}",
        picture.luminance
    );
    assert!(
        (picture.luminance / 2.0 - open).abs() > tolerance,
        "{name}: the comparison does not see a doubled white"
    );
}

/// Under the Grading tray the picture and Brightness are one number, within
/// 2 points, without a head and with the head of 16 degrees. Fails when the figures weigh
/// their cells otherwise than the picture's pixels, or shade another head.
#[test]
fn figures_agree_with_the_ray_traced_picture() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let open = Sky::Dome(Dome::open_back(Law::Uniform, STANDARD_ANCHOR));
    for n in [1.54, 2.42] {
        let material = colorless(n);
        let trace = table_up(&planes, &material);
        for (degrees, head) in [(0.0, Head::none()), (16.0, Head::soft(16.0))] {
            let (yaw, pitch) = LIGHT;
            let tray = LightingPreset::IsoHemisphere
                .studio(1.0, yaw, pitch)
                .with_head_shadow(degrees);
            // White is the dome itself, read without a head.
            let seen = picture(&planes, &material, tray, zenith_luminance);
            compare(
                &format!("n {n}, Grading tray, head {degrees}"),
                &seen,
                brightness(&trace, &open, head),
                brightness(&trace, &Sky::standard(), head),
                0.02,
            );
        }
    }
}

/// A tilted view card's Brightness is the tilted picture of the Grading tray, lit
/// for its own camera, within 2 points at 30 and at 60 degrees, with the head of 16 degrees and
/// surface glare on. The closed-back difference is printed by the comparison. White paper, the
/// default backdrop, is rendered beside it: it only adds light. Fails if the picture's sky
/// stays over the table when the camera tilts.
#[test]
fn a_tilted_view_card_agrees_with_the_tilted_picture() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let open = Sky::Dome(Dome::open_back(Law::Uniform, STANDARD_ANCHOR));
    let material = colorless(1.54);
    let (yaw, light_pitch) = LIGHT;
    let head = Head::soft(16.0);
    for tilt in [30.0_f32, 60.0] {
        let pitch = FACE_UP_PITCH - tilt.to_radians();
        let forward = Camera::new(0.0, pitch, 5.0, 18.0)
            .expect("a fixed pose is a valid camera")
            .forward;
        let tray = LightingPreset::IsoHemisphere
            .studio(1.0, yaw, light_pitch)
            .with_head_shadow(16.0)
            .for_viewer(forward);
        let trace = view_at(pitch, &planes, &material);
        let seen = picture_at(pitch, &planes, &material, tray, zenith_luminance);
        compare(
            &format!("Grading tray, tilt {tilt}"),
            &seen,
            brightness(&trace, &open, head),
            brightness(&trace, &Sky::standard(), head),
            0.02,
        );
        let paper = Backdrop::White.resolve(LightingPreset::IsoHemisphere, yaw, light_pitch);
        let lit = picture_at(
            pitch,
            &planes,
            &material,
            tray.with_backdrop(paper),
            zenith_luminance,
        );
        eprintln!("tilt {tilt}, white paper: picture {:.4}", lit.luminance);
        assert_eq!(lit.pixels, seen.pixels);
        assert!(
            lit.luminance >= seen.luminance - 1e-6,
            "tilt {tilt}: paper {} darker than none {}",
            lit.luminance,
            seen.luminance
        );
    }
}

/// Under the Light Tent and the Daylight Dome the picture and Brightness against
/// white paper are one number, within 3 points. The sun preset is printed only: the picture
/// hits its disc with few pixels, and the figure reads it through a cone. Fails when the
/// figures read another light than the picture's, or another white.
#[test]
fn the_rig_figure_agrees_with_the_picture_under_a_rig() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = colorless(1.54);
    let trace = table_up(&planes, &material);
    for (preset, gated) in [
        (LightingPreset::LightTent, true),
        (LightingPreset::DaylightDome, true),
        (LightingPreset::DaylightSun, false),
    ] {
        let (yaw, pitch) = LIGHT;
        let environment = preset.studio(1.0, yaw, pitch);
        let seen = picture(&planes, &material, environment, |prep| {
            paper_luminance(prep, preset)
        });
        let rig = RigSky::new(&environment).expect("the rig lights white paper");
        let closed = brightness(&trace, &Sky::Rig(rig.clone()), Head::none());
        let open = brightness(&trace, &Sky::Rig(rig.open_back()), Head::none());
        if gated {
            compare(&format!("{preset:?}"), &seen, open, closed, 0.03);
        } else {
            eprintln!(
                "{preset:?} (not gated): picture {:.4}, figure {open:.4}, closed-back term {:.4}",
                seen.luminance,
                open - closed
            );
        }
    }
}
