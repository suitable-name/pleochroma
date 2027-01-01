//! Scenarios: the overlays and states of the render job screens and the cutter-feedback screens.
//!
//! Run from the editor and library overlay scenarios (`overlays.rs`), so each one starts from a
//! design in the editor or the sample library:
//!
//! - the RI chart, the Edit Render Job dialog and Copy to Materials open by their normal route
//!   over queued jobs, sweep clean at both sizes and close with Esc and with Cancel or Close;
//! - the Render Jobs window with its rows, the row menu, the Compute menu, pick mode and a
//!   paused row, the Load Job View banner, the "Render this job again?" question, the "Computing
//!   the RI range" wait, the Stone tab's two RI chips and Preferences' "Figures" section;
//! - the Compute RI Ranges dialog opens and closes. Its Compute button traces every design of
//!   the library, so no pass presses it: the dialog closes with Not Now or Cancel only.
//!
//! The Tilt Average Range is set to ±30° for one sweep and always back to ±90° (index 5).

mod queue_layout;

use queue_layout::jobs_at_the_smallest_window;

use super::overlays::{
    Overlay, click_backdrop, run_overlay, run_overlays, scroll_dialog_until_visible,
};
use crate::{
    scenarios::render_queue::HELD_STILL_SAMPLES,
    support::{
        Ctx,
        app::{pump, wait_until},
    },
};
use pleochroma_cut::{
    EditorModel, JobCopyModel, JobEditModel, MainWindow, ParametersModel, PreferencesModel, RenderJobsModel,
    RiBatchModel, RiChartModel, RiFieldModel, RiRangeModel, TiltWindows,
    harness_effects::judges::dialogs::paused_row_problem, harness_routes::control::Control,
    harness_support,
};
use pleochroma_editor::long_jobs::LongJob;
use pleochroma_render_jobs::edit::EditRefusal;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The id of the first queued job.
fn first_job(ui: &MainWindow) -> Option<i32> {
    ui.global::<RenderJobsModel>()
        .get_rows()
        .row_data(0)
        .map(|row| row.id)
}

/// The RI chart: over a design in the editor.
pub(super) fn ri_chart_overlays() -> Vec<Overlay> {
    vec![Overlay {
        name: "RI chart",
        component: "RiChartDialog",
        open: |ui| {
            ui.global::<RiChartModel>().invoke_open_chart();
            Ok(())
        },
        is_open: |ui| ui.global::<RiChartModel>().get_open(),
        force_close: |ui| ui.global::<RiChartModel>().set_open(false),
        close_buttons: &["Close"],
    }]
}

/// At the smallest window the labels of the range's ends stay inside the plot and apart, with
/// the fonts of the app.
fn ri_chart_end_labels(ctx: &mut Ctx<'_>) {
    const LOW: &str = "Works from 1.90";
    const HIGH: &str = "to 2.10 (uncalibrated)";
    let ui = ctx.app.ui().clone_strong();
    let chart = ui.global::<RiChartModel>();
    chart.invoke_open_chart();
    ctx.app.set_size(720, 480);
    pump(500);
    let ready = wait_until(Duration::from_secs(120), || chart.get_ready());
    pump(300);
    ctx.expect(ready, "ri-chart-end-labels-ready", "the chart was not ready");
    chart.set_low_text(LOW.into());
    chart.set_high_text(HIGH.into());
    // The last case has room, so both labels stand on the first line there.
    for (low, high) in [(92.0, -1.0), (38.0, 54.0), (15.0, 85.0)] {
        chart.set_band_low_x(low);
        chart.set_high_x(high);
        pump(300);
        let elements = ctx.app.main_view().elements();
        let rect_of = |role: AccessibleRole, name: &str| {
            elements
                .iter()
                .find(|element| {
                    element.accessible_role() == Some(role)
                        && element.accessible_label().as_deref() == Some(name)
                })
                .map(|element| {
                    let at = element.absolute_position();
                    let size = element.size();
                    (at.x, at.y, at.x + size.width, at.y + size.height)
                })
        };
        let plot = rect_of(AccessibleRole::Image, "RI chart");
        let low_label = rect_of(AccessibleRole::Text, LOW);
        let high_label = rect_of(AccessibleRole::Text, HIGH);
        let inside = |label: Option<(f32, f32, f32, f32)>| {
            label.zip(plot).is_some_and(|(label, plot)| {
                label.0 >= plot.0 - 0.5 && label.2 <= plot.2 + 0.5
            })
        };
        let apart = low_label.zip(high_label).is_none_or(|(a, b)| {
            a.2 <= b.0 + 0.5 || b.2 <= a.0 + 0.5 || a.3 <= b.1 + 0.5 || b.3 <= a.1 + 0.5
        });
        let first_line = low < 30.0;
        let level = !first_line
            || low_label
                .zip(high_label)
                .is_some_and(|(a, b)| (a.1 - b.1).abs() < 0.5);
        ctx.expect(
            inside(low_label) && (high < 0.0 || inside(high_label)) && apart && level,
            "ri-chart-end-labels",
            format!("ends {low}, {high}: plot {plot:?}, low {low_label:?}, high {high_label:?}"),
        );
    }
    chart.set_open(false);
    ctx.app.set_size(1366, 768);
    pump(300);
}

