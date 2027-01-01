//! "Edit as Text" (Edit > Edit as Text..., and the command palette): the open design's
//! cutting instructions as `.asc` text in a box you can edit, a live check of the text, an
//! Apply that turns the text into the design as one undoable change, Revert, and a line
//! comparison with the saved file or the Baseline.
//!
//! The text, the merge back into the design and the line diff are in
//! `pleochroma_editor::raw_text` (shared and tested there); this module is the glue to the
//! dialog (`ui/editor/raw_text_dialog.slint`, state in `ui/models/raw_text_model.slint`).
//!
//! # How the pieces fit
//!
//! - **Opening** clones the design, notes which design it was cloned from and the custom materials (the material the design file carries is among them
//!   under the name the design selects), gets its masts from the cached solve or a solve
//!   (`app::solve::with_solved`), and writes the text as Save .asc does. A design that
//!   does not solve, or whose carried material this build cannot use, is reported in the
//!   dialog instead of showing text with made-up figures.
//! - **Following**: a text nobody edited is written again when the design changes; an edited
//!   one stays, and the check says that the design changed.
//! - **Checking** runs a moment after the last keystroke (a single-shot timer, restarted by
//!   every edit): edits are checked against the saved base and current design, showing
//!   the line of a problem and the lists of what Apply would change and lose.
//! - **Applying** checks again with the latest text (the debounce may not have fired), and
//!   refuses when the design moved since the text was written. The change goes through the
//!   session as one `Edit::ReplaceSchedule` (whose history label is "Edit instructions as
//!   text"), so one Undo takes it back. Views refresh as Undo does. The selected row
//!   follows its tier; it is cleared when the text removed the tier.
//! - **Comparing** reads the other text where it needs it: the saved `.psdd` design is
//!   solved on the figures Worker and written as text, the original `.asc` text is
//!   normalized; the Baseline's design uses its stored masts or is solved the same way.
//!   The two texts are diffed against the text in the box. Answers that arrive after the
//!   dialog closed, the text was written again or another comparison was asked for are
//!   dropped (the tokens in [`Dialog`]).

use crate::{
    AppWindow, GuideModel, RawTextDiffRow, RawTextModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
        state::WebApp,
    },
    editor::{
        baseline,
        edit::{Dirty, finish_edit},
        guide::raise,
    },
};
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    HistoryDesignId,
    guide::solving_events::RAW_TEXT_DIFF_SHOWN,
    raw_text::{
        TextBase, apply_plan_mapped, diff_lines,
        follow::{CompareAnswer, Follow, Shown, compare_answer, follow_design},
        generate_text, omitted_line,
        view::{
            APPLIED_TEXT, APPLY_BUSY_TEXT, CHECK_DELAY_MS, CompareSource, NO_BASELINE_TEXT,
            NOT_SAVED_TEXT, NOTHING_TO_APPLY_TEXT, ORIGINAL_ASC_LABEL, OTHER_DESIGN_TEXT, Outcome,
            PanelView, RowView,
            SavedInput, SavedKind, baseline_label, cannot_take_text, compare_failure_view,
            compare_title, compare_view, design_moved_problem, evaluate_base, panel_view,
            same_lines, saved_compare_input, saved_file_label, with_embedded_material,
            WRITE_BUSY_TEXT,
        },
    },
};
use pleochroma_web_core::{
    jobs::JobKey,
    solve::{SolveRequest, SolveResponse},
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{cell::RefCell, rc::Rc, time::Duration};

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
    /// The design the text was written from; `None` before the first text.
    design: Option<HistoryDesignId>,
    /// The custom materials the text was written with.
    custom: Vec<GemMaterial>,
    /// The generated text and its source state, available once the solve finishes.
    base: Option<Rc<TextBase>>,
    /// The text as it is in the box.
    edited_text: String,
}

thread_local! {
    /// The open dialog's state.
    static DIALOG: RefCell<Dialog> = RefCell::new(Dialog::default());

    /// The timer behind [`CHECK_DELAY_MS`]. UI-thread-only.
    static CHECK_TIMER: slint::Timer = slint::Timer::default();
}

