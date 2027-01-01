//! Undo/Redo: the two `History` navigation callbacks, and the refresh every move along
//! the history (those two and the History tab's jump) ends in.

use crate::gui::messages::MessageKind;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex},
};

use slint::ComponentHandle;

use super::misc::{bump_form_reset_pulse, clamp_selection_to_tier_count};
use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            state::EditorState,
            view::{
                SolidLastSolved, push_printed_proportions, refresh_after_range_change,
                refresh_editor_panel_finish_only, refresh_editor_panel_stale, submit_preview_replan,
            },
        },
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
};
use pleochroma_cut_core::Edit;
use pleochroma_editor::{
    EditChange, HistoryDesignId, JumpFailure, JumpOutcome, scratch::ScratchGroup,
    session::TierIndexMap,
};

/// What one move along the history (an Undo, a Redo, or the History tab's jump over any
/// number of steps) did to the rows of the tier table: the change the session reported
/// and the renumbering of the rows it caused.
///
/// The session renumbers its own selections with the same map; this is how the
/// desktop's single selected row (`EditorModel.selected_tier_index`, which only the UI
/// holds) follows its tier too instead of keeping a row number that now names the tier
/// next to it.
pub(in crate::gui::editor) struct HistoryMove {
    change: EditChange,
    renumbering: TierIndexMap,
}

impl HistoryMove {
    /// The move `change` describes, with the `renumbering` the session returned for it.
    #[must_use]
    pub(in crate::gui::editor) const fn new(change: EditChange, renumbering: TierIndexMap) -> Self {
        Self {
            change,
            renumbering,
        }
    }

    /// Where the tier table's row `row` sits after the move, or `None` when the move
    /// removed its tier. A concave tier's row follows the flat tiers, as in the table.
    #[must_use]
    fn row_after(&self, row: usize) -> Option<usize> {
        self.renumbering.map_table_row(
            row,
            self.change.tier_count_before,
            self.change.tier_count_after,
            self.change.concave_count_after,
        )
    }
}

/// `EditorModel.selected_tier_index` after `moved`: the row its tier moved to, or `-1`
/// (no selection) when the move removed that tier. `selected` below zero is no
/// selection and stays so.
#[must_use]
pub(in crate::gui::editor) fn selected_row_after(selected: i32, moved: &HistoryMove) -> i32 {
    let Ok(row) = usize::try_from(selected) else {
        return selected;
    };
    moved
        .row_after(row)
        .and_then(|after| i32::try_from(after).ok())
        .unwrap_or(-1)
}

/// Makes the selected row follow its tier through `moved`, the way
/// `misc::adjust_selection_after_remove` does for a removal. A moved row is rewritten, which
/// raises `changed` and re-seeds the form from the right tier. A selection whose tier is gone is
/// cleared with the form reset pulse, since clearing a cleared selection raises nothing.
fn follow_selection(ui: &MainWindow, moved: &HistoryMove) {
    let model = ui.global::<EditorModel>();
    let selected = model.get_selected_tier_index();
    let after = selected_row_after(selected, moved);
    if after == selected {
        return;
    }
    model.set_selected_tier_index(after);
    if after < 0 {
        bump_form_reset_pulse(ui);
    }
}

/// What a move along the history (Undo, Redo, or the History tab's jump to a step) owes
/// the display once the design has changed.
///
/// A move can change any tier (or a whole structural `AddTier`/`RemoveTier`), so its blast
/// radius is not tracked precisely: this forces a full re-solve rather than guessing a
/// `dirty` set -- and, for the same reason, trusts no cached mast.
///
/// An out-of-range selection reaches `EditorInspector.clear_form` through
/// `clamp_selection_to_tier_count`'s own `form_reset_pulse` bump; a selection that
/// SURVIVED was already re-seeded by the refresh, since its own index did not move and so
/// raises no `changed`.
///
/// The selected row is only clamped here. Callers use
/// [`refresh_after_renumbering_move`], which first makes the selection follow its tier.
fn refresh_after_history_move(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    state: &EditorState,
) {
    refresh_editor_panel_stale(
        ui,
        render_ctx,
        state,
        &(0..state.design.tiers.len()).collect(),
    );
    clamp_selection_to_tier_count(
        ui,
        state.design.tiers.len() + state.design.concave_tiers.len(),
    );
    submit_preview_replan(
        ui,
        render_ctx,
        preview_state,
        solid_last_solved,
        state,
        BTreeSet::new(),
        true,
    );
    // An open Design Settings sheet shows the RI range the design holds after the move.
    crate::gui::editor::ri_range::field::refresh(ui, state);
}