/// The chart of a design that names no material marks its own line as a guess and outlines no
/// tick. The material choice is undone afterwards.
fn ri_chart_of_a_guessed_material(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    // Index 0 of the Material list is "(none)".
    editor.invoke_material_picked(0);
    pump(300);
    let solved = wait_until(Duration::from_secs(30), || !editor.get_solve_running());
    let chart = ui.global::<RiChartModel>();
    chart.invoke_open_chart();
    let ready = wait_until(Duration::from_secs(120), || chart.get_ready());
    let text = chart.get_current_text();
    let outlined = chart.get_ticks().iter().any(|tick| tick.state == 2);
    ctx.expect(
        solved && ready && text.starts_with("Current: ") && text.ends_with('?') && !outlined,
        "ri-chart-guessed-material",
        format!("solved {solved}, ready {ready}, own line {text:?}, outlined tick {outlined}"),
    );
    chart.set_open(false);
    editor.invoke_undo();
    pump(300);
    ctx.expect(
        wait_until(Duration::from_secs(30), || !editor.get_solve_running()),
        "ri-chart-material-restored",
        "the solve after undoing the material choice did not end",
    );
}

/// The wired chart over a change of the window size: the ticks stay the same list, and at the
/// smallest window no two drawn names of one row overlap or leave the plot's width.
fn ri_chart_at_the_smallest_window(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let chart = ui.global::<RiChartModel>();
    chart.invoke_open_chart();
    let ready = wait_until(Duration::from_secs(120), || chart.get_ready());
    pump(300);
    let ticks = chart.get_ticks();
    let width = chart.get_plot_width();
    ctx.app.set_size(720, 480);
    pump(500);
    let resized = wait_until(Duration::from_secs(5), || chart.get_plot_width() != width);
    ctx.expect(
        ready && resized && chart.get_ticks() == ticks,
        "ri-chart-resize-keeps-ticks",
        format!("ready {ready}, resized {resized}, or the resize replaced the ticks"),
    );

    let names: Vec<SharedString> = chart
        .get_ticks()
        .iter()
        .filter(|tick| tick.row >= 0)
        .map(|tick| tick.label)
        .collect();
    let elements = ctx.app.main_view().elements();
    let plot = elements.iter().find(|element| {
        element.accessible_role() == Some(AccessibleRole::Image)
            && element.accessible_label().as_deref() == Some("RI chart")
    });
    let drawn: Vec<(f32, f32, f32)> = plot.map_or_else(Vec::new, |plot| {
        let bottom = plot.absolute_position().y + plot.size().height;
        elements
            .iter()
            .filter(|element| {
                element.accessible_role() == Some(AccessibleRole::Text)
                    && element
                        .accessible_label()
                        .is_some_and(|label| names.contains(&label))
                    && element.absolute_position().y >= bottom - 0.5
            })
            .map(|element| {
                let at = element.absolute_position();
                (at.x, at.y, element.size().width)
            })
            .collect()
    });
    let right = plot.map_or(0.0, |plot| plot.absolute_position().x + plot.size().width);
    let mut wrong = Vec::new();
    for (index, &(x, y, own)) in drawn.iter().enumerate() {
        if x + own > right + 0.5 {
            wrong.push(format!("a name ends at {} past {right}", x + own));
        }
        for &(other_x, other_y, other) in &drawn[index + 1..] {
            if (y - other_y).abs() < 1.0 && x < other_x + other - 0.5 && other_x < x + own - 0.5 {
                wrong.push(format!("two names overlap at {x} and {other_x}"));
            }
        }
    }
    ctx.expect(
        !drawn.is_empty() && wrong.is_empty(),
        "ri-chart-names-fit",
        format!("{} names drawn: {wrong:?}", drawn.len()),
    );
    chart.set_open(false);
    ctx.app.set_size(1366, 768);
    pump(300);
}

