//! The two rock layers of Optical Diagnostics on the browser: "Static When Rocked" and
//! "Viewer's Reflection" (the desktop's `pattern_layers` state).
//!
//! The stack is traced only on request ("Look at This Design") through the render pool's
//! pattern job, at most once for one stone (planes, concave tools, finishes, material): a new
//! capture of the same stone under another camera, light or exposure reuses it. A design edit drops it,
//! switches both layers off and brings the button back. The layers are drawn only for rays that
//! enter on the crown side, and only while the camera is above the girdle plane; the drawing
//! itself is `pleochroma_editor::optical_view::patterns::draw_map`.

use super::{ReadyScene, next_serial};
use crate::{OpticalModel, app::diagnostics::console_warn, render::rgba_image};
use pleochroma::{
    color::metrics::PatternStack,
    geometry::tool::ToolPrimitive,
    optics::raytracer::{Camera, DEFAULT_FOV_DEG},
    renderer::optical_overlay::OpticalPresentation,
};
use pleochroma_editor::optical_view::patterns::{self, CellGrid, NOTE_NOT_STARTED, Paint};
use pleochroma_web_core::{
    host::{PatternResult, RenderPool},
    scene::{FinishSpec, MaterialSpec, PlaneData, SceneSpec},
};

/// The error text the Worker optical jobs use for a cancelled request.
const CANCELLED: &str = "cancelled";

/// The stone's identity for the pattern stack: planes, concave tools, finishes and material.
///
/// Light, camera, exposure and sample targets are not part of it: the stack is rated under the
/// grading tray, table up.
#[derive(Clone, PartialEq)]
struct StoneKey {
    planes: Vec<PlaneData>,
    tools: Vec<ToolPrimitive>,
    finishes: FinishSpec,
    material: MaterialSpec,
}

impl StoneKey {
    /// The key of the stone `spec` and its concave tools describe.
    fn of(spec: &SceneSpec, tools: &[ToolPrimitive]) -> Self {
        Self {
            planes: spec.planes.clone(),
            tools: tools.to_vec(),
            finishes: spec.finishes.clone(),
            material: spec.material.clone(),
        }
    }
}

/// A traced pattern stack with what the cell lookup needs.
struct Sensed {
    stone: StoneKey,
    flags: Vec<u8>,
    stack: PatternStack,
    half_extent: f32,
    half_cell_shift: bool,
    /// Counts the stacks of this page session; part of the draw key.
    id: u64,
}

/// A pattern-stack request in flight.
struct PatternPending {
    serial: u64,
    /// The scene generation the request was posted for; a scene replacement drops the
    /// request, so a pending look is asked again on a newer generation.
    generation: u64,
    stone: StoneKey,
}

/// What the property `pattern-image` holds, so an unchanged draw is not repeated.
#[derive(Clone, Copy, PartialEq, Eq)]
struct PatternKey {
    sensed: u64,
    pose: [u32; 3],
    frame: [u32; 2],
    layers: [bool; 2],
    opacity: u32,
}

/// The rock layers' state; the overlay controller owns one.
#[derive(Default)]
pub(super) struct State {
    sensed: Option<Sensed>,
    pending: Option<PatternPending>,
    failed: Option<(StoneKey, String)>,
    shown: Option<PatternKey>,
    /// "Look at This Design" was pressed and the request has not been posted yet.
    look: bool,
    next_id: u64,
}

impl State {
    /// Hides the rock-layer map, when it is shown; the traced stack stays.
    pub(super) fn clear_map(&mut self, model: &OpticalModel<'_>) {
        if self.shown.take().is_some() || model.get_pattern_ready() {
            model.set_pattern_image(slint::Image::default());
            model.set_pattern_ready(false);
        }
    }

    /// Drops the look asked for or in flight and hides the map: the scene it was for cannot
    /// be analyzed. The traced stack of a stone stays.
    pub(super) fn retire(&mut self, model: &OpticalModel<'_>) {
        self.clear_map(model);
        self.pending = None;
        self.look = false;
        if model.get_pattern_looking() {
            model.set_pattern_looking(false);
        }
    }

