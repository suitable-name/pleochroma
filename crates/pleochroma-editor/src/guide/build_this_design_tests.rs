//! Tests of the "Build this design" generator: the lesson it writes for a library design,
//! followed step by step in a real [`EditorSession`] the way a learner would.

mod caller_and_errors;
mod compare;
mod errors;
mod follow;
mod literals;
mod names;
mod rebuild;
mod support;
mod tiers;

pub use support::{
    assert_compare_met, assert_rebuild_solves_to_the_original, follow_lesson, follow_to_the_end,
    masts_from_original, own_masts,
};

use super::{
    BUILD_ID_PREFIX, BuildGuideError, BuildPlan, COMPARE_STEP_TITLE, EIGHT_FOLD_INDICES, Goal,
    GoalContext, Guide, GuideCatalog, GuideCategory, GuideStep, SOLVE_STEP_TITLE, START_STEP_TITLE,
    TierRecipe, browser_rows, build_guide_id,
    build_text::{angle_text, index_text, indices_phrase, indices_text, mast_text, number_text},
    build_this_design::plan_lesson_tier,
    build_this_design_guide, build_this_design_plan, goal_met, is_build_guide_id,
    is_valid_guide_id, lesson_preform, record_completion, reference_design, same_index_set,
    solving_events::COMPARE_OPENED,
    tests::tier,
};
use crate::{
    EditorSession,
    loading::{design_from_asc_text, parse_index_list},
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolveStrategy, SolvedTier};
use pleochroma_cut_core::{
    ConstraintTier, Design, FreshDesignSpec, MaterialSelection, PreformSpec, ScheduleMeta,
    design::{ConcaveTier, ConcaveTool, ToolMotion},
};
use std::collections::BTreeSet;

/// The library key (a UUID) the fixtures' lessons are made for.
const KEY: &str = "5f0e7a52-1c3d-4c1e-9a55-0d6f3c2b7e11";

/// The title the fixtures' lessons are made for.
const TITLE: &str = "Standard Round Brilliant";

// ---------------------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------------------

/// A 96-tooth, 8-fold, mirrored design with these tiers and no solve behind it.
fn design_of(tiers: &[ConstraintTier]) -> Design {
    Design::new(
        PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        ScheduleMeta::standard_round_brilliant(),
        tiers.to_vec(),
    )
}

/// The standard round brilliant: eight tiers, each pinned to its depth.
fn rbc() -> Design {
    design_of(&ConstraintTier::standard_round_brilliant())
}

/// The round brilliant as a `.asc` import leaves it: every tier pinned, with what the file's
/// notes said each tier meets kept aside.
fn imported_rbc() -> Design {
    let mut design = rbc();
    for tier in &mut design.tiers {
        tier.imported_meet = match tier.name.as_str() {
            "Lower Girdle" => Some(MeetConstraint::MeetNamed(vec!["Pavilion Main".to_owned()])),
            "Culet" => Some(MeetConstraint::MeetExisting),
            "Crown Main" => Some(MeetConstraint::MeetNamed(vec!["Star".to_owned()])),
            "Upper Girdle" => Some(MeetConstraint::MeetNamed(vec!["Crown Main".to_owned()])),
            _ => None,
        };
    }
    design
}

/// The round brilliant with its table cut to the points where the stars and the crown mains
/// meet, every tier then pinned to its solved depth: a meet-point design as an import leaves
/// it, with a table depth that is a meet and no note of what meets what.
fn rbc_with_a_table_meet() -> Design {
    let mut design = rbc();
    let table = design
        .tiers
        .iter()
        .position(|tier| tier.name == "Table")
        .expect("the round brilliant has a table");
    design.tiers[table].constraint =
        MeetConstraint::MeetNamed(vec!["Star".to_owned(), "Crown Main".to_owned()]);
    let solved = design.solve().expect("the table meet solves");
    for (tier, placed) in design.tiers.iter_mut().zip(&solved) {
        tier.constraint = MeetConstraint::ScaleReference(placed.mast);
    }
    design
}

