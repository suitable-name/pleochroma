//! The "is an export running?" check for the Rust side, the header indicator's wording and the
//! close guard's sentence for an export started from a dialog.
//!
//! Three things can export: the still-image export and the tilt video export (both started
//! from a dialog, the "direct" exports), and a render-queue job. Only one runs at a time. The
//! still-image export counts from its preparation on.
//! The Slint side derives the same answer for the controls it disables (`ExportRunModel.running`,
//! `ui/models/export_run.slint`). [`ExportActivity`] is the Rust mirror over the same three
//! flags, used by every start guard. The progress stays on `ExportModel` and
//! `TiltVideoExportModel`, which outlive their popups, so closing a popup loses nothing.

use crate::{
    ExportModel, ExportRunModel, MainWindow, RenderJobsModel, TiltVideoExportModel,
    gui::window_close::Risk,
};
use slint::ComponentHandle;
use std::{
    sync::{Condvar, Mutex, PoisonError},
    time::Duration,
};

/// Counts the threads that write an export.
struct Writers {
    count: Mutex<usize>,
    none_left: Condvar,
}

impl Writers {
    const fn new() -> Self {
        Self {
            count: Mutex::new(0),
            none_left: Condvar::new(),
        }
    }

    /// Counts one more writer until the answer is dropped.
    fn enter(&'static self) -> Writing {
        *self.count.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Writing(self)
    }

    /// Waits until there is no writer, at most `limit`; false when one is left.
    fn wait(&self, limit: Duration) -> bool {
        let left = self
            .none_left
            .wait_timeout_while(
                self.count.lock().unwrap_or_else(PoisonError::into_inner),
                limit,
                |writing| *writing > 0,
            )
            .map_or_else(
                |poisoned| *poisoned.into_inner().0,
                |(writing, _)| *writing,
            );
        left == 0
    }
}

/// Held by a thread that writes an export. The end of the program waits for it.
pub(in crate::gui) struct Writing(&'static Writers);

impl Drop for Writing {
    fn drop(&mut self) {
        *self
            .0
            .count
            .lock()
            .unwrap_or_else(PoisonError::into_inner) -= 1;
        self.0.none_left.notify_all();
    }
}

/// The export threads of the program. They outlive the windows.
static WRITERS: Writers = Writers::new();

/// Says that the calling thread writes an export until the answer is dropped.
#[must_use]
pub(in crate::gui) fn writing() -> Writing {
    WRITERS.enter()
}

/// Waits until no export writes any more, at most `limit`; false when one still does.
pub(in crate::gui) fn wait_for_writers(limit: Duration) -> bool {
    WRITERS.wait(limit)
}

/// The refusal of a start while an export runs, as a message and as the reason of the start
/// buttons.
pub const BUSY_MESSAGE: &str = "An export is running -- wait for it or cancel it.";

/// Which exports run right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportActivity {
    /// The still-image export.
    pub still: bool,
    /// The tilt video export.
    pub video: bool,
    /// A render-queue job.
    pub queue_job: bool,
}

impl ExportActivity {
    /// Reads the three flags off the window's globals.
    pub(crate) fn read(ui: &MainWindow) -> Self {
        Self {
            still: ui.global::<ExportModel>().get_still_active(),
            video: ui.global::<TiltVideoExportModel>().get_is_exporting(),
            queue_job: ui.global::<RenderJobsModel>().get_job_running(),
        }
    }

    /// Any export at all: nothing else may start.
    pub(crate) const fn running(self) -> bool {
        self.still || self.video || self.queue_job
    }

    /// An export started from a dialog: the queue may not start a job.
    pub(crate) const fn direct(self) -> bool {
        self.still || self.video
    }
}

/// `Some(BUSY_MESSAGE)` while any export runs, else `None`: what every start guard asks.
pub fn busy_refusal(ui: &MainWindow) -> Option<&'static str> {
    ExportActivity::read(ui).running().then_some(BUSY_MESSAGE)
}

/// The header indicator's text for a tilt video: `done` of `total` frames finished, `eta` the
/// estimator's sentence (empty while there is no estimate). The frame shown is the one being
/// rendered. With `encoding` the frames are done and the video is being joined, whatever the
/// counts say.
pub fn video_indicator_text(done: i32, total: i32, eta: &str, encoding: bool) -> String {
    let mut text = if encoding {
        "Exporting video -- encoding".to_string()
    } else if total > 0 {
        let shown = (done.max(0) + 1).min(total);
        format!("Exporting video -- frame {shown} of {total}")
    } else {
        "Exporting video".to_string()
    };
    push_eta(&mut text, eta);
    text
}

/// The header indicator's text for a still export: `progress` is `0..=1` over the whole
/// export; with `preset_total` above one the picture being made is named too.
pub fn still_indicator_text(
    progress: f32,
    preset_index: i32,
    preset_total: i32,
    eta: &str,
) -> String {
    let percent = pleochroma::cast::f32_to_i32((progress.clamp(0.0, 1.0) * 100.0).round());
    let mut text = if preset_total > 1 {
        let shown = (preset_index.max(0) + 1).min(preset_total);
        format!("Exporting image {shown} of {preset_total} -- {percent}%")
    } else {
        format!("Exporting image -- {percent}%")
    };
    push_eta(&mut text, eta);
    text
}

