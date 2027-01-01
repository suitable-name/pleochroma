//! The stage of the Color Pattern window: the main picture, the inset and the handles over the
//! slice.
//!
//! * Slice and Crystal are window-free CPU rasters (`cross_section.rs`), drawn by the
//!   `StagePainter` (`stage_painter.rs`): each place of the stage has its own worker, a request
//!   carries the visible pattern, a ticket and the session, the newest request of a place wins,
//!   and a late picture of an older request or another session is dropped by its key. The slice
//!   shows the stone's outline; the outline solves the design, so a worker makes it
//!   ([`OutlineKey`]) and the slice draws the last one (or a dashed circle) until the new one
//!   arrives. The Stone render and the outline take the solved design from one `SharedStone`; the
//!   mesh and the measured width are the render thread's own.
//! * Stone is a small Path-Traced render of the design on view with the pattern applied, on the CPU
//!   tracer (the one renderer that always traces zones). A single-shot timer on the window thread
//!   asks for it [`DEBOUNCE`] after the last edit, and the next edit cancels it. It runs on a
//!   worker and posts a quick frame, then a refined one: `render_state` is 2 (updating) until the
//!   first arrives, 1 (refining) until the second, then 0. The Ray-Traced renderer also renders
//!   zones (on the CPU), but this picture is the Path-Traced one, so it is not used here.
//! * The inset shows the other picture: the slice when the main view is Stone or Crystal, the
//!   last Stone render when it is Slice. It never starts a second trace: the one render serves
//!   both places, at the size of the place it is drawn in.
//! * Zones the cutter hid are left out of every picture (`Session::visible`); nothing is stored.

use super::{
    session::{Host, Session, StageFailures, with_session},
    stage_painter::PaintTarget,
};
use crate::{
    ColorPatternModel, ColorPatternWindow, PatternHandle,
    bridge::pixel_buffer::rgba_image,
    gui::{rough_colour::wizard::raster::Rgba, thread_start::refusal_sentence},
};
use glam::Vec3;
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::material::pattern::{ColorPattern, PatternAxis, apply_color_pattern};
use pleochroma_editor::color_pattern::{
    cross_section::{
        Handle, View, handle_fractions, handle_label, handles_for, scene_oriented, zone_at,
    },
    model::f64_of,
    session::{VIEW_SLICE, VIEW_STONE},
};
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::{sync::Arc, time::Duration};

/// How long the Current Design render waits after the last edit.
const DEBOUNCE: Duration = Duration::from_millis(300);
/// The longest edge, in pixels, of a Slice or Crystal picture.
const RASTER_EDGE: f32 = 520.0;
/// The longest edge, in pixels, of the Stone render in the main view.
const DESIGN_EDGE: f32 = 320.0;
/// The longest edge, in pixels, of the Stone render when it only fills the inset.
const INSET_EDGE: f32 = 200.0;
/// The picture area's size, logical pixels, before the window has written its own.
const DEFAULT_AREA: (f32, f32) = (420.0, 300.0);
/// The inset's size, logical pixels, before the window has written its own.
const DEFAULT_INSET: (f32, f32) = (210.0, 180.0);

/// A Stone render: the picture, and whether it is the refined one (the last of its ticket).
pub(super) struct Frame {
    /// The picture.
    pub image: SharedPixelBuffer<Rgba8Pixel>,
    /// The refined frame; the quick one before it is not.
    pub done: bool,
    /// What the picture's hint has to say (light lost to a failed field solve).
    pub note: Option<String>,
}

/// What the worker hands back: a frame, or the sentence for why there is none.
pub(super) type Rendered = Result<Frame, String>;

/// Posts a finished render to the UI thread with its request's ticket.
pub(super) type Post = Arc<dyn Fn(u64, Rendered) + Send + Sync>;

/// What an outline was made for: when one of these changes, the outline must be made again.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct OutlineKey {
    /// The number of the design it was solved from ([`ShownDesign::id`]), unlike for every
    /// session and design, so a reply for a closed editor is refused; 0 without one.
    design: u64,
    /// The bits of the slice position.
    slice_bits: u32,
    /// The pattern axis (the frame the outline is in).
    axis: PatternAxis,
    /// Whether the pattern has zones (a pattern without any has no frame of its own).
    framed: bool,
    /// The bits of the stone width.
    width_bits: u64,
    /// The bits of the stone's effective Crystal Axis, for a pattern that follows it (else 0):
    /// turning the stone turns the cut.
    crystal_bits: [u32; 3],
}

