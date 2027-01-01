//! Candidate-vertex enumeration for `analyze_one`.
//!
//! Per-tier facet normals from an `.asc` schedule, the triple-intersection candidate-vertex
//! enumeration over the real plane arrangement, and grouping a descending value list into
//! distinct levels.

use glam::{DMat3, DVec3};
use pleochroma_formats::asc::AscSchedule;

use crate::types::{BLANK, Cand, EPS_FEAS, LEVEL_TOL, MIN_DET, Plane};

/// Per-tier side flags and facet normals of the schedule.
pub fn side_and_normals(schedule: &AscSchedule) -> (Vec<bool>, Vec<Vec<DVec3>>) {
    let gear = f64::from(schedule.gear_teeth_abs().max(1));
    let mut is_crown = Vec::with_capacity(schedule.tiers.len());
    let mut normals = Vec::with_capacity(schedule.tiers.len());
    for tier in &schedule.tiers {
        let crown = pleochroma::geometry::plane::tier_is_crown_side(tier.angle_deg);
        is_crown.push(crown);
        let theta = tier.angle_deg.abs().to_radians();
        let (st, ct) = (theta.sin(), theta.cos());
        let y = if crown { ct } else { -ct };
        let ns: Vec<DVec3> = if tier.indices.is_empty() {
            vec![DVec3::new(0.0, y, st)]
        } else {
            tier.indices
                .iter()
                .map(|&idx| {
                    let phi = 2.0 * std::f64::consts::PI * idx / gear;
                    DVec3::new(st * phi.cos(), y, st * phi.sin())
                })
                .collect()
        };
        normals.push(ns);
    }
    (is_crown, normals)
}

/// The plane arrangement of a design: the six bounding-blank planes first, then every tier
/// instance at its mast.
pub fn arrangement_planes(normals: &[Vec<DVec3>], masts: &[f64]) -> Vec<Plane> {
    let mut planes: Vec<Plane> = [
        DVec3::X,
        DVec3::NEG_X,
        DVec3::Y,
        DVec3::NEG_Y,
        DVec3::Z,
        DVec3::NEG_Z,
    ]
    .into_iter()
    .map(|normal| Plane {
        n: normal,
        m: BLANK,
        owner: usize::MAX,
    })
    .collect();
    for (tier, tier_normals) in normals.iter().enumerate() {
        for &normal in tier_normals {
            planes.push(Plane {
                n: normal,
                m: masts[tier],
                owner: tier,
            });
        }
    }
    planes
}

/// Whether a vertex lies in the arrangement, and which one tier it violates.
enum Feasibility {
    /// Outside the bounding blank, or violating two different tiers.
    Dead,
    /// Violating at most one tier (`None`: feasible for the full solid).
    Violates(Option<usize>),
}

/// Collects the violated owner tiers of `vertex`, stopping at a second distinct one.
fn feasibility(planes: &[Plane], vertex: DVec3) -> Feasibility {
    let mut violated: Option<usize> = None;
    for plane in planes {
        if plane.n.dot(vertex) - plane.m > EPS_FEAS {
            if plane.owner == usize::MAX {
                return Feasibility::Dead; // outside the bounding blank
            }
            match violated {
                None => violated = Some(plane.owner),
                Some(tier) if tier == plane.owner => {}
                Some(_) => return Feasibility::Dead,
            }
        }
    }
    Feasibility::Violates(violated)
}

/// Enumerates every feasible-or-one-tier-violating triple-intersection vertex of the
/// real plane arrangement. Deterministic: plain nested loops over a fixed plane order.
pub fn enumerate_candidates(planes: &[Plane], first_tier_plane: usize) -> Vec<Cand> {
    let mut out = Vec::new();
    for (first, plane_a) in planes.iter().enumerate().skip(first_tier_plane) {
        for (second, plane_b) in planes.iter().enumerate().skip(first + 1) {
            for plane_c in planes.iter().skip(second + 1) {
                let matrix = DMat3::from_cols(plane_a.n, plane_b.n, plane_c.n).transpose();
                if matrix.determinant().abs() < MIN_DET {
                    continue;
                }
                let vertex = matrix.inverse() * DVec3::new(plane_a.m, plane_b.m, plane_c.m);
                if !vertex.is_finite()
                    || vertex.x.abs() > BLANK + 1.0
                    || vertex.y.abs() > BLANK + 1.0
                    || vertex.z.abs() > BLANK + 1.0
                {
                    continue;
                }
                let Feasibility::Violates(violated) = feasibility(planes, vertex) else {
                    continue;
                };
                out.push(Cand {
                    v: vertex,
                    violated,
                    owners: [plane_a.owner, plane_b.owner, plane_c.owner],
                });
            }
        }
    }
    out
}

/// Groups a descending-sorted value list into levels (values within `LEVEL_TOL` of the
/// level head belong to it). Returns the level head values, descending.
pub fn group_levels(mut vals: Vec<f64>) -> Vec<f64> {
    vals.sort_by(|x, y| y.total_cmp(x));
    let mut levels: Vec<f64> = Vec::new();
    for v in vals {
        match levels.last() {
            Some(&head) if (head - v).abs() <= LEVEL_TOL => {}
            _ => levels.push(v),
        }
    }
    levels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_levels_merges_values_within_the_tolerance() {
        let levels = group_levels(vec![1.0, 1.0 + LEVEL_TOL / 2.0, 0.5]);
        assert_eq!(levels, [1.0 + LEVEL_TOL / 2.0, 0.5]);
    }
}
