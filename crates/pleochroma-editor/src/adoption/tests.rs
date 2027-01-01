//! Tests for the adoption report: which tiers [`AdoptionBaseline::capture`] takes, what
//! [`AdoptionBaseline::report_at`] compares, and the sentences for constructed moves. One test
//! goes through a real design (Cam's Portuguese, PC 45.140, public domain) and the solver.

use super::*;
use crate::{
    EditorSession,
    loading::design_from_asc_text,
    test_support::{brilliant_session, imported as with_import, tier_with_indices, with_target},
};
use pleochroma_cut_core::{Edit, History, PreformSpec, TierTarget};

/// Cam's Portuguese, verbatim, from the design library (`pleochroma_vault::test_designs`).
fn cams_portuguese() -> Option<String> {
    pleochroma_vault::test_designs::asc(pleochroma_vault::test_designs::TestDesign::CamsPortuguese)
}

/// A tier pinned to `mast` whose file stated "meet the existing facets".
fn imported(name: &str, angle_deg: f64, mast: f64) -> ConstraintTier {
    with_import(
        tier_with_indices(
            name,
            angle_deg,
            &[0.0, 24.0, 48.0, 72.0],
            MeetConstraint::ScaleReference(mast),
        ),
        MeetConstraint::MeetExisting,
    )
}

/// A design of the tiers `tiers`. It is never solved here: the tests hand in the masts.
fn design_of(tiers: Vec<ConstraintTier>) -> Design {
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers = tiers;
    design
}

/// Switches every tier of `design` at `positions` to its imported meet, as Adopt does.
fn adopt(design: &mut Design, positions: &[usize]) {
    for &position in positions {
        let stated = design.tiers[position]
            .imported_meet
            .clone()
            .expect("the tier has an imported meet");
        design.tiers[position].constraint = stated;
    }
}

fn solved_at(masts: &[f64]) -> Vec<SolvedTier> {
    masts
        .iter()
        .map(|&mast| SolvedTier {
            mast,
            strategy: SolveStrategy::DependencyOrder,
            detail: String::new(),
        })
        .collect()
}

#[test]
fn capture_takes_the_pinned_tiers_that_have_a_meet_to_adopt() {
    let mut adopted = imported("P2", -41.0, 0.9);
    adopted.constraint = MeetConstraint::MeetExisting;
    let mut plain = imported("P3", -39.0, 0.8);
    plain.imported_meet = None;
    let mut renamed_meet = imported("C1", 40.0, 0.7);
    renamed_meet.constraint = MeetConstraint::MeetNamed(vec!["P1".to_string()]);
    let design = design_of(vec![
        imported("P1", -43.0, 1.0),
        adopted,
        plain,
        renamed_meet,
    ]);

    let baseline = AdoptionBaseline::capture(&design, None);
    assert_eq!(baseline.offered.len(), 2);
    assert_eq!(baseline.offered[0].index, 0);
    assert_eq!(baseline.offered[0].name, "P1");
    assert_eq!(baseline.offered[0].prior, DepthSource::Depth(1.0));
    // C1 follows another meet than the file's: adopting it has no pinned depth to compare.
    assert_eq!(baseline.offered[1].index, 3);
    assert_eq!(baseline.offered[1].prior, DepthSource::Meet);
    assert!(!baseline.is_empty());
}

#[test]
fn capture_keeps_to_the_positions_it_is_given() {
    let design = design_of(vec![
        imported("P1", -43.0, 1.0),
        imported("P2", -41.0, 0.9),
        imported("P3", -39.0, 0.8),
    ]);
    let selected = BTreeSet::from([0, 2]);
    let baseline = AdoptionBaseline::capture(&design, Some(&selected));
    let positions: Vec<usize> = baseline.offered.iter().map(|tier| tier.index).collect();
    assert_eq!(positions, [0, 2]);

    let one = AdoptionBaseline::capture_one(&design, 1);
    assert_eq!(one.offered.len(), 1);
    assert_eq!(one.offered[0].name, "P2");
    assert!(AdoptionBaseline::capture_one(&design, 7).is_empty());
}

