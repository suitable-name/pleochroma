//! Regression coverage for isolated selection, width and runner replacement transactions.

use super::*;
use crate::stats::HoldoutLineage;

pub fn isolated_split() -> DatasetSplit {
    isolated_split_with_training(2)
}

pub(super) fn isolated_split_with_training(train: usize) -> DatasetSplit {
    let split = DatasetSplit::fixture().with_test_changes(|split| {
        let template = split.entries[0].clone();
        split.entries = (0..train + 2)
            .map(|position| {
                let mut entry = template.clone();
                let ordinal = u32::try_from(position).unwrap();
                entry.id = i64::from(ordinal) + 10;
                entry.title = format!("Design {position}");
                let delta = f64::from(ordinal) * 0.0005;
                entry.design.tiers[2].angle_deg += delta;
                entry
            })
            .collect::<Vec<_>>()
            .into();
        split.train = (0..train).collect();
        split.val = vec![train];
        split.test = vec![train + 1];
        split.by_record = [train, train + 1]
            .into_iter()
            .chain(0..train)
            .map(Some)
            .collect();
    });
    split.validate_training_families().unwrap();
    split
}

pub(super) fn cpu_config() -> RunConfig {
    let mut cfg = RunConfig::new(TrainingMode::Optimizer, ModelTier::Small);
    cfg.device = DeviceChoice::Cpu;
    cfg.workers = 2;
    cfg.rollout_size = 2;
    cfg.line_search = vec![1.0];
    cfg
}

fn slot_identity(runner: &TrainingRunner) -> Vec<(usize, usize, u64)> {
    runner
        .slots
        .iter()
        .map(|slot| (slot.entry, slot.position.scheduled, slot.seed))
        .collect()
}

#[test]
fn holdout_inspection_in_both_modes_keeps_training_focus_and_replay_sources() {
    let mut cfg = cpu_config();
    cfg.corpus_mode = false;
    let mut runner = TrainingRunner::new(cfg, isolated_split()).unwrap();
    assert_eq!(runner.training_focus(), 0);
    assert_eq!(runner.select_record(3).unwrap(), 1);
    let before = slot_identity(&runner);
    let rng = runner.rng.clone();
    for record in [0, 1] {
        assert_eq!(runner.select_record(record).unwrap(), record + 2);
    }
    assert_eq!(slot_identity(&runner), before);
    assert_eq!(runner.rng, rng);
    assert_eq!(runner.training_focus(), 1);
    assert!(runner.aggregate.is_empty());

    runner.set_corpus_mode(true).unwrap();
    assert_eq!(runner.select_record(0).unwrap(), 2);
    assert_eq!(runner.select_record(1).unwrap(), 3);
    assert!(
        runner
            .slots
            .iter()
            .all(|slot| runner.split.train.contains(&slot.entry))
    );
    runner.set_corpus_mode(false).unwrap();
    assert!(
        runner
            .slots
            .iter()
            .all(|slot| slot.entry == 1 && slot.position.selected == 1)
    );

    let rollout = runner.collect_rollout(&mut || true).unwrap().unwrap();
    assert_eq!(rollout.diagnostics.stepped_families, 1);
    assert!(
        rollout
            .teacher_eligible
            .iter()
            .all(|&(_, entry)| entry == 1)
    );
    runner.record_drained_rollout(rollout);
    let directory = tempfile::tempdir().unwrap();
    runner.save_recovery(directory.path()).unwrap();
    let mut restored =
        TrainingRunner::new_for_recovery(runner.cfg.clone(), isolated_split()).unwrap();
    restored.restore_recovery(directory.path()).unwrap();
    assert_eq!(restored.training_focus(), 1);
    assert_eq!(slot_identity(&restored), slot_identity(&runner));
    assert_eq!(restored.holdout_exclusion_reason(), None);
}

