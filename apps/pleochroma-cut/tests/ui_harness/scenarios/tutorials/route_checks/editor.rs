//! The shared routes that set the design's material and bring the editor up, each run on the
//! running app.

use super::{Scenario, drive};
use crate::{
    scenarios::{
        dialogs::{close_preview_offer, nudge_first_tier},
        editor::solved_template,
        existing_install,
    },
    support::{Ctx, app::pump, library_designs},
};
use pleochroma_cut::{
    EditorModel, LibraryModel, MainWindow, ViewportModel,
    harness_routes::{solving, stone},
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The check name of these runs.
const CHECK: &str = "tutorial-route-check";
/// A lesson that chooses a material.
const MATERIAL_LESSON: &str = "materials-silk-sapphire";
/// A lesson that starts with the editor route.
const EDITOR_LESSON: &str = "tiers-edit-a-tier";

/// Runs the material route for `name`.
fn choose(ctx: &mut Ctx<'_>, name: &str) -> Result<(), String> {
    drive::with_hands(ctx, MATERIAL_LESSON, |op| stone::choose_material(op, name))
}

/// The name of the material the editor's design holds, empty without one.
fn held_material() -> String {
    harness_support::editor_stone_state()
        .and_then(|(_, material)| material)
        .unwrap_or_default()
}

/// Fails if choosing a material adds more than one step to the history.
fn choosing_a_material_is_one_undo_step(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let first = harness_support::editor_design_dump();
    let chosen = choose(ctx, "Tourmaline");
    let held = held_material();
    ctx.expect(
        chosen.is_ok() && held.eq_ignore_ascii_case("Tourmaline"),
        CHECK,
        format!("choosing Tourmaline gave {chosen:?}, the design holds {held:?}"),
    );
    let again = choose(ctx, "Tourmaline");
    ctx.expect(
        again.is_ok(),
        CHECK,
        format!("choosing it again gave {again:?}"),
    );
    ui.global::<EditorModel>().invoke_undo();
    pump(300);
    ctx.expect(
        harness_support::editor_design_dump() == first,
        CHECK,
        format!(
            "one Undo did not give the first design back, it holds {:?}",
            held_material()
        ),
    );
    let missing = choose(ctx, "No Such Stone");
    ctx.expect(
        missing
            .as_ref()
            .is_err_and(|why| why.as_str() == "\"No Such Stone\" is not in the Material list")
            && harness_support::editor_design_dump() == first,
        CHECK,
        format!("a material that is not offered gave {missing:?}"),
    );
}

/// Opens the library's first design, edits it and clicks the second row, which is then held
/// view-only. A state that is not reached is a finding.
fn hold_a_library_design(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let library = ui.global::<LibraryModel>();
    let viewport = ui.global::<ViewportModel>();
    let editor = ui.global::<EditorModel>();
    let rows = library.get_diagram_list();
    let (Some(first), Some(other)) = (rows.row_data(0), rows.row_data(1)) else {
        return ctx.expect(false, CHECK, "the library lists no second design");
    };
    library.invoke_select_diagram(first.id);
    if !ctx.wait_for(
        "the first design is open for editing",
        Duration::from_secs(45),
        || {
            editor.get_has_design()
                && viewport.get_shows_editor_design()
                && !editor.get_solve_running()
        },
    ) {
        return false;
    }
    if let Err(why) = close_preview_offer(ctx.app) {
        return ctx.expect(false, CHECK, why);
    }
    if !ctx.expect(
        nudge_first_tier(ui),
        CHECK,
        "the first tier of the open design could not be edited",
    ) {
        return false;
    }
    library.invoke_select_diagram(other.id);
    let held = ctx.wait_for(
        "the second design is held view-only",
        Duration::from_secs(20),
        || {
            library.get_selected_entry_id() == other.id
                && viewport.get_view_owner() == 2
                && viewport.get_view_only_reason() != 0
        },
    );
    pump(300);
    held
}

/// Fails if the editor route stays on a view-only design or ends a material preview.
fn the_editor_route_leaves_a_view_only_design_and_keeps_a_preview(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    if !hold_a_library_design(ctx, &ui) {
        return;
    }
    let viewport = ui.global::<ViewportModel>();
    let left = drive::with_hands(ctx, EDITOR_LESSON, solving::show_editor);
    ctx.expect(
        left.is_ok() && viewport.get_view_owner() == 1 && viewport.get_view_only_reason() == 0,
        CHECK,
        format!(
            "over a view-only design: {left:?}, view owner {}, reason {}",
            viewport.get_view_owner(),
            viewport.get_view_only_reason()
        ),
    );

    let other = if held_material().eq_ignore_ascii_case("Spinel") {
        "Quartz"
    } else {
        "Spinel"
    };
    viewport.invoke_preview_material_chosen(other.into());
    if !ctx.wait_for(
        "the preview of another material",
        Duration::from_secs(10),
        || viewport.get_previewing(),
    ) {
        return;
    }
    pump(100);
    let kept = drive::with_hands(ctx, EDITOR_LESSON, solving::show_editor);
    ctx.expect(
        kept.is_ok() && viewport.get_previewing(),
        CHECK,
        format!(
            "over a material preview: {kept:?}, previewing {}",
            viewport.get_previewing()
        ),
    );

    viewport.invoke_preview_back_to_design();
    if !ctx.wait_for("the preview has ended", Duration::from_secs(10), || {
        !viewport.get_previewing()
    }) {
        return;
    }
    let before = harness_support::editor_design_dump();
    let idle = drive::with_hands(ctx, EDITOR_LESSON, solving::show_editor);
    ctx.expect(
        idle.is_ok()
            && harness_support::editor_design_dump() == before
            && viewport.get_view_owner() == 1
            && !viewport.get_previewing(),
        CHECK,
        format!("with nothing in the way: {idle:?}"),
    );
}

/// The runs, each in a fresh app.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "tutorial:route_check_material",
            seed: existing_install,
            run: choosing_a_material_is_one_undo_step,
        },
        Scenario {
            name: "tutorial:route_check_editor",
            seed: existing_install,
            run: the_editor_route_leaves_a_view_only_design_and_keeps_a_preview,
        },
    ]
}
