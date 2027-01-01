//! Tests for the illuminants and light models of the raytracer environment.
//!
//! They cover the illuminant spectral-power curves, the preset label/index round trip, the lit
//! models' observer head shadow, the light tent variants, the sun and the ASET view, and the
//! studio rig's golden-bits regression pin.

use super::*;

/// Pins [`d65_relative_spectral_power`] against the tabulated CIE D65 values
/// directly, and against a genuine Planckian 6500K curve to confirm this is not
/// just a blackbody -- D65's real, measured blue-green irregularity
/// means the two must disagree at some wavelengths.
#[test]
fn d65_relative_spectral_power_matches_the_cie_table_at_450_and_550nm() {
    // Exact table entries, normalized by /100.0 (560nm's entry) like the function
    // under test does.
    let expected_450 = 117.008 / 100.0;
    let expected_550 = 104.046 / 100.0;

    let got_450 = d65_relative_spectral_power(450.0);
    let got_550 = d65_relative_spectral_power(550.0);
    assert!(
        (got_450 - expected_450).abs() < 1e-4,
        "450nm: got {got_450}, expected {expected_450} from the CIE D65 table"
    );
    assert!(
        (got_550 - expected_550).abs() < 1e-4,
        "550nm: got {got_550}, expected {expected_550} from the CIE D65 table"
    );

    // The real CIE table has 450nm's power exceeding 550nm's (a measured
    // irregularity, not something a smooth blackbody curve produces at 6500K).
    assert!(
        got_450 > got_550,
        "D65's real spectrum has more relative power at 450nm than 550nm; \
         got 450nm={got_450}, 550nm={got_550}"
    );

    // Distinguishes this from a plain 6500K Planckian: a genuine blackbody curve
    // is smooth (450nm/380nm ratio close to 1, both on the same gently-rising
    // Wien tail), while the real D65 table rises much more steeply there.
    let d65_ratio = d65_relative_spectral_power(450.0) / d65_relative_spectral_power(380.0);
    let blackbody_ratio = blackbody_spectrum(450.0, 6500.0) / blackbody_spectrum(380.0, 6500.0);
    assert!(
        d65_ratio > blackbody_ratio * 1.5,
        "test premise: the real D65 table's 450nm/380nm rise ({d65_ratio:.3}) must \
         be much steeper than a smooth 6500K Planckian's ({blackbody_ratio:.3}), \
         so the Daylight preset is the D65 table, not a relabelled blackbody"
    );
}

/// `sample_studio_environment`'s Daylight preset must route through the D65 table,
/// not `blackbody_spectrum` -- exercised end to end through the full lighting-rig
/// function, not just the standalone table lookup above.
#[test]
fn daylight_preset_studio_environment_uses_the_d65_table_not_a_blackbody() {
    // Straight down from above (`Vec3::Y`) misses every directional light term
    // (key/fill/ring all `.max(0.0)`-clamped dot products that can legitimately
    // land at/near zero here), leaving only the ambient backdrop term -- which is
    // exactly `bg_val * spec_power`, isolating `spec_power` cleanly.
    let dir = Vec3::new(0.0, -1.0, 0.0);
    let exposure = 1.0;

    let daylight_450 =
        sample_studio_environment(dir, 450.0, LightingPreset::Daylight, exposure, 0.0, 0.0);
    let daylight_550 =
        sample_studio_environment(dir, 550.0, LightingPreset::Daylight, exposure, 0.0, 0.0);
    // A genuine Planckian 6500K curve has 450nm < 550nm (see the standalone table
    // test above); the real D65 table has the opposite ordering. If this preset
    // were still silently using `blackbody_spectrum`, this assertion would fail.
    assert!(
        daylight_450 > daylight_550,
        "Daylight preset must reflect D65's own 450nm > 550nm ordering end to \
         end, got 450nm={daylight_450}, 550nm={daylight_550}"
    );
}

#[test]
fn label_and_index_round_trip_for_every_preset() {
    for (pos, &p) in LightingPreset::ALL.iter().enumerate() {
        assert_eq!(LightingPreset::from_label(p.label()), p);
        assert_eq!(LightingPreset::from_index(p.index()), p);
        assert_eq!(
            p.index(),
            i32::try_from(pos).expect("the preset count fits i32")
        );
    }
}

