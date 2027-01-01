//! Regression coverage for complete and incomplete exploration reports.

use super::{args_from, field, json, run_of, text, three_paths};
use pleochroma::observation::{ObservationReason, ObservationStatus};
use pleochroma_cut_core::explore::{ExploreObservations, FinalistObservationBatch, ScoredOn};
use serde_json::Value;

pub(super) const fn measured_base() -> ExploreObservations {
    ExploreObservations {
        base: ObservationStatus::Measured,
        finalist_batches: Vec::new(),
    }
}

#[test]
fn a_missing_base_is_not_a_zero_score_or_a_clear_weakness_check() {
    let args = args_from(&["explore", "a.psdd"]);
    let mut result = three_paths(30);
    result.observations.base = ObservationStatus::Unavailable(ObservationReason::NoHits);
    let run = run_of(&args, &result);

    let json: Value = serde_json::from_str(&json::report(&run)).expect("valid JSON");
    assert_eq!(json["observations"]["base"]["status"], "unavailable");
    assert_eq!(json["observations"]["base"]["reason"], "no_hits");
    assert!(json["base"].is_null());
    assert!(json["weaknesses"].is_null());
    assert!(json["scored_on"].is_null());
    assert_eq!(json["paths"].as_array().map(Vec::len), Some(0));

    let report = text::report(&run);
    assert_eq!(
        field(&report, "Result"),
        "Base observation unavailable (no samples hit the stone)."
    );
    assert!(!report.contains("Weaknesses"), "{report}");
    assert!(!report.contains("Your design ("), "{report}");
    assert!(!report.contains("Utility"), "{report}");

    let csv = json::csv(&run);
    let mut lines = csv.lines();
    let header = lines.next().expect("header").split(',').collect::<Vec<_>>();
    let base = lines
        .next()
        .expect("base row")
        .split(',')
        .collect::<Vec<_>>();
    let cell = |key| {
        base[header
            .iter()
            .position(|&column| column == key)
            .expect("column")]
    };
    assert_eq!(base[0], "0");
    assert_eq!(cell("table_up_brilliance_pct"), "");
    assert_eq!(cell("tier_count"), "");
    assert_eq!(cell("observation_status"), "unavailable");
    assert_eq!(cell("observation_reason"), "no_hits");
    assert!(lines.next().is_none());
}

#[test]
fn finalist_reports_keep_each_scoring_attempt_and_the_measured_paths() {
    let args = args_from(&["explore", "a.psdd"]);
    let mut result = three_paths(30);
    result.observations.finalist_batches = vec![
        FinalistObservationBatch {
            step: 1,
            scored_on: ScoredOn::Worker("alpha".to_owned()),
            statuses: vec![ObservationStatus::Failed(ObservationReason::ScorerUnavailable); 4],
        },
        FinalistObservationBatch {
            step: 1,
            scored_on: ScoredOn::ThisComputer,
            statuses: vec![
                ObservationStatus::Measured,
                ObservationStatus::Measured,
                ObservationStatus::Measured,
                ObservationStatus::Estimated(ObservationReason::PartialCoverage),
                ObservationStatus::Unavailable(ObservationReason::NoHits),
                ObservationStatus::Cancelled(ObservationReason::CallerStopped),
            ],
        },
    ];
    let run = run_of(&args, &result);
    let json: Value = serde_json::from_str(&json::report(&run)).expect("valid JSON");
    let batches = &json["observations"]["finalist_batches"];
    assert_eq!(json["observations"]["base"]["status"], "measured");
    assert_eq!(json["paths"].as_array().map(Vec::len), Some(3));
    assert_eq!(json["paths"][0]["figures"]["table_up_brilliance_pct"], 91.0);
    assert_eq!(json["tried"]["worse"], json["tried"]["other_without_path"]);
    assert_eq!(batches[0]["scored_on"], "worker:alpha");
    assert_eq!(batches[0]["measured"], 0);
    assert_eq!(batches[0]["expected"], 4);
    assert_eq!(batches[0]["statuses"][0]["status"], "failed");
    assert_eq!(batches[0]["statuses"][0]["reason"], "scorer_unavailable");
    assert_eq!(batches[1]["scored_on"], "this_computer");
    assert_eq!(batches[1]["measured"], 3);
    assert_eq!(batches[1]["expected"], 6);
    assert_eq!(batches[1]["statuses"][3]["status"], "estimated");
    assert_eq!(batches[1]["statuses"][4]["status"], "unavailable");
    assert_eq!(batches[1]["statuses"][5]["status"], "cancelled");

    let report = text::report(&run);
    for phrase in [
        "Step 1 on render server alpha measured 0 of 4 finalists.",
        "4 failed (the scorer was unavailable).",
        "Step 1 on this computer measured 3 of 6 finalists.",
        "1 estimated (some required samples were missing).",
        "1 unavailable (no samples hit the stone).",
        "1 cancelled (the run was stopped).",
    ] {
        assert!(report.contains(phrase), "{report}");
    }

    let csv = json::csv(&run);
    assert_eq!(csv.lines().count(), 5, "{csv}");
    assert!(csv.starts_with("path,move,move_id,addresses,utility,model_version,"));
    assert!(csv.contains("scorer_unavailable"), "{csv}");
    assert!(csv.contains("caller_stopped"), "{csv}");
}
