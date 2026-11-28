//! The checks of the geometry gate that compare a solved candidate with the captured network.

use super::{Junction, MeetPreservationBaseline, Plane, PreservationViolation, topology};
use glam::DVec3;
use pleochroma::geometry::meet_solver::SolveControl;

/// How the stone's junctions carry the original's: what the topology checks establish.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Correspondence {
    /// The positions of the stone's junctions.
    pub(super) points: Vec<DVec3>,
    /// The stone's junction of every original junction, in junction order.
    pub(super) mapped: Vec<usize>,
    /// The largest plane residual at a mapped junction, as a fraction of the stone.
    pub(super) max_residual: f64,
    /// The largest displacement of a junction, as a fraction of the stone.
    pub(super) distance: f64,
}

/// The stone's junction that the capture's rows establish as an original junction
/// ([`MeetPreservationBaseline::junctions_by_rows`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ByRows {
    /// The stone's junction.
    pub(super) at: usize,
    /// The largest distance of a plane of the meet from the meet's point, as a fraction of
    /// the stone.
    pub(super) open: f64,
}

impl MeetPreservationBaseline {
    /// Whether the design misses a meet of its own by more than the tolerance. Only such a
    /// design is ever read a second time ([`Self::correspond_with`]).
    pub(super) fn has_own_miss(&self) -> bool {
        self.junctions
            .iter()
            .any(|junction| junction.slack > self.tolerance)
    }

    /// The topology checks of the gate on the solved planes of a candidate: the live facets,
    /// the junction mapping, the edges and the facet cycles.
    pub(super) fn correspond(
        &self,
        all: &[Plane],
        planes: &[Plane],
        control: &SolveControl<'_>,
    ) -> Result<Correspondence, PreservationViolation> {
        let mut junctions = topology::arrangement_junctions(
            all,
            self.scale,
            self.identify,
            topology::Role::Candidate,
            control,
        )?;
        self.correspond_with(all, planes, &mut junctions, control)
    }

    /// [`Self::correspond`] on the stone's own `junctions`.
    ///
    /// The checks first read every junction at its position, as they always did. A position
    /// is one plane-triple point of its meet, the first of its cluster. Where the design
    /// misses its own meet that point is one corner of a small polygon, and a turned stone
    /// shows a polygon of another shape: the planes' distances from the corner then differ
    /// from the original's by more than the bar, and a plane can fall out of the junction's
    /// support, although every plane passes the meet as the design has it. So when a facet or
    /// a junction is not found and the design has such meets, the checks run once more with
    /// those meets read where the capture's rows read them ([`Self::junctions_by_rows`]).
    ///
    /// A third reading follows when a facet or a junction is still not found. The stone's
    /// arrangement drops a junction whose planes another junction lists in full
    /// (`drop_covered`), and a junction lists every plane within the identification radius of
    /// its point. So the junction beside a flat corner also lists the planes of that corner,
    /// and the corner is dropped although it lies far outside the radius and the original has
    /// it as a junction of its own. The third reading gives such corners back
    /// ([`Self::restore_covered`]) and runs the checks on the completed list.
    ///
    /// A later reading only ever accepts a stone the readings before it refuse; a stone every
    /// reading refuses keeps the first reading's violation. A stone the first reading accepts
    /// is never read again: its verdict is the first reading's, bit for bit.
    pub(super) fn correspond_with(
        &self,
        all: &[Plane],
        planes: &[Plane],
        junctions: &mut Vec<Junction>,
        control: &SolveControl<'_>,
    ) -> Result<Correspondence, PreservationViolation> {
        let first = match self.read_topology(all, planes, junctions, &[], control) {
            Err(
                error @ (PreservationViolation::LostFacet(_)
                | PreservationViolation::DetachedJunction(_)),
            ) => error,
            other => return other,
        };
        let mut by_rows = if self.has_own_miss() {
            self.junctions_by_rows(all, junctions)
        } else {
            Vec::new()
        };
        if by_rows.iter().any(Option::is_some) {
            match self.read_topology(all, planes, junctions, &by_rows, control) {
                Ok(found) => return Ok(found),
                Err(PreservationViolation::Cancelled) => {
                    return Err(PreservationViolation::Cancelled);
                }
                Err(_) => {}
            }
        }
        if self.restore_covered(all, planes, junctions, &mut by_rows) == 0 {
            return Err(first);
        }
        // A stone every reading refuses is refused for what the first one found, as it always
        // was: the reason, and what a diagnosis blames, do not change.
        self.read_topology(all, planes, junctions, &by_rows, control)
            .map_err(|third| match third {
                PreservationViolation::Cancelled => third,
                _ => first,
            })
    }

