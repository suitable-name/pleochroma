//! The design settings panel's gear-remap Apply/Confirm/Cancel flow.

use crate::gui::messages::MessageKind;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
};

use pleochroma_cut_core::{Design, Edit, RemapRounding};
use pleochroma_editor::material::{gear_option_labels, gear_segment_labels, parse_gear_teeth};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{
    EditorModel, GearRemapRow, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            state::{EditorState, PendingGearRemap, gear_remap_preview},
            view::{SolidLastSolved, refresh_editor_panel_stale, submit_preview_replan},
        },
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
};

crate::gui::window_local::window_local! {
    /// The design generation (`EditorState::generation`) when [`setup_gear_apply_callback`]
    /// built the pending remap's preview. [`setup_gear_remap_confirm_callback`] refuses a Confirm
    /// whose generation has moved on. Kept beside `PendingGearRemap`, not inside it, and cleared
    /// whenever nothing is pending.
    static PENDING_GEAR_REMAP_GENERATION: Option<u64>, holds: |_| false;
}

/// What a pick of a gear would do to the design.
enum GearProposal {
    /// The design has this gear already.
    SameGear,
    /// The change cannot be made, and why.
    Refused(String),
    /// The change to confirm, with the rows of its preview.
    Remap(PendingGearRemap, Vec<GearRemapRow>),
}

/// What a change of `design` to `to_gear` teeth would do, found without changing it.
fn gear_proposal(design: &Design, to_gear: i32) -> GearProposal {
    let from_gear = design.meta.gear_teeth;
    if to_gear == from_gear {
        return GearProposal::SameGear;
    }
    let rounding = RemapRounding::Nearest;
    // A gear the edit refuses (above the file format's limit, say) is refused here with the
    // edit's own message, before a preview is built for a change that cannot apply.
    if let Some(message) = super::materials_symmetry::edit_refusal(
        design,
        Edit::Batch(vec![
            Edit::RemapIndices {
                from_gear,
                to_gear,
                rounding,
            },
            Edit::SetSchedule {
                gear_teeth: to_gear,
                symmetry_order: design.meta.symmetry_order,
                mirror: design.meta.mirror,
            },
        ]),
    ) {
        return GearProposal::Refused(message);
    }
    match gear_remap_preview(design, from_gear, to_gear, rounding) {
        Ok(rows) => GearProposal::Remap(
            PendingGearRemap {
                from_gear,
                to_gear,
                symmetry_order: design.meta.symmetry_order,
                mirror: design.meta.mirror,
                rounding,
            },
            rows,
        ),
        Err(message) => GearProposal::Refused(message),
    }
}

/// A Slint string list.
fn label_model(labels: Vec<String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        labels.into_iter().map(SharedString::from).collect::<Vec<_>>(),
    ))
}

/// A pick in the Index gear segments of the Design sheet, or Change Gear... beside a typed tooth
/// count: builds the preview of the remap ([`gear_proposal`]) and opens the dialog. It answers
/// `true` when the dialog opened. Applies nothing itself; a pick of the present gear only says
/// so. See [`setup_gear_remap_confirm_callback`] and [`setup_gear_remap_cancel_callback`] for
/// how the dialog closes.
///
/// The gear lists of the sheet and the New Design form are set here too, once.
pub(in crate::gui::editor) fn setup_gear_apply_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
) {
    let state_apply = Rc::clone(state);
    let ui_weak = ui.as_weak();
    let model = ui.global::<EditorModel>();
    model.set_gear_options(label_model(gear_option_labels()));
    model.set_gear_segments(label_model(gear_segment_labels()));
    ui.global::<EditorModel>()
        .on_gear_apply(move |teeth: SharedString| -> bool {
            let Some(ui) = ui_weak.upgrade() else {
                return false;
            };
            let to_gear = match parse_gear_teeth(&teeth) {
                Ok(t) => t,
                Err(e) => {
                    show_toast(&ui, &e, MessageKind::Error);
                    return false;
                }
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return false;
            }
            let mut st = state_apply.borrow_mut();
            let (pending, rows) = match gear_proposal(&st.design, to_gear) {
                GearProposal::SameGear => {
                    drop(st);
                    show_toast(&ui, "Already using this gear.", MessageKind::Info);
                    return false;
                }
                GearProposal::Refused(message) => {
                    drop(st);
                    show_toast(&ui, &message, MessageKind::Error);
                    return false;
                }
                GearProposal::Remap(pending, rows) => (pending, rows),
            };
            let from_gear = pending.from_gear;
            st.pending_gear_remap = Some(pending);
            // Records the generation the preview was built against; see
            // `PENDING_GEAR_REMAP_GENERATION`.
            PENDING_GEAR_REMAP_GENERATION.set(Some(st.generation.load(Ordering::Relaxed)));
            drop(st);
            set_remap_preview(&ui, rows, from_gear, to_gear);
            ui.global::<EditorModel>().set_gear_remap_open(true);
            true
        });

    // `EditorModel.gear_remap_set_rounding` (`ui/models/editor.slint`) is registered beside
    // `on_gear_apply`, which shares its preview code. It stores the chosen rounding in
    // `PendingGearRemap` and recomputes the same dry-run preview, so the preview rows show
    // what Confirm will actually do.
    let state_rounding = Rc::clone(state);
    let ui_weak_rounding = ui.as_weak();
    ui.global::<EditorModel>()
        .on_gear_remap_set_rounding(move |rounding_index: i32| {
            let Some(ui) = ui_weak_rounding.upgrade() else {
                return;
            };
            let rounding = match rounding_index {
                1 => RemapRounding::Floor,
                2 => RemapRounding::Ceil,
                _ => RemapRounding::Nearest,
            };
            let mut st = state_rounding.borrow_mut();
            let (from_gear, to_gear) = {
                let Some(pending) = st.pending_gear_remap.as_mut() else {
                    // Defensive only: the rounding selector only shows while a remap
                    // is pending, same as Confirm's own no-op guard.
                    return;
                };
                pending.rounding = rounding;
                (pending.from_gear, pending.to_gear)
            };
            let preview = gear_remap_preview(&st.design, from_gear, to_gear, rounding);
            drop(st);
            match preview {
                Ok(rows) => set_remap_preview(&ui, rows, from_gear, to_gear),
                Err(message) => show_toast(&ui, &message, MessageKind::Error),
            }
        });
}

