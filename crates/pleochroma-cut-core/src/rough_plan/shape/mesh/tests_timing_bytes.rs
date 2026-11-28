//! Byte counts of a mesh for the timing tool of the inclusion edits
//! (`shape/tests_timing_inclusion.rs`). The fields of a mesh are private to the mesh module, so
//! the counts live here, in a child of it.

use std::mem::size_of;

use glam::DVec3;

use super::{BvhNode, RoughMesh};

impl RoughMesh {
    /// The bytes held by the arrays of this mesh and, one by one, of its inclusions: the
    /// vertices, triangles, planes, tree nodes, tree order and shell marks, by capacity.
    pub(in crate::rough_plan::shape) fn array_bytes(&self) -> usize {
        let own = self.verts.capacity() * size_of::<DVec3>()
            + self.tris.capacity() * size_of::<[u32; 3]>()
            + self.planes.capacity() * size_of::<(DVec3, f64)>()
            + self.bvh.capacity() * size_of::<BvhNode>()
            + self.order.capacity() * size_of::<u32>()
            + self.inclusion_shells.capacity() * size_of::<u32>();
        own + self.inclusions.iter().map(Self::array_bytes).sum::<usize>()
    }

    /// The bytes of the arrays that describe the rough's own surface only: its vertices, its
    /// triangles and the plane of each triangle, without the inclusions and without the tree.
    ///
    /// A mesh with an inclusion holds exactly these values again, bit for bit, in the front of
    /// its arrays.
    pub(in crate::rough_plan::shape) fn outer_surface_bytes(&self) -> usize {
        let triangles = self.outer_triangles();
        size_of_val(self.outer_vertices())
            + size_of_val(triangles)
            + triangles.len() * size_of::<(DVec3, f64)>()
    }
}
