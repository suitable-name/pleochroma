//! Closing the export dialog drops the result it showed and keeps its values.

use super::setup_dialog_closed_callback;
use crate::{ExportModel, MainWindow, settings::SettingsPersister};
use pleochroma_cut_ui_units::on_ui_thread;
use slint::ComponentHandle as _;
use std::sync::Arc;

#[test]
fn a_result_is_dropped_when_the_dialog_closes_and_nothing_runs() {
    const RESULT: &str = "Exported to A.png";
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let folder = tempfile::tempdir().expect("temp dir");
        let (store, _) = SettingsPersister::load(folder.path().join("settings.toml"))
            .expect("the settings load");
        let store = Arc::new(store);
        setup_dialog_closed_callback(&ui, &store);
        let model = ui.global::<ExportModel>();
        for (is_exporting, preparing, status, has_error) in [
            (false, 0, "", false),
            (true, 0, RESULT, true),
            (false, 1, RESULT, true),
            (false, 2, RESULT, true),
        ] {
            model.set_is_exporting(is_exporting);
            model.set_preparing(preparing);
            model.set_status_message(RESULT.into());
            model.set_has_error(true);
            model.invoke_dialog_closed();
            assert_eq!(
                model.get_status_message().as_str(),
                status,
                "{is_exporting} {preparing}"
            );
            assert_eq!(model.get_has_error(), has_error, "{is_exporting} {preparing}");
        }
        model.set_custom_width(1234);
        model.invoke_dialog_closed();
        assert_eq!(store.snapshot().settings.output.still.custom_width, 1234);
    });
}
