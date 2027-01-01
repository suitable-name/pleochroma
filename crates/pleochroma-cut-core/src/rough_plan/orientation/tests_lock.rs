//! Tests of Lock (a kept stone's piece becomes an inclusion shell of the rough) and of the
//! one-pose re-scale. The fixtures are those of `tests_search.rs`.

use glam::DVec3;

use super::{
    LOCKED_FIRST_NOTE, LockError, ShellFault,
    lock::shell_error,
    locked_corners, locked_shell, locked_shell_around, rough_with_locked_pieces, stone_corners_mm,
    tests_search::{apart, block_model, stone_at_origin},
};
use crate::rough_plan::{
    PlacedStone, RoughBase, RoughModel,
    fit::{StonePose, rescale_pose},
    plan::{PlanInput, PlanPath, plan},
    shape::{
        InclusionFault, MeshError, ShapeError,
        mesh_fixture::{C_SHAPE_OBJ, box_hull, import_obj},
    },
    tests::{box_design, settings_with},
};

#[test]
fn locking_a_stone_on_a_block_replans_on_the_shaped_path_and_keeps_its_piece_out() {
    let settings = settings_with(1, 0.0, 0.0, 1.0);
    let model = block_model(6.0, 6.0, 6.0);
    let locked_stone = stone_at_origin(2.0);

    let locked = rough_with_locked_pieces(&model, &[locked_stone], &[]).expect("the piece locks");
    assert!(
        locked.offset_mm.iter().all(|v| v.abs() < 1e-9),
        "{:?}",
        locked.offset_mm
    );
    assert!(matches!(locked.model.base, RoughBase::Hull { .. }));
    let designs = [box_design(1)];
    let input = PlanInput {
        model: &locked.model,
        settings: &settings,
        designs: &designs,
        hulls: &[],
    };
    assert_eq!(input.path(), PlanPath::Shaped);
    let replanned = plan(&input, &mut |_| true).expect("not cancelled");
    assert_ne!(replanned, [] as [crate::rough_plan::types::RoughLayout; 0]);
    for stone in &replanned[0].stones {
        assert!(
            apart(stone, &locked_stone, 1e-3),
            "{stone:?} meets {locked_stone:?}"
        );
    }
    assert!(LOCKED_FIRST_NOTE.contains("cut first"));

    // The shell is the piece: a box (eight corners) of the piece's size, less the inset.
    let halfspaces = model.halfspaces().expect("halfspaces");
    let shell = locked_shell(&locked_stone, &halfspaces, [0.0; 3]).expect("a solid");
    assert_eq!(shell.vertices().len(), 8);

    // Nothing locked: the model is returned as it is.
    let unchanged = rough_with_locked_pieces(&model, &[], &[]).expect("nothing to lock");
    assert_eq!(unchanged.model, model);
}

/// The piece `[5, 15] x [0, 10] x [0, 20]` of the C-shaped scan, which holds part of the notch.
fn piece_beside_the_notch() -> PlacedStone {
    PlacedStone {
        piece_origin_mm: [5.0, 0.0, 0.0],
        piece_size_mm: [10.0, 10.0, 20.0],
        pose: StonePose {
            center_mm: [7.5, 2.5, 10.0],
            ..stone_at_origin(2.0).pose
        },
        ..stone_at_origin(2.0)
    }
}

