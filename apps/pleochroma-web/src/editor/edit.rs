//! The tier table's editing actions -- delete, duplicate, move, detach, adopt, pin, the
//! multi-select batch actions, the step generator, mirror to the other block, Solve and
//! the auto-solve toggle -- and [`finish_edit`], the one path every edit ends in.
//!
//! Every action goes through a `pleochroma_editor::EditorSession` method, inside a short
//! `borrow_mut()`; the borrow is over before anything is pushed. Quick-add lives in
//! [`super::edit_add`].

use super::{table, unsaved::confirm_action};
use crate::{
    TierTableModel,
    app::{
        Ctx,
        persist::schedule_save,
        push::{MessageKind, push_design, show_message},
        solve::{auto_solve, forget_failures, when_solved, with_solved},
        state::{StepKind, WebApp},
    },
    views,
};
use pleochroma_cut_core::design::TierRef;
use pleochroma_editor::{
    adoption::AdoptionBaseline,
    guide::solving_events::SOLVE_REQUESTED,
    manipulate::text::pin_toast,
    session::{LadderForm, RemoveTierError, selection_after_remove},
};
use pleochroma_web_core::guide_events::auto_solve_event;
use std::collections::BTreeSet;

/// Which tiers an edit made untrustworthy, for the rows' solved masts.
///
/// See `pleochroma_editor::view_model::rows::tier_items_stale_with_last_solved`. The value is
/// the tiers the edit touched, or every tier when its blast radius is not tracked (undo, redo,
/// move, remove).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dirty {
    /// Every tier.
    All,
    /// Just these.
    Tiers(BTreeSet<usize>),
}

impl Dirty {
    /// Just tier `index`.
    #[must_use]
    pub fn one(index: usize) -> Self {
        Self::Tiers(BTreeSet::from([index]))
    }
}

/// What every edit ends with: remembers which tiers went stale, refreshes the design
/// summary (name, dirty marker, undo/redo), schedules the auto-solve and the
/// `sessionStorage` save, redraws the Solid/Diagram views, brings the tier table up to
/// date, refreshes the Tune view ([`super::tune::design_changed`]) and the Paths view
/// ([`super::paths::design_changed`]), and lets Edit as Text follow
/// ([`super::raw_text::design_moved`]). A Design Paths preview on the stone ends with the
/// edit (`views::end_candidate`). Call with no `RefCell` borrow held.
///
/// This is the one place the finish-only edits (material, render effects, frosting, surface,
/// note, RI range; `Edit::keeps_masts`) are told apart from the rest: such an edit moves no
/// mast, so a solved design is re-stamped solved here, before anything reads the solve, and
/// the auto-solve then finds nothing to do. Every other edit leaves "Not solved since the last
/// edit" as it was.
pub fn finish_edit(ctx: &Ctx, dirty: Dirty) {
    with_app(ctx, |app| app.keep_solve_after_step(StepKind::Applied));
    finish_edit_after_solve(ctx, dirty);
}

/// [`finish_edit`] without the finish-only check of a single new edit, for a step that has
/// already decided what happens to the solve itself (a History-tab jump, which may have
/// crossed many steps: its newest undo entry says nothing about them). Edit as Text follows the
/// design here ([`super::raw_text::design_moved`]).
pub fn finish_edit_after_solve(ctx: &Ctx, dirty: Dirty) {
    table::mark_stale(dirty);
    super::baseline::figures::solve_kept(ctx);
    if let Some(ui) = ctx.ui.upgrade() {
        push_design(&ui, &ctx.state.borrow());
    }
    auto_solve(ctx);
    schedule_save(ctx);
    views::request_refresh(ctx);
    views::end_candidate(ctx);
    table::sync(ctx);
    super::tune::design_changed(ctx);
    super::paths::design_changed(ctx);
    super::raw_text::design_moved(ctx);
    super::sweep::design_changed(ctx);
    super::guide::check_progress(ctx);
}

