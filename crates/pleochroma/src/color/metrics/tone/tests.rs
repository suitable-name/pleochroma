use pleochroma_vault::test_designs::TestDesign;

use super::{sink::ToneSink, *};
use crate::{
    color::{
        body_color::{Illuminant, body_color},
        metrics::{
            FACE_GRID, STANDARD_HEAD_DEG, canonical_environment,
            ledger::{
                Head, LeafKind, LeafLight, LeafSource, LedgerSink, Sky,
                test_stones::{colorless, library, roof},
                trace_pose,
            },
            prepared::PreparedEval,
            zone_path::NO_ZONE_PATH,
        },
    },
    geometry::tool::StoneGeometry,
    optics::{materials::body_color::BODY_COLOR_PRESETS, raytracer::camera::FACE_UP_PITCH},
};

fn bits3(v: Vec3) -> [u32; 3] {
    v.to_array().map(f32::to_bits)
}

#[test]
fn the_mixture_is_lighter_than_the_mean_path() {
    let material = GemMaterial::diamond().with_body_color(BODY_COLOR_PRESETS[1].absorption_rgb);
    let mut acc = ToneAccumulator::new(1.0);
    for path in [0.5, 4.0] {
        acc.offer(1.0, path);
    }
    let illuminant =
        ToneIlluminant::for_environment(LightingPreset::Daylight.studio(1.0, 0.85, 0.95));
    let tone = acc.finish(&material, illuminant);

    let alpha = |lambda: f64| -> f64 {
        f64::from(
            material
                .absorption
                .o_ray
                .iter()
                .map(|band| band.evaluate(narrow(lambda)))
                .sum::<f32>(),
        )
    };
    let mean_path = body_color(alpha, 2.25, Illuminant::D65);
    assert!(
        f64::from(tone.l_star) > mean_path.lab[0],
        "mixture L* {} must exceed Beer-Lambert of the mean path {}",
        tone.l_star,
        mean_path.lab[0]
    );
    assert!((tone.mean_path_units - 2.25).abs() < 1e-5);
}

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

/// A non-pleochroic accumulator (the histogram path) takes the principal path as a no-op:
/// the tone is bit-identical to feeding the same rays through `offer`.
#[test]
fn a_histogram_accumulator_ignores_the_principal_path() {
    let material = GemMaterial::diamond().with_body_color(BODY_COLOR_PRESETS[1].absorption_rgb);
    let illuminant =
        ToneIlluminant::for_environment(LightingPreset::Daylight.studio(1.0, 0.85, 0.95));
    let mut plain = ToneAccumulator::new(1.0);
    let mut offered = ToneAccumulator::new(1.0);
    for (weight, path) in [(0.9f32, 0.5f32), (0.7, 2.5), (0.8, 4.0), (0.6, 9.0)] {
        plain.offer(weight, path);
        offered.offer_principal(weight, path, [path, 0.0, 0.0]);
    }
    assert!(!offered.wants_principal_paths());
    assert_eq!(offered.principal_rays(), []);
    assert_eq!(
        tone_bits(plain.finish(&material, illuminant)),
        tone_bits(offered.finish(&material, illuminant))
    );
}

/// For an isotropic tensor the per-axis split is irrelevant: any split of a path gives the
/// plain Beer-Lambert mixture over the total paths.
#[test]
fn an_isotropic_tensor_ignores_how_the_path_splits() {
    let tensor = AbsorptionTensor::isotropic(vec![AbsorptionBand::new(550.0, 40.0, 0.4)]);
    let rays = [
        PrincipalRay {
            weight: 0.5,
            path_len: 2.0,
            principal_path: [1.0, 0.5, 0.5],
        },
        PrincipalRay {
            weight: 1.0,
            path_len: 1.0,
            principal_path: [0.3, 0.3, 0.4],
        },
    ];
    let scale = 1.3;
    let alpha = principal_alphas(&tensor, 550.0)[0];
    let expected = 0.5f64.mul_add((-alpha * 2.0 * scale).exp(), (-alpha * 1.0 * scale).exp()) / 1.5;
    let got = principal_transmittance(&rays, &tensor, scale, 550.0);
    assert!((got - expected).abs() < 1e-6, "{got} vs {expected}");
}

