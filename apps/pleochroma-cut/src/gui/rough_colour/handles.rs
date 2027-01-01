//! The 3D handles of a color zone in the Rough Planner's rough view.
//!
//! Window-free: this module knows zones, a camera and pixels, nothing about Slint. The planner's
//! view (`gui::rough_plan::zoning_hooks`) draws what [`overlay`] returns, hit-tests with
//! [`pick_handle`] and turns a drag into a zone edit with [`drag_edit`]; the wizard
//! (`wizard::actions`) applies that edit with `apply_with_locks`, so a handle drag is exactly a
//! sequence of `ZoneEdit`s and a locked parameter has no handle.
//!
//! # Handles of the selected zone
//!
//! | shape | handles |
//! |---|---|
//! | half space | offset (on the plane, nearest to the middle of the rough; moves along the normal), normal arrow tip |
//! | slab | lower and upper offset (each on its plane, nearest to the middle of the rough; along the normal), normal arrow tip |
//! | cylinder, prism | axis point, axis arrow tip, outer radius (inner when it is not 0) |
//! | sector | axis point, axis arrow tip, start angle and end angle |
//! | mesh shell | none |
//!
//! The arrow tip is dragged freely in the plane facing the camera and sets the direction to
//! "foot to tip"; the axis point is dragged the same way; offsets and radii move along a fixed
//! 3D line and the pointer's travel is projected on that line's picture; an angle moves along
//! the tangent of its circle, one radian per radius of travel. The arrow of a half space or
//! slab turns the plane about the foot of the arrow (`ZoneEdit::TurnPlane`), so the offsets
//! change with the normal; it is not offered while an offset of the plane is locked. The gesture
//! is relative to where it started, so the mapping from pixels to value is fixed for the whole
//! drag.
//!
//! This repeats the pattern of the Solid viewport's handles (`gui::editor::manipulate`: a hit
//! radius around each handle, a gesture that stays relative to its start, one undo step per
//! gesture) but not their code, which is bound to tiers and the solid preview.

use glam::{DVec3, Vec3};
use pleochroma::optics::{
    raytracer::Camera,
    zoning::{ZoneShape, ZonedAbsorption, axis_reference},
};
use pleochroma_cut_core::rough_plan::colour_fit::zones::{ZoneEdit, ZoneLocks, ZoneParameter};
use pleochroma_solid::raster::project_point;

/// How close, in logical pixels, the pointer must be to a handle to grab it.
pub const HIT_RADIUS_PX: f32 = 9.0;

/// The radius of a drawn handle marker, in logical pixels.
pub const MARKER_RADIUS_PX: f32 = 5.0;

/// The length of an arrow, as a share of the rough's extent.
const ARROW_FRACTION: f64 = 0.3;

/// The radius at which the angle handles of a sector sit, as a share of the rough's extent.
const SECTOR_RADIUS_FRACTION: f64 = 0.4;

/// How far, in world units, a probe moves to measure pixels per millimetre.
const PROBE_WORLD: f64 = 0.05;

/// What a handle changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandleKind {
    /// The tip of the axis (or normal) arrow.
    Axis,
    /// The axis point of a cylinder, prism or sector.
    AxisPoint,
    /// The offset of a half space.
    Offset,
    /// The lower offset of a slab.
    OffsetMin,
    /// The upper offset of a slab.
    OffsetMax,
    /// The inner radius.
    InnerRadius,
    /// The outer radius.
    OuterRadius,
    /// The start angle of a sector.
    AngleFrom,
    /// The end angle of a sector.
    AngleTo,
}

impl HandleKind {
    /// What the hint strip says while the pointer is over (or drags) the handle.
    #[must_use]
    pub const fn hint(self) -> &'static str {
        match self {
            Self::Axis => "Drag to turn the zone's axis or normal",
            Self::AxisPoint => "Drag to move the zone's axis",
            Self::Offset => "Drag to move the zone's plane",
            Self::OffsetMin => "Drag to move the zone's lower plane",
            Self::OffsetMax => "Drag to move the zone's upper plane",
            Self::InnerRadius => "Drag to change the zone's inner radius",
            Self::OuterRadius => "Drag to change the zone's outer radius",
            Self::AngleFrom => "Drag to turn the start of the wedge",
            Self::AngleTo => "Drag to turn the end of the wedge",
        }
    }
}

