//! The frames `v0` and `v1` for concave tools.
//!
//! **Every convention of the frame lives in this one file**, and only
//! [`super::Design::concave_tools_from_solved`] and its siblings read it. Changing a
//! decision means a new [`ConcaveFrame`] variant keyed on a new string, which the native
//! file records next to its concave tiers: a stored design keeps the frame it was saved
//! with, so its tools never move.
//!
//! The two frames differ in one rule, the tie-break of the contact point ([`support_vertex_in`]).
//! `v0` takes the lexicographically smallest `(x, y, z)` of the tied vertices, which is a
//! rule in world coordinates: two placements that are the same facet turned about the
//! girdle axis can tie on different corners. `v1` breaks the tie in the placement's own
//! `(u, v, n)` frame, so a rotationally symmetric concave tier gets symmetric tools. Both
//! rules are deterministic for the same vertices; neither is stable against a change of
//! the vertices larger than the tie tolerance, and a corner within the tolerance of the
//! best is a tie, not an exact comparison.
//!
//! The geometry is `f64` throughout; [`primitive_for`] narrows to `f32` exactly
//! once, like `to_halfspace_f64` does for planes in the opposite direction. The one
//! exception is the frame normal `n` ([`try_dop_frame`]): it is built with the very
//! `f32` arithmetic the flat facet normals use, so a concave tier on the same
//! (φ, index) as a flat facet gets that facet's normal bit for bit.

use core::cmp::Ordering;

use glam::{DVec3, Vec3};
use pleochroma::geometry::{
    cuts::{GearAngleError, StandardGemCuts},
    plane::tier_is_crown_side,
    stone_metrics::SolidMetrics,
    tool::{ToolPrimitive, ToolSweep},
};

use crate::design::{ConcaveTier, ConcaveTool, ToolMotion};

/// The frame a new design gets.
///
/// Must equal `pleochroma_formats::native::CONCAVE_FRAME_V1`, which the native file
/// writes next to concave tiers of a new design. A reader checks the string before
/// trusting a design, and an unknown frame string is refused, never reinterpreted.
pub const CONCAVE_FRAME_VERSION: &str = "v1";

/// A concave frame: the set of conventions that turn a concave tier into tools.
///
/// A design carries the frame it was made with ([`crate::design::Design::concave_frame`]).
/// A file that says `v0` is resolved by the `v0` rule for as long as it lives and is saved
/// as `v0` again; a new design is [`Self::V1`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ConcaveFrame {
    /// The first frame: the contact point's tie-break takes the lexicographically smallest
    /// `(x, y, z)`.
    V0,
    /// The contact point's tie-break takes the smallest `p · u`, then the smallest `p · v`,
    /// in the placement's dop frame.
    #[default]
    V1,
}

impl ConcaveFrame {
    /// The string the native file records for this frame.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::V0 => "v0",
            Self::V1 => "v1",
        }
    }

    /// The frame a native file's `concave_frame` string names, `None` for any other string.
    #[must_use]
    pub const fn from_file_str(text: &str) -> Option<Self> {
        match text.as_bytes() {
            b"v0" => Some(Self::V0),
            b"v1" => Some(Self::V1),
            _ => None,
        }
    }
}

/// Reciprocation half-stroke for `CYL`, `CON`, `CIR` and `DSC`, times `W`.
///
/// Along the tool axis. The notation gives no stroke length, so the stroke is taken as
/// enough to clear the stone.
pub const RECIP_HALF_STROKE_RATIO: f64 = 2.0;

/// Reciprocation half-stroke for `SPH`, times the tool diameter `D · W`.
///
/// A ball dimple is a short rocking motion, not a pass over the whole stone.
pub const SPH_RECIP_HALF_STROKE_RATIO: f64 = 0.5;

/// Rim width of a `CIR` tool, times its diameter `D · W`.
///
/// Taken as the cylinder's **full** length: the rim of a flat wheel.
pub const CIR_RIM_WIDTH_RATIO: f64 = 0.1;

/// Half-length of a `CYL` tool, times the stone width `W`.
///
/// One `W` each way makes the cylinder span the stone, so a plunged cylinder is a
/// straight groove with no stroke.
pub const CYL_HALF_LENGTH_RATIO: f64 = 1.0;

