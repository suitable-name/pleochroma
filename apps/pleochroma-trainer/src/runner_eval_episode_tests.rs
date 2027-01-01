use super::{
    super::{EvalFidelity, EvalPasses, pool, recovery::Journal},
    *,
};
use crate::runner::{CPU_LABEL, CUDA_LABEL, TrainingRunner, progress::ValidationPassProgress};
use pleochroma_ai::{env::RetargetEnv, model::Prng};
use std::sync::atomic::{AtomicUsize, Ordering};

fn job(runner: &TrainingRunner) -> EvalJob<'_> {
    EvalJob {
        net: &runner.net,
        backend: CPU_LABEL,
        inference: None,
        execution: None,
        split: &runner.split,
        cfg: &runner.cfg,
        fidelity: EvalFidelity::Fast,
        seed: 7,
        passes: EvalPasses::default(),
        progress: &runner.progress,
        cancellation: &runner.cancellation,
    }
}

fn short_env(runner: &TrainingRunner, steps: usize) -> EnvKind {
    let EnvKind::Retarget(source) = &runner.slots[0].env else {
        panic!("retarget fixture")
    };
    let mut config = source.config().clone();
    config.max_steps = steps;
    EnvKind::Retarget(Box::new(
        RetargetEnv::new(source.base_design().clone(), config).unwrap(),
    ))
}

fn clone_env(env: &EnvKind) -> EnvKind {
    let EnvKind::Retarget(source) = env else {
        panic!("retarget fixture")
    };
    EnvKind::Retarget(Box::new(
        RetargetEnv::from_episode(
            source.base_design().clone(),
            source.config().clone(),
            &source.snapshot_episode().unwrap(),
        )
        .unwrap(),
    ))
}

fn tail() -> pool::Tail {
    pool::Tail {
        unfinished: AtomicUsize::new(1),
        pool_width: 1,
        shared_pool: false,
    }
}

fn progress<'a>(runner: &TrainingRunner, tail: &'a pool::Tail) -> CaseProgress<'a> {
    CaseProgress {
        task: runner
            .progress
            .validation_task("recovery regression".into(), 1, 0),
        case: 1,
        entry: 0,
        tail,
    }
}

fn bytes(value: &impl Serialize) -> Vec<u8> {
    rmp_serde::to_vec_named(value).unwrap()
}

