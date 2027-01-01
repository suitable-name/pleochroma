//! Tests of the `snap-meets` command: the report lines, the limit and the runs on real stones.

use super::*;
use crate::{
    load::from_bytes,
    outcome::{EXIT_USAGE, OutFile},
    testing,
};
use pleochroma_cut_core::{CutMeetAnchor, MeetPlace};
use pleochroma_editor::verdict::{CutAway, SnapOutcome};
use std::path::PathBuf;

/// Five millimeters per design unit on a stone two units across (10 mm).
const IN_MM: Scale = Scale {
    mm_per_unit: Some(5.0),
    size: 2.0,
};

/// The same stone without a girdle width.
const AS_SHARE: Scale = Scale {
    mm_per_unit: None,
    size: 2.0,
};

fn args(limit: SnapLimit, dry_run: bool, out: Option<&str>) -> SnapMeetsArgs {
    SnapMeetsArgs {
        design: PathBuf::new(),
        limit,
        dry_run,
        out: out.map(PathBuf::from),
        db: None,
    }
}

const fn default_limit() -> SnapLimit {
    SnapLimit::Fraction(DEFAULT_SNAP_MAX_MOVE_FRACTION)
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_string()).collect()
}

const fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-12
}

#[test]
fn a_moved_tier_is_one_line_with_its_masts_its_move_and_its_meets() {
    let after = CutMeets {
        tiers: vec![
            CutMeet::Anchor(CutMeetAnchor::CutToCenterpoint),
            CutMeet::Anchor(CutMeetAnchor::SetStoneSize),
            CutMeet::Meets(vec![0, 1]),
        ],
        place: vec![MeetPlace::Other; 3],
        size: 2.0,
    };
    let moved = [SnapMove {
        tier: 2,
        old_mast: 0.7662,
        new_mast: 0.7598,
        meets: vec![0, 1],
    }];
    let names = names(&["P1", "G1", "P2"]);
    assert_eq!(
        moved_lines(&names, &moved, &after, IN_MM),
        ["P2  0.7662 -> 0.7598  (moved 0.03 mm, now meets P1, G1)"]
    );
    assert_eq!(
        moved_lines(&names, &moved, &after, AS_SHARE),
        ["P2  0.7662 -> 0.7598  (moved 0.3 % of the stone's size, now meets P1, G1)"]
    );
}

#[test]
fn the_names_of_several_moved_tiers_line_up_and_one_that_floats_names_no_meets() {
    let after = CutMeets {
        tiers: vec![
            CutMeet::Meets(vec![1]),
            CutMeet::Anchor(CutMeetAnchor::NothingToMeet),
            CutMeet::Floats {
                miss: 0.01,
                nearest: vec![1],
            },
        ],
        place: vec![MeetPlace::Other; 3],
        size: 2.0,
    };
    let moved = [
        SnapMove {
            tier: 0,
            old_mast: 1.0,
            new_mast: 0.99,
            meets: vec![1],
        },
        SnapMove {
            tier: 2,
            old_mast: 0.5,
            new_mast: 0.52,
            meets: vec![1],
        },
    ];
    assert_eq!(
        moved_lines(&names(&["P2", "G1", "C10"]), &moved, &after, IN_MM),
        [
            "P2   1.0000 -> 0.9900  (moved 0.05 mm, now meets G1)",
            "C10  0.5000 -> 0.5200  (moved 0.10 mm)",
        ]
    );
    // A tier the names do not cover is still named.
    assert_eq!(
        moved_lines(&[], &moved[..1], &after, IN_MM),
        ["Tier 1  1.0000 -> 0.9900  (moved 0.05 mm, now meets Tier 2)"]
    );
}

#[test]
fn the_tiers_that_still_float_are_one_sentence() {
    let names = names(&["P1", "P2", "P3", "T"]);
    assert_eq!(still_floating_line(&names, &[], IN_MM), None);
    assert_eq!(
        still_floating_line(&names, &[(3, 0.166)], IN_MM).as_deref(),
        Some("Still no meet point: T (0.83 mm off)")
    );
    assert_eq!(
        still_floating_line(&names, &[(1, 0.024), (2, 0.0528), (3, 0.166)], IN_MM).as_deref(),
        Some("Still no meet point: P2 (0.12 mm off), P3 (0.26 mm off) and T (0.83 mm off)")
    );
    assert_eq!(
        still_floating_line(&names, &[(3, 0.024)], AS_SHARE).as_deref(),
        Some("Still no meet point: T (1.2 % of the stone's size off)")
    );
    assert_eq!(
        sentence_list(&names[..2]),
        "P1 and P2",
        "two items take no comma"
    );
}

