//! Tests of the run of one step: determinism, diversity, the rating range, cancel, the tried
//! summary and the one-place rule of the final scoring. "Explore Further" is tested in
//! `further.rs`.
//!
//! The runs are Quick sized on the standard round brilliant, restricted to the two angle families
//! that every run includes, with two seeds each and no refinement. A run is traced once and shared
//! through [`quick`], so most tests read a finished result. A second tiny run adds probes and the
//! `Blocks` scope ([`probing`]); with `steps = 1` and every later-step number set it is still the
//! run of one step. No test pins a traced number. The multi-step run is tested in `deep.rs`.

use super::{
    assert_adds_up, brilliant, brilliant_base, deep::deep_options, diamond,
    golden::floating_pentalume, realized::assert_path_numbers,
};
use crate::explore::{
    EXPLORE_MODEL_VERSION,
    score::{FinalScorer, LocalScorer, ScoreFailure},
    search::{
        ExploreRun, candidate_seed, explore_design_run, explore_design_with, extend_chain,
        run_cache_key, run_cache_key_on,
    },
    sense::MeasuredFigures,
    types::{
        ExploreConfig, ExploreHooks, ExploreOptions, ExploreProgress, ExploreResult, ExploreStage,
        GatedStone, MoveFamily, MoveParams, NotTried, Path, PathId, RefineScope, ScoredOn,
    },
};
use pleochroma::{
    color::metrics::tilt_window_means,
    observation::{ObservationReason, ObservationStatus},
    optics::materials::GemMaterial,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

/// The Quick request of the tests: two seeds a family, no refinement, `lanes` lanes.
pub(super) fn quick_config(lanes: usize) -> ExploreConfig {
    let mut config = ExploreConfig::quick(7);
    config.budget.seeds_per_family = 2;
    config.budget.keep_per_family = 1;
    config.max_lanes = Some(lanes);
    config
}

/// Only the two angle families: M6 and M5 are controls, so they run whatever fired.
pub(super) fn quick_options() -> ExploreOptions {
    ExploreOptions {
        families: Some(BTreeSet::from([MoveFamily::Pavilion, MoveFamily::Crown])),
        ..ExploreOptions::default()
    }
}

/// No family at all: a run that senses the base and stops.
pub(super) fn sensing_only() -> ExploreOptions {
    ExploreOptions {
        families: Some(BTreeSet::new()),
        ..ExploreOptions::default()
    }
}

/// A Quick run of the brilliant on `lanes` lanes.
fn run_quick(lanes: usize) -> ExploreResult {
    explore_design_with(
        &brilliant(),
        &diamond(),
        None,
        &quick_config(lanes),
        &quick_options(),
        &[],
        &ExploreHooks::none(),
    )
}

/// The shared Quick run on one lane.
pub(super) fn quick() -> &'static ExploreResult {
    static RESULT: OnceLock<ExploreResult> = OnceLock::new();
    RESULT.get_or_init(|| run_quick(1))
}

#[test]
fn the_same_input_gives_the_same_result_twice() {
    assert_eq!(quick(), &run_quick(1));
}

#[test]
fn the_lane_count_does_not_change_the_result() {
    assert_eq!(quick(), &run_quick(4));
}

#[test]
fn the_result_holds_every_field_of_a_run() {
    let result = quick();
    assert!(!result.stopped_early);
    assert_eq!(result.model_version, EXPLORE_MODEL_VERSION);
    assert_eq!(result.tilt_rating_range_deg, 30);
    assert_eq!(result.scored_on, ScoredOn::ThisComputer);
    assert_eq!(result.base.tier_count, brilliant().tiers.len());
    assert_eq!(result.base.facet_count, brilliant_base().shape.facet_count);
    assert_eq!(result.base.figures.tilt_rating_range_deg, 30);
    assert!(result.paths.len() <= quick_config(1).max_paths);
    for (place, path) in result.paths.iter().enumerate() {
        assert_eq!(path.id, PathId(u32::try_from(place).expect("a few paths")));
        assert_eq!(path.parent, None);
        assert_eq!(path.chain, vec![path.params.clone()]);
        assert_eq!(path.params.family, path.family);
        assert_eq!(path.base_figures, result.base.figures);
        assert_eq!(path.figures.tilt_rating_range_deg, 30);
        assert!(path.utility.is_finite());
    }
}

