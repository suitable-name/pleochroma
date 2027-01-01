use super::{
    AffectedSurface, Plane, PreservationFacts, PreservationPolicy, PreservationViolation,
    provenance, telemetry::PhaseSlot,
};
use crate::{design::Design, manufacturability::polygon_area};
use glam::DVec3;
use pleochroma::geometry::{
    meet_solver::SolvedTier,
    stone_metrics::{SolidMesh, SolidMetrics, SolidStatus, build_solid_mesh_and_measure},
};
use pleochroma_formats::asc::AscSchedule;

mod topology;
use topology::Role;

mod census;
pub use census::{BaselineStructure, GateCheck, GateObjection, MeetMisses, ShapeDeltas};
mod branch;
pub use branch::BranchDiagnosis;
mod checks;
mod solve_gate;

/// One authoritative solve of a candidate: the geometry verdict and, when that verdict
/// is a refusal, the junction residuals of the same solved state.
#[derive(Debug)]
pub struct Assessment {
    /// The geometry verdict: what [`MeetPreservationBaseline::validate_controlled`] would
    /// answer when no requested turn is given; with one, the turn allowance is the smaller
    /// of the request's travel and the candidate's own ([`MeetPreservationBaseline::assess_authored`]).
    pub(crate) verdict: Result<PreservationFacts, PreservationViolation>,
    /// What [`MeetPreservationBaseline::residuals`] would answer; `None` for an accepted
    /// state (nothing to correct) or one whose residuals cannot be formed.
    pub(crate) residuals: Option<Vec<f64>>,
    /// The solve that certified an accepted state, so the caller does not solve the same
    /// design again: `Some` exactly when [`Self::verdict`] is `Ok`.
    ///
    /// Valid only for the exact `candidate` passed to [`MeetPreservationBaseline::assess_authored`]:
    /// consume it immediately, never carry it across a mutation of that design.
    pub(crate) solved: Option<Vec<SolvedTier>>,
    /// The planes, closed mesh and metrics of that same solve, from the one arrangement walk
    /// the gate made: `Some` exactly when [`Self::verdict`] is `Ok`. Same validity as
    /// [`Self::solved`].
    pub(crate) geometry: Option<CertifiedGeometry>,
}

/// The production planes of a certified candidate with the closed mesh and the metrics of
/// the one arrangement walk that produced both.
#[derive(Debug, Clone)]
pub struct CertifiedGeometry {
    pub(crate) planes: Vec<Plane>,
    pub(crate) mesh: SolidMesh,
    pub(crate) metrics: SolidMetrics,
    /// The geometry schedule the planes were built from
    /// ([`Design::planes_and_schedule_from_solved`]), so the flat manufacturability checks
    /// read the same one instead of building it again.
    pub(crate) schedule: AscSchedule,
}

/// A certified candidate with everything the gate measured of it, so the caller neither
/// solves nor arranges it again.
///
/// Returned by [`MeetPreservationBaseline::validate_and_solve_with_geometry`].
#[derive(Debug, Clone)]
pub struct SolvedGeometry {
    /// The facts of the gate's verdict.
    pub facts: PreservationFacts,
    /// The solved tiers of the candidate, exactly as the gate solved them.
    pub solved: Vec<SolvedTier>,
    /// The production planes of the candidate (`Design::planes_from_solved`): the rough's
    /// planes first.
    pub planes: Vec<(DVec3, f64)>,
    /// The closed mesh of `planes`.
    pub mesh: SolidMesh,
    /// The metrics of `planes`, from the same arrangement walk as `mesh`.
    pub metrics: SolidMetrics,
}

#[derive(Debug, Clone, PartialEq)]
struct Junction {
    point: DVec3,
    support: Vec<usize>,
    basis: [usize; 3],
    /// The largest distance of a support plane from `point` (model units): the miss the
    /// design itself has at this meet, at most the identification radius.
    slack: f64,
}

