//! Paired comparisons against the same PPO update with the architectural tier width forced.

use super::*;
use crate::{
    env::{N_COMPONENTS, WEIGHT_FRACTION_INDEX},
    training::burn_recovery_optimizer::captured_moments,
};
use burn::optim::StateSink;

#[path = "burn_ppo_bucket_measurement.rs"]
mod measurement;

const CAP: usize = MAX_TIERS_LIMIT;
// Attention and backward reductions may group the same nonzero terms differently at each
// width. Use relative tolerances with an absolute floor for near-zero values.
const TOLERANCE: f32 = 2.0e-4;
// An Adam step uses LR 1e-3 in the comparison. Differences must be well below that step.
// Moments are checked more tightly because the global clip bounds the input to Adam.
const WEIGHT_TOLERANCE: f32 = 5.0e-5;
const MOMENT_TOLERANCE: f32 = 1.0e-5;

fn fixture(counts: &[usize], cap: usize) -> Data {
    let mut d = empty_data();
    for (row, &n) in counts.iter().enumerate() {
        let advantage = if row % 2 == 0 { 0.8 } else { -0.5 };
        d.push_sample(row, n, cap, f32::MAX, advantage);
        d.states[row][WEIGHT_FRACTION_INDEX..WEIGHT_FRACTION_INDEX + N_COMPONENTS].fill(0.0);
        d.states[row][WEIGHT_FRACTION_INDEX] = 1.0;
        d.returns[row] = val(row + 30);
        d.free_tiers[row] = (0..n).map(|k| row % 4 != 3 && k % 3 != 1).collect();
        if row % 2 == 0 {
            d.actions[row].resize(cap, f32::MAX);
        }
        for (k, &free) in d.free_tiers[row].iter().enumerate() {
            if !free {
                d.actions[row][k] = f32::MAX;
            }
        }
    }
    d
}

fn initialize(tr: &mut BurnTrainer, shape: ModelShape) {
    tr.load_weights(&fixture_weights(shape)).unwrap();
}

fn fixture_weights(shape: ModelShape) -> GemstoneSetAttentionNetwork {
    GemstoneSetAttentionNetwork::new(
        shape.d_tier,
        shape.d_global,
        shape.d_model,
        shape.num_heads,
        shape.num_layers,
        367,
    )
    .unwrap()
}

fn assert_close(what: &str, a: &[f32], b: &[f32], tolerance: f32) {
    assert_eq!(a.len(), b.len(), "{what}");
    for (i, (&a, &b)) in a.iter().zip(b).enumerate() {
        assert!(
            a.is_finite()
                && b.is_finite()
                && (a - b).abs() <= tolerance * a.abs().max(b.abs()).max(1.0),
            "{what} [{i}]: {a} versus {b} (tolerance {tolerance})"
        );
    }
}

fn assert_packed(batch: &TrainBatch<'_>, order: &[usize], p: &PackedBatch, width: usize) {
    assert_eq!(p.tiers.dims(), [order.len(), width, DT]);
    let real = host_vec(p.mask.clone()).unwrap();
    let action_mask = host_vec(p.action_mask.clone()).unwrap();
    let actions = host_vec(p.actions.clone()).unwrap();
    assert_eq!(real.len(), order.len() * width);
    assert_eq!(action_mask.len(), real.len());
    assert_eq!(actions.len(), real.len());
    for (row, &sample) in order.iter().enumerate() {
        for k in 0..width {
            let at = row * width + k;
            let is_real = k < batch.n_tiers[sample];
            let is_free = is_real && batch.free_tiers[sample][k];
            assert_eq!(real[at], f32::from(u8::from(is_real)));
            assert_eq!(action_mask[at], f32::from(u8::from(is_free)));
            let action = if is_free {
                batch.actions[sample][k]
            } else {
                0.0
            };
            assert_eq!(actions[at], action);
        }
    }
}

