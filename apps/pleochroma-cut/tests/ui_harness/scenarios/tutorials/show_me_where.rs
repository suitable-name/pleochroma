//! Scenario `tutorial:show_me_where`: interactive verification of the "Show Me Where"
//! stage navigation button on the tutorial guide panel.

use super::start_builtin;
use crate::support::{
    Ctx, app::pump, driving, effects::Credit, query::is_clickable_role, wait_real,
};
use pleochroma_cut::{
    EditorModel, GuideModel, LibraryModel, ParametersModel, TutorialsModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_editor::guide::{GuideCatalog, WELCOME_TOUR_ID, WORKED_EXAMPLE_ID, stage_for};
use slint::ComponentHandle;
use std::time::Duration;
use uiprobe::AccessibleRole;

const SCOPE: &str = "tutorial:show_me_where";
const BUTTON_LABEL: &str = "Show Me Where";

fn has_show_me_where_button(ctx: &Ctx<'_>) -> bool {
    ctx.app
        .main_view()
        .by_label(BUTTON_LABEL)
        .into_iter()
        .any(|e| e.accessible_role().is_some_and(is_clickable_role))
}

/// Presses the button. The credit counts the callback only once the caller saw the view
/// restored. This scenario is the only place that is sure to show the button: a guide applies its
/// step's stage when it starts, so the click-through passes never meet a mismatched stage. `None`
/// when the button is not there.
fn press_show_me_where(ctx: &Ctx<'_>) -> Option<Credit> {
    driving::press(ctx.app, Control::named(BUTTON_LABEL))
        .ok()
        .map(|credit| credit.drives("GuideModel.show_me_where"))
}

/// Drives the Show Me Where button from a mismatched stage back to the guide's stage, then
/// checks the view, the panel and the camera, and the button again after a manual tab change.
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
        ui.invoke_active_tab_changed();
        ui.global::<ParametersModel>().invoke_show_panel(1);

        let library = ui.global::<LibraryModel>();
        library.set_panel_collapsed(false);
        library.invoke_panel_collapsed_changed(false);

        let editor = ui.global::<EditorModel>();
        editor.set_inspector_tab(2);
        editor.set_tier_table_collapsed(true);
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
    let Some(credit) = press_show_me_where(ctx) else {
        report_click_failed(ctx);
        return;
    };
    pump(150);

    // 4. Post-transition state verification.
    let restored = check_after_transition(ctx, wanted.focus.pose());
    credit.judge(restored);

    // 5. Dynamic drift re-check: user manually switches inspector tab to History (4).
    check_drift_recovery(ctx);

    ctx.app.ui().global::<GuideModel>().invoke_close();
    pump(50);
    ctx.check_health(SCOPE);
}

/// The finding of a button that could not be pressed.
fn report_click_failed(ctx: &mut Ctx<'_>) {
    ctx.report.add_simple(
        "MainWindow",
        "show-me-where-click-failed",
        format!("{SCOPE}: clicking '{BUTTON_LABEL}' failed"),
    );
}

