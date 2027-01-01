//! Independent checks of the reviewed noise bands and the comparisons that use them.

use pleochroma::color::metrics::PatternFigures;

use crate::{
    metric_deltas::{DeltaMetric, Tone, judge},
    optimize_view::pattern_result_rows,
};

use super::{
    ASET_NOISE_POINTS, BRILLIANCE_NOISE_POINTS, CONTRAST_NOISE_POINTS, EXTINCTION_NOISE_POINTS,
    FIRE_NOISE_FLOOR, FIRE_NOISE_RELATIVE, OPTIMIZE_PATTERN_ROW_NOISE_POINTS, PATTERN_NOISE_POINTS,
    SCINTILLATION_NOISE_POINTS, SHAPE_NOISE_POINTS, TILT_NOISE_POINTS, WINDOWING_NOISE_POINTS,
    YIELD_NOISE_POINTS, fire_band,
};

mod reviewed;

const HOME: &str = include_str!("../figure_change.rs");

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// Standard / 48, rated table-up figures.
    Rating,
    /// Standard / 64, table-up anchored rock stack.
    RockStack,
    /// Standard / 48, complete means of the displayed ranges.
    CompleteTilt,
    /// Standard / 48, the same ranges read by reusing the complete 90 degree profile.
    ReusedTilt,
    /// Standard / 48, single Windowing rows at fixed tilts.
    AnchoredTilt,
    /// Standard / 24.
    Screening,
    /// Sun / 48, table up.
    Sun,
    /// Light Tent / 48, table up.
    Tent,
    /// Standard / 48, common poses including estimates.
    CommonTilt,
}

struct Input {
    name: &'static str,
    scope: Scope,
    p95: f64,
    rounded: f64,
}

impl Input {
    const fn new(name: &'static str, scope: Scope, p95: f64, rounded: f64) -> Self {
        Self {
            name,
            scope,
            p95,
            rounded,
        }
    }
}

struct Band {
    name: &'static str,
    actual: f64,
    expected: f64,
    steps_per_unit: f64,
    inputs: &'static [Input],
    scopes: &'static [Scope],
    count: usize,
    limiting_input: &'static str,
}

const RATING: &[Scope] = &[Scope::Rating];
const PATTERN: &[Scope] = &[Scope::Rating, Scope::RockStack];
const TILT: &[Scope] = &[Scope::CompleteTilt, Scope::ReusedTilt, Scope::AnchoredTilt];

const MEASURED: [Band; 11] = [
    Band {
        name: "BRILLIANCE_NOISE_POINTS",
        actual: BRILLIANCE_NOISE_POINTS,
        expected: 6.0,
        steps_per_unit: 10.0,
        inputs: reviewed::BRILLIANCE,
        scopes: RATING,
        count: 1,
        limiting_input: "brilliance_pct",
    },
    Band {
        name: "WINDOWING_NOISE_POINTS",
        actual: WINDOWING_NOISE_POINTS,
        expected: 6.0,
        steps_per_unit: 10.0,
        inputs: reviewed::WINDOWING,
        scopes: RATING,
        count: 1,
        limiting_input: "windowing_pct",
    },
    Band {
        name: "EXTINCTION_NOISE_POINTS",
        actual: EXTINCTION_NOISE_POINTS,
        expected: 7.2,
        steps_per_unit: 10.0,
        inputs: reviewed::EXTINCTION,
        scopes: RATING,
        count: 1,
        limiting_input: "extinction_pct",
    },
    Band {
        name: "SCINTILLATION_NOISE_POINTS",
        actual: SCINTILLATION_NOISE_POINTS,
        expected: 5.3,
        steps_per_unit: 10.0,
        inputs: reviewed::SCINTILLATION,
        scopes: RATING,
        count: 1,
        limiting_input: "scintillation_pct",
    },
    Band {
        name: "CONTRAST_NOISE_POINTS",
        actual: CONTRAST_NOISE_POINTS,
        expected: 5.0,
        steps_per_unit: 10.0,
        inputs: reviewed::CONTRAST,
        scopes: RATING,
        count: 1,
        limiting_input: "contrast",
    },
    Band {
        name: "ASET_NOISE_POINTS",
        actual: ASET_NOISE_POINTS,
        expected: 6.8,
        steps_per_unit: 10.0,
        inputs: reviewed::ASET,
        scopes: RATING,
        count: 4,
        limiting_input: "aset_red_pct",
    },
    Band {
        name: "FIRE_NOISE_RELATIVE",
        actual: FIRE_NOISE_RELATIVE,
        expected: 0.46,
        steps_per_unit: 100.0,
        inputs: reviewed::FIRE_RELATIVE,
        scopes: RATING,
        count: 1,
        limiting_input: "fire_index",
    },
    Band {
        name: "FIRE_NOISE_FLOOR",
        actual: FIRE_NOISE_FLOOR,
        expected: 3.3,
        steps_per_unit: 10.0,
        inputs: reviewed::FIRE_ABSOLUTE,
        scopes: RATING,
        count: 1,
        limiting_input: "fire_index",
    },
    Band {
        name: "TILT_NOISE_POINTS",
        actual: TILT_NOISE_POINTS,
        expected: 2.6,
        steps_per_unit: 10.0,
        inputs: reviewed::TILT,
        scopes: TILT,
        count: 40,
        limiting_input: "tilt_at_20_windowing_pct",
    },
    Band {
        name: "PATTERN_NOISE_POINTS",
        actual: PATTERN_NOISE_POINTS,
        expected: 29.1,
        steps_per_unit: 10.0,
        inputs: reviewed::PATTERN,
        scopes: PATTERN,
        count: 13,
        limiting_input: "pattern_center_light_mix",
    },
    Band {
        name: "OPTIMIZE_PATTERN_ROW_NOISE_POINTS",
        actual: OPTIMIZE_PATTERN_ROW_NOISE_POINTS,
        expected: 30.0,
        steps_per_unit: 1.0,
        inputs: reviewed::OPTIMIZE,
        scopes: PATTERN,
        count: 4,
        limiting_input: "pattern_center_light_mix",
    },
];