/// The radius, as a fraction of the stone, at which meets are identified: plane-triple
/// points within it are one junction and a plane within it belongs to the junction.
///
/// The reproduction bar stays `2e-6` of the stone. `3e-4` is 3 micrometres on a 10 mm stone:
/// an edge shorter than that can be neither cut nor seen, so corners that close are one meet
/// to the cutter and a design is not held to an edge of that length. `GemCad` 4.x files carry
/// 5-decimal masts whose meets miss by `2e-6 .. 2e-5` of the stone, far inside the radius;
/// identifying at the reproduction bar split those meets or refused 54 of the first 100
/// library designs.
///
/// Measured on the first 200 library designs (Shift to five materials, 889 rows):
/// 537 rows valid at `3e-4` against 477 at `5e-5`, the meet solver's incidence
/// scale, with 3 rows lost; `1e-3` gained 9 rows more and lost 20, because it fuses junctions
/// that a design keeps 300 to 1000 millionths apart.
///
/// A facet smaller than the radius has all its corners in one junction: it is no live facet
/// of the network, and its plane is held to that junction at the distance it has there.
pub const IDENTIFY_FRACTION: f64 = 3e-4;

thread_local! {
    /// Another identification radius for the captures of this thread, as a fraction of the
    /// stone, while the census runs an experiment
    /// ([`MeetPreservationBaseline::with_identify_radius`]). The product never sets it.
    static IDENTIFY_HERE: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(None) };
}

/// Immutable, operation-start geometry. Uses production f32-converted planes and mesh rings.
#[derive(Debug, Clone, PartialEq)]
pub struct MeetPreservationBaseline {
    original: Design,
    pub(crate) telemetry: std::sync::Arc<super::telemetry::Telemetry>,
    keys: Vec<provenance::SurfaceKey>,
    junctions: Vec<Junction>,
    edges: Vec<(usize, usize)>,
    live: Vec<usize>,
    scale: f64,
    tolerance: f64,
    /// The identification radius, [`IDENTIFY_FRACTION`] of the stone (model units).
    identify: f64,
    /// Per junction, the original residual rows of [`Self::residuals`]; a row above the
    /// tolerance is the design's own slack, which a repair aims at instead of zero.
    row_targets: Vec<Vec<f64>>,
    radial_extent: f64,
    gauge_junctions: Vec<usize>,
    girdle_height: f64,
    /// The largest miss the design itself has at a gauge junction (model units). The gauge is
    /// read off junction positions, and a position is only as exact as its meet, so the gate
    /// grants a miss above the tolerance on top of it ([`Self::check_girdle_gauge`]).
    gauge_slack: f64,
    /// The two gauge rows of [`Self::residuals`] for the original itself. The rows read every
    /// junction's basis point, the captured gauge its position; a row above the tolerance is
    /// that difference in a design that misses its own meets, which a repair aims at instead
    /// of zero.
    gauge_targets: [f64; 2],
    /// Every junction's basis point in the original (where its basis triple crosses), in
    /// junction order: the reading of the projection's rows, kept for the census.
    basis_points: Vec<DVec3>,
    cycles: Vec<(usize, Vec<usize>)>,
    shape: super::ShapeMeasures,
    width: f64,
    /// Each tier's inward reach from the girdle outline in the original solved geometry
    /// (model units), `None` when it cannot be read (`reach::tier_reaches`).
    tier_reach: Vec<Option<f64>>,
}

/// The undirected boundary edges of the face cycles, each once.
fn boundary_edges(cycles: &[(usize, Vec<usize>)]) -> Vec<(usize, usize)> {
    let mut edges = Vec::new();
    for (_, cycle) in cycles {
        for i in 0..cycle.len() {
            let (a, b) = (cycle[i], cycle[(i + 1) % cycle.len()]);
            let edge = (a.min(b), a.max(b));
            if !edges.contains(&edge) {
                edges.push(edge);
            }
        }
    }
    edges
}

