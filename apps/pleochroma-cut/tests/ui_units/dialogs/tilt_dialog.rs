//! The Tilt Chart dialog: its keys, its clicks and the wheel stay with it, it names the material
//! of its curves and it asks for them when it opens.

use crate::scrolling::{clear_of_the_bar, scroll_to, turn_down};
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, PerformanceGraphDialogUnit, PreferencesModel, TiltModel,
    TiltVideoExportModel, click, exists, exists_id, find, find_id, focus_path, keys, on_ui_thread,
    pump,
};
use slint::{
    ComponentHandle, LogicalPosition, ModelRc, SharedString, VecModel,
    platform::{PointerEventButton, WindowEvent},
};
use std::{cell::Cell, collections::BTreeSet, rc::Rc};

/// One value for each of the 181 tilt angles of each of the four axes.
fn four_rows(value: f32) -> ModelRc<ModelRc<f32>> {
    let rows: Vec<ModelRc<f32>> = (0..4)
        .map(|_| ModelRc::new(VecModel::from(vec![value; 181])))
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn four_paths() -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(vec![SharedString::new(); 4]))
}

/// Opens the dialog on a finished sweep, with the video section unfolded: a running export
/// unfolds it at the opening.
pub fn open_tilt_dialog(ui: &PerformanceGraphDialogUnit) {
    let model = ui.global::<TiltModel>();
    model.set_graph_brilliance_extra_axes(four_rows(62.0));
    model.set_graph_windowing_extra_axes(four_rows(0.0));
    model.set_graph_extinction_extra_axes(four_rows(12.0));
    model.set_graph_brilliance_extra_paths(four_paths());
    model.set_graph_windowing_extra_paths(four_paths());
    model.set_graph_extinction_extra_paths(four_paths());
    model.set_extra_axes_loading(false);
    model.set_curves_stale(false);
    ui.global::<TiltVideoExportModel>().set_is_exporting(true);
    model.set_dialog_open(true);
    pump(0);
    // The query builds the dialog now, while the export still runs.
    assert!(exists(ui, "Tilt Performance"));
    ui.global::<TiltVideoExportModel>().set_is_exporting(false);
    pump(0);
}

/// Whether some element on the focus path carries `name`.
fn on_path(path: &[String], name: &str) -> bool {
    path.iter().any(|entry| entry.contains(name))
}

/// Presses Tab until the focus path holds `name`.
pub fn tab_until<C: ComponentHandle>(ui: &C, name: &str) {
    for _ in 0..80 {
        keys(ui, "Tab");
        if on_path(&focus_path(ui), name) {
            return;
        }
    }
    panic!("Tab never reaches {name}: {:?}", focus_path(ui));
}

/// An open dialog with what gets past it recorded.
fn opened() -> (PerformanceGraphDialogUnit, Calls<SharedString>, Calls<()>) {
    let ui = PerformanceGraphDialogUnit::new().expect("the unit is built");
    let leaked = Calls::<SharedString>::default();
    ui.on_leaked(leaked.sink());
    let wheeled = Calls::<()>::default();
    let sink = wheeled.sink();
    ui.on_wheeled_behind(move || sink(()));
    open_tilt_dialog(&ui);
    (ui, leaked, wheeled)
}

#[test]
fn keys_in_a_control_of_the_tilt_dialog_stay_in_the_dialog() {
    on_ui_thread(|| {
        let (ui, leaked, _wheeled) = opened();
        for name in ["Slider", "ComboBox", "SpinBox"] {
            tab_until(&ui, name);
            for chord in ["Ctrl+Z", "Ctrl+S", "Ctrl+N", "Ctrl+2", "F5"] {
                keys(&ui, chord);
            }
            assert!(leaked.take().is_empty(), "{name}");
            assert!(ui.global::<TiltModel>().get_dialog_open(), "{name}");
        }
    });
}

fn press_at(ui: &PerformanceGraphDialogUnit, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    ui.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    ui.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    pump(0);
}

fn wheel_at(ui: &PerformanceGraphDialogUnit, x: f32, y: f32) {
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(x, y),
        delta_x: 0.0,
        delta_y: -30.0,
    });
    pump(0);
}

