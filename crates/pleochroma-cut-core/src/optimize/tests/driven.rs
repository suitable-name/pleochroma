//! Tests for tiers that follow a relation: they are never free, a candidate that moves
//! a tier they read moves them too (so the score describes a design the user can get),
//! their angle never appears in a change list (their depth may: followers keep depth
//! freedom), and applying a candidate leaves the relations satisfied in the same undo step.
//!
//! Each test runs on a stand-in brilliant and, when the library holds it, on RBC-445. On
//! RBC-445 tier 8 is "B" (29.0 degrees) and tier 9 is "C" (28.1 degrees); C is made to follow
//! B with `B - 0.9`. On the stand-in the upper girdle (41.0 degrees) follows the crown main
//! (34.5) or, where the crown main is pinned, the star (15.0).

use super::{
    super::{
        AngleChange, MastChange, ObjectiveComponents, OptimizeCandidate, OptimizeConfig,
        SearchHooks, apply_optimize_candidate, apply_optimize_outcome, apply_optimize_result,
        candidate, free_tier_indices, free_tier_indices_with, optimize_design_with,
        space::settle_relations,
    },
    anchored::{anchored_options, space_for},
    fixtures::{imported_rbc, rbc_445, uncertified_candidate, yield_only_weights},
    stand_ins::{imported, meet_derived, on_each},
};
use crate::{design::Design, edit::History};
use pleochroma::{geometry::meet_solver::MeetConstraint, optics::materials::GemMaterial};

/// A design, the tier that is to follow, the tier it reads and the relation between them.
struct Linked {
    design: Design,
    driver: usize,
    follower: usize,
    relation: &'static str,
    /// An angle to turn the driver to, and the angle the follower then has.
    turn: (f64, f64),
}

impl Linked {
    /// The design with the follower following the relation.
    fn followed(&self) -> Design {
        let mut design = self.design.clone();
        follow(&mut design, self.follower, self.relation);
        design
    }
}

/// The crown main drives the upper girdle of the pinned brilliant.
fn pinned_stand_in() -> Linked {
    Linked {
        design: imported(),
        driver: 2,
        follower: 3,
        relation: "[Crown Main] + 6.5",
        turn: (36.0, 42.5),
    }
}

/// The star drives the upper girdle, both left to the meet solver.
fn meet_stand_in() -> Linked {
    Linked {
        design: meet_derived(),
        driver: 1,
        follower: 3,
        relation: "[Star] + 26",
        turn: (17.0, 43.0),
    }
}

/// The library case: "C" (tier 9) follows "B" (tier 8).
const fn library(design: Design) -> Linked {
    Linked {
        design,
        driver: 8,
        follower: 9,
        relation: "B - 0.9",
        turn: (30.0, 29.1),
    }
}

/// Makes tier `follower` follow the relation `text` and moves it to the angle that gives.
fn follow(design: &mut Design, follower: usize, text: &str) {
    design.ensure_tier_ids();
    let relation = design.parse_relation(text).expect("the relation reads");
    let id = design.tier_ids[follower];
    design.tier_relations.insert(id, relation);
    let updates = design.evaluate_relations().expect("the relation evaluates");
    for (position, angle_deg) in updates {
        design.tiers[position].angle_deg = angle_deg;
    }
}

fn yield_only() -> OptimizeConfig {
    OptimizeConfig {
        weights: yield_only_weights(),
        seed: 7,
        max_evaluations: 24,
        polish_start_step_deg: None,
        ..OptimizeConfig::default()
    }
}

fn candidate_of(changes: Vec<AngleChange>) -> OptimizeCandidate {
    uncertified_candidate(
        changes,
        Vec::new(),
        ObjectiveComponents {
            windowing_pct: 0.0,
            extinction_pct: 0.0,
            tilt_brilliance_pct: 0.0,
        },
        0.0,
    )
}

// --- which tiers are free ---

#[test]
fn a_tier_that_follows_a_relation_is_never_free() {
    on_each(meet_stand_in(), rbc_445().map(library), |case| {
        assert!(free_tier_indices(&case.design).contains(&case.follower));
        let free = free_tier_indices(&case.followed());
        assert!(
            !free.contains(&case.follower),
            "the follower is not a variable"
        );
        assert!(free.contains(&case.driver), "the tier it reads still is");
    });
}

#[test]
fn a_tier_that_follows_a_relation_is_not_an_anchored_variable_either() {
    on_each(pinned_stand_in(), imported_rbc().map(library), |case| {
        let design = case.followed();
        let options = anchored_options(&design);
        assert!(
            options.anchor_hinges.contains_key(&case.follower),
            "the hinge is there; only the relation keeps the tier out"
        );
        let free = free_tier_indices_with(&design, &options);
        assert!(free.contains(&case.driver));
        assert!(!free.contains(&case.follower));
    });
}

// --- the candidate that gets scored is the design the user gets ---

