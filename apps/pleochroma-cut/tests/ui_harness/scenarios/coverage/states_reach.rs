//! States of the click-through passes that reach controls only a user's route opens: the library
//! list, dialogs and panels, plus the helpers the other state tables share for them.
//!
//! Proves: in each state every enabled button, tab, check box and combo box of the scope is
//! pressed once and every field touched (the engine of `overlays.rs`), after the state's `open`
//! function reached the page the way a user does: model flags first, then the opener.
//!
//! Why the opener is needed, by state:
//!
//! * at the 1366 px window width the library folds onto its rail, so no list row (nor its hover
//!   menu, tags or filter bar) exists until the list is unfolded ([`library_list_open`]);
//! * dialogs whose body is a capped `ScrollView` (the tilt dialog, the material editor, the tier
//!   table sideways): a control scrolled out of the clip is not enumerated ([`scroll_scope`]);
//! * the export dialog reseeds its size and its lighting list when it opens, so values are set
//!   after the opener;
//! * private flags that only a press sets (the Parameters reset question, the cutting-mode reset
//!   question, the video section) are reached by pressing their opener here.

use super::{
    super::{Piece, existing_install, main_window},
    overlay_states::{
        Base, NONE, State, deny, design_tab, edit_tab, inspector, open_cutting_mode, parameters,
        press,
    },
    overlays, state_pieces,
};
use crate::support::{
    HarnessApp,
    app::{pump, wait_until},
    coverage,
    query::is_clickable_role,
    smoke::{DenyMatch, DenyRule},
};
use pleochroma_cut::{
    BodyColorEditorModel, CuttingModeModel, DeepSolveTierRow, EditorModel, ExportModel,
    LibraryModel, LightingPresetItem, MainWindow, OptimizeCandidateRow, OptimizeModel,
    PerformanceFilterRow, RetargetModel, SettingsModel, TiltModel, TiltVideoExportModel,
    VerdictModel, VerdictReasonData, ViewportModel,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The pieces of this file: one `overlay:reach-*:<state>` piece per state.
pub fn pieces() -> Vec<Piece> {
    let groups: [super::StateGroup; 3] = [
        ("reach-library", library_states),
        ("reach-dialogs", dialog_states),
        ("reach-panels", panel_states),
    ];
    let mut all = Vec::new();
    for (group, states) in groups {
        all.extend(state_pieces(group, existing_install, states));
    }
    all
}

fn strings(items: &[&str]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items
            .iter()
            .map(|item| SharedString::from(*item))
            .collect::<Vec<_>>(),
    ))
}

// ---------------------------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------------------------

/// Types `text` into the first text field of the main window labelled `label`: the field's
/// accessible set-value action (`text = v; edited(v)` in the standard `LineEdit`). `false` when
/// no such field is showing.
pub(super) fn type_into(app: &HarnessApp, label: &str, text: &str) -> bool {
    let view = app.main_view();
    let field = view
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput));
    let Some(field) = field else {
        return false;
    };
    coverage::record_touch(&field);
    coverage::record_wrappers(&view.root, &field, true);
    field.set_accessible_value(text);
    pump(150);
    true
}

/// Presses the first clickable element labelled `label` inside the component `scope` (a label
/// such as "Reset" also exists elsewhere in the window). `false` when there is none.
fn press_in_scope(app: &HarnessApp, scope: &str, label: &str) -> bool {
    let Some(view) = overlays::find_scope(app, scope) else {
        return false;
    };
    let Some(element) = view
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role().is_some_and(is_clickable_role))
    else {
        return false;
    };
    coverage::record_activation(&element);
    coverage::record_wrappers(&view.root, &element, false);
    element.invoke_accessible_default_action();
    pump(250);
    true
}

/// Unfolds the library list when the window put it on its rail. At 1366 px the Design place's
/// auto-collapse rule (`library_wants_auto_collapse` in `window_state.slint`) folds the library,
/// and `DiagramListView` (rows, hover menu, tags, filter bar) is then not instantiated. The rail's
/// own button is pressed (the property is the fallback), then the layout is nudged so the rows
/// are instantiated.
pub(super) fn library_list_open(app: &HarnessApp) {
    let library = app.ui().global::<LibraryModel>();
    if library.get_panel_collapsed() && !press(app, "Show the Library List", None) {
        library.set_panel_collapsed(false);
    }
    let window = app.ui().window();
    let size = window.size().to_logical(window.scale_factor());
    window.set_size(slint::LogicalSize::new(size.width, size.height + 1.0));
    pump(30);
    window.set_size(size);
    pump(250);
}