/// A design file of the solver's test fixtures as the library opens it: every tier pinned to
/// its recorded depth, what the file's notes say it meets kept aside.
fn imported(asc: &str) -> Design {
    design_from_asc_text("fixture.asc", asc, None)
        .expect("the fixture parses")
        .design
}

/// Tier names the tier form cannot take as they are: a repeat, a blank, a comma, a slash.
fn awkward_names() -> Design {
    design_of(&[
        tier("P1", -41.0, &EIGHT_FOLD_INDICES),
        tier("p1", -43.0, &EIGHT_FOLD_INDICES),
        tier("", 34.5, &EIGHT_FOLD_INDICES),
        tier("X,Y", 40.0, &EIGHT_FOLD_INDICES),
        tier("A/B", -45.0, &EIGHT_FOLD_INDICES),
        tier(" T ", 0.0, &[]),
        tier("G1", 90.0, &EIGHT_FOLD_INDICES),
    ])
}

/// Four evenly spaced positions per multi-position tier of [`ladder`]. A ladder of 46 or 62
/// tiers with these stays inside the solid engine's work limit when the generator checks the
/// typed lesson.
const LADDER_INDICES: [f64; 4] = [0.0, 24.0, 48.0, 72.0];

/// A girdle, `pavilion` pavilion tiers, `crown` crown tiers and a table, all pinned.
///
/// The rough is a 24-sided cylinder and the tiers carry four positions each, so the stone of
/// a design with 46 or more tiers still closes and measures within the solid engine's plane
/// and work limits. The 24-sided rough holds the same octagonal girdle as the 96-sided one.
fn ladder(pavilion: u32, crown: u32) -> Design {
    let mut tiers = vec![tier("G1", 90.0, &LADDER_INDICES)];
    tiers.extend((0..pavilion).map(|k| {
        tier(
            &format!("P{}", k + 1),
            -(30.0 + f64::from(k)),
            &LADDER_INDICES,
        )
    }));
    tiers.extend(
        (0..crown).map(|k| tier(&format!("C{}", k + 1), 10.0 + f64::from(k), &LADDER_INDICES)),
    );
    tiers.push(tier("T", 0.0, &[]));
    Design::new(
        PreformSpec::cylinder(24, 1.5, 1.0, 1.5),
        ScheduleMeta::standard_round_brilliant(),
        tiers,
    )
}

/// A concave tier on the pavilion side.
fn groove() -> ConcaveTier {
    ConcaveTier {
        name: "Groove".to_owned(),
        angle_deg: -42.0,
        indices: vec![0.0, 12.0],
        instructions: String::new(),
        tool: ConcaveTool::Cylinder,
        tool_azimuth_deg: 0.0,
        displacement: [0.0, 0.15, 0.03],
        diameter_ratio: 0.25,
        tool_angle_deg: None,
        motion: ToolMotion::Reciprocating,
    }
}

fn rbc_with_groove() -> Design {
    let mut design = rbc();
    design.concave_tiers.push(groove());
    design
}

fn plan_of(design: &Design) -> BuildPlan {
    build_this_design_plan(design, None, TITLE, KEY).expect("a lesson for this design")
}

fn guide_of(design: &Design) -> Guide {
    plan_of(design).guide
}

fn titles(guide: &Guide) -> Vec<&str> {
    guide.steps.iter().map(|step| step.title.as_str()).collect()
}

fn step_titled<'a>(guide: &'a Guide, title: &str) -> &'a GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("no step titled {title:?}"))
}

fn holds(goal: &Goal, design: &Design) -> bool {
    goal_met(goal, &GoalContext::new(design))
}

fn solved_with(masts: &[f64]) -> Vec<SolvedTier> {
    masts
        .iter()
        .map(|&mast| SolvedTier {
            mast,
            strategy: SolveStrategy::ScaleReference,
            detail: String::new(),
        })
        .collect()
}

// ---------------------------------------------------------------------------------------
// Following a lesson in a real editor session
// ---------------------------------------------------------------------------------------

