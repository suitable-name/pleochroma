//! Tests of the result types: the placeholders, what the conversion from observations keeps,
//! the figure groups of the observed record, the coverage rule of a pose and the energy
//! figures of the pose's own sky and head.

use glam::Vec3;

use super::{
    super::{
        aset::AsetAreaShares,
        evaluate::placeholder_metrics,
        ledger::{BudgetSink, ladder_pairs},
    },
    *,
};
use crate::color::metrics::{Head, Leaf, LeafKind, LedgerSink, Sky};

/// The placeholders carry no figure group and say that there was no geometry. Fails when a
/// placeholder holds a budget, a ladder or another group, which would read as a measurement.
#[test]
fn placeholders_carry_no_budget() {
    let metrics = placeholder_metrics();
    assert_eq!(metrics.active_energy, None);
    assert_eq!(metrics.budget, None);
    assert_eq!(metrics.appearance, None);
    assert_eq!(metrics.ladder, None);
    assert_eq!(
        metrics.status,
        Some(ObservationStatus::Unavailable(
            ObservationReason::NoGeometry
        ))
    );
    assert!(!metrics.measured);
}

/// A d-line observation with `value` under `coverage`, without Fire and Scintillation.
const fn observed(
    value: Option<DLineMetrics>,
    coverage: ObservationCoverage,
) -> ObservedOpticalMetrics {
    ObservedOpticalMetrics {
        d_line: Observation { value, coverage },
        fire_and_scintillation: Observation::unavailable(ObservationReason::NotRequested, 0),
    }
}

/// The display type keeps the status of the d-line observation, with values or without.
/// Fails when the reason is dropped, when the reason of the placeholder (no geometry) replaces
/// the observed one, or when a measured zero reads as unmeasured.
#[test]
fn a_display_result_keeps_the_measurement_status() {
    let zero = zeroed();
    let partial = ObservationStatus::Estimated(ObservationReason::PartialCoverage);
    let cases = [
        (
            Some(zero),
            ObservationCoverage::new(ObservationStatus::Measured, 1, 1),
            true,
        ),
        (Some(zero), ObservationCoverage::new(partial, 1, 2), false),
        (
            None,
            ObservationCoverage::unavailable(ObservationReason::NoHits, 0),
            false,
        ),
        (
            None,
            ObservationCoverage::unavailable(ObservationReason::MissingReference, 4),
            false,
        ),
    ];
    for (value, coverage, measured) in cases {
        let metrics = observed(value, coverage).into_display();
        assert_eq!(metrics.status, Some(coverage.status));
        assert_eq!(metrics.measured, measured);
        // A value is carried as it is; without one the display default stays.
        let brilliance: f32 = if value.is_some() { 0.0 } else { 85.0 };
        assert_eq!(metrics.brilliance_pct.to_bits(), brilliance.to_bits());
        assert_eq!(metrics.active_energy, None);
        assert_eq!(metrics.budget, None);
        assert_eq!(metrics.appearance, None);
        assert_eq!(metrics.ladder, None);
    }
}

/// A d-line record whose every figure is a zero and which holds none of the four groups.
const fn zeroed() -> DLineMetrics {
    DLineMetrics {
        brilliance_pct: 0.0,
        windowing_pct: 0.0,
        extinction_pct: 0.0,
        doubling_arcmin: 0.0,
        aset: AsetAreaShares {
            red_pct: 0.0,
            green_pct: 0.0,
            blue_pct: 0.0,
            leak_pct: 0.0,
            lost_pct: 0.0,
            contrast: 0.0,
        },
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
    }
}

/// A d-line record whose four groups hold distinct numbers.
const fn filled() -> DLineMetrics {
    DLineMetrics {
        brilliance_pct: 61.0,
        windowing_pct: 62.0,
        extinction_pct: 63.0,
        doubling_arcmin: 0.5,
        aset: AsetAreaShares {
            red_pct: 1.5,
            green_pct: 2.5,
            blue_pct: 3.5,
            leak_pct: 4.5,
            lost_pct: 5.5,
            contrast: 6.5,
        },
        active_energy: Some(ActiveEnergy {
            brilliance_pct: 11.0,
            glare_pct: 12.0,
            brightness_pct: 23.0,
            head_shadow_pct: 13.0,
            unresolved_pct: 0.5,
            samples: 14,
            unresolved_bounds_error: true,
        }),
        budget: Some(LightBudget {
            brilliance_pct: 21.0,
            glare_pct: 22.0,
            head_shadow_pct: 23.0,
            leak_pct: 24.0,
            dark_sky_pct: 9.5,
            unresolved_pct: 0.5,
            samples: 25,
        }),
        appearance: Some(FaceAppearance {
            lit_pct: 31.0,
            window_pct: 32.0,
            extinct_pct: 37.0,
            extinct_by_head_pct: 33.0,
        }),
        ladder: Some(HeadLadder {
            brilliance: [41.0, 42.0, 43.0, 44.0, 45.0],
            glare: [1.0, 2.0, 3.0, 4.0, 5.0],
            sky_brightness: [51.0, 52.0, 53.0],
        }),
    }
}