/// Scrolls the largest `ScrollView` inside the component `scope` by `(dx, dy)` with the mouse
/// wheel (negative: towards the end), so controls below or right of the clip are enumerated.
pub(super) fn scroll_scope(app: &HarnessApp, scope: &str, dx: f32, dy: f32) {
    let Some(view) = overlays::find_scope(app, scope) else {
        return;
    };
    let area = view
        .root
        .query_descendants()
        .match_inherits("ScrollView")
        .find_all()
        .into_iter()
        .max_by(|a, b| {
            let (sa, sb) = (a.size(), b.size());
            (sa.width * sa.height).total_cmp(&(sb.width * sb.height))
        });
    area.as_ref().unwrap_or(&view.root).scroll(dx, dy);
    pump(250);
}

/// Waits (real time, up to 8 s) until no solve runs, so a late refresh does not overwrite what a
/// state sets on the models afterwards.
fn wait_solved(app: &HarnessApp) {
    let editor = app.ui().global::<EditorModel>();
    let _ = wait_until(Duration::from_secs(8), || !editor.get_solve_running());
    pump(300);
}

// ---------------------------------------------------------------------------------------------
// Opens used by `overlay_states.rs`
// ---------------------------------------------------------------------------------------------

/// The Optimize tab with the custom objective (the last preset: the three weight boxes and the
/// Yield and Tone sliders) and the angle ranges open. Rust builds the ranges table in
/// `ranges_toggled`, which the button calls after flipping `ranges_open`; the flag alone leaves
/// the table empty and the Min and Max fields absent.
pub(super) fn optimize_ranges_custom(a: &HarnessApp) {
    inspector(a, 2);
    let optimize = a.ui().global::<OptimizeModel>();
    let last = i32::try_from(optimize.get_preset_labels().row_count()).unwrap_or(0) - 1;
    if last >= 0 {
        optimize.set_preset_index(last);
        optimize.invoke_preset_changed(last);
    }
    optimize.set_ranges_open(true);
    optimize.invoke_ranges_toggled(true);
    pump(250);
}

/// The Optimize tab in the Advanced interface with "Keep the Design's Look (Angles Only)" ticked,
/// the first row of WHAT MAY CHANGE. The model flag is set the way the session start sets it.
pub(super) fn optimize_look_kept(a: &HarnessApp) {
    inspector(a, 2);
    a.ui().global::<OptimizeModel>().set_keep_look(true);
    pump(250);
}

/// One candidate row of a finished run, already formatted, with the look chip of `look_state`
/// (1 kept, 2 changed).
fn look_candidate_row(
    rank: &str,
    look_state: i32,
    look_label: &str,
    look_tooltip: &str,
) -> OptimizeCandidateRow {
    OptimizeCandidateRow {
        rank: rank.into(),
        score: "0.512".into(),
        windowing: "4.1".into(),
        brilliance: "81.2".into(),
        extinction: "9.0".into(),
        yield_loss: "21.0".into(),
        changed: "2 tiers".into(),
        look_state,
        look_label: look_label.into(),
        look_tooltip: look_tooltip.into(),
        ..OptimizeCandidateRow::default()
    }
}

/// The Optimize tab of a free run (the switch off) with a finished result list: a candidate that
/// keeps the look and one that changed it, whose chip says "Look changed" and whose tooltip lists
/// what moved. The rows are set through the model, as the list is filled by a long search on the
/// render thread; no run is behind them, so picking a row selects nothing.
pub(super) fn optimize_look_changed_badge(a: &HarnessApp) {
    inspector(a, 2);
    let optimize = a.ui().global::<OptimizeModel>();
    optimize.set_keep_look(false);
    optimize.set_baseline_row(look_candidate_row("Start", 0, "", ""));
    optimize.set_candidate_rows(ModelRc::new(VecModel::from(vec![
        look_candidate_row(
            "1",
            1,
            "Look kept",
            "Every facet keeps its share within a fifth and the rows keep their order.",
        ),
        look_candidate_row(
            "2",
            2,
            "Look changed",
            "Girdle Mains: share +46 %\nRows reordered: Break and Main\nTable +9 points",
        ),
    ])));
    optimize.set_has_results(true);
    pump(300);
}

