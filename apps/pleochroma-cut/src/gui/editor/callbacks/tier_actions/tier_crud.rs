//! Tier-list structural edits: remove, duplicate, detach/reattach, move, complete-orbit,
//! and multi-select clear/remove.

use crate::gui::messages::MessageKind;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
};

use pleochroma_cut_core::TierId;
use pleochroma_editor::session::{REMOVE_ANYWAY_TITLE, RemoveTierError};
use slint::ComponentHandle;

use super::{
    concave_tier::{
        Services, concave_at, duplicate_concave_now, move_concave_now, remove_concave_now,
    },
    misc::{adjust_selection_after_remove, bump_form_reset_pulse},
    selection::push_multi_selection,
};
use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            native_io::ask_write_confirm,
            relation_ui::take_cleared_relations_sentence,
            state::EditorState,
            view::{
                SolidLastSolved, refresh_editor_panel_stale, submit_preview_replan,
            },
        },
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
};

/// The row menu's Delete and the Delete key of the tier table (both call
/// `EditorModel.remove_tier`): applies
/// `Edit::RemoveTier` through `EditorState::apply`, then
/// [`adjust_selection_after_remove`] to keep `EditorModel.selected_tier_index`
/// pointing at the right row (or nothing) once the removal has shifted everything
/// after it down by one.
pub(in crate::gui::editor) fn setup_remove_tier_callback(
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
    ui.global::<EditorModel>()
        .on_remove_tier(move |index: i32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let Ok(position) = usize::try_from(index) else {
                return;
            };
            // A position past the flat tiers names a concave tier: no dependants to
            // ask about, so it removes straight away.
            let concave = concave_at(&state.borrow(), index);
            if let Some(concave_index) = concave {
                remove_concave_now(
                    &ui,
                    &Services {
                        state: &state,
                        render_ctx: &render_ctx,
                        preview_state: &preview_state,
                        solid_last_solved: &solid_last_solved,
                    },
                    concave_index,
                    index,
                );
                return;
            }
            let index = position;
            remove_tier_now(
                &ui,
                &state,
                &render_ctx,
                &preview_state,
                &solid_last_solved,
                index,
                false,
            );
        });
}

#[derive(PartialEq, Eq)]
struct RemoveConfirmation {
    epoch: u64,
    revision: u64,
    target: Option<TierId>,
    selected: Option<(bool, TierId)>,
    multi_selected: BTreeSet<TierId>,
}

impl RemoveConfirmation {
    fn capture(ui: &MainWindow, state: &EditorState, target: Option<usize>) -> Self {
        let row = usize::try_from(ui.global::<EditorModel>().get_selected_tier_index()).ok();
        let selected = row.and_then(|row| {
            if let Some(&id) = state.design.tier_ids.get(row) {
                Some((false, id))
            } else {
                row.checked_sub(state.design.tiers.len())
                    .and_then(|index| state.design.concave_tier_ids.get(index))
                    .map(|&id| (true, id))
            }
        });
        Self {
            epoch: state.design_epoch.load(Ordering::Relaxed),
            revision: state.current_generation(),
            target: target.and_then(|row| state.design.tier_id_at(row)),
            selected,
            multi_selected: state
                .multi_selected
                .iter()
                .filter_map(|&row| state.design.tier_ids.get(row).copied())
                .collect(),
        }
    }

    fn allows(&self, ui: &MainWindow, state: &RefCell<EditorState>, target: Option<usize>) -> bool {
        if !crate::gui::editor::drain_pending_edits(ui) {
            return false;
        }
        if *self == Self::capture(ui, &state.borrow(), target) {
            return true;
        }
        show_toast(
            ui,
            "The design or selection changed. Review the removal again.",
            MessageKind::Warning,
        );
        false
    }
}

