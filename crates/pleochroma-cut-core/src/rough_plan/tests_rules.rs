//! The planner under orientation rules, the single-design DPs of a design cap of one, and
//! inputs that are finite but absurd.

use pleochroma::optics::materials::GemMaterial;

use super::{
    Axis, CandidateDesign, CutOrder, CutPlan, FitInput, LayoutCaps, MAX_EXTENT_MM, PlacedStone,
    PlanInput, PlanInputError, PlanSettings, RoughBase, RoughBlock, RoughLayout, RoughModel,
    StonePose, Valuer, best_layout_valued, choose_grid, fit_single_stones_by_rule,
    fit_single_stones_ruled,
    orientation::ResolvedRule,
    pareto::sanitize,
    piece::{ASSIGNMENTS, Norm, stone_value},
    plan::plan as plan_model,
    plan_rough, plan_single_designs, rank_indices, rank_indices_valued,
    shape::mesh_fixture::box_hull,
    tests::{box_design, close, cube, settings_with},
    tree::assignment_axes,
};
use crate::crystal_axis::{CrystalOrientation, OrientationRule, OrientationRuleKind, RuleStrength};

/// A rule that wants the table across the crystal axis, which points along the rough's y axis.
fn table_across(tolerance_deg: f64, strength: RuleStrength) -> ResolvedRule {
    ResolvedRule::from_rule(
        &OrientationRule {
            kind: OrientationRuleKind::TableAcross,
            tolerance_deg,
            strength,
        },
        CrystalOrientation::from_angles(0.0, 0.0, None),
        &GemMaterial::by_name("Sapphire").expect("sapphire is a built-in material"),
    )
    .expect("a rule that applies")
}

/// A stone of design `entry_id` and true volume `volume` in the planner's own pose of
/// assignment `orient`.
fn placed(entry_id: i64, volume: f64, orient: usize) -> PlacedStone {
    PlacedStone {
        entry_id,
        piece_origin_mm: [0.0; 3],
        piece_size_mm: [1.0; 3],
        stone_size_mm: [1.0; 3],
        table_axis: Axis::from_index(ASSIGNMENTS[orient][2]),
        carat: 0.0,
        volume_mm3: volume,
        pose: StonePose {
            center_mm: [0.5; 3],
            axes: assignment_axes(&ASSIGNMENTS[orient]),
            mm_per_unit: 1.0,
        },
    }
}

/// A sawn layout of `stones`.
fn layout_of(stones: Vec<PlacedStone>) -> RoughLayout {
    let total: f64 = stones.iter().map(|stone| stone.volume_mm3).sum();
    RoughLayout {
        cut_order: CutOrder::Xyz,
        stones,
        cut_plan: CutPlan { slabs: Vec::new() },
        total_carat: 0.0,
        total_volume_mm3: total,
        yield_fraction: 0.0,
        exact_fit: false,
    }
}

/// `fit_single_stones_by_rule` with no rules is `fit_single_stones_ruled` without a
/// rule, also for an empty hull list, where it merges nothing and gives an empty list (not a
/// cancel).
#[test]
fn fit_by_rule_with_no_rules_is_the_plain_ruled_fit_also_for_no_hulls() {
    let model = RoughModel::new(
        RoughBase::Block {
            x_mm: 12.0,
            y_mm: 12.0,
            z_mm: 12.0,
        },
        Vec::new(),
    );
    let settings = settings_with(1, 0.0, 0.0, 0.5);
    let inset = settings.skin_mm + settings.allowance_mm;
    let region = model.usable_halfspaces(inset).expect("region");
    let coarse = model
        .coarse_usable_halfspaces(inset)
        .expect("coarse region");
    let both = [box_hull(1, 1.0, 3.0, 1.0), box_hull(2, 1.0, 1.0, 1.0)];
    for hulls in [&both[..], &[]] {
        let input = FitInput {
            region: &region,
            coarse_region: &coarse,
            hulls,
            settings: &settings,
            keep: 2,
            mesh: None,
        };
        let by_rule = fit_single_stones_by_rule(&input, &|_| None, &mut |_| true);
        let ruled = fit_single_stones_ruled(&input, None, &mut |_| true);
        assert!(by_rule.is_some(), "not cancelled, {} hulls", hulls.len());
        assert_eq!(by_rule, ruled, "{} hulls", hulls.len());
        if hulls.is_empty() {
            assert_eq!(by_rule, Some(Vec::new()));
        } else {
            assert_eq!(by_rule.map(|fits| fits.len()), Some(2));
        }
    }
}

