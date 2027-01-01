use super::{
    BTreeMap, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, Design, FacetSide, FlatRing, InvalidReason,
    MIN_WIDTH, ManufacturabilityWarning, SolidStatus, SolvedTier, StoneAnalysis, StoneProportions,
    check_manufacturability, girdle_band_in, is_girdle_angle, is_horizontal_angle, mean_height,
    polygon_area, rings_by_plane, solid_facets_in, tier_hinges_in, tier_plane_ranges_aligned,
};
use crate::rating::PreparedStone;
use pleochroma::{
    geometry::{
        meet_solver::SolveControl, stone_metrics::build_solid_mesh_and_measure, tool::ToolPrimitive,
    },
    optics::raytracer::FacetFinish,
};
use pleochroma_cut_core::{
    DesignSolveError,
    meet_preservation::{MeetPreservationBaseline, PreservationViolation},
};

fn stale_analysis() -> InvalidReason {
    InvalidReason::Optics("The stone does not match the design. Check the design again.".into())
}

impl StoneAnalysis {
    fn matches_authored(&self, design: &Design) -> bool {
        let matches = |source: &Design| source == design && source.tier_ids_eq(design);
        self.authored().is_some_and(matches)
            && self
                .preservation
                .as_ref()
                .is_none_or(|baseline| matches(baseline.original()))
    }

    /// Whether this analysis was made for exactly `design`: its authored values, tier ids and
    /// planes.
    #[must_use]
    pub fn reusable_for(&self, design: &Design) -> bool {
        self.preservation.is_some()
            && self.matches_authored(design)
            && crate::solve_policy::usable_geometry(design, &self.solved)
            && pleochroma_cut_core::AlignedMasts::new(design, &self.solved).is_some_and(|masts| {
                design.planes_from_aligned(&masts) == self.planes
                    && tier_plane_ranges_aligned(design, &masts) == self.ranges
            })
    }

    /// Prepare one stone for all measurements of this analysis.
    pub(in crate::retarget) fn prepare_rating(
        &self,
        design: &Design,
    ) -> Result<PreparedStone, InvalidReason> {
        if !self.matches_authored(design) {
            return Err(stale_analysis());
        }
        #[cfg(test)]
        preparations::record();
        let stone = PreparedStone::new(design, &self.solved).map_err(InvalidReason::Optics)?;
        if stone.planes() != self.planes {
            return Err(stale_analysis());
        }
        Ok(stone)
    }

    /// The resolved tools of the measured stone. An empty list means no tools.
    ///
    /// # Errors
    ///
    /// Missing or inconsistent geometry or an unresolved tool placement.
    pub fn tools(&self) -> Result<Vec<ToolPrimitive>, InvalidReason> {
        let stone = self.prepare_rating(self.authored().ok_or_else(stale_analysis)?)?;
        Ok(stone.finished().geometry().tools.to_vec())
    }

    /// The measured stone's facet finishes in plane order. An empty list means polished.
    ///
    /// # Errors
    ///
    /// Missing or inconsistent geometry or an unresolved tool placement.
    pub fn finishes(&self) -> Result<Vec<FacetFinish>, InvalidReason> {
        let stone = self.prepare_rating(self.authored().ok_or_else(stale_analysis)?)?;
        Ok(stone.finished().finishes().to_vec())
    }
}

/// Why a controlled analysis stopped. Only a completed check can report a problem.
#[derive(Debug, Clone, PartialEq)]
pub enum AnalysisStop {
    /// The caller stopped the analysis before it finished.
    Cancelled,
    /// The stone could not be analyzed.
    Invalid(InvalidReason),
}

impl From<InvalidReason> for AnalysisStop {
    fn from(reason: InvalidReason) -> Self {
        Self::Invalid(reason)
    }
}

impl From<DesignSolveError> for AnalysisStop {
    fn from(error: DesignSolveError) -> Self {
        if error.is_cancelled() {
            return Self::Cancelled;
        }
        Self::Invalid(match error {
            DesignSolveError::Solve(solve) => InvalidReason::Solve(solve),
            DesignSolveError::Preservation(violation) => InvalidReason::Preservation(violation),
            other => InvalidReason::DoesNotSolve(other.to_string()),
        })
    }
}

