//! Provisional angle and depth drags, Escape and the solved frame used for Keep.

use super::*;
use crate::{
    loading::next_free_block_name,
    manipulate::{
        name_like_its_code,
        provisional::{plan_slice, with_provisional_tier},
    },
    solve_policy::tests::over_the_plane_cap,
};
use pleochroma::geometry::meet_solver::{MeetNameResolver, TokenResolution};
use pleochroma_cut_core::TierId;

mod landing;
mod table;

#[test]
fn the_slice_avoids_padded_names_when_it_chooses_a_block_name_or_code() {
    let mut committed = committed_design();
    let original_plan = build(&committed);
    let at = original_plan.tier_index;
    let code = original_plan.design.tier_codes().flat[at].code.clone();
    let mut candidate = original_plan.tier().expect("a planned tier").clone();
    let first_block_name = next_free_block_name(candidate.angle_deg, &[]);
    let fallback = next_free_block_name(
        candidate.angle_deg,
        &[first_block_name.clone(), code.clone()],
    );
    let first = first_block_name.to_ascii_lowercase();
    let legacy = if code == first_block_name {
        format!(" Main Cut / {first} // ")
    } else {
        format!(" Main Cut / {first} // {code} / ")
    };
    committed.tiers[0].name.clone_from(&legacy);

    candidate.name.clone_from(&fallback);
    let mut held = committed.clone();
    held.tiers.push(candidate.clone());
    name_like_its_code(&mut held, at);
    assert_eq!(held.tiers[at].name, fallback);
    assert_eq!(
        build(&committed).tier().expect("a planned tier").name,
        fallback
    );
    assert_eq!(committed.tiers[0].name, legacy);

    committed.tiers[0].name = "/".to_owned();
    let mut held = committed.clone();
    held.tiers.push(candidate);
    name_like_its_code(&mut held, at);
    assert_eq!(held.tiers[at].name, code);
    assert_eq!(build(&committed).tier().expect("a planned tier").name, code);
    assert_eq!(committed.tiers[0].name, "/");
}

fn landed_slice() -> ProvisionalSlice {
    let mut slice = build(&committed_design());
    slice.note_masts(vec![solved(0.7), solved(0.5)]);
    let map = slice.facet_map().unwrap();
    let mut geometry = frame_geometry();
    geometry.facet_centroids = Arc::new(vec![Some(Vec3::ZERO); map.facet_count()]);
    let (changed, ids) = slice
        .take_outline_update(Some((&geometry, drawn_as(&map))))
        .unwrap();
    assert!(changed && !ids.is_empty());
    assert!(slice.may_keep());
    slice
}

#[test]
fn nonfinite_angles_preserve_the_provisional_tier_its_solve_and_its_preview() {
    let mut slice = landed_slice();
    let angle = slice.tier().unwrap().angle_deg;
    assert!(angle.abs() > 0.0);
    let original = Arc::clone(&slice.design);
    for bad in [f64::NAN, -f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(slice.apply_step(Step::Angle(bad)).is_none());
        assert_eq!(slice.tier().unwrap().angle_deg.to_bits(), angle.to_bits());
        assert_eq!(slice.snapped.angle_deg.to_bits(), angle.to_bits());
        assert!(Arc::ptr_eq(&slice.design, &original));
        assert!(slice.may_keep());
    }
}

#[test]
fn the_provisional_angle_and_preview_obey_both_stops() {
    let mut slice = build(&committed_design());
    let sign = slice.tier().unwrap().angle_deg.signum();
    for (request, expected) in [(40.0, 40.0), (91.0, 90.0), (85.0, 85.0), (-3.0, 0.0)] {
        let wanted = request * sign;
        if slice.tier().unwrap().angle_deg.to_bits() != wanted.to_bits() {
            assert!(slice.apply_step(Step::Angle(wanted)).is_some());
        }
        let bits = (expected * sign).to_bits();
        assert_eq!(slice.tier().unwrap().angle_deg.to_bits(), bits);
        assert_eq!(slice.snapped.angle_deg.to_bits(), bits);
        assert!(slice.apply_step(Step::Angle(wanted)).is_none());
    }
}