/// A pleochroic tensor mixes one exponential per returned ray (the per-ray list, not a
/// histogram): the transmittance is exactly `sum w exp(-s alpha_p D_p) / sum w`, and with
/// two rays of different path it is lighter than Beer-Lambert of the weighted mean path.
#[test]
fn a_pleochroic_tensor_mixes_one_exponential_per_ray() {
    let tensor = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::new(580.0, 60.0, 0.5)],
        vec![AbsorptionBand::new(450.0, 50.0, 0.5)],
    );
    let rays = [
        PrincipalRay {
            weight: 0.25,
            path_len: 0.5,
            principal_path: [0.5, 0.0, 0.0],
        },
        PrincipalRay {
            weight: 0.75,
            path_len: 4.0,
            principal_path: [4.0, 0.0, 0.0],
        },
    ];
    let (scale, lambda) = (1.3, 580.0);
    let alpha = principal_alphas(&tensor, lambda)[0];
    assert!(alpha > 0.0);
    let expected = 0.25f64.mul_add(
        (-alpha * 0.5 * scale).exp(),
        0.75 * (-alpha * 4.0 * scale).exp(),
    );
    let got = principal_transmittance(&rays, &tensor, scale, lambda);
    assert!((got - expected).abs() < 1e-9, "{got} vs {expected}");
    let near_part = 0.25 * 0.5;
    let far_part = 0.75 * 4.0;
    let mean_path = near_part + far_part;
    let beer_lambert = (-alpha * mean_path * scale).exp();
    assert!(
        got > beer_lambert,
        "mixture {got} must exceed the mean-path value {beer_lambert}"
    );
}

/// A pleochroic accumulator keeps the rays, and moving the same path from the ordinary to
/// the extraordinary axis changes the tone.
#[test]
fn a_pleochroic_accumulator_depends_on_the_axis_split() {
    let mut material = GemMaterial::sapphire();
    material.absorption = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::new(580.0, 60.0, 0.5)],
        vec![AbsorptionBand::new(450.0, 50.0, 0.5)],
    );
    let illuminant =
        ToneIlluminant::for_environment(LightingPreset::Daylight.studio(1.0, 0.85, 0.95));
    let tone_of = |split: [f32; 3]| {
        let mut acc = ToneAccumulator::with_principal_paths(1.0);
        assert!(acc.wants_principal_paths());
        for path in [1.5f32, 2.5] {
            acc.offer_principal(0.8, path, split.map(|s| s * path));
        }
        assert_eq!(acc.principal_rays().len(), 2);
        assert_eq!(acc.principal_rays()[1].path_len, 2.5);
        acc.finish(&material, illuminant)
    };
    let ordinary = tone_of([1.0, 0.0, 0.0]);
    let extraordinary = tone_of([0.0, 0.0, 1.0]);
    assert_ne!(ordinary.srgb, extraordinary.srgb);
    assert_eq!(
        ordinary.mean_path_units.to_bits(),
        extraordinary.mean_path_units.to_bits()
    );
}

#[test]
fn uv_lamps_and_hdr_maps_fall_back_to_d65() {
    let uv = ToneIlluminant::for_environment(LightingPreset::UvLamp365.studio(1.0, 0.85, 0.95));
    assert!(uv.fallback_to_d65);
    assert!(!uv.uses_preset_light());
    assert_eq!(
        uv.spectral_power(550.0).to_bits(),
        f64::from(d65_relative_spectral_power(550.0)).to_bits()
    );
    assert!(uv.display_adaptation().is_none());

    for preset in [LightingPreset::Daylight, LightingPreset::Incandescent] {
        let ill = ToneIlluminant::for_environment(preset.studio(1.0, 0.85, 0.95));
        assert!(!ill.fallback_to_d65);
        assert!(ill.uses_preset_light());
        assert_eq!(
            ill.spectral_power(550.0).to_bits(),
            f64::from(preset.spectral_power(550.0)).to_bits()
        );
    }

    for preset in [
        LightingPreset::Daylight,
        LightingPreset::IsoHemisphere,
        LightingPreset::DaylightDome,
        LightingPreset::UvLamp365,
        LightingPreset::UvLamp395,
    ] {
        let ill = ToneIlluminant::for_environment(preset.studio(1.0, 0.85, 0.95));
        assert!(ill.display_adaptation().is_none(), "{preset:?}");
    }
    for preset in [
        LightingPreset::Incandescent,
        LightingPreset::RingLights,
        LightingPreset::DarkSpotlight,
        LightingPreset::LightTent,
    ] {
        let ill = ToneIlluminant::for_environment(preset.studio(1.0, 0.85, 0.95));
        let expected = environment_white_balance(preset.studio(1.0, 0.85, 0.95));
        let got = ill.display_adaptation().expect("Planckian preset adapts");
        assert_eq!(bits3(got), bits3(expected), "{preset:?}");
    }
}

