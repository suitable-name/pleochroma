//! A tilted frame of the Ray-Traced device route under the two viewer lightings
//! against the CPU tracer of the same scene.

use glam::Vec3;

use super::WhittedGpuRenderer;
use crate::{
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, build_plane_soa, camera::FACE_UP_PITCH},
    },
    renderer::{
        engine::RayOptions,
        frame_scene::{FrameScene, SampleRange},
        gpu::{
            event_wavefront::compare::{FrameDiff, compare_frames},
            test_support::require_gpu,
        },
        tilt_fixture::{TILT_DEG, lopsided_stone},
        whitted::{WhittedPrep, whitted_pixels_interleaved_geom},
    },
};

const SIDE: u32 = 64;
const TAPS: u32 = 4;

/// The Grading tray and the Contrast view through a camera tilted 40 degrees, lit for that
/// camera: only rounding separates the device frame from the CPU tracer. The two are different
/// compilations of one arithmetic, so the rounding rule of the frame comparison holds and not
/// the golden one, which is for two kernels of the same WGSL; no pixel at all may be beyond the
/// rounding bound, and at most 2 % beyond the golden tolerance. The control is the same camera
/// with the sky left over the table, traced on the CPU: the device frame must fail the same rule
/// against it, so a kernel that reads `dir.y` for either lighting fails.
#[test]
fn a_tilted_frame_matches_the_cpu() {
    let Some(context) = require_gpu() else {
        return;
    };
    eprintln!("Ray-Traced sky axis on {}", context.adapter.get_info().name);
    let mut renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(context))
        .expect("compile Ray-Traced");
    let camera = Camera::new(0.0, FACE_UP_PITCH - TILT_DEG.to_radians(), 5.0, 18.0)
        .expect("a fixed pose is a valid camera");
    let planes = lopsided_stone();
    let soa = build_plane_soa(&planes);
    let material = GemMaterial::new_custom("tilt fixture glass", 1.76, 0.0, 0.0, [0.0; 3]);
    let options = RayOptions {
        aa_taps: 4,
        fire: false,
    };
    let range = SampleRange::new(0, TAPS);
    let only_rounding = |difference: &FrameDiff, pixels: usize| {
        difference.non_finite_pixels == 0
            && difference.rounding_failing_pixels == 0
            && difference.tol_failing_pixels <= FrameDiff::allowed_rounding_outliers(pixels)
    };
    let cpu = |scene: &FrameScene<'_>| -> Vec<Vec3> {
        let prep = WhittedPrep::new(scene, Fluorescence::none(), options).expect("prep");
        whitted_pixels_interleaved_geom(scene, &[], &soa, &prep, 0, 1, range)
    };
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        let unturned = FrameScene {
            camera: &camera,
            width: SIDE,
            height: SIDE,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 12,
            environment: preset.studio(1.0, 0.85, 0.95),
        };
        let scene = unturned.lit_for_viewer();
        let prep = WhittedPrep::new(&scene, Fluorescence::none(), options).expect("prep");
        let uploaded = renderer.prepare(&scene, &[], &prep).expect("upload");
        let gpu = renderer
            .trace_chunk(&uploaded, 0, SIDE * SIDE, 0, TAPS)
            .expect("GPU frame");
        let expected = cpu(&scene);
        let difference = compare_frames(&expected, &gpu, TAPS);
        eprintln!("{preset:?}: {difference:?}");
        assert!(
            only_rounding(&difference, expected.len()),
            "{preset:?}: {difference:?}"
        );
        let control = compare_frames(&cpu(&unturned), &gpu, TAPS);
        assert!(
            !only_rounding(&control, expected.len()),
            "{preset:?}: the sky over the table would pass: {control:?}"
        );
    }
}
