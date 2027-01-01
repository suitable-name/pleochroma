//! The lane-split stages of the pipeline on their own: the chunked single-stone fit against the
//! core's sequential fit, the refinement slots, the six cut orders and the cancel paths.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use pleochroma::optics::materials::GemMaterial;

use super::{
    super::{
        CutOrder, FitInput, fit_single_stones, fit_single_stones_by_rule, orientation::ResolvedRule,
    },
    fit_lanes::fit_single_stones_by_rule_lanes,
    stages::{refine_lanes, run_orders},
    tests_support::{LANES, Silent, marked_layout, plain_block},
};
use crate::{
    crystal_axis::{CrystalOrientation, OrientationRule, OrientationRuleKind, RuleStrength},
    rough_plan::fit::SingleFit,
};

/// The chunked single-stone fit without rules equals the core's sequential fit for any lane
/// count and any number of fits kept.
#[test]
fn the_chunked_single_stone_fit_equals_the_core_fit_for_any_lane_count() {
    let fixture = plain_block();
    let settings = &fixture.settings;
    let inset = settings.skin_mm + settings.allowance_mm;
    let region = fixture.model.usable_halfspaces(inset).expect("valid model");
    let coarse = fixture
        .model
        .coarse_usable_halfspaces(inset)
        .expect("valid model");
    for keep in [1, 2, 10] {
        let expected = fit_single_stones(
            &region,
            &coarse,
            &fixture.hulls,
            settings,
            keep,
            &mut |_| true,
        )
        .expect("the core fit finishes");
        assert_eq!(expected.len(), keep.min(fixture.hulls.len()));
        assert!(expected[0].volume_mm3 > 0.0);
        let input = FitInput {
            region: &region,
            coarse_region: &coarse,
            hulls: &fixture.hulls,
            settings,
            keep,
            mesh: None,
        };
        for lanes in LANES {
            let got = fit_single_stones_by_rule_lanes(
                &input,
                &BTreeMap::new(),
                lanes,
                &Silent::default(),
            )
            .expect("the chunked fit finishes");
            assert_eq!(got, expected, "keep = {keep}, lanes = {lanes}");
        }
    }
}

/// The rule-aware chunked fit equals the core's `fit_single_stones_by_rule` for any lane
/// count, for a Required and a Preferred rule on the first design (two groups of designs).
#[test]
fn the_rule_aware_chunked_fit_equals_the_core_fit_for_any_lane_count() {
    let fixture = plain_block();
    let settings = &fixture.settings;
    let inset = settings.skin_mm + settings.allowance_mm;
    let region = fixture.model.usable_halfspaces(inset).expect("valid model");
    let coarse = fixture
        .model
        .coarse_usable_halfspaces(inset)
        .expect("valid model");
    let material = GemMaterial::by_name("Sapphire").expect("a built-in material");
    let up = CrystalOrientation::from_angles(0.0, 0.0, None);
    let rule_for = |strength| {
        ResolvedRule::from_rule(
            &OrientationRule {
                kind: OrientationRuleKind::TableAcross,
                tolerance_deg: 15.0,
                strength,
            },
            up,
            &material,
        )
        .expect("a rule that applies")
    };
    let preferred = RuleStrength::Preferred {
        weight_per_deg: 0.5,
    };
    for strength in [RuleStrength::Required, preferred] {
        let rules: BTreeMap<i64, ResolvedRule> =
            BTreeMap::from([(fixture.hulls[0].entry_id, rule_for(strength))]);
        for keep in [1, 3] {
            let input = FitInput {
                region: &region,
                coarse_region: &coarse,
                hulls: &fixture.hulls,
                settings,
                keep,
                mesh: None,
            };
            let expected = fit_single_stones_by_rule(
                &input,
                &|entry_id| rules.get(&entry_id).copied(),
                &mut |_| true,
            )
            .expect("the core fit finishes");
            assert_ne!(expected.len(), 0);
            for lanes in LANES {
                let got =
                    fit_single_stones_by_rule_lanes(&input, &rules, lanes, &Silent::default())
                        .expect("the chunked fit finishes");
                assert_eq!(
                    got, expected,
                    "{strength:?}, keep = {keep}, lanes = {lanes}"
                );
            }
        }
    }
}