/// The chart of a design without tiers says that there is nothing to trace. The removals are
/// undone afterwards.
fn ri_chart_of_a_design_without_tiers(ctx: &mut Ctx<'_>) {
    const UNSOLVED: &str =
        "This design has no solved facets to trace. Open the chart again once it is solved.";
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let mut removed = 0;
    loop {
        let count = editor.get_tiers().row_count();
        if count == 0 {
            break;
        }
        editor.invoke_remove_tier(i32::try_from(count - 1).unwrap_or(0));
        pump(200);
        // A tier that another one meets by name is removed only after the question.
        if editor.get_write_confirm_open() {
            editor.invoke_write_confirm_accept();
            pump(200);
        }
        if editor.get_tiers().row_count() >= count {
            break;
        }
        removed += 1;
    }
    let settled = wait_until(Duration::from_secs(30), || !editor.get_solve_running());
    let chart = ui.global::<RiChartModel>();
    chart.invoke_open_chart();
    let told = wait_until(Duration::from_secs(10), || chart.get_message() == UNSOLVED);
    ctx.expect(
        settled && told,
        "ri-chart-without-tiers",
        format!(
            "{} tiers left, the chart says {:?}",
            editor.get_tiers().row_count(),
            chart.get_message().as_str()
        ),
    );
    chart.set_open(false);
    for _ in 0..removed {
        editor.invoke_undo();
        pump(200);
    }
    ctx.expect(
        wait_until(Duration::from_secs(30), || !editor.get_solve_running()),
        "ri-chart-tiers-restored",
        "the solve after undoing the removals did not end",
    );
}

/// The dialogs over a queued job: Edit Render Job and Copy to Materials.
pub(super) fn job_dialog_overlays() -> Vec<Overlay> {
    vec![
        Overlay {
            name: "Edit Render Job",
            component: "JobEditDialog",
            open: |ui| {
                let id = first_job(ui).ok_or("no job is queued")?;
                ui.global::<RenderJobsModel>().invoke_edit_job(id);
                crate::support::reach("the dialog of the job", Duration::from_secs(10), || {
                    ui.global::<JobEditModel>().get_open()
                })
            },
            is_open: |ui| ui.global::<JobEditModel>().get_open(),
            force_close: |ui| ui.global::<JobEditModel>().set_open(false),
            close_buttons: &["Cancel"],
        },
        Overlay {
            name: "Copy to Materials",
            component: "CopyMaterialsDialog",
            open: |ui| {
                let id = first_job(ui).ok_or("no job is queued")?;
                ui.global::<RenderJobsModel>().invoke_open_copy_dialog(id);
                crate::support::reach("the dialog of the job", Duration::from_secs(10), || {
                    ui.global::<JobCopyModel>().get_open()
                })
            },
            is_open: |ui| ui.global::<JobCopyModel>().get_open(),
            force_close: |ui| ui.global::<JobCopyModel>().set_open(false),
            // Not "Copy": it would queue the copies.
            close_buttons: &["Cancel"],
        },
    ]
}

/// The Compute RI Ranges dialog at its confirm step. Never "Compute" (it traces every design).
pub(super) fn ri_batch_overlays() -> Vec<Overlay> {
    vec![Overlay {
        name: "Compute RI Ranges",
        component: "RiRangeBatchDialog",
        open: |ui| {
            ui.global::<RiBatchModel>().invoke_open_batch();
            Ok(())
        },
        is_open: |ui| ui.global::<RiBatchModel>().get_visible(),
        force_close: |ui| ui.global::<RiBatchModel>().set_visible(false),
        close_buttons: &["Not Now", "Cancel"],
    }]
}

