//! Lock on a block that has inclusions of its own: the locked pieces join them.

use super::{
    InclusionSet, PrimitivePose, PrimitiveShape, RoughBase, RoughCut, RoughModel, ShapeError,
    primitive_mesh,
};
use crate::rough_plan::{
    Axis, PlacedStone, PlanInput, PlanPath, RoughLayout,
    fit::StonePose,
    orientation::{
        LockError, RoughFault, ShellFault, locked_shell, rough_with_locked_pieces, stone_corners_mm,
    },
    plan_with_piece_cap,
    shape::mesh_fixture::{CUBE_OBJ, import_obj},
    shaped::tests_common::TEST_PIECE_CAP,
    tests::{box_design, settings_with},
};

fn block_model(cuts: Vec<RoughCut>) -> RoughModel {
    RoughModel::new(
        RoughBase::Block {
            x_mm: 12.0,
            y_mm: 12.0,
            z_mm: 12.0,
        },
        cuts,
    )
}

/// The piece of a locked stone: the cube of edge `size` centred at `centre`.
fn stone_at(centre: [f64; 3], size: f64) -> PlacedStone {
    PlacedStone {
        entry_id: 1,
        piece_origin_mm: centre.map(|c| size.mul_add(-0.5, c)),
        piece_size_mm: [size; 3],
        stone_size_mm: [size; 3],
        table_axis: Axis::Y,
        carat: 1.0,
        volume_mm3: size * size * size,
        pose: StonePose {
            center_mm: centre,
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            mm_per_unit: size,
        },
    }
}

/// `model` with a cube of inclusion of edge `size` centred at `centre`.
fn with_inclusion(model: &RoughModel, centre: [f64; 3], size: f64) -> RoughModel {
    let shell = primitive_mesh(
        PrimitiveShape::Box { size_mm: [size; 3] },
        PrimitivePose::at(centre),
    )
    .expect("a box");
    model
        .with_inclusions_added(&[shell], 0.0)
        .expect("the inclusion fits")
}

/// Whether the stones' bounding boxes are apart along some axis (up to `slack` mm).
fn apart(a: &PlacedStone, b: &PlacedStone, slack: f64) -> bool {
    let span = |stone: &PlacedStone, axis: usize| {
        let half = stone.stone_size_mm[axis] * 0.5;
        (
            stone.pose.center_mm[axis] - half,
            stone.pose.center_mm[axis] + half,
        )
    };
    (0..3).any(|axis| {
        let ((a_lo, a_hi), (b_lo, b_hi)) = (span(a, axis), span(b, axis));
        a_lo >= b_hi - slack || b_lo >= a_hi - slack
    })
}

#[test]
fn locking_a_stone_on_a_block_with_an_inclusion_keeps_both_out() {
    let settings = settings_with(1, 0.0, 0.0, 1.0);
    let model = with_inclusion(&block_model(Vec::new()), [8.0; 3], 3.0);
    let locked_stone = stone_at([1.0; 3], 2.0);

    let corners = stone_corners_mm(&locked_stone, None);
    let locked =
        rough_with_locked_pieces(&model, &[locked_stone], &[corners]).expect("the piece locks");
    // The rough keeps its base, its frame and its own inclusion; the piece joins it.
    assert!(matches!(locked.model.base, RoughBase::Block { .. }));
    assert_eq!(locked.offset_mm, [0.0; 3]);
    assert_eq!(locked.model.cuts, model.cuts);
    assert_eq!(locked.model.inclusion_count(), 2);
    assert_eq!(model.inclusion_count(), 1, "the original is unchanged");
    let (before, after) = (
        model.measure().expect("measures"),
        locked.model.measure().expect("measures"),
    );
    assert_eq!(after.inclusion_count, 2);
    assert!((after.volume_mm3 - before.volume_mm3).abs() < 1e-6 * before.volume_mm3);

    let designs = [box_design(1)];
    let input = PlanInput {
        model: &locked.model,
        settings: &settings,
        designs: &designs,
        hulls: &[],
    };
    assert_eq!(input.path(), PlanPath::Shaped);
    let replanned =
        plan_with_piece_cap(&input, TEST_PIECE_CAP, &mut |_| true).expect("not cancelled");
    assert_ne!(replanned, [] as [RoughLayout; 0]);
    let inclusion_stone = stone_at([8.0; 3], 3.0);
    for stone in &replanned[0].stones {
        assert!(
            apart(stone, &locked_stone, 1e-3),
            "{stone:?} meets the locked piece"
        );
        assert!(
            apart(stone, &inclusion_stone, 1e-3),
            "{stone:?} meets the inclusion"
        );
    }
}