/// The stone width `W` every concave ratio is taken of.
///
/// `W` is the FINISHED flat stone's `SolidMetrics::width_axis`: the smaller axis-aligned
/// girdle extent, the same `W` as the sheet's `L/W`, `C/W`, `P/W` and `Vol/W³`, and the
/// denominator of `mm_per_unit`. One `W` per design, whatever stage the stone is at when a
/// tier is cut, because a printed sheet has one `W` and a cutter sizes every ratio from the
/// width they are cutting to. Not the width of the stone cut so far (the rough's width for
/// a pavilion tier with no girdle facet before it, which the design does not determine),
/// not `width_caliper` (differs from the printed `W` for stones turned off the axes), and
/// not `girdle_diameter_mm` (optional, not in `.asc`).
#[must_use]
pub const fn stone_width(metrics: &SolidMetrics) -> f64 {
    metrics.width_axis
}

/// Included angle assumed for a `CON` or `DSC` whose angle is absent. Validation
/// rejects that case, so this only keeps the resolver total. The angle is the
/// **included** angle.
const FALLBACK_INCLUDED_ANGLE_DEG: f64 = 90.0;

/// Vertices whose support value is within this fraction of the stone width `W` of the
/// best count as tied; [`ConcaveFrame`] says which of the tied vertices a frame takes.
///
/// The flat normals are `f32`, so the corners of one flat facet differ in `v · n`
/// by about `1e-7 · W` along any direction that is not that facet's exact normal;
/// `1e-6 · W` is above that noise and far below any real feature of a stone.
const SUPPORT_TIE_REL_EPS: f64 = 1e-6;

/// A dop frame `(u, v, n)`, right-handed (`u × v = n`).
pub type DopFrame = (DVec3, DVec3, DVec3);

/// The dop frame at (φ, index).
///
/// `n` is the would-be flat facet normal that `StandardGemCuts` builds for the
/// same (φ, index), `u` is the unit projection of the girdle-ward direction
/// (`−sign(φ)·Y`) onto the facet plane, so it points down the slope, and
/// `v = n × u`. The tuple is `(u, v, n)`.
///
/// `n` uses the flat path's checked azimuth and its f32 trigonometry.
/// `u` and `v` use the resulting rounded normal in f64.
///
/// # Errors
///
/// Returns an error when the supplied gear, angle or position cannot resolve a frame.
pub fn try_dop_frame(
    angle_deg: f64,
    index: f64,
    gear_index_offset: f64,
    gear_teeth: i32,
) -> Result<DopFrame, GearAngleError> {
    let theta = narrow(angle_deg.abs()).to_radians();
    if !theta.is_finite() {
        return Err(GearAngleError::NonFiniteAngle);
    }
    let (sin_theta, cos_theta) = (theta.sin(), theta.cos());
    let phi = StandardGemCuts::schedule_index_to_azimuth(
        index,
        gear_teeth.unsigned_abs(),
        gear_index_offset,
    )?;
    let (sin_phi, cos_phi) = (phi.sin(), phi.cos());
    let crown = tier_is_crown_side(angle_deg);
    let n_flat = Vec3::new(
        sin_theta * cos_phi,
        if crown { cos_theta } else { -cos_theta },
        sin_theta * sin_phi,
    )
    .normalize();
    let n = DVec3::new(
        f64::from(n_flat.x),
        f64::from(n_flat.y),
        f64::from(n_flat.z),
    );
    let n_unit = n.normalize_or(DVec3::Y);
    let girdle_ward = if crown { DVec3::NEG_Y } else { DVec3::Y };
    let u = (girdle_ward - n_unit * girdle_ward.dot(n_unit)).normalize_or(DVec3::X);
    Ok((u, n_unit.cross(u), n))
}

/// The frame of a fixture dop, for tests.
///
/// # Panics
///
/// Panics when the arguments are not a valid dop (see [`try_dop_frame`]).
#[cfg(test)]
#[must_use]
pub fn dop_frame(angle_deg: f64, index: f64, gear_index_offset: f64, gear_teeth: i32) -> DopFrame {
    try_dop_frame(angle_deg, index, gear_index_offset, gear_teeth).expect("valid dop fixture")
}

/// Orders two points by `x`, then `y`, then `z`, with `f64::total_cmp`.
fn lexicographic(a: &DVec3, b: &DVec3) -> Ordering {
    a.x.total_cmp(&b.x)
        .then(a.y.total_cmp(&b.y))
        .then(a.z.total_cmp(&b.z))
}

