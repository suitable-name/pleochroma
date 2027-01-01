//! The verdict of the furnace measurement, driven with synthetic levels.

use pleochroma::geometry::cuts::StandardGemCuts;

use super::{
    Anchor, HIGH_CAP, SEEDS, anchors,
    verdict::{Level, bias_findings, check, summarise, tolerance_verdict},
};

/// A tolerance below the justified floor or above three times it is
/// rejected, and the message names the allowed range.
#[test]
fn the_floor_check_rejects_a_tolerance_that_is_too_tight_or_too_loose() {
    assert!(tolerance_verdict(0.010, 0.004).is_ok());
    assert!(
        tolerance_verdict(0.012, 0.004).is_ok(),
        "exactly three times the floor is allowed"
    );
    for tolerance in [0.003, 0.030, f32::NAN] {
        let message =
            tolerance_verdict(tolerance, 0.004).expect_err("a tolerance outside the range");
        assert!(
            message.contains("[0.0040, 0.0120]"),
            "the message names the range: {message}"
        );
    }
}

/// A ladder level at cap 256 with the given sample count, bias and noise.
const fn ladder_level(spp: u32, bias: [f32; 3], noise: [f32; 3]) -> Level {
    Level {
        max_bounces: HIGH_CAP,
        spp,
        bias,
        noise,
        worst: [0.0; 3],
        truncated: 0.0,
    }
}

/// A real anchor with its own cap and tolerance replaced, so the synthetic levels decide.
fn anchor(max_bounces: u32, tolerance: f32) -> Anchor {
    let mut anchor = anchors(StandardGemCuts::standard_round_brilliant().len()).remove(0);
    anchor.name = "synthetic";
    anchor.max_bounces = max_bounces;
    anchor.tolerance = tolerance;
    anchor
}

fn verdict(anchor: &Anchor, levels: &[Level; 3], high: &Level) -> Vec<String> {
    let mut findings = Vec::new();
    check(anchor, levels, high, &mut findings);
    findings
}

/// Unbiased levels whose noise falls by the expected factor four from first to deepest.
const fn clean_levels() -> [Level; 3] {
    [
        ladder_level(96, [0.0; 3], [0.031_25; 3]),
        ladder_level(384, [0.0; 3], [0.015_625; 3]),
        ladder_level(1536, [0.0; 3], [0.007_812_5; 3]),
    ]
}

/// Dispersive anchor: the bias is tested at every ladder level of an anchor whose own cap
/// is the high cap. The printed run of the dispersive anchor (bias -0.0099 in Z at 384 spp, four
/// standard errors being 0.0076) passes when only the 1x level is read; read at every level it is a finding that
/// names the level and the component, the 96 spp level (pure noise) gives none, and an anchor
/// with a lower own cap is still read at the high cap alone.
#[test]
fn the_bias_check_reads_every_level_at_the_high_cap() {
    let levels = [
        ladder_level(96, [-0.0009, -0.0020, -0.0029], [0.0068, 0.0112, 0.0232]),
        ladder_level(384, [-0.0032, -0.0025, -0.0099], [0.0046, 0.0046, 0.0076]),
        ladder_level(1536, [-0.0028, -0.0025, -0.0061], [0.0030, 0.0034, 0.0068]),
    ];
    let findings = bias_findings("dispersive scattering", HIGH_CAP, &levels, &levels[0]);
    assert_eq!(
        findings.len(),
        1,
        "one level and component exceeds: {findings:?}"
    );
    assert!(
        findings[0].contains("component 2") && findings[0].contains("384 spp"),
        "the finding names the level and the component: {}",
        findings[0]
    );
    // The same run through the whole verdict: justified tolerance 0.1.
    let through_check = verdict(&anchor(HIGH_CAP, 0.1), &levels, &levels[0]);
    assert_eq!(through_check.len(), 1, "{through_check:?}");
    assert!(
        through_check[0].starts_with("synthetic: component 2 bias -0.0099 at cap 256 and 384 spp "),
        "{}",
        through_check[0]
    );
    let clean = ladder_level(96, [0.0; 3], [0.0068, 0.0112, 0.0232]);
    assert!(
        bias_findings("lower cap", 64, &levels, &clean).is_empty(),
        "a lower own cap is read at the high cap alone"
    );
}