/// Runs `f` on the app inside a short `borrow_mut()`.
pub fn with_app<R>(ctx: &Ctx, f: impl FnOnce(&mut WebApp) -> R) -> R {
    f(&mut ctx.state.borrow_mut())
}

/// Selects `index` as the plain selection (the multi-selection empties), without asking
/// the views to redraw -- [`finish_edit`] does that.
pub fn set_selection(app: &mut WebApp, index: Option<usize>) {
    app.selected_tier = index;
    if let Some(design) = app.design.as_mut() {
        design.session.multi_selected.clear();
    }
}

/// Selects concave tier `index` (or nothing) as the one selection: the flat selection and
/// the multi-selection empty. The concave selection lives in the session
/// (`EditorSession::selected_concave`), so every edit renumbers it. Like [`set_selection`],
/// it does not redraw -- [`finish_edit`] does that.
pub fn select_concave(app: &mut WebApp, index: Option<usize>) {
    app.selected_tier = None;
    if let Some(design) = app.design.as_mut() {
        design.session.multi_selected.clear();
        design.session.selected_concave = index;
    }
}

/// What every edit of a concave tier ends with: no flat mast moved, so no row is marked
/// stale, but the generation changed, so the solve, the persistence and the views follow
/// [`finish_edit`] (the tools are re-placed after the re-solve).
fn finish_concave_edit(ctx: &Ctx) {
    finish_edit(ctx, Dirty::Tiers(BTreeSet::new()));
}

/// Delete / the row's x: removes the tier row `index` names, flat or concave.
///
/// A flat tier other tiers still meet by name is refused until the user confirms "Remove
/// anyway", which clears those references as part of the same undoable edit. Nothing can
/// meet a concave tier by name, so it is removed at once.
pub fn remove_tier(ctx: &Ctx, index: i32) {
    match table::row_action_target(ctx, index) {
        Some(TierRef::Flat(index)) => remove_tier_at(ctx, index, false),
        Some(TierRef::Concave(index)) => remove_concave_at(ctx, index),
        None => {}
    }
}

/// [`remove_tier`] for concave tier `index` of `design.concave_tiers`: one undoable edit.
fn remove_concave_at(ctx: &Ctx, index: usize) {
    let result = with_app(ctx, |app| {
        Some(app.design.as_mut()?.session.remove_concave_tier(index))
    });
    match result {
        None | Some(Ok(None)) => {}
        Some(Ok(Some(removed))) => {
            finish_concave_edit(ctx);
            show_message(ctx, MessageKind::Info, &removed.toast_text());
        }
        Some(Err(e)) => show_message(ctx, MessageKind::Error, &e.to_string()),
    }
}

/// The message of the "Remove anyway?" confirmation for a refused removal.
fn remove_anyway_message(error: &RemoveTierError) -> String {
    match error {
        RemoveTierError::HasDependants {
            subject, labels, ..
        } => format!(
            "Removing {subject}: {} still meet it by name. Remove anyway and clear those \
             references?",
            labels.join(", ")
        ),
        RemoveTierError::Plan(e) => e.to_string(),
        RemoveTierError::Edit(e) => e.to_string(),
    }
}

/// [`remove_tier`] for a valid index; `cascade` clears other tiers' references to it.
fn remove_tier_at(ctx: &Ctx, index: usize, cascade: bool) {
    let result = with_app(ctx, |app| {
        let outcome = app
            .design
            .as_mut()?
            .session
            .remove_tier_with(index, cascade);
        if outcome.is_ok() {
            app.selected_tier = selection_after_remove(app.selected_tier, index);
        }
        Some(outcome)
    });
    match result {
        None => {}
        Some(Ok(removed)) => {
            finish_edit(ctx, Dirty::All);
            show_message(ctx, MessageKind::Info, &removed.toast_text());
        }
        Some(Err(e @ RemoveTierError::HasDependants { .. })) => {
            let c = ctx.clone();
            confirm_action(
                ctx,
                "Remove Tier?",
                &remove_anyway_message(&e),
                "Remove Anyway",
                move || remove_tier_at(&c, index, true),
            );
        }
        Some(Err(e)) => show_message(ctx, MessageKind::Error, &e.to_string()),
    }
}