/// Phase 4 of [`run`]: after the click the view, the panels, the inspector, the guide and the
/// camera (`expected_pose`, when the stage has one) are in the guide's stage and the button is
/// gone. Says whether it added no finding.
fn check_after_transition(ctx: &mut Ctx<'_>, expected_pose: Option<(f32, f32)>) -> bool {
    let found = ctx.report.len();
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
    if let Some((expected_yaw, expected_pitch)) = expected_pose {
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
    ctx.report.len() == found
}

/// Phase 5 of [`run`]: a manual switch of the inspector tab brings the button back, and a second
/// click restores the stage.
fn check_drift_recovery(ctx: &mut Ctx<'_>) {
    {
        let ui = ctx.app.ui();
        ui.global::<EditorModel>().set_inspector_tab(4);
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
    } else if let Some(credit) = press_show_me_where(ctx) {
        pump(100);
        let ui = ctx.app.ui();
        let restored = ui.global::<EditorModel>().get_inspector_tab() == 0
            && !ui.global::<GuideModel>().get_stage_mismatched();
        if !restored {
            ctx.report.add_simple(
                "MainWindow",
                "show-me-where-drift-recovery-failed",
                format!("{SCOPE}: second '{BUTTON_LABEL}' click did not restore stage"),
            );
        }
        credit.judge(restored);
    } else {
        report_click_failed(ctx);
    }
    check_place_drift(ctx);
}

/// The third drift: another place brings the button back, and a click returns to the Design
/// place.
fn check_place_drift(ctx: &mut Ctx<'_>) {
    ctx.app.ui().set_active_tab(2);
    ctx.app.ui().invoke_active_tab_changed();
    pump(100);
    let drifted = wait_real(Duration::from_secs(2), || {
        ctx.app.ui().global::<GuideModel>().get_stage_mismatched()
    });
    let shown = drifted && has_show_me_where_button(ctx);
    ctx.expect(
        shown,
        "show-me-where-place-drift-not-detected",
        "another place did not bring the button back",
    );
    if shown && let Some(credit) = press_show_me_where(ctx) {
        pump(100);
        let place = ctx.app.ui().get_active_tab();
        credit.judge(ctx.expect(
            place == 0,
            "show-me-where-place-not-restored",
            format!("the click left the window on place {place}"),
        ));
    }
}

/// The stage flag and the button, which should agree.
fn flagged(ctx: &Ctx<'_>) -> (bool, bool) {
    let flag = ctx.app.ui().global::<GuideModel>().get_stage_mismatched();
    (flag, has_show_me_where_button(ctx))
}

/// Walks the open guide to step `target` with Next and Back.
fn walk_to(ctx: &Ctx<'_>, target: i32) {
    for _ in 0..16 {
        let guide = ctx.app.ui().global::<GuideModel>();
        let at = guide.get_step_index();
        if at == target {
            return;
        }
        if at < target {
            guide.invoke_next();
        } else {
            guide.invoke_back();
        }
        pump(100);
    }
}

/// Scenario `tutorial:show_me_where_without_a_design`: the welcome tour on a first start asks
/// for nothing while its parts are on screen, and for a folded part only.
pub fn run_without_a_design(ctx: &mut Ctx<'_>) {
    const FRESH: &str = "tutorial:show_me_where_without_a_design";
    ctx.report.set_context(FRESH.to_owned());
    ctx.app.ui().global::<TutorialsModel>().invoke_tour_start();
    pump(150);
    let started = ctx.app.ui().global::<GuideModel>().get_guide_id() == WELCOME_TOUR_ID
        && !ctx.app.ui().global::<EditorModel>().get_has_design();
    ctx.expect(
        started,
        "show-me-where-tour-start",
        "the tour did not start on an empty app",
    );
    if !started {
        return;
    }

    for step in [2, 3, 4, 3] {
        walk_to(ctx, step);
        let seen = flagged(ctx);
        ctx.expect(
            seen == (false, false),
            "show-me-where-asks-without-need",
            format!("step {step}: flag and button are {seen:?}"),
        );
    }

    ctx.app
        .ui()
        .global::<EditorModel>()
        .set_tier_table_collapsed(true);
    pump(100);
    let hint = ctx.app.ui().global::<GuideModel>().get_stage_hint();
    let seen = flagged(ctx);
    ctx.expect(
        seen == (true, true) && hint == "Unfold the tier table",
        "show-me-where-fold-not-detected",
        format!("after the fold: {seen:?}, hint {hint}"),
    );
    if let Some(credit) = press_show_me_where(ctx) {
        pump(150);
        let folded = ctx
            .app
            .ui()
            .global::<EditorModel>()
            .get_tier_table_collapsed();
        let seen = flagged(ctx);
        credit.judge(ctx.expect(
            !folded && seen == (false, false),
            "show-me-where-fold-not-restored",
            format!("after the click: folded {folded}, {seen:?}"),
        ));
    }
    ctx.app.ui().global::<GuideModel>().invoke_close();
    pump(50);
    ctx.check_health(FRESH);
}

/// Waits until the one-pane layout shows `pane`: 0 the picture, 1 the side panel, -1 both.
fn wait_for_pane(ctx: &mut Ctx<'_>, label: &str, pane: i32) -> bool {
    let ui = ctx.app.ui().clone_strong();
    ctx.wait_for(label, Duration::from_secs(5), || {
        ui.global::<EditorModel>().get_pane_shown() == pane
    })
}

/// Presses the second segment of the pane switch, the side panel's Tiers tab.
fn press_side_pane(ctx: &Ctx<'_>) -> bool {
    let Some(segment) = ctx
        .app
        .main_view()
        .by_label("Tier Editor")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::RadioButton))
    else {
        return false;
    };
    segment.invoke_accessible_default_action();
    pump(80);
    true
}

/// Starts the Slice lesson, whose first control is on the picture, in a window 900 px wide and
/// `height` px high.
fn start_slice(ctx: &mut Ctx<'_>, scope: &str, height: u32) -> bool {
    ctx.report.set_context(scope.to_owned());
    ctx.app.set_size(900, height);
    pump(200);
    let catalog = GuideCatalog::new();
    let Some(guide) = catalog.get("viewing-slice") else {
        ctx.expect(false, "show-me-where-guide-missing", "no viewing-slice");
        return false;
    };
    start_builtin(ctx, scope, guide)
}