fn assert_no_seed(slice: &ProvisionalSlice, committed: Option<&[SolvedTier]>) {
    let (seed, dirty) = slice.replan_chain(committed);
    assert!(seed.is_none() && dirty.is_empty());
}

fn assert_cleared(slice: &mut ProvisionalSlice) {
    assert!(!slice.may_keep());
    assert!(slice.masts.is_none());
    assert!(slice.facet_map().is_none());
    assert!(
        slice
            .gesture_inputs(0, POINTER_DEAD_ZONE_PX)
            .unwrap()
            .masts
            .is_none()
    );
    assert_eq!(slice.take_outline_update(None), Some((true, Vec::new())));
    assert_eq!(slice.take_outline_update(None), None);
    assert_no_seed(slice, None);
}

#[test]
fn an_invalid_frame_clears_the_previous_solve_outline_and_keep_decision() {
    let mut failed = solved(0.7);
    failed.strategy = SolveStrategy::Failed;
    for rows in [
        vec![failed, solved(0.5)],
        vec![solved(0.7), solved(f64::NAN)],
        vec![solved(f64::INFINITY), solved(0.5)],
        vec![solved(0.7)],
        vec![solved(0.7), solved(0.5), solved(0.2)],
    ] {
        let mut slice = landed_slice();
        slice.note_masts(rows);
        assert_cleared(&mut slice);
        slice.note_masts(vec![solved(0.7), solved(0.6)]);
        let (changed, ids) = slice.take_outline_update(None).unwrap();
        assert!(changed && !ids.is_empty());
        assert!(!slice.may_keep(), "no survival measurement yet");
    }
}

#[test]
fn a_replan_rejects_bad_cached_and_committed_masts_and_a_misplaced_slice() {
    let mut failed = solved(0.7);
    failed.strategy = SolveStrategy::Failed;
    for bad in [failed, solved(f64::NAN), solved(f64::NEG_INFINITY)] {
        let mut slice = build(&committed_design());
        assert_no_seed(&slice, Some(std::slice::from_ref(&bad)));
        slice.masts = Some(vec![bad, solved(0.5)]);
        assert_no_seed(&slice, None);
        assert!(slice.facet_map().is_none());
        assert!(
            slice
                .gesture_inputs(0, POINTER_DEAD_ZONE_PX)
                .unwrap()
                .masts
                .is_none()
        );
    }
    let mut slice = landed_slice();
    slice.masts = Some(vec![solved(0.7)]);
    assert_no_seed(&slice, None);
    assert!(!slice.may_keep());
    for wrong_index in [0, 2, usize::MAX] {
        slice.tier_index = wrong_index;
        assert!(slice.apply_step(Step::Mast(0.55)).is_none());
        assert!(!slice.rebuild_indices(false));
        assert!(slice.gesture_inputs(0, POINTER_DEAD_ZONE_PX).is_none());
        assert!(!slice.may_keep());
        assert_no_seed(&slice, Some(&[solved(0.7)]));
        assert!(slice.facet_map().is_none());
        slice.note_masts(vec![solved(0.7), solved(0.5)]);
        assert!(slice.masts.is_none());
        assert!(!slice.may_keep());
    }
}

#[test]
fn a_provisional_replan_never_uses_an_over_cap_solve_or_a_nonfinite_tail() {
    let design = over_the_plane_cap();
    let mut slice = build(&design);
    let committed = vec![solved(0.7); design.tiers.len()];
    let rows = vec![solved(0.7); slice.design.tiers.len()];
    assert_no_seed(&slice, Some(&committed));
    slice.note_masts(rows.clone());
    assert!(slice.masts.is_none());
    slice.masts = Some(rows);
    assert_no_seed(&slice, None);
    assert!(slice.facet_map().is_none());
    let mut slice = build(&committed_design());
    Arc::make_mut(&mut slice.design).tiers[slice.tier_index].constraint =
        MeetConstraint::ScaleReference(f64::NAN);
    assert_no_seed(&slice, Some(&[solved(0.7)]));
}

