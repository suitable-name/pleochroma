//! Resolving concave tiers to [`ToolPrimitive`]s.
//!
//! The kernel never sees a tier or a notation, only convex tool volumes, so this
//! is the one place that turns the authored two-line tier into geometry. Every
//! convention-dependent step is delegated to [`super::concave_frame`]; this file
//! only orders, counts and validates.

use core::fmt;

use glam::DVec3;
use pleochroma::geometry::{
    meet_solver::SolvedTier,
    stone_metrics::{
        SolidIncompleteReason, SolidMetrics, SolidStatus, measure_solid_checked,
        measure_solid_with_vertices_checked,
    },
    tool::{MAX_TOOL_PRIMITIVES, ToolPrimitive},
};

use super::{
    AlignedMasts,
    concave_frame::{
        ConcaveFrame, primitive_for, stone_width, support_vertex_in, tool_axis, tool_centre,
        try_dop_frame,
    },
};
use crate::design::{ConcaveTier, ConcaveTierError, Design, SolveMismatch, TierRef};

#[cfg(test)]
mod incomplete_tests;

/// Why a design's concave tiers could not be resolved to tools.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ConcaveResolveError {
    /// Concave tier `tier` (index into [`Design::concave_tiers`]) fails
    /// [`crate::design::ConcaveTier::validate`] or clashes with a flat name.
    Invalid {
        /// Position of the bad tier.
        tier: usize,
        /// What is wrong with it.
        error: ConcaveTierError,
    },
    /// The flat stone does not close, so there is no width `W` and no contact
    /// point to measure the tools from.
    NoFlatSolid,
    /// Reconstruction stopped before tool placement or carved measurement could finish.
    Incomplete(SolidIncompleteReason),
    /// More placements than the kernel's [`MAX_TOOL_PRIMITIVES`].
    TooManyPlacements {
        /// Placements in the design.
        count: usize,
        /// The ceiling.
        max: usize,
    },
    /// The mast list does not have one entry per flat tier of the design.
    Mismatch(SolveMismatch),
}

impl From<SolveMismatch> for ConcaveResolveError {
    fn from(e: SolveMismatch) -> Self {
        Self::Mismatch(e)
    }
}