const MEASURED_ONCE: ObservationCoverage =
    ObservationCoverage::new(ObservationStatus::Measured, 1, 1);

/// A record written without the four groups still reads, with none of them. Fails when
/// a group is required or is read back as a figure of zero.
#[test]
fn an_observed_record_without_the_new_fields_still_reads() {
    let text = r#"
[d_line]
status = "measured"
valid_samples = 1
expected_samples = 1

[d_line.value]
brilliance_pct = 61.0
windowing_pct = 62.0
extinction_pct = 63.0
doubling_arcmin = 0.5

[d_line.value.aset]
red_pct = 1.5
green_pct = 2.5
blue_pct = 3.5
leak_pct = 4.5
lost_pct = 5.5
contrast = 6.5

[fire_and_scintillation]
status = "unavailable"
reason = "not_requested"
valid_samples = 0
expected_samples = 1
"#;
    let decoded: ObservedOpticalMetrics = toml::from_str(text).expect("decodes");
    let value = decoded.d_line.value.expect("a measured record");
    assert_eq!(value.brilliance_pct.to_bits(), 61.0_f32.to_bits());
    assert_eq!(value.active_energy, None);
    assert_eq!(value.budget, None);
    assert_eq!(value.appearance, None);
    assert_eq!(value.ladder, None);
}

/// Fails when a group is not written or does not read back as it was.
#[test]
fn the_four_groups_round_trip() {
    let record = observed(Some(filled()), MEASURED_ONCE);
    let encoded = toml::to_string(&record).expect("serializes");
    let decoded: ObservedOpticalMetrics = toml::from_str(&encoded).expect("decodes");
    assert_eq!(decoded, record);
}

/// A measured zero, an unavailable observation and a failed one each read back as they were.
/// Fails when a zero reads as absent, or an absence as a zero.
#[test]
fn a_measured_zero_and_an_absence_round_trip() {
    let zero_fire = FireAndScintillation {
        fire_index: 0.0,
        scintillation_pct: Some(0.0),
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
    };
    let failed = ObservationStatus::Failed(ObservationReason::NonFinite);
    for record in [
        ObservedOpticalMetrics {
            d_line: Observation::unavailable(ObservationReason::NoHits, 0),
            fire_and_scintillation: Observation::unavailable(ObservationReason::NoHits, 0),
        },
        ObservedOpticalMetrics {
            d_line: Observation::new(Some(zeroed()), MEASURED_ONCE),
            fire_and_scintillation: Observation::new(Some(zero_fire), MEASURED_ONCE),
        },
        ObservedOpticalMetrics {
            d_line: Observation::new(Some(zeroed()), MEASURED_ONCE),
            fire_and_scintillation: Observation {
                value: None,
                coverage: ObservationCoverage::new(failed, 0, 1),
            },
        },
    ] {
        let encoded = toml::to_string(&record).expect("serializes");
        let decoded: ObservedOpticalMetrics = toml::from_str(&encoded).expect("decodes");
        assert_eq!(decoded, record);
    }
}

/// Every number of the zone shares is checked, one at a time. Fails when `is_finite` leaves one
/// out, so that a record with it decodes.
#[test]
fn every_number_of_the_zone_shares_is_checked() {
    let encoded = toml::to_string(&observed(Some(filled()), MEASURED_ONCE)).expect("serializes");
    let valid: toml::Value = toml::from_str(&encoded).expect("valid TOML");
    let names = [
        "red_pct",
        "green_pct",
        "blue_pct",
        "leak_pct",
        "lost_pct",
        "contrast",
    ];
    for name in names {
        let mut corrupted = valid.clone();
        let aset = corrupted
            .get_mut("d_line")
            .and_then(|d_line| d_line.get_mut("value"))
            .and_then(|value| value.get_mut("aset"))
            .and_then(toml::Value::as_table_mut)
            .expect("the zone shares are written");
        // The list above is every number the table holds.
        assert_eq!(aset.len(), names.len());
        let before = aset.insert(name.to_string(), toml::Value::Float(f64::NAN));
        assert!(before.is_some(), "{name}");
        let text = toml::to_string(&corrupted).expect("encodes the corrupted record");
        assert!(
            toml::from_str::<ObservedOpticalMetrics>(&text).is_err(),
            "{name}"
        );
    }
}