#[test]
fn only_the_asked_for_families_are_tried() {
    let result = quick();
    for entry in &result.tried.families {
        let asked = matches!(entry.family, MoveFamily::Pavilion | MoveFamily::Crown);
        assert_eq!(entry.not_tried.is_none(), asked, "{:?}", entry.family);
        if !asked {
            assert_eq!(entry.not_tried, Some(NotTried::NotRequested));
        }
    }
}

#[test]
fn the_tried_summary_adds_up() {
    assert_adds_up(quick());
}

#[test]
fn the_selection_is_diverse() {
    let result = quick();
    let mut per_family: BTreeMap<MoveFamily, usize> = BTreeMap::new();
    let mut stones: BTreeSet<u64> = BTreeSet::new();
    for path in &result.paths {
        *per_family.entry(path.family).or_insert(0) += 1;
        assert!(
            stones.insert(path.gated.planes_hash),
            "two paths are one stone"
        );
    }
    assert!(per_family.values().all(|&count| count <= 2));
}

#[test]
fn the_rating_range_reaches_the_figures() {
    let result = quick();
    assert_eq!(result.base.figures.tilt.max_tilt_deg, 30);
    assert_eq!(
        result.base.figures.tilt_means,
        tilt_window_means(&result.base.figures.tilt),
        "the rated means are the means of the run's own profile"
    );
    for path in &result.paths {
        assert_eq!(path.figures.tilt.max_tilt_deg, 30);
        assert_eq!(
            path.figures.tilt_means,
            tilt_window_means(&path.figures.tilt)
        );
    }

    let config = quick_config(1).with_tilt_rating_range(90);
    let wide = explore_design_with(
        &brilliant(),
        &diamond(),
        None,
        &config,
        &sensing_only(),
        &[],
        &ExploreHooks::none(),
    );
    assert_eq!(wide.tilt_rating_range_deg, 90);
    assert_eq!(wide.base.figures.tilt.max_tilt_deg, 90);
    assert_eq!(wide.base.figures.tilt_rating_range_deg, 90);
    assert_eq!(
        wide.base.figures.tilt_means,
        tilt_window_means(&wide.base.figures.tilt)
    );
    assert_eq!(wide.paths, [] as [Path; 0]);

    let key_of = |config: &ExploreConfig| {
        run_cache_key(&brilliant(), &diamond(), None, config, &quick_options())
    };
    let narrow_key = key_of(&quick_config(1));
    let wide_key = key_of(&config);
    assert_ne!(narrow_key, wide_key, "the two ranges are two results");
}

#[test]
fn the_cache_key_follows_what_changes_the_result() {
    let design = brilliant();
    let material = diamond();
    let config = quick_config(1);
    let options = quick_options();
    let key_of = |config: &ExploreConfig, options: &ExploreOptions| {
        run_cache_key(&design, &material, None, config, options)
    };
    let key = key_of(&config, &options);
    assert_eq!(key, key_of(&config, &options));
    let lanes = quick_config(4);
    assert_eq!(
        key,
        key_of(&lanes, &options),
        "the lane count changes no result"
    );
    let seeded = ExploreConfig { seed: 8, ..config };
    assert_ne!(key, key_of(&seeded, &options));
    assert_ne!(key, key_of(&config, &sensing_only()));
    assert_ne!(
        key,
        run_cache_key_on(
            &design,
            &material,
            None,
            &config,
            &options,
            &ScoredOn::Worker("server".to_string())
        ),
        "a result scored elsewhere is another result"
    );
}

#[test]
fn the_seed_of_a_candidate_follows_its_family_and_its_place() {
    let first = candidate_seed(7, 0, 0);
    assert_eq!(first, candidate_seed(7, 0, 0));
    assert_ne!(first, candidate_seed(7, 0, 1));
    assert_ne!(first, candidate_seed(7, 1, 0));
    assert_ne!(first, candidate_seed(8, 0, 0));
}

#[test]
fn cancelling_at_once_returns_an_empty_stopped_result() {
    let cancel = || true;
    let hooks = ExploreHooks {
        cancel: &cancel,
        ..ExploreHooks::none()
    };
    let result = explore_design_with(
        &brilliant(),
        &diamond(),
        None,
        &quick_config(1),
        &quick_options(),
        &[],
        &hooks,
    );
    assert!(result.stopped_early);
    assert_eq!(
        result.observations.base,
        ObservationStatus::Cancelled(ObservationReason::CallerStopped,)
    );
    assert_eq!(result.observations.finalist_batches.len(), 0);
    assert_eq!(result.paths, [] as [Path; 0]);
    assert_adds_up(&result);
}

