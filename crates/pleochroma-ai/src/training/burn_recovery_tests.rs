//! Recovery checks exercise both algorithms on CPU and an opt-in WGPU continuation.

use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use super::*;
use crate::{
    env::{GLOBAL_DIM, MOBILITY_INDEX, N_COMPONENTS, TIER_DIM, WEIGHT_FRACTION_INDEX},
    model::{GaussianPolicy, GemstoneSetAttentionNetwork},
    training::{ImitationBatch, ImitationConfig, LrSchedule, TrainBatch, effective_learning_rate},
};

const TIERS: usize = 2;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "pleochroma-ai-recovery-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn shape() -> ModelShape {
    ModelShape {
        d_tier: TIER_DIM,
        d_global: GLOBAL_DIM,
        d_model: 8,
        num_heads: 2,
        num_layers: 1,
        max_tiers: TIERS,
    }
}

fn config(weight_decay: f32) -> PpoConfig {
    PpoConfig {
        learning_rate: 0.0001,
        mini_batch_size: 2,
        epochs_per_batch: 2,
        lr_schedule: LrSchedule::Linear { total_updates: 100 },
        weight_decay,
        ..PpoConfig::default()
    }
}

fn trainer(seed: u64, weight_decay: f32) -> BurnTrainer {
    let mut trainer = BurnTrainer::new_cpu(shape(), config(weight_decay))
        .unwrap()
        .with_seed(seed);
    let mut net = GemstoneSetAttentionNetwork::new(TIER_DIM, GLOBAL_DIM, 8, 2, 1, seed).unwrap();
    // Epsilons are not tensor parameters: restore must retain them separately.
    net.pre_attn_norms[0].eps = 0.002;
    net.post_attn_norms[0].eps = 0.003;
    net.final_norm.eps = 0.004;
    trainer.load_weights(&net).unwrap();
    trainer
}

fn states() -> Vec<Vec<f32>> {
    (0..4)
        .map(|row| {
            let mut rng = Prng::new(row);
            let mut state: Vec<_> = (0..GLOBAL_DIM + TIER_DIM * TIERS)
                .map(|_| rng.next_signed_f32())
                .collect();
            state[WEIGHT_FRACTION_INDEX..WEIGHT_FRACTION_INDEX + N_COMPONENTS].fill(0.0);
            state[WEIGHT_FRACTION_INDEX] = 1.0;
            for tier in 0..TIERS {
                state[GLOBAL_DIM + tier * TIER_DIM + MOBILITY_INDEX] = 1.0;
            }
            state
        })
        .collect()
}

fn assert_same_state(left: &BurnTrainer, right: &BurnTrainer) {
    assert_eq!(
        left.model.export_to_set_attention().unwrap(),
        right.model.export_to_set_attention().unwrap()
    );
    assert_eq!(parameter_ids(&left.model), parameter_ids(&right.model));
    assert_eq!(left.config, right.config);
    assert_eq!(left.updates, right.updates);
    assert_eq!(left.schedule_position(), right.schedule_position());
    assert_eq!(
        left.schedule_source_iteration,
        right.schedule_source_iteration
    );
    assert_eq!(left.shuffle_seed, right.shuffle_seed);
    assert_eq!(left.inherited_adam_state, right.inherited_adam_state);
    assert_eq!(left.shuffle, right.shuffle);
    assert_same_moments(left, right);
}

fn assert_same_moments(left: &BurnTrainer, right: &BurnTrainer) {
    let capture = super::super::burn_recovery_optimizer::captured_moments;
    let left_moments = capture(left);
    let right_moments = capture(right);
    assert_eq!(left_moments.tensors.len(), right_moments.tensors.len());
    assert_eq!(
        format!("{:?}", left_moments.scalars),
        format!("{:?}", right_moments.scalars)
    );
    let mut nonzero = false;
    for ((left_key, left), (right_key, right)) in
        left_moments.tensors.into_iter().zip(right_moments.tensors)
    {
        assert_eq!(left_key, right_key);
        assert_eq!(left.shape(), right.shape());
        assert_eq!(left.dtype(), right.dtype());
        let bits = |data: burn::tensor::TensorData| {
            data.try_to_vec::<f32>()
                .unwrap()
                .into_iter()
                .map(f32::to_bits)
                .collect::<Vec<_>>()
        };
        let left = bits(left);
        nonzero |= left.iter().any(|&value| value & 0x7fff_ffff != 0);
        assert_eq!(left, bits(right), "{left_key}");
    }
    assert!(!(left.update_count() > 0 || left.inherited_adam_state) || nonzero);
}

