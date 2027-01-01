//! Regression tests of the shaped rough planner: the uniform
//! pass polls while it classifies grids, the table memory, the run split tie rule, the table
//! block that never reads a slice, one solve rule for a clipped piece, and one mesh clearance.

use super::{
    clip::{ClippedTable, build_clipped_a_range},
    ctx::{ShapedCtx, mesh_clearance_mm},
    dp::split_runs,
    grid::{SHAPED_MESH_PIECE_CAP, SHAPED_PIECE_CAP},
    rows::{ClipRegion, PartialSolver},
    tests_common::TEST_PIECE_CAP,
    tests_dp::cylinder_fixture,
    uniform::{GEOMETRY_POLL_GRIDS, GRIDS_CLASSIFIED, shaped_uniform_layouts},
};
use crate::rough_plan::{
    NEG, RoughBase, RoughModel,
    tests::{Lcg, random_designs, settings_with},
    uniform::{UNIFORM_MAX_STONES, enumerate_grids},
};

/// The geometry of the grids is classified on the calling thread before any lane starts,
/// so it polls `on_progress` every [`GEOMETRY_POLL_GRIDS`] grids and a cancel ends it. A cancel
/// at the third poll leaves exactly two poll intervals of grids classified, not all of them.
#[test]
fn a_cancel_during_the_grid_classification_ends_it_at_the_next_poll() {
    let settings = settings_with(3, 0.3, 0.2, 1.0);
    let model = RoughModel::new(
        RoughBase::Block {
            x_mm: 20.0,
            y_mm: 20.0,
            z_mm: 20.0,
        },
        Vec::new(),
    );
    let ctx = ShapedCtx::new(&model, &settings).expect("the rough has a context");
    let designs = random_designs(&mut Lcg(5), 2);
    let grids = enumerate_grids(UNIFORM_MAX_STONES).len();
    assert!(
        grids > 4 * GEOMETRY_POLL_GRIDS,
        "the fixture needs many grids"
    );

    GRIDS_CLASSIFIED.set(0);
    let mut calls = 0;
    let result = shaped_uniform_layouts(&ctx, &designs, &settings, 1, &mut |_| {
        calls += 1;
        calls < 3
    });
    assert!(result.is_none(), "the cancel ends the pass");
    assert_eq!(calls, 3, "no poll after the cancelling one");
    assert_eq!(GRIDS_CLASSIFIED.get(), 2 * GEOMETRY_POLL_GRIDS);
}

/// One table block of `len` entries whose classes are all `class`.
fn block(len: usize, class: u8) -> ClippedTable {
    ClippedTable {
        cells: [1, 1, 1],
        values: vec![1.0; len],
        design: vec![0; len],
        orient: vec![0; len],
        classes: vec![class; len],
    }
}

/// `ClippedTable::concat` reserves the total once, so none of the four vectors grows past
/// the entries it holds (a build from `Vec::new()` leaves spare capacity after its regrowth).
#[test]
fn concat_allocates_each_vector_once_for_the_whole_table() {
    let table = ClippedTable::concat([1, 1, 1], vec![block(5, 0), block(7, 1), block(11, 2)]);
    assert_eq!(table.values.len(), 23);
    assert_eq!(table.values.capacity(), 23);
    assert_eq!(table.design.capacity(), 23);
    assert_eq!(table.orient.capacity(), 23);
    assert_eq!(table.classes.capacity(), 23);
}

/// The rounds of the alternatives and of the design cap keep only the classes (2.5 MB at
/// 16 cells) while the values, designs and orientations (the rest of the table) are freed:
/// `into_classes` hands the classes over without a copy.
#[test]
fn into_classes_moves_the_classes_out_and_frees_the_rest() {
    let table = block(9, 2);
    let start = table.classes.as_ptr();
    let classes = table.into_classes();
    assert_eq!(classes.as_ptr(), start, "the classes were copied");
    assert_eq!(classes, vec![2_u8; 9]);
}

/// Of two equal splits of a run, the one whose last run is longer wins. Runs of one and
/// two cells fit anywhere, a run of three only at the start, a run of four nowhere: four cells
/// split as `[1, 1, 2]` (last run 2) and as `[3, 1]` (last run 1) for the same value, and the
/// longer last run is chosen.
#[test]
fn of_two_equal_splits_the_longer_last_run_wins() {
    let run_value = |start: usize, end: usize| match (end - start, start) {
        (1, _) => 1.0,
        (2, _) => 2.0,
        (3, 0) => 3.0,
        _ => NEG,
    };
    let mut best = vec![NEG; 5];
    let mut arg = vec![0_u8; 5];
    split_runs(4, &mut best, &mut arg, run_value);
    assert!((best[4] - 4.0).abs() < 1e-12, "{best:?}");
    assert_eq!(arg[4], 2, "the last run of the best split of four cells");
    assert_eq!(arg[3], 3);
}

