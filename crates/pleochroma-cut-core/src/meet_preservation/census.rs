//! Read-only measurement for the census.
//!
//! Nothing here judges a candidate or changes a verdict: the product never calls it. The
//! module is a child of `network` (declared there with `#[path]`) so it can read the
//! baseline's private fields without widening any of them.
use super::{Junction, checks::ByRows, provenance, topology};
use crate::{
    design::Design,
    meet_preservation::{
        MeetPreservationBaseline, Plane, PreservationPolicy, PreservationViolation, ShapeMeasures,
        solve_checked_controlled, tangent_changes,
    },
};
use glam::DVec3;
use pleochroma::geometry::meet_solver::SolveControl;

/// How far a candidate is from keeping the original's meets, read at the original's own
/// junctions. The distances are fractions of the stone's extent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeetMisses {
    /// The largest distance of a plane of an original meet from that meet in the candidate:
    /// how far the worst meet is open. The meet's point is where three of its planes still
    /// cross (the junction's basis triple).
    pub open: f64,
    /// The deepest any other surface cuts such a point away; zero when none does.
    pub cut_away: f64,
    /// How many original meets are open by more than the same meet is in the original itself
    /// plus the tolerance, or cut away by more than the tolerance.
    pub meets_missed: usize,
    /// The original's meets.
    pub meets: usize,
}

/// The first of the gate's topology checks a candidate fails, in the gate's own order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateCheck {
    /// The candidate's own arrangement cannot be read: no finite stone, an unresolved junction
    /// or a degenerate facet.
    Arrangement,
    /// A facet that was live has no boundary: fewer than three of the candidate's junctions lie
    /// on it, or they are in line.
    FacetGone,
    /// None of the candidate's junctions carries every plane of an original junction within
    /// that junction's bound.
    JunctionUnmatched,
    /// Several of them do.
    JunctionSeveral,
    /// One does, and an earlier original junction has taken it: two junctions became one.
    JunctionTaken,
    /// An original edge collapsed or lost its two common planes.
    Edge,
    /// The corners of a facet no longer come in their original order.
    FacetOrder,
    /// Every topology check passes: what refuses the candidate is a bound (shape, girdle
    /// gauge, junction movement) or a rule outside the gate.
    Passes,
}

impl GateCheck {
    /// The word the census prints.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Arrangement => "arrangement",
            Self::FacetGone => "facet_gone",
            Self::JunctionUnmatched => "junction_unmatched",
            Self::JunctionSeveral => "junction_several",
            Self::JunctionTaken => "junction_taken",
            Self::Edge => "edge",
            Self::FacetOrder => "facet_order",
            Self::Passes => "passes",
        }
    }
}

/// What the gate's topology checks object to in a candidate, in the detail the census prints.
/// The distances are fractions of the stone's extent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateObjection {
    /// The first check that fails.
    pub check: GateCheck,
    /// For a junction check: how far the candidate junction nearest to all the planes of the
    /// original junction is past that junction's bound (its own miss plus the tolerance).
    /// Negative when one is inside the bound and the junction fails for another reason.
    pub junction_excess: Option<f64>,
    /// For a junction check: how far that nearest candidate junction lies outside another
    /// plane of the stone, past the same bound. Positive when it is cut away.
    pub junction_cut: Option<f64>,
    /// For a junction check: the original junction's own miss.
    pub junction_slack: Option<f64>,
    /// For a junction check: how many planes the original junction has. One of three has no
    /// row of its own, so only its position can show it.
    pub junction_planes: Option<usize>,
    /// For a junction check: how many planes that nearest candidate junction carries that the
    /// original junction does not. More than none means another facet came within the
    /// identification radius of the junction.
    pub junction_extra_planes: Option<usize>,
    /// For a junction check: how far that nearest candidate junction lies from the point where
    /// the original junction's basis triple crosses in the candidate.
    pub junction_basis_gap: Option<f64>,
    /// For a junction check: the largest row of the original junction at that point, zero for
    /// a junction of three planes.
    pub junction_row: Option<f64>,
    /// For a facet without a boundary: how many of the candidate's junctions lie on it.
    pub facet_corners: Option<usize>,
    /// The shortest edge of the original network in the candidate, read between the basis
    /// points of its two junctions ([`MeetPreservationBaseline::shortest_edge`] is the same
    /// reading of the original).
    pub shortest_edge: f64,
}

