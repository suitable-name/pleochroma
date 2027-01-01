//! Tests for the meet-point and girdle-level reasons ([`ReasonKind::NoMeetPoint`],
//! [`ReasonKind::GirdleNotLevel`]): the sentences for constructed inputs and what
//! [`gather()`] reads off two real designs.
//!
//! The designs are the owner's Pentalume in an earlier state, a girdle-level fixture of
//! `pleochroma-cut-core`, whose P2, P3, G2, C3 and T have no meet point and whose P3 and C3
//! cut into the girdle; and Cam's Portuguese (PC 45.140, public domain), a meet-point design
//! with a level girdle, which comes from the design library (`pleochroma_vault::test_designs`).

use super::{
    closed,
    fixtures::{LOWER_GIRDLE, design_with_a_lost_pick, design_with_a_standing_pick},
    fractional, out_of_order, vanishing, windowing_entry,
};
use crate::{
    loading::design_from_asc_text,
    verdict::{
        FixAction, FloatingTier, GirdleLevelFact, Level, MeetFacts, Reason, ReasonKind,
        VerdictInputs, evaluate, gather, meets::PickTrouble,
    },
};
use pleochroma_cut_core::Design;
use std::sync::LazyLock;

/// The owner's Pentalume Sapphire in an earlier state whose P2, P3, G2, C3 and T have no
/// meet point, the girdle-level fixture of `pleochroma-cut-core`; not the published file,
/// whose tiers all meet a point. Its tiers are named `P1` ... `C3`, `T`.
const PENTALUME: &str =
    include_str!("../../../../pleochroma-cut-core/src/design/girdle_level/pentalume.asc");

/// Cam's Portuguese, verbatim, from the design library (`pleochroma_vault::test_designs`);
/// `None` when the library or the design is missing, and the tests that need it skip.
static CAMS_PORTUGUESE: LazyLock<Option<String>> = LazyLock::new(|| {
    pleochroma_vault::test_designs::asc(pleochroma_vault::test_designs::TestDesign::CamsPortuguese)
});

/// Pentalume's refractive index (its `I` line).
pub(super) const PENTALUME_N_D: f64 = 1.768;

/// The design `text` describes, opened the way the editor opens a bare `.asc`.
fn opened(text: &str) -> Design {
    design_from_asc_text("fixture.asc", text, None)
        .expect("the fixture parses")
        .design
}

/// Pentalume at 10 mm across.
pub(super) fn pentalume() -> Design {
    let mut design = opened(PENTALUME);
    design.girdle_diameter_mm = Some(10.0);
    design
}

/// Cam's Portuguese with the table raised from 0.68812 to 0.75, so the table misses the
/// vertices the crown leaves; the nearest one (0.29 mm away at 10 mm) is beyond the snap's
/// reach (0.2 mm).
pub(super) fn cams_raised_table() -> Option<Design> {
    let original = CAMS_PORTUGUESE.as_deref()?;
    let text = original.replace("a 0.00000 0.68812 96 n t", "a 0.00000 0.75000 96 n t");
    assert_ne!(text, original, "the table line is in the fixture");
    Some(opened(&text))
}

/// Cam's Portuguese as the editor opens it, or `None` without the design.
pub(super) fn cams_portuguese() -> Option<Design> {
    CAMS_PORTUGUESE.as_deref().map(opened)
}

/// The position of the tier called `name`.
pub(super) fn position(design: &Design, name: &str) -> usize {
    design
        .tiers
        .iter()
        .position(|tier| tier.name == name)
        .unwrap_or_else(|| panic!("no tier is called {name}"))
}

/// The verdict's inputs for `design`, solved.
pub(super) fn gathered(design: &Design, n_d: f64) -> VerdictInputs {
    let solved = design.solve().expect("every tier is pinned");
    gather(design, Some(&solved), n_d, None)
}

