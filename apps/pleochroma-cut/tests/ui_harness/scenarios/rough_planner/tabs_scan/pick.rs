//! What the planner shows follows a pick, a closing and a search without a wait of its own.

use super::super::{open_planner, steps::step_summary};
use crate::support::{Ctx, SecondaryWindow, app::pump, driving, effects::Credit, reach};
use pleochroma_cut::{
    EditorModel, LibraryModel, RoughPlanModel, RoughPlanStoneGroup, RoughPlannerWindow,
    harness_effects::judges::planner_runs::frames_asked, harness_routes::control::Control,
    harness_support,
};
use slint::{ComponentHandle, Model, platform::WindowEvent};
use std::{collections::BTreeSet, time::Duration};

/// A pick lights its design at once and draws one frame; the step lines are there when the
/// closed planner is opened again; a finished search is counted right away.
pub(super) fn the_legend_and_the_filter_count_follow_at_once(
    ctx: &mut Ctx<'_>,
    window: &RoughPlannerWindow,
) {
    let model = window.global::<RoughPlanModel>();
    model.invoke_select_result(0);
    pump(400);
    if model.get_selected_group() >= 0 {
        model.invoke_select_group(0, model.get_selected_group());
    }
    model.invoke_select_group(0, 0);
    ctx.expect(
        model.get_legend_selected() == 0,
        "legend-at-once",
        format!(
            "the legend should show design 0 at once, not {}",
            model.get_legend_selected()
        ),
    );
    // While a layout's scene is built no frame is asked for: the pick has to meet a drawn view.
    if !ctx.wait_for("the view is drawn", Duration::from_secs(30), || {
        harness_support::rough_planner_view_unsettled().is_none()
    }) {
        return;
    }
    let before = frames_asked(&harness_support::rough_planner_view_report());
    model.invoke_legend_picked(0);
    pump(600);
    let after = frames_asked(&harness_support::rough_planner_view_report());
    ctx.expect(
        before.is_some() && after == before.map(|frames| frames + 1),
        "legend-one-frame",
        format!("one pick should ask for one frame: {before:?} then {after:?}"),
    );

    window
        .window()
        .dispatch_event(WindowEvent::CloseRequested);
    pump(200);
    if open_planner(ctx).is_none() {
        return;
    }
    ctx.expect(
        !step_summary(&model, 0).is_empty(),
        "steps-after-reopening",
        "the step lines are gone after the planner was opened again",
    );

    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let Some(row) = library.get_diagram_list().row_data(0) else {
        ctx.expect(false, "library-row", "the library lists no design");
        return;
    };
    model.set_use_filter(true);
    let search = |text: &str| {
        library.set_search_text(text.into());
        library.invoke_search_changed(text.into());
    };
    search(row.title.as_str());
    if ctx.wait_for("one design matches", Duration::from_secs(5), || {
        library.get_matched_count() == 1
    }) {
        // The finished search asks for the count in the same turn: it shows the new number or
        // that it is being counted, never the number from before.
        let shown = model.get_filter_count();
        ctx.expect(
            shown == -1 || shown == 1,
            "filter-count-follows",
            format!("the planner should be counting or count 1 design, not {shown}"),
        );
        ctx.wait_for("the planner counts 1 design", Duration::from_secs(10), || {
            model.get_filter_count() == 1
        });
    }
    search("");
    model.set_use_filter(false);
    pump(400);
}

const WAIT: Duration = Duration::from_secs(30);

/// The real selected card's menu applies an action to its own library ID.
pub(super) fn design_card_menu_actions(
    ctx: &Ctx<'_>,
    window: &RoughPlannerWindow,
    group: &RoughPlanStoneGroup,
) -> Result<(), String> {
    let model = window.global::<RoughPlanModel>();
    let excluded = || model.get_excluded_ids().iter().collect::<BTreeSet<i32>>();
    let before = excluded();
    let mut with_group = before.clone();
    if !with_group.insert(group.entry_id) {
        return Err("the planned design was already excluded".to_owned());
    }
    for (action, wanted) in [("Exclude from Planner", &with_group), ("Include in Planner", &before)] {
        let pressed = press_design_menu(ctx, group, action)?;
        let landed = reach(action, WAIT, || excluded() == *wanted);
        pressed.judge(landed.is_ok());
        landed?;
    }

    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let before = editor.get_design_opened_pulse();
    let pressed = press_design_menu(ctx, group, "Open in Editor")?;
    let landed = reach("the planned design opens with its rough in the editor", WAIT, || {
        editor.get_design_opened_pulse() != before
            && pleochroma_cut::gui::harness_source_entry_id() == Some(i64::from(group.entry_id))
            && !editor.get_preform_source_note().is_empty()
    });
    pressed.judge(landed.is_ok());
    landed
}

fn press_design_menu(ctx: &Ctx<'_>, group: &RoughPlanStoneGroup, action: &str) -> Result<Credit, String> {
    let scope = SecondaryWindow::RoughPlanner;
    let opener = format!("Menu of {}", group.name);
    let menu = Control::named(&opener).in_window(scope).inside_component("DesignCard");
    let menu_press = driving::press(ctx.app, menu)?;
    let name = format!("{action}: {}", group.name);
    let choice = Control::named(&name).in_window(scope);
    let shown = reach("the design card's menu shows its named action", WAIT, || {
        Ctx::secondary_view(scope).is_some_and(|view| !choice.find_all(&view).is_empty())
    });
    menu_press.judge(shown.is_ok());
    shown?;
    driving::press(ctx.app, choice)
}