/// Queues two still jobs (nothing starts them) and leaves the Render Jobs window closed. `true`
/// when both rows exist; otherwise a finding.
pub(super) fn queue_jobs(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    if let Ok(dir) = std::env::current_dir().map(|d| d.join("harness_queue_exports")) {
        let _ = std::fs::create_dir_all(&dir);
        harness_support::queue_picker_path(dir.clone());
        harness_support::queue_picker_path(dir);
    }
    jobs.invoke_add_still_jobs(16, 16, HELD_STILL_SAMPLES, 0, 0, 4);
    if !ctx.wait_for(
        "the first still job is queued",
        Duration::from_secs(30),
        || jobs.get_rows().row_count() >= 1,
    ) {
        harness_support::clear_picker_answers();
        return false;
    }
    jobs.invoke_add_still_jobs(16, 16, HELD_STILL_SAMPLES, 0, 0, 4);
    if !ctx.wait_for(
        "the second still job is queued",
        Duration::from_secs(30),
        || jobs.get_rows().row_count() >= 2,
    ) {
        harness_support::clear_picker_answers();
        return false;
    }
    harness_support::clear_picker_answers();
    jobs.set_panel_open(false);
    pump(250);
    ctx.expect(
        jobs.get_rows().row_count() >= 2,
        "jobs-queued",
        "two still jobs were not queued (setup of the job overlays failed)",
    )
}

/// With a design in the editor: the RI chart, then (over two queued jobs) the Edit Render Job
/// dialog, Copy to Materials, and the states of the Render Jobs window, the banner and the RI
/// field and chips.
pub(super) fn run_ri_chart_and_job_dialogs(ctx: &mut Ctx<'_>) {
    run_overlays(ctx, &ri_chart_overlays());
    ri_chart_of_a_guessed_material(ctx);
    ri_chart_at_the_smallest_window(ctx);
    ri_chart_end_labels(ctx);
    ri_chart_of_a_design_without_tiers(ctx);
    if !queue_jobs(ctx) {
        return;
    }
    ctx.check_health("queued jobs for the job overlays");
    run_overlays(ctx, &job_dialog_overlays());
    jobs_window_states(ctx);
    job_view_banner(ctx);
    question_states(ctx);
    ri_chip_states(ctx);
    preferences_figures(ctx);
}

/// With the sample library behind: the Compute RI Ranges dialog.
pub(super) fn run_ri_batch(ctx: &mut Ctx<'_>) {
    for overlay in ri_batch_overlays() {
        run_overlay(ctx, &overlay);
    }
    ri_batch_keeps_the_keyboard(ctx);
}

/// The pressed Compute button goes with the confirm step; the dialog keeps the keyboard, so
/// Enter still closes the summary.
fn ri_batch_keeps_the_keyboard(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let ri = ui.global::<RiBatchModel>();
    ri.invoke_open_batch();
    let counted = wait_until(Duration::from_secs(30), || ri.get_design_count() > 0);
    ctx.expect(counted, "ri-batch-counted", "the library was not counted");
    pump(300);
    // "Not Now", then "Compute".
    ctx.press("Tab");
    ctx.press("Tab");
    let held = harness_support::hold_long_job(&ui, LongJob::RiRangeBatch);
    ri.set_confirming(false);
    pump(150);
    drop(held);
    ri.set_done(true);
    pump(150);
    let path = harness_support::focus_path(ui.window());
    ctx.expect(
        path.iter().any(|name| name == "RiRangeBatchDialog"),
        "ri-batch-keyboard",
        format!("the dialog lost the keyboard: {path:?}"),
    );
    ctx.press("Return");
    pump(150);
    ctx.expect(
        !ri.get_visible(),
        "ri-batch-enter",
        "Enter did not close the summary",
    );
    ri.set_visible(false);
    ri.set_done(false);
}