#[test]
fn ppo_bucket_widths_follow_selected_rows_and_clip_to_the_architectural_cap() {
    let tr = BurnTrainer::new_cpu(shape(CAP), PpoConfig::default()).unwrap();
    let counts = [
        1, 2, 3, 7, 8, 9, 15, 16, 17, 31, 32, 33, 63, 64, 65, 127, 128,
    ];
    let expected = [
        1, 2, 4, 8, 8, 16, 16, 16, 32, 32, 32, 64, 64, 64, 128, 128, 128,
    ];
    let data = fixture(&counts, CAP);
    let old = [0.0; 17];
    let batch = data.batch(&old);
    batch.validate(DG, DT, CAP).unwrap();
    for (row, width) in expected.into_iter().enumerate() {
        assert_packed(&batch, &[row], &tr.pack(&batch, &[row]), width);
    }
    assert_eq!(tr.max_tiers, CAP);

    let odd_cap = 33;
    let odd = BurnTrainer::new_cpu(shape(odd_cap), PpoConfig::default()).unwrap();
    let odd_data = fixture(&[33, 3, 31], odd_cap);
    let odd_batch = odd_data.batch(&old[..3]);
    odd_batch.validate(DG, DT, odd_cap).unwrap();
    assert_packed(&odd_batch, &[2, 1], &odd.pack(&odd_batch, &[2, 1]), 32);
    assert_packed(&odd_batch, &[1, 0], &odd.pack(&odd_batch, &[1, 0]), 33);
    assert_eq!(odd.max_tiers, odd_cap);
}

#[test]
fn ppo_bucket_rejects_bad_input_before_collation() {
    let mut tr = BurnTrainer::new_cpu(shape(CAP), PpoConfig::default()).unwrap();
    let mut data = fixture(&[2, 3], CAP);
    let old = [0.0; 2];
    let before = tr.model.export_to_set_attention().unwrap();
    for n in [0, CAP + 1] {
        data.n_tiers[1] = n;
        assert!(matches!(
            tr.train_batch(&data.batch(&old)),
            Err(TrainError::ShapeMismatch(_))
        ));
    }
    data.n_tiers[1] = 3;
    let tail = DG + CAP * DT - 1;
    data.states[1][tail] = f32::NAN;
    assert!(matches!(
        tr.train_batch(&data.batch(&old)),
        Err(TrainError::NonFinite(_))
    ));
    data.states[1][tail] = 0.0;
    data.actions[0][CAP - 1] = f32::INFINITY;
    assert!(matches!(
        tr.train_batch(&data.batch(&old)),
        Err(TrainError::NonFinite(_))
    ));
    data.actions[0].truncate(1);
    assert!(matches!(
        tr.train_batch(&data.batch(&old)),
        Err(TrainError::ShapeMismatch(_))
    ));
    assert_eq!(tr.update_count(), 0);
    assert_eq!(tr.model.export_to_set_attention().unwrap(), before);
}

struct Evaluation {
    mean: Vec<f32>,
    log_std: Vec<f32>,
    value: Vec<f32>,
    log_prob: Vec<f32>,
    entropy: Vec<f32>,
}

fn evaluate(tr: &BurnTrainer, p: PackedBatch, order: &[usize], counts: &[usize]) -> Evaluation {
    let [_, width] = p.actions.dims();
    let out = tr.rollout_model().forward(p.tiers, p.globals, p.mask);
    let (lp, entropy) = masked_log_prob_and_entropy(
        p.actions,
        out.mean.clone(),
        out.log_std.clone(),
        p.action_mask,
    );
    let trim = |values: Vec<f32>| {
        values
            .chunks_exact(width)
            .zip(order)
            .flat_map(|(values, &i)| values[..counts[i]].iter().copied())
            .collect::<Vec<_>>()
    };
    Evaluation {
        mean: trim(host_vec(out.mean).unwrap()),
        log_std: trim(host_vec(out.log_std).unwrap()),
        value: host_vec(out.value).unwrap(),
        log_prob: host_vec(lp).unwrap(),
        entropy: host_vec(entropy).unwrap(),
    }
}

