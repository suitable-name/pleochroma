//! Pick mode for the meet point: where the corner rings of the stone cut before a tier sit on
//! screen, which of them can be seen, which one a pointer or the keyboard is on, and every word
//! the mode shows.
//!
//! The corners come from `Design::pick_corners`; this module only places them. Everything works
//! in the pick frame (see the [`manipulate`](super) module docs), takes the frame the stone was
//! drawn with, and knows nothing about a window, so the desktop and the web app share it.
//!
//! # Which corners get a ring
//!
//! A corner is drawn when
//!
//! 1. it has a unique nearest corner of the shown mesh ([`FrameGeometry::corner_points`], within
//!    [`CORNER_MATCH_FRACTION`] of the bounding radius),
//! 2. it projects into the frame in front of the camera, and
//! 3. the pick buffer shows a facet incident on that mesh corner ([`FrameGeometry::corner_facets`])
//!    within [`VISIBLE_RADIUS_PX`] of the projection. Only facets owned by one of the corner's
//!    visible tiers count. These ids also supply the outline of a lit ring ([`PickRing::facets`]).
//!
//! # Order
//!
//! [`pick_rings`] returns the rings in a fixed order that the arrow keys walk
//! ([`step_ring`]): by screen angle around the projected stone centre, from the left going
//! clockwise on screen, then by distance from that centre. The order depends only on the
//! camera, never on the pointer.

use super::{
    projection::{ScreenPoint, ScreenSize, project},
    target::camera_for_pose,
};
use glam::{DVec3, UVec2, Vec2, Vec3};
use pleochroma_cut_core::{MeetPickBlock, PickCorner, TierMeetPick};
use pleochroma_solid::preview::{FrameGeometry, PickBuffer};
use std::cmp::Ordering;

/// How close (pixels) a corner's pixel must be to a pixel of one of its facets in the pick
/// buffer for the corner to count as visible.
pub const VISIBLE_RADIUS_PX: f32 = 3.0;

/// How near a corner of the stone must lie to a corner point of the shown mesh, as a fraction
/// of the mesh's bounding radius, to be a corner of what is on screen.
pub const CORNER_MATCH_FRACTION: f64 = 1e-4;

/// How close (logical pixels, before the larger-handles scale) the pointer must be to a ring.
pub const RING_HIT_RADIUS_PX: f32 = 12.0;

/// What a ring means to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickRingKind {
    /// A corner the tier can be cut to.
    Valid,
    /// A corner where a tier has no name, so the names rule cannot say it. Shown, not pickable.
    Unnamed,
    /// The corner the tier is already cut to. Accepting it exits without a cut.
    Current,
}

impl PickRingKind {
    /// The code the Slint `MeetPickRing.kind` carries: 0 valid, 1 unnamed, 2 current pick.
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::Valid => 0,
            Self::Unnamed => 1,
            Self::Current => 2,
        }
    }
}

/// One corner ring on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct PickRing {
    /// Index of the corner in the slice given to [`pick_rings`].
    pub corner: usize,
    /// The ring's centre in the pick frame.
    pub at: ScreenPoint,
    /// Distance of the corner from the camera plane; smaller is nearer.
    pub depth: f32,
    /// What the ring means.
    pub kind: PickRingKind,
    /// The tiers whose facets meet at the corner, in cutting order.
    pub tiers: Vec<usize>,
    /// Name column text in cutting order, including display codes for blank or legacy names.
    pub names: Vec<String>,
    /// The tier without a name at this corner, if any.
    pub unnamed_tier: Option<usize>,
    /// Visible facet ids incident on this corner and owned by its tiers, each once in the
    /// pick buffer's scan order. Outlined while the ring is lit.
    pub facets: Vec<u32>,
}

impl PickRing {
    /// Whether clicking or accepting this ring cuts the tier to it.
    #[must_use]
    pub const fn pickable(&self) -> bool {
        matches!(self.kind, PickRingKind::Valid)
    }

