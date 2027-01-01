//! Recovery must retain the optimizer trajectory, replay masks and lagged rollout policy.

use super::*;
use crate::{
    runner::{Algorithm, IterationReport, RunConfig, slot_tests, tests::fixture_runner_with},
    stats::HoldoutLineage,
};
use pleochroma_ai::model::TrainingMode;

fn small_run(algo: Algorithm) -> TrainingRunner {
    fixture_runner_with(|cfg| {
        cfg.algo = algo;
        cfg.workers = 1;
        cfg.rollout_size = 2;
        cfg.label_every = 1;
        cfg.imitation.mini_batch_size = 2;
        cfg.imitation.updates_per_round = 1;
        cfg.ppo.mini_batch_size = 2;
        cfg.ppo.epochs_per_batch = 1;
    })
}

fn round(runner: &mut TrainingRunner) -> IterationReport {
    runner
        .iterate(&mut || true)
        .expect("round succeeds")
        .expect("round completes")
}

/// Iteration, PPO loss bits and imitation step count and loss bits of an installed update.
type UpdateFigures = (usize, [u32; 4], Option<(usize, u32)>);

/// The timing-free part of an installed update: which iteration it trained and its losses.
fn update_figures(runner: &TrainingRunner) -> Option<UpdateFigures> {
    runner.installed_update.as_ref().map(|update| {
        let train = &update.train;
        (
            update.iteration,
            [
                train.policy_loss.to_bits(),
                train.value_loss.to_bits(),
                train.entropy.to_bits(),
                train.grad_norm.to_bits(),
            ],
            update
                .imitation
                .map(|metrics| (metrics.updates, metrics.loss.to_bits())),
        )
    })
}

fn assert_same_learning_state(a: &TrainingRunner, b: &TrainingRunner) {
    assert_eq!(a.net, b.net);
    assert_eq!(a.rng, b.rng);
    assert_eq!(a.label_phases, b.label_phases);
    assert_eq!(a.stats.iteration, b.stats.iteration);
    assert_eq!(a.stats.total_steps, b.stats.total_steps);
    assert_eq!(a.stats.episodes, b.stats.episodes);
    assert_eq!(a.stats.diagnostics, b.stats.diagnostics);
    assert_eq!(
        rmp_serde::to_vec(&a.normalizer).unwrap(),
        rmp_serde::to_vec(&b.normalizer).unwrap()
    );
    assert_eq!(
        rmp_serde::to_vec(&a.aggregate).unwrap(),
        rmp_serde::to_vec(&b.aggregate).unwrap()
    );
    assert_eq!(
        a.rollout_model.export_to_set_attention().unwrap(),
        b.rollout_model.export_to_set_attention().unwrap()
    );
    for (left, right) in a.slots.iter().zip(&b.slots) {
        assert_eq!(left.position, right.position);
        assert_eq!(left.entry, right.entry);
        assert_eq!(left.obs, right.obs);
        assert_eq!(left.rejected_steps, right.rejected_steps);
        assert_eq!(left.seed, right.seed);
        assert_eq!(left.env.current_design(), right.env.current_design());
        let cached = |slot: &Slot| {
            rmp_serde::to_vec(
                &slot
                    .label_cache
                    .snapshot(slot.env.current_design())
                    .unwrap(),
            )
            .unwrap()
        };
        assert_eq!(cached(left), cached(right));
    }
}

#[test]
fn recovery_restores_the_scheduled_position_independently_of_the_built_design() {
    let mut run = fixture_runner_with(|cfg| cfg.workers = 2);
    run.split = crate::runner::tests::corpus_with_failed_start();
    run.rebuild_slots().unwrap();
    let original = &run.slots[0];
    for (saved, expected_start) in [
        (Some(0), Some(2)),
        (None, Some(2)),
        (Some(2), Some(4)),
        (Some(1), None),
        (Some(usize::MAX), None),
    ] {
        let mut state = SlotState::capture(original).unwrap();
        assert_eq!(state.scheduled_pos, Some(0));
        assert_eq!(state.pos, 1);
        state.scheduled_pos = saved;
        let encoded = rmp_serde::to_vec_named(&state).unwrap();
        let restored = rmp_serde::from_slice::<SlotState>(&encoded)
            .unwrap()
            .restore(&run.cfg, &run.split, 0, None);
        if let Some(expected_start) = expected_start {
            let restored = restored.unwrap();
            assert_eq!(restored.entry, 1);
            assert_eq!(restored.position.next_start(&run.cfg), expected_start);
            assert_eq!(restored.obs, original.obs);
        } else {
            assert!(restored.is_err());
        }
    }
}