fn assert_forward_parity(actual: &Evaluation, control: &Evaluation) {
    assert_close("policy mean", &actual.mean, &control.mean, TOLERANCE);
    assert_close(
        "policy log std",
        &actual.log_std,
        &control.log_std,
        TOLERANCE,
    );
    assert_close("critic", &actual.value, &control.value, TOLERANCE);
    assert_close(
        "row log probability",
        &actual.log_prob,
        &control.log_prob,
        TOLERANCE,
    );
    assert_close("row entropy", &actual.entropy, &control.entropy, TOLERANCE);
}

struct ReadParameters<'a> {
    gradients: Option<&'a GradientsParams>,
    tensors: Vec<Option<Vec<f32>>>,
}

impl ModuleVisitor for ReadParameters<'_> {
    fn visit_float<const D: usize>(&mut self, param: &Param<Tensor<D>>) {
        let tensor = self.gradients.map_or_else(
            || Some(param.val()),
            |gradients| gradients.get::<D>(param.id),
        );
        self.tensors
            .push(tensor.map(|value| host_vec(value).unwrap()));
    }
}

fn parameters(
    model: &BurnSetAttention,
    gradients: Option<&GradientsParams>,
) -> Vec<Option<Vec<f32>>> {
    let mut visitor = ReadParameters {
        gradients,
        tensors: Vec::new(),
    };
    model.visit(&mut visitor);
    visitor.tensors
}

fn assert_parameters(
    what: &str,
    a: Vec<Option<Vec<f32>>>,
    b: Vec<Option<Vec<f32>>>,
    tolerance: f32,
) {
    assert_eq!(a.len(), b.len(), "{what}");
    for (i, (a, b)) in a.into_iter().zip(b).enumerate() {
        match (a, b) {
            (Some(a), Some(b)) => assert_close(&format!("{what} tensor {i}"), &a, &b, tolerance),
            (None, None) => {}
            _ => panic!("{what} tensor {i}: presence differs"),
        }
    }
}

fn assert_objective_parity(
    actual: &BurnTrainer,
    control: &BurnTrainer,
    batch: &TrainBatch<'_>,
    order: &[usize],
) {
    let a = actual.ppo_objective(actual.pack(batch, order));
    let b = control.ppo_objective(control.pack_at_width(batch, order, CAP));
    assert_close(
        "total loss",
        &host_vec(a.total_loss.clone()).unwrap(),
        &host_vec(b.total_loss.clone()).unwrap(),
        TOLERANCE,
    );
    assert_close(
        "log ratio",
        &host_vec(a.log_ratio).unwrap(),
        &host_vec(b.log_ratio).unwrap(),
        TOLERANCE,
    );
    let a = GradientsParams::from_grads(a.total_loss.backward(), &actual.model);
    let b = GradientsParams::from_grads(b.total_loss.backward(), &control.model);
    assert_parameters(
        "raw gradients",
        parameters(&actual.model, Some(&a)),
        parameters(&control.model, Some(&b)),
        TOLERANCE,
    );
    let (a, an) = clip_global_grad_norm(a, &actual.model, actual.config.max_grad_norm).unwrap();
    let (b, bn) = clip_global_grad_norm(b, &control.model, control.config.max_grad_norm).unwrap();
    assert!(an > actual.config.max_grad_norm && bn > control.config.max_grad_norm);
    assert_parameters(
        "clipped gradients",
        parameters(&actual.model, Some(&a)),
        parameters(&control.model, Some(&b)),
        TOLERANCE,
    );
}

