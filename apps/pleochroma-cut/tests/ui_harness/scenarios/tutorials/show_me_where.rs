//! Scenario `tutorial:show_me_where`: interactive verification of the "Show Me Where"
//! stage navigation button on the tutorial guide panel.

use super::{drive::wait_real, start_builtin};
use crate::support::{Ctx, app::pump, coverage, query::is_clickable_role};
use pleochroma_cut::{EditorModel, GuideModel, LibraryModel, ParametersModel, harness_support};
use pleochroma_editor::guide::{GuideCatalog, WORKED_EXAMPLE_ID, stage_for};
use slint::ComponentHandle;
use std::time::Duration;

const SCOPE: &str = "tutorial:show_me_where";
const BUTTON_LABEL: &str = "Show Me Where";

fn has_show_me_where_button(ctx: &Ctx<'_>) -> bool {
    ctx.app
        .main_view()
        .by_label(BUTTON_LABEL)
        .into_iter()
        .any(|e| e.accessible_role().is_some_and(is_clickable_role))
}

/// Presses the button and records the press for the coverage gate. This scenario is the only
/// place that is sure to show the button: a guide applies its step's stage when it starts, so
/// the click-through passes never meet a mismatched stage. `false` when the button is not there.
fn press_show_me_where(ctx: &Ctx<'_>) -> bool {
    let view = ctx.app.main_view();
    let Some(element) = view
        .by_label(BUTTON_LABEL)
        .into_iter()
        .find(|e| e.accessible_role().is_some_and(is_clickable_role))
    else {
        return false;
    };
    coverage::record_activation(&element);
    coverage::record_wrappers(&view.root, &element, false);
    element.invoke_accessible_default_action();
    pump(80);
    true
}

