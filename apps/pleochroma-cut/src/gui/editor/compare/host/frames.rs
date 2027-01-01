//! The worker reports of a live session: how a frame is accepted and shown.

use super::{LiveSession, MODE_OVERLAY, Surface, current_status, handle, with_session};
use crate::gui::editor::compare::{
    overlay::overlay_for_frame,
    render::{FrameEvent, FrameMsg, Pixels},
};
use pleochroma_editor::compare_view::session::{FrameKind, TracedProgress, picture_stopped_text};

/// Hands a worker report to the UI thread -- the `post` every worker is spawned
/// with. Fails silently only once the event loop has already quit.
pub(super) fn post_frame(msg: FrameMsg) {
    let _ = slint::invoke_from_event_loop(move || deliver_frame(msg));
}

/// What one accepted worker report changes on screen.
pub(super) struct FrameUpdate {
    /// The before and after picture of an accepted pair; `None` for an absent side.
    pub(super) images: Option<(Option<Pixels>, Option<Pixels>)>,
    overlay: Option<Pixels>,
    status: String,
}

/// Whether `surface` is showing the Overlay layout -- the demand a solid request carries
/// ([`ViewRequest::overlay_wanted`]). Read before the request is issued; `false` while the
/// surface has no window.
pub(super) fn overlay_layout_showing(surface: Surface) -> bool {
    handle(surface)
        .is_some_and(|handle| handle.with_model(|model| model.get_mode_index() == MODE_OVERLAY))
}

/// Applies `msg` to the live session `live` (if it still belongs to it) and says
/// what to show. A solid pair newer than the one on screen is shown even while the
/// view has moved on (an orbit drag), so the picture follows the drag. The difference
/// overlay travels with the solid pair and describes the view on screen, so it is
/// kept even when a traced frame of the same view already owns the images.
pub(super) fn accept_frame(live: &mut LiveSession, msg: FrameMsg) -> Option<FrameUpdate> {
    if live.id != msg.session_id {
        return None;
    }
    let renderer = live.renderer;
    let ready = live.ready.as_mut()?;
    let current = msg.generation == ready.frames.generation();
    let mut update = FrameUpdate {
        images: None,
        overlay: None,
        status: String::new(),
    };
    match msg.event {
        FrameEvent::Solid {
            before,
            after,
            overlay,
        } => {
            if ready
                .frames
                .accept(FrameKind::Solid, msg.generation, renderer)
            {
                update.images = Some((before, after));
            }
            update.overlay = overlay_for_frame(overlay, ready.frames.overlay_fits(msg.generation));
        }
        FrameEvent::TracedProgress { side } => {
            if current && renderer.is_traced() {
                ready.traced_progress = TracedProgress::Rendering { side };
            }
        }
        FrameEvent::Traced {
            before,
            after,
            spp,
            refusal,
        } => {
            if ready
                .frames
                .accept(FrameKind::Traced, msg.generation, renderer)
            {
                ready.traced_progress = TracedProgress::Done;
                ready.traced_spp = spp;
                ready.trace_refusal = refusal;
                // The picture the cutter chose is there, whatever was refused before it.
                ready.draw_problem = None;
                update.images = Some((before, after));
            }
        }
        FrameEvent::WorkerFailed { renderer } => {
            // A failure of an older view is followed by a newer request.
            if current {
                ready.draw_problem = Some(picture_stopped_text(renderer));
            }
        }
    }
    update.status = current_status(live);
    Some(update)
}

/// Shows a worker report iff it belongs to a live session and [`FrameBook::accept`]
/// takes it (a solid pair newer than the one on screen, a traced pair of the current
/// view). The overlay image is pushed only while the overlay layout is showing.
pub(super) fn deliver_frame(msg: FrameMsg) {
    let id = msg.session_id;
    let Some((handle, Some(update))) = with_session(id, |live| accept_frame(live, msg)) else {
        return;
    };
    handle.with_model(|model| {
        if let Some((before, after)) = update.images {
            if let Some(before) = before {
                model.set_before_image(crate::bridge::pixel_buffer::rgba_image(before));
            }
            if let Some(after) = after {
                model.set_after_image(crate::bridge::pixel_buffer::rgba_image(after));
            }
        }
        if let Some(overlay) = update.overlay
            && model.get_mode_index() == MODE_OVERLAY
        {
            model.set_overlay_image(crate::bridge::pixel_buffer::rgba_image(overlay));
        }
        model.set_status(update.status.into());
    });
}
