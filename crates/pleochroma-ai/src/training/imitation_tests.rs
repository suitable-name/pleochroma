//! Tests of the imitation trainer (`imitation.rs`).
//!
//! Fixtures use the CPU device, a small model and the fixture designs' shapes only; nothing needs
//! the design library. Labels come either from hand-built rows or from a fixed teacher network
//! (another seed than the student) so the learning tests have a target that is realisable.

use std::f32::consts::FRAC_1_SQRT_2;

use super::*;
use crate::{
    env::{GLOBAL_DIM, TIER_DIM, WEIGHT_FRACTION_INDEX, direction_from_slopes},
    model::{GemstoneSetAttentionNetwork, Prng},
    training::{
        ModelShape, PpoConfig,
        burn_model::{BurnSetAttention, host_scalar},
    },
};

const MAX_TIERS: usize = 6;
const D_MODEL: usize = 16;
/// The teacher's sensitivities are scaled to a few tenths of a point per degree, like real labels.
const TARGET_SCALE: f32 = 0.5;
/// Balanced weight fractions (the three optical terms only).
const BALANCED: [f32; N_COMPONENTS] = [1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0, 0.0, 0.0, 0.0, 0.0];

/// A label row of the four hand-built components; the tone and shape components are NaN.
fn component_row(values: [f32; 4]) -> [f32; N_COMPONENTS] {
    std::array::from_fn(|c| values.get(c).copied().unwrap_or(f32::NAN))
}

fn shape(max_tiers: usize) -> ModelShape {
    ModelShape {
        d_tier: TIER_DIM,
        d_global: GLOBAL_DIM,
        d_model: D_MODEL,
        num_heads: 4,
        num_layers: 2,
        max_tiers,
    }
}

fn network(seed: u64) -> GemstoneSetAttentionNetwork {
    GemstoneSetAttentionNetwork::new(TIER_DIM, GLOBAL_DIM, D_MODEL, 4, 2, seed).unwrap()
}

/// A CPU trainer holding the weights of network seed 5; `shuffle_seed` drives the mini-batch order.
fn trainer(max_tiers: usize, shuffle_seed: u64) -> BurnTrainer {
    let mut trainer = BurnTrainer::new_cpu(shape(max_tiers), PpoConfig::default())
        .unwrap()
        .with_seed(shuffle_seed);
    trainer.load_weights(&network(5)).unwrap();
    trainer
}

fn export(trainer: &BurnTrainer) -> GemstoneSetAttentionNetwork {
    trainer.model.export_to_set_attention().unwrap()
}

/// `count` random states with the Balanced weight fractions; sample `i` has
/// `2 + i % (max_tiers - 1)` real tiers and zero padding after them.
fn random_states(count: usize, max_tiers: usize, seed: u64) -> (Vec<Vec<f32>>, Vec<usize>) {
    let mut rng = Prng::new(seed);
    let mut states = Vec::with_capacity(count);
    let mut n_tiers = Vec::with_capacity(count);
    for i in 0..count {
        let real = 2 + i % (max_tiers - 1);
        let mut row: Vec<f32> = (0..GLOBAL_DIM).map(|_| rng.next_signed_f32()).collect();
        row[WEIGHT_FRACTION_INDEX..WEIGHT_FRACTION_INDEX + N_COMPONENTS].copy_from_slice(&BALANCED);
        for slot in 0..max_tiers {
            let live = slot < real;
            let start = row.len();
            row.extend((0..TIER_DIM).map(|_| if live { rng.next_signed_f32() } else { 0.0 }));
            if live {
                row[start + crate::env::MOBILITY_INDEX] = 1.0;
            }
        }
        states.push(row);
        n_tiers.push(real);
    }
    (states, n_tiers)
}

