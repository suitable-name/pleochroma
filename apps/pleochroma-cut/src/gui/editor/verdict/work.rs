//! The verdict's worker: the geometry checks and the optical measurement, off the UI thread.
//!
//! [`compute`] is the whole job and is pure (a design, its masts and a material in, the
//! verdict's inputs out), so it is what the tests call. [`spawn`] runs it on a thread and
//! hands the result back to [`super::finish`] on the UI thread.
//!
//! The job never solves: the masts come from the solve the caller already has. What it does
//! is geometry (the planes, the solid mesh, the manufacturability checks, a few milliseconds)
//! and, when the design names a material, one fast table-up optical measurement (about 2 ms,
//! the same one the Retarget dialog's table uses).
//!
//! The windowing Check also reads the 10 degree tilt: the RI range worker
//! (`gui::editor::ri_range`) traces it at the design's own index, and [`apply_small_tilt`] feeds
//! it into the verdict on screen when it lands, so the Check updates in place and nothing is
//! measured twice.

use crate::gui::messages::MessageKind;
use super::{SLOT, finish, present, services};
use crate::{
    MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            native_io::{CatalogueSource, saved_catalogue_source},
            ri_range,
            state::EditorState,
        },
        thread_start::{refusal_sentence, start_view_worker},
        window_local::window_local,
    },
};
use pleochroma::{
    geometry::{GpuFacetPlane, meet_solver::SolvedTier},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{Design, crystal_axis::ColorPresetMemo};
use pleochroma_editor::{
    material_lookup::design_stone_material,
    retarget::metrics::measure_column_with_finishes_while,
    solve_policy::design_to_gpu_planes_from_solved,
    solved_stone::SolvedStone,
    verdict::{
        SolveFacts, VanishSnapshot, VerdictInputs, axis_fact, evaluate, gather, vanish_snapshot,
    },
};
use std::{
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

window_local! {
    /// The inputs of the latest verdict that landed, with the request's serial, so the RI range
    /// can be added to them without measuring again.
    static LAST_INPUTS: Option<(u64, VerdictInputs)>, holds: |_| false;
}

/// Everything a worker needs, bundled so the debounce timer can hold it until it fires.
pub(super) struct Job {
    /// A copy of the design the verdict is about.
    pub(super) design: Design,
    /// The masts of its solve, or `None` when it did not solve.
    pub(super) solved: Option<Arc<[SolvedTier]>>,
    /// The design's effective refractive index (what the tier table's margins use).
    pub(super) n_d: f64,
    /// The custom materials the design's material is looked up in.
    pub(super) custom: Arc<Vec<GemMaterial>>,
    /// The render context whose color presets the worker reads. The worker waits for its lock,
    /// the UI thread does not.
    pub(super) render_ctx: Arc<Mutex<RenderContext>>,
    /// The window stopped accepting verdict work.
    pub(super) view_closed: Arc<AtomicBool>,
    /// The request this job answers; a newer request makes the result a stale one.
    pub(super) serial: u64,
    /// The window to report to.
    pub(super) ui_weak: slint::Weak<MainWindow>,
}

/// The design's material as the tracer sees it, when the design names one.
///
/// A preset or a refractive-index override counts. `None` for a design with no material set:
/// there is nothing to measure then, and the verdict is worked out without the optical figures.
/// A named material the catalog cannot give, or an index that cannot be traced, is refused the
/// same way: no figures, never figures of another material. The material is rated on the
/// stone's own `planes`, as the render sizes it.
fn design_gem(
    design: &Design,
    custom: &[GemMaterial],
    planes: &[GpuFacetPlane],
) -> Option<GemMaterial> {
    let material = &design.material;
    if material.name.is_none() && material.refractive_index_override.is_none() {
        return None;
    }
    design_stone_material(design, custom)
        .ok()
        .map(|stone| stone.rated(design, planes))
}

/// The verdict's inputs for `design`: the geometry facts of [`gather`] and, when the stone
/// closes and the design names a material, the optical figures.
///
/// `solved` is the mast list of the design's solve (`None` when it did not solve), `n_d` its
/// effective refractive index and `custom` the custom materials to look the design's material
/// up in (`None` skips the measurement). `presets` is the window's color-preset memo, which
/// the Stone tab shares.
///
/// The optical figures are measured under the grading tray, the one environment every rating
/// uses (`pleochroma_editor::rating::RATING_LIGHTING`), not under the viewport's lighting: the
/// verdict must read the same in every lighting, and in the CLI's `validate`.
#[cfg(test)]
pub(super) fn compute(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    n_d: f64,
    custom: Option<&[GemMaterial]>,
    presets: &ColorPresetMemo,
) -> VerdictInputs {
    compute_while(design, solved, n_d, custom, presets, &|| false)
        .expect("an uncancellable design check runs to completion")
}

fn compute_while(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    n_d: f64,
    custom: Option<&[GemMaterial]>,
    presets: &ColorPresetMemo,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<VerdictInputs> {
    if cancelled() {
        return None;
    }
    let inputs = gather(design, solved, n_d, None);
    if cancelled() {
        return None;
    }
    if inputs.solve != SolveFacts::Closed {
        return Some(inputs);
    }
    let (Some(solved), Some(custom)) = (solved, custom) else {
        return Some(inputs);
    };
    // The material is sized on the planes in the tracer's own format.
    let gpu_planes = design_to_gpu_planes_from_solved(design, solved);
    let Some(gem) = design_gem(design, custom, &gpu_planes) else {
        return Some(inputs);
    };
    // The crystal-axis note (informational only: it never changes the verdict's level).
    let inputs = inputs.with_axis(axis_fact(design, &gem, None, presets));
    // The figures are those of the finished stone, concave tools cut out of it, as the render
    // and the RI range worker see it; without one there are none.
    let column = SolvedStone::new(design, solved).and_then(|stone| {
        measure_column_with_finishes_while(
            stone.planes(),
            stone.tools(),
            stone.finishes(),
            &gem,
            cancelled,
        )
    });
    (!cancelled()).then(|| inputs.with_optics(column))
}

/// What a worker hands back: the verdict's inputs and the facets that vanish in the design.
pub(super) type Outcome = (VerdictInputs, VanishSnapshot);

/// The library row the design EQUALS, at the revision it was loaded or saved. `None` for a
/// design with unsaved edits or without a row, and while the editor state is held: its range is
/// then traced and not stored.
pub(super) fn saved_row(editor: &RefCell<EditorState>) -> Option<CatalogueSource> {
    editor
        .try_borrow()
        .ok()
        .and_then(|editor| saved_catalogue_source(&editor))
}

/// Hands the design of `job` to the RI range worker: the hint shows at once and the trace starts
/// once changes pause. Called on the UI thread, wherever the verdict's worker starts.
fn hand_to_ri_range(job: &Job) {
    let Some(ui) = job.ui_weak.upgrade() else {
        return;
    };
    // The key is read here, when the job starts, not when the solve landed: between the two only
    // an edit that leaves the solve alone can come (every other one stops the waiting job), and
    // the design the range worker holds must be the one after it.
    let Some(key) = super::open_design_key() else {
        return;
    };
    let saved = services().and_then(|services| saved_row(&services.editor));
    ri_range::note_solved(
        &job.design,
        job.solved.as_deref(),
        job.n_d,
        saved,
        key,
    );
    ri_range::design_changed(&ui);
}

/// Runs `job` on a worker thread; the result comes back through [`finish`] on the UI thread.
pub(super) fn spawn(job: Job) {
    let sense = crate::gui::editor::explore::current_sense();
    spawn_with(job, move |job, presets, cancelled| {
        let inputs = compute_while(
            &job.design,
            job.solved.as_deref(),
            job.n_d,
            Some(job.custom.as_slice()),
            presets,
            cancelled,
        )?
        .with_sense(sense.as_deref());
        let vanished = vanish_snapshot(&job.design, &inputs);
        Some((inputs, vanished))
    });
}

pub(super) fn spawn_with(
    job: Job,
    check: impl FnOnce(&Job, &ColorPresetMemo, &(dyn Fn() -> bool + Sync)) -> Option<Outcome>
        + Send
        + 'static,
) {
    if job.view_closed.load(Ordering::Acquire) {
        return;
    }
    hand_to_ri_range(&job);
    let job_serial = job.serial;
    let ui_refused = job.ui_weak.clone();
    let started = start_view_worker("design-checks", move || {
        let cancelled = || job.view_closed.load(Ordering::Acquire);
        if cancelled() {
            return;
        }
        // Waiting for the render context costs the UI nothing. This lock only copies the memo.
        let presets = job
            .render_ctx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .color_presets
            .clone();
        if cancelled() {
            return;
        }
        let had_solution = job.solved.is_some();
        let serial = job.serial;
        // A panic still responds so the badge can retain its previous figures.
        let outcome = match catch_unwind(AssertUnwindSafe(|| check(&job, &presets, &cancelled))) {
            Ok(Some(outcome)) => Ok(outcome),
            Ok(None) => return,
            Err(error) => Err(error),
        };
        if cancelled() {
            return;
        }
        let view_closed = Arc::clone(&job.view_closed);
        let _ = job.ui_weak.upgrade_in_event_loop(move |ui| {
            let land = move |ui: &MainWindow| {
                if view_closed.load(Ordering::Acquire) {
                    return false;
                }
                // The sensing that landed while the worker ran is merged in: the result
                // shows and is remembered with the newest sensing, not the one the worker
                // started with.
                let latest_sense = crate::gui::editor::explore::current_sense();
                let outcome = outcome.map(|(inputs, vanished)| {
                    (inputs.with_sense(latest_sense.as_deref()), vanished)
                });
                if let Ok((inputs, _)) = &outcome {
                    remember_inputs(serial, inputs);
                }
                let kept = finish(ui, serial, had_solution, outcome.ok());
                // The range of this design may have landed before its verdict did.
                apply_small_tilt(ui);
                kept
            };
            #[cfg(feature = "ui-harness")]
            crate::harness_support::VERDICT_LANDINGS.deliver(serial, &ui, land);
            #[cfg(not(feature = "ui-harness"))]
            land(&ui);
        });
    });
    #[cfg(feature = "ui-harness")]
    if started.is_ok() {
        crate::harness_support::VERDICT_LANDINGS.opened(job_serial);
    }
    // The verdict on screen stays, marked out of date; the next solve asks again.
    if let Err(error) = started {
        SLOT.with_mut(|slot| {
            if slot.serial == job_serial {
                slot.asked = None;
            }
        });
        if let Some(ui) = ui_refused.upgrade() {
            let sentence = refusal_sentence("The design could not be checked", &error);
            crate::gui::show_toast(&ui, &sentence, MessageKind::Error);
        }
    }
}

/// Keeps the inputs of the verdict that answers request `serial`.
///
/// A worker that finishes after a newer request's inputs were remembered does not replace them
/// Serials only grow, so an older one is an obsolete result.
pub(super) fn remember_inputs(serial: u64, inputs: &VerdictInputs) {
    LAST_INPUTS.with_mut(|slot| {
        if slot.as_ref().is_some_and(|(kept, _)| *kept > serial) {
            return;
        }
        *slot = Some((serial, inputs.clone()));
    });
}

/// Forgets the remembered inputs, so a test starts from none (the slot is per thread, and a test
/// thread can be reused).
#[cfg(test)]
pub(super) fn forget_inputs() {
    LAST_INPUTS.set(None);
}

/// The inputs of the verdict on screen, when they describe the design as it stands.
pub(super) fn current_inputs() -> Option<VerdictInputs> {
    let (serial, inputs) = LAST_INPUTS.with(Clone::clone)?;
    SLOT.with(|slot| (slot.current && slot.serial == serial).then_some(inputs))
}

/// Adds the RI range worker's 10 degree windowing mean to the verdict on screen and shows the
/// Check again when it changed (while `WINDOWING_CHECK_READS_TILT` is off it never does).
///
/// Called when the range lands and when a verdict lands; does nothing until both exist for the
/// same design.
pub(in crate::gui::editor) fn apply_small_tilt(ui: &MainWindow) {
    let Some(range) = ri_range::latest() else {
        return;
    };
    let Some(inputs) = current_inputs() else {
        return;
    };
    if inputs.solve != SolveFacts::Closed {
        return;
    }
    let inputs = inputs.with_small_tilt_windowing(Some(range.own_small_tilt_windowing()));
    let verdict = present::locked_by_guide(ui, evaluate(&inputs));
    let changed = SLOT.with_mut(|slot| {
        if slot.verdict.as_ref() == Some(&verdict) {
            return false;
        }
        slot.verdict = Some(verdict.clone());
        true
    });
    if changed {
        present::push_verdict(ui, &verdict);
    }
}

/// Adds the sensing result of the Paths mode to the verdict on screen (or takes it away, when the
/// design changed) and shows the Check again when it changed. Called when a sensing lands and when
/// the stored one is dropped.
pub(in crate::gui::editor) fn apply_sense(ui: &MainWindow) {
    let Some(inputs) = current_inputs() else {
        return;
    };
    if inputs.solve != SolveFacts::Closed {
        return;
    }
    let sense = crate::gui::editor::explore::current_sense();
    let inputs = inputs.with_sense(sense.as_deref());
    let serial = SLOT.with(|slot| slot.serial);
    remember_inputs(serial, &inputs);
    let inputs = match ri_range::latest() {
        Some(range) => inputs.with_small_tilt_windowing(Some(range.own_small_tilt_windowing())),
        None => inputs,
    };
    let verdict = present::locked_by_guide(ui, evaluate(&inputs));
    let changed = SLOT.with_mut(|slot| {
        if slot.verdict.as_ref() == Some(&verdict) {
            return false;
        }
        slot.verdict = Some(verdict.clone());
        true
    });
    if changed {
        present::push_verdict(ui, &verdict);
    }
}
