//! Stone-cap tests of the shaped planner.
//!
//! They cover the count DP against brute force, a loose cap
//! changing nothing, progress and cancel points, the uniform pass, and whole plans under one
//! cap and under both caps.

use super::{
    clip::{CLASS_PARTIAL, ClippedTable},
    ctx::ShapedCtx,
    dp::{
        ShapedAltParams, better_of_free_and_capped, plan_shaped_alternatives,
        plan_shaped_for_order, solve_order,
    },
    dp_capped::solve_order_capped,
    grid::ShapedGrid,
    tests::corner_cut_model,
    tests_common::{Brute, TEST_PIECE_CAP},
    tests_dp::grid_with_cells,
    tests_plan::clipped_for,
    tree::layout_from_tree_shaped,
    uniform::shaped_uniform_layouts,
};
use crate::rough_plan::{
    Axis, BoxFace, CandidateDesign, CutOrder, CutPlan, DesignHull, NEG, PlanInput, PlanProgress,
    PlanSettings, RoughBase, RoughCut, RoughLayout, RoughModel, Valuer, pareto_front, plan,
    plan_with_piece_cap,
    shape::mesh_fixture::box_hull,
    tests::{Lcg, box_design, close, random_designs, settings_with},
    tests_brute::at_most,
};

/// A 30 x 6 x 6 mm bar with its long top-front edge chamfered by 2 mm: a cube design fits about
/// five stones along it, and the chamfer leaves partial pieces beside the cut.
fn chamfered_bar() -> RoughModel {
    RoughModel::new(
        RoughBase::Block {
            x_mm: 30.0,
            y_mm: 6.0,
            z_mm: 6.0,
        },
        vec![RoughCut::Edge {
            faces: [BoxFace::Top, BoxFace::Front],
            setbacks_mm: [2.0, 2.0],
        }],
    )
}

/// A 30 x 10 x 10 mm block with its long top-front edge chamfered by 0.1 mm: a rough that takes
/// the shaped path and answers like the plain block to within 1.5 %, because the chamfer only
/// shrinks a stone that spans the cross-section from 10 to 9.95 mm (its far corner must stay
/// under the plane `y + z = 19.9`).
fn chamfered_block() -> RoughModel {
    RoughModel::new(
        RoughBase::Block {
            x_mm: 30.0,
            y_mm: 10.0,
            z_mm: 10.0,
        },
        vec![RoughCut::Edge {
            faces: [BoxFace::Top, BoxFace::Front],
            setbacks_mm: [0.1, 0.1],
        }],
    )
}

/// A cube design and a bar of twice its length that holds 1.8 times its volume: neither
/// dominates the other, so both are on the Pareto front.
fn cube_and_bar() -> [CandidateDesign; 2] {
    let bar = CandidateDesign {
        entry_id: 2,
        width: 1.0,
        length: 2.0,
        height: 1.0,
        volume: 1.8,
        orientation: None,
    };
    [box_design(1), bar]
}

/// One grid of one rough: what the capped DP and the layout built from it are checked with.
struct Case<'a> {
    ctx: &'a ShapedCtx,
    grid: &'a ShapedGrid,
    table: &'a ClippedTable,
    front: &'a [CandidateDesign],
    settings: &'a PlanSettings,
}

