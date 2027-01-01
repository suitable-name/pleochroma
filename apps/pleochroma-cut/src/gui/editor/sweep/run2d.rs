//! The two-tier sweep's job: starting it on its thread.
//!
//! The same shape as [`super::run`] for one tier: the sweep
//! ([`pleochroma_editor::sweep::sweep_two_tier_angles`]) runs on one thread of its own, which
//! fans out over scoped worker threads, and a timer on the UI thread polls the
//! [`PolledJob`] for the progress and, at the end, the outcome.

use super::run::sweep_material;
use crate::gui::{background::PolledJob, thread_start::refusal_sentence};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::Design;
use pleochroma_editor::sweep::{Sweep2dOutcome, Sweep2dPlan, SweepOptions, sweep_two_tier_angles};
use std::sync::Arc;

/// Everything a two-tier sweep reads, owned so it can move to the worker thread.
pub(super) struct Job2d {
    /// The design as it is now; every angle pair is solved on a clone of it.
    pub design: Design,
    pub plan: Sweep2dPlan,
    /// The custom catalogue materials the design's material selection may name.
    pub custom_materials: Arc<Vec<GemMaterial>>,
    pub options: SweepOptions,
}

/// Starts `job` on a worker thread.
///
/// # Errors
///
/// A sentence for the dialog when the material cannot be rated or the operating system refuses the
/// thread.
pub(super) fn start_2d(job: Job2d) -> Result<PolledJob<Sweep2dOutcome>, String> {
    let material = sweep_material(&job.design, &job.custom_materials)?;
    let total = job.plan.len();
    PolledJob::start("angle-sweep-2d", total, move |control| {
        #[cfg(feature = "ui-harness")]
        crate::harness_support::ANGLE_SWEEPS.wait();
        sweep_two_tier_angles(
            &job.design,
            &job.plan,
            &material,
            &job.options,
            control.flag(),
            &|finished, _total| control.set_done(finished),
        )
    })
    .map_err(|error| refusal_sentence("The sweep could not start", &error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::background::JobPoll;
    use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};
    use pleochroma_editor::{
        material_lookup::MaterialProblem,
        sweep::{SweepRange, plan_sweep_2d},
    };
    use std::sync::atomic::{AtomicBool, Ordering};

    fn job(workers: usize) -> Job2d {
        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        design.ensure_tier_ids();
        let range = |from_deg: f64, to_deg: f64| SweepRange {
            from_deg,
            to_deg,
            step_deg: 1.0,
        };
        let plan = plan_sweep_2d(&design, 2, &range(34.0, 35.0), 5, &range(40.0, 41.0))
            .expect("a crown and pavilion grid");
        Job2d {
            design,
            plan,
            custom_materials: Arc::new(Vec::new()),
            options: SweepOptions {
                tilt_average: false,
                workers,
            },
        }
    }

    #[test]
    fn a_refused_sweep_thread_is_told_and_the_next_run_works() {
        let fault = crate::harness_support::refuse_next_thread("angle-sweep-2d");
        let refused = start_2d(job(2)).err().expect("refused");
        assert!(
            refused
                .starts_with("The sweep could not start: the worker thread could not be created ("),
            "{refused}"
        );
        assert!(fault.reached());
        assert!(start_2d(job(2)).is_ok());
    }

    #[test]
    fn a_started_sweep_is_polled_to_its_outcome() {
        let mut run = start_2d(job(2)).expect("the thread starts");
        let total = run.total();
        assert!(
            total >= 4,
            "two angles on each side, the current pair among them"
        );
        run.wait();
        let JobPoll::Finished(outcome) = run.poll() else {
            panic!("the sweep should finish");
        };
        assert!(!outcome.cancelled);
        assert_eq!(outcome.cells.len(), total);
        assert_eq!(
            outcome.cells.iter().filter(|cell| cell.is_current).count(),
            1
        );
    }

    // The sweep is called directly, so that the flag rises at a known moment. That the
    // running job's `cancel()` raises the engine's flag is covered by the tests of
    // `PolledJob` and of the dialog's Cancel.
    #[test]
    fn a_cancelled_sweep_hands_back_what_it_finished() {
        let job = job(1);
        let material = sweep_material(&job.design, &[]).expect("a rated material");
        let cancel = AtomicBool::new(false);
        let outcome = sweep_two_tier_angles(
            &job.design,
            &job.plan,
            &material,
            &job.options,
            &cancel,
            &|done, _| {
                if done >= 1 {
                    cancel.store(true, Ordering::Relaxed);
                }
            },
        );
        assert!(outcome.cancelled);
        assert!(!outcome.cells.is_empty() && outcome.cells.len() < job.plan.len());
    }

    #[test]
    fn a_material_that_cannot_be_rated_refuses_both_sweeps() {
        let mut job = job(2);
        job.design.material.name = Some("Nobody".into());
        let fault = crate::harness_support::refuse_next_thread("angle-sweep-2d");
        assert_eq!(
            start_2d(job).err(),
            Some(MaterialProblem::NotInCatalog("Nobody".into()).sentence())
        );
        assert!(!fault.reached(), "no thread was asked for");
        drop(fault);
    }
}
