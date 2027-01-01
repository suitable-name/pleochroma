//! The work the mesh queries do: how many rays, tree builds and polygon buffers a query costs.

use std::collections::BTreeSet;

use glam::DVec3;

use super::{
    CUT_SHIFT_FRACTION, INTERSECTION_LIMIT, MeshError, RAYS_CAST, RoughMesh,
    build::weld_cell,
    geometry::{BVH_BUILDS, bounds_of},
    majority,
    volume::PRUNE_SLACK_FRACTION,
};
use crate::rough_plan::shape::mesh_fixture::{C_SHAPE_OBJ, CUBE_OBJ, icosphere, parse_obj};

/// The rays `contains_point` has cast on this thread so far.
fn rays() -> usize {
    RAYS_CAST.with(std::cell::Cell::get)
}

/// The rays `contains_point(p)` casts, and its answer.
fn cast_for(mesh: &RoughMesh, p: DVec3) -> (usize, bool) {
    let before = rays();
    let inside = mesh.contains_point(p);
    (rays() - before, inside)
}

/// A point the first two rays agree on costs two rays (a point inside, a point in the
/// air of a notch, a point outside the box none); only a disagreement casts the third. The
/// point `(0, 5, 10)` on the face `x = 0` of a cube has one ray going in and one going out.
#[test]
fn contains_point_casts_two_rays_and_a_third_only_on_a_disagreement() {
    let (points, tris) = parse_obj(CUBE_OBJ);
    let cube = RoughMesh::new(&points, &tris).expect("a cube");
    assert_eq!(cast_for(&cube, DVec3::splat(10.0)), (2, true));
    assert_eq!(cast_for(&cube, DVec3::splat(-5.0)), (0, false));
    let (points, tris) = parse_obj(C_SHAPE_OBJ);
    let notched = RoughMesh::new(&points, &tris).expect("a C");
    assert_eq!(cast_for(&notched, DVec3::new(15.0, 10.0, 10.0)), (2, false));
    let (cast, _) = cast_for(&cube, DVec3::new(0.0, 5.0, 10.0));
    assert_eq!(
        cast, 3,
        "the first two rays disagree on a point of the face"
    );
}

/// The bounds of the vertices under node `index` of the mesh's tree.
fn bounds_under(mesh: &RoughMesh, index: usize) -> (DVec3, DVec3) {
    let node = &mesh.bvh[index];
    if node.count > 0 {
        let leaf = &mesh.order[node.first as usize..(node.first + node.count) as usize];
        return bounds_of(leaf.iter().flat_map(|&t| mesh.corners(t)));
    }
    let (left_lo, left_hi) = bounds_under(mesh, node.first as usize);
    let (right_lo, right_hi) = bounds_under(mesh, node.first as usize + 1);
    (left_lo.min(right_lo), left_hi.max(right_hi))
}

/// A shifted tree is the tree of the shifted vertices: every node box of a translated
/// mesh equals, bit for bit, the bounds of the moved vertices under it, as a fresh build gives.
#[test]
fn the_node_boxes_of_a_translated_mesh_are_those_of_its_moved_vertices() {
    let (points, tris) = parse_obj(C_SHAPE_OBJ);
    let mesh = RoughMesh::new(&points, &tris).expect("a C");
    let moved = mesh
        .translated(DVec3::new(3.5, -2.25, 100.1))
        .expect("moves");
    let bits = |v: DVec3| v.to_array().map(f64::to_bits);
    for index in 0..moved.bvh.len() {
        let (lo, hi) = bounds_under(&moved, index);
        assert_eq!(bits(moved.bvh[index].min), bits(lo), "node {index}");
        assert_eq!(bits(moved.bvh[index].max), bits(hi), "node {index}");
    }
    assert!(moved.bvh.len() > 1, "a tree with inner nodes was checked");
}

/// A cube 1e14 mm from the origin builds and welds to the cube's eight vertices (an
/// absolute weld grid is far past `i64` there and puts every vertex into one cell).
#[test]
fn a_cube_a_hundred_billion_kilometres_away_builds_and_welds() {
    let (points, tris) = parse_obj(CUBE_OBJ);
    let near = RoughMesh::new(&points, &tris).expect("a cube");
    let far: Vec<DVec3> = points.iter().map(|&p| p + DVec3::splat(1.0e14)).collect();
    let mesh = RoughMesh::new(&far, &tris).expect("the far cube builds");
    assert_eq!(mesh.vertices().len(), near.vertices().len());
    assert_eq!(mesh.vertices().len(), 8);
    assert!((mesh.volume() - 8000.0).abs() < 1.0, "{}", mesh.volume());
}

/// The BVH builds this thread has done so far.
fn builds() -> usize {
    BVH_BUILDS.with(std::cell::Cell::get)
}

