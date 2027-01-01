//! Tests for pick mode's state machine, row stamp, corner cache and wording.

use super::{
    ScreenPoint,
    meet_pick::{
        PickRing, PickRingKind, accessible_ring, hint_armed, hint_none_visible, hint_ring,
        toast_picked,
    },
    pick_mode::{
        PickAfter, PickArmed, PickChoice, PickCornerCache, PickExit, PickMode, PickRowStamp,
        PickSession, PickWorld, after_pick, armed_note, parked_cutoff, pending_exit, resting_rings,
        restored_cutoff, row_awaits_solve,
    },
    provisional::tier_step,
};
use crate::{
    tier_label::{shown_tier_name, shown_tier_names},
    view_model::meet_pick_row::meet_pick_blocked_text,
};
use glam::DVec3;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, MeetPickBlock, PickCorner, PickedFacet, PreformSpec,
    ScheduleMeta, TierId, TierMeetPick, design::TierRef,
};
use pleochroma_solid::cut_position::MODEL_ROUGH;

/// The standard round brilliant's stored index of its table.
const TABLE: usize = 0;

/// The armed pick mode the exit tests start from: tier 5, generation 7, epoch 2, slider parked
/// on 3.
const ARMED_PICK: PickArmed = PickArmed {
    tier: 5,
    generation: 7,
    epoch: 2,
    parked: 3,
};

/// Nothing has changed since [`ARMED_PICK`].
const fn unchanged_world() -> PickWorld {
    PickWorld {
        other_view: false,
        selected: Some(5),
        generation: 7,
        epoch: 2,
        cutoff: 3,
    }
}

/// The standard round brilliant every arming test starts from.
fn brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// The standard round brilliant with its table set to meet the solver's chosen vertex, as the
/// pick-corner lesson's first step does.
fn brilliant_with_table_unspecified() -> Design {
    let mut design = brilliant();
    design
        .apply_edit(Edit::SetConstraint {
            index: TABLE,
            constraint: MeetConstraint::MeetExisting,
        })
        .expect("the table can meet the solver's choice");
    design
}

/// The first flat tier of the design's cutting order.
fn first_cut_tier(design: &Design) -> usize {
    design
        .cutting_order()
        .into_iter()
        .find_map(|tier| match tier {
            TierRef::Flat(index) => Some(index),
            TierRef::Concave(_) => None,
        })
        .expect("the brilliant has flat tiers")
}

/// A hand-built ring at one corner of `kind` with the given tier names.
fn ring(corner: usize, kind: PickRingKind, names: &[&str]) -> PickRing {
    PickRing {
        corner,
        at: ScreenPoint::new(100.0, 100.0),
        depth: 1.0,
        kind,
        tiers: vec![4, 5, 6],
        names: names.iter().map(|name| (*name).to_owned()).collect(),
        unnamed_tier: (kind == PickRingKind::Unnamed).then_some(3),
        facets: if kind == PickRingKind::Valid {
            vec![4, 5, 6]
        } else {
            Vec::new()
        },
    }
}

/// One flat corner at the origin whose three picked facets are tier 1 at index 0.
fn corner() -> PickCorner {
    let facet = PickedFacet {
        tier: TierId(1),
        index: 0.0,
    };
    PickCorner {
        point: DVec3::ZERO,
        tiers: vec![1, 2, 3],
        pick: TierMeetPick { facets: [facet; 3] },
        mast: 0.5,
        unnamed_tier: None,
    }
}

#[test]
fn arming_parks_the_cut_slider_before_the_tier_and_cancel_puts_it_back() {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    for tier in 0..design.tiers.len() {
        let step = tier_step(&design, tier).expect("every tier is a flat step");
        let expected = if step == 0 {
            MODEL_ROUGH
        } else {
            i32::try_from(step - 1).expect("a small step")
        };
        assert_eq!(parked_cutoff(&design, tier), Some(expected), "tier {tier}");
    }
    assert_eq!(parked_cutoff(&design, design.tiers.len()), None);

    // Cancel and a pick put the saved position back; so does leaving for another change that
    // keeps the slider.
    for exit in [
        PickExit::Cancel,
        PickExit::Picked,
        PickExit::Selection,
        PickExit::OtherView,
        PickExit::Edited,
        PickExit::Slice,
    ] {
        assert!(exit.restores_cut(), "{exit:?}");
        assert_eq!(restored_cutoff(exit, 3, 3, -1), Some(-1), "{exit:?}");
    }
    // Nothing to do when the slider already stood there.
    assert_eq!(restored_cutoff(PickExit::Cancel, 3, 3, 3), None);
    // A new design starts uncut, and a slider the user moved stays where it was put.
    assert_eq!(restored_cutoff(PickExit::Replaced, 3, 3, -1), None);
    assert_eq!(restored_cutoff(PickExit::SliderMoved, 4, 3, -1), None);
    assert_eq!(restored_cutoff(PickExit::Cancel, 4, 3, -1), None);
}

