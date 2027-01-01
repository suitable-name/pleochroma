//! Tests of the private edit steps of [`super`].

use super::*;
use crate::rough_plan::shape::{
    hull::{import_mesh, mesh},
    mesh_fixture::{C_SHAPE_OBJ, parse_obj},
};

/// `register_unchanged` hands the held mesh on as the same allocation. The
/// registry entry is new (the extents differ from the import's, so the id is new), so
/// `register_root` stores what it is given: the registered mesh is the held `Arc` and the only
/// new owner is the registered shape (a full copy would be another allocation and leave the
/// count where it was).
#[test]
fn register_unchanged_shares_the_held_mesh_with_the_new_entry() {
    let (points, tris) = parse_obj(C_SHAPE_OBJ);
    let points: Vec<DVec3> = points.iter().map(|&p| p * 1.4417).collect();
    let (root, _) = import_mesh(&points, &tris).expect("imports");
    let (shape, extents) = hull_of(&root).expect("a registered hull");
    let held = shape.mesh.clone().expect("a non-convex rough has a mesh");
    drop(shape);
    let start = Start {
        parts: Parts::of(&lookup_shape(&root)),
        held: Held::Plain(Arc::clone(&held)),
    };
    let moved_extents = extents + DVec3::splat(0.5);
    let before = Arc::strong_count(&held);

    let registered = register_unchanged(&start, moved_extents, &root).expect("registers");

    let RoughBase::Hull { id, .. } = registered else {
        panic!("not a hull base");
    };
    assert_ne!(registered, root, "the extents made a new entry");
    let stored = mesh(id).expect("the new entry has its mesh");
    assert!(Arc::ptr_eq(&stored, &held), "the held mesh, not a copy");
    drop(stored);
    assert_eq!(
        Arc::strong_count(&held),
        before + 1,
        "one new owner: the registered shape"
    );
}

/// The registered shape of the hull base `base`.
fn lookup_shape(base: &RoughBase) -> Arc<HullShape> {
    hull_of(base).expect("a registered hull").0
}
