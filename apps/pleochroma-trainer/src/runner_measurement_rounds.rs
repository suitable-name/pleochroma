//! Paired production rounds. The explicit synchronization control removes update overlap.

use super::{
    Algorithm, DatasetSplit, RunConfig, TrainingRunner, Value, emit, json, validation,
    weight_digest,
};
use crate::{
    runner::{
        IterationReport,
        measurement_instrumentation::{self, RolloutSamples},
    },
    stats::observations::{IterationTiming, UpdateEvent},
};
use std::time::Instant;

#[derive(Clone, Copy)]
enum Arm {
    SyncEach,
    Overlap,
}

impl Arm {
    const fn name(self) -> &'static str {
        match self {
            Self::SyncEach => "explicit_sync_each_round",
            Self::Overlap => "production_overlap",
        }
    }

    fn synchronize(self, runner: &mut TrainingRunner) -> f64 {
        if matches!(self, Self::SyncEach) {
            drain(runner)
        } else {
            0.0
        }
    }
}

struct Row {
    iteration: IterationReport,
    timing: IterationTiming,
    probes: RolloutSamples,
    gates: [usize; 6],
    labelled_samples: usize,
    iterate_secs: f64,
    explicit_sync_secs: f64,
    imitation: bool,
}

impl Row {
    const fn semantic_counts(&self) -> [usize; 4] {
        [
            self.timing.steps,
            self.timing.accepted,
            self.timing.evaluations,
            self.iteration.labels_this_round,
        ]
    }

    fn report(&self) -> Value {
        let Self {
            iteration,
            timing,
            probes,
            gates,
            labelled_samples,
            iterate_secs,
            explicit_sync_secs,
            imitation,
        } = self;
        json!({
            "iteration": timing.iteration, "iteration_wall_secs": iterate_secs,
            "explicit_sync_wall_secs": explicit_sync_secs, "timeline": timing,
            "work": iteration.diagnostics, "accepted_steps": timing.accepted,
            "candidate_evaluations": timing.evaluations,
            "gate_rejections": {"unsafe": gates[0], "unsolvable": gates[1], "not_closed": gates[2],
                "girdle": gates[3], "manufacturability": gates[4], "not_improved": gates[5]},
            "labelled_samples": labelled_samples, "labels_this_round": iteration.labels_this_round,
            "verified_oracle_gain_mean": iteration.oracle_gain_mean,
            "mean_step_reward": iteration.mean_step_reward, "label_union_wall_secs": iteration.label_secs,
            "rollout_secs": iteration.rollout_secs, "forward_ms": iteration.rollout_forward_ms,
            "rollout_scheduling": iteration.rollout_scheduling,
            "update_wait_secs": iteration.update_wait_secs,
            "policy_and_dispatch": probes.report(timing.steps, *imitation),
        })
    }
}

fn drain(runner: &mut TrainingRunner) -> f64 {
    let entered = Instant::now();
    runner.sync_update().unwrap();
    entered.elapsed().as_secs_f64()
}

fn step(runner: &mut TrainingRunner, arm: Arm) -> Row {
    let started = Instant::now();
    let (iteration, probes) = measurement_instrumentation::capture(|| {
        runner
            .iterate(&mut || true)
            .unwrap()
            .expect("round completes")
    });
    let iterate_secs = started.elapsed().as_secs_f64();
    let explicit_sync_secs = arm.synchronize(runner);
    let stats = runner.stats();
    let timing = stats.telemetry.last_iteration.as_ref().unwrap();
    let gates = [
        stats.rej_unsafe,
        stats.rej_unsolvable,
        stats.rej_not_closed,
        stats.rej_girdle,
        stats.rej_manufacturability,
        stats.rej_not_improved,
    ];
    assert!(timing.complete);
    assert_eq!(timing.steps, runner.cfg.rollout_size);
    assert_eq!(timing.steps, timing.accepted + gates.iter().sum::<usize>());
    assert!(
        runner
            .slots
            .iter()
            .all(|slot| runner.split.train.contains(&slot.entry))
    );
    let imitation = runner.cfg.algo == Algorithm::Imitation;
    assert_eq!(iteration.diagnostics.evaluation_counts_exact, Some(true));
    Row {
        iteration,
        timing: timing.clone(),
        probes,
        gates,
        labelled_samples: stats.labelled_samples,
        iterate_secs,
        explicit_sync_secs,
        imitation,
    }
}

struct Run {
    runner: TrainingRunner,
    rows: Vec<Row>,
    throughput: f64,
    continued: Window,
}

