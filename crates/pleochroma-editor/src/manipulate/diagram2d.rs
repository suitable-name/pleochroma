//! The angle, depth and index drag handles in the 2D Diagram view.
//!
//! The Diagram view draws three orthographic panels (crown, pavilion, profile) from the
//! stone's mesh, so a handle there is the same lever as in the 3D views, seen through a
//! different projection: [`panel_handles`] projects the facet's three tangent directions
//! with the panel's own projection ([`pleochroma_solid::diagram2d::project_point`]) and
//! fills the same [`HandleLayout`] the 3D code does. Everything downstream -- the
//! pixels-to-units drag mapping ([`drag_value`](super::drag_value)), snapping
//! ([`SnapMode`](super::SnapMode)), the edit intent queue and the one-undo-step gesture --
//! is shared with the 3D handles.
//!
//! # What each panel offers
//!
//! - **Crown and pavilion** (looking down or up the stone's axis): the facet's angle and
//!   depth handles both point along the radius through the facet, the angle handle with a
//!   length of `cos(angle)` and the depth handle `sin(angle)` of a unit lever, so a very
//!   steep facet (angle near 90 degrees) has no angle handle and a very flat one (near the
//!   table) has no depth handle: the projected lever would be shorter than
//!   [`MIN_FORESHORTENING`] of its true length. The tips are drawn at fixed fractions of
//!   the panel's wheel radius, the depth tip beyond the angle tip, so the two markers never
//!   sit on top of each other; a lever that would reach outside the panel's clip rectangle
//!   (less a margin for its marker) is shortened, and when even its shortest length leaves
//!   the panel the angle and depth tips are turned to the inward side, `-dir`, at the same
//!   lengths. The index handle is the tangent of the wheel at the facet; dragging it turns
//!   the tier about the panel centre ([`IndexRotation`]). A tier without index-wheel
//!   positions, a facet on the axis (a table or a culet) and a facet whose centroid lies
//!   too close to the axis for the turn to have a usable gain offer no index handle.
//! - **Profile** (the side elevation): only a facet seen edge-on, whose normal has
//!   `|z| <=` [`EDGE_ON_MAX_NORMAL_Z`], is a line there. Its angle and depth handles are
//!   the projections of the angle and depth levers; they point at least 90 degrees apart:
//!   perpendicular at azimuth 0 and 180 degrees, opposite when the facet faces the
//!   viewer. Each lever is fitted on its own, so with opposite levers the two tips can
//!   land on the same pixel when an anchor near the panel edge turns one handle inward.
//!   There is no index wheel in the profile.
//!
//! A handle that fits on neither side of its anchor is not offered.
//!
//! # The index wheel and its index offset
//!
//! The diagram's wheel and `FacetMap` put a facet at the azimuth `2 pi (index + offset) /
//! teeth`, the offset being the design's gear index offset (in teeth). [`facet_frame`] builds the facet frame with that azimuth (the 3D frame builder
//! takes the plain index), so the handles sit on the facet the panel drew.
//!
//! # Frozen mapping
//!
//! The diagram refits its scale on every replan. A drag keeps the [`HandleLayout`] it
//! started with (`DragStart::layout`) and, for the index handle, the centre of the panel at
//! the press ([`IndexRotation`]), so the mapping does not move under the pointer.

use super::{
    frame::FacetFrame,
    handles::{HandleAvailability, HandleLayout, MIN_INDEX_RADIUS_FRACTION},
    projection::ScreenPoint,
};
use glam::Vec3;
use pleochroma_cut_core::ConstraintTier;
use pleochroma_solid::diagram2d::{DiagramLayout, PanelKind, PanelLayout, project_point};

/// A handle whose projected unit lever is shorter than this fraction of its length is not
/// offered.
///
/// Such a lever points (almost) along the view axis, so a pixel of drag would mean a huge
/// change of its quantity.
pub const MIN_FORESHORTENING: f32 = 0.15;

/// A facet counts as seen edge-on in the profile panel (a line, not an area) when the `z`
/// component of its unit normal is at most this.
pub const EDGE_ON_MAX_NORMAL_Z: f32 = 0.2;

