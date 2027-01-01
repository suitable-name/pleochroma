//! Where the three handles go.
//!
//! That covers which facet carries them, the alignment checks that hide
//! them rather than land them on the wrong facet, and the hit-test that respects a tier
//! with no index handle.
//!
//! Shared by the desktop and the web app; each supplies its own frame (the desktop the
//! worker's `FrameGeometry`, the web the main-thread pipeline's).
//!
//! A provisional slice tier at exact tangency has no facet centroid yet: its handles
//! anchor on the contact of its plane with the stone (`contact`).

use super::{
    frame::FacetFrame,
    handles::{HandleAvailability, HandleKind, HandleLayout, handle_layout, hit_among},
    projection::{ScreenPoint, ScreenSize, project},
};
use pleochroma::{
    geometry::meet_solver::{MeetConstraint, SolvedTier},
    optics::raytracer::Camera,
};
use pleochroma_cut_core::{AlignedMasts, Design};
use pleochroma_solid::{
    facet_map::FacetMap,
    live_update::{CutLimit, display_tools},
    preview::{CameraPose, FacetTables, FrameGeometry, numbering_of_map},
};

/// The camera the solid view drew `pose` with, roll and pan included, so handles and slice
/// lines stay on the stone.
///
/// `None` when the pose's angles or distance do not make a camera: nothing is drawn then, so
/// there is nothing to place handles on.
#[must_use]
pub fn camera_for_pose(pose: CameraPose) -> Option<Camera> {
    Camera::new(pose.yaw, pose.pitch, pose.distance, CAMERA_FOV_DEG)
        .ok()
        .map(|camera| camera.with_roll(pose.roll).with_pan(pose.pan))
}

/// The field of view the solid raster and the path tracer share.
pub const CAMERA_FOV_DEG: f32 = pleochroma::optics::raytracer::DEFAULT_FOV_DEG;

/// How long each handle is, as a fraction of the shown stone's bounding radius.
pub const HANDLE_LENGTH_FRACTION: f64 = 0.35;

/// The length of each handle in model units for a stone of `bounding_radius`, as the
/// camera math holds it (`f32`): [`HANDLE_LENGTH_FRACTION`] of the radius.
#[must_use]
pub fn handle_length(bounding_radius: f64) -> f32 {
    pleochroma::cast::f64_to_f32(HANDLE_LENGTH_FRACTION * bounding_radius)
}

/// What the handles are currently drawn on: the selected tier, the facet whose centroid
/// anchors them, and their layout in the pick frame of the frame they were computed
/// from.
#[derive(Debug, Clone)]
pub struct HandleTarget {
    /// The tier the handles edit.
    pub tier: usize,
    /// The anchor facet's local frame.
    pub frame: FacetFrame,
    /// The handles' pick-frame layout.
    pub layout: HandleLayout,
    /// The tier's name for hints and toasts.
    pub label: String,
    /// Whether `tier` is the provisional slice tier (an index one past the committed
    /// design's last tier) rather than a tier of the edited design. For a provisional tier
    /// at exact tangency it changes placement: the handles sit on the contact of its
    /// plane with the stone instead of on a facet centroid.
    pub provisional: bool,
    /// The facet the handles anchor on: a facet of `tier` the camera sees inside the frame
    /// (the `remembered` one when it is usable, else the nearest usable one), or `None` for
    /// the provisional contact anchor of a slice at exact tangency, which has no drawn
    /// facet yet.
    pub facet: Option<u32>,
    /// The relation (as a cutter reads it, `P1 - 2`) the tier's angle follows. Such a tier
    /// has no angle handle. `None` for a free angle and for the provisional slice tier.
    pub driven_by: Option<String>,
}

impl HandleTarget {
    /// The handles to draw: those that can be dragged ([`draggable_handles`], with
    /// `angle_free` false for a tier whose angle follows a relation) and the `dragged` one.
    #[must_use]
    pub fn shown_handles(
        &self,
        angle_free: bool,
        dragged: Option<HandleKind>,
    ) -> HandleAvailability {
        let angle_free = angle_free && self.driven_by.is_none();
        draggable_handles(&self.layout, self.frame.is_indexless(), angle_free).including(dragged)
    }

