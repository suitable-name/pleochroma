//! What picking an Optimize option puts in the check slot, without a window.
//!
//! The search already captured the operation-start meet network and validated every option
//! against it (`SearchReport.baseline`), so picking an option reuses that network: nothing
//! is solved on the UI thread.

use pleochroma_cut_core::{Design, Edit};
#[cfg(feature = "ui-harness")]
use pleochroma_editor::retarget::{
    RetargetPlan,
    anchors::angle_differences,
    check::{AnalysisResult, CheckInputs, MetricsRequest, run_check},
    plan::build_plan_at,
    search::{CandidateKind, CandidateNumbers, SearchCandidate, SearchInputs},
};
use pleochroma_editor::retarget::{
    check::RetargetCheck,
    search::SearchReport,
    validity::{InvalidReason, RetargetStrategy, ValidityStatus},
};
#[cfg(feature = "ui-harness")]
use pleochroma_editor::retarget::search::SearchError;
use std::sync::Arc;

/// The check slot's content for option `index` of `report`: the option's design, masts, metrics
/// and verdict, with the report's own baseline (shared, not captured again). `None` when
/// `index` is out of range.
pub(super) fn candidate_check(report: &SearchReport, index: usize) -> Option<RetargetCheck> {
    let candidate = report.candidates.get(index)?;
    Some(RetargetCheck {
        candidate: Some(candidate.design.clone()),
        baseline: Some(Arc::clone(&report.baseline)),
        validity: candidate.validity.clone(),
        anchors: candidate.anchors.clone(),
        metrics: candidate.metrics,
    })
}

/// Every option's edit against `design`, validated against the report's baseline, in the
/// report's order; `Err` carries why an option has none (its verdict refuses Apply, or the edit
/// does not validate). Each is a full solve, so this belongs on the search's worker thread.
pub(super) fn prevalidated_edits(
    report: &SearchReport,
    design: &Design,
) -> Vec<Result<Edit, String>> {
    let edits = (0..report.candidates.len())
        .map(|index| {
            let check = candidate_check(report, index)
                .ok_or_else(|| "This candidate does not exist.".to_string())?;
            if !check.allows_apply() {
                return Err(check.validity.headline());
            }
            check.validated_edit(design)
        })
        .collect();
    with_injected_fault(edits)
}

/// Supplies computed fraction candidates for the controlled search. A lone option is repeated
/// only for the separate fault test that asks for an untouched alternative.
#[cfg(feature = "ui-harness")]
pub(super) fn repeat_a_lone_option(
    outcome: Result<SearchReport, SearchError>,
    inputs: &SearchInputs<'_>,
    should_stop: &dyn Fn() -> bool,
) -> Result<SearchReport, SearchError> {
    let mut report = outcome?;
    if let Some(options) = crate::harness_support::take_controlled_options() {
        report.candidates = controlled_options(inputs, &options, should_stop)?;
    } else if crate::harness_support::option_validation_fault_armed()
        && let [only] = report.candidates.as_slice()
    {
        let copy = only.clone();
        report.candidates.push(copy);
    }
    Ok(report)
}

#[cfg(feature = "ui-harness")]
fn controlled_options(
    inputs: &SearchInputs<'_>,
    options: &[(u32, bool)],
    should_stop: &dyn Fn() -> bool,
) -> Result<Vec<SearchCandidate>, SearchError> {
    let plan = inputs.plan;
    let target = plan.target.material().ok_or_else(|| {
        SearchError::Solve("the controlled search has no optical target".to_owned())
    })?;
    // The Shift safety floor can hold some or all of the move. These known fractions
    // are measured from the unabridged Shift endpoints.
    let whole = build_plan_at(inputs.design, plan.n_from(), target, plan.crown, 1.0)
        .map_err(|error| SearchError::Solve(error.to_string()))?;
    let mut cached = None;
    options
        .iter()
        .map(|&(percent, intact)| {
            controlled_candidate(inputs, &whole, percent, intact, &mut cached, should_stop)
        })
        .collect()
}