fn imitation_update(trainer: &mut BurnTrainer) {
    let rows = states();
    let counts = vec![TIERS; rows.len()];
    let masks = vec![vec![true; TIERS]; rows.len()];
    let sensitivities = vec![vec![[0.2; N_COMPONENTS]; TIERS]; rows.len()];
    let slopes = vec![vec![0.2; TIERS]; rows.len()];
    let targets = vec![vec![-0.4; TIERS]; rows.len()];
    let gains = vec![0.25; rows.len()];
    let batch = ImitationBatch {
        states: &rows,
        n_tiers: &counts,
        free_tiers: &masks,
        sensitivities: &sensitivities,
        score_slopes: &slopes,
        action_targets: &targets,
        oracle_gain: &gains,
        rejected_actions: &[],
    };
    let config = ImitationConfig {
        learning_rate: 0.001,
        lr_schedule: LrSchedule::Linear { total_updates: 100 },
        updates_per_round: 3,
        mini_batch_size: 2,
        ..ImitationConfig::default()
    };
    let before = trainer.update_count();
    let metrics = trainer.train_imitation_epochs(&batch, &config).unwrap();
    assert_eq!(metrics.updates, 3);
    assert_eq!(trainer.update_count(), before + 3);
}

struct Rollout {
    rows: Vec<Vec<f32>>,
    actions: Vec<Vec<f32>>,
    old_log_probs: Vec<f32>,
    advantages: Vec<f32>,
    returns: Vec<f32>,
    counts: Vec<usize>,
    masks: Vec<Vec<bool>>,
}

impl Rollout {
    fn from_policy(trainer: &BurnTrainer, seed: u64) -> Self {
        let rows = states();
        let counts = vec![TIERS; rows.len()];
        let masks = vec![
            vec![true, true],
            vec![true, false],
            vec![false, true],
            vec![true, true],
        ];
        let policy = trainer
            .rollout_model()
            .forward_host(&rows, &counts)
            .unwrap();
        let mut rng = Prng::new(seed);
        let (actions, old_log_probs) = policy
            .means
            .into_iter()
            .zip(policy.log_stds)
            .zip(&masks)
            .map(|((mean, log_std), free)| {
                GaussianPolicy { mean, log_std }.sample_raw_masked(&mut rng, free)
            })
            .unzip();
        let returns = policy
            .values
            .iter()
            .zip([0.2, -0.4, 0.6, 0.3])
            .map(|(value, reward)| value + reward)
            .collect();
        Self {
            rows,
            actions,
            old_log_probs,
            advantages: vec![-0.3, 0.7, 0.2, -0.6],
            returns,
            counts,
            masks,
        }
    }

    fn batch(&self) -> TrainBatch<'_> {
        TrainBatch {
            states: &self.rows,
            actions: &self.actions,
            old_log_probs: &self.old_log_probs,
            advantages: &self.advantages,
            returns: &self.returns,
            n_tiers: &self.counts,
            free_tiers: &self.masks,
        }
    }
}

fn ppo_update(trainer: &mut BurnTrainer, rollout: &Rollout) {
    let before = trainer.update_count();
    let metrics = trainer.train_rollout_epochs(&rollout.batch()).unwrap();
    assert!(!metrics.early_stopped, "{metrics:?}");
    assert!(metrics.grad_norm > 0.0);
    assert_eq!(trainer.update_count(), before + 4);
}

fn restore(trainer: &BurnTrainer, device_trainer: &mut BurnTrainer) {
    assert_ne!(trainer.optimizer.to_record().len(), 0);
    let scratch = Scratch::new();
    trainer.save_training_state(&scratch.0).unwrap();
    device_trainer.restore_training_state(&scratch.0).unwrap();
    assert_same_state(trainer, device_trainer);
}

