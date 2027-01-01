//! The files each part of the page draws, as `places` writes them. A surface lists the parts it
//! shows, and a step's name is read only on the surfaces that draw its place's file.

/// The menu bar, header, command bar, tier table and inspector tab row around every view.
pub(super) const WINDOW: &[&str] = &[
    "apps/pleochroma-web/ui/app.slint",
    "apps/pleochroma-web/ui/components/header.slint",
    "apps/pleochroma-web/ui/components/mode_switch.slint",
    "apps/pleochroma-web/ui/editor/tier_table_commands.slint",
    "apps/pleochroma-web/ui/editor/tier_table_header.slint",
    "apps/pleochroma-web/ui/editor/tier_table_angle_cell.slint",
    "apps/pleochroma-web/ui/editor/tier_table_row.slint",
    "apps/pleochroma-web/ui/editor/tier_table_toolbar.slint",
    "apps/pleochroma-web/ui/editor/inspector.slint",
    "apps/pleochroma-web/src/app/callbacks.rs",
    "crates/pleochroma-cut-core/src/material/gem_data/table/rows_1.rs",
];
pub(super) const QUICK_ADD: &[&str] = &["apps/pleochroma-web/ui/editor/quick_add.slint"];
pub(super) const TIER_TAB: &[&str] = &[
    "apps/pleochroma-web/ui/editor/inspector_tier.slint",
    "apps/pleochroma-web/ui/editor/inspector_surface.slint",
    "crates/pleochroma-cut-core/src/design/surface.rs",
];
pub(super) const PREFORM_TAB: &[&str] = &["apps/pleochroma-web/ui/editor/inspector_preform.slint"];
pub(super) const OPTIMIZE_TAB: &[&str] = &["apps/pleochroma-web/ui/editor/optimize_tab.slint"];
/// The Optimize comparison in place of the view.
pub(super) const COMPARE_PANE: &[&str] = &[
    "apps/pleochroma-web/ui/editor/optimizer_compare_pane.slint",
    "apps/pleochroma-web/ui/components/compare_view.slint",
];
pub(super) const SCHEDULE_TAB: &[&str] =
    &["apps/pleochroma-web/ui/editor/inspector_schedule.slint"];
pub(super) const HISTORY_TAB: &[&str] = &[
    "apps/pleochroma-web/ui/editor/inspector_history.slint",
    "apps/pleochroma-web/ui/editor/trials_view.slint",
    "apps/pleochroma-web/ui/editor/variants_section.slint",
    "apps/pleochroma-web/ui/editor/variant_pages.slint",
];
pub(super) const STONE_TAB: &[&str] = &[
    "apps/pleochroma-web/ui/editor/stone_tab.slint",
    "apps/pleochroma-web/ui/editor/stone_color_tiles.slint",
    "apps/pleochroma-web/ui/editor/stone_axis_card.slint",
    "apps/pleochroma-web/ui/editor/stone_clarity_card.slint",
    "apps/pleochroma-web/ui/editor/stone_pattern_card.slint",
    "apps/pleochroma-web/ui/editor/stone_structure_card.slint",
    "apps/pleochroma-web/ui/components/lch_editor.slint",
    "crates/pleochroma-editor/src/structure_card.rs",
    "crates/pleochroma-editor/src/lch_color.rs",
    "crates/pleochroma-cut-core/src/crystal_axis/presets.rs",
    "crates/pleochroma/src/optics/inclusions/catalogue.rs",
    "crates/pleochroma-cut-core/src/material/gem_data/table/rows_1.rs",
];
pub(super) const TUNE: &[&str] = &["apps/pleochroma-web/ui/editor/tune_tab.slint"];
pub(super) const PATHS: &[&str] = &[
    "apps/pleochroma-web/ui/editor/paths_view.slint",
    "apps/pleochroma-web/ui/editor/path_card.slint",
    "apps/pleochroma-web/ui/editor/path_detail.slint",
    "apps/pleochroma-web/ui/editor/paths_gallery.slint",
    "apps/pleochroma-web/ui/editor/optimize_tab.slint",
];
pub(super) const VIEWS: &[&str] = &[
    "apps/pleochroma-web/ui/views/render.slint",
    "apps/pleochroma-web/ui/components/solid_toolbar.slint",
    "apps/pleochroma-web/ui/components/diagram_toolbar.slint",
    "apps/pleochroma-web/ui/components/optical_panel.slint",
    "apps/pleochroma-web/ui/components/manipulate_hint.slint",
    "apps/pleochroma-web/ui/components/crystal_axis_overlay.slint",
];
pub(super) const RENDER_PANEL: &[&str] =
    &["apps/pleochroma-web/ui/components/render_settings_panel.slint"];