struct Window {
    secs: f64,
    drain_secs: f64,
    rows: Vec<Row>,
}

impl Window {
    fn rates(&self) -> Value {
        let total = |column| {
            self.rows
                .iter()
                .map(|row| row.semantic_counts()[column])
                .sum::<usize>()
        };
        let rate = |count: usize| f64::from(u32::try_from(count).unwrap()) / self.secs;
        let scales = self
            .rows
            .iter()
            .map(|row| row.iteration.diagnostics.candidate_scales_attempted)
            .sum::<usize>();
        json!({
            "window_wall_secs_including_drain": self.secs, "final_drain_wall_secs": self.drain_secs,
            "non_overlapping_iterate_sync_and_drain_secs": self.rows.iter()
                .map(|row| row.iterate_secs + row.explicit_sync_secs).sum::<f64>() + self.drain_secs,
            "steps_per_second": rate(total(0)), "accepted_steps_per_second": rate(total(1)),
            "candidate_evaluations_per_second": rate(total(2)),
            "steps": total(0), "accepted_steps": total(1), "candidate_evaluations": total(2),
            "attempted_candidate_scales": scales, "attempted_candidate_scales_per_second": rate(scales),
            "rounds": self.rows.iter().map(Row::report).collect::<Vec<_>>(),
        })
    }

    fn assert_same_work(&self, other: &Self) {
        assert_eq!(
            self.rows
                .iter()
                .map(Row::semantic_counts)
                .collect::<Vec<_>>(),
            other
                .rows
                .iter()
                .map(Row::semantic_counts)
                .collect::<Vec<_>>(),
        );
    }
}

fn window(runner: &mut TrainingRunner, arm: Arm, rounds: usize) -> Window {
    let started = Instant::now();
    let rows = (0..rounds).map(|_| step(runner, arm)).collect();
    let drain_secs = drain(runner);
    Window {
        secs: started.elapsed().as_secs_f64(),
        drain_secs,
        rows,
    }
}

fn learner_evidence(runner: &TrainingRunner, first_measured: usize) -> &[UpdateEvent] {
    let updates = &runner.stats.telemetry.updates[first_measured..];
    assert!(updates.iter().all(|update| update.applied() > 0));
    match runner.cfg.algo {
        Algorithm::Ppo => {
            assert!(updates.iter().all(|update| update.ppo.is_some()));
        }
        Algorithm::Imitation => {
            let action_support: usize = updates
                .iter()
                .map(|update| {
                    update
                        .imitation
                        .expect("imitation update")
                        .applied_action_samples
                })
                .sum();
            assert!(
                action_support > 0,
                "the measured schedule must train the verified action head"
            );
        }
    }
    updates
}

fn resume(
    cfg: &RunConfig,
    split: &DatasetSplit,
    checkpoint: &std::path::Path,
    arm: Arm,
    expected: &TrainingRunner,
) -> Window {
    let started = Instant::now();
    let mut resumed = TrainingRunner::new_for_recovery(cfg.clone(), split.clone()).unwrap();
    let init_secs = started.elapsed().as_secs_f64();
    let restore_started = Instant::now();
    resumed.restore_recovery(checkpoint).unwrap();
    let restore_secs = restore_started.elapsed().as_secs_f64();
    let continued = window(&mut resumed, arm, 1);
    assert_eq!(
        resumed.net, expected.net,
        "restored update must preserve the learning trajectory"
    );
    assert_eq!(resumed.stats.total_steps, expected.stats.total_steps);
    assert_eq!(resumed.stats.diagnostics, expected.stats.diagnostics);
    assert_eq!(
        resumed.updater.update_count().unwrap(),
        expected.updater.update_count().unwrap()
    );
    let resumed_weights = weight_digest(&resumed);
    let stop_started = Instant::now();
    assert!(resumed.iterate(&mut || false).unwrap().is_none());
    let interruption_secs = stop_started.elapsed().as_secs_f64();
    assert_eq!(resumed.stats.total_steps, expected.stats.total_steps);
    assert_eq!(weight_digest(&resumed), resumed_weights);
    emit(
        "restored_continuation",
        json!({
            "arm": arm.name(), "algorithm": cfg.algo, "seed": cfg.seed,
            "quiescent_interruption_wall_secs_after_continuation": interruption_secs,
            "runner_init_secs": init_secs, "restore_secs": restore_secs,
            "weights": weight_digest(&resumed), "window": continued.rates(),
        }),
    );
    continued
}