#[test]
fn editing_only_retains_a_replan_seed_and_escape_discards_even_that_seed() {
    let mut slice = landed_slice();
    let snapshot = slice.snapshot().unwrap();
    assert!(slice.apply_step(Step::Mast(0.4)).is_some());
    assert!(slice.apply_step(Step::Mast(0.3)).is_some());
    assert!(!slice.may_keep());
    assert!(slice.facet_map().is_none());
    assert!(
        slice
            .gesture_inputs(0, POINTER_DEAD_ZONE_PX)
            .unwrap()
            .masts
            .is_none()
    );
    let (seed, dirty) = slice.replan_chain(None);
    assert_eq!(seed.unwrap()[1].mast, 0.5);
    assert_eq!(dirty, std::collections::BTreeSet::from([1]));
    assert!(slice.restore(snapshot));
    assert_cleared(&mut slice);
}

#[test]
fn escape_restores_the_original_depth_metadata_after_multiple_ticks() {
    let session = brilliant_session();
    let corner = girdle_main_corner(&session);
    let mut slice = build(&session.design);
    let plain = slice.snapshot().unwrap();
    let at = slice.tier_index;
    for (has_target, has_pick) in [(true, false), (false, true), (true, true)] {
        let mut authored = plain.clone();
        let target = has_target.then_some(TierTarget::DepthMm(1.0));
        let pick = has_pick.then_some(corner.pick);
        authored.tier.constraint = if has_pick {
            named(&["Girdle", "Pavilion Main"])
        } else {
            MeetConstraint::ScaleReference(0.0)
        };
        authored.pick = pick;
        authored.target = target;
        assert!(slice.restore(authored));
        let before = slice
            .gesture_inputs(0, POINTER_DEAD_ZONE_PX)
            .unwrap()
            .restore
            .unwrap();
        let first = slice.apply_step(Step::Mast(0.0)).unwrap();
        assert_eq!(
            first.replaced,
            Some(target.map_or(DepthRule::Pick, DepthRule::Target))
        );
        assert_eq!(slice.apply_step(Step::Mast(0.7)).unwrap().replaced, None);
        slice.apply_step(Step::Teeth(1)).unwrap();
        assert_ne!(slice.snapped, before.snapped);
        assert_eq!(slice.design.tier_meet_pick(at), None);
        assert_eq!(slice.design.tier_target(at), None);
        assert!(slice.restore(before.clone()));
        assert_eq!(slice.tier(), Some(&before.tier));
        assert_eq!(slice.snapped, before.snapped);
        assert_eq!(slice.design.tier_target(at), target);
        assert_eq!(slice.design.tier_meet_pick(at), pick.as_ref());
        assert!(slice.restore(plain.clone()));
        assert_eq!(slice.design.tier_target(at), None);
        assert_eq!(slice.design.tier_meet_pick(at), None);
    }
}

#[test]
fn escape_refuses_a_snapshot_of_a_different_tier_without_touching_the_frame() {
    let mut slice = landed_slice();
    let mut snapshot = slice.snapshot().unwrap();
    snapshot.id = slice.design.tier_id_at(0).unwrap();
    snapshot.tier.constraint = MeetConstraint::MeetExisting;
    snapshot.target = Some(TierTarget::DepthMm(1.0));
    let before = slice.tier().unwrap().clone();
    assert!(!slice.restore(snapshot));
    assert_eq!(slice.tier(), Some(&before));
    assert_eq!(slice.design.tier_target(slice.tier_index), None);
    assert!(slice.may_keep());
    assert!(slice.facet_map().is_some());
    assert_eq!(slice.take_outline_update(None), None);
}

