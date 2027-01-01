//! Scenarios: the tilt video export follows its visible inputs.
//!
//! - `tilt_video_long_run_confirmation_belongs_to_one_action`: the confirmation of a long
//!   video is given to one action and one request. Pressing Add to Queue on a 3601-frame sweep
//!   arms Add to Queue only: Start Video Export still asks for its own confirmation, no job is
//!   queued, and changing the sweep takes the arming away: the next press asks again.
//!   The second press queues exactly one job and spends the arming.

use crate::scenarios::{
    Scenario, dialogs,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
    driving, reach,
};
use pleochroma_cut::{
    MainWindow, RenderJobsModel, TiltModel, TiltVideoExportModel,
    harness_effects::judges::long_video::{ADD_PRESSES, AddPress},
    harness_routes::control::Control,
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "tilt_video_long_run_confirmation_belongs_to_one_action",
        seed: existing_install,
        run: long_run_confirmation_belongs_to_one_action,
    }]
}

/// The label of the Start button when it asks for a confirmation ("Review N Frames"), if shown.
fn review_label(app: &HarnessApp) -> Option<String> {
    app.main_view()
        .labels()
        .into_iter()
        .find(|label| label.starts_with("Review ") && label.ends_with(" Frames"))
}

/// Whether the Start button reads "Start Video Export" (no confirmation is asked).
fn start_label_shown(app: &HarnessApp) -> bool {
    app.main_view()
        .labels()
        .into_iter()
        .any(|label| label == "Start Video Export")
}

/// One press of Add to Queue on a long sweep does not authorize Start, does not queue a job,
/// and a changed sweep cancels it. Fails when the two actions share one confirmation: the Add
/// press then turns the Start button into "Start Video Export".
fn long_run_confirmation_belongs_to_one_action(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    if !open_video_section(ctx, &ui) {
        return;
    }
    let before = review_label(ctx.app);
    if !ctx.expect(
        before.is_some(),
        "long-run-asks",
        "a 3601-frame video does not ask for a confirmation on Start",
    ) {
        return;
    }
    queue_twice_and_change(ctx, &ui, before.as_deref());
    quality_changes_ask_again(ctx, &ui);
    ui.global::<TiltModel>().set_dialog_open(false);
    pump(200);
}

/// Confirms a long start and then changes one setting at a time that only the run's key knows:
/// the Start button asks again after each. Fails when the key leaves a setting out.
fn quality_changes_ask_again(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let video = ui.global::<TiltVideoExportModel>();
    let changes: [(&str, &dyn Fn()); 3] = [
        ("samples", &|| video.set_sample_exponent_raw(12.0)),
        ("color space", &|| video.set_selected_color_space_index(2)),
        ("stone shadow", &|| video.set_stone_shadow(true)),
    ];
    for (name, change) in changes {
        dialogs::scroll_dialog_until_visible(ctx.app, "PerformanceGraphDialog", "Add to Queue");
        pump(200);
        let label = review_label(ctx.app);
        let start_press = label.as_deref().map_or_else(
            || Err("the Start button asks for no confirmation".to_owned()),
            |label| {
                // The Start button sits below Add to Queue and may be out of view.
                dialogs::scroll_dialog_until_visible(ctx.app, "PerformanceGraphDialog", label);
                let start = Control::named(label).inside_component("PerformanceGraphDialog");
                driving::press(ctx.app, start)
            },
        );
        pump(300);
        let confirmed = start_label_shown(ctx.app);
        let refused = match start_press {
            Ok(credit) => {
                credit.judge(confirmed);
                String::new()
            }
            Err(why) => why,
        };
        if !ctx.expect(
            refused.is_empty() && confirmed,
            "quality-change-confirmed-first",
            format!("before the {name} changed, the long run could not be confirmed {refused}"),
        ) {
            return;
        }
        change();
        pump(300);
        let again = review_label(ctx.app);
        ctx.expect(
            again.is_some(),
            "quality-change-asks-again",
            format!("after the {name} changed the Start button no longer asks"),
        );
    }
}