/// The sensitivities (`[count * max_tiers * N_COMPONENTS]`) and gains (`[count]`) a fixed teacher
/// network predicts for `states`.
fn teacher_outputs(
    states: &[Vec<f32>],
    n_tiers: &[usize],
    max_tiers: usize,
    seed: u64,
) -> (Vec<f32>, Vec<f32>) {
    let device = Device::flex();
    let teacher = BurnSetAttention::from_set_attention(&network(seed), &device).unwrap();
    let count = states.len();
    let (mut globals, mut tiers, mut mask) = (Vec::new(), Vec::new(), Vec::new());
    for (state, &real) in states.iter().zip(n_tiers) {
        globals.extend_from_slice(&state[..GLOBAL_DIM]);
        tiers.extend_from_slice(&state[GLOBAL_DIM..]);
        mask.extend((0..max_tiers).map(|slot| flag(slot < real)));
    }
    let out = teacher.forward(
        Tensor::<3>::from_data(
            TensorData::new(tiers, [count, max_tiers, TIER_DIM]),
            &device,
        ),
        Tensor::<2>::from_data(TensorData::new(globals, [count, GLOBAL_DIM]), &device),
        Tensor::<2>::from_data(TensorData::new(mask, [count, max_tiers]), &device),
    );
    (
        host_vec(out.sensitivities).unwrap(),
        host_vec(out.gain).unwrap(),
    )
}

/// Owned data behind an [`ImitationBatch`].
struct Fixture {
    states: Vec<Vec<f32>>,
    n_tiers: Vec<usize>,
    free_tiers: Vec<Vec<bool>>,
    sensitivities: Vec<Vec<[f32; N_COMPONENTS]>>,
    score_slopes: Vec<Vec<f32>>,
    action_targets: Vec<Vec<f32>>,
    oracle_gain: Vec<f32>,
}

impl Fixture {
    fn batch(&self) -> ImitationBatch<'_> {
        ImitationBatch {
            states: &self.states,
            n_tiers: &self.n_tiers,
            free_tiers: &self.free_tiers,
            sensitivities: &self.sensitivities,
            score_slopes: &self.score_slopes,
            action_targets: &self.action_targets,
            oracle_gain: &self.oracle_gain,
            rejected_actions: &[],
        }
    }

    /// Valid shapes, every tier free, every label missing (NaN).
    fn blank(count: usize, max_tiers: usize) -> Self {
        let (states, n_tiers) = random_states(count, max_tiers, 21);
        Self {
            free_tiers: n_tiers.iter().map(|&n| vec![true; n]).collect(),
            sensitivities: n_tiers
                .iter()
                .map(|&n| vec![[f32::NAN; N_COMPONENTS]; n])
                .collect(),
            score_slopes: n_tiers.iter().map(|&n| vec![f32::NAN; n]).collect(),
            action_targets: n_tiers.iter().map(|&n| vec![f32::NAN; n]).collect(),
            oracle_gain: vec![f32::NAN; count],
            states,
            n_tiers,
        }
    }

    /// Labels from a fixed teacher network of `teacher_seed`: the sensitivities are its (scaled)
    /// head outputs, the score slope of a tier is their Balanced composition, and the gain is its
    /// gain head.
    fn from_teacher(count: usize, max_tiers: usize, teacher_seed: u64) -> Self {
        let mut fx = Self::blank(count, max_tiers);
        let (sens, gains) = teacher_outputs(&fx.states, &fx.n_tiers, max_tiers, teacher_seed);
        for (i, gain) in gains.iter().enumerate().take(count) {
            let fractions =
                &fx.states[i][WEIGHT_FRACTION_INDEX..WEIGHT_FRACTION_INDEX + N_COMPONENTS];
            let rows: Vec<[f32; N_COMPONENTS]> = (0..fx.n_tiers[i])
                .map(|slot| {
                    let at = (i * max_tiers + slot) * N_COMPONENTS;
                    std::array::from_fn(|c| TARGET_SCALE * sens[at + c])
                })
                .collect();
            fx.score_slopes[i] = rows
                .iter()
                .map(|row| fractions.iter().zip(row).map(|(f, s)| f * s).sum::<f32>())
                .collect();
            fx.action_targets[i] = direction_from_slopes(
                &fx.score_slopes[i]
                    .iter()
                    .copied()
                    .map(Some)
                    .collect::<Vec<_>>(),
            );
            fx.sensitivities[i] = rows;
            fx.oracle_gain[i] = TARGET_SCALE * gain;
        }
        fx
    }

    /// Drop every label of one sample (all NaN).
    fn clear_labels(&mut self, sample: usize) {
        let n = self.n_tiers[sample];
        self.sensitivities[sample] = vec![[f32::NAN; N_COMPONENTS]; n];
        self.score_slopes[sample] = vec![f32::NAN; n];
        self.action_targets[sample] = vec![f32::NAN; n];
        self.oracle_gain[sample] = f32::NAN;
    }
}