/// The verdict popover with a reason about a tier (its "Show") and a reason with a Fix. The badge
/// exists only once a first verdict landed (`VerdictModel.level >= 0`), so the state waits for
/// it. The template's own reasons are kept; the two kinds of row are added when the template has
/// none (a Fix of a reason Rust does not hold answers with an info toast, "There is no such
/// reason.").
pub(super) fn verdict_with_reasons(a: &HarnessApp) {
    edit_tab(a);
    wait_solved(a);
    let verdict = a.ui().global::<VerdictModel>();
    let _ = wait_until(Duration::from_secs(10), || {
        verdict.get_level() >= 0 && !verdict.get_busy() && !verdict.get_stale()
    });
    write_reasons(&verdict);
    let word = verdict.get_word();
    if press(a, &format!("Overall Verdict: {word}"), None) {
        coverage::record_site_id("EditorStatusStrip::verdict-badge-l628");
    }
    // A new verdict can land at any moment: `verdict::on_solved` runs after every background
    // solve and after every finished solid-preview replan, and either can happen while the pass
    // presses the popover's controls. It replaces the reasons (the Fix row goes) or marks them
    // stale (the Fix button waits). A timer therefore puts the rows back while this window lives.
    keep_reasons(a);
    pump(300);
}

thread_local! {
    /// The timer of [`keep_reasons`]; replaced by every Verdict popover state that opens.
    static REASON_KEEPER: std::cell::RefCell<Option<slint::Timer>> =
        const { std::cell::RefCell::new(None) };
}

/// Every 100 ms, writes the two kinds of row back into the verdict when a newer verdict took them
/// away, and marks it current. While the Fix row is still there only the flags are reset, because
/// a new reasons model rebuilds the popover's rows and would drop a Fix button between its lookup
/// and its press. The timer holds a weak handle: once the window is gone it does nothing until the
/// next state replaces it.
fn keep_reasons(a: &HarnessApp) {
    let ui = a.ui().as_weak();
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(100),
        move || {
            let Some(ui) = ui.upgrade() else {
                return;
            };
            let verdict = ui.global::<VerdictModel>();
            let has_fix = verdict
                .get_reasons()
                .iter()
                .any(|reason| !reason.fix_label.is_empty());
            if !has_fix {
                write_reasons(&verdict);
            } else if verdict.get_stale() || verdict.get_busy() {
                verdict.set_stale(false);
                verdict.set_busy(false);
            }
        },
    );
    REASON_KEEPER.with(|keeper| *keeper.borrow_mut() = Some(timer));
}

/// Adds the two kinds of row to the verdict's reasons when missing and shows it as current.
fn write_reasons(verdict: &VerdictModel<'_>) {
    let mut reasons: Vec<VerdictReasonData> = verdict.get_reasons().iter().collect();
    if !reasons.iter().any(|r| r.tier >= 0) {
        reasons.push(VerdictReasonData {
            level: 1,
            text: "Tier 1 meets its neighbour at a shallow angle.".into(),
            tier: 0,
            fix_label: "".into(),
            fix_hint: "".into(),
        });
    }
    if !reasons.iter().any(|r| !r.fix_label.is_empty()) {
        reasons.push(VerdictReasonData {
            level: 1,
            text: "Tier 1 is not on a whole tooth.".into(),
            tier: 0,
            fix_label: "Snap to Teeth".into(),
            fix_hint: "Move the tier to the nearest whole tooth.".into(),
        });
    }
    verdict.set_reasons(ModelRc::new(VecModel::from(reasons)));
    if verdict.get_level() < 0 {
        verdict.set_level(1);
        verdict.set_word("Check".into());
    }
    verdict.set_stale(false);
    verdict.set_busy(false);
}

/// "Pin" of the Deep Solve table: there is no Deep Solve run (a long job), so the press answers
/// "No verified mast recorded" as an error toast; it is made once by the open function instead.
pub(super) const DENY_PIN: &[DenyRule] = &[deny(
    DenyMatch::StartsWith,
    "pin tier",
    "needs a finished Deep Solve run (long job); pressed once by the state's open function",
)];

/// The one manufacturability warning the status details state lists; it is also the label of
/// the popup's warning button.
pub(super) const DETAILS_WARNING: &str = "Tier 1 has a facet narrower than 0.1 mm.";

/// Fills the models behind the status details popup (deep-solve row, warning, suggestion and
/// saved path). A solve that ends late rewrites some of them, so the state fills them again.
fn fill_status_details(ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    editor.set_deep_solve_tier_rows(ModelRc::new(VecModel::from(vec![DeepSolveTierRow {
        tier_number: "#1".into(),
        name: "".into(),
        before_mast: "1.0000".into(),
        after_mast: "1.0213".into(),
        delta: "+0.0213".into(),
    }])));
    editor.set_manufacturability_warnings(strings(&[DETAILS_WARNING]));
    editor.set_manufacturability_warning_tiers(ModelRc::new(VecModel::from(vec![0])));
    let material = ui
        .global::<ViewportModel>()
        .get_material_options()
        .row_data(1)
        .unwrap_or_else(|| "Sapphire".into());
    editor.set_material_suggestion_name(material.clone());
    editor.set_material_suggestion_text(format!("The catalog says {material}.").into());
    if let Ok(dir) = std::env::current_dir() {
        let saved = dir.join("harness_saved.psdd");
        editor.set_last_saved_path(saved.to_string_lossy().as_ref().into());
        editor.set_last_saved_label("harness_saved.psdd".into());
    }
}