/// Duplicate / Ctrl+D: a copy right after the tier row `index` names (flat or concave),
/// selected.
pub fn duplicate_tier(ctx: &Ctx, index: i32) {
    let index = match table::row_action_target(ctx, index) {
        Some(TierRef::Flat(index)) => index,
        Some(TierRef::Concave(index)) => {
            duplicate_concave_at(ctx, index);
            return;
        }
        None => return,
    };
    let result = with_app(ctx, |app| {
        let outcome = app.design.as_mut()?.session.duplicate_tier(index);
        if let Ok(Some(duplicated)) = &outcome {
            set_selection(app, Some(duplicated.new_index));
        }
        Some(outcome)
    });
    match result {
        None | Some(Ok(None)) => {}
        Some(Ok(Some(duplicated))) => {
            finish_edit(ctx, Dirty::one(duplicated.new_index));
            show_message(
                ctx,
                MessageKind::Info,
                &format!(
                    "Duplicated {} as {}",
                    duplicated.source_label, duplicated.duplicate_label
                ),
            );
        }
        Some(Err(e)) => show_message(ctx, MessageKind::Error, &e.to_string()),
    }
}

/// [`duplicate_tier`] for concave tier `index`: the copy is selected and its form opens.
fn duplicate_concave_at(ctx: &Ctx, index: usize) {
    let result = with_app(ctx, |app| {
        let outcome = app.design.as_mut()?.session.duplicate_concave_tier(index);
        if let Ok(Some(duplicated)) = &outcome {
            select_concave(app, Some(duplicated.new_index));
        }
        Some(outcome)
    });
    match result {
        None | Some(Ok(None)) => {}
        Some(Ok(Some(duplicated))) => {
            finish_concave_edit(ctx);
            super::inspector::concave::open(ctx, Some(duplicated.new_index));
            show_message(
                ctx,
                MessageKind::Info,
                &format!(
                    "Duplicated {} as {}",
                    duplicated.source_label, duplicated.duplicate_label
                ),
            );
        }
        Some(Err(e)) => show_message(ctx, MessageKind::Error, &e.to_string()),
    }
}

/// Alt+Up / Alt+Down and the row's arrows: moves the tier row `index` names up
/// (`direction < 0`) or down in the cutting order -- a concave tier within the concave
/// list; the selection follows it.
pub fn move_tier(ctx: &Ctx, index: i32, direction: i32) {
    let index = match table::row_action_target(ctx, index) {
        Some(TierRef::Flat(index)) => index,
        Some(TierRef::Concave(index)) => {
            move_concave_at(ctx, index, direction);
            return;
        }
        None => return,
    };
    let result = with_app(ctx, |app| {
        let outcome = app.design.as_mut()?.session.move_tier(index, direction);
        if let Ok(Some(moved)) = &outcome {
            set_selection(app, Some(moved.target));
        }
        Some(outcome)
    });
    match result {
        None | Some(Ok(None)) => {}
        // A move renumbers every tier between the two positions.
        Some(Ok(Some(_))) => finish_edit(ctx, Dirty::All),
        Some(Err(e)) => show_message(ctx, MessageKind::Error, &e.to_string()),
    }
}

/// [`move_tier`] for concave tier `index`: one `Edit::MoveConcaveTier`; the selection
/// follows the tier and its form is pointed at the new position.
fn move_concave_at(ctx: &Ctx, index: usize, direction: i32) {
    let result = with_app(ctx, |app| {
        let outcome = app
            .design
            .as_mut()?
            .session
            .move_concave_tier(index, direction);
        if let Ok(Some(moved)) = &outcome {
            select_concave(app, Some(moved.target));
        }
        Some(outcome)
    });
    match result {
        None | Some(Ok(None)) => {}
        Some(Ok(Some(moved))) => {
            finish_concave_edit(ctx);
            super::inspector::concave::open(ctx, Some(moved.target));
        }
        Some(Err(e)) => show_message(ctx, MessageKind::Error, &e.to_string()),
    }
}

