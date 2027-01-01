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
//!   table sideways): a control scrolled out of the clip is not enumerated, so it is scrolled to
//!   with `support::driving::scroll_to`;
//! * the export dialog reseeds its size when it opens, so the size is chosen after the opener;
//! * private flags that only a press sets (the Parameters reset question, the cutting-mode reset
//!   question, the video section) are reached by pressing their opener here.

use super::{
    super::{Piece, dialogs, existing_install, main_window},
    common,
    overlay_states::{
        Base, NONE, Scope, State, deny, design_tab, edit_tab, list_of, open_cutting_mode,
        open_popup, open_with, press_until, press_within, seen, state, to_mark, wait_solved,
    },
    overlays,
    state_pieces,
};
use crate::support::{
    Ctx, HarnessApp,
    app::pump,
    driving, effects, reach,
    smoke::{DenyMatch, DenyRule},
    waits::WORKER,
};
use pleochroma_cut::{
    BodyColorEditorModel, CuttingModeModel, DeepSolveTierRow, EditorModel, ExportModel,
    LibraryModel, MainWindow, PerformanceFilterRow, RetargetModel, ViewportModel,
    harness_effects::judges::states::replaced_entry, harness_routes::control::Control,
    harness_support,
};
use slint::{ComponentHandle, Model};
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
    all.push(Piece::new(
        "coverage_compare_to_baseline",
        existing_install,
        compare_closed_and_opened_again,
    ));
    all.push(Piece::new(
        "coverage_verdict_fix",
        existing_install,
        verdict_fix,
    ));
    all
}

/// A template design in the tall window of the passes; `false` with a finding `check`.
fn launched(ctx: &mut Ctx<'_>, check: &str) -> bool {
    if let Err(why) = overlays::launch_base(&mut *ctx.app, ctx.profile, &ctx.seed, Base::Design) {
        ctx.expect(false, check, why);
        return false;
    }
    ctx.app.set_size(overlays::TALL.0, overlays::TALL.1);
    true
}

/// Close of the Baseline comparison closes it, and it opens again against the same Baseline.
fn compare_closed_and_opened_again(ctx: &mut Ctx<'_>) {
    if !launched(ctx, "compare-to-baseline") {
        return;
    }
    if let Err(why) = close_and_reopen(ctx.app) {
        ctx.expect(false, "compare-to-baseline", why);
    }
    ctx.check_health("Compare to Baseline, closed and opened again");
}

fn close_and_reopen(a: &HarnessApp) -> Result<(), String> {
    compare_to_baseline(a)?;
    let retarget = a.ui().global::<RetargetModel>();
    let label = retarget.get_compare_label();
    press_until(
        a,
        Control::named("Close the Baseline comparison"),
        "the comparison is closed",
        || !retarget.get_compare_open(),
    )?;
    open_comparison(a)?;
    let again = retarget.get_compare_label();
    if again != label {
        return Err(format!("the comparison opens with {again:?}, not {label:?}"));
    }
    press_until(
        a,
        Control::named("Help: Open the manual page on comparing a design with its Baseline"),
        "the Help window opens",
        || harness_support::help_window().is_some(),
    )
}

/// The Fix of the verdict popover repairs the design in one undo step.
fn verdict_fix(ctx: &mut Ctx<'_>) {
    if !launched(ctx, "verdict-fix") {
        return;
    }
    if let Err(why) = snap_and_undo(ctx.app) {
        ctx.expect(false, "verdict-fix", why);
    }
    ctx.check_health("verdict fix");
}

fn snap_and_undo(a: &HarnessApp) -> Result<(), String> {
    verdict_with_reasons(a)?;
    let editor = a.ui().global::<EditorModel>();
    let crown = || {
        editor
            .get_tiers()
            .iter()
            .find(|tier| tier.name.as_str() == "Crown Main")
            .map_or_default(|tier| tier.indices_full.to_string())
    };
    press_until(
        a,
        Control::starting("Snap to Teeth for Reason "),
        "Crown Main is on its teeth again",
        || {
            let list = crown();
            replaced_entry(&list, "12", "12").is_some() && !list.contains("12.4")
        },
    )?;
    editor.invoke_undo();
    reach("Undo brings 12.4 back", WORKER, || crown().contains("12.4"))
}

// ---------------------------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------------------------