/// The texts of a check or an apply, and what they were written from.
struct CheckInput {
    base: Rc<TextBase>,
    edited: String,
    design: HistoryDesignId,
    custom: Vec<GemMaterial>,
}

/// The texts in the box as they are now; `None` while the dialog is closed or still writing.
fn check_input() -> Option<CheckInput> {
    DIALOG.with(|cell| {
        let dialog = cell.borrow();
        if !dialog.open {
            return None;
        }
        Some(CheckInput {
            base: Rc::clone(dialog.base.as_ref()?),
            edited: dialog.edited_text.clone(),
            design: dialog.design.clone()?,
            custom: dialog.custom.clone(),
        })
    })
}

/// What the text amounts to for the design as it is now; `None` without a design.
fn outcome_for(app: &WebApp, input: &CheckInput) -> Option<Outcome> {
    let state = app.design.as_ref()?;
    if state.session.current_design_id() != input.design {
        return Some(Outcome::Problem(design_moved_problem()));
    }
    Some(evaluate_base(
        &state.session.design,
        &input.base,
        &input.edited,
        &input.custom,
    ))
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

/// `rows` as the comparison list.
fn rows_model(rows: &[RowView]) -> ModelRc<RawTextDiffRow> {
    ModelRc::new(VecModel::from(
        rows.iter()
            .map(|row| RawTextDiffRow {
                kind: row.kind,
                old_line: row.old_line.as_str().into(),
                new_line: row.new_line.as_str().into(),
                text: row.text.as_str().into(),
            })
            .collect::<Vec<_>>(),
    ))
}

/// Shows the live check.
fn publish_panel(ui: &AppWindow, view: &PanelView) {
    let model = ui.global::<RawTextModel>();
    model.set_status(view.status.as_str().into());
    model.set_status_kind(view.kind);
    model.set_changed_lines(lines_model(&view.changed));
    model.set_lost_lines(lines_model(&view.lost));
    model.set_can_apply(view.can_apply);
}

/// Puts every `RawTextModel` property back to "closed and empty".
fn reset_model(ui: &AppWindow) {
    let model = ui.global::<RawTextModel>();
    model.set_is_open(false);
    model.set_text(SharedString::new());
    model.set_busy(false);
    model.set_load_error(SharedString::new());
    model.set_omitted(SharedString::new());
    model.set_text_differs(false);
    model.set_confirm_discard(false);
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
fn open(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let already = DIALOG.with(|cell| cell.borrow().open);
    if already || !ui.global::<GuideModel>().invoke_allows_advanced() {
        return;
    }
    let has_design = match ctx.state.try_borrow() {
        Ok(app) => app.design.is_some(),
        Err(_) => return,
    };
    if !has_design {
        show_message(ctx, MessageKind::Info, "Open or create a design first.");
        return;
    }
    reset_model(&ui);
    DIALOG.with(|cell| cell.borrow_mut().open = true);
    ui.global::<RawTextModel>().set_is_open(true);
    write_text(ctx);
}

/// Writes the text from the design as it is now (opening, and Revert).
fn write_text(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    CHECK_TIMER.with(slint::Timer::stop);
    let model = ui.global::<RawTextModel>();
    let snapshot = ctx.state.try_borrow().ok().map(|app| {
        app.design.as_ref().map(|state| {
            app.printed_material(state).map(|_| {
                (
                    state.session.design.clone(),
                    state.session.current_design_id(),
                    app.custom_materials.clone(),
                )
            })
        })
    });
    let (design, written, custom) = match snapshot {
        None => {
            model.set_load_error(
                WRITE_BUSY_TEXT.into(),
            );
            return;
        }
        Some(None) => {
            model.set_load_error(
                "Open or create a design first. Close this window and open it again.".into(),
            );
            return;
        }
        Some(Some(Err(message))) => {
            model.set_load_error(message.into());
            return;
        }
        Some(Some(Ok(values))) => values,
    };
    let token = DIALOG.with(|cell| {
        let mut dialog = cell.borrow_mut();
        dialog.token = dialog.token.wrapping_add(1);
        dialog.compare_token = dialog.compare_token.wrapping_add(1);
        dialog.base = None;
        dialog.design = Some(written);
        dialog.custom = custom;
        dialog.edited_text.clear();
        dialog.token
    });
    model.set_busy(true);
    model.set_load_error(SharedString::new());
    model.set_confirm_discard(false);
    model.set_compare_open(false);
    model.set_compare_busy(false);
    model.set_confirm_revert(false);
    model.set_text_differs(false);
    publish_panel(&ui, &PanelView::empty());
    crate::app::solve::with_solved(ctx, move |ctx, result| {
        finish_write(ctx, token, &design, result);
    });
}

/// [`write_text`]'s continuation: the masts are in (or the design does not solve).
fn finish_write(ctx: &Ctx, token: u64, design: &Design, result: Result<Vec<SolvedTier>, String>) {
    let custom = DIALOG.with(|cell| {
        let dialog = cell.borrow();
        if !dialog.open || dialog.token != token {
            return None;
        }
        Some(dialog.custom.clone())
    });
    let Some(custom) = custom else {
        return;
    };
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RawTextModel>();
    model.set_busy(false);
    let base = result.and_then(|solved| TextBase::generate(design, &solved, &custom));
    match base {
        Ok(base) => {
            let base = Rc::new(base);
            DIALOG.with(|cell| {
                let mut dialog = cell.borrow_mut();
                base.text().clone_into(&mut dialog.edited_text);
                dialog.base = Some(Rc::clone(&base));
            });
            model.set_omitted(omitted_line(design).into());
            publish_panel(&ui, &panel_view(&Outcome::Unchanged));
            model.set_text(base.text().into());
        }
        Err(reason) => {
            model.set_text(SharedString::new());
            model.set_load_error(reason.into());
        }
    }
}

// --- following the design ----------------------------------------------------------------

/// The id of the open design; `None` without a design or while the state is borrowed.
fn design_now(ctx: &Ctx) -> Option<HistoryDesignId> {
    ctx.state.try_borrow().ok().and_then(|app| {
        app.design
            .as_ref()
            .map(|state| state.session.current_design_id())
    })
}

/// The open design may be another one or have another state: rewrites a text nobody edited, checks an edited one at once.
pub fn design_moved(ctx: &Ctx) {
    let Some(now) = design_now(ctx) else {
        return;
    };
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let comparing = ui.global::<RawTextModel>().get_compare_open();
    let follow = DIALOG.with(|cell| {
        let dialog = cell.borrow();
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
        follow_design(&shown, &now)
    });
    match follow {
        Follow::Nothing => {}
        Follow::Rewrite => write_text(ctx),
        Follow::Check { end_compare } => {
            if end_compare {
                abandon_compare(ctx, OTHER_DESIGN_TEXT);
            }
            check_now(ctx);
        }
    }
}

/// Closes the dialog; edits that were not applied are dropped.
fn close(ctx: &Ctx) {
    CHECK_TIMER.with(slint::Timer::stop);
    DIALOG.with(|cell| {
        let mut dialog = cell.borrow_mut();
        let token = dialog.token.wrapping_add(1);
        let compare_token = dialog.compare_token.wrapping_add(1);
        *dialog = Dialog {
            token,
            compare_token,
            ..Dialog::default()
        };
    });
    if let Some(ui) = ctx.ui.upgrade() {
        reset_model(&ui);
    }
}

// --- checking ----------------------------------------------------------------------------

/// The text in the box was edited: remembers it and checks it after a short pause.
fn text_edited(ctx: &Ctx, text: &str) {
    let differs = DIALOG.with(|cell| {
        let mut dialog = cell.borrow_mut();
        if !dialog.open {
            return None;
        }
        let differs = !same_lines(dialog.base.as_ref()?.text(), text);
        dialog.edited_text.clear();
        dialog.edited_text.push_str(text);
        Some(differs)
    });
    let Some(differs) = differs else {
        return;
    };
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RawTextModel>();
    model.set_text_differs(differs);
    // The last check described the text before this keystroke.
    model.set_can_apply(false);
    schedule_check(ctx);
}

/// (Re)starts the pause before the text is checked.
fn schedule_check(ctx: &Ctx) {
    let c = ctx.clone();
    CHECK_TIMER.with(|timer| {
        timer.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(CHECK_DELAY_MS),
            move || check_now(&c),
        );
    });
}

/// Checks the text in the box and shows the answer.
fn check_now(ctx: &Ctx) {
    let Some(input) = check_input() else {
        return;
    };
    let outcome = if let Ok(app) = ctx.state.try_borrow() {
        outcome_for(&app, &input)
    } else {
        // The editor was in use: try again in a moment.
        schedule_check(ctx);
        return;
    };
    if let (Some(ui), Some(outcome)) = (ctx.ui.upgrade(), outcome) {
        publish_panel(&ui, &panel_view(&outcome));
    }
}

// --- applying ----------------------------------------------------------------------------

/// What an Apply click came to.
enum Applied {
    /// The design now holds the text.
    Done,
    /// The text changes nothing.
    Nothing,
    /// The text has a problem.
    Problem(Outcome),
    /// The session refused the change, with its reason.
    Refused(String),
}

/// Turns the text in the box into the design, as one undoable change.
fn apply(ctx: &Ctx) {
    let Some(input) = check_input() else {
        return;
    };
    CHECK_TIMER.with(slint::Timer::stop);
    let applied = {
        let Ok(mut app) = ctx.state.try_borrow_mut() else {
            show_message(ctx, MessageKind::Info, APPLY_BUSY_TEXT);
            return;
        };
        match outcome_for(&app, &input) {
            Some(Outcome::Plan(plan)) if !plan.is_noop() => {
                let selected = app.selected_tier;
                let Some(state) = app.design.as_mut() else {
                    return;
                };
                let flat_before = state.session.design.tiers.len();
                match apply_plan_mapped(&mut state.session, *plan) {
                    Ok(Some((_, map))) => {
                        let design = &state.session.design;
                        let followed = selected.and_then(|row| {
                            map.map_table_row(
                                row,
                                flat_before,
                                design.tiers.len(),
                                design.concave_tiers.len(),
                            )
                        });
                        // The Ctrl+click group stays: the session has renumbered it.
                        app.selected_tier = followed;
                        Applied::Done
                    }
                    Ok(None) => Applied::Nothing,
                    Err(error) => Applied::Refused(error.to_string()),
                }
            }
            Some(Outcome::Plan(_) | Outcome::Unchanged) => Applied::Nothing,
            Some(problem @ Outcome::Problem(_)) => Applied::Problem(problem),
            None => return,
        }
    };
    match applied {
        Applied::Done => {
            close(ctx);
            finish_edit(ctx, Dirty::All);
            show_message(ctx, MessageKind::Success, APPLIED_TEXT);
        }
        Applied::Nothing => {
            if let Some(ui) = ctx.ui.upgrade() {
                publish_panel(&ui, &panel_view(&Outcome::Unchanged));
            }
            show_message(ctx, MessageKind::Info, NOTHING_TO_APPLY_TEXT);
        }
        Applied::Problem(outcome) => {
            if let Some(ui) = ctx.ui.upgrade() {
                publish_panel(&ui, &panel_view(&outcome));
            }
        }
        Applied::Refused(reason) => {
            if let Some(ui) = ctx.ui.upgrade() {
                publish_panel(&ui, &PanelView::problem(cannot_take_text(&reason)));
            }
        }
    }
}

// --- comparing ---------------------------------------------------------------------------

/// What becomes of the comparison asked for as `token`. `shown`: its view is on screen ("Back
/// to the Text" and Escape leave it without asking this module).
///
/// While the state is held, the design is not read: a moment is no other design, and the text
/// in the box can be compared all the same.
fn answer_for(ctx: &Ctx, token: u64, shown: bool) -> CompareAnswer {
    let (open, current, written) = DIALOG.with(|cell| {
        let dialog = cell.borrow();
        (dialog.open, dialog.compare_token, dialog.design.clone())
    });
    let wanted = shown && open && current == token;
    match design_now(ctx) {
        None if wanted => CompareAnswer::Show,
        None => CompareAnswer::Drop,
        Some(now) => compare_answer(wanted, written.as_ref(), &now),
    }
}

/// Whether the comparison's view is on screen.
fn compare_shown(ctx: &Ctx) -> bool {
    ctx.ui
        .upgrade()
        .is_some_and(|ui| ui.global::<RawTextModel>().get_compare_open())
}

/// A dropped answer: a view that was left is not reading anything anymore.
fn end_left_compare(ctx: &Ctx, shown: bool) {
    if !shown && let Some(ui) = ctx.ui.upgrade() {
        ui.global::<RawTextModel>().set_compare_busy(false);
    }
}

/// Swaps the box for a comparison of the text in it with the saved file (`source` 0) or the
/// Baseline.
fn compare(ctx: &Ctx, source: i32) {
    let token = DIALOG.with(|cell| {
        let mut dialog = cell.borrow_mut();
        if !dialog.open || dialog.base.is_none() {
            return None;
        }
        dialog.compare_token = dialog.compare_token.wrapping_add(1);
        Some(dialog.compare_token)
    });
    let Some(token) = token else {
        return;
    };
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    // The view counts as shown from here on.
    if answer_for(ctx, token, true) == CompareAnswer::OtherDesign {
        abandon_compare(ctx, OTHER_DESIGN_TEXT);
        return;
    }
    let model = ui.global::<RawTextModel>();
    model.set_compare_open(true);
    model.set_compare_busy(true);
    model.set_compare_title(SharedString::new());
    model.set_compare_summary(SharedString::new());
    model.set_diff_rows(ModelRc::default());
    match CompareSource::from_index(source) {
        CompareSource::SavedFile => compare_with_saved_file(ctx, token),
        CompareSource::Baseline => compare_with_baseline(ctx, token),
    }
}

/// Gives up on a comparison before it started, with a message saying why.
fn abandon_compare(ctx: &Ctx, message: &str) {
    // A late answer of the abandoned comparison is dropped.
    DIALOG.with(|cell| {
        let mut dialog = cell.borrow_mut();
        dialog.compare_token = dialog.compare_token.wrapping_add(1);
    });
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<RawTextModel>();
        model.set_compare_open(false);
        model.set_compare_busy(false);
    }
    show_message(ctx, MessageKind::Info, message);
}