/// `plan()` fits the exact single stone under the rule of its design.
#[test]
fn plan_fits_the_exact_single_stone_under_the_rule_of_its_design() {
    // A tall design (its table normal is the long axis) under a Required Table Across rule of
    // 15 degrees, crystal axis along y, in a 12 mm cube with a stone cap of one. The largest
    // free-rotation fit lays the long axis along the space diagonal, 54 degrees off the
    // crystal axis; the stone the plan lists must stay in the cone.
    let model = RoughModel::new(
        RoughBase::Block {
            x_mm: 12.0,
            y_mm: 12.0,
            z_mm: 12.0,
        },
        Vec::new(),
    );
    let settings = PlanSettings {
        max_stones: 1,
        ..settings_with(1, 0.0, 0.0, 0.5)
    };
    let rule = table_across(15.0, RuleStrength::Required);
    let designs = [CandidateDesign {
        entry_id: 1,
        width: 1.0,
        length: 1.0,
        height: 3.0,
        volume: 3.0,
        orientation: Some(rule),
    }];
    let hulls = [box_hull(1, 1.0, 3.0, 1.0)];
    let input = PlanInput {
        model: &model,
        settings: &settings,
        designs: &designs,
        hulls: &hulls,
    };
    let layouts = plan_model(&input, &mut |_| true).expect("not cancelled");
    assert!(!layouts.is_empty(), "the rough yields layouts");
    for layout in &layouts {
        for stone in &layout.stones {
            let deviation = rule
                .deviation_for_axes(&stone.pose.axes)
                .expect("a proper pose");
            assert!(
                deviation <= 15.0 + 1e-6,
                "a listed stone (exact fit {}) is {deviation} degrees off the axis",
                layout.exact_fit
            );
        }
    }
    // The exact fit ties with the sawn layout of the same stone and may lose the ranking, so the
    // fit itself is checked under the rule.
    let inset = settings.skin_mm + settings.allowance_mm;
    let region = model.usable_halfspaces(inset).expect("region");
    let coarse = model
        .coarse_usable_halfspaces(inset)
        .expect("coarse region");
    let fits = fit_single_stones_by_rule(
        &FitInput {
            region: &region,
            coarse_region: &coarse,
            hulls: &hulls,
            settings: &settings,
            keep: 1,
            mesh: None,
        },
        &|_| Some(rule),
        &mut |_| true,
    )
    .expect("not cancelled");
    assert_eq!(fits.len(), 1, "the exact fit under the rule exists");
    let deviation = rule
        .deviation_for_axes(&fits[0].pose.axes)
        .expect("a proper pose");
    assert!(
        deviation <= 15.0 + 1e-6,
        "the exact fit is {deviation} degrees off the axis"
    );
    assert!(fits[0].volume_mm3 > 0.0);
}