#[test]
// Slow in the test profile: this is the suite's only deployment coverage and runs full
// rollout deployments per mode (Fast and Full), each evaluating many optical poses.
fn deployment_stops_at_eight_rejections_and_uses_full_endpoints_in_both_modes() {
    use pleochroma_ai::{inference::DEFAULT_STALL_STEPS, model::TrainingMode};
    for mode in [TrainingMode::Optimizer, TrainingMode::Retarget] {
        let mut runner = crate::runner::tests::fixture_runner_with(|cfg| {
            cfg.mode = mode;
            cfg.max_step_deg = None;
            cfg.line_search = pleochroma_ai::env::DEFAULT_LINE_SEARCH.to_vec();
        });
        runner.net.sens_head.weights.fill(0.0);
        runner.net.sens_head.biases.fill(0.0);
        runner.net.action_head.weights.fill(0.0);
        runner.net.action_head.biases.fill(0.0);
        let tail = tail();
        let progress = progress(&runner, &tail);
        let fast = job(&runner);
        let full = EvalJob {
            fidelity: EvalFidelity::Full,
            ..fast
        };
        let defaults = fast.deployment_config();
        let env = &runner.slots[0].env;
        assert!(!fast.needs_deployment_rollout(env, &defaults));
        assert!(full.needs_deployment_rollout(env, &defaults));
        let device = EvalJob {
            backend: crate::runner::GPU_LABEL,
            ..fast
        };
        assert!(device.needs_deployment_rollout(env, &defaults));
        let root = tempfile::tempdir().unwrap();
        let journal = Journal::open(&root.path().join("fast"), fast, &[0], &[(0, None)]).unwrap();
        let cpu_case = journal.case(0, 0, None);
        let mut endpoints = Vec::new();
        for job in [fast, full] {
            let super::super::DesignResult::Figures(figures) = job
                .evaluate_design_with_recovery(
                    0,
                    None,
                    &progress,
                    (job.fidelity == EvalFidelity::Fast).then_some(&cpu_case),
                    None,
                )
                .unwrap()
            else {
                panic!("fixture must score at deployment fidelity");
            };
            let case = figures.case;
            assert_eq!(case.deployment_steps, Some(DEFAULT_STALL_STEPS));
            assert_eq!(case.deployed_score, case.deployment_base_score);
            endpoints.push(case.deployed_score.unwrap());
        }
        assert_eq!(endpoints[0], endpoints[1]);
        // Simulate a finished device diagnostic with no device worker left. Completing
        // deployment must evaluate the host actor and commit a separate recoverable pass.
        let journal = Journal::open(&root.path().join("gpu"), device, &[0], &[(0, None)]).unwrap();
        let device_case = journal.case(0, 0, None);
        let diagnostic: PassSnapshot = cpu_case.load("pass-model").unwrap().unwrap();
        device_case.save("pass-model", &diagnostic).unwrap();
        let super::super::DesignResult::Figures(result) = device
            .evaluate_design_with_recovery(0, None, &progress, Some(&device_case), None)
            .unwrap()
        else {
            panic!("host deployment must succeed without a device worker")
        };
        assert_eq!(result.case.deployed_score, Some(endpoints[0]));
        let deployed: PassSnapshot = device_case.load("pass-deployment").unwrap().unwrap();
        assert!(deployed.done && matches!(deployed.pilot, Pilot::Deployment));
        assert_eq!(deployed.steps, DEFAULT_STALL_STEPS);
    }
}

#[test]
fn terminal_pass_restores_without_a_policy_worker_or_step_reexecution() {
    let runner = crate::runner::tests::fixture_runner_with(|_| {});
    let evaluation = job(&runner);
    let mut env = short_env(&runner, 1);
    let mut restored_env = clone_env(&env);
    let directory = tempfile::tempdir().unwrap();
    let journal = Journal::open(directory.path(), evaluation, &[0], &[(0, None)]).unwrap();
    let part = journal.case(0, 0, None);
    let tail = tail();
    let progress = progress(&runner, &tail);
    assert!(needs_policy(&part, false).unwrap());
    let played = evaluation
        .play(
            &mut env,
            Pilot::Model,
            &mut InferenceScratch::default(),
            &progress,
            Some(&part),
        )
        .unwrap();
    assert_eq!(played.steps, 1);
    assert!(!needs_policy(&part, false).unwrap());
    assert!(
        needs_policy(&part, true).unwrap(),
        "sampled pass is still missing"
    );
    let no_worker = EvalJob {
        backend: CUDA_LABEL,
        ..evaluation
    };
    let restored = no_worker
        .play(
            &mut restored_env,
            Pilot::Model,
            &mut InferenceScratch::default(),
            &progress,
            Some(&part),
        )
        .unwrap();
    assert!(restored.restored_complete);
    assert_eq!(restored.obs, played.obs);
    assert_eq!(restored.evaluations, played.evaluations);
    assert_eq!(restored.seconds.to_bits(), played.seconds.to_bits());
    assert_eq!(restored_env.current_design(), env.current_design());
    assert_eq!(restored_env.step_count(), 1);
}

fn stochastic_trials() -> [(bool, bool, Pilot); 3] {
    [
        (
            true,
            false,
            Pilot::Noise {
                rng: Prng::new(17),
                std: 0.3,
            },
        ),
        (
            false,
            true,
            Pilot::Sampled {
                rng: Prng::new(17),
                explore_std: Some(0.3),
            },
        ),
        (
            true,
            true,
            Pilot::Sampled {
                rng: Prng::new(37),
                explore_std: Some(0.3),
            },
        ),
    ]
}

