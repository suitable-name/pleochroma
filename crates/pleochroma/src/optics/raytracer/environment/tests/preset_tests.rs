//! Tests for the lighting presets' flags and labels, the line lamps and the ASET view.

use super::*;

/// The white-balance rule is explicit: only the five Planckian presets are adapted; the
/// D65 presets, the contrast view and the line lamps (no white point at all) are the identity.
#[test]
fn white_balance_rule_is_explicit_per_preset() {
    use LightingPreset::*;
    for preset in LightingPreset::ALL {
        let expected = matches!(
            preset,
            Incandescent | IlluminantA | RingLights | DarkSpotlight | LightTent
        );
        assert_eq!(preset.uses_white_balance(), expected, "{preset:?}");
        if expected {
            assert!(!preset.uses_d65() && !preset.is_uv_lamp());
        }
    }
    // Existing presets keep their D65 flag; the lamps are neither D65 nor Planckian.
    assert!(UvLamp365.is_uv_lamp() && UvLamp395.is_uv_lamp());
    assert!(!UvLamp365.uses_d65() && !UvLamp395.uses_d65());
    assert!(!Daylight.is_uv_lamp() && Daylight.uses_d65());
    // The tent variants, the sun and the contrast view are unadapted; Illuminant A is a
    // 2856 K Planckian Studio preset with the Bradford adaptation.
    for preset in [DaylightSun, Aset, ShopLights, WindowDaylight, WhiteTray] {
        assert!(!preset.uses_white_balance(), "{preset:?}");
    }
    assert!(IlluminantA.uses_white_balance() && !IlluminantA.uses_d65());
    assert_eq!(IlluminantA.params().temp_k.to_bits(), 2856.0f32.to_bits());
    assert_eq!(IlluminantA.params().spot_mult.to_bits(), 1.2f32.to_bits());
    assert_eq!(IlluminantA.model(), LightingModel::Studio);
    assert_eq!(Aset.model().gpu_id(), 4);
    assert_eq!(DaylightSun.model().gpu_id(), 5);
}

/// The line-lamp presets come last in the combo, parse from their labels, and an unknown index falls
/// back to the default (light tent).
#[test]
fn uv_lamp_presets_are_appended_and_parse() {
    assert_eq!(LightingPreset::DarkSpotlight.index(), 11);
    assert_eq!(LightingPreset::UvLamp365.index(), 13);
    assert_eq!(LightingPreset::UvLamp395.index(), 14);
    assert_eq!(LightingPreset::UvLamp365.label(), "UV lamp 365 nm");
    assert_eq!(LightingPreset::UvLamp395.label(), "UV lamp 395 nm");
    assert_eq!(
        LightingPreset::from_label("UV lamp 365 nm"),
        LightingPreset::UvLamp365
    );
    assert_eq!(
        LightingPreset::from_label("UV lamp 395 nm"),
        LightingPreset::UvLamp395
    );
    assert_eq!(LightingPreset::from_index(15), LightingPreset::LightTent);
    assert_eq!(LightingPreset::from_index(-1), LightingPreset::LightTent);
    assert_eq!(LightingPreset::from_index(0), LightingPreset::LightTent);
    assert_eq!(LightingPreset::ALL.len(), 15);
}

/// The combo order: light tent (the default), grading tray, the tent variants, the daylight
/// models, the product-photography rigs, the contrast view, then the line lamps. The
/// declaration order (the postcard variant index) is not the combo order.
#[test]
fn the_combo_lists_the_lit_models_first() {
    assert_eq!(
        LightingPreset::ALL,
        [
            LightingPreset::LightTent,
            LightingPreset::IsoHemisphere,
            LightingPreset::WhiteTray,
            LightingPreset::ShopLights,
            LightingPreset::WindowDaylight,
            LightingPreset::DaylightDome,
            LightingPreset::DaylightSun,
            LightingPreset::Daylight,
            LightingPreset::Incandescent,
            LightingPreset::IlluminantA,
            LightingPreset::RingLights,
            LightingPreset::DarkSpotlight,
            LightingPreset::Aset,
            LightingPreset::UvLamp365,
            LightingPreset::UvLamp395,
        ]
    );
    assert_eq!(LightingPreset::default().index(), 0);
    assert_eq!(LightingPreset::from_index(0), LightingPreset::default());
}