/// The angle handle's tip, as a fraction of the panel's wheel radius, from the anchor.
const ANGLE_TIP_FRACTION: f32 = 0.32;

/// The depth handle's tip fraction on a crown or pavilion panel: beyond the angle tip.
const DEPTH_TIP_FRACTION: f32 = 0.62;

/// The index handle's tip fraction (along the wheel's tangent).
const INDEX_TIP_FRACTION: f32 = 0.32;

/// No tip is nearer than this many pixels to the anchor, however small the panel.
const MIN_TIP_PX: f32 = 26.0;

/// On a crown or pavilion panel the depth tip is at least this far beyond the angle tip.
const MIN_TIP_GAP_PX: f32 = 28.0;

/// Every offered tip stays this many pixels inside the panel's clip rectangle, room for
/// its marker.
const TIP_MARGIN_PX: f32 = 10.0;

/// The wheel radius used when a panel reports a degenerate one.
const MIN_WHEEL_RADIUS_PX: f32 = 40.0;

/// A pointer nearer than this to the panel centre has no usable azimuth.
const MIN_ROTATION_RADIUS_PX: f32 = 4.0;

/// The handles of one facet on one panel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelHandles {
    /// The panel the handles sit on.
    pub panel: PanelKind,
    /// The handle layout in the frame's pixels. The tip of a handle the panel does not
    /// offer is NaN, so [`hit_test`](super::hit_test) never finds it.
    pub layout: HandleLayout,
    /// Which handles are offered.
    pub available: HandleAvailability,
    /// How the index handle turns the tier: `Some` on a crown or pavilion panel.
    pub rotation: Option<IndexRotation>,
}

/// The facet frame of `tier`'s facet at `index_on_gear` (`None` for a facet without one),
/// turned by its `cheater_offset_deg`, at the azimuth the diagram's wheel draws it.
///
/// That azimuth is `2 pi (index + offset) / teeth` plus the cheater offset, with the index
/// offset (in teeth, see [`DiagramLayout::gear_index_offset`]) and tooth count of `layout`.
/// [`FacetFrame::from_tier`] takes the plain index, which would put a design with a gear
/// index offset or a cheatered tier on a different facet than the one drawn; this frame's
/// normal is the drawn plane's ([`FacetFrame::from_drawn`]).
#[must_use]
pub fn facet_frame(
    tier: &ConstraintTier,
    index_on_gear: Option<f64>,
    cheater_offset_deg: f64,
    layout: &DiagramLayout,
    centroid: Vec3,
) -> FacetFrame {
    FacetFrame::from_drawn(
        tier,
        index_on_gear,
        cheater_offset_deg,
        layout.gear_index_offset,
        layout.gear_teeth,
        centroid,
    )
}

/// The screen length of a vector.
fn length(v: (f32, f32)) -> f32 {
    v.0.hypot(v.1)
}

/// `v` as a unit vector, `fallback` when it has no length.
fn unit(v: (f32, f32), fallback: (f32, f32)) -> (f32, f32) {
    let len = length(v);
    if len > 1e-6 {
        (v.0 / len, v.1 / len)
    } else {
        fallback
    }
}

/// How the world vector `v` (a direction) projects on `panel` at `centroid`: the pixel
/// offset of `centroid + v` from `centroid`.
fn screen_vector(panel: &PanelLayout, centroid: Vec3, v: Vec3) -> (f32, f32) {
    let from = project_point(centroid.as_dvec3(), panel);
    let to = project_point((centroid + v).as_dvec3(), panel);
    (to.0 - from.0, to.1 - from.1)
}

/// Whether `panel` can carry handles for a facet with unit normal `normal`: the panel
/// draws the facet, or (profile) sees it edge-on.
fn panel_carries(panel: PanelKind, normal: Vec3) -> bool {
    match panel {
        PanelKind::Crown | PanelKind::Pavilion => panel.shows(normal),
        PanelKind::Profile => normal.z.abs() <= EDGE_ON_MAX_NORMAL_Z,
    }
}