#[test]
fn resuming_a_completed_step_preserves_stochastic_rng_geometry_and_counts() {
    let runner = crate::runner::tests::fixture_runner_with(|_| {});
    let evaluation = job(&runner);
    let baseline = short_env(&runner, 3);
    let directory = tempfile::tempdir().unwrap();
    let journal = Journal::open(directory.path(), evaluation, &[0], &[(0, None)]).unwrap();
    let tail = tail();
    let progress = progress(&runner, &tail);
    for (trial, (lr, norm, pilot)) in stochastic_trials().into_iter().enumerate() {
        let expected_parts = journal.case(trial * 2, 0, None);
        let resumed_parts = journal.case(trial * 2 + 1, 0, None);
        let part = format!("pass-{}", pilot.key());
        let mut expected_env = clone_env(&baseline);
        evaluation
            .play(
                &mut expected_env,
                pilot.clone(),
                &mut InferenceScratch::default(),
                &progress,
                Some(&expected_parts),
            )
            .unwrap();
        let mut interrupted = clone_env(&baseline);
        let obs = interrupted.reset(evaluation.seed);
        let mut snapshot = PassSnapshot::start(
            &interrupted,
            pilot.clone(),
            Optics::from_global(&obs.global),
        )
        .unwrap();
        evaluation
            .play_step(
                &mut interrupted,
                &mut snapshot,
                &mut InferenceScratch::default(),
                &progress,
                None,
            )
            .unwrap();
        snapshot.episode = interrupted.snapshot_episode().unwrap();
        resumed_parts.save(&part, &snapshot).unwrap();
        let mut cfg = runner.cfg.clone();
        if lr {
            cfg.imitation.learning_rate *= 0.5;
        }
        if norm {
            cfg.imitation.max_grad_norm *= 2.0;
        }
        let overridden = EvalJob {
            cfg: &cfg,
            ..evaluation
        };
        let reopened = Journal::open(directory.path(), overridden, &[0], &[(0, None)]).unwrap();
        let reopened_parts = reopened.case(trial * 2 + 1, 0, None);
        let mut resumed = clone_env(&baseline);
        overridden
            .play(
                &mut resumed,
                pilot,
                &mut InferenceScratch::default(),
                &progress,
                Some(&reopened_parts),
            )
            .unwrap();
        let mut expected: PassSnapshot = expected_parts.load(&part).unwrap().unwrap();
        let mut actual: PassSnapshot = reopened_parts.load(&part).unwrap().unwrap();
        expected.elapsed_seconds = 0.0;
        actual.elapsed_seconds = 0.0;
        assert_eq!(bytes(&actual), bytes(&expected));
        assert_eq!(
            resumed.build_observation(),
            expected_env.build_observation()
        );
    }
}

#[test]
fn teacher_probe_continues_from_its_durable_search_after_permitted_overrides() {
    let runner = crate::runner::tests::fixture_runner_with(|_| {});
    let original = job(&runner);
    let env = short_env(&runner, 2);
    let tail = tail();
    let progress = progress(&runner, &tail);
    let directory = tempfile::tempdir().unwrap();
    let journal = Journal::open(directory.path(), original, &[0], &[(0, None)]).unwrap();
    let part = journal.case(0, 0, None);
    let step = env.max_step_deg();
    let h = runner.cfg.label_h_deg.unwrap_or(step);
    let interrupted =
        work::oracle_with_recovery(&env, h, &runner.cfg.line_search, &tail, None, &|snapshot| {
            part.save("oracle-teacher-000000", snapshot)
                .map_err(|error| error.to_string())?;
            Err("test interruption after a committed probe".into())
        });
    assert!(matches!(interrupted, Err(error) if error.contains("test interruption")));
    let expected = original
        .recovered_oracle_action(&env, step, 0, &progress, None)
        .unwrap();

    let mut cfg = runner.cfg.clone();
    cfg.imitation.learning_rate *= 0.5;
    cfg.imitation.max_grad_norm *= 2.0;
    let overridden = EvalJob {
        cfg: &cfg,
        ..original
    };
    let reopened = Journal::open(directory.path(), overridden, &[0], &[(0, None)]).unwrap();
    let resumed = reopened.case(0, 0, None);
    let actual = overridden
        .recovered_oracle_action(&env, step, 0, &progress, Some(&resumed))
        .unwrap();
    assert_eq!(actual.0.deltas_deg, expected.0.deltas_deg);
    assert_eq!(actual.1, expected.1);
    // DOC-07: teacher progress reports the one-based oracle step of the search just run.
    let teacher = observed_pass(&runner, &Pilot::Oracle).teacher.unwrap();
    assert_eq!(teacher.step, 1);
    let second = overridden
        .recovered_oracle_action(&env, step, 1, &progress, Some(&resumed))
        .unwrap();
    assert_eq!(second.0.deltas_deg, expected.0.deltas_deg);
    let teacher = observed_pass(&runner, &Pilot::Oracle).teacher.unwrap();
    assert_eq!(teacher.step, 2);
}

