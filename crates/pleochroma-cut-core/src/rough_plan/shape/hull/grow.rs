//! The parts every incremental convex hull builder of this module shares.
//!
//! A hull grows one point at a time: the faces the point sees are removed and the cone from the
//! point over the hole's edge closes the surface again ([`cone_over`]). The builders differ in
//! how they decide what a point sees, and the carved hull of a design (see `design_hull`) keeps
//! its faces in a [`FaceStore`] so that it does not look up the neighbour of an edge in a map
//! built from every face for every point.

use std::collections::BTreeSet;

use glam::DVec3;

use super::Face;

/// The faces that close the hole left by removing `gone`: the cone from point `index` of `pts`
/// over every edge of `gone` whose reverse no other removed face has.
///
/// The faces come in the order of `gone` and, within a face, of its winding.
pub(super) fn cone_over(pts: &[DVec3], gone: &[Face], index: usize) -> Vec<Face> {
    let removed: BTreeSet<(usize, usize)> = gone.iter().flat_map(Face::edges).collect();
    gone.iter()
        .flat_map(Face::edges)
        .filter(|&(a, b)| !removed.contains(&(b, a)))
        .map(|(a, b)| Face::new(pts, a, b, index))
        .collect()
}

/// A face of the store and the number it was created under.
type Slot = Option<Face>;

/// The faces of a growing hull in creation order, with the owner of every directed edge.
///
/// A face keeps its creation number while it lives, so the faces that remain are always in the
/// order the list-and-filter form of the algorithm would hold them: those that were there, then
/// the new ones.
pub(super) struct FaceStore {
    /// The faces by creation number; a removed face leaves a hole.
    slots: Vec<Slot>,
    /// `(directed edge, creation number)` of every live face. The face across an edge owns its
    /// reverse; if two live faces carry one directed edge (a hull the float tests contradicted
    /// themselves on), the later one is the owner.
    edges: BTreeSet<((usize, usize), usize)>,
    /// How many faces are live.
    live: usize,
}

impl FaceStore {
    /// A store of `faces`, numbered in their order.
    pub(super) fn new(faces: Vec<Face>) -> Self {
        let mut store = Self {
            slots: Vec::with_capacity(faces.len()),
            edges: BTreeSet::new(),
            live: 0,
        };
        for face in faces {
            store.push(face);
        }
        store
    }

    /// How many faces are live.
    pub(super) const fn len(&self) -> usize {
        self.live
    }

    /// Adds `face` after every face there is.
    pub(super) fn push(&mut self, face: Face) {
        let number = self.slots.len();
        for edge in face.edges() {
            self.edges.insert((edge, number));
        }
        self.slots.push(Some(face));
        self.live += 1;
    }

    /// Removes the face numbered `number` and returns it; `None` when there is none.
    pub(super) fn remove(&mut self, number: usize) -> Option<Face> {
        let face = self.slots.get_mut(number)?.take()?;
        for edge in face.edges() {
            self.edges.remove(&(edge, number));
        }
        self.live -= 1;
        Some(face)
    }

    /// The face numbered `number`, if it is live.
    pub(super) fn face(&self, number: usize) -> Option<&Face> {
        self.slots.get(number)?.as_ref()
    }

