//! Face rings from the arrangement's certified incidence.
//!
//! A face's corners are ordered by the edges they share, not by their angles about the
//! centroid. Two vertices are neighbors on face `f` when they lie next to each other on the
//! line `f ∩ g` of a plane `g` that holds both. On a convex solid that line is an edge of
//! `f`, so the cycle of these neighbors is the face's boundary.
//!
//! Corners closer together than their rounding (the apex of a tessellated cone, the
//! near-edges of a solved schedule) have no reliable angle about the centroid. Their order
//! along a shared line is computed from the same vertices and the same direction by both
//! faces that hold the line, so the two faces always agree and the shell pairs edge for
//! edge.

use glam::DVec3;

use super::{
    arrangement::{Arrangement, point_key, try_vec},
    mesh::{FaceRing, signed_ring_area},
    types::SolidIncompleteReason,
};

/// A face's boundary in `f64` positions, outward when `certain`; an open ring's signed area
/// lies inside its arithmetic error bound, so its orientation comes from its neighbors.
struct Chained {
    ring: Vec<DVec3>,
    certain: bool,
}

/// One ring per deduplicated plane, in plane order; `None` where the plane holds no face.
///
/// A face whose orientation cannot be read from its own area (a sliver narrower than the
/// rounding of its corners) takes the orientation that runs each shared edge opposite to a
/// neighbor whose orientation is known. A face that settles neither way is left out, so the
/// shell check refuses the solid rather than publishing a guessed surface.
pub(super) fn face_rings(arr: &Arrangement) -> Result<Vec<FaceRing>, SolidIncompleteReason> {
    let mut chained = try_vec(arr.deduped.len())?;
    for face in 0..arr.deduped.len() {
        chained.push(chain_face(arr, face)?);
    }
    orient_open_rings(&mut chained)?;
    let mut rings = try_vec(chained.len())?;
    rings.extend(chained.into_iter().map(|face| {
        face.filter(|face| face.certain).map(|face| {
            let centroid = ring_centroid(&face.ring);
            (face.ring, centroid)
        })
    }));
    Ok(rings)
}

fn ring_centroid(ring: &[DVec3]) -> DVec3 {
    ring.iter().copied().sum::<DVec3>() / ring.len() as f64
}

/// The boundary of `face`, chained from the edges its corners share, or `None` when the
/// plane touches the solid in fewer than three published corners or its edges do not close
/// one cycle through every corner.
fn chain_face(arr: &Arrangement, face: usize) -> Result<Option<Chained>, SolidIncompleteReason> {
    #[cfg(test)]
    super::mesh::FACE_RING_CALLS.with(|c| c.set(c.get() + 1));
    let edges = face_edges(arr, face)?;
    let corners = arr
        .verts
        .iter()
        .filter(|v| v.incident.binary_search(&face).is_ok())
        .count();
    if corners < 3 {
        return Ok(None);
    }
    let Some(order) = cycle(&edges, corners)? else {
        return Ok(None);
    };
    let mut ring: Vec<DVec3> = try_vec(order.len())?;
    ring.extend(order.into_iter().map(|vertex| arr.verts[vertex].v));
    reduce_rounded(&mut ring);
    if ring.len() < 3 {
        return Ok(None);
    }
    let normal = arr.deduped[face].0.normalize();
    let (area, uncertainty) = signed_ring_area(normal, &ring, ring_centroid(&ring));
    if area < 0.0 {
        ring.reverse();
    }
    Ok(Some(Chained {
        ring,
        certain: area.abs() > uncertainty,
    }))
}

/// The ring as published in `f64`: exact vertices that round to one position are one
/// corner, so a run of them becomes one corner, and a back-and-forth `x y x` (the boundary
/// leaving a rounded cluster and returning to it) becomes `x`.
///
/// Both removals take an edge out of this face in both directions at once, so every other
/// face still pairs edge for edge with its neighbors.
fn reduce_rounded(ring: &mut Vec<DVec3>) {
    let same = |a: DVec3, b: DVec3| point_key(a) == point_key(b);
    let mut index = 0;
    while ring.len() >= 2 && index < ring.len() {
        let len = ring.len();
        let next = (index + 1) % len;
        if same(ring[index], ring[next]) {
            ring.remove(next);
            index = index.saturating_sub(1);
            continue;
        }
        let after = (index + 2) % len;
        if len >= 3 && same(ring[index], ring[after]) {
            // Drop the spur tip and the returning corner, keeping `ring[index]`.
            let (first, second) = if next < after {
                (after, next)
            } else {
                (next, after)
            };
            ring.remove(first);
            ring.remove(second);
            index = 0;
            continue;
        }
        index += 1;
    }
}

