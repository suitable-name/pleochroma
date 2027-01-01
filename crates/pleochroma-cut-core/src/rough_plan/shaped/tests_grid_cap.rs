//! The coarser unit grid of a mesh rough, and the partial ranking of a stopped plan.

use super::{
    ctx::ShapedCtx,
    dp::{ShapedAltParams, plan_shaped_for_order, plan_shaped_single_designs},
    grid::{
        SHAPED_MAX_CELLS, SHAPED_MESH_PIECE_CAP, SHAPED_PIECE_CAP, choose_shaped_grid_at,
        choose_shaped_grid_capped, piece_count,
    },
    tests::corner_cut_model,
    tests_common::TEST_PIECE_CAP,
    tests_plan::clipped_for,
};
use crate::rough_plan::{
    CandidateDesign, CutOrder, FINAL_LAYOUTS, LayoutCaps, LayoutGroup, PlanInput, PlanSettings,
    RoughModel, merge_and_rank_valued,
    pareto::sanitize,
    pareto_front, partial_ranking_valued, plan_with_piece_cap,
    rank::best_layout_valued,
    shape::mesh_fixture::{C_SHAPE_OBJ, box_hull, import_obj},
    tests::{box_design, settings_with},
};

fn settings(max_designs: u8) -> PlanSettings {
    PlanSettings {
        max_designs,
        ..PlanSettings::default()
    }
}

#[test]
fn the_grid_does_not_depend_on_the_design_cap() {
    for extents in [[20.0; 3], [40.0, 25.0, 8.0], [100.0, 100.0, 2.0]] {
        let reference = choose_shaped_grid_at([0.0; 3], extents, &settings(1));
        for max_designs in [2, 10, 99] {
            assert_eq!(
                choose_shaped_grid_at([0.0; 3], extents, &settings(max_designs)),
                reference,
                "{extents:?} designs={max_designs}"
            );
        }
    }
}

#[test]
fn the_shaped_grid_does_not_depend_on_the_stone_cap() {
    for extents in [[20.0; 3], [40.0, 25.0, 8.0], [100.0, 100.0, 2.0]] {
        let reference = choose_shaped_grid_at([0.0; 3], extents, &settings(3));
        for max_stones in [0, 1, 5, 99] {
            let capped = PlanSettings {
                max_stones,
                ..settings(3)
            };
            assert_eq!(
                choose_shaped_grid_at([0.0; 3], extents, &capped),
                reference,
                "{extents:?} stones={max_stones}"
            );
            assert_eq!(
                choose_shaped_grid_capped([0.0; 3], extents, &capped, SHAPED_MESH_PIECE_CAP),
                choose_shaped_grid_capped([0.0; 3], extents, &settings(3), SHAPED_MESH_PIECE_CAP),
                "{extents:?} stones={max_stones} (mesh cap)"
            );
        }
    }
}

#[test]
fn the_plain_chooser_is_the_capped_one_at_the_plain_cap() {
    for extents in [
        [20.0; 3],
        [40.0, 25.0, 8.0],
        [100.0, 100.0, 100.0],
        [6.0, 5.0, 4.0],
    ] {
        for max_designs in [1, 4, 10, 40, 99] {
            let settings = settings(max_designs);
            for corner in [[0.0; 3], [3.0, -2.0, 7.5]] {
                assert_eq!(
                    choose_shaped_grid_at(corner, extents, &settings),
                    choose_shaped_grid_capped(corner, extents, &settings, SHAPED_PIECE_CAP),
                    "{extents:?} designs={max_designs}"
                );
            }
        }
    }
}

/// A grid below the asked-for resolution says so (`resolution_capped`).
#[test]
fn a_convex_cube_keeps_its_16_cell_grid() {
    // The base grid of 30 cells an axis clamps to 20 (`SHAPED_MAX_CELLS`), which loses one
    // cell at a time (20, 19, 18, 17, 16 on every axis) until the 2.6 M entry cap holds
    // (136^3 = 2,515,456 entries).
    let grid = choose_shaped_grid_at([0.0; 3], [20.0; 3], &settings(10));
    assert_eq!(grid.cells, [16; 3]);
    assert!(grid.resolution_capped());
    let block = crate::rough_plan::RoughBlock {
        x_mm: 20.0,
        y_mm: 20.0,
        z_mm: 20.0,
    };
    let asked = crate::rough_plan::choose_grid(&block, &settings(10)).cells();
    assert_eq!(
        grid.asked_cells, asked,
        "the asked-for cells stay on the grid"
    );
    assert!(asked.iter().all(|&g| g > 16));
}

