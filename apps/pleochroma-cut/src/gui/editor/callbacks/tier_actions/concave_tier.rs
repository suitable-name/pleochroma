//! Concave (tool-cut) tiers in the tier table and the inspector.
//!
//! Covers the concave form's Save/Add, the "+ Add Concave Tier" entry, the form's read-back
//! at full precision, and the row actions (duplicate, remove, move) a concave row shares
//! with a flat one.
//!
//! A concave row's `EditorTierItem.index` is its table POSITION: the flat tiers come
//! first, so concave tier `c` sits at `design.tiers.len() + c` (see
//! `state::row_format::tier_items_from_rows`). Every callback here that takes an
//! `index` therefore takes a position and maps it back with [`concave_at`]; the flat
//! callbacks in [`super::tier_crud`] call the `*_now` functions below for a position
//! that names a concave tier and carry on as before for any other.

use crate::gui::messages::MessageKind;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma_editor::loading::{
    ConcaveTierFormFields, concave_form_gap, concave_tier_form_fields, concave_tool_picture,
    parse_concave_tier_form, tier_form_error_field,
};
use slint::ComponentHandle;

use super::{
    misc::adjust_selection_after_remove,
    tier_form::{clear_tier_form_error, report_tier_form_error},
};
use crate::{
    ConcaveFormData, ConcaveFormGap, ConcaveToolPicture, EditorModel, MainWindow, TierDraft,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            guide,
            state::{EditorState, concave_tier_index},
            view::{SolidLastSolved, refresh_editor_panel_stale, submit_preview_replan},
        },
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
};

/// The concave tier the table position `position` names in `st`'s design, or `None`
/// for a flat position (or one beyond the table).
#[must_use]
pub(super) fn concave_at(st: &EditorState, position: i32) -> Option<usize> {
    concave_tier_index(
        st.design.tiers.len(),
        st.design.concave_tiers.len(),
        position,
    )
}

/// The form's fields from the Slint struct the inspector passes.
fn fields_from_data(data: &ConcaveFormData) -> ConcaveTierFormFields {
    ConcaveTierFormFields {
        name: data.name.to_string(),
        angle_deg: data.angle_deg.to_string(),
        indices: data.indices.to_string(),
        instructions: data.instructions.to_string(),
        tool: data.tool.to_string(),
        tool_azimuth_deg: data.tool_azimuth_deg.to_string(),
        x: data.x.to_string(),
        y: data.y.to_string(),
        z: data.z.to_string(),
        diameter_ratio: data.diameter_ratio.to_string(),
        tool_angle_deg: data.tool_angle_deg.to_string(),
        reciprocating: data.reciprocating,
    }
}

/// The fields as the Slint struct the inspector seeds its draft from.
fn data_from_fields(fields: ConcaveTierFormFields) -> ConcaveFormData {
    ConcaveFormData {
        name: fields.name.into(),
        angle_deg: fields.angle_deg.into(),
        indices: fields.indices.into(),
        instructions: fields.instructions.into(),
        tool: fields.tool.into(),
        tool_azimuth_deg: fields.tool_azimuth_deg.into(),
        x: fields.x.into(),
        y: fields.y.into(),
        z: fields.z.into(),
        diameter_ratio: fields.diameter_ratio.into(),
        tool_angle_deg: fields.tool_angle_deg.into(),
        reciprocating: fields.reciprocating,
    }
}

