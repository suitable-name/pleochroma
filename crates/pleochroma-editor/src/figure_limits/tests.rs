//! The limits and the noise bands have one definition each. What the
//! limits do is tested where they judge (`verdict`, `ri_range`, `verdict::pattern_note`,
//! `metric_deltas`, `live_deltas`, `baseline_view`); their values are pinned here.

use super::{
    BRILLIANCE_CHECK_BELOW_PCT, BRILLIANCE_MARGIN_POINTS, BRILLIANCE_PROBLEM_BELOW_PCT,
    EXTINCTION_CHECK_PCT, EXTINCTION_FLAG_PCT, EXTINCTION_LIMIT_PCT, EXTINCTION_MARGIN_POINTS,
    EXTINCTION_PROBLEM_PCT, FIGURE_LIMITS_VERSION, MIN_SHARE_PCT, NEARLY_ALL_PCT,
    REFLECTION_GONE_PCT, WINDOWING_CHECK_PCT, WINDOWING_FLAG_PCT, WINDOWING_LIMIT_PCT,
    WINDOWING_MARGIN_POINTS, WINDOWING_PROBLEM_PCT, WINDOWING_TILT_CHECK_PCT,
    WINDOWING_TILT_PROBLEM_PCT,
};
use pleochroma_cut_core::explore::sense::{S5_TABLE_UP_LIMIT_PCT, S5_TILT_LIMIT_PCT};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The limits that live in `figure_limits.rs` alone.
const MOVED_LIMITS: [&str; 18] = [
    "WINDOWING_CHECK_PCT",
    "WINDOWING_PROBLEM_PCT",
    "WINDOWING_CHECK_READS_TILT",
    "WINDOWING_TILT_CHECK_PCT",
    "WINDOWING_TILT_PROBLEM_PCT",
    "EXTINCTION_CHECK_PCT",
    "EXTINCTION_PROBLEM_PCT",
    "BRILLIANCE_CHECK_BELOW_PCT",
    "BRILLIANCE_PROBLEM_BELOW_PCT",
    "WINDOWING_LIMIT_PCT",
    "WINDOWING_MARGIN_POINTS",
    "BRILLIANCE_MARGIN_POINTS",
    "EXTINCTION_LIMIT_PCT",
    "EXTINCTION_MARGIN_POINTS",
    "MIN_SHARE_PCT",
    "NEARLY_ALL_PCT",
    "REFLECTION_GONE_PCT",
    "FIGURE_LIMITS_VERSION",
];

