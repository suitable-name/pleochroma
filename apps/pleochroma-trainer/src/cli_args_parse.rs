//! CLI flag parsing and numeric boundaries.

use super::{
    Algorithm, CliArgs, CorpusScope, DatasetSource, DeviceChoice, EvalFidelity, MAX_WORKERS,
    MaterialScope, ModelTier, ObjectiveSampling, Parsed, TrainingMode, dataset::DatasetFlags,
};

fn parse_number<T: std::str::FromStr>(flag: &str, text: &str) -> Result<T, String> {
    text.parse::<T>()
        .map_err(|_| format!("{flag} expects a whole number, got '{text}'"))
}

fn parse_range(flag: &str, text: &str, lo: usize, hi: usize) -> Result<usize, String> {
    let value: usize = parse_number(flag, text)?;
    if (lo..=hi).contains(&value) {
        Ok(value)
    } else {
        Err(format!("{flag} must be between {lo} and {hi}, got {value}"))
    }
}

/// Parses a finite decimal number above 0 (or 0 or more with `allow_zero`).
fn parse_decimal(flag: &str, text: &str, allow_zero: bool) -> Result<f64, String> {
    let value: f64 = text
        .parse()
        .map_err(|_| format!("{flag} expects a number, got '{text}'"))?;
    let in_range = value.is_finite()
        && if allow_zero {
            value >= 0.0
        } else {
            value > 0.0
        };
    let written_zero = text
        .split(['e', 'E'])
        .next()
        .is_some_and(|mantissa| !mantissa.bytes().any(|byte| matches!(byte, b'1'..=b'9')));
    if in_range && (value != 0.0 || written_zero) {
        Ok(value)
    } else {
        let bound = if allow_zero { "0 or more" } else { "above 0" };
        Err(format!(
            "{flag} must be a finite number {bound}, got '{text}'"
        ))
    }
}

/// Parses directly at the destination precision after validating sign and magnitude.
fn parse_decimal_f32(flag: &str, text: &str, allow_zero: bool) -> Result<f32, String> {
    let magnitude = parse_decimal(flag, text, allow_zero)?;
    narrow_decimal(flag, text, magnitude)
}

fn narrow_decimal(flag: &str, text: &str, magnitude: f64) -> Result<f32, String> {
    let value = text
        .parse::<f32>()
        .map_err(|_| format!("{flag} expects a number, got '{text}'"))?;
    if value.is_finite() && (magnitude == 0.0 || value > 0.0) {
        Ok(value)
    } else {
        Err(format!(
            "{flag} is out of range for a 32-bit number, got '{text}'"
        ))
    }
}

/// Parses a share between 0 and 1 (both included).
fn parse_fraction(flag: &str, text: &str) -> Result<f32, String> {
    let magnitude = parse_decimal(flag, text, true)?;
    if magnitude <= 1.0 {
        narrow_decimal(flag, text, magnitude)
    } else {
        Err(format!("{flag} must be between 0 and 1, got '{text}'"))
    }
}

/// Parses a comma-separated list of step scales, each a finite number above 0 (`1,0.5,0.25`).
/// An empty list or an empty item (`1,`) is refused.
fn parse_scales(flag: &str, text: &str) -> Result<Vec<f64>, String> {
    text.split(',')
        .map(|item| parse_decimal(flag, item.trim(), false))
        .collect()
}

fn parse_mode(text: &str) -> Result<TrainingMode, String> {
    match text {
        "optimizer" => Ok(TrainingMode::Optimizer),
        "retarget" => Ok(TrainingMode::Retarget),
        other => Err(format!(
            "--mode expects optimizer or retarget, got '{other}'"
        )),
    }
}

fn parse_device(text: &str) -> Result<DeviceChoice, String> {
    match text {
        "cpu" => Ok(DeviceChoice::Cpu),
        "gpu" | "wgpu" => Ok(DeviceChoice::Gpu),
        "cuda" => Ok(DeviceChoice::Cuda),
        "auto" => Ok(DeviceChoice::Auto),
        other => Err(format!(
            "--device expects cpu, gpu/wgpu, cuda or auto, got '{other}'"
        )),
    }
}

fn parse_fidelity(text: &str) -> Result<EvalFidelity, String> {
    match text {
        "fast" => Ok(EvalFidelity::Fast),
        "full" => Ok(EvalFidelity::Full),
        other => Err(format!(
            "--eval-fidelity expects fast or full, got '{other}'"
        )),
    }
}

