//! Tests of M3, the table size: the seed grid, what a seed is, the refusals and the gate.

use super::{brilliant_base, diamond};
use crate::{
    design::{ConstraintTier, CutMeet, CutMeetAnchor, Design, ScheduleMeta, TierRef},
    explore::{
        base::BaseAnalysis,
        gate::check,
        moves::{
            BuildRefusal, Move, Seed, SeedLimits,
            table::{TABLE_WIDTH_CHANGES_PCT, TableMethod, TableParams, TableSize, build},
        },
        types::{ExploreOptions, GirdleState, MoveFamily, WeaknessKind},
    },
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint};

/// The value of the named extra of a seed's record.
fn extra(seed: &Seed, name: &str) -> f64 {
    seed.params
        .extra
        .iter()
        .find(|(held, _)| *held == name)
        .map(|&(_, value)| value)
        .expect("the record names it")
}

/// The position of the table: the tier at zero degrees on the crown side.
fn table_position(base: &BaseAnalysis) -> usize {
    base.design
        .tiers
        .iter()
        .position(|tier| tier.angle_deg == 0.0 && tier.angle_deg.is_sign_positive())
        .expect("the brilliant has a table")
}

/// The base of the brilliant with no tier at zero degrees on the crown side, so it has no table.
fn base_without_table() -> BaseAnalysis {
    let mut base = brilliant_base();
    let table = table_position(&base);
    base.design.tiers[table].angle_deg = 1.0;
    base
}

/// The brilliant has a table and a crown, so the move applies; unsensed it names no weakness.
#[test]
fn it_applies_to_the_brilliant_without_naming_a_weakness() {
    let base = brilliant_base();
    let applies = TableSize
        .applies(&base)
        .expect("the brilliant has a table and a crown");
    assert_eq!(applies.addresses, [] as [WeaknessKind; 0]);
    assert!(!applies.control);
    assert_eq!(TableSize.family(), MoveFamily::Table);
}

/// A design without a table gets no seed and no applicability.
#[test]
fn it_does_not_apply_without_a_table() {
    let base = base_without_table();
    assert!(TableSize.applies(&base).is_none());
    assert_eq!(TableSize.seeds(&base, &SeedLimits::new(8)), [] as [Seed; 0]);
}

/// The seeds are the same list in the same order on every call, numbered by position, one at most
/// for each width change, and no more than the limit.
#[test]
fn the_seed_order_is_fixed_and_capped() {
    let base = brilliant_base();
    let limits = SeedLimits::new(8);
    let first = TableSize.seeds(&base, &limits);
    let second = TableSize.seeds(&base, &limits);
    assert_eq!(first, second);
    assert!(first.len() <= TABLE_WIDTH_CHANGES_PCT.len());
    for (at, seed) in first.iter().enumerate() {
        assert_eq!(seed.params.ordinal, at);
    }
    let amounts: Vec<f64> = first.iter().filter_map(|seed| seed.params.amount).collect();
    assert!(amounts.windows(2).all(|pair| {
        let at = |amount: f64| {
            TABLE_WIDTH_CHANGES_PCT
                .iter()
                .position(|&held| held == amount)
        };
        at(pair[0]) < at(pair[1])
    }));
    assert_eq!(TableSize.seeds(&base, &SeedLimits::new(0)), [] as [Seed; 0]);
    assert!(TableSize.seeds(&base, &SeedLimits::new(1)).len() <= 1);
}

/// A pavilion-only run gets no table change.
#[test]
fn the_block_restriction_is_honoured() {
    let base = brilliant_base();
    let limits = SeedLimits {
        max_seeds: 8,
        options: ExploreOptions {
            block: Some(Block::Pavilion),
            ..ExploreOptions::default()
        },
    };
    assert_eq!(TableSize.seeds(&base, &limits), [] as [Seed; 0]);
}

