//! What the export dialog shows after one message: [`dialog_progress`] decides it and
//! [`show_dialog_progress`] writes it.

use crate::{
    ExportModel, MainWindow,
    bridge::export_thread::ExportProgress,
    gui::{picture_timeline::PictureTimeline, progress_eta::format_eta},
};
use pleochroma_render_jobs::JobStage;
use slint::ComponentHandle;
use std::time::Instant;

/// What the export dialog shows after one message.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct DialogProgress {
    /// The bar over all pictures of the export, 0 to 1.
    pub(super) bar: f32,
    /// The time left in words; empty when there is no estimate.
    pub(super) eta_text: String,
    /// What runs instead of the samples; empty while the samples are traced.
    pub(super) stage_text: String,
    /// The sample counts `(done, total)`, only when this message brought them.
    pub(super) samples: Option<(i32, i32)>,
}

/// Takes `message` into the running picture's `timeline` and answers what the dialog shows for
/// picture `current_index` of `total`.
pub(super) fn dialog_progress(
    timeline: &mut PictureTimeline,
    (current_index, total): (usize, usize),
    message: &ExportProgress,
    now: Instant,
) -> DialogProgress {
    timeline.take(now, message);
    let samples = match message {
        ExportProgress::Tracing(tick) => Some((
            tick.samples_done.cast_signed(),
            tick.samples_total.cast_signed(),
        )),
        ExportProgress::Shadow { .. }
        | ExportProgress::Diagnostics { .. }
        | ExportProgress::Note(_)
        | ExportProgress::LostLight => None,
    };
    DialogProgress {
        bar: (current_index as f32 + timeline.fraction()) / total.max(1) as f32,
        eta_text: format_eta(timeline.time_left(now)),
        stage_text: timeline.stage().map_or_else(String::new, JobStage::text),
        samples,
    }
}

/// Writes `view` into `ExportModel`.
pub(super) fn show_dialog_progress(ui: &MainWindow, view: DialogProgress) {
    let model = ui.global::<ExportModel>();
    model.set_progress(view.bar);
    model.set_eta_text(view.eta_text.into());
    model.set_stage_text(view.stage_text.into());
    if let Some((done, total)) = view.samples {
        model.set_preview_samples_done(done);
        model.set_preview_samples_total(total);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::export_thread::TracingTick;

    fn tick(fraction: f32, done: u32, total: u32) -> ExportProgress {
        ExportProgress::Tracing(TracingTick {
            fraction,
            samples_done: done,
            samples_total: total,
            preview: None,
        })
    }

    fn view(bar: f32, stage_text: &str, samples: Option<(i32, i32)>) -> DialogProgress {
        DialogProgress {
            bar,
            eta_text: String::new(),
            stage_text: stage_text.to_owned(),
            samples,
        }
    }

    #[test]
    fn the_dialog_shows_the_stage_and_keeps_the_sample_count() {
        let base = Instant::now();
        let mut timeline = PictureTimeline::default();
        assert_eq!(
            dialog_progress(
                &mut timeline,
                (0, 1),
                &ExportProgress::Shadow { fraction: 0.45 },
                base
            ),
            view(0.0, "Computing the stone shadow... 45%", None)
        );

        let mut timeline = PictureTimeline::default();
        assert_eq!(
            dialog_progress(&mut timeline, (1, 4), &tick(0.5, 5, 10), base),
            view(0.375, "", Some((5, 10)))
        );
        assert_eq!(
            dialog_progress(
                &mut timeline,
                (1, 4),
                &ExportProgress::Note("Slow.".to_owned()),
                base
            ),
            view(0.375, "", None)
        );
        assert_eq!(
            dialog_progress(
                &mut timeline,
                (1, 4),
                &ExportProgress::Diagnostics { fraction: 0.75 },
                base
            ),
            view(0.4375, "Tracing Optical Diagnostics", None)
        );

        let none_counted = dialog_progress(
            &mut PictureTimeline::default(),
            (0, 0),
            &tick(0.5, 5, 10),
            base,
        );
        assert_eq!(none_counted.bar, 0.5);
    }

    #[test]
    fn the_diagnostics_pass_keeps_the_count_of_the_finished_picture() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<ExportModel>();
            let now = Instant::now();
            let mut timeline = PictureTimeline::default();
            let rows = [
                (tick(0.5, 64, 64), 0.5, ""),
                (
                    ExportProgress::Diagnostics { fraction: 0.75 },
                    0.75,
                    "Tracing Optical Diagnostics",
                ),
                (
                    ExportProgress::Diagnostics { fraction: 1.0 },
                    1.0,
                    "Tracing Optical Diagnostics",
                ),
            ];
            for (message, bar, stage) in rows {
                let view = dialog_progress(&mut timeline, (0, 1), &message, now);
                show_dialog_progress(&ui, view);
                assert_eq!(model.get_progress(), bar);
                assert_eq!(model.get_stage_text(), stage);
                assert_eq!(model.get_preview_samples_done(), 64);
                assert_eq!(model.get_preview_samples_total(), 64);
            }
        });
    }

    #[test]
    fn the_dialog_keeps_its_sample_count_when_a_message_has_none() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<ExportModel>();
            model.set_preview_samples_done(7);
            model.set_preview_samples_total(9);

            show_dialog_progress(
                &ui,
                DialogProgress {
                    bar: 0.375,
                    eta_text: "about 2 min left".to_owned(),
                    stage_text: "Tracing Optical Diagnostics".to_owned(),
                    samples: None,
                },
            );
            assert_eq!(model.get_progress(), 0.375);
            assert_eq!(model.get_eta_text(), "about 2 min left");
            assert_eq!(model.get_stage_text(), "Tracing Optical Diagnostics");
            assert_eq!(model.get_preview_samples_done(), 7);
            assert_eq!(model.get_preview_samples_total(), 9);

            show_dialog_progress(&ui, view(0.5, "", Some((5, 10))));
            assert_eq!(model.get_progress(), 0.5);
            assert_eq!(model.get_eta_text(), "");
            assert_eq!(model.get_stage_text(), "");
            assert_eq!(model.get_preview_samples_done(), 5);
            assert_eq!(model.get_preview_samples_total(), 10);
        });
    }
}