/// The check box over the hovered pose says what it does, and why it is locked while the curves
/// are old.
#[test]
fn the_pose_box_of_the_tilt_dialog_describes_itself() {
    on_ui_thread(|| {
        let (ui, _leaked, _wheeled) = opened();
        let said = || {
            find(
                &ui,
                AccessibleRole::Checkbox,
                "Optical Diagnostics at Hovered Pose",
            )
            .accessible_description()
        };
        assert_eq!(
            said().as_deref(),
            Some(
                "Color the picture of the stone by where its light goes, as Optical \
                 Diagnostics does."
            )
        );
        ui.global::<TiltModel>().set_curves_stale(true);
        pump(0);
        assert_eq!(
            said().as_deref(),
            Some("Available once the sweep of the current stone has finished.")
        );
    });
}

/// What one row of the table does to an open dialog.
type Deed = fn(&PerformanceGraphDialogUnit);

/// What is done, and whether the dialog is still open afterwards.
const ENDINGS: [(&str, Deed, bool); 7] = [
    ("Escape", |ui| keys(ui, "Escape"), false),
    (
        "Escape from a slider",
        |ui| {
            tab_until(ui, "Slider");
            keys(ui, "Escape");
        },
        false,
    ),
    ("Return", |ui| keys(ui, "Return"), true),
    ("a press beside the card", |ui| press_at(ui, 20.0, 20.0), false),
    ("a press on the card", |ui| press_at(ui, 700.0, 200.0), true),
    (
        "the wheel beside and on the card",
        |ui| {
            wheel_at(ui, 20.0, 20.0);
            wheel_at(ui, 700.0, 200.0);
        },
        true,
    ),
    (
        "one Tab",
        |ui| {
            let home = focus_path(ui);
            keys(ui, "Tab");
            let next = focus_path(ui);
            assert_ne!(next, home);
            assert!(on_path(&next, "PerformanceGraphDialog"), "{next:?}");
        },
        true,
    ),
];

#[test]
fn escape_and_a_click_beside_the_card_close_the_tilt_dialog_and_enter_does_not() {
    on_ui_thread(|| {
        for (name, deed, open) in ENDINGS {
            let (ui, leaked, wheeled) = opened();
            deed(&ui);
            assert_eq!(ui.global::<TiltModel>().get_dialog_open(), open, "{name}");
            assert!(leaked.take().is_empty(), "{name}");
            assert!(wheeled.take().is_empty(), "{name}");
        }
    });
}

/// Every focus path of one walk round the dialog with `chord`.
fn walk(ui: &PerformanceGraphDialogUnit, chord: &str) -> Vec<Vec<String>> {
    let home = focus_path(ui);
    let mut seen = Vec::new();
    for _ in 0..300 {
        keys(ui, chord);
        let path = focus_path(ui);
        if path == home {
            return seen;
        }
        seen.push(path);
    }
    panic!("{chord} never comes home: {:?}", focus_path(ui));
}

#[test]
fn tab_walks_through_the_tilt_dialog_and_comes_home() {
    on_ui_thread(|| {
        let (ui, leaked, _wheeled) = opened();
        let forward = walk(&ui, "Tab");
        let backward = walk(&ui, "Shift+Tab");
        let forward_set: BTreeSet<_> = forward.iter().collect();
        let backward_set: BTreeSet<_> = backward.iter().collect();
        assert!(forward_set.len() > 10, "{forward_set:?}");
        assert!(backward_set.len() > 10, "{backward_set:?}");
        assert_eq!(forward_set, backward_set);
        for path in forward.iter().chain(&backward) {
            assert!(on_path(path, "PerformanceGraphDialog"), "{path:?}");
        }
        for control in ["Slider", "ComboBox"] {
            assert!(forward.iter().any(|path| on_path(path, control)), "{control}");
        }
        assert_eq!(leaked.take(), [] as [slint::SharedString; 0]);
    });
}

const PLAIN_LINE: &str = "Analytical raytracing across -90° to +90° tilt away from table-up \
     (1° step resolution)";
const PLAIN_CAPTION: &str = "The hover picture shows your current lighting; its classes are \
     scored like the curves.";