#[test]
fn legacy_worker_cycles_handle_wrap_and_nondivisible_corpora() {
    assert_eq!(legacy_scheduled_pos(0, 26, 27, 2322), 2321);
    assert_eq!(legacy_scheduled_pos(5, 1, 6, 8), 5);
    assert_eq!(legacy_scheduled_pos(4, 1, 6, 8), 3);
    assert_eq!(legacy_scheduled_pos(3, 11, 12, 4), 3);
    assert_eq!(legacy_scheduled_pos(6, 3, 4, 7), 6);
}

fn recovery_continues_algorithm(algo: Algorithm) {
    // The control never saves, so a save that perturbs the trajectory shows up as a difference.
    let mut uninterrupted = small_run(algo);
    let mut saved = small_run(algo);
    round(&mut uninterrupted);
    round(&mut saved);
    let directory = tempfile::tempdir().unwrap();
    saved.save_recovery(directory.path()).unwrap();
    let mut restored =
        TrainingRunner::new_for_recovery(saved.cfg.clone(), saved.split.clone()).unwrap();
    assert!(restored.iterate(&mut || true).is_err());
    restored.restore_recovery(directory.path()).unwrap();
    assert_same_learning_state(&saved, &restored);
    assert_eq!(update_figures(&restored), update_figures(&saved));
    assert_eq!(
        restored.stats.update_of_iteration,
        saved.stats.update_of_iteration
    );
    assert_eq!(
        restored.updater.update_count().unwrap(),
        saved.updater.update_count().unwrap()
    );
    for _ in 0..2 {
        let control = round(&mut uninterrupted);
        let resumed = round(&mut restored);
        assert_eq!(resumed.update_of_iteration, control.update_of_iteration);
        assert_eq!(resumed.steps, control.steps);
        uninterrupted.sync_update().unwrap();
        restored.sync_update().unwrap();
        assert_same_learning_state(&uninterrupted, &restored);
        assert_eq!(update_figures(&restored), update_figures(&uninterrupted));
        assert_eq!(
            restored.stats.update_of_iteration,
            uninterrupted.stats.update_of_iteration
        );
        assert_eq!(
            restored.updater.update_count().unwrap(),
            uninterrupted.updater.update_count().unwrap()
        );
    }
}

#[test]
fn imitation_recovery_keeps_replay_adam_rng_and_policy_lag() {
    recovery_continues_algorithm(Algorithm::Imitation);
}

#[cfg(feature = "cuda")]
#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn restored_slots_prepare_accelerators_before_reporting_completion() {
    let runner = fixture_runner_with(|cfg| cfg.workers = 2);
    let states = runner
        .slots
        .iter()
        .map(|slot| SlotState::capture(slot).unwrap())
        .collect::<Vec<_>>();
    let expected = states
        .iter()
        .map(|state| rmp_serde::to_vec(state).unwrap())
        .collect::<Vec<_>>();
    let execution = EnvExecution::new_cuda(0).expect("CUDA execution service");
    let progress = TrainingProgress::default();
    progress.begin(1, 0);
    let restored = restore_slots(
        states,
        &runner.cfg,
        &runner.split,
        Some(&execution),
        &progress,
    )
    .expect("restored slots with accelerators");
    execution
        .check()
        .expect("accelerator preparation succeeded");

    let actual = restored
        .iter()
        .map(|slot| rmp_serde::to_vec(&SlotState::capture(slot).unwrap()).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        actual, expected,
        "attachment preserves saved slot state and order"
    );
    let environment = execution.snapshot();
    assert_eq!(
        environment.geometry.prepared_networks,
        restored.len() as u64
    );
    assert_eq!(
        environment.cuda_optical_requests, 0,
        "saved optics are reused"
    );
    let completed = progress.snapshot();
    assert_eq!(completed.completed_tasks, restored.len());
    assert_eq!(completed.total_tasks, restored.len());
    assert!(completed.oldest_active_task.is_none());
    assert!(
        completed
            .last_task_detail
            .as_deref()
            .is_some_and(|detail| detail.ends_with("(accelerator preparation)"))
    );
}

