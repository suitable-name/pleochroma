//! Shape, objective and transaction regressions for physical imitation slicing.

#[path = "imitation_replay_tests.rs"]
mod replay_tests;

use super::*;
use crate::{
    env::{GLOBAL_DIM, TIER_DIM, WEIGHT_FRACTION_INDEX},
    model::GemstoneSetAttentionNetwork,
    training::{ModelShape, PpoConfig, burn_recovery_optimizer::captured_moments},
};
use burn::{
    module::{Module, ModuleVisitor, Param},
    optim::StateSink,
};

const TOLERANCE: f32 = 6.0e-5;
const WEIGHT_TOLERANCE: f32 = 2.0e-4;

struct Samples {
    states: Vec<Vec<f32>>,
    tiers: Vec<usize>,
    free: Vec<Vec<bool>>,
    sensitivities: Vec<Vec<[f32; N_COMPONENTS]>>,
    slopes: Vec<Vec<f32>>,
    actions: Vec<Vec<f32>>,
    rejected: Vec<bool>,
    gains: Vec<f32>,
}

impl Samples {
    fn new(rows: usize, tiers: impl Fn(usize) -> usize) -> Self {
        let tiers: Vec<_> = (0..rows).map(tiers).collect();
        Self {
            states: tiers
                .iter()
                .enumerate()
                .map(|(i, &n)| {
                    let mut state = vec![0.0; GLOBAL_DIM + n * TIER_DIM];
                    state[i % 12] = i as f32 * 0.001;
                    state[WEIGHT_FRACTION_INDEX] = 0.6;
                    state[WEIGHT_FRACTION_INDEX + 1] = 0.4;
                    for k in 0..n {
                        let tier = GLOBAL_DIM + k * TIER_DIM;
                        state[tier] = 0.1 * (k % 9) as f32;
                        state[tier + 1] = 0.07 * (i % 5) as f32;
                        state[tier + MOBILITY_INDEX] = 1.0;
                    }
                    state
                })
                .collect(),
            free: tiers.iter().map(|&n| vec![true; n]).collect(),
            sensitivities: tiers
                .iter()
                .map(|&n| vec![[f32::NAN; N_COMPONENTS]; n])
                .collect(),
            slopes: tiers.iter().map(|&n| vec![f32::NAN; n]).collect(),
            actions: tiers.iter().map(|&n| vec![f32::NAN; n]).collect(),
            rejected: vec![false; rows],
            gains: vec![f32::NAN; rows],
            tiers,
        }
    }

    fn uneven() -> Self {
        let mut fixture = Self::new(13, |i| 1 + (3 * i) % 8);
        fixture.sensitivities[0][0][0] = 0.4;
        fixture.sensitivities[0][0][1] = -1.7;
        fixture.sensitivities[1][1][0] = 0.15;
        fixture.sensitivities[12][2][0] = -0.5;
        fixture.gains[11] = 0.6;
        fixture.gains[12] = 3.0;

        for (row, value) in [(2, 0.0), (3, 0.1), (4, 3.0e-7), (5, 2.0e-6)] {
            fixture.actions[row].fill(0.0);
            fixture.actions[row][0] = value;
        }
        for (row, value) in [(6, -0.5), (7, 2.0e-7)] {
            fixture.actions[row].fill(0.0);
            fixture.actions[row][0] = value;
            fixture.rejected[row] = true;
            fixture.gains[row] = 0.0;
        }
        fixture
    }

    fn batch(&self) -> ImitationBatch<'_> {
        ImitationBatch {
            states: &self.states,
            n_tiers: &self.tiers,
            free_tiers: &self.free,
            sensitivities: &self.sensitivities,
            score_slopes: &self.slopes,
            action_targets: &self.actions,
            rejected_actions: &self.rejected,
            oracle_gain: &self.gains,
        }
    }
}