/// Wires the three concave callbacks. They are registered from
/// [`super::tier_form::setup_save_tier_callback`], the one call site that already has every
/// argument they need.
pub(super) fn setup_concave_tier_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    // 'Concave Tier': one start for every way in, see `EditorModel.begin_new_tier`.
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_add_concave_tier(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        ui.global::<EditorModel>().invoke_begin_new_tier(true);
    });

    // The picture of the concave form: a pure function of the draft and the gear, so a binding
    // that calls it follows its arguments alone.
    ui.global::<TierDraft>().on_concave_tool_picture(|data, teeth| {
        let picture = concave_tool_picture(
            &fields_from_data(&data),
            pleochroma::cast::f32_to_i32(teeth.round()),
        );
        ConcaveToolPicture {
            side_stone: picture.side_stone.into(),
            side_tool: picture.side_tool.into(),
            face_tool: picture.face_tool.into(),
            note: picture.note.into(),
        }
    });

    // What the parser would refuse first, asked the same way: a pure function of the draft and
    // the gear.
    ui.global::<TierDraft>().on_concave_form_gap(|data, teeth| {
        concave_form_gap(
            &fields_from_data(&data),
            pleochroma::cast::f32_to_i32(teeth.round()),
        )
        .map_or_default(|gap| ConcaveFormGap {
            field: gap.field.as_str().into(),
            blank: gap.blank,
            text: gap.message.into(),
        })
    });

    // A concave tier read back at full precision, for the inspector's draft. `try_borrow`
    // because this runs from a Slint function body, which a callback already holding the
    // state could in principle interleave with; an unavailable state reads as a blank form
    // rather than a panic.
    let state_data = Rc::clone(state);
    ui.global::<EditorModel>()
        .on_concave_form_data(move |position: i32| {
            let Ok(st) = state_data.try_borrow() else {
                return ConcaveFormData::default();
            };
            concave_at(&st, position)
                .and_then(|index| st.design.concave_tiers.get(index))
                .map(concave_tier_form_fields)
                .map_or_default(data_from_fields)
        });

    let state_save = Rc::clone(state);
    let render_ctx_save = Arc::clone(render_ctx);
    let preview_state_save = Arc::clone(preview_state);
    let solid_last_solved_save = Arc::clone(solid_last_solved);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_save_concave_tier(move |position: i32, data: ConcaveFormData| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !super::tier_form::allow_tier_form_commit(&ui, &state_save, position) {
                return;
            }
            save_concave_tier(
                &ui,
                &Services {
                    state: &state_save,
                    render_ctx: &render_ctx_save,
                    preview_state: &preview_state_save,
                    solid_last_solved: &solid_last_solved_save,
                },
                position,
                &data,
            );
        });
}

/// The shared handles every concave edit refreshes the UI through, bundled so the
/// `*_now` functions below stay under clippy's argument-count lint.
pub(super) struct Services<'a> {
    pub(super) state: &'a Rc<RefCell<EditorState>>,
    pub(super) render_ctx: &'a Arc<Mutex<RenderContext>>,
    pub(super) preview_state: &'a Arc<SolidPreviewState>,
    pub(super) solid_last_solved: &'a SolidLastSolved,
}

/// The tail every concave edit shares: refresh the tier table and panel without
/// solving, and replan the solid preview in full (a concave edit changes the stone but
/// not the flat solve, so no tier is "dirty", and the planner must rebuild the tools).
fn refresh_after_concave_edit(ui: &MainWindow, services: &Services<'_>, st: &EditorState) {
    refresh_editor_panel_stale(ui, services.render_ctx, st, &BTreeSet::new());
    guide::check_progress(ui, st);
    submit_preview_replan(
        ui,
        services.render_ctx,
        services.preview_state,
        services.solid_last_solved,
        st,
        BTreeSet::new(),
        true,
    );
}