/// A grid that keeps every asked-for cell is not capped (a rough without usable depth asks
/// for the 8 cell floor on every axis, which fits both caps).
#[test]
fn a_grid_with_every_asked_cell_is_not_reported_as_capped() {
    let grid = choose_shaped_grid_at([0.0; 3], [10.0, 10.0, 0.0], &settings(10));
    assert_eq!(grid.cells, [8; 3]);
    assert_eq!(grid.asked_cells, grid.cells);
    assert!(!grid.resolution_capped());
}

/// `resolution_capped` reads the plain `choose_grid` cells as the asked-for
/// resolution: a rough whose plain grid already has fewer cells than `SHAPED_MAX_CELLS` (and fits
/// the caps) never reports capped, while one whose plain grid is above the cap does. This is the
/// intended reading, not a defect.
#[test]
fn the_asked_resolution_is_the_plain_grid_so_a_small_plain_grid_is_never_capped() {
    use crate::rough_plan::choose_grid;

    let mut small_seen = 0;
    let mut capped_seen = 0;
    for extents in [
        [10.0, 10.0, 0.0],
        [6.0, 5.0, 4.0],
        [8.0, 8.0, 8.0],
        [20.0; 3],
        [60.0, 60.0, 24.0],
    ] {
        let settings = settings(10);
        let block = crate::rough_plan::RoughBlock {
            x_mm: extents[0],
            y_mm: extents[1],
            z_mm: extents[2],
        };
        let plain = choose_grid(&block, &settings).cells();
        let grid = choose_shaped_grid_at([0.0; 3], extents, &settings);
        assert_eq!(grid.asked_cells, plain, "{extents:?}");
        assert_eq!(grid.resolution_capped(), grid.cells != plain, "{extents:?}");
        if plain.iter().all(|&c| c < SHAPED_MAX_CELLS) && piece_count(plain) <= SHAPED_PIECE_CAP {
            small_seen += 1;
            assert_eq!(grid.cells, plain, "{extents:?}");
            assert!(!grid.resolution_capped(), "{extents:?}");
        } else if plain.iter().any(|&c| c > SHAPED_MAX_CELLS) {
            capped_seen += 1;
            assert!(grid.resolution_capped(), "{extents:?}");
        }
    }
    assert!(small_seen > 0, "no fixture has a small plain grid");
    assert!(capped_seen > 0, "no fixture has a plain grid above the cap");
}

/// The shrink removes a cell from the axis with the finest cells, so a flat rough keeps
/// its wide axes fine (the old step took one cell from every axis alike).
#[test]
fn a_flat_rough_spends_the_cap_on_the_wide_axes() {
    // A 60 x 60 x 24 mm rough starts at 20 x 20 cells wide and fewer along the thin axis. The
    // axis with the finest cells gives one up first, so the thin axis shrinks until its cells
    // are as coarse as the wide ones, instead of every axis losing the same number of cells.
    let grid = choose_shaped_grid_at([0.0; 3], [60.0, 60.0, 24.0], &settings(10));
    assert!(piece_count(grid.cells) <= SHAPED_PIECE_CAP);
    assert!(
        grid.cells[0] + grid.cells[1] > 34,
        "the wide axes keep more than 17 cells: {:?}",
        grid.cells
    );
    assert!(grid.unit[2] <= grid.unit[0], "{:?}", grid.unit);
}

#[test]
fn the_mesh_cap_gives_at_most_the_mesh_cap_and_never_more_cells_than_the_convex_choice() {
    assert_eq!(SHAPED_MESH_PIECE_CAP, SHAPED_PIECE_CAP / 8);
    for extents in [
        [20.0; 3],
        [40.0, 25.0, 8.0],
        [100.0, 100.0, 100.0],
        [60.0, 60.0, 12.0],
    ] {
        for max_designs in [1, 10, 99] {
            let settings = settings(max_designs);
            let convex = choose_shaped_grid_at([0.0; 3], extents, &settings);
            let mesh =
                choose_shaped_grid_capped([0.0; 3], extents, &settings, SHAPED_MESH_PIECE_CAP);
            for axis in 0..3 {
                assert!(
                    mesh.cells[axis] <= convex.cells[axis],
                    "{extents:?} designs={max_designs}: {:?} vs {:?}",
                    mesh.cells,
                    convex.cells
                );
            }
            // The shrink stops at 2 cells an axis; above that the cap must hold.
            if mesh.cells.iter().all(|&g| g > 2) {
                assert!(
                    piece_count(mesh.cells) <= SHAPED_MESH_PIECE_CAP,
                    "{:?}",
                    mesh.cells
                );
            }
        }
    }
    let mesh = choose_shaped_grid_capped([0.0; 3], [20.0; 3], &settings(10), SHAPED_MESH_PIECE_CAP);
    assert_eq!(mesh.cells, [11; 3], "{} entries", piece_count(mesh.cells));
}