/// The lamp spectra are unit-peak Gaussians of the specified FWHM: 365 nm / 10 nm and
/// 395 nm / 12 nm.
#[test]
fn uv_lamp_spectra_are_gaussians_of_the_specified_width() {
    for (preset, centre, fwhm) in [
        (LightingPreset::UvLamp365, 365.0f32, 10.0f32),
        (LightingPreset::UvLamp395, 395.0, 12.0),
    ] {
        assert!((preset.spectral_power(centre) - 1.0).abs() < 1e-6);
        for side in [-0.5f32, 0.5] {
            let half = preset.spectral_power(side.mul_add(fwhm, centre));
            assert!((half - 0.5).abs() < 2e-3, "{preset:?}: {half}");
        }
        // Effectively dark across the visible range, except the 395 nm LED's violet tail.
        assert_eq!(preset.spectral_power(550.0), 0.0);
    }
    let tail_365 = LightingPreset::UvLamp365.spectral_power(380.0);
    let tail_395 = LightingPreset::UvLamp395.spectral_power(410.0);
    assert!(tail_365 < 5e-3, "{tail_365}");
    assert!(tail_395 > 1e-3 && tail_395 < 0.1, "{tail_395}");
}

/// No ambient fill: a direction away from every light is exactly dark under a line lamp
/// (and not under Daylight), and the lamp lights the key direction.
#[test]
fn uv_lamps_have_no_ambient_backdrop() {
    let rig = crate::optics::studio_rig::StudioRig::new(0.4, 0.35);
    let key = rig.key_dir;
    // Straight away from the key, fill and every ring light.
    let away = Vec3::new(0.0, -1.0, 0.0);
    let dark = sample_studio_environment_with_rig(
        away,
        365.0,
        LightingPreset::UvLamp365,
        1.0,
        &rig,
        Vec3::ZERO,
    );
    assert_eq!(dark, 0.0);
    let ambient = sample_studio_environment_with_rig(
        away,
        550.0,
        LightingPreset::Daylight,
        1.0,
        &rig,
        Vec3::ZERO,
    );
    assert!(ambient > 0.0);
    let lit = sample_studio_environment_with_rig(
        key,
        365.0,
        LightingPreset::UvLamp365,
        1.0,
        &rig,
        Vec3::ZERO,
    );
    assert!(lit > 1.0, "the key softbox must light the lamp line: {lit}");
}

/// The fifteen shown names, in the order of [`LightingPreset::ALL`].
#[test]
fn every_lighting_title_is_title_case_with_a_space_before_the_unit() {
    let titles = LightingPreset::ALL.map(LightingPreset::title);
    assert_eq!(
        titles,
        [
            "Light Tent + Black Cards",
            "Grading Tray (D65 Hemisphere + Head Shadow)",
            "White Tray (Lit from Below)",
            "Jewelry Shop (Diffuse + Spots)",
            "Window Daylight",
            "Daylight Sky (No Sun)",
            "Daylight Sky + Direct Sun",
            "D65 Daylight (6500 K)",
            "Incandescent (3200 K)",
            "Incandescent A (2856 K)",
            "Gem Studio Ring Lights",
            "Dramatic Dark Spotlight",
            "Contrast View (ASET-Style)",
            "UV Lamp 365 nm",
            "UV Lamp 395 nm",
        ]
    );
    let distinct: std::collections::HashSet<&str> = titles.into_iter().collect();
    assert_eq!(distinct.len(), titles.len());
    for title in titles {
        let chars: Vec<char> = title.chars().collect();
        assert!(
            !chars
                .windows(2)
                .any(|pair| pair[0].is_ascii_digit() && pair[1] == 'K'),
            "{title}: the unit stands behind a space"
        );
        for word in title.split(' ') {
            let capital = word
                .starts_with(|first: char| first.is_uppercase() || first.is_ascii_digit() || first == '(');
            assert!(
                capital || matches!(word, "from" | "nm" | "+"),
                "{title}: {word}"
            );
        }
    }
}

