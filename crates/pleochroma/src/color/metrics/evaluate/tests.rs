//! Unit tests of the pose entry points: the tone entry points, the geometry entry points, the
//! core set, the zone shares and the "measured" flags.

mod contrast;

use super::*;
use crate::{
    color::metrics::ledger::test_stones::plate,
    geometry::{
        cuts::StandardGemCuts,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::raytracer::LightingPreset,
};
use glam::Vec3;

fn bits(m: GemOpticalMetrics) -> [u32; 5] {
    [
        m.brilliance_pct.to_bits(),
        m.fire_index.to_bits(),
        m.scintillation_pct.to_bits(),
        m.windowing_pct.to_bits(),
        m.extinction_pct.to_bits(),
    ]
}

use crate::optics::materials::body_color::BODY_COLOR_PRESETS;
use std::f32::consts::FRAC_PI_2;

fn tone_bits(t: FaceUpTone) -> [u32; 7] {
    [
        t.l_star.to_bits(),
        t.chroma.to_bits(),
        t.hue_deg.to_bits(),
        u32::from(t.srgb[0]),
        u32::from(t.srgb[1]),
        t.mean_path_units.to_bits(),
        t.returned_fraction.to_bits(),
    ]
}

fn sapphire_with_axis(c_axis: Vec3) -> GemMaterial {
    let mut material = GemMaterial::sapphire();
    material.c_axis = c_axis;
    material
}

/// The weighted shares are shares: in range, summing to at most the whole, deterministic, and the
/// core set reports the same Doubling and the same three percentages. Brilliance is energy and
/// no share of the face: a rig's lamps can take it past 100.
#[test]
fn the_weighted_shares_are_consistent() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = sapphire_with_axis(Vec3::new(1.0, 0.4, 0.2).normalize());
    let studio = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    let a = evaluate_gem_optical_metrics(&planes, &material, 0.6, 0.45, studio);
    let b = evaluate_gem_optical_metrics(&planes, &material, 0.6, 0.45, studio);
    assert_eq!(a.brilliance_pct.to_bits(), b.brilliance_pct.to_bits());
    assert_eq!(a.doubling_arcmin.to_bits(), b.doubling_arcmin.to_bits());
    let sum = a.windowing_pct + a.extinction_pct;
    assert!(sum <= 100.0 + 1e-3, "{a:?}");
    for share in [a.windowing_pct, a.extinction_pct] {
        assert!((0.0..=100.0).contains(&share), "{a:?}");
    }
    assert!(
        a.brilliance_pct.is_finite() && a.brilliance_pct >= 0.0,
        "{a:?}"
    );
    assert!(a.fire_index.is_finite() && a.scintillation_pct.is_finite());
    let core = evaluate_gem_optical_metrics_geom_core(
        StoneGeometry::planes_only(&planes),
        &material,
        0.6,
        0.45,
        studio,
    );
    assert_eq!(a.brilliance_pct.to_bits(), core.brilliance_pct.to_bits());
    assert_eq!(a.windowing_pct.to_bits(), core.windowing_pct.to_bits());
    assert_eq!(a.extinction_pct.to_bits(), core.extinction_pct.to_bits());
    assert_eq!(a.doubling_arcmin.to_bits(), core.doubling_arcmin.to_bits());
}

