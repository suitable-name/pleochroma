//! The sky axis of the lighting description: which lightings it turns, what keeps it and
//! which lookups read it.

use glam::{Mat3, Quat, Vec3};

use super::{
    EnvironmentSource, LightingPreset, StudioLights, TrayMirror, TrayShadowKey, TrayShadowMap,
    d65_relative_spectral_power, rig::aset_zone_amplitudes_about, sample_environment_channel,
    sample_environment_channels, sample_environment_channels_at,
    sample_environment_channels_at_with_bases,
};
use crate::{
    optics::raytracer::Camera,
    renderer::env_map::{EnvironmentMap, SpectralBasis},
};

/// A unit direction with three different components, `(2, 3, 6) / 7` (`4 + 9 + 36 = 49`).
const FORWARD: Vec3 = Vec3::new(2.0 / 7.0, 3.0 / 7.0, 6.0 / 7.0);
/// The zenith a camera looking along [`FORWARD`] turns the viewer lightings to.
const TURNED: Vec3 = Vec3::new(-2.0 / 7.0, -3.0 / 7.0, -6.0 / 7.0);

/// Only the grading tray and the contrast view turn. Fails if `for_viewer` or
/// `stays_with_viewer` covers another lighting or misses one of the two, if the sign of the
/// axis is wrong, or if a second call adds to the first turn instead of replacing it.
#[test]
fn for_viewer_turns_only_the_two_viewer_lightings() {
    let mut turned = 0;
    for preset in LightingPreset::ALL {
        let viewer = matches!(preset, LightingPreset::IsoHemisphere | LightingPreset::Aset);
        assert_eq!(preset.stays_with_viewer(), viewer, "{preset:?}");
        let table_up = preset.studio(1.0, 0.85, 0.95);
        assert_eq!(table_up.sky_axis(), Vec3::Y, "{preset:?}");
        let seen = table_up.for_viewer(FORWARD);
        let expected = if viewer { TURNED } else { Vec3::Y };
        assert_eq!(seen.sky_axis(), expected, "{preset:?}");
        assert_eq!(seen.for_viewer(FORWARD).sky_axis(), expected, "{preset:?}");
        // Another camera: its own axis, whatever the description carried before.
        let other = if viewer { Vec3::NEG_X } else { Vec3::Y };
        assert_eq!(seen.for_viewer(Vec3::X).sky_axis(), other, "{preset:?}");
        turned += usize::from(seen.sky_axis() != Vec3::Y);
    }
    assert_eq!(turned, 2);

    let map = EnvironmentMap::uniform(4, 2, [1.0, 1.0, 1.0]);
    let panorama = EnvironmentSource::hdr(&map).for_viewer(FORWARD);
    assert_eq!(panorama.sky_axis(), Vec3::Y);
    assert!(panorama.hdr_map().is_some());
}