/// A seed keeps every tier and every id; a turn changes one crown tier's angle by the recorded offset
/// and leaves the others, a re-pick changes no angle and cuts the table to a corner.
#[test]
fn every_seed_is_a_turn_or_a_repick() {
    let base = brilliant_base();
    for seed in TableSize.seeds(&base, &SeedLimits::new(8)) {
        let design = &seed.design;
        assert_eq!(seed.params.family, MoveFamily::Table);
        assert_eq!(design.tiers.len(), base.design.tiers.len());
        for position in 0..design.tiers.len() {
            assert_eq!(
                design.tier_id_at(position),
                base.design.tier_id_at(position)
            );
        }
        let table = table_position(&base);
        assert!(seed.params.tiers.contains(&table), "the table is named");
        let changed: Vec<usize> = (0..design.tiers.len())
            .filter(|&position| {
                design.tiers[position].angle_deg.to_bits()
                    != base.design.tiers[position].angle_deg.to_bits()
            })
            .collect();
        if extra(&seed, "method") == 0.0 {
            assert_eq!(changed.len(), 1, "one crown tier turns");
            let turned = changed[0];
            assert!(seed.params.tiers.contains(&turned));
            assert_eq!(base.block_of(turned), Some(Block::Crown));
            let offset =
                design.tiers[turned].angle_deg.abs() - base.design.tiers[turned].angle_deg.abs();
            assert!((offset - seed.params.angle_offset_deg.expect("recorded")).abs() < 1e-9);
            assert!(seed.refine_tiers.contains(&turned));
        } else if extra(&seed, "method") == 2.0 {
            assert_eq!(changed, [] as [usize; 0], "a set size changes no angle");
            assert!(matches!(
                design.tiers[table].constraint,
                MeetConstraint::ScaleReference(_)
            ));
            assert_eq!(seed.adopts, [] as [usize; 0]);
        } else {
            assert_eq!(changed, [] as [usize; 0], "a re-pick changes no angle");
            assert!(matches!(
                design.tiers[table].constraint,
                MeetConstraint::MeetNamed(_)
            ));
            assert!(design.tier_meet_pick(table).is_some(), "cut to a corner");
            assert_eq!(seed.adopts, [] as [usize; 0]);
        }
        assert!(seed.refine_tiers.contains(&table));
        assert!(
            seed.refine_tiers
                .iter()
                .all(|&tier| tier < design.tiers.len())
        );
        for &adopted in &seed.adopts {
            assert!(matches!(
                base.design.tiers[adopted].constraint,
                MeetConstraint::ScaleReference(_)
            ));
            assert!(design.tier_meet_pick(adopted).is_some());
        }
    }
}

/// The table of a seed is wider or narrower than the base's, as the change asks.
#[test]
fn the_table_moves_the_way_the_change_asks() {
    let base = brilliant_base();
    let before = base
        .shape
        .table_width_pct
        .expect("the brilliant has a table");
    for seed in TableSize.seeds(&base, &SeedLimits::new(8)) {
        let change = seed.params.amount.expect("the change is recorded");
        let Some(after) = BaseAnalysis::build(&seed.design, &diamond(), None)
            .and_then(|analysis| analysis.shape.table_width_pct)
        else {
            continue;
        };
        if change < 0.0 {
            assert!(after < before, "{change} gave {after} from {before}");
        } else {
            assert!(after > before, "{change} gave {after} from {before}");
        }
        assert!((extra(&seed, "width_before_pct") - before).abs() < 1e-9);
    }
}

/// A seed that passes the gate keeps the girdle, the outline and the meets.
#[test]
fn seeds_that_pass_the_gate_stay_cuttable() {
    let base = brilliant_base();
    for seed in TableSize.seeds(&base, &SeedLimits::new(8)) {
        let Ok(gated) = check(&base, &seed.design, MoveFamily::Table) else {
            continue;
        };
        assert!(gated.floating.len() <= base.floating.len());
        if base.girdle_state() == GirdleState::Level {
            assert_eq!(gated.girdle, GirdleState::Level);
        }
        assert!(!gated.outline_changed);
        if gated.snapped.is_empty() {
            let solved = seed.design.solve().expect("a gated seed solves");
            let fresh = seed.design.cut_meets(&solved).expect("a gated seed closes");
            assert_eq!(gated.meets, fresh);
        }
    }
}

/// The cutting order of a seed lists every tier once.
#[test]
fn a_seed_keeps_one_cutting_order_over_all_tiers() {
    let base = brilliant_base();
    for seed in TableSize.seeds(&base, &SeedLimits::new(8)) {
        let mut flat: Vec<usize> = seed
            .design
            .cutting_order()
            .into_iter()
            .filter_map(|tier| match tier {
                TierRef::Flat(index) => Some(index),
                TierRef::Concave(_) => None,
            })
            .collect();
        flat.sort_unstable();
        let all: Vec<usize> = (0..seed.design.tiers.len()).collect();
        assert_eq!(flat, all);
    }
}