impl Case<'_> {
    /// Checks the count DP of `order` under `cap` against the enumeration `by_count` of that
    /// order: the value bit for bit, the tree's piece count, and the layout built from it.
    /// `None` when no layout of at most `cap` pieces exists, otherwise whether the cap bound
    /// (the best of at most `cap` pieces is worth less than the best of any number).
    fn check(&self, order: CutOrder, by_count: &[f64], cap: usize, what: &str) -> Option<bool> {
        let (grid, table, front, settings) = (self.grid, self.table, self.front, self.settings);
        let dp = solve_order_capped(grid, table, order, cap, &mut || true).expect("dp");
        let candidates = dp.candidates(grid, table, self.ctx, settings, front);
        let expected = at_most(by_count, cap);
        let value = dp.root_value();
        if expected == NEG {
            assert!(value == NEG, "{what}: dp {value}, brute -inf");
            assert!(candidates.is_empty(), "{what}");
            return None;
        }
        // The DP and the enumeration add the same pieces in the same order and floating-point
        // addition is monotone, so the maxima agree bit for bit.
        assert_eq!(
            value.to_bits(),
            expected.to_bits(),
            "{what}: dp {value}, brute {expected}"
        );
        let tree = dp.reconstruct(grid, table);
        let leaves = tree.leaf_count();
        assert!((1..=cap).contains(&leaves), "{what}: {leaves} pieces");
        // Of the layouts worth the best value, the tree has the fewest pieces.
        let fewest = by_count
            .iter()
            .position(|v| v.to_bits() == expected.to_bits())
            .expect("the best value is reached by some count");
        assert_eq!(leaves, fewest, "{what}");
        // Every piece holds a stone, so nothing is merged and the layout weighs what the DP
        // valued the tree at.
        let layout = layout_from_tree_shaped(self.ctx, order, &tree, front, settings);
        assert_eq!(layout.stone_count(), leaves, "{what}");
        assert!(close(layout.total_volume_mm3, value, 1e-9), "{what}");
        assert_eq!(candidates, vec![layout], "{what}");
        Some(expected < at_most(by_count, usize::MAX))
    }
}

#[test]
fn the_capped_shaped_dp_equals_brute_force_on_cut_roughs() {
    let settings = settings_with(3, 0.3, 0.2, 0.5);
    let cases = [
        (
            corner_cut_model(),
            random_designs(&mut Lcg(21), 3),
            [[3, 2, 3], [2, 3, 3]],
        ),
        (chamfered_bar(), vec![box_design(1)], [[3, 2, 3], [3, 3, 2]]),
    ];
    let (mut checked, mut binding, mut partial) = (0_usize, 0_usize, 0_usize);
    for (model, designs, cell_sets) in &cases {
        let front = pareto_front(designs);
        let ctx = ShapedCtx::new(model, &settings).expect("ctx");
        for cells in cell_sets {
            let grid = grid_with_cells(&ctx, &settings, *cells);
            let table = clipped_for(&ctx, &grid, &front, &settings);
            partial += usize::from(table.classes.contains(&CLASS_PARTIAL));
            let case = Case {
                ctx: &ctx,
                grid: &grid,
                table: &table,
                front: &front,
                settings: &settings,
            };
            for order in CutOrder::ALL {
                let by_count = Brute {
                    grid: &grid,
                    table: &table,
                    ord: order.axes(),
                }
                .root();
                for cap in 1..=5 {
                    let what = format!("{cells:?} {order} cap {cap}");
                    if let Some(bound) = case.check(order, &by_count, cap, &what) {
                        checked += 1;
                        binding += usize::from(bound);
                    }
                }
            }
        }
    }
    assert!(
        checked > 30,
        "the cases should exercise feasible layouts ({checked})"
    );
    assert!(
        binding > 0,
        "no cap bound: the cases exercise nothing capped"
    );
    assert!(partial > 0, "the cuts must leave partial pieces");
}