/// A piece beside a notch of a scan is locked with a shell clipped to the material, not
/// refused with `InclusionReachesSurface`.
#[test]
fn locking_a_piece_beside_a_notch_clips_the_shell_to_the_material() {
    // The C-shaped scan: a 20 mm cube less the notch `x > 10, 5 < y < 15`. The piece holds part of
    // the notch: air its shell must not contain.
    let model = RoughModel::new(import_obj(C_SHAPE_OBJ), Vec::new());
    let stone = piece_beside_the_notch();
    let inside = vec![DVec3::new(6.0, 1.0, 9.0), DVec3::new(9.0, 4.0, 11.0)];
    let locked = rough_with_locked_pieces(&model, &[stone], &[inside]).expect("the piece locks");
    assert_eq!(locked.model.inclusion_count(), 1);
    // The shell is the part of the piece in the material: it ends at the notch's walls.
    let halfspaces = model.halfspaces().expect("halfspaces");
    let mesh = model.mesh().expect("the scan keeps its mesh");
    let shell = locked_shell_around(&stone, &halfspaces, [0.0; 3], Some(mesh.as_ref()), &[])
        .expect("a solid");
    let (lo, hi) = shell.bounds();
    assert!(hi.x <= 10.0 && hi.y <= 5.0, "{hi}");
    assert!(lo.x >= 5.0 - 1e-6 && lo.y >= -1e-6, "{lo}");
    // Without the mesh the shell is the whole piece, which the mesh refuses.
    let whole = locked_shell(&stone, &halfspaces, [0.0; 3]).expect("a solid");
    assert!(whole.bounds().1.x > 14.0);
}

/// A clipped shell holds every corner of the stone, or the lock is refused.
#[test]
fn a_shell_that_knows_the_stone_holds_it_or_the_lock_is_refused() {
    // The same piece beside the notch. A stone whose corners lie in the material is held by the
    // clipped shell; a corner in the notch (air) makes the wall that clips the shell pass
    // through the stone, and the lock is refused.
    let model = RoughModel::new(import_obj(C_SHAPE_OBJ), Vec::new());
    let stone = piece_beside_the_notch();
    let halfspaces = model.halfspaces().expect("halfspaces");
    let mesh = model.mesh().expect("the scan keeps its mesh");
    let inside = [DVec3::new(6.0, 1.0, 9.0), DVec3::new(9.0, 4.0, 11.0)];
    let shell = locked_shell_around(&stone, &halfspaces, [0.0; 3], Some(mesh.as_ref()), &inside)
        .expect("the stone is in the material");
    for corner in inside {
        assert!(shell.contains_point(corner), "{corner}");
    }
    let reaching = [DVec3::new(6.0, 1.0, 9.0), DVec3::new(12.0, 7.0, 10.0)];
    let refused = locked_shell_around(
        &stone,
        &halfspaces,
        [0.0; 3],
        Some(mesh.as_ref()),
        &reaching,
    );
    assert!(
        matches!(refused, Err(LockError::Shell(ShellFault::WallThroughStone))),
        "{refused:?}"
    );
}

/// The corners the app passes (the design outline under the stone's pose) make a wall
/// through a locked stone refuse the lock; a stone whose design has no outline is not checked.
#[test]
fn the_corners_of_the_locked_designs_make_a_wall_through_a_stone_refuse_the_lock() {
    let model = RoughModel::new(import_obj(C_SHAPE_OBJ), Vec::new());
    let stone = piece_beside_the_notch();
    // The pose scales the outline by 2 mm per unit about (7.5, 2.5, 10).
    let small = [box_hull(1, 1.0, 1.0, 1.0)];
    let corners = locked_corners(&[stone], &small);
    assert_eq!(corners.len(), 1);
    assert_eq!(corners[0].len(), 8);
    let locked = rough_with_locked_pieces(&model, &[stone], &corners).expect("in the material");
    assert_eq!(locked.model.inclusion_count(), 1);
    // A wide outline reaches (10.5, 5.5) into the notch: the wall passes through the stone.
    let wide = [box_hull(1, 3.0, 3.0, 1.0)];
    let corners = locked_corners(&[stone], &wide);
    let refused = rough_with_locked_pieces(&model, &[stone], &corners);
    assert!(
        matches!(refused, Err(LockError::Shell(ShellFault::WallThroughStone))),
        "{refused:?}"
    );
    // The outline of another design does not belong to the stone: nothing to check.
    let other = [box_hull(2, 3.0, 3.0, 1.0)];
    assert_eq!(locked_corners(&[stone], &other), vec![Vec::<DVec3>::new()]);
}

