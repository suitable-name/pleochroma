//! Scenarios: the secondary windows (Locate, Rig, Rough Color, Color Pattern) and what closing the
//! main window does to them. The Rough Planner, the Help window and the compare window have their
//! own files.
//!
//! Locate is driven without a scan by `locate_and_rig` and with one by the scenario of
//! `locate_scan`.

use super::{Scenario, dialogs, existing_install};
use crate::support::{
    Ctx, HarnessApp, SecondaryWindow,
    app::{pump, wait_until},
    effects::Credit,
};
use pleochroma_cut::{
    HelpModel, RoughPlanModel,
    harness_effects::judges::app_windows::{left_open, not_open},
    harness_support,
};
use pleochroma_cut_ui_units::{ElementHandle, element_holds_keyboard, keys};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model as _,
    platform::{PointerEventButton, WindowEvent},
};
use std::time::Duration;

mod locate_scan;
pub(in crate::scenarios) mod secondary_windows_pattern;
use secondary_windows_pattern::color_pattern_window;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "locate_and_rig",
            seed: existing_install,
            run: locate_and_rig,
        },
        Scenario {
            name: "rig_window_asks",
            seed: existing_install,
            run: rig_window_asks,
        },
        Scenario {
            name: "closing_main_closes_all",
            seed: existing_install,
            run: closing_main_closes_all,
        },
        Scenario {
            name: "rough_color_window",
            seed: existing_install,
            run: rough_color_window,
        },
        Scenario {
            name: "color_pattern_window",
            seed: existing_install,
            run: color_pattern_window,
        },
        Scenario {
            name: "escape_closes_every_window",
            seed: existing_install,
            run: escape_closes_every_window,
        },
        Scenario {
            name: "locate_inclusion_on_a_scan",
            seed: existing_install,
            run: locate_scan::locate_inclusion_on_a_scan,
        },
    ]
}

/// Closes a secondary window the way its title-bar button does.
pub(super) fn close_with_title_bar(window: &slint::Window) {
    window.dispatch_event(WindowEvent::CloseRequested);
    pump(200);
}

/// Waits until `which` is open or closed.
pub(super) fn wait_open(which: SecondaryWindow, open: bool, seconds: u64) -> bool {
    wait_until(Duration::from_secs(seconds), || {
        harness_support::is_window_open(which) == open
    })
}

/// Locate opens from the planner, Rig from Locate; both sweep; closing Rig then Locate leaves
/// both closed.
fn locate_and_rig(ctx: &mut Ctx<'_>) {
    if let Err(why) = open_window(ctx.app, SecondaryWindow::RoughPlanner) {
        ctx.expect(false, "planner-opens", why);
        return;
    }
    pump(300);
    let credit = Credit::callback("RoughPlanModel.locate_inclusion");
    let locate = open_window(ctx.app, SecondaryWindow::Locate);
    credit.judge(locate.is_ok());
    if let Err(why) = locate {
        ctx.expect(false, "locate-opens", why);
        return;
    }
    if let Some(window) = harness_support::locate_window() {
        for tool in [1, 3, 0] {
            window.invoke_mode_changed(tool);
            ctx.expect(
                window.get_mode_index() == tool,
                "locate-tool-follows",
                "the chosen tool of the Locate window did not follow its pill",
            );
        }
        let pressed = press_in_locate(&window, |label| label == "Line");
        ctx.expect(
            pressed && window.get_mode_index() == 1,
            "locate-tool-follows",
            "a press of the pill Line did not choose the tool",
        );
        window.invoke_mode_changed(0);
    }
    ctx.sweep_secondary(SecondaryWindow::Locate, "Locate window");
    a_photo_row_keeps_the_keyboard(ctx);
    the_marking_tools_are_off_while_a_job_runs(ctx);
    a_long_message_is_shown_whole(ctx);
    the_legend_names_the_axis(ctx);
    let opened = open_window(ctx.app, SecondaryWindow::Rig);
    let rig = opened.is_ok();
    ctx.expect(rig, "rig-opens", opened.err().unwrap_or_default());
    if rig {
        a_new_rig_is_not_picked(ctx);
        ctx.sweep_secondary(SecondaryWindow::Rig, "Rig window");
        if let Some(window) = harness_support::rig_window() {
            close_with_title_bar(window.window());
        }
        ctx.expect(
            !harness_support::is_window_open(SecondaryWindow::Rig),
            "rig-closes",
            "the Rig window is still open after the title-bar close",
        );
    }
    if let Some(window) = harness_support::locate_window() {
        close_with_title_bar(window.window());
    }
    ctx.expect(
        !harness_support::is_window_open(SecondaryWindow::Locate),
        "locate-closes",
        "the Locate window is still open after the title-bar close",
    );
    ctx.check_health("Locate and Rig windows");
}

