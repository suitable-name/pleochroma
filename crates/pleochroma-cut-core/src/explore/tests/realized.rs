//! The move recorded for a path describes what Apply gets, even when refinement changed the seed.

use super::{
    GIRDLE, LOWER_GIRDLE, PAVILION_MAIN, brilliant, brilliant_base, diamond,
    golden::floating_pentalume, new_pavilion_tier,
};
use crate::{
    design::Design,
    edit::Edit,
    explore::{
        BaseAnalysis, ExploreResult, Move, MoveFamily, MoveParams, SeedLimits,
        moves::{
            culet::CuletFacets,
            split::{self, SplitParams},
        },
        realized::single_step,
        realized_params,
    },
};
use pleochroma::optics::materials::GemMaterial;

const CROWN_MAIN: usize = 2;

#[test]
fn a_refined_angle_replaces_the_seeds_angle() {
    let material = GemMaterial::by_name("Sapphire").expect("sapphire is built in");
    let base =
        BaseAnalysis::build(&floating_pentalume(), &material, None).expect("the fixture solves");
    let added = base.design.tiers.len();
    let seed = CuletFacets
        .seeds(&base, &SeedLimits::new(8))
        .into_iter()
        .find(|seed| {
            let tier = &seed.design.tiers[added];
            tier.indices.len() == 10 && tier.angle_deg == -38.5
        })
        .expect("a ten-facet culet at 38.5 degrees");
    let before = (&base.design, &base.shape);
    let unchanged = realized_params(&seed.params, before, (&seed.design, &base.shape));
    assert_eq!(unchanged.angle_deg, Some(38.5));

    let mut delivered = seed.design;
    delivered.tiers[added].angle_deg = -40.2;
    let figures = super::utility::healthy_inputs().figures;
    let step = single_step(
        &base,
        MoveFamily::Culet,
        &seed.params,
        (&delivered, &base.shape),
        0.1,
        &figures,
    );
    let tier = &step.design.tiers[added];
    assert_eq!(tier.angle_deg, -40.2);
    assert_eq!(tier.indices.len(), 10);
    assert_eq!(
        step.params.tier_codes[0],
        step.design.tier_codes().flat[added].code
    );
    assert_eq!(step.params.count_change, Some(10));
    assert_eq!(step.params.angle_deg, Some(40.2));
    assert_eq!(seed.params.angle_deg, Some(38.5), "the seed stays nominal");
}

#[test]
fn an_existing_pavilion_code_cannot_stand_in_for_the_added_culet() {
    let base = brilliant_base();
    let mut seed = MoveParams::new(MoveFamily::Culet);
    seed.tier_codes = vec![base.codes[PAVILION_MAIN].clone()];
    seed.index_set
        .clone_from(&base.design.tiers[PAVILION_MAIN].indices);
    seed.angle_deg = Some(38.5);
    seed.count_change = Some(10);
    let unchanged = (&base.design, &base.shape);
    let actual = realized_params(&seed, unchanged, unchanged);
    assert_eq!(actual.angle_deg, None);
    assert_eq!(actual.count_change, None);
}

#[test]
fn star_and_break_angles_belong_to_the_added_tier() {
    let base = brilliant_base();
    for (family, nominal, refined) in [
        (MoveFamily::Star, 15.0, 15.75),
        (MoveFamily::BreakFacets, 43.0, 44.25),
        (MoveFamily::BreakFacets, -46.0, -47.25),
    ] {
        let mut after = base.design.clone();
        let added = after.tiers.len();
        let tier = new_pavilion_tier("Added", refined);
        let main = if refined < 0.0 {
            PAVILION_MAIN
        } else {
            CROWN_MAIN
        };
        let mut seed = MoveParams::new(family);
        seed.tiers = vec![main];
        seed.tier_codes = vec![tier.name.clone(), base.codes[main].clone()];
        seed.index_set.clone_from(&tier.indices);
        seed.angle_deg = Some(nominal);
        after
            .apply_edit(Edit::AddTier { index: added, tier })
            .expect("add a tier");
        let before = (&base.design, &base.shape);
        let actual = realized_params(&seed, before, (&after, &base.shape));
        assert_eq!(actual.angle_deg, Some(refined), "{family:?}");
        assert_eq!(extra(&actual, "facets"), Some(8.0));
        let missing = realized_params(&seed, before, before);
        assert_eq!(missing.angle_deg, None, "the named tier is absent");
    }
}