#[test]
fn only_terminal_and_oracle_steps_commit_before_the_interval() {
    let runner = crate::runner::tests::fixture_runner_with(|_| {});
    let env = short_env(&runner, 3);
    let pilot = Pilot::Noise {
        rng: Prng::new(17),
        std: 0.3,
    };
    let mut state = PassSnapshot::start(&env, pilot, Optics::default()).unwrap();
    assert!(
        !commit_due(&state, Duration::ZERO),
        "replayable steps are batched"
    );
    assert!(commit_due(&state, COMMIT_INTERVAL));
    state.done = true;
    assert!(
        commit_due(&state, Duration::ZERO),
        "the completed-pass record is never batched"
    );
    let oracle = PassSnapshot::start(&env, Pilot::Oracle, Optics::default()).unwrap();
    assert!(
        commit_due(&oracle, Duration::ZERO),
        "teacher journals are keyed by step"
    );
}

fn observed_pass(runner: &TrainingRunner, pilot: &Pilot) -> ValidationPassProgress {
    runner.progress.snapshot().validation_cases[0].passes[pilot.key()].clone()
}

fn start_pass(
    evaluation: EvalJob<'_>,
    env: &mut EnvKind,
    pilot: Pilot,
    journal: &CaseJournal,
    progress: &CaseProgress<'_>,
) -> PassSnapshot {
    let obs = env.reset(evaluation.seed);
    let state = PassSnapshot::start(env, pilot, Optics::from_global(&obs.global)).unwrap();
    journal
        .save(&format!("pass-{}", state.pilot.key()), &state)
        .unwrap();
    state.report_position(progress, true);
    state
}

#[test]
fn forced_step_publication_reports_only_confirmed_positions_and_reopens_correctly() {
    for (pilot, horizon) in [
        (
            Pilot::Noise {
                rng: Prng::new(17),
                std: 0.3,
            },
            1,
        ),
        (Pilot::Oracle, 2),
    ] {
        check_forced_publication(&pilot, horizon);
    }
}

