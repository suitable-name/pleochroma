//! Build new environments and sampling state before replacing the installed slots.

use super::{
    Arc, AtomicBool, DatasetSplit, EnvError, EnvExecution, EpisodePosition, Optics, Ordering, Prng,
    RunConfig, RunnerError, SKIPPED_PREFIX, Slot, TrainingRunner, build_slot, pool,
    scheduled_entry, teacher::slot_phase,
};

pub(super) struct StagedSlots {
    slots: Vec<Slot>,
    rng: Prng,
    warnings: Vec<String>,
}

pub(super) struct SlotBuild<'a> {
    cfg: &'a RunConfig,
    split: &'a DatasetSplit,
    execution: Option<&'a Arc<EnvExecution>>,
    cancellation: &'a AtomicBool,
}

impl<'a> SlotBuild<'a> {
    pub(super) fn new(runner: &'a TrainingRunner, cfg: &'a RunConfig) -> Self {
        Self {
            cfg,
            split: &runner.split,
            execution: runner.execution.as_ref(),
            cancellation: &runner.cancellation,
        }
    }

    fn check(&self) -> Result<(), RunnerError> {
        if self.cancellation.load(Ordering::Relaxed) {
            return Err(RunnerError::Env(EnvError::Cancelled));
        }
        if let Some(execution) = self.execution {
            execution.check().map_err(RunnerError::Data)?;
        }
        Ok(())
    }

    fn build(
        &self,
        pos: EpisodePosition,
        entry: usize,
        seed: u64,
    ) -> Result<Result<Slot, EnvError>, RunnerError> {
        self.check()?;
        build_slot(self.cfg, self.split, pos, entry, seed, self.execution)
    }

    pub(super) fn retry(
        &self,
        mut pos: EpisodePosition,
        mut entry: usize,
        seed: u64,
        mut error: EnvError,
        warnings: &mut Vec<String>,
    ) -> Result<Slot, RunnerError> {
        loop {
            let title = &self.split.entries[entry].title;
            if !self.cfg.corpus_mode {
                return Err(RunnerError::Data(format!(
                    "the selected design '{title}' cannot be trained: {error}"
                )));
            }
            warnings.push(format!("{SKIPPED_PREFIX}'{title}': {error}"));
            pos = pos.fallback(self.split.train.len());
            if pos.selected == pos.scheduled {
                return Err(RunnerError::Data(format!(
                    "no sampled training design builds an environment for this target/objective: {error}"
                )));
            }
            entry = self.split.train[pos.selected];
            match self.build(pos, entry, seed)? {
                Ok(slot) => return Ok(slot),
                Err(next_error) => error = next_error,
            }
        }
    }
}

impl TrainingRunner {
    pub(super) fn stage_slots(
        &self,
        cfg: &RunConfig,
        focus: usize,
    ) -> Result<StagedSlots, RunnerError> {
        let build = SlotBuild::new(self, cfg);
        build.check()?;
        let n = cfg.effective_workers();
        let mut rng = self.rng.clone();
        let starts = (0..n)
            .map(|w| {
                let (pos, entry) = scheduled_entry(cfg.corpus_mode, &self.split.train, focus, w)?;
                Ok((pos, entry, rng.next_u64()))
            })
            .collect::<Result<Vec<_>, RunnerError>>()?;
        let attempts = pool::run_indexed(n, pool::pass_threads(n), |i| {
            let (pos, entry, seed) = starts[i];
            build.build(pos, entry, seed)
        });
        let mut slots = Vec::with_capacity(n);
        let mut warnings = Vec::new();
        for ((pos, entry, seed), attempt) in starts.into_iter().zip(attempts) {
            build.check()?;
            slots.push(match attempt? {
                Ok(slot) => slot,
                Err(error) => build.retry(pos, entry, seed, error, &mut warnings)?,
            });
        }
        build.check()?;
        Ok(StagedSlots {
            slots,
            rng,
            warnings,
        })
    }

    pub(super) fn install_rebuilt_slots(&mut self, staged: StagedSlots) {
        let previous_width = self.label_phases.len();
        self.label_phases.truncate(staged.slots.len());
        self.label_phases.extend(
            (previous_width..staged.slots.len())
                .map(|slot| slot_phase(self.cfg.label_every, 0, slot)),
        );
        self.slots = staged.slots;
        self.rng = staged.rng;
        self.warnings.extend(staged.warnings);
        self.clear_rollout();
        self.normalizer.reset();
        if let Some(first) = self.slots.first() {
            self.stats.baseline = Some(Optics::from_global(&first.obs.global));
            self.stats.current = self.stats.baseline;
        }
    }
}
