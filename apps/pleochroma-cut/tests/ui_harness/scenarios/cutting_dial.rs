//! Scenario: the index wheel of the Cutting Instructions place has the gear of the design whose
//! steps are listed.

use super::{
    Scenario,
    editor::{request_template_on_another_gear, show_edit_tab, tier_count},
    existing_install,
    journeys::wait_cutting_rows,
    main_window::select_top_tab_model,
};
use crate::support::{self, Ctx, app::pump};
use pleochroma_cut::{EditorModel, LibraryModel, MainWindow, ViewportModel};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// How long a design may take to open from the library.
const OPEN_BOUND: Duration = Duration::from_secs(30);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "cutting_dial_reads_the_editor_gear",
        seed: existing_install,
        run: cutting_dial_reads_the_editor_gear,
    }]
}

/// Selects the first library design and waits until the editor shows it; its gear.
fn select_library_design(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<String> {
    let library = ui.global::<LibraryModel>();
    let viewport = ui.global::<ViewportModel>();
    let editor = ui.global::<EditorModel>();
    if !ctx.wait_for("the library lists a design", OPEN_BOUND, || {
        library.get_diagram_list().row_count() > 0
    }) {
        return None;
    }
    let row = library.get_diagram_list().row_data(0)?;
    library.invoke_select_diagram(row.id);
    ctx.wait_for("the first row opens", OPEN_BOUND, || {
        library.get_current_detail().id == row.id
            && viewport.get_view_owner() == 1
            && editor.get_tiers().row_count() > 0
    })
    .then(|| library.get_current_detail().gear.to_string())
}

/// The label of the first card of the list whose step shows an index.
fn step_with_an_index(ui: &MainWindow) -> Option<String> {
    let rows = ui.global::<EditorModel>().get_cutting_rows();
    (0..rows.row_count())
        .filter_map(|i| rows.row_data(i))
        .find(|row| !row.index_list.is_empty())
        .map(|row| format!("Step {}:", row.order_idx + 1))
}

/// The wheel of the open design's steps has the open design's gear, not the gear of the library
/// design that is selected beside it.
fn cutting_dial_reads_the_editor_gear(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&support::library_designs()) {
        return;
    }
    show_edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    let Some(gear) = select_library_design(ctx, &ui) else {
        return;
    };
    if !ctx.expect(
        gear.parse::<i32>().is_ok(),
        "library-gear",
        format!("the library design's gear reads {gear:?}"),
    ) {
        return;
    }
    let teeth = match request_template_on_another_gear(ctx.app, &gear) {
        Ok(teeth) => teeth,
        Err(why) => {
            ctx.expect(false, "other-gear", why);
            return;
        }
    };
    let editor = ui.global::<EditorModel>();
    if !(ctx.wait_for("the design on the other gear is open", OPEN_BOUND, || {
        editor.get_gear_teeth() == teeth && tier_count(&ui) > 0
    }) && wait_cutting_rows(ctx))
    {
        return;
    }
    let listed = ui.global::<LibraryModel>().get_current_detail().gear;
    if !ctx.expect(
        listed.as_str() == gear,
        "library-gear",
        format!("the selected library design's gear went from {gear:?} to {listed:?}"),
    ) {
        return;
    }
    ctx.app.set_size(1800, 1200);
    select_top_tab_model(ctx.app, 1);
    pump(300);
    let card = step_with_an_index(&ui).and_then(|start| {
        ctx.app.main_view().elements().into_iter().find(|e| {
            e.accessible_role() == Some(AccessibleRole::ListItem)
                && e.accessible_label()
                    .is_some_and(|label| label.starts_with(&start))
        })
    });
    let Some(card) = card else {
        ctx.expect(false, "step-with-an-index", "no card of a step with an index");
        return;
    };
    card.invoke_accessible_default_action();
    pump(250);
    let description = ctx
        .app
        .main_view()
        .by_label("Index Wheel")
        .first()
        .and_then(uiprobe::ElementHandle::accessible_description);
    let wanted = format!("{teeth}-tooth index wheel, ");
    ctx.expect(
        description
            .as_ref()
            .is_some_and(|text| text.starts_with(&wanted)),
        "dial-gear",
        description.map_or_else(|| "no wheel".to_owned(), |text| text.to_string()),
    );
    ctx.check_health("the dial of the open design");
}