    /// The handle whose tip lies within `radius` of `p` ([`hit_kind`] on this target).
    #[must_use]
    pub fn hit(&self, p: ScreenPoint, radius: f32) -> Option<HandleKind> {
        let indexless = self.frame.is_indexless();
        if self.driven_by.is_some() {
            hit_kind_without_angle(&self.layout, indexless, p, radius)
        } else {
            hit_kind(&self.layout, indexless, p, radius)
        }
    }
}

/// The facet the handles anchor on.
///
/// `candidates` are the tier's facets the camera sees inside the frame, with their
/// projected centroids. The `remembered` facet (the last one clicked) wins when it belongs
/// to `tier` and is one of them; otherwise the candidate nearest to `near` wins, ties
/// going to the lower facet id. `None` when no candidate is usable (a selection made from
/// the tier table names no facet, so the caller passes the frame centre as `near`).
#[must_use]
pub(super) fn pick_facet(
    remembered: Option<u32>,
    tier: usize,
    candidates: &[(u32, ScreenPoint)],
    tier_of: impl Fn(u32) -> Option<usize>,
    near: ScreenPoint,
) -> Option<u32> {
    if let Some(id) = remembered.filter(|&id| {
        tier_of(id) == Some(tier) && candidates.iter().any(|&(candidate, _)| candidate == id)
    }) {
        return Some(id);
    }
    candidates
        .iter()
        .map(|&(id, point)| (id, point.distance(near)))
        .filter(|&(_, distance)| distance.is_finite())
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
        .map(|(id, _)| id)
}

/// Whether the solved masts describe the design's tiers one to one -- a stale cache
/// (a tier was just added or removed) would put every facet id on the wrong tier.
#[must_use]
pub const fn masts_aligned(tier_count: usize, masts_len: usize) -> bool {
    tier_count == masts_len
}

/// Whether a solve describes the design as it is now.
///
/// A solve made for `solved_generation` with `masts_len` masts describes a design of
/// `tier_count` tiers at `design_generation` by length AND by the edit it was solved for (a
/// stale solve of the same tier count does not count).
#[must_use]
pub const fn solved_describes(
    solved_generation: u64,
    design_generation: u64,
    tier_count: usize,
    masts_len: usize,
) -> bool {
    solved_generation == design_generation && masts_aligned(tier_count, masts_len)
}

/// The masts of `solved` (`(generation, masts)`, as a front end caches them) when they
/// describe the design of `tier_count` tiers at `design_generation`
/// ([`solved_describes`]).
#[must_use]
pub fn masts_of_generation(
    solved: Option<(u64, &[SolvedTier])>,
    tier_count: usize,
    design_generation: u64,
) -> Option<&[SolvedTier]> {
    solved
        .filter(|&(generation, masts)| {
            solved_describes(generation, design_generation, tier_count, masts.len())
        })
        .map(|(_, masts)| masts)
}

/// The frame on screen, as far as the handles need to know it: the facet numbering its
/// ids follow and whether it shows the design's current stone.
///
/// Built from what the frame itself reports (`FacetTables::numbering`, `held_over`), so the
/// check below compares a stamp of the frame, never a count of its facets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawnFrame {
    /// The facet numbering of the frame ([`FacetTables::numbering`]).
    pub numbering: u64,
    /// Whether the stone drawn is held over from an earlier solve (or the last closed stone)
    /// and so is not the design the handles would edit.
    pub held_over: bool,
}

impl DrawnFrame {
    /// The frame whose facets `tables` describe; `held_over` is the frame's own flag.
    #[must_use]
    pub const fn of(tables: &FacetTables, held_over: bool) -> Self {
        Self {
            numbering: tables.numbering(),
            held_over,
        }
    }
}

