//! CPU references and counterexamples for the desktop capture's physical inputs.

use super::{
    BOUNCES, DESKTOP_FOV, FileSet, H2_FOV, HDR_YAW, HEAD_SHADOW, LIGHT_PITCH, LIGHT_YAW, Light,
    PATH_SAMPLES, Pose, SIDE, SURFACE_GLARE, Stone, TILTED, TOP, WARM,
};
use glam::Vec3;
use pleochroma::{
    optics::{
        fluorescence::Fluorescence,
        raytracer::{EnvironmentSource, Estimator, build_plane_soa},
    },
    renderer::{
        cpu_frame::trace_pixels_interleaved,
        engine::EngineSpec,
        env_map::EnvRotation,
        frame_scene::{FrameScene, SampleRange},
        whitted::{WhittedPrep, whitted_pixels_interleaved_geom},
    },
};
use serde_json::{Value, json};

const MIN_SENSITIVE: usize = 20;
const PIXEL_THRESHOLD: f32 = 0.1;
const MATCH_LIMIT: f32 = 0.03;

fn environment(stone: &Stone, light: Light, axis: Vec3, hdr_yaw: f32) -> EnvironmentSource<'_> {
    let exposure = light.effective_exposure();
    if matches!(light, Light::Hdr) {
        return EnvironmentSource::hdr_at(&stone.map, exposure)
            .with_hdr_rotation(EnvRotation::from_yaw(hdr_yaw));
    }
    let mut scene = light.preset().studio(exposure, LIGHT_YAW, LIGHT_PITCH)
        .with_backdrop(0.0).with_surface_glare(SURFACE_GLARE).with_head_shadow(HEAD_SHADOW);
    // Write the reference axis independently of the desktop's for_viewer transformation.
    if let EnvironmentSource::Studio { sky_axis, .. } = &mut scene {
        *sky_axis = axis;
    }
    scene
}

fn trace(
    stone: &Stone, spec: EngineSpec, pose: Pose, fov: f32, environment: EnvironmentSource<'_>,
) -> Vec<Vec3> {
    let camera = pose.camera(fov);
    let frame = FrameScene {
        camera: &camera, width: SIDE, height: SIDE, planes: &stone.planes,
        facet_finishes: &[], material: &stone.material, max_bounces: BOUNCES, environment,
    };
    let planes = build_plane_soa(frame.planes);
    let samples = spec.target_samples(PATH_SAMPLES);
    let picture = if spec.is_ray() {
        let prep = WhittedPrep::new(&frame, Fluorescence::none(), spec.ray)
            .expect("the plain H2 control admits Ray-Traced");
        whitted_pixels_interleaved_geom(
            &frame, &[], &planes, &prep, 0, 1, SampleRange::new(0, samples),
        )
    } else {
        trace_pixels_interleaved(&frame, &planes, 0, 1, 0, samples)
            .expect("the plain H2 control admits Path-Traced")
    };
    validate_picture(&picture);
    picture
}

pub(super) fn validate_picture(picture: &[Vec3]) {
    assert_eq!(picture.len(), (SIDE * SIDE) as usize, "the capture covers the full viewport");
    assert!(picture.iter().all(|pixel| pixel.is_finite()), "non-finite picture");
    assert!(picture.iter().filter(|pixel| pixel.y > 1e-4).count() >= MIN_SENSITIVE,
        "empty or dark reference picture");
}

const fn distance(lhs: Vec3, rhs: Vec3) -> f32 {
    (lhs.y - rhs.y).abs() / lhs.y.abs().max(rhs.y.abs()).max(1e-4)
}

fn sensitive(lhs: &[Vec3], rhs: &[Vec3]) -> Vec<usize> {
    assert_eq!(lhs.len(), rhs.len(), "picture regions must have matching shapes");
    lhs.iter().zip(rhs).enumerate()
        .filter_map(|(index, (&a, &b))| (distance(a, b) > PIXEL_THRESHOLD).then_some(index))
        .collect()
}

fn median(
    lhs: &[Vec3], rhs: &[Vec3], over: impl IntoIterator<Item = usize>,
) -> f32 {
    let mut differences: Vec<_> = over.into_iter().map(|at| distance(lhs[at], rhs[at])).collect();
    assert!(!differences.is_empty(), "no pixels to compare");
    differences.sort_unstable_by(f32::total_cmp);
    differences[differences.len() / 2]
}