/// The stone's outline in millimeters `(x, z)` of the cutting plane; `None` when the plane misses
/// the stone.
pub(super) type OutlineMm = Option<Vec<(f64, f64)>>;

/// Posts a finished outline to the UI thread.
pub(super) type PostOutline = Arc<dyn Fn(OutlineKey, OutlineMm) + Send + Sync>;

/// The material the preview renders: the saved material with `pattern` applied (its zones
/// resolved at `width_mm`; a Uniform pattern is its base color alone; a pattern that cannot be
/// built yet leaves the material as it is).
pub(super) fn preview_material(
    base: &GemMaterial,
    pattern: &ColorPattern,
    width_mm: f64,
) -> GemMaterial {
    apply_color_pattern(base.clone(), pattern, width_mm).unwrap_or_else(|_| base.clone())
}

/// A picture size with the aspect of `area` and a longest edge of `edge` (or the area's own when
/// smaller), at least 16 pixels each.
fn fit_size(area: (f32, f32), edge: f32) -> (usize, usize) {
    let (w, h) = (area.0.max(1.0), area.1.max(1.0));
    let scale = (edge / w.max(h)).min(1.0);
    let pixels = |v: f32| pleochroma::cast::f32_to_usize((v * scale).round().clamp(16.0, 4096.0));
    (pixels(w), pixels(h))
}

/// The main picture area the window reported, in logical pixels.
pub(super) fn area_of(window: &ColorPatternWindow) -> (f32, f32) {
    let model = window.global::<ColorPatternModel>();
    let (w, h) = (
        model.get_preview_area_width(),
        model.get_preview_area_height(),
    );
    if w > 1.0 && h > 1.0 {
        (w, h)
    } else {
        DEFAULT_AREA
    }
}

/// The inset's area the window reported, in logical pixels.
pub(super) fn inset_area_of(window: &ColorPatternWindow) -> (f32, f32) {
    let model = window.global::<ColorPatternModel>();
    let (w, h) = (model.get_inset_area_width(), model.get_inset_area_height());
    if w > 1.0 && h > 1.0 {
        (w, h)
    } else {
        DEFAULT_INSET
    }
}

/// How the Slice picture maps to millimeters, for the picture area as laid out now.
pub(super) fn area_view(window: &ColorPatternWindow, stone_width_mm: f64) -> View {
    let (w, h) = fit_size(area_of(window), 4096.0);
    View::new(w, h, stone_width_mm)
}

/// `rgba` as the pixels of a window image, made on a worker; `None` for a picture too large for
/// one.
pub(super) fn pixel_buffer(rgba: &Rgba) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    crate::gui::window_thread::note_blocking("a Color Pattern picture");
    let (width, height) = (
        u32::try_from(rgba.width).ok()?,
        u32::try_from(rgba.height).ok()?,
    );
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
    buffer.make_mut_bytes().copy_from_slice(&rgba.data);
    Some(buffer)
}

/// The axis a slice of `visible` is cut for: the one the stone has in the design on view (its
/// own override, else the material's; the material's own without a design), for a pattern that
/// follows it.
fn slice_c_axis(session: &Session, visible: &ColorPattern) -> Option<Vec3> {
    visible.axis.follows_crystal_axis().then(|| {
        session
            .shown
            .as_ref()
            .map_or(session.base_material.c_axis, |shown| shown.c_axis)
    })
}

/// The key the outline of the slice as it is now would have.
fn outline_key(session: &Session, visible: &ColorPattern) -> OutlineKey {
    let (axis, framed) = Session::outline_axis(visible);
    OutlineKey {
        design: session.shown.as_ref().map_or(0, |shown| shown.id),
        slice_bits: session.core.slice_pos().to_bits(),
        axis,
        framed,
        width_bits: session.stone_width_mm.to_bits(),
        crystal_bits: slice_c_axis(session, visible)
            .map_or([0; 3], |axis| axis.to_array().map(f32::to_bits)),
    }
}