/// The design the New Design dialog makes for `target`'s gear, symmetry, mirror and preform
/// (with the sizes the start step asks for).
fn dialog_design(target: &Design) -> EditorSession {
    EditorSession::from_spec(FreshDesignSpec {
        gear_teeth: target.meta.gear_teeth.abs(),
        symmetry_order: target.meta.symmetry_order,
        mirror: target.meta.mirror,
        material: MaterialSelection::none(),
        preform: lesson_preform(&target.preform),
    })
}

/// Types `recipe` into the tier form of `session` and adds the tier it makes.
fn type_recipe(session: &mut EditorSession, recipe: &TierRecipe) {
    let (at, edit) = plan_lesson_tier(&session.design, recipe.input())
        .unwrap_or_else(|error| panic!("the form refused {}: {error}", recipe.name));
    assert_eq!(at, session.design.tiers.len());
    session.apply(edit).expect("add tier");
}

#[test]
fn the_round_brilliant_lesson_can_be_followed_to_the_end() {
    follow_to_the_end(&rbc());
}

#[test]
fn an_imported_lesson_can_be_followed_to_the_end() {
    follow_to_the_end(&imported_rbc());
}

#[test]
fn awkward_tier_names_are_replaced_and_the_lesson_still_completes() {
    follow_to_the_end(&awkward_names());
}

#[test]
fn a_lesson_that_adds_a_tier_twice_says_so() {
    let design = design_of(&[ConstraintTier {
        angle_deg: -40.0,
        name: "P1".to_owned(),
        indices: vec![0.0],
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }]);
    let input = |index: i32, name: &'static str| crate::tier_save::TierFormInput {
        index,
        angle: "40",
        constraint_kind: 2,
        constraint_text: "0.5",
        name,
        indices: "0",
    };
    assert_eq!(
        plan_lesson_tier(&design, input(0, "P1")),
        Err("The tier is already there.".to_owned())
    );
    assert!(matches!(
        plan_lesson_tier(&design, input(-1, "P2")),
        Ok((1, pleochroma_cut_core::Edit::AddTier { .. }))
    ));
}

/// Imported names can contradict the signed angles. Only replace a name that Save
/// would use to move its tier, including a table whose angle would become minus zero.
#[test]
fn generated_names_keep_the_original_side_when_saved() {
    let mut target = rbc();
    for tier in &mut target.tiers {
        let name = match tier.name.as_str() {
            "Crown Main" => "P77",
            "Table" => "P88",
            "Pavilion Main" => "P32",
            "Culet" => "P19",
            _ => continue,
        };
        name.clone_into(&mut tier.name);
    }
    let plan = plan_of(&target);
    let session = follow_lesson(&target, &plan);
    for (at, name, typed, stored) in [
        (1, "P32", "-41.0", -41.0_f64),
        (3, "P19", "-0", -0.0),
        (4, "Star", "15.0", 15.0),
        (5, "C2", "34.5", 34.5),
        (7, "T", "0.0", 0.0),
    ] {
        let recipe = &plan.recipes[at];
        assert_eq!(recipe.name, name);
        assert_eq!(recipe.angle, typed);
        let saved = &session.design.tiers[at];
        assert_eq!(saved.name, name);
        assert_eq!(saved.angle_deg.to_bits(), stored.to_bits(), "{name}");
    }
    assert_compare_met(&plan, &session.design);
}

#[test]
fn a_large_lesson_can_be_followed_to_the_end() {
    follow_to_the_end(&ladder(22, 22));
}

#[test]
fn a_lesson_with_a_concave_tier_can_be_followed_to_the_end() {
    follow_to_the_end(&rbc_with_groove());
}

#[test]
fn a_target_with_a_negative_gear_is_rebuilt_on_the_positive_one() {
    let mut target = rbc();
    target.meta.gear_teeth = -96;
    follow_to_the_end(&target);
}

#[test]
fn a_target_with_another_gear_and_no_mirror_can_be_followed() {
    let mut target = rbc();
    target.meta.gear_teeth = 100;
    target.meta.mirror = false;
    follow_to_the_end(&target);
}