/// Unfolds the library list when the window put it on its rail. At 1366 px the Design place's
/// auto-collapse rule (`library_wants_auto_collapse` in `window_state.slint`) folds the library,
/// and `DiagramListView` (rows, hover menu, tags, filter bar) is then not instantiated. The rail's
/// own button is pressed, then the layout is nudged so the rows are instantiated.
///
/// # Errors
///
/// The library stayed folded.
pub(super) fn library_list_open(app: &HarnessApp) -> Result<(), String> {
    let library = app.ui().global::<LibraryModel>();
    if library.get_panel_collapsed() {
        press_until(
            app,
            Control::named("Show the Library List"),
            "the library list is unfolded",
            || !library.get_panel_collapsed(),
        )?;
    }
    let window = app.ui().window();
    let size = window.size().to_logical(window.scale_factor());
    window.set_size(slint::LogicalSize::new(size.width, size.height + 1.0));
    pump(30);
    window.set_size(size);
    pump(250);
    Ok(())
}

// The panel states of the `reach-panels` group.
mod panels;

use panels::panel_states;

// The opens of the Optimize tab and the verdict popover (used by `overlay_states.rs`).
mod opens;

pub(super) use opens::{
    optimize_look_changed_badge, optimize_look_kept, optimize_ranges_custom, verdict_with_reasons,
};

/// "Pin" of the Deep Solve table: there is no Deep Solve run (a long job), so the press answers
/// with a warning that Deep Solve has to run again; it is made once by the open function instead.
pub(super) const DENY_PIN: &[DenyRule] = &[deny(
    DenyMatch::StartsWith,
    "pin tier",
    "needs a finished Deep Solve run (long job); pressed once by the state's open function",
)];

/// The start of what "Pin" answers without a Deep Solve run; the status details state expects it.
pub(super) const PIN_REFUSAL: &str =
    "The design or verification targets changed. Run Deep Solve again.";

/// The first manufacturability warning of the design that names a tier, with that tier's index.
/// Its text is also the label of the warning's button in the status details popup.
pub(super) fn details_warning(ui: &MainWindow) -> Option<(String, i32)> {
    let editor = ui.global::<EditorModel>();
    let tiers = editor.get_manufacturability_warning_tiers();
    editor
        .get_manufacturability_warnings()
        .iter()
        .enumerate()
        .find_map(|(index, text)| {
            let tier = tiers.row_data(index).filter(|&tier| tier >= 0)?;
            Some((text.to_string(), tier))
        })
}

/// Writes the deep-solve row and the material suggestion of the status details popup: they need
/// a long job and a library file without a material.
fn fill_long_job_rows(ui: &MainWindow) {
    effects::synthetic("deep-solve row and material suggestion");
    let editor = ui.global::<EditorModel>();
    editor.set_deep_solve_tier_rows(list_of(vec![DeepSolveTierRow {
        tier_number: "#1".into(),
        name: "".into(),
        before_mast: "1.0000".into(),
        after_mast: "1.0213".into(),
        delta: "+0.0213".into(),
    }]));
    let material = ui
        .global::<ViewportModel>()
        .get_material_options()
        .row_data(1)
        .unwrap_or_else(|| "Sapphire".into());
    editor.set_material_suggestion_name(material.clone());
    editor.set_material_suggestion_text(format!("The catalog says {material}.").into());
}

/// The Details popup of a design with a real warning (an index between two teeth) that was saved
/// once. The deep-solve row and the material suggestion are written: they need a long job and a
/// library file without a material. "Pin" is pressed once here.
///
/// # Errors
///
/// The design got no warning, the popup did not open with it and the Pin button, or Pin gave no
/// answer.
pub(super) fn status_details_filled(a: &HarnessApp) -> Result<(), String> {
    edit_tab(a);
    common::index_between_teeth(a.ui())?;
    common::save_design(a.ui(), "harness_details.psdd")?;
    common::settle_design(a.ui())?;
    reach("a warning names a tier", WORKER, || {
        details_warning(a.ui()).is_some()
    })?;
    fill_long_job_rows(a.ui());
    pump(250);
    open_popup(a, Control::named("Details"))?;
    let (warning, _) = details_warning(a.ui()).ok_or("the design has no warning")?;
    let listed = || a.main_view().has(&warning) && a.main_view().has("Pin Tier #1");
    reach(
        "the popup lists the warning and Pin",
        Duration::from_secs(10),
        listed,
    )?;
    let mark = harness_support::message_mark();
    let credit = driving::press(a, Control::named("Pin Tier #1"))?;
    let answered = reach("Pin is answered", WORKER, || {
        harness_support::messages_since(mark)
            .iter()
            .any(|message| message.text.starts_with(PIN_REFUSAL))
    });
    credit.judge(answered.is_ok());
    answered?;
    seen(a, Control::named(&warning))
}