/// The outline job the slice as it is now needs: `None` without a design, or when the outline
/// held (or being made) is for it. It looks before it takes the design.
fn outline_request(session: &Session, visible: &Arc<ColorPattern>) -> Option<OutlineJob> {
    let shown = session.shown.as_ref()?;
    let key = outline_key(session, visible);
    let held = session
        .outline
        .as_ref()
        .is_some_and(|(held, _)| *held == key);
    if held || session.outline_pending == Some(key) {
        return None;
    }
    Some(OutlineJob {
        key,
        design: Arc::clone(&shown.design),
        pattern: Arc::clone(visible),
        width_mm: session.stone_width_mm,
        slice_pos: f64::from(session.core.slice_pos()),
        c_axis: slice_c_axis(session, visible),
    })
}

/// Asks the outline worker for the stone's outline at the slice, unless the one held (or the one
/// being made) is for it. Without a design there is no outline: the slice draws a circle.
fn request_outline(host: &Host, session: &mut Session, visible: &Arc<ColorPattern>) {
    let Some(job) = outline_request(session, visible) else {
        return;
    };
    let key = job.key;
    session.outline_pending = match host.preview.outlines.submit(job) {
        Ok(_) => Some(key),
        Err(refused) => {
            tracing::warn!(error = %refused.error, "Could not start the color pattern outline worker.");
            session.failures.outline = Some(refusal_sentence(
                "The outline of the stone could not be drawn",
                &refused.error,
            ));
            None
        }
    };
}

/// A finished outline arrives on the UI thread: it is kept, and the slice is drawn with it.
pub(super) fn deliver_outline(host: &Host, key: OutlineKey, outline: OutlineMm) {
    with_session(host, |session| {
        if session
            .shown
            .as_ref()
            .is_none_or(|shown| shown.id != key.design)
        {
            return;
        }
        // Without a request on its way (the last one was refused) the outline of the slice as
        // it is now is taken.
        let wanted = session.outline_pending.map_or_else(
            || key == outline_key(session, &session.core.visible().0),
            |pending| pending == key,
        );
        if !wanted {
            return;
        }
        session.outline_pending = None;
        session.outline = Some((key, outline));
        session.failures.outline = None;
        redraw_slice(host, session);
    });
}

/// The stored zone at the picture fractions `(fx, fy)` of the main Slice picture (a press that
/// misses every handle selects it); `None` outside the picture or over a hidden zone's place that
/// no visible zone holds.
pub(super) fn zone_under(session: &Session, view: View, fx: f64, fy: f64) -> Option<usize> {
    let (visible, kept) = session.core.visible();
    let scene = scene_oriented(
        &visible,
        &session.swatch_stone(),
        slice_c_axis(session, &visible),
    );
    let (width, height) = view.size();
    zone_at(
        &scene,
        &view,
        f64_of(session.core.slice_pos()),
        fx * width,
        fy * height,
    )
    .and_then(|at| kept.get(at).copied())
}

/// Pushes the handles of `session` (and which one is under the pointer) to the window, with their
/// labels and the place of the selected zone's name chip.
pub(super) fn push_handles(window: &ColorPatternWindow, session: &Session) {
    let view = area_view(window, session.stone_width_mm);
    let relative = session.core.pattern().relative_to_stone;
    let points: Vec<PatternHandle> = session
        .handles
        .iter()
        .enumerate()
        .map(|(index, handle)| {
            let (x, y) = handle_fractions(handle, view);
            let label = session
                .core
                .pattern()
                .zone(handle.zone)
                .map_or_else(String::new, |zone| {
                    handle_label(handle, zone, relative, session.stone_width_mm)
                });
            PatternHandle {
                x,
                y,
                kind: handle.kind,
                hovered: session.hover == Some(index),
                label: label.into(),
            }
        })
        .collect();
    let model = window.global::<ColorPatternModel>();
    // The name chip sits under the first handle of the selected zone; no handle, no chip.
    let (chip_x, chip_y) = session
        .handles
        .first()
        .map_or((-1.0, -1.0), |handle| handle_fractions(handle, view));
    model.set_selected_label_x(chip_x);
    model.set_selected_label_y(chip_y);
    model.set_handle_points(ModelRc::new(VecModel::from(points)));
}