#[test]
fn iso_hemisphere_is_one_above_and_zero_below() {
    let val_up =
        sample_studio_environment(Vec3::Y, 550.0, LightingPreset::IsoHemisphere, 1.0, 0.0, 0.0);
    let expected = d65_relative_spectral_power(550.0);
    assert!(
        (val_up - expected).abs() < 1e-4,
        "up direction should match d65_relative_spectral_power(550): got {val_up}, expected {expected}"
    );

    let val_down = sample_studio_environment(
        -Vec3::Y,
        550.0,
        LightingPreset::IsoHemisphere,
        1.0,
        0.0,
        0.0,
    );
    assert_eq!(val_down, 0.0, "down direction should be 0");
}

/// The `Studio` arm ignores the observer; the lit models go fully dark exactly at
/// the eye direction and are untouched 20 degrees away from it.
#[test]
fn observer_head_shadow_darkens_only_the_lit_models() {
    let observer = Vec3::new(0.2, 0.9, -0.3).normalize();
    // 20 degrees away from the observer, outside the 18 degree cone.
    let perp = observer.cross(Vec3::X).normalize();
    let (sin_a, cos_a) = 20.0f32.to_radians().sin_cos();
    let outside = observer.mul_add(Vec3::splat(cos_a), perp * sin_a);

    let ring_with = sample_studio_environment_observed(
        observer,
        560.0,
        LightingPreset::RingLights,
        1.0,
        0.4,
        0.35,
        observer,
    );
    let ring_without =
        sample_studio_environment(observer, 560.0, LightingPreset::RingLights, 1.0, 0.4, 0.35);
    assert_eq!(
        ring_with.to_bits(),
        ring_without.to_bits(),
        "the studio rig must ignore the observer"
    );

    for preset in [
        LightingPreset::IsoHemisphere,
        LightingPreset::LightTent,
        LightingPreset::DaylightDome,
    ] {
        let at_eye =
            sample_studio_environment_observed(observer, 560.0, preset, 1.0, 0.4, 0.35, observer);
        assert_eq!(
            at_eye, 0.0,
            "{preset:?}: the eye direction must be fully shadowed"
        );
        let clear =
            sample_studio_environment_observed(outside, 560.0, preset, 1.0, 0.4, 0.35, observer);
        let unobserved = sample_studio_environment(outside, 560.0, preset, 1.0, 0.4, 0.35);
        assert_eq!(
            clear.to_bits(),
            unobserved.to_bits(),
            "{preset:?}: outside the cone the observer must not matter"
        );
        assert!(
            unobserved > 0.0,
            "{preset:?}: a lit direction above the girdle must be lit"
        );
    }
}

/// The default 16 degree cone is the pair of literals, bit for bit; `0` is off; the
/// width grows the cone; NaN and out-of-range inputs are sanitised.
#[test]
fn head_shadow_cosines_default_is_the_literal_pair() {
    let [outer, inner] = head_shadow_cosines(16.0);
    assert_eq!(outer.to_bits(), 0.951_056_5f32.to_bits());
    assert_eq!(inner.to_bits(), 0.970_295_7f32.to_bits());
    assert_eq!(
        head_shadow_cosines(DEFAULT_HEAD_SHADOW_DEG),
        DEFAULT_HEAD_SHADOW_COSINES
    );
    assert_eq!(head_shadow_cosines(f32::NAN), DEFAULT_HEAD_SHADOW_COSINES);
    // Off: a pair no dot product reaches, so the smoothstep is exactly 0.
    let [off_outer, off_inner] = head_shadow_cosines(0.0);
    assert!(off_outer > 1.0 && off_inner > off_outer);
    assert_eq!(head_shadow_cosines(-5.0), [off_outer, off_inner]);
    // Wider shadow -> smaller cosines, still ordered outer < inner.
    let [wide_outer, wide_inner] = head_shadow_cosines(25.0);
    assert!(wide_outer < outer && wide_inner < inner && wide_outer < wide_inner);
    // Clamped to a sane range: a tiny width behaves as 3 degrees, a huge one as 88.
    assert_eq!(head_shadow_cosines(1.0), head_shadow_cosines(3.0));
    assert_eq!(head_shadow_cosines(500.0), head_shadow_cosines(88.0));
}