/// Removes tier `index` (clearing other tiers' meet references to it when `cascade`)
/// and refreshes the panel, the preview and the selection. A removal refused because
/// other tiers still meet the tier by name asks "Remove anyway?" and, once accepted,
/// repeats itself with `cascade` set.
fn remove_tier_now(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    index: usize,
    cascade: bool,
) {
    let mut st = state.borrow_mut();
    // The removed tier's name and facet count for the confirmation toast come back
    // with the edit; an already out-of-range index errors and toasts that error.
    match st.remove_tier_with(index, cascade) {
        Ok(removed) => {
            // Tier count changed -- the alignment check falls back to a full solve.
            refresh_editor_panel_stale(ui, render_ctx, &st, &BTreeSet::new());
            adjust_selection_after_remove(
                ui,
                i32::try_from(index).expect("tier index fits in i32"),
            );
            submit_preview_replan(
                ui,
                render_ctx,
                preview_state,
                solid_last_solved,
                &st,
                BTreeSet::new(),
                false,
            );
            // Tiers that followed the removed one keep their angles but follow nothing now:
            // the session says which, and the toast repeats it.
            let freed = take_cleared_relations_sentence(&mut st);
            drop(st);
            let mut message = removed.toast_text();
            if let Some(freed) = freed {
                message.push_str(". ");
                message.push_str(&freed);
            }
            show_toast(ui, &message, MessageKind::Info);
        }
        Err(error @ RemoveTierError::HasDependants { .. }) if !cascade => {
            let confirmation = RemoveConfirmation::capture(ui, &st, Some(index));
            drop(st);
            let state = Rc::clone(state);
            let render_ctx = Arc::clone(render_ctx);
            let preview_state = Arc::clone(preview_state);
            let solid_last_solved = Arc::clone(solid_last_solved);
            ask_write_confirm(
                ui,
                REMOVE_ANYWAY_TITLE,
                error.to_string(),
                "Remove Anyway",
                None,
                move |ui| {
                    if !confirmation.allows(ui, &state, Some(index)) {
                        return;
                    }
                    remove_tier_now(
                        ui,
                        &state,
                        &render_ctx,
                        &preview_state,
                        &solid_last_solved,
                        index,
                        true,
                    );
                },
            );
        }
        Err(error) => {
            drop(st);
            show_toast(ui, &error.to_string(), MessageKind::Error);
        }
    }
}

/// A row's "Duplicate" button and Ctrl+D. Inserts a copy of the tier, with a counted name, right
/// after its source, as one `Edit::AddTier`: cut order matters, so it is not appended. The
/// selection moves to the copy. The copy's `imported_meet` is always cleared, since the copy is a
/// new row and no `.asc` `G` field speaks for it.
pub(in crate::gui::editor) fn setup_duplicate_tier_callback(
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
    ui.global::<EditorModel>()
        .on_duplicate_tier(move |index: i32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let Ok(position) = usize::try_from(index) else {
                return;
            };
            let concave = concave_at(&state.borrow(), index);
            if let Some(concave_index) = concave {
                duplicate_concave_now(
                    &ui,
                    &Services {
                        state: &state,
                        render_ctx: &render_ctx,
                        preview_state: &preview_state,
                        solid_last_solved: &solid_last_solved,
                    },
                    concave_index,
                );
                return;
            }
            let index = position;
            let mut st = state.borrow_mut();
            // The copy's counted `" (N)"` name, cleared `imported_meet` and insertion
            // right after the source all live in `EditorSession::duplicate_tier`
            // (shared with the web app's tier table).
            match st.duplicate_tier(index) {
                Ok(None) => {}
                Ok(Some(duplicated)) => {
                    let new_index = duplicated.new_index;
                    // `AddTier` changes the tier count -- same full-solve fallback
                    // `setup_save_tier_callback`'s own `AddTier` path uses.
                    refresh_editor_panel_stale(&ui, &render_ctx, &st, &BTreeSet::from([new_index]));
                    submit_preview_replan(
                        &ui,
                        &render_ctx,
                        &preview_state,
                        &solid_last_solved,
                        &st,
                        BTreeSet::from([new_index]),
                        false,
                    );
                    drop(st);
                    ui.global::<EditorModel>().set_selected_tier_index(
                        i32::try_from(new_index).expect("tier index fits in i32"),
                    );
                    // Names the change instead of leaving a
                    // mis-clicked Duplicate indistinguishable from a no-op.
                    show_toast(
                        &ui,
                        &format!(
                            "Duplicated {} as {}",
                            duplicated.source_label, duplicated.duplicate_label
                        ),
                        MessageKind::Info,
                    );
                }
                Err(e) => show_toast(&ui, &e.to_string(), MessageKind::Error),
            }
        });
}