/// The facet map the handles read for the finished stone `masts` solve for `design`.
///
/// It is built from the same provenance as the planner's own map for that stone (flat planes
/// with their tiers and exact indices, then one facet per resolved concave tool), so its ids
/// are the ids of the frame's facet tables and its tool facets are marked as such
/// ([`FacetMap::kind_of`]). `None` when the masts do not describe the design's tiers one to
/// one.
#[must_use]
pub fn handle_map(design: &Design, masts: &[SolvedTier]) -> Option<FacetMap> {
    let aligned = AlignedMasts::new(design, masts)?;
    let (_, placements) = display_tools(design, masts, CutLimit::Finished);
    Some(FacetMap::from_design_with_tools(
        design,
        &aligned,
        &placements,
    ))
}

/// Whether `map` numbers the facets of the frame `drawn` and `centroid_count` is the size of
/// that frame's facet-id space.
///
/// The map must carry the stamp the frame's own tables carry ([`numbering_of_map`]: the
/// facet count, the owning tiers, the concave tools and the teeth), and the frame must show
/// the current stone. A frame behind the design, under the Cut slider, held over from an
/// earlier solve, or from another design hides the handles rather than landing them on the
/// wrong facet. `centroid_count` is only a guard on the indexing of the geometry.
#[must_use]
pub fn ids_aligned(map: &FacetMap, drawn: DrawnFrame, centroid_count: usize) -> bool {
    !drawn.held_over
        && map.facet_count() == centroid_count
        && numbering_of_map(map) == drawn.numbering
}

/// Where `anchor` projects for a frame of `size` drawn by `camera`, when it is in front of
/// the camera and inside the frame `[0, width) x [0, height)`.
///
/// The surface normal is not consulted: a facet must also face the camera
/// ([`anchor_usable`]), while the provisional slice's tangency contact sits on the stone's
/// outline whichever way its plane faces.
#[must_use]
pub(super) fn anchor_on_screen(
    camera: &Camera,
    anchor: glam::Vec3,
    size: ScreenSize,
) -> Option<ScreenPoint> {
    let point = project(camera, anchor, size)?;
    (point.x >= 0.0 && point.y >= 0.0 && point.x < size.width && point.y < size.height)
        .then_some(point)
}

/// Whether the handles may anchor at `anchor` on a facet with outward `normal` for a frame
/// of `size` drawn by `camera`, and where that anchor projects.
///
/// `None` when the facet faces away from the camera (`normal` does not point toward the
/// eye from `anchor`), when the anchor is behind the camera, or when it projects outside
/// the frame `[0, width) x [0, height)`.
#[must_use]
pub(super) fn anchor_usable(
    camera: &Camera,
    normal: glam::Vec3,
    anchor: glam::Vec3,
    size: ScreenSize,
) -> Option<ScreenPoint> {
    if normal.dot(camera.origin - anchor) <= 0.0 {
        return None;
    }
    anchor_on_screen(camera, anchor, size)
}

/// The handles of `layout` that can be dragged.
///
/// [`HandleLayout::draggable`], without the index handle for an `indexless` tier and
/// without the angle handle for one whose angle follows a relation (`angle_free` false).
#[must_use]
pub fn draggable_handles(
    layout: &HandleLayout,
    indexless: bool,
    angle_free: bool,
) -> HandleAvailability {
    let mut shown = layout.draggable();
    shown.angle &= angle_free;
    shown.index &= !indexless;
    shown
}

/// The handle whose tip lies within `radius` of `p`. A tier with no index-wheel
/// positions has no index handle to grab, and a handle [`HandleLayout::usable`] rejects
/// is not hit.
#[must_use]
pub fn hit_kind(
    layout: &HandleLayout,
    indexless: bool,
    p: ScreenPoint,
    radius: f32,
) -> Option<HandleKind> {
    hit_among(
        layout,
        draggable_handles(layout, indexless, true),
        p,
        radius,
    )
}