/// Drives the Show Me Where button from a mismatched stage back to the guide's stage, then
/// checks the view, the panel and the camera, and the button again after a manual tab change.
#[expect(
    clippy::too_many_lines,
    reason = "sequential 5-phase UI scenario covering mismatch, click, recovery, and drift"
)]
pub fn run(ctx: &mut Ctx<'_>) {
    ctx.report.set_context(SCOPE.to_owned());

    let catalog = GuideCatalog::new();
    let Some(guide) = catalog.get(WORKED_EXAMPLE_ID) else {
        ctx.report.add_simple(
            "MainWindow",
            "show-me-where-guide-missing",
            format!("{SCOPE}: guide {WORKED_EXAMPLE_ID} not found in catalog"),
        );
        return;
    };

    if !start_builtin(ctx, SCOPE, guide) {
        return;
    }

    // Advance to step 2 (index 1), which stages on the Tiers tab with Tier inspector (tab 0),
    // Tier Table expanded, Library hidden, and Girdle camera focus.
    {
        let ui = ctx.app.ui();
        let guide_model = ui.global::<GuideModel>();
        if guide_model.get_step_index() == 0 {
            guide_model.invoke_next();
            pump(100);
        }
    }

    let wanted = stage_for(guide, 1);

    // 1. Pre-condition setup: intentionally force UI out of stage alignment
    // (Stone tab of the side panel, Library open, Optimize inspector tab, collapsed Tier Table).
    {
        let ui = ctx.app.ui();
        ui.set_active_tab(0);
        ui.invoke_active_tab_changed(0);
        ui.global::<ParametersModel>().invoke_show_panel(1);

        let library = ui.global::<LibraryModel>();
        library.set_panel_collapsed(false);
        library.invoke_panel_collapsed_changed(false);

        let editor = ui.global::<EditorModel>();
        editor.set_inspector_tab(2);
        editor.set_tier_table_collapsed(true);

        ui.global::<GuideModel>().invoke_poll();
    }
    pump(100);

    // 2. State & DOM assertion before clicking "Show Me Where".
    {
        let ui = ctx.app.ui();
        let guide_model = ui.global::<GuideModel>();
        if !guide_model.get_stage_mismatched() {
            ctx.report.add_simple(
                "MainWindow",
                "show-me-where-not-detected",
                format!(
                    "{SCOPE}: GuideModel.stage_mismatched is false despite the Stone tab + wrong inspector tab"
                ),
            );
            return;
        }
        if guide_model.get_stage_hint().is_empty() {
            ctx.report.add_simple(
                "MainWindow",
                "show-me-where-empty-hint",
                format!("{SCOPE}: GuideModel.stage_hint is empty when mismatched"),
            );
        }
        if !has_show_me_where_button(ctx) {
            ctx.report.add_simple(
                "MainWindow",
                "show-me-where-button-missing",
                format!(
                    "{SCOPE}: '{BUTTON_LABEL}' button not found in accessible DOM when mismatched"
                ),
            );
            return;
        }
    }

    // 3. Interactive click via harness.
    if !press_show_me_where(ctx) {
        ctx.report.add_simple(
            "MainWindow",
            "show-me-where-click-failed",
            format!("{SCOPE}: clicking '{BUTTON_LABEL}' failed"),
        );
        return;
    }
    coverage::record_callback("GuideModel.show_me_where");
    pump(150);

    // 4. Post-transition state verification.
    {
        let ui = ctx.app.ui();
        let panel = ui.global::<ParametersModel>();
        if ui.get_active_tab() != 0 || !panel.get_open() || panel.get_panel_tab() != 0 {
            ctx.report.add_simple(
                "MainWindow",
                "show-me-where-view-not-switched",
                format!(
                    "{SCOPE}: expected the Design place with the Tiers tab open (0, open, 0), got ({}, {}, {})",
                    ui.get_active_tab(),
                    panel.get_open(),
                    panel.get_panel_tab()
                ),
            );
        }
        if !ui.global::<LibraryModel>().get_panel_collapsed() {
            ctx.report.add_simple(
                "MainWindow",
                "show-me-where-library-not-collapsed",
                format!("{SCOPE}: expected Library panel to be collapsed"),
            );
        }
        let editor = ui.global::<EditorModel>();
        if editor.get_inspector_tab() != 0 {
            ctx.report.add_simple(
                "MainWindow",
                "show-me-where-inspector-tab",
                format!(
                    "{SCOPE}: expected inspector_tab == 0, got {}",
                    editor.get_inspector_tab()
                ),
            );
        }
        if editor.get_tier_table_collapsed() {
            ctx.report.add_simple(
                "MainWindow",
                "show-me-where-tier-table-collapsed",
                format!("{SCOPE}: expected tier_table_collapsed == false"),
            );
        }
        if ui.global::<GuideModel>().get_stage_mismatched() {
            ctx.report.add_simple(
                "MainWindow",
                "show-me-where-still-mismatched",
                format!("{SCOPE}: stage_mismatched remained true after clicking '{BUTTON_LABEL}'"),
            );
        }
        if has_show_me_where_button(ctx) {
            ctx.report.add_simple(
                "MainWindow",
                "show-me-where-button-still-visible",
                format!("{SCOPE}: '{BUTTON_LABEL}' button remained visible after aligning stage"),
            );
        }
        if let Some((expected_yaw, expected_pitch)) = wanted.focus.pose() {
            let (yaw, pitch, _) = harness_support::camera_pose();
            if (yaw - expected_yaw).abs() > 0.05 || (pitch - expected_pitch).abs() > 0.05 {
                ctx.report.add_simple(
                    "MainWindow",
                    "show-me-where-camera-pose",
                    format!(
                        "{SCOPE}: expected camera pose ({expected_yaw:.2}, {expected_pitch:.2}), got ({yaw:.2}, {pitch:.2})"
                    ),
                );
            }
        }
    }

    // 5. Dynamic drift re-check: user manually switches inspector tab to History (4).
    {
        let ui = ctx.app.ui();
        ui.global::<EditorModel>().set_inspector_tab(4);
        ui.global::<GuideModel>().invoke_poll();
    }
    pump(100);

    let drifted = wait_real(Duration::from_secs(2), || {
        ctx.app.ui().global::<GuideModel>().get_stage_mismatched()
    });
    if !drifted || !has_show_me_where_button(ctx) {
        ctx.report.add_simple(
            "MainWindow",
            "show-me-where-drift-not-detected",
            format!("{SCOPE}: manual tab drift did not re-enable '{BUTTON_LABEL}'"),
        );
    } else if press_show_me_where(ctx) {
        pump(100);
        let ui = ctx.app.ui();
        if ui.global::<EditorModel>().get_inspector_tab() != 0
            || ui.global::<GuideModel>().get_stage_mismatched()
        {
            ctx.report.add_simple(
                "MainWindow",
                "show-me-where-drift-recovery-failed",
                format!("{SCOPE}: second '{BUTTON_LABEL}' click did not restore stage"),
            );
        }
    }

    ctx.app.ui().global::<GuideModel>().invoke_close();
    pump(50);
    ctx.check_health(SCOPE);
}