/// Fails when a budget share that is no number passes as finite.
#[test]
fn a_non_finite_budget_is_not_finite() {
    let mut value = filled();
    assert!(value.is_finite());
    let budget = value.budget.as_mut().expect("the fixture has a budget");
    budget.dark_sky_pct = f32::NAN;
    assert!(!value.is_finite());
    let record = Observation::new(Some(value), MEASURED_ONCE);
    assert_eq!(
        record.coverage.status,
        ObservationStatus::Failed(ObservationReason::NonFinite)
    );
    assert!(record.value.is_none());
}

/// Makes the float number `left` of `value` (counted in order) no number.
fn poison_float(value: &mut toml::Value, left: &mut usize) -> bool {
    match value {
        toml::Value::Float(number) => {
            if *left == 0 {
                *number = f64::NAN;
                return true;
            }
            *left -= 1;
            false
        }
        toml::Value::Array(items) => items.iter_mut().any(|item| poison_float(item, left)),
        toml::Value::Table(table) => table.iter_mut().any(|(_, item)| poison_float(item, left)),
        _ => false,
    }
}

/// Every number of all four groups is checked, one at a time, the array entries of the
/// ladder included. Fails when `is_finite` leaves one out, so that a record with it decodes.
#[test]
fn every_number_of_the_four_groups_is_checked() {
    let encoded = toml::to_string(&observed(Some(filled()), MEASURED_ONCE)).expect("serializes");
    let valid: toml::Value = toml::from_str(&encoded).expect("valid TOML");
    // The floats of the types: 5 energy figures, 6 budget shares, 4 areas, 5 + 5 + 3 rungs.
    for (group, floats) in [
        ("active_energy", 5),
        ("budget", 6),
        ("appearance", 4),
        ("ladder", 13),
    ] {
        for index in 0..=floats {
            let mut corrupted = valid.clone();
            let table = corrupted
                .get_mut("d_line")
                .and_then(|d_line| d_line.get_mut("value"))
                .and_then(|value| value.get_mut(group))
                .expect("the group is written");
            let mut left = index;
            let poisoned = poison_float(table, &mut left);
            // One index past the last float changes nothing: the count above is complete.
            assert_eq!(poisoned, index < floats, "{group} {index}");
            let text = toml::to_string(&corrupted).expect("encodes the corrupted record");
            let decoded = toml::from_str::<ObservedOpticalMetrics>(&text);
            assert_eq!(decoded.is_err(), poisoned, "{group} {index}");
        }
    }
}

const fn counts(expected: u32, hit: u32, valid: u32, invalid: u32) -> RayCounts {
    RayCounts {
        expected,
        hit,
        valid,
        invalid,
    }
}

/// The one coverage rule. Fails when one of its four cases changes its status, reason
/// or counts, or when a sample that misses the stone counts as missing coverage.
#[test]
fn coverage_keeps_its_rules_after_the_move() {
    let partial = ObservationStatus::Estimated(ObservationReason::PartialCoverage);
    let non_finite = ObservationStatus::Failed(ObservationReason::NonFinite);
    assert_eq!(
        ray_coverage(counts(4, 0, 0, 0)),
        ObservationCoverage::unavailable(ObservationReason::NoHits, 0)
    );
    assert_eq!(
        ray_coverage(counts(3, 3, 0, 3)),
        ObservationCoverage::new(non_finite, 0, 3)
    );
    assert_eq!(
        ray_coverage(counts(3, 3, 2, 1)),
        ObservationCoverage::new(partial, 2, 3)
    );
    assert_eq!(
        ray_coverage(counts(4, 3, 3, 0)),
        ObservationCoverage::new(ObservationStatus::Measured, 3, 3)
    );
}