    /// One reading of the topology checks: the stone's `junctions` as they are, with the
    /// junctions `by_rows` establishes for the mapping.
    fn read_topology(
        &self,
        all: &[Plane],
        planes: &[Plane],
        junctions: &[Junction],
        by_rows: &[Option<ByRows>],
        control: &SolveControl<'_>,
    ) -> Result<Correspondence, PreservationViolation> {
        let role = topology::Role::Candidate;
        let cycles = topology::face_cycles(all, junctions, self.scale, self.identify, role)?;
        let points: Vec<_> = junctions.iter().map(|j| j.point).collect();
        for &facet in &self.live {
            if !cycles
                .iter()
                .any(|(_, cycle)| topology::supports_face(junctions, cycle, facet))
            {
                return Err(PreservationViolation::LostFacet(facet));
            }
        }
        let (mapped, max_residual, distance) =
            self.map_junctions(all, &points, planes, by_rows, control)?;
        self.check_edges(all, &points, &mapped)?;
        self.check_cycles(&cycles, junctions, &mapped)?;
        Ok(Correspondence {
            points,
            mapped,
            max_residual,
            distance,
        })
    }

    /// Whether a row of a junction is wider in the stone than the original has it, by more
    /// than the reproduction bar. Both are fractions of the stone.
    pub(super) const fn row_wider(&self, row: f64, target: f64) -> bool {
        row.abs() - target.abs() > self.tolerance / self.scale
    }

    /// The stone's junction of every original junction that has its own miss and that the
    /// stone keeps by the reading of the capture's rows; `None` for every other junction.
    ///
    /// The rows read a meet where the junction's own basis triple crosses in the stone
    /// ([`topology::support_rows`]), so they do not depend on which point of the meet the
    /// stone's arrangement lists first. The meet is kept when no row is wider than the
    /// original's own by more than the bar and no other surface cuts that point away by more
    /// than the bar. The stone's junction is the one that carries the three basis planes; two
    /// that do are ambiguous and establish nothing.
    ///
    /// The planes of an established meet all pass its point, so they are added to the support
    /// of the stone's junction: the facet cycles of the second reading then see the junction
    /// on every facet of the meet.
    pub(super) fn junctions_by_rows(
        &self,
        all: &[Plane],
        junctions: &mut [Junction],
    ) -> Vec<Option<ByRows>> {
        let mut found = vec![None; self.junctions.len()];
        for (j, (junction, targets)) in self.junctions.iter().zip(&self.row_targets).enumerate() {
            if junction.slack <= self.tolerance {
                continue;
            }
            let Some((_, open)) = self.meet_by_rows(all, junction, targets) else {
                continue;
            };
            let mut carriers = (0..junctions.len()).filter(|&at| {
                junction
                    .basis
                    .iter()
                    .all(|surface| junctions[at].support.contains(surface))
            });
            let (Some(at), None) = (carriers.next(), carriers.next()) else {
                continue;
            };
            found[j] = Some(ByRows { at, open });
        }
        for (junction, by_rows) in self.junctions.iter().zip(&found) {
            if let Some(by_rows) = by_rows {
                let support = &mut junctions[by_rows.at].support;
                support.extend(&junction.support);
                support.sort_unstable();
                support.dedup();
            }
        }
        found
    }

    /// Where the stone keeps a meet of the original by the reading of the capture's rows: the
    /// point at which the junction's basis triple crosses in the stone, and the largest row
    /// there as a fraction of the stone. `None` when the triple no longer crosses in one
    /// point, a row is wider than the original's own by more than the bar, or a surface that
    /// is no part of the meet cuts the point away by more than the bar.
    fn meet_by_rows(
        &self,
        all: &[Plane],
        junction: &Junction,
        targets: &[f64],
    ) -> Option<(DVec3, f64)> {
        let bar = self.tolerance / self.scale;
        let (point, rows) = topology::support_rows(all, junction, self.scale)?;
        if rows
            .iter()
            .zip(targets)
            .any(|(&row, &target)| self.row_wider(row, target))
        {
            return None;
        }
        let cut_away = all
            .iter()
            .enumerate()
            .filter(|(surface, _)| !junction.support.contains(surface))
            .any(|(_, (normal, offset))| (normal.dot(point) - offset) / self.scale > bar);
        if cut_away {
            return None;
        }
        let open = rows.iter().map(|row| row.abs()).fold(0.0, f64::max);
        Some((point, open))
    }