impl GateObjection {
    /// The objection that names `check` and nothing else.
    #[must_use]
    pub const fn of(check: GateCheck, shortest_edge: f64) -> Self {
        Self {
            check,
            junction_excess: None,
            junction_cut: None,
            junction_slack: None,
            junction_planes: None,
            junction_extra_planes: None,
            junction_basis_gap: None,
            junction_row: None,
            facet_corners: None,
            shortest_edge,
        }
    }
}

/// Why the gate cannot map one original junction: what [`GateObjection`] reports. `excess`,
/// `cut`, `slack` and `basis_gap` are in model units, `row` is a fraction of the stone.
struct Unmapped {
    check: GateCheck,
    excess: f64,
    cut: f64,
    slack: f64,
    planes: usize,
    extra_planes: usize,
    basis_gap: Option<f64>,
    row: Option<f64>,
}

/// Puts the thread's identification radius back when an experiment of the census ends, also
/// when it ends by a panic.
struct RadiusScope(Option<f64>);

impl Drop for RadiusScope {
    fn drop(&mut self) {
        super::IDENTIFY_HERE.set(self.0);
    }
}

/// What the baseline captured, as plain counts for one census row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BaselineStructure {
    /// Protected junctions of the original network.
    pub junctions: usize,
    /// Boundary edges of the original face cycles.
    pub edges: usize,
    /// Face cycles of the original (one per live face).
    pub faces: usize,
    /// Authored surfaces that were live (a face of the stone) at capture.
    pub live_facets: usize,
    /// Tiers whose inward reach could not be read at capture; a turned one of them is
    /// granted the half-length fallback.
    pub reach_fallbacks_possible: usize,
}

/// Shape deltas of a candidate against the baseline's original, and the travel the gate
/// would grant the candidate's own turn. Every delta is `candidate - original`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeDeltas {
    /// Change of length/width.
    pub d_aspect: f64,
    /// Change of the table size in percentage points; `None` when either stone has no table.
    pub d_table_pts: Option<f64>,
    /// Change of the crown height in width units; `None` when either stone has no crown.
    pub d_crown: Option<f64>,
    /// Change of the pavilion depth in width units; `None` when either has no pavilion.
    pub d_pavilion: Option<f64>,
    /// Change of the girdle height in width units; `None` when either has no girdle.
    pub d_girdle: Option<f64>,
    /// Largest original-junction displacement, in units of the stone's extent (the gate's own
    /// `PreservationFacts::shape_distance`).
    pub junction_disp: f64,
    /// The turn's travel in width units (what the depth and girdle bounds are measured in).
    pub travel_width: f64,
    /// The same travel in units of the stone's extent (what the junction bound is measured in).
    pub travel_scale: f64,
}

impl ShapeDeltas {
    /// Depth change left after the turn's travel: `max(|d_crown|, |d_pavilion|) -
    /// travel_width`; `None` when the stone has neither measure.
    #[must_use]
    pub fn excess_depth(&self) -> Option<f64> {
        [self.d_crown, self.d_pavilion]
            .into_iter()
            .flatten()
            .map(f64::abs)
            .reduce(f64::max)
            .map(|delta| delta - self.travel_width)
    }

    /// Girdle height change left after the travel: `|d_girdle| - travel_width`.
    #[must_use]
    pub fn excess_girdle(&self) -> Option<f64> {
        self.d_girdle.map(|delta| delta.abs() - self.travel_width)
    }

    /// Junction displacement left after the travel: `junction_disp - travel_scale`.
    #[must_use]
    pub const fn excess_junction(&self) -> f64 {
        self.junction_disp - self.travel_scale
    }
}

const fn delta(before: Option<f64>, after: Option<f64>) -> Option<f64> {
    match (before, after) {
        (Some(a), Some(b)) => Some(b - a),
        _ => None,
    }
}

impl MeetPreservationBaseline {
    /// The original stone's shape measures (width units, table in percentage points).
    #[must_use]
    pub const fn shape(&self) -> ShapeMeasures {
        self.shape
    }

    /// The original stone's width in model units.
    #[must_use]
    pub const fn width(&self) -> f64 {
        self.width
    }

    /// Counts of what the capture found.
    #[must_use]
    pub fn structure(&self) -> BaselineStructure {
        BaselineStructure {
            junctions: self.junctions.len(),
            edges: self.edges.len(),
            faces: self.cycles.len(),
            live_facets: self.live.len(),
            reach_fallbacks_possible: self.tier_reach.iter().filter(|r| r.is_none()).count(),
        }
    }

    /// The largest junction slack in units of the stone's extent.
    ///
    /// It is how far the original design itself misses its own meets: zero up to rounding for an
    /// exact design, the masts' quantisation for an imported one, at most the identification
    /// radius.
    #[must_use]
    pub fn max_slack(&self) -> f64 {
        self.junctions.iter().map(|j| j.slack).fold(0.0, f64::max) / self.scale
    }