impl fmt::Display for ConcaveResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid { tier, error } => {
                write!(f, "concave tier {}: {error}", tier + 1)
            }
            Self::NoFlatSolid => f.write_str(
                "the flat facets do not close into a stone, so the concave tools have no \
                 width to be measured against",
            ),
            Self::Incomplete(reason) => {
                write!(
                    f,
                    "concave geometry reconstruction did not finish ({reason})"
                )
            }
            Self::TooManyPlacements { count, max } => write!(
                f,
                "{count} concave placements exceed the limit of {max} per stone"
            ),
            Self::Mismatch(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ConcaveResolveError {}

/// `(tier index, placement index)` for each primitive, in primitive order.
///
/// The tier index is into [`Design::concave_tiers`], the placement index into
/// that tier's `indices`. Kept beside the primitives rather than in them so the
/// GPU struct carries no bookkeeping.
pub type ToolPlacements = Vec<(usize, usize)>;

/// Flat facet planes and tool primitives, without the placement list: what
/// [`Design::facet_geometry_from_solved`] returns.
pub type FacetsAndTools = (Vec<(DVec3, f64)>, Vec<ToolPrimitive>);

/// What [`Design::geometry_from_solved`] returns: the flat planes, the tools and
/// their placements. A named tuple so the signature stays readable.
pub type FlatAndTools = (Vec<(DVec3, f64)>, Vec<ToolPrimitive>, ToolPlacements);

impl Design {
    /// Resolves every concave tier to tool primitives under the design's frame
    /// ([`Self::concave_frame`], [`super::concave_frame`]), one per placement, in [`Self::cutting_order`]
    /// order of the concave tiers and then index order.
    ///
    /// The stone width `W` is the **finished flat** stone's
    /// ([`super::concave_frame::stone_width`]): one `W` for every tier, so concave
    /// edits, the order of the tiers and the step a tier is cut at never move it. A
    /// design with no concave tiers returns empty vectors without solving or
    /// measuring anything, which keeps every planar caller byte-identical.
    ///
    /// # Errors
    ///
    /// [`ConcaveResolveError`] when a tier is invalid, the placements exceed
    /// [`MAX_TOOL_PRIMITIVES`], the arrangement is open, or reconstruction stops early.
    ///
    /// [`ConcaveResolveError::Mismatch`] when there are concave tiers and `solved` does not
    /// have one entry per flat tier.
    pub fn concave_tools_from_solved(
        &self,
        solved: &[SolvedTier],
    ) -> Result<(Vec<ToolPrimitive>, ToolPlacements), ConcaveResolveError> {
        if self.concave_tiers.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        self.check_concave_resolvable()?;
        let masts = AlignedMasts::try_new(self, solved)?;
        let planes = self.planes_from_aligned(&masts);
        self.resolve_concave(&planes, &self.concave_cutting_order())
    }

    /// [`Self::concave_tools_from_solved`] for a caller that already holds the flat
    /// stone: `planes` must be this design's own [`Self::planes_from_solved`]. The
    /// tools are the very ones `concave_tools_from_solved` returns for that solve (one
    /// resolver, one placement rule), without building the arrangement a second time.
    ///
    /// The scoring paths (the optimizer, Retarget, the angle sweep) use this so they
    /// measure the stone the Compare window draws, tools included.
    ///
    /// # Errors
    ///
    /// As [`Self::concave_tools_from_solved`].
    pub fn concave_tools_from_planes(
        &self,
        planes: &[(DVec3, f64)],
    ) -> Result<(Vec<ToolPrimitive>, ToolPlacements), ConcaveResolveError> {
        if self.concave_tiers.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        self.check_concave_resolvable()?;
        self.resolve_concave(planes, &self.concave_cutting_order())
    }

    /// The tools for a flat mesh already prepared with its arrangement vertices.
    /// Keep the validation order of `concave_tools_from_planes`, including for an
    /// invalid tier in a design whose flat stone also failed to close.
    pub(crate) fn concave_tools_in(
        &self,
        status: &SolidStatus,
        measured: Option<&(SolidMetrics, Vec<DVec3>)>,
    ) -> Result<(Vec<ToolPrimitive>, ToolPlacements), ConcaveResolveError> {
        if self.concave_tiers.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        self.check_concave_resolvable()?;
        if let SolidStatus::Incomplete { reason } = status {
            return Err(ConcaveResolveError::Incomplete(*reason));
        }
        let (metrics, vertices) = measured.ok_or(ConcaveResolveError::NoFlatSolid)?;
        place_tools(
            self.concave_frame,
            metrics,
            vertices,
            &self.concave_tiers,
            &self.concave_cutting_order(),
            (self.meta.gear_index_offset, self.meta.gear_teeth),
        )
    }

    /// The tools to measure or draw with `planes` ([`Self::planes_from_solved`]):
    /// [`Self::concave_tools_from_planes`] with a failure read as "no tools".
    ///
    /// This compatibility helper supplies a flat-only representation after any resolution
    /// error, including incomplete reconstruction. Use [`Self::concave_tools_from_planes`]
    /// when a caller must establish that it has finished geometry before measuring or drawing.
    /// Empty without measuring anything for a design without concave tiers.
    #[must_use]
    pub fn tools_for_scoring(&self, planes: &[(DVec3, f64)]) -> Vec<ToolPrimitive> {
        #[cfg(test)]
        crate::design::timing_support::count_tools_call();
        self.concave_tools_from_planes(planes)
            .map_or_default(|(tools, _)| tools)
    }

    /// Tools of the concave tiers that precede `through` in
    /// [`Self::cutting_order`]: the concave half of "the stone after
    /// step k" for the Cut slider. `through` itself is not included, and a
    /// `through` that is not in the order (a stale index) means "every tier",
    /// like [`Self::planes_through_tier`] past the end.
    ///
    /// The tools are the finished stone's tools for those tiers, bit for bit: a
    /// partial stone is not re-measured, because `W` is the finished width by
    /// definition (see `stone_width`).
    ///
    /// # Errors
    ///
    /// As [`Self::concave_tools_from_solved`].
    ///
    /// [`ConcaveResolveError::Mismatch`] as for [`Self::concave_tools_from_solved`].
    pub fn concave_tools_through_tier(
        &self,
        solved: &[SolvedTier],
        through: TierRef,
    ) -> Result<(Vec<ToolPrimitive>, ToolPlacements), ConcaveResolveError> {
        if self.concave_tiers.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        self.check_concave_resolvable()?;
        let order: Vec<usize> = self
            .cutting_order()
            .into_iter()
            .take_while(|&tier| tier != through)
            .filter_map(|tier| match tier {
                TierRef::Concave(i) => Some(i),
                TierRef::Flat(_) => None,
            })
            .collect();
        let masts = AlignedMasts::try_new(self, solved)?;
        let planes = self.planes_from_aligned(&masts);
        self.resolve_concave(&planes, &order)
    }

    /// Planes and tools in one call, so the flat arrangement is built once.
    /// `tools` is empty for a design without concave tiers, and `planes` is then
    /// exactly [`Self::planes_from_solved`].
    ///
    /// # Errors
    ///
    /// As [`Self::concave_tools_from_solved`], and [`ConcaveResolveError::Mismatch`] when
    /// `solved` does not have one entry per flat tier, concave tiers or not.
    pub fn geometry_from_solved(
        &self,
        solved: &[SolvedTier],
    ) -> Result<FlatAndTools, ConcaveResolveError> {
        let masts = AlignedMasts::try_new(self, solved)?;
        let planes = self.planes_from_aligned(&masts);
        if self.concave_tiers.is_empty() {
            return Ok((planes, Vec::new(), Vec::new()));
        }
        self.check_concave_resolvable()?;
        let (tools, placements) = self.resolve_concave(&planes, &self.concave_cutting_order())?;
        Ok((planes, tools, placements))
    }

    /// [`Self::geometry_from_solved`] for a caller that already arranged the flat stone:
    /// the tools are placed on `flat`, the metrics and the distinct vertices of that stone
    /// (`None` when it does not measure), so the planes are not arranged a second time.
    ///
    /// # Errors
    ///
    /// As [`Self::geometry_from_solved`].
    pub(crate) fn geometry_on_flat(
        &self,
        solved: &[SolvedTier],
        flat: Option<(&SolidMetrics, &[DVec3])>,
    ) -> Result<FlatAndTools, ConcaveResolveError> {
        let masts = AlignedMasts::try_new(self, solved)?;
        let planes = self.planes_from_aligned(&masts);
        if self.concave_tiers.is_empty() {
            return Ok((planes, Vec::new(), Vec::new()));
        }
        self.check_concave_resolvable()?;
        let order = self.concave_cutting_order();
        if order.is_empty() {
            return Ok((planes, Vec::new(), Vec::new()));
        }
        let (metrics, vertices) = flat.ok_or(ConcaveResolveError::NoFlatSolid)?;
        let (tools, placements) = place_tools(
            self.concave_frame,
            metrics,
            vertices,
            &self.concave_tiers,
            &order,
            (self.meta.gear_index_offset, self.meta.gear_teeth),
        )?;
        Ok((planes, tools, placements))
    }

    /// [`Self::geometry_from_solved`] for a consumer that treats the FACET planes
    /// alone as the stone, as the rough planner does (the preform is a generous
    /// default cylinder, so a schedule that closes by itself is measured without
    /// it). Returns those facet planes (the arrangement without the leading
    /// preform planes) and the tools resolved against that same stone.
    ///
    /// The tools are placed on the stone the caller measures, not on the editor's
    /// preform-trimmed one: a tool's size is a fraction of the stone width `W` and
    /// its centre sits on a vertex of the stone, so resolving against another
    /// stone would carve the planner's stone with tools scaled to a different one.
    /// When the preform does not trim the facet stone (the usual case) the two
    /// agree exactly.
    ///
    /// An open facet stone (the facets alone do not close) has nothing to carve
    /// and no `W`: it returns no tools instead of
    /// [`ConcaveResolveError::NoFlatSolid`], because the caller classifies such a
    /// design as unbounded from its planes. An invalid tier or too many
    /// placements still fail first.
    ///
    /// # Errors
    ///
    /// [`ConcaveResolveError`] when a tier is invalid, there are too many placements, the mast
    /// list does not align, or reconstruction is incomplete.
    pub fn facet_geometry_from_solved(
        &self,
        solved: &[SolvedTier],
    ) -> Result<FacetsAndTools, ConcaveResolveError> {
        let masts = AlignedMasts::try_new(self, solved)?;
        let mut planes = self.planes_from_aligned(&masts);
        planes.drain(..self.preform.plane_count().min(planes.len()));
        if self.concave_tiers.is_empty() {
            return Ok((planes, Vec::new()));
        }
        self.check_concave_resolvable()?;
        match self.resolve_concave(&planes, &self.concave_cutting_order()) {
            Ok((tools, _)) => Ok((planes, tools)),
            Err(ConcaveResolveError::NoFlatSolid) => Ok((planes, Vec::new())),
            Err(e) => Err(e),
        }
    }

    /// [`Self::measure_from_solved_geom`]'s body: the flat stone's metrics with the carved
    /// volume, from one measure of the flat stone (the one that gives the tools their `W`).
    ///
    /// # Errors
    ///
    /// As [`Self::geometry_from_solved`].
    pub(super) fn carved_measure_from_solved(
        &self,
        solved: &[SolvedTier],
    ) -> Result<Option<SolidMetrics>, ConcaveResolveError> {
        let masts = AlignedMasts::try_new(self, solved)?;
        let planes = self.planes_from_aligned(&masts);
        if self.concave_tiers.is_empty() {
            return measure_solid_checked(&planes).map_err(ConcaveResolveError::Incomplete);
        }
        self.check_concave_resolvable()?;
        let resolved = resolve_ordered_measured(
            self.concave_frame,
            &planes,
            &self.concave_tiers,
            &self.concave_cutting_order(),
            (self.meta.gear_index_offset, self.meta.gear_teeth),
        )?;
        let flat = match resolved.flat {
            Some(metrics) => Some(metrics),
            None => measure_solid_checked(&planes).map_err(ConcaveResolveError::Incomplete)?,
        };
        Self::carved_metrics_checked(flat, &planes, &resolved.tools)
            .map_err(ConcaveResolveError::Incomplete)
    }

    /// Concave tier positions in cutting order.
    fn concave_cutting_order(&self) -> Vec<usize> {
        self.cutting_order()
            .into_iter()
            .filter_map(|tier| match tier {
                TierRef::Concave(i) => Some(i),
                TierRef::Flat(_) => None,
            })
            .collect()
    }

    /// The checks that need no geometry: tier validity and the placement ceiling.
    fn check_concave_resolvable(&self) -> Result<(), ConcaveResolveError> {
        self.validate_concave_tiers()
            .map_err(|(tier, error)| ConcaveResolveError::Invalid { tier, error })?;
        let count = distinct_placement_count(&self.concave_tiers, self.meta.gear_teeth);
        if count > MAX_TOOL_PRIMITIVES {
            return Err(ConcaveResolveError::TooManyPlacements {
                count,
                max: MAX_TOOL_PRIMITIVES,
            });
        }
        Ok(())
    }

    /// Emits one primitive per placement of `tiers` (concave positions, in the
    /// order to emit them) against the flat stone `planes`.
    fn resolve_concave(
        &self,
        planes: &[(DVec3, f64)],
        tiers: &[usize],
    ) -> Result<(Vec<ToolPrimitive>, ToolPlacements), ConcaveResolveError> {
        resolve_ordered(
            self.concave_frame,
            planes,
            &self.concave_tiers,
            tiers,
            (self.meta.gear_index_offset, self.meta.gear_teeth),
        )
    }
}

/// Emits one primitive per placement of `tiers[order[k]]`, in `order`, against the flat
/// stone `planes`, in the frame `frame`; `gear` is the index gear's
/// `(index offset in teeth, tooth count)`.
///
/// The one placement rule: [`Design`]'s resolvers and [`resolve_tiers_on_planes_in`] both
/// end here, so a tool is the same primitive whichever of them asked.
///
/// `W` is `stone_width` of `planes`, which must therefore be the FINISHED flat stone (or
/// the facet stone, for the planner), never a prefix.
fn resolve_ordered(
    frame_rule: ConcaveFrame,
    planes: &[(DVec3, f64)],
    tiers: &[ConcaveTier],
    order: &[usize],
    gear: (f64, i32),
) -> Result<(Vec<ToolPrimitive>, ToolPlacements), ConcaveResolveError> {
    resolve_ordered_measured(frame_rule, planes, tiers, order, gear)
        .map(|resolved| (resolved.tools, resolved.placements))
}

/// What [`resolve_ordered_measured`] gives.
struct Resolved {
    /// One primitive per distinct placement.
    tools: Vec<ToolPrimitive>,
    /// `(tier index, placement index)` for each primitive.
    placements: ToolPlacements,
    /// The metrics of the flat stone `planes`, measured once for `W`; `None` when `order` was
    /// empty and nothing was measured.
    flat: Option<SolidMetrics>,
}

/// [`resolve_ordered`] that also hands back the flat stone's metrics, which it measures to get
/// `W`, so a caller that wants them does not measure the same planes again.
fn resolve_ordered_measured(
    frame_rule: ConcaveFrame,
    planes: &[(DVec3, f64)],
    tiers: &[ConcaveTier],
    order: &[usize],
    gear: (f64, i32),
) -> Result<Resolved, ConcaveResolveError> {
    if order.is_empty() {
        return Ok(Resolved {
            tools: Vec::new(),
            placements: Vec::new(),
            flat: None,
        });
    }
    let (metrics, vertices) = measure_solid_with_vertices_checked(planes)
        .map_err(ConcaveResolveError::Incomplete)?
        .ok_or(ConcaveResolveError::NoFlatSolid)?;
    let (tools, placements) = place_tools(frame_rule, &metrics, &vertices, tiers, order, gear)?;
    Ok(Resolved {
        tools,
        placements,
        flat: Some(metrics),
    })
}

/// Shared placement rule for both the standalone resolver and a measured export.
/// Use the arrangement's distinct vertices in their original order for support ties.
fn place_tools(
    frame_rule: ConcaveFrame,
    metrics: &SolidMetrics,
    vertices: &[DVec3],
    tiers: &[ConcaveTier],
    order: &[usize],
    gear: (f64, i32),
) -> Result<(Vec<ToolPrimitive>, ToolPlacements), ConcaveResolveError> {
    let (gear_index_offset, gear_teeth) = gear;
    let width = stone_width(metrics);

    let mut tools: Vec<ToolPrimitive> = Vec::new();
    let mut placements = Vec::new();
    for &tier_index in order {
        let tier = &tiers[tier_index];
        for (placement, &index) in tier.indices.iter().enumerate() {
            let frame = try_dop_frame(tier.angle_deg, index, gear_index_offset, gear_teeth)
                .map_err(|error| ConcaveResolveError::Invalid {
                    tier: tier_index,
                    error: ConcaveTierError::ToolGeometry {
                        reason: error.to_string(),
                    },
                })?;
            // A position that an earlier placement of this tier already holds (0 and the
            // gear are one position) would emit a tool on top of the first one.
            if tier.indices[..placement]
                .iter()
                .any(|&earlier| same_wheel_position(earlier, index, gear_teeth))
            {
                continue;
            }
            let c0 = support_vertex_in(frame_rule, vertices, frame, width)
                .ok_or(ConcaveResolveError::NoFlatSolid)?;
            let centre = tool_centre(c0, width, frame, tier.displacement);
            let axis = tool_axis(tier, frame);
            let tool = primitive_for(tier, centre, axis, width);
            // The geometry narrows to `f32` here, so a finite tier can still
            // overflow or collapse; the kernel never sees such a primitive.
            tool.validate().map_err(|e| ConcaveResolveError::Invalid {
                tier: tier_index,
                error: ConcaveTierError::ToolGeometry {
                    reason: e.to_string(),
                },
            })?;
            // Two tiers (or a wheel position written two ways) can also land on the same
            // primitive to `f32` rounding; the carve must see it once.
            if tools
                .iter()
                .any(|emitted| coincident(emitted, &tool, width))
            {
                continue;
            }
            // The count before the geometry is an estimate of what resolves; the kernel's
            // ceiling is held by what was emitted.
            if tools.len() >= MAX_TOOL_PRIMITIVES {
                return Err(ConcaveResolveError::TooManyPlacements {
                    count: tools.len() + 1,
                    max: MAX_TOOL_PRIMITIVES,
                });
            }
            tools.push(tool);
            placements.push((tier_index, placement));
        }
    }
    Ok((tools, placements))
}

#[cfg(test)]
#[test]
fn an_unresolvable_placement_is_refused_before_periodic_deduplication() {
    let planes = [
        DVec3::X,
        DVec3::NEG_X,
        DVec3::Y,
        DVec3::NEG_Y,
        DVec3::Z,
        DVec3::NEG_Z,
    ]
    .map(|normal| (normal, 1.0));
    let design = Design::concave_fixture();
    let mut tier = design.concave_tiers[0].clone();
    tier.indices = vec![0.0, 8.0];
    let valid =
        resolve_ordered_measured(ConcaveFrame::V1, &planes, &[tier.clone()], &[0], (0.0, 8))
            .expect("valid periodic duplicates");
    assert_eq!(valid.tools.len(), 1);
    assert_eq!(valid.placements, [(0, 0)]);

    tier.indices[1] = 2.0_f64.powi(52);
    let refused = resolve_ordered_measured(ConcaveFrame::V1, &planes, &[tier], &[0], (0.0, 8));
    assert!(matches!(
        refused,
        Err(ConcaveResolveError::Invalid {
            tier: 0,
            error: ConcaveTierError::ToolGeometry { reason },
        }) if reason.contains("resolvable range")
    ));
}

/// How many tools the tiers' placements can resolve to at most, before any geometry: every
/// tier's wheel positions with the ones that are the same position counted once (`0` and the
/// gear are one position), as [`resolve_ordered`] emits them. A tier that lists a position
/// twice must not be refused for the repeats, since they resolve to one tool.
///
/// Sorted by position, so a tier with a great many indices is counted in `O(n log n)`.
fn distinct_placement_count(tiers: &[ConcaveTier], gear_teeth: i32) -> usize {
    let gear = f64::from(gear_teeth.unsigned_abs());
    let epsilon = crate::design::frosting::SAME_INDEX_EPSILON;
    tiers
        .iter()
        .map(|tier| {
            let mut positions: Vec<f64> = tier
                .indices
                .iter()
                .map(|&index| {
                    if gear > 0.0 {
                        index.rem_euclid(gear)
                    } else {
                        index
                    }
                })
                .collect();
            positions.sort_by(f64::total_cmp);
            let mut kept: Vec<f64> = Vec::new();
            for position in positions {
                match kept.last() {
                    Some(&last) if position - last < epsilon => {}
                    _ => kept.push(position),
                }
            }
            // The last position can sit on the first one across the end of the wheel.
            let wraps = gear > 0.0
                && kept.len() > 1
                && match (kept.first(), kept.last()) {
                    (Some(&first), Some(&last)) => first + gear - last < epsilon,
                    _ => false,
                };
            if wraps {
                kept.pop();
            }
            kept.len()
        })
        .sum()
}

/// Whether two index-wheel positions are the same: they differ by less than `1e-6` after
/// both are reduced modulo the gear, so `0` and the gear are one position.
fn same_wheel_position(a: f64, b: f64, gear_teeth: i32) -> bool {
    if gear_teeth == 0 {
        return (a - b).abs() < crate::design::frosting::SAME_INDEX_EPSILON;
    }
    let teeth = f64::from(gear_teeth.unsigned_abs());
    crate::design::frosting::same_wheel_position(a.rem_euclid(teeth), b.rem_euclid(teeth), teeth)
}

/// Whether two tool primitives are the same tool to `f32` rounding: same kind and sweep,
/// every lane within `1e-5` of the stone width `width` (at least `1e-5` itself).
fn coincident(a: &ToolPrimitive, b: &ToolPrimitive, width: f64) -> bool {
    let tolerance = super::concave_frame::narrow(1e-5 * width.max(1.0));
    let close =
        |x: &[f32; 4], y: &[f32; 4]| x.iter().zip(y).all(|(p, q)| (p - q).abs() <= tolerance);
    a.kind == b.kind
        && a.sweep_kind == b.sweep_kind
        && close(&a.origin, &b.origin)
        && close(&a.axis, &b.axis)
        && close(&a.profile, &b.profile)
        && close(&a.sweep_dir, &b.sweep_dir)
}

/// Resolves loose concave `tiers` (in the order given) against the flat stone `planes`,
/// in the frame `frame`.
///
/// The planes are `n . x <= m`. This is for a stone that has no [`Design`] to hold the
/// tiers: a library record that keeps its concave tiers only as rows of its angle table.
///
/// Each tier is validated against `gear_teeth` (the same rules a design applies, bar the
/// name clash with a flat tier, which needs the design) and the placements are counted
/// against [`MAX_TOOL_PRIMITIVES`]; the primitives are exactly the ones
/// [`Design::concave_tools_from_planes`] makes for a design of frame `frame` holding the
/// same tiers.
///
/// # Errors
///
/// [`ConcaveResolveError`] for an invalid tier, too many placements, an open flat stone or
/// incomplete reconstruction.
pub fn resolve_tiers_on_planes_in(
    frame: ConcaveFrame,
    planes: &[(DVec3, f64)],
    tiers: &[ConcaveTier],
    gear_teeth: i32,
    gear_index_offset: f64,
) -> Result<(Vec<ToolPrimitive>, ToolPlacements), ConcaveResolveError> {
    for (tier, candidate) in tiers.iter().enumerate() {
        candidate
            .validate(gear_teeth)
            .map_err(|error| ConcaveResolveError::Invalid { tier, error })?;
    }
    let count = distinct_placement_count(tiers, gear_teeth);
    if count > MAX_TOOL_PRIMITIVES {
        return Err(ConcaveResolveError::TooManyPlacements {
            count,
            max: MAX_TOOL_PRIMITIVES,
        });
    }
    let order: Vec<usize> = (0..tiers.len()).collect();
    resolve_ordered(
        frame,
        planes,
        tiers,
        &order,
        (gear_index_offset, gear_teeth),
    )
}
