//! The Crystal Axis drawn over the stone, its handle hit test and its drag, shared by every
//! front end.
//!
//! The axis is a line through the stone's centre (the model origin), as long as
//! [`LENGTH_FRACTION`] of the shown stone's bounding radius on each side, with a handle at its
//! upper end; a biaxial stone also shows the Second Axis. The same geometry is drawn over a 3D
//! view's camera picture and on the Diagram's profile panel, and dragging a handle turns the
//! Stone tab's Crystal Axis controls.
//!
//! Every function here is pure over the design's [`StoneRenderEffects`] and the resolved
//! [`GemMaterial`], with no window, clock or thread, so the desktop and the browser share one
//! rule:
//!
//! - [`AxisView`] projects a model point into the view's coordinates;
//! - [`place_line`] places one axis line and its handle, [`axis_lines`] every line the overlay
//!   shows, [`handle_at`] names the handle under a pointer, and [`handle_grab_allowed`] says
//!   whether a press on that handle may start a drag;
//! - [`AxisDrag`] is one gesture: [`begin`] captures it, [`AxisDrag::seeded`] is what a press
//!   itself may set, [`AxisDrag::effects_at`] is the effects a pointer point asks for, and
//!   [`AxisDrag::cancelled`] puts the start back;
//! - [`AXIS_DRAG_COALESCE_KEY`] is the coalescing key one axis gesture shares.

use super::{
    projection::{ScreenPoint, ScreenSize, project, unproject},
    target::camera_for_pose,
};
use crate::crystal_axis::{self, EffectiveAxes};
use glam::Vec3;
use pleochroma::optics::{
    birefringence::alpha_axis_from_turn, materials::GemMaterial, raytracer::Camera,
};
use pleochroma_cut_core::{CrystalAxis, StoneRenderEffects};
use pleochroma_solid::{diagram2d::PanelKind, preview::FrameGeometry};
use std::time::Duration;

/// Each axis line reaches this fraction of the bounding radius on both sides of the centre.
pub const LENGTH_FRACTION: f32 = 0.6;

/// A silk direction line is this fraction of the axis line's length.
pub const SILK_LENGTH_FRACTION: f32 = 0.7;

/// The Second Axis handle sits this fraction of the axis line's length from the centre. Drawing
/// and picking both use it, so what is drawn is what is dragged.
pub const SECOND_LENGTH_FRACTION: f32 = 0.8;

/// The middle direction line of a biaxial stone is this fraction of the axis line's length.
pub const THIRD_LENGTH_FRACTION: f32 = 0.65;

/// Each optic axis of a biaxial stone is this fraction of the axis line's length.
pub const OPTIC_LENGTH_FRACTION: f32 = 0.9;

/// A copied Second Axis turn at or below this many degrees (or within it of a half turn) is the
/// material's plain completion, which the controls' "not set" already stands for.
pub const MIN_COPIED_TURN_DEG: f32 = 0.01;

/// The hint shown while the pointer is over the Crystal Axis handle.
pub const AXIS_HANDLE_HINT: &str = "Drag to turn the crystal axis. Escape puts it back.";

/// The hint shown while the pointer is over the Second Axis handle.
pub const SECOND_HANDLE_HINT: &str =
    "Drag to turn the Second Axis around the crystal axis. Escape puts it back.";

/// The coalescing key of one Crystal Axis or Second Axis drag.
///
/// Every session call of one axis gesture passes this key, so the gesture is one undo step. No
/// [`drag_coalesce_key`](super::drag_coalesce_key) value equals it: a tier drag key carries its
/// handle kind in its two lowest bits (0, 1 or 2 for the three facet handles), while both of
/// those bits are set here, whatever the tier.
pub const AXIS_DRAG_COALESCE_KEY: u64 = 0xD4A6_0000_0000_0003;

