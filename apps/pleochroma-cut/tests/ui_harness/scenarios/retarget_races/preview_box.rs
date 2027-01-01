//! The Preview box of the Optimize tab and the stone in the 3D view agree: after a change of
//! the side panel's tab, after an edit and after a new run.

use super::{
    super::{
        design_helpers::raise_inspector,
        dialogs,
        stone_preview::{
            has_one_current_optimize_candidate, optimize_one_candidate, wait_for_optimize_report,
        },
    },
    Scenario, existing_install, solved_template,
};
use crate::support::{Ctx, ElementHandle, app::pump, driving, reach};
use pleochroma_cut::{
    CommandModel, CompareModel, EditorModel, MainWindow, OptimizeModel,
    ParametersModel, gui::{PreviewStatus, harness_optimize_candidate_identity, harness_stone_status},
    harness_routes::control::Control,
    harness_support,
};
use pleochroma_cut_core::optimize::authoring_identity;
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// `EditorModel.inspector_tab` of the Optimize tab.
const OPTIMIZE_TAB: i32 = 2;
/// `EditorModel.inspector_tab` of the History tab.
const HISTORY_TAB: i32 = 4;
/// The number `ParametersModel.show_panel` takes for the side panel's Tiers tab.
const TIERS_TAB: i32 = 0;
/// The number `ParametersModel.show_panel` takes for the side panel's Lighting tab.
const LIGHTING_TAB: i32 = 2;
/// The reason the greyed box gives for a result the design has moved past.
const OUTDATED_REASON: &str = "The design changed after this run. Run Optimize again.";
const WAIT: Duration = Duration::from_secs(60);
const SEARCH_WAIT: Duration = Duration::from_mins(20);
const PREVIEW: Control<'_> = Control::named("Preview")
    .role(AccessibleRole::Checkbox)
    .inside_component("OptimizeResults");

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_preview_box_and_the_stone_agree_after_a_tab_change",
            seed: existing_install,
            run: the_preview_box_and_the_stone_agree_after_a_tab_change,
        },
        Scenario {
            name: "an_edit_unticks_and_disables_the_preview_box",
            seed: existing_install,
            run: an_edit_unticks_and_disables_the_preview_box,
        },
        Scenario {
            name: "a_new_run_ends_the_preview_of_the_old_one",
            seed: existing_install,
            run: a_new_run_ends_the_preview_of_the_old_one,
        },
    ]
}

/// The Preview box of the main window, when it shows.
fn preview_box(ctx: &Ctx<'_>) -> Option<ElementHandle> {
    ctx.app.main_view().root.query_descendants().match_inherits("OptimizeResults")
        .find_all().into_iter()
        .flat_map(|results| results.query_descendants().find_all())
        .find(|element| {
            element.accessible_role() == Some(AccessibleRole::Checkbox)
                && element.accessible_label().is_some_and(|label| label == "Preview")
                && element.size().height > 0.0 && element.size().width > 0.0
        })
}

/// Whether the box is ticked; `None` when it does not show.
fn ticked(ctx: &Ctx<'_>) -> Option<bool> {
    preview_box(ctx).and_then(|element| element.accessible_checked())
}

/// A finished run on a new template with its first candidate previewed on the stone.
fn previewed_candidate(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let ui = solved_template(ctx)?;
    let editor = ui.global::<EditorModel>();
    let optimize = ui.global::<OptimizeModel>();
    if !ctx.expect(
        editor.get_optimize_available(),
        "optimize-available",
        "Optimize is not available on the template",
    ) {
        return None;
    }
    if !optimize_one_candidate(ctx, &ui, SEARCH_WAIT) {
        return None;
    }
    raise_inspector(ctx.app);
    if !show_inspector_tab(ctx, &ui, "Optimize", OPTIMIZE_TAB) {
        return None;
    }
    let Some(first) = optimize.get_candidate_rows().row_data(0) else {
        ctx.expect(false, "optimize-gave-candidates", "the result list has no first candidate");
        return None;
    };
    let prefix = format!("Candidate {}, score ", first.rank);
    let pick = Control::starting(&prefix)
        .role(AccessibleRole::ListItem)
        .inside_component("OptimizeResults");
    if !press_result(ctx, pick, "the first real candidate is shown on the stone", |ctx| {
        optimize.get_selected_candidate() == 0 && preview_matches(ctx, &ui, true)
    }) || !toggle_preview(ctx, &ui, false) || !toggle_preview(ctx, &ui, true) {
        return None;
    }
    Some(ui)
}

