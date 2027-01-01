//! Scenarios: the planner's exclusion writes.
//!
//! Restoring excluded designs is a job for a background thread. Two journeys of that write:
//!
//! * an interrupted restore: the write fails (the seam
//!   `harness_support::fail_next_exclusion_write`), the list keeps every excluded design, the error
//!   line says so, and the next restore is not blocked by the one that failed;
//! * a plan asked for while the restore is still being saved: Plan refuses with the saving note
//!   and starts nothing; once the write has landed, Plan runs.
//!
//! No Slint callback is new: `restore_all_excluded`, `toggle_exclude` and `plan` have their rows.

use super::{
    Scenario, existing_install,
    planner_runs::{PlanRequest, open_ready_planner, set_block},
};
use crate::support::{
    Ctx,
    app::wait_until,
    library_designs, stays,
};
use pleochroma_cut::{
    LibraryModel, RoughPlanModel, RoughPlannerWindow,
    harness_effects::judges::planner::replanned_problem, harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "planner_interrupted_restore_keeps_the_exclusions",
            seed: existing_install,
            run: interrupted_restore,
        },
        Scenario {
            name: "planner_plan_while_restoring_is_refused",
            seed: existing_install,
            run: plan_while_restoring,
        },
    ]
}

/// Which designs [`planned_and_excluded`] excludes.
#[derive(Clone, Copy)]
enum Which {
    /// Up to two of the designs the layouts show.
    Two,
    /// Every design of the library.
    Whole,
}

/// Opens the planner, plans a small block and excludes `which` designs. Returns the window and
/// the excluded ids, or `None` after a failed check.
fn planned_and_excluded(
    ctx: &mut Ctx<'_>,
    which: Which,
) -> Option<(RoughPlannerWindow, Vec<i32>)> {
    if !ctx.relaunch_with_library(&library_designs()) {
        return None;
    }
    let window = match open_ready_planner(ctx.app) {
        Ok(window) => window,
        Err(why) => {
            ctx.expect(false, "planner-opens", why);
            return None;
        }
    };
    let model = window.global::<RoughPlanModel>();
    set_block(&window, ["40", "30", "25"]);
    model.set_max_designs(3);
    let planned = PlanRequest::send(&window, || model.invoke_plan()).finish();
    let mut ids: Vec<i32> = Vec::new();
    for row in model.get_results().iter() {
        for group in row.groups.iter() {
            if !ids.contains(&group.entry_id) {
                ids.push(group.entry_id);
            }
        }
    }
    if !ctx.expect(
        planned.is_ok() && !ids.is_empty(),
        "plan-gives-designs",
        format!("the plan showed no design to exclude: {planned:?}"),
    ) {
        return None;
    }
    match which {
        Which::Two => ids.truncate(2),
        Which::Whole => {
            ids = ctx
                .app
                .ui()
                .global::<LibraryModel>()
                .get_diagram_list()
                .iter()
                .map(|row| row.id)
                .collect();
        }
    }
    let mut excluded = 0_i32;
    for &id in &ids {
        model.invoke_toggle_exclude(id);
        excluded += 1;
        wait_until(Duration::from_secs(10), || {
            model.get_excluded_count() == excluded
        });
    }
    ctx.expect(
        model.get_excluded_count() == excluded,
        "designs-excluded",
        format!(
            "{excluded} designs were excluded but the planner lists {}",
            model.get_excluded_count()
        ),
    )
    .then_some((window, ids))
}

/// A restore whose write is interrupted leaves every design excluded and says so, and the
/// restore asked for again afterwards is carried out (the failed write is no longer pending).
///
/// The seam fails the write before any mark changes, so this pins the window's handling of a
/// failed write (the transaction itself is pinned by
/// `a_batch_write_that_fails_part_way_changes_no_mark`).
fn interrupted_restore(ctx: &mut Ctx<'_>) {
    let Some((window, ids)) = planned_and_excluded(ctx, Which::Two) else {
        return;
    };
    let excluded = ids.len();
    let model = window.global::<RoughPlanModel>();
    model.set_error_text("".into());
    let fault = harness_support::fail_next_exclusion_write();
    model.invoke_restore_all_excluded();
    let answered = wait_until(Duration::from_secs(10), || {
        !model.get_error_text().is_empty()
    });
    ctx.expect(
        answered
            && model
                .get_error_text()
                .contains("Could not change the planner exclusion")
            && fault.reached(),
        "interrupted-restore-says-so",
        format!(
            "an interrupted restore did not show its error: {:?}",
            model.get_error_text()
        ),
    );
    let held = stays("the excluded list stays", Duration::from_secs(1), || {
        usize::try_from(model.get_excluded_count()) == Ok(excluded)
    });
    ctx.expect(
        held.is_ok(),
        "interrupted-restore-keeps-the-list",
        format!(
            "an interrupted restore changed the excluded list: {} of {excluded} left",
            model.get_excluded_count()
        ),
    );
    model.set_error_text("".into());
    model.set_status_text("".into());
    model.invoke_restore_all_excluded();
    let restored = wait_until(Duration::from_secs(10), || model.get_excluded_count() == 0);
    ctx.expect(
        restored
            && !model
                .get_status_text()
                .as_str()
                .contains("still being saved"),
        "restore-after-the-interrupted-one-runs",
        format!(
            "the restore after an interrupted one did not run: {} excluded, status {:?}",
            model.get_excluded_count(),
            model.get_status_text()
        ),
    );
    ctx.check_health("planner interrupted restore");
}

/// Plan pressed while the restore is still being saved refuses with the saving note and
/// starts nothing; after the write landed, Plan runs. Every design was excluded, so that plan can
/// only be made of restored designs.
///
/// Fails when the plan starts at once: it then reads the library before the marks are written
/// and plans without the designs being restored.
fn plan_while_restoring(ctx: &mut Ctx<'_>) {
    let Some((window, excluded)) = planned_and_excluded(ctx, Which::Whole) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    model.set_error_text("".into());
    // Both calls come from this one UI-thread turn, so the write's answer cannot have landed.
    model.invoke_restore_all_excluded();
    model.invoke_plan();
    ctx.expect(
        !model.get_running()
            && !model.get_confirm_replace_open()
            && model.get_error_text().contains("still being saved"),
        "plan-refused-while-restoring",
        format!(
            "Plan was not refused while the restore was being saved: running {}, error {:?}",
            model.get_running(),
            model.get_error_text()
        ),
    );
    let restored = wait_until(Duration::from_secs(10), || model.get_excluded_count() == 0);
    if !ctx.expect(
        restored,
        "restore-lands",
        "the restore did not finish within 10 s",
    ) {
        return;
    }
    model.set_error_text("".into());
    let request = PlanRequest::send(&window, || model.invoke_plan());
    let ran = request.replace().and_then(|()| request.finish());
    ctx.expect(
        ran.is_ok(),
        "plan-runs-after-the-restore",
        format!("Plan did not run after the restore landed: {ran:?}"),
    );
    let planned: Vec<i32> = model
        .get_results()
        .row_data(0)
        .map_or_default(|row| row.groups.iter().map(|group| group.entry_id).collect());
    let problem = replanned_problem(&excluded, &planned);
    ctx.expect(
        problem.is_none(),
        "restored-design-is-planned",
        problem.unwrap_or_default(),
    );
    ctx.check_health("planner plan while restoring");
}