#[test]
fn a_rough_with_a_mesh_is_planned_on_the_mesh_grid_and_a_convex_one_on_the_plain_grid() {
    let settings = settings(10);
    let c_shape = RoughModel::new(import_obj(C_SHAPE_OBJ), Vec::new());
    let ctx = ShapedCtx::new(&c_shape, &settings).expect("ctx");
    assert!(ctx.mesh.is_some());
    assert_eq!(
        ctx.choose_grid(&settings),
        choose_shaped_grid_capped(
            ctx.bbox_min,
            ctx.bbox_extents,
            &settings,
            SHAPED_MESH_PIECE_CAP
        )
    );

    let convex = ShapedCtx::new(&corner_cut_model(), &settings).expect("ctx");
    assert!(convex.mesh.is_none());
    assert_eq!(
        convex.choose_grid(&settings),
        choose_shaped_grid_at(convex.bbox_min, convex.bbox_extents, &settings)
    );
}

/// With a design cap of one the best designs are also solved alone on a shaped rough.
#[test]
fn a_design_cap_of_one_solves_the_best_designs_alone_on_a_shaped_rough() {
    let settings = settings_with(1, 0.3, 0.2, 1.0);
    let flat = CandidateDesign {
        length: 1.6,
        height: 0.6,
        volume: 0.5,
        ..box_design(2)
    };
    let designs = sanitize(&[box_design(1), flat]);
    let model = corner_cut_model();
    let mut ctx = ShapedCtx::new(&model, &settings).expect("ctx");
    ctx.piece_cap = Some(2_000);
    let grid = ctx.choose_grid(&settings);
    let front = pareto_front(&designs);
    let clipped = clipped_for(&ctx, &grid, &front, &settings);
    let mut mixed = Vec::new();
    for order in CutOrder::ALL {
        mixed.extend(
            plan_shaped_for_order(&grid, &clipped, &ctx, &front, order, &settings, &mut |_| {
                true
            })
            .expect("not cancelled"),
        );
    }
    let best = best_layout_valued(&mixed, &designs)
        .expect("a layout")
        .clone();
    let params = ShapedAltParams {
        grid: &grid,
        classes: &clipped.classes,
        ctx: &ctx,
        all_designs: &designs,
        best: &best,
        settings: &settings,
        lanes: 1,
    };

    let groups = plan_shaped_single_designs(&params, 3, &mut |_| true).expect("not cancelled");
    assert!(!groups.is_empty() && groups.len() <= 3, "{}", groups.len());
    assert!(groups.iter().any(|group| !group.layouts.is_empty()));
    for group in &groups {
        assert_eq!(group.pool.len(), 1);
        let only = group.pool[0].entry_id;
        for layout in &group.layouts {
            assert!(layout.stones.iter().all(|stone| stone.entry_id == only));
        }
    }

    let mut calls = 0;
    let stopped = plan_shaped_single_designs(&params, 3, &mut |_| {
        calls += 1;
        calls < 2
    });
    assert!(stopped.is_none());
}

#[test]
fn the_partial_ranking_is_the_ranking_of_everything_found() {
    let settings = settings_with(3, 0.3, 0.2, 1.0);
    let designs = vec![box_design(1)];
    let hulls = vec![box_hull(1, 1.0, 1.0, 1.0)];
    let model = corner_cut_model();
    let input = PlanInput {
        model: &model,
        settings: &settings,
        designs: &designs,
        hulls: &hulls,
    };
    // The ranking is a property of the layouts, not of the resolution: a small table plans
    // them quickly.
    let layouts =
        plan_with_piece_cap(&input, TEST_PIECE_CAP, &mut |_| true).expect("not cancelled");
    assert!(layouts.len() >= 2, "the fixture plans several layouts");

    let (first, second) = layouts.split_at(layouts.len() / 2);
    let groups = [LayoutGroup {
        pool: Vec::new(),
        layouts: first.to_vec(),
    }];
    let caps = LayoutCaps::NONE;
    let partial = partial_ranking_valued(&groups, second.to_vec(), caps, &designs);
    assert_eq!(
        partial,
        merge_and_rank_valued(layouts.clone(), FINAL_LAYOUTS, caps, &designs)
    );
    assert!(partial.len() <= FINAL_LAYOUTS);
    assert_eq!(
        partial_ranking_valued(&[], Vec::new(), caps, &designs),
        Vec::new()
    );
}
