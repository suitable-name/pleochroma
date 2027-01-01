//! The editor panel refresh from a solve.
//!
//! [`refresh_editor_panel`] and [`refresh_editor_panel_from_solve_with`] derive every panel
//! field from one solve result. [`super::panel_stale`] is the counterpart that does not solve.

use super::{
    design_label::design_label,
    inspector::refresh_design_settings,
    solved_panel::PanelLook,
    panel_stale::refresh_deep_solve_availability,
    preform_push::{push_preform_shape, push_preform_y_offset, sync_preform_edit_epoch},
    solved_fields::SolvedFields,
    state::{
        EditorState, ScratchGroup, ScratchGroups, push_rows, tier_items_from_result,
        tier_items_from_solved_with_warnings,
    },
    tier_rows::{RowMarks, push_marked_rows},
};
use crate::{
    AngleItem, EditorModel, EditorTierItem, MainWindow, SolverState, UndoRedoLabels,
    bridge::render_thread::RenderContext,
    gui::editor::{auto_solve, callbacks::adoption_notice, verdict},
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{Design, DesignSolveError, ManufacturabilityWarning};
// The `_from_solved` text helpers are re-exported here and through `view` for the tests.
#[cfg(test)]
pub(in crate::gui::editor) use pleochroma_editor::view_model::yield_report::{
    girdle_and_ratio_texts_from_solved, preform_mm_texts_from_solved, proportions_texts_from_solved,
};
use pleochroma_editor::{
    cut_sheet::SheetMaterials,
    view_model::{
        rows::{manufacturability_warnings_counted, manufacturability_warnings_counted_with},
        solid_status::status_text_and_is_problem_from_result,
        yield_report::{ProportionVerdicts, yield_report_texts_from_result},
    },
};
use slint::{ComponentHandle, SharedString};
use std::sync::{Arc, Mutex};

/// Refreshes the editor's panels from `state`, solving `state.design` once. The shared viewport
/// is not touched.
///
/// Every other panel field is derived from that one solve result, so a refresh costs one solve.
/// The startup paint of the empty placeholder is the only caller. A user action with a design
/// goes through [`super::viewport::refresh_all`], and an edit that must not solve goes through
/// [`super::panel_stale::refresh_editor_panel_stale`].
///
/// Returns the solve result.
pub(in crate::gui::editor) fn refresh_editor_panel(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &EditorState,
) -> Option<Vec<SolvedTier>> {
    let solved_result = state.design.solve();
    // The placeholder has no tiers, so it has no findings.
    refresh_editor_panel_from_solve_with(ui, render_ctx, state, solved_result, Some(&[]))
}

/// [`refresh_editor_panel`] with the solve already done. `findings` are those of these masts,
/// or `None` when none are at hand. A caller on the window thread gives them for a design that
/// solves: without them the shared row builders would run the whole pass, whose checks build the
/// stone's solid, right there.
pub(in crate::gui::editor) fn refresh_editor_panel_from_solve_with(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &EditorState,
    solved_result: Result<Vec<SolvedTier>, DesignSolveError>,
    findings: Option<&[ManufacturabilityWarning]>,
) -> Option<Vec<SolvedTier>> {
    // Computed once per refresh. Each group below is gated on its own `ScratchGroup`.
    let delta = state.record_scratch_push();
    let n_d = refresh_design_settings(ui, render_ctx, state, delta);
    let solved = solved_result.as_ref().ok();

    // The rows come from the held result, failed or not: a failed solve is not repeated.
    let tiers = solved.map_or_else(
        || tier_items_from_result(&state.design, &solved_result, n_d),
        |solved| tier_items_from_solved_with_warnings(&state.design, solved, n_d, findings),
    );
    push_tier_list_and_undo_redo(ui, state, tiers);
    // The inspector form follows the design the list now shows: an adopt, retarget
    // apply, optimize apply or deep-solve pin changes the selected tier's values.
    super::panel_stale::sync_tier_form_with_design(ui, state);

    push_status(ui, state, &solved_result);

    let look = push_solve_dependent_panel_fields(
        ui,
        render_ctx,
        state,
        delta,
        &solved_result,
        n_d,
        findings,
    );
    if solved_result.is_ok() {
        auto_solve::note_panel(state.current_generation(), look, findings.is_some());
    } else {
        auto_solve::forget_panel();
    }

    ui.global::<EditorModel>()
        .set_design_label(design_label(state).into());

    refresh_deep_solve_availability(ui, state);
    super::panel_stale::refresh_optimize_availability(ui, state, solved.map(Vec::as_slice));
    solved_result.ok()
}

/// The status line of a solve. It does not depend on the look of the design, so after a change
/// of the look alone a panel that reads "solved" keeps it.
fn push_status(
    ui: &MainWindow,
    state: &EditorState,
    solved_result: &Result<Vec<SolvedTier>, DesignSolveError>,
) {
    let model = ui.global::<EditorModel>();
    // The model starts as "solved" with an empty strip, which has no line to keep.
    if solved_result.is_ok()
        && model.get_solve_state() == SolverState::Solved
        && !model.get_status_text().is_empty()
    {
        return;
    }
    #[cfg(feature = "ui-harness")]
    crate::harness_support::note_stone_measured();
    // Read from the held result: `Design::status` would solve the design again.
    let (status_text, is_problem) =
        status_text_and_is_problem_from_result(&state.design, solved_result);
    model.set_status_text(status_text.into());
    model.set_status_is_problem(is_problem);
    model.set_solve_state(if is_problem {
        SolverState::Failed
    } else {
        SolverState::Solved
    });
}

/// The warnings, preform, yield and solve-result pushes of
/// [`refresh_editor_panel_from_solve_with`]. Split out to stay under the function-length lint.
/// An `Err` in `solved_result` is a design that does not solve, and these fields show the
/// failed-solve text from it.
fn push_solve_dependent_panel_fields(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &EditorState,
    delta: ScratchGroups,
    solved_result: &Result<Vec<SolvedTier>, DesignSolveError>,
    n_d: f64,
    findings: Option<&[ManufacturabilityWarning]>,
) -> PanelLook {
    let solved = solved_result.as_ref().ok();
    push_manufacturability_and_preform_scratch(ui, state, delta, solved, findings);
    let look = push_yield(ui, render_ctx, state, solved_result);
    // Behind no gate, and after the preform's edit epoch: these are results, not form edits.
    // An Adopt's notice rides on this solve, whether it solved or not.
    match solved_result {
        Ok(solved) => {
            let fields = Arc::new(fields_of_the_solve(state, solved, n_d));
            verdict::on_solved(ui, &state.design, Some(solved), n_d);
            push_solved_fields(ui, &state.design, solved, &fields);
            auto_solve::file_solved_fields(state.current_generation(), fields);
        }
        Err(error) => push_unsolved_fields(ui, &state.design, &error.to_string(), n_d),
    }
    look
}

/// The fields of the solve `solved` at the index `n_d`: the measured ones of the same masts are
/// taken over, with the cutting rows made anew.
fn fields_of_the_solve(state: &EditorState, solved: &[SolvedTier], n_d: f64) -> SolvedFields {
    auto_solve::solved_fields_of_masts(state.current_generation())
        .filter(|held| held.n_d.to_bits() == n_d.to_bits())
        .map_or_else(
            || SolvedFields::of(&state.design, solved, n_d),
            |held| held.with_rows_of(&state.design, solved),
        )
}

/// The warnings and preform push half of [`push_solve_dependent_panel_fields`]. Split out to
/// stay under the function-length lint.
fn push_manufacturability_and_preform_scratch(
    ui: &MainWindow,
    state: &EditorState,
    delta: ScratchGroups,
    solved: Option<&Vec<SolvedTier>>,
    findings: Option<&[ManufacturabilityWarning]>,
) {
    // Kept as tagged pairs so each warning keeps its tier index.
    let (tagged_warnings, counts) = solved.map_or_else(
        || {
            #[cfg(feature = "ui-harness")]
            crate::harness_support::note_stone_measured();
            manufacturability_warnings_counted(&state.design, None)
        },
        |solved| manufacturability_warnings_counted_with(&state.design, solved, findings),
    );
    super::panel_stale::push_warning_counts(ui, counts);
    let warning_tiers: Vec<i32> = tagged_warnings
        .iter()
        .map(|(index, _)| pleochroma_editor::view_model::rows::log_row_index(*index))
        .collect();
    let warnings: Vec<SharedString> = tagged_warnings
        .into_iter()
        .map(|(_, text)| SharedString::from(text))
        .collect();
    push_rows(
        &ui.global::<EditorModel>().get_manufacturability_warnings(),
        warnings,
        |model| {
            ui.global::<EditorModel>()
                .set_manufacturability_warnings(model);
        },
    );
    push_rows(
        &ui.global::<EditorModel>()
            .get_manufacturability_warning_tiers(),
        warning_tiers,
        |model| {
            ui.global::<EditorModel>()
                .set_manufacturability_warning_tiers(model);
        },
    );

    sync_preform_edit_epoch(ui, state);
    if delta.changed(ScratchGroup::Preform) {
        push_preform_shape(ui, &state.design.preform);
    }
}

/// The yield push half of [`push_solve_dependent_panel_fields`]. Split out to stay under the
/// function-length lint.
///
/// `render_ctx` supplies the custom catalogue materials and their recorded specific gravities,
/// so a custom material's own refractive index and gravity reach the yield figures.
fn push_yield(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &EditorState,
    solved_result: &Result<Vec<SolvedTier>, DesignSolveError>,
) -> PanelLook {
    // The design's own yield values, then the read-only figures, which are always pushed.
    push_design_yield_texts(ui, state);
    let look = PanelLook::of(&RenderContext::lock(render_ctx));
    #[cfg(feature = "ui-harness")]
    if solved_result.is_ok() {
        crate::harness_support::note_stone_measured();
    }
    let (vol_yield_text, carat_text, sg_used_text, fit_text) = yield_report_texts_from_result(
        &state.design,
        solved_result,
        SheetMaterials {
            custom: &look.custom,
            specific_gravity: &look.custom_sg,
        },
    );
    ui.global::<EditorModel>()
        .set_volumetric_yield_text(vol_yield_text.into());
    ui.global::<EditorModel>()
        .set_carat_weight_text(carat_text.into());
    ui.global::<EditorModel>()
        .set_specific_gravity_used_text(sg_used_text.into());
    ui.global::<EditorModel>()
        .set_preform_fit_warning(fit_text.into());
    look
}

/// Assigns the five proportion verdict chips; `None` shows "nothing to judge".
fn push_proportion_verdicts(ui: &MainWindow, verdicts: Option<&ProportionVerdicts>) {
    let push = |level: i32,
                reason: &str,
                set_level: fn(&MainWindow, i32),
                set_reason: fn(&MainWindow, SharedString)| {
        set_level(ui, level);
        set_reason(ui, reason.into());
    };
    let (level, reason) = verdicts.map_or((-1, String::new()), |v| {
        (v.table_pct.level, v.table_pct.reason.clone())
    });
    push(
        level,
        &reason,
        |ui, v| {
            ui.global::<EditorModel>()
                .set_proportion_verdict_table_level(v);
        },
        |ui, v| {
            ui.global::<EditorModel>()
                .set_proportion_verdict_table_reason(v);
        },
    );
    let (level, reason) = verdicts.map_or((-1, String::new()), |v| {
        (v.crown_angle.level, v.crown_angle.reason.clone())
    });
    push(
        level,
        &reason,
        |ui, v| {
            ui.global::<EditorModel>()
                .set_proportion_verdict_crown_angle_level(v);
        },
        |ui, v| {
            ui.global::<EditorModel>()
                .set_proportion_verdict_crown_angle_reason(v);
        },
    );
    let (level, reason) = verdicts.map_or((-1, String::new()), |v| {
        (v.pavilion_angle.level, v.pavilion_angle.reason.clone())
    });
    push(
        level,
        &reason,
        |ui, v| {
            ui.global::<EditorModel>()
                .set_proportion_verdict_pavilion_angle_level(v);
        },
        |ui, v| {
            ui.global::<EditorModel>()
                .set_proportion_verdict_pavilion_angle_reason(v);
        },
    );
    let (level, reason) = verdicts.map_or((-1, String::new()), |v| {
        (v.total_depth_pct.level, v.total_depth_pct.reason.clone())
    });
    push(
        level,
        &reason,
        |ui, v| {
            ui.global::<EditorModel>()
                .set_proportion_verdict_total_depth_level(v);
        },
        |ui, v| {
            ui.global::<EditorModel>()
                .set_proportion_verdict_total_depth_reason(v);
        },
    );
    let (level, reason) = verdicts.map_or((-1, String::new()), |v| {
        (v.girdle_pct.level, v.girdle_pct.reason.clone())
    });
    push(
        level,
        &reason,
        |ui, v| {
            ui.global::<EditorModel>()
                .set_proportion_verdict_girdle_level(v);
        },
        |ui, v| {
            ui.global::<EditorModel>()
                .set_proportion_verdict_girdle_reason(v);
        },
    );
}

/// Pushes `tiers`, marked from `state`, into `EditorModel.tiers` with the selected tier's chips,
/// and refreshes the undo and redo state. Shared by [`refresh_editor_panel_from_solve_with`] and
/// [`super::panel_stale::push_stale_content`], which differ only in how `tiers` is built.
pub(super) fn push_tier_list_and_undo_redo(
    ui: &MainWindow,
    state: &EditorState,
    tiers: Vec<EditorTierItem>,
) {
    push_marked_rows(ui, &RowMarks::of(state), tiers);
    // Pushed from the state in hand. The `recompute_dirty` callback that `push_tiers` invokes
    // finds the state held and skips.
    ui.global::<EditorModel>().set_is_dirty(state.is_dirty());
    super::inspector::push_selected_tier_chips(ui, state);
    ui.global::<EditorModel>()
        .set_can_undo(state.history().can_undo());
    ui.global::<EditorModel>()
        .set_can_redo(state.history().can_redo());
    // A step with words of its own ("Open variant ...") keeps them in the hints.
    ui.global::<UndoRedoLabels>()
        .set_undo_label(state.undo_hint().into());
    ui.global::<UndoRedoLabels>()
        .set_redo_label(state.redo_hint().into());
    // Every solved, stale and finish-only refresh passes here.
    crate::gui::editor::design_moved::note(ui, state);
}

/// Pushes the five proportion texts (table, crown height, pavilion depth, total depth, length to
/// width).
fn set_proportion_texts(
    ui: &MainWindow,
    (table_pct, crown_height, pavilion_depth, total_depth, length_to_width): (
        String,
        String,
        String,
        String,
        String,
    ),
) {
    let model = ui.global::<EditorModel>();
    model.set_proportions_table_pct(table_pct.into());
    model.set_proportions_crown_height(crown_height.into());
    model.set_proportions_pavilion_depth(pavilion_depth.into());
    model.set_proportions_total_depth(total_depth.into());
    model.set_proportions_length_to_width(length_to_width.into());
}

/// Pushes the girdle thickness and the crown, pavilion and girdle ratio texts.
fn set_girdle_ratio_texts(
    ui: &MainWindow,
    (girdle_thickness, crown_to_width, pavilion_to_width, girdle_to_width): (
        String,
        String,
        String,
        String,
    ),
) {
    let model = ui.global::<EditorModel>();
    model.set_girdle_thickness_text(girdle_thickness.into());
    model.set_crown_to_width_text(crown_to_width.into());
    model.set_pavilion_to_width_text(pavilion_to_width.into());
    model.set_girdle_to_width_text(girdle_to_width.into());
}

/// Pushes the preform's half-width and depth in millimetres.
fn set_preform_mm_texts(
    ui: &MainWindow,
    (half_width_mm, depth_mm): (String, String),
) {
    let model = ui.global::<EditorModel>();
    model.set_preform_half_width_mm_text(half_width_mm.into());
    model.set_preform_depth_mm_text(depth_mm.into());
}

/// Assigns every solve-dependent field of one solve of `design`, as built in `fields`: the
/// proportion and girdle texts, the preform in millimetres and its offset, the facet count, the
/// cutting instructions and the verdict chips. It measures nothing.
///
/// The refresh after a change of the look, the background solve's completion and the
/// solid-preview frame of the budget fallback all call this, so a design shows the same numbers
/// whichever path solved it. Independent of the preform scratch delta: these are results, not
/// form edits.
pub(in crate::gui::editor) fn push_solved_fields(
    ui: &MainWindow,
    design: &Design,
    solved: &[SolvedTier],
    fields: &SolvedFields,
) {
    let readout = &fields.readout;
    set_proportion_texts(ui, readout.proportions.clone());
    set_girdle_ratio_texts(ui, readout.girdle_and_ratios.clone());
    set_preform_mm_texts(ui, readout.preform_mm.clone());
    push_preform_y_offset(ui, design.preform_y_offset, readout.mm_per_unit);
    ui.global::<EditorModel>()
        .set_facet_count(fields.facet_count);
    push_rows(
        &ui.global::<EditorModel>().get_cutting_rows(),
        fields.cutting_rows.clone(),
        |model| {
            ui.global::<EditorModel>().set_cutting_rows(model);
        },
    );
    push_proportion_verdicts(ui, readout.verdicts.as_ref());
    // An Adopt's notice rides on this same solve instead of asking for a second one.
    adoption_notice::deliver_solved(ui, design, solved);
}

/// [`push_solved_fields`] for a design that does not solve: "-" for the proportions and the
/// girdle ratios, no millimetres, no facets, no cutting instructions and verdict chips with
/// nothing to judge. `error` says why it does not solve, for a waiting Adopt notice. Nothing is
/// solved or measured here.
pub(in crate::gui::editor) fn push_unsolved_fields(
    ui: &MainWindow,
    design: &Design,
    error: &str,
    n_d: f64,
) {
    let dash = || "-".to_string();
    set_proportion_texts(ui, (dash(), dash(), dash(), dash(), dash()));
    set_girdle_ratio_texts(ui, (dash(), dash(), dash(), dash()));
    set_preform_mm_texts(ui, (String::new(), String::new()));
    push_preform_y_offset(ui, design.preform_y_offset, None);
    ui.global::<EditorModel>().set_facet_count(0);
    push_rows(
        &ui.global::<EditorModel>().get_cutting_rows(),
        Vec::<AngleItem>::new(),
        |model| {
            ui.global::<EditorModel>().set_cutting_rows(model);
        },
    );
    verdict::on_solved(ui, design, None, n_d);
    push_proportion_verdicts(ui, None);
    adoption_notice::deliver_unsolved(ui, design, error);
}

/// Pushes the design's own girdle width and specific gravity override ("" when unset), on every
/// refresh. The yield fields show them until something is typed. Shared with the stale panel,
/// which pushes them whether or not a solve ran.
pub(super) fn push_design_yield_texts(ui: &MainWindow, state: &EditorState) {
    let model = ui.global::<EditorModel>();
    let girdle_text = state
        .design
        .girdle_diameter_mm
        .map_or_else(String::new, |mm| format!("{mm:.4}"));
    model.set_design_girdle_diameter_text(girdle_text.into());
    // The material itself is named by the Design Settings material combo
    // (`EditorModel.material_combo_index`), not here.
    let gravity_text = state
        .design
        .material
        .specific_gravity_override
        .map_or_else(String::new, |sg| format!("{sg:.4}"));
    model.set_design_specific_gravity_text(gravity_text.into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::editor::{
        callbacks::test_window::{TestWindow, round_brilliant},
        state::cutting_instructions_rows,
    };
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::Model as _;
    use std::time::Duration;

    /// The standard round brilliant with a girdle width of 6 mm, so that it has a scale.
    fn sized_window() -> TestWindow {
        let mut design = round_brilliant();
        design.girdle_diameter_mm = Some(6.0);
        TestWindow::on(design)
    }

    fn refresh(w: &TestWindow) {
        let state = w.state.borrow();
        let _ = refresh_editor_panel_from_solve_with(
            &w.ui,
            &w.render_ctx,
            &state,
            state.design.solve(),
            Some(&[]),
        );
    }

    /// The half-width and depth in millimeters and the offset's field.
    fn millimeters(w: &TestWindow) -> [String; 3] {
        let model = w.ui.global::<EditorModel>();
        [
            model.get_preform_half_width_mm_text().to_string(),
            model.get_preform_depth_mm_text().to_string(),
            model.get_preform_y_offset_mm().to_string(),
        ]
    }

    #[test]
    fn another_finish_measures_one_stone() {
        use crate::gui::editor::{
            auto_solve::{file_solved_fields, stash_editor_state},
            view::solved_fields::built_here,
        };
        use pleochroma_cut_core::Edit;
        use pleochroma_editor::material_pick::{material_pick_edit, named_material};

        on_ui_thread(|| {
            let w = sized_window();
            // A stone without a material weighs nothing, so the carat line needs a gravity.
            w.state
                .borrow_mut()
                .design
                .material
                .specific_gravity_override = Some(3.52);
            stash_editor_state(&w.state);
            let model = w.ui.global::<EditorModel>();
            refresh(&w);
            let (generation, masts) = {
                let state = w.state.borrow();
                (
                    state.current_generation(),
                    state.design.solve().expect("it solves"),
                )
            };
            let n_d = w.state.borrow().design.effective_refractive_index_with(&[]);
            let design = w.state.borrow().design.clone();
            file_solved_fields(
                generation,
                Arc::new(SolvedFields::of(&design, &masts, n_d)),
            );
            let figures = || {
                (
                    model.get_facet_count(),
                    model.get_proportions_table_pct(),
                    model.get_status_text(),
                )
            };
            let shown = figures();
            let edit = |edit: Edit| {
                let mut state = w.state.borrow_mut();
                state.apply(edit).expect("the edit applies");
                // The solve of the generation before stands in the fields; no mast cache is
                // wired here, so the refresh is asked for directly.
                let _ = refresh_editor_panel_from_solve_with(
                    &w.ui,
                    &w.render_ctx,
                    &state,
                    Ok(masts.clone()),
                    Some(&[]),
                );
            };
            let carried = |edit_of: Edit| {
                let before = w.state.borrow().current_generation();
                crate::gui::editor::auto_solve::carry_masts(before, before + 1);
                edit(edit_of);
            };

            let built = built_here();
            let mut effects = w.state.borrow().design.render_effects;
            effects.girdle_frosted = true;
            carried(Edit::SetRenderEffects { effects });
            assert_eq!(built_here(), built, "a finish measures nothing");
            assert_eq!(figures(), shown);
            assert!(!model.get_carat_weight_text().is_empty());

            // Emptied first, so that the rows seen below are the ones this refresh makes.
            model.set_cutting_rows(slint::ModelRc::default());
            carried(Edit::SetTierNote {
                index: 0,
                note: Some("Polish twice".to_owned()),
            });
            assert_eq!(built_here(), built, "a note measures nothing");
            let rows: Vec<_> = model.get_cutting_rows().iter().collect();
            let expected = cutting_instructions_rows(&w.state.borrow().design, &masts);
            assert!(expected.iter().any(|row| row.notes.contains("Polish twice")));
            assert_eq!(rows, expected);

            let material = {
                let state = w.state.borrow();
                named_material(
                    &state.design.material,
                    state.design.meta.refractive_index,
                    "Sapphire",
                )
            };
            let pick = material_pick_edit(&w.state.borrow().design, material);
            carried(pick);
            assert_eq!(built_here(), built + 1, "another index is judged anew");

            // An edit that is not carried: the held figures are those of other masts.
            edit(Edit::SetTierNote {
                index: 0,
                note: None,
            });
            assert_eq!(built_here(), built + 2, "other masts are measured");
        });
    }

    #[test]
    fn a_refresh_from_known_masts_brings_the_millimeters_back() {
        on_ui_thread(|| {
            let w = sized_window();
            let model = w.ui.global::<EditorModel>();
            // A draft typed over another document: the refresh ends it before the offset.
            model.set_preform_edit_epoch("99".into());
            model.set_preform_y_typed(true);
            model.set_preform_y_offset_mm("7.77".into());
            refresh(&w);
            let first = millimeters(&w);
            for text in &first {
                assert!(!text.is_empty(), "{first:?}");
            }
            assert_ne!(first[2], "7.77");
            assert!(model.get_facet_count() > 0);
            assert_ne!(model.get_proportions_table_pct(), "-");
            let expected = {
                let state = w.state.borrow();
                let solved = state.design.solve().expect("it solves");
                cutting_instructions_rows(&state.design, &solved).len()
            };
            assert_eq!(model.get_cutting_rows().row_count(), expected);

            model.set_preform_half_width_mm_text("".into());
            model.set_preform_depth_mm_text("".into());
            model.set_preform_y_offset_mm("".into());
            w.state
                .borrow_mut()
                .set_tier_angle(2, 35.0, Duration::ZERO)
                .expect("the angle applies");
            refresh(&w);
            let second = millimeters(&w);
            for text in &second {
                assert!(!text.is_empty(), "{second:?}");
            }
            assert_eq!(second[0], first[0]);
            assert_eq!(second[1], first[1]);
        });
    }

    #[test]
    fn a_design_that_does_not_solve_shows_no_old_figures() {
        on_ui_thread(|| {
            let w = sized_window();
            let model = w.ui.global::<EditorModel>();
            refresh(&w);
            assert!(model.get_facet_count() > 0);

            for tier in &mut w.state.borrow_mut().design.tiers {
                if matches!(tier.constraint, MeetConstraint::ScaleReference(_)) {
                    tier.constraint = MeetConstraint::MeetExisting;
                }
            }
            refresh(&w);

            for text in [
                model.get_proportions_table_pct(),
                model.get_proportions_crown_height(),
                model.get_proportions_pavilion_depth(),
                model.get_proportions_total_depth(),
                model.get_proportions_length_to_width(),
                model.get_girdle_thickness_text(),
                model.get_crown_to_width_text(),
                model.get_pavilion_to_width_text(),
                model.get_girdle_to_width_text(),
            ] {
                assert_eq!(text, "-");
            }
            assert_eq!(model.get_preform_half_width_mm_text(), "");
            assert_eq!(model.get_preform_depth_mm_text(), "");
            assert_eq!(model.get_applied_preform_y(), "");
            assert_eq!(model.get_facet_count(), 0);
            assert_eq!(model.get_cutting_rows().row_count(), 0);
            assert_eq!(
                [
                    model.get_proportion_verdict_table_level(),
                    model.get_proportion_verdict_crown_angle_level(),
                    model.get_proportion_verdict_pavilion_angle_level(),
                    model.get_proportion_verdict_total_depth_level(),
                    model.get_proportion_verdict_girdle_level(),
                ],
                [-1; 5]
            );
            assert_eq!(model.get_solve_state(), SolverState::Failed);
        });
    }
}
