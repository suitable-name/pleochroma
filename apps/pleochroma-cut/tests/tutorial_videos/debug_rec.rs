//! The recorder as the director uses it, with the debug log in front of its input calls.
//!
//! `DebugRec` has two modes. `Recording` is uiprobe's `Recorder`, called exactly as before (a
//! normal run). `Plain` is the [`PlainDriver`] of a debug run: the same events and mock time, no
//! frames, no ffmpeg. Every call the video code makes exists here with the recorder's own
//! signature. The input calls that move the pointer, click, scroll, type or press keys first
//! record the action in the debug log (a no-op while debug mode is off). No route needs to know
//! about the log or the mode. The calls that move the cursor or type also tell the log of a
//! design video (`series_track`, a no-op for a tutorial) where the cursor went and when, which is
//! what the camera of the vertical video follows.
//!
//! Every call that emits frames or mock time asks the [`ScreenGuard`] first: the recorder asks it
//! while it records, and the plain driver of a debug run asks it before and after each call, so a
//! lesson fails there as it fails when filmed.

use crate::{debug_driver::PlainDriver, debug_log, pacing, series_track};
use pleochroma_cut::harness_privacy::ScreenGuard;
use pleochroma_cut_test_support::{drag_path::DragPath, recording_publish::RecordingStage};
use std::time::Duration;
use uiprobe::recording::{Recorder, RecorderOptions, RecordingSummary, ease_in_out};

/// A recorder, or the plain input driver of a debug run, with pointer and key input logged.
pub struct DebugRec<'w> {
    driver: Driver<'w>,
    guard: ScreenGuard,
}

