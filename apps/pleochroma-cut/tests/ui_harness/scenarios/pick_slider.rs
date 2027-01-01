//! Scenarios: a move of the Cut slider by the program (Pick Meet, Cutting Mode, the Diagram) is
//! no move of the cutter for a lesson, and it asks for no second replan.

use super::{
    Scenario, editor::solved_template, existing_install, meet_pick::prepare_tier,
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    driving, library_designs, settle_solid_view,
};
use pleochroma_cut::{
    CuttingModeModel, EditorModel, LibraryModel, MainWindow, ManipulateModel, SolidPreviewModel,
    ViewportModel, harness_support,
};
use slint::{ComponentHandle, Model, platform::Key};
use std::time::{Duration, Instant};

/// How long a step of the journey may take.
const BOUND: Duration = Duration::from_secs(30);
/// How long no planned request must reach the render gate before the replans are at rest.
const REST: Duration = Duration::from_secs(1);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "pick_mode_moves_the_slider_without_the_cutter",
            seed: existing_install,
            run: pick_mode_moves_the_slider_without_the_cutter,
        },
        Scenario {
            name: "a_clean_picture_ends_pick_meet_and_puts_the_slider_back",
            seed: existing_install,
            run: a_clean_picture_ends_pick_meet,
        },
        Scenario {
            name: "accepting_a_corner_plans_once",
            seed: existing_install,
            run: accepting_a_corner_plans_once,
        },
    ]
}

/// How many moves of the Cut slider were reported to the lessons.
fn slider_events() -> usize {
    harness_support::tutorial_events()
        .iter()
        .filter(|name| name.starts_with("cut_slider_"))
        .count()
}

/// How many planned frames were asked for, once no more arrive.
fn replans_at_rest(ctx: &mut Ctx<'_>) -> u64 {
    let planned = || {
        harness_support::hover_diagnostic_snapshot()
            .frames
            .planned_submitted
    };
    let mut last = planned();
    let mut since = Instant::now();
    ctx.wait_for("the replans rest", BOUND, || {
        let now = planned();
        if now != last {
            last = now;
            since = Instant::now();
        }
        since.elapsed() >= REST
    });
    last
}

/// The Table of the template design, meeting any vertex, so that it can take a pick.
fn table_to_pick(ctx: &mut Ctx<'_>) -> Option<(MainWindow, i32)> {
    let ui = solved_template(ctx)?;
    let row = prepare_tier(ctx, &ui, "Table", 0, "")?;
    let manipulate = ui.global::<ManipulateModel>();
    ctx.wait_for("the Table can take a pick", BOUND, || {
        manipulate.get_pick_available()
    })
    .then_some((ui, row))
}

