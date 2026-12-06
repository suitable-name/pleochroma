//! Tests of the pure parts of stage 6: the probe pool, the kept set by the probed score, the
//! continuation budget, the refinement scope with its spans, and the tiers the cutting-error test
//! moves. No test runs a search.

use super::{PAVILION_MAIN, brilliant_base};
use crate::{
    explore::{
        base::BaseAnalysis,
        moves::Seed,
        search::{
            REFINE_ANGLE_SPAN_DEG, REFINE_NEIGHBOUR_SPAN_DEG, Ranked, changed_tiers, continuations,
            deal_by_family, kept_jobs, probe_pool, probed_ranking, refine_bounds, refine_tier_set,
        },
        types::{MoveFamily, MoveParams, RefineScope},
    },
    optics_hints::SAFE_MARGIN_DEG,
    optimize::angle_is_variable,
};
use pleochroma::geometry::meet_solver::Block;
use std::collections::{BTreeMap, BTreeSet};

/// A screened seed of the family with index `family`.
const fn ranked(job: usize, family: usize, utility: f32) -> Ranked {
    Ranked {
        job,
        family,
        utility,
    }
}

/// Two families: family 0 holds jobs 0 to 2, family 1 jobs 3 and 4.
fn two_families() -> Vec<Ranked> {
    vec![
        ranked(0, 0, 0.8),
        ranked(1, 0, 0.5),
        ranked(2, 0, 0.4),
        ranked(3, 1, 0.3),
        ranked(4, 1, 0.2),
    ]
}

/// Asserts `a` and `b` are the same angle.
fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} against {b}");
}

/// A seed of the base's design with the pavilion mains turned by one degree.
fn pavilion_seed(base: &BaseAnalysis) -> Seed {
    let mut design = base.design.clone();
    design.tiers[PAVILION_MAIN].angle_deg += 1.0;
    let mut seed = Seed::new(design, MoveParams::new(MoveFamily::Pavilion));
    seed.refine_tiers = BTreeSet::from([PAVILION_MAIN]);
    seed
}

#[test]
fn the_probe_pool_deals_per_family_by_utility_then_job() {
    let seeds = vec![
        ranked(0, 0, 0.5),
        ranked(1, 0, 0.9),
        ranked(2, 0, 0.9),
        ranked(3, 1, 0.1),
        ranked(4, 1, 0.7),
    ];
    // Family 0 is 1, 2, 0 (the tie goes to the lower job); family 1 is 4, 3.
    assert_eq!(deal_by_family(&seeds, 2, 10), vec![1, 4, 2, 3]);
    assert_eq!(probe_pool(&seeds, 2, 1_000, 20), vec![1, 4, 2, 3]);
    assert_eq!(probe_pool(&seeds, 1, 1_000, 20), vec![1, 4]);
    assert_eq!(probe_pool(&seeds, 0, 1_000, 20), [] as [usize; 0]);
}

#[test]
fn the_probe_pool_is_cut_to_what_the_solves_pay_for() {
    let seeds = vec![
        ranked(0, 0, 0.5),
        ranked(1, 0, 0.9),
        ranked(2, 0, 0.9),
        ranked(3, 1, 0.1),
        ranked(4, 1, 0.7),
    ];
    // 60 solves at 20 evaluations: three probes, taken from the front of the dealing order.
    assert_eq!(probe_pool(&seeds, 2, 60, 20), vec![1, 4, 2]);
    assert_eq!(probe_pool(&seeds, 2, 19, 20), [] as [usize; 0]);
    assert_eq!(probe_pool(&seeds, 2, 60, 0), [] as [usize; 0]);
}

#[test]
fn a_seed_below_the_keep_cut_is_kept_when_its_probe_is_best() {
    let seeds = two_families();
    // By seed utility the single kept seed of family 0 is job 0.
    assert_eq!(kept_jobs(&seeds, 1, 10), vec![0, 3]);
    // Job 2 was below the cut, but its probe scored 0.9.
    let probed = BTreeMap::from([(2, 0.9_f32)]);
    assert_eq!(
        kept_jobs(&probed_ranking(&seeds, &probed), 1, 10),
        vec![2, 3]
    );
    assert_eq!(
        kept_jobs(&probed_ranking(&seeds, &probed), 2, 10),
        vec![2, 3, 0, 4]
    );
}

#[test]
fn a_probe_that_got_worse_does_not_displace_a_better_seed() {
    let seeds = two_families();
    let probed = BTreeMap::from([(0, 0.1_f32), (1, 0.2_f32)]);
    let ranking = probed_ranking(&seeds, &probed);
    assert_eq!(ranking, seeds, "the seed utility stands");
    assert_eq!(kept_jobs(&ranking, 1, 10), vec![0, 3]);
}

#[test]
fn ties_in_the_kept_set_go_to_the_lower_job() {
    let seeds = two_families();
    // Job 1 probed to exactly job 0's seed utility.
    let probed = BTreeMap::from([(1, 0.8_f32)]);
    assert_eq!(
        kept_jobs(&probed_ranking(&seeds, &probed), 1, 10),
        vec![0, 3]
    );
    let equal = vec![ranked(7, 2, 0.5), ranked(5, 2, 0.5), ranked(6, 2, 0.5)];
    assert_eq!(kept_jobs(&equal, 3, 10), vec![5, 6, 7]);
}

