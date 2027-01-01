//! Fixture tests of the verified repair search (`verify.rs`): one on a library design, with
//! generated counterparts that run without the library.

use super::*;
use pleochroma_vault::test_designs::{self, TestDesign};
use std::collections::BTreeSet;

/// A library design, its tiers with one anchor per block, and printed figures that belong to
/// the same design with its crown anchor 25 % larger: the plain solve is off, so the search
/// has something to repair.
struct Fixture {
    gear: u32,
    tiers: Vec<MeetTierInput>,
    targets: ExternalProportions,
}

/// `None` without the design library (the caller skips; a skip is not a pass). A design the
/// library has but that gives no fixture fails the test.
fn fixture() -> Option<Fixture> {
    fixture_from_text(test_designs::asc(TestDesign::OctabarX).as_deref())
        .unwrap_or_else(|error| panic!("the library design gives no fixture: {error}"))
}

// Measured on Linux on the `OctabarX` fixture. The printed figures of the three
// scores come from exact-incidence face rings chained from shared edges.
const BASELINE_SCORE: f64 = 0.042_836_429_450_069_38;
const BEST_MOVE_SCORE: f64 = 0.009_595_686_757_807_559;
const TIERS_WHERE_RULES_DIFFER: usize = 10;
const FINAL_SCORE: f64 = 0.009_595_686_757_807_559;
const PIPELINE_RUNS: usize = 36;

/// `actual` equals `expected` within a relative 1e-9.
fn near(actual: f64, expected: f64) -> bool {
    (actual - expected).abs() <= 1.0e-9 * expected.abs().max(1.0)
}

/// The fixture built from the `.asc` text of a design: `Ok(None)` without a text (the design
/// is absent), an error for a text that is there and gives no fixture.
fn fixture_from_text(text: Option<&str>) -> Result<Option<Fixture>, String> {
    let Some(text) = text else {
        return Ok(None);
    };
    let schedule = pleochroma_formats::asc::parse_asc(text)
        .map_err(|error| format!("does not parse: {error}"))?;
    if schedule.tiers.len() < 3 {
        return Err(format!("has {} tiers, needs 3", schedule.tiers.len()));
    }
    let mut tiers = super::super::meet_tier_inputs_from_asc(&schedule);
    for (tier, input) in schedule.tiers.iter().zip(&mut tiers).take(3) {
        input.constraint = MeetConstraint::ScaleReference(tier.mast);
    }
    let gear = schedule.gear_teeth_abs();
    let mut printed = tiers.clone();
    printed[2].constraint = MeetConstraint::ScaleReference(schedule.tiers[2].mast * 1.25);
    let solved = SolveContext::new(gear, &printed)
        .run_pipeline(&BTreeMap::new(), &BTreeMap::new(), &SolveControl::default())
        .expect("an unused control never cancels");
    let planes: Vec<(glam::DVec3, f64)> = super::super::try_tier_instance_normals(gear, &printed)
        .expect("valid tier inputs")
        .iter()
        .zip(&solved.mast)
        .flat_map(|(normals, &mast)| normals.iter().map(move |&n| (n, mast)))
        .collect();
    let metrics = crate::geometry::stone_metrics::measure_solid(&planes)
        .ok_or_else(|| "has no closed solid".to_string())?;
    let w = metrics.width_axis;
    let targets = ExternalProportions {
        vol_w3: Some(metrics.volume / (w * w * w)),
        lw: Some(metrics.length_axis / w),
        hw: Some(metrics.total_height / w),
        ..Default::default()
    };
    Ok(Some(Fixture {
        gear,
        tiers,
        targets,
    }))
}

/// A square column of half width 1 with a four-sided roof of 45 degrees on each end, written
/// as a design file: girdle walls, pavilion, crown. Both roof masts are `1.5 / sqrt(2)`, so
/// each apex is 1.5 from the middle.
const GENERATED_DESIGN: &str = "GemCad 5.0\n\
    g 4 0.0\n\
    y 1 n\n\
    I 1.54\n\
    a 90.0 1.0 1 2 3 4\n\
    a -45.0 1.0606601717798212 1 2 3 4\n\
    a 45.0 1.0606601717798212 1 2 3 4\n";