#[test]
fn a_split_reports_only_an_angle_shared_by_both_tiers() {
    let mut design = brilliant();
    design.meta.mirror = false;
    let base =
        BaseAnalysis::build(&design, &diamond(), None).expect("the mirrorless brilliant solves");
    let seed = split::build(
        &base,
        &SplitParams {
            tier: PAVILION_MAIN,
            teeth: 1,
            angle_offset_deg: 0.8,
        },
    )
    .expect("the mains split in two");
    let mut after = seed.design;
    assert_eq!(after.tiers.len(), design.tiers.len() + 1);
    let before = (&design, &base.shape);
    after.tiers[PAVILION_MAIN].angle_deg = -42.5;
    after.tiers[PAVILION_MAIN + 1].angle_deg = -42.5;
    let together = realized_params(&seed.params, before, (&after, &base.shape));
    assert_eq!(together.angle_deg, Some(-42.5));
    after.tiers[PAVILION_MAIN + 1].angle_deg = -43.0;
    let apart = realized_params(&seed.params, before, (&after, &base.shape));
    assert_eq!(apart.angle_deg, None);
}

#[test]
fn a_refined_crown_reports_its_real_factor() {
    let mut base = brilliant_base();
    base.design.tiers[CROWN_MAIN].angle_deg = 34.5;
    let mut after = base.design.clone();
    after.tiers[CROWN_MAIN].angle_deg = 36.0;
    let mut seed = MoveParams::new(MoveFamily::Crown);
    seed.tiers = vec![0, CROWN_MAIN]; // Includes the adopted horizontal table.
    seed.amount = Some(1.08);
    let actual = realized_params(&seed, (&base.design, &base.shape), (&after, &base.shape));
    let expected = 36.0_f64.to_radians().tan() / 34.5_f64.to_radians().tan();
    assert!((actual.amount.expect("crown factor") - expected).abs() < 1e-12);
}

#[test]
fn pavilion_factors_follow_tier_ids_and_average_the_separate_changes() {
    let mut base = brilliant_base();
    base.design.tiers[PAVILION_MAIN].angle_deg = -40.0;
    base.design.tiers[LOWER_GIRDLE].angle_deg = -45.0;
    let mut after = base.design.clone();
    after.tiers[PAVILION_MAIN].angle_deg = -42.0;
    after.tiers[LOWER_GIRDLE].angle_deg = -44.0;
    after.tiers.swap(PAVILION_MAIN, LOWER_GIRDLE);
    after.tier_ids.swap(PAVILION_MAIN, LOWER_GIRDLE);
    let mut seed = MoveParams::new(MoveFamily::Pavilion);
    seed.tiers = vec![GIRDLE, PAVILION_MAIN, LOWER_GIRDLE];
    seed.amount = Some(1.03);
    let actual = realized_params(&seed, (&base.design, &base.shape), (&after, &base.shape));
    let main = 42.0_f64.to_radians().tan() / 40.0_f64.to_radians().tan();
    let lower = 44.0_f64.to_radians().tan() / 45.0_f64.to_radians().tan();
    assert!((actual.amount.expect("pavilion factor") - f64::midpoint(main, lower)).abs() < 1e-12);
    seed.tiers = vec![0, GIRDLE];
    let absent = realized_params(&seed, (&base.design, &base.shape), (&after, &base.shape));
    assert_eq!(absent.amount, None, "no measurable factor");
}

fn extra(params: &MoveParams, name: &str) -> Option<f64> {
    let mut matches = params.extra.iter().filter(|(key, _)| *key == name);
    let value = matches.next().map(|(_, value)| *value);
    assert!(matches.next().is_none(), "duplicate {name}");
    value
}

#[test]
fn pair_shifts_follow_the_named_tiers_and_use_angle_magnitudes() {
    let mut base = brilliant_base();
    base.design.tiers[CROWN_MAIN].angle_deg = 34.5;
    base.design.tiers[PAVILION_MAIN].angle_deg = -41.0;
    let mut seed = MoveParams::new(MoveFamily::Pair);
    seed.tiers = vec![CROWN_MAIN, PAVILION_MAIN];
    seed.tier_codes = vec![
        base.codes[CROWN_MAIN].clone(),
        base.codes[PAVILION_MAIN].clone(),
    ];
    seed.extra = vec![("crown_shift_deg", 1.0), ("pavilion_shift_deg", -1.0)];
    let mut after = base.design.clone();
    after.tiers[CROWN_MAIN].angle_deg = 33.25;
    after.tiers[PAVILION_MAIN].angle_deg = -42.5;
    after.tiers.swap(PAVILION_MAIN, LOWER_GIRDLE);
    after.tier_ids.swap(PAVILION_MAIN, LOWER_GIRDLE);
    let actual = realized_params(&seed, (&base.design, &base.shape), (&after, &base.shape));
    assert_eq!(extra(&actual, "crown_shift_deg"), Some(-1.25));
    assert_eq!(extra(&actual, "pavilion_shift_deg"), Some(1.5));

    // The old position still exists, but the moved tier no longer does.
    after.tiers.remove(LOWER_GIRDLE);
    after.tier_ids.remove(LOWER_GIRDLE);
    let missing = realized_params(&seed, (&base.design, &base.shape), (&after, &base.shape));
    assert_eq!(extra(&missing, "crown_shift_deg"), Some(-1.25));
    assert_eq!(extra(&missing, "pavilion_shift_deg"), None);
}