// ---------------------------------------------------------------------------------------------
// Library
// ---------------------------------------------------------------------------------------------

fn library_states() -> Vec<State> {
    vec![
        state(
            "Files tab, attachments of the selected design",
            Base::Library,
            Scope::Component("AttachmentsView"),
            NONE,
            |a| {
                // An imported .asc keeps the file as an attachment: Save / Export writes it to
                // ./exports/ (the profile's working directory), Copy URL goes to the captured
                // clipboard.
                to_mark(a, Control::named("Save a Copy..."), |a| {
                    main_window::select_top_tab_model(a, 2);
                    let library = a.ui().global::<LibraryModel>();
                    reach(
                        "the design's files are listed",
                        Duration::from_secs(10),
                        || library.get_current_files().row_count() > 0,
                    )?;
                    pump(250);
                    Ok(())
                })
            },
        ),
        state(
            "Filters popup, RI match, a tag and a tilt filter",
            Base::Library,
            Scope::Popup("FilterPanel"),
            super::overlay_states::DENY_FILTERS,
            filters_filled,
        ),
    ]
}

/// The Advanced Filters popup with the RI match on (its sliders and "Use Current Material"), a
/// tag in the vocabulary (its chip) and one tilt-performance filter (its remove button). The
/// header button reads "Filters (A Filter Is On)" once a filter is on, so it is pressed by that
/// label first.
fn filters_filled(a: &HarnessApp) -> Result<(), String> {
    super::overlays::live_filter_ranges(a)?;
    to_mark(a, Control::starting("Remove This Tilt Filter: "), |a| {
        let library = a.ui().global::<LibraryModel>();
        let row = library
            .get_diagram_list()
            .row_data(0)
            .ok_or("the library lists no design")?;
        library.invoke_add_tag_to_entry(row.id, "harness".into());
        reach(
            "the tag is in the vocabulary",
            Duration::from_secs(8),
            || library.get_all_tags().row_count() > 0,
        )?;
        library.invoke_performance_filter_add(PerformanceFilterRow {
            metric_index: 2,
            bound_index: 0,
            threshold_pct: 20.0,
            tilt_radius_deg: 45.0,
            aggregate_index: 0,
        });
        // The lower edge is an exact starting point of the live slider's 0.001 grid.
        let center = library.invoke_ri_center_for(library.get_ri_bounds_min());
        library.set_ri_tolerance_center(center);
        library.set_ri_center_chosen(true);
        library.invoke_toggle_ri_match();
        reach("the tilt filter is on", Duration::from_secs(5), || {
            library.get_performance_filters().row_count() > 0
        })?;
        pump(250);
        open_popup(a, Control::starting("Filters"))
    })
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
        state(
            "Write question with Don't Ask Again",
            Base::Design,
            Scope::Component("ConfirmActionDialog"),
            NONE,
            write_question_dont_ask,
        ),
        state(
            "Startup question about a leftover autosave",
            Base::Startup,
            Scope::Component("ConfirmActionDialog"),
            DENY_RECOVER,
            leftover_autosave,
        ),
        state(
            "Cutting mode, second step after the reset question",
            Base::Design,
            Scope::Component("CuttingModeScreen"),
            NONE,
            cutting_second_step,
        ),
        state(
            "Export dialog, custom size and a saved lighting",
            Base::Design,
            Scope::Component("ExportDialog"),
            NONE,
            export_custom_size,
        ),
        #[cfg(feature = "adaptive-sampling")]
        state(
            "Export dialog, adaptive sampling on",
            Base::Design,
            Scope::Component("ExportDialog"),
            NONE,
            export_adaptive,
        ),
        state(
            "Export dialog, path cache on",
            Base::Design,
            Scope::Component("ExportDialog"),
            NONE,
            export_path_cache,
        ),
        state(
            "Compare to Baseline",
            Base::Design,
            Scope::Component("RetargetDialog"),
            DENY_COMPARE_WINDOW,
            compare_to_baseline,
        ),
        state(
            "Material editor, color editor solved",
            Base::Design,
            Scope::Component("MaterialEditorDialog"),
            NONE,
            color_editor_solved,
        ),
    ])
}

