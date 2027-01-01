//! Scenario: the Rough Color wizard on synthetic photos of a stone with two kinds of zone
//! (the fit's own zone colors).
//!
//! The seeded saved plan is opened, the wizard is opened from it and given a rig, an alignment and
//! synthetic photos made from a green and a blue absorber (`harness_support::rough_color`), and
//! the four callbacks of the buttons Prepare Photos, Apply Calibration, Start Fit and Accept are
//! invoked. The fit is judged against the colors the photos were made of, and the stored plan
//! against the accepted fit, with the verdicts the tutorial video uses (uniform case).
//! `synthesize_photos` fails with a sentence when a zone shows in none of the two views.

use super::{Scenario, existing_install, secondary_windows::wait_open};
use crate::support::{Ctx, SecondaryWindow, app::pump, library_designs};
use pleochroma_cut::{RoughPlanModel, Zoning, harness_support, harness_support::rough_color};
use slint::{ComponentHandle, Model};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

mod calibration;
mod prism;

/// How many views get photos (the views the wizard is primed with).
const PHOTO_VIEWS: usize = 2;

/// How long Prepare Photos, Apply Calibration or Accept may take.
const STEP_TIMEOUT: Duration = Duration::from_secs(300);

/// How long the fit may take.
const FIT_TIMEOUT: Duration = Duration::from_mins(30);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "rough_color_two_zone_fit",
            seed: existing_install,
            run: rough_color_two_zone_fit,
        },
        Scenario {
            name: "rough_color_applies_measured_camera_and_backlight",
            seed: existing_install,
            run: calibration::measured_calibration_and_led,
        },
        Scenario {
            name: "rough_color_the_prism_picker_changes_the_fitted_zone",
            seed: existing_install,
            run: prism::the_prism_picker_changes_the_fitted_zone,
        },
        Scenario {
            name: "a_drag_in_the_planner_closes_compare_and_accept_in_the_app",
            seed: existing_install,
            run: a_drag_in_the_planner_closes_compare_and_accept_in_the_app,
        },
        Scenario {
            name: "a_report_folder_picked_late_does_not_stop_a_running_step",
            seed: existing_install,
            run: a_report_folder_picked_late_does_not_stop_a_running_step,
        },
        Scenario {
            name: "stone_orientation_is_stored_while_the_library_is_held",
            seed: existing_install,
            run: stone_orientation_is_stored_while_the_library_is_held,
        },
    ]
}

/// The window does not wait for the library while the orientation is worked out and stored.
fn stone_orientation_is_stored_while_the_library_is_held(ctx: &mut Ctx<'_>) {
    if !relaunch_with_samples(ctx) {
        return;
    }
    let Some(planner) = open_seeded_plan(ctx) else {
        return;
    };
    let zoning = planner.global::<Zoning>();
    pump(500);
    let _ = harness_support::take_window_thread_work();
    let Some(hold) = harness_support::hold_design_library(Duration::from_secs(20)) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return;
    };
    zoning.invoke_pose_option_changed(1);
    let ran = Arc::new(AtomicBool::new(false));
    let marker = Arc::clone(&ran);
    let posted = slint::invoke_from_event_loop(move || marker.store(true, Ordering::SeqCst));
    pump(200);
    ctx.expect(
        posted.is_ok() && ran.load(Ordering::SeqCst) && hold.still_held(),
        "window-goes-on",
        "the event loop did not run while the library was held",
    );
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        work.is_empty(),
        "orientation-off-the-window-thread",
        format!("the window thread did {work:?}"),
    );
    drop(hold);
    ctx.wait_for("orientation-stored", Duration::from_secs(60), || {
        zoning.get_pose_option() == 1
    });
}

/// Restarts the app with the sample designs in the library; returns whether it started.
pub(super) fn relaunch_with_samples(ctx: &mut Ctx<'_>) -> bool {
    ctx.relaunch_with_library_seeded(&library_designs(), true)
}

/// Opens the planner and the seeded saved plan; returns the planner when its rough has a color.
pub(super) fn open_seeded_plan(ctx: &mut Ctx<'_>) -> Option<pleochroma_cut::RoughPlannerWindow> {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<RoughPlanModel>().invoke_open();
    let opened = wait_open(SecondaryWindow::RoughPlanner, true, 10);
    ctx.expect(opened, "planner-opens", "the Rough Planner did not open");
    let planner = harness_support::rough_planner_window().filter(|_| opened)?;
    let model = planner.global::<RoughPlanModel>();
    model.set_results_tab(1);
    let listed = ctx.wait_for("saved-plan-listed", Duration::from_secs(20), || {
        model.get_saved_plans().row_count() > 0
    });
    if !listed {
        return None;
    }
    let row = model.get_saved_plans().row_data(0)?;
    model.invoke_open_saved(row.id);
    let colour = ctx.wait_for("seeded-plan-color", Duration::from_secs(60), || {
        planner.global::<Zoning>().get_colour_available()
            && !model.get_mesh_busy()
            && model.get_locate_possible()
    });
    colour.then_some(planner)
}

