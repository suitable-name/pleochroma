//! Fixed-cohort evaluation and cached validation references.

use super::{
    Algorithm, EvalFidelity, EvalPasses, EvalReport, OracleCache, RunnerError, TrainingRunner,
    eval::{self, OracleKey},
};
use crate::stats::{
    matched::MatchedDiagnostic,
    observations::{EvaluationIdentity, Phase},
};
use std::{path::Path, time::Instant};

#[cfg(test)]
thread_local! {
    static DIAGNOSTIC_COMPARISONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl TrainingRunner {
    /// Identity of the cohort, physics, and evaluation settings used for model selection.
    #[must_use]
    pub fn validation_identity(&self, count: usize) -> String {
        self.evaluation_configuration(self.split.validation_prefix(count))
    }

    fn evaluation_configuration(&self, entries: &[usize]) -> String {
        let key = OracleKey::new(&self.cfg, entries, self.cfg.seed, self.max_step_deg())
            .with_environment(self.execution.is_some());
        format!("{}:{key:?}", self.device_label)
    }
    /// Fixed coverage-oriented cohort from validation only. The same stones every pass;
    /// its stratified mean is not a population-unbiased generalization estimate.
    #[must_use]
    pub fn validation_entries(&self, count: usize) -> Vec<usize> {
        self.split.validation_cohort(count)
    }

    /// Plays one model episode per entry (the policy mean, projected, stepped with the run's
    /// line search) and averages the results; `passes` adds one stochastic episode per design
    /// ([`EvalReport::mean_improvement_sampled`]) and/or one finite-difference oracle episode
    /// ([`EvalReport::mean_improvement_oracle`]). Retarget targets and objective weights are
    /// drawn from `seed` and the entry, so every pass scores the same stone against the same
    /// target under the same weights. The report also records the default deployment policy's
    /// certified Full endpoint. When diagnostics use another rollout fidelity, step size or
    /// line search, a separate deterministic episode supplies that endpoint.
    ///
    /// The designs are handed one at a time to the persistent CPU pool, at most one thread per
    /// design. Every outcome lands in the slot of its entry and the reduction runs serially
    /// in entry order afterwards. GPU/CUDA policy requests share one bounded batching worker
    /// on the resolved training backend, initialized once from the last installed network.
    /// CPU evaluation uses the pure-Rust reference. Native CUDA also accelerates attached
    /// environment geometry/scoring; the oracle search stays on the bounded CPU pool.
    /// Floating point policy values can differ across backends and batch shapes.
    ///
    /// It plays the network as of the last installed update: [`Self::validate`] and
    /// [`Self::sync_update`] install the update in flight first, a bare `evaluate` (which only
    /// borrows the runner) does not.
    ///
    /// # Errors
    ///
    /// [`RunnerError`] for a material or network failure (the first one in entry order); a
    /// design whose environment cannot be built is counted in [`EvalReport::failed`] instead.
    pub fn evaluate(
        &self,
        entries: &[usize],
        fidelity: EvalFidelity,
        seed: u64,
        passes: EvalPasses,
    ) -> Result<EvalReport, RunnerError> {
        let started = Instant::now();
        let mut report = self.evaluate_with_recovery(entries, fidelity, seed, passes, None)?;
        let key = OracleKey::new(&self.cfg, entries, seed, self.max_step_deg())
            .with_environment(self.execution.is_some());
        report.observation = Some(self.evaluation_observation(
            self.frozen_weights()?,
            format!("{}:{key:?}:{fidelity:?}:{passes:?}", self.device_label),
            String::new(),
            entries.len(),
            started,
        ));
        Ok(report)
    }

    fn evaluate_with_recovery(
        &self,
        entries: &[usize],
        fidelity: EvalFidelity,
        seed: u64,
        passes: EvalPasses,
        directory: Option<&Path>,
    ) -> Result<EvalReport, RunnerError> {
        let job = eval::EvalJob {
            net: &self.net,
            backend: self.device_label,
            inference: None,
            execution: self.execution.as_ref(),
            split: &self.split,
            cfg: &self.cfg,
            fidelity,
            seed,
            passes,
            progress: &self.progress,
            cancellation: &self.cancellation,
        };
        if let Some(directory) = directory {
            let original = self.verified_legacy_validation_inputs()?;
            eval::evaluate_designs_with_legacy(job, entries, Some(directory), original)
        } else {
            eval::evaluate_designs(job, entries, None)
        }
    }

    /// Signed train minus held-out score drop from a matched sampled diagnostic.
    #[must_use]
    pub fn generalization_gap(&self) -> Option<f32> {
        self.holdout_exclusion_reason().is_none().then_some(())?;
        let validation = self.stats.telemetry.validation.as_ref()?;
        if !self.matches_diagnostic_configuration(validation) {
            return None;
        }
        let diagnostic = self.stats.telemetry.generalization.as_ref()?;
        diagnostic.difference.map(pleochroma::cast::f64_to_f32)
    }

    /// Why the last validation could not report a matched score gap.
    #[must_use]
    pub fn generalization_gap_reason(&self) -> &str {
        if let Some(reason) = self.holdout_exclusion_reason() {
            return reason;
        }
        if self
            .stats
            .telemetry
            .validation
            .as_ref()
            .is_some_and(|validation| !self.matches_diagnostic_configuration(validation))
        {
            return "the diagnostic configuration changed since validation";
        }
        self.stats
            .telemetry
            .generalization
            .as_ref()
            .and_then(|diagnostic| diagnostic.unavailable_reason.as_deref())
            .unwrap_or("no matched sampled diagnostic")
    }

    fn diagnostic_configuration(&self, evaluation: &str) -> String {
        format!(
            "{evaluation}:{}:{}:{:08x}",
            self.cfg.algo,
            self.cfg.max_rejected_steps,
            self.cfg.full_fidelity_frac.to_bits(),
        )
    }

    fn matches_diagnostic_configuration(&self, validation: &EvaluationIdentity) -> bool {
        // The observation and the dataset are stable until replaced. Compare just the live
        // settings on snapshots, and format the ordered cohort once per settings change.
        let key = self.diagnostic_configuration(&self.evaluation_configuration(&[]));
        let mut cached = self
            .diagnostic_configuration_match
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((saved_key, matches)) = cached.as_ref()
            && *saved_key == key
        {
            return *matches;
        }
        #[cfg(test)]
        DIAGNOSTIC_COMPARISONS.with(|count| count.set(count.get() + 1));

        let evaluation = self.validation_identity(validation.requested_designs);
        let matches =
            validation.diagnostic_configuration == self.diagnostic_configuration(&evaluation);
        *cached = Some((key, matches));
        matches
    }

    /// Validates on the fixed subset of `count` held-out designs at configured validation fidelity
    /// (callers pass [`RunConfig::validation_designs`]) and remembers the result as
    /// [`RunnerStats::last_validation`]. Each design is played by the model and sampled
    /// exploration policy. Fast validation also computes the oracle reference once; Full
    /// validation omits that expensive reference. The retarget target and the objective
    /// weights of each design are fixed by the run seed, so passes differ only by what the
    /// model learned.
    ///
    /// The oracle does not depend on the model, so it is played once: its drop is cached until
    /// something it depends on changes (the validation designs, the seed, the step limit, the
    /// task, the target settings, the line search, the objective sampling, the probe size), and
    /// a later report carries the cached figure with [`EvalReport::oracle_cached`] set.
    /// `None` when the validation split is empty.
    ///
    /// # Errors
    ///
    /// As [`Self::evaluate`].
    #[cfg(any(feature = "gui", test))]
    pub fn validate(&mut self, count: usize) -> Result<Option<EvalReport>, RunnerError> {
        self.validate_inner(count, None)
    }

    /// Continues validation from its durable case, pass, episode-step and oracle records.
    ///
    /// Use an exclusively owned directory for this validation iteration. Its full job identity
    /// must match before any work is reused. Model-independent reference records live beside
    /// the iteration directory and remain reusable when only the evaluated model changes.
    ///
    /// # Errors
    /// Returns evaluation errors, IO failures, or an incompatible/corrupt journal error.
    pub fn validate_with_recovery(
        &mut self,
        count: usize,
        directory: &Path,
    ) -> Result<Option<EvalReport>, RunnerError> {
        self.validate_inner(count, Some(directory))
    }

    fn validate_inner(
        &mut self,
        count: usize,
        directory: Option<&Path>,
    ) -> Result<Option<EvalReport>, RunnerError> {
        let started = Phase::Validation.start();
        let result = self.validate_frozen(count, directory);
        self.observe_external(Phase::Validation, started);
        result
    }

    fn validate_frozen(
        &mut self,
        count: usize,
        directory: Option<&Path>,
    ) -> Result<Option<EvalReport>, RunnerError> {
        self.check_cancellation()?;
        // The update in flight is part of the model being judged.
        self.sync_update()?;
        let started = Instant::now();
        self.progress.phase("validation", 0);
        let entries = self.validation_entries(count);
        if entries.is_empty() {
            return Ok(None);
        }
        let key = OracleKey::new(&self.cfg, &entries, self.cfg.seed, self.max_step_deg())
            .with_environment(self.execution.is_some());
        let cached = self
            .oracle_cache
            .as_ref()
            .filter(|cache| cache.key == key && complete_references(cache))
            .cloned();
        let passes = EvalPasses {
            sampled: true,
            oracle: cached.as_ref().and_then(|cache| cache.drop).is_none()
                && self.cfg.validation_fidelity == EvalFidelity::Fast,
            noise: self.cfg.algo == Algorithm::Imitation
                && cached.as_ref().and_then(|cache| cache.noise_drop).is_none(),
        };
        let mut report = self.evaluate_with_recovery(
            &entries,
            self.cfg.validation_fidelity,
            self.cfg.seed,
            passes,
            directory,
        )?;
        self.check_cancellation()?;
        if report.designs > 0 && report.failed == 0 {
            if let Some(cache) = &cached {
                restore_references(&mut report, cache);
            }
            self.oracle_cache = Some(OracleCache {
                key,
                drop: report.mean_improvement_oracle,
                noise_drop: report.mean_improvement_noise,
                cases: report.cases.clone(),
            });
        }
        self.record_validation(count, started, &mut report)?;
        self.stats.val_oracle = report.mean_improvement_oracle;
        self.stats.last_validation = Some(report.clone());
        Ok(Some(report))
    }

    fn record_validation(
        &mut self,
        count: usize,
        started: Instant,
        report: &mut EvalReport,
    ) -> Result<(), RunnerError> {
        let weights = self.frozen_weights()?;
        let diagnostic = self.matched_validation(count, &weights)?;
        self.check_cancellation()?;
        self.stats.telemetry.start_if_legacy();
        let evaluation = self.validation_identity(count);
        let diagnostic_configuration = self.diagnostic_configuration(&evaluation);
        let observation = self.evaluation_observation(
            weights,
            evaluation,
            diagnostic_configuration,
            count,
            started,
        );
        report.observation = Some(observation.clone());
        report.matched_diagnostic = Some(diagnostic.clone());
        self.stats.telemetry.validation = Some(observation);
        self.diagnostic_configuration_match = std::sync::Mutex::default();
        self.stats.telemetry.generalization = Some(diagnostic);
        Ok(())
    }

    fn frozen_weights(&self) -> Result<String, RunnerError> {
        let model = serde_json::to_vec(&self.net).map_err(|error| {
            RunnerError::Data(format!(
                "cannot identify frozen evaluation weights: {error}"
            ))
        })?;
        Ok(format!("{:016x}", crate::hash::fnv1a64(model)))
    }

    fn evaluation_observation(
        &self,
        weights: String,
        configuration: String,
        diagnostic_configuration: String,
        requested_designs: usize,
        started: Instant,
    ) -> EvaluationIdentity {
        EvaluationIdentity {
            iteration: self.stats.iteration,
            installed_adam_steps: self
                .stats
                .telemetry
                .updates
                .last()
                .filter(|event| event.adam_generation == self.stats.telemetry.adam_generation)
                .map(|event| event.adam_after),
            adam_generation: self.stats.telemetry.adam_generation,
            configuration,
            diagnostic_configuration,
            requested_designs,
            weights,
            host_secs: started.elapsed().as_secs_f64(),
        }
    }

    fn matched_validation(
        &self,
        count: usize,
        model: &str,
    ) -> Result<MatchedDiagnostic, RunnerError> {
        if let Some(reason) = self.holdout_exclusion_reason() {
            return Ok(MatchedDiagnostic::unavailable(model.to_owned(), reason));
        }
        let job = eval::EvalJob {
            net: &self.net,
            backend: self.device_label,
            inference: None,
            execution: self.execution.as_ref(),
            split: &self.split,
            cfg: &self.cfg,
            fidelity: self.cfg.validation_fidelity,
            seed: self.cfg.seed,
            passes: EvalPasses::default(),
            progress: &self.progress,
            cancellation: &self.cancellation,
        };
        eval::matched_diagnostics(job, count, model)
    }
}

/// A mean without all of its paired reference endpoints cannot suppress a fresh pass.
fn complete_references(cache: &OracleCache) -> bool {
    !cache.cases.is_empty()
        && (cache.drop.is_some() || cache.noise_drop.is_some())
        && cache.drop.is_none_or(f32::is_finite)
        && cache.noise_drop.is_none_or(f32::is_finite)
        && cache.cases.iter().all(|case| {
            case.failure.is_none()
                && case.base_score.is_some_and(f32::is_finite)
                && (cache.drop.is_none()
                    || case
                        .oracle_final_score
                        .zip(case.base_score)
                        .is_some_and(|(score, base)| score.is_finite() && score <= base)
                        && case.oracle_evaluations.is_some()
                        && case.oracle_steps.is_some()
                        && case
                            .oracle_seconds
                            .is_some_and(|seconds| seconds.is_finite() && seconds >= 0.0))
                && (cache.noise_drop.is_none()
                    || case
                        .noise_final_score
                        .zip(case.base_score)
                        .is_some_and(|(score, base)| score.is_finite() && score <= base))
        })
}

/// Restore only when every ordered case still has the identical context and baseline.
pub(super) fn restore_references(report: &mut EvalReport, cache: &OracleCache) {
    if report.failed > 0
        || report.designs == 0
        || report.designs != report.cases.len()
        || !complete_references(cache)
        || report.cases.len() != cache.cases.len()
        || !report.cases.iter().zip(&cache.cases).all(|(case, saved)| {
            case.failure.is_none()
                && case.design_id == saved.design_id
                && case.seed == saved.seed
                && case.objective == saved.objective
                && case.target_material == saved.target_material
                && case.source_material == saved.source_material
                && case.material_augmentation == saved.material_augmentation
                && case.target_augmentation == saved.target_augmentation
                && case.lighting == saved.lighting
                && case.shape_target == saved.shape_target
                && case.base_score.map(f32::to_bits) == saved.base_score.map(f32::to_bits)
        })
    {
        return;
    }
    report.mean_improvement_oracle = cache.drop.or(report.mean_improvement_oracle);
    report.mean_improvement_noise = cache.noise_drop.or(report.mean_improvement_noise);
    report.oracle_cached = cache.drop.is_some();
    report.noise_cached = cache.noise_drop.is_some();
    if let Some(counts) = &mut report.mean_counts {
        if report.oracle_cached {
            counts.oracle = cache
                .cases
                .iter()
                .filter(|case| case.oracle_final_score.is_some_and(f32::is_finite))
                .count();
        }
        if report.noise_cached {
            counts.noise = cache
                .cases
                .iter()
                .filter(|case| case.noise_final_score.is_some_and(f32::is_finite))
                .count();
        }
    }
    for (case, saved) in report.cases.iter_mut().zip(&cache.cases) {
        if report.oracle_cached {
            case.oracle_final_score = saved.oracle_final_score;
            case.oracle_evaluations = saved.oracle_evaluations;
            case.oracle_evaluations_exact = saved.oracle_evaluations_exact;
            case.oracle_attempted_scales = saved.oracle_attempted_scales;
            case.oracle_speculative_evaluations = saved.oracle_speculative_evaluations;
            case.oracle_steps = saved.oracle_steps;
            case.oracle_seconds = saved.oracle_seconds;
            case.oracle_reference_cached = true;
        }
        if report.noise_cached {
            case.noise_final_score = saved.noise_final_score;
            case.noise_evaluations = saved.noise_evaluations;
            case.noise_evaluations_exact = saved.noise_evaluations_exact;
            case.noise_attempted_scales = saved.noise_attempted_scales;
            case.noise_speculative_evaluations = saved.noise_speculative_evaluations;
            case.noise_reference_cached = true;
        }
        case.references_cached = case.oracle_reference_cached || case.noise_reference_cached;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        runner::slot_tests::{cpu_config, isolated_split},
        stats::HoldoutLineage,
    };

    #[test]
    fn diagnostic_snapshots_compare_the_ordered_cohort_once_per_changed_settings() {
        let mut runner = TrainingRunner::new(cpu_config(), isolated_split()).unwrap();
        let evaluation = runner.validation_identity(usize::MAX);
        let diagnostic_configuration = runner.diagnostic_configuration(&evaluation);
        runner.stats.telemetry.validation = Some(runner.evaluation_observation(
            "weights".to_owned(),
            evaluation,
            diagnostic_configuration,
            usize::MAX,
            Instant::now(),
        ));
        let mut diagnostic = MatchedDiagnostic::unavailable("weights".to_owned(), "synthetic");
        diagnostic.difference = Some(0.5);
        diagnostic.unavailable_reason = None;
        runner.stats.telemetry.generalization = Some(diagnostic);

        DIAGNOSTIC_COMPARISONS.set(0);
        for _ in 0..4 {
            assert_eq!(runner.generalization_gap(), Some(0.5));
        }
        assert_eq!(DIAGNOSTIC_COMPARISONS.get(), 1);
        let original = runner.cfg.max_rejected_steps;
        runner.cfg.max_rejected_steps = original + 1;
        assert_eq!(runner.generalization_gap(), None);
        assert_eq!(
            runner.generalization_gap_reason(),
            "the diagnostic configuration changed since validation"
        );
        assert_eq!(DIAGNOSTIC_COMPARISONS.get(), 2);

        runner.cfg.max_rejected_steps = original;
        assert_eq!(runner.generalization_gap(), Some(0.5));
        assert_eq!(DIAGNOSTIC_COMPARISONS.get(), 3);
    }

    /// P1-06 (subtask d235911e66e1d855): an unverified or contaminated lineage suppresses
    /// the generalization gap and the matched diagnostic used for model selection.
    #[test]
    fn lineage_suppresses_gap_and_best_validation() {
        let mut runner = TrainingRunner::new(cpu_config(), isolated_split()).unwrap();
        let evaluation = runner.validation_identity(usize::MAX);
        let diagnostic_configuration = runner.diagnostic_configuration(&evaluation);
        runner.stats.telemetry.validation = Some(runner.evaluation_observation(
            "weights".to_owned(),
            evaluation,
            diagnostic_configuration,
            usize::MAX,
            Instant::now(),
        ));
        let mut diagnostic = MatchedDiagnostic::unavailable("weights".to_owned(), "synthetic");
        diagnostic.difference = Some(0.5);
        diagnostic.unavailable_reason = None;
        runner.stats.telemetry.generalization = Some(diagnostic);
        assert_eq!(runner.generalization_gap(), Some(0.5));

        for lineage in [
            HoldoutLineage::Unverified,
            HoldoutLineage::Exposed,
            HoldoutLineage::SharedSmokeFixture,
        ] {
            runner.holdout_lineage = lineage;
            assert_eq!(runner.generalization_gap(), None, "{lineage:?}");
            let reason = lineage.exclusion_reason().unwrap();
            assert_eq!(runner.generalization_gap_reason(), reason, "{lineage:?}");
            assert_eq!(
                runner.holdout_exclusion_reason(),
                Some(reason),
                "{lineage:?}"
            );
            let matched = runner.matched_validation(usize::MAX, "weights").unwrap();
            assert_eq!(matched.difference, None, "{lineage:?}");
            assert_eq!(
                matched.unavailable_reason.as_deref(),
                Some(reason),
                "{lineage:?}"
            );
        }
    }
}
