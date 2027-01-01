//! Compatibility and refusal cases for rollout and holdout provenance.

use super::*;
use crate::{
    runner::{EpisodeSummary, Optics, slot_tests},
    stats::HoldoutLineage,
};

#[test]
fn current_recovery_requires_each_slots_phase_and_the_current_scheduler_marker() {
    let mut runner =
        TrainingRunner::new(slot_tests::cpu_config(), slot_tests::isolated_split()).unwrap();
    let directory = tempfile::tempdir().unwrap();
    runner.save_recovery(directory.path()).unwrap();
    let file = directory.path().join("runner-state.mpk");
    let mut state: RunnerState = read_state(&file).unwrap();
    state.label_phases.pop();
    write_state(&file, &state).unwrap();
    let mut fresh =
        TrainingRunner::new_for_recovery(runner.cfg.clone(), runner.split.clone()).unwrap();
    let error = fresh
        .restore_recovery(directory.path())
        .unwrap_err()
        .to_string();
    assert!(error.contains("invalid recovery teacher phases"), "{error}");
    assert!(fresh.slots.is_empty());

    state.rollout_scheduler_revision = 2;
    state.label_phase = Some(0);
    state.label_phases.clear();
    write_state(&file, &state).unwrap();
    let error = fresh
        .restore_recovery(directory.path())
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("unsupported rollout scheduler revision"),
        "{error}"
    );
    assert!(fresh.slots.is_empty());
}

#[test]
fn a_legacy_scored_training_episode_on_a_holdout_keeps_exposure_provenance() {
    let mut runner =
        TrainingRunner::new(slot_tests::cpu_config(), slot_tests::isolated_split()).unwrap();
    let directory = tempfile::tempdir().unwrap();
    runner.save_recovery(directory.path()).unwrap();
    let file = directory.path().join("runner-state.mpk");
    let mut state: RunnerState = read_state(&file).unwrap();
    state.version = SEMANTIC_VERSION;
    state.rollout_scheduler_revision = 2;
    state.label_phase = Some(0);
    state.label_phases.clear();
    state.holdout_lineage = HoldoutLineage::Unverified;
    state.stats.best = Some(EpisodeSummary {
        entry: runner.split.val[0],
        base_score: 10.0,
        final_score: 9.0,
        optics: Optics::default(),
    });
    write_state(&file, &state).unwrap();

    let mut restored =
        TrainingRunner::new_for_recovery(runner.cfg.clone(), runner.split.clone()).unwrap();
    restored.restore_recovery(directory.path()).unwrap();
    assert_eq!(restored.holdout_lineage, HoldoutLineage::Exposed);
    assert_eq!(
        restored.stats.best.as_ref().unwrap().entry,
        runner.split.val[0]
    );
    assert!(restored.legacy_evaluation_counts);
    restored.reset().unwrap();
    assert_eq!(restored.holdout_lineage, HoldoutLineage::Exposed);
    assert!(restored.holdout_exclusion_reason().is_some());
}

/// P1-06 (subtask d235911e66e1d855): a genuine single-design legacy snapshot recorded position
/// zero; restoring maps it to the verified training focus instead of rejecting or keeping the
/// stale zero position.
#[test]
fn legacy_single_stone_snapshot_maps_zero_to_focus() {
    let mut cfg = slot_tests::cpu_config();
    cfg.corpus_mode = false;
    let mut runner = TrainingRunner::new(cfg, slot_tests::isolated_split()).unwrap();
    assert_eq!(runner.training_focus(), 0);
    assert_eq!(runner.select_record(3).unwrap(), 1);
    assert_eq!(runner.training_focus(), 1);
    let directory = tempfile::tempdir().unwrap();
    runner.save_recovery(directory.path()).unwrap();
    let file = directory.path().join("runner-state.mpk");
    let mut state: RunnerState = read_state(&file).unwrap();
    state.version = SEMANTIC_VERSION;
    state.rollout_scheduler_revision = 2;
    state.label_phase = Some(0);
    state.label_phases.clear();
    for slot in &mut state.slots {
        slot.pos = 0;
        slot.entry = 1;
        slot.scheduled_pos = Some(0);
    }
    write_state(&file, &state).unwrap();

    let mut restored =
        TrainingRunner::new_for_recovery(runner.cfg.clone(), runner.split.clone()).unwrap();
    restored.restore_recovery(directory.path()).unwrap();
    assert_eq!(restored.training_focus(), 1);
    assert!(!restored.slots.is_empty());
    for slot in &restored.slots {
        assert_eq!(slot.entry, 1);
        assert_eq!(
            slot.position,
            EpisodePosition {
                scheduled: 1,
                selected: 1
            }
        );
    }
}