/// Broken counts and unusable samples give no coverage that reads as a measured zero,
/// and a figure of a partial pose is the mean of its valid cells. Fails when counts that
/// contradict each other pass, or when the invalid cell enters the denominator.
#[test]
fn invalid_coverage_never_becomes_zero() {
    let refused = ObservationStatus::Failed(ObservationReason::InvalidInput);
    for broken in [
        // More hits than samples.
        counts(2, 3, 2, 0),
        // More invalid samples than samples.
        counts(2, 2, 0, 3),
        // More valid and invalid samples than hits.
        counts(3, 3, 3, 1),
        counts(3, 2, 3, 0),
        counts(u32::MAX, u32::MAX, u32::MAX, 1),
    ] {
        let coverage = ray_coverage(broken);
        assert_eq!(coverage.status, refused, "{broken:?}");
        assert_eq!(coverage.valid_samples, 0, "{broken:?}");
    }

    // Two cells on the stone under the standard sky without a head: one sends all its light
    // to the zenith, so its Brilliance is 100; the other has a weight that is no number.
    let mut sink = BudgetSink::new(Vec3::Y, [(Sky::standard(), Head::none())]);
    let good = [leaf(Vec3::Y, 1.0, LeafKind::Refracted)];
    let bad = [leaf(Vec3::Y, f32::NAN, LeafKind::Refracted)];
    sink.cell(0, 0, &good, &[], &[], 0.0);
    sink.cell(1, 0, &bad, &[], &[], 0.0);
    let reading = sink.finish();
    let records = reading.records.expect("one cell is valid");
    near(records[0].brilliance_pct, 100.0);
    let coverage = ray_coverage(counts(
        reading.on_stone,
        reading.on_stone,
        reading.samples,
        reading.on_stone - reading.samples,
    ));
    assert_eq!(
        coverage,
        ObservationCoverage::new(
            ObservationStatus::Estimated(ObservationReason::PartialCoverage),
            1,
            2,
        )
    );
}

/// Fire is carried when Scintillation is absent, a measured zero of both stays measured,
/// and nothing is measured without an observation. Fails when an absent Scintillation reads
/// as measured, or takes the measured Fire with it.
#[test]
fn fire_stays_measured_without_scintillation() {
    let with = |value: Option<FireAndScintillation>, coverage| {
        ObservedOpticalMetrics {
            d_line: Observation::unavailable(ObservationReason::NoHits, 0),
            fire_and_scintillation: Observation::new(value, coverage),
        }
        .into_display()
    };
    let fire_only = FireAndScintillation {
        fire_index: 7.0,
        scintillation_pct: None,
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
    };
    let metrics = with(Some(fire_only), MEASURED_ONCE);
    assert_eq!(metrics.fire_index.to_bits(), 7.0_f32.to_bits());
    assert!(metrics.fire_measured);
    assert!(!metrics.fire_and_scintillation_measured);
    // The neutral value of the placeholders.
    assert_eq!(metrics.scintillation_pct.to_bits(), 75.0_f32.to_bits());

    let zero = FireAndScintillation {
        fire_index: 0.0,
        scintillation_pct: Some(0.0),
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
    };
    let metrics = with(Some(zero), MEASURED_ONCE);
    assert!(metrics.fire_measured && metrics.fire_and_scintillation_measured);
    assert_eq!(metrics.scintillation_pct.to_bits(), 0.0_f32.to_bits());

    let absent = ObservationCoverage::unavailable(ObservationReason::NotRequested, 1);
    let metrics = with(None, absent);
    assert!(!metrics.fire_measured && !metrics.fire_and_scintillation_measured);

    let broken = FireAndScintillation {
        fire_index: 7.0,
        scintillation_pct: Some(f32::NAN),
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
    };
    let record = Observation::new(Some(broken), MEASURED_ONCE);
    assert_eq!(
        record.coverage.status,
        ObservationStatus::Failed(ObservationReason::NonFinite)
    );
}

/// A record written with a Scintillation reads it, and one without reads `None`.
#[test]
fn a_scintillation_left_out_reads_as_absent() {
    let with: FireAndScintillation =
        toml::from_str("fire_index = 7.0\nscintillation_pct = 40.0\n").expect("decodes");
    assert_eq!(with.scintillation_pct, Some(40.0));
    let without: FireAndScintillation = toml::from_str("fire_index = 7.0\n").expect("decodes");
    assert_eq!(without.scintillation_pct, None);
}

/// A record of Fire and Scintillation whose other figures are absent.
const fn bare_fire() -> FireAndScintillation {
    FireAndScintillation {
        fire_index: 7.0,
        scintillation_pct: Some(40.0),
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
    }
}

/// Fails when the finiteness of a record reads Fire and Scintillation alone.
#[test]
fn a_non_finite_fire_field_is_not_finite() {
    assert!(bare_fire().is_finite());
    for value in [f32::NAN, f32::INFINITY] {
        let spread = FireAndScintillation {
            fire_spread_deg: Some(value),
            ..bare_fire()
        };
        assert!(!spread.is_finite(), "{value}");
        let unpaired = FireAndScintillation {
            fire_unpaired_pct: Some(value),
            ..bare_fire()
        };
        assert!(!unpaired.is_finite(), "{value}");
    }
}