#[test]
fn a_lock_next_to_an_inclusion_that_a_cut_slices_still_locks() {
    // The cut x <= 10 slices the inclusion [8.5, 11.5]; as a hull the rough would have the
    // shell through its surface, which is why the pieces join the inclusions instead.
    let cut = RoughCut::Face {
        normal: [1.0, 0.0, 0.0],
        depth_mm: 2.0,
    };
    let model = with_inclusion(&block_model(vec![cut]), [10.0, 6.0, 6.0], 3.0);
    let stone = stone_at([1.0; 3], 2.0);
    let corners = stone_corners_mm(&stone, None);
    let locked = rough_with_locked_pieces(&model, &[stone], &[corners]).expect("locks");
    assert_eq!(locked.model.inclusion_count(), 2);
    assert_eq!(locked.model.cuts, model.cuts);
    assert!(locked.model.measure().is_ok());
}

#[test]
fn a_locked_piece_that_meets_an_inclusion_is_refused() {
    let model = with_inclusion(&block_model(Vec::new()), [8.0; 3], 3.0);
    let stone = stone_at([8.0; 3], 2.0);
    let corners = stone_corners_mm(&stone, None);
    let error = rough_with_locked_pieces(&model, &[stone], &[corners])
        .expect_err("the piece lies inside the inclusion");
    assert!(matches!(error, LockError::Shell(_)), "{error:?}");
    // The piece is named as a locked stone; the rough has one inclusion, not two.
    let text = error.to_string();
    assert!(text.contains("locked stone 1"), "{text}");
    assert!(!text.contains("Inclusion 2"), "{text}");
}

/// A 20 mm cube imported as a mesh (the Hull base) with an own inclusion of edge 4 at the middle.
fn hull_with_own_inclusion() -> RoughModel {
    let cube = RoughModel::new(import_obj(CUBE_OBJ), Vec::new());
    with_inclusion(&cube, [10.0; 3], 4.0)
}

/// A locked piece beside an own inclusion works on the Hull branch too, and the
/// two branches agree where it matters. The Hull branch cuts a piece back around an inclusion
/// its stone does not touch (the whole piece meets it, which the mesh refuses); a stone that
/// itself lies in the inclusion is refused, never clipped into it.
#[test]
fn a_lock_beside_an_own_inclusion_on_a_hull_clips_the_piece_and_refuses_a_stone_inside() {
    let model = hull_with_own_inclusion();
    assert_eq!(model.inclusion_count(), 1);
    // The stone [3, 5] x [9, 11] x [9, 11]; its sawn piece [1, 11] x [6, 14] x [6, 14] reaches
    // into the inclusion [8, 12]^3.
    let stone = PlacedStone {
        piece_origin_mm: [1.0, 6.0, 6.0],
        piece_size_mm: [10.0, 8.0, 8.0],
        ..stone_at([4.0, 10.0, 10.0], 2.0)
    };
    let halfspaces = model.halfspaces().expect("halfspaces");
    let whole = locked_shell(&stone, &halfspaces, [0.0; 3]).expect("a solid");
    assert!(
        model.with_inclusions_added(&[whole], 0.0).is_err(),
        "the whole piece meets the inclusion"
    );
    let corners = stone_corners_mm(&stone, None);
    let locked = rough_with_locked_pieces(&model, &[stone], &[corners]).expect("the piece locks");
    assert!(matches!(locked.model.base, RoughBase::Hull { .. }));
    assert_eq!(locked.model.inclusion_count(), 2);
    assert!(locked.model.check_inclusions().is_ok());

    let inside = stone_at([10.0; 3], 2.0);
    let corners = stone_corners_mm(&inside, None);
    let refused = rough_with_locked_pieces(&model, &[inside], &[corners]);
    assert!(
        matches!(refused, Err(LockError::Shell(_))),
        "a stone in the inclusion is refused: {refused:?}"
    );
}

/// A 12 mm block with an inclusion of edge 3 ([6.5, 9.5] on x) and a stone whose sawn piece
/// reaches through the inclusion while the stone itself clears it.
fn block_with_reaching_piece() -> (RoughModel, PlacedStone) {
    let model = with_inclusion(&block_model(Vec::new()), [8.0, 6.0, 6.0], 3.0);
    let stone = PlacedStone {
        piece_origin_mm: [1.0, 3.0, 3.0],
        piece_size_mm: [9.0, 6.0, 6.0],
        ..stone_at([4.0, 6.0, 6.0], 2.0)
    };
    (model, stone)
}