pub(super) const EMPTY_STATE: &[&str] = &["apps/pleochroma-web/ui/components/empty_state.slint"];
pub(super) const NEW_DESIGN: &[&str] = &[
    "apps/pleochroma-web/ui/editor/new_design_dialog.slint",
    "apps/pleochroma-web/src/app/callbacks.rs",
];
pub(super) const DESIGN_SETTINGS: &[&str] = &[
    "apps/pleochroma-web/ui/editor/design_settings.slint",
    "apps/pleochroma-web/ui/editor/printed_proportions.slint",
];
pub(super) const PREFERENCES: &[&str] = &[
    "apps/pleochroma-web/ui/components/preferences_dialog.slint",
    "apps/pleochroma-web/ui/components/faceting_machine_section.slint",
    "crates/pleochroma-editor/src/preferences.rs",
];
pub(super) const SHORTCUTS: &[&str] = &["apps/pleochroma-web/ui/components/shortcut_overlay.slint"];
pub(super) const USER_GUIDE: &[&str] =
    &["apps/pleochroma-web/ui/components/user_guide_dialog.slint"];
pub(super) const GLOSSARY: &[&str] = &["apps/pleochroma-web/ui/components/glossary_dialog.slint"];
pub(super) const TUTORIALS: &[&str] = &["apps/pleochroma-web/ui/components/tutorial_browser.slint"];
pub(super) const PALETTE: &[&str] = &["crates/pleochroma-web-core/src/palette/table.rs"];
pub(super) const RETARGET: &[&str] = &["apps/pleochroma-web/ui/editor/retarget_dialog.slint"];
pub(super) const SWEEP: &[&str] = &[
    "apps/pleochroma-web/ui/editor/sweep_dialog.slint",
    "apps/pleochroma-web/ui/editor/sweep_dialog/sweep_form.slint",
    "apps/pleochroma-web/ui/editor/sweep_dialog/sweep_table.slint",
    "apps/pleochroma-web/ui/editor/sweep_dialog/sweep_two_tier.slint",
];
pub(super) const TILT: &[&str] = &["apps/pleochroma-web/ui/components/tilt_dialog.slint"];
pub(super) const RAW_TEXT: &[&str] = &["apps/pleochroma-web/ui/editor/raw_text_dialog.slint"];
pub(super) const REFERENCE: &[&str] =
    &["apps/pleochroma-web/ui/editor/material_reference_dialog.slint"];
pub(super) const EXPORT: &[&str] = &["apps/pleochroma-web/ui/components/export_dialog.slint"];
pub(super) const EDITOR: &[&str] = &[
    "apps/pleochroma-web/ui/editor/material_editor.slint",
    "apps/pleochroma-web/ui/editor/material_editor/color_pattern_section.slint",
    "apps/pleochroma-web/ui/editor/material_editor/per_axis_curves.slint",
    "apps/pleochroma-web/ui/editor/material_editor/rindex_curve.slint",
    "apps/pleochroma-web/ui/components/lch_editor.slint",
    "crates/pleochroma-editor/src/material_editor/dispersion.rs",
    "crates/pleochroma-cut-core/src/material/gem_data/table/rows_1.rs",
    "crates/pleochroma-cut-core/src/material/gem_data/table/rows_3.rs",
];
pub(super) const PATTERN_WINDOW: &[&str] = &[
    "apps/pleochroma-web/ui/editor/color_pattern.slint",
    "apps/pleochroma-web/ui/editor/color_pattern/gallery.slint",
    "apps/pleochroma-web/ui/editor/color_pattern/menus.slint",
    "apps/pleochroma-web/ui/editor/color_pattern/model.slint",
    "apps/pleochroma-web/ui/editor/color_pattern/picker.slint",
    "apps/pleochroma-web/ui/editor/color_pattern/stage.slint",
    "apps/pleochroma-web/ui/editor/color_pattern/zone_properties.slint",
    "crates/pleochroma-editor/src/color_pattern/form.rs",
    "crates/pleochroma-editor/src/color_pattern/gallery.rs",
    "crates/pleochroma-cut-core/src/material/pattern/templates.rs",
];
pub(super) const LIBRARY: &[&str] = &[
    "apps/pleochroma-web/ui/library/library_screen.slint",
    "apps/pleochroma-web/ui/library/library_detail.slint",
    "apps/pleochroma-web/ui/models/library_model.slint",
    "crates/pleochroma-web-core/src/library_view.rs",
];
pub(super) const PLANNER: &[&str] = &[
    "apps/pleochroma-web/ui/planner/rough_planner_header.slint",
    "apps/pleochroma-web/ui/planner/rough_planner_left.slint",
    "apps/pleochroma-web/ui/planner/rough_card.slint",
    "apps/pleochroma-web/ui/planner/axis_card.slint",
    "apps/pleochroma-web/ui/planner/rule_editor.slint",
    "apps/pleochroma-web/ui/planner/cut_list.slint",
    "apps/pleochroma-web/ui/planner/inclusion_section.slint",
    "apps/pleochroma-web/ui/planner/plan_form.slint",
    "apps/pleochroma-web/ui/planner/plan_block.slint",
    "apps/pleochroma-web/ui/planner/fit_view.slint",
    "apps/pleochroma-web/ui/planner/results_panel.slint",
    "apps/pleochroma-web/ui/planner/result_card.slint",
    "apps/pleochroma-web/ui/planner/stone_rows.slint",
    "apps/pleochroma-web/ui/planner/save_name_row.slint",
    "apps/pleochroma-web/ui/planner/saved_list.slint",
    "apps/pleochroma-web/ui/models/rough_plan_model.slint",
    "apps/pleochroma-web/src/planner/results.rs",
    "crates/pleochroma-cut-core/src/material/gem_data/table/rows_1.rs",
];
pub(super) const CUTTING: &[&str] = &["apps/pleochroma-web/ui/editor/cutting_mode.slint"];
pub(super) const BASELINE: &[&str] = &[
    "apps/pleochroma-web/ui/editor/baseline_compare.slint",
    "apps/pleochroma-web/ui/editor/compare_dialog.slint",
    "apps/pleochroma-web/ui/components/compare_view.slint",
];
pub(super) const JOBS: &[&str] = &[
    "apps/pleochroma-web/ui/components/still_jobs.slint",
    "crates/pleochroma-render-jobs/src/rows.rs",
];