/// `with_head_shadow` stores a sanitised width and leaves everything else alone.
#[test]
fn with_head_shadow_stores_a_sanitised_width() {
    let base = LightingPreset::LightTent.studio(1.0, 0.4, 0.35);
    assert_eq!(base.head_shadow_deg().to_bits(), 16.0f32.to_bits());
    assert_eq!(base.with_head_shadow(25.0).head_shadow_deg(), 25.0);
    assert_eq!(base.with_head_shadow(0.0).head_shadow_deg(), 0.0);
    assert_eq!(base.with_head_shadow(-3.0).head_shadow_deg(), 0.0);
    assert_eq!(base.with_head_shadow(f32::NAN).head_shadow_deg(), 16.0);
    assert_eq!(base.with_head_shadow(1.0).head_shadow_deg(), 3.0);
    assert_eq!(base.with_head_shadow(200.0).head_shadow_deg(), 88.0);
    assert_eq!(
        base.with_head_shadow(25.0)
            .with_backdrop(0.5)
            .head_shadow_deg(),
        25.0,
        "with_backdrop must keep the head shadow"
    );
    assert_eq!(
        base.with_head_shadow(25.0)
            .with_surface_glare(0.5)
            .head_shadow_deg(),
        25.0,
        "with_surface_glare must keep the head shadow"
    );
}

/// Off removes the darkening; a wider shadow darkens a direction the default leaves lit;
/// far outside both cones nothing changes.
#[test]
fn head_shadow_width_off_default_and_wide() {
    let observer = Vec3::new(0.2, 0.9, -0.3).normalize();
    let perp = observer.cross(Vec3::X).normalize();
    let at = |degrees: f32| {
        let (sin_a, cos_a) = degrees.to_radians().sin_cos();
        observer.mul_add(Vec3::splat(cos_a), perp * sin_a)
    };
    let rig = crate::optics::studio_rig::StudioRig::new(0.4, 0.35);
    let sample = |dir: Vec3, preset: LightingPreset, deg: f32| {
        sample_studio_environment_with_rig_shadow(
            dir,
            560.0,
            preset,
            1.0,
            &rig,
            observer,
            head_shadow_cosines(deg),
        )
    };
    for preset in [
        LightingPreset::IsoHemisphere,
        LightingPreset::LightTent,
        LightingPreset::DaylightDome,
    ] {
        let unobserved = sample_studio_environment(at(0.0), 560.0, preset, 1.0, 0.4, 0.35);
        assert_eq!(
            sample(at(0.0), preset, 0.0).to_bits(),
            unobserved.to_bits(),
            "{preset:?}: head shadow 0 must not darken the eye direction"
        );
        assert_eq!(sample(at(0.0), preset, 16.0), 0.0, "{preset:?}: default");
        assert_eq!(sample(at(0.0), preset, 25.0), 0.0, "{preset:?}: wide");
        // 20 degrees: outside the default cone, inside the 25 degree one.
        let default_20 = sample(at(20.0), preset, 16.0);
        assert!(
            default_20 > 0.0,
            "{preset:?}: default leaves 20 degrees lit"
        );
        assert_eq!(
            sample(at(20.0), preset, 25.0),
            0.0,
            "{preset:?}: the wide shadow covers 20 degrees"
        );
        // 40 degrees: outside every cone, the shadow width must not matter.
        let far = sample_studio_environment(at(40.0), 560.0, preset, 1.0, 0.4, 0.35);
        for deg in [0.0, 16.0, 25.0] {
            assert_eq!(sample(at(40.0), preset, deg).to_bits(), far.to_bits());
        }
    }
    // The Studio arm ignores the observer and so the width.
    let studio = sample(at(0.0), LightingPreset::RingLights, 25.0);
    let studio_default = sample(at(0.0), LightingPreset::RingLights, 16.0);
    assert_eq!(studio.to_bits(), studio_default.to_bits());
}