/// How dragging a handle changes the zone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Drag {
    /// The handle moves along `axis` (a unit vector, mm frame); `parameter` changes by `per_mm`
    /// for every millimetre of travel along it.
    Along {
        /// The line the handle moves on.
        axis: DVec3,
        /// The parameter it sets.
        parameter: ZoneParameter,
        /// The parameter's value when the drag starts.
        start: f64,
        /// Parameter units per millimetre of travel.
        per_mm: f64,
    },
    /// The handle moves in the plane facing the camera: the zone's axis point.
    Point,
    /// The tip of an arrow whose foot stays at `foot` moves in the plane facing the camera; the
    /// direction becomes foot to tip.
    Tip {
        /// The foot of the arrow, mm.
        foot: DVec3,
    },
    /// The tip of the arrow of a half space or slab moves in the plane facing the camera: the
    /// plane turns about `foot` and its normal becomes foot to tip.
    Turn {
        /// The foot of the arrow, a point of the plane, mm.
        foot: DVec3,
    },
}

/// One handle of the selected zone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Handle {
    /// The zone it belongs to (1-based).
    pub zone: usize,
    /// What it is.
    pub kind: HandleKind,
    /// Where it is, in the rough frame, mm.
    pub position: DVec3,
    /// How a drag changes the zone.
    pub drag: Drag,
}

/// Where the rough is and how large: what the handles are placed by.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoughReach {
    /// The point the handles of a plane stand nearest to: the middle of the rough, mm.
    pub anchor: DVec3,
    /// The longest side of the rough, mm.
    pub extent_mm: f64,
}

/// The point of the plane `normal . p = offset` that is nearest to `anchor`.
fn foot_on(anchor: DVec3, normal: DVec3, offset: f64) -> DVec3 {
    anchor + normal * (offset - normal.dot(anchor))
}

/// The handles of zone `zone` (1-based) of `zoned`, for a rough of `reach`. A parameter that is
/// locked has no handle; an unknown zone has none.
#[must_use]
pub fn handles_for(
    zoned: &ZonedAbsorption,
    locks: &ZoneLocks,
    zone: usize,
    reach: RoughReach,
) -> Vec<Handle> {
    let Some(entry) = zone.checked_sub(1).and_then(|i| zoned.zones.get(i)) else {
        return Vec::new();
    };
    let extent = if reach.extent_mm.is_finite() && reach.extent_mm > 0.0 {
        reach.extent_mm
    } else {
        10.0
    };
    let arrow = ARROW_FRACTION * extent;
    let free = |parameter: ZoneParameter| !locks.is_locked(zone, parameter);
    let mut out = Vec::new();
    let mut push = |kind: HandleKind, position: DVec3, drag: Drag| {
        out.push(Handle {
            zone,
            kind,
            position,
            drag,
        });
    };
    match &entry.shape {
        ZoneShape::HalfSpace { normal, offset } => {
            half_space_handles(&mut push, &free, reach.anchor, *normal, *offset, arrow);
        }
        ZoneShape::Slab {
            normal,
            offset_min,
            offset_max,
        } => {
            let offsets = (*offset_min, *offset_max);
            slab_handles(&mut push, &free, reach.anchor, *normal, offsets, arrow);
        }
        ZoneShape::CoaxialCylinder {
            axis_point,
            axis_dir,
            r_in,
            r_out,
        } => {
            axis_handles(&mut push, &free, *axis_point, *axis_dir, arrow);
            let (u, _) = axis_reference(*axis_dir);
            radius_handles(&mut push, &free, *axis_point, u, *r_in, *r_out);
        }
        ZoneShape::CoaxialPrism {
            axis_point,
            axis_dir,
            r_in,
            r_out,
            phase,
            ..
        } => {
            axis_handles(&mut push, &free, *axis_point, *axis_dir, arrow);
            let (u, v) = axis_reference(*axis_dir);
            let side = u * phase.cos() + v * phase.sin();
            radius_handles(&mut push, &free, *axis_point, side, *r_in, *r_out);
        }
        ZoneShape::Sector {
            axis_point,
            axis_dir,
            angle_from,
            angle_to,
        } => {
            axis_handles(&mut push, &free, *axis_point, *axis_dir, arrow);
            let radius = SECTOR_RADIUS_FRACTION * extent;
            let edges = (*angle_from, *angle_to);
            angle_handles(&mut push, &free, (*axis_point, *axis_dir), edges, radius);
        }
        ZoneShape::MeshShell { .. } => {}
    }
    out
}

