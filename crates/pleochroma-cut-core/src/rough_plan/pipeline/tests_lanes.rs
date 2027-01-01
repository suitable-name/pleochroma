//! The pipeline on every lane count: the layouts of one lane for any number of lanes, on a plain
//! block, a cut block, a cylinder and a cut pebble; the catalogue it plans over; and the pools of
//! the groups it refines with.

use std::thread;

use super::{
    super::{
        CandidateDesign, CutOrder, LayoutGroup, PlanInput, PlanSettings, RoughBlock, RoughLayout,
        best_layout_valued, build_piece_table, choose_grid,
        pareto::sanitize,
        pareto_front,
        plan::{plan, plan_with_piece_cap},
        plan_alternatives, plan_design_cap, plan_design_cap_branch, plan_rough_for_order,
        plan_single_designs,
        shaped::{
            BuildClipParams, SHAPED_MESH_PIECE_CAP, SHAPED_PIECE_CAP, ShapedAltParams, ShapedCtx,
            build_clipped_table_jobs, plan_shaped_alternatives, plan_shaped_design_cap,
            plan_shaped_design_cap_branch, plan_shaped_for_order, plan_shaped_single_designs,
        },
    },
    plan_with, run_plan,
    tests_support::{
        Fixture, LANES, SMALL_PIECE_CAP, Silent, box_design, cut_block, cut_block_of_two_designs,
        cut_pebble_of_two_designs, cylinder, cylinder_of_two_designs, front_of_three_catalogue,
        list_bits, plain_block, plain_block_of_two_designs, ruled_plain_block,
    },
};

/// The result of a scoped plan thread; a panic in it is re-raised with its own message.
fn joined<T>(handle: thread::ScopedJoinHandle<'_, T>) -> T {
    handle
        .join()
        .unwrap_or_else(|payload| std::panic::resume_unwind(payload))
}

/// Runs the plan on one lane (through [`plan`]) and the pipeline on every lane count of
/// `lane_counts`, all at once on scoped threads, and checks that every result equals the one-lane
/// one bit for bit. The plans are independent and deterministic, so running them side by side
/// changes only the wall time. The lanes are spawned through the eager array `map`, so every
/// thread is running before the first is joined. Returns the one-lane layouts.
pub(super) fn assert_lane_counts_match_one_lane<const N: usize>(
    fixture: &Fixture,
    lane_counts: [usize; N],
) -> Vec<RoughLayout> {
    assert_lane_counts_match_one_lane_at(fixture, lane_counts, None)
}

/// The one-lane plan of `input` on the default grid (`None`) or on a piece table of at most
/// `piece_cap` entries.
fn plan_one_lane(input: &PlanInput<'_>, piece_cap: Option<usize>) -> Option<Vec<RoughLayout>> {
    piece_cap.map_or_else(
        || plan(input, &mut |_| true),
        |cap| plan_with_piece_cap(input, cap, &mut |_| true),
    )
}

/// The pipeline on `lanes` lanes, on the default grid (`None`) or on a small piece table.
fn plan_on_lanes(
    input: &PlanInput<'_>,
    lanes: usize,
    piece_cap: Option<usize>,
) -> Option<Vec<RoughLayout>> {
    piece_cap.map_or_else(
        || plan_with(input, lanes, &Silent::default()),
        |cap| run_plan(input, lanes, &Silent::default(), Some(cap)),
    )
}

/// [`assert_lane_counts_match_one_lane`] on a piece table of at most `piece_cap` entries
/// (`None`: the default grid).
fn assert_lane_counts_match_one_lane_at<const N: usize>(
    fixture: &Fixture,
    lane_counts: [usize; N],
    piece_cap: Option<usize>,
) -> Vec<RoughLayout> {
    let input = &fixture.input();
    let (expected, driven) = thread::scope(|scope| {
        let one_lane = scope.spawn(move || plan_one_lane(input, piece_cap));
        let others =
            lane_counts.map(|lanes| scope.spawn(move || plan_on_lanes(input, lanes, piece_cap)));
        (joined(one_lane), others.map(joined))
    });
    let expected = expected.expect("the one-lane plan finishes");
    assert!(!expected.is_empty(), "the fixture must be plannable");
    let expected_bits = list_bits(&expected);
    for (lanes, got) in lane_counts.into_iter().zip(driven) {
        let got = got.expect("the plan finishes");
        assert_eq!(list_bits(&got), expected_bits, "lanes = {lanes}");
    }
    expected
}