/// More Tab presses than the Locate window has controls.
const MAX_TABS: usize = 80;

/// Whether "Replace..." of the first view holds the keyboard.
fn replace_holds_keyboard(window: &pleochroma_cut::LocateWindow) -> bool {
    Ctx::secondary_view(SecondaryWindow::Locate).is_some_and(|view| {
        view.by_label("Replace...")
            .iter()
            .any(|element| element_holds_keyboard(window, element))
    })
}

/// A click on the photo changes its row in place, so "Replace..." keeps the keyboard.
fn a_photo_row_keeps_the_keyboard(ctx: &mut Ctx<'_>) {
    let Some(window) = harness_support::locate_window() else {
        return;
    };
    let photo = ctx.scratch_file("locate-focus.png");
    if let Err(error) = image::RgbImage::new(400, 300).save(&photo) {
        ctx.expect(false, "locate-photo-fixture", format!("Could not write a photo: {error}"));
        return;
    }
    harness_support::queue_picker_path(photo);
    window.invoke_load_photo(0);
    let shown = wait_until(Duration::from_secs(60), || window.get_has_photo());
    ctx.expect(shown, "locate-photo-shown", "the loaded photo is not shown");
    if !shown {
        return;
    }
    pump(200);
    let reached = (0..MAX_TABS).any(|_| {
        keys(&window, "Tab");
        replace_holds_keyboard(&window)
    });
    ctx.expect(reached, "locate-replace-reached", "Tab never reached Replace...");
    window.invoke_canvas_clicked(0.5, 0.5);
    pump(200);
    ctx.expect(
        !reached || replace_holds_keyboard(&window),
        "locate-row-keeps-keyboard",
        "a click on the photo took the keyboard from Replace...",
    );
}

/// The first shown element of the Locate window whose label `wanted` accepts.
fn locate_element(wanted: impl Fn(&str) -> bool) -> Option<ElementHandle> {
    Ctx::secondary_view(SecondaryWindow::Locate)?
        .elements()
        .into_iter()
        .find(|element| {
            element
                .accessible_label()
                .is_some_and(|label| wanted(label.as_str()))
        })
}

/// Presses the middle of that element with the pointer; false when it is not shown.
fn press_in_locate(window: &pleochroma_cut::LocateWindow, wanted: impl Fn(&str) -> bool) -> bool {
    let Some(element) = locate_element(wanted) else {
        return false;
    };
    let (at, size) = (element.absolute_position(), element.size());
    let position = LogicalPosition::new(
        size.width.mul_add(0.5, at.x),
        size.height.mul_add(0.5, at.y),
    );
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        window.window().dispatch_event(event);
    }
    pump(600);
    true
}

/// While a job runs a press on the photo marks nothing and the zoom goes on working. The
/// photo and its point are those of the check before.
fn the_marking_tools_are_off_while_a_job_runs(ctx: &mut Ctx<'_>) {
    let Some(window) =
        harness_support::locate_window().filter(pleochroma_cut::LocateWindow::get_has_photo)
    else {
        return;
    };
    let photo = |label: &str| label.starts_with("Photo, ");
    let marks = || window.get_markers().row_count();
    ctx.expect(marks() == 1, "locate-point-marked", "the photo does not hold one point");
    window.invoke_mode_changed(3);
    window.set_busy(true);
    pump(200);
    let pressed = press_in_locate(&window, photo) && press_in_locate(&window, |l| l == "2x");
    ctx.expect(
        pressed && marks() == 1 && window.get_zoom() == 2,
        "locate-frozen-while-busy",
        "a press marked the photo during a job, or the zoom did not answer",
    );
    window.set_busy(false);
    pump(200);
    let pressed = press_in_locate(&window, photo);
    ctx.expect(
        pressed && marks() == 2,
        "locate-marks-after-the-job",
        "a press after the job did not add the outline vertex",
    );
    window.set_zoom(1);
    window.invoke_mode_changed(0);
}