/// How one frame turns a model point into view coordinates.
pub enum AxisView {
    /// A 3D view: the solid raster's camera, its frame size, and the letterbox offset the
    /// picture sits at (zero when the raster fills the view).
    Camera {
        /// The orbit camera the picture was drawn with.
        camera: Camera,
        /// The raster (= pick buffer) size in pixels.
        size: ScreenSize,
        /// The letterbox offset: the view position of the raster's top-left corner for a
        /// [`traced_view`] (in view units, used with a `scale` of `1.0`), or the pick-frame
        /// margin of a caller's pick transform (in frame pixels, added by [`place_line`]
        /// before it divides by its `scale`).
        offset: (f32, f32),
    },
    /// The Diagram's profile panel: `x` to the right, `y` up, `scale` pixels per model unit.
    Profile {
        /// Panel centre in pick-frame pixels.
        center: (f32, f32),
        /// Pixels per model unit.
        scale: f32,
        /// Letterbox margin of the frame in the view, in pick-frame pixels: added to the
        /// projected point before [`place_line`] divides by its `scale`.
        offset: (f32, f32),
    },
}

impl AxisView {
    /// This view with its letterbox margin set to `margin` (see the `offset` fields).
    #[must_use]
    pub const fn with_offset(mut self, margin: (f32, f32)) -> Self {
        match &mut self {
            Self::Camera { offset, .. } | Self::Profile { offset, .. } => *offset = margin,
        }
        self
    }

    /// The projected position of the model point `p` plus the view's `offset`, or `None` when
    /// it is behind the camera or the frame has no valid size.
    ///
    /// The camera branch returns frame (= pick-frame) pixels; [`place_line`] scales them into
    /// view units. A view built by [`traced_view`] carries the letterbox offset in view units
    /// and is used with a `scale` of `1.0`.
    #[must_use]
    pub fn project(&self, p: Vec3) -> Option<(f32, f32)> {
        match self {
            Self::Camera {
                camera,
                size,
                offset,
            } => project(camera, p, *size).map(|at| (at.x + offset.0, at.y + offset.1)),
            Self::Profile {
                center,
                scale,
                offset,
            } => Some((
                center.0 + p.x * scale + offset.0,
                center.1 - p.y * scale + offset.1,
            )),
        }
    }
}

/// The view of `geometry` and the axis length in model units, or `None` while no frame (or no
/// profile panel) is there, the bounding radius gives no length, or the frame is wider than
/// `u16` holds.
///
/// The view's `offset` is zero: a caller that draws the frame through a letterbox margin sets
/// it to that margin in frame pixels, which [`place_line`] adds before it divides by its
/// `scale`.
#[must_use]
pub fn view_of(geometry: &FrameGeometry) -> Option<(AxisView, f32)> {
    // The bounding radius is a small model-unit length; the camera math is f32.
    let length = LENGTH_FRACTION * pleochroma::cast::f64_to_f32(geometry.bounding_radius);
    if !(length.is_finite() && length > 0.0) {
        return None;
    }
    let width = u16::try_from(geometry.size.0).ok()?;
    let height = u16::try_from(geometry.size.1).ok()?;
    if let Some(layout) = geometry.diagram.as_deref() {
        let panel = layout.panel(PanelKind::Profile)?;
        return Some((
            AxisView::Profile {
                center: (panel.center_x, panel.center_y),
                scale: panel.scale,
                offset: (0.0, 0.0),
            },
            length,
        ));
    }
    Some((
        AxisView::Camera {
            camera: camera_for_pose(geometry.camera)?,
            size: ScreenSize::new(f32::from(width), f32::from(height)),
            offset: (0.0, 0.0),
        },
        length,
    ))
}

/// The view of a picture of `image` pixels fitted into `viewport` with its aspect ratio kept
/// (letterboxed and centred), or `None` when the viewport or the image has no size.
///
/// The view's `offset` is the letterbox offset in view units: place lines over it with a
/// `scale` of `1.0`.
#[must_use]
pub const fn traced_view(
    camera: Camera,
    viewport: (f32, f32),
    image: (f32, f32),
) -> Option<AxisView> {
    if !(viewport.0 > 0.0 && viewport.1 > 0.0 && image.0 > 0.0 && image.1 > 0.0) {
        return None;
    }
    let factor = (viewport.0 / image.0).min(viewport.1 / image.1);
    let size = (image.0 * factor, image.1 * factor);
    let offset = ((viewport.0 - size.0) * 0.5, (viewport.1 - size.1) * 0.5);
    Some(AxisView::Camera {
        camera,
        size: ScreenSize::new(size.0, size.1),
        offset,
    })
}

