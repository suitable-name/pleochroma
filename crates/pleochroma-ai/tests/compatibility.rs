//! DEP-01 compatibility result for the aligned numerical stack (Burn 0.22.1, `CubeCL` 0.11.4,
//! WGPU/Naga 30.0.2).
//!
//! No binary or artifact built on the old stack (Burn 0.22.0, `CubeCL` 0.11.0, WGPU 30.0.1) exists
//! in this tree, so cross-stack identity cannot be compared directly here. These tests pin the
//! current aligned stack instead: a schema-7 checkpoint written by the production checkpoint
//! writer reloads through `Checkpoint::load_bytes` and reproduces the pre-save network forward
//! bitwise, and a tiny network with hand-set weights matches the analytic forward exactly.

use pleochroma_ai::{
    env::{
        GLOBAL_DIM, MEAN_BOUND, MOBILITY_INDEX, N_COMPONENTS, OBS_LAYOUT_VERSION, TIER_DIM,
        WEIGHT_FRACTION_INDEX,
    },
    model::{
        CHECKPOINT_SCHEMA_VERSION, Checkpoint, ForwardOutput, GemstoneSetAttentionNetwork,
        LayerNorm, Linear, ModelTier, TrainingMode, actor_critic::BLOCK_TYPE_INDEX,
    },
};

/// Deterministic explicit weights for one `Linear`, in dyadic fractions so every value is exact.
fn explicit_linear(layer: &mut Linear, salt: u32) {
    for (index, weight) in layer.weights.iter_mut().enumerate() {
        let step = (index as u32).wrapping_mul(53).wrapping_add(salt) % 31;
        *weight = (step as f32 - 15.0) * 0.015_625;
    }
    for (index, bias) in layer.biases.iter_mut().enumerate() {
        let step = (index as u32).wrapping_mul(17).wrapping_add(salt) % 19;
        *bias = (step as f32 - 9.0) * 0.0625;
    }
}

fn explicit_norm(norm: &mut LayerNorm, salt: u32) {
    for (index, gamma) in norm.gamma.iter_mut().enumerate() {
        let scaled = ((index as u32).wrapping_add(salt) % 5) as f32 * 0.125;
        *gamma = 1.0 + scaled;
    }
    for (index, beta) in norm.beta.iter_mut().enumerate() {
        let step = (index as u32).wrapping_mul(7).wrapping_add(salt) % 11;
        *beta = (step as f32 - 5.0) * 0.0625;
    }
    norm.eps = 1e-5;
}

/// A `Small`-tier network with explicit weights on every parameter tensor.
fn explicit_small_network() -> GemstoneSetAttentionNetwork {
    let (d_model, num_heads, num_layers) = ModelTier::Small.config();
    let mut network =
        GemstoneSetAttentionNetwork::new(TIER_DIM, GLOBAL_DIM, d_model, num_heads, num_layers, 0)
            .expect("small tier architecture");
    explicit_linear(&mut network.tier_proj, 1);
    explicit_linear(&mut network.global_proj, 2);
    for index in 0..num_layers {
        let salt = 10 + index as u32 * 8;
        {
            let attention = &mut network.attn_layers[index];
            explicit_linear(&mut attention.q_proj, salt);
            explicit_linear(&mut attention.k_proj, salt + 1);
            explicit_linear(&mut attention.v_proj, salt + 2);
            explicit_linear(&mut attention.out_proj, salt + 3);
        }
        explicit_linear(&mut network.mlp_blocks[index].fc1, salt + 4);
        explicit_linear(&mut network.mlp_blocks[index].fc2, salt + 5);
        explicit_norm(&mut network.pre_attn_norms[index], salt + 6);
        explicit_norm(&mut network.post_attn_norms[index], salt + 7);
    }
    explicit_norm(&mut network.final_norm, 60);
    explicit_linear(&mut network.critic_head, 61);
    explicit_linear(&mut network.sens_head, 62);
    explicit_linear(&mut network.action_head, 63);
    explicit_linear(&mut network.gain_head, 64);
    network.log_std_raw = [0.25, -0.5, 1.5];
    network
}