/// The concave form's Save/Add: parses the draft with [`parse_concave_tier_form`] (every
/// error names its field as the form shows it, and carries the key that gets the red
/// border), then applies one `Edit::AddConcaveTier` (`position` -1) or
/// `Edit::ModifyConcaveTier` through the editor's own `concave_tier_save_edit`, so the
/// desktop and the web app save a concave tier identically.
fn save_concave_tier(
    ui: &MainWindow,
    services: &Services<'_>,
    position: i32,
    data: &ConcaveFormData,
) {
    let mut st = services.state.borrow_mut();
    let existing = if position < 0 {
        None
    } else if let Some(index) = concave_at(&st, position) {
        Some(index)
    } else {
        drop(st);
        report_tier_form_error(
            ui,
            "The selected row is not a concave tier -- use the flat tier form for it.",
            "",
        );
        return;
    };
    let tier = match parse_concave_tier_form(&fields_from_data(data), st.design.meta.gear_teeth) {
        Ok(tier) => tier,
        Err(error) => {
            drop(st);
            report_tier_form_error(ui, &error.message, error.field.as_str());
            return;
        }
    };
    if let Some(clash) =
        pleochroma_editor::tier_save::concave_name_clash(&st.design, existing, &tier.name)
    {
        drop(st);
        report_tier_form_error(ui, &clash.message, clash.field.as_str());
        return;
    }
    let Some(edit) =
        pleochroma_editor::tier_save::concave_tier_save_edit(&st.design, existing, tier)
    else {
        // The form describes the tier as it is: no edit, no undo step.
        drop(st);
        clear_tier_form_error(ui);
        return;
    };
    match st.apply(edit) {
        Ok(()) => {
            clear_tier_form_error(ui);
            refresh_after_concave_edit(ui, services, &st);
            if existing.is_none() {
                // Appended at the end of the concave rows, so its position is the last one.
                let position = st.design.tiers.len() + st.design.concave_tiers.len() - 1;
                let name = st
                    .design
                    .concave_tiers
                    .last()
                    .map_or_default(|tier| tier.name.clone());
                drop(st);
                ui.global::<EditorModel>()
                    .set_selected_tier_index(i32::try_from(position).unwrap_or(-1));
                let label = if name.is_empty() {
                    "concave tier".to_owned()
                } else {
                    format!("concave tier {name}")
                };
                show_toast(ui, &format!("Added {label}"), MessageKind::Info);
            }
        }
        Err(error) => {
            drop(st);
            let message = error.to_string();
            report_tier_form_error(ui, &message, tier_form_error_field(&message));
        }
    }
}

/// Duplicate for concave tier `index` (a position in `design.concave_tiers`): a copy right
/// after it, selected.
pub(super) fn duplicate_concave_now(ui: &MainWindow, services: &Services<'_>, index: usize) {
    let mut st = services.state.borrow_mut();
    match st.duplicate_concave_tier(index) {
        Ok(None) => {}
        Ok(Some(duplicated)) => {
            refresh_after_concave_edit(ui, services, &st);
            let position = st.design.tiers.len() + duplicated.new_index;
            drop(st);
            ui.global::<EditorModel>()
                .set_selected_tier_index(i32::try_from(position).unwrap_or(-1));
            show_toast(
                ui,
                &format!(
                    "Duplicated {} as {}",
                    duplicated.source_label, duplicated.duplicate_label
                ),
                MessageKind::Info,
            );
        }
        Err(error) => {
            drop(st);
            show_toast(ui, &error.to_string(), MessageKind::Error);
        }
    }
}

/// Remove for concave tier `index`; `position` is the table position the selection is
/// shifted from (see [`adjust_selection_after_remove`]). Nothing can meet a concave tier
/// by name, so there is no "remove anyway" question.
pub(super) fn remove_concave_now(
    ui: &MainWindow,
    services: &Services<'_>,
    index: usize,
    position: i32,
) {
    let mut st = services.state.borrow_mut();
    match st.remove_concave_tier(index) {
        Ok(None) => {}
        Ok(Some(removed)) => {
            refresh_after_concave_edit(ui, services, &st);
            adjust_selection_after_remove(ui, position);
            drop(st);
            show_toast(ui, &removed.toast_text(), MessageKind::Info);
        }
        Err(error) => {
            drop(st);
            show_toast(ui, &error.to_string(), MessageKind::Error);
        }
    }
}

