//! What the stage shows in each view, and how each picture is asked for.
//!
//! Each place (main and inset) has one [`Source`]. The painter draws the slice and the rod; the
//! Stone render is asked for by a single-shot timer that every edit starts again, so the render
//! begins [`DEBOUNCE`] after the last edit and an overtaken edit builds nothing.

use super::{
    super::{
        session::{Host, Session, with_session},
        stage_painter::{Drawing, PaintJob, PaintKey, PaintTarget, Painted},
    },
    DEBOUNCE, DESIGN_EDGE, INSET_EDGE, RASTER_EDGE, Request, STAGE_ENGINE, StageFailures,
    area_of, current_handles, design_picture, fit_size, inset_area_of, inset_caption,
    push_handles, request_outline, slice_c_axis,
};
use crate::{
    ColorPatternModel,
    bridge::{
        pixel_buffer::rgba_image, preview_render::thumbnail_backdrop, render_thread::RenderContext,
    },
};
use pleochroma_cut_core::material::pattern::ColorPattern;
use pleochroma_editor::color_pattern::{
    model::f64_of,
    session::{VIEW_CRYSTAL, VIEW_STONE},
    stage_messages::StageMessages,
};
use slint::{ComponentHandle, TimerMode};
use std::sync::Arc;

/// Where a place of the stage gets its picture from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    /// The last Stone render.
    Render,
    /// The painter's slice.
    Slice,
    /// The painter's Crystal rod.
    Rod,
}

/// The sources of the main picture and of the inset for `view`. The Stone view needs a design;
/// without one the Slice stands in.
pub(super) const fn sources(view: i32, has_design: bool) -> (Source, Source) {
    match view {
        VIEW_STONE if has_design => (Source::Render, Source::Slice),
        VIEW_CRYSTAL => (Source::Rod, Source::Slice),
        VIEW_STONE => (Source::Slice, Source::Rod),
        _ if has_design => (Source::Slice, Source::Render),
        _ => (Source::Slice, Source::Rod),
    }
}

/// The slice as the session draws it now.
fn slice_drawing(session: &Session, visible: &ColorPattern, kept: &[usize]) -> Drawing {
    Drawing::Slice {
        c_axis: slice_c_axis(session, visible),
        position: f64_of(session.core.slice_pos()),
        selected: kept
            .iter()
            .position(|stored| *stored == session.core.selected()),
        outline: session
            .outline
            .as_ref()
            .and_then(|(_, outline)| outline.clone()),
    }
}

/// Why the picture of `target` is missing.
const fn failure_of(failures: &mut StageFailures, target: PaintTarget) -> &mut Option<String> {
    match target {
        PaintTarget::Main => &mut failures.main,
        PaintTarget::Inset => &mut failures.inset,
    }
}

/// Asks the painter for the picture of `target`; a refusal is kept to be said on the stage.
fn request_picture(
    host: &Host,
    session: &mut Session,
    visible: &Arc<ColorPattern>,
    target: PaintTarget,
    drawing: Drawing,
    size: (usize, usize),
) {
    let key = host.preview.painter.next_key(session.id, target);
    if let Err(sentence) = host.preview.painter.submit(PaintJob {
        key,
        pattern: Arc::clone(visible),
        host: Arc::clone(&session.base_material),
        path_mm: session.path_mm,
        width_mm: session.stone_width_mm,
        size,
        drawing,
    }) {
        *failure_of(&mut session.failures, target) = Some(sentence);
    }
}

/// Fills the place `target` from `source`. The painter is told to drop what it has on the way
/// for a place it does not paint.
fn fill_place(
    host: &Host,
    session: &mut Session,
    (visible, kept): (&Arc<ColorPattern>, &[usize]),
    (target, source): (PaintTarget, Source),
    size: (usize, usize),
) {
    let drawing = match source {
        Source::Render => {
            host.preview.painter.withdraw(target);
            *failure_of(&mut session.failures, target) = None;
            let model = host.window.global::<ColorPatternModel>();
            match target {
                PaintTarget::Main => model.set_preview_image(design_picture(session)),
                PaintTarget::Inset => model.set_inset_image(design_picture(session)),
            }
            return;
        }
        Source::Slice => slice_drawing(session, visible, kept),
        Source::Rod => Drawing::Rod,
    };
    request_picture(host, session, visible, target, drawing, size);
}

/// Redraws the stage for the session's view. Cancels a Current Design render that is still
/// running and, when the stage needs one, starts the wait for the next. Does nothing while the
/// session is borrowed elsewhere (the caller redraws later).
pub(in crate::gui::color_pattern) fn refresh(host: &Host) {
    let _ = host.preview.next_ticket();
    let Ok(mut guard) = host.session.try_borrow_mut() else {
        return;
    };
    let Some(session) = guard.as_mut() else {
        return;
    };
    let model = host.window.global::<ColorPatternModel>();
    // Everything is drawn again, a drag that was interrupted included.
    session.undrawn_drag = false;
    session.handles = current_handles(session);
    if session
        .hover
        .is_some_and(|index| index >= session.handles.len())
    {
        session.hover = None;
    }
    let (area, inset_area) = (area_of(&host.window), inset_area_of(&host.window));
    session.drawn_area = area;
    session.drawn_inset = inset_area;
    let (visible, kept) = session.core.visible();
    let visible = Arc::new(visible);
    request_outline(host, session, &visible);
    let (main, inset) = sources(session.core.view(), session.shown.is_some());
    fill_place(
        host,
        session,
        (&visible, &kept),
        (PaintTarget::Main, main),
        fit_size(area, RASTER_EDGE),
    );
    fill_place(
        host,
        session,
        (&visible, &kept),
        (PaintTarget::Inset, inset),
        fit_size(inset_area, RASTER_EDGE),
    );
    let caption = inset_caption(session, inset == Source::Slice, inset == Source::Render);
    model.set_inset_caption(caption.into());
    session.render_state = if main == Source::Render { 2 } else { 0 };
    if main == Source::Render || inset == Source::Render {
        schedule_render(host);
    } else {
        host.render_timer.stop();
    }
    model.set_render_state(session.render_state);
    push_stage_messages(&model, session);
    push_handles(&host.window, session);
}