/// The most stones one layout of `layouts` holds.
fn most_stones(layouts: &[RoughLayout]) -> usize {
    layouts
        .iter()
        .map(|layout| layout.stones.len())
        .max()
        .unwrap_or(0)
}

/// [`assert_lane_counts_match_one_lane`] for `fixture` planning with the stone cap `cap`, plus the
/// cap itself: the same fixture without a cap lists a layout of more than `cap` stones (so the cap
/// binds), and the capped plan lists none.
fn assert_stone_cap_lanes_match<const N: usize>(
    fixture: Fixture,
    cap: u8,
    lane_counts: [usize; N],
) {
    assert_stone_cap_lanes_match_at(fixture, cap, lane_counts, None);
}

/// [`assert_stone_cap_lanes_match`] on a piece table of at most `piece_cap` entries (`None`: the
/// default grid).
fn assert_stone_cap_lanes_match_at<const N: usize>(
    fixture: Fixture,
    cap: u8,
    lane_counts: [usize; N],
    piece_cap: Option<usize>,
) {
    let free = plan_one_lane(&fixture.input(), piece_cap).expect("the free plan finishes");
    assert!(
        most_stones(&free) > usize::from(cap),
        "the cap of {cap} must bind: the free plan holds at most {} stones",
        most_stones(&free)
    );
    let capped = fixture.with_stones(cap);
    let layouts = assert_lane_counts_match_one_lane_at(&capped, lane_counts, piece_cap);
    assert!(
        most_stones(&layouts) <= usize::from(cap),
        "a layout holds {} stones under a cap of {cap}",
        most_stones(&layouts)
    );
}

/// The one pipeline gives the layouts of one lane for every lane count, on the plain block
/// (with and without a rule), on a cut block and with a stone cap.
#[test]
fn plan_with_gives_the_layouts_of_one_lane_for_every_lane_count() {
    assert_lane_counts_match_one_lane(&plain_block(), LANES);
    assert_lane_counts_match_one_lane(&plain_block_of_two_designs(), LANES);
    assert_lane_counts_match_one_lane(&ruled_plain_block(), LANES);
    assert_lane_counts_match_one_lane(&cut_block(), LANES);
    assert_lane_counts_match_one_lane(&cut_block_of_two_designs(), LANES);
    assert_stone_cap_lanes_match(plain_block(), 2, LANES);
}

/// The piece table of the default lane-equality tests below is smaller than the mesh
/// default and much smaller than the plain default, so a default test cannot silently become the
/// slow form.
#[test]
fn the_small_table_of_the_lane_tests_is_smaller_than_the_default() {
    const {
        assert!(SMALL_PIECE_CAP < SHAPED_MESH_PIECE_CAP);
        assert!(SMALL_PIECE_CAP * 100 <= SHAPED_PIECE_CAP);
    }
}

/// The shaped pipeline with both caps gives the layouts of one lane for every
/// lane count, on a small table. The lane equality does not depend on the resolution.
#[test]
fn plan_with_on_a_cut_block_with_both_caps_gives_the_layouts_of_one_lane_on_a_small_table() {
    assert_stone_cap_lanes_match_at(cut_block_of_two_designs(), 2, LANES, Some(SMALL_PIECE_CAP));
}

/// The shaped pipeline with both caps on the default grid (an ignored run: over 60 s in
/// debug; the small-table form above checks the same equality).
#[test]
#[ignore = "over 60 s in the workspace run (2026-11-08); run on request: scripts/run_tests_on_request.sh"]
fn plan_with_on_a_cut_block_with_both_caps_gives_the_layouts_of_one_lane() {
    assert_stone_cap_lanes_match(cut_block_of_two_designs(), 2, LANES);
}

/// The shaped pipeline on a cylinder, a cylinder of two designs and a cut
/// pebble gives the layouts of one lane for every lane count, on a small table.
#[test]
fn plan_with_on_round_roughs_gives_the_layouts_of_one_lane_on_a_small_table() {
    for fixture in [
        cylinder(),
        cylinder_of_two_designs(),
        cut_pebble_of_two_designs(),
    ] {
        assert_lane_counts_match_one_lane_at(&fixture, LANES, Some(SMALL_PIECE_CAP));
    }
}