/// The offset handle and the normal arrow of a half space.
fn half_space_handles(
    push: &mut impl FnMut(HandleKind, DVec3, Drag),
    free: &impl Fn(ZoneParameter) -> bool,
    anchor: DVec3,
    normal: DVec3,
    offset: f64,
    arrow: f64,
) {
    let foot = foot_on(anchor, normal, offset);
    if free(ZoneParameter::Offset) {
        push(
            HandleKind::Offset,
            foot,
            Drag::Along {
                axis: normal,
                parameter: ZoneParameter::Offset,
                start: offset,
                per_mm: 1.0,
            },
        );
    }
    if free(ZoneParameter::Direction) && free(ZoneParameter::Offset) {
        push(HandleKind::Axis, foot + normal * arrow, Drag::Turn { foot });
    }
}

/// The two offset handles and the normal arrow of a slab (`offsets` is `(min, max)`).
fn slab_handles(
    push: &mut impl FnMut(HandleKind, DVec3, Drag),
    free: &impl Fn(ZoneParameter) -> bool,
    anchor: DVec3,
    normal: DVec3,
    offsets: (f64, f64),
    arrow: f64,
) {
    let (offset_min, offset_max) = offsets;
    if free(ZoneParameter::OffsetMin) {
        push(
            HandleKind::OffsetMin,
            foot_on(anchor, normal, offset_min),
            Drag::Along {
                axis: normal,
                parameter: ZoneParameter::OffsetMin,
                start: offset_min,
                per_mm: 1.0,
            },
        );
    }
    if free(ZoneParameter::OffsetMax) {
        push(
            HandleKind::OffsetMax,
            foot_on(anchor, normal, offset_max),
            Drag::Along {
                axis: normal,
                parameter: ZoneParameter::OffsetMax,
                start: offset_max,
                per_mm: 1.0,
            },
        );
    }
    if free(ZoneParameter::Direction)
        && free(ZoneParameter::OffsetMin)
        && free(ZoneParameter::OffsetMax)
    {
        let foot = foot_on(anchor, normal, offset_min.midpoint(offset_max));
        push(HandleKind::Axis, foot + normal * arrow, Drag::Turn { foot });
    }
}

/// The two edge handles of a sector (`axis` is `(axis_point, axis_dir)`, `edges` the angles
/// `(from, to)`), `radius` mm from the axis point.
fn angle_handles(
    push: &mut impl FnMut(HandleKind, DVec3, Drag),
    free: &impl Fn(ZoneParameter) -> bool,
    axis: (DVec3, DVec3),
    edges: (f64, f64),
    radius: f64,
) {
    let (axis_point, axis_dir) = axis;
    let (u, v) = axis_reference(axis_dir);
    for (kind, parameter, angle) in [
        (HandleKind::AngleFrom, ZoneParameter::AngleFrom, edges.0),
        (HandleKind::AngleTo, ZoneParameter::AngleTo, edges.1),
    ] {
        if !free(parameter) {
            continue;
        }
        let radial = u * angle.cos() + v * angle.sin();
        let tangent = v * angle.cos() - u * angle.sin();
        push(
            kind,
            axis_point + radial * radius,
            Drag::Along {
                axis: tangent,
                parameter,
                start: angle,
                per_mm: 1.0 / radius,
            },
        );
    }
}

/// The axis point and the axis arrow of a cylinder, prism or sector.
fn axis_handles(
    push: &mut impl FnMut(HandleKind, DVec3, Drag),
    free: &impl Fn(ZoneParameter) -> bool,
    axis_point: DVec3,
    axis_dir: DVec3,
    arrow: f64,
) {
    if free(ZoneParameter::AxisPoint) {
        push(HandleKind::AxisPoint, axis_point, Drag::Point);
    }
    if free(ZoneParameter::Direction) {
        push(
            HandleKind::Axis,
            axis_point + axis_dir * arrow,
            Drag::Tip { foot: axis_point },
        );
    }
}

/// The radius handles of a cylinder or prism: `side` is the unit direction they move along.
fn radius_handles(
    push: &mut impl FnMut(HandleKind, DVec3, Drag),
    free: &impl Fn(ZoneParameter) -> bool,
    axis_point: DVec3,
    side: DVec3,
    r_in: f64,
    r_out: f64,
) {
    if free(ZoneParameter::ROut) {
        push(
            HandleKind::OuterRadius,
            axis_point + side * r_out,
            Drag::Along {
                axis: side,
                parameter: ZoneParameter::ROut,
                start: r_out,
                per_mm: 1.0,
            },
        );
    }
    // At 0 the inner handle would sit on the axis point; the number panel sets a first inner
    // radius.
    if r_in > 0.0 && free(ZoneParameter::RIn) {
        push(
            HandleKind::InnerRadius,
            axis_point + side * r_in,
            Drag::Along {
                axis: side,
                parameter: ZoneParameter::RIn,
                start: r_in,
                per_mm: 1.0,
            },
        );
    }
}