/// A capped order never returns less volume than its count DP builds.
#[test]
fn a_capped_order_never_returns_less_than_the_count_dp_builds() {
    let settings = settings_with(3, 0.3, 0.2, 0.5);
    let designs = random_designs(&mut Lcg(21), 3);
    let front = pareto_front(&designs);
    let model = corner_cut_model();
    let ctx = ShapedCtx::new(&model, &settings).expect("ctx");
    let grid = grid_with_cells(&ctx, &settings, [3, 3, 3]);
    let table = clipped_for(&ctx, &grid, &front, &settings);
    let best = |layouts: &[RoughLayout]| {
        layouts
            .iter()
            .map(|layout| layout.total_volume_mm3)
            .fold(0.0, f64::max)
    };
    let mut checked = 0;
    for order in CutOrder::ALL {
        for cap in 1..=4_usize {
            let capped = PlanSettings {
                max_stones: u8::try_from(cap).expect("a small cap"),
                ..settings
            };
            let layouts =
                plan_shaped_for_order(&grid, &table, &ctx, &front, order, &capped, &mut |_| true)
                    .expect("not cancelled");
            let by_count = solve_order_capped(&grid, &table, order, cap, &mut || true)
                .expect("dp")
                .candidates(&grid, &table, &ctx, &capped, &front);
            assert!(
                best(&layouts) >= best(&by_count) - 1e-9,
                "{order} cap {cap}: {} against {}",
                best(&layouts),
                best(&by_count)
            );
            assert!(layouts.iter().all(|l| l.stone_count() <= cap));
            checked += 1;
        }
    }
    assert!(checked > 0);
}

fn layout_worth(volume: f64) -> RoughLayout {
    RoughLayout {
        cut_order: CutOrder::ALL[0],
        stones: Vec::new(),
        cut_plan: CutPlan { slabs: Vec::new() },
        total_carat: 0.0,
        total_volume_mm3: volume,
        yield_fraction: 0.0,
        exact_fit: false,
    }
}

/// A free layout the fitter left worth less (75 against the 90 of the count DP's tree)
/// gives way to the count DP's layouts; it keeps a tie and a lead.
#[test]
fn a_free_layout_worth_less_than_the_count_dp_gives_way_to_it() {
    let valuer = Valuer::default();
    let pick = |free: f64, capped: f64| {
        let (free, capped) = (vec![layout_worth(free)], vec![layout_worth(capped)]);
        better_of_free_and_capped(free, capped, 3, &valuer)
    };
    assert_eq!(pick(75.0, 90.0), vec![layout_worth(90.0)]);
    assert_eq!(pick(90.0, 90.0), vec![layout_worth(90.0)]);
    assert_eq!(pick(95.0, 90.0), vec![layout_worth(95.0)]);
}

#[test]
fn the_capped_shaped_dp_ticks_and_cancels() {
    let settings = settings_with(1, 0.3, 0.2, 1.0);
    let model = RoughModel::new(
        RoughBase::Block {
            x_mm: 30.0,
            y_mm: 6.0,
            z_mm: 6.0,
        },
        Vec::new(),
    );
    let front = [box_design(1)];
    let ctx = ShapedCtx::new(&model, &settings).expect("ctx");
    let grid = grid_with_cells(&ctx, &settings, [6, 3, 3]);
    let table = clipped_for(&ctx, &grid, &front, &settings);
    let mut binding_orders = 0;
    for order in CutOrder::ALL {
        let planes = grid.cells[order.axes()[0]];
        let free = solve_order(&grid, &table, order, &mut || true).expect("dp");
        let pieces = free.reconstruct(&grid, &table).leaf_count();
        if pieces < 2 {
            continue;
        }
        let run = |cap: usize| {
            let settings = PlanSettings {
                max_stones: u8::try_from(cap).expect("a small cap"),
                ..settings
            };
            let mut events = 0_usize;
            let layouts = plan_shaped_for_order(
                &grid,
                &table,
                &ctx,
                &front,
                order,
                &settings,
                &mut |event| {
                    assert!(matches!(event, PlanProgress::Dp { .. }));
                    events += 1;
                    true
                },
            )
            .expect("not cancelled");
            (events, layouts)
        };
        // The free DP ticks twice per plane (the bar fill and the slab fill). A cap that its
        // optimum respects adds nothing and returns it; one it exceeds runs the count DP as a
        // second pass.
        let (free_events, free_layouts) = run(0);
        assert_eq!(free_events, 2 * planes, "{order}");
        let (loose_events, loose_layouts) = run(pieces);
        assert_eq!(loose_events, 2 * planes, "{order}");
        assert_eq!(loose_layouts, free_layouts, "{order}");
        let (binding_events, binding_layouts) = run(pieces - 1);
        assert_eq!(binding_events, 4 * planes, "{order}");
        assert!(
            binding_layouts.iter().all(|l| l.stone_count() < pieces),
            "{order}"
        );

        // A cancel is seen in either pass, including at the first event of the second.
        let tight = PlanSettings {
            max_stones: u8::try_from(pieces - 1).expect("a small cap"),
            ..settings
        };
        for stop in [1, 2 * planes, 2 * planes + 1, 4 * planes] {
            let mut seen = 0;
            let cancelled =
                plan_shaped_for_order(&grid, &table, &ctx, &front, order, &tight, &mut |_| {
                    seen += 1;
                    seen < stop
                });
            assert!(cancelled.is_none(), "{order}: stop {stop}");
            assert_eq!(seen, stop, "{order}");
        }
        binding_orders += 1;
    }
    assert!(binding_orders > 0, "no order held more than one piece");
}