#[test]
fn imitation_full_recovery_preserves_adam_decay_moments_and_shuffle() {
    let mut final_models = Vec::new();
    for decay in [0.0, 0.1] {
        let mut uninterrupted = trainer(31, decay);
        imitation_update(&mut uninterrupted);
        imitation_update(&mut uninterrupted);
        let mut restored = trainer(99, 0.2);
        restore(&uninterrupted, &mut restored);
        for _ in 0..3 {
            imitation_update(&mut uninterrupted);
            imitation_update(&mut restored);
            assert_same_state(&uninterrupted, &restored);
        }
        final_models.push(uninterrupted.model.export_to_set_attention().unwrap());
    }
    assert_ne!(final_models[0], final_models[1]);
}

#[test]
fn ppo_full_recovery_preserves_adam_decay_moments_and_schedule() {
    let mut final_models = Vec::new();
    for decay in [0.0, 0.1] {
        let mut uninterrupted = trainer(17, decay);
        for seed in [11, 12] {
            let rollout = Rollout::from_policy(&uninterrupted, seed);
            ppo_update(&mut uninterrupted, &rollout);
        }
        let mut restored = trainer(91, 0.2);
        restore(&uninterrupted, &mut restored);
        for seed in [13, 14, 15] {
            let rollout = Rollout::from_policy(&uninterrupted, seed);
            ppo_update(&mut uninterrupted, &rollout);
            ppo_update(&mut restored, &rollout);
            assert_same_state(&uninterrupted, &restored);
        }
        final_models.push(uninterrupted.model.export_to_set_attention().unwrap());
    }
    assert_ne!(final_models[0], final_models[1]);
}

/// Every exported network parameter as raw `f32` bits, in a fixed field order.
fn network_bits(network: &GemstoneSetAttentionNetwork) -> Vec<u32> {
    fn linear(bits: &mut Vec<u32>, layer: &crate::model::Linear) {
        bits.extend(
            layer
                .weights
                .iter()
                .chain(&layer.biases)
                .map(|value| value.to_bits()),
        );
    }
    fn norm(bits: &mut Vec<u32>, norm: &crate::model::LayerNorm) {
        bits.extend(
            norm.gamma
                .iter()
                .chain(&norm.beta)
                .map(|value| value.to_bits()),
        );
        bits.push(norm.eps.to_bits());
    }
    let mut bits = Vec::new();
    linear(&mut bits, &network.tier_proj);
    linear(&mut bits, &network.global_proj);
    for (((attention, pre), post), mlp) in network
        .attn_layers
        .iter()
        .zip(&network.pre_attn_norms)
        .zip(&network.post_attn_norms)
        .zip(&network.mlp_blocks)
    {
        linear(&mut bits, &attention.q_proj);
        linear(&mut bits, &attention.k_proj);
        linear(&mut bits, &attention.v_proj);
        linear(&mut bits, &attention.out_proj);
        linear(&mut bits, &mlp.fc1);
        linear(&mut bits, &mlp.fc2);
        norm(&mut bits, pre);
        norm(&mut bits, post);
    }
    norm(&mut bits, &network.final_norm);
    linear(&mut bits, &network.critic_head);
    linear(&mut bits, &network.sens_head);
    linear(&mut bits, &network.action_head);
    linear(&mut bits, &network.gain_head);
    bits.extend(network.log_std_raw.iter().map(|value| value.to_bits()));
    bits
}

/// DEP-01: a restored optimizer's next Adam step reproduces the uninterrupted control bitwise:
/// the exported network parameters and the captured optimizer moments are identical.
#[test]
fn optimizer_restore_then_adam_step_reproduces_pinned_state() {
    let mut uninterrupted = trainer(17, 0.1);
    for seed in [11, 12] {
        let rollout = Rollout::from_policy(&uninterrupted, seed);
        ppo_update(&mut uninterrupted, &rollout);
    }
    let mut restored = trainer(91, 0.2);
    restore(&uninterrupted, &mut restored);
    let rollout = Rollout::from_policy(&uninterrupted, 13);
    ppo_update(&mut uninterrupted, &rollout);
    ppo_update(&mut restored, &rollout);
    assert_eq!(
        network_bits(&uninterrupted.model.export_to_set_attention().unwrap()),
        network_bits(&restored.model.export_to_set_attention().unwrap())
    );
    assert_same_moments(&uninterrupted, &restored);
}