/// The shaped pipeline on a cylinder, a cylinder of two designs and a cut pebble on the
/// default grid (ignored: every lane count runs a full shaped plan).
#[test]
#[ignore = "slow (> 60 s in debug): full shaped plan per lane count -- run with \
            `cargo test -p pleochroma-cut-core --release -- --ignored plan_with_on_round_roughs`"]
fn plan_with_on_round_roughs_gives_the_layouts_of_one_lane() {
    assert_lane_counts_match_one_lane(&cylinder(), LANES);
    assert_lane_counts_match_one_lane(&cylinder_of_two_designs(), LANES);
    assert_lane_counts_match_one_lane(&cut_pebble_of_two_designs(), LANES);
}

/// The catalogue of the plain block fixture as the app's candidates come: valid rows in id order.
/// Here shuffled, with one row the planner cannot use.
fn messy_catalogue() -> Vec<CandidateDesign> {
    let mut designs: Vec<CandidateDesign> = front_of_three_catalogue()
        .into_iter()
        .map(|(design, _)| design)
        .rev()
        .collect();
    let (mut broken, _) = box_design(9, [1.0, 1.0, 1.0]);
    broken.width = f64::NAN;
    designs.insert(1, broken);
    designs
}

/// The pipeline sanitises the catalogue once, itself: a shuffled catalogue with an invalid
/// row plans exactly like the sanitised one, on one lane and on three.
#[test]
fn the_pipeline_does_not_depend_on_the_order_or_validity_of_the_catalogue() {
    let fixture = plain_block();
    let messy = messy_catalogue();
    let clean = sanitize(&messy);
    assert_eq!(clean.len(), 3, "the invalid row is dropped, the rest kept");
    for lanes in [1, 3] {
        let plan_of = |designs: &[CandidateDesign]| {
            let input = super::super::PlanInput {
                designs,
                ..fixture.input()
            };
            list_bits(&plan_with(&input, lanes, &Silent::default()).expect("finishes"))
        };
        let want = plan_of(&clean);
        assert_ne!(want.len(), 0, "the clean plan has layouts");
        assert_eq!(plan_of(&messy), want, "lanes = {lanes}");
    }
}

/// What a design-cap group is made of, bit for bit: its pool and the bits of its layouts.
fn group_bits(groups: &[LayoutGroup]) -> Vec<(Vec<CandidateDesign>, Vec<Vec<u64>>)> {
    groups
        .iter()
        .map(|group| (group.pool.clone(), list_bits(&group.layouts)))
        .collect()
}

/// The design-cap planner and its second branch sanitise the catalogue themselves. They
/// are called here with the shuffled catalogue that holds a row the planner cannot use, and give
/// the groups they give for the sanitised one, bit for bit, on one lane and on three. Every other
/// test of the chain passes `sanitize(..)` output, so none of them fails when the sanitising
/// inside `design_cap_chain` goes: here the pools come out in the shuffled order without it.
/// The cap is set one below the best layout's design count, so it binds.
#[test]
fn the_design_cap_planner_sanitises_an_unsanitised_catalogue_itself() {
    let fixture = plain_block_of_two_designs();
    let settings: &PlanSettings = &fixture.settings;
    let messy = messy_catalogue();
    let clean = sanitize(&messy);
    assert_ne!(
        messy, clean,
        "the catalogue is shuffled and holds a broken row"
    );
    let front = pareto_front(&clean);
    let rough = RoughBlock {
        x_mm: 9.0,
        y_mm: 7.0,
        z_mm: 5.0,
    };
    let grid = choose_grid(&rough, settings);
    let table = build_piece_table(&grid, &front, &mut |_| true).expect("the table builds");
    let mut mixed = Vec::new();
    for order in CutOrder::ALL {
        mixed.extend(
            plan_rough_for_order(&grid, &table, &front, order, &mut |_| true).expect("an order"),
        );
    }
    let best = best_layout_valued(&mixed, &clean).expect("a best layout");
    // The best layout of this block uses two designs and the settings' cap is
    // two, so the cap never bound; the cap is one below what the best layout uses.
    assert!(best.design_count() >= 2, "the best layout is mixed");
    let max_designs = best.design_count() - 1;
    for lanes in [1, 3] {
        let chain = |designs: &[CandidateDesign]| {
            plan_design_cap(&grid, designs, best, max_designs, lanes, &mut |_| true)
                .expect("the chain finishes")
        };
        let branch = |designs: &[CandidateDesign]| {
            plan_design_cap_branch(&grid, designs, best, max_designs, lanes, &mut |_| true)
                .expect("the branch finishes")
        };
        let want_chain = group_bits(&chain(&clean));
        let want_branch = group_bits(&branch(&clean));
        assert!(
            !want_chain.is_empty(),
            "the cap binds, so the chain has groups"
        );
        assert!(
            !want_branch.is_empty(),
            "the cap binds, so the branch has groups"
        );
        assert_eq!(
            group_bits(&chain(&messy)),
            want_chain,
            "chain, lanes = {lanes}"
        );
        assert_eq!(
            group_bits(&branch(&messy)),
            want_branch,
            "branch, lanes = {lanes}"
        );
    }
}

