//! Which change materialization refuses, with which error, and what an accepted batch holds.
//!
//! The stone is an octahedron (four crown facets, one pavilion tier, every depth pinned). Its
//! accepted change is a stretch along the axis, worked out here by hand: a plane at angle `t`
//! and depth `m` goes to `tan t' = k tan t` and `m' = m / hypot(sin t, cos t / k)`.

use super::super::{
    AngleChange, MastChange, MaterializeError, materialize, materialize_preserved_changes,
};
use crate::{
    Design, Edit, History,
    design::{ConstraintTier, ScheduleMeta, TierTarget},
    edit::EditError,
    meet_preservation::{MeetPreservationBaseline, PreservationPolicy, PreservationViolation},
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::MeetConstraint;

/// The tier count of [`octahedron`].
const TIERS: usize = 5;

/// Four 45 degree crown tiers `C0` to `C3` and the pavilion tier `P`, all pinned at 0.5.
fn octahedron() -> Design {
    let tier = |name: String, angle_deg, indices| ConstraintTier {
        name,
        angle_deg,
        indices,
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let mut tiers: Vec<_> = [0.0, 24.0, 48.0, 72.0]
        .into_iter()
        .enumerate()
        .map(|(i, index)| tier(format!("C{i}"), 45.0, vec![index]))
        .collect();
    tiers.push(tier("P".into(), -45.0, vec![0.0, 24.0, 48.0, 72.0]));
    let meta = ScheduleMeta {
        symmetry_order: 4,
        ..ScheduleMeta::standard_round_brilliant()
    };
    let mut design = Design::new(PreformSpec::block(4.0, 4.0, 4.0), meta, tiers);
    design.ensure_tier_ids();
    design
}

/// `design` stretched along the axis by `k`.
fn stretched(design: &Design, k: f64) -> Design {
    let mut result = design.clone();
    for tier in &mut result.tiers {
        let theta = tier.angle_deg.abs().to_radians();
        let length = theta.sin().hypot(theta.cos() / k);
        tier.angle_deg = (theta.tan() * k)
            .atan()
            .to_degrees()
            .copysign(tier.angle_deg);
        if let MeetConstraint::ScaleReference(mast) = &mut tier.constraint {
            *mast /= length;
        }
    }
    result
}

/// One angle and one depth change per tier, from `before` to `after`.
fn changes(before: &Design, after: &Design) -> (Vec<AngleChange>, Vec<MastChange>) {
    let angles = before
        .tiers
        .iter()
        .zip(&after.tiers)
        .enumerate()
        .map(|(index, (a, b))| AngleChange {
            index,
            from_deg: a.angle_deg,
            to_deg: b.angle_deg,
        })
        .collect();
    let masts = before
        .tiers
        .iter()
        .zip(&after.tiers)
        .enumerate()
        .map(|(index, (a, b))| {
            let (
                MeetConstraint::ScaleReference(from_mast),
                MeetConstraint::ScaleReference(to_mast),
            ) = (&a.constraint, &b.constraint)
            else {
                panic!("every tier of the fixture is pinned");
            };
            MastChange {
                index,
                from_mast: *from_mast,
                to_mast: *to_mast,
            }
        })
        .collect();
    (angles, masts)
}

fn run(
    design: &Design,
    angles: &[AngleChange],
    masts: &[MastChange],
) -> Result<(Design, Edit, usize), MaterializeError> {
    materialize_preserved_changes(design, angles, masts, None, PreservationPolicy::OPTIMIZE)
}

/// The refusal of `angles`/`masts` on `design`, which must leave the source as it was.
fn refusal(design: &Design, angles: &[AngleChange], masts: &[MastChange]) -> MaterializeError {
    let before = design.clone();
    let error = run(design, angles, masts).expect_err("the malformed change is refused");
    assert_eq!(design, &before, "the source is untouched");
    assert!(design.tier_ids_eq(&before));
    error
}

/// The error is the edit refusal of tier `index` in a design of `tiers` tiers.
fn assert_edit(error: &MaterializeError, index: usize, tiers: usize) {
    let MaterializeError::Edit(edit) = error else {
        panic!("an indexed edit refusal, not {error:?}");
    };
    assert_eq!(edit.index, index);
    assert_eq!(edit.tier_count, tiers);
    assert_eq!(edit.reason, EditError::at(index, tiers).reason);
}

/// The indices of a batch of `ModifyTier` edits, in order.
fn modified(edit: &Edit) -> Vec<usize> {
    let Edit::Batch(edits) = edit else {
        panic!("materialization returns one batch");
    };
    edits
        .iter()
        .map(|edit| match edit {
            Edit::ModifyTier { index, .. } => *index,
            other => panic!("only tier modifications, not {other:?}"),
        })
        .collect()
}

/// `good`, the angle change of tier 2, with one field made wrong in each case, and the tier the
/// refusal names.
const fn wrong_angle_changes(good: &AngleChange) -> [(usize, AngleChange); 6] {
    [
        (99, AngleChange { index: 99, ..*good }),
        (
            2,
            AngleChange {
                from_deg: 45.0_f64.next_up(),
                ..*good
            },
        ),
        (
            2,
            AngleChange {
                from_deg: -45.0,
                ..*good
            },
        ),
        (
            2,
            AngleChange {
                to_deg: f64::NAN,
                ..*good
            },
        ),
        (
            2,
            AngleChange {
                to_deg: f64::INFINITY,
                ..*good
            },
        ),
        (
            2,
            AngleChange {
                to_deg: f64::NEG_INFINITY,
                ..*good
            },
        ),
    ]
}

/// `good`, the depth change of tier 2, with one field made wrong in each case, and the tier the
/// refusal names.
const fn wrong_mast_changes(good: &MastChange) -> [(usize, MastChange); 8] {
    [
        (99, MastChange { index: 99, ..*good }),
        (
            2,
            MastChange {
                from_mast: 0.5_f64.next_up(),
                ..*good
            },
        ),
        (
            2,
            MastChange {
                to_mast: f64::NAN,
                ..*good
            },
        ),
        (
            2,
            MastChange {
                to_mast: f64::INFINITY,
                ..*good
            },
        ),
        (
            2,
            MastChange {
                to_mast: f64::NEG_INFINITY,
                ..*good
            },
        ),
        (
            2,
            MastChange {
                to_mast: 0.0,
                ..*good
            },
        ),
        (
            2,
            MastChange {
                to_mast: -0.0,
                ..*good
            },
        ),
        (
            2,
            MastChange {
                to_mast: -0.5,
                ..*good
            },
        ),
    ]
}

/// The control applies every angle and depth; then each single field made wrong is
/// refused as the edit of its own tier. Fails when a finite check is removed (the refusal then
/// comes from the geometry gate, not as tier 2's edit).
#[test]
fn each_malformed_field_is_refused_as_that_tiers_edit() {
    let design = octahedron();
    let target = stretched(&design, 1.03);
    let (angles, masts) = changes(&design, &target);
    let (trial, _, count) = run(&design, &angles, &masts).expect("the control is accepted");
    assert_eq!(count, TIERS);
    assert_eq!(
        trial.tiers, target.tiers,
        "both the angle and the depth edits"
    );

    let mut cases = 0;
    for (index, bad) in wrong_angle_changes(&angles[2]) {
        let mut angles = angles.clone();
        angles[2] = bad;
        assert_edit(&refusal(&design, &angles, &masts), index, TIERS);
        cases += 1;
    }
    for (index, bad) in wrong_mast_changes(&masts[2]) {
        let mut masts = masts.clone();
        masts[2] = bad;
        assert_edit(&refusal(&design, &angles, &masts), index, TIERS);
        cases += 1;
    }
    assert_eq!(cases, 14);
}

/// A depth change on a tier that is not pinned, or that has a target, is its edit
/// refusal. Fails when a targeted depth is allowed.
#[test]
fn a_depth_change_needs_a_pinned_untargeted_tier() {
    let design = octahedron();
    let (_, masts) = changes(&design, &stretched(&design, 1.03));

    let mut meeting = design.clone();
    meeting.tiers[2].constraint = MeetConstraint::MeetExisting;
    assert_edit(&refusal(&meeting, &[], &masts[2..3]), 2, TIERS);

    let mut targeted = design.clone();
    let id = targeted.tier_ids[2];
    targeted.tier_targets.insert(id, TierTarget::DepthMm(2.0));
    assert_edit(&refusal(&targeted, &[], &masts[2..3]), 2, TIERS);

    // The control: the same single change on the plain stone passes the parameter checks.
    materialize::preflight(&design, &[], &masts[2..3]).expect("a pinned depth may move");
}

/// The octahedron with `C1` following `relation` (which reads `C2`).
fn driven(relation: &str) -> Design {
    let mut design = octahedron();
    let relation = design.parse_relation(relation).expect("the relation reads");
    let id = design.tier_ids[1];
    design.tier_relations.insert(id, relation);
    design
}

/// A driven angle cannot be edited: a relation refusal, not an edit index. A stale
/// source value of the same change is reported first, as that tier's edit; the preflighted
/// path refuses the driven tier as its edit too.
#[test]
fn a_driven_angle_is_refused_as_a_relation() {
    let design = driven("C2");
    let change = AngleChange {
        index: 1,
        from_deg: 45.0,
        to_deg: 44.0,
    };
    let error = refusal(&design, &[change], &[]);
    let MaterializeError::Preservation(PreservationViolation::Relation(message)) = &error else {
        panic!("a relation refusal, not {error:?}");
    };
    assert_eq!(
        message,
        "Tier C1 follows a relation and cannot be changed directly"
    );
    assert_eq!(error.index(), None);

    let stale = AngleChange {
        from_deg: 40.0,
        ..change
    };
    assert_edit(&refusal(&design, &[stale], &[]), 1, TIERS);

    let direct = materialize::materialize_preflighted(
        &design,
        &[change],
        &[],
        None,
        PreservationPolicy::OPTIMIZE,
    )
    .expect_err("the driven tier is refused on this path too");
    assert_edit(&direct, 1, TIERS);
}

/// The sign of a zero source angle counts. A table at `+0.0` is not the change's
/// `-0.0`; the matching bits are accepted and change nothing.
#[test]
fn a_signed_zero_source_angle_must_match_by_bits() {
    let mut design = octahedron();
    let mut table = design.tiers[0].clone();
    table.name = "Table".into();
    table.angle_deg = 0.0;
    table.constraint = MeetConstraint::ScaleReference(0.4);
    design.tiers.push(table);
    design.ensure_tier_ids();
    let index = TIERS;
    let change = |from_deg| AngleChange {
        index,
        from_deg,
        to_deg: 0.0,
    };

    assert_edit(&refusal(&design, &[change(-0.0)], &[]), index, TIERS + 1);
    let (_, edit, count) = run(&design, &[change(0.0)], &[]).expect("the matching bits");
    assert_eq!(count, 0);
    assert_eq!(modified(&edit), [] as [usize; 0]);
}

/// A supplied baseline must be the source itself: other content, or the same content
/// with other tier identities, is stale and names no tier. Fails when only the content or
/// only the identities are compared.
#[test]
fn a_supplied_baseline_must_match_content_and_identities() {
    let design = octahedron();
    let baseline = MeetPreservationBaseline::capture(&design).expect("the stone captures");
    let against = |source: &Design| {
        materialize_preserved_changes(
            source,
            &[],
            &[],
            Some(&baseline),
            PreservationPolicy::OPTIMIZE,
        )
    };
    assert_eq!(against(&design).expect("the control").2, 0);

    let mut edited = design.clone();
    edited.tiers[0].name = "Renamed".into();
    let mut renumbered = design.clone();
    renumbered.tier_ids.swap(0, 1);
    assert_eq!(renumbered, design, "premise: only the identities differ");
    for source in [&edited, &renumbered] {
        let error = against(source).expect_err("a stale baseline");
        assert!(matches!(
            error,
            MaterializeError::Preservation(PreservationViolation::StaleCandidate)
        ));
        assert_eq!(error.index(), None);
    }
}

/// Two changes that both claim a tier's original value: the second is refused against
/// the trial, and the first conflict in order is the one reported. Fails when changes are only
/// checked against the source.
#[test]
fn a_second_change_of_one_tier_is_the_first_conflict_reported() {
    let design = octahedron();
    let angle = |index, to_deg| AngleChange {
        index,
        from_deg: 45.0,
        to_deg,
    };
    let angles = [
        angle(2, 44.9),
        angle(2, 44.8),
        angle(1, 44.7),
        angle(1, 44.6),
    ];
    assert_edit(&refusal(&design, &angles, &[]), 2, TIERS);

    let mast = |to_mast| MastChange {
        index: 3,
        from_mast: 0.5,
        to_mast,
    };
    assert_edit(&refusal(&design, &[], &[mast(0.51), mast(0.52)]), 3, TIERS);
}

/// An accepted batch lists each changed tier once, in order, the relation follower
/// included, and replaying it gives the same tiers as the hand-worked stretch.
#[test]
fn a_batch_lists_driven_followers_and_replays_to_the_same_tiers() {
    let design = driven("C2");
    let target = stretched(&design, 1.03);
    let (mut angles, masts) = changes(&design, &target);
    angles.remove(1);
    let (trial, edit, count) = run(&design, &angles, &masts).expect("an accepted stretch");
    assert_eq!(count, TIERS);
    assert_eq!(modified(&edit), [0, 1, 2, 3, 4]);
    assert_eq!(trial.tiers, target.tiers);

    let mut replayed = design;
    History::new()
        .apply(&mut replayed, edit)
        .expect("the batch applies");
    assert_eq!(replayed.tiers, target.tiers);

    // A follower whose angle alone changes is still listed, and no change counts nothing.
    let (angles, _) = changes(&trial, &trial);
    let unchanged = &angles[..1];
    let (_, edit, count) = run(&trial, unchanged, &[]).expect("a no-op change");
    assert_eq!(count, 0);
    assert_eq!(modified(&edit), [] as [usize; 0]);
}

/// A changed driver that leaves the relation without a usable angle is a relation
/// refusal that names no tier. Fails when it is reported as an edit of tier 0.
#[test]
fn an_unsatisfiable_relation_is_reported_as_a_relation_not_as_tier_zero() {
    let design = driven("C2 * 2 - 45");
    let change = AngleChange {
        index: 2,
        from_deg: 45.0,
        to_deg: 70.0,
    };
    let error = refusal(&design, &[change], &[]);
    assert!(
        matches!(
            &error,
            MaterializeError::Preservation(PreservationViolation::Relation(message))
                if message.contains("would come out at 95.00")
        ),
        "{error:?}"
    );
    assert_eq!(error.index(), None);
}

/// The policy decides: a grown stone is refused for its girdle gauge with the gauge
/// locked and accepted, every tier, without the lock.
#[test]
fn a_policy_violation_names_the_gate_and_no_tier() {
    let design = octahedron();
    let mut grown = design.clone();
    for tier in &mut grown.tiers {
        tier.constraint = MeetConstraint::ScaleReference(0.5 * 1.03);
    }
    let (_, masts) = changes(&design, &grown);
    let with = |policy| materialize_preserved_changes(&design, &[], &masts, None, policy);
    let error = with(PreservationPolicy::RETARGET).expect_err("the gauge is locked");
    assert!(matches!(
        error,
        MaterializeError::Preservation(PreservationViolation::GirdleGauge { .. })
    ));
    assert_eq!(error.index(), None);

    let free = PreservationPolicy {
        lock_girdle_gauge: false,
        ..PreservationPolicy::RETARGET
    };
    let (trial, _, count) = with(free).expect("a uniform growth");
    assert_eq!(count, TIERS);
    assert_eq!(trial.tiers, grown.tiers);
}