/// The one reason of `kind` among `reasons`, if any.
fn reason_of(reasons: &[Reason], kind: ReasonKind) -> Option<&Reason> {
    let mut found = reasons.iter().filter(|reason| reason.kind == kind);
    let first = found.next();
    assert!(found.next().is_none(), "one {kind:?} reason at most");
    first
}

fn floating(tier: usize, name: &str, miss: f64, snappable: bool) -> FloatingTier {
    FloatingTier {
        tier,
        name: name.to_string(),
        miss,
        snappable,
    }
}

/// Pentalume's tier names, by position.
fn pentalume_names() -> Vec<String> {
    ["P1", "P2", "P3", "G1", "G2", "C1", "C2", "C3", "T"]
        .iter()
        .map(ToString::to_string)
        .collect()
}

// ---------------------------------------------------------------------------------------
// The sentences, for constructed inputs
// ---------------------------------------------------------------------------------------

#[test]
fn tiers_with_no_meet_point_are_one_check_in_millimetres() {
    let mut inputs = closed();
    inputs.tier_names = pentalume_names();
    inputs.mm_per_unit = Some(5.0);
    inputs.meets = Some(MeetFacts {
        pick_troubles: Vec::new(),
        floating: vec![
            floating(1, "P2", 0.024, true),
            floating(2, "P3", 0.052, false),
            floating(8, "T", 0.166, false),
        ],
        size: 2.24,
    });
    let verdict = evaluate(&inputs);
    assert_eq!(verdict.level, Level::Check);
    assert_eq!(verdict.headline, "Check 1 thing.");
    let reason = reason_of(&verdict.reasons, ReasonKind::NoMeetPoint).expect("a meet reason");
    assert_eq!(reason.level, Level::Check);
    assert_eq!(
        reason.text,
        "3 tiers have no meet point: P2 (0.12 mm off), P3 (0.26 mm off) and T (0.83 mm off). \
         A cutter has to set their depth by measurement."
    );
    // "Show" selects the first of them.
    assert_eq!(reason.tier, Some(1));
    // One of them is close enough to move; the question comes with the plan, not the reason.
    assert_eq!(reason.fix, Some(FixAction::SnapToMeets));
    assert_eq!(reason.confirm, None);
}

#[test]
fn without_millimetres_a_miss_is_a_share_of_the_stones_size() {
    let mut inputs = closed();
    inputs.tier_names = pentalume_names();
    inputs.meets = Some(MeetFacts {
        pick_troubles: Vec::new(),
        floating: vec![
            floating(1, "P2", 0.024, true),
            floating(7, "C3", 0.01, true),
        ],
        size: 2.0,
    });
    let verdict = evaluate(&inputs);
    let reason = reason_of(&verdict.reasons, ReasonKind::NoMeetPoint).expect("a meet reason");
    assert_eq!(
        reason.text,
        "2 tiers have no meet point: P2 (1.2 % of the stone's size off) and C3 (0.5 % of the \
         stone's size off). A cutter has to set their depth by measurement."
    );
    assert_eq!(reason.fix, Some(FixAction::SnapToMeets));
    assert_eq!(reason.confirm, None);

    // One tier reads singular.
    inputs.meets = Some(MeetFacts {
        pick_troubles: Vec::new(),
        floating: vec![floating(8, "T", 0.02, false)],
        size: 2.0,
    });
    let verdict = evaluate(&inputs);
    let reason = reason_of(&verdict.reasons, ReasonKind::NoMeetPoint).expect("a meet reason");
    assert_eq!(
        reason.text,
        "1 tier has no meet point: T (1.0 % of the stone's size off). A cutter has to set its \
         depth by measurement."
    );
}