/// Waits until the wizard is idle and `done` holds; a wizard error line or a timeout is a finding.
fn wait_wizard(
    ctx: &mut Ctx<'_>,
    what: &str,
    timeout: Duration,
    done: impl Fn(&rough_color::Reading) -> bool,
) -> bool {
    let settled = ctx.wait_for(what, timeout, || {
        rough_color::read().is_some_and(|r| !r.busy && (done(&r) || !r.error.is_empty()))
    });
    let reading = rough_color::read();
    let landed = settled && reading.as_ref().is_some_and(done);
    if settled && !landed {
        let error = reading.map_or_default(|r| r.error);
        ctx.expect(false, "wizard-step", format!("{what} failed: {error}"));
    }
    landed
}

/// Opens the wizard and waits until the plan's stored color is in it. It loads on a worker;
/// photos made before it arrives hold one zone only, and a step started before it arrives
/// is refused.
pub(super) fn open_wizard(
    ctx: &mut Ctx<'_>,
    planner: &pleochroma_cut::RoughPlannerWindow,
) -> Option<pleochroma_cut::RoughColourWindow> {
    pump(200);
    planner.global::<Zoning>().invoke_open_rough_colour();
    let opened = wait_open(SecondaryWindow::RoughColor, true, 10);
    ctx.expect(opened, "color-opens", "the Rough Color wizard did not open");
    let wizard = harness_support::rough_color_window().filter(|_| opened)?;
    wait_wizard(ctx, "Loading the stored color", STEP_TIMEOUT, |r| {
        r.zone_count > 1 && r.fit_shown()
    })
    .then_some(wizard)
}

/// Two kinds of zone through Prepare Photos, Apply Calibration, Start Fit and Accept.
fn rough_color_two_zone_fit(ctx: &mut Ctx<'_>) {
    if !relaunch_with_samples(ctx) {
        return;
    }
    let Some(planner) = open_seeded_plan(ctx) else {
        return;
    };
    let Some(wizard) = open_wizard(ctx, &planner) else {
        return;
    };
    if !prepare_and_fit(ctx, &wizard) {
        return;
    }
    let tints = rough_color::zone_tints(rough_color::zone_count().unwrap_or(0), true);
    let Some(fit) = rough_color::fit_reading(&tints) else {
        ctx.expect(
            false,
            "fit-shown",
            "the wizard shows no fit after Start Fit",
        );
        return;
    };
    if let Err(why) = rough_color::judge_fit(&fit) {
        // All zones, in the fit's order (base first), with the residual: they tell a fit that
        // is wrong everywhere from one zone the photos hardly constrain.
        ctx.expect(
            false,
            "fit-colors",
            format!(
                "{why}; photos {:?}, fit {:?}, residual {:.3}",
                fit.known, fit.fitted, fit.residual_rms
            ),
        );
        return;
    }
    wizard.invoke_accept_result();
    if wait_wizard(
        ctx,
        "Accept",
        STEP_TIMEOUT,
        rough_color::Reading::fit_accepted,
    ) {
        expect_stored_fit(ctx, &tints);
        ctx.check_health("Rough Color two-zone fit");
    }
}

/// Whether the Compare and Accept steps of the strip are open.
fn compare_and_accept(wizard: &pleochroma_cut::RoughColourWindow) -> [Option<bool>; 2] {
    let ok = wizard.get_step_ok();
    [ok.row_data(6), ok.row_data(7)]
}

/// The seeded plan with a fit on show; `None` when a step on the way failed.
pub(super) fn wizard_with_a_fit(ctx: &mut Ctx<'_>) -> Option<pleochroma_cut::RoughColourWindow> {
    if !relaunch_with_samples(ctx) {
        return None;
    }
    let planner = open_seeded_plan(ctx)?;
    let wizard = open_wizard(ctx, &planner)?;
    prepare_and_fit(ctx, &wizard).then_some(wizard)
}

/// A handle drag and a brush click in the planner's view close Compare and Accept in the
/// wizard's step strip.
fn a_drag_in_the_planner_closes_compare_and_accept_in_the_app(ctx: &mut Ctx<'_>) {
    let Some(wizard) = wizard_with_a_fit(ctx) else {
        return;
    };
    wizard.invoke_go_step(5);
    wizard.invoke_select_zone(1);
    let dragged = rough_color::drag_selected_zone();
    ctx.expect(dragged.is_ok(), "drag-moves", format!("the drag: {dragged:?}"));
    let held = compare_and_accept(&wizard);
    ctx.expect(
        held == [Some(false); 2] && wizard.get_next_hint() == "Run the fit first.",
        "drag-closes-compare",
        format!("steps {held:?}, hint {}", wizard.get_next_hint()),
    );
    ctx.expect(
        rough_color::end_zone_drag(),
        "drag-ends",
        "the drag left the zones as they were",
    );

    let Some(wizard) = wizard_with_a_fit(ctx) else {
        return;
    };
    wizard.invoke_go_step(4);
    ctx.expect(
        rough_color::paint_window(true),
        "brush-used",
        "the wizard did not use the brush click",
    );
    let painted = compare_and_accept(&wizard);
    ctx.expect(
        painted == [Some(false); 2],
        "brush-closes-compare",
        format!("steps {painted:?}"),
    );
}