#[test]
fn legacy_ppo_fixture_refuses_before_mutating_adam_or_schedule() {
    let mut trainer = trainer(17, 0.1);
    let warmup = Rollout::from_policy(&trainer, 3);
    ppo_update(&mut trainer, &warmup);
    let before = trainer.model.export_to_set_attention().unwrap();
    let mut refusal = Rollout::from_policy(&trainer, 1);
    refusal.actions.fill(vec![0.1; TIERS]);
    refusal.old_log_probs.fill(0.0);
    refusal.masks.fill(vec![true; TIERS]);
    let scratch = Scratch::new();
    trainer.save_training_state(&scratch.0).unwrap();
    let mut control = BurnTrainer::new_cpu(shape(), config(0.1)).unwrap();
    control.restore_training_state(&scratch.0).unwrap();

    let metrics = trainer.train_batch(&refusal.batch()).unwrap();
    assert!(metrics.refused_kl.unwrap() > 0.03);
    assert!(metrics.early_stopped);
    assert_eq!(before, trainer.model.export_to_set_attention().unwrap());
    assert_same_state(&trainer, &control);
    let rollout = Rollout::from_policy(&trainer, 6);
    ppo_update(&mut trainer, &rollout);
    ppo_update(&mut control, &rollout);
    assert_same_state(&trainer, &control);
}

#[test]
fn later_ppo_refusal_preserves_only_the_admitted_step() {
    let mut trainer = trainer(17, 0.1);
    let mut settings = trainer.config().clone();
    settings.mini_batch_size = 1;
    trainer.set_config(settings).unwrap();
    let mut rollout = Rollout::from_policy(&trainer, 7);
    let mut order = [0, 1, 2, 3];
    let mut shuffle = trainer.shuffle.clone();
    shuffle.shuffle(&mut order);
    // Only the first new minibatch matches its behavior policy.
    for &index in &order[1..] {
        rollout.old_log_probs[index] += 30.0;
    }
    let scratch = Scratch::new();
    trainer.save_training_state(&scratch.0).unwrap();
    let mut reference = BurnTrainer::new_cpu(shape(), config(0.0)).unwrap();
    reference.restore_training_state(&scratch.0).unwrap();
    let first = order[0]..order[0] + 1;
    let batch = TrainBatch {
        states: &rollout.rows[first.clone()],
        actions: &rollout.actions[first.clone()],
        old_log_probs: &rollout.old_log_probs[first.clone()],
        advantages: &rollout.advantages[first.clone()],
        returns: &rollout.returns[first.clone()],
        n_tiers: &rollout.counts[first.clone()],
        free_tiers: &rollout.masks[first],
    };
    assert!(!reference.train_batch(&batch).unwrap().early_stopped);
    reference.shuffle = shuffle;
    let metrics = trainer.train_rollout_epochs(&rollout.batch()).unwrap();
    assert!(metrics.refused_kl.unwrap() > 28.0);
    assert!(metrics.mean_attempted_kl < metrics.refused_kl.unwrap());
    assert_eq!(trainer.update_count(), 1);
    assert_same_state(&trainer, &reference);
}