#[test]
fn cancelling_after_the_first_seed_keeps_the_invariants() {
    let flag = AtomicBool::new(false);
    let cancel = || flag.load(Ordering::Relaxed);
    let on_progress = |progress: ExploreProgress| {
        if progress.stage == ExploreStage::Trying && progress.done >= 1 {
            flag.store(true, Ordering::Relaxed);
        }
    };
    let hooks = ExploreHooks {
        cancel: &cancel,
        on_progress: &on_progress,
        ..ExploreHooks::none()
    };
    let result = explore_design_with(
        &brilliant(),
        &diamond(),
        None,
        &quick_config(1),
        &quick_options(),
        &[],
        &hooks,
    );
    assert!(result.stopped_early);
    assert_eq!(
        result.paths,
        [] as [Path; 0],
        "nothing had its final score yet"
    );
    assert_adds_up(&result);
}

#[test]
fn a_cancel_after_the_final_scores_keeps_every_finished_finalist() {
    let flag = AtomicBool::new(false);
    let cancel = || flag.load(Ordering::Relaxed);
    let on_progress = |progress: ExploreProgress| {
        if progress.stage == ExploreStage::Choosing && progress.done == 0 {
            flag.store(true, Ordering::Relaxed);
        }
    };
    let hooks = ExploreHooks {
        cancel: &cancel,
        on_progress: &on_progress,
        ..ExploreHooks::none()
    };
    let result = explore_design_with(
        &brilliant(),
        &diamond(),
        None,
        &quick_config(1),
        &quick_options(),
        &[],
        &hooks,
    );
    assert!(result.stopped_early);
    assert_eq!(
        result.paths,
        quick().paths,
        "the finished finalists are selected as usual"
    );
    assert_adds_up(&result);
}

/// A scorer that is never available; it counts its calls and the times it was given up.
struct Offline {
    calls: AtomicUsize,
    gave_up: AtomicUsize,
}

impl FinalScorer for Offline {
    fn measure(
        &self,
        _stone: &GatedStone,
        _material: &GemMaterial,
        _tilt_rating_range_deg: u16,
        _cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<MeasuredFigures, ScoreFailure> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Err(ScoreFailure::Unavailable)
    }

    fn place(&self) -> ScoredOn {
        ScoredOn::Worker("offline".to_string())
    }

    fn gave_up(&self) {
        self.gave_up.fetch_add(1, Ordering::Relaxed);
    }
}

/// A scorer that measures on this computer and says it is a render server.
enum Server {
    Complete,
    Partial,
    Failed,
    /// The first stone cannot be measured; the flag says that it was answered.
    OneInvalid(AtomicBool),
}

