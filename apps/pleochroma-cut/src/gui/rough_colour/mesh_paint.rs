//! Painting the polished windows on the 3D mesh of the Rough Planner's rough view.
//!
//! The wizard's Surfaces step paints on the photo (a brush back-projected through each pixel's
//! first mesh hit). This module is the same brush on the 3D view: a click in the view becomes a
//! ray in the rough frame (built by the planner's zoning view), the first hit of that ray
//! on the mesh is a triangle, and the brush paints the triangles around the hit point that face
//! the same way. The painted triangles go into the wizard's one set of window triangles
//! (`State::windows`, which `fitwork::surface_map` turns into the `SurfaceMap`), so the photo
//! brush and the mesh brush edit the same set.
//!
//! Window-free: rays, meshes and triangle numbers only.

use glam::DVec3;
use pleochroma_cut_core::rough_plan::shape::RoughMesh;

/// A brush this share of the mesh's extent wide is what a brush radius of one working pixel
/// paints, so the default 4 px brush covers about 2 % of the rough.
const EXTENT_PER_BRUSH_PIXEL: f64 = 0.005;

/// The triangles of a brush must face the surface it landed on to within this cosine.
const MIN_FACING: f64 = 0.3;

/// A ray in the rough's frame (the frame of the mesh), mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshRay {
    /// Where the ray starts.
    pub origin: DVec3,
    /// Its direction (not necessarily a unit vector).
    pub dir: DVec3,
}

/// The brush radius in millimetres for the wizard's brush radius (working pixels) on a mesh
/// `extent_mm` across. At least a tenth of a millimetre, so a tiny rough still paints.
#[must_use]
pub fn brush_radius_mm(radius_px: f64, extent_mm: f64) -> f64 {
    let radius = if radius_px.is_finite() {
        radius_px.max(0.5)
    } else {
        4.0
    };
    let extent = if extent_mm.is_finite() && extent_mm > 0.0 {
        extent_mm
    } else {
        10.0
    };
    (radius * extent * EXTENT_PER_BRUSH_PIXEL).max(0.1)
}

/// The centre of every triangle of the rough's own surface, sorted by the centre's x; an
/// inclusion is never painted.
///
/// Built once per mesh, so a brush click looks at the triangles whose centre is within the
/// radius along x only, not at every triangle of the mesh.
#[derive(Debug, Clone)]
pub struct PickIndex {
    centres: Vec<DVec3>,
    /// `(centre x, triangle)`, ascending by x then by triangle.
    by_x: Vec<(f64, u32)>,
}

impl PickIndex {
    /// The index of `mesh`.
    #[must_use]
    pub fn new(mesh: &RoughMesh) -> Self {
        let vertices = mesh.vertices();
        // The outer triangles come first, so their numbers are those of the whole mesh.
        let centres: Vec<DVec3> = mesh
            .outer_triangles()
            .iter()
            .map(|tri| {
                let [a, b, c] = tri.map(|i| vertices[i as usize]);
                (a + b + c) / 3.0
            })
            .collect();
        let mut by_x: Vec<(f64, u32)> = (0_u32..).zip(&centres).map(|(i, c)| (c.x, i)).collect();
        by_x.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        Self { centres, by_x }
    }

    /// The triangles whose centre x lies in `lo..=hi`, in the index's order.
    fn candidates(&self, lo: f64, hi: f64) -> impl Iterator<Item = u32> + '_ {
        let start = self.by_x.partition_point(|(x, _)| *x < lo);
        self.by_x[start..]
            .iter()
            .take_while(move |(x, _)| *x <= hi)
            .map(|(_, i)| *i)
    }
}

