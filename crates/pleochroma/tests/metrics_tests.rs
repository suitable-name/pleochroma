use pleochroma::{
    color::metrics::{
        PROFILE_AZIMUTHS_DEG, TILT_ANGLES_DEG, camera_view_basis, canonical_environment,
        evaluate_angular_profile_at_azimuth, evaluate_full_axis_profile_at_azimuth,
        evaluate_gem_optical_metrics,
    },
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{BACKDROP_GREY, Camera, LightingPreset},
    },
};

/// Checks that the metrics' observer basis matches the render camera's (`Camera::new`).
///
/// That includes the `world_up` choice near the poles. A mismatch scores a differently rolled
/// frame, most visibly at steep tilt.
fn assert_bases_match(yaw: f32, pitch: f32) {
    let camera = Camera::new(yaw, pitch, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let (forward, right, up) = camera_view_basis(yaw, pitch);

    let eps = 1e-4;
    assert!(
        (camera.forward - forward).length() < eps,
        "forward mismatch at yaw={yaw}, pitch={pitch}: camera={:?} metrics={:?}",
        camera.forward,
        forward
    );
    assert!(
        (camera.right - right).length() < eps,
        "right mismatch at yaw={yaw}, pitch={pitch}: camera={:?} metrics={:?}",
        camera.right,
        right
    );
    assert!(
        (camera.up - up).length() < eps,
        "up mismatch at yaw={yaw}, pitch={pitch}: camera={:?} metrics={:?}",
        camera.up,
        up
    );
}

#[test]
fn metrics_camera_basis_matches_render_camera_at_shallow_and_typical_angles() {
    for &yaw in &[0.0f32, 0.6, 1.5, -1.2] {
        assert_bases_match(yaw, 0.0);
        assert_bases_match(yaw, 45f32.to_radians());
    }
}

#[test]
fn metrics_camera_basis_matches_render_camera_near_the_pole() {
    // The profile sweeps reach 90 deg, so both the steep case and the exact pole must agree
    // between the metrics basis and the render camera.
    for &yaw in &[0.0f32, 0.6, 2.1] {
        assert_bases_match(yaw, 85f32.to_radians());
        assert_bases_match(yaw, 90f32.to_radians());
        assert_bases_match(yaw, -90f32.to_radians());
    }
}

#[test]
fn metrics_camera_basis_matches_render_camera_past_the_pole() {
    // Past +/-90 deg of pitch the render camera flips `world_up` so the image does not
    // mirror; the metrics basis must follow.
    for &yaw in &[0.0f32, 0.6, 2.1] {
        assert_bases_match(yaw, 100f32.to_radians());
        assert_bases_match(yaw, 135f32.to_radians());
        assert_bases_match(yaw, -110f32.to_radians());
    }
}

#[test]
fn metrics_camera_basis_right_up_forward_are_orthonormal() {
    // The shared basis helper must return an orthonormal set on every `world_up` branch.
    for &pitch_deg in &[0.0f32, 5.0, 45.0, 85.0, 90.0] {
        let (forward, right, up) = camera_view_basis(0.3, pitch_deg.to_radians());
        assert!((forward.length() - 1.0).abs() < 1e-4);
        assert!((right.length() - 1.0).abs() < 1e-4);
        assert!((up.length() - 1.0).abs() < 1e-4);
        assert!(forward.dot(right).abs() < 1e-3);
        assert!(forward.dot(up).abs() < 1e-3);
        assert!(right.dot(up).abs() < 1e-3);
    }
}

/// A lit tray under the stone (`with_backdrop`) keeps every figure finite and no share or index
/// negative, on an isotropic and on an anisotropic stone; the shares of the face and the
/// Scintillation stay within 0 to 100.
#[test]
fn every_metric_is_finite_and_in_range_under_a_lit_tray() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let tray = LightingPreset::RingLights
        .studio(1.0, 0.85, 0.95)
        .with_backdrop(BACKDROP_GREY);
    let quartz = GemMaterial::by_name("Quartz").expect("a built-in material");
    for material in [GemMaterial::diamond(), quartz] {
        for (yaw, pitch) in [(0.0, 1.4), (0.0, 0.45), (0.6, 0.9), (0.8, 0.05)] {
            let m = evaluate_gem_optical_metrics(&planes, &material, yaw, pitch, tray);
            let label = format!("{} at yaw {yaw} pitch {pitch}", material.name);
            assert!(m.measured, "{label}");
            for (name, value) in [
                ("windowing_pct", m.windowing_pct),
                ("extinction_pct", m.extinction_pct),
                ("scintillation_pct", m.scintillation_pct),
            ] {
                assert!((0.0..=100.0).contains(&value), "{label}: {name} {value}");
            }
            for (name, value) in [
                ("brilliance_pct", m.brilliance_pct),
                ("fire_index", m.fire_index),
                ("doubling_arcmin", m.doubling_arcmin),
            ] {
                assert!(value.is_finite() && value >= 0.0, "{label}: {name} {value}");
            }
            assert!(m.fire_index < 1000.0, "{label}: fire_index {}", m.fire_index);
        }
    }
}