/// A sapphire with a tilted axis: the zone shares add up to the whole, the core set gives the
/// same zone bits, and turning the optic axis moves Contrast (the extraordinary mode walks off).
#[test]
fn the_zone_shares_of_a_birefringent_stone_are_mode_weighted() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = sapphire_with_axis(Vec3::new(1.0, 0.4, 0.2).normalize());
    let studio = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    for (yaw, pitch) in [(0.0, FRAC_PI_2), (0.6, 0.45)] {
        let m = evaluate_gem_optical_metrics(&planes, &material, yaw, pitch, studio);
        let a = m.aset.expect("zone shares");
        let sum = a.red_pct + a.green_pct + a.blue_pct + a.leak_pct + a.lost_pct;
        assert!((sum - 100.0).abs() < 1e-2, "{a:?}");
        let core = evaluate_gem_optical_metrics_geom_core(
            StoneGeometry::planes_only(&planes),
            &material,
            yaw,
            pitch,
            studio,
        );
        let b = core.aset.expect("zone shares");
        assert_eq!(a.blue_pct.to_bits(), b.blue_pct.to_bits());
        assert_eq!(a.contrast.to_bits(), b.contrast.to_bits());
    }
    // Along the optic axis the two modes agree; across it they separate.
    let contrast = |c_axis| {
        let material = sapphire_with_axis(c_axis);
        evaluate_gem_optical_metrics(&planes, &material, 0.0, FRAC_PI_2, studio)
            .aset
            .expect("zone shares")
            .contrast
            .to_bits()
    };
    assert_ne!(contrast(Vec3::Y), contrast(Vec3::X));
}

fn blue_quartz() -> GemMaterial {
    GemMaterial::by_name("Quartz")
        .expect("Quartz resolves")
        .with_body_color(BODY_COLOR_PRESETS[1].absorption_rgb)
}

fn table_up_tone(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    preset: LightingPreset,
) -> FaceUpTone {
    evaluate_gem_optical_metrics_with_tone(
        planes,
        material,
        0.0,
        FRAC_PI_2,
        preset.studio(1.0, 0.85, 0.95),
    )
    .1
    .value
    .expect("the tone is measured")
}

#[test]
fn tone_pass_leaves_every_metric_bit_identical() {
    let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    let materials = [
        GemMaterial::diamond(),
        GemMaterial::sapphire().with_body_color(BODY_COLOR_PRESETS[1].absorption_rgb),
    ];
    for planes in [
        StandardGemCuts::standard_round_brilliant(),
        StandardGemCuts::emerald_cut(),
    ] {
        for material in &materials {
            for (yaw, pitch) in [(0.0, FRAC_PI_2), (0.6, 0.45)] {
                let plain =
                    evaluate_gem_optical_metrics(&planes, material, yaw, pitch, environment);
                let (with, _) = evaluate_gem_optical_metrics_with_tone(
                    &planes,
                    material,
                    yaw,
                    pitch,
                    environment,
                );
                assert_eq!(bits(plain), bits(with));
            }
        }
    }
}

#[test]
fn a_colorless_stone_is_neutral_under_every_preset() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    for preset in LightingPreset::ALL {
        // UV lamps are out of scope: no ray returns table-up, so the tone is all zeros.
        if matches!(
            preset,
            LightingPreset::UvLamp365 | LightingPreset::UvLamp395
        ) {
            continue;
        }
        let environment = preset.studio(1.0, 0.85, 0.95);
        let (metrics, tone) =
            evaluate_gem_optical_metrics_with_tone(&planes, &material, 0.0, FRAC_PI_2, environment);
        let tone = tone.value.expect("the tone is measured");
        assert!(tone.l_star > 99.5, "{preset:?}: {tone:?}");
        assert!(tone.chroma < 0.5, "{preset:?}: {tone:?}");
        assert!(tone.srgb.iter().all(|&c| c >= 253), "{preset:?}: {tone:?}");
        assert!(
            (tone.returned_fraction - metrics.brilliance_pct / 100.0).abs() < 1e-4,
            "{preset:?}"
        );
        assert!(tone.mean_path_units > 0.0, "{preset:?}");
    }
}

#[test]
fn the_preset_light_changes_a_colored_stones_tone() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = blue_quartz();
    let day = table_up_tone(&planes, &material, LightingPreset::Daylight);
    let lamp = table_up_tone(&planes, &material, LightingPreset::Incandescent);
    assert!(
        day.l_star.to_bits() != lamp.l_star.to_bits()
            || day.chroma.to_bits() != lamp.chroma.to_bits()
    );
    assert!(
        lamp.chroma < day.chroma,
        "chroma: Incandescent {} vs Daylight {}",
        lamp.chroma,
        day.chroma
    );
}