/// `fit_single_stones` is the plain (unruled) fit and stays that: the plan's entry
/// `fit_single_stones_by_rule` gives the same fits when no design has a rule, and the plan's
/// stages call the by-rule entry, never the plain one (the ranking by `volume * factor` is the
/// by-rule entry's work).
#[test]
fn the_unruled_entry_is_the_by_rule_entry_without_rules_only() {
    let fixture = plain_block();
    let settings = &fixture.settings;
    let inset = settings.skin_mm + settings.allowance_mm;
    let region = fixture.model.usable_halfspaces(inset).expect("valid model");
    let coarse = fixture
        .model
        .coarse_usable_halfspaces(inset)
        .expect("valid model");
    let keep = fixture.hulls.len();
    let input = FitInput {
        region: &region,
        coarse_region: &coarse,
        hulls: &fixture.hulls,
        settings,
        keep,
        mesh: None,
    };
    let plain = fit_single_stones(
        &region,
        &coarse,
        &fixture.hulls,
        settings,
        keep,
        &mut |_| true,
    )
    .expect("the plain fit finishes");
    let no_rules = fit_single_stones_by_rule(&input, &|_| None, &mut |_| true)
        .expect("the by-rule fit finishes");
    assert_eq!(no_rules, plain, "without rules the two entries agree");
}

/// The plan's fit stage ranks by the ruled value. A rule on the design that ranks
/// first unruled (its table 60 degrees off, Required or Preferred) leaves its fit smaller or
/// equal, the ranking is by `volume * factor` of the pose the fit is delivered in, and the
/// result is not the unruled fit's.
#[test]
fn the_plan_fit_ranks_by_the_ruled_value_not_the_unruled_volume() {
    let fixture = plain_block();
    let settings = &fixture.settings;
    let inset = settings.skin_mm + settings.allowance_mm;
    let region = fixture.model.usable_halfspaces(inset).expect("valid model");
    let coarse = fixture
        .model
        .coarse_usable_halfspaces(inset)
        .expect("valid model");
    let input = FitInput {
        region: &region,
        coarse_region: &coarse,
        hulls: &fixture.hulls,
        settings,
        keep: fixture.hulls.len(),
        mesh: None,
    };
    let hooks = Silent::default();
    let unruled = fit_single_stones_by_rule_lanes(&input, &BTreeMap::new(), 1, &hooks)
        .expect("the unruled fit finishes");
    assert_eq!(unruled.len(), fixture.hulls.len());
    let target = unruled[0].entry_id;
    let material = GemMaterial::by_name("Sapphire").expect("a built-in material");
    for strength in [
        RuleStrength::Required,
        RuleStrength::Preferred {
            weight_per_deg: 5.0,
        },
    ] {
        let rule = ResolvedRule::from_rule(
            &OrientationRule {
                kind: OrientationRuleKind::TableAcross,
                tolerance_deg: 15.0,
                strength,
            },
            CrystalOrientation::from_angles(60.0, 0.0, None),
            &material,
        )
        .expect("a rule that applies");
        let rules = BTreeMap::from([(target, rule)]);
        let ranked = fit_single_stones_by_rule_lanes(&input, &rules, 1, &hooks)
            .expect("the ruled fit finishes");
        let value = |fit: &SingleFit| {
            let factor = rules
                .get(&fit.entry_id)
                .map_or(1.0, |rule| rule.factor_for_exact_axes(&fit.pose.axes));
            fit.volume_mm3 * factor
        };
        for pair in ranked.windows(2) {
            assert!(
                value(&pair[0]) >= value(&pair[1]),
                "{strength:?}: ranked by the ruled value, {pair:?}"
            );
        }
        let own = |fits: &[SingleFit]| {
            fits.iter()
                .find(|fit| fit.entry_id == target)
                .map(|fit| fit.volume_mm3)
        };
        if let Some(ruled_volume) = own(&ranked) {
            assert!(
                ruled_volume <= own(&unruled).expect("the target fits unruled"),
                "{strength:?}: a rule never enlarges a fit"
            );
        }
        if matches!(strength, RuleStrength::Required) {
            assert_ne!(ranked, unruled, "a Required rule changes the plan's fit");
        }
    }
}

/// A fit without designs or without a keep is empty and reports nothing.
#[test]
fn a_fit_without_designs_or_a_keep_is_empty_and_reports_nothing() {
    let fixture = plain_block();
    let region = fixture.model.usable_halfspaces(0.2).expect("valid model");
    let hooks = Silent::recording();
    let none = FitInput {
        region: &region,
        coarse_region: &region,
        hulls: &[],
        settings: &fixture.settings,
        keep: 10,
        mesh: None,
    };
    assert_eq!(
        fit_single_stones_by_rule_lanes(&none, &BTreeMap::new(), 3, &hooks),
        Some(Vec::new())
    );
    let keep_nothing = FitInput {
        hulls: &fixture.hulls,
        keep: 0,
        ..none
    };
    assert_eq!(
        fit_single_stones_by_rule_lanes(&keep_nothing, &BTreeMap::new(), 3, &hooks),
        Some(Vec::new())
    );
    assert_eq!(hooks.events(), 0);
    assert_eq!(hooks.hints().len(), 0, "no hint was given");
}

