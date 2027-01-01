//! The tilt average of the live session: starting, cancelling, delivering and showing it.

use super::{
    CompareWindow, Surface, SurfaceHandle, TiltRequest, TiltWindows, handle, push_strip, strip_of,
    with_live_on, with_session,
};
use crate::gui::{
    background::{Lost, run_in_background},
    editor::compare::metrics::{TiltReport, run_tilt},
};
use pleochroma_editor::compare_view::strip::TiltOutcome;
use slint::ComponentHandle;

/// "Tilt average": starts the tilt run of `surface`'s live session on a worker thread again,
/// after a Cancel or a failure (the first run starts by itself, [`start_shown_runs`]). Does
/// nothing unless both sides were measured and no run is going or finished.
pub(in crate::gui::editor::compare) fn start_tilt(surface: Surface) {
    let started = with_live_on(surface, |live| {
        let id = live.id;
        let ready = live.ready.as_mut()?;
        let request = ready.metrics.begin_tilt(&ready.session)?;
        Some((id, request, strip_of(&ready.metrics)))
    });
    let Some((handle, Some((id, request, strip)))) = started else {
        return;
    };
    handle.with_model(|model| push_strip(&model, &strip));
    spawn_tilt_run(id, request);
}

/// Spawns the thread of session `id`'s tilt `request`, already begun in its metrics. Its end
/// lands through [`land_tilt`], on the main window because the comparison's may close; a thread
/// that would not start lands there too.
pub(super) fn spawn_tilt_run(id: u64, request: TiltRequest) {
    let Some(SurfaceHandle::Embedded(ui)) = handle(Surface::Embedded) else {
        return;
    };
    let run = request.run;
    run_in_background(
        "compare-tilt",
        &ui,
        move || run_tilt(id, &request, post_tilt),
        move |_ui, answer| land_tilt(id, run, answer),
    );
}

/// The end of tilt run `run` of session `id`: the strip shows it when the run is still the
/// running one.
pub(super) fn land_tilt(id: u64, run: u64, answer: Result<TiltOutcome, Lost>) {
    let shown = with_session(id, |live| {
        let ready = live.ready.as_mut()?;
        let taken = match answer {
            Ok(outcome) => ready.metrics.tilt_finished(run, &outcome),
            Err(lost @ Lost::NotStarted(..)) => ready.metrics.tilt_failed_to_start(
                run,
                lost.sentence("The tilt average could not start"),
            ),
            Err(_) => ready.metrics.tilt_finished(run, &TiltOutcome::Stopped),
        };
        taken.then(|| strip_of(&ready.metrics))
    });
    if let Some((handle, Some(strip))) = shown {
        handle.with_model(|model| push_strip(&model, &strip));
    }
}

/// "Cancel" on the running tilt average of `surface`'s live session: the thread stops and
/// its late reports are ignored.
pub(in crate::gui::editor::compare) fn cancel_tilt(surface: Surface) {
    let cancelled = with_live_on(surface, |live| {
        let ready = live.ready.as_mut()?;
        ready
            .metrics
            .cancel_tilt()
            .then(|| strip_of(&ready.metrics))
    });
    if let Some((handle, Some(strip))) = cancelled {
        handle.with_model(|model| push_strip(&model, &strip));
    }
}

/// Shows the live sessions' tilt rows again after the Tilt Average Range changed: each strip is
/// built from the kept profiles with the range now in force, so nothing is traced. Does nothing
/// on a surface without a finished tilt average on screen.
pub(in crate::gui::editor::compare) fn represent_tilt() {
    for surface in Surface::ALL {
        let shown = with_live_on(surface, |live| {
            let ready = live.ready.as_ref()?;
            let strip = strip_of(&ready.metrics);
            strip.tilt_done.then_some(strip)
        });
        if let Some((handle, Some(strip))) = shown {
            handle.with_model(|model| push_strip(&model, &strip));
        }
    }
}

/// Makes the pop-out window's `TiltWindows` words follow the Tilt Average Range preference.
/// Called once, when the window is created; the words are set at once and on every change.
pub(in crate::gui::editor::compare) fn bind_tilt_range(window: &CompareWindow) {
    let weak = window.as_weak();
    crate::gui::preferences::register_tilt_range_sink(move |degrees| {
        let Some(window) = weak.upgrade() else {
            return false;
        };
        crate::gui::preferences::set_tilt_words(&window.global::<TiltWindows>(), degrees);
        true
    });
}

/// Hands a tilt thread's progress to the UI thread -- the `post` every tilt thread is
/// spawned with. Fails silently only once the event loop has already quit.
fn post_tilt(report: TiltReport) {
    let _ = slint::invoke_from_event_loop(move || deliver_tilt(report));
}

/// Moves the progress bar iff the report belongs to the live session's running tilt run -- a
/// cancelled run's or a replaced session's late reports change nothing.
fn deliver_tilt(report: TiltReport) {
    let TiltReport {
        session_id,
        run,
        done,
    } = report;
    let moved = with_session(session_id, |live| {
        let ready = live.ready.as_mut()?;
        ready
            .metrics
            .tilt_progress(run, done)
            .then(|| ready.metrics.progress_fraction())
    });
    if let Some((handle, Some(fraction))) = moved {
        handle.with_model(|model| model.set_tilt_progress(fraction));
    }
}