const SOLID: [(&str, f64, f64, &str); 2] = [
    (
        "SHAPE_NOISE_POINTS",
        SHAPE_NOISE_POINTS,
        0.2,
        "so no ray grid enters it",
    ),
    (
        "YIELD_NOISE_POINTS",
        YIELD_NOISE_POINTS,
        0.1,
        "a ratio of two volumes, not a count",
    ),
];

fn rank(count: usize) -> usize {
    (95 * count).div_ceil(100)
}

fn p95(samples: &[f64]) -> Option<f64> {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted.get(rank(sorted.len()).checked_sub(1)?).copied()
}

/// Apply the display step after doubling. Compare in the original units to keep a rounded
/// multiplication near an exact boundary from introducing or losing a whole step.
fn rounded_upward(p95: f64, steps_per_unit: f64) -> f64 {
    let minimum = 2.0 * p95;
    let steps = (minimum * steps_per_unit).floor();
    let candidate = steps / steps_per_unit;
    if candidate < minimum {
        (steps + 1.0) / steps_per_unit
    } else {
        candidate
    }
}

fn limiting_inputs(inputs: &[&Input]) -> Option<(f64, Vec<&'static str>)> {
    let peak = inputs.iter().map(|input| input.p95).max_by(f64::total_cmp)?;
    let names = inputs
        .iter()
        .filter(|input| input.p95.to_bits() == peak.to_bits())
        .map(|input| input.name)
        .collect();
    Some((peak, names))
}

#[test]
fn the_noise_bands_are_the_measured_ones() {
    for band in &MEASURED {
        let name = band.name;
        let selected: Vec<&Input> = band
            .inputs
            .iter()
            .filter(|input| band.scopes.contains(&input.scope))
            .collect();
        assert_eq!(selected.len(), band.count, "{name}");
        for input in band.inputs {
            let item = input.name;
            let rounded = rounded_upward(input.p95, band.steps_per_unit);
            assert_eq!(rounded.to_bits(), input.rounded.to_bits(), "{name}: {item}");
            assert!(rounded >= 2.0 * input.p95, "{name}: {item}");
        }
        let (peak, winners) = limiting_inputs(&selected).expect("an applicable P95");
        assert_eq!(winners, [band.limiting_input], "{name}");
        let measured = rounded_upward(peak, band.steps_per_unit);
        assert_eq!(band.actual.to_bits(), measured.to_bits(), "{name}");
        assert_eq!(band.actual.to_bits(), band.expected.to_bits(), "{name}");
    }
}