/// Two samples (3 and 2 real tiers) padded to 4, covering every masking rule: tier 1 of sample 0
/// is not free, one component is NaN, tier 0 of sample 1 has no label, sample 1 has no gain. Only
/// the first four components are measured; the tone and shape components are NaN throughout.
fn hand_built() -> Fixture {
    let row = |seed: usize| -> Vec<f32> {
        let mut state: Vec<f32> = (0..GLOBAL_DIM + 4 * TIER_DIM)
            .map(|k| ((seed * 100 + k) as f32 * 0.37).sin())
            .collect();
        for slot in 0..4 {
            state[GLOBAL_DIM + slot * TIER_DIM + crate::env::MOBILITY_INDEX] =
                f32::from(slot < if seed == 1 { 3 } else { 2 });
        }
        state
    };
    Fixture {
        states: vec![row(1), row(2)],
        n_tiers: vec![3, 2],
        free_tiers: vec![vec![true, false, true], vec![true, true]],
        sensitivities: vec![
            vec![
                component_row([1.0, 2.0, 3.0, 4.0]),
                component_row([5.0, 6.0, 7.0, 8.0]),
                component_row([0.5, f32::NAN, -1.5, 2.5]),
            ],
            vec![
                [f32::NAN; N_COMPONENTS],
                component_row([0.1, 0.2, 0.3, 0.4]),
            ],
        ],
        score_slopes: vec![vec![-2.0, 4.0, 1.0], vec![f32::NAN, 0.8]],
        action_targets: vec![vec![1.0, 0.0, -0.5], vec![0.0, -1.0]],
        oracle_gain: vec![3.5, f32::NAN],
    }
}

fn assert_close(got: &[f32], want: &[f32], tolerance: f32) {
    assert_eq!(got.len(), want.len(), "{got:?} vs {want:?}");
    for (index, (g, w)) in got.iter().zip(want).enumerate() {
        assert!(
            (g - w).abs() <= tolerance,
            "entry {index}: {g} vs {w} (tolerance {tolerance})"
        );
    }
}

fn shape_message(result: Result<(), TrainError>) -> String {
    match result {
        Err(TrainError::ShapeMismatch(message)) => message,
        other => panic!("expected a shape mismatch, got {other:?}"),
    }
}

fn all_finite(m: &ImitationMetrics) -> bool {
    [
        m.loss,
        m.sens_mse,
        m.cosine,
        m.action_loss,
        m.gain_loss,
        m.zero_loss,
        m.zero_sens,
        m.zero_action,
        m.zero_gain,
        m.grad_norm,
        m.packing_ms,
        m.update_ms,
    ]
    .iter()
    .all(|v| v.is_finite())
}