/// The uniform pass drops a built layout past the stone cap (a merge of leading empty
/// cells can raise the built count above the scored one), so no layout exceeds the cap.
#[test]
fn the_shaped_uniform_pass_keeps_the_stone_cap() {
    let free = settings_with(1, 0.3, 0.2, 1.0);
    // A 40 x 6 x 6 bar of cubes: the best uncapped counts are six, seven and five stones.
    let bar = RoughModel::new(
        RoughBase::Block {
            x_mm: 40.0,
            y_mm: 6.0,
            z_mm: 6.0,
        },
        Vec::new(),
    );
    let designs = [box_design(1)];
    let ctx = ShapedCtx::new(&bar, &free).expect("ctx");
    let uniform = |max_stones: u8, lanes: usize| {
        let settings = PlanSettings { max_stones, ..free };
        shaped_uniform_layouts(&ctx, &designs, &settings, lanes, &mut |_| true).expect("uniform")
    };
    assert!(uniform(0, 1).iter().any(|l| l.stone_count() > 3));
    for cap in [1_u8, 3] {
        let layouts = uniform(cap, 1);
        assert_ne!(layouts.len(), 0, "cap {cap}");
        assert!(
            layouts.iter().all(|l| l.stone_count() <= usize::from(cap)),
            "cap {cap}"
        );
        // The best capped grid fills the cap: one cube per cell.
        assert_eq!(
            layouts.iter().map(RoughLayout::stone_count).max(),
            Some(usize::from(cap)),
            "cap {cap}"
        );
        assert_eq!(uniform(cap, 3), layouts, "cap {cap}, three lanes");
    }

    // A cylinder: cells at its corners are outside it, so a grid has fewer stones than cells.
    let cylinder = RoughModel::new(
        RoughBase::Cylinder {
            diameter_mm: 12.0,
            length_mm: 20.0,
            axis: Axis::Z,
        },
        Vec::new(),
    );
    let designs = random_designs(&mut Lcg(5), 6);
    let settings = PlanSettings {
        max_stones: 3,
        ..settings_with(8, 0.3, 0.2, 1.0)
    };
    let ctx = ShapedCtx::new(&cylinder, &settings).expect("ctx");
    let layouts =
        shaped_uniform_layouts(&ctx, &designs, &settings, 1, &mut |_| true).expect("uniform");
    assert_ne!(layouts.len(), 0);
    assert!(layouts.iter().all(|l| l.stone_count() <= 3));
}

