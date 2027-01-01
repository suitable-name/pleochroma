//! Evaluate and retain the sampled, noise and teacher reference passes.

use super::{
    CaseProgress, DesignFigures, EnvKind, EvalJob, InferenceScratch, Pilot, Prng, RunnerError,
    recovery,
};

impl EvalJob<'_> {
    /// Every reference starts from the model pass's identical stone, material and objective.
    pub(super) fn reference_passes(
        &self,
        env: &mut EnvKind,
        salted: u64,
        scratch: &mut InferenceScratch,
        progress: &CaseProgress<'_>,
        figures: &mut DesignFigures,
        journals: (
            Option<&recovery::CaseJournal>,
            Option<&recovery::CaseJournal>,
        ),
    ) -> Result<f64, RunnerError> {
        let mut seconds = 0.0;
        if self.passes.sampled {
            let pilot = Pilot::Sampled {
                rng: Prng::new(salted),
                explore_std: self.explore_std(),
            };
            let replay = self.replay(env, pilot, scratch, progress, journals.0)?;
            seconds += replay.seconds;
            figures.sampled_final_score = Some(replay.score);
            figures.case.sampled_final_score = Some(replay.score);
            figures.case.sampled_evaluations = Some(replay.evaluations);
            figures.case.sampled_evaluations_exact = replay.evaluations_exact;
            figures.case.sampled_attempted_scales = replay.attempted_scales;
            figures.case.sampled_speculative_evaluations = replay.speculative_evaluations;
        }
        if self.passes.noise {
            let pilot = Pilot::Noise {
                rng: Prng::new(salted),
                std: self.cfg.explore_std,
            };
            let replay = self.replay(env, pilot, scratch, progress, journals.1)?;
            seconds += replay.seconds;
            figures.case.noise_final_score = Some(replay.score);
            figures.case.noise_evaluations = Some(replay.evaluations);
            figures.case.noise_evaluations_exact = replay.evaluations_exact;
            figures.case.noise_attempted_scales = replay.attempted_scales;
            figures.case.noise_speculative_evaluations = replay.speculative_evaluations;
            figures.case.noise_reference_cached = replay.restored_complete;
        }
        if self.passes.oracle {
            let replay = self.replay(env, Pilot::Oracle, scratch, progress, journals.1)?;
            seconds += replay.seconds;
            figures.oracle_final_score = Some(replay.score);
            figures.case.oracle_final_score = Some(replay.score);
            figures.case.oracle_evaluations = Some(replay.evaluations);
            figures.case.oracle_evaluations_exact = replay.evaluations_exact;
            figures.case.oracle_attempted_scales = replay.attempted_scales;
            figures.case.oracle_speculative_evaluations = replay.speculative_evaluations;
            figures.case.oracle_steps = Some(replay.steps);
            figures.case.oracle_seconds = Some(pleochroma::cast::f64_to_f32(replay.seconds));
            figures.case.oracle_reference_cached = replay.restored_complete;
        }
        figures.case.references_cached =
            figures.case.noise_reference_cached || figures.case.oracle_reference_cached;
        Ok(seconds)
    }
}