#[test]
fn disabled_only_imitation_batches_preserve_warm_adam_state() {
    let mut student = trainer(11, 0.1);
    imitation_update(&mut student);
    let mut reference = trainer(12, 0.0);
    restore(&student, &mut reference);

    let rows = states();
    let masks = vec![vec![true; TIERS]; rows.len()];
    let counts = vec![TIERS; rows.len()];
    let flat = vec![vec![[1e-5; N_COMPONENTS]; TIERS]; rows.len()];
    let slopes = vec![vec![10.0; TIERS]; rows.len()];
    let config = ImitationConfig {
        action_coeff: 0.0,
        gain_coeff: 0.0,
        cosine_coeff: 1.0,
        updates_per_round: 1,
        mini_batch_size: rows.len(),
        ..ImitationConfig::default()
    };
    // Gain-only, rejected, stationary positive, and rejected near-zero direction.
    let actions = vec![
        vec![f32::NAN; TIERS],
        vec![1.0; TIERS],
        vec![0.0; TIERS],
        vec![1e-8; TIERS],
    ];
    let batch = ImitationBatch {
        states: &rows,
        n_tiers: &counts,
        free_tiers: &masks,
        sensitivities: &flat,
        score_slopes: &slopes,
        action_targets: &actions,
        oracle_gain: &[0.2, 0.0, 1e-4, 0.0],
        rejected_actions: &[false, true, false, true],
    };
    for row in 0..3 {
        assert!(batch.row_has_reusable_supervision(row));
    }
    assert!(!batch.row_has_reusable_supervision(3));
    assert!(!batch.row_has_reusable_supervision(8));
    let metrics = student.train_imitation_epochs(&batch, &config).unwrap();
    assert_eq!(metrics.updates, 0);
    assert_same_state(&student, &reference);

    let immobile = rows
        .iter()
        .cloned()
        .map(|mut row| {
            for tier in 0..TIERS {
                row[GLOBAL_DIM + tier * TIER_DIM + MOBILITY_INDEX] = 0.0;
            }
            row
        })
        .collect::<Vec<_>>();
    let mut nonflat = flat.clone();
    nonflat[1][0][0] = 0.2;
    let masked = ImitationBatch {
        states: &immobile,
        sensitivities: &nonflat,
        ..batch
    };
    assert_eq!(
        student
            .train_imitation_epochs(&masked, &config)
            .unwrap()
            .updates,
        0
    );
    assert_same_state(&student, &reference);
    imitation_update(&mut student);
    imitation_update(&mut reference);
    assert_same_state(&student, &reference);
}

#[test]
fn zero_loss_on_a_verified_stationary_action_still_counts_as_supervision() {
    let mut trainer = trainer(9, 0.0);
    let mut state = states().pop().unwrap();
    state[WEIGHT_FRACTION_INDEX..WEIGHT_FRACTION_INDEX + N_COMPONENTS].fill(0.0);
    let states = [state];
    let batch = ImitationBatch {
        states: &states,
        n_tiers: &[TIERS],
        free_tiers: &[vec![true; TIERS]],
        sensitivities: &[vec![[f32::NAN; N_COMPONENTS]; TIERS]],
        score_slopes: &[vec![f32::NAN; TIERS]],
        action_targets: &[vec![0.0; TIERS]],
        rejected_actions: &[false],
        oracle_gain: &[0.0],
    };
    let config = ImitationConfig {
        updates_per_round: 1,
        ..ImitationConfig::default()
    };
    let metrics = trainer.train_imitation_epochs(&batch, &config).unwrap();
    assert_eq!(metrics.loss, 0.0);
    assert_eq!(metrics.action_samples, 1);
    assert_eq!(metrics.updates, 1);
}

#[test]
fn fresh_weights_reset_spent_schedule_and_explicit_offset_has_no_moments() {
    let mut original = trainer(27, 0.1);
    let mut invalid = original.config().clone();
    invalid.weight_decay = 0.3;
    assert!(matches!(
        original.set_config(invalid),
        Err(TrainError::InvalidConfig(_))
    ));
    assert_eq!(original.config().weight_decay, 0.1);
    let mut short = original.config().clone();
    short.lr_schedule = LrSchedule::Linear { total_updates: 2 };
    original.set_config(short).unwrap();
    let rollout = Rollout::from_policy(&original, 11);
    ppo_update(&mut original, &rollout);
    let before = original.model.export_to_set_attention().unwrap();
    let rate = |trainer: &BurnTrainer| {
        let config = trainer.config();
        effective_learning_rate(
            config.learning_rate,
            config.lr_schedule,
            config.lr_floor,
            trainer.schedule_position(),
        )
    };
    assert_eq!(rate(&original), 0.0);
    assert!(original.set_schedule_offset(1, 21).is_err());
    assert!(original.set_schedule_offset(u64::MAX, 21).is_err());
    original.load_weights(&before).unwrap();
    assert_eq!(original.update_count(), 0);
    assert_eq!(original.shuffle, Prng::new(27));
    assert_eq!(original.optimizer.to_record().len(), 0);
    assert_eq!(rate(&original), original.config().learning_rate);

    let scratch = Scratch::new();
    original.save_training_state(&scratch.0).unwrap();
    let mut restored = trainer(77, 0.0);
    restored.restore_training_state(&scratch.0).unwrap();
    assert_same_state(&original, &restored);
    original.set_schedule_offset(1, 21).unwrap();
    assert!(original.set_schedule_offset(0, 22).is_err());
    original.save_training_state(&scratch.0).unwrap();
    restored.restore_training_state(&scratch.0).unwrap();
    assert_same_state(&original, &restored);
    assert_eq!(restored.update_count(), 0);
    assert_eq!(restored.schedule_source_iteration, Some(21));
    assert_eq!(rate(&restored), original.config().learning_rate * 0.5);
    assert_eq!(restored.optimizer.to_record().len(), 0);
    let rollout = Rollout::from_policy(&restored, 8);
    assert!(
        !restored
            .train_batch(&rollout.batch())
            .unwrap()
            .early_stopped
    );
    assert_eq!(restored.update_count(), 1);
    assert_ne!(before, restored.model.export_to_set_attention().unwrap());
}

