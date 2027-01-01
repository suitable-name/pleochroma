//! Scenarios: Design Paths when a worker thread cannot be started.
//!
//! `paths_refused_threads_leave_nothing_busy_and_retry` : the look at the
//! design, the run, its ticker, the pictures' worker and the detail page's worker are each
//! refused once. After every
//! refusal nothing is left running, tracing or measuring, and doing the same again through the
//! page succeeds.

use super::{
    Scenario, design_helpers::raise_inspector, existing_install,
    explore_window::{
        WIDE_LOST_NOTE, detail_measured, open_paths_after_sensing, pictures_settled,
    },
};
use crate::support::{Ctx, ElementHandle, HarnessApp, app::pump, driving};
use pleochroma_cut::{
    CommandModel, MainWindow, PathsModel, PreferencesModel, harness_routes::control::Control,
    harness_support,
};
use pleochroma_editor::long_jobs::LongJob;
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The tag of a picture whose trace failed (`explore::pictures`).
const PICTURE_FAILED_TAG: &str = "Picture unavailable";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "paths_refused_threads_leave_nothing_busy_and_retry",
            seed: existing_install,
            run: refused_threads,
        },
        Scenario {
            name: "paths_follow_the_jobs_of_other_panels",
            seed: existing_install,
            run: other_jobs,
        },
    ]
}

/// The hint of the free "Explore Paths" button.
const EXPLORE_HINT: &str = "Look for ways forward on this design, with the options above.";

/// The button "Explore Paths" of the Paths view.
pub(super) fn explore_button(app: &HarnessApp) -> Option<ElementHandle> {
    app.main_view()
        .root
        .query_descendants()
        .match_id("PathsView::explore_button")
        .find_first()
        .filter(|element| {
            element.accessible_role() == Some(AccessibleRole::Button)
                && element.accessible_label().as_deref() == Some("Explore Paths")
        })
}

/// Brings the real button into the inspector's scroll area before testing disabled states.
pub(super) fn reveal_explore_button(ctx: &mut Ctx<'_>) -> bool {
    raise_inspector(ctx.app);
    let button = Control::named("Explore Paths")
        .id("PathsView::explore_button")
        .role(AccessibleRole::Button)
        .inside_component("PathsView");
    if let Err(why) = driving::scroll_to(ctx.app, "EditorView", button) {
        ctx.expect(false, "paths-explore-button", why);
        return false;
    }
    true
}

/// Fails unless the button is enabled as `enabled` says and described by `said`.
fn expect_button(ctx: &mut Ctx<'_>, when: &str, enabled: bool, said: &str) {
    let button = explore_button(ctx.app);
    let found = button.as_ref().map(|button| {
        (
            button.accessible_enabled(),
            button.accessible_description().unwrap_or_default(),
        )
    });
    ctx.expect(
        found
            .as_ref()
            .is_some_and(|(is, text)| *is == Some(enabled) && text.as_str() == said),
        "paths-follow-other-jobs",
        format!("{when}: Explore Paths reads {found:?}, not {enabled} with {said:?}"),
    );
}