/// Opens the menu of `button`, expects `item` in the group `menu`, sweeps, closes it with a
/// click beside it and expects `item` gone.
fn menu_state(ctx: &mut Ctx<'_>, button: &str, menu: &str, item: &str, label: &str) {
    let credit = match crate::support::driving::pointer_press(ctx.app, Control::named(button)) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "job-menu-opens", format!("{label}: {why}"));
            return;
        }
    };
    let shown = |ctx: &Ctx<'_>| {
        !Control::named(item)
            .inside_labelled(menu)
            .find_all(&ctx.app.main_view())
            .is_empty()
    };
    let opened = crate::support::reach("the menu shows its entry", Duration::from_secs(5), || {
        shown(ctx)
    });
    credit.judge(opened.is_ok());
    if let Err(why) = opened {
        ctx.expect(false, "job-menu-opens", format!("{label}: {why}"));
        return;
    }
    ctx.sweep_main_at_sizes(label);
    click_backdrop(ctx.app);
    let closed = crate::support::reach("the menu closes", Duration::from_secs(5), || !shown(ctx));
    if let Err(why) = closed {
        ctx.expect(false, "job-menu-closes", format!("{label}: {why}"));
    }
}

/// The Render Jobs window with its rows, the row menu, the Compute menu, pick mode and a paused
/// row; each swept at both sizes.
fn jobs_window_states(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    jobs.set_panel_open(true);
    pump(500);
    ctx.sweep_main_at_sizes("Render Jobs with queued rows");

    menu_state(
        ctx,
        "More actions",
        "Job Actions",
        "Copy to Materials",
        "Render Jobs, row menu open",
    );
    menu_state(
        ctx,
        "Compute",
        "Compute for Jobs",
        "Local Only",
        "Render Jobs, Compute menu open",
    );

    // A paused first row: Resume instead of Pause.
    if let Some(id) = first_job(&ui) {
        jobs.invoke_pause_job(id);
    }
    let mut problem = None;
    let paused = crate::support::reach("the first row is paused", Duration::from_secs(10), || {
        let action = jobs.get_rows().row_data(0).map(|row| row.primary_action);
        let buttons = Control::named("Resume")
            .role(AccessibleRole::Button)
            .find_all(&ctx.app.main_view())
            .len();
        problem = paused_row_problem(action, buttons);
        problem.is_none()
    });
    match paused {
        Ok(()) => ctx.sweep_main_at_sizes("Render Jobs, paused row"),
        Err(why) => {
            ctx.expect(false, "job-paused", problem.unwrap_or(why));
        }
    }

    // Pick mode of Load Job View: Esc ends it.
    jobs.set_pick_view_mode(true);
    pump(400);
    ctx.sweep_main_at_sizes("Render Jobs, pick mode");
    ctx.press("Escape");
    pump(300);
    let ended = !jobs.get_pick_view_mode();
    ctx.expect(
        ended,
        "pick-mode-escape",
        "Esc did not end the pick mode of Load Job View",
    );
    jobs.set_pick_view_mode(false);
    pick_mode_buttons(ctx);
    jobs_at_the_smallest_window(ctx);
    jobs.set_panel_open(false);
    pump(250);
    ctx.check_health("Render Jobs window states");
}

/// Presses the button `label` of the Render Jobs window in pick mode and waits for `done`.
fn press_in_pick_mode(
    ctx: &mut Ctx<'_>,
    label: &str,
    check: &'static str,
    done: impl Fn(&RenderJobsModel<'_>) -> bool,
) {
    let ui = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    jobs.set_pick_view_mode(true);
    pump(400);
    let credit = match crate::support::driving::pointer_press(ctx.app, Control::named(label)) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, check, why);
            return;
        }
    };
    let reached = crate::support::reach("the button took effect", Duration::from_secs(5), || {
        done(&jobs)
    });
    credit.judge(reached.is_ok());
    if let Err(why) = reached {
        ctx.expect(false, check, why);
    }
}

/// Cancel ends the pick mode and leaves the window open; Close ends both. The window is open
/// again afterwards.
fn pick_mode_buttons(ctx: &mut Ctx<'_>) {
    press_in_pick_mode(ctx, "Cancel", "pick-mode-cancel", |jobs| {
        !jobs.get_pick_view_mode() && jobs.get_panel_open()
    });
    press_in_pick_mode(
        ctx,
        "Close the render jobs. Jobs that are rendering go on.",
        "pick-mode-close",
        |jobs| !jobs.get_pick_view_mode() && !jobs.get_panel_open(),
    );
    let ui = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    jobs.set_pick_view_mode(false);
    jobs.set_panel_open(true);
    pump(400);
}

