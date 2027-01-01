//! Saves that meet a failure or lose their last star while the name row is open.

use super::{
    super::{Piece, Scenario, existing_install},
    open_planner, plan_block,
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    library_designs,
};
use pleochroma_cut::{RoughPlanModel, harness_support};
use pleochroma_cut_core::rough_plan::saved::format::parse_and_validate_plan;
use pleochroma_editor::rough_planner::saved_texts::NO_STARRED_LAYOUT;
use slint::{ComponentHandle, Model};
use std::time::Duration;

const SAVE_RUNNING: &str = "A plan is being saved. Wait for it to finish.";

/// The pieces of this file.
pub(super) fn pieces() -> [Piece; 2] {
    [
        Scenario {
            name: "a_failed_save_after_an_edit_is_told",
            seed: existing_install,
            run: a_failed_save_after_an_edit_is_told,
        }
        .into(),
        Scenario {
            name: "removing_the_last_star_stops_the_save",
            seed: existing_install,
            run: removing_the_last_star_stops_the_save,
        }
        .into(),
    ]
}

/// A save that fails after an edit is told, and nothing else starts while it runs.
fn a_failed_save_after_an_edit_is_told(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    if !plan_block(ctx, &window) {
        return;
    }
    let model = window.global::<RoughPlanModel>();
    let before = model.get_saved_plans().row_count();
    model.invoke_select_result(0);
    model.invoke_begin_save(false);
    pump(150);
    model.set_save_name("Locked Out".into());
    let holder = rusqlite::Connection::open(harness_support::database_path())
        .and_then(|holder| holder.execute_batch("BEGIN IMMEDIATE").map(|()| holder));
    let Ok(holder) = holder else {
        ctx.expect(false, "save-hold", "the library could not be held");
        return;
    };
    model.invoke_confirm_save();
    model.invoke_stone_action(0, harness_support::stone_menu::REASON, "late".into());
    model.invoke_begin_save(false);
    ctx.expect(
        model.get_error_text() == SAVE_RUNNING && !model.get_save_name_open(),
        "save-one-at-a-time",
        "a second Save while one ran was not refused",
    );
    let ended = ctx.wait_for("the failed save ends", Duration::from_secs(30), || {
        !model.get_saving()
    });
    if !ended {
        return;
    }
    let error = model.get_error_text();
    ctx.expect(
        !error.is_empty()
            && error != SAVE_RUNNING
            && model.get_save_name_open()
            && model.get_save_name() == "Locked Out",
        "save-failure-told",
        format!("after a failed save the error line reads {error:?}"),
    );
    if holder.execute_batch("ROLLBACK").is_err() {
        ctx.expect(false, "save-release", "the library could not be released");
        return;
    }
    model.invoke_confirm_save();
    ctx.wait_for("the second save is listed", Duration::from_secs(15), || {
        model.get_saved_plans().row_count() > before
    });
    ctx.check_health("failed save");
}

/// The last star goes while the name row of a starred save is open: nothing is saved until a
/// layout is starred again.
fn removing_the_last_star_stops_the_save(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    if !plan_block(ctx, &window) {
        return;
    }
    let model = window.global::<RoughPlanModel>();
    let before = model.get_saved_plans().row_count();
    model.invoke_toggle_keep(0);
    pump(150);
    model.invoke_begin_save(model.get_keep_count() > 0);
    pump(150);
    model.set_save_name("One Starred".into());
    model.invoke_toggle_keep(0);
    pump(150);
    ctx.expect(
        model.get_save_name_open() && model.get_save_selected_only() && model.get_keep_count() == 0,
        "star-removed-row",
        "the name row of the starred save does not count zero stars",
    );
    model.invoke_confirm_save();
    pump(250);
    ctx.expect(
        model.get_error_text() == NO_STARRED_LAYOUT
            && !model.get_saving()
            && model.get_saved_plans().row_count() == before,
        "star-removed-refused",
        "a starred save without a star was not refused",
    );
    model.invoke_toggle_keep(0);
    pump(150);
    model.invoke_confirm_save();
    let listed = wait_until(Duration::from_secs(15), || {
        model.get_saved_plans().row_count() > before
    });
    ctx.expect(listed, "star-back-saved", "the starred save was not listed");
    let stored = rusqlite::Connection::open(harness_support::database_path()).and_then(|db| {
        db.query_row(
            "SELECT payload FROM saved_rough_plans WHERE name = 'One Starred'",
            [],
            |row| row.get::<_, String>(0),
        )
    });
    let layouts = stored
        .ok()
        .and_then(|payload| parse_and_validate_plan(&payload).ok())
        .map(|plan| plan.layouts.len());
    ctx.expect(
        layouts == Some(1),
        "star-one-layout",
        format!("the stored plan holds {layouts:?} layouts, not the starred one"),
    );
    ctx.check_health("starred save");
}