/// The sentence on the stage: the Stone view's own when it shows the stone and has one, else why
/// a part of the stage is missing.
pub(super) fn stage_text<'a>(
    messages: &'a StageMessages,
    failures: &'a StageFailures,
    stone_shown: bool,
) -> &'a str {
    let said = messages.shown(stone_shown);
    if said.is_empty() {
        failures.first()
    } else {
        said
    }
}

/// The sentence the stage shows for `session` as it is now.
pub(super) fn notice_of(session: &Session) -> &str {
    let stone_shown = session.core.view() == VIEW_STONE && session.shown.is_some();
    stage_text(&session.messages, &session.failures, stone_shown)
}

/// Pushes the sentence of the stage and the engine the status chip names.
fn push_stage_messages(model: &ColorPatternModel<'_>, session: &Session) {
    model.set_render_notice(notice_of(session).into());
    model.set_render_engine(STAGE_ENGINE.label().into());
}

/// Starts the wait for the Stone render again.
fn schedule_render(host: &Host) {
    let slot = host.slot.clone();
    host.render_timer
        .start(TimerMode::SingleShot, DEBOUNCE, move || {
            slot.on_host(|host| render_now(host));
        });
}

/// The wait is over: asks for the Stone render the stage needs now, if it needs one.
fn render_now(host: &Host) {
    let ticket = host.preview.current();
    let model = host.window.global::<ColorPatternModel>();
    with_session(host, |session| {
        let (main, inset) = sources(session.core.view(), session.shown.is_some());
        let size = if main == Source::Render {
            fit_size(area_of(&host.window), DESIGN_EDGE)
        } else if inset == Source::Render {
            fit_size(inset_area_of(&host.window), INSET_EDGE)
        } else {
            return;
        };
        let visible = Arc::new(session.core.visible().0);
        submit_design(host, session, &visible, ticket, size);
        model.set_render_state(session.render_state);
        push_stage_messages(&model, session);
    });
}

/// Queues the Current Design render of the visible pattern at `size` pixels.
fn submit_design(
    host: &Host,
    session: &mut Session,
    visible: &Arc<ColorPattern>,
    ticket: u64,
    size: (usize, usize),
) {
    let Some((stone_id, design)) = session
        .shown
        .as_ref()
        .map(|shown| (shown.id, Arc::clone(&shown.design)))
    else {
        return;
    };
    let (physics_color, machine) = {
        let ctx = RenderContext::lock(&host.deps.render_ctx);
        (
            ctx.physics_colors().of(&session.base_material.name),
            ctx.faceting_machine,
        )
    };
    let request = Request {
        physics_color,
        machine,
        ticket,
        stone_id,
        design,
        base: Arc::clone(&session.base_material),
        pattern: Arc::clone(visible),
        width_mm: session.stone_width_mm,
        size: (
            u32::try_from(size.0).unwrap_or(1),
            u32::try_from(size.1).unwrap_or(1),
        ),
        backdrop: thumbnail_backdrop(),
    };
    if let Err(sentence) = host.preview.submit(request) {
        session.render_state = 0;
        session.messages.failed(sentence);
    }
}

/// Cuts the slice picture again after a drag moved a handle (or a new outline arrived), without
/// cancelling anything else. Cheaper than [`refresh`]: no ticket, no Current Design. The slice is
/// the main picture in the Slice view and the inset in the others.
pub(in crate::gui::color_pattern) fn redraw_slice(host: &Host, session: &mut Session) {
    let model = host.window.global::<ColorPatternModel>();
    let (visible, kept) = session.core.visible();
    let visible = Arc::new(visible);
    request_outline(host, session, &visible);
    let (main, inset) = sources(session.core.view(), session.shown.is_some());
    if main == Source::Slice {
        let size = fit_size(area_of(&host.window), RASTER_EDGE);
        let drawing = slice_drawing(session, &visible, &kept);
        request_picture(host, session, &visible, PaintTarget::Main, drawing, size);
        session.handles = current_handles(session);
        push_handles(&host.window, session);
    } else if inset == Source::Slice {
        let size = fit_size(inset_area_of(&host.window), RASTER_EDGE);
        let drawing = slice_drawing(session, &visible, &kept);
        request_picture(host, session, &visible, PaintTarget::Inset, drawing, size);
        model.set_inset_caption(inset_caption(session, true, false).into());
    }
    push_stage_messages(&model, session);
}

/// A picture of the painter arrives on the UI thread: it is shown when it is the newest request
/// of its place in the open session, else dropped. A failed one leaves the picture that is there.
pub(in crate::gui::color_pattern) fn deliver_picture(
    host: &Host,
    key: PaintKey,
    painted: Painted,
) {
    let model = host.window.global::<ColorPatternModel>();
    with_session(host, |session| {
        if !host.preview.painter.accepts(key, session.id) {
            return;
        }
        match painted {
            Ok(pixels) => {
                *failure_of(&mut session.failures, key.target) = None;
                match key.target {
                    PaintTarget::Main => model.set_preview_image(rgba_image(pixels)),
                    PaintTarget::Inset => model.set_inset_image(rgba_image(pixels)),
                }
            }
            Err(sentence) => {
                *failure_of(&mut session.failures, key.target) = Some(sentence);
            }
        }
        push_stage_messages(&model, session);
    });
}