/// How an Undo or Redo of the step that replays `edit` refreshes the display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MoveKind {
    /// A step that changes neither geometry nor look: the RI range choice, or the printed
    /// proportions, which are an empty batch. See [`refresh_after_no_look_move`].
    NoLook,
    /// A finish-only step (`Edit::keeps_masts`): see [`refresh_after_finish_move`].
    Finish,
    /// Anything else: a full refresh, trusting no cached mast.
    General,
}

/// The [`MoveKind`] of replaying `edit` (what `History::peek_undo` and `peek_redo` return);
/// `None` (nothing to replay) is [`MoveKind::General`].
fn move_kind(edit: Option<&Edit>) -> MoveKind {
    match edit {
        Some(edit) if edit.changes_no_look() => MoveKind::NoLook,
        Some(edit) if edit.keeps_masts() => MoveKind::Finish,
        _ => MoveKind::General,
    }
}

/// The [`MoveKind`] of a History-tab jump: [`MoveKind::NoLook`] or [`MoveKind::Finish`] only
/// when it succeeded and every step it crossed, in either direction, was of that kind
/// (`JumpOutcome::no_look`, `JumpOutcome::finish_only`). A jump that stopped on a failed
/// replay, or crossed any geometry step, is [`MoveKind::General`]. A jump bumps the generation once however many
/// steps it walked, so [`refresh_editor_panel_finish_only`]'s one-generation check holds.
const fn jump_move_kind(result: &Result<JumpOutcome, JumpFailure>) -> MoveKind {
    match result {
        Ok(outcome) if outcome.no_look => MoveKind::NoLook,
        Ok(outcome) if outcome.finish_only => MoveKind::Finish,
        _ => MoveKind::General,
    }
}

/// [`refresh_after_renumbering_move`] for a History-tab jump that ended in `result`: the
/// selected row follows its tier, then a jump over steps without a look
/// ([`refresh_after_no_look_move`]) or over finish-only steps ([`refresh_after_finish_move`])
/// keeps a solved design solved, and every other jump refreshes in full.
pub(in crate::gui::editor) fn refresh_after_jump(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    state: &mut EditorState,
    result: &Result<JumpOutcome, JumpFailure>,
    moved: &HistoryMove,
) {
    match jump_move_kind(result) {
        MoveKind::NoLook => {
            follow_selection(ui, moved);
            // A jump to where the design stands moved nothing: only the panel is refreshed.
            let has_moved = result.as_ref().is_ok_and(|outcome| outcome.change.is_some());
            let before = state
                .design_before_last_change()
                .filter(|_| has_moved)
                .cloned();
            let generation = state.current_generation();
            if let Some(before) = before {
                // A jump raises the generation once, however many steps it walked.
                let generation_before = generation.saturating_sub(1);
                refresh_after_no_look_move(ui, render_ctx, state, &before, generation_before);
            } else {
                refresh_after_range_change(ui, render_ctx, state, generation);
            }
        }
        MoveKind::Finish => {
            follow_selection(ui, moved);
            refresh_after_finish_move(ui, render_ctx, preview_state, solid_last_solved, state);
        }
        MoveKind::General => refresh_after_renumbering_move(
            ui,
            render_ctx,
            preview_state,
            solid_last_solved,
            state,
            moved,
        ),
    }
}