    /// The "Look at This Design" button: starts a look when none is sensed or in flight.
    pub(super) const fn begin_look(&mut self) -> bool {
        if self.sensed.is_some() || self.pending.is_some() || self.look {
            return false;
        }
        self.look = true;
        true
    }

    /// Takes the pool's answer for `serial`; `true` when it belonged to the pending look.
    pub(super) fn take_answer(
        &mut self,
        serial: u64,
        result: Result<PatternResult, String>,
    ) -> bool {
        if self
            .pending
            .as_ref()
            .is_none_or(|pending| pending.serial != serial)
        {
            return false;
        }
        let Some(pending) = self.pending.take() else {
            return false;
        };
        self.shown = None;
        match result {
            Ok(found) => {
                self.next_id += 1;
                self.sensed = Some(Sensed {
                    stone: pending.stone,
                    flags: found.flags,
                    stack: found.stack,
                    half_extent: found.half_extent,
                    half_cell_shift: found.half_cell_shift,
                    id: self.next_id,
                });
                self.failed = None;
            }
            Err(error) if error == CANCELLED => {}
            Err(error) => self.failed = Some((pending.stone, error)),
        }
        true
    }
}

/// Asks again for a pending look whose serial an optical request's cancel mark could stop:
/// the pool supersedes the old request, which gets a fresh serial greater than every earlier
/// one.
pub(super) fn resend_if_superseded(state: &mut State, render: &RenderPool, cancelled: u64) {
    if state
        .pending
        .as_ref()
        .is_none_or(|pending| pending.serial >= cancelled)
    {
        return;
    }
    let serial = next_serial();
    match render.request_pattern_stack(serial) {
        Ok(()) => {
            if let Some(pending) = state.pending.as_mut() {
                pending.serial = serial;
                pending.generation = render.scene_id();
            }
        }
        Err(error) => {
            console_warn(&format!("pattern stack: {error}"));
            if let Some(pending) = state.pending.take() {
                state.failed = Some((pending.stone, NOTE_NOT_STARTED.to_string()));
            }
        }
    }
}

/// One tick of the two rock layers (the desktop's `pattern_layers::update`).
pub(super) fn update(
    model: &OpticalModel<'_>,
    state: &mut State,
    ready: &ReadyScene<'_>,
    style: &OpticalPresentation,
    render: &RenderPool,
) {
    let stone = StoneKey::of(ready.spec, ready.tools);
    // A design edit drops the stack of another stone, switches the layers off and brings the
    // button back.
    if state
        .sensed
        .as_ref()
        .is_some_and(|sensed| sensed.stone != stone)
    {
        state.sensed = None;
        state.shown = None;
    }
    if state
        .pending
        .as_ref()
        .is_some_and(|pending| pending.stone != stone)
    {
        state.pending = None;
        state.shown = None;
    }
    if state
        .failed
        .as_ref()
        .is_some_and(|(failed, _)| *failed != stone)
    {
        state.failed = None;
    }
    if state.look {
        state.look = false;
        if state.sensed.is_none() && state.pending.is_none() {
            state.failed = None;
            start_pattern(state, stone, ready.generation, render);
        }
    }
    if state
        .pending
        .as_ref()
        .is_some_and(|pending| pending.generation != ready.generation)
    {
        restart_pattern(state, ready.generation, render);
    }
    let camera = Camera::new(ready.view[0], ready.view[1], ready.view[2], DEFAULT_FOV_DEG).ok();
    let from_above = camera.as_ref().is_some_and(|camera| camera.origin.y >= 0.0);
    let layers = [
        model.get_static_when_rocked(),
        model.get_viewer_reflection(),
    ];
    if state.sensed.is_none() && (layers[0] || layers[1]) {
        model.set_static_when_rocked(false);
        model.set_viewer_reflection(false);
    }
    let sensed = state.sensed.is_some();
    if model.get_pattern_sensed() != sensed {
        model.set_pattern_sensed(sensed);
    }
    let looking = state.look || state.pending.is_some();
    if model.get_pattern_looking() != looking {
        model.set_pattern_looking(looking);
    }
    if model.get_pattern_from_above() != from_above {
        model.set_pattern_from_above(from_above);
    }
    let note = state.failed.as_ref().map_or("", |(_, note)| note);
    if model.get_pattern_note().as_str() != note {
        model.set_pattern_note(note.into());
    }
    let layers = [
        model.get_static_when_rocked(),
        model.get_viewer_reflection(),
    ];
    draw_pattern(
        model,
        state,
        ready,
        camera.as_ref(),
        style,
        layers,
        from_above,
    );
}