    /// The corner's tier names joined for a plate: `P1 · P2 · G1`.
    #[must_use]
    pub fn plate_title(&self) -> String {
        self.names.join(" \u{b7} ")
    }
}

/// An incomplete list of display names can still identify a tier by its table position.
fn pick_label(shown: &[String], index: usize) -> String {
    shown
        .get(index)
        .filter(|name| !name.is_empty())
        .cloned()
        .unwrap_or_else(|| format!("#{}", index.saturating_add(1)))
}

/// Compare the complete facet triple, including equivalent wheel positions.
fn is_current(corner: &PickCorner, current: Option<&TierMeetPick>, gear_teeth: u32) -> bool {
    current.is_some_and(|stored| stored.same_corner(&corner.pick, gear_teeth))
}

/// Match before looking for visible facets. A farther corner inside the tolerance cannot
/// lend its facets to the nearest one, even when the nearest one has no incidence data.
fn incident_facets(frame: &FrameGeometry, point: DVec3) -> Option<&[u32]> {
    let tolerance = CORNER_MATCH_FRACTION * frame.bounding_radius;
    let mut best = f64::INFINITY;
    let mut nearest = None;
    for (i, vertex) in frame.corner_points.iter().enumerate() {
        let distance = vertex.as_dvec3().distance_squared(point);
        if !distance.is_finite() || distance > tolerance * tolerance {
            continue;
        }
        match distance.total_cmp(&best) {
            Ordering::Less => {
                best = distance;
                nearest = Some(i);
            }
            Ordering::Equal => nearest = None,
            Ordering::Greater => {}
        }
    }
    let ids = frame.corner_facets.get(nearest?)?;
    // Each id must name a ring in this mesh. Its centroid alone cannot prove incidence.
    if ids.is_empty()
        || ids
            .iter()
            .any(|&id| !matches!(frame.facet_centroids.get(id as usize), Some(Some(_))))
    {
        return None;
    }
    Some(ids)
}

/// Scan the pixel centres within [`VISIBLE_RADIUS_PX`] of the unrounded projection in row order.
fn facets_at(
    pick: &PickBuffer,
    at: ScreenPoint,
    incident: &[u32],
    belongs: impl Fn(u32) -> bool,
) -> Vec<u32> {
    let centre = Vec2::new(at.x, at.y);
    let radius = Vec2::splat(VISIBLE_RADIUS_PX);
    let min = (centre - radius).ceil().as_uvec2();
    let max = (centre + radius).floor().as_uvec2();
    let mut ids = Vec::new();
    for y in min.y..=max.y {
        for x in min.x..=max.x {
            let pixel = UVec2::new(x, y).as_vec2();
            if pixel.distance_squared(centre) <= VISIBLE_RADIUS_PX * VISIBLE_RADIUS_PX
                && let Some(facet) = pick.facet_at(x, y)
                && incident.contains(&facet)
                && !ids.contains(&facet)
                && belongs(facet)
            {
                ids.push(facet);
            }
        }
    }
    ids
}