/// Two equal answers decide the vote, so the third ray (one more BVH traversal for every
/// `Clear` or `Air` cell) is never cast; it is asked for only when the first two disagree.
#[test]
fn the_third_ray_is_cast_only_when_the_first_two_disagree() {
    for answer in [false, true] {
        let mut asked = false;
        let result = majority(answer, answer, || {
            asked = true;
            !answer
        });
        assert_eq!(result, answer);
        assert!(!asked, "a third ray was cast after two equal answers");
    }
    for third in [false, true] {
        let mut asked = false;
        let result = majority(true, false, || {
            asked = true;
            third
        });
        assert!(asked, "the first two disagree: the third ray decides");
        assert_eq!(result, third);
    }
}

/// `new` builds one BVH (the self-intersection check, the shell orientation and the
/// mesh share it), and a pure shift builds none: it moves the boxes of the tree it has.
#[test]
fn building_a_mesh_builds_one_tree_and_moving_it_builds_none() {
    let (points, tris) = parse_obj(CUBE_OBJ);
    let before = builds();
    let mesh = RoughMesh::new(&points, &tris).expect("a cube");
    assert_eq!(builds() - before, 1, "`new` builds the tree once");

    let before = builds();
    let moved = mesh.translated(DVec3::new(3.0, -2.0, 7.5)).expect("moves");
    assert_eq!(builds() - before, 0, "a shift keeps the tree");
    assert_eq!(moved.vertices().len(), mesh.vertices().len());

    let before = builds();
    let both = mesh
        .scaled_and_translated(2.0, DVec3::splat(1.0))
        .expect("builds");
    assert_eq!(builds() - before, 1, "scaling and moving is one build");
    assert_eq!(both.vertices().len(), mesh.vertices().len());
}

/// `volume_within` and `clipped_surface` take the clipped triangles from one reused
/// buffer pair instead of collecting a `Vec` per surviving triangle: over a sphere of about a
/// thousand triangles the callback sees two buffers at most.
#[test]
fn clipped_triangles_are_handed_out_from_two_reused_buffers() {
    let (points, tris) = icosphere(3, 10.0);
    let mesh = RoughMesh::new(&points, &tris).expect("a sphere");
    let (lo, hi) = mesh.bounds();
    let origin = (lo + hi) * 0.5;
    let cuts = mesh.effective_cuts(&[(DVec3::X, 0.5)], origin);
    let mut buffers = BTreeSet::new();
    let mut calls = 0_usize;
    mesh.for_each_clipped(origin, &cuts, |polygon| {
        calls += 1;
        buffers.insert(polygon.as_ptr().addr());
    });
    assert!(
        calls > 400,
        "only {calls} polygons: the path was not reached"
    );
    assert!(
        buffers.len() <= 2,
        "{} different buffers for {calls} polygons",
        buffers.len()
    );
}

/// One crossing reads "in 1 place", several "in 2 places"; the search stops at its limit.
#[test]
fn the_crossing_message_counts_places_in_the_right_number() {
    let text = |count| {
        MeshError::SelfIntersecting {
            count,
            first_at: [0; 3],
        }
        .to_string()
    };
    assert!(text(1).contains("in 1 place,"), "{}", text(1));
    assert!(text(2).contains("in 2 places,"), "{}", text(2));
    assert!(
        text(INTERSECTION_LIMIT).contains(&format!("at least {INTERSECTION_LIMIT} places")),
        "{}",
        text(INTERSECTION_LIMIT)
    );
}

/// The module documentation names every submodule of the mesh module (not only four of
/// eight).
#[test]
fn the_module_documentation_names_every_submodule() {
    let source = include_str!("../mesh.rs");
    let docs: String = source
        .lines()
        .filter(|line| line.starts_with("//!"))
        .collect::<Vec<_>>()
        .join(" ");
    let modules: Vec<&str> = source
        .lines()
        .filter_map(|line| line.strip_prefix("mod ")?.strip_suffix(';'))
        .filter(|name| !name.starts_with("tests"))
        .collect();
    assert!(modules.len() >= 9, "only {modules:?} found");
    for name in modules {
        assert!(
            docs.contains(&format!("`{name}`")),
            "the module list of the documentation lacks `{name}`"
        );
    }
}

/// The pruning slack of the volume walk is ten times the cut shift, as its documentation
/// says (it is one named constant, where the code had the literal twice).
#[test]
fn the_pruning_slack_is_ten_cut_shifts() {
    assert!((PRUNE_SLACK_FRACTION / CUT_SHIFT_FRACTION - 10.0).abs() < 1e-9);
}

/// The weld grid is counted from the mesh's lowest corner, so a mesh 1e14 mm from the
/// origin (an absolute cell would be about 5e19, past `i64`, and every vertex would share one
/// cell and be scanned for every new vertex) gets distinct small cells.
#[test]
fn the_weld_cell_is_measured_from_the_lowest_corner() {
    let low = DVec3::splat(1.0e14);
    let quantum = 2.0e-6;
    let near = weld_cell(low, low, quantum);
    let far = weld_cell(low + DVec3::new(20.0, 0.0, 0.0), low, quantum);
    assert_eq!(near, [0, 0, 0]);
    assert_ne!(near, far);
    assert!(far[0] > 0 && far[0] < 100_000_000, "{far:?}");
}

