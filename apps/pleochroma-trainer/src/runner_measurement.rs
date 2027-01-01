//! Opt-in CPU measurements on fixture-derived synthetic geometry.
//!
//! Run in the test profile with a single named test and --exact --ignored --nocapture.
//! This corpus exercises split and measurement contracts using one common ancestor.
//! Repeat dispersion describes this CPU workload, with no production-population inference.

use super::{
    Algorithm, DatasetSplit, DeviceChoice, EvalFidelity, ModelTier, ObjectiveSampling, RunConfig,
    TrainingMode, TrainingRunner,
};
use crate::dataset::resolve_material;
use pleochroma_cut_core::optimize::ObjectiveFidelity;
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[path = "runner_measurement_rounds.rs"]
mod rounds;
#[path = "runner_measurement_validation.rs"]
mod validation;

pub const FAMILIES_PER_SIDE: usize = 8;
const SEEDS: [u64; 3] = [42, 314_159, 271_828];

pub fn synthetic_split() -> DatasetSplit {
    let split = DatasetSplit::fixture().with_test_changes(|data| {
        let template = data.entries[0].clone();
        let material = ["Sapphire", "Diamond"].map(|name| (name, resolve_material(name).unwrap()));
        let count = FAMILIES_PER_SIDE * 2;
        let tail = template.clone();
        data.entries = (0..count)
            .map(|index| {
                let mut entry = template.clone();
                let ordinal = u32::try_from(index + 1).unwrap();
                entry.id = i64::from(ordinal);
                entry.title = format!("Synthetic cut {ordinal}");
                entry.filename = format!("synthetic-{ordinal}");
                let delta = f64::from(ordinal) * 0.02;
                entry.design.tiers[2].angle_deg += delta;
                let (name, resolved) = &material[index % material.len()];
                entry.design.material.name = Some((*name).to_owned());
                entry.authored_material = Some(resolved.clone());
                entry
            })
            .chain(std::iter::once(tail))
            .collect::<Vec<_>>()
            .into();
        data.train = (0..FAMILIES_PER_SIDE).collect();
        data.val = (FAMILIES_PER_SIDE..count).collect();
        data.test = vec![count];
        data.by_record = (0..=count).map(Some).collect();
    });
    split.validate_training_families().unwrap();
    assert!(!split.is_shared_smoke_fixture());
    assert_eq!(
        split
            .family_by_entry()
            .iter()
            .collect::<BTreeSet<_>>()
            .len(),
        split.entries.len(),
        "the cohort requires a distinct geometry-family key per synthetic cut"
    );
    split
}

#[test]
fn synthetic_cohorts_are_disjoint_and_leave_the_original_fixture_for_test() {
    let a = synthetic_split();
    let b = synthetic_split();
    assert_eq!(a.recovery_identity(), b.recovery_identity());
    assert_eq!(
        a.entries[a.test[0]].design,
        DatasetSplit::fixture().entries[0].design
    );
    assert_eq!(a.distinct_families(&a.train), FAMILIES_PER_SIDE);
    assert_eq!(a.distinct_families(&a.val), FAMILIES_PER_SIDE);
    assert!(a.with_training_entries(&a.val).is_err());
    assert!(a.with_training_entries(&a.test).is_err());
    let aliases = a.with_test_changes(|data| {
        let train_geometry = data.entries[data.train[0]].design.clone();
        let validation_entry = data.val[0];
        data.entries_mut()[validation_entry].design = train_geometry;
    });
    assert!(aliases.validate_training_families().is_err());
}

#[derive(Clone, Copy)]
struct Workload {
    slots: usize,
    steps: usize,
    measured_rounds: usize,
}

const SMALL: Workload = Workload {
    slots: 4,
    steps: 16,
    measured_rounds: 2,
};
const LARGER: Workload = Workload {
    slots: 16,
    steps: 128,
    measured_rounds: 4,
};