/// The rings of `corners` on `frame`, in the stable keyboard order (see the module docs).
///
/// - `pick` is the pick buffer of the frame; a corner it does not show is dropped.
/// - `tier_names` is [`crate::shown_tier_names`], indexed by flat tier position.
/// - `tier_of` maps a facet id of the frame to its flat tier (`FacetMap::tier_of`).
/// - `current` is the pick the tier being edited already has; its corner gets
///   [`PickRingKind::Current`] even when a name has since been lost.
/// - `gear_teeth` is the schedule's absolute wheel size.
///
/// The caller must take `frame`, `pick` and `tier_of` from the same draw. [`PickBuffer`] carries
/// dimensions but no frame identity, so a stale buffer of the same size cannot be detected here.
/// Missing or ambiguous corner incidence leaves the corner unavailable.
/// Only [`PickCorner::unnamed_tier`] decides whether a tier lacks a stored name. A display
/// code never makes such a corner pickable.
#[must_use]
pub fn pick_rings(
    corners: &[PickCorner],
    frame: &FrameGeometry,
    pick: &PickBuffer,
    tier_names: &[String],
    tier_of: impl Fn(u32) -> Option<usize>,
    current: Option<&TierMeetPick>,
    gear_teeth: u32,
) -> Vec<PickRing> {
    let extent = UVec2::new(frame.size.0, frame.size.1).as_vec2();
    let size = ScreenSize::new(extent.x, extent.y);
    if !size.is_valid()
        || frame.size != (pick.width(), pick.height())
        || frame.diagram.is_some()
        || !frame.bounding_radius.is_finite()
        || frame.bounding_radius <= 0.0
        || frame.corner_points.len() != frame.corner_facets.len()
    {
        return Vec::new();
    }
    // A frame whose pose makes no camera shows no corners to pick.
    let Some(camera) = camera_for_pose(frame.camera) else {
        return Vec::new();
    };
    let visible_owner = |facet| {
        let tier = tier_of(facet)?;
        if let Some(visible) = &frame.visible_tiers
            && !visible.get(tier).copied().unwrap_or(false)
        {
            return None;
        }
        Some(tier)
    };
    let mut rings: Vec<PickRing> = corners
        .iter()
        .enumerate()
        .filter_map(|(corner, c)| {
            let incident = incident_facets(frame, c.point)?;
            let point = c.point.as_vec3();
            let at = project(&camera, point, size)?;
            if !(0.0..size.width).contains(&at.x) || !(0.0..size.height).contains(&at.y) {
                return None;
            }
            let facets = facets_at(pick, at, incident, |id| {
                visible_owner(id).is_some_and(|tier| c.tiers.contains(&tier))
            });
            if facets.is_empty() {
                return None;
            }
            let kind = if is_current(c, current, gear_teeth) {
                PickRingKind::Current
            } else if c.unnamed_tier.is_some() {
                PickRingKind::Unnamed
            } else {
                PickRingKind::Valid
            };
            Some(PickRing {
                corner,
                at,
                depth: (point - camera.origin).dot(camera.forward),
                kind,
                tiers: c.tiers.clone(),
                names: c.tiers.iter().map(|&t| pick_label(tier_names, t)).collect(),
                unnamed_tier: c.unnamed_tier,
                facets,
            })
        })
        .collect();
    let centre = project(&camera, Vec3::ZERO, size)
        .unwrap_or_else(|| ScreenPoint::new(size.width * 0.5, size.height * 0.5));
    let key = |ring: &PickRing| {
        let (dx, dy) = centre.delta_to(ring.at);
        (dy.atan2(dx), dx.hypot(dy))
    };
    rings.sort_by(|a, b| {
        let (angle_a, dist_a) = key(a);
        let (angle_b, dist_b) = key(b);
        angle_a
            .total_cmp(&angle_b)
            .then_with(|| dist_a.total_cmp(&dist_b))
            .then_with(|| a.corner.cmp(&b.corner))
    });
    rings
}

/// The ring under `p`: the ones within `radius_px`, the one nearest the camera first, then the
/// one nearest the pointer. `None` when no ring is in reach.
#[must_use]
pub fn hit_ring(rings: &[PickRing], p: ScreenPoint, radius_px: f32) -> Option<usize> {
    rings
        .iter()
        .enumerate()
        .filter_map(|(i, ring)| {
            let dist = ring.at.distance(p);
            (dist <= radius_px).then_some((i, ring.depth, dist))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.2.total_cmp(&b.2)))
        .map(|(i, _, _)| i)
}

/// The ring one step from `lit` through `rings` in their order, wrapping at both ends.
///
/// With nothing lit (or a stale `lit` past the end) a forward step lights the first ring and a
/// backward step the last. `None` when there are no rings or `delta` is 0 with nothing lit.
#[must_use]
pub fn step_ring(rings: &[PickRing], lit: Option<usize>, delta: i32) -> Option<usize> {
    let len = isize::try_from(rings.len()).ok()?;
    if len == 0 {
        return None;
    }
    let lit = lit.filter(|&i| i < rings.len());
    let Some(current) = lit else {
        return match delta.cmp(&0) {
            Ordering::Greater => Some(0),
            Ordering::Less => Some(rings.len() - 1),
            Ordering::Equal => None,
        };
    };
    let from = isize::try_from(current).ok()?;
    let step = isize::try_from(delta).ok()?;
    usize::try_from((from + step).rem_euclid(len)).ok()
}

