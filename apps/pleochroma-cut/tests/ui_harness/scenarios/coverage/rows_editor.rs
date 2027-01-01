//! Direct-invoke rows of the editor, with the first fixture design loaded.
//!
//! Callbacks on the allow list (`coverage_allow.rs`) have no row. Default arguments are the empty
//! value of each parameter type, except where a row gives its own value.

use super::table::{Invoke, Row, Setup};
use crate::support::app::{pump, wait_until};
use pleochroma_cut::{harness_effects::judges::captures::Captures, *};
use slint::{ComponentHandle, Model};
use std::time::Duration;

mod correctness;

/// Editor setup, Main window, shared state.
const EDITOR_MAIN_SHARED: &[Row] = rows!(MainWindow, Main, Editor, false;
    AxisCurvesModel.invoke_coefficient(Default::default(), Default::default(), slint::SharedString::default(), Default::default());
    AxisCurvesModel.invoke_copy_options(Default::default(), Default::default());
    AxisCurvesModel.invoke_readout(Default::default(), slint::ModelRc::default());
    AxisCurvesModel.invoke_seed_text(Default::default(), Default::default(), Default::default(), Default::default(), Default::default(), Default::default());
    BodyColorEditorModel.invoke_lch_edited(Default::default(), Default::default(), Default::default());
    BodyColorEditorModel.invoke_picker_picked(slint::Color::default());
    CompareModel.invoke_drag_begin();
    CompareModel.invoke_drag_end();
    CompareModel.invoke_inline_visibility_changed();
    CompareModel.invoke_mode_changed();
    CompareModel.invoke_orbit(Default::default(), Default::default());
    CompareModel.invoke_pattern_requested();
    CompareModel.invoke_reference_changed(Default::default());
    CompareModel.invoke_renderer_changed(Default::default());
    CompareModel.invoke_size_changed(Default::default(), Default::default());
    CompareModel.invoke_zoom(Default::default());
    CuttingModeModel.invoke_chip_clicked(Default::default());
    CuttingModeModel.invoke_mark_done_and_next();
    CuttingModeModel.invoke_next();
    CuttingModeModel.invoke_previous();
    CuttingModeModel.invoke_toggle_done();
    CuttingTableModel.invoke_step_row(slint::ModelRc::default(), Default::default(), Default::default(), Default::default());
    DesignLightingModel.invoke_forget_for_design();
    DesignLightingModel.invoke_use_for_design();
    DesignSettingsModel.invoke_advanced_in_use(HiddenDesignValues::default());
    DispersionEditorModel.invoke_cauchy_seed(Default::default(), Default::default(), Default::default());
    DispersionEditorModel.invoke_coefficient(Default::default(), slint::SharedString::default(), Default::default());
    DispersionEditorModel.invoke_copy_options(Default::default());
    DispersionEditorModel.invoke_curve_refilled(Default::default(), Default::default());
    DispersionEditorModel.invoke_evaluate(Default::default(), slint::ModelRc::default());
    DispersionEditorModel.invoke_formula(Default::default());
    DispersionEditorModel.invoke_switch_kind(Default::default(), Default::default(), slint::ModelRc::default());
    DispersionEditorModel.invoke_texts_still_fit(slint::ModelRc::default(), slint::ModelRc::default(), slint::ModelRc::default());
    DesignSettingsModel.invoke_preform_in_use(slint::SharedString::default(), slint::SharedString::default());
    DesignSettingsModel.invoke_index_override_in_use(slint::SharedString::default());
    DesignSheetModel.invoke_proposals_dropped(slint::SharedString::default(), slint::SharedString::default());
    MaterialRulesModel.invoke_advanced_in_use(Default::default(), Default::default(), Default::default());
    MaterialRulesModel.invoke_birefringence_hint(Default::default());
    MaterialRulesModel.invoke_birefringence_label(Default::default());
    MaterialRulesModel.invoke_delete_text(slint::SharedString::default());
    MaterialRulesModel.invoke_care_problem(slint::SharedString::default());
    MaterialRulesModel.invoke_gravity_problem(slint::SharedString::default());
    MaterialRulesModel.invoke_gravity_value(slint::SharedString::default());
    MaterialRulesModel.invoke_mohs_problem(slint::SharedString::default());
    MaterialRulesModel.invoke_optics_message(Default::default(), Default::default(), Default::default(), Default::default(), Default::default(), Default::default());
    MaterialRulesModel.invoke_overwrite_text(slint::SharedString::default());
    MaterialRulesModel.invoke_save_blocked(slint::SharedString::default(), Default::default(), Default::default(), Default::default(), Default::default());
    MaterialRulesModel.invoke_template(slint::SharedString::default());
    MaterialRulesModel.invoke_template_index(slint::SharedString::default());
    EditorModel.invoke_add_concave_tier();
    TierDraft.invoke_concave_tool_picture(ConcaveFormData::default(), Default::default());
    TierDraft.invoke_concave_form_gap(ConcaveFormData::default(), Default::default());
    EditorModel.invoke_angle_live_preview();
    PathBuilderModel.invoke_builder_apply();
    PathBuilderModel.invoke_builder_cancel();
    PathBuilderModel.invoke_builder_probe(Default::default());
    PathBuilderModel.invoke_builder_update();
    EditorModel.invoke_commit_tier_angle(slint::SharedString::default(), slint::SharedString::default());
    EditorModel.invoke_complete_orbit(Default::default());
    EditorModel.invoke_concave_form_data(Default::default());
    EditorModel.invoke_facet_toggle_detach(Default::default(), Default::default());
    EditorModel.invoke_flush_pending_nudges();
    LongJobModel.invoke_moved();
    EditorModel.invoke_gear_remap_set_rounding(Default::default());
    EditorModel.invoke_highlight_tooth(Default::default());
    EditorModel.invoke_layout_edited(LayoutPart::DockWidth);
    EditorModel.invoke_mirror_tier_to_other_block(Default::default(), slint::SharedString::default());
    EditorModel.invoke_pin_verified_mast(slint::SharedString::default());
    EditorModel.invoke_recompute_dirty();
    EditorModel.invoke_request_symmetry_preview(slint::SharedString::default(), Default::default());
    EditorModel.invoke_set_multi_select(Default::default(), Default::default());
    EditorModel.invoke_show_tier(Default::default());
    EditorModel.invoke_show_tier_form();
    EditorModel.invoke_set_material_from_guess(slint::SharedString::default());
    EditorModel.invoke_snapshot_design();
    EditorModel.invoke_tier_matches_filter(slint::SharedString::default(), slint::SharedString::default());
    ExportModel.invoke_advanced_in_use(HiddenExportValues::default());
    ExportModel.invoke_change_directory();
    ExportModel.invoke_dialog_closed();
    ExportModel.invoke_filename_template_changed(slint::SharedString::default());
    ExportModel.invoke_filename_template_unknown_placeholders(slint::SharedString::default());
    ExportModel.invoke_preview_filename_template(slint::SharedString::default(), Default::default(), Default::default(), Default::default(), Default::default(), Default::default(), slint::SharedString::default());
    ExportModel.invoke_still_samples(Default::default(), Default::default(), Default::default());
    HistoryModel.invoke_thumbnail(Default::default(), Default::default());
    ManipulateModel.invoke_drag_begin(Default::default(), Default::default(), Default::default());
    ManipulateModel.invoke_drag_end();
    ManipulateModel.invoke_drag_move(Default::default(), Default::default(), Default::default());
    ManipulateModel.invoke_handle_hit_test(Default::default(), Default::default());
    ManipulateModel.invoke_handle_hover(Default::default(), Default::default());
    ManipulateModel.invoke_pick_accept();
    ManipulateModel.invoke_pick_click(Default::default(), Default::default());
    ManipulateModel.invoke_pick_hover(Default::default(), Default::default());
    ManipulateModel.invoke_pick_step(Default::default());
    ManipulateModel.invoke_pick_toggled();
    ManipulateModel.invoke_slice_begin(Default::default(), Default::default());
    ManipulateModel.invoke_slice_end(Default::default(), Default::default());
    ManipulateModel.invoke_slice_flip();
    ManipulateModel.invoke_slice_move(Default::default(), Default::default());
    ManipulateModel.invoke_slice_symmetric_toggled();
    ManipulateModel.invoke_slice_toggled();
    ManipulateModel.invoke_snap_toggled();
    OptimizeModel.invoke_range_edited(Default::default(), slint::SharedString::default(), slint::SharedString::default());
    OptimizeModel.invoke_ranges_toggled(Default::default());
    OptimizeModel.invoke_select_candidate(Default::default());
    OptimizeModel.invoke_settings_edited();
    OptimizeModel.invoke_settings_in_use(Default::default(), Default::default(), Default::default(), Default::default(), slint::SharedString::default(), slint::SharedString::default(), Default::default(), Default::default(), Default::default(), slint::SharedString::default());
    OptimizeModel.invoke_show_view(Default::default());
    OptimizeModel.invoke_vary_toggled();
    ParametersModel.invoke_layout_changed();
    // Design Paths. No result is held in this group, so the callbacks of a card and of the detail
    // page find nothing and end at once (a card callback with a result would apply, dismiss or
    // compare a path). The callbacks that start a run are on the allow list or driven by a scenario, and what changes
    // what later rows see stands in the fresh table or in the checked rows.
    PathsModel.invoke_apply(Default::default());
    PathsModel.invoke_apply_step(Default::default(), Default::default());
    PathsModel.invoke_back_to_paths();
    PathsModel.invoke_breadcrumb_start();
    PathsModel.invoke_close_detail();
    PathsModel.invoke_close_gallery();
    PathsModel.invoke_compare(Default::default());
    PathsModel.invoke_dismiss(Default::default());
    PathsModel.invoke_explore_further(Default::default());
    PathsModel.invoke_form_edited();
    PathsModel.invoke_keep_as_trial(Default::default());
    PathsModel.invoke_next_path();
    PathsModel.invoke_open_detail(Default::default());
    PathsModel.invoke_preview(Default::default());
    PathsModel.invoke_previous_path();
    PathsModel.invoke_refresh_pictures();
    PathsModel.invoke_save_as_variant(Default::default());
    PathsModel.invoke_select(Default::default());
    PathsModel.invoke_show_dismissed();
    PathsModel.invoke_size_picked();
    PathsModel.invoke_stop();
    PathsModel.invoke_toggle_section(PathsSection::default());
    PathsModel.invoke_pick_map_layer(Default::default());
    PhysicscolorModel.invoke_add_item(slint::SharedString::default());
    PhysicscolorModel.invoke_amount_changed(slint::SharedString::default(), Default::default());
    PhysicscolorModel.invoke_amount_released();
    PhysicscolorModel.invoke_atmosphere_chosen(Default::default());
    PhysicscolorModel.invoke_choose_found(Default::default());
    PhysicscolorModel.invoke_fermi_level_changed(Default::default());
    PhysicscolorModel.invoke_fermi_mode_chosen(Default::default());
    PhysicscolorModel.invoke_format_hex(slint::Color::default());
    PhysicscolorModel.invoke_fraction_changed(slint::SharedString::default(), Default::default());
    PhysicscolorModel.invoke_growth_chemistry_toggled(Default::default());
    PhysicscolorModel.invoke_growth_chosen(Default::default());
    PhysicscolorModel.invoke_host_selected(Default::default());
    PhysicscolorModel.invoke_lock_toggled(slint::SharedString::default());
    PhysicscolorModel.invoke_parse_hex(slint::SharedString::default(), slint::Color::default());
    PhysicscolorModel.invoke_hex_state(slint::SharedString::default());
    PhysicscolorModel.invoke_path_changed(Default::default());
    PhysicscolorModel.invoke_path_released();
    PhysicscolorModel.invoke_set_mode(Default::default(), Default::default());
    PhysicscolorModel.invoke_stop_solve();
    PhysicscolorModel.invoke_strength_changed(Default::default());
    PhysicscolorModel.invoke_strength_released();
    PhysicscolorModel.invoke_template_selected(slint::SharedString::default());
    PhysicscolorModel.invoke_total_changed(Default::default());
    PhysicscolorModel.invoke_treatment_toggled(slint::SharedString::default(), Default::default());
    PhysicscolorModel.invoke_update_data();
    PhysicscolorModel.invoke_view_changed(Default::default());
    RawTextModel.invoke_compare(Default::default());
    RawTextModel.invoke_leave_compare();
    RawTextModel.invoke_revert();
    RawTextModel.invoke_text_edited(slint::SharedString::default());
    RelationModel.invoke_explain_driven_angle();
    RetargetModel.invoke_advanced_in_use(HiddenRetargetValues::default());
    RetargetModel.invoke_crown_percent_edited();
    RetargetModel.invoke_proposal_changed();
    RetargetModel.invoke_search();
    RetargetModel.invoke_select_candidate(Default::default());
    RetargetModel.invoke_settings_changed();
    SliderModel.invoke_angle_spec(slint::SharedString::default(), slint::SharedString::default(), slint::SharedString::default(), slint::SharedString::default());
    SliderModel.invoke_angle_text(Default::default(), slint::SharedString::default());
    SliderModel.invoke_preform_spec(slint::SharedString::default(), slint::SharedString::default(), slint::SharedString::default(), slint::SharedString::default());
    SliderModel.invoke_preform_text(Default::default());
    SliderModel.invoke_stepped_angle_text(slint::SharedString::default(), Default::default());
    SolidPreviewModel.invoke_diagram_double_click(Default::default(), Default::default());
    SolidPreviewModel.invoke_diagram_enlarged_panel_changed();
    SolidPreviewModel.invoke_diagram_facet_click(Default::default(), Default::default());
    SolidPreviewModel.invoke_diagram_facet_hover(Default::default(), Default::default());
    SolidPreviewModel.invoke_facet_click(Default::default(), Default::default());
    SolidPreviewModel.invoke_facet_hover(Default::default(), Default::default());
    SolidPreviewModel.invoke_tier_cutoff_changed();
    SolidPreviewModel.invoke_tier_cutoff_moved();
    SolidPreviewModel.invoke_view_mode_changed(Default::default());
    SolidPreviewModel.invoke_viewport_resized();
    SweepModel.invoke_chart_hover(Default::default());
    SweepModel.invoke_confirm_tilt(Default::default());
    SweepModel.invoke_contour_changed();
    SweepModel.invoke_copy_csv() => Captures::NotHere("no sweep has run");
    SweepModel.invoke_copy_csv_2d() => Captures::NotHere("no sweep has run");
    SweepModel.invoke_form_changed();
    SweepModel.invoke_form_changed_2d();
    SweepModel.invoke_heat_figure_changed();
    SweepModel.invoke_heat_key(Default::default());
    SweepModel.invoke_heat_pointer(Default::default(), Default::default(), Default::default());
    SweepModel.invoke_mode_changed();
    SweepModel.invoke_plot_resized();
    SweepModel.invoke_refine();
    SweepModel.invoke_run();
    SweepModel.invoke_run_2d();
    SweepModel.invoke_save_csv_2d();
    SweepModel.invoke_select_row(Default::default());
    SweepModel.invoke_step_row(Default::default());
    SweepModel.invoke_tier_a_changed();
    SweepModel.invoke_tier_b_changed();
    SweepModel.invoke_tier_changed();
    SweepModel.invoke_toggle_series(Default::default());
    SweepModel.invoke_use_cells();
    SweepModel.invoke_use_selected();
    TierTableModel.invoke_explain_concave_angle();
    TierTableModel.invoke_mirror_refusal(Default::default(), slint::SharedString::default());
    TypedDrafts.invoke_commit(slint::SharedString::default(), Default::default());
    TypedDrafts.invoke_discard(slint::SharedString::default());
    TypedDrafts.invoke_discard_all();
    TypedDrafts.invoke_follow(slint::SharedString::default(), slint::SharedString::default());
    TypedDrafts.invoke_problem(slint::SharedString::default(), Default::default());
    TypedDrafts.invoke_settle();
    TypedDrafts.invoke_settle_removed();
    TypedDrafts.invoke_stage(slint::SharedString::default(), slint::SharedString::default(), slint::SharedString::default());
    TypedDrafts.invoke_text(slint::SharedString::default(), slint::SharedString::default(), Default::default());
    TiltModel.invoke_copy_curve_data() => Captures::NotHere("no tilt curve was measured");
    TiltModel.invoke_dialog_closed();
    TiltModel.invoke_recompute_curves();
    TiltModel.invoke_tilt_to_window_text(TiltToWindowState::default(), Default::default());
    TiltVideoExportModel.invoke_check_encoder();
    TiltVideoExportModel.invoke_compute_target_picked(Default::default());
    TiltVideoExportModel.invoke_custom_resolution_index();
    TiltVideoExportModel.invoke_video_size_note(Default::default(), Default::default(), Default::default());
    TiltVideoExportModel.invoke_frame_count(Default::default(), Default::default(), slint::SharedString::default(), slint::ModelRc::default());
    TiltVideoExportModel.invoke_step_problem(slint::SharedString::default());
    TiltVideoExportModel.invoke_step_value(slint::SharedString::default());
    TiltVideoExportModel.invoke_preview_video_folder_name(slint::SharedString::default(), Default::default(), slint::ModelRc::default(), slint::SharedString::default());
    TiltVideoExportModel.invoke_rendered_frame_count(Default::default(), Default::default(), slint::SharedString::default(), slint::ModelRc::default());
    TiltVideoExportModel.invoke_run_key(Default::default());
    TiltVideoExportModel.invoke_asks_first(Default::default());
    TiltVideoExportModel.invoke_advanced_in_use(HiddenTiltVideoValues::default());
    TiltVideoExportModel.invoke_request_pose_previews(Default::default());
    TiltVideoExportModel.invoke_toggle_video_axis(Default::default());
    TrialsModel.invoke_compare();
    TrialsModel.invoke_delete();
    TrialsModel.invoke_measure_pattern();
    TrialsModel.invoke_record_every_change_toggled(Default::default());
    TrialsModel.invoke_restore();
    TrialsModel.invoke_rescore();
    TrialsModel.invoke_save_as_variant();
    TrialsModel.invoke_select(Default::default());
    TrialsModel.invoke_set_as_baseline();
    TrialsModel.invoke_commit_trial_note(slint::SharedString::default(), slint::SharedString::default());
    TrialsModel.invoke_sort_changed(Default::default());
    TrialsModel.invoke_toggle_star(Default::default());
    TuneModel.invoke_accept();
    TuneModel.invoke_chart_clicked(Default::default());
    TuneModel.invoke_chart_hover(Default::default());
    TuneModel.invoke_commit_angle(
        slint::SharedString::default(),
        slint::SharedString::default(),
    );
    TuneModel.invoke_figure_changed();
    TuneModel.invoke_jump_to_best();
    TuneModel.invoke_metric_toggled(Default::default());
    TuneModel.invoke_mode_changed();
    TuneModel.invoke_move_tier(slint::SharedString::default(), Default::default());
    TuneModel.invoke_next_tier();
    TuneModel.invoke_nudge(Default::default());
    TuneModel.invoke_pair_chosen(Default::default());
    TuneModel.invoke_redraw();
    TuneModel.invoke_revert_tier();
    TuneModel.invoke_select_tier(slint::SharedString::default());
    TuneModel.invoke_step_tier(slint::SharedString::default(), Default::default());
    VariantsModel.invoke_compare_pictures();
    VariantsModel.invoke_compare_text();
    VariantsModel.invoke_refresh();
    VariantsModel.invoke_design_moved();
    VariantsModel.invoke_pictures_changed();
    VerdictModel.invoke_fix_reason(Default::default());
    VerdictModel.invoke_problem_banner_dismiss();
    VerdictModel.invoke_vanish_notice_dismiss();
    ViewportModel.invoke_camera_drag_begin();
    ViewportModel.invoke_camera_drag_end();
    ViewportModel.invoke_camera_orbit(Default::default(), Default::default());
    ViewportModel.invoke_camera_zoom(Default::default());
    ViewportModel.invoke_light_pos_changed(Default::default(), Default::default());
    ViewportModel.invoke_lighting_changed(Default::default());
    ViewportModel.invoke_material_name_edited(slint::SharedString::default());
    ViewportModel.invoke_pause_toggled(Default::default());
    ViewportModel.invoke_preview_back_to_design();
    ViewportModel.invoke_preview_material_chosen(slint::SharedString::default());
    ViewportModel.invoke_render_color_context_changed();
    ViewportModel.invoke_material_editor_closed();
    ViewportModel.invoke_open_material_editor_on(slint::SharedString::default(), slint::SharedString::default(), Default::default(), slint::SharedString::default());
    ViewportModel.invoke_overwrite_confirmed();
    ViewportModel.invoke_overwrite_declined();
    ViewportModel.invoke_selected_material_changed();
    ViewportModel.invoke_set_view(Default::default());
    ViewportModel.invoke_stone_pose_drag(Default::default(), Default::default());
    ViewportModel.invoke_stone_pose_drag_begin();
    ViewportModel.invoke_stone_pose_drag_end();
    ViewportModel.invoke_suggest_lighting_name();
    Zoning.invoke_refresh_stone_pattern();
);

