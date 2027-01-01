//! "Edit as Text" (Edit > Edit as Text..., and the command palette): the open design's
//! cutting instructions as `.asc` text in a box you can edit, a live check of the text, an
//! Apply that turns the text into the design as one undoable change, Revert, and a line
//! comparison with the saved file or the snapshot.
//!
//! The text, the merge back into the design and the line diff are in
//! `pleochroma_editor::raw_text` (shared and tested there), and so are the dialog's
//! sentences and comparison rows (its `view` module); this module is the glue to the dialog
//! (`ui/components/raw_text_dialog.slint`, state in `ui/models/raw_text.slint`).
//!
//! # How the pieces fit
//!
//! - **Opening** applies the edits that still wait, clones the design, notes its identity
//!   and the custom materials, gets its masts from the cache or a background solve
//!   (`native_io::resolve_solved_then`, never the UI thread), and writes the text as Export
//!   .asc does. A design that does not solve is reported in the dialog instead of showing
//!   text with made-up depths.
//! - **Following**: when the design moves under the open dialog (Undo, Redo, another file),
//!   a text nobody edited is written again, and an edited text stays and is checked at once,
//!   so the line under it says that the design changed. A comparison of another design's
//!   text is ended with a sentence.
//! - **Checking** runs a moment after the last keystroke (a single-shot timer, restarted by
//!   every edit): edits are checked against the saved base and current design, showing
//!   the line of a problem and the lists of what Apply would change and lose.
//! - **Applying** checks again with the latest text (the debounce may not have fired), and
//!   refuses when the design moved since the text was written. The change goes through the
//!   session as one `Edit::ReplaceSchedule`, so one Undo takes it back. Views refresh as
//!   Undo does. The selected row follows its tier; it is cleared when the text removed the
//!   tier.
//! - **Comparing** (`comparing.rs`) reads the other text off the UI thread where it needs a
//!   file, solves it like the design's own, and diffs it against the text in the box.
//!   Answers that arrive after the dialog closed, the text was written again, the comparison
//!   was left or another one was asked for are dropped (the tokens in [`Dialog`]).
//!
//! No `EditorState` borrow is held across a call into Slint other than the refresh Undo
//! itself makes while holding one.

mod comparing;
#[cfg(test)]
mod tests;

use crate::gui::messages::MessageKind;
use self::comparing::{abandon_compare, compare, leave_compare};
use super::{
    callbacks::{HistoryMove, refresh_after_renumbering_move},
    native_io,
    state::EditorState,
};
use crate::{
    GuideModel, MainWindow, RawTextModel,
    bridge::render_thread::RenderContext,
    gui::{
        show_toast,
        solid_preview::preview_state::{SolidLastSolved, SolidPreviewState},
    },
};
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    DesignWatch, HistoryDesignId,
    raw_text::{
        TextBase, apply_plan_mapped,
        follow::{Follow, Shown, follow_design},
        omitted_line,
        view::{
            APPLIED_TEXT, APPLY_BUSY_TEXT, CHECK_DELAY_MS, NOTHING_TO_APPLY_TEXT,
            OTHER_DESIGN_TEXT, Outcome, PanelView, WRITE_BUSY_TEXT, cannot_take_text,
            design_moved_problem, evaluate_base, panel_view, same_lines,
        },
    },
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

/// What the open dialog knows between callbacks. UI thread only.
#[derive(Default)]
struct Dialog {
    /// Whether the dialog is showing.
    open: bool,
    /// Bumped whenever the text is written again and when the dialog closes: the answer of
    /// a solve that was asked for before that is dropped.
    token: u64,
    /// The same for comparisons.
    compare_token: u64,
    /// The design the text was written from.
    design: Option<HistoryDesignId>,
    /// The custom materials the text was written with.
    custom: Arc<Vec<GemMaterial>>,
    /// The generated text and its source state, available once the solve finishes.
    base: Option<Rc<TextBase>>,
    /// The text as it is in the box.
    edited_text: String,
}

/// What the callbacks share.
struct Deps {
    state: Rc<RefCell<EditorState>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    preview_state: Arc<SolidPreviewState>,
    solid_last_solved: SolidLastSolved,
    dialog: RefCell<Dialog>,
    /// The identity of the open design, readable while the editor state is in use.
    watch: DesignWatch,
}

crate::gui::window_local::window_local! {
    /// The shared state, for the answers that come back from a background thread (an `Rc`
    /// cannot cross to it).
    static LIVE_DEPS: Option<Rc<Deps>>, holds: Option::is_some;
    /// The timer behind [`CHECK_DELAY_MS`].
    static CHECK_TIMER: slint::Timer, holds: |_| false;
}