#[test]
fn the_same_preset_gives_the_same_bits_and_the_tent_uses_its_planckian_light() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = blue_quartz();
    let tent = table_up_tone(&planes, &material, LightingPreset::LightTent);
    let tent_again = table_up_tone(&planes, &material, LightingPreset::LightTent);
    let day = table_up_tone(&planes, &material, LightingPreset::Daylight);
    assert_eq!(tone_bits(tent), tone_bits(tent_again));
    assert_ne!(tone_bits(tent), tone_bits(day));
}

#[test]
fn a_colored_stone_is_darker_and_more_saturated_than_colorless() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let tone = table_up_tone(&planes, &blue_quartz(), LightingPreset::Daylight);
    assert!(tone.l_star < 95.0, "{tone:?}");
    assert!(tone.chroma > 5.0, "{tone:?}");
    assert!(tone.srgb[2] > tone.srgb[0], "{tone:?}");
}

#[test]
fn a_larger_stone_is_darker() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let small = table_up_tone(&planes, &blue_quartz(), LightingPreset::Daylight);
    let big = table_up_tone(
        &planes,
        &blue_quartz().with_absorption_path_scale(2.0),
        LightingPreset::Daylight,
    );
    assert!(big.l_star < small.l_star, "{small:?} vs {big:?}");
    assert_eq!(
        big.mean_path_units.to_bits(),
        small.mean_path_units.to_bits()
    );
}

#[test]
fn a_pale_color_gains_chroma_with_size_then_loses_it() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let [r, g, b] = BODY_COLOR_PRESETS[1].absorption_rgb;
    let pale = GemMaterial::by_name("Quartz")
        .expect("Quartz resolves")
        .with_body_color([r * 0.1, g * 0.1, b * 0.1]);
    let tones: Vec<FaceUpTone> = [1.0f32, 4.0, 16.0, 64.0]
        .iter()
        .map(|&s| {
            table_up_tone(
                &planes,
                &pale.clone().with_absorption_path_scale(s),
                LightingPreset::Daylight,
            )
        })
        .collect();
    assert!(tones[1].chroma > tones[0].chroma, "{tones:?}");
    assert!(tones[3].chroma < tones[2].chroma, "{tones:?}");
    for pair in tones.windows(2) {
        assert!(pair[1].l_star < pair[0].l_star, "{tones:?}");
    }
}

/// With no geometry there is no tone to show: the entry point reports it unavailable, not
/// as a black swatch.
#[test]
fn no_geometry_makes_the_tone_unavailable_not_black() {
    use crate::observation::{ObservationReason, ObservationStatus};
    let (_, tone) = evaluate_gem_optical_metrics_with_tone(
        &[],
        &blue_quartz(),
        0.0,
        FRAC_PI_2,
        LightingPreset::Daylight.studio(1.0, 0.85, 0.95),
    );
    assert_eq!(tone.value, None);
    assert_eq!(
        tone.coverage.status,
        ObservationStatus::Unavailable(ObservationReason::NoGeometry)
    );
}

