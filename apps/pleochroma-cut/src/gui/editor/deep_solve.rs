//! "Deep Solve": an explicit, cancellable diagnostic that runs next to the ordinary "Solve" button
//! (which only calls the cheap `solve_meet_points`).
//!
//! It calls `solve_meet_points_verified_with` instead, which scores candidate mast configurations
//! against the design's printed proportions rather than trusting every self-consistent meet vertex.
//!
//! # Read-only diagnostic
//!
//! The repair search overrides individual tiers' vertex-level picks. `MeetConstraint` cannot
//! express that, so the result is only ever shown and never written back to a `ConstraintTier`.
//! This module never calls `History::apply` or `Design::apply_edit` and holds no reference to
//! the live `EditorState`, which keeps `History` the only mutator of `Design`.
//! [`DeepSolveOutcome::Completed`] carries the searched masts (`solved`) out for display only,
//! as a per-tier comparison with the design's last plain solve (see
//! [`tier_mast_deltas`](pleochroma_editor::deep_solve::tier_mast_deltas)).
//!
//! # Off the UI thread
//!
//! A run is about 68 pipeline runs per design, which takes minutes on a large design and would
//! freeze the UI thread. It runs on a [`super::solve_service::SolveService`] worker. Each run
//! gets its own service, because each run has its own `on_progress`/`on_done` closures.
//!
//! # `adjustable_anchors` is always empty
//!
//! Passing recorded-mast anchors as `adjustable_anchors` is wrong, and measurably weaker (24%
//! pass rate against 90% for the fixed-anchor mode used here). Every `ScaleReference` tier is
//! a recorded mast or an authored dimension, so [`super::solve_service::SolveKind::Verified`]
//! always passes `&[]`.
//!
//! # No progress fraction
//!
//! The search has no caller-visible loop, so [`DeepSolveProgress`] carries only elapsed time.
//! A fraction would be invented.
//!
//! # Cancellation is a mid-search checkpoint
//!
//! [`DeepSolveHandle::cancel`] sets the `SolveControl::with_cancel` flag that the search checks
//! inside each pipeline run. A cancel therefore takes effect within milliseconds, not when the
//! run finishes. A cancelled run's [`DeepSolveOutcome::Cancelled`] carries nothing; see
//! [`outcome_for`].

use super::solve_service::{
    SolveKind, SolveOutcome, SolveRequest, SolveResult, SolveService, VerifiedSolve,
};
use crate::gui::thread_start::refusal_sentence;
use pleochroma::geometry::{
    meet_solver::{SolveError, SolvedTier, VerifiedSolveReport},
    stone_metrics::ExternalProportions,
};
use pleochroma_cut_core::{Design, DesignSolveError};
use slint::{ComponentHandle, Weak};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// Handle to a running Deep Solve, returned by [`spawn_deep_solve`].
pub struct DeepSolveHandle {
    handle: super::solve_service::SolveHandle,
    /// Owns this run's [`SolveService`], so its worker lives while the handle can cancel it.
    /// Dropping it cancels the run (see `SolveService`'s `Drop`).
    _service: SolveService,
}

impl DeepSolveHandle {
    /// Requests cancellation; the running search stops at its next checkpoint.
    pub fn cancel(&self) {
        self.handle.cancel();
    }
}

/// One elapsed-time tick while a deep solve runs. It carries no completion fraction.
#[derive(Debug, Clone, Copy)]
pub struct DeepSolveProgress {
    pub elapsed: Duration,
}

