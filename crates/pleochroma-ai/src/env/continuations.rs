//! Public staged work for dependency-aware training coordinators.

use super::{
    ContinuousTierAction, GemstoneObservation, OptimizerEnv, RetargetEnv, StagedWorkError, Step,
    StepWork, TeacherLabel, TeacherLabelWork, TierProbe, common::CoreStep,
};

const fn with_observation(
    outcome: CoreStep,
    observation: GemstoneObservation,
) -> Step<GemstoneObservation> {
    Step {
        observation,
        reward: outcome.reward,
        terminated: outcome.terminated,
        truncated: outcome.truncated,
        info: outcome.info,
    }
}

macro_rules! continuations {
    ($kind:ty) => {
        impl $kind {
            /// Prepare the first teacher-search candidate without waiting for CUDA optics.
            ///
            /// Use the exact state that produced `probes`; keep it unchanged until complete.
            pub fn prepare_teacher_label(
                &self,
                h_deg: f64,
                probes: &[TierProbe],
                scales: &[f64],
            ) -> TeacherLabelWork {
                self.prepare_teacher_label_adaptive(h_deg, probes, scales, &|| false)
            }

            /// Prepare teacher candidates. On a Rayon pool worker the phase's candidates always
            /// fan out; off a pool they do only while `parallel` reports spare capacity.
            pub fn prepare_teacher_label_adaptive(
                &self,
                h_deg: f64,
                probes: &[TierProbe],
                scales: &[f64],
                parallel: &(dyn Fn() -> bool + Sync),
            ) -> TeacherLabelWork {
                self.core
                    .prepare_teacher_label(h_deg, probes, scales, parallel)
            }

            /// Assemble a ready result and prepare the next teacher candidate on a worker.
            ///
            /// Returns true only when the entire finalizer is complete. Otherwise poll the
            /// work again before dispatching the next advance.
            ///
            /// # Errors
            /// Returns an error when the environment has changed since preparation.
            pub fn advance_teacher_label(
                &self,
                work: &mut TeacherLabelWork,
            ) -> Result<bool, StagedWorkError> {
                self.advance_teacher_label_adaptive(work, &|| false)
            }

            /// Advances ready results and optionally prepares the rest of the search in parallel.
            ///
            /// # Errors
            /// Returns an error when the environment has changed since preparation.
            pub fn advance_teacher_label_adaptive(
                &self,
                work: &mut TeacherLabelWork,
                parallel: &(dyn Fn() -> bool + Sync),
            ) -> Result<bool, StagedWorkError> {
                self.core.advance_teacher_label(work, parallel)
            }

            /// Consume a completed finalizer from this unchanged environment.
            ///
            /// # Errors
            /// Returns an error when the environment has changed or the search is incomplete.
            pub fn complete_teacher_label(
                &self,
                work: TeacherLabelWork,
            ) -> Result<TeacherLabel, StagedWorkError> {
                work.complete(&self.core)
            }

            /// Prepare the first usable scale without waiting for CUDA optics.
            ///
            /// Scales advance serially in input order. Keep this environment unchanged
            /// until committing the completed work.
            pub fn prepare_step_scaled(
                &self,
                action: &ContinuousTierAction,
                scales: &[f64],
            ) -> StepWork {
                self.core.prepare_step_scaled(action, scales)
            }

            /// Compatibility bridge to [`Self::prepare_step_scaled`]. The callback is never called.
            #[deprecated(
                since = "0.13.0",
                note = "use prepare_step_scaled for ordered scale search"
            )]
            pub fn prepare_step_scaled_adaptive(
                &self,
                action: &ContinuousTierAction,
                scales: &[f64],
                _parallel: &(dyn Fn() -> bool + Sync),
            ) -> StepWork {
                self.prepare_step_scaled(action, scales)
            }

            /// Assemble a ready result and prepare the next scale only after a rejection.
            ///
            /// Returns true only after the first accepted scale or the last rejection.
            /// Otherwise poll the work before dispatching the next advance.
            ///
            /// # Errors
            /// Returns an error when the environment has changed since preparation.
            pub fn advance_step(&self, work: &mut StepWork) -> Result<bool, StagedWorkError> {
                self.core.advance_step(work)
            }

            /// Compatibility bridge to [`Self::advance_step`]. The callback is never called.
            ///
            /// # Errors
            /// Returns an error when the environment has changed since preparation.
            #[deprecated(since = "0.13.0", note = "use advance_step for ordered scale search")]
            pub fn advance_step_adaptive(
                &self,
                work: &mut StepWork,
                _parallel: &(dyn Fn() -> bool + Sync),
            ) -> Result<bool, StagedWorkError> {
                self.advance_step(work)
            }

            /// Commit the completed step and build its resulting observation exactly once.
            ///
            /// # Errors
            /// Refuses foreign, stale or unfinished work without modifying the environment.
            pub fn complete_step(
                &mut self,
                work: StepWork,
            ) -> Result<Step<GemstoneObservation>, StagedWorkError> {
                let outcome = self.core.complete_step(work)?;
                Ok(with_observation(outcome, self.build_observation()))
            }
        }
    };
}

continuations!(OptimizerEnv);
continuations!(RetargetEnv);

#[cfg(test)]
#[path = "continuations_tests.rs"]
mod tests;