#[test]
fn pick_mode_ends_for_each_change_it_cannot_survive_and_for_nothing_else() {
    let armed = ARMED_PICK;
    assert_eq!(pending_exit(&armed, &unchanged_world()), None);

    let mut now = unchanged_world();
    now.selected = Some(4);
    assert_eq!(pending_exit(&armed, &now), Some(PickExit::Selection));
    now.selected = None;
    assert_eq!(pending_exit(&armed, &now), Some(PickExit::Selection));

    let mut now = unchanged_world();
    now.other_view = true;
    assert_eq!(pending_exit(&armed, &now), Some(PickExit::OtherView));

    let mut now = unchanged_world();
    now.generation = 8;
    assert_eq!(pending_exit(&armed, &now), Some(PickExit::Edited));

    let mut now = unchanged_world();
    now.epoch = 3;
    now.generation = 9;
    assert_eq!(
        pending_exit(&armed, &now),
        Some(PickExit::Replaced),
        "a replacement wins over the edit count it carries"
    );

    let mut now = unchanged_world();
    now.cutoff = -1;
    assert_eq!(pending_exit(&armed, &now), Some(PickExit::SliderMoved));

    // The first change in the check order names the exit.
    let moved = PickWorld {
        other_view: true,
        selected: None,
        generation: 9,
        epoch: 3,
        cutoff: -1,
    };
    assert_eq!(pending_exit(&armed, &moved), Some(PickExit::OtherView));
    let elsewhere = PickWorld {
        other_view: false,
        ..moved
    };
    assert_eq!(pending_exit(&armed, &elsewhere), Some(PickExit::Selection));
    let chosen = PickWorld {
        selected: Some(5),
        ..elsewhere
    };
    assert_eq!(pending_exit(&armed, &chosen), Some(PickExit::Replaced));
    let same_design = PickWorld { epoch: 2, ..chosen };
    assert_eq!(pending_exit(&armed, &same_design), Some(PickExit::Edited));
}

#[test]
fn the_armed_row_sentence_names_the_tiers_and_counts_the_corners() {
    let names = |list: &[&str]| list.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        armed_note(&names(&["P1", "P2"]), Some(9)),
        "Click a ringed corner in the view. P1 and P2 meet in 9 corners; the pick says which \
         one."
    );
    assert_eq!(
        armed_note(&names(&["P1"]), Some(1)),
        "Click a ringed corner in the view. P1 has 1 corner; the pick says which one."
    );
    assert_eq!(
        armed_note(&names(&["P1", "P2"]), None),
        "Click a ringed corner in the view."
    );
    assert_eq!(
        armed_note(&[], Some(4)),
        "Click a ringed corner in the view."
    );
}

#[test]
fn the_meet_point_row_waits_while_the_design_is_newer_than_its_masts() {
    // Masts of the design as it is: nothing to wait for, whatever landed.
    assert!(!row_awaits_solve(7, Some(7), Some(7)));
    assert!(!row_awaits_solve(7, Some(7), Some(6)));
    assert!(!row_awaits_solve(7, Some(7), None));
    // An edit made generation 8; the masts and the last frame are those of generation 7.
    assert!(row_awaits_solve(8, Some(7), Some(7)));
    // Before the first solve, and before the first frame.
    assert!(row_awaits_solve(1, None, None));
    assert!(row_awaits_solve(8, Some(7), None));
    // The frame of generation 8 landed without masts (the solve failed): the wait is over.
    assert!(!row_awaits_solve(8, Some(7), Some(8)));
    assert!(!row_awaits_solve(1, None, Some(1)));
    // A background solve filed the masts of generation 8 before any frame of it landed.
    assert!(!row_awaits_solve(8, Some(8), Some(7)));
}