/// The row's Detach / Reattach.
fn toggle_detach(ctx: &Ctx, index: i32) {
    let Some(index) = table::editable_tier(ctx, index, "Detach / Reattach") else {
        return;
    };
    let result = with_app(ctx, |app| {
        Some(app.design.as_mut()?.session.toggle_detach(index))
    });
    match result {
        None | Some(Ok(None)) => {}
        Some(Ok(Some(toggled))) => {
            finish_edit(ctx, Dirty::one(index));
            let verb = if toggled.detached {
                "Detached"
            } else {
                "Reattached"
            };
            show_message(ctx, MessageKind::Info, &format!("{verb} {}", toggled.label));
        }
        Some(Err(e)) => show_message(ctx, MessageKind::Error, &e.to_string()),
    }
}

/// Says how far the adopted meets land from the depths the tiers were pinned to
/// (`baseline`, read before the Adopt), once the design is solved.
///
/// It starts no solve of its own ([`when_solved`]): with auto-solve off the message follows
/// the Solve button. A design that does not solve says so in the status line, so nothing is
/// added here.
fn report_adoption(ctx: &Ctx, baseline: AdoptionBaseline) {
    if baseline.is_empty() {
        return;
    }
    when_solved(ctx, move |ctx, solved| {
        let Ok(solved) = solved else {
            return;
        };
        let report = {
            let app = ctx.state.borrow();
            app.design
                .as_ref()
                .and_then(|design| baseline.report(&design.session.design, &solved))
        };
        if let Some(report) = report {
            let kind = if report.is_notable() {
                MessageKind::Warning
            } else {
                MessageKind::Info
            };
            show_message(ctx, kind, &report.sentence());
        }
    });
}

/// The row's Adopt: switches tier `index` to the meet its source file stated.
fn adopt(ctx: &Ctx, index: i32) {
    let Some(index) = table::editable_tier(ctx, index, "Adopt") else {
        return;
    };
    let result = with_app(ctx, |app| {
        let session = &mut app.design.as_mut()?.session;
        // The pinned depth, read before the edit replaces it.
        let baseline = AdoptionBaseline::capture_one(&session.design, index);
        Some(
            session
                .adopt_imported_meet(index)
                .map(|adopted| (adopted, baseline)),
        )
    });
    match result {
        None | Some(Ok((false, _))) => {}
        Some(Ok((true, baseline))) => {
            finish_edit(ctx, Dirty::one(index));
            report_adoption(ctx, baseline);
        }
        Some(Err(e)) => show_message(ctx, MessageKind::Error, &e.to_string()),
    }
}

/// "Adopt all" (`selected == false`) or "Adopt sel.".
fn adopt_many(ctx: &Ctx, selected: bool) {
    let result = with_app(ctx, |app| {
        let session = &mut app.design.as_mut()?.session;
        // The pinned depths, read before the edit replaces them.
        let baseline =
            AdoptionBaseline::capture(&session.design, selected.then_some(&session.multi_selected));
        let adopted = if selected {
            session.adopt_selected_imported_meets()
        } else {
            session.adopt_all_imported_meets()
        };
        Some(adopted.map(|count| (count, baseline)))
    });
    match result {
        None => {}
        // A template-built or hand-authored design has no imported meets; the Optimize tab
        // sends its reader here ("adopt it"), so say why nothing happened.
        Some(Ok((0, _))) => show_message(
            ctx,
            MessageKind::Info,
            "Nothing to adopt: this design has no imported meets (its tiers already state \
             their own meets).",
        ),
        Some(Ok((count, baseline))) => {
            // Every adopted tier gets a new depth, and which other rows that moves is not
            // tracked: every mast is re-solved.
            finish_edit(ctx, Dirty::All);
            let plural = if count == 1 { "" } else { "s" };
            let from = if selected { " from the selection" } else { "" };
            show_message(
                ctx,
                MessageKind::Info,
                &format!("Adopted {count} imported meet{plural}{from}"),
            );
            report_adoption(ctx, baseline);
        }
        Some(Err(e)) => show_message(ctx, MessageKind::Error, &e.to_string()),
    }
}