fn show_inspector_tab(ctx: &mut Ctx<'_>, ui: &MainWindow, tab: &str, index: i32) -> bool {
    let control = Control::named(tab).role(AccessibleRole::Tab).inside_component("InspectorTabPills");
    let credit = match driving::press(ctx.app, control) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "inspector-tab", why),
    };
    let editor = ui.global::<EditorModel>();
    let shown = editor.get_inspector_tab() == index && !editor.get_inspector_collapsed();
    credit.judge(shown);
    ctx.expect(shown, "inspector-tab", format!("{tab} did not open the inspector tab"))
}

fn press_result(
    ctx: &mut Ctx<'_>,
    control: Control<'_>,
    step: &str,
    mut effect: impl FnMut(&Ctx<'_>) -> bool,
) -> bool {
    let credit = match driving::scroll_to(ctx.app, "EditorInspector", control)
        .and_then(|()| driving::press(ctx.app, control))
    {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, step, why),
    };
    let landed = reach(step, WAIT, || effect(ctx));
    credit.judge(landed.is_ok());
    if let Err(why) = landed {
        return ctx.expect(false, step, why);
    }
    true
}

fn preview_matches(ctx: &Ctx<'_>, ui: &MainWindow, wanted: bool) -> bool {
    let painted = harness_stone_status(ui);
    let stone_matches = if wanted {
        painted.as_ref().is_some_and(|(owner, status)| {
            owner == "Optimize candidate" && *status == PreviewStatus::Shown
        })
    } else {
        painted.is_none()
    };
    ui.global::<OptimizeModel>().get_previewing() == wanted
        && ticked(ctx) == Some(wanted) && stone_matches
}

fn toggle_preview(ctx: &mut Ctx<'_>, ui: &MainWindow, wanted: bool) -> bool {
    press_result(ctx, PREVIEW, "Preview checkbox changes the actual stone", |ctx| {
        preview_matches(ctx, ui, wanted)
    })
}

fn the_preview_box_and_the_stone_agree_after_a_tab_change(ctx: &mut Ctx<'_>) {
    let Some(ui) = previewed_candidate(ctx) else {
        return;
    };
    let before = ticked(ctx);
    ctx.expect(
        before == Some(true),
        "box-ticked-with-the-preview",
        format!("the box reads {before:?}"),
    );
    let panel = ui.global::<ParametersModel>();
    panel.invoke_show_panel(LIGHTING_TAB);
    pump(300);
    panel.invoke_show_panel(TIERS_TAB);
    pump(300);
    let after = ticked(ctx);
    ctx.expect(
        after == Some(true),
        "box-ticked-after-the-tab-change",
        format!("the box reads {after:?}"),
    );
    ctx.expect(
        preview_matches(ctx, &ui, true),
        "stone-shows-the-candidate",
        format!("the preview reads {:?}", harness_stone_status(&ui)),
    );
    compare_and_apply_candidate(ctx, &ui);
    ctx.check_health("Preview box after a tab change");
}

fn design_identity() -> Option<String> {
    authoring_identity(&harness_support::editor_design()?).ok()
}

/// Compare the selected candidate, then commit it with the button in the result list.
fn compare_and_apply_candidate(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let Some(before) = harness_support::editor_design_dump() else {
        ctx.expect(false, "optimize-compare", "there is no open design to compare");
        return;
    };
    let editor = ui.global::<EditorModel>();
    let optimize = ui.global::<OptimizeModel>();
    let compare = ui.global::<CompareModel>();
    let Some(expected) = harness_optimize_candidate_identity(0) else {
        ctx.expect(false, "optimize-compare", "the first candidate has no certified geometry");
        return;
    };
    if !ctx.expect(
        optimize.get_selected_candidate() == 0
            && design_identity().is_some_and(|identity| identity != expected),
        "optimize-compare",
        "the first candidate was not selected with geometry distinct from the current design",
    ) {
        return;
    }
    let compare_button = Control::named("Compare...").inside_component("OptimizeResults");
    if !press_result(ctx, compare_button, "Compare opens both solved stones", |_| {
        compare.get_optimizer_inline_open() && compare.get_can_keep()
            && compare.get_before_image().size().width > 0
            && compare.get_after_image().size().width > 0
    }) {
        return;
    }
    let close = Control::named("Close").inside_component("OptimizerComparePane");
    if !press_result(ctx, close, "Close returns to the same candidate", |_| {
        !compare.get_optimizer_inline_open() && optimize.get_selected_candidate() == 0
            && harness_optimize_candidate_identity(0).as_deref() == Some(expected.as_str())
            && harness_support::editor_design_dump().as_deref() == Some(before.as_str())
    }) {
        return;
    }
    let apply = Control::named("Apply This Candidate").inside_component("OptimizeResults");
    if press_result(ctx, apply, "Apply commits the first candidate's exact certified geometry", |_| {
        editor.get_can_undo() && !optimize.get_has_results() && !optimize.get_previewing()
            && design_identity().as_deref() == Some(expected.as_str())
            && harness_support::editor_design_dump().is_some_and(|design| design != before)
    }) {
        undo_candidate_change(ctx, &before);
    }
}