/// [`hit_kind`] for a tier whose angle follows a relation, which has no angle handle.
///
/// Only the depth and index tips can be grabbed. A front end that draws no angle handle for
/// such a tier hit-tests with this.
#[must_use]
pub fn hit_kind_without_angle(
    layout: &HandleLayout,
    indexless: bool,
    p: ScreenPoint,
    radius: f32,
) -> Option<HandleKind> {
    hit_among(
        layout,
        draggable_handles(layout, indexless, false),
        p,
        radius,
    )
}

/// The centroid of `facet_id` in `centroids`, if it has one.
fn centroid_of(centroids: &[Option<glam::Vec3>], facet_id: u32) -> Option<glam::Vec3> {
    centroids.get(facet_id as usize).copied().flatten()
}

/// The frame of the facet `facet_id` as it is drawn.
///
/// The facet map places a facet at `2 pi (index + offset) / teeth`, turned by the facet's
/// cheater offset: the frame takes the design's gear index offset and the facet's own
/// cheater offset, so its normal and both tangents come from the one azimuth of the drawn
/// plane. The index is the facet's exact one (a fractional index sits between two teeth); a
/// facet without one (the table, the culet) gets an indexless frame with no index handle.
#[must_use]
pub fn drawn_frame_of(
    map: &FacetMap,
    design: &Design,
    tier_data: &pleochroma_cut_core::ConstraintTier,
    facet_id: u32,
    centroid: glam::Vec3,
) -> FacetFrame {
    FacetFrame::from_drawn_facet(
        tier_data,
        map,
        facet_id as usize,
        design.meta.gear_index_offset,
        design.meta.gear_teeth_abs(),
        centroid,
    )
}

