//! The angle-sweep handlers: they run the editor's own sweeps on the design of the
//! design file and answer with the plain-data outcomes (`data.rs`).

use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    material_lookup::{StoneMaterial, design_stone_material},
    retarget::plan::tier_display_name,
    sweep::{
        MAX_SWEEP_CELLS, MAX_SWEEP_STEPS, Sweep2dError, Sweep2dPlan, SweepError, SweepOptions,
        SweepPlan, SweepRange, dialog, dialog2d, plan_sweep, sweep_tier_angle,
        sweep_two_tier_angles,
    },
};

use super::data::{Sweep2dOutcomeData, Sweep2dParams, SweepOutcomeData, SweepParams};
use crate::solve::{JobProgress, SolveHooks, SolveResponse};

/// The message for a two-tier plan whose grid is empty or whose current cell lies
/// outside it: a plan the editor's form never makes.
const MALFORMED_GRID: &str = "The sweep grid does not match the design. Run the sweep again.";

/// Runs the one-tier angle sweep of `params` on `design` -- see the module doc comment.
///
/// Progress streams through [`SolveHooks::on_job`] after each finished row: the message
/// is [`dialog::running_status`], the fraction is the share of rows done and the stage
/// is 0. A set `hooks.cancel` stops the sweep, which still answers
/// [`SolveResponse::AngleSwept`] with the rows it finished. A plan whose tier the design
/// no longer has, or can no longer sweep, answers [`SolveResponse::AnalysisFailed`]
/// with the editor's refusal sentence.
#[must_use]
pub fn run_angle_sweep(
    design: &Design,
    params: &SweepParams,
    custom: &[GemMaterial],
    hooks: &SolveHooks<'_>,
) -> SolveResponse {
    let plan = params.plan.to_editor();
    if let Some(message) = angle_plan_refusal(design, &plan) {
        return analysis_failed(message);
    }
    let material = match sweep_material(design, custom) {
        Ok(material) => material,
        Err(response) => return *response,
    };
    let options = SweepOptions {
        tilt_average: params.tilt_average,
        workers: 1,
    };
    let on_job = hooks.on_job;
    let report = |done: usize, total: usize| {
        on_job(JobProgress {
            message: dialog::running_status(done, total),
            fraction: Some(done_fraction(done, total)),
            stage: 0,
        });
    };
    let progress = SingleThreadProgress(&report);
    let on_progress = |done: usize, total: usize| progress.report(done, total);
    let outcome = sweep_tier_angle(
        design,
        &plan,
        &material,
        &options,
        hooks.cancel,
        &on_progress,
    );
    SolveResponse::AngleSwept(SweepOutcomeData::from(&outcome))
}

/// Runs the two-tier angle sweep of `params` on `design` -- see the module doc comment.
///
/// Progress streams through [`SolveHooks::on_job`] after each finished cell: the
/// message is [`dialog2d::running_status`], the fraction is the share of cells done and
/// the stage is 0. A set `hooks.cancel` stops the sweep, which still answers
/// [`SolveResponse::TwoTierSwept`] with the cells it finished. A plan whose tier the
/// design no longer has, or can no longer sweep, answers
/// [`SolveResponse::AnalysisFailed`] with the editor's refusal sentence.
#[must_use]
pub fn run_two_tier_sweep(
    design: &Design,
    params: &Sweep2dParams,
    custom: &[GemMaterial],
    hooks: &SolveHooks<'_>,
) -> SolveResponse {
    let plan = params.plan.to_editor();
    if let Some(message) = two_tier_plan_refusal(design, &plan) {
        return analysis_failed(message);
    }
    let material = match sweep_material(design, custom) {
        Ok(material) => material,
        Err(response) => return *response,
    };
    let options = SweepOptions {
        tilt_average: params.tilt_average,
        workers: 1,
    };
    let on_job = hooks.on_job;
    let report = |done: usize, total: usize| {
        on_job(JobProgress {
            message: dialog2d::running_status(done, total),
            fraction: Some(done_fraction(done, total)),
            stage: 0,
        });
    };
    let progress = SingleThreadProgress(&report);
    let on_progress = |done: usize, total: usize| progress.report(done, total);
    let outcome = sweep_two_tier_angles(
        design,
        &plan,
        &material,
        &options,
        hooks.cancel,
        &on_progress,
    );
    SolveResponse::TwoTierSwept(Sweep2dOutcomeData::from(&outcome))
}