/// The crown mains meet only in the apex and on the girdle, so no table can meet a crown vertex.
fn pointless_crown_base() -> BaseAnalysis {
    let tiers = ConstraintTier::standard_round_brilliant()
        .into_iter()
        .filter(|tier| {
            ["Table", "Crown Main", "Girdle", "Pavilion Main"].contains(&tier.name.as_str())
        })
        .collect();
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        tiers,
    );
    BaseAnalysis::build(&design, &diamond(), None).expect("the four pinned tiers solve and close")
}

/// `SetSize` pins the table at the depth that gives the width, within the tolerance, keeps the tier
/// id and changes nothing else.
#[test]
fn set_size_builds_the_asked_width() {
    for base in [brilliant_base(), pointless_crown_base()] {
        let table = table_position(&base);
        let before = base.shape.table_width_pct.expect("the table has a width");
        for change in [-8.0, 8.0] {
            let params = TableParams {
                width_change_pct: change,
                method: TableMethod::SetSize,
            };
            let seed = build(&base, &params).expect("a depth gives the width");
            assert_eq!(extra(&seed, "method"), 2.0);
            assert_eq!(seed.design.tier_id_at(table), base.design.tier_id_at(table));
            assert!(matches!(
                seed.design.tiers[table].constraint,
                MeetConstraint::ScaleReference(_)
            ));
            assert_eq!(seed.adopts, [] as [usize; 0]);
            for position in 0..base.design.tiers.len() {
                if position != table {
                    assert_eq!(seed.design.tiers[position], base.design.tiers[position]);
                }
            }
            let target = before * (1.0 + change / 100.0);
            let after = BaseAnalysis::build(&seed.design, &diamond(), None)
                .and_then(|analysis| analysis.shape.table_width_pct)
                .expect("the seed has a table");
            assert!(
                (after - target).abs() <= 0.6,
                "{change}: {after} for {target}"
            );
        }
    }
}

/// A seed set by size that passes the gate is reported as such exactly when the walk reads the
/// table as "Set table size".
#[test]
fn the_gate_reports_a_table_set_by_size() {
    let base = pointless_crown_base();
    let table = table_position(&base);
    let params = TableParams {
        width_change_pct: -8.0,
        method: TableMethod::SetSize,
    };
    let seed = build(&base, &params).expect("a depth gives the width");
    if let Ok(gated) = check(&base, &seed.design, MoveFamily::Table) {
        let sized = matches!(
            gated.meets.tiers[table],
            CutMeet::Anchor(CutMeetAnchor::SetTableSize)
        );
        assert_eq!(gated.table_set_by_size, sized);
    }
}

/// A seed set by size is made only where neither meet-keeping method is.
#[test]
fn the_meet_keeping_methods_come_first() {
    for base in [brilliant_base(), pointless_crown_base()] {
        let first = TableSize.seeds(&base, &SeedLimits::new(8));
        assert_eq!(first, TableSize.seeds(&base, &SeedLimits::new(8)));
        for seed in &first {
            if extra(seed, "method") != 2.0 {
                continue;
            }
            let change = seed.params.amount.expect("the change is recorded");
            for method in [TableMethod::TurnCrown, TableMethod::Repick] {
                let params = TableParams {
                    width_change_pct: change,
                    method,
                };
                assert!(build(&base, &params).is_err(), "{method:?} {change}");
            }
        }
    }
}

/// `build` refuses what its row refuses.
#[test]
fn build_refuses_what_its_row_refuses() {
    let base = brilliant_base();
    for method in [
        TableMethod::TurnCrown,
        TableMethod::Repick,
        TableMethod::SetSize,
    ] {
        for change in [0.0, f64::NAN, f64::INFINITY, -100.0, -250.0] {
            let params = TableParams {
                width_change_pct: change,
                method,
            };
            assert_eq!(
                build(&base, &params).unwrap_err(),
                BuildRefusal::NotApplicable,
                "{method:?} {change}"
            );
        }
        let params = TableParams {
            width_change_pct: -8.0,
            method,
        };
        assert_eq!(
            build(&base_without_table(), &params).unwrap_err(),
            BuildRefusal::NotApplicable
        );
    }
}