/// A block with an own inclusion is a mesh rough: the lock cuts the piece back
/// around the inclusion (as on a hull), keeping base, cuts and frame.
#[test]
fn a_lock_beside_an_own_inclusion_on_a_block_clips_the_piece_and_keeps_the_base() {
    let (model, stone) = block_with_reaching_piece();
    let halfspaces = model.halfspaces().expect("halfspaces");
    let whole = locked_shell(&stone, &halfspaces, [0.0; 3]).expect("a solid");
    assert!(
        model.with_inclusions_added(&[whole], 0.0).is_err(),
        "the whole piece meets the inclusion"
    );
    let corners = stone_corners_mm(&stone, None);
    let locked = rough_with_locked_pieces(&model, &[stone], std::slice::from_ref(&corners))
        .expect("the piece locks");
    assert!(matches!(locked.model.base, RoughBase::Block { .. }));
    assert_eq!(locked.offset_mm, [0.0; 3]);
    assert_eq!(locked.model.cuts, model.cuts);
    assert_eq!(locked.model.inclusion_count(), 2);
    assert!(locked.model.check_inclusions().is_ok());
    let shell = &locked.model.inclusions.shells()[1];
    assert!(
        shell.vertices().iter().all(|v| v.x <= 6.5 + 1e-9),
        "the piece is cut back to the inclusion's wall"
    );
    for axis in 0..3 {
        let lo = shell
            .vertices()
            .iter()
            .map(|v| v[axis])
            .fold(f64::MAX, f64::min);
        let hi = shell
            .vertices()
            .iter()
            .map(|v| v[axis])
            .fold(f64::MIN, f64::max);
        assert!(
            corners.iter().all(|c| c[axis] >= lo && c[axis] <= hi),
            "the shell holds the stone on axis {axis}"
        );
    }
}

/// On a block with own inclusions every locked stone needs its corners.
#[test]
fn a_block_with_own_inclusions_needs_the_stone_corners() {
    let (model, stone) = block_with_reaching_piece();
    for corners in [Vec::new(), vec![Vec::new()]] {
        let refused = rough_with_locked_pieces(&model, std::slice::from_ref(&stone), &corners);
        assert!(
            matches!(
                refused,
                Err(LockError::Shell(ShellFault::OutlineUnknown { stone: 0 }))
            ),
            "{refused:?}"
        );
    }
}

/// A stone that lies inside an own inclusion of a block is refused, not clipped.
#[test]
fn a_stone_inside_an_own_inclusion_of_a_block_is_refused() {
    let (model, _) = block_with_reaching_piece();
    let inside = stone_at([8.0, 6.0, 6.0], 1.0);
    let corners = stone_corners_mm(&inside, None);
    let refused = rough_with_locked_pieces(&model, &[inside], &[corners]);
    assert!(matches!(refused, Err(LockError::Shell(_))), "{refused:?}");
}

/// An own inclusion that no longer fits is the rough's fault, not the piece's.
#[test]
fn an_own_inclusion_that_no_longer_fits_is_a_rough_fault() {
    let outside = primitive_mesh(
        PrimitiveShape::Box { size_mm: [3.0; 3] },
        PrimitivePose::at([40.0, 6.0, 6.0]),
    )
    .expect("a box");
    let model = block_model(Vec::new())
        .with_inclusion_set(InclusionSet::from_meshes(vec![outside]).expect("a set"));
    let stone = stone_at([1.0; 3], 2.0);
    let corners = stone_corners_mm(&stone, None);
    let refused = rough_with_locked_pieces(&model, &[stone], &[corners]);
    assert!(
        matches!(
            refused,
            Err(LockError::Rough(RoughFault::Shape(
                ShapeError::Inclusion { .. }
            )))
        ),
        "{refused:?}"
    );
}

#[test]
fn a_block_without_inclusions_locks_as_it_always_did() {
    // Such a block still takes the hull route, with its offset and frame.
    let model = block_model(Vec::new());
    let locked = rough_with_locked_pieces(&model, &[stone_at([1.0; 3], 2.0)], &[]).expect("locks");
    assert!(matches!(locked.model.base, RoughBase::Hull { .. }));
    assert!(locked.model.inclusions.is_empty());
    assert_eq!(locked.model.inclusion_count(), 1);
}