/// The vertex of `vertices` furthest along the frame normal `dop.2`, with the tie-break
/// of `frame`.
///
/// Vertices within `1e-6 · width` of the best `p · n` are tied. `V0` takes the
/// lexicographically smallest `(x, y, z)` of them (by `f64::total_cmp`); it reads only `n`.
/// `V1` takes the smallest `p · u` of the tied vertices, then, among those within the same
/// tolerance of that `p · u`, the smallest `p · v`, with `(u, v, n)` = `dop` ([`try_dop_frame`]);
/// the rule depends only on the placement's own frame, so two placements that are the same
/// facet turned about the girdle axis take the corresponding corner. A last tie goes to the
/// lexicographically smallest `(x, y, z)`.
///
/// `width` is the stone width `W`. Takes the vertices as given, so the resolver can
/// enumerate them once for every placement.
#[must_use]
pub fn support_vertex_in(
    frame: ConcaveFrame,
    vertices: &[DVec3],
    dop: DopFrame,
    width: f64,
) -> Option<DVec3> {
    let (u, v, n) = dop;
    let best = vertices
        .iter()
        .map(|point| point.dot(n))
        .max_by(f64::total_cmp)?;
    let eps = SUPPORT_TIE_REL_EPS * width.abs();
    let tied: Vec<DVec3> = vertices
        .iter()
        .copied()
        .filter(|point| point.dot(n) >= best - eps)
        .collect();
    if frame == ConcaveFrame::V0 {
        return tied.into_iter().min_by(lexicographic);
    }
    let along_u = tied
        .iter()
        .map(|point| point.dot(u))
        .min_by(f64::total_cmp)?;
    tied.into_iter()
        .filter(|point| point.dot(u) <= along_u + eps)
        .min_by(|first, second| {
            first
                .dot(v)
                .total_cmp(&second.dot(v))
                .then_with(|| lexicographic(first, second))
        })
}

/// Support point of the convex polytope `planes` (`n · x ≤ m`) under `frame`.
///
/// It is given in the dop frame `dop` ([`try_dop_frame`]), whose third vector is the direction
/// pressed along: the first point a tool pressed along `−n` would touch.
///
/// `None` when the planes do not bound a solid. The resolver measures the stone once for every
/// placement and calls [`support_vertex_in`] itself; this one-shot form is for the tests.
#[cfg(test)]
#[must_use]
pub fn contact_point_in(
    frame: ConcaveFrame,
    planes: &[(DVec3, f64)],
    dop: DopFrame,
) -> Option<DVec3> {
    use pleochroma::geometry::stone_metrics::measure_solid_with_vertices;

    let (metrics, vertices) = measure_solid_with_vertices(planes)?;
    support_vertex_in(frame, &vertices, dop, stone_width(&metrics))
}

/// Tool centre: `c0 + W·(X·u + Y·v − Z·n)`, where `Z > 0` moves the tool **into** the
/// stone. `frame` is `(u, v, n)`.
///
/// For `CON` the "centre" is the cone's apex (see [`primitive_for`]), so `Z` is
/// the depth of a conical pit.
#[must_use]
pub fn tool_centre(c0: DVec3, width: f64, frame: DopFrame, displacement: [f64; 3]) -> DVec3 {
    let (u, v, n) = frame;
    let [along_u, along_v, depth] = displacement;
    c0 + width * (u * along_u + v * along_v - n * depth)
}

/// Tool axis: `cos θ·u + sin θ·v`, or `−n` for a plunged `CON`.
///
/// A plunged cone is a conical pit, so θ is ignored. θ is normalised to
/// `[0, 360)` here, not at validation, so the stored value is what the author
/// typed.
#[must_use]
pub fn tool_axis(tier: &ConcaveTier, frame: DopFrame) -> DVec3 {
    let (u, v, n) = frame;
    if tier.tool == ConcaveTool::Cone && tier.motion == ToolMotion::Plunge {
        return -n;
    }
    let theta = tier.tool_azimuth_deg.rem_euclid(360.0).to_radians();
    let (sin_theta, cos_theta) = theta.sin_cos();
    (u * cos_theta + v * sin_theta).normalize_or(u)
}

/// The one `f64 -> f32` narrowing of the resolver.
///
/// The kernel works in `f32`; the resolver is `f64` and narrows once, here. It goes through
/// `DVec3::as_vec3`, the same round-to-nearest conversion as an `as` cast, bit for bit.
pub(super) fn narrow(value: f64) -> f32 {
    DVec3::splat(value).as_vec3().x
}

fn narrow3(v: DVec3) -> Vec3 {
    v.as_vec3()
}