#[test]
fn old_rollout_scheduler_revision_migrates_without_discarding_exact_replay() {
    let mut first = small_run(Algorithm::Imitation);
    round(&mut first);
    let directory = tempfile::tempdir().unwrap();
    first.save_recovery(directory.path()).unwrap();
    let path = directory.path().join("runner-state.mpk");
    let mut state: RunnerState = read_state(&path).unwrap();
    state.version = SEMANTIC_VERSION;
    state.rollout_scheduler_revision = 2;
    state.label_phase = Some(7);
    state.label_phases.clear();
    write_state(&path, &state).unwrap();

    let mut restored =
        TrainingRunner::new_for_recovery(first.cfg.clone(), first.split.clone()).unwrap();
    restored.restore_recovery(directory.path()).unwrap();
    assert_eq!(
        rmp_serde::to_vec(&restored.aggregate).unwrap(),
        rmp_serde::to_vec(&first.aggregate).unwrap()
    );
    assert_eq!(restored.rng, first.rng);
    let phases: Vec<_> = (0..restored.slots.len())
        .map(|slot| super::super::teacher::slot_phase(restored.cfg.label_every, 7, slot))
        .collect();
    assert_eq!(restored.label_phases, phases);
    assert!(restored.warnings.iter().any(|warning| {
        warning.contains("Historical teacher cadence")
            && warning.contains("Earlier attempts cannot be reconstructed")
    }));
}

/// P1-01 (subtask 7781057e477dbcbe): a version 1 trainer snapshot with a positive step count
/// and a nonzero configured Adam decay has ambiguous history; restoring it must report that,
/// while the same history with zero decay is not ambiguous.
#[test]
fn ambiguous_decay_history_is_reported_on_restore() {
    for (weight_decay, reported) in [(0.1_f32, true), (0.0_f32, false)] {
        let mut first = fixture_runner_with(|cfg| {
            cfg.algo = Algorithm::Ppo;
            cfg.workers = 1;
            cfg.rollout_size = 2;
            cfg.label_every = 1;
            cfg.ppo.mini_batch_size = 2;
            cfg.ppo.epochs_per_batch = 1;
            cfg.ppo.weight_decay = weight_decay;
        });
        round(&mut first);
        assert!(
            first.updater.update_count().unwrap() > 0,
            "the trainer must step before its snapshot can carry ambiguous decay history"
        );
        let directory = tempfile::tempdir().unwrap();
        first.save_recovery(directory.path()).unwrap();
        let meta_path = directory.path().join("trainer.json");
        let mut meta: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&meta_path).unwrap()).unwrap();
        let fields = meta.as_object_mut().unwrap();
        fields.insert("version".to_owned(), serde_json::Value::from(1));
        for field in [
            "shuffle_seed",
            "schedule_offset",
            "schedule_source_iteration",
            "ambiguous_decay_history",
            "inherited_adam_state",
        ] {
            assert!(fields.remove(field).is_some(), "trainer.json lacks {field}");
        }
        std::fs::write(&meta_path, serde_json::to_vec(&meta).unwrap()).unwrap();

        let mut restored =
            TrainingRunner::new_for_recovery(first.cfg.clone(), first.split.clone()).unwrap();
        restored.restore_recovery(directory.path()).unwrap();
        let warned = restored
            .warnings
            .iter()
            .any(|warning| warning.contains("predates explicit Adam decay provenance"));
        assert_eq!(
            warned, reported,
            "weight decay {weight_decay}: {:?}",
            restored.warnings
        );
    }
}