#[test]
fn one_tier_on_its_depth_says_so() {
    let mut design = design_of(vec![imported("P1", -43.0, 1.0), imported("P2", -41.0, 0.9)]);
    let baseline = AdoptionBaseline::capture_one(&design, 0);
    adopt(&mut design, &[0]);
    // 1e-5 of a stone of size 2: inside the meet tolerance (5e-5 of the size).
    let report = baseline
        .report_at(&design, &solved_at(&[1.000_02, 0.9]), Some(2.0), Some(5.0))
        .expect("the adopted tier is compared");
    assert_eq!(report.off(), [] as [&AdoptionShift; 0]);
    assert!(!report.is_notable());
    assert_eq!(report.sentence(), "P1's meet lands on its pinned depth.");
}

#[test]
fn one_tier_off_its_depth_gives_the_move_in_millimetres() {
    let mut design = design_of(vec![imported("P1", -43.0, 1.0), imported("P2", -41.0, 0.9)]);
    let baseline = AdoptionBaseline::capture_one(&design, 0);
    adopt(&mut design, &[0]);
    let report = baseline
        .report_at(&design, &solved_at(&[0.96, 0.9]), Some(2.0), Some(5.0))
        .expect("the adopted tier is compared");
    assert_eq!(report.off().len(), 1);
    assert!(report.is_notable());
    assert_eq!(
        report.sentence(),
        "P1's meet lands 0.20 mm deeper than its pinned depth."
    );
}

#[test]
fn several_tiers_name_the_moved_ones_largest_first() {
    let mut design = design_of(vec![
        imported("P1", -43.0, 1.0),
        imported("P2", -41.0, 1.0),
        imported("P3", -39.0, 1.0),
    ]);
    let baseline = AdoptionBaseline::capture(&design, None);
    adopt(&mut design, &[0, 1, 2]);
    let report = baseline
        .report_at(&design, &solved_at(&[0.999, 1.02, 1.0]), Some(2.0), None)
        .expect("the adopted tiers are compared");
    let moved: Vec<&str> = report
        .off()
        .iter()
        .map(|shift| shift.label.as_str())
        .collect();
    assert_eq!(moved, ["P2", "P1"]);
    assert_eq!(
        report.sentence(),
        "2 of 3 meets land off their pinned depths: P2 1.00 % of the stone's size shallower, \
         P1 0.050 % of the stone's size deeper."
    );
}

#[test]
fn several_tiers_on_their_depths_say_so_in_one_sentence() {
    let mut design = design_of(vec![imported("P1", -43.0, 1.0), imported("P2", -41.0, 0.9)]);
    let baseline = AdoptionBaseline::capture(&design, None);
    adopt(&mut design, &[0, 1]);
    let report = baseline
        .report_at(&design, &solved_at(&[1.0, 0.9]), Some(2.0), None)
        .expect("the adopted tiers are compared");
    assert_eq!(
        report.sentence(),
        "All 2 meets land on their pinned depths."
    );
}

#[test]
fn more_than_three_moved_tiers_are_counted() {
    let names = ["P1", "P2", "P3", "P4", "P5"];
    let mut design = design_of(
        names
            .iter()
            .map(|name| imported(name, -40.0, 1.0))
            .collect(),
    );
    let baseline = AdoptionBaseline::capture(&design, None);
    adopt(&mut design, &[0, 1, 2, 3, 4]);
    let report = baseline
        .report_at(
            &design,
            &solved_at(&[0.5, 0.6, 0.7, 0.8, 0.9]),
            Some(2.0),
            Some(1.0),
        )
        .expect("the adopted tiers are compared");
    assert_eq!(
        report.sentence(),
        "5 of 5 meets land off their pinned depths: P1 0.50 mm deeper, P2 0.40 mm deeper, \
         P3 0.30 mm deeper and 2 more."
    );
}

#[test]
fn an_unchanged_offer_has_nothing_to_report() {
    let design = design_of(vec![imported("P1", -43.0, 1.0), imported("P2", -41.0, 0.9)]);
    let baseline = AdoptionBaseline::capture_one(&design, 0);
    assert!(!baseline.is_empty());
    assert_eq!(
        baseline.report_at(&design, &solved_at(&[1.0, 0.9]), Some(2.0), None),
        None
    );
}

