//! The heading over the summary of each batch dialog, and hiding a running RI batch.

use super::{open_tilt, running_preview, running_ri, texts, tilt_unit};
use pleochroma_cut_ui_units::{
    AccessibleRole, BatchModel, Calls, RiBatchModel, click, exists, find, on_ui_thread, pump,
};
use slint::ComponentHandle as _;

/// Each dialog heads a running batch with its own sentence and a batch that is done with the
/// heading Rust wrote.
#[test]
fn both_batch_dialogs_draw_the_heading_they_are_given() {
    on_ui_thread(|| {
        let ui = running_preview();
        assert!(exists(&ui, "Generating previews..."));
        let model = ui.global::<BatchModel>();
        model.set_preview_heading("Preview Images: Cancelled".into());
        model.set_preview_done(true);
        pump(0);
        assert!(exists(&ui, "Preview Images: Cancelled"));
        assert!(texts(&ui).iter().all(|text| !text.contains("finished")));

        let (ui, _calls) = tilt_unit();
        let model = ui.global::<BatchModel>();
        open_tilt(&ui);
        assert!(exists(&ui, "Computing tilt curves..."));
        model.set_tilt_single(true);
        pump(0);
        assert!(exists(&ui, "Computing tilt curves for this design..."));
        model.set_tilt_heading("Tilt Curves: Cancelled".into());
        model.set_tilt_done(true);
        pump(0);
        assert!(exists(&ui, "Tilt Curves: Cancelled"));
        assert!(texts(&ui).iter().all(|text| !text.contains("finished")));
    });
}

/// The RI dialog heads a batch that is done with the heading Rust wrote, a running one can be
/// hidden, and the question promises it.
#[test]
fn the_ri_dialog_shows_the_end_and_can_be_hidden() {
    on_ui_thread(|| {
        let ui = running_ri();
        let model = ui.global::<RiBatchModel>();
        let cancelled = Calls::<()>::default();
        let sink = cancelled.sink();
        model.on_cancel(move || sink(()));
        assert!(exists(&ui, "Computing RI Ranges..."));
        drop(find(&ui, AccessibleRole::Button, "Cancel"));
        assert!(!exists(&ui, "Close"));
        click(&find(&ui, AccessibleRole::Button, "Hide"));
        assert!(!model.get_visible());
        assert_eq!(cancelled.take(), [] as [(); 0]);

        model.set_visible(true);
        model.set_done(true);
        model.set_heading("RI Ranges: Not Computed".into());
        model.set_summary("x".into());
        pump(0);
        assert!(exists(&ui, "RI Ranges: Not Computed"));
        drop(find(&ui, AccessibleRole::Button, "Close"));
        assert!(!exists(&ui, "Hide"));
        assert!(!exists(&ui, "Cancel"));

        model.set_done(false);
        model.set_confirming(true);
        model.set_design_count(3);
        pump(0);
        let shown = texts(&ui);
        let promises = shown
            .iter()
            .filter(|text| text.contains("you can hide this window and go on working"))
            .count();
        assert_eq!(promises, 1, "{shown:?}");
        assert!(shown.iter().all(|text| !text.contains("remote worker")));
    });
}