/// Synthetic photos, the calibration and the fit; returns whether the fit is shown.
fn prepare_and_fit(ctx: &mut Ctx<'_>, wizard: &pleochroma_cut::RoughColourWindow) -> bool {
    if !prepare_synthetic_photos(ctx, wizard) {
        return false;
    }
    // The restored fit went with Prepare Photos, so the wait after Start Fit can fail.
    ctx.expect(
        rough_color::read().is_some_and(|r| !r.fit_shown()),
        "fit-gone",
        "a fit is still reported after Prepare Photos",
    );
    wizard.invoke_apply_calibration();
    if !wait_wizard(ctx, "Apply Calibration", STEP_TIMEOUT, |r| {
        r.calibration_applied
    }) {
        return false;
    }
    wizard.invoke_start_fit();
    wait_wizard(
        ctx,
        "Start Fit",
        FIT_TIMEOUT,
        rough_color::Reading::fit_shown,
    )
}

/// The folder dialog of "Export Report..." answers while the photos are prepared again: the
/// export is refused, the step runs on and nothing is written.
fn a_report_folder_picked_late_does_not_stop_a_running_step(ctx: &mut Ctx<'_>) {
    if !relaunch_with_samples(ctx) {
        return;
    }
    let Some(planner) = open_seeded_plan(ctx) else {
        return;
    };
    let Some(wizard) = open_wizard(ctx, &planner) else {
        return;
    };
    if !prepare_and_fit(ctx, &wizard) {
        return;
    }
    let folder = ctx.scratch_file("rough-color-late-report");
    if let Err(error) = std::fs::create_dir_all(&folder) {
        ctx.expect(false, "report-folder", format!("cannot create it: {error}"));
        return;
    }
    let mark = harness_support::message_mark();
    wizard.invoke_prepare();
    harness_support::queue_picker_path(folder.clone());
    wizard.invoke_export_report();
    ctx.expect_message(
        mark,
        "warning",
        "A step is still running. Wait for it or press Cancel, then change this.",
    );
    if !wait_wizard(ctx, "Prepare Photos", STEP_TIMEOUT, |r| {
        r.original_views >= PHOTO_VIEWS
    }) {
        return;
    }
    let written = std::fs::read_dir(&folder).map(Iterator::count);
    ctx.expect(
        matches!(written, Ok(0)),
        "late-report-writes-nothing",
        format!("the refused export left {written:?} entries"),
    );
}

/// Primes the wizard with a rig and an alignment, makes synthetic photos and prepares them.
/// Returns whether the prepared views are there.
pub(super) fn prepare_synthetic_photos(
    ctx: &mut Ctx<'_>,
    wizard: &pleochroma_cut::RoughColourWindow,
) -> bool {
    let folder = ctx.scratch_file("rough-color-photos");
    if let Err(error) = std::fs::create_dir_all(&folder) {
        ctx.expect(
            false,
            "photos-folder",
            format!("cannot create {}: {error}", folder.display()),
        );
        return false;
    }
    let photos: Vec<_> = (1..=PHOTO_VIEWS)
        .map(|view| {
            (
                folder.join(format!("view-{view}-stone.png")),
                folder.join(format!("view-{view}-white.png")),
            )
        })
        .collect();
    let seeded = harness_support::prime_rough_color_wizard(&photos).and_then(|()| {
        let zones = rough_color::zone_count().ok_or("the wizard is not open")?;
        rough_color::synthesize_photos(&rough_color::zone_tints(zones, true))
    });
    if let Err(error) = seeded {
        ctx.expect(false, "synthetic-photos", error);
        return false;
    }
    pump(100);

    wizard.invoke_prepare();
    wait_wizard(ctx, "Prepare Photos", STEP_TIMEOUT, |r| {
        r.original_views >= PHOTO_VIEWS
    })
}

/// The stored plan holds the accepted fit of the photos made with `tints`.
fn expect_stored_fit(ctx: &mut Ctx<'_>, tints: &[rough_color::Tint]) {
    let accepted = rough_color::read().is_some_and(|r| r.fit_accepted());
    let Some(fit) = rough_color::fit_reading(tints) else {
        ctx.expect(false, "fit-kept", "the accepted fit is gone");
        return;
    };
    let receive = match rough_color::stored_zone_rgb() {
        Ok(receive) => receive,
        Err(error) => {
            ctx.expect(false, "accept-stored", error);
            return;
        }
    };
    let mut stored = None;
    if !ctx.wait_for("the stored color read returns", STEP_TIMEOUT, || {
        use std::sync::mpsc::TryRecvError;
        stored = match receive.try_recv() {
            Ok(answer) => Some(answer),
            Err(TryRecvError::Disconnected) => Some(Err("the stored color reader disconnected".to_owned())),
            Err(TryRecvError::Empty) => None,
        };
        stored.is_some()
    }) {
        return;
    }
    let judged = stored
        .expect("the stored color reader answered")
        .and_then(|colors| rough_color::judge_accept(accepted, &fit, colors));
    if let Err(why) = judged {
        ctx.expect(false, "accept-stored", why);
    }
}