fn assert_metrics(a: &TrainingMetrics, b: &TrainingMetrics) {
    let values = |m: &TrainingMetrics| {
        [
            m.policy_loss,
            m.value_loss,
            m.entropy,
            m.grad_norm,
            m.approx_kl,
            m.clip_fraction,
        ]
    };
    assert_eq!(a.early_stopped, b.early_stopped);
    assert_eq!(a.refused_kl.is_some(), b.refused_kl.is_some());
    assert!((a.mean_attempted_kl - b.mean_attempted_kl).abs() <= f64::from(TOLERANCE));
    if let (Some(a), Some(b)) = (a.refused_kl, b.refused_kl) {
        assert!((a - b).abs() <= f64::from(TOLERANCE));
    }
    assert_close("update statistics", &values(a), &values(b), TOLERANCE);
}

fn assert_moments(a: StateSink, b: StateSink, tolerance: f32) {
    assert_eq!(format!("{:?}", a.scalars), format!("{:?}", b.scalars));
    assert_ne!(a.tensors.len(), 0);
    assert_eq!(a.tensors.len(), b.tensors.len());
    let mut nonzero = false;
    for ((a_key, a), (b_key, b)) in a.tensors.into_iter().zip(b.tensors) {
        assert_eq!(a_key, b_key);
        assert_eq!(a.shape(), b.shape());
        assert_eq!(a.dtype(), b.dtype());
        let av = a.try_to_vec::<f32>().unwrap();
        nonzero |= av.iter().any(|&v| v != 0.0);
        assert_close(&a_key, &av, &b.try_to_vec::<f32>().unwrap(), tolerance);
    }
    assert!(nonzero);
}

fn compared_case(device: &Device, counts: &[usize; 4], width: usize) {
    let config = PpoConfig {
        target_kl: 0.1,
        max_grad_norm: 0.01,
        learning_rate: 0.001,
        weight_decay: 0.01,
        ..PpoConfig::default()
    };
    let shape = shape(CAP);
    let mut actual = BurnTrainer::new(shape, config.clone(), device.clone()).unwrap();
    let mut control = BurnTrainer::new(shape, config, device.clone()).unwrap();
    initialize(&mut actual, shape);
    // Shared initial tensors and parameter IDs, with separate Adam instances.
    control.model = actual.model.clone();
    let initial = parameters(&actual.model, None);
    let order = [2, 0, 3, 1];
    let data = fixture(counts, CAP);
    let zeros = [0.0; 4];
    let empty_old = data.batch(&zeros);
    empty_old.validate(DG, DT, CAP).unwrap();

    for step in 0..3 {
        let packed = actual.pack(&empty_old, &order);
        let wide = control.pack_at_width(&empty_old, &order, CAP);
        assert_packed(&empty_old, &order, &packed, width);
        assert_packed(&empty_old, &order, &wide, CAP);
        let a = evaluate(&actual, packed, &order, counts);
        let b = evaluate(&control, wide, &order, counts);
        assert_forward_parity(&a, &b);
        assert_eq!(a.log_prob[2], 0.0, "all pinned");
        assert_eq!(a.entropy[2], 0.0, "all pinned");

        let refusal = step == 2;
        let offsets = if refusal {
            [-2.0, -2.0, 0.0, -2.0]
        } else {
            [0.3, 0.0, 0.0, -0.4]
        };
        let mut old = [0.0; 4];
        for (row, &sample) in order.iter().enumerate() {
            old[sample] = b.log_prob[row] - offsets[row];
        }
        let batch = data.batch(&old);
        if step == 0 {
            assert_objective_parity(&actual, &control, &batch, &order);
        }
        let before = refusal.then(|| (parameters(&actual.model, None), captured_moments(&actual)));
        let metrics = actual.train_indices(&batch, &order).unwrap().into_metrics();
        let wide = control.pack_at_width(&batch, &order, CAP);
        let reference = control.train_packed(wide, 0.0).unwrap().into_metrics();
        assert_eq!(metrics.early_stopped, refusal);
        assert_eq!(metrics.clip_fraction, if refusal { 0.75 } else { 0.5 });
        assert_metrics(&metrics, &reference);
        let count = (step + 1).min(2);
        assert_eq!(actual.update_count(), count);
        assert_eq!(control.update_count(), count);
        assert_eq!(actual.schedule_position(), control.schedule_position());
        assert_parameters(
            "weights",
            parameters(&actual.model, None),
            parameters(&control.model, None),
            WEIGHT_TOLERANCE,
        );
        assert_moments(
            captured_moments(&actual),
            captured_moments(&control),
            MOMENT_TOLERANCE,
        );
        if let Some((weights, moments)) = before {
            assert_eq!(parameters(&actual.model, None), weights);
            assert_moments(captured_moments(&actual), moments, 0.0);
        }
    }
    assert_ne!(parameters(&actual.model, None), initial);
}