#[test]
fn writing_the_angle_of_a_tier_moves_the_tiers_that_follow_it() {
    on_each(pinned_stand_in(), imported_rbc().map(library), |case| {
        let design = case.followed();
        let options = anchored_options(&design);
        let (space, _free) = space_for(&design, &options);
        let (turn_to, follower_deg) = case.turn;

        let mut moved = design;
        assert!(space.write_angle(&mut moved, case.driver, turn_to));
        assert_eq!(moved.tiers[case.driver].angle_deg, turn_to);
        assert!(
            (moved.tiers[case.follower].angle_deg - follower_deg).abs() < 1e-9,
            "the follower must keep its offset from the tier it follows, got {}",
            moved.tiers[case.follower].angle_deg
        );
    });
}

#[test]
fn a_candidate_whose_relations_cannot_be_satisfied_is_dropped() {
    // The first relation gives no facet angle at all; the second gives one past the 89.5
    // degrees the search keeps clear of.
    on_each(
        (imported(), 3, ["[Crown Main] + 80", "[Crown Main] + 55.2"]),
        imported_rbc().map(|design| (design, 9, ["B + 80", "B + 60.6"])),
        |(design, follower, [impossible, near_vertical])| {
            let mut broken = design.clone();
            broken.ensure_tier_ids();
            let relation = broken.parse_relation(impossible).expect("the text reads");
            let id = broken.tier_ids[*follower];
            broken.tier_relations.insert(id, relation);
            assert!(!settle_relations(&mut broken));

            let mut steep = design.clone();
            steep.ensure_tier_ids();
            let relation = steep.parse_relation(near_vertical).expect("the text reads");
            let id = steep.tier_ids[*follower];
            steep.tier_relations.insert(id, relation);
            assert!(!settle_relations(&mut steep));
        },
    );
}

#[test]
fn a_design_without_relations_is_settled_untouched() {
    on_each(imported(), imported_rbc(), |before| {
        let mut design = before.clone();
        assert!(settle_relations(&mut design));
        assert_eq!(&design, before);
    });
}

// --- a whole run ---

/// Optimize with only the tier that the follower reads free: every candidate keeps the
/// relation, the follower is in no angle change list, and the candidate's yield is the yield
/// of the design the relation produces.
///
/// The follower keeps its depth freedom: `movable_masts` lets a pinned follower with a hinge
/// move its mast, since the meets it shares with the turned crown facet need it. A listed depth
/// change of the follower starts from the pinned mast, and applying it reproduces the listed
/// depth bit for bit, while its angle moves only through the relation. The check is not
/// vacuous: some certified state must list the follower's depth.
#[test]
fn every_candidate_keeps_the_relation_and_never_lists_the_followers_angle() {
    on_each(
        pinned_stand_in(),
        imported_rbc().map(library),
        check_run_keeps_relation,
    );
}

/// The follower's pinned depth after `applied` took a change list: bit for bit the depth that
/// list named, or, when the list does not name it, bit for bit the pinned mast. Returns whether
/// the list named it, so the exact branch is known to have run.
fn follower_depth_reproduced(
    applied: &Design,
    listed: &[MastChange],
    follower: usize,
    pinned_mast: f64,
) -> bool {
    let MeetConstraint::ScaleReference(now) = applied.tiers[follower].constraint else {
        panic!("the follower stays pinned");
    };
    let mut listed_follower = false;
    for mast in listed.iter().filter(|m| m.index == follower) {
        listed_follower = true;
        assert_eq!(mast.from_mast.to_bits(), pinned_mast.to_bits());
        assert_eq!(
            now.to_bits(),
            mast.to_mast.to_bits(),
            "applying must reproduce the listed follower depth exactly"
        );
    }
    if !listed_follower {
        assert_eq!(
            now.to_bits(),
            pinned_mast.to_bits(),
            "a list that does not name the follower's depth must leave it pinned as it was"
        );
    }
    listed_follower
}

/// The applied candidate satisfies the relation and loses what the candidate says it loses.
fn assert_applied_is_scored(applied: &Design, case: &Linked, offset: f64, scored_loss: f32) {
    let driver_deg = applied.tiers[case.driver].angle_deg;
    assert!(
        (applied.tiers[case.follower].angle_deg - (driver_deg + offset)).abs() < 1e-9,
        "the follower must keep its offset {offset}: driver {driver_deg}, follower {}",
        applied.tiers[case.follower].angle_deg
    );
    for (position, angle_deg) in applied.evaluate_relations().expect("evaluates") {
        assert_eq!(applied.tiers[position].angle_deg, angle_deg);
    }

    let solved = applied.solve().expect("the applied design solves");
    let planes = applied.planes_from_solved(&solved);
    let applied_loss = candidate::yield_loss_pct(
        applied,
        pleochroma::geometry::stone_metrics::measure_solid(&planes).as_ref(),
    );
    assert!(
        (applied_loss - scored_loss).abs() < 1e-4,
        "the scored design must be the applied one: scored {scored_loss}, applied {applied_loss}"
    );
}

