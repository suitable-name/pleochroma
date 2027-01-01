//! The end of an export queue: what it lets go of and what it tells the cutter.

use super::ExportQueue;
use crate::{
    ExportModel, ExportRunModel, MainWindow,
    gui::{messages::MessageKind, show_toast},
};
use slint::ComponentHandle;
use std::path::{Path, PathBuf};

impl ExportQueue {
    /// Lets go of the scenes and maps of the pictures that will not be rendered.
    pub(super) fn let_go(&mut self) {
        self.jobs.clear();
        self.residency = super::super::preset_maps::Residency::default();
    }
}

/// The closing line of an export that was not cancelled, and its kind.
fn closing_text(
    total: usize,
    completed: &[PathBuf],
    failures: &[String],
    folder: &Path,
) -> (String, MessageKind) {
    match failures {
        [] => {
            let text = match completed {
                [only] => format!("Exported to {}", only.display()),
                _ => format!(
                    "Exported {} files to {}",
                    completed.len(),
                    folder.display()
                ),
            };
            (text, MessageKind::Success)
        }
        // One picture has no count: the reason is the whole message.
        [reason, ..] if total == 1 => (
            format!("The export failed. {reason}"),
            MessageKind::Error,
        ),
        _ => (
            format!(
                "Exported {} of {total} files. {} failed: {}",
                completed.len(),
                failures.len(),
                failures.join("; ")
            ),
            MessageKind::Error,
        ),
    }
}

/// Finalizes the queue once every job has run or the queue was cancelled: resumes the live
/// viewport, clears the preview, lets go of the scenes and maps that are left, and reports one
/// combined outcome for every file attempted, so an earlier failure is not hidden by a later
/// success.
pub(super) fn finish_export_queue(ui: &MainWindow, queue: &mut ExportQueue) {
    ui.global::<ExportModel>().set_is_exporting(false);
    drop(queue.hold.take());
    queue.let_go();
    ui.global::<ExportRunModel>().set_live_view_paused(false);
    ui.global::<ExportModel>()
        .set_preview_image(slint::Image::default());
    // No estimate makes sense once the whole queue has stopped, on every exit path
    // (finished, cancelled, or every job failed).
    ui.global::<ExportModel>()
        .set_eta_text(String::new().into());
    ui.global::<ExportModel>()
        .set_stage_text(String::new().into());

    if queue.cancelled {
        ui.global::<ExportModel>().set_has_error(false);
        ui.global::<ExportModel>()
            .set_status_message("Export cancelled.".into());
        // Run in the background, nothing on screen would say so (the finished and failed
        // outcomes below always toast).
        if !ui.global::<ExportModel>().get_is_open() {
            show_toast(ui, "Export cancelled.", MessageKind::Info);
        }
        return;
    }

    let (text, kind) = closing_text(
        queue.total,
        &queue.completed,
        &queue.failures,
        &queue.export_dir,
    );
    ui.global::<ExportModel>()
        .set_has_error(kind == MessageKind::Error);
    ui.global::<ExportModel>()
        .set_status_message(text.as_str().into());
    show_toast(ui, &text, kind);
}

#[cfg(test)]
mod tests {
    use super::super::tests::queue_of;
    use super::{closing_text, finish_export_queue};
    use crate::{ExportModel, MainWindow, gui::messages::MessageKind};
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::ComponentHandle as _;
    use std::{
        collections::VecDeque,
        path::{Path, PathBuf},
    };

    fn line(total: usize, completed: &[&str], failures: &[&str]) -> (String, MessageKind) {
        let completed: Vec<PathBuf> = completed.iter().map(PathBuf::from).collect();
        let failures: Vec<String> = failures.iter().map(|f| (*f).to_owned()).collect();
        closing_text(total, &completed, &failures, Path::new("out"))
    }

    #[test]
    fn a_failed_single_export_says_only_why() {
        assert_eq!(
            line(1, &[], &["The disk is full."]),
            (
                "The export failed. The disk is full.".to_owned(),
                MessageKind::Error
            )
        );
    }

    #[test]
    fn a_fan_out_counts_its_files_and_names_the_failed_ones() {
        let two = ["out/a.png", "out/b.png"];
        for (got, text, kind) in [
            (
                line(1, &["out/a.png"], &[]),
                "Exported to out/a.png",
                MessageKind::Success,
            ),
            (
                line(2, &two, &[]),
                "Exported 2 files to out",
                MessageKind::Success,
            ),
            (
                line(3, &two, &["Mood: no map"]),
                "Exported 2 of 3 files. 1 failed: Mood: no map",
                MessageKind::Error,
            ),
            (
                line(2, &[], &["Current View: x", "Mood: y"]),
                "Exported 0 of 2 files. 2 failed: Current View: x; Mood: y",
                MessageKind::Error,
            ),
        ] {
            assert_eq!(got, (text.to_owned(), kind));
        }
    }

    #[test]
    fn the_end_of_an_export_is_told_in_the_dialog_and_as_a_message() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            crate::gui::messages::install(&ui);
            let model = ui.global::<ExportModel>();
            let finish = |completed: &[&str], failures: &[&str], cancelled: bool| {
                let mut queue = queue_of(VecDeque::new());
                queue.total = 1;
                queue.completed = completed.iter().map(PathBuf::from).collect();
                queue.failures = failures.iter().map(|f| (*f).to_owned()).collect();
                queue.cancelled = cancelled;
                model.set_is_exporting(true);
                finish_export_queue(&ui, &mut queue);
                assert!(!model.get_is_exporting());
            };

            finish(&[], &["No room."], false);
            assert_eq!(
                model.get_status_message(),
                "The export failed. No room."
            );
            assert_eq!(ui.get_toast_message(), "The export failed. No room.");
            assert!(model.get_has_error());

            finish(&["out/a.png"], &[], false);
            assert_eq!(model.get_status_message(), "Exported to out/a.png");
            assert_eq!(ui.get_toast_message(), "Exported to out/a.png");
            assert!(!model.get_has_error());

            model.set_is_open(true);
            finish(&[], &[], true);
            assert_eq!(model.get_status_message(), "Export cancelled.");
            assert_eq!(ui.get_toast_message(), "Exported to out/a.png");
            assert!(!model.get_has_error());

            model.set_is_open(false);
            finish(&[], &[], true);
            assert_eq!(ui.get_toast_message(), "Export cancelled.");
            assert_eq!(ui.get_toast_type(), "info");
        });
    }
}