thread_local! {
    /// The timer of [`keep_status_details`]; replaced by every Details state that opens.
    static DETAILS_KEEPER: std::cell::RefCell<Option<slint::Timer>> =
        const { std::cell::RefCell::new(None) };
}

/// Every 100 ms, fills the status details models again when a solid-preview frame rewrote the
/// warning list (`push_warning_list`) and took the warning button away. Like [`keep_reasons`] it
/// holds a weak handle: once the window is gone (the next restore relaunches the app) it does
/// nothing until the next Details state replaces it.
fn keep_status_details(a: &HarnessApp) {
    let ui = a.ui().as_weak();
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(100),
        move || {
            let Some(ui) = ui.upgrade() else {
                return;
            };
            let warnings = ui.global::<EditorModel>().get_manufacturability_warnings();
            if warnings.row_data(0).as_deref() != Some(DETAILS_WARNING) {
                fill_status_details(&ui);
            }
        },
    );
    DETAILS_KEEPER.with(|keeper| *keeper.borrow_mut() = Some(timer));
}

/// The status strip's Details popup with every section it can show filled (see
/// [`fill_status_details`]), open and listing the warning button and the Pin button.
pub(super) fn status_details_filled(a: &HarnessApp) {
    edit_tab(a);
    // The design's own first solve can take long on a slow machine; its end rewrites the
    // warning and the rows, so it comes first. The timer then keeps them for the pass.
    wait_solved(a);
    fill_status_details(a.ui());
    keep_status_details(a);
    pump(250);
    press(a, "Details", None);
    let listed = || a.main_view().has(DETAILS_WARNING) && a.main_view().has("Pin Tier #1");
    let _ = wait_until(Duration::from_secs(10), listed);
    if press(a, "Pin Tier #1", None) {
        a.ui().set_toast_visible(false);
    }
}

// ---------------------------------------------------------------------------------------------
// Library
// ---------------------------------------------------------------------------------------------

fn library_states() -> Vec<State> {
    vec![
        State {
            name: "Files tab, attachments of the selected design",
            base: Base::Library,
            scope: Some("AttachmentsView"),
            deny: NONE,
            open: |a| {
                // An imported .asc keeps the file as an attachment: Save / Export writes it to
                // ./exports/ (the profile's working directory), Copy URL goes to the captured
                // clipboard.
                main_window::select_top_tab_model(a, 2);
                let library = a.ui().global::<LibraryModel>();
                let _ = wait_until(Duration::from_secs(10), || {
                    library.get_current_files().row_count() > 0
                });
                pump(250);
            },
        },
        State {
            name: "Filters popup, RI match, a tag and a tilt filter",
            base: Base::Library,
            scope: Some("FilterPanel"),
            deny: super::overlay_states::DENY_FILTERS,
            open: filters_filled,
        },
    ]
}

/// The Advanced Filters popup with the RI match on (its sliders and "Use Current Material"), a
/// tag in the vocabulary (its chip) and one tilt-performance filter (its remove button). The
/// header button reads "Filters (A Filter Is On)" once a filter is on, so it is pressed by that
/// label first.
fn filters_filled(a: &HarnessApp) {
    let library = a.ui().global::<LibraryModel>();
    if let Some(row) = library.get_diagram_list().row_data(0) {
        library.invoke_add_tag_to_entry(row.id, "harness".into());
        let _ = wait_until(Duration::from_secs(8), || {
            library.get_all_tags().row_count() > 0
        });
    }
    library.invoke_performance_filter_add(PerformanceFilterRow {
        metric_index: 2,
        bound_index: 0,
        threshold_pct: 20.0,
        tilt_radius_deg: 45.0,
        aggregate_index: 0,
    });
    library.set_ri_tolerance_enabled(true);
    library.invoke_filters_changed();
    let _ = wait_until(Duration::from_secs(5), || {
        library.get_performance_filters().row_count() > 0
    });
    pump(250);
    if !press(a, "Filters (A Filter Is On)", None) {
        press(a, "Filters", None);
    }
}

// ---------------------------------------------------------------------------------------------
// Dialogs
// ---------------------------------------------------------------------------------------------

const DENY_RECOVER: &[DenyRule] = &[deny(
    DenyMatch::Exact,
    "recover",
    "opens the recovery file, which is no design here (Recover is driven by startup_restore_prompt)",
)];

