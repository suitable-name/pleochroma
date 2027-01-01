//! The registry's recipes of edited mesh roughs: many edits in a row, sharing, scaling and
//! removing through a recipe.
//!
//! The registry is process-wide and the tests run in parallel, so every test works on a rough
//! of its own (a cube side or a scale no other test uses, hence ids no other test makes) and
//! asserts on its own ids; the only global it reads is a list length that is never above its
//! cap, whoever fills it. Every rough is a cube or the C-shaped fixture with inclusions of
//! twelve triangles, so each test takes a fraction of a second.

use glam::DVec3;

use super::{
    RoughBase,
    hull::{
        BUILT_EDITED_CAP, InclusionInfo, add_inclusion_meshes, add_inclusion_points,
        built_edited_copies, edited_outer, has_mesh, import_hull, import_mesh, inclusion_list,
        is_edited_built, is_registered, mesh, place_mesh, recomputed_id, remove_inclusion,
    },
    mesh::RoughMesh,
    mesh_fixture::{C_SHAPE_OBJ, CUBE_OBJ, parse_obj},
};

/// The id of the hull base `base`.
fn id_of(base: &RoughBase) -> u64 {
    let RoughBase::Hull { id, .. } = *base else {
        panic!("not a hull base");
    };
    id
}

/// The cube of side `size` whose lowest corner is `lo`, as points and triangles.
fn cube_at(lo: DVec3, size: f64) -> (Vec<DVec3>, Vec<[u32; 3]>) {
    let (mut points, tris) = parse_obj(CUBE_OBJ);
    for p in &mut points {
        *p = *p * (size / 20.0) + lo;
    }
    (points, tris)
}

/// The lowest corners of up to twenty 1 mm cubes, 4 mm apart, on a plane through the middle of
/// a cube of 40 mm or more: they never touch each other or the surface.
fn grid(count: usize) -> Vec<DVec3> {
    let mut corners = Vec::with_capacity(20);
    for y in [5.0, 9.0, 13.0, 17.0] {
        for x in [5.0, 9.0, 13.0, 17.0, 21.0] {
            corners.push(DVec3::new(x, y, 10.0));
        }
    }
    corners.truncate(count);
    corners
}

/// `base` with the 1 mm cube at `lo` added as an inclusion.
fn add_cube(base: &RoughBase, lo: DVec3) -> RoughBase {
    let (points, tris) = cube_at(lo, 1.0);
    add_inclusion_points(base, &points, &tris, 0.0).expect("the inclusion fits")
}

/// The bases that adding the first `count` cubes of the grid one after the other to `root`
/// gives, the first after one edit.
fn chain(root: RoughBase, count: usize) -> Vec<RoughBase> {
    let mut bases = Vec::with_capacity(count);
    let mut base = root;
    for lo in grid(count) {
        base = add_cube(&base, lo);
        bases.push(base);
    }
    bases
}

/// A convex cube rough of side `size`.
fn cube_rough(size: f64) -> RoughBase {
    import_hull(&cube_at(DVec3::ZERO, size).0).expect("a cube")
}

/// Inclusion edits register recipes, not roots of their own: twenty edits keep at most
/// `BUILT_EDITED_CAP` built meshes alive and every id still resolves.
#[test]
fn twenty_edits_all_resolve_and_at_most_the_cap_stay_built() {
    let bases = chain(cube_rough(40.7311), 20);
    let ids: std::collections::BTreeSet<u64> = bases.iter().map(id_of).collect();
    assert_eq!(ids.len(), 20, "every edit has an id of its own");
    // Twenty built meshes went through a list that keeps four, so the first is gone.
    let first = id_of(&bases[0]);
    assert!(!is_edited_built(first), "the first edit is no longer built");
    assert!(is_registered(first), "but its id is still registered");
    assert!(built_edited_copies() <= BUILT_EDITED_CAP);
    for (index, base) in bases.iter().enumerate() {
        let id = id_of(base);
        let mesh = mesh(id).expect("every edit still resolves");
        assert_eq!(mesh.inclusion_count(), index + 1);
        assert_eq!(inclusion_list(id).len(), index + 1);
        assert!(built_edited_copies() <= BUILT_EDITED_CAP);
    }
}

#[test]
fn an_evicted_edit_is_built_again_to_the_mesh_and_the_id_it_had() {
    let bases = chain(cube_rough(40.9127), 1);
    let first = id_of(&bases[0]);
    let before = mesh(first).expect("the first edit resolves");
    // Six edits of another rough push six built meshes through a list that keeps four.
    assert_eq!(chain(cube_rough(40.9801), 6).len(), 6);
    assert!(!is_edited_built(first), "the first edit is no longer built");
    let again = mesh(first).expect("it is built again");
    assert!(
        !std::sync::Arc::ptr_eq(&before, &again),
        "this is a new build, not the old one"
    );
    assert_eq!(*before, *again, "the same mesh, bit for bit");
    assert_eq!(recomputed_id(&bases[0]), Some(first), "the same content id");
}