/// The tier-list row's "Detach"/"Reattach" toggle: applies
/// `Design::detach_all_in_tier`/`Design::reattach_all_in_tier` through
/// `EditorState::apply`, flipping [`EditorTierItem::is_detached`](crate::EditorTierItem)
/// so one button serves both directions. An explicit, visible escape hatch: a
/// symmetric tier's occurrences stay linked (an edit moves the whole orbit) until the
/// user clicks this, and detaching never happens as a side effect of any other action.
pub(super) fn setup_toggle_detach_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let state_toggle = Rc::clone(state);
    let render_ctx_toggle = Arc::clone(render_ctx);
    let preview_state_toggle = Arc::clone(preview_state);
    let solid_last_solved_toggle = Arc::clone(solid_last_solved);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_toggle_detach(move |index: i32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let Ok(index) = usize::try_from(index) else {
                return;
            };
            let mut st = state_toggle.borrow_mut();
            match st.toggle_detach(index) {
                Ok(None) => {}
                Ok(Some(toggled)) => {
                    refresh_editor_panel_stale(
                        &ui,
                        &render_ctx_toggle,
                        &st,
                        &BTreeSet::from([index]),
                    );
                    submit_preview_replan(
                        &ui,
                        &render_ctx_toggle,
                        &preview_state_toggle,
                        &solid_last_solved_toggle,
                        &st,
                        BTreeSet::from([index]),
                        false,
                    );
                    // Names the change and which way it went -- `toggled.detached` is
                    // whatever the apply just left the tier as, so `true` means "just
                    // detached," `false` means "just reattached."
                    drop(st);
                    if !toggled.label.is_empty() {
                        let verb = if toggled.detached {
                            "Detached"
                        } else {
                            "Reattached"
                        };
                        show_toast(&ui, &format!("{verb} {}", toggled.label), MessageKind::Info);
                    }
                }
                Err(e) => show_toast(&ui, &e.to_string(), MessageKind::Error),
            }
        });
}

/// Row reorder (`Alt+Up`/`Alt+Down` and the tier list's move buttons): moves the tier at `index`
/// to `index + direction` as one `Edit::MoveTier`, a single undo step. `MoveTier` renumbers every
/// tier between the two positions, so this forces a full re-solve rather than a `dirty` set.
pub(super) fn setup_move_tier_callback(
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
    ui.global::<EditorModel>()
        .on_move_tier(move |index: i32, direction: i32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let Ok(position) = usize::try_from(index) else {
                return;
            };
            let concave = concave_at(&state.borrow(), index);
            if let Some(concave_index) = concave {
                move_concave_now(
                    &ui,
                    &Services {
                        state: &state,
                        render_ctx: &render_ctx,
                        preview_state: &preview_state,
                        solid_last_solved: &solid_last_solved,
                    },
                    concave_index,
                    direction,
                );
                return;
            }
            let index = position;
            let mut st = state.borrow_mut();
            // The end-of-list guard and the single `Edit::MoveTier` live in
            // `EditorSession::move_tier` (shared with the web app's tier table).
            match st.move_tier(index, direction) {
                Ok(None) => {}
                Ok(Some(moved)) => {
                    let target = moved.target;
                    // A move can shift index-wheel alignment for every tier between
                    // the old and new position, not tracked precisely here -- same
                    // "blast radius unknown" treatment as Undo/Redo.
                    refresh_editor_panel_stale(
                        &ui,
                        &render_ctx,
                        &st,
                        &(0..st.design.tiers.len()).collect(),
                    );
                    submit_preview_replan(
                        &ui,
                        &render_ctx,
                        &preview_state,
                        &solid_last_solved,
                        &st,
                        BTreeSet::new(),
                        true,
                    );
                    drop(st);
                    ui.global::<EditorModel>().set_selected_tier_index(
                        i32::try_from(target).expect("tier index fits in i32"),
                    );
                }
                Err(e) => show_toast(&ui, &e.to_string(), MessageKind::Error),
            }
        });
}

