//! The preview batch: one plain line for each side, the sentence of the question, and a wheel that
//! reaches nothing behind the dialog.

use crate::scrolling::turn_everywhere;
use pleochroma_cut_ui_units::{
    AccessibleRole, BatchModel, Calls, PreviewBatchDialogUnit, exists, exists_id, find, find_id,
    on_ui_thread, pump,
};
use slint::ComponentHandle as _;

use super::{preview_question, progress, running_preview};

const LOCAL_LINE: &str = "PreviewBatchDialog::local-line";
const REMOTE_LINE: &str = "PreviewBatchDialog::remote-line";

/// The label of the text `id`, or none while it is not there.
fn line(ui: &PreviewBatchDialogUnit, id: &str) -> Option<String> {
    exists_id(ui, id).then(|| {
        find_id(ui, id)
            .accessible_label()
            .map_or_default(|label| label.to_string())
    })
}

/// Stream mode, pictures in work, the most at once, the card's busy share and the line.
fn this_computer(ui: &PreviewBatchDialogUnit) {
        let model = ui.global::<BatchModel>();
        for (stream, active, total, busy, said) in [
            (
                false,
                1,
                2,
                0,
                Some("This computer: drawing 1 picture, 2 at most"),
            ),
            (
                false,
                3,
                8,
                0,
                Some("This computer: drawing 3 pictures, 8 at most"),
            ),
            (false, 0, 8, 0, Some("This computer: no picture right now")),
            (
                true,
                1,
                2,
                40,
                Some("Graphics card: 1 picture in work \u{b7} 40 % busy"),
            ),
            (
                true,
                3,
                2,
                94,
                Some("Graphics card: 3 pictures in work \u{b7} 94 % busy"),
            ),
            (
                true,
                0,
                2,
                0,
                Some("Graphics card: 0 pictures in work \u{b7} 0 % busy"),
            ),
            (false, 0, 0, 0, None),
        ] {
            model.set_preview_stream_mode(stream);
            model.set_preview_local_active(active);
            model.set_preview_local_lane_total(total);
            model.set_preview_gpu_busy_percent(busy);
            pump(0);
            let row = format!("{stream} {active} {total} {busy}");
            assert_eq!(line(ui, LOCAL_LINE).as_deref(), said, "{row}");
        }
}

/// Whether the coordinator computes, its pictures, its title or notice and the line.
fn coordinator(ui: &PreviewBatchDialogUnit) {
        let model = ui.global::<BatchModel>();
        for (remote, in_flight, title, said) in [
            (false, 2, "Oval", None),
            (true, 0, "", Some("Coordinator: Starting...")),
            (
                true,
                0,
                "Paused, next try in 2s",
                Some("Coordinator: Paused, next try in 2s"),
            ),
            (true, 1, "", Some("Coordinator: 1 picture")),
            (true, 3, "Oval", Some("Coordinator: 3 pictures \u{b7} Oval")),
        ] {
            model.set_preview_remote_active(remote);
            model.set_preview_remote_in_flight(in_flight);
            model.set_preview_remote_title(title.into());
            pump(0);
            let row = format!("{remote} {in_flight} {title:?}");
            assert_eq!(line(ui, REMOTE_LINE).as_deref(), said, "{row}");
        }
}

#[test]
fn the_preview_batch_says_what_each_side_does() {
    on_ui_thread(|| {
        let ui = running_preview();
        let model = ui.global::<BatchModel>();
        model.set_preview_design_index(4);
        model.set_preview_design_total(20);
        this_computer(&ui);
        coordinator(&ui);
    });
}

#[test]
fn each_figure_of_the_batch_stands_on_screen_once() {
    on_ui_thread(|| {
        let ui = running_preview();
        let model = ui.global::<BatchModel>();
        assert_eq!(progress(&ui, "Load of This Computer"), "3 of 8");
        assert!(!exists(&ui, "Local lanes 3 / 8"));

        model.set_preview_stream_mode(true);
        model.set_preview_gpu_busy_percent(94);
        pump(0);
        assert_eq!(progress(&ui, "Load of This Computer"), "94 percent");
        assert!(!exists(&ui, "GPU busy 94%"));

        model.set_preview_local_lane_total(0);
        pump(0);
        assert!(!exists(&ui, "Load of This Computer"));
    });
}

#[test]
fn the_question_says_that_the_batch_can_be_hidden() {
    on_ui_thread(|| {
        const SENTENCE: &str = "You can hide this window while the batch runs and keep working. \
             Cancel stops it at any time, and the pictures already made are kept.";
        let (ui, _started) = preview_question();
        assert!(exists(&ui, SENTENCE));

        let ui = running_preview();
        let _ = find(&ui, AccessibleRole::Button, "Hide");
        ui.global::<BatchModel>().set_preview_done(true);
        pump(0);
        assert!(!exists(&ui, "Hide"));
    });
}

#[test]
fn the_wheel_over_a_dialog_reaches_nothing_behind_it() {
    on_ui_thread(|| {
        let (ui, _started) = preview_question();
        let wheeled = Calls::<()>::default();
        let sink = wheeled.sink();
        ui.on_wheeled_behind(move || sink(()));
        turn_everywhere(&ui, "Generate Preview Images?", "PreviewBatchDialog::offer-scroll");
        assert_eq!(wheeled.take(), [] as [(); 0]);
    });
}