/// The default-width path is bit-identical to the unparameterised one, over the same 64
/// directions and 3 wavelengths as the baseline pin. It covers the public rig sampler, the
/// explicit-cone sampler and the `EnvironmentSource` entry points (`with_head_shadow(16.0)`
/// included).
#[test]
fn default_head_shadow_is_bit_identical_to_the_unparameterised_call() {
    let observer = Vec3::new(0.2, 0.9, -0.3).normalize();
    let rig = crate::optics::studio_rig::StudioRig::new(0.4, 0.35);
    let lights = super::StudioLights::new(0.4, 0.35, 16.0);
    for preset in LightingPreset::ALL {
        let plain = preset.studio(1.2, 0.4, 0.35);
        let explicit = plain.with_head_shadow(16.0);
        let lambdas = baseline_lambdas(preset);
        for k in 0..64 {
            let phi = (k as f32 + 0.5) * (std::f32::consts::PI * (3.0 - 5.0f32.sqrt()));
            let y = (k as f32 + 0.5).mul_add(-(2.0 / 64.0), 1.0);
            let r = y.mul_add(-y, 1.0).max(0.0).sqrt();
            let dir = Vec3::new(r * phi.cos(), y, r * phi.sin());
            for observer in [Vec3::ZERO, observer, dir] {
                for &lambda in &lambdas {
                    let reference = sample_studio_environment_with_rig(
                        dir, lambda, preset, 1.2, &rig, observer,
                    );
                    let shadowed = sample_studio_environment_with_rig_shadow(
                        dir,
                        lambda,
                        preset,
                        1.2,
                        &rig,
                        observer,
                        head_shadow_cosines(16.0),
                    );
                    assert_eq!(reference.to_bits(), shadowed.to_bits(), "{preset:?} k={k}");
                    for source in [plain, explicit] {
                        let channel = sample_environment_channel(
                            source,
                            dir,
                            lambda,
                            Some(&lights),
                            observer,
                        );
                        assert_eq!(reference.to_bits(), channel.to_bits(), "{preset:?} k={k}");
                    }
                }
                let channels =
                    sample_environment_channels(explicit, dir, &lambdas, Some(&lights), observer);
                for (&lambda, &value) in lambdas.iter().zip(&channels) {
                    let reference = sample_studio_environment_with_rig(
                        dir, lambda, preset, 1.2, &rig, observer,
                    );
                    assert_eq!(reference.to_bits(), value.to_bits(), "{preset:?} k={k}");
                }
            }
        }
    }
}

#[test]
fn legacy_lit_model_labels_resolve_to_the_renamed_presets() {
    assert_eq!(
        LightingPreset::from_label("ISO hemisphere"),
        LightingPreset::IsoHemisphere
    );
    assert_eq!(
        LightingPreset::from_label("ISO hemisphere (GemRay-style)"),
        LightingPreset::IsoHemisphere,
        "a settings file saved before the GemRay-style label was reworded must still \
         load as IsoHemisphere"
    );
    assert_eq!(
        LightingPreset::from_label("Grading tray (D65 hemisphere + head shadow)"),
        LightingPreset::IsoHemisphere
    );
    assert_eq!(LightingPreset::default(), LightingPreset::LightTent);
    assert_eq!(
        LightingPreset::from_label("D65 Daylight (5500K)"),
        LightingPreset::Daylight
    );
    assert_eq!(
        LightingPreset::from_label("no such rig"),
        LightingPreset::LightTent
    );
    assert_eq!(
        LightingPreset::from_label("D65 Daylight (6500K)"),
        LightingPreset::Daylight
    );
    assert_eq!(
        LightingPreset::from_label("Soft dome + ring lights"),
        LightingPreset::LightTent
    );
    assert_eq!(
        LightingPreset::from_label("Daylight dome + sun"),
        LightingPreset::DaylightDome
    );
    // A saved "Daylight sky + sun" label loads as the dome.
    assert_eq!(
        LightingPreset::from_label("Daylight sky + sun"),
        LightingPreset::DaylightDome,
        "a settings file saved with the old dome label must still load as the dome"
    );
    assert_eq!(
        LightingPreset::from_label("Daylight sky (no sun)"),
        LightingPreset::DaylightDome
    );
    assert_eq!(
        LightingPreset::from_label("Daylight sky + direct sun"),
        LightingPreset::DaylightSun
    );
}

#[test]
fn new_models_never_exceed_their_documented_peak() {
    let mut max_iso = 0.0f32;
    let mut max_soft = 0.0f32;
    let mut max_daylight = 0.0f32;

    for i in 0..2000 {
        let phi = (i as f32 + 0.5) * (std::f32::consts::PI * (3.0 - 5.0f32.sqrt()));
        let y = (i as f32 + 0.5).mul_add(-(2.0 / 2000.0), 1.0);
        let r = y.mul_add(-y, 1.0).max(0.0).sqrt();
        let dir = Vec3::new(r * phi.cos(), y, r * phi.sin());

        let v_iso =
            sample_studio_environment(dir, 560.0, LightingPreset::IsoHemisphere, 1.0, 0.4, 0.35);
        let v_soft =
            sample_studio_environment(dir, 560.0, LightingPreset::LightTent, 1.0, 0.4, 0.35);
        let v_daylight =
            sample_studio_environment(dir, 560.0, LightingPreset::DaylightDome, 1.0, 0.4, 0.35);

        max_iso = max_iso.max(v_iso);
        max_soft = max_soft.max(v_soft);
        max_daylight = max_daylight.max(v_daylight);
    }

    assert!(
        max_iso <= 1.0 + 1e-5,
        "ISO peak must not exceed 1.0, got {max_iso}"
    );
    // Spark (5.0) on the tent walls (<= 0.22) is the tent's brightest direction; the
    // key softbox (1.4) never coincides with it.
    assert!(
        max_soft <= 5.5,
        "Light tent peak must not exceed 5.5, got {max_soft}"
    );
    // The dome is sky only: aureole (0.30 at the key direction) plus sky (at most 0.18 at the
    // horizon). Their sum, 0.48, bounds it, with the D65 power at 560 nm equal to 1.0.
    assert!(
        max_daylight <= 0.5,
        "Daylight dome peak must not exceed 0.5, got {max_daylight}"
    );
}

