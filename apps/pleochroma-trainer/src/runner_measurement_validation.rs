//! Production validation, with a matched reference-cache comparison at identical weights.

use super::{Algorithm, FAMILIES_PER_SIDE, TrainingRunner, Value, emit, json, spread};
use crate::runner::{EvalCase, EvalReport};
use std::{collections::BTreeSet, time::Instant};

struct Validation {
    report: EvalReport,
    secs: f64,
}

fn validate(runner: &mut TrainingRunner, arm: &str, cache_hit: bool) -> Validation {
    let count = FAMILIES_PER_SIDE;
    let entries = runner.validation_entries(count);
    let held_out_ids: BTreeSet<_> = entries
        .iter()
        .map(|&entry| runner.split.entries[entry].id)
        .collect();
    assert_eq!(held_out_ids.len(), count);
    assert!(entries.iter().all(|entry| runner.split.val.contains(entry)));
    let started = Instant::now();
    let report = runner
        .validate(count)
        .unwrap()
        .expect("validation cohort exists");
    let secs = started.elapsed().as_secs_f64();
    emit_validation(runner, arm, &report, secs);
    assert_eq!(report.failed, 0, "{:?}", report.first_failure);
    assert_eq!(report.designs, count);
    assert_eq!(report.distinct_families, count);
    assert_eq!(
        report
            .cases
            .iter()
            .map(|case| case.design_id)
            .collect::<BTreeSet<_>>(),
        held_out_ids
    );
    assert_eq!(report.noise_cached, cache_hit);
    assert!(report.full_fidelity && report.mean_deployed_score.is_some());
    for case in &report.cases {
        let (before, after) = endpoint(case).expect("missing certified Full endpoint");
        assert!(
            after <= before,
            "the certified endpoint regressed for {}",
            case.design_id
        );
        assert!(
            case.deployment_evaluations.is_some()
                && case.deployment_evaluations_exact == Some(true)
        );
    }
    let matched = report.matched_diagnostic.as_ref().unwrap();
    assert_eq!(matched.pairs.len(), count);
    assert_eq!(matched.independent_train, count);
    assert_eq!(matched.independent_held_out, count);
    assert_eq!(matched.missing_train + matched.missing_held_out, 0);
    assert!(
        matched.unavailable_reason.is_none(),
        "{:?}",
        matched.unavailable_reason
    );
    for pair in &matched.pairs {
        assert!(runner.split.train.contains(&pair.train.entry));
        assert!(runner.split.val.contains(&pair.held_out.entry));
        assert_ne!(pair.train.family, pair.held_out.family);
        assert_eq!(pair.train.contract, pair.held_out.contract);
        assert!(pair.difference.is_some());
    }
    if runner.cfg.algo == Algorithm::Imitation {
        assert!(report.mean_improvement_noise.is_some());
        assert!(
            report
                .cases
                .iter()
                .all(|case| case.noise_reference_cached == cache_hit)
        );
    }
    Validation { report, secs }
}

fn endpoint(case: &EvalCase) -> Option<(f64, f64)> {
    case.deployment_base_score
        .zip(case.deployed_score)
        .filter(|(before, after)| before.is_finite() && after.is_finite())
        .map(|(before, after)| (f64::from(before), f64::from(after)))
}

fn emit_validation(runner: &TrainingRunner, arm: &str, report: &EvalReport, secs: f64) {
    let endpoints = report.cases.iter().filter_map(endpoint).collect::<Vec<_>>();
    let improved = endpoints
        .iter()
        .filter(|(before, after)| before > after)
        .count();
    let deltas = endpoints
        .iter()
        .map(|(before, after)| before - after)
        .collect::<Vec<_>>();
    let steps = report.cases.iter().map(|case| case.steps).sum::<usize>();
    let accepted = report
        .cases
        .iter()
        .map(|case| case.accepted_steps)
        .sum::<usize>();
    let actual_reference_evaluations = report
        .cases
        .iter()
        .filter(|case| !case.noise_reference_cached)
        .filter_map(|case| case.noise_evaluations)
        .sum::<usize>();
    emit(
        "validation_arm",
        json!({
            "algorithm": runner.cfg.algo, "seed": runner.cfg.seed, "arm": arm, "wall_secs": secs,
            "endpoint_count": endpoints.len(), "unmeasured_endpoints": report.cases.len() - endpoints.len(),
            "certified_improvements": improved,
            "certified_endpoints_per_hour": f64::from(u32::try_from(endpoints.len()).unwrap()) * 3600.0 / secs,
            "case_rate": {"steps_per_second": f64::from(u32::try_from(steps).unwrap()) / secs,
                "accepted_per_second": f64::from(u32::try_from(accepted).unwrap()) / secs},
            "full_delta_spread": (!deltas.is_empty()).then(|| spread(&deltas)),
            "time_to_reported_certified_improvement_secs": (improved > 0).then_some(secs),
            "time_note": "first observation at completion of this validation; within-pass latency unavailable",
            "noise_reference_evaluations_executed": actual_reference_evaluations,
            "synthetic_relatedness": "matched geometry keys inherit one fixture; no population uncertainty",
            "observation": report.observation, "failed": report.failed,
            "distinct_geometry_keys": report.distinct_families, "mean_counts": report.mean_counts,
            "mean_full_improvement": report.mean_improvement, "mean_sampled_improvement": report.mean_improvement_sampled,
            "mean_noise_improvement": report.mean_improvement_noise, "noise_cached": report.noise_cached,
            "cases": report.cases.iter().map(case_row).collect::<Vec<_>>(),
            "matched": report.matched_diagnostic.as_ref().map(matched_row),
        }),
    );
}

