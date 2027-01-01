//! The closed shell of an arrangement.
//!
//! A plane that only touches the solid along a line (or in a point) holds no face, yet the
//! rounding of its mast can give it corners at one end of that line and none at the other,
//! so the faces beside it find no common edge and the shell stays open. Such planes are
//! redundant: when the shell of an arrangement does not close, they are removed and the
//! rest is arranged again. An arrangement whose shell closes at once is returned as it is.

use glam::DVec3;

use crate::geometry::predicates::WorkBudget;

use super::{
    arrangement::{Arrangement, publishable_positions, rings_and_volume, try_vec},
    binding::binding_vertices,
    mesh::FaceRing,
    types::SolidIncompleteReason,
    vertices::TripleWalkFailure,
};

/// The widest a plane's incident vertices may lie from one line and still only touch the
/// solid, in the arrangement's normalized units.
///
/// A face narrower than this changes volume and extents by less than their own rounding.
const TOUCH_WIDTH: f64 = 1e-12;

/// An arrangement with its face rings and the volume they bound, NaN for an open shell.
pub(super) struct Shell {
    pub(super) arr: Arrangement,
    pub(super) rings: Vec<FaceRing>,
    pub(super) volume: f64,
}

/// The shell of `arr`, or of its planes without the touching ones when only that closes.
///
/// When neither closes, the shell of `arr` itself is returned, so an open input keeps the
/// status of its own arrangement. All rounds draw on `work`.
pub(super) fn close_shell(
    arr: Arrangement,
    work: &WorkBudget,
) -> Result<Shell, SolidIncompleteReason> {
    let (rings, volume) = rings_and_volume(&arr)?;
    let first = Shell { arr, rings, volume };
    if !first.volume.is_nan() {
        return Ok(first);
    }
    Ok(closed_without_touching(&first.arr, work)?.unwrap_or(first))
}

/// Removes touching planes until the shell closes; `None` when it never does. Every round
/// removes at least one plane, so the rounds end.
fn closed_without_touching(
    arr: &Arrangement,
    work: &WorkBudget,
) -> Result<Option<Shell>, SolidIncompleteReason> {
    let mut current: Option<Arrangement> = None;
    loop {
        let Some(next) = without_touching(current.as_ref().unwrap_or(arr), work)? else {
            return Ok(None);
        };
        let (rings, volume) = rings_and_volume(&next)?;
        if !volume.is_nan() {
            return Ok(Some(Shell {
                arr: next,
                rings,
                volume,
            }));
        }
        current = Some(next);
    }
}

/// `arr` arranged without its touching planes, or `None` when it has none or the other
/// planes bound no solid.
fn without_touching(
    arr: &Arrangement,
    work: &WorkBudget,
) -> Result<Option<Arrangement>, SolidIncompleteReason> {
    let mut deduped = try_vec(arr.deduped.len())?;
    let mut origin = try_vec(arr.deduped.len())?;
    let mut on_plane: Vec<DVec3> = try_vec(arr.verts.len())?;
    for (face, (&plane, &source)) in arr.deduped.iter().zip(&arr.origin).enumerate() {
        work.charge(arr.verts.len())
            .ok_or(SolidIncompleteReason::ResourceLimit)?;
        on_plane.clear();
        on_plane.extend(
            arr.verts
                .iter()
                .filter(|vertex| vertex.incident.binary_search(&face).is_ok())
                .map(|vertex| vertex.v),
        );
        if !only_touches(&on_plane) {
            deduped.push(plane);
            origin.push(source);
        }
    }
    if deduped.len() == arr.deduped.len() {
        return Ok(None);
    }
    let verts = match binding_vertices(&deduped, work) {
        Ok(verts) if verts.len() >= 4 && publishable_positions(&verts, arr.scale) => verts,
        Ok(_) | Err(TripleWalkFailure::Unbounded) => return Ok(None),
        Err(TripleWalkFailure::Interrupted(reason)) => return Err(reason),
    };
    Ok(Some(Arrangement {
        deduped,
        origin,
        verts,
        ..*arr
    }))
}

/// Whether a plane's incident vertices (at least one) all lie within [`TOUCH_WIDTH`] of one
/// line: the line from the first of them to the one farthest from it.
fn only_touches(points: &[DVec3]) -> bool {
    let Some(&first) = points.first() else {
        return false;
    };
    let far = points.iter().copied().fold(first, |far, point| {
        if point.distance_squared(first) > far.distance_squared(first) {
            point
        } else {
            far
        }
    });
    let length = far.distance(first);
    if length <= TOUCH_WIDTH {
        return true;
    }
    let along = (far - first) / length;
    points
        .iter()
        .all(|&point| (point - first).cross(along).length() <= TOUCH_WIDTH)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plane only touches when its vertices span no width: none at all is not a touch,
    /// and a strip 1e-9 wide is a face.
    #[test]
    fn only_a_plane_without_width_merely_touches() {
        let ends = [DVec3::ZERO, DVec3::Z];
        assert!(!only_touches(&[]));
        assert!(only_touches(&[DVec3::X, DVec3::X]));
        assert!(only_touches(&ends));
        assert!(only_touches(&[
            ends[0],
            ends[1],
            DVec3::new(1e-13, 0.0, 0.5)
        ]));
        assert!(!only_touches(&[
            ends[0],
            ends[1],
            DVec3::new(1e-9, 0.0, 0.5)
        ]));
    }
}