/// A pan moves the eye and leaves the viewing direction, so it leaves the axis. Fails if
/// the axis is taken from the direction to the eye's position. The expected axis is the orbit's
/// own definition: the eye sits along `(cos p sin y, sin p, cos p cos y)` from the stone.
#[test]
fn for_viewer_ignores_a_pan() {
    let (yaw, pitch) = (0.35_f32, 0.28_f32);
    let camera = || Camera::new(yaw, pitch, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let still = camera();
    let panned = camera().with_pan([0.4, -0.3]);
    let rolled = camera().with_roll(0.7).with_pan([-0.2, 0.5]);
    assert!(
        (panned.origin - still.origin).length() > 0.1,
        "premise: the pan moved the eye"
    );
    let eye = Vec3::new(
        pitch.cos() * yaw.sin(),
        pitch.sin(),
        pitch.cos() * yaw.cos(),
    );
    let tray = LightingPreset::IsoHemisphere.studio(1.0, 0.4, 0.35);
    let axis = tray.for_viewer(still.forward).sky_axis();
    assert!((axis - eye).length() < 1e-6, "{axis} against {eye}");
    for moved in [&panned, &rolled] {
        let seen = tray.for_viewer(moved.forward).sky_axis();
        assert_eq!(seen.to_array(), axis.to_array());
    }
}

/// Every builder rebuilds the `Studio` variant and keeps the axis. Fails if one of them
/// puts `+Y` (or anything else) in the field's place. The builder's own value is checked too,
/// so a builder that returns its input unchanged does not pass.
#[test]
fn every_builder_keeps_the_axis() {
    let turned = LightingPreset::IsoHemisphere
        .studio(1.0, 0.4, 0.35)
        .for_viewer(FORWARD)
        .with_backdrop(0.25);
    assert_eq!(turned.sky_axis(), TURNED);

    let shadow = turned.with_tray_shadow(None);
    assert_eq!(shadow.sky_axis(), TURNED);

    let mirror = TrayMirror::new(-1.0, 0.04).expect("a valid mirror");
    let mirrored = turned.with_tray_mirror(Some(mirror));
    // The grading tray reads no mirror, so the builder's work is read from the field itself.
    assert!(matches!(
        mirrored,
        EnvironmentSource::Studio {
            tray_mirror: Some(kept),
            ..
        } if kept == mirror
    ));
    assert_eq!(mirrored.sky_axis(), TURNED);

    let head = turned.with_head_shadow(20.0);
    assert_eq!(head.head_shadow_deg().to_bits(), 20.0_f32.to_bits());
    assert_eq!(head.sky_axis(), TURNED);

    let glare = turned.with_surface_glare(0.5);
    assert_eq!(glare.surface_glare().to_bits(), 0.5_f32.to_bits());
    assert_eq!(glare.sky_axis(), TURNED);

    let rotation = crate::renderer::env_map::EnvRotation::IDENTITY;
    assert_eq!(turned.with_hdr_rotation(rotation).sky_axis(), TURNED);
}

/// `environment` with `axis` written into its sky axis, also for a lighting that
/// `for_viewer` leaves alone.
fn about(mut environment: EnvironmentSource<'_>, axis: Vec3) -> EnvironmentSource<'_> {
    if let EnvironmentSource::Studio {
        ref mut sky_axis, ..
    } = environment
    {
        *sky_axis = axis;
    }
    environment
}

/// The radiance of `environment` along `dir` seen by `observer`, through the frame's lookup.
fn seen(environment: EnvironmentSource<'_>, dir: Vec3, lambda: f32, observer: Vec3) -> f32 {
    let lights = environment.studio_lights();
    sample_environment_channel(environment, dir, lambda, lights.as_ref(), observer)
}

/// The unit direction of height `y` in the `x`-`y` plane.
fn at_height(y: f32) -> Vec3 {
    Vec3::new(y.mul_add(-y, 1.0).max(0.0).sqrt(), y, 0.0)
}

/// `count` directions spread over the whole sphere (a Fibonacci spiral).
fn sphere(count: u16) -> Vec<Vec3> {
    let golden_angle = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    (0..count)
        .map(|i| {
            let y = 1.0 - 2.0 * (f32::from(i) + 0.5) / f32::from(count);
            let flat = at_height(y).x;
            let (sin, cos) = (f32::from(i) * golden_angle).sin_cos();
            Vec3::new(flat * cos, y, flat * sin)
        })
        .collect()
}

/// `t^2 (3 - 2 t)`, `t` the position of `x` between `from` and `to`, clamped to `0..=1`.
fn ramp(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (-2.0_f32).mul_add(t, 3.0)
}

/// The grading tray's radiance with its zenith at `+Y`, written out on `d.y`: the horizon
/// blends over `-0.05..0.05` and the head cone between the cosines of 18 and 14 degrees.
fn tray_over_the_table(dir: Vec3, observer: Vec3, tray: f32, exposure: f32, lambda: f32) -> f32 {
    let d = dir.normalize();
    let horizon = ramp(-0.05, 0.05, d.y);
    let visible = 1.0 - ramp(0.951_056_5, 0.970_295_7, d.dot(observer));
    let factor = if tray > 0.0 {
        ((1.0 - horizon) * visible).mul_add(tray, horizon * visible)
    } else {
        horizon * visible
    };
    factor * (LightingPreset::IsoHemisphere.spectral_power(lambda) * exposure)
}

/// The contrast view's radiance with its zenith at `+Y`, written out on `d.y`: green to 45
/// degrees, red to 75, blue above, each a 20 nm line, and the neutral tray below.
fn contrast_over_the_table(dir: Vec3, tray: f32, exposure: f32, lambda: f32) -> f32 {
    let d = dir.normalize();
    let horizon = ramp(-0.05, 0.05, d.y);
    let s45 = ramp(0.687_106_8, 0.727_106_8, d.y);
    let s75 = ramp(0.945_925_8, 0.985_925_8, d.y);
    let band = |centre: f32| {
        let z = (lambda - centre) / 8.493_218;
        (-0.5 * z * z).exp()
    };
    let red = (((s45 * (1.0 - s75)) * horizon) * band(610.0)) * 8.0;
    let green = (((1.0 - s45) * horizon) * band(540.0)) * 5.0;
    let blue = ((s75 * horizon) * band(460.0)) * 16.0;
    let zones = ((red + green) + blue) * exposure;
    let ground = if tray > 0.0 {
        (1.0 - horizon) * tray
    } else {
        0.0
    };
    if ground > 0.0 {
        (ground * d65_relative_spectral_power(lambda)).mul_add(exposure, zones)
    } else {
        zones
    }
}

/// 200 directions: the poles, the horizon with both signs of zero, both sides of the horizon
/// blend and of the two zone edges, the eye direction, the head cone's edge and a spiral.
fn pinned_directions(observer: Vec3) -> Vec<Vec3> {
    let mut directions = vec![
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::new(0.6, 0.0, 0.8),
        Vec3::new(0.6, -0.0, 0.8),
        Vec3::new(-0.6, 0.0, -0.8),
        Vec3::new(-0.0, -0.0, 1.0),
        observer,
        // 16 degrees from the eye: inside the cone's soft edge.
        Quat::from_axis_angle(observer.any_orthonormal_vector(), 16.0_f32.to_radians()) * observer,
    ];
    directions.extend(
        [
            0.02,
            -0.02,
            0.05,
            -0.05,
            0.687_106_8,
            std::f32::consts::FRAC_1_SQRT_2,
            0.727_106_8,
            0.945_925_8,
            0.965_925_8,
            0.985_925_8,
        ]
        .map(at_height),
    );
    directions.extend(sphere(182));
    assert_eq!(directions.len(), 200);
    directions
}

/// With the axis over the table both viewer lightings give the radiance of the formulas
/// on `d.y`, bit for bit, with and without a tray and a head. Fails if reading the axis moves
/// one bit of a table-up picture.
#[test]
fn the_default_axis_keeps_todays_bits() {
    let observer = Vec3::new(0.3, 0.8, 0.5).normalize();
    let directions = pinned_directions(observer);
    let in_cone_edge = directions
        .iter()
        .map(|d| ramp(0.951_056_5, 0.970_295_7, d.normalize().dot(observer)))
        .filter(|&shade| shade > 0.0 && shade < 1.0)
        .count();
    assert!(in_cone_edge > 0, "premise: the head's soft edge is sampled");
    let exposure = 1.3;
    for tray in [0.0, 0.4] {
        for eye in [Vec3::ZERO, observer] {
            let grading = LightingPreset::IsoHemisphere
                .studio(exposure, 0.4, 0.35)
                .with_backdrop(tray);
            let contrast = LightingPreset::Aset
                .studio(exposure, 0.4, 0.35)
                .with_backdrop(tray);
            for &dir in &directions {
                for lambda in [460.0, 500.0, 540.0, 610.0] {
                    assert_eq!(
                        seen(grading, dir, lambda, eye).to_bits(),
                        tray_over_the_table(dir, eye, tray, exposure, lambda).to_bits(),
                        "grading tray {dir} {lambda} tray {tray} eye {eye}"
                    );
                    assert_eq!(
                        seen(contrast, dir, lambda, eye).to_bits(),
                        contrast_over_the_table(dir, tray, exposure, lambda).to_bits(),
                        "contrast view {dir} {lambda} tray {tray} eye {eye}"
                    );
                }
            }
        }
    }
}

/// With the zenith along `+X` both lightings follow it. Fails if a lookup still reads
/// the height on `+Y`: every row then gives the table-up value beside it.
#[test]
fn a_turned_axis_turns_the_dome() {
    let close = |got: f32, want: f32, what: &str| {
        assert!((got - want).abs() < 1e-4, "{what}: {got} against {want}");
    };
    let full = LightingPreset::IsoHemisphere.spectral_power(560.0);
    let plain = LightingPreset::IsoHemisphere.studio(1.0, 0.4, 0.35);
    let turned = plain.for_viewer(Vec3::NEG_X);
    // The new zenith, the new nadir and `+Y`, which is now on the horizon (blend one half).
    for (dir, over_table, about_x) in [
        (Vec3::X, 0.5, 1.0),
        (Vec3::NEG_X, 0.5, 0.0),
        (Vec3::Y, 1.0, 0.5),
    ] {
        close(
            seen(plain, dir, 560.0, Vec3::ZERO),
            over_table * full,
            "table up",
        );
        close(
            seen(turned, dir, 560.0, Vec3::ZERO),
            about_x * full,
            "turned",
        );
    }
    // With a tray of 0.4: the tray under the turned dome, half of each on its horizon.
    let lit = turned.with_backdrop(0.4);
    close(
        seen(lit, Vec3::NEG_X, 560.0, Vec3::ZERO),
        0.4 * full,
        "tray",
    );
    close(seen(lit, Vec3::Y, 560.0, Vec3::ZERO), 0.7 * full, "horizon");
    // The head stays around the eye, wherever the zenith is.
    close(seen(turned, Vec3::X, 560.0, Vec3::X), 0.0, "head");

    // Contrast view: elevation `e` above the horizon of `+X`, at the line of its zone.
    let contrast = LightingPreset::Aset.studio(1.0, 0.4, 0.35);
    let turned = contrast.for_viewer(Vec3::NEG_X);
    for (elevation, lambda, gain) in [
        (60.0_f32, 610.0, 8.0),
        (20.0, 540.0, 5.0),
        (85.0, 460.0, 16.0),
        (-10.0, 540.0, 0.0),
    ] {
        let (sin, cos) = elevation.to_radians().sin_cos();
        let dir = Vec3::new(sin, cos, 0.0);
        close(seen(turned, dir, lambda, Vec3::ZERO), gain, "turned zone");
    }
    // 60 degrees about `+X` is 30 degrees about `+Y`: green there, no red line.
    let (sin, cos) = 60.0_f32.to_radians().sin_cos();
    let stale = seen(contrast, Vec3::new(sin, cos, 0.0), 610.0, Vec3::ZERO);
    close(stale, 0.0, "table up");
}

/// Every other lighting, and an HDR map, give the same bits for two axes. Fails if one
/// of their lookups reads the axis. The two viewer lightings are the control.
#[test]
fn only_the_two_viewer_lightings_read_the_axis() {
    let observer = Vec3::new(0.3, 0.8, 0.5).normalize();
    let tilted = Vec3::new(-2.0 / 7.0, -3.0 / 7.0, -6.0 / 7.0);
    let directions = sphere(200);
    let mut unmoved = 0;
    for preset in LightingPreset::ALL {
        let plain = preset.studio(1.2, 0.84, 1.2).with_backdrop(0.4);
        let turned = about(plain, tilted);
        let changed = directions
            .iter()
            .flat_map(|&dir| [460.0, 540.0, 610.0].map(|lambda| (dir, lambda)))
            .filter(|&(dir, lambda)| {
                seen(plain, dir, lambda, observer).to_bits()
                    != seen(turned, dir, lambda, observer).to_bits()
            })
            .count();
        if preset.stays_with_viewer() {
            assert!(changed > 0, "{preset:?} reads the axis");
        } else {
            assert_eq!(changed, 0, "{preset:?}");
            unmoved += 1;
        }
    }
    assert_eq!(unmoved, 13);

    let map = EnvironmentMap::uniform(4, 2, [1.0, 0.5, 0.25]);
    let plain = EnvironmentSource::hdr(&map);
    let turned = plain.for_viewer(tilted);
    for &dir in &directions {
        assert_eq!(
            seen(plain, dir, 540.0, observer).to_bits(),
            seen(turned, dir, 540.0, observer).to_bits()
        );
    }
}

/// About any axis each zone is full inside its limits, half at its edges, and the four
/// amplitudes sum to 1. Fails if one of the three edges is still measured from `+Y`.
#[test]
fn the_zone_amplitudes_about_an_axis_sum_to_one() {
    // The axis, and a unit direction across it.
    let axis = Vec3::new(0.6, 0.8, 0.0);
    let across = Vec3::new(0.8, -0.6, 0.0);
    for (elevation, expected) in [
        (60.0_f32, [1.0, 0.0, 0.0, 0.0]),
        (20.0, [0.0, 1.0, 0.0, 0.0]),
        (85.0, [0.0, 0.0, 1.0, 0.0]),
        (90.0, [0.0, 0.0, 1.0, 0.0]),
        (-10.0, [0.0, 0.0, 0.0, 1.0]),
        (-90.0, [0.0, 0.0, 0.0, 1.0]),
        (45.0, [0.5, 0.5, 0.0, 0.0]),
        (75.0, [0.5, 0.0, 0.5, 0.0]),
        (0.0, [0.0, 0.5, 0.0, 0.5]),
    ] {
        let (sin, cos) = elevation.to_radians().sin_cos();
        let got = aset_zone_amplitudes_about(axis * sin + across * cos, axis);
        for (a, b) in got.into_iter().zip(expected) {
            assert!((a - b).abs() < 1e-4, "{elevation}: {got:?}");
        }
    }
    let skies = [
        Vec3::Y,
        axis,
        -axis,
        Vec3::new(2.0 / 7.0, 3.0 / 7.0, 6.0 / 7.0),
    ];
    for axis in skies {
        for dir in sphere(2_000) {
            let sum: f32 = aset_zone_amplitudes_about(dir, axis).into_iter().sum();
            assert!((sum - 1.0).abs() < 1e-6, "{dir} about {axis}: {sum}");
        }
    }
}

/// Ten rotations: five signed permutations of the axes and five others.
fn rotations() -> [Mat3; 10] {
    let turn =
        |axis: Vec3, angle: f32| Mat3::from_quat(Quat::from_axis_angle(axis.normalize(), angle));
    [
        Mat3::from_cols(Vec3::Y, Vec3::Z, Vec3::X),
        Mat3::from_cols(Vec3::Z, Vec3::X, Vec3::Y),
        Mat3::from_cols(Vec3::X, Vec3::NEG_Y, Vec3::NEG_Z),
        Mat3::from_cols(Vec3::Y, Vec3::NEG_X, Vec3::Z),
        Mat3::from_cols(Vec3::NEG_X, Vec3::Z, Vec3::Y),
        turn(Vec3::new(1.0, 2.0, 3.0), 0.7),
        turn(Vec3::new(-2.0, 1.0, 0.5), 1.9),
        turn(Vec3::X, 2.6),
        turn(Vec3::ONE, 4.0),
        turn(Vec3::new(0.3, -0.9, 0.2), 5.5),
    ]
}

/// Direction, zenith and eye rotated together give the unturned channels. Fails if the
/// probe of the several-wavelength lookup is built without the description's axis.
///
/// The 50 directions stay clear of every blend (horizon, zone edges, head cone), where a
/// rounding of the rotation would be magnified past the tolerance.
#[test]
fn the_lookup_over_several_wavelengths_reads_the_axis() {
    let lambdas = [420.0, 460.0, 500.0, 540.0, 560.0, 610.0, 650.0, 700.0];
    let directions: Vec<Vec3> = [-0.8, -0.4, -0.2, 0.2, 0.4, 0.55, 0.8, 0.85, 0.995, 0.998]
        .into_iter()
        .flat_map(|y| {
            (0..5_u8).map(move |k| {
                let flat = at_height(y).x;
                let (sin, cos) = (f32::from(k) * 72.0).to_radians().sin_cos();
                Vec3::new(flat * cos, y, flat * sin)
            })
        })
        .collect();
    assert_eq!(directions.len(), 50);
    let observer = at_height(0.8);
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        let plain = preset.studio(1.2, 0.84, 1.2).with_backdrop(0.4);
        let lights = plain.studio_lights();
        let mut stale = 0;
        for rotation in rotations() {
            let turned = plain.for_viewer(-(rotation * Vec3::Y));
            for &dir in &directions {
                let channels = |environment, dir, eye| {
                    sample_environment_channels(environment, dir, &lambdas, lights.as_ref(), eye)
                };
                let want = channels(plain, dir, observer);
                let got = channels(turned, rotation * dir, rotation * observer);
                for (a, b) in got.into_iter().zip(want) {
                    assert!((a - b).abs() <= 1e-6, "{preset:?} {dir}: {got:?} {want:?}");
                }
                let unread = channels(plain, rotation * dir, rotation * observer);
                stale += usize::from(unread.into_iter().zip(want).any(|(a, b)| a != b));
            }
        }
        assert!(stale > 0, "{preset:?}: a +Y lookup would pass");
    }
}

/// A ray that lands inside an attached shadow map reads the sky about the axis
/// in both origin-aware lookups, and the map shades nothing under the grading tray. Fails if a
/// lookup drops the axis (the first turned ray then reads the tray, not the sky) or reads the
/// map (the tray of 0.8 then reads 0.4).
#[test]
fn a_landing_ray_reads_the_axis() {
    let map = TrayShadowMap::from_parts(
        -0.9,
        [0.0; 2],
        3.0,
        1,
        vec![0.5; 20],
        vec![[0.5; 3]],
        TrayShadowKey(1),
    );
    let lambdas: [f32; 8] = [420.0, 460.0, 500.0, 540.0, 560.0, 610.0, 650.0, 700.0];
    let bases = lambdas.map(SpectralBasis::at);
    let plain = LightingPreset::IsoHemisphere
        .studio(1.0, 0.4, 0.35)
        .with_backdrop(0.8)
        .with_tray_shadow(Some(&map));
    let turned = plain.for_viewer(Vec3::NEG_X);
    let lights = plain.studio_lights();
    // Both rays go down. About `+X` the first is in the sky (height 0.6) and the second below
    // the horizon (-0.6), where it reads the unshaded tray of 0.8.
    for (dir, about_x) in [
        (Vec3::new(0.6, -0.8, 0.0), 1.0),
        (Vec3::new(-0.6, -0.8, 0.0), 0.8),
    ] {
        assert!(
            map.factors_for(Vec3::ZERO, dir, &lambdas).is_some(),
            "lands"
        );
        for (environment, factor) in [(plain, 0.8), (turned, about_x)] {
            let one_shot = sample_environment_channels_at(
                environment,
                Vec3::ZERO,
                dir,
                &lambdas,
                lights.as_ref(),
                Vec3::ZERO,
            );
            let carried = sample_environment_channels_at_with_bases(
                environment,
                Vec3::ZERO,
                dir,
                &lambdas,
                &bases,
                lights.as_ref(),
                Vec3::ZERO,
            );
            for (k, &lambda) in lambdas.iter().enumerate() {
                let want = factor * LightingPreset::IsoHemisphere.spectral_power(lambda);
                for got in [one_shot[k], carried[k]] {
                    assert!(
                        (got - want).abs() < 1e-5,
                        "{dir} {lambda}: {got} against {want}"
                    );
                }
            }
        }
    }
}

/// The values the readers of [`StudioLights`] return, as bits.
fn light_bits(lights: &StudioLights) -> (Vec<u32>, [u32; 2]) {
    let rig = lights.rig();
    let mut bits: Vec<u32> = [rig.key_dir, rig.fill_dir]
        .iter()
        .chain(&rig.ring_dirs)
        .flat_map(Vec3::to_array)
        .map(f32::to_bits)
        .collect();
    bits.push(rig.sin_light_pitch.to_bits());
    (bits, lights.head_shadow().map(f32::to_bits))
}

/// The lights of a frame do not depend on the axis, so no loop rebuilds them because a
/// camera turned. Fails if the axis enters the rig, the head pair or `is_for`. The control is
/// another light yaw, which must give other lights.
#[test]
fn the_lights_do_not_depend_on_the_axis() {
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        let table_up = preset.studio(1.0, 0.85, 0.95);
        let turned = table_up.for_viewer(FORWARD);
        assert_eq!(turned.sky_axis(), TURNED, "premise: {preset:?} turned");
        let plain = table_up.studio_lights().expect("a studio lighting");
        let seen = turned.studio_lights().expect("a studio lighting");
        assert_eq!(light_bits(&plain), light_bits(&seen), "{preset:?}");
        assert!(plain.is_for(&turned), "{preset:?}");
        assert!(seen.is_for(&table_up), "{preset:?}");

        let other = preset.studio(1.0, 1.85, 0.95).for_viewer(FORWARD);
        let moved = other.studio_lights().expect("a studio lighting");
        assert_ne!(light_bits(&plain), light_bits(&moved), "{preset:?}");
        assert!(!plain.is_for(&other), "{preset:?}");
    }
}