#[test]
fn profile_action_rows_require_an_active_committed_action_objective() {
    let mut samples = Samples::new(2, |_| 1);
    samples.actions[0][0] = 0.4;
    samples.sensitivities[1][0][0] = 0.7;
    let config = ImitationConfig {
        mini_batch_size: 1,
        updates_per_round: 0,
        epochs_per_round: 1,
        action_coeff: 0.0,
        cosine_coeff: 0.0,
        ..ImitationConfig::default()
    };
    let mut trainer = trainer(Device::flex(), 1);
    let inactive = trainer
        .train_imitation_epochs(&samples.batch(), &config)
        .unwrap();
    assert_eq!(inactive.attempted_minibatches, 2);
    assert_eq!(inactive.unsupported_minibatches, 1);
    assert_eq!(inactive.updates, 1);
    assert_eq!(inactive.action_samples, 1);
    assert_eq!(inactive.applied_action_samples, 0);
    let active = ImitationConfig {
        action_coeff: 1.0,
        ..config
    };
    let measured = trainer
        .train_imitation_epochs(&samples.batch(), &active)
        .unwrap();
    assert_eq!(measured.updates, 2);
    assert_eq!(measured.action_samples, 1);
    assert_eq!(measured.applied_action_samples, 1);
}

fn trainer(device: Device, max_tiers: usize) -> BurnTrainer {
    let shape = ModelShape {
        d_global: GLOBAL_DIM,
        d_tier: TIER_DIM,
        d_model: 8,
        num_heads: 2,
        num_layers: 1,
        max_tiers,
    };
    let ppo = PpoConfig {
        weight_decay: 0.01,
        ..PpoConfig::default()
    };
    let mut trainer = BurnTrainer::new(shape, ppo, device).unwrap().with_seed(19);
    let initial = GemstoneSetAttentionNetwork::new(TIER_DIM, GLOBAL_DIM, 8, 2, 1, 21).unwrap();
    trainer.load_weights(&initial).unwrap();
    trainer
}

fn config() -> ImitationConfig {
    ImitationConfig {
        mini_batch_size: 13,
        updates_per_round: 1,
        max_grad_norm: 0.03,
        lr_schedule: LrSchedule::Linear { total_updates: 12 },
        lr_floor: 0.1,
        ..ImitationConfig::default()
    }
}

fn source_row_bytes(tiers: usize) -> usize {
    size_of::<f32>() * (GLOBAL_DIM + tiers * (TIER_DIM + 2 * N_COMPONENTS + 3) + 3)
}

#[test]
fn plans_enforce_the_source_bound_at_exact_fit_one_over_and_partial_tails() {
    assert_eq!(source_row_bytes(128), 220_448);
    for tiers in [1, 2, 4, 8, 16, 32, 64, 128] {
        let row_bytes = source_row_bytes(tiers);
        let capacity = PREPARED_ROUND_BUDGET_BYTES / row_bytes;
        for count in [1, 64, 128, capacity, capacity + 1, 256, 512, 1024] {
            let plan = SlicePlan::new(
                GLOBAL_DIM,
                TIER_DIM,
                tiers,
                PREPARED_ROUND_BUDGET_BYTES,
                size_of::<f32>(),
            )
            .unwrap();
            let order: Vec<_> = (0..count).rev().collect();
            let slices: Vec<_> = plan.slices(&order).collect();
            for (ordinals, shape) in &slices {
                assert!(shape.rows >= ordinals.len());
                assert_eq!(shape.tiers, tiers);
                assert_eq!(shape.source_bytes, shape.rows * row_bytes);
                assert!(shape.source_bytes <= PREPARED_ROUND_BUDGET_BYTES);
            }
            assert_eq!(
                slices
                    .iter()
                    .flat_map(|(rows, _)| rows.iter().copied())
                    .collect::<Vec<_>>(),
                order
            );
            assert_eq!(slices.len(), count.div_ceil(capacity));
        }
    }
    let bytes = source_row_bytes(128);
    assert!(matches!(
        SlicePlan::new(GLOBAL_DIM, TIER_DIM, 128, bytes - 1, size_of::<f32>()),
        Err(TrainError::ShapeMismatch(_))
    ));
    assert!(matches!(
        SlicePlan::new(usize::MAX, TIER_DIM, 128, bytes, size_of::<f32>()),
        Err(TrainError::ShapeMismatch(_))
    ));
    let plan = SlicePlan::new(GLOBAL_DIM, TIER_DIM, 128, bytes, size_of::<f32>()).unwrap();
    let shapes: Vec<_> = plan
        .slices(&[3, 0])
        .map(|(idx, shape)| (idx[0], shape.source_bytes))
        .collect();
    assert_eq!(shapes, [(3, bytes), (0, bytes)]);
    assert!(matches!(
        SlicePlan::new(GLOBAL_DIM, TIER_DIM, 128, bytes, size_of::<f64>()),
        Err(TrainError::ShapeMismatch(_))
    ));
}