#[test]
fn the_dialog_names_the_material_only_while_there_is_one() {
    on_ui_thread(|| {
        let ui = PerformanceGraphDialogUnit::new().expect("the unit is built");
        pleochroma_cut_ui_units::resize!(ui, 1100.0, 820.0);
        ui.global::<TiltModel>().set_dialog_open(true);
        pump(0);
        let named_line = format!("{PLAIN_LINE} for Ruby");
        let named_caption =
            format!("The curves show the finished stone in Ruby, with its finish. {PLAIN_CAPTION}");
        assert!(exists(&ui, PLAIN_LINE));
        assert!(exists(&ui, PLAIN_CAPTION));
        assert!(!exists(&ui, &named_line));
        assert!(!exists(&ui, &named_caption));

        ui.global::<TiltModel>().set_curves_material("Ruby".into());
        pump(0);
        assert!(exists(&ui, &named_line));
        assert!(exists(&ui, &named_caption));
        assert!(!exists(&ui, PLAIN_LINE));
        assert!(!exists(&ui, PLAIN_CAPTION));
    });
}

/// A callback without an argument that counts its calls.
fn counter() -> (Rc<Cell<u32>>, impl FnMut() + 'static) {
    let count = Rc::new(Cell::new(0));
    let own = Rc::clone(&count);
    (count, move || own.set(own.get() + 1))
}

#[test]
fn opening_the_dialog_asks_for_the_curves_once_and_closing_asks_for_nothing() {
    on_ui_thread(|| {
        let ui = PerformanceGraphDialogUnit::new().expect("the unit is built");
        let model = ui.global::<TiltModel>();
        let (requests, on_request) = counter();
        let (recomputes, on_recompute) = counter();
        let (cancels, on_cancel) = counter();
        model.on_request_tilt_profile_axes(on_request);
        model.on_recompute_curves(on_recompute);
        model.on_cancel_hover(on_cancel);
        for (open, asked, cancelled) in [(true, 1, 0), (false, 1, 1), (true, 2, 1)] {
            model.invoke_toggle_dialog();
            pump(0);
            assert_eq!(model.get_dialog_open(), open);
            assert_eq!(
                (requests.get(), recomputes.get(), cancels.get()),
                (asked, 0, cancelled)
            );
        }
    });
}

const RECOMPUTING: &str = "Recomputing the curves for the current stone. The figures shown belong \
     to the previous one until it finishes.";

/// Whether `text` is in the dialog, turning the body's wheel until it is found or at its end.
fn found_in_the_body(ui: &PerformanceGraphDialogUnit, text: &str) -> bool {
    for _ in 0..20 {
        if exists(ui, text) {
            return true;
        }
        wheel_at(ui, 550.0, 400.0);
        pump(500);
    }
    false
}

#[test]
fn old_curves_show_the_badge_and_the_reason_under_it() {
    on_ui_thread(|| {
        let ui = PerformanceGraphDialogUnit::new().expect("the unit is built");
        pleochroma_cut_ui_units::resize!(ui, 1100.0, 820.0);
        let model = ui.global::<TiltModel>();
        let (recomputes, on_recompute) = counter();
        model.on_recompute_curves(on_recompute);
        model.set_graph_brilliance_extra_axes(four_rows(62.0));
        model.set_graph_windowing_extra_axes(four_rows(0.0));
        model.set_graph_extinction_extra_axes(four_rows(12.0));
        model.set_graph_brilliance_extra_paths(four_paths());
        model.set_graph_windowing_extra_paths(four_paths());
        model.set_graph_extinction_extra_paths(four_paths());
        model.set_dialog_open(true);
        pump(0);

        // (stale, loading, problem), and whether Recompute, the reason and the loading line show
        for (stale, loading, problem, recompute, reason, recomputing) in [
            (true, false, "why", true, true, false),
            (true, false, "", true, false, false),
            (true, true, "", false, false, true),
            (false, false, "", false, false, false),
        ] {
            model.set_curves_stale(stale);
            model.set_extra_axes_loading(loading);
            model.set_curves_problem(problem.into());
            pump(0);
            let row = format!("{stale} {loading} {problem:?}");
            assert_eq!(exists(&ui, "Recompute"), recompute, "{row}");
            assert_eq!(exists(&ui, "why"), reason, "{row}");
            assert_eq!(exists(&ui, RECOMPUTING), recomputing, "{row}");
            if reason {
                click(&find(&ui, AccessibleRole::Button, "Recompute"));
                assert_eq!(recomputes.get(), 1, "{row}");
            }
        }

        // Without curves the chart says the reason.
        model.set_graph_brilliance_extra_axes(ModelRc::default());
        model.set_graph_windowing_extra_axes(ModelRc::default());
        model.set_graph_extinction_extra_axes(ModelRc::default());
        model.set_curves_stale(true);
        model.set_curves_problem("why".into());
        pump(0);
        assert!(exists(&ui, "Recompute"));
        assert!(found_in_the_body(&ui, "why"));
    });
}