fn table_seed() -> MoveParams {
    let mut seed = MoveParams::new(MoveFamily::Table);
    seed.amount = Some(-5.0);
    seed.extra = vec![
        ("width_before_pct", 60.0),
        ("width_after_pct", 57.0),
        ("method", 1.0),
    ];
    seed
}

#[test]
fn a_table_width_is_read_from_the_shapes() {
    let base = brilliant_base();
    let mut before = base.shape;
    before.table_width_pct = Some(57.0);
    let mut after = base.shape;
    after.table_width_pct = Some(53.0);
    let actual = realized_params(
        &table_seed(),
        (&base.design, &before),
        (&base.design, &after),
    );
    assert!((actual.amount.expect("relative change") + 400.0 / 57.0).abs() < 1e-12);
    assert_eq!(extra(&actual, "width_before_pct"), Some(57.0));
    assert_eq!(extra(&actual, "width_after_pct"), Some(53.0));
    assert_eq!(extra(&actual, "method"), Some(1.0));
}

#[test]
fn an_unmeasured_table_width_never_falls_back_to_the_request() {
    let base = brilliant_base();
    for (old, new) in [(None, Some(53.0)), (Some(57.0), None), (None, None)] {
        let mut before = base.shape;
        before.table_width_pct = old;
        let mut after = base.shape;
        after.table_width_pct = new;
        let actual = realized_params(
            &table_seed(),
            (&base.design, &before),
            (&base.design, &after),
        );
        assert_eq!(actual.amount, None);
        assert_eq!(extra(&actual, "width_before_pct"), old);
        assert_eq!(extra(&actual, "width_after_pct"), new);
        assert_eq!(extra(&actual, "method"), Some(1.0));
    }
}

#[test]
fn a_table_turn_reads_the_crown_angle_after_the_table_code() {
    let mut base = brilliant_base();
    base.design.tiers[CROWN_MAIN].angle_deg = 34.5;
    let mut after = base.design.clone();
    after.tiers[CROWN_MAIN].angle_deg = 36.0;
    let mut seed = MoveParams::new(MoveFamily::Table);
    seed.tiers = vec![0, CROWN_MAIN];
    seed.tier_codes = vec![base.codes[0].clone(), base.codes[CROWN_MAIN].clone()];
    seed.extra = vec![("method", 0.0)];
    seed.angle_deg = Some(35.0);
    seed.angle_offset_deg = Some(0.5);
    let actual = realized_params(&seed, (&base.design, &base.shape), (&after, &base.shape));
    assert_eq!(actual.angle_deg, Some(36.0));
    assert_eq!(actual.angle_offset_deg, Some(1.5));
}

/// Both probing fixtures use angle factors. The sapphire fixture also adds culet facets.
/// Neither move reorders the old tiers, so we can inspect the same positions on both designs.
pub(super) fn assert_path_numbers(base: &Design, result: &ExploreResult) -> usize {
    let mut culets = 0;
    for path in &result.paths {
        let last = path.steps.last().expect("a path has a step");
        assert_eq!(path.design, last.design);
        assert_eq!(path.params, last.params);
        assert_eq!(path.chain.len(), path.steps.len());
        let mut before = base;
        for (step, params) in path.steps.iter().zip(&path.chain) {
            assert_eq!(params, &step.params);
            assert_eq!(params.family, step.family);
            let after = &step.design;
            match step.family {
                MoveFamily::Culet => {
                    let added = before.tiers.len();
                    assert_eq!(after.tiers.len(), added + 1);
                    assert_eq!(params.tier_codes[0], after.tier_codes().flat[added].code);
                    let angle = after.tiers[added].angle_deg.abs();
                    assert!((params.angle_deg.expect("a culet angle") - angle).abs() < 1e-9);
                    culets += 1;
                }
                MoveFamily::Crown | MoveFamily::Pavilion => {
                    let mut ratios = Vec::new();
                    for &position in &params.tiers {
                        let old = before.tiers[position].angle_deg.abs();
                        if old > 0.0 && old < 90.0 {
                            let new = after.tiers[position].angle_deg.abs();
                            ratios.push(new.to_radians().tan() / old.to_radians().tan());
                        }
                    }
                    assert_ne!(ratios, [] as [f64; 0]);
                    let factor = ratios.iter().sum::<f64>() / ratios.len() as f64;
                    assert!((params.amount.expect("a slope factor") - factor).abs() < 1e-9);
                }
                other => panic!("unexpected move {other:?}"),
            }
            before = after;
        }
    }
    culets
}