/// "Explore Paths" is locked, with the reason, while another panel's job runs and free again when
/// it ends, in the same turn. Fails when the button waits for the panel's timer.
fn other_jobs(ctx: &mut Ctx<'_>) {
    if !open_paths_after_sensing(ctx) || !reveal_explore_button(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    for (job, reason) in [
        (LongJob::Optimize, "Wait for Optimize to finish."),
        (LongJob::Solve, "Wait for Solve to finish."),
    ] {
        expect_button(ctx, "before the job", true, EXPLORE_HINT);
        let held = harness_support::hold_long_job(&ui, job);
        pump(0);
        expect_button(ctx, "while the job is held", false, reason);
        drop(held);
        pump(0);
        expect_button(ctx, "after the job", true, EXPLORE_HINT);
    }
    // A sweep of the Tune view starts by itself and blocks nothing.
    let held = harness_support::hold_long_job(&ui, LongJob::TuneSweep);
    pump(0);
    expect_button(ctx, "while a Tune sweep is held", true, EXPLORE_HINT);
    drop(held);
}

/// "Explore Paths" with the Quick size.
fn explore(model: &PathsModel<'_>) {
    model.set_size(0);
    model.invoke_size_picked();
    pump(300);
    model.invoke_explore();
    pump(300);
}

/// A run whose thread `name` is refused: an error says so and the panel is free again.
fn refused_run(ctx: &mut Ctx<'_>, ui: &MainWindow, name: &'static str) {
    let model = ui.global::<PathsModel>();
    let fault = harness_support::refuse_next_thread(name);
    let mark = harness_support::message_mark();
    explore(&model);
    ctx.expect_message(
        mark,
        "error",
        "Design Paths could not start: the worker thread could not be created",
    );
    ctx.wait_for("the refused run ends", Duration::from_secs(60), || {
        !model.get_running()
    });
    let can_explore = || {
        ui.global::<CommandModel>()
            .invoke_can("solve.explore_paths".into())
    };
    ctx.expect(
        !model.get_running() && !model.get_has_result() && can_explore(),
        "paths-refused-run",
        format!(
            "after a refused {name} thread: running {}, result {}, can explore {}",
            model.get_running(),
            model.get_has_result(),
            can_explore()
        ),
    );
    ctx.expect(
        fault.reached(),
        "paths-fault-reached",
        format!("the refusal of {name} was not reached"),
    );
}

/// Whether every picture of the result has the tag `wanted`.
fn every_tag(model: &PathsModel<'_>, wanted: &str) -> bool {
    model.get_base_pictures().tag.as_str() == wanted
        && model
            .get_card_pictures()
            .iter()
            .all(|pictures| pictures.tag.as_str() == wanted)
}

fn refused_threads(ctx: &mut Ctx<'_>) {
    if !open_paths_after_sensing(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<PathsModel>();
    {
        let fault = harness_support::refuse_next_thread("paths-sense");
        model.invoke_look_at_design();
        pump(300);
        ctx.expect(
            !model.get_looking()
                && model.get_status().as_str().contains(
                    "The design could not be looked at: the worker thread could not be created",
                ),
            "paths-refused-look",
            format!(
                "after a refused look: looking {}, status {:?}",
                model.get_looking(),
                model.get_status()
            ),
        );
        ctx.expect(
            fault.reached(),
            "paths-fault-reached",
            "the refusal of paths-sense was not reached",
        );
    }
    model.invoke_look_at_design();
    pump(300);
    if !ctx.wait_for("the retried look lands", Duration::from_secs(120), || {
        !model.get_looking() && model.get_has_sensing() && model.get_status().is_empty()
    }) {
        return;
    }
    refused_run(ctx, &ui, "paths-ticker");
    refused_run(ctx, &ui, "paths-run");

    // The retry runs; its pictures' worker is refused, so every tile says so at once.
    {
        let fault = harness_support::refuse_next_thread("paths-pictures");
        explore(&model);
        if !ctx.wait_for("the retried run ends", Duration::from_secs(600), || {
            !model.get_running() && model.get_has_result()
        }) {
            return;
        }
        if !ctx.expect(
            model.get_cards().row_count() > 0,
            "paths-found",
            "the retried Quick run on the template found no path",
        ) {
            return;
        }
        ctx.expect(
            every_tag(&model, PICTURE_FAILED_TAG),
            "paths-refused-pictures",
            "a tile is still tracing although the pictures' worker never started",
        );
        ctx.expect(
            fault.reached(),
            "paths-fault-reached",
            "the refusal of paths-pictures was not reached",
        );
    }
    if !refresh_pictures(ctx, &model) {
        return;
    }

    // The detail page's worker is refused at the widest range: no group may stay measuring.
    let preferences = ui.global::<PreferencesModel>();
    let wide = harness_support::tilt_range_index(90);
    preferences.set_tilt_range_index(wide);
    preferences.invoke_tilt_range_changed(wide);
    pump(300);
    {
        let fault = harness_support::refuse_next_thread("paths-detail");
        model.invoke_select(0);
        model.invoke_open_detail(0);
        pump(300);
        check_refused_detail(ctx, &model);
        ctx.expect(
            fault.reached(),
            "paths-fault-reached",
            "the refusal of paths-detail was not reached",
        );
    }
    model.invoke_close_detail();
    pump(200);
    model.invoke_open_detail(0);
    pump(300);
    ctx.wait_for(
        "the reopened detail page measures the wide profiles",
        Duration::from_secs(600),
        || detail_measured(&model),
    );
    ctx.check_health("Paths after refused threads");
}

/// "Refresh Pictures" after the refused worker traces them; `false` when it is not offered.
fn refresh_pictures(ctx: &mut Ctx<'_>, model: &PathsModel<'_>) -> bool {
    if !ctx.wait_for(
        "\"Refresh Pictures\" is offered after the refused worker",
        Duration::from_secs(10),
        || model.get_can_refresh_pictures(),
    ) {
        return false;
    }
    model.invoke_refresh_pictures();
    pump(300);
    ctx.wait_for(
        "the refreshed pictures are traced",
        Duration::from_secs(600),
        || pictures_settled(model) && every_tag(model, ""),
    );
    true
}

/// The open detail page whose worker was refused reads as lost, not as measuring.
fn check_refused_detail(ctx: &mut Ctx<'_>, model: &PathsModel<'_>) {
    let lost = || {
        model
            .get_detail_groups()
            .iter()
            .any(|group| group.note.as_str() == WIDE_LOST_NOTE)
    };
    let measuring = || {
        model
            .get_detail_groups()
            .iter()
            .any(|group| group.measuring)
    };
    ctx.expect(
        lost() && !measuring(),
        "paths-refused-detail",
        "the detail page still reads as measuring after its worker was refused",
    );
    ctx.expect(
        model
            .get_detail_note()
            .starts_with("This page could not be measured"),
        "paths-refused-detail-note",
        format!("the page's line reads {:?}", model.get_detail_note()),
    );
}