/// A fresh slice at exact tangency has no facet centroid yet, but its handles still sit
/// on the contact of its plane with the stone, so the depth handle its hint names exists.
/// The dragged line lies beside the stone (the removed side holds no stone), so the
/// tangency plane faces the camera.
#[test]
fn a_fresh_slice_at_tangency_gets_handles_on_its_contact_with_the_stone() {
    let mut line = slice_line();
    line.a = ScreenPoint::new(780.0, 500.0);
    line.b = ScreenPoint::new(780.0, 100.0);
    let mut slice = ProvisionalSlice::build(
        line,
        SliceSide::Right,
        corners(),
        &committed_design(),
        7,
        true,
    )
    .expect("a long line has a plane");
    slice.note_masts(vec![solved(0.7), solved(0.5)]);
    let map = slice.facet_map().expect("the masts describe the design");
    let mut geometry = frame_geometry();
    geometry.facet_centroids = Arc::new(vec![None; map.facet_count()]);
    let drawn = drawn_as(&map);
    slice
        .take_outline_update(Some((&geometry, drawn)))
        .expect("new masts");
    assert!(!slice.may_keep(), "the facet touches nothing yet");
    let target = slice
        .place(&geometry, drawn)
        .expect("a tangent plane still gets handles on its contact");
    assert!(target.provisional);
    assert_eq!(target.tier, slice.tier_index);
    let anchor = target.layout.anchor;
    assert!(
        (0.0..800.0).contains(&anchor.x) && (0.0..600.0).contains(&anchor.y),
        "anchor {anchor:?} is outside the frame"
    );
    let mast = match &slice.tier().expect("the provisional tier").constraint {
        MeetConstraint::ScaleReference(mast) => *mast,
        other => panic!("a fresh slice is pinned at its tangency mast, got {other:?}"),
    };
    let offset = f64::from(target.frame.normal.dot(target.frame.centroid)) - mast;
    assert!(
        offset.abs() < 1e-4,
        "the anchor is {offset} off the tangent plane"
    );
    assert!(
        !slice.may_keep(),
        "Keep still waits for a facet on the stone"
    );
}

/// A line drawn across the stone (the guide's "drag across its upper part") puts the
/// removed side over the stone: the tangency plane touches the stone's far outline and
/// faces away from the camera. Its handles still appear on that outline contact, so the
/// depth handle the hint names can be dragged in; the camera-facing check that hides a
/// hidden facet's handles must not hide these.
#[test]
fn a_fresh_slice_across_the_stone_gets_handles_on_its_far_outline_contact() {
    let mut line = slice_line();
    line.a = ScreenPoint::new(100.0, 300.0);
    line.b = ScreenPoint::new(700.0, 300.0);
    let mut slice = ProvisionalSlice::build(
        line,
        SliceSide::Right,
        corners(),
        &committed_design(),
        7,
        true,
    )
    .expect("a long line has a plane");
    slice.note_masts(vec![solved(0.7), solved(0.5)]);
    let map = slice.facet_map().expect("the masts describe the design");
    let mut geometry = frame_geometry();
    geometry.facet_centroids = Arc::new(vec![None; map.facet_count()]);
    let drawn = drawn_as(&map);
    slice
        .take_outline_update(Some((&geometry, drawn)))
        .expect("new masts");
    let target = slice
        .place(&geometry, drawn)
        .expect("a tangent plane across the stone still gets handles on its contact");
    assert!(target.provisional);
    assert_eq!(target.tier, slice.tier_index);
    let camera = camera_for_pose(geometry.camera).expect("the frame has a camera");
    assert!(
        target
            .frame
            .normal
            .dot(camera.origin - target.frame.centroid)
            < 0.0,
        "the removed side holds the stone, so the tangency plane faces away from the camera"
    );
    let anchor = target.layout.anchor;
    assert!(
        (0.0..800.0).contains(&anchor.x) && (0.0..600.0).contains(&anchor.y),
        "anchor {anchor:?} is outside the frame"
    );
    assert!(
        target.layout.usable(HandleKind::Depth),
        "the depth handle the hint names is offered"
    );
    let mast = match &slice.tier().expect("the provisional tier").constraint {
        MeetConstraint::ScaleReference(mast) => *mast,
        other => panic!("a fresh slice is pinned at its tangency mast, got {other:?}"),
    };
    let offset = f64::from(target.frame.normal.dot(target.frame.centroid)) - mast;
    assert!(
        offset.abs() < 1e-4,
        "the anchor is {offset} off the tangent plane"
    );
}