/// At the minimum size a long message is shown whole, and a short one does not move the photo.
fn a_long_message_is_shown_whole(ctx: &mut Ctx<'_>) {
    let Some(window) = harness_support::locate_window() else {
        return;
    };
    window.set_error_text("".into());
    window.set_status_text(
        "Marks restored. If the alignment is shown as not used, align the mesh to the rig \
         again; otherwise press Solve to solve them again."
            .into(),
    );
    pump(200);
    ctx.sweep_secondary(SecondaryWindow::Locate, "long message");
    // The sweep leaves the window at its default size.
    window.window().set_size(LogicalSize::new(960.0, 560.0));
    let photo_top = |text: &str| {
        window.set_status_text(text.into());
        pump(200);
        locate_element(|label| label.starts_with("Photo, "))
            .map(|photo| photo.absolute_position().y)
    };
    let (empty, short) = (photo_top(""), photo_top("Reading the photo..."));
    ctx.expect(
        empty.zip(short).is_some_and(|(a, b)| (a - b).abs() < 0.5),
        "locate-message-keeps-its-line",
        format!("the photo moved with a short message: {empty:?}, {short:?}"),
    );
    window.window().set_size(LogicalSize::new(1260.0, 820.0));
    pump(200);
}

/// The legend under the photo names the purple line only while the axis is drawn.
fn the_legend_names_the_axis(ctx: &mut Ctx<'_>) {
    let Some(window) = harness_support::locate_window() else {
        return;
    };
    window.set_axis_shown(true);
    pump(200);
    let named = locate_element(|label| label.ends_with("Purple: the crystal axis of the rough."));
    ctx.expect(
        named.is_some(),
        "locate-legend-names-the-axis",
        "the legend does not name the purple line",
    );
    window.set_axis_shown(false);
    pump(200);
    ctx.expect(
        locate_element(|label| label.contains("Purple")).is_none(),
        "locate-legend-without-axis",
        "the legend names a purple line that is not drawn",
    );
}

/// After New Rig the picker is empty and says that the rig is not stored, while the Locate
/// window keeps the stored one.
fn a_new_rig_is_not_picked(ctx: &mut Ctx<'_>) {
    let (Some(rig), Some(locate)) = (
        harness_support::rig_window(),
        harness_support::locate_window(),
    ) else {
        return;
    };
    rig.invoke_save_rig();
    pump(300);
    rig.invoke_new_rig();
    pump(300);
    ctx.expect(
        rig.get_rig_index() == -1,
        "new-rig-not-picked",
        format!("the rig picker shows row {} after New Rig", rig.get_rig_index()),
    );
    let view = Ctx::secondary_view(SecondaryWindow::Rig);
    let said = view
        .as_ref()
        .is_some_and(|view| !view.by_label("New rig, not saved yet").is_empty());
    ctx.expect(said, "new-rig-said", "nothing says that the new rig is not saved");
    let delete = view
        .and_then(|view| view.by_label("Delete Rig").into_iter().next())
        .and_then(|pill| pill.accessible_enabled());
    ctx.expect(
        delete == Some(false),
        "new-rig-cannot-be-deleted",
        format!("Delete Rig is enabled: {delete:?}"),
    );
    ctx.expect(
        locate.get_rig_names().row_count() == 1 && locate.get_rig_index() == 0,
        "locate-keeps-the-stored-rig",
        "the Locate window does not list the one stored rig as picked",
    );
}