/// What a deep solve produced, or that the UI gave up waiting on it.
///
/// `Completed` carries the [`VerifiedSolveReport`] to display and the [`SolvedTier`]s the search
/// settled on. Those masts are never applied to a `Design`. They feed the per-tier comparison
/// [`tier_mast_deltas`](pleochroma_editor::deep_solve::tier_mast_deltas): the status line sums
/// it up with
/// [`format_tier_mast_deltas`](pleochroma_editor::deep_solve::format_tier_mast_deltas), and the
/// Log window shows it as a table.
pub enum DeepSolveOutcome {
    Completed {
        /// The searched masts, in the same tier order as `Design::solve`. See
        /// [`tier_mast_deltas`](pleochroma_editor::deep_solve::tier_mast_deltas).
        solved: Vec<SolvedTier>,
        /// The aggregate verdict to display, formatted by
        /// `pleochroma_editor::deep_solve::format_deep_solve_report`.
        report: Box<VerifiedSolveReport>,
        /// The plain solve of this design, computed on the worker when the caller had no valid
        /// cached one. `None` when the caller already had one, or when the plain solve failed.
        /// `apply_deep_solve_outcome` prefers its own cache and reads this only when that is
        /// missing.
        baseline: Option<Vec<SolvedTier>>,
    },
    /// The user cancelled: the run stops at its next checkpoint and nothing is delivered or
    /// kept.
    Cancelled,
    /// The run could not start or finish for a reason other than a cancel (a tier target that
    /// cannot be resolved, say). Carries the message to show.
    Failed(String),
}

/// Spawns a dedicated [`SolveService`] and submits one `Verified` request to it.
///
/// `on_progress` runs on the UI event loop at the service's ~10 Hz throttle. `on_done` runs exactly
/// once, with the final outcome.
///
/// `need_baseline` says whether the caller still lacks a valid plain solve of this design. When
/// it does, the worker computes one alongside the verified search, so the UI thread never runs a
/// synchronous `Design::solve`. See [`DeepSolveOutcome::Completed::baseline`].
pub fn spawn_deep_solve<T, P, D>(
    ui_weak: Weak<T>,
    design: Arc<Design>,
    targets: ExternalProportions,
    need_baseline: bool,
    on_progress: P,
    on_done: D,
) -> Option<DeepSolveHandle>
where
    T: ComponentHandle + 'static,
    P: Fn(&T, DeepSolveProgress) + Send + Sync + 'static + Clone,
    D: FnOnce(&T, DeepSolveOutcome) + Send + 'static,
{
    let start = Instant::now();
    // `SolveService::new` takes a `Fn`, but `on_done` is `FnOnce`. The `Mutex<Option<_>>`
    // lets the single completion `take()` it; a second call would do nothing rather than panic.
    let on_done = Arc::new(Mutex::new(Some(on_done)));
    let (on_refused, ui_refused) = (Arc::clone(&on_done), ui_weak.clone());
    let service = SolveService::new(
        ui_weak,
        move |ui: &T, report: super::solve_service::SolveProgressReport| {
            debug_assert_eq!(
                report.generation, 0,
                "this module always submits generation 0"
            );
            // Traces the pipeline phase and sweep: the only place this module sees the raw
            // `SolveProgress`.
            tracing::trace!(
                phase = ?report.progress.phase,
                sweep = report.progress.sweep,
                "deep solve progress"
            );
            on_progress(
                ui,
                DeepSolveProgress {
                    elapsed: start.elapsed(),
                },
            );
        },
        move |ui: &T, result: SolveResult| {
            debug_assert_eq!(
                result.generation, 0,
                "this module always submits generation 0"
            );
            tracing::info!(
                elapsed_ms = result.elapsed.as_millis(),
                "deep solve finished"
            );
            let outcome = outcome_of(result.outcome);
            let done = on_done
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            if let Some(done) = done {
                done(ui, outcome);
            }
        },
    );
    // `adjustable_anchors` is always `&[]` (see the module doc).
    let submitted = service.submit(SolveRequest {
        design,
        generation: 0,
        kind: SolveKind::Verified {
            targets,
            compute_baseline: need_baseline,
        },
    });
    let handle = match submitted {
        Ok(handle) => handle,
        // The run ends like a failed one, so its flags and its activity row go back.
        Err(error) => {
            let sentence = refusal_sentence("The deep solve could not start", &error);
            let _ = ui_refused.upgrade_in_event_loop(move |ui| {
                let done = on_refused
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take();
                if let Some(done) = done {
                    done(&ui, DeepSolveOutcome::Failed(sentence));
                }
            });
            return None;
        }
    };
    debug_assert_eq!(
        handle.generation, 0,
        "this module always submits generation 0"
    );
    Some(DeepSolveHandle {
        handle,
        _service: service,
    })
}