/// The value following the flag at `*i`, advancing `*i` past it.
fn take<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, String> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or_else(|| format!("{flag} expects a value"))
}

impl CliArgs {
    fn parse_run_flag(
        &mut self,
        flag: &str,
        args: &[String],
        i: &mut usize,
    ) -> Result<bool, String> {
        match flag {
            "--mode" => self.mode = parse_mode(take(args, i, flag)?)?,
            "--tier" => {
                let text = take(args, i, flag)?;
                self.tier = ModelTier::from_str_loose(text)
                    .ok_or_else(|| format!("--tier expects s, m, l, xl or xxl, got '{text}'"))?;
            }
            "--device" => self.device = parse_device(take(args, i, flag)?)?,
            "--iterations" => {
                self.iterations = parse_range(flag, take(args, i, flag)?, 1, usize::MAX)?;
            }
            "--workers" => {
                self.workers = parse_range(flag, take(args, i, flag)?, 1, MAX_WORKERS)?;
            }
            "--batch-size" => {
                self.batch_size = parse_range(flag, take(args, i, flag)?, 16, 4096)?;
            }
            "--mini-batch" => {
                self.mini_batch = Some(parse_range(flag, take(args, i, flag)?, 8, 1024)?);
            }
            "--epochs" => {
                self.epochs = Some(parse_range(flag, take(args, i, flag)?, 1, 16)?);
            }
            "--updates-per-round" => {
                self.updates_per_round = Some(parse_range(flag, take(args, i, flag)?, 0, 100_000)?);
            }
            "--validation-designs" => {
                self.validation_designs = parse_range(flag, take(args, i, flag)?, 1, 64)?;
            }
            "--seed" => self.seed = parse_number(flag, take(args, i, flag)?)?,
            "--max-tiers" => {
                self.max_tiers = parse_range(
                    flag,
                    take(args, i, flag)?,
                    1,
                    pleochroma_ai::training::MAX_TIERS_LIMIT,
                )?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Handles the training-tuning flags; `Ok(false)` when `flag` is not one of them.
    fn parse_tuning_flag(
        &mut self,
        flag: &str,
        args: &[String],
        i: &mut usize,
    ) -> Result<bool, String> {
        match flag {
            "--validation-every" => {
                self.validation_every = parse_range(flag, take(args, i, flag)?, 1, 1000)?;
            }
            "--lr" => {
                self.learning_rate = Some(parse_decimal_f32(flag, take(args, i, flag)?, false)?);
            }
            "--max-step-deg" => {
                self.max_step_deg = Some(parse_decimal(flag, take(args, i, flag)?, false)?);
            }
            "--entropy-coeff" => {
                self.entropy_coeff = Some(parse_decimal_f32(flag, take(args, i, flag)?, true)?);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Handles the algorithm flags (algorithm, labels, exploration, objectives, imitation loss);
    /// `Ok(false)` when `flag` is not one of them.
    fn parse_algorithm_flag(
        &mut self,
        flag: &str,
        args: &[String],
        i: &mut usize,
    ) -> Result<bool, String> {
        match flag {
            "--algo" => {
                let text = take(args, i, flag)?;
                self.algo = Algorithm::parse(text)
                    .ok_or_else(|| format!("--algo expects imitation or ppo, got '{text}'"))?;
            }
            "--label-every" => {
                self.label_every = Some(parse_range(flag, take(args, i, flag)?, 0, 64)?);
            }
            "--label-h" => {
                self.label_h_deg = Some(parse_decimal(flag, take(args, i, flag)?, false)?);
            }
            "--label-memory-mib" => {
                self.label_memory_mib =
                    Some(parse_range(flag, take(args, i, flag)?, 1, 1_048_576)?);
            }
            "--label-capacity" => {
                self.label_capacity = Some(parse_range(flag, take(args, i, flag)?, 1, 1_000_000)?);
            }
            "--explore-std" => {
                self.explore_std = Some(parse_decimal_f32(flag, take(args, i, flag)?, true)?);
            }
            "--max-rejected-steps" => {
                self.max_rejected_steps =
                    Some(parse_range(flag, take(args, i, flag)?, 0, 100_000)?);
            }
            "--line-search" => {
                self.line_search = Some(parse_scales(flag, take(args, i, flag)?)?);
            }
            "--objectives" => {
                let text = take(args, i, flag)?;
                self.objectives = ObjectiveSampling::parse(text).ok_or_else(|| {
                    format!("--objectives expects balanced, presets or mixed, got '{text}'")
                })?;
            }
            "--same-material-frac" => {
                self.same_material_frac = Some(parse_fraction(flag, take(args, i, flag)?)?);
            }
            "--imitation-lr" => {
                self.imitation_lr = Some(parse_decimal_f32(flag, take(args, i, flag)?, false)?);
            }
            "--cosine-coeff" => {
                self.cosine_coeff = Some(parse_decimal_f32(flag, take(args, i, flag)?, true)?);
            }
            "--action-coeff" => {
                self.action_coeff = Some(parse_decimal_f32(flag, take(args, i, flag)?, true)?);
            }
            "--gain-coeff" => {
                self.gain_coeff = Some(parse_decimal_f32(flag, take(args, i, flag)?, true)?);
            }
            "--max-grad-norm" => {
                self.max_grad_norm = Some(parse_decimal_f32(flag, take(args, i, flag)?, false)?);
            }
            "--weight-decay" => {
                self.weight_decay = Some(parse_decimal_f32(flag, take(args, i, flag)?, true)?);
            }
            "--lr-floor" => {
                self.lr_floor = Some(parse_fraction(flag, take(args, i, flag)?)?);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// Parses the command line (without the program name).
///
/// # Errors
///
/// A message naming the offending flag for an unknown argument, a missing or malformed value, a
/// value outside its range, or a combination of flags that cannot work together.
pub fn parse_args(args: &[String]) -> Result<Parsed, String> {
    let mut parsed = CliArgs::defaults();
    let mut dataset = DatasetFlags::default();

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "-h" | "--help" => return Ok(Parsed::Help),
            "--design-dir" => dataset.design_dir = Some(take(args, &mut i, flag)?.to_owned()),
            "--include-library" => dataset.include_library = true,
            "--full-fidelity-frac" => {
                parsed.full_fidelity_frac = parse_fraction(flag, take(args, &mut i, flag)?)?;
            }
            "--no-corpus" => parsed.corpus = CorpusScope::Focus,
            "--no-spectrum" => parsed.spectrum = MaterialScope::Fixed,
            "--eval-test" => parsed.eval_test = true,
            "--fixture" => dataset.fixture = true,
            "--eval-fidelity" => parsed.eval_fidelity = parse_fidelity(take(args, &mut i, flag)?)?,
            "--train-fidelity" => {
                parsed.train_fidelity = parse_fidelity(take(args, &mut i, flag)?)?;
            }
            "--validation-fidelity" => {
                parsed.validation_fidelity = parse_fidelity(take(args, &mut i, flag)?)?;
            }
            "--objective-sweep" => parsed.objective_sweep = true,
            "--classical-baseline" => {
                parsed.classical_budget =
                    Some(parse_range(flag, take(args, &mut i, flag)?, 1, 4096)?);
            }
            "--target-material" => {
                take(args, &mut i, flag)?.clone_into(&mut parsed.target_material);
            }
            "--resume" => parsed.resume = Some(take(args, &mut i, flag)?.to_owned()),
            "--recover-generation" => {
                parsed.recover_generation = Some(take(args, &mut i, flag)?.to_owned());
            }
            "--fork-stats" => parsed.fork_stats = Some(take(args, &mut i, flag)?.to_owned()),
            "--fork-weights" => parsed.fork_weights = Some(take(args, &mut i, flag)?.to_owned()),
            "--relabel" => parsed.relabel = true,
            "--warm-start" => parsed.warm_start = Some(take(args, &mut i, flag)?.to_owned()),
            "--save-stats" => take(args, &mut i, flag)?.clone_into(&mut parsed.stats_path),
            "--save-weights" => parsed.weights_path = Some(take(args, &mut i, flag)?.to_owned()),
            "--save-every" => {
                parsed.save_every = parse_range(flag, take(args, &mut i, flag)?, 0, 1_000_000)?;
            }
            other => {
                if !parsed.parse_run_flag(other, args, &mut i)?
                    && !parsed.parse_tuning_flag(other, args, &mut i)?
                    && !parsed.parse_algorithm_flag(other, args, &mut i)?
                {
                    return Err(format!("unknown argument '{other}'"));
                }
            }
        }
        i += 1;
    }
    parsed.dataset = DatasetSource::try_from(dataset)?;
    parsed.validate()?;
    Ok(Parsed::Run(Box::new(parsed)))
}