#[test]
fn an_undone_adopt_has_nothing_to_report() {
    let mut session = brilliant_session();
    session.design.tiers[6].imported_meet = Some(MeetConstraint::MeetExisting);
    let baseline = AdoptionBaseline::capture_one(&session.design, 6);
    assert!(session.adopt_imported_meet(6).unwrap());
    assert!(baseline.report(&session.design, &[]).is_some());
    assert!(session.undo().unwrap().is_some());
    assert_eq!(baseline.report(&session.design, &[]), None);
}

#[test]
fn a_tier_without_an_exact_solve_is_not_compared() {
    let mut design = design_of(vec![imported("P1", -43.0, 1.0), imported("P2", -41.0, 0.9)]);
    let baseline = AdoptionBaseline::capture(&design, None);
    adopt(&mut design, &[0, 1]);
    let mut solved = solved_at(&[1.0, 0.4]);
    solved[1].strategy = SolveStrategy::LeastSquaresFallback;
    let report = baseline
        .report_at(&design, &solved, Some(2.0), None)
        .expect("one tier is compared, one is counted");
    assert_eq!(report.shifts.len(), 1);
    assert_eq!(report.unsolved, 1);
    assert!(report.is_notable());
    assert_eq!(
        report.sentence(),
        "P1's meet lands on its pinned depth. 1 adopted tier has no exact solve, so its depth \
         is not compared."
    );
}

#[test]
fn a_stone_without_a_measured_size_reports_mast_units() {
    for mast in [1.0, 8.0] {
        let mut design = design_of(vec![imported("", -43.0, mast)]);
        let baseline = AdoptionBaseline::capture(&design, None);
        adopt(&mut design, &[0]);
        let report = baseline
            .report_at(&design, &solved_at(&[mast + 0.1]), None, None)
            .expect("the adopted tier is compared");
        assert_eq!(report.size, 0.0);
        assert_eq!(report.mm_per_unit, None);
        assert!(!report.is_notable());
        assert_eq!(
            report.sentence(),
            "tier 1 (P1)'s meet lands 0.1000 in mast units shallower than its pinned depth."
        );
    }
}

#[test]
fn a_solve_of_another_design_gives_no_report() {
    let mut design = design_of(vec![imported("P1", -43.0, 1.0), imported("P2", -41.0, 0.9)]);
    let baseline = AdoptionBaseline::capture(&design, None);
    adopt(&mut design, &[0]);
    assert_eq!(baseline.report(&design, &solved_at(&[1.0])), None);
}

/// P1 and P2 (pavilion), C1 and C2 (crown) and G1 (the girdle's only tier), all pinned to a
/// depth; every one but C2 has a meet its file stated.
fn two_blocks_and_a_girdle() -> Design {
    let mut plain = imported("C2", 30.0, 0.6);
    plain.imported_meet = None;
    design_of(vec![
        imported("P1", -43.0, 1.0),
        imported("P2", -41.0, 0.9),
        imported("C1", 40.0, 0.7),
        plain,
        imported("G1", 90.0, 1.0),
    ])
}

#[test]
fn a_tier_can_adopt_while_another_of_its_block_stays_pinned() {
    let mut design = two_blocks_and_a_girdle();
    // P1 and P2 can each adopt, because the other stays pinned. C1 can: C2 stays pinned. C2
    // has no meet, and G1 is the girdle's only tier.
    assert_eq!(adoptable(&design), [true, true, true, false, false]);
    // With P1 adopted, P2 is the pavilion's last pinned tier and P1 follows its meet already.
    adopt(&mut design, &[0]);
    assert_eq!(adoptable(&design), [false, false, true, false, false]);
}

#[test]
fn an_adopt_keeps_the_first_pinned_tier_of_a_block_it_would_empty() {
    let design = two_blocks_and_a_girdle();
    // Adopt All: the pavilion would lose both depths and the girdle its only one. The crown
    // keeps C2, which has no meet to adopt.
    assert_eq!(
        kept_pinned(&design, None),
        [(0, Block::Pavilion), (4, Block::Girdle)]
    );
    // One row: P2 alone leaves P1 pinned, G1 alone is the girdle's last depth.
    assert_eq!(
        kept_pinned(&design, Some(&BTreeSet::from([1]))),
        [] as [(usize, Block); 0]
    );
    assert_eq!(
        kept_pinned(&design, Some(&BTreeSet::from([4]))),
        [(4, Block::Girdle)]
    );
    // A selection of both pavilion tiers keeps the first.
    assert_eq!(
        kept_pinned(&design, Some(&BTreeSet::from([0, 1]))),
        [(0, Block::Pavilion)]
    );
}