/// The tip `distance` pixels from `anchor` along the signed unit direction `dir`, NaN when
/// the handle is not offered.
const fn tip_at(anchor: ScreenPoint, dir: (f32, f32), distance: f32, offered: bool) -> ScreenPoint {
    if offered {
        ScreenPoint::new(
            dir.0.mul_add(distance, anchor.x),
            dir.1.mul_add(distance, anchor.y),
        )
    } else {
        ScreenPoint::new(f32::NAN, f32::NAN)
    }
}

/// A lever fitted inside a panel: the side its tip lies on (`1.0` outward, `-1.0` inward)
/// and its length in pixels.
#[derive(Clone, Copy)]
struct Fitted {
    /// The side of the anchor the tip lies on: `1.0` outward, `-1.0` inward.
    sign: f32,
    /// The distance in pixels from the anchor to the tip.
    length: f32,
}

/// The tip at a lever's fitted side and length, NaN when it did not fit.
const fn fitted_tip(anchor: ScreenPoint, dir: (f32, f32), fit: Option<Fitted>) -> ScreenPoint {
    match fit {
        Some(Fitted { sign, length }) => tip_at(anchor, (dir.0 * sign, dir.1 * sign), length, true),
        None => tip_at(anchor, dir, 0.0, false),
    }
}

/// The panel's clip rectangle inset by [`TIP_MARGIN_PX`] on every side, as `(min, max)`
/// pixels.
fn clip_rect(panel: &PanelLayout) -> (ScreenPoint, ScreenPoint) {
    let (left, top, right, bottom) = panel.clip;
    let min = glam::IVec2::new(left, top).as_vec2();
    let max = glam::IVec2::new(right, bottom).as_vec2();
    (
        ScreenPoint::new(min.x + TIP_MARGIN_PX, min.y + TIP_MARGIN_PX),
        ScreenPoint::new(max.x - TIP_MARGIN_PX, max.y - TIP_MARGIN_PX),
    )
}

/// Whether `p` lies inside `rect` (`(min, max)` pixels); a NaN coordinate lies outside.
const fn inside(p: ScreenPoint, rect: (ScreenPoint, ScreenPoint)) -> bool {
    let (min, max) = rect;
    p.x >= min.x && p.x <= max.x && p.y >= min.y && p.y <= max.y
}

/// The longest lever length in `shortest..=wanted` from `anchor` along `sign * dir` whose
/// tip lies inside `rect`, `None` when no such length exists.
fn fitted_length(
    anchor: ScreenPoint,
    dir: (f32, f32),
    sign: f32,
    wanted: f32,
    shortest: f32,
    rect: (ScreenPoint, ScreenPoint),
) -> Option<f32> {
    let (min, max) = rect;
    let (dx, dy) = (dir.0 * sign, dir.1 * sign);
    let mut near = f32::NEG_INFINITY;
    let mut far = f32::INFINITY;
    for (a, d, low, high) in [(anchor.x, dx, min.x, max.x), (anchor.y, dy, min.y, max.y)] {
        if d == 0.0 {
            if a < low || a > high {
                return None;
            }
        } else {
            let t0 = (low - a) / d;
            let t1 = (high - a) / d;
            near = near.max(t0.min(t1));
            far = far.min(t0.max(t1));
        }
    }
    let mut length = far.min(wanted);
    let mut tip = ScreenPoint::new(dx.mul_add(length, anchor.x), dy.mul_add(length, anchor.y));
    if !inside(tip, rect) {
        // The rectangle's boundary can round a hair outside in the tip's arithmetic: back
        // off a few units in the last place.
        length = f32::mul_add((length.abs() + 1.0) * 8.0, -f32::EPSILON, length);
        tip = ScreenPoint::new(dx.mul_add(length, anchor.x), dy.mul_add(length, anchor.y));
    }
    (length >= near.max(shortest) && inside(tip, rect)).then_some(length)
}