#[test]
fn the_limit_is_a_share_of_the_stone_or_millimeters_where_the_design_has_them() {
    assert_eq!(
        limit_text(0.04, IN_MM),
        "0.20 mm (2.0 % of the stone's size)"
    );
    assert_eq!(limit_text(0.04, AS_SHARE), "2.0 % of the stone's size");
    let share = limit_in_units(SnapLimit::Fraction(0.02), AS_SHARE).expect("a share");
    assert!(close(share, 0.04), "{share}");
    let mm = limit_in_units(SnapLimit::Millimeters(0.1), IN_MM).expect("millimeters");
    assert!(close(mm, 0.02), "{mm}");
    let error = limit_in_units(SnapLimit::Millimeters(0.1), AS_SHARE)
        .expect_err("no millimeters without a girdle width");
    assert_eq!(error.code, EXIT_USAGE);
    assert!(
        error.message.contains("--max-move-fraction"),
        "{}",
        error.message
    );
    assert_eq!(
        floating_count(0),
        "every tier but the anchors meets a point"
    );
    assert_eq!(floating_count(1), "1 tier has no meet point");
    assert_eq!(floating_count(3), "3 tiers have no meet point");
}

/// Cam's Portuguese, from the design library (`None` without it: the test is skipped).
fn cams() -> Option<Loaded> {
    testing::cams_asc().map(|text| testing::asc("cams.asc", &text))
}

#[test]
fn a_dry_run_on_a_true_meet_point_design_moves_nothing_writes_nothing_and_exits_0() {
    let Some(cams) = cams() else {
        return;
    };
    let outcome = execute(
        &cams,
        &Catalogue::default(),
        &args(default_limit(), true, Some("cams-snapped.psdd")),
    )
    .expect("Cam's Portuguese is a usable stone");
    assert!(outcome.files.is_empty(), "a dry run writes nothing");
    assert!(outcome.stdout.starts_with("Design:"), "{}", outcome.stdout);
    for line in [
        "Before:  every tier but the anchors meets a point\n",
        "After:   every tier but the anchors meets a point\n",
        "Nothing to move: every tier but the anchors meets a point already on the stone.\n",
        "Dry run: nothing was written.\n",
    ] {
        assert!(
            outcome.stdout.contains(line),
            "{line:?}: {}",
            outcome.stdout
        );
    }
    assert!(
        !outcome.stdout.contains("Cut away by the snap:"),
        "{}",
        outcome.stdout
    );
    assert!(
        !outcome.stdout.contains("Still no meet point:"),
        "{}",
        outcome.stdout
    );
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stdout);
    assert_eq!(outcome.stderr, "");
}

#[test]
fn the_snapped_design_is_saved_keeps_its_tiers_and_the_same_run_gives_the_same_bytes() {
    let loaded = testing::asc("pentalume.asc", testing::PENTALUME_ASC);
    let wanted = args(default_limit(), false, Some("pentalume-snapped.psdd"));
    let outcome = execute(&loaded, &Catalogue::default(), &wanted).expect("snaps");
    // Tiers still float (T) and facets are cut away (P3, C3): 4, and the file is written.
    assert_eq!(outcome.exit, EXIT_PROBLEM, "{}", outcome.stdout);
    let saved =
        testing::file_text(&outcome, "pentalume-snapped.psdd").expect("the design is saved");
    let again = from_bytes("pentalume-snapped.psdd", saved.as_bytes()).expect("opens");
    // Only depths move: every tier keeps its name, angle and index positions.
    assert_eq!(
        testing::shape(&again.design),
        testing::shape(&loaded.design)
    );
    assert_ne!(
        again.design.tiers[1].constraint, loaded.design.tiers[1].constraint,
        "P2 is saved at its new depth"
    );
    assert!(analyze(&again.design).is_closed());
    let second = execute(&loaded, &Catalogue::default(), &wanted).expect("snaps");
    assert_eq!(outcome, second);
}

#[test]
fn millimeters_need_a_girdle_diameter_and_a_share_does_not() {
    let Some(mut without_girdle) = cams() else {
        return;
    };
    without_girdle.design.girdle_diameter_mm = None;
    let error = execute(
        &without_girdle,
        &Catalogue::default(),
        &args(SnapLimit::Millimeters(0.2), true, None),
    )
    .expect_err("no millimeters without a girdle width");
    assert_eq!(error.code, EXIT_USAGE, "{}", error.message);
    assert!(
        error.message.contains("--max-move-fraction"),
        "{}",
        error.message
    );
    let share = execute(
        &without_girdle,
        &Catalogue::default(),
        &args(default_limit(), true, None),
    )
    .expect("a share needs no girdle width");
    assert!(
        share
            .stdout
            .contains("Limit:   2.0 % of the stone's size\n"),
        "{}",
        share.stdout
    );

    let Some(mut sized) = cams() else {
        return;
    };
    sized.design.girdle_diameter_mm = Some(6.5);
    let outcome = execute(
        &sized,
        &Catalogue::default(),
        &args(SnapLimit::Millimeters(0.2), true, None),
    )
    .expect("millimeters with a girdle width");
    assert!(
        outcome.stdout.contains("Limit:   0.20 mm ("),
        "{}",
        outcome.stdout
    );
}