/// The path of the entry points (trace, accumulator, observation) under a corrupt lighting
/// spectrum returns an unavailable tone, never a NaN one; the figures of the same call are still
/// measured, and a sound spectrum gives the entry point's own tone.
#[test]
fn a_corrupt_lighting_spectrum_makes_the_pass_tone_unavailable_not_nan() {
    use crate::observation::{ObservationReason, ObservationStatus};
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = blue_quartz();
    let environment = LightingPreset::Daylight.studio(1.0, 0.85, 0.95);
    let stone = || FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let run = |spd: fn(f64) -> f64| {
        with_pose_tone_by(
            stone(),
            &material,
            (0.0, FRAC_PI_2),
            environment,
            MetricsWanted::CONSUMED_ONLY,
            |acc, material, illuminant, returned| {
                acc.observe_returning_with(material, illuminant, returned, spd)
            },
        )
    };
    let (metrics, corrupt) = run(|lambda| if lambda == 555.0 { f64::NAN } else { 1.0 });
    assert!(metrics.measured);
    assert_eq!(corrupt.value, None);
    assert_eq!(
        corrupt.coverage.status,
        ObservationStatus::Unavailable(ObservationReason::NonFinite)
    );
    let (_, negative) = run(|lambda| if lambda == 600.0 { -0.5 } else { 1.0 });
    assert_eq!(negative.value, None);
    let (_, production) = evaluate_gem_optical_metrics_with_tone_finished_core(
        stone(),
        &material,
        0.0,
        FRAC_PI_2,
        environment,
    );
    let tone = production.value.expect("a sound spectrum gives a tone");
    assert!(tone.l_star.is_finite() && tone.chroma.is_finite() && tone.hue_deg.is_finite());
    assert_eq!(production.coverage.status, ObservationStatus::Measured);
}

#[test]
fn the_tone_is_deterministic() {
    let planes = StandardGemCuts::emerald_cut();
    let material = blue_quartz();
    let a = table_up_tone(&planes, &material, LightingPreset::RingLights);
    let b = table_up_tone(&planes, &material, LightingPreset::RingLights);
    assert_eq!(tone_bits(a), tone_bits(b));
    assert_eq!(a.srgb, b.srgb);
}

#[test]
fn metrics_on_a_planar_design_are_unchanged_by_the_geometry_entry_point() {
    let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    let material = GemMaterial::diamond();
    for planes in [
        StandardGemCuts::standard_round_brilliant(),
        StandardGemCuts::emerald_cut(),
    ] {
        let old = evaluate_gem_optical_metrics(&planes, &material, 0.6, 0.45, environment);
        let new = evaluate_gem_optical_metrics_geom(
            StoneGeometry::planes_only(&planes),
            &material,
            0.6,
            0.45,
            environment,
        );
        assert_eq!(bits(old), bits(new));
    }
}

#[test]
fn metrics_of_a_grooved_stone_are_finite_and_differ_from_the_planar_stone() {
    let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    let material = GemMaterial::diamond();
    let planes = StandardGemCuts::standard_round_brilliant();
    let tools = [ToolPrimitive::cylinder(
        Vec3::new(0.0, 0.44, 0.0),
        Vec3::X,
        0.3,
        2.0,
    )];
    let planar = evaluate_gem_optical_metrics(&planes, &material, 0.6, 1.2, environment);
    let grooved = evaluate_gem_optical_metrics_geom(
        StoneGeometry {
            planes: &planes,
            tools: &tools,
        },
        &material,
        0.6,
        1.2,
        environment,
    );
    for v in bits(grooved) {
        assert!(f32::from_bits(v).is_finite());
    }
    assert_ne!(bits(planar), bits(grooved));
}