/// Fits a lever from `anchor` along `dir` inside `rect`: the [`Fitted`] side and the
/// longest length in `shortest..=wanted` whose tip lies inside, on the outward side (`1.0`)
/// first, else the same search on the inward side (`-1.0`); `None` when neither side fits.
/// The tip lies at `anchor` plus `sign * dir * length`.
fn fit_lever(
    anchor: ScreenPoint,
    dir: (f32, f32),
    wanted: f32,
    shortest: f32,
    rect: (ScreenPoint, ScreenPoint),
) -> Option<Fitted> {
    [1.0_f32, -1.0].into_iter().find_map(|sign| {
        fitted_length(anchor, dir, sign, wanted, shortest, rect)
            .map(|length| Fitted { sign, length })
    })
}

/// Fits the angle and depth levers inside `rect`: each lever's [`Fitted`] side and length,
/// `None` for a lever that does not fit on either side.
///
/// On a wheel panel the two levers share the radial ray, so the depth lever's fit picks the
/// side for the angle lever too: the depth tip never comes nearer than `angle_len` plus
/// [`MIN_TIP_GAP_PX`]. On the profile the levers point at least 90 degrees apart and each
/// is fitted on its own, so with opposite levers the two tips can land on the same pixel.
fn fit_angle_and_depth(
    anchor: ScreenPoint,
    offered: HandleAvailability,
    (angle_dir, depth_dir): ((f32, f32), (f32, f32)),
    (angle_len, depth_len): (f32, f32),
    on_wheel: bool,
    rect: (ScreenPoint, ScreenPoint),
) -> (Option<Fitted>, Option<Fitted>) {
    let depth_shortest = if on_wheel {
        angle_len + MIN_TIP_GAP_PX
    } else {
        MIN_TIP_PX
    };
    let depth = if offered.depth {
        fit_lever(anchor, depth_dir, depth_len, depth_shortest, rect)
    } else {
        None
    };
    let angle = match (offered.angle, on_wheel && offered.depth, depth) {
        (false, _, _) => None,
        (true, true, Some(fitted)) => {
            fitted_length(anchor, angle_dir, fitted.sign, angle_len, MIN_TIP_PX, rect).map(
                |length| Fitted {
                    sign: fitted.sign,
                    length,
                },
            )
        }
        _ => fit_lever(anchor, angle_dir, angle_len, MIN_TIP_PX, rect),
    };
    (angle, depth)
}