    /// Gives the stone's `junctions` back the corners of the original that its arrangement
    /// dropped, establishes each for its original junction in `by_rows`, and returns how many
    /// there are.
    ///
    /// A corner is given back to an original junction when all of this holds:
    ///
    /// - no junction of the stone carries the original junction at its position (the rule of
    ///   [`Self::map_junctions`]), so the junction is not found as the stone is listed;
    /// - the stone has the corner exactly: the junction's basis triple crosses in one point,
    ///   no row there is wider than the original's own by more than the bar, and no other
    ///   surface cuts the point away ([`Self::meet_by_rows`]);
    /// - no junction of the stone, a corner given back before it included, lies within the
    ///   identification radius of that point. Corners that close are one meet: a corner
    ///   inside the radius of a junction is that junction, and nothing is given back for it.
    ///
    /// The corner joins the list at the point where the basis triple crosses, with the
    /// original junction's planes as its support. The junctions already listed keep their
    /// places and their supports.
    pub(super) fn restore_covered(
        &self,
        all: &[Plane],
        planes: &[Plane],
        junctions: &mut Vec<Junction>,
        by_rows: &mut Vec<Option<ByRows>>,
    ) -> usize {
        by_rows.resize(self.junctions.len(), None);
        let mut restored = 0;
        for (j, (junction, targets)) in self.junctions.iter().zip(&self.row_targets).enumerate() {
            let bound = junction.slack + self.tolerance;
            let carried = junctions.iter().any(|stone| {
                junction
                    .support
                    .iter()
                    .all(|&s| (all[s].0.dot(stone.point) - all[s].1).abs() <= bound)
                    && planes.iter().all(|(n, d)| n.dot(stone.point) <= d + bound)
            });
            if carried {
                continue;
            }
            let Some((point, open)) = self.meet_by_rows(all, junction, targets) else {
                continue;
            };
            if junctions
                .iter()
                .any(|stone| stone.point.distance(point) <= self.identify)
            {
                continue;
            }
            let slack = junction
                .support
                .iter()
                .map(|&s| (all[s].0.dot(point) - all[s].1).abs())
                .fold(0.0, f64::max);
            by_rows[j] = Some(ByRows {
                at: junctions.len(),
                open,
            });
            junctions.push(Junction {
                point,
                support: junction.support.clone(),
                basis: junction.basis,
                slack,
            });
            restored += 1;
        }
        restored
    }

    /// Map every original junction to exactly one candidate point. Returns the candidate
    /// point index per original junction, the largest plane residual and the largest
    /// junction displacement (both normalised by the stone scale).
    ///
    /// A junction that no single free point carries by its position takes the junction
    /// `by_rows` establishes for it, when that one is still free; `by_rows` is empty in the
    /// first reading ([`Self::correspond_with`]).
    pub(super) fn map_junctions(
        &self,
        all: &[Plane],
        points: &[DVec3],
        planes: &[Plane],
        by_rows: &[Option<ByRows>],
        control: &SolveControl<'_>,
    ) -> Result<(Vec<usize>, f64, f64), PreservationViolation> {
        let mut mapped = Vec::new();
        let mut max_residual: f64 = 0.0;
        let mut distance: f64 = 0.0;
        for (j, junction) in self.junctions.iter().enumerate() {
            if control.is_cancelled() {
                return Err(PreservationViolation::Cancelled);
            }
            // The original's own miss at this meet is not asked to close, and the
            // reproduction bar comes on top of it: a candidate that keeps the same miss
            // to within the bar (a stretched design, a repair that aimed at the original
            // row) still maps.
            let bound = junction.slack + self.tolerance;
            let matches: Vec<_> = points
                .iter()
                .enumerate()
                .filter(|(_, p)| {
                    junction
                        .support
                        .iter()
                        .all(|&s| (all[s].0.dot(**p) - all[s].1).abs() <= bound)
                        && planes.iter().all(|(n, d)| n.dot(**p) <= d + bound)
                })
                .collect();
            let carried = match matches[..] {
                [(index, point)] if !mapped.contains(&index) => Some((
                    index,
                    junction
                        .support
                        .iter()
                        .map(|&s| (all[s].0.dot(*point) - all[s].1).abs() / self.scale)
                        .fold(0.0, f64::max),
                )),
                _ => by_rows
                    .get(j)
                    .copied()
                    .flatten()
                    .filter(|established| !mapped.contains(&established.at))
                    .map(|established| (established.at, established.open)),
            };
            let Some((index, residual)) = carried else {
                return Err(PreservationViolation::DetachedJunction(j));
            };
            mapped.push(index);
            distance = distance.max(points[index].distance(junction.point) / self.scale);
            max_residual = max_residual.max(residual);
        }
        Ok((mapped, max_residual, distance))
    }

