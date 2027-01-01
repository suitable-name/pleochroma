//! The full plane arrangement a [`Design`] bounds ([`Design::planes`] and
//! siblings), the solid it meshes to ([`Design::status`]/[`Design::measure`]),
//! and the cheater/azimuth-offset rotation ([`cheater_rotation`]) that
//! keeps every production plane consumer agreeing with the cut sheet. Every plane list
//! here, the partial ones included, is read from [`Design::planes_with_provenance`]'s one
//! construction, so none of them can drift from it in order or in a bit.

use super::{AlignedMasts, ConcaveResolveError, ToolPlacements, provenance::ProvenancedPlane};
use crate::design::{Design, DesignSolveError, SolveMismatch, TierRef};
use glam::DVec3;
use pleochroma::geometry::{
    meet_solver::SolvedTier,
    stone_metrics::{
        SolidIncompleteReason, SolidMetrics, SolidStatus, build_solid_mesh, build_solid_mesh_geom,
        measure_solid, mesh_volume,
    },
    tool::ToolPrimitive,
};
use pleochroma_formats::asc::AscSchedule;

impl Design {
    /// The full plane arrangement this design bounds: the preform's own closed
    /// plane set (shifted by [`Self::preform_y_offset`] -- see
    /// [`crate::preform::PreformSpec::planes_offset`]), plus one plane per facet
    /// the schedule's tiers describe (via [`Self::to_asc_schedule`] then
    /// [`pleochroma::geometry::cuts::StandardGemCuts::from_asc_schedule`], the same production path a real
    /// `.asc` file's recorded masts go through).
    ///
    /// Plane order is preform planes first, then schedule planes in tier order.
    ///
    /// # Errors
    ///
    /// Propagates [`Self::solve`]'s error: no scale is invented to build a plane set.
    pub fn planes(&self) -> Result<Vec<(DVec3, f64)>, DesignSolveError> {
        let masts = self.solve_aligned()?;
        Ok(self.planes_from_aligned(&masts))
    }

    /// [`Self::planes`]'s arrangement-building half, taking masts already proven to belong to
    /// this design: no solve, and no panic on a length mismatch (the proof is the type).
    ///
    /// This is the form every production caller uses. It is [`Self::planes_with_provenance`]
    /// without the provenance, bit for bit.
    #[must_use]
    pub fn planes_from_aligned(&self, masts: &AlignedMasts<'_>) -> Vec<(DVec3, f64)> {
        self.planes_with_provenance(masts).into_halfspaces()
    }

    /// [`Self::planes_from_aligned`] for a mast list not proven aligned. For tests and the
    /// `pleochroma-ai` crate only: production code builds an [`AlignedMasts`]
    /// ([`AlignedMasts::try_new`]) and reports a mismatch through its own error path.
    ///
    /// # Panics
    ///
    /// When `solved` does not have one entry per tier (see [`Self::to_asc_schedule_from_solved`]).
    #[must_use]
    pub fn planes_from_solved(&self, solved: &[SolvedTier]) -> Vec<(DVec3, f64)> {
        self.planes_and_schedule_from_solved(solved).0
    }

    /// [`Self::planes_from_solved`] with the schedule its facet planes were built from, for a
    /// caller that needs both (the tier boundaries of the facet planes, say) and would
    /// otherwise build the schedule twice.
    ///
    /// # Panics
    ///
    /// Same alignment contract as [`Self::planes_from_solved`].
    pub(crate) fn planes_and_schedule_from_solved(
        &self,
        solved: &[SolvedTier],
    ) -> (Vec<(DVec3, f64)>, AscSchedule) {
        let schedule = self.geometry_schedule_from_solved(solved);
        (self.planes_from_schedule(&schedule), schedule)
    }

    /// The arrangement [`Self::planes_from_solved`] gives, from the schedule it builds: the
    /// preform's planes, then the schedule's facet planes with the cheater offsets applied.
    /// `schedule` must be this design's own ([`Self::to_asc_schedule_from_solved`]).
    ///
    /// One construction with [`Self::planes_with_provenance`]: this is its planes without the
    /// provenance, so the two cannot differ in order or in a bit.
    pub(crate) fn planes_from_schedule(&self, schedule: &AscSchedule) -> Vec<(DVec3, f64)> {
        self.planes_with_provenance_from_schedule(schedule)
            .into_halfspaces()
    }

