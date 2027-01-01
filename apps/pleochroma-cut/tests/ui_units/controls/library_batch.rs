//! The chip of a hidden library batch and the derived properties behind it.

use pleochroma_cut_ui_units::{
    AccessibleRole, BatchModel, ElementHandle, LibraryBatchChipUnit, LibraryBatchModel,
    RiBatchModel, click, exists, find, on_ui_thread, pump,
};
use slint::ComponentHandle;

/// A unit whose chip text for a running batch is "kind i/n".
fn unit() -> LibraryBatchChipUnit {
    let ui = LibraryBatchChipUnit::new().expect("the unit is built");
    ui.global::<LibraryBatchModel>()
        .on_chip_text(|kind, completed, total| format!("{kind} {completed}/{total}").into());
    ui
}

/// How many elements of `role` carry `label`.
fn count(ui: &LibraryBatchChipUnit, role: AccessibleRole, label: &str) -> usize {
    ElementHandle::find_by_accessible_label(ui, label)
        .filter(|element| element.accessible_role() == Some(role))
        .count()
}

/// Puts the preview batch in one state, 3 of 10 designs done.
fn preview(ui: &LibraryBatchChipUnit, running: bool, done: bool, visible: bool) {
    let batch = ui.global::<BatchModel>();
    batch.set_preview_batch_running(running);
    batch.set_preview_done(done);
    batch.set_preview_visible(visible);
    batch.set_preview_design_index(3);
    batch.set_preview_design_total(10);
    pump(0);
}

/// The chip is there only for a batch that runs or has finished while its dialog is closed.
#[test]
fn a_hidden_batch_shows_its_chip_and_a_shown_one_does_not() {
    on_ui_thread(|| {
        let ui = unit();
        let chip = ui.global::<LibraryBatchModel>();
        for (running, done, visible, expected) in [
            (true, false, false, true),
            (true, false, true, false),
            (false, true, false, true),
            (false, false, false, false),
        ] {
            preview(&ui, running, done, visible);
            assert_eq!(
                chip.get_chip_visible(),
                expected,
                "running {running}, done {done}, visible {visible}"
            );
        }

        preview(&ui, true, false, false);
        click(&find(&ui, AccessibleRole::Button, "preview 3/10"));
        pump(0);
        assert!(ui.global::<BatchModel>().get_preview_visible());
        assert!(!chip.get_chip_visible());
        preview(&ui, false, false, false);

        let batch = ui.global::<BatchModel>();
        batch.set_tilt_batch_running(true);
        batch.set_tilt_single(true);
        pump(0);
        assert!(!chip.get_chip_visible(), "a sweep of the open design");
        batch.set_tilt_single(false);
        batch.set_tilt_design_index(1);
        batch.set_tilt_design_total(4);
        pump(0);
        click(&find(&ui, AccessibleRole::Button, "tilt 1/4"));
        pump(0);
        assert!(batch.get_tilt_visible());
        assert!(!chip.get_chip_visible());
        batch.set_tilt_batch_running(false);
        batch.set_tilt_visible(false);

        let ri = ui.global::<RiBatchModel>();
        ri.set_running(true);
        ri.set_design_index(2);
        ri.set_design_total(5);
        pump(0);
        click(&find(&ui, AccessibleRole::Button, "ri 2/5"));
        pump(0);
        assert!(ri.get_visible());
        assert!(!chip.get_chip_visible());
    });
}

/// The chip counts a running batch and shows the heading of one that is done, so the strip and
/// the dialog say the same.
#[test]
fn a_hidden_batch_that_is_done_shows_its_heading() {
    on_ui_thread(|| {
        let ui = unit();
        let batch = ui.global::<BatchModel>();
        preview(&ui, true, false, false);
        assert!(exists(&ui, "preview 3/10"));
        batch.set_preview_heading("Preview Images: Not Computed".into());
        preview(&ui, false, true, false);
        assert!(exists(&ui, "Preview Images: Not Computed"));
        preview(&ui, false, false, false);

        batch.set_tilt_batch_running(true);
        batch.set_tilt_design_index(1);
        batch.set_tilt_design_total(4);
        pump(0);
        assert!(exists(&ui, "tilt 1/4"));
        batch.set_tilt_batch_running(false);
        batch.set_tilt_heading("Tilt Curves: Cancelled".into());
        batch.set_tilt_done(true);
        pump(0);
        assert!(exists(&ui, "Tilt Curves: Cancelled"));
        batch.set_tilt_done(false);

        let ri = ui.global::<RiBatchModel>();
        ri.set_running(true);
        ri.set_design_index(2);
        ri.set_design_total(5);
        pump(0);
        assert!(exists(&ui, "ri 2/5"));
        ri.set_running(false);
        ri.set_heading("RI Ranges: Finished".into());
        ri.set_done(true);
        pump(0);
        assert!(exists(&ui, "RI Ranges: Finished"));
    });
}

/// A narrow strip keeps the button and its name and leaves the text out.
#[test]
fn a_narrow_chip_keeps_its_name() {
    on_ui_thread(|| {
        let ui = unit();
        preview(&ui, true, false, false);
        let label = "preview 3/10";
        assert_eq!(count(&ui, AccessibleRole::Text, label), 1);
        assert_eq!(count(&ui, AccessibleRole::Button, label), 1);
        ui.set_narrow(true);
        pump(0);
        assert_eq!(count(&ui, AccessibleRole::Text, label), 0);
        assert_eq!(count(&ui, AccessibleRole::Button, label), 1);
    });
}
