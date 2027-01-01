//! One finger moving the light instead of the camera.

use super::{AZIMUTH_DEG_PER_PX, ELEVATION_DEG_PER_PX};
use crate::{
    app_state::AppState,
    design_props::{LightValues, lighting_view, set_light_values},
};

/// Whether a drag has something to move: the chosen lighting rig has a light whose
/// direction it moves, or an HDR map is the chosen lighting and the drag turns the map.
#[must_use]
pub fn light_drag_available(state: &AppState) -> bool {
    state.hdr.is_selected() || lighting_view(state).uses_light_direction
}

/// One finger moving the light: the Light chip turns it on, and the pointer events then go
/// here instead of to the camera.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LightDrag {
    /// Whether a drag moves the light.
    pub on: bool,
    last: Option<(f32, f32)>,
}

impl LightDrag {
    /// A finger went down at `(x, y)`.
    pub const fn begin(&mut self, x: f32, y: f32) {
        self.last = Some((x, y));
    }

    /// The finger moved to `(x, y)`: the movement since the last event, if a drag began.
    pub const fn moved(&mut self, x: f32, y: f32) -> Option<(f32, f32)> {
        let Some((last_x, last_y)) = self.last else {
            return None;
        };
        self.last = Some((x, y));
        Some((x - last_x, y - last_y))
    }

    /// The finger went up or the stream was cancelled.
    pub const fn end(&mut self) {
        self.last = None;
    }
}

/// The light values after a drag of `(dx, dy)` logical px (the core clamps them later).
#[must_use]
#[expect(
    clippy::suboptimal_flops,
    reason = "the unfused multiply-then-add is the documented arithmetic; mul_add would change the rounding"
)]
pub fn light_after_drag(values: LightValues, dx: f32, dy: f32) -> LightValues {
    LightValues {
        azimuth_deg: values.azimuth_deg + dx * AZIMUTH_DEG_PER_PX,
        elevation_deg: values.elevation_deg - dy * ELEVATION_DEG_PER_PX,
        ..values
    }
}

/// Moves the light by a drag of `(dx, dy)` logical px and stores the result in the settings.
///
/// While an HDR map is the chosen lighting the drag turns the map by `dx` and leaves the
/// light's elevation alone, as the desktop does (it ignores `dy` with a map).
pub fn drag_light(state: &mut AppState, dx: f32, dy: f32) {
    let current = lighting_view(state).values;
    let mut values = light_after_drag(current, dx, dy);
    if state.hdr.is_selected() {
        values.elevation_deg = current.elevation_deg;
    }
    set_light_values(state, values);
    state.viewport.render_live.light_moved();
}