fn check_forced_publication(pilot: &Pilot, horizon: usize) {
    let runner = crate::runner::tests::fixture_runner_with(|_| {});
    let evaluation = job(&runner);
    let base = short_env(&runner, horizon);
    let dir = tempfile::tempdir().unwrap();
    let journal = Journal::open(dir.path(), evaluation, &[0], &[(0, None)]).unwrap();
    let part = format!("pass-{}", pilot.key());
    let tail = tail();
    let progress = progress(&runner, &tail);
    let mut uninterrupted = clone_env(&base);
    let expected = evaluation
        .play(
            &mut uninterrupted,
            pilot.clone(),
            &mut InferenceScratch::default(),
            &progress,
            None,
        )
        .unwrap();

    for (trial, fail_after_replacement) in [false, true].into_iter().enumerate() {
        let case = journal.case(trial, 0, None);
        let mut env = clone_env(&base);
        let mut state = start_pass(evaluation, &mut env, pilot.clone(), &case, &progress);
        evaluation
            .play_step(
                &mut env,
                &mut state,
                &mut InferenceScratch::default(),
                &progress,
                None,
            )
            .unwrap();
        assert!(commit_due(&state, Duration::ZERO));
        assert!(state.done || matches!(pilot, Pilot::Oracle));
        let error = evaluation
            .finish_step(
                &env,
                &mut state,
                &progress,
                Duration::ZERO,
                Some(|state: &PassSnapshot| {
                    let live = observed_pass(&runner, pilot);
                    assert_eq!(
                        live.completed,
                        ValidationPassPosition {
                            steps: 1,
                            terminal: state.done
                        }
                    );
                    assert_eq!(live.durable, Some(ValidationPassPosition::default()));
                    if fail_after_replacement {
                        case.save(&part, state)?;
                    }
                    Err(RunnerError::Data("publication interrupted".into()))
                }),
            )
            .unwrap_err();
        assert!(error.to_string().contains("publication interrupted"));
        assert_eq!(
            observed_pass(&runner, pilot).durable,
            Some(ValidationPassPosition::default())
        );

        let reopened = Journal::open(dir.path(), evaluation, &[0], &[(0, None)]).unwrap();
        let case = reopened.case(trial, 0, None);
        let published: PassSnapshot = case.load(&part).unwrap().unwrap();
        assert_eq!(published.steps, usize::from(fail_after_replacement));
        let mut resumed = clone_env(&base);
        let played = evaluation
            .play(
                &mut resumed,
                pilot.clone(),
                &mut InferenceScratch::default(),
                &progress,
                Some(&case),
            )
            .unwrap();
        assert_eq!(played.restored_complete, published.done);
        assert_replayed(&expected, &played);
        assert_eq!(resumed.current_design(), uninterrupted.current_design());
        let final_position = observed_pass(&runner, pilot);
        assert!(final_position.completed.terminal);
        assert_eq!(final_position.durable, Some(final_position.completed));
    }
}

fn assert_replayed(expected: &Played, resumed: &Played) {
    assert_eq!(expected.obs, resumed.obs);
    assert_eq!(expected.steps, resumed.steps);
    assert_eq!(expected.evaluations, resumed.evaluations);
    assert_eq!(expected.evaluations_exact, resumed.evaluations_exact);
    assert_eq!(expected.attempted_scales, resumed.attempted_scales);
    assert_eq!(
        expected.speculative_evaluations,
        resumed.speculative_evaluations
    );
    assert_eq!(expected.accepted, resumed.accepted);
    assert_eq!(expected.rejections, resumed.rejections);
    assert_eq!(
        expected.action_rms_sum.to_bits(),
        resumed.action_rms_sum.to_bits()
    );
}

#[test]
fn failure_inside_a_policy_step_keeps_the_reset_durable() {
    let runner = crate::runner::tests::fixture_runner_with(|_| {});
    let evaluation = job(&runner);
    let no_worker = EvalJob {
        backend: CUDA_LABEL,
        ..evaluation
    };
    let mut env = short_env(&runner, 1);
    let mut expected_env = clone_env(&env);
    let dir = tempfile::tempdir().unwrap();
    let journal = Journal::open(dir.path(), evaluation, &[0], &[(0, None)]).unwrap();
    let case = journal.case(0, 0, None);
    let tail = tail();
    let progress = progress(&runner, &tail);
    let failure = no_worker.play(
        &mut env,
        Pilot::Model,
        &mut InferenceScratch::default(),
        &progress,
        Some(&case),
    );
    assert!(
        matches!(failure, Err(RunnerError::Data(message)) if message.contains("no inference worker"))
    );
    assert_eq!(
        observed_pass(&runner, &Pilot::Model).completed,
        ValidationPassPosition::default()
    );
    assert_eq!(
        observed_pass(&runner, &Pilot::Model).durable,
        Some(ValidationPassPosition::default())
    );
    let reopen = Journal::open(dir.path(), evaluation, &[0], &[(0, None)]).unwrap();
    let case = reopen.case(0, 0, None);
    let expected = evaluation
        .play(
            &mut expected_env,
            Pilot::Model,
            &mut InferenceScratch::default(),
            &progress,
            None,
        )
        .unwrap();
    let actual = evaluation
        .play(
            &mut env,
            Pilot::Model,
            &mut InferenceScratch::default(),
            &progress,
            Some(&case),
        )
        .unwrap();
    assert_replayed(&expected, &actual);
}