/// P1-06 (subtask d235911e66e1d855): an older recovery without surviving exposure evidence
/// cannot establish a clean history, whatever lineage it claims, and a mode switch keeps that
/// unverified status.
#[test]
fn older_recovery_without_evidence_is_unverified_and_mode_switch_keeps_status() {
    for lineage in [HoldoutLineage::Exposed, HoldoutLineage::Isolated] {
        let mut runner =
            TrainingRunner::new(slot_tests::cpu_config(), slot_tests::isolated_split()).unwrap();
        assert_eq!(runner.holdout_lineage, HoldoutLineage::Isolated);
        let directory = tempfile::tempdir().unwrap();
        runner.save_recovery(directory.path()).unwrap();
        let path = directory.path().join("runner-state.mpk");
        let mut state: RunnerState = read_state(&path).unwrap();
        assert!(state.stats.best.is_none() && state.stats.best_improvement.is_none());
        state.version = SEMANTIC_VERSION;
        state.rollout_scheduler_revision = 2;
        state.label_phase = Some(0);
        state.label_phases.clear();
        state.holdout_lineage = lineage;
        write_state(&path, &state).unwrap();

        let mut restored =
            TrainingRunner::new_for_recovery(runner.cfg.clone(), runner.split.clone()).unwrap();
        restored.restore_recovery(directory.path()).unwrap();
        assert_eq!(
            restored.holdout_lineage,
            HoldoutLineage::Unverified,
            "{lineage:?}"
        );
        restored.set_mode(TrainingMode::Retarget).unwrap();
        assert_eq!(
            restored.holdout_lineage,
            HoldoutLineage::Unverified,
            "{lineage:?}"
        );
    }
}

#[test]
fn legacy_custom_scale_replay_keeps_sensitivities_and_drops_unit_scale_targets() {
    let mut first = small_run(Algorithm::Imitation);
    first.cfg.line_search = vec![0.5];
    round(&mut first);
    let directory = tempfile::tempdir().unwrap();
    first.save_recovery(directory.path()).unwrap();
    let path = directory.path().join("runner-state.mpk");
    let mut state: RunnerState = read_state(&path).unwrap();
    state.verifies_rollout_scale = false;
    write_state(&path, &state).unwrap();
    let mut restored =
        TrainingRunner::new_for_recovery(first.cfg.clone(), first.split.clone()).unwrap();
    restored.restore_recovery(directory.path()).unwrap();
    assert_eq!(restored.aggregate.len(), first.aggregate.len());
    let rows = || (0..restored.aggregate.len()).map(|i| restored.aggregate.row(i).unwrap());
    assert!(
        rows()
            .flat_map(|row| row.sensitivities.iter().flatten())
            .any(|v| v.is_finite())
    );
    assert!(
        rows().all(|row| row.actions.iter().all(|v| v.is_nan())
            && row.gain.is_nan()
            && !row.rejected)
    );
    assert!(restored.oracle_cache.is_none());
}

#[test]
fn old_imitation_objective_explicitly_migrates_and_retains_learning_state() {
    let mut first = small_run(Algorithm::Imitation);
    round(&mut first);
    first.warnings.push("saved fixture warning".into());
    let directory = tempfile::tempdir().unwrap();
    first.save_recovery(directory.path()).unwrap();
    let path = directory.path().join("runner-state.mpk");
    let mut state: RunnerState = read_state(&path).unwrap();
    assert_eq!(
        state.imitation_objective_revision,
        IMITATION_OBJECTIVE_REVISION
    );
    let mut current = restore_objective_fixture(&first, directory.path());
    assert_eq!(current.warnings, first.warnings);
    let mut expected = restore_objective_fixture(&first, directory.path());
    round(&mut expected);
    expected.sync_update().unwrap();
    assert!(expected.updater.update_count().unwrap() > first.updater.update_count().unwrap());

    for revision in (legacy_imitation_objective_revision()..IMITATION_OBJECTIVE_REVISION)
        .map(Some)
        .chain(std::iter::once(None))
    {
        if let Some(revision) = revision {
            state.imitation_objective_revision = revision;
            write_state(&path, &state).unwrap();
        } else {
            // Omit just this key from the named MessagePack map. Unlike JSON, this preserves
            // optional-value types and all floating-point bits in the rest of the payload.
            write_state(&path, &LegacyObjectiveState(&state)).unwrap();
        }
        let decoded: RunnerState = read_state(&path).unwrap();
        let historical = revision.unwrap_or_else(legacy_imitation_objective_revision);
        assert_eq!(decoded.imitation_objective_revision, historical);
        assert_objective_migration(&first, &expected, directory.path(), historical);
    }

    let prior_warnings = current.warnings.clone();
    let prior_count = current.updater.update_count().unwrap();
    for invalid in [0, IMITATION_OBJECTIVE_REVISION + 1] {
        state.imitation_objective_revision = invalid;
        write_state(&path, &state).unwrap();
        let error = current
            .restore_recovery(directory.path())
            .unwrap_err()
            .to_string();
        assert_eq!(
            error,
            format!("unsupported imitation objective revision {invalid}")
        );
        assert_same_learning_state(&first, &current);
        assert_eq!(current.warnings, prior_warnings);
        assert_eq!(current.updater.update_count().unwrap(), prior_count);
        assert!(current.recovery_safe);
    }
}