fn daylight() -> ToneIlluminant {
    ToneIlluminant::for_environment(LightingPreset::Daylight.studio(1.0, 0.85, 0.95))
}

/// A leaf that leaves along `dir` with the energy `weight` after the path `len`.
fn leaf(kind: LeafKind, dir: Vec3, weight: f32, len: f32) -> Leaf {
    Leaf {
        dir,
        weight,
        exit_cos: 1.0,
        len,
        exit_facet: 0,
        reflections: 0,
        kind,
        down_facing: false,
        ray: 0,
        guest: false,
        unsplit: false,
        path_start: 0,
        path_len: 0,
    }
}

/// The side record of a path of `len` along the first axis.
const fn record(len: f32) -> LeafPaths {
    LeafPaths {
        principal: [len, 0.0, 0.0],
        zones: NO_ZONE_PATH,
    }
}

/// A sink that looks down the `+y` axis, without a head.
fn sink_under(accumulator: ToneAccumulator, sky: Sky) -> ToneSink {
    ToneSink::new(accumulator, sky, Head::none(), Vec3::Y)
}

fn unavailable(seen: &Observation<FaceUpTone>, reason: ObservationReason) {
    assert_eq!(seen.value, None);
    assert_eq!(seen.coverage.status, ObservationStatus::Unavailable(reason));
}

/// Fails when a colorless stone read from its leaves is not neutral.
#[test]
fn a_colorless_stone_keeps_a_neutral_tone() {
    let Some(planes) = library(TestDesign::ForFun) else {
        return;
    };
    let material = colorless(1.76);
    let environment = canonical_environment();
    let eval = PreparedEval::new(StoneGeometry::planes_only(&planes), &material).expect("planes");
    let mut sink = ToneSink::new(
        eval.tone_accumulator(),
        Sky::standard(),
        Head::soft(STANDARD_HEAD_DEG),
        Vec3::Y,
    );
    trace_pose(&eval, 0.0, FACE_UP_PITCH, FACE_GRID, Some(1), &mut sink).expect("traced");
    let tone = sink
        .into_accumulator()
        .observe_returning(&material, ToneIlluminant::for_environment(environment), 0.5)
        .value
        .expect("measured");
    // Without absorption the light keeps the white it came with.
    assert!((tone.l_star - 100.0).abs() < 0.05, "{tone:?}");
    assert!(tone.chroma < 0.05, "{tone:?}");
    assert!(tone.mean_path_units > 0.0, "{tone:?}");
    assert_eq!(tone.returned_fraction.to_bits(), 0.5_f32.to_bits());
}

/// Fails when the tone of the Roof takes one return instead of all that leave it.
///
/// Table-up every ray enters the table (4 % reflect at n = 1.5), is totally reflected by both
/// slopes, which is a path of 2 for every ray, and meets the table again: 96 % leave, 4 % make
/// the same round once more. The returns have the paths 2, 4 and 6 and the weights
/// `0.96^2 x 0.04^(k - 1)`; what is left after the third is below the cutoff of 0.001.
/// The bins are 12 x 1.1 / 128 = 0.103125 wide, so the paths lie in the bins 19, 38 and 58,
/// with the centres 2.0109375, 3.9703125 and 6.0328125.
#[test]
fn the_roof_tone_includes_repeated_returns() {
    let mut stone = roof(1.5);
    let band = AbsorptionBand::new(550.0, 40.0, 0.4);
    stone.material.absorption = AbsorptionTensor::isotropic(vec![band]);
    let eval = stone.prepare();
    let mut sink = sink_under(ToneAccumulator::new(1.1), Sky::standard());
    trace_pose(&eval, 0.0, FACE_UP_PITCH, FACE_GRID, Some(1), &mut sink).expect("traced");
    let acc = sink.into_accumulator();

    let weights = [0.9216_f64, 0.036_864, 0.001_474_56];
    let centres = [2.010_937_5_f64, 3.970_312_5, 6.032_812_5];
    let alpha = f64::from(band.evaluate(550.0));
    let total: f64 = weights.iter().sum();
    let sum: f64 = weights
        .iter()
        .zip(centres)
        .map(|(w, path)| w * (-alpha * path).exp())
        .sum();
    let expected = sum / total;
    let got = acc.histogram_transmittance(&stone.material.absorption, 1.0)(550.0);
    assert!((got - expected).abs() < 1e-4, "{got} vs {expected}");
    // The first return alone reads clearly darker or lighter than the series.
    let first_only = (-alpha * centres[0]).exp();
    assert!((first_only - expected).abs() > 1e-3, "{first_only}");

    // The mean path takes the true lengths: (2 + 4 x 0.04 + 6 x 0.0016) / 1.0416.
    let mean_path = acc.weighted_path / acc.weight_sum;
    assert!((mean_path - 2.1696 / 1.0416).abs() < 1e-3, "{mean_path}");
}