fn close(a: &[f32], b: &[f32], tolerance: f32) {
    assert_eq!(a.len(), b.len());
    for (index, (&a, &b)) in a.iter().zip(b).enumerate() {
        assert!(a.is_finite() && b.is_finite());
        assert!(
            (a - b).abs() <= tolerance * a.abs().max(b.abs()).max(1.0),
            "entry {index}: {a} versus {b}"
        );
    }
}

struct ReadParameters<'a> {
    gradients: Option<&'a GradientsParams>,
    tensors: Vec<Option<Vec<f32>>>,
}

impl ModuleVisitor for ReadParameters<'_> {
    fn visit_float<const D: usize>(&mut self, parameter: &Param<Tensor<D>>) {
        let tensor = self.gradients.map_or_else(
            || Some(parameter.val()),
            |gradients| gradients.get::<D>(parameter.id),
        );
        self.tensors
            .push(tensor.map(|tensor| host_vec(tensor).unwrap()));
    }
}

fn parameters(
    model: &BurnSetAttention,
    gradients: Option<&GradientsParams>,
) -> Vec<Option<Vec<f32>>> {
    let mut reader = ReadParameters {
        gradients,
        tensors: Vec::new(),
    };
    model.visit(&mut reader);
    reader.tensors
}

fn compare_parameters(a: Vec<Option<Vec<f32>>>, b: Vec<Option<Vec<f32>>>, tolerance: f32) {
    assert_eq!(a.len(), b.len());
    for (left, right) in a.into_iter().zip(b) {
        match (left, right) {
            (Some(a), Some(b)) => close(&a, &b, tolerance),
            (None, None) => {}
            _ => panic!("gradient presence differs"),
        }
    }
}

fn compare_moments(a: StateSink, b: StateSink, tolerance: f32) {
    assert_eq!(format!("{:?}", a.scalars), format!("{:?}", b.scalars));
    assert_ne!(a.tensors.len(), 0);
    assert_eq!(a.tensors.len(), b.tensors.len());
    for ((a_key, a), (b_key, b)) in a.tensors.into_iter().zip(b.tensors) {
        assert_eq!(a_key, b_key);
        assert_eq!(a.shape(), b.shape());
        assert_eq!(a.dtype(), b.dtype());
        close(
            &a.try_to_vec::<f32>().unwrap(),
            &b.try_to_vec::<f32>().unwrap(),
            tolerance,
        );
    }
}

fn loss_values(terms: LossTerms) -> Vec<f32> {
    host_vec(Tensor::cat(
        vec![
            terms.total,
            terms.sens_huber,
            terms.sens_mse,
            terms.cosine,
            terms.direction,
            terms.positive_action,
            terms.rejected_direction,
            terms.action_loss,
            terms.gain_loss,
        ],
        0,
    ))
    .unwrap()
}

fn slice_terms(
    trainer: &BurnTrainer,
    packed: PackedImitation,
    config: &ImitationConfig,
    support: Option<LossSupport>,
) -> Vec<f32> {
    let out = trainer
        .model
        .forward(packed.tiers, packed.globals, packed.mask);
    let zero = zero_baseline_terms(&packed.labels, config, support);
    let terms = imitation_terms(out, packed.labels, config, support);
    let mut values = loss_values(terms);
    values.extend(loss_values(zero));
    values
}