fn source_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn read(relative: &str) -> String {
    let path = source_root().join(relative);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn rust_files(folder: &Path, found: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(folder).expect("a readable source folder");
    for entry in entries {
        let path = entry.expect("a readable entry").path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

/// The names of the constants `source` defines.
fn constants(source: &str) -> Vec<&str> {
    let keyword = concat!("con", "st ");
    source
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let line = line.strip_prefix("pub(crate) ").unwrap_or(line);
            let line = line.strip_prefix("pub(super) ").unwrap_or(line);
            let line = line.strip_prefix("pub ").unwrap_or(line);
            line.strip_prefix(keyword)?.split(':').next()
        })
        .collect()
}

/// No module that judges a figure defines a limit or a band of its own, and nothing names a
/// cell count of one measuring grid. Fails when a module holds a copy.
#[test]
fn every_limit_and_band_is_defined_once() {
    let home = read("figure_limits.rs");
    let defined = constants(&home);
    for name in MOVED_LIMITS {
        assert!(
            defined.contains(&name),
            "{name} is defined in figure_limits"
        );
    }
    for file in [
        "verdict.rs",
        "ri_range.rs",
        "verdict/pattern_note.rs",
        "metric_deltas.rs",
    ] {
        let source = read(file);
        for name in constants(&source) {
            assert!(!MOVED_LIMITS.contains(&name), "{file} defines {name}");
        }
    }
    for file in ["metric_deltas.rs", "live_deltas.rs"] {
        let source = read(file);
        for name in constants(&source) {
            for ending in ["_NOISE_POINTS", "_NOISE_RELATIVE", "_NOISE_FLOOR"] {
                assert!(!name.ends_with(ending), "{file} defines {name}");
            }
        }
    }
    assert!(
        constants(&read("figure_change.rs")).contains(&"ASET_NOISE_POINTS"),
        "control: the scan reads the constants of the table"
    );

    let mut files = Vec::new();
    rust_files(&source_root(), &mut files);
    assert!(
        files.len() > 100,
        "the whole crate is read: {}",
        files.len()
    );
    for path in files {
        let source = fs::read_to_string(&path).expect("a readable source file");
        for needle in [
            concat!("TABLE_UP_DISC", "_CELLS"),
            concat!("POINTS_PER", "_CELL"),
        ] {
            assert!(
                !source.contains(needle),
                "{} names {needle}",
                path.display()
            );
        }
    }
}

/// Every limit holds the value of the reviewed calibration table, and the Design Paths
/// copies hold the two windowing Checks.
///
/// Fails when a limit or a copy moves, and when a limit is added without a row here.
#[test]
fn the_limits_are_the_calibrated_ones() {
    let table: [(&str, f32, f32); 18] = [
        ("WINDOWING_CHECK_PCT", WINDOWING_CHECK_PCT, 15.0),
        ("WINDOWING_PROBLEM_PCT", WINDOWING_PROBLEM_PCT, 28.0),
        ("WINDOWING_TILT_CHECK_PCT", WINDOWING_TILT_CHECK_PCT, 16.0),
        (
            "WINDOWING_TILT_PROBLEM_PCT",
            WINDOWING_TILT_PROBLEM_PCT,
            31.0,
        ),
        ("EXTINCTION_CHECK_PCT", EXTINCTION_CHECK_PCT, 33.0),
        ("EXTINCTION_PROBLEM_PCT", EXTINCTION_PROBLEM_PCT, 53.0),
        (
            "BRILLIANCE_CHECK_BELOW_PCT",
            BRILLIANCE_CHECK_BELOW_PCT,
            27.0,
        ),
        (
            "BRILLIANCE_PROBLEM_BELOW_PCT",
            BRILLIANCE_PROBLEM_BELOW_PCT,
            12.0,
        ),
        ("WINDOWING_LIMIT_PCT", WINDOWING_LIMIT_PCT, 16.0),
        ("WINDOWING_MARGIN_POINTS", WINDOWING_MARGIN_POINTS, 8.0),
        ("BRILLIANCE_MARGIN_POINTS", BRILLIANCE_MARGIN_POINTS, 8.0),
        ("EXTINCTION_LIMIT_PCT", EXTINCTION_LIMIT_PCT, 32.0),
        ("EXTINCTION_MARGIN_POINTS", EXTINCTION_MARGIN_POINTS, 10.0),
        ("MIN_SHARE_PCT", MIN_SHARE_PCT, 7.5),
        ("NEARLY_ALL_PCT", NEARLY_ALL_PCT, 95.0),
        ("REFLECTION_GONE_PCT", REFLECTION_GONE_PCT, 5.0),
        ("WINDOWING_FLAG_PCT", WINDOWING_FLAG_PCT, 10.0),
        ("EXTINCTION_FLAG_PCT", EXTINCTION_FLAG_PCT, 9.0),
    ];
    for (name, found, reviewed) in table {
        assert_eq!(found.to_bits(), reviewed.to_bits(), "{name}: {found}");
    }
    let home = read("figure_limits.rs");
    let defined: Vec<&str> = constants(&home)
        .into_iter()
        .filter(|name| name.ends_with("_PCT") || name.ends_with("_POINTS"))
        .collect();
    let pinned: Vec<&str> = table.iter().map(|&(name, ..)| name).collect();
    assert_eq!(defined, pinned);

    assert_eq!(S5_TABLE_UP_LIMIT_PCT.to_bits(), 15.0_f32.to_bits());
    assert_eq!(S5_TILT_LIMIT_PCT.to_bits(), 16.0_f32.to_bits());
}

/// A hand-sorted sample straddles the strict threshold and has distinct 19th and 20th readings.
#[test]
fn the_hand_rank_keeps_tied_and_unavailable_readings_out_of_flags() {
    use crate::{
        retarget::metrics::MetricColumn,
        verdict::{Level, ReasonKind, SolveFacts, VerdictInputs, evaluate},
    };

    let measured = [
        0.0_f32, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0,
        14.0, 15.0, 15.0, 16.0, 18.125, 31.0,
    ];
    let p95 = |sorted: &[f32]| {
        let rank = (95 * sorted.len()).div_ceil(100);
        rank.checked_sub(1)
            .and_then(|index| sorted.get(index))
            .copied()
    };
    assert!(p95(&[]).is_none());
    let rank_19 = p95(&measured).expect("a measured sample");
    assert_eq!(rank_19.to_bits(), 18.125_f32.to_bits());
    assert_eq!(measured[19].to_bits(), 31.0_f32.to_bits());
    let twice_p95 = 2.0 * rank_19;
    assert!(36.2 < twice_p95);
    assert!(twice_p95 <= 36.3);

    let mut flagged = [0; 2];
    let mut available = 0;
    for reading in measured.into_iter().map(Some).chain([None, Some(f32::NAN)]) {
        let inputs = VerdictInputs {
            solve: SolveFacts::Closed,
            ..VerdictInputs::default()
        }
        .with_optics(reading.map(|windowing_pct| MetricColumn {
            windowing_pct,
            brilliance_pct: 70.0,
            extinction_pct: 5.0,
            extinct_by_head_pct: None,
        }));
        available += usize::from(inputs.optics.is_some());
        let verdict = evaluate(&inputs);
        for reason in verdict.reasons {
            assert_eq!(reason.kind, ReasonKind::OpticalWindowing);
            match reason.level {
                Level::Good => panic!("a windowing flag must be Check or Problem"),
                Level::Check => flagged[0] += 1,
                Level::Problem => flagged[1] += 1,
            }
        }
    }
    assert_eq!(available, 20);
    assert_eq!(flagged, [2, 1]);
}

/// A Check comes before its Problem, above for windowing and extinction and below for
/// brilliance.
///
/// Fails when two limits of a figure coincide or change places.
#[test]
fn every_check_limit_comes_before_its_problem_limit() {
    for (check, problem) in [
        (WINDOWING_CHECK_PCT, WINDOWING_PROBLEM_PCT),
        (WINDOWING_TILT_CHECK_PCT, WINDOWING_TILT_PROBLEM_PCT),
        (EXTINCTION_CHECK_PCT, EXTINCTION_PROBLEM_PCT),
        (BRILLIANCE_PROBLEM_BELOW_PCT, BRILLIANCE_CHECK_BELOW_PCT),
    ] {
        assert!(check < problem, "{check} and {problem}");
    }
}

/// The card flags each use their own calibrated threshold.
#[test]
fn the_flag_limits_differ_between_windowing_and_extinction() {
    assert!((WINDOWING_FLAG_PCT - 10.0).abs() < f32::EPSILON);
    assert!((EXTINCTION_FLAG_PCT - 9.0).abs() < f32::EPSILON);
    assert_eq!(FIGURE_LIMITS_VERSION, 2);
}