impl FinalScorer for Server {
    fn measure(
        &self,
        stone: &GatedStone,
        material: &GemMaterial,
        tilt_rating_range_deg: u16,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<MeasuredFigures, ScoreFailure> {
        if matches!(self, Self::Failed) {
            return Err(ScoreFailure::Observation(ObservationStatus::Failed(
                ObservationReason::SolverFailed,
            )));
        }
        if let Self::OneInvalid(answered) = self
            && !answered.swap(true, Ordering::Relaxed)
        {
            return Err(ScoreFailure::InvalidStone);
        }
        let mut measured = LocalScorer.measure(stone, material, tilt_rating_range_deg, cancel)?;
        if matches!(self, Self::Partial) {
            measured.tilt.axes[0].measured = false;
        }
        Ok(measured)
    }

    fn place(&self) -> ScoredOn {
        ScoredOn::Worker("server".to_string())
    }
}

#[test]
fn a_scorer_that_is_unavailable_makes_the_whole_final_stage_local() {
    let offline = Offline {
        calls: AtomicUsize::new(0),
        gave_up: AtomicUsize::new(0),
    };
    let log: Mutex<Vec<ExploreProgress>> = Mutex::new(Vec::new());
    let on_progress = |progress: ExploreProgress| {
        if let Ok(mut held) = log.lock() {
            held.push(progress);
        }
    };
    let hooks = ExploreHooks {
        on_progress: &on_progress,
        ..ExploreHooks::none()
    };
    let config = quick_config(1);
    let options = quick_options();
    let result = explore_design_run(
        &brilliant(),
        &diamond(),
        &ExploreRun {
            config: &config,
            options: &options,
            extra: &[],
            hooks: &hooks,
            scorer: &offline,
            specific_gravity: None,
        },
    );
    assert!(
        offline.calls.load(Ordering::Relaxed) >= 1,
        "the run reached the final stage"
    );
    assert_eq!(offline.gave_up.load(Ordering::Relaxed), 1, "given up once");
    assert_eq!(result.scored_on, ScoredOn::ThisComputer);
    let batches = &result.observations.finalist_batches;
    assert_eq!(batches.len(), 2);
    assert!(
        batches[0]
            .statuses
            .contains(&ObservationStatus::Unavailable(
                ObservationReason::ScorerUnavailable,
            ))
    );
    let mut expected = quick().clone();
    expected
        .observations
        .finalist_batches
        .insert(0, batches[0].clone());
    assert_eq!(result, expected, "the local stage is the local run");
    let restarts: Vec<usize> = log
        .lock()
        .expect("the log is not poisoned")
        .iter()
        .filter(|event| event.stage == ExploreStage::Scoring && event.done == 0)
        .map(|event| event.total)
        .collect();
    assert_eq!(restarts.len(), 2, "the count starts again at 0");
    assert_eq!(restarts[0], restarts[1], "of the same total");
}

fn run_with_server(server: &Server) -> ExploreResult {
    let config = quick_config(1);
    let options = quick_options();
    explore_design_run(
        &brilliant(),
        &diamond(),
        &ExploreRun {
            config: &config,
            options: &options,
            extra: &[],
            hooks: &ExploreHooks::none(),
            scorer: server,
            specific_gravity: None,
        },
    )
}

#[test]
fn a_scorer_that_answers_decides_where_the_run_was_scored() {
    let mut expected = quick().clone();
    expected.scored_on = Server::Complete.place();
    for batch in &mut expected.observations.finalist_batches {
        batch.scored_on = expected.scored_on.clone();
    }
    assert_eq!(run_with_server(&Server::Complete), expected);
}

#[test]
fn an_incomplete_remote_finalist_is_reported_and_rescored_locally() {
    let result = run_with_server(&Server::Partial);
    let batches = &result.observations.finalist_batches;
    assert_eq!(batches.len(), 2);
    assert!(batches[0].statuses.contains(&ObservationStatus::Estimated(
        ObservationReason::PartialCoverage,
    )));
    let mut expected = quick().clone();
    expected
        .observations
        .finalist_batches
        .insert(0, batches[0].clone());
    assert_eq!(result, expected);
}

#[test]
fn a_stone_that_cannot_be_measured_drops_out_and_the_server_stays() {
    let result = run_with_server(&Server::OneInvalid(AtomicBool::new(false)));
    assert_eq!(result.scored_on, ScoredOn::Worker("server".into()));
    assert!(!result.stopped_early);
    let batches = &result.observations.finalist_batches;
    assert_eq!(batches.len(), 1);
    let invalid = ObservationStatus::Failed(ObservationReason::InvalidInput);
    let statuses = &batches[0].statuses;
    assert_eq!(statuses.iter().filter(|status| **status == invalid).count(), 1);
    assert!(
        statuses
            .iter()
            .all(|status| *status == invalid || *status == ObservationStatus::Measured)
    );
}

#[test]
fn explicitly_failed_finalists_are_reported_and_never_ranked() {
    let result = run_with_server(&Server::Failed);
    assert_eq!(result.paths.len(), 0);
    assert!(!result.stopped_early);
    assert_eq!(result.observations.base, ObservationStatus::Measured);
    let batches = &result.observations.finalist_batches;
    assert_eq!(batches.len(), 1);
    let statuses = &batches[0].statuses;
    assert_ne!(statuses.len(), 0);
    assert!(
        statuses.iter().all(|status| {
            *status == ObservationStatus::Failed(ObservationReason::SolverFailed)
        })
    );
}

#[test]
fn a_chain_is_the_parents_chain_and_the_last_move() {
    let mut first = MoveParams::new(MoveFamily::Culet);
    first.ordinal = 1;
    let mut second = MoveParams::new(MoveFamily::Table);
    second.ordinal = 2;
    assert_eq!(extend_chain(&[], &first), vec![first.clone()]);
    assert_eq!(
        extend_chain(std::slice::from_ref(&first), &second),
        vec![first, second]
    );
}

/// A tiny request with probes: two seeds a family, one probe of 3 evaluations per family, 6
/// evaluations per kept seed, the `Blocks` scope, `lanes` lanes.
fn probing_config(lanes: usize) -> ExploreConfig {
    let mut config = quick_config(lanes);
    config.budget.probe_per_family = 1;
    config.budget.probe_evaluations = 3;
    config.budget.refine_evaluations = 6;
    config.budget.refine_scope = RefineScope::Blocks;
    config.budget.refinement_solves = 100;
    config
}

/// A run of [`probing_config`] on the brilliant, with `hooks`.
fn run_probing_with(lanes: usize, hooks: &ExploreHooks<'_>) -> ExploreResult {
    explore_design_with(
        &brilliant(),
        &diamond(),
        None,
        &probing_config(lanes),
        &quick_options(),
        &[],
        hooks,
    )
}

/// A run with probes on `lanes` lanes.
fn run_probing(lanes: usize) -> ExploreResult {
    run_probing_with(lanes, &ExploreHooks::none())
}

/// The shared run with probes on one lane.
fn probing() -> &'static ExploreResult {
    static RESULT: OnceLock<ExploreResult> = OnceLock::new();
    RESULT.get_or_init(|| run_probing(1))
}