/// The saved file the design was opened from or last saved to, or for a bare `.asc` its
/// original text.
fn compare_with_saved_file(ctx: &Ctx, token: u64) {
    let saved = ctx
        .state
        .borrow()
        .design
        .as_ref()
        .and_then(|state| state.saved_file.clone());
    let Some(saved) = saved else {
        abandon_compare(ctx, NOT_SAVED_TEXT);
        return;
    };
    let label = match saved.kind {
        SavedKind::Design => saved_file_label(&saved.name),
        SavedKind::Asc => ORIGINAL_ASC_LABEL.to_string(),
    };
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<RawTextModel>()
            .set_compare_title(compare_title(&label).into());
    }
    match saved_compare_input(saved.kind, &saved.text) {
        Ok(SavedInput::Text(other)) => finish_compare(ctx, token, &label, Ok(other)),
        Ok(SavedInput::Design { design, embedded }) => {
            compare_with_design(ctx, token, &label, Rc::from(design), None, embedded);
        }
        Err(reason) => finish_compare(ctx, token, &label, Err(reason)),
    }
}

/// The Baseline kept by the browser's Baseline store.
fn compare_with_baseline(ctx: &Ctx, token: u64) {
    let Some((_, snapshot)) = baseline::current() else {
        abandon_compare(ctx, NO_BASELINE_TEXT);
        return;
    };
    let label = baseline_label(&snapshot.label);
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<RawTextModel>()
            .set_compare_title(compare_title(&label).into());
    }
    compare_with_design(
        ctx,
        token,
        &label,
        Rc::new(snapshot.design),
        snapshot.solved,
        None,
    );
}