/// The rough view's camera and size, and the map from the rough frame (mm) to the view's world
/// units: `world = (mm - centre) * scale`.
#[derive(Clone, Copy)]
pub struct ViewMap<'a> {
    /// The camera of the frame.
    pub camera: &'a Camera,
    /// The size the screen coordinates are in (pixels of the frame or logical pixels: whatever
    /// the caller's cursor is in).
    pub size: (u32, u32),
    /// The centre of the rough frame that is the world origin, mm.
    pub centre: DVec3,
    /// World units per millimetre.
    pub scale: f64,
}

impl ViewMap<'_> {
    /// A point of the rough frame in world units.
    #[must_use]
    pub fn world(&self, mm: DVec3) -> Vec3 {
        ((mm - self.centre) * self.scale).as_vec3()
    }

    /// The screen position of a point of the rough frame, `None` behind the camera.
    #[must_use]
    pub fn screen(&self, mm: DVec3) -> Option<(f32, f32)> {
        project_point(self.camera, self.world(mm), self.size.0, self.size.1).map(|p| (p.0, p.1))
    }

    /// The same map for a different frame size (a camera ray is the same in any size).
    #[must_use]
    pub const fn with_size(self, size: (u32, u32)) -> Self {
        Self { size, ..self }
    }

    /// Millimetres of the rough frame for one world unit.
    fn probe_mm(&self) -> f64 {
        PROBE_WORLD / self.scale
    }

    /// The camera's right and up directions as unit vectors (the frame is not rotated or
    /// scaled differently per axis, so directions are the same in mm and in world units).
    fn right_up(&self) -> (DVec3, DVec3) {
        (self.camera.right.as_dvec3(), self.camera.up.as_dvec3())
    }
}

/// The handle nearest to `cursor` within `radius` pixels (the first of equals), as an index into
/// `handles`.
#[must_use]
pub fn pick_handle(
    view: &ViewMap<'_>,
    handles: &[Handle],
    cursor: (f32, f32),
    radius: f32,
) -> Option<usize> {
    let mut best: Option<(f32, usize)> = None;
    for (index, handle) in handles.iter().enumerate() {
        let Some(at) = view.screen(handle.position) else {
            continue;
        };
        let distance = (at.0 - cursor.0).hypot(at.1 - cursor.1);
        if distance <= radius && best.is_none_or(|(nearest, _)| distance < nearest) {
            best = Some((distance, index));
        }
    }
    best.map(|(_, index)| index)
}

/// Pixels on the screen per millimetre along the direction `axis` at `at` (a vector in pixels),
/// or `None` when the point or its probe is behind the camera.
fn pixels_per_mm(view: &ViewMap<'_>, at: DVec3, axis: DVec3) -> Option<(f64, f64)> {
    let probe = view.probe_mm();
    let a = view.screen(at)?;
    let b = view.screen(at + axis * probe)?;
    Some((f64::from(b.0 - a.0) / probe, f64::from(b.1 - a.1) / probe))
}

/// How far, in millimetres, a cursor travel of `(dx, dy)` pixels moves a point on the line
/// through `at` along `axis`.
fn travel_along(view: &ViewMap<'_>, at: DVec3, axis: DVec3, dx: f64, dy: f64) -> Option<f64> {
    let (sx, sy) = pixels_per_mm(view, at, axis)?;
    let length_squared = sx.mul_add(sx, sy * sy);
    if length_squared < 1e-12 {
        return None;
    }
    Some(dx.mul_add(sx, dy * sy) / length_squared)
}

/// How far, in the rough frame, a cursor travel of `(dx, dy)` pixels moves a point at `at` in the
/// plane facing the camera.
fn travel_in_plane(view: &ViewMap<'_>, at: DVec3, dx: f64, dy: f64) -> Option<DVec3> {
    let (right, up) = view.right_up();
    let (rx, ry) = pixels_per_mm(view, at, right)?;
    let pixels_per_mm = rx.hypot(ry);
    if pixels_per_mm < 1e-9 {
        return None;
    }
    // Screen y grows downwards, the camera's up vector upwards.
    Some(right * (dx / pixels_per_mm) - up * (dy / pixels_per_mm))
}