/// The axis length, in model units, over a picture.
///
/// It is the shown radius when there is one, else 15 percent of the camera distance, capped at
/// 25 percent of the camera distance (the shown radius can come from an earlier frame of the
/// same stone).
#[must_use]
pub const fn traced_length(shown: Option<f32>, distance: f32) -> f32 {
    let shown = match shown {
        Some(length) => length,
        None => distance * 0.15,
    };
    shown.min(distance * 0.25)
}

/// A line and its handle in view coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedLine {
    /// The lower end of the line.
    pub from: (f32, f32),
    /// The upper end of the line.
    pub to: (f32, f32),
    /// The centre of the handle, at the upper end.
    pub tip: (f32, f32),
}

/// `direction` (either sign) as a line through the origin, its handle on the upper end, in
/// view coordinates.
///
/// `view.project` returns frame pixels plus the view's `offset` (the letterbox margin, in
/// frame pixels); `scale` is the frame pixels per view unit, so the result is
/// `(projected + offset) / scale`, the desktop's `pick_pixels_to_logical` with its margin and
/// scale. Over a [`traced_view`] pass `scale` as `1.0`: its `offset` is already in view units.
#[must_use]
pub fn place_line(view: &AxisView, length: f32, direction: Vec3, scale: f32) -> Option<PlacedLine> {
    let d = direction.try_normalize()?;
    let d = if d.y < 0.0 { -d } else { d };
    let logical = |p: Vec3| view.project(p).map(|at| (at.0 / scale, at.1 / scale));
    let to = logical(d * length)?;
    Some(PlacedLine {
        from: logical(-d * length)?,
        to,
        tip: to,
    })
}

/// Every line the Crystal Axis overlay draws: the Crystal Axis, the Second Axis of a biaxial
/// stone, the middle direction line and the two optic axes of a biaxial stone, and the silk
/// direction lines.
#[derive(Debug, Clone, PartialEq)]
pub struct AxisLines {
    /// The Crystal Axis.
    pub axis: PlacedLine,
    /// The Second Axis of a biaxial stone.
    pub second: Option<PlacedLine>,
    /// The middle direction line of a biaxial stone: zero or one line.
    pub third: Vec<PlacedLine>,
    /// The optic axes of a biaxial stone: zero or two lines.
    pub optic: Vec<PlacedLine>,
    /// The silk direction lines of the material.
    pub silk: Vec<PlacedLine>,
}

/// The lines of `axes` (and `silk`) in `view`, or `None` when the Crystal Axis line itself
/// cannot be placed.
#[must_use]
pub fn axis_lines(
    view: &AxisView,
    length: f32,
    axes: &EffectiveAxes,
    silk: &[Vec3],
    scale: f32,
) -> Option<AxisLines> {
    let primary = place_line(view, length, axes.gamma, scale)?;
    let second = axes
        .alpha
        .and_then(|alpha| place_line(view, length * SECOND_LENGTH_FRACTION, alpha, scale));
    let third = axes
        .beta()
        .and_then(|middle| place_line(view, length * THIRD_LENGTH_FRACTION, middle, scale))
        .into_iter()
        .collect();
    let optic = axes
        .optic_axes()
        .into_iter()
        .flatten()
        .filter_map(|direction| place_line(view, length * OPTIC_LENGTH_FRACTION, direction, scale))
        .collect();
    let silk = silk
        .iter()
        .filter_map(|&direction| place_line(view, length * SILK_LENGTH_FRACTION, direction, scale))
        .collect();
    Some(AxisLines {
        axis: primary,
        second,
        third,
        optic,
        silk,
    })
}

/// Which handle of the Crystal Axis overlay is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxisHandle {
    /// The Crystal Axis handle.
    Axis,
    /// The Second Axis handle.
    Second,
}

/// The handle whose tip is within `radius` of `point`: the Crystal Axis wins a tie, the Second
/// Axis answers only while it is shown.
#[must_use]
pub fn handle_at(lines: &AxisLines, point: (f32, f32), radius: f32) -> Option<AxisHandle> {
    handle_at_tips(
        lines.axis.tip,
        lines.second.map(|line| line.tip),
        point,
        radius,
    )
}