/// The handles of the selected zone for the Slice view; none in the other views.
fn current_handles(session: &Session) -> Vec<Handle> {
    let core = &session.core;
    let selected = core.selected();
    // A hidden layer is not drawn, so it has no handles to see or hit.
    if core.view() != VIEW_SLICE || selected == 0 || core.is_hidden(selected) {
        return Vec::new();
    }
    core.pattern().zone(selected).map_or_else(Vec::new, |zone| {
        handles_for(
            selected,
            zone,
            core.pattern().relative_to_stone,
            session.stone_width_mm,
        )
    })
}

/// The inset's caption for the picture it shows: the Slice, the Stone, or else the Crystal rod.
fn inset_caption(session: &Session, inset_is_slice: bool, inset_is_stone: bool) -> String {
    if inset_is_slice {
        format!(
            "Slice {:.0} % \u{b7} drag to edit",
            f64::from(session.core.slice_pos()) * 100.0
        )
    } else if inset_is_stone {
        "Stone".to_owned()
    } else {
        "Crystal".to_owned()
    }
}

/// Empties both pictures and what stands over them: a closed window holds no picture.
pub(super) fn clear_pictures(window: &ColorPatternWindow) {
    let model = window.global::<ColorPatternModel>();
    model.set_preview_image(Image::default());
    model.set_inset_image(Image::default());
    model.set_render_state(0);
    model.set_render_notice("".into());
    model.set_handle_points(ModelRc::default());
}

/// The last Stone render of `session`, or no picture.
fn design_picture(session: &Session) -> Image {
    session
        .design_image
        .as_ref()
        .map_or_else(Image::default, |image| rgba_image(image.clone()))
}

/// What the stage shows after a render ended.
#[derive(Debug, PartialEq)]
struct StageStatus {
    /// `ColorPatternModel.render_state` from now on.
    render_state: i32,
    /// The sentence on the stage; empty for none.
    notice: String,
    /// The tooltip of the status chip.
    hint: String,
    /// The place the new picture belongs to; `None` when there is none or no place shows it.
    place: Option<PaintTarget>,
}

/// Takes a finished render into `session`: a frame clears the failure and keeps its note and
/// picture, an error keeps its sentence.
fn take_rendered(session: &mut Session, result: Rendered) -> StageStatus {
    let mut place = None;
    match result {
        Ok(frame) => {
            session.messages.drawn();
            session.messages.noted(frame.note);
            session.render_state = i32::from(session.core.view() == VIEW_STONE && !frame.done);
            session.design_image = Some(frame.image);
            place = match session.core.view() {
                VIEW_STONE => Some(PaintTarget::Main),
                VIEW_SLICE => Some(PaintTarget::Inset),
                _ => None,
            };
        }
        Err(sentence) => {
            session.messages.failed(sentence);
            session.render_state = 0;
        }
    }
    StageStatus {
        render_state: session.render_state,
        notice: notice_of(session).to_owned(),
        hint: session.render_hint(),
        place,
    }
}

/// A Current Design frame arrives on the UI thread.
pub(super) fn deliver(host: &Host, ticket: u64, result: Rendered) {
    if !host.preview.accepts(ticket) {
        return;
    }
    let model = host.window.global::<ColorPatternModel>();
    with_session(host, |session| {
        let status = take_rendered(session, result);
        match status.place {
            Some(PaintTarget::Main) => model.set_preview_image(design_picture(session)),
            Some(PaintTarget::Inset) => model.set_inset_image(design_picture(session)),
            None => {}
        }
        model.set_render_state(status.render_state);
        model.set_render_hint(status.hint.into());
        model.set_render_notice(status.notice.into());
        model.set_render_engine(STAGE_ENGINE.label().into());
    });
}

mod design_render;
mod stage;
mod worker;
use design_render::{STAGE_ENGINE, render_design};
use stage::notice_of;
#[cfg(test)]
use stage::{Source, sources, stage_text};
pub(super) use stage::{deliver_picture, redraw_slice, refresh};
#[cfg(test)]
use worker::outline_worker;
use worker::{OutlineJob, Request};
pub(super) use worker::PreviewWorker;

#[cfg(test)]
use design_render::{pose_scene, sized_design_material};
#[cfg(test)]
mod tests;