/// Solves `design` and measures the stone. With `with_hinges`, also captures the
/// original meet network and reads the hinges and meet targets for re-anchoring.
///
/// # Errors
///
/// Returns the solve or geometry failure, or [`InvalidReason::BaselineUnavailable`]
/// when the original meet network could not be captured.
pub fn analyze(design: &Design, with_hinges: bool) -> Result<StoneAnalysis, InvalidReason> {
    // Use solve_with even without a stop flag. solve() would discard the plane count
    // and return placeholder masts when the solver reaches its limit.
    match analyze_controlled(design, with_hinges, &SolveControl::default()) {
        Ok(stone) => Ok(stone),
        Err(AnalysisStop::Invalid(reason)) => Err(reason),
        Err(AnalysisStop::Cancelled) => unreachable!("the default solve control cannot cancel"),
    }
}

/// Analysis with cancellation checked inside every authoring solve.
///
/// # Errors
///
/// [`AnalysisStop::Cancelled`] when interrupted, otherwise [`AnalysisStop::Invalid`]
/// with the same reason as [`analyze`].
pub fn analyze_controlled(
    design: &Design,
    with_hinges: bool,
    control: &SolveControl<'_>,
) -> Result<StoneAnalysis, AnalysisStop> {
    #[cfg(test)]
    solve_runs::record();
    let solved = design.solve_with(control)?;
    analyze_solved_controlled(design, solved, with_hinges, control)
}

fn check_depths(design: &Design, solved: &[SolvedTier]) -> Result<(), InvalidReason> {
    if crate::solve_policy::usable_geometry(design, solved) {
        return Ok(());
    }
    if design.exceeds_plane_cap() {
        return Err(InvalidReason::PlaneLimit);
    }
    Err(InvalidReason::DoesNotSolve(
        "One or more tier depths could not be solved. Check the depth rules.".into(),
    ))
}

fn closed_mesh(status: SolidStatus) -> Result<super::SolidMesh, InvalidReason> {
    match status {
        SolidStatus::Closed(mesh) => Ok(mesh),
        SolidStatus::Incomplete { reason } => Err(InvalidReason::Incomplete(reason)),
        SolidStatus::Unbounded { .. } | SolidStatus::Degenerate { .. } => {
            Err(InvalidReason::NotClosed)
        }
    }
}

fn capture_baseline(
    design: &Design,
    control: &SolveControl<'_>,
) -> Result<std::sync::Arc<MeetPreservationBaseline>, AnalysisStop> {
    MeetPreservationBaseline::capture_controlled(design, control)
        .map(std::sync::Arc::new)
        .map_err(|error| match error {
            PreservationViolation::Cancelled => AnalysisStop::Cancelled,
            other => AnalysisStop::Invalid(InvalidReason::BaselineUnavailable(other)),
        })
}