/// Scenario `tutorial:a_lesson_brings_up_the_pane_of_its_control`: the short one-pane layout
/// shows the picture for a step on it, offers to show it again after a switch away, and shows it
/// after the place was left.
pub fn a_lesson_brings_up_the_pane_of_its_control(ctx: &mut Ctx<'_>) {
    const PANE: &str = "tutorial:a_lesson_brings_up_the_pane_of_its_control";
    if !start_slice(ctx, PANE, 600) || !wait_for_pane(ctx, "the lesson shows the picture", 0) {
        return;
    }
    let switched = press_side_pane(ctx);
    ctx.expect(
        switched,
        "show-me-where-pane-switch",
        "the pane switch has no Tier Editor segment",
    );
    wait_for_pane(ctx, "the switch shows the side panel", 1);
    let ui = ctx.app.ui().clone_strong();
    ctx.wait_for("the other pane raises the button", Duration::from_secs(2), || {
        ui.global::<GuideModel>().get_stage_mismatched()
    });
    let hint = ui.global::<GuideModel>().get_stage_hint();
    let seen = flagged(ctx);
    ctx.expect(
        seen == (true, true) && hint.contains("picture"),
        "show-me-where-pane-not-detected",
        format!("on the side panel: {seen:?}, hint {hint}"),
    );
    if let Some(credit) = press_show_me_where(ctx) {
        credit.judge(wait_for_pane(ctx, "the button shows the picture", 0));
    }

    ui.set_active_tab(2);
    ui.invoke_active_tab_changed();
    pump(150);
    ui.set_active_tab(0);
    ui.invoke_active_tab_changed();
    wait_for_pane(ctx, "the place comes back on the picture", 0);

    ui.global::<GuideModel>().invoke_close();
    pump(50);
    ctx.check_health(PANE);
}

/// Scenario `tutorial:a_step_follows_when_the_window_becomes_short`: a step that is already open
/// is followed when the window loses the room for both panes.
pub fn a_step_follows_when_the_window_becomes_short(ctx: &mut Ctx<'_>) {
    const SHORT: &str = "tutorial:a_step_follows_when_the_window_becomes_short";
    if !start_slice(ctx, SHORT, 900) || !wait_for_pane(ctx, "both panes show", -1) {
        return;
    }
    ctx.app.set_size(900, 600);
    wait_for_pane(ctx, "the short window shows the picture", 0);
    ctx.app.ui().global::<GuideModel>().invoke_close();
    pump(50);
    ctx.check_health(SHORT);
}

/// Scenario `tutorial:show_me_where_from_another_place`: a lesson started from the Cutting
/// Instructions opens on the Design place, and the button leads back to it.
pub fn run_from_another_place(ctx: &mut Ctx<'_>) {
    const AWAY: &str = "tutorial:show_me_where_from_another_place";
    ctx.report.set_context(AWAY.to_owned());
    let catalog = GuideCatalog::new();
    let Some(guide) = catalog.get("viewing-live-render") else {
        ctx.expect(false, "show-me-where-guide-missing", "no viewing-live-render");
        return;
    };
    ctx.app.ui().set_active_tab(1);
    ctx.app.ui().invoke_active_tab_changed();
    if !start_builtin(ctx, AWAY, guide) {
        return;
    }
    pump(150);
    let place = ctx.app.ui().get_active_tab();
    ctx.expect(
        place == 0,
        "show-me-where-start-place",
        format!("the lesson opened on place {place}"),
    );

    ctx.app.ui().set_active_tab(1);
    ctx.app.ui().invoke_active_tab_changed();
    pump(100);
    let hint = ctx.app.ui().global::<GuideModel>().get_stage_hint();
    let seen = flagged(ctx);
    ctx.expect(
        seen == (true, true) && hint.starts_with("Go to the Design place"),
        "show-me-where-place-not-detected",
        format!("on the Cutting Instructions: {seen:?}, hint {hint}"),
    );
    if let Some(credit) = press_show_me_where(ctx) {
        pump(150);
        let place = ctx.app.ui().get_active_tab();
        let seen = flagged(ctx);
        credit.judge(ctx.expect(
            place == 0 && seen == (false, false),
            "show-me-where-place-not-restored",
            format!("after the click: place {place}, {seen:?}"),
        ));
    }
    ctx.app.ui().global::<GuideModel>().invoke_close();
    pump(50);
    ctx.check_health(AWAY);
}
