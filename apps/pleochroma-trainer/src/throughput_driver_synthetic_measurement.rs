//! CPU-only workload samples through the production projection probe.

use super::*;
use crate::runner::measurement::{spread, synthetic_split};
use pleochroma_ai::env::{
    ContinuousTierAction, ProjectionProbeConfig, ProjectionProbeReport, run_projection_probe,
};
use std::collections::BTreeMap;

fn config(repeats: usize) -> ProjectionProbeConfig {
    ProjectionProbeConfig {
        max_step_deg: 0.1,
        repeats,
        preservation_policy: pleochroma_cut_core::meet_preservation::PreservationPolicy::RETARGET,
        ..ProjectionProbeConfig::default()
    }
}

#[test]
fn projection_fixture_certifies_a_move_and_reports_a_malformed_action() {
    let split = DatasetSplit::fixture();
    let design = &split.entries[0].design;
    let mut move_deltas = vec![0.0; design.tiers.len()];
    move_deltas[2] = 0.05;
    let actions = [
        ContinuousTierAction::new(move_deltas),
        ContinuousTierAction::new(Vec::new()),
    ];
    let settings = ProjectionProbeConfig {
        max_step_deg: 0.1,
        ..ProjectionProbeConfig::default()
    };
    let report = run_projection_probe(design, &actions, &settings, None).unwrap();
    assert_eq!(projection_failures(&report), [] as [String; 0]);
    let move_attempt = report.actions[0].candidate_first.as_ref().unwrap();
    assert!(move_attempt.accepted && !move_attempt.returned_noop);
    assert_eq!(move_attempt.original_gate_accepts, Some(true));
    assert_eq!(move_attempt.validation_passed, Some(true));
    assert_eq!(report.actions[0].repeat_matches_first, [true, true]);
    assert!(
        report.actions[1]
            .proposal_error
            .as_ref()
            .unwrap()
            .contains("WrongActionLength")
    );
    assert!(report.actions[1].candidate_first.is_none());
    assert!(report.actions[1].candidate_repeats.is_empty());
}

fn driver_args(directory: &std::path::Path, split: &DatasetSplit) -> Args {
    let flags = [
        "--database",
        "unused.sqlite",
        "--output",
        "unused-output",
        "--scenario",
        "projection",
        "--device",
        "cpu",
        "--max-step-deg",
        "0.1",
        "--repeats",
        "2",
    ]
    .map(str::to_owned);
    let mut args = crate::throughput_args::parse(&flags).unwrap().unwrap();
    args.output = directory.join("durable");
    args.entries = Some(split.train.clone());
    args
}

fn with_durable_events(args: &Args, split: &DatasetSplit) -> (f64, Value) {
    let started = Instant::now();
    let output = Output::create(&args.output, &metadata::initial(args)).unwrap();
    let mut completion = Vec::new();
    run_started(
        args,
        output,
        started,
        |session| projection(session, split),
        &mut completion,
    )
    .unwrap();
    let secs = started.elapsed().as_secs_f64();
    let bytes = std::fs::read(args.output.join("summary.json")).unwrap();
    let report: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(report["status"], "complete");
    assert_eq!(report["case_error_count"], 0);
    assert_eq!(report["cases"].as_array().unwrap().len(), split.train.len());
    assert_eq!(
        serde_json::from_slice::<Value>(&completion).unwrap()["event"],
        "run_complete"
    );
    (secs, report)
}

fn without_durable_events(split: &DatasetSplit) -> (f64, Vec<ProjectionProbeReport>) {
    let cfg = config(2);
    let started = Instant::now();
    let reports = split
        .train
        .iter()
        .map(|&entry| run_projection_probe(&split.entries[entry].design, &[], &cfg, None).unwrap())
        .collect();
    (started.elapsed().as_secs_f64(), reports)
}

fn semantic_projection(mut report: Value) -> Value {
    for name in [
        "move_space_setup_ms",
        "cuda_prepare_ms",
        "active_wall_ms",
        "observer_wall_ms",
    ] {
        report.as_object_mut().unwrap().remove(name);
    }
    let timing = |attempt: &mut Value| {
        if let Some(fields) = attempt.as_object_mut() {
            fields.remove("wall_ms");
            fields.remove("verification_wall_ms");
        }
    };
    for action in report["actions"].as_array_mut().unwrap() {
        for name in ["cpu_reference", "candidate_first"] {
            timing(&mut action[name]);
        }
        for attempt in action["candidate_repeats"].as_array_mut().unwrap() {
            timing(attempt);
        }
    }
    report
}