fn restore_objective_fixture(first: &TrainingRunner, directory: &Path) -> TrainingRunner {
    let mut restored =
        TrainingRunner::new_for_recovery(first.cfg.clone(), first.split.clone()).unwrap();
    restored.restore_recovery(directory).unwrap();
    assert_same_learning_state(first, &restored);
    assert_eq!(
        restored.updater.update_count().unwrap(),
        first.updater.update_count().unwrap()
    );
    restored
}

fn assert_objective_migration(
    first: &TrainingRunner,
    expected: &TrainingRunner,
    directory: &Path,
    historical: u32,
) {
    let mut restored = restore_objective_fixture(first, directory);
    let prefix = format!(
        "Recovery imitation objective revision {historical} migrated to {IMITATION_OBJECTIVE_REVISION}"
    );
    let warning = restored
        .warnings
        .iter()
        .find(|line| line.starts_with(&prefix))
        .unwrap();
    assert!(warning.contains("weights and optimizer moments were retained"));
    assert!(
        restored
            .warnings
            .iter()
            .any(|line| line == "saved fixture warning")
    );
    restored.restore_recovery(directory).unwrap();
    assert_eq!(
        restored
            .warnings
            .iter()
            .filter(|line| line.starts_with(&prefix))
            .count(),
        1
    );

    let migrated = tempfile::tempdir().unwrap();
    restored.save_recovery(migrated.path()).unwrap();
    let saved: RunnerState = read_state(&migrated.path().join("runner-state.mpk")).unwrap();
    assert_eq!(
        saved.imitation_objective_revision,
        IMITATION_OBJECTIVE_REVISION
    );
    let mut again = restore_objective_fixture(&restored, migrated.path());
    assert_eq!(again.warnings, restored.warnings);
    assert_eq!(
        again
            .warnings
            .iter()
            .filter(|line| line.starts_with(&prefix))
            .count(),
        1
    );
    round(&mut again);
    again.sync_update().unwrap();
    assert_same_learning_state(expected, &again);
    assert_eq!(
        expected.updater.update_count().unwrap(),
        again.updater.update_count().unwrap()
    );
}

struct LegacyObjectiveState<'a>(&'a RunnerState);

impl Serialize for LegacyObjectiveState<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        macro_rules! fields {
            ($($field:ident),+ $(,)?) => {{
                let mut map = serializer.serialize_map(Some([$(stringify!($field)),+].len()))?;
                $(map.serialize_entry(stringify!($field), &self.0.$field)?;)+
                map.end()
            }};
        }
        fields!(
            version,
            rollout_scheduler_revision,
            ppo_return_revision,
            obs_layout_version,
            environment_math,
            config,
            corpus,
            network,
            rollout_network,
            installed_update,
            slots,
            label_phase,
            label_phases,
            environment_contract_revision,
            holdout_lineage,
            weight_source,
            legacy_evaluation_counts,
            normalizer,
            rng,
            focus_entry,
            warnings,
            stats,
            oracle_cache,
            semantic_config,
            semantic_corpus,
            verifies_rollout_scale,
        )
    }
}