#[test]
fn the_snap_is_offered_only_when_a_tier_is_close_enough_to_move() {
    let mut inputs = closed();
    inputs.meets = Some(MeetFacts {
        pick_troubles: Vec::new(),
        floating: vec![
            floating(2, "P3", 0.052, false),
            floating(8, "T", 0.166, false),
        ],
        size: 2.24,
    });
    let verdict = evaluate(&inputs);
    let reason = reason_of(&verdict.reasons, ReasonKind::NoMeetPoint).expect("a meet reason");
    assert_eq!(reason.level, Level::Check);
    assert_eq!(reason.fix, None);
    assert_eq!(reason.confirm, None);
    // "Show" still has a tier to select.
    assert_eq!(reason.tier, Some(2));
}

/// The snap's question names the tiers the plan moves and the facets it cuts away, so only the
/// plan asks it: the reason offers the fix and no question of its own.
#[test]
fn the_snap_reason_leaves_its_question_to_the_plan() {
    let mut inputs = closed();
    inputs.warnings = vec![out_of_order(0, 2), fractional(1, "P1", 24.5)];
    inputs.windowing = vec![windowing_entry(2, -1.0, false, true)];
    inputs.missing_table = true;
    inputs.meets = Some(MeetFacts {
        pick_troubles: Vec::new(),
        floating: vec![floating(1, "P2", 0.024, true)],
        size: 2.0,
    });
    let verdict = evaluate(&inputs);
    let snap = reason_of(&verdict.reasons, ReasonKind::NoMeetPoint).expect("a meet reason");
    assert_eq!(snap.fix, Some(FixAction::SnapToMeets));
    assert_eq!(snap.confirm, None, "the plan asks the snap's question");
    let asking: Vec<&Reason> = verdict
        .reasons
        .iter()
        .filter(|reason| {
            reason
                .fix
                .as_ref()
                .is_some_and(FixAction::asks_after_planning)
        })
        .collect();
    assert_eq!(asking.len(), 1, "{:?}", verdict.reasons);
    assert!(asking.iter().all(|reason| reason.confirm.is_none()));
    // A fix whose question is asked before planning still carries it.
    let mut removing = closed();
    removing.warnings = vec![vanishing(3, "Deep", 4, 4)];
    assert_eq!(
        evaluate(&removing).reasons[0].confirm.as_deref(),
        Some("Remove Deep from the design? It adds nothing to the stone.")
    );
}

#[test]
fn every_tier_meeting_or_no_closed_stone_gives_no_meet_reason() {
    let mut inputs = closed();
    inputs.meets = Some(MeetFacts {
        pick_troubles: Vec::new(),
        floating: Vec::new(),
        size: 2.0,
    });
    assert!(
        reason_of(&evaluate(&inputs).reasons, ReasonKind::NoMeetPoint).is_none(),
        "every tier meets"
    );
    inputs.meets = None;
    let verdict = evaluate(&inputs);
    assert!(reason_of(&verdict.reasons, ReasonKind::NoMeetPoint).is_none());
    assert_eq!(verdict.level, Level::Good);
}

fn trouble(tier: usize, sentence: &str) -> PickTrouble {
    PickTrouble {
        tier,
        sentence: sentence.to_string(),
    }
}

#[test]
fn a_lost_pick_is_told_inside_the_meet_point_reason() {
    let mut inputs = closed();
    inputs.tier_names = pentalume_names();
    let p3 = "The picked corner of P3 no longer exists: one of its tiers was removed. P3 meets \
              the shallowest point of P1, P2 and G1 until you pick again.";
    inputs.meets = Some(MeetFacts {
        pick_troubles: vec![trouble(2, p3)],
        floating: Vec::new(),
        size: 2.0,
    });
    let verdict = evaluate(&inputs);
    assert_eq!(verdict.level, Level::Check);
    let reason = reason_of(&verdict.reasons, ReasonKind::NoMeetPoint).expect("a meet reason");
    assert_eq!(reason.level, Level::Check);
    assert_eq!(reason.text, p3);
    assert_eq!(reason.tier, Some(2));
    // Nothing to snap: a pick trouble has no fix of its own.
    assert_eq!(reason.fix, None);
    assert_eq!(reason.confirm, None);

    // Two troubles are two sentences in the one reason.
    let g2 = "The picked corner of G2 no longer exists: one of its tiers was removed. G2 meets \
              the shallowest point of G1, P1 and P2 until you pick again.";
    inputs.meets = Some(MeetFacts {
        pick_troubles: vec![trouble(2, p3), trouble(4, g2)],
        floating: Vec::new(),
        size: 2.0,
    });
    let verdict = evaluate(&inputs);
    let reason = reason_of(&verdict.reasons, ReasonKind::NoMeetPoint).expect("a meet reason");
    assert_eq!(reason.text, format!("{p3} {g2}"));
}