/// What an Undo or Redo of a finish-only step (a material, effects, frosting or surface change)
/// owes the display. It moved no mast and no plane, so a solved design stays solved: the panel
/// is pushed from the kept masts, the frosted planes and surface words are handed to the path
/// tracer, and the preview is replanned from the cached masts (a material changes its overlay).
fn refresh_after_finish_move(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    state: &mut EditorState,
) {
    refresh_editor_panel_finish_only(ui, render_ctx, state);
    super::frosting::push_frosted_planes(ui, render_ctx, solid_last_solved, state);
    submit_preview_replan(
        ui,
        render_ctx,
        preview_state,
        solid_last_solved,
        state,
        BTreeSet::new(),
        false,
    );
    crate::gui::editor::ri_range::field::refresh(ui, state);
}

/// What a move over steps without a look (the RI range choice, the printed proportions) owes
/// the display: the refresh of every change of the choice, the printed chips and the Design
/// Settings sheet. The solid preview is untouched.
///
/// `before` and `generation_before` are the design and the generation the move started from. A
/// Deep Solve verdict or an Optimize result that was current stays current
/// ([`EditorState::keep_results_current`]), a solved design stays solved, and a running solve
/// is kept.
fn refresh_after_no_look_move(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &mut EditorState,
    before: &HistoryDesignId,
    generation_before: u64,
) {
    state.keep_results_current(before);
    refresh_after_range_change(ui, render_ctx, state, generation_before);
    if state.record_scratch_push().changed(ScratchGroup::Printed) {
        push_printed_proportions(ui, state.session.printed_proportions().as_ref());
    }
    crate::gui::editor::ri_range::field::refresh(ui, state);
}

/// [`refresh_after_history_move`] for a move whose row renumbering is known: the selected
/// row is first made to follow its tier through `moved`, then the display is refreshed as
/// for any move along the history.
///
/// The row is rewritten before the refresh, so the refresh sees the selection the cutter
/// now has: it re-seeds the form from the right tier, or, when the tier is gone, leaves the
/// form to the reset pulse [`follow_selection`] raised.
pub(in crate::gui::editor) fn refresh_after_renumbering_move(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    state: &EditorState,
    moved: &HistoryMove,
) {
    follow_selection(ui, moved);
    refresh_after_history_move(ui, render_ctx, preview_state, solid_last_solved, state);
}

/// "Undo": a no-op (no toast, no viewport refresh) when there is nothing to undo --
/// `EditorView`'s own button is already disabled via `can_undo` in that case, so this
/// only guards against a stale click racing a state change, not the common path.
pub(in crate::gui::editor) fn setup_undo_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_undo(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        if !crate::gui::editor::drain_pending_edits(&ui) {
            return;
        }
        let mut st = state.borrow_mut();
        let kind = move_kind(st.history().peek_undo());
        let before = st.current_design_id();
        let generation_before = st.current_generation();
        match st.undo_mapped() {
            Ok(Some(_)) if kind == MoveKind::NoLook => {
                refresh_after_no_look_move(&ui, &render_ctx, &mut st, &before, generation_before);
            }
            Ok(Some(_)) if kind == MoveKind::Finish => {
                refresh_after_finish_move(
                    &ui,
                    &render_ctx,
                    &preview_state,
                    &solid_last_solved,
                    &mut st,
                );
            }
            Ok(Some((change, renumbering))) => {
                refresh_after_renumbering_move(
                    &ui,
                    &render_ctx,
                    &preview_state,
                    &solid_last_solved,
                    &st,
                    &HistoryMove::new(change, renumbering),
                );
            }
            Ok(None) => {}
            // A failed replay is reported, not panicked on: `EditorSession::undo` leaves the
            // design and history as it found them.
            Err(e) => show_toast(&ui, &format!("Undo failed: {e}"), MessageKind::Error),
        }
    });
}