/// Editor setup, Main window, fresh state per row.
const EDITOR_MAIN_FRESH: &[Row] = rows!(MainWindow, Main, Editor, true;
    BodyColorEditorModel.invoke_dialog_character_changed(Default::default());
    CompareModel.invoke_close();
    CompareModel.invoke_close_embedded();
    CompareModel.invoke_discard();
    CompareModel.invoke_keep();
    CompareModel.invoke_open_optimize();
    CompareModel.invoke_open_retarget_embedded();
    CompareModel.invoke_open_snapshot();
    CompareModel.invoke_reset_pose();
    CompareModel.invoke_tilt_cancelled();
    CompareModel.invoke_tilt_requested();
    CuttingModeModel.invoke_closed();
    CuttingModeModel.invoke_jump_to(Default::default());
    CuttingModeModel.invoke_open_requested();
    CuttingModeModel.invoke_reset_confirmed();
    CuttingModeModel.invoke_stone_resized(Default::default(), Default::default());
    EditorModel.invoke_adopt_all();
    EditorModel.invoke_adopt_meet(Default::default());
    // Code 0 is no action, so the direct call loads and prints nothing.
    EditorModel.invoke_act_on_selected_design(0);
    EditorModel.invoke_adopt_selected();
    EditorModel.invoke_anchor_explainer_dismiss(Default::default());
    EditorModel.invoke_commit_printed_proportion(slint::SharedString::default(), slint::SharedString::default());
    EditorModel.invoke_commit_stone_width(slint::SharedString::default());
    EditorModel.invoke_commit_ri_override(slint::SharedString::default());
    EditorModel.invoke_commit_design_headers(slint::SharedString::default());
    EditorModel.invoke_commit_design_footnotes(slint::SharedString::default());
    EditorModel.invoke_commit_index_offset(slint::SharedString::default());
    EditorModel.invoke_apply_named_material(slint::SharedString::default(), Default::default());
    EditorModel.invoke_auto_solve_budget_ms_changed(Default::default());
    EditorModel.invoke_compute_tilt_curves_for_open_design();
    EditorModel.invoke_custom_ri_dismissed();
    EditorModel.invoke_copy_details() => Captures::Copies;
    EditorModel.invoke_deep_solve();
    EditorModel.invoke_deep_solve_cancel();
    EditorModel.invoke_duplicate_tier(Default::default());
    EditorModel.invoke_export_asc();
    EditorModel.invoke_export_cutting_sheet();
    EditorModel.invoke_export_cutting_sheet_pdf();
    EditorModel.invoke_export_diagram();
    EditorModel.invoke_export_gcs();
    EditorModel.invoke_gear_apply(slint::SharedString::default());
    EditorModel.invoke_gear_remap_cancel();
    EditorModel.invoke_gear_remap_confirm();
    EditorModel.invoke_load_selected();
    EditorModel.invoke_material_suggestion_dismiss();
    EditorModel.invoke_meet_pick_clear(Default::default());
    EditorModel.invoke_move_tier(Default::default(), Default::default());
    EditorModel.invoke_optimize(slint::SharedString::default(), slint::SharedString::default(), slint::SharedString::default(), Default::default(), Default::default());
    EditorModel.invoke_optimize_apply();
    EditorModel.invoke_optimize_cancel();
    EditorModel.invoke_optimize_preview_toggled(Default::default());
    EditorModel.invoke_redo();
    EditorModel.invoke_remove_multi_selected();
    EditorModel.invoke_save_concave_tier(Default::default(), ConcaveFormData::default());
    EditorModel.invoke_save_native();
    EditorModel.invoke_save_native_as();
    EditorModel.invoke_tier_form_row(slint::SharedString::default());
    EditorModel.invoke_saved_tier_annotation(slint::SharedString::default(), Default::default(), slint::SharedString::default());
    EditorModel.invoke_startup_restore_accept();
    EditorModel.invoke_startup_restore_delete();
    EditorModel.invoke_startup_restore_dismiss();
    EditorModel.invoke_startup_restore_forget();
    EditorModel.invoke_stone_design_opened();
    EditorModel.invoke_undo();
    EditorModel.invoke_unsaved_dialog_cancel();
    EditorModel.invoke_unsaved_dialog_discard();
    EditorModel.invoke_unsaved_dialog_save();
    EditorModel.invoke_write_confirm_accept();
    EditorModel.invoke_write_confirm_cancel();
    ExportModel.invoke_populate_fanout_presets();
    ExportModel.invoke_toggle_preset_selected(Default::default());
    HistoryModel.invoke_jump(Default::default());
    HistoryModel.invoke_opened();
    ManipulateModel.invoke_slice_discard();
    ManipulateModel.invoke_slice_keep();
    OptimizeModel.invoke_explore_paths_clicked();
    OptimizeModel.invoke_preset_changed(Default::default());
    OptimizeModel.invoke_reset_ranges();
    ParametersModel.invoke_reset_stone_effects();
    ParametersModel.invoke_reset_tab(Default::default());
    // "Show in Path-Traced" switches the picture and turns Optical Diagnostics on.
    PathsModel.invoke_show_in_live_render(Default::default());
    PhysicscolorModel.invoke_color_conflict_resolved(Default::default());
    PhysicscolorModel.invoke_color_preset_chosen(Default::default());
    PhysicscolorModel.invoke_dialog_closed();
    PhysicscolorModel.invoke_dialog_opened();
    PhysicscolorModel.invoke_pick_solve(slint::Color::default());
    PhysicscolorModel.invoke_remove_item(slint::SharedString::default());
    PhysicscolorModel.invoke_undo();
    RawTextModel.invoke_apply();
    RelationModel.invoke_remove_relation(Default::default());
    RetargetModel.invoke_apply();
    RetargetModel.invoke_close();
    RetargetModel.invoke_compare_close();
    RetargetModel.invoke_open();
    SliderModel.invoke_angle_presets(slint::SharedString::default(), slint::SharedString::default(), slint::SharedString::default());
    SweepModel.invoke_close_dialog();
    SweepModel.invoke_open_dialog();
    SweepModel.invoke_save_csv();
    TiltModel.invoke_request_tilt_hover_preview(Default::default(), Default::default());
    TiltModel.invoke_request_tilt_profile_axes();
    VariantsModel.invoke_begin_delete(slint::SharedString::default());
    VariantsModel.invoke_begin_note(slint::SharedString::default());
    VariantsModel.invoke_begin_rename(slint::SharedString::default());
    VariantsModel.invoke_begin_save(Default::default());
    VariantsModel.invoke_cancel_form();
    VariantsModel.invoke_close_diff();
    VariantsModel.invoke_open_variant(slint::SharedString::default());
    VariantsModel.invoke_submit_form();
    ViewportModel.invoke_apply_lighting_preset(slint::SharedString::default());
    ViewportModel.invoke_delete_custom_material(slint::SharedString::default());
    ViewportModel.invoke_delete_lighting_preset(slint::SharedString::default());
    ViewportModel.invoke_rename_lighting_preset(slint::SharedString::default(), slint::SharedString::default());
    ViewportModel.invoke_reset_camera();
    ViewportModel.invoke_reset_lighting_tab();
    ViewportModel.invoke_save_lighting(slint::SharedString::default(), Default::default(), Default::default());
    ViewportModel.invoke_toggle_preset_export_usable(slint::SharedString::default(), Default::default());
    Zoning.invoke_edit_stone_pattern();
);