#[test]
fn a_lesson_for_one_tier_is_five_steps() {
    let target = design_of(&[tier("G1", 90.0, &EIGHT_FOLD_INDICES)]);
    let plan = plan_of(&target);
    assert_eq!(
        titles(&plan.guide),
        [
            START_STEP_TITLE,
            "Add G1 (girdle)",
            SOLVE_STEP_TITLE,
            COMPARE_STEP_TITLE,
            "Your rebuild of Standard Round Brilliant",
        ]
    );
    assert!(plan.guide.summary.contains("1 tier in cutting order"));
    follow_to_the_end(&target);
}

// ---------------------------------------------------------------------------------------
// Depths from the caller
// ---------------------------------------------------------------------------------------

#[test]
fn supplied_depths_are_used_instead_of_solving() {
    let target = rbc();
    let solved = solved_with(&[0.5; 8]);
    let plan = build_this_design_plan(&target, Some(&solved), TITLE, KEY).expect("a lesson");
    let original = reference_design(&plan.guide).expect("an original");
    assert_eq!(original.masts, [0.5; 8]);
    assert_eq!(plan.recipes[0].constraint_text, "0.5");
}

#[test]
fn a_depth_list_of_the_wrong_length_is_ignored() {
    let solved = solved_with(&[0.5; 3]);
    let plan = build_this_design_plan(&rbc(), Some(&solved), TITLE, KEY).expect("a lesson");
    let original = reference_design(&plan.guide).expect("an original");
    assert_eq!(original.masts[4], 1.0, "the pinned girdle depth is used");
}

#[test]
fn a_solved_list_with_a_failed_tier_is_refused() {
    let solved: Vec<SolvedTier> = (0..8)
        .map(|_| SolvedTier {
            mast: 1.0,
            strategy: SolveStrategy::Failed,
            detail: String::new(),
        })
        .collect();
    let error = build_this_design_guide(&rbc(), Some(&solved), TITLE, KEY).expect_err("refused");
    assert!(matches!(error, BuildGuideError::DoesNotSolve(_)), "{error}");
}

// ---------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------

#[test]
fn a_design_without_tiers_has_no_lesson() {
    let error = build_this_design_guide(&design_of(&[]), None, TITLE, KEY).expect_err("no tiers");
    assert_eq!(error, BuildGuideError::NoTiers);
}

#[test]
fn a_design_with_only_zero_depths_has_no_lesson() {
    let mut target = rbc();
    for tier in &mut target.tiers {
        tier.constraint = MeetConstraint::ScaleReference(0.0);
    }
    let error = build_this_design_guide(&target, None, TITLE, KEY).expect_err("placeholders");
    assert_eq!(error, BuildGuideError::NoUsableMasts);
}

#[test]
fn a_design_that_does_not_solve_has_no_lesson() {
    let mut lonely = tier("P1", -41.0, &EIGHT_FOLD_INDICES);
    lonely.constraint = MeetConstraint::MeetExisting;
    let error =
        build_this_design_guide(&design_of(&[lonely]), None, TITLE, KEY).expect_err("no anchor");
    assert!(
        matches!(&error, BuildGuideError::DoesNotSolve(reason) if reason.contains("no anchor")),
        "{error}"
    );
}

#[test]
fn a_key_that_cannot_be_part_of_an_id_is_refused() {
    for key in ["", "has space", "caf\u{e9}"] {
        let error = build_this_design_guide(&rbc(), None, TITLE, key).expect_err("bad key");
        assert_eq!(error, BuildGuideError::BadKey, "key {key:?}");
    }
}

#[test]
fn every_error_reads_as_a_plain_sentence() {
    let errors = [
        BuildGuideError::NoTiers,
        BuildGuideError::NoUsableMasts,
        BuildGuideError::DoesNotSolve("Pavilion has no anchor.".to_owned()),
        BuildGuideError::BadKey,
        BuildGuideError::CannotTeach("P1: bad".to_owned()),
        BuildGuideError::NotFit("two steps".to_owned()),
    ];
    for error in errors {
        let text = error.to_string();
        assert!(text.is_ascii(), "{text}");
        assert!(text.len() > 20, "{text}");
        assert!(!text.contains("  "), "{text}");
    }
    assert!(
        BuildGuideError::DoesNotSolve("Pavilion has no anchor.".to_owned())
            .to_string()
            .ends_with("Pavilion has no anchor.")
    );
}