/// Arms pick mode and waits until a corner can be clicked. Returns the ring's place.
fn arm(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<(f32, f32)> {
    let manipulate = ui.global::<ManipulateModel>();
    manipulate.set_pick_mode(true);
    manipulate.invoke_pick_toggled();
    pump(150);
    let mut at = None;
    let lit = wait_until(BOUND, || {
        let ring = manipulate.get_pick_rings().iter().find(|ring| ring.kind == 0);
        let Some(ring) = ring else {
            return false;
        };
        manipulate.invoke_pick_hover(ring.x, ring.y);
        at = Some((ring.x, ring.y));
        manipulate.get_pick_lit() >= 0
    });
    ctx.expect(
        lit,
        "pick-ring-lights",
        format!(
            "no pickable ring lit: {}",
            harness_support::meet_pick_report(ui)
        ),
    )
    .then_some(at)
    .flatten()
}

/// Takes the picture's user-selection route, which dispatches the changed callback once.
fn select_row(ui: &MainWindow, row: i32) {
    ui.global::<EditorModel>().invoke_pick_tier(row);
    pump(300);
}

/// A traced view without the Solid layer and a library design both end pick mode, and the Cut
/// slider goes back to where the cutter left it.
fn a_clean_picture_ends_pick_meet(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some((ui, _)) = table_to_pick(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let own_title = "Pick Meet's open design";
    let answer = editor.invoke_commit_design_title(own_title.into());
    if !ctx.expect(
        answer.is_empty() && editor.get_is_dirty() && editor.get_design_title() == own_title,
        "pick-library-keeps-a-dirty-design",
        format!(
            "title {:?}, dirty {}, edit answer {answer:?}",
            editor.get_design_title(),
            editor.get_is_dirty(),
        ),
    ) {
        return;
    }
    let solid = ui.global::<SolidPreviewModel>();
    let manipulate = ui.global::<ManipulateModel>();
    solid.set_tier_cutoff(2);
    solid.invoke_tier_cutoff_changed();
    pump(200);
    if arm(ctx, &ui).is_none() {
        return;
    }
    // As the view switch does: the property, then the callback that follows the picture.
    solid.set_view_mode(1);
    solid.invoke_view_mode_changed(1);
    ctx.wait_for("a traced view ends pick mode", BOUND, || {
        !manipulate.get_pick_mode()
    });
    ctx.expect(
        solid.get_tier_cutoff() == 2,
        "slider-back-after-a-clean-view",
        format!("the slider stands at {}", solid.get_tier_cutoff()),
    );

    solid.set_view_mode(0);
    solid.invoke_view_mode_changed(0);
    pump(300);
    if arm(ctx, &ui).is_none() {
        return;
    }
    let library = ui.global::<LibraryModel>();
    let viewport = ui.global::<ViewportModel>();
    ctx.wait_for("the library has a row", BOUND, || {
        library.get_diagram_list().row_count() > 0
    });
    let Some(item) = library.get_diagram_list().row_data(0) else {
        ctx.expect(false, "library-row", "the library has no row");
        return;
    };
    library.invoke_select_diagram(item.id);
    ctx.wait_for("the distinct library design is on the picture", BOUND, || {
        library.get_current_detail().id == item.id
            && library.get_detail_geometry_ready()
            && viewport.get_view_owner() == 2
            && !manipulate.get_pick_mode()
    });
    ctx.expect(
        !manipulate.get_pick_mode()
            && solid.get_tier_cutoff() == 2
            && editor.get_is_dirty()
            && editor.get_design_title() == own_title,
        "library-row-ends-pick-mode",
        format!(
            "pick mode {}, slider {}",
            manipulate.get_pick_mode(),
            solid.get_tier_cutoff()
        ),
    );
    ctx.check_health("pick mode and the picture");
}

/// Arm, Escape, the Diagram and Cutting Mode: only the move by hand is reported.
fn pick_mode_moves_the_slider_without_the_cutter(ctx: &mut Ctx<'_>) {
    let Some((ui, _)) = table_to_pick(ctx) else {
        return;
    };
    let solid = ui.global::<SolidPreviewModel>();
    let manipulate = ui.global::<ManipulateModel>();
    let before = slider_events();
    solid.set_tier_cutoff(2);
    solid.invoke_tier_cutoff_changed();
    pump(200);

    if arm(ctx, &ui).is_none() {
        return;
    }
    driving::stroke(ui.window(), Key::Escape);
    ctx.wait_for("Escape leaves pick mode", BOUND, || !manipulate.get_pick_mode());
    solid.set_view_mode(3);
    ctx.wait_for("the Diagram shows the finished stone", BOUND, || {
        solid.get_tier_cutoff() == -1
    });
    solid.set_view_mode(0);
    pump(200);
    let model = ui.global::<CuttingModeModel>();
    model.invoke_open_cutting_mode();
    ctx.wait_for("the picture of the step is drawn", BOUND, || {
        !model.get_busy() && model.get_step_count() > 0 && model.get_stone_drawn()
    });
    driving::stroke(ui.window(), Key::Escape);
    pump(200);
    let settled = settle_solid_view(&ui);
    ctx.expect(
        settled.is_ok(),
        "picture-settles",
        settled.err().unwrap_or_default(),
    );

    let reported = slider_events() - before;
    ctx.expect(
        reported == 1,
        "only-the-hand-move",
        format!("{reported} slider events for one move by hand"),
    );
    ctx.check_health("program moves of the Cut slider");
}

/// One replan per accepted corner and per new selection while the mode is armed.
fn accepting_a_corner_plans_once(ctx: &mut Ctx<'_>) {
    let Some((ui, row)) = table_to_pick(ctx) else {
        return;
    };
    let manipulate = ui.global::<ManipulateModel>();
    let before_events = slider_events();

    let Some((x, y)) = arm(ctx, &ui) else {
        return;
    };
    // The pick edits the design. Its background solve would plan the picture a second time,
    // so it is held off while the pick's own replans are counted.
    let hold = harness_support::hold_auto_solve_off();
    let before = replans_at_rest(ctx);
    manipulate.invoke_pick_click(x, y);
    ctx.wait_for("the pick ends pick mode", BOUND, || !manipulate.get_pick_mode());
    let asked = replans_at_rest(ctx) - before;
    drop(hold);
    ctx.expect(
        asked == 1,
        "one-replan-per-corner",
        format!("accepting a corner asked for {asked} replans"),
    );

    select_row(&ui, row);
    let other = {
        let tiers = ui.global::<EditorModel>().get_tiers();
        (0..tiers.row_count())
            .find(|&i| {
                tiers
                    .row_data(i)
                    .is_some_and(|tier| tier.name.as_str() == "Crown Main")
            })
            .and_then(|i| i32::try_from(i).ok())
    };
    let Some(other) = other else {
        ctx.expect(false, "pick-tier", "no tier named Crown Main");
        return;
    };
    if arm(ctx, &ui).is_none() {
        return;
    }
    let before = replans_at_rest(ctx);
    select_row(&ui, other);
    let asked = replans_at_rest(ctx) - before;
    ctx.expect(
        asked == 1 && !manipulate.get_pick_mode()
            && ui.global::<EditorModel>().get_selected_tier_index() == other,
        "one-replan-per-selection",
        format!("a selection while armed asked for {asked} replans"),
    );

    let reported = slider_events() - before_events;
    ctx.expect(
        reported == 0,
        "no-slider-events",
        format!("{reported} slider events without a move by hand"),
    );
    ctx.check_health("one replan per pick");
}