/// Builds the primitive for one placement from the resolved centre, axis and stone width.
///
/// - `CYL`: cylinder of radius `W·D/2`, half-length `W` times
///   [`CYL_HALF_LENGTH_RATIO`].
/// - `CIR`: the same radius, full length `D·W` times [`CIR_RIM_WIDTH_RATIO`].
/// - `CON`: a frustum from the base (radius `W·D/2`) to the **apex at `centre`**,
///   the apex lying along `+axis`; its height is `r / tan(angle / 2)`.
/// - `DSC`: a bicone with rim radius `W·D/2` whose two faces meet at the rim in
///   the included angle, i.e. each tapers over `r · tan(angle / 2)`.
/// - `SPH`: a ball of radius `W·D/2`.
///
/// A reciprocating tool is swept along its axis by the half-stroke above; a
/// plunged one is not swept. `width` is the flat stone's width `W`.
#[must_use]
pub fn primitive_for(tier: &ConcaveTier, centre: DVec3, axis: DVec3, width: f64) -> ToolPrimitive {
    let diameter = width * tier.diameter_ratio;
    let radius = 0.5 * diameter;
    let half_angle =
        (tier.tool_angle_deg.unwrap_or(FALLBACK_INCLUDED_ANGLE_DEG) * 0.5).to_radians();
    let axis_f = narrow3(axis);
    let mut tool = match tier.tool {
        ConcaveTool::Cylinder => ToolPrimitive::cylinder(
            narrow3(centre),
            axis_f,
            narrow(radius),
            narrow(CYL_HALF_LENGTH_RATIO * width),
        ),
        ConcaveTool::Circle => ToolPrimitive::cylinder(
            narrow3(centre),
            axis_f,
            narrow(radius),
            narrow(0.5 * CIR_RIM_WIDTH_RATIO * diameter),
        ),
        ConcaveTool::Cone => {
            let half_height = 0.5 * radius / half_angle.tan();
            ToolPrimitive::frustum(
                narrow3(centre - axis * half_height),
                axis_f,
                narrow(radius),
                0.0,
                narrow(half_height),
            )
        }
        ConcaveTool::Disc => ToolPrimitive::bicone(
            narrow3(centre),
            axis_f,
            narrow(radius),
            narrow(radius * half_angle.tan()),
        ),
        ConcaveTool::Sphere => {
            let mut ball = ToolPrimitive::ball(narrow3(centre), narrow(radius));
            if tier.motion == ToolMotion::Reciprocating {
                // A ball has no axis of its own; the stroke direction rides in it.
                ball.axis = [axis_f.x, axis_f.y, axis_f.z, 0.0];
            }
            ball
        }
    };
    if tier.motion == ToolMotion::Reciprocating {
        let half_stroke = if tier.tool == ConcaveTool::Sphere {
            SPH_RECIP_HALF_STROKE_RATIO * diameter
        } else {
            RECIP_HALF_STROKE_RATIO * width
        };
        tool = tool.with_sweep(ToolSweep::AlongAxis, narrow(half_stroke), Vec3::ZERO);
    }
    tool
}

#[cfg(test)]
mod gear_tests {
    use super::*;
    use pleochroma_formats::asc::{AscSchedule, AscTier};

    #[test]
    fn dop_frames_match_asc_normals_at_ordinary_and_wide_periodic_positions() {
        let turns = f64::from(96) * 2.0_f64.powi(24);
        for (index, offset) in [(12.0, -2.0), (12.0 + turns, -2.0 - turns), (-84.0, -2.0)] {
            let schedule = AscSchedule {
                gear_teeth: 96,
                gear_index_offset: offset,
                tiers: vec![AscTier::new(-42.0, 0.6, "", vec![index])],
                ..Default::default()
            };
            let planes =
                StandardGemCuts::try_from_asc_schedule(&schedule).expect("resolvable gear");
            let (_, _, n) = try_dop_frame(-42.0, index, offset, 96).expect("resolvable dop frame");
            assert_eq!(n, planes[0].to_halfspace_f64().0);
        }
        assert_eq!(
            try_dop_frame(-42.0, 0.0, 0.0, 0),
            Err(GearAngleError::ToothCount { teeth: 0 }),
        );
        assert_eq!(
            try_dop_frame(-42.0, 0.0, 1e38, 96),
            Err(GearAngleError::IndexPrecision),
        );
        assert_eq!(
            try_dop_frame(f64::MAX, 0.0, 0.0, 96),
            Err(GearAngleError::NonFiniteAngle),
        );
    }
}