/// Absent, partly present and malformed fixture sources are told apart, and a valid
/// generated one gives the figures worked out by hand. Fails when a design that is there but
/// broken counts as absent, so the library test would skip and pass.
#[test]
fn an_absent_design_is_told_apart_from_a_broken_one() {
    let folder =
        std::env::temp_dir().join(format!("pleochroma-meet-fixture-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a fixture folder");
    let library = folder.join("designs.sqlite");
    let skip = |library: Option<&std::path::Path>| {
        let mut report = Vec::new();
        let text = test_designs::asc_reporting(library, TestDesign::OctabarX, &mut report);
        (text, String::from_utf8(report).expect("a UTF-8 skip line"))
    };

    // No library at all.
    let (text, report) = skip(None);
    assert!(report.starts_with("skipped:"), "{report}");
    assert!(matches!(fixture_from_text(text.as_deref()), Ok(None)));

    // A library with another design only.
    test_designs::write_library(&library, TestDesign::Rbc445, GENERATED_DESIGN);
    let (text, report) = skip(Some(&library));
    assert!(report.contains("is not in the library"), "{report}");
    assert!(matches!(fixture_from_text(text.as_deref()), Ok(None)));

    // The design is there and broken: text that is no design, too few tiers, walls only.
    test_designs::write_library(&library, TestDesign::OctabarX, "not a design");
    let (text, report) = skip(Some(&library));
    assert_eq!(report, "");
    assert!(fixture_from_text(text.as_deref()).is_err());
    let too_few = "GemCad 5.0\ng 4 0.0\ny 1 n\nI 1.54\na 90.0 1.0 1 2 3 4\n";
    let error = fixture_from_text(Some(too_few)).err();
    assert!(
        error.as_ref().is_some_and(|e| e.contains("needs 3")),
        "{error:?}"
    );
    let walls = "GemCad 5.0\ng 4 0.0\ny 1 n\nI 1.54\na 90.0 1.0 1\na 90.0 1.0 2\na 90.0 1.0 3\n";
    let error = fixture_from_text(Some(walls)).err();
    assert!(
        error
            .as_ref()
            .is_some_and(|e| e.contains("no closed solid")),
        "{error:?}"
    );
    std::fs::remove_dir_all(&folder).expect("the fixture folder is removed");

    // The control: the generated design builds. The printed crown mast is 25 % larger, so
    // the crown apex is at 1.875: height 3.375 over width 2, and each roof holds its apex
    // height times the square's area 4 minus 8/3 (the integral of max(|x|, |z|)).
    let built = fixture_from_text(Some(GENERATED_DESIGN))
        .expect("the generated design is sound")
        .expect("the generated design is there");
    assert_eq!((built.gear, built.tiers.len()), (4, 3));
    let ratio = |value: Option<f64>| value.expect("a printed figure");
    let vol = ratio(built.targets.vol_w3);
    assert!(near(vol, 49.0 / 48.0), "Vol/W^3 {vol}");
    assert!(near(ratio(built.targets.lw), 1.0));
    assert!(near(ratio(built.targets.hw), 27.0 / 16.0));
}

/// The winning repair of the library test on a generated solid. A box of half width 1
/// and height 1.2 with one 45 degree facet at a corner: the plain solve cuts the corner at
/// the second level, mast `1 - 0.6 / sqrt(2)`; the figures printed are the uncut box's, which
/// the first-touch level (mast `1 + 0.6 / sqrt(2)`) alone gives. Fails when the search does
/// not try level 0, does not commit it, or does not stop at the accepted trial.
#[test]
fn the_repair_search_wins_on_a_generated_solid() {
    let anchor = |angle_deg: f64, indices: Vec<f64>, mast: f64| MeetTierInput {
        angle_deg,
        indices,
        constraint: MeetConstraint::ScaleReference(mast),
        names: vec![],
        pick: None,
    };
    let tiers = vec![
        anchor(90.0, vec![0.0, 1.0, 2.0, 3.0], 1.0),
        anchor(0.0, vec![], 0.6),
        anchor(-0.0, vec![], 0.6),
        MeetTierInput {
            angle_deg: 45.0,
            indices: vec![0.5],
            constraint: MeetConstraint::MeetExisting,
            names: vec![],
            pick: None,
        },
    ];
    // Volume 2 * 2 * 1.2 = 4.8 and height 1.2 over width 2.
    let targets = ExternalProportions {
        vol_w3: Some(0.6),
        lw: Some(1.0),
        hw: Some(0.6),
        ..Default::default()
    };
    let cut = 0.6 * std::f64::consts::FRAC_1_SQRT_2;
    let plain = super::super::solve_meet_points(4, &tiers);
    assert!(near(plain[3].mast, 1.0 - cut), "plain {}", plain[3].mast);

    let (solved, report) = solve_meet_points_verified(4, &tiers, &targets, &[]);
    assert!(near(solved[3].mast, 1.0 + cut), "solved {}", solved[3].mast);
    assert!(report.initial_score > VERIFY_ACCEPT_TOL, "{report:?}");
    assert!(report.final_score <= VERIFY_ACCEPT_TOL, "{report:?}");
    assert!(report.accepted, "{report:?}");
    assert_eq!(report.overrides_applied, 1, "{report:?}");
    assert_eq!(report.anchor_moves_applied, 0, "{report:?}");
    // The plain run, then the first move (level 0), which is accepted at once.
    assert_eq!(report.pipeline_runs, 2, "{report:?}");
}

/// The alternatives the repair search took before the phase-1 pick was kept, written out:
/// [`VERIFY_ALT_LEVELS`] other than the index and below the level count of the *final*
/// (phase 3) pick.
fn old_rule_alternatives(last_pick: Option<(usize, usize)>) -> Vec<usize> {
    let Some((current_li, n_levels)) = last_pick else {
        return Vec::new();
    };
    VERIFY_ALT_LEVELS
        .iter()
        .copied()
        .filter(|&alt| alt != current_li && alt < n_levels)
        .collect()
}

/// On the `OctabarX` fixture the repair search, which takes its alternatives from the
/// phase-1 pick, reaches a residual at most that of the phase-3 rule (alternatives from the
/// final phase 3 pick, restricted to levels phase 1 has) and never ends above the plain solve.
/// The scores and counts are those measured on Linux. No library design
/// separates the two rules by score (both reach the same best move), so the run count does:
/// the search runs the pipeline 36 times, and the phase-3 pick gives 27. The rules differ on 10
/// tiers.
#[test]
fn the_repair_search_keeps_its_acceptance_on_the_fixture() {
    let Some(f) = fixture() else {
        test_designs::report_skip(
            "the_repair_search_keeps_its_acceptance_on_the_fixture: not run without OctabarX",
        );
        return;
    };
    let ctx = SolveContext::new(f.gear, &f.tiers);
    let control = SolveControl::default();
    let base = ctx
        .run_pipeline(&BTreeMap::new(), &BTreeMap::new(), &control)
        .expect("an unused control never cancels");
    let baseline = ctx
        .config_score(&base, &f.targets)
        .measured_value()
        .expect("fixture baseline has complete printed-proportion coverage");
    let mut cache: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    let mut residual = |tier: usize, alt: usize| -> f64 {
        *cache.entry((tier, alt)).or_insert_with(|| {
            let trial = ctx
                .run_pipeline(&BTreeMap::from([(tier, alt)]), &BTreeMap::new(), &control)
                .expect("an unused control never cancels");
            ctx.config_score(&trial, &f.targets)
                .measured_value()
                .unwrap_or(f64::INFINITY)
        })
    };
    let (mut best_new, mut best_old) = (baseline, baseline);
    let mut tiers_where_rules_differ = 0_usize;
    for tier in (0..f.tiers.len()).filter(|&i| !ctx.is_anchor[i]) {
        let new: Vec<usize> = level_moves(tier, base.phase1_pick[tier])
            .into_iter()
            .map(|mv| match mv {
                RepairMove::Level(_, alt) => alt,
                RepairMove::Anchor(..) => unreachable!("level moves only"),
            })
            .collect();
        let phase1_levels = base.phase1_pick[tier].map_or(0, |(_, n)| n);
        let old: Vec<usize> = old_rule_alternatives(base.last_pick[tier])
            .into_iter()
            .filter(|&alt| alt < phase1_levels)
            .collect();
        let as_set = |levels: &[usize]| levels.iter().copied().collect::<BTreeSet<usize>>();
        tiers_where_rules_differ += usize::from(as_set(&new) != as_set(&old));
        for alt in new {
            best_new = best_new.min(residual(tier, alt));
        }
        for alt in old {
            best_old = best_old.min(residual(tier, alt));
        }
    }
    assert!(near(baseline, BASELINE_SCORE), "baseline {baseline}");
    assert!(near(best_new, BEST_MOVE_SCORE), "best_new {best_new}");
    assert!(near(best_old, BEST_MOVE_SCORE), "best_old {best_old}");
    assert!(best_new <= best_old, "new {best_new} vs old {best_old}");
    assert_eq!(tiers_where_rules_differ, TIERS_WHERE_RULES_DIFFER);

    let (_, report) = solve_meet_points_verified(f.gear, &f.tiers, &f.targets, &[]);
    assert_eq!(report.initial_score.to_bits(), baseline.to_bits());
    assert!(near(report.initial_score, BASELINE_SCORE), "{report:?}");
    assert!(near(report.final_score, FINAL_SCORE), "{report:?}");
    assert!(report.final_score < report.initial_score, "{report:?}");
    assert!(report.accepted, "{report:?}");
    assert_eq!(report.overrides_applied, 1, "{report:?}");
    assert_eq!(report.anchor_moves_applied, 0, "{report:?}");
    assert_eq!(report.pipeline_runs, PIPELINE_RUNS, "{report:?}");
}