/// The core set is the full set minus two derived metrics: the three percentages it
/// still reports, and the face-up tone, are bit-identical; Fire and Scintillation carry
/// the "not computed" placeholders. Planar and grooved stones, two poses each.
#[test]
fn the_core_path_matches_the_full_path_on_every_consumed_output() {
    let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    let material = GemMaterial::diamond();
    let planes = StandardGemCuts::standard_round_brilliant();
    let tools = [ToolPrimitive::cylinder(
        Vec3::new(0.0, 0.44, 0.0),
        Vec3::X,
        0.3,
        2.0,
    )];
    for geom in [
        StoneGeometry::planes_only(&planes),
        StoneGeometry {
            planes: &planes,
            tools: &tools,
        },
    ] {
        for (yaw, pitch) in [(0.0, FRAC_PI_2), (0.6, 0.45)] {
            let full = evaluate_gem_optical_metrics_geom(geom, &material, yaw, pitch, environment);
            let core =
                evaluate_gem_optical_metrics_geom_core(geom, &material, yaw, pitch, environment);
            assert_eq!(full.brilliance_pct.to_bits(), core.brilliance_pct.to_bits());
            assert_eq!(full.extinction_pct.to_bits(), core.extinction_pct.to_bits());
            assert_eq!(full.windowing_pct.to_bits(), core.windowing_pct.to_bits());
            let placeholder = placeholder_metrics();
            assert_eq!(core.fire_index.to_bits(), placeholder.fire_index.to_bits());
            assert_eq!(
                core.scintillation_pct.to_bits(),
                placeholder.scintillation_pct.to_bits()
            );
            let (_, full_tone) = evaluate_gem_optical_metrics_with_tone_geom(
                geom,
                &material,
                yaw,
                pitch,
                environment,
            );
            let (_, core_tone) = evaluate_gem_optical_metrics_with_tone_geom_core(
                geom,
                &material,
                yaw,
                pitch,
                environment,
            );
            assert_eq!(
                tone_bits(full_tone.value.expect("measured")),
                tone_bits(core_tone.value.expect("measured"))
            );
        }
    }
}

/// The five zone shares, which read no light.
fn zone_bits(a: super::super::aset::AsetAreaShares) -> [u32; 5] {
    [
        a.red_pct.to_bits(),
        a.green_pct.to_bits(),
        a.blue_pct.to_bits(),
        a.leak_pct.to_bits(),
        a.lost_pct.to_bits(),
    ]
}

/// The five zone shares and Contrast, for two calls under one light.
fn aset_bits(a: super::super::aset::AsetAreaShares) -> [u32; 6] {
    let [red, green, blue, leak, lost] = zone_bits(a);
    [red, green, blue, leak, lost, a.contrast.to_bits()]
}

/// Every lighting the zone shares are tested under, as `(preset, head-shadow degrees)`.
const ASET_LIGHTINGS: [(LightingPreset, f32); 6] = [
    (LightingPreset::RingLights, 16.0),
    (LightingPreset::IsoHemisphere, 16.0),
    (LightingPreset::LightTent, 16.0),
    (LightingPreset::Aset, 16.0),
    (LightingPreset::RingLights, 0.0),
    (LightingPreset::RingLights, 30.0),
];

/// The five zone shares read only the exit directions, so no lighting and no head-shadow size
/// moves their bits, while Brilliance does move. Together they are the whole face.
#[test]
fn the_zone_shares_do_not_depend_on_the_lighting() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    for (yaw, pitch) in [(0.0, FRAC_PI_2), (0.6, 0.45)] {
        let mut reference: Option<[u32; 5]> = None;
        let mut brilliances = Vec::new();
        for (preset, head_shadow) in ASET_LIGHTINGS {
            let environment = preset.studio(1.0, 0.85, 0.95).with_head_shadow(head_shadow);
            let m = evaluate_gem_optical_metrics(&planes, &material, yaw, pitch, environment);
            let a = m.aset.expect("a stone with planes has zone shares");
            let bits = zone_bits(a);
            assert_eq!(*reference.get_or_insert(bits), bits, "{preset:?}");
            let sum = a.red_pct + a.green_pct + a.blue_pct + a.leak_pct + a.lost_pct;
            assert!((sum - 100.0).abs() < 1e-2, "{preset:?}: {sum}");
            brilliances.push(m.brilliance_pct.to_bits());
        }
        brilliances.dedup();
        assert!(brilliances.len() > 1, "brilliance never moved");
    }
}