    /// No original edge may collapse or lose two independent common boundary planes.
    pub(super) fn check_edges(
        &self,
        all: &[Plane],
        points: &[DVec3],
        mapped: &[usize],
    ) -> Result<(), PreservationViolation> {
        for (edge, &(a, b)) in self.edges.iter().enumerate() {
            let (p, q) = (points[mapped[a]], points[mapped[b]]);
            if p.distance(q) <= self.tolerance {
                return Err(PreservationViolation::CollapsedEdge(edge));
            }
            // Both endpoints must still lie together on at least two independent boundary planes.
            let common: Vec<_> = self.junctions[a]
                .support
                .iter()
                .copied()
                .filter(|s| self.junctions[b].support.contains(s))
                .collect();
            if !common.iter().any(|&s| {
                common
                    .iter()
                    .any(|&t| all[s].0.cross(all[t].0).length() > 1e-6)
            }) {
                return Err(PreservationViolation::CollapsedEdge(edge));
            }
        }
        Ok(())
    }

    /// Preserve each original face's oriented boundary cycle. Added edge subdivision
    /// vertices are ignored, but original vertices may neither swap nor reverse order.
    pub(super) fn check_cycles(
        &self,
        cycles: &[(usize, Vec<usize>)],
        junctions: &[Junction],
        mapped: &[usize],
    ) -> Result<(), PreservationViolation> {
        for (surface, cycle) in &self.cycles {
            let valid = cycles.iter().any(|(_, ring)| {
                if !topology::supports_face(junctions, ring, *surface) {
                    return false;
                }
                let mut observed = Vec::new();
                for point in ring {
                    if let Some(j) = cycle.iter().find(|&&j| *point == mapped[j])
                        && observed.last() != Some(j)
                    {
                        observed.push(*j);
                    }
                }
                if observed.len() > 1 && observed.first() == observed.last() {
                    observed.pop();
                }
                observed.len() == cycle.len()
                    && (0..cycle.len()).any(|offset| {
                        (0..cycle.len()).all(|i| observed[i] == cycle[(i + offset) % cycle.len()])
                    })
            });
            if !valid {
                return Err(PreservationViolation::LostFacet(*surface));
            }
        }
        Ok(())
    }

    /// The girdle radius and height must stay within the capture tolerance, on top of the miss
    /// the design itself has at the junctions the gauge is read from.
    ///
    /// A junction's position is one plane-triple point of its meet (the first of its cluster),
    /// so where the design misses its own meet the position is only defined to within that
    /// miss, and a turned candidate may show another point of the same meet. As in
    /// [`Self::map_junctions`], the original's own miss is not asked to close and the
    /// reproduction bar comes on top of it. A miss within the tolerance is rounding, not the
    /// design's own (the rule of the residual rows): such a design keeps the bare tolerance,
    /// bit for bit as before.
    pub(super) fn check_girdle_gauge(
        &self,
        points: &[DVec3],
        mapped: &[usize],
    ) -> Result<(), PreservationViolation> {
        let bound = if self.gauge_slack > self.tolerance {
            self.gauge_slack + self.tolerance
        } else {
            self.tolerance
        };
        let radial = mapped
            .iter()
            .map(|&i| points[i].x.hypot(points[i].z))
            .fold(0.0, f64::max);
        let height = self
            .gauge_junctions
            .iter()
            .map(|&i| points[mapped[i]].y)
            .sum::<f64>()
            / self.gauge_junctions.len().max(1) as f64;
        if (radial - self.radial_extent).abs() > bound {
            return Err(PreservationViolation::GirdleGauge {
                reason: format!(
                    "the girdle radius moved by {:.4} % of the stone",
                    (radial - self.radial_extent).abs() / self.scale * 100.0
                ),
            });
        }
        if (height - self.girdle_height).abs() > bound {
            return Err(PreservationViolation::GirdleGauge {
                reason: format!(
                    "the girdle height moved by {:.4} % of the stone",
                    (height - self.girdle_height).abs() / self.scale * 100.0
                ),
            });
        }
        Ok(())
    }
}