/// Measures the stone `solved` describes for `design`: the measuring half of
/// [`analyze_controlled`] once the design's masts are solved. The crate's internal path for
/// a caller that already holds `design`'s own solve ([`crate::retarget::keep_meets`]).
///
/// # Errors
///
/// As [`analyze_controlled`]. Mismatched or unusable masts are rejected before capture.
pub(in crate::retarget) fn analyze_solved_controlled(
    design: &Design,
    solved: Vec<SolvedTier>,
    with_hinges: bool,
    control: &SolveControl<'_>,
) -> Result<StoneAnalysis, AnalysisStop> {
    if !with_hinges && control.is_cancelled() {
        return Err(AnalysisStop::Cancelled);
    }
    let masts = pleochroma_cut_core::AlignedMasts::try_new(design, &solved)
        .map_err(|mismatch| InvalidReason::DoesNotSolve(mismatch.to_string()))?;
    check_depths(design, &solved)?;
    let preservation = with_hinges
        .then(|| capture_baseline(design, control))
        .transpose()?;

    let planes = design.planes_from_aligned(&masts);
    // One arrangement for the mesh and the measures.
    let (status, metrics) = build_solid_mesh_and_measure(&planes);
    let mesh = closed_mesh(status)?;
    let metrics = metrics.ok_or(InvalidReason::NotClosed)?;
    let proportions = StoneProportions::from_solid(&metrics, &mesh, &planes);
    let facets = solid_facets_in(design, &masts, &planes, &mesh);
    let ranges = tier_plane_ranges_aligned(design, &masts);
    let girdle_thinnest_percent = girdle_band_in(design, &ranges, &planes, &mesh)
        .filter(|_| metrics.width_axis > MIN_WIDTH)
        .map(|band| 100.0 * band.min_thickness / metrics.width_axis);
    let rings = rings_by_plane(&mesh);

    let mut flats = Vec::new();
    let mut band: Option<(f64, f64)> = None;
    for (tier_index, (tier, range)) in design.tiers.iter().zip(&ranges).enumerate() {
        if is_horizontal_angle(tier.angle_deg) {
            let ring = range.clone().find_map(|plane| rings.get(&plane));
            if let Some(ring) = ring {
                flats.push(FlatRing {
                    tier_index,
                    side: FacetSide::of_angle_deg(tier.angle_deg),
                    area: polygon_area(ring),
                    height: mean_height(ring),
                });
            }
        } else if is_girdle_angle(tier.angle_deg) {
            for plane in range.clone() {
                if let Some(&ring) = rings.get(&plane) {
                    for vertex in ring {
                        band = Some(band.map_or((vertex.y, vertex.y), |(lo, hi)| {
                            (lo.min(vertex.y), hi.max(vertex.y))
                        }));
                    }
                }
            }
        }
    }

    let undersized =
        check_manufacturability(design, &solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2)
            .into_iter()
            .filter_map(|warning| match warning {
                ManufacturabilityWarning::UndersizedFacet { tier_index, .. } => Some(tier_index),
                _ => None,
            })
            .collect();
    let hinges = if with_hinges {
        tier_hinges_in(design, &masts, &planes, &mesh)
    } else {
        BTreeMap::new()
    };
    // The original's meet points, which a retarget's candidate is re-anchored to (see
    // `keep_meets`). One solid per tier, so only for the original.
    let meet_targets = if with_hinges {
        design.meet_targets(&solved).unwrap_or_default()
    } else {
        Vec::new()
    };
    let crown_to_pavilion = match (proportions.crown_height, proportions.pavilion_depth) {
        (Some(crown), Some(pavilion)) if pavilion > MIN_WIDTH => Some(crown / pavilion),
        _ => None,
    };
    let depth_percent = (metrics.width_axis > MIN_WIDTH)
        .then_some(100.0 * proportions.total_depth / metrics.width_axis);
    Ok(StoneAnalysis {
        preservation,
        authored: Some(std::sync::Arc::new(design.clone())),
        columns: with_hinges.then(std::sync::Arc::default),
        girdle_percent: proportions.girdle_to_width_percent,
        girdle_thinnest_percent,
        table_percent: proportions.table_percent,
        crown_height: proportions.crown_height,
        pavilion_depth: proportions.pavilion_depth,
        crown_to_pavilion,
        depth_percent,
        facets,
        flats,
        girdle_band: band,
        undersized,
        hinges,
        meet_targets,
        ranges,
        solved,
        planes,
        mesh: std::sync::Arc::new(mesh),
    })
}

/// Counts the solves [`analyze_controlled`] makes on this thread, for tests that pin how
/// often a check or a meet-keeping step solves a stone.
#[cfg(test)]
pub(in crate::retarget) mod solve_runs {
    use std::cell::Cell;

    thread_local! {
        static RUNS: Cell<usize> = const { Cell::new(0) };
    }

    /// Counts one solve of [`super::analyze_controlled`].
    pub(super) fn record() {
        RUNS.set(RUNS.get() + 1);
    }