/// The two gauge rows of the projection: how far the largest radius of `points` and the mean
/// height of the `gauge_junctions` among them are from the captured gauge, as fractions of
/// the stone. `points` are the junctions' basis points, in junction order.
fn gauge_rows(
    points: &[DVec3],
    gauge_junctions: &[usize],
    radial_extent: f64,
    girdle_height: f64,
    scale: f64,
) -> [f64; 2] {
    let radial = points.iter().map(|p| p.x.hypot(p.z)).fold(0.0, f64::max);
    let height = gauge_junctions.iter().map(|&i| points[i].y).sum::<f64>()
        / gauge_junctions.len().max(1) as f64;
    [
        (radial - radial_extent) / scale,
        (height - girdle_height) / scale,
    ]
}

/// The girdle gauge of a captured stone.
struct Gauge {
    /// The largest junction radius: the outline's reach.
    radial_extent: f64,
    /// The junctions on it (within the identification radius of that reach).
    junctions: Vec<usize>,
    /// Their mean height.
    height: f64,
    /// The largest miss the design has at one of them (model units).
    slack: f64,
    /// The gauge rows of the original itself ([`gauge_rows`]).
    targets: [f64; 2],
}

impl Gauge {
    /// The gauge of `junctions`, identified at `identify`. `basis_points` are the junctions'
    /// basis points, in junction order.
    fn measure(junctions: &[Junction], basis_points: &[DVec3], identify: f64, scale: f64) -> Self {
        let radial_extent = junctions
            .iter()
            .map(|j| j.point.x.hypot(j.point.z))
            .fold(0.0, f64::max);
        let on_it: Vec<_> = junctions
            .iter()
            .enumerate()
            .filter(|(_, j)| (j.point.x.hypot(j.point.z) - radial_extent).abs() <= identify)
            .map(|(i, _)| i)
            .collect();
        let height =
            on_it.iter().map(|&i| junctions[i].point.y).sum::<f64>() / on_it.len().max(1) as f64;
        let slack = on_it
            .iter()
            .map(|&i| junctions[i].slack)
            .fold(0.0, f64::max);
        let targets = gauge_rows(basis_points, &on_it, radial_extent, height, scale);
        Self {
            radial_extent,
            junctions: on_it,
            height,
            slack,
            targets,
        }
    }
}

/// A solve failure of a *candidate* is not a failure to establish the original meets.
fn blame_candidate(error: PreservationViolation) -> PreservationViolation {
    match error {
        PreservationViolation::BaselineSolve(error) => PreservationViolation::CandidateSolve(error),
        PreservationViolation::InvalidBaseline(reason) => {
            PreservationViolation::CandidateTopology(reason)
        }
        other => other,
    }
}

impl MeetPreservationBaseline {
    /// Solve and capture before any Shift/refit/seed. Incomplete and ambiguous inputs fail.
    ///
    /// # Errors
    /// Returns [`PreservationViolation::InvalidBaseline`] (or another violation) when the
    /// design cannot be solved, is not a closed stone, or has ambiguous meets.
    pub fn capture(design: &Design) -> Result<Self, PreservationViolation> {
        Self::capture_with(design, None)
    }