const DENY_COMPARE_WINDOW: &[DenyRule] = &[deny(
    DenyMatch::Contains,
    "compare visually",
    "GPU render: opens the Compare window, which renders both designs",
)];

fn dialog_states() -> Vec<State> {
    Vec::from([
        State {
            name: "Write question with Don't Ask Again",
            base: Base::Design,
            scope: Some("ConfirmActionDialog"),
            deny: NONE,
            open: write_question_dont_ask,
        },
        State {
            name: "Startup question about a leftover autosave",
            base: Base::Startup,
            scope: Some("ConfirmActionDialog"),
            deny: DENY_RECOVER,
            open: |a| {
                // Only a leftover AUTOSAVE offers Delete; the file is made in the profile.
                let Ok(dir) = std::env::current_dir() else {
                    return;
                };
                let path = dir.join("harness_autosave.psdd");
                let _ = std::fs::write(&path, "harness autosave");
                let editor = a.ui().global::<EditorModel>();
                editor.set_startup_restore_is_autosave(true);
                editor.set_startup_restore_path(path.to_string_lossy().as_ref().into());
                pump(250);
            },
        },
        State {
            name: "Cutting mode, second step after the reset question",
            base: Base::Design,
            scope: Some("CuttingModeScreen"),
            deny: NONE,
            open: cutting_second_step,
        },
        State {
            name: "Export dialog, custom size and a saved lighting",
            base: Base::Design,
            scope: Some("ExportDialog"),
            deny: NONE,
            open: export_custom_size,
        },
        #[cfg(feature = "adaptive-sampling")]
        State {
            name: "Export dialog, adaptive sampling on",
            base: Base::Design,
            scope: Some("ExportDialog"),
            deny: NONE,
            open: export_adaptive,
        },
        State {
            name: "Export dialog, path cache on",
            base: Base::Design,
            scope: Some("ExportDialog"),
            deny: NONE,
            open: export_path_cache,
        },
        #[cfg(feature = "beam")]
        State {
            name: "Export dialog, beam tracing on",
            base: Base::Design,
            scope: Some("ExportDialog"),
            deny: NONE,
            open: export_beam,
        },
        #[cfg(feature = "beam")]
        State {
            name: "Export dialog, beam tracing on, keep beams on",
            base: Base::Design,
            scope: Some("ExportDialog"),
            deny: NONE,
            open: export_keep_beams,
        },
        #[cfg(feature = "beam")]
        State {
            name: "Export dialog, Ray-Traced, beam tracing off for the renderer",
            base: Base::Design,
            scope: Some("ExportDialog"),
            deny: NONE,
            open: export_beam_ray_traced,
        },
        State {
            name: "Compare to Baseline",
            base: Base::Design,
            scope: Some("RetargetDialog"),
            deny: DENY_COMPARE_WINDOW,
            open: compare_to_snapshot,
        },
        State {
            name: "Material editor, color editor solved",
            base: Base::Design,
            scope: Some("MaterialEditorDialog"),
            deny: NONE,
            open: color_editor_solved,
        },
    ])
}

/// The "not a closed solid, write anyway?" kind of question, with its Don't Ask Again box.
/// Nothing waits on it, so Write Anyway and Cancel only close it.
fn write_question_dont_ask(a: &HarnessApp) {
    edit_tab(a);
    let editor = a.ui().global::<EditorModel>();
    editor.set_write_confirm_heading("Write Anyway?".into());
    editor.set_write_confirm_message("The stone is not a closed solid.".into());
    editor.set_write_confirm_primary_label("Write Anyway".into());
    editor.set_write_confirm_show_dont_ask(true);
    editor.set_write_confirm_open(true);
    pump(250);
}

/// Cutting mode on its second step (Previous is enabled from there). The reset question replaces
/// the step buttons while it is open, so its two answers are pressed here first, the way a user
/// answers it: "Keep My Marks", then the question again and "Reset".
fn cutting_second_step(a: &HarnessApp) {
    edit_tab(a);
    open_cutting_mode(a);
    let cutting = a.ui().global::<CuttingModeModel>();
    cutting.set_confirm_reset(true);
    pump(200);
    press_in_scope(a, "CuttingModeScreen", "Keep My Marks");
    cutting.set_confirm_reset(true);
    pump(200);
    press_in_scope(a, "CuttingModeScreen", "Reset");
    cutting.invoke_next();
    let _ = wait_until(Duration::from_secs(5), || cutting.get_has_previous());
    pump(200);
}