/// The "not a closed solid, write anyway?" kind of question, with its Don't Ask Again box.
/// Nothing waits on it, so Write Anyway and Cancel only close it.
fn write_question_dont_ask(a: &HarnessApp) -> Result<(), String> {
    to_mark(a, Control::named("Write Anyway"), |a| {
        edit_tab(a);
        let editor = a.ui().global::<EditorModel>();
        editor.set_write_confirm_heading("Write Anyway?".into());
        editor.set_write_confirm_message("The stone is not a closed solid.".into());
        editor.set_write_confirm_primary_label("Write Anyway".into());
        editor.set_write_confirm_show_dont_ask(true);
        editor.set_write_confirm_open(true);
        pump(250);
        Ok(())
    })
}

/// The startup question about a leftover autosave, the only kind that offers Delete.
fn leftover_autosave(a: &HarnessApp) -> Result<(), String> {
    let delete = Control::named("Delete").inside_component("ConfirmActionDialog");
    to_mark(a, delete, |a| {
        // The file is made in the profile.
        let dir = std::env::current_dir()
            .map_err(|error| format!("cannot find the working directory: {error}"))?;
        let path = dir.join("harness_autosave.psdd");
        std::fs::write(&path, "harness autosave")
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        let editor = a.ui().global::<EditorModel>();
        editor.set_startup_restore_is_autosave(true);
        editor.set_startup_restore_path(path.to_string_lossy().as_ref().into());
        pump(250);
        Ok(())
    })
}

/// Cutting mode on its second step (Previous is enabled from there). The reset question replaces
/// the step buttons while it is open, so its two answers are pressed here first, the way a user
/// answers it: "Keep My Marks", then the question again and "Reset".
fn cutting_second_step(a: &HarnessApp) -> Result<(), String> {
    let previous = Control::named("Previous").inside_component("CuttingModeScreen");
    to_mark(a, previous, |a| {
        edit_tab(a);
        open_cutting_mode(a)?;
        let cutting = a.ui().global::<CuttingModeModel>();
        cutting.set_confirm_reset(true);
        pump(200);
        press_until(
            a,
            Control::named("Keep My Marks").inside_component("CuttingModeScreen"),
            "the question is closed",
            || !cutting.get_confirm_reset(),
        )?;
        cutting.set_confirm_reset(true);
        pump(200);
        let mark = harness_support::message_mark();
        press_until(
            a,
            Control::named("Reset").inside_component("CuttingModeScreen"),
            "the marks are removed",
            || {
                harness_support::messages_since(mark).iter().any(|message| {
                    message
                        .text
                        .contains("Every mark for this design was removed.")
                })
            },
        )?;
        pump(200);
        cutting.invoke_next();
        reach("the second step is shown", Duration::from_secs(10), || {
            cutting.get_has_previous()
        })?;
        pump(200);
        press_until(a, previous, "the first step is shown", || {
            !cutting.get_has_previous()
        })?;
        press_until(
            a,
            Control::named("Next").inside_component("CuttingModeScreen"),
            "the second step is shown again",
            || cutting.get_has_previous(),
        )
    })
}

/// The name of the lighting the export state saves.
const EXPORT_LIGHTING: &str = "Harness lighting";

/// Saves a lighting under [`EXPORT_LIGHTING`] and marks it as usable for exports.
fn saved_export_lighting(a: &HarnessApp) -> Result<(), String> {
    let viewport = a.ui().global::<ViewportModel>();
    // Replaces: an earlier state may have saved the name.
    viewport.invoke_save_lighting(EXPORT_LIGHTING.into(), false, true);
    let saved = || {
        viewport
            .get_lighting_presets()
            .iter()
            .find(|preset| preset.name.as_str() == EXPORT_LIGHTING)
    };
    reach("the lighting is saved", Duration::from_secs(5), || {
        saved().is_some()
    })?;
    let preset = saved().ok_or("the lighting was not saved")?;
    viewport.invoke_toggle_preset_export_usable(preset.id, true);
    reach(
        "the lighting is usable in exports",
        Duration::from_secs(5),
        || saved().is_some_and(|preset| preset.export_usable),
    )
}