/// A cancel inside the fit stops all lanes.
#[test]
fn a_cancel_inside_the_fit_stops_all_lanes() {
    let fixture = plain_block();
    let region = fixture.model.usable_halfspaces(0.2).expect("valid model");
    let input = FitInput {
        region: &region,
        coarse_region: &region,
        hulls: &fixture.hulls,
        settings: &fixture.settings,
        keep: 10,
        mesh: None,
    };
    for stop_after in [1, 3, 5] {
        let hooks = Silent::stopping_after(stop_after);
        assert!(fit_single_stones_by_rule_lanes(&input, &BTreeMap::new(), 3, &hooks).is_none());
    }
}

/// The refinement returns the slots in order for every lane count and reports one `Refine`
/// event per slot.
#[test]
fn the_refinement_returns_the_slots_in_order_for_every_lane_count() {
    for lanes in 1..=8 {
        let hooks = Silent::default();
        // The early slots take longest, so they finish last.
        let got = refine_lanes(11, lanes, &hooks, |slot| {
            std::thread::sleep(std::time::Duration::from_millis((11 - slot as u64) * 2));
            marked_layout(slot)
        })
        .expect("the refinement finishes");
        let slots: Vec<i64> = got.iter().map(|layout| layout.stones[0].entry_id).collect();
        assert_eq!(slots, (0..11).collect::<Vec<i64>>(), "lanes = {lanes}");
        assert_eq!(hooks.events(), 11, "one Refine event per slot");
    }
}

/// The refinement of nothing is empty, and a cancel returns `None` after exactly the slots
/// the events allowed.
#[test]
fn the_refinement_of_nothing_is_empty_and_a_cancel_returns_none() {
    let hooks = Silent::default();
    assert_eq!(refine_lanes(0, 4, &hooks, marked_layout), Some(Vec::new()));

    for lanes in [1, 4, 8] {
        let hooks = Silent::stopping_after(3);
        let worked = AtomicUsize::new(0);
        let got = refine_lanes(20, lanes, &hooks, |slot| {
            worked.fetch_add(1, Ordering::Relaxed);
            marked_layout(slot)
        });
        assert!(got.is_none(), "lanes = {lanes}");
        // The calling thread grants three slots and refuses the fourth, even on many lanes.
        assert_eq!(hooks.events(), 4, "lanes = {lanes}");
        assert_eq!(worked.load(Ordering::Relaxed), 3, "lanes = {lanes}");
    }
}

/// The cut orders run on no more threads than there are lanes or orders.
#[test]
fn the_cut_orders_run_on_no_more_threads_than_there_are_lanes_or_orders() {
    for (lanes, most) in [(1, 1), (2, 2), (20, 6)] {
        let names = Mutex::new(BTreeSet::new());
        let layouts = run_orders(lanes, &Silent::default(), |_order, _on| {
            names.lock().expect("lock").insert(
                std::thread::current()
                    .name()
                    .unwrap_or_default()
                    .to_string(),
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
            Some(Vec::new())
        });
        assert_eq!(layouts, Some(Vec::new()), "lanes = {lanes}");
        let threads = names.lock().expect("lock").len();
        assert!(
            (1..=most).contains(&threads),
            "{threads} threads for {lanes} lanes"
        );
    }
}

/// The cut orders come back in the fixed order whatever finishes first, and each finished
/// order is announced.
#[test]
fn the_cut_orders_come_back_in_the_fixed_order_whatever_finishes_first() {
    let hooks = Silent::recording();
    let layouts = run_orders(6, &hooks, |order, _on| {
        let index = CutOrder::ALL
            .iter()
            .position(|&candidate| candidate == order)
            .expect("a known order");
        // The early orders take longest.
        std::thread::sleep(std::time::Duration::from_millis((6 - index as u64) * 4));
        Some(vec![marked_layout(index)])
    })
    .expect("every order finishes");
    let slots: Vec<i64> = layouts.iter().map(|l| l.stones[0].entry_id).collect();
    assert_eq!(slots, vec![0, 1, 2, 3, 4, 5]);
    assert_eq!(hooks.hints().len(), 6, "one OrderFinished per order");
}