/// What the service's answer to the one request of a run becomes for the window.
fn outcome_of(outcome: SolveOutcome) -> DeepSolveOutcome {
    match outcome {
        SolveOutcome::Verified(verified) => outcome_for(verified),
        // One request per service: nothing can take its place.
        SolveOutcome::Displaced => DeepSolveOutcome::Cancelled,
        SolveOutcome::Panicked(message) => {
            DeepSolveOutcome::Failed(format!("the solver stopped unexpectedly: {message}"))
        }
        SolveOutcome::Solved(_) => DeepSolveOutcome::Failed(
            "The deep solve got the answer of another kind of solve.".to_owned(),
        ),
    }
}

/// What the search's answer becomes for the window. A search that was cancelled is `Cancelled`.
/// Whether the window still waits for the answer is not decided here: Cancel takes the run's
/// ticket (`callbacks::solve_actions::delivery::land`). Kept apart from [`spawn_deep_solve`] so
/// a test can call it directly.
fn outcome_for(result: Result<VerifiedSolve, DesignSolveError>) -> DeepSolveOutcome {
    match result {
        Ok(VerifiedSolve {
            solved,
            report,
            baseline,
        }) => DeepSolveOutcome::Completed {
            solved,
            report,
            baseline,
        },
        // Only a real cancel is `Cancelled`. `TooManyPlanes` and `NonFiniteInput` come from the
        // trial solves of target resolution and are input errors the user must be told about.
        Err(DesignSolveError::Solve(SolveError::Cancelled)) => DeepSolveOutcome::Cancelled,
        Err(other) => DeepSolveOutcome::Failed(other.to_string()),
    }
}

#[cfg(test)]
pub(in crate::gui::editor) mod tests {
    use super::*;
    use pleochroma_cut_test_support::markdown::Page;
    use pleochroma::{
        geometry::meet_solver::{SolveStrategy, VerificationScore, VerificationScores},
        observation::{Observation, ObservationCoverage, ObservationStatus},
    };

    /// A fully measured score: one proportion sample and one mast, both complete.
    fn measured_score(value: f64) -> VerificationScore {
        let measured = ObservationCoverage::new(ObservationStatus::Measured, 1, 1);
        VerificationScore {
            proportions: Observation::new(Some(value), measured),
            masts: measured,
        }
    }

    pub(in crate::gui::editor) fn dummy_report(accepted: bool) -> VerifiedSolveReport {
        VerifiedSolveReport {
            scores: VerificationScores {
                initial: measured_score(0.5),
                calibrated: measured_score(0.3),
                final_score: measured_score(0.1),
            },
            initial_score: 0.5,
            score_after_calibration: 0.3,
            final_score: 0.1,
            accepted,
            overrides_applied: 2,
            anchor_moves_applied: 1,
            pipeline_runs: 12,
        }
    }

    pub(in crate::gui::editor) fn dummy_solved_tier(mast: f64) -> SolvedTier {
        SolvedTier {
            mast,
            strategy: SolveStrategy::DependencyOrder,
            detail: String::new(),
        }
    }

    // `DeepSolveHandle::cancel` delegates to `solve_service::SolveHandle::cancel`, which
    // `solve_service::tests` covers. `DeepSolveHandle` itself can only be constructed by
    // `spawn_deep_solve` (its `handle`/`_service` fields require a real `SolveService`), so
    // there is nothing left to test bare here.

    #[test]
    fn a_deep_solve_answer_becomes_its_outcome() {
        let failed = |outcome: SolveOutcome| match outcome_of(outcome) {
            DeepSolveOutcome::Failed(message) => message,
            _ => panic!("expected Failed"),
        };
        assert!(matches!(
            outcome_of(SolveOutcome::Displaced),
            DeepSolveOutcome::Cancelled
        ));
        let cancelled = DesignSolveError::Solve(SolveError::Cancelled);
        assert!(matches!(
            outcome_of(SolveOutcome::Verified(Err(cancelled))),
            DeepSolveOutcome::Cancelled
        ));
        let error =
            DesignSolveError::Target(pleochroma_cut_core::TargetResolveError::NeedsGirdleThickness);
        let expected = error.to_string();
        assert_eq!(failed(SolveOutcome::Verified(Err(error))), expected);
        assert_eq!(
            failed(SolveOutcome::Panicked("x".to_owned())),
            "the solver stopped unexpectedly: x"
        );
        let completed = outcome_of(SolveOutcome::Verified(Ok(VerifiedSolve {
            solved: vec![dummy_solved_tier(1.0)],
            report: Box::new(dummy_report(true)),
            baseline: None,
        })));
        assert!(matches!(completed, DeepSolveOutcome::Completed { .. }));
        assert_eq!(
            failed(SolveOutcome::Solved(Ok(Vec::new()))),
            "The deep solve got the answer of another kind of solve."
        );
    }