/// [`handle_at`] for the handle centres alone, as a front end that keeps them in its window
/// model holds them.
#[must_use]
pub fn handle_at_tips(
    axis_tip: (f32, f32),
    second_tip: Option<(f32, f32)>,
    point: (f32, f32),
    radius: f32,
) -> Option<AxisHandle> {
    let near = |tip: (f32, f32)| (tip.0 - point.0).hypot(tip.1 - point.1) <= radius;
    if near(axis_tip) {
        Some(AxisHandle::Axis)
    } else if second_tip.is_some_and(near) {
        Some(AxisHandle::Second)
    } else {
        None
    }
}

/// Whether a press on a Crystal Axis handle may grab it.
///
/// The guide's design-settings lock must be open and the picture must follow the design (the
/// Render tab's Linked to Design switch is on; the Solid and Diagram pictures always do).
#[must_use]
pub const fn handle_grab_allowed(
    design_settings_allowed: bool,
    picture_follows_design: bool,
) -> bool {
    design_settings_allowed && picture_follows_design
}

/// The distance from the centre, in model units, at which the handle of `handle` is drawn: the
/// sphere it is dragged on.
#[must_use]
pub(super) const fn handle_radius(handle: AxisHandle, length: f32) -> f32 {
    match handle {
        AxisHandle::Second => length * SECOND_LENGTH_FRACTION,
        AxisHandle::Axis => length,
    }
}

/// The upper end of the line `direction`.
#[must_use]
pub(super) fn upper_end(direction: Vec3) -> Vec3 {
    if direction.y < 0.0 {
        -direction
    } else {
        direction
    }
}

/// The sign of the depth (`z`) of the displayed handle of the line `direction`.
#[must_use]
pub(super) fn depth_sign_of(direction: Vec3) -> f32 {
    if upper_end(direction).z < 0.0 {
        -1.0
    } else {
        1.0
    }
}

/// Whether the handle at `tip` is nearer to the camera than the centre (always in the profile).
#[must_use]
pub(super) fn handle_is_near(view: &AxisView, tip: Vec3) -> bool {
    match view {
        AxisView::Camera { camera, .. } => {
            (tip - camera.origin).dot(camera.forward) < (-camera.origin).dot(camera.forward)
        }
        AxisView::Profile { .. } => true,
    }
}

/// One drag of a Crystal Axis handle and the effects it started from.
#[derive(Debug, Clone, PartialEq)]
pub struct AxisDrag {
    /// The dragged handle.
    pub handle: AxisHandle,
    /// The effects before the drag; [`Self::cancelled`] puts them back.
    pub start: StoneRenderEffects,
    /// The handle was on the near side of the stone at the press (3D views).
    pub near: bool,
    /// The caller's gesture time at the press; the editor reads no clock.
    pub gesture_now: Duration,
}

impl AxisDrag {
    /// The effects a pointer at `point` asks for, or `None` when the pointer names no
    /// direction.
    ///
    /// `point` is a pick-frame point (the frame's physical pixels, as a caller's logical-to-pick
    /// mapping gives them); the view's `offset` is not applied.
    ///
    /// - The Crystal Axis handle sets the axis to the pointer's direction, as a canonical line
    ///   (`CrystalAxis::from_direction`). From As Material, a biaxial stone whose material has
    ///   its own Second Axis keeps it: the turn from the shown axis (`gamma` of the start
    ///   effects, upper end) to the material's alpha is worked out once from the start and
    ///   copied with the new axis when it is above [`MIN_COPIED_TURN_DEG`]; the turn stays
    ///   fixed while the pointer moves the axis. An axis already set for this stone keeps its
    ///   own Second Axis setting.
    /// - The Second Axis handle switches the axis on for this stone when it was As Material,
    ///   then sets the turn that brings the completion onto the pointer's direction, seen in
    ///   the plane perpendicular to the Crystal Axis.
    #[must_use]
    pub fn effects_at(
        &self,
        material: &GemMaterial,
        view: &AxisView,
        length: f32,
        point: (f32, f32),
    ) -> Option<StoneRenderEffects> {
        let start_axes = crystal_axis::effective_axes(&self.start, material)?;
        let shown = match self.handle {
            AxisHandle::Axis => start_axes.gamma,
            AxisHandle::Second => start_axes.alpha?,
        };
        let radius = handle_radius(self.handle, length);
        let direction = direction_at(view, radius, self.near, depth_sign_of(shown), point)?;
        match self.handle {
            AxisHandle::Axis => {
                let axis = CrystalAxis::from_direction(direction.as_dvec3());
                let next = crystal_axis::with_angles(
                    &self.start,
                    material,
                    axis.tilt_deg(),
                    axis.azimuth_deg(),
                )
                .ok()?;
                // The copied turn is the material's and stays fixed while the pointer moves
                // the axis.
                self.with_copied_turn(next, material)
            }
            AxisHandle::Second => {
                let set = crystal_axis::set_for_this_stone(&self.start, material).ok()?;
                let turn = second_turn_deg(turn_axis(&set), direction)?;
                crystal_axis::with_second_axis(&set, material, Some(f64::from(turn))).ok()
            }
        }
    }

