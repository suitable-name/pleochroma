//! A deterministic model runs against a scorer whose first improving direction
//! becomes reachable through the progress token after consecutive rejections.

use super::{
    GemstoneObservation, GemstoneRlEnv, GemstoneSetAttentionNetwork, run_policy,
    tests::{sapphire_env, zero_sensitivity_network},
};
use crate::env::{ContinuousTierAction, Step, StepInfo, StepRejection, policy_scale_attempt_limit};

struct FixedGeometry {
    observation: GemstoneObservation,
    actions: Vec<Vec<f64>>,
}

impl GemstoneRlEnv for FixedGeometry {
    type Observation = GemstoneObservation;
    type Action = ContinuousTierAction;

    fn reset(&mut self, _seed: u64) -> GemstoneObservation {
        self.observation.global.progress_ratio = 0.0;
        self.actions.clear();
        self.observation.clone()
    }

    fn step(&mut self, action: &ContinuousTierAction) -> Step<GemstoneObservation> {
        self.step_scaled(action, &[1.0])
    }

    fn step_scaled(
        &mut self,
        action: &ContinuousTierAction,
        scales: &[f64],
    ) -> Step<GemstoneObservation> {
        self.actions.push(action.deltas_deg.clone());
        let improved = action.deltas_deg.iter().any(|&delta| delta > 0.0);
        let evaluations = if improved {
            1
        } else {
            policy_scale_attempt_limit(scales)
        };
        self.observation.global.progress_ratio += 0.25;
        Step {
            observation: self.observation.clone(),
            reward: if improved { 1.0 } else { 0.0 },
            terminated: improved,
            truncated: false,
            info: StepInfo {
                score_delta: if improved { 1.0 } else { 0.0 },
                rejection: (!improved).then_some(StepRejection::NotImproved),
                evaluations,
                attempted_scales: Some(evaluations),
                speculative_evaluations: Some(0),
                ..StepInfo::default()
            },
        }
    }
}

fn progress_network(observation: &GemstoneObservation) -> GemstoneSetAttentionNetwork {
    let mut later = observation.clone();
    later.global.progress_ratio = 1.0;
    let changed = observation
        .global_token()
        .into_iter()
        .zip(later.global_token())
        .position(|(before, after)| before != after)
        .expect("progress has a global token coordinate");

    let mut network = zero_sensitivity_network();
    network.global_proj.weights.fill(0.0);
    network.global_proj.biases.fill(0.0);
    network.global_proj.weights[changed] = 1.0;
    network.global_proj.biases[0] = -0.375;
    network.tier_proj.weights.fill(0.0);
    network.tier_proj.biases.fill(0.0);
    for layer in &mut network.attn_layers {
        layer.out_proj.weights.fill(0.0);
        layer.out_proj.biases.fill(0.0);
    }
    for block in &mut network.mlp_blocks {
        block.fc2.weights.fill(0.0);
        block.fc2.biases.fill(0.0);
    }
    network.action_head.weights.fill(0.0);
    network.action_head.biases.fill(0.0);
    network.action_head.weights[0] = 0.1;
    network
}

#[test]
fn progress_changes_the_action_and_finds_an_improvement_after_rejections() {
    let observation = sapphire_env(4).build_observation();
    let network = progress_network(&observation);
    let unchanged_tiers = observation.tier_tokens();
    let fallback_cases: [&[f64]; 3] = [&[], &[0.0, -0.5, f64::NAN], &[1.0, 0.5]];
    for (scales, attempts_per_rejection) in fallback_cases.into_iter().zip([1, 1, 2]) {
        let run = |stall_limit| {
            let mut env = FixedGeometry {
                observation: observation.clone(),
                actions: Vec::new(),
            };
            let run = run_policy(
                &mut env,
                observation.clone(),
                &network,
                4,
                0.5,
                scales,
                stall_limit,
            )
            .unwrap();
            assert_eq!(env.observation.tier_tokens(), unchanged_tiers);
            assert_eq!(env.actions.len(), run.steps);
            (run, env.actions)
        };

        let (stalled, refused) = run(2);
        let (continued, actions) = run(0);
        assert_eq!(stalled.steps, 2);
        assert_eq!(stalled.evaluations, 2 * attempts_per_rejection);
        assert_eq!(continued.steps, 3);
        assert_eq!(continued.evaluations, stalled.evaluations + 1);
        assert_eq!(continued.work().attempted_scales, continued.evaluations);
        assert_eq!(&actions[..2], refused.as_slice());
        assert!(refused.iter().flatten().all(|&delta| delta <= 0.0));
        assert!(actions[2].iter().any(|&delta| delta > 0.0));
    }
}
