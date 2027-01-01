//! Progressive live worker; preview lifetimes never enter the final sample epoch.
//!
//! [`spawn_render_thread`] starts the thread; [`state::LiveLoop`] holds everything it keeps
//! between iterations and [`step`] runs one iteration as named steps:
//!
//! 1. [`frame`]: the snapshot of the context, the Stone Shadow, the Tray Reflection and the
//!    remote hand-off.
//! 2. [`view`]: the phase, the accumulation reset and the sync of the still-view accelerators.
//! 3. [`notes`]: the refusal and the notes the viewport shows.
//! 4. [`step`]: suspension, the metrics request and the claim of local samples.
//! 5. [`pass`]: the frame a pass traces and the pass itself.
//! 6. [`present`]: the display cycle and the pacing.
//!
//! A pass that cannot run ends in [`park`] instead of [`present`].
//!
//! A step returns [`Flow`]: `Break(Skip)` is the early `continue` of the original loop (the step
//! has waited or has nothing to do), `Break(Stop)` ends the thread.
//!
//! The thread is supervised ([`supervise`]): each iteration runs guarded, and a panic is told on
//! the refusal line and replaces the loop by a new one, which waits for an edit before it tries
//! again. When even that fails, the line says to restart the program.

#[cfg(test)]
mod delivery_tests;
#[cfg(test)]
mod fault_tests;
mod frame;
#[cfg(test)]
mod ground_tests;
#[cfg(test)]
mod handoff_tests;
#[cfg(test)]
mod idle_tests;
#[cfg(test)]
mod material_memo_tests;
mod notes;
#[cfg(test)]
mod notice_tests;
mod park;
#[cfg(test)]
mod park_tests;
mod pass;
mod present;
mod retreat;
#[cfg(test)]
mod shadow_reset_tests;
#[cfg(test)]
mod sky_tests;
#[cfg(all(test, feature = "gpu", feature = "render-bench"))]
mod sky_capture_tests;
mod state;
mod step;
mod supervise;
#[cfg(test)]
mod supervise_tests;
#[cfg(test)]
mod test_support;
mod ui;
mod view;

use super::{
    RenderContext,
    display_thread::spawn_display_thread,
    frame_helpers::{ProgressAfterStop, push_trace_stopped},
    metrics_worker::ViewFigures,
    trace_state::TraceActivitySink,
};
use crate::gui::thread_start::start_view_worker;
use slint::Weak;
use state::LiveLoop;
use std::{
    ops::ControlFlow,
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
};
use ui::UiSink;

/// Why an iteration ends early.
enum Exit {
    /// The rest of this iteration has nothing to do: start the next one.
    Skip,
    /// The loop was told to stop: end the thread.
    Stop,
    /// The pass cannot run: wait for something to change (see [`park`]).
    Park,
}

/// The result of a step: carry on with its value, or leave the iteration early.
type Flow<T = ()> = ControlFlow<Exit, T>;

/// Leaves the iteration early.
const fn skip<T>() -> Flow<T> {
    ControlFlow::Break(Exit::Skip)
}

/// Leaves the iteration to wait, because its pass cannot run.
const fn cannot_run<T>() -> Flow<T> {
    ControlFlow::Break(Exit::Park)
}

/// Spawns the live render thread. It runs until `running` is cleared.
///
/// # Errors
///
/// The system refused the thread.
pub fn spawn_render_thread<T, F, M, S, R, N>(
    ui_weak: Weak<T>,
    ctx: Arc<Mutex<RenderContext>>,
    update_image: F,
    update_metrics: M,
    update_gpu_status: S,
    update_trace_refusal: R,
    update_trace_note: N,
) -> std::io::Result<()>
where
    // `TraceActivitySink` lets this function stay generic over `T`.
    T: TraceActivitySink + 'static,
    F: Fn(&T, slint::SharedPixelBuffer<slint::Rgba8Pixel>, u64) + Send + 'static + Clone,
    M: Fn(&T, ViewFigures) + Send + 'static + Clone,
    // Callback to push GPU status messages to the UI. `slint::SharedString` must
    // outlive the `upgrade_in_event_loop` closure.
    S: Fn(&T, slint::SharedString) + Send + 'static + Clone,
    // Pushes why there is no picture ('' when there is one) to `ViewportModel.trace_refusal`;
    // `LiveLoop::publish_refusal` composes it.
    R: Fn(&T, slint::SharedString) + Send + 'static + Clone,
    // Pushes the note of a valid picture ('' for none) to `ViewportModel.trace_note`;
    // `LiveLoop::publish_notes` composes it.
    N: Fn(&T, slint::SharedString) + Send + 'static + Clone,
{
    // Both paths to the window share the clones of one `update_metrics`, so a receiver that
    // drops older results (`newest_only`) gates them together.
    start_view_worker("render", move || {
        let view_closed = Arc::clone(&RenderContext::lock_for_loop(&ctx).view_closed);
        let update_metrics = move |ui: &T, figures| {
            if !view_closed.load(Ordering::Acquire) {
                update_metrics(ui, figures);
            }
        };
        // The loop keeps copies of `ui_weak`/`update_metrics` for the metrics-only push on the
        // suspended path, which bypasses the display thread so invisible tabs don't pay for
        // denoise+tonemap cycles. Each display thread gets clones too, because a loop that is
        // built anew after a panic starts a new one.
        // For the last word, should the loop be beyond rebuilding.
        let gave_up_ui = ui_weak.clone();
        let gave_up_refusal = update_trace_refusal.clone();
        let ui = UiSink {
            ui_weak: ui_weak.clone(),
            update_metrics: update_metrics.clone(),
            update_gpu_status,
            update_trace_refusal,
            update_trace_note,
        };
        let wake = Arc::clone(&RenderContext::lock(&ctx).wake);
        let spawn_display = move || {
            spawn_display_thread(
                ui_weak.clone(),
                update_image.clone(),
                update_metrics.clone(),
                Arc::clone(&wake),
            )
        };
        supervise::run(
            || LiveLoop::new(ctx, Rc::new(ui), &spawn_display),
            &spawn_display,
            |text| {
                let _ = gave_up_ui
                    .upgrade_in_event_loop(move |ui| gave_up_refusal(&ui, text.into()));
                push_trace_stopped(&gave_up_ui, ProgressAfterStop::Clear);
            },
        );
    })?;
    Ok(())
}