/// The shared state, once [`setup_raw_text_dialog`] has run.
fn live_deps() -> Option<Rc<Deps>> {
    // `peek`: an answer may arrive after the window was released and must not register the
    // holder again.
    LIVE_DEPS.peek(Clone::clone)
}

/// The texts of a check or an apply, and what they were written from.
struct CheckInput {
    base: Rc<TextBase>,
    edited: String,
    design: HistoryDesignId,
    custom: Arc<Vec<GemMaterial>>,
}

impl Deps {
    /// The texts as they are now; `None` while the dialog is closed or still writing.
    fn check_input(&self) -> Option<CheckInput> {
        let dialog = self.dialog.borrow();
        if !dialog.open {
            return None;
        }
        Some(CheckInput {
            base: Rc::clone(dialog.base.as_ref()?),
            edited: dialog.edited_text.clone(),
            design: dialog.design.clone()?,
            custom: Arc::clone(&dialog.custom),
        })
    }

    /// Runs `read` on the editor state; `None` when it is in use (a callback is in the middle
    /// of changing it).
    fn with_state<R>(&self, read: impl FnOnce(&EditorState) -> R) -> Option<R> {
        self.state.try_borrow().ok().map(|state| read(&state))
    }
}

/// What the text amounts to for the design as it is now.
fn outcome_for(state: &EditorState, input: &CheckInput) -> Outcome {
    if state.current_design_id() != input.design {
        return Outcome::Problem(design_moved_problem());
    }
    evaluate_base(&state.design, &input.base, &input.edited, &input.custom)
}


/// `lines` as a Slint list of strings.
fn lines_model(lines: &[String]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        lines
            .iter()
            .map(|line| SharedString::from(line.as_str()))
            .collect::<Vec<_>>(),
    ))
}

/// Shows the live check.
fn publish_panel(ui: &MainWindow, view: &PanelView) {
    let model = ui.global::<RawTextModel>();
    model.set_status(view.status.as_str().into());
    model.set_status_kind(view.kind);
    model.set_changed_lines(lines_model(&view.changed));
    model.set_lost_lines(lines_model(&view.lost));
    model.set_can_apply(view.can_apply);
}

/// Puts every `RawTextModel` property back to "closed and empty".
fn reset_model(ui: &MainWindow) {
    let model = ui.global::<RawTextModel>();
    model.set_is_open(false);
    model.set_text(SharedString::new());
    model.set_busy(false);
    model.set_load_error(SharedString::new());
    model.set_omitted(SharedString::new());
    model.set_text_differs(false);
    model.set_confirm_discard(false);
    model.set_choosing_source(false);
    model.set_confirm_revert(false);
    model.set_compare_open(false);
    model.set_compare_busy(false);
    model.set_compare_title(SharedString::new());
    model.set_compare_summary(SharedString::new());
    model.set_diff_rows(ModelRc::default());
    publish_panel(ui, &PanelView::empty());
}

// --- opening, writing, reverting, closing ---------------------------------------------------

/// Opens the dialog and starts writing the text.
fn open(ui: &MainWindow, deps: &Rc<Deps>) {
    if deps.dialog.borrow().open || !ui.global::<GuideModel>().invoke_allows_advanced() {
        return;
    }
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(has_design) = deps.with_state(|state| state.has_design) else {
        return;
    };
    if !has_design {
        show_toast(ui, "Open or create a design first.", MessageKind::Info);
        return;
    }
    reset_model(ui);
    deps.dialog.borrow_mut().open = true;
    ui.global::<RawTextModel>().set_is_open(true);
    write_text(ui, deps);
}

/// Writes the text from the design as it is now (opening, and Revert).
fn write_text(ui: &MainWindow, deps: &Rc<Deps>) {
    CHECK_TIMER.with(slint::Timer::stop);
    let model = ui.global::<RawTextModel>();
    let Some((design, identity)) = deps
        .with_state(|state| (Arc::new(state.design.clone()), state.current_design_id()))
    else {
        model.set_load_error(WRITE_BUSY_TEXT.into());
        return;
    };
    let custom = RenderContext::custom_catalog(&deps.render_ctx);
    let token = {
        let mut dialog = deps.dialog.borrow_mut();
        dialog.token = dialog.token.wrapping_add(1);
        dialog.compare_token = dialog.compare_token.wrapping_add(1);
        dialog.base = None;
        dialog.design = Some(identity);
        dialog.custom = custom;
        dialog.edited_text.clear();
        dialog.token
    };
    model.set_busy(true);
    model.set_load_error(SharedString::new());
    model.set_confirm_discard(false);
    model.set_choosing_source(false);
    model.set_confirm_revert(false);
    model.set_compare_open(false);
    model.set_compare_busy(false);
    model.set_text_differs(false);
    publish_panel(ui, &PanelView::empty());
    let deps = Rc::clone(deps);
    native_io::resolve_solved_then(ui, design, move |ui, design, result| {
        finish_write(ui, &deps, token, &design, result);
    });
}