/// The tier table's "Complete orbit" action, shown on a row whose
/// [`EditorTierItem::orbit_incomplete`](crate::EditorTierItem) is set. Expands every incomplete
/// orbit unit of the tier to its full symmetric membership, all of them in one undo step
/// (`EditorSession::complete_orbit`).
pub(super) fn setup_complete_orbit_callback(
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
    ui.global::<EditorModel>()
        .on_complete_orbit(move |index: i32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let Ok(index) = usize::try_from(index) else {
                return;
            };
            let mut st = state.borrow_mut();
            // A symmetry order that does not divide the gear puts the added facets between
            // the teeth of the index wheel; the sentence follows the edit.
            let step_warning = st.orbit_step_warning();
            match st.complete_orbit(index) {
                Ok(None) => {}
                Ok(Some(_)) => {
                    if let Some(sentence) = step_warning {
                        show_toast(&ui, sentence, MessageKind::Warning);
                    }
                    refresh_editor_panel_stale(&ui, &render_ctx, &st, &BTreeSet::from([index]));
                    submit_preview_replan(
                        &ui,
                        &render_ctx,
                        &preview_state,
                        &solid_last_solved,
                        &st,
                        BTreeSet::from([index]),
                        false,
                    );
                }
                Err(e) => show_toast(&ui, &e.to_string(), MessageKind::Error),
            }
        });
}

/// The tier table header's "Clear" action on its "N selected" indicator: empties
/// [`EditorState::multi_selected`] without touching `Design`, matching
/// [`setup_solid_selected_tier_changed_callback`]'s own clearing path.
pub(super) fn setup_clear_multi_select_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
) {
    let state = Rc::clone(state);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_clear_multi_select(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        {
            let mut st = state.borrow_mut();
            if st.multi_selected.is_empty() {
                return;
            }
            st.multi_selected.clear();
        }
        push_multi_selection(&ui, &state);
    });
}

/// The tier table header's "Delete" action on its "N selected" indicator. Removes every
/// multi-selected tier in one undo step (`EditorSession::remove_multi_selected_with`).
pub(super) fn setup_remove_multi_selected_callback(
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
    ui.global::<EditorModel>()
        .on_remove_multi_selected(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            remove_multi_selected_now(
                &ui,
                &state,
                &render_ctx,
                &preview_state,
                &solid_last_solved,
                false,
            );
        });
}

/// Removes every multi-selected tier (clearing the references of tiers outside the
/// selection when `cascade`) and refreshes the panel and the preview. A removal refused
/// because unselected tiers still meet a selected one by name asks "Remove anyway?" and,
/// once accepted, repeats itself with `cascade` set.
fn remove_multi_selected_now(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    cascade: bool,
) {
    let mut st = state.borrow_mut();
    match st.remove_multi_selected_with(cascade) {
        Ok(None) => {}
        Ok(Some(removed)) => {
            // Tier count changed -- the length check falls back to a full solve
            // regardless of `dirty`.
            refresh_editor_panel_stale(ui, render_ctx, &st, &BTreeSet::new());
            submit_preview_replan(
                ui,
                render_ctx,
                preview_state,
                solid_last_solved,
                &st,
                BTreeSet::new(),
                false,
            );
            drop(st);
            ui.global::<EditorModel>().set_selected_tier_index(-1);
            bump_form_reset_pulse(ui);
            show_toast(ui, &removed.sentence(), MessageKind::Info);
        }
        Err(error @ RemoveTierError::HasDependants { .. }) if !cascade => {
            let confirmation = RemoveConfirmation::capture(ui, &st, None);
            drop(st);
            let state = Rc::clone(state);
            let render_ctx = Arc::clone(render_ctx);
            let preview_state = Arc::clone(preview_state);
            let solid_last_solved = Arc::clone(solid_last_solved);
            ask_write_confirm(
                ui,
                REMOVE_ANYWAY_TITLE,
                error.to_string(),
                "Remove Anyway",
                None,
                move |ui| {
                    if !confirmation.allows(ui, &state, None) {
                        return;
                    }
                    remove_multi_selected_now(
                        ui,
                        &state,
                        &render_ctx,
                        &preview_state,
                        &solid_last_solved,
                        true,
                    );
                },
            );
        }
        Err(error) => {
            drop(st);
            show_toast(ui, &error.to_string(), MessageKind::Error);
        }
    }
}