/// A unit direction `degrees` away from `key`, in an arbitrary but fixed plane.
fn tilted_from(key: Vec3, degrees: f32) -> Vec3 {
    let (sin_a, cos_a) = degrees.to_radians().sin_cos();
    (key * cos_a + key.any_orthonormal_vector() * sin_a).normalize()
}

/// The sky-only dome has no sun disc: at and around the key direction its radiance is
/// the sky plus the aureole and nothing else, at every pose.
#[test]
fn daylight_dome_has_no_sun_disc() {
    for (yaw, pitch) in [(0.3f32, 0.6f32), (0.85, 0.95), (-0.5, 1.2), (0.4, 0.35)] {
        let rig = crate::optics::studio_rig::StudioRig::new(yaw, pitch);
        for degrees in [0.0f32, 0.1, 0.2, 0.5, 1.0, 2.0, 3.0] {
            let dir = tilted_from(rig.key_dir, degrees);
            let value = sample_studio_environment_with_rig(
                dir,
                560.0,
                LightingPreset::DaylightDome,
                1.0,
                &rig,
                Vec3::ZERO,
            );
            // sky + aureole, horizon 1 above 3 degrees, no head shadow, no ground.
            let sky = 0.08f32.mul_add(1.0 - dir.y.max(0.0), 0.10);
            let aureole = dir.dot(rig.key_dir).max(0.0).powi(8) * 0.30;
            let expected = (sky + aureole) * d65_relative_spectral_power(560.0);
            assert!(
                (value - expected).abs() <= 1e-4,
                "dome at {degrees} deg from the key (pose {yaw}, {pitch}): {value} vs sky+aureole {expected}"
            );
            assert!(value <= 0.5, "no sun: {value}");
        }
    }
}

/// The NEE entry points compute the key direction without building a `StudioRig`; the result
/// must be bit-identical to the rig's own.
#[test]
fn nee_key_dir_is_bit_identical_to_the_studio_rig() {
    for (yaw, pitch) in [(0.0f32, 1.2f32), (0.84, 0.94), (-2.1, 0.3), (3.0, -0.2)] {
        let a = nee::key_dir_only_for_test(yaw, pitch);
        let b = crate::optics::studio_rig::StudioRig::new(yaw, pitch).key_dir;
        assert_eq!(
            a.to_array().map(f32::to_bits),
            b.to_array().map(f32::to_bits)
        );
    }
}