/// The stone cap's effect on the plan's list does not depend on the resolution, so it
/// runs on a small table.
#[test]
fn a_stone_cap_bounds_every_shaped_layout_and_a_loose_cap_changes_nothing() {
    let model = chamfered_bar();
    let designs = [box_design(1)];
    let hulls: Vec<DesignHull> = Vec::new();
    // What a cap does to the list of layouts does not depend on the resolution: the plans run
    // on a small table.
    let run = |max_stones: u8| {
        let settings = PlanSettings {
            max_stones,
            ..settings_with(1, 0.3, 0.2, 1.0)
        };
        let input = PlanInput {
            model: &model,
            settings: &settings,
            designs: &designs,
            hulls: &hulls,
        };
        plan_with_piece_cap(&input, TEST_PIECE_CAP, &mut |_| true).expect("not cancelled")
    };

    // The free plan holds more than two cubes in its best layout.
    let free = run(0);
    assert_ne!(free.len(), 0);
    assert!(
        free[0].stone_count() > 2,
        "{} stones",
        free[0].stone_count()
    );

    // A cap of two: every layout of the list fits. The list being the best capped one, not
    // the free list cut down, is checked by
    // `the_best_capped_shaped_layout_beats_a_truncated_uncapped_one`.
    let capped = run(2);
    assert_ne!(capped.len(), 0);
    assert!(capped.iter().all(|l| l.stone_count() <= 2));
    assert!(capped[0].total_volume_mm3 <= free[0].total_volume_mm3 * (1.0 + 1e-9));

    // The best layouts hold far fewer than 99 stones, so a cap of 99 never binds: the plan is
    // the uncapped one, bit for bit.
    assert_eq!(run(99), free);
}

/// The layout of a stone cap is not "free layout within the cap": a binding cap is
/// solved by the count DP, and every round of the alternatives goes through the same
/// `plan_shaped_for_order`, so `ShapedAltParams::settings` carries the cap into each round.
#[test]
fn the_capped_shaped_dp_beats_a_truncated_uncapped_layout_on_every_order() {
    // 20 x 10 x 10 mm, no kerf or allowance, on a grid of 5 mm cells: two cubes of 10 mm
    // fill the block (2000 mm^3). With one stone the answer is NOT one of those cubes
    // (1000 mm^3): the bar fills the whole block (1.8 x 10^3 = 1800 mm^3).
    let free = settings_with(2, 0.0, 0.0, 0.01);
    let one_stone = PlanSettings {
        max_stones: 1,
        ..free
    };
    let model = RoughModel::new(
        RoughBase::Block {
            x_mm: 20.0,
            y_mm: 10.0,
            z_mm: 10.0,
        },
        Vec::new(),
    );
    let front = pareto_front(&cube_and_bar());
    let ctx = ShapedCtx::new(&model, &free).expect("ctx");
    let grid = grid_with_cells(&ctx, &free, [4, 2, 2]);
    let table = clipped_for(&ctx, &grid, &front, &free);
    for order in CutOrder::ALL {
        let solve = |settings: &PlanSettings| {
            plan_shaped_for_order(&grid, &table, &ctx, &front, order, settings, &mut |_| true)
                .expect("not cancelled")
        };
        let uncapped = solve(&free);
        assert_eq!(uncapped.len(), 1, "{order}");
        assert_eq!(uncapped[0].composition(), vec![(1, 2)], "{order}");
        assert!(close(uncapped[0].total_volume_mm3, 2000.0, 1e-9), "{order}");
        let truncated = uncapped[0]
            .stones
            .iter()
            .map(|stone| stone.volume_mm3)
            .fold(0.0, f64::max);
        assert!(close(truncated, 1000.0, 1e-9), "{order}");

        let capped = solve(&one_stone);
        assert_eq!(capped.len(), 1, "{order}");
        assert_eq!(capped[0].composition(), vec![(2, 1)], "{order}");
        assert!(
            close(capped[0].total_volume_mm3, 1800.0, 1e-9),
            "{order}: {}",
            capped[0].total_volume_mm3
        );
        assert!(capped[0].total_volume_mm3 > truncated, "{order}");
    }
}