#[test]
fn legacy_ppo_keeps_weights_but_estimates_the_new_return_scale_from_new_steps() {
    let mut first = small_run(Algorithm::Ppo);
    round(&mut first);
    assert!(first.normalizer.samples() > 0);
    let directory = tempfile::tempdir().unwrap();
    first.save_recovery(directory.path()).unwrap();
    let path = directory.path().join("runner-state.mpk");
    let mut state: RunnerState = read_state(&path).unwrap();
    state.ppo_return_revision = 0;
    write_state(&path, &state).unwrap();
    let mut restored =
        TrainingRunner::new_for_recovery(first.cfg.clone(), first.split.clone()).unwrap();
    restored.restore_recovery(directory.path()).unwrap();
    assert_eq!(restored.normalizer.samples(), 0);
    assert_eq!(restored.net, first.net);
    assert_eq!(restored.stats.reward_scale, 1.0);
    assert_eq!(restored.rng, first.rng);
}

#[test]
fn changed_projection_revision_rebuilds_labels_without_restarting_training() {
    assert_changed_revision_rebuilds_labels(Some("older-projection-revision"));
}

#[test]
fn previous_cuda_revision_does_not_reuse_projection_labels() {
    assert_ne!(pleochroma_ai::env::CUDA_ENVIRONMENT_MATH, "cuda-env-v3");
    assert_changed_revision_rebuilds_labels(Some("cuda-env-v3"));
}

/// Asserts that both trainers of `runner` hold exactly `net`: the update thread's, which trains
/// next, and the rollout copy, which acts next.
fn assert_trainers_hold_net(runner: &TrainingRunner) {
    let (mut reference, _, _) = crate::runner::build_trainer(
        &runner.cfg.ppo,
        runner.cfg.tier,
        runner.split.max_tiers,
        DeviceChoice::Cpu,
        runner.cfg.seed,
    )
    .unwrap();
    reference.load_weights(&runner.net).unwrap();
    let expected = reference.model.export_to_set_attention().unwrap();
    assert_eq!(runner.updater.export_weights().unwrap(), expected);
    assert_eq!(
        runner.rollout_model.export_to_set_attention().unwrap(),
        expected
    );
}

/// Makes the next iteration of `runner` fail: its first observation no longer fits the layout.
fn break_first_slot(runner: &mut TrainingRunner) {
    let tier = runner.slots[0].obs.tiers[0].clone();
    runner.slots[0]
        .obs
        .tiers
        .resize(runner.split.max_tiers + 1, tier);
}

#[test]
fn a_failed_rollout_cannot_replace_a_committed_recovery() {
    let mut runner = small_run(Algorithm::Imitation);
    let committed = tempfile::tempdir().unwrap();
    runner.save_recovery(committed.path()).unwrap();
    let original = runner.slots[0].obs.clone();
    break_first_slot(&mut runner);

    assert!(runner.iterate(&mut || true).is_err());
    assert!(runner.needs_resync());
    // Training stays refused until the run is restored or re-synchronised.
    assert!(runner.iterate(&mut || true).is_err());
    let refused = tempfile::tempdir().unwrap();
    assert!(runner.save_recovery(refused.path()).is_err());
    assert_eq!(std::fs::read_dir(refused.path()).unwrap().count(), 0);

    runner.restore_recovery(committed.path()).unwrap();
    assert!(!runner.needs_resync());
    assert_eq!(runner.slots[0].obs, original);
    round(&mut runner);
}

#[test]
fn a_failed_iteration_is_trainable_again_after_resync_reset_or_weight_load() {
    let source = small_run(Algorithm::Imitation);
    let weights_dir = tempfile::tempdir().unwrap();
    let weights = weights_dir.path().join("weights.json");
    source.save_checkpoint(&weights).unwrap();

    for path in ["resync", "reset", "load weights"] {
        let mut runner = small_run(Algorithm::Imitation);
        round(&mut runner);
        let iteration = runner.stats.iteration;
        break_first_slot(&mut runner);
        assert!(runner.iterate(&mut || true).is_err(), "{path}");
        assert!(runner.needs_resync(), "{path}");
        match path {
            "resync" => runner.resync_after_failure().unwrap(),
            "reset" => runner.reset().unwrap(),
            _ => runner.load_checkpoint(&weights).unwrap(),
        }
        assert!(!runner.needs_resync(), "{path}");
        assert!(runner.updater.in_flight().is_none(), "{path}");
        assert_trainers_hold_net(&runner);
        if path == "resync" {
            assert_eq!(runner.stats.iteration, iteration, "statistics are kept");
        }
        round(&mut runner);
        let checkpoint = tempfile::tempdir().unwrap();
        runner.save_recovery(checkpoint.path()).unwrap();
    }
}

