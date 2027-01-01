//! The three drag handles of the selected facet -- angle, depth, index -- placed on the
//! pick frame, and hit-testing them.

use super::{
    frame::FacetFrame,
    projection::{ScreenPoint, ScreenSize, project},
};
use glam::Vec3;
use pleochroma::optics::raytracer::Camera;

/// How close (pixels) the pointer must be to a handle's tip to grab it.
pub const HANDLE_HIT_RADIUS_PX: f32 = 12.0;

/// The grab radius ([`HANDLE_HIT_RADIUS_PX`]) of handles drawn `handle_scale` times larger.
///
/// `1.0` is the normal size, `1.6` with Larger Handles (see
/// [`crate::preferences::LARGE_HANDLE_SCALE`]). The markers are drawn `handle_scale` times
/// larger, so what you see is what you can hit.
#[must_use]
pub const fn handle_hit_radius(handle_scale: f32) -> f32 {
    HANDLE_HIT_RADIUS_PX * handle_scale
}

/// The world-space step `pixels_per_mast_unit` is measured over. The measured pixels are
/// scaled by `1 / MAST_PROBE` (10) to give pixels per mast unit.
const MAST_PROBE: f32 = 0.1;

/// A handle shorter than this (pixels) on screen cannot be aimed: [`HandleLayout::usable`]
/// rejects it and `unit_dir` gives it a fallback direction.
const MIN_TIP_LENGTH_PX: f32 = 8.0;

/// A handle whose projected length is shorter than this share of the unforeshortened
/// handle length is too foreshortened to drag: a few pixels of travel would mean a
/// full-scale change. Scale free, so it holds at any raster size.
const MIN_FORESHORTENING: f32 = 0.3;

/// A facet whose centroid lies closer to the stone's axis than this share of the handle
/// length offers no index handle: turning the facet moves its plane too little to aim.
pub(super) const MIN_INDEX_RADIUS_FRACTION: f32 = 0.1;

/// Which of the three handles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HandleKind {
    /// Tilts the whole tier: changes its angle.
    Angle,
    /// Moves the whole tier in or out along its normal: changes its mast.
    Depth,
    /// Turns the whole tier around the index wheel: changes its index positions.
    Index,
}

/// Which of the three handles can be dragged.
///
/// A front end draws exactly these: a handle that is not among them is hidden and no press
/// reaches it. In a 3D view that is [`HandleLayout::draggable`]; on a Diagram panel it is
/// what the panel offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HandleAvailability {
    /// The angle handle can be dragged here.
    pub angle: bool,
    /// The depth handle can be dragged here.
    pub depth: bool,
    /// The index handle can be dragged here (not for a tier without index-wheel positions,
    /// a facet on the axis or a facet too near the axis to turn for a usable gain).
    pub index: bool,
}

impl HandleAvailability {
    /// All three handles.
    pub const ALL: Self = Self {
        angle: true,
        depth: true,
        index: true,
    };

    /// Whether `kind`'s handle is offered.
    #[must_use]
    pub const fn offers(self, kind: HandleKind) -> bool {
        match kind {
            HandleKind::Angle => self.angle,
            HandleKind::Depth => self.depth,
            HandleKind::Index => self.index,
        }
    }

    /// Whether any handle is offered.
    #[must_use]
    pub const fn any(self) -> bool {
        self.angle || self.depth || self.index
    }

    /// These handles and the one being dragged, if any: a drag that has started keeps its
    /// handle on screen when the view or the facet turns under it.
    #[must_use]
    pub const fn including(mut self, dragged: Option<HandleKind>) -> Self {
        match dragged {
            Some(HandleKind::Angle) => self.angle = true,
            Some(HandleKind::Depth) => self.depth = true,
            Some(HandleKind::Index) => self.index = true,
            None => {}
        }
        self
    }
}