/// The zone edit that dragging `handle` from `start` to `cursor` (both in the pixels of `view`)
/// asks for.
///
/// `None` when the mapping is degenerate (the handle is behind the camera, or an
/// axis points at it). `start` is where the pointer went down; the edit is always relative to the
/// handle's position at that time, so applying it to the zoning from before the drag gives the
/// zoning under the pointer.
#[must_use]
pub fn drag_edit(
    view: &ViewMap<'_>,
    handle: &Handle,
    start: (f32, f32),
    cursor: (f32, f32),
) -> Option<ZoneEdit> {
    let dx = f64::from(cursor.0 - start.0);
    let dy = f64::from(cursor.1 - start.1);
    match handle.drag {
        Drag::Along {
            axis,
            parameter,
            start: value,
            per_mm,
        } => {
            let moved = travel_along(view, handle.position, axis, dx, dy)?;
            let mut next = moved.mul_add(per_mm, value);
            if matches!(parameter, ZoneParameter::RIn | ZoneParameter::ROut) {
                next = next.max(0.0);
            }
            Some(ZoneEdit::SetParameter {
                zone: handle.zone,
                parameter,
                value: next,
            })
        }
        Drag::Point => {
            let moved = travel_in_plane(view, handle.position, dx, dy)?;
            Some(ZoneEdit::SetAxisPoint {
                zone: handle.zone,
                point: handle.position + moved,
            })
        }
        Drag::Tip { foot } => {
            let moved = travel_in_plane(view, handle.position, dx, dy)?;
            let direction = handle.position + moved - foot;
            (direction.length() > 1e-9).then_some(ZoneEdit::SetDirection {
                zone: handle.zone,
                direction,
            })
        }
        Drag::Turn { foot } => {
            let moved = travel_in_plane(view, handle.position, dx, dy)?;
            let direction = handle.position + moved - foot;
            (direction.length() > 1e-9).then_some(ZoneEdit::TurnPlane {
                zone: handle.zone,
                direction,
                about: foot,
            })
        }
    }
}

// --- Drawing ---------------------------------------------------------------------------------

/// A line segment of the overlay, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    /// Start.
    pub from: (f32, f32),
    /// End.
    pub to: (f32, f32),
}

/// A handle marker of the overlay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Marker {
    /// Centre, pixels.
    pub at: (f32, f32),
    /// Whether the pointer is over it or drags it.
    pub lit: bool,
}

/// What to draw for a set of handles: arrow shafts from the foot to the tip, and a marker per
/// handle.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Overlay {
    /// The shafts.
    pub segments: Vec<Segment>,
    /// The markers.
    pub markers: Vec<Marker>,
}

/// The overlay of `handles` seen through `view`; `lit` is the index of the handle the pointer is
/// over or drags.
#[must_use]
pub fn overlay(view: &ViewMap<'_>, handles: &[Handle], lit: Option<usize>) -> Overlay {
    let mut out = Overlay::default();
    for (index, handle) in handles.iter().enumerate() {
        let Some(at) = view.screen(handle.position) else {
            continue;
        };
        if let Drag::Tip { foot } | Drag::Turn { foot } = handle.drag
            && let Some(from) = view.screen(foot)
        {
            out.segments.push(Segment { from, to: at });
        }
        out.markers.push(Marker {
            at,
            lit: lit == Some(index),
        });
    }
    out
}