/// The sun disc: radius 0.27 degrees, its f32 solid angle, the radiance the sky lacks
/// exactly inside it and nowhere outside, and the documented ~82 % direct share of the
/// horizontal irradiance at the default 72 degree key elevation.
#[test]
fn daylight_sun_disc_radiance_and_solid_angle() {
    use sun::{SUN_DISC_COS, SUN_ONE_MINUS_COS, SUN_RADIANCE, SUN_SOLID_ANGLE};

    let radius_deg = SUN_DISC_COS.acos().to_degrees();
    assert!(
        (radius_deg - 0.27).abs() < 0.005,
        "sun radius {radius_deg} deg should be 0.27"
    );
    // The two literals are exactly consistent with the cosine literal and each other.
    assert_eq!(SUN_ONE_MINUS_COS, 1.0 - SUN_DISC_COS);
    let omega = std::f32::consts::TAU * (1.0 - SUN_DISC_COS);
    assert!(
        (SUN_SOLID_ANGLE / omega - 1.0).abs() < 1e-4,
        "SUN_SOLID_ANGLE {SUN_SOLID_ANGLE} vs 2 pi (1 - cos) {omega}"
    );
    // Within 0.5 % of the analytic small-angle value pi r^2 for r = 0.27 degrees.
    let small_angle = std::f32::consts::PI * 0.27f32.to_radians().powi(2);
    assert!((SUN_SOLID_ANGLE / small_angle - 1.0).abs() < 5e-3);

    let exposure = 1.3f32;
    let spd = d65_relative_spectral_power(560.0);
    for (yaw, pitch) in [(0.3f32, 0.6f32), (0.85, 1.2566), (-0.5, 1.2)] {
        let rig = crate::optics::studio_rig::StudioRig::new(yaw, pitch);
        let sample = |preset: LightingPreset, dir: Vec3| {
            sample_studio_environment_with_rig(dir, 560.0, preset, exposure, &rig, Vec3::ZERO)
        };
        for degrees in [0.0f32, 0.1, 0.2] {
            let dir = tilted_from(rig.key_dir, degrees);
            let with_sun = sample(LightingPreset::DaylightSun, dir);
            let sky_only = sample(LightingPreset::DaylightDome, dir);
            let sun = with_sun - sky_only;
            let expected = SUN_RADIANCE * (spd * exposure);
            assert!(
                (sun / expected - 1.0).abs() < 1e-4,
                "{degrees} deg from the key: sun term {sun} vs {expected}"
            );
        }
        // Outside the disc the sun preset is the dome, bit for bit.
        for degrees in [0.3f32, 0.5, 2.0, 30.0, 120.0] {
            let dir = tilted_from(rig.key_dir, degrees);
            assert_eq!(
                sample(LightingPreset::DaylightSun, dir).to_bits(),
                sample(LightingPreset::DaylightDome, dir).to_bits(),
                "{degrees} deg from the key must carry no sun"
            );
        }
    }

    // Direct share of the horizontal irradiance at the default 72 degree key elevation:
    // E_sky = 2 pi (0.09 - 0.08 / 3) + 0.30 sin(e) 2 pi / 10, E_sun = L Omega sin(e).
    let sin_e = 72.0f32.to_radians().sin();
    let e_sky = std::f32::consts::TAU.mul_add(
        0.09 - 0.08 / 3.0,
        0.30 * sin_e * std::f32::consts::TAU / 10.0,
    );
    let e_sun = SUN_RADIANCE * SUN_SOLID_ANGLE * sin_e;
    let share = e_sun / (e_sun + e_sky);
    assert!(
        (0.80..=0.85).contains(&share),
        "direct sun share of the horizontal irradiance at 72 deg is {share}, documented ~82 %"
    );
}

/// The sun's radiance is faded by the horizon at the key direction and not by the head
/// shadow (the NEE draw has no observer): a key below the horizon switches it off, and an
/// observer sitting on the sun leaves the disc lit.
#[test]
fn daylight_sun_follows_the_horizon_but_not_the_head_shadow() {
    let high = crate::optics::studio_rig::StudioRig::new(0.3, 1.0);
    let at_sun = |rig: &crate::optics::studio_rig::StudioRig, observer: Vec3| {
        sample_studio_environment_with_rig(
            rig.key_dir,
            560.0,
            LightingPreset::DaylightSun,
            1.0,
            rig,
            observer,
        )
    };
    let lit = at_sun(&high, Vec3::ZERO);
    let observed = at_sun(&high, high.key_dir);
    assert!(
        observed > 0.99 * sun::SUN_RADIANCE,
        "head shadow must not dim the sun: {observed} (unobserved {lit})"
    );
    let below = crate::optics::studio_rig::StudioRig::new(0.3, -0.3);
    // Only the dim ground term (0.04) is left at a direction below the horizon.
    assert!(
        at_sun(&below, Vec3::ZERO) < 0.1,
        "a sun below the horizon must not shine"
    );
}

/// The unit direction `k` of `n` on a golden-angle spiral over the sphere.
fn spiral_dir(k: u32, n: u32) -> Vec3 {
    let phi = (k as f32 + 0.5) * (std::f32::consts::PI * (3.0 - 5.0f32.sqrt()));
    let y = (k as f32 + 0.5).mul_add(-(2.0 / n as f32), 1.0);
    let r = y.mul_add(-y, 1.0).max(0.0).sqrt();
    Vec3::new(r * phi.cos(), y, r * phi.sin())
}

