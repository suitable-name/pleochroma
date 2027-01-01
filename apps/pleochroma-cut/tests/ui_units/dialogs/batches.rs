//! The three library batch dialogs: what a question starts, what a count looks like while it
//! runs, and what a screen reader hears of a running batch.

mod headings;
mod preview_keys;
mod preview_lines;
mod room;

use crate::holder::answer_holder;
use pleochroma_cut_ui_units::{
    AccessibleRole, BatchModel, Calls, ElementHandle, KeyboardHolder, KeyboardModel,
    PreviewBatchDialogUnit, RiBatchDialogUnit, RiBatchModel, TiltBatchDialogUnit, click, click_at,
    exists, find, focus_path, holds_focus, keyboard_is_held, keys, on_ui_thread, pump,
};
use slint::{
    ComponentHandle as _, LogicalPosition,
    platform::WindowEvent,
};

/// Whether the question offers a regeneration, the number of designs, whether "missing only" is
/// chosen, the number of missing designs, and whether the main button starts.
type Question = (bool, i32, bool, i32, bool);

/// The questions both regeneration dialogs answer the same way.
const QUESTIONS: [Question; 7] = [
    (true, -1, true, -1, false),
    (true, -1, false, -1, false),
    (true, 0, false, 0, false),
    (true, 3, false, -1, true),
    (true, 3, true, 0, false),
    (true, 3, true, 1, true),
    (false, 2, true, -1, true),
];

fn preview_question() -> (PreviewBatchDialogUnit, Calls<()>) {
    let ui = PreviewBatchDialogUnit::new().expect("the unit is built");
    let started = Calls::<()>::default();
    let sink = started.sink();
    let model = ui.global::<BatchModel>();
    model.on_preview_generate_confirmed(move || sink(()));
    model.set_preview_confirming(true);
    model.set_preview_visible(true);
    pump(0);
    (ui, started)
}

fn tilt_question() -> (TiltBatchDialogUnit, Calls<()>) {
    let ui = TiltBatchDialogUnit::new().expect("the unit is built");
    let started = Calls::<()>::default();
    let sink = started.sink();
    let model = ui.global::<BatchModel>();
    model.on_tilt_generate_confirmed(move || sink(()));
    model.set_tilt_confirming(true);
    model.set_tilt_visible(true);
    pump(0);
    (ui, started)
}

#[test]
fn nothing_starts_before_the_list_is_there() {
    on_ui_thread(|| {
        let (ui, started) = preview_question();
        let model = ui.global::<BatchModel>();
        for row @ (regenerate, count, missing_only, missing, starts) in QUESTIONS {
            model.set_preview_offer_regenerate(regenerate);
            model.set_preview_offer_count(count);
            model.set_preview_offer_missing_only(missing_only);
            model.set_preview_offer_missing_count(missing);
            pump(0);
            let button = find(&ui, AccessibleRole::Button, "Generate");
            assert_eq!(button.accessible_enabled(), Some(starts), "preview {row:?}");
            keys(&ui, "Return");
            assert_eq!(started.take().len(), usize::from(starts), "preview {row:?}");
        }

        let (ui, started) = tilt_question();
        let model = ui.global::<BatchModel>();
        for row @ (regenerate, count, missing_only, missing, starts) in QUESTIONS
            .into_iter()
            .chain([(false, -1, true, -1, false)])
        {
            model.set_tilt_offer_regenerate(regenerate);
            model.set_tilt_offer_count(count);
            model.set_tilt_offer_missing_only(missing_only);
            model.set_tilt_offer_missing_count(missing);
            pump(0);
            let button = find(&ui, AccessibleRole::Button, "Compute");
            assert_eq!(button.accessible_enabled(), Some(starts), "tilt {row:?}");
            keys(&ui, "Return");
            assert_eq!(started.take().len(), usize::from(starts), "tilt {row:?}");
        }
    });
}

#[test]
fn the_question_for_missing_curves_says_that_it_counts() {
    on_ui_thread(|| {
        let (ui, _started) = tilt_question();
        let model = ui.global::<BatchModel>();
        model.set_tilt_offer_regenerate(false);
        for (count, text) in [
            (-1, "Counting the designs without current tilt curves..."),
            (
                1,
                "1 design has no current tilt curves. Compute its full ±90° sweep now?",
            ),
            (
                7,
                "7 designs have no current tilt curves. Compute their full ±90° sweeps now?",
            ),
        ] {
            model.set_tilt_offer_count(count);
            pump(0);
            assert!(exists(&ui, text), "{text}");
        }
    });
}