/// [`write_text`]'s continuation: the masts are in (or the design does not solve).
fn finish_write(
    ui: &MainWindow,
    deps: &Deps,
    token: u64,
    design: &Design,
    result: Result<Vec<SolvedTier>, String>,
) {
    let mut custom = {
        let dialog = deps.dialog.borrow();
        if !dialog.open || dialog.token != token {
            return;
        }
        Arc::clone(&dialog.custom)
    };
    let model = ui.global::<RawTextModel>();
    model.set_busy(false);
    let mut output_design = design.clone();
    let embedded = deps
        .with_state(|state| state.file_extras.embedded_material_for(design).cloned())
        .flatten();
    let base = result.and_then(|solved| {
        pleochroma_editor::embedded_material::normalize_export_material(
            &mut output_design,
            &mut custom,
            embedded.as_ref(),
        )?;
        TextBase::generate_with_material(design, &solved, &custom, &output_design.material)
    });
    match base {
        Ok(base) => {
            let base = Rc::new(base);
            {
                let mut dialog = deps.dialog.borrow_mut();
                base.text().clone_into(&mut dialog.edited_text);
                dialog.base = Some(Rc::clone(&base));
            }
            model.set_omitted(omitted_line(design).into());
            publish_panel(ui, &panel_view(&Outcome::Unchanged));
            model.set_text(base.text().into());
        }
        Err(reason) => {
            model.set_text(SharedString::new());
            model.set_load_error(reason.into());
        }
    }
}

/// Closes the dialog; edits that were not applied are dropped.
fn close(ui: &MainWindow, deps: &Deps) {
    CHECK_TIMER.with(slint::Timer::stop);
    {
        let mut dialog = deps.dialog.borrow_mut();
        dialog.token = dialog.token.wrapping_add(1);
        dialog.compare_token = dialog.compare_token.wrapping_add(1);
        *dialog = Dialog {
            token: dialog.token,
            compare_token: dialog.compare_token,
            ..Dialog::default()
        };
    }
    reset_model(ui);
}

// --- following the design ----------------------------------------------------------------

/// The open design is now `now`: rewrites a text nobody edited, and checks an edited one at
/// once.
pub(in crate::gui::editor) fn design_moved(ui: &MainWindow, now: &HistoryDesignId) {
    let Some(deps) = live_deps() else {
        return;
    };
    let comparing = ui.global::<RawTextModel>().get_compare_open();
    let follow = {
        let dialog = deps.dialog.borrow();
        let edited = dialog
            .base
            .as_ref()
            .is_some_and(|base| !same_lines(base.text(), &dialog.edited_text));
        let shown = Shown {
            open: dialog.open,
            written: dialog.design.as_ref(),
            edited,
            comparing,
        };
        follow_design(&shown, now)
    };
    match follow {
        Follow::Nothing => {}
        Follow::Rewrite => write_text(ui, &deps),
        Follow::Check { end_compare } => {
            if end_compare {
                abandon_compare(ui, &deps, OTHER_DESIGN_TEXT);
            }
            check_now(ui, &deps);
        }
    }
}

// --- checking ----------------------------------------------------------------------------

/// The text in the box was edited: remembers it and checks it after a short pause.
fn text_edited(ui: &MainWindow, deps: &Rc<Deps>, text: &str) {
    let differs = {
        let mut dialog = deps.dialog.borrow_mut();
        if !dialog.open {
            return;
        }
        let Some(base) = &dialog.base else {
            return;
        };
        let differs = !same_lines(base.text(), text);
        dialog.edited_text.clear();
        dialog.edited_text.push_str(text);
        differs
    };
    let model = ui.global::<RawTextModel>();
    model.set_text_differs(differs);
    // The last check described the text before this keystroke.
    model.set_can_apply(false);
    schedule_check(ui, deps);
}

/// (Re)starts the pause before the text is checked.
fn schedule_check(ui: &MainWindow, deps: &Rc<Deps>) {
    let weak = ui.as_weak();
    let deps = Rc::clone(deps);
    CHECK_TIMER.with(|timer| {
        let delay = Duration::from_millis(CHECK_DELAY_MS);
        timer.start(slint::TimerMode::SingleShot, delay, move || {
            if let Some(ui) = weak.upgrade() {
                check_now(&ui, &deps);
            }
        });
    });
}

/// Checks the text in the box and shows the answer.
fn check_now(ui: &MainWindow, deps: &Rc<Deps>) {
    let Some(input) = deps.check_input() else {
        return;
    };
    let Some(outcome) = deps.with_state(|state| outcome_for(state, &input)) else {
        // The editor was in use: try again in a moment.
        schedule_check(ui, deps);
        return;
    };
    publish_panel(ui, &panel_view(&outcome));
}