/// Flipping the same line keeps the cut depth dragged in: the tier lands on the other side
/// the same distance inside that side's tangency, and flipping back returns the original
/// mast. A fresh tier at its tangency simply takes the other side's tangency mast.
#[test]
fn flipping_the_line_keeps_the_cut_depth_dragged_in() {
    let design = committed_design();
    let mut right =
        ProvisionalSlice::build(slice_line(), SliceSide::Right, corners(), &design, 7, true)
            .expect("a long line has a plane");
    let tangent_right = right.tangent_mast;
    let mut fresh_left =
        ProvisionalSlice::build(slice_line(), SliceSide::Left, corners(), &design, 7, true)
            .expect("a long line has a plane");
    let tangent_left = fresh_left.tangent_mast;
    assert!(
        !fresh_left.carry_depth_from(&right),
        "a tier still at its tangency keeps the other side's tangency"
    );
    assert_eq!(
        flipped_mast(tangent_right, tangent_right, tangent_left).to_bits(),
        tangent_left.to_bits()
    );

    let cut_mast = tangent_right - 0.17;
    assert!(
        right.apply_step(Step::Mast(cut_mast)).is_some(),
        "the depth drag pins the provisional tier inward"
    );
    let mut left =
        ProvisionalSlice::build(slice_line(), SliceSide::Left, corners(), &design, 7, true)
            .expect("a long line has a plane");
    assert!(
        left.carry_depth_from(&right),
        "the flipped tier takes the dragged-in depth"
    );
    let expected = flipped_mast(cut_mast, tangent_right, tangent_left);
    assert!(
        expected < tangent_left,
        "the flipped cut reaches into the stone"
    );
    let mast_of = |slice: &ProvisionalSlice| match &slice.tier().expect("the tier").constraint {
        MeetConstraint::ScaleReference(mast) => *mast,
        other => panic!("a provisional tier is pinned by a scale reference, got {other:?}"),
    };
    assert!((mast_of(&left) - expected).abs() < 1e-12);
    let mut back =
        ProvisionalSlice::build(slice_line(), SliceSide::Right, corners(), &design, 7, true)
            .expect("a long line has a plane");
    assert!(back.carry_depth_from(&left), "flipping back moves the cut");
    let back_mast = mast_of(&back);
    assert!(
        (back_mast - cut_mast).abs() < 1e-12,
        "flipping twice returns the original mast, got {back_mast}"
    );
    assert_eq!(
        flipped_mast(0.0, 1.0, 0.5).to_bits(),
        0.0_f64.to_bits(),
        "a cut deeper than the other side reaches stops at the axis"
    );
}