/// What takes the input.
enum Driver<'w> {
    /// A video run (boxed: the recorder is far larger than the plain driver) and the stage it
    /// writes into. The recorder stands first: it lets go of its files before the stage does.
    Recording(Box<Recorder<'w>>, RecordingStage),
    /// A debug run: no video.
    Plain(PlainDriver<'w>),
}

impl<'w> DebugRec<'w> {
    /// Wraps a started recorder that writes into `stage`, and gives it `guard` to ask.
    #[must_use]
    pub fn new(mut recorder: Recorder<'w>, stage: RecordingStage, guard: ScreenGuard) -> Self {
        recorder.set_text_source(Box::new({
            let guard = guard.clone();
            move || guard.texts()
        }));
        Self {
            driver: Driver::Recording(Box::new(recorder), stage),
            guard,
        }
    }

    /// The driver of a debug run for `window`, with the option values of the recorder it
    /// replaces (hover events, ripple time).
    #[must_use]
    pub fn for_debug_run(
        window: &'w slint::Window,
        options: &RecorderOptions,
        guard: ScreenGuard,
    ) -> Self {
        Self {
            driver: Driver::Plain(PlainDriver::new(window, options)),
            guard,
        }
    }

    /// Runs a call that emits frames or mock time, under the guard.
    fn guarded<T>(
        &mut self,
        call: impl FnOnce(&mut Driver<'w>) -> Result<T, String>,
    ) -> Result<T, String> {
        let Self { driver, guard } = self;
        if matches!(driver, Driver::Plain(_)) {
            guard.around(|| call(driver))
        } else {
            call(driver).map_err(|error| guard.explain(error))
        }
    }

    /// The video time so far (the mock time pumped, in a debug run).
    #[must_use]
    pub fn video_time(&self) -> Duration {
        match &self.driver {
            Driver::Recording(rec, _) => rec.video_time(),
            Driver::Plain(plain) => plain.video_time(),
        }
    }

    /// Ends the recording ([`Recorder::finish`]) and puts the files in place; a debug run has no
    /// summary.
    ///
    /// # Errors
    ///
    /// As [`Recorder::finish`] and [`RecordingStage::publish`], or private text on screen.
    pub fn finish(self) -> Result<Option<RecordingSummary>, String> {
        let Self { driver, guard } = self;
        match driver {
            Driver::Recording(recorder, stage) => {
                let mut summary = recorder.finish().map_err(|error| guard.explain(error))?;
                let output = stage.output().to_path_buf();
                stage.publish()?;
                summary.srt = output.with_extension("srt");
                summary.chapters = output.with_extension("chapters.txt");
                summary.output = output;
                Ok(Some(summary))
            }
            Driver::Plain(_) => guard.check().map(|()| None),
        }
    }

    /// [`Recorder::hold`].
    ///
    /// # Errors
    ///
    /// As [`Recorder::hold`].
    pub fn hold(&mut self, d: Duration) -> Result<(), String> {
        self.guarded(|driver| match driver {
            Driver::Recording(rec, _) => rec.hold(d),
            Driver::Plain(plain) => {
                plain.hold(d)?;
                // Debug mode photographs a dialog that is up once its state has settled.
                debug_log::after_hold(d);
                Ok(())
            }
        })
    }

    /// Waits in real time for `condition`, filmed as a time-lapse and then cut; a debug run
    /// only waits.
    ///
    /// # Errors
    ///
    /// As [`Recorder::wait_while_recording`].
    pub fn wait_while_recording(
        &mut self,
        timeout: Duration,
        condition: impl FnMut() -> bool,
    ) -> Result<bool, String> {
        self.guarded(|driver| match driver {
            Driver::Recording(rec, _) => rec.wait_while_recording(
                timeout,
                pacing::LAPSE_SPEED,
                pacing::LAPSE_MAX_VIDEO,
                condition,
            ),
            Driver::Plain(_) => Ok(pacing::wait_real(timeout, condition)),
        })
    }

    /// Moves the cursor along `path` in one movement; `each` runs after every move with its
    /// point.
    ///
    /// # Errors
    ///
    /// As [`Recorder::move_to`].
    pub fn drag(
        &mut self,
        path: &DragPath,
        mut each: impl FnMut((f32, f32)),
    ) -> Result<(), String> {
        debug_log::cursor_move(path.end());
        let from = self.video_time();
        let dragged = self.guarded(|driver| {
            for (duration, point) in path.moves(ease_in_out) {
                match driver {
                    Driver::Recording(rec, _) => rec.move_to(point, duration),
                    Driver::Plain(plain) => plain.move_to(point, duration),
                }?;
                each(point);
            }
            Ok(())
        });
        series_track::cursor(from, self.video_time(), path.end());
        dragged
    }

    /// [`Recorder::move_to`], logged as the end point of a cursor move over the main window.
    ///
    /// # Errors
    ///
    /// As [`Recorder::move_to`].
    pub fn move_to(&mut self, to: (f32, f32), d: Duration) -> Result<(), String> {
        debug_log::cursor_move(to);
        let from = self.video_time();
        let moved = self.guarded(|driver| match driver {
            Driver::Recording(rec, _) => rec.move_to(to, d),
            Driver::Plain(plain) => plain.move_to(to, d),
        });
        series_track::cursor(from, self.video_time(), to);
        moved
    }

    /// [`Recorder::click`]: the ripple only, nothing is pressed.
    ///
    /// # Errors
    ///
    /// As [`Recorder::click`].
    pub fn click(&mut self) -> Result<(), String> {
        self.guarded(|driver| match driver {
            Driver::Recording(rec, _) => rec.click(),
            Driver::Plain(plain) => plain.click(),
        })
    }

    /// [`Recorder::click_at`], logged as a click.
    ///
    /// # Errors
    ///
    /// As [`Recorder::click_at`].
    pub fn click_at(
        &mut self,
        window: &slint::Window,
        at_logical: (f32, f32),
        origin: (f32, f32),
    ) -> Result<(), String> {
        debug_log::pointer("click", window, at_logical, origin, "");
        let from = self.video_time();
        let clicked = self.guarded(|driver| match driver {
            Driver::Recording(rec, _) => rec.click_at(window, at_logical, origin),
            Driver::Plain(plain) => plain.click_at(window, at_logical, origin),
        });
        let at = (at_logical.0 + origin.0, at_logical.1 + origin.1);
        series_track::cursor(from, self.video_time(), at);
        clicked
    }

    /// [`Recorder::type_text`], logged as typed text.
    ///
    /// # Errors
    ///
    /// As [`Recorder::type_text`].
    pub fn type_text(
        &mut self,
        window: &slint::Window,
        text: &str,
        per_key: Duration,
    ) -> Result<(), String> {
        debug_log::text(text);
        let from = self.video_time();
        let typed = self.guarded(|driver| match driver {
            Driver::Recording(rec, _) => rec.type_text(window, text, per_key),
            Driver::Plain(plain) => plain.type_text(window, text, per_key),
        });
        series_track::typed(from, self.video_time());
        typed
    }

    /// [`Recorder::scroll_at`], logged as a wheel turn.
    ///
    /// # Errors
    ///
    /// As [`Recorder::scroll_at`].
    pub fn scroll_at(
        &mut self,
        window: &slint::Window,
        at: (f32, f32),
        delta_y: f32,
    ) -> Result<(), String> {
        debug_log::pointer("wheel", window, at, (0.0, 0.0), &format!("delta {delta_y}"));
        let from = self.video_time();
        let scrolled = self.guarded(|driver| match driver {
            Driver::Recording(rec, _) => rec.scroll_at(window, at, delta_y),
            Driver::Plain(plain) => plain.scroll_at_in(window, at, (0.0, 0.0), delta_y),
        });
        series_track::cursor(from, self.video_time(), at);
        scrolled
    }

    /// [`Recorder::scroll_at_in`], logged as a wheel turn.
    ///
    /// # Errors
    ///
    /// As [`Recorder::scroll_at_in`].
    pub fn scroll_at_in(
        &mut self,
        window: &slint::Window,
        at: (f32, f32),
        origin: (f32, f32),
        delta_y: f32,
    ) -> Result<(), String> {
        debug_log::pointer("wheel", window, at, origin, &format!("delta {delta_y}"));
        let from = self.video_time();
        let scrolled = self.guarded(|driver| match driver {
            Driver::Recording(rec, _) => rec.scroll_at_in(window, at, origin, delta_y),
            Driver::Plain(plain) => plain.scroll_at_in(window, at, origin, delta_y),
        });
        series_track::cursor(from, self.video_time(), (at.0 + origin.0, at.1 + origin.1));
        scrolled
    }

    /// [`Recorder::press_keys`], logged as a key chord.
    ///
    /// # Errors
    ///
    /// As [`Recorder::press_keys`].
    pub fn press_keys(&mut self, window: &slint::Window, chord: &str) -> Result<(), String> {
        debug_log::keys(chord);
        self.guarded(|driver| match driver {
            Driver::Recording(rec, _) => rec.press_keys(window, chord),
            Driver::Plain(_) => PlainDriver::press_keys(window, chord),
        })
    }

    /// [`Recorder::show_keys`]; a debug run draws no badge.
    pub fn show_keys(&mut self, label: &str) {
        if let Driver::Recording(rec, _) = &mut self.driver {
            rec.show_keys(label);
        }
    }

    /// [`Recorder::caption`]; a debug run has no captions.
    pub fn caption(&mut self, text: &str) {
        if let Driver::Recording(rec, _) = &mut self.driver {
            rec.caption(text);
        }
    }

    /// [`Recorder::chapter`]; a debug run has no chapters.
    pub fn chapter(&mut self, title: &str) {
        if let Driver::Recording(rec, _) = &mut self.driver {
            rec.chapter(title);
        }
    }

    /// [`Recorder::refresh`]; a debug run captures nothing.
    ///
    /// # Errors
    ///
    /// As [`Recorder::refresh`].
    pub fn refresh(&mut self) -> Result<(), String> {
        match &mut self.driver {
            Driver::Recording(rec, _) => rec.refresh(),
            Driver::Plain(_) => Ok(()),
        }
    }

    /// [`Recorder::attach_window`].
    pub fn attach_window<C: slint::ComponentHandle + 'static>(
        &mut self,
        component: &C,
        at_logical: (f32, f32),
    ) {
        match &mut self.driver {
            Driver::Recording(rec, _) => rec.attach_window(component, at_logical),
            Driver::Plain(plain) => plain.attach_window(component, at_logical),
        }
    }

    /// [`Recorder::detach_window`].
    pub fn detach_window(&mut self) {
        match &mut self.driver {
            Driver::Recording(rec, _) => rec.detach_window(),
            Driver::Plain(plain) => plain.detach_window(),
        }
    }
}