/// The value of the progress indicator called `label`.
fn progress<C: slint::ComponentHandle>(ui: &C, label: &str) -> String {
    find(ui, AccessibleRole::ProgressIndicator, label)
        .accessible_value()
        .map_or_default(|value| value.to_string())
}

fn running_ri() -> RiBatchDialogUnit {
    let ui = RiBatchDialogUnit::new().expect("the unit is built");
    let model = ui.global::<RiBatchModel>();
    model.set_design_index(1);
    model.set_design_total(4);
    model.set_lanes_active(2);
    model.set_lanes_total(8);
    model.set_visible(true);
    pump(0);
    ui
}

fn running_tilt() -> TiltBatchDialogUnit {
    let ui = TiltBatchDialogUnit::new().expect("the unit is built");
    let model = ui.global::<BatchModel>();
    model.set_tilt_design_index(1);
    model.set_tilt_design_total(4);
    model.set_tilt_local_active(3);
    model.set_tilt_local_lane_total(8);
    model.set_tilt_visible(true);
    pump(0);
    ui
}

fn running_preview() -> PreviewBatchDialogUnit {
    let ui = PreviewBatchDialogUnit::new().expect("the unit is built");
    let model = ui.global::<BatchModel>();
    model.set_preview_design_index(1);
    model.set_preview_design_total(4);
    model.set_preview_local_active(3);
    model.set_preview_local_lane_total(8);
    model.set_preview_visible(true);
    pump(0);
    ui
}

#[test]
fn both_bars_of_a_running_batch_are_read_out() {
    on_ui_thread(|| {
        let ui = running_ri();
        assert_eq!(progress(&ui, "RI Ranges Completed"), "25 percent");
        assert_eq!(progress(&ui, "Busy Lanes"), "2 of 8");

        let ui = running_tilt();
        assert_eq!(progress(&ui, "Tilt Curves Completed"), "25 percent");
        assert_eq!(progress(&ui, "Busy Local Lanes"), "3 of 8");

        let ui = running_preview();
        assert_eq!(progress(&ui, "Designs Completed"), "25 percent");
        assert_eq!(progress(&ui, "Load of This Computer"), "3 of 8");
        let model = ui.global::<BatchModel>();
        model.set_preview_stream_mode(true);
        model.set_preview_gpu_busy_percent(94);
        pump(0);
        assert_eq!(progress(&ui, "Load of This Computer"), "94 percent");
    });
}

#[test]
fn a_side_that_does_not_compute_has_no_bar() {
    on_ui_thread(|| {
        let ui = running_ri();
        assert!(!exists(&ui, "Lanes 2 / 8"));
        ui.global::<RiBatchModel>().set_lanes_total(0);
        pump(0);
        assert!(!exists(&ui, "Busy Lanes"));

        let ui = running_tilt();
        assert!(!exists(&ui, "This computer: computing 3 designs, 8 at most"));
        ui.global::<BatchModel>().set_tilt_local_lane_total(0);
        pump(0);
        assert!(!exists(&ui, "Busy Local Lanes"));

        let ui = running_preview();
        assert!(!exists(&ui, "Local lanes 3 / 8"));
        ui.global::<BatchModel>().set_preview_local_lane_total(0);
        pump(0);
        assert!(!exists(&ui, "Load of This Computer"));
    });
}

/// Fails when the running batch cannot be put aside, or putting it aside stops it.
#[test]
fn a_running_ri_batch_is_hidden_and_goes_on() {
    on_ui_thread(|| {
        for way in ["Hide", "Escape"] {
            let ui = running_ri();
            let model = ui.global::<RiBatchModel>();
            let cancelled = Calls::<()>::default();
            let sink = cancelled.sink();
            model.on_cancel(move || sink(()));
            if way == "Hide" {
                click(&find(&ui, AccessibleRole::Button, "Hide"));
            } else {
                keys(&ui, "Escape");
            }
            assert!(!model.get_visible(), "{way}");
            assert!(cancelled.take().is_empty(), "{way}");
        }
        let ui = running_ri();
        ui.global::<RiBatchModel>().set_done(true);
        pump(0);
        assert!(!exists(&ui, "Hide"));
    });
}

/// What the RI ranges dialog asked the program to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RiAsked {
    Start,
    Cancel,
    Close,
}

/// Confirming, the number of designs, running and done.
type RiState = (bool, i32, bool, bool);