/// A ranking orders by volume times the rule factor, not by raw volume.
#[test]
fn a_ranking_under_a_preferred_rule_orders_by_volume_times_the_factor() {
    // Preferred, 0.5 percent per degree beyond 5 degrees: a stone whose table is 90 degrees off
    // the crystal axis keeps 1 - 0.005 * 85 = 57.5 percent of its volume.
    let rule = table_across(
        5.0,
        RuleStrength::Preferred {
            weight_per_deg: 0.5,
        },
    );
    let designs = [CandidateDesign {
        orientation: Some(rule),
        ..box_design(1)
    }];
    // The table faces z in assignment 0 (90 degrees off) and y in assignment 2 (on the axis).
    let heavy_but_off = layout_of(vec![placed(1, 100.0, 0)]);
    let light_but_on = layout_of(vec![placed(1, 40.0, 2), placed(1, 40.0, 2)]);
    let layouts = [heavy_but_off, light_but_on];

    let valuer = Valuer::of(&designs);
    assert!(close(valuer.value(&layouts[0]), 57.5, 1e-12));
    assert!(close(valuer.value(&layouts[1]), 80.0, 1e-12));

    // By raw volume the one-stone layout leads, by value the two-stone one.
    assert_eq!(rank_indices(&layouts, 2), vec![0, 1]);
    assert_eq!(
        rank_indices_valued(&layouts, 2, LayoutCaps::NONE, &designs),
        vec![1, 0]
    );
    assert_eq!(best_layout_valued(&layouts, &[]), Some(&layouts[0]));
    assert_eq!(best_layout_valued(&layouts, &designs), Some(&layouts[1]));
    // Without a rule the value is the volume.
    assert_eq!(
        rank_indices_valued(&layouts, 2, LayoutCaps::NONE, &[box_design(1)]),
        vec![0, 1]
    );
}

/// The planned list is in order of volume times the rule factor.
#[test]
fn the_plan_lists_layouts_in_order_of_volume_times_the_factor() {
    let rule = table_across(
        5.0,
        RuleStrength::Preferred {
            weight_per_deg: 0.5,
        },
    );
    let designs = [CandidateDesign {
        entry_id: 1,
        width: 1.0,
        length: 1.0,
        height: 0.5,
        volume: 0.4,
        orientation: Some(rule),
    }];
    let rough = RoughBlock {
        x_mm: 10.0,
        y_mm: 20.0,
        z_mm: 10.0,
    };
    let settings = settings_with(1, 0.3, 0.2, 1.0);
    let layouts = plan_rough(&rough, &settings, &designs, &mut |_| true).expect("not cancelled");
    assert!(layouts.len() > 1);
    let valued = |layout: &RoughLayout| -> f64 {
        layout
            .stones
            .iter()
            .map(|stone| stone.volume_mm3 * rule.factor_for_axes(&stone.pose.axes))
            .sum()
    };
    for pair in layouts.windows(2) {
        assert!(
            valued(&pair[0]) >= valued(&pair[1]) * (1.0 - 1e-9),
            "{} then {}",
            valued(&pair[0]),
            valued(&pair[1])
        );
    }
}

/// A Preferred factor of 0 stays a feasible stone of value 0; only a Required one forbids.
#[test]
fn a_preferred_factor_of_zero_is_a_feasible_stone_of_no_value_and_a_required_one_is_forbidden() {
    // 200 percent per degree: every assignment whose table is off the crystal axis falls to 0.
    let preferred = CandidateDesign {
        orientation: Some(table_across(
            5.0,
            RuleStrength::Preferred {
                weight_per_deg: 200.0,
            },
        )),
        ..box_design(1)
    };
    let required = CandidateDesign {
        orientation: Some(table_across(5.0, RuleStrength::Required)),
        ..box_design(1)
    };
    let (soft, hard) = (Norm::of(&preferred), Norm::of(&required));
    for (orient, assignment) in ASSIGNMENTS.iter().enumerate() {
        let (soft_value, hard_value) = (
            stone_value(&soft, orient, [5.0; 3], 0.5),
            stone_value(&hard, orient, [5.0; 3], 0.5),
        );
        if assignment[2] == 1 {
            assert!(close(soft_value, 125.0, 1e-12), "{orient}: {soft_value}");
            assert!(close(hard_value, 125.0, 1e-12), "{orient}: {hard_value}");
        } else {
            assert!(
                soft_value.abs() <= f64::EPSILON,
                "{orient}: a feasible stone of value 0, got {soft_value}"
            );
            assert!(
                hard_value == f64::NEG_INFINITY,
                "{orient}: forbidden, got {hard_value}"
            );
        }
    }
}