#[cfg(feature = "ui-harness")]
fn controlled_candidate(
    inputs: &SearchInputs<'_>,
    whole: &RetargetPlan,
    percent: u32,
    intact: bool,
    cached: &mut Option<Arc<AnalysisResult>>,
    should_stop: &dyn Fn() -> bool,
) -> Result<SearchCandidate, SearchError> {
    let original = inputs.design;
    let step = whole.moving_angles_at(f64::from(percent) / 100.0);
    if step.is_empty() {
        return Err(SearchError::Solve(format!("the {percent}% option has no angle changes")));
    }
    let partial = whole.with_angles(original, &step);
    let check_inputs = CheckInputs {
        girdle: inputs.settings.girdle,
        design: original,
        plan: &partial,
        current_gem: inputs.current_gem,
        metrics: MetricsRequest::Measure,
    };
    let (analysis, checked) = run_check(&check_inputs, cached.take(), should_stop)
        .ok_or(SearchError::Cancelled)?;
    *cached = Some(analysis);
    let headline = checked.validity.headline();
    let mut design = checked.candidate
        .ok_or_else(|| SearchError::Solve(format!("the {percent}% option: {headline}")))?;
    if checked.validity.status != ValidityStatus::Valid {
        return Err(SearchError::Solve(format!("the {percent}% option: {headline}")));
    }
    // Picking and Apply use the solved geometry after meet preservation projects the request.
    let angles = angle_differences(original, &design);
    if angles.is_empty() {
        return Err(SearchError::Solve(format!("the projected {percent}% option changes no angles")));
    }
    if !intact {
        reverse_pin_sign(original, &mut design)?;
    }
    let column = checked.metrics.retargeted_in_target.ok_or_else(|| {
        SearchError::Solve(format!("the {percent}% option could not be measured"))
    })?;
    Ok(SearchCandidate {
        preservation: None,
        kind: CandidateKind::Partial { percent },
        role: None,
        angles,
        anchors: checked.anchors,
        validity: checked.validity,
        metrics: checked.metrics,
        numbers: CandidateNumbers {
            // The controlled order is prescribed. Show the measured light values.
            score: 100.0 - column.brilliance_pct,
            windowing_pct: column.windowing_pct,
            brilliance_pct: column.brilliance_pct,
            extinction_pct: column.extinction_pct,
            yield_loss_pct: 0.0,
        },
        design,
    })
}

/// The solver takes the magnitude of the pin, but the edit must keep its authored sign.
#[cfg(feature = "ui-harness")]
fn reverse_pin_sign(original: &Design, candidate: &mut Design) -> Result<(), SearchError> {
    use pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference;

    let (tier, (old_pin, new_pin)) = original.tiers.iter().zip(&mut candidate.tiers)
        .find_map(|(old, new)| match (&old.constraint, &new.constraint) {
            (ScaleReference(old_pin), ScaleReference(new_pin)) if *old_pin != 0.0 => {
                let pins = (*old_pin, *new_pin);
                Some((new, pins))
            }
            _ => None,
        })
        .ok_or_else(|| SearchError::Solve("the controlled search needs an authored mast pin".to_owned()))?;
    tier.constraint = ScaleReference(new_pin.abs().copysign(-old_pin));
    Ok(())
}

/// The fault the UI harness armed for the first option's validation.
#[cfg(feature = "ui-harness")]
fn with_injected_fault(mut edits: Vec<Result<Edit, String>>) -> Vec<Result<Edit, String>> {
    if crate::harness_support::take_option_validation_fault()
        && let Some(first) = edits.first_mut()
    {
        *first = Err("the edit could not be validated (injected)".to_string());
    }
    edits
}

/// Without the harness there is nothing to inject.
#[cfg(not(feature = "ui-harness"))]
const fn with_injected_fault(edits: Vec<Result<Edit, String>>) -> Vec<Result<Edit, String>> {
    edits
}