fn case_row(case: &EvalCase) -> Value {
    json!({
        "design_id": case.design_id, "seed": case.seed, "objective": case.objective,
        "material": [case.source_material.as_str(), case.target_material.as_str()],
        "scores": {"baseline": case.deployment_base_score, "certified": case.deployed_score,
            "sampled": case.sampled_final_score, "noise": case.noise_final_score},
        "evaluations": {"model": case.evaluations, "deployment": case.deployment_evaluations,
            "sampled": case.sampled_evaluations, "noise": case.noise_evaluations},
        "deployment_steps": case.deployment_steps, "accepted_steps": case.accepted_steps,
        "rejections": case.rejections, "failure": case.failure,
    })
}

fn matched_row(report: &crate::stats::matched::MatchedDiagnostic) -> Value {
    json!({
        "geometry_keys": [report.independent_train, report.independent_held_out],
        "unmeasured": [report.missing_train, report.missing_held_out],
        "mean_difference": report.difference,
        "synthetic_key_standard_error": report.cluster_standard_error,
        "unavailable": report.unavailable_reason,
        "pairs": report.pairs.iter().map(|pair| json!({
            "seed": pair.seed, "geometry_keys": [pair.train.family, pair.held_out.family],
            "entries": [pair.train.entry, pair.held_out.entry],
            "drops": [pair.train.drop, pair.held_out.drop], "difference": pair.difference,
            "steps": [pair.train.steps, pair.held_out.steps],
            "evaluations": [pair.train.evaluations, pair.held_out.evaluations],
            "failures": [pair.train.failure.as_deref(), pair.held_out.failure.as_deref()],
        })).collect::<Vec<_>>(),
    })
}

fn comparable_case(case: &EvalCase) -> Value {
    let mut row = serde_json::to_value(case).unwrap();
    for field in [
        "elapsed_seconds",
        "model_seconds",
        "oracle_seconds",
        "references_cached",
        "noise_reference_cached",
        "oracle_reference_cached",
    ] {
        row.as_object_mut().unwrap().remove(field);
    }
    row
}

fn assert_same_quality(left: &Validation, right: &Validation) {
    assert_eq!(
        left.report.observation.as_ref().unwrap().weights,
        right.report.observation.as_ref().unwrap().weights
    );
    assert_eq!(left.report.cases.len(), right.report.cases.len());
    for (a, b) in left.report.cases.iter().zip(&right.report.cases) {
        assert_eq!(
            comparable_case(a),
            comparable_case(b),
            "validation case {}",
            a.design_id
        );
    }
    assert_eq!(
        json!(left.report.matched_diagnostic),
        json!(right.report.matched_diagnostic)
    );
}

pub(super) struct Effects {
    pub(super) cold_overlap: f64,
    pub(super) cached_reference: Option<f64>,
    pub(super) combined: Option<f64>,
}

pub(super) fn paired(
    control: &mut TrainingRunner,
    current: &mut TrainingRunner,
    control_first: bool,
) -> Effects {
    let (a, b) = if control_first {
        let control = validate(control, "sync_each_cold_reference", false);
        (
            control,
            validate(current, "production_overlap_cold_reference", false),
        )
    } else {
        let current = validate(current, "production_overlap_cold_reference", false);
        (
            validate(control, "sync_each_cold_reference", false),
            current,
        )
    };
    assert_same_quality(&a, &b);
    let mut effects = Effects {
        cold_overlap: b.secs / a.secs,
        cached_reference: None,
        combined: None,
    };
    let mut ratios = json!({
        "seed": control.cfg.seed, "algorithm": control.cfg.algo,
        "cold_overlap_over_sync_each_elapsed": effects.cold_overlap,
    });
    if control.cfg.algo == Algorithm::Imitation {
        let a_warm = validate(control, "sync_each_warm_reference", true);
        let b_warm = validate(current, "production_overlap_warm_reference", true);
        assert_same_quality(&a, &a_warm);
        assert_same_quality(&b, &b_warm);
        assert_same_quality(&a, &b_warm);
        effects.cached_reference = Some(a_warm.secs / a.secs);
        effects.combined = Some(b_warm.secs / a.secs);
        ratios["cached_over_cold_elapsed_sync_each"] = json!(effects.cached_reference);
        ratios["cached_over_cold_elapsed_overlap"] = json!(b_warm.secs / b.secs);
        ratios["combined_overlap_cached_over_sync_each_cold_elapsed"] = json!(effects.combined);
    }
    emit("paired_validation", ratios);
    effects
}