// ---------------------------------------------------------------------------------------
// Ids, the catalogue and the browser
// ---------------------------------------------------------------------------------------

#[test]
fn a_build_id_is_the_prefix_and_a_visible_key() {
    assert!(build_guide_id(KEY).starts_with(BUILD_ID_PREFIX));
    assert!(is_build_guide_id(&build_guide_id(KEY)));
    assert!(!is_build_guide_id("worked-example"));
    for good in [
        format!("build:{KEY}"),
        "build:https://example.org/designs/A.asc".to_owned(),
        "build:A".to_owned(),
        format!("build:{}", "x".repeat(300)),
        "worked-example".to_owned(),
    ] {
        assert!(is_valid_guide_id(&good), "{good}");
    }
    for bad in [
        "build:".to_owned(),
        "build:a b".to_owned(),
        "Build:abc".to_owned(),
        "build:caf\u{e9}".to_owned(),
        format!("build:{}", "x".repeat(301)),
        "Worked-Example".to_owned(),
    ] {
        assert!(!is_valid_guide_id(&bad), "{bad}");
    }
}

#[test]
fn the_browser_lists_a_lesson_under_built_from_the_library_and_marks_it_done() {
    assert_eq!(
        GuideCategory::BuildThisDesign.label(),
        "Built from the Library"
    );
    let mut catalog = GuideCatalog::new();
    let guide = guide_of(&rbc());
    catalog.add_generated(guide.clone()).expect("a fit guide");
    assert!(catalog.is_generated(&guide.id));
    // Generating the lesson again keeps one entry.
    catalog.add_generated(guide.clone()).expect("replaced");
    assert_eq!(
        catalog
            .all()
            .iter()
            .filter(|known| known.id == guide.id)
            .count(),
        1
    );

    let mut done = BTreeSet::new();
    let rows = browser_rows(catalog.all(), &done, false, "");
    let row = rows
        .iter()
        .find(|row| row.id == guide.id)
        .expect("the lesson has a row");
    assert_eq!(row.category, GuideCategory::BuildThisDesign);
    assert!(row.first_in_category);
    assert!(!row.done);
    assert!(row.blocked.is_none());
    assert_eq!(row.step_count, 12);

    assert!(record_completion(&mut done, &guide.id));
    let rows = browser_rows(catalog.all(), &done, false, "built from the library");
    assert!(rows.iter().any(|row| row.id == guide.id && row.done));
}

// ---------------------------------------------------------------------------------------
// The words and numbers behind the steps
// ---------------------------------------------------------------------------------------

#[test]
fn angles_keep_a_culet_minus_zero_and_tiny_angles() {
    assert_eq!(angle_text(90.0), "90.0");
    assert_eq!(angle_text(-41.0), "-41.0");
    assert_eq!(angle_text(34.5), "34.5");
    assert_eq!(angle_text(41.12), "41.12");
    assert_eq!(angle_text(-0.0), "-0");
    assert_eq!(angle_text(0.0), "0.0");
    assert_eq!(angle_text(0.00001), "0.00001");
}

#[test]
fn depths_and_plain_numbers_are_short() {
    assert_eq!(mast_text(1.0), "1.0");
    assert_eq!(mast_text(0.5), "0.5");
    assert_eq!(mast_text(0.67), "0.67");
    assert_eq!(mast_text(0.123_456), "0.1235");
    assert_eq!(number_text(-0.00001, 3), "0.0");
    assert_eq!(number_text(12.0, 2), "12.0");
    assert_eq!(index_text(12.0, 96), "12");
    assert_eq!(index_text(12.5, 96), "12.5");
    assert_eq!(index_text(-0.0, 96), "0");
    assert_eq!(index_text(0.0, 96), "0");
    assert_eq!(
        index_text(95.0, 96),
        "95",
        "a position is never folded to its gear"
    );
}