fn separation(got: &[Vec3], wanted: &[Vec3], wrong: &[Vec3]) -> Result<Value, String> {
    let region = sensitive(wanted, wrong);
    if region.len() < MIN_SENSITIVE {
        return Err(format!("only {} pixels discriminate the lighting", region.len()));
    }
    let good = median(got, wanted, region.iter().copied());
    let crossed = median(got, wrong, region.iter().copied());
    if good > MATCH_LIMIT || crossed <= PIXEL_THRESHOLD || crossed <= 3.0 * good.max(1e-4) {
        return Err(format!("median against correct light {good:.5}; against wrong light {crossed:.5}"));
    }
    Ok(json!({ "pixels": region.len(), "median_to_expected": good, "median_to_control": crossed }))
}

fn lit_median(got: &[Vec3], reference: &[Vec3]) -> f32 {
    let lit = reference.iter().enumerate().filter_map(|(index, pixel)| (pixel.y > 1e-4).then_some(index));
    median(got, reference, lit)
}

pub(super) fn estimator(spec: EngineSpec, light: Light) -> Value {
    if spec.is_ray() {
        return json!({"requested": null, "effective": "whitted", "reason": null});
    }
    let hdr = matches!(light, Light::Hdr);
    let effective = if hdr { Estimator::Branching } else { Estimator::APP_DEFAULT };
    json!({"requested": Estimator::APP_DEFAULT.cli_word(), "effective": effective.cli_word(),
           "reason": hdr.then_some("hdr-next-event-estimation")})
}

pub(super) fn warm(stone: &Stone, spec: EngineSpec, light: Light) -> Vec<Vec3> {
    trace(stone, spec, WARM, DESKTOP_FOV, environment(stone, light, light.axis(WARM), HDR_YAW))
}

fn reject_legacy(got: &[Vec3], correct: &[Vec3], legacy: &[Vec3]) -> Result<Value, String> {
    let error = lit_median(got, legacy);
    if error <= MATCH_LIMIT {
        return Err(format!("legacy Branching also matched at the unchanged tolerance: {error:.5}"));
    }
    let mut proof = separation(got, correct, legacy)?;
    proof["median_lit_relative_y_error"] = json!(error);
    Ok(proof)
}

pub(super) fn check_warm(light: Light, got: &[Vec3], correct: &[Vec3], legacy: &[Vec3]) -> Value {
    let matched = lit_median(got, correct);
    assert!(matched <= MATCH_LIMIT, "warm {} app-estimator reference median {matched:.5}", light.name());
    if matches!(light, Light::Hdr) {
        assert!(
            correct.iter().zip(legacy).all(|(app, branch)| app.to_array().map(f32::to_bits) == branch.to_array().map(f32::to_bits)),
            "HDR must fall back to the exact Branching reference even when ExitCollection was requested",
        );
        return json!({"median_lit_relative_y_error": matched, "identical_to_legacy_branching": true});
    }
    let rejected = reject_legacy(got, correct, legacy)
        .unwrap_or_else(|why| panic!("the warm Grading frame must distinguish Branching: {why}"));
    json!({"median_lit_relative_y_error": matched, "legacy_branching": rejected})
}

pub(super) fn check(
    stone: &Stone, spec: EngineSpec, light: Light, pose: Pose, previous: Option<Pose>, got: &[Vec3],
) -> Value {
    let draw = |axis, yaw| trace(stone, spec, pose, DESKTOP_FOV, environment(stone, light, axis, yaw));
    let correct = draw(light.axis(pose), HDR_YAW);
    let error = lit_median(got, &correct);
    let mut proof = json!({ "median_lit_relative_y_error": error });
    assert!(error <= MATCH_LIMIT, "{} {} {}: median CPU difference {error:.5}",
        spec.engine.label(), light.name(), pose.name);

    if light.viewer_relative() && pose.tilt > 0.0 {
        let unturned = draw(Vec3::Y, HDR_YAW);
        proof["unturned"] = separation(got, &correct, &unturned).unwrap_or_else(|reason| {
            panic!("{} {} {} against unturned: {reason}", spec.engine.label(), light.name(), pose.name)
        });
        if let Some(old) = previous.filter(|old| old.tilt > 0.0) {
            let stale = draw(light.axis(old), HDR_YAW);
            proof["earlier_axis"] = separation(got, &correct, &stale).unwrap_or_else(|reason| {
                panic!("{} {} {} against earlier axis: {reason}", spec.engine.label(), light.name(), pose.name)
            });
        }
    }
    if matches!(light, Light::Hdr) && pose.yaw.abs() > 0.1 {
        let followed = draw(Vec3::Y, HDR_YAW + pose.yaw);
        proof["followed_hdr"] = separation(got, &correct, &followed).unwrap_or_else(|reason| {
            panic!("{} {} followed HDR control: {reason}", spec.engine.label(), pose.name)
        });
    }
    proof
}