/// The stone cap binds every round of `plan_shaped_alternatives`, not only the
/// baseline: on a 40 x 10 x 10 mm block the free alternatives round (the cube design dropped, the
/// bar left) lays out two bars, so a cap of one stone must give a round of one stone, from the
/// free baseline and from the capped one alike.
#[test]
fn a_stone_cap_binds_every_round_of_the_shaped_alternatives() {
    let free = settings_with(2, 0.0, 0.0, 0.01);
    let one_stone = PlanSettings {
        max_stones: 1,
        ..free
    };
    let model = RoughModel::new(
        RoughBase::Block {
            x_mm: 40.0,
            y_mm: 10.0,
            z_mm: 10.0,
        },
        Vec::new(),
    );
    let designs = cube_and_bar();
    let front = pareto_front(&designs);
    let ctx = ShapedCtx::new(&model, &free).expect("ctx");
    let grid = grid_with_cells(&ctx, &free, [8, 2, 2]);
    let table = clipped_for(&ctx, &grid, &front, &free);
    let order = CutOrder::ALL[0];
    let baseline = |settings: &PlanSettings| {
        plan_shaped_for_order(&grid, &table, &ctx, &front, order, settings, &mut |_| true)
            .expect("not cancelled")
            .remove(0)
    };
    let alternatives = |best: &RoughLayout, settings: &PlanSettings| {
        let params = ShapedAltParams {
            grid: &grid,
            classes: &table.classes,
            ctx: &ctx,
            all_designs: &designs,
            best,
            settings,
            lanes: 1,
        };
        plan_shaped_alternatives(&params, &mut |_| true).expect("not cancelled")
    };

    // Without a cap the round of the alternatives holds a layout of two bars.
    let free_best = baseline(&free);
    assert!(
        free_best.stone_count() > 2,
        "{} stones",
        free_best.stone_count()
    );
    let free_groups = alternatives(&free_best, &free);
    assert_ne!(free_groups.len(), 0);
    assert!(
        free_groups[0]
            .layouts
            .iter()
            .any(|layout| layout.stone_count() > 1),
        "the free round lays out more than one stone, so the cap has something to bind"
    );

    // With the cap every layout of every round holds one stone at most.
    for best in [&free_best, &baseline(&one_stone)] {
        let groups = alternatives(best, &one_stone);
        assert_ne!(groups.len(), 0);
        for group in &groups {
            assert_ne!(group.layouts.len(), 0);
            for layout in &group.layouts {
                assert!(layout.stone_count() <= 1, "{} stones", layout.stone_count());
            }
        }
    }
}

#[test]
fn the_best_capped_shaped_layout_beats_a_truncated_uncapped_one() {
    // The chamfer leaves a cross-section whose stones must keep under y + z = 10 at the far
    // corner, so a cube holds at most 5 mm (125 mm^3) and six of them fill the 30 mm bar: no
    // layout of any design weighs more than 25 mm^3 per mm of bar (750 mm^3 in all). With one
    // stone the answer is NOT one of those cubes: the bar design along the whole rough holds
    // 5 x 10 x 5 mm, 1.8 x 125 = 225 mm^3.
    let model = chamfered_bar();
    let designs = cube_and_bar();
    let hulls: Vec<DesignHull> = Vec::new();
    // The one-stone answer (the bar design over a piece 10 mm or longer) is worth the same
    // whatever the grid, so the plans run on a small table.
    let run = |max_stones: u8| {
        let settings = PlanSettings {
            max_stones,
            ..settings_with(2, 0.0, 0.0, 0.01)
        };
        let input = PlanInput {
            model: &model,
            settings: &settings,
            designs: &designs,
            hulls: &hulls,
        };
        plan_with_piece_cap(&input, TEST_PIECE_CAP, &mut |_| true).expect("not cancelled")
    };

    let free = run(0);
    assert_ne!(free.len(), 0);
    assert!(
        free[0].stone_count() > 1,
        "{} stones",
        free[0].stone_count()
    );
    let truncated = free[0]
        .stones
        .iter()
        .map(|stone| stone.volume_mm3)
        .fold(0.0, f64::max);

    let capped = run(1);
    assert_ne!(capped.len(), 0);
    assert!(capped.iter().all(|l| l.stone_count() == 1));
    let best = &capped[0];
    assert_eq!(best.composition(), vec![(2, 1)]);
    assert!(
        close(best.total_volume_mm3, 225.0, 1e-6),
        "{} mm^3",
        best.total_volume_mm3
    );
    assert!(
        best.total_volume_mm3 > truncated,
        "{} mm^3 against the largest stone of the free best, {truncated}",
        best.total_volume_mm3
    );
}