/// Every pool a group refines with is sanitised already (sorted, deduplicated), so the
/// refinement uses it as it is and sorts nothing per layout: the Pareto front, the design-cap
/// chain, its second branch, the alternatives and the single designs of the plain block.
#[test]
fn every_group_pool_is_already_sanitised() {
    let fixture = plain_block_of_two_designs();
    let settings: &PlanSettings = &fixture.settings;
    let clean = sanitize(&messy_catalogue());
    let front = pareto_front(&clean);
    assert_eq!(sanitize(&front), front, "the front");
    let rough = RoughBlock {
        x_mm: 9.0,
        y_mm: 7.0,
        z_mm: 5.0,
    };
    let grid = choose_grid(&rough, settings);
    let table = build_piece_table(&grid, &front, &mut |_| true).expect("the table builds");
    let mut mixed = Vec::new();
    for order in CutOrder::ALL {
        mixed.extend(
            plan_rough_for_order(&grid, &table, &front, order, &mut |_| true).expect("an order"),
        );
    }
    let best = best_layout_valued(&mixed, &clean).expect("a best layout");
    let max_designs = settings.max_designs_usize();
    let mut groups = plan_design_cap(&grid, &clean, best, max_designs, 1, &mut |_| true)
        .expect("the chain finishes");
    groups.extend(
        plan_design_cap_branch(&grid, &clean, best, max_designs, 1, &mut |_| true)
            .expect("the branch finishes"),
    );
    groups.extend(
        plan_alternatives(&grid, &clean, best, &mut |_| true).expect("the alternatives finish"),
    );
    groups.extend(
        plan_single_designs(&grid, &clean, 3, 1, &mut |_| true).expect("the single designs finish"),
    );
    assert!(!groups.is_empty(), "the stages must give groups to check");
    for (index, group) in groups.iter().enumerate() {
        assert_eq!(sanitize(&group.pool), group.pool, "group {index}");
    }
}

/// The refinement groups of the shaped stages over `fixture` on the small piece table: the six
/// orders over the Pareto front, then the design-cap chain, its second branch, the alternatives
/// and the single designs of `chain_groups`, each as the pipeline runs them. The first of the
/// pair is the front the mixed group refines with.
fn shaped_groups(fixture: &Fixture) -> (Vec<CandidateDesign>, Vec<LayoutGroup>) {
    let settings = &fixture.settings;
    let clean = sanitize(&fixture.designs);
    let front = pareto_front(&clean);
    let ctx = ShapedCtx::new(&fixture.model, settings).expect("a shaped rough");
    let ctx = ShapedCtx {
        piece_cap: Some(SMALL_PIECE_CAP),
        ..ctx
    };
    let grid = ctx.choose_grid(settings);
    let on = &mut |_: super::super::PlanProgress| true;
    let size_table = grid
        .size_table_lanes(settings, &front, 1, on)
        .expect("the size table builds");
    let clip_params = BuildClipParams {
        grid: &grid,
        front: &front,
        non_box_planes: &ctx.non_box,
        mesh: ctx.mesh.as_deref(),
        size_table: &size_table,
        settings,
        slice: 0..grid.cells[0],
        cached_classes: None,
    };
    let clipped = build_clipped_table_jobs(&clip_params, 1, on).expect("the clipped table builds");
    let mut mixed = Vec::new();
    for order in CutOrder::ALL {
        mixed.extend(
            plan_shaped_for_order(&grid, &clipped, &ctx, &front, order, settings, on)
                .expect("an order"),
        );
    }
    let best = best_layout_valued(&mixed, &clean).expect("a best layout");
    let classes = clipped.into_classes();
    let params = ShapedAltParams {
        grid: &grid,
        classes: &classes,
        ctx: &ctx,
        all_designs: &clean,
        best,
        settings,
        lanes: 1,
    };
    let mut groups = plan_shaped_design_cap(&params, on).expect("the chain finishes");
    groups.extend(plan_shaped_design_cap_branch(&params, on).expect("the branch finishes"));
    groups.extend(plan_shaped_alternatives(&params, on).expect("the alternatives finish"));
    groups.extend(plan_shaped_single_designs(&params, 3, on).expect("the singles finish"));
    (front, groups)
}

