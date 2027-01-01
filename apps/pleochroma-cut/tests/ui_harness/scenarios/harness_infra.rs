//! Scenario: the harness's own plumbing. Its checks run the production helpers
//! of the harness (the wipe check, the launch ids) and record a
//! finding when one of them hides a failure.

mod hands;
mod launch;
mod pass;
mod press;
mod run;
mod seeds;
mod snapshot;
mod states;

use super::{Scenario, existing_install};
use crate::support::{
    Ctx,
    app::pump,
    ctx::{is_new_toast, shutdown_details},
    library_source,
    profile::left_behind,
    published_designs,
};
use pleochroma_cut::{RenderJobsModel, harness_effects::ends::library_note, harness_support};
use pleochroma_vault::{
    db::sqlite::Database,
    model::render_job::{NewRenderJob, RenderJobKind},
};
use slint::{ComponentHandle, Model};
use std::{fs, path::Path};
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "harness-infrastructure",
            seed: existing_install,
            run: harness_infrastructure,
        },
        Scenario {
            name: "the_hands_say_what_they_did_not_find",
            seed: existing_install,
            run: hands::the_hands_say_what_they_did_not_find,
        },
        Scenario {
            name: "an_expected_message_is_waited_for_and_hidden",
            seed: existing_install,
            run: hands::an_expected_message_is_waited_for_and_hidden,
        },
        Scenario {
            name: "a_pass_whose_state_was_not_reached_ends_with_the_reason",
            seed: existing_install,
            run: hands::a_pass_whose_state_was_not_reached_ends_with_the_reason,
        },
    ]
}

/// A wipe that left something behind is an error naming it; each launch has its own id.
fn wipe_and_launch_checks(ctx: &mut Ctx<'_>) {
    let present = ctx.scratch_file("left-behind.txt");
    ctx.expect(
        fs::write(&present, b"x").is_ok(),
        "harness-infra",
        "the scratch file cannot be written",
    );
    let missing = ctx.scratch_file("never-written.txt");
    ctx.expect(
        left_behind(std::slice::from_ref(&present)).is_err_and(|e| e.contains("left-behind.txt")),
        "harness-infra",
        "a file that survived the wipe must be reported",
    );
    ctx.expect(
        left_behind(&[missing]).is_ok(),
        "harness-infra",
        "a wiped path must pass the check",
    );
    ctx.expect(
        !ctx.app.is_shut_down() && ctx.app.launch_id() > 0,
        "harness-infra",
        "a launched app has a launch id and is not shut down",
    );
}

/// The library copy holds the rows committed after the last checkpoint and none of the render jobs.
fn library_copy_holds_the_live_rows(ctx: &mut Ctx<'_>) {
    let source = ctx.scratch_file("snapshot-source.sqlite");
    let target = ctx.scratch_file("snapshot-target.sqlite");
    let rows = (|| -> Result<i64, String> {
        let db = rusqlite::Connection::open(&source).map_err(|e| e.to_string())?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; \
             CREATE TABLE t(x INTEGER); INSERT INTO t VALUES (1),(2),(3); \
             CREATE TABLE render_jobs(id INTEGER); INSERT INTO render_jobs VALUES (7),(8); \
             CREATE TABLE material_color_variants(id INTEGER); \
             INSERT INTO material_color_variants VALUES (1);",
        )
        .map_err(|e| e.to_string())?;
        // The writer stays open, so the rows live only in its -wal file.
        library_source::copy_database(&source, &target)?;
        let copy = rusqlite::Connection::open(&target).map_err(|e| e.to_string())?;
        let jobs: i64 = copy
            .query_row("SELECT COUNT(*) FROM render_jobs", [], |row| row.get(0))
            .map_err(|e| e.to_string())?;
        if jobs != 0 {
            return Err(format!(
                "{jobs} render job(s) of the original stayed in the copy"
            ));
        }
        let variants = |file: &rusqlite::Connection| -> Result<i64, String> {
            file.query_row("SELECT COUNT(*) FROM material_color_variants", [], |row| {
                row.get(0)
            })
            .map_err(|e| e.to_string())
        };
        let (in_copy, in_source) = (variants(&copy)?, variants(&db)?);
        if (in_copy, in_source) != (0, 1) {
            return Err(format!(
                "saved variants: {in_copy} in the copy and {in_source} in the source"
            ));
        }
        copy.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0))
            .map_err(|e| e.to_string())
    })();
    ctx.expect(
        rows == Ok(3),
        "harness-infra",
        format!("the snapshot must hold the rows of the live -wal, got {rows:?}"),
    );
}