/// `(how a surface's name begins, the parts it draws)`; the first entry that fits counts.
const DRAWN: &[(&str, &[&[&str]])] = &[
    ("Tier table: quick add", &[WINDOW, QUICK_ADD]),
    ("Tier tab", &[WINDOW, TIER_TAB, QUICK_ADD]),
    ("Tier with", &[WINDOW, TIER_TAB]),
    ("Ladder", &[WINDOW]),
    ("Dock", &[WINDOW]),
    ("Preform tab", &[WINDOW, PREFORM_TAB]),
    ("Optimize tab", &[WINDOW, OPTIMIZE_TAB]),
    ("Optimize: compare", &[WINDOW, OPTIMIZE_TAB, COMPARE_PANE]),
    ("Cutting Instructions tab", &[WINDOW, SCHEDULE_TAB]),
    ("History tab", &[WINDOW, HISTORY_TAB]),
    ("Stone", &[WINDOW, STONE_TAB]),
    ("Tune", &[WINDOW, TUNE]),
    ("Paths", &[WINDOW, PATHS]),
    ("Render Settings", &[WINDOW, VIEWS, RENDER_PANEL]),
    ("Render Jobs", &[JOBS]),
    ("Render view", &[WINDOW, VIEWS]),
    ("Solid view", &[WINDOW, VIEWS]),
    ("Diagram view", &[WINDOW, VIEWS]),
    ("Header", &[WINDOW, JOBS]),
    ("Trials", &[HISTORY_TAB]),
    ("Variants: baseline", &[BASELINE]),
    ("Variants: compare", &[BASELINE, HISTORY_TAB]),
    // Without the window: "Delete" is a variant's here, not the tier toolbar's.
    ("Variants", &[HISTORY_TAB]),
    ("New Design dialog", &[NEW_DESIGN]),
    ("Design Settings", &[DESIGN_SETTINGS]),
    ("Preferences", &[PREFERENCES]),
    ("Keyboard Shortcuts", &[SHORTCUTS]),
    ("User Guide", &[USER_GUIDE]),
    ("Glossary", &[GLOSSARY]),
    ("Tutorials", &[TUTORIALS]),
    ("Command Palette", &[PALETTE]),
    ("Retarget", &[RETARGET]),
    ("Angle Sweep", &[SWEEP]),
    ("Tilt Chart", &[TILT]),
    ("Edit as Text", &[RAW_TEXT]),
    ("Material Reference", &[REFERENCE]),
    ("Picture export", &[EXPORT]),
    ("Material Editor", &[EDITOR]),
    ("Color Pattern", &[PATTERN_WINDOW]),
    ("Library", &[LIBRARY]),
    ("Rough Planner", &[PLANNER]),
    ("Planner", &[PLANNER]),
    ("Cutting Mode", &[CUTTING]),
    ("Empty state", &[EMPTY_STATE]),
];

/// The files the surface called `surface` draws.
pub(super) fn drawn_by(surface: &str) -> impl Iterator<Item = &'static str> {
    DRAWN
        .iter()
        .find(|(start, _)| surface.starts_with(start))
        .unwrap_or_else(|| panic!("the surface {surface:?} lists no files"))
        .1
        .iter()
        .flat_map(|part| part.iter().copied())
}