#[test]
fn batched_steps_and_a_stop_at_a_safe_boundary_replay_from_the_last_save() {
    let runner = crate::runner::tests::fixture_runner_with(|_| {});
    let evaluation = job(&runner);
    let pilot = Pilot::Noise {
        rng: Prng::new(117),
        std: 0.3,
    };
    let base = short_env(&runner, 3);
    let dir = tempfile::tempdir().unwrap();
    let journal = Journal::open(dir.path(), evaluation, &[0], &[(0, None)]).unwrap();
    let case = journal.case(0, 0, None);
    let tail = tail();
    let progress = progress(&runner, &tail);
    let mut env = clone_env(&base);
    let mut state = start_pass(evaluation, &mut env, pilot.clone(), &case, &progress);
    let mut scratch = InferenceScratch::default();

    evaluation
        .play_step(&mut env, &mut state, &mut scratch, &progress, None)
        .unwrap();
    assert!(
        !evaluation
            .finish_step(
                &env,
                &mut state,
                &progress,
                Duration::ZERO,
                Some(|_: &PassSnapshot| panic!("the ordinary step should be batched")),
            )
            .unwrap()
    );
    assert_eq!(observed_pass(&runner, &pilot).completed.steps, 1);
    assert_eq!(observed_pass(&runner, &pilot).durable.unwrap().steps, 0);

    evaluation
        .play_step(&mut env, &mut state, &mut scratch, &progress, None)
        .unwrap();
    runner.cancellation.store(true, Ordering::Relaxed);
    let stopped = evaluation.finish_step(
        &env,
        &mut state,
        &progress,
        COMMIT_INTERVAL,
        Some(|_: &PassSnapshot| panic!("cancellation must prevent publication")),
    );
    assert!(matches!(
        stopped,
        Err(RunnerError::Env(pleochroma_ai::env::EnvError::Cancelled))
    ));
    assert_eq!(observed_pass(&runner, &pilot).completed.steps, 2);
    assert_eq!(observed_pass(&runner, &pilot).durable.unwrap().steps, 0);

    runner.cancellation.store(false, Ordering::Relaxed);
    let reopened = Journal::open(dir.path(), evaluation, &[0], &[(0, None)]).unwrap();
    let case = reopened.case(0, 0, None);
    let saved: PassSnapshot = case.load("pass-noise").unwrap().unwrap();
    assert_eq!(saved.steps, 0);
    let mut replayed = clone_env(&base);
    let actual = evaluation
        .play(
            &mut replayed,
            pilot.clone(),
            &mut scratch,
            &progress,
            Some(&case),
        )
        .unwrap();
    let mut fresh = clone_env(&base);
    let expected = evaluation
        .play(&mut fresh, pilot, &mut scratch, &progress, None)
        .unwrap();
    assert_replayed(&expected, &actual);
}