/// `build_clipped_a_range` names its block by `a_range` and never reads `params.slice`.
/// Two parameter sets that differ only in the slice give the same table.
#[test]
fn the_a_range_block_does_not_depend_on_the_slice_of_its_params() {
    let fx = cylinder_fixture([3, 3, 3]);
    let build = |slice| {
        build_clipped_a_range(&fx.params(slice, None), (0, 2), &mut |_| true).expect("block")
    };
    assert_eq!(build(0..1), build(2..3));
}

/// Neither the uniform pass nor the capped DP may claim that the compaction can only
/// lower the stone count: leading empty pieces merge into one that can hold a stone, and the
/// stone cap guard (`the_shaped_uniform_pass_keeps_the_stone_cap`) exists because of it.
#[test]
fn no_doc_claims_that_compaction_can_only_lower_the_stone_count() {
    for (name, text) in [
        ("uniform.rs", include_str!("uniform.rs")),
        ("dp_capped.rs", include_str!("dp_capped.rs")),
    ] {
        let flat = text
            .replace("//!", " ")
            .replace("///", " ")
            .replace("//", " ");
        let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            !flat.contains("compaction can only lower"),
            "{name} still claims the compaction can only lower the count"
        );
    }
}

/// The layout builder, the refinement and the uniform pass decide whether a clipped
/// piece holds a stone with one rule, `PartialSolver::solve_floored`: the plain solve, kept
/// only for a positive scale that reaches the minimum-width floor.
#[test]
fn solve_floored_is_the_plain_solve_above_the_floor_and_nothing_below_it() {
    let region = ClipRegion {
        min: [0.0; 3],
        max: [4.0; 3],
        planes: &[],
        violated: &[],
    };
    let mut solver = PartialSolver::new();
    let plain = solver.solve_with(&region, [1.0; 3], None).expect("a stone");
    assert!((plain.0 - 4.0).abs() < 1e-9, "{plain:?}");
    let wide = solver.solve_floored(&region, [1.0; 3], None, 3.0);
    assert_eq!(wide, Some(plain));
    assert_eq!(solver.solve_floored(&region, [1.0; 3], None, 5.0), None);
}

/// The piece cap of the cheap whole-plan tests is far below the mesh default and the
/// plain default, so a default test that uses it cannot silently become the slow form.
#[test]
fn the_small_table_is_smaller_than_the_default() {
    const {
        assert!(TEST_PIECE_CAP < SHAPED_MESH_PIECE_CAP);
        assert!(TEST_PIECE_CAP * 100 <= SHAPED_PIECE_CAP);
    }
}

/// The inclusion test files of `shape` take the piece cap from
/// `shaped::tests_common::TEST_PIECE_CAP` and define none of their own.
#[test]
fn the_inclusion_tests_share_the_one_small_table_cap() {
    assert_eq!(TEST_PIECE_CAP, 25_000);
    for (name, text) in [
        (
            "tests_inclusions_analytic.rs",
            include_str!("../shape/tests_inclusions_analytic.rs"),
        ),
        (
            "tests_inclusions_lock.rs",
            include_str!("../shape/tests_inclusions_lock.rs"),
        ),
    ] {
        assert!(
            !text.contains(concat!("const TEST_PIECE_", "CAP: usize")),
            "{name} defines its own piece cap"
        );
        assert!(
            text.contains("shaped::tests_common::"),
            "{name} does not import the shared cap"
        );
    }
}

/// The mesh clearance has one source, `mesh_clearance_mm` (skin plus allowance); the
/// context's mesh and its stored inset both take it from there.
#[test]
fn the_mesh_clearance_is_skin_plus_allowance_in_the_context() {
    use crate::rough_plan::shape::mesh_fixture::{C_SHAPE_OBJ, import_obj};

    let settings = settings_with(3, 0.3, 0.2, 1.0);
    let clearance = mesh_clearance_mm(&settings);
    assert!((clearance - (settings.skin_mm + settings.allowance_mm)).abs() < 1e-15);
    let model = RoughModel::new(import_obj(C_SHAPE_OBJ), Vec::new());
    let ctx = ShapedCtx::new(&model, &settings).expect("the rough has a context");
    assert!((ctx.inset_mm - clearance).abs() < 1e-15);
    let mesh = ctx.fit_mesh().expect("the C shape has a mesh");
    assert!((mesh.inset_mm - clearance).abs() < 1e-15);
}