/// The shaped design-cap chain, its second branch, the alternatives and the single designs
/// sanitise the catalogue themselves, as the plain chain does: with the shuffled catalogue that
/// holds a broken row they give the groups of the sanitised one, bit for bit, on one lane and on
/// three.
#[test]
fn the_shaped_stages_sanitise_an_unsanitised_catalogue_themselves() {
    let fixture = cut_block_of_two_designs();
    let settings = &fixture.settings;
    let messy = messy_catalogue();
    let clean = sanitize(&messy);
    let front = pareto_front(&clean);
    let ctx = ShapedCtx::new(&fixture.model, settings).expect("a shaped rough");
    let ctx = ShapedCtx {
        piece_cap: Some(SMALL_PIECE_CAP),
        ..ctx
    };
    let grid = ctx.choose_grid(settings);
    let on = &mut |_: super::super::PlanProgress| true;
    let size_table = grid
        .size_table_lanes(settings, &front, 1, on)
        .expect("the size table builds");
    let clip_params = BuildClipParams {
        grid: &grid,
        front: &front,
        non_box_planes: &ctx.non_box,
        mesh: ctx.mesh.as_deref(),
        size_table: &size_table,
        settings,
        slice: 0..grid.cells[0],
        cached_classes: None,
    };
    let clipped = build_clipped_table_jobs(&clip_params, 1, on).expect("the clipped table builds");
    let mut mixed = Vec::new();
    for order in CutOrder::ALL {
        mixed.extend(
            plan_shaped_for_order(&grid, &clipped, &ctx, &front, order, settings, on)
                .expect("an order"),
        );
    }
    let best = best_layout_valued(&mixed, &clean).expect("a best layout");
    let classes = clipped.into_classes();
    for lanes in [1, 3] {
        type Stage = fn(&ShapedAltParams<'_>) -> Option<Vec<LayoutGroup>>;
        let params = |all_designs| ShapedAltParams {
            grid: &grid,
            classes: &classes,
            ctx: &ctx,
            all_designs,
            best,
            settings,
            lanes,
        };
        let stages: [(&str, Stage); 4] = [
            ("chain", |p| plan_shaped_design_cap(p, &mut |_| true)),
            ("branch", |p| {
                plan_shaped_design_cap_branch(p, &mut |_| true)
            }),
            ("alternatives", |p| {
                plan_shaped_alternatives(p, &mut |_| true)
            }),
            ("singles", |p| {
                plan_shaped_single_designs(p, 3, &mut |_| true)
            }),
        ];
        let mut grouped = 0;
        for (name, stage) in stages {
            let want = group_bits(&stage(&params(&clean)).expect("the stage finishes"));
            grouped += want.len();
            let got = group_bits(&stage(&params(&messy)).expect("the stage finishes"));
            assert_eq!(got, want, "{name}, lanes = {lanes}");
        }
        assert!(grouped > 0, "the stages must give groups to compare");
    }
}

/// Every pool the shaped refinement uses is sanitised already, as the plain pools are: the
/// Pareto front of the mixed group, the design-cap chain and its second branch (`pool_without`),
/// the alternatives (`pareto_front` of the remaining designs) and the single designs
/// (`vec![design]`), on the cut block with the small piece table.
#[test]
fn every_shaped_group_pool_is_already_sanitised() {
    for fixture in [cut_block(), cut_block_of_two_designs()] {
        let (front, groups) = shaped_groups(&fixture);
        assert_eq!(sanitize(&front), front, "the front");
        assert!(!groups.is_empty(), "the shaped stages must give groups");
        for (index, group) in groups.iter().enumerate() {
            assert!(!group.pool.is_empty(), "group {index} has a pool");
            assert_eq!(sanitize(&group.pool), group.pool, "shaped group {index}");
        }
    }
}