/// Compares the text in the box with `design`'s text, written from `solved`'s masts when it
/// has them or after a solve of `design` on the figures Worker. `embedded` is the material
/// the compared file carries, which writes its text instead of the page's of that name.
fn compare_with_design(
    ctx: &Ctx,
    token: u64,
    label: &str,
    design: Rc<Design>,
    solved: Option<Vec<SolvedTier>>,
    embedded: Option<Box<GemMaterial>>,
) {
    let shown = compare_shown(ctx);
    match answer_for(ctx, token, shown) {
        CompareAnswer::Show => {}
        CompareAnswer::Drop => {
            end_left_compare(ctx, shown);
            return;
        }
        CompareAnswer::OtherDesign => {
            abandon_compare(ctx, OTHER_DESIGN_TEXT);
            return;
        }
    }
    let mut custom = DIALOG.with(|cell| cell.borrow().custom.clone());
    if let Some(embedded) = embedded {
        with_embedded_material(&mut custom, *embedded);
    }
    if let Some(solved) = solved {
        let text = generate_text(&design, &solved, &custom);
        finish_compare(ctx, token, label, text);
    } else {
        let label = label.to_owned();
        let worker_design = Rc::clone(&design);
        crate::figures::submit(
            ctx,
            JobKey::RawTextCompare,
            &worker_design,
            SolveRequest::Solve,
            Box::new(move |ctx: &Ctx, response: SolveResponse| {
                let text = crate::figures::solved_tiers(response)
                    .and_then(|solved| generate_text(&design, &solved, &custom));
                finish_compare(ctx, token, &label, text);
            }),
        );
    }
}