/// The row's Pin: freezes tier `index`'s solved mast as an exact scale reference. Only
/// possible against a solve of the current design (a stale mast would pin the wrong
/// number).
fn pin(ctx: &Ctx, index: i32) {
    let Some(index) = table::editable_tier(ctx, index, "Pin") else {
        return;
    };
    let mast = ctx
        .state
        .borrow()
        .current_solved()
        .and_then(|tiers| tiers.get(index))
        .map(|tier| tier.mast);
    let Some(mast) = mast else {
        show_message(
            ctx,
            MessageKind::Warning,
            "Solve the design first: a stale mast cannot be pinned.",
        );
        return;
    };
    let result = with_app(ctx, |app| {
        let session = &mut app.design.as_mut()?.session;
        Some(session.pin_tier(index, mast).map(|pin| {
            pin.map(|pin| pin_toast(&session.design, index, mast, pin.replaced.as_ref()))
        }))
    });
    match result {
        None => {}
        Some(Ok(Some(text))) => {
            finish_edit(ctx, Dirty::one(index));
            show_message(ctx, MessageKind::Info, &text);
        }
        Some(Ok(None)) => show_message(
            ctx,
            MessageKind::Info,
            "This tier is already pinned at this depth.",
        ),
        Some(Err(e)) => show_message(ctx, MessageKind::Error, &e.to_string()),
    }
}

/// The block letter's click: flips a facet at exactly 0 degrees between Crown ("0") and
/// Pavilion ("-0") by committing that text to its angle.
fn flip_block(ctx: &Ctx, index: i32, to_crown: bool) {
    let _ = super::nudge::commit_angle(ctx, index, if to_crown { "0" } else { "-0" });
}

/// The missing-anchor row's "Add Anchor": selects the tier and opens the inspector's Tier
/// tab on it with "Exact scale value" chosen and the cursor in the value field.
fn add_anchor(ctx: &Ctx, index: i32) {
    let Some(index) = table::editable_tier(ctx, index, "Add Anchor") else {
        return;
    };
    super::inspector::open_anchor(ctx, index);
    table::sync(ctx);
}

/// The multi-select "Delete": removes every multi-selected tier.
///
/// Tiers that other (unselected) tiers still meet by name are refused until the user
/// confirms "Remove anyway".
fn remove_multi(ctx: &Ctx) {
    remove_multi_with(ctx, false);
}

/// [`remove_multi`]; `cascade` clears other tiers' references to the removed ones.
fn remove_multi_with(ctx: &Ctx, cascade: bool) {
    let result = with_app(ctx, |app| {
        let outcome = app
            .design
            .as_mut()?
            .session
            .remove_multi_selected_with(cascade);
        // A refusal changed nothing, so the selection stays.
        if !matches!(outcome, Err(RemoveTierError::HasDependants { .. })) {
            app.selected_tier = None;
        }
        Some(outcome)
    });
    match result {
        None | Some(Ok(None)) => {}
        Some(Ok(Some(removed))) => {
            finish_edit(ctx, Dirty::All);
            show_message(ctx, MessageKind::Info, &removed.sentence());
        }
        Some(Err(e @ RemoveTierError::HasDependants { .. })) => {
            let c = ctx.clone();
            confirm_action(
                ctx,
                "Remove Tiers?",
                &remove_anyway_message(&e),
                "Remove Anyway",
                move || remove_multi_with(&c, true),
            );
        }
        // A refused or failed removal changed nothing.
        Some(Err(e)) => show_message(ctx, MessageKind::Error, &e.to_string()),
    }
}

