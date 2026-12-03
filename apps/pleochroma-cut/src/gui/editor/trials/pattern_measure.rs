//! "Measure the Pattern": the rock stack of one trial, and of the Baseline it is read against,
//! traced on demand under the Grading tray.
//!
//! It never runs by itself: the button in the Trials detail starts it, for the selected trial
//! only (about 33 units, and as many again for the Baseline's design when it has none yet). One
//! thread does the work and the UI thread's timer files what has come in ([`Run::take`]); the
//! thread never calls back, like [`super::rescore`]. The material is resolved as the re-score
//! resolves it, so the pattern figures and the trial's other figures describe one stone.

use crate::gui::editor::material_lookup::{EditorMaterialLookup, resolved_gem_material_for_design};
use pleochroma::{
    color::metrics::{
        PatternFigures, PatternRequest, evaluate_pattern_stack_finished, pattern_figures,
    },
    geometry::{
        meet_solver::SolvedTier,
        stone_metrics::{SolidStatus, build_solid_mesh},
    },
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{
    Design, MaterialSelection, explore::SensedStone, optimize::canonical_environment,
};
use pleochroma_editor::trials::MeasuredPattern;
use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

/// A design to trace, with its masts when they are at hand.
pub(super) struct Subject {
    pub design: Design,
    /// Its solved masts; without them the design is solved on the thread.
    pub solved: Option<Vec<SolvedTier>>,
}

/// Everything a run reads, owned so it can move to the worker thread.
pub(super) struct Job {
    /// The trial's number: the figures are filed under it.
    pub number: u32,
    /// The trial's design.
    pub trial: Subject,
    /// The Baseline's design, when there is one: the figures the trial is read against.
    pub baseline: Option<Subject>,
    /// The material of the design now (its refractive index filled in when it names none).
    pub material: MaterialSelection,
    /// The custom catalogue materials the selection may name.
    pub custom_materials: Vec<GemMaterial>,
}

/// What a run delivers: the trial's number and its figures; `None` for a design that gives no
/// stone (the detail then says so and offers nothing more to do).
pub(super) type Done = (u32, Option<MeasuredPattern>);

/// A running job, seen from the UI thread. Dropping it stops the job.
pub(super) struct Run {
    number: u32,
    cancel: Arc<AtomicBool>,
    result: Arc<Mutex<Option<Done>>>,
    worker: Option<JoinHandle<()>>,
}

impl Run {
    /// The trial's number this run measures.
    #[must_use]
    pub(super) const fn number(&self) -> u32 {
        self.number
    }

    /// Whether the thread has ended. Look at this before [`Self::take`]: the thread stores its
    /// figures before it ends.
    pub(super) fn is_over(&self) -> bool {
        self.worker.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// The figures, once, after the run ended; `None` while it runs or after it was cancelled.
    pub(super) fn take(&self) -> Option<Done> {
        self.result
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take()
            && worker.is_finished()
        {
            // reason: a panic on the worker only means the figures stay unmeasured.
            let _ = worker.join();
        }
    }
}

/// Starts `job` on a worker thread.
///
/// # Errors
///
/// A sentence for the cutter when the operating system refuses the thread.
pub(super) fn start(job: Job) -> Result<Run, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    let result = Arc::new(Mutex::new(None));
    let number = job.number;
    let worker = {
        let cancel = Arc::clone(&cancel);
        let result = Arc::clone(&result);
        thread::Builder::new()
            .name("trials-pattern".to_owned())
            .spawn(move || run(&job, &cancel, &result))
            .map_err(|error| format!("The pattern could not be measured: {error}."))?
    };
    Ok(Run {
        number,
        cancel,
        result,
        worker: Some(worker),
    })
}

/// The pattern figures of `subject` under the Grading tray; `None` when it gives no closed stone,
/// or when `cancel` stopped the trace.
fn measure(
    subject: &Subject,
    job: &Job,
    lookup: &EditorMaterialLookup<'_>,
    cancel: &AtomicBool,
) -> Option<PatternFigures> {
    let design = &subject.design;
    let own;
    let solved: &[SolvedTier] = if let Some(masts) = &subject.solved {
        masts
    } else {
        own = design.solve().ok()?;
        &own
    };
    let planes = design.planes_from_solved(solved);
    if !matches!(build_solid_mesh(&planes), SolidStatus::Closed(_)) {
        return None;
    }
    let material = resolved_gem_material_for_design(&job.material, lookup, &design.render_effects);
    let stone = SensedStone::of(design, solved, &planes);
    let cancelled = || cancel.load(Ordering::Relaxed);
    let stack = evaluate_pattern_stack_finished(
        stone.finished(),
        &material,
        canonical_environment(),
        &PatternRequest::rock(),
        None,
        &cancelled,
    )?;
    Some(pattern_figures(&stack))
}

/// Traces the trial, then the Baseline, and stores the figures.
fn run(job: &Job, cancel: &AtomicBool, result: &Mutex<Option<Done>>) {
    let lookup = EditorMaterialLookup::new(&job.custom_materials);
    let Some(trial) = measure(&job.trial, job, &lookup, cancel) else {
        // A cancelled run stores nothing; a design without a stone stores "no figures".
        if !cancel.load(Ordering::Relaxed) {
            *result.lock().unwrap_or_else(PoisonError::into_inner) = Some((job.number, None));
        }
        return;
    };
    let baseline = job
        .baseline
        .as_ref()
        .and_then(|subject| measure(subject, job, &lookup, cancel));
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    *result.lock().unwrap_or_else(PoisonError::into_inner) =
        Some((job.number, Some(MeasuredPattern { trial, baseline })));
}
