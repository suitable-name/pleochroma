use super::show_rows;
use crate::{MainWindow, RenderJobRow, RenderJobsModel, gui::model_sync::RowSync};
use pleochroma_cut_ui_units::on_ui_thread;
use slint::{ComponentHandle, Model};

fn job(id: i32, state: &str) -> RenderJobRow {
    RenderJobRow {
        id,
        state_text: state.into(),
        ..RenderJobRow::default()
    }
}

#[test]
fn the_queue_keeps_the_rows_of_the_jobs_that_stay() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<RenderJobsModel>();

        let initial = show_rows(&model, vec![job(1, "Waiting"), job(2, "Waiting"), job(3, "Waiting")]);
        assert!(initial.refilled);
        let shown = model.get_rows();
        assert_eq!(shown.row_count(), 3);
        model.set_held_job(2);

        let updated = show_rows(&model, vec![job(1, "Waiting"), job(2, "Rendering"), job(3, "Waiting")]);
        assert_eq!(updated, RowSync { written: 1, inserted: 0, removed: 0, refilled: false });
        assert_eq!(model.get_held_job(), 2);
        assert_eq!(model.get_rows(), shown);

        let removed = show_rows(&model, vec![job(1, "Waiting"), job(3, "Waiting")]);
        assert_eq!(removed, RowSync { written: 0, inserted: 0, removed: 1, refilled: false });
        assert_eq!(model.get_held_job(), -1);
        assert_eq!(model.get_rows(), shown);

        model.set_held_job(3);
        let inserted = show_rows(&model, vec![job(4, "Waiting"), job(1, "Waiting"), job(3, "Waiting")]);
        assert_eq!(inserted, RowSync { written: 0, inserted: 1, removed: 0, refilled: false });
        assert_eq!(model.get_held_job(), 3);
        assert_eq!(model.get_rows(), shown);
    });
}