/// Marks every option whose verdict passed but whose edit did not validate (or was never
/// validated) as not valid, with the failure as its first reason.
/// Run before the list, the summary and the pick read the verdicts, so none of them offers an
/// option Apply could only refuse, and the UI thread never solves an edit to find that out.
pub(super) fn refuse_unvalidated_options(
    report: &mut SearchReport,
    edits: &[Result<Edit, String>],
) {
    for (index, candidate) in report.candidates.iter_mut().enumerate() {
        if candidate.validity.status != ValidityStatus::Valid {
            continue;
        }
        let message = match edits.get(index) {
            Some(Ok(_)) => continue,
            Some(Err(message)) => message.clone(),
            None => "The edit of this candidate was not validated.".to_string(),
        };
        candidate.validity.status = ValidityStatus::Invalid;
        candidate.validity.strategy = RetargetStrategy::Failed;
        candidate
            .validity
            .reasons
            .insert(0, InvalidReason::DoesNotSolve(message));
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{
        ConstraintTier, Design, PreformSpec, ScheduleMeta,
        meet_preservation::MeetPreservationBaseline,
    };
    use pleochroma_editor::retarget::{
        metrics::RetargetMetrics,
        search::{CandidateKind, CandidateNumbers, Removed, SearchCandidate, StartPoint},
        validity::RetargetValidity,
    };

    /// A closed bipyramid: two `ScaleReference` tiers at +/-45 degrees on a block preform.
    pub(in crate::gui::editor::callbacks::retarget_actions) fn design() -> Design {
        let tiers = [45.0, -45.0]
            .into_iter()
            .enumerate()
            .map(|(index, angle_deg)| ConstraintTier {
                angle_deg,
                name: format!("Tier {index}"),
                indices: vec![0.0, 24.0, 48.0, 72.0],
                constraint: MeetConstraint::ScaleReference(0.5),
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            })
            .collect();
        let meta = ScheduleMeta {
            symmetry_order: 4,
            ..ScheduleMeta::standard_round_brilliant()
        };
        let mut design = Design::new(PreformSpec::block(4.0, 4.0, 4.0), meta, tiers);
        design.ensure_tier_ids();
        design
    }

    fn numbers() -> CandidateNumbers {
        CandidateNumbers {
            score: 8.0,
            windowing_pct: 4.5,
            brilliance_pct: 81.0,
            extinction_pct: 3.0,
            yield_loss_pct: 40.5,
        }
    }

    fn valid(strategy: RetargetStrategy) -> RetargetValidity {
        let mut validity = RetargetValidity::unchecked(&InvalidReason::NotClosed);
        validity.status = ValidityStatus::Valid;
        validity.strategy = strategy;
        validity.reasons.clear();
        validity
    }

    pub(in crate::gui::editor::callbacks::retarget_actions) fn report(
        baseline: Arc<MeetPreservationBaseline>,
    ) -> SearchReport {
        SearchReport {
            start: StartPoint::Shift,
            shift_validity: valid(RetargetStrategy::Unchanged),
            candidates: vec![SearchCandidate {
                preservation: None,
                kind: CandidateKind::Optimized,
                role: None,
                angles: Vec::new(),
                anchors: Vec::new(),
                validity: valid(RetargetStrategy::Optimized),
                metrics: RetargetMetrics::default(),
                numbers: numbers(),
                design: design(),
            }],
            dropped: Vec::new(),
            removed: Removed::default(),
            evaluations: 1,
            free_tiers: 1,
            keep_look: false,
            look_fallback: false,
            look_start: false,
            baseline,
        }
    }

    pub(in crate::gui::editor::callbacks::retarget_actions) fn baseline()
    -> Arc<MeetPreservationBaseline> {
        Arc::new(MeetPreservationBaseline::capture(&design()).expect("closed baseline"))
    }

    #[test]
    fn a_report_with_a_baseline_shares_it_and_keeps_the_verdict() {
        let baseline = baseline();
        let check = candidate_check(&report(Arc::clone(&baseline)), 0).expect("option 0");
        assert!(Arc::ptr_eq(
            check.baseline.as_ref().expect("shared"),
            &baseline
        ));
        assert!(check.allows_apply());
    }

    /// The search picks the first eligible option, skips an ineligible
    /// index 0, and picks nothing when none is eligible.
    #[test]
    fn the_search_picks_the_first_eligible_option() {
        use super::super::super::proposal_view::first_eligible;
        let mut candidates = report(baseline()).candidates;
        candidates.extend(candidates.clone());
        candidates.extend(candidates.clone());
        assert_eq!(first_eligible(&candidates), Some(0));
        candidates[0].validity.status = ValidityStatus::Invalid;
        assert_eq!(first_eligible(&candidates), Some(1), "index 0 is skipped");
        for candidate in &mut candidates {
            candidate.validity.status = ValidityStatus::Invalid;
        }
        assert_eq!(first_eligible(&candidates), None);
        assert_eq!(first_eligible(&[]), None);
    }

    /// An option whose verdict passed but whose edit failed validation
    /// is not valid: not listed valid, not counted, not picked. An option whose edit validated is
    /// untouched. A missing entry (the worker's validation was lost) counts as failed.
    #[test]
    fn a_valid_verdict_with_a_failed_validation_is_not_eligible_counted_or_picked() {
        use super::super::super::proposal_view::{
            CheckView, candidate_row_views, first_eligible, option_is_eligible, search_summary_line,
        };
        let mut report = report(baseline());
        report.candidates.extend(report.candidates.clone());
        report
            .candidates
            .extend(report.candidates.clone()[..1].to_vec());
        assert_eq!(report.candidates.len(), 3);
        let edits = vec![
            Err("the edit does not close".to_string()),
            Ok(Edit::Batch(Vec::new())),
        ];
        refuse_unvalidated_options(&mut report, &edits);
        assert!(
            !option_is_eligible(&report.candidates[0]),
            "failed validation"
        );
        assert!(option_is_eligible(&report.candidates[1]), "validated");
        assert!(
            !option_is_eligible(&report.candidates[2]),
            "never validated"
        );
        assert_eq!(first_eligible(&report.candidates), Some(1));
        let rows = candidate_row_views(&report.candidates);
        assert_eq!(
            (rows[0].valid, rows[0].verdict.as_str()),
            (false, "Not valid")
        );
        assert_eq!((rows[1].valid, rows[1].verdict.as_str()), (true, "Valid"));
        assert_eq!(
            (rows[2].valid, rows[2].verdict.as_str()),
            (false, "Not valid")
        );
        assert!(search_summary_line(&report).starts_with("1 valid candidate, "));
        let validated = candidate_check(&report, 1).expect("validated option");
        assert!(validated.allows_apply());
        assert_eq!(
            CheckView::from_check(&validated).strategy,
            RetargetStrategy::Optimized.label()
        );
        for (index, reason) in [(0, "does not close"), (2, "was not validated")] {
            let refused = candidate_check(&report, index).expect("refused option");
            assert!(!refused.allows_apply());
            assert_eq!(refused.validity.strategy, RetargetStrategy::Failed);

            let view = CheckView::from_check(&refused);
            assert!(!view.state.allows_apply());
            assert_eq!(view.strategy, "No retargeted design is available to apply.");
            assert!(view.headline.contains(reason), "{}", view.headline);
        }
        assert!(matches!(
            report.candidates[2].validity.reasons.first(),
            Some(InvalidReason::DoesNotSolve(message))
                if message == "The edit of this candidate was not validated."
        ));
    }

    /// The worker's validation checks every option against the
    /// report's baseline before the UI thread sees it.
    #[test]
    fn prevalidation_validates_each_option_against_the_reports_baseline() {
        let edits = prevalidated_edits(&report(baseline()), &design());
        assert_eq!(edits.len(), 1);
        assert!(edits[0].is_ok(), "{:?}", edits[0]);
    }

    #[cfg(feature = "ui-harness")]
    #[test]
    fn the_reversed_fixture_pin_is_refused_by_real_prevalidation() {
        let design = design();
        let mut report = report(baseline());
        let candidate = &mut report.candidates[0];
        reverse_pin_sign(&design, &mut candidate.design).expect("a fixture pin");
        let edits = prevalidated_edits(&report, &design);
        assert!(edits[0].as_ref().is_err_and(|reason| {
            reason == "The design changed since the original meets were captured."
        }));
        refuse_unvalidated_options(&mut report, &edits);
        assert_eq!(report.candidates[0].validity.status, ValidityStatus::Invalid);
    }

    #[test]
    fn an_index_past_the_list_is_none() {
        assert!(candidate_check(&report(baseline()), 1).is_none());
    }
}