#[test]
fn the_report_names_the_tiers_an_adopt_left_pinned() {
    let mut design = two_blocks_and_a_girdle();
    let baseline = AdoptionBaseline::capture(&design, None);
    // What Adopt All switches: P2 and C1. P1 and G1 are the depths their blocks keep.
    adopt(&mut design, &[1, 2]);
    let report = baseline
        .report_at(
            &design,
            &solved_at(&[1.0, 0.9, 0.7, 0.6, 1.0]),
            Some(2.0),
            None,
        )
        .expect("the adopted tiers are compared");
    assert_eq!(report.kept, ["P1", "G1"]);
    assert!(!report.is_notable());
    assert_eq!(
        report.sentence(),
        "All 2 meets land on their pinned depths. P1 and G1 stay pinned, because every block \
         needs one fixed depth."
    );
}

#[test]
fn a_refusal_says_which_tier_stays_pinned_and_why() {
    let design = design_of(vec![imported("P1", -43.0, 1.0), imported("", 90.0, 1.0)]);
    assert_eq!(refusal(&design, &[]), None);
    let one = refusal(&design, &kept_pinned(&design, Some(&BTreeSet::from([0]))))
        .expect("P1 is the pavilion's only depth");
    assert_eq!(one.reason, EditRefusal::LastFixedDepth);
    assert_eq!(one.index, 0);
    assert_eq!(
        one.to_string(),
        "P1 stays pinned: it is the only fixed depth of the pavilion, and every block needs \
         one. To adopt it, pin another pavilion tier to a depth first."
    );
    let both =
        refusal(&design, &kept_pinned(&design, None)).expect("both blocks keep their only depth");
    assert_eq!(
        both.to_string(),
        "Nothing is adopted: P1 and tier 2 (G1) are the only fixed depths of their blocks, and \
         every block needs one."
    );
}

#[test]
fn a_real_design_reports_the_tier_it_adopts() {
    let Some(text) = cams_portuguese() else {
        return;
    };
    let mut design = design_from_asc_text("fixture.asc", &text, None)
        .expect("the fixture parses")
        .design;
    let all = AdoptionBaseline::capture(&design, None);
    let position = all
        .offered
        .iter()
        .rev()
        .find(|row| matches!(row.prior, DepthSource::Depth(_)))
        .expect("the file states meets, so there is a tier to adopt")
        .index;
    let baseline = AdoptionBaseline::capture_one(&design, position);
    adopt(&mut design, &[position]);
    let solved = design
        .solve()
        .expect("every other tier is still pinned, so every block keeps an anchor");
    let report = baseline
        .report(&design, &solved)
        .expect("the adopted tier is in the report");
    assert_eq!(report.shifts.len() + report.unsolved, 1);
    assert!(report.size > 0.0);
    assert_ne!(report.sentence(), "");
}

#[test]
fn a_target_tier_is_a_fixed_depth_of_its_block() {
    let mut design = design_of(vec![imported("C1", 40.0, 1.0), imported("C2", 30.0, 0.9)]);
    design.ensure_tier_ids();
    let mut session = EditorSession::with_history(design, History::new());
    with_target(&mut session, 0, TierTarget::DepthMm(1.0));
    let design = &mut session.design;
    design.tiers[0].constraint = MeetConstraint::MeetNamed(vec!["C2".to_string()]);
    design.tiers[0].imported_meet = None;
    assert_eq!(kept_pinned(design, None), [] as [(usize, Block); 0]);
    assert_eq!(adoptable(design), [false, true]);
    design.tiers[1].constraint = MeetConstraint::MeetExisting;
    design.tiers[0].imported_meet = Some(MeetConstraint::MeetExisting);
    assert_eq!(kept_pinned(design, None), [(0, Block::Crown)]);
    assert_eq!(adoptable(design), [false, false]);
}