fn support_from_unsplit_masks(labels: &LabelTensors) -> LossSupport {
    let action = ActionLabels::new(
        labels.action_target.clone(),
        labels.action_mask.clone(),
        labels.rejected.clone(),
    );
    let mut support = LossSupport {
        sens_mse: host_vec(labels.sens_mask.clone().sum()).unwrap()[0] as usize,
        sens_huber: host_vec(
            labels
                .sens_mask
                .clone()
                .sum_dim(1)
                .sum_dim(2)
                .clamp(0.0, 1.0)
                .sum(),
        )
        .unwrap()[0] as usize,
        gain: host_vec(labels.gain_mask.clone().sum()).unwrap()[0] as usize,
        ..LossSupport::default()
    };
    support
        .include_device_actions(&action, labels.gain_mask.dims()[0])
        .unwrap();
    support
}

fn assert_uneven_support(support: LossSupport) {
    assert_eq!(
        support,
        LossSupport {
            sens_mse: 4,
            sens_huber: 3,
            positive_action: 4,
            cosine: 2,
            direction: 3,
            rejected_direction: 1,
            gain: 2,
        }
    );
}

#[test]
fn uneven_slices_keep_each_term_full_gradients_and_single_clipped_adam_step() {
    let fixture = Samples::uneven();
    let batch = fixture.batch();
    let order: Vec<_> = (0..batch.len()).collect();
    let config = config();
    let mut sliced = trainer(Device::flex(), 8);
    let mut full = trainer(Device::flex(), 8);
    full.model = sliced.model.clone();
    let plan = sliced
        .imitation_plan(&batch, &order, 3 * source_row_bytes(8))
        .unwrap();
    let mut stages = ImitationStageDiagnostics::default();
    let support = sliced
        .logical_support(&batch, &order, plan, &mut stages)
        .unwrap();
    let packed = full.pack_imitation(&batch, &order);
    assert_eq!(support, support_from_unsplit_masks(&packed.labels));
    assert_uneven_support(support);
    let reference = slice_terms(&full, packed, &config, None);
    let mut terms = vec![0.0; reference.len()];
    for (rows, shape) in plan.slices(&order) {
        let packed = sliced.pack_imitation_slice(&batch, rows, shape);
        let figures = slice_terms(&sliced, packed, &config, Some(support));
        for (total, part) in terms.iter_mut().zip(figures) {
            *total += part;
        }
    }
    close(&terms, &reference, TOLERANCE);

    let mut round = RoundStats::default();
    let pending = sliced
        .pending_imitation_batch(&batch, &order, &config, plan, &mut round, |_| Ok(()))
        .unwrap();
    let PendingBatch::Ready(_, grads) = pending else {
        panic!("split batch lacked valid gradients")
    };
    let mut full_stages = ImitationStageDiagnostics::default();
    let (_, full_grads) = full
        .slice_gradients(
            full.pack_imitation(&batch, &order),
            &config,
            None,
            &mut full_stages,
            ImitationMemorySample::default(),
        )
        .unwrap()
        .unwrap();
    compare_parameters(
        parameters(&sliced.model, Some(&grads)),
        parameters(&full.model, Some(&full_grads)),
        TOLERANCE,
    );
    let (clipped, norm) =
        clip_global_grad_norm(grads, &sliced.model, config.max_grad_norm).unwrap();
    let (full_clipped, full_norm) =
        clip_global_grad_norm(full_grads, &full.model, config.max_grad_norm).unwrap();
    assert!(norm > config.max_grad_norm && full_norm > config.max_grad_norm);
    compare_parameters(
        parameters(&sliced.model, Some(&clipped)),
        parameters(&full.model, Some(&full_clipped)),
        TOLERANCE,
    );

    let pending = sliced
        .pending_imitation_batch(&batch, &order, &config, plan, &mut round, |_| Ok(()))
        .unwrap();
    let actual = sliced
        .finish_imitation_batch(pending, &config, &mut round.stages)
        .unwrap()
        .stepped()
        .unwrap();
    let packed = full.pack_imitation(&batch, &order);
    let expected = full
        .reference_update(packed, &config)
        .unwrap()
        .stepped()
        .unwrap();
    close(
        &[actual.loss as f32, actual.grad_norm as f32],
        &[expected.loss as f32, expected.grad_norm as f32],
        TOLERANCE,
    );
    assert_eq!((sliced.update_count(), full.update_count()), (1, 1));
    compare_parameters(
        parameters(&sliced.model, None),
        parameters(&full.model, None),
        WEIGHT_TOLERANCE,
    );
    compare_moments(
        captured_moments(&sliced),
        captured_moments(&full),
        TOLERANCE,
    );
}