/// Windowing is the share of the face that leaks, which no light decides: it keeps its bits
/// under every light of [`ASET_LIGHTINGS`] while Brilliance moves.
///
/// Table-up 91 percent of each cell of the Plate leaves through its back, so the whole face is
/// window under each of the lights.
#[test]
fn windowing_does_not_follow_the_lighting() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let slab = plate(1.54);
    for (yaw, pitch) in [(0.0, FRAC_PI_2), (0.6, 0.45)] {
        let mut windows = Vec::new();
        let mut brilliances = Vec::new();
        for (preset, head_shadow) in ASET_LIGHTINGS {
            let environment = preset.studio(1.0, 0.85, 0.95).with_head_shadow(head_shadow);
            let m = evaluate_gem_optical_metrics(&planes, &material, yaw, pitch, environment);
            assert!(m.measured, "{preset:?}");
            windows.push(m.windowing_pct.to_bits());
            brilliances.push(m.brilliance_pct.to_bits());
        }
        assert_eq!(windows, [windows[0]; ASET_LIGHTINGS.len()], "pitch {pitch}");
        brilliances.dedup();
        assert!(brilliances.len() > 1, "Brilliance never moved");
    }
    for (preset, head_shadow) in ASET_LIGHTINGS {
        let environment = preset.studio(1.0, 0.85, 0.95).with_head_shadow(head_shadow);
        let m =
            evaluate_gem_optical_metrics(&slab.planes, &slab.material, 0.0, FRAC_PI_2, environment);
        assert_eq!(m.windowing_pct.to_bits(), 100.0_f32.to_bits(), "{preset:?}");
    }
}

/// Contrast is read from the lightness of the cells, so it follows the light: each light gives
/// the Contrast of its own grid, and the lights do not all give the same one.
#[test]
fn contrast_follows_the_light_of_its_grid() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let mut contrasts = Vec::new();
    for (preset, head_shadow) in ASET_LIGHTINGS {
        let environment = preset.studio(1.0, 0.85, 0.95).with_head_shadow(head_shadow);
        let m = evaluate_gem_optical_metrics_finished_core(
            stone,
            &material,
            0.0,
            FRAC_PI_2,
            environment,
        );
        let contrast = m.aset.expect("zone shares").contrast;
        let grid = evaluate_aset_spot_grid_finished(stone, &material, 0.0, FRAC_PI_2, environment)
            .expect("a stone with planes has a grid");
        assert_eq!(grid.contrast().to_bits(), contrast.to_bits(), "{preset:?}");
        assert!((0.0..=100.0).contains(&contrast), "{preset:?}");
        contrasts.push(contrast.to_bits());
    }
    contrasts.sort_unstable();
    contrasts.dedup();
    assert!(contrasts.len() > 1, "Contrast never moved");
}

/// The core set gives the full set's zone shares and Contrast, bit for bit, under one light.
#[test]
fn the_fire_less_pass_agrees_with_the_full_pass() {
    let material = GemMaterial::diamond();
    let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    for planes in [
        StandardGemCuts::standard_round_brilliant(),
        StandardGemCuts::emerald_cut(),
    ] {
        let geom = StoneGeometry::planes_only(&planes);
        let full = evaluate_gem_optical_metrics_geom(geom, &material, 0.0, FRAC_PI_2, environment);
        let core =
            evaluate_gem_optical_metrics_geom_core(geom, &material, 0.0, FRAC_PI_2, environment);
        let full_aset = full.aset.expect("zone shares");
        assert_eq!(
            aset_bits(full_aset),
            aset_bits(core.aset.expect("zone shares"))
        );
    }
}

/// No geometry gives the placeholders, which carry no zone shares, and no spot grid.
#[test]
fn no_geometry_has_no_zone_shares() {
    let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    let material = GemMaterial::diamond();
    let m = evaluate_gem_optical_metrics(&[], &material, 0.0, FRAC_PI_2, environment);
    assert!(m.aset.is_none());
    assert!(placeholder_metrics().aset.is_none());
    assert!(
        evaluate_aset_spot_grid_finished(
            FinishedStone::polished(StoneGeometry::planes_only(&[])),
            &material,
            0.0,
            FRAC_PI_2,
            environment,
        )
        .is_none()
    );
}