#[test]
fn a_kept_tier_is_not_counted_as_adopted() {
    let mut design = design_of(vec![imported("C1", 40.0, 1.0)]);
    design.ensure_tier_ids();
    let mut session = EditorSession::with_history(design, History::new());
    with_target(&mut session, 0, TierTarget::DepthMm(1.0));
    let baseline = AdoptionBaseline::capture(&session.design, None);
    assert!(session.adopt_all_imported_meets().is_err());
    let report = baseline.report(&session.design, &[]).unwrap();
    assert_eq!(report.unpinned, 0);
    assert_eq!(report.shifts, [] as [AdoptionShift; 0]);
    assert_eq!(report.kept, ["C1"]);
    assert_eq!(
        report.sentence(),
        "C1 stays pinned, because every block needs one fixed depth."
    );
}

#[test]
fn a_stated_depth_reports_its_move() {
    let mut session = brilliant_session();
    session.design.tiers[6].name = "P2".to_string();
    session.design.tiers[6].constraint = MeetConstraint::ScaleReference(1.0);
    session.design.tiers[6].imported_meet = Some(MeetConstraint::ScaleReference(0.9));
    let baseline = AdoptionBaseline::capture_one(&session.design, 6);
    assert!(session.adopt_imported_meet(6).unwrap());
    let report = baseline.report(&session.design, &[]).unwrap();
    assert_eq!(report.shifts.len(), 1);
    assert!((report.shifts[0].shift + 0.1).abs() < 1e-12);
    assert_eq!(
        report.sentence(),
        "P2's meet lands 0.1000 in mast units deeper than its pinned depth."
    );
}

#[test]
fn capture_counts_a_target_tier_as_unpinned() {
    let mut session = brilliant_session();
    with_target(&mut session, 6, TierTarget::DepthMm(1.0));
    session.design.tiers[6].imported_meet = Some(MeetConstraint::ScaleReference(0.0));
    let baseline = AdoptionBaseline::capture_one(&session.design, 6);
    assert_eq!(
        baseline.offered[0].prior,
        DepthSource::Target(TierTarget::DepthMm(1.0))
    );
    assert_eq!(baseline.report(&session.design, &[]), None);
    assert!(session.adopt_imported_meet(6).unwrap());
    let report = baseline.report(&session.design, &[]).unwrap();
    assert_eq!(report.unpinned, 1);
    assert_eq!(report.shifts, [] as [AdoptionShift; 0]);
    assert_eq!(
        report.sentence(),
        "1 adopted tier had no numeric mast to compare."
    );
    session.undo().unwrap();
    assert_eq!(baseline.report(&session.design, &[]), None);
}

#[test]
fn a_deleted_or_replaced_tier_cannot_inherit_an_adoption() {
    let mut session = brilliant_session();
    session.design.tiers[6].imported_meet = Some(MeetConstraint::MeetExisting);
    let original = session.design.tier_id_at(6).unwrap();
    let baseline = AdoptionBaseline::capture_one(&session.design, 6);
    let mut replacement = session.design.tiers[6].clone();
    replacement.constraint = MeetConstraint::MeetExisting;
    session.apply(Edit::RemoveTier { index: 6 }).unwrap();
    assert_eq!(baseline.report(&session.design, &[]), None);
    session
        .apply(Edit::AddTier {
            index: 6,
            tier: replacement,
        })
        .unwrap();
    assert_ne!(session.design.tier_id_at(6), Some(original));
    assert_eq!(baseline.report(&session.design, &[]), None);
}

#[test]
fn a_failed_solve_cannot_supply_a_size_or_scale_for_an_explicit_shift() {
    let mut session = brilliant_session();
    session.design.girdle_diameter_mm = Some(6.5);
    session.design.tiers[6].name = "P2".to_string();
    let original = session.design.tiers[6].constraint.clone();
    session.design.tiers[6].imported_meet = Some(original);
    let mast = session.design.solve().unwrap()[6].mast;
    session.design.tiers[6].constraint = MeetConstraint::ScaleReference(mast + 0.1);
    let baseline = AdoptionBaseline::capture_one(&session.design, 6);
    session.adopt_imported_meet(6).unwrap();
    let mut solved = session.design.solve().unwrap();
    let mm = baseline.report(&session.design, &solved).unwrap();
    assert!(mm.size > 0.0 && mm.mm_per_unit.is_some());
    assert!(mm.sentence().contains(" mm deeper"));
    session.design.girdle_diameter_mm = None;
    let percent = baseline.report(&session.design, &solved).unwrap();
    assert_eq!(percent.mm_per_unit, None);
    assert!(percent.sentence().contains(" % of the stone's size deeper"));
    session.design.girdle_diameter_mm = Some(6.5);
    solved[3].strategy = SolveStrategy::Failed;
    let report = baseline.report(&session.design, &solved).unwrap();
    assert_eq!(report.size, 0.0);
    assert_eq!(report.mm_per_unit, None);
    assert!(!report.is_notable());
    assert_eq!(
        report.sentence(),
        "P2's meet lands 0.1000 in mast units deeper than its pinned depth."
    );
}