/// Fails when the tone read from the leaves does not give the color of its transmittance.
///
/// The returns of the Roof are those of [`the_roof_tone_includes_repeated_returns`]. A band
/// 1e9 nm wide absorbs 0.3 per unit at every wavelength, so the light stays grey: its
/// luminance `Y` is the transmittance `T`, its lightness `116 T^(1/3) - 16` and its chroma 0.
#[test]
fn a_grey_roof_has_the_lightness_of_its_transmittance() {
    let mut stone = roof(1.5);
    stone.material.absorption =
        AbsorptionTensor::isotropic(vec![AbsorptionBand::new(550.0, 1.0e9, 0.3)]);
    stone.material.absorption_path_scale = 1.0;
    let eval = stone.prepare();
    let mut sink = sink_under(ToneAccumulator::new(1.1), Sky::standard());
    trace_pose(&eval, 0.0, FACE_UP_PITCH, FACE_GRID, Some(1), &mut sink).expect("traced");
    let tone = sink
        .into_accumulator()
        .observe_returning(&stone.material, daylight(), 0.5)
        .value
        .expect("measured");

    let weights = [0.9216_f64, 0.036_864, 0.001_474_56];
    let centres = [2.010_937_5_f64, 3.970_312_5, 6.032_812_5];
    let total: f64 = weights.iter().sum();
    let sum: f64 = weights
        .iter()
        .zip(centres)
        .map(|(w, path)| w * (-0.3 * path).exp())
        .sum();
    let lightness = 116.0f64.mul_add((sum / total).cbrt(), -16.0);
    assert!(
        (f64::from(tone.l_star) - lightness).abs() < 0.05,
        "{tone:?} against {lightness}"
    );
    assert!(tone.chroma < 0.05, "{tone:?}");
}

/// A lighting that gives every direction `seen` times the white of the model.
struct Flat(f32);

impl LeafSource for Flat {
    fn light_of(&self, _leaf: &Leaf, _axis: Vec3, _eye: Vec3, _head: Head) -> LeafLight {
        LeafLight {
            open: self.0,
            seen: self.0,
        }
    }

    fn splits_into_shares(&self) -> bool {
        false
    }

    fn at_most_one(&self) -> bool {
        false
    }
}