    /// The identification radius in units of the stone's extent.
    #[must_use]
    pub fn identify_radius(&self) -> f64 {
        self.identify / self.scale
    }

    /// Runs `measure` with every capture of this thread identifying meets at `fraction` of the
    /// stone instead of the product's own radius.
    ///
    /// For the census's experiments only (how the verdicts move when an edge shorter than
    /// `fraction` counts as a meet); the product never calls it. Captures on other threads
    /// keep the product's radius.
    #[must_use]
    pub fn with_identify_radius<T>(fraction: f64, measure: impl FnOnce() -> T) -> T {
        let _scope = RadiusScope(super::IDENTIFY_HERE.replace(Some(fraction)));
        measure()
    }

    /// How far `candidate` is from keeping the original's meets ([`MeetMisses`]).
    ///
    /// Every original junction is rebuilt in the candidate from its own basis triple, the way
    /// the projection's rows read it, so the figures do not depend on the candidate's own
    /// topology and are defined for a stone the gate refuses. The original itself reads zero
    /// missed meets. `None` when the candidate does not solve, has other surfaces than the
    /// original, or a basis triple no longer crosses in one point.
    #[must_use]
    pub fn meet_misses(&self, candidate: &Design) -> Option<MeetMisses> {
        let solved = solve_checked_controlled(candidate, &SolveControl::default()).ok()?;
        let (planes, schedule) = candidate.planes_and_schedule_from_solved(&solved);
        let surfaces = provenance::surfaces_of_schedule(candidate, &schedule, &planes).ok()?;
        if surfaces.iter().map(|(key, _)| key).ne(self.keys.iter()) {
            return None;
        }
        let all: Vec<_> = surfaces.iter().map(|(_, plane)| *plane).collect();
        let bar = self.tolerance / self.scale;
        let mut misses = MeetMisses {
            open: 0.0,
            cut_away: 0.0,
            meets_missed: 0,
            meets: self.junctions.len(),
        };
        for (junction, targets) in self.junctions.iter().zip(&self.row_targets) {
            let (point, rows) = topology::support_rows(&all, junction, self.scale)?;
            let open = rows.iter().map(|row| row.abs()).fold(0.0, f64::max);
            let cut_away = all
                .iter()
                .enumerate()
                .filter(|(surface, _)| !junction.support.contains(surface))
                .map(|(_, (normal, offset))| (normal.dot(point) - offset) / self.scale)
                .fold(0.0, f64::max);
            let wider = rows
                .iter()
                .zip(targets)
                .any(|(&row, &target)| self.row_wider(row, target));
            misses.open = misses.open.max(open);
            misses.cut_away = misses.cut_away.max(cut_away);
            misses.meets_missed += usize::from(wider || cut_away > bar);
        }
        Some(misses)
    }

    /// The shortest of `points`' edges of the original network, as a fraction of the stone;
    /// `points` are junction points in junction order. Infinite for a network without edges.
    fn shortest_edge_between(&self, points: &[DVec3]) -> f64 {
        self.edges
            .iter()
            .map(|&(a, b)| points[a].distance(points[b]))
            .fold(f64::INFINITY, f64::min)
            / self.scale
    }

    /// The shortest edge of the original network, as a fraction of the stone, read between
    /// the basis points of its two junctions. A very short one is a meet the design nearly
    /// has: two junctions the capture tells apart.
    #[must_use]
    pub fn shortest_edge(&self) -> f64 {
        self.shortest_edge_between(&self.basis_points)
    }