/// An excessive bias at any ladder position and in any component reaches the
/// final verdict and is named; a bias exactly at the limit is not one. Dropping a level,
/// reading only the middle one or not calling the bias rule from `check` fails here.
#[test]
fn every_ladder_level_and_component_reaches_the_verdict() {
    let anchor = anchor(HIGH_CAP, 0.20);
    let clean = clean_levels();
    assert_eq!(verdict(&anchor, &clean, &clean[0]), [] as [String; 0]);
    for index in 0..3 {
        for c in 0..3 {
            let sign = if (index + c) % 2 == 0 { 1.0 } else { -1.0 };
            let mut levels = clean;
            let noise = levels[index].noise[c];
            let spp = levels[index].spp;

            levels[index].bias[c] = sign * noise;
            assert_eq!(
                verdict(&anchor, &levels, &levels[0]),
                [] as [String; 0],
                "exactly four standard errors at level {index}, component {c}"
            );

            let bias = sign * 2.0 * noise;
            levels[index].bias[c] = bias;
            let findings = verdict(&anchor, &levels, &levels[0]);
            assert_eq!(findings.len(), 1, "level {index}: {findings:?}");
            let named =
                format!("synthetic: component {c} bias {bias:+.4} at cap 256 and {spp} spp ");
            assert!(findings[0].starts_with(&named), "{}", findings[0]);
        }
    }
}

/// With an own cap below the high cap the ladder carries truncation loss, so
/// only a biased high-cap reference is an energy error.
#[test]
fn a_lower_own_cap_takes_the_bias_from_the_high_cap_reference_alone() {
    let anchor = anchor(64, 0.20);
    let mut levels = clean_levels();
    for level in &mut levels {
        level.max_bounces = 64;
    }
    let high = clean_levels()[0];
    assert_eq!(verdict(&anchor, &levels, &high), [] as [String; 0]);
    for index in 0..3 {
        let mut truncated = levels;
        truncated[index].bias[index] = -2.0 * truncated[index].noise[index];
        assert_eq!(
            verdict(&anchor, &truncated, &high),
            [] as [String; 0],
            "level {index}"
        );
    }
    for c in 0..3 {
        let mut biased = high;
        biased.bias[c] = biased.noise[c];
        assert_eq!(verdict(&anchor, &levels, &biased), [] as [String; 0]);
        biased.bias[c] = -0.0625;
        let findings = verdict(&anchor, &levels, &biased);
        assert_eq!(findings.len(), 1, "{findings:?}");
        let named = format!("synthetic: component {c} bias -0.0625 at cap 256 and 96 spp ");
        assert!(findings[0].starts_with(&named), "{}", findings[0]);
    }
}

/// Writes one measured quantity of component `c` of a level.
type Corrupt = fn(&mut Level, usize, f32);

const QUANTITIES: [(&str, Corrupt); 3] = [
    ("bias", |level, c, value| level.bias[c] = value),
    ("noise", |level, c, value| level.noise[c] = value),
    ("worst run", |level, c, value| level.worst[c] = value),
];

fn invalid(place: &str, quantity: &str, c: usize, value: f32, spp: u32) -> String {
    format!(
        "synthetic: invalid measurement in {place}: {quantity} of component {c} is {value} at \
         cap 256 and {spp} spp"
    )
}