/// Draws `overlay` into an RGBA8 buffer of `width` x `height` pixels in `colour`. `scale` is the
/// buffer's pixels per overlay pixel (the overlay is in logical pixels, the frame in physical
/// ones).
///
/// Pixels outside the buffer are skipped.
///
/// # Panics
///
/// Never in practice: a pixel's coordinates are checked to lie inside the buffer before they
/// are converted to an index.
pub fn draw_overlay(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    overlay: &Overlay,
    colour: [u8; 3],
    scale: f32,
) {
    let mut put = |x: i64, y: i64, rgb: [u8; 3]| {
        if x < 0 || y < 0 || x >= i64::from(width) || y >= i64::from(height) {
            return;
        }
        let (px, py) = (
            usize::try_from(x).expect("x checked non-negative above"),
            usize::try_from(y).expect("y checked non-negative above"),
        );
        let at = (py * width as usize + px) * 4;
        if let Some(pixel) = rgba.get_mut(at..at + 4) {
            pixel[..3].copy_from_slice(&rgb);
            pixel[3] = 0xff;
        }
    };
    let (buffer_w, buffer_h) = (width as f32, height as f32);
    for segment in &overlay.segments {
        let (from, to) = (scaled(segment.from, scale), scaled(segment.to, scale));
        // Only the part inside the buffer is walked: a segment that runs far outside (a point
        // near the camera projects to a huge coordinate) costs at most the buffer's extent.
        let Some((t0, t1)) = clip_segment(from, to, buffer_w, buffer_h) else {
            continue;
        };
        // The walk runs in f64: the clip parameters of a segment millions of pixels long
        // need more than f32's 24 bits.
        let (from_x, from_y) = (f64::from(from.0), f64::from(from.1));
        let (run_x, run_y) = (f64::from(to.0) - from_x, f64::from(to.1) - from_y);
        let at = |t: f64| (run_x.mul_add(t, from_x), run_y.mul_add(t, from_y));
        let (start, end) = (at(t0), at(t1));
        let steps = pleochroma::cast::f64_to_i64(
            (end.0 - start.0)
                .abs()
                .max((end.1 - start.1).abs())
                .ceil()
                .max(1.0),
        );
        for step in 0..=steps {
            let t = step as f64 / steps as f64;
            put(
                pleochroma::cast::f64_to_i64((end.0 - start.0).mul_add(t, start.0).round()),
                pleochroma::cast::f64_to_i64((end.1 - start.1).mul_add(t, start.1).round()),
                colour,
            );
        }
    }
    let radius = MARKER_RADIUS_PX * scale;
    let reach = i64::from(pleochroma::cast::f32_to_i32(radius.ceil())) + 1;
    for marker in &overlay.markers {
        let centre = scaled(marker.at, scale);
        // A marker whose disc cannot touch the buffer is dropped (and a saturated or non-finite
        // centre never reaches the offset arithmetic below).
        let reach_f = reach as f32;
        if !(centre.0.is_finite() && centre.1.is_finite())
            || centre.0 < -reach_f
            || centre.1 < -reach_f
            || centre.0 > buffer_w + reach_f
            || centre.1 > buffer_h + reach_f
        {
            continue;
        }
        let fill = if marker.lit { [255, 255, 255] } else { colour };
        let (centre_x, centre_y) = (
            i64::from(pleochroma::cast::f32_to_i32(centre.0.round())),
            i64::from(pleochroma::cast::f32_to_i32(centre.1.round())),
        );
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let distance = (dx as f32).hypot(dy as f32);
                let x = centre_x + dx;
                let y = centre_y + dy;
                if distance <= radius - 1.0 {
                    put(x, y, fill);
                } else if distance <= radius {
                    // A dark ring so a marker shows on a light picture too.
                    put(x, y, [16, 18, 24]);
                }
            }
        }
    }
}

fn scaled(point: (f32, f32), scale: f32) -> (f32, f32) {
    (point.0 * scale, point.1 * scale)
}

/// The parameter range `t0..=t1` of the part of a segment inside a rectangle.
///
/// The range is of `from + t * (to - from)`, the rectangle is `0..=width` x `0..=height`. It is
/// `None` when none of the segment is inside or an end is not finite:
/// the drawing walks that part only.
#[must_use]
pub fn clip_segment(
    from: (f32, f32),
    to: (f32, f32),
    width: f32,
    height: f32,
) -> Option<(f64, f64)> {
    if ![from.0, from.1, to.0, to.1].iter().all(|v| v.is_finite()) {
        return None;
    }
    // In f64: at 1e9 pixels an f32 parameter near 0.5 is 119 pixels coarse, which put the
    // clipped ends off the buffer's edges by that much.
    let (from, to) = (
        (f64::from(from.0), f64::from(from.1)),
        (f64::from(to.0), f64::from(to.1)),
    );
    let (width, height) = (f64::from(width), f64::from(height));
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (p, q) in [
        (-dx, from.0),
        (dx, width - from.0),
        (-dy, from.1),
        (dy, height - from.1),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
            continue;
        }
        let r = q / p;
        if p < 0.0 {
            if r > t1 {
                return None;
            }
            t0 = t0.max(r);
        } else {
            if r < t0 {
                return None;
            }
            t1 = t1.min(r);
        }
    }
    (t0 <= t1).then_some((t0, t1))
}

#[cfg(test)]
mod tests;
