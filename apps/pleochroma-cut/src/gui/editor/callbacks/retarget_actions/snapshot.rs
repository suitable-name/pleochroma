//! "Set as Baseline" and "Compare to Baseline". The ids, callbacks and event keys keep their
//! "snapshot" names, which tutorial routes use.
//!
//! The Baseline is what every later change is read against. The design-comparison feature lives
//! behind this dialog's own shell (`RetargetModel.compare_open`).
//!
//! Two holders live here: [`DESIGN_SNAPSHOT`], the Baseline (`gui::editor::baseline` shows its
//! figures and decides when it is replaced), and [`RETARGET_ORIGINAL`], the design as it was
//! before the last Retarget Apply, which the Optimize compare picker offers as "Original".

use crate::{
    BaselineDiffItem, BaselineDiffStatus, EditorModel, MainWindow, RetargetModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::{self, Lost, Question},
        editor::{
            baseline, guide::claim_guide_compare, native_io,
            state::EditorState,
            view::{self, design_label},
        },
        messages::MessageKind,
        show_toast,
        thread_start::{refusal_sentence, start_thread},
        tutorial_events::raise,
    },
};
use compare_request::{
    BASELINE_REPLACED_TEXT, CompareRequest, DESIGN_MOVED_TEXT, Ended, Missing,
    Standing, Step,
};
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    guide::solving_events::COMPARE_OPENED,
    snapshot::{
        DesignSnapshot, DiffRowView, DiffStatus, NO_BASELINE, SnapshotOrigin, compare_rows,
        snapshot_summary,
    },
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
};

crate::gui::window_local::window_local! {
    /// The Baseline: a design plus its solved masts. Set by Set as Baseline
    /// ([`setup_snapshot_callbacks`]'s `snapshot_design` handler), when a design opens, and
    /// after an Optimize or Retarget apply (`gui::editor::baseline`). Read by the
    /// `compare_to_snapshot` handler. Thread-local because Slint's event loop is single-threaded;
    /// kept out of `EditorState` like [`super::RETARGET_ASYNC`].
    static DESIGN_SNAPSHOT: Option<DesignSnapshot>, holds: |_| false;

    /// The design before the last Retarget Apply, with its masts when known. Held in memory only,
    /// never written to the library. Kept apart from [`DESIGN_SNAPSHOT`], because a Retarget
    /// Apply replaces the Baseline and must not lose this one.
    static RETARGET_ORIGINAL: Option<DesignSnapshot>, holds: |_| false;
}

thread_local! {
    /// Bumped whenever [`DESIGN_SNAPSHOT`] is replaced, so a late figure or background solve can
    /// tell that it belongs to an older Baseline. It counts per thread, like the store it
    /// describes: a replacement on another thread says nothing about this thread's Baseline.
    static SNAPSHOT_EPOCH: Cell<u64> = const { Cell::new(0) };

    /// Bumped every time [`RETARGET_ORIGINAL`] is replaced: the guard for the background solve
    /// of the original's masts. It counts per thread, like the store it describes.
    static ORIGINAL_EPOCH: Cell<u64> = const { Cell::new(0) };
}

/// Advances the Baseline and Retarget epochs so late solves are stale.
pub(in crate::gui::editor) fn release_window_state() {
    next_snapshot_epoch();
    next_original_epoch();
}

/// Moves [`SNAPSHOT_EPOCH`] on and returns the new value.
fn next_snapshot_epoch() -> u64 {
    let epoch = SNAPSHOT_EPOCH.get() + 1;
    SNAPSHOT_EPOCH.set(epoch);
    epoch
}

/// Moves [`ORIGINAL_EPOCH`] on and returns the new value.
fn next_original_epoch() -> u64 {
    let epoch = ORIGINAL_EPOCH.get() + 1;
    ORIGINAL_EPOCH.set(epoch);
    epoch
}