/// The scrolled area of the dialog.
const BODY: &str = "PerformanceGraphDialog::body";

/// The ways of closing an open dialog.
const CLOSINGS: [(&str, Deed); 4] = [
    ("Escape", |ui| keys(ui, "Escape")),
    ("a press beside the card", |ui| press_at(ui, 20.0, 20.0)),
    ("Close", |ui| {
        click(&find(ui, AccessibleRole::Button, "Close"));
    }),
    ("the cross", |ui| {
        click(&find(ui, AccessibleRole::Button, "Close the tilt chart"));
    }),
];

#[test]
fn every_way_of_closing_leaves_the_running_video_alone() {
    on_ui_thread(|| {
        for (name, close) in CLOSINGS {
            let (ui, _leaked, _wheeled) = opened();
            let video = ui.global::<TiltVideoExportModel>();
            let cancelled = Calls::<()>::default();
            let sink = cancelled.sink();
            video.on_cancel_video_export(move || sink(()));
            video.set_is_exporting(true);
            pump(0);
            close(&ui);
            pump(0);
            assert!(!ui.global::<TiltModel>().get_dialog_open(), "{name}");
            assert!(video.get_is_exporting(), "{name}");
            assert_eq!(cancelled.take(), [] as [(); 0], "{name}");
        }
    });
}

#[test]
fn the_header_opens_the_dialog_again_on_the_running_video() {
    on_ui_thread(|| {
        for (running, said) in [
            (true, "Open. Press to hide the video export settings."),
            (false, "Closed. Press to show the video export settings."),
        ] {
            let (ui, _leaked, _wheeled) = opened();
            let video = ui.global::<TiltVideoExportModel>();
            video.set_is_exporting(true);
            keys(&ui, "Escape");
            pump(0);
            // The query drops the closed dialog, so the next opening builds a new one.
            assert!(!exists(&ui, "Tilt Performance"), "{running}");
            video.set_is_exporting(running);
            ui.global::<TiltModel>().set_dialog_open(true);
            pump(0);
            scroll_to(&ui, BODY, "Export Tilt Video");
            let header = find(&ui, AccessibleRole::Button, "Export Tilt Video");
            assert_eq!(
                header.accessible_description().as_deref(),
                Some(said),
                "{running}"
            );
        }
    });
}

#[test]
fn no_control_lies_under_the_scroll_bar() {
    on_ui_thread(|| {
        let ui = PerformanceGraphDialogUnit::new().expect("the unit is built");
        pleochroma_cut_ui_units::resize!(ui, 900.0, 600.0);
        open_tilt_dialog(&ui);
        pump(0);
        scroll_to(&ui, BODY, "All");
        let all = find(&ui, AccessibleRole::Button, "All");
        assert!(clear_of_the_bar(&all, &find_id(&ui, BODY)));
    });
}

#[test]
fn a_closed_dialog_opens_without_an_inspection() {
    on_ui_thread(|| {
        let ui = PerformanceGraphDialogUnit::new().expect("the unit is built");
        pleochroma_cut_ui_units::resize!(ui, 1100.0, 820.0);
        let model = ui.global::<TiltModel>();
        let (cancels, mut count) = counter();
        let weak = ui.as_weak();
        model.on_cancel_hover(move || {
            if let Some(ui) = weak.upgrade() {
                let model = ui.global::<TiltModel>();
                model.set_hover_ready(false);
                model.set_hover_inspect(false);
                model.set_hover_status(SharedString::new());
            }
            count();
        });

        model.set_dialog_open(true);
        model.set_hover_inspect(true);
        model.set_hover_status("Updating".into());
        pump(0);
        assert!(found_in_the_body(&ui, "Close Inspection"));
        assert!(found_in_the_body(&ui, "Updating"));
        assert_eq!(cancels.get(), 0);

        model.set_dialog_open(false);
        pump(0);
        model.set_dialog_open(true);
        pump(0);
        assert!(found_in_the_body(&ui, "Inspect This Angle"));
        assert!(!exists(&ui, "Close Inspection"));
        assert!(!exists(&ui, "Updating"));
        assert_eq!(cancels.get(), 1);
    });
}

