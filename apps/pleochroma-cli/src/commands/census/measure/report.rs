//! Verdict, preservation, look, branch and timing columns of a census row.

use super::{Cell, Job, Row};
use pleochroma::geometry::meet_solver::SolveError;
use pleochroma_cut_core::{
    Design, LookGuard, LookReport, ShapeLimitKind,
    meet_preservation::{
        BranchDiagnosis, MeetPreservationBaseline, PreservationFacts, SearchDiagnostics,
    },
};
use pleochroma_editor::retarget::{
    metrics::{MetricColumn, RetargetMetrics},
    plan::tier_display_names,
    validity::{InvalidReason, RetargetStrategy, RetargetValidity, ValidityStatus},
};
use std::time::Duration;

/// The guard the look of a result is read by: the one of Optimize's "Keep the Design's Look".
const LOOK_GUARD: LookGuard = LookGuard::DEFAULT;

const fn status_word(status: ValidityStatus) -> &'static str {
    match status {
        ValidityStatus::Valid => "valid",
        ValidityStatus::Invalid => "invalid",
        ValidityStatus::Unchecked => "unchecked",
    }
}

const fn strategy_word(strategy: RetargetStrategy) -> &'static str {
    match strategy {
        RetargetStrategy::Unchanged => "unchanged",
        RetargetStrategy::Failed => "failed",
        RetargetStrategy::AnglesOnly => "angles_only",
        RetargetStrategy::Anchored => "anchored",
        RetargetStrategy::AnchoredRefit => "anchored_refit",
        RetargetStrategy::Optimized => "optimized",
    }
}

/// Stable keys for the reasons column. The key distinguishes a failed original
/// capture, projection or candidate check even when their explanations coincide.
const fn reason_kind(reason: &InvalidReason) -> &'static str {
    match reason {
        InvalidReason::Preservation(_) => "preservation",
        InvalidReason::ProjectionFailed(_) => "projection_failed",
        InvalidReason::BaselineUnavailable(_) => "baseline_unavailable",
        InvalidReason::MissingBaseline => "missing_baseline",
        InvalidReason::MissingValidation => "missing_validation",
        InvalidReason::DeliveryFailed { .. } => "delivery_failed",
        InvalidReason::IncomparableDesigns => "incomparable_designs",
        InvalidReason::PlaneLimit | InvalidReason::Solve(SolveError::TooManyPlanes { .. }) => {
            "plane_limit"
        }
        InvalidReason::Solve(_) => "solve",
        InvalidReason::Incomplete(_) => "incomplete",
        InvalidReason::DoesNotSolve(_) => "does_not_solve",
        InvalidReason::Optics(_) => "optics",
        InvalidReason::NotClosed => "not_closed",
        InvalidReason::GirdleGone => "girdle_gone",
        InvalidReason::GirdleTooThin { .. } => "girdle_too_thin",
        InvalidReason::GirdleThinAtCorners { .. } => "girdle_thin_at_corners",
        InvalidReason::FlatOffGirdle { .. } => "flat_off_girdle",
        InvalidReason::TierLost { .. } => "tier_lost",
        InvalidReason::TierPartlyLost { .. } => "tier_partly_lost",
        InvalidReason::FacetsTooSmall { .. } => "facets_too_small",
        InvalidReason::RelationFails(_) => "relation_fails",
    }
}

pub(super) fn reason_texts(validity: &RetargetValidity) -> Vec<String> {
    validity
        .reasons
        .iter()
        .map(|reason| {
            format!(
                "{}:{}",
                reason_kind(reason),
                reason.message().replace('\n', " ")
            )
        })
        .collect()
}

fn brilliance(column: Option<MetricColumn>) -> Cell {
    Cell::opt(column.map(|column| f64::from(column.brilliance_pct)))
}

pub(super) fn set_verdict(row: &mut Row, validity: &RetargetValidity, metrics: &RetargetMetrics) {
    row.set("status", Cell::text(status_word(validity.status)));
    row.set("strategy", Cell::text(strategy_word(validity.strategy)));
    row.set(
        "girdle_step",
        Cell::opt(validity.figures.girdle_thickened_percent),
    );
    row.set("score_before", brilliance(metrics.current_in_current));
    row.set(
        "score_unchanged_in_target",
        brilliance(metrics.current_in_target),
    );
    row.set("score_after", brilliance(metrics.retargeted_in_target));
}