#[test]
fn a_lost_pick_follows_the_floating_tiers_in_the_same_reason() {
    let mut inputs = closed();
    inputs.tier_names = pentalume_names();
    let p3 = "The picked corner of P3 no longer exists: one of its tiers was removed. P3 meets \
              the shallowest point of P1 and G1 until you pick again.";
    inputs.meets = Some(MeetFacts {
        pick_troubles: vec![trouble(2, p3)],
        floating: vec![floating(1, "P2", 0.024, true)],
        size: 2.0,
    });
    let verdict = evaluate(&inputs);
    let reason = reason_of(&verdict.reasons, ReasonKind::NoMeetPoint).expect("a meet reason");
    assert_eq!(
        reason.text,
        format!(
            "1 tier has no meet point: P2 (1.2 % of the stone's size off). A cutter has to set \
             its depth by measurement. {p3}"
        )
    );
    // "Show" selects the floating tier first, and the snap is still offered for it.
    assert_eq!(reason.tier, Some(1));
    assert_eq!(reason.fix, Some(FixAction::SnapToMeets));
}

#[test]
fn gather_reads_a_lost_pick_off_the_design() {
    // A standing pick is not told.
    let design = design_with_a_standing_pick();
    let inputs = gathered(&design, 1.54);
    let meets = inputs.meets.as_ref().expect("the stone closes");
    assert!(meets.pick_troubles.is_empty(), "{:?}", meets.pick_troubles);

    // A pick of a tier that is gone is.
    let design = design_with_a_lost_pick();
    let inputs = gathered(&design, 1.54);
    let meets = inputs.meets.as_ref().expect("the stone closes");
    let label = &design.tiers[LOWER_GIRDLE].name;
    let sentence = format!(
        "The picked corner of {label} no longer exists: one of its tiers was removed. {label} \
         meets the shallowest point of Girdle and Pavilion Main until you pick again."
    );
    assert_eq!(
        meets.pick_troubles,
        [PickTrouble {
            tier: LOWER_GIRDLE,
            sentence: sentence.clone(),
        }]
    );
    let verdict = evaluate(&inputs);
    let reason = reason_of(&verdict.reasons, ReasonKind::NoMeetPoint).expect("a meet reason");
    assert!(reason.text.contains(&sentence), "{}", reason.text);
    // The reason selects the first tier its text names: a tier left floating by the changed
    // corner comes first, the lost pick's own tier otherwise.
    let first_named = meets
        .floating
        .first()
        .map_or(LOWER_GIRDLE, |floating| floating.tier);
    assert_eq!(reason.tier, Some(first_named));
}