fn config(algo: Algorithm, seed: u64, workload: Workload) -> RunConfig {
    let mut cfg = RunConfig::new(TrainingMode::Retarget, ModelTier::Small);
    cfg.device = DeviceChoice::Cpu;
    cfg.algo = algo;
    cfg.seed = seed;
    cfg.workers = workload.slots;
    cfg.rollout_size = workload.steps;
    cfg.fixed_target = "Sapphire".into();
    cfg.universal_spectrum = false;
    cfg.same_material_frac = 0.0;
    cfg.objectives = ObjectiveSampling::Balanced;
    cfg.train_fidelity = ObjectiveFidelity::Fast;
    cfg.full_fidelity_frac = 0.0;
    cfg.validation_fidelity = EvalFidelity::Full;
    cfg.validation_designs = FAMILIES_PER_SIDE;
    cfg.validation_every = usize::MAX;
    cfg.max_rejected_steps = 3;
    cfg.label_every = usize::from(algo == Algorithm::Imitation);
    cfg.imitation.mini_batch_size = 4;
    cfg.imitation.updates_per_round = 1;
    cfg.imitation.lr_schedule = super::config::bounded_schedule_for(12, 1);
    cfg.ppo.mini_batch_size = workload.steps;
    cfg.ppo.epochs_per_batch = 1;
    cfg.ppo.lr_schedule = super::config::linear_schedule_for(
        12,
        workload.steps,
        cfg.ppo.mini_batch_size,
        cfg.ppo.epochs_per_batch,
    );
    cfg
}

fn weight_digest(runner: &TrainingRunner) -> String {
    format!(
        "{:016x}",
        crate::hash::fnv1a64(serde_json::to_vec(&runner.net).unwrap())
    )
}

fn emit(event: &str, data: Value) {
    let record = serde_json::Map::from_iter([
        ("measurement".to_owned(), Value::String(event.to_owned())),
        ("data".to_owned(), data),
    ]);
    println!("{}", Value::Object(record));
}

pub fn spread(values: &[f64]) -> Value {
    assert!(!values.is_empty() && values.iter().all(|value| value.is_finite()));
    let mut sorted = values.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    let median = f64::midpoint(sorted[(sorted.len() - 1) / 2], sorted[sorted.len() / 2]);
    json!({"n": sorted.len(), "min": sorted[0], "median": median,
        "max": sorted[sorted.len() - 1]})
}

fn measure(workload: Workload) {
    let split = synthetic_split();
    for algo in [Algorithm::Imitation, Algorithm::Ppo] {
        let ratios = SEEDS
            .into_iter()
            .enumerate()
            .map(|(index, seed)| {
                let cfg = config(algo, seed, workload);
                rounds::paired(&cfg, &split, workload.measured_rounds, index % 2 == 0)
            })
            .collect::<Vec<_>>();
        let optional_spread = |values: Vec<f64>| (!values.is_empty()).then(|| spread(&values));
        emit(
            "paired_ratio_spread",
            json!({
                "algorithm": algo,
                "training_overlap_over_sync_each_throughput":
                    spread(&ratios.iter().map(|(ratio, _)| *ratio).collect::<Vec<_>>()),
                "validation_cold_overlap_elapsed": spread(
                    &ratios.iter().map(|(_, effect)| effect.cold_overlap).collect::<Vec<_>>()
                ),
                "validation_reference_cache_elapsed": optional_spread(
                    ratios.iter().filter_map(|(_, effect)| effect.cached_reference).collect()
                ),
                "validation_combined_elapsed": optional_spread(
                    ratios.iter().filter_map(|(_, effect)| effect.combined).collect()
                ),
            }),
        );
    }
}

#[test]
#[ignore = "opt-in CPU timing with Full certification and recovery"]
fn cpu_training_validation_and_recovery() {
    measure(SMALL);
}

#[test]
#[ignore = "larger opt-in CPU workload with Full certification and recovery"]
fn cpu_training_validation_and_recovery_larger() {
    measure(LARGER);
}