    /// Capture using the worker's cancellation flag.
    ///
    /// # Errors
    /// As [`Self::capture`], plus [`PreservationViolation::Cancelled`] when the flag is set.
    pub fn capture_with(
        design: &Design,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<Self, PreservationViolation> {
        Self::capture_controlled(
            design,
            &cancel.map_or_else(
                pleochroma::geometry::meet_solver::SolveControl::default,
                pleochroma::geometry::meet_solver::SolveControl::with_cancel,
            ),
        )
    }

    /// Capture with solver-level cancellation, including closure-based editor workers.
    ///
    /// # Errors
    /// As [`Self::capture`], plus [`PreservationViolation::Cancelled`] when the control
    /// reports cancellation.
    pub fn capture_controlled(
        design: &Design,
        control: &pleochroma::geometry::meet_solver::SolveControl<'_>,
    ) -> Result<Self, PreservationViolation> {
        let telemetry = std::sync::Arc::new(super::telemetry::Telemetry::default());
        let _capture = telemetry.phase_slot(PhaseSlot::Baseline);
        let solved = {
            let _solve = telemetry.phase_slot(PhaseSlot::Solve);
            super::solve_checked_controlled(design, control)?
        };
        let (planes, schedule) = design.planes_and_schedule_from_solved(&solved);
        let (status, metrics) = build_solid_mesh_and_measure(&planes);
        let mesh = match status {
            SolidStatus::Closed(mesh) => mesh,
            SolidStatus::Incomplete { reason } => {
                return Err(PreservationViolation::GeometryIncomplete(reason));
            }
            SolidStatus::Unbounded { .. } | SolidStatus::Degenerate { .. } => {
                return Err(PreservationViolation::InvalidBaseline(
                    "the stone is not closed".into(),
                ));
            }
        };
        let ring_points = || mesh.rings.iter().flat_map(|(_, ring)| ring.iter().copied());
        let low = ring_points().fold(DVec3::splat(f64::INFINITY), DVec3::min);
        let high = ring_points().fold(DVec3::splat(f64::NEG_INFINITY), DVec3::max);
        let scale = (high - low).max_element();
        if !scale.is_finite() || scale <= 0.0 {
            return Err(PreservationViolation::InvalidBaseline(
                "non-finite or empty geometry".into(),
            ));
        }
        // Separate incidence accuracy from edge/area floors. No visual weld tolerance.
        let tolerance = scale * 2e-6;
        let identify = scale * IDENTIFY_HERE.get().unwrap_or(IDENTIFY_FRACTION);
        let surfaces = provenance::surfaces_of_schedule(design, &schedule, &planes)?;
        let all: Vec<Plane> = surfaces.iter().map(|(_, p)| *p).collect();
        if all.iter().any(|(n, d)| !n.is_finite() || !d.is_finite()) {
            return Err(PreservationViolation::InvalidBaseline(
                "non-finite plane".into(),
            ));
        }
        // Junctions and faces come from the f64 arrangement at the identification
        // radius, not from the welded display mesh (see the topology module docs).
        let junctions =
            topology::arrangement_junctions(&all, scale, identify, Role::Baseline, control)?;
        let cycles = topology::face_cycles(&all, &junctions, scale, identify, Role::Baseline)?;
        let (basis_points, row_targets): (Vec<DVec3>, Vec<Vec<f64>>) = junctions
            .iter()
            .map(|j| topology::support_rows(&all, j, scale))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| {
                PreservationViolation::InvalidBaseline("rank-deficient junction".into())
            })?
            .into_iter()
            .unzip();
        let edges = boundary_edges(&cycles);
        let points: Vec<_> = junctions.iter().map(|j| j.point).collect();
        let tier_reach = super::reach::tier_reaches(design, &surfaces, &points, &cycles);
        let live = (0..all.len())
            .filter(|&surface| {
                cycles
                    .iter()
                    .any(|(_, cycle)| topology::supports_face(&junctions, cycle, surface))
            })
            .collect();
        let gauge = Gauge::measure(&junctions, &basis_points, identify, scale);
        let metrics = metrics.ok_or(PreservationViolation::Unrepresentable)?;
        let shape = super::ShapeMeasures::measure_with_metrics(&planes, &mesh, &metrics)?;
        let width = (high.x - low.x).min(high.z - low.z);
        Ok(Self {
            original: design.clone(),
            telemetry: telemetry.clone(),
            keys: surfaces.into_iter().map(|(k, _)| k).collect(),
            junctions,
            edges,
            live,
            scale,
            tolerance,
            identify,
            row_targets,
            radial_extent: gauge.radial_extent,
            gauge_junctions: gauge.junctions,
            girdle_height: gauge.height,
            gauge_slack: gauge.slack,
            gauge_targets: gauge.targets,
            basis_points,
            cycles,
            shape,
            width,
            tier_reach,
        })
    }

    /// The operation's original authored state, useful for freshness checks.
    #[must_use]
    pub const fn original(&self) -> &Design {
        &self.original
    }

