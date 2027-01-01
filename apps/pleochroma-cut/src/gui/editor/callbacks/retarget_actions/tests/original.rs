//! The "Original" held by a Retarget Apply: its label, its holder and where its masts come
//! from.

use super::super::{apply::original_solve_for_snapshot, snapshot};
use super::{closed_bipyramid, diamond_design};
use crate::gui::window_local;
use pleochroma::geometry::meet_solver::{MeetConstraint, SolvedTier};
use pleochroma_editor::{
    retarget::{
        check::AnalysisResult,
        validity::{InvalidReason, analyze},
    },
    snapshot::{DesignSnapshot, SnapshotOrigin},
};

#[test]
fn the_original_of_a_retarget_is_labelled_and_held_apart_from_the_baseline() {
    let label = snapshot::original_snapshot_label("Sapphire");
    assert_eq!(label, "Before retarget to Sapphire");

    // A Baseline with the very words a cutter could type.
    snapshot::install_baseline(DesignSnapshot {
        design: diamond_design(),
        solved: None,
        label: "Before retarget to Sapphire".into(),
        origin: SnapshotOrigin::Taken,
    });
    snapshot::hold_original_before_retarget(closed_bipyramid(), None, &label);
    assert_eq!(
        snapshot::original_for_compare(),
        Some((closed_bipyramid(), label.clone()))
    );
    assert_eq!(
        snapshot::snapshot_for_compare(),
        Some((diamond_design(), label))
    );

    window_local::release_all();
    assert_eq!(snapshot::original_for_compare(), None);
    assert_eq!(snapshot::snapshot_for_compare(), None);
}

/// The masts as bits, so that a comparison is exact.
fn mast_bits(solved: &[SolvedTier]) -> Vec<u64> {
    solved.iter().map(|tier| tier.mast.to_bits()).collect()
}

#[test]
fn the_masts_of_the_original_come_only_from_an_analysis_of_that_design() {
    let design = closed_bipyramid();
    let analysis: AnalysisResult = analyze(&design, true);
    let expected = mast_bits(&analysis.as_ref().expect("the bipyramid closes").solved);

    let mut changed = design.clone();
    let depth = changed
        .tiers
        .iter_mut()
        .find_map(|tier| match &mut tier.constraint {
            MeetConstraint::ScaleReference(depth) => Some(depth),
            _ => None,
        })
        .expect("the bipyramid has typed depths");
    *depth += 0.05;

    let taken = original_solve_for_snapshot(Some(&analysis), &design).expect("its own analysis");
    assert_eq!(mast_bits(&taken), expected);
    // The same tier count, but another design.
    assert!(original_solve_for_snapshot(Some(&analysis), &changed).is_none());
    assert!(original_solve_for_snapshot(None, &design).is_none());
    let failed: AnalysisResult = Err(InvalidReason::NotClosed);
    assert!(original_solve_for_snapshot(Some(&failed), &design).is_none());
}

/// Without an analysis the original has no masts, and the worker that fills them says when it
/// is refused; the next start delivers.
#[test]
fn a_refused_original_solve_is_an_error_and_the_next_one_delivers() {
    let design = pleochroma_cut_core::Design::concave_fixture();
    assert!(original_solve_for_snapshot(None, &design).is_none());

    let (tx, rx) = std::sync::mpsc::channel();
    let deliver =
        |tx: std::sync::mpsc::Sender<_>| move |solved| tx.send(solved).expect("the test listens");
    let fault = crate::harness_support::refuse_next_thread("retarget-original");
    let refused = snapshot::start_original_solve(design.clone(), deliver(tx.clone()));
    assert!(refused.is_err());
    assert!(fault.reached());
    assert!(rx.try_recv().is_err(), "a refused worker delivers nothing");

    snapshot::start_original_solve(design, deliver(tx)).expect("the worker starts");
    rx.recv().expect("the worker delivers");
}