/// The Load Job View banner on the Design place: a title, a subtitle, a note and Update switched
/// off with its reason. Only the model is filled; no job view is loaded and nothing is pressed.
fn job_view_banner(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ui.set_active_tab(0);
    ui.invoke_active_tab_changed();
    pump(500);
    let jobs = ui.global::<RenderJobsModel>();
    jobs.set_job_view_title("Showing the view of job 1".into());
    jobs.set_job_view_subtitle("Round Brilliant · Sapphire".into());
    let notes = vec![SharedString::from(
        "The HDR map of this job is missing (studio_softbox.hdr). The view uses your current map.",
    )];
    jobs.set_job_view_notes(ModelRc::new(VecModel::from(notes)));
    jobs.set_job_view_can_update(false);
    jobs.set_job_view_update_reason(EditRefusal::RUNNING_SENTENCE.into());
    jobs.set_job_view_id(1);
    pump(500);
    ctx.sweep_main_at_sizes("Load Job View banner, Update off");
    jobs.set_job_view_can_update(true);
    jobs.set_job_view_update_reason("".into());
    pump(300);
    ctx.sweep_main_at_sizes("Load Job View banner, Update on");
    jobs.set_job_view_id(-1);
    jobs.set_job_view_notes(ModelRc::default());
    pump(300);
    ctx.check_health("Load Job View banner");
}

/// The two confirm questions of this run: "Render this job again?" and the Cancel-only "Computing
/// the RI range" wait. Each is shown by its flag, swept, and hidden again.
fn question_states(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let edit = ui.global::<JobEditModel>();
    edit.set_requeue_question_open(true);
    pump(300);
    ctx.sweep_main_at_sizes("Render this job again question");
    edit.set_requeue_question_open(false);
    pump(200);

    let field = ui.global::<RiFieldModel>();
    field.set_export_waiting(true);
    pump(300);
    ctx.sweep_main_at_sizes("Computing the RI range wait");
    field.set_export_waiting(false);
    pump(200);
    ctx.check_health("confirm questions of the job and RI screens");
}

/// The Stone tab's RI chip as the hint and as the traced range (the model is filled directly).
fn ri_chip_states(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<ParametersModel>().invoke_show_tab(0);
    pump(500);
    let chip = ui.global::<RiRangeModel>();
    chip.set_chip_text("Pavilion needs RI 1.50 or more (P2)".into());
    chip.set_chip_hover(
        "The shallowest pavilion tier, P2 at 40.50°, needs RI 1.50 or more.".into(),
    );
    chip.set_chip_state(1);
    pump(300);
    ctx.sweep_main_at_sizes("Stone tab, RI hint");
    chip.set_chip_text("RI 1.63 and up (estimate)".into());
    chip.set_chip_state(2);
    pump(300);
    ctx.sweep_main_at_sizes("Stone tab, traced RI chip");
    chip.set_chip_state(0);
    pump(200);
    ctx.check_health("Stone tab RI chip");
}

/// Preferences' "Figures" section: the row exists, ±30° changes the words every figure uses, and
/// the range goes back to ±90° before the pass ends.
fn preferences_figures(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let prefs = ui.global::<PreferencesModel>();
    prefs.set_dialog_open(true);
    pump(300);
    scroll_dialog_until_visible(ctx.app, "PreferencesDialog", "Tilt Average Range");
    let shown = ctx.app.main_view().has("Tilt Average Range");
    ctx.expect(
        shown,
        "preferences-figures",
        "the Preferences Figures section has no Tilt Average Range control",
    );
    ctx.sweep_main_at_sizes("Preferences, Figures section");
    let words = ui.global::<TiltWindows>();
    prefs.invoke_tilt_range_changed(harness_support::tilt_range_index(30));
    pump(500);
    ctx.expect(
        words.get_displayed().contains("30"),
        "tilt-range-words",
        format!(
            "after choosing ±30° the caption word reads {:?}",
            words.get_displayed().as_str()
        ),
    );
    ctx.sweep_main_at_sizes("Preferences, Figures section at ±30°");
    let wide = harness_support::tilt_range_index(90);
    prefs.invoke_tilt_range_changed(wide);
    pump(500);
    ctx.expect(
        words.get_displayed().contains("90") && prefs.get_tilt_range_index() == wide,
        "tilt-range-back",
        "the Tilt Average Range did not return to ±90°",
    );
    prefs.set_dialog_open(false);
    pump(200);
    ctx.check_health("Preferences Figures section");
}
