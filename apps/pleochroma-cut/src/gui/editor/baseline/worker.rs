//! The scoring thread of the Baseline strip, and the handle the UI thread polls.
//!
//! The same pattern as `gui::editor::sweep::run`: a job runs on a thread of its own and a timer
//! on the UI thread polls the [`PolledJob`] (the UI thread owns `Rc`s that a worker cannot reach,
//! so the worker never calls back). A job scores one design: the design now, from the masts the
//! solve just produced (it never solves), or the Baseline (from its own masts, or with a solve
//! of its own when it has none). The shared Baseline book says which and when.
//!
//! Everything is rated under the Grading tray at the canonical light pose, like Optimize,
//! Retarget and Angle Sweep, so a delta, a trial and a sweep row compare directly whatever
//! lighting the viewport shows.

use crate::gui::{background::PolledJob, editor::material_lookup::StoneMaterial};
use pleochroma::{color::metrics::AxisProfile, geometry::meet_solver::SolvedTier};
use pleochroma_cut_core::Design;
use pleochroma_editor::sweep::{
    Cancelled, RowMetrics, ScoreOutcome, SweepOptions, score_design_with_profiles,
};
use std::{
    io,
    sync::{Arc, atomic::AtomicBool},
};

/// Everything a scoring run reads, owned so it can move to the worker thread.
pub(super) struct Job {
    /// The design to score: the design now or the Baseline's.
    pub design: Arc<Design>,
    /// Its masts when known; without them the worker solves the design itself, once.
    pub solved: Option<Vec<SolvedTier>>,
    /// The design now's material, resolved against the catalogue (at its refractive index when
    /// it names none): both sides are scored under it.
    pub material: StoneMaterial,
    /// Also measure the tilt performance (a few seconds), for "Measure Tilt": the four 181-point
    /// profiles, which the strip averages over the range in force when it shows them.
    pub tilt: bool,
}

/// What a run made of its design.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Part {
    /// Scored; `None` is a design that gives no stone. Boxed: by far the largest variant
    /// (`clippy::large_enum_variant`).
    Scored(Option<Box<RowMetrics>>),
    /// Stopped before it was scored.
    Cancelled,
}

/// What a finished run hands back.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Scored {
    /// The figures; their tilt average, when measured, is the all-tilts mean the scoring tools
    /// use.
    pub part: Part,
    /// The tilt profiles, when "Measure Tilt" ran.
    pub profiles: Option<Vec<AxisProfile>>,
}

/// Starts `job` on a worker thread. Dropping the handle stops the job.
///
/// # Errors
///
/// The operating system refused the thread.
pub(super) fn start(job: Job) -> io::Result<PolledJob<Scored>> {
    PolledJob::start_for_view("baseline-deltas", 1, move |control| run(&job, control.flag()))
}

/// Scores what `job` asks for under the Grading tray.
pub(super) fn run(job: &Job, cancel: &AtomicBool) -> Scored {
    // A design is scored in the orientation it gives its own stone (the scoring orients and
    // sizes the material for the design it is given), so a Baseline cut with another Crystal
    // Axis is compared as it was.
    let (part, profiles) = score_one(
        &job.design,
        job.solved.as_deref(),
        &job.material,
        job.tilt,
        cancel,
    );
    Scored { part, profiles }
}

/// Scores one design under `material`; with `tilt` it also measures the four tilt profiles, the
/// figure "Measure Tilt" shows, and returns them.
///
/// One scoring run builds the stone once, measures its fan extent once, and scores the quick
/// figures and the tilt sweep on it (`score_design_with_profiles`): the score's tilt average is
/// the all-tilts mean of the profiles (`average_axis_profiles`, the figure the scoring tools
/// use). The strip averages the profiles again over the range in force when it shows them, so a
/// new range never traces a pose. A Baseline without masts is solved once inside that call.
fn score_one(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    material: &StoneMaterial,
    tilt: bool,
    cancel: &AtomicBool,
) -> (Part, Option<Vec<AxisProfile>>) {
    let options = SweepOptions {
        tilt_average: tilt,
        workers: 1,
    };
    match score_design_with_profiles(design, solved, material, &options, cancel) {
        Ok(ScoreOutcome::Scored(scored)) => (
            Part::Scored(Some(Box::new(scored.metrics))),
            scored.profiles,
        ),
        Ok(ScoreOutcome::NoStone(_)) => (Part::Scored(None), None),
        Err(Cancelled) => (Part::Cancelled, None),
    }
}