/// The state, the key, what it asks, and whether the dialog stays shown.
const RI_KEY_ROWS: [(RiState, &str, Option<RiAsked>, bool); 9] = [
    ((true, 5, false, false), "Return", Some(RiAsked::Start), true),
    ((true, 5, false, false), "Escape", Some(RiAsked::Cancel), true),
    ((true, 0, false, false), "Return", None, true),
    ((true, -1, false, false), "Return", None, true),
    ((true, 5, true, false), "Return", None, true),
    ((false, 5, true, false), "Return", None, true),
    ((false, 5, true, false), "Escape", None, false),
    ((false, 5, false, true), "Return", Some(RiAsked::Close), true),
    ((false, 5, false, true), "Escape", Some(RiAsked::Close), true),
];

/// The closed RI ranges unit, answering the keyboard watcher, with every call recorded.
fn ri_unit() -> (RiBatchDialogUnit, Calls<RiAsked>) {
    let ui = RiBatchDialogUnit::new().expect("the unit is built");
    answer_holder!(ui);
    let calls = Calls::<RiAsked>::default();
    let model = ui.global::<RiBatchModel>();
    let sink = calls.sink();
    model.on_start(move || sink(RiAsked::Start));
    let sink = calls.sink();
    model.on_cancel(move || sink(RiAsked::Cancel));
    let sink = calls.sink();
    model.on_close(move || sink(RiAsked::Close));
    (ui, calls)
}

fn open_ri(ui: &RiBatchDialogUnit, (confirming, count, running, done): RiState) {
    let model = ui.global::<RiBatchModel>();
    model.set_confirming(confirming);
    model.set_design_count(count);
    model.set_running(running);
    model.set_done(done);
    model.set_visible(true);
    pump(0);
}

#[test]
fn the_ri_dialog_answers_enter_and_escape_in_each_state() {
    on_ui_thread(|| {
        for (state, key, asked, visible) in RI_KEY_ROWS {
            let (ui, calls) = ri_unit();
            open_ri(&ui, state);
            keys(&ui, key);
            let expected: Vec<RiAsked> = asked.into_iter().collect();
            assert_eq!(calls.take(), expected, "{state:?}, {key}");
            let model = ui.global::<RiBatchModel>();
            assert_eq!(model.get_visible(), visible, "{state:?}, {key}");
        }
        for (state, ..) in RI_KEY_ROWS {
            let (ui, calls) = ri_unit();
            open_ri(&ui, state);
            click_at(&ui, 5.0, 5.0);
            assert!(calls.take().is_empty(), "{state:?}");
            assert!(ui.global::<RiBatchModel>().get_visible(), "{state:?}");
        }
    });
}

/// Lets a removed button leave the window and the keyboard watcher run.
fn settle_ri() {
    pump(0);
    pump(100);
    pump(100);
}

/// Presses Tab until the button called `id` has the keyboard.
fn tab_to(ui: &RiBatchDialogUnit, id: &str) {
    let wanted = format!("RiRangeBatchDialog::{id}");
    for _ in 0..10 {
        if holds_focus(ui, &wanted) {
            break;
        }
        keys(ui, "Tab");
    }
    assert!(holds_focus(ui, &wanted), "{:?}", focus_path(ui));
}

fn in_ri_dialog(ui: &RiBatchDialogUnit) -> bool {
    focus_path(ui)
        .iter()
        .any(|name| name.starts_with("RiRangeBatchDialog"))
}

#[test]
fn the_keys_work_after_a_button_of_the_ri_dialog_is_gone() {
    on_ui_thread(|| {
        let (ui, calls) = ri_unit();
        open_ri(&ui, (true, 5, false, false));
        let model = ui.global::<RiBatchModel>();

        tab_to(&ui, "compute");
        model.set_confirming(false);
        model.set_running(true);
        settle_ri();
        assert!(in_ri_dialog(&ui), "{:?}", focus_path(&ui));

        model.set_running(false);
        model.set_done(true);
        settle_ri();
        keys(&ui, "Return");
        assert_eq!(calls.take(), [RiAsked::Close]);

        model.set_done(false);
        model.set_running(true);
        settle_ri();
        tab_to(&ui, "cancel_batch");
        model.set_running(false);
        model.set_done(true);
        settle_ri();
        keys(&ui, "Escape");
        assert_eq!(calls.take(), [RiAsked::Close]);
    });
}