#[test]
fn arming_a_tier_with_nothing_cut_before_it_says_why() {
    let design = brilliant();
    let first = first_cut_tier(&design);
    assert_eq!(
        PickMode::arm(&design, first, 1, 0, -1).err(),
        Some(Some(meet_pick_blocked_text(
            &design,
            first,
            MeetPickBlock::NothingCutBefore
        )))
    );
    assert_eq!(
        PickMode::arm(&design, design.tiers.len(), 1, 0, -1).err(),
        Some(None)
    );
    let empty = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        Vec::new(),
    );
    assert_eq!(PickMode::arm(&empty, 0, 1, 0, -1).err(), Some(None));
}

#[test]
fn arming_the_table_parks_the_slider_before_it() {
    let design = brilliant_with_table_unspecified();
    let mode = PickMode::arm(&design, TABLE, 1, 0, -1).expect("the table can be armed");
    let parked = parked_cutoff(&design, TABLE).expect("the table is a cutting step");
    assert_eq!(
        mode.armed(),
        PickArmed {
            tier: TABLE,
            generation: 1,
            epoch: 0,
            parked,
        }
    );
    assert_eq!(
        mode.armed().parked,
        parked,
        "the slider parks before the table"
    );
    assert_eq!(mode.saved_cutoff(), -1);
    assert_eq!(mode.label(), shown_tier_name(&design, TABLE));
    assert_eq!(mode.label(), "Table");
    assert_eq!(mode.names().to_vec(), shown_tier_names(&design));
    assert_eq!(mode.note(), armed_note(&[], None));
    assert_eq!(mode.rings().len(), 0);
    assert_eq!(mode.lit(), None);
    assert_eq!(mode.outline().len(), 0);
}

#[test]
fn a_choice_follows_the_ring_and_the_generation() {
    let design = brilliant_with_table_unspecified();
    let mut mode = PickMode::arm(&design, TABLE, 1, 0, -1).expect("the table can be armed");
    let valid = ring(
        7,
        PickRingKind::Valid,
        &["Girdle", "Pavilion Main", "Lower Girdle"],
    );
    let unnamed = ring(
        8,
        PickRingKind::Unnamed,
        &["Girdle", "Pavilion Main", "Culet"],
    );
    let current = ring(
        9,
        PickRingKind::Current,
        &["Star", "Crown Main", "Upper Girdle"],
    );
    assert!(mode.set_rings(vec![valid.clone(), unnamed, current], 3));
    let at = |generation| world_of(&mode, generation);
    assert_eq!(
        mode.choose(0, &at(1)),
        PickChoice::Cut {
            corner: 7,
            toast: toast_picked(mode.label(), &valid.names),
        }
    );
    assert_eq!(
        mode.choose(1, &at(1)),
        PickChoice::Nothing,
        "an unnamed ring cannot be picked"
    );
    assert_eq!(
        mode.choose(2, &at(1)),
        PickChoice::Leave(PickExit::Cancel),
        "the ring is the pick the tier already has"
    );
    assert_eq!(
        mode.choose(0, &at(2)),
        PickChoice::Leave(PickExit::Edited),
        "the design moved on since arming"
    );
    assert_eq!(mode.choose(99, &at(1)), PickChoice::Nothing, "no such ring");
}

/// The world of `mode` with nothing changed but the design generation.
fn world_of(mode: &PickMode, generation: u64) -> PickWorld {
    let armed = mode.armed();
    armed.world(
        false,
        Some(armed.tier),
        generation,
        armed.epoch,
        armed.parked,
    )
}