/// On a mesh rough a locked stone without corners is never skipped: the lock is refused
/// and names the stone; a rough without a mesh needs no corners.
#[test]
fn a_locked_stone_with_no_outline_on_a_mesh_rough_refuses_the_lock() {
    let model = RoughModel::new(import_obj(C_SHAPE_OBJ), Vec::new());
    let stone = piece_beside_the_notch();
    let inside = vec![DVec3::new(6.0, 1.0, 9.0), DVec3::new(9.0, 4.0, 11.0)];
    for corners in [vec![], vec![Vec::new()], vec![inside, Vec::new()]] {
        let locked = [stone, stone];
        let refused = rough_with_locked_pieces(&model, &locked[..corners.len().max(1)], &corners);
        let unknown = usize::from(corners.len() == 2);
        assert_eq!(
            refused.as_ref().err(),
            Some(&LockError::Shell(ShellFault::OutlineUnknown {
                stone: unknown
            })),
            "{refused:?}"
        );
    }
    let text = LockError::Shell(ShellFault::OutlineUnknown { stone: 1 }).to_string();
    assert!(text.contains("locked stone 2"), "{text}");
    assert!(text.contains("no usable outline"), "{text}");
    // A block rough has no walls to check.
    let block = block_model(6.0, 6.0, 6.0);
    assert!(rough_with_locked_pieces(&block, &[stone_at_origin(2.0)], &[]).is_ok());
}

/// The stone of each piece is checked against the walls of the mesh.
#[test]
fn rough_with_locked_pieces_checks_the_stone_of_each_piece_against_the_walls() {
    let model = RoughModel::new(import_obj(C_SHAPE_OBJ), Vec::new());
    let stone = piece_beside_the_notch();
    let inside = vec![DVec3::new(6.0, 1.0, 9.0), DVec3::new(9.0, 4.0, 11.0)];
    let locked = rough_with_locked_pieces(&model, &[stone], &[inside]).expect("in the material");
    assert_eq!(locked.model.inclusion_count(), 1);
    // A corner in the notch: the wall that cuts the piece passes through the stone.
    let reaching = vec![DVec3::new(6.0, 1.0, 9.0), DVec3::new(12.0, 7.0, 10.0)];
    let refused = rough_with_locked_pieces(&model, &[stone], &[reaching]);
    assert!(
        matches!(refused, Err(LockError::Shell(ShellFault::WallThroughStone))),
        "{refused:?}"
    );
    assert!(
        refused
            .expect_err("refused")
            .to_string()
            .contains("passes through the stone")
    );
}

#[test]
fn the_corners_of_a_stone_are_its_box_or_its_outline_under_its_pose() {
    let stone = PlacedStone {
        stone_size_mm: [2.0, 4.0, 6.0],
        pose: StonePose {
            center_mm: [10.0, 0.0, 0.0],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            mm_per_unit: 2.0,
        },
        ..stone_at_origin(2.0)
    };
    let boxed = stone_corners_mm(&stone, None);
    assert_eq!(boxed.len(), 8);
    for corner in &boxed {
        assert!(((corner.x - 10.0).abs() - 1.0).abs() < 1e-12, "{corner}");
        assert!((corner.y.abs() - 2.0).abs() < 1e-12, "{corner}");
        assert!((corner.z.abs() - 3.0).abs() < 1e-12, "{corner}");
    }
    // The outline is a unit box; the scale is 2 mm per unit.
    let hull = box_hull(1, 1.0, 1.0, 1.0);
    let placed = stone_corners_mm(&stone, Some(&hull));
    assert_eq!(placed.len(), 8);
    for corner in &placed {
        assert!(((corner.x - 10.0).abs() - 1.0).abs() < 1e-12, "{corner}");
        assert!((corner.y.abs() - 1.0).abs() < 1e-12, "{corner}");
        assert!((corner.z.abs() - 1.0).abs() < 1e-12, "{corner}");
    }
}