#[test]
fn stop_inside_batched_teacher_work_replays_from_the_last_teacher_record() {
    let runner = crate::runner::tests::fixture_runner_with(|_| {});
    let evaluation = job(&runner);
    let mut env = short_env(&runner, 1);
    let mut reference = clone_env(&env);
    let dir = tempfile::tempdir().unwrap();
    let journal = Journal::open(dir.path(), evaluation, &[0], &[(0, None)]).unwrap();
    let case = journal.case(0, 0, None);
    let tail = tail();
    let progress = progress(&runner, &tail);
    start_pass(evaluation, &mut env, Pilot::Oracle, &case, &progress);
    let publisher = Mutex::new(TeacherProgress::new(1, None));
    let now = Instant::now();
    let part = "oracle-teacher-000000";
    let h = runner.cfg.label_h_deg.unwrap_or_else(|| env.max_step_deg());
    let result =
        work::oracle_with_recovery(&env, h, &runner.cfg.line_search, &tail, None, &|snapshot| {
            let units = snapshot.completed_units();
            if units >= 3 {
                runner.cancellation.store(true, Ordering::Relaxed);
            }
            publisher.lock().unwrap().record(
                snapshot,
                &progress,
                || now,
                || evaluation.check_execution(),
                |saved| {
                    assert_eq!(
                        saved.completed_units(),
                        1,
                        "intermediate units should be batched"
                    );
                    case.save(part, saved)
                },
            )
        });
    assert!(result.is_err());
    let teacher = publisher.into_inner().unwrap();
    assert!(matches!(
        teacher.error,
        Some(RunnerError::Env(pleochroma_ai::env::EnvError::Cancelled))
    ));
    let interrupted = observed_pass(&runner, &Pilot::Oracle);
    assert_eq!(interrupted.completed.steps, 0);
    assert_eq!(interrupted.durable.unwrap().steps, 0);
    let teacher = interrupted.teacher.unwrap();
    assert_eq!(teacher.completed_units, 3);
    assert_eq!(teacher.durable_units, Some(1));

    runner.cancellation.store(false, Ordering::Relaxed);
    let reopened = Journal::open(dir.path(), evaluation, &[0], &[(0, None)]).unwrap();
    let case = reopened.case(0, 0, None);
    let saved: TeacherSearchSnapshot = case.load(part).unwrap().unwrap();
    assert_eq!(saved.completed_units(), 1);
    let expected = evaluation
        .play(
            &mut reference,
            Pilot::Oracle,
            &mut InferenceScratch::default(),
            &progress,
            None,
        )
        .unwrap();
    let actual = evaluation
        .play(
            &mut env,
            Pilot::Oracle,
            &mut InferenceScratch::default(),
            &progress,
            Some(&case),
        )
        .unwrap();
    assert_replayed(&expected, &actual);
    assert_eq!(reference.current_design(), env.current_design());
    assert!(
        observed_pass(&runner, &Pilot::Oracle)
            .durable
            .unwrap()
            .terminal
    );
}

#[test]
fn malformed_pass_state_and_changed_distribution_are_refused() {
    let runner = crate::runner::tests::fixture_runner_with(|_| {});
    let mut env = short_env(&runner, 1);
    let pilot = Pilot::Noise {
        rng: Prng::new(17),
        std: 0.3,
    };
    let state = PassSnapshot::start(&env, pilot.clone(), Optics::default()).unwrap();
    let mut corrupt = state.clone();
    corrupt.steps = 1;
    assert!(corrupt.restore(&mut env, &pilot, false).is_err());
    corrupt = state.clone();
    corrupt.elapsed_seconds = f64::NAN;
    assert!(corrupt.restore(&mut env, &pilot, false).is_err());
    assert!(
        state
            .restore(
                &mut env,
                &Pilot::Noise {
                    rng: Prng::new(17),
                    std: 0.5
                },
                false,
            )
            .is_err()
    );
}

#[test]
fn validation_baseline_restore_uses_evaluation_fidelity_not_training_mixture() {
    let runner = crate::runner::tests::fixture_runner_with(|_| {});
    let mut cfg = runner.cfg.clone();
    cfg.train_fidelity = pleochroma_cut_core::optimize::ObjectiveFidelity::Full;
    let item = &runner.split.entries[0];
    let seed = 7;
    let target =
        super::super::pick_target(&cfg, seed, &item.design, item.authored_material.as_ref())
            .unwrap();
    let weights = super::super::draw_weights(cfg.objectives, seed);
    let fidelity = pleochroma_cut_core::optimize::ObjectiveFidelity::Fast;
    let env = super::super::build_env(
        &cfg,
        &item.design,
        target.as_ref(),
        weights,
        (Some(fidelity), None),
        seed,
        item.authored_material.as_ref(),
    )
    .unwrap();
    let restored = crate::runner::envs::build_eval_env_from_episode(
        &cfg,
        &item.design,
        target.as_ref(),
        weights,
        seed,
        item.authored_material.as_ref(),
        crate::runner::envs::EvalRecovery {
            snapshot: &env.snapshot_episode().unwrap(),
            fidelity,
            execution: None,
        },
    )
    .unwrap();
    assert_eq!(restored.build_observation(), env.build_observation());
}