/// An empty plane set is not measured by any entry point; a real stone is, and only the
/// full pass computes Fire and Scintillation.
#[test]
fn only_a_traced_stone_is_measured() {
    let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    let material = GemMaterial::diamond();
    let empty = StoneGeometry::planes_only(&[]);
    for m in [
        evaluate_gem_optical_metrics(&[], &material, 0.0, FRAC_PI_2, environment),
        evaluate_gem_optical_metrics_geom_core(empty, &material, 0.0, FRAC_PI_2, environment),
        evaluate_gem_optical_metrics_with_tone_geom(empty, &material, 0.0, FRAC_PI_2, environment)
            .0,
    ] {
        assert!(!m.measured);
        assert!(!m.fire_and_scintillation_measured);
    }
    let planes = StandardGemCuts::standard_round_brilliant();
    let geom = StoneGeometry::planes_only(&planes);
    let full = evaluate_gem_optical_metrics_geom(geom, &material, 0.0, FRAC_PI_2, environment);
    assert!(full.measured && full.fire_and_scintillation_measured);
    let core = evaluate_gem_optical_metrics_geom_core(geom, &material, 0.0, FRAC_PI_2, environment);
    assert!(core.measured && !core.fire_and_scintillation_measured);
}

/// The conversion to the display type carries the four figure groups and the status.
/// Fails when a group is left behind or lands in the wrong field.
#[test]
fn a_measured_result_keeps_its_budget_through_into_display() {
    use super::super::{
        aset::AsetAreaShares,
        ledger::{FaceAppearance, HeadLadder, LightBudget},
        types::{ActiveEnergy, DLineMetrics, ObservedOpticalMetrics},
    };
    use crate::observation::ObservationCoverage;

    let active_energy = ActiveEnergy {
        brilliance_pct: 11.0,
        glare_pct: 12.0,
        brightness_pct: 23.0,
        head_shadow_pct: 13.0,
        unresolved_pct: 0.5,
        samples: 14,
        unresolved_bounds_error: true,
    };
    let budget = LightBudget {
        brilliance_pct: 21.0,
        glare_pct: 22.0,
        head_shadow_pct: 23.0,
        leak_pct: 24.0,
        dark_sky_pct: 9.5,
        unresolved_pct: 0.5,
        samples: 25,
    };
    let appearance = FaceAppearance {
        lit_pct: 31.0,
        window_pct: 32.0,
        extinct_pct: 37.0,
        extinct_by_head_pct: 33.0,
    };
    let ladder = HeadLadder {
        brilliance: [41.0, 42.0, 43.0, 44.0, 45.0],
        glare: [1.0, 2.0, 3.0, 4.0, 5.0],
        sky_brightness: [51.0, 52.0, 53.0],
    };
    let value = DLineMetrics {
        brilliance_pct: 61.0,
        windowing_pct: 62.0,
        extinction_pct: 63.0,
        doubling_arcmin: 0.0,
        aset: AsetAreaShares {
            red_pct: 0.0,
            green_pct: 0.0,
            blue_pct: 0.0,
            leak_pct: 0.0,
            lost_pct: 0.0,
            contrast: 0.0,
        },
        active_energy: Some(active_energy),
        budget: Some(budget),
        appearance: Some(appearance),
        ladder: Some(ladder),
    };
    let observed = ObservedOpticalMetrics {
        d_line: Observation::new(
            Some(value),
            ObservationCoverage::new(ObservationStatus::Measured, 1, 1),
        ),
        fire_and_scintillation: Observation::unavailable(ObservationReason::NotRequested, 1),
    };
    let metrics = observed.into_display();
    assert_eq!(metrics.active_energy, Some(active_energy));
    assert_eq!(metrics.budget, Some(budget));
    assert_eq!(metrics.appearance, Some(appearance));
    assert_eq!(metrics.ladder, Some(ladder));
    assert_eq!(metrics.status, Some(ObservationStatus::Measured));
    assert!(metrics.measured);
}