    /// The solid this design currently bounds, or which planes are keeping it from
    /// closing -- see [`SolidStatus`]. Recomputed from scratch every call (meshing
    /// is cheap relative to a render pass); an editor calls this after every edit.
    ///
    /// # Errors
    ///
    /// Propagates [`Self::planes`]'s error.
    pub fn status(&self) -> Result<SolidStatus, DesignSolveError> {
        Ok(build_solid_mesh(&self.planes()?))
    }

    /// Convenience: `true` iff [`Self::status`] is `Ok(SolidStatus::Closed(_))`.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        matches!(self.status(), Ok(SolidStatus::Closed(_)))
    }

    /// This design's physical measurements (volume, width/length, crown/pavilion/
    /// total height), or `None` when it isn't currently a closed solid. A thin
    /// wrapper over [`measure_solid`] on [`Self::planes`] for a caller that wants
    /// the scalar figures without the mesh.
    ///
    /// # Errors
    ///
    /// Propagates [`Self::planes`]'s error.
    pub fn measure(&self) -> Result<Option<SolidMetrics>, DesignSolveError> {
        Ok(measure_solid(&self.planes()?))
    }

    /// [`Self::status`]'s concave twin for an already-solved design: the mesh of
    /// the flat stone minus every concave tool ([`build_solid_mesh_geom`]).
    /// Identical to `build_solid_mesh(&self.planes_from_solved(solved))` when the
    /// design has no concave tiers. A reconstruction refusal is returned as
    /// [`SolidStatus::Incomplete`], including when it stops tool placement.
    ///
    /// # Errors
    ///
    /// [`ConcaveResolveError`] when the concave tiers cannot be resolved for another reason or
    /// when `solved` does not have one entry per tier.
    pub fn status_from_solved_geom(
        &self,
        solved: &[SolvedTier],
    ) -> Result<SolidStatus, ConcaveResolveError> {
        match self.geometry_from_solved(solved) {
            Ok((planes, tools, _)) => Ok(build_solid_mesh_geom(&planes, &tools)),
            Err(ConcaveResolveError::Incomplete(reason)) => Ok(SolidStatus::Incomplete { reason }),
            Err(error) => Err(error),
        }
    }

    /// [`Self::measure`]'s concave twin for an already-solved design: the flat
    /// stone's metrics with `volume` replaced by the carved mesh's volume, which
    /// is what carat weight and yield must see. Width, length and heights stay
    /// the flat stone's: concave cuts never add material, and `W` is defined on the
    /// flat stone. Equal to `measure_solid` of the planes when the design has no concave
    /// tiers.
    ///
    /// `Ok(None)` when a planar stone is open or when tools remove all the material.
    ///
    /// # Errors
    ///
    /// [`ConcaveResolveError`] for unresolved concave tiers (including an open flat stone),
    /// an unmatched mast list or incomplete reconstruction.
    pub fn measure_from_solved_geom(
        &self,
        solved: &[SolvedTier],
    ) -> Result<Option<SolidMetrics>, ConcaveResolveError> {
        self.carved_measure_from_solved(solved)
    }

    /// The flat stone's `flat` metrics ([`measure_solid`] of `planes`) with `volume`
    /// replaced by the volume of the stone carved by `tools` ([`build_solid_mesh_geom`]).
    /// Every yield and carat figure reads this carved measure
    /// ([`Self::measure_from_solved_geom`] is this on a design's own geometry).
    ///
    /// With no tools this is `flat` itself. This compatibility helper returns `None` if
    /// the carve cannot finish. Use [`Self::carved_metrics_checked`] to retain that reason.
    #[must_use]
    pub fn carved_metrics(
        flat: Option<SolidMetrics>,
        planes: &[(DVec3, f64)],
        tools: &[ToolPrimitive],
    ) -> Option<SolidMetrics> {
        Self::carved_metrics_checked(flat, planes, tools)
            .ok()
            .flatten()
    }

    /// Measures the carved stone's volume, preserving a reconstruction refusal.
    ///
    /// Without tools this returns `flat` unchanged. With tools and completed geometry, the
    /// returned volume is from the carved mesh, or `None` when the stone does not close.
    ///
    /// # Errors
    ///
    /// Returns [`SolidIncompleteReason`] when reconstruction stops before classification.
    pub fn carved_metrics_checked(
        flat: Option<SolidMetrics>,
        planes: &[(DVec3, f64)],
        tools: &[ToolPrimitive],
    ) -> Result<Option<SolidMetrics>, SolidIncompleteReason> {
        if tools.is_empty() {
            return Ok(flat);
        }
        match build_solid_mesh_geom(planes, tools) {
            SolidStatus::Closed(mesh) => Ok(flat.map(|metrics| SolidMetrics {
                volume: mesh_volume(&mesh),
                ..metrics
            })),
            SolidStatus::Incomplete { reason } => Err(reason),
            SolidStatus::Unbounded { .. } | SolidStatus::Degenerate { .. } => Ok(None),
        }
    }

    /// [`Self::planes_from_solved`] restricted to the first `through_tier + 1` tiers (the
    /// preform's own planes, including [`Self::preform_y_offset`]'s shift, are always
    /// included): the stone as cut up to and including that tier, without a second solve.
    ///
    /// `through_tier >= self.tiers.len()` means "every tier", identical to
    /// [`Self::planes_from_solved`] itself.
    ///
    /// # Panics
    ///
    /// Same alignment contract as [`Self::planes_from_solved`]: `solved`
    /// must have one entry per tier `self` currently has, in the same order.
    #[must_use]
    pub fn planes_through_tier(
        &self,
        solved: &[SolvedTier],
        through_tier: usize,
    ) -> Vec<(DVec3, f64)> {
        self.try_planes_through_tier(solved, through_tier)
            .unwrap_or_else(|e| {
                panic!(
                    "planes_through_tier: `solved` ({} masts) is not aligned with this design's \
                     current {} tier(s)",
                    e.got_tiers, e.expected_tiers
                )
            })
    }

    /// Fallible sibling of [`Self::planes_through_tier`]: returns
    /// [`SolveMismatch`] instead of panicking when `solved` is not aligned
    /// with [`Self::tiers`].
    ///
    /// # Errors
    ///
    /// [`SolveMismatch`] when `solved.len() != self.tiers.len()`.
    pub fn try_planes_through_tier(
        &self,
        solved: &[SolvedTier],
        through_tier: usize,
    ) -> Result<Vec<(DVec3, f64)>, SolveMismatch> {
        // `saturating_add`, not `+`: `through_tier` comes from a UI slider, and a
        // caller passing `usize::MAX` to mean "everything" would otherwise overflow
        // and panic in a debug build. Saturating gives that caller exactly what it
        // asked for, since the `min` below clamps to the real tier count anyway.
        let cutoff = through_tier.saturating_add(1).min(self.tiers.len());
        // The arrangement of the FULL (untruncated) schedule, as the finished stone has it,
        // keeping the preform's planes and the planes the first `cutoff` tiers own: dedup
        // only drops a plane for an earlier one, so those are a prefix of the full list and
        // every plane is the one the finished stone draws.
        let schedule = self.try_geometry_schedule_from_solved(solved)?;
        Ok(self.planes_of_tiers_where(&schedule, |tier| tier < cutoff))
    }

    /// The preform's planes and the planes of every tier `shown` accepts, in the order and
    /// bits of [`Self::planes_with_provenance`] (one construction, then filtered by owner).
    fn planes_of_tiers_where(
        &self,
        schedule: &AscSchedule,
        shown: impl Fn(usize) -> bool,
    ) -> Vec<(DVec3, f64)> {
        self.planes_with_provenance_from_schedule(schedule)
            .as_slice()
            .iter()
            .filter(|plane| plane.cut().is_none_or(|cut| shown(cut.tier)))
            .map(ProvenancedPlane::halfspace)
            .collect()
    }

    /// The tiers the Cut slider walks, in the order they are cut: [`Self::cutting_order`], the
    /// order the printed cutting sheet, Cutting mode and "Build this design" follow, for a
    /// planar design as well as one with concave tiers. Flat and concave tiers each count as
    /// one step.
    ///
    /// The tiers shown at a step need not be a stored prefix; [`Self::try_planes_after_steps`]
    /// builds them from the visible set.
    #[must_use]
    pub fn preview_steps(&self) -> Vec<TierRef> {
        self.cutting_order()
    }

    /// How many steps [`Self::preview_steps`] has: every flat tier plus every concave
    /// tier. The Cut slider's last position ("Finished") is this many steps.
    #[must_use]
    pub const fn preview_step_count(&self) -> usize {
        self.tiers.len() + self.concave_tiers.len()
    }

    /// The preform's planes plus the facet planes of exactly the flat tiers `visible`
    /// marks (indexed like [`Self::tiers`]; a missing entry counts as visible), in
    /// tier order. Unlike [`Self::try_planes_through_tier`] the shown tiers need not
    /// be a prefix, which a design with concave tiers needs: its cutting order
    /// interleaves the stored one.
    ///
    /// Cheater offsets are resolved against the full schedule, as in
    /// [`Self::try_planes_through_tier`], so a shown tier is rotated exactly as in the
    /// finished stone.
    ///
    /// # Errors
    ///
    /// [`SolveMismatch`] when `solved.len() != self.tiers.len()`.
    pub fn try_planes_for_visible_tiers(
        &self,
        solved: &[SolvedTier],
        visible: &[bool],
    ) -> Result<Vec<(DVec3, f64)>, SolveMismatch> {
        let schedule = self.try_geometry_schedule_from_solved(solved)?;
        Ok(
            self.planes_of_tiers_where(&schedule, |tier| {
                visible.get(tier).copied().unwrap_or(true)
            }),
        )
    }

    /// The plane arrangement of the stone after its first `steps` of
    /// [`Self::preview_steps`]: `0` is the preform alone (the rough), and a `steps` at or
    /// past [`Self::preview_step_count`] is the finished stone, identical to
    /// [`Self::planes_from_solved`]. A concave step adds no flat plane (its tool comes from
    /// [`Self::concave_tools_after_steps`]).
    ///
    /// The rough needs no masts, so `solved` is not checked for it.
    ///
    /// # Errors
    ///
    /// [`SolveMismatch`] when a non-empty stone is asked for and
    /// `solved.len() != self.tiers.len()`.
    pub fn try_planes_after_steps(
        &self,
        solved: &[SolvedTier],
        steps: usize,
    ) -> Result<Vec<(DVec3, f64)>, SolveMismatch> {
        let order = self.preview_steps();
        if steps >= order.len() {
            return self.try_planes_through_tier(solved, usize::MAX);
        }
        let mut visible = vec![false; self.tiers.len()];
        for step in &order[..steps] {
            if let TierRef::Flat(index) = step
                && let Some(slot) = visible.get_mut(*index)
            {
                *slot = true;
            }
        }
        let leading = visible.iter().take_while(|&&shown| shown).count();
        if !visible.contains(&true) {
            return Ok(self.preform.planes_offset(self.preform_y_offset));
        }
        if visible[leading..].iter().all(|&shown| !shown) {
            // The shown tiers are a stored prefix: the same truncation as
            // `planes_through_tier`, so a planar design is unchanged by the new slider.
            return self.try_planes_through_tier(solved, leading - 1);
        }
        self.try_planes_for_visible_tiers(solved, &visible)
    }

    /// The tools of the concave tiers among the first `steps`
    /// [`Self::preview_steps`]: the concave half of [`Self::try_planes_after_steps`].
    /// Empty for the rough and for a design without concave tiers.
    ///
    /// A concave step's tools are the finished stone's tools for that tier (same `W`, same
    /// contact points), so the slider shows the groove or dimple the finished stone will
    /// carry, not a tool re-sized to the half-cut stone.
    ///
    /// # Errors
    ///
    /// As [`Self::concave_tools_from_solved`].
    ///
    /// # Panics
    ///
    /// As [`Self::concave_tools_from_solved`] when a tool is asked for: `solved` must
    /// have one entry per flat tier.
    pub fn concave_tools_after_steps(
        &self,
        solved: &[SolvedTier],
        steps: usize,
    ) -> Result<(Vec<ToolPrimitive>, ToolPlacements), ConcaveResolveError> {
        if self.concave_tiers.is_empty() || steps == 0 {
            return Ok((Vec::new(), Vec::new()));
        }
        match self.cutting_order().get(steps) {
            Some(&next) => self.concave_tools_through_tier(solved, next),
            None => self.concave_tools_from_solved(solved),
        }
    }

    /// Which tier (index into [`Self::tiers`]) contributed the facet plane at
    /// `plane_index` of [`Self::planes_from_solved`]'s combined arrangement, for example
    /// one of the escaping indices named by
    /// [`pleochroma::geometry::stone_metrics::SolidStatus::Unbounded`]. `plane_index` is an
    /// index into that combined arrangement, the preform's planes included: it is compared
    /// with the tiers' plane ranges as it is ([`crate::design::tier_plane_ranges`], which
    /// start after the preform's planes), and no plane count is subtracted from it.
    ///
    /// Returns `None` for a preform plane (before any tier's own
    /// contribution starts) or an index past the end of the arrangement --
    /// both mean "not a schedule-tier facet", not an error.
    ///
    /// The form every production caller uses: the masts are proven aligned, so there is no
    /// panic.
    #[must_use]
    pub fn tier_for_plane_index_aligned(
        &self,
        masts: &AlignedMasts<'_>,
        plane_index: usize,
    ) -> Option<usize> {
        if plane_index < self.preform.plane_count() {
            return None;
        }
        crate::design::hinge::tier_plane_ranges_aligned(self, masts)
            .iter()
            .position(|range| range.contains(&plane_index))
    }

    /// [`Self::tier_for_plane_index_aligned`] for a mast list not proven aligned. For tests and
    /// the `pleochroma-ai` crate only: production code builds an [`AlignedMasts`].
    ///
    /// # Panics
    ///
    /// Same alignment contract as [`Self::planes_from_solved`]: `solved` must
    /// have one entry per tier `self` currently has, in the same order.
    #[must_use]
    pub fn tier_for_plane_index(&self, solved: &[SolvedTier], plane_index: usize) -> Option<usize> {
        if plane_index < self.preform.plane_count() {
            return None;
        }
        crate::design::hinge::tier_plane_ranges(self, solved)
            .iter()
            .position(|range| range.contains(&plane_index))
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
impl Design {
    /// How many times the calling thread has solved a design so far, through
    /// [`Design::solve`], [`Design::solve_with`] or the `resolve_dirty` pair: the test-only
    /// witness the optimizer's "a certified candidate is not solved again" tests difference.
    /// Available in this crate's tests and with the `test-fixtures` feature (the cut app's
    /// Save and Export tests count solves per geometry).
    pub fn solve_call_count() -> usize {
        crate::design::solve::SOLVE_CALLS.with(std::cell::Cell::get)
    }
}

/// The rotation about the vertical axis that turns each plane of tier `tier` by that tier's
/// [`Design::cheater_offset_deg`], `None` for no offset -- the geometric half of a
/// "cheater"/azimuth-offset annotation. Without it the offset would print on the cut
/// sheet but be ignored by the solid. Rotating here keeps every consumer of these
/// planes (`design_to_gpu_planes`, the facet map, the manufacturability checks) in
/// agreement with the cut sheet.
///
/// # Sign convention
///
/// A positive `offset_deg` moves a tier's facet(s) toward HIGHER index numbers:
/// each facet's azimuth `phi` (see
/// [`pleochroma::geometry::cuts::StandardGemCuts::index_to_azimuth`], `2 pi (index + reference) / gear`)
/// becomes `phi + offset_deg`, the same direction as the index shift
/// `Design::to_asc_schedule_from_solved_with_cheater_offsets` bakes into the
/// exported `.asc` indices. Facet normals are `(sin(theta) cos(phi), +-cos(theta),
/// sin(theta) sin(phi))`, so this is a rotation about `+Y` by `-offset_deg` in
/// `glam::DMat3::from_rotation_y`'s sense (which maps `phi` to `phi - angle`).
/// Neither `.asc` nor `GemCad` define a sign for a cheater angle; this is the
/// crate's one convention, shared by the solid, the tracer, the diagram and the
/// export.
///
/// `n . x <= m`'s offset `m` is unchanged by any rotation about the origin
/// (rotation preserves distance from the axis), so only each plane's normal
/// moves.
///
/// The one place the rotation is built: [`Design::planes_with_provenance`] turns the planes
/// of a tier with it and decides which planes repeat an earlier one on the turned normals,
/// so two tiers that differ only by their offsets both keep their planes.
pub(super) fn cheater_rotation(design: &Design, tier: usize) -> Option<glam::DMat3> {
    let offset_deg = design.cheater_offset_deg(tier)?;
    // Negated: `from_rotation_y(a)` maps azimuth `phi` to `phi - a`, and a positive offset
    // must move the facet to `phi + offset` (see above).
    (offset_deg != 0.0).then(|| glam::DMat3::from_rotation_y(-offset_deg.to_radians()))
}

#[cfg(test)]
mod steps_tests;