#[test]
fn tab_stays_in_the_ri_dialog() {
    on_ui_thread(|| {
        let (ui, _calls) = ri_unit();
        open_ri(&ui, (true, 5, false, false));
        for key in ["Tab", "Shift+Tab"] {
            for _ in 0..10 {
                keys(&ui, key);
                assert!(in_ri_dialog(&ui), "{key}: {:?}", focus_path(&ui));
            }
        }
        tab_to(&ui, "compute");
        keys(&ui, "Shift+Tab");
        assert!(
            holds_focus(&ui, "RiRangeBatchDialog::not_now"),
            "{:?}",
            focus_path(&ui)
        );
    });
}

/// What the tilt batch dialog asked the program to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Generate,
    Dismiss,
    Close,
    Cancel,
    SingleCancel,
}

/// The closed tilt batch unit, answering the keyboard watcher, with every call recorded.
fn tilt_unit() -> (TiltBatchDialogUnit, Calls<Asked>) {
    let ui = TiltBatchDialogUnit::new().expect("the unit is built");
    answer_holder!(ui);
    let calls = Calls::<Asked>::default();
    let model = ui.global::<BatchModel>();
    let sink = calls.sink();
    model.on_tilt_generate_confirmed(move || sink(Asked::Generate));
    let sink = calls.sink();
    model.on_tilt_dismiss_offer(move || sink(Asked::Dismiss));
    let sink = calls.sink();
    model.on_tilt_close(move || sink(Asked::Close));
    let sink = calls.sink();
    model.on_tilt_cancel(move || sink(Asked::Cancel));
    let sink = calls.sink();
    model.on_tilt_single_cancel(move || sink(Asked::SingleCancel));
    (ui, calls)
}

fn open_tilt(ui: &TiltBatchDialogUnit) {
    ui.global::<BatchModel>().set_tilt_visible(true);
    pump(0);
}

/// Puts the dialog's state on the model before the dialog is opened.
type Setup = fn(&BatchModel<'_>);

fn confirming(model: &BatchModel<'_>) {
    model.set_tilt_confirming(true);
    model.set_tilt_offer_count(1);
}

fn regenerating(model: &BatchModel<'_>, missing_only: bool, missing: i32, count: i32) {
    confirming(model);
    model.set_tilt_offer_regenerate(true);
    model.set_tilt_offer_missing_only(missing_only);
    model.set_tilt_offer_missing_count(missing);
    model.set_tilt_offer_count(count);
}

/// The state, what Enter asks, what Escape asks, and whether Escape leaves the dialog shown.
type KeyRow = (&'static str, Setup, Option<Asked>, Option<Asked>, bool);

/// One row for each state of the dialog.
const KEY_ROWS: [KeyRow; 8] = [
    (
        "offer",
        confirming,
        Some(Asked::Generate),
        Some(Asked::Dismiss),
        true,
    ),
    (
        "a batch already runs",
        |model| {
            regenerating(model, false, -1, 1);
            model.set_tilt_batch_running(true);
        },
        None,
        Some(Asked::Dismiss),
        true,
    ),
    (
        "nothing missing",
        |model| regenerating(model, true, 0, 1),
        None,
        Some(Asked::Dismiss),
        true,
    ),
    (
        "one missing",
        |model| regenerating(model, true, 1, 1),
        Some(Asked::Generate),
        Some(Asked::Dismiss),
        true,
    ),
    (
        "not counted yet",
        |model| regenerating(model, false, -1, -1),
        None,
        Some(Asked::Dismiss),
        true,
    ),
    (
        "running",
        |model| model.set_tilt_batch_running(true),
        None,
        None,
        false,
    ),
    (
        "running the open design",
        |model| {
            model.set_tilt_batch_running(true);
            model.set_tilt_single(true);
        },
        None,
        None,
        true,
    ),
    (
        "done",
        |model| model.set_tilt_done(true),
        Some(Asked::Close),
        Some(Asked::Close),
        true,
    ),
];

#[test]
fn the_tilt_batch_dialog_answers_keys_in_every_state() {
    on_ui_thread(|| {
        for (name, setup, enter, escape, stays) in KEY_ROWS {
            for (key, asked, visible) in [("Return", enter, true), ("Escape", escape, stays)] {
                let (ui, calls) = tilt_unit();
                setup(&ui.global::<BatchModel>());
                open_tilt(&ui);
                keys(&ui, key);
                let expected: Vec<Asked> = asked.into_iter().collect();
                assert_eq!(calls.take(), expected, "{name}, {key}");
                assert_eq!(
                    ui.global::<BatchModel>().get_tilt_visible(),
                    visible,
                    "{name}, {key}"
                );
            }
        }
    });
}

/// Lets a removed button leave the window and the keyboard watcher run.
fn settle_tilt() {
    pump(100);
    pump(100);
}

#[test]
fn the_tilt_batch_dialog_keeps_the_keyboard_when_its_step_changes() {
    on_ui_thread(|| {
        let (ui, calls) = tilt_unit();
        let weak = ui.as_weak();
        let sink = calls.sink();
        ui.global::<BatchModel>()
            .on_tilt_generate_confirmed(move || {
                sink(Asked::Generate);
                if let Some(ui) = weak.upgrade() {
                    let model = ui.global::<BatchModel>();
                    model.set_tilt_confirming(false);
                    model.set_tilt_batch_running(true);
                }
            });
        confirming(&ui.global::<BatchModel>());
        open_tilt(&ui);

        // "?", "Not Now", "Compute".
        for _ in 0..3 {
            keys(&ui, "Tab");
        }
        keys(&ui, "Space");
        settle_tilt();
        assert!(keyboard_is_held(&ui), "{:?}", focus_path(&ui));
        assert_eq!(calls.take(), [Asked::Generate]);

        // "Hide", "Cancel".
        keys(&ui, "Tab");
        keys(&ui, "Tab");
        keys(&ui, "Space");
        assert_eq!(calls.take(), [Asked::Cancel]);
        let model = ui.global::<BatchModel>();
        model.set_tilt_done(true);
        model.set_tilt_batch_running(false);
        settle_tilt();
        assert!(keyboard_is_held(&ui), "{:?}", focus_path(&ui));
        assert!(model.get_tilt_visible());
        keys(&ui, "Return");
        assert_eq!(calls.take(), [Asked::Close]);
    });
}

fn wheel_beside(ui: &TiltBatchDialogUnit) {
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(5.0, 5.0),
        delta_x: 0.0,
        delta_y: -40.0,
    });
    pump(0);
}

