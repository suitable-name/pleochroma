//! Mutations applied to known-good weights to exercise every deployment path.

use super::{GemstoneSetAttentionNetwork, Linear, MlpBlock};

pub type Corruption = (&'static str, fn(&mut GemstoneSetAttentionNetwork));

pub const NETWORK_CORRUPTIONS: &[Corruption] = &[
    ("tier_proj", |net| {
        net.tier_proj = Linear::init_xavier(net.d_tier, net.d_model + 1, 1);
    }),
    ("global_proj", |net| {
        net.global_proj.biases.pop();
    }),
    ("attn_layers[0]", |net| {
        net.attn_layers[0].num_heads = 0;
    }),
    ("attn_layers[0].q_proj", |net| {
        net.attn_layers[0].q_proj.weights.pop();
    }),
    ("attn_layers[0].k_proj", |net| {
        net.attn_layers[0].k_proj.out_features = usize::MAX;
    }),
    ("attn_layers[0].v_proj", |net| {
        net.attn_layers[0].v_proj.biases[0] = f32::NAN;
    }),
    ("attn_layers[0].out_proj", |net| {
        net.attn_layers[0].out_proj = Linear::init_xavier(net.d_model, net.d_model + 1, 1);
    }),
    ("pre_attn_norms[0]", |net| {
        net.pre_attn_norms[0].eps = 0.0;
    }),
    ("post_attn_norms[0]", |net| {
        net.post_attn_norms[0].gamma[0] = f32::INFINITY;
    }),
    ("mlp_blocks[0].fc1", |net| {
        net.mlp_blocks[0] = MlpBlock::new(net.d_model, 2 * net.d_model + 1, 1);
    }),
    ("mlp_blocks[0].fc2", |net| {
        net.mlp_blocks[0].fc2.biases.pop();
    }),
    ("pre_attn_norms", |net| {
        net.pre_attn_norms.pop();
    }),
    ("critic_head", |net| {
        net.critic_head.biases.pop();
    }),
    ("sens_head", |net| {
        net.sens_head.weights[0] = f32::NEG_INFINITY;
    }),
    ("action_head", |net| {
        net.action_head.weights.pop();
    }),
    ("gain_head", |net| {
        net.gain_head.weights.pop();
    }),
    ("final_norm", |net| {
        net.final_norm.eps = f32::NAN;
    }),
    ("log_std_raw[0]", |net| {
        net.log_std_raw[0] = f32::NAN;
    }),
];
