//! The list of lightings of the export dialog: a press flips the tick of one row.

use super::setup_toggle_export_preset_selected_callback;
use crate::{ExportModel, LightingPresetItem, MainWindow};
use pleochroma_cut_ui_units::on_ui_thread;
use slint::{ComponentHandle as _, Model, ModelRc, VecModel};

#[test]
fn only_the_row_that_was_pressed_is_ticked() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        setup_toggle_export_preset_selected_callback(&ui);
        let model = ui.global::<ExportModel>();
        let rows: Vec<LightingPresetItem> = ["A", "B"]
            .map(|name| LightingPresetItem {
                name: name.into(),
                ..Default::default()
            })
            .into();
        model.set_fanout_presets(ModelRc::new(VecModel::from(rows)));
        for (pressed, ticks, count) in [
            (1, [false, true], 1),
            (0, [true, true], 2),
            (1, [true, false], 1),
            (-1, [true, false], 1),
            (2, [true, false], 1),
        ] {
            model.invoke_toggle_preset_selected(pressed);
            let shown: Vec<bool> = model
                .get_fanout_presets()
                .iter()
                .map(|row| row.selected)
                .collect();
            assert_eq!(shown, ticks, "{pressed}");
            assert_eq!(model.get_fanout_selected_count(), count, "{pressed}");
        }
    });
}