/// Reorder concave tier `index` one place (`direction` < 0 up, else down) within the
/// concave rows -- the cutting order inside a section's concave group -- and select it
/// at its new position. A flat row never swaps with a concave one: they are two lists.
pub(super) fn move_concave_now(
    ui: &MainWindow,
    services: &Services<'_>,
    index: usize,
    direction: i32,
) {
    let mut st = services.state.borrow_mut();
    match st.move_concave_tier(index, direction) {
        Ok(None) => {}
        Ok(Some(moved)) => {
            refresh_after_concave_edit(ui, services, &st);
            let position = st.design.tiers.len() + moved.target;
            drop(st);
            ui.global::<EditorModel>()
                .set_selected_tier_index(i32::try_from(position).unwrap_or(-1));
        }
        Err(error) => {
            drop(st);
            show_toast(ui, &error.to_string(), MessageKind::Error);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::RefCell,
        rc::Rc,
        sync::{Arc, Mutex},
    };

    use pleochroma_editor::loading::{ConcaveTierFormFields, concave_tool_picture};
    use slint::ComponentHandle;

    use super::{data_from_fields, setup_concave_tier_callbacks};
    use crate::{
        EditorModel, MainWindow, TierDraft,
        bridge::render_thread::RenderContext,
        gui::{
            editor::state::EditorState,
            solid_preview::preview_state::{PreviewFrame, PreviewSink, SolidPreviewState},
        },
    };

    struct NullSink;

    impl PreviewSink for NullSink {
        fn apply(&self, _frame: PreviewFrame) {}
    }

    /// The window with the concave callbacks wired, and the editor state behind them.
    fn wired() -> (MainWindow, Rc<RefCell<EditorState>>) {
        let ui = MainWindow::new().expect("the window is built");
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        setup_concave_tier_callbacks(
            &ui,
            &state,
            &Arc::new(Mutex::new(RenderContext::default())),
            &SolidPreviewState::new(Arc::new(NullSink)),
            &Arc::new(Mutex::new(None)),
        );
        crate::gui::commands::install_navigation(&ui);
        (ui, state)
    }

    #[test]
    fn each_start_command_raises_the_one_start() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (ui, _state) = wired();
            let model = ui.global::<EditorModel>();
            model.set_selected_tier_index(2);
            model.set_inspector_tab(2);
            model.set_inspector_collapsed(true);

            model.invoke_add_concave_tier();

            assert_eq!(model.get_new_tier_pulse(), 1);
            assert!(model.get_new_tier_concave());
            assert_eq!(model.get_selected_tier_index(), -1);
            assert_eq!(model.get_inspector_tab(), 0);
            assert!(!model.get_inspector_collapsed());
            assert!(
                !model.get_inspector_concave_mode(),
                "the mode is written by the inspector, where the start happens"
            );
        });
    }

    #[test]
    fn the_gap_callback_is_the_shared_question() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (ui, state) = wired();
            let draft = ui.global::<TierDraft>();
            // Held for the whole test: a callback that reads the editor would panic.
            let _held = state.borrow_mut();
            let blank = ConcaveTierFormFields {
                tool: "CYL".into(),
                ..ConcaveTierFormFields::default()
            };
            let flat_edge = ConcaveTierFormFields {
                angle_deg: "90".into(),
                indices: "0".into(),
                diameter_ratio: "0.25".into(),
                ..blank.clone()
            };
            let complete = ConcaveTierFormFields {
                angle_deg: "-42".into(),
                ..flat_edge.clone()
            };

            let gap = draft.invoke_concave_form_gap(data_from_fields(blank), 96.0);
            assert_eq!(
                (gap.field.as_str(), gap.blank, gap.text.as_str()),
                ("angle", true, "Angle is required.")
            );
            let gap = draft.invoke_concave_form_gap(data_from_fields(flat_edge), 96.0);
            assert_eq!((gap.field.as_str(), gap.blank), ("angle", false));
            let gap = draft.invoke_concave_form_gap(data_from_fields(complete), 96.0);
            assert_eq!(
                (gap.field.as_str(), gap.blank, gap.text.as_str()),
                ("", false, "")
            );
        });
    }

    #[test]
    fn the_picture_callback_answers_from_its_arguments_alone() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (ui, state) = wired();
            let draft = ui.global::<TierDraft>();
            // Held for the whole test: a callback that reads the editor would panic.
            let _held = state.borrow_mut();
            for diameter in ["0.3", ""] {
                let fields = ConcaveTierFormFields {
                    tool: "SPH".into(),
                    angle_deg: "-42".into(),
                    diameter_ratio: diameter.into(),
                    ..ConcaveTierFormFields::default()
                };
                let expected = concave_tool_picture(&fields, 96);
                let got = draft.invoke_concave_tool_picture(data_from_fields(fields), 96.0);
                assert_eq!(got.side_stone.as_str(), expected.side_stone);
                assert_eq!(got.side_tool.as_str(), expected.side_tool);
                assert_eq!(got.face_tool.as_str(), expected.face_tool);
                assert_eq!(got.note.as_str(), expected.note);
            }
        });
    }
}