/// The editor's sweep calls its progress callback from whichever worker finished a row,
/// so the callback type it takes is `Sync`. The web runs every sweep on one worker
/// (`SweepOptions { workers: 1 }`), for which the editor runs its claim loop on the
/// calling thread and starts no worker thread, so the wrapped callback is only ever
/// called on the thread that created it.
struct SingleThreadProgress<'a>(&'a dyn Fn(usize, usize));

// SAFETY: `run_angle_sweep` and `run_two_tier_sweep` always pass a one-worker
// `SweepOptions`. With one worker the editor's `run_claimed` runs the claim loop inline
// on the calling thread and starts no worker thread, so the wrapped callback is never
// reached from another thread and no reference crosses a thread boundary.
unsafe impl Sync for SingleThreadProgress<'_> {}

impl SingleThreadProgress<'_> {
    /// Forwards one finished-unit count to the wrapped callback.
    fn report(&self, done: usize, total: usize) {
        (self.0)(done, total);
    }
}

/// The share of a sweep that is done, clamped to `0..=1`.
fn done_fraction(done: usize, total: usize) -> f32 {
    (done as f32 / total.max(1) as f32).clamp(0.0, 1.0)
}

/// The design's material resolved against the catalog with the session's custom
/// materials, as the desktop's sweep job resolves it; a material that cannot be used is
/// refused with the catalog's sentence, and nothing is rated in another material.
fn sweep_material(
    design: &Design,
    custom: &[GemMaterial],
) -> Result<StoneMaterial, Box<SolveResponse>> {
    design_stone_material(design, custom)
        .map_err(|problem| Box::new(analysis_failed(problem.sentence())))
}

/// The answer for a request that cannot run.
const fn analysis_failed(message: String) -> SolveResponse {
    SolveResponse::AnalysisFailed {
        message,
        missing_anchor: false,
    }
}

/// Why `plan` no longer fits `design`, in the editor's words: its tier is gone, follows
/// a relation, is flat or vertical, or the plan holds more angles than a sweep takes.
/// `None` when the plan can run.
fn angle_plan_refusal(design: &Design, plan: &SweepPlan) -> Option<String> {
    if plan.angles.len() > MAX_SWEEP_STEPS {
        return Some(
            SweepError::TooManySteps {
                steps: plan.angles.len(),
                max: MAX_SWEEP_STEPS,
            }
            .to_string(),
        );
    }
    tier_refusal(design, plan.tier).map(|error| error.to_string())
}

/// Why the grid `plan` no longer fits `design`: one of its tiers is refused with the
/// editor's [`SweepError`] sentence (see [`tier_refusal`]), the same tier is named twice,
/// the grid holds more cells than a two-tier sweep takes, or the grid's current cell
/// lies outside it. `None` when the grid can run.
fn two_tier_plan_refusal(design: &Design, plan: &Sweep2dPlan) -> Option<String> {
    if let Some(error) = tier_refusal(design, plan.tier_a) {
        return Some(error.to_string());
    }
    if let Some(error) = tier_refusal(design, plan.tier_b) {
        return Some(error.to_string());
    }
    if plan.tier_a == plan.tier_b {
        return Some(dialog2d::refusal_text(&Sweep2dError::SameTier {
            tier: tier_display_name(design, plan.tier_a),
        }));
    }
    let cells = plan.angles_a.len().saturating_mul(plan.angles_b.len());
    if cells > MAX_SWEEP_CELLS {
        return Some(dialog2d::refusal_text(&Sweep2dError::TooManyCells {
            cells,
            max: MAX_SWEEP_CELLS,
        }));
    }
    let current_in_grid =
        plan.current_col < plan.angles_a.len() && plan.current_row < plan.angles_b.len();
    if plan.angles_a.is_empty() || plan.angles_b.is_empty() || !current_in_grid {
        return Some(MALFORMED_GRID.to_owned());
    }
    None
}

/// Why a sweep cannot take `tier` of `design`, as the editor's own refusal: `plan_sweep`
/// run over the single angle the tier has now runs the editor's sweepability check, so
/// a missing, driven, flat or vertical tier is refused with its [`SweepError`].
/// `None` when a sweep can take the tier.
fn tier_refusal(design: &Design, tier: usize) -> Option<SweepError> {
    let current = design
        .tiers
        .get(tier)
        .map_or(0.0, |swept| swept.angle_deg.abs());
    let range = SweepRange {
        from_deg: current,
        to_deg: current,
        step_deg: 1.0,
    };
    plan_sweep(design, tier, range).err()
}