#[test]
fn a_click_beside_the_tilt_batch_changes_nothing() {
    on_ui_thread(|| {
        let steps: [Setup; 3] = [
            confirming,
            |model| model.set_tilt_batch_running(true),
            |model| model.set_tilt_done(true),
        ];
        for (step, setup) in steps.into_iter().enumerate() {
            let (ui, calls) = tilt_unit();
            let behind = Calls::<()>::default();
            let sink = behind.sink();
            ui.on_behind(move || sink(()));
            setup(&ui.global::<BatchModel>());
            open_tilt(&ui);
            click_at(&ui, 5.0, 5.0);
            click_at(&ui, 216.0, 300.0);
            wheel_beside(&ui);
            assert!(calls.take().is_empty(), "step {step}");
            assert!(behind.take().is_empty(), "step {step}");
            assert!(ui.global::<BatchModel>().get_tilt_visible(), "step {step}");
        }
    });
}

/// The labels of the texts the dialog shows.
fn texts(ui: &impl uiprobe::ElementRoot) -> Vec<String> {
    ui.root_element()
        .query_descendants()
        .match_accessible_role(AccessibleRole::Text)
        .find_all()
        .iter()
        .filter_map(ElementHandle::accessible_label)
        .map(|label| label.to_string())
        .collect()
}

/// No shown text uses a word the program no longer says.
fn assert_names_of_today(ui: &TiltBatchDialogUnit) {
    for text in texts(ui) {
        for old in ["catalog", "viewport", " remote", "--", "lane(s)"] {
            assert!(!text.contains(old), "{old:?} in {text:?}");
        }
        assert!(!text.starts_with("Local:"), "{text:?}");
    }
}

const SLOWER: &str = "This takes much longer than making preview images. One full sweep took \
    ~29.5 s on the 16-thread Linux reference system. Batch throughput depends on the workers. \
    When Live Compute includes the coordinator, it computes curves too. While the batch runs you can press Hide \
    and keep working: the status strip of the Design place shows the progress, and the live \
    render waits until the batch is done. Cancel stops it at any time and keeps the curves \
    already computed.";

const ALREADY_RUNNING: &str =
    "A tilt curve batch is already running. Wait for it to finish or cancel it first.";

const WHICH_DESIGNS: &str = "Which designs should get their full ±90° tilt sweep recomputed? \
    Curves a chosen design already has are replaced.";

