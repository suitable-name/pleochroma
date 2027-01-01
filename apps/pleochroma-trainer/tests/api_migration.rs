//! API-01: the trainer uses the ordered serial search entry points, never the deprecated
//! compatibility bridges.

const RUNNER_ENV: &str = include_str!("../src/runner_env.rs");
const RUNNER_ROLLOUT_STAGES: &str = include_str!("../src/runner_rollout_stages.rs");
const RUNNER_EVAL_EPISODE: &str = include_str!("../src/runner_eval_episode.rs");
const RUNNER_EVAL_WORK: &str = include_str!("../src/runner_eval_work.rs");

const LEGACY_CALLS: [&str; 6] = [
    "step_scaled_with(",
    "step_scaled_adaptive(",
    "oracle_outcome_with(",
    "oracle_outcome_adaptive(",
    "prepare_step_scaled_adaptive(",
    "advance_step_adaptive(",
];

fn assert_no_legacy_search_calls(file: &str, source: &str) {
    for call in LEGACY_CALLS {
        assert!(
            !source.contains(call),
            "{file} must call the serial search entry points, not the legacy bridge `{call}`"
        );
    }
}

/// API-01: the trainer dispatch sites call the serial step and oracle entry points only; none of
/// the six deprecated parallel and adaptive compatibility bridges appears in the runner sources.
#[test]
fn trainer_never_calls_the_legacy_parallel_search_bridges() {
    for (file, source) in [
        ("runner_env.rs", RUNNER_ENV),
        ("runner_rollout_stages.rs", RUNNER_ROLLOUT_STAGES),
        ("runner_eval_episode.rs", RUNNER_EVAL_EPISODE),
        ("runner_eval_work.rs", RUNNER_EVAL_WORK),
    ] {
        assert_no_legacy_search_calls(file, source);
    }
}
