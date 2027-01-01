//! The Optimize comparison uses both the current design and Retarget's held original.

use super::design_matches;
use crate::{
    scenarios::{
        design_helpers::{raise_inspector, wait_until_solved},
        editor::solved_template,
        retarget_refusals::{pick_target, save_material},
    },
    support::{Ctx, app::pump, driving, reach},
};
use pleochroma_cut::{
    CompareModel, EditorModel, MainWindow, OptimizeModel, OptimizeRunState, RetargetModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_editor::long_jobs::LongJob;
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

const COMPARE_WAIT: Duration = Duration::from_secs(60);

/// Retarget creates the real held original; Optimize compares a live candidate with both designs.
pub(super) fn optimizer_compare_against_picks_the_held_original(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    if !retarget_for_reference(ctx, &ui) {
        return;
    }
    if let Err(why) =
        open_optimize_reference_pane(ctx, &ui).and_then(|()| pick_inline_references(ctx.app, &ui))
    {
        ctx.expect(false, "optimizer-compare-against", why);
    }
    ctx.check_health("Compare Against in the Optimize pane");
}

fn retarget_for_reference(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    const MATERIAL: &str = "Compare Reference Fixture";
    let Some(before) = harness_support::editor_design() else {
        return ctx.expect(
            false,
            "reference-design",
            "the editor has no design to retarget",
        );
    };
    save_material(
        ctx,
        ui,
        MATERIAL,
        before.effective_refractive_index_with(&[]) + 0.08,
    );
    let retarget = ui.global::<RetargetModel>();
    retarget.invoke_open();
    if !pick_target(ctx, ui, MATERIAL)
        || !ctx.expect(
            retarget.get_validity_state() == 2,
            "reference-retarget",
            retarget.get_validity_text().to_string(),
        )
    {
        return false;
    }
    let apply = Control::named("Apply").inside_component("RetargetDialog");
    let pressed = match driving::press(ctx.app, apply) {
        Ok(pressed) => pressed,
        Err(why) => return ctx.expect(false, "reference-retarget-apply", why),
    };
    let landed = ctx.wait_for(
        "the retarget applies and leaves its original available",
        COMPARE_WAIT,
        || {
            !retarget.get_is_open()
                && harness_support::editor_design().is_some_and(|design| {
                    design.material.name.as_deref() == Some(MATERIAL) && design != before
                })
        },
    );
    pressed.judge(landed);
    landed && wait_until_solved(ctx)
}

fn run_reference_search(ui: &MainWindow) -> Result<(), String> {
    let design = harness_support::editor_design().ok_or("the retargeted design is absent")?;
    let revision = harness_support::design_revision().ok_or("the retargeted revision is absent")?;
    let editor = ui.global::<EditorModel>();
    let optimize = ui.global::<OptimizeModel>();
    let owns_job = || harness_support::running_jobs().contains(&LongJob::Optimize.id());
    if editor.get_optimize_running() || owns_job() {
        return Err(
            "an Optimize run already owns the editor before the reference search".to_owned(),
        );
    }
    editor.set_optimize_budget_text("40".into());
    editor.invoke_optimize(
        editor.get_optimize_weight_windowing(),
        editor.get_optimize_weight_extinction(),
        editor.get_optimize_weight_tilt_brilliance(),
        editor.get_optimize_weight_yield(),
        editor.get_optimize_weight_tone(),
    );
    if !editor.get_optimize_running()
        || !owns_job()
        || optimize.get_run_state() != OptimizeRunState::Running
    {
        return Err(format!(
            "Optimize did not start on the retargeted design: {}",
            editor.get_optimize_status()
        ));
    }
    if optimize.get_has_results() || optimize.get_candidate_rows().row_count() != 0 {
        return Err("the new Optimize run did not clear the previous result".to_owned());
    }
    reach(
        "Optimize finishes on the retargeted design",
        Duration::from_mins(20),
        || !editor.get_optimize_running() || harness_support::design_revision() != Some(revision),
    )
    .map_err(|why| format!("{why}. Optimize status: {}", editor.get_optimize_status()))?;
    if harness_support::design_revision() != Some(revision) || !design_matches(&design) {
        return Err("the retargeted design changed during Optimize".to_owned());
    }
    if editor.get_optimize_running()
        || owns_job()
        || optimize.get_run_state() != OptimizeRunState::Found
        || !optimize.get_has_results()
        || optimize.get_results_stale()
        || optimize.get_candidate_rows().row_count() == 0
    {
        return Err(format!(
            "Optimize did not land a current candidate: {}",
            editor.get_optimize_status()
        ));
    }
    Ok(())
}

fn open_optimize_reference_pane(ctx: &Ctx<'_>, ui: &MainWindow) -> Result<(), String> {
    run_reference_search(ui)?;
    let editor = ui.global::<EditorModel>();
    let optimize = ui.global::<OptimizeModel>();
    raise_inspector(ctx.app);
    editor.set_inspector_tab(2);
    pump(200);
    let first = optimize
        .get_candidate_rows()
        .row_data(0)
        .ok_or("the result has no candidate")?;
    let name = format!("Candidate {}, score ", first.rank);
    let candidate = Control::starting(&name)
        .role(AccessibleRole::ListItem)
        .inside_component("OptimizeResults");
    driving::scroll_to(ctx.app, "EditorInspector", candidate)?;
    let press = driving::press(ctx.app, candidate)?;
    let picked = reach(
        "the first Optimize candidate is selected",
        COMPARE_WAIT,
        || optimize.get_selected_candidate() == 0,
    );
    press.judge(picked.is_ok());
    picked?;
    let compare = Control::named("Compare...").inside_component("OptimizeResults");
    driving::scroll_to(ctx.app, "EditorInspector", compare)?;
    let press = driving::press(ctx.app, compare)?;
    let shown = reach(
        "the Optimize pane offers both references and has a settled pair",
        COMPARE_WAIT,
        || {
            let model = ui.global::<CompareModel>();
            model.get_optimizer_inline_open()
                && model.get_reference_available()
                && model.get_reference_index() == 0
                && harness_support::comparison_unsettled().is_none()
        },
    );
    press.judge(shown.is_ok());
    shown
}

fn pick_inline_references(app: &crate::support::HarnessApp, ui: &MainWindow) -> Result<(), String> {
    let model = ui.global::<CompareModel>();
    let options = model.get_reference_options();
    let current = options.row_data(0).ok_or("Current design is not offered")?;
    let original = options
        .row_data(1)
        .ok_or("the original design is not offered")?;
    let name = original
        .strip_prefix("Original (")
        .and_then(|label| label.strip_suffix(')'))
        .ok_or("the alternate reference is not labelled as the held original")?;
    let original_label = format!("Original \"{name}\"");
    let revision =
        harness_support::design_revision().ok_or("the compared design has no revision")?;
    let candidate = model.get_after_label();
    for (index, label, expected) in [
        (1, &original, original_label.as_str()),
        (0, &current, current.as_str()),
    ] {
        let combo = Control::named("Compare Against")
            .role(AccessibleRole::Combobox)
            .inside_component("OptimizerComparePane");
        let opened = driving::pointer_press(app, combo)?;
        let item = Control::named(label).role(AccessibleRole::ListItem);
        let shown = reach(
            "Compare Against lists the requested reference",
            COMPARE_WAIT,
            || {
                harness_support::open_popup(ui.window()).is_some()
                    && !item.find_all(&app.main_view()).is_empty()
            },
        );
        opened.judge(shown.is_ok());
        shown?;
        let picked = driving::pointer_press(app, item)?;
        let settled = reach(
            "the requested reference has its own current pair",
            COMPARE_WAIT,
            || {
                model.get_optimizer_inline_open()
                    && model.get_reference_index() == index
                    && model.get_before_label().as_str() == expected
                    && model.get_after_label() == candidate
                    && harness_support::comparison_unsettled().is_none()
                    && harness_support::design_revision() == Some(revision)
            },
        );
        picked.judge(settled.is_ok());
        settled?;
    }
    let close = Control::named("Close").inside_component("OptimizerComparePane");
    let pressed = driving::press(app, close)?;
    let closed = reach(
        "Close returns to the pending candidate",
        COMPARE_WAIT,
        || {
            !model.get_optimizer_inline_open()
                && ui.global::<OptimizeModel>().get_selected_candidate() == 0
        },
    );
    pressed.judge(closed.is_ok());
    closed
}