#[test]
fn late_nonfinite_or_transfer_error_discards_the_entire_logical_step() {
    let mut fixture = Samples::uneven();
    let order: Vec<_> = (0..13).collect();
    let cfg = config();
    let mut model = trainer(Device::flex(), 8);
    model
        .train_imitation_epochs(&fixture.batch(), &cfg)
        .unwrap();
    let before = parameters(&model.model, None);
    let moments = captured_moments(&model);
    let plan = model
        .imitation_plan(&fixture.batch(), &order, 3 * source_row_bytes(8))
        .unwrap();

    let mut round = RoundStats::default();
    let mut completed = 0;
    let result =
        model.pending_imitation_batch(&fixture.batch(), &order, &cfg, plan, &mut round, |index| {
            completed = index + 1;
            if completed == 5 {
                return Err(TrainError::Tensor(
                    "injected final-slice transfer failure".into(),
                ));
            }
            Ok(())
        });
    assert!(matches!(result, Err(TrainError::Tensor(msg)) if msg.contains("injected")));
    assert_eq!(completed, 5);
    assert_eq!(model.update_count(), 1);
    compare_parameters(parameters(&model.model, None), before.clone(), 0.0);
    compare_moments(captured_moments(&model), moments, 0.0);

    let moments = captured_moments(&model);
    fixture.sensitivities[12][0][0] = f32::MAX;
    let mut completed = 0;
    let pending = model
        .pending_imitation_batch(&fixture.batch(), &order, &cfg, plan, &mut round, |index| {
            completed = index + 1;
            Ok(())
        })
        .unwrap();
    assert_eq!(completed, 4, "only the final slice is poisoned");
    let outcome = model
        .finish_imitation_batch(pending, &cfg, &mut round.stages)
        .unwrap();
    assert!(matches!(outcome, MinibatchOutcome::NonFinite));
    assert_eq!(model.update_count(), 1);
    compare_parameters(parameters(&model.model, None), before, 0.0);
    compare_moments(captured_moments(&model), moments, 0.0);
}

#[test]
fn reshuffled_epochs_keep_draws_and_one_step_per_batch_across_partial_tails() {
    let mut fixture = Samples::new(23, |i| 7 + i % 2);
    fixture.gains.fill(0.7);
    let batch = fixture.batch();
    let cfg = ImitationConfig {
        mini_batch_size: 9,
        updates_per_round: 0,
        epochs_per_round: 3,
        ..config()
    };
    let mut sliced = trainer(Device::flex(), 8);
    let mut full = trainer(Device::flex(), 8);
    full.model = sliced.model.clone();
    let metrics = sliced
        .train_imitation_with_budget(&batch, &cfg, 3 * source_row_bytes(8))
        .unwrap();
    let reference = full.train_imitation_epochs(&batch, &cfg).unwrap();
    assert_eq!(
        (
            metrics.attempted_minibatches,
            metrics.updates,
            metrics.unsupported_minibatches
        ),
        (9, 9, 0)
    );
    assert_eq!(metrics.stages.applied_rows, 69);
    assert_eq!(metrics.stages.max_minibatch_rows, 9);
    assert_eq!(metrics.stages.max_prepared_rows, 3);
    assert_eq!(metrics.stages.prepared_windows, 24);
    assert_eq!(
        sliced.shuffle.next_index(100_000),
        full.shuffle.next_index(100_000)
    );
    close(
        &[metrics.loss, metrics.grad_norm],
        &[reference.loss, reference.grad_norm],
        TOLERANCE,
    );
    compare_parameters(
        parameters(&sliced.model, None),
        parameters(&full.model, None),
        WEIGHT_TOLERANCE,
    );
    compare_moments(
        captured_moments(&sliced),
        captured_moments(&full),
        TOLERANCE,
    );
}