/// `A`, `A and B`, `A, B and C`: names joined for a sentence.
#[must_use]
pub fn join_names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// The hint strip while armed and a ring is on screen.
#[must_use]
pub fn hint_armed(tier: &str) -> String {
    format!(
        "Pick the corner {tier} is cut to: click a ringed corner. The stone is shown as it is \
         before {tier} is cut. Esc cancels."
    )
}

/// The hint strip while armed and no ring is on screen.
#[must_use]
pub fn hint_none_visible(tier: &str) -> String {
    format!("No corner {tier} can meet is on this side. Orbit the stone, or press Esc.")
}

/// The hint strip while `ring` is lit: what the corner is and what a click does, or why the
/// corner cannot be picked.
#[must_use]
pub fn hint_ring(ring: &PickRing, tier: &str, tier_names: &[String]) -> String {
    match ring.kind {
        PickRingKind::Valid => format!(
            "Corner of {}. Click to cut {tier} to it.",
            join_names(&ring.names)
        ),
        PickRingKind::Current => format!(
            "{tier} already meets the corner of {}. Esc leaves pick mode.",
            join_names(&ring.names)
        ),
        PickRingKind::Unnamed => ring.unnamed_tier.map_or_else(
            || plate_detail(ring, tier),
            |unnamed| {
                format!(
                    "{} has no name. Name it to pick this corner.",
                    pick_label(tier_names, unnamed)
                )
            },
        ),
    }
}

/// The second line of the plate over a lit ring (the first is [`PickRing::plate_title`]).
#[must_use]
pub fn plate_detail(ring: &PickRing, tier: &str) -> String {
    match ring.kind {
        PickRingKind::Current => format!("{tier} meets here"),
        PickRingKind::Valid => format!("Click to cut {tier} to this corner"),
        PickRingKind::Unnamed => "Name the tier to pick this corner".to_owned(),
    }
}

/// The toast after `tier` was cut to the corner of `names`.
#[must_use]
pub fn toast_picked(tier: &str, names: &[String]) -> String {
    format!("{tier} now meets the corner of {}.", join_names(names))
}

/// The toast after the picked corner of `tier` was cleared.
#[must_use]
pub fn toast_cleared(tier: &str) -> String {
    format!("{tier} no longer has a picked corner.")
}

/// The accessible label of the lit ring: `Corner k of n: A, B and C.` with `k` counted from 1.
#[must_use]
pub fn accessible_ring(position: usize, count: usize, ring: &PickRing) -> String {
    format!(
        "Corner {} of {count}: {}.",
        position + 1,
        join_names(&ring.names)
    )
}

/// Why `tier` cannot be armed. `block` names the block whose size the tier alone sets.
#[must_use]
pub fn blocked_text(reason: MeetPickBlock, tier: &str, block: &str) -> String {
    match reason {
        MeetPickBlock::NothingCutBefore => {
            format!("Nothing is cut before {tier}, so there is no corner to pick.")
        }
        MeetPickBlock::SoleBlockAnchor => format!(
            "{tier} is the only tier that sets the size of the {block}. Give another {block} \
             tier an exact scale value first."
        ),
        MeetPickBlock::SizingTier => {
            format!("{tier} sets the stone's size and cannot meet a corner.")
        }
    }
}

/// The tooltip of the *Pick in View* button.
#[must_use]
pub fn pick_button_tooltip(tier: &str) -> String {
    format!(
        "Show the stone as it is before {tier} is cut and click the corner {tier} should meet. \
         Shortcut: M."
    )
}

/// The tooltip of the *Clear* button.
#[must_use]
pub fn clear_button_tooltip(tier: &str) -> String {
    format!(
        "Forget the picked corner. {tier} keeps its named facets and meets their shallowest \
         point."
    )
}