#[test]
fn resync_is_a_no_op_on_a_consistent_run() {
    let mut runner = small_run(Algorithm::Imitation);
    round(&mut runner);
    let rng = runner.rng.clone();
    runner.resync_after_failure().unwrap();
    assert_eq!(runner.rng, rng, "no environment was rebuilt");
    assert_eq!(
        runner.updater.in_flight(),
        Some(0),
        "the update in flight was left alone"
    );
}

#[test]
fn an_unwinding_rollout_cannot_be_checkpointed() {
    let mut runner = small_run(Algorithm::Imitation);
    let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = runner.iterate(&mut || panic!("injected caller failure"));
    }));
    assert!(failure.is_err());
    assert!(!runner.recovery_safe);
    let refused = tempfile::tempdir().unwrap();
    assert!(runner.save_recovery(refused.path()).is_err());
    assert_eq!(std::fs::read_dir(refused.path()).unwrap().count(), 0);
}

#[test]
fn a_drained_cancellation_can_still_be_checkpointed() {
    let mut runner = small_run(Algorithm::Imitation);
    assert!(runner.iterate(&mut || false).unwrap().is_none());
    assert!(runner.recovery_safe);
    let directory = tempfile::tempdir().unwrap();
    runner.save_recovery(directory.path()).unwrap();
}

#[test]
fn a_legacy_snapshot_with_unknown_backend_rebuilds_labels_on_cpu() {
    assert_changed_revision_rebuilds_labels(None);
}

/// `RunnerState` without the fields added later (revisions, environment arithmetic and the
/// field-level identities). It serializes through `MessagePack`, so NaN label masks stay exact.
struct LegacyRunnerState<'a>(&'a RunnerState);

impl Serialize for LegacyRunnerState<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        macro_rules! fields {
            ($($field:ident),+ $(,)?) => {{
                let mut map = serializer.serialize_map(Some(15))?;
                $(map.serialize_entry(stringify!($field), &self.0.$field)?;)+
                map.end()
            }};
        }
        fields!(
            version,
            obs_layout_version,
            config,
            corpus,
            network,
            rollout_network,
            installed_update,
            slots,
            label_phase,
            normalizer,
            rng,
            focus_entry,
            warnings,
            stats,
            oracle_cache,
        )
    }
}

fn assert_changed_revision_rebuilds_labels(revision: Option<&str>) {
    let mut first = small_run(Algorithm::Imitation);
    round(&mut first);
    let directory = tempfile::tempdir().unwrap();
    first.save_recovery(directory.path()).unwrap();
    let path = directory.path().join("runner-state.mpk");
    let mut state: RunnerState = read_state(&path).unwrap();
    if let Some(revision) = revision {
        state.environment_math = revision.to_owned();
        write_state(&path, &state).unwrap();
    } else {
        state.version = LEGACY_VERSION;
        state.label_phase = Some(5);
        write_state(&path, &LegacyRunnerState(&state)).unwrap();
        let decoded: RunnerState = read_state(&path).unwrap();
        assert_eq!(decoded.environment_math, "legacy-unknown");
    }
    let saved_labels = first.aggregate.len();
    assert!(saved_labels > 0, "the saved run carries replay labels");
    let mut restored =
        TrainingRunner::new_for_recovery(first.cfg.clone(), first.split.clone()).unwrap();
    // Dropping the replay needs explicit permission; the refusal changes nothing.
    let refusal = restored
        .restore_recovery(directory.path())
        .unwrap_err()
        .to_string();
    assert!(refusal.contains("--relabel"), "{refusal}");
    assert!(
        refusal.contains(&format!("{saved_labels} retained imitation labels")),
        "{refusal}"
    );
    assert!(restored.slots.is_empty() && !restored.needs_resync());

    restored.set_allow_environment_relabel(true);
    restored.restore_recovery(directory.path()).unwrap();
    assert_eq!(restored.net, first.net);
    assert_eq!(restored.rng, first.rng);
    assert_eq!(restored.stats.iteration, first.stats.iteration);
    assert_eq!(restored.stats.total_steps, first.stats.total_steps);
    assert_eq!(
        restored.slots[0].env.current_design(),
        first.slots[0].env.current_design()
    );
    assert!(restored.aggregate.is_empty());
    assert!(restored.oracle_cache.is_none());
    assert!(
        restored.slots[0]
            .label_cache
            .snapshot(restored.slots[0].env.current_design())
            .unwrap()
            .is_none()
    );
    assert!(restored.warnings.iter().any(|warning| {
        warning.contains("relabelled")
            && warning.contains(&format!("dropped {saved_labels} retained imitation labels"))
    }));
}