#[test]
fn the_solid_bands_keep_their_own_geometry_basis_and_each_band_is_pinned() {
    for (name, found, expected, basis) in SOLID {
        assert_eq!(found.to_bits(), expected.to_bits(), "{name}");
        assert!(HOME.contains(basis), "{basis}");
    }
    let mut defined: Vec<_> = HOME
        .lines()
        .filter_map(|line| {
            line.strip_prefix(concat!("pub con", "st "))?
                .split(':')
                .next()
        })
        .filter(|name| {
            ["_NOISE_POINTS", "_NOISE_RELATIVE", "_NOISE_FLOOR"]
                .iter()
                .any(|ending| name.ends_with(ending))
        })
        .collect();
    let mut pinned: Vec<_> = MEASURED
        .iter()
        .map(|band| band.name)
        .chain(SOLID.iter().map(|(name, ..)| *name))
        .collect();
    defined.sort_unstable();
    pinned.sort_unstable();
    assert_eq!(defined, pinned);
}

#[test]
fn the_rank_uses_nineteen_of_twenty_and_twenty_of_twenty_one() {
    let mut sample = vec![9.0, 1.23];
    sample.extend((1..=18_u32).map(|step| 0.05 * f64::from(step)));
    assert_eq!(rank(sample.len()), 19);
    let Some(measured) = p95(&sample) else {
        panic!("the 20-value sample has a P95");
    };
    assert_eq!(measured.to_bits(), 1.23_f64.to_bits());
    sample.push(10.0);
    assert_eq!(rank(sample.len()), 20);
    assert_eq!(p95(&sample).map(f64::to_bits), Some(9.0_f64.to_bits()));
    assert_eq!(p95(&[0.4; 20]).map(f64::to_bits), Some(0.4_f64.to_bits()));

    assert_eq!(rounded_upward(measured, 10.0).to_bits(), 2.5_f64.to_bits());
    assert!(2.4 < 2.0 * measured, "rounding down violates the floor");
    assert_eq!(rounded_upward(1.2, 10.0).to_bits(), 2.4_f64.to_bits());
    assert_eq!(
        rounded_upward(1.2_f64.next_up(), 10.0).to_bits(),
        2.5_f64.to_bits(),
    );
}

#[test]
fn the_calibration_distinguishes_measured_zeros_from_missing_pairs() {
    let mut zeros = vec![0.0; 19];
    zeros.push(5.0);
    assert_eq!(p95(&zeros).map(f64::to_bits), Some(0.0_f64.to_bits()));
    assert_eq!(p95(&[]), None);

    let pairs = [
        (Some(0.0_f64), Some(4.0)),
        (Some(8.0), Some(0.0)),
        (Some(4.0), Some(4.0)),
        (None, Some(0.0)),
        (Some(0.0), None),
    ];
    let mut absolute = Vec::new();
    let mut relative = Vec::new();
    for (ordinary, shifted) in pairs {
        if let Some((before, after)) = ordinary.zip(shifted) {
            let difference = (after - before).abs();
            absolute.push(difference.to_bits());
            if before > 0.0 {
                relative.push((difference / before).to_bits());
            }
        }
    }
    assert_eq!(absolute, [4.0_f64, 8.0, 0.0].map(f64::to_bits));
    assert_eq!(relative, [1.0_f64, 0.0].map(f64::to_bits));
    assert_eq!(rank(3_076), 2_923);
    assert_eq!(rank(3_027), 2_876);
}

#[test]
fn tilt_includes_both_complete_populations_and_the_fixed_angles() {
    let in_scope = |scope| reviewed::TILT.iter().filter(move |input| input.scope == scope);
    assert_eq!(in_scope(Scope::CompleteTilt).count(), 18);
    assert_eq!(in_scope(Scope::ReusedTilt).count(), 18);
    assert_eq!(in_scope(Scope::AnchoredTilt).count(), 4);
    assert_eq!(in_scope(Scope::CommonTilt).count(), 1);
    for (complete, reused) in in_scope(Scope::CompleteTilt).zip(in_scope(Scope::ReusedTilt)) {
        assert_eq!(
            complete.name.strip_prefix("complete/"),
            reused.name.strip_prefix("reuse_90_complete/"),
        );
        assert_eq!(complete.p95.to_bits(), reused.p95.to_bits());
    }

    let means: Vec<_> = in_scope(Scope::CompleteTilt)
        .chain(in_scope(Scope::ReusedTilt))
        .collect();
    let (peak, inputs) = limiting_inputs(&means).expect("complete mean readings");
    assert_eq!(rounded_upward(peak, 10.0).to_bits(), 1.6_f64.to_bits());
    assert_eq!(
        inputs,
        [
            "complete/tilt_mean_extinction_pct/15",
            "reuse_90_complete/tilt_mean_extinction_pct/15",
        ],
    );
    assert_eq!(limiting_inputs(&[]), None);
}