#[test]
fn the_slice_tier_takes_a_free_code_and_avoids_concave_labels_and_reserved_fallbacks() {
    let preferred = "P2";
    let fallback = "P4";
    let base = committed_design();

    // Free-code control: the tier is named after its shown code and appends as that name.
    let plan = plan_slice(&slice_line(), SliceSide::Right, &corners(), &base, true)
        .expect("a usable plan");
    assert_eq!(plan.tier.name, preferred);
    let before = base.clone();
    let (free, at) = with_provisional_tier(&base, plan.tier).expect("the free code appends");
    assert_eq!(free.tiers[at].name, preferred);
    assert_eq!(free.tier_codes().flat[at].code, preferred);
    assert_eq!(free.tier_ids, [TierId(0), TierId(1)]);
    assert_eq!(free.next_tier_id, 2);
    assert_eq!(base, before, "the committed design is unchanged");

    for (by_meet, imported) in [(false, false), (true, false), (true, true)] {
        let mut design = base.clone();
        if by_meet {
            let rule = MeetConstraint::MeetNamed(vec!["P3".into()]);
            if imported {
                design.tiers[0].imported_meet = Some(rule);
            } else {
                design.tiers[0].constraint = rule;
            }
        } else {
            design.tiers[0].name = "P1/P3".into();
        }
        let mut concave = Design::concave_fixture()
            .concave_tiers
            .into_iter()
            .next()
            .expect("the fixture has a concave tier");
        concave.name = preferred.into();
        design
            .apply_edit(Edit::AddConcaveTier {
                index: 0,
                tier: concave,
            })
            .expect("the concave tier adds");
        let before = design.clone();
        let before_inputs = design.meet_tier_inputs();
        let before_resolver = MeetNameResolver::new(&before_inputs);
        let targets_before: Vec<_> = ["P1", "P3"]
            .into_iter()
            .map(|token| before_resolver.resolve_token(token))
            .collect();

        assert_eq!(targets_before[0], TokenResolution::Tiers(vec![0]));
        if by_meet {
            assert_eq!(targets_before[1], TokenResolution::Unresolved);
        } else {
            assert_eq!(targets_before[1], TokenResolution::Tiers(vec![0]));
        }

        let plan = plan_slice(&slice_line(), SliceSide::Right, &corners(), &design, true)
            .expect("the slice is still usable");
        assert_eq!(plan.tier.name, fallback, "by_meet {by_meet}");
        assert_eq!(design, before, "the committed design is unchanged");
        let (provisional, index) =
            with_provisional_tier(&design, plan.tier.clone()).expect("the named tier appends");
        assert_eq!(index, design.tiers.len());
        assert_eq!(provisional.tiers[index], plan.tier);
        assert_eq!(
            provisional.tier_id_at(index),
            Some(design.peek_next_tier_id())
        );
        assert_eq!(provisional.next_tier_id, design.peek_next_tier_id().0 + 1);
        let after_inputs = provisional.meet_tier_inputs();
        let after_resolver = MeetNameResolver::new(&after_inputs);
        let targets_after: Vec<_> = ["P1", "P3"]
            .into_iter()
            .map(|token| after_resolver.resolve_token(token))
            .collect();
        assert_eq!(targets_after, targets_before, "by_meet {by_meet}");

        let slice =
            ProvisionalSlice::build(slice_line(), SliceSide::Right, corners(), &design, 7, true)
                .expect("a usable provisional slice");
        assert_eq!(slice.tier().expect("the provisional tier").name, fallback);
        assert_eq!(slice.design.tiers[index].name, fallback);
        assert_eq!(
            slice.design.tier_id_at(index),
            Some(design.peek_next_tier_id())
        );
        assert_eq!(design, before, "the committed design is unchanged");
    }
}