#[test]
fn the_kept_set_is_never_fewer_than_one_per_family() {
    let seeds = two_families();
    assert_eq!(kept_jobs(&seeds, 0, 10), vec![0, 3]);
    assert_eq!(kept_jobs(&[], 0, 10), [] as [usize; 0]);
    // The final scoring cut still applies, from the front of the dealing order.
    assert_eq!(kept_jobs(&seeds, 2, 3), vec![0, 3, 1]);
}

#[test]
fn the_continuation_budget_pays_the_first_in_line() {
    let pooled = BTreeSet::from([1]);
    // Job 3 refines for 6 (no probe), job 1 continues for 6 - 3, job 2 no longer fits.
    let paid = continuations(&[3, 1, 2], &pooled, 10, 6, 3);
    assert_eq!(paid, BTreeMap::from([(1, 3), (3, 6)]));
    // A pooled job whose probe already used all its evaluations has nothing left to do.
    let none = continuations(&[1], &pooled, 10, 3, 3);
    assert_eq!(none, BTreeMap::new());
    assert_eq!(
        continuations(&[1], &pooled, 0, 6, 3),
        BTreeMap::new(),
        "no solves left"
    );
}

#[test]
fn the_scope_seed_is_the_seeds_own_tiers() {
    let base = brilliant_base();
    let seed = pavilion_seed(&base);
    assert_eq!(
        refine_tier_set(RefineScope::Seed, &base, &seed),
        seed.refine_tiers
    );
}

#[test]
fn the_scope_blocks_adds_only_tiers_of_the_touched_blocks() {
    let base = brilliant_base();
    let seed = pavilion_seed(&base);
    let set = refine_tier_set(RefineScope::Blocks, &base, &seed);
    assert!(seed.refine_tiers.is_subset(&set));
    assert!(set.len() > seed.refine_tiers.len(), "the other mains join");
    for &tier in set.difference(&seed.refine_tiers) {
        assert_eq!(base.block_of(tier), Some(Block::Pavilion), "tier {tier}");
        assert!(angle_is_variable(seed.design.tiers[tier].angle_deg));
    }
    for tier in base.tiers_of_block(Block::Pavilion) {
        if angle_is_variable(seed.design.tiers[tier].angle_deg) {
            assert!(set.contains(&tier), "pavilion tier {tier}");
        }
    }
    for tier in base.tiers_of_block(Block::Crown) {
        assert!(!set.contains(&tier), "crown tier {tier} was not touched");
    }
}

#[test]
fn the_scope_stone_is_every_variable_tier() {
    let base = brilliant_base();
    let seed = pavilion_seed(&base);
    let set = refine_tier_set(RefineScope::Stone, &base, &seed);
    let every: BTreeSet<usize> = seed
        .design
        .tiers
        .iter()
        .enumerate()
        .filter(|(_, tier)| angle_is_variable(tier.angle_deg))
        .map(|(at, _)| at)
        .collect();
    assert_eq!(set, every);
    assert!(set.len() > refine_tier_set(RefineScope::Blocks, &base, &seed).len());
    assert!(
        base.tiers_of_block(Block::Crown)
            .iter()
            .any(|tier| set.contains(tier))
    );
}

#[test]
fn the_neighbour_span_is_narrower_than_the_seed_span() {
    const {
        assert!(REFINE_NEIGHBOUR_SPAN_DEG < REFINE_ANGLE_SPAN_DEG);
    }
    let wide = refine_bounds(34.5, 24.4, REFINE_ANGLE_SPAN_DEG);
    close(wide.0, 31.5);
    close(wide.1, 37.5);
    let narrow = refine_bounds(34.5, 24.4, REFINE_NEIGHBOUR_SPAN_DEG);
    close(narrow.0, 33.0);
    close(narrow.1, 36.0);
}

#[test]
fn a_pavilion_range_stays_above_the_critical_angle() {
    let floor = 40.0 + SAFE_MARGIN_DEG;
    let wide = refine_bounds(-41.0, 40.0, REFINE_ANGLE_SPAN_DEG);
    close(wide.0, -44.0);
    close(wide.1, -floor);
    let narrow = refine_bounds(-41.0, 40.0, REFINE_NEIGHBOUR_SPAN_DEG);
    close(narrow.0, -42.5);
    close(narrow.1, -floor);
    // A tier near the top of the safe range keeps its upper end below it.
    let steep = refine_bounds(88.0, 24.4, REFINE_ANGLE_SPAN_DEG);
    close(steep.0, 85.0);
    close(steep.1, 89.0);
}

#[test]
fn the_changed_tiers_are_those_whose_angle_bits_differ() {
    let before = brilliant_base().design;
    let mut after = before.clone();
    assert_eq!(changed_tiers(&before, &after), BTreeSet::new());
    after.tiers[PAVILION_MAIN].angle_deg += 0.5;
    after.tiers[0].angle_deg += 0.25;
    assert_eq!(
        changed_tiers(&before, &after),
        BTreeSet::from([0, PAVILION_MAIN])
    );
}