/// Fails when the finiteness of a record does not read the rock difference.
#[test]
fn a_non_finite_rock_difference_is_not_finite() {
    for (rock_difference, finite) in [
        (None, true),
        (Some(0.0), true),
        (Some(f32::INFINITY), false),
        (Some(f32::NAN), false),
    ] {
        let record = FireAndScintillation {
            rock_difference,
            ..bare_fire()
        };
        assert_eq!(record.is_finite(), finite, "{rock_difference:?}");
    }
}

/// F2, F5: fails when a record without the fields is refused or reads them as zero, or a
/// measured zero is read back as absent.
#[test]
fn the_fire_fields_left_out_read_as_absent() {
    let old: FireAndScintillation = toml::from_str("fire_index = 7.0\n").expect("decodes");
    assert_eq!(old.fire_unpaired_pct, None);
    assert_eq!(old.fire_spread_deg, None);
    assert_eq!(old.rock_difference, None);

    for figure in [None, Some(0.0), Some(1.25)] {
        let record = FireAndScintillation {
            fire_unpaired_pct: figure,
            fire_spread_deg: figure,
            rock_difference: figure,
            ..bare_fire()
        };
        let text = toml::to_string(&record).expect("encodes");
        let read: FireAndScintillation = toml::from_str(&text).expect("decodes");
        assert_eq!(read, record, "{figure:?}");
    }
}

/// The direction `deg` degrees from `+Y`, toward `+X`.
fn tilted(deg: f32) -> Vec3 {
    let (sin, cos) = deg.to_radians().sin_cos();
    Vec3::new(sin, cos, 0.0)
}

const fn leaf(dir: Vec3, weight: f32, kind: LeafKind) -> Leaf {
    Leaf {
        dir,
        weight,
        exit_cos: 1.0,
        len: 0.0,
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

fn near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 1.0e-3, "{actual} != {expected}");
}

/// The energy figures of the pose's sky and head are a record of their own, not a rung of
/// the ladder. Fails when the conversion mixes up two figures, drops whether the unresolved
/// share bounds the error, or when a rung of the ladder could stand in for them.
///
/// One cell, seen from `+Y`, under the fading dome (`L` = cosine to the eye, no budget) with a
/// hard head of 12 degrees: a refracted leaf at 60 degrees with weight 1/2, refracted leaves at
/// 13 and at 11 degrees with 1/8 each, a glare leaf at 60 degrees with 1/8, and 1/8
/// unresolved. The head blocks the leaf at 11 degrees only, so Brilliance is
/// `100 (0.5 cos 60 + 0.125 cos 13)` = `25 + 12.5 * 0.9743701` = 37.17963, Glare
/// `100 * 0.125 * 0.5` = 6.25, head shadow `12.5 * cos 11` = `12.5 * 0.9816272` = 12.27034.
#[test]
fn active_energy_is_not_a_ladder_sample() {
    let leaves = [
        leaf(tilted(60.0), 0.5, LeafKind::Refracted),
        leaf(tilted(13.0), 0.125, LeafKind::Refracted),
        leaf(tilted(11.0), 0.125, LeafKind::Refracted),
        leaf(tilted(-60.0), 0.125, LeafKind::Glare),
    ];
    let sky = Sky::fading_dome();
    let rungs = ladder_pairs(&sky).expect("a dome has a ladder");
    let pairs = std::iter::once((sky, Head::hard(12.0))).chain(rungs);
    let mut sink = BudgetSink::new(Vec3::Y, pairs);
    sink.cell(0, 0, &leaves, &[], &[], 0.125);
    let records = sink.finish().records.expect("one cell is on the stone");

    let active = ActiveEnergy::from(&records[0]);
    near(active.brilliance_pct, 37.179_63);
    near(active.glare_pct, 6.25);
    near(active.brightness_pct, 43.429_63);
    near(active.head_shadow_pct, 12.270_34);
    near(active.unresolved_pct, 12.5);
    assert_eq!(active.samples, 1);
    assert!(active.unresolved_bounds_error);
    assert_eq!(records[0].budget, None);

    let ladder = HeadLadder::from_records(&records[1..]).expect("a record per ladder pair");
    // No head: both narrow leaves are seen, `37.17963 + 12.27034`.
    near(ladder.brilliance[0], 49.449_97);
    // The soft head of 16 degrees hides both: the leaf at 60 degrees is left.
    near(ladder.brilliance[2], 25.0);
    for rung in ladder.brilliance {
        assert!((rung - active.brilliance_pct).abs() > 1.0, "{rung}");
    }
}
