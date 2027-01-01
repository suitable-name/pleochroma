//! The buffers a refinement sweep refills for every tier are the same
//! allocations from the first tier to the last.

use super::*;
use crate::geometry::meet_solver::candidates::enumerate_candidate_vertices_cancellable;

/// The box of the solver tests (girdle, table and culet anchors) plus six meet tiers whose
/// index counts differ, so the usable candidate sets differ in size between tiers.
fn six_meet_tiers() -> Vec<MeetTierInput> {
    let tier = |angle_deg: f64, indices: Vec<f64>, constraint: MeetConstraint| MeetTierInput {
        angle_deg,
        indices,
        constraint,
        names: vec![],
        pick: None,
    };
    let meet = MeetConstraint::MeetExisting;
    vec![
        tier(
            90.0,
            vec![0.0, 1.0, 2.0, 3.0],
            MeetConstraint::ScaleReference(1.0),
        ),
        tier(0.0, vec![], MeetConstraint::ScaleReference(0.6)),
        tier(-0.0, vec![], MeetConstraint::ScaleReference(0.6)),
        tier(30.0, vec![0.5], meet.clone()),
        tier(40.0, vec![0.5, 1.5], meet.clone()),
        tier(50.0, vec![0.0, 1.0, 2.0, 3.0], meet.clone()),
        tier(60.0, vec![0.5], meet.clone()),
        tier(70.0, vec![0.5, 1.5], meet.clone()),
        tier(45.0, vec![0.0, 1.0, 2.0, 3.0], meet),
    ]
}

/// A context's run after phases 1 and 2, ready for a refinement sweep.
fn run_before_refinement(ctx: &SolveContext<'_>, control: &SolveControl<'_>) -> Run {
    let overrides = BTreeMap::new();
    let mut run = ctx.start_run(&BTreeMap::new());
    ctx.constructive_phase(&mut run, &overrides, control)
        .expect("not cancelled");
    ctx.estimate_phase(&mut run, control)
        .expect("not cancelled");
    run
}

/// `usable`, `run.vals` and `run.positive` keep their pointer and capacity over every tier of
/// a sweep and over a second pass of the tiers, and the sweep through `refine_all_tiers`
/// leaves them alone too; the masts are those of a plain `refine_sweep`.
#[test]
fn a_refine_sweep_fills_the_same_three_buffers_for_every_tier() {
    let tiers = six_meet_tiers();
    let control = SolveControl::default();
    let overrides = BTreeMap::new();
    let ctx = SolveContext::new(4, &tiers);
    let mut run = run_before_refinement(&ctx, &control);

    let planes = ctx.sweep_planes(&run.res.mast);
    let cands = enumerate_candidate_vertices_cancellable(&planes, 6, None).expect("not cancelled");
    let mut new_mast = run.res.mast.clone();
    let mut usable = SolveContext::usable_buffer(&cands);
    assert!(usable.capacity() >= cands.len());
    assert!(usable.is_empty());
    let (usable_ptr, usable_cap) = (usable.as_ptr(), usable.capacity());

    // First pass over every non-anchor tier.
    let mut filled = 0;
    let mut lengths = std::collections::BTreeSet::new();
    for i in (0..tiers.len()).filter(|&i| !ctx.is_anchor[i]) {
        ctx.refine_tier(i, &cands, &mut run, &mut new_mast, &mut usable, &overrides);
        assert_eq!(usable.as_ptr(), usable_ptr, "tier {i}");
        assert_eq!(usable.capacity(), usable_cap, "tier {i}");
        if !usable.is_empty() {
            filled += 1;
            lengths.insert(usable.len());
        }
    }
    assert!(filled >= 4, "the buffer is the one being filled: {filled}");
    assert!(lengths.len() >= 2, "the usable sets differ: {lengths:?}");
    let after_first_pass = new_mast.clone();

    // A second pass: the next tiers of a longer sweep.
    let vals = (run.vals.as_ptr(), run.vals.capacity());
    let positive = (run.positive.as_ptr(), run.positive.capacity());
    for i in (0..tiers.len()).filter(|&i| !ctx.is_anchor[i]) {
        ctx.refine_tier(i, &cands, &mut run, &mut new_mast, &mut usable, &overrides);
        assert_eq!((run.vals.as_ptr(), run.vals.capacity()), vals, "tier {i}");
        assert_eq!(
            (run.positive.as_ptr(), run.positive.capacity()),
            positive,
            "tier {i}"
        );
        assert_eq!(usable.as_ptr(), usable_ptr, "tier {i}");
        assert_eq!(usable.capacity(), usable_cap, "tier {i}");
    }

    // The loop production runs.
    ctx.refine_all_tiers(
        &cands,
        &mut run,
        &mut new_mast,
        &mut usable,
        &overrides,
        &control,
    )
    .expect("not cancelled");
    assert_eq!(usable.as_ptr(), usable_ptr);
    assert_eq!(usable.capacity(), usable_cap);
    assert_eq!((run.vals.as_ptr(), run.vals.capacity()), vals);
    assert_eq!((run.positive.as_ptr(), run.positive.capacity()), positive);

    // Same masts, bit for bit, as a plain sweep on an identical run.
    let mut plain = run_before_refinement(&ctx, &control);
    ctx.refine_sweep(&mut plain, &overrides, &control)
        .expect("not cancelled");
    let want: Vec<u64> = plain.res.mast.iter().map(|m| m.to_bits()).collect();
    let got: Vec<u64> = after_first_pass.iter().map(|m| m.to_bits()).collect();
    assert_eq!(got, want);
}