#[test]
fn an_unchanged_environment_never_needs_relabel_permission() {
    let mut first = small_run(Algorithm::Imitation);
    round(&mut first);
    let directory = tempfile::tempdir().unwrap();
    first.save_recovery(directory.path()).unwrap();
    let mut restored =
        TrainingRunner::new_for_recovery(first.cfg.clone(), first.split.clone()).unwrap();
    restored.restore_recovery(directory.path()).unwrap();
    assert_eq!(restored.aggregate.len(), first.aggregate.len());
    assert!(
        !restored
            .warnings
            .iter()
            .any(|warning| warning.contains("relabelled"))
    );
}

#[test]
fn ppo_recovery_keeps_adam_rng_and_return_normalization() {
    recovery_continues_algorithm(Algorithm::Ppo);
}

// Keep the test paths stable for recovery filters while grouping compatibility contracts.
include!("runner_recovery_contract_tests.rs");

/// MET-06: re-synchronising after a failure and switching the device reload the trainer with
/// fresh Adam moments; the next update starts a new generation and counts from zero steps.
#[test]
fn resync_and_device_switch_advance_the_adam_generation_for_later_updates() {
    let mut runner = small_run(Algorithm::Imitation);
    round(&mut runner);
    runner.sync_update().unwrap();
    let trained = runner.updater.update_count().unwrap();
    assert!(trained >= 1);
    let first = runner.stats().telemetry.updates.last().unwrap().clone();
    assert_eq!(
        (first.adam_generation, first.adam_before, first.adam_after),
        (0, 0, trained)
    );
    break_first_slot(&mut runner);
    assert!(runner.iterate(&mut || true).is_err());
    assert!(runner.needs_resync());
    runner.resync_after_failure().unwrap();
    assert_eq!(runner.stats().telemetry.adam_generation, 1);
    assert_eq!(runner.updater.update_count().unwrap(), 0);
    round(&mut runner);
    runner.drain_update().unwrap();
    let telemetry = &runner.stats().telemetry;
    assert_eq!(telemetry.updates.len(), 2);
    let next = telemetry.updates.last().unwrap();
    assert_eq!((next.adam_generation, next.adam_before), (1, 0));
    assert_eq!(next.adam_after, runner.updater.update_count().unwrap());
    assert!(next.adam_after >= 1);
    assert!(telemetry.valid("imitation", runner.stats().iteration));

    let mut switched = small_run(Algorithm::Imitation);
    round(&mut switched);
    switched
        .set_device(crate::runner::DeviceChoice::Cpu)
        .unwrap();
    assert_eq!(switched.stats().telemetry.adam_generation, 1);
    assert_eq!(switched.updater.update_count().unwrap(), 0);
    round(&mut switched);
    switched.drain_update().unwrap();
    let telemetry = &switched.stats().telemetry;
    assert_eq!(telemetry.updates.len(), 2);
    let first = &telemetry.updates[0];
    assert_eq!(
        (first.rollout, first.adam_generation, first.adam_before),
        (0, 0, 0)
    );
    let next = telemetry.updates.last().unwrap();
    assert_eq!(
        (next.rollout, next.adam_generation, next.adam_before),
        (1, 1, 0)
    );
    assert!(next.adam_after >= 1);
    assert!(telemetry.valid("imitation", switched.stats().iteration));
}
