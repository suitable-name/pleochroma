//! Tests of the run recorder's JSON (the bigger ones live here to keep `summary.rs` small).

use pleochroma::renderer::gpu::self_check_error::SelfCheckError;

use super::*;

fn header() -> RunHeader<'static> {
    RunHeader {
        suite: "full",
        date: "2026-12-11",
        build_id: "test",
        adapter: "test",
        driver: "test",
        driver_info: "test",
        features: &[],
    }
}

fn ulp_record(passed: bool) -> UlpRecord {
    UlpRecord {
        tier: UlpTier::Tier2,
        label: "f".to_owned(),
        comparisons: 4,
        max_genuine_ulp: 1,
        max_raw_ulp: 1,
        exempted: 0,
        budget: Some(2),
        passed,
    }
}

/// A family with no recorded check reports `null` in the JSON, never a vacuous
/// `"within_budget": true`; a family with a failed check reports `false`.
#[test]
fn an_empty_ulp_family_is_null_and_a_failed_one_is_not_within_budget() {
    let mut recorder = Recorder::new();
    assert!(recorder.tier_json(UlpTier::Furnace).ends_with(": null"));
    assert!(recorder.tier_json(UlpTier::Tier2).ends_with(": null"));
    recorder.ulp.push(ulp_record(true));
    assert!(
        recorder
            .tier_json(UlpTier::Tier2)
            .contains("\"within_budget\": true")
    );
    assert!(recorder.tier_json(UlpTier::Furnace).ends_with(": null"));
    recorder.ulp.push(ulp_record(false));
    assert!(
        recorder
            .tier_json(UlpTier::Tier2)
            .contains("\"within_budget\": false")
    );
}

/// The JSON names the adapter and the stage ends of every production frame renderer,
/// once per distinct value, so a committed run shows whether the staged or the single kernel
/// was qualified and on which adapter.
#[test]
fn frame_renderer_adapter_and_stage_ends_are_recorded_once_each() {
    let mut recorder = Recorder::new();
    recorder.note_frame_renderer("Radeon 780M (Vulkan)", &[8, 16]);
    recorder.note_frame_renderer("Radeon 780M (Vulkan)", &[8, 16]);
    recorder.note_frame_renderer("Radeon 780M (Vulkan)", &[]);
    let json = recorder.to_json(&header(), true);
    assert!(json.contains("\"frame_renderer_adapters\": [\"Radeon 780M (Vulkan)\"]"));
    assert!(json.contains("\"frame_renderer_stage_ends\": [\"8,16\", \"\"]"));
}

/// A group that panics is recorded as failed with its panic text, the run fails, and the
/// groups after it still run. The group names are unique to
/// this test and the JSON is read for them only.
#[test]
fn a_panicking_group_is_recorded_as_failed_and_later_groups_still_run() {
    let later_ran = std::cell::Cell::new(false);
    let mut recorder = Recorder::new();
    let passed = run_groups(
        &mut recorder,
        vec![
            group("panicking_group", |_| panic!("a rejected dispatch")),
            group("later_group", |rec| {
                later_ran.set(true);
                Ok(record_check(rec, "later probe", 1, true))
            }),
        ],
    );
    assert!(!passed, "a panicking group fails the run");
    assert!(later_ran.get(), "the group after the panic ran");
    let json = recorder.to_json(&header(), passed);
    let entry = |name: &str| {
        json.lines()
            .find(|line| line.contains(&format!("\"name\": \"{name}\"")))
            .map_or_else(
                || panic!("the JSON has a groups entry for {name}"),
                str::to_owned,
            )
    };
    let panicked = entry("panicking_group");
    assert!(panicked.contains("\"passed\": false"), "{panicked}");
    assert!(
        panicked.contains("\"panic\": \"a rejected dispatch\""),
        "{panicked}"
    );
    let later = entry("later_group");
    assert!(later.contains("\"passed\": true"), "{later}");
    assert!(later.contains("\"panic\": null"), "{later}");
    assert!(later.contains("\"error\": null"), "{later}");
}

/// A self-check that could not run (`Err(SelfCheckError)`) is recorded as a failed group whose
/// `error` entry carries the text naming the check, not as a panic, and the groups after it still
/// run. The test owns its recorder.
#[test]
fn a_group_whose_self_check_errors_is_recorded_as_failed_with_the_error_text() {
    let later_ran = std::cell::Cell::new(false);
    let mut recorder = Recorder::new();
    let passed = run_groups(
        &mut recorder,
        vec![
            group("t_error_group", |_| {
                Err(SelfCheckError::new(
                    "dispersion::run: the dispatch failed: the GPU did not accept the submission",
                ))
            }),
            group("t_error_later_group", |rec| {
                later_ran.set(true);
                Ok(record_check(rec, "later probe", 1, true))
            }),
        ],
    );
    assert!(!passed, "an erroring self-check fails the run");
    assert!(later_ran.get(), "the group after the error ran");
    let json = recorder.to_json(&header(), passed);
    let entry = |name: &str| {
        json.lines()
            .find(|line| line.contains(&format!("\"name\": \"{name}\"")))
            .map_or_else(
                || panic!("the JSON has a groups entry for {name}"),
                str::to_owned,
            )
    };
    let failed = entry("t_error_group");
    assert!(failed.contains("\"passed\": false"), "{failed}");
    assert!(failed.contains("\"panic\": null"), "{failed}");
    assert!(
        failed.contains("\"error\": \"dispersion::run: the dispatch failed:"),
        "{failed}"
    );
    assert!(entry("t_error_later_group").contains("\"passed\": true"));
}

/// The verdict line is built from what the run recorded, and a failed run says so without
/// the pass text.
#[test]
fn the_verdict_line_counts_what_was_recorded() {
    let mut recorder = Recorder::new();
    recorder.ulp.push(ulp_record(true));
    recorder.groups.push(GroupRecord {
        name: "g",
        passed: true,
        panic: None,
        error: None,
        children: vec![Probe::measured("fixture_probe", 1, Some(true), None)],
    });
    let line = recorder.verdict(true, false);
    assert!(line.contains("1 groups"));
    assert!(line.contains("1 ULP checks"));
    assert!(recorder.verdict(false, false).starts_with("FAILED"));
}