/// The triangles a brush of `radius_mm` paints for a click along `ray`.
///
/// The triangle the ray hits first, and every triangle whose centre lies within the radius of
/// the hit point, close to the hit triangle's plane and facing the same way (so the brush does
/// not reach through a thin stone to its back). Only the rough's own surface is painted; an
/// inclusion is never painted. Ascending triangle numbers; empty when the ray misses. `index`
/// is [`PickIndex::new`] of `mesh`.
#[must_use]
pub fn triangles_under_brush(
    mesh: &RoughMesh,
    index: &PickIndex,
    ray: &MeshRay,
    radius_mm: f64,
) -> Vec<u32> {
    if !(ray.dir.is_finite() && ray.origin.is_finite() && ray.dir.length() > 0.0) {
        return Vec::new();
    }
    let Some(hit) = mesh.first_hit(ray.origin, ray.dir, 0.0) else {
        return Vec::new();
    };
    let point = ray.origin + ray.dir * hit.t;
    let radius = radius_mm.max(0.0);
    let mut out = vec![hit.triangle];
    for triangle in index.candidates(point.x - radius, point.x + radius) {
        if triangle == hit.triangle {
            continue;
        }
        let at = triangle as usize;
        let Some(centre) = index.centres.get(at) else {
            continue;
        };
        let normal = mesh.triangle_plane(triangle).0;
        if (*centre - point).length() <= radius
            && normal.dot(hit.normal) >= MIN_FACING
            && hit.normal.dot(*centre - point).abs() <= 0.5 * radius
        {
            out.push(triangle);
        }
    }
    out.sort_unstable();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_colour::wizard::{
        fitwork::{SurfaceChoice, surface_map},
        test_fixtures::{cube, cube_at},
    };
    use std::sync::Arc;

    /// The production call with an index built for the mesh (shadows the glob import).
    fn triangles_under_brush(mesh: &RoughMesh, ray: &MeshRay, radius_mm: f64) -> Vec<u32> {
        super::triangles_under_brush(mesh, &PickIndex::new(mesh), ray, radius_mm)
    }

    /// The indexed brush paints exactly the triangles a scan of every outer triangle would, and
    /// the index offers only the triangles within the radius along x.
    #[test]
    fn the_pick_index_gives_what_a_full_scan_gives_and_looks_at_few_triangles() {
        for mesh in [Arc::unwrap_or_clone(cube()), cube_with_inclusion()] {
            check_index_against_a_scan(&mesh);
        }
    }

    fn check_index_against_a_scan(mesh: &RoughMesh) {
        let index = PickIndex::new(mesh);
        for (ray, radius) in [
            (ray_at_plus_z(1.0, -1.0), 0.01),
            (ray_at_plus_z(1.0, -1.0), 20.0),
            (ray_at_plus_z(4.5, 0.0), 6.0),
            (ray_at_plus_z(-3.0, 2.0), 3.0),
        ] {
            let hit = mesh.first_hit(ray.origin, ray.dir, 0.0).expect("a hit");
            let point = ray.origin + ray.dir * hit.t;
            let mut scanned = vec![hit.triangle];
            for (i, tri) in (0_u32..).zip(mesh.outer_triangles().iter()) {
                let [a, b, c] = tri.map(|v| mesh.vertices()[v as usize]);
                let centre = (a + b + c) / 3.0;
                let normal = mesh.triangle_plane(i).0;
                if i != hit.triangle
                    && (centre - point).length() <= radius
                    && normal.dot(hit.normal) >= MIN_FACING
                    && hit.normal.dot(centre - point).abs() <= 0.5 * radius
                {
                    scanned.push(i);
                }
            }
            scanned.sort_unstable();
            assert_eq!(
                super::triangles_under_brush(mesh, &index, &ray, radius),
                scanned
            );
        }
        let looked_at = index.candidates(4.9, 5.1).count();
        assert!(looked_at < 12, "{looked_at} of 12 triangles looked at");
    }

    #[test]
    fn the_brush_never_paints_an_inclusion_under_the_surface() {
        let mesh = cube_with_inclusion();
        assert_eq!(mesh.triangles().len(), 24);
        assert_eq!(mesh.outer_triangles().len(), 12);
        let top: Vec<u32> = top_face(&mesh).into_iter().filter(|&t| t < 12).collect();
        assert_eq!(top.len(), 2);
        let small = triangles_under_brush(&mesh, &ray_at_plus_z(1.0, -1.0), 4.0);
        assert!(small.iter().all(|&t| t < 12), "{small:?}");
        let large = triangles_under_brush(&mesh, &ray_at_plus_z(1.0, -1.0), 20.0);
        assert_eq!(large, top);
    }
    use pleochroma_cut_core::rough_plan::colour_fit::forward::SurfaceClass;
    use std::collections::BTreeSet;

    /// The cube of edge 10 mm with a small one inside, its top 0.3 mm under the +z face.
    fn cube_with_inclusion() -> RoughMesh {
        let inner = Arc::unwrap_or_clone(cube_at(0.4, DVec3::new(0.0, 0.0, 4.3)));
        RoughMesh::with_inclusions(&cube(), &[inner]).expect("it lies inside")
    }

    /// The triangles of the +z face, found by their planes (the mesh may number them its own way).
    fn top_face(mesh: &RoughMesh) -> Vec<u32> {
        (0..u32::try_from(mesh.triangles().len()).expect("test mesh has few triangles"))
            .filter(|&t| mesh.triangle_plane(t).0.z > 0.9)
            .collect()
    }

    fn ray_at_plus_z(x: f64, y: f64) -> MeshRay {
        MeshRay {
            origin: DVec3::new(x, y, 20.0),
            dir: DVec3::NEG_Z,
        }
    }

    #[test]
    fn a_ray_that_misses_paints_nothing() {
        let mesh = cube();
        assert_eq!(
            triangles_under_brush(&mesh, &ray_at_plus_z(50.0, 0.0), 2.0),
            [] as [u32; 0]
        );
        let degenerate = MeshRay {
            origin: DVec3::ZERO,
            dir: DVec3::ZERO,
        };
        assert_eq!(
            triangles_under_brush(&mesh, &degenerate, 2.0),
            [] as [u32; 0]
        );
    }

    #[test]
    fn a_small_brush_paints_the_hit_triangle_and_a_big_one_the_whole_face_but_no_other() {
        let mesh = cube();
        let top = top_face(&mesh);
        assert_eq!(top.len(), 2);
        let small = triangles_under_brush(&mesh, &ray_at_plus_z(1.0, -1.0), 0.01);
        assert_eq!(small.len(), 1);
        assert!(top.contains(&small[0]), "hit {small:?}");
        let face = triangles_under_brush(&mesh, &ray_at_plus_z(1.0, -1.0), 20.0);
        assert_eq!(face, top, "both +z triangles, nothing of the other faces");
    }

    #[test]
    fn a_brush_does_not_reach_the_faces_around_the_corner() {
        let mesh = cube();
        // A click on the +z face next to the +x edge, with a brush wider than the distance to
        // the +x face: the +x triangles face another way and stay unpainted.
        let near_edge = triangles_under_brush(&mesh, &ray_at_plus_z(4.5, 0.0), 6.0);
        let top = top_face(&mesh);
        assert!(near_edge.iter().all(|t| top.contains(t)), "{near_edge:?}");
    }

    #[test]
    fn the_brush_radius_follows_the_extent_and_has_a_floor() {
        assert!((brush_radius_mm(4.0, 100.0) - 2.0).abs() < 1e-12);
        assert!((brush_radius_mm(8.0, 100.0) - 4.0).abs() < 1e-12);
        assert!((brush_radius_mm(4.0, 1.0) - 0.1).abs() < 1e-12, "floor");
        assert!(brush_radius_mm(f64::NAN, f64::NAN) > 0.0);
    }

    #[test]
    fn mesh_painted_triangles_become_polished_windows_in_the_surface_map() {
        let mesh = cube();
        // The wizard keeps the painted triangles in one ordered set; a mesh click adds to it
        // exactly like a photo click does (`State::paint_triangles`).
        let mut windows: BTreeSet<u32> = BTreeSet::new();
        let painted = triangles_under_brush(&mesh, &ray_at_plus_z(0.0, 0.0), 20.0);
        windows.extend(painted.iter().copied());
        let list: Vec<u32> = windows.iter().copied().collect();
        let map = surface_map(SurfaceChoice::Frosted(0.2), None, &list);
        let frosted = SurfaceClass::Frosted { roughness: 0.2 };
        for t in 0..u32::try_from(mesh.triangles().len()).expect("test mesh has few triangles") {
            let expected = if painted.contains(&t) {
                SurfaceClass::Polished
            } else {
                frosted
            };
            assert_eq!(map.class_of(t), expected, "triangle {t}");
        }
        assert_eq!(painted, top_face(&mesh));
        // Erasing takes the override away again.
        for t in &painted {
            windows.remove(t);
        }
        let list: Vec<u32> = windows.iter().copied().collect();
        let map = surface_map(SurfaceChoice::Frosted(0.2), None, &list);
        assert_eq!(map.class_of(painted[0]), frosted);
    }
}