/// The command bar's Delete: the multi-selection when there is one, else the selected tier
/// (flat or concave).
fn delete_selected(ctx: &Ctx) {
    let (multi, selected, concave) = {
        let app = ctx.state.borrow();
        (
            app.design
                .as_ref()
                .is_some_and(|d| !d.session.multi_selected.is_empty()),
            app.selected_tier,
            app.design.as_ref().and_then(|d| d.session.selected_concave),
        )
    };
    if multi {
        remove_multi(ctx);
    } else if let Some(index) = selected.and_then(|i| i32::try_from(i).ok()) {
        remove_tier(ctx, index);
    } else if let Some(index) = concave
        && table::concave_unlocked(ctx)
    {
        remove_concave_at(ctx, index);
    }
}

/// "Generate steps": a ladder of tiers appended after the last one, linked to its first
/// tier when `form.linked`.
fn generate_steps(ctx: &Ctx, form: &LadderForm<'_>) {
    let result = with_app(ctx, |app| {
        Some(app.design.as_mut()?.session.generate_ladder(form))
    });
    match result {
        None => {}
        Some(Ok(series)) => {
            finish_edit(
                ctx,
                Dirty::Tiers((series.start_index..series.start_index + series.added).collect()),
            );
            show_message(ctx, MessageKind::Info, &series.message());
        }
        Some(Err(e)) => show_message(ctx, MessageKind::Error, &e),
    }
}

/// "Mirror tier to other block": a mirrored copy appended after the last tier, selected.
fn mirror_to_other_block(ctx: &Ctx, index: i32, suffix: &str) {
    let Some(index) = table::editable_tier(ctx, index, "Mirror to the other block") else {
        return;
    };
    let result = with_app(ctx, |app| {
        let outcome = app
            .design
            .as_mut()?
            .session
            .mirror_tier_to_other_block(index, suffix);
        if let Ok(Some(mirrored)) = &outcome {
            set_selection(app, Some(mirrored.new_index));
        }
        Some(outcome)
    });
    match result {
        None | Some(Ok(None)) => {}
        Some(Ok(Some(mirrored))) => {
            finish_edit(ctx, Dirty::one(mirrored.new_index));
            let kind = if mirrored.lost_meets() {
                MessageKind::Warning
            } else {
                MessageKind::Info
            };
            show_message(ctx, kind, &mirrored.sentence());
        }
        Some(Err(e)) => show_message(ctx, MessageKind::Error, &e.to_string()),
    }
}

/// The command bar's Solve (and the stale badge's Recompute).
///
/// The press is a lesson event (`SOLVE_REQUESTED`): raised once the answer is in, whether it
/// is a solved stone, a failure the status strip explains or "already solved", so a step
/// that asks for a press of Solve counts it whatever the design says.
fn solve(ctx: &Ctx) {
    if with_app(ctx, |app| app.current_solved().is_some()) {
        show_message(ctx, MessageKind::Info, "The design is already solved.");
        super::guide::raise(ctx, SOLVE_REQUESTED);
        return;
    }
    // Pressing Solve asks again even after the automatic attempts gave up.
    forget_failures();
    with_solved(ctx, |ctx, result| {
        if let Err(message) = result {
            show_message(ctx, MessageKind::Error, &format!("Cannot solve: {message}"));
        }
        super::guide::raise(ctx, SOLVE_REQUESTED);
    });
    table::sync(ctx);
}