#[test]
fn revised_split_cannot_use_stale_family_keys_to_admit_holdout_aliases() {
    let original = isolated_split();
    for source in [0, 2] {
        let split = original.with_test_changes(|data| {
            data.entries_mut()[3].design = data.entries[source].design.clone();
        });
        assert_eq!(split.family_by_entry()[3], split.family_by_entry()[source]);
        assert_ne!(
            original.family_by_entry()[3],
            original.family_by_entry()[source]
        );
        let error = TrainingRunner::new(cpu_config(), split).err().unwrap();
        assert!(error.to_string().contains("overlaps"), "{error}");
    }
    let smoke = TrainingRunner::new(cpu_config(), DatasetSplit::fixture()).unwrap();
    assert_eq!(smoke.holdout_lineage, HoldoutLineage::SharedSmokeFixture);
    assert!(smoke.holdout_exclusion_reason().is_some());
}

#[test]
fn rollout_width_alone_rebuilds_and_keeps_the_surviving_logical_phases() {
    let mut cfg = cpu_config();
    cfg.workers = 4;
    let mut runner = TrainingRunner::new(cfg, DatasetSplit::fixture()).unwrap();
    runner.label_phases = vec![1, 0];
    let mut hp = runner.hyperparams();
    hp.rollout_size = 4;
    runner.set_hyperparams(&hp).unwrap();
    assert_eq!(runner.label_phases, [1, 0, 0, 1]);
    assert_eq!(runner.slots.len(), 4);
    let identities = slot_identity(&runner);
    let rng = runner.rng.clone();

    hp.workers = 6;
    runner.set_hyperparams(&hp).unwrap();
    assert_eq!(slot_identity(&runner), identities);
    assert_eq!(runner.rng, rng);
    assert_eq!(runner.label_phases, [1, 0, 0, 1]);
    hp.rollout_size = 2;
    runner.set_hyperparams(&hp).unwrap();
    assert_eq!(runner.label_phases, [1, 0]);
    assert_eq!(runner.slots.len(), 2);

    let directory = tempfile::tempdir().unwrap();
    runner.save_recovery(directory.path()).unwrap();
    let mut restored =
        TrainingRunner::new_for_recovery(runner.cfg.clone(), runner.split.clone()).unwrap();
    restored.restore_recovery(directory.path()).unwrap();
    assert_eq!(restored.label_phases, runner.label_phases);
    assert_eq!(slot_identity(&restored), slot_identity(&runner));
}

#[test]
fn failed_focus_rebuild_keeps_the_seeded_control_schedule_and_rollout() {
    let split = tests::corpus_with_failed_start();
    let mut runner = TrainingRunner::new(cpu_config(), split.clone()).unwrap();
    let mut control = TrainingRunner::new(cpu_config(), split).unwrap();
    assert!(runner.set_corpus_mode(false).is_err());
    assert!(runner.cfg.corpus_mode);
    assert_eq!(runner.rng, control.rng);
    assert_eq!(runner.warnings, control.warnings);
    assert_eq!(slot_identity(&runner), slot_identity(&control));
    assert_eq!(runner.label_phases, control.label_phases);

    let changed = runner.collect_rollout(&mut || true).unwrap().unwrap();
    let untouched = control.collect_rollout(&mut || true).unwrap().unwrap();
    assert_eq!(changed.teacher_attempts, untouched.teacher_attempts);
    assert_eq!(changed.reward_sum.to_bits(), untouched.reward_sum.to_bits());
    assert_eq!(runner.rng, control.rng);
    assert_eq!(runner.aggregate.len(), control.aggregate.len());
}

#[test]
fn rejected_and_disconnected_updater_never_acknowledge_a_new_width() {
    for disconnected in [false, true] {
        let mut cfg = cpu_config();
        cfg.workers = 4;
        let mut runner = TrainingRunner::new(cfg, DatasetSplit::fixture()).unwrap();
        runner.updater = Updater::reject_config_for_test(disconnected);
        let mut hp = runner.hyperparams();
        hp.rollout_size = 4;
        let rng = runner.rng.clone();
        let phases = runner.label_phases.clone();
        let identities = slot_identity(&runner);

        assert!(runner.set_hyperparams(&hp).is_err());
        assert_eq!(runner.needs_resync(), disconnected);
        assert_eq!(runner.rng, rng);
        assert_eq!(runner.label_phases, phases);
        assert_eq!(slot_identity(&runner), identities);
        assert_eq!(runner.cfg.rollout_size, 2);
    }
}

