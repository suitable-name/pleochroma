//! View changes of a surface's live session: size, renderer, layout, pose and drag, and when a
//! traced pair is started for them.
//!
//! What the traced debounce and the mouse button decide is in [`trace_if_due`] and
//! [`hold_drag`], which take the session alone, so a test drives them without a window.

use super::{
    LiveSession, Surface, TRACED_DEBOUNCE, current_status, frames::overlay_layout_showing,
    with_live_on,
};
use crate::{
    bridge::preview_render::thumbnail_backdrop,
    gui::{
        editor::compare::render::ViewRequest, solid_preview::preview_state::CameraPose,
        thread_start::refusal_sentence,
    },
};
use pleochroma::render_setup::Backdrop;
use pleochroma_editor::compare_view::session::{self as shared, Renderer, TracedProgress};
use slint::TimerMode;
use std::{io, sync::atomic::Ordering, time::Duration};

/// What the expiry of the traced debounce did with the live session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TraceDue {
    /// The layout switched and its slot size has not arrived: look again shortly.
    WaitForLayout,
    /// The current view was handed to the traced worker.
    Submitted,
    /// The traced worker could not be started; the session keeps why, and the wait stays.
    Refused,
    /// Nothing to trace: the solid view, a held drag or a session still solving.
    Nothing,
}

/// The status line of a view whose picture thread could not be started.
fn drawing_refused(error: &io::Error) -> String {
    let mut text = refusal_sentence("The pictures could not be drawn", error);
    text.push_str(" Change the view to try again.");
    text
}

/// Records the image slot's new size on `surface`'s live session and ends the wait of a layout
/// switch. `true` only when the session is on that surface and the size differs, so there is
/// something to draw.
pub(in crate::gui::editor::compare) fn set_size(surface: Surface, size_px: (u32, u32)) -> bool {
    with_live_on(surface, |live| {
        let differs = live.size_px != size_px;
        live.size_px = size_px;
        live.size_settling = false;
        live.settle_polls = 0;
        differs
    })
    .is_some_and(|(_, differs)| differs)
}

/// Switches `surface`'s live session to `renderer`; `false` when the session is not
/// on that surface.
pub(in crate::gui::editor::compare) fn set_renderer(surface: Surface, renderer: Renderer) -> bool {
    with_live_on(surface, |live| live.renderer = renderer).is_some()
}

/// The layout (side by side, split, overlay) of `surface` changed. `renderer` is what the
/// UI shows as selected (`CompareModel.renderer_index`), the single source of truth: the
/// live session adopts it, so the highlighted renderer is the one that renders. The slot
/// size is about to change with the layout, so a trace waits for that push instead of
/// tracing at the old size. `false` when the session is not on that surface.
pub(in crate::gui::editor::compare) fn layout_switched(
    surface: Surface,
    renderer: Renderer,
) -> bool {
    with_live_on(surface, |live| {
        live.renderer = renderer;
        live.size_settling = true;
        live.settle_polls = 0;
    })
    .is_some()
}

/// Starts a new view generation on `surface`: the solid pair right away, and -- in Traced
/// mode -- the traced pair after `traced_delay` of no further view change (and never
/// while a drag is held).
pub(in crate::gui::editor::compare) fn request_frames(surface: Surface, traced_delay: Duration) {
    // Read outside `with_live_on` (it needs the surface handle); a layout switch calls
    // here again (`mode_changed`), so entering Overlay always issues a request that
    // carries the demand.
    let overlay_wanted = overlay_layout_showing(surface);
    // The theme at request time (UI thread): the solid worker draws in that palette.
    let high_contrast = crate::gui::preferences::high_contrast_enabled();
    let backdrop = thumbnail_backdrop();
    let status = with_live_on(surface, |live| {
        let size = live.size_px;
        let renderer = live.renderer;
        // A session without any side has nothing to draw and only shows its status.
        if let Some(ready) = live.ready.as_mut()
            && size.0 > 0
            && size.1 > 0
            && ready.session.sides().iter().any(Option::is_some)
        {
            let generation = ready.frames.bump();
            ready.trace_refusal = None;
            ready.draw_problem = None;
            ready.latest.store(generation, Ordering::Release);
            if let Err(refused) = ready.solid.submit(ViewRequest {
                generation,
                pose: ready.session.pose,
                size,
                renderer,
                overlay_wanted,
                high_contrast,
                backdrop,
            }) {
                ready.draw_problem = Some(drawing_refused(&refused.error));
            }
            if renderer.is_traced() {
                ready.traced_progress = TracedProgress::Waiting;
                ready
                    .traced_timer
                    .start(TimerMode::SingleShot, traced_delay, move || {
                        submit_traced(surface);
                    });
            } else {
                ready.traced_timer.stop();
            }
        }
        current_status(live)
    });
    if let Some((handle, status)) = status {
        handle.with_model(|model| model.set_status(status.into()));
    }
}