fn projection_counts(reports: &[ProjectionProbeReport]) -> Value {
    let mut attempts = 0;
    let mut accepted = 0;
    let mut noops = 0;
    let mut verified_ms = 0.0;
    let mut reasons = BTreeMap::<_, usize>::new();
    for report in reports {
        assert_eq!(projection_failures(report), [] as [String; 0]);
        assert_eq!(report.candidate_route, "cpu_reference");
        assert!(!report.actions.is_empty());
        for action in &report.actions {
            if let Some(error) = &action.proposal_error {
                *reasons.entry(format!("proposal:{error}")).or_default() += 1;
                continue;
            }
            assert_eq!(action.repeat_matches_first, [true, true]);
            assert_eq!(action.candidate_repeats.len(), 2);
            // The CPU candidate_first aliases the reference. Only actual attempts count.
            for attempt in action.cpu_reference.iter().chain(&action.candidate_repeats) {
                attempts += 1;
                if attempt.accepted {
                    assert_eq!(attempt.validation_passed, Some(true));
                    accepted += 1;
                    noops += usize::from(attempt.returned_noop);
                    verified_ms += attempt.verification_wall_ms;
                } else {
                    *reasons
                        .entry(attempt.refusal_kind.clone().expect("refusal reason"))
                        .or_default() += 1;
                }
            }
        }
    }
    assert!(accepted > noops, "exercise an accepted geometric change");
    json!({"projection_attempts": attempts, "accepted": accepted, "noops": noops,
        "changed": accepted - noops, "refusal_reasons": reasons,
        "serial_original_gate_verification_wall_ms": verified_ms, "triple_counts": null})
}

#[test]
#[ignore = "opt-in CPU projection timing with measured durable diagnostics"]
fn cpu_projection_with_and_without_durable_events() {
    let split = synthetic_split();
    let warmup_started = Instant::now();
    let warmup =
        run_projection_probe(&split.entries[split.train[0]].design, &[], &config(2), None).unwrap();
    let warmup_secs = warmup_started.elapsed().as_secs_f64();
    assert_eq!(projection_failures(&warmup), [] as [String; 0]);
    let mut ratios = Vec::new();
    for repetition in 0..3 {
        let temp = tempfile::tempdir().unwrap();
        let args = driver_args(temp.path(), &split);
        let ((journal_secs, journal), (active_secs, active)) = if repetition % 2 == 0 {
            let journal = with_durable_events(&args, &split);
            (journal, without_durable_events(&split))
        } else {
            let active = without_durable_events(&split);
            (with_durable_events(&args, &split), active)
        };
        let counts = projection_counts(&active);
        let cases = journal["cases"].as_array().unwrap();
        for (without, with) in active.iter().zip(cases) {
            assert_eq!(
                semantic_projection(json!(without)),
                semantic_projection(with["report"].clone())
            );
        }
        let ratio = journal_secs / active_secs;
        ratios.push(ratio);
        println!(
            "{}",
            json!({
                "measurement": "paired_cpu_projection", "repetition": repetition,
                "durable_first": repetition % 2 == 0, "wall_ratio_with_durable_over_without": ratio,
                "corpus": split.recovery_identity(), "synthetic_geometry_keys": split.train.len(),
                "common_fixture_ancestor": true, "warmup_secs": warmup_secs,
                "with_durable_wall_secs": journal_secs, "without_durable_wall_secs": active_secs,
                "cpu_projection_verification_counts": counts,
                "device_utilization": null, "device_peaks": null,
                "build_provenance": journal["build_provenance"],
                "journal_io": journal["journal_io"],
                "cases": active.iter().zip(cases).map(|(direct, recorded)| json!({
                    "entry": recorded["entry"]["index"], "action_count": direct.actions.len(),
                    "setup_ms": direct.move_space_setup_ms, "direct_active_ms": direct.active_wall_ms,
                    "durable_active_ms": recorded["report"]["active_wall_ms"],
                    "durable_observer_ms": recorded["report"]["observer_wall_ms"],
                    "diagnostic_io": recorded["diagnostic_io"],
                })).collect::<Vec<_>>(),
            })
        );
    }
    println!(
        "{}",
        json!({
            "measurement": "paired_cpu_projection_ratio_spread",
            "durable_over_no_durable_wall_ratio": spread(&ratios),
        })
    );
}