fn compare_boundaries(device: &Device) {
    compared_case(device, &[1, 3, 32, 31], 32);
    compared_case(device, &[1, 3, 33, 32], 64);
    compared_case(device, &[1, 3, 128, 127], 128);
}

#[test]
fn ppo_bucket_matches_forced_cap_on_cpu() {
    compare_boundaries(&Device::flex());
}

#[test]
#[ignore = "requires a WGPU device"]
fn ppo_bucket_matches_forced_cap_on_wgpu() {
    compare_boundaries(&Device::wgpu(burn::tensor::DeviceKind::default()));
}

#[cfg(feature = "cuda")]
#[test]
#[ignore = "requires a CUDA device"]
fn ppo_bucket_matches_forced_cap_on_cuda() {
    let tr = BurnTrainer::new_cuda(shape(CAP), PpoConfig::default()).unwrap();
    compare_boundaries(&tr.device);
}

#[test]
fn ppo_bucket_preserves_seeded_rollout_order_and_rng_position() {
    let model_shape = shape(CAP);
    let config = PpoConfig {
        epochs_per_batch: 2,
        mini_batch_size: 2,
        // Small but nonzero movement over six steps keeps the fixed rollout on-policy
        // enough to exercise the entire seeded schedule.
        learning_rate: 2.0e-5,
        ..PpoConfig::default()
    };
    let mut actual = BurnTrainer::new_cpu(model_shape, config.clone())
        .unwrap()
        .with_seed(19);
    let mut control = BurnTrainer::new_cpu(model_shape, config)
        .unwrap()
        .with_seed(19);
    initialize(&mut actual, model_shape);
    control.model = actual.model.clone();
    let initial = parameters(&actual.model, None);
    let mut data = fixture(&[3, 1, 32, 17, 128], CAP);
    draw_actions_from_the_policy(&control, &mut data, 73);
    let old = current_log_probs(&control, &data);
    let batch = data.batch(&old);
    let result = actual.train_rollout_epochs(&batch).unwrap();
    assert!(!result.early_stopped);
    let mut order: Vec<_> = (0..batch.len()).collect();
    for _ in 0..2 {
        control.shuffle.shuffle(&mut order);
        for chunk in order.chunks(2) {
            let packed = control.pack_at_width(&batch, chunk, CAP);
            assert!(
                !control
                    .train_packed(packed, 0.0)
                    .unwrap()
                    .into_metrics()
                    .early_stopped
            );
        }
    }
    assert_eq!(actual.shuffle, control.shuffle);
    assert_eq!(actual.update_count(), 6);
    assert_eq!(actual.update_count(), control.update_count());
    let updated = parameters(&actual.model, None);
    assert_ne!(updated, initial);
    // Compare well below the smaller learning rate used by the rollout.
    assert_parameters(
        "seeded rollout weights",
        updated,
        parameters(&control.model, None),
        3.0e-6,
    );
    assert_moments(
        captured_moments(&actual),
        captured_moments(&control),
        MOMENT_TOLERANCE,
    );
}