/// Traces the CURRENT view (whatever the latest generation is by now) unless the layout's
/// slot size is still due (counted, so it is bounded), the mouse button is held or there is
/// nothing to trace. The pair is drawn on `backdrop`, fixed here.
pub(super) fn trace_if_due(live: &mut LiveSession, backdrop: Backdrop) -> TraceDue {
    let size = live.size_px;
    let renderer = live.renderer;
    let Some(ready) = live.ready.as_mut().filter(|_| renderer.is_traced()) else {
        return TraceDue::Nothing;
    };
    if shared::traced_waits_for_layout(live.size_settling, live.settle_polls) {
        live.settle_polls += 1;
        return TraceDue::WaitForLayout;
    }
    if !shared::traced_may_start(live.drag_held) {
        return TraceDue::Nothing;
    }
    live.size_settling = false;
    if let Err(refused) = ready.traced.submit(ViewRequest {
        generation: ready.frames.generation(),
        pose: ready.session.pose,
        size,
        renderer,
        // The overlay always comes from the solid pair; the traced worker
        // never builds one.
        overlay_wanted: false,
        high_contrast: false,
        backdrop,
    }) {
        ready.draw_problem = Some(drawing_refused(&refused.error));
        return TraceDue::Refused;
    }
    ready.traced_progress = TracedProgress::Rendering { side: 1 };
    TraceDue::Submitted
}

/// The traced debounce timer's action: [`trace_if_due`] on `surface`'s live session; a held
/// drag leaves it to the release ([`set_drag`]) to start the wait again.
fn submit_traced(surface: Surface) {
    let status = with_live_on(surface, |live| {
        if trace_if_due(live, thumbnail_backdrop()) == TraceDue::WaitForLayout
            && let Some(ready) = live.ready.as_mut()
        {
            // Bounded in case the new layout kept the old size and no push follows.
            ready.traced_timer.start(
                TimerMode::SingleShot,
                Duration::from_millis(shared::SIZE_SETTLE_POLL_MS),
                move || submit_traced(surface),
            );
        }
        current_status(live)
    });
    if let Some((handle, status)) = status {
        handle.with_model(|model| model.set_status(status.into()));
    }
}

/// Whether `live` shows, or waits for, a traced pair: the pictures that stand on the tray.
pub(super) const fn shows_a_traced_pair(live: &LiveSession) -> bool {
    live.ready.is_some() && live.renderer.is_traced()
}

/// Another Preview Backdrop was chosen: every open traced comparison is drawn again at once.
pub(in crate::gui) fn backdrop_changed() {
    for surface in Surface::ALL {
        if with_live_on(surface, |live| shows_a_traced_pair(live)).is_some_and(|(_, shown)| shown) {
            request_frames(surface, Duration::ZERO);
        }
    }
}

/// The mouse button went down (`held`) or up on the image; `true` when a traced pair still
/// waits for the pose to settle and its debounce has to start again. The new attempt takes the
/// drawing problem of the last one off the status line.
pub(super) fn hold_drag(live: &mut LiveSession, held: bool) -> bool {
    live.drag_held = held;
    if held || !live.renderer.is_traced() {
        return false;
    }
    let Some(ready) = live
        .ready
        .as_mut()
        .filter(|ready| ready.traced_progress == TracedProgress::Waiting)
    else {
        return false;
    };
    ready.draw_problem = None;
    true
}

/// The mouse button went down (`held`) or up on `surface`'s image. On release, a
/// traced pair still waiting for the pose to settle restarts its debounce.
pub(in crate::gui::editor::compare) fn set_drag(surface: Surface, held: bool) {
    with_live_on(surface, |live| {
        if hold_drag(live, held)
            && let Some(ready) = live.ready.as_mut()
        {
            ready
                .traced_timer
                .start(TimerMode::SingleShot, TRACED_DEBOUNCE, move || {
                    submit_traced(surface);
                });
        }
    });
}

/// Applies `change` to `surface`'s shared pose (`None` while still solving), then
/// re-renders with the traced debounce.
pub(in crate::gui::editor::compare) fn change_pose(
    surface: Surface,
    change: impl FnOnce(CameraPose, f64) -> CameraPose,
) {
    let changed = with_live_on(surface, |live| {
        live.ready.as_mut().map(|ready| {
            ready.session.pose = change(ready.session.pose, ready.session.radius);
        })
    });
    if matches!(changed, Some((_, Some(())))) {
        request_frames(surface, TRACED_DEBOUNCE);
    }
}