/// Writes a library at `source` that holds the designs of the app's own and one waiting job.
fn library_with_a_job(source: &Path) -> Result<(), String> {
    library_source::copy_database(&harness_support::database_path(), source)?;
    let path = source.to_str().ok_or("the library's path is no text")?;
    let database = Database::new(Some(path)).map_err(|e| format!("{e:#}"))?;
    let job = NewRenderJob {
        kind: RenderJobKind::Still,
        label: "left over",
        summary: "test",
        frames_total: 1,
        output_path: "gem.png",
        snapshot_version: 1,
        snapshot: "{}",
    };
    database
        .add_render_job(&job, 1)
        .map(drop)
        .map_err(|e| format!("{e:#}"))
}

/// How many render jobs the library at `source` holds.
fn jobs_in(source: &Path) -> Result<usize, String> {
    let path = source.to_str().ok_or("the library's path is no text")?;
    let database = Database::new(Some(path)).map_err(|e| format!("{e:#}"))?;
    database
        .list_render_jobs()
        .map(|jobs| jobs.len())
        .map_err(|e| format!("{e:#}"))
}

/// A library with a waiting job gives an app without one: no row, no Jobs button, and the
/// job stays where it was.
fn library_copy_starts_without_render_jobs(ctx: &mut Ctx<'_>) {
    let source = ctx.scratch_file("jobs-source.sqlite");
    if let Err(why) = library_with_a_job(&source) {
        ctx.expect(false, "harness-infra", why);
        return;
    }
    if let Err(why) = library_source::relaunch_with_database(ctx, &source) {
        ctx.expect(false, "harness-infra", why);
        return;
    }
    // The app lists its jobs on a worker: a job that came along is on screen only then.
    pump(2000);
    let rows = ctx
        .app
        .ui()
        .global::<RenderJobsModel>()
        .get_rows()
        .row_count();
    let buttons = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("JobsChip")
        .find_all()
        .iter()
        .flat_map(|chip| {
            chip.query_descendants()
                .match_accessible_role(AccessibleRole::Button)
                .find_all()
        })
        .filter(|button| button.size().width > 0.0)
        .count();
    ctx.expect(
        rows == 0 && buttons == 0,
        "harness-infra",
        format!("the copy must start without jobs: {rows} row(s), {buttons} Jobs button(s)"),
    );
    let kept = jobs_in(&source);
    ctx.expect(
        kept == Ok(1),
        "harness-infra",
        format!("the source must keep its job, got {kept:?}"),
    );
}

/// A sample count that is not a power of two is not rounded down unseen; the stored
/// value is the count the slider sets, the nearest one.
fn sample_counts_are_effective(ctx: &mut Ctx<'_>) {
    let counts: Vec<u32> = [1, 300, 400, 1000, 5000, 64]
        .into_iter()
        .map(crate::support::samples::effective_spp)
        .collect();
    ctx.expect(
        counts == [8, 256, 512, 1024, 1024, 64],
        "harness-infra",
        format!("effective sample counts were {counts:?}"),
    );
}