/// On a concave tier Split and Merge are unavailable and say why; on a flat one they are
/// available again.
fn the_flat_count_follows_the_table(ui: &MainWindow) -> Result<(), String> {
    const SENTENCE: &str = "A concave tier cannot be split or merged.";
    let editor = ui.global::<EditorModel>();
    let builder = ui.global::<PathBuilderModel>();
    let commands = ui.global::<CommandModel>();
    let claimed = wait_until(Duration::from_secs(10), || {
        ui.global::<ViewportModel>().get_shows_editor_design()
    });
    if !claimed {
        return Err("the editor did not claim the viewport".to_owned());
    }
    let before = editor.get_tiers().row_count();
    editor.invoke_save_concave_tier(
        -1,
        ConcaveFormData {
            name: "Harness".into(),
            angle_deg: "-40".into(),
            indices: "0, 24, 48, 72".into(),
            tool: "CYL".into(),
            diameter_ratio: "0.25".into(),
            ..Default::default()
        },
    );
    if !wait_until(Duration::from_secs(8), || {
        editor.get_tiers().row_count() > before
    }) {
        return Err("the concave tier was not added".to_owned());
    }
    pump(300);
    let row = i32::try_from(before).map_err(|error| error.to_string())?;
    editor.set_selected_tier_index(row);
    pump(300);
    let said = commands.invoke_why_not("tiers.split".into());
    if said != SENTENCE {
        return Err(format!("on the concave tier Split Tier says {said:?}"));
    }
    let mark = harness_support::message_mark();
    builder.invoke_builder_open(3, row);
    if harness_support::message_after(mark, "info", SENTENCE).is_none() {
        return Err("the command did not name the concave tier".to_owned());
    }
    if builder.get_builder_kind() != 0 {
        return Err("a window opened for the concave tier".to_owned());
    }
    editor.set_selected_tier_index(0);
    pump(300);
    let said = commands.invoke_why_not("tiers.split".into());
    if said.is_empty() {
        Ok(())
    } else {
        Err(format!("on a flat tier Split Tier says {said:?}"))
    }
}

/// The rows of this file that check an effect.
const CONCAVE_CHECKS: &[Row] = checked_rows!(Editor, true;
    PathBuilderModel.invoke_builder_open => the_flat_count_follows_the_table;
);

/// Every row of this file, in run order.
pub fn rows() -> Vec<&'static Row> {
    [
        EDITOR_MAIN_SHARED,
        EDITOR_MAIN_FRESH,
        correctness::CHECKS,
        CONCAVE_CHECKS,
    ]
    .into_iter()
    .flatten()
    .collect()
}