    /// The effects a press on a handle asks for before the pointer moves.
    ///
    /// From As Material that is "Set for This Stone" seeded from what is shown, with the
    /// material's own Second Axis copied, so nothing jumps. `None` when the axis is already set
    /// for this stone (a press alone changes nothing then) or the material has no axis.
    #[must_use]
    pub fn seeded(&self, material: &GemMaterial) -> Option<StoneRenderEffects> {
        if self.start.c_axis_override_enabled {
            return None;
        }
        let set = crystal_axis::set_for_this_stone(&self.start, material).ok()?;
        self.with_copied_turn(set, material)
    }

    /// `next` with the material's own Second Axis copied into it, when the drag started As
    /// Material and that turn is above [`MIN_COPIED_TURN_DEG`].
    fn with_copied_turn(
        &self,
        next: StoneRenderEffects,
        material: &GemMaterial,
    ) -> Option<StoneRenderEffects> {
        if self.start.c_axis_override_enabled {
            return Some(next);
        }
        let shown = crystal_axis::effective_axes(&self.start, material)?;
        let own = crystal_axis::set_for_this_stone(&self.start, material).ok()?;
        let copied = shown
            .alpha
            .and_then(|alpha| second_turn_deg(turn_axis(&own), alpha))
            .filter(|turn| *turn > MIN_COPIED_TURN_DEG);
        let Some(turn) = copied else {
            return Some(next);
        };
        crystal_axis::with_second_axis(&next, material, Some(f64::from(turn))).ok()
    }

    /// Whether `end` shows other axis lines than the drag started with: the gesture turned the
    /// stone.
    ///
    /// The axes are compared as lines (either sign), so a first edit that only writes down the
    /// axis the stone already showed ("Set for This Stone") is no turn, and neither is a drag
    /// back to where it began.
    #[must_use]
    pub fn turned(&self, material: &GemMaterial, end: &StoneRenderEffects) -> bool {
        let (Some(before), Some(after)) = (
            crystal_axis::effective_axes(&self.start, material),
            crystal_axis::effective_axes(end, material),
        ) else {
            return false;
        };
        let same = |a: Vec3, b: Vec3| a.dot(b).abs() > 1.0 - SAME_LINE;
        !same(before.gamma, after.gamma)
            || match (before.alpha, after.alpha) {
                (Some(a), Some(b)) => !same(a, b),
                (None, None) => false,
                _ => true,
            }
    }

    /// The effects the drag started from: Escape puts them back.
    #[must_use]
    pub const fn cancelled(&self) -> StoneRenderEffects {
        self.start
    }
}

/// One minus the cosine under which two axis lines are the same one (about 0.08 degrees):
/// above the rounding of an axis that went through its angles.
const SAME_LINE: f32 = 1.0e-6;

/// The canonical axis line of `effects`' angles: the line the render turns a Second Axis about.
///
/// The slider vector may point to the other end of it (tilt 90 with an azimuth of 180 or
/// more), and a turn about that end would run the other way round.
fn turn_axis(effects: &StoneRenderEffects) -> Vec3 {
    CrystalAxis::from_angles(effects.c_axis_tilt_deg, effects.c_axis_azimuth_deg)
        .direction()
        .as_vec3()
}