    /// Cumulative phase measurements, including rejected projection work.
    #[must_use]
    pub fn diagnostics(&self) -> super::SearchDiagnostics {
        self.telemetry.snapshot()
    }

    pub(crate) const fn scale(&self) -> f64 {
        self.scale
    }

    /// Whether only the editable angle/pinned-depth parameters differ from the source.
    pub(crate) fn same_authoring(&self, candidate: &Design) -> bool {
        #[cfg(test)]
        self.telemetry.authoring_check();
        provenance::same_authoring(&self.original, candidate)
    }

    /// Exact geometry gate. Added contacts are allowed; original correspondence is injective.
    ///
    /// # Errors
    /// Returns the [`PreservationViolation`] that refuses the candidate (stale, detached
    /// junction, lost facet, collapsed edge, shape limit, girdle gauge, ...).
    pub fn validate(
        &self,
        candidate: &Design,
        policy: PreservationPolicy,
    ) -> Result<PreservationFacts, PreservationViolation> {
        self.validate_with(candidate, policy, None)
    }

    /// Cancellable counterpart used by worker searches.
    ///
    /// # Errors
    /// As [`Self::validate`], plus [`PreservationViolation::Cancelled`] when the flag is set.
    pub fn validate_with(
        &self,
        candidate: &Design,
        policy: PreservationPolicy,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<PreservationFacts, PreservationViolation> {
        self.validate_controlled(
            candidate,
            policy,
            &cancel.map_or_else(
                pleochroma::geometry::meet_solver::SolveControl::default,
                pleochroma::geometry::meet_solver::SolveControl::with_cancel,
            ),
        )
    }

    /// Validate with the same cancellation control used by the authoring solve.
    ///
    /// # Errors
    /// As [`Self::validate`], plus [`PreservationViolation::Cancelled`] when the control
    /// reports cancellation.
    pub fn validate_controlled(
        &self,
        candidate: &Design,
        policy: PreservationPolicy,
        control: &pleochroma::geometry::meet_solver::SolveControl<'_>,
    ) -> Result<PreservationFacts, PreservationViolation> {
        self.validate_geometry(candidate, policy, control, true)
            .map_err(|error| self.annotate(error))
    }

    /// Solve once and judge the result and, when it is refused, also form its residuals,
    /// so a projection step does not pay a second solve of the same design.
    ///
    /// `requested_turn` is the per-tier tangent change of the REQUEST
    /// ([`super::tangent_changes`] of the projection's seed, or of the caller's own request),
    /// which a policy that follows the turn is widened by: the grant is the smaller of the
    /// request's travel and the candidate's own, so a repair can neither enlarge the
    /// allowance beyond the request nor keep one for a turn it undid. `None` reads the turn
    /// from `candidate` itself.
    /// Tests only: production judges its proposal once and every later candidate through [`Self::assess_authored`].
    #[cfg(test)]
    pub(crate) fn assess(
        &self,
        candidate: &Design,
        policy: PreservationPolicy,
        control: &pleochroma::geometry::meet_solver::SolveControl<'_>,
        requested_turn: Option<&[f64]>,
    ) -> Assessment {
        if control.is_cancelled() {
            return self.refusal(PreservationViolation::Cancelled);
        }
        if !self.same_authoring(candidate) {
            return self.refusal(PreservationViolation::StaleCandidate);
        }
        self.assess_authored(candidate, policy, control, requested_turn)
    }

    /// An [`Assessment`] that refuses with `error` and carries no solve.
    fn refusal(&self, error: PreservationViolation) -> Assessment {
        Assessment {
            verdict: Err(self.annotate(error)),
            residuals: None,
            solved: None,
            geometry: None,
        }
    }

    /// Like `assess` for a candidate the caller has already shown to be authored as the
    /// source (`same_authoring`): a projection checks its proposal once and does not pay the
    /// check again for the seed it derives from it, which only resets or moves the editable
    /// angles and pinned depths.
    pub(crate) fn assess_authored(
        &self,
        candidate: &Design,
        policy: PreservationPolicy,
        control: &pleochroma::geometry::meet_solver::SolveControl<'_>,
        requested_turn: Option<&[f64]>,
    ) -> Assessment {
        let refused = |error: PreservationViolation| self.refusal(error);
        if control.is_cancelled() {
            return refused(PreservationViolation::Cancelled);
        }
        let _validation = self.telemetry.phase_slot(PhaseSlot::Validation);
        let solved = {
            let _solve = self.telemetry.phase_slot(PhaseSlot::Solve);
            match super::solve_checked_controlled(candidate, control) {
                Ok(solved) => solved,
                Err(error) => return refused(blame_candidate(error)),
            }
        };
        // One schedule gives the planes of this solve, the surfaces the gate reads and, on a
        // refusal, the residual rows: neither is built a second time.
        let (planes, schedule) = candidate.planes_and_schedule_from_solved(&solved);
        let verdict = self
            .validate_solved(
                candidate,
                &planes,
                &schedule,
                policy,
                control,
                requested_turn,
            )
            .map_err(|error| self.annotate(error));
        match verdict {
            Ok((facts, mesh, metrics)) => Assessment {
                verdict: Ok(facts),
                residuals: None,
                solved: Some(solved),
                geometry: Some(CertifiedGeometry {
                    planes,
                    mesh,
                    metrics,
                    schedule,
                }),
            },
            Err(error) => Assessment {
                verdict: Err(error),
                residuals: self.residuals_solved(candidate, &planes, &schedule, control),
                solved: None,
                geometry: None,
            },
        }
    }

    /// The travel a turn implies, in model units: the largest product of a turned tier's
    /// inward reach from the outline and its tangent change.
    ///
    /// `turn` has one tangent change per tier ([`super::tangent_changes`]); the reaches were
    /// read by [`Self::capture`] in the original solved geometry. A tier whose reach could not
    /// be read is granted a fallback of half the stone's length. Pure arithmetic: the
    /// fallback grants are counted by [`Self::turn_allowance`].
    pub(crate) fn turn_travel(&self, turn: &[f64]) -> f64 {
        let half_length = 0.5 * self.shape.aspect * self.width;
        super::reach::turn_travel(&self.tier_reach, half_length, turn)
    }

    /// The travel the gate grants `candidate` under a policy that follows the turn, in model
    /// units: the travel of the candidate's own turn or, with a `requested_turn`, the smaller
    /// of the request's travel and its own.
    ///
    /// Every turned tier of the turn that was granted whose reach could not be read is
    /// counted in [`super::SearchDiagnostics::turn_reach_fallbacks`], so a run that was
    /// granted the half-length fallback says so.
    fn turn_allowance(&self, candidate: &Design, requested_turn: Option<&[f64]>) -> f64 {
        let own_turn = super::tangent_changes(&self.original, candidate);
        let own = self.turn_travel(&own_turn);
        let requested = requested_turn.map(|turn| (self.turn_travel(turn), turn));
        let (travel, granted) = match requested {
            Some((travel, turn)) if travel <= own => (travel, turn),
            _ => (own, own_turn.as_slice()),
        };
        let fallbacks = self
            .tier_reach
            .iter()
            .zip(granted)
            .filter(|(reach, change)| reach.is_none() && **change > 0.0)
            .count();
        self.telemetry.turn_reach_fallbacks(fallbacks);
        travel
    }

    /// The geometry gate proper, on an already solved candidate with its planes and the
    /// geometry schedule they were built from. `requested_turn` as in [`Self::assess_authored`]. The
    /// closed mesh and metrics of that arrangement walk are returned for the caller's
    /// [`CertifiedGeometry`].
    fn validate_solved(
        &self,
        candidate: &Design,
        planes: &[Plane],
        schedule: &AscSchedule,
        policy: PreservationPolicy,
        control: &pleochroma::geometry::meet_solver::SolveControl<'_>,
        requested_turn: Option<&[f64]>,
    ) -> Result<(PreservationFacts, SolidMesh, SolidMetrics), PreservationViolation> {
        // A facet turned about the girdle outline carries the points it reaches with it; a
        // policy that follows the turn grants that travel on top of its constants
        // (`PreservationPolicy::for_turn`). The turn is the REQUEST's where the projection
        // hands one over, and never more than the candidate's own: a repair can neither
        // enlarge the allowance nor keep one for a turn it undid, and a state the projection
        // accepts also passes the finished-state gates (`validate`), which read the turn from
        // the candidate's own angles. A policy that does not follow the turn is granted
        // nothing, so it neither measures the turn nor counts a fallback it never used.
        let travel = if policy.bounds_follow_turn {
            self.turn_allowance(candidate, requested_turn)
        } else {
            0.0
        };
        let policy = policy.for_turn(travel / self.width, travel / self.scale);
        let (status, metrics) = build_solid_mesh_and_measure(planes);
        let mesh = match status {
            SolidStatus::Closed(mesh) => mesh,
            SolidStatus::Incomplete { reason } => {
                return Err(PreservationViolation::GeometryIncomplete(reason));
            }
            SolidStatus::Unbounded { .. } | SolidStatus::Degenerate { .. } => {
                return Err(PreservationViolation::Unrepresentable);
            }
        };
        let surfaces = provenance::surfaces_of_schedule(candidate, schedule, planes)?;
        if surfaces.iter().map(|(k, _)| k).ne(self.keys.iter()) {
            return Err(PreservationViolation::StaleCandidate);
        }
        let all: Vec<_> = surfaces.iter().map(|(_, p)| *p).collect();
        let checks::Correspondence {
            points,
            mapped,
            max_residual,
            distance,
        } = self.correspond(&all, planes, control)?;
        let metrics = metrics.ok_or(PreservationViolation::Unrepresentable)?;
        let shape = super::ShapeMeasures::measure_with_metrics(planes, &mesh, &metrics)?;
        self.shape.validate(shape, policy)?;
        if policy.fixed_outline
            && self.junctions.iter().enumerate().any(|(j, original)| {
                let now = points[mapped[j]];
                (now.x - original.point.x).hypot(now.z - original.point.z) > self.tolerance
            })
        {
            return Err(PreservationViolation::ShapeLimit);
        }
        if policy.lock_girdle_gauge {
            self.check_girdle_gauge(&points, &mapped)?;
        }
        if !policy.max_junction_displacement.is_finite()
            || distance > policy.max_junction_displacement
        {
            return Err(PreservationViolation::ShapeLimit);
        }
        let facts = PreservationFacts {
            original_meets: self.junctions.len(),
            max_normalized_residual: max_residual,
            shape_distance: distance,
            added_meets: points.len().saturating_sub(self.junctions.len()),
            max_residual_units: max_residual * self.scale,
            max_residual_mm: self
                .original
                .girdle_diameter_mm
                .filter(|d| d.is_finite() && *d > 0.0)
                .map(|mm| max_residual * self.scale * mm / self.width),
            shape,
        };
        Ok((facts, mesh, metrics))
    }

    /// `error` with the original surfaces it concerns, when it concerns any.
    pub(super) fn annotate(&self, error: PreservationViolation) -> PreservationViolation {
        let indices = match &error {
            PreservationViolation::DetachedJunction(j) => {
                self.junctions.get(*j).map(|j| j.support.clone())
            }
            PreservationViolation::LostFacet(f) => Some(vec![*f]),
            PreservationViolation::CollapsedEdge(e) => self.edges.get(*e).map(|(a, b)| {
                let mut names = self.junctions[*a].support.clone();
                names.extend(&self.junctions[*b].support);
                names.sort_unstable();
                names.dedup();
                names
            }),
            _ => None,
        };
        let Some(indices) = indices else {
            return error;
        };
        let surfaces = indices
            .iter()
            .filter_map(|&i| self.keys.get(i))
            .map(|key| match key {
                provenance::SurfaceKey::Preform(i) => AffectedSurface::Preform(*i),
                provenance::SurfaceKey::Facet(id, instance) => {
                    let name = self
                        .original
                        .tiers
                        .iter()
                        .enumerate()
                        .find(|(i, _)| self.original.tier_id_at_or_synthetic(*i) == *id)
                        .map_or("unknown tier", |(_, t)| t.name.as_str());
                    AffectedSurface::Facet {
                        tier: *id,
                        instance: *instance,
                        name: name.to_owned(),
                    }
                }
            })
            .collect();
        PreservationViolation::AtSurfaces {
            inner: Box::new(error),
            surfaces,
        }
    }

    pub(super) fn has_live_preform(&self) -> bool {
        self.live
            .iter()
            .any(|&i| matches!(self.keys[i], provenance::SurfaceKey::Preform(_)))
    }

    /// Residuals at moving junctions, using the actual authored-state solve.
    /// Additional supports must agree and no other plane may cut the junction away.
    pub(crate) fn residuals(
        &self,
        candidate: &Design,
        control: &pleochroma::geometry::meet_solver::SolveControl<'_>,
    ) -> Option<Vec<f64>> {
        let solved = {
            let _solve = self.telemetry.phase_slot(PhaseSlot::Solve);
            super::solve_checked_controlled(candidate, control).ok()?
        };
        let (planes, schedule) = candidate.planes_and_schedule_from_solved(&solved);
        self.residuals_solved(candidate, &planes, &schedule, control)
    }

    /// [`Self::residuals`] for an already solved candidate, with its planes and the geometry
    /// schedule they were built from.
    fn residuals_solved(
        &self,
        candidate: &Design,
        planes: &[Plane],
        schedule: &AscSchedule,
        control: &pleochroma::geometry::meet_solver::SolveControl<'_>,
    ) -> Option<Vec<f64>> {
        let surfaces = provenance::surfaces_of_schedule(candidate, schedule, planes).ok()?;
        if surfaces.iter().map(|(key, _)| key).ne(self.keys.iter()) {
            return None;
        }
        let all: Vec<_> = surfaces.iter().map(|(_, p)| *p).collect();
        if all.iter().any(|(n, d)| !n.is_finite() || !d.is_finite()) {
            return None;
        }
        let mut residuals = Vec::new();
        let mut points = Vec::new();
        for (junction, targets) in self.junctions.iter().zip(&self.row_targets) {
            if control.is_cancelled() {
                return None;
            }
            let (p, rows) = topology::support_rows(&all, junction, self.scale)?;
            points.push(p);
            // A row the original already missed by more than the tolerance aims at that
            // miss (an imported mast's quantisation), not at a closure the design never
            // had; every other row aims at zero, bit for bit as before.
            residuals.extend(rows.iter().zip(targets).map(|(&row, &target)| {
                if target.abs() * self.scale > self.tolerance {
                    row - target
                } else {
                    row
                }
            }));
            // Incidence alone can describe an intersection outside the stone. A single
            // maximum violation is zero exactly when every non-support half-space holds;
            // it avoids a large Jacobian full of inactive zero rows. New contacts are allowed.
            let outside = all
                .iter()
                .enumerate()
                .filter(|(s, _)| !junction.support.contains(s))
                .map(|(_, (n, d))| (n.dot(p) - d) / self.scale)
                .fold(0.0, f64::max);
            residuals.push(outside);
        }
        // The gauge rows read these basis points, the captured gauge the junctions' positions.
        // In a design that misses its own meets the two differ by up to that miss, for the
        // unchanged stone too: such a row aims at the original's own value, as the junction
        // rows above do. Every other row aims at zero, bit for bit as before.
        let rows = gauge_rows(
            &points,
            &self.gauge_junctions,
            self.radial_extent,
            self.girdle_height,
            self.scale,
        );
        residuals.extend(rows.iter().zip(&self.gauge_targets).map(|(&row, &target)| {
            if target.abs() * self.scale > self.tolerance {
                row - target
            } else {
                row
            }
        }));
        Some(residuals)
    }
}

#[cfg(test)]
mod tests;