/// The point of the window `tilt` degrees along the plot, at half its height.
fn on_plot(plot: &pleochroma_cut_ui_units::ElementHandle, tilt: f32) -> LogicalPosition {
    let (at, size) = (plot.absolute_position(), plot.size());
    LogicalPosition::new(
        ((tilt + 90.0) / 180.0).mul_add(size.width, at.x),
        at.y + size.height / 2.0,
    )
}

/// The requests for a hover picture, each written back into the model as the program does.
fn hover_requests(ui: &PerformanceGraphDialogUnit) -> Calls<(i32, f32)> {
    let asked = Calls::<(i32, f32)>::default();
    let sink = asked.sink();
    let weak = ui.as_weak();
    ui.global::<TiltModel>()
        .on_request_tilt_hover_preview(move |axis, tilt| {
            sink((axis, tilt));
            if let Some(ui) = weak.upgrade() {
                let model = ui.global::<TiltModel>();
                model.set_hover_axis(axis);
                model.set_hover_tilt(tilt);
            }
        });
    asked
}

/// The last of the requests since the last call.
fn last_of(asked: &Calls<(i32, f32)>) -> Option<(i32, f32)> {
    asked.take().pop()
}

#[test]
fn the_inspection_shows_the_chosen_angle_not_the_last_one_touched() {
    on_ui_thread(|| {
        let ui = PerformanceGraphDialogUnit::new().expect("the unit is built");
        let asked = hover_requests(&ui);
        ui.global::<PreferencesModel>().set_simple_mode(true);
        open_tilt_dialog(&ui);
        scroll_to(&ui, BODY, "Tilt Angle");
        turn_down(&ui, BODY);
        pump(500);
        let plot = find(&ui, AccessibleRole::Slider, "Tilt Angle");
        let chip = find(&ui, AccessibleRole::Button, "45°");
        let inspect = find(&ui, AccessibleRole::Button, "Inspect This Angle");
        let check = find(
            &ui,
            AccessibleRole::Checkbox,
            "Optical Diagnostics at Hovered Pose",
        );
        let press = |element: &pleochroma_cut_ui_units::ElementHandle| {
            element.invoke_accessible_default_action();
            pump(0);
        };
        let choose = |value: &str| {
            plot.set_accessible_value(value);
            pump(0);
        };

        // 1. A press at 30, then the pointer moves on and leaves.
        press_at(&ui, on_plot(&plot, 30.0).x, on_plot(&plot, 30.0).y);
        ui.window().dispatch_event(WindowEvent::PointerMoved {
            position: on_plot(&plot, 60.0),
        });
        ui.window().dispatch_event(WindowEvent::PointerExited);
        pump(0);
        assert!(exists(&ui, "Chosen angle: 30° about the 0° axis"));
        asked.clear();

        press(&inspect);
        assert_eq!(last_of(&asked), Some((0, 30.0)), "the button");
        press(&chip);
        assert_eq!(last_of(&asked), Some((1, 30.0)), "the axis chip");
        assert!(exists(&ui, "Chosen angle: 30° about the 45° axis"));
        choose("40");
        assert_eq!(last_of(&asked), Some((1, 40.0)), "a choice");
        press(&check);
        assert_eq!(last_of(&asked), Some((1, 40.0)), "the check box");

        // Closing the inspection asks for no inspection; the small card may ask for its pose.
        press(&inspect);
        let closing = asked.take();
        assert!(closing.iter().all(|pose| *pose == (1, 40.0)), "{closing:?}");
        press(&check);
        assert_eq!(last_of(&asked), Some((1, 40.0)), "the last pose asked for");

        press(&inspect);
        choose("95");
        press(&inspect);
        let model = ui.global::<TiltModel>();
        assert_eq!(model.get_chosen_tilt().to_bits(), 90.0_f32.to_bits());
        assert_eq!(last_of(&asked), Some((1, 90.0)), "beyond the range");

        model.set_dialog_open(false);
        pump(0);
        // The query drops the closed dialog, so the next opening builds a new one.
        assert!(!exists(&ui, "Tilt Performance"));
        open_tilt_dialog(&ui);
        assert_eq!(model.get_chosen_tilt().to_bits(), 0.0_f32.to_bits());
    });
}