/// The outer arrays (vertices, planes, tree) of a mesh rough are one copy shared by every
/// edit, so an edit costs its bodies and not a whole mesh.
///
/// Adding an inclusion to a rough that has some does not run `RoughMesh::new` (weld
/// and self-intersection phases) on its outer mesh again: `Start::outer_and_bodies` hands out the
/// recipe's `Arc`, so the mesh is the very same allocation after every further edit. Only a rough
/// read back from a saved plan (`Held::Loaded`) rebuilds its outer mesh, once, as a reload does.
#[test]
fn every_edit_of_a_rough_shares_one_outer_mesh() {
    let bases = chain(cube_rough(41.2217), 6);
    let outer = edited_outer(id_of(&bases[0])).expect("an edit has a recipe");
    for base in &bases[1..] {
        let shared = edited_outer(id_of(base)).expect("an edit has a recipe");
        assert!(std::sync::Arc::ptr_eq(&outer, &shared), "one outer mesh");
    }
}

/// The first edit of an imported mesh clones nothing of it.
#[test]
fn the_first_edit_of_a_mesh_rough_shares_the_mesh_of_its_import() {
    let (points, tris) = parse_obj(C_SHAPE_OBJ);
    let scale = 1.2347;
    let points: Vec<DVec3> = points.iter().map(|&p| p * scale).collect();
    let (root, note) = import_mesh(&points, &tris).expect("imports");
    assert_eq!(note, None);
    let (inclusion, inclusion_tris) = cube_at(DVec3::splat(2.0 * scale), 4.0 * scale);
    let edited = add_inclusion_points(&root, &inclusion, &inclusion_tris, 0.0).expect("it fits");
    let own = mesh(id_of(&root)).expect("a non-convex rough keeps its mesh");
    let outer = edited_outer(id_of(&edited)).expect("an edit has a recipe");
    assert!(
        std::sync::Arc::ptr_eq(&own, &outer),
        "the edit shares the import's mesh, no clone"
    );
}

#[test]
fn a_scaled_copy_of_an_edited_rough_resolves_after_the_edit_was_evicted() {
    let bases = chain(cube_rough(42.0731), 7);
    let first = id_of(&bases[0]);
    assert!(!is_edited_built(first), "the first edit is no longer built");
    let unscaled = mesh(first).expect("the first edit resolves");
    // Evict it again: the scaled copy must name the recipe, not a built mesh.
    let later = chain(cube_rough(42.1033), 6);
    assert_eq!(later.len(), 6);
    assert!(!is_edited_built(first), "the first edit is no longer built");
    let scaled = bases[0].try_scaled(1.07).expect("an edited rough scales");
    let copy = mesh(id_of(&scaled)).expect("the scaled copy resolves");
    assert_eq!(copy.inclusion_count(), 1);
    let ratio = copy.volume() / unscaled.volume();
    assert!(
        (ratio - 1.07_f64.powi(3)).abs() < 1e-9,
        "the volume scales with the cube of the factor: {ratio}"
    );
}

#[test]
fn removing_the_last_inclusion_gives_back_the_rough_before_the_first_add() {
    // A convex rough: the plain hull comes back under its id.
    let root = cube_rough(43.1129);
    let edited = add_cube(&root, grid(1)[0]);
    assert_ne!(edited, root);
    assert_eq!(remove_inclusion(&edited, 0), Ok(root));

    // A mesh rough: its own mesh comes back under its id.
    let (points, tris) = parse_obj(C_SHAPE_OBJ);
    let scale = 1.2619;
    let points: Vec<DVec3> = points.iter().map(|&p| p * scale).collect();
    let (root, note) = import_mesh(&points, &tris).expect("imports");
    assert_eq!(note, None);
    let (inclusion, inclusion_tris) = cube_at(DVec3::splat(2.0 * scale), 4.0 * scale);
    let edited = add_inclusion_points(&root, &inclusion, &inclusion_tris, 0.0).expect("it fits");
    assert_ne!(edited, root);
    assert_eq!(remove_inclusion(&edited, 0), Ok(root));
}

#[test]
fn removing_one_of_two_inclusions_is_adding_the_other_alone() {
    let root = cube_rough(43.3019);
    let corners = grid(2);
    let both = add_cube(&add_cube(&root, corners[0]), corners[1]);
    let only_second = add_cube(&root, corners[1]);
    let removed = remove_inclusion(&both, 0).expect("the first inclusion goes");
    assert_eq!(removed, only_second, "the same recipe, the same id");
    assert_eq!(inclusion_list(id_of(&removed)).len(), 1);
    assert_eq!(
        remove_inclusion(&both, 2),
        Err(super::HullError::NoInclusion)
    );
}

#[test]
fn the_inclusions_of_an_evicted_edit_are_listed_without_building_it() {
    let bases = chain(cube_rough(44.2013), 7);
    let first = id_of(&bases[0]);
    assert!(!is_edited_built(first), "the first edit is no longer built");
    let (points, tris) = cube_at(grid(1)[0], 1.0);
    let body = RoughMesh::new(&points, &tris).expect("a closed cube");
    let listed = inclusion_list(first);
    assert_eq!(listed, vec![InclusionInfo::of(&body)]);
    assert!(!is_edited_built(first), "listing built nothing");
}