/// A ring click is judged against the world as it is now and takes
/// its corner only from the cache of the armed tier and design generation. Fails if a changed
/// world still cuts, or if a corner cached for another generation or tier is accepted.
#[test]
fn an_accept_needs_an_unmoved_world_and_the_armed_generations_corner() {
    let design = brilliant_with_table_unspecified();
    let mut session = PickSession::new();
    let mut mode = PickMode::arm(&design, TABLE, 1, 4, -1).expect("the table can be armed");
    let names = ["Girdle", "Pavilion Main", "Lower Girdle"];
    assert!(mode.set_rings(vec![ring(0, PickRingKind::Valid, &names)], 1));
    let armed = mode.armed();
    let here = world_of(&mode, 1);
    session.mode = Some(mode);
    assert_eq!(
        session.accept(0, &here),
        PickChoice::Nothing,
        "nothing cached"
    );

    let cached = corner();
    let _ = session
        .corners
        .corners(TABLE, 1, 1, || Some(vec![cached.clone()]));
    let toast = "Table now meets the corner of Girdle, Pavilion Main and Lower Girdle.";
    assert_eq!(
        session.accept(0, &here),
        PickChoice::Cut {
            corner: cached.clone(),
            toast: toast.to_owned(),
        }
    );

    let parked = armed.parked;
    let changes = [
        (
            armed.world(false, Some(TABLE + 1), 1, 4, parked),
            PickExit::Selection,
        ),
        // Selection and edit at once: the selection names the exit.
        (
            armed.world(false, Some(TABLE + 1), 2, 4, parked),
            PickExit::Selection,
        ),
        (
            armed.world(false, Some(TABLE), 2, 4, parked),
            PickExit::Edited,
        ),
        // Another design with the same tier index, and one that cleared the selection.
        (
            armed.world(false, Some(TABLE), 1, 5, parked),
            PickExit::Replaced,
        ),
        (armed.world(false, None, 9, 5, parked), PickExit::Replaced),
        (
            armed.world(false, Some(TABLE), 1, 4, parked - 1),
            PickExit::SliderMoved,
        ),
        (
            armed.world(true, Some(TABLE), 1, 4, parked),
            PickExit::OtherView,
        ),
    ];
    for (now, exit) in changes {
        assert_eq!(session.accept(0, &now), PickChoice::Leave(exit), "{now:?}");
    }

    // Corners cached for another generation, or another tier, are not the armed tier's.
    for (tier, generation) in [(TABLE, 2), (TABLE + 1, 1)] {
        let _ = session
            .corners
            .corners(tier, generation, generation, || Some(vec![cached.clone()]));
        assert_eq!(session.accept(0, &here), PickChoice::Nothing);
    }
    session.mode = None;
    assert_eq!(session.accept(0, &here), PickChoice::Nothing, "mode off");
}

#[test]
fn after_a_pick_the_mode_leaves_or_stays() {
    assert_eq!(
        after_pick(Ok(true), "t".into()),
        PickAfter::Leave {
            exit: PickExit::Picked,
            toast: Some("t".to_string()),
        }
    );
    assert_eq!(
        after_pick(Ok(false), "t".into()),
        PickAfter::Leave {
            exit: PickExit::Cancel,
            toast: None,
        }
    );
    assert_eq!(
        after_pick(Err("x".into()), "t".into()),
        PickAfter::Refused("x".to_string())
    );
}

#[test]
fn the_hint_and_the_outline_follow_the_lit_ring() {
    let design = brilliant_with_table_unspecified();
    let mut mode = PickMode::arm(&design, TABLE, 1, 0, -1).expect("the table can be armed");
    let label = mode.label().to_owned();
    assert_eq!(mode.hint(), hint_none_visible(&label));
    assert_eq!(mode.outline().len(), 0);

    let valid = ring(
        7,
        PickRingKind::Valid,
        &["Girdle", "Pavilion Main", "Lower Girdle"],
    );
    let unnamed = ring(
        8,
        PickRingKind::Unnamed,
        &["Girdle", "Pavilion Main", "Culet"],
    );
    let last = ring(
        9,
        PickRingKind::Valid,
        &["Star", "Crown Main", "Upper Girdle"],
    );
    let rings = vec![valid.clone(), unnamed.clone(), last];
    assert!(mode.set_rings(rings.clone(), 3), "the first count");
    assert!(
        !mode.set_rings(rings.clone(), 3),
        "the count was known already"
    );
    assert_eq!(mode.hint(), hint_armed(&label), "no ring is lit");
    assert_eq!(mode.outline().len(), 0);

    assert!(mode.light(Some(0)), "lighting a ring changes the hint");
    assert!(
        !mode.light(Some(0)),
        "lighting the same ring again changes nothing"
    );
    assert_eq!(mode.lit(), Some(0));
    let names = mode.names().to_vec();
    assert_eq!(
        mode.hint(),
        format!(
            "{} {}",
            hint_ring(&valid, &label, &names),
            accessible_ring(0, rings.len(), &valid)
        )
    );
    assert!(mode.hint().starts_with(&hint_ring(&valid, &label, &names)));
    assert_eq!(mode.outline(), vec![4, 5, 6]);

    assert!(mode.step(1), "a step forward lights the next ring");
    assert_eq!(mode.lit(), Some(1));
    assert_eq!(
        mode.hint(),
        format!(
            "{} {}",
            hint_ring(&unnamed, &label, &names),
            accessible_ring(1, rings.len(), &unnamed)
        )
    );
    assert!(
        mode.outline().is_empty(),
        "an unnamed ring outlines nothing"
    );
    assert!(!mode.step(0), "a step of zero stays on the lit ring");
    assert!(mode.step(-1), "a step back returns to the first ring");
    assert_eq!(mode.lit(), Some(0));
    assert_eq!(mode.outline(), vec![4, 5, 6]);
}