/// A template design with a 3601-frame sweep and measured curves, with the video section of the
/// tilt dialog unfolded and scrolled to its buttons; `false` is a finding.
fn open_video_section(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return false;
    }
    let video = ui.global::<TiltVideoExportModel>();
    video.set_start_angle_deg(-90);
    video.set_end_angle_deg(90);
    video.set_step_text("0.05".into());
    ui.global::<TiltModel>().invoke_toggle_dialog();
    pump(400);
    // Add to Queue builds the job from the measured tilt sweep of the open design: wait for it.
    let tilt = ui.global::<TiltModel>();
    let measured = wait_until(Duration::from_secs(120), || {
        tilt.get_graph_brilliance_extra_axes().row_count() > 0
            && !tilt.get_extra_axes_loading()
            && !tilt.get_curves_stale()
    });
    if !ctx.expect(
        measured,
        "tilt-sweep-measured",
        "the tilt sweep for the design never finished",
    ) {
        return false;
    }
    // The video section sits below the chart inside the dialog's scrollable body.
    dialogs::scroll_dialog_until_visible(ctx.app, "PerformanceGraphDialog", "Export Tilt Video");
    let header = Control::named("Export Tilt Video").inside_component("PerformanceGraphDialog");
    let credit = match driving::press(ctx.app, header) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(
                false,
                "video-section",
                format!("the Export Tilt Video header is not there: {why}"),
            );
            return false;
        }
    };
    pump(300);
    // The header says in its description whether the section is open.
    let open = ctx
        .app
        .main_view()
        .by_label("Export Tilt Video")
        .iter()
        .any(|header| {
            header
                .accessible_description()
                .is_some_and(|words| words.starts_with("Open."))
        });
    credit.judge(open);
    if !ctx.expect(open, "video-section", "the video export section did not open") {
        return false;
    }
    // Its action buttons are at the foot of the expanded section: scroll down to them.
    dialogs::scroll_dialog_until_visible(ctx.app, "PerformanceGraphDialog", "Add to Queue");
    pump(200);
    true
}

/// Presses Add to Queue as `press` says and judges how many jobs the queue holds afterwards;
/// `before` is the number of jobs ahead of the first press.
fn press_add(ctx: &mut Ctx<'_>, press: &AddPress, before: usize) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let earlier = ADD_PRESSES
        .iter()
        .take_while(|other| other.check != press.check)
        .last()
        .map_or(0, |other| other.queued);
    let queues = press.queued > earlier;
    // The queue needs an export folder; with none set, Add to Queue asks for one, answered here
    // with a scratch folder.
    if queues && let Ok(dir) = std::env::current_dir().map(|d| d.join("harness_queue_exports")) {
        let _ = std::fs::create_dir_all(&dir);
        harness_support::queue_picker_path(dir.clone());
        harness_support::queue_picker_path(dir);
    }
    // The confirmation note above the buttons can push them out of view.
    dialogs::scroll_dialog_until_visible(ctx.app, "PerformanceGraphDialog", "Add to Queue");
    let button = Control::named("Add to Queue").inside_component("PerformanceGraphDialog");
    let credit = match driving::press(ctx.app, button) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "add-pressed", why);
            return;
        }
    };
    if queues {
        // A missed wait is named by the number of jobs below.
        let _ = reach("the job is queued", Duration::from_secs(10), || {
            jobs.get_rows().row_count() == before + press.queued
        });
        harness_support::clear_picker_answers();
    } else {
        pump(600);
    }
    let problem = press.problem(before, jobs.get_rows().row_count());
    let held = ctx.expect(problem.is_none(), press.check, problem.unwrap_or_default());
    credit.judge(held);
}

/// Presses Add to Queue around a change of the sweep: two presses queue one job, the arming is
/// spent, and after the change the next press asks again. `before` is the Start button's label.
fn queue_twice_and_change(ctx: &mut Ctx<'_>, ui: &MainWindow, before: Option<&str>) {
    let video = ui.global::<TiltVideoExportModel>();
    let jobs_before = ui.global::<RenderJobsModel>().get_rows().row_count();
    let [first, second, third, changed, again] = &ADD_PRESSES;
    press_add(ctx, first, jobs_before);
    ctx.expect(
        review_label(ctx.app).as_deref() == before && !start_label_shown(ctx.app),
        "add-does-not-authorize-start",
        "a press of Add to Queue changed the Start button: its confirmation was taken for Start's",
    );
    press_add(ctx, second, jobs_before);
    press_add(ctx, third, jobs_before);
    // A changed sweep asks again.
    video.set_end_angle_deg(80);
    pump(300);
    let label = review_label(ctx.app);
    ctx.expect(
        label.is_some() && label.as_deref() != before,
        "edit-asks-again",
        "after the sweep changed the Start button no longer asks for its own confirmation",
    );
    press_add(ctx, changed, jobs_before);
    press_add(ctx, again, jobs_before);
}