/// The handles of `frame`'s facet on `panel`, `None` when the panel does not carry the
/// facet at all (it is not drawn there, or not edge-on in the profile).
///
/// The result can still offer no handle ([`HandleAvailability::any`] is `false`): a facet
/// the panel draws but whose levers all point along the view axis or do not fit inside the
/// panel.
#[must_use]
pub fn panel_handles(frame: &FacetFrame, panel: &PanelLayout) -> Option<PanelHandles> {
    if !panel_carries(panel.kind, frame.normal) {
        return None;
    }
    let centroid = frame.centroid;
    let scale = panel.scale;
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let anchor_px = project_point(centroid.as_dvec3(), panel);
    let anchor = ScreenPoint::new(anchor_px.0, anchor_px.1);
    let angle_vec = screen_vector(panel, centroid, frame.tangent_theta());
    let depth_vec = screen_vector(panel, centroid, frame.normal);
    let index_vec = screen_vector(panel, centroid, frame.tangent_phi());
    let on_wheel = matches!(panel.kind, PanelKind::Crown | PanelKind::Pavilion);
    let wheel = if panel.wheel_radius_px.is_finite() {
        panel.wheel_radius_px.max(MIN_WHEEL_RADIUS_PX)
    } else {
        MIN_WHEEL_RADIUS_PX
    };
    let angle_len = (ANGLE_TIP_FRACTION * wheel).max(MIN_TIP_PX);
    let index_len = (INDEX_TIP_FRACTION * wheel).max(MIN_TIP_PX);
    // The wheel panels draw the centroid at its distance from the axis times the scale, so
    // the anchor's distance from the panel centre is the wheel radius in pixels.
    let wheel_radius_px = anchor.distance(ScreenPoint::new(panel.center_x, panel.center_y));
    let offered = HandleAvailability {
        angle: length(angle_vec) / scale >= MIN_FORESHORTENING,
        depth: length(depth_vec) / scale >= MIN_FORESHORTENING,
        index: on_wheel
            && !frame.turns_nothing()
            && wheel_radius_px >= MIN_INDEX_RADIUS_FRACTION * index_len,
    };
    // Crown and pavilion: the angle and depth levers share the radial direction, so the
    // depth tip goes beyond the angle tip. The profile's two point at least 90 degrees
    // apart.
    let depth_len = if on_wheel {
        (DEPTH_TIP_FRACTION * wheel).max(angle_len + MIN_TIP_GAP_PX)
    } else {
        angle_len
    };
    let angle_dir = unit(angle_vec, (0.0, -1.0));
    let depth_dir = unit(depth_vec, (1.0, 0.0));
    let index_dir = unit(index_vec, (1.0, 0.0));
    let rect = clip_rect(panel);
    let (angle_fit, depth_fit) = fit_angle_and_depth(
        anchor,
        offered,
        (angle_dir, depth_dir),
        (angle_len, depth_len),
        on_wheel,
        rect,
    );
    let index_fit = if offered.index {
        fit_lever(anchor, index_dir, index_len, MIN_TIP_PX, rect)
    } else {
        None
    };
    let available = HandleAvailability {
        angle: angle_fit.is_some(),
        depth: depth_fit.is_some(),
        index: index_fit.is_some(),
    };
    let radius = centroid.x.hypot(centroid.z);
    let tooth_arc = radius * std::f32::consts::TAU / frame.gear_teeth.max(1) as f32;
    let pixels_per_tooth = if available.index {
        length(index_vec) * tooth_arc
    } else {
        0.0
    };
    let layout = HandleLayout {
        anchor,
        angle_tip: fitted_tip(anchor, angle_dir, angle_fit),
        depth_tip: fitted_tip(anchor, depth_dir, depth_fit),
        index_tip: fitted_tip(anchor, index_dir, index_fit),
        angle_dir,
        depth_dir,
        index_dir,
        pixels_per_degree: length(angle_vec).to_radians(),
        pixels_per_mast_unit: length(depth_vec),
        pixels_per_tooth,
        index_turns: available.index,
        fitted: true,
    };
    let rotation = on_wheel.then_some(IndexRotation::new(
        ScreenPoint::new(panel.center_x, panel.center_y),
        panel.kind == PanelKind::Pavilion,
        frame.gear_teeth,
    ));
    Some(PanelHandles {
        panel: panel.kind,
        layout,
        available,
        rotation,
    })
}

/// The handles of `frame`'s facet on the first panel of `layout` that offers any.
///
/// The `preferred` panel (the one under the pointer) is tried first, then crown, pavilion and
/// profile. `None` when no panel does (the facet is not in the diagram, or every lever is
/// edge-on or fits nowhere inside its panel).
#[must_use]
pub fn place_handles(
    frame: &FacetFrame,
    layout: &DiagramLayout,
    preferred: Option<PanelKind>,
) -> Option<PanelHandles> {
    [
        preferred,
        Some(PanelKind::Crown),
        Some(PanelKind::Pavilion),
        Some(PanelKind::Profile),
    ]
    .into_iter()
    .flatten()
    .filter_map(|kind| layout.panel(kind))
    .find_map(|panel| panel_handles(frame, panel).filter(|handles| handles.available.any()))
}

/// The facets of `tier` to try as the handles' anchor, best first: the `remembered` facet
/// (the last one clicked) when it belongs to the tier, then the tier's own facets in order.
///
/// The Diagram view tries them in turn because a panel offers handles only for some facets
/// (the profile sees just the edge-on ones, a very steep facet has no angle handle on the
/// crown): the first candidate that carries any handle anchors them.
#[must_use]
pub fn candidate_facets(
    remembered: Option<u32>,
    tier: usize,
    facets_of_tier: &[u32],
    tier_of: impl Fn(u32) -> Option<usize>,
) -> Vec<u32> {
    let first = remembered.filter(|&id| tier_of(id) == Some(tier));
    first
        .into_iter()
        .chain(
            facets_of_tier
                .iter()
                .copied()
                .filter(|&id| Some(id) != first),
        )
        .collect()
}