#[test]
fn a_design_that_is_not_a_stone_is_refused() {
    let empty = Design::new(
        pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 4.0),
        pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
        Vec::new(),
    );
    let error = execute(
        &Loaded::in_memory(empty, "empty.psdd"),
        &Catalogue::default(),
        &args(default_limit(), false, Some("empty-out.psdd")),
    )
    .expect_err("no stone");
    assert_eq!(error.code, crate::outcome::EXIT_DESIGN, "{}", error.message);
}

/// On Pentalume the walk moves P2 down onto the culet (and G2 and C2 after it), which cuts
/// P3 and C3 away entirely. The girdle and the flats survive, so the snap is not refused:
/// the report names what is lost and the run ends with exit code 4.
#[test]
fn snapping_pentalume_names_the_tiers_it_cuts_away() {
    let loaded = testing::asc("pentalume.asc", testing::PENTALUME_ASC);
    let outcome = execute(
        &loaded,
        &Catalogue::default(),
        &args(default_limit(), true, None),
    )
    .expect("the snap keeps a usable stone");
    assert!(
        outcome
            .stdout
            .contains("Cut away by the snap: P3 (all 10 facets) and C3 (all 10 facets)\n"),
        "{}",
        outcome.stdout
    );
    assert!(
        outcome.stdout.lines().any(|line| line.starts_with("P2  ")),
        "P2 is moved: {}",
        outcome.stdout
    );
    assert_eq!(outcome.exit, EXIT_PROBLEM, "{}", outcome.stdout);
    assert!(outcome.files.is_empty(), "a dry run writes nothing");
}

/// The line is the shared rule's own list behind the CLI's words, whatever the outcome
/// holds: partly cut tiers, whole ones and a lone facet, in the outcome's order.
#[test]
fn the_cut_away_line_is_the_shared_rules_list() {
    let pentalume = testing::asc("pentalume.asc", testing::PENTALUME_ASC);
    let outcome = SnapOutcome {
        moved: vec![1],
        cut_away: vec![
            CutAway {
                tier: 2,
                lost: 10,
                total: 10,
            },
            CutAway {
                tier: 7,
                lost: 3,
                total: 10,
            },
        ],
    };
    let list = outcome
        .cut_away_list(&pentalume.design)
        .expect("something is cut away");
    assert_eq!(
        cut_away_line(&list),
        "Cut away by the snap: P3 (all 10 facets) and C3 (3 of 10 facets)"
    );
    assert_eq!(
        SnapOutcome::default().cut_away_list(&pentalume.design),
        None,
        "no line when nothing is cut away"
    );
}

/// A snapped design the shared rule refuses is this command's exit-2 refusal, and it says
/// that nothing was written.
#[test]
fn a_snap_the_shared_rule_refuses_is_exit_2_and_writes_nothing() {
    let pentalume = testing::asc("pentalume.asc", testing::PENTALUME_ASC);
    let mut short = pentalume.design.clone();
    short.tiers.pop();
    let refusal = judge_snap(&pentalume.design, &short).expect_err("not the same tiers");
    let error = refused(&refusal);
    assert_eq!(error.code, crate::outcome::EXIT_DESIGN, "{}", error.message);
    assert!(
        error.message.starts_with(&refusal.sentence),
        "{}",
        error.message
    );
    assert!(
        error.message.ends_with(" Nothing was written."),
        "{}",
        error.message
    );
    // The unchanged design passes with nothing moved or cut away.
    assert_eq!(
        judge_snap(&pentalume.design, &pentalume.design),
        Ok(SnapOutcome::default())
    );
}

#[test]
fn end_to_end_a_dry_run_from_the_command_line_writes_nothing() {
    let Some(cams) = cams() else {
        return;
    };
    let input = testing::write_design("snap-meets-e2e.psdd", &cams.design);
    let outcome = testing::run(&["snap-meets", &input, "--dry-run"]);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    assert_eq!(outcome.files, [] as [OutFile; 0]);
    assert!(outcome.stdout.contains("Dry run"), "{}", outcome.stdout);
}