fn run_arm(cfg: &RunConfig, split: &DatasetSplit, arm: Arm, measured_rounds: usize) -> Run {
    let started = Instant::now();
    let mut runner = TrainingRunner::new(cfg.clone(), split.clone()).unwrap();
    assert_eq!(runner.device_label(), crate::runner::CPU_LABEL);
    let init_secs = started.elapsed().as_secs_f64();
    let initial_weights = weight_digest(&runner);
    let warmup = window(&mut runner, arm, 1);
    let measured = window(&mut runner, arm, measured_rounds);
    let after_training_weights = weight_digest(&runner);
    assert_ne!(initial_weights, after_training_weights);
    let updates = learner_evidence(&runner, 1);
    assert_eq!(updates.len(), measured_rounds);
    for (offset, update) in updates.iter().enumerate() {
        assert_eq!(update.rollout, offset + 1);
    }
    let measured_steps = u32::try_from(cfg.rollout_size * measured_rounds).unwrap();
    let throughput = f64::from(measured_steps) / measured.secs;
    let temporary = tempfile::tempdir().unwrap();
    let checkpoint = temporary.path().join("checkpoint");
    std::fs::create_dir(&checkpoint).unwrap();
    let checkpoint_started = Instant::now();
    runner.save_recovery(&checkpoint).unwrap();
    let checkpoint_secs = checkpoint_started.elapsed().as_secs_f64();
    let continued = window(&mut runner, arm, 1);
    let restored = resume(cfg, split, &checkpoint, arm, &runner);
    continued.assert_same_work(&restored);
    emit(
        "training_arm",
        json!({
            "algorithm": cfg.algo, "seed": cfg.seed, "arm": arm.name(),
            "initialization_wall_secs": init_secs, "checkpoint_wall_secs": checkpoint_secs,
            "initial_weights": initial_weights, "trained_weights": after_training_weights,
            "continuation_weights": weight_digest(&runner),
            "learning_curve": runner.stats.telemetry.updates,
            "warmup": warmup.rates(), "measured": measured.rates(),
            "uninterrupted_continuation": continued.rates(),
            "policy": format!("{cfg:?}"), "effective_slots": cfg.effective_workers(),
            "tier_slots": split.max_tiers, "corpus": split.recovery_identity(),
            "corpus_relationship": "fixture-derived synthetic variants, one common ancestor",
            "cpu_pool_threads": crate::runner::cpu_pool_threads(),
            "build_provenance": crate::provenance::BuildProvenance::current(Some(runner.device_label())),
            "memory": {"process_rss_bytes": host_rss_bytes("VmRSS:"),
                "process_lifetime_peak_rss_bytes": host_rss_bytes("VmHWM:"), "device_peak_bytes": null},
            "device_utilization": null,
            "window_note": "wall clock includes measurement collection; phase counters may overlap",
        }),
    );
    Run {
        runner,
        rows: measured.rows,
        throughput,
        continued,
    }
}

fn host_rss_bytes(field: &str) -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let kib = status
        .lines()
        .find_map(|line| line.strip_prefix(field))?
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()?;
    kib.checked_mul(1024)
}

pub(super) fn paired(
    cfg: &RunConfig,
    split: &DatasetSplit,
    measured_rounds: usize,
    control_first: bool,
) -> (f64, validation::Effects) {
    let (mut control, mut current) = if control_first {
        let control = run_arm(cfg, split, Arm::SyncEach, measured_rounds);
        let current = run_arm(cfg, split, Arm::Overlap, measured_rounds);
        (control, current)
    } else {
        let current = run_arm(cfg, split, Arm::Overlap, measured_rounds);
        let control = run_arm(cfg, split, Arm::SyncEach, measured_rounds);
        (control, current)
    };
    assert_eq!(control.runner.net, current.runner.net);
    assert_eq!(
        control.runner.stats.total_steps,
        current.runner.stats.total_steps
    );
    control.continued.assert_same_work(&current.continued);
    for (left, right) in control.rows.iter().zip(&current.rows) {
        assert_eq!(left.semantic_counts(), right.semantic_counts());
    }
    let ratio = current.throughput / control.throughput;
    emit(
        "paired_training",
        json!({
            "seed": cfg.seed, "algorithm": cfg.algo, "control_first": control_first,
            "overlap_over_sync_each_steps_per_second": ratio,
            "ppo_sync_control_note": "PPO already waits for its update; explicit synchronization is a no-op",
        }),
    );
    let effects = validation::paired(&mut control.runner, &mut current.runner, control_first);
    (ratio, effects)
}
