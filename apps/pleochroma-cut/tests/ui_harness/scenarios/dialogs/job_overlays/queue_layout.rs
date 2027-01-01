//! Render Jobs controls at the application's minimum window size.

use crate::support::{Ctx, HarnessApp, app::{DEFAULT_SIZE, MINIMUM_SIZE, wait_until}};
use pleochroma_cut::{RenderJobsModel, harness_routes::control::Control, harness_support};
use slint::{ComponentHandle, LogicalPosition, Model, platform::WindowEvent};
use std::time::Duration;
use uiprobe::{AccessibleRole, view::{Rect, WindowView}};

/// The smallest window with a running job: no button of a row or of the head is cut off, and the
/// queue status stands on a line of its own.
pub(super) fn jobs_at_the_smallest_window(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let rows = jobs.get_rows();
    let paused = rows.row_data(0).filter(|row| row.state_word == "paused");
    let waiting = rows.row_data(1).filter(|row| row.state_word == "queued");
    let (Some(paused), Some(waiting)) = (paused, waiting) else {
        ctx.expect(false, "job-layout-fixture", "the paused and waiting stills are missing");
        return;
    };
    if !ctx.expect(rows.row_count() == 2, "job-layout-fixture", "expected exactly two still jobs") {
        return;
    }
    let job = |id| jobs.get_rows().iter().find(|row| row.id == id);
    let running = || {
        jobs.get_queue_running()
            && jobs.get_job_running()
            && job(waiting.id).is_some_and(|row| {
                row.state_word == "running" && row.progress > 0.0 && row.progress < 1.0
            })
            && job(paused.id).is_some_and(|row| row.state_word == "paused")
    };
    ctx.app.set_size(MINIMUM_SIZE.0, MINIMUM_SIZE.1);
    crate::scenarios::render_queue::use_cpu_for_queue_fixture(&ui);
    let hold = harness_support::hold_render_jobs();
    if press_queue_button(ctx, "Start Queue", "the waiting job is rendering", running) {
        check_narrow_queue_layout(ctx, MINIMUM_SIZE);
        check_job_card(ctx, paused.id, "Paused", &["Resume", "Edit...", "More actions"], 480.0);
        check_job_card(ctx, waiting.id, "Running", &["Pause", "Cancel", "More actions"], -480.0);
        ctx.expect(running(), "job-layout-fixture", "the same job must stay running while scrolling");
        if press_queue_button(ctx, "Stop After This Job", "the queue will stop after this job", || {
            running() && jobs.get_stop_after_current()
        }) {
            press_queue_button(ctx, "Keep Queue Going", "the stop-after choice is cleared", || {
                running() && !jobs.get_stop_after_current()
            });
        }
        press_queue_button(ctx, "Pause Queue", "the queue stops starting jobs", || {
            !jobs.get_queue_running()
        });
    }
    if jobs.get_queue_running() || jobs.get_job_running() {
        jobs.invoke_pause_queue();
    }
    drop(hold);
    ctx.wait_for("both stills are paused and no render is running", Duration::from_secs(30), || {
        !jobs.get_queue_running()
            && !jobs.get_job_running()
            && [paused.id, waiting.id].into_iter().all(|id| {
                job(id).is_some_and(|row| row.state_word == "paused")
            })
    });
    ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
}

fn press_queue_button(
    ctx: &mut Ctx<'_>,
    label: &str,
    outcome: &str,
    reached: impl FnMut() -> bool,
) -> bool {
    let control = Control::named(label).inside_component("RenderJobsPanel");
    let credit = match crate::support::driving::pointer_press(ctx.app, control) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "job-queue-button", why),
    };
    let done = ctx.wait_for(outcome, Duration::from_secs(30), reached);
    credit.judge(done);
    done
}