/// A measurement that is `NaN`, infinite or a negative noise is a finding
/// that names it, at every sample count. A comparison with `NaN` is false, so without the
/// validation the middle level gives no finding at all.
#[test]
fn an_invalid_measurement_at_any_level_is_a_finding() {
    let anchor = anchor(HIGH_CAP, 0.125);
    let clean = clean_levels();
    assert_eq!(verdict(&anchor, &clean, &clean[0]), [] as [String; 0]);

    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for index in 0..3 {
            for c in 0..3 {
                for (quantity, corrupt) in QUANTITIES {
                    let mut levels = clean;
                    corrupt(&mut levels[index], c, value);
                    assert_eq!(
                        verdict(&anchor, &levels, &clean[0]),
                        [invalid(
                            &format!("ladder level {index}"),
                            quantity,
                            c,
                            value,
                            clean[index].spp
                        )]
                    );
                }
            }
        }
    }

    // Bias and noise of the same component together: both are named, nothing else.
    let mut levels = clean;
    levels[1].bias[2] = f32::NAN;
    levels[1].noise[2] = f32::NAN;
    assert_eq!(
        verdict(&anchor, &levels, &clean[0]),
        [
            invalid("ladder level 1", "bias", 2, f32::NAN, 384),
            invalid("ladder level 1", "noise", 2, f32::NAN, 384),
        ]
    );

    let mut negative = clean;
    negative[1].noise[0] = -0.015_625;
    assert_eq!(
        verdict(&anchor, &negative, &clean[0]),
        [invalid("ladder level 1", "noise", 0, -0.015_625, 384)]
    );
}

/// The separate high-cap reference of a lower-cap anchor and the truncated
/// share are validated too.
#[test]
fn an_invalid_high_cap_reference_or_truncated_share_is_a_finding() {
    let anchor = anchor(64, 0.125);
    let mut levels = clean_levels();
    for level in &mut levels {
        level.max_bounces = 64;
    }
    let high = clean_levels()[0];
    assert_eq!(verdict(&anchor, &levels, &high), [] as [String; 0]);

    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for c in 0..3 {
            for (quantity, corrupt) in QUANTITIES {
                let mut bad = high;
                corrupt(&mut bad, c, value);
                assert_eq!(
                    verdict(&anchor, &levels, &bad),
                    [invalid("the high-cap reference", quantity, c, value, 96)]
                );
            }
        }
    }
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut bad = high;
        bad.truncated = value;
        assert_eq!(
            verdict(&anchor, &levels, &bad),
            [format!(
                "synthetic: invalid measurement in the high-cap reference: truncated share is \
                 {value} at cap 256 and 96 spp"
            )]
        );
        let mut ladder = levels;
        ladder[2].truncated = value;
        assert_eq!(
            verdict(&anchor, &ladder, &high),
            [format!(
                "synthetic: invalid measurement in ladder level 2: truncated share is {value} \
                 at cap 64 and 1536 spp"
            )]
        );
    }
}

/// One non-finite run among the seeds survives the summary as a non-finite
/// bias, so the verdict refuses it; finite runs keep their hand-computed statistics.
#[test]
fn a_non_finite_seed_error_reaches_the_verdict() {
    // Errors alternating +-1/64: mean 0, variance (16 / 15) / 4096.
    let finite: [[f32; 3]; SEEDS] =
        std::array::from_fn(|seed| [if seed % 2 == 0 { 0.015_625 } else { -0.015_625 }; 3]);
    let level = summarise(&finite, 0.0, HIGH_CAP, 96);
    assert_eq!(level.bias, [0.0; 3]);
    assert!((level.noise[0] - 0.016_137_43).abs() < 1e-6);
    assert_eq!(level.worst, [0.015_625; 3]);

    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut errors = finite;
        errors[7][1] = value;
        let broken = summarise(&errors, 0.0, HIGH_CAP, 96);
        assert!(!broken.bias[1].is_finite(), "{value}");
        let findings = verdict(&anchor(HIGH_CAP, 0.125), &[broken, level, level], &level);
        assert!(
            findings.iter().any(|finding| finding
                .starts_with("synthetic: invalid measurement in ladder level 0: bias")),
            "{findings:?}"
        );
    }
}