/// The fixture's thickness `(0.054, 0.085)` units at `10 / 2.1029` mm per unit is 0.2568 to
/// 0.4042 mm, which prints as "0.26 to 0.40 mm thick".
#[test]
fn an_unlevel_girdle_names_its_thickness_and_the_tiers_that_cut_into_it() {
    let mut inputs = closed();
    inputs.tier_names = pentalume_names();
    // Pentalume at 10 mm across, its caliper width 2.1029 in model units.
    inputs.mm_per_unit = Some(10.0 / 2.1029);
    inputs.girdle_level = Some(GirdleLevelFact {
        thickness: (0.054, 0.085),
        width: 2.13,
        cut_in: vec![(2, "P3".to_string()), (7, "C3".to_string())],
    });
    let verdict = evaluate(&inputs);
    assert_eq!(verdict.level, Level::Check);
    let reason = reason_of(&verdict.reasons, ReasonKind::GirdleNotLevel).expect("a girdle reason");
    assert_eq!(reason.level, Level::Check);
    assert_eq!(
        reason.text,
        "The girdle is not level: it is 0.26 to 0.40 mm thick. P3 and C3 cut into it."
    );
    assert_eq!(reason.tier, Some(2));
    assert_eq!(reason.fix, None, "there is no fix for the girdle");
    assert_eq!(reason.confirm, None);

    // Without millimetres, a share of the width; one tier reads singular.
    inputs.mm_per_unit = None;
    inputs.girdle_level = Some(GirdleLevelFact {
        thickness: (0.054, 0.085),
        width: 2.13,
        cut_in: vec![(7, "C3".to_string())],
    });
    let verdict = evaluate(&inputs);
    let reason = reason_of(&verdict.reasons, ReasonKind::GirdleNotLevel).expect("a girdle reason");
    assert_eq!(
        reason.text,
        "The girdle is not level: it is 2.5 to 4.0 % of the stone's width thick. C3 cuts into it."
    );

    // A tilted girdle's thinner end can come out below zero; it reads as nothing.
    inputs.girdle_level = Some(GirdleLevelFact {
        thickness: (-0.01, 0.085),
        width: 2.13,
        cut_in: vec![(7, "C3".to_string())],
    });
    let verdict = evaluate(&inputs);
    let reason = reason_of(&verdict.reasons, ReasonKind::GirdleNotLevel).expect("a girdle reason");
    assert!(
        reason.text.contains("it is 0.0 to 4.0 %"),
        "{}",
        reason.text
    );
}

#[test]
fn the_meet_and_girdle_reasons_follow_the_cut_order_and_come_before_the_windowing() {
    let mut inputs = closed();
    inputs.warnings = vec![out_of_order(0, 2)];
    inputs.windowing = vec![windowing_entry(5, -1.0, false, true)];
    inputs.meets = Some(MeetFacts {
        pick_troubles: Vec::new(),
        floating: vec![floating(1, "P2", 0.024, true)],
        size: 2.0,
    });
    inputs.girdle_level = Some(GirdleLevelFact {
        thickness: (0.054, 0.085),
        width: 2.13,
        cut_in: vec![(2, "P3".to_string())],
    });
    let verdict = evaluate(&inputs);
    let kinds: Vec<ReasonKind> = verdict.reasons.iter().map(|reason| reason.kind).collect();
    assert_eq!(
        kinds,
        vec![
            ReasonKind::OutOfOrder,
            ReasonKind::NoMeetPoint,
            ReasonKind::GirdleNotLevel,
            ReasonKind::Windowing,
        ]
    );
    assert_eq!(verdict.headline, "Check 4 things.");
}

// ---------------------------------------------------------------------------------------
// gather(): what the verdict reads off the two designs
// ---------------------------------------------------------------------------------------

