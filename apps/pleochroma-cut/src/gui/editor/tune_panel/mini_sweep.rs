//! The Tune view's mini sweep on the desktop: its worker thread and the stamp of the
//! effective material.
//!
//! The plan, the basis a drawn sweep belongs to, the cache and the reading of a drawn sweep are
//! the editor crate's (`pleochroma_editor::tune_view`), which the browser uses too. [`start`]
//! runs one on a worker thread as a [`PolledJob`], which the UI thread polls. [`prepare_sweep`]
//! is what can refuse a sweep before a thread is asked for.

use crate::gui::{
    background::PolledJob,
    editor::{material_lookup::StoneMaterial, trials::window_catalogue},
};
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    material_lookup::MaterialProblem,
    sweep::{SweepOptions, SweepOutcome, SweepPlan, default_worker_count, sweep_tier_angle},
    tune_view::{Basis, plan},
};
use std::io;

/// The effective material of `design` as the window's catalogue stamps it.
pub(super) fn optics_of(design: &Design) -> String {
    window_catalogue().key_of(
        &design.material,
        &design.render_effects,
        design.meta.refractive_index,
    )
}

/// The basis of a sweep of `tier` of `design` as it is now, optics included.
pub(super) fn basis_now(design: &Design, epoch: u64, tier: usize) -> Basis {
    Basis::of(design, epoch, tier).with_optics(optics_of(design))
}

/// Everything a mini sweep reads, owned so it can move to the worker thread.
pub(super) struct Job {
    /// The design as it is now; every angle is solved on a clone of it.
    pub design: Design,
    pub plan: SweepPlan,
    /// The design's material, resolved against the catalogue (at its refractive index when it
    /// names none); the scoring orients and sizes it for the design.
    pub material: StoneMaterial,
    /// How many threads the sweep may use.
    pub workers: usize,
}

/// The sweep of `tier` of `design`: the plan first, then the material, which is asked for only
/// when the tier can be swept.
///
/// # Errors
///
/// The sentence that says why the tier cannot be swept or its material cannot be used.
pub(super) fn prepare_sweep(
    design: &Design,
    tier: usize,
    material: impl FnOnce() -> Result<StoneMaterial, MaterialProblem>,
) -> Result<Job, String> {
    let plan = plan(design, tier).map_err(|error| error.to_string())?;
    let material = material().map_err(|problem| problem.sentence())?;
    Ok(Job {
        design: design.clone(),
        plan,
        material,
        // The window keeps its cores: half of what a dialog sweep takes.
        workers: (default_worker_count() / 2).max(1),
    })
}

/// Starts `job` on a worker thread, with the number of angles as the total. Dropping the job
/// stops the sweep.
///
/// # Errors
///
/// The operating system refused the thread.
pub(super) fn start(job: Job) -> io::Result<PolledJob<SweepOutcome>> {
    let total = job.plan.angles.len();
    PolledJob::start("tune-mini-sweep", total, move |control| {
        // Rated under the Grading tray, in the orientation the design gives the stone.
        let options = SweepOptions {
            tilt_average: false,
            workers: job.workers,
        };
        let progress = |finished: usize, _total: usize| control.set_done(finished);
        sweep_tier_angle(
            &job.design,
            &job.plan,
            &job.material,
            &options,
            control.flag(),
            &progress,
        )
    })
}