/// Opens the Rig window from the planner and the Locate window; `None` after a finding.
fn opened_rig_window(ctx: &mut Ctx<'_>) -> Option<pleochroma_cut::RigWindow> {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<RoughPlanModel>().invoke_open();
    let planner = wait_open(SecondaryWindow::RoughPlanner, true, 10);
    ctx.expect(planner, "planner-opens", "the Rough Planner did not open");
    let planner_window = harness_support::rough_planner_window().filter(|_| planner)?;
    pump(300);
    planner_window
        .global::<RoughPlanModel>()
        .invoke_locate_inclusion();
    let locate = wait_open(SecondaryWindow::Locate, true, 10);
    ctx.expect(locate, "locate-opens", "the Locate window did not open");
    harness_support::locate_window()?.invoke_edit_rigs();
    let rig = wait_open(SecondaryWindow::Rig, true, 10);
    ctx.expect(rig, "rig-opens", "Edit Rigs did not open the Rig window");
    harness_support::rig_window()
}

/// The Rig window asks before an edited form is replaced or a rig is deleted, and closing the
/// program names the unsaved rig.
fn rig_window_asks(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let Some(rig) = opened_rig_window(ctx) else {
        return;
    };
    rig.invoke_save_rig();
    pump(300);
    rig.invoke_field_edited(0, 1, "99".into());
    rig.invoke_new_rig();
    pump(200);
    ctx.expect(
        rig.get_question_open(),
        "rig-asks",
        "New Rig with an edited form asked nothing",
    );
    let cancel = Credit::callback("RigWindow.question_cancel");
    rig.invoke_question_cancel();
    pump(100);
    cancel.judge(!rig.get_question_open() && rig.get_rig_index() == 0);

    rig.invoke_new_rig();
    pump(200);
    let no = Credit::callback("RigWindow.question_no");
    rig.invoke_question_no();
    pump(200);
    no.judge(!rig.get_question_open() && rig.get_rig_index() == -1);

    rig.invoke_rig_selected(0);
    pump(200);
    rig.invoke_delete_rig();
    pump(200);
    ctx.expect(
        rig.get_question_open(),
        "rig-delete-asks",
        "Delete Rig asked nothing",
    );
    rig.invoke_question_no();
    pump(200);
    ctx.expect(
        rig.get_rig_names().row_count() == 0,
        "rig-deleted",
        "the rig is still listed after Delete was answered",
    );

    rig.invoke_save_rig();
    pump(300);
    rig.invoke_field_edited(0, 1, "99".into());
    let yes = Credit::callback("RigWindow.question_yes");
    rig.invoke_new_rig();
    pump(200);
    rig.invoke_question_yes();
    pump(200);
    yes.judge(!rig.get_question_open() && rig.get_rig_index() == -1);

    rig.invoke_field_edited(0, 1, "98".into());
    dialogs::request_main_close(&ui);
    pump(300);
    ctx.expect(
        ui.get_close_confirm_open()
            && ui.get_close_question().message.contains("The camera rig"),
        "close-names-the-rig",
        "closing did not name the unsaved rig",
    );
    ui.invoke_close_confirm_discard();
    pump(300);
    ctx.check_health("the Rig window's questions");
}

/// The Rough color wizard opens from the planner, sweeps clean, and closes with the title bar.
fn rough_color_window(ctx: &mut Ctx<'_>) {
    if let Err(why) = open_window(ctx.app, SecondaryWindow::RoughPlanner) {
        ctx.expect(false, "planner-opens", why);
        return;
    }
    pump(300);
    let credit = Credit::callback("Zoning.open_rough_colour");
    let opened = open_window(ctx.app, SecondaryWindow::RoughColor);
    credit.judge(opened.is_ok());
    if let Err(why) = opened {
        ctx.expect(false, "color-opens", why);
        return;
    }
    ctx.sweep_secondary(SecondaryWindow::RoughColor, "Rough color wizard");
    if let Some(window) = harness_support::rough_color_window() {
        close_with_title_bar(window.window());
    }
    ctx.expect(
        !harness_support::is_window_open(SecondaryWindow::RoughColor),
        "color-closes",
        "the Rough color wizard is still open after the title-bar close",
    );
    ctx.check_health("Rough color wizard");
}

