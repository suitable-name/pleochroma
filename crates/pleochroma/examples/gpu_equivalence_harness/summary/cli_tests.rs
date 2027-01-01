use super::*;

#[test]
fn focused_transport_mode_is_explicit_and_does_not_break_json_pairing() {
    assert!(!parse_cli([]).unwrap().transport_regressions);
    let args = [
        "--transport-regressions",
        "--json",
        "run.json",
        "--date",
        "2026-10-23",
    ];
    let options = parse_cli(args.map(str::to_owned)).unwrap();
    assert!(options.transport_regressions);
    assert!(
        parse_cli(["--transport-regressions", "--json", "run.json"].map(str::to_owned)).is_err()
    );
    let header = RunHeader {
        suite: "transport_regressions",
        date: "2026-10-23",
        build_id: "test",
        adapter: "test",
        driver: "test",
        driver_info: "test",
        features: &[],
    };
    let json = Recorder::new().to_json(&header, true);
    assert!(json.contains("\"suite\": \"transport_regressions\""));
}

/// A check that compared nothing fails (the ULP reporters use the same
/// [`check_verdict`]), and every named check appears in the JSON.
#[test]
fn a_check_with_zero_comparisons_fails_and_every_check_is_named_in_the_json() {
    assert!(check_verdict(1, true));
    assert!(!check_verdict(0, true));
    assert!(!check_verdict(5, false));
    let mut recorder = Recorder::new();
    recorder.checks.push(CheckRecord {
        name: "layout echo".to_owned(),
        comparisons: 16,
        passed: true,
    });
    let header = RunHeader {
        suite: "full",
        date: "2026-11-20",
        build_id: "test",
        adapter: "test",
        driver: "test",
        driver_info: "test",
        features: &[],
    };
    let json = recorder.to_json(&header, true);
    assert!(json.contains("{ \"name\": \"layout echo\", \"comparisons\": 16, \"passed\": true }"));
    assert!(recorder.verdict(true, false).contains("1 named checks"));
}

/// A check the build leaves out (no `stone-shadow`) is listed in the JSON and on the
/// verdict line and is not counted as a passed check.
#[test]
fn a_skipped_check_is_listed_and_never_counted_as_passed() {
    let mut recorder = Recorder::new();
    recorder.skipped.push(SkippedRecord {
        name: "tray shadow lookup".to_owned(),
        reason: NO_STONE_SHADOW.to_owned(),
    });
    let header = RunHeader {
        suite: "full",
        date: "2026-12-11",
        build_id: "test",
        adapter: "test",
        driver: "test",
        driver_info: "test",
        features: &[],
    };
    let json = recorder.to_json(&header, true);
    assert!(json.contains("\"skipped_checks\": [\n    { \"name\": \"tray shadow lookup\""));
    assert!(
        json.contains("\"checks\": [\n\n  ]"),
        "no check was recorded as run"
    );
    let verdict = recorder.verdict(true, false);
    assert!(verdict.starts_with("FAILED"));
    assert!(json.contains("\"passed\": false"));
    assert!(verdict.contains("0 named checks"));
    assert!(verdict.contains("1 check(s) SKIPPED, not qualified: tray shadow lookup"));
}