#[test]
fn the_inspect_button_says_why_it_is_grey() {
    on_ui_thread(|| {
        const SHOW: &str = "Show a larger picture of the stone at the chosen angle. Click the \
             chart to choose another one.";
        const WAIT: &str = "Available once the sweep of the current stone has finished.";
        let (ui, _leaked, _wheeled) = opened();
        let model = ui.global::<TiltModel>();
        for (stale, inspect, label, enabled, description) in [
            (false, false, "Inspect This Angle", true, SHOW),
            (true, false, "Inspect This Angle", false, WAIT),
            (
                true,
                true,
                "Close Inspection",
                true,
                "Close the larger picture.",
            ),
        ] {
            model.set_curves_stale(stale);
            model.set_hover_inspect(inspect);
            pump(0);
            let button = find(&ui, AccessibleRole::Button, label);
            let row = format!("{stale} {inspect}");
            assert_eq!(button.accessible_enabled(), Some(enabled), "{row}");
            assert_eq!(
                button.accessible_description().as_deref(),
                Some(description),
                "{row}"
            );
        }
    });
}

/// The status line and the picture come and go under and inside the frame, never above the chart.
#[test]
fn the_chart_stands_still_while_the_inspection_is_open() {
    on_ui_thread(|| {
        let (ui, _leaked, _wheeled) = opened();
        let chart = find_id(&ui, "PerformanceGraphDialog::chart");
        let closed = chart.absolute_position().y;
        click(&find(&ui, AccessibleRole::Button, "Inspect This Angle"));
        let open = chart.absolute_position().y;
        // The frame of 360 px and the spacing of 14 px.
        assert!((open - closed - 374.0).abs() < 0.5, "{closed} then {open}");

        let model = ui.global::<TiltModel>();
        let steps: [&dyn Fn(); 5] = [
            &|| {
                model.set_hover_pending(true);
                model.set_hover_ready(false);
            },
            &|| {
                model.set_hover_ready(true);
                model.set_hover_pending(false);
            },
            &|| model.set_hover_status("a".repeat(400).into()),
            &|| model.set_hover_status(SharedString::new()),
            &|| model.set_chosen_tilt(30.0),
        ];
        for (step, change) in steps.iter().enumerate() {
            change();
            pump(0);
            let now = chart.absolute_position().y;
            assert!((now - open).abs() < 0.01, "step {step}: {open} then {now}");
        }
    });
}

/// The frame shows the picture of the chosen pose, the old one as "Updating", or the reason why
/// there is none.
#[test]
fn the_last_picture_stays_dimmed_until_the_next_one_lands() {
    on_ui_thread(|| {
        const PICTURE: &str = "Stone at the Chosen Angle";
        const REASON: &str = "PerformanceGraphDialog::inspection_reason";
        let (ui, _leaked, _wheeled) = opened();
        let model = ui.global::<TiltModel>();
        model.set_hover_inspect(true);
        model.set_chosen_tilt(30.0);
        for (ready, pending, axis, tilt, status, picture) in [
            (true, false, 0, 30.0, "Finished", Some("")),
            (true, true, 0, 10.0, "Updating", Some("Updating")),
            (true, false, 1, 30.0, "Unavailable: x", None),
            (true, false, 0, 10.0, "Unavailable: x", None),
            (false, true, 0, 30.0, "Updating", Some("Updating")),
            (false, false, 0, 30.0, "Unavailable: x", None),
        ] {
            model.set_hover_ready(ready);
            model.set_hover_pending(pending);
            model.set_hover_axis(axis);
            model.set_hover_tilt(tilt);
            model.set_hover_status(status.into());
            pump(0);
            let row = format!("{ready} {pending} {axis} {tilt} {status}");
            assert_eq!(exists(&ui, PICTURE), picture.is_some(), "{row}");
            assert_eq!(exists_id(&ui, REASON), picture.is_none(), "{row}");
            if let Some(description) = picture {
                let image = find(&ui, AccessibleRole::Image, PICTURE);
                let said = image.accessible_description().unwrap_or_default();
                assert_eq!(said.as_str(), description, "{row}");
            } else {
                let said = find_id(&ui, REASON).accessible_label();
                assert_eq!(said.as_deref(), Some(status), "{row}");
            }
        }
    });
}

#[test]
fn the_two_dialogs_show_the_one_name() {
    on_ui_thread(|| {
        let (ui, _leaked, _wheeled) = opened();
        assert!(exists(&ui, "Tilt Performance"));
        let _ = find(&ui, AccessibleRole::Button, "Close the tilt chart");
        let close = find(&ui, AccessibleRole::Button, "Close");
        assert_eq!(
            close.accessible_description().as_deref(),
            Some("Close the tilt chart.")
        );
    });
}