fn push_eta(text: &mut String, eta: &str) {
    if !eta.is_empty() {
        text.push_str(" \u{b7} ");
        text.push_str(eta);
    }
}

/// What the close guard says while a still-image export runs.
const STILL_AT_RISK: &str = "An image export is running. Closing now stops it, and the pictures \
                             it has not written yet are lost.";

/// What the close guard says while a tilt video export runs.
const VIDEO_AT_RISK: &str = "A tilt video export is running. Closing now stops it and makes no \
                             video; frames it has written may stay in its folder.";

/// The close guard's entries while an export started from a dialog runs, else none.
pub fn work_at_risk_text(activity: ExportActivity) -> Vec<Risk> {
    [
        (activity.still, STILL_AT_RISK),
        (activity.video, VIDEO_AT_RISK),
    ]
    .into_iter()
    .filter(|&(runs, _)| runs)
    .map(|(_, sentence)| Risk::Running(sentence.to_owned()))
    .collect()
}

/// [`work_at_risk_text`] for the window as it is now.
pub fn work_at_risk(ui: &MainWindow) -> Vec<Risk> {
    work_at_risk_text(ExportActivity::read(ui))
}

/// Sets the sentence of the start buttons and answers the two text callbacks of
/// `ExportRunModel`.
pub(super) fn setup_export_run_callbacks(ui: &MainWindow) {
    let model = ui.global::<ExportRunModel>();
    model.set_busy_hint(BUSY_MESSAGE.into());
    model.on_video_text(|done, total, eta, encoding| {
        video_indicator_text(done, total, &eta, encoding).into()
    });
    model.on_still_text(|progress, index, total, eta| {
        still_indicator_text(progress, index, total, &eta).into()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_test_support::markdown::Page;

    const fn activity(still: bool, video: bool, queue_job: bool) -> ExportActivity {
        ExportActivity {
            still,
            video,
            queue_job,
        }
    }

    #[test]
    fn an_export_is_running_when_any_of_the_three_is() {
        assert!(!activity(false, false, false).running());
        assert!(activity(true, false, false).running());
        assert!(activity(false, true, false).running());
        assert!(activity(false, false, true).running());
        assert!(activity(true, true, true).running());
        let limits = Page::topic("12-troubleshooting-and-limitations");
        assert!(limits.contains("Only one export runs at a time"));
        let jobs = Page::topic("23-render-jobs");
        assert!(jobs.contains("One export runs at a time in a window"));
    }

    #[test]
    fn only_a_dialog_export_is_direct() {
        assert!(!activity(false, false, true).direct());
        assert!(activity(true, false, false).direct());
        assert!(activity(false, true, true).direct());
        assert!(!activity(false, false, false).direct());
    }

    #[test]
    fn the_end_of_the_program_waits_for_a_writer_and_only_so_long() {
        let test: &'static Writers = Box::leak(Box::new(Writers::new()));
        assert!(test.wait(Duration::ZERO));
        let first = test.enter();
        let second = test.enter();
        assert!(!test.wait(Duration::ZERO));
        drop(first);
        assert!(!test.wait(Duration::ZERO));
        let (send, receive) = std::sync::mpsc::channel::<()>();
        let holder = std::thread::spawn(move || {
            receive.recv().expect("the message");
            drop(second);
        });
        send.send(()).expect("the holder listens");
        assert!(test.wait(Duration::from_secs(60)));
        holder.join().expect("the holder ends");
        assert!(test.wait(Duration::ZERO));

        // A writer of a thread that panics counts down too.
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _writing = test.enter();
            panic!("x");
        }));
        assert!(panicked.is_err());
        assert!(test.wait(Duration::ZERO));
    }

    #[test]
    fn the_video_text_names_the_frame_and_the_estimate() {
        assert_eq!(
            video_indicator_text(36, 181, "about 2 min left", false),
            "Exporting video -- frame 37 of 181 \u{b7} about 2 min left"
        );
        assert_eq!(
            video_indicator_text(0, 181, "", false),
            "Exporting video -- frame 1 of 181"
        );
        // Every frame is done and the encode is not told yet: never "182 of 181".
        assert_eq!(
            video_indicator_text(181, 181, "", false),
            "Exporting video -- frame 181 of 181"
        );
        assert_eq!(video_indicator_text(0, 0, "", false), "Exporting video");
        for (done, total, eta, expected) in [
            (181, 181, "", "Exporting video -- encoding"),
            (
                181,
                181,
                "about 1 min left",
                "Exporting video -- encoding \u{b7} about 1 min left",
            ),
            (0, 0, "", "Exporting video -- encoding"),
        ] {
            assert_eq!(video_indicator_text(done, total, eta, true), expected);
        }
    }

    #[test]
    fn the_still_text_gives_the_percentage_and_the_picture_of_a_fan_out() {
        assert_eq!(
            still_indicator_text(0.424, 0, 1, ""),
            "Exporting image -- 42%"
        );
        assert_eq!(
            still_indicator_text(0.5, 1, 5, "about 40 s left"),
            "Exporting image 2 of 5 -- 50% \u{b7} about 40 s left"
        );
        assert_eq!(
            still_indicator_text(7.0, 0, 1, ""),
            "Exporting image -- 100%"
        );
        assert_eq!(
            still_indicator_text(-1.0, 0, 1, ""),
            "Exporting image -- 0%"
        );
    }

    #[test]
    fn a_still_export_counts_from_its_preparation_on() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<ExportModel>();
            let cancels = std::rc::Rc::new(std::cell::Cell::new(0_u32));
            let seen = std::rc::Rc::clone(&cancels);
            model.on_cancel_export(move || seen.set(seen.get() + 1));
            for (exporting, preparing, active, locked) in [
                (false, 0, false, false),
                (false, 1, true, true),
                (false, 2, false, true),
                (true, 0, true, true),
            ] {
                model.set_is_exporting(exporting);
                model.set_preparing(preparing);
                let run = ui.global::<ExportRunModel>();
                assert_eq!(model.get_still_active(), active, "{exporting} {preparing}");
                assert_eq!(run.get_direct_running(), active, "{exporting} {preparing}");
                assert_eq!(ExportActivity::read(&ui).still, active);
                assert_eq!(model.get_settings_locked(), locked);
            }
            for (preparing, expected) in [(1, 1), (2, 1)] {
                model.set_is_exporting(false);
                model.set_preparing(preparing);
                ui.global::<ExportRunModel>().invoke_cancel_direct();
                assert_eq!(cancels.get(), expected, "{preparing}");
            }
        });
    }

    /// The two text callbacks answer with their own indicator functions, arguments in order.
    #[test]
    fn the_header_asks_the_indicator_functions() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            setup_export_run_callbacks(&ui);
            let model = ui.global::<ExportRunModel>();
            assert_eq!(
                model.invoke_video_text(36, 181, "about 2 min left".into(), false),
                "Exporting video -- frame 37 of 181 \u{b7} about 2 min left"
            );
            assert_eq!(
                model.invoke_video_text(181, 181, "".into(), true),
                "Exporting video -- encoding"
            );
            assert_eq!(
                model.invoke_still_text(0.5, 1, 5, "".into()),
                "Exporting image 2 of 5 -- 50%"
            );
        });
    }

    #[test]
    fn the_start_buttons_get_the_sentence_of_the_refusal() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<ExportRunModel>();
            assert_eq!(model.get_busy_hint(), "");
            setup_export_run_callbacks(&ui);
            assert_eq!(model.get_busy_hint(), BUSY_MESSAGE);
            assert_eq!(busy_refusal(&ui), None);
            ui.global::<ExportModel>().set_is_exporting(true);
            assert_eq!(model.get_busy_hint(), BUSY_MESSAGE);
            assert_eq!(busy_refusal(&ui), Some(BUSY_MESSAGE));
            ui.global::<ExportModel>().set_is_exporting(false);
            assert_eq!(model.get_busy_hint(), BUSY_MESSAGE);
            assert_eq!(busy_refusal(&ui), None);
        });
    }

    #[test]
    fn the_close_guard_names_the_export_that_would_stop() {
        let still = Risk::Running(STILL_AT_RISK.to_owned());
        let tilt = Risk::Running(VIDEO_AT_RISK.to_owned());
        assert!(STILL_AT_RISK.starts_with("An image export is running."));
        assert_eq!(
            VIDEO_AT_RISK,
            "A tilt video export is running. Closing now stops it and makes no video; frames it \
             has written may stay in its folder."
        );
        assert_eq!(
            work_at_risk_text(activity(false, false, false)),
            [] as [Risk; 0]
        );
        // A queue job has its own sentence (`render_jobs::work_at_risk`).
        assert_eq!(
            work_at_risk_text(activity(false, false, true)),
            [] as [Risk; 0]
        );
        assert_eq!(
            work_at_risk_text(activity(true, false, false)),
            std::slice::from_ref(&still)
        );
        assert_eq!(
            work_at_risk_text(activity(false, true, false)),
            std::slice::from_ref(&tilt)
        );
        assert_eq!(
            work_at_risk_text(activity(true, true, false)),
            [still, tilt]
        );
        let both: Vec<String> = work_at_risk_text(activity(true, true, false))
            .into_iter()
            .filter_map(|risk| match risk {
                Risk::Running(sentence) => Some(sentence),
                Risk::Unsaved(_) => None,
            })
            .collect();
        assert_eq!(both.join(" "), format!("{STILL_AT_RISK} {VIDEO_AT_RISK}"));
    }
}
