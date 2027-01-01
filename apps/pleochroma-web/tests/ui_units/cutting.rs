//! Cutting Mode: the orientation under its own heading, and the line about changed steps.

use pleochroma_web_ui_units::{
    AccessibleRole, CmScheduleRow, CuttingModeModel, ElementHandle, WebCutStripUnit,
    WebStepPanelUnit, exists, find, on_ui_thread, pump, resize,
};
use slint::{ComponentHandle as _, ModelRc, VecModel};

#[test]
fn the_orientation_stands_under_its_own_heading() {
    on_ui_thread(|| {
        let ui = WebStepPanelUnit::new().expect("the unit is built");
        let model = ui.global::<CuttingModeModel>();
        model.set_meet_text("Crown Main: Meet P1".into());
        let note = "check meet here";
        let orientation = "Orient the rough so";
        for (has_note, has_orientation) in
            [(false, false), (true, false), (false, true), (true, true)]
        {
            model.set_notes_text(if has_note { note } else { "" }.into());
            model.set_orientation_text(if has_orientation { orientation } else { "" }.into());
            pump(0);
            for (label, shown) in [
                ("Note", has_note),
                (note, has_note),
                ("Orientation", has_orientation),
                (orientation, has_orientation),
            ] {
                assert_eq!(
                    exists(&ui, label),
                    shown,
                    "{label}: {has_note} {has_orientation}"
                );
            }
        }
        let tops = ["Note", note, "Orientation", orientation].map(|label| {
            find(&ui, AccessibleRole::Text, label)
                .absolute_position()
                .y
        });
        assert!(tops.is_sorted_by(|a, b| a < b), "{tops:?}");
    });
}

/// The height of the strip and, when the line about changed steps shows, its size.
fn strip(ui: &WebCutStripUnit) -> (f32, Option<(f32, f32, f32)>) {
    let line = ElementHandle::find_by_element_id(ui, "CmStrip::changed-line")
        .next()
        .map(|line| {
            let size = line.size();
            (line.absolute_position().y, size.width, size.height)
        });
    (ui.get_strip_h(), line)
}

#[test]
fn a_changed_step_is_said_in_full_at_every_width() {
    on_ui_thread(|| {
        let ui = WebCutStripUnit::new().expect("the unit is built");
        let model = ui.global::<CuttingModeModel>();
        model.set_progress_text("4 of 12 steps done".into());
        model.set_step_count(12);
        model.set_schedule(ModelRc::new(VecModel::from(vec![
            CmScheduleRow::default();
            12
        ])));
        let one = "1 step changed since you marked it";
        let two = "1 step changed\nsince you marked it";
        for width in [1000.0, 347.0] {
            resize!(ui, width, 200.0);

            model.set_changed_text("".into());
            pump(0);
            let (height, line) = strip(&ui);
            assert!((height - 28.0).abs() < 0.5, "{width}: {height}");
            assert_eq!(line, None, "{width}");
            assert!(exists(&ui, "4 of 12 steps done"));

            let heights = [one, two].map(|sentence| {
                model.set_changed_text(sentence.into());
                pump(0);
                assert!(exists(&ui, &format!("{sentence}.")), "{width}");
                assert!(exists(&ui, "4 of 12 steps done"));
                let (height, line) = strip(&ui);
                let (top, line_width, line_height) = line.expect("the line shows");
                assert!(
                    (height - (32.0 + line_height)).abs() < 0.5,
                    "{width}: {height} with a line of {line_height}"
                );
                assert!(top + line_height <= height + 0.5, "{width}: {top}");
                assert!((line_width - width).abs() < 0.5, "{width}: {line_width}");
                line_height
            });
            assert!(
                2.0f32.mul_add(-heights[0], heights[1]).abs() < 0.5,
                "{width}: {heights:?}"
            );
        }
    });
}