/// Replaces the Baseline and returns its epoch (see [`SNAPSHOT_EPOCH`]).
pub(in crate::gui::editor) fn install_baseline(snapshot: DesignSnapshot) -> u64 {
    let epoch = next_snapshot_epoch();
    DESIGN_SNAPSHOT.set(Some(snapshot));
    epoch
}

/// Drops the Baseline, for a test of a state without one.
#[cfg(test)]
pub(in crate::gui::editor) fn release_snapshot() {
    next_snapshot_epoch();
    DESIGN_SNAPSHOT.set(None);
}

/// The Baseline's epoch and whether one is held. The epoch changes whenever the Baseline is
/// replaced or released, by any path, so a reader can tell its figures belong to another one.
#[must_use]
pub(in crate::gui::editor) fn baseline_marker() -> (u64, bool) {
    (
        SNAPSHOT_EPOCH.get(),
        DESIGN_SNAPSHOT.with(Option::is_some),
    )
}

/// A copy of the Baseline with the epoch it was read at, for scoring it; `None` without one.
#[must_use]
pub(in crate::gui::editor) fn baseline_clone() -> Option<(u64, DesignSnapshot)> {
    DESIGN_SNAPSHOT.with(|cell| {
        cell
            .as_ref()
            .map(|snapshot| (SNAPSHOT_EPOCH.get(), snapshot.clone()))
    })
}

/// Stores `solved` into the Baseline when it is still Baseline `epoch`, still without masts and
/// the mast count fits its design: a Baseline set without a solve (a design just opened, or
/// just applied) gets its masts from the solve of that very design.
pub(in crate::gui::editor) fn fill_baseline_masts(epoch: u64, solved: Vec<SolvedTier>) {
    if SNAPSHOT_EPOCH.get() != epoch {
        return;
    }
    DESIGN_SNAPSHOT.with_mut(|cell| {
        if let Some(snapshot) = cell.as_mut()
            && snapshot.solved.is_none()
            && solved.len() == snapshot.design.tiers.len()
        {
            snapshot.solved = Some(solved);
        }
    });
}

/// The shared cache's masts when they describe the design at `generation` with `tier_count`
/// tiers. Every edit bumps the generation, so a match is a solve of this very design (B1
/// Set as Baseline and Compare take the cache only on that revision check and
/// otherwise solve in the background).
#[must_use]
fn current_cached_masts(
    cache: &view::SolidLastSolved,
    generation: u64,
    tier_count: usize,
) -> Option<Vec<SolvedTier>> {
    cache
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .filter(|held| held.generation == generation && held.masts.len() == tier_count)
        .map(|held| held.masts.clone())
}

mod compare_request;
pub(in crate::gui::editor) use compare_request::CompareQuestion;
#[cfg(test)]
mod tests;

/// The Baseline's design and label, for the visual compare window's
/// "Compare visually..." entry (`gui::editor::compare`) -- `None` when none is held. A clone:
/// the compare window only ever reads it, and the Baseline itself stays exactly as set.
#[must_use]
pub(in crate::gui::editor) fn snapshot_for_compare() -> Option<(Design, String)> {
    DESIGN_SNAPSHOT.with(|cell| {
        cell
            .as_ref()
            .map(|snapshot| (snapshot.design.clone(), snapshot.label.clone()))
    })
}

/// Holds `design`, solved to `solved`, as the Baseline "Compare to Baseline" and "Compare
/// visually..." measure against -- what Set as Baseline does for the open design, without its
/// toast. A guide's "Build this design" lesson holds the library design it rebuilds this way
/// while its last step is open, so the learner's stone can be compared with the original.
pub(in crate::gui::editor) fn hold_reference_snapshot(
    ui: &MainWindow,
    design: Design,
    solved: Vec<SolvedTier>,
    label: &str,
) {
    install_baseline(DesignSnapshot {
        design,
        solved: Some(solved),
        label: label.to_string(),
        origin: SnapshotOrigin::LessonOriginal,
    });
    ui.global::<EditorModel>().set_has_snapshot(true);
    crate::gui::editor::compare::baseline_changed(ui);
}