#[test]
fn the_slice_appends_at_the_last_tier_identity_and_refuses_the_next() {
    let line = slice_line();
    let corner = corners();
    let base_plan = plan_slice(
        &line,
        SliceSide::Right,
        corner.as_slice(),
        &committed_design(),
        true,
    )
    .expect("a usable plan");

    let mut complete = committed_design();
    complete.ensure_tier_ids();
    complete.next_tier_id = u64::MAX - 1;
    let before = complete.clone();
    let plan = plan_slice(&line, SliceSide::Right, corner.as_slice(), &complete, true)
        .expect("the last identity remains");
    let (provisional, index) =
        with_provisional_tier(&complete, plan.tier).expect("the last identity appends");
    assert_eq!(index, complete.tiers.len());
    assert_eq!(provisional.tier_id_at(index), Some(TierId(u64::MAX - 1)));
    assert_eq!(provisional.next_tier_id, u64::MAX);
    let slice = ProvisionalSlice::build(line, SliceSide::Right, corner.clone(), &complete, 7, true)
        .expect("a provisional slice at the last identity");
    assert_eq!(slice.design.tier_id_at(index), Some(TierId(u64::MAX - 1)));
    assert_eq!(complete, before);

    let mut exhausted = complete.clone();
    exhausted.next_tier_id = u64::MAX;
    let before = exhausted.clone();
    assert!(plan_slice(&line, SliceSide::Right, corner.as_slice(), &exhausted, true).is_none());
    assert!(
        ProvisionalSlice::build(line, SliceSide::Right, corner.clone(), &exhausted, 7, true)
            .is_none()
    );
    assert!(with_provisional_tier(&exhausted, base_plan.tier.clone()).is_none());
    assert_eq!(exhausted, before);
    let mut renamed = base_plan.tier.clone();
    renamed.name = "Zzz".to_owned();
    let mut probe = exhausted.clone();
    probe.tiers.push(renamed);
    let at = probe.tiers.len() - 1;
    name_like_its_code(&mut probe, at);
    assert_eq!(probe.tiers[at].name, base_plan.tier.name);
    assert_eq!(probe.tiers.len(), exhausted.tiers.len() + 1);
    assert_eq!(exhausted, before);

    let mut missing = committed_design();
    missing.next_tier_id = u64::MAX - 1;
    let before = missing.clone();
    assert!(plan_slice(&line, SliceSide::Right, corner.as_slice(), &missing, true).is_none());
    assert!(
        ProvisionalSlice::build(line, SliceSide::Right, corner.clone(), &missing, 7, true)
            .is_none()
    );
    assert!(with_provisional_tier(&missing, base_plan.tier).is_none());
    assert_eq!(missing, before);

    let mut missing = committed_design();
    missing.next_tier_id = u64::MAX - 2;
    let plan = plan_slice(&line, SliceSide::Right, corner.as_slice(), &missing, true)
        .expect("two identities remain");
    let (provisional, index) =
        with_provisional_tier(&missing, plan.tier).expect("the missing id and the tier fit");
    assert_eq!(
        provisional.tier_ids,
        [TierId(u64::MAX - 2), TierId(u64::MAX - 1)]
    );
    assert_eq!(provisional.tier_id_at(index), Some(TierId(u64::MAX - 1)));
    assert_eq!(provisional.next_tier_id, u64::MAX);
    assert_eq!(missing.next_tier_id, u64::MAX - 2);
}

#[test]
fn an_authored_provisional_tier_is_refused_instead_of_renamed_when_it_would_capture_a_meet() {
    let mut design = committed_design();
    design.tiers[0].constraint = MeetConstraint::MeetNamed(vec!["Future".to_owned()]);
    let before = design.clone();
    let before_inputs = design.meet_tier_inputs();
    let future_before = MeetNameResolver::new(&before_inputs).resolve_token("Future");
    assert_eq!(future_before, TokenResolution::Unresolved);

    let capture = tier("Future", -35.0, &[0.0], MeetConstraint::ScaleReference(0.5));
    assert!(with_provisional_tier(&design, capture).is_none());
    assert_eq!(design, before, "a refused tier leaves the design unchanged");

    let authored = tier("P4", -35.0, &[0.0], MeetConstraint::ScaleReference(0.5));
    let (provisional, index) =
        with_provisional_tier(&design, authored.clone()).expect("the authored tier appends");
    assert_eq!(
        provisional.tiers[index], authored,
        "the authored tier keeps its name"
    );
    let after_inputs = provisional.meet_tier_inputs();
    assert_eq!(
        MeetNameResolver::new(&after_inputs).resolve_token("Future"),
        future_before
    );

    let slice = build(&design);
    assert_ne!(slice.tier().expect("the provisional tier").name, "Future");
    let slice_inputs = slice.design.meet_tier_inputs();
    assert_eq!(
        MeetNameResolver::new(&slice_inputs).resolve_token("Future"),
        future_before
    );
}