#[test]
fn older_serialized_imitation_metrics_default_component_support_and_timings() {
    let old = serde_json::json!({
        "loss": 1.0,
        "sens_mse": 2.0,
        "cosine": 0.5,
        "gain_loss": 0.25,
        "grad_norm": 3.0,
        "labelled_tiers": 4,
        "updates": 5,
    });
    let metrics: ImitationMetrics = serde_json::from_value(old).unwrap();
    assert_eq!(metrics.action_loss, 0.0);
    assert_eq!(metrics.action_samples, 0);
    assert_eq!(metrics.objective_revision, 0);
    assert_eq!(metrics.skipped_minibatches, 0);
    assert_eq!(metrics.component_support, [0; N_COMPONENTS]);
    assert_eq!((metrics.packing_ms, metrics.update_ms), (0.0, 0.0));
    assert_eq!(metrics.stages, ImitationStageDiagnostics::default());
    assert_eq!(metrics.attempted_minibatches, 0);
    assert_eq!(metrics.unsupported_minibatches, 0);
    assert_eq!(metrics.zero_loss, 0.0);
    assert_eq!(metrics.zero_sens, 0.0);
    assert_eq!(metrics.zero_action, 0.0);
    assert_eq!(metrics.zero_gain, 0.0);
}

fn metric_core(mut metrics: ImitationMetrics) -> ImitationMetrics {
    metrics.packing_ms = 0.0;
    metrics.update_ms = 0.0;
    metrics.stages = ImitationStageDiagnostics::default();
    metrics
}

fn matrix(values: Vec<f32>, rows: usize, cols: usize) -> Tensor<2> {
    Tensor::<2>::from_data(TensorData::new(values, [rows, cols]), &Device::flex())
}

fn cube(values: Vec<f32>, dims: [usize; 3]) -> Tensor<3> {
    Tensor::<3>::from_data(TensorData::new(values, dims), &Device::flex())
}

/// A one-update config over the whole batch.
fn single_step(batch_len: usize) -> ImitationConfig {
    ImitationConfig {
        mini_batch_size: batch_len,
        epochs_per_round: 1,
        updates_per_round: 0,
        ..ImitationConfig::default()
    }
}

#[path = "imitation_bounded_tests.rs"]
mod bounded_tests;

/// The default config in the full-epoch mode (`updates_per_round == 0`).
fn epoch_config() -> ImitationConfig {
    ImitationConfig {
        updates_per_round: 0,
        ..ImitationConfig::default()
    }
}

/// A bounded-mode config of `updates` mini-batches of `mini_batch` samples.
fn bounded(updates: usize, mini_batch: usize) -> ImitationConfig {
    ImitationConfig {
        mini_batch_size: mini_batch,
        updates_per_round: updates,
        ..ImitationConfig::default()
    }
}

// Configuration

#[test]
fn defaults_are_the_documented_ones() {
    let config = ImitationConfig::default();
    assert_eq!(config.learning_rate, 3e-4);
    assert_eq!(config.lr_floor, 0.0);
    assert_eq!(config.lr_schedule, LrSchedule::Constant);
    assert_eq!(config.mini_batch_size, 256);
    assert_eq!(config.epochs_per_round, 2);
    assert_eq!(config.updates_per_round, 64);
    assert_eq!(config.max_grad_norm, 1.0);
    assert_eq!(config.cosine_coeff, 0.5);
    assert_eq!(config.action_coeff, 1.0);
    assert_eq!(config.gain_coeff, 0.1);
    assert!(config.validate().is_ok());
}