#[test]
fn pentalume_gets_both_checks_with_the_right_tiers() {
    let design = pentalume();
    let inputs = gathered(&design, PENTALUME_N_D);
    assert!(
        inputs.mm_per_unit.is_some(),
        "10 mm across gives millimeters"
    );

    // P1 (cut to the centerpoint), G1 (the stone size) and C1 (the girdle width) are anchors and
    // C2 meets; P2, P3, G2, C3 and the table reach no point on the stone cut so far.
    let meets = inputs.meets.as_ref().expect("the stone closes");
    let floating: Vec<usize> = meets.floating.iter().map(|tier| tier.tier).collect();
    let expected: Vec<usize> = ["P2", "P3", "G2", "C3", "T"]
        .iter()
        .map(|name| position(&design, name))
        .collect();
    assert_eq!(floating, expected, "{:?}", meets.floating);
    // The snap reaches 0.2 mm at 10 mm: P2 (0.12 mm off), G2 (0.17 mm) and C3 (0.05 mm) can move,
    // P3 (0.26 mm) and the table (0.83 mm) cannot.
    let snappable: Vec<bool> = meets.floating.iter().map(|tier| tier.snappable).collect();
    assert_eq!(
        snappable,
        vec![true, false, true, true, false],
        "{:?} (size {})",
        meets.floating,
        meets.size
    );

    let girdle = inputs.girdle_level.as_ref().expect("P3 and C3 cut into it");
    assert_eq!(
        girdle.cut_in,
        vec![
            (position(&design, "P3"), "P3".to_string()),
            (position(&design, "C3"), "C3".to_string())
        ]
    );

    let verdict = evaluate(&inputs);
    assert_ne!(verdict.level, Level::Good);
    let meet = reason_of(&verdict.reasons, ReasonKind::NoMeetPoint).expect("a meet reason");
    assert_eq!(meet.level, Level::Check);
    assert!(
        meet.text.starts_with("5 tiers have no meet point: P2 ("),
        "{}",
        meet.text
    );
    for listed in ["), P3 (", "), G2 (", "), C3 (", ") and T ("] {
        assert!(meet.text.contains(listed), "{listed} in {}", meet.text);
    }
    assert!(meet.text.contains(" mm off)"), "{}", meet.text);
    assert!(
        meet.text
            .ends_with(". A cutter has to set their depth by measurement."),
        "{}",
        meet.text
    );
    assert_eq!(meet.tier, Some(position(&design, "P2")));
    assert_eq!(meet.fix, Some(FixAction::SnapToMeets));
    assert_eq!(meet.confirm, None, "the plan asks the snap's question");

    let level = reason_of(&verdict.reasons, ReasonKind::GirdleNotLevel).expect("a girdle reason");
    assert_eq!(level.level, Level::Check);
    // The girdle is read at its line corners ([`GirdleLevel::thickness`]): where G1 meets G2, P3
    // raises the bottom line and C3 lowers the top line, and both stand over the same place, so
    // every corner that has a top and a bottom reads 0.054 units, at 10 mm across the 2.13 units
    // the proportions read as the width. The 0.085 of the bound (highest top over lowest bottom)
    // pairs corners that are not one place.
    assert_eq!(
        level.text,
        "The girdle is not level: it is 0.25 mm thick. P3 and C3 cut into it."
    );
    assert_eq!(level.fix, None);
}

#[test]
fn the_pentalume_fixture_is_the_owners_earlier_state_with_floating_tiers() {
    assert!(
        PENTALUME.contains("H Designed by Niklas Gussek"),
        "the fixture records its designer"
    );
    let design = pentalume();
    let inputs = gathered(&design, PENTALUME_N_D);
    let meets = inputs.meets.as_ref().expect("the stone closes");
    let floating: Vec<&str> = meets
        .floating
        .iter()
        .map(|tier| tier.name.as_str())
        .collect();
    assert_eq!(floating, ["P2", "P3", "G2", "C3", "T"]);
}

#[test]
fn a_level_meet_point_design_gets_neither_check() {
    let Some(design) = cams_portuguese() else {
        return;
    };
    let inputs = gathered(&design, 2.16);
    let meets = inputs.meets.as_ref().expect("the stone closes");
    assert!(meets.floating.is_empty(), "{:?}", meets.floating);
    assert_eq!(inputs.girdle_level, None, "the girdle is level");
    let verdict = evaluate(&inputs);
    assert!(reason_of(&verdict.reasons, ReasonKind::NoMeetPoint).is_none());
    assert!(reason_of(&verdict.reasons, ReasonKind::GirdleNotLevel).is_none());
}