/// Deterministic probe inputs: three tiers (mobile, immobile, mobile) and objective weights.
fn probe_inputs() -> (Vec<Vec<f32>>, Vec<f32>) {
    let tiers = (0..3usize)
        .map(|tier| {
            let mut token: Vec<f32> = (0..TIER_DIM)
                .map(|index| (((tier * 7 + index) % 13) as f32 - 6.0) * 0.0625)
                .collect();
            token[MOBILITY_INDEX] = if tier == 1 { 0.0 } else { 1.0 };
            token[BLOCK_TYPE_INDEX] = [1.0, -1.0, 0.0][tier];
            token
        })
        .collect();
    let mut global = vec![0.0_f32; GLOBAL_DIM];
    for (offset, value) in [0.1_f32, 0.15, 0.025, 0.2, 0.05, 0.075, 0.1]
        .into_iter()
        .enumerate()
    {
        global[WEIGHT_FRACTION_INDEX + offset] = value;
    }
    (tiers, global)
}

fn assert_bitwise_equal(expected: &ForwardOutput, actual: &ForwardOutput) {
    let bits =
        |values: &[f32]| -> Vec<u32> { values.iter().map(|value| value.to_bits()).collect() };
    assert_eq!(bits(&expected.policy.mean), bits(&actual.policy.mean));
    assert_eq!(bits(&expected.policy.log_std), bits(&actual.policy.log_std));
    assert_eq!(expected.value.to_bits(), actual.value.to_bits());
    assert_eq!(expected.gain.to_bits(), actual.gain.to_bits());
    assert_eq!(expected.sensitivities.len(), actual.sensitivities.len());
    for (left, right) in expected.sensitivities.iter().zip(&actual.sensitivities) {
        assert_eq!(bits(left), bits(right));
    }
}

/// DEP-01: a schema-7 checkpoint written by the production writer reloads through
/// `Checkpoint::load_bytes` and forwards bitwise identically to the pre-save network.
///
/// Compatibility is pinned on the current aligned stack (Burn 0.22.1, `CubeCL` 0.11.4,
/// WGPU/Naga 30.0.2); no old-stack artifact exists to compare against.
#[test]
fn schema_seven_checkpoint_round_trip_preserves_the_reference_forward_bitwise() {
    let network = explicit_small_network();
    let (tiers, global) = probe_inputs();
    let reference = network
        .forward_full(&tiers, &global)
        .expect("pre-save forward");
    let checkpoint = Checkpoint::new(
        TrainingMode::Optimizer,
        ModelTier::Small,
        OBS_LAYOUT_VERSION,
        24,
        17,
        99,
        network,
    )
    .with_probe_scale_deg(0.0625);
    let path = std::env::temp_dir().join(format!(
        "pleochroma-ai-compatibility-{}.json",
        std::process::id()
    ));
    checkpoint
        .save(&path)
        .expect("production checkpoint writer");
    let bytes = std::fs::read(&path).expect("saved checkpoint bytes");
    let _ = std::fs::remove_file(&path);
    let raw: serde_json::Value = serde_json::from_slice(&bytes).expect("checkpoint JSON");
    assert_eq!(raw["schema_version"].as_u64(), Some(7));
    assert_eq!(CHECKPOINT_SCHEMA_VERSION, 7);
    let loaded = Checkpoint::load_bytes(&bytes, OBS_LAYOUT_VERSION).expect("schema 7 load");
    assert_eq!(loaded.schema_version, 7);
    assert_eq!(loaded.probe_scale_deg, Some(0.0625));
    let actual = loaded
        .network
        .forward_full(&tiers, &global)
        .expect("loaded forward");
    assert_bitwise_equal(&reference, &actual);
}

