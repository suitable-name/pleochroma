//! The sweep's job: starting it on its thread.
//!
//! The sweep itself ([`pleochroma_editor::sweep::sweep_tier_angle`]) runs on one thread of
//! its own, which fans out over scoped worker threads. The UI thread never waits for it:
//! a timer polls the [`PolledJob`] every so often for the progress and, at the end, the
//! outcome. (Polling rather than `upgrade_in_event_loop`, because the callbacks that use
//! the outcome hold `Rc`s, which cannot be sent to the worker.)

use crate::gui::{background::PolledJob, thread_start::refusal_sentence};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    material_lookup::{StoneMaterial, design_stone_material},
    sweep::{SweepOptions, SweepOutcome, SweepPlan, sweep_tier_angle},
};
use std::sync::Arc;

/// Everything a sweep reads, owned so it can move to the worker thread.
pub(super) struct Job {
    /// The design as it is now; every angle is solved on a clone of it.
    pub design: Design,
    pub plan: SweepPlan,
    /// The custom catalogue materials the design's material selection may name.
    pub custom_materials: Arc<Vec<GemMaterial>>,
    pub options: SweepOptions,
}

/// The material a sweep rates in: the design's own selection resolved against the catalogue.
/// The sweep sizes it for every row's own solved stone and scores under the grading tray, so a
/// sweep row and an Optimize candidate compare directly.
///
/// # Errors
///
/// The sentence of the [`pleochroma_editor::material_lookup::MaterialProblem`] for a material
/// that cannot be used; nothing is rated in another material instead.
pub(super) fn sweep_material(
    design: &Design,
    custom: &[GemMaterial],
) -> Result<StoneMaterial, String> {
    design_stone_material(design, custom).map_err(|problem| problem.sentence())
}

/// Starts `job` on a worker thread.
///
/// # Errors
///
/// A sentence for the dialog when the material cannot be rated or the operating system refuses the
/// thread.
pub(super) fn start(job: Job) -> Result<PolledJob<SweepOutcome>, String> {
    let material = sweep_material(&job.design, &job.custom_materials)?;
    let total = job.plan.angles.len();
    PolledJob::start("angle-sweep", total, move |control| {
        #[cfg(feature = "ui-harness")]
        crate::harness_support::ANGLE_SWEEPS.wait();
        sweep_tier_angle(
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
        sweep::{SweepRange, plan_sweep},
    };
    use std::sync::atomic::{AtomicBool, Ordering};

    fn job(workers: usize) -> Job {
        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        design.ensure_tier_ids();
        let plan = plan_sweep(
            &design,
            5,
            SweepRange {
                from_deg: -42.0,
                to_deg: -40.0,
                step_deg: 1.0,
            },
        )
        .expect("a pavilion sweep");
        Job {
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
        let fault = crate::harness_support::refuse_next_thread("angle-sweep");
        let refused = start(job(2)).err().expect("refused");
        assert!(
            refused
                .starts_with("The sweep could not start: the worker thread could not be created ("),
            "{refused}"
        );
        assert!(fault.reached());
        assert!(start(job(2)).is_ok());
    }

    #[test]
    fn a_started_sweep_is_polled_to_its_outcome() {
        let mut run = start(job(2)).expect("the thread starts");
        assert_eq!(run.total(), 3);
        run.wait();
        let JobPoll::Finished(outcome) = run.poll() else {
            panic!("the sweep should finish");
        };
        assert!(!outcome.cancelled);
        assert_eq!(outcome.rows.len(), 3);
        assert_eq!(outcome.tier, 5);
        assert_eq!(outcome.rows.iter().filter(|row| row.is_current).count(), 1);
    }

    // The sweep is called directly, so that the flag rises at a known moment. That the
    // running job's `cancel()` raises the engine's flag is covered by the tests of
    // `PolledJob` and of the dialog's Cancel.
    #[test]
    fn a_cancelled_sweep_hands_back_what_it_finished() {
        let job = job(1);
        let material = sweep_material(&job.design, &[]).expect("a rated material");
        let cancel = AtomicBool::new(false);
        let outcome = sweep_tier_angle(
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
        assert_eq!(outcome.requested, 3);
        assert!(!outcome.rows.is_empty() && outcome.rows.len() < outcome.requested);
    }

    #[test]
    fn a_material_that_cannot_be_rated_refuses_both_sweeps() {
        let mut job = job(2);
        job.design.material.name = Some("Nobody".into());
        let fault = crate::harness_support::refuse_next_thread("angle-sweep");
        assert_eq!(
            start(job).err(),
            Some(MaterialProblem::NotInCatalog("Nobody".into()).sentence())
        );
        assert!(!fault.reached(), "no thread was asked for");
        drop(fault);
    }
}