/// Sends Escape to the shown window `which`.
fn press_escape(which: SecondaryWindow) {
    if let Some(shown) = which.shown_window() {
        // A refused chord leaves the window open, which the caller reports.
        if uiprobe::view::press(shown.window(), "Escape").is_ok() {
            pump(200);
        }
    }
}

/// The planner window, opened when it is shut.
fn planner_window(app: &HarnessApp) -> Result<pleochroma_cut::RoughPlannerWindow, String> {
    if harness_support::rough_planner_window().is_none() {
        open_window(app, SecondaryWindow::RoughPlanner)?;
        pump(300);
    }
    harness_support::rough_planner_window().ok_or_else(|| "the planner is gone".to_owned())
}

/// Opens `which` the way the app does and waits until it is shown.
///
/// A window that opens from another one opens that one first when it is shut.
fn open_window(app: &HarnessApp, which: SecondaryWindow) -> Result<(), String> {
    let ui = app.ui().clone_strong();
    match which {
        SecondaryWindow::Help => ui.global::<HelpModel>().invoke_open_context_help(),
        SecondaryWindow::RoughPlanner => ui.global::<RoughPlanModel>().invoke_open(),
        SecondaryWindow::RoughColor => planner_window(app)?
            .global::<pleochroma_cut::Zoning>()
            .invoke_open_rough_colour(),
        SecondaryWindow::Compare => super::compare_windows::open_snapshot_compare(app)?,
        SecondaryWindow::Locate => planner_window(app)?
            .global::<RoughPlanModel>()
            .invoke_locate_inclusion(),
        SecondaryWindow::Rig => {
            if harness_support::locate_window().is_none() {
                open_window(app, SecondaryWindow::Locate)?;
            }
            harness_support::locate_window()
                .ok_or_else(|| "the Locate window is gone".to_owned())?
                .invoke_edit_rigs();
        }
        SecondaryWindow::ColorPattern => harness_support::open_color_pattern_window(&ui),
        SecondaryWindow::MaterialReference => ui
            .global::<pleochroma_cut::EditorModel>()
            .invoke_open_material_reference("Diamond".into()),
        SecondaryWindow::Paths => ui.global::<pleochroma_cut::PathsModel>().invoke_pop_out(),
    }
    if wait_open(which, true, 10) {
        Ok(())
    } else {
        Err(format!("{} did not open", which.label()))
    }
}

/// The second view of the Locate window is chosen with Tab and Space, and its row keeps the
/// keyboard. Loads a photo first, which the caller looks for after Escape.
fn choose_the_second_view(ctx: &mut Ctx<'_>) -> bool {
    let Some(window) = harness_support::locate_window() else {
        return false;
    };
    let photo = ctx.scratch_file("locate-escape.png");
    if let Err(error) = image::RgbImage::new(400, 300).save(&photo) {
        ctx.expect(false, "escape-photo-fixture", format!("Could not write a photo: {error}"));
        return false;
    }
    harness_support::queue_picker_path(photo);
    window.invoke_load_photo(0);
    let loaded = wait_until(Duration::from_secs(60), || {
        window.get_slots().row_data(0).is_some_and(|slot| {
            slot.loaded && slot.file.as_str() == "locate-escape.png"
        })
    });
    ctx.expect(loaded, "escape-photo-loaded", "the photo was not loaded");
    let Some(second) = window.get_slots().row_data(1) else {
        ctx.expect(false, "escape-second-view", "the rig has no second view");
        return loaded;
    };
    let held = |window: &pleochroma_cut::LocateWindow| {
        locate_element(|label| label.starts_with(second.name.as_str()))
            .is_some_and(|row| element_holds_keyboard(window, &row))
    };
    let reached = (0..MAX_TABS).any(|_| {
        keys(&window, "Tab");
        held(&window)
    });
    if reached {
        keys(&window, "Space");
        pump(200);
    }
    let chosen = ctx.expect(
        reached
            && window.get_slots().row_data(1).is_some_and(|slot| slot.active && !slot.loaded)
            && !window.get_has_photo()
            && held(&window),
        "escape-second-view",
        "Tab and Space did not choose the empty second view and keep keyboard focus on it",
    );
    loaded && chosen
}