/// DOC-07: the durability guide documents the code's two-second commit interval.
#[test]
fn durability_guide_states_the_commit_interval() {
    assert_eq!(COMMIT_INTERVAL, Duration::from_secs(2));
    let guide = include_str!("../THROUGHPUT_DIAGNOSTICS.md");
    let collapsed = guide.split_whitespace().collect::<Vec<_>>().join(" ");
    for expected in [
        "At the next successful step boundary after two seconds have elapsed since the previous publication",
        "then at snapshot boundaries after two seconds have elapsed since the previous teacher publication for that step",
        "The two-second interval is a batching threshold checked at safe boundaries.",
        "There is no two-second bound on lost work.",
    ] {
        assert!(collapsed.contains(expected), "{expected}");
    }
}

/// DOC-07: a failed teacher save is latched and blocks later callbacks from publishing.
#[test]
fn a_failed_teacher_publication_latches_and_blocks_later_callbacks() {
    let runner = crate::runner::tests::fixture_runner_with(|_| {});
    let evaluation = job(&runner);
    let env = short_env(&runner, 1);
    let tail = tail();
    let progress = progress(&runner, &tail);
    let h = runner.cfg.label_h_deg.unwrap_or_else(|| env.max_step_deg());
    let captured = Mutex::new(Vec::new());
    work::oracle_with_recovery(&env, h, &runner.cfg.line_search, &tail, None, &|snapshot| {
        captured.lock().unwrap().push(snapshot.clone());
        Ok(())
    })
    .unwrap();
    let snapshots = captured.into_inner().unwrap();
    assert!(
        snapshots.len() >= 2,
        "the fixture search reports successive units"
    );
    let first = &snapshots[0];
    let later = snapshots.last().unwrap();
    assert_eq!(first.completed_units(), 1);
    assert!(later.completed_units() > first.completed_units());

    let publisher = Mutex::new(TeacherProgress::new(1, None));
    let now = Instant::now();
    let saves = AtomicUsize::new(0);
    let error = publisher
        .lock()
        .unwrap()
        .record(
            first,
            &progress,
            || now,
            || evaluation.check_execution(),
            |_snapshot| {
                saves.fetch_add(1, Ordering::Relaxed);
                Err(RunnerError::Data("test teacher publication failure".into()))
            },
        )
        .unwrap_err();
    assert!(error.contains("test teacher publication failure"));
    assert_eq!(saves.load(Ordering::Relaxed), 1);
    let teacher = observed_pass(&runner, &Pilot::Oracle).teacher.unwrap();
    assert_eq!(teacher.step, 1);
    assert_eq!(teacher.completed_units, 1);
    assert_eq!(teacher.durable_units, None);

    let error = publisher
        .lock()
        .unwrap()
        .record(
            later,
            &progress,
            || now + COMMIT_INTERVAL,
            || evaluation.check_execution(),
            |_snapshot| {
                saves.fetch_add(1, Ordering::Relaxed);
                Ok(())
            },
        )
        .unwrap_err();
    assert!(error.contains("test teacher publication failure"));
    assert_eq!(
        saves.load(Ordering::Relaxed),
        1,
        "the latched failure blocks another save"
    );
    let teacher = observed_pass(&runner, &Pilot::Oracle).teacher.unwrap();
    assert_eq!(teacher.step, 1);
    assert_eq!(teacher.completed_units, 1);
    assert_eq!(teacher.durable_units, None);
}