#[test]
fn invalid_masts_and_overflow_never_produce_a_numeric_shift() {
    for (before, after) in [(f64::NAN, 1.0), (1.0, f64::INFINITY), (-f64::MAX, f64::MAX)] {
        let mut design = design_of(vec![imported("P2", -43.0, before)]);
        design.ensure_tier_ids();
        design.tiers[0].imported_meet = Some(MeetConstraint::ScaleReference(after));
        let baseline = AdoptionBaseline::capture(&design, None);
        adopt(&mut design, &[0]);
        let report = baseline.report(&design, &[]).unwrap();
        assert_eq!(report.unpinned + report.unsolved, 1);
        assert_eq!(report.shifts, [] as [AdoptionShift; 0]);
        assert!(!report.sentence().contains("inf"));
        assert!(!report.sentence().contains("NaN"));
    }
}

#[test]
fn an_unidentified_tier_must_match_the_original_row_apart_from_the_stated_rule() {
    let mut design = design_of(vec![imported("P1", -43.0, 1.0), imported("P2", -41.0, 0.9)]);
    assert_eq!(design.tier_id_at(0), None);
    let baseline = AdoptionBaseline::capture_one(&design, 0);
    assert!(!baseline.is_empty());
    adopt(&mut design, &[0]);
    let solved = solved_at(&[0.75, 0.9]);
    assert_eq!(
        baseline
            .report_at(&design, &solved, None, None)
            .unwrap()
            .shifts[0]
            .shift,
        -0.25
    );
    design.tiers[0].angle_deg = -44.0;
    assert_eq!(baseline.report_at(&design, &solved, None, None), None);
}

#[test]
fn a_different_rule_and_an_unselected_switch_are_not_adoption_of_the_offered_row() {
    let mut design = design_of(vec![imported("P1", -43.0, 1.0), imported("P2", -41.0, 0.9)]);
    design.ensure_tier_ids();
    let baseline = AdoptionBaseline::capture_one(&design, 0);
    adopt(&mut design, &[1]);
    design.tiers[0].constraint = MeetConstraint::MeetNamed(vec!["P2".to_string()]);
    assert_eq!(baseline.report(&design, &[]), None);
}

#[test]
fn an_unusable_solve_cannot_supply_a_plausible_meet_depth() {
    let mut design = design_of(vec![imported("P1", -43.0, 1.0), imported("P2", -41.0, 0.9)]);
    let baseline = AdoptionBaseline::capture_one(&design, 0);
    adopt(&mut design, &[0]);
    let mut rows = solved_at(&[0.95, 0.9]);
    rows[1].strategy = SolveStrategy::Failed;
    let report = baseline.report(&design, &rows).unwrap();
    assert_eq!(report.shifts, [] as [AdoptionShift; 0]);
    assert_eq!(report.unsolved, 1);

    let mut design = crate::solve_policy::tests::over_the_plane_cap();
    let raw = design.tiers[1].constraint.clone();
    design.tiers[1].imported_meet = Some(raw);
    design.tiers[1].constraint = MeetConstraint::ScaleReference(1.0);
    let baseline = AdoptionBaseline::capture_one(&design, 1);
    adopt(&mut design, &[1]);
    let report = baseline
        .report(&design, &solved_at(&[0.5, 0.8, 1.0]))
        .unwrap();
    assert_eq!(report.shifts, [] as [AdoptionShift; 0]);
    assert_eq!(report.unsolved, 1);
    assert_eq!(report.size, 0.0);
    assert_eq!(report.mm_per_unit, None);
}