/// The auto-solve budget combo (Off, 150 ms, 300 ms, 1 s, 3 s): switching auto-solve on,
/// or raising the budget, solves a stale design at once when the new budget allows it.
///
/// The choice raises its lesson event even when it repeats the current value: a lesson
/// waiting for "Off" or a time must accept a repeated pick.
fn set_auto_solve_budget(ctx: &Ctx, budget_ms: i32) {
    let budget_ms = u32::try_from(budget_ms).unwrap_or(0);
    let changed = with_app(ctx, |app| {
        let changed = app.auto_solve_budget_ms != budget_ms;
        app.auto_solve_budget_ms = budget_ms;
        changed
    });
    if changed {
        if budget_ms > 0 {
            auto_solve(ctx);
        }
        schedule_save(ctx);
        table::sync(ctx);
    }
    super::guide::raise(ctx, auto_solve_event(budget_ms));
}

/// Wires the editing callbacks of `TierTableModel`.
pub fn wire(model: &TierTableModel<'_>, ctx: &Ctx) {
    let c = ctx.clone();
    model.on_remove_tier(move |index| {
        if crate::editor::settle_typed(&c) {
            remove_tier(&c, index);
        }
    });
    let c = ctx.clone();
    model.on_duplicate_tier(move |index| {
        if crate::editor::settle_typed(&c) {
            duplicate_tier(&c, index);
        }
    });
    let c = ctx.clone();
    model.on_move_tier(move |index, direction| {
        if crate::editor::settle_typed(&c) {
            move_tier(&c, index, direction);
        }
    });
    let c = ctx.clone();
    model.on_toggle_detach(move |index| {
        if crate::editor::settle_typed(&c) {
            toggle_detach(&c, index);
        }
    });
    let c = ctx.clone();
    model.on_adopt(move |index| {
        if crate::editor::settle_typed(&c) {
            adopt(&c, index);
        }
    });
    let c = ctx.clone();
    model.on_pin(move |index| {
        if crate::editor::settle_typed(&c) {
            pin(&c, index);
        }
    });
    let c = ctx.clone();
    model.on_flip_block(move |index, to_crown| {
        if crate::editor::settle_typed(&c) {
            flip_block(&c, index, to_crown);
        }
    });
    let c = ctx.clone();
    model.on_add_anchor(move |index| {
        if crate::editor::settle_typed(&c) {
            add_anchor(&c, index);
        }
    });
    wire_many(model, ctx);
    let c = ctx.clone();
    model.on_generate_steps(move |name, start, step, count, indices, anchor, linked| {
        if crate::editor::settle_typed(&c) {
            generate_steps(
                &c,
                &LadderForm {
                    name_prefix: &name,
                    start_angle: &start,
                    angle_step: &step,
                    count: &count,
                    indices: &indices,
                    anchor: &anchor,
                    linked,
                },
            );
        }
    });
    let c = ctx.clone();
    model.on_mirror_to_other_block(move |index, suffix| {
        if crate::editor::settle_typed(&c) {
            mirror_to_other_block(&c, index, &suffix);
        }
    });
    let c = ctx.clone();
    model.on_solve(move || {
        if crate::editor::settle_typed(&c) {
            solve(&c);
        }
    });
    let c = ctx.clone();
    model.on_set_auto_solve_budget_ms(move |budget_ms| set_auto_solve_budget(&c, budget_ms));
    super::edit_add::wire(model, ctx);
}

/// Wires the callbacks that change several tiers at once.
fn wire_many(model: &TierTableModel<'_>, ctx: &Ctx) {
    let c = ctx.clone();
    model.on_delete_selected(move || {
        if crate::editor::settle_typed(&c) {
            delete_selected(&c);
        }
    });
    let c = ctx.clone();
    model.on_remove_multi(move || {
        if crate::editor::settle_typed(&c) {
            remove_multi(&c);
        }
    });
    let c = ctx.clone();
    model.on_adopt_all(move || {
        if crate::editor::settle_typed(&c) {
            adopt_many(&c, false);
        }
    });
    let c = ctx.clone();
    model.on_adopt_selected(move || {
        if crate::editor::settle_typed(&c) {
            adopt_many(&c, true);
        }
    });
}