/// Hands the dialog its preview rows, the two gear tooth counts and how many rows fall between
/// two teeth of the new gear (the legend under the table).
fn set_remap_preview(ui: &MainWindow, rows: Vec<GearRemapRow>, from_gear: i32, to_gear: i32) {
    let rounded = rows.iter().filter(|row| row.non_integral).count();
    let editor = ui.global::<EditorModel>();
    editor.set_gear_remap_from_gear(from_gear);
    editor.set_gear_remap_to_gear(to_gear);
    editor.set_gear_remap_rounded_count(i32::try_from(rounded).unwrap_or(i32::MAX));
    editor.set_gear_remap_rows(ModelRc::new(VecModel::from(rows)));
}

/// The dialog's Confirm Remap: commits [`EditorState::pending_gear_remap`] as one undoable
/// `History` step, an [`Edit::Batch`] of [`Edit::RemapIndices`] then [`Edit::SetSchedule`]. Two
/// separate steps would let a single Undo leave the indices remapped for the new gear while the
/// schedule still named the old one. With nothing pending it only closes the dialog, which is
/// defensive: the button shows only while a remap is pending. The button is drawn by
/// `ui/components/editor_gear_remap_dialog.slint`.
pub(in crate::gui::editor) fn setup_gear_remap_confirm_callback(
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
    ui.global::<EditorModel>().on_gear_remap_confirm(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        if !crate::gui::editor::drain_pending_edits(&ui) {
            return;
        }
        let mut st = state.borrow_mut();
        let Some(pending) = st.pending_gear_remap.take() else {
            ui.global::<EditorModel>().set_gear_remap_open(false);
            return;
        };
        // Refuses a Confirm whose preview no longer describes the live design: an edit, an
        // Undo or another Apply landed while the panel was open, so the pending gears may no
        // longer match what the batch will do.
        let started_generation = PENDING_GEAR_REMAP_GENERATION.take();
        if started_generation.is_some_and(|g| g != st.generation.load(Ordering::Relaxed)) {
            ui.global::<EditorModel>().set_gear_remap_open(false);
            show_toast(
                &ui,
                "The design changed while the gear change was open, so this preview no \
                 longer matches it. Pick the gear again to remap against the current \
                 design.",
                MessageKind::Warning,
            );
            return;
        }
        let batch_result = st.apply(Edit::Batch(vec![
            Edit::RemapIndices {
                from_gear: pending.from_gear,
                to_gear: pending.to_gear,
                rounding: pending.rounding,
            },
            Edit::SetSchedule {
                gear_teeth: pending.to_gear,
                symmetry_order: pending.symmetry_order,
                mirror: pending.mirror,
            },
        ]));
        ui.global::<EditorModel>().set_gear_remap_open(false);
        match batch_result {
            Ok(()) => {
                // A gear remap rewrites every tier's index-wheel position -- force a
                // full solve rather than guessing a `dirty` set, and trust no cached
                // mast either.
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
            }
            Err(e) => show_toast(&ui, &e.to_string(), MessageKind::Error),
        }
    });
}

/// The dialog's Cancel: drops the pending remap. The design and the gear segments never
/// changed. The button is drawn by `ui/components/editor_gear_remap_dialog.slint`.
pub(in crate::gui::editor) fn setup_gear_remap_cancel_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
) {
    let state = Rc::clone(state);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_gear_remap_cancel(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        state.borrow_mut().pending_gear_remap = None;
        // Clears the recorded generation together with the pending remap.
        PENDING_GEAR_REMAP_GENERATION.set(None);
        ui.global::<EditorModel>().set_gear_remap_open(false);
    });
}

#[cfg(test)]
mod tests;