    /// What the gate's topology checks object to in `candidate` ([`GateObjection`]).
    ///
    /// The checks are the gate's own, in its order (the live facets, the junction mapping,
    /// the edges, the facet cycles), stopping at the first that fails; the bounds of a policy
    /// are not judged. Like the gate, a design that misses meets of its own is read a second
    /// time when a facet or a junction is not found, and a third time with the corners the
    /// stone's arrangement dropped given back; the objection is then the last reading's.
    /// `None` when the candidate does not solve, has other surfaces than the original, or a
    /// basis triple no longer crosses in one point.
    #[must_use]
    pub fn gate_objection(&self, candidate: &Design) -> Option<GateObjection> {
        let control = SolveControl::default();
        let solved = solve_checked_controlled(candidate, &control).ok()?;
        let (planes, schedule) = candidate.planes_and_schedule_from_solved(&solved);
        let surfaces = provenance::surfaces_of_schedule(candidate, &schedule, &planes).ok()?;
        if surfaces.iter().map(|(key, _)| key).ne(self.keys.iter()) {
            return None;
        }
        let all: Vec<_> = surfaces.iter().map(|(_, plane)| *plane).collect();
        let basis_points = self
            .junctions
            .iter()
            .map(|junction| topology::support_rows(&all, junction, self.scale).map(|(p, _)| p))
            .collect::<Option<Vec<_>>>()?;
        let shortest_edge = self.shortest_edge_between(&basis_points);
        let role = topology::Role::Candidate;
        let Ok(mut junctions) =
            topology::arrangement_junctions(&all, self.scale, self.identify, role, &control)
        else {
            return Some(GateObjection::of(GateCheck::Arrangement, shortest_edge));
        };
        // The gate's readings (`correspond_with`): the junctions at their positions; when a
        // facet or a junction is not found and the design misses meets of its own, once more
        // with those meets read where the capture's rows read them; and when that still finds
        // something missing, once more with the corners the arrangement dropped given back.
        let first = self.objection_at(&all, &planes, &junctions, &[], shortest_edge);
        let not_found = matches!(
            first.check,
            GateCheck::FacetGone
                | GateCheck::JunctionUnmatched
                | GateCheck::JunctionSeveral
                | GateCheck::JunctionTaken
                | GateCheck::FacetOrder
        );
        if !not_found {
            return Some(first);
        }
        let mut last = first;
        let mut by_rows = Vec::new();
        if self.has_own_miss() {
            by_rows = self.junctions_by_rows(&all, &mut junctions);
            if by_rows.iter().any(Option::is_some) {
                let second = self.objection_at(&all, &planes, &junctions, &by_rows, shortest_edge);
                // Completed supports that give no readable arrangement leave the first reading.
                if second.check != GateCheck::Arrangement {
                    last = second;
                }
            }
        }
        if last.check != GateCheck::Passes
            && self.restore_covered(&all, &planes, &mut junctions, &mut by_rows) > 0
        {
            let third = self.objection_at(&all, &planes, &junctions, &by_rows, shortest_edge);
            // The same for a completed list: it leaves the reading before it.
            if third.check != GateCheck::Arrangement {
                last = third;
            }
        }
        Some(last)
    }

    /// One reading of the gate's topology checks on the stone's `junctions` (`read_topology`),
    /// with the detail of the first that fails.
    fn objection_at(
        &self,
        all: &[Plane],
        planes: &[Plane],
        junctions: &[Junction],
        by_rows: &[Option<ByRows>],
        shortest_edge: f64,
    ) -> GateObjection {
        let mut objection = GateObjection::of(GateCheck::Passes, shortest_edge);
        let role = topology::Role::Candidate;
        let Ok(cycles) = topology::face_cycles(all, junctions, self.scale, self.identify, role)
        else {
            objection.check = GateCheck::Arrangement;
            return objection;
        };
        let gone = self.live.iter().find(|&&facet| {
            !cycles
                .iter()
                .any(|(_, cycle)| topology::supports_face(junctions, cycle, facet))
        });
        if let Some(&facet) = gone {
            objection.check = GateCheck::FacetGone;
            objection.facet_corners = Some(
                junctions
                    .iter()
                    .filter(|junction| junction.support.contains(&facet))
                    .count(),
            );
            return objection;
        }
        let points: Vec<DVec3> = junctions.iter().map(|junction| junction.point).collect();
        match self.mapping(all, planes, junctions, &points, by_rows) {
            Err(unmapped) => {
                objection.check = unmapped.check;
                objection.junction_excess = Some(unmapped.excess / self.scale);
                objection.junction_cut = Some(unmapped.cut / self.scale);
                objection.junction_slack = Some(unmapped.slack / self.scale);
                objection.junction_planes = Some(unmapped.planes);
                objection.junction_extra_planes = Some(unmapped.extra_planes);
                objection.junction_basis_gap = unmapped.basis_gap.map(|gap| gap / self.scale);
                objection.junction_row = unmapped.row;
            }
            Ok(mapped) => {
                if self.check_edges(all, &points, &mapped).is_err() {
                    objection.check = GateCheck::Edge;
                } else if self.check_cycles(&cycles, junctions, &mapped).is_err() {
                    objection.check = GateCheck::FacetOrder;
                }
            }
        }
        objection
    }