/// Posts the pattern-stack request of a look; a failure offers the button again with its note.
fn start_pattern(state: &mut State, stone: StoneKey, generation: u64, render: &RenderPool) {
    let serial = next_serial();
    match render.request_pattern_stack(serial) {
        Ok(()) => {
            state.pending = Some(PatternPending {
                serial,
                generation,
                stone,
            });
        }
        Err(error) => {
            console_warn(&format!("pattern stack: {error}"));
            state.failed = Some((stone, NOTE_NOT_STARTED.to_string()));
        }
    }
}

/// Asks again for a pending look whose scene generation was replaced (a camera move or an
/// exposure change restarts the pool's scene, which drops the request in flight).
fn restart_pattern(state: &mut State, generation: u64, render: &RenderPool) {
    let serial = next_serial();
    match render.request_pattern_stack(serial) {
        Ok(()) => {
            if let Some(pending) = state.pending.as_mut() {
                pending.serial = serial;
                pending.generation = generation;
            }
        }
        Err(error) => {
            console_warn(&format!("pattern stack: {error}"));
            if let Some(pending) = state.pending.take() {
                state.failed = Some((pending.stone, NOTE_NOT_STARTED.to_string()));
            }
        }
    }
}

/// Draws the rock layers over the stone's cells, or clears the image when they are off, the
/// camera is below the girdle plane or no look was made. An unchanged draw is not repeated.
fn draw_pattern(
    model: &OpticalModel<'_>,
    state: &mut State,
    ready: &ReadyScene<'_>,
    camera: Option<&Camera>,
    style: &OpticalPresentation,
    layers: [bool; 2],
    from_above: bool,
) {
    let wanted = layers[0] || layers[1];
    let key = state
        .sensed
        .as_ref()
        .zip(camera)
        .filter(|_| wanted && from_above)
        .map(|(sensed, _)| PatternKey {
            sensed: sensed.id,
            pose: ready.view.map(f32::to_bits),
            frame: [ready.displayed.width, ready.displayed.height],
            layers,
            opacity: style.opacity.to_bits(),
        });
    let Some(key) = key else {
        state.clear_map(model);
        return;
    };
    if state.shown == Some(key) {
        return;
    }
    let frame = [ready.displayed.width, ready.displayed.height];
    let paint = Paint {
        static_layer: layers[0],
        viewer_layer: layers[1],
        high_contrast: false,
        opacity: style.opacity,
    };
    let drawn = state
        .sensed
        .as_ref()
        .zip(camera)
        .and_then(|(sensed, camera)| {
            let grid = CellGrid {
                stack: &sensed.stack,
                half_extent: sensed.half_extent,
                half_cell_shift: sensed.half_cell_shift,
            };
            patterns::draw_map(ready.planes, &grid, &sensed.flags, camera, frame, &paint)
        });
    match drawn {
        Some(map) => {
            model.set_pattern_image(rgba_image(map.width, map.height, &map.bytes));
            model.set_pattern_ready(true);
            state.shown = Some(key);
        }
        None => state.clear_map(model),
    }
}