#[test]
fn a_horizontal_slice_fallback_keeps_the_table_and_culet_names() {
    for (angle, code, alias, fallback) in [
        (0.0_f64, "T", "P1 / T / Table /", "Table2"),
        (-0.0_f64, "Culet", "P1 / Culet /", "Culet2"),
    ] {
        let mut design = committed_design();
        let mut held = design.clone();
        held.tiers.push(tier(
            "Table",
            angle,
            &[0.0],
            MeetConstraint::ScaleReference(0.5),
        ));
        let at = held.tiers.len() - 1;
        name_like_its_code(&mut held, at);
        assert_eq!(held.tiers[at].name, code, "the shown code is free");
        design.tiers[0].name = alias.to_owned();
        let mut held = design.clone();
        held.tiers.push(tier(
            "Table",
            angle,
            &[0.0],
            MeetConstraint::ScaleReference(0.5),
        ));
        let at = held.tiers.len() - 1;
        name_like_its_code(&mut held, at);
        assert_eq!(held.tiers[at].name, fallback);
        assert_eq!(design.tiers[0].name, alias);
    }
}

#[test]
fn the_first_provisional_replan_chains_from_the_committed_masts() {
    let committed = committed_design();
    let mut slice = build(&committed);
    let committed_masts = [solved(0.7)];
    // Nothing known: a full solve.
    let (last, dirty) = slice.replan_chain(None);
    assert!(last.is_none() && dirty.is_empty());
    // The committed masts plus the pinned mast of the new tier, as the one constructor
    // of a given entry builds it.
    let (last, dirty) = slice.replan_chain(Some(&committed_masts));
    let last = last.expect("chains");
    assert_eq!(last.len(), 2);
    assert_eq!(last[0].mast, 0.7);
    let Some(MeetConstraint::ScaleReference(pinned)) = slice.tier().map(|t| &t.constraint) else {
        panic!("a fresh slice is pinned by a scale reference");
    };
    let expected = SolvedTier::given(*pinned);
    assert_eq!(last[1].mast.to_bits(), expected.mast.to_bits());
    assert_eq!(last[1].strategy, expected.strategy);
    assert_eq!(last[1].detail, expected.detail);
    assert_eq!(dirty, std::collections::BTreeSet::from([1]));
    // A negative pinned mast chains as its magnitude, like the solver's own anchors.
    Arc::make_mut(&mut slice.design).tiers[1].constraint = MeetConstraint::ScaleReference(-0.4);
    let (last, dirty) = slice.replan_chain(Some(&committed_masts));
    let last = last.expect("a finite negative pin chains");
    let expected = SolvedTier::given(0.4);
    assert_eq!(last[1].mast.to_bits(), 0.4_f64.to_bits());
    assert_eq!(last[1].strategy, expected.strategy);
    assert_eq!(last[1].detail, expected.detail);
    assert_eq!(dirty, std::collections::BTreeSet::from([1]));
    // Committed masts of another length do not align.
    let (last, _) = slice.replan_chain(Some(&[solved(0.7), solved(0.7)]));
    assert!(last.is_none());
    // Once the session holds a landed frame's masts, they win.
    slice.note_masts(vec![solved(0.7), solved(0.55)]);
    let (last, dirty) = slice.replan_chain(None);
    assert_eq!(last.expect("own masts")[1].mast, 0.55);
    assert_eq!(dirty, std::collections::BTreeSet::from([1]));
}