#[test]
fn index_lists_use_the_shortest_shorthand_the_form_reads_back() {
    let typed = |indices: &[f64], angle: f64| indices_text(indices, 96, angle).typed;
    assert_eq!(typed(&EIGHT_FOLD_INDICES, 34.5), "0 x8");
    assert_eq!(
        typed(&[6.0, 18.0, 30.0, 42.0, 54.0, 66.0, 78.0, 90.0], 15.0),
        "6 x8"
    );
    // An orbit that wraps past the end of the gear.
    assert_eq!(typed(&[95.0, 23.0, 47.0, 71.0], 30.0), "23 x4");
    // An even run that is not an orbit of the gear.
    assert_eq!(typed(&[10.0, 20.0, 30.0, 40.0], 30.0), "10:10:50");
    // Short or uneven lists stay as they are.
    assert_eq!(typed(&[3.0, 9.0, 15.0], 30.0), "3, 9, 15");
    assert_eq!(typed(&[0.0, 1.0, 5.0, 40.0], 30.0), "0, 1, 5, 40");
}

#[test]
fn a_lone_zero_is_blank_only_for_a_table_a_culet_and_a_girdle() {
    for angle in [0.0, -0.0, 90.0] {
        let text = indices_text(&[0.0], 96, angle);
        assert!(text.blank, "angle {angle}");
        assert_eq!(text.typed, "");
    }
    assert!(indices_text(&[], 96, 30.0).blank);
    let lone = indices_text(&[0.0], 96, 30.0);
    assert!(!lone.blank);
    assert_eq!(lone.typed, "0");
}

#[test]
fn a_goal_describes_its_indices_in_a_few_words() {
    let eight = indices_text(&EIGHT_FOLD_INDICES, 96, 34.5);
    assert_eq!(indices_phrase(&eight, &EIGHT_FOLD_INDICES), "8 indices");
    let none = indices_text(&[], 96, 0.0);
    assert_eq!(indices_phrase(&none, &[]), "no indices");
    let one = indices_text(&[5.0], 96, 30.0);
    assert_eq!(indices_phrase(&one, &[5.0]), "1 index");
}

/// Whether the tier form reads `text` as the same index positions as `indices`.
fn reads_back(text: &str, indices: &[f64], gear_teeth: u32) -> bool {
    parse_index_list(text, gear_teeth)
        .is_ok_and(|parsed| same_index_set(&parsed, indices, f64::from(gear_teeth)))
}

#[test]
fn a_fractional_index_is_typed_with_the_digits_that_read_back() {
    let gear = 96_u32;
    let value = 96.0 * 1.0 / 14.0;
    let text = index_text(value, gear);
    assert!(
        parse_index_list(&text, gear)
            .is_ok_and(|parsed| parsed.len() == 1 && same_index_set(&parsed, &[value], 96.0)),
        "{text:?}"
    );
    // A 7-fold mirrored tier on a 96 gear: 96/28 and every 96/7 after it, with the mirror
    // partners.
    let step = 96.0 / 7.0;
    let base = step / 4.0;
    let mut seven: Vec<f64> = (0..7).map(|k| f64::from(k).mul_add(step, base)).collect();
    let mirrored: Vec<f64> = seven
        .iter()
        .rev()
        .map(|&position| 96.0 - position)
        .collect();
    seven.extend(mirrored);
    let typed = indices_text(&seven, gear, -41.0);
    assert!(!typed.blank);
    assert!(reads_back(&typed.typed, &seven, gear), "{typed:?}");
}

#[test]
fn three_positions_on_an_80_gear_read_back() {
    let indices = [0.0, 80.0 / 3.0, 160.0 / 3.0];
    let typed = indices_text(&indices, 80, -40.0);
    assert!(!typed.blank);
    assert!(reads_back(&typed.typed, &indices, 80), "{typed:?}");
}