fn undo_candidate_change(ctx: &mut Ctx<'_>, before: &str) -> bool {
    let undo = Control::named("Undo").inside_component("UndoRedoGroup");
    press_result(ctx, undo, "Undo restores the exact design before the change", |ctx| {
        harness_support::editor_design_dump().as_deref() == Some(before)
            && ctx.app.ui().global::<EditorModel>().get_can_redo()
    })
}

fn an_edit_unticks_and_disables_the_preview_box(ctx: &mut Ctx<'_>) {
    let Some(ui) = previewed_candidate(ctx) else {
        return;
    };
    let Some(before) = harness_support::editor_design_dump() else {
        ctx.expect(false, "optimize-edit", "the preview has no open design");
        return;
    };
    let optimize = ui.global::<OptimizeModel>();
    if !dialogs::edit_design(ctx)
        || !ctx.wait_for("the changed design invalidates the run and ends its preview", WAIT, || {
            optimize.get_results_stale() && !optimize.get_previewing() && harness_stone_status(&ui).is_none()
        })
    {
        return;
    }
    let edited = preview_box(ctx).map(|element| {
        (
            element.accessible_checked(),
            element.accessible_enabled(),
            element.accessible_description().map(String::from),
        )
    });
    ctx.expect(
        edited
            == Some((
                Some(false),
                Some(false),
                Some(OUTDATED_REASON.to_owned()),
            )),
        "edit-unticks-and-disables",
        format!("ticked, enabled and description after the edit: {edited:?}"),
    );
    if !undo_candidate_change(ctx, &before) {
        return;
    }
    let undone = preview_box(ctx)
        .map(|element| (element.accessible_checked(), element.accessible_enabled()));
    ctx.expect(
        undone == Some((Some(false), Some(true))),
        "undo-enables-unticked",
        format!("ticked and enabled after Undo: {undone:?}"),
    );
    ctx.check_health("Preview box after an edit");
}

fn a_new_run_ends_the_preview_of_the_old_one(ctx: &mut Ctx<'_>) {
    let Some(ui) = previewed_candidate(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let optimize = ui.global::<OptimizeModel>();
    if !show_inspector_tab(ctx, &ui, "History", HISTORY_TAB) {
        return;
    }
    let hold = harness_support::OPTIMIZE_LANDINGS.hold_next();
    ui.global::<CommandModel>()
        .invoke_run("solve.optimize".into());
    if !wait_for_optimize_report(ctx, &ui, &hold, "the new search's report waits", SEARCH_WAIT) {
        return;
    }
    pump(300);
    ctx.expect(
        !optimize.get_previewing() && harness_stone_status(&ui).is_none(),
        "new-run-ends-the-preview",
        "the old candidate is still previewed while the new run waits to land",
    );
    hold.release();
    if !ctx.wait_for("the new run finds and selects a real candidate", WAIT, || {
        !editor.get_optimize_running() && has_one_current_optimize_candidate(&ui)
            && optimize.get_selected_candidate() == 0
    }) || !show_inspector_tab(ctx, &ui, "Optimize", OPTIMIZE_TAB) {
        return;
    }
    let (shown, previewing) = (ticked(ctx), optimize.get_previewing());
    ctx.expect(
        shown == Some(previewing),
        "box-follows-after-the-landing",
        format!("the box reads {shown:?}, previewing is {previewing}"),
    );
    ctx.check_health("Preview box after a new run");
}