    /// The gate's junction mapping (`map_junctions`) with the reason of its first failure:
    /// the candidate junction of every original one, in junction order.
    ///
    /// The rule is the gate's: exactly one of the candidate's junction `points` lies within
    /// the bound of every plane of the original junction and not outside any plane of the
    /// stone, and no earlier junction has taken it; failing that, the junction `by_rows`
    /// establishes, when that one is still free. `points` are the positions of `junctions`.
    fn mapping(
        &self,
        all: &[Plane],
        planes: &[Plane],
        junctions: &[Junction],
        points: &[DVec3],
        by_rows: &[Option<ByRows>],
    ) -> Result<Vec<usize>, Unmapped> {
        let mut mapped: Vec<usize> = Vec::new();
        for (j, junction) in self.junctions.iter().enumerate() {
            let bound = junction.slack + self.tolerance;
            let offs: Vec<f64> = points
                .iter()
                .map(|point| {
                    junction
                        .support
                        .iter()
                        .map(|&surface| (all[surface].0.dot(*point) - all[surface].1).abs())
                        .fold(0.0, f64::max)
                })
                .collect();
            let outside = |index: usize| {
                planes
                    .iter()
                    .map(|(normal, offset)| normal.dot(points[index]) - offset)
                    .fold(f64::NEG_INFINITY, f64::max)
            };
            let matches: Vec<usize> = (0..points.len())
                .filter(|&index| offs[index] <= bound && outside(index) <= bound)
                .collect();
            if let [only] = matches[..]
                && !mapped.contains(&only)
            {
                mapped.push(only);
                continue;
            }
            if let Some(established) = by_rows.get(j).copied().flatten()
                && !mapped.contains(&established.at)
            {
                mapped.push(established.at);
                continue;
            }
            let nearest =
                (0..points.len()).min_by(|&one, &other| offs[one].total_cmp(&offs[other]));
            // Where the junction's own basis triple crosses in the stone, and its rows there.
            let crossing = topology::support_rows(all, junction, self.scale);
            return Err(Unmapped {
                check: match matches.len() {
                    0 => GateCheck::JunctionUnmatched,
                    1 => GateCheck::JunctionTaken,
                    _ => GateCheck::JunctionSeveral,
                },
                excess: nearest.map_or(f64::INFINITY, |index| offs[index] - bound),
                cut: nearest.map_or(f64::INFINITY, |index| outside(index) - bound),
                slack: junction.slack,
                planes: junction.support.len(),
                extra_planes: nearest.map_or(0, |index| {
                    junctions[index]
                        .support
                        .iter()
                        .filter(|surface| !junction.support.contains(surface))
                        .count()
                }),
                basis_gap: nearest
                    .zip(crossing.as_ref())
                    .map(|(index, (point, _))| points[index].distance(*point)),
                row: crossing
                    .as_ref()
                    .map(|(_, rows)| rows.iter().map(|row| row.abs()).fold(0.0, f64::max)),
            });
        }
        Ok(mapped)
    }

    /// The raw shape deltas of `candidate`, measured under [`PreservationPolicy::CENSUS`]
    /// (limits no stone reaches), with the travel the gate would grant its own turn.
    ///
    /// The candidate is solved and its topology still has to correspond to the original's:
    /// the measurement needs the gate's junction mapping for `junction_disp`.
    ///
    /// The travel is read here and the policy's own turn grant switched off (the census
    /// limits are far wider than any grant), so the baseline's turn-fallback counter is not
    /// touched by a measurement.
    ///
    /// # Errors
    /// The [`PreservationViolation`] that stops the measurement: a candidate that is stale,
    /// does not solve, loses or detaches an original meet or facet, or loses a measure the
    /// original had.
    pub fn measure_deltas(&self, candidate: &Design) -> Result<ShapeDeltas, PreservationViolation> {
        let policy = PreservationPolicy {
            bounds_follow_turn: false,
            ..PreservationPolicy::CENSUS
        };
        let facts = self.validate_controlled(candidate, policy, &SolveControl::default())?;
        let travel = self.turn_travel(&tangent_changes(&self.original, candidate));
        let travel = if travel.is_finite() && travel > 0.0 {
            travel
        } else {
            0.0
        };
        let (before, after) = (self.shape, facts.shape);
        Ok(ShapeDeltas {
            d_aspect: after.aspect - before.aspect,
            d_table_pts: delta(before.table_percent, after.table_percent),
            d_crown: delta(before.crown, after.crown),
            d_pavilion: delta(before.pavilion, after.pavilion),
            d_girdle: delta(before.girdle, after.girdle),
            junction_disp: facts.shape_distance,
            travel_width: travel / self.width,
            travel_scale: travel / self.scale,
        })
    }
}