#[test]
fn weight_only_replacement_clears_run_state_and_preserves_source_metadata() {
    let mut cfg = cpu_config();
    cfg.mode = TrainingMode::Retarget;
    cfg.universal_spectrum = false;
    cfg.fixed_target = "Sapphire".into();
    cfg.label_every = 1;
    cfg.imitation.mini_batch_size = 1;
    cfg.imitation.epochs_per_round = 1;
    cfg.imitation.updates_per_round = 0;
    let mut runner = TrainingRunner::new(cfg.clone(), isolated_split()).unwrap();
    runner.iterate(&mut || true).unwrap().unwrap();
    runner.sync_update().unwrap();
    assert!(!runner.aggregate.is_empty());
    assert!(runner.updater.update_count().unwrap() > 0);
    let old_iteration = runner.stats.iteration;

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("weights.json");
    let mut replacement = runner.checkpoint();
    replacement.iteration = 37;
    replacement.seed = 91;
    replacement.network = cfg.tier.init_network(replacement.seed);
    assert_ne!(replacement.network, runner.net);
    replacement.save(&path).unwrap();

    let old_slots = slot_identity(&runner);
    let old_rng = runner.rng.clone();
    let old_phases = runner.label_phases.clone();
    runner.cancellation.store(true, Ordering::Relaxed);
    assert!(runner.load_checkpoint(&path).is_err());
    assert_eq!(runner.stats.iteration, old_iteration);
    assert!(!runner.aggregate.is_empty());
    assert_eq!(slot_identity(&runner), old_slots);
    assert_eq!(runner.rng, old_rng);
    assert_eq!(runner.label_phases, old_phases);
    assert_eq!(runner.holdout_lineage, HoldoutLineage::Isolated);
    runner.cancellation.store(false, Ordering::Relaxed);

    runner.load_checkpoint(&path).unwrap();
    assert_eq!(runner.net, replacement.network);
    assert_eq!(runner.stats.iteration, 0);
    assert_eq!(runner.stats.total_steps, 0);
    assert_eq!(runner.stats.labelled_samples, 0);
    assert!(runner.aggregate.is_empty());
    assert!(runner.installed_update.is_none());
    assert!(runner.oracle_cache.is_none());
    assert_eq!(runner.label_phases, [0, 0]);
    assert_eq!(runner.updater.update_count().unwrap(), 0);
    assert_eq!(runner.holdout_lineage, HoldoutLineage::Unverified);
    assert_eq!(
        runner
            .weight_source
            .as_ref()
            .map(|source| (source.iteration, source.seed)),
        Some((37, 91))
    );
    let mut clean = TrainingRunner::build_from_network(
        cfg,
        isolated_split(),
        Arc::default(),
        replacement.network,
        None,
    )
    .unwrap();
    clean.rebuild_slots().unwrap();
    assert_eq!(slot_identity(&runner), slot_identity(&clean));
    runner.iterate(&mut || true).unwrap().unwrap();
    clean.iterate(&mut || true).unwrap().unwrap();
    runner.sync_update().unwrap();
    clean.sync_update().unwrap();
    assert!(runner.updater.update_count().unwrap() > 0);
    assert_eq!(
        runner.updater.update_count().unwrap(),
        clean.updater.update_count().unwrap()
    );
    assert_eq!(runner.net, clean.net);
    assert_eq!(
        rmp_serde::to_vec(&runner.aggregate).unwrap(),
        rmp_serde::to_vec(&clean.aggregate).unwrap(),
    );
    runner.reset().unwrap();
    assert_eq!(runner.holdout_lineage, HoldoutLineage::Unverified);
}