/// The label of the original held on Retarget Apply, e.g. `Before retarget to Sapphire`.
#[must_use]
pub(in crate::gui::editor) fn original_snapshot_label(target: &str) -> String {
    format!("Before retarget to {target}")
}

/// The design as it was before the last Retarget Apply, with its label -- `None` when no
/// Retarget has been applied in this session.
#[must_use]
pub(in crate::gui::editor) fn original_for_compare() -> Option<(Design, String)> {
    RETARGET_ORIGINAL.with(|cell| {
        cell
            .as_ref()
            .map(|snapshot| (snapshot.design.clone(), snapshot.label.clone()))
    })
}

/// Holds the design as it was before a Retarget Apply as the Retarget original, replacing any
/// earlier one (in memory only; no database write). `solved` is the cached solve of that design
/// when one is at hand; without it the original's mast diff simply has no old masts until
/// [`solve_original_masts_in_background`] fills them. Returns the original's epoch for that call.
pub(in crate::gui::editor) fn hold_original_before_retarget(
    design: Design,
    solved: Option<Vec<SolvedTier>>,
    label: &str,
) -> u64 {
    let epoch = next_original_epoch();
    RETARGET_ORIGINAL.with_mut(|cell| {
        *cell = Some(DesignSnapshot {
            design,
            solved,
            label: label.to_string(),
            origin: SnapshotOrigin::RetargetApply,
        });
    });
    epoch
}

/// Solves `design` (the original held by [`hold_original_before_retarget`] as original
/// `epoch`) on a worker and stores the masts into that original on the UI thread. Used when
/// the check run holds no analysis of that design; the result is dropped when a newer
/// original replaced the held one meanwhile.
pub(in crate::gui::editor) fn solve_original_masts_in_background(
    ui: &MainWindow,
    design: Design,
    epoch: u64,
) {
    let weak = ui.as_weak();
    let started = start_original_solve(design, move |solved| {
        // reason: a closed window simply has no original left to fill.
        let _ = weak.upgrade_in_event_loop(move |_ui| fill_original_masts(epoch, solved));
    });
    if let Err(error) = started {
        let what = "The masts of the design before the retarget could not be computed";
        show_toast(ui, &refusal_sentence(what, &error), MessageKind::Error);
    }
}

/// Solves `design` on a worker and hands the masts to `deliver` there.
///
/// # Errors
///
/// The system refused the thread; `deliver` is dropped uncalled.
pub(super) fn start_original_solve(
    design: Design,
    deliver: impl FnOnce(Option<Vec<SolvedTier>>) + Send + 'static,
) -> std::io::Result<()> {
    start_thread("retarget-original", move || deliver(design.solve().ok())).map(drop)
}

/// Stores `solved` into the held Retarget original when it is still original `epoch`, still
/// without masts, and the mast count fits its design.
fn fill_original_masts(epoch: u64, solved: Option<Vec<SolvedTier>>) {
    if ORIGINAL_EPOCH.get() != epoch {
        return;
    }
    RETARGET_ORIGINAL.with_mut(|cell| {
        if let Some(snapshot) = cell.as_mut()
            && snapshot.solved.is_none()
            && solved
                .as_ref()
                .is_some_and(|s| s.len() == snapshot.design.tiers.len())
        {
            snapshot.solved = solved;
        }
    });
}

/// The dialog's state for a comparison status.
const fn status_item(status: DiffStatus) -> BaselineDiffStatus {
    match status {
        DiffStatus::Same => BaselineDiffStatus::Same,
        DiffStatus::Changed => BaselineDiffStatus::Changed,
        DiffStatus::Moved => BaselineDiffStatus::Moved,
        DiffStatus::Added => BaselineDiffStatus::Added,
        DiffStatus::Removed => BaselineDiffStatus::Removed,
    }
}