fn check_narrow_queue_layout(ctx: &mut Ctx<'_>, (width, height): (u32, u32)) {
    const STATUS: &str = "1 running \u{b7} 1 paused";
    const BUTTONS: [&str; 5] = [
        "Pause Queue",
        "Stop After This Job",
        "Compute",
        "Clear Finished",
        "Export Script...",
    ];
    let jobs = ctx.app.ui().global::<RenderJobsModel>();
    let status = jobs.get_queue_status();
    let view = ctx.app.main_view();
    let actual = ctx.app.ui().window().size();
    ctx.expect(
        (actual.width, actual.height) == (width, height) && status == STATUS,
        "job-narrow-fixture",
        format!("the window measures {actual:?} and its queue says {status:?}"),
    );
    let mut stop_bottom = None;
    for label in BUTTONS {
        let control = Control::named(label)
            .role(AccessibleRole::Button)
            .inside_component("RenderJobsPanel");
        match fitted(&view, &control) {
            Ok(rect) if label == "Stop After This Job" => stop_bottom = Some(rect.bottom()),
            Ok(_) => {}
            Err(why) => {
                ctx.expect(false, "job-buttons-fit", why);
            }
        }
    }
    let status_control = Control::named(STATUS)
        .role(AccessibleRole::Text)
        .inside_component("RenderJobsPanel");
    let status_rect = fitted(&view, &status_control);
    ctx.expect(
        stop_bottom.zip(status_rect.as_ref().ok()).is_some_and(|(bottom, rect)| rect.y >= bottom),
        "job-status-own-line",
        format!("visible status {status_rect:?}, queue buttons end at {stop_bottom:?}"),
    );
}

/// Check the entire button or label against the window and every enclosing clip.
fn fitted(view: &WindowView, control: &Control<'_>) -> Result<Rect, String> {
    let found = control.find_all(view);
    let [element] = found.as_slice() else {
        return Err(format!("expected one {:?}, found {}", control.label(), found.len()));
    };
    let spot = view.spot(element);
    let full = spot.rect();
    let visible = spot.visible_rect();
    if full.is_empty() || !visible.is_some_and(|rect| rect.contains(&full, 0.5)) {
        return Err(format!("{:?}: full {full:?}, visible {visible:?}", control.label()));
    }
    Ok(full)
}

/// Each card must be usable in its own part of the virtualized list.
fn check_job_card(ctx: &mut Ctx<'_>, id: i32, state: &str, actions: &[&str], delta: f32) {
    let probe = || job_card(&ctx.app.main_view(), id, state, actions);
    let mut reading = probe();
    if reading.is_err() {
        if let Err(why) = wheel_over_queue(ctx.app, delta) {
            ctx.expect(false, "job-buttons-fit", format!("job {id} ({state}): {why}"));
            return;
        }
        let reached = wait_until(Duration::from_secs(5), || {
            reading = probe();
            reading.is_ok()
        });
        if reached {
            return;
        }
    }
    if let Err(why) = reading {
        ctx.expect(false, "job-buttons-fit", format!("job {id} ({state}): {why}"));
    }
}

fn job_card(view: &WindowView, id: i32, state: &str, actions: &[&str]) -> Result<(), String> {
    let card = format!("Card of Job {id}");
    let status = format!("State: {state}");
    for label in [format!("Job {id}"), status] {
        let control = Control::named(&label).role(AccessibleRole::Text).inside_labelled(&card);
        fitted(view, &control)?;
    }
    for action in actions {
        let control = Control::named(action).role(AccessibleRole::Button).inside_labelled(&card);
        fitted(view, &control)?;
    }
    Ok(())
}

fn wheel_over_queue(app: &HarnessApp, delta_y: f32) -> Result<(), String> {
    let view = app.main_view();
    let panels = Control::component("RenderJobsPanel").find_all(&view);
    let [panel] = panels.as_slice() else {
        return Err(format!("expected one Render Jobs panel, found {}", panels.len()));
    };
    let lists = panel.query_descendants().match_inherits("ListView").find_all();
    let [list] = lists.as_slice() else {
        return Err(format!("expected one job list, found {}", lists.len()));
    };
    let visible = view.spot(list).visible_rect().ok_or("the job list has no visible area")?;
    let (x, y) = visible.center();
    let position = LogicalPosition::new(x, y);
    let window = app.ui().window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y });
    Ok(())
}