/// The lighting preset is part of what the figures describe: the ring lights and the light tent
/// light one stone from other sources, so at some pose they return other amounts of light.
#[test]
fn another_lighting_preset_changes_the_brilliance() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let diamond = GemMaterial::diamond();
    let poses = [(0.0, 1.4), (0.0, 0.45), (0.6, 0.9), (0.8, 0.05)];
    let differs = poses.into_iter().any(|(yaw, pitch)| {
        let [ring, tent] = [LightingPreset::RingLights, LightingPreset::LightTent].map(|preset| {
            let environment = preset.studio(1.0, 0.85, 0.95);
            evaluate_gem_optical_metrics(&planes, &diamond, yaw, pitch, environment).brilliance_pct
        });
        ring.to_bits() != tent.to_bits()
    });
    assert!(differs, "Brilliance never followed the lighting preset");
}

/// [`TILT_ANGLES_DEG`] has 181 points in exact 1 degree steps over `-90..=90`, with the
/// shared table-up point (tilt 0, pitch 90) at the midpoint. No raytracing is involved.
#[test]
fn tilt_angles_deg_spans_the_full_axis_in_exact_one_degree_steps() {
    assert_eq!(TILT_ANGLES_DEG.len(), 181);
    assert_eq!(TILT_ANGLES_DEG[0], -90.0);
    assert_eq!(TILT_ANGLES_DEG[90], 0.0);
    assert_eq!(TILT_ANGLES_DEG[180], 90.0);
    for i in 0..180 {
        assert_eq!(
            TILT_ANGLES_DEG[i + 1] - TILT_ANGLES_DEG[i],
            1.0,
            "step between index {i} and {} must be exactly 1 degree",
            i + 1
        );
    }
}

/// Every shared angle agrees with the 181-point Standard sweep on both signed halves.
#[test]
fn full_axis_profile_agrees_with_the_five_degree_sweep_at_every_shared_angle() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let azimuth_deg = 45.0_f32;

    let full = evaluate_full_axis_profile_at_azimuth(&planes, &material, azimuth_deg);
    let at_yaw = |azimuth: f32| {
        evaluate_angular_profile_at_azimuth(
            &planes,
            &material,
            azimuth.to_radians(),
            canonical_environment(),
        )
    };
    let positive = at_yaw(azimuth_deg);
    let negative = at_yaw(azimuth_deg + 180.0);
    let full_entry = |index: usize| {
        [full.0[index], full.1[index], full.2[index]].map(f32::to_bits)
    };

    for slot in 0..18 {
        let elevation = 5 * slot;
        assert_eq!(
            full_entry(180 - elevation),
            compact_entry(&positive, slot),
            "positive half at elevation {elevation} degrees"
        );
        assert_eq!(
            full_entry(elevation),
            compact_entry(&negative, slot),
            "negative half at elevation {elevation} degrees"
        );
    }

    let pole = full_entry(90);
    assert_eq!(compact_entry(&positive, 18), pole);
    assert_eq!(compact_entry(&negative, 18), pole);
    for azimuth in PROFILE_AZIMUTHS_DEG {
        let profile = at_yaw(azimuth);
        assert_eq!(
            compact_entry(&profile, 18),
            pole,
            "canonical pole at azimuth {azimuth} degrees"
        );
        assert_ne!(
            compact_entry(&profile, 17),
            pole,
            "preceding sample at azimuth {azimuth} degrees"
        );
    }
}

fn compact_entry(curves: &([f32; 19], [f32; 19], [f32; 19]), slot: usize) -> [u32; 3] {
    [curves.0[slot], curves.1[slot], curves.2[slot]].map(f32::to_bits)
}

/// Every sample of the full-axis sweep lies in `0..=100`. This is only a floor: an unfilled
/// `0.0` slot passes it; the sweep's own test holds all 181 entries of one azimuth against
/// their poses.
#[test]
fn full_axis_profile_values_are_in_range_for_every_axis() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let diamond = GemMaterial::diamond();

    for &azimuth_deg in &PROFILE_AZIMUTHS_DEG {
        let (b, e, w) = evaluate_full_axis_profile_at_azimuth(&planes, &diamond, azimuth_deg);
        assert_eq!(b.len(), 181);
        assert_eq!(e.len(), 181);
        assert_eq!(w.len(), 181);
        for i in 0..181 {
            assert!(
                (0.0..=100.0).contains(&b[i]),
                "brilliance[{i}] = {} out of range",
                b[i]
            );
            assert!(
                (0.0..=100.0).contains(&e[i]),
                "extinction[{i}] = {} out of range",
                e[i]
            );
            assert!(
                (0.0..=100.0).contains(&w[i]),
                "windowing[{i}] = {} out of range",
                w[i]
            );
        }
    }
}