// --- applying ----------------------------------------------------------------------------

/// What an Apply click came to.
enum Applied {
    /// The design now holds the text; the move says where each tier row went.
    Done(HistoryMove),
    /// The text changes nothing.
    Nothing,
    /// The text has a problem.
    Problem(Outcome),
    /// The session refused the change, with its reason.
    Refused(String),
}

/// Puts the text into the design; the views are the caller's.
fn apply_text(state: &mut EditorState, input: &CheckInput) -> Applied {
    match outcome_for(state, input) {
        Outcome::Plan(plan) if !plan.is_noop() => {
            match apply_plan_mapped(&mut state.session, *plan) {
                Ok(Some((change, map))) => Applied::Done(HistoryMove::new(change, map)),
                Ok(None) => Applied::Nothing,
                Err(error) => Applied::Refused(error.to_string()),
            }
        }
        Outcome::Plan(_) | Outcome::Unchanged => Applied::Nothing,
        problem @ Outcome::Problem(_) => Applied::Problem(problem),
    }
}

/// Turns the text in the box into the design, as one undoable change.
fn apply(ui: &MainWindow, deps: &Deps) {
    let Some(input) = deps.check_input() else {
        return;
    };
    CHECK_TIMER.with(slint::Timer::stop);
    let applied = {
        let Ok(mut state) = deps.state.try_borrow_mut() else {
            show_toast(ui, APPLY_BUSY_TEXT, MessageKind::Info);
            return;
        };
        let applied = apply_text(&mut state, &input);
        if let Applied::Done(moved) = &applied {
            refresh_after_renumbering_move(
                ui,
                &deps.render_ctx,
                &deps.preview_state,
                &deps.solid_last_solved,
                &state,
                moved,
            );
        }
        applied
    };
    match applied {
        Applied::Done(_) => {
            close(ui, deps);
            // The Files tab shows nothing of the design, so the change would be invisible
            // there: the Design place is shown. Every other page shows the design and stays.
            if ui.get_active_tab() == crate::gui::commands::TAB_FILES {
                crate::gui::commands::show_edit_view(ui);
            }
            show_toast(ui, APPLIED_TEXT, MessageKind::Success);
        }
        Applied::Nothing => {
            publish_panel(ui, &panel_view(&Outcome::Unchanged));
            show_toast(ui, NOTHING_TO_APPLY_TEXT, MessageKind::Info);
        }
        Applied::Problem(outcome) => publish_panel(ui, &panel_view(&outcome)),
        Applied::Refused(reason) => {
            publish_panel(ui, &PanelView::problem(cannot_take_text(&reason)));
        }
    }
}

// --- wiring ------------------------------------------------------------------------------

/// Wires the Edit as Text dialog. Called once from `setup_editor_callbacks`.
pub(in crate::gui::editor) fn setup_raw_text_dialog(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let deps = Rc::new(Deps {
        state: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
        solid_last_solved: Arc::clone(solid_last_solved),
        dialog: RefCell::new(Dialog::default()),
        watch: state.borrow().design_watch(),
    });
    LIVE_DEPS.set(Some(Rc::clone(&deps)));
    let model = ui.global::<RawTextModel>();

    let (weak, shared) = (ui.as_weak(), Rc::clone(&deps));
    model.on_open(move || {
        if let Some(ui) = weak.upgrade() {
            open(&ui, &shared);
        }
    });

    let (weak, shared) = (ui.as_weak(), Rc::clone(&deps));
    model.on_close(move || {
        if let Some(ui) = weak.upgrade() {
            close(&ui, &shared);
        }
    });

    let (weak, shared) = (ui.as_weak(), Rc::clone(&deps));
    model.on_text_edited(move |text| {
        if let Some(ui) = weak.upgrade() {
            text_edited(&ui, &shared, text.as_str());
        }
    });

    let (weak, shared) = (ui.as_weak(), Rc::clone(&deps));
    model.on_apply(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        if !crate::gui::editor::drain_pending_edits(&ui) {
            return;
        }
        apply(&ui, &shared);
    });

    let (weak, shared) = (ui.as_weak(), Rc::clone(&deps));
    model.on_revert(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        if !crate::gui::editor::drain_pending_edits(&ui) {
            return;
        }
        write_text(&ui, &shared);
    });

    let (weak, shared) = (ui.as_weak(), Rc::clone(&deps));
    model.on_leave_compare(move || {
        if let Some(ui) = weak.upgrade() {
            leave_compare(&ui, &shared);
        }
    });

    let (weak, shared) = (ui.as_weak(), deps);
    model.on_compare(move |source| {
        if let Some(ui) = weak.upgrade() {
            compare(&ui, &shared, source);
        }
    });
}