/// Where the three handles of one facet sit on screen, and how many pixels of pointer
/// travel along each handle's direction equal one unit of its quantity.
///
/// Every field is in the pick frame. Each direction is the unit screen vector of a lever
/// pointing outward from [`Self::anchor`] on the side the lever was drawn on where the view
/// has room; the Diagram view draws the tip on the inward side (`anchor - dir * length`)
/// when the outward lever leaves its panel, and the drag mapping follows the direction, not
/// the tip. A handle pointing straight along the view axis (its tip on top of the anchor)
/// gets a fixed fallback direction. A handle that [`Self::usable`] rejects is not offered
/// and does not drag. The index handle is offered only when the facet turns something: a
/// tier without index-wheel positions, a facet on the axis (a table or a culet) and a
/// facet whose centroid lies too close to the axis for the turn to have a usable gain get
/// none (`index_turns` is false and `pixels_per_tooth` is `0.0`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandleLayout {
    /// The facet centroid's pixel: the handles fan out from here.
    pub anchor: ScreenPoint,
    /// Tip of the angle handle (centroid + `tangent_theta` * length; in the Diagram view,
    /// the fitted tip, which may lie on the inward side of the anchor).
    pub angle_tip: ScreenPoint,
    /// Tip of the depth handle (centroid + normal * length; in the Diagram view, the
    /// fitted tip, which may lie on the inward side of the anchor).
    pub depth_tip: ScreenPoint,
    /// Tip of the index handle (centroid + `tangent_phi` * length; in the Diagram view,
    /// the fitted tip, which may lie on the inward side of the anchor).
    pub index_tip: ScreenPoint,
    /// Unit screen direction along which the angle lever grows (the outward lever in the
    /// Diagram view, whichever side its tip sits on).
    pub angle_dir: (f32, f32),
    /// Unit screen direction along which the depth lever grows (the outward normal).
    pub depth_dir: (f32, f32),
    /// Unit screen direction along which the index lever turns the tier.
    pub index_dir: (f32, f32),
    /// Pixels of travel along `angle_dir` per degree of angle.
    pub pixels_per_degree: f32,
    /// Pixels of travel along `depth_dir` per mast unit.
    pub pixels_per_mast_unit: f32,
    /// Pixels of travel along `index_dir` per index-wheel tooth.
    pub pixels_per_tooth: f32,
    /// Whether the index handle turns the facet at all.
    ///
    /// False when the facet has no index-wheel positions, lies on the axis, or its
    /// centroid lies nearer the axis than [`MIN_INDEX_RADIUS_FRACTION`] of the handle
    /// length; [`Self::usable`] then rejects [`HandleKind::Index`].
    pub(crate) index_turns: bool,
    /// Whether the levers were fitted to a Diagram panel.
    ///
    /// Such a layout already leaves out the handles that point along the view axis (their
    /// tips are NaN), and its lever lengths are fixed pixel lengths rather than one
    /// projection of three equal levers, so the foreshortening rule of [`Self::usable`]
    /// does not apply to them.
    pub(crate) fitted: bool,
}

impl HandleLayout {
    /// The tip pixel of `kind`'s handle.
    #[must_use]
    pub const fn tip(&self, kind: HandleKind) -> ScreenPoint {
        match kind {
            HandleKind::Angle => self.angle_tip,
            HandleKind::Depth => self.depth_tip,
            HandleKind::Index => self.index_tip,
        }
    }

    /// The unit screen direction of `kind`'s handle.
    #[must_use]
    pub const fn dir(&self, kind: HandleKind) -> (f32, f32) {
        match kind {
            HandleKind::Angle => self.angle_dir,
            HandleKind::Depth => self.depth_dir,
            HandleKind::Index => self.index_dir,
        }
    }

    /// Whether `kind`'s handle can be aimed and dragged on screen.
    ///
    /// Let `a`, `d` and `i` be the projected lengths of the three handles and `s` the
    /// unforeshortened handle length. The three handle directions are orthonormal, so the
    /// squares of their projected lengths sum to twice the square of `s`:
    /// `s = sqrt((a^2 + d^2 + i^2) / 2)`. A handle is usable when its own projected length
    /// `len` is finite, at least [`MIN_TIP_LENGTH_PX`] pick pixels and at least
    /// [`MIN_FORESHORTENING`] of `s`: a shorter handle is too foreshortened or too small
    /// to aim, and a few pixels of travel would mean a full-scale change. The index handle
    /// additionally needs `index_turns`: turning a facet on the axis, or one whose
    /// centroid is too near it, changes nothing or has no usable gain. A tip that is
    /// not finite (a handle a diagram panel does not offer) adds nothing to the sum, so
    /// it does not make the other handles unusable. A layout fitted to a Diagram panel
    /// only needs the length in pixels: the panel chose the handles it offers.
    #[must_use]
    pub fn usable(&self, kind: HandleKind) -> bool {
        if kind == HandleKind::Index && !self.index_turns {
            return false;
        }
        let len = self.anchor.distance(self.tip(kind));
        if !(len.is_finite() && len >= MIN_TIP_LENGTH_PX) {
            return false;
        }
        if self.fitted {
            return true;
        }
        let projected = |other: HandleKind| {
            let distance = self.anchor.distance(self.tip(other));
            if distance.is_finite() {
                distance * distance
            } else {
                0.0
            }
        };
        let full = ((projected(HandleKind::Angle)
            + projected(HandleKind::Depth)
            + projected(HandleKind::Index))
            / 2.0)
            .sqrt();
        len >= MIN_FORESHORTENING * full
    }