#[test]
fn asking_whether_an_evicted_rough_has_a_mesh_builds_nothing() {
    let steps = chain(cube_rough(43.7), 6);
    let first = id_of(&steps[0]);
    assert!(!is_edited_built(first), "the first edit is no longer built");
    assert!(has_mesh(first), "an edited rough has a mesh");
    assert!(!is_edited_built(first), "asking built nothing");
}

#[test]
fn a_rough_has_a_mesh_when_its_root_has_one() {
    let convex = cube_rough(45.3117);
    let convex_scaled = convex.try_scaled(1.25).expect("a hull scales");
    let (points, tris) = parse_obj(C_SHAPE_OBJ);
    let points: Vec<DVec3> = points.iter().map(|&p| p * 1.4437).collect();
    let (c_shape, _) = import_mesh(&points, &tris).expect("imports");
    let c_scaled = c_shape.try_scaled(1.25).expect("a mesh scales");
    let edited = add_cube(&cube_rough(45.7719), grid(1)[0]);
    let edited_scaled = edited.try_scaled(1.25).expect("an edited rough scales");
    for (what, base, expected) in [
        ("convex hull without triangles", convex, false),
        ("its scaled copy", convex_scaled, false),
        ("C-shape", c_shape, true),
        ("scaled C-shape", c_scaled, true),
        ("edited", edited, true),
        ("edited, then scaled", edited_scaled, true),
    ] {
        assert_eq!(has_mesh(id_of(&base)), expected, "{what}");
    }
    assert!(!has_mesh(0xdead_beef_0000_0001), "an unknown id");

    let block = RoughBase::Block {
        x_mm: 10.0,
        y_mm: 8.0,
        z_mm: 6.0,
    };
    let cylinder = RoughBase::Cylinder {
        diameter_mm: 8.0,
        length_mm: 12.0,
        axis: crate::rough_plan::Axis::Y,
    };
    let pebble = RoughBase::Pebble {
        x_mm: 10.0,
        y_mm: 8.0,
        z_mm: 6.0,
    };
    for base in [block, cylinder, pebble] {
        assert!(!base.has_mesh(), "{base:?}");
    }
    assert!(c_shape.has_mesh());
}

/// Adding an empty list of inclusions to a mesh rough registers nothing new
/// and hands the rough's own mesh on: `add_inclusion_meshes` takes the `register_unchanged` path
/// (an `Arc::clone` of the held mesh, no copy of it), so the base is the one it was given and
/// its mesh is the very same allocation.
#[test]
fn adding_no_inclusions_to_a_mesh_rough_keeps_its_base_and_its_one_mesh() {
    let (points, tris) = parse_obj(C_SHAPE_OBJ);
    let scale = 1.3121;
    let points: Vec<DVec3> = points.iter().map(|&p| p * scale).collect();
    let (root, _) = import_mesh(&points, &tris).expect("imports");
    let before = mesh(id_of(&root)).expect("a non-convex rough keeps its mesh");
    let again = add_inclusion_meshes(&root, &[], 0.0).expect("nothing to add");
    assert_eq!(again, root, "the same rough under the same id");
    let after = mesh(id_of(&again)).expect("it still has its mesh");
    assert!(std::sync::Arc::ptr_eq(&before, &after), "one mesh, no copy");
}

/// A mesh that needs neither a scale nor a move (its hull starts at the
/// origin) is handed on as the very `Arc` it came in, not copied in full; a move or a scale
/// still builds a new mesh, and the result of each is the mesh it should be.
#[test]
fn a_mesh_that_needs_no_move_is_handed_on_without_a_copy() {
    let (points, tris) = cube_at(DVec3::ZERO, 20.0);
    let held = std::sync::Arc::new(RoughMesh::new(&points, &tris).expect("a closed cube"));

    let same = place_mesh(Some(std::sync::Arc::clone(&held)), None, DVec3::ZERO)
        .expect("no move cannot fail")
        .expect("a mesh stays a mesh");
    assert!(std::sync::Arc::ptr_eq(&held, &same), "the Arc, not a copy");

    let lo = DVec3::new(1.0, 2.0, 3.0);
    let moved = place_mesh(Some(std::sync::Arc::clone(&held)), None, lo)
        .expect("a move of a cube works")
        .expect("a mesh stays a mesh");
    assert!(
        !std::sync::Arc::ptr_eq(&held, &moved),
        "a move builds a new mesh"
    );
    assert_eq!(
        *moved,
        held.translated(-lo).expect("the same move"),
        "the moved mesh is the translated one"
    );

    let scaled = place_mesh(Some(std::sync::Arc::clone(&held)), Some(2.0), DVec3::ZERO)
        .expect("a scale of a cube works")
        .expect("a mesh stays a mesh");
    assert!(
        !std::sync::Arc::ptr_eq(&held, &scaled),
        "a scale builds a new mesh"
    );
    assert_eq!(*scaled, held.scaled(2.0).expect("the same scale"));

    assert_eq!(
        place_mesh(None, Some(2.0), lo),
        Ok(None),
        "no mesh stays none"
    );
}