pub(super) fn require_camera_change(previous: &[Vec3], next: &[Vec3]) -> usize {
    let changed = sensitive(previous, next).len();
    assert!(changed >= MIN_SENSITIVE, "only {changed} pixels differ by 10% after the orbit");
    changed
}

pub(super) fn capture_h2(stone: &Stone, files: &mut FileSet, spec: EngineSpec) {
    for light in [Light::Grading, Light::Contrast] {
        let draw = |pose, fov, axis| trace(stone, spec, pose, fov, environment(stone, light, axis, HDR_YAW));
        let tilted = draw(TILTED, H2_FOV, light.axis(TILTED));
        let unturned = draw(TILTED, H2_FOV, Vec3::Y);
        let table = draw(TOP, H2_FOV, light.axis(TOP));
        let changed = sensitive(&tilted, &unturned).len();
        assert!(changed >= MIN_SENSITIVE, "only {changed} pixels show the H2 axis");
        for (pose, fov, label, axis, pixels) in [
            (TOP, H2_FOV, "table-up", light.axis(TOP), table),
            (TILTED, H2_FOV, "turned", light.axis(TILTED), tilted),
            (TILTED, H2_FOV, "unturned", Vec3::Y, unturned),
            (TILTED, DESKTOP_FOV, "desktop-fov-unturned", Vec3::Y,
                draw(TILTED, DESKTOP_FOV, Vec3::Y)),
        ] {
            let stem = format!("reference-{}-{}-{label}", spec.engine.label(), light.name());
            files.png(&stem, &pixels, spec.target_samples(PATH_SAMPLES), json!({
                "kind": "independent CPU reference", "engine": spec.engine.label(),
                "route": "cpu", "light": light.name(), "pose": pose.name, "fov_deg": fov,
                "estimator": estimator(spec, light),
                "yaw_rad": pose.yaw, "tilt_deg": pose.tilt, "sky_axis": axis.to_array(),
                "effective_exposure": light.effective_exposure(),
                "h2_sensitive_pixels": (label == "turned" || label == "unturned").then_some(changed),
            }));
        }
    }
}

#[test]
fn the_estimator_control_rejects_a_branching_frame_at_the_same_tolerance() {
    let app = [Vec3::splat(1.0); MIN_SENSITIVE];
    let legacy = [Vec3::splat(0.5); MIN_SENSITIVE];
    let got = [Vec3::splat(0.99); MIN_SENSITIVE];
    let proof = reject_legacy(&got, &app, &legacy).expect("a visible estimator mismatch is rejected");
    assert_eq!(proof["pixels"], json!(MIN_SENSITIVE));
    assert!(reject_legacy(&legacy, &app, &legacy).is_err());
    assert!(reject_legacy(&app, &app, &app).is_err());
    let hdr = check_warm(Light::Hdr, &legacy, &legacy, &legacy);
    assert_eq!(hdr["identical_to_legacy_branching"], json!(true));
}

#[test]
fn the_picture_test_distinguishes_premise_match_and_wrong_light() {
    let correct = [Vec3::splat(1.0); MIN_SENSITIVE];
    let wrong = [Vec3::splat(0.5); MIN_SENSITIVE];
    let close = [Vec3::splat(0.99); MIN_SENSITIVE];
    let evidence = separation(&close, &correct, &wrong).expect("a sensitive match passes");
    assert_eq!(evidence["pixels"], json!(MIN_SENSITIVE));
    assert!(separation(&wrong, &correct, &wrong).unwrap_err().contains("wrong light"));
    assert!(separation(&correct, &correct, &correct).unwrap_err().contains("only 0 pixels"));
}