#[test]
fn the_corner_cache_computes_once_per_key() {
    let cached = corner();
    let mut cache = PickCornerCache::default();
    let mut calls = 0_u32;
    let first = cache.corners(5, 7, 7, || {
        calls += 1;
        Some(vec![cached.clone()])
    });
    assert_eq!(calls, 1);
    let again = cache.corners(5, 7, 7, || {
        calls += 1;
        Some(vec![cached.clone()])
    });
    assert_eq!(calls, 1, "the same key computes nothing again");
    assert_eq!(again, first);
    assert_eq!(cache.corner(5, 7, 0), Some(cached.clone()));
    assert_eq!(cache.corner(5, 7, 1), None, "no such corner");
    assert_eq!(cache.corner(4, 7, 0), None, "another tier");
    assert_eq!(cache.corner(5, 8, 0), None, "another design generation");

    let other = cache.corners(5, 8, 7, || {
        calls += 1;
        Some(vec![cached.clone()])
    });
    assert_eq!(calls, 2, "another design generation computes again");
    assert_eq!(other.len(), 1);
    let failed = cache.corners(5, 8, 9, || {
        calls += 1;
        None
    });
    assert_eq!(calls, 3, "another solved generation computes again");
    assert!(
        failed.is_empty(),
        "a failed computation caches an empty list"
    );
    assert!(cache.corner(5, 8, 0).is_none(), "a failure keeps no corner");
    let failed_again = cache.corners(5, 8, 9, || {
        calls += 1;
        Some(vec![cached.clone()])
    });
    assert_eq!(calls, 3, "the empty list is cached under the same key");
    assert!(failed_again.is_empty());
}

#[test]
fn the_row_stamp_waits_for_the_solve_of_the_edit() {
    let mut stamp = PickRowStamp::default();
    assert!(stamp.due(5, Some(4)), "before any stamp the row publishes");
    assert!(stamp.stamp(5, Some(4)), "masts of an older solve wait");
    assert!(!stamp.due(5, Some(4)), "the same masts need no republish");
    assert!(stamp.due(5, Some(5)), "other masts need a republish");
    stamp.note_landed(5);
    assert!(
        stamp.due(5, Some(4)),
        "the frame of the design ends the wait"
    );
    assert!(
        !stamp.stamp(5, Some(5)),
        "the design's own masts do not wait"
    );
    assert!(!stamp.due(5, Some(5)));
}

#[test]
fn the_resting_rings_keep_only_the_current_pick() {
    let rings = vec![
        ring(
            7,
            PickRingKind::Valid,
            &["Girdle", "Pavilion Main", "Lower Girdle"],
        ),
        ring(8, PickRingKind::Unnamed, &["Girdle"]),
        ring(
            9,
            PickRingKind::Current,
            &["Star", "Crown Main", "Upper Girdle"],
        ),
    ];
    let resting = resting_rings(rings);
    assert_eq!(resting.len(), 1);
    assert_eq!(resting[0].corner, 9);
    assert_eq!(resting[0].kind, PickRingKind::Current);
    assert_eq!(resting_rings(Vec::new()).len(), 0);
}