/// Settings, designs and job files keep reading: the stored names are fixed.
#[test]
fn the_stored_labels_do_not_change() {
    let labels = [
        "Light tent + black cards",
        "Grading tray (D65 hemisphere + head shadow)",
        "White tray (lit from below)",
        "Jewellery shop (diffuse + spots)",
        "Window daylight",
        "Daylight sky (no sun)",
        "Daylight sky + direct sun",
        "D65 Daylight (6500K)",
        "Incandescent (3200K)",
        "Incandescent A (2856K)",
        "Gem Studio Ring Lights",
        "Dramatic Dark Spotlight",
        "Contrast view (ASET-style)",
        "UV lamp 365 nm",
        "UV lamp 395 nm",
    ];
    for (preset, label) in LightingPreset::ALL.into_iter().zip(labels) {
        assert_eq!(preset.label(), label);
        assert_eq!(LightingPreset::from_label(preset.label()), preset);
    }
}

/// Radiance of the ASET view at elevation `elevation_deg` and wavelength `lambda_nm`.
fn aset_at(elevation_deg: f32, lambda_nm: f32) -> f32 {
    let rig = crate::optics::studio_rig::StudioRig::new(0.4, 0.35);
    let e = elevation_deg.to_radians();
    sample_studio_environment_with_rig(
        Vec3::new(e.cos(), e.sin(), 0.0),
        lambda_nm,
        LightingPreset::Aset,
        1.0,
        &rig,
        Vec3::ZERO,
    )
}

/// Each elevation zone lights only its own band: green 0-45 degrees, red 45-75, blue 75-90.
#[test]
fn aset_zones_are_classified_by_elevation() {
    const RED: f32 = 610.0;
    const GREEN: f32 = 540.0;
    const BLUE: f32 = 460.0;
    for (elevation, lit, dark) in [
        (20.0, GREEN, [RED, BLUE]),
        (60.0, RED, [GREEN, BLUE]),
        (82.0, BLUE, [RED, GREEN]),
        (89.0, BLUE, [RED, GREEN]),
    ] {
        let on = aset_at(elevation, lit);
        assert!(on > 0.5, "{elevation} deg at {lit} nm: {on}");
        for other in dark {
            let off = aset_at(elevation, other);
            assert!(
                off < on * 1e-3,
                "{elevation} deg leaks into {other} nm: {off}"
            );
        }
    }
}

/// Each band is a 20 nm FWHM Gaussian peaking at its zone's centre wavelength.
#[test]
fn aset_bands_peak_at_their_centre_wavelengths() {
    for (elevation, centre) in [(20.0f32, 540.0f32), (60.0, 610.0), (82.0, 460.0)] {
        let peak = aset_at(elevation, centre);
        for step in 1..40 {
            let offset = step as f32 * 0.5;
            assert!(aset_at(elevation, centre + offset) < peak);
            assert!(aset_at(elevation, centre - offset) < peak);
        }
        // Half the peak at +-10 nm (FWHM 20 nm).
        for side in [-10.0f32, 10.0] {
            let half = aset_at(elevation, centre + side) / peak;
            assert!((half - 0.5).abs() < 5e-3, "{elevation} deg: {half}");
        }
        // Dark far from the band.
        assert!(aset_at(elevation, centre + 80.0) < peak * 1e-6);
    }
}

/// Below the horizon the ASET view is black at every wavelength.
#[test]
fn aset_is_black_below_the_horizon() {
    for elevation in [-90.0f32, -45.0, -10.0, -6.0] {
        for lambda in [460.0f32, 540.0, 610.0, 550.0] {
            assert_eq!(
                aset_at(elevation, lambda),
                0.0,
                "{elevation} deg {lambda} nm"
            );
        }
    }
}