struct Checkpoint(std::path::PathBuf);

impl Checkpoint {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "pleochroma-imitation-split-{}-{id}",
            std::process::id()
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Checkpoint {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn restored_split_adam_and_sampler_continue_like_uninterrupted_and_unsplit_runs() {
    let fixture = Samples::uneven();
    let batch = fixture.batch();
    let cfg = ImitationConfig {
        mini_batch_size: 10,
        updates_per_round: 2,
        ..config()
    };
    let cap = 3 * source_row_bytes(8);
    let mut split = trainer(Device::flex(), 8);
    let mut full = trainer(Device::flex(), 8);
    full.model = split.model.clone();
    split
        .train_imitation_with_budget(&batch, &cfg, cap)
        .unwrap();
    full.train_imitation_epochs(&batch, &cfg).unwrap();
    let checkpoint = Checkpoint::new();
    split.save_training_state(&checkpoint.0).unwrap();
    let mut restored = trainer(Device::flex(), 8);
    restored.restore_training_state(&checkpoint.0).unwrap();
    compare_moments(captured_moments(&split), captured_moments(&restored), 0.0);

    let uninterrupted = split
        .train_imitation_with_budget(&batch, &cfg, cap)
        .unwrap();
    let resumed = restored
        .train_imitation_with_budget(&batch, &cfg, cap)
        .unwrap();
    let reference = full.train_imitation_epochs(&batch, &cfg).unwrap();
    assert_eq!(
        (uninterrupted.updates, resumed.updates, reference.updates),
        (2, 2, 2)
    );
    assert_eq!(
        (
            split.update_count(),
            restored.update_count(),
            full.update_count()
        ),
        (4, 4, 4)
    );
    assert_eq!(split.schedule_position(), restored.schedule_position());
    assert_eq!(split.schedule_position(), full.schedule_position());
    assert_eq!(split.shuffle, restored.shuffle);
    assert_eq!(split.shuffle, full.shuffle);
    close(
        &[uninterrupted.loss, uninterrupted.grad_norm],
        &[resumed.loss, resumed.grad_norm],
        0.0,
    );
    close(
        &[uninterrupted.loss, uninterrupted.grad_norm],
        &[reference.loss, reference.grad_norm],
        TOLERANCE,
    );
    compare_parameters(
        parameters(&split.model, None),
        parameters(&restored.model, None),
        0.0,
    );
    compare_moments(captured_moments(&split), captured_moments(&restored), 0.0);
    compare_parameters(
        parameters(&split.model, None),
        parameters(&full.model, None),
        WEIGHT_TOLERANCE,
    );
    compare_moments(captured_moments(&split), captured_moments(&full), TOLERANCE);
}

#[test]
fn unsupported_selected_batches_are_counted_and_an_all_zero_direction_round_does_not_draw() {
    let mut fixture = Samples::new(6, |_| 2);
    fixture
        .actions
        .iter_mut()
        .for_each(|actions| actions.fill(0.0));
    let cfg = ImitationConfig {
        mini_batch_size: 3,
        updates_per_round: 0,
        epochs_per_round: 1,
        action_coeff: 0.0,
        ..config()
    };
    let mut model = trainer(Device::flex(), 2);
    let mut expected = model.shuffle.clone();
    let skipped = model
        .train_imitation_epochs(&fixture.batch(), &cfg)
        .unwrap();
    assert_eq!(skipped, ImitationMetrics::default());
    assert_eq!(model.shuffle, expected);

    let mut order: Vec<_> = (0..fixture.states.len()).collect();
    expected.shuffle(&mut order);
    fixture.gains[order[5]] = 0.7;
    let metrics = model
        .train_imitation_with_budget(&fixture.batch(), &cfg, source_row_bytes(2))
        .unwrap();
    assert_eq!(
        (
            metrics.attempted_minibatches,
            metrics.unsupported_minibatches
        ),
        (2, 1)
    );
    assert_eq!((metrics.updates, metrics.skipped_minibatches), (1, 0));
    assert_eq!(model.shuffle, expected);
}

#[test]
fn action_norm_boundary_support_matches_device_masks_across_slice_shapes() {
    let mut fx = Samples::new(9, |_| 8);
    let pivot = NORM_SQ_EPS.sqrt();
    let near = [
        f32::from_bits(pivot.to_bits() - 2),
        pivot,
        f32::from_bits(pivot.to_bits() + 2),
    ];
    for (row, value) in near.into_iter().chain(near).enumerate() {
        fx.actions[row].fill(0.0);
        fx.actions[row][0] = value;
        if row >= 3 {
            fx.rejected[row] = true;
            fx.gains[row] = 0.0;
        }
    }
    let batch = fx.batch();
    let model = trainer(Device::flex(), 8);
    let order: Vec<_> = (0..batch.len()).collect();
    let full = model.pack_imitation(&batch, &order);
    let reference = support_from_unsplit_masks(&full.labels);
    assert_eq!(reference.positive_action, 3);
    assert_eq!(reference.direction, 3);
    assert!((1..=2).contains(&reference.cosine));
    assert_eq!(reference.rejected_direction, reference.cosine);
    for capacity in [1, 2, 4] {
        let plan = model
            .imitation_plan(&batch, &order, capacity * source_row_bytes(8))
            .unwrap();
        let support = model
            .logical_support(
                &batch,
                &order,
                plan,
                &mut ImitationStageDiagnostics::default(),
            )
            .unwrap();
        assert_eq!(support, reference);
    }
}

#[test]
fn impossible_source_row_fails_before_sampler_or_optimizer_state_changes() {
    let fixture = Samples::uneven();
    let batch = fixture.batch();
    let cfg = config();
    let mut model = trainer(Device::flex(), 8);
    model.train_imitation_epochs(&batch, &cfg).unwrap();
    let shuffle = model.shuffle.clone();
    let before = parameters(&model.model, None);
    let moments = captured_moments(&model);
    let result = model.train_imitation_with_budget(&batch, &cfg, source_row_bytes(8) - 1);
    assert!(
        matches!(result, Err(TrainError::ShapeMismatch(message)) if message.contains("source row"))
    );
    assert_eq!(model.shuffle, shuffle);
    assert_eq!(model.update_count(), 1);
    compare_parameters(parameters(&model.model, None), before, 0.0);
    compare_moments(captured_moments(&model), moments, 0.0);
}

fn documented_number<T: std::str::FromStr>(text: &str, prefix: &str, suffix: &str) -> T
where
    T::Err: std::fmt::Debug,
{
    let (value, _) = text
        .split_once(prefix)
        .expect("documented phrase")
        .1
        .split_once(suffix)
        .expect("documented number terminator");
    value
        .replace(',', "")
        .parse::<T>()
        .expect("documented number")
}

/// DOC-05: the imitation memory contract in `IMITATION.md` matches the production slice layout.
#[test]
fn imitation_memory_documentation_matches_production() {
    const GUIDE: &str = include_str!("../../../../apps/pleochroma-trainer/IMITATION.md");
    let guide = GUIDE.split_whitespace().collect::<Vec<_>>().join(" ");

    assert_eq!(PREPARED_ROUND_BUDGET_BYTES, 33_554_432);
    let plan = SlicePlan::new(
        GLOBAL_DIM,
        TIER_DIM,
        128,
        PREPARED_ROUND_BUDGET_BYTES,
        size_of::<f32>(),
    )
    .unwrap();
    let order: Vec<_> = (0..256).rev().collect();
    let slices: Vec<_> = plan.slices(&order).collect();
    let payloads: Vec<_> = slices.iter().map(|(_, shape)| shape.source_bytes).collect();
    assert_eq!(payloads, [33_508_096, 28_217_344]);
    let row_bytes = size_of::<f32>() * (GLOBAL_DIM + 128 * (TIER_DIM + 2 * N_COMPONENTS + 3) + 3);
    assert_eq!(row_bytes, 220_448);
    let single: Vec<_> = plan
        .slices(&[0])
        .map(|(_, shape)| shape.source_bytes)
        .collect();
    assert_eq!(single, [220_448]);

    assert_eq!(
        documented_number::<usize>(&guide, "One physical upload uses at most ", " MiB"),
        PREPARED_ROUND_BUDGET_BYTES / (1024 * 1024),
    );
    assert_eq!(
        documented_number::<usize>(&guide, "MiB (", " bytes)"),
        PREPARED_ROUND_BUDGET_BYTES
    );
    assert_eq!(
        documented_number::<usize>(&guide, "at f32 and 128 tiers, a row is ", " bytes"),
        row_bytes
    );
    assert_eq!(
        documented_number::<usize>(&guide, "A 256-row mini-batch would need ", " bytes"),
        256 * row_bytes
    );
    let documented_mib: f64 = documented_number(&guide, "bytes (about ", " MiB)");
    assert_eq!(
        ((256 * row_bytes) as f64 * 100.0 / 1_048_576.0).round() / 100.0,
        documented_mib
    );
    assert_eq!(
        documented_number::<usize>(&guide, "Capacity is ", " rows"),
        152
    );
    assert_eq!(slices[0].0.len(), 152);
    assert_eq!(slices[0].1.rows, 152);
    assert_eq!(slices[1].0.len(), 104);
    assert_eq!(slices[1].1.rows, 128);
    assert!(!plan.is_split(152));
    assert!(plan.is_split(153));
    assert_eq!(
        documented_number::<usize>(&guide, "so the learner sends ", " real rows and then "),
        slices[0].0.len()
    );
    assert_eq!(
        documented_number::<usize>(&guide, "real rows and then ", " real rows padded to "),
        slices[1].0.len()
    );
    assert_eq!(
        documented_number::<usize>(&guide, " real rows padded to ", "."),
        slices[1].1.rows
    );
    let (first_payload, rest) = guide
        .split_once("Planned payloads are ")
        .expect("guide states the planned payloads")
        .1
        .split_once(" and ")
        .expect("first planned payload");
    let (second_payload, _) = rest.split_once(" bytes").expect("second planned payload");
    let documented_payloads: Vec<usize> = [first_payload, second_payload]
        .into_iter()
        .map(|value| {
            value
                .replace(',', "")
                .parse()
                .expect("documented planned payload")
        })
        .collect();
    assert_eq!(documented_payloads, payloads);
    for sentence in [
        "One physical upload uses at most 32 MiB (33,554,432 bytes) for planned source tensors.",
        "A tail rounds up to a power of two only when the padding fits.",
        "For layout 7 at f32 and 128 tiers, a row is 220,448 bytes. A 256-row mini-batch would need 56,434,688 bytes (about 53.82 MiB) in one upload. Capacity is 152 rows, so the learner sends 152 real rows and then 104 real rows padded to 128. Planned payloads are 33,508,096 and 28,217,344 bytes. Every real row still contributes to the same logical update in sampled order. Gradients accumulate over slices using the logical denominators, with clipping and Adam applied at the logical update boundary.",
    ] {
        assert!(
            guide.contains(sentence),
            "IMITATION.md is missing the memory contract: {sentence}"
        );
    }
}

/// MET-03: repeated epoch draws of one positive-action row add one applied action sample per update.
#[test]
fn repeated_epoch_draws_count_applied_action_samples_while_unique_action_samples_stay_one() {
    let mut samples = Samples::new(1, |_| 1);
    samples.actions[0][0] = 0.4;
    let config = ImitationConfig {
        mini_batch_size: 1,
        updates_per_round: 0,
        epochs_per_round: 2,
        action_coeff: 1.0,
        cosine_coeff: 0.0,
        ..ImitationConfig::default()
    };
    let mut trainer = trainer(Device::flex(), 1);
    let metrics = trainer
        .train_imitation_epochs(&samples.batch(), &config)
        .unwrap();
    assert_eq!(metrics.updates, 2);
    assert_eq!(metrics.attempted_minibatches, 2);
    assert_eq!(metrics.unsupported_minibatches, 0);
    assert_eq!(metrics.applied_action_samples, 2);
    assert_eq!(metrics.action_samples, 1);
}

#[path = "imitation_measure_tests.rs"]
mod measure;
