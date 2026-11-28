//! Tests of Lock (a kept stone's piece becomes an inclusion shell of the rough) and of the
//! one-pose re-scale. The fixtures are those of `tests_search.rs`.

use glam::DVec3;

use super::{
    LOCKED_FIRST_NOTE, LockError, ShellFault, locked_shell, locked_shell_around,
    rough_with_locked_pieces, stone_corners_mm,
    tests_search::{apart, block_model, stone_at_origin},
};
use crate::rough_plan::{
    PlacedStone, RoughBase, RoughModel,
    fit::{StonePose, rescale_pose},
    plan::{PlanInput, PlanPath, plan},
    shape::{
        InclusionFault,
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

#[test]
fn locking_a_piece_beside_a_notch_clips_the_shell_to_the_material() {
    // The C-shaped scan: a 20 mm cube less the notch `x > 10, 5 < y < 15`. The piece holds part of
    // the notch: air its shell must not contain.
    let model = RoughModel::new(import_obj(C_SHAPE_OBJ), Vec::new());
    let stone = piece_beside_the_notch();
    let locked = rough_with_locked_pieces(&model, &[stone], &[]).expect("the piece locks");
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