/// The edges of `face` as sorted, deduplicated pairs of vertex indices: consecutive
/// vertices on each line `face ∩ g` that holds at least two of them.
///
/// The direction along a line is `n_lo × n_hi` of its two planes in index order, and ties
/// fall to the vertex index, so both faces of the line produce the same pairs.
fn face_edges(
    arr: &Arrangement,
    face: usize,
) -> Result<Vec<(usize, usize)>, SolidIncompleteReason> {
    let on_face = || {
        arr.verts
            .iter()
            .enumerate()
            .filter(|(_, v)| v.incident.binary_search(&face).is_ok())
    };
    let shared = on_face()
        .try_fold(0_usize, |total, (_, v)| total.checked_add(v.incident.len()))
        .ok_or(SolidIncompleteReason::ResourceLimit)?;
    // (other plane, vertex) for every plane a corner of this face lies on.
    let mut lines: Vec<(usize, usize)> = try_vec(shared)?;
    for (index, vertex) in on_face() {
        lines.extend(
            vertex
                .incident
                .iter()
                .filter(|&&other| other != face)
                .map(|&other| (other, index)),
        );
    }
    lines.sort_unstable();
    let mut edges: Vec<(usize, usize)> = try_vec(lines.len())?;
    let mut on_line: Vec<(f64, usize)> = try_vec(lines.len())?;
    for group in lines.chunk_by(|a, b| a.0 == b.0) {
        if group.len() < 2 {
            continue;
        }
        let other = group[0].0;
        let along = arr.deduped[face.min(other)]
            .0
            .cross(arr.deduped[face.max(other)].0);
        on_line.clear();
        on_line.extend(
            group
                .iter()
                .map(|&(_, vertex)| (along.dot(arr.verts[vertex].v), vertex)),
        );
        on_line.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        edges.extend(
            on_line
                .windows(2)
                .map(|pair| (pair[0].1.min(pair[1].1), pair[0].1.max(pair[1].1))),
        );
    }
    edges.sort_unstable();
    edges.dedup();
    Ok(edges)
}

/// The single cycle through all `corners` that `edges` form, or `None` when some corner
/// does not have exactly two neighbors or the edges split into several cycles.
fn cycle(
    edges: &[(usize, usize)],
    corners: usize,
) -> Result<Option<Vec<usize>>, SolidIncompleteReason> {
    if edges.len() != corners {
        return Ok(None);
    }
    let mut ends: Vec<(usize, usize)> = try_vec(
        edges
            .len()
            .checked_mul(2)
            .ok_or(SolidIncompleteReason::ResourceLimit)?,
    )?;
    for &(a, b) in edges {
        ends.push((a, b));
        ends.push((b, a));
    }
    ends.sort_unstable();
    let two_each = ends
        .as_chunks::<2>()
        .0
        .iter()
        .all(|pair| pair[0].0 == pair[1].0)
        && ends.windows(3).all(|run| run[0].0 != run[2].0);
    let Some(&(start, _)) = ends.first() else {
        return Ok(None);
    };
    if !two_each {
        return Ok(None);
    }
    let mut order = try_vec(corners)?;
    let (mut previous, mut current) = (None, start);
    loop {
        order.push(current);
        let at = ends.partition_point(|end| end.0 < current);
        let (first, second) = (ends[at].1, ends[at + 1].1);
        let next = if Some(first) == previous {
            second
        } else {
            first
        };
        previous = Some(current);
        current = next;
        if current == start {
            break;
        }
        if order.len() == corners {
            return Ok(None);
        }
    }
    Ok((order.len() == corners).then_some(order))
}

/// Directed edges of a ring, as position keys.
fn directed_edges(ring: &[DVec3]) -> impl Iterator<Item = ([u64; 3], [u64; 3])> + '_ {
    ring.iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(&a, &b)| (point_key(a), point_key(b)))
}

/// Orients every open ring against a settled neighbor: a shared edge runs one way in each
/// face of a closed outward shell. Repeats while a pass settles a ring, so slivers next to
/// slivers settle too.
fn orient_open_rings(chained: &mut [Option<Chained>]) -> Result<(), SolidIncompleteReason> {
    while chained.iter().flatten().any(|face| !face.certain) {
        let count = chained
            .iter()
            .flatten()
            .filter(|face| face.certain)
            .map(|face| face.ring.len())
            .sum();
        let mut settled_edges = try_vec(count)?;
        for face in chained.iter().flatten().filter(|face| face.certain) {
            settled_edges.extend(directed_edges(&face.ring));
        }
        settled_edges.sort_unstable();
        let mut settled_any = false;
        for face in chained.iter_mut().flatten().filter(|face| !face.certain) {
            let verdict = directed_edges(&face.ring).find_map(|(a, b)| {
                if settled_edges.binary_search(&(b, a)).is_ok() {
                    Some(false)
                } else {
                    settled_edges.binary_search(&(a, b)).is_ok().then_some(true)
                }
            });
            if let Some(reverse) = verdict {
                if reverse {
                    face.ring.reverse();
                }
                face.certain = true;
                settled_any = true;
            }
        }
        if !settled_any {
            break;
        }
    }
    Ok(())
}