#[test]
fn validate_refuses_every_out_of_range_field() {
    type Damage = fn(&mut ImitationConfig);
    let cases: [(&str, Damage); 18] = [
        ("zero mini-batch", |c| c.mini_batch_size = 0),
        ("zero epochs", |c| c.epochs_per_round = 0),
        ("zero learning rate", |c| c.learning_rate = 0.0),
        ("negative learning rate", |c| c.learning_rate = -1e-3),
        ("NaN learning rate", |c| c.learning_rate = f32::NAN),
        ("negative lr floor", |c| c.lr_floor = -1e-3),
        ("lr floor above one", |c| c.lr_floor = 1.5),
        ("NaN lr floor", |c| c.lr_floor = f32::NAN),
        ("negative cosine coefficient", |c| c.cosine_coeff = -0.1),
        ("NaN cosine coefficient", |c| c.cosine_coeff = f32::NAN),
        ("negative action coefficient", |c| c.action_coeff = -0.1),
        ("NaN action coefficient", |c| c.action_coeff = f32::NAN),
        ("negative gain coefficient", |c| c.gain_coeff = -0.1),
        ("infinite gain coefficient", |c| {
            c.gain_coeff = f32::INFINITY;
        }),
        ("NaN gradient cap", |c| c.max_grad_norm = f32::NAN),
        ("infinite gradient cap", |c| c.max_grad_norm = f32::INFINITY),
        ("zero gradient cap", |c| c.max_grad_norm = 0.0),
        ("empty linear schedule", |c| {
            c.lr_schedule = LrSchedule::Linear { total_updates: 0 };
        }),
    ];
    for (what, damage) in cases {
        let mut config = ImitationConfig::default();
        damage(&mut config);
        assert!(
            matches!(config.validate(), Err(TrainError::InvalidConfig(_))),
            "{what} was accepted"
        );
    }
}

#[test]
fn zero_coefficients_and_a_real_linear_schedule_are_valid() {
    let off = ImitationConfig {
        cosine_coeff: 0.0,
        action_coeff: 0.0,
        gain_coeff: 0.0,
        lr_schedule: LrSchedule::Linear { total_updates: 5 },
        ..ImitationConfig::default()
    };
    assert!(off.validate().is_ok());
}