pub(super) fn set_facts(row: &mut Row, facts: &PreservationFacts) {
    row.set("preserved_meets", Cell::int(facts.original_meets));
    row.set("added_meets", Cell::int(facts.added_meets));
    row.set(
        "max_residual_norm",
        Cell::num(facts.max_normalized_residual),
    );
}

pub(super) fn set_deltas(
    row: &mut Row,
    baseline: &MeetPreservationBaseline,
    candidate: Option<&Design>,
) {
    let Some(candidate) = candidate else {
        row.set("census_status", Cell::text("no_candidate"));
        return;
    };
    match baseline.measure_deltas(candidate) {
        Err(violation) => row.set("census_status", Cell::text(violation.kind())),
        Ok(deltas) => {
            row.set("census_status", Cell::text("valid"));
            row.set("d_aspect", Cell::num(deltas.d_aspect));
            row.set("d_table_pts", Cell::opt(deltas.d_table_pts));
            row.set("d_crown", Cell::opt(deltas.d_crown));
            row.set("d_pavilion", Cell::opt(deltas.d_pavilion));
            row.set("d_girdle", Cell::opt(deltas.d_girdle));
            row.set("junction_disp", Cell::num(deltas.junction_disp));
            row.set("travel_width", Cell::num(deltas.travel_width));
            row.set("travel_scale", Cell::num(deltas.travel_scale));
            row.set("excess_depth", Cell::opt(deltas.excess_depth()));
            row.set("excess_girdle", Cell::opt(deltas.excess_girdle()));
            row.set("excess_junction", Cell::num(deltas.excess_junction()));
        }
    }
}

const fn shape_word(kind: ShapeLimitKind) -> &'static str {
    match kind {
        ShapeLimitKind::MeetMovement => "meets",
        ShapeLimitKind::Aspect => "aspect",
        ShapeLimitKind::Table => "table",
        ShapeLimitKind::Crown => "crown",
        ShapeLimitKind::Pavilion => "pavilion",
        ShapeLimitKind::Girdle => "girdle",
    }
}

/// How `result` compares with the look of the design the row started from. `None` when that
/// design has no measurable look, or `result` has another number of tiers or does not close.
pub(super) fn look_report(job: &Job<'_>, result: &Design) -> Option<LookReport> {
    let baseline = job.look?;
    if result.tiers.len() != job.design.tiers.len() {
        return None;
    }
    baseline.report_for(&LOOK_GUARD, result)
}

/// Fills the look columns from `result`, the design the row's Valid verdict is about.
pub(super) fn set_look(row: &mut Row, job: &Job<'_>, result: Option<&Design>) {
    let Some(report) = result.and_then(|design| look_report(job, design)) else {
        row.set("look_status", Cell::text("not_measured"));
        return;
    };
    let status = if report.shares_and_order_kept() {
        "kept"
    } else {
        "changed"
    };
    row.set("look_status", Cell::text(status));
    if let Some(change) = report.largest_share_change {
        row.set("look_share_ratio", Cell::num(change.ratio));
        row.set("look_share_change", Cell::num(change.relative()));
        let name = tier_display_names(job.design)
            .get(change.tier)
            .cloned()
            .unwrap_or_else(|| change.tier.to_string());
        row.set("look_share_tier", Cell::text(name));
    }
    row.set("look_order_swaps", Cell::int(report.order_swaps.len()));
    if let Some(swap) = report.order_swaps.first() {
        row.set("look_order_inversion_deg", Cell::num(swap.inversion_deg));
    }
    if let Some(hit) = report.shape_limit {
        row.set("look_shape", Cell::text(shape_word(hit.kind)));
        row.set("look_shape_ratio", Cell::num(hit.change.abs() / hit.limit));
    }
}

pub(super) fn set_branch(
    row: &mut Row,
    design: &Design,
    diagnosis: Option<&BranchDiagnosis>,
    reasons: &mut Vec<String>,
) {
    match diagnosis {
        None => row.set("branch", Cell::text("none")),
        Some(BranchDiagnosis::BranchMismatch {
            tiers,
            ideal_spread,
        }) => {
            let display_names = tier_display_names(design);
            let named: Vec<String> = tiers
                .iter()
                .map(|&index| {
                    display_names
                        .get(index)
                        .cloned()
                        .unwrap_or_else(|| index.to_string())
                })
                .collect();
            row.set("branch", Cell::text("branch_mismatch"));
            row.set("branch_tiers", Cell::text(named.join(";")));
            row.set("ideal_spread", Cell::num(*ideal_spread));
        }
        Some(BranchDiagnosis::Infeasible { reason }) => {
            row.set("branch", Cell::text("infeasible"));
            reasons.push(format!("last_probe:{}", reason.kind()));
        }
        Some(BranchDiagnosis::Unresolved { reason }) => {
            row.set("branch", Cell::text("unresolved"));
            reasons.push(format!("unresolved:{reason}"));
        }
    }
}

