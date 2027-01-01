//! Construction of a runner configuration from CLI options.

use pleochroma_ai::training::LrSchedule;

use crate::runner::{
    Algorithm, EvalFidelity, RunConfig,
    config::{bounded_schedule_for, linear_schedule_for},
};

use super::CliArgs;

/// The linear learning-rate decay of an imitation run of `iterations` rounds: one optimizer step
/// per mini-batch, `epochs` passes per round over the aggregate. The aggregate holds at most
/// `label_capacity` states, so `iterations * epochs * ceil(label_capacity / mini_batch)` is an
/// upper bound of the updates a run can take. While the aggregate is smaller than its capacity
/// (short runs, a sparse label rule) fewer steps happen and the rate ends above zero.
pub(super) fn imitation_schedule_for(
    iterations: usize,
    label_capacity: usize,
    mini_batch: usize,
    epochs: usize,
) -> LrSchedule {
    linear_schedule_for(iterations, label_capacity, mini_batch, epochs)
}

/// Applies the PPO flags. The PPO mini-batch is capped at the rollout size so that the unused
/// default of an imitation run on a small `--batch-size` cannot fail the PPO validation.
fn apply_ppo(config: &mut RunConfig, args: &CliArgs) {
    config.ppo.mini_batch_size = args.mini_batch_for(Algorithm::Ppo).min(args.batch_size);
    config.ppo.epochs_per_batch = args.epochs_for(Algorithm::Ppo);
    if let Some(lr) = args.learning_rate {
        config.ppo.learning_rate = lr;
    }
    if let Some(coeff) = args.entropy_coeff {
        config.ppo.entropy_coeff = coeff;
    }
    // The Adam optimizer is shared by both algorithms, so the decay is applied here for both.
    if let Some(decay) = args.weight_decay {
        config.ppo.weight_decay = decay;
    }
    if let Some(floor) = args.lr_floor {
        config.ppo.lr_floor = floor;
    }
    config.ppo.lr_schedule = linear_schedule_for(
        args.iterations,
        args.batch_size,
        config.ppo.mini_batch_size,
        config.ppo.epochs_per_batch,
    );
}

/// Applies the imitation flags and the learning-rate decay bound of [`imitation_schedule_for`].
fn apply_imitation(config: &mut RunConfig, args: &CliArgs) {
    let imitation = &mut config.imitation;
    imitation.mini_batch_size = args.mini_batch_for(Algorithm::Imitation);
    imitation.epochs_per_round = args.epochs_for(Algorithm::Imitation);
    if let Some(lr) = args.imitation_lr {
        imitation.learning_rate = lr;
    }
    if let Some(coeff) = args.cosine_coeff {
        imitation.cosine_coeff = coeff;
    }
    if let Some(coeff) = args.action_coeff {
        imitation.action_coeff = coeff;
    }
    if let Some(coeff) = args.gain_coeff {
        imitation.gain_coeff = coeff;
    }
    if let Some(norm) = args.max_grad_norm {
        imitation.max_grad_norm = norm;
    }
    if let Some(floor) = args.lr_floor {
        imitation.lr_floor = floor;
    }
    if let Some(updates) = args.updates_per_round {
        imitation.updates_per_round = updates;
    }
    imitation.lr_schedule = if imitation.updates_per_round > 0 {
        bounded_schedule_for(args.iterations, imitation.updates_per_round)
    } else {
        imitation_schedule_for(
            args.iterations,
            config.label_capacity,
            imitation.mini_batch_size,
            imitation.epochs_per_round,
        )
    };
}

/// The run configuration the flags ask for.
///
/// The learning rate decays linearly to zero over the requested iterations; a flag that is not
/// given keeps the built-in value, and the mini-batch size, the epoch count and the label period
/// resolve to the default of the chosen algorithm.
#[must_use]
pub fn build_config(args: &CliArgs) -> RunConfig {
    let mut config = RunConfig::new(args.mode, args.tier);
    config.device = args.device;
    config.workers = args.workers;
    config.rollout_size = args.batch_size;
    config.corpus_mode = args.corpus.into();
    config.universal_spectrum = args.spectrum.into();
    config.fixed_target.clone_from(&args.target_material);
    config.seed = args.seed;
    config.validation_designs = args.validation_designs;
    config.validation_every = args.validation_every;
    config.max_step_deg = args.max_step_deg;
    config.train_fidelity = match args.train_fidelity {
        EvalFidelity::Fast => pleochroma_cut_core::ObjectiveFidelity::Fast,
        EvalFidelity::Full => pleochroma_cut_core::ObjectiveFidelity::Full,
    };
    config.validation_fidelity = args.validation_fidelity;
    config.full_fidelity_frac = args.full_fidelity_frac;
    config.objective_sweep = args.objective_sweep;
    config.classical_budget = args.classical_budget;
    config.algo = args.algo;
    config.objectives = args.objectives;
    // PPO ignores the labels in its loss, so it only pays for them when asked to.
    config.label_every = args.label_every.unwrap_or(match args.algo {
        Algorithm::Imitation => config.label_every,
        Algorithm::Ppo => 0,
    });
    config.label_h_deg = args.label_h_deg;
    if let Some(memory) = args.label_memory_mib {
        config.label_memory_mib = memory;
    }
    if let Some(capacity) = args.label_capacity {
        config.label_capacity = capacity;
    }
    if let Some(std) = args.explore_std {
        config.explore_std = std;
    }
    if let Some(limit) = args.max_rejected_steps {
        config.max_rejected_steps = limit;
    }
    if let Some(scales) = &args.line_search {
        config.line_search.clone_from(scales);
    }
    if let Some(frac) = args.same_material_frac {
        config.same_material_frac = frac;
    }
    apply_ppo(&mut config, args);
    apply_imitation(&mut config, args);
    config
}