/// A shutdown that reports a failure (the app-side seam
/// `fail_next_shutdown`) is recorded by the harness app and becomes a `shutdown` finding text;
/// the next clean shutdown reports nothing; and the reported-toast key of one launch does not
/// hide the same toast of the next launch.
fn shutdown_failure_is_reported_and_the_toast_key_resets(ctx: &mut Ctx<'_>) {
    let before = ctx.app.launch_id();
    let fault = harness_support::fail_next_shutdown();
    let relaunched = ctx.app.relaunch(ctx.profile, &ctx.seed);
    ctx.expect(
        relaunched.is_ok(),
        "harness-infra",
        format!("the relaunch after an injected shutdown failure failed: {relaunched:?}"),
    );
    let problems = ctx.app.take_shutdown_problems();
    let details = shutdown_details("injected", &problems);
    let reached = fault.reached();
    ctx.expect(
        details == ["injected: close_all_windows left the injected window open"] && reached,
        "harness-infra",
        format!(
            "an injected shutdown failure must become one shutdown finding text: {details:?}, \
             reached {reached}"
        ),
    );
    let after = ctx.app.launch_id();
    ctx.expect(
        after > before,
        "harness-infra",
        "a relaunch must have a later launch id",
    );
    let relaunched = ctx.app.relaunch(ctx.profile, &ctx.seed);
    let quiet = ctx.app.take_shutdown_problems().is_empty();
    ctx.expect(
        relaunched.is_ok() && quiet,
        "harness-infra",
        "a clean shutdown after the injected one must report nothing",
    );
    let mut reported = None;
    let toast = |launch| (launch, 1, "error".to_string());
    let key_resets = is_new_toast(&mut reported, toast(after))
        && !is_new_toast(&mut reported, toast(after))
        && is_new_toast(&mut reported, toast(ctx.app.launch_id()));
    ctx.expect(
        key_resets,
        "harness-infra",
        "the toast already reported must stay quiet, and the same toast of a later launch must be new",
    );
}

fn harness_infrastructure(ctx: &mut Ctx<'_>) {
    if let Err(why) = pleochroma_vault::test_designs::check_library() {
        ctx.expect(false, "harness-infra", why);
    }
    if let Some(note) = published_designs().err().as_ref().map(library_note) {
        ctx.report.note(note);
    }
    shutdown_failure_is_reported_and_the_toast_key_resets(ctx);
    sample_counts_are_effective(ctx);
    launch::launch_and_reseed_failures_are_isolated(ctx);
    wipe_and_launch_checks(ctx);
    library_copy_holds_the_live_rows(ctx);
    snapshot::library_copy_holds_one_revision_under_writes(ctx);
    library_copy_starts_without_render_jobs(ctx);
    launch::a_relaunch_keeps_what_the_shutdown_before_it_found(ctx);
    launch::a_closed_window_leaves_no_holder(ctx);
    run::a_missing_library_gives_templates_or_a_named_skip(ctx);
    seeds::the_two_seeds_store_two_sources(ctx);
    run::a_relaunch_without_a_design_is_refused(ctx);
    run::a_scenario_ends_with_its_own_findings(ctx);
    run::a_window_left_open_at_shutdown_is_named(ctx);
    run::a_missing_button_is_a_finding(ctx);
    run::an_expected_message_is_dismissed_and_an_unexpected_one_is_not(ctx);
    run::the_planner_states_run_on_template_designs(ctx);
    run::a_plan_request_does_not_count_an_older_run(ctx);
    run::the_seeded_plan_works_on_template_designs(ctx);
    run::a_state_that_is_not_reached_names_the_missing_step(ctx);
    run::a_template_whose_solve_does_not_end_is_not_handed_out(ctx);
    run::a_pass_presses_nothing_behind_a_dialog(ctx);
    pass::the_file_holds_a_change_the_moment_it_is_asked_for(ctx);
    pass::a_launching_pass_keeps_what_the_shutdown_found(ctx);
    press::the_last_button_wins_and_a_missing_one_is_named(ctx);
    states::a_greyed_out_control_is_not_pressed_and_not_counted(ctx);
    states::a_field_that_is_greyed_out_takes_no_text(ctx);
    states::a_row_in_the_middle_of_a_long_list_is_reached(ctx);
    states::a_library_row_is_opened_and_then_held(ctx);
}