/// Fails when the tone leaves a leaf's light out of its weight, clamps it, or takes
/// another mixture than the weighted mean of the exponentials.
#[test]
fn the_tone_weighs_a_leaf_by_its_light() {
    let tensor = AbsorptionTensor::isotropic(vec![AbsorptionBand::new(550.0, 40.0, 0.4)]);
    let alpha = principal_alphas(&tensor, 550.0)[0];
    assert!(alpha > 0.0);
    let one = (-alpha).exp();
    let three = (-alpha * 3.0).exp();
    for (weights, expected) in [
        ([0.75_f32, 0.25_f32], 0.75_f64.mul_add(one, 0.25 * three)),
        ([0.75, 0.0], one),
    ] {
        let mut acc = ToneAccumulator::with_principal_paths(1.0);
        for (weight, len) in weights.into_iter().zip([1.0_f32, 3.0]) {
            let leaf = leaf(LeafKind::Refracted, Vec3::Y, 1.0, len);
            acc.offer_leaf(weight, &leaf, Some(&record(len)));
        }
        let got = principal_transmittance(acc.principal_rays(), &tensor, 1.0, 550.0);
        assert!((got - expected).abs() < 1e-5, "{got} vs {expected}");
    }

    // Under the dome that fades with the cosine, a leaf of energy 0.5 weighs 0.5 x cos.
    let leaves = [
        leaf(LeafKind::Refracted, Vec3::new(0.6, 0.8, 0.0), 0.5, 1.0),
        leaf(LeafKind::Refracted, Vec3::new(0.8, 0.6, 0.0), 0.5, 3.0),
    ];
    let paths = [record(1.0), record(3.0)];
    let mut sink = sink_under(
        ToneAccumulator::with_principal_paths(1.0),
        Sky::fading_dome(),
    );
    sink.cell(0, 0, &leaves, &paths, &[], 0.0);
    let acc = sink.into_accumulator();
    let got: Vec<f32> = acc.principal_rays().iter().map(|ray| ray.weight).collect();
    assert_eq!(got.len(), 2);
    assert!((got[0] - 0.4).abs() < 1e-6, "{got:?}");
    assert!((got[1] - 0.3).abs() < 1e-6, "{got:?}");

    // A light above the white of the model counts in full.
    let mut bright = ToneSink::new(
        ToneAccumulator::with_principal_paths(1.0),
        Flat(3.0),
        Head::none(),
        Vec3::Y,
    );
    bright.cell(0, 0, &leaves[..1], &paths[..1], &[], 0.0);
    let acc = bright.into_accumulator();
    assert_eq!(acc.principal_rays()[0].weight.to_bits(), 1.5_f32.to_bits());
}

/// Fails when the reflection off the surface enters the tone.
#[test]
fn glare_takes_no_part_in_the_tone() {
    let leaves = [
        leaf(LeafKind::Glare, Vec3::Y, 0.5, 0.0),
        leaf(LeafKind::Refracted, Vec3::Y, 0.5, 2.0),
    ];
    let paths = [LeafPaths::NONE, record(2.0)];

    let mut sink = sink_under(ToneAccumulator::with_principal_paths(1.0), Sky::even_dome());
    sink.cell(0, 0, &leaves, &paths, &[], 0.0);
    let acc = sink.into_accumulator();
    let [ray] = acc.principal_rays() else {
        panic!("one entry, {:?}", acc.principal_rays());
    };
    assert_eq!(ray.path_len.to_bits(), 2.0_f32.to_bits());
    assert_eq!(ray.weight.to_bits(), 0.5_f32.to_bits());

    let mut sink = sink_under(ToneAccumulator::new(1.0), Sky::even_dome());
    sink.cell(0, 0, &leaves, &[], &[], 0.0);
    let acc = sink.into_accumulator();
    // The path 0 of the glare is bin 0.
    assert_eq!(acc.bins[0].to_bits(), 0.0_f32.to_bits());
    assert_eq!(acc.weight_sum.to_bits(), 0.5_f32.to_bits());
}

/// Fails when a stone that is neither pleochroic nor zoned asks the chain for side
/// records, or one that is does not.
#[test]
fn a_plain_stone_asks_for_no_side_record() {
    let wants = |acc: ToneAccumulator| sink_under(acc, Sky::standard()).wants_paths();
    assert!(!wants(ToneAccumulator::new(1.0)));
    assert!(wants(ToneAccumulator::with_principal_paths(1.0)));
    assert!(wants(ToneAccumulator::with_zone_paths(1.0)));
}

/// Fails when a leaf without its side record falls back to the histogram, at any weight.
#[test]
fn a_leaf_without_its_record_makes_the_tone_unavailable() {
    let material = GemMaterial::diamond();
    let leaf = leaf(LeafKind::Refracted, Vec3::Y, 1.0, 2.0);
    for make in [
        ToneAccumulator::with_principal_paths as fn(f32) -> ToneAccumulator,
        ToneAccumulator::with_zone_paths,
    ] {
        for weight in [0.75_f32, 0.0] {
            let mut acc = make(1.0);
            acc.offer_leaf(weight, &leaf, None);
            unavailable(
                &acc.observe_returning(&material, daylight(), 0.5),
                ObservationReason::InvalidInput,
            );
            assert_eq!(acc.principal_rays(), []);
            assert!(acc.bins.iter().all(|&bin| bin.to_bits() == 0));
        }
        // The sink hands an empty list of records on as no record.
        let mut sink = sink_under(make(1.0), Sky::even_dome());
        sink.cell(0, 0, &[leaf], &[], &[], 0.0);
        unavailable(
            &sink
                .into_accumulator()
                .observe_returning(&material, daylight(), 0.5),
            ObservationReason::InvalidInput,
        );
    }
    // Controls: the histogram needs no record, and a record completes the per-axis mode.
    let mut histogram = ToneAccumulator::new(1.0);
    histogram.offer_leaf(0.75, &leaf, None);
    assert!(
        histogram
            .observe_returning(&material, daylight(), 0.5)
            .value
            .is_some()
    );
    let mut per_axis = ToneAccumulator::with_principal_paths(1.0);
    per_axis.offer_leaf(0.75, &leaf, Some(&record(2.0)));
    assert!(
        per_axis
            .observe_returning(&material, daylight(), 0.5)
            .value
            .is_some()
    );
}