const fn ms(ns: u64) -> f64 {
    Duration::from_nanos(ns).as_secs_f64() * 1000.0
}

pub(super) fn set_timings(row: &mut Row, capture_ms: f64, spent: &SearchDiagnostics) {
    row.set("t_capture_ms", Cell::num(capture_ms));
    row.set("t_projection_ms", Cell::num(ms(spent.phase_ns[1])));
    row.set("t_solve_ms", Cell::num(ms(spent.phase_ns[2])));
    row.set("t_validate_ms", Cell::num(ms(spent.phase_ns[3])));
    row.set("t_fast_ms", Cell::num(ms(spent.phase_ns[4])));
    row.set("t_full_ms", Cell::num(ms(spent.phase_ns[5])));
    row.set(
        "iterations",
        Cell::int(usize::try_from(spent.iterations).unwrap_or(usize::MAX)),
    );
    row.set(
        "rejected",
        Cell::int(usize::try_from(spent.rejected).unwrap_or(usize::MAX)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_editor::retarget::validity::ValidityFigures;

    #[test]
    fn every_preservation_reason_has_a_kind_of_its_own() {
        use pleochroma_cut_core::meet_preservation::PreservationViolation;

        let stale = PreservationViolation::StaleCandidate;
        for (reason, key) in [
            (
                InvalidReason::Preservation(PreservationViolation::ShapeLimit),
                "preservation",
            ),
            (
                InvalidReason::ProjectionFailed(stale.clone()),
                "projection_failed",
            ),
            (
                InvalidReason::BaselineUnavailable(PreservationViolation::InvalidBaseline(
                    "missing surfaces".into(),
                )),
                "baseline_unavailable",
            ),
            (InvalidReason::MissingBaseline, "missing_baseline"),
            (InvalidReason::MissingValidation, "missing_validation"),
            (InvalidReason::IncomparableDesigns, "incomparable_designs"),
            (InvalidReason::PlaneLimit, "plane_limit"),
            (
                InvalidReason::Solve(SolveError::TooManyPlanes {
                    planes: 17,
                    max: 16,
                }),
                "plane_limit",
            ),
        ] {
            assert_eq!(reason_kind(&reason), key);
        }

        // All three produce the same sentence. Only the typed cause can select the key.
        let mut verdict = RetargetValidity::unchecked(&InvalidReason::MissingBaseline);
        verdict.reasons = vec![
            InvalidReason::Preservation(stale.clone()),
            InvalidReason::ProjectionFailed(stale.clone()),
            InvalidReason::BaselineUnavailable(stale),
        ];
        assert_eq!(
            reason_texts(&verdict),
            [
                "preservation:The design changed since the original meets were captured.",
                "projection_failed:The design changed since the original meets were captured.",
                "baseline_unavailable:The design changed since the original meets were captured.",
            ]
        );
        verdict.reasons.clear();
        verdict.status = ValidityStatus::Valid;
        assert_eq!(reason_texts(&verdict), [] as [String; 0]);
    }

    #[test]
    fn census_row_serializes_the_retarget_strategy() {
        for (strategy, word) in [
            (RetargetStrategy::Unchanged, "unchanged"),
            (RetargetStrategy::Failed, "failed"),
            (RetargetStrategy::AnglesOnly, "angles_only"),
            (RetargetStrategy::Anchored, "anchored"),
            (RetargetStrategy::AnchoredRefit, "anchored_refit"),
            (RetargetStrategy::Optimized, "optimized"),
        ] {
            let (status, reasons) = if strategy == RetargetStrategy::Failed {
                (ValidityStatus::Invalid, vec![InvalidReason::NotClosed])
            } else {
                (ValidityStatus::Valid, Vec::new())
            };
            let validity = RetargetValidity {
                status,
                reasons,
                warnings: Vec::new(),
                look: None,
                figures: ValidityFigures::default(),
                strategy,
            };
            let mut row = Row::new();
            set_verdict(&mut row, &validity, &RetargetMetrics::default());
            assert_eq!(row.json(false)["strategy"], word);
        }
    }
}