#[test]
fn legacy_decay_history_is_retained_and_missing_moments_are_refused() {
    let mut original = trainer(17, 0.1);
    let rollout = Rollout::from_policy(&original, 11);
    ppo_update(&mut original, &rollout);
    let scratch = Scratch::new();
    original.save_training_state(&scratch.0).unwrap();
    let meta = scratch.0.join(META);
    let mut legacy: serde_json::Value =
        serde_json::from_reader(File::open(&meta).unwrap()).unwrap();
    legacy["version"] = serde_json::json!(1);
    let fields = legacy.as_object_mut().unwrap();
    for field in [
        "shuffle_seed",
        "schedule_offset",
        "schedule_source_iteration",
        "ambiguous_decay_history",
        "inherited_adam_state",
    ] {
        fields.remove(field);
    }
    serde_json::to_writer(File::create(&meta).unwrap(), &legacy).unwrap();
    let mut restored = trainer(81, 0.0);
    restored.restore_training_state(&scratch.0).unwrap();
    assert!(restored.has_ambiguous_decay_history());
    assert_eq!(restored.config(), original.config());
    assert_eq!(restored.update_count(), 0);
    assert_eq!(restored.schedule_position(), original.update_count());
    assert!(restored.inherited_adam_state);
    assert!(restored.set_schedule_offset(0, 2).is_err());
    assert_same_moments(&original, &restored);
    let next = Rollout::from_policy(&original, 12);
    ppo_update(&mut original, &next);
    ppo_update(&mut restored, &next);
    assert_eq!(original.schedule_position(), restored.schedule_position());
    assert_eq!(
        original.model.export_to_set_attention().unwrap(),
        restored.model.export_to_set_attention().unwrap()
    );
    assert_same_moments(&original, &restored);
    restored.save_training_state(&scratch.0).unwrap();
    let mut again = trainer(16, 0.0);
    again.restore_training_state(&scratch.0).unwrap();
    assert!(again.has_ambiguous_decay_history());
    assert_same_state(&again, &restored);
    legacy["optimizer_tensors"] = serde_json::json!(0);
    serde_json::to_writer(File::create(&meta).unwrap(), &legacy).unwrap();
    let error = restored.restore_training_state(&scratch.0).unwrap_err();
    assert!(error.to_string().contains("fresh weight import"));
    assert_same_state(&again, &restored);
}

#[test]
#[ignore = "requires an explicitly selected WGPU device"]
fn explicitly_selected_wgpu_restores_adam_and_performs_real_update() {
    let mut cpu = trainer(25, 0.1);
    let rollout = Rollout::from_policy(&cpu, 12);
    ppo_update(&mut cpu, &rollout);
    let scratch = Scratch::new();
    cpu.save_training_state(&scratch.0).unwrap();
    let mut wgpu = BurnTrainer::new_gpu(shape(), config(0.0)).unwrap();
    wgpu.restore_training_state(&scratch.0).unwrap();
    let before = wgpu.model.export_to_set_attention().unwrap();
    assert_eq!(before, cpu.model.export_to_set_attention().unwrap());
    #[cfg(target_os = "linux")]
    let clients_before_update = drm_clients();
    let rollout = Rollout::from_policy(&wgpu, 13);
    ppo_update(&mut wgpu, &rollout);
    assert_ne!(before, wgpu.model.export_to_set_attention().unwrap());
    let pool_bytes = wgpu
        .device
        .memory_pool_usage()
        .map(|usage| (usage.bytes_in_use, usage.bytes_reserved));
    eprintln!(
        "wgpu_recovery_device device={:?} burn_pool_live_and_reserved_bytes={pool_bytes:?}",
        wgpu.device
    );
    #[cfg(target_os = "linux")]
    report_active_drm_clients(&clients_before_update);
}