/// A ray with a zero direction component whose origin lies on the plane of a slab of the
/// mesh's boxes still finds the surface (`0 * inf` is `NaN` in the plain slab test, which skipped
/// the node).
#[test]
fn a_ray_along_the_plane_of_a_face_still_finds_the_surface() {
    let (points, tris) = parse_obj(CUBE_OBJ);
    let mesh = RoughMesh::new(&points, &tris).expect("a cube");
    let hit = mesh
        .first_hit(DVec3::new(0.0, 10.0, -5.0), DVec3::Z, 0.0)
        .expect("the ray along the face x = 0 meets the face z = 0");
    assert!((hit.t - 5.0).abs() < 1e-9, "{}", hit.t);
}

/// A traversal stack that is full must not drop both children (a missed triangle
/// reads as `Clear` instead of `Crossing`) in any build: a tree deeper than the stack is
/// still walked completely, every leaf once.
#[test]
fn a_tree_deeper_than_the_traversal_stack_is_walked_completely() {
    use super::{BvhNode, STACK, geometry::walk_with};

    let depth = STACK + 12;
    let leaf = BvhNode {
        count: 1,
        ..BvhNode::EMPTY
    };
    // Node 0 is the root; the inner node of level k is node 2k + 1 and the leaf beside it is
    // node 2k + 2. The inner child is the left one, so the leaves wait on the stack.
    let mut nodes = vec![leaf; 2 * depth + 3];
    for level in 0..=depth {
        let index = if level == 0 { 0 } else { 2 * level - 1 };
        let first = u32::try_from(index + 1 + usize::from(index > 0)).expect("small");
        nodes[index] = BvhNode {
            first,
            count: 0,
            ..BvhNode::EMPTY
        };
    }
    let mut leaves = 0_usize;
    walk_with(
        &nodes,
        &[0],
        (),
        |_, ()| Some(()),
        |_, ()| {
            leaves += 1;
            true
        },
    );
    // `depth + 1` inner nodes leave `depth + 2` leaves.
    assert_eq!(leaves, depth + 2);
}

/// The BVH a build produces never gets deeper than `MAX_BVH_DEPTH` (which is below the
/// traversal stack), even for the input that maximises depth (thousands of triangles with
/// tied centroids), and a walk over it finds every triangle a brute-force box test finds.
#[test]
fn the_bvh_depth_stays_within_the_bound_and_the_walk_matches_brute_force() {
    use super::{
        MAX_BVH_DEPTH, STACK,
        geometry::{build_bvh, walk},
    };

    const { assert!(MAX_BVH_DEPTH < STACK) };
    let count = 3000_u32;
    let mut verts = Vec::new();
    let mut tris = Vec::new();
    for i in 0..count {
        // Seven distinct x positions: almost every centroid is tied with hundreds of others.
        let x = f64::from(i % 7);
        let base = u32::try_from(verts.len()).expect("small");
        verts.extend([
            DVec3::new(x, 0.0, 0.0),
            DVec3::new(x + 0.1, 0.0, 0.0),
            DVec3::new(x, 0.1, 0.0),
        ]);
        tris.push([base, base + 1, base + 2]);
    }
    let (nodes, order) = build_bvh(&verts, &tris);
    let mut deepest = 0_usize;
    let mut pending = vec![(0_usize, 1_usize)];
    while let Some((index, level)) = pending.pop() {
        deepest = deepest.max(level);
        let node = &nodes[index];
        if node.count == 0 {
            pending.push((node.first as usize, level + 1));
            pending.push((node.first as usize + 1, level + 1));
        }
    }
    assert!(deepest <= MAX_BVH_DEPTH, "depth {deepest}");

    let (lo, hi) = (DVec3::new(2.5, -1.0, -1.0), DVec3::new(4.5, 1.0, 1.0));
    let overlaps = |min: DVec3, max: DVec3| min.cmple(hi).all() && max.cmpge(lo).all();
    let tri_overlaps = |t: u32| {
        let (min, max) = bounds_of(tris[t as usize].iter().map(|&v| verts[v as usize]));
        overlaps(min, max)
    };
    let mut walked = BTreeSet::new();
    walk(
        &nodes,
        &order,
        |node| overlaps(node.min, node.max),
        |t| {
            if tri_overlaps(t) {
                walked.insert(t);
            }
            true
        },
    );
    let brute: BTreeSet<u32> = (0..count).filter(|&t| tri_overlaps(t)).collect();
    assert!(!brute.is_empty());
    assert_eq!(walked, brute);
}