/// DEP-01: a tiny network with hand-set weights reproduces the analytic forward exactly.
#[test]
fn tiny_network_forward_matches_analytic_expectation() {
    let mut network = GemstoneSetAttentionNetwork::new(TIER_DIM, GLOBAL_DIM, 2, 1, 1, 0)
        .expect("tiny architecture");
    let zero = |layer: &mut Linear| {
        layer.weights.fill(0.0);
        layer.biases.fill(0.0);
    };
    zero(&mut network.tier_proj);
    zero(&mut network.global_proj);
    {
        let attention = &mut network.attn_layers[0];
        zero(&mut attention.q_proj);
        zero(&mut attention.k_proj);
        zero(&mut attention.v_proj);
        zero(&mut attention.out_proj);
    }
    // Zero embeddings and attention leave every token at (0, 0). The post-attention norm returns
    // its bias; the MLP maps any finite input to its explicit second-layer bias (0.75, 0.75), and
    // the final norm of a constant token returns its bias (0.25, 0.25).
    network.post_attn_norms[0].gamma = vec![1.0, 1.0];
    network.post_attn_norms[0].beta = vec![0.5, -0.25];
    zero(&mut network.mlp_blocks[0].fc1);
    network.mlp_blocks[0].fc1.biases = vec![0.5, 0.5, 0.5, 0.5];
    zero(&mut network.mlp_blocks[0].fc2);
    network.mlp_blocks[0].fc2.biases = vec![0.75, 0.75];
    network.final_norm.gamma = vec![2.0, 2.0];
    network.final_norm.beta = vec![0.25, 0.25];
    network.critic_head.weights = vec![0.5, 0.25];
    network.critic_head.biases = vec![0.125];
    network.gain_head.weights = vec![1.0, 0.0];
    network.gain_head.biases = vec![-0.25];
    let sensitivities = [0.0625_f32, 0.125, -0.0625, 0.25, -0.125, 0.03125, -0.03125];
    network.sens_head.weights = vec![0.0; 2 * N_COMPONENTS];
    network.sens_head.biases = sensitivities.to_vec();
    network.action_head.weights = vec![0.5, -0.5];
    network.action_head.biases = vec![0.125];
    network.log_std_raw = [0.0; 3];

    let mut tiers = vec![vec![0.0_f32; TIER_DIM]; 2];
    tiers[0][MOBILITY_INDEX] = 1.0;
    tiers[0][BLOCK_TYPE_INDEX] = 1.0;
    tiers[1][BLOCK_TYPE_INDEX] = -1.0;
    let mut global = vec![0.0_f32; GLOBAL_DIM];
    for (offset, value) in [0.5_f32, 0.25, 0.0, 0.0, 0.0, 0.0, 0.0]
        .into_iter()
        .enumerate()
    {
        global[WEIGHT_FRACTION_INDEX + offset] = value;
    }

    let output = network.forward_full(&tiers, &global).expect("tiny forward");
    // pooled = context (0.25, 0.25) + mean of two tier tokens (0.25, 0.25) = (0.5, 0.5).
    assert_eq!(output.value.to_bits(), 0.5_f32.to_bits());
    assert_eq!(output.gain.to_bits(), 0.25_f32.to_bits());
    assert_eq!(output.sensitivities.len(), 2);
    let expected_sensitivities: Vec<u32> =
        sensitivities.iter().map(|value| value.to_bits()).collect();
    for row in &output.sensitivities {
        let bits: Vec<u32> = row.iter().map(|value| value.to_bits()).collect();
        assert_eq!(bits, expected_sensitivities);
    }
    // Mobile tier: slope 0.5 * 0.0625 + 0.25 * 0.125 = 0.0625, the steepest slope, so the composed
    // mean is -MEAN_BOUND, plus the action residual 0.125. The immobile tier gets zero mean and
    // no residual.
    assert_eq!(output.policy.mean.len(), 2);
    assert_eq!(
        output.policy.mean[0].to_bits(),
        (-MEAN_BOUND + 0.125_f32).to_bits()
    );
    assert_eq!(output.policy.mean[1].to_bits(), 0.0_f32.to_bits());
    // bounded_log_std(0.0) is the midpoint of [LOG_STD_MIN, LOG_STD_MAX]: -1.25.
    assert_eq!(output.policy.log_std.len(), 2);
    assert!(
        output
            .policy
            .log_std
            .iter()
            .all(|log_std| log_std.to_bits() == (-1.25_f32).to_bits())
    );
}
