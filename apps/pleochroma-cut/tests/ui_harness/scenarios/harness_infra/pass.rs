//! Checks of a click pass that launches by itself and of the settings barrier.

use crate::support::{Ctx, library_designs, relaunch_on_designs, smoke::pleochroma_smoke};
use pleochroma_cut::{PreferencesModel, harness_support};
use slint::ComponentHandle;

/// A window left open by a pass that launches the app itself is still reported afterwards.
pub(super) fn a_launching_pass_keeps_what_the_shutdown_found(ctx: &mut Ctx<'_>) {
    let seed = ctx.seed.clone();
    let profile = ctx.profile;
    let designs = library_designs();
    let fault = harness_support::fail_next_shutdown();
    let (_, report) = ctx.with_scratch_report(|inner| {
        let smoke = pleochroma_smoke("shutdown").max_controls(0);
        inner.smoke_main_launching(&smoke, &mut |app| {
            relaunch_on_designs(app, profile, &seed, &designs)
        })
    });
    let problems = ctx.app.take_shutdown_problems();
    let reached = fault.reached();
    ctx.expect(
        matches!(problems.as_slice(), [only] if only.contains("close_all_windows"))
            && reached
            && matches!(report.findings(), [only] if only.check == "empty-pass"),
        "harness-infra",
        format!(
            "a launching pass: kept {problems:?}, reached {reached}, {:?}",
            report.findings()
        ),
    );
}

/// The settings file holds a change at the moment the harness asks for it.
pub(super) fn the_file_holds_a_change_the_moment_it_is_asked_for(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let preferences = ui.global::<PreferencesModel>();
    let was = preferences.get_simple_mode();
    preferences.invoke_simple_mode_changed(!was);
    let changed = harness_support::settings_on_disk();
    preferences.invoke_simple_mode_changed(was);
    let back = harness_support::settings_on_disk();
    let line = |simple: bool| {
        let mode = if simple { "simple" } else { "advanced" };
        format!("ui_mode = \"{mode}\"")
    };
    let holds = changed
        .as_ref()
        .is_ok_and(|text| text.contains(&line(!was)))
        && back.as_ref().is_ok_and(|text| text.contains(&line(was)));
    ctx.expect(
        holds,
        "harness-infra",
        format!(
            "the settings file after a change from simple {was}: {:?}, then {:?}",
            changed.map(|_| "read"),
            back.map(|_| "read")
        ),
    );
}