/// An extent above the model limit is refused, so a huge cube gives no layouts instead of
/// an infinite volume.
#[test]
fn an_extent_above_the_model_limit_is_refused() {
    assert_eq!(cube(MAX_EXTENT_MM).validate(), Ok(()));
    assert!(matches!(
        cube(MAX_EXTENT_MM * 1.001).validate(),
        Err(PlanInputError::Extent { axis: Axis::X, .. })
    ));
    let huge = cube(1e103);
    assert!(huge.validate().is_err());
    let settings = settings_with(1, 0.3, 0.2, 1.0);
    assert_eq!(
        plan_rough(&huge, &settings, &[box_design(1)], &mut |_| true),
        Some(Vec::new())
    );
}

/// A design whose `l`, `h` or `f` ratio is not finite and positive is dropped.
#[test]
fn a_design_whose_ratios_are_not_finite_and_positive_is_dropped() {
    // The width's cube underflows to 0, so `V / W^3` is infinite.
    let thin = CandidateDesign {
        width: 1e-110,
        length: 1e-110,
        ..box_design(1)
    };
    // The height over the width overflows.
    let tall = CandidateDesign {
        width: 1e-10,
        length: 1.0,
        height: 1e300,
        ..box_design(2)
    };
    assert_eq!(sanitize(&[thin, tall]), Vec::new());
    assert_eq!(sanitize(&[thin, box_design(3), tall]), vec![box_design(3)]);
}

/// The sanitised list does not depend on the input order of candidates that differ in
/// their rule.
#[test]
fn the_sanitised_list_does_not_depend_on_the_order_of_candidates_that_differ_in_their_rule() {
    let first = CandidateDesign {
        orientation: Some(table_across(5.0, RuleStrength::Required)),
        ..box_design(1)
    };
    let second = CandidateDesign {
        orientation: Some(table_across(10.0, RuleStrength::Required)),
        ..box_design(1)
    };
    let plain = box_design(1);
    let forward = sanitize(&[first, second, plain]);
    assert_eq!(forward.len(), 3);
    assert_eq!(sanitize(&[plain, second, first]), forward);
    assert_eq!(sanitize(&[second, first, plain, first]), forward);
}

/// With a design cap of one the best design is also solved alone in staged cuts.
#[test]
fn a_design_cap_of_one_solves_the_best_design_alone_in_staged_cuts() {
    // 25 x 10 x 10 mm, kerf 0.3, allowance 0.2, a cube-like design with f = 0.6. The best equal
    // grid is two cubes of 9.6 mm (1061.6 mm^3); slabs of 10, 10 and 4.4 mm with the last one cut
    // in four give 1215.2 mm^3 by hand, and the DP on its unit grid stays above 1100.
    let rough = RoughBlock {
        x_mm: 25.0,
        y_mm: 10.0,
        z_mm: 10.0,
    };
    let settings = settings_with(1, 0.3, 0.2, 0.5);
    let design = CandidateDesign {
        volume: 0.6,
        ..box_design(1)
    };
    let grid = choose_grid(&rough, &settings);
    let groups = plan_single_designs(&grid, &sanitize(&[design]), 3, 1, &mut |_| true)
        .expect("not cancelled");
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].pool, vec![design]);
    let best = groups[0]
        .layouts
        .iter()
        .map(|layout| layout.total_volume_mm3)
        .fold(0.0, f64::max);
    assert!(best > 1100.0, "{best}");
    assert!(
        groups[0]
            .layouts
            .iter()
            .all(|layout| layout.design_count() == 1)
    );
}