#[test]
fn a_tier_too_far_from_any_point_gets_the_check_without_the_snap() {
    let Some(design) = cams_raised_table() else {
        return;
    };
    let inputs = gathered(&design, 2.16);
    let meets = inputs.meets.as_ref().expect("the stone closes");
    let table = position(&design, "t");
    assert_eq!(
        meets.floating,
        vec![FloatingTier {
            tier: table,
            name: "t".to_string(),
            miss: meets.floating.first().map_or(f64::NAN, |tier| tier.miss),
            snappable: false,
        }],
        "only the raised table floats, beyond the snap's reach (size {})",
        meets.size
    );
    // No girdle width: the miss is a share of the stone's size. The name `t` reads as its code.
    let verdict = evaluate(&inputs);
    let reason = reason_of(&verdict.reasons, ReasonKind::NoMeetPoint).expect("a meet reason");
    assert!(
        reason
            .text
            .starts_with("1 tier has no meet point: T (2.9 % of the stone's size off)."),
        "{}",
        reason.text
    );
    assert_eq!(reason.fix, None);
    assert_eq!(reason.confirm, None);
    assert!(reason_of(&verdict.reasons, ReasonKind::GirdleNotLevel).is_none());
}

/// A miss too small to print at the figure's precision reads as under the last digit, never
/// as no distance at all.
#[test]
fn a_miss_too_small_to_print_reads_as_under_the_last_digit() {
    let mut inputs = closed();
    inputs.tier_names = pentalume_names();
    inputs.mm_per_unit = Some(5.0);
    inputs.meets = Some(MeetFacts {
        pick_troubles: Vec::new(),
        floating: vec![floating(8, "T", 0.0006, false)],
        size: 2.0,
    });
    let verdict = evaluate(&inputs);
    let reason = reason_of(&verdict.reasons, ReasonKind::NoMeetPoint).expect("a meet reason");
    assert!(
        reason.text.contains("T (under 0.01 mm off)"),
        "{}",
        reason.text
    );

    inputs.mm_per_unit = None;
    inputs.meets = Some(MeetFacts {
        pick_troubles: Vec::new(),
        floating: vec![floating(8, "T", 0.0004, false)],
        size: 2.0,
    });
    let verdict = evaluate(&inputs);
    let reason = reason_of(&verdict.reasons, ReasonKind::NoMeetPoint).expect("a meet reason");
    assert!(
        reason
            .text
            .contains("T (under 0.1 % of the stone's size off)"),
        "{}",
        reason.text
    );
}

/// A pick whose corner is cut away before its tier is cut is told in the meet-point reason
/// with the Meet Point row's own sentence.
#[test]
fn a_pick_cut_away_before_its_tier_is_told_with_the_rows_sentence() {
    use crate::view_model::meet_pick_row::{MeetPickRowState, meet_pick_row, picked_brilliant};
    let (design, solved) = picked_brilliant();
    let index = crate::test_support::LOWER_GIRDLE;
    let mut deeper = solved;
    deeper[index].mast += 0.02;
    let row = meet_pick_row(&design, &deeper, index);
    assert_eq!(row.state, MeetPickRowState::OffStone);

    let inputs = gather(&design, Some(&deeper), 1.54, None);
    let meets = inputs.meets.as_ref().expect("the stone closes");
    assert!(
        meets
            .pick_troubles
            .iter()
            .any(|trouble| trouble.tier == index && trouble.sentence == row.note),
        "{:?}",
        meets.pick_troubles
    );
    let verdict = evaluate(&inputs);
    let reason = reason_of(&verdict.reasons, ReasonKind::NoMeetPoint).expect("a meet reason");
    assert!(
        reason.text.contains("The picked corner is cut away before"),
        "{}",
        reason.text
    );
    assert!(reason.text.contains(&row.note), "{}", reason.text);
}