#[test]
fn config_round_trips_through_json_and_missing_fields_take_the_defaults() {
    let config = ImitationConfig {
        learning_rate: 1e-3,
        lr_schedule: LrSchedule::Linear { total_updates: 50 },
        cosine_coeff: 0.25,
        ..ImitationConfig::default()
    };
    let json = serde_json::to_string(&config).unwrap();
    let back: ImitationConfig = serde_json::from_str(&json).unwrap();
    assert_eq!(back, config);

    let sparse: ImitationConfig = serde_json::from_str(r#"{"learning_rate": 0.001}"#).unwrap();
    assert!((sparse.learning_rate - 0.001).abs() < 1e-9);
    assert_eq!(sparse.mini_batch_size, 256);
    assert_eq!(sparse.gain_coeff, 0.1);
}

// Batch validation

#[test]
fn batch_len_and_emptiness() {
    let three = Fixture::blank(3, MAX_TIERS);
    assert_eq!((three.batch().len(), three.batch().is_empty()), (3, false));
    let none = Fixture::blank(0, MAX_TIERS);
    assert_eq!((none.batch().len(), none.batch().is_empty()), (0, true));
    assert!(
        three
            .batch()
            .validate(GLOBAL_DIM, TIER_DIM, MAX_TIERS)
            .is_ok()
    );
}

#[test]
fn validation_names_the_slice_the_sample_and_the_field() {
    // (text the message must contain, field it must name, damage to a valid 3-sample fixture)
    type Damage = fn(&mut Fixture);
    let cases: [(&str, &str, Damage); 13] = [
        ("batch slices", "n_tiers", |fx| fx.n_tiers.truncate(2)),
        ("batch slices", "free_tiers", |fx| fx.free_tiers.truncate(2)),
        ("batch slices", "sensitivities", |fx| {
            fx.sensitivities.truncate(1);
        }),
        ("batch slices", "score_slopes", |fx| {
            fx.score_slopes.truncate(2);
        }),
        ("batch slices", "action_targets", |fx| {
            fx.action_targets.truncate(2);
        }),
        ("sample 0", "action_targets", |fx| {
            fx.action_targets[0].push(0.0);
        }),
        ("batch slices", "oracle_gain", |fx| {
            fx.oracle_gain.truncate(2);
        }),
        ("sample 1", "states", |fx| fx.states[1].truncate(10)),
        ("sample 2", "n_tiers", |fx| fx.n_tiers[2] = 0),
        ("sample 0", "n_tiers", |fx| fx.n_tiers[0] = MAX_TIERS + 1),
        ("sample 1", "free_tiers", |fx| fx.free_tiers[1].push(true)),
        ("sample 2", "sensitivities", |fx| {
            fx.sensitivities[2].truncate(1);
        }),
        ("sample 0", "score_slopes", |fx| {
            fx.score_slopes[0].push(0.0);
        }),
    ];
    for (place, field, damage) in cases {
        let mut fx = Fixture::blank(3, MAX_TIERS);
        damage(&mut fx);
        let message = shape_message(fx.batch().validate(GLOBAL_DIM, TIER_DIM, MAX_TIERS));
        assert!(
            message.contains(place) && message.contains(field),
            "expected {place} / {field}: {message}"
        );
    }
}

#[test]
fn a_non_finite_state_is_refused_by_sample() {
    let mut fx = Fixture::blank(3, MAX_TIERS);
    fx.states[1][GLOBAL_DIM + 2] = f32::NAN;
    let result = fx.batch().validate(GLOBAL_DIM, TIER_DIM, MAX_TIERS);
    assert!(
        matches!(&result, Err(TrainError::NonFinite(m)) if m.contains("sample 1")),
        "{result:?}"
    );
}

#[path = "imitation_packing_tests.rs"]
mod packing_tests;

// The trainer

#[test]
fn refused_input_never_touches_the_model() {
    let mut trainer = trainer(MAX_TIERS, 1);
    let before = export(&trainer);
    let config = ImitationConfig::default();

    // An invalid config is refused whether or not the batch is empty.
    let bad = ImitationConfig {
        mini_batch_size: 0,
        ..config.clone()
    };
    for fx in [
        Fixture::from_teacher(4, MAX_TIERS, 11),
        Fixture::blank(0, MAX_TIERS),
    ] {
        let result = trainer.train_imitation_epochs(&fx.batch(), &bad);
        assert!(matches!(result, Err(TrainError::InvalidConfig(_))));
    }
    // A malformed sample is named; a batch padded for another tier count is a shape error too.
    let mut fx = Fixture::from_teacher(4, MAX_TIERS, 11);
    fx.sensitivities[2].pop();
    let result = trainer.train_imitation_epochs(&fx.batch(), &config);
    assert!(matches!(&result, Err(TrainError::ShapeMismatch(m)) if m.contains("sample 2")));
    let other = Fixture::from_teacher(4, MAX_TIERS - 1, 11);
    let result = trainer.train_imitation_epochs(&other.batch(), &config);
    assert!(matches!(result, Err(TrainError::ShapeMismatch(_))));

    assert_eq!(trainer.update_count(), 0);
    assert_eq!(export(&trainer), before);
}

#[test]
fn an_empty_or_all_masked_batch_is_a_no_op() {
    // Every label NaN: nothing to learn from. The mini-batches are skipped (an all-zero gradient
    // would still move Adam's weights by its momentum), so there is no update and no change.
    let mut trainer = trainer(MAX_TIERS, 1);
    let before = export(&trainer);
    for count in [0, 8] {
        let fx = Fixture::blank(count, MAX_TIERS);
        let metrics = trainer
            .train_imitation_epochs(&fx.batch(), &ImitationConfig::default())
            .unwrap();
        assert!(metrics.packing_ms.is_finite() && metrics.packing_ms >= 0.0);
        assert!(metrics.update_ms.is_finite() && metrics.update_ms >= 0.0);
        assert_eq!(
            metric_core(metrics),
            ImitationMetrics::default(),
            "{count} samples"
        );
    }
    assert_eq!(trainer.update_count(), 0);
    assert_eq!(export(&trainer), before);
}

#[path = "imitation_behavior_tests.rs"]
mod behavior_tests;

#[cfg(feature = "cuda")]
#[path = "imitation_cuda_tests.rs"]
mod cuda_tests;

#[path = "imitation_action_tests.rs"]
mod action_tests;