/// Peak caps of the three tent variants (D65 SPD, so `spectral_power(560)` is about 1).
/// Shop: walls <= 0.66 + key 1.4 + spark 5.0 (the key and the spark never coincide, but the
/// cap is the sum's bound, 7.1). Window: key 1.4 + walls <= 0.088. Tray: walls 0.9 (key and
/// spark are off through `spot_mult` 0), and the ground 0.8 below the horizon.
#[test]
fn tent_variants_never_exceed_their_documented_peak() {
    let mut max = [0.0f32; 3];
    let presets = [
        LightingPreset::ShopLights,
        LightingPreset::WindowDaylight,
        LightingPreset::WhiteTray,
    ];
    for i in 0..2000 {
        let dir = spiral_dir(i, 2000);
        for (slot, preset) in presets.into_iter().enumerate() {
            let v = sample_studio_environment(dir, 560.0, preset, 1.0, 0.4, 0.35);
            max[slot] = max[slot].max(v);
        }
    }
    let spd = LightingPreset::ShopLights.spectral_power(560.0);
    assert!(max[0] <= 7.1 * spd, "shop peak {}", max[0]);
    assert!(max[1] <= 1.5 * spd, "window peak {}", max[1]);
    assert!(max[2] <= 1.0 * spd, "tray peak {}", max[2]);
}

/// The light tent's parameters are the identity values the formula had as literals, and
/// the three variants differ from them (so the harness can tell them apart by params).
#[test]
fn tent_params_default_to_the_light_tent_and_variants_are_distinct() {
    let tent = LightingPreset::LightTent.params();
    assert_eq!(tent.tent, TentParams::DEFAULT);
    assert_eq!(tent.tent.walls.to_bits(), 1.0f32.to_bits());
    assert_eq!(tent.tent.cards.to_bits(), 1.0f32.to_bits());
    assert_eq!(tent.tent.spark.to_bits(), 1.0f32.to_bits());
    assert_eq!(tent.tent.ground.to_bits(), 0.02f32.to_bits());
    assert_eq!(tent.tent.flat.to_bits(), 0.0f32.to_bits());
    let variants = [
        LightingPreset::ShopLights,
        LightingPreset::WindowDaylight,
        LightingPreset::WhiteTray,
    ];
    for (i, a) in variants.into_iter().enumerate() {
        assert_ne!(a.params().tent, TentParams::DEFAULT, "{a:?}");
        assert_eq!(
            a.params().tent.cards.to_bits(),
            0.0f32.to_bits(),
            "{a:?} has no cards"
        );
        for b in variants.into_iter().skip(i + 1) {
            assert_ne!(a.params().tent, b.params().tent, "{a:?} vs {b:?}");
        }
    }
    // Only the light tent model reads the knobs; every other preset keeps the default.
    for preset in LightingPreset::ALL {
        if !variants.contains(&preset) {
            assert_eq!(preset.params().tent, TentParams::DEFAULT, "{preset:?}");
        }
    }
}

/// Wall brightness ordering at the zenith (away from the key, the spark and the cards, no
/// observer): white tray > jewellery shop > window daylight, all under the same D65 SPD.
/// The window room is dim (0.05-0.09), the shop about 0.5, the tray close to 1.
#[test]
fn tent_variant_walls_are_ordered_tray_shop_window() {
    let up = Vec3::Y;
    let at = |preset| sample_studio_environment(up, 560.0, preset, 1.0, 0.4, 0.35);
    let spd = LightingPreset::ShopLights.spectral_power(560.0);
    let (tray, shop, window) = (
        at(LightingPreset::WhiteTray) / spd,
        at(LightingPreset::ShopLights) / spd,
        at(LightingPreset::WindowDaylight) / spd,
    );
    assert!(tray > shop && shop > window, "{tray} {shop} {window}");
    assert!((0.05..=0.09).contains(&window), "window walls {window}");
    assert!((0.4..=0.7).contains(&shop), "shop walls {shop}");
    assert!((0.89..=1.0).contains(&tray), "tray walls {tray}");
}

