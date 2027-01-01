// Compiled as a downstream caller by the environment module's doc test.
use pleochroma_ai::env::{
    ContinuousTierAction, GemstoneRlEnv, OptimizerEnv, OptimizerEnvConfig, RetargetEnv,
    RetargetEnvConfig,
};
use pleochroma_cut_core::{BuiltinMaterials, Design, MaterialSelection};

macro_rules! check_legacy_search {
    ($env:expr) => {{
        let new_env = $env;
        let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build().unwrap();
        let forbidden = || -> bool { panic!("legacy capacity callback was invoked") };
        let mut serial = new_env();
        let mut legacy = new_env();
        let measured = serial.score_gradient_fd(0.25);
        let blind = vec![None; measured.len()];
        for slopes in [&measured, &blind] {
            for scales in [&[][..], &[f64::NAN, 1.0, 0.5, 0.25][..]] {
                let score = legacy.current_score();
                let expected = serial.oracle_outcome(slopes, scales);
                for flag in [false, true] {
                    let actual = pool.install(|| legacy.oracle_outcome_with(slopes, scales, flag));
                    assert_eq!(actual, expected);
                }
                let actual = pool.install(|| {
                    legacy.oracle_outcome_adaptive(slopes, scales, &forbidden)
                });
                assert_eq!(actual, expected);
                assert_eq!(legacy.current_score(), score);
                assert_eq!(legacy.step_count(), 0);
            }
        }

        let tiers = legacy.current_design().tiers.len();
        let actions = [
            ContinuousTierAction::new(vec![0.4; tiers]),
            ContinuousTierAction::new(vec![-0.4; tiers]),
            ContinuousTierAction::new(vec![0.0; tiers]),
            ContinuousTierAction::new(Vec::new()),
        ];
        for action in &actions {
            for scales in [&[][..], &[f64::NAN, 0.25, 1.0, 0.5][..]] {
                let _ = serial.reset(42);
                let expected = serial.step_scaled(action, scales);
                for flag in [false, true] {
                    let _ = legacy.reset(42);
                    let actual = pool.install(|| legacy.step_scaled_with(action, scales, flag));
                    assert_eq!(actual, expected);
                    assert_eq!(legacy.current_design(), serial.current_design());
                }
                let _ = legacy.reset(42);
                let actual = pool.install(|| legacy.step_scaled_adaptive(action, scales, &forbidden));
                assert_eq!(actual, expected);
                assert_eq!(legacy.current_design(), serial.current_design());

                let _ = legacy.reset(42);
                let actual = pool.install(|| {
                    let mut work = legacy.prepare_step_scaled_adaptive(action, scales, &forbidden);
                    assert!(legacy.advance_step_adaptive(&mut work, &forbidden).unwrap());
                    legacy.complete_step(work).unwrap()
                });
                assert_eq!(actual, expected);
                assert_eq!(legacy.current_design(), serial.current_design());
                assert_eq!(legacy.step_count(), serial.step_count());
                assert_eq!(legacy.last_components(), serial.last_components());
            }
        }
    }};
}

fn optimizer_legacy_search_preserves_ordered_results() {
    check_legacy_search!(|| {
        OptimizerEnv::new(Design::concave_fixture(), OptimizerEnvConfig::default()).unwrap()
    });
}

fn retarget_legacy_search_preserves_ordered_results() {
    check_legacy_search!(|| {
        let target = MaterialSelection {
            name: Some("Sapphire".to_owned()),
            ..MaterialSelection::none()
        }
        .resolve(&BuiltinMaterials);
        RetargetEnv::new(Design::concave_fixture(), RetargetEnvConfig::new_with_target(target))
            .unwrap()
    });
}

fn main() {
    optimizer_legacy_search_preserves_ordered_results();
    retarget_legacy_search_preserves_ordered_results();
}