/// Maps the comparison rows (`pleochroma_editor::snapshot::compare_rows`) to
/// [`RetargetModel::compare_rows`] rows: the place and name of a tier, its Before and After
/// angles, the signed mast delta and the change status as a state and as its word.
#[must_use]
pub(super) fn compare_row_items(rows: Vec<DiffRowView>) -> Vec<BaselineDiffItem> {
    rows.into_iter()
        .map(|v| BaselineDiffItem {
            // First: it borrows the whole row, before the fields below are moved out.
            place: v.place_text().into(),
            // The row's position in the current design, or in the Baseline for a removal.
            tier_index: i32::try_from(v.position_after.or(v.position_before).unwrap_or(0))
                .unwrap_or(i32::MAX),
            name: v.name.into(),
            old_angle: v.old_angle.into(),
            new_angle: v.new_angle.into(),
            mast_change: v.mast_delta.into(),
            status_label: v.status.label().into(),
            status: status_item(v.status),
        })
        .collect()
}

/// What the measuring of one comparison reads; it holds nothing of the window, so a worker can
/// take it.
struct ComparedData {
    baseline: DesignSnapshot,
    design: Arc<Design>,
    design_masts: Option<Vec<SolvedTier>>,
    custom: Arc<Vec<GemMaterial>>,
}

/// The table and the sentence of one comparison.
struct Compared {
    rows: Vec<DiffRowView>,
    sentence: String,
}

/// Diffs the Baseline against the design and describes the optical difference in words
/// (`pleochroma_editor::snapshot::snapshot_summary`), under the grading tray. Solving and
/// tracing happen here, so it runs on a worker.
fn measure(data: &ComparedData) -> Compared {
    let current = data.design_masts.as_deref();
    // A rename, constraint, cheater offset, note or frosting change, and every concave tier
    // change, count as differences here as well as in the angle, indices and mast.
    Compared {
        rows: compare_rows(&data.baseline, &data.design, current),
        sentence: snapshot_summary(
            &data.baseline.design,
            data.baseline.solved.as_deref(),
            &data.design,
            current,
            &data.custom,
        ),
    }
}

/// The tail of `compare_to_snapshot`: measures the finished request on a worker, then opens
/// the dialog's Compare mode with [`land_comparison`].
fn show_compare_to_snapshot(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    request: CompareRequest,
) {
    let (question, data) = request.into_parts(RenderContext::custom_catalog(render_ctx));
    background::run_in_background(
        "baseline-compare",
        ui,
        move || measure(&data),
        move |ui: &MainWindow, answer| land_comparison(ui, &question, answer),
    );
}

/// Shows the measured comparison (`RetargetModel.compare_open`, which mounts
/// `retarget_dialog/baseline_compare.slint`) while it is still what was asked for.
fn land_comparison(ui: &MainWindow, question: &CompareQuestion, answer: Result<Compared, Lost>) {
    let baseline_epoch = baseline_marker().0;
    if !question.may_reply(ui, baseline_epoch) {
        return;
    }
    let compared = match answer {
        Ok(compared) => compared,
        Err(lost) => {
            let sentence = lost.sentence("The comparison with the Baseline could not be worked out");
            show_toast(ui, &sentence, MessageKind::Error);
            return;
        }
    };
    match question.standing(baseline_epoch) {
        Standing::Wanted => {}
        Standing::NewerPress => return,
        Standing::DesignMoved => {
            show_toast(ui, DESIGN_MOVED_TEXT, MessageKind::Info);
            return;
        }
        Standing::BaselineReplaced => {
            show_toast(ui, BASELINE_REPLACED_TEXT, MessageKind::Info);
            return;
        }
    }
    let model = ui.global::<RetargetModel>();
    let rows = compare_row_items(compared.rows);
    model.set_compare_rows(ModelRc::new(VecModel::from(rows)));
    model.set_compare_label(
        format!(
            "\"{}\" vs. current (\"{}\")\n{}",
            question.baseline_label, question.label, compared.sentence
        )
        .into(),
    );
    model.set_compare_open(true);
    raise(ui, COMPARE_OPENED);
}