fn check_run_keeps_relation(case: &Linked) {
    let (driver, follower) = (case.driver, case.follower);
    let design = case.followed();
    let offset = design.tiers[follower].angle_deg - design.tiers[driver].angle_deg;
    let MeetConstraint::ScaleReference(pinned) = design.tiers[follower].constraint else {
        panic!("the imported follower is pinned");
    };
    let mut options = anchored_options(&design);
    options
        .anchor_hinges
        .retain(|index, _| *index == driver || *index == follower);
    let driver_deg = design.tiers[driver].angle_deg;
    options
        .angle_bounds
        .insert(driver, (driver_deg - 2.0, driver_deg + 2.0));
    options.keep_candidates = 3;
    options.candidate_separation_deg = Some(0.25);
    assert_eq!(free_tier_indices_with(&design, &options), vec![driver]);

    let result = optimize_design_with(
        &design,
        &GemMaterial::diamond(),
        &yield_only(),
        &options,
        &SearchHooks::default(),
    )
    .expect("the design solves");
    assert!(result.outcome.evaluations > 0, "the run searched");
    assert!(
        !result.candidates.is_empty(),
        "turning the crown facet changes how much of the rough is kept"
    );
    assert!(result.outcome.changes.iter().all(|c| c.index != follower));

    let reproduced = |applied: &Design, listed: &[MastChange]| {
        follower_depth_reproduced(applied, listed, follower, pinned)
    };
    let mut follower_depth_listed = false;

    // Applying the result itself (one undo step) reproduces every listed follower depth,
    // through both apply APIs: the outcome alone (rebuilt from its provenance) and the
    // result (its `changes` together with its `mast_changes`).
    let mut applied = design.clone();
    let mut history = History::new();
    apply_optimize_outcome(&mut history, &mut applied, &result.outcome)
        .expect("the result applies to the design it was computed from");
    follower_depth_listed |= reproduced(&applied, &result.mast_changes);
    assert!(history.undo(&mut applied).expect("one undo step"));
    assert_eq!(applied, design);
    let mut applied = design.clone();
    let mut history = History::new();
    apply_optimize_result(&mut history, &mut applied, &result)
        .expect("the result applies through its own API");
    follower_depth_listed |= reproduced(&applied, &result.mast_changes);
    assert!(history.undo(&mut applied).expect("one undo step"));
    assert_eq!(applied, design);

    for candidate_found in &result.candidates {
        assert!(candidate_found.changes.iter().all(|c| c.index != follower));

        let mut applied = design.clone();
        let mut history = History::new();
        apply_optimize_candidate(&mut history, &mut applied, candidate_found)
            .expect("a candidate applies to the design it was computed from");
        // A listed depth of the follower starts from the pinned mast and is what applying
        // leaves on the tier.
        follower_depth_listed |= reproduced(&applied, &candidate_found.mast_changes);
        assert_applied_is_scored(&applied, case, offset, candidate_found.yield_loss_pct);
    }
    assert!(
        follower_depth_listed,
        "the turned crown facet moves the meets the follower shares with it, so some certified \
         state lists its depth; otherwise the exact check above never ran"
    );
}

/// With several tiers free, the follower is still never a variable and never listed.
#[test]
fn a_run_with_many_free_tiers_never_changes_the_follower_directly() {
    on_each(pinned_stand_in(), imported_rbc().map(library), |case| {
        let design = case.followed();
        let follower = case.follower;
        let mut options = anchored_options(&design);
        for index in free_tier_indices_with(&design, &options) {
            let angle = design.tiers[index].angle_deg;
            options
                .angle_bounds
                .insert(index, (angle - 1.0, angle + 1.0));
        }
        assert!(!options.angle_bounds.contains_key(&follower));
        let result = optimize_design_with(
            &design,
            &GemMaterial::diamond(),
            &yield_only(),
            &options,
            &SearchHooks::default(),
        )
        .expect("the design solves");
        assert!(result.outcome.evaluations > 0, "the run searched");
        for candidate_found in &result.candidates {
            assert!(candidate_found.changes.iter().all(|c| c.index != follower));
        }
        assert!(result.outcome.changes.iter().all(|c| c.index != follower));
    });
}

// --- applying ---

/// An uncertified change of the driver by one degree is refused and leaves nothing to undo.
fn assert_uncertified_change_is_refused(original: &Design, driver: usize) {
    let mut design = original.clone();
    let mut history = History::new();
    let from_deg = original.tiers[driver].angle_deg;
    let found = candidate_of(vec![AngleChange {
        index: driver,
        from_deg,
        to_deg: from_deg + 1.0,
    }]);

    assert!(apply_optimize_candidate(&mut history, &mut design, &found).is_err());
    assert_eq!(&design, original);
    assert!(!history.can_undo());
}

#[test]
fn uncertified_angle_changes_cannot_move_a_follower() {
    on_each(pinned_stand_in(), imported_rbc().map(library), |case| {
        assert_uncertified_change_is_refused(&case.followed(), case.driver);
    });
}

#[test]
fn uncertified_angle_changes_cannot_bypass_the_network() {
    on_each(pinned_stand_in(), imported_rbc().map(library), |case| {
        assert_uncertified_change_is_refused(&case.design, case.driver);
    });
}