/// No cards, spark on or off, and the tray's bright ground, measured against the rig's own
/// directions: a card centre is as bright as the open wall; the spark exists only in the
/// shop; the key is on in the shop and the window and off in the tray; below the horizon
/// the tray shows its 0.8 ground, the window and the shop their dim floors.
#[test]
fn tent_variants_have_no_cards_and_the_right_spark_key_and_ground() {
    let (yaw, pitch) = (0.4f32, 0.35f32);
    let rig = crate::optics::studio_rig::StudioRig::new(yaw, pitch);
    let spd = LightingPreset::ShopLights.spectral_power(560.0);
    let at =
        |dir: Vec3, preset| sample_studio_environment(dir, 560.0, preset, 1.0, yaw, pitch) / spd;
    let wall = |dir: Vec3, scale: f32| scale * 0.08f32.mul_add(dir.y.max(0.0), 0.14);

    // A card centre (ring slot 4) shows the open wall in every variant. The tray's walls are
    // flat (0.18 * 5.0 at every elevation).
    let card = rig.ring_dirs[4];
    for (preset, scale, flat) in [
        (LightingPreset::ShopLights, 3.0, false),
        (LightingPreset::WindowDaylight, 0.4, false),
        (LightingPreset::WhiteTray, 5.0, true),
    ] {
        let expected = if flat {
            0.18 * scale
        } else {
            wall(card, scale)
        };
        assert!(
            (at(card, preset) - expected).abs() < 1e-4,
            "{preset:?}: card centre {} vs open wall {expected}",
            at(card, preset)
        );
    }

    // Spark: the shop has its bare bulb at the fill position, the others do not.
    assert!(at(rig.fill_dir, LightingPreset::ShopLights) >= 5.0);
    assert!(at(rig.fill_dir, LightingPreset::WindowDaylight) < 0.2);
    assert!(at(rig.fill_dir, LightingPreset::WhiteTray) < 1.1);

    // Key: on in the shop and the window, off in the tray.
    assert!(at(rig.key_dir, LightingPreset::ShopLights) >= 1.4);
    assert!(at(rig.key_dir, LightingPreset::WindowDaylight) >= 1.4);
    assert!(at(rig.key_dir, LightingPreset::WhiteTray) < 1.1);

    // Ground (straight down, fully below the horizon blend).
    let down = -Vec3::Y;
    assert!((at(down, LightingPreset::WhiteTray) - 0.8).abs() < 1e-4);
    assert!((at(down, LightingPreset::WindowDaylight) - 0.03).abs() < 1e-4);
    assert!((at(down, LightingPreset::ShopLights) - 0.05).abs() < 1e-4);
}

/// `flat == 0` keeps the wall gradient: every preset except the tray has `flat == 0`, and the
/// walls it shows (read off a direction away from the key, spark, cards and horizon blend, so
/// only the walls contribute) equal the closed form to a relative `1e-5`. The baseline table's
/// `LightTent` row is the bit-exact check.
#[test]
fn tent_flat_zero_matches_the_closed_form_wall_values() {
    for preset in LightingPreset::ALL {
        if preset != LightingPreset::WhiteTray {
            assert_eq!(preset.params().tent.flat.to_bits(), 0.0f32.to_bits());
        }
    }
    // The light tent at the zenith (no card, key or spark there): the closed form
    // `(0.08 * 1 + 0.14) * 1.0`, times the card factor 1 (card mask 0), times the horizon
    // blend and spectral power the lighting adds.
    let (yaw, pitch) = (0.4f32, 0.35f32);
    let up = Vec3::Y;
    let got = sample_studio_environment(up, 560.0, LightingPreset::LightTent, 1.0, yaw, pitch);
    let spd = LightingPreset::LightTent.spectral_power(560.0);
    let walls_old = 0.08f32.mul_add(1.0, 0.14) * 1.0;
    let rig = crate::optics::studio_rig::StudioRig::new(yaw, pitch);
    let key = (up.dot(rig.key_dir) > 0.9) || (up.dot(rig.fill_dir) > 0.9);
    assert!(!key, "the zenith must be away from the key and the spark");
    let expected = walls_old * spd;
    assert!(
        (got - expected).abs() <= expected * 1e-5,
        "light tent zenith {got} vs {expected}"
    );
}

/// The white tray's walls do not depend on the elevation: every direction above the horizon,
/// away from the observer's head shadow, sees the same wall value (about 0.9).
#[test]
fn white_tray_walls_are_uniform() {
    let tray = LightingPreset::WhiteTray.params().tent;
    assert!((tray.flat - 1.0).abs() < f32::EPSILON);
    let spd = LightingPreset::WhiteTray.spectral_power(560.0);
    let mut seen = Vec::new();
    for y in [0.3f32, 0.5, 0.7, 0.9, 1.0] {
        let x = y.mul_add(-y, 1.0).max(0.0).sqrt();
        let dir = Vec3::new(x, y, 0.0).normalize();
        let v =
            sample_studio_environment(dir, 560.0, LightingPreset::WhiteTray, 1.0, 0.4, 0.35) / spd;
        seen.push(v);
    }
    for v in &seen {
        assert!(
            (v - 0.9).abs() < 0.02,
            "tray wall {v} not near 0.9 ({seen:?})"
        );
        assert!((v - seen[0]).abs() < 0.01, "tray walls vary: {seen:?}");
    }
}

/// The golden-bits pin (the table, its tolerance and the studio test) lives in
/// `tests_baseline.rs`.
mod baseline_tests;
use baseline_tests::baseline_lambdas;

#[cfg(test)]
mod preset_tests;