/// The still export dialog on the Custom size (the Width and Height boxes) with a saved lighting
/// in its "Also Render With Saved Lighting" list. Opening the dialog reseeds the size and the
/// lighting list from the settings (`ExportModel.is_open` -> `populate_fanout_presets`), so both
/// are set after the opener: the size through its "Custom" pill.
fn export_custom_size(a: &HarnessApp) {
    let viewport = a.ui().global::<ViewportModel>();
    viewport.invoke_save_lighting_preset("Harness lighting".into());
    let _ = wait_until(Duration::from_secs(5), || {
        viewport
            .get_lighting_presets()
            .iter()
            .any(|preset| !preset.built_in)
    });
    design_tab(a);
    let export = a.ui().global::<ExportModel>();
    export.set_is_open(true);
    pump(300);
    if !press_in_scope(a, "ExportDialog", "Custom") {
        export.set_selected_size_preset(2);
    }
    if export.get_fanout_presets().row_count() == 0 {
        export.set_fanout_presets(ModelRc::new(VecModel::from(vec![LightingPresetItem {
            name: "Harness lighting".into(),
            built_in: false,
            export_usable: true,
            has_env_map: false,
            selected: false,
        }])));
    }
    pump(250);
}

/// The still export dialog with "Adaptive Sampling" ticked, which shows the "Target Noise" combo.
/// Opening the dialog reseeds its controls from the settings, so the box is ticked after the
/// opener, as the size is in [`export_custom_size`].
#[cfg(feature = "adaptive-sampling")]
fn export_adaptive(a: &HarnessApp) {
    design_tab(a);
    let export = a.ui().global::<ExportModel>();
    export.set_is_open(true);
    pump(300);
    export.set_adaptive_sampling(true);
    pump(250);
}

/// The still export dialog with "Path Cache" ticked, which shows the "Keep for Re-Renders" box.
/// Opening the dialog reseeds its controls from the settings, so the box is ticked after the
/// opener, as in [`export_custom_size`].
fn export_path_cache(a: &HarnessApp) {
    design_tab(a);
    let export = a.ui().global::<ExportModel>();
    export.set_is_open(true);
    pump(300);
    export.set_path_cache_available(true);
    export.set_path_cache(true);
    pump(250);
}

/// The still export dialog with "Beam Tracing (Faceted Stones)" ticked. Opening the dialog
/// reseeds its controls from the settings, so the box is ticked after the opener, as in
/// [`export_custom_size`].
#[cfg(feature = "beam")]
fn export_beam(a: &HarnessApp) {
    design_tab(a);
    let export = a.ui().global::<ExportModel>();
    export.set_is_open(true);
    pump(300);
    export.set_beam(true);
    pump(250);
}

/// The still export dialog with "Beam Tracing (Faceted Stones)" and "Keep Beams for Re-Renders"
/// both ticked (set after the opener, which reseeds the controls).
#[cfg(feature = "beam")]
fn export_keep_beams(a: &HarnessApp) {
    design_tab(a);
    let export = a.ui().global::<ExportModel>();
    export.set_is_open(true);
    pump(300);
    export.set_beam_available(true);
    export.set_beam(true);
    export.set_keep_beams(true);
    pump(250);
}

/// The still export dialog with the Ray-Traced renderer chosen and the beam box ticked: the box
/// is greyed out and the note says it needs the Path-Traced renderer.
#[cfg(feature = "beam")]
fn export_beam_ray_traced(a: &HarnessApp) {
    design_tab(a);
    let export = a.ui().global::<ExportModel>();
    export.set_is_open(true);
    pump(300);
    export.set_engine_index(1);
    export.set_beam(true);
    pump(250);
}

/// The "Compare to Baseline" panel (the Retarget dialog's other face): a Baseline set, one
/// tier nudged, then the command bar's Compare to Baseline. The Baseline is stored after a
/// background solve, so each step is waited for.
fn compare_to_snapshot(a: &HarnessApp) {
    edit_tab(a);
    wait_solved(a);
    let editor = a.ui().global::<EditorModel>();
    editor.invoke_snapshot_design();
    if !wait_until(Duration::from_secs(30), || editor.get_has_snapshot()) {
        return;
    }
    let _ = super::super::dialogs::nudge_first_tier(a.ui());
    wait_solved(a);
    let retarget = a.ui().global::<RetargetModel>();
    open_comparison(a);
    // The panel's two header buttons are pressed as a user does: the help button's accessible
    // label is "Help: " plus its hint. Closing ends the panel, so it is opened again to leave it
    // open for the sweep.
    if retarget.get_compare_open() {
        press(
            a,
            "Help: Open the manual page on comparing a design with its snapshot",
            None,
        );
        pump(300);
        if !retarget.get_compare_open() {
            open_comparison(a);
        }
        if press(a, "Close the snapshot comparison", None) {
            open_comparison(a);
        }
    }
}