/// Reopens Locate, verifies both views, and shows the original photo again.
fn locate_keeps_both_views(ctx: &mut Ctx<'_>) {
    if let Err(why) = open_window(ctx.app, SecondaryWindow::Locate) {
        ctx.expect(false, "escape-reopen-locate", why);
        return;
    }
    let Some(window) = harness_support::locate_window() else {
        ctx.expect(false, "escape-reopen-locate", "Locate was lost after reopening");
        return;
    };
    let slots = window.get_slots();
    ctx.expect(
        slots.row_data(1).is_some_and(|slot| slot.active && !slot.loaded)
            && slots.row_data(0).is_some_and(|slot| {
                !slot.active && slot.loaded && slot.file.as_str() == "locate-escape.png"
            })
            && !window.get_has_photo(),
        "escape-keeps-locate-views",
        "the empty second view or the first view's saved photo was lost after Escape",
    );
    window.invoke_select_view(0);
    ctx.wait_for("the first view shows its original photo", Duration::from_secs(10), || {
        window.get_slots().row_data(0).is_some_and(|slot| slot.active && slot.loaded)
            && window.get_has_photo()
    });
    press_escape(SecondaryWindow::Locate);
}

/// Every secondary window closes with Escape; Locate keeps its selection and first photo.
fn escape_closes_every_window(ctx: &mut Ctx<'_>) {
    for which in SecondaryWindow::ALL {
        if let Err(why) = open_window(ctx.app, which) {
            ctx.expect(false, "escape-opens", why);
            continue;
        }
        pump(150);
        let loaded = which == SecondaryWindow::Locate && choose_the_second_view(ctx);
        let credit = match which {
            SecondaryWindow::RoughPlanner => Some(Credit::callback("RoughPlannerWindow.close_window")),
            SecondaryWindow::Locate => Some(Credit::callback("LocateWindow.close_window")),
            SecondaryWindow::Rig => Some(Credit::callback("RigWindow.close_window")),
            SecondaryWindow::RoughColor => {
                Some(Credit::callback("RoughColourWindow.close_window"))
            }
            _ => None,
        };
        press_escape(which);
        let closed = wait_open(which, false, 10);
        if let Some(credit) = credit {
            credit.judge(closed);
        }
        ctx.expect(closed, "escape-closes", format!("{which:?} ignored Escape"));
        if loaded && closed {
            locate_keeps_both_views(ctx);
        }
    }
    ctx.check_health("Escape in every window");
}

/// Every secondary window with whether it is open.
fn windows_now() -> Vec<(&'static str, bool)> {
    SecondaryWindow::ALL
        .into_iter()
        .map(|which| (which.label(), harness_support::is_window_open(which)))
        .collect()
}

/// Closing the main window closes every other window of the app. All nine are open before:
/// Compare on an edited design, Locate and Camera Rig from the planner.
fn closing_main_closes_all(ctx: &mut Ctx<'_>) {
    for which in SecondaryWindow::ALL {
        if let Err(why) = open_window(ctx.app, which) {
            ctx.expect(false, "windows-open", why);
            return;
        }
    }
    let missing = not_open(&windows_now());
    if !ctx.expect(
        missing.is_none(),
        "windows-open",
        missing.unwrap_or_default(),
    ) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    dialogs::request_main_close(&ui);
    pump(200);
    ctx.expect(
        ui.get_close_confirm_open(),
        "close-asks",
        "closing did not ask about the edited design",
    );
    ui.invoke_close_confirm_discard();
    let hidden = wait_until(Duration::from_secs(10), || !ui.window().is_visible());
    ctx.expect(
        hidden,
        "main-closes",
        "the main window is still visible after the close request",
    );
    pump(400);
    let left = left_open(&windows_now());
    ctx.expect(
        left.is_none(),
        "secondary-windows-closed",
        left.unwrap_or_default(),
    );
    ctx.check_health("closing the main window");
}