/// The display values of a measured record of Fire and Scintillation that holds these fields.
fn displayed_fire(
    fire_unpaired_pct: Option<f32>,
    fire_spread_deg: Option<f32>,
    rock_difference: Option<f32>,
) -> super::super::types::GemOpticalMetrics {
    use super::super::types::{FireAndScintillation, ObservedOpticalMetrics};
    use crate::observation::ObservationCoverage;

    let value = FireAndScintillation {
        fire_index: 7.0,
        // Absent, so that nothing hangs on the Scintillation.
        scintillation_pct: None,
        fire_unpaired_pct,
        fire_spread_deg,
        rock_difference,
    };
    ObservedOpticalMetrics {
        d_line: Observation::unavailable(ObservationReason::NoHits, 0),
        fire_and_scintillation: Observation::new(
            Some(value),
            ObservationCoverage::new(ObservationStatus::Measured, 1, 1),
        ),
    }
    .into_display()
}

/// Fails when the conversion to the display type leaves a Fire field behind or swaps the
/// two.
#[test]
fn the_fire_fields_reach_the_display_type() {
    let metrics = displayed_fire(Some(3.5), Some(0.75), None);
    assert_eq!(metrics.fire_unpaired_pct, Some(3.5));
    assert_eq!(metrics.fire_spread_deg, Some(0.75));
    assert_eq!(metrics.rock_difference, None);
    assert!(metrics.fire_measured);
}

/// Fails when the conversion to the display type drops the rock difference.
#[test]
fn the_rock_difference_reaches_the_display_type() {
    for rock_difference in [Some(12.5), Some(0.0), None] {
        let metrics = displayed_fire(None, None, rock_difference);
        assert_eq!(metrics.rock_difference, rock_difference);
        assert_eq!(metrics.fire_spread_deg, None);
    }
}

/// A result without figures carries none of the four groups and says why; a measured one
/// carries the energy and the appearance of its face. Fails when a placeholder carries a
/// group, or when the reason of a missing stone or of a camera that is no number is lost on the
/// way to the display type.
#[test]
fn a_placeholder_has_no_group_and_keeps_its_reason() {
    let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    let material = GemMaterial::diamond();
    let planes = StandardGemCuts::standard_round_brilliant();
    let no_geometry = Some(ObservationStatus::Unavailable(
        ObservationReason::NoGeometry,
    ));
    let cases = [
        (
            evaluate_gem_optical_metrics(&[], &material, 0.0, FRAC_PI_2, environment),
            no_geometry,
            false,
        ),
        (
            evaluate_gem_optical_metrics_with_tone(&[], &material, 0.0, FRAC_PI_2, environment).0,
            no_geometry,
            false,
        ),
        (
            evaluate_gem_optical_metrics(&planes, &material, f32::NAN, FRAC_PI_2, environment),
            Some(ObservationStatus::Failed(ObservationReason::NonFinite)),
            false,
        ),
    ];
    for (metrics, status, measured) in cases {
        assert_eq!(metrics.status, status);
        assert_eq!(metrics.measured, measured);
        assert_eq!(metrics.active_energy, None);
        assert_eq!(metrics.budget, None);
        assert_eq!(metrics.appearance, None);
        assert_eq!(metrics.ladder, None);
    }
    let traced = evaluate_gem_optical_metrics(&planes, &material, 0.0, FRAC_PI_2, environment);
    assert_eq!(traced.status, Some(ObservationStatus::Measured));
    assert!(traced.measured);
    assert!(traced.active_energy.is_some() && traced.appearance.is_some());
}