#[cfg(target_os = "linux")]
type DrmClients = std::collections::BTreeMap<(String, String, u64), u64>;

#[cfg(target_os = "linux")]
fn drm_client(fdinfo: &str) -> Option<((String, String, u64), u64)> {
    let field = |key: &str| {
        fdinfo
            .lines()
            .find_map(|line| line.strip_prefix(key).map(str::trim))
    };
    let driver = field("drm-driver:")?.to_owned();
    let pci_device = field("drm-pdev:")?.to_owned();
    let client = field("drm-client-id:")?.parse().ok()?;
    let engine_ns = fdinfo
        .lines()
        .filter(|line| line.starts_with("drm-engine-"))
        .filter_map(|line| {
            let (_, value) = line.split_once(':')?;
            value.trim().strip_suffix(" ns")?.trim().parse::<u64>().ok()
        })
        .reduce(u64::saturating_add)?;
    Some(((driver, pci_device, client), engine_ns))
}

#[cfg(target_os = "linux")]
fn drm_clients() -> DrmClients {
    let mut clients = DrmClients::new();
    if let Ok(entries) = std::fs::read_dir("/proc/self/fdinfo") {
        for entry in entries.flatten() {
            if let Ok(contents) = std::fs::read_to_string(entry.path())
                && let Some((key, engine_ns)) = drm_client(&contents)
            {
                clients
                    .entry(key)
                    .and_modify(|previous| *previous = (*previous).max(engine_ns))
                    .or_insert(engine_ns);
            }
        }
    }
    clients
}

#[cfg(target_os = "linux")]
fn report_active_drm_clients(before: &DrmClients) {
    // The WGPU readback above synchronizes submitted work. Associate adapter evidence
    // with an increase in this process's DRM engine time during the update.
    let mut observed = false;
    for ((driver, pci_device, client), engine_ns_after) in drm_clients() {
        let key = (driver, pci_device, client);
        if let Some(&engine_ns_before) = before.get(&key)
            && engine_ns_after > engine_ns_before
        {
            let (driver, pci_device, client) = key;
            eprintln!(
                "wgpu_recovery_drm driver={driver} pci_device={pci_device} client={client} \
                 engine_ns_before={engine_ns_before} engine_ns_after={engine_ns_after}"
            );
            observed = true;
        }
    }
    if !observed {
        eprintln!("wgpu_recovery_drm active_client=unverified");
    }
    if let Ok(status) = std::fs::read_to_string("/proc/self/status")
        && let Some(hwm) = status.lines().find_map(|line| line.strip_prefix("VmHWM:"))
    {
        eprintln!("wgpu_recovery_drm process_vm_hwm={}", hwm.trim());
    }
}

#[test]
fn incomplete_or_incompatible_state_leaves_the_trainer_untouched() {
    let original = trainer(4, 0.0);
    let scratch = Scratch::new();
    original.save_training_state(&scratch.0).unwrap();
    let mut restored = trainer(8, 0.0);
    let before = restored.model.export_to_set_attention().unwrap();
    let mut state: TrainerState =
        serde_json::from_reader(File::open(scratch.0.join(META)).unwrap()).unwrap();
    state.version += 1;
    serde_json::to_writer(File::create(scratch.0.join(META)).unwrap(), &state).unwrap();
    assert!(restored.restore_training_state(&scratch.0).is_err());
    assert_eq!(before, restored.model.export_to_set_attention().unwrap());
    original.save_training_state(&scratch.0).unwrap();
    std::fs::remove_file(scratch.0.join(OPTIMIZER)).unwrap();
    assert!(restored.restore_training_state(&scratch.0).is_err());
    assert_eq!(before, restored.model.export_to_set_attention().unwrap());
    assert_eq!(restored.updates, 0);
}
