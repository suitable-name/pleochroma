//! The rows the cutting-plane fit takes from the triangles that block a stone: which blockers
//! count, and which planes to add next.
//!
//! A stone's blockers are the triangles of the mesh that meet it. For each one the caller
//! measures how far the stone passes the triangle's plane (its violation) once per blocker, and
//! the functions here take those numbers.

use glam::DVec3;

use super::RoughMesh;

/// Blocker planes whose normals are within this angle (5 degrees, as a cosine) of the chosen
/// one are one wall of a scanned surface; see [`RoughMesh::blocker_rows_scored`].
const SAME_WALL_COS: f64 = 0.996_194_698_091_745_5;

/// Centre-satisfied blocker planes within this angle of each other (about 32 degrees) are
/// one contact direction for [`RoughMesh::blocker_rows_scored`], which adds only the least-violated
/// plane of each. A noisy wall's tilted planes stay one direction; the corner contacts of a
/// cube (70 degrees apart and more) stay separate.
const CONTACT_DIRECTION_COS: f64 = 0.85;
/// The most rows [`RoughMesh::blocker_rows_scored`] returns in one round.
const MAX_ROWS_PER_ROUND: usize = 64;

impl RoughMesh {
    /// Removes from `blockers` the triangles whose plane the stone already clears by the
    /// inset (`violation(n, d) <= eps`).
    ///
    /// The blocker query grows the stone by the inset on every axis, which reaches up to
    /// `sqrt(3)` times the inset along an oblique normal, while a row keeps only the inset
    /// clear of the plane. Without this a stone resting on its rows at the corner of a smooth
    /// cap stays blocked by a triangle whose row it already satisfies.
    ///
    /// The violation of each triangle that stays is written into `violations` (cleared
    /// first), in the same order as `blockers`.
    pub(crate) fn drop_cleared_scored(
        &self,
        blockers: &mut Vec<u32>,
        violations: &mut Vec<f64>,
        violation: impl Fn(DVec3, f64) -> f64,
    ) {
        let eps = self.eps();
        violations.clear();
        blockers.retain(|&t| {
            let (n, d) = self.planes[t as usize];
            let cost = violation(n, d);
            let stays = cost > eps;
            if stays {
                violations.push(cost);
            }
            stays
        });
    }

    /// The violation of every triangle of `blockers`, in order.
    #[cfg(test)]
    fn violations_of(&self, blockers: &[u32], violation: impl Fn(DVec3, f64) -> f64) -> Vec<f64> {
        blockers
            .iter()
            .map(|&t| {
                let (n, d) = self.planes[t as usize];
                violation(n, d)
            })
            .collect()
    }

    /// The plane of the blocking triangle (of `blockers`) that a stone reaches least far
    /// past, among those no plane of `known` already equals; `violation(n, d)` is how far
    /// the stone passes `n . p <= d`. `None` when every blocker's plane is known.
    ///
    /// This is the row the cutting-plane fit adds next: the stone is kept on the material
    /// side of the triangle's plane. One row per round, the cheapest to satisfy, because
    /// the planes of the walls of a notch face each other: all of them together leave no
    /// stone at all, while the cheapest first moves the stone out of the notch the short
    /// way. Ties go to the lower triangle index.
    ///
    /// The tests of the choice itself call this form; the fit calls
    /// [`least_violated_scored`](Self::least_violated_scored).
    #[cfg(test)]
    pub(crate) fn least_violated_blocker(
        &self,
        blockers: &[u32],
        known: &[(DVec3, f64)],
        violation: impl Fn(DVec3, f64) -> f64,
    ) -> Option<(DVec3, f64)> {
        let violations = self.violations_of(blockers, violation);
        self.least_violated_scored(blockers, &violations, known)
    }