/// Starts a drag of `handle` on `effects` as the material shows them, or `None` when the
/// material has no axis to orient (or no Second Axis for the Second Axis handle).
///
/// `_point` is the press point in the pick frame (as [`AxisDrag::effects_at`] takes it); the
/// drag reads every pointer position absolutely, so the press itself seeds nothing.
#[must_use]
pub fn begin(
    handle: AxisHandle,
    effects: &StoneRenderEffects,
    material: &GemMaterial,
    view: &AxisView,
    length: f32,
    _point: (f32, f32),
    gesture_now: Duration,
) -> Option<AxisDrag> {
    let axes = crystal_axis::effective_axes(effects, material)?;
    let shown = match handle {
        AxisHandle::Axis => axes.gamma,
        AxisHandle::Second => axes.alpha?,
    };
    let tip = upper_end(shown) * handle_radius(handle, length);
    Some(AxisDrag {
        handle,
        start: *effects,
        near: handle_is_near(view, tip),
        gesture_now,
    })
}

/// The unit direction the pointer (pick-frame point `(px, py)`) asks for, on the sphere of
/// `radius` the handle moves on; `near` and `depth_sign` are the handle's side at the press.
///
/// `(px, py)` is a pick-frame point, as a caller's logical-to-pick mapping gives it; the
/// view's `offset` is not applied.
#[must_use]
pub(super) fn direction_at(
    view: &AxisView,
    radius: f32,
    near: bool,
    depth_sign: f32,
    (px, py): (f32, f32),
) -> Option<Vec3> {
    match view {
        AxisView::Camera { camera, size, .. } => {
            let ray = unproject(camera, ScreenPoint::new(px, py), *size);
            // Ray against the sphere of `radius` about the origin.
            let b = ray.origin.dot(ray.dir);
            let c = radius.mul_add(-radius, ray.origin.length_squared());
            let disc = b.mul_add(b, -c);
            if disc < 0.0 {
                // Missed: the point of the ray nearest the centre, scaled onto the sphere.
                let nearest = ray.origin - ray.dir * b;
                return nearest.try_normalize();
            }
            let root = disc.sqrt();
            let hits = [(-b - root, true), (-b + root, false)];
            let points: Vec<(Vec3, bool)> = hits
                .iter()
                .map(|(t, is_near)| ((ray.origin + ray.dir * *t) / radius, *is_near))
                .collect();
            // The handle is the upper end of a line: prefer a hit with y >= 0, and on the side
            // it started on.
            let upper: Vec<&(Vec3, bool)> = points.iter().filter(|(p, _)| p.y >= 0.0).collect();
            let pool: Vec<&(Vec3, bool)> = if upper.is_empty() {
                points.iter().collect()
            } else {
                upper
            };
            pool.iter()
                .find(|(_, is_near)| *is_near == near)
                .or_else(|| pool.first())
                .map(|(p, _)| *p)
        }
        AxisView::Profile {
            center,
            scale: panel_scale,
            offset: _,
        } => {
            let u = (px - center.0) / (panel_scale * radius);
            let v = (center.1 - py) / (panel_scale * radius);
            let flat = u.mul_add(u, v * v).min(1.0);
            let z = (1.0 - flat).sqrt() * depth_sign;
            let planar = Vec3::new(u, v, z);
            planar.try_normalize()
        }
    }
}

/// The Second Axis turn, in degrees in `[0, 180)`, that brings the completion of `gamma` (turn
/// zero) onto `direction`.
///
/// It is seen in the plane perpendicular to `gamma`; `None` when `direction` lies along `gamma`.
/// A turn within [`MIN_COPIED_TURN_DEG`] of a half turn reads as zero: the second axis is a
/// line.
#[must_use]
pub(super) fn second_turn_deg(gamma: Vec3, direction: Vec3) -> Option<f32> {
    let reference = alpha_axis_from_turn(gamma, 0.0);
    // A pointer (nearly) along the Crystal Axis names no direction in the plane: the rounding
    // residue of removing the axis component must not count as one.
    let in_plane = direction - gamma * direction.dot(gamma);
    if in_plane.length_squared() <= 1e-8 * direction.length_squared() {
        return None;
    }
    let v = in_plane.try_normalize()?;
    let turn = gamma
        .dot(reference.cross(v))
        .atan2(reference.dot(v))
        .to_degrees()
        .rem_euclid(180.0);
    Some(if turn >= 180.0 - MIN_COPIED_TURN_DEG {
        0.0
    } else {
        turn
    })
}