#[test]
fn the_numbers_of_a_path_are_read_from_its_design() {
    assert_path_numbers(&brilliant(), probing());
    // The brilliant only tries the angle controls. Try adding a tier on the sapphire too.
    let design = floating_pentalume();
    let mut config = probing_config(1);
    config.budget.seeds_per_family = ExploreConfig::quick(7).budget.seeds_per_family;
    let result = explore_design_with(
        &design,
        &GemMaterial::by_name("Sapphire").expect("sapphire is built in"),
        None,
        &config,
        &deep_options(),
        &[],
        &ExploreHooks::none(),
    );
    assert!(
        assert_path_numbers(&design, &result) > 0,
        "a culet is shown"
    );
}

#[test]
fn a_run_with_probes_gives_the_same_result_twice() {
    assert_eq!(probing(), &run_probing(1));
}

#[test]
fn the_lane_count_does_not_change_a_run_with_probes() {
    assert_eq!(probing(), &run_probing(4));
}

#[test]
fn the_tried_summary_of_a_run_with_probes_adds_up() {
    let result = probing();
    assert!(!result.stopped_early);
    assert_adds_up(result);
}

#[test]
fn the_refining_stage_counts_the_probes_and_the_kept_seeds_together() {
    let events: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
    let on_progress = |progress: ExploreProgress| {
        if progress.stage == ExploreStage::Refining {
            events
                .lock()
                .expect("the lock is not poisoned")
                .push((progress.done, progress.total));
        }
    };
    let hooks = ExploreHooks {
        on_progress: &on_progress,
        ..ExploreHooks::none()
    };
    let result = run_probing_with(1, &hooks);
    assert!(!result.stopped_early);
    let seen = events.lock().expect("the lock is not poisoned");
    if let Some(&(_, total)) = seen.first() {
        assert!(seen.iter().all(|&(_, held)| held == total));
        assert_eq!(seen.iter().map(|&(done, _)| done).max(), Some(total));
        assert_eq!(seen.len(), total, "one report per probe and per kept seed");
    }
}

#[test]
fn a_run_of_one_step_with_probes_is_the_single_step_run() {
    let mut config = probing_config(1);
    config.budget.steps = 1;
    config.budget.carry = [2, 1, 0, 0];
    config.budget.later_seeds_per_family = 2;
    config.budget.later_probe_per_design = 1;
    config.budget.later_keep_per_design = 1;
    let events: Mutex<Vec<ExploreProgress>> = Mutex::new(Vec::new());
    let on_progress = |progress: ExploreProgress| {
        events
            .lock()
            .expect("the lock is not poisoned")
            .push(progress);
    };
    let hooks = ExploreHooks {
        on_progress: &on_progress,
        ..ExploreHooks::none()
    };
    let result = explore_design_with(
        &brilliant(),
        &diamond(),
        None,
        &config,
        &quick_options(),
        &[],
        &hooks,
    );
    assert_eq!(&result, probing(), "the later-step numbers are not read");
    let events = events.into_inner().expect("the lock is not poisoned");
    assert_ne!(events, [] as [ExploreProgress; 0]);
    assert!(
        events
            .iter()
            .all(|event| event.step == 1 && event.steps == 1),
        "a run of one step reports step 1 of 1"
    );
    for path in &result.paths {
        assert_eq!(path.steps.len(), 1, "one step per path");
        let step = &path.steps[0];
        assert_eq!(step.family, path.family);
        assert_eq!(step.params, path.params);
        assert_eq!(step.design, path.design);
        assert_eq!(step.utility, path.utility);
        assert!(step.full_figures);
        assert_eq!(step.figures.as_ref(), Some(&path.figures));
    }
}