/// Shows the comparison of `other` (the text of what the box is compared with, or why there
/// is none) with the text in the box.
fn finish_compare(ctx: &Ctx, token: u64, label: &str, other: Result<String, String>) {
    let shown = compare_shown(ctx);
    match answer_for(ctx, token, shown) {
        CompareAnswer::Show => {}
        CompareAnswer::Drop => {
            end_left_compare(ctx, shown);
            return;
        }
        CompareAnswer::OtherDesign => {
            abandon_compare(ctx, OTHER_DESIGN_TEXT);
            return;
        }
    }
    let compared = other.is_ok();
    let view = match other {
        Ok(other) => {
            let edited = DIALOG.with(|cell| cell.borrow().edited_text.clone());
            compare_view(label, &diff_lines(&other, &edited))
        }
        Err(reason) => compare_failure_view(label, &reason),
    };
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RawTextModel>();
    model.set_compare_busy(false);
    model.set_compare_title(view.title.into());
    model.set_compare_summary(view.summary.into());
    model.set_diff_rows(rows_model(&view.rows));
    if compared {
        raise(ctx, RAW_TEXT_DIFF_SHOWN);
    }
}

// --- wiring ------------------------------------------------------------------------------

/// Wires the Edit as Text dialog. Called once from [`super::wire`].
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<RawTextModel>();

    let c = ctx.clone();
    model.on_open(move || {
        if crate::editor::settle_typed(&c) {
            open(&c);
        }
    });

    let c = ctx.clone();
    model.on_close(move || close(&c));

    let c = ctx.clone();
    model.on_text_edited(move |text| text_edited(&c, text.as_str()));

    let c = ctx.clone();
    model.on_apply(move || apply(&c));

    let c = ctx.clone();
    model.on_revert(move || write_text(&c));

    let c = ctx.clone();
    model.on_compare(move |source| compare(&c, source));
}