/// The text of a lock failure is the fault's own sentence.
#[test]
fn a_lock_failure_names_its_cause_in_its_type() {
    let reaches = ShellFault::Inclusion {
        stone: 1,
        fault: InclusionFault::ReachesSurface,
    };
    let crosses = ShellFault::Inclusion {
        stone: 1,
        fault: InclusionFault::Overlap,
    };
    assert_ne!(reaches, crosses);
    let text = LockError::Shell(reaches).to_string();
    assert!(text.contains("locked stone 2"), "{text}");
    assert!(text.contains("reaches the surface"), "{text}");
}

/// A failing piece keeps its cause as a type, and is numbered as a locked stone after the
/// rough's own inclusions; "reaches the surface" and "crosses another piece" are two values, and
/// a mesh error of the piece is a `PieceMesh`, not a flattened text.
#[test]
fn the_shape_error_of_a_piece_becomes_a_typed_fault_numbered_as_a_locked_stone() {
    let at = |index, reason| shell_error(&ShapeError::Inclusion { index, reason }, 2);
    assert_eq!(
        at(3, InclusionFault::ReachesSurface),
        LockError::Shell(ShellFault::Inclusion {
            stone: 1,
            fault: InclusionFault::ReachesSurface,
        })
    );
    assert_eq!(
        at(2, InclusionFault::Overlap),
        LockError::Shell(ShellFault::Inclusion {
            stone: 0,
            fault: InclusionFault::Overlap,
        })
    );
    assert_ne!(
        at(2, InclusionFault::Overlap),
        at(2, InclusionFault::ReachesSurface)
    );
    // An inclusion of the rough's own, or a piece too complex to check, stays a shape error.
    assert!(matches!(
        at(1, InclusionFault::ReachesSurface),
        LockError::Shell(ShellFault::Shape(_))
    ));
    assert!(matches!(
        at(2, InclusionFault::TooComplex),
        LockError::Shell(ShellFault::Shape(_))
    ));
    // The piece's mesh error travels as it is, and its text is the mesh's own sentence.
    let mesh = LockError::PieceMesh(MeshError::Open);
    assert_eq!(mesh, LockError::PieceMesh(MeshError::Open));
    let text = mesh.to_string();
    assert!(text.contains(&MeshError::Open.to_string()), "{text}");
    assert!(!text.contains("Open"), "{text}");
}

/// A failed lock shows `Display` text, never the `Debug` form of the fault.
#[test]
fn a_lock_that_fails_says_why_in_words() {
    // Two pieces that overlap: the second shell crosses the first.
    let model = block_model(6.0, 6.0, 6.0);
    let first = stone_at_origin(2.0);
    let second = PlacedStone {
        piece_origin_mm: [1.0; 3],
        ..stone_at_origin(2.0)
    };
    let error =
        rough_with_locked_pieces(&model, &[first, second], &[]).expect_err("the pieces overlap");
    assert!(
        matches!(error, LockError::Shell(ShellFault::Hull(_))),
        "{error:?}"
    );
    let text = error.to_string();
    assert!(
        !text.contains("Inclusion(") && !text.contains("InclusionsOverlap"),
        "{text}"
    );
}

/// `rescale_pose` checks its axes (sheared, stretched and NaN axes give no fit).
#[test]
fn rescaling_refuses_axes_that_are_not_a_rotation() {
    let model = block_model(3.0, 3.0, 3.0);
    let region = model.usable_halfspaces(0.0).expect("region");
    let settings = settings_with(1, 0.0, 0.0, 0.01);
    let hull = box_hull(1, 1.0, 1.0, 1.0);
    let sheared = [[1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    assert!(rescale_pose(&region, &hull, sheared, &settings, None).is_none());
    let stretched = [[2.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    assert!(rescale_pose(&region, &hull, stretched, &settings, None).is_none());
    let broken = [[f64::NAN, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    assert!(rescale_pose(&region, &hull, broken, &settings, None).is_none());
}