/// "Redo": same no-op-when-nothing-to-do treatment as [`setup_undo_callback`].
pub(in crate::gui::editor) fn setup_redo_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_redo(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        if !crate::gui::editor::drain_pending_edits(&ui) {
            return;
        }
        let mut st = state.borrow_mut();
        let kind = move_kind(st.history().peek_redo());
        let before = st.current_design_id();
        let generation_before = st.current_generation();
        match st.redo_mapped() {
            Ok(Some(_)) if kind == MoveKind::NoLook => {
                refresh_after_no_look_move(&ui, &render_ctx, &mut st, &before, generation_before);
            }
            Ok(Some(_)) if kind == MoveKind::Finish => {
                refresh_after_finish_move(
                    &ui,
                    &render_ctx,
                    &preview_state,
                    &solid_last_solved,
                    &mut st,
                );
            }
            Ok(Some((change, renumbering))) => {
                // As in `setup_undo_callback`: the blast radius is unknown, and the row follows
                // its tier.
                refresh_after_renumbering_move(
                    &ui,
                    &render_ctx,
                    &preview_state,
                    &solid_last_solved,
                    &st,
                    &HistoryMove::new(change, renumbering),
                );
            }
            Ok(None) => {}
            // Same recovery as in `setup_undo_callback`.
            Err(e) => show_toast(&ui, &format!("Redo failed: {e}"), MessageKind::Error),
        }
    });
}