    /// The live faces with their numbers, in creation order.
    pub(super) fn faces(&self) -> impl Iterator<Item = (usize, &Face)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(number, slot)| slot.as_ref().map(|face| (number, face)))
    }

    /// The number of the live face that owns the directed edge `edge`.
    pub(super) fn owner(&self, edge: (usize, usize)) -> Option<usize> {
        self.edges
            .range((edge, 0)..=(edge, usize::MAX))
            .next_back()
            .map(|&(_, number)| number)
    }

    /// Closes the holes the removed faces left once they outnumber the live ones, so that
    /// walking the store stays proportional to the hull. The faces keep their order and are
    /// numbered again.
    pub(super) fn compact_if_sparse(&mut self) {
        if self.slots.len() <= 2 * self.live + 64 {
            return;
        }
        let faces: Vec<Face> = std::mem::take(&mut self.slots)
            .into_iter()
            .flatten()
            .collect();
        *self = Self::new(faces);
    }

    /// The live faces, in creation order.
    pub(super) fn into_faces(self) -> Vec<Face> {
        self.slots.into_iter().flatten().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The four faces of a tetrahedron over `pts`, outward wound.
    fn tetrahedron(pts: &[DVec3]) -> Vec<Face> {
        vec![
            Face::new(pts, 0, 2, 1),
            Face::new(pts, 0, 1, 3),
            Face::new(pts, 1, 2, 3),
            Face::new(pts, 2, 0, 3),
        ]
    }

    fn corners() -> Vec<DVec3> {
        vec![
            DVec3::ZERO,
            DVec3::X,
            DVec3::Y,
            DVec3::Z,
            DVec3::new(1.0, 1.0, 1.0),
        ]
    }

    #[test]
    fn the_owner_of_an_edge_is_the_face_across_its_reverse() {
        let pts = corners();
        let store = FaceStore::new(tetrahedron(&pts));
        assert_eq!(store.len(), 4);
        // Face 0 winds 0 -> 2 -> 1; the face across its edge 0-2 holds 2-0: face 3.
        assert_eq!(store.owner((2, 0)), Some(3));
        assert_eq!(store.owner((0, 2)), Some(0));
        assert_eq!(store.owner((3, 3)), None);
    }

    /// The store keeps the edge owners as it goes, so a point needs no map rebuilt from
    /// every face: removing and pushing faces updates the owners in place.
    #[test]
    fn removing_and_pushing_keep_the_creation_order_and_the_owners() {
        let pts = corners();
        let mut store = FaceStore::new(tetrahedron(&pts));
        let gone = store.remove(1).expect("face 1 is live");
        assert_eq!(gone.v, [0, 1, 3]);
        assert!(store.remove(1).is_none(), "a face goes once");
        assert!(store.face(1).is_none());
        assert_eq!(store.len(), 3);
        // The edge 0-1 that face 1 owned has no owner now.
        assert_eq!(store.owner((0, 1)), None);
        store.push(Face::new(&pts, 0, 1, 4));
        let order: Vec<usize> = store.faces().map(|(number, _)| number).collect();
        assert_eq!(order, [0, 2, 3, 4]);
        assert_eq!(store.owner((0, 1)), Some(4));
        let kept = store.into_faces();
        assert_eq!(
            kept.iter().map(|f| f.v).collect::<Vec<_>>(),
            [[0, 2, 1], [1, 2, 3], [2, 0, 3], [0, 1, 4]]
        );
    }

    #[test]
    fn a_directed_edge_that_two_live_faces_carry_belongs_to_the_later_one() {
        let pts = corners();
        let mut store = FaceStore::new(vec![Face::new(&pts, 0, 1, 2)]);
        store.push(Face::new(&pts, 0, 1, 3));
        assert_eq!(store.owner((0, 1)), Some(1));
        store.remove(1);
        assert_eq!(
            store.owner((0, 1)),
            Some(0),
            "the earlier face owns it again"
        );
    }

    #[test]
    fn a_sparse_store_closes_its_holes_and_keeps_the_order() {
        let pts = corners();
        let mut store = FaceStore::new(tetrahedron(&pts));
        // Grow the store with faces that are removed at once, until it is mostly holes.
        for _ in 0..80 {
            store.push(Face::new(&pts, 1, 2, 4));
            let last = store.slots.len() - 1;
            store.remove(last);
        }
        assert_eq!(store.len(), 4);
        assert!(store.slots.len() > 80);
        store.compact_if_sparse();
        assert_eq!(store.slots.len(), 4, "the holes are gone");
        assert_eq!(
            store.faces().map(|(number, _)| number).collect::<Vec<_>>(),
            [0, 1, 2, 3]
        );
        assert_eq!(store.owner((2, 0)), Some(3));
    }

    #[test]
    fn the_cone_over_a_removed_patch_follows_its_horizon() {
        let pts = corners();
        // Removing face (0, 1, 3) leaves the three edges of its triangle: the cone over them
        // is three faces through point 4, in the order of the edges.
        let one = [Face::new(&pts, 0, 1, 3)];
        let cone = cone_over(&pts, &one, 4);
        assert_eq!(
            cone.iter().map(|f| f.v).collect::<Vec<_>>(),
            [[0, 1, 4], [1, 3, 4], [3, 0, 4]]
        );
        // Removing two faces that share the edge 1-3 leaves only the four outer edges.
        let two = [Face::new(&pts, 0, 1, 3), Face::new(&pts, 1, 2, 3)];
        let cone = cone_over(&pts, &two, 4);
        assert_eq!(
            cone.iter().map(|f| f.v).collect::<Vec<_>>(),
            [[0, 1, 4], [3, 0, 4], [1, 2, 4], [2, 3, 4]]
        );
    }
}