#[test]
fn the_tilt_batch_question_says_what_happens() {
    on_ui_thread(|| {
        let one = "1 design has no current tilt curves. Compute its full ±90° sweep now?";
        let three = "3 designs have no current tilt curves. Compute their full ±90° sweeps now?";
        for (regenerate, count, running, question) in [
            (false, 1, false, one),
            (false, 3, false, three),
            (true, 3, false, WHICH_DESIGNS),
            (true, 3, true, WHICH_DESIGNS),
        ] {
            let (ui, _calls) = tilt_unit();
            let model = ui.global::<BatchModel>();
            confirming(&model);
            model.set_tilt_offer_regenerate(regenerate);
            model.set_tilt_offer_count(count);
            model.set_tilt_batch_running(running);
            open_tilt(&ui);
            for text in ["Compute Tilt Curves?", SLOWER, question] {
                assert!(exists(&ui, text), "{text}");
            }
            assert_eq!(
                exists(&ui, ALREADY_RUNNING),
                regenerate && running,
                "{regenerate} {running}"
            );
            assert_names_of_today(&ui);
        }
    });
}

/// Lanes busy and in all, whether the coordinator computes, its designs, the title, and the
/// coordinator's row.
type Workers = (i32, i32, bool, i32, &'static str, Option<&'static str>);

const WORKERS: [Workers; 7] = [
    (3, 8, false, 0, "", None),
    (1, 1, false, 0, "", None),
    (0, 8, false, 0, "", None),
    (0, 0, true, 0, "", Some("Coordinator: Starting...")),
    (
        0,
        0,
        true,
        0,
        "Waiting for a worker",
        Some("Coordinator: Waiting for a worker"),
    ),
    (0, 0, true, 1, "Oval", Some("Coordinator: 1 design \u{b7} Oval")),
    (0, 0, true, 2, "", Some("Coordinator: 2 designs")),
];

#[test]
fn the_tilt_batch_shows_each_worker_once() {
    on_ui_thread(|| {
        for row @ (busy, total, remote, in_flight, title, coordinator) in WORKERS {
            let (ui, _calls) = tilt_unit();
            let model = ui.global::<BatchModel>();
            model.set_tilt_local_active(busy);
            model.set_tilt_local_lane_total(total);
            model.set_tilt_remote_active(remote);
            model.set_tilt_remote_in_flight(in_flight);
            model.set_tilt_remote_title(title.into());
            open_tilt(&ui);
            assert_eq!(exists(&ui, "Busy Local Lanes"), total > 0, "{row:?}");
            let shown: Vec<String> = texts(&ui)
                .into_iter()
                .filter(|text| text.starts_with("Coordinator:"))
                .collect();
            let expected: Vec<&str> = coordinator.into_iter().collect();
            assert_eq!(shown, expected, "{row:?}");
            assert_names_of_today(&ui);
        }
    });
}

#[test]
fn the_tilt_batch_says_what_this_computer_does() {
    on_ui_thread(|| {
        let (ui, _calls) = tilt_unit();
        let model = ui.global::<BatchModel>();
        for (busy, total, said) in [
            (3, 8, "This computer: computing 3 designs, 8 at most"),
            (1, 1, "This computer: computing 1 design, 1 at most"),
            (0, 8, "This computer: no design right now"),
        ] {
            let text = model.invoke_lanes_text(busy, total);
            assert_eq!(text.as_str(), said);
            assert!(!text.contains("lane"), "{text}");
        }
    });
}

#[test]
fn the_hide_button_the_text_names_is_there() {
    on_ui_thread(|| {
        let running = |single: bool| {
            let (ui, calls) = tilt_unit();
            let model = ui.global::<BatchModel>();
            model.set_tilt_batch_running(true);
            model.set_tilt_single(single);
            open_tilt(&ui);
            (ui, calls)
        };
        let (ui, calls) = running(false);
        click(&find(&ui, AccessibleRole::Button, "Hide"));
        assert!(!ui.global::<BatchModel>().get_tilt_visible());
        assert_eq!(calls.take(), [] as [Asked; 0]);

        let (ui, calls) = running(false);
        click(&find(&ui, AccessibleRole::Button, "Cancel"));
        assert_eq!(calls.take(), [Asked::Cancel]);

        let (ui, calls) = running(true);
        assert!(!exists(&ui, "Hide"));
        click(&find(&ui, AccessibleRole::Button, "Cancel"));
        assert_eq!(calls.take(), [Asked::SingleCancel]);
    });
}