    /// The handles that can be dragged in this view ([`Self::usable`] of each).
    #[must_use]
    pub fn draggable(&self) -> HandleAvailability {
        HandleAvailability {
            angle: self.usable(HandleKind::Angle),
            depth: self.usable(HandleKind::Depth),
            index: self.usable(HandleKind::Index),
        }
    }
}

/// The unit screen direction `anchor` to `tip`, or `fallback` when they coincide.
fn unit_dir(anchor: ScreenPoint, tip: ScreenPoint, fallback: (f32, f32)) -> (f32, f32) {
    let (dx, dy) = anchor.delta_to(tip);
    let len = dx.hypot(dy);
    if len >= MIN_TIP_LENGTH_PX {
        (dx / len, dy / len)
    } else {
        fallback
    }
}

/// Places `frame`'s three handles, each `handle_len_world` long in world space.
///
/// `angle_tip = project(centroid + tangent_theta * L)`, `depth_tip = project(centroid +
/// normal * L)`, `index_tip = project(centroid + tangent_phi * L)`.
///
/// - `pixels_per_degree` is `|angle_tip - anchor| / L` per radian, converted to degrees:
///   the pixels the tip moves per degree, independent of the handle length `L`.
/// - `pixels_per_mast_unit` is `10 * |project(centroid + normal * 0.1) - anchor|`.
/// - `pixels_per_tooth` is `|project(centroid + tangent_phi * r * 2 pi / gear) -
///   anchor|` with `r = hypot(centroid.x, centroid.z)`, the distance of the centroid from
///   the stone's axis. The index handle is offered only when the facet turns something:
///   where `frame.turns_nothing()` (no index-wheel positions, or angle `0.0`: a table or
///   a culet) or `r` is below a tenth of `handle_len_world`,
///   `pixels_per_tooth` is `0.0` and [`HandleLayout::usable`] rejects
///   [`HandleKind::Index`].
///
/// `None` when the centroid or a probe point the layout needs is behind the camera, the
/// frame is not positive, or `handle_len_world` is not a positive finite length.
#[must_use]
pub fn handle_layout(
    frame: &FacetFrame,
    camera: &Camera,
    size: ScreenSize,
    handle_len_world: f32,
) -> Option<HandleLayout> {
    if !handle_len_world.is_finite() || handle_len_world <= 0.0 {
        return None;
    }
    let len = handle_len_world;
    let centroid: Vec3 = frame.centroid;
    let anchor = project(camera, centroid, size)?;
    let angle_tip = project(camera, centroid + frame.tangent_theta() * len, size)?;
    let depth_tip = project(camera, centroid + frame.normal * len, size)?;
    let index_tip = project(camera, centroid + frame.tangent_phi() * len, size)?;
    let mast_probe = project(camera, centroid + frame.normal * MAST_PROBE, size)?;
    let radius = centroid.x.hypot(centroid.z);
    let index_turns = !frame.turns_nothing() && radius >= MIN_INDEX_RADIUS_FRACTION * len;
    let pixels_per_tooth = if index_turns {
        let tooth_arc = radius * std::f32::consts::TAU / frame.gear_teeth.max(1) as f32;
        let tooth_probe = project(camera, centroid + frame.tangent_phi() * tooth_arc, size)?;
        anchor.distance(tooth_probe)
    } else {
        0.0
    };
    Some(HandleLayout {
        anchor,
        angle_tip,
        depth_tip,
        index_tip,
        angle_dir: unit_dir(anchor, angle_tip, (0.0, -1.0)),
        depth_dir: unit_dir(anchor, depth_tip, (1.0, 0.0)),
        index_dir: unit_dir(anchor, index_tip, (1.0, 0.0)),
        pixels_per_degree: (anchor.distance(angle_tip) / len).to_radians(),
        pixels_per_mast_unit: 10.0 * anchor.distance(mast_probe),
        pixels_per_tooth,
        index_turns,
        fitted: false,
    })
}

/// Which usable handle tip, if any, lies within `radius_px` of `p`; the nearest wins
/// (the angle handle, then depth, then index on an exact tie). A handle that
/// [`HandleLayout::usable`] rejects is not hit.
#[must_use]
pub fn hit_test(layout: &HandleLayout, p: ScreenPoint, radius_px: f32) -> Option<HandleKind> {
    hit_among(layout, layout.draggable(), p, radius_px)
}

/// [`hit_test`] restricted to the handles `shown`.
pub(super) fn hit_among(
    layout: &HandleLayout,
    shown: HandleAvailability,
    p: ScreenPoint,
    radius_px: f32,
) -> Option<HandleKind> {
    [HandleKind::Angle, HandleKind::Depth, HandleKind::Index]
        .into_iter()
        .filter(|&kind| shown.offers(kind))
        .map(|kind| (kind, layout.tip(kind).distance(p)))
        .filter(|&(_, distance)| distance <= radius_px)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(kind, _)| kind)
}