#[cfg(test)]
mod no_look_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{ConstraintTier, Edit};

    fn tier(name: &str) -> ConstraintTier {
        ConstraintTier {
            angle_deg: -40.0,
            name: name.to_string(),
            indices: Vec::new(),
            constraint: MeetConstraint::ScaleReference(0.5),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        }
    }

    #[test]
    fn an_undo_of_a_finish_edit_keeps_the_solve_but_a_tier_edit_does_not() {
        let state = state_with_five_tiers();
        let design = &state.design;
        let finish = Edit::SetTierNote {
            index: 0,
            note: None,
        };
        assert_eq!(move_kind(Some(&finish)), MoveKind::Finish);
        let range = Edit::SetRiRangeChoice {
            choice: design.ri_range_choice,
        };
        assert_eq!(move_kind(Some(&range)), MoveKind::NoLook);
        assert_eq!(move_kind(Some(&Edit::Batch(Vec::new()))), MoveKind::NoLook);
        assert_eq!(
            move_kind(Some(&Edit::RemoveTier { index: 0 })),
            MoveKind::General
        );
        assert_eq!(move_kind(None), MoveKind::General);
    }

    /// An editor holding five pavilion tiers named `P0` to `P4`.
    fn state_with_five_tiers() -> EditorState {
        let mut state = EditorState::fresh();
        for index in 0..5 {
            state
                .apply(Edit::AddTier {
                    index,
                    tier: tier(&format!("P{index}")),
                })
                .expect("a tier adds");
        }
        state
    }

    fn tier_name(state: &EditorState, row: i32) -> &str {
        &state.design.tiers[usize::try_from(row).expect("a row")].name
    }

    /// P3 selected, a tier added above it, then Undo. Clamping alone would leave the row at 4,
    /// which names P4 once the undo has removed the added tier.
    #[test]
    fn undo_moves_the_selected_row_with_its_tier_and_agrees_with_the_session() {
        let mut state = state_with_five_tiers();
        state
            .apply(Edit::AddTier {
                index: 2,
                tier: tier("New"),
            })
            .expect("a tier adds");
        // P3 is row 4 now. The UI's selected row and the session's multi-selection both
        // name it.
        let mut selected = 4;
        assert_eq!(tier_name(&state, selected), "P3");
        state.multi_selected.insert(4);

        let (change, renumbering) = state
            .undo_mapped()
            .expect("the undo replays")
            .expect("something to undo");
        let moved = HistoryMove::new(change, renumbering);
        assert_eq!(
            tier_name(&state, selected),
            "P4",
            "the row left alone names the neighbor"
        );
        selected = selected_row_after(selected, &moved);
        assert_eq!(selected, 3);
        assert_eq!(tier_name(&state, selected), "P3");
        assert_eq!(
            state.multi_selected,
            std::collections::BTreeSet::from([3]),
            "the UI row agrees with the session's multi-selection"
        );

        // Redo puts the tier back above it: the row follows again.
        let (change, renumbering) = state
            .redo_mapped()
            .expect("the redo replays")
            .expect("something to redo");
        selected = selected_row_after(selected, &HistoryMove::new(change, renumbering));
        assert_eq!(selected, 4);
        assert_eq!(tier_name(&state, selected), "P3");
        assert_eq!(state.multi_selected, std::collections::BTreeSet::from([4]));
    }

    #[test]
    fn a_selection_on_a_tier_the_move_removes_is_cleared() {
        let mut state = state_with_five_tiers();
        state
            .apply(Edit::AddTier {
                index: 2,
                tier: tier("New"),
            })
            .expect("a tier adds");
        let (change, renumbering) = state
            .undo_mapped()
            .expect("the undo replays")
            .expect("something to undo");
        // Row 2 was the added tier, which the undo removed.
        assert_eq!(
            selected_row_after(2, &HistoryMove::new(change, renumbering)),
            -1
        );
    }

    #[test]
    fn no_selection_stays_no_selection() {
        let mut state = state_with_five_tiers();
        state.apply(Edit::RemoveTier { index: 0 }).expect("removes");
        let (change, renumbering) = state
            .undo_mapped()
            .expect("the undo replays")
            .expect("something to undo");
        let moved = HistoryMove::new(change, renumbering);
        assert_eq!(selected_row_after(-1, &moved), -1);
        assert_eq!(selected_row_after(-5, &moved), -5);
    }

    /// A jump keeps the solve only when it succeeded over finish-only steps alone.
    #[test]
    fn a_jump_is_a_finish_move_only_over_finish_steps() {
        let mut state = state_with_five_tiers();
        for note in ["a", "b"] {
            state
                .apply(Edit::SetTierNote {
                    index: 0,
                    note: Some(note.to_string()),
                })
                .expect("a note sets");
        }
        let (result, _) = state.jump_to_mapped(5);
        assert_eq!(jump_move_kind(&result), MoveKind::Finish, "back over notes");
        let (result, _) = state.jump_to_mapped(7);
        assert_eq!(
            jump_move_kind(&result),
            MoveKind::Finish,
            "forward over notes"
        );
        let (result, _) = state.jump_to_mapped(4);
        assert_eq!(
            jump_move_kind(&result),
            MoveKind::General,
            "over a tier add"
        );
        let (result, _) = state.jump_to_mapped(99);
        assert_eq!(jump_move_kind(&result), MoveKind::General, "a refused jump");
    }

    /// A jump over several steps moves the row through all of them, and the session's own
    /// selection ends up on the same tier.
    #[test]
    fn a_jump_moves_the_selected_row_through_every_step() {
        let mut state = state_with_five_tiers();
        // Step 6 moves P0 to row 3, step 7 inserts a tier at row 1: P0 is row 4.
        state
            .apply(Edit::MoveTier { from: 0, to: 3 })
            .expect("moves");
        state
            .apply(Edit::AddTier {
                index: 1,
                tier: tier("New"),
            })
            .expect("a tier adds");
        let mut selected = 4;
        assert_eq!(tier_name(&state, selected), "P0");
        state.multi_selected.insert(4);

        let (result, renumbering) = state.jump_to_mapped(5);
        let change = result.expect("the jump works").change.expect("it moved");
        let moved = HistoryMove::new(change, renumbering);
        selected = selected_row_after(selected, &moved);
        assert_eq!(selected, 0);
        assert_eq!(tier_name(&state, selected), "P0");
        assert_eq!(state.multi_selected, std::collections::BTreeSet::from([0]));
    }

    /// Opening a variant replaces the whole tier list: no flat row can be followed through
    /// it, so the selection is cleared; a variant that changes only the rough or the girdle
    /// size moves no row, and the selection stays on its tier.
    #[test]
    fn opening_a_variant_clears_the_selected_row_only_when_it_replaces_the_tiers() {
        let mut state = state_with_five_tiers();
        let mut replaced = pleochroma_cut_core::ScheduleState::of(&state.design);
        replaced.tiers[0].angle_deg = -41.0;
        // A replaced schedule keeps a tier's row when the tier keeps its id (the
        // session maps rows by id). A variant that replaces the tier list brings tiers of its
        // own, so these carry ids no current tier has.
        replaced.tier_ids = (0..replaced.tiers.len() as u64)
            .map(|k| pleochroma_cut_core::TierId(1_000 + k))
            .collect();
        replaced.next_tier_id = 2_000;
        let (change, renumbering) = state
            .session
            .try_apply_mapped(
                Edit::ReplaceSchedule(Box::new(replaced)),
                Some("Open variant \"Steeper\""),
            )
            .expect("the variant opens");
        assert_eq!(
            selected_row_after(2, &HistoryMove::new(change, renumbering)),
            -1,
            "the old row names nothing in the new tier list"
        );

        let (change, renumbering) = state
            .session
            .try_apply_mapped(
                Edit::SetGirdleDiameterMm {
                    girdle_diameter_mm: Some(7.0),
                },
                Some("Open variant \"Wider\""),
            )
            .expect("the variant opens");
        let moved = HistoryMove::new(change, renumbering);
        assert_eq!(selected_row_after(2, &moved), 2, "no row moved");
        assert_eq!(selected_row_after(-1, &moved), -1);
    }

    /// A fix that removes a tier applies its edit through the session and must move the
    /// selected row with its tier. Clamping alone would leave the row on the neighbour.
    #[test]
    fn a_fix_that_removes_a_tier_moves_the_selected_row_with_its_tier() {
        let mut state = state_with_five_tiers();
        let (change, renumbering) = state
            .session
            .try_apply_mapped(Edit::RemoveTier { index: 1 }, None)
            .expect("the fix applies");
        let moved = HistoryMove::new(change, renumbering);
        // P3 sat on row 3 and is on row 2 now; P1, the removed tier, leaves the selection.
        assert_eq!(tier_name(&state, selected_row_after(3, &moved)), "P3");
        assert_eq!(selected_row_after(1, &moved), -1);
        assert_eq!(selected_row_after(0, &moved), 0);
    }

    /// A concave tier's row follows the flat tiers, so a flat tier added above shifts it.
    #[test]
    fn a_concave_row_follows_its_tier_past_the_flat_rows() {
        let groove = |number: usize| {
            let mut concave = pleochroma_cut_core::Design::concave_fixture()
                .concave_tiers
                .remove(0);
            concave.name = format!("Groove{number}");
            concave
        };
        // Four flat tiers and two concave ones (rows 4 and 5); a concave tier is added in
        // front of them, so each concave row moves down by one.
        let mut state = EditorState::fresh();
        for index in 0..4 {
            state
                .apply(Edit::AddTier {
                    index,
                    tier: tier(&format!("P{index}")),
                })
                .expect("a tier adds");
        }
        for index in 0..2 {
            state
                .apply(Edit::AddConcaveTier {
                    index,
                    tier: groove(index + 1),
                })
                .expect("a concave tier adds");
        }
        let (change, renumbering) = state
            .try_apply_mapped(
                Edit::AddConcaveTier {
                    index: 0,
                    tier: groove(9),
                },
                None,
            )
            .expect("the concave tier adds");
        let moved = HistoryMove::new(change, renumbering);
        assert_eq!(selected_row_after(1, &moved), 1, "a flat row stays");
        assert_eq!(selected_row_after(4, &moved), 5);
        assert_eq!(selected_row_after(5, &moved), 6);
    }
}