    /// The plane of the blocking triangle (of `blockers`) that a stone reaches least far past,
    /// among those no plane of `known` already equals; `violations[i]` is how far the stone
    /// passes the plane of `blockers[i]`. `None` when every blocker's plane is known.
    ///
    /// This is the row the cutting-plane fit adds next. One row per round, the cheapest to
    /// satisfy: the planes of the walls of a notch face each other, so all of them together
    /// leave no stone, while the cheapest first moves the stone out of the notch the short
    /// way. Ties go to the first blocker.
    pub(crate) fn least_violated_scored(
        &self,
        blockers: &[u32],
        violations: &[f64],
        known: &[(DVec3, f64)],
    ) -> Option<(DVec3, f64)> {
        let tolerance = 1e-9 * (self.hi - self.lo).max_element();
        let mut best: Option<(f64, (DVec3, f64))> = None;
        for (&t, &cost) in blockers.iter().zip(violations) {
            let (n, d) = self.planes[t as usize];
            let seen = known
                .iter()
                .any(|&(kn, kd)| kn.dot(n) > 1.0 - 1e-12 && (kd - d).abs() <= tolerance);
            if seen {
                continue;
            }
            if best.is_none_or(|(least, _)| cost < least) {
                best = Some((cost, (n, d)));
            }
        }
        best.map(|(_, plane)| plane)
    }

    /// The rows the cutting-plane fit adds next, from violations measured by the caller.
    /// The tests call this form; the fit calls [`blocker_rows_scored`](Self::blocker_rows_scored).
    #[cfg(test)]
    pub(crate) fn blocker_rows(
        &self,
        blockers: &[u32],
        known: &[(DVec3, f64)],
        centre_inside: impl Fn(DVec3, f64) -> bool,
        violation: impl Fn(DVec3, f64) -> f64,
    ) -> Vec<(DVec3, f64)> {
        let violations = self.violations_of(blockers, violation);
        let mut rows = Vec::new();
        self.blocker_rows_scored(blockers, &violations, known, centre_inside, &mut rows);
        rows
    }

    /// The rows the cutting-plane fit adds next, at most [`MAX_ROWS_PER_ROUND`]: the plane
    /// [`least_violated_scored`](Self::least_violated_scored) chooses, then the unknown
    /// blocker planes of the same wall (within 5 degrees of it), then one least-violated plane
    /// for each other contact direction (within about 32 degrees) that the stone's centre
    /// satisfies (`centre_inside`). `violations[i]` is how far the stone passes the plane of
    /// `blockers[i]`.
    ///
    /// A plane the centre satisfies cannot make the LP infeasible with the others it
    /// satisfies, so a smooth cap's contact directions are added in one round. Only one plane
    /// per direction: a noisy wall gives dozens of tilted planes, and taking all of them
    /// carves the block far inside the wall. A facing wall of a notch has the centre on its
    /// air side, so it is added only as the least-violated choice, one wall per round, which
    /// keeps notches feasible.
    ///
    /// The rows are written into `rows` (cleared first, so a caller reuses one buffer for every
    /// round); it is empty when every blocker's plane is known.
    pub(crate) fn blocker_rows_scored(
        &self,
        blockers: &[u32],
        violations: &[f64],
        known: &[(DVec3, f64)],
        centre_inside: impl Fn(DVec3, f64) -> bool,
        rows: &mut Vec<(DVec3, f64)>,
    ) {
        rows.clear();
        let Some((n0, d0)) = self.least_violated_scored(blockers, violations, known) else {
            return;
        };
        let tolerance = 1e-9 * (self.hi - self.lo).max_element();
        let same = |(an, ad): (DVec3, f64), (bn, bd): (DVec3, f64)| {
            an.dot(bn) > 1.0 - 1e-12 && (ad - bd).abs() <= tolerance
        };
        rows.push((n0, d0));
        // One (plane, violation) per further wall direction, least violated wins.
        let mut directions: Vec<((DVec3, f64), f64)> = Vec::new();
        for (&t, &cost) in blockers.iter().zip(violations) {
            let plane = self.planes[t as usize];
            if known.iter().any(|&k| same(k, plane)) || rows.iter().any(|&r| same(r, plane)) {
                continue;
            }
            if plane.0.dot(n0) >= SAME_WALL_COS {
                if rows.len() < MAX_ROWS_PER_ROUND {
                    rows.push(plane);
                }
                continue;
            }
            if !centre_inside(plane.0, plane.1) {
                continue;
            }
            match directions
                .iter_mut()
                .find(|(p, _)| p.0.dot(plane.0) >= CONTACT_DIRECTION_COS)
            {
                Some(slot) if cost < slot.1 => *slot = (plane, cost),
                Some(_) => {}
                None => directions.push((plane, cost)),
            }
        }
        for (plane, _) in directions {
            if rows.len() >= MAX_ROWS_PER_ROUND {
                break;
            }
            rows.push(plane);
        }
    }
}