#[test]
fn the_screening_and_nonstandard_strata_do_not_set_display_bands() {
    for (inputs, steps_per_unit, rating, larger) in [
        (reviewed::BRILLIANCE, 10.0, 6.0_f64, 113.9_f64),
        (reviewed::FIRE_ABSOLUTE, 10.0, 3.3, 45.2),
        (reviewed::FIRE_RELATIVE, 100.0, 0.46, 3.36),
    ] {
        let candidate = |scope| {
            inputs
                .iter()
                .find(|input| input.scope == scope)
                .map(|input| rounded_upward(input.p95, steps_per_unit))
                .expect("a reviewed stratum")
        };
        assert_eq!(candidate(Scope::Rating).to_bits(), rating.to_bits());
        assert_eq!(candidate(Scope::Sun).to_bits(), larger.to_bits());
        assert!(candidate(Scope::Screening) > rating);
        assert!(candidate(Scope::Tent) > rating);
        assert!(candidate(Scope::Sun) > rating);
    }
}

#[test]
fn the_fire_band_is_inclusive_at_zero_and_fifty() {
    assert_eq!(fire_band(0.0).to_bits(), 3.3_f64.to_bits());
    assert_eq!(fire_band(5.0).to_bits(), 3.3_f64.to_bits());
    assert_eq!(fire_band(50.0).to_bits(), 23.0_f64.to_bits());
    for (before, after, tone) in [
        (0.0, 0.0, Tone::Same),
        (0.0, 3.3_f32.next_down(), Tone::Same),
        (0.0, 3.3, Tone::Same),
        (0.0, 3.3_f32.next_up(), Tone::Better),
        (50.0, 73.0_f32.next_down(), Tone::Same),
        (50.0, 73.0, Tone::Same),
        (50.0, 73.0_f32.next_up(), Tone::Better),
        (50.0, 27.0_f32.next_up(), Tone::Same),
        (50.0, 27.0, Tone::Same),
        (50.0, 27.0_f32.next_down(), Tone::Worse),
        (50.0, 0.0, Tone::Worse),
    ] {
        let result = judge(DeltaMetric::Fire, before, after, false).expect("a measured pair");
        assert_eq!(result.tone, tone, "{before} to {after}");
        assert_eq!(result.change.to_bits(), (after - before).to_bits());
    }
    assert_eq!(judge(DeltaMetric::Fire, 0.0, f32::NAN, false), None);
    assert_eq!(judge(DeltaMetric::Fire, f32::NAN, 0.0, false), None);
}

#[test]
fn optimize_compares_whole_displayed_endpoints() {
    let pattern = PatternFigures::default();
    let figures = Some((&pattern, &pattern));
    let inside = pattern_result_rows(figures, Some((20.51, 50.99)));
    assert_eq!(inside[0].label, "Contrast");
    assert_eq!(inside[0].before, "21");
    assert_eq!(inside[0].after, "51 (+30, same)");
    assert_eq!(inside[0].direction, 0);

    let outside = pattern_result_rows(figures, Some((20.49, 50.51)));
    assert_eq!(outside[0].before, "20");
    assert_eq!(outside[0].after, "51 (+31, better)");
    assert_eq!(outside[0].direction, 1);

    let reversed = pattern_result_rows(figures, Some((50.51, 20.49)));
    assert_eq!(reversed[0].after, "20 (-31, worse)");
    assert_eq!(reversed[0].direction, -1);

    let missing = pattern_result_rows(figures, Some((f32::NAN, 50.51)));
    assert!(!missing.iter().any(|row| row.label == "Contrast"));
}