/// Opens the snapshot comparison by pressing the command bar's Compare button (enabled only with
/// a held snapshot), then waits for the panel; the model command stands in when the button is not
/// showing (the Simple interface leaves it out).
fn open_comparison(a: &HarnessApp) {
    let retarget = a.ui().global::<RetargetModel>();
    if retarget.get_compare_open() {
        return;
    }
    // Compare is an item of the Baseline menu: open the menu, then press the item.
    let _ = press(a, "Baseline", None);
    if !press(a, "Compare", None) {
        a.ui().global::<EditorModel>().invoke_compare_to_snapshot();
    }
    let _ = wait_until(Duration::from_secs(15), || retarget.get_compare_open());
    pump(250);
}

/// The material editor's color editor ("Pick...") once its first solve landed, scrolled to its
/// end: Apply Color is enabled only with a solution, and it sits at the bottom of the dialog's
/// capped scroll area. A uniaxial or biaxial material of the dialog shows one row per direction
/// (`BodyColorEditorModel.dialog_character_idx`); the solve lands for all of them before
/// `has_solution` is set.
fn color_editor_solved(a: &HarnessApp) {
    edit_tab(a);
    a.ui()
        .global::<ViewportModel>()
        .set_material_editor_open(true);
    pump(300);
    press(a, "Pick\u{2026}", None);
    let colour = a.ui().global::<BodyColorEditorModel>();
    let _ = wait_until(Duration::from_secs(30), || {
        colour.get_has_solution() && !colour.get_busy()
    });
    scroll_scope(a, "MaterialEditorDialog", 0.0, -4000.0);
}

// ---------------------------------------------------------------------------------------------
// Panels
// ---------------------------------------------------------------------------------------------

const DENY_VIDEO: &[DenyRule] = &[
    deny(
        DenyMatch::Contains,
        "start video export",
        "long job: renders every frame of the sweep",
    ),
    deny(
        DenyMatch::Contains,
        "add to queue",
        "queues a long video job",
    ),
    deny(
        DenyMatch::Contains,
        "run in background",
        "long job: the running video export",
    ),
    deny(
        DenyMatch::Contains,
        "re-render",
        "long job: renders the tilt curve on the GPU",
    ),
];

fn panel_states() -> Vec<State> {
    Vec::from([
        State {
            name: "Parameters: Lighting, reset question",
            base: Base::Design,
            scope: Some("ParametersPanel"),
            deny: NONE,
            open: |a| {
                // In the Advanced interface the Viewer fold card exists: surface glare under 100 %
                // and the head shadow off 16 degrees show the two sliders' "Reset to ..." links
                // (the card opens by itself when a value is off its default); "Reset This Tab"
                // opens Confirm and
                // Cancel. "Save Current…" (the SAVED LIGHTINGS title) opens the name row
                // (SaveNameRow's field) with the "Include the camera pose" switch.
                let settings = a.ui().global::<SettingsModel>();
                settings.set_surface_glare_pct(50.0);
                settings.set_head_shadow_deg(8.0);
                parameters(a, 1);
                press_in_scope(a, "ParametersPanel", "Reset This Tab");
                press_in_scope(a, "ParametersPanel", "Save Current\u{2026}");
            },
        },
        State {
            name: "Parameters: Stone, previewing another material",
            base: Base::Design,
            scope: Some("ParametersPanel"),
            deny: NONE,
            open: |a| {
                // A viewport material that is not the design's is a preview: the amber badge
                // with "Back to Design" and the preview's own color control. Its body color
                // "Choose Color..." is the last row of the keyed list (the material's own color,
                // its variants, the generic colors of an isotropic stone, then Custom), so the
                // index is taken from the row count. Rust clears `c_axis_override_available` for
                // an isotropic material, so it is set here for a birefringent one.
                parameters(a, 0);
                let settings = a.ui().global::<SettingsModel>();
                settings.set_c_axis_override_available(true);
                settings.set_c_axis_override_enabled(true);
                a.ui()
                    .global::<ViewportModel>()
                    .set_viewport_material_linked(false);
                let editor = a.ui().global::<EditorModel>();
                let custom =
                    i32::try_from(editor.get_body_color_options().row_count()).unwrap_or(1) - 1;
                editor.set_body_color_index(custom.max(0));
                pump(250);
            },
        },
        State {
            name: "Parameters: Stone, library design on the viewport",
            base: Base::Library,
            scope: Some("ParametersPanel"),
            deny: NONE,
            open: |a| {
                // The Stone tab's library branch ("Show the Library Design As", its color) is
                // shown while the picture shows a library design (`view_owner` 2). Rust sets the
                // owner when the row's planes land, so the state sets it after that: the base's
                // click opened the row for editing, and the picture goes back to the row.
                parameters(a, 0);
                let viewport = a.ui().global::<ViewportModel>();
                viewport.set_view_owner(2);
                viewport.set_shows_editor_design(false);
                pump(250);
            },
        },
        State {
            name: "Performance graph, video settings, middle",
            base: Base::Design,
            scope: Some("PerformanceGraphDialog"),
            deny: DENY_VIDEO,
            open: |a| video_section_scrolled(a, -450.0),
        },
        State {
            name: "Performance graph, video settings, end",
            base: Base::Design,
            scope: Some("PerformanceGraphDialog"),
            deny: DENY_VIDEO,
            open: |a| video_section_scrolled(a, -4000.0),
        },
        #[cfg(feature = "adaptive-sampling")]
        State {
            name: "Performance graph, video settings, adaptive sampling on",
            base: Base::Design,
            scope: Some("PerformanceGraphDialog"),
            deny: DENY_VIDEO,
            open: |a| video_section_adaptive(a, -1200.0),
        },
        State {
            name: "Performance graph, video settings, path cache on",
            base: Base::Design,
            scope: Some("PerformanceGraphDialog"),
            deny: DENY_VIDEO,
            open: |a| video_section_path_cache(a, -1200.0),
        },
        #[cfg(feature = "beam")]
        State {
            name: "Performance graph, video settings, beam tracing on",
            base: Base::Design,
            scope: Some("PerformanceGraphDialog"),
            deny: DENY_VIDEO,
            open: |a| video_section_beam(a, -1200.0),
        },
    ])
}