/// The handle target on `tier` of `design`, whose facets `map` describes.
///
/// `geometry` is the frame on screen and `drawn` its numbering and held-over flag; `map`
/// is [`handle_map`] of the design. The anchor facet is the `remembered` one when it
/// belongs to the tier and faces the camera inside the frame; otherwise it is the usable
/// facet of the tier nearest to the remembered facet's projected centroid, or to the frame
/// centre when nothing is remembered or the remembered facet has no centroid in front of
/// the camera ([`pick_facet`]). `None` when the map does not number the facets of the
/// frame ([`ids_aligned`]), the frame is held over, no facet of the tier faces the camera
/// inside the frame (except the provisional slice tier at exact tangency, whose handles
/// sit on the contact of its plane with the stone, on the stone's outline whichever side of
/// the line was cut away), or a handle would land behind the camera.
///
/// `tier` is a flat tier: concave tiers have no drag handles yet, and a facet of a
/// concave tool has no flat tier (`FacetMap::tier_of` is `None` for it), so a tool facet
/// never carries the handles while the flat tiers of a concave design do.
#[must_use]
pub fn target_for(
    geometry: &FrameGeometry,
    drawn: DrawnFrame,
    map: &FacetMap,
    design: &Design,
    tier: usize,
    remembered: Option<u32>,
    provisional: bool,
) -> Option<HandleTarget> {
    let tier_data = design.tiers.get(tier)?;
    let centroids = geometry.facet_centroids.as_slice();
    if !ids_aligned(map, drawn, centroids.len()) {
        return None;
    }
    let pose = geometry.camera;
    let camera = camera_for_pose(pose)?;
    let size = ScreenSize::new(geometry.size.0 as f32, geometry.size.1 as f32);
    let length = handle_length(geometry.bounding_radius);
    let label = super::gesture::tier_label(tier_data, tier);
    let candidates: Vec<(u32, ScreenPoint)> = map
        .facets_of_tier(tier)
        .iter()
        .copied()
        .filter_map(|id| {
            let centroid = centroid_of(centroids, id)?;
            let normal = map.facet_normal(id as usize).map_or_else(
                || drawn_frame_of(map, design, tier_data, id, centroid).normal,
                glam::DVec3::as_vec3,
            );
            anchor_usable(&camera, normal, centroid, size).map(|point| (id, point))
        })
        .collect();
    let centre = ScreenPoint::new(size.width / 2.0, size.height / 2.0);
    let remembered_anchor = remembered
        .filter(|&id| map.tier_of(id as usize) == Some(tier))
        .and_then(|id| centroid_of(centroids, id))
        .and_then(|centroid| project(&camera, centroid, size));
    let near = remembered_anchor.unwrap_or(centre);
    if let Some(facet_id) = pick_facet(
        remembered,
        tier,
        &candidates,
        |id| map.tier_of(id as usize),
        near,
    ) {
        let centroid = centroid_of(centroids, facet_id)?;
        let frame = drawn_frame_of(map, design, tier_data, facet_id, centroid);
        let layout = handle_layout(&frame, &camera, size, length)?;
        return Some(HandleTarget {
            tier,
            frame,
            layout,
            label,
            provisional,
            facet: Some(facet_id),
            driven_by: design.relation_text(tier),
        });
    }
    // Only the provisional slice tier may lack a facet centroid: at exact tangency its
    // plane touches the stone along existing corners, so a handle anchor is derived from
    // that contact while the zero-area mesh and the Keep decision stay alone.
    if provisional
        && let MeetConstraint::ScaleReference(mast) = &tier_data.constraint
        && let Some((_, frame, layout)) = super::contact::provisional_contact_target(
            geometry, map, design, tier, *mast, &camera, size,
        )
    {
        return Some(HandleTarget {
            tier,
            frame,
            layout,
            label,
            provisional: true,
            facet: None,
            driven_by: None,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The anchor at `(100, 100)` with the three tips a fixed distance away.
    fn layout() -> HandleLayout {
        let camera = Camera::new(0.0, 0.0, 5.0, CAMERA_FOV_DEG).expect("a camera");
        let tier = pleochroma_cut_core::ConstraintTier {
            angle_deg: 40.0,
            name: "C1".to_owned(),
            indices: vec![0.0],
            constraint: MeetConstraint::ScaleReference(0.6),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        };
        let frame = FacetFrame::from_tier(&tier, 0.0, 96, glam::Vec3::new(0.0, 0.0, 1.0));
        let mut layout =
            handle_layout(&frame, &camera, ScreenSize::new(640.0, 480.0), 0.35).expect("in view");
        layout.anchor = ScreenPoint::new(100.0, 100.0);
        layout.angle_tip = ScreenPoint::new(100.0, 40.0);
        layout.depth_tip = ScreenPoint::new(160.0, 100.0);
        layout.index_tip = ScreenPoint::new(40.0, 100.0);
        layout.angle_dir = (0.0, -1.0);
        layout.depth_dir = (1.0, 0.0);
        layout.index_dir = (-1.0, 0.0);
        layout.pixels_per_degree = 2.0;
        layout.pixels_per_mast_unit = 100.0;
        layout.pixels_per_tooth = 10.0;
        layout
    }

    #[test]
    fn a_tier_that_follows_a_relation_has_no_angle_handle_to_grab() {
        let layout = layout();
        let on_angle_tip = ScreenPoint::new(100.0, 40.0);
        assert_eq!(
            hit_kind(&layout, false, on_angle_tip, 12.0),
            Some(HandleKind::Angle)
        );
        assert_eq!(
            hit_kind_without_angle(&layout, false, on_angle_tip, 12.0),
            None
        );
        // Depth and index stay.
        assert_eq!(
            hit_kind_without_angle(&layout, false, ScreenPoint::new(160.0, 100.0), 12.0),
            Some(HandleKind::Depth)
        );
        assert_eq!(
            hit_kind_without_angle(&layout, false, ScreenPoint::new(40.0, 100.0), 12.0),
            Some(HandleKind::Index)
        );
        // No index positions either: only the depth handle is left.
        assert_eq!(
            hit_kind_without_angle(&layout, true, ScreenPoint::new(40.0, 100.0), 12.0),
            None
        );
    }
}