/// The hit radius, in the frame's pixels, for a view zoomed by `zoom`.
///
/// The markers are drawn at a fixed size on screen, so a zoomed-in view grabs them within
/// the same screen distance, which is `1 / zoom` as far in the frame's own pixels.
#[must_use]
pub fn zoomed_hit_radius(radius_px: f32, zoom: f32) -> f32 {
    if zoom.is_finite() && zoom > 1.0 {
        radius_px / zoom
    } else {
        radius_px
    }
}

/// The index handle on a crown or pavilion panel: turning the tier about the panel centre.
///
/// The pointer's azimuth about the centre, relative to where the press was, is the turn of
/// the tier's facets about the stone's axis. One tooth is `2 pi / teeth` of it. The turn is
/// accumulated over consecutive pointer positions (each step unwrapped to at most half a
/// revolution), so a drag can go round the wheel more than once.
///
/// Crown panel: azimuth `phi` runs clockwise on screen, the same way the pointer's pixel
/// angle grows (pixel `y` points down). The pavilion panel is the mirror image: `phi` runs
/// counter-clockwise there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IndexRotation {
    center: ScreenPoint,
    mirrored: bool,
    gear_teeth: u32,
    /// The pointer's pixel angle at the previous update, `None` until a usable one.
    last_angle: Option<f32>,
    /// The accumulated turn of the facets' azimuth, in radians.
    turn: f64,
}

impl IndexRotation {
    /// A rotation about `center` for a wheel of `gear_teeth` teeth; `mirrored` for the
    /// pavilion panel.
    #[must_use]
    pub const fn new(center: ScreenPoint, mirrored: bool, gear_teeth: u32) -> Self {
        Self {
            center,
            mirrored,
            gear_teeth,
            last_angle: None,
            turn: 0.0,
        }
    }

    /// The panel centre the pointer turns about.
    #[must_use]
    pub const fn center(&self) -> ScreenPoint {
        self.center
    }

    /// The pointer's pixel angle about the centre, `None` too close to the centre to tell.
    fn angle_of(&self, pointer: ScreenPoint) -> Option<f32> {
        let (dx, dy) = self.center.delta_to(pointer);
        (dx.hypot(dy) >= MIN_ROTATION_RADIUS_PX).then(|| dy.atan2(dx))
    }

    /// Starts the turn at `pointer` (the press): no turn yet.
    pub fn begin(&mut self, pointer: ScreenPoint) {
        self.turn = 0.0;
        self.last_angle = self.angle_of(pointer);
    }

    /// Follows the pointer to `pointer` and returns the turn so far in whole teeth,
    /// positive toward higher index numbers.
    ///
    /// A pointer too close to the centre to have an azimuth leaves the turn as it was.
    pub fn teeth_at(&mut self, pointer: ScreenPoint) -> i64 {
        if let Some(angle) = self.angle_of(pointer) {
            if let Some(last) = self.last_angle {
                let step = wrap_half_turn(angle - last);
                let sign: f64 = if self.mirrored { -1.0 } else { 1.0 };
                self.turn = sign.mul_add(f64::from(step), self.turn);
            }
            self.last_angle = Some(angle);
        }
        let teeth = f64::from(self.gear_teeth.max(1));
        pleochroma::cast::f64_to_i64((self.turn * teeth / std::f64::consts::TAU).round())
    }
}

/// `delta` wrapped into `(-pi, pi]`.
fn wrap_half_turn(delta: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    let mut wrapped = delta % tau;
    if wrapped > std::f32::consts::PI {
        wrapped -= tau;
    } else if wrapped <= -std::f32::consts::PI {
        wrapped += tau;
    }
    wrapped
}