    /// Sets this thread's solve count back to zero.
    pub(in crate::retarget) fn reset() {
        RUNS.set(0);
    }

    /// The solves [`super::analyze_controlled`] made on this thread since the last reset.
    pub(in crate::retarget) fn runs() -> usize {
        RUNS.get()
    }
}

/// Counts the stone preparations ([`crate::rating::PreparedStone`]) of
/// [`StoneAnalysis::prepare_rating`] on this thread, for tests that pin that a stone is
/// prepared once for both of its columns.
#[cfg(test)]
pub(in crate::retarget) mod preparations {
    use std::cell::Cell;

    thread_local! {
        static RUNS: Cell<usize> = const { Cell::new(0) };
    }

    /// Counts one stone preparation of [`super::StoneAnalysis::prepare_rating`].
    pub(super) fn record() {
        RUNS.set(RUNS.get() + 1);
    }

    /// Sets this thread's preparation count back to zero.
    pub(in crate::retarget) fn reset() {
        RUNS.set(0);
    }

    /// The preparations [`super::StoneAnalysis::prepare_rating`] made on this thread since
    /// the last reset.
    pub(in crate::retarget) fn runs() -> usize {
        RUNS.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::retarget::test_fixtures::brilliant;
    use pleochroma::geometry::stone_metrics::{build_solid_mesh, measure_solid};

    #[test]
    fn a_cancelled_analysis_is_a_stop_not_a_reason() {
        use std::sync::atomic::AtomicBool;

        let design = brilliant();
        let flag = AtomicBool::new(true);
        let control = SolveControl::with_cancel(&flag);
        assert_eq!(
            analyze_controlled(&design, true, &control).unwrap_err(),
            AnalysisStop::Cancelled
        );
        // A stop first seen while capturing the network has the same meaning.
        let solved = design.solve().expect("the uncancelled solve completes");
        for with_hinges in [false, true] {
            assert_eq!(
                analyze_solved_controlled(&design, solved.clone(), with_hinges, &control)
                    .unwrap_err(),
                AnalysisStop::Cancelled
            );
        }
        let complete = analyze_controlled(&design, true, &SolveControl::default())
            .expect("the uncancelled analysis completes");
        assert!(complete.preservation.is_some());
    }

    #[test]
    fn incomplete_geometry_is_not_an_open_stone() {
        use pleochroma::geometry::stone_metrics::SolidIncompleteReason;
        let reason = SolidIncompleteReason::ResourceLimit;
        let incomplete = closed_mesh(SolidStatus::Incomplete { reason }).unwrap_err();
        assert_eq!(incomplete, InvalidReason::Incomplete(reason));
        assert_eq!(
            incomplete.message(),
            "The stone could not be measured (geometry resource limit reached). Reduce symmetry or split the design."
        );
        let open = closed_mesh(SolidStatus::Unbounded { escaping: vec![3] }).unwrap_err();
        assert_eq!(open, InvalidReason::NotClosed);
        assert_eq!(
            open.message(),
            "The retargeted facets no longer enclose a stone."
        );
    }

    #[test]
    fn a_short_mast_list_does_not_analyze() {
        let design = brilliant();
        let mut solved = design.solve().unwrap();
        solved.pop();
        let Err(mismatch) = pleochroma_cut_core::AlignedMasts::try_new(&design, &solved) else {
            panic!("a row is missing");
        };
        for hinges in [false, true] {
            assert_eq!(
                analyze_solved_controlled(
                    &design,
                    solved.clone(),
                    hinges,
                    &pleochroma::geometry::meet_solver::SolveControl::default(),
                )
                .unwrap_err(),
                AnalysisStop::Invalid(InvalidReason::DoesNotSolve(mismatch.to_string()))
            );
        }
    }

    #[test]
    fn only_a_usable_solve_can_be_measured_or_used_for_hinges() {
        use pleochroma::geometry::meet_solver::SolveStrategy;

        let design = brilliant();
        let solved = design.solve().expect("brilliant solves");
        let mut failed = solved.clone();
        failed[0].strategy = SolveStrategy::Failed;
        let mut nonfinite = solved.clone();
        nonfinite[0].mast = f64::NAN;
        let mut over = design.clone();
        over.ensure_tier_ids();
        over.tiers[0].constraint =
            pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference(0.0);
        over.tier_targets.insert(
            over.tier_ids[0],
            pleochroma_cut_core::TierTarget::DepthMm(1.0),
        );
        over.tiers[1].indices = (0..401).map(f64::from).collect();
        assert!(over.exceeds_plane_cap());
        assert_eq!(
            InvalidReason::PlaneLimit.message(),
            "The design exceeds the solver's plane limit. Reduce symmetry or split the design."
        );
        let mut placeholder = solved.clone();
        placeholder[0].mast = 0.0;
        assert!(matches!(
            placeholder[0].strategy,
            SolveStrategy::ScaleReference
        ));
        let control = pleochroma::geometry::meet_solver::SolveControl::default();
        for hinges in [false, true] {
            let measured = analyze_solved_controlled(&design, solved.clone(), hinges, &control)
                .expect("valid geometry");
            assert!(measured.depth_percent.is_some());
            assert_eq!(measured.preservation.is_some(), hinges);
            for bad in [&failed, &nonfinite] {
                assert_eq!(
                    analyze_solved_controlled(&design, bad.clone(), hinges, &control).unwrap_err(),
                    AnalysisStop::Invalid(InvalidReason::DoesNotSolve(
                        "One or more tier depths could not be solved. Check the depth rules."
                            .to_string()
                    ))
                );
            }
            assert_eq!(
                analyze_solved_controlled(&over, placeholder.clone(), hinges, &control)
                    .unwrap_err(),
                AnalysisStop::Invalid(InvalidReason::PlaneLimit)
            );
        }
    }

    #[test]
    fn only_a_complete_matching_analysis_can_supply_a_column() {
        use crate::retarget::metrics::{measure_analysis_column, reference::count_columns};
        use pleochroma::{geometry::meet_solver::SolveStrategy, optics::materials::GemMaterial};

        let design = Design::concave_fixture();
        let gem = GemMaterial::diamond();
        let original = analyze(&design, false).expect("a closed carved design");
        assert!(measure_analysis_column(&original, &gem).is_some());
        let mut missing = original.clone();
        missing.authored = None;
        let mut stale = original.clone();
        stale.planes[0].1 += 0.125;
        let mut failed = original.clone();
        failed.solved[0].strategy = SolveStrategy::Failed;
        let mut short = original.clone();
        short.solved.pop();
        let mut nonfinite = original.clone();
        nonfinite.solved[0].mast = f64::NAN;
        let mut shell = design;
        shell.concave_tiers.clear();
        assert!(original.prepare_rating(&shell).is_err());
        assert_eq!(shell.planes_from_solved(&original.solved), original.planes);
        for bad in [missing, stale, failed, short, nonfinite] {
            assert!(bad.tools().is_err());
            assert!(bad.finishes().is_err());
            let (column, count) = count_columns(|| measure_analysis_column(&bad, &gem));
            assert_eq!(column, None);
            assert_eq!(count, 0);
        }
    }

    #[test]
    fn an_analysis_belongs_to_exactly_one_design() {
        use pleochroma::geometry::meet_solver::MeetConstraint;

        let mut design = brilliant();
        design.material.name = Some("Diamond".into());
        design.ensure_tier_ids();
        let unhinged = analyze(&design, false).expect("the stone closes");
        assert!(!unhinged.reusable_for(&design), "no captured meets");

        let analysis = analyze(&design, true).expect("the stone closes");
        assert!(analysis.reusable_for(&design));

        let mut renamed = design.clone();
        renamed.tiers[0].name.push('x');
        let mut deeper = design.clone();
        let depth = deeper
            .tiers
            .iter_mut()
            .find_map(|tier| match &mut tier.constraint {
                MeetConstraint::ScaleReference(depth) => Some(depth),
                _ => None,
            })
            .expect("the brilliant has a typed depth");
        *depth += 0.05;
        let mut swapped = design.clone();
        swapped.tier_ids.swap(0, 1);
        let mut shorter = design.clone();
        shorter.tiers.pop();
        shorter.tier_ids.pop();
        for (what, changed) in [
            ("name", renamed),
            ("depth", deeper),
            ("tier ids", swapped),
            ("tier count", shorter),
        ] {
            assert!(!analysis.reusable_for(&changed), "{what}");
        }
    }

    #[test]
    fn a_cache_without_its_authored_design_is_rebuilt() {
        use crate::retarget::{
            CrownShift,
            check::{CheckInputs, MetricsRequest, run_check},
            tests::{plan_for, resolved},
        };
        use std::sync::Arc;

        let mut design = brilliant();
        design.material.name = Some("Diamond".into());
        let target = resolved(&design.material);
        let plan = plan_for(&design, &target, CrownShift::default(), &[]);
        let mut missing = analyze(&design, true).expect("the original stone closes");
        missing.authored = None;
        let cache = Arc::new(Ok(missing));
        let inputs = CheckInputs {
            design: &design,
            plan: &plan,
            current_gem: None,
            girdle: None,
            metrics: MetricsRequest::Skip,
        };
        let (fresh, checked) =
            run_check(&inputs, Some(Arc::clone(&cache)), &|| false).expect("the check completes");
        assert!(!Arc::ptr_eq(&cache, &fresh));
        assert!(
            fresh
                .as_ref()
                .as_ref()
                .is_ok_and(|value| value.reusable_for(&design))
        );
        assert!(!checked.metrics.any());
    }

    fn bits(value: Option<f64>) -> Option<u64> {
        value.map(f64::to_bits)
    }

    /// The analysis builds the mesh and the measures from one arrangement; every figure it
    /// reads from them equals the one the two separate calls give, bit for bit.
    #[test]
    fn the_shared_arrangement_gives_the_figures_of_the_separate_calls_bit_for_bit() {
        let analysis = analyze(&brilliant(), false).unwrap();
        let planes = analysis.planes.clone();
        let SolidStatus::Closed(mesh) = build_solid_mesh(&planes) else {
            panic!("the brilliant closes");
        };
        let metrics = measure_solid(&planes).expect("the brilliant measures");
        let expected = StoneProportions::from_solid(&metrics, &mesh, &planes);

        assert_eq!(
            bits(analysis.girdle_percent),
            bits(expected.girdle_to_width_percent)
        );
        assert_eq!(bits(analysis.table_percent), bits(expected.table_percent));
        assert_eq!(bits(analysis.crown_height), bits(expected.crown_height));
        assert_eq!(bits(analysis.pavilion_depth), bits(expected.pavilion_depth));
        let depth_percent = (metrics.width_axis > MIN_WIDTH)
            .then_some(100.0 * expected.total_depth / metrics.width_axis);
        assert_eq!(bits(analysis.depth_percent), bits(depth_percent));
        let crown_to_pavilion = match (expected.crown_height, expected.pavilion_depth) {
            (Some(crown), Some(pavilion)) if pavilion > MIN_WIDTH => Some(crown / pavilion),
            _ => None,
        };
        assert_eq!(bits(analysis.crown_to_pavilion), bits(crown_to_pavilion));
    }

    /// The analysis keeps the closed mesh it measured, so a caller that needs the live facets
    /// (a fix comparing two stones) reads it instead of building the mesh again.
    #[test]
    fn the_analysis_keeps_the_mesh_it_measured() {
        let analysis = analyze(&brilliant(), false).expect("the brilliant closes");
        let SolidStatus::Closed(mesh) = build_solid_mesh(&analysis.planes) else {
            panic!("the brilliant closes");
        };
        assert_eq!(analysis.mesh.positions, mesh.positions);
        assert_eq!(analysis.mesh.rings, mesh.rings);
    }
}