/// Fails when a zone accumulator without zones or a corrupt spectrum reads a measured
/// black because no light returned.
#[test]
fn unusable_inputs_are_refused_before_the_zero_weight_shortcut() {
    let material = GemMaterial::diamond();
    let empty = ToneAccumulator::new(1.0);
    let corrupt = empty.observe_returning_with(&material, daylight(), 0.25, |lambda| {
        if lambda == 555.0 { f64::NAN } else { 1.0 }
    });
    unavailable(&corrupt, ObservationReason::NonFinite);
    let sound = empty.observe_returning(&material, daylight(), 0.25);
    assert_eq!(
        sound.value,
        Some(FaceUpTone {
            returned_fraction: 0.25,
            ..FaceUpTone::NONE
        })
    );
    unavailable(
        &ToneAccumulator::with_zone_paths(1.0).observe_returning(&material, daylight(), 0.25),
        ObservationReason::InvalidInput,
    );
}

/// Fails when the leaf feed does not read the bin centres, or drops a path past the
/// histogram instead of counting it in the last bin.
///
/// With the half-width 1 the bins are 0.09375 wide: the path 1 lies in bin 10, with the centre
/// 0.984375, and the path 20 is past the last bin, with the centre 11.953125.
#[test]
fn the_histogram_reads_bin_centres_and_gathers_the_tail() {
    let band = AbsorptionBand::new(550.0, 40.0, 0.1);
    let tensor = AbsorptionTensor::isotropic(vec![band]);
    let mut acc = ToneAccumulator::new(1.0);
    for len in [1.0_f32, 20.0] {
        let leaf = leaf(LeafKind::Refracted, Vec3::Y, 1.0, len);
        acc.offer_leaf(1.0, &leaf, None);
    }
    let alpha = f64::from(band.evaluate(550.0));
    let near = (-alpha * 0.984_375).exp();
    let far = (-alpha * 11.953_125).exp();
    let expected = f64::midpoint(near, far);
    let got = acc.histogram_transmittance(&tensor, 1.0)(550.0);
    assert!((got - expected).abs() < 1e-9, "{got} vs {expected}");
}

/// Fails when a cell that is not finite enters the tone, or a pose of nothing but such
/// cells reads as a measured black.
#[test]
fn a_cell_that_is_not_finite_is_no_sample() {
    let material = GemMaterial::diamond();
    let good = [leaf(LeafKind::Refracted, Vec3::Y, 0.5, 2.0)];
    let bad = [
        leaf(LeafKind::Refracted, Vec3::Y, 0.5, 2.0),
        leaf(LeafKind::Refracted, Vec3::Y, f32::NAN, 2.0),
    ];
    let mut only_bad = sink_under(ToneAccumulator::new(1.0), Sky::even_dome());
    only_bad.cell(0, 0, &bad, &[], &[], 0.0);
    only_bad.cell(1, 0, &good, &[], &[], f32::INFINITY);
    let acc = only_bad.into_accumulator();
    assert_eq!(acc.weight_sum.to_bits(), 0);
    unavailable(
        &acc.observe_returning(&material, daylight(), 0.5),
        ObservationReason::NonFinite,
    );

    let mut mixed = sink_under(ToneAccumulator::new(1.0), Sky::even_dome());
    mixed.cell(0, 0, &bad, &[], &[], 0.0);
    mixed.cell(1, 0, &good, &[], &[], 0.0);
    let acc = mixed.into_accumulator();
    assert_eq!(acc.weight_sum.to_bits(), 0.5_f32.to_bits());
    assert!(
        acc.observe_returning(&material, daylight(), 0.5)
            .value
            .is_some()
    );
}