/// The still export dialog on the Custom size (the Width and Height boxes) with a saved lighting
/// in its "Also Render With Saved Lighting" list, which shows in the Advanced interface. Opening
/// the dialog reseeds the size from the settings (`ExportModel.is_open`), so the size is chosen
/// after the opener, through its "Custom" pill.
fn export_custom_size(a: &HarnessApp) -> Result<(), String> {
    let width = Control::named("Width in Pixels")
        .role(AccessibleRole::Spinbox)
        .inside_component("ExportDialog");
    to_mark(a, width, |a| {
        saved_export_lighting(a)?;
        design_tab(a);
        let export = a.ui().global::<ExportModel>();
        export.set_is_open(true);
        pump(300);
        press_until(
            a,
            Control::named("Custom").inside_component("ExportDialog"),
            "the custom size is chosen",
            || export.get_selected_size_preset() == 2,
        )?;
        reach("the saved lighting is offered", WORKER, || {
            export
                .get_fanout_presets()
                .iter()
                .any(|preset| preset.name.as_str() == EXPORT_LIGHTING)
        })?;
        pump(250);
        Ok(())
    })?;
    seen(
        a,
        Control::starting(EXPORT_LIGHTING).inside_component("ExportDialog"),
    )
}

/// The still export dialog with "Adaptive Sampling" ticked, which shows the "Target Noise" combo.
/// Opening the dialog reseeds its controls from the settings, so the box is ticked after the
/// opener, as the size is in [`export_custom_size`].
#[cfg(feature = "adaptive-sampling")]
fn export_adaptive(a: &HarnessApp) -> Result<(), String> {
    let noise = Control::named("Target Noise").inside_component("ExportDialog");
    to_mark(a, noise, |a| {
        design_tab(a);
        let export = a.ui().global::<ExportModel>();
        export.set_is_open(true);
        pump(300);
        export.set_adaptive_sampling(true);
        pump(250);
        Ok(())
    })
}

/// The still export dialog with "Path Cache" ticked, which shows the "Keep for Re-Renders" box.
/// Opening the dialog reseeds its controls from the settings, so the box is ticked after the
/// opener, as in [`export_custom_size`].
fn export_path_cache(a: &HarnessApp) -> Result<(), String> {
    let keep = Control::named("Keep for Re-Renders").inside_component("ExportDialog");
    to_mark(a, keep, |a| {
        design_tab(a);
        let export = a.ui().global::<ExportModel>();
        export.set_is_open(true);
        pump(300);
        export.set_path_cache_available(true);
        export.set_path_cache(true);
        pump(250);
        Ok(())
    })
}

/// The "Compare to Baseline" panel (the Retarget dialog's other face): a Baseline set, one
/// tier nudged, then the command bar's Compare to Baseline. The comparison is measured on a
/// worker, so its panel is waited for.
fn compare_to_baseline(a: &HarnessApp) -> Result<(), String> {
    let close = Control::named("Close the Baseline comparison").inside_component("RetargetDialog");
    to_mark(a, close, |a| {
        edit_tab(a);
        wait_solved(a)?;
        super::setups::set_baseline(a.ui())?;
        common::require(
            dialogs::nudge_first_tier(a.ui()),
            "tier 0 could not be edited",
        )?;
        wait_solved(a)?;
        open_comparison(a)
    })
}

/// Opens the Baseline comparison the way the cutter does: the Baseline menu, then its Compare
/// item (enabled only with a held Baseline), then waits for the panel.
fn open_comparison(a: &HarnessApp) -> Result<(), String> {
    let retarget = a.ui().global::<RetargetModel>();
    open_with(a, Control::named("Baseline"), "Compare to Baseline")?;
    press_until(
        a,
        Control::named("Compare to Baseline"),
        "the comparison with the Baseline is open",
        || retarget.get_compare_open(),
    )?;
    pump(250);
    Ok(())
}

/// The material editor's color editor ("Pick...") once its first solve landed, scrolled to its
/// end: Apply Color is enabled only with a solution, and it sits at the bottom of the dialog's
/// capped scroll area. A uniaxial or biaxial material of the dialog shows one row per direction
/// (`BodyColorEditorModel.dialog_character_idx`); the solve lands for all of them before
/// `has_solution` is set.
fn color_editor_solved(a: &HarnessApp) -> Result<(), String> {
    let apply = Control::named("Apply Color").inside_component("MaterialEditorDialog");
    to_mark(a, apply, |a| {
        edit_tab(a);
        common::require(
            crate::support::material_editor::open_on_design(a.ui()),
            "the material editor did not open",
        )?;
        pump(300);
        let colour = a.ui().global::<BodyColorEditorModel>();
        press_within(
            a,
            Control::named("Pick..."),
            "the color editor has a solution",
            Duration::from_secs(30),
            || colour.get_has_solution() && !colour.get_busy(),
        )?;
        driving::scroll_to(a, "MaterialEditorDialog", apply)
    })
}