/// Carries out the next step of `request`: tells why it ends, solves the side that is missing,
/// or shows the table.
fn go_on(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>, request: CompareRequest) {
    let baseline_epoch = baseline_marker().0;
    if !request.may_reply(ui, baseline_epoch) {
        return;
    }
    match request.step(baseline_epoch) {
        // The newer press shows its own.
        Step::Drop => {}
        Step::Tell(text) => show_toast(ui, text, MessageKind::Info),
        Step::Solve(side) => solve_side(ui, render_ctx, request, side),
        Step::Show => show_compare_to_snapshot(ui, render_ctx, request),
    }
}

/// Solves `side` in the background, files the answer and goes on. The Baseline keeps its masts
/// for the next comparison.
fn solve_side(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    mut request: CompareRequest,
    side: Missing,
) {
    let design = match &side {
        Missing::Baseline(design) | Missing::Design(design) => Arc::clone(design),
    };
    let render_ctx = Arc::clone(render_ctx);
    native_io::solve_proposal_then(ui, design, move |ui, _, result| {
        if !request.may_reply(ui, baseline_marker().0) {
            return;
        }
        if matches!(side, Missing::Baseline(_))
            && let Ok(solved) = &result
        {
            fill_baseline_masts(request.epoch(), solved.clone());
        }
        match request.land(&side, result) {
            Ok(()) => go_on(ui, &render_ctx, request),
            Err(Ended::Say(text)) => show_toast(ui, &text, MessageKind::Info),
            Err(Ended::Silent) => {}
        }
    });
}

/// Registers Set as Baseline and Compare to Baseline. The command bar and the Baseline strip
/// trigger `EditorModel.snapshot_design()` and `compare_to_snapshot()`, and `gui::editor`
/// registers this function at startup.
///
/// `snapshot_design` holds `state.design` as it is at the press as the Baseline
/// ([`baseline::set_baseline_to`], which fills [`DESIGN_SNAPSHOT`]). Its masts are those of
/// `solid_last_solved` when they match the design; otherwise they arrive with the next solve of
/// that design. It asks for no solve of its own.
///
/// `compare_to_snapshot` diffs the Baseline against the current design: it solves in the
/// background whatever either side is missing, checks that the question still stands before
/// every step, and measures on a worker ([`go_on`], [`show_compare_to_snapshot`]).
pub(in crate::gui::editor) fn setup_snapshot_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    solid_last_solved: &view::SolidLastSolved,
) {
    {
        let state = Rc::clone(state);
        let solid_last_solved = Arc::clone(solid_last_solved);
        let ui_weak = ui.as_weak();
        ui.global::<EditorModel>().on_snapshot_design(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let (design, generation, label, cached) = {
                let st = state.borrow();
                let generation = st.current_generation();
                let cached =
                    current_cached_masts(&solid_last_solved, generation, st.design.tiers.len());
                (st.design.clone(), generation, design_label(&st), cached)
            };
            baseline::set_baseline_to(&ui, &design, cached, Some(generation), &label);
        });
    }

    {
        let state = Rc::clone(state);
        let render_ctx = Arc::clone(render_ctx);
        let solid_last_solved = Arc::clone(solid_last_solved);
        let ui_weak = ui.as_weak();
        let question = Question::default();
        ui.global::<EditorModel>().on_compare_to_snapshot(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let guide = claim_guide_compare(&ui);
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let Some((epoch, baseline)) = baseline_clone() else {
                show_toast(&ui, NO_BASELINE, MessageKind::Error);
                return;
            };
            let request = {
                let st = state.borrow();
                let cached = current_cached_masts(
                    &solid_last_solved,
                    st.current_generation(),
                    st.design.tiers.len(),
                );
                CompareRequest::new(
                    question.ask(),
                    epoch,
                    &st,
                    design_label(&st),
                    baseline,
                    cached,
                    guide,
                )
            };
            go_on(&ui, &render_ctx, request);
        });
    }

    let ui_weak = ui.as_weak();
    ui.global::<RetargetModel>().on_compare_close(move || {
        if let Some(ui) = ui_weak.upgrade() {
            ui.global::<RetargetModel>().set_compare_open(false);
        }
    });
}