/// The tilt dialog with "Export Tilt Video" expanded on the Custom resolution with the values
/// overlay on, its body scrolled by `dy`. The dialog's body scrolls, so the fields below its start
/// are outside the clip until scrolled. The settings are written after the dialog opens.
fn video_section_scrolled(a: &HarnessApp, dy: f32) {
    edit_tab(a);
    a.ui().global::<TiltModel>().invoke_toggle_dialog();
    pump(300);
    let video = a.ui().global::<TiltVideoExportModel>();
    video.set_resolution_preset(video.invoke_custom_resolution_index());
    video.set_show_values(true);
    press_in_scope(a, "PerformanceGraphDialog", "Export Tilt Video");
    pump(250);
    scroll_scope(a, "PerformanceGraphDialog", 0.0, dy);
}

/// The tilt dialog with "Export Tilt Video" expanded and "Adaptive Sampling" ticked, which shows
/// the "Target Noise" combo, its body scrolled by `dy` to the Quality block.
#[cfg(feature = "adaptive-sampling")]
fn video_section_adaptive(a: &HarnessApp, dy: f32) {
    edit_tab(a);
    a.ui().global::<TiltModel>().invoke_toggle_dialog();
    pump(300);
    let video = a.ui().global::<TiltVideoExportModel>();
    video.set_adaptive_sampling(true);
    press_in_scope(a, "PerformanceGraphDialog", "Export Tilt Video");
    pump(250);
    scroll_scope(a, "PerformanceGraphDialog", 0.0, dy);
}

/// The tilt dialog with "Export Tilt Video" expanded and "Beam Tracing (Faceted Stones)" ticked,
/// its body scrolled by `dy` to the Quality block.
#[cfg(feature = "beam")]
fn video_section_beam(a: &HarnessApp, dy: f32) {
    edit_tab(a);
    a.ui().global::<TiltModel>().invoke_toggle_dialog();
    pump(300);
    let video = a.ui().global::<TiltVideoExportModel>();
    video.set_path_cache_available(true);
    video.set_beam_available(true);
    video.set_beam(true);
    press_in_scope(a, "PerformanceGraphDialog", "Export Tilt Video");
    pump(250);
    scroll_scope(a, "PerformanceGraphDialog", 0.0, dy);
}

/// The tilt dialog with "Export Tilt Video" expanded and "Path Cache" ticked, which shows the
/// "Keep Path Cache for This Video" box, its body scrolled by `dy` to the Quality block.
fn video_section_path_cache(a: &HarnessApp, dy: f32) {
    edit_tab(a);
    a.ui().global::<TiltModel>().invoke_toggle_dialog();
    pump(300);
    let video = a.ui().global::<TiltVideoExportModel>();
    video.set_path_cache_available(true);
    video.set_path_cache(true);
    press_in_scope(a, "PerformanceGraphDialog", "Export Tilt Video");
    pump(250);
    scroll_scope(a, "PerformanceGraphDialog", 0.0, dy);
}