#[test]
fn both_caps_on_a_shaped_rough() {
    // Without a cap the best layout is three cubes (about 2955 mm^3). With two stones at most it
    // is a cube and a bar, two designs (about 2758 mm^3): the stone cap is what makes the design
    // cap bind, and the design cap alone leaves the three cubes alone.
    let model = chamfered_block();
    let designs = cube_and_bar();
    let hulls = [box_hull(1, 1.0, 1.0, 1.0), box_hull(2, 1.0, 1.0, 2.0)];
    let run = |max_designs: u8, max_stones: u8| {
        let settings = PlanSettings {
            max_stones,
            ..settings_with(max_designs, 0.0, 0.0, 0.01)
        };
        let input = PlanInput {
            model: &model,
            settings: &settings,
            designs: &designs,
            hulls: &hulls,
        };
        plan(&input, &mut |_| true).expect("not cancelled")
    };

    // This test plans on the default grid: which layout wins (three cubes, or a cube and a
    // bar) depends on how the cuts line up with the cells, so a small table could change the
    // answer it asserts.
    // Each cap alone is a real limit: the best layout under the stone cap mixes two designs,
    // and the best under the design cap holds three stones.
    let only_stones = run(2, 2);
    assert_ne!(only_stones.len(), 0);
    assert!(
        only_stones[0].design_count() > 1,
        "{} designs",
        only_stones[0].design_count()
    );
    let only_designs = run(1, 0);
    assert_ne!(only_designs.len(), 0);
    assert!(
        only_designs[0].stone_count() > 2,
        "{} stones",
        only_designs[0].stone_count()
    );

    // Together every layout of the list keeps both.
    let planned = run(1, 2);
    assert_ne!(planned.len(), 0);
    for layout in &planned {
        assert!(
            layout.design_count() <= 1,
            "{} designs",
            layout.design_count()
        );
        assert!(layout.stone_count() <= 2, "{} stones", layout.stone_count());
    }
}

/// A whole plan of a cylinder with a stone cap, on a small table: the bound holds on any
/// grid.
#[test]
fn a_stone_cap_bounds_every_layout_of_a_cylinder() {
    let model = RoughModel::new(
        RoughBase::Cylinder {
            diameter_mm: 12.0,
            length_mm: 20.0,
            axis: Axis::Y,
        },
        Vec::new(),
    );
    let designs = random_designs(&mut Lcg(101), 4);
    let settings = PlanSettings {
        max_stones: 2,
        ..settings_with(2, 0.3, 0.2, 0.5)
    };
    let hulls: Vec<DesignHull> = Vec::new();
    let input = PlanInput {
        model: &model,
        settings: &settings,
        designs: &designs,
        hulls: &hulls,
    };
    // The bound holds on any grid: a small table plans the cylinder quickly.
    let planned =
        plan_with_piece_cap(&input, TEST_PIECE_CAP, &mut |_| true).expect("not cancelled");
    assert_ne!(planned.len(), 0);
    assert!(planned.iter().all(|l| l.stone_count() <= 2));
}
