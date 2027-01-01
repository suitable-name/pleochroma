//! Capture and reconstruct each logical worker's saved training episode.
use super::{
    Arc, CacheSnapshot, DatasetSplit, Deserialize, EnvExecution, EnvKind, EpisodePosition,
    EpisodeSnapshot, GemstoneObservation, LabelCache, RunConfig, RunnerError, Serialize, Slot,
    TrainingProgress, draw_weights, pick_target, pool, restore_training_env,
};
#[cfg(feature = "gui")]
use super::{MaterialLabel, sampled_source_material};

#[derive(Serialize, Deserialize)]
pub(super) struct SlotState {
    pub(super) seed: u64,
    pub(super) pos: usize,
    pub(super) entry: usize,
    pub(super) rejected_steps: usize,
    pub(super) episode: EpisodeSnapshot,
    pub(super) observation: GemstoneObservation,
    pub(super) label_cache: Option<CacheSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) scheduled_pos: Option<usize>,
}

/// Legacy slots recorded only the successfully built entry. All positions reachable by
/// striding from this worker share its residue modulo `gcd(workers, train_len)`. Rewind a
/// displaced position to the closest preceding one on that cycle, including across wrap.
pub(super) const fn legacy_scheduled_pos(
    selected: usize,
    worker: usize,
    workers: usize,
    train_len: usize,
) -> usize {
    let (mut period, mut remainder) = (train_len, workers);
    while remainder != 0 {
        (period, remainder) = (remainder, period % remainder);
    }
    let rewind = (selected % period + period - worker % period) % period;
    (selected + train_len - rewind) % train_len
}

impl SlotState {
    pub(super) fn capture(slot: &Slot) -> Result<Self, RunnerError> {
        let episode = match &slot.env {
            EnvKind::Optimizer(env) => env.snapshot_episode()?,
            EnvKind::Retarget(env) => env.snapshot_episode()?,
        };
        Ok(Self {
            seed: slot.seed,
            pos: slot.position.selected,
            entry: slot.entry,
            rejected_steps: slot.rejected_steps,
            episode,
            observation: slot.obs.clone(),
            label_cache: slot.label_cache.snapshot(slot.env.current_design())?,
            scheduled_pos: Some(slot.position.scheduled),
        })
    }

    pub(super) fn restore(
        self,
        cfg: &RunConfig,
        split: &DatasetSplit,
        worker: usize,
        execution: Option<&Arc<EnvExecution>>,
    ) -> Result<Slot, RunnerError> {
        if split.train.get(self.pos) != Some(&self.entry) {
            return Err(RunnerError::Data(
                "recovery slot is outside its training split".into(),
            ));
        }
        let candidate = self.scheduled_pos.unwrap_or(self.pos);
        if candidate >= split.train.len() {
            return Err(RunnerError::Data(
                "recovery slot is outside its training split".into(),
            ));
        }
        let scheduled = if cfg.corpus_mode {
            legacy_scheduled_pos(
                candidate,
                worker,
                cfg.effective_workers(),
                split.train.len(),
            )
        } else {
            self.pos
        };
        if self.scheduled_pos.is_some_and(|saved| saved != scheduled) {
            return Err(RunnerError::Data(
                "recovery slot has an invalid scheduled training position".into(),
            ));
        }
        let item = split
            .entries
            .get(self.entry)
            .ok_or_else(|| RunnerError::Data("recovery slot refers to a missing design".into()))?;
        let design = &item.design;
        let authored = item.authored_material.as_ref();
        let target = pick_target(cfg, self.seed, design, authored)?;
        let env = restore_training_env(
            cfg,
            design,
            target.as_ref(),
            draw_weights(cfg.objectives, self.seed),
            self.seed,
            authored,
            (&self.episode, execution),
        )?;
        // Observations are the exact input consumed by the next forward pass, not a fresh
        // re-measurement. Checking the recomputed structure catches incompatible code/data.
        if env.build_observation() != self.observation {
            return Err(RunnerError::Data(
                "recovery observation differs from its reconstructed episode".into(),
            ));
        }
        let label_cache = LabelCache::restore(self.label_cache, env.current_design())?;
        #[cfg(feature = "gui")]
        let (src, tgt) = {
            let (source_name, _, _) = sampled_source_material(self.seed, design, authored)?;
            let src = MaterialLabel {
                name: source_name,
                n_d: env.source_material().n_d,
            };
            let tgt = target.map_or_else(
                || src.clone(),
                |target| MaterialLabel {
                    name: target.name,
                    n_d: target.material.n_d,
                },
            );
            (src, tgt)
        };
        Ok(Slot {
            seed: self.seed,
            env,
            position: EpisodePosition {
                scheduled,
                selected: self.pos,
            },
            entry: self.entry,
            #[cfg(feature = "gui")]
            src,
            #[cfg(feature = "gui")]
            tgt,
            obs: self.observation,
            rejected_steps: self.rejected_steps,
            label_cache,
        })
    }
}

pub(super) fn restore_slots(
    states: Vec<SlotState>,
    cfg: &RunConfig,
    split: &DatasetSplit,
    execution: Option<&Arc<EnvExecution>>,
    progress: &TrainingProgress,
) -> Result<Vec<Slot>, RunnerError> {
    let count = states.len();
    let costs = states
        .iter()
        .map(|state| {
            split
                .entries
                .get(state.entry)
                .map_or(1, |entry| entry.design.tiers.len() as u64)
        })
        .collect::<Vec<_>>();
    let mut pending = states.into_iter().map(Some).collect::<Vec<_>>();
    progress.phase("restore episode geometry", count);
    pool::run_items_ranked(
        &mut pending,
        &costs,
        pool::pass_threads(count),
        |index, state, _| {
            let state = state
                .take()
                .expect("each saved slot is restored exactly once");
            let task = progress.task(format!(
                "restore slot {}/{} design {} (saved optical scores)",
                index + 1,
                count,
                state.entry,
            ));
            let result = state.restore(cfg, split, index, execution);
            drop(task);
            result
        },
    )
    .into_iter()
    .collect()
}
