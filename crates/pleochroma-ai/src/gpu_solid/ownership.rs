//! Binding-first facet ownership in normalized geometry.
use glam::DVec3;

/// A vertex within this absolute distance of a plane counts as lying on its face.
pub(super) const EPS_FACE: f64 = 2e-5;

/// Processes more restrictive offsets first so a replaced representative never hides
/// another directly eligible pair. A discarded plane cannot bridge distinct normals.
/// Emit the retained plane and its origin in the first slot it directly claimed.
pub(super) fn merge_near_parallel(planes: &mut Vec<(DVec3, f64)>, origin: &mut Vec<usize>) {
    let mut order: Vec<_> = (0..planes.len()).collect();
    order.sort_by(|&a, &b| planes[a].1.total_cmp(&planes[b].1).then(a.cmp(&b)));

    let mut groups: Vec<(usize, usize)> = Vec::with_capacity(planes.len());
    for i in order {
        let (n, m) = planes[i];
        if let Some((slot, _)) = groups.iter_mut().find(|(_, owner)| {
            let (other, offset) = planes[*owner];
            (m - offset).abs() <= EPS_FACE && normals_coincide(n, other)
        }) {
            *slot = (*slot).min(i);
        } else {
            groups.push((i, i));
        }
    }

    groups.sort_unstable_by_key(|&(slot, _)| slot);
    *planes = groups.iter().map(|&(_, owner)| planes[owner]).collect();
    *origin = groups.iter().map(|&(_, owner)| origin[owner]).collect();
}

fn normals_coincide(a: DVec3, b: DVec3) -> bool {
    let (a_hat, b_hat) = (a.normalize_or_zero(), b.normalize_or_zero());
    1.0 - a_hat.dot(b_hat) <= 2e-7
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_face_tolerance_merges_and_the_next_float_does_not() {
        let below = f64::from_bits(EPS_FACE.to_bits() - 1);
        let above = f64::from_bits(EPS_FACE.to_bits() + 1);
        for (outer, expected) in [(below, 2), (EPS_FACE, 2), (above, 3)] {
            let mut planes = vec![(DVec3::X, outer), (DVec3::NEG_X, 0.0), (DVec3::X, 0.0)];
            let mut origins = vec![40, 50, 60];
            merge_near_parallel(&mut planes, &mut origins);
            assert_eq!(planes.len(), expected);
            assert!(origins.contains(&60));
            assert!(origins.contains(&50));
            assert_eq!(origins.contains(&40), expected == 3);
            let saved = (planes.clone(), origins.clone());
            merge_near_parallel(&mut planes, &mut origins);
            assert_eq!((planes, origins), saved);
        }
    }

    #[test]
    fn coincident_normal_chains_do_not_fuse_through_a_discarded_plane() {
        let n = |angle: f64| DVec3::new(angle.cos(), angle.sin(), 0.0);
        let (a, b, c) = (n(0.0), n(0.0005), n(0.001));
        assert!(normals_coincide(a, b) && normals_coincide(b, c));
        assert!(!normals_coincide(a, c));
        let mut planes = vec![(c, EPS_FACE), (b, EPS_FACE), (a, 0.0)];
        let mut origins = vec![0, 1, 2];
        merge_near_parallel(&mut planes, &mut origins);
        assert_eq!(origins, [0, 2]);
        assert_eq!(planes, [(c, EPS_FACE), (a, 0.0)]);
    }
}