    // --- outcome_for: the cancellation decision ---

    #[test]
    fn outcome_for_reports_completed_with_the_report_when_ok() {
        let report = dummy_report(false);
        let solved = vec![dummy_solved_tier(1.0)];
        let outcome = outcome_for(Ok(VerifiedSolve {
            solved,
            report: Box::new(report),
            baseline: None,
        }));
        match outcome {
            DeepSolveOutcome::Completed {
                solved: s,
                report: r,
                baseline,
            } => {
                assert_eq!(r.accepted, report.accepted);
                assert_eq!(r.pipeline_runs, report.pipeline_runs);
                assert_eq!(r.final_score, report.final_score);
                assert_eq!(s.len(), 1);
                assert!(baseline.is_none());
            }
            DeepSolveOutcome::Cancelled | DeepSolveOutcome::Failed(_) => {
                panic!("expected Completed")
            }
        }
    }

    // The baseline computed on the background worker must reach `DeepSolveOutcome::Completed`
    // unchanged, so the completion handler can use it in place of a missing cache.
    #[test]
    fn outcome_for_carries_a_worker_computed_baseline_through_to_completed() {
        let report = dummy_report(true);
        let solved = vec![dummy_solved_tier(1.0)];
        let baseline = vec![dummy_solved_tier(0.9)];
        let outcome = outcome_for(Ok(VerifiedSolve {
            solved,
            report: Box::new(report),
            baseline: Some(baseline.clone()),
        }));
        match outcome {
            DeepSolveOutcome::Completed {
                baseline: Some(b), ..
            } => {
                assert_eq!(b.len(), baseline.len());
                assert!((b[0].mast - baseline[0].mast).abs() < 1e-9);
            }
            DeepSolveOutcome::Completed { baseline: None, .. } => {
                panic!("expected the worker-computed baseline to survive");
            }
            DeepSolveOutcome::Cancelled | DeepSolveOutcome::Failed(_) => {
                panic!("expected Completed")
            }
        }
    }

    #[test]
    fn outcome_for_reports_cancelled_on_a_cancelled_solve_error() {
        let outcome = outcome_for(Err(DesignSolveError::Solve(SolveError::Cancelled)));
        assert!(matches!(outcome, DeepSolveOutcome::Cancelled));
        // The variant has no field, so the manual can say that nothing is kept.
        let solving = Page::topic("05-solving");
        assert!(solving.contains("a cancelled Deep Solve has no result"));
        assert!(solving.contains("Cancel Deep Solve keeps nothing"));
        let deep = Page::topic("08-deep-solve-optimize-adopt");
        assert!(deep.contains("A cancelled run gives no result of its own."));
    }

    /// The plane cap is an input error, reported with its message and not as a user
    /// cancellation.
    #[test]
    fn outcome_for_reports_failed_on_a_too_many_planes_solve_error() {
        let error = DesignSolveError::Solve(SolveError::TooManyPlanes {
            planes: 999,
            max: 400,
        });
        let expected = error.to_string();
        match outcome_for(Err(error)) {
            DeepSolveOutcome::Failed(message) => assert_eq!(message, expected),
            _ => panic!("expected Failed, not a cancellation"),
        }
    }

    #[test]
    fn outcome_for_reports_failed_with_the_message_on_a_target_error() {
        let error =
            DesignSolveError::Target(pleochroma_cut_core::TargetResolveError::NeedsGirdleThickness);
        let expected = error.to_string();
        match outcome_for(Err(error)) {
            DeepSolveOutcome::Failed(message) => assert_eq!(message, expected),
            DeepSolveOutcome::Completed { .. } | DeepSolveOutcome::Cancelled => {
                panic!("expected Failed")
            }
        }
    }

}
